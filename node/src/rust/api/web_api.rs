//! Web API implementation for F1r3fly node

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Changed by the dev merge of 2026-11-18 (DR-138 item 18): the offered request
// decodes through `OfferedDeployRequest::to_proto`, so only the tests encode
// base64 here.
// use base64::engine::general_purpose::STANDARD;
// use base64::Engine;
use casper::rust::api::block_api::{
    BlockAPI, DeployNotFoundError, DeployValidationError, InvalidHashError, InvalidPublicKeyError,
    OfferedSettlementReceipt,
};
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::ProposeFunction;
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::rp::connect::ConnectionsCell;
use crypto::rust::public_key::PublicKey;
use eyre::{eyre, Result};
use hex;
use models::casper::{DeployDataProto, LightBlockInfo};
use models::rust::deploy_parameters::{DeployParameter, RholangValue};
use models::rust::deploy_request::DeployRequest;
use num_bigint::BigInt;
// Changed by the dev merge of 2026-11-18 (DR-138 item 18): only the tests
// encode protobuf here.
// use prost::Message;
use serde::{Deserialize, Serialize};
use shared::rust::token_amount::TokenAmount;
use tokio::time::sleep;
use tracing::warn;
use utoipa::ToSchema;

use crate::rust::api::serde_types::block_info::BlockInfoSerde;
use crate::rust::api::serde_types::deploy_info::TransferInfoSerde;
use crate::rust::api::serde_types::light_block_info::LightBlockInfoSerde;
use crate::rust::web::block_info_enricher::extract_transfers_from_report;
use crate::rust::web::version_info::get_version_info_str;

const FIND_DEPLOY_RETRY_INTERVAL_MS: u64 = 50;
const FIND_DEPLOY_MAX_ATTEMPTS: u16 = 1;

fn find_deploy_retry_interval_ms() -> u64 { FIND_DEPLOY_RETRY_INTERVAL_MS }

fn find_deploy_max_attempts() -> u16 { FIND_DEPLOY_MAX_ATTEMPTS }

// Balance- and registry-lookup Rholang templates. The user-supplied address
// and URI are bound through deploy parameters (`rho:deploy:param:*`) and land
// in the AST as leaf GString / GUri Pars at normalization time. The parser
// never sees the user's bytes, so no closing quote or backtick in the input
// can escape into Rholang code.
pub(crate) const BALANCE_RHOLANG_TEMPLATE: &str = r#"new return, rl(`rho:registry:lookup`), systemVaultCh, vaultCh, balanceCh,
    addressParam(`rho:deploy:param:address`) in {
  rl!(`rho:vault:system`, *systemVaultCh) |
  for (@(_, SystemVault) <- systemVaultCh) {
    @SystemVault!("findOrCreate", *addressParam, *vaultCh) |
    for (@either <- vaultCh) {
      match either {
        (true, vault) => {
          @vault!("balance", *balanceCh) |
          for (@balance <- balanceCh) {
            return!(balance)
          }
        }
        (false, errorMsg) => {
          return!(errorMsg)
        }
      }
    }
  }
}"#;

pub(crate) const REGISTRY_RHOLANG_TEMPLATE: &str = r#"new return, rl(`rho:registry:lookup`), ch,
    uriParam(`rho:deploy:param:uri`) in {
  rl!(*uriParam, *ch) |
  for (@val <- ch) {
    match val {
      (true, data) => { return!(data) }
      (false, _)   => { return!("not found") }
    }
  }
}"#;

/// Web API trait defining the interface for HTTP endpoints
#[async_trait::async_trait]
pub trait WebApi {
    /// Get API status information
    async fn status(&self) -> Result<ApiStatus>;

    /// Whether the Casper instance has entered the Running state and can serve
    /// deploys. Backs the `/api/ready` readiness probe.
    fn is_ready(&self) -> bool;

    /// Prepare deploy request
    async fn prepare_deploy(&self, request: Option<PrepareRequest>) -> Result<PrepareResponse>;

    /// Deploy a contract
    async fn deploy(&self, request: DeployRequest) -> Result<String>;

    async fn deploy_offered(&self, _request: OfferedDeployRequest) -> Result<String> {
        Err(eyre!(
            "offered-funded deploy admission is not active under the current genesis policy"
        ))
    }

    async fn offered_settlement_receipt(
        &self,
        _deploy_id: String,
    ) -> Result<Option<OfferedReceiptResponse>> {
        Err(eyre!(
            "offered-funded settlement receipt lookup is unavailable"
        ))
    }

    /// Get data at a par (parallel expression)
    async fn get_data_at_par(
        &self,
        request: DataAtNameByBlockHashRequest,
    ) -> Result<RhoDataResponse>;

    /// Get the last finalized block
    async fn last_finalized_block(&self, view: ViewMode) -> Result<BlockInfoSerde>;

    /// Get a specific block by hash
    async fn get_block(&self, hash: String, view: ViewMode) -> Result<BlockInfoSerde>;

    /// Get blocks with specified depth
    async fn get_blocks(&self, depth: i32, view: ViewMode) -> Result<Vec<BlockInfoSerde>>;

    /// Find a deploy by ID with the specified view.
    async fn find_deploy(&self, deploy_id: String, view: ViewMode) -> Result<DeployResponse>;

    /// Perform exploratory deploy against the requested block or the LFB post-state.
    async fn exploratory_deploy(
        &self,
        term: String,
        block_hash: Option<String>,
        use_pre_state_hash: bool,
    ) -> Result<RhoDataResponse>;

    /// Get blocks by height range
    async fn get_blocks_by_heights(
        &self,
        start_block_number: i64,
        end_block_number: i64,
        view: ViewMode,
    ) -> Result<Vec<BlockInfoSerde>>;

    /// Check if a block is finalized
    async fn is_finalized(&self, hash: String) -> Result<bool>;

    /// Query the finalization status of a deploy by its signature (hex-encoded).
    async fn deploy_finalization_status(
        &self,
        deploy_sig_hex: String,
    ) -> Result<DeployFinalizationStatusJson>;

    /// Bulk snapshot of pending deploys (deploy_storage + rejected-recovery
    /// buffer), optionally filtered by deployer public key (hex-encoded).
    async fn get_pending_deploys(&self, deployer: Option<String>) -> Result<PendingDeploysJson>;

    /// Get balance for an address via exploratory deploy against SystemVault.
    /// Queries against `block_hash` if provided, otherwise LFB.
    async fn get_balance(
        &self,
        address: String,
        block_hash: Option<String>,
    ) -> Result<BalanceResponse>;

    /// Look up a registry URI via exploratory deploy.
    /// Queries against `block_hash` if provided, otherwise LFB.
    async fn get_registry(
        &self,
        uri: String,
        block_hash: Option<String>,
    ) -> Result<RegistryResponse>;

    /// Get active validator set via exploratory deploy against PoS contract.
    /// Queries against `block_hash` if provided, otherwise LFB.
    async fn get_validators(&self, block_hash: Option<String>) -> Result<ValidatorsResponse>;

    /// Get epoch info via exploratory deploy against PoS contract.
    /// Queries against `block_hash` if provided, otherwise LFB.
    async fn get_epoch(&self, block_hash: Option<String>) -> Result<EpochResponse>;

    /// Estimate phlogiston cost of Rholang code via exploratory deploy
    async fn estimate_cost(
        &self,
        term: String,
        block_hash: Option<String>,
        deployer: Option<String>,
    ) -> Result<EstimateCostResponse>;

    /// Get current epoch rewards from PoS contract
    async fn get_epoch_rewards(&self, block_hash: Option<String>) -> Result<EpochRewardsResponse>;

    /// Get status of a specific validator (bond, active/quarantined)
    async fn get_validator(
        &self,
        pubkey: String,
        block_hash: Option<String>,
    ) -> Result<ValidatorStatusResponse>;

    /// Check if a public key is bonded
    async fn get_bond_status(&self, pubkey: String) -> Result<BondStatusResponse>;
}

/// JSON-serializable view of a deploy-finalization-status response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeployFinalizationStatusJson {
    /// One of "Finalized", "Failed", "Pending", "Expired".
    pub state: String,
    pub rejection_count: u32,
    /// Hex-encoded block hash. Absent (`null`) when the deploy has never
    /// been included in any block.
    pub latest_block_hash: Option<String>,
}

/// JSON-serializable view of a single pending deploy.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PendingDeployJson {
    pub term: String,
    pub timestamp: i64,
    #[serde(rename = "phloPrice")]
    pub phlo_price: String,
    #[serde(rename = "phloLimit")]
    pub phlo_limit: i64,
    #[serde(rename = "validAfterBlockNumber")]
    pub valid_after_block_number: i64,
    #[serde(rename = "shardId")]
    pub shard_id: String,
    /// Hex-encoded deployer public key.
    pub deployer: String,
    /// Hex-encoded deploy signature.
    pub sig: String,
    #[serde(rename = "sigAlgorithm")]
    pub sig_algorithm: String,
    #[serde(rename = "expirationTimestamp")]
    pub expiration_timestamp: Option<i64>,
    /// `true` when the deploy is in the rejected-recovery buffer
    /// (recovering after a merge conflict); `false` when it is fresh in
    /// deploy_storage (not yet proposed).
    #[serde(rename = "isRejected")]
    pub is_rejected: bool,
}

/// JSON-serializable view of a pending-deploys response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PendingDeploysJson {
    pub deploys: Vec<PendingDeployJson>,
    /// Total count of pending deploys that matched the query before cap
    /// truncation was applied. Compare with `deploys.len()` to detect
    /// truncation.
    #[serde(rename = "totalAvailable")]
    pub total_available: u32,
}

fn deploy_state_json_label(
    state: casper::rust::api::deploy_finalization_status::DeployFinalizationState,
) -> &'static str {
    use casper::rust::api::deploy_finalization_status::DeployFinalizationState as S;
    match state {
        S::Finalized => "Finalized",
        S::Failed => "Failed",
        S::Pending => "Pending",
        S::Expired => "Expired",
    }
}

/// Web API implementation
pub struct WebApiImpl {
    api_max_blocks_limit: i32,
    dev_mode: bool,
    network_id: String,
    shard_id: String,
    min_phlo_price: TokenAmount,
    native_token_name: String,
    native_token_symbol: String,
    native_token_decimals: u32,
    has_validator_key: bool,
    is_node_read_only: bool,
    engine_cell: Arc<EngineCell>,
    block_report_api: BlockReportAPI,
    transfer_unforgeable: models::rhoapi::Par,
    rp_conf_cell: comm::rust::rp::rp_conf::RPConfCell,
    connections_cell: ConnectionsCell,
    node_discovery: Arc<dyn NodeDiscovery + Send + Sync>,
    trigger_propose_f: Option<Arc<ProposeFunction>>,
    epoch_length: i32,
    quarantine_length: i32,
    is_ready: Arc<AtomicBool>,
}

impl WebApiImpl {
    pub fn new(
        api_max_blocks_limit: i32,
        dev_mode: bool,
        network_id: String,
        shard_id: String,
        min_phlo_price: TokenAmount,
        native_token_name: String,
        native_token_symbol: String,
        native_token_decimals: u32,
        has_validator_key: bool,
        is_node_read_only: bool,
        block_report_api: BlockReportAPI,
        transfer_unforgeable: models::rhoapi::Par,
        engine_cell: Arc<EngineCell>,
        rp_conf_cell: comm::rust::rp::rp_conf::RPConfCell,
        connections_cell: ConnectionsCell,
        node_discovery: Arc<dyn NodeDiscovery + Send + Sync>,
        trigger_propose_f: Option<Arc<ProposeFunction>>,
        epoch_length: i32,
        quarantine_length: i32,
        is_ready: Arc<AtomicBool>,
    ) -> Self {
        Self {
            api_max_blocks_limit,
            dev_mode,
            network_id,
            shard_id,
            min_phlo_price,
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            has_validator_key,
            is_node_read_only,
            engine_cell,
            block_report_api,
            transfer_unforgeable,
            rp_conf_cell,
            connections_cell,
            node_discovery,
            trigger_propose_f,
            epoch_length,
            quarantine_length,
            is_ready,
        }
    }
    /// Resolve a block hash to query against. If provided, use it; otherwise use LFB.
    /// Returns (block_hash, block_number).
    async fn resolve_block(&self, block_hash: Option<String>) -> Result<(String, i64)> {
        match block_hash {
            Some(hash) => {
                let block = BlockAPI::get_block(&self.engine_cell, &hash).await?;
                let bi = block
                    .block_info
                    .as_ref()
                    .ok_or_else(|| eyre!("Block {} returned without block_info", hash))?;
                Ok((hash, bi.block_number))
            }
            None => {
                let lfb = BlockAPI::last_finalized_block(&self.engine_cell).await?;
                let bi = lfb
                    .block_info
                    .as_ref()
                    .ok_or_else(|| eyre!("Last finalized block returned without block_info"))?;
                Ok((bi.block_hash.clone(), bi.block_number))
            }
        }
    }

    /// Enrich a BlockInfoSerde with transfer data from the block report.
    ///
    /// A report gives each deploy `Some(transfers)`, where an empty vector means
    /// the deploy moved nothing. Anything else — a validator node, a reporter busy
    /// with another replay, pruned pre-state, or a store failure — gives `None`,
    /// which omits the field rather than claiming the deploy had no transfers.
    async fn enrich_transfers(&self, serde: &mut BlockInfoSerde, block_hash_hex: String) {
        let deploys = match serde.deploys.as_mut() {
            Some(deploys) => deploys,
            None => return,
        };

        let block_hash_bytes: prost::bytes::Bytes = match hex::decode(&block_hash_hex) {
            Ok(bytes) => bytes.into(),
            Err(_) => {
                for deploy in deploys {
                    deploy.transfers = None;
                }
                return;
            }
        };
        // Serves the cached report when there is one and replays only when the
        // reporter is idle: block_report_if_idle refuses rather than queues, so
        // a read arriving during catch-up returns without waiting instead of
        // adding to the load. A replay that does happen also caches, so ordinary
        // reads repopulate what pre-caching missed.
        match self
            .block_report_api
            .block_report_if_idle(block_hash_bytes)
            .await
        {
            Ok(report) => {
                let transfers_by_deploy =
                    extract_transfers_from_report(&report, &self.transfer_unforgeable);
                for deploy in deploys {
                    deploy.transfers = Some(
                        transfers_by_deploy
                            .get(&deploy.sig)
                            .cloned()
                            .unwrap_or_default()
                            .into_iter()
                            .map(TransferInfoSerde::from)
                            .collect(),
                    );
                }
            }
            Err(_) => {
                for deploy in deploys {
                    deploy.transfers = None;
                }
            }
        }
    }
}

#[async_trait::async_trait]
impl WebApi for WebApiImpl {
    async fn status(&self) -> Result<ApiStatus> {
        use crate::rust::web::shared_handlers::STATUS_SLOW_THRESHOLD;
        let total_start = Instant::now();

        let rp_conf_start = Instant::now();
        let rp_conf = self.rp_conf_cell.read()?;
        let rp_conf_elapsed = rp_conf_start.elapsed();

        let connections_start = Instant::now();
        let address = rp_conf.local.to_address();
        let connections = self.connections_cell.read()?;
        let connections_elapsed = connections_start.elapsed();

        let discovery_start = Instant::now();
        let discovered_nodes = self.node_discovery.peers()?;
        let discovery_elapsed = discovery_start.elapsed();

        let peers = connections.len() as i32;
        let nodes = discovered_nodes.len() as i32;

        // Create a set of connected peer IDs for quick lookup
        let connected_ids: std::collections::HashSet<_> =
            connections.iter().map(|p| p.id.key.clone()).collect();

        // Convert PeerNode to PeerInfoData with connection status
        let peer_list: Vec<PeerInfoData> = discovered_nodes
            .iter()
            .map(|node| PeerInfoData {
                address: node.to_address(),
                node_id: node.id.to_string(),
                host: node.endpoint.host.clone(),
                protocol_port: node.endpoint.tcp_port as i32,
                discovery_port: node.endpoint.udp_port as i32,
                is_connected: connected_ids.contains(&node.id.key),
            })
            .collect();

        // Timed below, not above: this is the one step that waits on `global_lock`,
        // so it is the step a slow-status warning most needs to name.
        let lfb_start = Instant::now();
        let lfb_number = match BlockAPI::last_finalized_block(&self.engine_cell).await {
            Ok(block_info) => block_info
                .block_info
                .as_ref()
                .map(|bi| bi.block_number)
                .unwrap_or(-1),
            Err(_) => -1,
        };
        let lfb_elapsed = lfb_start.elapsed();

        let total_elapsed = total_start.elapsed();
        if total_elapsed >= STATUS_SLOW_THRESHOLD {
            warn!(
                ?total_elapsed,
                ?rp_conf_elapsed,
                ?connections_elapsed,
                ?discovery_elapsed,
                ?lfb_elapsed,
                peers,
                nodes,
                "Web API status assembly is slow"
            );
        }

        let is_ready = self.is_ready.load(Ordering::Relaxed);

        // Advertise the floor admission and validity actually enforce — the
        // chain-adopted value; local conf only until casper is up.
        let (min_phlo_price, epoch_length) = match self.engine_cell.get().await.with_casper() {
            Some(casper) => (
                casper.casper_shard_conf().min_phlo_price.clone(),
                casper.casper_shard_conf().epoch_length,
            ),
            None => (self.min_phlo_price.clone(), self.epoch_length),
        };
        let current_epoch = if epoch_length > 0 && lfb_number >= 0 {
            lfb_number / epoch_length as i64
        } else {
            0
        };
        let pacing = DeployPacing::read(&self.engine_cell).await?;

        Ok(ApiStatus {
            version: VersionInfo {
                api: "1".to_string(),
                node: get_version_info_str(),
            },
            address,
            network_id: self.network_id.clone(),
            shard_id: self.shard_id.clone(),
            peers,
            nodes,
            min_phlo_price: min_phlo_price.to_string(),
            peer_list,
            native_token_name: self.native_token_name.clone(),
            native_token_symbol: self.native_token_symbol.clone(),
            native_token_decimals: self.native_token_decimals,
            last_finalized_block_number: lfb_number,
            is_validator: self.has_validator_key,
            is_read_only: self.is_node_read_only,
            is_ready,
            current_epoch,
            epoch_length,
            latest_block_number: pacing.map(|p| p.latest_block_number),
            deploy_lifespan: pacing.map(|p| p.deploy_lifespan),
            max_user_deploys_per_block: pacing.map(|p| p.max_user_deploys_per_block),
            max_parent_depth: pacing.map(|p| p.max_parent_depth),
        })
    }

    fn is_ready(&self) -> bool { self.is_ready.load(Ordering::Acquire) }

    async fn prepare_deploy(&self, request: Option<PrepareRequest>) -> Result<PrepareResponse> {
        let seq_number = BlockAPI::get_latest_message(&self.engine_cell)
            .await
            .map(|message| message.sequence_number)
            .unwrap_or(-1);

        let names = if let Some(req) = request {
            let deployer_bytes = hex::decode(&req.deployer)
                .map_err(|e| eyre!("Deployer is not valid hex format: {}", e))?;
            let name_bytes = BlockAPI::preview_private_names(
                &deployer_bytes,
                req.timestamp,
                req.valid_after_block_number,
                req.name_qty,
            )?;
            name_bytes.into_iter().map(hex::encode).collect()
        } else {
            vec![]
        };

        Ok(PrepareResponse { names, seq_number })
    }

    async fn deploy(&self, request: DeployRequest) -> Result<String> {
        let signed_deploy = request.to_signed().map_err(|error| {
            eyre::Report::new(DeployValidationError {
                message: error.to_string(),
            })
        })?;

        // Deploy using BlockAPI
        BlockAPI::deploy(
            &self.engine_cell,
            signed_deploy,
            &self.trigger_propose_f,
            self.is_node_read_only,
            &self.shard_id,
        )
        .await
    }

    async fn deploy_offered(&self, request: OfferedDeployRequest) -> Result<String> {
        let proto = decode_offered_deploy_proto(&request)?;
        BlockAPI::deploy_offered(
            &self.engine_cell,
            proto,
            &self.trigger_propose_f,
            self.is_node_read_only,
            &self.shard_id,
        )
        .await
    }

    async fn offered_settlement_receipt(
        &self,
        deploy_id: String,
    ) -> Result<Option<OfferedReceiptResponse>> {
        let deploy_id_bytes = hex::decode(deploy_id.trim_start_matches("0x"))
            .map_err(|_| eyre::Report::new(InvalidHashError(deploy_id.clone())))?;
        if deploy_id_bytes.len() != 32 {
            return Err(eyre::Report::new(InvalidHashError(deploy_id)));
        }
        BlockAPI::find_offered_settlement_receipt(&self.engine_cell, &deploy_id_bytes.into())
            .await
            .map(|receipt| receipt.map(OfferedReceiptResponse::from))
    }

    async fn get_data_at_par(
        &self,
        request: DataAtNameByBlockHashRequest,
    ) -> Result<RhoDataResponse> {
        let (pars, block) = BlockAPI::get_data_at_par(
            &self.engine_cell,
            &to_par(request.name)?,
            request.block_hash,
            request.use_pre_state_hash,
        )
        .await?;

        Ok(to_rho_data_response(pars, block, 0))
    }

    async fn last_finalized_block(&self, view: ViewMode) -> Result<BlockInfoSerde> {
        let block_info = BlockAPI::last_finalized_block(&self.engine_cell).await?;
        if view == ViewMode::Summary {
            return Ok(BlockInfoSerde::from_light(
                block_info.block_info.unwrap_or_default().into(),
            ));
        }
        let mut serde = BlockInfoSerde::try_from(block_info)?;
        let block_hash = serde.block_info.block_hash.clone();
        self.enrich_transfers(&mut serde, block_hash).await;
        Ok(serde)
    }

    async fn get_block(&self, hash: String, view: ViewMode) -> Result<BlockInfoSerde> {
        let block_info = BlockAPI::get_block(&self.engine_cell, &hash).await?;
        if view == ViewMode::Summary {
            return Ok(BlockInfoSerde::from_light(
                block_info.block_info.unwrap_or_default().into(),
            ));
        }
        let mut serde = BlockInfoSerde::try_from(block_info)?;
        let block_hash = serde.block_info.block_hash.clone();
        self.enrich_transfers(&mut serde, block_hash).await;
        Ok(serde)
    }

    async fn get_blocks(&self, depth: i32, view: ViewMode) -> Result<Vec<BlockInfoSerde>> {
        if view == ViewMode::Full {
            let blocks =
                BlockAPI::get_blocks_full(&self.engine_cell, depth, self.api_max_blocks_limit)
                    .await?;
            Ok(blocks
                .into_iter()
                .map(BlockInfoSerde::try_from)
                .collect::<Result<Vec<_>, _>>()?)
        } else {
            let blocks =
                BlockAPI::get_blocks(&self.engine_cell, depth, self.api_max_blocks_limit).await?;
            Ok(blocks
                .into_iter()
                .map(|block| BlockInfoSerde::from_light(LightBlockInfoSerde::from(block)))
                .collect())
        }
    }

    async fn find_deploy(&self, deploy_id: String, view: ViewMode) -> Result<DeployResponse> {
        let deploy_id_bytes = hex::decode(&deploy_id).map_err(|_| {
            eyre::Report::new(InvalidHashError(format!(
                "'{}' is not a valid hex deploy ID",
                deploy_id
            )))
        })?;

        let retry_interval_ms = find_deploy_retry_interval_ms();
        let max_attempts = find_deploy_max_attempts();

        // Retry loop: deploy may not be visible in DAG immediately after submission
        let light_block: LightBlockInfo = {
            let mut attempt: u16 = 1;
            loop {
                match BlockAPI::find_deploy(&self.engine_cell, &deploy_id_bytes).await {
                    Ok(block) => break block,
                    Err(err) => {
                        let not_found = err.downcast_ref::<DeployNotFoundError>().is_some();

                        if !not_found || attempt >= max_attempts {
                            return Err(err);
                        }

                        tracing::debug!(
                            ?attempt,
                            ?max_attempts,
                            ?retry_interval_ms,
                            ?deploy_id,
                            "Waiting for deploy to become visible in block DAG"
                        );
                        sleep(Duration::from_millis(retry_interval_ms)).await;
                        attempt += 1;
                    }
                }
            }
        };
        let known_block_hash = hex::decode(&light_block.block_hash)
            .map(prost::bytes::Bytes::from)
            .map_err(|e| eyre!("Invalid block hash returned by findDeploy: {}", e))?;
        let light_block = LightBlockInfoSerde::from(light_block);

        // Always fetch full block to get deploy execution details
        let block_info = self
            .get_block(light_block.block_hash.clone(), ViewMode::Full)
            .await?;

        let deploys = block_info
            .deploys
            .ok_or_else(|| eyre!("Block {} returned without deploys", light_block.block_hash))?;

        let deploy = deploys
            .into_iter()
            .find(|d| d.sig == deploy_id)
            .ok_or_else(|| {
                eyre!(
                    "Deploy {} found in block {} but not in deploy list",
                    deploy_id,
                    light_block.block_hash
                )
            })?;

        let is_full = view == ViewMode::Full;
        let finalization = BlockAPI::deploy_finalization_status_with_known_block(
            &self.engine_cell,
            &deploy_id_bytes,
            Some(&known_block_hash),
        )
        .await?;

        Ok(DeployResponse {
            deploy_id,
            block_hash: light_block.block_hash,
            block_number: light_block.block_number,
            timestamp: light_block.timestamp,
            cost: deploy.cost,
            errored: deploy.errored,
            is_finalized: light_block.is_finalized,
            finalization_state: deploy_state_json_label(finalization.state).to_string(),
            rejection_count: finalization.rejection_count,
            deployer: if is_full {
                Some(deploy.deployer.clone())
            } else {
                None
            },
            term: if is_full {
                Some(deploy.term.clone())
            } else {
                None
            },
            system_deploy_error: if is_full {
                Some(deploy.system_deploy_error.clone())
            } else {
                None
            },
            phlo_price: if is_full {
                Some(deploy.phlo_price)
            } else {
                None
            },
            phlo_limit: if is_full {
                Some(deploy.phlo_limit)
            } else {
                None
            },
            sig_algorithm: if is_full {
                Some(deploy.sig_algorithm.clone())
            } else {
                None
            },
            valid_after_block_number: if is_full {
                Some(deploy.valid_after_block_number)
            } else {
                None
            },
            transfers: if is_full {
                deploy.transfers.clone()
            } else {
                None
            },
            parameters: if is_full {
                deploy.parameters
            } else {
                Vec::new()
            },
        })
    }

    async fn exploratory_deploy(
        &self,
        term: String,
        block_hash: Option<String>,
        use_pre_state_hash: bool,
    ) -> Result<RhoDataResponse> {
        let (pars, block, cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            block_hash,
            use_pre_state_hash,
            self.dev_mode,
            None,
            Vec::new(),
        )
        .await?;

        Ok(to_rho_data_response(pars, block, cost))
    }

    async fn get_blocks_by_heights(
        &self,
        start_block_number: i64,
        end_block_number: i64,
        view: ViewMode,
    ) -> Result<Vec<BlockInfoSerde>> {
        if view == ViewMode::Full {
            let blocks = BlockAPI::get_blocks_by_heights_full(
                &self.engine_cell,
                start_block_number,
                end_block_number,
                self.api_max_blocks_limit,
            )
            .await?;
            Ok(blocks
                .into_iter()
                .map(BlockInfoSerde::try_from)
                .collect::<Result<Vec<_>, _>>()?)
        } else {
            let blocks = BlockAPI::get_blocks_by_heights(
                &self.engine_cell,
                start_block_number,
                end_block_number,
                self.api_max_blocks_limit,
            )
            .await?;
            Ok(blocks
                .into_iter()
                .map(|block| BlockInfoSerde::from_light(LightBlockInfoSerde::from(block)))
                .collect())
        }
    }

    async fn is_finalized(&self, hash: String) -> Result<bool> {
        BlockAPI::is_finalized(&self.engine_cell, &hash).await
    }

    async fn deploy_finalization_status(
        &self,
        deploy_sig_hex: String,
    ) -> Result<DeployFinalizationStatusJson> {
        let sig = hex::decode(deploy_sig_hex.trim_start_matches("0x")).map_err(|_| {
            eyre::Report::new(InvalidHashError(format!(
                "'{}' is not a valid hex deploy signature",
                deploy_sig_hex
            )))
        })?;
        let status = BlockAPI::deploy_finalization_status(&self.engine_cell, &sig).await?;
        Ok(DeployFinalizationStatusJson {
            state: deploy_state_json_label(status.state).to_string(),
            rejection_count: status.rejection_count,
            latest_block_hash: status.latest_block_hash.map(|h| hex::encode(&h)),
        })
    }

    async fn get_pending_deploys(&self, deployer: Option<String>) -> Result<PendingDeploysJson> {
        let deployer_bytes = match deployer.as_deref() {
            None => None,
            Some(s) if s.trim_start_matches("0x").is_empty() => None,
            Some(s) => {
                let hex_str = s.trim_start_matches("0x");
                Some(hex::decode(hex_str).map_err(|_| {
                    eyre::Report::new(InvalidPublicKeyError(format!(
                        "'{}' is not a valid hex deployer public key",
                        s
                    )))
                })?)
            }
        };

        let snapshot =
            BlockAPI::list_pending_deploys(&self.engine_cell, deployer_bytes.as_deref()).await?;

        // Changed by DR-134 (DR-66): an entry is a legacy deploy or an offered
        // envelope. An envelope reports its signed price and limit, its primary
        // signer as the deployer, and its 32-byte deploy id as `sig`, the id
        // that the offered lookups take.
        // let deploys = snapshot
        //     .deploys
        //     .into_iter()
        //     .map(|(signed, is_rejected)| {
        //         let dd = &signed.data;
        //         PendingDeployJson {
        //             term: dd.term.clone(),
        //             timestamp: dd.time_stamp,
        //             phlo_price: dd.phlo_price,
        //             phlo_limit: dd.phlo_limit,
        //             valid_after_block_number: dd.valid_after_block_number,
        //             shard_id: dd.shard_id.clone(),
        //             deployer: hex::encode(&signed.pk.bytes),
        //             sig: hex::encode(&signed.sig),
        //             sig_algorithm: signed.sig_algorithm.name(),
        //             expiration_timestamp: dd.expiration_timestamp,
        //             is_rejected,
        //         }
        //     })
        //     .collect();
        let deploys = snapshot
            .deploys
            .into_iter()
            .map(|(candidate, is_rejected)| match candidate {
                block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate::Legacy(signed) => {
                    let dd = &signed.data;
                    Ok(PendingDeployJson {
                        term: dd.term.clone(),
                        timestamp: dd.time_stamp,
                        // Changed by the dev merge of 2026-11-18 (DR-138, P-API): dev shows
                        // the price as a decimal string.
                        // phlo_price: dd.phlo_price,
                        phlo_price: dd.phlo_price.to_string(),
                        phlo_limit: dd.phlo_limit,
                        valid_after_block_number: dd.valid_after_block_number,
                        shard_id: dd.shard_id.clone(),
                        deployer: hex::encode(&signed.pk.bytes),
                        sig: hex::encode(&signed.sig),
                        sig_algorithm: signed.sig_algorithm.name(),
                        expiration_timestamp: dd.expiration_timestamp,
                        is_rejected,
                    })
                }
                block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate::Envelope(envelope) => {
                    let models::rust::deploy_envelope::DeployEnvelopeRef::OfferedFunded(signed) =
                        envelope.view()
                    else {
                        return Err(eyre::eyre!(
                            "the pending pool holds an envelope that is not offered-funded"
                        ));
                    };
                    let body = envelope.body();
                    Ok(PendingDeployJson {
                        term: body.term.clone(),
                        timestamp: body.time_stamp,
                        // Changed by the dev merge of 2026-11-18 (DR-138, P-API): dev shows
                        // the price as a decimal string.
                        // phlo_price: signed.data.phlo_price(),
                        phlo_price: signed.data.phlo_price().to_string(),
                        phlo_limit: signed.data.phlo_limit(),
                        valid_after_block_number: body.valid_after_block_number,
                        shard_id: body.shard_id.clone(),
                        deployer: hex::encode(&envelope.primary().pk.bytes),
                        sig: hex::encode(envelope.identity().as_bytes()),
                        sig_algorithm: envelope.primary().sig_algorithm.name(),
                        expiration_timestamp: body.expiration_timestamp,
                        is_rejected,
                    })
                }
            })
            .collect::<Result<Vec<_>>>()?;

        Ok(PendingDeploysJson {
            deploys,
            total_available: snapshot.total_available,
        })
    }

    async fn get_balance(
        &self,
        address: String,
        block_hash: Option<String>,
    ) -> Result<BalanceResponse> {
        let term = BALANCE_RHOLANG_TEMPLATE.to_string();

        let parameters = vec![DeployParameter {
            name: "address".to_string(),
            value: RholangValue::String(address.clone()),
        }];

        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let (pars, _block, _cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            Some(resolved_hash.clone()),
            false,
            self.dev_mode,
            None,
            parameters,
        )
        .await?;

        let exprs: Vec<RhoExpr> = pars.into_iter().filter_map(expr_from_par_proto).collect();
        let balance = match exprs.first() {
            Some(RhoExpr::ExprBigInt { data }) => data.clone(),
            Some(RhoExpr::ExprInt { data }) => data.to_string(),
            _ => return Err(eyre!("Unexpected balance result for address {}", address)),
        };

        Ok(BalanceResponse {
            address,
            balance,
            block_number,
            block_hash: resolved_hash,
        })
    }

    async fn get_registry(
        &self,
        uri: String,
        block_hash: Option<String>,
    ) -> Result<RegistryResponse> {
        let term = REGISTRY_RHOLANG_TEMPLATE.to_string();

        let parameters = vec![DeployParameter {
            name: "uri".to_string(),
            value: RholangValue::Uri(uri.clone()),
        }];

        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let (pars, _block, _cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            Some(resolved_hash.clone()),
            false,
            self.dev_mode,
            None,
            parameters,
        )
        .await?;

        let data: Vec<RhoExpr> = pars.into_iter().filter_map(expr_from_par_proto).collect();

        Ok(RegistryResponse {
            uri,
            data,
            block_number,
            block_hash: resolved_hash,
        })
    }

    async fn get_validators(&self, block_hash: Option<String>) -> Result<ValidatorsResponse> {
        let term = r#"new return, rl(`rho:registry:lookup`), poSCh in {
  rl!(`rho:system:pos`, *poSCh) |
  for(@(_, PoS) <- poSCh) {
    @PoS!("getBonds", *return)
  }
}"#
        .to_string();

        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let (pars, _block, _cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            Some(resolved_hash.clone()),
            false,
            self.dev_mode,
            None,
            Vec::new(),
        )
        .await?;

        let exprs: Vec<RhoExpr> = pars.into_iter().filter_map(expr_from_par_proto).collect();

        let mut validators = Vec::new();

        // getBonds returns a Rholang map: {pubkey: stake, ...}
        // ExprMap keys are already String (extracted by extract_key_from_expr)
        if let Some(RhoExpr::ExprMap { data }) = exprs.first() {
            for (public_key, value) in data {
                let stake = match value {
                    RhoExpr::ExprBigInt { data } => {
                        TokenAmount::parse(data).map_err(|e| eyre!(e))?
                    }
                    other => {
                        return Err(eyre!(
                            "Unexpected stake type for validator {}: {:?}",
                            public_key,
                            other
                        ))
                    }
                };
                validators.push(ValidatorInfo {
                    public_key: public_key.clone(),
                    stake,
                });
            }
        }

        let total_stake = sum_validator_stakes(&validators);
        Ok(ValidatorsResponse {
            validators,
            total_stake,
            block_number,
            block_hash: resolved_hash,
        })
    }

    async fn get_epoch(&self, block_hash: Option<String>) -> Result<EpochResponse> {
        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let epoch_length = match self.engine_cell.get().await.with_casper() {
            Some(casper) => casper.casper_shard_conf().epoch_length,
            None => self.epoch_length,
        } as i64;
        let quarantine_length = self.quarantine_length as i64;

        let current_epoch = if epoch_length > 0 {
            block_number / epoch_length
        } else {
            0
        };
        let blocks_until_next_epoch = if epoch_length > 0 {
            epoch_length - (block_number % epoch_length)
        } else {
            0
        };

        Ok(EpochResponse {
            current_epoch,
            epoch_length,
            quarantine_length,
            blocks_until_next_epoch,
            last_finalized_block_number: block_number,
            block_hash: resolved_hash,
        })
    }

    async fn estimate_cost(
        &self,
        term: String,
        block_hash: Option<String>,
        deployer: Option<String>,
    ) -> Result<EstimateCostResponse> {
        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let deployer_pk = deployer
            .map(|hex_str| {
                validate_and_decode_pubkey(&hex_str).map(|bytes| PublicKey::from_bytes(&bytes))
            })
            .transpose()?;

        let deployer_identity = if deployer_pk.is_some() {
            DeployerIdentity::Provided
        } else {
            DeployerIdentity::Ephemeral
        };

        let (_pars, _block, cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            Some(resolved_hash.clone()),
            false,
            self.dev_mode,
            deployer_pk,
            Vec::new(),
        )
        .await?;

        Ok(EstimateCostResponse {
            cost,
            block_number,
            block_hash: resolved_hash,
            deployer_identity,
        })
    }

    async fn get_epoch_rewards(&self, block_hash: Option<String>) -> Result<EpochRewardsResponse> {
        let term = r#"new return, rl(`rho:registry:lookup`), poSCh in {
  rl!(`rho:system:pos`, *poSCh) |
  for(@(_, PoS) <- poSCh) {
    @PoS!("getCurrentEpochRewards", *return)
  }
}"#
        .to_string();

        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let (pars, _block, _cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            Some(resolved_hash.clone()),
            false,
            self.dev_mode,
            None,
            Vec::new(),
        )
        .await?;

        let exprs: Vec<RhoExpr> = pars.into_iter().filter_map(expr_from_par_proto).collect();
        let rewards = exprs
            .into_iter()
            .next()
            .ok_or_else(|| eyre!("No result from getCurrentEpochRewards"))?;

        Ok(EpochRewardsResponse {
            rewards,
            block_number,
            block_hash: resolved_hash,
        })
    }

    async fn get_validator(
        &self,
        pubkey: String,
        block_hash: Option<String>,
    ) -> Result<ValidatorStatusResponse> {
        let _ = validate_and_decode_pubkey(&pubkey)?;

        let term = r#"new return, rl(`rho:registry:lookup`), poSCh in {
            rl!(`rho:system:pos`, *poSCh) |
            for(@(_, PoS) <- poSCh) { @PoS!("getBonds", *return) }
        }"#
        .to_string();

        let (resolved_hash, block_number) = self.resolve_block(block_hash).await?;

        let (pars, _block, _cost) = BlockAPI::exploratory_deploy(
            &self.engine_cell,
            term,
            Some(resolved_hash.clone()),
            false,
            self.dev_mode,
            None,
            Vec::new(),
        )
        .await?;

        let exprs: Vec<RhoExpr> = pars.into_iter().filter_map(expr_from_par_proto).collect();

        let mut is_bonded = false;
        let mut stake = None;

        if let Some(RhoExpr::ExprMap { data }) = exprs.first() {
            if let Some(value) = data.get(&pubkey) {
                is_bonded = true;
                if let RhoExpr::ExprBigInt { data } = value {
                    stake = Some(TokenAmount::parse(data).map_err(|e| eyre!(e))?);
                }
            }
        }

        Ok(ValidatorStatusResponse {
            public_key: pubkey,
            is_bonded,
            stake,
            block_number,
            block_hash: resolved_hash,
        })
    }

    async fn get_bond_status(&self, pubkey: String) -> Result<BondStatusResponse> {
        let pk_bytes = validate_and_decode_pubkey(&pubkey)?;

        let is_bonded = BlockAPI::bond_status(&self.engine_cell, &pk_bytes).await?;

        Ok(BondStatusResponse {
            public_key: pubkey,
            is_bonded,
        })
    }
}

// Rholang terms interesting for translation to JSON
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[schema(no_recursion)]
pub enum RhoExpr {
    // === Collections ===
    ExprPar {
        data: Vec<RhoExpr>,
    },
    ExprTuple {
        data: Vec<RhoExpr>,
    },
    ExprList {
        data: Vec<RhoExpr>,
    },
    ExprSet {
        data: Vec<RhoExpr>,
    },
    ExprMap {
        data: HashMap<String, RhoExpr>,
    },

    // === Primitives ===
    ExprBool {
        data: bool,
    },
    ExprInt {
        #[serde(with = "shared::rust::decimal::signed")]
        #[schema(value_type = String)]
        data: i64,
    },
    ExprUint64 {
        #[serde(with = "shared::rust::decimal::signed")]
        #[schema(value_type = String)]
        data: u64,
    },
    ExprInt32 {
        data: i32,
    },
    ExprUint32 {
        data: u32,
    },
    ExprUint16 {
        data: u32,
    },
    ExprUint8 {
        data: u32,
    },
    ExprString {
        data: String,
    },
    ExprUri {
        data: String,
    },
    ExprBytes {
        data: String,
    },

    // === Extended numerics ===
    ExprFloat {
        data: f64,
    },
    ExprFloat32 {
        data: f32,
    },
    ExprBigInt {
        data: String,
    },
    ExprBigRat {
        numerator: String,
        denominator: String,
    },
    ExprFixedPoint {
        value: String,
        scale: u32,
    },

    // === Unforgeable names ===
    ExprUnforg {
        data: RhoUnforg,
    },

    // === Bundle (with permissions) ===
    ExprBundle {
        data: Box<RhoExpr>,
        read: bool,
        write: bool,
    },

    // === Unary operators ===
    ExprNot {
        data: Box<RhoExpr>,
    },
    ExprNeg {
        data: Box<RhoExpr>,
    },

    // === Binary arithmetic ===
    ExprPlus {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprMinus {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprMult {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprDiv {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprMod {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },

    // === Comparison ===
    ExprLt {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprLte {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprGt {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprGte {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprEq {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprNeq {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },

    // === Logical ===
    ExprAnd {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprOr {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },

    // === String operations ===
    ExprConcat {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprInterpolate {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },
    ExprDiff {
        left: Box<RhoExpr>,
        right: Box<RhoExpr>,
    },

    // === Pattern matching ===
    ExprMatches {
        target: Box<RhoExpr>,
        pattern: Box<RhoExpr>,
    },

    // === Method call ===
    ExprMethod {
        target: Box<RhoExpr>,
        name: String,
        args: Vec<RhoExpr>,
    },

    // === Variable reference ===
    ExprVar {
        index: i32,
    },

    // === System ===
    ExprSysAuthToken,

    // === Catch-all for unknown/unhandled types ===
    ExprUnknown {
        type_name: String,
    },
}

/// Unforgeable name types
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub enum RhoUnforg {
    UnforgPrivate { data: String },
    UnforgDeploy { data: String },
    UnforgDeployer { data: String },
    UnforgAuthority { data: String },
    UnforgPrincipal { key_family: u32, public_key: String },
    UnforgSysAuthToken,
}

// API request & response types
// Changed by the dev merge of 2026-11-18 (DR-138): dev moved `DeployRequest`
// to `models::rust::deploy_request`.
// #[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
// pub struct DeployRequest {
//     pub data: DeployData,
//     pub deployer: String,
//     pub signature: String,
//     #[serde(rename = "sigAlgorithm")]
//     pub sig_algorithm: String,
// }
// Changed by the dev merge of 2026-11-18 (DR-138 item 18): the offered request
// moved to `models::rust::deploy_request` with its decode, so that the deploy
// queue takes the same request.
// #[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
// pub struct OfferedDeployRequest {
//     #[serde(rename = "deployDataProtoBase64")]
//     pub deploy_data_proto_base64: String,
// }
pub use models::rust::deploy_request::OfferedDeployRequest;

fn decode_offered_deploy_proto(request: &OfferedDeployRequest) -> Result<DeployDataProto> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 18): the decode moved
    // to `OfferedDeployRequest::to_proto`, with the same checks and messages.
    request.to_proto().map_err(|error| {
        eyre::Report::new(DeployValidationError {
            message: error.to_string(),
        })
    })
}

// fn decode_offered_deploy_proto(request: &OfferedDeployRequest) -> Result<DeployDataProto> {
//     let wire = STANDARD
//         .decode(&request.deploy_data_proto_base64)
//         .map_err(|error| {
//             eyre::Report::new(DeployValidationError {
//                 message: format!("Invalid offered-funded base64: {}", error),
//             })
//         })?;
//     if STANDARD.encode(&wire) != request.deploy_data_proto_base64 {
//         return Err(eyre::Report::new(DeployValidationError {
//             message: "Offered-funded base64 is not canonical".to_string(),
//         }));
//     }
//     let proto = DeployDataProto::decode(wire.as_slice()).map_err(|error| {
//         eyre::Report::new(DeployValidationError {
//             message: format!("Invalid offered-funded protobuf: {}", error),
//         })
//     })?;
//     if proto.encode_to_vec() != wire {
//         return Err(eyre::Report::new(DeployValidationError {
//             message: "Offered-funded protobuf is not canonical".to_string(),
//         }));
//     }
//     Ok(proto)
// }

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ExploreDeployRequest {
    pub term: String,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "usePreStateHash", default)]
    pub use_pre_state_hash: bool,
}

/// Simple explore deploy request with only the term field.
/// Used by the /explore-deploy endpoint which doesn't require block hash or pre-state hash.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SimpleExploreDeployRequest {
    pub term: String,
}

/// Request body for POST /api/estimate-cost.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EstimateCostRequest {
    pub term: String,
    /// Hex-encoded 65-byte uncompressed secp256k1 public key (`04`-prefixed).
    /// For identity-dependent terms such as vault transfers, pass the deployer
    /// public key; without it the term executes under an ephemeral identity and
    /// the returned cost can be significantly lower than the real deploy cost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deployer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DataAtNameRequest {
    /// For simplicity only one Unforgeable name is allowed
    /// instead of the whole RhoExpr (proto Par)
    pub name: RhoUnforg,
    /// Number of blocks in the past to search for data
    pub depth: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DataAtNameByBlockHashRequest {
    pub name: RhoUnforg,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "usePreStateHash", default)]
    pub use_pre_state_hash: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DataAtNameResponse {
    pub exprs: Vec<RhoExprWithBlock>,
    pub length: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RhoExprWithBlock {
    pub expr: RhoExpr,
    pub block: LightBlockInfoSerde,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ExploratoryDeployResponse {
    pub expr: Vec<RhoExpr>,
    pub block: LightBlockInfoSerde,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RhoDataResponse {
    pub expr: Vec<RhoExpr>,
    pub block: LightBlockInfoSerde,
    pub cost: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PrepareRequest {
    pub deployer: String,
    pub timestamp: i64,
    #[serde(rename = "validAfterBlockNumber")]
    pub valid_after_block_number: i64,
    #[serde(rename = "nameQty")]
    pub name_qty: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PrepareResponse {
    pub names: Vec<String>,
    #[serde(rename = "seqNumber")]
    pub seq_number: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReadyResponse {
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PeerInfoData {
    pub address: String,
    #[serde(rename = "nodeId")]
    pub node_id: String,
    pub host: String,
    #[serde(rename = "protocolPort")]
    pub protocol_port: i32,
    #[serde(rename = "discoveryPort")]
    pub discovery_port: i32,
    #[serde(rename = "isConnected")]
    pub is_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ApiStatus {
    pub version: VersionInfo,
    pub address: String,
    #[serde(rename = "networkId")]
    pub network_id: String,
    #[serde(rename = "shardId")]
    pub shard_id: String,
    pub peers: i32,
    pub nodes: i32,
    #[serde(rename = "minPhloPrice")]
    pub min_phlo_price: String,
    #[serde(rename = "peerList")]
    pub peer_list: Vec<PeerInfoData>,
    /// Full display name of the native token. Baked into genesis state via
    /// the `TokenMetadata` Rholang contract at `rho:system:tokenMetadata`.
    #[serde(rename = "nativeTokenName")]
    pub native_token_name: String,
    /// Ticker symbol of the native token (e.g. "F1R3").
    #[serde(rename = "nativeTokenSymbol")]
    pub native_token_symbol: String,
    /// Decimal places used to display the native token (dust per token = 10^decimals).
    #[serde(rename = "nativeTokenDecimals")]
    pub native_token_decimals: u32,
    /// Block number of the last finalized block. -1 if casper not yet initialized.
    #[serde(rename = "lastFinalizedBlockNumber")]
    pub last_finalized_block_number: i64,
    /// Whether this node has a configured validator key.
    #[serde(rename = "isValidator")]
    pub is_validator: bool,
    /// Whether this node is running in read-only mode.
    #[serde(rename = "isReadOnly")]
    pub is_read_only: bool,
    /// Whether the node has completed initialization and entered running state.
    #[serde(rename = "isReady")]
    pub is_ready: bool,
    /// Current epoch number (lastFinalizedBlockNumber / epochLength).
    #[serde(rename = "currentEpoch")]
    pub current_epoch: i64,
    /// Blocks per epoch, from genesis configuration.
    #[serde(rename = "epochLength")]
    pub epoch_length: i32,
    /// Number of the next block: the highest block number in this node's DAG
    /// plus one. `null` until casper is up.
    #[serde(rename = "latestBlockNumber")]
    pub latest_block_number: Option<i64>,
    /// Blocks a deploy stays includable after its `validAfterBlockNumber`.
    /// `null` until casper is up.
    #[serde(rename = "deployLifespan")]
    pub deploy_lifespan: Option<i64>,
    /// Most user deploys one block carries. `null` until casper is up.
    #[serde(rename = "maxUserDeploysPerBlock")]
    pub max_user_deploys_per_block: Option<u32>,
    /// How far below the tip a block may cite. `null` until casper is up.
    #[serde(rename = "maxParentDepth")]
    pub max_parent_depth: Option<i32>,
}

/// The chain values a deploy client needs to pace and window its deploys,
/// read from the running casper instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeployPacing {
    pub latest_block_number: i64,
    pub deploy_lifespan: i64,
    pub max_user_deploys_per_block: u32,
    pub max_parent_depth: i32,
}

impl DeployPacing {
    pub async fn read(engine_cell: &EngineCell) -> Result<Option<Self>> {
        let Some(casper) = engine_cell.get().await.with_casper() else {
            return Ok(None);
        };
        let shard_conf = casper.casper_shard_conf();
        Ok(Some(Self {
            latest_block_number: casper.block_dag().await?.latest_block_number(),
            deploy_lifespan: shard_conf.deploy_lifespan,
            max_user_deploys_per_block: shard_conf.max_user_deploys_per_block,
            max_parent_depth: shard_conf.max_parent_depth,
        }))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct VersionInfo {
    pub api: String,
    pub node: String,
}

/// Unified deploy response. Default (full) includes all fields.
/// Summary view (`?view=summary`) omits Optional fields for lightweight polling.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OfferedPurseSettlementResponse {
    pub address: String,
    #[serde(rename = "resourceRev")]
    pub resource_rev: String,
    #[serde(rename = "feeRev")]
    pub fee_rev: String,
    #[serde(rename = "postBalance")]
    pub post_balance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OfferedReceiptResponse {
    #[serde(rename = "deployId")]
    pub deploy_id: String,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "phloUsed")]
    pub phlo_used: u64,
    #[serde(rename = "freshPhlo")]
    pub fresh_phlo: u64,
    #[serde(rename = "retainedPhlo")]
    pub retained_phlo: u64,
    #[serde(rename = "phloLimit")]
    pub phlo_limit: u64,
    #[serde(rename = "phloPrice")]
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is dev's token amount,
    // shown as a decimal string as dev shows amounts (it was a u64).
    // pub phlo_price: u64,
    pub phlo_price: String,
    #[serde(rename = "feeRev")]
    pub fee_rev: String,
    #[serde(rename = "revSpent")]
    pub rev_spent: String,
    #[serde(rename = "revCeiling")]
    pub rev_ceiling: String,
    pub purses: Vec<OfferedPurseSettlementResponse>,
}

impl From<OfferedSettlementReceipt> for OfferedReceiptResponse {
    fn from(receipt: OfferedSettlementReceipt) -> Self {
        Self {
            deploy_id: hex::encode(receipt.deploy_id),
            block_hash: hex::encode(receipt.block_hash),
            phlo_used: receipt.phlo_used,
            fresh_phlo: receipt.fresh_phlo,
            retained_phlo: receipt.retained_phlo,
            phlo_limit: receipt.phlo_limit,
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 price is shown as
            // its decimal string.
            // phlo_price: receipt.phlo_price,
            phlo_price: receipt.phlo_price.to_string(),
            fee_rev: receipt.fee_rev.to_string(),
            rev_spent: receipt.rev_spent.to_string(),
            rev_ceiling: receipt.rev_ceiling.to_string(),
            purses: receipt
                .purses
                .into_iter()
                .map(|purse| OfferedPurseSettlementResponse {
                    address: hex::encode(purse.address),
                    resource_rev: purse.resource_rev.to_string(),
                    fee_rev: purse.fee_rev.to_string(),
                    post_balance: purse.post_balance.to_string(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeployResponse {
    // === Always present (summary + full) ===
    #[serde(rename = "deployId")]
    pub deploy_id: String,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    pub timestamp: i64,
    pub cost: u64,
    pub errored: bool,
    #[serde(rename = "isFinalized")]
    pub is_finalized: bool,
    #[serde(rename = "finalizationState")]
    pub finalization_state: String,
    #[serde(rename = "rejectionCount")]
    pub rejection_count: u32,

    // === Full view only (omitted in summary) ===
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deployer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "systemDeployError")]
    pub system_deploy_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "phloPrice")]
    pub phlo_price: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "phloLimit")]
    pub phlo_limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "sigAlgorithm")]
    pub sig_algorithm: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "validAfterBlockNumber"
    )]
    pub valid_after_block_number: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfers: Option<Vec<TransferInfoSerde>>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "models::rust::deploy_parameters::deserialize_parameters"
    )]
    pub parameters: Vec<models::rust::deploy_parameters::DeployParameter>,
}

/// View mode for deploy lookups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// All fields populated (default).
    Full,
    /// Core fields only — for polling.
    Summary,
}

/// Balance query response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BalanceResponse {
    pub address: String,
    /// Balance in base units as a decimal string (vault balances are BigInt).
    pub balance: String,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
}

/// Registry lookup response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RegistryResponse {
    pub uri: String,
    pub data: Vec<RhoExpr>,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
}

/// Validator info in the active set
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ValidatorInfo {
    #[serde(rename = "publicKey")]
    pub public_key: String,
    #[schema(value_type = String)]
    pub stake: TokenAmount,
}

/// Active validator set response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ValidatorsResponse {
    pub validators: Vec<ValidatorInfo>,
    #[serde(rename = "totalStake")]
    #[serde(with = "shared::rust::decimal::unsigned")]
    #[schema(value_type = String)]
    pub total_stake: BigInt,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
}

fn sum_validator_stakes(validators: &[ValidatorInfo]) -> BigInt {
    validators
        .iter()
        .map(|validator| validator.stake.as_bigint())
        .sum()
}

/// Epoch info response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EpochResponse {
    #[serde(rename = "currentEpoch")]
    pub current_epoch: i64,
    #[serde(rename = "epochLength")]
    pub epoch_length: i64,
    #[serde(rename = "quarantineLength")]
    pub quarantine_length: i64,
    #[serde(rename = "blocksUntilNextEpoch")]
    pub blocks_until_next_epoch: i64,
    #[serde(rename = "lastFinalizedBlockNumber")]
    pub last_finalized_block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
}

/// Which identity produced a cost estimate.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeployerIdentity {
    /// The estimate was produced under the caller-supplied deployer public key.
    Provided,
    /// The estimate was produced under an ephemeral, process-wide random key.
    /// This may significantly underestimate the real deploy cost for
    /// identity-dependent terms.
    Ephemeral,
}

/// Cost estimation response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EstimateCostResponse {
    pub cost: u64,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "deployerIdentity")]
    pub deployer_identity: DeployerIdentity,
}

/// Epoch rewards response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EpochRewardsResponse {
    pub rewards: RhoExpr,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
}

/// Individual validator status response
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ValidatorStatusResponse {
    #[serde(rename = "publicKey")]
    pub public_key: String,
    #[serde(rename = "isBonded")]
    pub is_bonded: bool,
    #[schema(value_type = Option<String>)]
    pub stake: Option<TokenAmount>,
    #[serde(rename = "blockNumber")]
    pub block_number: i64,
    #[serde(rename = "blockHash")]
    pub block_hash: String,
}

/// Bond status response (HTTP equivalent of gRPC bondStatus)
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BondStatusResponse {
    #[serde(rename = "publicKey")]
    pub public_key: String,
    #[serde(rename = "isBonded")]
    pub is_bonded: bool,
}

// Error types

#[derive(Debug)]
pub enum WebApiError {
    BlockApiError(String),
    SignatureError(String),
    InvalidFormat(String),
}

impl std::fmt::Display for WebApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebApiError::BlockApiError(msg) => write!(f, "Block API error: {}", msg),
            WebApiError::SignatureError(msg) => write!(f, "Signature error: {}", msg),
            WebApiError::InvalidFormat(msg) => write!(f, "Invalid format: {}", msg),
        }
    }
}

impl std::error::Error for WebApiError {}

fn validate_and_decode_pubkey(pubkey_hex: &str) -> Result<Vec<u8>> {
    let bytes = hex::decode(pubkey_hex).map_err(|e| {
        eyre::Report::new(InvalidPublicKeyError(format!(
            "invalid public key hex: {}",
            e
        )))
    })?;
    PublicKey::validate_secp256k1_bytes(&bytes).map_err(|e| {
        eyre::Report::new(InvalidPublicKeyError(format!("invalid public key: {}", e)))
    })?;
    Ok(bytes)
}

// Conversion functions for protobuf generated types
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    Bundle, Expr, GAuthorityId, GDeployId, GDeployerId, GPrincipalId, GPrivate, GUnforgeable, Par,
};

/// Convert RhoUnforg to protobuf GUnforgeable.
/// Hex decode errors produce empty bytes with a warning log.
fn unforg_to_unforg_proto(unforg: RhoUnforg) -> eyre::Result<UnfInstance> {
    fn decode_hex(data: &str) -> eyre::Result<Vec<u8>> {
        hex::decode(data)
            .map_err(|e| eyre::eyre!("Invalid hex in unforgeable name '{}': {}", data, e))
    }
    Ok(match unforg {
        RhoUnforg::UnforgPrivate { data } => UnfInstance::GPrivateBody(GPrivate {
            id: decode_hex(&data)?.into(),
        }),
        RhoUnforg::UnforgDeploy { data } => UnfInstance::GDeployIdBody(GDeployId {
            sig: decode_hex(&data)?.into(),
        }),
        RhoUnforg::UnforgDeployer { data } => UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: decode_hex(&data)?.into(),
        }),
        RhoUnforg::UnforgAuthority { data } => UnfInstance::GAuthorityIdBody(GAuthorityId {
            id: decode_hex(&data)?.into(),
        }),
        RhoUnforg::UnforgPrincipal {
            key_family,
            public_key,
        } => UnfInstance::GPrincipalIdBody(GPrincipalId {
            key_family,
            public_key: decode_hex(&public_key)?.into(),
        }),
        RhoUnforg::UnforgSysAuthToken => {
            use models::rhoapi::GSysAuthToken;
            UnfInstance::GSysAuthTokenBody(GSysAuthToken {})
        }
    })
}

/// Convert DataAtNameRequest to Par. Returns error if hex decode fails.
fn to_par(rho_unforg: RhoUnforg) -> eyre::Result<Par> {
    Ok(Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(unforg_to_unforg_proto(rho_unforg)?),
        }],
        ..Default::default()
    })
}

/// Convert Par to RhoExpr - equivalent to Scala's exprFromParProto function
fn expr_from_par_proto(par: Par) -> Option<RhoExpr> {
    let has_process_fields = !par.sends.is_empty()
        || !par.receives.is_empty()
        || !par.news.is_empty()
        || !par.matches.is_empty()
        || !par.connectives.is_empty();

    let exprs = par.exprs.into_iter().filter_map(expr_from_expr_proto);
    let unforg_exprs = par.unforgeables.into_iter().filter_map(unforg_from_proto);
    let bundle_exprs = par.bundles.into_iter().filter_map(expr_from_bundle_proto);

    let all_exprs: Vec<RhoExpr> = exprs.chain(unforg_exprs).chain(bundle_exprs).collect();

    if all_exprs.len() == 1 {
        all_exprs.into_iter().next()
    } else if all_exprs.is_empty() {
        if has_process_fields {
            // Par has process-level constructs (sends, receives, etc.) but no data expressions
            Some(RhoExpr::ExprUnknown {
                type_name: "Process".to_string(),
            })
        } else {
            None // Truly empty Par (Nil)
        }
    } else {
        Some(RhoExpr::ExprPar { data: all_exprs })
    }
}

/// Convert Expr to RhoExpr — handles all Rholang expression types.
fn expr_from_expr_proto(expr: Expr) -> Option<RhoExpr> {
    use models::rhoapi::expr::ExprInstance;
    use num_bigint::BigInt;

    let instance = expr.expr_instance?;
    Some(match instance {
        // Primitives
        ExprInstance::GBool(v) => RhoExpr::ExprBool { data: v },
        ExprInstance::GInt(v) => RhoExpr::ExprInt { data: v },
        ExprInstance::GUint64(v) => RhoExpr::ExprUint64 { data: v },
        ExprInstance::GInt32(v) => RhoExpr::ExprInt32 { data: v },
        ExprInstance::GUint32(v) => RhoExpr::ExprUint32 { data: v },
        ExprInstance::GUint16(v) => RhoExpr::ExprUint16 { data: v },
        ExprInstance::GUint8(v) => RhoExpr::ExprUint8 { data: v },
        ExprInstance::GString(v) => RhoExpr::ExprString { data: v },
        ExprInstance::GUri(v) => RhoExpr::ExprUri { data: v },
        ExprInstance::GByteArray(bytes) => RhoExpr::ExprBytes {
            data: hex::encode(&bytes),
        },

        // Extended numerics
        ExprInstance::GDouble(bits) => RhoExpr::ExprFloat {
            data: f64::from_bits(bits),
        },
        ExprInstance::GFloat32(bits) => RhoExpr::ExprFloat32 {
            data: f32::from_bits(bits),
        },
        ExprInstance::GBigInt(bytes) => {
            let n = BigInt::from_signed_bytes_be(&bytes);
            RhoExpr::ExprBigInt {
                data: n.to_string(),
            }
        }
        ExprInstance::GBigRat(rat) => {
            let num = BigInt::from_signed_bytes_be(&rat.numerator);
            let den = BigInt::from_signed_bytes_be(&rat.denominator);
            RhoExpr::ExprBigRat {
                numerator: num.to_string(),
                denominator: den.to_string(),
            }
        }
        ExprInstance::GFixedPoint(fp) => {
            let unscaled = BigInt::from_signed_bytes_be(&fp.unscaled);
            RhoExpr::ExprFixedPoint {
                value: unscaled.to_string(),
                scale: fp.scale,
            }
        }

        // Collections
        ExprInstance::ETupleBody(tuple) => RhoExpr::ExprTuple {
            data: tuple
                .ps
                .into_iter()
                .filter_map(expr_from_par_proto)
                .collect(),
        },
        ExprInstance::EListBody(list) => RhoExpr::ExprList {
            data: list
                .ps
                .into_iter()
                .filter_map(expr_from_par_proto)
                .collect(),
        },
        ExprInstance::ESetBody(set) => RhoExpr::ExprSet {
            data: set.ps.into_iter().filter_map(expr_from_par_proto).collect(),
        },
        ExprInstance::EMapBody(map) => {
            let mut data = HashMap::new();
            for kv in map.kvs {
                if let (Some(key_par), Some(value_par)) = (kv.key, kv.value) {
                    if let (Some(key_expr), Some(value_expr)) =
                        (expr_from_par_proto(key_par), expr_from_par_proto(value_par))
                    {
                        let key = extract_key_from_expr(&key_expr);
                        data.insert(key, value_expr);
                    }
                }
            }
            RhoExpr::ExprMap { data }
        }
        ExprInstance::EPathmapBody(pm) => RhoExpr::ExprList {
            data: pm.ps.into_iter().filter_map(expr_from_par_proto).collect(),
        },
        ExprInstance::EZipperBody(z) => {
            let pathmap = z.pathmap.map(|pm| RhoExpr::ExprList {
                data: pm.ps.into_iter().filter_map(expr_from_par_proto).collect(),
            });
            RhoExpr::ExprTuple {
                data: vec![
                    pathmap.unwrap_or(RhoExpr::ExprList { data: vec![] }),
                    RhoExpr::ExprList {
                        data: z
                            .current_path
                            .into_iter()
                            .map(|b| RhoExpr::ExprBytes {
                                data: hex::encode(&b),
                            })
                            .collect(),
                    },
                ],
            }
        }

        // Unary operators
        ExprInstance::ENotBody(op) => RhoExpr::ExprNot {
            data: Box::new(par_to_expr(op.p)),
        },
        ExprInstance::ENegBody(op) => RhoExpr::ExprNeg {
            data: Box::new(par_to_expr(op.p)),
        },

        // Binary arithmetic
        ExprInstance::EPlusBody(op) => RhoExpr::ExprPlus {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EMinusBody(op) => RhoExpr::ExprMinus {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EMultBody(op) => RhoExpr::ExprMult {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EDivBody(op) => RhoExpr::ExprDiv {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EModBody(op) => RhoExpr::ExprMod {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },

        // Comparison
        ExprInstance::ELtBody(op) => RhoExpr::ExprLt {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::ELteBody(op) => RhoExpr::ExprLte {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EGtBody(op) => RhoExpr::ExprGt {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EGteBody(op) => RhoExpr::ExprGte {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EEqBody(op) => RhoExpr::ExprEq {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::ENeqBody(op) => RhoExpr::ExprNeq {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },

        // Logical
        ExprInstance::EAndBody(op) => RhoExpr::ExprAnd {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EOrBody(op) => RhoExpr::ExprOr {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },

        // String operations
        ExprInstance::EPlusPlusBody(op) => RhoExpr::ExprConcat {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EPercentPercentBody(op) => RhoExpr::ExprInterpolate {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },
        ExprInstance::EMinusMinusBody(op) => RhoExpr::ExprDiff {
            left: Box::new(par_to_expr(op.p1)),
            right: Box::new(par_to_expr(op.p2)),
        },

        // Pattern matching
        ExprInstance::EMatchesBody(op) => RhoExpr::ExprMatches {
            target: Box::new(par_to_expr(op.target)),
            pattern: Box::new(par_to_expr(op.pattern)),
        },

        // Method call
        ExprInstance::EMethodBody(method) => RhoExpr::ExprMethod {
            target: Box::new(par_to_expr(method.target)),
            name: method.method_name,
            args: method
                .arguments
                .into_iter()
                .filter_map(expr_from_par_proto)
                .collect(),
        },

        // Variable
        ExprInstance::EVarBody(var) => {
            let index = var
                .v
                .and_then(|v| v.var_instance)
                .map(|vi| match vi {
                    models::rhoapi::var::VarInstance::BoundVar(i) => i,
                    models::rhoapi::var::VarInstance::FreeVar(i) => i,
                    models::rhoapi::var::VarInstance::Wildcard(_) => -1,
                })
                .unwrap_or(-1);
            RhoExpr::ExprVar { index }
        }

        // CoC Phase 1a: no first-class JSON encoding for lambdas/apps yet.
        // Surface as opaque. A future phase can add ExprLambda/ExprApp with
        // body + arg encodings.
        ExprInstance::ELambdaBody(_) => RhoExpr::ExprUnknown {
            type_name: "Lambda".to_string(),
        },
        ExprInstance::EAppBody(_) => RhoExpr::ExprUnknown {
            type_name: "App".to_string(),
        },
        ExprInstance::EPiBody(_) => RhoExpr::ExprUnknown {
            type_name: "Pi".to_string(),
        },
    })
}

/// Convert an optional Par to RhoExpr, falling back to ExprUnknown for None.
fn par_to_expr(par: Option<Par>) -> RhoExpr {
    par.and_then(expr_from_par_proto)
        .unwrap_or(RhoExpr::ExprUnknown {
            type_name: "Nil".to_string(),
        })
}

/// Convert GUnforgeable to RhoExpr.
fn unforg_from_proto(unforg: GUnforgeable) -> Option<RhoExpr> {
    use models::rhoapi::g_unforgeable::UnfInstance;

    Some(match unforg.unf_instance? {
        UnfInstance::GPrivateBody(private) => RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgPrivate {
                data: hex::encode(&private.id),
            },
        },
        UnfInstance::GDeployIdBody(deploy_id) => RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgDeploy {
                data: hex::encode(&deploy_id.sig),
            },
        },
        UnfInstance::GDeployerIdBody(deployer_id) => RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgDeployer {
                data: hex::encode(&deployer_id.public_key),
            },
        },
        UnfInstance::GAuthorityIdBody(authority_id) => RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgAuthority {
                data: hex::encode(&authority_id.id),
            },
        },
        UnfInstance::GPrincipalIdBody(principal_id) => RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgPrincipal {
                key_family: principal_id.key_family,
                public_key: hex::encode(&principal_id.public_key),
            },
        },
        UnfInstance::GSysAuthTokenBody(_) => RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgSysAuthToken,
        },
    })
}

/// Convert Bundle to RhoExpr, preserving read/write permissions.
fn expr_from_bundle_proto(bundle: Bundle) -> Option<RhoExpr> {
    let body_expr = bundle
        .body
        .and_then(expr_from_par_proto)
        .unwrap_or(RhoExpr::ExprUnknown {
            type_name: "Nil".to_string(),
        });
    Some(RhoExpr::ExprBundle {
        data: Box::new(body_expr),
        read: bundle.read_flag,
        write: bundle.write_flag,
    })
}

/// Extract a string key from a RhoExpr for map keys.
/// Primitive types use natural string representation; complex types use JSON serialization.
fn extract_key_from_expr(expr: &RhoExpr) -> String {
    match expr {
        RhoExpr::ExprString { data } => data.clone(),
        RhoExpr::ExprInt { data } => data.to_string(),
        RhoExpr::ExprUint64 { data } => format!("{}u64", data),
        RhoExpr::ExprInt32 { data } => format!("{}i32", data),
        RhoExpr::ExprUint32 { data } => format!("{}u32", data),
        RhoExpr::ExprUint16 { data } => format!("{}u16", data),
        RhoExpr::ExprUint8 { data } => format!("{}u8", data),
        RhoExpr::ExprBool { data } => data.to_string(),
        RhoExpr::ExprFloat { data } => data.to_string(),
        RhoExpr::ExprFloat32 { data } => data.to_string(),
        RhoExpr::ExprBigInt { data } => data.clone(),
        RhoExpr::ExprUri { data } => data.clone(),
        RhoExpr::ExprBytes { data } => data.clone(),
        RhoExpr::ExprUnforg { data } => match data {
            RhoUnforg::UnforgPrivate { data } => data.clone(),
            RhoUnforg::UnforgDeploy { data } => data.clone(),
            RhoUnforg::UnforgDeployer { data } => data.clone(),
            RhoUnforg::UnforgAuthority { data } => data.clone(),
            RhoUnforg::UnforgPrincipal {
                key_family,
                public_key,
            } => {
                format!("{key_family}:{public_key}")
            }
            RhoUnforg::UnforgSysAuthToken => "SysAuthToken".to_string(),
        },
        // Complex types: serialize to JSON string
        other => serde_json::to_string(other).unwrap_or_else(|_| format!("{:?}", other)),
    }
}

/// Convert (Vec<Par>, LightBlockInfo) to RhoDataResponse
/// Equivalent to Scala's toRhoDataResponse function
fn to_rho_data_response(
    pars: Vec<Par>,
    light_block_info: LightBlockInfo,
    cost: u64,
) -> RhoDataResponse {
    let rho_exprs: Vec<RhoExpr> = pars.into_iter().filter_map(expr_from_par_proto).collect();
    let block = LightBlockInfoSerde::from(light_block_info);

    RhoDataResponse {
        expr: rho_exprs,
        block,
        cost,
    }
}

#[cfg(test)]
mod tests {
    // Added by the dev merge of 2026-11-18 (DR-138 item 18): the tests encode
    // the offered requests that they decode.
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    use casper::rust::api::block_api::OfferedPurseSettlement;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{
        Bundle, EList, EMap, ESet, ETuple, GDeployId, GDeployerId, GPrivate, KeyValuePair,
    };
    use models::rust::casper::protocol::casper_message::DeployData;
    use models::rust::deploy_parameters::RholangValue;
    use prost::Message;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the token amounts of the offered
    // receipt.
    use shared::rust::u256::U256;

    use super::*;

    fn param_env(name: &str, value: RholangValue) -> HashMap<String, Par> {
        let mut env = HashMap::new();
        env.insert(format!("rho:deploy:param:{}", name), value.to_par());
        env
    }

    fn compile_with(template: &str, env: HashMap<String, Par>) -> Par {
        Compiler::source_to_adt_with_normalizer_env(template, env)
            .expect("template must parse with the deploy-parameter env")
    }

    // The user-supplied address never passes through the Rholang parser —
    // whatever bytes it carries end up only inside a GString leaf of the
    // deploy-parameter Par. Compiling the balance template with a benign
    // address and with an injection payload must produce the same process
    // structure (same send/receive/new/match counts).
    #[test]
    fn get_balance_template_binds_address_through_ast_not_source() {
        let benign = "1111111111111111111111111111111111111111111111111111";
        let injection = r#"X", *vaultCh) | @"pwned"!("hello") | @Nil!("Y"#;

        let par_benign = compile_with(
            BALANCE_RHOLANG_TEMPLATE,
            param_env("address", RholangValue::String(benign.to_string())),
        );
        let par_injection = compile_with(
            BALANCE_RHOLANG_TEMPLATE,
            param_env("address", RholangValue::String(injection.to_string())),
        );

        assert_eq!(
            par_benign.sends.len(),
            par_injection.sends.len(),
            "injection payload must not add any sends to the compiled Par"
        );
        assert_eq!(
            par_benign.receives.len(),
            par_injection.receives.len(),
            "injection payload must not add any receives to the compiled Par"
        );
        assert_eq!(
            par_benign.news.len(),
            par_injection.news.len(),
            "injection payload must not add any new names to the compiled Par"
        );
        assert_eq!(
            par_benign.matches.len(),
            par_injection.matches.len(),
            "injection payload must not add any match constructs"
        );
    }

    // Same guarantee for the registry endpoint: a backtick inside the URI
    // never terminates a URI literal because the user input is bound through
    // a GUri Par in the normalizer env, not spliced into the source.
    #[test]
    fn get_registry_template_binds_uri_through_ast_not_source() {
        let benign = "rho:registry:0abcdef";
        let injection = "`, *x) | @\"pwned\"!(1) | @Nil!(`anything";

        let par_benign = compile_with(
            REGISTRY_RHOLANG_TEMPLATE,
            param_env("uri", RholangValue::Uri(benign.to_string())),
        );
        let par_injection = compile_with(
            REGISTRY_RHOLANG_TEMPLATE,
            param_env("uri", RholangValue::Uri(injection.to_string())),
        );

        assert_eq!(par_benign.sends.len(), par_injection.sends.len());
        assert_eq!(par_benign.receives.len(), par_injection.receives.len());
        assert_eq!(par_benign.news.len(), par_injection.news.len());
        assert_eq!(par_benign.matches.len(), par_injection.matches.len());
    }

    #[test]
    fn validator_json_uses_canonical_uint256_stakes() {
        let max = TokenAmount::max().into_bigint();
        for stake in [
            "0".to_string(),
            (BigInt::from(1) << 128usize).to_string(),
            max.to_string(),
        ] {
            let info = serde_json::json!({"publicKey": "validator", "stake": stake});
            let value: ValidatorInfo = serde_json::from_value(info.clone()).unwrap();
            assert_eq!(serde_json::to_value(value).unwrap(), info);
            let status = serde_json::json!({"publicKey": "validator", "isBonded": true,
                "stake": stake, "blockNumber": 0, "blockHash": "hash"});
            let value: ValidatorStatusResponse = serde_json::from_value(status.clone()).unwrap();
            assert_eq!(serde_json::to_value(value).unwrap(), status);
        }
        for stake in [
            serde_json::json!(0),
            serde_json::json!(-5),
            serde_json::json!("-5"),
            serde_json::json!("-0"),
            serde_json::json!("007"),
            serde_json::json!("+1"),
            serde_json::json!("1e2"),
            serde_json::json!((max + 1u8).to_string()),
        ] {
            assert!(serde_json::from_value::<ValidatorInfo>(serde_json::json!(
                {"publicKey": "validator", "stake": stake}))
            .is_err());
            assert!(
                serde_json::from_value::<ValidatorStatusResponse>(serde_json::json!(
                {"publicKey": "validator", "isBonded": true, "stake": stake,
                 "blockNumber": 0, "blockHash": "hash"}))
                .is_err()
            );
        }
        let status: ValidatorStatusResponse = serde_json::from_value(serde_json::json!(
            {"publicKey": "validator", "isBonded": false, "stake": null,
             "blockNumber": 0, "blockHash": "hash"}))
        .unwrap();
        assert!(status.stake.is_none());
        let total = TokenAmount::max().into_bigint() * 2u8;
        let response: ValidatorsResponse = serde_json::from_value(serde_json::json!(
            {"validators": [], "totalStake": total.to_string(), "blockNumber": 0, "blockHash": "hash"})).unwrap();
        assert_eq!(response.total_stake, total);
    }

    #[test]
    fn nested_integer_boundaries_remain_exact_in_json() {
        let expr = RhoExpr::ExprList {
            data: vec![
                RhoExpr::ExprInt { data: i64::MIN },
                RhoExpr::ExprInt { data: i64::MAX },
                RhoExpr::ExprUint64 { data: u64::MAX },
                RhoExpr::ExprMap {
                    data: HashMap::from([("key".to_string(), RhoExpr::ExprTuple {
                        data: vec![RhoExpr::ExprUint64 {
                            data: (1 << 53) + 1,
                        }],
                    })]),
                },
            ],
        };
        let expected = serde_json::json!({"ExprList": {"data": [
            {"ExprInt": {"data": "-9223372036854775808"}},
            {"ExprInt": {"data": "9223372036854775807"}},
            {"ExprUint64": {"data": "18446744073709551615"}},
            {"ExprMap": {"data": {"key": {"ExprTuple": {"data": [
                {"ExprUint64": {"data": "9007199254740993"}}
            ]}}}}}
        ]}});
        assert_eq!(serde_json::to_value(&expr).unwrap(), expected);
        let restored: RhoExpr = serde_json::from_value(expected.clone()).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), expected);
        for number in [serde_json::json!(1), serde_json::json!(u64::MAX)] {
            assert!(serde_json::from_value::<RhoExpr>(
                serde_json::json!({"ExprInt": {"data": number}})
            )
            .is_err());
        }
    }

    #[test]
    fn validator_totals_preserve_sums_above_uint256() {
        let validator = |stake| ValidatorInfo {
            public_key: "validator".to_string(),
            stake,
        };
        assert_eq!(sum_validator_stakes(&[]), BigInt::from(0));
        let max = TokenAmount::max();
        let validators = vec![
            validator(max.clone()),
            validator(max.clone()),
            validator(1.into()),
        ];
        let total_stake = sum_validator_stakes(&validators);
        assert_eq!(total_stake, max.to_bigint() * 2 + 1);
        let json = serde_json::to_value(ValidatorsResponse {
            validators,
            total_stake: total_stake.clone(),
            block_number: 1,
            block_hash: "block".to_string(),
        })
        .unwrap();
        assert_eq!(json["totalStake"], total_stake.to_string());
        assert_eq!(json["validators"][0]["stake"], max.to_string());
    }

    #[test]
    fn optional_validator_stake_serializes_as_null_or_decimal_string() {
        let response = |stake: Option<TokenAmount>| ValidatorStatusResponse {
            public_key: "validator".to_string(),
            is_bonded: stake.is_some(),
            stake,
            block_number: 1,
            block_hash: "block".to_string(),
        };
        assert!(serde_json::to_value(response(None)).unwrap()["stake"].is_null());
        assert_eq!(
            serde_json::to_value(response(Some(TokenAmount::max()))).unwrap()["stake"],
            TokenAmount::max().to_string()
        );
    }

    #[test]
    fn public_and_admin_schemas_describe_exact_integer_strings() {
        use utoipa::OpenApi;

        use crate::rust::web::web_api_docs::{AdminApi, PublicApi};

        for api in [PublicApi::openapi(), AdminApi::openapi()] {
            let json = serde_json::to_value(api).unwrap();
            let schemas = &json["components"]["schemas"];
            for variant in ["ExprInt", "ExprUint64"] {
                let schema = schemas["RhoExpr"]["oneOf"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find_map(|s| s["properties"].get(variant))
                    .unwrap();
                assert_eq!(schema["properties"]["data"]["type"], "string", "{variant}");
                assert!(
                    schema["properties"]["data"].get("format").is_none(),
                    "{variant}"
                );
            }
            for (name, field) in [
                ("ValidatorInfo", "stake"),
                ("ValidatorsResponse", "totalStake"),
                ("BondInfoJson", "stake"),
                ("TransferInfoSerde", "amount"),
                ("BalanceResponse", "balance"),
                ("ApiStatus", "minPhloPrice"),
                ("DeployInfoSerde", "phloPrice"),
                ("PendingDeployJson", "phloPrice"),
            ] {
                assert_eq!(
                    schemas[name]["properties"][field]["type"], "string",
                    "{name}"
                );
                assert!(
                    schemas[name]["properties"][field].get("format").is_none(),
                    "{name}"
                );
            }
            assert!(
                schemas["ValidatorStatusResponse"]["properties"]["stake"]["type"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!("string"))
            );
            assert!(schemas["DeployResponse"]["properties"]["phloPrice"]["type"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("string")));
        }
    }

    #[test]
    fn pending_deploy_phlo_price_stays_exact_in_json() {
        let pending = PendingDeployJson {
            term: "Nil".to_string(),
            timestamp: 1,
            phlo_price: TokenAmount::max().to_string(),
            phlo_limit: 1,
            valid_after_block_number: 0,
            shard_id: "root".to_string(),
            deployer: "04aa".to_string(),
            sig: "aa".to_string(),
            sig_algorithm: "secp256k1".to_string(),
            expiration_timestamp: None,
            is_rejected: false,
        };
        let json = serde_json::to_value(pending).unwrap();
        assert_eq!(json["phloPrice"], TokenAmount::max().to_string());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the receipt amounts are U256 token
    // amounts, the U256 of the former literals 2, 1, 15, 21, 14, 1 and 100, and the price is a
    // decimal string in the JSON (it was the number 2).
    #[test]
    fn offered_receipt_json_preserves_rev_amounts_and_post_balance() {
        let response = OfferedReceiptResponse::from(OfferedSettlementReceipt {
            deploy_id: vec![1; 32],
            block_hash: vec![2; 32].into(),
            phlo_used: 7,
            fresh_phlo: 5,
            retained_phlo: 2,
            phlo_limit: 10,
            phlo_price: U256::from_u64(2),
            fee_rev: U256::ONE,
            rev_spent: U256::from_u64(15),
            rev_ceiling: U256::from_u64(21),
            purses: vec![OfferedPurseSettlement {
                address: vec![3; 32],
                resource_rev: U256::from_u64(14),
                fee_rev: U256::ONE,
                post_balance: U256::from_u64(100),
            }],
        });
        let json = serde_json::to_value(response).unwrap();
        assert_eq!(json["phloUsed"], 7);
        assert_eq!(json["freshPhlo"], 5);
        assert_eq!(json["retainedPhlo"], 2);
        assert_eq!(json["phloLimit"], 10);
        assert_eq!(json["phloPrice"], "2");
        assert_eq!(json["feeRev"], "1");
        assert_eq!(json["revSpent"], "15");
        assert_eq!(json["revCeiling"], "21");
        assert_eq!(json["purses"][0]["resourceRev"], "14");
        assert_eq!(json["purses"][0]["postBalance"], "100");
    }

    #[test]
    fn test_deploy_response_full_view_includes_all_fields() {
        let response = DeployResponse {
            deploy_id: "abc123".to_string(),
            block_hash: "hash1".to_string(),
            block_number: 100,
            timestamp: 1700000000000,
            cost: 500,
            errored: false,
            is_finalized: true,
            finalization_state: "Finalized".to_string(),
            rejection_count: 0,
            deployer: Some("deployer1".to_string()),
            term: Some("new ret in { ret!(42) }".to_string()),
            system_deploy_error: Some(String::new()),
            phlo_price: Some((10).to_string()),
            phlo_limit: Some(100000),
            sig_algorithm: Some("secp256k1".to_string()),
            valid_after_block_number: Some(0),
            transfers: Some(vec![]),
            parameters: Vec::new(),
        };

        let json = serde_json::to_value(&response).unwrap();

        assert_eq!(json["deployId"], "abc123");
        assert_eq!(json["blockHash"], "hash1");
        assert_eq!(json["blockNumber"], 100);
        assert_eq!(json["cost"], 500);
        assert_eq!(json["isFinalized"], true);
        assert_eq!(json["finalizationState"], "Finalized");
        assert_eq!(json["rejectionCount"], 0);
        assert!(json.get("deployer").is_some());
        assert!(json.get("term").is_some());
        assert_eq!(json["phloPrice"], "10");
        assert!(json.get("phloLimit").is_some());
        assert!(json.get("transfers").is_some());
        assert!(json.get("parameters").is_none());
        assert!(serde_json::from_value::<DeployResponse>(json)
            .unwrap()
            .parameters
            .is_empty());
    }

    #[test]
    fn test_deploy_response_summary_view_omits_optional_fields() {
        let response = DeployResponse {
            deploy_id: "abc123".to_string(),
            block_hash: "hash1".to_string(),
            block_number: 100,
            timestamp: 1700000000000,
            cost: 500,
            errored: false,
            is_finalized: true,
            finalization_state: "Pending".to_string(),
            rejection_count: 2,
            deployer: None,
            term: None,
            system_deploy_error: None,
            phlo_price: None,
            phlo_limit: None,
            sig_algorithm: None,
            valid_after_block_number: None,
            transfers: None,
            parameters: Vec::new(),
        };

        let json = serde_json::to_value(&response).unwrap();

        // Core fields present
        assert_eq!(json["deployId"], "abc123");
        assert_eq!(json["blockHash"], "hash1");
        assert_eq!(json["cost"], 500);
        assert_eq!(json["isFinalized"], true);
        assert_eq!(json["finalizationState"], "Pending");
        assert_eq!(json["rejectionCount"], 2);

        // Optional fields omitted
        assert!(json.get("deployer").is_none());
        assert!(json.get("term").is_none());
        assert!(json.get("phloPrice").is_none());
        assert!(json.get("phloLimit").is_none());
        assert!(json.get("sigAlgorithm").is_none());
        assert!(json.get("validAfterBlockNumber").is_none());
        assert!(json.get("transfers").is_none());
        assert!(json.get("parameters").is_none());
    }

    #[test]
    fn offered_http_wire_decoding_preserves_full_proto_and_rejects_noncanonical_data() {
        let proto = DeployDataProto {
            authorization_v61: Some(models::casper::DeployAuthorizationV61 {
                format_version:
                    models::rust::signed_phlo_deploy::OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION,
                ..Default::default()
            }),
            funding_intent: Some(vec![1, 2, 3].into()),
            phlo_limit: 7,
            // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): the wire price
            // is the 32-byte `TokenAmount` of dev.
            // phlo_price: 11,
            phlo_price: TokenAmount::from(11u64).to_wire().to_vec().into(),
            ..Default::default()
        };
        let wire = proto.encode_to_vec();
        let request = OfferedDeployRequest {
            deploy_data_proto_base64: STANDARD.encode(&wire),
        };
        assert_eq!(decode_offered_deploy_proto(&request).unwrap(), proto);

        let padded_variant = OfferedDeployRequest {
            deploy_data_proto_base64: format!("{}=", request.deploy_data_proto_base64),
        };
        assert!(decode_offered_deploy_proto(&padded_variant).is_err());

        let mut noncanonical = wire;
        noncanonical.extend_from_slice(&[0x38, 0x00]);
        let noncanonical = OfferedDeployRequest {
            deploy_data_proto_base64: STANDARD.encode(noncanonical),
        };
        assert!(decode_offered_deploy_proto(&noncanonical).is_err());
    }

    #[test]
    fn test_deploy_request_serialization() {
        let request = DeployRequest {
            data: DeployData {
                term: "contract".to_string(),
                time_stamp: 1234567890,
                phlo_price: (1).into(),
                phlo_limit: 1000000,
                valid_after_block_number: 0,
                shard_id: "".to_string(),
                expiration_timestamp: None,
                parameters: Vec::new(),
            },
            deployer: "0123456789abcdef".to_string(),
            signature: "fedcba9876543210".to_string(),
            sig_algorithm: "secp256k1".to_string(),
        };

        let json = serde_json::to_string(&request).unwrap();
        let deserialized: DeployRequest = serde_json::from_str(&json).unwrap();

        assert_eq!(request.deployer, deserialized.deployer);
        assert_eq!(request.signature, deserialized.signature);
        assert_eq!(request.sig_algorithm, deserialized.sig_algorithm);
    }

    #[test]
    fn test_rho_expr_serialization() {
        let expr = RhoExpr::ExprBool { data: true };
        let json = serde_json::to_string(&expr).unwrap();
        let deserialized: RhoExpr = serde_json::from_str(&json).unwrap();

        match deserialized {
            RhoExpr::ExprBool { data } => assert!(data),
            _ => panic!("Expected ExprBool"),
        }
    }

    #[test]
    fn test_expr_from_par_proto_empty() {
        let par = Par::default();
        let result = expr_from_par_proto(par);
        assert!(result.is_none());
    }

    #[test]
    fn test_expr_from_par_proto_single_bool() {
        let par = Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::GBool(true)),
            }],
            ..Default::default()
        };
        let result = expr_from_par_proto(par);
        assert!(matches!(result, Some(RhoExpr::ExprBool { data: true })));
    }

    #[test]
    fn test_expr_from_par_proto_multiple_exprs() {
        let par = Par {
            exprs: vec![
                Expr {
                    expr_instance: Some(ExprInstance::GBool(true)),
                },
                Expr {
                    expr_instance: Some(ExprInstance::GInt(42)),
                },
            ],
            ..Default::default()
        };
        let result = expr_from_par_proto(par);
        match result {
            Some(RhoExpr::ExprPar { data }) => {
                assert_eq!(data.len(), 2);
                assert!(matches!(data[0], RhoExpr::ExprBool { data: true }));
                assert!(matches!(data[1], RhoExpr::ExprInt { data: 42 }));
            }
            _ => panic!("Expected ExprPar with 2 elements"),
        }
    }

    #[test]
    fn test_expr_from_expr_proto_primitive_types() {
        // Test GBool
        let expr = Expr {
            expr_instance: Some(ExprInstance::GBool(true)),
        };
        let result = expr_from_expr_proto(expr);
        assert!(matches!(result, Some(RhoExpr::ExprBool { data: true })));

        // Test GInt
        let expr = Expr {
            expr_instance: Some(ExprInstance::GInt(42)),
        };
        let result = expr_from_expr_proto(expr);
        assert!(matches!(result, Some(RhoExpr::ExprInt { data: 42 })));

        // Test GString
        let expr = Expr {
            expr_instance: Some(ExprInstance::GString("hello".to_string())),
        };
        let result = expr_from_expr_proto(expr);
        assert!(matches!(result, Some(RhoExpr::ExprString { data }) if data == "hello"));

        // Test GUri
        let expr = Expr {
            expr_instance: Some(ExprInstance::GUri("rho:io:stdout".to_string())),
        };
        let result = expr_from_expr_proto(expr);
        assert!(matches!(result, Some(RhoExpr::ExprUri { data }) if data == "rho:io:stdout"));

        // Test GByteArray
        let expr = Expr {
            expr_instance: Some(ExprInstance::GByteArray(vec![0x01, 0x02, 0x03])),
        };
        let result = expr_from_expr_proto(expr);
        assert!(matches!(result, Some(RhoExpr::ExprBytes { data }) if data == "010203"));
    }

    #[test]
    fn test_expr_from_expr_proto_tuple() {
        let tuple = ETuple {
            ps: vec![
                Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GInt(1)),
                    }],
                    ..Default::default()
                },
                Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GString("hello".to_string())),
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let expr = Expr {
            expr_instance: Some(ExprInstance::ETupleBody(tuple)),
        };
        let result = expr_from_expr_proto(expr);
        match result {
            Some(RhoExpr::ExprTuple { data }) => {
                assert_eq!(data.len(), 2);
                assert!(matches!(data[0], RhoExpr::ExprInt { data: 1 }));
                assert!(matches!(data[1], RhoExpr::ExprString { data: ref d } if d == "hello"));
            }
            _ => panic!("Expected ExprTuple"),
        }
    }

    #[test]
    fn test_expr_from_expr_proto_list() {
        let list = EList {
            ps: vec![
                Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GInt(1)),
                    }],
                    ..Default::default()
                },
                Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GInt(2)),
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let expr = Expr {
            expr_instance: Some(ExprInstance::EListBody(list)),
        };
        let result = expr_from_expr_proto(expr);
        match result {
            Some(RhoExpr::ExprList { data }) => {
                assert_eq!(data.len(), 2);
                assert!(matches!(data[0], RhoExpr::ExprInt { data: 1 }));
                assert!(matches!(data[1], RhoExpr::ExprInt { data: 2 }));
            }
            _ => panic!("Expected ExprList"),
        }
    }

    #[test]
    fn test_expr_from_expr_proto_set() {
        let set = ESet {
            ps: vec![
                Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GString("a".to_string())),
                    }],
                    ..Default::default()
                },
                Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GString("b".to_string())),
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let expr = Expr {
            expr_instance: Some(ExprInstance::ESetBody(set)),
        };
        let result = expr_from_expr_proto(expr);
        match result {
            Some(RhoExpr::ExprSet { data }) => {
                assert_eq!(data.len(), 2);
                assert!(matches!(data[0], RhoExpr::ExprString { data: ref d } if d == "a"));
                assert!(matches!(data[1], RhoExpr::ExprString { data: ref d } if d == "b"));
            }
            _ => panic!("Expected ExprSet"),
        }
    }

    #[test]
    fn test_expr_from_expr_proto_map_keeps_int_and_sized_int_keys_apart() {
        let entry = |key: ExprInstance, value: &str| KeyValuePair {
            key: Some(Par {
                exprs: vec![Expr {
                    expr_instance: Some(key),
                }],
                ..Default::default()
            }),
            value: Some(Par {
                exprs: vec![Expr {
                    expr_instance: Some(ExprInstance::GString(value.to_string())),
                }],
                ..Default::default()
            }),
        };
        let map = EMap {
            kvs: vec![
                entry(ExprInstance::GInt(5), "int"),
                entry(ExprInstance::GUint64(5), "u64"),
                entry(ExprInstance::GInt32(5), "i32"),
                entry(ExprInstance::GUint8(5), "u8"),
            ],
            ..Default::default()
        };
        match expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EMapBody(map)),
        }) {
            Some(RhoExpr::ExprMap { data }) => {
                assert_eq!(data.len(), 4);
                assert!(matches!(data["5"], RhoExpr::ExprString { data: ref d } if d == "int"));
                assert!(matches!(data["5u64"], RhoExpr::ExprString { data: ref d } if d == "u64"));
                assert!(matches!(data["5i32"], RhoExpr::ExprString { data: ref d } if d == "i32"));
                assert!(matches!(data["5u8"], RhoExpr::ExprString { data: ref d } if d == "u8"));
            }
            _ => panic!("Expected ExprMap"),
        }
    }

    #[test]
    fn test_expr_from_expr_proto_map() {
        let map = EMap {
            kvs: vec![
                KeyValuePair {
                    key: Some(Par {
                        exprs: vec![Expr {
                            expr_instance: Some(ExprInstance::GString("key1".to_string())),
                        }],
                        ..Default::default()
                    }),
                    value: Some(Par {
                        exprs: vec![Expr {
                            expr_instance: Some(ExprInstance::GInt(42)),
                        }],
                        ..Default::default()
                    }),
                },
                KeyValuePair {
                    key: Some(Par {
                        exprs: vec![Expr {
                            expr_instance: Some(ExprInstance::GString("key2".to_string())),
                        }],
                        ..Default::default()
                    }),
                    value: Some(Par {
                        exprs: vec![Expr {
                            expr_instance: Some(ExprInstance::GString("value2".to_string())),
                        }],
                        ..Default::default()
                    }),
                },
            ],
            ..Default::default()
        };

        let expr = Expr {
            expr_instance: Some(ExprInstance::EMapBody(map)),
        };
        let result = expr_from_expr_proto(expr);
        match result {
            Some(RhoExpr::ExprMap { data }) => {
                assert_eq!(data.len(), 2);
                assert!(data.contains_key("key1"));
                assert!(data.contains_key("key2"));
                assert!(matches!(data["key1"], RhoExpr::ExprInt { data: 42 }));
                assert!(
                    matches!(data["key2"], RhoExpr::ExprString { data: ref d } if d == "value2")
                );
            }
            _ => panic!("Expected ExprMap"),
        }
    }

    #[test]
    fn test_unforg_from_proto_private() {
        let unforg = GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: vec![0x01, 0x02, 0x03],
            })),
        };
        let result = unforg_from_proto(unforg);
        match result {
            Some(RhoExpr::ExprUnforg { data }) => {
                assert!(matches!(data, RhoUnforg::UnforgPrivate { data: ref d } if d == "010203"));
            }
            _ => panic!("Expected ExprUnforg with UnforgPrivate"),
        }
    }

    #[test]
    fn test_unforg_from_proto_deploy() {
        let unforg = GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
                sig: vec![0x04, 0x05, 0x06],
            })),
        };
        let result = unforg_from_proto(unforg);
        match result {
            Some(RhoExpr::ExprUnforg { data }) => {
                assert!(matches!(data, RhoUnforg::UnforgDeploy { data: ref d } if d == "040506"));
            }
            _ => panic!("Expected ExprUnforg with UnforgDeploy"),
        }
    }

    #[test]
    fn test_unforg_from_proto_deployer() {
        let unforg = GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: vec![0x07, 0x08, 0x09],
            })),
        };
        let result = unforg_from_proto(unforg);
        match result {
            Some(RhoExpr::ExprUnforg { data }) => {
                assert!(matches!(data, RhoUnforg::UnforgDeployer { data: ref d } if d == "070809"));
            }
            _ => panic!("Expected ExprUnforg with UnforgDeployer"),
        }
    }

    #[test]
    fn test_expr_from_bundle_proto() {
        let bundle = Bundle {
            body: Some(Par {
                exprs: vec![Expr {
                    expr_instance: Some(ExprInstance::GString("bundle_content".to_string())),
                }],
                ..Default::default()
            }),
            write_flag: true,
            read_flag: false,
        };
        let result = expr_from_bundle_proto(bundle);
        assert!(matches!(
            result,
            Some(RhoExpr::ExprBundle { ref data, write: true, read: false })
            if matches!(data.as_ref(), RhoExpr::ExprString { data } if data == "bundle_content")
        ));
    }

    #[test]
    fn test_expr_from_bundle_proto_empty() {
        let bundle = Bundle {
            body: None,
            write_flag: false,
            read_flag: true,
        };
        let result = expr_from_bundle_proto(bundle);
        // Empty body bundle returns ExprBundle with ExprUnknown body
        assert!(matches!(
            result,
            Some(RhoExpr::ExprBundle {
                read: true,
                write: false,
                ..
            })
        ));
    }

    #[test]
    fn test_extract_key_from_expr() {
        // Test string key
        let expr = RhoExpr::ExprString {
            data: "hello".to_string(),
        };
        assert_eq!(extract_key_from_expr(&expr), "hello");

        // Test int key
        let expr = RhoExpr::ExprInt { data: 42 };
        assert_eq!(extract_key_from_expr(&expr), "42");

        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUint64 { data: 42 }),
            "42u64"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprInt32 { data: -42 }),
            "-42i32"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUint32 { data: 42 }),
            "42u32"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUint16 { data: 42 }),
            "42u16"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUint8 { data: 42 }),
            "42u8"
        );

        // Test bool key
        let expr = RhoExpr::ExprBool { data: true };
        assert_eq!(extract_key_from_expr(&expr), "true");

        // Test URI key
        let expr = RhoExpr::ExprUri {
            data: "rho:io:stdout".to_string(),
        };
        assert_eq!(extract_key_from_expr(&expr), "rho:io:stdout");

        // Test bytes key
        let expr = RhoExpr::ExprBytes {
            data: "010203".to_string(),
        };
        assert_eq!(extract_key_from_expr(&expr), "010203");

        // Test unforgeable keys
        let expr = RhoExpr::ExprUnforg {
            data: RhoUnforg::UnforgPrivate {
                data: "private".to_string(),
            },
        };
        assert_eq!(extract_key_from_expr(&expr), "private");

        // Test complex key type — serialized to JSON
        let expr = RhoExpr::ExprPar { data: vec![] };
        let key = extract_key_from_expr(&expr);
        assert!(
            !key.is_empty(),
            "complex keys should serialize to non-empty string"
        );
    }

    fn int_par(value: i64) -> Par {
        Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::GInt(value)),
            }],
            ..Default::default()
        }
    }

    fn as_json(expr: &RhoExpr) -> serde_json::Value { serde_json::to_value(expr).unwrap() }

    #[test]
    fn test_expr_from_expr_proto_extended_numerics() {
        let double = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::GDouble(2.5f64.to_bits())),
        });
        assert!(matches!(double, Some(RhoExpr::ExprFloat { data }) if data == 2.5));

        let sized = |instance| {
            expr_from_expr_proto(Expr {
                expr_instance: Some(instance),
            })
        };
        assert!(
            matches!(sized(ExprInstance::GUint64(u64::MAX)), Some(RhoExpr::ExprUint64 { data }) if data == u64::MAX)
        );
        assert!(
            matches!(sized(ExprInstance::GInt32(-7)), Some(RhoExpr::ExprInt32 { data }) if data == -7)
        );
        assert!(
            matches!(sized(ExprInstance::GUint32(7)), Some(RhoExpr::ExprUint32 { data }) if data == 7)
        );
        assert!(
            matches!(sized(ExprInstance::GUint16(7)), Some(RhoExpr::ExprUint16 { data }) if data == 7)
        );
        assert!(
            matches!(sized(ExprInstance::GUint8(7)), Some(RhoExpr::ExprUint8 { data }) if data == 7)
        );
        let float32 = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::GFloat32(2.5f32.to_bits())),
        });
        assert!(matches!(float32, Some(RhoExpr::ExprFloat32 { data }) if data == 2.5));

        let big_int = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::GBigInt(vec![0x01, 0x00])),
        });
        assert!(matches!(big_int, Some(RhoExpr::ExprBigInt { data }) if data == "256"));

        let big_rat = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::GBigRat(models::rhoapi::GBigRational {
                numerator: vec![0x03],
                denominator: vec![0x07],
            })),
        });
        assert!(matches!(
            big_rat,
            Some(RhoExpr::ExprBigRat { numerator, denominator })
            if numerator == "3" && denominator == "7"
        ));

        let fixed_point = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::GFixedPoint(models::rhoapi::GFixedPoint {
                unscaled: vec![0x7b],
                scale: 2,
            })),
        });
        assert!(matches!(
            fixed_point,
            Some(RhoExpr::ExprFixedPoint { value, scale: 2 }) if value == "123"
        ));
    }

    #[test]
    fn test_expr_from_expr_proto_unary_operators() {
        use models::rhoapi::{ENeg, ENot};

        let not = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::ENotBody(ENot {
                p: Some(int_par(1)),
            })),
        })
        .unwrap();
        assert_eq!(
            as_json(&not),
            serde_json::json!({"ExprNot": {"data": {"ExprInt": {"data": "1"}}}})
        );

        let neg = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::ENegBody(ENeg {
                p: Some(int_par(2)),
            })),
        })
        .unwrap();
        assert!(matches!(neg, RhoExpr::ExprNeg { .. }));
    }

    #[test]
    fn test_expr_from_expr_proto_binary_operators() {
        use models::rhoapi::{
            EAnd, EDiv, EEq, EGt, EGte, ELt, ELte, EMinus, EMinusMinus, EMod, EMult, ENeq, EOr,
            EPercentPercent, EPlus, EPlusPlus,
        };

        let plus = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EPlusBody(EPlus {
                p1: Some(int_par(1)),
                p2: Some(int_par(2)),
            })),
        })
        .unwrap();
        assert_eq!(
            as_json(&plus),
            serde_json::json!({"ExprPlus": {
                "left": {"ExprInt": {"data": "1"}},
                "right": {"ExprInt": {"data": "2"}},
            }})
        );

        let cases = vec![
            (
                ExprInstance::EMinusBody(EMinus {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprMinus",
            ),
            (
                ExprInstance::EMultBody(EMult {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprMult",
            ),
            (
                ExprInstance::EDivBody(EDiv {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprDiv",
            ),
            (
                ExprInstance::EModBody(EMod {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprMod",
            ),
            (
                ExprInstance::ELtBody(ELt {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprLt",
            ),
            (
                ExprInstance::ELteBody(ELte {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprLte",
            ),
            (
                ExprInstance::EGtBody(EGt {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprGt",
            ),
            (
                ExprInstance::EGteBody(EGte {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprGte",
            ),
            (
                ExprInstance::EEqBody(EEq {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprEq",
            ),
            (
                ExprInstance::ENeqBody(ENeq {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprNeq",
            ),
            (
                ExprInstance::EAndBody(EAnd {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprAnd",
            ),
            (
                ExprInstance::EOrBody(EOr {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprOr",
            ),
            (
                ExprInstance::EPlusPlusBody(EPlusPlus {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprConcat",
            ),
            (
                ExprInstance::EPercentPercentBody(EPercentPercent {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprInterpolate",
            ),
            (
                ExprInstance::EMinusMinusBody(EMinusMinus {
                    p1: Some(int_par(1)),
                    p2: Some(int_par(2)),
                }),
                "ExprDiff",
            ),
        ];

        for (instance, expected_variant) in cases {
            let result = expr_from_expr_proto(Expr {
                expr_instance: Some(instance),
            })
            .unwrap();
            let json = as_json(&result);
            assert!(
                json.get(expected_variant).is_some(),
                "expected {expected_variant}, got {json}"
            );
            assert_eq!(json[expected_variant]["left"]["ExprInt"]["data"], "1");
            assert_eq!(json[expected_variant]["right"]["ExprInt"]["data"], "2");
        }
    }

    #[test]
    fn test_expr_from_expr_proto_matches_and_method() {
        use models::rhoapi::{EMatches, EMethod};

        let matches_expr = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EMatchesBody(EMatches {
                target: Some(int_par(1)),
                pattern: Some(int_par(2)),
            })),
        })
        .unwrap();
        let json = as_json(&matches_expr);
        assert_eq!(json["ExprMatches"]["target"]["ExprInt"]["data"], "1");
        assert_eq!(json["ExprMatches"]["pattern"]["ExprInt"]["data"], "2");

        let method_expr = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "nth".to_string(),
                target: Some(int_par(1)),
                arguments: vec![int_par(2), int_par(3)],
                ..Default::default()
            })),
        })
        .unwrap();
        match method_expr {
            RhoExpr::ExprMethod { name, args, target } => {
                assert_eq!(name, "nth");
                assert_eq!(args.len(), 2);
                assert!(matches!(*target, RhoExpr::ExprInt { data: 1 }));
            }
            other => panic!("expected ExprMethod, got {:?}", other),
        }
    }

    #[test]
    fn test_expr_from_expr_proto_var_instances() {
        use models::rhoapi::var::VarInstance;
        use models::rhoapi::{EVar, Var};

        let var_of = |instance: Option<VarInstance>| {
            expr_from_expr_proto(Expr {
                expr_instance: Some(ExprInstance::EVarBody(EVar {
                    v: instance.map(|var_instance| Var {
                        var_instance: Some(var_instance),
                    }),
                })),
            })
            .unwrap()
        };

        assert!(matches!(
            var_of(Some(VarInstance::BoundVar(3))),
            RhoExpr::ExprVar { index: 3 }
        ));
        assert!(matches!(
            var_of(Some(VarInstance::FreeVar(2))),
            RhoExpr::ExprVar { index: 2 }
        ));
        assert!(matches!(
            var_of(Some(VarInstance::Wildcard(
                models::rhoapi::var::WildcardMsg {}
            ))),
            RhoExpr::ExprVar { index: -1 }
        ));
        assert!(matches!(var_of(None), RhoExpr::ExprVar { index: -1 }));
    }

    #[test]
    fn test_expr_from_expr_proto_pathmap_and_zipper() {
        use models::rhoapi::{EPathMap, EZipper};

        let pathmap = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EPathmapBody(EPathMap {
                ps: vec![int_par(1), int_par(2)],
                ..Default::default()
            })),
        })
        .unwrap();
        assert!(matches!(&pathmap, RhoExpr::ExprList { data } if data.len() == 2));

        let zipper = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EZipperBody(EZipper {
                pathmap: Some(EPathMap {
                    ps: vec![int_par(1)],
                    ..Default::default()
                }),
                current_path: vec![vec![0xaa]],
                ..Default::default()
            })),
        })
        .unwrap();
        match zipper {
            RhoExpr::ExprTuple { data } => {
                assert_eq!(data.len(), 2);
                assert!(matches!(&data[0], RhoExpr::ExprList { data } if data.len() == 1));
                assert!(matches!(&data[1], RhoExpr::ExprList { data }
                        if matches!(&data[0], RhoExpr::ExprBytes { data } if data == "aa")));
            }
            other => panic!("expected ExprTuple, got {:?}", other),
        }

        let empty_zipper = expr_from_expr_proto(Expr {
            expr_instance: Some(ExprInstance::EZipperBody(EZipper::default())),
        })
        .unwrap();
        assert!(matches!(
            &empty_zipper,
            RhoExpr::ExprTuple { data }
            if matches!(&data[0], RhoExpr::ExprList { data } if data.is_empty())
        ));
    }

    #[test]
    fn test_expr_from_par_proto_process_par_is_unknown_process() {
        let par = Par {
            sends: vec![models::rhoapi::Send::default()],
            ..Default::default()
        };
        let result = expr_from_par_proto(par);
        assert!(matches!(
            result,
            Some(RhoExpr::ExprUnknown { type_name }) if type_name == "Process"
        ));
    }

    #[test]
    fn test_par_to_expr_none_falls_back_to_nil_unknown() {
        let result = par_to_expr(None);
        assert!(matches!(result, RhoExpr::ExprUnknown { type_name } if type_name == "Nil"));
    }

    #[test]
    fn test_unforg_from_proto_sys_auth_token() {
        let unforg = GUnforgeable {
            unf_instance: Some(UnfInstance::GSysAuthTokenBody(
                models::rhoapi::GSysAuthToken {},
            )),
        };
        let result = unforg_from_proto(unforg);
        assert!(matches!(
            result,
            Some(RhoExpr::ExprUnforg {
                data: RhoUnforg::UnforgSysAuthToken
            })
        ));
    }

    #[test]
    fn test_to_par_builds_unforgeable_for_each_variant() {
        let private = to_par(RhoUnforg::UnforgPrivate {
            data: "0102".to_string(),
        })
        .unwrap();
        assert!(matches!(
            private.unforgeables[0].unf_instance.as_ref().unwrap(),
            UnfInstance::GPrivateBody(body) if body.id == vec![1u8, 2]
        ));

        let deploy = to_par(RhoUnforg::UnforgDeploy {
            data: "0304".to_string(),
        })
        .unwrap();
        assert!(matches!(
            deploy.unforgeables[0].unf_instance.as_ref().unwrap(),
            UnfInstance::GDeployIdBody(body) if body.sig == vec![3u8, 4]
        ));

        let deployer = to_par(RhoUnforg::UnforgDeployer {
            data: "0506".to_string(),
        })
        .unwrap();
        assert!(matches!(
            deployer.unforgeables[0].unf_instance.as_ref().unwrap(),
            UnfInstance::GDeployerIdBody(body) if body.public_key == vec![5u8, 6]
        ));

        let token = to_par(RhoUnforg::UnforgSysAuthToken).unwrap();
        assert!(matches!(
            token.unforgeables[0].unf_instance.as_ref().unwrap(),
            UnfInstance::GSysAuthTokenBody(_)
        ));
    }

    #[test]
    fn test_to_par_rejects_invalid_hex() {
        let result = to_par(RhoUnforg::UnforgPrivate {
            data: "not-hex".to_string(),
        });
        assert!(result.unwrap_err().to_string().contains("Invalid hex"));
    }

    #[test]
    fn test_validate_and_decode_pubkey() {
        let bad_hex = validate_and_decode_pubkey("zz");
        assert!(bad_hex
            .unwrap_err()
            .to_string()
            .contains("invalid public key hex"));

        let bad_key = validate_and_decode_pubkey("0102");
        assert!(bad_key.is_err());

        let (_sk, pk) = crypto::rust::signatures::secp256k1::Secp256k1.new_key_pair();
        let valid = validate_and_decode_pubkey(&hex::encode(&pk.bytes)).unwrap();
        assert_eq!(valid, pk.bytes.to_vec());
    }

    #[test]
    fn test_web_api_error_display() {
        assert_eq!(
            WebApiError::BlockApiError("a".to_string()).to_string(),
            "Block API error: a"
        );
        assert_eq!(
            WebApiError::SignatureError("b".to_string()).to_string(),
            "Signature error: b"
        );
        assert_eq!(
            WebApiError::InvalidFormat("c".to_string()).to_string(),
            "Invalid format: c"
        );
    }

    #[test]
    fn test_deploy_state_json_labels() {
        use casper::rust::api::deploy_finalization_status::DeployFinalizationState as S;
        assert_eq!(deploy_state_json_label(S::Finalized), "Finalized");
        assert_eq!(deploy_state_json_label(S::Failed), "Failed");
        assert_eq!(deploy_state_json_label(S::Pending), "Pending");
        assert_eq!(deploy_state_json_label(S::Expired), "Expired");
    }

    #[test]
    fn test_to_rho_data_response_converts_pars_and_keeps_cost() {
        let response = to_rho_data_response(vec![int_par(9)], LightBlockInfo::default(), 42);
        assert_eq!(response.cost, 42);
        assert_eq!(response.expr.len(), 1);
        assert!(matches!(response.expr[0], RhoExpr::ExprInt { data: 9 }));
    }

    #[test]
    fn test_extract_key_from_expr_remaining_variants() {
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprFloat { data: 1.5 }),
            "1.5"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprBigInt {
                data: "12345".to_string()
            }),
            "12345"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUnforg {
                data: RhoUnforg::UnforgDeploy {
                    data: "dd".to_string()
                }
            }),
            "dd"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUnforg {
                data: RhoUnforg::UnforgDeployer {
                    data: "ee".to_string()
                }
            }),
            "ee"
        );
        assert_eq!(
            extract_key_from_expr(&RhoExpr::ExprUnforg {
                data: RhoUnforg::UnforgSysAuthToken
            }),
            "SysAuthToken"
        );
    }
}
