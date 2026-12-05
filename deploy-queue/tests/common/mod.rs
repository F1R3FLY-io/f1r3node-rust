//! A stand-in node serving the node's HTTP API and event stream, and a queue
//! engine and event link running against it.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::Signed;
use deploy_queue::engine::{Engine, EngineHandle, COMMAND_BUFFER};
use deploy_queue::events::run_event_link;
use deploy_queue::node::NodeHttp;
use deploy_queue::record::QueueState;
use deploy_queue::store::QueueStore;
use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::deploy_request::DeployRequest;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct FakeNode {
    pub status: Arc<Mutex<Value>>,
    pub deploy_answer: Arc<Mutex<(StatusCode, Value)>>,
    pub failed_deploys: Arc<Mutex<HashSet<Vec<u8>>>>,
    pub deploy_status: Arc<Mutex<Value>>,
    received: Arc<Mutex<Vec<DeployRequest>>>,
    pub received_at: Arc<Mutex<Vec<Instant>>>,
    /// Text frames for every open event stream.
    pub events: broadcast::Sender<String>,
    /// Closes every open event stream, as a node restart would.
    pub disconnect: broadcast::Sender<()>,
}

impl FakeNode {
    pub fn new(highest: i64, lfb: i64) -> Self {
        let (events, _) = broadcast::channel(256);
        let (disconnect, _) = broadcast::channel(4);
        Self {
            status: Arc::new(Mutex::new(status_body(highest, lfb))),
            deploy_answer: Arc::new(Mutex::new((StatusCode::OK, json!("Success!")))),
            failed_deploys: Arc::new(Mutex::new(HashSet::new())),
            deploy_status: Arc::new(Mutex::new(
                json!({"state":"Pending","rejection_count":0,"latest_block_hash":null}),
            )),
            received: Arc::new(Mutex::new(Vec::new())),
            received_at: Arc::new(Mutex::new(Vec::new())),
            events,
            disconnect,
        }
    }

    pub fn received(&self) -> Vec<DeployRequest> { self.received.lock().unwrap().clone() }

    pub fn emit(&self, event: Value) { self.events.send(event.to_string()).unwrap(); }

    pub async fn serve(self) -> String {
        let router = Router::new()
            .route("/api/status", get(status))
            .route("/api/deploy", post(take_deploy))
            .route("/api/deploy-finalization-status/{sig}", get(deploy_status))
            .route("/api/deploy-finalization-status", post(reconcile))
            .route("/ws/events", get(events))
            .with_state(self);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{}", address)
    }
}

/// The node's status for a DAG whose highest block is `highest`. Like the
/// node, it reports the number of the next block as `latestBlockNumber`.
fn status_body(highest: i64, lfb: i64) -> Value {
    json!({
        "shardId": "root",
        "minPhloPrice": "1",
        "lastFinalizedBlockNumber": lfb,
        "latestBlockNumber": highest + 1,
        "deployLifespan": 50,
        "maxUserDeploysPerBlock": 4,
        "maxParentDepth": 25,
        "maxPhloLimit": 20_000_000,
        "isValidator": true,
        "isReadOnly": false,
    })
}

async fn status(State(node): State<FakeNode>) -> Json<Value> {
    Json(node.status.lock().unwrap().clone())
}

async fn deploy_status(State(node): State<FakeNode>) -> Json<Value> {
    Json(node.deploy_status.lock().unwrap().clone())
}

async fn reconcile(Json(request): Json<DeployRequest>) -> Json<Value> {
    request.to_signed().expect("forwarded signed deploy");
    Json(json!({"state":"Expired","basis_block_hash":"ab","basis_block_height":9}))
}

async fn take_deploy(State(node): State<FakeNode>, Json(request): Json<DeployRequest>) -> Response {
    let sig = request.to_signed().unwrap().sig.to_vec();
    node.received_at.lock().unwrap().push(Instant::now());
    node.received.lock().unwrap().push(request);
    if node.failed_deploys.lock().unwrap().contains(&sig) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "unknown_error", "message": "handler task panicked"})),
        )
            .into_response();
    }
    let (code, body) = node.deploy_answer.lock().unwrap().clone();
    (code, Json(body)).into_response()
}

async fn events(State(node): State<FakeNode>, upgrade: WebSocketUpgrade) -> Response {
    let events = node.events.subscribe();
    let disconnect = node.disconnect.subscribe();
    upgrade.on_upgrade(move |socket| forward(socket, events, disconnect))
}

async fn forward(
    mut socket: WebSocket,
    mut events: broadcast::Receiver<String>,
    mut disconnect: broadcast::Receiver<()>,
) {
    loop {
        tokio::select! {
            event = events.recv() => {
                let Ok(event) = event else {
                    return;
                };
                if socket.send(Message::Text(event.into())).await.is_err() {
                    return;
                }
            }
            _ = disconnect.recv() => {
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
        }
    }
}

pub struct Queue {
    pub handle: EngineHandle,
    tasks: Vec<JoinHandle<()>>,
}

impl Queue {
    pub async fn start(node_url: &str, data_dir: &std::path::Path) -> Self {
        let node = NodeHttp::new(node_url).unwrap();
        let store = QueueStore::open(data_dir).unwrap();
        let (commands, receiver) = mpsc::channel(COMMAND_BUFFER);
        let engine = Engine::new(store, node.clone(), commands.clone()).unwrap();
        let tasks = vec![
            tokio::spawn(async move { engine.run(receiver).await.unwrap() }),
            tokio::spawn({
                let commands = commands.clone();
                async move {
                    run_event_link(node, commands)
                        .await
                        .expect("the stand-in node fronts a validator")
                }
            }),
        ];
        let queue = Self {
            handle: EngineHandle::new(commands),
            tasks,
        };
        eventually("the queue connects", || async {
            queue.handle.snapshot().await.unwrap().connected
        })
        .await;
        queue
    }

    pub async fn state(&self, sig: &[u8]) -> Option<QueueState> {
        self.handle
            .status(sig.to_vec())
            .await
            .unwrap()
            .map(|view| view.state)
    }

    pub fn stop(self) {
        for task in self.tasks {
            task.abort();
        }
    }
}

pub async fn eventually<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..250 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting until {}", what);
}

pub fn deploy(valid_after: i64, shard_id: &str, seed: u8) -> Signed<DeployData> {
    deploy_with_phlo_limit(valid_after, shard_id, seed, 100_000)
}

pub fn deploy_with_phlo_limit(
    valid_after: i64,
    shard_id: &str,
    seed: u8,
    phlo_limit: i64,
) -> Signed<DeployData> {
    Signed::create(
        DeployData {
            term: "new x in { x!(1) }".to_string(),
            time_stamp: i64::from(seed),
            phlo_price: 1.into(),
            phlo_limit,
            valid_after_block_number: valid_after,
            shard_id: shard_id.to_string(),
            expiration_timestamp: None,
            parameters: Vec::new(),
        },
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[seed; 32]),
    )
    .unwrap()
}

pub fn finalized_verdict(sig: &[u8], block: i64) -> Value {
    json!({
        "event": "deploy-verdicts",
        "schema-version": 1,
        "payload": {"verdicts": [{"deploy-id": hex::encode(sig), "state": "finalized",
                    "rejection-count": 0, "block-hash": format!("{:064x}", block)}]}
    })
}
