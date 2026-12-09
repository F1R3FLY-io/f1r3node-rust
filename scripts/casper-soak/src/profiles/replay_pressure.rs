use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use casper_soak::{array, artifact, file_hash, hash, manifest, object, parse, text};
use eyre::{ensure, eyre, Result};
use serde_json::{json, Value};

pub const PROFILE: &str = "replay-pressure";
pub const SUITE_REVISION: &str = "54f89b684fb64aa0357e23d266d734782f17cb62";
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
    "v6.linearizer.alin-holds",
    "finalizer.commit.alin-violations",
];
pub const ROLES: &[&str] = &["candidate", "baseline"];
pub const HARNESS_NODE: &str = "harness";
pub const SESSIONS: &[&str] = &["setup_smoke", "rate_ramp", "fixed_rate", "scaling_ramp"];
const KINDS: &[&str] = &[
    "ceremony",
    "identity",
    "smoke",
    "ramp_step",
    "fixed_run",
    "alin",
    "scaling_sample",
];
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
        p["suite"]["revision"] == SUITE_REVISION,
        "The integration suite revision differs from the ratified pin."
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
    ensure!(
        p["roles"]["baseline"]["configuration_sha256"] == *stock,
        "The baseline must use the stock suite configuration."
    );
    ensure!(
        p["roles"]["candidate"]["configuration_sha256"] != *stock,
        "The candidate must use the protocol 7 overlay."
    );
    ensure!(
        p["roles"]["candidate"]["casper_protocol_version"] == "7"
            && p["roles"]["candidate"]["accounting_authority_version"] == "8",
        "The candidate labels differ from protocol 7 and accounting authority 8."
    );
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
    constant(
        &p["scaling"]["step_seconds"],
        SCALING_STEP_SECONDS,
        "scaling step",
    )?;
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
    if reasons.is_empty() {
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
    let node_level = ["identity", "alin", "scaling_sample"].contains(&kind);
    if node_level {
        let nodes = if kind == "identity" {
            all_nodes(p)?
        } else {
            required_nodes(p)?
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
            SESSIONS.contains(&text(&v["stage"])?),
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
    for role in ROLES {
        let pins = &p["roles"][*role];
        for stage in SESSIONS {
            let in_stage = |kind: &str| -> Vec<&Value> {
                get(role, kind)
                    .into_iter()
                    .filter(|v| v["payload"]["stage"] == *stage)
                    .collect()
            };
            let ceremony = in_stage("ceremony");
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
                if v["node_binary_sha256"] != pins["node_binary_sha256"] {
                    wrong.push("node_binary");
                }
                if v["configuration_sha256"] != pins["configuration_sha256"] {
                    wrong.push("configuration");
                }
                if genesis.as_ref().is_some_and(|g| v["genesis_hash"] != *g) {
                    wrong.push("genesis");
                }
                if *role == "candidate" {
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
                    let held = valid && !flag(&v["pressure"])?;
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
                if dec(&v["lfb_stalls"])? > 0 {
                    failure.push("lfb_stall");
                }
                if !flag(&v["drain_converged"])? {
                    failure.push("drain_not_converged");
                }
                if dec(&v["finalization_samples"])? == 0 {
                    missing.push(format!("fixed_run:{role}:finalization_samples"));
                }
                for f in failure {
                    let item = json!({"kind":f,"role":role,"source":one["raw_artifact"]});
                    if *role == "candidate" {
                        failures.push(item);
                    } else {
                        baseline_failures.push(item);
                    }
                }
                out["roles"][*role]["fixed_run"] = v.clone();
            }
            [] => missing.push(format!("fixed_run:{role}")),
            _ => rejected.push(json!({"fatal":true,"reason":format!("The {role} fixed-rate run has more than one record.")})),
        }
    }
    let alin = get("candidate", "alin");
    let mut alin_out = Vec::new();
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
                        missing.push(format!("alin:{node}:{series}:no_samples"));
                    } else if dec(&v["increase"])? > 0 {
                        failures.push(json!({"kind":"alin_event","series":series,"node_id":node,"increase":v["increase"],"source":one["raw_artifact"]}));
                    }
                    alin_out.push(json!({"node_id":node,"series":series,"samples":v["samples"],"increase":v["increase"],"resets":v["resets"]}));
                }
                [] => missing.push(format!("alin:{node}:{series}")),
                _ => rejected.push(json!({"fatal":true,"reason":format!("The A-LIN series {series} on {node} has more than one record.")})),
            }
        }
    }
    out["alin"] = json!(alin_out);
    for v in get("baseline", "alin") {
        rejected.push(json!({"source":v["raw_artifact"],"fatal":false,"reason":"A-LIN does not apply to the baseline."}));
    }
    let candidate_missing = missing
        .iter()
        .any(|m| m.starts_with("alin:") || m.starts_with("fixed_run:candidate"));
    let qualification = if !failures.is_empty() {
        "non-passing"
    } else if candidate_missing {
        "incomplete"
    } else {
        "qualified"
    };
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
        out["scaling"]["verdict"] = "incomplete".into();
        out["scaling"]["closes_issue_24"] = false.into();
    }
    out["missing_observations"] = json!(missing);
    out["product_failures"] = json!(failures);
    out["baseline_failures"] = json!(baseline_failures);
    out["rejected_observations"] = json!(rejected);
    Ok(out)
}
pub fn overlay(stock: &str) -> Result<String> {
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
