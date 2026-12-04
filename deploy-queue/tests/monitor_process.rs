#![cfg(target_os = "linux")]

use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::deploy_request::DeployRequest;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};

struct Children(Vec<Child>);
impl Drop for Children {
    fn drop(&mut self) {
        for child in self.0.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Children {
    fn start(&mut self, work: &Path, name: &str, program: &Path, args: &[&str]) {
        let log = fs::File::create(work.join(format!("{name}.log"))).unwrap();
        self.0.push(
            Command::new(program)
                .args(args)
                .current_dir(work)
                .env("TOKIO_WORKER_THREADS", "2")
                .env("RUST_LOG", "info")
                .stdout(Stdio::from(log.try_clone().unwrap()))
                .stderr(Stdio::from(log))
                .spawn()
                .unwrap(),
        );
    }
}

async fn wait_json(client: &Client, url: &str, check: impl Fn(&Value) -> bool) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let mut last = Value::Null;
    while tokio::time::Instant::now() < deadline {
        if let Ok(response) = client.get(url).send().await {
            if let Ok(value) = response.json().await {
                last = value;
                if check(&last) {
                    return last;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("Timed out waiting for {url}, last response {last}");
}

fn client_from(octet: u8) -> Client {
    Client::builder()
        .no_proxy()
        .local_address(IpAddr::V4(Ipv4Addr::new(127, 0, 0, octet)))
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap()
}

fn unix(path: &Path) -> Client {
    Client::builder()
        .no_proxy()
        .unix_socket(path.to_owned())
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap()
}

fn signed(key: &PrivateKey, stamp: i64, valid_after: i64, phlo: i64) -> DeployRequest {
    let deploy = Signed::create(
        DeployData {
            term: "Nil".into(),
            time_stamp: stamp,
            phlo_price: 1.into(),
            phlo_limit: phlo,
            valid_after_block_number: valid_after,
            shard_id: "root".into(),
            expiration_timestamp: None,
            parameters: vec![],
        },
        Box::new(Secp256k1),
        key.clone(),
    )
    .unwrap();
    DeployRequest::from_signed(&deploy)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires an isolated loopback namespace, NODE_BINARY and DEPLOY_MONITOR_BINARY"]
async fn monitor_imports_and_evicts_only_the_selected_source() {
    let links = Command::new("ip")
        .args(["-o", "link", "show"])
        .output()
        .unwrap();
    assert!(links.status.success());
    assert_eq!(
        String::from_utf8(links.stdout).unwrap().lines().count(),
        1,
        "run the test inside an isolated network namespace with only loopback"
    );
    let bin = |name| fs::canonicalize(std::env::var(name).unwrap()).unwrap();
    let node = bin("NODE_BINARY");
    let monitor = bin("DEPLOY_MONITOR_BINARY");
    let queue = std::env::var_os("DEPLOY_QUEUE_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_deploy-queue")));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let work = tempfile::Builder::new()
        .prefix("queue-monitor-")
        .tempdir()
        .unwrap();
    let dir = work.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let genesis = dir.join("run-local/data/standalone/genesis");
    fs::create_dir_all(&genesis).unwrap();
    fs::copy(
        root.join("run-local/genesis/standalone/wallets.txt"),
        genesis.join("wallets.txt"),
    )
    .unwrap();
    let (key, public_key) = Secp256k1.new_key_pair();
    fs::write(
        genesis.join("bonds.txt"),
        format!("{} 1000\n", hex::encode(public_key.bytes)),
    )
    .unwrap();
    let test_key = hex::encode(&key.bytes);
    let mut conf = fs::read_to_string(root.join("run-local/conf/standalone.conf")).unwrap();
    conf.push_str("\ncasper.heartbeat.enabled = false\nautopropose = false\napi-server.host = \"127.0.0.1\"\n");
    conf.push_str(&format!("casper.validator-private-key = \"{test_key}\"\n"));
    fs::write(dir.join("standalone.conf"), conf).unwrap();
    let mempool = dir.join("mempool.sock");
    let queue_sock = dir.join("queue.sock");
    let monitor_sock = dir.join("monitor.sock");
    let mut children = Children(Vec::new());
    children.start(dir, "node", &node, &[
        "run",
        "-s",
        "--config-file",
        "standalone.conf",
        "--host",
        "127.0.0.1",
        "--no-upnp",
        "--api-mempool-admin-socket",
        mempool.to_str().unwrap(),
    ]);
    let queue_args = [
        "--node-http",
        "http://127.0.0.1:40403",
        "--node-grpc",
        "http://127.0.0.1:40401",
        "--http-listen",
        "127.0.0.1:40503",
        "--grpc-listen",
        "127.0.0.1:40501",
        "--data-dir",
        "queue",
        "--admin-socket",
        queue_sock.to_str().unwrap(),
        "--monitor-activity",
    ];
    children.start(dir, "queue", &queue, &queue_args);
    let client = client_from(1);
    let state = wait_json(&client, "http://127.0.0.1:40503/queue/status", |v| {
        v["connected"] == true
    })
    .await;
    let tip = state["tip"].as_i64().unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let pending = signed(&key, stamp, tip, 100000);
    let control = signed(&key, stamp + 1, tip + 2, 100000);
    let refusal = signed(&key, stamp + 2, tip, 20000001);
    let endpoint = "http://127.0.0.1:40503/api/deploy";
    let selected = client_from(2);
    assert_eq!(
        selected
            .post(endpoint)
            .header("X-Forwarded-For", "192.0.2.18")
            .json(&pending)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        client_from(3)
            .post(endpoint)
            .json(&control)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        selected
            .post(endpoint)
            .json(&refusal)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let grpc_refusal = signed(&key, stamp + 3, tip, 20_000_001);
    let mut grpc = models::casper::v1::deploy_service_client::DeployServiceClient::connect(
        "http://127.0.0.1:40501",
    )
    .await
    .unwrap();
    let proto = DeployData::to_proto_ref(&grpc_refusal.to_signed().unwrap());
    grpc.do_deploy(proto).await.unwrap();
    let local_queue = unix(&queue_sock);
    let events = wait_json(
        &local_queue,
        "http://localhost/admin/deploy-events?after=0",
        |v| v.as_array().is_some_and(|events| events.len() == 4),
    )
    .await;
    assert_eq!(events[0]["ip"], "127.0.0.2");
    assert_eq!(events[0]["deploy_id"], pending.signature);
    assert_eq!(events[1]["ip"], "127.0.0.3");
    assert_eq!(events[2]["kind"], "phlo_limit_rejected");
    assert_eq!(events[3]["kind"], "phlo_limit_rejected");
    assert_eq!(events[3]["ip"], "127.0.0.1");
    assert_eq!(events[3]["deploy_id"], grpc_refusal.signature);
    let pending_url = format!(
        "http://localhost/admin/deploys/{}/evict-owned",
        pending.signature
    );
    let pool = unix(&mempool);
    let wrong = json!({"reason":"ownership control","ownership_proof":"00".repeat(32)});
    let mut reached_node = false;
    for _ in 0..80 {
        let response = pool.post(&pending_url).json(&wrong).send().await.unwrap();
        if response.status() == StatusCode::CONFLICT {
            assert_eq!(
                response.json::<Value>().await.unwrap()["outcome"],
                "ownership_mismatch"
            );
            reached_node = true;
            break;
        }
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        reached_node,
        "the candidate must reach the validator mempool"
    );
    fs::write(
        dir.join("monitor.json"),
        serde_json::to_vec(&json!({
            "mode":"enforce","verified_client_ips":true,"auto_ban":false,"poll_secs":1,
            "data_dir":dir.join("monitor"),"admin_socket":monitor_sock,
            "sources":[{"name":"standalone","queue_http":"http://127.0.0.1:40503",
            "queue_admin_socket":queue_sock,"mempool_admin_socket":mempool}]
        }))
        .unwrap(),
    )
    .unwrap();
    children.start(dir, "monitor", &monitor, &["--config", "monitor.json"]);
    let admin = unix(&monitor_sock);
    let activity = "http://localhost/admin/activity/127.0.0.2";
    let has_phase = |value: &Value, id: &str, phase: &str| {
        value["deploys"].as_array().is_some_and(|rows| {
            rows.iter()
                .any(|r| r["event"]["deploy_id"] == id && r["phase"] == phase)
        })
    };
    wait_json(&admin, activity, |v| {
        has_phase(v, &pending.signature, "submitted")
    })
    .await;
    assert!(admin
        .post("http://localhost/admin/blacklist/127.0.0.2")
        .json(&json!({"reason":"isolated test"}))
        .send()
        .await
        .unwrap()
        .status()
        .is_success());
    wait_json(&admin, activity, |v| {
        has_phase(v, &pending.signature, "evicted")
    })
    .await;
    let evict_url = format!("http://localhost/admin/deploys/{}/evict", pending.signature);
    let result = local_queue
        .post(&evict_url)
        .json(&json!({"reason":"verify receipt"}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(result["outcome"], "retries_stopped");
    let repeat = pool
        .post(&pending_url)
        .json(&json!({"reason":"verify removal","ownership_proof":result["ownership_proof"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        repeat.json::<Value>().await.unwrap()["outcome"],
        "already_evicted"
    );
    let control_url = format!(
        "http://127.0.0.1:40503/api/deploy-finalization-status/{}",
        control.signature
    );
    assert_eq!(
        client
            .get(control_url)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()["queue_state"],
        "queued"
    );
}
