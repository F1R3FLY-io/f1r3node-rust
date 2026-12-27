#[path = "../profiles/replay_pressure.rs"]
mod profile;
mod replay_capture;

use std::fs;
use std::path::{Path, PathBuf};

use casper_soak::{
    array, encoded, exclusive, file_hash, hash, parse, regular, relative, text, MAX_BYTES,
};
use clap::{Parser, Subcommand, ValueEnum};
use eyre::{bail, ensure, Result};
use serde_json::{json, Value};

#[derive(Parser)]
struct Args {
    #[command(subcommand)]
    action: Action,
}
#[derive(Clone, Copy, ValueEnum)]
enum Role {
    Candidate,
    Baseline,
}
#[derive(Clone, Copy, ValueEnum)]
enum Stage {
    Smoke,
    Ramp,
    Fixed,
    Scaling,
}
#[derive(Subcommand)]
enum Action {
    Identity,
    Capture {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        session: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    Overlay {
        #[arg(long)]
        pending_opt_in: bool,
        #[arg(long)]
        suite_conf: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    Adapter {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long, value_enum)]
        role: Role,
        #[arg(long, value_enum)]
        stage: Stage,
        #[arg(long)]
        rate: Option<u64>,
        #[arg(long)]
        suite_conf: PathBuf,
        #[arg(long)]
        node_binary: PathBuf,
        #[arg(long)]
        deploy_queue_binary: PathBuf,
        #[arg(long)]
        defaults_conf: PathBuf,
        #[arg(long)]
        image: Option<String>,
        #[arg(long)]
        output: PathBuf,
    },
    Run {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        artifacts: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}
fn new_directory(output: &Path) -> Result<()> {
    ensure!(
        !output.exists() && !output.is_symlink(),
        "The output must be new."
    );
    fs::create_dir_all(output.parent().unwrap_or(Path::new(".")))?;
    fs::create_dir(output)?;
    Ok(())
}
fn stock(path: &Path) -> Result<(Vec<u8>, String)> {
    let bytes = regular(path, MAX_BYTES)?;
    let source = String::from_utf8(bytes.clone())?;
    Ok((bytes, source))
}
fn overlay(suite_conf: &Path, output: &Path, opt_in: bool) -> Result<Value> {
    let (bytes, source) = stock(suite_conf)?;
    let overlaid = profile::overlay(&source, opt_in)?;
    new_directory(output)?;
    exclusive(&output.join("rust.conf"), overlaid.as_bytes(), true)?;
    Ok(
        json!({"profile_id":profile::PROFILE,"stock_conf_sha256":hash(&bytes),"configuration_sha256":hash(overlaid.as_bytes())}),
    )
}
#[allow(clippy::too_many_arguments)]
fn adapter(
    plan_path: &Path,
    role: Role,
    stage: Stage,
    rate: Option<u64>,
    suite_conf: &Path,
    node_binary: &Path,
    deploy_queue_binary: &Path,
    defaults_conf: &Path,
    image: Option<&str>,
    output: &Path,
) -> Result<Value> {
    let plan_bytes = regular(plan_path, MAX_BYTES)?;
    let plan = parse(&plan_bytes)?;
    profile::plan(&plan)?;
    let reasons = profile::blocked(&plan)?;
    ensure!(
        reasons.is_empty(),
        "The plan is blocked: {}",
        reasons.join(", ")
    );
    let name = match role {
        Role::Candidate => "candidate",
        Role::Baseline => "baseline",
    };
    let pins = &plan["roles"][name];
    let (stock_bytes, source) = stock(suite_conf)?;
    ensure!(
        hash(&stock_bytes) == text(&plan["suite"]["stock_conf_sha256"])?,
        "The suite configuration differs from the pinned stock file."
    );
    let configuration = match role {
        Role::Candidate => profile::overlay(
            &source,
            plan["suite"]["revision"] == profile::EVIDENCE_SUITE,
        )?
        .into_bytes(),
        Role::Baseline => stock_bytes.clone(),
    };
    ensure!(
        hash(&configuration) == text(&pins["configuration_sha256"])?,
        "The {name} configuration differs from its pin."
    );
    let node_binary = node_binary.canonicalize()?;
    let deploy_queue_binary = deploy_queue_binary.canonicalize()?;
    let defaults_conf = defaults_conf.canonicalize()?;
    ensure!(
        file_hash(&node_binary)? == text(&pins["node_binary_sha256"])?,
        "The {name} node binary differs from its pin."
    );
    ensure!(
        file_hash(&deploy_queue_binary)? == text(&pins["deploy_queue_binary_sha256"])?,
        "The {name} deploy-queue binary differs from its pin."
    );
    let defaults = regular(&defaults_conf, MAX_BYTES)?;
    ensure!(
        pins["defaults_conf_sha256"].is_null() || hash(&defaults) == pins["defaults_conf_sha256"],
        "The {name} defaults differ from the pin."
    );
    let docker = plan["provider"] == "docker";
    match (docker, image) {
        (true, Some(image)) => ensure!(
            image.ends_with(&format!("@sha256:{}", text(&pins["image_digest"])?)),
            "The {name} image reference does not pin its digest."
        ),
        (true, None) => bail!("A Docker role needs its pinned image."),
        (false, Some(_)) => bail!("A subprocess role cannot use an image."),
        (false, None) => {}
    }
    let rates: Vec<u64> = match (stage, rate) {
        (Stage::Smoke, None) => vec![1],
        (Stage::Ramp, None) => profile::RAMP_RATES.to_vec(),
        (Stage::Ramp | Stage::Smoke, Some(_)) => bail!("This stage does not take a rate."),
        (_, None) => bail!("This stage needs the shared rate."),
        (_, Some(shared)) => {
            ensure!(
                profile::RAMP_RATES.contains(&shared),
                "The shared rate is not a planned step."
            );
            match stage {
                Stage::Fixed => vec![shared],
                _ => profile::RAMP_RATES
                    .iter()
                    .copied()
                    .filter(|r| *r <= shared)
                    .collect(),
            }
        }
    };
    let hold = match stage {
        Stage::Smoke | Stage::Ramp => profile::RAMP_STEP_SECONDS,
        Stage::Fixed => profile::WARMUP_SECONDS + profile::MEASURED_SECONDS,
        Stage::Scaling => profile::SCALING_STEP_SECONDS,
    };
    let rate_list = rates
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut env = json!({
        "F1R3FLY_NODE_BINARY":node_binary,
        "F1R3FLY_DEPLOY_QUEUE_BINARY":deploy_queue_binary,
        "F1R3FLY_NODE_DEFAULTS_CONF":defaults_conf,
        "CAPACITY_WORKLOAD":plan["workload"]["workload"],
        "CAPACITY_RESUBMIT":plan["workload"]["resubmit"],
        "CAPACITY_CONTRACTS":plan["workload"]["contracts"],
        "CAPACITY_RATES":rate_list,
        "CAPACITY_HOLD_SECONDS":hold.to_string(),
    });
    if matches!(stage, Stage::Smoke) {
        env["CAPACITY_SETUP_ONLY"] = "1".into();
    }
    if let Some(image) = image {
        env["F1R3FLY_NODE_IMAGE"] = image.into();
    }
    if !plan["workload"]["mix"].is_null() {
        env["CAPACITY_MIX"] = plan["workload"]["mix"].clone();
    }
    let log_targets = match role {
        Role::Candidate => json!(["f1r3fly.v6"]),
        Role::Baseline => json!(["f1r3fly.merge.sample"]),
    };
    new_directory(output)?;
    exclusive(&output.join("rust.conf"), &configuration, true)?;
    exclusive(&output.join("env.json"), &encoded(&env)?, true)?;
    let record = json!({"profile_id":profile::PROFILE,"role":name,"stage":match stage {Stage::Smoke=>"setup_smoke",Stage::Ramp=>"rate_ramp",Stage::Fixed=>"fixed_rate",Stage::Scaling=>"scaling_ramp"},"plan_sha256":hash(&plan_bytes),"suite_revision":plan["suite"]["revision"],"stock_conf_sha256":hash(&stock_bytes),"configuration_sha256":hash(&configuration),"node_binary_sha256":pins["node_binary_sha256"],"deploy_queue_binary_sha256":pins["deploy_queue_binary_sha256"],"defaults_conf_sha256":hash(&defaults),"image":image,"rates":rates,"hold_seconds":hold,"info_log_targets":log_targets,"install":"Copy rust.conf to conf/rust.conf in a suite checkout at the pinned revision that only this role uses, and export env.json before the suite starts."});
    exclusive(&output.join("adapter.json"), &encoded(&record)?, true)?;
    Ok(record)
}
fn run(plan_path: &Path, inputs: &Path, output: &Path) -> Result<Value> {
    ensure!(
        !output.exists() && !output.is_symlink(),
        "The output must be new."
    );
    let plan_bytes = regular(plan_path, MAX_BYTES)?;
    let plan = profile::prepare(&parse(&plan_bytes)?)?;
    let generation = profile::generate(&plan)?;
    let mut sources = Vec::new();
    new_directory(output)?;
    let collection = if generation["scenario_verdict"] == "blocked" {
        json!({"observations":[],"rejected_observations":[],"duplicate_sources":[]})
    } else {
        let inventory_bytes = regular(&relative(inputs, "observations.json")?, 32 * MAX_BYTES)?;
        let inventory = parse(&inventory_bytes)?;
        let references = array(&inventory["records"])?;
        let mut collected = profile::collect(&plan, inputs, references)?;
        exclusive(&output.join("observations.json"), &inventory_bytes, true)?;
        for (index, reference) in references.iter().enumerate() {
            let attempt = (|| -> Result<()> {
                let source = relative(inputs, text(&reference["path"])?)?;
                let bytes = regular(&source, MAX_BYTES)?;
                let retained = format!("raw/{index:06}.json");
                exclusive(&output.join(&retained), &bytes, true)?;
                sources.push(json!({"source":reference,"retained":retained,"sha256":hash(&bytes)}));
                ensure!(
                    hash(&bytes) == reference["sha256"],
                    "A source changed during capture."
                );
                Ok(())
            })();
            if let Err(error) = attempt {
                collected["rejected_observations"]
                    .as_array_mut()
                    .ok_or_else(|| eyre::eyre!("The rejection inventory is invalid."))?
                    .push(json!({"source":reference,"fatal":true,"reason":error.to_string()}));
            }
        }
        collected
    };
    let mut result = profile::classify(&plan, &collection)?;
    result["plan_sha256"] = hash(&plan_bytes).into();
    result["profile_identity"] = profile::identity();
    result["profile_binary_sha256"] = file_hash(&std::env::current_exe()?)?.into();
    result["retained_sources"] = json!(sources);
    exclusive(&output.join("plan.json"), &plan_bytes, true)?;
    exclusive(
        &output.join("generation.json"),
        &encoded(&generation)?,
        true,
    )?;
    exclusive(
        &output.join("collection.json"),
        &encoded(&collection)?,
        true,
    )?;
    exclusive(&output.join("report.json"), &encoded(&result)?, true)?;
    Ok(result)
}
fn main() {
    let attempt = match Args::parse().action {
        Action::Capture {
            plan,
            session,
            output,
        } => replay_capture::capture(&plan, &session, &output).map(|summary| {
            println!("{summary}");
            0
        }),
        Action::Identity => {
            let mut value = profile::identity();
            std::env::current_exe()
                .map_err(eyre::Report::from)
                .and_then(|p| file_hash(&p))
                .map(|digest| {
                    value["executable_sha256"] = digest.into();
                    println!("{value}");
                    0
                })
        }
        Action::Overlay {
            suite_conf,
            output,
            pending_opt_in,
        } => overlay(&suite_conf, &output, pending_opt_in).map(|v| {
            println!("{v}");
            0
        }),
        Action::Adapter {
            plan,
            role,
            stage,
            rate,
            suite_conf,
            node_binary,
            deploy_queue_binary,
            defaults_conf,
            image,
            output,
        } => adapter(
            &plan,
            role,
            stage,
            rate,
            &suite_conf,
            &node_binary,
            &deploy_queue_binary,
            &defaults_conf,
            image.as_deref(),
            &output,
        )
        .map(|v| {
            println!("{v}");
            0
        }),
        Action::Run {
            plan,
            artifacts,
            output,
        } => run(&plan, &artifacts, &output).map(|v| {
            println!("{v}");
            match v["outcome"].as_str() {
                Some("comparison") => 0,
                Some("blocked") => 3,
                Some("invalid_input") => 2,
                _ => 1,
            }
        }),
    };
    match attempt {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            println!(
                "{}",
                json!({"profile_id":profile::PROFILE,"outcome":"invalid_input","node_launch_count":0,"error":error.to_string()})
            );
            std::process::exit(2);
        }
    }
}
