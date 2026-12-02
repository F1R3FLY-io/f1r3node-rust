//! Trait dispatch — `impl Casper` and `impl MultiParentCasper` for
//! `MultiParentCasperImpl`. Each method is a thin delegate to a free
//! function in a sibling sub-module.
//!
//! Phase 3 Step 6 — final extraction. Both trait impl blocks live here
//! because Rust requires each `impl Trait for Type` block to live in a
//! single file. The delegates make the dispatch surface small (each
//! method is 2–4 lines) so the file is reviewable as a single concern
//! ("how the casper engine binds into its public protocol surface").

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use block_storage::rust::dag::block_dag_key_value_storage::{DeployId, KeyValueDagRepresentation};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;

use super::types::MultiParentCasperImpl;
use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::casper::{
    Casper, CasperShardConf, CasperSnapshot, DeployError, MultiParentCasper,
};
use crate::rust::errors::CasperError;
use crate::rust::safety::initial_fault;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;

#[async_trait]
impl Casper for MultiParentCasperImpl {
    fn v6_engine(&self) -> Option<Arc<crate::rust::v6::V6Engine>> { self.v6.clone() }

    fn offered_pool_status(
        &self,
        deploy_id: &[u8],
    ) -> Result<crate::rust::v6::receipt::PoolStatus, CasperError> {
        use crate::rust::v6::receipt::PoolStatus;
        if self.deploy_storage.contains_sig(deploy_id)?
            || self
                .rejected_deploy_buffer
                .lock()?
                .contains_sig(deploy_id)?
        {
            return Ok(PoolStatus::Pending);
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9): the branch's envelope
        // rejection log keys a rejection by DeployIdV6, so an id of another length has none. The
        // replaced line was `Ok(match self.deploy_storage.rejection(deploy_id) {`.
        let rejection = models::rust::deploy_id::DeployIdV6::try_from(deploy_id)
            .ok()
            .and_then(|deploy_id| self.deploy_storage.envelope_rejection(&deploy_id));
        Ok(match rejection {
            Some(rejection) => PoolStatus::Rejected(rejection),
            None => PoolStatus::Absent,
        })
    }

    async fn request_block_from_peers(&self, hash: BlockHash) -> Result<(), CasperError> {
        self.ingest.need(hash).await
    }

    async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
        super::snapshot::compute_snapshot(self).await
    }

    fn dag_contains(&self, hash: &BlockHash) -> Result<bool, CasperError> {
        super::block_admission::admit_dag_contains(self, hash)
    }

    fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> {
        super::block_admission::admit_get_approved_block(self)
    }

    fn offered_funded_active(&self) -> bool { self.offered_funded_active }

    fn adopted_resource_policy(
        &self,
    ) -> Option<&crate::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy>
    {
        self.adopted_resource_policy.as_ref()
    }

    fn effective_anchor_number(&self) -> i64 { self.effective_anchor.load(Ordering::Acquire) }

    fn effective_anchor_handle(&self) -> Arc<AtomicI64> { self.effective_anchor.clone() }

    fn deploy(
        &self,
        deploy: Signed<DeployData>,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        super::block_admission::admit_deploy(self, deploy)
    }

    fn deploy_envelope(
        &self,
        envelope: DeployEnvelope,
        adopted_policy: &crate::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        super::block_admission::admit_deploy_envelope(self, envelope, adopted_policy)
    }

    async fn estimator(
        &self,
        dag: &mut KeyValueDagRepresentation,
    ) -> Result<Vec<BlockHash>, CasperError> {
        super::snapshot::estimator(self, dag).await
    }

    fn get_version(&self) -> i64 { self.casper_shard_conf.casper_version }

    #[tracing::instrument(level = "info", skip(self, block, snapshot), fields(block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash)))]
    async fn validate(
        &self,
        block: &BlockMessage,
        snapshot: &mut CasperSnapshot,
    ) -> Result<Either<BlockError, ValidBlock>, CasperError> {
        super::validation_dispatcher::dispatch_validate(self, block, snapshot).await
    }

    async fn validate_self_created(
        &self,
        block: &BlockMessage,
        snapshot: &mut CasperSnapshot,
        pre_state_hash: Bytes,
        post_state_hash: Bytes,
    ) -> Result<Either<BlockError, ValidBlock>, CasperError> {
        super::validation_dispatcher::dispatch_validate_self_created(
            self,
            block,
            snapshot,
            pre_state_hash,
            post_state_hash,
        )
        .await
    }

    #[tracing::instrument(level = "info", skip(self, block), fields(block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash)))]
    async fn handle_valid_block(
        &self,
        block: &BlockMessage,
    ) -> Result<KeyValueDagRepresentation, CasperError> {
        super::block_admission::admit_handle_valid_block(self, block).await
    }

    fn handle_invalid_block(
        &self,
        block: &BlockMessage,
        status: &InvalidBlock,
        dag: &KeyValueDagRepresentation,
    ) -> Result<KeyValueDagRepresentation, CasperError> {
        super::validation_dispatcher::dispatch_handle_invalid_block(self, block, status, dag)
    }
}

#[async_trait]
impl MultiParentCasper for MultiParentCasperImpl {
    fn attach_observer(
        &self,
        binding: crate::rust::soak_observer::ObserverBinding,
    ) -> Result<
        crate::rust::soak_observer::CaptureEndpoint,
        crate::rust::soak_observer::AttachmentError,
    > {
        self.observer
            .set(binding)
            .map_err(|_| crate::rust::soak_observer::AttachmentError::AlreadyAttached)?;
        Ok(crate::rust::soak_observer::CaptureEndpoint::new(
            self.block_dag_storage.clone(),
            self.block_store.clone(),
            &self.casper_shard_conf,
            &self.approved_block,
        ))
    }

    fn normalized_initial_fault(
        &self,
        weights: HashMap<Validator, num_bigint::BigInt>,
    ) -> Result<f32, CasperError> {
        let dag = self.block_dag_storage.get_representation()?;
        let mut held = Vec::new();
        for validator in weights.keys() {
            held.extend(dag.equivocations_of(validator)?);
        }
        let equivocations = initial_fault::equivocations(&held);
        let equivocating_weight = initial_fault::equivocating_weight(
            &weights,
            equivocations.iter().map(|(sender, _)| sender),
        );

        let total_weight = initial_fault::total_weight(&weights);
        Ok(initial_fault::normalized_initial_fault(
            equivocating_weight,
            total_weight,
        ))
    }

    async fn last_finalized_block(&self) -> Result<BlockMessage, CasperError> {
        super::finalization_runner::read_last_finalized_block(
            &self.block_dag_storage,
            &self.block_store,
        )
    }

    async fn block_dag(&self) -> Result<KeyValueDagRepresentation, CasperError> {
        self.block_dag_storage
            .get_representation()
            .map_err(Into::into)
    }

    fn is_local_validator_bonded(&self) -> bool { self.finalized_bond_cache.is_bonded() }

    fn block_store(&self) -> &KeyValueBlockStore { &self.block_store }

    fn genesis_block_hash(&self) -> Result<Option<BlockHash>, CasperError> {
        self.block_dag_storage.genesis_hash().map_err(Into::into)
    }

    fn get_validator(&self) -> Option<ValidatorIdentity> { self.validator_id.clone() }

    async fn get_history_exporter(&self) -> Arc<dyn RSpaceExporter> {
        self.runtime_manager.get_history_repo().exporter()
    }

    fn runtime_manager(&self) -> Arc<RuntimeManager> { self.runtime_manager.clone() }

    fn casper_shard_conf(&self) -> &CasperShardConf { &self.casper_shard_conf }

    fn rejected_deploy_buffer_contains_sig(&self, sig: &[u8]) -> Result<bool, CasperError> {
        self.rejected_deploy_buffer
            .lock()?
            .contains_sig(sig)
            .map_err(Into::into)
    }

    async fn has_pending_deploys_in_storage(&self) -> Result<bool, CasperError> {
        let snapshot = self.get_snapshot().await?;
        self.has_pending_deploys_in_storage_for_snapshot(&snapshot)
            .await
    }

    async fn has_pending_deploys_in_storage_for_snapshot(
        &self,
        snapshot: &CasperSnapshot,
    ) -> Result<bool, CasperError> {
        // C15 / Arch-3: body extracted to
        // `block_admission::admit_has_pending_deploys_in_storage_for_snapshot`.
        // `dispatch.rs` hosts only thin trait delegates per the
        // module-level doc-comment.
        super::block_admission::admit_has_pending_deploys_in_storage_for_snapshot(self, snapshot)
            .await
    }

    // Changed by DR-134 (DR-66): legacy deploys and offered envelopes.
    // async fn list_pending_deploys(&self) -> Result<Vec<(Signed<DeployData>, bool)>, CasperError> {
    async fn list_pending_deploys(
        &self,
    ) -> Result<
        Vec<(
            block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate,
            bool,
        )>,
        CasperError,
    > {
        super::block_admission::admit_list_pending_deploys(self).await
    }
}
