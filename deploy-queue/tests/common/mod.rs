//! A stand-in node serving the node's HTTP API and event stream, and a queue
//! engine and event link running against it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::{Cosigned, Signed};
use deploy_queue::deploy::QueuedDeploy;
use deploy_queue::engine::{Engine, EngineHandle, COMMAND_BUFFER};
use deploy_queue::events::run_event_link;
use deploy_queue::node::NodeHttp;
use deploy_queue::record::QueueState;
use deploy_queue::store::QueueStore;
use models::casper::DeployDataProto;
use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::cost_deploy_data::DeployData as OfferBody;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
// Changed by the dev merge of 2026-11-18 (DR-138 item 18): the queue releases
// offered deploys, so the stand-in node takes the offered request.
// use models::rust::deploy_request::DeployRequest;
use models::rust::deploy_request::OfferedDeployRequest;
use models::rust::phlo_controls::PhloControlsV1;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered path decodes the V3
// intent only (decision 2), and the amounts are U256 (D1). The import was:
// use models::rust::phlo_intent::PhloFundingIntentV1;
use models::rust::phlo_intent::{
    PhloConversionCompositionV3, PhloFundingIntentV1, PhloFundingIntentV3,
    PhloFundingIntentV3Limits,
};
use models::rust::phlo_schedule::{PhloResourceClassV1, PhloScheduleV1};
use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
use prost::Message as _;
use serde_json::{json, Value};
use shared::rust::u256::U256;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct FakeNode {
    pub status: Arc<Mutex<Value>>,
    pub deploy_answer: Arc<Mutex<(StatusCode, Value)>>,
    pub deploy_status: Arc<Mutex<Value>>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 18).
    // received: Arc<Mutex<Vec<DeployRequest>>>,
    received: Arc<Mutex<Vec<OfferedDeployRequest>>>,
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
            deploy_status: Arc::new(Mutex::new(
                json!({"state":"Pending","rejection_count":0,"latest_block_hash":null}),
            )),
            received: Arc::new(Mutex::new(Vec::new())),
            events,
            disconnect,
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 18).
    // pub fn received(&self) -> Vec<DeployRequest> { self.received.lock().unwrap().clone() }
    pub fn received(&self) -> Vec<OfferedDeployRequest> { self.received.lock().unwrap().clone() }

    pub fn emit(&self, event: Value) { self.events.send(event.to_string()).unwrap(); }

    pub async fn serve(self) -> String {
        let router = Router::new()
            .route("/api/status", get(status))
            // Changed by the dev merge of 2026-11-18 (DR-138 item 18): the queue
            // releases through the node's offered route.
            // .route("/api/deploy", post(take_deploy))
            .route("/api/deploy/offered", post(take_deploy))
            .route("/api/deploy-finalization-status/{sig}", get(deploy_status))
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

// Changed by the dev merge of 2026-11-18 (DR-138 item 18).
// async fn take_deploy(State(node): State<FakeNode>, Json(request): Json<DeployRequest>) -> Response {
async fn take_deploy(
    State(node): State<FakeNode>,
    Json(request): Json<OfferedDeployRequest>,
) -> Response {
    node.received.lock().unwrap().push(request);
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

/// Added by the dev merge of 2026-11-18 (DR-138 item 18): the deploy of seed
/// `seed`, an offer signed with the key `[seed; 32]` at timestamp `seed`.
pub fn deploy(valid_after: i64, shard_id: &str, seed: u8) -> QueuedDeploy {
    offer(valid_after, shard_id, i64::from(seed), [seed; 32])
}

/// Added by the dev merge of 2026-11-18 (DR-138 item 18): an offer that the
/// queue takes.
pub fn offer(valid_after: i64, shard_id: &str, time_stamp: i64, key: [u8; 32]) -> QueuedDeploy {
    QueuedDeploy::offered(offer_proto(valid_after, shard_id, time_stamp, key))
        .expect("the queue takes the test offer")
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is the U256 1 (it was the
// `i64` 1).
/// Added by the dev merge of 2026-11-18 (DR-138 item 18): a signed offer at
/// price 1 and phlo limit 100000. Its funding intent is canonical; the
/// stand-in node does not check its policy.
pub fn offer_proto(
    valid_after: i64,
    shard_id: &str,
    time_stamp: i64,
    key: [u8; 32],
) -> DeployDataProto {
    offer_proto_with_phlo_limit(valid_after, shard_id, time_stamp, key, 100_000)
}

/// Added by the ca-canary merge of 2026-11-25: `offer_proto` with the phlo limit
/// as a parameter, for ca-canary's phlo limit cap test.
pub fn offer_proto_with_phlo_limit(
    valid_after: i64,
    shard_id: &str,
    time_stamp: i64,
    key: [u8; 32],
    phlo_limit: i64,
) -> DeployDataProto {
    let limits = offered_funded_v6_limits().envelope.payload;
    let body = OfferBody {
        parameters: Vec::new(),
        term: "new x in { x!(1) }".to_string(),
        language: "rholang".to_string(),
        time_stamp,
        valid_after_block_number: valid_after,
        shard_id: shard_id.to_string(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
    };
    // Changed by the ca-canary merge of 2026-11-25: the phlo limit is a parameter. It was:
    // let payload = OfferedFundedDeploy::new(body, funding(), 100_000, U256::ONE, limits)
    let payload = OfferedFundedDeploy::new(body, funding(), phlo_limit, U256::ONE, limits)
        .expect("the test offer is valid");
    let signed = Cosigned::create_single_envelope(
        payload,
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&key),
    )
    .expect("the test offer signs");
    OfferedFundedDeploy::to_proto(&signed).expect("the test offer encodes")
}

/// Added by the dev merge of 2026-11-18 (DR-138 item 18): the protobuf that
/// the queue stores for `deploy`.
pub fn proto(deploy: &QueuedDeploy) -> DeployDataProto {
    DeployDataProto::decode(deploy.wire()).expect("a queued deploy stores its protobuf")
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the funding is a V3 intent with no grant
// use and no conversion around the base record (decision 2), encoded with the limits of the offered
// decode, and its price ceiling, owner ceiling, schedule price, total exposure and source caps are
// U256 (D1). They were the literals 1, 1, 1, 100_000, 100_000 and 100_000, and the base record was
// encoded directly with `.encode(limits)`.
fn funding() -> Vec<u8> {
    let limits = offered_funded_v6_limits().envelope.payload.funding;
    let controls = PhloControlsV1 {
        limit: 100_000,
        price_ceiling: U256::ONE,
        required_owner_ceilings: vec![U256::ONE],
        permitted_schedules: vec![PhloScheduleV1 {
            protocol_version: 6,
            network: b"test",
            shard: b"root",
            settlement_asset: b"REV",
            settlement_unit: b"atomic-REV",
            decimal_scale: 8,
            classes: vec![PhloResourceClassV1 {
                identity: b"compute",
                measurement_unit: b"phlo",
                measurement_rule: [1; 32],
                valuation_rule: [2; 32],
                weight: 1,
            }],
            actual_price: U256::ONE,
            compatibility_rule: [3; 32],
        }],
    };
    let schedule_commitment = controls.permitted_schedules[0]
        .digest(limits.controls().schedule(1))
        .expect("the test schedule digests");
    PhloFundingIntentV3 {
        base: PhloFundingIntentV1 {
            controls,
            schedule_commitment,
            total_exposure: U256::from_u64(100_000),
            sources: vec![PhloSourcePolicyV1::new(
                b"custody",
                U256::from_u64(100_000),
                U256::from_u64(100_000),
                true,
                vec![],
                PhloSourceLimits {
                    wire: limits.wire,
                    resource_permissions: 0,
                    authority_nodes: 0,
                },
            )
            .expect("the test source policy is valid")],
        },
        grant_uses: Vec::new(),
        conversion: PhloConversionCompositionV3::NoConversion,
    }
    .encode(PhloFundingIntentV3Limits {
        wire: limits.wire,
        base: limits,
        grant_uses: limits.wire.total_bytes / 8,
        grant_id_bytes: limits.wire.field_bytes,
        quote_evidence_bytes: limits.wire.field_bytes,
    })
    .expect("the test funding intent encodes")
}

/// Changed by the dev merge of 2026-11-18 (DR-138 item 18): dev's deploy
/// builder, renamed. A body-only deploy is refused, as the node refuses it.
pub fn body_only_deploy(valid_after: i64, shard_id: &str, seed: u8) -> Signed<DeployData> {
    Signed::create(
        DeployData {
            term: "new x in { x!(1) }".to_string(),
            time_stamp: i64::from(seed),
            phlo_price: 1.into(),
            // Changed by the ca-canary merge of 2026-11-25: ca-canary's phlo limit parameter is
            // on the offer builder, and the body-only builder keeps dev's limit. It was:
            // phlo_limit,
            phlo_limit: 100_000,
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
