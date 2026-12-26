use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use casper_soak::{array, artifact, file_hash, hash, manifest, object, parse, text};
use eyre::{ensure, eyre, Result};
use serde_json::{json, Value};

pub const PROFILE: &str = "replay-pressure";
pub const SUITE_REVISION: &str = "54f89b684fb64aa0357e23d266d734782f17cb62";
pub const EVIDENCE_SUITE: &str = "407bf1ed5da795ffe20b4031a8a6f49fcdedc58b";
pub const RAMP_RATES: &[u64] = &[1, 2, 3, 4, 6, 8];
pub const RAMP_STEP_SECONDS: u64 = 600;
pub const SCALING_STEP_SECONDS: u64 = 900;
pub const WARMUP_SECONDS: u64 = 600;
pub const MEASURED_SECONDS: u64 = 3600;
pub const DRAIN_SECONDS: u64 = 600;
pub const CANDIDATE_SLOPE_LIMIT: f64 = 1.2;
pub const BASELINE_SLOPE_LIMIT: f64 = 1.8;
pub const MIN_DISTINCT_N: usize = 4;
pub const MIN_N_SPAN: u64 = 8;
pub const FIXED_COST_FACTOR: f64 = 5.0;
pub const ALIN_SERIES: &[&str] = &[
    "v7.linearizer.alin-holds",
    "finalizer.commit.alin-violations",
];
pub const ROLES: &[&str] = &["candidate", "baseline"];
pub const HARNESS_NODE: &str = "harness";
pub const SESSIONS: &[&str] = &["setup_smoke", "rate_ramp", "fixed_rate", "scaling_ramp"];
pub const SEAL_MODE: &str = "seal-interning";
pub const SEAL_SESSIONS: &[&str] = &["setup_smoke", "rate_ramp", "fixed_rate"];
pub const SEAL_KIND: &str = "seal";
pub const PERFORMANCE_COMMITS: &[&str] = &[
    "9482dc11c7125d53f2f7b63aeb123e853002a4c7",
    "e5e178df76c25fe4742cc5736b808dc3ff4d01ee",
    "c1f93b1f3aed8bb1b1bb479a6185d2f3a55cbdbf",
];
pub const GAIN_LIMIT: f64 = 1.0 / 15.0;
pub const MIN_REPLAYED_BLOCKS: usize = 500;
pub const BOOTSTRAP_RESAMPLES: usize = 2000;
const KINDS: &[&str] = &[
    "ceremony",
    "identity",
    "smoke",
    "capacity_failure",
    "ramp_step",
    "fixed_run",
    "alin",
    "scaling_sample",
    "cross_build",
    "replay_block",
];
const SEAL_ONLY_KINDS: &[&str] = &["cross_build", "replay_block"];
const FIXED_COUNTS: &[&str] = &[
    "accepted",
    "finalized",
    "refused",
    "abandoned",
    "expired",
    "unsettled",
    "refusal_attempts",
    "resubmissions",
    "finalization_p95_ms",
    "finalization_samples",
    "lfb_stalls",
];
const STAGES: &[&str] = &["branches_ns", "conflicts_map_ns", "rejection_options_ns"];

pub fn identity() -> Value {
    let sources = [
        (
            "scripts/casper-soak/src/bin/replay_capture/mod.rs",
            include_bytes!("../bin/replay_capture/mod.rs").as_slice(),
        ),
        (
            "scripts/casper-soak/run-replay-pressure.sh",
            include_bytes!("../../run-replay-pressure.sh").as_slice(),
        ),
        (
            "scripts/casper-soak/src/profiles/replay_pressure.rs",
            include_bytes!("replay_pressure.rs").as_slice(),
        ),
        (
            "scripts/casper-soak/src/bin/casper-replay-pressure.rs",
            include_bytes!("../bin/casper-replay-pressure.rs").as_slice(),
        ),
        (
            "scripts/casper-soak/src/lib.rs",
            include_bytes!("../lib.rs").as_slice(),
        ),
        (
            "scripts/casper-soak/src/manifest.rs",
            include_bytes!("../manifest.rs").as_slice(),
        ),
    ];
    let digests: BTreeMap<_, _> = sources.into_iter().map(|(p, b)| (p, hash(b))).collect();
    json!({"profile_id":PROFILE,"profile_digest":digests["scripts/casper-soak/src/profiles/replay_pressure.rs"],"source_digests":digests,"version":env!("CARGO_PKG_VERSION")})
}
fn id(v: &Value) -> Result<&str> {
    let s = text(v)?;
    ensure!(
        !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control),
        "An identity is invalid."
    );
    Ok(s)
}
fn dec(v: &Value) -> Result<u64> { manifest::decimal(v) }
fn flag(v: &Value) -> Result<bool> {
    v.as_bool()
        .ok_or_else(|| eyre!("A Boolean value is required."))
}
fn constant(v: &Value, expected: u64, name: &str) -> Result<()> {
    ensure!(
        dec(v)? == expected,
        "The {name} differs from the ratified design."
    );
    Ok(())
}
fn ids(v: &Value) -> Result<BTreeSet<String>> {
    let list = array(v)?;
    let set: BTreeSet<_> = list
        .iter()
        .map(|x| id(x).map(str::to_owned))
        .collect::<Result<_>>()?;
    ensure!(set.len() == list.len(), "A node list repeats an identity.");
    Ok(set)
}
pub fn seal_mode(p: &Value) -> Result<bool> {
    match &p["mode"] {
        Value::Null => Ok(false),
        v if v == SEAL_MODE => Ok(true),
        _ => Err(eyre!("The profile mode is unsupported.")),
    }
}
pub fn sessions(p: &Value) -> Result<&'static [&'static str]> {
    Ok(if seal_mode(p)? {
        SEAL_SESSIONS
    } else {
        SESSIONS
    })
}
fn other(role: &str) -> &'static str {
    if role == "candidate" {
        "baseline"
    } else {
        "candidate"
    }
}
pub fn required_nodes(p: &Value) -> Result<BTreeSet<String>> {
    let mut nodes = ids(&p["nodes"]["validators"])?;
    nodes.insert(id(&p["nodes"]["readonly"])?.to_owned());
    Ok(nodes)
}
pub fn all_nodes(p: &Value) -> Result<BTreeSet<String>> {
    let mut nodes = required_nodes(p)?;
    nodes.insert(id(&p["nodes"]["boot"])?.to_owned());
    Ok(nodes)
}
pub fn plan(p: &Value) -> Result<()> {
    ensure!(
        p["schema_version"] == 1 && p["profile_id"] == PROFILE,
        "The replay-pressure plan schema differs."
    );
    id(&p["run_id"])?;
    let provider = text(&p["provider"])?;
    ensure!(
        ["docker", "subprocess"].contains(&provider),
        "The provider is invalid."
    );
    dec(&p["seed"])?;
    manifest::hex(&p["profile_digest"], 64)?;
    manifest::hex(&p["profile_binary_digest"], 64)?;
    for (path, digest) in object(&p["source_digests"])? {
        id(&Value::String(path.clone()))?;
        manifest::hex(digest, 64)?;
    }
    ensure!(
        p["suite"]["revision"] == SUITE_REVISION
            || (!seal_mode(p)? && p["suite"]["revision"] == EVIDENCE_SUITE),
        "The integration suite revision is unsupported."
    );
    manifest::hex(&p["suite"]["stock_conf_sha256"], 64)?;
    let roles = object(&p["roles"])?;
    ensure!(
        roles.len() == 2 && ROLES.iter().all(|r| roles.contains_key(*r)),
        "The plan needs exactly the candidate and baseline roles."
    );
    for role in ROLES {
        let r = &p["roles"][*role];
        manifest::hex(&r["node_revision"], 40)?;
        for field in [
            "node_binary_sha256",
            "deploy_queue_binary_sha256",
            "configuration_sha256",
        ] {
            manifest::hex(&r[field], 64)?;
        }
        if provider == "docker" {
            manifest::hex(&r["image_digest"], 64)?;
        } else {
            ensure!(
                r["image_digest"].is_null(),
                "A subprocess role cannot pin an image."
            );
        }
    }
    let stock = &p["suite"]["stock_conf_sha256"];
    let seal = seal_mode(p)?;
    if seal {
        ensure!(
            p["roles"]["baseline"]["configuration_sha256"]
                == p["roles"]["candidate"]["configuration_sha256"]
                && p["roles"]["candidate"]["configuration_sha256"] != *stock,
            "Both roles must use the same protocol 7 overlay."
        );
    } else {
        ensure!(
            p["roles"]["baseline"]["configuration_sha256"] == *stock,
            "The baseline must use the stock suite configuration."
        );
        ensure!(
            p["roles"]["candidate"]["configuration_sha256"] != *stock,
            "The candidate must use the protocol 7 overlay."
        );
    }
    let labelled: &[&str] = if seal { ROLES } else { &["candidate"] };
    for role in labelled {
        ensure!(
            p["roles"][*role]["casper_protocol_version"] == "7"
                && p["roles"][*role]["accounting_authority_version"] == "8",
            "The {role} labels differ from protocol 7 and accounting authority 8."
        );
    }
    if seal {
        let revert = &p["revert"];
        manifest::hex(&revert["commit"], 40)?;
        ensure!(
            revert["commit"] == p["roles"]["baseline"]["node_revision"],
            "The baseline must be the revert commit."
        );
        let reverts: Vec<&str> = array(&revert["reverts"])?
            .iter()
            .map(text)
            .collect::<Result<_>>()?;
        ensure!(
            reverts == PERFORMANCE_COMMITS,
            "The revert must cover exactly the performance commits."
        );
        ids(&revert["changed_files"])?;
        ensure!(
            !ids(&revert["performance_files"])?.is_empty(),
            "The performance files are empty."
        );
    }
    let validators = ids(&p["nodes"]["validators"])?;
    ensure!(validators.len() == 4, "The topology needs four validators.");
    ensure!(
        all_nodes(p)?.len() == 6 && !all_nodes(p)?.contains(HARNESS_NODE),
        "The topology needs one boot node and one readonly node with unique identities."
    );
    let w = &p["workload"];
    ensure!(
        w["test"] == "test_capacity_ramp" && w["workload"] == "mix" && w["resubmit"] == "1",
        "The workload differs from the ratified capacity mix."
    );
    ensure!(dec(&w["contracts"])? >= 1, "The contract count is invalid.");
    ensure!(
        w["mix"].is_null() || !text(&w["mix"])?.trim().is_empty(),
        "The workload mix is invalid."
    );
    let kinds = array(&w["kinds"])?;
    ensure!(!kinds.is_empty(), "The workload kinds are empty.");
    ensure!(
        !seal || kinds.iter().any(|k| k["kind"] == SEAL_KIND),
        "The seal-interning mode needs the seal workload kind."
    );
    let mut seen = BTreeSet::new();
    for k in kinds {
        ensure!(
            seen.insert(id(&k["kind"])?.to_owned()),
            "A workload kind repeats."
        );
        dec(&k["phlo_limit"])?;
        dec(&k["phlo_price"])?;
    }
    for role in ROLES {
        dec(&p["shard_policies"][*role]["max_phlo_limit"])?;
        dec(&p["shard_policies"][*role]["min_phlo_price"])?;
    }
    let rates: Vec<u64> = array(&p["ramp"]["rates"])?
        .iter()
        .map(dec)
        .collect::<Result<_>>()?;
    ensure!(
        rates == RAMP_RATES,
        "The rate steps differ from the ratified design."
    );
    constant(&p["ramp"]["step_seconds"], RAMP_STEP_SECONDS, "ramp step")?;
    constant(&p["fixed"]["warmup_seconds"], WARMUP_SECONDS, "warmup")?;
    constant(
        &p["fixed"]["measured_seconds"],
        MEASURED_SECONDS,
        "measured window",
    )?;
    constant(&p["fixed"]["drain_seconds"], DRAIN_SECONDS, "drain")?;
    if seal {
        ensure!(
            p["scaling"].is_null(),
            "The seal-interning mode has no scaling ramp."
        );
    } else {
        constant(
            &p["scaling"]["step_seconds"],
            SCALING_STEP_SECONDS,
            "scaling step",
        )?;
    }
    Ok(())
}
pub fn blocked(p: &Value) -> Result<Vec<String>> {
    let mut reasons = Vec::new();
    for k in array(&p["workload"]["kinds"])? {
        for role in ROLES {
            let policy = &p["shard_policies"][*role];
            if dec(&k["phlo_limit"])? > dec(&policy["max_phlo_limit"])? {
                reasons.push(format!("workload_phlo_limit:{}:{role}", text(&k["kind"])?));
            }
            if dec(&k["phlo_price"])? < dec(&policy["min_phlo_price"])? {
                reasons.push(format!("workload_phlo_price:{}:{role}", text(&k["kind"])?));
            }
        }
    }
    if seal_mode(p)? {
        let performance = ids(&p["revert"]["performance_files"])?;
        let changed = ids(&p["revert"]["changed_files"])?;
        if changed.is_empty() {
            reasons.push("revert_empty".to_owned());
        }
        for file in changed.difference(&performance) {
            reasons.push(format!("revert_extra_file:{file}"));
        }
    }
    Ok(reasons)
}
pub fn prepare(p: &Value) -> Result<Value> {
    plan(p)?;
    let own = identity();
    ensure!(
        own["profile_digest"] == p["profile_digest"]
            && p["profile_binary_digest"] == file_hash(&std::env::current_exe()?)?,
        "The profile source or executable differs."
    );
    ensure!(
        own["source_digests"] == p["source_digests"],
        "A compiled source differs."
    );
    Ok(p.clone())
}
fn session(p: &Value) -> Result<Value> {
    Ok(
        json!({"genesis_ceremony":{"fresh_data":true},"identity_capture":{"nodes":all_nodes(p)?},"setup_smoke":{"required_nodes":required_nodes(p)?}}),
    )
}
pub fn generate(p: &Value) -> Result<Value> {
    plan(p)?;
    let reasons = blocked(p)?;
    let mut stages = Vec::new();
    if reasons.is_empty() && seal_mode(p)? {
        let readonly = id(&p["nodes"]["readonly"])?;
        stages.push(json!({"stage":"preflight","roles":ROLES,"revert":p["revert"]}));
        for role in ROLES {
            stages.push(json!({"stage":"setup_smoke","role":role,"session":session(p)?}));
            stages.push(json!({"stage":"rate_ramp","role":role,"session":session(p)?,"rates":p["ramp"]["rates"],"step_seconds":p["ramp"]["step_seconds"]}));
        }
        for role in ROLES {
            stages.push(json!({"stage":"fixed_rate","role":role,"session":session(p)?,"rate":"shared","warmup_seconds":p["fixed"]["warmup_seconds"],"measured_seconds":p["fixed"]["measured_seconds"],"drain_seconds":p["fixed"]["drain_seconds"],"observer":{"node":readonly,"binary_role":other(role)}}));
        }
        for role in ROLES {
            stages.push(json!({"stage":"l1_sweep","role":role}));
        }
    } else if reasons.is_empty() {
        stages.push(json!({"stage":"preflight","roles":ROLES}));
        for role in ROLES {
            stages.push(json!({"stage":"setup_smoke","role":role,"session":session(p)?}));
            stages.push(json!({"stage":"rate_ramp","role":role,"session":session(p)?,"rates":p["ramp"]["rates"],"step_seconds":p["ramp"]["step_seconds"]}));
        }
        for role in ROLES {
            stages.push(json!({"stage":"fixed_rate","role":role,"session":session(p)?,"rate":"shared","warmup_seconds":p["fixed"]["warmup_seconds"],"measured_seconds":p["fixed"]["measured_seconds"],"drain_seconds":p["fixed"]["drain_seconds"]}));
        }
        for role in ROLES {
            stages.push(json!({"stage":"scaling_ramp","role":role,"session":session(p)?,"rates":"ramp rates up to the shared rate","step_seconds":p["scaling"]["step_seconds"]}));
        }
    }
    Ok(
        json!({"profile_id":PROFILE,"run_id":p["run_id"],"provider":p["provider"],"scenario_verdict":if reasons.is_empty() {"ready"} else {"blocked"},"blocked_reasons":reasons,"node_launch_count":0,"stages":stages}),
    )
}
fn payload(p: &Value, role: &str, kind: &str, node: &str, v: &Value) -> Result<()> {
    object(v)?;
    let seal = seal_mode(p)?;
    ensure!(
        (seal || !SEAL_ONLY_KINDS.contains(&kind)) && !(seal && kind == "scaling_sample"),
        "The observation kind is unsupported in this mode."
    );
    let node_level = [
        "identity",
        "alin",
        "scaling_sample",
        "cross_build",
        "replay_block",
    ]
    .contains(&kind);
    if node_level {
        let nodes = match kind {
            "identity" => all_nodes(p)?,
            "cross_build" => BTreeSet::from([id(&p["nodes"]["readonly"])?.to_owned()]),
            "replay_block" => ids(&p["nodes"]["validators"])?,
            _ => required_nodes(p)?,
        };
        ensure!(
            nodes.contains(node),
            "The observation node is not in the plan."
        );
    } else {
        ensure!(
            node == HARNESS_NODE,
            "A role-level observation must come from the harness."
        );
    }
    if ["ceremony", "identity", "smoke"].contains(&kind) {
        ensure!(
            sessions(p)?.contains(&text(&v["stage"])?),
            "The session stage is unsupported."
        );
    }
    match kind {
        "ceremony" => {
            let status = text(&v["status"])?;
            ensure!(
                ["completed", "failed"].contains(&status),
                "The ceremony status is unsupported."
            );
            if status == "completed" {
                manifest::hex(&v["genesis_hash"], 64)?;
            } else {
                ensure!(
                    v["genesis_hash"].is_null(),
                    "A failed ceremony has no genesis."
                );
            }
        }
        "identity" => {
            dec(&v["ready_status"])?;
            for field in ["casper_protocol_version", "accounting_authority_version"] {
                if !v[field].is_null() {
                    dec(&v[field])?;
                }
            }
            for field in ["node_binary_sha256", "configuration_sha256", "genesis_hash"] {
                manifest::hex(&v[field], 64)?;
            }
        }
        "smoke" => {
            flag(&v["deploys_terminal"])?;
            ids(&v["lfb_advanced_nodes"])?;
            ids(&v["telemetry_nodes"])?;
        }
        "capacity_failure" => {
            ensure!(
                p["suite"]["revision"] == EVIDENCE_SUITE
                    && matches!(
                        text(&v["stage"])?,
                        "rate_ramp" | "fixed_rate" | "scaling_ramp"
                    ),
                "Unexpected capacity failure stage"
            );
            ensure!(
                !array(&v["failed_steps"])?.is_empty()
                    || v["state_problems"].as_u64().is_some_and(|n| n > 0)
                    || flag(&v["drain_stalled"])?
                    || !flag(&v["converged"])?,
                "Empty capacity failure"
            );
        }
        "ramp_step" => {
            ensure!(
                RAMP_RATES.contains(&dec(&v["rate"])?),
                "The ramp rate is not a planned step."
            );
            flag(&v["submitter_on_target"])?;
            flag(&v["pressure"])?;
        }
        "fixed_run" => {
            dec(&v["rate"])?;
            for field in ["warmup_seconds", "measured_seconds", "drain_seconds"] {
                dec(&v[field])?;
            }
            for field in FIXED_COUNTS {
                if p["suite"]["revision"] == EVIDENCE_SUITE
                    && v[*field].is_null()
                    && (*field == "lfb_stalls"
                        || (*field == "finalization_p95_ms" && v["finalization_samples"] == "0"))
                {
                    continue;
                }
                dec(&v[*field])?;
            }
            flag(&v["drain_converged"])?;
        }
        "alin" => {
            ensure!(
                ALIN_SERIES.contains(&text(&v["series"])?),
                "The A-LIN series is unsupported."
            );
            for field in ["samples", "increase", "resets"] {
                dec(&v[field])?;
            }
        }
        "scaling_sample" => {
            dec(&v["rate"])?;
            dec(&v["position"])?;
            dec(&v["n"])?;
            if role == "candidate" {
                ensure!(dec(&v["time_ns"])? >= 1, "A sample time must be positive.");
            } else {
                let total: u128 = STAGES
                    .iter()
                    .map(|s| dec(&v[*s]).map(u128::from))
                    .sum::<Result<_>>()?;
                ensure!(total >= 1, "A sample time must be positive.");
                manifest::hex(&v["scope_anchor"], 64)?;
                dec(&v["block_count"])?;
            }
        }
        "cross_build" => {
            manifest::hex(&v["observer_binary_sha256"], 64)?;
            for field in ["blocks_validated", "replay_mismatches", "invalid_blocks"] {
                dec(&v[field])?;
            }
            flag(&v["lfb_followed"])?;
            if !v["first_mismatch"].is_null() {
                manifest::hex(&v["first_mismatch"]["block_hash"], 64)?;
                id(&v["first_mismatch"]["field"])?;
            }
        }
        "replay_block" => {
            manifest::hex(&v["block_hash"], 64)?;
            ensure!(dec(&v["deploys"])? >= 1, "A replayed block needs a deploy.");
            dec(&v["seal_spans"])?;
            ensure!(
                dec(&v["seal_attribution_ns"])? <= dec(&v["envelope_ns"])?,
                "The seal-attribution time exceeds the envelope time."
            );
        }
        _ => return Err(eyre!("The observation kind is unsupported.")),
    }
    Ok(())
}
pub fn collect(p: &Value, root: &Path, references: &[Value]) -> Result<Value> {
    plan(p)?;
    ensure!(
        references.len() <= 100_000,
        "The transport inventory exceeds its bound."
    );
    let mut observations = Vec::new();
    let mut rejected = Vec::new();
    let mut duplicates = Vec::new();
    let mut records = BTreeSet::new();
    let mut events = BTreeMap::new();
    let mut sequences: BTreeMap<String, u64> = BTreeMap::new();
    for reference in references {
        let attempt = (|| -> Result<()> {
            let mut v = parse(&artifact(root, reference)?)?;
            ensure!(v["schema_version"] == 1, "The observation schema differs.");
            for field in ["run_id", "record_id", "event_id", "producer", "node_id"] {
                id(&v[field])?;
            }
            let role = text(&v["role"])?;
            ensure!(
                ROLES.contains(&role),
                "The observation role is unsupported."
            );
            let kind = text(&v["event_kind"])?;
            ensure!(
                KINDS.contains(&kind),
                "The observation kind is unsupported."
            );
            ensure!(
                records.insert(id(&v["record_id"])?.to_owned()),
                "A transport identity is duplicated."
            );
            ensure!(
                reference["capture_state"] == "captured"
                    && reference["producer"] == v["producer"]
                    && reference["observation_ids"] == json!([v["record_id"]]),
                "The transport association differs."
            );
            let sequence = dec(&v["producer_sequence"])?;
            let producer = id(&v["producer"])?.to_owned();
            let event = json!([producer, v["event_id"]]).to_string();
            let mut canonical = v.clone();
            canonical
                .as_object_mut()
                .ok_or_else(|| eyre!("The observation is not an object."))?
                .remove("record_id");
            if let Some(old) = events.get(&event) {
                ensure!(old == &canonical, "An event has conflicting copies.");
                duplicates.push(reference.clone());
                return Ok(());
            }
            events.insert(event, canonical);
            ensure!(
                sequences.get(&producer).is_none_or(|s| *s < sequence),
                "The producer sequence regressed."
            );
            sequences.insert(producer, sequence);
            if v["run_id"] != p["run_id"] {
                rejected.push(json!({"source":reference,"fatal":false,"reason":"The observation belongs to another run."}));
                return Ok(());
            }
            match text(&v["presence"])? {
                "observed" => {
                    ensure!(
                        v["reason"].is_null(),
                        "An observed payload cannot have an unknown reason."
                    );
                    payload(p, role, kind, id(&v["node_id"])?, &v["payload"])?;
                }
                "missing" | "error" => {
                    ensure!(v["payload"].is_null(), "An unknown payload must be null.");
                    id(&v["reason"])?;
                }
                _ => return Err(eyre!("The observation presence is unsupported.")),
            }
            v["raw_artifact"] = reference.clone();
            observations.push(v);
            Ok(())
        })();
        if let Err(error) = attempt {
            rejected.push(json!({"source":reference,"fatal":true,"reason":error.to_string()}));
        }
    }
    Ok(
        json!({"observations":observations,"rejected_observations":rejected,"duplicate_sources":duplicates}),
    )
}

#[derive(Clone, Debug)]
pub struct Sample {
    pub id: String,
    pub rate: u64,
    pub n: u64,
    pub time: f64,
    pub stages: Vec<f64>,
}
pub struct Fit {
    pub slope: f64,
    pub intercept: f64,
    pub r_squared: Option<f64>,
}
pub fn fit(points: &[(f64, f64)]) -> Option<Fit> {
    if points.len() < 2 {
        return None;
    }
    let count = points.len() as f64;
    let mx = points.iter().map(|p| p.0).sum::<f64>() / count;
    let my = points.iter().map(|p| p.1).sum::<f64>() / count;
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    if sxx <= 0.0 {
        return None;
    }
    let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let slope = sxy / sxx;
    let intercept = my - slope * mx;
    let total: f64 = points.iter().map(|p| (p.1 - my).powi(2)).sum();
    let residual: f64 = points
        .iter()
        .map(|p| (p.1 - intercept - slope * p.0).powi(2))
        .sum();
    let r_squared = (total > f64::EPSILON * count).then(|| 1.0 - residual / total);
    Some(Fit {
        slope,
        intercept,
        r_squared,
    })
}
fn log_points(samples: &[&Sample]) -> Vec<(f64, f64)> {
    samples
        .iter()
        .map(|s| ((s.n as f64).ln(), s.time.ln()))
        .collect()
}
pub fn spread(samples: &[&Sample]) -> bool {
    let ns: BTreeSet<u64> = samples.iter().map(|s| s.n).filter(|n| *n > 0).collect();
    match (ns.first(), ns.last()) {
        (Some(low), Some(high)) => {
            ns.len() >= MIN_DISTINCT_N && *high >= low.saturating_mul(MIN_N_SPAN)
        }
        _ => false,
    }
}
fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    })
}
pub fn meets(role: &str, slope: f64) -> bool {
    if role == "candidate" {
        slope <= CANDIDATE_SLOPE_LIMIT
    } else {
        slope >= BASELINE_SLOPE_LIMIT
    }
}
fn number(x: f64) -> Value { serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number) }
fn sensitivity(role: &str, range: &[&Sample], slope: f64, by_step: bool) -> Value {
    let groups: Vec<String> = if by_step {
        range
            .iter()
            .map(|s| s.rate.to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    } else {
        range.iter().map(|s| s.id.clone()).collect()
    };
    let limit = meets(role, slope);
    let mut low: Option<(f64, String)> = None;
    let mut high: Option<(f64, String)> = None;
    let mut flags = Vec::new();
    for group in &groups {
        let rest: Vec<&Sample> = range
            .iter()
            .copied()
            .filter(|s| {
                if by_step {
                    s.rate.to_string() != *group
                } else {
                    s.id != *group
                }
            })
            .collect();
        if !spread(&rest) {
            flags.push(json!({"omitted":group,"reason":"spread_rule","slope":null}));
            continue;
        }
        let Some(f) = fit(&log_points(&rest)) else {
            flags.push(json!({"omitted":group,"reason":"no_fit","slope":null}));
            continue;
        };
        if low.as_ref().is_none_or(|(v, _)| f.slope < *v) {
            low = Some((f.slope, group.clone()));
        }
        if high.as_ref().is_none_or(|(v, _)| f.slope > *v) {
            high = Some((f.slope, group.clone()));
        }
        if meets(role, f.slope) != limit {
            flags.push(json!({"omitted":group,"reason":"limit_crossed","slope":number(f.slope)}));
        }
    }
    json!({"omission":if by_step {"rate_step"} else {"sample"},"smallest_slope":low.as_ref().map(|(v,_)| number(*v)),"smallest_slope_omitted":low.map(|(_,g)| g),"largest_slope":high.as_ref().map(|(v,_)| number(*v)),"largest_slope_omitted":high.map(|(_,g)| g),"flags":flags})
}
pub fn scaling_fit(role: &str, samples: &[Sample]) -> Value {
    let mut reasons: Vec<String> = Vec::new();
    let positive: Vec<&Sample> = samples.iter().filter(|s| s.n > 0).collect();
    let mut range: Vec<&Sample> = positive.clone();
    let mut fixed_cost = Value::Null;
    if role == "baseline" {
        let zero = median(
            samples
                .iter()
                .filter(|s| s.n == 0)
                .map(|s| s.time)
                .collect(),
        );
        match zero {
            None => reasons.push("baseline_zero_control_missing".into()),
            Some(control) => {
                let ns: BTreeSet<u64> = positive.iter().map(|s| s.n).collect();
                let start = ns.iter().copied().find(|n| {
                    median(
                        positive
                            .iter()
                            .filter(|s| s.n == *n)
                            .map(|s| s.time)
                            .collect(),
                    )
                    .is_some_and(|m| m >= FIXED_COST_FACTOR * control)
                });
                fixed_cost = json!({"zero_median_ns":number(control),"factor":number(FIXED_COST_FACTOR),"smallest_positive_n":ns.first(),"fit_start_n":start});
                match start {
                    Some(start) => range.retain(|s| s.n >= start),
                    None => {
                        reasons.push("fixed_cost_rule".into());
                        range.clear();
                    }
                }
            }
        }
    }
    let ns: BTreeSet<u64> = range.iter().map(|s| s.n).collect();
    let mut out = json!({"role":role,"verdict":"incomplete","reasons":[],"sample_count":range.len(),"zero_samples":samples.iter().filter(|s| s.n == 0).count(),"n_min":ns.first(),"n_max":ns.last(),"distinct_n":ns.len(),"fixed_cost":fixed_cost,"slope":null,"intercept":null,"r_squared":null,"meets_limit":null,"stage_slopes":null,"residuals":[],"sensitivity":[]});
    if reasons.is_empty() && !spread(&range) {
        reasons.push("spread_rule".into());
    }
    let fitted = if reasons.is_empty() {
        fit(&log_points(&range))
    } else {
        None
    };
    if reasons.is_empty() && fitted.is_none() {
        reasons.push("no_fit".into());
    }
    if let Some(f) = fitted {
        out["verdict"] = "fitted".into();
        out["slope"] = number(f.slope);
        out["intercept"] = number(f.intercept);
        out["r_squared"] = f.r_squared.map_or(Value::Null, number);
        out["meets_limit"] = meets(role, f.slope).into();
        out["residuals"] = json!(range
            .iter()
            .map(|s| json!({"sample":s.id,"rate":s.rate,"n":s.n,"residual":number(s.time.ln() - f.intercept - f.slope * (s.n as f64).ln())}))
            .collect::<Vec<_>>());
        out["sensitivity"] = json!([
            sensitivity(role, &range, f.slope, false),
            sensitivity(role, &range, f.slope, true)
        ]);
        if role == "baseline" {
            let mut stages = json!({});
            for (index, stage) in STAGES.iter().enumerate() {
                let points: Option<Vec<(f64, f64)>> = range
                    .iter()
                    .map(|s| {
                        let t = s.stages.get(index).copied().unwrap_or(0.0);
                        (t > 0.0).then(|| ((s.n as f64).ln(), t.ln()))
                    })
                    .collect();
                stages[*stage] = points
                    .and_then(|p| fit(&p))
                    .map_or(Value::Null, |f| number(f.slope));
            }
            out["stage_slopes"] = stages;
        }
    }
    out["reasons"] = json!(reasons);
    out
}
fn flagged(fit: &Value) -> bool {
    fit["sensitivity"].as_array().is_some_and(|checks| {
        checks
            .iter()
            .any(|c| c["flags"].as_array().is_some_and(|f| !f.is_empty()))
    })
}
pub fn classify(p: &Value, c: &Value) -> Result<Value> {
    plan(p)?;
    let reasons = blocked(p)?;
    let mut out = json!({"schema_version":1,"profile_id":PROFILE,"run_id":p["run_id"],"provider":p["provider"],"node_launch_count":0,"outcome":"blocked","candidate_qualification":"blocked","blocked_reasons":reasons,"missing_observations":[],"product_failures":[],"baseline_failures":[],"rejected_observations":c["rejected_observations"],"duplicate_sources":c["duplicate_sources"],"shared_rate":null,"roles":{},"alin":[],"scaling":{"verdict":"incomplete","candidate":null,"baseline":null,"flagged":false,"review_required":false,"closes_issue_24":false}});
    let seal = seal_mode(p)?;
    if seal {
        out["scaling"] = Value::Null;
        out["gain"] = json!({"verdict":"incomplete"});
    }
    let mut blocked_reasons = reasons;
    let mut missing: Vec<String> = Vec::new();
    let mut failures: Vec<Value> = Vec::new();
    let mut baseline_failures: Vec<Value> = Vec::new();
    let mut rejected = array(&c["rejected_observations"])?.clone();
    if !blocked_reasons.is_empty() {
        return Ok(out);
    }
    let observations = array(&c["observations"])?;
    let mut by: BTreeMap<(String, String), Vec<&Value>> = BTreeMap::new();
    for v in observations {
        let key = (
            text(&v["role"])?.to_owned(),
            text(&v["event_kind"])?.to_owned(),
        );
        if v["presence"] == "observed" {
            by.entry(key).or_default().push(v);
        } else {
            missing.push(format!(
                "{}:{}:{}:{}",
                key.1,
                key.0,
                text(&v["node_id"])?,
                text(&v["reason"])?
            ));
        }
    }
    let get = |role: &str, kind: &str| -> Vec<&Value> {
        by.get(&(role.to_owned(), kind.to_owned()))
            .cloned()
            .unwrap_or_default()
    };
    let required = required_nodes(p)?;
    let nodes = all_nodes(p)?;
    let ramp_failed = |role: &str| {
        get(role, "capacity_failure")
            .iter()
            .any(|r| r["payload"]["stage"] == "rate_ramp")
    };
    let stopped_after_ramp = p["suite"]["revision"] == EVIDENCE_SUITE
        && ROLES.iter().any(|role| {
            let steps = get(role, "ramp_step");
            ramp_failed(role)
                || (steps.len() == RAMP_RATES.len()
                    && !steps.iter().any(|r| {
                        r["payload"]["submitter_on_target"] == true
                            && r["payload"]["pressure"] == false
                    }))
        });
    for role in ROLES {
        let pins = &p["roles"][*role];
        for stage in sessions(p)? {
            let in_stage = |kind: &str| -> Vec<&Value> {
                get(role, kind)
                    .into_iter()
                    .filter(|v| v["payload"]["stage"] == *stage)
                    .collect()
            };
            let ceremony = in_stage("ceremony");
            if stopped_after_ramp
                && matches!(*stage, "fixed_rate" | "scaling_ramp")
                && ceremony.is_empty()
                && in_stage("identity").is_empty()
                && in_stage("smoke").is_empty()
            {
                continue;
            }
            let genesis = match ceremony.as_slice() {
                [one] if one["payload"]["status"] == "completed" => {
                    Some(one["payload"]["genesis_hash"].clone())
                }
                [one] if one["payload"]["status"] == "failed" => {
                    blocked_reasons.push(format!("ceremony_failed:{role}:{stage}"));
                    None
                }
                [] => {
                    blocked_reasons.push(format!("ceremony_unavailable:{role}:{stage}"));
                    None
                }
                _ => {
                    rejected.push(json!({"fatal":true,"reason":format!("The {role} {stage} ceremony has more than one record.")}));
                    None
                }
            };
            let identities = in_stage("identity");
            for node in &nodes {
                let records: Vec<_> = identities
                    .iter()
                    .filter(|v| v["node_id"] == *node)
                    .collect();
                let [record] = records.as_slice() else {
                    blocked_reasons.push(format!("identity_unavailable:{role}:{stage}:{node}"));
                    continue;
                };
                let v = &record["payload"];
                let mut wrong = Vec::new();
                if v["ready_status"] != "200" {
                    wrong.push("not_ready");
                }
                let binary_role = if seal
                    && *stage == "fixed_rate"
                    && node.as_str() == id(&p["nodes"]["readonly"])?
                {
                    other(role)
                } else {
                    role
                };
                if v["node_binary_sha256"] != p["roles"][binary_role]["node_binary_sha256"] {
                    wrong.push("node_binary");
                }
                if v["configuration_sha256"] != pins["configuration_sha256"] {
                    wrong.push("configuration");
                }
                if genesis.as_ref().is_some_and(|g| v["genesis_hash"] != *g) {
                    wrong.push("genesis");
                }
                if *role == "candidate" || seal {
                    if v["casper_protocol_version"] != pins["casper_protocol_version"] {
                        wrong.push("casper_protocol_version");
                    }
                    if v["accounting_authority_version"] != pins["accounting_authority_version"] {
                        wrong.push("accounting_authority_version");
                    }
                }
                for w in wrong {
                    blocked_reasons.push(format!("identity_{w}:{role}:{stage}:{node}"));
                }
            }
            match in_stage("smoke").as_slice() {
                [one] => {
                    let v = &one["payload"];
                    let advanced = ids(&v["lfb_advanced_nodes"])?;
                    let telemetry = ids(&v["telemetry_nodes"])?;
                    if !flag(&v["deploys_terminal"])? {
                        blocked_reasons.push(format!("smoke_deploys_not_terminal:{role}:{stage}"));
                    }
                    for node in &required {
                        if !advanced.contains(node) {
                            blocked_reasons.push(format!("smoke_lfb_stalled:{role}:{stage}:{node}"));
                        }
                        if !telemetry.contains(node) {
                            blocked_reasons
                                .push(format!("smoke_telemetry_missing:{role}:{stage}:{node}"));
                        }
                    }
                }
                [] => blocked_reasons.push(format!("smoke_unavailable:{role}:{stage}")),
                _ => rejected.push(json!({"fatal":true,"reason":format!("The {role} {stage} smoke has more than one record.")})),
            }
        }
    }
    out["blocked_reasons"] = json!(blocked_reasons);
    if rejected.iter().any(|v| v["fatal"] != false) {
        out["outcome"] = "invalid_input".into();
        out["candidate_qualification"] = "invalid_input".into();
        out["rejected_observations"] = json!(rejected);
        return Ok(out);
    }
    if !blocked_reasons.is_empty() {
        out["missing_observations"] = json!(missing);
        return Ok(out);
    }
    let mut sustained: BTreeMap<&str, Option<u64>> = BTreeMap::new();
    for role in ROLES {
        let steps = get(role, "ramp_step");
        let mut table = Vec::new();
        let mut best = None;
        let mut complete = true;
        for rate in RAMP_RATES {
            let records: Vec<_> = steps
                .iter()
                .filter(|v| dec(&v["payload"]["rate"]).ok() == Some(*rate))
                .collect();
            match records.as_slice() {
                [one] => {
                    let v = &one["payload"];
                    let valid = flag(&v["submitter_on_target"])?;
                    let held = valid && !flag(&v["pressure"])? && v["ok"] != false;
                    if held {
                        best = Some(*rate);
                    }
                    table.push(json!({"rate":rate,"valid":valid,"pressure":v["pressure"],"sustained":held}));
                }
                [] => {
                    complete = false;
                    missing.push(format!("ramp_step:{role}:{rate}"));
                    table.push(json!({"rate":rate,"valid":null,"pressure":null,"sustained":null}));
                }
                _ => rejected.push(json!({"fatal":true,"reason":format!("The {role} ramp step {rate} has more than one record.")})),
            }
        }
        if complete && best.is_none() {
            missing.push(format!("ramp:{role}:no_sustained_step"));
        }
        let complete = complete && !ramp_failed(role);
        sustained.insert(role, if complete { best } else { None });
        out["roles"][*role] =
            json!({"ramp":table,"sustained_rate":if complete {json!(best)} else {Value::Null}});
    }
    let shared = match (sustained["candidate"], sustained["baseline"]) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => None,
    };
    out["shared_rate"] = json!(shared);
    for role in ROLES {
        let role_failures = if *role == "candidate" {
            &mut failures
        } else {
            &mut baseline_failures
        };
        match get(role, "fixed_run").as_slice() {
            [one] => {
                let v = &one["payload"];
                if shared.is_some_and(|s| dec(&v["rate"]).ok() != Some(s)) {
                    rejected.push(json!({"source":one["raw_artifact"],"fatal":true,"reason":"The fixed-rate run differs from the shared rate."}));
                }
                if dec(&v["warmup_seconds"])? != WARMUP_SECONDS
                    || dec(&v["measured_seconds"])? != MEASURED_SECONDS
                    || dec(&v["drain_seconds"])? != DRAIN_SECONDS
                {
                    rejected.push(json!({"source":one["raw_artifact"],"fatal":true,"reason":"The fixed-rate phases differ from the plan."}));
                }
                let mut failure = Vec::new();
                if v["lfb_stalls"].is_null() {
                    missing.push(format!("fixed_run:{role}:lfb_stalls"));
                } else if dec(&v["lfb_stalls"])? > 0 {
                    failure.push("lfb_stall");
                }
                if !flag(&v["drain_converged"])? {
                    failure.push("drain_not_converged");
                }
                if dec(&v["finalization_samples"])? == 0 {
                    missing.push(format!("fixed_run:{role}:finalization_samples"));
                }
                for f in failure {
                    role_failures.push(json!({"kind":f,"role":role,"source":one["raw_artifact"]}));
                }
                out["roles"][*role]["fixed_run"] = v.clone();
            }
            [] => missing.push(format!("fixed_run:{role}")),
            _ => rejected.push(json!({"fatal":true,"reason":format!("The {role} fixed-rate run has more than one record.")})),
        }
        let fixed_failures = role_failures.len();
        for record in get(role, "capacity_failure") {
            let details = &record["payload"];
            if details["stage"] == "fixed_rate" && fixed_failures > 0 {
                for item in &mut role_failures[..fixed_failures] {
                    item["details"] = details.clone();
                    item["capacity_source"] = record["raw_artifact"].clone();
                }
            } else {
                role_failures.push(json!({"kind":"capacity_failure","role":role,"details":details,"source":record["raw_artifact"]}));
            }
        }
    }
    let mut alin_out = Vec::new();
    let alin_roles: &[&str] = if seal { ROLES } else { &["candidate"] };
    for role in alin_roles {
        let alin = get(role, "alin");
        let prefix = if *role == "candidate" {
            "alin"
        } else {
            "baseline_alin"
        };
        for node in &required {
            for series in ALIN_SERIES {
                let records: Vec<_> = alin
                    .iter()
                    .filter(|v| v["node_id"] == *node && v["payload"]["series"] == *series)
                    .collect();
                match records.as_slice() {
                [one] => {
                    let v = &one["payload"];
                    if dec(&v["samples"])? == 0 {
                        missing.push(format!("{prefix}:{node}:{series}:no_samples"));
                    } else if dec(&v["increase"])? > 0 {
                        let item = json!({"kind":"alin_event","role":role,"series":series,"node_id":node,"increase":v["increase"],"source":one["raw_artifact"]});
                        if *role == "candidate" {
                            failures.push(item);
                        } else {
                            baseline_failures.push(item);
                        }
                    }
                    let mut entry = json!({"node_id":node,"series":series,"samples":v["samples"],"increase":v["increase"],"resets":v["resets"]});
                    if p["suite"]["revision"] == EVIDENCE_SUITE {
                        for field in ["window_start","window_end","window_values","values","event_times"] {
                            entry[field] = v[field].clone();
                        }
                    }
                    if seal {
                        entry["role"] = json!(role);
                    }
                    alin_out.push(entry);
                }
                [] => missing.push(format!("{prefix}:{node}:{series}")),
                _ => rejected.push(json!({"fatal":true,"reason":format!("The {role} A-LIN series {series} on {node} has more than one record.")})),
            }
            }
        }
    }
    out["alin"] = json!(alin_out);
    if !seal {
        for v in get("baseline", "alin") {
            rejected.push(json!({"source":v["raw_artifact"],"fatal":false,"reason":"A-LIN does not apply to the baseline."}));
        }
    }
    if seal {
        let mut cross = serde_json::Map::new();
        for role in ROLES {
            match get(role, "cross_build").as_slice() {
                [one] => {
                    let v = &one["payload"];
                    if v["observer_binary_sha256"] != p["roles"][other(role)]["node_binary_sha256"] {
                        rejected.push(json!({"source":one["raw_artifact"],"fatal":true,"reason":"The observer binary differs from the other role."}));
                    }
                    if dec(&v["blocks_validated"])? == 0 {
                        missing.push(format!("cross_build:{role}:no_blocks"));
                    }
                    let mut kinds = Vec::new();
                    if dec(&v["replay_mismatches"])? > 0 {
                        kinds.push("replay_mismatch");
                    }
                    if dec(&v["invalid_blocks"])? > 0 {
                        kinds.push("invalid_block");
                    }
                    if !flag(&v["lfb_followed"])? {
                        kinds.push("observer_stall");
                    }
                    for kind in kinds {
                        failures.push(json!({"kind":kind,"role":role,"observer_role":other(role),"first_mismatch":v["first_mismatch"],"source":one["raw_artifact"]}));
                    }
                    cross.insert((*role).to_owned(), v.clone());
                }
                [] => missing.push(format!("cross_build:{role}")),
                _ => rejected.push(json!({"fatal":true,"reason":format!("The {role} cross-build check has more than one record.")})),
            }
        }
        out["cross_build"] = Value::Object(cross);
    }
    let candidate_missing = missing.iter().any(|m| {
        m.starts_with("alin:")
            || m.starts_with("fixed_run:candidate")
            || m.starts_with("cross_build:")
    });
    let qualification = if !failures.is_empty() {
        "non-passing"
    } else if candidate_missing {
        "incomplete"
    } else {
        "qualified"
    };
    if seal {
        let validators = ids(&p["nodes"]["validators"])?;
        let mut blocks: BTreeMap<&str, Vec<[f64; 3]>> = BTreeMap::new();
        for role in ROLES {
            let mut by_block: BTreeMap<String, [f64; 3]> = BTreeMap::new();
            let mut seen = BTreeSet::new();
            let mut nodes = BTreeSet::new();
            for v in get(role, "replay_block") {
                let s = &v["payload"];
                let node = text(&v["node_id"])?.to_owned();
                let block = text(&s["block_hash"])?.to_owned();
                if !seen.insert((node.clone(), block.clone())) {
                    rejected.push(json!({"source":v["raw_artifact"],"fatal":true,"reason":"A replayed block repeats on its node."}));
                    continue;
                }
                nodes.insert(node);
                let row = by_block.entry(block).or_insert([0.0; 3]);
                row[0] += dec(&s["seal_attribution_ns"])? as f64;
                row[1] += dec(&s["envelope_ns"])? as f64;
                row[2] += dec(&s["deploys"])? as f64;
            }
            for node in &validators {
                if !nodes.contains(node) {
                    missing.push(format!("replay_block:{role}:{node}"));
                }
            }
            if by_block.len() < MIN_REPLAYED_BLOCKS {
                missing.push(format!(
                    "replay_block:{role}:blocks:{}<{MIN_REPLAYED_BLOCKS}",
                    by_block.len()
                ));
            }
            blocks.insert(role, by_block.into_values().collect());
        }
        let seed = dec(&p["seed"])?;
        let (c, b) = (&blocks["candidate"], &blocks["baseline"]);
        let seal_ratio = ratio(c, b, 0);
        let replay_ratio = ratio(c, b, 1);
        let seal_interval = bootstrap(seed, c, b, 0);
        let replay_interval = bootstrap(seed ^ 1, c, b, 1);
        if seal_ratio.is_none() || seal_interval.is_none() {
            missing.push("gain:seal_attribution_undefined".to_owned());
        }
        if replay_ratio.is_none() || replay_interval.is_none() {
            missing.push("gain:replay_time_undefined".to_owned());
        }
        let covered = !missing
            .iter()
            .any(|m| m.starts_with("replay_block:") || m.starts_with("gain:"));
        let rates = (sustained["candidate"], sustained["baseline"]);
        let verdict = match (seal_ratio, seal_interval, replay_ratio, rates) {
            (Some(ratio), Some((_, upper)), Some(replay), (Some(rc), Some(rb))) if covered => {
                if qualification == "qualified"
                    && ratio <= GAIN_LIMIT
                    && upper <= GAIN_LIMIT
                    && replay <= 1.0
                    && rc >= rb
                {
                    "faster"
                } else {
                    "not_faster"
                }
            }
            _ => "incomplete",
        };
        let per_role = |rows: &[[f64; 3]]| json!({"blocks":rows.len(),"seal_attribution_ns_per_deploy":per_deploy(rows, 0).map_or(Value::Null, number),"envelope_ns_per_deploy":per_deploy(rows, 1).map_or(Value::Null, number)});
        let interval = |i: Option<(f64, f64)>| {
            i.map_or(Value::Null, |(lo, hi)| json!([number(lo), number(hi)]))
        };
        out["gain"] = json!({"verdict":verdict,"limit":number(GAIN_LIMIT),"resamples":BOOTSTRAP_RESAMPLES,"seal_attribution_ratio":seal_ratio.map_or(Value::Null, number),"seal_attribution_interval":interval(seal_interval),"replay_ratio":replay_ratio.map_or(Value::Null, number),"replay_interval":interval(replay_interval),"candidate":per_role(c),"baseline":per_role(b),"sustained_rates":{"candidate":rates.0,"baseline":rates.1}});
    } else {
        let mut scaling_complete = shared.is_some();
        let mut fits = BTreeMap::new();
        if let Some(shared) = shared {
            let steps: Vec<u64> = RAMP_RATES
                .iter()
                .copied()
                .filter(|r| *r <= shared)
                .collect();
            for role in ROLES {
                let mut samples = Vec::new();
                let mut seen = BTreeSet::new();
                let mut covered: BTreeSet<(u64, String)> = BTreeSet::new();
                for v in get(role, "scaling_sample") {
                    let s = &v["payload"];
                    let rate = dec(&s["rate"])?;
                    if !steps.contains(&rate) {
                        rejected.push(json!({"source":v["raw_artifact"],"fatal":false,"reason":"The sample rate is outside the scaling ramp."}));
                        continue;
                    }
                    let node = text(&v["node_id"])?.to_owned();
                    let sample_id = format!("{node}#{}", dec(&s["position"])?);
                    if !seen.insert(sample_id.clone()) {
                        rejected.push(json!({"source":v["raw_artifact"],"fatal":true,"reason":"A scaling sample position repeats on its node."}));
                        continue;
                    }
                    covered.insert((rate, node));
                    let (time, stages) = if *role == "candidate" {
                        (dec(&s["time_ns"])? as f64, Vec::new())
                    } else {
                        let stages: Vec<f64> = STAGES
                            .iter()
                            .map(|x| dec(&s[*x]).map(|t| t as f64))
                            .collect::<Result<_>>()?;
                        (stages.iter().sum(), stages)
                    };
                    samples.push(Sample {
                        id: sample_id,
                        rate,
                        n: dec(&s["n"])?,
                        time,
                        stages,
                    });
                }
                for rate in &steps {
                    for node in &required {
                        if !covered.contains(&(*rate, node.clone())) {
                            scaling_complete = false;
                            missing.push(format!("scaling_sample:{role}:{rate}:{node}"));
                        }
                    }
                }
                let fitted = scaling_fit(role, &samples);
                if fitted["verdict"] != "fitted" {
                    scaling_complete = false;
                }
                fits.insert(*role, fitted);
            }
        }
        let flagged_fit = fits.values().any(flagged);
        let verdict = if !scaling_complete || fits.len() != 2 {
            "incomplete"
        } else if fits["candidate"]["meets_limit"] == true
            && fits["baseline"]["meets_limit"] == true
            && qualification == "qualified"
        {
            "better"
        } else {
            "not_better"
        };
        out["scaling"] = json!({"verdict":verdict,"candidate":fits.get("candidate"),"baseline":fits.get("baseline"),"candidate_slope_limit":number(CANDIDATE_SLOPE_LIMIT),"baseline_slope_limit":number(BASELINE_SLOPE_LIMIT),"flagged":flagged_fit,"review_required":flagged_fit,"closes_issue_24":verdict == "better" && !flagged_fit});
    }
    out["candidate_qualification"] = qualification.into();
    out["outcome"] = if rejected.iter().any(|v| v["fatal"] != false) {
        "invalid_input"
    } else if !failures.is_empty() {
        "non-passing"
    } else if !missing.is_empty() {
        "incomplete"
    } else {
        "comparison"
    }
    .into();
    if out["outcome"] == "invalid_input" {
        out["candidate_qualification"] = "invalid_input".into();
        if seal {
            out["gain"]["verdict"] = "incomplete".into();
        } else {
            out["scaling"]["verdict"] = "incomplete".into();
            out["scaling"]["closes_issue_24"] = false.into();
        }
    }
    out["missing_observations"] = json!(missing);
    out["product_failures"] = json!(failures);
    out["baseline_failures"] = json!(baseline_failures);
    out["rejected_observations"] = json!(rejected);
    Ok(out)
}
pub fn per_deploy(rows: &[[f64; 3]], column: usize) -> Option<f64> {
    let deploys: f64 = rows.iter().map(|r| r[2]).sum();
    (deploys > 0.0).then(|| rows.iter().map(|r| r[column]).sum::<f64>() / deploys)
}
pub fn ratio(candidate: &[[f64; 3]], baseline: &[[f64; 3]], column: usize) -> Option<f64> {
    let base = per_deploy(baseline, column)?;
    (base > 0.0).then_some(per_deploy(candidate, column)? / base)
}
struct SplitMix(u64);
impl SplitMix {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
    fn resample(&mut self, rows: &[[f64; 3]]) -> Vec<[f64; 3]> {
        (0..rows.len())
            .map(|_| rows[self.below(rows.len())])
            .collect()
    }
}
pub fn bootstrap(
    seed: u64,
    candidate: &[[f64; 3]],
    baseline: &[[f64; 3]],
    column: usize,
) -> Option<(f64, f64)> {
    if candidate.is_empty() || baseline.is_empty() {
        return None;
    }
    let mut rng = SplitMix(seed);
    let mut ratios = (0..BOOTSTRAP_RESAMPLES)
        .map(|_| {
            let c = rng.resample(candidate);
            let b = rng.resample(baseline);
            ratio(&c, &b, column)
        })
        .collect::<Option<Vec<f64>>>()?;
    ratios.sort_by(f64::total_cmp);
    let at =
        |q: f64| ratios[((q * ratios.len() as f64).ceil() as usize).clamp(1, ratios.len()) - 1];
    Some((at(0.025), at(0.975)))
}
pub fn overlay(stock: &str, opt_in: bool) -> Result<String> {
    let mut stack: Vec<String> = Vec::new();
    let mut hits = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for (index, line) in stock.split_inclusive('\n').enumerate() {
        let body = line.split('#').next().unwrap_or("");
        let body = body.split("//").next().unwrap_or("").trim();
        if let Some(name) = body.strip_suffix('{') {
            stack.push(name.trim().to_owned());
        } else if body == "}" {
            ensure!(
                stack.pop().is_some(),
                "The suite configuration braces are unbalanced."
            );
        } else if let Some((key, value)) = body.split_once('=') {
            if key.trim() == "protocol-version" {
                ensure!(
                    stack == ["casper", "genesis-block-data"],
                    "The protocol version is outside casper.genesis-block-data."
                );
                ensure!(
                    value.trim() == "1",
                    "The stock suite configuration does not select protocol 1."
                );
                hits.push(index);
                let at = line
                    .find("protocol-version")
                    .ok_or_else(|| eyre!("The protocol line is malformed."))?;
                let ending = if line.ends_with('\n') { "\n" } else { "" };
                lines.push(format!("{}protocol-version = 7{ending}", &line[..at]));
                if opt_in {
                    ensure!(
                        !stock.contains("allow-pending-protocol"),
                        "Unexpected existing protocol override"
                    );
                    lines.push(format!(
                        "{}allow-pending-protocol = true{ending}",
                        &line[..at]
                    ));
                }
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    ensure!(
        stack.is_empty(),
        "The suite configuration braces are unbalanced."
    );
    ensure!(
        hits.len() == 1,
        "The suite configuration needs exactly one protocol version."
    );
    Ok(lines.concat())
}
