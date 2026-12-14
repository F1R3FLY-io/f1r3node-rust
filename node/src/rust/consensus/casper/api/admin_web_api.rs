//! Admin Web API implementation for F1r3fly node
//! Ported from node/src/main/scala/coop/rchain/node/api/AdminWebApi.scala

use std::sync::Arc;

use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
use casper::rust::api::block_api::{BlockAPI, ProposeReadOnlyError};
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::state::instances::proposer_state::ProposerState;
use casper::rust::ProposeFunction;
use eyre::Result;
use tokio::sync::RwLock;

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
}

/// Admin Web API implementation
pub struct AdminWebApiImpl {
    consensus: Option<consensus_runtime::ConsensusHandle>,
    background_tasks: Option<casper::rust::background_tasks::BackgroundTaskSpawner>,
    trigger_propose_f_opt: Option<Arc<ProposeFunction>>,
    proposer_state_ref_opt: Option<Arc<RwLock<ProposerState>>>,
    engine_cell: Arc<EngineCell>,
}

impl AdminWebApiImpl {
    pub fn with_background_tasks(
        mut self,
        tasks: casper::rust::background_tasks::BackgroundTaskSpawner,
    ) -> Self {
        self.background_tasks = Some(tasks);
        self
    }

    pub fn with_consensus(mut self, handle: consensus_runtime::ConsensusHandle) -> Self {
        self.consensus = Some(handle);
        self
    }

    pub fn new(
        trigger_propose_f_opt: Option<Arc<ProposeFunction>>,
        proposer_state_ref_opt: Option<Arc<RwLock<ProposerState>>>,
        engine_cell: Arc<EngineCell>,
    ) -> Self {
        Self {
            consensus: None,
            background_tasks: None,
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
        if self
            .consensus
            .as_ref()
            .is_some_and(|handle| handle.status().phase != consensus_api::Phase::Ready)
        {
            return Ok(None);
        }
        let engine = self.engine_cell.get().await;
        let Some(casper) = engine.with_casper() else {
            return Ok(None);
        };
        if let Some(spawn) = &self.background_tasks {
            let (reply, result) = tokio::sync::oneshot::channel();
            spawn(
                "mempool eviction",
                Box::pin(async move {
                    let result =
                        tokio::task::block_in_place(|| casper.evict_pending_deploy(&sig, owner));
                    let _ = reply.send(result);
                    Ok(())
                }),
            )?;
            return result.await?.map(Some).map_err(Into::into);
        }
        tokio::task::spawn_blocking(move || casper.evict_pending_deploy(&sig, owner))
            .await?
            .map(Some)
            .map_err(Into::into)
    }

    async fn propose(&self) -> Result<String> {
        if let Some(handle) = &self.consensus {
            return crate::rust::consensus::casper::api_compat::propose(handle, false).await;
        }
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
}
