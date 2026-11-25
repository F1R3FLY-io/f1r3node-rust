#[allow(dead_code)]
mod reference_tuplespace;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use reference_tuplespace::{
    ContinuationEntry, DatumEntry, Guard, GuardedContinuation, GuardingMatch, ModeReport,
    Operation, Pattern, PropertyTally, SpaceUnderTest, TestContents, TestOperation, TestReference,
    TestRendezvous, TraceLabel, contents_of_rows, generate_program, observed_comm,
    rendezvous_of_candidate, run_trace_from,
};
use rspace_plus_plus::rspace::checkpoint::{Checkpoint, SoftCheckpoint};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{Datum, ProduceCandidate, Row, WaitingContinuation};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::{
    ContResult, ISpace, MaybeConsumeResult, MaybeProduceResult, RSpaceResult,
};
use rspace_plus_plus::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::{
    Db, LmdbDirStoreManager, LmdbEnvConfig,
};
use rspace_plus_plus::rspace::trace::Log;
use rspace_plus_plus::rspace::trace::event::Produce;

type PlaySpace = RSpace<String, Pattern, String, GuardedContinuation>;
type ReplaySpace = ReplayRSpace<String, Pattern, String, GuardedContinuation>;
type TestContResult = ContResult<String, Pattern, GuardedContinuation>;
type TestResults = Vec<RSpaceResult<String, String>>;
type TestEntry = ContinuationEntry<Pattern, GuardedContinuation>;
type EntryCounts = BTreeMap<TestEntry, usize>;
type OwnLists = BTreeMap<String, (Vec<String>, Vec<Pattern>)>;

const TRACE_SEEDS: Range<u64> = 0..32;
const OPERATIONS_PER_TRACE: usize = 40;
const SEGMENTS: usize = 4;
const SEGMENT_MODES: [(&str, &str); SEGMENTS] = [
    ("play of segment 0 of", "replay of segment 0 of"),
    ("play of segment 1 of", "replay of segment 1 of"),
    ("play of segment 2 of", "replay of segment 2 of"),
    ("play of segment 3 of", "replay of segment 3 of"),
];
const REISSUE_DEPTH_LIMIT: usize = 3;
const CHANNELS: [&str; 3] = ["a", "b", "c"];
const LONGEST_LIST: usize = 3;
const ENVIRONMENT_BYTES: usize = 16 * 1024 * 1024;
const KEPT_VIOLATIONS: usize = 8;
const RACE_AB: &str = "race-ab";
const RACE_BA: &str = "race-ba";
const DATUM_ON_A: usize = 0;
const RECEIVE_ON_AB: usize = 1;
const RECEIVE_ON_BA: usize = 2;
const DATUM_ON_B: usize = 3;
const RACE_ORDERS: usize = 24;
const CONTROLS: [Control; 3] = [Control::CheckpointOnly, Control::Reset, Control::Reopen];
const VIEWS: [View; 2] = [View::Play, View::Replay];
const PHASES: [Phase; 4] =
    [Phase::BeforeCheckpoint, Phase::AfterCheckpoint, Phase::AfterReset, Phase::AfterReopen];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum View {
    Play,
    Replay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    BeforeCheckpoint,
    AfterCheckpoint,
    AfterReset,
    AfterReopen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    CheckpointOnly,
    Reset,
    Reopen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SegmentStart {
    Genesis,
    AfterCheckpoint,
    AfterReset,
    AfterReopen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RaceContext {
    Hot,
    AfterCheckpoint,
    AfterReset,
    AfterReopen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RaceReceive {
    OnAB,
    OnBA,
}

impl RaceReceive {
    const BOTH: [RaceReceive; 2] = [RaceReceive::OnAB, RaceReceive::OnBA];

    fn of(name: &str) -> Option<RaceReceive> {
        match name {
            RACE_AB => Some(RaceReceive::OnAB),
            RACE_BA => Some(RaceReceive::OnBA),
            _ => None,
        }
    }

    fn operation_index(self) -> usize {
        match self {
            RaceReceive::OnAB => RECEIVE_ON_AB,
            RaceReceive::OnBA => RECEIVE_ON_BA,
        }
    }

    fn replay_mode(self) -> &'static str {
        match self {
            RaceReceive::OnAB => "replay with a log naming race-ab of",
            RaceReceive::OnBA => "replay with a log naming race-ba of",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Case {
    ConsumeOnAB,
    ConsumeOnBA,
    ConsumeOnThreeChannels,
    ConsumeWithRepeatedChannel,
    PersistentConsume,
    PeekingConsume,
    PersistentProduce,
    CommOnUnsortedList(View),
    CommOnRepeatedChannelList(View),
    CommOnThreeChannelList(View),
    CommOfPersistentReceive(View),
    CommOfPeekingReceive(View),
    CommCompletedByTheReceive(View),
    CommCompletedOnTheFirstChannel(View),
    CommCompletedOnALaterChannel(View),
    HardCheckpoint(View),
    ResetOfPlay,
    RigAndResetOfReplay,
    Reopen,
    DiscriminatingRead(Phase, View),
    SegmentReplayedFrom(SegmentStart),
    RaceOrderPlayed,
    RacePlayed(RaceContext),
    RaceWonBy(RaceContext, RaceReceive),
    ReplayPerformedTheLoggedReceive(RaceContext, RaceReceive),
}

fn operation_cases() -> Vec<Case> {
    vec![
        Case::ConsumeOnAB,
        Case::ConsumeOnBA,
        Case::ConsumeOnThreeChannels,
        Case::ConsumeWithRepeatedChannel,
        Case::PersistentConsume,
        Case::PeekingConsume,
        Case::PersistentProduce,
    ]
}

fn comm_cases() -> Vec<Case> {
    let mut cases = Vec::with_capacity(VIEWS.len() * 8);
    for view in VIEWS {
        cases.extend([
            Case::CommOnUnsortedList(view),
            Case::CommOnRepeatedChannelList(view),
            Case::CommOnThreeChannelList(view),
            Case::CommOfPersistentReceive(view),
            Case::CommOfPeekingReceive(view),
            Case::CommCompletedByTheReceive(view),
            Case::CommCompletedOnTheFirstChannel(view),
            Case::CommCompletedOnALaterChannel(view),
        ]);
    }
    cases
}

fn control_cases() -> Vec<Case> {
    vec![
        Case::HardCheckpoint(View::Play),
        Case::HardCheckpoint(View::Replay),
        Case::ResetOfPlay,
        Case::RigAndResetOfReplay,
        Case::Reopen,
    ]
}

fn read_cases() -> Vec<Case> {
    let mut cases = Vec::with_capacity(PHASES.len() * VIEWS.len());
    for phase in PHASES {
        for view in VIEWS {
            cases.push(Case::DiscriminatingRead(phase, view));
        }
    }
    cases
}

fn replay_cases() -> Vec<Case> {
    [
        SegmentStart::Genesis,
        SegmentStart::AfterCheckpoint,
        SegmentStart::AfterReset,
        SegmentStart::AfterReopen,
    ]
    .map(Case::SegmentReplayedFrom)
    .to_vec()
}

fn race_cases() -> Vec<Case> {
    let replay_contexts = [RaceContext::Hot, RaceContext::AfterReset, RaceContext::AfterReopen];
    let mut cases = Vec::with_capacity(4 + replay_contexts.len() * RaceReceive::BOTH.len());
    cases.extend(
        [
            RaceContext::Hot,
            RaceContext::AfterCheckpoint,
            RaceContext::AfterReset,
            RaceContext::AfterReopen,
        ]
        .map(Case::RacePlayed),
    );
    for context in replay_contexts {
        for receive in RaceReceive::BOTH {
            cases.push(Case::ReplayPerformedTheLoggedReceive(context, receive));
        }
    }
    cases
}

fn every_listed_case() -> Vec<Case> {
    [operation_cases(), comm_cases(), control_cases(), read_cases(), replay_cases(), race_cases()]
        .concat()
}

#[derive(Debug, Default)]
struct JoinOrderReport {
    play: ModeReport,
    replay: ModeReport,
    pairing: PropertyTally,
    enabled_after_control: PropertyTally,
    literal_reads: PropertyTally,
    contents_after_control: PropertyTally,
    roots_after_control: PropertyTally,
    race_membership: PropertyTally,
    replay_follows_log: PropertyTally,
    agreed_results: PropertyTally,
    agreed_contents: PropertyTally,
    agreed_roots: PropertyTally,
    roots_name_contents: PropertyTally,
    cases: BTreeMap<Case, usize>,
    runs: usize,
    completed_runs: usize,
    stopped: Vec<String>,
    reordered_segments: usize,
    reordered_steps: usize,
}

impl JoinOrderReport {
    fn count(&mut self, case: Case) { *self.cases.entry(case).or_default() += 1; }

    fn occurrences(&self, case: Case) -> usize {
        self.cases.get(&case).copied().unwrap_or_default()
    }

    fn conclude(&mut self, run: &str, outcome: Result<(), String>) {
        self.runs += 1;
        match outcome {
            Ok(()) => self.completed_runs += 1,
            Err(reason) => self.stopped.push(format!("{run}: {reason}")),
        }
    }

    fn tallies(&self) -> [(&'static str, &PropertyTally); 17] {
        [
            ("play membership", &self.play.membership),
            ("replay membership", &self.replay.membership),
            ("play enabled sets", &self.play.enabled_sets),
            ("replay enabled sets", &self.replay.enabled_sets),
            ("play contents", &self.play.contents),
            ("replay contents", &self.replay.contents),
            ("pairing", &self.pairing),
            ("enabled after control", &self.enabled_after_control),
            ("literal reads", &self.literal_reads),
            ("contents after control", &self.contents_after_control),
            ("roots after control", &self.roots_after_control),
            ("race membership", &self.race_membership),
            ("replay follows its log", &self.replay_follows_log),
            ("agreed results", &self.agreed_results),
            ("agreed contents", &self.agreed_contents),
            ("agreed roots", &self.agreed_roots),
            ("roots name contents", &self.roots_name_contents),
        ]
    }
}

fn agree_up_to_the_order_of_identical_operations(
    replayed: &[RecordedStep],
    played: &[RecordedStep],
) -> bool {
    let same_operations = replayed
        .iter()
        .map(|step| &step.operation)
        .eq(played.iter().map(|step| &step.operation));
    match same_operations {
        false => false,
        true => {
            let mut unmatched: Vec<&RecordedStep> = replayed.iter().collect();
            played.iter().all(|step| {
                match unmatched.iter().position(|candidate| *candidate == step) {
                    Some(index) => {
                        unmatched.swap_remove(index);
                        true
                    }
                    None => false,
                }
            })
        }
    }
}

fn record(tally: &mut PropertyTally, holds: bool, describe: impl FnOnce() -> String) {
    tally.checks += 1;
    if !holds {
        tally.violations += 1;
        if tally.first_violations.len() < KEPT_VIOLATIONS {
            tally.first_violations.push(describe());
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedStep {
    operation: TestOperation,
    fired: Option<(TestContResult, TestResults)>,
}

struct RecordedSpace<'s> {
    inner: &'s dyn SpaceUnderTest,
    steps: Mutex<Vec<RecordedStep>>,
}

impl<'s> RecordedSpace<'s> {
    fn new(inner: &'s dyn SpaceUnderTest, expected_steps: usize) -> RecordedSpace<'s> {
        RecordedSpace {
            inner,
            steps: Mutex::new(Vec::with_capacity(expected_steps)),
        }
    }

    fn record(&self, operation: TestOperation, fired: Option<(TestContResult, TestResults)>) {
        self.steps
            .lock()
            .expect("the recorded steps are not poisoned")
            .push(RecordedStep { operation, fired });
    }

    fn into_steps(self) -> Vec<RecordedStep> {
        self.steps
            .into_inner()
            .expect("the recorded steps are not poisoned")
    }
}

#[async_trait]
impl ISpace<String, Pattern, String, GuardedContinuation> for RecordedSpace<'_> {
    async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError> {
        self.inner.create_checkpoint().await
    }

    async fn get_data(&self, channel: &String) -> Vec<Datum<String>> {
        self.inner.get_data(channel).await
    }

    async fn get_waiting_continuations(
        &self,
        channels: Vec<String>,
    ) -> Vec<WaitingContinuation<Pattern, GuardedContinuation>> {
        self.inner.get_waiting_continuations(channels).await
    }

    async fn get_joins(&self, channel: String) -> Vec<Vec<String>> {
        self.inner.get_joins(channel).await
    }

    async fn remove_all_data(&self, channel: &String) -> Result<(), RSpaceError> {
        self.inner.remove_all_data(channel).await
    }

    async fn remove_all_continuations(&self, channels: Vec<String>) -> Result<(), RSpaceError> {
        self.inner.remove_all_continuations(channels).await
    }

    async fn clear(&self) -> Result<(), RSpaceError> { self.inner.clear().await }

    async fn get_root(&self) -> Blake2b256Hash { self.inner.get_root().await }

    async fn reset(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError> {
        self.inner.reset(root).await
    }

    async fn consume_result(
        &self,
        channel: Vec<String>,
        pattern: Vec<Pattern>,
    ) -> Result<Option<(GuardedContinuation, Vec<String>)>, RSpaceError> {
        self.inner.consume_result(channel, pattern).await
    }

    async fn to_map(&self) -> HashMap<Vec<String>, Row<Pattern, String, GuardedContinuation>> {
        self.inner.to_map().await
    }

    async fn create_soft_checkpoint(
        &self,
    ) -> SoftCheckpoint<String, Pattern, String, GuardedContinuation> {
        self.inner.create_soft_checkpoint().await
    }

    async fn take_event_log(&self) -> Log { self.inner.take_event_log().await }

    async fn revert_to_soft_checkpoint(
        &self,
        checkpoint: SoftCheckpoint<String, Pattern, String, GuardedContinuation>,
    ) -> Result<(), RSpaceError> {
        self.inner.revert_to_soft_checkpoint(checkpoint).await
    }

    async fn consume(
        &self,
        channels: Vec<String>,
        patterns: Vec<Pattern>,
        continuation: GuardedContinuation,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<MaybeConsumeResult<String, Pattern, String, GuardedContinuation>, RSpaceError> {
        let operation = Operation::Consume {
            channels: channels.clone(),
            patterns: patterns.clone(),
            continuation: continuation.clone(),
            persistent: persist,
            peeks: peeks.clone(),
        };
        let outcome = self
            .inner
            .consume(channels, patterns, continuation, persist, peeks)
            .await;
        if let Ok(fired) = &outcome {
            self.record(operation, fired.clone());
        }
        outcome
    }

    async fn produce(
        &self,
        channel: String,
        data: String,
        persist: bool,
    ) -> Result<MaybeProduceResult<String, Pattern, String, GuardedContinuation>, RSpaceError> {
        let operation = Operation::Produce {
            channel: channel.clone(),
            datum: data.clone(),
            persistent: persist,
        };
        let outcome = self.inner.produce(channel, data, persist).await;
        if let Ok(fired) = &outcome {
            self.record(
                operation,
                fired
                    .as_ref()
                    .map(|(continuation, results, _)| (continuation.clone(), results.clone())),
            );
        }
        outcome
    }

    async fn install(
        &self,
        channels: Vec<String>,
        patterns: Vec<Pattern>,
        continuation: GuardedContinuation,
    ) -> Result<Option<(GuardedContinuation, Vec<String>)>, RSpaceError> {
        self.inner.install(channels, patterns, continuation).await
    }

    async fn rig_and_reset(&self, start_root: Blake2b256Hash, log: Log) -> Result<(), RSpaceError> {
        self.inner.rig_and_reset(start_root, log).await
    }

    async fn rig(&self, log: Log) -> Result<(), RSpaceError> { self.inner.rig(log).await }

    async fn check_replay_data(&self) -> Result<(), RSpaceError> {
        self.inner.check_replay_data().await
    }

    async fn is_replay(&self) -> bool { self.inner.is_replay().await }

    async fn update_produce(&self, produce: Produce) { self.inner.update_produce(produce).await }
}

impl SpaceUnderTest for RecordedSpace<'_> {
    fn enabled_candidates(
        &self,
    ) -> Vec<ProduceCandidate<String, Pattern, String, GuardedContinuation>> {
        self.inner.enabled_candidates()
    }

    fn stage(&self, operation: &TestOperation) { self.inner.stage(operation) }
}

struct DurableSession {
    manager: Box<dyn KeyValueStoreManager>,
    play: PlaySpace,
    replay: ReplaySpace,
}

fn production_matcher() -> Arc<Box<dyn Match<Pattern, String, GuardedContinuation>>> {
    Arc::new(Box::new(GuardingMatch))
}

fn rspace_databases() -> HashMap<Db, LmdbEnvConfig> {
    let roles = [("history", "history"), ("roots", "history"), ("cold", "cold")];
    let mut databases = HashMap::with_capacity(roles.len());
    for (role, environment) in roles {
        databases.insert(
            Db::new(format!("rspace-{role}"), None),
            LmdbEnvConfig::new(format!("rspace/{environment}"), ENVIRONMENT_BYTES).with_max_dbs(32),
        );
    }
    databases
}

async fn open_session(directory: &Path) -> Result<DurableSession, String> {
    let mut manager: Box<dyn KeyValueStoreManager> =
        Box::new(LmdbDirStoreManager::new(directory.to_path_buf(), rspace_databases()));
    manager
        .select_rspace_backend("rspace", RSpaceBackendSelection::Durable)
        .await
        .map_err(|error| format!("selecting the durable backend failed: {error}"))?;
    let store = manager
        .r_space_stores()
        .await
        .map_err(|error| format!("building the RSpace store failed: {error}"))?;
    let (play, replay) = PlaySpace::create_with_replay(store, production_matcher())
        .map_err(|error| format!("opening the durable play and replay views failed: {error:?}"))?;
    Ok(DurableSession {
        manager,
        play,
        replay,
    })
}

async fn reopen_session(
    session: DurableSession,
    directory: &Path,
) -> Result<DurableSession, String> {
    let DurableSession {
        mut manager,
        play,
        replay,
    } = session;
    drop(play);
    drop(replay);
    manager
        .shutdown()
        .await
        .map_err(|error| format!("shutting the store manager down failed: {error}"))?;
    drop(manager);
    open_session(directory)
        .await
        .map_err(|reason| format!("the reopen after every view was dropped failed: {reason}"))
}

struct StoreDirectory {
    location: PathBuf,
}

impl StoreDirectory {
    fn create(run: &str) -> StoreDirectory {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock reads a time after the epoch")
            .as_nanos();
        let location = std::env::temp_dir()
            .join(format!("durable-join-order-{run}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&location)
            .expect("the store directory is created under the temporary directory");
        StoreDirectory { location }
    }
}

impl Drop for StoreDirectory {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.location) {
            eprintln!("the store directory {} was not removed: {error}", self.location.display());
        }
    }
}

fn ordered_lists() -> Vec<Vec<String>> {
    let mut lists =
        Vec::with_capacity(CHANNELS.len() * (1 + CHANNELS.len() * (1 + CHANNELS.len())));
    let mut frontier: Vec<Vec<String>> = vec![Vec::new()];
    for _ in 0..LONGEST_LIST {
        let mut extended = Vec::with_capacity(frontier.len() * CHANNELS.len());
        for prefix in &frontier {
            for channel in CHANNELS {
                let mut list = Vec::with_capacity(prefix.len() + 1);
                list.extend_from_slice(prefix);
                list.push(channel.to_string());
                extended.push(list);
            }
        }
        lists.extend_from_slice(&extended);
        frontier = extended;
    }
    lists
}

fn distinct_channels(channels: &[String]) -> usize {
    channels.iter().collect::<BTreeSet<_>>().len()
}

fn own_lists(operations: &[TestOperation]) -> OwnLists {
    operations
        .iter()
        .filter_map(|operation| match operation {
            Operation::Consume {
                channels,
                patterns,
                continuation,
                ..
            } => Some((continuation.name.clone(), (channels.clone(), patterns.clone()))),
            Operation::Produce { .. } | Operation::Install { .. } => None,
        })
        .collect()
}

fn reference_at(contents: &TestContents) -> TestReference<'static> {
    let mut reference = TestReference::new(&GuardingMatch);
    for (channel, entries) in &contents.data {
        for (entry, count) in entries {
            let operation = Operation::Produce {
                channel: channel.clone(),
                datum: entry.value.clone(),
                persistent: entry.persistent,
            };
            for _ in 0..*count {
                reference.rest(&operation);
            }
        }
    }
    for (channels, entries) in &contents.continuations {
        for (entry, count) in entries {
            let operation = Operation::Consume {
                channels: channels.clone(),
                patterns: entry.patterns.clone(),
                continuation: entry.continuation.clone(),
                persistent: entry.persistent,
                peeks: entry.peeks.clone(),
            };
            for _ in 0..*count {
                reference.rest(&operation);
            }
        }
    }
    reference
}

fn datum_counts(data: Vec<Datum<String>>) -> BTreeMap<DatumEntry<String>, usize> {
    let mut counts = BTreeMap::new();
    for datum in data {
        *counts
            .entry(DatumEntry {
                value: datum.a.as_ref().clone(),
                persistent: datum.persist,
            })
            .or_default() += 1;
    }
    counts
}

fn entry_counts(waiting: Vec<WaitingContinuation<Pattern, GuardedContinuation>>) -> EntryCounts {
    let mut counts = EntryCounts::new();
    for continuation in waiting {
        *counts
            .entry(ContinuationEntry {
                patterns: continuation.patterns.as_ref().clone(),
                continuation: continuation.continuation.as_ref().clone(),
                persistent: continuation.persist,
                peeks: continuation.peeks.clone(),
            })
            .or_default() += 1;
    }
    counts
}

fn stored_entries(contents: &TestContents, list: &[String]) -> EntryCounts {
    contents
        .continuations
        .get(list)
        .cloned()
        .unwrap_or_default()
}

fn is_discriminating(contents: &TestContents, list: &[String]) -> bool {
    let mut sorted = list.to_vec();
    sorted.sort();
    sorted.as_slice() != list &&
        contents.continuations.get(list) != contents.continuations.get(sorted.as_slice())
}

fn entry_names(counts: &EntryCounts) -> Vec<(&str, usize)> {
    counts
        .iter()
        .map(|(entry, count)| (entry.continuation.name.as_str(), *count))
        .collect()
}

fn describe_wrong_read(
    place: &str,
    expected: &TestContents,
    list: &[String],
    held: &EntryCounts,
    stored: &EntryCounts,
) -> String {
    let foreign: Vec<String> = held
        .keys()
        .filter(|entry| !stored.contains_key(*entry))
        .map(|entry| {
            let owners: Vec<&Vec<String>> = expected
                .continuations
                .iter()
                .filter(|(channels, entries)| {
                    channels.as_slice() != list && entries.contains_key(entry)
                })
                .map(|(channels, _)| channels)
                .collect();
            format!("{} stored for {owners:?}", entry.continuation.name)
        })
        .collect();
    let missing: Vec<&str> = stored
        .keys()
        .filter(|entry| !held.contains_key(*entry))
        .map(|entry| entry.continuation.name.as_str())
        .collect();
    format!(
        "{place}: the read of {list:?} returned {:?} and the reference holds {:?} under {list:?}; \
         returned but not stored for {list:?}: {foreign:?}; stored for {list:?} but not returned: \
         {missing:?}",
        entry_names(held),
        entry_names(stored)
    )
}

fn operation_cases_of(operation: &TestOperation) -> Vec<Case> {
    match operation {
        Operation::Produce { persistent, .. } => persistent
            .then_some(Case::PersistentProduce)
            .into_iter()
            .collect(),
        Operation::Consume {
            channels,
            persistent,
            peeks,
            ..
        } => {
            let distinct = distinct_channels(channels);
            [
                (channels.as_slice() == ["a", "b"], Case::ConsumeOnAB),
                (channels.as_slice() == ["b", "a"], Case::ConsumeOnBA),
                (distinct == 3, Case::ConsumeOnThreeChannels),
                (distinct < channels.len(), Case::ConsumeWithRepeatedChannel),
                (*persistent, Case::PersistentConsume),
                (!peeks.is_empty(), Case::PeekingConsume),
            ]
            .into_iter()
            .filter_map(|(applies, case)| applies.then_some(case))
            .collect()
        }
        Operation::Install { .. } => Vec::new(),
    }
}

fn comm_cases_of(
    operation: &TestOperation,
    continuation: &TestContResult,
    view: View,
) -> Vec<Case> {
    let channels = &continuation.channels;
    let distinct = distinct_channels(channels);
    let completion = match operation {
        Operation::Consume { .. } => Some(Case::CommCompletedByTheReceive(view)),
        Operation::Produce { channel, .. } => {
            match channels.iter().position(|listed| listed == channel) {
                Some(0) => Some(Case::CommCompletedOnTheFirstChannel(view)),
                Some(_) => Some(Case::CommCompletedOnALaterChannel(view)),
                None => None,
            }
        }
        Operation::Install { .. } => None,
    };
    [
        (!channels.is_sorted(), Case::CommOnUnsortedList(view)),
        (distinct < channels.len(), Case::CommOnRepeatedChannelList(view)),
        (distinct == 3, Case::CommOnThreeChannelList(view)),
        (continuation.persistent, Case::CommOfPersistentReceive(view)),
        (continuation.peek, Case::CommOfPeekingReceive(view)),
    ]
    .into_iter()
    .filter_map(|(applies, case)| applies.then_some(case))
    .chain(completion.filter(|_| distinct > 1))
    .collect()
}

fn last_driver_failure(mode: &ModeReport) -> Option<&String> {
    mode.failures
        .last()
        .or(mode.membership.first_violations.last())
}

fn race_operations() -> [TestOperation; 4] {
    let receive = |channels: [&str; 2], values: [&str; 2], name: &str| Operation::Consume {
        channels: channels.map(String::from).to_vec(),
        patterns: values
            .map(|value| Pattern::StringMatch(value.to_string()))
            .to_vec(),
        continuation: GuardedContinuation {
            name: name.to_string(),
            guard: Guard::Unguarded,
        },
        persistent: false,
        peeks: BTreeSet::new(),
    };
    [
        Operation::Produce {
            channel: "a".to_string(),
            datum: "1".to_string(),
            persistent: false,
        },
        receive(["a", "b"], ["1", "2"], RACE_AB),
        receive(["b", "a"], ["2", "1"], RACE_BA),
        Operation::Produce {
            channel: "b".to_string(),
            datum: "2".to_string(),
            persistent: false,
        },
    ]
}

fn race_orders() -> Vec<[usize; 4]> {
    let mut orders = Vec::with_capacity(RACE_ORDERS);
    for first in 0..4 {
        for second in 0..4 {
            for third in 0..4 {
                for fourth in 0..4 {
                    let order = [first, second, third, fourth];
                    if order.iter().collect::<BTreeSet<_>>().len() == order.len() {
                        orders.push(order);
                    }
                }
            }
        }
    }
    orders
}

fn enables_both_receives(members: &BTreeSet<TestRendezvous>) -> bool {
    let receives: BTreeSet<RaceReceive> = members
        .iter()
        .filter_map(|member| RaceReceive::of(&member.continuation.continuation.name))
        .collect();
    receives.len() == RaceReceive::BOTH.len()
}

fn fired_race_receive(steps: &[RecordedStep]) -> Option<RaceReceive> {
    steps
        .iter()
        .find_map(|step| step.fired.as_ref())
        .and_then(|(continuation, _)| RaceReceive::of(&continuation.continuation.name))
}

fn control_after(seed: u64, segment: usize) -> Option<Control> {
    let seed = usize::try_from(seed).expect("a seed fits in usize");
    match segment + 1 < SEGMENTS {
        true => Some(CONTROLS[(seed + segment) % CONTROLS.len()]),
        false => None,
    }
}

struct Segment<'s> {
    operations: &'s [TestOperation],
    own: &'s OwnLists,
    play_label: TraceLabel,
    replay_label: TraceLabel,
    context: String,
}

struct Start {
    root: Blake2b256Hash,
    contents: TestContents,
}

struct Checkpointed {
    root: Blake2b256Hash,
    log: Log,
    replay_steps: Vec<RecordedStep>,
}

struct Conformance {
    lists: Vec<Vec<String>>,
    roots: BTreeMap<Blake2b256Hash, TestContents>,
    report: JoinOrderReport,
}

impl Conformance {
    fn new() -> Conformance {
        Conformance {
            lists: ordered_lists(),
            roots: BTreeMap::new(),
            report: JoinOrderReport::default(),
        }
    }

    async fn probe(
        &mut self,
        space: &dyn SpaceUnderTest,
        expected: &TestContents,
        phase: Phase,
        view: View,
        context: &str,
    ) -> Result<(), String> {
        let place = format!("{context}, {view:?} view, {phase:?}");
        let mut wrong_reads = 0_usize;
        for channel in CHANNELS.map(String::from) {
            let held = datum_counts(space.get_data(&channel).await);
            let stored = expected.data.get(&channel).cloned().unwrap_or_default();
            let holds = held == stored;
            record(&mut self.report.literal_reads, holds, || {
                format!(
                    "{place}: the read of channel {channel} returned {held:?} and the reference \
                     holds {stored:?}"
                )
            });
            wrong_reads += usize::from(!holds);
        }
        for list in &self.lists {
            let held = entry_counts(space.get_waiting_continuations(list.clone()).await);
            let stored = stored_entries(expected, list);
            if is_discriminating(expected, list) {
                self.report.count(Case::DiscriminatingRead(phase, view));
            }
            let holds = held == stored;
            record(&mut self.report.literal_reads, holds, || {
                describe_wrong_read(&place, expected, list, &held, &stored)
            });
            wrong_reads += usize::from(!holds);
        }
        if wrong_reads > 0 {
            return Err(format!(
                "{place}: {wrong_reads} reads returned what the reference does not hold under the \
                 literal key that was read"
            ));
        }
        let enabled: BTreeSet<TestRendezvous> = space
            .enabled_candidates()
            .iter()
            .map(rendezvous_of_candidate)
            .collect();
        let at_rest = enabled.is_empty();
        record(&mut self.report.enabled_after_control, at_rest, || {
            format!("{place}: enabled_rendezvous() is {enabled:?} after the reads")
        });
        let contents = contents_of_rows(space.to_map().await);
        let same_contents = contents.as_ref() == Ok(expected);
        record(&mut self.report.contents_after_control, same_contents, || {
            format!("{place}: the space holds {contents:?} and the reference holds {expected:?}")
        });
        match (at_rest, same_contents) {
            (true, true) => Ok(()),
            _ => Err(format!(
                "{place}: after the reads the space is not at rest with the reference's contents"
            )),
        }
    }

    async fn expect_root(
        &mut self,
        space: &dyn SpaceUnderTest,
        expected: &Blake2b256Hash,
        context: &str,
    ) -> Result<(), String> {
        let root = space.get_root().await;
        let holds = &root == expected;
        record(&mut self.report.roots_after_control, holds, || {
            format!("{context}: the view stands at {root} and the expected root is {expected}")
        });
        match holds {
            true => Ok(()),
            false => Err(format!("{context}: the view does not stand at the expected root")),
        }
    }

    fn note_root(&mut self, root: &Blake2b256Hash, contents: &TestContents, context: &str) {
        match self.roots.get(root) {
            Some(known) => record(&mut self.report.roots_name_contents, known == contents, || {
                format!(
                    "{context}: the root {root} was reached with {known:?} and with {contents:?}"
                )
            }),
            None => {
                self.roots.insert(root.clone(), contents.clone());
            }
        }
    }

    fn check_comms(
        &mut self,
        steps: &[RecordedStep],
        own: &OwnLists,
        view: View,
        label: TraceLabel,
    ) {
        for (index, step) in steps.iter().enumerate() {
            let Some((continuation, results)) = &step.fired else {
                continue;
            };
            let channels = &continuation.channels;
            let own_list = own.get(&continuation.continuation.name);
            let paired = own_list.is_some_and(|(own_channels, own_patterns)| {
                own_channels == channels && own_patterns == &continuation.patterns
            }) && results.len() == channels.len() &&
                results
                    .iter()
                    .zip(channels)
                    .zip(&continuation.patterns)
                    .all(|((result, channel), pattern)| {
                        &result.channel == channel &&
                            GuardingMatch.get(pattern, &result.removed_datum).as_ref() ==
                                Some(&result.matched_datum)
                    });
            record(&mut self.report.pairing, paired, || {
                format!(
                    "{label} step {}: {:?} fired {continuation:?} with {results:?}, and the \
                     receive's own list and patterns are {own_list:?}",
                    index + 1,
                    step.operation
                )
            });
            for case in comm_cases_of(&step.operation, continuation, view) {
                self.report.count(case);
            }
        }
    }

    async fn play(
        &mut self,
        play: &PlaySpace,
        reference: &mut TestReference<'static>,
        operations: &[TestOperation],
        segment: &Segment<'_>,
    ) -> Result<Vec<RecordedStep>, String> {
        let recorded = RecordedSpace::new(play, 2 * operations.len());
        let completed = run_trace_from(
            &recorded,
            reference,
            operations,
            REISSUE_DEPTH_LIMIT,
            segment.play_label,
            &mut self.report.play,
        )
        .await;
        let steps = recorded.into_steps();
        for step in &steps {
            for case in operation_cases_of(&step.operation) {
                self.report.count(case);
            }
        }
        self.check_comms(&steps, segment.own, View::Play, segment.play_label);
        match completed {
            true => Ok(steps),
            false => Err(format!(
                "{}: the driver stopped: {:?}",
                segment.play_label,
                last_driver_failure(&self.report.play)
            )),
        }
    }

    async fn replay(
        &mut self,
        replay: &ReplaySpace,
        start: &Start,
        log: Log,
        segment: &Segment<'_>,
    ) -> Result<(Vec<RecordedStep>, TestReference<'static>), String> {
        replay
            .rig_and_reset(start.root.clone(), log)
            .await
            .map_err(|error| format!("{}: rig_and_reset failed: {error}", segment.replay_label))?;
        self.report.count(Case::RigAndResetOfReplay);
        self.probe(replay, &start.contents, Phase::AfterReset, View::Replay, &segment.context)
            .await?;
        let mut reference = reference_at(&start.contents);
        let recorded = RecordedSpace::new(replay, 2 * segment.operations.len());
        let completed = run_trace_from(
            &recorded,
            &mut reference,
            segment.operations,
            REISSUE_DEPTH_LIMIT,
            segment.replay_label,
            &mut self.report.replay,
        )
        .await;
        let steps = recorded.into_steps();
        self.check_comms(&steps, segment.own, View::Replay, segment.replay_label);
        if !completed {
            return Err(format!(
                "{}: the driver stopped: {:?}",
                segment.replay_label,
                last_driver_failure(&self.report.replay)
            ));
        }
        replay.check_replay_data().await.map_err(|error| {
            format!("{}: check_replay_data failed: {error}", segment.replay_label)
        })?;
        Ok((steps, reference))
    }

    async fn checkpoint_and_replay(
        &mut self,
        session: &DurableSession,
        start: &Start,
        reference: &TestReference<'static>,
        play_steps: &[RecordedStep],
        segment: &Segment<'_>,
    ) -> Result<Checkpointed, String> {
        let contents = reference.contents();
        self.probe(&session.play, contents, Phase::BeforeCheckpoint, View::Play, &segment.context)
            .await?;
        let Checkpoint { root, log } = session.play.create_checkpoint().await.map_err(|error| {
            format!("{}: the hard checkpoint failed: {error}", segment.play_label)
        })?;
        self.report.count(Case::HardCheckpoint(View::Play));
        self.note_root(&root, contents, &segment.context);
        self.probe(&session.play, contents, Phase::AfterCheckpoint, View::Play, &segment.context)
            .await?;
        let (replay_steps, replay_reference) = self
            .replay(&session.replay, start, log.clone(), segment)
            .await?;
        let same_results = agree_up_to_the_order_of_identical_operations(&replay_steps, play_steps);
        record(&mut self.report.agreed_results, same_results, || {
            format!(
                "{}: replay recorded {replay_steps:?} and play recorded {play_steps:?}, which \
                 differ in their operations or in the multiset of their results",
                segment.replay_label
            )
        });
        let reordered_steps = replay_steps
            .iter()
            .zip(play_steps)
            .filter(|(replayed, played)| replayed != played)
            .count();
        match reordered_steps {
            0 => {}
            steps => {
                self.report.reordered_segments += 1;
                self.report.reordered_steps += steps;
            }
        }
        let replay_contents = contents_of_rows(session.replay.to_map().await);
        let same_contents =
            replay_reference.contents() == contents && replay_contents.as_ref() == Ok(contents);
        record(&mut self.report.agreed_contents, same_contents, || {
            format!(
                "{}: replay holds {replay_contents:?} and play holds {contents:?}",
                segment.replay_label
            )
        });
        let replayed = replay_reference.contents();
        self.probe(
            &session.replay,
            replayed,
            Phase::BeforeCheckpoint,
            View::Replay,
            &segment.context,
        )
        .await?;
        let Checkpoint {
            root: replay_root, ..
        } = session.replay.create_checkpoint().await.map_err(|error| {
            format!("{}: the hard checkpoint failed: {error}", segment.replay_label)
        })?;
        self.report.count(Case::HardCheckpoint(View::Replay));
        let same_root = replay_root == root;
        record(&mut self.report.agreed_roots, same_root, || {
            format!(
                "{}: replay reached the root {replay_root} and play reached {root}",
                segment.replay_label
            )
        });
        self.note_root(&replay_root, replayed, &segment.context);
        self.probe(
            &session.replay,
            replayed,
            Phase::AfterCheckpoint,
            View::Replay,
            &segment.context,
        )
        .await?;
        match (same_results, same_contents, same_root) {
            (true, true, true) => Ok(Checkpointed {
                root,
                log,
                replay_steps,
            }),
            _ => Err(format!(
                "{}: the replay of the play's own log disagreed with the play",
                segment.replay_label
            )),
        }
    }

    async fn reset_play(
        &mut self,
        session: &DurableSession,
        target: &Start,
        context: &str,
    ) -> Result<TestReference<'static>, String> {
        session
            .play
            .reset(&target.root)
            .await
            .map_err(|error| format!("{context}: the reset to {} failed: {error}", target.root))?;
        self.report.count(Case::ResetOfPlay);
        self.expect_root(&session.play, &target.root, context)
            .await?;
        self.probe(&session.play, &target.contents, Phase::AfterReset, View::Play, context)
            .await?;
        Ok(reference_at(&target.contents))
    }

    async fn reopen(
        &mut self,
        session: DurableSession,
        directory: &Path,
        last_checkpoint: &Start,
        context: &str,
    ) -> Result<DurableSession, String> {
        let session = reopen_session(session, directory)
            .await
            .map_err(|reason| format!("{context}: {reason}"))?;
        self.report.count(Case::Reopen);
        self.expect_root(&session.play, &last_checkpoint.root, context)
            .await?;
        self.expect_root(&session.replay, &last_checkpoint.root, context)
            .await?;
        self.probe(
            &session.play,
            &last_checkpoint.contents,
            Phase::AfterReopen,
            View::Play,
            context,
        )
        .await?;
        self.probe(
            &session.replay,
            &last_checkpoint.contents,
            Phase::AfterReopen,
            View::Replay,
            context,
        )
        .await?;
        Ok(session)
    }

    async fn generated_trace(&mut self, seed: u64, directory: &Path) -> Result<(), String> {
        let program: Vec<TestOperation> = generate_program(seed, OPERATIONS_PER_TRACE)
            .into_iter()
            .filter(|operation| !matches!(operation, Operation::Install { .. }))
            .collect();
        let own = own_lists(&program);
        let mut session = open_session(directory).await?;
        let mut reference = TestReference::new(&GuardingMatch);
        let mut start_kind = SegmentStart::Genesis;
        let segments = program
            .chunks(OPERATIONS_PER_TRACE / SEGMENTS)
            .zip(SEGMENT_MODES);
        for (index, (operations, (play_mode, replay_mode))) in segments.enumerate() {
            let segment = Segment {
                operations,
                own: &own,
                play_label: TraceLabel {
                    mode: play_mode,
                    source: "seed",
                    number: seed,
                },
                replay_label: TraceLabel {
                    mode: replay_mode,
                    source: "seed",
                    number: seed,
                },
                context: format!("seed {seed}, segment {index}"),
            };
            let start = Start {
                root: session.play.get_root().await,
                contents: reference.contents().clone(),
            };
            let play_steps = self
                .play(&session.play, &mut reference, operations, &segment)
                .await?;
            let checkpointed = self
                .checkpoint_and_replay(&session, &start, &reference, &play_steps, &segment)
                .await?;
            self.report.count(Case::SegmentReplayedFrom(start_kind));
            let context = format!("seed {seed}, after segment {index}");
            match control_after(seed, index) {
                None => {}
                Some(Control::CheckpointOnly) => start_kind = SegmentStart::AfterCheckpoint,
                Some(Control::Reset) => {
                    reference = self.reset_play(&session, &start, &context).await?;
                    start_kind = SegmentStart::AfterReset;
                }
                Some(Control::Reopen) => {
                    let last_checkpoint = Start {
                        root: checkpointed.root,
                        contents: reference.contents().clone(),
                    };
                    session = self
                        .reopen(session, directory, &last_checkpoint, &context)
                        .await?;
                    start_kind = SegmentStart::AfterReopen;
                }
            }
        }
        Ok(())
    }

    fn judge_race(
        &mut self,
        members: &BTreeSet<TestRendezvous>,
        steps: &[RecordedStep],
        context: RaceContext,
        place: &str,
    ) -> Result<RaceReceive, String> {
        let fired = steps.first().and_then(|step| step.fired.clone());
        let is_member = fired.as_ref().is_some_and(|(continuation, results)| {
            let observed = observed_comm(continuation.clone(), results.clone());
            members.iter().any(|member| member.observed() == observed)
        });
        record(&mut self.report.race_membership, is_member, || {
            format!("{place}: the race datum fired {fired:?}, which is not a member of {members:?}")
        });
        self.report.count(Case::RacePlayed(context));
        let winner = fired
            .as_ref()
            .and_then(|(continuation, _)| RaceReceive::of(&continuation.continuation.name));
        match (is_member, winner) {
            (true, Some(winner)) => {
                self.report.count(Case::RaceWonBy(context, winner));
                Ok(winner)
            }
            _ => Err(format!(
                "{place}: the race datum did not fire a member of the reference's enabled set"
            )),
        }
    }

    fn judge_replay(
        &mut self,
        steps: &[RecordedStep],
        named: RaceReceive,
        context: RaceContext,
        place: &str,
    ) -> Result<(), String> {
        let performed = steps
            .last()
            .and_then(|step| step.fired.as_ref())
            .and_then(|(continuation, _)| RaceReceive::of(&continuation.continuation.name));
        let follows = performed == Some(named);
        record(&mut self.report.replay_follows_log, follows, || {
            format!("{place}: the log names {named:?} and the replay performed {performed:?}")
        });
        match follows {
            true => {
                self.report
                    .count(Case::ReplayPerformedTheLoggedReceive(context, named));
                Ok(())
            }
            false => {
                Err(format!("{place}: the replay did not perform the receive that its log names"))
            }
        }
    }

    async fn race_in_play(
        &mut self,
        session: &DurableSession,
        reference: &mut TestReference<'static>,
        start: &Start,
        segment: &Segment<'_>,
        contexts: (RaceContext, RaceContext),
    ) -> Result<(), String> {
        let (play_context, replay_context) = contexts;
        let race_datum = segment
            .operations
            .first()
            .ok_or_else(|| format!("{}: the race has no datum", segment.context))?;
        let enabled = reference.enabled_for(race_datum);
        if !enables_both_receives(&enabled.members) {
            return Err(format!(
                "{}: the reference does not find both receives enabled by the datum",
                segment.context
            ));
        }
        let steps = self
            .play(&session.play, reference, segment.operations, segment)
            .await?;
        let winner = self.judge_race(&enabled.members, &steps, play_context, &segment.context)?;
        let checkpointed = self
            .checkpoint_and_replay(session, start, reference, &steps, segment)
            .await?;
        self.judge_replay(&checkpointed.replay_steps, winner, replay_context, &segment.context)
    }

    async fn hot_races(&mut self, directory: &Path) -> Result<(), String> {
        let session = open_session(directory).await?;
        let genesis = Start {
            root: session.play.get_root().await,
            contents: TestContents::default(),
        };
        let operations = race_operations();
        let own = own_lists(&operations);
        let mut logs = BTreeMap::new();
        let mut races = Vec::with_capacity(RACE_ORDERS / 2);
        for (number, order) in (0..).zip(race_orders()) {
            let ordered: Vec<TestOperation> = order
                .iter()
                .map(|index| operations[*index].clone())
                .collect();
            let segment = Segment {
                operations: &ordered,
                own: &own,
                play_label: TraceLabel {
                    mode: "race play of",
                    source: "order",
                    number,
                },
                replay_label: TraceLabel {
                    mode: "race replay of",
                    source: "order",
                    number,
                },
                context: format!("race order {number} {order:?}"),
            };
            let mut reference = self
                .reset_play(&session, &genesis, &segment.context)
                .await?;
            let (prefix, last) = ordered.split_at(ordered.len() - 1);
            let mut play_steps = self
                .play(&session.play, &mut reference, prefix, &segment)
                .await?;
            let race_datum = last
                .first()
                .ok_or_else(|| format!("{}: the order has no last operation", segment.context))?;
            let enabled = reference.enabled_for(race_datum);
            let is_race = enables_both_receives(&enabled.members);
            let last_steps = self
                .play(&session.play, &mut reference, last, &segment)
                .await?;
            self.report.count(Case::RaceOrderPlayed);
            let winner = match is_race {
                true => Some(self.judge_race(
                    &enabled.members,
                    &last_steps,
                    RaceContext::Hot,
                    &segment.context,
                )?),
                false => None,
            };
            play_steps.extend(last_steps);
            let fired = fired_race_receive(&play_steps)
                .ok_or_else(|| format!("{}: no receive fired", segment.context))?;
            let checkpointed = self
                .checkpoint_and_replay(&session, &genesis, &reference, &play_steps, &segment)
                .await?;
            if let Some(winner) = winner {
                self.judge_replay(
                    &checkpointed.replay_steps,
                    winner,
                    RaceContext::Hot,
                    &segment.context,
                )?;
                races.push((number, ordered.clone()));
            }
            logs.entry(fired).or_insert(checkpointed.log);
        }
        for (number, ordered) in &races {
            for receive in RaceReceive::BOTH {
                let log = logs
                    .get(&receive)
                    .cloned()
                    .ok_or_else(|| format!("no order fired {receive:?}, so no log names it"))?;
                let segment = Segment {
                    operations: ordered,
                    own: &own,
                    play_label: TraceLabel {
                        mode: "race play of",
                        source: "order",
                        number: *number,
                    },
                    replay_label: TraceLabel {
                        mode: receive.replay_mode(),
                        source: "order",
                        number: *number,
                    },
                    context: format!("race order {number} replayed with a log naming {receive:?}"),
                };
                let (replay_steps, _) = self
                    .replay(&session.replay, &genesis, log, &segment)
                    .await?;
                self.judge_replay(&replay_steps, receive, RaceContext::Hot, &segment.context)?;
            }
        }
        Ok(())
    }

    async fn rest_receives(
        &mut self,
        session: &DurableSession,
        reference: &mut TestReference<'static>,
        resting: &[TestOperation],
        segment: &Segment<'_>,
    ) -> Result<Start, String> {
        let start = Start {
            root: session.play.get_root().await,
            contents: reference.contents().clone(),
        };
        let steps = self
            .play(&session.play, reference, resting, segment)
            .await?;
        let checkpointed = self
            .checkpoint_and_replay(session, &start, reference, &steps, segment)
            .await?;
        Ok(Start {
            root: checkpointed.root,
            contents: reference.contents().clone(),
        })
    }

    async fn races_after_control(
        &mut self,
        directory: &Path,
    ) -> Result<BTreeMap<RaceReceive, Log>, String> {
        let session = open_session(directory).await?;
        let genesis = Start {
            root: session.play.get_root().await,
            contents: TestContents::default(),
        };
        let operations = race_operations();
        let own = own_lists(&operations);
        let resting = [
            operations[DATUM_ON_A].clone(),
            operations[RECEIVE_ON_AB].clone(),
            operations[RECEIVE_ON_BA].clone(),
        ];
        let race_datum = [operations[DATUM_ON_B].clone()];
        let label = |mode: &'static str| TraceLabel {
            mode,
            source: "store",
            number: 1,
        };
        let resting_segment = Segment {
            operations: &resting,
            own: &own,
            play_label: label("play of the resting receives of"),
            replay_label: label("replay of the resting receives of"),
            context: "races after control, resting receives".to_string(),
        };
        let mut reference = TestReference::new(&GuardingMatch);
        let resting_state = self
            .rest_receives(&session, &mut reference, &resting, &resting_segment)
            .await?;
        let after_checkpoint = Segment {
            operations: &race_datum,
            own: &own,
            play_label: label("race play after a hard checkpoint of"),
            replay_label: label("race replay after a hard checkpoint of"),
            context: "races after control, race after a hard checkpoint".to_string(),
        };
        self.race_in_play(
            &session,
            &mut reference,
            &resting_state,
            &after_checkpoint,
            (RaceContext::AfterCheckpoint, RaceContext::AfterReset),
        )
        .await?;
        let after_reset = Segment {
            operations: &race_datum,
            own: &own,
            play_label: label("race play after a reset of"),
            replay_label: label("race replay after a reset of"),
            context: "races after control, race after a reset".to_string(),
        };
        reference = self
            .reset_play(&session, &resting_state, &after_reset.context)
            .await?;
        self.race_in_play(
            &session,
            &mut reference,
            &resting_state,
            &after_reset,
            (RaceContext::AfterReset, RaceContext::AfterReset),
        )
        .await?;
        let mut logs = BTreeMap::new();
        for receive in RaceReceive::BOTH {
            let companion =
                [operations[DATUM_ON_A].clone(), operations[receive.operation_index()].clone()];
            let companion_segment = Segment {
                operations: &companion,
                own: &own,
                play_label: label("companion play of"),
                replay_label: label("companion replay of"),
                context: format!("races after control, companion resting {receive:?}"),
            };
            reference = self
                .reset_play(&session, &genesis, &companion_segment.context)
                .await?;
            let companion_state = self
                .rest_receives(&session, &mut reference, &companion, &companion_segment)
                .await?;
            let datum_segment = Segment {
                operations: &race_datum,
                own: &own,
                play_label: label("companion datum play of"),
                replay_label: label("companion datum replay of"),
                context: format!("races after control, companion datum for {receive:?}"),
            };
            let steps = self
                .play(&session.play, &mut reference, &race_datum, &datum_segment)
                .await?;
            let fired = fired_race_receive(&steps);
            if fired != Some(receive) {
                return Err(format!(
                    "{}: the companion play fired {fired:?} instead of {receive:?}",
                    datum_segment.context
                ));
            }
            let checkpointed = self
                .checkpoint_and_replay(
                    &session,
                    &companion_state,
                    &reference,
                    &steps,
                    &datum_segment,
                )
                .await?;
            logs.insert(receive, checkpointed.log);
        }
        for receive in RaceReceive::BOTH {
            self.replay_named_receive(
                &session,
                &resting_state,
                &logs,
                receive,
                (&race_datum[..], &own, RaceContext::AfterReset),
            )
            .await?;
        }
        Ok(logs)
    }

    async fn replay_named_receive(
        &mut self,
        session: &DurableSession,
        resting_state: &Start,
        logs: &BTreeMap<RaceReceive, Log>,
        receive: RaceReceive,
        race: (&[TestOperation], &OwnLists, RaceContext),
    ) -> Result<(), String> {
        let (race_datum, own, context) = race;
        let log = logs
            .get(&receive)
            .cloned()
            .ok_or_else(|| format!("no companion log names {receive:?}"))?;
        let segment = Segment {
            operations: race_datum,
            own,
            play_label: TraceLabel {
                mode: "race play of",
                source: "store",
                number: 1,
            },
            replay_label: TraceLabel {
                mode: receive.replay_mode(),
                source: "store",
                number: 1,
            },
            context: format!(
                "race at the resting state {context:?} replayed with a log naming {receive:?}"
            ),
        };
        let (steps, _) = self
            .replay(&session.replay, resting_state, log, &segment)
            .await?;
        self.judge_replay(&steps, receive, context, &segment.context)
    }

    async fn races_after_reopen(
        &mut self,
        directory: &Path,
        logs: &BTreeMap<RaceReceive, Log>,
    ) -> Result<(), String> {
        let session = open_session(directory).await?;
        let operations = race_operations();
        let own = own_lists(&operations);
        let resting = [
            operations[DATUM_ON_A].clone(),
            operations[RECEIVE_ON_AB].clone(),
            operations[RECEIVE_ON_BA].clone(),
        ];
        let race_datum = [operations[DATUM_ON_B].clone()];
        let label = |mode: &'static str| TraceLabel {
            mode,
            source: "store",
            number: 2,
        };
        let resting_segment = Segment {
            operations: &resting,
            own: &own,
            play_label: label("play of the resting receives of"),
            replay_label: label("replay of the resting receives of"),
            context: "races after reopen, resting receives".to_string(),
        };
        let mut reference = TestReference::new(&GuardingMatch);
        let resting_state = self
            .rest_receives(&session, &mut reference, &resting, &resting_segment)
            .await?;
        let session = self
            .reopen(session, directory, &resting_state, "races after reopen, reopen")
            .await?;
        for receive in RaceReceive::BOTH {
            self.replay_named_receive(
                &session,
                &resting_state,
                logs,
                receive,
                (&race_datum[..], &own, RaceContext::AfterReopen),
            )
            .await?;
        }
        let after_reopen = Segment {
            operations: &race_datum,
            own: &own,
            play_label: label("race play after a reopen of"),
            replay_label: label("race replay after a reopen of"),
            context: "races after reopen, race after a reopen".to_string(),
        };
        self.race_in_play(
            &session,
            &mut reference,
            &resting_state,
            &after_reopen,
            (RaceContext::AfterReopen, RaceContext::AfterReopen),
        )
        .await
    }

    async fn run(mut self) -> JoinOrderReport {
        for seed in TRACE_SEEDS {
            let directory = StoreDirectory::create(&format!("seed-{seed}"));
            let outcome = self.generated_trace(seed, &directory.location).await;
            self.report.conclude(&format!("seed {seed}"), outcome);
        }
        let hot = StoreDirectory::create("hot-races");
        let outcome = self.hot_races(&hot.location).await;
        self.report.conclude("hot races", outcome);
        let after_control = StoreDirectory::create("races-after-control");
        let logs = match self.races_after_control(&after_control.location).await {
            Ok(logs) => {
                self.report.conclude("races after control", Ok(()));
                Some(logs)
            }
            Err(reason) => {
                self.report.conclude("races after control", Err(reason));
                None
            }
        };
        let after_reopen = StoreDirectory::create("races-after-reopen");
        let outcome =
            match &logs {
                Some(logs) => self.races_after_reopen(&after_reopen.location, logs).await,
                None => Err("not run: the companion logs of the races after control are missing"
                    .to_string()),
            };
        self.report.conclude("races after reopen", outcome);
        self.report
    }
}

fn join_order_report() -> &'static JoinOrderReport {
    static REPORT: OnceLock<JoinOrderReport> = OnceLock::new();
    REPORT.get_or_init(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("current-thread tokio runtime for the durable join-order run")
            .block_on(Box::pin(Conformance::new().run()))
    })
}

fn assert_tally(name: &str, tally: &PropertyTally) {
    assert!(tally.checks > 0, "{name}: no check ran");
    assert_eq!(
        tally.violations, 0,
        "{name}: {} of {} checks failed; the first failures are {:#?}",
        tally.violations, tally.checks, tally.first_violations
    );
}

fn assert_every_run_completed(report: &JoinOrderReport) {
    assert!(report.stopped.is_empty(), "runs stopped before their end: {:#?}", report.stopped);
    assert_eq!(report.completed_runs, report.runs, "every run reaches its end");
    for (view, mode) in [("play", &report.play), ("replay", &report.replay)] {
        assert!(
            mode.failures.is_empty(),
            "{view}: the driver could not complete: {:#?}",
            mode.failures
        );
        assert_eq!(mode.traces, mode.completed_traces, "{view}: every driven trace completes");
    }
}

fn assert_cases_occurred(report: &JoinOrderReport, cases: &[Case]) {
    let missing: Vec<&Case> = cases
        .iter()
        .filter(|case| report.occurrences(**case) == 0)
        .collect();
    assert!(
        missing.is_empty(),
        "cases that did not occur: {missing:?}; the cases that occurred: {:#?}",
        report.cases
    );
}

#[test]
fn every_comm_pairs_each_pattern_with_the_datum_of_its_own_channel_position() {
    let report = join_order_report();
    assert_tally("pairing of every COMM", &report.pairing);
    assert_tally("membership of every play COMM", &report.play.membership);
    assert_tally("membership of every replay COMM", &report.replay.membership);
    assert_every_run_completed(report);
    assert_cases_occurred(report, &[operation_cases(), comm_cases()].concat());
}

#[test]
fn enabled_rendezvous_is_empty_after_every_operation_on_the_durable_backend() {
    let report = join_order_report();
    assert_tally("enabled set after every play operation", &report.play.enabled_sets);
    assert_tally("enabled set after every replay operation", &report.replay.enabled_sets);
    assert_tally("enabled set after every control step", &report.enabled_after_control);
    assert_every_run_completed(report);
    assert_cases_occurred(report, &[operation_cases(), control_cases()].concat());
}

#[test]
fn a_continuation_is_returned_only_for_its_own_ordered_channel_list() {
    let report = join_order_report();
    assert_tally("reads by literal key", &report.literal_reads);
    assert_tally("contents after every control step", &report.contents_after_control);
    assert_tally("play contents after every operation", &report.play.contents);
    assert_tally("replay contents after every operation", &report.replay.contents);
    assert_tally("root after every reset and reopen", &report.roots_after_control);
    assert_every_run_completed(report);
    assert_cases_occurred(report, &[read_cases(), control_cases()].concat());
}

#[test]
fn a_datum_enabling_both_orders_fires_an_enabled_member_and_replay_follows_its_log() {
    let report = join_order_report();
    assert_tally("membership of the race COMM", &report.race_membership);
    assert_tally("replay performs the receive its log names", &report.replay_follows_log);
    assert_every_run_completed(report);
    assert_eq!(
        report.occurrences(Case::RaceOrderPlayed),
        RACE_ORDERS,
        "every order of the race operations is played"
    );
    assert_cases_occurred(report, &race_cases());
}

#[test]
fn play_and_replay_of_its_own_log_agree_on_results_contents_and_roots() {
    let report = join_order_report();
    assert_tally(
        "operations of play and replay, and the multiset of their results",
        &report.agreed_results,
    );
    assert_tally("contents of play and replay", &report.agreed_contents);
    assert_tally("roots of play and replay", &report.agreed_roots);
    assert_tally("one root, one contents", &report.roots_name_contents);
    assert_every_run_completed(report);
    assert_cases_occurred(report, &replay_cases());
}

#[test]
fn generated_traces_cover_every_listed_case() {
    let report = join_order_report();
    assert_every_run_completed(report);
    assert_cases_occurred(report, &every_listed_case());
    for (name, tally) in report.tallies() {
        println!("{name}: {} checks, {} violations", tally.checks, tally.violations);
    }
    println!("runs: {} completed of {}", report.completed_runs, report.runs);
    println!(
        "replayed segments whose identical operations fired in another order than in play: {} ({} \
         steps)",
        report.reordered_segments, report.reordered_steps
    );
    for (case, occurrences) in &report.cases {
        println!("{case:?}: {occurrences}");
    }
}
