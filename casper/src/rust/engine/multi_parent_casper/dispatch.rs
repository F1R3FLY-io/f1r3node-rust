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
use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;

use super::types::MultiParentCasperImpl;
use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::blocks::ingest::ingest_step::IngestStep;
use crate::rust::casper::{
    Casper, CasperShardConf, CasperSnapshot, DeployError, IncomingValidation, MultiParentCasper,
};
use crate::rust::errors::CasperError;
use crate::rust::safety::initial_fault;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;

#[async_trait]
impl Casper for MultiParentCasperImpl {
    async fn request_block_from_peers(&self, hash: BlockHash) -> Result<(), CasperError> {
        self.ingest.need(hash).await
    }

    async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
        let snapshot = super::snapshot::compute_snapshot(self).await?;
        super::block_admission::record_pending_deploys_view(self, &snapshot);
        Ok(snapshot)
    }

    #[tracing::instrument(level = "info", skip(self, block), fields(block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash)))]
    async fn validate(&self, block: &BlockMessage) -> Result<IncomingValidation, CasperError> {
        let mut context = IngestStep::ValidationSetup
            .time(|| super::validation_dispatcher::incoming_context(self))?;
        let verdict = IngestStep::Validation
            .time_async(super::validation_dispatcher::dispatch_validate(
                self,
                block,
                &mut context,
            ))
            .await;
        Ok(IncomingValidation {
            dag: context.dag,
            verdict,
        })
    }

    fn bucket_view(&self) -> Arc<crate::rust::economics::bucket_view::BucketView> {
        self.bucket_view.clone()
    }

    async fn request_ejections(&self, snapshot: &CasperSnapshot) -> Result<(), CasperError> {
        let Some(identity) = self.validator_id.as_ref() else {
            return Ok(());
        };
        let own = Bytes::copy_from_slice(&identity.public_key.bytes);
        let offers = self.bucket_view.proposal(&own).ejection_offers;
        self.request_ejections_of(snapshot, &offers).await
    }

    fn dag_contains(&self, hash: &BlockHash) -> Result<bool, CasperError> {
        super::block_admission::admit_dag_contains(self, hash)
    }

    fn state_root_recorded(
        &self,
        root: &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash,
    ) -> Result<bool, CasperError> {
        self.runtime_manager.root_recorded(root)
    }

    fn signed_heights(&self) -> Vec<(Validator, i64)> { self.ingest.view().signed_heights() }

    fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> {
        super::block_admission::admit_get_approved_block(self)
    }

    fn effective_anchor_number(&self) -> i64 { self.effective_anchor.load(Ordering::Acquire) }

    fn effective_anchor_handle(&self) -> Arc<AtomicI64> { self.effective_anchor.clone() }

    fn deploy(
        &self,
        deploy: Signed<DeployData>,
        owner: Option<[u8; 32]>,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        super::block_admission::admit_deploy(self, deploy, owner)
    }

    async fn estimator(
        &self,
        dag: &mut KeyValueDagRepresentation,
    ) -> Result<Vec<BlockHash>, CasperError> {
        super::snapshot::estimator(self, dag).await
    }

    fn get_version(&self) -> i64 { self.casper_shard_conf.casper_version }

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
    fn recovery_intent(
        &self,
    ) -> Result<Option<models::rust::casper::protocol::casper_message::RecoveryIntent>, CasperError>
    {
        let (Some(identity), Some(record)) = (&self.validator_id, &self.signing_record) else {
            return Ok(None);
        };
        Ok(crate::rust::recovery::pending_intent(
            identity,
            record,
            self.block_store.get_recovery_state()?,
            &super::snapshot::chain_id(self)?,
        ))
    }

    fn note_recovery_intent(
        &self,
        intent: models::rust::casper::protocol::casper_message::RecoveryIntent,
    ) -> Result<bool, CasperError> {
        let kept = self.keep_recovery_intent(intent)?;
        metrics::counter!(
            crate::rust::metrics_constants::RECOVERY_INTENTS_RECEIVED_METRIC,
            "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE,
            "outcome" => if kept { "kept" } else { "refused" }
        )
        .increment(1);
        Ok(kept)
    }

    async fn recovery_progress(
        &self,
    ) -> Result<
        Option<(
            models::rust::casper::protocol::casper_message::RecoveryState,
            crate::rust::recovery::RecoveryProgress,
        )>,
        CasperError,
    > {
        let (Some(identity), Some(state)) = (
            self.recovery_intent()?.and(self.validator_id.as_ref()),
            self.block_store.get_recovery_state()?,
        ) else {
            return Ok(None);
        };
        let snapshot = self.get_snapshot().await?;
        let progress = crate::rust::recovery::snapshot_progress(
            &snapshot,
            &identity.public_key.bytes,
            &state.recovery_id,
            &self.block_store,
            &self.runtime_manager,
        )
        .await?;
        Ok(Some((state, progress)))
    }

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
            &self.chain_parameters,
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

    fn chain_parameters(&self) -> &crate::rust::chain_parameters::ChainParameters {
        &self.chain_parameters
    }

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

    async fn list_pending_deploys(&self) -> Result<Vec<(Signed<DeployData>, bool)>, CasperError> {
        super::block_admission::admit_list_pending_deploys(self).await
    }

    fn evict_pending_deploy(
        &self,
        sig: &[u8],
        owner: Option<[u8; 32]>,
    ) -> Result<MempoolEviction, CasperError> {
        super::block_admission::evict_pending_deploy(self, sig, owner)
    }
}

impl MultiParentCasperImpl {
    /// Keeps `intent` when its validator signed it for this chain, is bonded
    /// at the last finalized block, and this node holds no block carrying
    /// the recovery it asks for.
    fn keep_recovery_intent(
        &self,
        intent: models::rust::casper::protocol::casper_message::RecoveryIntent,
    ) -> Result<bool, CasperError> {
        use crate::rust::recovery::LOG_TARGET;

        let validator = PrettyPrinter::build_string_bytes(&intent.validator);
        let recovery_id = PrettyPrinter::build_string_bytes(&intent.recovery_id);
        let refuse = |reason: &str| -> Result<bool, CasperError> {
            tracing::debug!(
                target: LOG_TARGET,
                %validator,
                %recovery_id,
                reason,
                "Refusing a recovery intent"
            );
            Ok(false)
        };
        let chain_id = super::snapshot::chain_id(self)?;
        if !crate::rust::recovery::signed_for(&intent, &chain_id) {
            return refuse("it is not signed for this chain by its validator");
        }
        let dag = self.block_dag_storage.get_representation()?;
        if dag
            .recovery_commitments
            .holds_recovery(&intent.validator, &intent.recovery_id)?
        {
            return refuse("this node holds its recovery");
        }
        // Bonded at the last finalized block, or in the bonds of the latest
        // block of some validator: a validator just activated holds stake
        // finality may need, so its intent cannot wait for finality.
        let lfb_hash = dag.last_finalized_block();
        let lfb = self.block_store.get(&lfb_hash)?.ok_or_else(|| {
            CasperError::BlockNotHeld(
                lfb_hash.clone(),
                shared::rust::store::key_value_store::MissingBlockContext::new(
                    "recovery intent bonds",
                ),
            )
        })?;
        let bonded = lfb
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == intent.validator)
            || dag
                .latest_messages()?
                .values()
                .any(|latest| latest.weight_map.contains_key(&intent.validator));
        if !bonded {
            return refuse("its validator is not bonded in this node's view");
        }
        let held = dag.recovery_records.intents()?.iter().any(|kept| {
            kept.validator == intent.validator && kept.recovery_id == intent.recovery_id
        });
        dag.recovery_records.put_intent(&intent)?;
        if held {
            tracing::debug!(
                target: LOG_TARGET,
                %validator,
                %recovery_id,
                "Keeping a recovery intent already held"
            );
        } else {
            tracing::info!(
                target: LOG_TARGET,
                %validator,
                %recovery_id,
                "Keeping a recovery intent: this node commits to it in its next block"
            );
        }
        Ok(true)
    }
}
