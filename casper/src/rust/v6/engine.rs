use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
use block_storage::rust::deploy::offer_rejection::OfferRejection;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, Bond, DeployData, ExecutionEntry, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;
use shared::rust::shared::f1r3fly_event::DeployAdmission;
use shared::rust::store::key_value_store::KvStoreError;

use super::backend::ExecutionBackend;
use super::block_record::BlockRecord;
use super::body::{Attestation, StateHash, V6Body, V6Records};
use super::conservation::{AuditSchedule, Conservation};
use super::core::{Action, CoreParams, EmittedBlock, ExecutorCore, InclusionCheck};
use super::evidence::{Evidence, EvidenceSink, MemoryEvidenceSink, Offence};
use super::executor::BlockExecutor;
use super::gate::GateInput;
use super::inclusion::{screen_offers, GateScreen, InclusionScreen};
use super::lag::{Lag, LagGate, Transition};
use super::linearizer::{Advance, Linearizer};
use super::price::{effective_price, FixedPriceHook, NodePriceConf, PriceHook};
use super::propose::{pack_records, select_envelopes, SelectionContext};
use super::record::{ExecutionRecord, PriorStatus, VoidReason};
use super::resource_policy::ShardResourcePolicy;
use super::store::{
    LmdbRecordStore, MemoryRecordStore, Opened, RecordSource, RecordStore, Retention,
};
use super::validators::{AttestedRootValidators, ValidatorSetSource};
use super::validity::{check_structure, Limits};
use crate::rust::blocks::proposer::propose_result::BlockCreatorResult;
use crate::rust::blocks::proposer::proposer::DeploySelection;
use crate::rust::casper::CasperSnapshot;
use crate::rust::errors::CasperError;
use crate::rust::finality::deploy_lifecycle::{ExecutionFact, ExecutionFacts};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;

pub struct V6Parts<R: ExecutionRecord> {
    pub backend: Arc<dyn ExecutionBackend<Record = R>>,
    pub validators: Arc<dyn ValidatorSetSource>,
    pub evidence: Arc<dyn EvidenceSink>,
    pub inclusion: Arc<dyn InclusionScreen>,
    pub store: Option<Box<dyn RecordStore<R>>>,
    pub limits: Limits,
    pub params: CoreParams,
    pub lag_threshold: u64,
    pub conservation: Option<Arc<Conservation>>,
}

pub struct V6Engine<R: ExecutionRecord = BlockRecord> {
    core: parking_lot::Mutex<ExecutorCore<R>>,
    linearizer: parking_lot::Mutex<Linearizer>,
    backend: Arc<dyn ExecutionBackend<Record = R>>,
    validators: Arc<dyn ValidatorSetSource>,
    evidence: Arc<dyn EvidenceSink>,
    inclusion: Arc<dyn InclusionScreen>,
    block_store: KeyValueBlockStore,
    dag_storage: BlockDagKeyValueStorage,
    deploy_storage: Arc<KeyValueDeployStorage>,
    limits: Limits,
    lag_gate: LagGate,
    price_hook: parking_lot::RwLock<Arc<dyn PriceHook>>,
    wake: tokio::sync::Notify,
    started: AtomicBool,
    held: parking_lot::Mutex<Option<BlockHash>>,
    catching_up: AtomicUsize,
    conservation: Option<Arc<Conservation>>,
}

pub struct CatchUp<'a>(&'a AtomicUsize);

impl Drop for CatchUp<'_> {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::SeqCst); }
}

pub(crate) struct CanonicalStore {
    pub(crate) store: LmdbRecordStore<BlockRecord>,
    pub(crate) opened: Opened,
    pub(crate) genesis: Option<BlockMessage>,
    pub(crate) genesis_hash: BlockHash,
}

pub(crate) fn open_canonical_store(
    approved: &BlockMessage,
    block_store: &KeyValueBlockStore,
    dag_storage: &BlockDagKeyValueStorage,
) -> Result<CanonicalStore, CasperError> {
    let missing = |detail: &str| CasperError::RuntimeError(format!("v6 restore: {detail}"));
    let genesis_hash = dag_storage
        .genesis_hash()?
        .or_else(|| {
            (approved.body.state.block_number == 0 && approved.header.parents_hash_list.is_empty())
                .then(|| approved.block_hash.clone())
        })
        .ok_or_else(|| missing("the chain's genesis identity is unavailable"))?;
    let genesis = if approved.block_hash == genesis_hash {
        Some(approved.clone())
    } else {
        block_store.get(&genesis_hash)?
    };
    if genesis.as_ref().is_some_and(|block| {
        block.body.state.block_number != 0 || !block.header.parents_hash_list.is_empty()
    }) {
        return Err(missing("the genesis identity names a non-genesis block"));
    }
    let db = dag_storage.v6_executor_state();
    let stored_anchor = LmdbRecordStore::<BlockRecord>::stored_anchor(db.as_ref())?;
    let genesis_root = genesis.as_ref().map(|block| block.body.state.post_state_hash.clone())
        .or_else(|| stored_anchor.filter(|(hash, _)| hash == &genesis_hash).map(|(_, root)| root))
        .ok_or_else(|| missing("canonical recovery requires the genesis body or an existing executor anchored at genesis"))?;
    let source: Arc<dyn RecordSource<BlockRecord>> = Arc::new(block_store.clone());
    let (store, opened) =
        LmdbRecordStore::<BlockRecord>::open(db, source, genesis_hash.clone(), genesis_root)?;
    Ok(CanonicalStore {
        store,
        opened,
        genesis,
        genesis_hash,
    })
}

pub(crate) fn unreadable_envelopes(block: &BlockMessage) -> Vec<Bytes> {
    block
        .body
        .deploys
        .iter()
        .filter(|d| GateInput::from_deploy(&d.deploy, Vec::new()).is_err())
        .map(|d| d.deploy.sig.clone())
        .collect()
}

impl V6Engine<BlockRecord> {
    pub fn report_context(
        &self,
        block: &BlockMessage,
    ) -> Result<Option<(BlockRecord, super::record::Prior)>, CasperError> {
        let core = self.core.lock();
        let Some(record) = core.record(&block.block_hash) else {
            return Ok(None);
        };
        let ids = block
            .body
            .deploys
            .iter()
            .map(|deploy| deploy.deploy.sig.clone())
            .collect::<Vec<_>>();
        let prior = core.canonical_prior(&block.block_hash, block.body.state.block_number, &ids)?;
        Ok(Some((record, prior)))
    }

    pub fn new(
        approved: &BlockMessage,
        runtime_manager: Arc<RuntimeManager>,
        block_store: KeyValueBlockStore,
        dag_storage: BlockDagKeyValueStorage,
        deploy_storage: Arc<KeyValueDeployStorage>,
        lag_threshold: u64,
        fallback_distance: usize,
        policy: ShardResourcePolicy,
        retained_records: usize,
        conservation_audit_interval: u64,
        deploy_lifespan: i64,
    ) -> Result<Arc<Self>, CasperError> {
        let CanonicalStore {
            store,
            opened,
            genesis,
            genesis_hash,
        } = open_canonical_store(approved, &block_store, &dag_storage)?;
        let db = dag_storage.v6_executor_state();
        match opened {
            Opened::Resumed => tracing::info!(
                target: "f1r3fly.v6",
                canonical = store.canonical_len(),
                "v6 executor resumes its stored canonical prefix"
            ),
            Opened::Fresh => {}
            Opened::ReplacedOtherAnchor => tracing::warn!(
                target: "f1r3fly.v6",
                anchor = %hex::encode(&genesis_hash),
                "v6 executor state belonged to another anchor; starting from this one"
            ),
            Opened::ReplacedOlderFormat => tracing::warn!(
                target: "f1r3fly.v6",
                "v6 executor state was in an older format; starting afresh"
            ),
        }
        let workers = std::thread::available_parallelism()
            .map(|cores| cores.get())
            .unwrap_or(1);
        let conservation = Conservation::open_with_genesis(
            AuditSchedule {
                interval: conservation_audit_interval,
            },
            genesis.as_ref(),
            db,
        )?;
        let backend = Arc::new(
            BlockExecutor::new(runtime_manager.clone(), workers)
                .with_conservation(conservation.clone()),
        );
        let parts = V6Parts {
            backend,
            validators: Arc::new(AttestedRootValidators::new(runtime_manager.clone())),
            evidence: Arc::new(MemoryEvidenceSink::new()),
            inclusion: Arc::new(GateScreen::new(runtime_manager)),
            store: Some(Box::new(store)),
            limits: policy.limits(),
            params: CoreParams {
                fallback_distance,
                retained_records,
                deploy_lifespan,
                ..CoreParams::default()
            },
            lag_threshold,
            conservation: Some(conservation),
        };
        Ok(Self::with_parts(
            approved,
            parts,
            block_store,
            dag_storage,
            deploy_storage,
        ))
    }

    pub async fn restore_approved(
        &self,
        approved: &BlockMessage,
        runtime_manager: &RuntimeManager,
    ) -> Result<(), CasperError> {
        let invalid = |detail: &str| CasperError::RuntimeError(format!("v6 restore: {detail}"));
        let checkpoint = if approved.body.state.block_number == 0 {
            Attestation {
                block_hash: approved.block_hash.clone(),
                root: approved.body.state.post_state_hash.clone(),
            }
        } else {
            let dag = self.dag_storage.get_representation()?;
            let (body, _) = self.check_block(approved, &dag)?.map_err(|e| invalid(&e))?;
            body.attestation
                .ok_or_else(|| invalid("the approved block has no attestation"))?
        };
        if approved.body.state.block_number > 0 {
            self.dag_storage
                .commit_order(approved.block_hash.clone(), |_, _| Ok(()))?;
        }
        if self.executed(&checkpoint.block_hash).is_none() {
            let anchor = self.core.lock().attestation();
            if !runtime_manager.has_root(&rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes_prost(&anchor.root))? {
                let genesis = self.load(&anchor.block_hash)?;
                if genesis.body.state.block_number != 0 || !genesis.header.parents_hash_list.is_empty() {
                    return Err(invalid("the retained canonical state is unavailable"));
                }
                let root = runtime_manager.replay_compute_state(
                    &genesis.body.state.pre_state_hash,
                    genesis.body.deploys.clone(),
                    genesis.body.system_deploys.clone(),
                    &rholang::rust::interpreter::system_processes::BlockData::from_block(&genesis),
                    None,
                    true,
                ).await?;
                if root != anchor.root {
                    return Err(invalid("genesis replay disagrees with the chain's genesis root"));
                }
            }
            let _catch_up = self.catch_up();
            while self.executed(&checkpoint.block_hash).is_none() {
                let progressed = self.tick().await.map_err(|error| {
                    invalid(&format!(
                        "the approved checkpoint cannot be recovered from the retained blocks: {error}"
                    ))
                })?;
                if !progressed {
                    return Err(invalid("retained blocks and execution records do not reach the approved checkpoint; restore from a peer with the required history"));
                }
            }
        }
        if self.executed(&checkpoint.block_hash).as_ref() != Some(&checkpoint.root) {
            return Err(invalid(
                "canonical execution disagrees with the approved attestation",
            ));
        }
        Ok(())
    }
}

impl<R: ExecutionRecord> V6Engine<R> {
    pub fn with_parts(
        genesis: &BlockMessage,
        parts: V6Parts<R>,
        block_store: KeyValueBlockStore,
        dag_storage: BlockDagKeyValueStorage,
        deploy_storage: Arc<KeyValueDeployStorage>,
    ) -> Arc<Self> {
        let V6Parts {
            backend,
            validators,
            evidence,
            inclusion,
            store,
            limits,
            params,
            lag_threshold,
            conservation,
        } = parts;
        let store = store.unwrap_or_else(|| {
            Box::new(MemoryRecordStore::new(
                genesis.block_hash.clone(),
                genesis.body.state.post_state_hash.clone(),
                Retention::default(),
            ))
        });
        Arc::new(V6Engine {
            core: parking_lot::Mutex::new(ExecutorCore::with_store(params, store)),
            linearizer: parking_lot::Mutex::new(Linearizer::new()),
            backend,
            validators,
            evidence,
            inclusion,
            block_store,
            dag_storage,
            deploy_storage,
            limits,
            lag_gate: LagGate::new(lag_threshold),
            price_hook: parking_lot::RwLock::new(Arc::new(
                FixedPriceHook::from_conf(&NodePriceConf::default())
                    .expect("the default price configuration is valid"),
            )),
            wake: tokio::sync::Notify::new(),
            started: AtomicBool::new(false),
            held: parking_lot::Mutex::new(None),
            catching_up: AtomicUsize::new(0),
            conservation,
        })
    }

    pub fn conservation(&self) -> Option<Arc<Conservation>> { self.conservation.clone() }

    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Err(error) = self.dag_storage.check_floor_order() {
            panic!("v6 floors: {error}");
        }
        if let Ok(dag) = self.dag_storage.get_representation() {
            let core = self.core.lock();
            if let Some(position) = core.position_of(&dag.last_finalized_block()) {
                core.register_unrun_after(position);
            }
        }
        match self.rebuild_tally() {
            Ok(counted) => tracing::info!(
                target: "f1r3fly.v6",
                counted,
                "v6 attestation tally rebuilt from the blocks above the LFB"
            ),
            Err(error) => tracing::warn!(
                target: "f1r3fly.v6",
                %error,
                "the v6 attestation tally could not be rebuilt; it fills from new blocks"
            ),
        }
        let engine = self.clone();
        tokio::spawn(async move {
            loop {
                engine.retry_deferred_inclusion_checks();
                loop {
                    match engine.tick().await {
                        Ok(true) => continue,
                        Ok(false) => break,
                        Err(error) => {
                            tracing::warn!(target: "f1r3fly.v6", %error, "v6 executor step failed");
                            break;
                        }
                    }
                }
                engine.wake.notified().await;
            }
        });
    }

    pub fn retry_deferred_inclusion_checks(&self) {
        let dropped = self.core.lock().retry_deferred_inclusion_checks();
        for check in dropped {
            tracing::debug!(
                target: "f1r3fly.v6",
                block = %hex::encode(&check.block),
                deferrals = check.deferrals,
                "v6 inclusion check dropped: the block never reached the block store"
            );
        }
    }

    pub fn set_price_hook(&self, hook: Arc<dyn PriceHook>) { *self.price_hook.write() = hook; }

    pub fn wake(&self) { self.wake.notify_one(); }

    pub fn attestation(&self) -> Attestation { self.core.lock().attestation() }

    pub fn executed(&self, block: &BlockHash) -> Option<Bytes> { self.core.lock().executed(block) }

    pub fn record(&self, block: &BlockHash) -> Option<R> { self.core.lock().record(block) }

    pub fn evidence(&self) -> Vec<Evidence> {
        self.report_evidence();
        self.evidence.evidence()
    }

    fn report_evidence(&self) {
        let found = self.core.lock().take_evidence();
        for evidence in found {
            self.evidence.report(evidence);
        }
    }

    pub fn record_rejection(
        &self,
        deploy_sig: &[u8],
        pre_state_root: &StateHash,
        block_number: i64,
        reason: &str,
    ) -> Result<bool, CasperError> {
        Ok(self.deploy_storage.record_rejection(OfferRejection {
            deploy_id: deploy_sig.to_vec(),
            pre_state_root: Some(pre_state_root.to_vec()),
            block_number,
            reason: reason.to_string(),
        })?)
    }

    pub fn execution_entry(&self, block: &BlockHash) -> ExecutionEntry {
        self.core.lock().execution_entry(block)
    }

    pub fn canonical_len(&self) -> usize { self.core.lock().canonical_len() }

    pub fn execution_fact(&self, envelope: &[u8], basis: &BlockHash) -> ExecutionFact {
        self.core.lock().execution_fact(envelope, basis)
    }

    pub fn resident(&self) -> usize { self.core.lock().resident() }

    pub fn lag_gate_engaged(&self) -> bool { self.lag_gate.engaged() }

    fn admits_envelopes(
        &self,
        snapshot: &CasperSnapshot,
        attestation: &Attestation,
    ) -> Result<bool, CasperError> {
        let lfb = self
            .dag_storage
            .order_floor()
            .unwrap_or_else(|_| snapshot.dag.last_finalized_block());
        let lag = Lag::measure(
            snapshot.dag.block_number(&lfb)?,
            snapshot.dag.block_number(&attestation.block_hash)?,
        );
        let lfb_number = snapshot.dag.block_number(&lfb)?;
        let state_number = snapshot
            .dag
            .block_number(&snapshot.dag.last_finalized_block())?;
        if let (Some(order), Some(state)) = (lfb_number, state_number) {
            let unattested = order - state;
            let max_unattested = self.core.lock().params().max_unattested;
            if unattested > max_unattested {
                tracing::info!(
                    target: "f1r3fly.v6",
                    unattested,
                    max_unattested,
                    "the LFB lags the order floor past max_unattested; proposing without envelopes"
                );
                return Ok(false);
            }
        }
        if let Some(lfb_number) = lfb_number {
            let floor_distance = snapshot.max_block_num - lfb_number;
            if crate::rust::util::rholang::interpreter_util::floor_pacing_engaged(
                floor_distance,
                snapshot
                    .on_chain_state
                    .shard_conf
                    .proposal_pacing_floor_distance,
            ) {
                metrics::counter!(
                    crate::rust::metrics_constants::FLOOR_PACING_ENGAGED_METRIC,
                    "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
                )
                .increment(1);
                tracing::info!(
                    target: "f1r3fly.v6",
                    floor_distance,
                    "finality lags the newest block past the pacing threshold; proposing without envelopes"
                );
                return Ok(false);
            }
        }
        let (admits, transition) = self.lag_gate.admits(lag);
        let threshold = self.lag_gate.threshold();
        match (lag, transition) {
            (Lag::Unknown, _) => tracing::warn!(
                target: "f1r3fly.v6",
                lfb = %hex::encode(&lfb),
                executed = %hex::encode(&attestation.block_hash),
                "execution lag is unknown; this proposal carries no envelopes"
            ),
            (Lag::Blocks(blocks), Transition::Engaged) => tracing::warn!(
                target: "f1r3fly.v6",
                lag = blocks,
                threshold,
                "execution-lag gate engaged: proposals carry no envelopes until execution catches up"
            ),
            (Lag::Blocks(blocks), Transition::Released) => tracing::info!(
                target: "f1r3fly.v6",
                lag = blocks,
                threshold,
                "execution-lag gate released: proposals carry envelopes again"
            ),
            _ => {}
        }
        Ok(admits)
    }

    pub fn check_block(
        &self,
        block: &BlockMessage,
        dag: &KeyValueDagRepresentation,
    ) -> Result<Result<(V6Body, Vec<R>), String>, CasperError> {
        let storage_error = std::cell::RefCell::new(None);
        let result =
            check_structure::<R>(block, &self.limits, &|hash| match dag.block_number(hash) {
                Ok(number) => number,
                Err(error) => {
                    *storage_error.borrow_mut() = Some(error);
                    None
                }
            });
        if let Some(error) = storage_error.into_inner() {
            return Err(error.into());
        }
        Ok(result)
    }

    pub fn observe_block(&self, block: &BlockMessage, body: &V6Body) {
        if let Some(attestation) = &body.attestation {
            self.core
                .lock()
                .count(&block.sender, block.seq_num, attestation);
            self.core.lock().observe_attestation(
                &block.block_hash,
                &block.sender,
                attestation,
                !block.body.deploys.is_empty(),
            );
        }
        self.report_evidence();
    }

    async fn check_inclusion(
        &self,
        check: InclusionCheck,
        block: BlockMessage,
    ) -> Result<(), CasperError> {
        let started = std::time::Instant::now();
        let screened = self
            .inclusion
            .refused(&check.root, block.header.timestamp, &block.body.deploys)
            .await;
        let mut refused = match screened {
            Ok(refused) => refused,
            Err(error) => {
                tracing::warn!(
                    target: "f1r3fly.v6",
                    block = %hex::encode(&check.block),
                    %error,
                    "v6 inclusion check could not run; the block is not checked"
                );
                return Ok(());
            }
        };
        {
            let core = self.core.lock();
            for processed in &block.body.deploys {
                let sig = &processed.deploy.sig;
                if refused.iter().any(|(id, _)| id == sig) {
                    continue;
                }
                let cause = match core.prior_at(sig, &check.attested) {
                    Some(PriorStatus::Included) => {
                        "a canonical record at or below the attested position ran the deployment"
                    }
                    Some(PriorStatus::Discarded) => "a void block discarded the deployment",
                    None => continue,
                };
                refused.push((sig.clone(), cause.to_string()));
            }
        }
        tracing::debug!(
            target: "f1r3fly.v6",
            block = %hex::encode(&check.block),
            envelopes = block.body.deploys.len(),
            refused = refused.len(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "v6 inclusion check"
        );
        for (envelope_id, cause) in refused {
            self.evidence.report(Evidence {
                offender: check.sender.clone(),
                citer: check.block.clone(),
                target: check.attested.clone(),
                offence: Offence::InclusionViolation { envelope_id, cause },
            });
        }
        Ok(())
    }

    pub fn void_count(&self, proposer: &Bytes, reason: VoidReason) -> u64 {
        self.core.lock().void_count(proposer, reason)
    }

    fn release_voided(&self, target: &BlockHash, reason: VoidReason) -> Result<(), CasperError> {
        let block = self.load(target)?;
        let dropped = |deploy: &Signed<DeployData>| match reason {
            VoidReason::CloseFailed => true,
            VoidReason::UnreadableTerms => GateInput::from_deploy(deploy, Vec::new()).is_err(),
            VoidReason::SlashRecords => false,
        };
        let (dropped, kept): (Vec<_>, Vec<_>) = block
            .body
            .deploys
            .iter()
            .map(|processed| processed.deploy.clone())
            .partition(|deploy| dropped(deploy));
        for deploy in &dropped {
            self.deploy_storage.record_rejection(OfferRejection {
                deploy_id: deploy.sig.to_vec(),
                pre_state_root: None,
                block_number: block.body.state.block_number,
                reason: format!("void block, reason ({})", reason.label()),
            })?;
        }
        if !kept.is_empty() {
            self.deploy_storage.add(kept)?;
        }
        tracing::info!(
            target: "f1r3fly.v6",
            block = %hex::encode(target),
            reason = reason.label(),
            dropped = dropped.len(),
            "a canonical record voids the block"
        );
        Ok(())
    }

    fn load(&self, hash: &BlockHash) -> Result<BlockMessage, CasperError> {
        self.block_store
            .get(hash)?
            .ok_or_else(|| CasperError::KvStoreError(KvStoreError::KeyNotFound(hex::encode(hash))))
    }

    pub fn rebuild_tally(&self) -> Result<usize, CasperError> {
        let dag = self.dag_storage.get_representation()?;
        let lfb_height = dag.block_number(&dag.last_finalized_block())?.unwrap_or(0);
        let mut counted = 0;
        let mut after = None;
        loop {
            let page = dag.scan_height_range(
                lfb_height.saturating_add(1),
                dag.get_max_height(),
                false,
                after.as_deref(),
                1024,
            )?;
            for hash in page.rows {
                let Some(block) = self.block_store.get(&hash)? else {
                    continue;
                };
                let Some(attestation) =
                    block.body.v6.as_ref().and_then(|v6| v6.attestation.clone())
                else {
                    continue;
                };
                self.core
                    .lock()
                    .count(&block.sender, block.seq_num, &attestation);
                counted += 1;
            }
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        Ok(counted)
    }

    pub async fn state_floor(&self) -> Result<Option<BlockHash>, CasperError> {
        let dag = self.dag_storage.get_representation()?;
        let lfb = dag.last_finalized_block();
        let order = self.dag_storage.order_floor()?;
        let Some(lfb_root) = self.core.lock().executed(&lfb) else {
            return Ok(None);
        };
        let lfb_height = dag.block_number(&lfb)?.unwrap_or(0);
        let attestation = Attestation {
            block_hash: lfb.clone(),
            root: lfb_root,
        };
        let bonds: Vec<(Bytes, shared::rust::token_amount::TokenAmount)> = self
            .validators
            .bonds(&attestation, lfb_height)
            .await?
            .into_iter()
            .map(|bond| (bond.validator, bond.stake))
            .collect();
        let core = self.core.lock();
        let Some(attested) = core.attested_position(&bonds) else {
            return Ok(None);
        };
        let mut cursor = Some(order);
        while let Some(block) = cursor {
            if block == lfb || dag.block_number(&block)?.is_none_or(|n| n <= lfb_height) {
                return Ok(None);
            }
            if core
                .position_of(&block)
                .is_some_and(|position| position <= attested)
            {
                return Ok(Some(block));
            }
            cursor = dag.main_parent(&block)?;
        }
        Ok(None)
    }

    pub fn catch_up(&self) -> CatchUp<'_> {
        self.catching_up.fetch_add(1, Ordering::SeqCst);
        CatchUp(&self.catching_up)
    }

    pub fn linearize(&self) -> Result<bool, CasperError> {
        let dag = self.dag_storage.get_representation()?;
        let lfb = self.dag_storage.order_floor()?;
        let (advance, started) = {
            let core = self.core.lock();
            let mut linearizer = self.linearizer.lock();
            let emitted = |block: &BlockHash| core.is_emitted(block);
            let started = std::time::Instant::now();
            (linearizer.advance(&dag, &lfb, &emitted)?, started)
        };
        let holding = matches!(advance, Advance::Hold { .. });
        let mut progressed = false;
        match advance {
            Advance::Emitted(blocks) => {
                let mut n = 0usize;
                let mut emitted = Vec::with_capacity(blocks.len());
                let mut failure = None;
                for hash in blocks {
                    let block = match self.load(&hash) {
                        Ok(block) => block,
                        Err(error) => {
                            failure = Some(error);
                            break;
                        }
                    };
                    n += block.body.deploys.len();
                    let records = block
                        .body
                        .v6
                        .as_ref()
                        .and_then(|b| b.decode_records::<R>().ok())
                        .unwrap_or_default();
                    self.core.lock().emit(EmittedBlock {
                        hash: hash.clone(),
                        sender: block.sender.clone(),
                        block_number: block.body.state.block_number,
                        unreadable: unreadable_envelopes(&block),
                        envelope_ids: block
                            .body
                            .deploys
                            .iter()
                            .map(|d| d.deploy.sig.clone())
                            .collect(),
                        records,
                    });
                    emitted.push(hash);
                    progressed = true;
                }
                if !emitted.is_empty() {
                    let elapsed = started.elapsed().as_secs_f64();
                    let partial = failure.is_some();
                    let catch_up = self.catching_up.load(Ordering::SeqCst) > 0;
                    if !partial && !catch_up {
                        metrics::histogram!(
                            crate::rust::metrics_constants::V7_LINEARIZER_ADVANCE_TIME_METRIC,
                            "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
                        )
                        .record(elapsed);
                    }
                    tracing::info!(
                        target: "f1r3fly.v6",
                        n,
                        elapsed_seconds = elapsed,
                        partial,
                        catch_up,
                        blocks = %emitted.iter().map(hex::encode).collect::<Vec<_>>().join(","),
                        "linearized blocks"
                    );
                }
                if let Some(error) = failure {
                    return Err(error);
                }
            }
            Advance::Hold { previous, proposed } => {
                let mut held = self.held.lock();
                if held.as_ref() != Some(&proposed) {
                    metrics::counter!(
                        crate::rust::metrics_constants::V7_LINEARIZER_ALIN_HOLDS_METRIC,
                        "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
                    )
                    .increment(1);
                    tracing::error!(
                        target: "f1r3fly.v6",
                        previous = %hex::encode(&previous),
                        proposed = %hex::encode(&proposed),
                        "A-LIN violation: the new LFB is not on the main chain of the previous LFB; holding the linearizer"
                    );
                    *held = Some(proposed);
                }
            }
            Advance::Unchanged => {}
        }
        if !holding {
            *self.held.lock() = None;
        }
        Ok(progressed)
    }

    pub async fn tick(&self) -> Result<bool, CasperError> {
        let mut progressed = self.linearize()?;
        let (action, fixed_before) = {
            let mut core = self.core.lock();
            let before = core.canonical_len();
            (core.next_action(), before)
        };
        if self.core.lock().canonical_len() != fixed_before {
            progressed = true;
        }
        match action {
            Action::Idle => {}
            Action::Replay {
                target,
                citer,
                record,
            } => {
                let block = self.load(&target)?;
                let prior = self.core.lock().prior(&target);
                let result = self
                    .backend
                    .replay_after(&record, &block, &prior)
                    .await
                    .map_err(|e| e.to_string());
                if let Err(error) = &result {
                    tracing::warn!(
                        target: "f1r3fly.v6",
                        block = %hex::encode(&target),
                        citer = %hex::encode(&citer),
                        %error,
                        "v6 record replay failed"
                    );
                }
                self.core
                    .lock()
                    .apply_replay(&target, &citer, &record, result);
                progressed = true;
            }
            Action::Execute { target, pre_root } => {
                let block = self.load(&target)?;
                let prior = self.core.lock().prior(&target);
                let record = self
                    .backend
                    .execute_after(&pre_root, &block, &prior)
                    .await?;
                self.core.lock().apply_execute(record);
                progressed = true;
            }
        }
        let voided = self.core.lock().take_voided();
        for (target, reason) in voided {
            self.release_voided(&target, reason)?;
        }
        let check = self.core.lock().next_inclusion_check();
        if let Some(check) = check {
            match self.block_store.get(&check.block)? {
                Some(block) => {
                    self.check_inclusion(check, block).await?;
                    progressed = true;
                }
                None => self.core.lock().defer_inclusion_check(check),
            }
        }
        self.report_evidence();
        if let Some(error) = self.core.lock().take_store_error() {
            return Err(CasperError::RuntimeError(format!(
                "the v6 executor could not persist a fixed record: {error}"
            )));
        }
        Ok(progressed)
    }

    pub async fn create_block(
        &self,
        snapshot: &CasperSnapshot,
        validator: &ValidatorIdentity,
        selection: DeploySelection,
    ) -> Result<BlockCreatorResult, CasperError> {
        let conf = &snapshot.on_chain_state.shard_conf;
        let self_key: Bytes = validator.public_key.bytes.clone();
        let next_block_number = snapshot.max_block_num + 1;
        let seq_num = snapshot
            .max_seq_nums
            .get(&self_key)
            .map(|s| *s as i32 + 1)
            .unwrap_or(1);
        let mut now_millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if let Some(max_parent) = snapshot.parents.iter().map(|p| p.header.timestamp).max() {
            now_millis = now_millis.max(max_parent);
        }

        let (attestation, records) = {
            let core = self.core.lock();
            (
                core.attestation(),
                core.records_to_cite(&self_key, self.limits.max_records),
            )
        };
        let mut earlier_records = Vec::with_capacity(records.len());
        for record in records {
            if snapshot
                .dag
                .block_number(record.target())?
                .is_some_and(|number| number < next_block_number)
            {
                earlier_records.push(record);
            }
        }
        let records = pack_records(earlier_records, &self.limits);

        let (envelopes, admission): (Vec<ProcessedDeploy>, Option<DeployAdmission>) =
            if self.admits_envelopes(snapshot, &attestation)? {
                let pool = self.deploy_storage.read_all()?;
                let in_scope = |sig: &Bytes| snapshot.deploys_in_scope.contains(sig);
                let selection = select_envelopes(pool, &SelectionContext {
                    next_block_number,
                    deploy_lifespan: conf.deploy_lifespan,
                    now_millis,
                    shard_id: &conf.shard_name,
                    min_phlo_price: effective_price(
                        &**self.price_hook.read(),
                        conf.min_phlo_price.clone(),
                    ),
                    in_scope: &in_scope,
                    limits: &self.limits,
                });
                let lfb_number = snapshot
                    .dag
                    .block_number(&snapshot.last_finalized_block)?
                    .ok_or_else(|| {
                        CasperError::RuntimeError(
                            "the snapshot's last finalized block is not in its DAG".to_string(),
                        )
                    })?;
                let admission = DeployAdmission {
                    cap: if selection.limited {
                        selection.envelopes.len()
                    } else {
                        self.limits.max_envelopes
                    },
                    cap_hit: selection.limited,
                    byte_cap_hit: false,
                    cap_source: "normal".to_string(),
                    backpressure: false,
                    finality_lag: snapshot.max_block_num - lfb_number,
                };
                (
                    selection
                        .envelopes
                        .into_iter()
                        .map(ProcessedDeploy::empty)
                        .collect(),
                    Some(admission),
                )
            } else {
                (Vec::new(), None)
            };
        let envelopes = screen_offers(
            &*self.inclusion,
            &self.deploy_storage,
            envelopes,
            &attestation.root,
            next_block_number,
            now_millis,
        )
        .await?;
        if envelopes.is_empty() && records.is_empty() && !selection.allows_empty() {
            return Ok(BlockCreatorResult::NoNewDeploys);
        }

        let bonds = match self.validators.bonds(&attestation, next_block_number).await {
            Ok(bonds) => bonds,
            Err(_) => {
                let mut bonds: Vec<Bond> = snapshot
                    .on_chain_state
                    .bonds_map
                    .iter()
                    .map(|(validator, stake)| {
                        Ok(Bond {
                            validator: validator.clone(),
                            stake: shared::rust::token_amount::TokenAmount::new(stake.clone())
                                .map_err(CasperError::RuntimeError)?,
                        })
                    })
                    .collect::<Result<_, CasperError>>()?;
                bonds.sort_by(|a, b| a.validator.cmp(&b.validator));
                bonds
            }
        };

        let extension = V6Body::with_records(attestation.clone(), &records);
        let body = Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: attestation.root.clone(),
                bonds,
                block_number: next_block_number,
            },
            deploys: envelopes,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: snapshot
                .parents
                .first()
                .map(|p| p.block_hash.clone())
                .unwrap_or_default(),
            v6: Some(extension),
        };
        let header = Header {
            parents_hash_list: snapshot
                .parents
                .iter()
                .map(|p| p.block_hash.clone())
                .collect(),
            timestamp: now_millis,
            version: conf.casper_version,
            extra_bytes: Bytes::new(),
            chain_id: snapshot.chain_id.clone(),
        };
        let unsigned = proto_util::unsigned_block_proto(
            body,
            header,
            snapshot.justifications.iter().cloned().collect(),
            conf.shard_name.clone(),
            Some(seq_num),
        );
        let block = validator.sign_block(&unsigned);
        self.core.lock().mark_cited(&records);
        self.core.lock().count(&self_key, seq_num, &attestation);
        Ok(BlockCreatorResult::Created(
            block,
            Bytes::new(),
            attestation.root,
            admission,
        ))
    }
}

impl<R: ExecutionRecord> ExecutionFacts for V6Engine<R> {
    fn fact(&self, sig: &[u8], basis: &BlockHash) -> ExecutionFact {
        self.execution_fact(sig, basis)
    }
}
