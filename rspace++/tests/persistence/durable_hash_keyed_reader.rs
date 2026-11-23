use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Debug;
use std::fs;
use std::hash::Hash;
use std::sync::Arc;

use proptest::prelude::*;
use shared::rust::store::key_value_store::KvStoreError;
use tokio::sync::RwLock;

use super::durable_rspace_authority::{
    Profile, Store, fixture, poll_checkpoint_with, publication_limits,
};
use super::owner_cross_base_checkpoint::{Step, Trial, generated_steps};
use crate::rspace::errors::{HistoryError, RootError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_slice, hash_vec};
use crate::rspace::history::durable_history_repository::DurableHistoryRepositoryV1;
use crate::rspace::history::history_reader::{HistoryReader, HistoryReaderBase};
use crate::rspace::history::history_repository::HistoryRepository;
use crate::rspace::history::instances::rspace_history_reader_impl::RSpaceHistoryReaderImpl;
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::merger::event_log_index::EventLogIndex;
use crate::rspace::merger::state_change::StateChange;
use crate::rspace::persistence::durable::{
    DurablePublishedCoreV1, DurableRSpaceAuthorityV1, DurableStateRootV1, DurableViewReaderV1,
    PREIMAGE_FILE_NAME_V1,
};
use crate::rspace::serializers::serializers::{
    decode_continuation, decode_datum, decode_join, encode_continuation_record,
};
use crate::rspace::trace::event::{Consume, Produce};

type Owner = DurableRSpaceAuthorityV1<Profile>;
type PublishedCore = DurablePublishedCoreV1<Profile>;
type Repository = DurableHistoryRepositoryV1<Profile>;
type TypedView = DurableViewReaderV1<Profile>;
type Reader = dyn HistoryReader<Blake2b256Hash, String, String, String, String>;
type BaseReader = dyn HistoryReaderBase<String, String, String, String>;
type ReaderStruct = RSpaceHistoryReaderImpl<String, String, String, String>;
type Continuation = WaitingContinuation<String, String>;
type Scenario = Vec<Vec<Step>>;
type GroupReads = Vec<(&'static [&'static str], Vec<Continuation>)>;
type ReportedRecords = (Vec<Vec<u8>>, Vec<Vec<u8>>);

const CHANNEL_NAMES: [&str; 3] = ["a", "b", "c"];
const ORDERED_GROUPS: [&[&str]; 4] = [&["a"], &["a", "b"], &["b", "a"], &["c", "a", "b"]];
const BUCKETS: [&[&str]; 3] = [&["a"], &["a", "b"], &["a", "b", "c"]];
const FORWARD: &[&str] = &["a", "b"];
const BACKWARD: &[&str] = &["b", "a"];
const THREE_CHANNELS: &[&str] = &["c", "a", "b"];
const GENERATED_SCENARIOS: u32 = 12;
const MAX_BATCHES: usize = 4;
const MAX_STEPS: usize = 6;
const PREIMAGE_KEY_LEN: usize = 32;
const ORDERED_GROUP_COUNT_LEN: usize = 4;
const PREIMAGE_HEADER_LEN: usize = 48;
const PREIMAGE_ENTRY_PREFIX_LEN: usize = 37;
const PREIMAGE_ENTRY_OVERHEAD_LEN: usize = 45;
const CHANNEL_ENTRY_KIND: u8 = 1;
const ORDERED_GROUP_ENTRY_KIND: u8 = 2;
const MOVED: &str = "a continuation moved from (a,b) to (b,a) was not reported as a change";
const UNREGISTERED: &str =
    "every continuation record must name an ordered group registered under its bucket";

fn assert_shareable<T: Clone + Send + Sync + 'static>() {}

fn group_of(names: &[&str]) -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() }

fn key_of(hash: &Blake2b256Hash) -> [u8; PREIMAGE_KEY_LEN] {
    hash.0
        .as_slice()
        .try_into()
        .expect("a channel hash and a bucket key have 32 bytes")
}

fn channel_hash(name: &str) -> Blake2b256Hash { hash(&name.to_owned()) }

fn channel_key(name: &str) -> [u8; PREIMAGE_KEY_LEN] { key_of(&channel_hash(name)) }

fn members_of(names: &[&str]) -> Vec<[u8; PREIMAGE_KEY_LEN]> {
    names.iter().copied().map(channel_key).collect()
}

fn bucket_hash(names: &[&str]) -> Blake2b256Hash { hash_from_slice(&group_of(names)) }

fn ordered_groups_of(bucket: &[&str]) -> Vec<&'static [&'static str]> {
    let mut wanted = bucket.to_vec();
    wanted.sort_unstable();
    ORDERED_GROUPS
        .into_iter()
        .filter(|names| {
            let mut sorted = names.to_vec();
            sorted.sort_unstable();
            sorted == wanted
        })
        .collect()
}

fn typed_view(core: &PublishedCore, root: DurableStateRootV1) -> TypedView {
    let (resolved, handle) = core
        .read_handle(Some(root))
        .expect("a retained state takes a read handle");
    DurableViewReaderV1::new(handle, resolved.roots())
}

fn typed_data(view: &TypedView, name: &str) -> Vec<Datum<String>> {
    view.try_get_data_canonical(&name.to_owned())
        .expect("the typed data read of a retained state succeeds")
}

fn typed_joins(view: &TypedView, name: &str) -> Vec<Vec<String>> {
    view.try_get_joins_canonical(&name.to_owned())
        .expect("the typed join read of a retained state succeeds")
}

fn typed_continuations(view: &TypedView, names: &[&str]) -> Vec<Continuation> {
    view.try_get_continuations_canonical(&group_of(names))
        .expect("the typed continuation read of a retained state succeeds")
}

fn readers_at(
    repository: &Repository,
    root: DurableStateRootV1,
    context: &str,
) -> (Box<Reader>, ReaderStruct) {
    let state_hash: Blake2b256Hash = root.into();
    let boxed = repository
        .get_history_reader(&state_hash)
        .unwrap_or_else(|refusal| {
            panic!("the durable repository opens a history reader at {context}: {refusal:?}")
        });
    let structured = repository
        .get_history_reader_struct(&state_hash)
        .unwrap_or_else(|refusal| {
            panic!("the durable repository opens a history reader struct at {context}: {refusal:?}")
        });
    (boxed, structured)
}

fn split_record(record: &[u8]) -> Option<(Vec<[u8; PREIMAGE_KEY_LEN]>, &[u8])> {
    let (count, rest) = record.split_first_chunk::<ORDERED_GROUP_COUNT_LEN>()?;
    let hashes_len = usize::try_from(u32::from_le_bytes(*count))
        .ok()?
        .checked_mul(PREIMAGE_KEY_LEN)?;
    let (hashes, body) = rest.split_at_checked(hashes_len)?;
    Some((hashes.as_chunks::<PREIMAGE_KEY_LEN>().0.to_vec(), body))
}

fn decoded_by_group(records: &[Vec<u8>], bucket: &[&str], context: &str) -> GroupReads {
    let groups = ordered_groups_of(bucket);
    let members: Vec<Vec<[u8; PREIMAGE_KEY_LEN]>> =
        groups.iter().copied().map(members_of).collect();
    let mut decoded: GroupReads = groups
        .iter()
        .copied()
        .map(|names| (names, Vec::new()))
        .collect();
    for record in records {
        let located = split_record(record).and_then(|(listed, body)| {
            members
                .iter()
                .position(|group| *group == listed)
                .map(|position| (position, body))
        });
        let Some((position, body)) = located else {
            panic!("{UNREGISTERED}: bucket {bucket:?}, record {record:?} ({context})");
        };
        let continuation: Continuation = decode_continuation(body).unwrap_or_else(|error| {
            panic!(
                "a continuation record of the ordered group {:?} decodes ({context}): {error}",
                decoded[position].0
            )
        });
        decoded[position].1.push(continuation);
    }
    decoded
}

fn counted<T: Clone + Eq + Hash>(items: &[T]) -> HashMap<T, usize> {
    let mut counts = HashMap::with_capacity(items.len());
    for item in items {
        *counts.entry(item.clone()).or_insert(0) += 1;
    }
    counts
}

fn difference<T: Clone + Eq + Hash>(from: &[T], removed: &[T]) -> HashMap<T, usize> {
    let mut remaining = counted(from);
    for item in removed {
        match remaining.get_mut(item) {
            Some(count) if *count > 1 => *count -= 1,
            Some(_) => {
                remaining.remove(item);
            }
            None => {}
        }
    }
    remaining
}

fn tally(length: usize) -> u32 { u32::try_from(length).expect("a record count fits u32") }

fn seed_scenarios() -> [Scenario; 2] {
    [
        vec![
            vec![Step::put("a", "v0"), Step::install(FORWARD, "k0"), Step::install(BACKWARD, "k1")],
            vec![
                Step::put("b", "v1"),
                Step::put("a", "v0"),
                Step::install(THREE_CHANNELS, "k0"),
                Step::withdraw(FORWARD, "k0"),
            ],
            vec![
                Step::install(FORWARD, "k0"),
                Step::install(&["a"], "k1"),
                Step::put("c", "v0"),
                Step::take("a", "v0"),
            ],
        ],
        vec![
            vec![Step::put("a", "v0")],
            vec![
                Step::install(BACKWARD, "k0"),
                Step::install(FORWARD, "k1"),
                Step::put("c", "v1"),
                Step::install(THREE_CHANNELS, "k1"),
            ],
            vec![
                Step::withdraw(BACKWARD, "k0"),
                Step::put("b", "v0"),
                Step::withdraw(THREE_CHANNELS, "k1"),
            ],
        ],
    ]
}

fn generated_scenarios() -> impl Strategy<Value = Scenario> {
    prop::collection::vec(prop::collection::vec(generated_steps(), 0..=MAX_STEPS), 1..=MAX_BATCHES)
}

fn generated_runner() -> prop::test_runner::TestRunner {
    prop::test_runner::TestRunner::new(ProptestConfig {
        cases: GENERATED_SCENARIOS,
        failure_persistence: None,
        ..ProptestConfig::default()
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct ReadCoverage {
    scenarios: u32,
    states_checked: u32,
    states_holding_both_orders: u32,
    states_holding_three_channel_groups: u32,
    data_records: u32,
    join_records: u32,
    continuation_records: u32,
}

impl ReadCoverage {
    fn merge(&mut self, other: Self) {
        let Self {
            scenarios,
            states_checked,
            states_holding_both_orders,
            states_holding_three_channel_groups,
            data_records,
            join_records,
            continuation_records,
        } = other;
        self.scenarios += scenarios;
        self.states_checked += states_checked;
        self.states_holding_both_orders += states_holding_both_orders;
        self.states_holding_three_channel_groups += states_holding_three_channel_groups;
        self.data_records += data_records;
        self.join_records += join_records;
        self.continuation_records += continuation_records;
    }

    fn assert_complete(&self) {
        let Self {
            scenarios,
            states_checked,
            states_holding_both_orders,
            states_holding_three_channel_groups,
            data_records,
            join_records,
            continuation_records,
        } = *self;
        assert!(
            [
                scenarios,
                states_checked,
                states_holding_both_orders,
                states_holding_three_channel_groups,
                data_records,
                join_records,
                continuation_records,
            ]
            .into_iter()
            .all(|count| count > 0),
            "MG-01 must read states that hold a group in both orders and a group of three \
             channels, and must decode data, join and continuation records: {self:?}"
        );
    }
}

fn check_reader(
    reader: &Reader,
    typed: &TypedView,
    state_hash: &Blake2b256Hash,
    context: &str,
    coverage: &mut ReadCoverage,
) {
    let base: Box<BaseReader> = reader.base();
    assert_eq!(
        &reader.root(),
        state_hash,
        "a reader reports the state it is pinned to ({context})"
    );
    for name in CHANNEL_NAMES {
        let channel = name.to_owned();
        let key = channel_hash(name);
        let data = typed_data(typed, name);
        let joins = typed_joins(typed, name);
        let data_records = reader.get_data_proj_binary(&key).unwrap_or_else(|failure| {
            panic!("the data records of channel {name} are read ({context}): {failure:?}")
        });
        let decoded_data: Vec<Datum<String>> = data_records
            .iter()
            .map(|record| {
                decode_datum(record).unwrap_or_else(|error| {
                    panic!("a data record of channel {name} decodes ({context}): {error}")
                })
            })
            .collect();
        assert_eq!(
            (
                decoded_data,
                reader.get_data_proj(&key),
                reader.get_data(&key),
                reader.get_data_proj_generic(&channel),
                base.get_data_canonical(&channel),
            ),
            (data.clone(), Ok(data.clone()), Ok(data.clone()), data.clone(), data.clone()),
            "the data records of channel {name} decode to the typed read of the view, and every \
             data read of the reader equals it ({context})"
        );
        let join_records = reader
            .get_joins_proj_binary(&key)
            .unwrap_or_else(|failure| {
                panic!("the join records of channel {name} are read ({context}): {failure:?}")
            });
        let decoded_joins: Vec<Vec<String>> = join_records
            .iter()
            .map(|record| {
                decode_join(record).unwrap_or_else(|error| {
                    panic!("a join record of channel {name} decodes ({context}): {error}")
                })
            })
            .collect();
        let merger_join_records: Vec<Vec<u8>> = joins
            .iter()
            .map(|join| bincode::serialize(join).expect("the merger serializes a join"))
            .collect();
        assert_eq!(
            (
                decoded_joins,
                join_records,
                reader.get_joins_proj(&key),
                reader.get_joins(&key),
                reader.get_joins_proj_generic(&channel),
                base.get_joins_canonical(&channel),
            ),
            (
                joins.clone(),
                merger_join_records,
                Ok(joins.clone()),
                Ok(joins.clone()),
                joins.clone(),
                joins.clone(),
            ),
            "the join records of channel {name} decode to the typed read of the view and are the \
             bytes the merger builds for each join, and every join read of the reader equals the \
             typed read ({context})"
        );
        coverage.data_records += tally(data.len());
        coverage.join_records += tally(joins.len());
    }
    for bucket in BUCKETS {
        let key = bucket_hash(bucket);
        let records = reader
            .get_continuations_proj_binary(&key)
            .unwrap_or_else(|failure| {
                panic!(
                    "the continuation records of bucket {bucket:?} are read ({context}): \
                     {failure:?}"
                )
            });
        let mut union = Vec::with_capacity(records.len());
        for (names, continuations) in decoded_by_group(&records, bucket, context) {
            let expected = typed_continuations(typed, names);
            let channels = group_of(names);
            assert_eq!(
                (
                    continuations,
                    reader.get_continuations_proj_generic(&channels),
                    base.get_continuations_canonical(&channels),
                ),
                (expected.clone(), expected.clone(), expected.clone()),
                "the records of the ordered group {names:?} decode to its typed read, and its \
                 generic and base reads equal it ({context})"
            );
            union.extend(expected);
        }
        let projected = reader
            .get_continuations_proj(&key)
            .unwrap_or_else(|failure| {
                panic!("the continuations of bucket {bucket:?} are read ({context}): {failure:?}")
            });
        assert_eq!(
            counted(&projected),
            counted(&union),
            "the continuation read of bucket {bucket:?} is the multiset union of the typed reads \
             of its ordered groups ({context})"
        );
        coverage.continuation_records += tally(records.len());
    }
}

fn check_state(
    core: &PublishedCore,
    repository: &Repository,
    root: DurableStateRootV1,
    context: &str,
    coverage: &mut ReadCoverage,
) {
    let typed = typed_view(core, root);
    let state_hash: Blake2b256Hash = root.into();
    let (boxed, structured) = readers_at(repository, root, context);
    check_reader(
        boxed.as_ref(),
        &typed,
        &state_hash,
        &format!("get_history_reader at {context}"),
        coverage,
    );
    check_reader(
        &structured,
        &typed,
        &state_hash,
        &format!("get_history_reader_struct at {context}"),
        coverage,
    );
    coverage.states_checked += 1;
    coverage.states_holding_both_orders += u32::from(
        !typed_continuations(&typed, FORWARD).is_empty() &&
            !typed_continuations(&typed, BACKWARD).is_empty(),
    );
    coverage.states_holding_three_channel_groups +=
        u32::from(!typed_continuations(&typed, THREE_CHANNELS).is_empty());
}

fn read_scenario(batches: &[Vec<Step>]) -> ReadCoverage {
    let mut trial = Trial::open();
    let core = trial.owner.published_core();
    let repository =
        Repository::new(core.clone()).expect("a repository view at the owner's current state");
    let mut coverage = ReadCoverage {
        scenarios: 1,
        ..ReadCoverage::default()
    };
    for batch in batches {
        trial.publish(batch);
        for (position, (root, _)) in trial.states.iter().enumerate() {
            check_state(
                &core,
                &repository,
                *root,
                &format!("retained state {position}"),
                &mut coverage,
            );
        }
    }
    coverage
}

#[test]
fn hash_keyed_reads_equal_the_typed_reads_of_the_view() {
    assert_shareable::<ReaderStruct>();
    let mut seeded = ReadCoverage::default();
    for scenario in seed_scenarios() {
        seeded.merge(read_scenario(&scenario));
    }
    seeded.assert_complete();
    let generated = Cell::new(ReadCoverage::default());
    generated_runner()
        .run(&generated_scenarios(), |scenario| {
            let mut total = generated.get();
            total.merge(read_scenario(&scenario));
            generated.set(total);
            Ok(())
        })
        .expect("generated scenarios satisfy MG-01");
    assert!(
        generated.get().scenarios >= GENERATED_SCENARIOS,
        "every generated scenario must run to its end"
    );
    let mut merged = seeded;
    merged.merge(generated.get());
    println!("durable hash-keyed reader MG-01 coverage: {merged:?}");
}

#[derive(Clone, Copy, Debug, Default)]
struct ChangeCoverage {
    scenarios: u32,
    state_pairs: u32,
    datum_changes: u32,
    continuation_changes: u32,
    pairs_changing_both_orders: u32,
    joins_reported: u32,
}

impl ChangeCoverage {
    fn merge(&mut self, other: Self) {
        let Self {
            scenarios,
            state_pairs,
            datum_changes,
            continuation_changes,
            pairs_changing_both_orders,
            joins_reported,
        } = other;
        self.scenarios += scenarios;
        self.state_pairs += state_pairs;
        self.datum_changes += datum_changes;
        self.continuation_changes += continuation_changes;
        self.pairs_changing_both_orders += pairs_changing_both_orders;
        self.joins_reported += joins_reported;
    }

    fn assert_complete(&self) {
        let Self {
            scenarios,
            state_pairs,
            datum_changes,
            continuation_changes,
            pairs_changing_both_orders,
            joins_reported,
        } = *self;
        assert!(
            [
                scenarios,
                state_pairs,
                datum_changes,
                continuation_changes,
                pairs_changing_both_orders,
                joins_reported,
            ]
            .into_iter()
            .all(|count| count > 0),
            "MG-02 must compare pairs of states that change data, continuations in both orders of \
             one channel set, and joins: {self:?}"
        );
    }
}

fn affecting_every_channel_and_group() -> EventLogIndex {
    let mut index = EventLogIndex::empty();
    let event = "event".to_owned();
    for name in CHANNEL_NAMES {
        index
            .produces_linear
            .0
            .insert(Produce::create(&name.to_owned(), &event, false));
    }
    for names in ORDERED_GROUPS {
        let channels = group_of(names);
        let patterns = vec![event.clone(); channels.len()];
        index
            .consumes_linear_and_peeks
            .0
            .insert(Consume::create(&channels, &patterns, &event, false));
    }
    index
}

fn state_change(
    repository: &Repository,
    pre: DurableStateRootV1,
    post: DurableStateRootV1,
    index: &EventLogIndex,
    context: &str,
) -> StateChange {
    let reader = |root: DurableStateRootV1| {
        repository
            .get_history_reader_struct(&root.into())
            .unwrap_or_else(|refusal| {
                panic!(
                    "the durable repository opens a history reader struct ({context}): {refusal:?}"
                )
            })
    };
    StateChange::new(reader(pre), reader(post), index).unwrap_or_else(|failure| {
        panic!("StateChange::new over durable readers succeeds ({context}): {failure:?}")
    })
}

fn reported_data_change(change: &StateChange, name: &str) -> ReportedRecords {
    match change.datums_changes.get(&channel_hash(name)) {
        Some(entry) => (entry.added.clone(), entry.removed.clone()),
        None => (Vec::new(), Vec::new()),
    }
}

fn reported_continuation_change(change: &StateChange, bucket: &[&str]) -> ReportedRecords {
    match change.cont_changes.get(&hash_vec(&group_of(bucket))) {
        Some(entry) => (entry.added.clone(), entry.removed.clone()),
        None => (Vec::new(), Vec::new()),
    }
}

fn decoded_data(records: &[Vec<u8>], name: &str, context: &str) -> Vec<Datum<String>> {
    records
        .iter()
        .map(|record| {
            decode_datum(record).unwrap_or_else(|error| {
                panic!("a reported data record of channel {name} decodes ({context}): {error}")
            })
        })
        .collect()
}

fn check_joins(
    change: &StateChange,
    before: &TypedView,
    after: &TypedView,
    context: &str,
    coverage: &mut ChangeCoverage,
) {
    for entry in change.consume_channels_to_join_serialized_map.iter() {
        let join: Vec<String> = decode_join(entry.value())
            .unwrap_or_else(|error| panic!("a reported join decodes ({context}): {error}"));
        let held = join.iter().any(|member| {
            typed_joins(before, member).contains(&join) ||
                typed_joins(after, member).contains(&join)
        });
        assert_eq!(
            (
                hash_vec(&join),
                bincode::serialize(&join).expect("the merger serializes a join"),
                held,
            ),
            (entry.key().clone(), entry.value().clone(), true),
            "a reported join names the channels of its consume, is the bytes the merger builds \
             for it and is a join of one of the two states ({context})"
        );
        coverage.joins_reported += 1;
    }
}

fn check_change(
    core: &PublishedCore,
    repository: &Repository,
    pre: DurableStateRootV1,
    post: DurableStateRootV1,
    index: &EventLogIndex,
    context: &str,
    coverage: &mut ChangeCoverage,
) {
    let change = state_change(repository, pre, post, index, context);
    let (before, after) = (typed_view(core, pre), typed_view(core, post));
    for name in CHANNEL_NAMES {
        let (added, removed) = reported_data_change(&change, name);
        let (old, new) = (typed_data(&before, name), typed_data(&after, name));
        assert_eq!(
            (
                counted(&decoded_data(&added, name, context)),
                counted(&decoded_data(&removed, name, context)),
            ),
            (difference(&new, &old), difference(&old, &new)),
            "the data change of channel {name} equals the typed difference of the two states \
             ({context})"
        );
        coverage.datum_changes += u32::from(!added.is_empty() || !removed.is_empty());
    }
    for bucket in BUCKETS {
        let (added_records, removed_records) = reported_continuation_change(&change, bucket);
        let added = decoded_by_group(&added_records, bucket, context);
        let removed = decoded_by_group(&removed_records, bucket, context);
        let mut orders_changed = 0;
        for ((names, group_added), (_, group_removed)) in added.into_iter().zip(removed) {
            let (old, new) =
                (typed_continuations(&before, names), typed_continuations(&after, names));
            let expected = (difference(&new, &old), difference(&old, &new));
            orders_changed += usize::from(!expected.0.is_empty() || !expected.1.is_empty());
            assert_eq!(
                (counted(&group_added), counted(&group_removed)),
                expected,
                "the continuation change of the ordered group {names:?} equals the typed \
                 difference of the two states ({context})"
            );
        }
        coverage.continuation_changes +=
            u32::from(!added_records.is_empty() || !removed_records.is_empty());
        coverage.pairs_changing_both_orders += u32::from(bucket == FORWARD && orders_changed == 2);
    }
    check_joins(&change, &before, &after, context, coverage);
}

fn change_scenario(batches: &[Vec<Step>]) -> ChangeCoverage {
    let mut trial = Trial::open();
    let core = trial.owner.published_core();
    let repository =
        Repository::new(core.clone()).expect("a repository view at the owner's current state");
    for batch in batches {
        trial.publish(batch);
    }
    let index = affecting_every_channel_and_group();
    let mut coverage = ChangeCoverage {
        scenarios: 1,
        ..ChangeCoverage::default()
    };
    for (pre_position, (pre, _)) in trial.states.iter().enumerate() {
        for (post_position, (post, _)) in trial
            .states
            .iter()
            .enumerate()
            .filter(|(post_position, _)| *post_position != pre_position)
        {
            check_change(
                &core,
                &repository,
                *pre,
                *post,
                &index,
                &format!("from retained state {pre_position} to retained state {post_position}"),
                &mut coverage,
            );
            coverage.state_pairs += 1;
        }
    }
    coverage
}

fn symmetric_continuation(names: &[&str]) -> Continuation {
    let channels = group_of(names);
    let patterns = vec!["pattern".to_owned(); channels.len()];
    WaitingContinuation::create(&channels, &patterns, &"moved".to_owned(), false, BTreeSet::new())
}

fn install_symmetric(hot: &Store, names: &[&str]) {
    let channels = group_of(names);
    assert_eq!(
        hot.put_continuation(&channels, symmetric_continuation(names)),
        Some(true),
        "the hot store takes the continuation to move"
    );
    for member in channels.iter().collect::<BTreeSet<_>>() {
        hot.put_join(member, &channels)
            .expect("the hot store takes the join");
    }
}

fn withdraw_symmetric(hot: &Store, names: &[&str]) {
    let channels = group_of(names);
    hot.remove_continuation(&channels, 0)
        .expect("withdraw the continuation to move");
    for member in channels.iter().collect::<BTreeSet<_>>() {
        hot.remove_join(member, &channels)
            .expect("drop the join of the withdrawn continuation");
    }
}

fn publish(owner: &mut Owner, gate: &Arc<RwLock<()>>, hot: &Store) -> DurableStateRootV1 {
    let state = poll_checkpoint_with(owner, gate, hot, publication_limits())
        .expect("the owner publishes the batch");
    DurableStateRootV1::of_manifest(state.manifest())
}

fn check_seeded_move() {
    let (_scratch, hot, gate, mut owner) = fixture();
    let moved = symmetric_continuation(FORWARD);
    assert_eq!(
        (encode_continuation_record(&moved), &moved),
        (
            encode_continuation_record(&symmetric_continuation(BACKWARD)),
            &symmetric_continuation(BACKWARD)
        ),
        "the continuation to move has one value and one record in (a,b) and in (b,a), so that \
         only the ordered list of a record tells the two groups apart"
    );
    install_symmetric(&hot, FORWARD);
    let pre = publish(&mut owner, &gate, &hot);
    withdraw_symmetric(&hot, FORWARD);
    install_symmetric(&hot, BACKWARD);
    let post = publish(&mut owner, &gate, &hot);
    let core = owner.published_core();
    let (before, after) = (typed_view(&core, pre), typed_view(&core, post));
    assert_eq!(
        [
            typed_continuations(&before, FORWARD),
            typed_continuations(&before, BACKWARD),
            typed_continuations(&after, FORWARD),
            typed_continuations(&after, BACKWARD),
        ],
        [vec![moved.clone()], Vec::new(), Vec::new(), vec![moved.clone()]],
        "the seeded states hold the continuation in (a,b) and then in (b,a)"
    );
    let repository = Repository::new(core).expect("a repository view at the owner's current state");
    let context = "the seeded move";
    let change =
        state_change(&repository, pre, post, &affecting_every_channel_and_group(), context);
    let (added, removed) = reported_continuation_change(&change, FORWARD);
    let continuations_of = |reads: GroupReads| -> Vec<Vec<Continuation>> {
        reads
            .into_iter()
            .map(|(_, continuations)| continuations)
            .collect()
    };
    assert_eq!(
        (
            continuations_of(decoded_by_group(&added, FORWARD, context)),
            continuations_of(decoded_by_group(&removed, FORWARD, context)),
        ),
        (vec![Vec::new(), vec![moved.clone()]], vec![vec![moved], Vec::new()]),
        "{MOVED}"
    );
}

#[test]
fn state_changes_from_durable_readers_equal_the_typed_difference() {
    check_seeded_move();
    let mut seeded = ChangeCoverage::default();
    for scenario in seed_scenarios() {
        seeded.merge(change_scenario(&scenario));
    }
    seeded.assert_complete();
    let generated = Cell::new(ChangeCoverage::default());
    generated_runner()
        .run(&generated_scenarios(), |scenario| {
            let mut total = generated.get();
            total.merge(change_scenario(&scenario));
            generated.set(total);
            Ok(())
        })
        .expect("generated scenarios satisfy MG-02");
    assert!(
        generated.get().scenarios >= GENERATED_SCENARIOS,
        "every generated scenario must run to its end"
    );
    let mut merged = seeded;
    merged.merge(generated.get());
    println!("durable hash-keyed reader MG-02 coverage: {merged:?}");
}

fn debug_text<T: Debug>(value: T) -> String { format!("{value:?}") }

fn refused_as_damaged<T>(read: &Result<T, HistoryError>) -> bool {
    matches!(
        read,
        Err(HistoryError::KvStoreError(KvStoreError::IoError(text))) if text.contains("DamagedEntry")
    )
}

fn entry_value_offset(file: &[u8], kind: u8, key: &[u8; PREIMAGE_KEY_LEN]) -> usize {
    let mut offset = PREIMAGE_HEADER_LEN;
    let mut matching = Vec::with_capacity(1);
    while let Some(prefix) = file.get(offset..offset + PREIMAGE_ENTRY_PREFIX_LEN) {
        let (entry_kind, rest) = prefix
            .split_first()
            .expect("an entry prefix starts with its kind");
        let (entry_key, length) = rest.split_at(PREIMAGE_KEY_LEN);
        let value_len = u32::from_le_bytes(
            length
                .try_into()
                .expect("an entry prefix ends with a four-byte value length"),
        );
        if *entry_kind == kind && entry_key == key.as_slice() {
            matching.push(offset + PREIMAGE_ENTRY_PREFIX_LEN);
        }
        offset += PREIMAGE_ENTRY_OVERHEAD_LEN +
            usize::try_from(value_len).expect("a value length fits usize");
    }
    assert_eq!(
        (offset, matching.len()),
        (file.len(), 1),
        "preimage.v1 parses to its end and holds exactly one entry of kind {kind} under the key"
    );
    matching[0]
}

fn with_flipped_bit(pristine: &[u8], position: usize) -> Vec<u8> {
    let mut damaged = pristine.to_vec();
    damaged[position] ^= 0x01;
    damaged
}

#[test]
fn an_unknown_hash_reads_as_empty_and_a_damaged_index_entry_is_an_error() {
    let mut trial = Trial::open();
    let root =
        trial.publish(&[Step::put("a", "v0"), Step::put("b", "v1"), Step::install(FORWARD, "k0")]);
    let core = trial.owner.published_core();
    let repository =
        Repository::new(core.clone()).expect("a repository view at the owner's current state");
    let (boxed, structured) = readers_at(&repository, root, "the published state");
    let readers: [(&str, &Reader); 2] =
        [("get_history_reader", boxed.as_ref()), ("get_history_reader_struct", &structured)];
    let typed = typed_view(&core, root);
    let (a_key, b_key, forward_bucket) =
        (channel_hash("a"), channel_hash("b"), bucket_hash(FORWARD));
    assert!(
        !typed_data(&typed, "a").is_empty() &&
            !typed_data(&typed, "b").is_empty() &&
            !typed_joins(&typed, "a").is_empty() &&
            !typed_continuations(&typed, FORWARD).is_empty(),
        "the published state holds data on a and b and a continuation in (a,b)"
    );

    let unknown_channel = channel_hash("z");
    let unknown_bucket = bucket_hash(&["a", "c"]);
    assert_eq!(
        (
            core.channel_preimage(&key_of(&unknown_channel))
                .map_err(debug_text),
            core.ordered_group_preimages(&key_of(&unknown_bucket))
                .map_err(debug_text),
            core.ordered_group_preimages(&channel_key("a"))
                .map_err(debug_text),
            core.channel_preimage(&key_of(&forward_bucket))
                .map_err(debug_text),
        ),
        (Ok(None), Ok(Vec::new()), Ok(Vec::new()), Ok(None)),
        "the preimage index holds neither the channel z nor the bucket {{a,c}}, and it holds a \
         channel hash only as a channel and a bucket key only as a bucket"
    );
    let unknown_keys = [
        ("the channel z", unknown_channel),
        ("the bucket {a,c}", unknown_bucket),
        ("a 31-byte key", Blake2b256Hash::from_bytes(vec![0x5A; PREIMAGE_KEY_LEN - 1])),
        ("a 33-byte key", Blake2b256Hash::from_bytes(vec![0x5A; PREIMAGE_KEY_LEN + 1])),
    ];
    for (label, reader) in readers {
        for (unknown, key) in &unknown_keys {
            assert_eq!(
                (
                    reader.get_data_proj(key),
                    reader.get_data_proj_binary(key),
                    reader.get_continuations_proj(key),
                    reader.get_continuations_proj_binary(key),
                    reader.get_joins_proj(key),
                    reader.get_joins_proj_binary(key),
                ),
                (
                    Ok(Vec::new()),
                    Ok(Vec::new()),
                    Ok(Vec::new()),
                    Ok(Vec::new()),
                    Ok(Vec::new()),
                    Ok(Vec::new())
                ),
                "a hash that the preimage index does not hold reads as an empty list through \
                 {label}: {unknown}"
            );
        }
        assert_eq!(
            (
                reader.get_continuations_proj(&a_key),
                reader.get_data_proj(&forward_bucket),
                reader.get_joins_proj(&forward_bucket),
            ),
            (Ok(Vec::new()), Ok(Vec::new()), Ok(Vec::new())),
            "a channel hash read as a bucket key and a bucket key read as a channel hash read as \
             empty lists through {label}"
        );
        assert_eq!(
            (reader.get_data_proj(&a_key), reader.get_continuations_proj(&forward_bucket)),
            (Ok(typed_data(&typed, "a")), Ok(typed_continuations(&typed, FORWARD))),
            "the hashes that the index holds read the typed reads of the state through {label}"
        );
    }

    let unretained_root = hash(&"no retained state".to_owned());
    let malformed_root = Blake2b256Hash::from_bytes(vec![0x5A; PREIMAGE_KEY_LEN - 1]);
    assert!(
        matches!(
            (
                repository.reset_view(&unretained_root).err(),
                repository.reset_view(&malformed_root).err()
            ),
            (
                Some(HistoryError::RootError(RootError::UnknownRootError(_))),
                Some(HistoryError::RootError(RootError::InvalidRootHash(_))),
            )
        ),
        "reset_view refuses a root that the store does not retain and a root of 31 bytes"
    );
    for (label, state_hash) in [
        ("a root that the store does not retain", &unretained_root),
        ("a root of 31 bytes", &malformed_root),
    ] {
        assert_eq!(
            (
                repository.get_history_reader(state_hash).err(),
                repository.get_history_reader_struct(state_hash).err(),
            ),
            (repository.reset_view(state_hash).err(), repository.reset_view(state_hash).err()),
            "a reader at {label} is refused as reset_view refuses that root"
        );
    }

    let preimage_file = trial.path().join(PREIMAGE_FILE_NAME_V1);
    let pristine = fs::read(&preimage_file).expect("read preimage.v1");
    let channel_value = entry_value_offset(&pristine, CHANNEL_ENTRY_KIND, &channel_key("a"));
    let group_value =
        entry_value_offset(&pristine, ORDERED_GROUP_ENTRY_KIND, &key_of(&forward_bucket));

    fs::write(&preimage_file, with_flipped_bit(&pristine, channel_value))
        .expect("damage the entry of channel a");
    for (label, reader) in readers {
        assert_eq!(
            [
                refused_as_damaged(&reader.get_data_proj(&a_key)),
                refused_as_damaged(&reader.get_data_proj_binary(&a_key)),
                refused_as_damaged(&reader.get_joins_proj(&a_key)),
                refused_as_damaged(&reader.get_joins_proj_binary(&a_key)),
                refused_as_damaged(&reader.get_continuations_proj(&forward_bucket)),
                refused_as_damaged(&reader.get_continuations_proj_binary(&forward_bucket)),
            ],
            [true; 6],
            "every read that resolves the damaged entry of channel a must be refused with the \
             index's damage through {label}: data {:?}, continuations {:?}",
            reader.get_data_proj(&a_key),
            reader.get_continuations_proj(&forward_bucket)
        );
        assert_eq!(
            reader.get_data_proj(&b_key),
            Ok(typed_data(&typed, "b")),
            "a read that does not resolve the damaged entry is served through {label}"
        );
    }

    fs::write(&preimage_file, with_flipped_bit(&pristine, group_value))
        .expect("restore the entry of channel a and damage the entry of the ordered group (a,b)");
    for (label, reader) in readers {
        assert_eq!(
            [
                refused_as_damaged(&reader.get_continuations_proj(&forward_bucket)),
                refused_as_damaged(&reader.get_continuations_proj_binary(&forward_bucket)),
            ],
            [true; 2],
            "every read of the bucket whose ordered group entry is damaged must be refused with \
             the index's damage through {label}: {:?}",
            reader.get_continuations_proj(&forward_bucket)
        );
        assert_eq!(
            (reader.get_data_proj(&a_key), reader.get_joins_proj(&a_key)),
            (Ok(typed_data(&typed, "a")), Ok(typed_joins(&typed, "a"))),
            "the reads of channel a do not resolve the damaged group entry and are served through \
             {label}"
        );
    }

    fs::write(&preimage_file, &pristine).expect("restore the entry of the ordered group (a,b)");
    assert_eq!(
        fs::read(&preimage_file).expect("read preimage.v1"),
        pristine,
        "preimage.v1 holds its pristine bytes again"
    );
    for (label, reader) in readers {
        assert_eq!(
            (
                reader.get_data_proj(&a_key),
                reader.get_joins_proj(&a_key),
                reader.get_continuations_proj(&forward_bucket),
                reader
                    .get_continuations_proj_binary(&forward_bucket)
                    .map(|records| records.len()),
            ),
            (
                Ok(typed_data(&typed, "a")),
                Ok(typed_joins(&typed, "a")),
                Ok(typed_continuations(&typed, FORWARD)),
                Ok(typed_continuations(&typed, FORWARD).len()),
            ),
            "once the entries are restored, every read equals the typed read again through {label}"
        );
    }
}
