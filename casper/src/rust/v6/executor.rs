// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6, 11 and 17; step 5): the
// Decision 49 room and the close budgets are ordered maps. The line was `use
// std::collections::HashMap;`.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the executor runs v6.1
// envelopes keyed by DeployIdV6, so the legacy signed deploy, its processed form and its
// normalizer environment go.
// use crypto::rust::signatures::signed::Signed;
use futures::stream::{self, StreamExt, TryStreamExt};
// use models::rhoapi::{BindPattern, ListParWithRandom, PCost, Par, TaggedContinuation};
// use models::rust::casper::protocol::casper_message::{
//     BlockMessage, DeployData, Event, ProcessedDeploy,
// };
// use models::rust::normalizer_env::normalizer_env_from_deploy;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::casper::protocol::casper_message::{BlockMessage, Event};
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::deploy_id::DeployIdV6;
use models::rust::normalizer_env::normalizer_env_from_envelope;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G1): the commented imports of
// Greg's static estimate (`DeltaEstimate`) and membrane meter
// (`membrane::{Funding, MembraneMeter, Metered}`), which are not adopted. Restore:
// sed -n '22,26p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__executor.rs
use rholang::rust::interpreter::accounting::rev_stack::journal::{
    close_journal, journal_overdrawn, open_journal, JournalEntry,
};
use rholang::rust::interpreter::accounting::rev_stack::process::{
    has_bare_stack, self_sealed_envelope,
};
use rholang::rust::interpreter::accounting::rev_stack::region::named_owners;
use rholang::rust::interpreter::accounting::rev_stack::reserve::{
    clear_reservation, set_reservation, Reservation,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 11; step 5): the cells of a run
// are a shared `CellStore`, and the Decision 49 room reads token kinds (section 4). The line was
// `wallet_channel_id, wallet_channel_id_of, HotStoreCells, WalletOwner,`.
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, wallet_channel_id_of, CellStore, HotStoreCells, TokenKind, WalletOwner,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the close order of
// play and the recorded turns of replay (lanes/CO api-ready.md).
use rholang::rust::interpreter::accounting::rev_stack::{CloseHandle, CloseOrder, CloseTurns};
use rholang::rust::interpreter::compiler::compiler::Compiler;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the classification of an
// envelope reads the reducer of a protocol-6 runtime (S1).
use rholang::rust::interpreter::reduce::ReducerCore;
// Changed by the ca-canary merge of 2026-11-28 (D.1, scope D): the reporting logger of a block
// report. It was `use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};`.
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl, RhoSpaceLogger};
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::checkpoint::SoftCheckpoint;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash as stable_hash;
use rspace_plus_plus::rspace::hot_store_action::HotStoreAction;
use rspace_plus_plus::rspace::merger::merging_logic::NumberChannelsEndVal;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 11 and 17; step 5): the Decision 49 room
// and the close budgets are 256-bit token amounts (section 4, S7b).
use shared::rust::u256::U256;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): the
// replay classifies its failure. The line was
// `use super::backend::{block_data, close_block, ExecutionBackend};`.
use super::backend::{block_data, close_block, ExecutionBackend, ReplayFailureV6};
use super::block_record::{BlockRecord, EnvelopeOutcome, ExecutedEnvelope, RecordEntry};
use super::body::StateHash;
use super::conservation::Conservation;
use super::footprint::{footprint, Footprint};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the gate commits the
// branch's lane-bound demand (S2). The line was
// `check_recorded, gate_block, resolve_joint_wallets, BoundDemand, GateEntry, GateInput,`.
use super::gate::{
    check_recorded, gate_block, resolve_joint_wallets, GateEntry, GateInput, GateOutcome,
    LaneBoundDemand, StoreReader, WalletReader,
};
use super::merge::{merge_runs, RunEffect};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 17; step 5): the branch meter
// inside Greg's executor (S1-S7b).
use super::meter::{
    self, CloseBudgets, CloseMeter, MeterPolicy, MeterSource, MeteredRun, OwnerBudgets, RunFailure,
    RunPlan,
};
use super::record::{ExecutionRecord, Prior, VoidReason};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
// use super::run::EnvelopeRun;
use super::run::{body_deploy_ids, body_envelope, EnvelopeRun, ProcessedEnvelope};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3).
// use super::settle::{self, Boxcar, Settlement};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner draws
// are rows of the settlement, and Greg's surfaces and seal funding leave with G5 (S4, S7b). The
// lines were `use super::settle::{self, Boxcar, Settlement, SurfaceCharge};` and
// `use super::surface::{own_cells, BlockPurses, CloseFunding, EnvelopeFunding, Surfaces};`.
use super::settle::{self, Boxcar, Settlement};
use super::slash::{NoSlashing, SlashSource};
use super::surface::BlockPurses;
use crate::rust::errors::CasperError;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5): the replay of a
// run waits for the native replay environment (option A). The line was
// `use crate::rust::rholang::replay_runtime::ReplayRuntimeOps;`.
use crate::rust::rholang::runtime::RuntimeOps;
use crate::rust::util::rholang::runtime_manager::{RuntimeManager, SystemGate};

#[derive(Clone, Debug)]
pub struct ExecutedBlock {
    pub mid_root: StateHash,
    pub runs: Vec<EnvelopeRun>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    // pub processed: Vec<ProcessedDeploy>,
    pub processed: Vec<ProcessedEnvelope>,
    pub merged: Vec<bool>,
    pub footprints: Vec<Footprint>,
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented fields
    // `surfaces`, `work` and `metered` of the executed block: Greg's surfaces and membrane holds,
    // which are not adopted. Restore:
    // sed -n '114,119p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__executor.rs
    pub overdrawn: Vec<bool>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 6 and 11; step 5): the outcome of
    // each envelope, which selects its charge (S4, S5).
    pub outcomes: Vec<EnvelopeOutcome>,
    pub gate: GateOutcome,
    pub settlement: Settlement,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): Greg's surface draws, which
    // the record no longer itemizes.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): the owner
    // draws are rows of the settlement (S4). The line was
    // `pub surface_charges: Vec<SurfaceCharge>,`.
    pub settled_root: StateHash,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 11 and 17; step 5): the REV room
    // that the Decision 49 scan leaves on each wallet that the runs drew from or moved out of,
    // which holds the wallet while the close runs (section 4, S7b).
    pub close_room: BTreeMap<[u8; 32], U256>,
    pub timings: PhaseTimings,
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G1): the commented `RunMeter`,
// the holds of Greg's membrane meter, which is not adopted. Restore:
// sed -n '139,149p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__executor.rs

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseTimings {
    pub gate: std::time::Duration,
    pub runs: std::time::Duration,
    pub run_spawn: std::time::Duration,
    pub run_setup: std::time::Duration,
    pub run_eval: std::time::Duration,
    pub run_checkpoint: std::time::Duration,
    pub merge: std::time::Duration,
    pub settlement: std::time::Duration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockTimings {
    pub envelopes: PhaseTimings,
    pub close_block: std::time::Duration,
    pub audit: std::time::Duration,
    pub record: std::time::Duration,
}

struct MergedBlock {
    mid_root: StateHash,
    runs: Vec<EnvelopeRun>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    // processed: Vec<ProcessedDeploy>,
    processed: Vec<ProcessedEnvelope>,
    kept: Vec<bool>,
    overdrawn: Vec<bool>,
    journals: Vec<Vec<JournalEntry>>,
    footprints: Vec<Footprint>,
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented fields
    // `surfaces`, `work` and `metered` of the merge result: Greg's surfaces and membrane holds,
    // which are not adopted. Restore:
    // sed -n '181,186p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__executor.rs
    close_room: BTreeMap<[u8; 32], U256>,
}

struct EnvelopeEffect {
    run: EnvelopeRun,
    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented fields
    // `surfaces`, `work` and `metered` of a run: Greg's surfaces and membrane holds, which are not
    // adopted. Restore:
    // sed -n '192,196p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__executor.rs
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    // processed: ProcessedDeploy,
    processed: ProcessedEnvelope,
    number_channels: NumberChannelsEndVal,
    changes: Vec<HotStoreAction<Par, BindPattern, ListParWithRandom, TaggedContinuation>>,
    journal: Vec<JournalEntry>,
    timing: [std::time::Duration; 4],
    overdrawn: bool,
}

pub fn comm_count(log: &[Event]) -> u64 {
    log.iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count() as u64
}

fn invalid(message: impl std::fmt::Display) -> CasperError {
    CasperError::RuntimeError(message.to_string())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6): a run is keyed by the
// envelope's DeployIdV6 and records its stored-byte phlo. The replaced lines were
// `fn envelope_run(processed: &ProcessedDeploy) -> EnvelopeRun {`,
// `envelope_sig: processed.deploy.sig.clone()` and `compute_phlo: processed.cost.cost`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run records the
// client usage κ of its meter, per layer, its failure class and its measurements (S5: tags 16
// and 20 hold κ). The replaced lines were
// `fn envelope_run(deploy_id: DeployIdV6, processed: &ProcessedEnvelope) -> EnvelopeRun {`,
// `comm_phlo: comm_count(&processed.deploy_log),`, `byte_phlo: processed.byte_phlo,` and
// `failed: processed.is_failed,`.
fn envelope_run(
    deploy_id: DeployIdV6,
    processed: &ProcessedEnvelope,
    metered: MeteredRun,
) -> EnvelopeRun {
    EnvelopeRun {
        deploy_id,
        comm_phlo: metered.comm_phlo,
        byte_phlo: metered.byte_phlo,
        failure: metered.failure,
        user_log: processed.deploy_log.clone(),
        metered,
    }
}

pub struct EnvelopeExecutor {
    runtime_manager: Arc<RuntimeManager>,
    workers: usize,
    boxcar: Boxcar,
    runs: Arc<Runs>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the meter policy
    // of the shard (S1).
    meter: MeterSource,
}

struct Runs {
    runtime_manager: Arc<RuntimeManager>,
    workers: usize,
    play_pool: parking_lot::Mutex<Vec<Pooled>>,
    replay_pool: parking_lot::Mutex<Vec<Pooled>>,
}

struct Pooled {
    runtime: RhoRuntimeImpl,
    base: Option<(
        StateHash,
        SoftCheckpoint<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    )>,
}

impl EnvelopeExecutor {
    pub fn new(runtime_manager: Arc<RuntimeManager>, workers: usize) -> Self {
        let workers = workers.max(1);
        EnvelopeExecutor {
            runs: Arc::new(Runs {
                runtime_manager: Arc::clone(&runtime_manager),
                workers,
                play_pool: parking_lot::Mutex::new(Vec::new()),
                replay_pool: parking_lot::Mutex::new(Vec::new()),
            }),
            runtime_manager,
            workers,
            boxcar: Boxcar::unbounded(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): without
            // a given policy, the executor reads the genesis policy and the minimum price at the
            // pre-state of its first block (S1).
            meter: MeterSource::default(),
        }
    }

    pub fn with_boxcar(mut self, boxcar: Boxcar) -> Self {
        self.boxcar = boxcar;
        self
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the meter policy
    // that the engine reads from the approved block (S1).
    pub fn with_meter_source(mut self, meter: MeterSource) -> Self {
        self.meter = meter;
        self
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
    async fn meter_policy(
        &self,
        pre_root: &StateHash,
    ) -> Result<Option<Arc<MeterPolicy>>, CasperError> {
        self.meter.policy(&self.runtime_manager, pre_root).await
    }
}

impl Runs {
    async fn runtime_at(&self, replay: bool, pre_root: &StateHash) -> Result<Pooled, CasperError> {
        let pool = if replay {
            &self.replay_pool
        } else {
            &self.play_pool
        };
        let taken = pool.lock().pop();
        let mut pooled = match taken {
            Some(pooled) => pooled,
            None => Pooled {
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the
                // executor's runtimes are protocol-6 runtimes, which register `rho:rev:wallet`.
                // The lines were `true => self.runtime_manager.spawn_replay_runtime().await?,` and
                // `false => self.runtime_manager.spawn_runtime().await?,`.
                runtime: match replay {
                    true => self.runtime_manager.spawn_v6_replay_runtime().await?,
                    false => self.runtime_manager.spawn_v6_runtime().await?,
                },
                base: None,
            },
        };
        let root = Blake2b256Hash::from_bytes_prost(pre_root);
        match &pooled.base {
            Some((at, checkpoint)) if at == pre_root => pooled
                .runtime
                .reset_to_soft_checkpoint(&root, checkpoint.clone())
                .await
                .map_err(CasperError::InterpreterError)?,
            _ => {
                pooled
                    .runtime
                    .reset(&root)
                    .await
                    .map_err(CasperError::InterpreterError)?;
                let checkpoint = pooled.runtime.create_soft_checkpoint().await;
                pooled.base = Some((pre_root.clone(), checkpoint));
            }
        }
        Ok(pooled)
    }

    fn give_back(&self, replay: bool, pooled: Pooled) {
        let mut pool = if replay {
            self.replay_pool.lock()
        } else {
            self.play_pool.lock()
        };
        if pool.len() < self.workers {
            pool.push(pooled);
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the gate inputs of a
    // block's envelopes, classified by the branch meter on the reducer of a pooled protocol-6
    // runtime (S1, S2).
    async fn classify(
        &self,
        replay: bool,
        pre_root: &StateHash,
        policy: Option<Arc<MeterPolicy>>,
        envelopes: Arc<Vec<DeployEnvelope>>,
    ) -> Result<Vec<GateInput>, CasperError> {
        let pooled = self.runtime_at(replay, pre_root).await?;
        let core = Arc::new(ReducerCore::clone(&pooled.runtime.reducer));
        let classified = classified_inputs(policy, core, envelopes, self.workers).await;
        self.give_back(replay, pooled);
        classified
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run is the
    // branch meter's play inside Greg's run. The reservations, the journal and the changes stay;
    // `meter::play` replaces the limited legacy evaluation and Greg's comm ledger (S1). The cells
    // are a shared `CellStore` (option A), and they are read again after the run, because a
    // revert of the meter installs a new hot store (rspace ispace_impl.rs:244). The replaced
    // function was:
    // async fn run(
    //     &self,
    //     pre_root: &StateHash,
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //     // envelope: Signed<DeployData>,
    //     deploy_id: DeployIdV6,
    //     envelope: DeployEnvelope,
    //     block_data: BlockData,
    //     reservations: Vec<(WalletOwner, Reservation)>,
    //     meter: Arc<MembraneMeter>,
    //     committed: u64,
    // ) -> Result<EnvelopeEffect, CasperError> {
    //     let started = std::time::Instant::now();
    //     let spawned = started.elapsed();
    //     let Pooled { runtime, base } = self.runtime_at(false, pre_root).await?;
    //     let mut ops = RuntimeOps::new(runtime);
    //     ops.runtime.set_block_data(block_data).await;
    //     ops.runtime.set_invalid_blocks(HashMap::new()).await;
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 1, step 5 of the merge plan):
    //     // the merged rholang has no seal records and no funding hook; the branch meter of step 5
    //     // takes their place. The lines were:
    //     // ops.runtime.set_seal_records(true);
    //     // ops.runtime.set_funding(Some(meter.clone()));
    //     ops.runtime.cost.charge_storage_left_in_space();
    //     ops.runtime.cost.comm_ledger().reset();
    //     let cells = runtime_cells(&ops.runtime)?;
    //     hold(&cells, &reservations)?;
    //     open_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
    //     let setup = started.elapsed();
    //     let (processed, number_channels) = ops
    //         .process_deploy_limited(envelope, run_limit(committed)?)
    //         .await?;
    //     let evaluated = started.elapsed();
    //     let overdrawn = journal_overdrawn(Arc::new(runtime_cells(&ops.runtime)?))
    //         .map_err(|e| invalid(format!("journal: {e}")))?;
    //     let journal = close_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
    //     release(&cells, &reservations)?;
    //     let surfaces: Surfaces = ops
    //         .runtime
    //         .cost
    //         .comm_ledger()
    //         .take_surfaces()
    //         .into_iter()
    //         .collect();
    //     let work: Surfaces = ops
    //         .runtime
    //         .cost
    //         .comm_ledger()
    //         .take_work()
    //         .into_iter()
    //         .collect();
    //     let changes = runtime_cells(&ops.runtime)?.0.changes();
    //     let checkpointed = started.elapsed();
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 1, step 5 of the merge plan):
    //     // the merged rholang has no funding hook. The line was `ops.runtime.set_funding(None);`.
    //     self.give_back(false, Pooled {
    //         runtime: ops.runtime,
    //         base,
    //     });
    //     let metered = meter.take();
    //     Ok(EnvelopeEffect {
    //         // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //         // run: envelope_run(&processed),
    //         run: envelope_run(deploy_id, &processed),
    //         surfaces,
    //         work,
    //         metered: metered.into(),
    //         processed,
    //         number_channels,
    //         changes,
    //         journal,
    //         timing: [
    //             spawned,
    //             setup - spawned,
    //             evaluated - setup,
    //             checkpointed - evaluated,
    //         ],
    //         overdrawn,
    //     })
    // }
    async fn run(
        &self,
        pre_root: &StateHash,
        deploy_id: DeployIdV6,
        envelope: DeployEnvelope,
        block_data: BlockData,
        reservations: Vec<(WalletOwner, Reservation)>,
        plan: RunPlan,
        policy: Arc<MeterPolicy>,
    ) -> Result<EnvelopeEffect, CasperError> {
        let started = std::time::Instant::now();
        let spawned = started.elapsed();
        let Pooled { runtime, base } = self.runtime_at(false, pre_root).await?;
        let mut ops = RuntimeOps::new(runtime);
        ops.runtime.set_block_data(block_data).await;
        ops.runtime.set_invalid_blocks(HashMap::new()).await;
        let cells = runtime_cells(&ops.runtime)?;
        hold(cells.as_ref(), &reservations)?;
        open_journal(cells.as_ref()).map_err(|e| invalid(format!("journal: {e}")))?;
        let setup = started.elapsed();
        let (mut metered, number_channels) =
            meter::play(&mut ops, &envelope, &plan, &policy).await?;
        let evaluated = started.elapsed();
        let cells = runtime_cells(&ops.runtime)?;
        let overdrawn =
            journal_overdrawn(Arc::clone(&cells)).map_err(|e| invalid(format!("journal: {e}")))?;
        let journal =
            close_journal(cells.as_ref()).map_err(|e| invalid(format!("journal: {e}")))?;
        release(cells.as_ref(), &reservations)?;
        let changes = runtime_changes(&ops.runtime)?;
        let checkpointed = started.elapsed();
        self.give_back(false, Pooled {
            runtime: ops.runtime,
            base,
        });
        let processed = ProcessedEnvelope {
            envelope,
            byte_phlo: metered.byte_phlo,
            deploy_log: std::mem::take(&mut metered.user_log),
            is_failed: metered.failure.is_some(),
            system_deploy_error: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b):
            // the processed envelope carries the run's native evidence for its replay.
            evidence: metered.evidence.clone(),
        };
        Ok(EnvelopeEffect {
            run: envelope_run(deploy_id, &processed, metered),
            processed,
            number_channels,
            changes,
            journal,
            timing: [
                spawned,
                setup - spawned,
                evaluated - setup,
                checkpointed - evaluated,
            ],
            overdrawn,
        })
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5; option A): the
    // replay of a run is `meter::replay` in the native replay environment (S6; recording format
    // 9.1(d)), which waits for that environment. Until it lands, the replay of an admitted run
    // reports a difference, which `replay_after` classifies (ReplayFailureV6). The replaced
    // function was:
    // async fn replay_one(
    //     &self,
    //     pre_root: &StateHash,
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //     // recorded: ProcessedDeploy,
    //     deploy_id: DeployIdV6,
    //     recorded: ProcessedEnvelope,
    //     block_data: BlockData,
    //     reservations: Vec<(WalletOwner, Reservation)>,
    //     meter: Arc<MembraneMeter>,
    //     committed: u64,
    // ) -> Result<EnvelopeEffect, CasperError> {
    //     let Pooled { runtime, base } = self.runtime_at(true, pre_root).await?;
    //     let mut replay = ReplayRuntimeOps::new_from_runtime(runtime);
    //     let runtime = &mut replay.runtime_ops.runtime;
    //     runtime.set_block_data(block_data).await;
    //     runtime.set_invalid_blocks(HashMap::new()).await;
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 1, step 5 of the merge plan):
    //     // the merged rholang has no seal records and no funding hook; the branch meter of step 5
    //     // takes their place. The lines were:
    //     // runtime.set_seal_records(true);
    //     // runtime.set_funding(Some(meter.clone()));
    //     runtime.cost.charge_storage_left_in_space();
    //     runtime.cost.comm_ledger().reset();
    //     let cells = runtime_cells(runtime)?;
    //     hold(&cells, &reservations)?;
    //     open_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
    //     replay.runtime_ops.run_limit = Some(run_limit(committed)?);
    //     let number_channels = replay.replay_deploy_e(false, &recorded).await;
    //     replay.runtime_ops.run_limit = None;
    //     let number_channels = number_channels?;
    //     let overdrawn = journal_overdrawn(Arc::new(runtime_cells(&replay.runtime_ops.runtime)?))
    //         .map_err(|e| invalid(format!("journal: {e}")))?;
    //     let journal = close_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
    //     release(&cells, &reservations)?;
    //     let surfaces: Surfaces = replay
    //         .runtime_ops
    //         .runtime
    //         .cost
    //         .comm_ledger()
    //         .take_surfaces()
    //         .into_iter()
    //         .collect();
    //     let work: Surfaces = replay
    //         .runtime_ops
    //         .runtime
    //         .cost
    //         .comm_ledger()
    //         .take_work()
    //         .into_iter()
    //         .collect();
    //     let changes = runtime_cells(&replay.runtime_ops.runtime)?.0.changes();
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 1, step 5 of the merge plan):
    //     // the merged rholang has no funding hook. The line was
    //     // `replay.runtime_ops.runtime.set_funding(None);`.
    //     self.give_back(true, Pooled {
    //         runtime: replay.runtime_ops.runtime,
    //         base,
    //     });
    //     Ok(EnvelopeEffect {
    //         // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //         // run: envelope_run(&recorded),
    //         run: envelope_run(deploy_id, &recorded),
    //         surfaces,
    //         work,
    //         metered: meter.take().into(),
    //         processed: recorded,
    //         number_channels,
    //         changes,
    //         journal,
    //         timing: Default::default(),
    //         overdrawn,
    //     })
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5, part 3b; recording
    // format 9.1 (d)): the replay of an admitted run is `meter::replay` in the native replay
    // environment. The reservations and the journal frame the run in the environment's cells, as
    // they frame a played run in its runtime, and the merge reads the environment's changes. A
    // failed run gives its writes back inside `meter::replay`, and the merge does not read its
    // changes. The pooled runtime gives the run its file handles. It was:
    // async fn replay_one(
    //     &self,
    //     _pre_root: &StateHash,
    //     deploy_id: DeployIdV6,
    //     _recorded: ProcessedEnvelope,
    //     _block_data: BlockData,
    //     _reservations: Vec<(WalletOwner, Reservation)>,
    //     _plan: RunPlan,
    //     _policy: Arc<MeterPolicy>,
    // ) -> Result<EnvelopeEffect, CasperError> {
    //     Err(mismatch(&format!(
    //         "the replay of envelope {} waits for the native replay environment",
    //         hex::encode(deploy_id.as_ref())
    //     )))
    // }
    async fn replay_one(
        &self,
        pre_root: &StateHash,
        deploy_id: DeployIdV6,
        recorded: ProcessedEnvelope,
        block_data: BlockData,
        reservations: Vec<(WalletOwner, Reservation)>,
        plan: RunPlan,
        policy: Arc<MeterPolicy>,
        // Added by the ca-canary merge of 2026-11-28 (D.1, scope D): the reporting logger of a
        // block report.
        logger: Option<RhoSpaceLogger>,
    ) -> Result<EnvelopeEffect, CasperError> {
        let Pooled { runtime, base } = self.runtime_at(true, pre_root).await?;
        let mut ops = RuntimeOps::new(runtime);
        let meter::ReplayedRun {
            metered,
            number_channels,
            environment,
        } = meter::replay(
            &mut ops,
            &self.runtime_manager,
            pre_root,
            &recorded,
            block_data,
            &plan,
            &policy,
            // Added by the ca-canary merge of 2026-11-28 (D.1, scope D).
            logger,
            |cells| {
                hold(cells, &reservations)?;
                open_journal(cells).map_err(|e| invalid(format!("journal: {e}")))
            },
        )
        .await?;
        let cells = environment.cells()?;
        let overdrawn =
            journal_overdrawn(Arc::clone(&cells)).map_err(|e| invalid(format!("journal: {e}")))?;
        let journal =
            close_journal(cells.as_ref()).map_err(|e| invalid(format!("journal: {e}")))?;
        release(cells.as_ref(), &reservations)?;
        let changes = match metered.failure {
            Some(_) => Vec::new(),
            None => environment.changes().await?,
        };
        self.give_back(true, Pooled {
            runtime: ops.runtime,
            base,
        });
        let processed = ProcessedEnvelope {
            envelope: recorded.envelope,
            byte_phlo: metered.byte_phlo,
            deploy_log: recorded.deploy_log,
            is_failed: metered.failure.is_some(),
            system_deploy_error: None,
            evidence: metered.evidence.clone(),
        };
        Ok(EnvelopeEffect {
            run: envelope_run(deploy_id, &processed, metered),
            processed,
            number_channels,
            changes,
            journal,
            timing: Default::default(),
            overdrawn,
        })
    }
}

impl EnvelopeExecutor {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
    // `fn refused(deploy: Signed<DeployData>) -> EnvelopeEffect {`,
    // `let processed = ProcessedDeploy::empty(deploy);` and `run: envelope_run(&processed),`.
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): an envelope
    // that did not run has no measurements (S5). The replaced lines were
    // `run: envelope_run(deploy_id, &processed),`, `surfaces: Vec::new(),`, `work: Vec::new(),`
    // and `metered: RunMeter::default(),`.
    fn refused(deploy_id: DeployIdV6, envelope: DeployEnvelope) -> EnvelopeEffect {
        let processed = ProcessedEnvelope::empty(envelope);
        EnvelopeEffect {
            run: envelope_run(deploy_id, &processed, MeteredRun::default()),
            processed,
            number_channels: NumberChannelsEndVal::default(),
            changes: Vec::new(),
            journal: Vec::new(),
            timing: Default::default(),
            overdrawn: false,
        }
    }

    fn footprints(
        &self,
        pre_root: &StateHash,
        effects: &[EnvelopeEffect],
        admitted: &[bool],
    ) -> Result<Vec<Footprint>, CasperError> {
        let reader = self
            .runtime_manager
            .history_repo
            .get_history_reader(&Blake2b256Hash::from_bytes_prost(pre_root))
            .map_err(CasperError::HistoryError)?;
        let joins = |channel: &prost::bytes::Bytes| {
            reader
                .get_joins(&Blake2b256Hash::from_bytes(channel.to_vec()))
                .map(|joins| {
                    joins
                        .iter()
                        .map(|join| {
                            join.iter()
                                .map(|c| prost::bytes::Bytes::from(stable_hash(c).bytes()))
                                .collect()
                        })
                        .collect()
                })
                .map_err(CasperError::HistoryError)
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): a run fails
        // when its meter gives a failure class (S5). The line was
        // `.map(|(effect, admitted)| match *admitted && !effect.run.failed {`.
        effects
            .iter()
            .zip(admitted)
            .map(
                |(effect, admitted)| match *admitted && !effect.run.failed() {
                    true => footprint(&effect.run.user_log, &effect.number_channels, joins),
                    false => Ok(Footprint::default()),
                },
            )
            .collect()
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the merge takes the
    // block's pre-state outflows for the Decision 49 room (section 4); the parameter `outflows`
    // is new.
    fn merge(
        &self,
        pre_root: &StateHash,
        effects: Vec<EnvelopeEffect>,
        admitted: &[bool],
        outflows: &dyn OutflowReader,
    ) -> Result<MergedBlock, CasperError> {
        let footprints = self.footprints(pre_root, &effects, admitted)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 11, Decision 49): owner
        // draws and native moves are admitted cumulatively, in block order, before the merge,
        // over all outflows of a wallet (r28:650, r28:1046). This replaces the rule of one
        // native payer per wallet (Decision 45, superseded at F:594), which lets a block
        // overdraw a wallet (WalletOutflowAdmissionOnePayerUnsafe). A run whose moves do not
        // fit is Overdrawn: it moves nothing and pays its commitment (note 30673).
        // let mut debited: std::collections::BTreeSet<Vec<u8>> = std::collections::BTreeSet::new();
        // let mut candidates: Vec<usize> = Vec::new();
        // for i in 0..effects.len() {
        //     if !admitted[i] || effects[i].run.failed || effects[i].overdrawn {
        //         continue;
        //     }
        //     let payers: std::collections::BTreeSet<Vec<u8>> = effects[i]
        //         .journal
        //         .iter()
        //         .filter_map(|j| {
        //             j.from
        //                 .payer()
        //                 .map(|from| wallet_channel_id_of(from, &j.kind))
        //         })
        //         .collect();
        //     if payers.iter().any(|p| debited.contains(p)) {
        //         continue;
        //     }
        //     if candidates
        //         .iter()
        //         .any(|kept| footprints[*kept].conflicts_with(&footprints[i]))
        //     {
        //         continue;
        //     }
        //     debited.extend(payers);
        //     candidates.push(i);
        // }
        let mut room = OutflowRoom::new(outflows, block_owner_draws(&effects, admitted)?);
        let mut candidates: Vec<usize> = Vec::with_capacity(effects.len());
        let mut unfit = vec![false; effects.len()];
        for i in 0..effects.len() {
            if !admitted[i] || effects[i].run.failure.is_some() || effects[i].overdrawn {
                continue;
            }
            if candidates
                .iter()
                .any(|kept| footprints[*kept].conflicts_with(&footprints[i]))
            {
                continue;
            }
            match room.admit(&gross_moves(&effects[i].journal)?)? {
                true => candidates.push(i),
                false => unfit[i] = true,
            }
        }
        let close_room = room.close_room()?;
        let inputs: Vec<RunEffect<'_>> = candidates
            .iter()
            .map(|i| RunEffect {
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
                // envelope_id: effects[*i].run.envelope_sig.clone(),
                envelope_id: effects[*i].run.deploy_id,
                user_log: &effects[*i].run.user_log,
                changes: &effects[*i].changes,
                number_channels: &effects[*i].number_channels,
            })
            .collect();
        let merged = merge_runs(&self.runtime_manager, pre_root, &inputs)?;
        drop(inputs);
        let mut kept = vec![false; effects.len()];
        for (i, survived) in candidates.iter().zip(&merged.merged) {
            kept[*i] = *survived;
        }
        let mut runs = Vec::with_capacity(effects.len());
        let mut processed = Vec::with_capacity(effects.len());
        let mut journals = Vec::with_capacity(effects.len());
        let mut overdrawn = Vec::with_capacity(effects.len());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 11; step 5): Greg's
        // surfaces and holds leave with G5, and a run that does not fit the Decision 49 room is
        // overdrawn (section 4). The replaced lines were
        // `let mut surfaces = Vec::with_capacity(effects.len());`,
        // `let mut work = Vec::with_capacity(effects.len());`,
        // `let mut metered = Vec::with_capacity(effects.len());`, `for effect in effects {`,
        // `surfaces.push(effect.surfaces);`, `work.push(effect.work);`,
        // `metered.push(effect.metered);` and `overdrawn.push(effect.overdrawn);`, and the
        // fields `surfaces,`, `work,` and `metered,` of the result.
        for (effect, unfit) in effects.into_iter().zip(unfit) {
            runs.push(effect.run);
            processed.push(effect.processed);
            journals.push(effect.journal);
            overdrawn.push(effect.overdrawn || unfit);
        }
        Ok(MergedBlock {
            mid_root: merged.mid_root,
            runs,
            processed,
            kept,
            journals,
            footprints,
            overdrawn,
            close_room,
        })
    }

    async fn settle(
        &self,
        mid_root: &StateHash,
        inputs: &[GateInput],
        gate: &GateOutcome,
        runs: &[EnvelopeRun],
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 3 and 6; step 5): the
        // outcome of each run selects its charge, and the owner draws are rows of the settlement
        // (S4). The replaced lines were `surfaces: &[Surfaces],`, `work: &[Surfaces],`,
        // `) -> Result<(Settlement, Vec<SurfaceCharge>, StateHash), CasperError> {`,
        // `surfaces,` and `work,`.
        outcomes: &[EnvelopeOutcome],
        journals: &[Vec<JournalEntry>],
        kept: &[bool],
        block_data: &BlockData,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
        // `) -> Result<(Settlement, StateHash), CasperError> {`.
    ) -> Result<(Settlement, StateHash), CasperError> {
        let proposer = WalletOwner::from_public_key(&block_data.sender)
            .map_err(|e| invalid(format!("the block sender has no wallet: {e}")))?;
        settle::settle_block(
            &self.runtime_manager,
            mid_root,
            inputs,
            &gate.entries,
            runs,
            outcomes,
            journals,
            kept,
            &proposer,
            self.boxcar,
        )
        .await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 6 and 11; step 5): the merge
    // reads the block's pre-state outflows (section 4); the parameter `outflows` is new.
    async fn finish(
        &self,
        pre_root: &StateHash,
        inputs: Vec<GateInput>,
        gate: GateOutcome,
        effects: Vec<EnvelopeEffect>,
        block_data: &BlockData,
        outflows: &dyn OutflowReader,
        mut timings: PhaseTimings,
    ) -> Result<ExecutedBlock, CasperError> {
        let admitted = gate.admitted();
        for effect in &effects {
            timings.run_spawn += effect.timing[0];
            timings.run_setup += effect.timing[1];
            timings.run_eval += effect.timing[2];
            timings.run_checkpoint += effect.timing[3];
        }
        let started = std::time::Instant::now();
        let MergedBlock {
            mid_root,
            runs,
            processed,
            kept: merged,
            journals,
            footprints,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 3, 6 and 11; step 5):
            // the outcome of each run follows the order of the design and selects its charge;
            // Greg's surfaces leave with G5, and the owner draws are rows of the settlement (S4,
            // S5). The replaced lines were `surfaces,`, `work,`, `metered,`,
            // `} = self.merge(pre_root, effects, &admitted)?;`,
            // `let (settlement, surface_charges, settled_root) = self`,
            // `&mid_root, &inputs, &gate, &runs, &surfaces, &work, &journals, &merged, block_data,`
            // and the fields `surfaces,`, `work,`, `metered,` and `surface_charges,` of the
            // result.
            overdrawn,
            close_room,
        } = self.merge(pre_root, effects, &admitted, outflows)?;
        timings.merge = started.elapsed();
        let started = std::time::Instant::now();
        let mut outcomes = Vec::with_capacity(runs.len());
        for (((run, admitted), overdrawn), merged) in
            runs.iter().zip(&admitted).zip(&overdrawn).zip(&merged)
        {
            outcomes.push(meter::outcome(*admitted, run.failure, *overdrawn, *merged));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
        // `let (settlement, settled_root) = self`.
        let (settlement, settled_root) = self
            .settle(
                &mid_root, &inputs, &gate, &runs, &outcomes, &journals, &merged, block_data,
            )
            .await?;
        timings.settlement = started.elapsed();
        Ok(ExecutedBlock {
            mid_root,
            runs,
            processed,
            merged,
            footprints,
            overdrawn,
            outcomes,
            gate,
            settlement,
            settled_root,
            close_room,
            timings,
        })
    }

    pub async fn execute(
        &self,
        pre_root: &StateHash,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // envelopes: Vec<Signed<DeployData>>,
        envelopes: Vec<DeployEnvelope>,
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        self.execute_held(pre_root, envelopes, block_data, &Prior::new())
            .await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 11; step 5): the branch
    // meter classifies each envelope before the gate (S1), the gate commits its lane-bound demand
    // (S2), each admitted run gets its plan with the owner budgets of the block (S3), the run is
    // the meter's play (S1), and the merge reads the block's pre-state outflows (section 4).
    // Greg's static estimate, his membrane meter and his seal funding leave (G5). The replaced
    // function was:
    // pub async fn execute_held(
    //     &self,
    //     pre_root: &StateHash,
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //     // envelopes: Vec<Signed<DeployData>>,
    //     envelopes: Vec<DeployEnvelope>,
    //     block_data: BlockData,
    //     prior: &Prior,
    // ) -> Result<ExecutedBlock, CasperError> {
    //     let started = std::time::Instant::now();
    //     let mut inputs = with_prior(gate_inputs(envelopes.iter())?, prior);
    //     let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
    //     resolve_joint_wallets(&reader, &mut inputs)?;
    //     let gate = gate_block(&reader, &BoundDemand, &inputs)?;
    //     let purses = Arc::new(BlockPurses::new(Box::new(reader), gate.table.clone()));
    //     let runs_admitted = admitted_runs(&gate);
    //     let gate_time = started.elapsed();
    //     let effects: Vec<EnvelopeEffect> = stream::iter(envelopes.into_iter().enumerate())
    //         .map(|(i, envelope)| {
    //             let gate = &gate;
    //             let inputs = &inputs;
    //             let block_data = block_data.clone();
    //             let admitted = gate.entries[i].admitted();
    //             let held = reservations(gate, &inputs[i], i);
    //             let committed = gate.entries[i].delta;
    //             // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //             let deploy_id = inputs[i].deploy_id;
    //             let funding =
    //                 EnvelopeFunding::new(purses.clone(), inputs[i].paying_wallets(), runs_admitted);
    //             let meter = MembraneMeter::play(funding);
    //             let runs = Arc::clone(&self.runs);
    //             let pre_root = pre_root.clone();
    //             // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the run is
    //             // keyed by its DeployIdV6, and a reservation sum that leaves the token range
    //             // stops the block. The replaced lines were
    //             // `return Ok(Self::refused(envelope));` and
    //             // `runs.run(&pre_root, envelope, block_data, held, meter, committed)`.
    //             async move {
    //                 if !admitted {
    //                     return Ok(Self::refused(deploy_id, envelope));
    //                 }
    //                 let held = held?;
    //                 tokio::spawn(async move {
    //                     runs.run(&pre_root, deploy_id, envelope, block_data, held, meter, committed)
    //                         .await
    //                 })
    //                 .await
    //                 .map_err(|e| invalid(format!("an envelope run stopped: {e}")))?
    //             }
    //         })
    //         .buffered(self.workers)
    //         .try_collect()
    //         .await?;
    //     let timings = PhaseTimings {
    //         gate: gate_time,
    //         runs: started.elapsed() - gate_time,
    //         ..PhaseTimings::default()
    //     };
    //     self.finish(pre_root, inputs, gate, effects, &block_data, timings)
    //         .await
    // }
    pub async fn execute_held(
        &self,
        pre_root: &StateHash,
        envelopes: Vec<DeployEnvelope>,
        block_data: BlockData,
        prior: &Prior,
    ) -> Result<ExecutedBlock, CasperError> {
        let started = std::time::Instant::now();
        let policy = self.meter_policy(pre_root).await?;
        let envelopes = Arc::new(envelopes);
        let classified = self
            .runs
            .classify(false, pre_root, policy.clone(), Arc::clone(&envelopes))
            .await?;
        let envelopes = Arc::try_unwrap(envelopes)
            .map_err(|_| invalid("the classification still holds the block's envelopes"))?;
        let mut inputs = with_prior(classified, prior);
        let reader = Arc::new(StoreReader::at(&self.runtime_manager, pre_root).await?);
        resolve_joint_wallets(reader.as_ref(), &mut inputs)?;
        let gate = gate_block(reader.as_ref(), &LaneBoundDemand, &inputs)?;
        let outflows = PreStateOutflows::new(reader, gate.table.clone());
        let budgets = OwnerBudgets::new(Arc::clone(&outflows.purses), &gate);
        let gate_time = started.elapsed();
        let effects: Vec<EnvelopeEffect> = stream::iter(envelopes.into_iter().enumerate())
            .map(|(i, envelope)| {
                let gate = &gate;
                let inputs = &inputs;
                let block_data = block_data.clone();
                let held = reservations(gate, &inputs[i], i);
                let deploy_id = inputs[i].deploy_id;
                let planned = gate.entries[i]
                    .admitted()
                    .then(|| meter::plan(&inputs[i], &gate.entries[i], &budgets));
                let policy = policy.clone();
                let runs = Arc::clone(&self.runs);
                let pre_root = pre_root.clone();
                async move {
                    let Some(planned) = planned else {
                        return Ok(Self::refused(deploy_id, envelope));
                    };
                    let held = held?;
                    let plan = planned?;
                    let policy = policy
                        .ok_or_else(|| invalid("an admitted envelope has no meter policy"))?;
                    tokio::spawn(async move {
                        runs.run(
                            &pre_root, deploy_id, envelope, block_data, held, plan, policy,
                        )
                        .await
                    })
                    .await
                    .map_err(|e| invalid(format!("an envelope run stopped: {e}")))?
                }
            })
            .buffered(self.workers)
            .try_collect()
            .await?;
        let timings = PhaseTimings {
            gate: gate_time,
            runs: started.elapsed() - gate_time,
            ..PhaseTimings::default()
        };
        self.finish(
            pre_root,
            inputs,
            gate,
            effects,
            &block_data,
            &outflows,
            timings,
        )
        .await
    }

    pub async fn replay(
        &self,
        pre_root: &StateHash,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // recorded: Vec<ProcessedDeploy>,
        recorded: Vec<ProcessedEnvelope>,
        recorded_gate: &[GateEntry],
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        self.replay_recorded(pre_root, recorded, recorded_gate, block_data)
            .await
    }

    pub async fn replay_recorded(
        &self,
        pre_root: &StateHash,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // recorded: Vec<ProcessedDeploy>,
        recorded: Vec<ProcessedEnvelope>,
        recorded_gate: &[GateEntry],
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D): validation passes no
        // reporting logger. It was:
        // git show 3c5d4fe4c:casper/src/rust/v6/executor.rs | sed -n '675,676p'
        self.replay_held(
            pre_root,
            recorded,
            recorded_gate,
            block_data,
            &Prior::new(),
            Vec::new(),
        )
        .await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 11; step 5): the replay
    // classifies and gates as the play does (S1, S2, S6), and each admitted run goes to
    // `replay_one`, which waits for the native replay environment (option A). The replaced
    // function was:
    // pub async fn replay_held(
    //     &self,
    //     pre_root: &StateHash,
    //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
    //     // `recorded: Vec<ProcessedDeploy>,` and
    //     // `let mut inputs = with_prior(gate_inputs(recorded.iter().map(|p| &p.deploy))?, prior);`.
    //     recorded: Vec<ProcessedEnvelope>,
    //     recorded_gate: &[GateEntry],
    //     block_data: BlockData,
    //     prior: &Prior,
    // ) -> Result<ExecutedBlock, CasperError> {
    //     let mut inputs = with_prior(gate_inputs(recorded.iter().map(|p| &p.envelope))?, prior);
    //     let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
    //     resolve_joint_wallets(&reader, &mut inputs)?;
    //     let gate = check_recorded(&reader, &BoundDemand, &inputs, recorded_gate)
    //         .map_err(|e| invalid(format!("the recorded gate does not replay: {e}")))?;
    //     let purses = Arc::new(BlockPurses::new(Box::new(reader), gate.table.clone()));
    //     let runs_admitted = admitted_runs(&gate);
    //     let effects: Vec<EnvelopeEffect> = stream::iter(recorded.into_iter().enumerate())
    //         .map(|(i, processed)| {
    //             let gate = &gate;
    //             let inputs = &inputs;
    //             let block_data = block_data.clone();
    //             let admitted = gate.entries[i].admitted();
    //             let held = reservations(gate, &inputs[i], i);
    //             let committed = gate.entries[i].delta;
    //             // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    //             let deploy_id = inputs[i].deploy_id;
    //             let funding =
    //                 EnvelopeFunding::new(purses.clone(), inputs[i].paying_wallets(), runs_admitted);
    //             let meter = MembraneMeter::replay(funding);
    //             let runs = Arc::clone(&self.runs);
    //             let pre_root = pre_root.clone();
    //             // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4). The
    //             // replaced lines were `return Ok(Self::refused(processed.deploy));` and
    //             // `runs.replay_one(&pre_root, processed, block_data, held, meter, committed)`.
    //             async move {
    //                 if !admitted {
    //                     return Ok(Self::refused(deploy_id, processed.envelope));
    //                 }
    //                 let held = held?;
    //                 tokio::spawn(async move {
    //                     runs.replay_one(
    //                         &pre_root, deploy_id, processed, block_data, held, meter, committed,
    //                     )
    //                     .await
    //                 })
    //                 .await
    //                 .map_err(|e| invalid(format!("an envelope replay stopped: {e}")))?
    //             }
    //         })
    //         .buffered(self.workers)
    //         .try_collect()
    //         .await?;
    //     self.finish(
    //         pre_root,
    //         inputs,
    //         gate,
    //         effects,
    //         &block_data,
    //         PhaseTimings::default(),
    //     )
    //     .await
    // }
    pub async fn replay_held(
        &self,
        pre_root: &StateHash,
        recorded: Vec<ProcessedEnvelope>,
        recorded_gate: &[GateEntry],
        block_data: BlockData,
        prior: &Prior,
        // Added by the ca-canary merge of 2026-11-28 (D.1, scope D): the reporting logger of each
        // recorded run, in body order. Validation passes none.
        mut loggers: Vec<Option<RhoSpaceLogger>>,
    ) -> Result<ExecutedBlock, CasperError> {
        let policy = self.meter_policy(pre_root).await?;
        let mut envelopes = Vec::with_capacity(recorded.len());
        envelopes.extend(recorded.iter().map(|p| p.envelope.clone()));
        let classified = self
            .runs
            .classify(true, pre_root, policy.clone(), Arc::new(envelopes))
            .await?;
        let mut inputs = with_prior(classified, prior);
        let reader = Arc::new(StoreReader::at(&self.runtime_manager, pre_root).await?);
        resolve_joint_wallets(reader.as_ref(), &mut inputs)?;
        let gate = check_recorded(reader.as_ref(), &LaneBoundDemand, &inputs, recorded_gate)
            .map_err(|e| invalid(format!("the recorded gate does not replay: {e}")))?;
        let outflows = PreStateOutflows::new(reader, gate.table.clone());
        let budgets = OwnerBudgets::new(Arc::clone(&outflows.purses), &gate);
        // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D): each recorded run takes its
        // reporting logger, if any. It was:
        // git show 3c5d4fe4c:casper/src/rust/v6/executor.rs | sed -n '694,695p'
        loggers.resize_with(recorded.len(), || None);
        let mut run_loggers = Vec::with_capacity(loggers.len());
        run_loggers.extend(loggers.into_iter().map(RunLogger));
        let paired = recorded.into_iter().zip(run_loggers);
        let effects: Vec<EnvelopeEffect> = stream::iter(paired.enumerate())
            .map(|(i, (processed, logger))| {
                let gate = &gate;
                let inputs = &inputs;
                let block_data = block_data.clone();
                let held = reservations(gate, &inputs[i], i);
                let deploy_id = inputs[i].deploy_id;
                let planned = gate.entries[i]
                    .admitted()
                    .then(|| meter::plan(&inputs[i], &gate.entries[i], &budgets));
                let policy = policy.clone();
                let runs = Arc::clone(&self.runs);
                let pre_root = pre_root.clone();
                async move {
                    let Some(planned) = planned else {
                        return Ok(Self::refused(deploy_id, processed.envelope));
                    };
                    let held = held?;
                    let plan = planned?;
                    let policy = policy
                        .ok_or_else(|| invalid("an admitted envelope has no meter policy"))?;
                    tokio::spawn(async move {
                        let RunLogger(logger) = logger;
                        // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D): the run's
                        // reporting logger. It was:
                        // sed -n '1243,1245p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__executor.rs
                        runs.replay_one(
                            &pre_root, deploy_id, processed, block_data, held, plan, policy, logger,
                        )
                        .await
                    })
                    .await
                    .map_err(|e| invalid(format!("an envelope replay stopped: {e}")))?
                }
            })
            .buffered(self.workers)
            .try_collect()
            .await?;
        self.finish(
            pre_root,
            inputs,
            gate,
            effects,
            &block_data,
            &outflows,
            PhaseTimings::default(),
        )
        .await
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; window gate 4.1): the reporting logger
// of one recorded run. The wrapper has no lifetime, so the trait object's lifetime stays out of the
// replay stream's closure, whose future every caller needs to be Send.
struct RunLogger(Option<RhoSpaceLogger>);

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the count served
// Greg's seal funding (G5); the owner budgets divide by the same count (`OwnerBudgets::new`, S3).
// The function was:
// fn admitted_runs(gate: &GateOutcome) -> u64 {
//     gate.entries
//         .iter()
//         .filter(|entry| entry.admitted())
//         .count()
//         .max(1) as u64
// }

fn with_prior(inputs: Vec<GateInput>, prior: &Prior) -> Vec<GateInput> {
    let mut seen = std::collections::HashSet::new();
    inputs
        .into_iter()
        .map(|input| {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the prior statuses
            // are keyed by DeployIdV6. The replaced lines were
            // `let status = if seen.insert(input.envelope_sig.clone()) {` and
            // `prior.get(&input.envelope_sig).copied()`.
            let status = if seen.insert(input.deploy_id) {
                prior.get(&input.deploy_id).copied()
            } else {
                Some(super::record::PriorStatus::Included)
            };
            input.with_prior(status.as_ref())
        })
        .collect()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the gate reads v6.1 envelopes.
// The replaced lines were `deploys: impl Iterator<Item = &'a Signed<DeployData>>,` and
// `GateInput::from_deploy(d, named).map(|input| {`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the void check reads the
// signatures of each envelope; the demand of the gate comes from `classified_inputs` (S1, S2).
// The replaced lines were `let (named, sealed, bare_stack, bound) = envelope_signatures(d);` and
// `.with_static_bound(bound)`.
pub(crate) fn gate_inputs<'a>(
    deploys: impl Iterator<Item = &'a DeployEnvelope>,
) -> Result<Vec<GateInput>, CasperError> {
    deploys
        .map(|d| {
            let (named, sealed, bare_stack) = envelope_signatures(d);
            GateInput::from_envelope(d, named)
                .map(|input| input.with_sealed(sealed).with_bare_stack(bare_stack))
        })
        .collect()
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the gate inputs of a block's
// envelopes with the branch's classification, one blocking task per envelope, in block order (S1,
// S2). The executor's gate and the inclusion screen both use it, so that they agree
// (P2-integration row 12). The estimate reads only the reducer's URN map, never the space
// (delta_sigma/estimate/tests.rs:63-64).
pub(crate) async fn classified_inputs(
    policy: Option<Arc<MeterPolicy>>,
    core: Arc<ReducerCore>,
    envelopes: Arc<Vec<DeployEnvelope>>,
    workers: usize,
) -> Result<Vec<GateInput>, CasperError> {
    stream::iter(0..envelopes.len())
        .map(|i| {
            let policy = policy.clone();
            let core = Arc::clone(&core);
            let envelopes = Arc::clone(&envelopes);
            async move {
                tokio::task::spawn_blocking(move || {
                    classified_input(policy.as_deref(), &core, &envelopes[i])
                })
                .await
                .map_err(|e| invalid(format!("an envelope classification stopped: {e}")))?
            }
        })
        .buffered(workers.max(1))
        .try_collect()
        .await
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5).
fn classified_input(
    policy: Option<&MeterPolicy>,
    core: &ReducerCore,
    envelope: &DeployEnvelope,
) -> Result<GateInput, CasperError> {
    let classified = meter::classify(policy, core, envelope)?;
    GateInput::from_envelope(envelope, classified.named).map(|input| {
        input
            .with_sealed(classified.sealed)
            .with_bare_stack(classified.bare_stack)
            .with_demand(classified.demand)
    })
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): Greg's static bound leaves
// with his estimate (S1). The replaced lines were `Sealed(WalletOwner, bool, Option<u64>),` and
// `Named(Vec<WalletOwner>, bool, Option<u64>),`.
enum EnvelopeSignatures {
    Unnormalized,
    Sealed(WalletOwner, bool),
    Named(Vec<WalletOwner>, bool),
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
// deploy: &Signed<DeployData>,
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5). The replaced lines were
// `) -> (Vec<WalletOwner>, Vec<WalletOwner>, bool, Option<u64>) {`,
// `EnvelopeSignatures::Unnormalized => (Vec::new(), Vec::new(), false, None),`,
// `EnvelopeSignatures::Sealed(process, bare_stack, bound) => {`,
// `(Vec::new(), vec![process], bare_stack, bound)`,
// `EnvelopeSignatures::Named(named, bare_stack, bound) => {` and
// `(named, Vec::new(), bare_stack, bound)`.
fn envelope_signatures(deploy: &DeployEnvelope) -> (Vec<WalletOwner>, Vec<WalletOwner>, bool) {
    match classify_envelope(deploy) {
        EnvelopeSignatures::Unnormalized => (Vec::new(), Vec::new(), false),
        EnvelopeSignatures::Sealed(process, bare_stack) => (Vec::new(), vec![process], bare_stack),
        EnvelopeSignatures::Named(named, bare_stack) => (named, Vec::new(), bare_stack),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the envelope's term and its
// normalizer environment replace the legacy deploy's. The estimate itself is step 5. The
// replaced lines were `fn classify_envelope(deploy: &Signed<DeployData>) -> EnvelopeSignatures {`,
// `let Some(term) = normalizer_env_from_deploy(deploy)`,
// `.and_then(|env| Compiler::source_to_adt_with_normalizer_env(&deploy.data.term, env).ok())`
// and `let bound = DeltaEstimate::of_source(&term, deploy.data.term.len() as u64).bound();`.
fn classify_envelope(deploy: &DeployEnvelope) -> EnvelopeSignatures {
    let source = &deploy.body().term;
    let Some(term) = normalizer_env_from_envelope(deploy)
        .ok()
        .and_then(|env| Compiler::source_to_adt_with_normalizer_env(source, env).ok())
    else {
        return EnvelopeSignatures::Unnormalized;
    };
    let bare_stack = has_bare_stack(&term);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the branch meter
    // estimates the envelope (S1). The replaced lines were
    // `let bound = DeltaEstimate::of_source(&term, source.len() as u64).bound();`,
    // `Some(process) => EnvelopeSignatures::Sealed(process, bare_stack, bound),` and
    // `None => EnvelopeSignatures::Named(named_owners(&term), bare_stack, bound),`.
    match self_sealed_envelope(&term) {
        Some(process) => EnvelopeSignatures::Sealed(process, bare_stack),
        None => EnvelopeSignatures::Named(named_owners(&term), bare_stack),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the commitments are checked
// 256-bit sums, so a sum that leaves the token range is an error. The replaced lines were
// `) -> Vec<(WalletOwner, Reservation)> {`, `visible: gate.committed_through(i, &wallet),`
// and `(owner, reservation)`.
fn reservations(
    gate: &GateOutcome,
    input: &GateInput,
    i: usize,
) -> Result<Vec<(WalletOwner, Reservation)>, CasperError> {
    input
        .paying_wallets()
        .into_iter()
        .map(|owner| {
            let wallet = wallet_channel_id(&owner);
            let visible = gate
                .committed_through(i, &wallet)
                .ok_or_else(|| invalid("the commitments on a wallet pass the token range"))?;
            let reservation = Reservation {
                visible,
                held: gate.table.committed(&wallet),
            };
            Ok((owner, reservation))
        })
        .collect()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the meter's
// contract bounds the run, so Greg's run limit leaves (S1). The function was:
// fn run_limit(committed: u64) -> Result<i64, CasperError> {
//     i64::try_from(committed).map_err(|_| invalid("the committed bound passes i64"))
// }

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5; option A): the cells
// of a run are a shared `CellStore`, so that the replay can give the native environment's cells.
// The replaced lines were `fn runtime_cells(runtime: &RhoRuntimeImpl) -> Result<HotStoreCells,
// CasperError> {` and `.map(HotStoreCells)`.
fn runtime_cells(runtime: &RhoRuntimeImpl) -> Result<Arc<dyn CellStore>, CasperError> {
    runtime
        .reducer
        .space
        .hot_store()
        .map(|store| Arc::new(HotStoreCells(store)) as Arc<dyn CellStore>)
        .ok_or_else(|| invalid("the runtime's space has no native REV layer"))
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5; option A): the changes
// of a run for Greg's merge, which `runtime_cells(..).0.changes()` read before.
fn runtime_changes(
    runtime: &RhoRuntimeImpl,
) -> Result<Vec<HotStoreAction<Par, BindPattern, ListParWithRandom, TaggedContinuation>>, CasperError>
{
    runtime
        .reducer
        .space
        .hot_store()
        .map(|store| store.changes())
        .ok_or_else(|| invalid("the runtime's space has no native REV layer"))
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5; option A). The line
// was `cells: &HotStoreCells,`.
fn hold(
    cells: &dyn CellStore,
    reservations: &[(WalletOwner, Reservation)],
) -> Result<(), CasperError> {
    for (owner, reservation) in reservations {
        set_reservation(cells, owner, *reservation)
            .map_err(|e| invalid(format!("reservation: {e}")))?;
    }
    Ok(())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5; option A). The line
// was `cells: &HotStoreCells,`.
fn release(
    cells: &dyn CellStore,
    reservations: &[(WalletOwner, Reservation)],
) -> Result<(), CasperError> {
    for (owner, _) in reservations {
        clear_reservation(cells, owner).map_err(|e| invalid(format!("reservation: {e}")))?;
    }
    Ok(())
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the key of a wallet's
// outflows of one token kind, `wallet_channel_id_of(owner, kind)` (section 4).
type OutflowKey = Vec<u8>;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the free amount of a
// wallet at the block's pre-state, per token kind (section 4).
trait OutflowReader: Sync {
    fn free(&self, owner: &WalletOwner, kind: &TokenKind) -> Result<U256, CasperError>;
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the pre-state reader of the
// block, shared by the block's purses and the Decision 49 room.
struct SharedReader(Arc<StoreReader>);

impl WalletReader for SharedReader {
    fn balance(&self, owner: &WalletOwner) -> Result<U256, CasperError> { self.0.balance(owner) }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): REV is free above the
// block's commitments (`BlockPurses::free`); another kind is free up to its balance at the
// pre-state, because the gate commits REV only (section 4).
struct PreStateOutflows {
    purses: Arc<BlockPurses>,
    reader: Arc<StoreReader>,
}

impl PreStateOutflows {
    fn new(reader: Arc<StoreReader>, table: super::gate::CommitmentTable) -> Self {
        PreStateOutflows {
            purses: Arc::new(BlockPurses::new(
                Box::new(SharedReader(Arc::clone(&reader))),
                table,
            )),
            reader,
        }
    }
}

impl OutflowReader for PreStateOutflows {
    fn free(&self, owner: &WalletOwner, kind: &TokenKind) -> Result<U256, CasperError> {
        match kind.is_rev() {
            true => self.purses.free(owner),
            false => self.reader.kind_balance(owner, kind),
        }
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the room of each wallet and
// kind: its free amount at the pre-state less the owner draws on it, less the moves of the runs
// kept so far (section 4). A wallet's room is read once, when it is first needed.
struct OutflowRoom<'r> {
    reader: &'r dyn OutflowReader,
    draws: BTreeMap<OutflowKey, (WalletOwner, U256)>,
    room: BTreeMap<OutflowKey, (bool, U256)>,
}

impl<'r> OutflowRoom<'r> {
    fn new(
        reader: &'r dyn OutflowReader,
        draws: BTreeMap<OutflowKey, (WalletOwner, U256)>,
    ) -> Self {
        OutflowRoom {
            reader,
            draws,
            room: BTreeMap::new(),
        }
    }

    fn room_of(
        &mut self,
        key: &OutflowKey,
        owner: &WalletOwner,
        kind: &TokenKind,
    ) -> Result<U256, CasperError> {
        if let Some((_, room)) = self.room.get(key) {
            return Ok(*room);
        }
        let free = self.reader.free(owner, kind)?;
        let drawn = self.draws.get(key).map_or(U256::ZERO, |(_, drawn)| *drawn);
        let room = free.checked_sub(drawn).ok_or_else(|| {
            invalid("the owner draws of the block pass the free amount of a wallet")
        })?;
        self.room.insert(key.clone(), (kind.is_rev(), room));
        Ok(room)
    }

    fn admit(
        &mut self,
        moves: &BTreeMap<OutflowKey, (WalletOwner, TokenKind, U256)>,
    ) -> Result<bool, CasperError> {
        let mut left = Vec::with_capacity(moves.len());
        for (key, (owner, kind, amount)) in moves {
            let room = self.room_of(key, owner, kind)?;
            match room.checked_sub(*amount) {
                Some(rest) => left.push(rest),
                None => return Ok(false),
            }
        }
        for ((key, _), rest) in moves.iter().zip(left) {
            if let Some((_, room)) = self.room.get_mut(key) {
                *room = rest;
            }
        }
        Ok(true)
    }

    fn close_room(mut self) -> Result<BTreeMap<[u8; 32], U256>, CasperError> {
        let drawn: Vec<(OutflowKey, WalletOwner)> = self
            .draws
            .iter()
            .map(|(key, (owner, _))| (key.clone(), owner.clone()))
            .collect();
        for (key, owner) in &drawn {
            self.room_of(key, owner, &TokenKind::rev())?;
        }
        let mut close = BTreeMap::new();
        for (key, (rev, room)) in &self.room {
            if *rev {
                let custody: [u8; 32] = key
                    .as_slice()
                    .try_into()
                    .map_err(|_| invalid("a wallet id is not 32 bytes"))?;
                close.insert(custody, *room);
            }
        }
        Ok(close)
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the gross moves out of each
// wallet and kind in a run's journal; a mint has no payer (section 4).
fn gross_moves(
    journal: &[JournalEntry],
) -> Result<BTreeMap<OutflowKey, (WalletOwner, TokenKind, U256)>, CasperError> {
    let mut moves: BTreeMap<OutflowKey, (WalletOwner, TokenKind, U256)> = BTreeMap::new();
    for entry in journal {
        let Some(from) = entry.from.payer() else {
            continue;
        };
        let row = moves
            .entry(wallet_channel_id_of(from, &entry.kind))
            .or_insert_with(|| (from.clone(), entry.kind.clone(), U256::ZERO));
        row.2 = row
            .2
            .checked_add(entry.amount)
            .ok_or_else(|| invalid("the moves out of a wallet pass the token range"))?;
    }
    Ok(moves)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the owner draws of every
// admitted run, kept or not, per purse; a certificate overrun draws nothing (section 4).
fn block_owner_draws(
    effects: &[EnvelopeEffect],
    admitted: &[bool],
) -> Result<BTreeMap<OutflowKey, (WalletOwner, U256)>, CasperError> {
    let mut draws: BTreeMap<OutflowKey, (WalletOwner, U256)> = BTreeMap::new();
    for (effect, admitted) in effects.iter().zip(admitted) {
        if !*admitted || effect.run.failure == Some(RunFailure::Certificate) {
            continue;
        }
        for (wallet, draw) in &effect.run.metered.owner_draws {
            let amount = draw
                .rev()
                .ok_or_else(|| invalid("an owner draw passes the token range"))?;
            let row = draws
                .entry(wallet.clone())
                .or_insert_with(|| (draw.owner.clone(), U256::ZERO));
            row.1 = row
                .1
                .checked_add(amount)
                .ok_or_else(|| invalid("the owner draws on a wallet pass the token range"))?;
        }
    }
    Ok(draws)
}

pub struct BlockExecutor {
    envelopes: EnvelopeExecutor,
    runtime_manager: Arc<RuntimeManager>,
    slashes: Arc<dyn SlashSource>,
    conservation: Option<Arc<Conservation>>,
}

impl BlockExecutor {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6, 11 and 17; step 5): the
    // close runs metered in the owner-only mode of the branch meter, with the holds of its close
    // budgets: the REV room that the Decision 49 scan left, or the free amount of a wallet that no
    // run touched (S7, S7b). Play and replay configure it alike. Without a meter policy the close
    // runs as before and records no phlo. The replaced function was:
    // async fn close_gate(
    //     &self,
    //     pre_root: &StateHash,
    //     executed: &ExecutedBlock,
    //     replay: bool,
    // ) -> Result<SystemGate, CasperError> {
    //     let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
    //     let purses = Arc::new(BlockPurses::new(
    //         Box::new(reader),
    //         executed.gate.table.clone(),
    //     ));
    //     let funding: Arc<dyn Funding> =
    //         CloseFunding::new(purses, executed.metered.iter().map(|m| &m.held));
    //     let meter = match replay {
    //         true => MembraneMeter::replay(funding),
    //         false => MembraneMeter::play(funding),
    //     };
    //     Ok(SystemGate {
    //         funding: Some(meter),
    //         close_phlo: Arc::default(),
    //     })
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the close
    // budgets carry the block's close handle, `CloseHandle::Play` in play and
    // `CloseHandle::Replay` in replay (lanes/CO requests-for-S5C.md, "Plumbing", items 1-3). It
    // was:
    // async fn close_gate(
    //     &self,
    //     pre_root: &StateHash,
    //     executed: &ExecutedBlock,
    // ) -> Result<SystemGate, CasperError> {
    // and, after the reader and the purses,
    // let holds = Arc::new(CloseBudgets::new(executed.close_room.clone(), purses));
    async fn close_gate(
        &self,
        pre_root: &StateHash,
        executed: &ExecutedBlock,
        close_order: CloseHandle,
    ) -> Result<SystemGate, CasperError> {
        let Some(policy) = self.envelopes.meter_policy(pre_root).await? else {
            return Ok(SystemGate::default());
        };
        let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
        let purses = Arc::new(BlockPurses::new(
            Box::new(reader),
            executed.gate.table.clone(),
        ));
        let holds = Arc::new(
            CloseBudgets::new(executed.close_room.clone(), purses).with_close_order(close_order),
        );
        Ok(SystemGate {
            close: Some(CloseMeter::new(policy, holds)),
            close_phlo: Arc::default(),
        })
    }

    pub fn new(runtime_manager: Arc<RuntimeManager>, workers: usize) -> Self {
        BlockExecutor {
            envelopes: EnvelopeExecutor::new(Arc::clone(&runtime_manager), workers),
            runtime_manager,
            slashes: Arc::new(NoSlashing),
            conservation: None,
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the meter policy
    // that the engine reads from the approved block (S1).
    pub fn with_meter_source(mut self, meter: MeterSource) -> Self {
        self.envelopes = self.envelopes.with_meter_source(meter);
        self
    }

    pub async fn void_before_runs(
        &self,
        block: &BlockMessage,
    ) -> Result<Option<VoidReason>, CasperError> {
        if !self.slashes.slashes(block)?.is_empty() {
            return Ok(Some(VoidReason::SlashRecords));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): a
        // protocol-6 body carries v6.1 envelopes, and a body deploy that is not one is
        // unreadable. The replaced line was
        // `if gate_inputs(block.body.deploys.iter().map(|p| &p.deploy)).is_err() {`.
        let Ok(envelopes) = body_envelopes(block) else {
            return Ok(Some(VoidReason::UnreadableTerms));
        };
        if gate_inputs(envelopes.into_iter()).is_err() {
            return Ok(Some(VoidReason::UnreadableTerms));
        }
        Ok(None)
    }

    pub async fn execute_timed(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
    ) -> Result<(BlockRecord, BlockTimings), CasperError> {
        self.execute_prior(pre_root, block, &Prior::new()).await
    }

    pub async fn execute_prior(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
        prior: &Prior,
    ) -> Result<(BlockRecord, BlockTimings), CasperError> {
        if let Some(reason) = self.void_before_runs(block).await? {
            return Ok((
                BlockRecord::voided(
                    block.block_hash.clone(),
                    pre_root.clone(),
                    &envelope_ids(block),
                    reason,
                ),
                BlockTimings::default(),
            ));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3). The
        // replaced lines were `let envelopes = block.body.deploys.iter()` and
        // `.map(|processed| processed.deploy.clone()).collect();`.
        let envelopes = body_envelopes(block)
            .map_err(invalid)?
            .into_iter()
            .cloned()
            .collect();
        let executed = self
            .envelopes
            .execute_held(pre_root, envelopes, block_data(block), prior)
            .await?;
        let started = std::time::Instant::now();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5). The line was
        // `let gate = self.close_gate(pre_root, &executed, false).await?;`.
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): play's
        // close appends each journal-closed cell step to the block's close order. It was:
        // let gate = self.close_gate(pre_root, &executed).await?;
        let close_order = Arc::new(CloseOrder::new());
        let gate = self
            .close_gate(
                pre_root,
                &executed,
                CloseHandle::Play(Arc::clone(&close_order)),
            )
            .await?;
        let close_phlo = gate.close_phlo.clone();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
        // R-10): the close's meter, whose firings are block tag 22.
        let close_meter = gate.close.clone();
        let closed = self
            .runtime_manager
            .compute_state_gated(
                &executed.settled_root,
                vec![],
                vec![close_block(block)],
                block_data(block),
                None,
                Some(gate),
            )
            .await;
        let (post_root, _, system_deploys) = closed?;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): after the
        // close's evaluation, a broken invariant of the close order is a bug and the block is not
        // made; the order of play is block tag 23, which a failed close keeps too.
        close_order
            .outcome()
            .map_err(|error| CasperError::InterpreterError(error.into()))?;
        let close_order = close_order.entries();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
        // R-10): the firings that finished in the close are block tag 22, which a failed close
        // keeps too.
        let close_firings = close_meter
            .as_ref()
            .map_or_else(Vec::new, CloseMeter::firings);
        if let Some(failed) = system_deploys
            .iter()
            .find(|deploy| traced_close_failure(deploy))
        {
            tracing::warn!(
                target: "f1r3fly.v6",
                block = %hex::encode(&block.block_hash),
                failure = ?failed,
                "the close failed; the block is void for reason (d)"
            );
            let record = BlockRecord::new(
                block.block_hash.clone(),
                pre_root.clone(),
                executed.mid_root.clone(),
                pre_root.clone(),
                entries(&executed),
                vec![failed.clone()],
            )
            .and_then(|record| record.with_gate(executed.gate.entries.clone()))
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a).
            .and_then(|record| record.with_close_order(close_order))
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
            // R-10).
            .and_then(|record| record.with_close_firings(close_firings))
            .map(|record| {
                record
                    .with_settlement(executed.settlement.clone())
                    .with_failed_close()
            })
            .map_err(CasperError::RuntimeError)?;
            return Ok((record, BlockTimings::default()));
        }
        let close_block_time = started.elapsed();
        let started = std::time::Instant::now();
        self.audit(block, &executed.settlement, &post_root).await;
        let audit = started.elapsed();
        let started = std::time::Instant::now();
        let record = BlockRecord::new(
            block.block_hash.clone(),
            pre_root.clone(),
            executed.mid_root.clone(),
            post_root,
            entries(&executed),
            system_deploys,
        )
        .and_then(|record| record.with_gate(executed.gate.entries.clone()))
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a).
        .and_then(|record| record.with_close_order(close_order))
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
        // R-10).
        .and_then(|record| record.with_close_firings(close_firings))
        .map(|record| {
            record
                .with_settlement(executed.settlement.clone())
                .with_close_phlo(close_phlo.lock().unwrap_or(0))
        })
        .map_err(CasperError::RuntimeError)?;
        let timings = BlockTimings {
            envelopes: executed.timings,
            close_block: close_block_time,
            audit,
            record: started.elapsed(),
        };
        Ok((record, timings))
    }

    pub fn with_conservation(mut self, conservation: Arc<Conservation>) -> Self {
        self.conservation = Some(conservation);
        self
    }

    async fn audit(&self, block: &BlockMessage, settlement: &Settlement, post_root: &StateHash) {
        let Some(conservation) = &self.conservation else {
            return;
        };
        if let Err(error) = conservation
            .after_block(&self.runtime_manager, block, settlement, post_root)
            .await
        {
            tracing::error!(
                target: "f1r3fly.v6",
                block = %hex::encode(&block.block_hash),
                %error,
                "v6 conservation audit could not read the post-state"
            );
        }
    }

    pub fn with_slash_source(mut self, slashes: Arc<dyn SlashSource>) -> Self {
        self.slashes = slashes;
        self
    }

    pub fn with_boxcar(mut self, boxcar: Boxcar) -> Self {
        self.envelopes = self.envelopes.with_boxcar(boxcar);
        self
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the outcome follows
// the order of the design (`meter::outcome`, S5), and Greg's heuristic `own_cells + compute_phlo
// >= delta` is removed. Each entry records the run's evidence. The replaced functions were:
// fn outcome(
//     admitted: bool,
//     exhausted: bool,
//     failed: bool,
//     overdrawn: bool,
//     merged: bool,
// ) -> EnvelopeOutcome {
//     if !admitted {
//         return EnvelopeOutcome::NotRun;
//     }
//     if overdrawn && !failed {
//         return EnvelopeOutcome::Overdrawn;
//     }
//     if failed && exhausted {
//         return EnvelopeOutcome::Exhausted;
//     }
//     match (failed, merged) {
//         (true, _) => EnvelopeOutcome::UserFailure,
//         (false, true) => EnvelopeOutcome::Completed,
//         (false, false) => EnvelopeOutcome::Conflicted,
//     }
// }
//
// fn entries(executed: &ExecutedBlock) -> Vec<RecordEntry> {
//     executed
//         .runs
//         .iter()
//         .zip(&executed.merged)
//         .zip(&executed.overdrawn)
//         .zip(&executed.gate.entries)
//         .zip(&executed.footprints)
//         .zip(&executed.surfaces)
//         .zip(&executed.work)
//         .map(
//             // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6): the record no longer
//             // holds Greg's work cells. The replaced binding was `work`.
//             |((((((run, merged), overdrawn), gate), footprint), surfaces), _work)| RecordEntry {
//                 // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6): the
//                 // entry is keyed by DeployIdV6 and records the stored-byte phlo; Greg's surface
//                 // cells leave the record. The exhaustion test still reads Greg's surfaces until
//                 // step 5. The replaced lines were `envelope_id: run.envelope_sig.clone(),`,
//                 // `&& own_cells(surfaces, &run.envelope_sig)`,
//                 // `.saturating_add(run.compute_phlo)`, `compute_phlo: run.compute_phlo,`,
//                 // `surfaces: surfaces.clone(),` and `work: work.clone(),`.
//                 executed: ExecutedEnvelope {
//                     envelope_id: run.deploy_id,
//                     outcome: outcome(
//                         gate.admitted(),
//                         gate.delta > 0
//                             && own_cells(surfaces, run.deploy_id.as_ref())
//                                 .saturating_add(run.byte_phlo)
//                                 >= gate.delta,
//                         run.failed,
//                         *overdrawn,
//                         *merged,
//                     ),
//                     comm_phlo: run.comm_phlo,
//                     byte_phlo: run.byte_phlo,
//                     user_log: run.user_log.clone(),
//                     footprint: footprint.clone(),
//                 },
//             },
//         )
//         .collect()
// }
fn entries(executed: &ExecutedBlock) -> Vec<RecordEntry> {
    let mut entries = Vec::with_capacity(executed.runs.len());
    for ((run, outcome), footprint) in executed
        .runs
        .iter()
        .zip(&executed.outcomes)
        .zip(&executed.footprints)
    {
        entries.push(RecordEntry {
            executed: ExecutedEnvelope {
                envelope_id: run.deploy_id,
                outcome: *outcome,
                comm_phlo: run.comm_phlo,
                byte_phlo: run.byte_phlo,
                user_log: run.user_log.clone(),
                footprint: footprint.clone(),
                evidence: run.metered.evidence.clone(),
            },
        });
    }
    entries
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a block's envelopes are named by
// their DeployIdV6. The replaced lines were
// `fn envelope_ids(block: &BlockMessage) -> Vec<prost::bytes::Bytes> {` and
// `.map(|d| d.deploy.sig.clone())`.
fn envelope_ids(block: &BlockMessage) -> Vec<DeployIdV6> { body_deploy_ids(&block.body.deploys) }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): the v6.1
// envelopes of a protocol-6 block body.
pub(crate) fn body_envelopes(block: &BlockMessage) -> Result<Vec<&DeployEnvelope>, String> {
    let mut envelopes = Vec::with_capacity(block.body.deploys.len());
    for deploy in &block.body.deploys {
        envelopes.push(body_envelope(deploy)?);
    }
    Ok(envelopes)
}

fn traced_close_failure(
    deploy: &models::rust::casper::protocol::casper_message::ProcessedSystemDeploy,
) -> bool {
    matches!(
        deploy,
        models::rust::casper::protocol::casper_message::ProcessedSystemDeploy::Failed { error_msg, .. }
            if error_msg.starts_with(crate::rust::rholang::runtime::CLOSE_FAILED_PREFIX)
    )
}

fn close_failed(error: &CasperError) -> bool {
    use crate::rust::util::rholang::system_deploy_user_error::SystemDeployPlatformFailure;
    matches!(
        error,
        CasperError::SystemRuntimeError(
            SystemDeployPlatformFailure::UnexpectedSystemErrors(_)
                | SystemDeployPlatformFailure::ConsumeFailed
        )
    )
}

fn mismatch(what: &str) -> CasperError {
    CasperError::RuntimeError(format!("v6 record replay mismatch: {what}"))
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): the
// replay of a record, moved from `replay_after`, which classifies its error.
impl BlockExecutor {
    async fn replay_record(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
        prior: &Prior,
    ) -> Result<StateHash, CasperError> {
        if record.target() != &block.block_hash {
            return Err(mismatch("the record executes another block"));
        }
        let predicted = self.void_before_runs(block).await?;
        match (record.void_reason(), predicted) {
            (Some(recorded), Some(predicted)) if recorded == predicted => {
                let expected = BlockRecord::voided(
                    block.block_hash.clone(),
                    record.pre_root().clone(),
                    &envelope_ids(block),
                    predicted,
                );
                if *record != expected {
                    return Err(mismatch("the void record"));
                }
                return Ok(record.pre_root().clone());
            }
            (None, None) | (Some(VoidReason::CloseFailed), None) => {}
            (Some(recorded), _) => {
                return Err(mismatch(&format!(
                    "the record is void for reason ({}), and the block is not",
                    recorded.label()
                )))
            }
            (None, Some(predicted)) => {
                return Err(mismatch(&format!(
                    "the block is void for reason ({}), and the record is not",
                    predicted.label()
                )))
            }
        }
        let recorded = record.executed();
        if recorded.len() != block.body.deploys.len() {
            return Err(mismatch("the record does not cover the block's envelopes"));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6): the envelope
        // order is checked by DeployIdV6, and the recorded run carries its stored-byte phlo. The
        // replaced lines were `let processed = block.body.deploys.iter().zip(&recorded)`,
        // `if envelope.deploy.sig != entry.envelope_id {`, `Ok(ProcessedDeploy {`,
        // `deploy: envelope.deploy.clone(),` and `cost: PCost { cost: entry.compute_phlo },`.
        let envelopes = body_envelopes(block).map_err(|e| mismatch(&e))?;
        let processed = envelopes
            .into_iter()
            .zip(&recorded)
            .map(|(envelope, entry)| {
                match super::run::envelope_deploy_id(envelope) {
                    Ok(deploy_id) if deploy_id == entry.envelope_id => {}
                    _ => return Err(mismatch("envelope order")),
                }
                Ok(ProcessedEnvelope {
                    envelope: envelope.clone(),
                    byte_phlo: entry.byte_phlo,
                    deploy_log: entry.user_log.clone(),
                    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step
                    // 5): every failure class of the meter fails the run (S5). The line was
                    // `EnvelopeOutcome::UserFailure | EnvelopeOutcome::Exhausted`.
                    is_failed: matches!(
                        entry.outcome,
                        EnvelopeOutcome::UserFailure
                            | EnvelopeOutcome::Exhausted
                            | EnvelopeOutcome::CertificateOverrun
                            | EnvelopeOutcome::FiringExhausted
                    ),
                    system_deploy_error: None,
                    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5,
                    // part 3b): the native replay of the run reads the evidence of its entry.
                    evidence: entry.evidence.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let replayed = self
            .envelopes
            .replay_held(
                record.pre_root(),
                processed,
                record.gate(),
                block_data(block),
                prior,
                // Added by the ca-canary merge of 2026-11-28 (D.1, scope D): consensus replay logs
                // nothing.
                Vec::new(),
            )
            .await?;
        if entries(&replayed) != record.entries() {
            return Err(mismatch("envelope outcomes or counts"));
        }
        if replayed.mid_root != *record.mid_root() {
            return Err(mismatch("user-phase root"));
        }
        if record.settlement() != Some(&replayed.settlement) {
            return Err(mismatch("the settled charges"));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5). The line was
        // `let gate = self.close_gate(record.pre_root(), &replayed, true).await?;`.
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the turns
        // of the close replay come from block tag 23, and a record whose tag 23 does not decode
        // differs. One `Arc<CloseTurns>` is the close handle and the evaluation progress of the
        // close replay (C1). It was:
        // let gate = self.close_gate(record.pre_root(), &replayed).await?;
        let turns = Arc::new(
            CloseTurns::from_entries(record.close_order())
                .map_err(|error| mismatch(&format!("the close order: {error}")))?,
        );
        let gate = self
            .close_gate(
                record.pre_root(),
                &replayed,
                CloseHandle::Replay(Arc::clone(&turns)),
            )
            .await?;
        let close_phlo = gate.close_phlo.clone();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
        // R-10): the close's meter, whose firings replay compares with block tag 22.
        let close_meter = gate.close.clone();
        let replayed_close = self
            .runtime_manager
            .replay_compute_state_gated(
                &replayed.settled_root,
                vec![],
                record.system_deploys().to_vec(),
                &block_data(block),
                None,
                false,
                Some(gate),
            )
            .await;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a; refinement
        // 1): the close order's outcome is read before the void reason. A stall, a broken invariant
        // or a list that is not consumed is a close-order mismatch, so it never passes as a failed
        // close. An availability error of this node keeps its class (revision 2, section 4, check
        // 8).
        match (&replayed_close, turns.outcome()) {
            (Err(error), _) if error.is_availability() => {}
            (_, Err(error)) => return Err(mismatch(&format!("the close order: {error}"))),
            (_, Ok(())) => {}
        }
        // Changed by the ca-canary merge of 2026-11-30 (F-1; FX-20 D1): an accepted (d) close
        // replays with the close cost 0 that its record carries. The close meter writes the phlo
        // of its window before the close fails, and the partial cost of a failed close is not a
        // stable value to check. It was:
        // let post_root = match (record.void_reason(), replayed_close) {
        //     (Some(VoidReason::CloseFailed), Err(error)) if close_failed(&error) => {
        //         record.pre_root().clone()
        //     }
        //     (Some(VoidReason::CloseFailed), Err(error)) => return Err(error),
        //     (Some(VoidReason::CloseFailed), Ok(_)) => {
        //         return Err(mismatch(
        //             "the record is void for reason (d), and the close runs",
        //         ))
        //     }
        //     (_, replayed_close) => replayed_close?,
        // };
        // if post_root != *record.post_root() {
        //     return Err(mismatch("post-state root"));
        // }
        // if close_phlo.lock().unwrap_or(0) != record.close_phlo() {
        //     return Err(mismatch("the close's cost"));
        // }
        let (post_root, replayed_close_phlo) = match (record.void_reason(), replayed_close) {
            (Some(VoidReason::CloseFailed), Err(error)) if close_failed(&error) => {
                (record.pre_root().clone(), 0)
            }
            (Some(VoidReason::CloseFailed), Err(error)) => return Err(error),
            (Some(VoidReason::CloseFailed), Ok(_)) => {
                return Err(mismatch(
                    "the record is void for reason (d), and the close runs",
                ))
            }
            (_, replayed_close) => (replayed_close?, close_phlo.lock().unwrap_or(0)),
        };
        if post_root != *record.post_root() {
            return Err(mismatch("post-state root"));
        }
        if replayed_close_phlo != record.close_phlo() {
            return Err(mismatch("the close's cost"));
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
        // R-10): the firings that finished in the replayed close, as a sorted multiset, are the
        // firings of tag 22, for a failed close too.
        if close_meter
            .as_ref()
            .map_or_else(Vec::new, CloseMeter::firings)
            != record.close_firings()
        {
            return Err(mismatch("the close's firings"));
        }
        self.audit(block, &replayed.settlement, &post_root).await;
        Ok(post_root)
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 4, steps
// 3-6; review decision F2): the replayed runs of a block report, with the gate of the block's
// close. The reporter replays the system deploys with `gate` from `settled_root`, and
// `report_record_close` checks the result as `replay_record` does.
pub struct ReportedRuns {
    pub settled_root: StateHash,
    pub gate: SystemGate,
    turns: Arc<CloseTurns>,
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the two halves of
// the record replay of a block report. They make the comparisons of `replay_record`, in its order,
// with three differences: each run logs to its reporting logger; the system deploys replay on the
// reporting runtime, which takes no consensus permit and saves no mergeable channels
// (`RhoReporterCasper::trace_v6`); and no audit runs. A record that is void before its runs
// (SlashRecords, UnreadableTerms) ran no entries and gives `None`. A CloseFailed record replays its
// runs.
impl BlockExecutor {
    async fn report_record_runs(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
        prior: &Prior,
        loggers: Vec<Option<RhoSpaceLogger>>,
    ) -> Result<Option<ReportedRuns>, CasperError> {
        if record.target() != &block.block_hash {
            return Err(mismatch("the record executes another block"));
        }
        let predicted = self.void_before_runs(block).await?;
        match (record.void_reason(), predicted) {
            (Some(recorded), Some(predicted)) if recorded == predicted => {
                let expected = BlockRecord::voided(
                    block.block_hash.clone(),
                    record.pre_root().clone(),
                    &envelope_ids(block),
                    predicted,
                );
                return match *record == expected {
                    true => Ok(None),
                    false => Err(mismatch("the void record")),
                };
            }
            (None, None) | (Some(VoidReason::CloseFailed), None) => {}
            (Some(recorded), _) => {
                return Err(mismatch(&format!(
                    "the record is void for reason ({}), and the block is not",
                    recorded.label()
                )))
            }
            (None, Some(predicted)) => {
                return Err(mismatch(&format!(
                    "the block is void for reason ({}), and the record is not",
                    predicted.label()
                )))
            }
        }
        let recorded = record.executed();
        if recorded.len() != block.body.deploys.len() {
            return Err(mismatch("the record does not cover the block's envelopes"));
        }
        let envelopes = body_envelopes(block).map_err(|e| mismatch(&e))?;
        let processed = envelopes
            .into_iter()
            .zip(&recorded)
            .map(|(envelope, entry)| {
                match super::run::envelope_deploy_id(envelope) {
                    Ok(deploy_id) if deploy_id == entry.envelope_id => {}
                    _ => return Err(mismatch("envelope order")),
                }
                Ok(ProcessedEnvelope {
                    envelope: envelope.clone(),
                    byte_phlo: entry.byte_phlo,
                    deploy_log: entry.user_log.clone(),
                    is_failed: matches!(
                        entry.outcome,
                        EnvelopeOutcome::UserFailure
                            | EnvelopeOutcome::Exhausted
                            | EnvelopeOutcome::CertificateOverrun
                            | EnvelopeOutcome::FiringExhausted
                    ),
                    system_deploy_error: None,
                    evidence: entry.evidence.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let replayed = self
            .envelopes
            .replay_held(
                record.pre_root(),
                processed,
                record.gate(),
                block_data(block),
                prior,
                loggers,
            )
            .await?;
        if entries(&replayed) != record.entries() {
            return Err(mismatch("envelope outcomes or counts"));
        }
        if replayed.mid_root != *record.mid_root() {
            return Err(mismatch("user-phase root"));
        }
        if record.settlement() != Some(&replayed.settlement) {
            return Err(mismatch("the settled charges"));
        }
        let turns = Arc::new(
            CloseTurns::from_entries(record.close_order())
                .map_err(|error| mismatch(&format!("the close order: {error}")))?,
        );
        let gate = self
            .close_gate(
                record.pre_root(),
                &replayed,
                CloseHandle::Replay(Arc::clone(&turns)),
            )
            .await?;
        Ok(Some(ReportedRuns {
            settled_root: replayed.settled_root,
            gate,
            turns,
        }))
    }

    fn report_record_close(
        &self,
        record: &BlockRecord,
        runs: ReportedRuns,
        replayed_close: Result<StateHash, CasperError>,
    ) -> Result<StateHash, CasperError> {
        let ReportedRuns { gate, turns, .. } = runs;
        match (&replayed_close, turns.outcome()) {
            (Err(error), _) if error.is_availability() => {}
            (_, Err(error)) => return Err(mismatch(&format!("the close order: {error}"))),
            (_, Ok(())) => {}
        }
        // Changed by the ca-canary merge of 2026-11-30 (F-1; FX-20 D1): as in `replay_record`, an
        // accepted (d) close reports with the close cost 0 that its record carries. It was:
        // let post_root = match (record.void_reason(), replayed_close) {
        //     (Some(VoidReason::CloseFailed), Err(error)) if close_failed(&error) => {
        //         record.pre_root().clone()
        //     }
        //     (Some(VoidReason::CloseFailed), Err(error)) => return Err(error),
        //     (Some(VoidReason::CloseFailed), Ok(_)) => {
        //         return Err(mismatch(
        //             "the record is void for reason (d), and the close runs",
        //         ))
        //     }
        //     (_, replayed_close) => replayed_close?,
        // };
        // if post_root != *record.post_root() {
        //     return Err(mismatch("post-state root"));
        // }
        // if gate.close_phlo.lock().unwrap_or(0) != record.close_phlo() {
        //     return Err(mismatch("the close's cost"));
        // }
        let (post_root, replayed_close_phlo) = match (record.void_reason(), replayed_close) {
            (Some(VoidReason::CloseFailed), Err(error)) if close_failed(&error) => {
                (record.pre_root().clone(), 0)
            }
            (Some(VoidReason::CloseFailed), Err(error)) => return Err(error),
            (Some(VoidReason::CloseFailed), Ok(_)) => {
                return Err(mismatch(
                    "the record is void for reason (d), and the close runs",
                ))
            }
            (_, replayed_close) => (replayed_close?, gate.close_phlo.lock().unwrap_or(0)),
        };
        if post_root != *record.post_root() {
            return Err(mismatch("post-state root"));
        }
        if replayed_close_phlo != record.close_phlo() {
            return Err(mismatch("the close's cost"));
        }
        if gate
            .close
            .as_ref()
            .map_or_else(Vec::new, CloseMeter::firings)
            != record.close_firings()
        {
            return Err(mismatch("the close's firings"));
        }
        Ok(post_root)
    }
}

#[async_trait]
impl ExecutionBackend for BlockExecutor {
    type Record = BlockRecord;

    async fn execute(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
    ) -> Result<BlockRecord, CasperError> {
        self.execute_after(pre_root, block, &Prior::new()).await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): the
    // replay runs the record, and `replay_after` classifies the error. The line was
    // `self.replay_after(record, block, &Prior::new()).await`.
    async fn replay(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
    ) -> Result<StateHash, CasperError> {
        self.replay_record(record, block, &Prior::new()).await
    }

    async fn execute_after(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
        prior: &Prior,
    ) -> Result<BlockRecord, CasperError> {
        self.execute_prior(pre_root, block, prior)
            .await
            .map(|(record, _)| record)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1 and
    // the review of the recording-format design): every replay error is classified, so a missing
    // root or block on this node is a `Fault` and any other error is `Differs`. The body moved to
    // `replay_record`. The line was `) -> Result<StateHash, CasperError> {`.
    async fn replay_after(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
        prior: &Prior,
    ) -> Result<StateHash, ReplayFailureV6> {
        self.replay_record(record, block, prior)
            .await
            .map_err(ReplayFailureV6::classify)
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; review decision F2): the record
    // replay of a block report.
    async fn report_runs(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
        prior: &Prior,
        loggers: Vec<Option<RhoSpaceLogger>>,
    ) -> Result<Option<ReportedRuns>, CasperError> {
        self.report_record_runs(record, block, prior, loggers).await
    }

    async fn report_close(
        &self,
        record: &BlockRecord,
        runs: ReportedRuns,
        replayed_close: Result<StateHash, CasperError>,
    ) -> Result<StateHash, CasperError> {
        self.report_record_close(record, runs, replayed_close)
    }
}

#[cfg(test)]
mod tests {
    use models::rust::casper::protocol::casper_message::{CommEvent, ConsumeEvent, ProduceEvent};
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5, design section 6): the
    // property test of the Decision 49 room against the model's kept runs.
    use proptest::prelude::*;

    use super::*;

    fn produce() -> ProduceEvent {
        ProduceEvent {
            channels_hash: Default::default(),
            hash: Default::default(),
            persistent: false,
            times_repeated: 0,
            is_deterministic: true,
            output_value: Vec::new(),
            failed: false,
        }
    }

    fn consume() -> ConsumeEvent {
        ConsumeEvent {
            channels_hashes: Vec::new(),
            hash: Default::default(),
            persistent: false,
        }
    }

    fn comm() -> CommEvent {
        CommEvent {
            consume: consume(),
            produces: vec![produce()],
            peeks: Vec::new(),
        }
    }

    #[test]
    fn comm_count_counts_only_comm_events() {
        let log = vec![
            Event::Produce(produce()),
            Event::Comm(comm()),
            Event::Consume(consume()),
            Event::Comm(comm()),
        ];
        assert_eq!(comm_count(&log), 2);
        assert_eq!(comm_count(&[]), 0);
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): a pre-state reader with
    // a fixed free amount per wallet and kind (section 4).
    struct Free(BTreeMap<OutflowKey, U256>);

    impl OutflowReader for Free {
        fn free(&self, owner: &WalletOwner, kind: &TokenKind) -> Result<U256, CasperError> {
            Ok(self
                .0
                .get(&wallet_channel_id_of(owner, kind))
                .copied()
                .unwrap_or(U256::ZERO))
        }
    }

    fn owner(n: u8) -> WalletOwner { WalletOwner::Unforgeable(vec![n; 32]) }

    fn amount(n: u64) -> U256 { U256::from_u64(n) }

    fn moved(kind: &TokenKind, from: &WalletOwner, to: &WalletOwner, n: u64) -> JournalEntry {
        JournalEntry {
            kind: kind.clone(),
            from: rholang::rust::interpreter::accounting::rev_stack::journal::Source::Wallet(
                from.clone(),
            ),
            to: to.clone(),
            amount: amount(n),
        }
    }

    fn transfer(from: &WalletOwner, to: &WalletOwner, n: u64) -> JournalEntry {
        moved(&TokenKind::rev(), from, to, n)
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): a run is kept only if
    // every gross move fits its wallet's room, and a run that does not fit moves nothing (section
    // 4, `FitMoves`).
    #[test]
    fn a_run_whose_moves_do_not_fit_the_room_is_refused_whole() {
        let (a, b) = (owner(1), owner(2));
        let rev = TokenKind::rev();
        let reader = Free(BTreeMap::from([
            (wallet_channel_id_of(&a, &rev), amount(10)),
            (wallet_channel_id_of(&b, &rev), amount(5)),
        ]));
        let mut room = OutflowRoom::new(&reader, BTreeMap::new());
        let first = gross_moves(&[transfer(&a, &b, 6)]).expect("the moves of a run");
        assert!(room.admit(&first).expect("a room"));
        let second =
            gross_moves(&[transfer(&b, &a, 1), transfer(&a, &b, 5)]).expect("the moves of a run");
        assert!(!room.admit(&second).expect("a room"), "a has 4 left");
        let third =
            gross_moves(&[transfer(&b, &a, 5), transfer(&a, &b, 4)]).expect("the moves of a run");
        assert!(
            room.admit(&third).expect("a room"),
            "the unfit run moved nothing out of b"
        );
        assert!(!room
            .admit(&gross_moves(&[transfer(&a, &b, 1)]).expect("the moves of a run"))
            .expect("a room"));
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the owner draws of the
    // block count against the room, and draws past the free amount are an error, which the owner
    // budgets make unreachable (section 4, Rocq `owner_no_overdraft`).
    #[test]
    fn the_owner_draws_count_against_the_room_and_cannot_pass_the_free_amount() {
        let a = owner(1);
        let key = wallet_channel_id_of(&a, &TokenKind::rev());
        let reader = Free(BTreeMap::from([(key.clone(), amount(10))]));
        let mut room = OutflowRoom::new(
            &reader,
            BTreeMap::from([(key.clone(), (a.clone(), amount(7)))]),
        );
        assert!(!room
            .admit(&gross_moves(&[transfer(&a, &owner(2), 4)]).expect("the moves of a run"))
            .expect("a room"));
        assert!(room
            .admit(&gross_moves(&[transfer(&a, &owner(2), 3)]).expect("the moves of a run"))
            .expect("a room"));
        let mut over = OutflowRoom::new(&reader, BTreeMap::from([(key, (a.clone(), amount(11)))]));
        assert!(over
            .admit(&gross_moves(&[transfer(&a, &owner(2), 1)]).expect("the moves of a run"))
            .is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 11 and 17; step 5): the close room
    // is the REV room left on each wallet that the runs drew from or moved out of; other kinds do
    // not hold the close (section 4, S7b).
    #[test]
    fn the_close_room_is_the_rev_room_left_on_each_drawn_or_moved_wallet() {
        let (a, b, c) = (owner(1), owner(2), owner(3));
        let rev = TokenKind::rev();
        let other = TokenKind::from_name(vec![4; 32]).expect("a token kind");
        let reader = Free(BTreeMap::from([
            (wallet_channel_id_of(&a, &rev), amount(10)),
            (wallet_channel_id_of(&b, &rev), amount(8)),
            (wallet_channel_id_of(&c, &other), amount(5)),
        ]));
        let mut room = OutflowRoom::new(
            &reader,
            BTreeMap::from([(wallet_channel_id_of(&b, &rev), (b.clone(), amount(3)))]),
        );
        let moves = gross_moves(&[transfer(&a, &c, 4), moved(&other, &c, &a, 2)])
            .expect("the moves of a run");
        assert!(room.admit(&moves).expect("a room"));
        let custody = |o: &WalletOwner| -> [u8; 32] {
            wallet_channel_id(o)
                .as_slice()
                .try_into()
                .expect("a 32-byte wallet id")
        };
        assert_eq!(
            room.close_room().expect("a close room"),
            BTreeMap::from([(custody(&a), amount(6)), (custody(&b), amount(5))])
        );
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the gross moves sum the
    // amounts that leave each payer, per kind, and a mint has no payer (section 4).
    #[test]
    fn the_gross_moves_sum_each_payer_and_skip_mints() {
        let (a, b) = (owner(1), owner(2));
        let rev = TokenKind::rev();
        let minted = JournalEntry {
            kind: TokenKind::from_name(vec![4; 32]).expect("a token kind"),
            from: rholang::rust::interpreter::accounting::rev_stack::journal::Source::Mint,
            to: a.clone(),
            amount: amount(9),
        };
        let moves = gross_moves(&[
            transfer(&a, &b, 2),
            transfer(&a, &b, 3),
            minted,
            transfer(&b, &a, 1),
        ])
        .expect("the moves of a run");
        assert_eq!(moves.len(), 2);
        assert_eq!(moves[&wallet_channel_id_of(&a, &rev)].2, amount(5));
        assert_eq!(moves[&wallet_channel_id_of(&b, &rev)].2, amount(1));
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5, design section 6): the
    // witness `cumulative_keeps_two_movers_and_a_drawer` of model WalletOutflowAdmission. With a
    // free amount of 3 and a draw of 1, two runs that each move 1 are both kept.
    #[test]
    fn decision_49_keeps_two_movers_while_a_third_run_draws() {
        let (a, b) = (owner(1), owner(2));
        let key = wallet_channel_id_of(&a, &TokenKind::rev());
        let reader = Free(BTreeMap::from([(key.clone(), amount(3))]));
        let mut room = OutflowRoom::new(&reader, BTreeMap::from([(key, (a.clone(), amount(1)))]));
        let one = gross_moves(&[transfer(&a, &b, 1)]).expect("the moves of a run");
        assert!(room.admit(&one).expect("a room"), "the first mover is kept");
        assert!(
            room.admit(&one).expect("a room"),
            "the second mover is kept"
        );
        assert!(
            !room.admit(&one).expect("a room"),
            "a third move would overdraw"
        );
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5, design section 6): the
    // mirror OnePayer (`nc_one_payer_overdraws`, the counterexample of note 30677). With a free
    // amount of 3 and three draws of 1, a move of 1 does not fit.
    #[test]
    fn a_mover_that_would_overdraw_after_draws_is_overdrawn() {
        let (a, b) = (owner(1), owner(2));
        let key = wallet_channel_id_of(&a, &TokenKind::rev());
        let reader = Free(BTreeMap::from([(key.clone(), amount(3))]));
        let mut room = OutflowRoom::new(&reader, BTreeMap::from([(key, (a.clone(), amount(3)))]));
        assert!(!room
            .admit(&gross_moves(&[transfer(&a, &b, 1)]).expect("the moves of a run"))
            .expect("a room"));
        assert!(room
            .admit(&gross_moves(&[]).expect("the moves of a run"))
            .expect("a room"));
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5, design section 6): the
    // mirror DrawsOnly (`nc_draws_only_overdraws`). With a free amount of 2 and no draw, a kept
    // move of 2 leaves no room for a later move of 1.
    #[test]
    fn moves_count_against_the_room_not_only_draws() {
        let (a, b) = (owner(1), owner(2));
        let key = wallet_channel_id_of(&a, &TokenKind::rev());
        let reader = Free(BTreeMap::from([(key, amount(2))]));
        let mut room = OutflowRoom::new(&reader, BTreeMap::new());
        assert!(room
            .admit(&gross_moves(&[transfer(&a, &b, 2)]).expect("the moves of a run"))
            .expect("a room"));
        assert!(
            !room
                .admit(&gross_moves(&[transfer(&a, &b, 1)]).expect("the moves of a run"))
                .expect("a room"),
            "the first move spent the room"
        );
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5, design section 6): the
    // room keeps exactly the runs that the model's `Kept` keeps: in block order, a run is kept
    // when every gross move fits its wallet's room, which is the free amount less the block's
    // draws less the kept moves, so the kept moves and the draws never pass the free amount
    // (WalletOutflowAdmission `NoOverdraw`, Rocq `cumulative_no_overdraw`).
    proptest! {
        #[test]
        fn the_outflow_room_keeps_exactly_the_runs_of_the_model(
            free in proptest::collection::vec(0u64..40, 3),
            draws in proptest::collection::vec(0u64..40, 3),
            runs in proptest::collection::vec(
                proptest::collection::vec((0usize..3, 0usize..3, 0u64..25), 0..4),
                0..10,
            ),
        ) {
            let owners = [owner(1), owner(2), owner(3)];
            let rev = TokenKind::rev();
            let drawn: Vec<u64> = free.iter().zip(&draws).map(|(free, draw)| (*draw).min(*free)).collect();
            let reader = Free(
                owners
                    .iter()
                    .zip(&free)
                    .map(|(o, f)| (wallet_channel_id_of(o, &rev), amount(*f)))
                    .collect(),
            );
            let mut room = OutflowRoom::new(
                &reader,
                owners
                    .iter()
                    .zip(&drawn)
                    .filter(|(_, d)| **d > 0)
                    .map(|(o, d)| (wallet_channel_id_of(o, &rev), (o.clone(), amount(*d))))
                    .collect(),
            );
            let mut left: Vec<u64> = free.iter().zip(&drawn).map(|(f, d)| f - d).collect();
            let mut moved = [0u64; 3];
            for run in &runs {
                let mut journal = Vec::with_capacity(run.len());
                let mut out = [0u64; 3];
                for (from, to, n) in run {
                    journal.push(transfer(&owners[*from], &owners[*to], *n));
                    out[*from] += n;
                }
                let kept = (0..3).all(|w| out[w] <= left[w]);
                if kept {
                    for w in 0..3 {
                        left[w] -= out[w];
                        moved[w] += out[w];
                    }
                }
                prop_assert_eq!(
                    room.admit(&gross_moves(&journal).expect("the moves of a run")).expect("a room"),
                    kept
                );
            }
            for w in 0..3 {
                prop_assert!(moved[w] + drawn[w] <= free[w]);
            }
        }
    }
}
