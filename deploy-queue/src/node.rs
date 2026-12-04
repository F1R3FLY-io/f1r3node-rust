use std::time::Duration;

use models::rust::deploy_request::DeployRequest;
use reqwest::{StatusCode, Url};
use serde::Deserialize;
use shared::rust::token_amount::TokenAmount;

/// A request to the node that takes longer than this has failed; the queue
/// retries it.
const NODE_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("node address {0:?} is not a valid http(s) URL")]
    InvalidAddress(String),
    #[error("node request failed: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("node answered {status}: {body}")]
    Status { status: StatusCode, body: String },
}

/// The shard values the queue paces by, read from the node's status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShardValues {
    pub shard_id: String,
    pub min_phlo_price: TokenAmount,
    pub deploy_lifespan: i64,
    pub max_user_deploys_per_block: u32,
    pub max_parent_depth: i32,
    pub max_phlo_limit: i64,
}

/// The node's chain position and shard values at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainSnapshot {
    pub shard: ShardValues,
    /// The highest block number in the node's DAG. The node's status reports
    /// the next block number, one above it.
    pub tip: i64,
    pub lfb: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NodeStatus {
    #[serde(rename = "shardId")]
    pub shard_id: String,
    #[serde(rename = "minPhloPrice")]
    pub min_phlo_price: TokenAmount,
    #[serde(rename = "lastFinalizedBlockNumber")]
    pub last_finalized_block_number: i64,
    #[serde(rename = "latestBlockNumber")]
    pub latest_block_number: Option<i64>,
    #[serde(rename = "deployLifespan")]
    pub deploy_lifespan: Option<i64>,
    #[serde(rename = "maxUserDeploysPerBlock")]
    pub max_user_deploys_per_block: Option<u32>,
    #[serde(rename = "maxParentDepth")]
    pub max_parent_depth: Option<i32>,
    #[serde(rename = "maxPhloLimit")]
    pub max_phlo_limit: Option<i64>,
    #[serde(rename = "isValidator")]
    pub is_validator: bool,
    #[serde(rename = "isReadOnly")]
    pub is_read_only: bool,
}

impl NodeStatus {
    /// `Err` naming why the node can never include a deploy: it runs read-only
    /// or has no validator key. Both are fixed by the node's configuration.
    pub fn fronts_a_validator(&self) -> Result<(), String> {
        if self.is_read_only {
            return Err("the node is read-only".to_string());
        }
        if !self.is_validator {
            return Err("the node has no validator key".to_string());
        }
        Ok(())
    }

    /// The snapshot, once casper is up and has finalized at least genesis.
    /// `Err` for values no running shard can hold.
    pub fn chain(&self) -> Result<Option<ChainSnapshot>, String> {
        let (
            Some(next_block),
            Some(deploy_lifespan),
            Some(max_user_deploys_per_block),
            Some(max_parent_depth),
            Some(max_phlo_limit),
        ) = (
            self.latest_block_number,
            self.deploy_lifespan,
            self.max_user_deploys_per_block,
            self.max_parent_depth,
            self.max_phlo_limit,
        )
        else {
            return Ok(None);
        };
        if self.last_finalized_block_number < 0 {
            return Ok(None);
        }
        if next_block < 1 {
            return Err(format!(
                "node reports next block number {} while it has finalized a block",
                next_block
            ));
        }
        if deploy_lifespan < 0 {
            return Err(format!(
                "node reports a negative deploy lifespan: {}",
                deploy_lifespan
            ));
        }
        if max_parent_depth < 0 {
            return Err(format!(
                "node reports a negative max parent depth: {}",
                max_parent_depth
            ));
        }
        if max_parent_depth == i32::MAX {
            return Err(
                "node reports an unbounded max parent depth: the queue needs the citable \
                 depth to know when no block can carry a deploy any more"
                    .to_string(),
            );
        }
        if max_phlo_limit < 1 {
            return Err(format!(
                "node reports a non-positive max phlo limit: {}",
                max_phlo_limit
            ));
        }
        Ok(Some(ChainSnapshot {
            shard: ShardValues {
                shard_id: self.shard_id.clone(),
                min_phlo_price: self.min_phlo_price.clone(),
                deploy_lifespan,
                max_user_deploys_per_block,
                max_parent_depth,
                max_phlo_limit,
            },
            tip: next_block - 1,
            lfb: self.last_finalized_block_number,
        }))
    }
}

/// The node's answer for one deploy, in its HTTP shape.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NodeDeployStatus {
    pub state: String,
    pub rejection_count: u32,
    pub latest_block_hash: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiError {
    error: String,
    message: String,
}

/// How the node answered one submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    Accepted,
    /// The node already holds the deploy.
    Duplicate,
    /// The deploy's window or expiration has closed.
    Expired(String),
    /// The node refused the deploy for a reason resubmitting cannot change.
    Rejected {
        kind: String,
        message: String,
    },
    /// The node could not take the deploy now.
    Retry {
        reason: String,
        retry_after: Option<Duration>,
    },
}

#[derive(Clone)]
pub struct NodeHttp {
    client: reqwest::Client,
    receipt_client: reqwest::Client,
    base: Url,
}

impl NodeHttp {
    pub fn new(base: &str) -> Result<Self, NodeError> {
        let base = Url::parse(base).map_err(|_| NodeError::InvalidAddress(base.to_string()))?;
        if !matches!(base.scheme(), "http" | "https") || base.host().is_none() {
            return Err(NodeError::InvalidAddress(base.to_string()));
        }
        let client = reqwest::Client::builder()
            .timeout(NODE_REQUEST_TIMEOUT)
            .build()?;
        let receipt_client = reqwest::Client::builder()
            .timeout(NODE_REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            client,
            receipt_client,
            base,
        })
    }

    pub fn client(&self) -> &reqwest::Client { &self.client }

    /// The node URL for a path and query of the queue's own API.
    pub fn url(&self, path_and_query: &str) -> Url {
        let mut url = self.base.clone();
        let (path, query) = match path_and_query.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (path_and_query, None),
        };
        url.set_path(path);
        url.set_query(query);
        url
    }

    pub fn ws_events_url(&self) -> String {
        let mut url = self.url("/ws/events");
        let scheme = if self.base.scheme() == "https" {
            "wss"
        } else {
            "ws"
        };
        url.set_scheme(scheme)
            .expect("http and https URLs take the ws schemes");
        url.to_string()
    }

    pub async fn status(&self) -> Result<NodeStatus, NodeError> {
        let response = self.client.get(self.url("/api/status")).send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(NodeError::Status {
                status,
                body: response.text().await?,
            });
        }
        Ok(response.json().await?)
    }

    pub async fn deploy_status(&self, sig: &[u8]) -> Result<NodeDeployStatus, NodeError> {
        let path = format!("/api/deploy-finalization-status/{}", hex::encode(sig));
        let response = self.client.get(self.url(&path)).send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(NodeError::Status {
                status,
                body: response.text().await?,
            });
        }
        Ok(response.json().await?)
    }

    pub async fn submit(&self, request: &DeployRequest) -> SubmitOutcome {
        self.submit_with_receipt(request, None).await
    }

    pub(crate) async fn submit_with_receipt(
        &self,
        request: &DeployRequest,
        proof: Option<[u8; 32]>,
    ) -> SubmitOutcome {
        let url = self.url("/api/deploy");
        let builder = if let Some(proof) = proof {
            let mut receipt = reqwest::header::HeaderValue::from_str(&hex::encode(proof))
                .expect("hex digits are valid header bytes");
            receipt.set_sensitive(true);
            self.receipt_client
                .post(url)
                .header("x-queue-admission", receipt)
        } else {
            self.client.post(url)
        }
        .json(request);
        let response = match builder.send().await {
            Ok(response) => response,
            Err(e) => {
                return SubmitOutcome::Retry {
                    reason: format!("node request failed: {}", e),
                    retry_after: None,
                }
            }
        };
        let status = response.status();
        if status.is_success() {
            return SubmitOutcome::Accepted;
        }
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .map(Duration::from_secs);
        let cap_refused = response
            .headers()
            .get("x-deploy-refusal")
            .is_some_and(|value| value == "phlo_limit_above_cap");
        let body = match response.text().await {
            Ok(body) => body,
            Err(e) => {
                return SubmitOutcome::Retry {
                    reason: format!("node answered {} with an unreadable body: {}", status, e),
                    retry_after,
                }
            }
        };
        match classify_submit(status, &body, retry_after) {
            SubmitOutcome::Rejected { message, .. } if cap_refused => SubmitOutcome::Rejected {
                kind: "phlo_limit_above_cap".to_owned(),
                message,
            },
            outcome => outcome,
        }
    }
}

fn classify_submit(status: StatusCode, body: &str, retry_after: Option<Duration>) -> SubmitOutcome {
    let Ok(error) = serde_json::from_str::<ApiError>(body) else {
        return SubmitOutcome::Retry {
            reason: format!("node answered {}: {}", status, body),
            retry_after,
        };
    };
    match (status, error.error.as_str()) {
        (StatusCode::CONFLICT, "duplicate_deploy") => SubmitOutcome::Duplicate,
        (StatusCode::BAD_REQUEST, "deploy_expired") => SubmitOutcome::Expired(error.message),
        (status, _) if status.is_client_error() => SubmitOutcome::Rejected {
            kind: error.error,
            message: error.message,
        },
        _ => SubmitOutcome::Retry {
            reason: format!(
                "node answered {} {}: {}",
                status, error.error, error.message
            ),
            retry_after,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(kind: &str) -> String { format!(r#"{{"error":"{}","message":"m"}}"#, kind) }

    #[test]
    fn submissions_classify_by_status_and_kind() {
        assert_eq!(
            classify_submit(StatusCode::CONFLICT, &body("duplicate_deploy"), None),
            SubmitOutcome::Duplicate
        );
        assert_eq!(
            classify_submit(StatusCode::BAD_REQUEST, &body("deploy_expired"), None),
            SubmitOutcome::Expired("m".to_string())
        );
        assert_eq!(
            classify_submit(StatusCode::BAD_REQUEST, &body("illegal_argument"), None),
            SubmitOutcome::Rejected {
                kind: "illegal_argument".to_string(),
                message: "m".to_string()
            }
        );
        assert!(matches!(
            classify_submit(
                StatusCode::SERVICE_UNAVAILABLE,
                &body("block_not_held"),
                Some(Duration::from_secs(3))
            ),
            SubmitOutcome::Retry {
                retry_after: Some(_),
                ..
            }
        ));
        assert!(matches!(
            classify_submit(
                StatusCode::SERVICE_UNAVAILABLE,
                &body("validator_not_bonded"),
                None
            ),
            SubmitOutcome::Retry { .. }
        ));
        assert!(matches!(
            classify_submit(StatusCode::INTERNAL_SERVER_ERROR, "not json", None),
            SubmitOutcome::Retry { .. }
        ));
    }

    #[test]
    fn node_pool_limit_refusals_retry_and_an_oversized_record_is_rejected() {
        for kind in ["deploy_pool_busy", "deploy_admission_busy"] {
            assert!(
                matches!(
                    classify_submit(StatusCode::SERVICE_UNAVAILABLE, &body(kind), None),
                    SubmitOutcome::Retry { .. }
                ),
                "{kind}"
            );
        }
        assert_eq!(
            classify_submit(
                StatusCode::PAYLOAD_TOO_LARGE,
                &body("deploy_too_large"),
                None
            ),
            SubmitOutcome::Rejected {
                kind: "deploy_too_large".to_string(),
                message: "m".to_string()
            }
        );
        assert_eq!(
            classify_submit(
                StatusCode::BAD_REQUEST,
                &body("invalid_deploy_window"),
                None
            ),
            SubmitOutcome::Rejected {
                kind: "invalid_deploy_window".to_string(),
                message: "m".to_string()
            }
        );
    }

    #[test]
    fn urls_keep_the_node_host_and_take_the_request_path() {
        let node = NodeHttp::new("http://validator:40403").unwrap();
        assert_eq!(
            node.url("/api/blocks/1/2?view=summary").as_str(),
            "http://validator:40403/api/blocks/1/2?view=summary"
        );
        assert_eq!(node.ws_events_url(), "ws://validator:40403/ws/events");
        assert!(NodeHttp::new("validator:40403").is_err());
    }

    #[test]
    fn a_status_without_pacing_values_is_not_a_chain_yet() {
        let status: NodeStatus = serde_json::from_str(
            r#"{"shardId":"root","minPhloPrice":"1","lastFinalizedBlockNumber":-1,
                "latestBlockNumber":null,"deployLifespan":null,
                "maxUserDeploysPerBlock":null,"maxParentDepth":null,"maxPhloLimit":null,
                "isValidator":true,"isReadOnly":false}"#,
        )
        .unwrap();
        assert_eq!(status.chain(), Ok(None));

        let status: NodeStatus = serde_json::from_str(
            r#"{"shardId":"root","minPhloPrice":"1","lastFinalizedBlockNumber":40,
                "latestBlockNumber":43,"deployLifespan":300,
                "maxUserDeploysPerBlock":4,"maxParentDepth":25,"maxPhloLimit":20000000,
                "isValidator":true,"isReadOnly":false}"#,
        )
        .unwrap();
        let chain = status.chain().unwrap().unwrap();
        assert_eq!(
            (chain.tip, chain.lfb),
            (42, 40),
            "the status names the next block; the tip is the highest one"
        );
        assert_eq!(chain.shard.max_parent_depth, 25);
        assert_eq!(chain.shard.max_phlo_limit, 20_000_000);
    }

    #[test]
    fn an_unbounded_max_parent_depth_is_refused() {
        let status: NodeStatus = serde_json::from_str(&format!(
            r#"{{"shardId":"root","minPhloPrice":"1","lastFinalizedBlockNumber":40,
                "latestBlockNumber":43,"deployLifespan":300,
                "maxUserDeploysPerBlock":4,"maxParentDepth":{},"maxPhloLimit":20000000,
                "isValidator":true,"isReadOnly":false}}"#,
            i32::MAX
        ))
        .unwrap();
        assert!(status.chain().is_err());
    }

    #[test]
    fn a_non_positive_max_phlo_limit_is_refused() {
        let status: NodeStatus = serde_json::from_str(
            r#"{"shardId":"root","minPhloPrice":"1","lastFinalizedBlockNumber":40,
                "latestBlockNumber":43,"deployLifespan":300,
                "maxUserDeploysPerBlock":4,"maxParentDepth":25,"maxPhloLimit":0,
                "isValidator":true,"isReadOnly":false}"#,
        )
        .unwrap();
        assert!(status.chain().is_err());
    }

    #[test]
    fn only_a_writable_node_with_a_validator_key_fronts_a_validator() {
        let status = |is_validator: bool, is_read_only: bool| -> NodeStatus {
            serde_json::from_str(&format!(
                r#"{{"shardId":"root","minPhloPrice":"1","lastFinalizedBlockNumber":40,
                    "latestBlockNumber":43,"deployLifespan":300,
                    "maxUserDeploysPerBlock":4,"maxParentDepth":25,"maxPhloLimit":20000000,
                    "isValidator":{},"isReadOnly":{}}}"#,
                is_validator, is_read_only
            ))
            .unwrap()
        };
        assert_eq!(status(true, false).fronts_a_validator(), Ok(()));
        assert_eq!(
            status(false, false).fronts_a_validator(),
            Err("the node has no validator key".to_string())
        );
        assert_eq!(
            status(false, true).fronts_a_validator(),
            Err("the node is read-only".to_string())
        );
    }
}
