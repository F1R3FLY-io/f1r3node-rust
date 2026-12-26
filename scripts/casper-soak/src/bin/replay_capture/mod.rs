use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;

use casper_soak::{array, encoded, exclusive, file_hash, hash, object, record, text};
use eyre::{ensure, eyre, Result, WrapErr};
use regex::Regex;
use serde_json::{json, Value};

use super::{new_directory, profile};

fn uint(v: &Value) -> Result<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .ok_or_else(|| eyre!("Expected a nonnegative integer"))
}

fn seconds(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|v| v.is_finite() && *v >= 0.)
        .ok_or_else(|| eyre!("Missing or invalid time"))
}

struct Inventory<'a> {
    root: &'a Path,
    plan: &'a Value,
    role: &'a str,
    producer: String,
    refs: Vec<Value>,
}

impl Inventory<'_> {
    fn add(&mut self, node: &str, kind: &str, payload: Value) -> Result<()> {
        let seq = self.refs.len().to_string();
        let id = format!("{}-{seq}", self.producer);
        let name = format!("{id}.json");
        let data = encoded(
            &json!({"schema_version":1,"run_id":self.plan["run_id"],"role":self.role,
            "node_id":node,"record_id":id,"event_id":id,"producer":self.producer,
            "producer_sequence":seq,"event_kind":kind,"presence":"observed","payload":payload,"reason":null}),
        )?;
        exclusive(&self.root.join(&name), &data, true)?;
        self.refs
            .push(json!({"path":name,"bytes":data.len(),"sha256":hash(&data),
            "producer":self.producer,"capture_state":"captured","observation_ids":[id]}));
        Ok(())
    }
}

fn counter(metrics: &str, series: &str) -> Result<u64> {
    let key = series.replace(['.', '-'], "_");
    let mut values = metrics.lines().filter_map(|line| {
        let (name, value) = line.rsplit_once(' ')?;
        let name = name.split('{').next()?;
        (name == key || name.strip_suffix("_total") == Some(key.as_str())).then_some(value)
    });
    let v = values
        .next()
        .ok_or_else(|| eyre!("Missing {series}"))?
        .parse()?;
    ensure!(values.next().is_none(), "Ambiguous {series} counter");
    Ok(v)
}

fn session_nodes(
    inv: &mut Inventory<'_>,
    raw: &Path,
    stage: &str,
) -> Result<BTreeMap<String, String>> {
    let ceremony = record(&raw.join("ceremony.json"))?;
    ensure!(
        ceremony["status"] == "completed" && ceremony["error"].is_null(),
        "Ceremony failed"
    );
    let genesis = text(&ceremony["genesis_hash"])?;
    casper_soak::manifest::hex(&ceremony["genesis_hash"], 64)?;
    inv.add(
        "harness",
        "ceremony",
        json!({"stage":stage,"status":"completed","genesis_hash":genesis}),
    )?;
    let smoke = record(&raw.join("smoke.json"))?;
    ensure!(
        smoke["deploys_terminal"] == true,
        "Setup deploys did not settle"
    );
    let mut nodes = BTreeMap::new();
    let plan = inv.plan;
    let role = inv.role;
    let pins = &plan["roles"][role];
    let mut paths = fs::read_dir(raw.join("identity"))?
        .map(|file| file.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    for path in paths {
        let v = record(&path)?;
        let full = text(&v["node"])?;
        let node = full.rsplit('.').next().unwrap_or_default();
        ensure!(
            path.file_stem().and_then(|s| s.to_str()) == Some(full)
                && nodes.insert(node.to_owned(), full.to_owned()).is_none(),
            "Duplicate or misnamed node"
        );
        ensure!(
            v["ready_status"] == 200 && v["genesis_hash"] == genesis && v["errors"].is_null(),
            "Node {node} is not ready on the expected genesis"
        );
        let status = &v["status"];
        let version = status["casperProtocolVersion"].as_u64();
        let authority = status["accountingAuthorityVersion"].as_u64();
        ensure!(
            if role == "candidate" {
                version == Some(7) && authority == Some(8)
            } else {
                version.is_none_or(|v| v == 1)
            },
            "Unexpected protocol on {node}"
        );
        let policy = &plan["shard_policies"][role];
        for (key, field) in [
            ("maxPhloLimit", "max_phlo_limit"),
            ("minPhloPrice", "min_phlo_price"),
        ] {
            ensure!(
                uint(&status[key])? == uint(&policy[field])?,
                "Unexpected {key} on {node}"
            );
        }
        inv.add(node,"identity",json!({"stage":stage,"ready_status":"200","genesis_hash":genesis,
            "casper_protocol_version":version.map(|v|v.to_string()),"accounting_authority_version":authority.map(|v|v.to_string()),
            "node_binary_sha256":pins["node_binary_sha256"],"configuration_sha256":pins["configuration_sha256"]}))?;
    }
    ensure!(
        nodes.keys().eq(profile::all_nodes(plan)?.iter()),
        "Wrong node set"
    );
    let required = profile::required_nodes(plan)?;
    let mut advanced = Vec::new();
    for (node, full) in &nodes {
        ensure!(
            uint(&smoke["lfb_end"][full])? > uint(&smoke["lfb_start"][full])?,
            "Finality did not advance on {node}"
        );
        advanced.push(node);
        if required.contains(node) {
            let ready = fs::read_to_string(raw.join(format!("metrics/ready/{full}.prom")))?;
            ensure!(
                ready.lines().any(|l| !l.is_empty() && !l.starts_with('#')),
                "No telemetry on {node}"
            );
            if role == "candidate" {
                for series in profile::ALIN_SERIES {
                    counter(&ready, series)?;
                }
            }
        }
    }
    inv.add("harness","smoke",json!({"stage":stage,"deploys_terminal":true,"lfb_advanced_nodes":advanced,"telemetry_nodes":required}))?;
    Ok(nodes)
}

fn json_lines(path: &Path) -> Result<impl Iterator<Item = Result<Value>>> {
    Ok(BufReader::new(File::open(path)?)
        .lines()
        .map(|s| Ok(serde_json::from_str(&s?)?)))
}

fn fixed(
    inv: &mut Inventory<'_>,
    dir: &Path,
    nodes: &BTreeMap<String, String>,
    row: &Value,
    summary: &Value,
) -> Result<()> {
    let rate = seconds(&row["rate_target"])? as u64;
    let start = seconds(&row["started"])? + profile::WARMUP_SECONDS as f64;
    let end = start + profile::MEASURED_SECONDS as f64;
    let finality = &row["health"]["finality"];
    let advanced = finality["advanced"].as_i64();
    ensure!(
        advanced.is_some() || finality["advanced"].is_null(),
        "Invalid finality delta"
    );
    let mut latencies = Vec::new();
    let mut count = 0;
    for v in json_lines(&dir.join("capacity-deploys.jsonl"))? {
        let v = v?;
        ensure!(v["phase"] == row["phase"], "Foreign deploy phase");
        count += 1;
        let submit = seconds(&v["submit"])?;
        if submit < start || submit >= end {
            continue;
        }
        let reports = object(&v["node_finalized"])?;
        if reports.len() != nodes.len() {
            continue;
        }
        let mut last = submit;
        for full in nodes.values() {
            last = last.max(seconds(&v["node_finalized"][full])?);
        }
        latencies.push(((last - submit) * 1000.).round() as u64);
    }
    ensure!(
        count == uint(&summary["accepted"])?,
        "Missing fixed-window deploy records"
    );
    latencies.sort_unstable();
    let p95 = (!latencies.is_empty())
        .then(|| latencies[(95 * latencies.len()).div_ceil(100) - 1].to_string());
    let mut payload = json!({"rate":rate.to_string(),"warmup_seconds":"600","measured_seconds":"3600","drain_seconds":"600",
        "window_start":start,"window_end":end,"count_scope":"whole-stage","finalization_p95_ms":p95,
        "finalization_samples":latencies.len().to_string(),"lfb_stalls":advanced.map(|n| if n > 0 {"0"} else {"1"}), "finality":finality,
        "drain_converged":summary["converged_lfbs"]==true && summary["drain_stall"].is_null() && seconds(&summary["drain_seconds"])?<=600.});
    for k in [
        "accepted",
        "finalized",
        "refused",
        "abandoned",
        "expired",
        "unsettled",
    ] {
        payload[k] = uint(&summary[k])?.to_string().into();
    }
    let retry = &row["resubmitted"];
    let refused = uint(&summary["refused"])?;
    let (attempts, accepted, errors) = if object(retry)?.is_empty() && refused == 0 {
        (0, 0, 0)
    } else {
        (
            uint(&retry["attempts"])?,
            uint(&retry["accepted"])?,
            uint(&retry["error"])?,
        )
    };
    let retry_refusals = attempts
        .checked_sub(accepted)
        .and_then(|n| n.checked_sub(errors))
        .ok_or_else(|| eyre!("More retry outcomes than attempts"))?;
    payload["resubmissions"] = attempts.to_string().into();
    payload["resubmission_errors"] = errors.to_string().into();
    payload["refusal_attempts"] = refused
        .checked_add(retry_refusals)
        .ok_or_else(|| eyre!("Refusal count overflow"))?
        .to_string()
        .into();
    inv.add("harness", "fixed_run", payload)?;
    if inv.role == "candidate" {
        'node: for node in profile::required_nodes(inv.plan)? {
            let mut samples = Vec::new();
            for label in [
                "ready".to_owned(),
                format!("mix@{rate}-start"),
                format!("mix@{rate}-end"),
                "drained".to_owned(),
            ] {
                let path = dir.join(format!("evidence/metrics/{label}/{}.prom", nodes[&node]));
                match fs::read_to_string(&path) {
                    Ok(contents) => samples.push(contents),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue 'node,
                    Err(e) => return Err(e.into()),
                }
            }
            let mut events: Option<[Vec<f64>; 2]> = None;
            for (idx, series) in profile::ALIN_SERIES.iter().enumerate() {
                let Ok(values) = samples
                    .iter()
                    .map(|s| counter(s, series))
                    .collect::<Result<Vec<_>>>()
                else {
                    continue;
                };
                if values.windows(2).any(|v| v[1] < v[0]) {
                    continue;
                }
                let first = values[0];
                let last = values[3];
                let (bounds, times) = if first == last {
                    ([first, last], &[][..])
                } else {
                    let log = match &mut events {
                        Some(log) => log,
                        None => events.insert(alin_events(
                            &dir.join(format!("evidence/logs/{}.log", nodes[&node])),
                        )?),
                    };
                    let times = log[idx].as_slice();
                    if times.len() as u64 != last {
                        continue;
                    }
                    let bounds = [start, end]
                        .map(|boundary| times.iter().filter(|&&t| t < boundary).count() as u64);
                    if bounds[0] < first {
                        continue;
                    }
                    (bounds, times)
                };
                inv.add(&node,"alin",json!({"series":series,"samples":values.len().to_string(),
                    "increase":(bounds[1]-bounds[0]).to_string(),"resets":"0","values":values,
                    "window_start":start,"window_end":end,"window_values":bounds,"event_times":times}))?;
            }
        }
    }
    Ok(())
}

fn alin_events(path: &Path) -> Result<[Vec<f64>; 2]> {
    let mut events = [Vec::new(), Vec::new()];
    let Some(lines) = log_lines(path)? else {
        return Ok(events);
    };
    let clock = log_clock()?;
    for line in lines {
        let line = line?;
        if !line.contains("A-LIN violation") {
            continue;
        }
        let index = if line.contains("f1r3fly.v6") && line.contains("holding the linearizer") {
            0
        } else if line.contains("f1r3fly.finalizer")
            && (line.contains("A-LIN violation at commit")
                || line.contains("commit refused: A-LIN violation"))
        {
            1
        } else {
            continue;
        };
        let stamp = clock
            .find(&line)
            .ok_or_else(|| eyre!("Missing A-LIN event timestamp"))?;
        events[index].push(event_time(stamp.as_str())?);
    }
    Ok(events)
}

fn log_lines(path: &Path) -> Result<Option<std::io::Lines<BufReader<File>>>> {
    match File::open(path) {
        Ok(file) => Ok(Some(BufReader::new(file).lines())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn log_clock() -> Result<Regex> { Ok(Regex::new(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z")?) }

fn event_time(stamp: &str) -> Result<f64> {
    let (day, clock) = stamp
        .trim_end_matches('Z')
        .split_once('T')
        .ok_or_else(|| eyre!("Invalid UTC log time"))?;
    let nums = day
        .split('-')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()?;
    let [year, month, date] = nums[..] else {
        eyre::bail!("Invalid date")
    };
    ensure!(
        (1970..2100).contains(&year) && (1..=12).contains(&month),
        "Bad log date"
    );
    let months = [
        31,
        28 + u32::from(year % 4 == 0),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    ensure!(
        (1..=months[month as usize - 1]).contains(&date),
        "Bad log day"
    );
    let days = (year - 1970) * 365
        + (year - 1969) / 4
        + months[..month as usize - 1].iter().sum::<u32>()
        + date
        - 1;
    let mut split = clock.split(':');
    let h = split.next().unwrap_or_default().parse::<u32>()?;
    let m = split.next().unwrap_or_default().parse::<u32>()?;
    let s = split.next().unwrap_or_default().parse::<f64>()?;
    ensure!(
        h < 24 && m < 60 && (0.0..60.0).contains(&s) && split.next().is_none(),
        "Bad log time"
    );
    Ok(f64::from(days) * 86400. + f64::from(h * 3600 + m * 60) + s)
}

fn timing(role: &str, line: &str, fields: &Regex, clock: &Regex) -> Result<Option<(f64, Value)>> {
    let (target, message) = if role == "candidate" {
        ("f1r3fly.v6", "linearized blocks")
    } else {
        ("f1r3fly.merge.sample", "merge sample")
    };
    if !line.contains(message) || !line.contains(target) {
        return Ok(None);
    }
    let v = if let Some((_, rest)) = line.split_once('{').filter(|(_, s)| s.starts_with('"')) {
        let event: Value = serde_json::from_str(&format!("{{{rest}"))?;
        if event["target"] != target || event["message"] != message {
            return Ok(None);
        }
        event
    } else {
        let mut event = json!({});
        for c in fields.captures_iter(line) {
            event[&c[1]] = c[2].to_owned().into();
        }
        event
    };
    let value = |key: &str| -> Result<String> {
        let field = v
            .get(key)
            .ok_or_else(|| eyre!("Missing {key} in {message}"))?;
        Ok(field
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| field.to_string()))
    };
    let nanos = |key: &str| -> Result<String> {
        let t = value(key)?.parse::<f64>()?;
        ensure!(t.is_finite() && (0.0..1e9).contains(&t), "Invalid timing");
        Ok(((t * 1e9).round() as u64).to_string())
    };
    if role == "candidate"
        && (value("catch_up")?.parse::<bool>()? || value("partial")?.parse::<bool>()?)
    {
        return Ok(None);
    }
    let ts = event_time(
        v["timestamp"]
            .as_str()
            .or_else(|| clock.find(line).map(|m| m.as_str()))
            .ok_or_else(|| eyre!("No UTC timestamp on {message}"))?,
    )?;
    let mut payload = json!({"n":uint(&v["n"])?.to_string(),"timestamp":ts});
    if role == "candidate" {
        payload["time_ns"] = nanos("elapsed_seconds")?.into();
    } else {
        for k in ["branches", "conflicts_map", "rejection_options"] {
            payload[format!("{k}_ns")] = nanos(&format!("{k}_seconds"))?.into();
        }
        payload["scope_anchor"] = value("scope_anchor")?.into();
        payload["block_count"] = uint(&v["scope_blocks"])?.to_string().into();
    }
    Ok(Some((ts, payload)))
}

fn scaling(
    inv: &mut Inventory<'_>,
    raw: &Path,
    nodes: &BTreeMap<String, String>,
    steps: &[(u64, f64, f64)],
) -> Result<()> {
    let fields = Regex::new(r"(\w+)=([^\s,]+)")?;
    let clock = log_clock()?;
    for node in profile::required_nodes(inv.plan)? {
        let path = raw.join(format!("logs/{}.log", nodes[&node]));
        let Some(lines) = log_lines(&path)? else {
            continue;
        };
        for (i, line) in lines.enumerate() {
            let Some((ts, mut payload)) = timing(inv.role, &line?, &fields, &clock)
                .wrap_err_with(|| format!("{node} line {}", i + 1))?
            else {
                continue;
            };
            if let Some((rate, _, _)) = steps
                .iter()
                .find(|(_, start, end)| *start <= ts && ts < *end)
            {
                payload["rate"] = rate.to_string().into();
                payload["position"] = (i + 1).to_string().into();
                inv.add(&node, "scaling_sample", payload)?;
            }
        }
    }
    Ok(())
}

pub fn capture(plan_path: &Path, dir: &Path, output: &Path) -> Result<Value> {
    let bytes = casper_soak::regular(plan_path, casper_soak::MAX_BYTES)?;
    let p = profile::prepare(&casper_soak::parse(&bytes)?)?;
    ensure!(
        p["suite"]["revision"] == profile::EVIDENCE_SUITE
            && !profile::seal_mode(&p)?
            && profile::blocked(&p)?.is_empty(),
        "Expected an eligible replay comparison plan"
    );
    let adapter = record(&dir.join("adapter.json"))?;
    let role = text(&adapter["role"])?;
    let stage = text(&adapter["stage"])?;
    ensure!(
        profile::ROLES.contains(&role) && profile::SESSIONS.contains(&stage),
        "Invalid session"
    );
    let pins = &p["roles"][role];
    ensure!(
        adapter["plan_sha256"] == hash(&bytes)
            && adapter["suite_revision"] == profile::EVIDENCE_SUITE
            && adapter["stock_conf_sha256"] == p["suite"]["stock_conf_sha256"]
            && adapter["deploy_queue_binary_sha256"] == pins["deploy_queue_binary_sha256"]
            && adapter["defaults_conf_sha256"] == pins["defaults_conf_sha256"]
            && adapter["node_binary_sha256"] == pins["node_binary_sha256"]
            && adapter["configuration_sha256"] == pins["configuration_sha256"]
            && file_hash(&dir.join("rust.conf"))? == pins["configuration_sha256"],
        "Adapter or configuration differs from the plan"
    );
    if p["provider"] == "docker" {
        ensure!(
            text(&adapter["image"])?
                .ends_with(&format!("@sha256:{}", text(&pins["image_digest"])?)),
            "Wrong image"
        );
    } else {
        ensure!(adapter["image"].is_null(), "Unexpected image");
    }
    let rates = array(&adapter["rates"])?
        .iter()
        .map(uint)
        .collect::<Result<Vec<_>>>()?;
    let hold = uint(&adapter["hold_seconds"])?;
    ensure!(
        match stage {
            "setup_smoke" => rates == [1] && hold == profile::RAMP_STEP_SECONDS,
            "rate_ramp" => rates == profile::RAMP_RATES && hold == profile::RAMP_STEP_SECONDS,
            "fixed_rate" =>
                rates.len() == 1
                    && profile::RAMP_RATES.contains(&rates[0])
                    && hold == profile::WARMUP_SECONDS + profile::MEASURED_SECONDS,
            "scaling_ramp" =>
                !rates.is_empty()
                    && profile::RAMP_RATES.starts_with(&rates)
                    && hold == profile::SCALING_STEP_SECONDS,
            _ => false,
        },
        "Wrong rate schedule or hold duration"
    );
    new_directory(output)?;
    let mut inv = Inventory {
        root: output,
        plan: &p,
        role,
        producer: format!("{role}-{stage}"),
        refs: Vec::new(),
    };
    let raw = dir.join("evidence");
    let nodes = session_nodes(&mut inv, &raw, stage)?;
    let mut sustained = None;
    let pytest_exit = match fs::read_to_string(dir.join("pytest.exit")) {
        Ok(code) => code.trim().parse::<u8>()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e.into()),
    };
    ensure!(
        pytest_exit == 0 || (pytest_exit == 1 && stage != "setup_smoke"),
        "Unexpected pytest exit {pytest_exit} for {role} {stage}"
    );
    if stage != "setup_smoke" {
        let rows = json_lines(&dir.join("capacity.jsonl"))?.collect::<Result<Vec<_>>>()?;
        let finals = rows
            .iter()
            .filter(|v| v["stage"] == "final")
            .collect::<Vec<_>>();
        let summaries = rows
            .iter()
            .filter(|v| v["stage"] == "summary")
            .collect::<Vec<_>>();
        let [summary] = summaries[..] else {
            eyre::bail!("Expected exactly one capacity summary")
        };
        let problems = array(&summary["state_problems"])?.len();
        let converged = summary["converged_lfbs"]
            .as_bool()
            .ok_or_else(|| eyre!("Missing convergence result"))?;
        let failed = finals
            .iter()
            .filter(|r| r["ok"] == false)
            .map(|r| &r["phase"])
            .collect::<Vec<_>>();
        let stalled = !summary["drain_stall"].is_null();
        let broken = !failed.is_empty() || stalled || !converged;
        ensure!(
            summary["stalled_or_broken"] == broken,
            "Inconsistent capacity summary"
        );
        let product_failure = broken || problems > 0;
        ensure!(
            pytest_exit == 0 || product_failure,
            "Pytest failed without a capacity failure"
        );
        if product_failure {
            inv.add("harness", "capacity_failure", json!({"stage":stage,"pytest_exit":pytest_exit,
                "failed_steps":failed,"state_problems":problems,"drain_stalled":stalled,"converged":converged}))?;
        }
        ensure!(
            !finals.is_empty()
                && (finals.len() == rates.len()
                    || (finals.len() < rates.len()
                        && finals.last().is_some_and(|row| row["ok"] == false))),
            "Missing or extra capacity steps"
        );
        let mut windows = Vec::new();
        let mut prev = 0.;
        for (row, r) in finals.iter().zip(rates) {
            let rate = r;
            let start = seconds(&row["started"])?;
            let end = seconds(&row["ended"])?;
            let hold = hold as f64;
            ensure!(
                row["phase"] == format!("mix@{rate}")
                    && seconds(&row["rate_target"])? == rate as f64
                    && row["ok"].is_boolean()
                    && seconds(&row["hold_seconds"])? == hold
                    && start >= prev
                    && end - start >= hold - 1.0,
                "Invalid step at {rate}/s"
            );
            prev = end;
            let valid = row["valid"]
                .as_bool()
                .ok_or_else(|| eyre!("Step validity unknown"))?;
            if stage == "rate_ramp" {
                let pressure = !array(&row["pressure"])?.is_empty();
                inv.add("harness","ramp_step",json!({"rate":rate.to_string(),"pressure":pressure,"submitter_on_target":valid,"ok":row["ok"]}))?;
                if valid && !pressure && !product_failure {
                    sustained = Some(rate);
                }
            } else {
                ensure!(valid || product_failure, "Submitter behind at {rate}/s");
                if valid {
                    windows.push((rate, start, end.min(start + hold)));
                }
            }
        }
        match stage {
            "rate_ramp" => (),
            "fixed_rate" => fixed(&mut inv, dir, &nodes, finals[0], summary)?,
            "scaling_ramp" => scaling(&mut inv, &raw, &nodes, &windows)?,
            _ => unreachable!(),
        }
    }
    exclusive(
        &output.join("index.json"),
        &encoded(&json!({"records":inv.refs}))?,
        true,
    )?;
    Ok(json!({"role":role,"stage":stage,"observations":inv.refs.len(),"sustained":sustained}))
}
