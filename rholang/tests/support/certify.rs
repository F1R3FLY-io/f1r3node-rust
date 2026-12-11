//! The certification harness of the Reified suites. A deploy plays on a play runtime, and rigged
//! replay on a replay runtime certifies it, as Casper replays a user deploy.
//!
//! It replaces the native harness of decision 47 for the ca-canary base.
//!
//! A play evaluates one deploy from the root of its pre-state. It takes a soft checkpoint before
//! the evaluation. After the evaluation, it takes the event log and reads the hot store. It
//! reverts a failed deploy to the soft checkpoint and then takes a checkpoint. So a failed deploy
//! settles at the root of its pre-state, as Casper settles it (`process_deploy`).
//!
//! The certification follows `replay_deploy_e` and `run_user_deploy` of Casper
//! (`casper/src/rust/rholang/replay_runtime.rs`). A new replay runtime starts at the root of the
//! pre-state, as `spawn_replay_runtime` starts it. The replay runtime takes a soft checkpoint.
//! Then `replay_charged` of `test_utils::resources` rigs it with the event log of play. It
//! evaluates the term with the phlo limit, the injected names and the random state of play. It
//! adds the cost of the searches of play.
//!
//! The certification reverts a failed deploy to the soft checkpoint. A failed deploy can leave
//! COMM events of the log unused, and the certification discards them, as
//! `check_replay_data_with_fix` does. Then it checks the replay data and takes a checkpoint. A
//! certification reproduces a play when three conditions hold. It gives the error codes and the
//! cost of play. It uses each COMM event of the log, and it reaches the root that play settles at.
//!
//! A block plays as `play_deploys_for_state` of Casper plays it. Each deploy plays over the state
//! that the deploys before it leave, and one checkpoint ends the block. The certification of a
//! block replays its deploys on one replay runtime, as `replay_deploys` does, and one checkpoint
//! ends the replay.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::utils::new_gstring_par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::merging::mergeable_tags::default_mergeable_tags;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoHistoryRepository, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::spaces::namespace::{self, Durability, ReifiedId};
use rholang::rust::interpreter::system_processes::Definition;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::{hash, hash_from_vec};
use rspace_plus_plus::rspace::hot_store::HotStoreState;
use rspace_plus_plus::rspace::internal::{Datum, WaitingContinuation};
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::reporting_rspace::{ReportingEvent, ReportingRspace};
use rspace_plus_plus::rspace::rspace::{RSpace, RSpaceStore};
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::MB;
use rspace_plus_plus::rspace::shared::rspace_store_manager::mk_rspace_store_manager;
use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, Produce, COMM};

use super::session::{error_code_multiset, Injections};

/// A phlo limit that no program of the suites reaches.
pub const AMPLE_LIMIT: u64 = 100_000_000;
/// The public channel that the programs forward their results to.
pub const OUT: &str = "rrs-native-out";
/// The seed of the random state of a fresh play. Replay uses the random state of play.
const SEED: &[u8] = b"rrs-certify-random";
/// The map size of the LMDB store of a chain that a restart test opens.
const LMDB_MAP_SIZE: usize = 256 * MB;

/// The play space of a runtime. A clone shares the history handle of the space, so it gives the
/// repository of the latest checkpoint.
pub type PlaySpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
/// The replay space of a validator.
pub type ReplaySpace = ReplayRSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
/// The replay space of a reporting node.
pub type ReportingSpace = ReportingRspace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
/// The events that a reporting replay reports, in report order.
pub type Report = Vec<ReportingEvent<Par, BindPattern, ListParWithRandom, TaggedContinuation>>;
/// A snapshot of every map of a hot store: data, waiting continuations and join entries.
pub type HotState = HotStoreState<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

/// The random state of a fresh play.
pub fn random() -> Blake2b512Random { Blake2b512Random::create_from_bytes(SEED) }

/// The initial phlo of a deploy whose phlo limit is `limit`.
pub fn initial_phlo(limit: u64) -> Cost {
    Cost::create(
        i64::try_from(limit).expect("a phlo limit fits an i64"),
        "deploy",
    )
}

// ─── Runtimes ──────────────────────────────────────────────────────────────────────────────────

/// The replay side of a store: the replay space over the history of the play space, as a
/// validator holds it, and the extra system processes of the play runtime.
#[derive(Clone)]
pub struct Validator {
    replay: ReplaySpace,
    store: RSpaceStore,
    processes: fn() -> Vec<Definition>,
}

impl Validator {
    /// A replay runtime at the root `root`, as Casper spawns it for the replay of a block
    /// (`spawn_replay_runtime`). It installs the extra system processes of the play runtime.
    pub async fn runtime(&self, root: &Blake2b256Hash) -> RhoRuntimeImpl {
        let space = self
            .replay
            .spawn(root)
            .expect("spawn the replay space at the root");
        create_replay_rho_runtime(
            space,
            Arc::new(default_mergeable_tags()),
            false,
            &mut (self.processes)(),
            ExternalServices::noop(),
        )
        .await
        .expect("a replay runtime")
    }

    /// A reporting replay runtime at the root `root`, and its reporting space, as a reporting
    /// node replays a block (`casper/src/rust/reporting_casper.rs`).
    pub async fn reporting_runtime(
        &self,
        root: &Blake2b256Hash,
    ) -> (RhoRuntimeImpl, ReportingSpace) {
        let space = ReportingSpace::create(self.store.clone(), Arc::new(Box::new(Matcher)))
            .expect("a reporting space over the store");
        let mut runtime = create_replay_rho_runtime(
            space.clone(),
            Arc::new(default_mergeable_tags()),
            false,
            &mut (self.processes)(),
            ExternalServices::noop(),
        )
        .await
        .expect("a reporting runtime");
        runtime
            .reset(root)
            .await
            .expect("reset the reporting runtime to the root");
        (runtime, space)
    }

    /// Certifies the deploy `term` by rigged replay from the root `root` against the event log
    /// `log` of its play. The replay uses the phlo limit `limit`, the random state `random` and
    /// the injected names `injections` of play.
    pub async fn certify(
        &self,
        root: &Blake2b256Hash,
        log: Vec<Event>,
        term: &str,
        limit: u64,
        random: Blake2b512Random,
        injections: Injections,
    ) -> Certification {
        let mut runtime = self.runtime(root).await;
        let evaluation = replay(&mut runtime, log, term, limit, random, injections).await;
        settle(&mut runtime, evaluation).await
    }

    /// Certifies the deploy `term` like [`Validator::certify`] on a reporting replay runtime.
    /// The result also holds the report, which the reporting space gives before the checkpoint.
    pub async fn certify_reporting(
        &self,
        root: &Blake2b256Hash,
        log: Vec<Event>,
        term: &str,
        limit: u64,
        random: Blake2b512Random,
        injections: Injections,
    ) -> (Certification, Report) {
        let (mut runtime, space) = self.reporting_runtime(root).await;
        let evaluation = replay(&mut runtime, log, term, limit, random, injections).await;
        let report = space
            .get_report()
            .expect("read the report of the replay")
            .into_iter()
            .flat_map(|batch| batch.events)
            .collect();
        (settle(&mut runtime, evaluation).await, report)
    }
}

/// A play runtime over a fresh in-memory store at the empty root, its play space and the
/// validator of the store. The play runtime and each replay runtime install the extra system
/// processes of `processes`, as the session of a factory test installs the test framework
/// contracts (`reified_factory.rs`).
pub async fn fresh_runtimes_with(
    processes: fn() -> Vec<Definition>,
) -> (RhoRuntimeImpl, PlaySpace, Validator) {
    let mut manager = InMemoryStoreManager::new();
    let store = manager.r_space_stores().await.expect("in-memory stores");
    let (space, replay) = PlaySpace::create_with_replay(store.clone(), Arc::new(Box::new(Matcher)))
        .expect("an in-memory play and replay space");
    space.create_checkpoint().await.expect("the empty root");
    let runtime = play_runtime(space.clone(), &mut processes()).await;
    let validator = Validator {
        replay,
        store,
        processes,
    };
    (runtime, space, validator)
}

/// A play runtime over `space`, with the extra system processes `processes`.
pub async fn play_runtime(space: PlaySpace, processes: &mut Vec<Definition>) -> RhoRuntimeImpl {
    create_rho_runtime(
        space,
        Arc::new(default_mergeable_tags()),
        false,
        processes,
        ExternalServices::noop(),
    )
    .await
    .expect("a play runtime")
}

// ─── Play ──────────────────────────────────────────────────────────────────────────────────────

/// The play of one deploy.
pub struct Played {
    /// The result of the evaluation.
    pub result: EvaluateResult,
    /// The event log of the evaluation.
    pub log: Vec<Event>,
    /// The history repository of the pre-state.
    pub history: RhoHistoryRepository,
    /// The replay side of the store of the play.
    pub validator: Validator,
    /// The root after the play. A deploy that succeeds gives its post-state root. Play reverts a
    /// failed deploy, so a failed deploy gives the root of its pre-state.
    pub root: Blake2b256Hash,
    /// The values on [`OUT`] after the evaluation, one Debug form for each datum, sorted.
    pub outputs: Vec<String>,
    /// The pars of each datum on [`OUT`] after the evaluation, in the order of their Debug forms.
    pub out: Vec<Vec<Par>>,
    /// The random state of the deploy.
    pub random: Blake2b512Random,
    /// The volatile channels (ids with an ephemeral KIND) that hold records in the hot store
    /// after the evaluation and before the revert or the checkpoint. The sweep at the end of
    /// each root evaluation leaves none (P7, design v3 VR-2).
    ///
    /// Changed by the base change to ca-canary (owner ruling B10): the data-only sweep keeps
    /// the waiting continuations and the join entries of volatile channels, so only records
    /// count ([`hot_store_records`]).
    pub residue: Vec<Par>,
    /// The durable space channels that hold records, waiting continuations or join entries in
    /// the hot store after the evaluation and before the revert or the checkpoint (P7).
    pub durable: Vec<Par>,
    /// The normalizer env of the play: the ids that the test injects through `rho:rrs:test:*`
    /// URNs (P7). Replay normalizes the term with the same env.
    pub injections: Injections,
    /// The root before the play: the last checkpoint root of the runtime (P9).
    pub pre_root: Blake2b256Hash,
    /// The hashed keys of the hot-store snapshot after the evaluation, without the installed
    /// maps: the candidates of the merge-level coverage check (P9 design v2, amendment A4).
    pub snapshot_keys: SnapshotKeys,
    /// The channels that the event log names, by hash. The pars come from the hot-store snapshot
    /// after the evaluation.
    pub channels: BTreeMap<Blake2b256Hash, Par>,
    /// The phlo that the evaluation charged before its refunds. ca-canary holds the refunds as
    /// credits and settles them after the evaluation, so a deploy runs out of phlo when its
    /// charges exceed its limit (`CostManager::charge`). The cost of the result is the charges
    /// less the credits.
    ///
    /// Added by the base change to ca-canary (rulings B5 and B8).
    pub charged: i64,
}

/// Plays `term` as one deploy whose phlo limit is `limit`, on a fresh runtime.
pub async fn fresh_play(term: &str, limit: u64) -> Played {
    let (mut runtime, space, validator) = fresh_runtimes_with(Vec::new).await;
    let history = space.get_history_repository();
    play_on(
        &mut runtime,
        history,
        validator,
        term,
        limit,
        random(),
        Injections::new(),
    )
    .await
}

/// Plays `term` with the random state `random` and the injected ids `injections` on `runtime`,
/// from its current root, as Casper processes a user deploy (`process_deploy`).
async fn play_on(
    runtime: &mut RhoRuntimeImpl,
    history: RhoHistoryRepository,
    validator: Validator,
    term: &str,
    limit: u64,
    random: Blake2b512Random,
    injections: Injections,
) -> Played {
    let pre_root = runtime.get_root().await;
    let fallback = runtime.create_soft_checkpoint().await;
    let result = runtime
        .evaluate(
            term,
            initial_phlo(limit),
            injections.clone(),
            random.clone(),
        )
        .await
        .expect("play evaluates");
    let charged = initial_phlo(limit).value - runtime.cost.get().value;
    let soft = runtime.create_soft_checkpoint().await;
    let log: Vec<Event> = soft.log;
    let outputs = outputs_of(runtime).await;
    let out = out_values_of(runtime).await;
    let residue = hot_store_records(&soft.cache_snapshot, Durability::Ephemeral);
    let durable = hot_store_residue(&soft.cache_snapshot, Durability::Durable);
    let snapshot_keys = snapshot_keys(&soft.cache_snapshot);
    let channels = logged_channels(&soft.cache_snapshot, &log);
    if !result.errors.is_empty() {
        runtime.revert_to_soft_checkpoint(fallback).await;
    }
    let root = runtime.create_checkpoint().await.root;
    Played {
        result,
        log,
        history,
        validator,
        root,
        outputs,
        out,
        random,
        residue,
        durable,
        injections,
        pre_root,
        snapshot_keys,
        channels,
        charged,
    }
}

/// The values on [`OUT`], one Debug form for each datum, sorted.
async fn outputs_of(runtime: &RhoRuntimeImpl) -> Vec<String> {
    let mut outputs: Vec<String> = out_values_of(runtime)
        .await
        .iter()
        .map(|pars| format!("{pars:?}"))
        .collect();
    outputs.sort_unstable();
    outputs
}

/// The pars of each datum on [`OUT`], in the order of their Debug forms.
async fn out_values_of(runtime: &RhoRuntimeImpl) -> Vec<Vec<Par>> {
    let channel = new_gstring_par(OUT.to_string(), Vec::new(), false);
    let mut values: Vec<Vec<Par>> = runtime
        .get_data(&channel)
        .await
        .into_iter()
        .map(|datum| datum.a.pars)
        .collect();
    values.sort_by_cached_key(|pars| format!("{pars:?}"));
    values
}

/// The channels of the hot-store snapshot `state` that `log` names, by hash.
fn logged_channels(state: &HotState, log: &[Event]) -> BTreeMap<Blake2b256Hash, Par> {
    let named: BTreeSet<&Blake2b256Hash> = log.iter().flat_map(event_channels).collect();
    let mut channels = BTreeMap::new();
    let mut keep = |channel: &Par| {
        let key = hash(channel);
        if named.contains(&key) {
            channels.entry(key).or_insert_with(|| channel.clone());
        }
    };
    for shard in state.data.iter() {
        for channel in shard.keys() {
            keep(channel);
        }
    }
    for shard in state.continuations.iter() {
        for group in shard.keys() {
            for channel in group {
                keep(channel);
            }
        }
    }
    for shard in state.joins.iter() {
        for (channel, joins) in shard.iter() {
            keep(channel);
            for member in joins.iter().flatten() {
                keep(member);
            }
        }
    }
    channels
}

/// The hashed keys of the data, continuation and join maps of a hot-store snapshot, sorted and
/// without duplicates. The installed maps are left out (`hot_store.rs`, `HotStoreState`): the
/// installed contracts change only at bootstrap (P9 design v2, amendment A4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnapshotKeys {
    /// The hashes of the channels of the data map (`hash(channel)`).
    pub data: Vec<Blake2b256Hash>,
    /// The hashes of the channel groups of the continuation map (`hash_from_vec(channels)`).
    pub continuations: Vec<Blake2b256Hash>,
    /// The hashes of the channels of the join map (`hash(channel)`).
    pub joins: Vec<Blake2b256Hash>,
}

/// The [`SnapshotKeys`] of the hot-store snapshot `state`.
pub fn snapshot_keys(state: &HotState) -> SnapshotKeys {
    let mut keys = SnapshotKeys::default();
    for shard in state.data.iter() {
        keys.data.extend(shard.keys().map(hash));
    }
    for shard in state.continuations.iter() {
        keys.continuations.extend(shard.keys().map(hash_from_vec));
    }
    for shard in state.joins.iter() {
        keys.joins.extend(shard.keys().map(hash));
    }
    for list in [&mut keys.data, &mut keys.continuations, &mut keys.joins] {
        list.sort();
        list.dedup();
    }
    keys
}

/// The space-scoped channels of the durability `durability` that hold records, waiting
/// continuations or join entries in the hot-store snapshot `state`, sorted by their Debug form
/// (P7, design v3 VR-2). A swept channel keeps an empty entry (F31), which does not count.
pub fn hot_store_residue(state: &HotState, durability: Durability) -> Vec<Par> {
    let mut residue: Vec<Par> = Vec::new();
    for shard in state.data.iter() {
        for (channel, data) in shard.iter() {
            if !data.is_empty() {
                residue.push(channel.clone());
            }
        }
    }
    for shard in state.continuations.iter() {
        for (channels, waiters) in shard.iter() {
            if !waiters.is_empty() {
                residue.extend(channels.iter().cloned());
            }
        }
    }
    for shard in state.joins.iter() {
        for (channel, joins) in shard.iter() {
            if !joins.is_empty() {
                residue.push(channel.clone());
                residue.extend(joins.iter().flatten().cloned());
            }
        }
    }
    residue.retain(|channel| space_durability(channel) == Some(durability));
    residue.sort_by_cached_key(|channel| format!("{channel:?}"));
    residue.dedup();
    residue
}

/// The space-scoped channels of the durability `durability` that hold records in the hot-store
/// snapshot `state`, sorted by their Debug form. A swept channel keeps an empty entry (F31),
/// which does not count.
///
/// Added by the base change to ca-canary (owner ruling B10): the data-only sweep removes the
/// records of the volatile channels and keeps their waiting continuations and join entries.
/// So the residue of the sweep is the volatile channels with records.
pub fn hot_store_records(state: &HotState, durability: Durability) -> Vec<Par> {
    let mut records: Vec<Par> = Vec::new();
    for shard in state.data.iter() {
        for (channel, data) in shard.iter() {
            if !data.is_empty() {
                records.push(channel.clone());
            }
        }
    }
    records.retain(|channel| space_durability(channel) == Some(durability));
    records.sort_by_cached_key(|channel| format!("{channel:?}"));
    records.dedup();
    records
}

/// The durability of a space-scoped channel, or `None` for any other channel.
fn space_durability(channel: &Par) -> Option<Durability> {
    match namespace::reified_id_of(channel)? {
        ReifiedId::Config(space)
        | ReifiedId::SpaceCounter(space)
        | ReifiedId::CollectionCounter(space, _)
        | ReifiedId::Data(space, _)
        | ReifiedId::PathIndex(space, _)
        | ReifiedId::Allocator(space)
        | ReifiedId::Handle(space)
        | ReifiedId::Name(space, _) => Some(space.durability),
        ReifiedId::Op(_)
        | ReifiedId::Matcher(..)
        | ReifiedId::Body(..)
        | ReifiedId::Reserved(..) => None,
    }
}

// ─── Chains ────────────────────────────────────────────────────────────────────────────────────

/// A play runtime that plays deploys one after another, as consecutive blocks do. Each deploy
/// starts from the root of the deploy before it, with the random state of its label. The
/// validator of the chain certifies each play from that root.
pub struct Chain {
    runtime: RhoRuntimeImpl,
    space: PlaySpace,
    validator: Validator,
}

impl Chain {
    /// A chain over the empty state.
    pub async fn new() -> Self {
        let (runtime, space, validator) = fresh_runtimes_with(Vec::new).await;
        Self {
            runtime,
            space,
            validator,
        }
    }

    /// Plays `term` with the random state of `label` and the phlo limit `limit`. The play keeps
    /// the history repository of the latest checkpoint, the pre-state of the deploy.
    pub async fn play(&mut self, term: &str, label: &str, limit: u64) -> Played {
        self.play_with(term, label, limit, Injections::new()).await
    }

    /// Plays `term` like [`Chain::play`], with the injected ids `injections` (P7).
    pub async fn play_with(
        &mut self,
        term: &str,
        label: &str,
        limit: u64,
        injections: Injections,
    ) -> Played {
        let random = Blake2b512Random::create_from_bytes(label.as_bytes());
        let history = self.space.get_history_repository();
        play_on(
            &mut self.runtime,
            history,
            self.validator.clone(),
            term,
            limit,
            random,
            injections,
        )
        .await
    }

    /// A chain at the root `root` of this chain's history with a new runtime, as a node that
    /// restarts reads its state: a spawned space with an empty hot store (`RSpace::spawn`), and
    /// a new reducer with no state of this chain's runtime (P7, design v3 RH-1).
    pub async fn restarted(&self, root: &Blake2b256Hash) -> Self {
        let space = self
            .space
            .spawn(root)
            .expect("spawn a space over the history of the chain");
        Self::at(space, self.validator.clone(), root).await
    }

    /// A chain over the LMDB store in `directory`: at the root `root` of the store, or at the
    /// empty root of a new store when `root` is `None`. Each child process of a restart test
    /// opens the store that an earlier child wrote (P7, `reified_restart_rehydrate.rs`).
    pub async fn open(directory: &Path, root: Option<&Blake2b256Hash>) -> Self {
        let mut manager = mk_rspace_store_manager(directory.to_path_buf(), LMDB_MAP_SIZE);
        let store = manager
            .r_space_stores()
            .await
            .expect("open the LMDB RSpace stores");
        let (space, replay) =
            PlaySpace::create_with_replay(store.clone(), Arc::new(Box::new(Matcher)))
                .expect("an LMDB play and replay space");
        let validator = Validator {
            replay,
            store,
            processes: Vec::new,
        };
        match root {
            Some(root) => Self::at(space, validator, root).await,
            None => {
                space.create_checkpoint().await.expect("the empty root");
                let runtime = play_runtime(space.clone(), &mut Vec::new()).await;
                Self {
                    runtime,
                    space,
                    validator,
                }
            }
        }
    }

    /// A chain over `space` with a new runtime reset to `root`.
    async fn at(space: PlaySpace, validator: Validator, root: &Blake2b256Hash) -> Self {
        let mut runtime = play_runtime(space.clone(), &mut Vec::new()).await;
        runtime
            .reset(root)
            .await
            .expect("reset the runtime to the root");
        Self {
            runtime,
            space,
            validator,
        }
    }

    /// Resets the runtime of the chain to `root`, as a rollback to an earlier root does (P7,
    /// design v3 RH-2).
    pub async fn reset(&mut self, root: &Blake2b256Hash) {
        self.runtime
            .reset(root)
            .await
            .expect("reset the chain to the root");
    }

    /// Evaluates `term` as one deploy with the random state of `label` and the phlo limit
    /// `limit`. It takes no soft checkpoint, scans no store and takes no checkpoint, so a
    /// benchmark measures the deploy alone (P10 step S8).
    pub async fn evaluate(
        &mut self,
        term: &str,
        label: &str,
        limit: u64,
    ) -> Result<EvaluateResult, InterpreterError> {
        let random = Blake2b512Random::create_from_bytes(label.as_bytes());
        self.runtime
            .evaluate(term, initial_phlo(limit), Injections::new(), random)
            .await
    }

    /// Creates the checkpoint of the chain's runtime and returns its root (P10 step S8).
    pub async fn checkpoint(&mut self) -> Blake2b256Hash {
        self.runtime.create_checkpoint().await.root
    }

    /// The space-scoped channels of the durability `durability` that hold records or waiting
    /// continuations in the hot store of the chain's runtime (P7).
    pub async fn space_channels(&self, durability: Durability) -> Vec<Par> {
        hot_store_residue(&self.space.get_store().snapshot(), durability)
    }

    /// The history repository of the latest checkpoint or reset of the chain: the pre-state of
    /// its next deploy (P7).
    pub fn history(&self) -> RhoHistoryRepository { self.space.get_history_repository() }

    /// The replay side of the store of the chain.
    pub fn validator(&self) -> &Validator { &self.validator }

    /// The pars of each datum on the string channel `channel`.
    pub async fn values(&self, channel: &str) -> Vec<Vec<Par>> {
        self.runtime
            .get_data(&new_gstring_par(channel.to_string(), Vec::new(), false))
            .await
            .into_iter()
            .map(|datum| datum.a.pars)
            .collect()
    }

    /// The data on `channel`.
    pub async fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.runtime.get_data(channel).await
    }

    /// The waiting continuations on `channel` (P7).
    pub async fn waiters(
        &self,
        channel: &Par,
    ) -> Vec<WaitingContinuation<BindPattern, TaggedContinuation>> {
        self.runtime.get_continuations(vec![channel.clone()]).await
    }

    /// The volatile channels with records in the hot store of the chain's runtime (P7, design v3
    /// VR-2). The space of the chain shares the hot store of its runtime.
    ///
    /// Changed by the base change to ca-canary (owner ruling B10): only records count
    /// ([`hot_store_records`]).
    pub async fn residue(&self) -> Vec<Par> {
        hot_store_records(&self.space.get_store().snapshot(), Durability::Ephemeral)
    }

    /// Runs `term` as an exploratory deploy of Casper, as `play_exploratory_deploy` runs it. A
    /// runtime spawned at the latest checkpoint root of the chain evaluates the term, and then
    /// the chain drops that runtime, so the chain keeps its state. A deploy error is the error of
    /// the exploratory deploy, as `capture_results_with_errors` reports it.
    pub async fn explore(&mut self, term: &str) -> Result<Explored, InterpreterError> {
        let root = self.space.get_history_repository().root();
        let space = self
            .space
            .spawn(&root)
            .expect("spawn a space at the root of the chain");
        let runtime = play_runtime(space.clone(), &mut (self.validator.processes)()).await;
        let result = runtime
            .evaluate(term, initial_phlo(AMPLE_LIMIT), Injections::new(), random())
            .await?;
        let residue = hot_store_records(&space.get_store().snapshot(), Durability::Ephemeral);
        match result.errors.first() {
            Some(error) => Err(error.clone()),
            None => Ok(Explored { result, residue }),
        }
    }
}

/// An exploratory deploy of a [`Chain`]: its result, and the volatile channels with records in
/// the hot store of its runtime after the evaluation.
pub struct Explored {
    pub result: EvaluateResult,
    pub residue: Vec<Par>,
}

// ─── Certification ─────────────────────────────────────────────────────────────────────────────

/// The certification of a play by rigged replay.
pub struct Certification {
    /// The result of the replay, with the cost of the searches of play.
    pub evaluation: Result<EvaluateResult, InterpreterError>,
    /// The replay data check: replay used each COMM event of the log of play.
    pub complete: Result<(), String>,
    /// The root of the checkpoint after the replay data check.
    pub root: Result<Blake2b256Hash, String>,
}

/// Evaluates `term` on the rigged replay runtime `runtime`, as `run_user_deploy` of Casper does.
/// A soft checkpoint comes first. `replay_charged` rigs the runtime with `log`, evaluates the
/// term and adds the cost of the searches of play. A failed deploy goes back to the soft
/// checkpoint.
async fn replay(
    runtime: &mut RhoRuntimeImpl,
    log: Vec<Event>,
    term: &str,
    limit: u64,
    random: Blake2b512Random,
    injections: Injections,
) -> Result<EvaluateResult, InterpreterError> {
    let fallback = runtime.create_soft_checkpoint().await;
    let evaluation =
        replay_charged(runtime, log, term, initial_phlo(limit), injections, random).await;
    if !succeeded(&evaluation) {
        runtime.revert_to_soft_checkpoint(fallback).await;
    }
    evaluation
}

/// True when `evaluation` is a result without errors.
fn succeeded(evaluation: &Result<EvaluateResult, InterpreterError>) -> bool {
    matches!(evaluation, Ok(result) if result.errors.is_empty())
}

/// Checks the replay data of `runtime` after the evaluation `evaluation`, as
/// `check_replay_data_with_fix` of Casper does. A failed deploy can leave COMM events of its log
/// unused. The check discards them, because the revert keeps the replay data.
async fn check(
    runtime: &mut RhoRuntimeImpl,
    evaluation: &Result<EvaluateResult, InterpreterError>,
) -> Result<(), String> {
    match runtime.check_replay_data().await {
        Ok(()) => Ok(()),
        Err(InterpreterError::RSpaceError(RSpaceError::UnusedCommEvent { .. }))
            if !succeeded(evaluation) =>
        {
            runtime.rig(Vec::new()).await.map_err(|error| {
                format!("discard the unused COMM events of a failed deploy: {error}")
            })
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Checks the replay data of `runtime` after the evaluation `evaluation` ([`check`]), and takes
/// the checkpoint.
async fn settle(
    runtime: &mut RhoRuntimeImpl,
    evaluation: Result<EvaluateResult, InterpreterError>,
) -> Certification {
    let complete = check(runtime, &evaluation).await;
    let root = match &complete {
        Ok(()) => Ok(runtime.create_checkpoint().await.root),
        Err(error) => Err(format!(
            "the replay data check fails, so replay takes no checkpoint: {error}"
        )),
    };
    Certification {
        evaluation,
        complete,
        root,
    }
}

/// Certifies `played` by rigged replay from its pre-state against its event log, as a validator
/// replays it.
pub async fn certify(played: &Played, term: &str, limit: u64) -> Certification {
    played
        .validator
        .certify(
            &played.pre_root,
            played.log.clone(),
            term,
            limit,
            played.random.clone(),
            played.injections.clone(),
        )
        .await
}

/// The verdict of `certification` on the play with the result `result`. It is `Ok` when the
/// replay gives the error codes and the cost of play and uses each COMM event of the log. When
/// `root` is a root, the replay must also reach it. The error lists each difference.
///
/// Changed by decision 164: replay must give the error codes of play as a multiset
/// ([`error_code_multiset`]). Before, the codes also had to come in the order of play.
pub fn verdict(
    result: &EvaluateResult,
    root: Option<&Blake2b256Hash>,
    certification: &Certification,
) -> Result<(), String> {
    let evaluation = certification
        .evaluation
        .as_ref()
        .map_err(|error| format!("replay evaluates with an error: {error:?}"))?;
    let mut differences = Vec::with_capacity(4);
    let (replayed, played) = (
        error_code_multiset(&evaluation.errors),
        error_code_multiset(&result.errors),
    );
    if replayed != played {
        differences.push(format!("error codes: replay {replayed:?}, play {played:?}"));
    }
    if evaluation.cost.value != result.cost.value {
        differences.push(format!(
            "cost: replay {}, play {}",
            evaluation.cost.value, result.cost.value
        ));
    }
    if let Err(error) = &certification.complete {
        differences.push(format!("replay data: {error}"));
    }
    match (root, &certification.root) {
        (Some(root), Ok(reached)) if reached != root => {
            differences.push(format!("root: replay {reached:?}, play {root:?}"))
        }
        (Some(_), Err(error)) => differences.push(format!("root: {error}")),
        (Some(_), Ok(_)) | (None, _) => {}
    }
    match differences.is_empty() {
        true => Ok(()),
        false => Err(differences.join(" | ")),
    }
}

/// Checks that `certification` reproduces `played`: the error codes, the cost and the root of
/// play, and each COMM event of its log.
pub fn assert_reproduces(label: &str, played: &Played, certification: &Certification) {
    assert_certified(label, &played.result, Some(&played.root), certification);
}

/// Checks that `certification` reproduces the play with the result `result`, as
/// [`assert_reproduces`] does. The replay must reach the root `root` when it is a root.
pub fn assert_certified(
    label: &str,
    result: &EvaluateResult,
    root: Option<&Blake2b256Hash>,
    certification: &Certification,
) {
    if let Err(differences) = verdict(result, root, certification) {
        panic!("{label}: replay does not reproduce play: {differences}");
    }
}

/// True when the certification rejects the play: replay evaluates with an error, its deploy
/// fails, it leaves a COMM event of the log unused, or it takes no checkpoint.
pub fn rejected(certification: &Certification) -> bool {
    match &certification.evaluation {
        Err(_) => true,
        Ok(evaluation) => {
            !evaluation.errors.is_empty()
                || certification.complete.is_err()
                || certification.root.is_err()
        }
    }
}

// ─── Blocks ────────────────────────────────────────────────────────────────────────────────────

/// One deploy of a block: its term, its phlo limit and its label. The label seeds the random
/// state of the deploy, as in a session.
pub struct BlockDeploy {
    pub term: String,
    pub label: String,
    pub limit: u64,
}

impl BlockDeploy {
    /// The random state of the deploy.
    fn random(&self) -> Blake2b512Random {
        Blake2b512Random::create_from_bytes(self.label.as_bytes())
    }
}

/// A block that played on a fresh store under the block protocol of Casper.
pub struct PlayedBlock {
    /// The result and the event log of each deploy, in block order.
    pub deploys: Vec<(EvaluateResult, Vec<Event>)>,
    /// The root before the block.
    pub pre_root: Blake2b256Hash,
    /// The root of the one checkpoint of the block.
    pub root: Blake2b256Hash,
    /// The replay side of the store of the block.
    pub validator: Validator,
}

/// Plays `deploys` as one block on a fresh store, as `play_deploys_for_state` of Casper plays
/// them. Each deploy plays as `process_deploy` plays it: a soft checkpoint, the evaluation, the
/// event log, and the revert of a failed deploy. So each deploy plays over the state that the
/// deploys before it leave. One checkpoint ends the block.
pub async fn play_block(deploys: &[BlockDeploy]) -> PlayedBlock {
    let (mut runtime, _, validator) = fresh_runtimes_with(Vec::new).await;
    let pre_root = runtime.get_root().await;
    let mut played = Vec::with_capacity(deploys.len());
    for deploy in deploys {
        let fallback = runtime.create_soft_checkpoint().await;
        let result = runtime
            .evaluate(
                &deploy.term,
                initial_phlo(deploy.limit),
                Injections::new(),
                deploy.random(),
            )
            .await
            .unwrap_or_else(|error| panic!("{}: play returns no result: {error:?}", deploy.label));
        let log = runtime.take_event_log().await;
        if !result.errors.is_empty() {
            runtime.revert_to_soft_checkpoint(fallback).await;
        }
        played.push((result, log));
    }
    let checkpoint = runtime.create_checkpoint().await;
    assert!(
        checkpoint.log.is_empty(),
        "play takes the event log of each deploy of the block"
    );
    PlayedBlock {
        deploys: played,
        pre_root,
        root: checkpoint.root,
        validator,
    }
}

/// The certification of a block by rigged replay.
pub struct BlockCertification {
    /// The replay result and the replay data check of each deploy that replayed, in block order.
    pub deploys: Vec<(Result<EvaluateResult, InterpreterError>, Result<(), String>)>,
    /// The root of the one checkpoint after the block.
    pub root: Result<Blake2b256Hash, String>,
}

/// Certifies `block`, the play of `deploys`, by rigged replay on one replay runtime from the
/// root before the block, as `replay_deploys` of Casper does. Each deploy replays as
/// `replay_deploy_e` replays it, over the state that the deploys before it leave, and its replay
/// data check follows it. A failed check ends the replay of the block, as it does in Casper. One
/// checkpoint ends the block.
pub async fn certify_block(deploys: &[BlockDeploy], block: &PlayedBlock) -> BlockCertification {
    let mut runtime = block.validator.runtime(&block.pre_root).await;
    let mut certified = Vec::with_capacity(deploys.len());
    for (deploy, (_, log)) in deploys.iter().zip(&block.deploys) {
        let evaluation = replay(
            &mut runtime,
            log.clone(),
            &deploy.term,
            deploy.limit,
            deploy.random(),
            Injections::new(),
        )
        .await;
        let complete = check(&mut runtime, &evaluation).await;
        let failed = complete.is_err();
        certified.push((evaluation, complete));
        if failed {
            return BlockCertification {
                deploys: certified,
                root: Err("a replay data check fails, so replay takes no checkpoint".to_string()),
            };
        }
    }
    let root = Ok(runtime.create_checkpoint().await.root);
    BlockCertification {
        deploys: certified,
        root,
    }
}

/// Checks that `certification` reproduces `block`. Each deploy replays with the error codes and
/// the cost of its play and uses each COMM event of its log, and replay reaches the root of the
/// block.
///
/// Changed by decision 164: each deploy compares its error codes as a multiset, as [`verdict`]
/// does.
pub fn assert_block_certified(
    label: &str,
    block: &PlayedBlock,
    certification: &BlockCertification,
) {
    assert_eq!(
        certification.deploys.len(),
        block.deploys.len(),
        "{label}: replay replays each deploy of the block"
    );
    for (index, ((result, _), (evaluation, complete))) in
        block.deploys.iter().zip(&certification.deploys).enumerate()
    {
        let evaluation = evaluation.as_ref().unwrap_or_else(|error| {
            panic!("{label}, deploy {index}: replay evaluates with an error: {error:?}")
        });
        assert_eq!(
            error_code_multiset(&evaluation.errors),
            error_code_multiset(&result.errors),
            "{label}, deploy {index}: the error codes"
        );
        assert_eq!(
            evaluation.cost.value, result.cost.value,
            "{label}, deploy {index}: the cost"
        );
        assert_eq!(
            complete,
            &Ok(()),
            "{label}, deploy {index}: replay uses each COMM event of the log"
        );
    }
    assert_eq!(
        certification.root.as_ref(),
        Ok(&block.root),
        "{label}: the root of the block"
    );
}

// ─── Event logs ────────────────────────────────────────────────────────────────────────────────

/// Added by decision 93 (decision 111): the events of `log` without their arrival order. The
/// first part holds the Debug forms of the COMMs, sorted. The second part holds the Debug forms
/// of the distinct events, sorted.
pub fn unordered_log(log: &[Event]) -> (Vec<String>, Vec<String>) {
    let mut comms: Vec<String> = log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .map(|event| format!("{event:?}"))
        .collect();
    comms.sort_unstable();
    let mut events: Vec<String> = log.iter().map(|event| format!("{event:?}")).collect();
    events.sort_unstable();
    events.dedup();
    (comms, events)
}

/// The tagged bincode bytes of an event log, as a block carries it to another process: `0` and
/// a COMM, or `1` and an IO event (P7, `reified_restart_rehydrate.rs`). The COMM of ca-canary has
/// no serde, so its entry holds the bincode bytes of its fields ([`encode_comm`]).
pub fn encode_log(log: &[Event]) -> Vec<u8> {
    let entries: Vec<(u8, Vec<u8>)> = log
        .iter()
        .map(|event| match event {
            Event::Comm(comm) => (0, encode_comm(comm)),
            Event::IoEvent(io) => (1, bincode::serialize(io).expect("serialize an IO event")),
        })
        .collect();
    bincode::serialize(&entries).expect("serialize a log")
}

/// The bincode bytes of the fields of `comm`: its consume, its produces, its peeks and its
/// repeat counts.
fn encode_comm(comm: &COMM) -> Vec<u8> {
    bincode::serialize(&(
        &comm.consume,
        &comm.produces,
        &comm.peeks,
        &comm.times_repeated,
    ))
    .expect("serialize a COMM")
}

/// The COMM of the bytes of [`encode_comm`].
fn decode_comm(bytes: &[u8]) -> COMM {
    let (consume, produces, peeks, times_repeated): (
        Consume,
        Vec<Produce>,
        BTreeSet<i32>,
        BTreeMap<Produce, i32>,
    ) = bincode::deserialize(bytes).expect("decode a COMM");
    COMM {
        consume,
        produces,
        peeks,
        times_repeated,
    }
}

/// The event log of the bytes of [`encode_log`].
pub fn decode_log(bytes: &[u8]) -> Vec<Event> {
    let entries: Vec<(u8, Vec<u8>)> = bincode::deserialize(bytes).expect("decode a log");
    entries
        .into_iter()
        .map(|(tag, bytes)| match tag {
            0 => Event::Comm(decode_comm(&bytes)),
            1 => Event::IoEvent(bincode::deserialize(&bytes).expect("decode an IO event")),
            other => panic!("unknown log entry tag {other}"),
        })
        .collect()
}

/// The hashes of the channels that `event` names: the channel of a produce, the channels of a
/// consume, and the channels of the consume and of the produces of a COMM.
pub fn event_channels(event: &Event) -> Vec<&Blake2b256Hash> {
    match event {
        Event::IoEvent(IOEvent::Produce(produce)) => vec![&produce.channel_hash],
        Event::IoEvent(IOEvent::Consume(consume)) => consume.channel_hashes.iter().collect(),
        Event::Comm(comm) => comm
            .consume
            .channel_hashes
            .iter()
            .chain(comm.produces.iter().map(|produce| &produce.channel_hash))
            .collect(),
    }
}

/// True when `channel` is a channel of a space: a Reified id other than an op channel.
pub fn is_space_channel(channel: &Par) -> bool {
    !matches!(
        namespace::reified_id_of(channel),
        None | Some(ReifiedId::Op(_))
    )
}

/// The space channels that the event log of `played` names, by hash.
pub fn logged_space_channels(played: &Played) -> BTreeMap<Blake2b256Hash, Par> {
    played
        .channels
        .iter()
        .filter(|(_, channel)| is_space_channel(channel))
        .map(|(key, channel)| (key.clone(), channel.clone()))
        .collect()
}

/// True when `event` names a channel of `space`.
pub fn space_event(event: &Event, space: &BTreeMap<Blake2b256Hash, Par>) -> bool {
    event_channels(event)
        .into_iter()
        .any(|key| space.contains_key(key))
}
