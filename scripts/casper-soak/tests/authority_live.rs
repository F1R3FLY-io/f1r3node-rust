use std::fs;
use std::path::Path;

use casper_soak::{artifact, encoded, hash, parse};
use serde_json::{json, Value};

#[path = "../src/authority_incarnation.rs"]
#[cfg(target_os = "linux")]
mod incarnation;

fn save(root: &Path, name: &str, bytes: &[u8]) -> Value {
    fs::write(root.join(name), bytes).unwrap();
    json!({"path":name,"bytes":bytes.len(),"sha256":hash(bytes)})
}

#[test]
#[ignore]
fn workload_driver_fixture() {
    let request_path = std::env::var("CASPER_AUTHORITY_STEP_REQUEST").unwrap();
    let output_path = std::env::var("CASPER_AUTHORITY_STEP_OUTPUT").unwrap();
    let output = Path::new(&output_path);
    let bytes = fs::read(request_path).unwrap();
    let request = parse(&bytes).unwrap();
    let input = Path::new(request["input_root"].as_str().unwrap());
    let fixture = parse(&artifact(input, &request["inputs"]["fixture"]).unwrap()).unwrap();
    let mode = fixture["mode"].as_str().unwrap();
    if mode == "timeout" {
        save(
            output,
            "pid.json",
            &encoded(&json!({"pid":std::process::id()})).unwrap(),
        );
        std::thread::sleep(std::time::Duration::from_secs(120));
    }
    if mode == "exit" || (mode == "late_exit" && request["step"]["index"] == 2) {
        std::process::exit(17);
    }
    let mut exports = json!({});
    for role in ["dag", "electorate", "justification"] {
        let mut data = artifact(input, &request["inputs"][role]).unwrap();
        if mode == "changed_input" && role == "dag" {
            data.push(b' ');
        }
        exports[role] = save(output, &format!("{role}.json"), &data);
    }
    let mut result = json!({"schema_version":1,"request_sha256":hash(&bytes),"step":request["step"],
        "status":"applied","observed_inputs":exports,"snapshot_digest":"a".repeat(64)});
    match mode {
        "replay" => result["request_sha256"] = json!("0".repeat(64)),
        "reorder" => result["step"]["index"] = json!(999),
        "snapshot" => result["snapshot_digest"] = json!("0".repeat(64)),
        "unknown" => result["status"] = json!("unknown"),
        "missing_export" => {
            result["observed_inputs"]
                .as_object_mut()
                .unwrap()
                .remove("dag");
        }
        _ => {}
    }
    save(output, "result.json", &encoded(&result).unwrap());
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use casper_soak::record;

    use super::*;

    fn now() -> u64 {
        let mut value = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        assert_eq!(
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut value) },
            0
        );
        value.tv_sec as u64 * 1_000_000_000 + value.tv_nsec as u64
    }

    fn clock_id() -> String {
        format!(
            "linux-monotonic:{}",
            fs::read_to_string("/proc/sys/kernel/random/boot_id")
                .unwrap()
                .trim()
        )
    }

    fn available(value: Value, digest: char) -> Value {
        json!({"availability":"available","input_digest":digest.to_string().repeat(64),"value":value})
    }

    #[test]
    #[ignore]
    fn owned_observer_fixture() {
        let mut binding = parse(std::env::var("SOAK_OWNED_BINDING").unwrap().as_bytes()).unwrap();
        let socket = binding["socket"].as_str().unwrap().to_owned();
        let marker = format!("{socket}.started");
        let restarted = Path::new(&marker).exists();
        fs::write(marker, b"started").unwrap();
        let stat = fs::read_to_string("/proc/self/stat").unwrap();
        binding["node_pid"] = std::process::id().into();
        binding["process_start_ticks"] = stat
            .rsplit_once(')')
            .unwrap()
            .1
            .split_whitespace()
            .nth(19)
            .unwrap()
            .parse::<u64>()
            .unwrap()
            .into();
        let listener = UnixListener::bind(socket).unwrap();
        for stream in listener.incoming() {
            use std::os::fd::AsRawFd;
            let stream = stream.unwrap();
            let mut peer: libc::ucred = unsafe { std::mem::zeroed() };
            let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            assert_eq!(
                unsafe {
                    libc::getsockopt(
                        stream.as_raw_fd(),
                        libc::SOL_SOCKET,
                        libc::SO_PEERCRED,
                        &mut peer as *mut _ as *mut _,
                        &mut length,
                    )
                },
                0
            );
            if peer.pid != unsafe { libc::getppid() } {
                continue;
            }
            let _ = serve(
                stream,
                &binding,
                if restarted { "incarnation" } else { "valid" },
            );
        }
    }

    struct Owner(std::process::Child);
    impl Drop for Owner {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn connect_owner(fixture: &mut Fixture, restart: bool) -> Owner {
        let root = fixture.root.path();
        let mut binding = fixture.envelope["manifest"]["runtime"]["authority_live"]["members"]
            ["bounded"]["binding"]
            .clone();
        binding["socket"] = json!(root.join("owned.sock"));
        let config = json!({"path":std::env::current_exe().unwrap(),"sha256":binding["executable_sha256"],"observer_socket":binding["socket"],
            "arguments":["--ignored","--exact","linux::owned_observer_fixture","--nocapture"],"working_directory":root});
        fs::write(root.join("process.json"), encoded(&config).unwrap()).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_casper-authority-process"))
            .arg("--config")
            .arg(root.join("process.json"))
            .arg("--output")
            .arg(root.join("owner"))
            .arg("--lifetime-ms")
            .arg("240000")
            .env(
                "SOAK_OWNED_BINDING",
                String::from_utf8(encoded(&binding).unwrap()).unwrap(),
            )
            .spawn()
            .unwrap();
        let guard = Owner(child);
        let until = Instant::now() + Duration::from_secs(30);
        let owner = loop {
            if root.join("owned.sock").exists() {
                if let Ok(owner) = record(&root.join("owner/owner.json")) {
                    break owner;
                }
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(5));
        };
        binding["node_pid"] = owner["child"]["pid"].clone();
        binding["process_start_ticks"] = owner["child"]["process_start_ticks"].clone();
        let spec =
            &mut fixture.envelope["manifest"]["runtime"]["authority_live"]["members"]["bounded"];
        spec["binding"] = binding;
        spec["process_owner"] = owner;
        fixture.envelope["request"]["fault_schedule"] = json!([{"fault_id":"fault-1","member_id":"bounded","node_id":"bounded",
            "incarnation":"12345678-1234-1234-1234-123456789abc","action":if restart {"restart"} else {"pause"},
            "trigger_event":if restart {"await_restart_receipt"} else {"evaluate"},"after":[],
            "ack_deadline":fixture.envelope["request"]["observation_deadline"]}]);
        if restart {
            fixture.envelope["request"]["scenario_kind"] = "restart".into();
            let member = &mut fixture.envelope["request"]["members"][0];
            member["predecessor_incarnation"] = member["incarnation"].clone();
            member["incarnation"] = "23456789-1234-1234-1234-123456789abc".into();
            let mut operations = Vec::new();
            for member in fixture.envelope["request"]["members"].as_array().unwrap() {
                for operation in [
                    "load_fixture",
                    "evaluate",
                    "await_restart_receipt",
                    "evaluate",
                ] {
                    operations.push(
                        json!({"index":operations.len(),"operation":operation,"member":member}),
                    );
                }
            }
            fixture.envelope["operations"] = json!(operations);
        }
        guard
    }

    #[test]
    fn live_pause_receipt_comes_from_an_owned_observed_process() {
        let mut fixture = Fixture::new("valid");
        let _owner = connect_owner(&mut fixture, false);
        fixture.run(0);
        let receipt = &fixture.receipts()[1];
        let ack = parse(
            &artifact(
                &fixture.root.path().join("output"),
                &receipt["observations"][0],
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(ack["event_kind"], "fault_ack");
        assert_eq!(ack["payload"]["observed_state"], "stopped");
        assert_eq!(ack["payload"]["resumed"], true);
        let snapshot = parse(
            &artifact(
                &fixture.root.path().join("output"),
                &receipt["observations"][1],
            )
            .unwrap(),
        )
        .unwrap();
        assert_ne!(ack["producer_sequence"], snapshot["producer_sequence"]);
    }

    #[test]
    fn live_restart_requires_exit_and_the_pinned_successor_capture() {
        let mut fixture = Fixture::new("valid");
        let _owner = connect_owner(&mut fixture, true);
        fixture.run(0);
        let receipts = fixture.receipts();
        assert_eq!(receipts.len(), 8);
        assert_eq!(receipts[1]["observations"], json!([]));
        let ack = parse(
            &artifact(
                &fixture.root.path().join("output"),
                &receipts[2]["observations"][0],
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(ack["event_kind"], "fault_ack");
        assert_eq!(ack["payload"]["prior_exit"], true);
        assert_eq!(ack["payload"]["ready"], true);
        assert_eq!(
            ack["payload"]["new_incarnation"],
            "23456789-1234-1234-1234-123456789abc"
        );
    }

    #[test]
    fn live_restart_enrolls_a_successor_from_the_verified_capture() {
        let mut fixture = Fixture::new("valid");
        let _owner = connect_owner(&mut fixture, true);
        fixture.envelope["request"]["members"][0]["incarnation"] = "pending-restart".into();
        fixture.envelope["request"]["members"][0]["incarnation_binding"] =
            "observed_restart".into();
        let member = fixture.envelope["request"]["members"][0].clone();
        for step in fixture.envelope["operations"].as_array_mut().unwrap() {
            if step["member"]["member_id"] == "bounded" {
                step["member"] = member.clone();
            }
        }
        fixture.run(0);
        let receipts = fixture.receipts();
        let root = fixture.root.path().join("output");
        let ack = parse(&artifact(&root, &receipts[2]["observations"][0]).unwrap()).unwrap();
        let evaluation = parse(&artifact(&root, &receipts[3]["observations"][0]).unwrap()).unwrap();
        assert_eq!(ack["incarnation"], ack["payload"]["new_incarnation"]);
        assert_ne!(ack["incarnation"], "pending-restart");
        assert_eq!(evaluation["incarnation"], ack["incarnation"]);
        for mode in [
            "candidate",
            "prior_exit",
            "ready",
            "predecessor",
            "clock",
            "late",
        ] {
            let mut invalid = ack.clone();
            match mode {
                "candidate" => invalid["candidate_id"] = "foreign".into(),
                "prior_exit" => invalid["payload"]["prior_exit"] = false.into(),
                "ready" => invalid["payload"]["ready"] = false.into(),
                "predecessor" => {
                    invalid["incarnation"] = member["predecessor_incarnation"].clone();
                    invalid["payload"]["new_incarnation"] =
                        member["predecessor_incarnation"].clone();
                }
                "clock" => invalid["time"]["clock_id"] = "foreign".into(),
                "late" => invalid["time"]["monotonic_ns"] = u64::MAX.to_string().into(),
                _ => unreachable!(),
            }
            assert!(
                incarnation::enroll(
                    &member,
                    fixture.envelope["request"]["fault_schedule"]
                        .as_array()
                        .unwrap(),
                    &invalid
                )
                .is_err(),
                "{mode}"
            );
        }
    }

    fn absent(reason: &str, digest: char) -> Value {
        json!({"availability":"unavailable","input_digest":digest.to_string().repeat(64),"reason":reason})
    }

    fn send(stream: &mut UnixStream, value: &Value) -> std::io::Result<()> {
        let bytes = encoded(value).unwrap();
        stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
        stream.write_all(&bytes)
    }

    fn serve(mut stream: UnixStream, binding: &Value, mode: &str) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let identity = json!({"schema_version":1,"incarnation":if mode == "incarnation" {"23456789-1234-1234-1234-123456789abc"} else {"12345678-1234-1234-1234-123456789abc"},
            "pid":binding["node_pid"],"process_start_ticks":binding["process_start_ticks"],
            "declared_source_revision":binding["source_revision"],"executable_sha256":binding["executable_sha256"],
            "configuration_sha256":binding["configuration_sha256"],"configuration_scope":"batch-a-public-config-v1"});
        send(
            &mut stream,
            &json!({"kind":"hello","permission":"read-only","clock":"observer-monotonic",
            "max_frame_bytes":1048576,"approved_request_sha256":binding["approved_request_sha256"],
            "sequence":1,"monotonic_ns":10,"challenge":"12345678-1234-1234-1234-123456789abc:1","identity":identity}),
        )?;
        let mut size = [0; 4];
        stream.read_exact(&mut size)?;
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        stream.read_exact(&mut bytes)?;
        let request = parse(&bytes).unwrap();
        let work = json!({"traversal":9,"metadata":8,"oracle":7,"clique":6,"signature":5,
            "allocation":4,"operations":39,"allocated_bytes":128,"clique_expansions":2,"maximum_depth":1});
        let mut response = json!({"kind":"authority_snapshot","identity":identity,"request_id":request["request_id"],
            "request_sha256":hash(&bytes),"approved_request_sha256":request["approved_request_sha256"],
            "sequence":2,"monotonic_ns":11,"clock":"observer-monotonic","live_profile_qualified":false,
            "result":{"availability":"available","value":{
                "scope":"batch-b2-detached-authority-evaluation","live_profile_qualified":false,
                "request":request["authority"],"snapshot_digest":"a".repeat(64),"authority_digest":"b".repeat(64),
                "targets":[{"target":"d".repeat(64),"input_scope":"captured_latest_messages","comparator":"ge",
                    "threshold_numerator":1,"threshold_denominator":3,
                    "oracle_decision":available(json!(true),'c'),
                    "oracle_witness":available(json!({"decision":true,"total_stake":"3","agreeing_stake":"3","clique_weight":"2","early_return":null}),'c'),
                    "original_fault_tolerance":available(json!((1.0f32/3.0).to_bits()),'c'),
                    "display_projection":absent("display_not_requested",'c'),
                    "persisted_fault_tolerance":absent("not_finalized",'a'),
                    "reference_comparison":{"availability":"not_requested"}}],
                "floor_result":available(json!({"outcome":"advance","hash":"e".repeat(64),"block_number":7}),'f'),
                "floor_comparison":{"availability":"not_requested"},"events":[],"coverage":null,
                "work":{"aggregate":work,"preparation":work,"measured":work,
                    "original":{"availability":"not_requested"},"reference":{"availability":"not_requested"},"complete":true,"failure":null}}}});
        if ["large_stakes", "stake_mismatch"].contains(&mode) {
            let scale = num_bigint::BigInt::from(1u8) << 140usize;
            let witness = &mut response["result"]["value"]["targets"][0]["oracle_witness"]["value"];
            witness["total_stake"] = json!((&scale * 3u8).to_string());
            witness["agreeing_stake"] = witness["total_stake"].clone();
            witness["clique_weight"] = json!((&scale * 2u8).to_string());
        }
        if mode == "malformed_stake" {
            response["result"]["value"]["targets"][0]["oracle_witness"]["value"]["total_stake"] =
                json!("3x");
        }
        if mode == "paired_heads" {
            let head = |mode: &str, hash: char| {
                available(
                    json!({
                        "mode":mode,"head":hash.to_string().repeat(64),
                        "lower_bound":{"hash":"a".repeat(64),"block_number":1,"rule":"finalized_floor"},
                        "common_ancestor":"a".repeat(64),"tips":[hash.to_string().repeat(64)],
                        "tip_scores":["3"],"score_count":1,"score_digest":"7".repeat(64),
                        "visited_blocks":2,"examined_edges":1
                    }),
                    'e',
                )
            };
            response["result"]["value"]["fork_choice"] = available(
                json!({
                    "input_digest":"e".repeat(64),"inputs":{"max_number_of_parents":2,
                    "approved_block_number":0,"latest_message_depth":20},
                "latest_messages":{"captured":1,"invalid":0,"not_held":0,"not_own_testimony":0,"used":1},
                "bounded":head("bounded", 'd'),
                    "reference":head("reference", 'e'),
                    "comparison":available(json!({"algorithm":"immutable-ghost-reference-v1",
                        "head_matches":false,"tips_match":false,"bounds_differ":false}), 'e')
                }),
                'e',
            );
        }
        if mode == "reference_mismatch" {
            response["result"]["value"]["targets"][0]["reference_comparison"] = available(
                json!({
                "algorithm":"immutable-subset-reference-v1","decision_matches":false,"measured_decision":true,
                "original_matches":false,"reference":{"decision":false,"original_bits":0,"total_stake":"3",
                    "agreeing_stake":"3","clique_weight":"2"}}),
                'c',
            );
        }
        send(&mut stream, &response)
    }

    struct Fixture {
        root: tempfile::TempDir,
        envelope: Value,
        stop: Arc<AtomicBool>,
        captures: Arc<AtomicUsize>,
        server: Option<thread::JoinHandle<()>>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            self.server.take().unwrap().join().unwrap();
            if let Ok(base) = std::env::var("SOAK_AUTHORITY_LIVE_EVIDENCE") {
                let destination = Path::new(&base).join(self.root.path().file_name().unwrap());
                for path in casper_soak::walk(self.root.path()).unwrap() {
                    if matches!(
                        path.extension().and_then(|s| s.to_str()),
                        Some("json" | "txt")
                    ) {
                        let retained =
                            destination.join(path.strip_prefix(self.root.path()).unwrap());
                        fs::create_dir_all(retained.parent().unwrap()).unwrap();
                        fs::copy(path, retained).unwrap();
                    }
                }
            }
        }
    }

    impl Fixture {
        fn new(mode: &str) -> Self {
            let root = tempfile::Builder::new()
                .prefix("authority-live-")
                .tempdir()
                .unwrap();
            let socket = root.path().join("observer.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            listener.set_nonblocking(true).unwrap();
            let stat = fs::read_to_string("/proc/self/stat").unwrap();
            let ticks: u64 = stat
                .rsplit_once(')')
                .unwrap()
                .1
                .split_whitespace()
                .nth(19)
                .unwrap()
                .parse()
                .unwrap();
            let exe = fs::read("/proc/self/exe").unwrap();
            let binding = json!({"socket":socket,"node_pid":std::process::id(),"process_start_ticks":ticks,
                "source_revision":"2".repeat(40),"executable_sha256":hash(&exe),"configuration_sha256":"3".repeat(64),
                "approved_request_sha256":"4".repeat(64),"request_id":"01234567-89ab-cdef-0123-456789abcdef","timeout_ms":10_000});
            let mut inputs = json!({});
            for role in ["dag", "electorate", "justification", "fixture"] {
                inputs[role] = save(
                    root.path(),
                    &format!("{role}.json"),
                    &encoded(&json!({"role":role,"mode":mode})).unwrap(),
                );
            }
            let members:Vec<_> = ["bounded", "reference"].into_iter().map(|mode|
                json!({"member_id":mode,"evaluation_mode":mode,"candidate_id":"fixture","node_id":mode,
                    "node_revision":"2".repeat(40),"node_binary_digest":hash(&exe),"incarnation":"12345678-1234-1234-1234-123456789abc",
                    "dag_digest":inputs["dag"]["sha256"],"electorate_digest":inputs["electorate"]["sha256"],"justification_digest":inputs["justification"]["sha256"]})).collect();
            let mut authority =
                json!({"targets":["d".repeat(64)],"original":true,"reference":true,"strict":false});
            if mode == "paired_heads" {
                authority["fork_choice"] = json!({"reference":true});
            }
            let member_config = json!({"binding":binding,"authority":authority,"target":"d".repeat(64),"configuration_sha256":"3".repeat(64)});
            let manifest = json!({"manifest_digest":"5".repeat(64),"run_id":"fixture-live","phase":"pre_pr216_merge","evidence_kind":"node_observation","policy_variant":"baseline",
                "candidate_id":"fixture","node_revision":"2".repeat(40),"node_binary_digest":hash(&exe),
                "runtime":{"authority_live":{"driver":{"path":std::env::current_exe().unwrap(),"sha256":hash(&exe),"bytes":exe.len(),
                    "arguments":["--ignored","--exact","workload_driver_fixture","--nocapture"]},
                    "members":{"bounded":member_config,"reference":member_config}}}});
            let mut operations = Vec::new();
            for member in &members {
                for operation in ["load_fixture", "evaluate"] {
                    operations.push(
                        json!({"index":operations.len(),"operation":operation,"member":member}),
                    );
                }
            }
            let request = json!({"manifest_digest":"5".repeat(64),"run_id":"fixture-live","phase":"pre_pr216_merge","evidence_kind":"node_observation",
                "policy_variant":"baseline","scenario_kind":"threshold_boundary","scenario_id":"scenario","pair_id":"pair","seed":"1","segment":"1","iteration":"1",
                "protocol_context":{},"metadata_availability":"complete","threshold_inputs":{"q":"2","S":"3","agreeing_stake":"3","n":"1","d":"3"},
                "members":members,"inputs":inputs,"fault_schedule":[],"observation_deadline":{"clock_id":clock_id(),"monotonic_ns":(now()+180_000_000_000).to_string()}});
            let envelope = json!({"schema_version":1,"execution_nonce":"6".repeat(64),"manifest":manifest,"request":request,
                "operations":operations,"input_root":root.path(),"output_root":root.path().join("output"),"timeout_ms":120_000});
            let stop = Arc::new(AtomicBool::new(false));
            let thread_stop = stop.clone();
            let captures = Arc::new(AtomicUsize::new(0));
            let thread_captures = captures.clone();
            let server_mode = mode.to_owned();
            let server = thread::spawn(move || {
                while !thread_stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            thread_captures.fetch_add(1, Ordering::SeqCst);
                            let _ = serve(stream, &binding, &server_mode);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => panic!("{e}"),
                    }
                }
            });
            Self {
                root,
                envelope,
                stop,
                captures,
                server: Some(server),
            }
        }

        fn run(&self, code: i32) -> Value {
            let request = self.root.path().join("envelope.json");
            fs::write(&request, encoded(&self.envelope).unwrap()).unwrap();
            let result = Command::new(env!("CARGO_BIN_EXE_casper-authority-live"))
                .arg("--request")
                .arg(request)
                .arg("--output")
                .arg(self.root.path().join("output"))
                .output()
                .unwrap();
            assert_eq!(
                result.status.code(),
                Some(code),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            parse(&result.stdout).unwrap()
        }

        fn receipts(&self) -> Vec<Value> {
            let output = self.root.path().join("output");
            let inventory = record(&output.join("execution.json")).unwrap();
            inventory["receipts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| parse(&artifact(&output, r).unwrap()).unwrap())
                .collect()
        }
    }

    #[test]
    fn live_driver_and_observer_bind_inputs_without_inventing_measurements() {
        let fixture = Fixture::new("valid");
        let report = fixture.run(0);
        assert_eq!(report["qualification"], "pending");
        assert_eq!(report["profile_verdict"], "blocked");
        assert_eq!(fixture.captures.load(Ordering::SeqCst), 8);
        let receipts = fixture.receipts();
        assert_eq!(receipts.len(), 4);
        let output = fixture.root.path().join("output");
        let mut previous = Value::Null;
        let inventory = record(&output.join("execution.json")).unwrap();
        for (i, receipt) in receipts.iter().enumerate() {
            assert_eq!(receipt["status"], "applied");
            assert_eq!(receipt["previous_receipt_sha256"], previous);
            assert_eq!(
                receipt["request_sha256"],
                hash(&encoded(&fixture.envelope).unwrap())
            );
            previous = inventory["receipts"][i]["sha256"].clone();
        }
        let observation =
            parse(&artifact(&output, &receipts[1]["observations"][0]).unwrap()).unwrap();
        assert_eq!(observation["payload"]["head"]["presence"], "missing");
        assert_eq!(observation["payload"]["work"]["presence"], "missing");
        assert_eq!(
            observation["payload"]["finality"]["value"]["decision"],
            "not_finalized"
        );
        assert_eq!(
            observation["payload"]["finality"]["value"]["threshold_pass"],
            true
        );
        assert_eq!(
            observation["payload"]["finality"]["value"]["projection"]["presence"],
            "missing"
        );
        let reference =
            parse(&artifact(&output, &receipts[3]["observations"][0]).unwrap()).unwrap();
        assert_eq!(reference["payload"]["finality"]["presence"], "missing");
    }

    #[test]
    fn live_driver_rejects_replays_changed_inputs_and_snapshot_mismatch() {
        for mode in [
            "replay",
            "reorder",
            "changed_input",
            "missing_export",
            "snapshot",
            "incarnation",
            "exit",
        ] {
            let fixture = Fixture::new(mode);
            let report = fixture.run(1);
            assert_eq!(report["status"], "incomplete", "{mode}");
            assert_eq!(fixture.receipts()[0]["status"], "unknown", "{mode}");
            assert_eq!(report["errors"].as_array().unwrap().len(), 1);
        }
    }

    #[test]
    fn live_driver_compares_decimal_stakes_above_i128_exactly() {
        let mut fixture = Fixture::new("large_stakes");
        let scale = num_bigint::BigInt::from(1u8) << 140usize;
        for (field, multiplier) in [("S", 3u8), ("agreeing_stake", 3), ("q", 2)] {
            fixture.envelope["request"]["threshold_inputs"][field] =
                json!((&scale * multiplier).to_string());
        }
        fixture.run(0);
        let observation = parse(
            &artifact(
                &fixture.root.path().join("output"),
                &fixture.receipts()[1]["observations"][0],
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            observation["payload"]["finality"]["value"]["threshold_pass"],
            true
        );
    }

    #[test]
    fn live_driver_rejects_mismatched_and_malformed_decimal_stakes() {
        for mode in ["stake_mismatch", "malformed_stake"] {
            let fixture = Fixture::new(mode);
            let report = fixture.run(1);
            assert_eq!(report["status"], "incomplete", "{mode}");
            assert!(!report["errors"].as_array().unwrap().is_empty(), "{mode}");
        }
    }

    #[test]
    fn missing_driver_and_unapplied_steps_remain_unknown() {
        for absent_driver in [true, false] {
            let mut fixture = Fixture::new("unknown");
            if absent_driver {
                fixture.envelope["manifest"]["runtime"]["authority_live"]["driver"] = Value::Null;
            }
            fixture.run(1);
            let receipts = fixture.receipts();
            assert!(receipts.iter().all(|r| r["status"] == "unknown"));
            let observation = parse(
                &artifact(
                    &fixture.root.path().join("output"),
                    &receipts[1]["observations"][0],
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(
                observation["payload"]["evaluation_receipt"]["value"]["status"],
                "unknown"
            );
        }
    }

    #[test]
    fn deadline_before_driver_launch_preserves_partial_inventory() {
        let mut fixture = Fixture::new("timeout");
        fixture.envelope["timeout_ms"] = json!(1);
        let report = fixture.run(1);
        assert_eq!(report["status"], "incomplete");
        assert_eq!(report["receipt_count"], 0);
        assert!(fixture.receipts().is_empty());
        assert!(report["captures"].as_array().unwrap().is_empty());
        assert_eq!(report["errors"].as_array().unwrap().len(), 1);
        assert!(
            matches!(
                report["errors"][0]["error"].as_str(),
                Some("The execution deadline expired." | "The capture deadline expired.")
            ),
            "{report}"
        );
        assert!(!fixture
            .root
            .path()
            .join("output/step-00/application")
            .exists());
    }

    #[test]
    fn deadlines_preserve_partial_inventory_and_stop_the_driver() {
        let mut fixture = Fixture::new("timeout");
        fixture.envelope["timeout_ms"] = json!(10_000);
        let start = Instant::now();
        let report = fixture.run(1);
        assert!(start.elapsed() < Duration::from_secs(60));
        assert_eq!(report["status"], "incomplete");
        assert_eq!(report["receipt_count"], 0);
        assert!(fixture.receipts().is_empty());
        assert_eq!(report["captures"].as_array().unwrap().len(), 1);
        assert_eq!(
            report["errors"],
            json!([{"step":0,"error":"The workload driver deadline expired."}]),
            "{report}"
        );
        let pid = record(
            &fixture
                .root
                .path()
                .join("output/step-00/application/pid.json"),
        )
        .unwrap()["pid"]
            .as_u64()
            .unwrap();
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn invalid_schedule_scope_clock_and_faults_do_not_launch() {
        for mode in ["schedule", "scope", "clock", "fault"] {
            let mut fixture = Fixture::new("valid");
            match mode {
                "schedule" => fixture.envelope["operations"][0]["operation"] = json!("evaluate"),
                "scope" => {
                    fixture.envelope["request"]["evidence_kind"] = json!("synthetic_fixture")
                }
                "clock" => {
                    fixture.envelope["request"]["observation_deadline"]["clock_id"] =
                        json!("foreign")
                }
                "fault" => {
                    fixture.envelope["request"]["fault_schedule"] = json!([{"action":"pause"}])
                }
                _ => unreachable!(),
            }
            fixture.run(2);
            assert!(!fixture.root.path().join("output").exists());
            assert_eq!(fixture.captures.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn bad_driver_pin_prevents_execution() {
        let mut fixture = Fixture::new("valid");
        fixture.envelope["manifest"]["runtime"]["authority_live"]["driver"]["sha256"] =
            json!("0".repeat(64));
        fixture.run(1);
        assert!(!fixture
            .root
            .path()
            .join("output/step-00/application/driver")
            .exists());
        assert_eq!(fixture.captures.load(Ordering::SeqCst), 0);
    }
    #[test]
    fn reference_observations_preserve_a_real_comparison_disagreement() {
        let fixture = Fixture::new("reference_mismatch");
        fixture.run(0);
        let receipts = fixture.receipts();
        let output = fixture.root.path().join("output");
        let bounded = parse(&artifact(&output, &receipts[1]["observations"][0]).unwrap()).unwrap();
        let reference =
            parse(&artifact(&output, &receipts[3]["observations"][0]).unwrap()).unwrap();
        assert_eq!(
            bounded["payload"]["finality"]["value"]["threshold_pass"],
            true
        );
        assert_eq!(
            reference["payload"]["finality"]["value"]["threshold_pass"],
            false
        );
        assert_eq!(
            reference["payload"]["finality"]["value"]["original_ft"]["value"]["numerator"],
            "0"
        );
    }

    #[test]
    fn driver_failure_retains_prior_evaluations() {
        let fixture = Fixture::new("late_exit");
        fixture.run(1);
        let receipts = fixture.receipts();
        assert_eq!(receipts.len(), 3);
        assert_eq!(receipts[0]["status"], "applied");
        assert_eq!(receipts[1]["observations"].as_array().unwrap().len(), 1);
        assert_eq!(receipts[2]["status"], "unknown");
    }

    #[test]
    fn live_snapshot_selects_its_own_captured_evaluator_head() {
        let fixture = Fixture::new("paired_heads");
        fixture.run(0);
        let output = fixture.root.path().join("output");
        for (index, expected) in [(1, 'd'), (3, 'e')] {
            let observation =
                parse(&artifact(&output, &fixture.receipts()[index]["observations"][0]).unwrap())
                    .unwrap();
            assert_eq!(observation["payload"]["head"]["presence"], "observed");
            assert_eq!(
                observation["payload"]["head"]["value"],
                expected.to_string().repeat(64)
            );
            assert_eq!(observation["payload"]["work"]["presence"], "missing");
        }
    }

    #[test]
    fn capture_ids_separate_steps_and_executions_and_reuse_stops_before_capture() {
        let mut all_ids = std::collections::BTreeSet::new();
        for _ in 0..2 {
            let fixture = Fixture::new("valid");
            fixture.run(0);
            let output = fixture.root.path().join("output");
            for step in 0..4 {
                for phase in ["before", "capture"] {
                    let request =
                        record(&output.join(format!("step-{step:02}/{phase}/request.json")))
                            .unwrap();
                    assert!(all_ids.insert(request["request_id"].as_str().unwrap().to_owned()));
                }
            }
            let captures = fixture.captures.load(Ordering::SeqCst);
            let replay = Command::new(env!("CARGO_BIN_EXE_casper-authority-live"))
                .arg("--request")
                .arg(fixture.root.path().join("envelope.json"))
                .arg("--output")
                .arg(&output)
                .output()
                .unwrap();
            assert!(!replay.status.success());
            assert_eq!(fixture.captures.load(Ordering::SeqCst), captures);
        }
        assert_eq!(all_ids.len(), 16);
    }
}
