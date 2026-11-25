use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::JoinHandle;
use std::time::Duration;

use proptest::prelude::*;
use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};
use tokio::sync::oneshot;

use super::durable_publication::directory_snapshot;
use super::durable_rspace_checkpoint::{
    CHANNELS, Contents, DurableStore, GROUPS, Operation, admit, consume, expected,
    generated_traces, hard_checkpoint, observe_root, open_view, perform, produce, published_root,
    seeded_traces,
};
use crate::rspace::checkpoint::Checkpoint;
use crate::rspace::errors::{AuthorityBackendMismatch, HistoryError, RSpaceError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_hashes};
use crate::rspace::history::cold_store::CanonicalCollectionKind;
use crate::rspace::history::history_reader::HistoryReaderBase;
use crate::rspace::history::history_repository::HistoryRepository;
use crate::rspace::hot_store_trie_action::{
    HotStoreTrieAction, TrieDeleteAction, TrieDeleteCanonicalCollection, TrieDeleteConsume,
    TrieDeleteProduce, TrieInsertAction, TrieInsertBinaryConsume, TrieInsertBinaryProduce,
    TrieInsertCanonicalCollection, TrieInsertCanonicalProduce, TrieInsertConsume, TrieInsertJoins,
    TrieInsertProduce,
};
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::merger::event_log_index::EventLogIndex;
use crate::rspace::merger::merging_logic::NumberChannelsDiff;
use crate::rspace::merger::state_change::StateChange;
use crate::rspace::merger::state_change_merger::compute_trie_actions;
use crate::rspace::persistence::durable::journal_owner_hooks::{self, JournalOwnerHookPoint};
use crate::rspace::persistence::{DurableStateRootV1, DurableViewReaderV1};
use crate::rspace::rspace::RSpace;
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::serializers::serializers::{encode_continuation_record, encode_datum};
use crate::rspace::state::rspace_state_authority::{DurableOwnerGuardV1, DurableOwnerLockV1};
use crate::rspace::trace::event::{Consume, Produce};

type Repository =
    Arc<Box<dyn HistoryRepository<String, String, String, String> + Send + Sync + 'static>>;
type Action = HotStoreTrieAction<String, String, String, String>;
type Continuation = WaitingContinuation<String, String>;
type State = (Blake2b256Hash, Contents);
type StoredContinuation = (Vec<String>, String);

const GENERATED_TRACES: u32 = 12;
const PREIMAGE_KEY_LEN: usize = 32;
const ORDERED_GROUP_COUNT_LEN: usize = 4;
const HELD_ORDER: &[&str] = &["b", "a"];
const ADDED_ORDER: &[&str] = &["a", "b"];
const STORED_PAIR: &[&str] = &["b", "c"];
const UNREGISTERED_CHANNEL: &str = "z";
const MISPLACED: &str = "the continuation added in (a,b) was published in another group";
const OUTLIVED: &str = "the join membership of (a,b) outlived its last continuation";
const DUPLICATE: &str = "Cannot process duplicate actions on one key.";
const OWNER_CLOSED: &str = "the durable owner refused the view checkpoint: Closed";
const DEADLOCK_LIMIT: Duration = Duration::from_secs(30);
const MERGE_DEADLOCK: &str =
    "a merge did not return within 30 seconds after the owner was released";
const CHECKPOINT_DEADLOCK: &str =
    "the waiting checkpoint did not complete within 30 seconds after the merges returned";
const LOCK_USERS: usize = 3;
const LOCK_SCHEDULES: u32 = 512;
const LONGEST_LOCK_SCHEDULE: usize = 48;
const NEW_USER_AFTER_A_RELEASE: &[usize] = &[0, 1, 0, 2];
const LATER_WAITER_FIRST: &[usize] = &[0, 1, 2, 0, 2, 1, 2, 1, 1];

struct Played {
    store: DurableStore,
    states: Vec<State>,
}

enum Refusal {
    Exactly(HistoryError),
    DecodeBeginning(String),
}

#[derive(Clone, Copy, Debug, Default)]
struct MergeCoverage {
    traces: u32,
    merges: u32,
    merges_without_an_action: u32,
    merges_on_the_published_state: u32,
    merges_on_an_earlier_state: u32,
    merges_that_moved_the_published_root: u32,
    data_inserts: u32,
    data_deletes: u32,
    bucket_inserts: u32,
    bucket_inserts_naming_two_ordered_groups: u32,
    bucket_deletes: u32,
    join_actions: u32,
}

impl MergeCoverage {
    fn merge(&mut self, other: Self) {
        self.traces += other.traces;
        self.merges += other.merges;
        self.merges_without_an_action += other.merges_without_an_action;
        self.merges_on_the_published_state += other.merges_on_the_published_state;
        self.merges_on_an_earlier_state += other.merges_on_an_earlier_state;
        self.merges_that_moved_the_published_root += other.merges_that_moved_the_published_root;
        self.data_inserts += other.data_inserts;
        self.data_deletes += other.data_deletes;
        self.bucket_inserts += other.bucket_inserts;
        self.bucket_inserts_naming_two_ordered_groups +=
            other.bucket_inserts_naming_two_ordered_groups;
        self.bucket_deletes += other.bucket_deletes;
        self.join_actions += other.join_actions;
    }

    fn count_actions(&mut self, actions: &[Action]) {
        for action in actions {
            match action {
                HotStoreTrieAction::TrieInsertAction(
                    TrieInsertAction::TrieInsertBinaryProduce(_),
                ) => self.data_inserts += 1,
                HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteProduce(_)) => {
                    self.data_deletes += 1;
                }
                HotStoreTrieAction::TrieInsertAction(
                    TrieInsertAction::TrieInsertBinaryConsume(insert),
                ) => {
                    self.bucket_inserts += 1;
                    self.bucket_inserts_naming_two_ordered_groups +=
                        u32::from(ordered_groups_named(&insert.continuations) >= 2);
                }
                HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteConsume(_)) => {
                    self.bucket_deletes += 1;
                }
                HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryJoins(
                    _,
                )) |
                HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteJoins(_)) => {
                    self.join_actions += 1;
                }
                typed => panic!("the merger built an action of the LMDB repository: {typed:?}"),
            }
        }
    }

    fn assert_complete(&self) {
        let required = [
            ("a trace", self.traces),
            ("a merge", self.merges),
            ("a merge without an action", self.merges_without_an_action),
            ("a merge on the published state", self.merges_on_the_published_state),
            ("a merge on an earlier state", self.merges_on_an_earlier_state),
            ("a merge that moved the published root", self.merges_that_moved_the_published_root),
            ("a data insert", self.data_inserts),
            ("a data delete", self.data_deletes),
            ("a bucket insert", self.bucket_inserts),
            (
                "a bucket insert that names two ordered groups",
                self.bucket_inserts_naming_two_ordered_groups,
            ),
            ("a bucket delete", self.bucket_deletes),
            ("a join action", self.join_actions),
        ];
        for (case, count) in required {
            assert!(count > 0, "the seeded traces never covered {case}: {self:?}");
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct OrderCoverage {
    traces: u32,
    merges: u32,
    merges_of_two_or_more_actions: u32,
}

impl OrderCoverage {
    fn merge(&mut self, other: Self) {
        self.traces += other.traces;
        self.merges += other.merges;
        self.merges_of_two_or_more_actions += other.merges_of_two_or_more_actions;
    }
}

fn named(names: &[&str]) -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() }

fn channel_hash(name: &str) -> Blake2b256Hash { hash(&name.to_owned()) }

fn bucket_key(names: &[&str]) -> Blake2b256Hash {
    hash_from_hashes(&names.iter().map(|name| channel_hash(name)).collect())
}

fn waiting(names: &[&str], patterns: &[&str], body: &str) -> Continuation {
    WaitingContinuation::create(
        &named(names),
        &named(patterns),
        &body.to_owned(),
        false,
        BTreeSet::new(),
    )
}

fn stored(patterns: &[&str], body: &str) -> StoredContinuation {
    (named(patterns), body.to_owned())
}

fn ordered_group_prefix(names: &[&str]) -> Vec<u8> {
    let count = u32::try_from(names.len()).expect("a test group holds fewer than 2^32 channels");
    let mut prefix = Vec::with_capacity(ORDERED_GROUP_COUNT_LEN + names.len() * PREIMAGE_KEY_LEN);
    prefix.extend_from_slice(&count.to_le_bytes());
    for name in names {
        prefix.extend_from_slice(&channel_hash(name).0);
    }
    prefix
}

fn ordered_group_record(names: &[&str], continuation: &Continuation) -> Vec<u8> {
    let mut record = ordered_group_prefix(names);
    record.extend_from_slice(&encode_continuation_record(continuation));
    record
}

fn ordered_groups_named(records: &[Vec<u8>]) -> usize {
    records
        .iter()
        .map(|record| {
            let (count, _) = record
                .split_first_chunk::<ORDERED_GROUP_COUNT_LEN>()
                .expect("a continuation record of the merger begins with a member count");
            let members = usize::try_from(u32::from_le_bytes(*count))
                .expect("a member count fits the address space");
            &record[..ORDERED_GROUP_COUNT_LEN + members * PREIMAGE_KEY_LEN]
        })
        .collect::<BTreeSet<_>>()
        .len()
}

fn insert_data(key: Blake2b256Hash, data: Vec<Vec<u8>>) -> Action {
    HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryProduce(
        TrieInsertBinaryProduce { hash: key, data },
    ))
}

fn delete_data(key: Blake2b256Hash) -> Action {
    HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteProduce(
        TrieDeleteProduce::new(key),
    ))
}

fn insert_bucket(key: Blake2b256Hash, continuations: Vec<Vec<u8>>) -> Action {
    HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryConsume(
        TrieInsertBinaryConsume {
            hash: key,
            continuations,
        },
    ))
}

fn delete_bucket(key: Blake2b256Hash) -> Action {
    HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteConsume(
        TrieDeleteConsume::new(key),
    ))
}

fn without_a_preimage(named_key: &str, key: &[u8]) -> Refusal {
    Refusal::Exactly(HistoryError::MergeError(format!(
        "a merge action names {named_key} {} without a preimage",
        hex::encode(key)
    )))
}

fn backend_mismatch() -> Refusal {
    Refusal::Exactly(HistoryError::BackendMismatch(AuthorityBackendMismatch::History))
}

fn duplicate_action() -> Refusal {
    Refusal::Exactly(HistoryError::ActionError(DUPLICATE.to_owned()))
}

fn affecting_every_channel_and_group() -> EventLogIndex {
    let mut index = EventLogIndex::empty();
    let event = "event".to_owned();
    for name in CHANNELS {
        index
            .produces_linear
            .0
            .insert(Produce::create(&name.to_owned(), &event, false));
    }
    for members in GROUPS {
        let channels: Vec<String> = members
            .iter()
            .map(|&member| CHANNELS[member].to_owned())
            .collect();
        let patterns = vec![event.clone(); channels.len()];
        index
            .consumes_linear_and_peeks
            .0
            .insert(Consume::create(&channels, &patterns, &event, false));
    }
    index
}

fn play(prefix: &str, trace: &[Vec<Operation>]) -> Played {
    let store = DurableStore::open(prefix);
    let mut contents = Contents::default();
    let mut states = Vec::with_capacity(trace.len() + 1);
    states.push((published_root(&store.slot), contents.clone()));
    for operations in trace {
        for &(operation, fired) in &admit(&mut contents, operations).admitted {
            assert_eq!(
                perform(&store.view, operation),
                fired,
                "the view's effect of {operation:?} differs from the model"
            );
        }
        states.push((hard_checkpoint(&store.view).root, contents.clone()));
    }
    Played { store, states }
}

fn roots_of(played: &Played) -> Vec<Blake2b256Hash> {
    played.states.iter().map(|(root, _)| root.clone()).collect()
}

fn repository_of(store: &DurableStore) -> Repository { store.view.get_history_repository() }

fn merge_actions(
    repository: &Repository,
    base: &Blake2b256Hash,
    target: &Blake2b256Hash,
) -> Vec<Action> {
    let reader_at = |root: &Blake2b256Hash| {
        repository
            .get_history_reader_struct(root)
            .expect("the durable repository opens a history reader struct at a retained state")
    };
    let changes =
        StateChange::new(reader_at(base), reader_at(target), &affecting_every_channel_and_group())
            .expect("StateChange::new over the durable readers of two retained states succeeds");
    let base_reader = repository
        .get_history_reader(base)
        .expect("the durable repository opens a history reader at the merge base");
    compute_trie_actions(&changes, &base_reader, &NumberChannelsDiff::new(), |_, _, _| Ok(None))
        .expect("the merger builds the actions of a state change")
}

fn merge(
    repository: &Repository,
    base: &Blake2b256Hash,
    actions: Vec<Action>,
) -> Result<Blake2b256Hash, HistoryError> {
    repository
        .reset(base)?
        .do_checkpoint(actions)
        .map(|merged| merged.root())
}

fn continuations_at(
    store: &DurableStore,
    root: &Blake2b256Hash,
    names: &[&str],
) -> Vec<StoredContinuation> {
    let target = DurableStateRootV1::try_from(root).expect("a merged root is a durable state root");
    let (resolved, handle) = store
        .slot
        .published_core()
        .read_handle(Some(target))
        .expect("the store retains the state of a merged root");
    DurableViewReaderV1::new(handle, resolved.roots())
        .get_continuations_canonical(&named(names))
        .into_iter()
        .map(|held| (held.patterns.as_ref().clone(), held.continuation.as_ref().clone()))
        .collect()
}

fn joins_at(store: &DurableStore, root: &Blake2b256Hash, name: &str) -> Vec<Vec<String>> {
    let target = DurableStateRootV1::try_from(root).expect("a merged root is a durable state root");
    let (resolved, handle) = store
        .slot
        .published_core()
        .read_handle(Some(target))
        .expect("the store retains the state of a merged root");
    DurableViewReaderV1::new(handle, resolved.roots()).get_joins_canonical(&name.to_owned())
}

fn generated_runner() -> prop::test_runner::TestRunner {
    prop::test_runner::TestRunner::new(ProptestConfig {
        cases: GENERATED_TRACES,
        failure_persistence: None,
        ..ProptestConfig::default()
    })
}

fn check_the_two_orders_of_one_pair() {
    let held = consume(HELD_ORDER, &["v0", "v0"], "k0");
    let added = consume(ADDED_ORDER, &["v1", "v1"], "k1");
    let source = play("durable-merge-checkpoint-orders-", &[vec![held], vec![added]]);
    let twin = play("durable-merge-checkpoint-orders-twin-", &[vec![held]]);
    let [_, (base, base_contents), (target, target_contents)] = source.states.as_slice() else {
        panic!("the source store holds its genesis state and one state for each segment");
    };
    assert_eq!(
        roots_of(&twin),
        [source.states[0].0.clone(), base.clone()],
        "two stores that play the same segment reach different roots"
    );
    let forward = merge_actions(&repository_of(&source.store), base, target);
    let orders_named: Vec<usize> = forward
        .iter()
        .map(|action| match action {
            HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryConsume(
                insert,
            )) => ordered_groups_named(&insert.continuations),
            other => panic!("adding (a,b) beside (b,a) built another action: {other:?}"),
        })
        .collect();
    assert_eq!(
        orders_named,
        [2],
        "adding (a,b) to a bucket that holds (b,a) is one bucket insert that names both orders, \
         without a join action"
    );

    let twin_repository = repository_of(&twin.store);
    let files = directory_snapshot(twin.store.path());
    let merged = merge(&twin_repository, base, forward).unwrap_or_else(|refusal| {
        panic!("the merge that adds (a,b) beside (b,a) was refused: {refusal:?}")
    });
    assert_eq!(
        continuations_at(&twin.store, &merged, ADDED_ORDER),
        [stored(&["v1", "v1"], "k1")],
        "{MISPLACED}"
    );
    assert_eq!(
        continuations_at(&twin.store, &merged, HELD_ORDER),
        [stored(&["v0", "v0"], "k0")],
        "the continuation held in (b,a) did not stay alone in its group"
    );
    assert_eq!(
        observe_root(&twin.store.slot, &merged),
        expected(target_contents),
        "the contents at the merged root differ from the base contents with (a,b) added"
    );
    assert_eq!(
        (&merged, published_root(&twin.store.slot)),
        (target, merged.clone()),
        "the twin did not publish the root that ordinary consumes gave the same contents"
    );
    assert_ne!(
        directory_snapshot(twin.store.path()),
        files,
        "the merge returned a state that the twin never held without writing a file"
    );

    let backward = merge_actions(&twin_repository, &merged, base);
    let reverted = merge(&twin_repository, &merged, backward).unwrap_or_else(|refusal| {
        panic!("the merge that removes (a,b) beside (b,a) was refused: {refusal:?}")
    });
    assert!(
        ADDED_ORDER
            .iter()
            .all(|name| !joins_at(&twin.store, &reverted, name).contains(&named(ADDED_ORDER))),
        "{OUTLIVED}"
    );
    assert_eq!(
        (
            continuations_at(&twin.store, &reverted, ADDED_ORDER),
            continuations_at(&twin.store, &reverted, HELD_ORDER),
        ),
        (Vec::new(), vec![stored(&["v0", "v0"], "k0")]),
        "removing (a,b) did not leave the bucket with the continuation of (b,a) alone"
    );
    assert_eq!(
        observe_root(&twin.store.slot, &reverted),
        expected(base_contents),
        "the contents at the reverted root differ from the base contents"
    );
    assert_eq!(
        (&reverted, published_root(&twin.store.slot)),
        (base, reverted.clone()),
        "the twin did not publish the root of the base contents again"
    );
}

fn check_merges(trace: &[Vec<Operation>]) -> Result<MergeCoverage, TestCaseError> {
    let played = play("durable-merge-checkpoint-play-", trace);
    let repository = repository_of(&played.store);
    let mut coverage = MergeCoverage {
        traces: 1,
        ..MergeCoverage::default()
    };
    for (base, base_contents) in &played.states {
        for (target, target_contents) in &played.states {
            let actions = merge_actions(&repository, base, target);
            prop_assert_eq!(
                actions.is_empty(),
                base_contents == target_contents,
                "the merger builds actions exactly for two states of different contents"
            );
            coverage.count_actions(&actions);
            let without_an_action = actions.is_empty();
            let published_before = published_root(&played.store.slot);
            let merged = merge(&repository, base, actions).map_err(|refusal| {
                TestCaseError::fail(format!(
                    "a merge of the merger's actions on their base was refused: {refusal:?}"
                ))
            })?;
            prop_assert_eq!(
                observe_root(&played.store.slot, &merged),
                expected(target_contents),
                "the contents at the merged root differ from the base contents with the actions \
                 applied"
            );
            let published_after = published_root(&played.store.slot);
            if without_an_action {
                prop_assert_eq!(
                    (&merged, &published_after),
                    (base, &published_before),
                    "a merge without an action returned another root or published a state"
                );
            }
            coverage.merges += 1;
            coverage.merges_without_an_action += u32::from(without_an_action);
            coverage.merges_on_the_published_state += u32::from(*base == published_before);
            coverage.merges_on_an_earlier_state += u32::from(*base != published_before);
            coverage.merges_that_moved_the_published_root +=
                u32::from(published_after != published_before);
        }
    }
    Ok(coverage)
}

fn check_action_orders(trace: &[Vec<Operation>]) -> Result<OrderCoverage, TestCaseError> {
    let played = play("durable-merge-checkpoint-order-", trace);
    let twin = play("durable-merge-checkpoint-order-twin-", trace);
    prop_assert_eq!(
        roots_of(&played),
        roots_of(&twin),
        "two stores that play the same trace reach different roots"
    );
    let repository = repository_of(&played.store);
    let twin_repository = repository_of(&twin.store);
    let mut coverage = OrderCoverage {
        traces: 1,
        ..OrderCoverage::default()
    };
    for (base, _) in &played.states {
        for (target, _) in &played.states {
            let actions = merge_actions(&repository, base, target);
            let mut reversed = merge_actions(&twin_repository, base, target);
            reversed.reverse();
            prop_assert_eq!(
                actions.len(),
                reversed.len(),
                "two stores with the same history build different numbers of actions"
            );
            let reordered = actions.len() >= 2;
            let in_order = merge(&repository, base, actions).map_err(|refusal| {
                TestCaseError::fail(format!(
                    "a merge in the merger's order was refused: {refusal:?}"
                ))
            })?;
            let in_reverse = merge(&twin_repository, base, reversed).map_err(|refusal| {
                TestCaseError::fail(format!(
                    "a merge in the reversed order was refused: {refusal:?}"
                ))
            })?;
            prop_assert_eq!(
                (&in_order, &in_reverse),
                (target, target),
                "a merged root is not the root that ordinary produces and consumes gave the same \
                 contents"
            );
            coverage.merges += 1;
            coverage.merges_of_two_or_more_actions += u32::from(reordered);
        }
    }
    Ok(coverage)
}

#[test]
fn merge_actions_publish_the_base_contents_with_the_actions_applied() {
    check_the_two_orders_of_one_pair();
    let mut seeded = MergeCoverage::default();
    for trace in seeded_traces() {
        seeded.merge(check_merges(&trace).expect("a seeded trace satisfies MG-04"));
    }
    println!("durable merge seeds: {seeded:?}");
    seeded.assert_complete();
    let generated = Cell::new(MergeCoverage::default());
    generated_runner()
        .run(&generated_traces(), |trace| {
            let mut total = generated.get();
            total.merge(check_merges(&trace)?);
            generated.set(total);
            Ok(())
        })
        .expect("generated traces satisfy MG-04");
    assert!(generated.get().traces >= GENERATED_TRACES);
    println!("durable merge generated traces: {:?}", generated.get());
}

#[test]
fn the_merged_root_is_a_function_of_the_contents() {
    let mut seeded = OrderCoverage::default();
    for trace in seeded_traces() {
        seeded.merge(check_action_orders(&trace).expect("a seeded trace satisfies MG-05"));
    }
    println!("durable merge order seeds: {seeded:?}");
    assert!(
        seeded.merges_of_two_or_more_actions > 0,
        "the seeded traces never reordered two actions: {seeded:?}"
    );
    let generated = Cell::new(OrderCoverage::default());
    generated_runner()
        .run(&generated_traces(), |trace| {
            let mut total = generated.get();
            total.merge(check_action_orders(&trace)?);
            generated.set(total);
            Ok(())
        })
        .expect("generated traces satisfy MG-05");
    assert!(generated.get().traces >= GENERATED_TRACES);
    println!("durable merge order generated traces: {:?}", generated.get());
}

#[test]
fn an_action_without_a_preimage_is_refused_before_any_write() {
    let played = play("durable-merge-checkpoint-refusals-", &[
        vec![produce("a", "v0"), consume(STORED_PAIR, &["v0", "v1"], "k0")],
        vec![produce("a", "v1")],
        vec![produce("c", "v0"), consume(&["a"], &["v1"], "k1")],
        vec![produce("a", "v1")],
    ]);
    let [_, (base, _), _, (target, target_contents), (current, _)] = played.states.as_slice()
    else {
        panic!("the store holds its genesis state and one state for each segment");
    };
    let repository = repository_of(&played.store);
    let valid = merge_actions(&repository, base, target);
    assert_eq!(valid.len(), 1, "the valid list is the one data insert on channel c: {valid:?}");

    let unregistered = channel_hash(UNREGISTERED_CHANNEL);
    let stored_bucket = bucket_key(STORED_PAIR);
    let unregistered_bucket = bucket_key(&["a", "c"]);
    let pair_with_unregistered = ["a", UNREGISTERED_CHANNEL];
    let typed_datum = Datum::create(&"a".to_owned(), "v0".to_owned(), false);
    let refused: Vec<(&str, Vec<Action>, Refusal)> = vec![
        (
            "data inserted on a channel hash without a preimage",
            vec![insert_data(unregistered.clone(), vec![encode_datum(&Datum::create(
                &UNREGISTERED_CHANNEL.to_owned(),
                "v0".to_owned(),
                false,
            ))])],
            without_a_preimage("the channel hash", &unregistered.0),
        ),
        (
            "data deleted on a channel hash without a preimage",
            vec![delete_data(unregistered.clone())],
            without_a_preimage("the channel hash", &unregistered.0),
        ),
        (
            "a data key of 31 bytes",
            vec![delete_data(Blake2b256Hash::from_bytes(vec![7; 31]))],
            without_a_preimage("the channel hash", &[7; 31]),
        ),
        (
            "a deleted bucket without a registered group",
            vec![delete_bucket(unregistered_bucket.clone())],
            without_a_preimage("the bucket key", &unregistered_bucket.0),
        ),
        (
            "a bucket key of 33 bytes",
            vec![delete_bucket(Blake2b256Hash::from_bytes(vec![7; 33]))],
            without_a_preimage("the bucket key", &[7; 33]),
        ),
        (
            "a record whose ordered group names a channel hash without a preimage",
            vec![insert_bucket(bucket_key(&pair_with_unregistered), vec![ordered_group_record(
                &pair_with_unregistered,
                &waiting(&pair_with_unregistered, &["v0", "v0"], "k0"),
            )])],
            without_a_preimage("the member channel hash", &unregistered.0),
        ),
        (
            "a record whose ordered group does not hash to its bucket key",
            vec![insert_bucket(stored_bucket.clone(), vec![ordered_group_record(
                ADDED_ORDER,
                &waiting(ADDED_ORDER, &["v0", "v0"], "k1"),
            )])],
            Refusal::Exactly(HistoryError::MergeError(format!(
                "a continuation record of the merge action on {} names an ordered group that does \
                 not hash to that bucket key",
                hex::encode(&stored_bucket.0)
            ))),
        ),
        (
            "a record without a complete ordered group",
            vec![insert_bucket(stored_bucket.clone(), vec![vec![2, 0, 0, 0, 1, 2, 3]])],
            Refusal::Exactly(HistoryError::DecodeError(format!(
                "a continuation record of the merge action on {} does not begin with an ordered \
                 group",
                hex::encode(&stored_bucket.0)
            ))),
        ),
        (
            "a continuation record that does not decode",
            vec![insert_bucket(stored_bucket.clone(), vec![ordered_group_prefix(STORED_PAIR)])],
            Refusal::DecodeBeginning(format!(
                "a continuation record of the merge action on {} does not decode: ",
                hex::encode(&stored_bucket.0)
            )),
        ),
        (
            "a datum record that does not decode",
            vec![insert_data(channel_hash("a"), vec![vec![0xff]])],
            Refusal::DecodeBeginning(format!(
                "a datum record of the merge action on {} does not decode: ",
                hex::encode(&channel_hash("a").0)
            )),
        ),
        (
            "a typed data insert",
            vec![HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertProduce(
                TrieInsertProduce::new(channel_hash("a"), vec![typed_datum.clone()]),
            ))],
            backend_mismatch(),
        ),
        (
            "a canonical data insert",
            vec![HotStoreTrieAction::TrieInsertAction(
                TrieInsertAction::TrieInsertCanonicalProduce(TrieInsertCanonicalProduce {
                    hash: channel_hash("a"),
                    encoded_persisted_data: encode_datum(&typed_datum),
                    datum_count: 1,
                }),
            )],
            backend_mismatch(),
        ),
        (
            "a canonical collection insert",
            vec![HotStoreTrieAction::TrieInsertAction(
                TrieInsertAction::TrieInsertCanonicalCollection(TrieInsertCanonicalCollection {
                    kind: CanonicalCollectionKind::Joins,
                    hash: channel_hash("a"),
                    encoded_persisted_data: Vec::new(),
                    record_count: 0,
                }),
            )],
            backend_mismatch(),
        ),
        (
            "a typed join insert",
            vec![HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertJoins(
                TrieInsertJoins::new(channel_hash("b"), vec![named(STORED_PAIR)]),
            ))],
            backend_mismatch(),
        ),
        (
            "a typed continuation insert",
            vec![HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertConsume(
                TrieInsertConsume::new(stored_bucket.clone(), vec![waiting(
                    STORED_PAIR,
                    &["v0", "v1"],
                    "k1",
                )]),
            ))],
            backend_mismatch(),
        ),
        (
            "a canonical collection delete",
            vec![HotStoreTrieAction::TrieDeleteAction(
                TrieDeleteAction::TrieDeleteCanonicalCollection(TrieDeleteCanonicalCollection {
                    kind: CanonicalCollectionKind::Continuations,
                    hash: stored_bucket.clone(),
                }),
            )],
            backend_mismatch(),
        ),
        (
            "a second action on the data key of the valid action",
            vec![delete_data(channel_hash("c"))],
            duplicate_action(),
        ),
        (
            "a second action on one bucket key",
            vec![delete_bucket(stored_bucket.clone()), delete_bucket(stored_bucket.clone())],
            duplicate_action(),
        ),
    ];

    let files = directory_snapshot(played.store.path());
    for (case, invalid, refusal) in refused {
        let mut actions = valid.clone();
        actions.extend(invalid);
        let outcome = merge(&repository, base, actions);
        match (&outcome, &refusal) {
            (Err(returned), Refusal::Exactly(error)) => {
                assert_eq!(returned, error, "{case} is refused with another error");
            }
            (Err(HistoryError::DecodeError(text)), Refusal::DecodeBeginning(beginning)) => {
                assert!(
                    text.starts_with(beginning.as_str()),
                    "{case} is refused with another decode error: {text}"
                );
            }
            _ => panic!("{case} is not refused as designed: {outcome:?}"),
        }
        assert_eq!(
            directory_snapshot(played.store.path()),
            files,
            "{case} was refused after a write to the store"
        );
        assert_eq!(
            published_root(&played.store.slot),
            *current,
            "{case} was refused after a publication"
        );
    }

    assert_eq!(
        merge(&repository, base, valid),
        Ok(target.clone()),
        "the valid action alone is not published as the root of the base contents with it applied"
    );
    assert_eq!(observe_root(&played.store.slot, target), expected(target_contents));
    assert_eq!(
        published_root(&played.store.slot),
        *target,
        "the valid action alone did not move the published root"
    );
    assert_ne!(
        directory_snapshot(played.store.path()),
        files,
        "the valid action alone was published without a write to the store"
    );

    let directory = played.store.path().to_path_buf();
    let DurableStore {
        view,
        slot,
        authority,
        ..
    } = played.store;
    drop((view, slot, authority));
    let closed = directory_snapshot(&directory);
    assert_eq!(
        repository
            .do_checkpoint(vec![delete_data(channel_hash("c"))])
            .map(|merged| merged.root()),
        Err(HistoryError::ActionError(OWNER_CLOSED.to_owned())),
        "a merge on a repository whose owner is gone is not refused as designed"
    );
    assert_eq!(
        directory_snapshot(&directory),
        closed,
        "a merge on a repository whose owner is gone wrote to the store"
    );
}

#[test]
fn a_merge_on_a_base_that_is_not_current_publishes_the_successor_of_that_base() {
    let first_segment = vec![produce("a", "v0"), consume(STORED_PAIR, &["v0", "v1"], "k0")];
    let ahead = play("durable-merge-checkpoint-ahead-", &[
        first_segment.clone(),
        vec![produce("c", "v1")],
        vec![consume(ADDED_ORDER, &["v1", "v1"], "k1"), consume(&["a"], &["v0"], "k0")],
        vec![produce("b", "v1")],
    ]);
    let at_base = play("durable-merge-checkpoint-at-base-", &[first_segment]);
    let [_, (base, base_contents), _, (target, target_contents), (current, current_contents)] =
        ahead.states.as_slice()
    else {
        panic!("the store ahead holds its genesis state and one state for each segment");
    };
    assert_eq!(
        (at_base.states[1].0.clone(), published_root(&at_base.store.slot)),
        (base.clone(), base.clone()),
        "the store at the base did not publish the base as its last state"
    );
    assert_eq!(
        published_root(&ahead.store.slot),
        *current,
        "the store ahead did not publish two states after the base"
    );

    let ahead_repository = repository_of(&ahead.store);
    let actions = merge_actions(&ahead_repository, base, target);
    let mut built = MergeCoverage::default();
    built.count_actions(&actions);
    assert_eq!(
        (built.data_inserts, built.data_deletes, built.bucket_inserts, built.bucket_deletes),
        (1, 1, 1, 0),
        "the actions from the base to the target are one data insert, one data delete and one \
         bucket insert: {actions:?}"
    );
    assert!(built.join_actions > 0, "the first continuation of a bucket adds no join action");

    let merged_ahead = merge(&ahead_repository, base, actions.clone()).unwrap_or_else(|refusal| {
        panic!("the merge on a base that is not current was refused: {refusal:?}")
    });
    let at_base_repository = repository_of(&at_base.store);
    let merged_at_base = merge(&at_base_repository, base, actions).unwrap_or_else(|refusal| {
        panic!("the merge on the last publication was refused: {refusal:?}")
    });
    assert_eq!(
        (&merged_ahead, &merged_at_base),
        (target, target),
        "the same actions on the same base gave a root that depends on the store's last \
         publication"
    );
    assert_eq!(
        (published_root(&ahead.store.slot), published_root(&at_base.store.slot)),
        (merged_ahead.clone(), merged_at_base.clone()),
        "a merge did not publish the successor of its base"
    );
    assert_eq!(
        (
            observe_root(&ahead.store.slot, &merged_ahead),
            observe_root(&at_base.store.slot, &merged_at_base),
        ),
        (expected(target_contents), expected(target_contents)),
        "the contents at a merged root differ from the base contents with the actions applied"
    );
    assert_eq!(
        observe_root(&ahead.store.slot, current),
        expected(current_contents),
        "the state that the merge superseded can no longer be read at its root"
    );

    let back = merge_actions(&at_base_repository, &merged_at_base, base);
    let reverted = merge(&at_base_repository, &merged_at_base, back)
        .unwrap_or_else(|refusal| panic!("the merge back to the base was refused: {refusal:?}"));
    assert_eq!(
        (&reverted, published_root(&at_base.store.slot)),
        (base, base.clone()),
        "the actions back to the base did not publish the root of the base contents"
    );
    assert_eq!(observe_root(&at_base.store.slot, &reverted), expected(base_contents));
}

struct FirstPendingSignal<F> {
    operation: Pin<Box<F>>,
    first_pending: Option<oneshot::Sender<()>>,
}

impl<F: Future> Future for FirstPendingSignal<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<F::Output> {
        let signal = self.get_mut();
        match (signal.operation.as_mut().poll(context), signal.first_pending.take()) {
            (Poll::Pending, Some(first_pending)) => {
                first_pending
                    .send(())
                    .expect("the scenario awaits the first wait of the checkpoint");
                Poll::Pending
            }
            (polled, _) => polled,
        }
    }
}

struct WakeRecord(AtomicBool);

impl Wake for WakeRecord {
    fn wake(self: Arc<Self>) { self.0.store(true, Ordering::SeqCst); }
}

type OwnerAcquisition<'a> = Pin<Box<dyn Future<Output = DurableOwnerGuardV1<'a, u64>> + 'a>>;

#[derive(Default)]
struct LockUser<'a> {
    acquisition: Option<OwnerAcquisition<'a>>,
    guard: Option<DurableOwnerGuardV1<'a, u64>>,
}

#[derive(Clone, Copy, Debug, Default)]
struct LockCoverage {
    schedules: u32,
    releases_waking_two_waiters: u32,
    later_waiters_first_after_a_release: u32,
}

impl LockCoverage {
    fn merge(&mut self, other: Self) {
        self.schedules += other.schedules;
        self.releases_waking_two_waiters += other.releases_waking_two_waiters;
        self.later_waiters_first_after_a_release += other.later_waiters_first_after_a_release;
    }
}

fn spawn_checkpoint_reporting_its_first_wait(
    view: RSpace<String, String, String, String>,
) -> (tokio::task::JoinHandle<Result<Checkpoint, RSpaceError>>, oneshot::Receiver<()>) {
    let (first_pending, first_wait) = oneshot::channel();
    let checkpoint = tokio::spawn(FirstPendingSignal {
        operation: Box::pin(tokio::task::unconstrained(
            async move { view.create_checkpoint().await },
        )),
        first_pending: Some(first_pending),
    });
    (checkpoint, first_wait)
}

fn resume_the_panic_of(runtime_thread: JoinHandle<()>) -> ! {
    match runtime_thread.join() {
        Err(panic) => std::panic::resume_unwind(panic),
        Ok(()) => panic!("the runtime thread ended without reporting its scenario"),
    }
}

fn run_under_the_deadlock_watchdog<M, T>(
    scenario: impl FnOnce(mpsc::Sender<M>) -> T + Send + 'static,
) -> (M, T)
where
    M: Send + 'static,
    T: Send + 'static,
{
    let (report_sender, reports) = mpsc::channel();
    let (outcome_sender, outcomes) = mpsc::channel();
    let runtime_thread = std::thread::spawn(move || {
        let outcome = scenario(report_sender);
        outcome_sender
            .send(outcome)
            .expect("the test awaits the outcome of the scenario");
    });
    let report = match reports.recv_timeout(DEADLOCK_LIMIT) {
        Ok(report) => report,
        Err(RecvTimeoutError::Timeout) => panic!("{MERGE_DEADLOCK}"),
        Err(RecvTimeoutError::Disconnected) => resume_the_panic_of(runtime_thread),
    };
    let outcome = match outcomes.recv_timeout(DEADLOCK_LIMIT) {
        Ok(outcome) => outcome,
        Err(RecvTimeoutError::Timeout) => panic!("{CHECKPOINT_DEADLOCK}"),
        Err(RecvTimeoutError::Disconnected) => resume_the_panic_of(runtime_thread),
    };
    runtime_thread
        .join()
        .expect("the runtime thread does not panic");
    (report, outcome)
}

fn check_owner_lock_schedule(schedule: &[usize]) -> Result<LockCoverage, TestCaseError> {
    let lock = DurableOwnerLockV1::new(0_u64);
    let records: [Arc<WakeRecord>; LOCK_USERS] =
        std::array::from_fn(|_| Arc::new(WakeRecord(AtomicBool::new(false))));
    let wakers: [Waker; LOCK_USERS] =
        std::array::from_fn(|user| Waker::from(Arc::clone(&records[user])));
    let mut users: [LockUser<'_>; LOCK_USERS] = std::array::from_fn(|_| LockUser::default());
    let mut waiting_since = [None; LOCK_USERS];
    let mut free_since_release = false;
    let mut coverage = LockCoverage {
        schedules: 1,
        ..LockCoverage::default()
    };
    for (step, &user) in schedule.iter().enumerate() {
        if let Some(guard) = users[user].guard.take() {
            drop(guard);
            free_since_release = true;
            coverage.releases_waking_two_waiters +=
                u32::from(waiting_since.iter().flatten().count() >= 2);
            for (since, record) in waiting_since.iter().zip(&records) {
                prop_assert!(
                    since.is_none() || record.0.load(Ordering::SeqCst),
                    "a release left a waiter that registered before it asleep"
                );
            }
            continue;
        }
        coverage.later_waiters_first_after_a_release += u32::from(
            free_since_release &&
                waiting_since[user].is_some_and(|since| {
                    waiting_since.iter().flatten().any(|other| *other < since)
                }),
        );
        records[user].0.store(false, Ordering::SeqCst);
        let acquisition = users[user]
            .acquisition
            .get_or_insert_with(|| Box::pin(lock.lock()));
        let polled = acquisition
            .as_mut()
            .poll(&mut Context::from_waker(&wakers[user]));
        match polled {
            Poll::Ready(guard) => {
                prop_assert!(
                    users.iter().all(|other| other.guard.is_none()),
                    "two users hold the owner lock"
                );
                users[user] = LockUser {
                    acquisition: None,
                    guard: Some(guard),
                };
                waiting_since[user] = None;
                free_since_release = false;
            }
            Poll::Pending => {
                prop_assert!(
                    !free_since_release,
                    "a user found the owner lock taken although nobody took it after its release"
                );
                waiting_since[user].get_or_insert(step);
            }
        }
    }
    if let Some(holder) = users.iter_mut().find_map(|user| user.guard.take()) {
        drop(holder);
    }
    for ((user, record), waker) in users.iter_mut().zip(&records).zip(&wakers) {
        let Some(acquisition) = user.acquisition.as_mut() else {
            continue;
        };
        prop_assert!(
            record.0.load(Ordering::SeqCst),
            "a waiter was asleep after every holder had released the owner lock"
        );
        record.0.store(false, Ordering::SeqCst);
        let polled = acquisition.as_mut().poll(&mut Context::from_waker(waker));
        user.acquisition = None;
        prop_assert!(
            matches!(polled, Poll::Ready(_)),
            "a woken waiter did not take the free owner lock"
        );
    }
    Ok(coverage)
}

#[test]
fn a_merge_on_a_runtime_thread_returns_while_a_task_of_that_runtime_waits_for_the_owner() {
    let played = play("durable-merge-checkpoint-current-thread-", &[
        vec![produce("a", "v0")],
        vec![produce("b", "v1")],
    ]);
    let roots = roots_of(&played);
    let repository = repository_of(&played.store);
    let actions = merge_actions(&repository, &roots[0], &roots[2]);
    let base = roots[0].clone();
    let waiting_view = open_view(&played.store.authority);
    let publishing_view = open_view(&played.store.authority);
    assert_eq!(
        perform(&publishing_view, produce("c", "v0")),
        None,
        "a produce on a channel without a continuation fired"
    );
    let (held_sender, held) = mpsc::channel();
    let (release_sender, release) = mpsc::channel();
    let publisher = std::thread::spawn(move || {
        let _held_owner =
            journal_owner_hooks::arm(JournalOwnerHookPoint::AfterCapture, move || {
                held_sender
                    .send(())
                    .expect("the test awaits the held owner");
                release.recv().expect("the test releases the publication");
            });
        hard_checkpoint(&publishing_view).root
    });
    held.recv().expect("the publishing thread holds the owner");
    let (merged, waited) = run_under_the_deadlock_watchdog(move |report| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a current-thread runtime builds")
            .block_on(async move {
                let (checkpoint, first_wait) =
                    spawn_checkpoint_reporting_its_first_wait(waiting_view);
                first_wait
                    .await
                    .expect("the waiting view's checkpoint waits for the owner");
                release_sender
                    .send(())
                    .expect("the publishing thread awaits its release");
                report
                    .send(merge(&repository, &base, actions))
                    .expect("the test awaits the merge");
                checkpoint
                    .await
                    .expect("the waiting checkpoint does not panic")
            })
    });
    let published = publisher
        .join()
        .expect("the publishing thread does not panic");
    let merged = merged.unwrap_or_else(|refusal| {
        panic!("the merge on the runtime thread was refused: {refusal:?}")
    });
    let waited = waited.expect("the waiting view's checkpoint publishes");
    assert_eq!(merged, roots[2], "the merge returned another root than the successor of its base");
    assert_ne!(published, roots[2], "the publishing view published no change");
    assert_eq!(
        (published_root(&played.store.slot), waited.root),
        (merged.clone(), merged),
        "the waiting checkpoint did not end on the merged state after the merge"
    );
}

#[test]
fn a_second_merge_without_a_pause_returns_while_a_woken_task_waits_for_the_owner() {
    let played =
        play("durable-merge-checkpoint-multi-thread-", &[vec![produce("a", "v0")], vec![produce(
            "b", "v1",
        )]]);
    let roots = roots_of(&played);
    let repository = repository_of(&played.store);
    let back = merge_actions(&repository, &roots[2], &roots[1]);
    let forth = merge_actions(&repository, &roots[0], &roots[2]);
    let (current, genesis) = (roots[2].clone(), roots[0].clone());
    let waiting_view = open_view(&played.store.authority);
    let ((first, second), waited) = run_under_the_deadlock_watchdog(move |report| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a multi-thread runtime builds")
            .block_on(async move {
                let (held_sender, held) = mpsc::channel();
                let (waiting_sender, waiting) = mpsc::channel();
                let merging = tokio::spawn(async move {
                    let held_owner =
                        journal_owner_hooks::arm(JournalOwnerHookPoint::AfterCapture, move || {
                            held_sender
                                .send(())
                                .expect("the scenario awaits the held owner");
                            waiting
                                .recv()
                                .expect("the scenario reports the waiting checkpoint");
                        });
                    let first = merge(&repository, &current, back);
                    drop(held_owner);
                    let second = merge(&repository, &genesis, forth);
                    report
                        .send((first, second))
                        .expect("the test awaits the merges");
                });
                held.recv().expect("the first merge holds the owner");
                let (checkpoint, first_wait) =
                    spawn_checkpoint_reporting_its_first_wait(waiting_view);
                first_wait
                    .await
                    .expect("the waiting view's checkpoint waits for the owner");
                waiting_sender
                    .send(())
                    .expect("the first merge awaits the waiting checkpoint");
                merging.await.expect("the merging task does not panic");
                checkpoint
                    .await
                    .expect("the waiting checkpoint does not panic")
            })
    });
    let first = first.unwrap_or_else(|refusal| panic!("the first merge was refused: {refusal:?}"));
    let second =
        second.unwrap_or_else(|refusal| panic!("the second merge was refused: {refusal:?}"));
    let waited = waited.expect("the waiting view's checkpoint publishes");
    assert_eq!(
        (first, second.clone()),
        (roots[1].clone(), roots[2].clone()),
        "the merges returned other roots than the successors of their bases"
    );
    assert_eq!(
        (published_root(&played.store.slot), waited.root),
        (second.clone(), second),
        "the waiting checkpoint did not end on the second merged state after the merges"
    );
}

#[test]
fn the_owner_lock_is_free_after_every_release_and_wakes_every_earlier_waiter() {
    check_owner_lock_schedule(NEW_USER_AFTER_A_RELEASE).unwrap_or_else(|failure| {
        panic!("the schedule of a new user after a release violates MG-10: {failure}")
    });
    let seeded = check_owner_lock_schedule(LATER_WAITER_FIRST)
        .unwrap_or_else(|failure| panic!("the seeded schedule violates MG-10: {failure}"));
    assert!(
        seeded.releases_waking_two_waiters > 0 && seeded.later_waiters_first_after_a_release > 0,
        "the seeded schedule never released with two waiters and polled the later one first: \
         {seeded:?}"
    );
    let generated = Cell::new(LockCoverage::default());
    TestRunner::new_with_rng(
        ProptestConfig {
            cases: LOCK_SCHEDULES,
            failure_persistence: None,
            ..ProptestConfig::default()
        },
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    )
    .run(&prop::collection::vec(0..LOCK_USERS, 1..=LONGEST_LOCK_SCHEDULE), |schedule| {
        let mut total = generated.get();
        total.merge(check_owner_lock_schedule(&schedule)?);
        generated.set(total);
        Ok(())
    })
    .expect("generated schedules satisfy MG-10");
    let generated = generated.get();
    assert!(
        generated.schedules >= LOCK_SCHEDULES &&
            generated.releases_waking_two_waiters > 0 &&
            generated.later_waiters_first_after_a_release > 0,
        "the generated schedules never released with two waiters and polled the later one first: \
         {generated:?}"
    );
    println!("durable owner lock schedules: seeded {seeded:?}, generated {generated:?}");
}
