use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3, B9): the
// engine's pool, statuses and rejections are keyed by the v6.1 envelope's DeployIdV6, a body
// entry is an ordered offered entry, and the branch's envelope rejection log replaces Greg's
// offer rejection log. The replaced lines were:
// use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
// use block_storage::rust::deploy::offer_rejection::OfferRejection;
// use crypto::rust::signatures::signed::Signed;
// use models::rust::casper::protocol::casper_message::{
//     BlockMessage, Body, Bond, DeployData, F1r3flyState, Header, ProcessedDeploy,
// };
use block_storage::rust::deploy::key_value_deploy_storage::{
    EnvelopeRejection, KeyValueDeployStorage, PendingDeployCandidate,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, Bond, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeFormat};
use models::rust::deploy_id::DeployIdV6;
use prost::bytes::Bytes;
// Added by the ca-canary merge of 2026-11-28 (D.1, scope D): the reporting logger of a block
// report.
use rholang::rust::interpreter::rho_runtime::RhoSpaceLogger;
use shared::rust::store::key_value_store::KvStoreError;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): the
// Replay arm reads the kind of a replay failure. It was:
// use super::backend::ExecutionBackend;
use super::backend::{ExecutionBackend, ReplayFailureV6};
use super::block_record::BlockRecord;
use super::body::{Attestation, StateHash, V6Body, V6Records};
use super::conservation::{AuditSchedule, Conservation};
use super::core::{Action, CoreParams, EmittedBlock, ExecutorCore, InclusionCheck};
use super::evidence::{Evidence, EvidenceSink, MemoryEvidenceSink, Offence};
// Changed by the ca-canary merge of 2026-11-28 (D.1, scope D): the replayed runs of a block report.
// It was `use super::executor::{body_envelopes, BlockExecutor};`.
use super::executor::{body_envelopes, BlockExecutor, ReportedRuns};
use super::gate::GateInput;
use super::inclusion::{screen_offers, GateScreen, InclusionScreen};
use super::lag::{Lag, LagGate, Transition};
use super::linearizer::{Advance, Linearizer};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5).
use super::meter::{MeterPolicy, MeterSource};
use super::price::{effective_price, FixedPriceHook, NodePriceConf, PriceHook};
use super::propose::{pack_records, select_envelopes, SelectionContext};
use super::record::{ExecutionRecord, PriorStatus, VoidReason};
use super::resource_policy::ShardResourcePolicy;
use super::run::{body_deploy_ids, body_envelope, envelope_deploy_id};
use super::store::{
    LmdbRecordStore, MemoryRecordStore, Opened, RecordSource, RecordStore, Retention,
};
use super::validators::{AttestedRootValidators, ValidatorSetSource};
use super::validity::{check_structure, Limits};
use crate::rust::blocks::proposer::propose_result::BlockCreatorResult;
use crate::rust::blocks::proposer::proposer::DeploySelection;
use crate::rust::casper::CasperSnapshot;
use crate::rust::errors::CasperError;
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
    conservation: Option<Arc<Conservation>>,
}

impl V6Engine<BlockRecord> {
    pub fn new(
        genesis: &BlockMessage,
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
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the branch meter
        // policy of the shard. Without it, the executor and the screen read it at their first
        // root.
        meter: Option<Arc<MeterPolicy>>,
    ) -> Result<Arc<Self>, CasperError> {
        let source: Arc<dyn RecordSource<BlockRecord>> = Arc::new(block_store.clone());
        let (store, opened) = LmdbRecordStore::<BlockRecord>::open(
            dag_storage.v6_executor_state(),
            source,
            genesis.block_hash.clone(),
            genesis.body.state.post_state_hash.clone(),
        )?;
        match opened {
            Opened::Resumed => tracing::info!(
                target: "f1r3fly.v6",
                canonical = store.canonical_len(),
                "v6 executor resumes its stored canonical prefix"
            ),
            Opened::Fresh => {}
            Opened::ReplacedOtherAnchor => tracing::warn!(
                target: "f1r3fly.v6",
                anchor = %hex::encode(&genesis.block_hash),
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
        let conservation = Conservation::open(
            AuditSchedule {
                interval: conservation_audit_interval,
            },
            genesis,
            dag_storage.v6_executor_state(),
        )?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the executor and
        // the inclusion screen share one meter source, so that they classify with one policy. The
        // lines were `.with_conservation(conservation.clone()),` and
        // `inclusion: Arc::new(GateScreen::new(runtime_manager)),`.
        let meter = match meter {
            Some(policy) => MeterSource::given(policy),
            None => MeterSource::default(),
        };
        let backend = Arc::new(
            BlockExecutor::new(runtime_manager.clone(), workers)
                .with_conservation(conservation.clone())
                .with_meter_source(meter.clone()),
        );
        let parts = V6Parts {
            backend,
            validators: Arc::new(AttestedRootValidators::new(runtime_manager.clone())),
            evidence: Arc::new(MemoryEvidenceSink::new()),
            inclusion: Arc::new(GateScreen::new(runtime_manager).with_meter_source(meter)),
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
            genesis,
            parts,
            block_store,
            dag_storage,
            deploy_storage,
        ))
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

    pub fn set_price_hook(&self, hook: Arc<dyn PriceHook>) { *self.price_hook.write() = hook; }

    pub fn wake(&self) { self.wake.notify_one(); }

    pub fn attestation(&self) -> Attestation { self.core.lock().attestation() }

    pub fn executed(&self, block: &BlockHash) -> Option<Bytes> { self.core.lock().executed(block) }

    pub fn record(&self, block: &BlockHash) -> Option<R> { self.core.lock().record(block) }

    // Added by the ca-canary merge of 2026-11-30 (D2; arbitration verdict of 2026-11-30, change 1):
    // read-only accessors for the status rule of the deploy register.
    pub fn first_status(&self, envelope: &[u8]) -> Option<super::record::PriorEntry> {
        self.core.lock().first_status(envelope)
    }

    pub fn position_of(&self, block: &BlockHash) -> Option<usize> {
        self.core.lock().position_of(block)
    }

    pub fn anchor(&self) -> Option<BlockHash> { self.core.lock().anchor() }

    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 4,
    // steps 2-4; review decision F2): the record of `block` and the replay of its runs for a block
    // report. A record exists once a later block cites the block and the core fixes the record
    // (store.rs:405-415, :491-520), so the report of a block without a record fails.
    pub async fn report_runs(
        &self,
        block: &BlockMessage,
        loggers: Vec<Option<RhoSpaceLogger>>,
    ) -> Result<(R, Option<ReportedRuns>), CasperError> {
        let record = self.record(&block.block_hash).ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "block {} is not executed on this node, or its record is not retained",
                hex::encode(&block.block_hash)
            ))
        })?;
        let prior = self.core.lock().prior(&block.block_hash);
        let runs = self
            .backend
            .report_runs(&record, block, &prior, loggers)
            .await?;
        Ok((record, runs))
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the check of
    // the replayed close of a block report against its record.
    pub async fn report_close(
        &self,
        record: &R,
        runs: ReportedRuns,
        replayed_close: Result<StateHash, CasperError>,
    ) -> Result<StateHash, CasperError> {
        self.backend
            .report_close(record, runs, replayed_close)
            .await
    }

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

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9): a rejection is keyed by
    // the envelope's DeployIdV6 and goes to the branch's envelope rejection log, which also
    // removes the envelope from the pool. The replaced lines were `deploy_sig: &[u8],`,
    // `Ok(self.deploy_storage.record_rejection(OfferRejection {` and
    // `deploy_id: deploy_sig.to_vec(),`.
    pub fn record_rejection(
        &self,
        deploy_id: &DeployIdV6,
        pre_state_root: &StateHash,
        block_number: i64,
        reason: &str,
    ) -> Result<bool, CasperError> {
        Ok(self.deploy_storage.quarantine_envelope(EnvelopeRejection {
            deploy_id: *deploy_id,
            pre_state_root: Some(pre_state_root.to_vec()),
            block_number,
            reason: reason.to_string(),
        })?)
    }

    pub fn canonical_len(&self) -> usize { self.core.lock().canonical_len() }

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

    async fn check_inclusion(&self, check: InclusionCheck) -> Result<(), CasperError> {
        let block = self.load(&check.block)?;
        let started = std::time::Instant::now();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): the
        // screen reads the v6.1 envelopes of the body. A body without them fails validity, so the
        // block is not checked here. The replaced line was
        // `.refused(&check.root, block.header.timestamp, &block.body.deploys)`.
        let envelopes = match body_envelopes(&block) {
            Ok(envelopes) => envelopes,
            Err(error) => {
                tracing::warn!(
                    target: "f1r3fly.v6",
                    block = %hex::encode(&check.block),
                    %error,
                    "v6 inclusion check could not read the body; the block is not checked"
                );
                return Ok(());
            }
        };
        let screened = self
            .inclusion
            .refused(&check.root, block.header.timestamp, &envelopes)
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
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines
            // were `for processed in &block.body.deploys {`, `let sig = &processed.deploy.sig;`,
            // `if refused.iter().any(|(id, _)| id == sig) {`,
            // `let cause = match core.prior_at(sig, &check.attested) {` and
            // `refused.push((sig.clone(), cause.to_string()));`.
            for deploy_id in body_deploy_ids(&block.body.deploys) {
                if refused.iter().any(|(id, _)| *id == deploy_id) {
                    continue;
                }
                let cause = match core.prior_at(deploy_id.as_ref(), &check.attested) {
                    Some(PriorStatus::Included) => {
                        "a canonical record at or below the attested position ran the deployment"
                    }
                    Some(PriorStatus::Discarded) => "a void block discarded the deployment",
                    None => continue,
                };
                refused.push((deploy_id, cause.to_string()));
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
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9): a void block releases
        // its v6.1 envelopes. A dropped envelope goes to the envelope rejection log by its
        // DeployIdV6, and a kept one returns to the pool. The replaced lines were:
        // let dropped = |deploy: &Signed<DeployData>| match reason {
        //     VoidReason::CloseFailed => true,
        //     VoidReason::UnreadableTerms => GateInput::from_deploy(deploy, Vec::new()).is_err(),
        //     VoidReason::SlashRecords => false,
        // };
        // let (dropped, kept): (Vec<_>, Vec<_>) = block
        //     .body
        //     .deploys
        //     .iter()
        //     .map(|processed| processed.deploy.clone())
        //     .partition(|deploy| dropped(deploy));
        // for deploy in &dropped {
        //     self.deploy_storage.record_rejection(OfferRejection {
        //         deploy_id: deploy.sig.to_vec(),
        //         pre_state_root: None,
        //         block_number: block.body.state.block_number,
        //         reason: format!("void block, reason ({})", reason.label()),
        //     })?;
        // }
        // if !kept.is_empty() {
        //     self.deploy_storage.add(kept)?;
        // }
        let dropped = |envelope: &DeployEnvelope| match reason {
            VoidReason::CloseFailed => true,
            VoidReason::UnreadableTerms => GateInput::from_envelope(envelope, Vec::new()).is_err(),
            VoidReason::SlashRecords => false,
        };
        let (dropped, kept): (Vec<DeployEnvelope>, Vec<DeployEnvelope>) = block
            .body
            .deploys
            .iter()
            .filter_map(|deploy| body_envelope(deploy).ok())
            .cloned()
            .partition(|envelope| dropped(envelope));
        for envelope in &dropped {
            let Ok(deploy_id) = envelope_deploy_id(envelope) else {
                continue;
            };
            self.deploy_storage.quarantine_envelope(EnvelopeRejection {
                deploy_id,
                pre_state_root: None,
                block_number: block.body.state.block_number,
                reason: format!("void block, reason ({})", reason.label()),
            })?;
        }
        if !kept.is_empty() {
            self.deploy_storage.add_envelopes(&kept)?;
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

    pub async fn tick(&self) -> Result<bool, CasperError> {
        let dag = self.dag_storage.get_representation()?;
        let lfb = self.dag_storage.order_floor()?;
        let advance = {
            let core = self.core.lock();
            let emitted = |block: &BlockHash| core.is_emitted(block);
            self.linearizer.lock().advance(&dag, &lfb, &emitted)?
        };
        let holding = matches!(advance, Advance::Hold { .. });
        let mut progressed = false;
        match advance {
            Advance::Emitted(blocks) => {
                for hash in blocks {
                    let block = self.load(&hash)?;
                    let records = block
                        .body
                        .v6
                        .as_ref()
                        .and_then(|b| b.decode_records::<R>().ok())
                        .unwrap_or_default();
                    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): an emitted
                    // block names its envelopes by DeployIdV6, and an envelope whose gate input
                    // cannot be built is unreadable. The replaced lines were:
                    //     unreadable: block
                    //         .body
                    //         .deploys
                    //         .iter()
                    //         .filter(|d| GateInput::from_deploy(&d.deploy, Vec::new()).is_err())
                    //         .map(|d| d.deploy.sig.clone())
                    //         .collect(),
                    //     envelope_ids: block
                    //         .body
                    //         .deploys
                    //         .iter()
                    //         .map(|d| d.deploy.sig.clone())
                    //         .collect(),
                    let unreadable = block
                        .body
                        .deploys
                        .iter()
                        .filter_map(|deploy| body_envelope(deploy).ok())
                        .filter(|envelope| GateInput::from_envelope(envelope, Vec::new()).is_err())
                        .filter_map(|envelope| envelope_deploy_id(envelope).ok())
                        .collect();
                    self.core.lock().emit(EmittedBlock {
                        hash,
                        sender: block.sender.clone(),
                        block_number: block.body.state.block_number,
                        unreadable,
                        envelope_ids: body_deploy_ids(&block.body.deploys),
                        records,
                    });
                    progressed = true;
                }
            }
            Advance::Hold { previous, proposed } => {
                let mut held = self.held.lock();
                if held.as_ref() != Some(&proposed) {
                    metrics::counter!(
                        crate::rust::metrics_constants::V6_LINEARIZER_ALIN_HOLDS_METRIC,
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
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2
                // finding 1): a fault states an absence on this node, so the step returns it
                // and the wake loop retries without evidence; a difference goes to
                // `apply_replay`, as before. It was:
                // let result = self
                //     .backend
                //     .replay_after(&record, &block, &prior)
                //     .await
                //     .map_err(|e| e.to_string());
                let result = match self.backend.replay_after(&record, &block, &prior).await {
                    Ok(root) => Ok(root),
                    Err(ReplayFailureV6::Fault(error)) => return Err(error),
                    Err(ReplayFailureV6::Differs(reason)) => Err(reason),
                };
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
            self.check_inclusion(check).await?;
            progressed = true;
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

        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): the
        // candidates are the pool's v6.1 offered envelopes, and the scope is looked up by their
        // DeployIdV6 bytes. The replaced lines were
        // `let envelopes: Vec<ProcessedDeploy> = if self.admits_envelopes(snapshot, &attestation)? {`,
        // `let pool = self.deploy_storage.read_all()?;`,
        // `let in_scope = |sig: &Bytes| snapshot.deploys_in_scope.contains(sig);`,
        // `.into_iter()`, `.map(ProcessedDeploy::empty)` and `.collect()`.
        let envelopes: Vec<DeployEnvelope> = if self.admits_envelopes(snapshot, &attestation)? {
            let pool = self
                .deploy_storage
                .read_all_envelopes(offered_funded_v6_limits().envelope)?
                .into_iter()
                .filter_map(|candidate| match candidate {
                    PendingDeployCandidate::Envelope(envelope)
                        if envelope.format() == DeployEnvelopeFormat::OfferedFunded =>
                    {
                        Some(envelope)
                    }
                    _ => None,
                });
            let in_scope = |id: &[u8]| snapshot.deploys_in_scope.contains(id);
            select_envelopes(pool, &SelectionContext {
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
            })
        } else {
            Vec::new()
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
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): each
        // admitted envelope enters the body as an ordered entry, with no result.
        let mut deploys = Vec::with_capacity(envelopes.len());
        for envelope in envelopes {
            deploys.push(ProcessedUserDeploy::Offered(
                OfferedProcessedDeploy::ordered(envelope).map_err(CasperError::RuntimeError)?,
            ));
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
                pre_state_hash: attestation.root.clone(),
                post_state_hash: attestation.root.clone(),
                bonds,
                block_number: next_block_number,
            },
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The line was
            // `deploys: envelopes,`.
            deploys,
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
            attestation.root.clone(),
            attestation.root,
            None,
        ))
    }
}
