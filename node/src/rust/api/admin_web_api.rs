//! Admin Web API implementation for F1r3fly node
//! Ported from node/src/main/scala/coop/rchain/node/api/AdminWebApi.scala

use std::sync::Arc;

use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
use casper::rust::api::block_api::{BlockAPI, ProposeReadOnlyError};
use casper::rust::api::validator_liveness::validator_liveness;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::state::instances::proposer_state::ProposerState;
use casper::rust::ProposeFunction;
use eyre::Result;
use tokio::sync::RwLock;

use crate::rust::api::serde_types::validator_liveness::ValidatorLivenessResponse;

/// Admin Web API trait defining the interface for admin HTTP endpoints
#[async_trait::async_trait]
pub trait AdminWebApi {
    /// Trigger a block proposal
    async fn propose(&self) -> Result<String>;

    /// Get the result of the latest proposal
    async fn propose_result(&self) -> Result<String>;

    async fn evict_pending_deploy(
        &self,
        sig: Vec<u8>,
        owner: Option<[u8; 32]>,
    ) -> Result<Option<MempoolEviction>>;

    /// This node's view of every validator's liveness, and what its last
    /// finalized block records of claims and ejections.
    async fn validator_liveness(&self) -> Result<ValidatorLivenessResponse>;
}

/// Admin Web API implementation
pub struct AdminWebApiImpl {
    trigger_propose_f_opt: Option<Arc<ProposeFunction>>,
    proposer_state_ref_opt: Option<Arc<RwLock<ProposerState>>>,
    engine_cell: Arc<EngineCell>,
}

impl AdminWebApiImpl {
    pub fn new(
        trigger_propose_f_opt: Option<Arc<ProposeFunction>>,
        proposer_state_ref_opt: Option<Arc<RwLock<ProposerState>>>,
        engine_cell: Arc<EngineCell>,
    ) -> Self {
        Self {
            trigger_propose_f_opt,
            proposer_state_ref_opt,
            engine_cell,
        }
    }
}

#[async_trait::async_trait]
impl AdminWebApi for AdminWebApiImpl {
    async fn evict_pending_deploy(
        &self,
        sig: Vec<u8>,
        owner: Option<[u8; 32]>,
    ) -> Result<Option<MempoolEviction>> {
        let engine = self.engine_cell.get().await;
        let Some(casper) = engine.with_casper() else {
            return Ok(None);
        };
        tokio::task::spawn_blocking(move || casper.evict_pending_deploy(&sig, owner))
            .await?
            .map(Some)
            .map_err(Into::into)
    }

    async fn propose(&self) -> Result<String> {
        match &self.trigger_propose_f_opt {
            Some(trigger_propose_f) => {
                BlockAPI::create_block(&self.engine_cell, trigger_propose_f, false).await
            }
            None => Err(eyre::Report::new(ProposeReadOnlyError)),
        }
    }

    async fn propose_result(&self) -> Result<String> {
        match &self.proposer_state_ref_opt {
            Some(proposer_state_ref) => {
                let mut proposer_state = proposer_state_ref.write().await;
                BlockAPI::get_propose_result(&mut proposer_state).await
            }
            None => Err(eyre::eyre!("Error: read-only node.")),
        }
    }

    async fn validator_liveness(&self) -> Result<ValidatorLivenessResponse> {
        let report = validator_liveness(&self.engine_cell).await?;
        Ok(ValidatorLivenessResponse::from(&report))
    }
}
