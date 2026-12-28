use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use crypto::rust::signatures::signed::Signed;
use futures::stream::{self, StreamExt, TryStreamExt};
use models::rhoapi::{BindPattern, ListParWithRandom, PCost, Par, TaggedContinuation};
use models::rust::casper::protocol::casper_message::{
    BlockMessage, DeployData, Event, ProcessedDeploy,
};
use models::rust::normalizer_env::normalizer_env_from_deploy;
use rholang::rust::interpreter::accounting::delta_sigma::DeltaEstimate;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter, Metered};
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
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, wallet_channel_id_of, HotStoreCells, RevAmount, WalletOwner,
};
use rholang::rust::interpreter::compiler::compiler::Compiler;
#[cfg(feature = "f1r3lang-ddl")]
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::checkpoint::SoftCheckpoint;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash as stable_hash;
use rspace_plus_plus::rspace::hot_store_action::HotStoreAction;
use rspace_plus_plus::rspace::merger::merging_logic::NumberChannelsEndVal;

use super::backend::{block_data, close_block, ExecutionBackend};
use super::block_record::{BlockRecord, EnvelopeOutcome, ExecutedEnvelope, RecordEntry};
use super::body::StateHash;
use super::conservation::Conservation;
use super::footprint::{footprint, Footprint};
use super::gate::{
    check_recorded, gate_block, resolve_joint_wallets, BoundDemand, GateEntry, GateInput,
    GateOutcome, StoreReader,
};
use super::merge::{merge_runs, RunEffect};
use super::record::{ExecutionRecord, Prior, VoidReason};
use super::run::EnvelopeRun;
use super::settle::{self, Boxcar, Settlement};
use super::slash::{NoSlashing, SlashSource};
use super::surface::{own_cells, BlockPurses, CloseFunding, EnvelopeFunding, Surfaces};
use crate::rust::errors::CasperError;
use crate::rust::rholang::replay_runtime::ReplayRuntimeOps;
use crate::rust::rholang::runtime::RuntimeOps;
use crate::rust::util::rholang::runtime_manager::{RuntimeManager, SystemGate};

#[derive(Clone, Debug)]
pub struct ExecutedBlock {
    pub mid_root: StateHash,
    pub runs: Vec<EnvelopeRun>,
    pub processed: Vec<ProcessedDeploy>,
    pub merged: Vec<bool>,
    pub footprints: Vec<Footprint>,
    pub surfaces: Vec<Surfaces>,
    pub work: Vec<Surfaces>,
    pub metered: Vec<RunMeter>,
    pub overdrawn: Vec<bool>,
    pub gate: GateOutcome,
    pub settlement: Settlement,
    pub settled_root: StateHash,
    pub timings: PhaseTimings,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunMeter {
    pub held: std::collections::BTreeMap<Vec<u8>, RevAmount>,
}

impl From<Metered> for RunMeter {
    fn from(m: Metered) -> Self { RunMeter { held: m.held } }
}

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
    pub envelope_time: std::time::Duration,
    pub seal_attribution: std::time::Duration,
    pub seal_spans: u64,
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
    processed: Vec<ProcessedDeploy>,
    kept: Vec<bool>,
    overdrawn: Vec<bool>,
    journals: Vec<Vec<JournalEntry>>,
    footprints: Vec<Footprint>,
    surfaces: Vec<Surfaces>,
    work: Vec<Surfaces>,
    metered: Vec<RunMeter>,
}

struct EnvelopeEffect {
    run: EnvelopeRun,
    surfaces: Surfaces,
    work: Surfaces,
    metered: RunMeter,
    processed: ProcessedDeploy,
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

fn envelope_run(processed: &ProcessedDeploy) -> EnvelopeRun {
    EnvelopeRun {
        envelope_sig: processed.deploy.sig.clone(),
        comm_phlo: comm_count(&processed.deploy_log),
        compute_phlo: processed.cost.cost,
        failed: processed.is_failed,
        user_log: processed.deploy_log.clone(),
    }
}

pub struct EnvelopeExecutor {
    runtime_manager: Arc<RuntimeManager>,
    workers: usize,
    boxcar: Boxcar,
    runs: Arc<Runs>,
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
        }
    }

    pub fn with_boxcar(mut self, boxcar: Boxcar) -> Self {
        self.boxcar = boxcar;
        self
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
                runtime: match replay {
                    true => {
                        self.runtime_manager
                            .spawn_replay_runtime(pre_root, false)
                            .await?
                    }
                    false => self.runtime_manager.spawn_runtime(pre_root).await?,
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

    async fn run(
        &self,
        pre_root: &StateHash,
        envelope: Signed<DeployData>,
        block_data: BlockData,
        reservations: Vec<(WalletOwner, Reservation)>,
        meter: Arc<MembraneMeter>,
        committed: u64,
    ) -> Result<EnvelopeEffect, CasperError> {
        let started = std::time::Instant::now();
        let spawned = started.elapsed();
        let Pooled { runtime, base } = self.runtime_at(false, pre_root).await?;
        let mut ops = RuntimeOps::new(runtime);
        ops.runtime.set_block_data(block_data).await;
        ops.runtime.set_invalid_blocks(HashMap::new()).await;
        ops.runtime.set_seal_records(true);
        ops.runtime.set_funding(Some(meter.clone()));
        ops.runtime.cost.charge_storage_left_in_space();
        ops.runtime.cost.comm_ledger().reset();
        let free_searches = ops.runtime.cost.free_searches();
        let cells = runtime_cells(&ops.runtime)?;
        hold(&cells, &reservations)?;
        open_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
        let setup = started.elapsed();
        let (processed, number_channels) = ops
            .process_deploy_limited(envelope, run_limit(committed)?)
            .await?;
        let evaluated = started.elapsed();
        let overdrawn = journal_overdrawn(Arc::new(runtime_cells(&ops.runtime)?))
            .map_err(|e| invalid(format!("journal: {e}")))?;
        let journal = close_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
        release(&cells, &reservations)?;
        let surfaces: Surfaces = ops
            .runtime
            .cost
            .comm_ledger()
            .take_surfaces()
            .into_iter()
            .collect();
        let work: Surfaces = ops
            .runtime
            .cost
            .comm_ledger()
            .take_work()
            .into_iter()
            .collect();
        let changes = runtime_cells(&ops.runtime)?.0.changes();
        let checkpointed = started.elapsed();
        drop(free_searches);
        ops.runtime.set_funding(None);
        self.give_back(false, Pooled {
            runtime: ops.runtime,
            base,
        });
        let metered = meter.take();
        Ok(EnvelopeEffect {
            run: envelope_run(&processed),
            surfaces,
            work,
            metered: metered.into(),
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

    async fn replay_one(
        &self,
        pre_root: &StateHash,
        recorded: ProcessedDeploy,
        block_data: BlockData,
        reservations: Vec<(WalletOwner, Reservation)>,
        meter: Arc<MembraneMeter>,
        committed: u64,
    ) -> Result<EnvelopeEffect, CasperError> {
        let Pooled { runtime, base } = self.runtime_at(true, pre_root).await?;
        let mut replay = ReplayRuntimeOps::new_from_runtime(runtime);
        let runtime = &mut replay.runtime_ops.runtime;
        runtime.set_block_data(block_data).await;
        runtime.set_invalid_blocks(HashMap::new()).await;
        runtime.set_seal_records(true);
        runtime.set_funding(Some(meter.clone()));
        runtime.cost.charge_storage_left_in_space();
        runtime.cost.comm_ledger().reset();
        let free_searches = runtime.cost.free_searches();
        let cells = runtime_cells(runtime)?;
        hold(&cells, &reservations)?;
        open_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
        replay.runtime_ops.run_limit = Some(run_limit(committed)?);
        let number_channels = replay.replay_deploy_e(false, &recorded).await;
        replay.runtime_ops.run_limit = None;
        let number_channels = number_channels?;
        let overdrawn = journal_overdrawn(Arc::new(runtime_cells(&replay.runtime_ops.runtime)?))
            .map_err(|e| invalid(format!("journal: {e}")))?;
        let journal = close_journal(&cells).map_err(|e| invalid(format!("journal: {e}")))?;
        release(&cells, &reservations)?;
        let surfaces: Surfaces = replay
            .runtime_ops
            .runtime
            .cost
            .comm_ledger()
            .take_surfaces()
            .into_iter()
            .collect();
        let work: Surfaces = replay
            .runtime_ops
            .runtime
            .cost
            .comm_ledger()
            .take_work()
            .into_iter()
            .collect();
        let changes = runtime_cells(&replay.runtime_ops.runtime)?.0.changes();
        drop(free_searches);
        replay.runtime_ops.runtime.set_funding(None);
        self.give_back(true, Pooled {
            runtime: replay.runtime_ops.runtime,
            base,
        });
        Ok(EnvelopeEffect {
            run: envelope_run(&recorded),
            surfaces,
            work,
            metered: meter.take().into(),
            processed: recorded,
            number_channels,
            changes,
            journal,
            timing: Default::default(),
            overdrawn,
        })
    }
}

impl EnvelopeExecutor {
    fn refused(deploy: Signed<DeployData>) -> EnvelopeEffect {
        let processed = ProcessedDeploy::empty(deploy);
        EnvelopeEffect {
            run: envelope_run(&processed),
            processed,
            number_channels: NumberChannelsEndVal::default(),
            surfaces: Vec::new(),
            work: Vec::new(),
            metered: RunMeter::default(),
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
        effects
            .iter()
            .zip(admitted)
            .map(|(effect, admitted)| match *admitted && !effect.run.failed {
                true => footprint(&effect.run.user_log, &effect.number_channels, joins),
                false => Ok(Footprint::default()),
            })
            .collect()
    }

    fn merge(
        &self,
        pre_root: &StateHash,
        effects: Vec<EnvelopeEffect>,
        admitted: &[bool],
    ) -> Result<MergedBlock, CasperError> {
        let footprints = self.footprints(pre_root, &effects, admitted)?;
        let mut debited: std::collections::BTreeSet<Vec<u8>> = std::collections::BTreeSet::new();
        let mut candidates: Vec<usize> = Vec::new();
        for i in 0..effects.len() {
            if !admitted[i] || effects[i].run.failed || effects[i].overdrawn {
                continue;
            }
            let payers: std::collections::BTreeSet<Vec<u8>> = effects[i]
                .journal
                .iter()
                .filter_map(|j| {
                    j.from
                        .payer()
                        .map(|from| wallet_channel_id_of(from, &j.kind))
                })
                .collect();
            if payers.iter().any(|p| debited.contains(p)) {
                continue;
            }
            if candidates
                .iter()
                .any(|kept| footprints[*kept].conflicts_with(&footprints[i]))
            {
                continue;
            }
            debited.extend(payers);
            candidates.push(i);
        }
        let inputs: Vec<RunEffect<'_>> = candidates
            .iter()
            .map(|i| RunEffect {
                envelope_id: effects[*i].run.envelope_sig.clone(),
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
        let mut surfaces = Vec::with_capacity(effects.len());
        let mut work = Vec::with_capacity(effects.len());
        let mut metered = Vec::with_capacity(effects.len());
        for effect in effects {
            surfaces.push(effect.surfaces);
            work.push(effect.work);
            metered.push(effect.metered);
            runs.push(effect.run);
            processed.push(effect.processed);
            journals.push(effect.journal);
            overdrawn.push(effect.overdrawn);
        }
        Ok(MergedBlock {
            mid_root: merged.mid_root,
            surfaces,
            work,
            metered,
            runs,
            processed,
            kept,
            journals,
            footprints,
            overdrawn,
        })
    }

    async fn settle(
        &self,
        mid_root: &StateHash,
        inputs: &[GateInput],
        gate: &GateOutcome,
        runs: &[EnvelopeRun],
        surfaces: &[Surfaces],
        work: &[Surfaces],
        journals: &[Vec<JournalEntry>],
        kept: &[bool],
        block_data: &BlockData,
    ) -> Result<(Settlement, StateHash), CasperError> {
        let proposer = WalletOwner::from_public_key(&block_data.sender)
            .map_err(|e| invalid(format!("the block sender has no wallet: {e}")))?;
        settle::settle_block(
            &self.runtime_manager,
            mid_root,
            inputs,
            &gate.entries,
            runs,
            surfaces,
            work,
            journals,
            kept,
            &proposer,
            self.boxcar,
        )
        .await
    }

    async fn finish(
        &self,
        pre_root: &StateHash,
        inputs: Vec<GateInput>,
        gate: GateOutcome,
        effects: Vec<EnvelopeEffect>,
        block_data: &BlockData,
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
            surfaces,
            work,
            metered,
            overdrawn,
        } = self.merge(pre_root, effects, &admitted)?;
        timings.merge = started.elapsed();
        let started = std::time::Instant::now();
        let (settlement, settled_root) = self
            .settle(
                &mid_root, &inputs, &gate, &runs, &surfaces, &work, &journals, &merged, block_data,
            )
            .await?;
        timings.settlement = started.elapsed();
        Ok(ExecutedBlock {
            mid_root,
            runs,
            processed,
            merged,
            footprints,
            surfaces,
            work,
            metered,
            overdrawn,
            gate,
            settlement,
            settled_root,
            timings,
        })
    }

    pub async fn execute(
        &self,
        pre_root: &StateHash,
        envelopes: Vec<Signed<DeployData>>,
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        self.execute_held(pre_root, envelopes, block_data, &Prior::new())
            .await
    }

    pub async fn execute_held(
        &self,
        pre_root: &StateHash,
        envelopes: Vec<Signed<DeployData>>,
        block_data: BlockData,
        prior: &Prior,
    ) -> Result<ExecutedBlock, CasperError> {
        let started = std::time::Instant::now();
        let mut inputs = with_prior(gate_inputs(envelopes.iter())?, prior);
        let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
        resolve_joint_wallets(&reader, &mut inputs)?;
        let gate = gate_block(&reader, &BoundDemand, &inputs)?;
        let purses = Arc::new(BlockPurses::new(Box::new(reader), gate.table.clone()));
        let runs_admitted = admitted_runs(&gate);
        let gate_time = started.elapsed();
        let sums = Arc::new(EnvelopeSums::default());
        let effects: Vec<EnvelopeEffect> = stream::iter(envelopes.into_iter().enumerate())
            .map(|(i, envelope)| {
                let sums = Arc::clone(&sums);
                let gate = &gate;
                let inputs = &inputs;
                let block_data = block_data.clone();
                let admitted = gate.entries[i].admitted();
                let held = reservations(gate, &inputs[i], i);
                let committed = gate.entries[i].delta;
                let funding =
                    EnvelopeFunding::new(purses.clone(), inputs[i].paying_wallets(), runs_admitted);
                let meter = MembraneMeter::play(funding);
                let runs = Arc::clone(&self.runs);
                let pre_root = pre_root.clone();
                async move {
                    if !admitted {
                        return Ok(Self::refused(envelope));
                    }
                    tokio::spawn(async move {
                        let started = std::time::Instant::now();
                        let effect = runs
                            .run(
                                &pre_root,
                                envelope,
                                block_data,
                                held,
                                meter.clone(),
                                committed,
                            )
                            .await;
                        sums.add(record_envelope(&meter, started.elapsed()));
                        effect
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
            ..sums.timings()
        };
        self.finish(pre_root, inputs, gate, effects, &block_data, timings)
            .await
    }

    pub async fn replay(
        &self,
        pre_root: &StateHash,
        recorded: Vec<ProcessedDeploy>,
        recorded_gate: &[GateEntry],
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        self.replay_recorded(pre_root, recorded, recorded_gate, block_data)
            .await
    }

    pub async fn replay_recorded(
        &self,
        pre_root: &StateHash,
        recorded: Vec<ProcessedDeploy>,
        recorded_gate: &[GateEntry],
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        self.replay_held(pre_root, recorded, recorded_gate, block_data, &Prior::new())
            .await
    }

    pub async fn replay_held(
        &self,
        pre_root: &StateHash,
        recorded: Vec<ProcessedDeploy>,
        recorded_gate: &[GateEntry],
        block_data: BlockData,
        prior: &Prior,
    ) -> Result<ExecutedBlock, CasperError> {
        let mut inputs = with_prior(gate_inputs(recorded.iter().map(|p| &p.deploy))?, prior);
        let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
        resolve_joint_wallets(&reader, &mut inputs)?;
        let gate = check_recorded(&reader, &BoundDemand, &inputs, recorded_gate)
            .map_err(|e| invalid(format!("the recorded gate does not replay: {e}")))?;
        let purses = Arc::new(BlockPurses::new(Box::new(reader), gate.table.clone()));
        let runs_admitted = admitted_runs(&gate);
        let sums = Arc::new(EnvelopeSums::default());
        let effects: Vec<EnvelopeEffect> = stream::iter(recorded.into_iter().enumerate())
            .map(|(i, processed)| {
                let sums = Arc::clone(&sums);
                let gate = &gate;
                let inputs = &inputs;
                let block_data = block_data.clone();
                let admitted = gate.entries[i].admitted();
                let held = reservations(gate, &inputs[i], i);
                let committed = gate.entries[i].delta;
                let funding =
                    EnvelopeFunding::new(purses.clone(), inputs[i].paying_wallets(), runs_admitted);
                let meter = MembraneMeter::replay(funding);
                let runs = Arc::clone(&self.runs);
                let pre_root = pre_root.clone();
                async move {
                    if !admitted {
                        return Ok(Self::refused(processed.deploy));
                    }
                    tokio::spawn(async move {
                        let started = std::time::Instant::now();
                        let effect = runs
                            .replay_one(
                                &pre_root,
                                processed,
                                block_data,
                                held,
                                meter.clone(),
                                committed,
                            )
                            .await;
                        sums.add(record_envelope(&meter, started.elapsed()));
                        effect
                    })
                    .await
                    .map_err(|e| invalid(format!("an envelope replay stopped: {e}")))?
                }
            })
            .buffered(self.workers)
            .try_collect()
            .await?;
        self.finish(pre_root, inputs, gate, effects, &block_data, sums.timings())
            .await
    }
}

fn admitted_runs(gate: &GateOutcome) -> u64 {
    gate.entries
        .iter()
        .filter(|entry| entry.admitted())
        .count()
        .max(1) as u64
}

fn with_prior(inputs: Vec<GateInput>, prior: &Prior) -> Vec<GateInput> {
    let mut seen = std::collections::HashSet::new();
    inputs
        .into_iter()
        .map(|input| {
            let status = if seen.insert(input.envelope_sig.clone()) {
                prior.get(&input.envelope_sig).copied()
            } else {
                Some(super::record::PriorStatus::Included)
            };
            input.with_prior(status.as_ref())
        })
        .collect()
}

pub(crate) fn gate_inputs<'a>(
    deploys: impl Iterator<Item = &'a Signed<DeployData>>,
) -> Result<Vec<GateInput>, CasperError> {
    deploys
        .map(|d| {
            let (named, sealed, bare_stack, bound) = envelope_signatures(d);
            GateInput::from_deploy(d, named).map(|input| {
                input
                    .with_sealed(sealed)
                    .with_bare_stack(bare_stack)
                    .with_static_bound(bound)
            })
        })
        .collect()
}

enum EnvelopeSignatures {
    Unnormalized,
    Sealed(WalletOwner, bool, Option<u64>),
    Named(Vec<WalletOwner>, bool, Option<u64>),
}

fn envelope_signatures(
    deploy: &Signed<DeployData>,
) -> (Vec<WalletOwner>, Vec<WalletOwner>, bool, Option<u64>) {
    match classify_envelope(deploy) {
        EnvelopeSignatures::Unnormalized => (Vec::new(), Vec::new(), false, None),
        EnvelopeSignatures::Sealed(process, bare_stack, bound) => {
            (Vec::new(), vec![process], bare_stack, bound)
        }
        EnvelopeSignatures::Named(named, bare_stack, bound) => {
            (named, Vec::new(), bare_stack, bound)
        }
    }
}

/// The compiled term the gate reads a deploy's wallets from, and whether a
/// static bound may be taken from it.
///
/// A deploy that uses typed channels or terms cannot be compiled without the
/// theories installed in the state it will run on, which the gate does not
/// read. It is classified from its skeleton instead (G-1): the same program
/// with each term replaced by a placeholder. The sort check keeps everything
/// of a theory out of every seal, so the skeleton names the wallets the
/// program names. It gives no static bound: the placeholder says nothing of
/// what the terms cost, and the full limit is committed.
fn gate_term(deploy: &Signed<DeployData>) -> Option<(Par, bool)> {
    let env = normalizer_env_from_deploy(deploy).ok()?;
    match Compiler::source_to_adt_with_normalizer_env(&deploy.data.term, env.clone()) {
        Ok(term) => Some((term, true)),
        #[cfg(feature = "f1r3lang-ddl")]
        Err(
            InterpreterError::TypedChannelNotYetChecked { .. }
            | InterpreterError::ForeignTermNotYetChecked { .. },
        ) => Compiler::source_to_skeleton_with_normalizer_env(&deploy.data.term, env)
            .ok()
            .map(|skeleton| (skeleton, false)),
        Err(_) => None,
    }
}

fn classify_envelope(deploy: &Signed<DeployData>) -> EnvelopeSignatures {
    let Some((term, bounded)) = gate_term(deploy) else {
        return EnvelopeSignatures::Unnormalized;
    };
    let bare_stack = has_bare_stack(&term);
    let bound = if bounded {
        DeltaEstimate::of_source(&term, deploy.data.term.len() as u64).bound()
    } else {
        None
    };
    match self_sealed_envelope(&term) {
        Some(process) => EnvelopeSignatures::Sealed(process, bare_stack, bound),
        None => EnvelopeSignatures::Named(named_owners(&term), bare_stack, bound),
    }
}

fn reservations(
    gate: &GateOutcome,
    input: &GateInput,
    i: usize,
) -> Vec<(WalletOwner, Reservation)> {
    input
        .paying_wallets()
        .into_iter()
        .map(|owner| {
            let wallet = wallet_channel_id(&owner);
            let reservation = Reservation {
                visible: gate.committed_through(i, &wallet),
                held: gate.table.committed(&wallet),
            };
            (owner, reservation)
        })
        .collect()
}

fn run_limit(committed: u64) -> Result<i64, CasperError> {
    i64::try_from(committed).map_err(|_| invalid("the committed bound passes i64"))
}

fn runtime_cells(runtime: &RhoRuntimeImpl) -> Result<HotStoreCells, CasperError> {
    runtime
        .reducer
        .space
        .hot_store()
        .map(HotStoreCells)
        .ok_or_else(|| invalid("the runtime's space has no native REV layer"))
}

fn hold(
    cells: &HotStoreCells,
    reservations: &[(WalletOwner, Reservation)],
) -> Result<(), CasperError> {
    for (owner, reservation) in reservations {
        set_reservation(cells, owner, *reservation)
            .map_err(|e| invalid(format!("reservation: {e}")))?;
    }
    Ok(())
}

fn release(
    cells: &HotStoreCells,
    reservations: &[(WalletOwner, Reservation)],
) -> Result<(), CasperError> {
    for (owner, _) in reservations {
        clear_reservation(cells, owner).map_err(|e| invalid(format!("reservation: {e}")))?;
    }
    Ok(())
}

pub struct BlockExecutor {
    envelopes: EnvelopeExecutor,
    runtime_manager: Arc<RuntimeManager>,
    slashes: Arc<dyn SlashSource>,
    conservation: Option<Arc<Conservation>>,
}

impl BlockExecutor {
    async fn close_gate(
        &self,
        pre_root: &StateHash,
        executed: &ExecutedBlock,
        replay: bool,
    ) -> Result<SystemGate, CasperError> {
        let reader = StoreReader::at(&self.runtime_manager, pre_root).await?;
        let purses = Arc::new(BlockPurses::new(
            Box::new(reader),
            executed.gate.table.clone(),
        ));
        let funding: Arc<dyn Funding> =
            CloseFunding::new(purses, executed.metered.iter().map(|m| &m.held));
        let meter = match replay {
            true => MembraneMeter::replay(funding),
            false => MembraneMeter::play(funding),
        };
        Ok(SystemGate {
            funding: Some(meter),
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

    pub async fn void_before_runs(
        &self,
        block: &BlockMessage,
    ) -> Result<Option<VoidReason>, CasperError> {
        if !self.slashes.slashes(block)?.is_empty() {
            return Ok(Some(VoidReason::SlashRecords));
        }
        if gate_inputs(block.body.deploys.iter().map(|p| &p.deploy)).is_err() {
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
        let block_started = std::time::Instant::now();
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
        let envelopes = block
            .body
            .deploys
            .iter()
            .map(|processed| processed.deploy.clone())
            .collect();
        let executed = self
            .envelopes
            .execute_held(pre_root, envelopes, block_data(block), prior)
            .await?;
        let started = std::time::Instant::now();
        let gate = self.close_gate(pre_root, &executed, false).await?;
        let close_phlo = gate.close_phlo.clone();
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
            .map(|record| {
                record
                    .with_settlement(executed.settlement.clone())
                    .with_failed_close()
            })
            .map_err(CasperError::RuntimeError)?;
            record_block("play", block_started.elapsed(), block.body.deploys.len());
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
        record_block("play", block_started.elapsed(), block.body.deploys.len());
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

fn outcome(
    admitted: bool,
    exhausted: bool,
    failed: bool,
    overdrawn: bool,
    merged: bool,
) -> EnvelopeOutcome {
    if !admitted {
        return EnvelopeOutcome::NotRun;
    }
    if overdrawn && !failed {
        return EnvelopeOutcome::Overdrawn;
    }
    if failed && exhausted {
        return EnvelopeOutcome::Exhausted;
    }
    match (failed, merged) {
        (true, _) => EnvelopeOutcome::UserFailure,
        (false, true) => EnvelopeOutcome::Completed,
        (false, false) => EnvelopeOutcome::Conflicted,
    }
}

fn entries(executed: &ExecutedBlock) -> Vec<RecordEntry> {
    executed
        .runs
        .iter()
        .zip(&executed.merged)
        .zip(&executed.overdrawn)
        .zip(&executed.gate.entries)
        .zip(&executed.footprints)
        .zip(&executed.surfaces)
        .zip(&executed.work)
        .map(
            |((((((run, merged), overdrawn), gate), footprint), surfaces), work)| RecordEntry {
                executed: ExecutedEnvelope {
                    envelope_id: run.envelope_sig.clone(),
                    outcome: outcome(
                        gate.admitted(),
                        gate.delta > 0
                            && own_cells(surfaces, &run.envelope_sig)
                                .saturating_add(run.compute_phlo)
                                >= gate.delta,
                        run.failed,
                        *overdrawn,
                        *merged,
                    ),
                    comm_phlo: run.comm_phlo,
                    compute_phlo: run.compute_phlo,
                    user_log: run.user_log.clone(),
                    footprint: footprint.clone(),
                    surfaces: surfaces.clone(),
                    work: work.clone(),
                },
            },
        )
        .collect()
}

fn envelope_ids(block: &BlockMessage) -> Vec<prost::bytes::Bytes> {
    block
        .body
        .deploys
        .iter()
        .map(|d| d.deploy.sig.clone())
        .collect()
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

    async fn replay(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
    ) -> Result<StateHash, CasperError> {
        self.replay_after(record, block, &Prior::new()).await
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

    async fn replay_after(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
        prior: &Prior,
    ) -> Result<StateHash, CasperError> {
        let block_started = std::time::Instant::now();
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
        let processed = block
            .body
            .deploys
            .iter()
            .zip(&recorded)
            .map(|(envelope, entry)| {
                if envelope.deploy.sig != entry.envelope_id {
                    return Err(mismatch("envelope order"));
                }
                Ok(ProcessedDeploy {
                    deploy: envelope.deploy.clone(),
                    cost: PCost {
                        cost: entry.compute_phlo,
                    },
                    deploy_log: entry.user_log.clone(),
                    user_log: 0..entry.user_log.len(),
                    is_failed: matches!(
                        entry.outcome,
                        EnvelopeOutcome::UserFailure | EnvelopeOutcome::Exhausted
                    ),
                    system_deploy_error: None,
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
            )
            .await?;
        tracing::info!(
            target: "f1r3fly.v6",
            block = %hex::encode(&block.block_hash),
            deploys = block.body.deploys.len(),
            envelope_ns = u64::try_from(replayed.timings.envelope_time.as_nanos()).unwrap_or(u64::MAX),
            seal_attribution_ns = u64::try_from(replayed.timings.seal_attribution.as_nanos()).unwrap_or(u64::MAX),
            seal_spans = replayed.timings.seal_spans,
            "replayed block envelopes"
        );
        if entries(&replayed) != record.entries() {
            return Err(mismatch("envelope outcomes or counts"));
        }
        if replayed.mid_root != *record.mid_root() {
            return Err(mismatch("user-phase root"));
        }
        if record.settlement() != Some(&replayed.settlement) {
            return Err(mismatch("the settled charges"));
        }
        let gate = self.close_gate(record.pre_root(), &replayed, true).await?;
        let close_phlo = gate.close_phlo.clone();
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
        let post_root = match (record.void_reason(), replayed_close) {
            (Some(VoidReason::CloseFailed), Err(error)) if close_failed(&error) => {
                record.pre_root().clone()
            }
            (Some(VoidReason::CloseFailed), Err(error)) => return Err(error),
            (Some(VoidReason::CloseFailed), Ok(_)) => {
                return Err(mismatch(
                    "the record is void for reason (d), and the close runs",
                ))
            }
            (_, replayed_close) => replayed_close?,
        };
        if post_root != *record.post_root() {
            return Err(mismatch("post-state root"));
        }
        if close_phlo.lock().unwrap_or(0) != record.close_phlo() {
            return Err(mismatch("the close's cost"));
        }
        self.audit(block, &replayed.settlement, &post_root).await;
        record_block("replay", block_started.elapsed(), block.body.deploys.len());
        Ok(post_root)
    }
}

#[derive(Default)]
struct EnvelopeSums {
    envelope_ns: std::sync::atomic::AtomicU64,
    attribution_ns: std::sync::atomic::AtomicU64,
    spans: std::sync::atomic::AtomicU64,
}

impl EnvelopeSums {
    fn add(&self, (elapsed, attribution, spans): (std::time::Duration, std::time::Duration, u64)) {
        use std::sync::atomic::Ordering::Relaxed;
        let ns = |d: std::time::Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
        self.envelope_ns.fetch_add(ns(elapsed), Relaxed);
        self.attribution_ns.fetch_add(ns(attribution), Relaxed);
        self.spans.fetch_add(spans, Relaxed);
    }

    fn timings(&self) -> PhaseTimings {
        use std::sync::atomic::Ordering::Relaxed;
        PhaseTimings {
            envelope_time: std::time::Duration::from_nanos(self.envelope_ns.load(Relaxed)),
            seal_attribution: std::time::Duration::from_nanos(self.attribution_ns.load(Relaxed)),
            seal_spans: self.spans.load(Relaxed),
            ..PhaseTimings::default()
        }
    }
}

fn record_block(phase: &'static str, elapsed: std::time::Duration, envelopes: usize) {
    use crate::rust::metrics_constants::{
        CASPER_METRICS_SOURCE, V7_BLOCK_ENVELOPES_METRIC, V7_BLOCK_EXECUTION_TIME_METRIC,
    };
    metrics::histogram!(V7_BLOCK_EXECUTION_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => phase)
        .record(elapsed.as_secs_f64());
    metrics::histogram!(V7_BLOCK_ENVELOPES_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => phase)
        .record(envelopes as f64);
}

fn record_envelope(
    meter: &MembraneMeter,
    elapsed: std::time::Duration,
) -> (std::time::Duration, std::time::Duration, u64) {
    use crate::rust::metrics_constants::{
        CASPER_METRICS_SOURCE, SEAL_ATTRIBUTION_SPANS_METRIC, SEAL_ATTRIBUTION_TIME_METRIC,
        V7_ENVELOPE_TIME_METRIC,
    };
    let phase = if meter.is_replay() { "replay" } else { "play" };
    let (attribution, spans) = meter.attribution();
    metrics::histogram!(V7_ENVELOPE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => phase)
        .record(elapsed.as_secs_f64());
    metrics::histogram!(SEAL_ATTRIBUTION_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => phase)
        .record(attribution.as_secs_f64());
    metrics::histogram!(SEAL_ATTRIBUTION_SPANS_METRIC, "source" => CASPER_METRICS_SOURCE, "phase" => phase)
        .record(spans as f64);
    (elapsed, attribution, spans)
}

#[cfg(test)]
mod tests {
    use models::rust::casper::protocol::casper_message::{CommEvent, ConsumeEvent, ProduceEvent};

    use super::*;

    // ---- the gate's reading of a deploy (G-1) ----

    fn deploy(source: &str) -> Signed<DeployData> {
        crate::rust::util::construct_deploy::source_deploy_now_full(
            source.to_string(),
            Some(1_000),
            None,
            None,
            None,
            None,
        )
        .expect("the deploy is signed")
    }

    fn inputs(sources: &[&str]) -> Vec<GateInput> {
        let deploys: Vec<_> = sources.iter().map(|source| deploy(source)).collect();
        gate_inputs(deploys.iter()).expect("the gate reads the deploys")
    }

    /// What the gate reads from the program, apart from the deploy around it.
    fn reading(input: &GateInput) -> (Vec<WalletOwner>, Vec<WalletOwner>, bool, Vec<WalletOwner>) {
        (
            input.named.clone(),
            input.sealed.clone(),
            input.bare_stack,
            input.paying_wallets(),
        )
    }

    #[test]
    fn deploys_without_terms_classify_as_before() {
        for source in [
            r#"new x in { x!(1) }"#,
            r#"new d(`rho:system:deployerId`), k in { {% @1!(2) %}[d] | {% Nil %}[k] }"#,
            r#"{% @1!(2) %}[# { @1!(2) }]"#,
            r#"new k in { k :: () }"#,
        ] {
            let signed = deploy(source);
            let input = gate_inputs([&signed].into_iter()).unwrap().remove(0);
            // the reading the gate took before the skeleton was added
            let env = normalizer_env_from_deploy(&signed).unwrap();
            let term = Compiler::source_to_adt_with_normalizer_env(source, env).unwrap();
            let sealed: Vec<_> = self_sealed_envelope(&term).into_iter().collect();
            let named = match sealed.is_empty() {
                true => named_owners(&term),
                false => Vec::new(),
            };
            assert_eq!(input.named, named, "{source}");
            assert_eq!(input.sealed, sealed, "{source}");
            assert_eq!(input.bare_stack, has_bare_stack(&term), "{source}");
            assert_eq!(
                input.static_bound,
                DeltaEstimate::of_source(&term, source.len() as u64).bound(),
                "{source}"
            );
        }
        let sealed = inputs(&[r#"{% @1!(2) %}[# { @1!(2) }]"#]).remove(0);
        assert_eq!(sealed.sealed.len(), 1);
        assert_eq!(sealed.paying_wallets(), sealed.sealed);
        // a program that does not parse is still read as nothing
        let unread = inputs(&["this is not rholang"]).remove(0);
        assert_eq!(reading(&unread).0, Vec::new());
        assert_eq!(unread.static_bound, None);
    }

    #[cfg(feature = "f1r3lang-ddl")]
    mod with_terms {
        use rholang::rust::interpreter::accounting::rev_stack::RevAmount;

        use super::*;

        struct Funded(RevAmount);

        impl crate::rust::v6::gate::WalletReader for Funded {
            fn balance(&self, _: &WalletOwner) -> Result<RevAmount, CasperError> { Ok(self.0) }
        }

        const SECOND_WALLET: &str = r#"new d(`rho:system:deployerId`), s : SystemF, k in {
            {% s!(SystemF:Term`k y`) %}[d] |
            for(@SystemF:Term`${f} ${a}` <- s) { {% s!(f) %}[k] }
        }"#;
        /// The same program with the theory taken out by hand.
        const SECOND_WALLET_PLAIN: &str = r#"new d(`rho:system:deployerId`), s, k in {
            {% s!(1) %}[d] |
            for(@[f, a] <- s) { {% s!(f) %}[k] }
        }"#;

        #[test]
        fn a_deploy_with_terms_that_names_a_second_wallet_has_it_reserved() {
            let with_terms = inputs(&[SECOND_WALLET]).remove(0);
            let plain = inputs(&[SECOND_WALLET_PLAIN]).remove(0);
            // before G-1 this deploy was read as naming nobody
            assert_eq!(with_terms.named.len(), 2);
            assert_eq!(with_terms.named[0], with_terms.deployer);
            let second = with_terms.named[1].clone();
            assert_ne!(second, with_terms.deployer);
            // the same owners, by kind, as the program without the theory
            assert_eq!(plain.named.len(), 2);
            assert_eq!(plain.named[0], plain.deployer);
            assert_eq!(
                std::mem::discriminant(&second),
                std::mem::discriminant(&plain.named[1])
            );
            assert!(with_terms.paying_wallets().contains(&second));
            assert!(with_terms.paying_wallets().contains(&with_terms.deployer));

            // no static bound: the whole limit is the demand
            assert_eq!(with_terms.static_bound, None);
            // The second wallet here is a fresh name nobody signs for, so
            // the gate refuses the deploy as it refuses the plain one.
            // Before G-1 it admitted the deploy on the deployer's wallet
            // alone. A cosigned second wallet, reserved and charged, is in
            // tests/v6/region_spec.rs.
            for input in [&with_terms, &plain] {
                let out = gate_block(
                    &Funded(RevAmount::from_u64(1_000_000)),
                    &BoundDemand,
                    std::slice::from_ref(input),
                )
                .unwrap();
                assert_eq!(
                    out.entries[0].verdict,
                    super::super::super::gate::Verdict::Refused(
                        super::super::super::gate::Refusal::ForeignSignature
                    )
                );
            }
        }

        #[test]
        fn a_deploy_that_seals_itself_is_classified_as_sealed_and_holds_no_term() {
            // sealed, in a block with deploys that use terms
            let sealed = r#"{% @1!(2) %}[# { @1!(2) }]"#;
            let read = inputs(&[SECOND_WALLET, sealed]).remove(1);
            assert_eq!(read.sealed.len(), 1);
            assert_eq!(read.named, Vec::new());
            assert_eq!(read.paying_wallets(), read.sealed);
            // a term under the hash is a sort error (rule 8) in every
            // compile, so the deploy names nobody and fails when it runs
            let refused = inputs(&[
                r#"new s : SystemF in { {% s!(SystemF:Term`k`) %}[# { s!(SystemF:Term`k`) }] }"#,
            ])
            .remove(0);
            assert_eq!(reading(&refused).0, Vec::new());
            assert_eq!(refused.sealed, Vec::new());
            assert_eq!(refused.paying_wallets(), vec![refused.deployer.clone()]);
        }

        #[test]
        fn a_deploy_using_a_theory_installed_earlier_in_the_block_classifies_the_same() {
            // the gate reads no state, so it cannot matter whether the
            // theory is installed before the block, in it, or never
            let install = r#"new install(`rho:f1r3lang:theory:install`), ack in {
                install!("SystemF", "00".hexToBytes(), *ack) }"#;
            let signed = deploy(SECOND_WALLET);
            let alone = gate_inputs([&signed].into_iter()).unwrap().remove(0);
            let installer = deploy(install);
            let after = gate_inputs([&installer, &signed].into_iter())
                .unwrap()
                .remove(1);
            assert_eq!(after, alone);
            assert_eq!(after.named.len(), 2);
        }

        #[test]
        fn a_guards_seal_is_not_among_the_paying_wallets() {
            let guarded = inputs(&[r#"new d(`rho:system:deployerId`), s : SystemF, c, k in {
                    for(@x <- c where {% x == 1 %}[k]) { s!(SystemF:Term`k`) } |
                    for(@SystemF:Term`${f} ${a}` <- s where {% true %}[d]) { Nil }
                }"#])
            .remove(0);
            assert_eq!(guarded.named, Vec::new());
            assert_eq!(guarded.paying_wallets(), vec![guarded.deployer.clone()]);
        }
    }

    fn produce() -> ProduceEvent {
        ProduceEvent {
            guard_charges: vec![],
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
            guard_charges: vec![],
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
}
