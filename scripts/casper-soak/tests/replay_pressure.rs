#[allow(dead_code)]
#[path = "../src/profiles/replay_pressure.rs"]
mod profile;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use casper_soak::{encoded, hash, record};
use serde_json::{json, Value};

const VALIDATORS: [&str; 4] = ["validator-1", "validator-2", "validator-3", "validator-4"];
const REQUIRED: [&str; 5] = [
    "validator-1",
    "validator-2",
    "validator-3",
    "validator-4",
    "readonly",
];
const ALL: [&str; 6] = [
    "validator-1",
    "validator-2",
    "validator-3",
    "validator-4",
    "readonly",
    "boot",
];
const STEPS: [(u64, [u64; 2]); 4] = [(1, [1, 2]), (2, [4, 6]), (3, [10, 14]), (4, [20, 32])];

fn binary() -> &'static str { env!("CARGO_BIN_EXE_casper-replay-pressure") }
fn d(n: u64) -> Value { Value::String(n.to_string()) }
fn hex(c: &str) -> String { c.repeat(64) }

struct Fixture {
    root: PathBuf,
    _temporary: tempfile::TempDir,
    plan: Value,
    records: Vec<Value>,
    next: usize,
}
impl Fixture {
    fn new() -> Self {
        let t = tempfile::tempdir().unwrap();
        let output = Command::new(binary()).arg("identity").output().unwrap();
        assert!(output.status.success());
        let own: Value = serde_json::from_slice(&output.stdout).unwrap();
        let role = |node: &str, conf: &str| json!({"node_revision":"2".repeat(40),"node_binary_sha256":hex(node),"deploy_queue_binary_sha256":hex("d"),"configuration_sha256":hex(conf),"image_digest":null});
        let mut candidate = role("c", "e");
        candidate["casper_protocol_version"] = "7".into();
        candidate["accounting_authority_version"] = "8".into();
        let plan = json!({"schema_version":1,"profile_id":"replay-pressure","run_id":"run-1","provider":"subprocess","seed":"7","profile_digest":own["profile_digest"],"profile_binary_digest":own["executable_sha256"],"source_digests":own["source_digests"],"suite":{"revision":profile::SUITE_REVISION,"stock_conf_sha256":hex("f")},"roles":{"candidate":candidate,"baseline":role("b","f")},"nodes":{"validators":VALIDATORS,"boot":"boot","readonly":"readonly"},"workload":{"test":"test_capacity_ramp","workload":"mix","resubmit":"1","contracts":"8","mix":null,"kinds":[{"kind":"call","phlo_limit":"500000","phlo_price":"1"},{"kind":"transfer","phlo_limit":"100000","phlo_price":"1"}]},"shard_policies":{"candidate":{"max_phlo_limit":"5845811","min_phlo_price":"1"},"baseline":{"max_phlo_limit":"10000000","min_phlo_price":"1"}},"ramp":{"rates":["1","2","3","4","6","8"],"step_seconds":"600"},"fixed":{"warmup_seconds":"600","measured_seconds":"3600","drain_seconds":"600"},"scaling":{"step_seconds":"900"}});
        let mut f = Self {
            root: t.path().to_owned(),
            _temporary: t,
            plan,
            records: Vec::new(),
            next: 0,
        };
        f.complete();
        f
    }
    fn add(&mut self, role: &str, kind: &str, node: &str, payload: Value) {
        let i = self.next;
        self.next += 1;
        self.records.push(json!({"schema_version":1,"run_id":"run-1","role":role,"node_id":node,"record_id":format!("record-{i}"),"event_id":format!("event-{i}"),"producer":"fixture","producer_sequence":d(i as u64),"event_kind":kind,"presence":"observed","payload":payload,"reason":null}));
    }
    fn complete(&mut self) {
        for (role, binary, conf, versions) in [
            ("candidate", "c", "e", (json!("7"), json!("8"))),
            ("baseline", "b", "f", (json!("1"), Value::Null)),
        ] {
            let marks = if role == "candidate" {
                ["a", "c", "d", "e"]
            } else {
                ["9", "8", "7", "6"]
            };
            for (stage, mark) in profile::SESSIONS.iter().zip(marks) {
                let genesis = hex(mark);
                self.add(
                    role,
                    "ceremony",
                    "harness",
                    json!({"stage":stage,"status":"completed","genesis_hash":genesis}),
                );
                for node in ALL {
                    self.add(role, "identity", node, json!({"stage":stage,"ready_status":"200","casper_protocol_version":versions.0,"accounting_authority_version":versions.1,"node_binary_sha256":hex(binary),"configuration_sha256":hex(conf),"genesis_hash":genesis}));
                }
                self.add(role, "smoke", "harness", json!({"stage":stage,"deploys_terminal":true,"lfb_advanced_nodes":REQUIRED,"telemetry_nodes":REQUIRED}));
            }
            let top = if role == "candidate" { 6 } else { 4 };
            for rate in profile::RAMP_RATES {
                self.add(
                    role,
                    "ramp_step",
                    "harness",
                    json!({"rate":d(*rate),"submitter_on_target":true,"pressure":*rate > top}),
                );
            }
            self.add(role, "fixed_run", "harness", fixed(4));
        }
        for node in REQUIRED {
            for series in profile::ALIN_SERIES {
                self.add(
                    "candidate",
                    "alin",
                    node,
                    json!({"series":series,"samples":"120","increase":"0","resets":"0"}),
                );
            }
        }
        self.scaling("candidate", |n| 500 * n.max(1), |_| 300);
        self.baseline(|n| [1000 * n * n, 800 * n * n, 300]);
    }
    fn scaling(&mut self, role: &str, time: impl Fn(u64) -> u64, zero: impl Fn(u64) -> u64) {
        for node in REQUIRED {
            let mut position = 0;
            for (rate, ns) in STEPS {
                for n in ns {
                    position += 1;
                    self.add(role, "scaling_sample", node, json!({"rate":d(rate),"position":d(position),"n":d(n),"time_ns":d(time(n))}));
                }
                position += 1;
                self.add(
                    role,
                    "scaling_sample",
                    node,
                    json!({"rate":d(rate),"position":d(position),"n":"0","time_ns":d(zero(rate))}),
                );
            }
        }
    }
    fn baseline(&mut self, stages: impl Fn(u64) -> [u64; 3]) {
        for node in REQUIRED {
            let mut position = 0;
            for (rate, ns) in STEPS {
                for n in ns.into_iter().chain([0]) {
                    position += 1;
                    let s = if n == 0 { [0, 0, 300] } else { stages(n) };
                    self.add("baseline", "scaling_sample", node, json!({"rate":d(rate),"position":d(position),"n":d(n),"branches_ns":d(s[0]),"conflicts_map_ns":d(s[1]),"rejection_options_ns":d(s[2]),"scope_anchor":hex("7"),"block_count":"2"}));
                }
            }
        }
    }
    fn seal() -> Self {
        let mut f = Self::new();
        f.records.clear();
        f.next = 0;
        let p = &mut f.plan;
        p["mode"] = profile::SEAL_MODE.into();
        p["scaling"] = Value::Null;
        p["roles"]["baseline"]["node_revision"] = "3".repeat(40).into();
        p["roles"]["baseline"]["configuration_sha256"] = hex("e").into();
        p["roles"]["baseline"]["casper_protocol_version"] = "7".into();
        p["roles"]["baseline"]["accounting_authority_version"] = "8".into();
        p["shard_policies"]["baseline"] = p["shard_policies"]["candidate"].clone();
        p["revert"] = json!({"commit":"3".repeat(40),"reverts":profile::PERFORMANCE_COMMITS,"changed_files":["rholang/src/rust/interpreter/reduce.rs","rholang/src/rust/interpreter/accounting/rev_stack/seal.rs"],"performance_files":["rholang/src/rust/interpreter/accounting/mod.rs","rholang/src/rust/interpreter/accounting/rev_stack/seal.rs","rholang/src/rust/interpreter/reduce.rs"]});
        p["workload"]["kinds"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"seal","phlo_limit":"500000","phlo_price":"1"}));
        for (role, binary, marks) in [
            ("candidate", "c", ["a", "c", "d"]),
            ("baseline", "b", ["9", "8", "7"]),
        ] {
            for (stage, mark) in profile::SEAL_SESSIONS.iter().zip(marks) {
                let genesis = hex(mark);
                f.add(
                    role,
                    "ceremony",
                    "harness",
                    json!({"stage":stage,"status":"completed","genesis_hash":genesis}),
                );
                for node in ALL {
                    let observer = *stage == "fixed_rate" && node == "readonly";
                    let runs = if observer {
                        if binary == "c" {
                            "b"
                        } else {
                            "c"
                        }
                    } else {
                        binary
                    };
                    f.add(role, "identity", node, json!({"stage":stage,"ready_status":"200","casper_protocol_version":"7","accounting_authority_version":"8","node_binary_sha256":hex(runs),"configuration_sha256":hex("e"),"genesis_hash":genesis}));
                }
                f.add(role, "smoke", "harness", json!({"stage":stage,"deploys_terminal":true,"lfb_advanced_nodes":REQUIRED,"telemetry_nodes":REQUIRED}));
            }
            for rate in profile::RAMP_RATES {
                f.add(
                    role,
                    "ramp_step",
                    "harness",
                    json!({"rate":d(*rate),"submitter_on_target":true,"pressure":*rate > 4}),
                );
            }
            f.add(role, "fixed_run", "harness", fixed(4));
            for node in REQUIRED {
                for series in profile::ALIN_SERIES {
                    f.add(
                        role,
                        "alin",
                        node,
                        json!({"series":series,"samples":"120","increase":"0","resets":"0"}),
                    );
                }
            }
            let other = if binary == "c" { "b" } else { "c" };
            f.add(role, "cross_build", "readonly", json!({"observer_binary_sha256":hex(other),"blocks_validated":"640","replay_mismatches":"0","invalid_blocks":"0","lfb_followed":true,"first_mismatch":null}));
        }
        f.blocks(
            "candidate",
            600,
            |i| 5_000 + 100 * (i % 7),
            |i| 900_000 + 1_000 * (i % 5),
        );
        f.blocks(
            "baseline",
            600,
            |i| 100_000 + 2_000 * (i % 7),
            |i| 1_000_000 + 1_000 * (i % 5),
        );
        f
    }
    fn blocks(
        &mut self,
        role: &str,
        count: u64,
        seal: impl Fn(u64) -> u64,
        envelope: impl Fn(u64) -> u64,
    ) {
        for i in 0..count {
            let node = VALIDATORS[(i % 4) as usize];
            let block = format!("{:064x}", i + if role == "candidate" { 0 } else { 1 << 40 });
            self.add(role, "replay_block", node, json!({"block_hash":block,"deploys":"2","envelope_ns":d(2 * envelope(i)),"seal_attribution_ns":d(2 * seal(i)),"seal_spans":"40"}));
        }
    }
    fn drop_where(&mut self, keep: impl FnMut(&Value) -> bool) { self.records.retain(keep); }
    fn edit(&mut self, select: impl Fn(&Value) -> bool, change: impl Fn(&mut Value)) {
        let mut hits = 0;
        for r in self.records.iter_mut().filter(|r| select(r)) {
            change(r);
            hits += 1;
        }
        assert!(hits > 0, "The edit selected no record.");
    }
    fn run(&self) -> (i32, Value) {
        let mut refs = Vec::new();
        for (i, r) in self.records.iter().enumerate() {
            let path = format!("raw/{i:06}.json");
            let bytes = encoded(r).unwrap();
            fs::create_dir_all(self.root.join("raw")).unwrap();
            fs::write(self.root.join(&path), &bytes).unwrap();
            refs.push(json!({"path":path,"bytes":bytes.len(),"sha256":hash(&bytes),"producer":r["producer"],"capture_state":"captured","observation_ids":[r["record_id"]]}));
        }
        fs::write(
            self.root.join("observations.json"),
            encoded(&json!({"records":refs})).unwrap(),
        )
        .unwrap();
        fs::write(self.root.join("plan.json"), encoded(&self.plan).unwrap()).unwrap();
        let out = self.root.join(format!("out-{}", self.records.len()));
        let o = Command::new(binary())
            .args(["run", "--plan"])
            .arg(self.root.join("plan.json"))
            .arg("--artifacts")
            .arg(&self.root)
            .arg("--output")
            .arg(&out)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        if out.join("report.json").exists() {
            assert_eq!(record(&out.join("report.json")).unwrap(), v);
        }
        (o.status.code().unwrap(), v)
    }
}
fn fixed(rate: u64) -> Value {
    json!({"rate":d(rate),"warmup_seconds":"600","measured_seconds":"3600","drain_seconds":"600","accepted":"14000","finalized":"13950","refused":"20","abandoned":"0","expired":"30","unsettled":"0","refusal_attempts":"25","resubmissions":"20","finalization_p95_ms":"41000","finalization_samples":"80","lfb_stalls":"0","drain_converged":true})
}
fn is(r: &Value, role: &str, kind: &str) -> bool { r["role"] == role && r["event_kind"] == kind }
fn reasons(v: &Value) -> Vec<String> {
    v["blocked_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect()
}
fn missing(v: &Value) -> Vec<String> {
    v["missing_observations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect()
}
fn flags(fit: &Value) -> Vec<Value> {
    fit["sensitivity"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["flags"].as_array().unwrap().clone())
        .collect()
}

#[test]
fn a_complete_pair_is_a_comparison_with_a_better_verdict() {
    let (code, v) = Fixture::new().run();
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["outcome"], "comparison");
    assert_eq!(v["candidate_qualification"], "qualified");
    assert_eq!(v["shared_rate"], 4);
    assert_eq!(v["roles"]["candidate"]["sustained_rate"], 6);
    assert_eq!(v["roles"]["baseline"]["sustained_rate"], 4);
    let s = &v["scaling"];
    assert_eq!(s["verdict"], "better");
    assert_eq!(s["flagged"], false);
    assert_eq!(s["closes_issue_24"], true);
    let c = &s["candidate"];
    assert!((c["slope"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!((c["r_squared"].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert_eq!(c["sample_count"], 40);
    assert_eq!(c["residuals"].as_array().unwrap().len(), 40);
    assert!(c["residuals"][0]["sample"].as_str().unwrap().contains('#'));
    let b = &s["baseline"];
    assert!(b["slope"].as_f64().unwrap() >= profile::BASELINE_SLOPE_LIMIT);
    assert_eq!(b["fixed_cost"]["fit_start_n"], 1);
    assert_eq!(b["zero_samples"], 20);
    assert!(b["stage_slopes"]["branches_ns"].as_f64().unwrap() > 1.9);
    assert!(
        b["stage_slopes"]["rejection_options_ns"]
            .as_f64()
            .unwrap()
            .abs()
            < 1e-9
    );
    for fit in [c, b] {
        let checks = fit["sensitivity"].as_array().unwrap();
        assert_eq!(checks[0]["omission"], "sample");
        assert_eq!(checks[1]["omission"], "rate_step");
        assert!(checks[1]["smallest_slope"].is_number());
        assert!(flags(fit).is_empty(), "{fit}");
    }
    assert_eq!(v["alin"].as_array().unwrap().len(), 10);
    assert_eq!(v["node_launch_count"], 0);
}
#[test]
fn the_report_binds_the_profile_identity_and_plan() {
    let f = Fixture::new();
    let (_, v) = f.run();
    let o = Command::new(binary()).arg("identity").output().unwrap();
    let own: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["profile_binary_sha256"], own["executable_sha256"]);
    assert_eq!(
        v["profile_identity"]["source_digests"],
        own["source_digests"]
    );
    assert_eq!(
        v["plan_sha256"],
        hash(&fs::read(f.root.join("plan.json")).unwrap())
    );
    assert_eq!(
        v["retained_sources"].as_array().unwrap().len(),
        f.records.len()
    );
}
#[test]
fn a_changed_profile_digest_is_rejected_before_classification() {
    let mut f = Fixture::new();
    f.plan["profile_digest"] = hex("0").into();
    let (code, v) = f.run();
    assert_eq!(code, 2);
    assert_eq!(v["outcome"], "invalid_input");
}
#[test]
fn plan_values_must_match_the_ratified_design() {
    for (path, value) in [
        ("/ramp/rates", json!(["1", "2", "3", "4", "6"])),
        ("/ramp/step_seconds", json!("300")),
        ("/fixed/measured_seconds", json!("1800")),
        ("/scaling/step_seconds", json!("600")),
        ("/suite/revision", json!("1".repeat(40))),
        ("/workload/resubmit", json!("0")),
        ("/roles/candidate/casper_protocol_version", json!("6")),
        ("/roles/baseline/configuration_sha256", json!(hex("e"))),
    ] {
        let mut f = Fixture::new();
        *f.plan.pointer_mut(path).unwrap() = value;
        let (code, v) = f.run();
        assert_eq!(code, 2, "{path}: {v}");
    }
    let mut f = Fixture::new();
    f.plan["nodes"]["validators"] = json!(["validator-1", "validator-2", "validator-3"]);
    assert_eq!(f.run().0, 2);
}
#[test]
fn a_workload_above_a_shard_limit_blocks_before_launch() {
    let mut f = Fixture::new();
    f.plan["workload"]["kinds"][0]["phlo_limit"] = "7000000".into();
    f.records.clear();
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert_eq!(v["outcome"], "blocked");
    assert!(reasons(&v).contains(&"workload_phlo_limit:call:candidate".to_owned()));
    assert!(!reasons(&v).contains(&"workload_phlo_limit:call:baseline".to_owned()));
}
#[test]
fn a_null_or_wrong_candidate_identity_blocks_the_run() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "identity") && r["node_id"] == "validator-2",
        |r| r["payload"]["casper_protocol_version"] = Value::Null,
    );
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert_eq!(v["outcome"], "blocked");
    assert!(reasons(&v).contains(
        &"identity_casper_protocol_version:candidate:setup_smoke:validator-2".to_owned()
    ));
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "identity") && r["node_id"] == "boot",
        |r| r["payload"]["node_binary_sha256"] = hex("1").into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert!(reasons(&v).contains(&"identity_node_binary:baseline:fixed_rate:boot".to_owned()));
    let mut f = Fixture::new();
    f.drop_where(|r| !(is(r, "candidate", "identity") && r["node_id"] == "readonly"));
    let (_, v) = f.run();
    assert!(
        reasons(&v).contains(&"identity_unavailable:candidate:scaling_ramp:readonly".to_owned())
    );
}
#[test]
fn each_stage_session_needs_its_own_ceremony_identity_and_smoke() {
    let mut f = Fixture::new();
    f.edit(
        |r| {
            is(r, "candidate", "identity")
                && r["node_id"] == "validator-1"
                && r["payload"]["stage"] == "fixed_rate"
        },
        |r| r["payload"]["genesis_hash"] = hex("a").into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert_eq!(reasons(&v), vec![
        "identity_genesis:candidate:fixed_rate:validator-1".to_owned()
    ]);
    let mut f = Fixture::new();
    f.drop_where(|r| !(r["role"] == "baseline" && r["payload"]["stage"] == "scaling_ramp"));
    let (code, v) = f.run();
    assert_eq!(code, 3);
    let got = reasons(&v);
    assert!(got.contains(&"ceremony_unavailable:baseline:scaling_ramp".to_owned()));
    assert!(got.contains(&"smoke_unavailable:baseline:scaling_ramp".to_owned()));
    assert!(got.contains(&"identity_unavailable:baseline:scaling_ramp:boot".to_owned()));
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "smoke"),
        |r| r["payload"]["stage"] = json!("warmup"),
    );
    let (code, v) = f.run();
    assert_eq!(code, 2);
    assert_eq!(v["outcome"], "invalid_input");
}
#[test]
fn a_failed_ceremony_or_smoke_blocks_the_run() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "ceremony"),
        |r| {
            r["payload"]["status"] = json!("failed");
            r["payload"]["genesis_hash"] = Value::Null;
        },
    );
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert!(reasons(&v).contains(&"ceremony_failed:baseline:rate_ramp".to_owned()));
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "smoke"),
        |r| r["payload"]["telemetry_nodes"] = json!(VALIDATORS),
    );
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert!(
        reasons(&v).contains(&"smoke_telemetry_missing:candidate:setup_smoke:readonly".to_owned())
    );
}
#[test]
fn the_shared_rate_is_the_lower_sustained_rate_of_valid_steps() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "ramp_step") && r["payload"]["rate"] == "8",
        |r| {
            r["payload"]["submitter_on_target"] = false.into();
            r["payload"]["pressure"] = false.into();
        },
    );
    let (_, v) = f.run();
    assert_eq!(v["roles"]["candidate"]["ramp"][5]["valid"], false);
    assert_eq!(v["roles"]["candidate"]["sustained_rate"], 6);
    assert_eq!(v["shared_rate"], 4);
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "ramp_step") && r["payload"]["rate"] == "4",
        |r| r["payload"]["pressure"] = true.into(),
    );
    let (code, v) = f.run();
    assert_eq!(v["shared_rate"], 3);
    assert_eq!(code, 2, "The fixed runs at rate 4 no longer match.");
    let mut f = Fixture::new();
    f.drop_where(|r| !(is(r, "baseline", "ramp_step") && r["payload"]["rate"] == "6"));
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["outcome"], "incomplete");
    assert!(v["shared_rate"].is_null());
    assert!(missing(&v).contains(&"ramp_step:baseline:6".to_owned()));
    assert_eq!(v["scaling"]["verdict"], "incomplete");
}
#[test]
fn a_fixed_run_must_use_the_shared_rate_and_planned_phases() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "fixed_run"),
        |r| r["payload"]["rate"] = "3".into(),
    );
    assert_eq!(f.run().0, 2);
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "fixed_run"),
        |r| r["payload"]["drain_seconds"] = "60".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 2);
    assert_eq!(v["scaling"]["closes_issue_24"], false);
}
#[test]
fn an_alin_increase_is_a_non_passing_candidate() {
    let mut f = Fixture::new();
    f.edit(
        |r| {
            is(r, "candidate", "alin")
                && r["node_id"] == "validator-3"
                && r["payload"]["series"] == "finalizer.commit.alin-violations"
        },
        |r| r["payload"]["increase"] = "1".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["outcome"], "non-passing");
    assert_eq!(v["candidate_qualification"], "non-passing");
    assert_eq!(v["product_failures"][0]["kind"], "alin_event");
    assert_eq!(v["scaling"]["verdict"], "not_better");
    assert_eq!(v["scaling"]["closes_issue_24"], false);
}
#[test]
fn a_missing_alin_series_is_unknown_not_zero() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "alin") && r["node_id"] == "validator-1",
        |r| r["payload"]["samples"] = "0".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["outcome"], "incomplete");
    assert_eq!(v["candidate_qualification"], "incomplete");
    assert!(missing(&v)
        .iter()
        .any(|m| m.starts_with("alin:validator-1:")));
    assert_eq!(v["scaling"]["verdict"], "not_better");
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "alin") && r["node_id"] == "readonly",
        |r| {
            r["presence"] = "missing".into();
            r["payload"] = Value::Null;
            r["reason"] = "series_absent".into();
        },
    );
    let (_, v) = f.run();
    assert_eq!(v["candidate_qualification"], "incomplete");
    assert!(missing(&v).contains(&"alin:readonly:v7.linearizer.alin-holds".to_owned()));
}
#[test]
fn a_baseline_product_failure_is_comparison_evidence() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "fixed_run"),
        |r| r["payload"]["lfb_stalls"] = "2".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 0);
    assert_eq!(v["outcome"], "comparison");
    assert_eq!(v["baseline_failures"][0]["kind"], "lfb_stall");
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "fixed_run"),
        |r| r["payload"]["drain_converged"] = false.into(),
    );
    let (_, v) = f.run();
    assert_eq!(v["outcome"], "non-passing");
    assert_eq!(v["candidate_qualification"], "non-passing");
}
#[test]
fn a_step_without_samples_on_a_required_node_is_incomplete() {
    let mut f = Fixture::new();
    f.drop_where(|r| {
        !(is(r, "baseline", "scaling_sample")
            && r["node_id"] == "validator-4"
            && r["payload"]["rate"] == "2")
    });
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["outcome"], "incomplete");
    assert_eq!(v["candidate_qualification"], "qualified");
    assert_eq!(v["scaling"]["verdict"], "incomplete");
    assert!(missing(&v).contains(&"scaling_sample:baseline:2:validator-4".to_owned()));
}
#[test]
fn the_baseline_needs_zero_n_control_samples() {
    let mut f = Fixture::new();
    f.drop_where(|r| !(is(r, "baseline", "scaling_sample") && r["payload"]["n"] == "0"));
    let (_, v) = f.run();
    assert_eq!(v["scaling"]["verdict"], "incomplete");
    assert_eq!(
        v["scaling"]["baseline"]["reasons"][0],
        "baseline_zero_control_missing"
    );
}
#[test]
fn the_fixed_cost_rule_moves_the_fit_start() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "baseline", "scaling_sample") && r["payload"]["n"] == "0",
        |r| r["payload"]["rejection_options_ns"] = "1000".into(),
    );
    let (_, v) = f.run();
    let b = &v["scaling"]["baseline"];
    assert_eq!(b["fixed_cost"]["smallest_positive_n"], 1);
    assert_eq!(b["fixed_cost"]["fit_start_n"], 2);
    assert_eq!(b["n_min"], 2);
    assert_eq!(b["verdict"], "fitted");
    assert!(b["residuals"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["n"].as_u64().unwrap() >= 2));
}
#[test]
fn a_narrow_spread_of_n_is_incomplete() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "scaling_sample") && r["payload"]["n"] != "0",
        |r| {
            let n = r["payload"]["n"].as_str().unwrap().parse::<u64>().unwrap();
            r["payload"]["n"] = d(1 + n % 3);
        },
    );
    let (_, v) = f.run();
    assert_eq!(v["scaling"]["candidate"]["verdict"], "incomplete");
    assert_eq!(v["scaling"]["candidate"]["reasons"][0], "spread_rule");
    assert_eq!(v["scaling"]["verdict"], "incomplete");
}
#[test]
fn a_constant_log_time_reports_an_undefined_r_squared() {
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "scaling_sample"),
        |r| r["payload"]["time_ns"] = "1000".into(),
    );
    let (_, v) = f.run();
    let c = &v["scaling"]["candidate"];
    assert_eq!(c["verdict"], "fitted");
    assert!(c["r_squared"].is_null());
    assert!(c["slope"].as_f64().unwrap().abs() < 1e-12);
}
#[test]
fn an_omission_that_crosses_the_limit_flags_a_better_verdict_for_review() {
    let mut f = Fixture::new();
    f.drop_where(|r| !(is(r, "baseline", "scaling_sample")));
    f.baseline(|n| {
        let t = 1000.0 * (n as f64).powf(1.75) * if n >= 20 { 1.5 } else { 1.0 };
        [t as u64, 0, 0]
    });
    f.edit(
        |r| is(r, "baseline", "scaling_sample") && r["payload"]["n"] == "0",
        |r| r["payload"]["rejection_options_ns"] = "10".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 0, "{v}");
    let s = &v["scaling"];
    assert_eq!(s["verdict"], "better");
    assert_eq!(s["flagged"], true);
    assert_eq!(s["review_required"], true);
    assert_eq!(s["closes_issue_24"], false);
    let found = flags(&s["baseline"]);
    assert!(
        found
            .iter()
            .any(|f| f["omitted"] == "4" && f["reason"] == "limit_crossed"),
        "{found:?}"
    );
    assert!(
        s["baseline"]["sensitivity"][1]["smallest_slope"]
            .as_f64()
            .unwrap()
            < 1.8
    );
}
#[test]
fn transport_defects_are_rejected() {
    let mut f = Fixture::new();
    let mut copy = f.records[3].clone();
    copy["record_id"] = "record-copy".into();
    copy["payload"]["ready_status"] = "500".into();
    f.records.push(copy);
    let (code, v) = f.run();
    assert_eq!(code, 2);
    assert_eq!(v["outcome"], "invalid_input");
    let mut f = Fixture::new();
    f.edit(
        |r| is(r, "candidate", "fixed_run"),
        |r| r["run_id"] = "run-2".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert!(missing(&v).contains(&"fixed_run:candidate".to_owned()));
    let mut f = Fixture::new();
    let last = f.records.len() - 1;
    f.records[last]["producer_sequence"] = "0".into();
    assert_eq!(f.run().0, 2);
    let mut f = Fixture::new();
    f.edit(
        |r| {
            is(r, "candidate", "scaling_sample")
                && r["node_id"] == "validator-1"
                && r["payload"]["position"] == "2"
        },
        |r| r["payload"]["position"] = "1".into(),
    );
    assert_eq!(f.run().0, 2);
}
#[test]
fn the_baseline_has_no_alin_verdict() {
    let mut f = Fixture::new();
    f.add(
        "baseline",
        "alin",
        "validator-1",
        json!({"series":"v7.linearizer.alin-holds","samples":"1","increase":"5","resets":"0"}),
    );
    let (code, v) = f.run();
    assert_eq!(code, 0, "{v}");
    assert!(v["rejected_observations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["fatal"] == false && r["reason"] == "A-LIN does not apply to the baseline."));
}

fn adapter_inputs(dir: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf, Value) {
    let stock = "casper {\n  genesis-block-data {\n    protocol-version = 1\n    epoch-length = 50\n  }\n}\n";
    let conf = dir.join("stock.conf");
    fs::write(&conf, stock).unwrap();
    let node = dir.join("node");
    let queue = dir.join("deploy-queue");
    let defaults = dir.join("defaults.conf");
    fs::write(&node, b"node binary").unwrap();
    fs::write(&queue, b"queue binary").unwrap();
    fs::write(&defaults, b"defaults").unwrap();
    let mut plan = Fixture::new().plan;
    plan["suite"]["stock_conf_sha256"] = hash(stock.as_bytes()).into();
    plan["roles"]["baseline"]["configuration_sha256"] = hash(stock.as_bytes()).into();
    plan["roles"]["candidate"]["configuration_sha256"] =
        hash(profile::overlay(stock, false).unwrap().as_bytes()).into();
    for role in ["candidate", "baseline"] {
        plan["roles"][role]["node_binary_sha256"] = hash(b"node binary").into();
        plan["roles"][role]["deploy_queue_binary_sha256"] = hash(b"queue binary").into();
    }
    (conf, node, queue, defaults, plan)
}
fn adapter(
    dir: &Path,
    plan: &Value,
    role: &str,
    stage: &str,
    rate: Option<&str>,
    out: &str,
) -> (i32, Value) {
    let (conf, node, queue, defaults, _) = adapter_inputs(&dir.join(format!("{out}-inputs")));
    fs::write(dir.join("plan.json"), encoded(plan).unwrap()).unwrap();
    let mut c = Command::new(binary());
    c.args(["adapter", "--plan"])
        .arg(dir.join("plan.json"))
        .args(["--role", role, "--stage", stage])
        .arg("--suite-conf")
        .arg(conf)
        .arg("--node-binary")
        .arg(node)
        .arg("--deploy-queue-binary")
        .arg(queue)
        .arg("--defaults-conf")
        .arg(defaults)
        .arg("--output")
        .arg(dir.join(out));
    if let Some(rate) = rate {
        c.args(["--rate", rate]);
    }
    let o = c.output().unwrap();
    (
        o.status.code().unwrap(),
        serde_json::from_slice(&o.stdout).unwrap(),
    )
}
#[test]
fn the_adapter_supplies_the_overlay_and_pinned_binaries() {
    let t = tempfile::tempdir().unwrap();
    for name in ["c-inputs", "b-inputs", "w-inputs", "r-inputs"] {
        fs::create_dir_all(t.path().join(name)).unwrap();
    }
    let probe = t.path().join("probe");
    fs::create_dir_all(&probe).unwrap();
    let (_, _, _, _, plan) = adapter_inputs(&probe);
    let (code, v) = adapter(t.path(), &plan, "candidate", "scaling", Some("4"), "c");
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["rates"], json!([1, 2, 3, 4]));
    assert_eq!(v["hold_seconds"], 900);
    let conf = fs::read_to_string(t.path().join("c/rust.conf")).unwrap();
    assert!(conf.contains("protocol-version = 7") && !conf.contains("protocol-version = 1"));
    let env = record(&t.path().join("c/env.json")).unwrap();
    assert_eq!(env["CAPACITY_RATES"], "1,2,3,4");
    assert_eq!(env["CAPACITY_WORKLOAD"], "mix");
    assert_eq!(env["CAPACITY_RESUBMIT"], "1");
    assert!(env["F1R3FLY_NODE_BINARY"]
        .as_str()
        .unwrap()
        .ends_with("node"));
    assert!(env.get("F1R3FLY_NODE_IMAGE").is_none());
    assert_eq!(v["info_log_targets"], json!(["f1r3fly.v6"]));
    let (code, v) = adapter(t.path(), &plan, "baseline", "ramp", None, "b");
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["hold_seconds"], 600);
    assert!(fs::read_to_string(t.path().join("b/rust.conf"))
        .unwrap()
        .contains("protocol-version = 1"));
    assert_eq!(v["info_log_targets"], json!(["f1r3fly.merge.sample"]));
    let mut wrong = plan.clone();
    wrong["roles"]["candidate"]["node_binary_sha256"] = hex("1").into();
    assert_eq!(
        adapter(t.path(), &wrong, "candidate", "fixed", Some("4"), "w").0,
        2
    );
    assert_eq!(
        adapter(t.path(), &plan, "candidate", "fixed", None, "r").0,
        2
    );
}
#[test]
fn the_overlay_changes_only_the_genesis_protocol_version() {
    let stock = "# protocol-version = 3 in a comment\ncasper {\n  genesis-block-data {\n    protocol-version = 1\n  }\n}\n";
    let out = profile::overlay(stock, false).unwrap();
    assert_eq!(
        profile::overlay(stock, true).unwrap(),
        out.replace(
            "protocol-version = 7",
            "protocol-version = 7\n    allow-pending-protocol = true"
        )
    );
    assert_eq!(
        out,
        stock.replace("    protocol-version = 1", "    protocol-version = 7")
    );
    assert!(profile::overlay("casper {\n  protocol-version = 1\n}\n", false).is_err());
    assert!(profile::overlay(
        "casper {\n  genesis-block-data {\n    protocol-version = 2\n  }\n}\n",
        false
    )
    .is_err());
    assert!(profile::overlay("casper {\n  genesis-block-data {\n  }\n}\n", false).is_err());
    assert!(profile::overlay(
        "casper {\n  genesis-block-data {\n    protocol-version = 1\n  }\n",
        false
    )
    .is_err());
}
#[test]
fn the_fit_recovers_known_slopes() {
    let points: Vec<(f64, f64)> = (1..=8u32)
        .map(|n| {
            let n = n as f64;
            (n.ln(), (3.0 * n * n).ln())
        })
        .collect();
    let f = profile::fit(&points).unwrap();
    assert!((f.slope - 2.0).abs() < 1e-12);
    assert!((f.r_squared.unwrap() - 1.0).abs() < 1e-12);
    assert!(profile::fit(&[(1.0, 1.0), (1.0, 2.0)]).is_none());
    let sample = |n: u64| profile::Sample {
        id: n.to_string(),
        rate: 1,
        n,
        time: 1.0,
        stages: vec![],
    };
    let wide: Vec<_> = [1, 2, 4, 8].map(sample).to_vec();
    let narrow: Vec<_> = [1, 2, 4, 7].map(sample).to_vec();
    assert!(profile::spread(&wide.iter().collect::<Vec<_>>()));
    assert!(!profile::spread(&narrow.iter().collect::<Vec<_>>()));
    assert!(profile::meets("candidate", 1.2) && !profile::meets("candidate", 1.21));
    assert!(profile::meets("baseline", 1.8) && !profile::meets("baseline", 1.79));
}

#[test]
fn a_seal_interning_pair_with_a_twenty_times_gain_is_faster() {
    let (code, v) = Fixture::seal().run();
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["outcome"], "comparison");
    assert_eq!(v["candidate_qualification"], "qualified");
    assert!(v["scaling"].is_null());
    let g = &v["gain"];
    assert_eq!(g["verdict"], "faster", "{g}");
    let ratio = g["seal_attribution_ratio"].as_f64().unwrap();
    assert!((0.04..0.06).contains(&ratio), "{ratio}");
    let interval = g["seal_attribution_interval"].as_array().unwrap();
    assert!(interval[0].as_f64().unwrap() <= ratio && ratio <= interval[1].as_f64().unwrap());
    assert!(interval[1].as_f64().unwrap() <= profile::GAIN_LIMIT);
    assert!(g["replay_ratio"].as_f64().unwrap() < 1.0);
    assert_eq!(g["candidate"]["blocks"], 600);
    assert_eq!(v["alin"].as_array().unwrap().len(), 20);
    assert_eq!(v["cross_build"]["candidate"]["replay_mismatches"], "0");
    assert_eq!(v["roles"]["candidate"]["sustained_rate"], 4);
}
#[test]
fn the_seal_plan_needs_the_revert_baseline_same_overlay_and_seal_kind() {
    for (path, value) in [
        ("/revert/commit", json!("4".repeat(40))),
        ("/revert/reverts", json!(&profile::PERFORMANCE_COMMITS[..2])),
        ("/roles/baseline/configuration_sha256", json!(hex("f"))),
        ("/roles/baseline/casper_protocol_version", json!("1")),
        ("/scaling", json!({"step_seconds":"900"})),
        ("/mode", json!("other")),
    ] {
        let mut f = Fixture::seal();
        *f.plan.pointer_mut(path).unwrap() = value;
        let (code, v) = f.run();
        assert_eq!(code, 2, "{path}: {v}");
    }
    let mut f = Fixture::seal();
    f.plan["workload"]["kinds"].as_array_mut().unwrap().pop();
    assert_eq!(f.run().0, 2);
}
#[test]
fn a_revert_outside_the_performance_files_blocks_the_run() {
    let mut f = Fixture::seal();
    f.plan["revert"]["changed_files"]
        .as_array_mut()
        .unwrap()
        .push("casper/src/rust/v6/engine.rs".into());
    f.records.clear();
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert_eq!(reasons(&v), vec![
        "revert_extra_file:casper/src/rust/v6/engine.rs".to_owned()
    ]);
    let mut f = Fixture::seal();
    f.plan["revert"]["changed_files"] = json!([]);
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert!(reasons(&v).contains(&"revert_empty".to_owned()));
}
#[test]
fn the_readonly_observer_must_run_the_other_build() {
    let mut f = Fixture::seal();
    f.edit(
        |r| {
            is(r, "candidate", "identity")
                && r["node_id"] == "readonly"
                && r["payload"]["stage"] == "fixed_rate"
        },
        |r| r["payload"]["node_binary_sha256"] = hex("c").into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 3);
    assert!(reasons(&v).contains(&"identity_node_binary:candidate:fixed_rate:readonly".to_owned()));
    let mut f = Fixture::seal();
    f.edit(
        |r| is(r, "baseline", "cross_build"),
        |r| r["payload"]["observer_binary_sha256"] = hex("b").into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 2, "{v}");
}
#[test]
fn a_cross_build_mismatch_or_stall_is_non_passing() {
    let mut f = Fixture::seal();
    f.edit(
        |r| is(r, "baseline", "cross_build"),
        |r| {
            r["payload"]["replay_mismatches"] = "1".into();
            r["payload"]["first_mismatch"] =
                json!({"block_hash":hex("5"),"field":"post_state_hash"});
        },
    );
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["outcome"], "non-passing");
    assert_eq!(v["candidate_qualification"], "non-passing");
    let failure = &v["product_failures"][0];
    assert_eq!(failure["kind"], "replay_mismatch");
    assert_eq!(failure["role"], "baseline");
    assert_eq!(failure["observer_role"], "candidate");
    assert_eq!(failure["first_mismatch"]["field"], "post_state_hash");
    assert_eq!(v["gain"]["verdict"], "not_faster");
    let mut f = Fixture::seal();
    f.edit(
        |r| is(r, "candidate", "cross_build"),
        |r| r["payload"]["lfb_followed"] = false.into(),
    );
    let (_, v) = f.run();
    assert_eq!(v["product_failures"][0]["kind"], "observer_stall");
    let mut f = Fixture::seal();
    f.drop_where(|r| !is(r, "candidate", "cross_build"));
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["candidate_qualification"], "incomplete");
    assert!(missing(&v).contains(&"cross_build:candidate".to_owned()));
}
#[test]
fn a_window_under_five_hundred_blocks_is_incomplete() {
    let mut f = Fixture::seal();
    let mut kept = 0;
    f.drop_where(|r| {
        if !is(r, "baseline", "replay_block") {
            return true;
        }
        kept += 1;
        kept <= 499
    });
    let (code, v) = f.run();
    assert_eq!(code, 1);
    assert_eq!(v["outcome"], "incomplete");
    assert_eq!(v["gain"]["verdict"], "incomplete");
    assert!(missing(&v).contains(&"replay_block:baseline:blocks:499<500".to_owned()));
    let mut f = Fixture::seal();
    f.drop_where(|r| !(is(r, "candidate", "replay_block") && r["node_id"] == "validator-2"));
    let (_, v) = f.run();
    assert!(missing(&v).contains(&"replay_block:candidate:validator-2".to_owned()));
    assert_eq!(v["gain"]["verdict"], "incomplete");
}
#[test]
fn a_gain_under_fifteen_times_or_a_slower_replay_is_not_faster() {
    let mut f = Fixture::seal();
    f.drop_where(|r| !is(r, "candidate", "replay_block"));
    f.blocks(
        "candidate",
        600,
        |i| 10_000 + 100 * (i % 7),
        |i| 900_000 + 1_000 * (i % 5),
    );
    let (code, v) = f.run();
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["outcome"], "comparison");
    assert_eq!(v["gain"]["verdict"], "not_faster");
    assert!(v["gain"]["seal_attribution_ratio"].as_f64().unwrap() > profile::GAIN_LIMIT);
    let mut f = Fixture::seal();
    f.drop_where(|r| !is(r, "candidate", "replay_block"));
    f.blocks(
        "candidate",
        600,
        |i| 5_000 + 100 * (i % 7),
        |i| 1_100_000 + 1_000 * (i % 5),
    );
    let (_, v) = f.run();
    assert_eq!(v["gain"]["verdict"], "not_faster");
    assert!(v["gain"]["replay_ratio"].as_f64().unwrap() > 1.0);
    let mut f = Fixture::seal();
    f.edit(
        |r| is(r, "baseline", "ramp_step") && r["payload"]["rate"] == "6",
        |r| r["payload"]["pressure"] = false.into(),
    );
    let (_, v) = f.run();
    assert_eq!(v["gain"]["sustained_rates"]["baseline"], 6);
    assert_eq!(v["gain"]["verdict"], "not_faster");
}
#[test]
fn a_baseline_alin_event_counts_against_the_baseline_in_the_seal_mode() {
    let mut f = Fixture::seal();
    f.edit(
        |r| {
            is(r, "baseline", "alin")
                && r["node_id"] == "validator-1"
                && r["payload"]["series"] == "v7.linearizer.alin-holds"
        },
        |r| r["payload"]["increase"] = "2".into(),
    );
    let (code, v) = f.run();
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["baseline_failures"][0]["kind"], "alin_event");
    assert_eq!(v["gain"]["verdict"], "faster");
}
#[test]
fn each_mode_rejects_the_observations_of_the_other_mode() {
    let mut f = Fixture::seal();
    f.add(
        "candidate",
        "scaling_sample",
        "validator-1",
        json!({"rate":"1","position":"1","n":"1","time_ns":"5"}),
    );
    assert_eq!(f.run().0, 2);
    let mut f = Fixture::new();
    f.add("candidate", "cross_build", "readonly", json!({"observer_binary_sha256":hex("b"),"blocks_validated":"1","replay_mismatches":"0","invalid_blocks":"0","lfb_followed":true,"first_mismatch":null}));
    assert_eq!(f.run().0, 2);
    let mut f = Fixture::seal();
    f.edit(
        |r| is(r, "candidate", "replay_block") && r["node_id"] == "validator-1",
        |r| r["payload"]["seal_attribution_ns"] = "999999999".into(),
    );
    assert_eq!(f.run().0, 2);
}
#[test]
fn the_bootstrap_is_deterministic_for_one_seed() {
    let c: Vec<[f64; 3]> = (0..50).map(|i| [1.0 + (i % 3) as f64, 10.0, 1.0]).collect();
    let b: Vec<[f64; 3]> = (0..50)
        .map(|i| [20.0 + (i % 5) as f64, 10.0, 1.0])
        .collect();
    let one = profile::bootstrap(7, &c, &b, 0).unwrap();
    assert_eq!(one, profile::bootstrap(7, &c, &b, 0).unwrap());
    assert!(one.0 <= one.1);
    assert!(profile::bootstrap(7, &c, &[], 0).is_none());
    let zero: Vec<[f64; 3]> = (0..5).map(|_| [0.0, 1.0, 1.0]).collect();
    assert!(profile::bootstrap(7, &c, &zero, 0).is_none());
}

#[derive(Clone, Copy, PartialEq)]
enum SessionCase {
    Healthy,
    CandidateStall,
    BaselineDivergence,
    MissingSamples,
    WindowViolation,
    UnmatchedCounter,
    InterruptedRamp,
}

fn captured_pair(case: SessionCase) -> (i32, Value) {
    let mut f = Fixture::new();
    f.records.clear();
    f.plan["suite"]["revision"] = profile::EVIDENCE_SUITE.into();
    f.plan["suite"]["stock_conf_sha256"] = hash(b"baseline").into();
    for role in profile::ROLES {
        f.plan["roles"][*role]["configuration_sha256"] = hash(role.as_bytes()).into();
    }
    let plan = encoded(&f.plan).unwrap();
    fs::write(f.root.join("plan.json"), &plan).unwrap();
    let start = 1_767_225_600_u64;
    for role in ["candidate", "baseline"] {
        let ca = role == "candidate";
        for stage in profile::SESSIONS {
            if case == SessionCase::InterruptedRamp
                && matches!(*stage, "fixed_rate" | "scaling_ramp")
            {
                continue;
            }
            let dir = f.root.join(format!("{role}-{stage}"));
            let raw = dir.join("evidence");
            let out = dir.join("observations");
            let write = |file: &str, v: Value| {
                let p = dir.join(file);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, encoded(&v).unwrap()).unwrap();
            };
            let capture = || {
                Command::new(binary())
                    .args(["capture", "--plan"])
                    .arg(f.root.join("plan.json"))
                    .arg("--session")
                    .arg(&dir)
                    .arg("--output")
                    .arg(&out)
                    .output()
                    .unwrap()
            };
            let (rates, hold) = match *stage {
                "rate_ramp" => (profile::RAMP_RATES, 600),
                "fixed_rate" => (&[1][..], 4200),
                "scaling_ramp" => (&[1][..], 900),
                _ => (&[1][..], 600),
            };
            write(
                "adapter.json",
                json!({"stage":stage,"role":role,"rates":rates,"hold_seconds":hold,
                "plan_sha256":hash(&plan),"suite_revision":profile::EVIDENCE_SUITE,
                "stock_conf_sha256":hash(b"baseline"),
                "configuration_sha256":hash(role.as_bytes()),"node_binary_sha256":f.plan["roles"][role]["node_binary_sha256"],
                "deploy_queue_binary_sha256":hex("d")}),
            );
            fs::write(dir.join("rust.conf"), role).unwrap();
            write(
                "evidence/ceremony.json",
                json!({"status":"completed","genesis_hash":hex("a")}),
            );
            let mut smoke = json!({"deploys_terminal":true,"lfb_start":{},"lfb_end":{}});
            let mut times = json!({});
            for node in ALL {
                let name = format!("rnode.test.s1.{node}");
                smoke["lfb_start"][&name] = 1.into();
                smoke["lfb_end"][&name] = 2.into();
                times[&name] = (start + 602).into();
                write(
                    &format!("evidence/identity/{name}.json"),
                    json!({"node":name,
                    "genesis_hash":hex("a"),"ready_status":200,"status":{"casperProtocolVersion":if ca{7}else{1},
                    "accountingAuthorityVersion":8,"maxPhloLimit":f.plan["shard_policies"][role]["max_phlo_limit"],"minPhloPrice":"1"}}),
                );
                for label in ["ready", "mix@1-start", "mix@1-end", "drained"] {
                    let folder = raw.join("metrics").join(label);
                    fs::create_dir_all(&folder).unwrap();
                    fs::write(
                        folder.join(format!("{name}.prom")),
                        "v7_linearizer_alin_holds 0\nfinalizer_commit_alin_violations 0\n",
                    )
                    .unwrap();
                }
                if ca && *stage == "fixed_rate" && node == "readonly" {
                    let time = if case == SessionCase::WindowViolation {
                        "00:10:00"
                    } else {
                        "00:09:59"
                    };
                    fs::create_dir_all(raw.join("logs")).unwrap();
                    let lines = format!("2026-01-01T{time}Z ERROR f1r3fly.v6: A-LIN violation: holding the linearizer\n{}\n",
                        json!({"timestamp":"2026-01-01T01:10:00Z","target":"f1r3fly.finalizer",
                                "message":"commit refused: A-LIN violation"}));
                    fs::write(raw.join(format!("logs/{name}.log")), lines).unwrap();
                    let holds = if case == SessionCase::UnmatchedCounter {
                        2
                    } else {
                        1
                    };
                    for (label, commits) in [("mix@1-end", 0), ("drained", 1)] {
                        fs::write(raw.join(format!("metrics/{label}/{name}.prom")),
                            format!("v7_linearizer_alin_holds {holds}\nfinalizer_commit_alin_violations {commits}\n")).unwrap();
                    }
                }
                if *stage == "scaling_ramp" {
                    if case == SessionCase::MissingSamples && !ca && node == "validator-4" {
                        continue;
                    }
                    fs::create_dir_all(raw.join("logs")).unwrap();
                    let mut log = String::new();
                    for n in [0, 1, 2, 4, 8, 16] {
                        if ca {
                            log+=&format!("2026-01-01T00:01:00Z INFO f1r3fly.v6: linearized blocks n={n} elapsed_seconds={} catch_up=false partial=false\n",(n as f64).max(1.)/1000.);
                        } else {
                            log += &format!(
                                "{}\n",
                                json!({"timestamp":"2026-01-01T00:01:00Z","target":"f1r3fly.merge.sample",
                                "message":"merge sample","n":n,"scope_anchor":hex("3"),"scope_blocks":2,
                                "branches_seconds":if n==0 {0.000001} else {(n*n) as f64/1000.},
                                "conflicts_map_seconds":0,"rejection_options_seconds":0})
                            );
                        }
                    }
                    if ca {
                        for (t, flags) in [
                            ("00:15:00", "catch_up=false partial=false"),
                            ("00:02:00", "catch_up=true partial=false"),
                            ("00:02:00", "catch_up=false partial=true"),
                        ] {
                            log+=&format!("2026-01-01T{t}Z INFO f1r3fly.v6: linearized blocks n=77 elapsed_seconds=2 {flags}\n");
                        }
                    }
                    fs::write(raw.join(format!("logs/{name}.log")), log).unwrap();
                }
            }
            write("evidence/smoke.json", smoke);
            let mut lines = String::new();
            let stop = ca && case == SessionCase::InterruptedRamp && *stage == "rate_ramp";
            let stall =
                stop || (ca && case == SessionCase::CandidateStall && *stage == "fixed_rate");
            let diverged = !ca && case == SessionCase::BaselineDivergence && *stage == "fixed_rate";
            let exit = u8::from(stall || diverged);
            fs::write(dir.join("pytest.exit"), exit.to_string()).unwrap();
            for (idx, rate) in rates.iter().enumerate() {
                let t = start + idx as u64 * hold;
                lines += &format!(
                    "{}\n",
                    json!({"stage":"final","phase":format!("mix@{rate}"),"started":t,"ended":t+hold,"hold_seconds":hold,
                    "rate_target":rate,"pressure":if *rate>1{json!(["growing"])}else{json!([])},"valid":true,"ok":!stall,
                    "health":{"finality":{"advanced":if stall {0} else {42}}},
                    "resubmitted":{"attempts":4,"accepted":1,"error":1,"abandoned":0}})
                );
                if stop {
                    break;
                }
            }
            lines+=&json!({"stage":"summary","stalled_or_broken":stall || diverged,"state_problems":[],"converged_lfbs":!diverged,
                "drain_stall":null,"drain_seconds":10,"accepted":1,"finalized":1,"refused":2,"abandoned":0,"expired":0,"unsettled":0}).to_string();
            fs::write(dir.join("capacity.jsonl"), lines).unwrap();
            write(
                "capacity-deploys.jsonl",
                json!({"phase":"mix@1","submit":start+601,"node_finalized":times}),
            );
            let result = capture();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let mut identity = Vec::new();
            for item in record(&out.join("index.json")).unwrap()["records"]
                .as_array()
                .unwrap()
            {
                let v = record(&out.join(item["path"].as_str().unwrap())).unwrap();
                assert_ne!(v["payload"]["n"], "77");
                if v["event_kind"] == "identity" {
                    identity.push(v["node_id"].as_str().unwrap().to_owned());
                }
                f.records.push(v);
            }
            assert!(identity.is_sorted());
            if case == SessionCase::Healthy && ca && *stage == "fixed_rate" {
                fs::rename(&out, dir.join("saved")).unwrap();
                let mut adapter = record(&dir.join("adapter.json")).unwrap();
                adapter["hold_seconds"] = 1.into();
                write("adapter.json", adapter.clone());
                assert!(!capture().status.success());
                adapter["hold_seconds"] = hold.into();
                write("adapter.json", adapter);
                fs::write(dir.join("pytest.exit"), "1").unwrap();
                assert!(!capture().status.success());
                fs::remove_dir_all(&out).unwrap();
                fs::write(dir.join("pytest.exit"), "0").unwrap();
                fs::remove_dir_all(raw.join("metrics/drained")).unwrap();
                assert!(capture().status.success());
                assert_eq!(
                    record(&out.join("index.json")).unwrap()["records"]
                        .as_array()
                        .unwrap()
                        .len(),
                    9
                );
            }
        }
    }
    f.run()
}

#[test]
fn captured_capacity_sessions_supply_a_paired_fit() {
    let (exit, report) = captured_pair(SessionCase::Healthy);
    assert_eq!(exit, 0, "{report}");
    let fixed = &report["roles"]["candidate"]["fixed_run"];
    assert_eq!(fixed["lfb_stalls"], "0");
    assert_eq!(fixed["refusal_attempts"], "4");
    assert_eq!(fixed["resubmissions"], "4");
    assert_eq!(fixed["resubmission_errors"], "1");
    assert_eq!(report["candidate_qualification"], "qualified");
    assert_eq!(report["scaling"]["verdict"], "better");
    for entry in report["alin"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["node_id"] == "readonly")
    {
        let bounds = if entry["series"] == profile::ALIN_SERIES[0] {
            json!([1, 1])
        } else {
            json!([0, 0])
        };
        assert_eq!(entry["window_values"], bounds);
    }
    for (role, expected) in [("candidate", 1.), ("baseline", 2.)] {
        assert!((report["scaling"][role]["slope"].as_f64().unwrap() - expected).abs() < 1e-6);
    }
}

#[test]
fn capture_preserves_capacity_failures_for_each_role() {
    let (exit, report) = captured_pair(SessionCase::CandidateStall);
    assert_eq!(exit, 1);
    assert_eq!(report["outcome"], "non-passing");
    assert_eq!(report["roles"]["candidate"]["fixed_run"]["lfb_stalls"], "1");
    assert_eq!(report["product_failures"].as_array().unwrap().len(), 1);
    assert_eq!(report["product_failures"][0]["kind"], "lfb_stall");
    let (exit, report) = captured_pair(SessionCase::BaselineDivergence);
    assert_eq!(exit, 0);
    assert_eq!(report["outcome"], "comparison");
    assert_eq!(report["candidate_qualification"], "qualified");
    assert_eq!(report["baseline_failures"].as_array().unwrap().len(), 1);
    assert_eq!(
        report["baseline_failures"][0]["kind"],
        "drain_not_converged"
    );
    assert_eq!(
        report["baseline_failures"][0]["details"]["converged"],
        false
    );
    let (_, report) = captured_pair(SessionCase::InterruptedRamp);
    assert_eq!(report["outcome"], "non-passing");
    assert!(report["shared_rate"].is_null());
}

#[test]
fn capture_retains_other_nodes_when_a_scaling_log_is_missing() {
    let (exit, report) = captured_pair(SessionCase::MissingSamples);
    assert_eq!(exit, 1);
    assert_eq!(report["outcome"], "incomplete");
    assert_eq!(report["scaling"]["verdict"], "incomplete");
    assert_eq!(missing(&report), vec![
        "scaling_sample:baseline:1:validator-4"
    ]);
}

#[test]
fn capture_checks_measured_violations_against_counter_deltas() {
    let (_, report) = captured_pair(SessionCase::WindowViolation);
    assert_eq!(report["candidate_qualification"], "non-passing");
    assert_eq!(
        report["product_failures"][0]["series"],
        "v7.linearizer.alin-holds"
    );
    let (_, report) = captured_pair(SessionCase::UnmatchedCounter);
    assert_eq!(report["candidate_qualification"], "incomplete");
    assert!(missing(&report).contains(&"alin:readonly:v7.linearizer.alin-holds".to_owned()));
}
