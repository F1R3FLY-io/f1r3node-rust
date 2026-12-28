// See rspace/src/main/scala/coop/rchain/rspace/merger/EventLogIndex.scala

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use shared::rust::hashable_set::HashableSet;

use super::merging_logic::{NumberChannelsDiff, combine_mergeable_value, produces_created};
use crate::rspace::errors::HistoryError;
use crate::rspace::trace::event::{Consume, Event, IOEvent, Produce};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EventLogIndex {
    pub produces_linear: HashableSet<Produce>,
    pub produces_persistent: HashableSet<Produce>,
    pub produces_consumed: HashableSet<Produce>,
    pub produces_peeked: HashableSet<Produce>,
    pub produces_copied_by_peek: HashableSet<Produce>,
    pub produces_touching_base_joins: HashableSet<Produce>,
    pub consumes_linear_and_peeks: HashableSet<Consume>,
    pub consumes_persistent: HashableSet<Consume>,
    pub consumes_produced: HashableSet<Consume>,
    pub produces_mergeable: HashableSet<Produce>,
    pub consumes_mergeable: HashableSet<Consume>,
    pub number_channels_data: NumberChannelsDiff,
}

// Ordering for deterministic processing in merge operations.
// Compares by numberChannelsData entries (key and value) in sorted key order,
// with fallback to produce/consume counts to distinguish structurally different
// indices. This replaces a previous derived Ord that was susceptible to
// non-deterministic HashSet iteration order, where two different EventLogIndex
// instances with different numberChannelsData could compare inconsistently.
impl PartialOrd for EventLogIndex {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) }
}

impl Ord for EventLogIndex {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // numberChannelsData is BTreeMap<Blake2b256Hash, i64>, already sorted by key
        let a_entries: Vec<_> = self.number_channels_data.iter().collect();
        let b_entries: Vec<_> = other.number_channels_data.iter().collect();

        let len_cmp = a_entries.len().cmp(&b_entries.len());
        if len_cmp != std::cmp::Ordering::Equal {
            return len_cmp;
        }

        // Compare entries lexicographically: first by key (Blake2b256Hash), then by
        // value (i64)
        for ((ak, av), (bk, bv)) in a_entries.iter().zip(b_entries.iter()) {
            let key_cmp = ak.cmp(bk);
            if key_cmp != std::cmp::Ordering::Equal {
                return key_cmp;
            }
            let val_cmp = av.cmp(bv);
            if val_cmp != std::cmp::Ordering::Equal {
                return val_cmp;
            }
        }

        // If numberChannelsData are identical, distinguish by event counts
        let a_prod = self.produces_linear.0.len() +
            self.produces_persistent.0.len() +
            self.produces_consumed.0.len();
        let b_prod = other.produces_linear.0.len() +
            other.produces_persistent.0.len() +
            other.produces_consumed.0.len();
        let prod_cmp = a_prod.cmp(&b_prod);
        if prod_cmp != std::cmp::Ordering::Equal {
            return prod_cmp;
        }

        let a_cons = self.consumes_linear_and_peeks.0.len() +
            self.consumes_persistent.0.len() +
            self.consumes_produced.0.len();
        let b_cons = other.consumes_linear_and_peeks.0.len() +
            other.consumes_persistent.0.len() +
            other.consumes_produced.0.len();
        a_cons.cmp(&b_cons)
    }
}

impl EventLogIndex {
    pub fn new(
        event_log: Vec<Event>,
        produce_exists_in_pre_state: impl Fn(&Produce) -> bool,
        produce_touch_pre_state_join: impl Fn(&Produce) -> bool,
        mergeable_chs: NumberChannelsDiff,
    ) -> Self {
        tracing::debug!(
            target: "f1r3fly.merge.step",
            step = "new.ENTER",
            n_events = event_log.len(),
            mergeable_chs = mergeable_chs.len(),
        );

        // Use Arc<Mutex<>> for thread-safe collections that will be updated in parallel
        let produces_linear = Arc::new(Mutex::new(HashSet::new()));
        let produces_persistent = Arc::new(Mutex::new(HashSet::new()));
        let produces_consumed = Arc::new(Mutex::new(HashSet::new()));
        let produces_peeked = Arc::new(Mutex::new(HashSet::new()));
        let produces_copied_by_peek = Arc::new(Mutex::new(HashSet::new()));
        let produces_touching_base_joins = Arc::new(Mutex::new(HashSet::new()));
        let consumes_linear_and_peeks = Arc::new(Mutex::new(HashSet::new()));
        let consumes_persistent = Arc::new(Mutex::new(HashSet::new()));
        let consumes_produced = Arc::new(Mutex::new(HashSet::new()));

        // Pre-process events to collect all produces and consumes
        // This allows us to clone each event at most once
        let mut all_produces: Vec<(Produce, bool, bool)> = Vec::new(); // (produce, exists_in_pre_state, touches_join)
        let mut all_consumes: Vec<Consume> = Vec::new();
        let mut all_comms: Vec<(Consume, Vec<Produce>, bool)> = Vec::new(); // (consume, produces, has_peeks)

        // First, gather all events to avoid locking overhead in the parallel section
        for event in &event_log {
            match event {
                Event::IoEvent(IOEvent::Produce(p)) => {
                    let exists = produce_exists_in_pre_state(p);
                    let touches_join = produce_touch_pre_state_join(p);
                    all_produces.push((p.clone(), exists, touches_join));
                }
                Event::IoEvent(IOEvent::Consume(c)) => {
                    all_consumes.push(c.clone());
                }
                Event::Comm(comm) => {
                    let has_peeks = !comm.peeks.is_empty();
                    all_comms.push((comm.consume.clone(), comm.produces.clone(), has_peeks));
                }
            }
        }

        if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
            let produces_exist_in_pre_state =
                all_produces.iter().filter(|(_, exists, _)| *exists).count();
            let produces_touching_joins = all_produces
                .iter()
                .filter(|(_, _, touches)| *touches)
                .count();
            let comms_with_peeks = all_comms.iter().filter(|(_, _, peeks)| *peeks).count();
            tracing::debug!(
                target: "f1r3fly.merge.step",
                step = "new.CLASSIFY",
                n_produces = all_produces.len(),
                n_consumes = all_consumes.len(),
                n_comms = all_comms.len(),
                produces_exist_in_pre_state,
                produces_touching_joins,
                comms_with_peeks,
            );
        }

        // Process the collected events in parallel
        // Produces
        all_produces
            .par_iter()
            .for_each(|(p, exists, touches_join)| {
                if *exists {
                    if let Ok(mut set) = produces_copied_by_peek.lock() {
                        set.insert(p.clone());
                    }
                }

                if *touches_join {
                    if let Ok(mut set) = produces_touching_base_joins.lock() {
                        set.insert(p.clone());
                    }
                }

                if let Ok(mut set) = if p.persistent {
                    produces_persistent.lock()
                } else {
                    produces_linear.lock()
                } {
                    set.insert(p.clone());
                }
            });

        // Consumes
        all_consumes.par_iter().for_each(|c| {
            if let Ok(mut set) = if c.persistent {
                consumes_persistent.lock()
            } else {
                consumes_linear_and_peeks.lock()
            } {
                set.insert(c.clone());
            }
        });

        // COMM events
        all_comms
            .par_iter()
            .for_each(|(consume, produces, has_peeks)| {
                if let Ok(mut set) = consumes_produced.lock() {
                    set.insert(consume.clone());
                }

                let target_set = if *has_peeks {
                    &produces_peeked
                } else {
                    &produces_consumed
                };

                for p in produces {
                    if let Ok(mut set) = target_set.lock() {
                        set.insert(p.clone());
                    }
                }
            });

        // Helper function to safely unwrap Arc<Mutex<HashSet<T>>> with minimal cloning
        fn unwrap_arc_mutex<T>(arc_mutex: Arc<Mutex<HashSet<T>>>) -> HashableSet<T>
        where T: Eq + std::hash::Hash + Clone {
            // Try to get exclusive ownership of the Arc
            match Arc::try_unwrap(arc_mutex) {
                // Success case: we have exclusive ownership, just unwrap the mutex
                Ok(mutex) => HashableSet(mutex.into_inner().unwrap_or_default()),

                // Can't get exclusive ownership - we need to construct a new set
                // with minimal cloning by draining items instead of cloning the whole set
                Err(arc) => {
                    let mut result = HashSet::new();
                    if let Ok(guard) = arc.lock() {
                        // Insert each item individually - still requires cloning elements
                        // but avoids cloning the entire collection structure
                        for item in guard.iter() {
                            result.insert(item.clone());
                        }
                    }
                    HashableSet(result)
                }
            }
        }

        // Unwrap the Arc<Mutex<>> to get the final collections
        let produces_linear = unwrap_arc_mutex(produces_linear);
        let produces_persistent = unwrap_arc_mutex(produces_persistent);
        let produces_consumed = unwrap_arc_mutex(produces_consumed);
        let produces_peeked = unwrap_arc_mutex(produces_peeked);
        let produces_copied_by_peek = unwrap_arc_mutex(produces_copied_by_peek);
        let produces_touching_base_joins = unwrap_arc_mutex(produces_touching_base_joins);
        let consumes_linear_and_peeks = unwrap_arc_mutex(consumes_linear_and_peeks);
        let consumes_persistent = unwrap_arc_mutex(consumes_persistent);
        let consumes_produced = unwrap_arc_mutex(consumes_produced);

        // Calculate mergeable channels more efficiently
        // First, create a HashSet for efficient lookups
        let all_produces: HashSet<Produce> = produces_linear
            .0
            .iter()
            .chain(produces_persistent.0.iter())
            .chain(produces_consumed.0.iter())
            .chain(produces_peeked.0.iter())
            .cloned()
            .collect();

        // Then filter and clone only once for the final set
        let produces_mergeable = HashableSet(
            all_produces
                .into_iter()
                .filter(|p| mergeable_chs.contains_key(&p.channel_hash))
                .collect(),
        );

        // Same approach for consumes
        let all_consumes: HashSet<Consume> = consumes_linear_and_peeks
            .0
            .iter()
            .chain(consumes_persistent.0.iter())
            .chain(consumes_produced.0.iter())
            .cloned()
            .collect();

        let consumes_mergeable = HashableSet(
            all_consumes
                .into_iter()
                .filter(|c| {
                    c.channel_hashes
                        .iter()
                        .any(|hash| mergeable_chs.contains_key(hash))
                })
                .collect(),
        );

        if tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG) {
            tracing::debug!(
                target: "f1r3fly.merge.step",
                step = "new.EXIT",
                produces_linear = produces_linear.0.len(),
                produces_persistent = produces_persistent.0.len(),
                produces_consumed = produces_consumed.0.len(),
                produces_peeked = produces_peeked.0.len(),
                produces_copied_by_peek = produces_copied_by_peek.0.len(),
                produces_touching_base_joins = produces_touching_base_joins.0.len(),
                consumes_linear_and_peeks = consumes_linear_and_peeks.0.len(),
                consumes_persistent = consumes_persistent.0.len(),
                consumes_produced = consumes_produced.0.len(),
                produces_mergeable = produces_mergeable.0.len(),
                consumes_mergeable = consumes_mergeable.0.len(),
                number_channels_data = mergeable_chs.len(),
            );
        }

        EventLogIndex {
            produces_linear,
            produces_persistent,
            produces_consumed,
            produces_peeked,
            produces_copied_by_peek,
            produces_touching_base_joins,
            consumes_linear_and_peeks,
            consumes_persistent,
            consumes_produced,
            produces_mergeable,
            consumes_mergeable,
            number_channels_data: mergeable_chs,
        }
    }

    pub fn empty() -> Self {
        tracing::debug!(target: "f1r3fly.merge.step", step = "empty.ENTER");
        let result = EventLogIndex {
            produces_linear: HashableSet(HashSet::new()),
            produces_persistent: HashableSet(HashSet::new()),
            produces_consumed: HashableSet(HashSet::new()),
            produces_peeked: HashableSet(HashSet::new()),
            produces_copied_by_peek: HashableSet(HashSet::new()),
            produces_touching_base_joins: HashableSet(HashSet::new()),
            consumes_linear_and_peeks: HashableSet(HashSet::new()),
            consumes_persistent: HashableSet(HashSet::new()),
            consumes_produced: HashableSet(HashSet::new()),
            produces_mergeable: HashableSet(HashSet::new()),
            consumes_mergeable: HashableSet(HashSet::new()),
            number_channels_data: NumberChannelsDiff::new(),
        };
        tracing::debug!(target: "f1r3fly.merge.step", step = "empty.EXIT");
        result
    }

    pub fn combine(x: &Self, y: &Self) -> Result<Self, HistoryError> { Self::combine_all([x, y]) }

    /// The combination of every index in `indices`, equal to folding them left
    /// to right with `combine` but built in one accumulator.
    pub fn combine_all<'a>(
        indices: impl IntoIterator<Item = &'a EventLogIndex>,
    ) -> Result<Self, HistoryError> {
        let mut fold = EventLogIndexFold::default();
        for index in indices {
            fold.add(index)?;
        }
        Ok(fold.finish())
    }
}

/// Accumulates event-log indices in place. `finish` returns what folding the
/// same inputs left to right with pairwise `combine` would return, without
/// rebuilding the accumulated sets for every input.
///
/// Every field is a union except `produces_copied_by_peek`: the union of the
/// inputs' copied-by-peek produces, minus every produce any input created.
/// The subtraction waits for `finish`, because an input added later may create
/// a produce an earlier input copied.
pub struct EventLogIndexFold {
    index: EventLogIndex,
    created: HashSet<Produce>,
}

impl Default for EventLogIndexFold {
    fn default() -> Self {
        Self {
            index: EventLogIndex::empty(),
            created: HashSet::new(),
        }
    }
}

impl EventLogIndexFold {
    /// Adds `other`. Number channels fold per channel in insertion order:
    /// IntegerAdd sums with a bound check on every partial sum, BitmaskOr ORs.
    /// Two inputs that disagree on a channel's merge type fail the fold, as
    /// does an IntegerAdd partial sum outside the bound.
    pub fn add(&mut self, other: &EventLogIndex) -> Result<(), HistoryError> {
        self.fold_number_channels(other)?;

        let trace = tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG);
        macro_rules! absorb {
            ($field:ident) => {{
                let before = self.index.$field.0.len();
                self.index.$field.0.extend(other.$field.0.iter().cloned());
                if trace {
                    trace_union(
                        stringify!($field),
                        before,
                        other.$field.0.len(),
                        self.index.$field.0.len(),
                    );
                }
            }};
        }
        absorb!(produces_linear);
        absorb!(produces_persistent);
        absorb!(produces_consumed);
        absorb!(produces_peeked);
        absorb!(produces_touching_base_joins);
        absorb!(consumes_linear_and_peeks);
        absorb!(consumes_persistent);
        absorb!(consumes_produced);
        absorb!(produces_mergeable);
        absorb!(consumes_mergeable);

        self.index
            .produces_copied_by_peek
            .0
            .extend(other.produces_copied_by_peek.0.iter().cloned());
        self.created.extend(produces_created(other).0);
        Ok(())
    }

    pub fn finish(mut self) -> EventLogIndex {
        let created = &self.created;
        self.index
            .produces_copied_by_peek
            .0
            .retain(|produce| !created.contains(produce));
        tracing::debug!(
            target: "f1r3fly.merge.step",
            step = "combine.EXIT",
            produces_copied_by_peek = self.index.produces_copied_by_peek.0.len(),
            number_channels_data = self.index.number_channels_data.len(),
        );
        self.index
    }

    fn fold_number_channels(&mut self, other: &EventLogIndex) -> Result<(), HistoryError> {
        let trace = tracing::enabled!(target: "f1r3fly.merge.step", tracing::Level::DEBUG);
        let number_channels_data = &mut self.index.number_channels_data;
        for (key, (incoming_diff, incoming_mt)) in &other.number_channels_data {
            let incoming_mt = *incoming_mt;
            match number_channels_data.get_mut(key) {
                Some(existing) => {
                    if existing.1 != incoming_mt {
                        if trace {
                            tracing::debug!(
                                target: "f1r3fly.merge.step",
                                step = "combine.NUMCHAN_MISMATCH",
                                key = %hex::encode(key.clone().bytes()),
                                existing_diff = %existing.0,
                                existing_merge_type = ?existing.1,
                                incoming_diff = %incoming_diff,
                                incoming_merge_type = ?incoming_mt,
                            );
                        }
                        return Err(HistoryError::MergeError(format!(
                            "MergeType mismatch on channel {:?}: {:?} vs {:?}",
                            key, existing.1, incoming_mt,
                        )));
                    }
                    let Some(folded) =
                        combine_mergeable_value(&existing.0, incoming_diff, incoming_mt)
                    else {
                        return Err(HistoryError::MergeError(format!(
                            "IntegerAdd overflow combining mergeable channel {:?} ({} + {})",
                            key, existing.0, incoming_diff,
                        )));
                    };
                    if trace {
                        tracing::debug!(
                            target: "f1r3fly.merge.step",
                            step = "combine.NUMCHAN_FOLD",
                            key = %hex::encode(key.clone().bytes()),
                            existing_diff = %existing.0,
                            incoming_diff = %incoming_diff,
                            merge_type = ?incoming_mt,
                            result_diff = %folded,
                        );
                    }
                    existing.0 = folded;
                }
                None => {
                    if trace {
                        tracing::debug!(
                            target: "f1r3fly.merge.step",
                            step = "combine.NUMCHAN_INSERT",
                            key = %hex::encode(key.clone().bytes()),
                            incoming_diff = %incoming_diff,
                            merge_type = ?incoming_mt,
                        );
                    }
                    number_channels_data.insert(key.clone(), (incoming_diff.clone(), incoming_mt));
                }
            }
        }
        Ok(())
    }
}

/// A union that grew by less than the incoming set's size dropped members the
/// accumulator already held: a multiplicity collapse.
fn trace_union(field: &'static str, acc_len: usize, incoming_len: usize, result_len: usize) {
    tracing::debug!(
        target: "f1r3fly.merge.step",
        step = "combine.ADD",
        field,
        x_len = acc_len,
        y_len = incoming_len,
        result_len,
    );
    if acc_len + incoming_len > result_len {
        tracing::debug!(
            target: "f1r3fly.merge.step",
            step = "combine.COLLAPSE",
            field,
            x_len = acc_len,
            y_len = incoming_len,
            result_len,
            collapsed = acc_len + incoming_len - result_len,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    /// Create a 32-byte Blake2b256Hash filled with the given byte value.
    fn mk_hash(byte: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![byte; 32]) }

    /// Helper: create an empty EventLogIndex with a specific
    /// number_channels_data map. All entries default to IntegerAdd semantics.
    fn empty_with_channels(data: BTreeMap<Blake2b256Hash, i64>) -> EventLogIndex {
        let mut eli = EventLogIndex::empty();
        eli.number_channels_data = data
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    (
                        num_bigint::BigInt::from(v),
                        super::super::merging_logic::MergeType::IntegerAdd,
                    ),
                )
            })
            .collect();
        eli
    }

    /// Helper: same as `empty_with_channels` but tags every entry with
    /// `BitmaskOr` semantics — used by the bitmap-monotonicity tests.
    fn empty_with_bitmask_channels(data: BTreeMap<Blake2b256Hash, i64>) -> EventLogIndex {
        let mut eli = EventLogIndex::empty();
        eli.number_channels_data = data
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    (
                        num_bigint::BigInt::from(v),
                        super::super::merging_logic::MergeType::BitmaskOr,
                    ),
                )
            })
            .collect();
        eli
    }

    #[test]
    fn ordering_distinguishes_different_number_channels_data_keys() {
        let a = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        let b = empty_with_channels(BTreeMap::from([(mk_hash(2), 100i64)]));
        assert_ne!(a.cmp(&b), std::cmp::Ordering::Equal);
    }

    #[test]
    fn ordering_distinguishes_same_keys_different_values() {
        let a = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        let b = empty_with_channels(BTreeMap::from([(mk_hash(1), 200i64)]));
        assert_ne!(a.cmp(&b), std::cmp::Ordering::Equal);
    }

    #[test]
    fn ordering_compares_equal_for_identical_instances() {
        let a = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        let b = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        assert_eq!(a.cmp(&b), std::cmp::Ordering::Equal);
    }

    #[test]
    fn ordering_distinguishes_by_entry_count() {
        let a = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        let b = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64), (mk_hash(2), 200i64)]));
        assert_ne!(a.cmp(&b), std::cmp::Ordering::Equal);
    }

    #[test]
    fn ordering_is_consistent_and_antisymmetric() {
        let a = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        let b = empty_with_channels(BTreeMap::from([(mk_hash(2), 50i64)]));

        let result1 = a.cmp(&b);
        let result2 = a.cmp(&b);
        assert_eq!(result1, result2, "ordering must be consistent across calls");

        // Antisymmetry: compare(a,b) == reverse of compare(b,a)
        assert_eq!(b.cmp(&a), result1.reverse(), "ordering must be antisymmetric");
    }

    // --- IntegerAdd overflow (Level-A intra-chain combine, Phase 6 W3/W4) -----

    #[test]
    fn combine_rejects_integer_add_overflow() {
        let mut a = empty_with_channels(BTreeMap::new());
        a.number_channels_data.insert(
            mk_hash(1),
            (
                (num_bigint::BigInt::from(1) << super::super::merging_logic::INTEGER_ADD_BITS) - 1,
                super::super::merging_logic::MergeType::IntegerAdd,
            ),
        );
        let b = empty_with_channels(BTreeMap::from([(mk_hash(1), 1i64)]));
        // (2^256 - 1) + 1 leaves the IntegerAdd bound: combine must fail loudly (Err).
        assert!(
            EventLogIndex::combine(&a, &b).is_err(),
            "IntegerAdd overflow in the intra-chain combine must Err"
        );
    }

    #[test]
    fn combine_accepts_non_overflowing_integer_add() {
        let a = empty_with_channels(BTreeMap::from([(mk_hash(1), 100i64)]));
        let b = empty_with_channels(BTreeMap::from([(mk_hash(1), 23i64)]));
        let combined = EventLogIndex::combine(&a, &b).unwrap();
        assert_eq!(
            combined
                .number_channels_data
                .get(&mk_hash(1))
                .map(|v| v.0.clone()),
            Some(num_bigint::BigInt::from(123))
        );
    }

    // --- BitmaskOr merger property tests ----------------------------------
    //
    // When two event-log indices touch the same `BitmaskOr` channel, the
    // combined diff must be the bitwise OR of both inputs. This is what
    // allows concurrent registry inserts at different keys that share an
    // interior node to merge without rejection. Registry.rho only adds
    // bits at interior nodes; these tests verify the merger faithfully
    // aggregates those additions.

    #[test]
    fn combine_or_folds_two_bitmask_diffs_on_same_channel() {
        // Two diffs setting different bits on the same interior channel —
        // the merger must produce the bitwise OR.
        let ch = mk_hash(42);
        let a = empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), 0b00010001)]));
        let b = empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), 0b00100010)]));
        let combined = EventLogIndex::combine(&a, &b).expect("combine must not fail");
        let (val, mt) = combined.number_channels_data[&ch].clone();
        assert_eq!(
            val,
            num_bigint::BigInt::from(0b00110011),
            "BitmaskOr must produce OR of both diffs, not max"
        );
        assert_eq!(
            mt,
            super::super::merging_logic::MergeType::BitmaskOr,
            "merge type preserved through combine",
        );
    }

    #[test]
    fn combine_bitmask_is_commutative() {
        let ch = mk_hash(7);
        let a = empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), 0b1010_1010)]));
        let b = empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), 0b0101_0101)]));
        let ab = EventLogIndex::combine(&a, &b).unwrap();
        let ba = EventLogIndex::combine(&b, &a).unwrap();
        assert_eq!(
            ab.number_channels_data[&ch].0, ba.number_channels_data[&ch].0,
            "BitmaskOr combine must be commutative",
        );
    }

    #[test]
    fn combine_bitmask_is_associative_and_monotonic() {
        // Drive a sequence of N diffs (each setting a distinct bit on the
        // same channel) through combine. Assert: (1) the running combined
        // value is bitwise non-decreasing across the sequence — no bit ever
        // gets cleared; (2) reordering produces the same final value.
        let ch = mk_hash(99);
        let diffs: Vec<i64> = (0..16).map(|i| 1i64 << i).collect();

        let indices: Vec<EventLogIndex> = diffs
            .iter()
            .map(|d| empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), *d)])))
            .collect();

        // Monotonicity: each successive combine never clears a previously-set bit.
        let mut acc = EventLogIndex::empty();
        let mut prev_val: u64 = 0;
        for index in &indices {
            acc = EventLogIndex::combine(&acc, index).unwrap();
            let cur_val = acc
                .number_channels_data
                .get(&ch)
                .map(|(v, _)| num_traits::ToPrimitive::to_i64(v).unwrap() as u64)
                .unwrap_or(0);
            assert_eq!(
                cur_val & prev_val,
                prev_val,
                "monotonicity violated: a previously-set bit was cleared",
            );
            prev_val = cur_val;
        }
        // After all 16 diffs, every low bit must be set.
        assert_eq!(prev_val, 0xFFFF, "all 16 bits must be present after combining 16 diffs");

        // Reordering should produce the same final value (commutativity at scale).
        let mut reversed = indices.clone();
        reversed.reverse();
        let folded_reverse = reversed
            .iter()
            .fold(EventLogIndex::empty(), |a, b| EventLogIndex::combine(&a, b).unwrap());
        assert_eq!(
            acc.number_channels_data[&ch].0, folded_reverse.number_channels_data[&ch].0,
            "BitmaskOr combine fold must be order-independent",
        );
    }

    #[test]
    fn combine_bitmask_is_idempotent_on_same_index() {
        // Combining an index with itself must not change its bitmap value.
        let ch = mk_hash(33);
        let a = empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), 0b1100_1100)]));
        let aa = EventLogIndex::combine(&a, &a).unwrap();
        assert_eq!(
            aa.number_channels_data[&ch].0, a.number_channels_data[&ch].0,
            "BitmaskOr combine must be idempotent",
        );
    }

    #[test]
    fn combine_returns_err_on_mergetype_mismatch() {
        // Same channel hash with disagreeing MergeType in two indices must
        // yield Err, not panic, not silent pick-one.
        let ch = mk_hash(55);
        let a = empty_with_channels(BTreeMap::from([(ch.clone(), 5i64)])); // IntegerAdd
        let b = empty_with_bitmask_channels(BTreeMap::from([(ch.clone(), 5i64)])); // BitmaskOr
        let result = EventLogIndex::combine(&a, &b);
        assert!(result.is_err(), "MergeType mismatch on the same channel must produce Err",);
    }
}

// === P2: user/system EventLogIndex split hides no conflict
// =====================
//
// Rust modality companion to
// formal/rocq/merge_algebra/theories/EventLogSplit.v. `DeployChainIndex::new`
// folds deploys into a user bucket and a system bucket, then
//     event_log_index = combine(user_event_log_index, system_event_log_index).
// Because `EventLogIndex::combine` is a field-wise set-union semilattice
// (commutative, associative, idempotent), combine(fold user, fold system)
// equals fold(all), so conflict detection on the split-recombined index is
// IDENTICAL to detection on the monolithic (single-bucket) index. Rocq:
// combine_split_eq / conflicts_split_complete / event_log_split_sound.
#[cfg(test)]
mod merge_algebra_p2_tests {
    use std::collections::HashSet;

    use proptest::prelude::*;
    use shared::rust::hashable_set::HashableSet;

    use super::EventLogIndex;
    use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use crate::rspace::merger::merging_logic::{are_conflicting, conflicts};
    use crate::rspace::trace::event::{Consume, Produce};

    fn mk_hash(byte: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![byte; 32]) }
    fn mk_produce(id: u8) -> Produce { Produce::new(mk_hash(id), mk_hash(id), false) }
    fn mk_consume(id: u8) -> Consume {
        Consume {
            guard_charges: vec![],
            channel_hashes: vec![mk_hash(id)],
            hash: mk_hash(id),
            persistent: false,
        }
    }

    // a deploy's conflict-relevant EventLogIndex fields (no number channels, so
    // `combine` never errors -- number-channel folding is covered by
    // ChannelNetting.v / IntegerAdd.v, not this split lemma).
    fn mk_index(pc: [bool; 4], cp: [bool; 4], touch: bool) -> EventLogIndex {
        let mut e = EventLogIndex::empty();
        let mut pcs: HashSet<Produce> = HashSet::new();
        let mut cps: HashSet<Consume> = HashSet::new();
        for i in 0..4 {
            if pc[i] {
                pcs.insert(mk_produce(i as u8));
            }
            if cp[i] {
                cps.insert(mk_consume(i as u8));
            }
        }
        e.produces_consumed = HashableSet(pcs);
        e.consumes_produced = HashableSet(cps);
        if touch {
            let mut t: HashSet<Produce> = HashSet::new();
            t.insert(mk_produce(9));
            e.produces_touching_base_joins = HashableSet(t);
        }
        e
    }

    fn fold_idx(items: &[EventLogIndex]) -> EventLogIndex {
        items.iter().fold(EventLogIndex::empty(), |acc, e| {
            EventLogIndex::combine(&acc, e).expect("combine must not error without number channels")
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(300))]

        #[test]
        fn split_then_recombine_equals_monolithic_for_conflicts(
            deploys in prop::collection::vec(
                (any::<bool>(), any::<[bool; 4]>(), any::<[bool; 4]>(), any::<bool>()),
                0..7),
            probe_spec in (any::<[bool; 4]>(), any::<[bool; 4]>(), any::<bool>()),
        ) {
            let indices: Vec<(bool, EventLogIndex)> = deploys
                .into_iter()
                .map(|(is_system, pc, cp, touch)| (is_system, mk_index(pc, cp, touch)))
                .collect();

            let user: Vec<EventLogIndex> =
                indices.iter().filter(|(s, _)| !*s).map(|(_, e)| e.clone()).collect();
            let system: Vec<EventLogIndex> =
                indices.iter().filter(|(s, _)| *s).map(|(_, e)| e.clone()).collect();
            let all: Vec<EventLogIndex> =
                indices.iter().map(|(_, e)| e.clone()).collect();

            // the code's path: fold each bucket, then combine the two buckets.
            let combined = EventLogIndex::combine(&fold_idx(&user), &fold_idx(&system))
                .expect("combine of the two buckets must not error");
            // the monolithic path: fold ALL deploys into one index.
            let monolithic = fold_idx(&all);

            // combine(fold user, fold system) == fold all (the split hides nothing).
            prop_assert_eq!(
                &combined, &monolithic,
                "combine(fold user, fold system) must equal fold(all)"
            );

            // hence conflict detection agrees against any probe index.
            let (ppc, pcp, ptouch) = probe_spec;
            let probe = mk_index(ppc, pcp, ptouch);
            prop_assert_eq!(
                conflicts(&combined, &probe).0.len(),
                conflicts(&monolithic, &probe).0.len(),
                "conflicts(split) must equal conflicts(monolithic)"
            );
            prop_assert_eq!(
                are_conflicting(&combined, &probe),
                are_conflicting(&monolithic, &probe),
                "are_conflicting(split) must equal are_conflicting(monolithic)"
            );
        }
    }
}

#[cfg(test)]
mod event_log_index_new_tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::EventLogIndex;
    use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use crate::rspace::merger::merging_logic::{MergeType, NumberChannelsDiff};
    use crate::rspace::trace::event::{COMM, Consume, Event, IOEvent, Produce};

    fn mk_hash(byte: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![byte; 32]) }

    fn mk_produce(id: u8, persistent: bool) -> Produce {
        Produce::new(mk_hash(id), mk_hash(id), persistent)
    }

    fn mk_consume(id: u8, persistent: bool) -> Consume {
        Consume {
            guard_charges: vec![],
            channel_hashes: vec![mk_hash(id)],
            hash: mk_hash(100 + id),
            persistent,
        }
    }

    #[test]
    fn new_with_empty_log_equals_empty() {
        let idx = EventLogIndex::new(vec![], |_| false, |_| false, NumberChannelsDiff::new());
        assert_eq!(idx, EventLogIndex::empty());
    }

    #[test]
    fn new_classifies_produces_consumes_and_comms() {
        let p_linear = mk_produce(1, false);
        let p_persistent = mk_produce(2, true);
        let p_pre_state = mk_produce(3, false);
        let p_join_touch = mk_produce(4, false);
        let p_comm = mk_produce(5, false);
        let p_peeked = mk_produce(6, false);
        let c_linear = mk_consume(10, false);
        let c_persistent = mk_consume(11, true);
        let c_comm = mk_consume(12, false);
        let c_peek_comm = mk_consume(13, false);

        let comm_plain = COMM {
            consume: c_comm.clone(),
            produces: vec![p_comm.clone()],
            peeks: BTreeSet::new(),
            times_repeated: BTreeMap::new(),
        };
        let comm_peek = COMM {
            consume: c_peek_comm.clone(),
            produces: vec![p_peeked.clone()],
            peeks: BTreeSet::from([0]),
            times_repeated: BTreeMap::new(),
        };

        let events = vec![
            Event::IoEvent(IOEvent::Produce(p_linear.clone())),
            Event::IoEvent(IOEvent::Produce(p_persistent.clone())),
            Event::IoEvent(IOEvent::Produce(p_pre_state.clone())),
            Event::IoEvent(IOEvent::Produce(p_join_touch.clone())),
            Event::IoEvent(IOEvent::Consume(c_linear.clone())),
            Event::IoEvent(IOEvent::Consume(c_persistent.clone())),
            Event::Comm(comm_plain),
            Event::Comm(comm_peek),
        ];

        let mut mergeable = NumberChannelsDiff::new();
        mergeable.insert(
            p_linear.channel_hash.clone(),
            (num_bigint::BigInt::from(1), MergeType::IntegerAdd),
        );
        mergeable.insert(mk_hash(10), (num_bigint::BigInt::from(2), MergeType::IntegerAdd));

        let idx =
            EventLogIndex::new(events, |p| p == &p_pre_state, |p| p == &p_join_touch, mergeable);

        assert!(idx.produces_linear.0.contains(&p_linear));
        assert!(idx.produces_linear.0.contains(&p_pre_state));
        assert!(idx.produces_linear.0.contains(&p_join_touch));
        assert_eq!(idx.produces_linear.0.len(), 3);

        assert_eq!(idx.produces_persistent.0.len(), 1);
        assert!(idx.produces_persistent.0.contains(&p_persistent));

        assert_eq!(idx.produces_copied_by_peek.0.len(), 1);
        assert!(idx.produces_copied_by_peek.0.contains(&p_pre_state));

        assert_eq!(idx.produces_touching_base_joins.0.len(), 1);
        assert!(idx.produces_touching_base_joins.0.contains(&p_join_touch));

        assert_eq!(idx.produces_consumed.0.len(), 1);
        assert!(idx.produces_consumed.0.contains(&p_comm));

        assert_eq!(idx.produces_peeked.0.len(), 1);
        assert!(idx.produces_peeked.0.contains(&p_peeked));

        assert_eq!(idx.consumes_linear_and_peeks.0.len(), 1);
        assert!(idx.consumes_linear_and_peeks.0.contains(&c_linear));

        assert_eq!(idx.consumes_persistent.0.len(), 1);
        assert!(idx.consumes_persistent.0.contains(&c_persistent));

        assert_eq!(idx.consumes_produced.0.len(), 2);
        assert!(idx.consumes_produced.0.contains(&c_comm));
        assert!(idx.consumes_produced.0.contains(&c_peek_comm));

        assert_eq!(idx.produces_mergeable.0.len(), 1);
        assert!(idx.produces_mergeable.0.contains(&p_linear));

        assert_eq!(idx.consumes_mergeable.0.len(), 1);
        assert!(idx.consumes_mergeable.0.contains(&c_linear));

        assert_eq!(idx.number_channels_data.len(), 2);
    }

    #[test]
    fn new_records_persistent_consume_from_comm_and_mergeable_from_comm_produce() {
        let p_comm = mk_produce(21, false);
        let c_comm = mk_consume(22, false);
        let comm = COMM {
            consume: c_comm.clone(),
            produces: vec![p_comm.clone()],
            peeks: BTreeSet::new(),
            times_repeated: BTreeMap::new(),
        };

        let mut mergeable = NumberChannelsDiff::new();
        mergeable.insert(
            p_comm.channel_hash.clone(),
            (num_bigint::BigInt::from(1), MergeType::IntegerAdd),
        );
        mergeable.insert(mk_hash(22), (num_bigint::BigInt::from(1), MergeType::IntegerAdd));

        let idx = EventLogIndex::new(vec![Event::Comm(comm)], |_| false, |_| false, mergeable);

        assert!(idx.produces_mergeable.0.contains(&p_comm));
        assert!(idx.consumes_mergeable.0.contains(&c_comm));
        assert!(idx.produces_linear.0.is_empty());
        assert!(idx.consumes_linear_and_peeks.0.is_empty());
    }
}

#[cfg(test)]
mod fold_equivalence_tests {
    use std::collections::HashSet;

    use num_bigint::BigInt;
    use proptest::prelude::*;
    use shared::rust::hashable_set::HashableSet;

    use super::{EventLogIndex, EventLogIndexFold};
    use crate::rspace::errors::HistoryError;
    use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use crate::rspace::merger::merging_logic::{
        MergeType, NumberChannelsDiff, combine_mergeable_value, produces_created,
    };
    use crate::rspace::trace::event::{Consume, Produce};

    const UNIVERSE: u8 = 6;

    fn mk_hash(byte: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![byte; 32]) }

    fn produce(id: u8) -> Produce {
        Produce::new(mk_hash(id), mk_hash(100 + id), id.is_multiple_of(2))
    }

    fn consume(id: u8) -> Consume {
        Consume {
            guard_charges: vec![],
            channel_hashes: vec![mk_hash(id)],
            hash: mk_hash(200 + id),
            persistent: id.is_multiple_of(2),
        }
    }

    fn produces(mask: u8) -> std::collections::HashSet<Produce> {
        (0..UNIVERSE)
            .filter(|id| mask & (1 << id) != 0)
            .map(produce)
            .collect()
    }

    fn consumes(mask: u8) -> std::collections::HashSet<Consume> {
        (0..UNIVERSE)
            .filter(|id| mask & (1 << id) != 0)
            .map(consume)
            .collect()
    }

    /// IntegerAdd values around 2^255, so two of them overflow the 256-bit
    /// bound and where the overflow happens depends on the fold order.
    fn diff_strategy() -> impl Strategy<Value = BigInt> {
        prop_oneof![
            (-3i64..=3).prop_map(BigInt::from),
            (-2i64..=2).prop_map(|k| (BigInt::from(1) << 255u32) + k),
            (-2i64..=2).prop_map(|k| -(BigInt::from(1) << 255u32) + k),
        ]
    }

    fn index_strategy() -> impl Strategy<Value = EventLogIndex> {
        (
            prop::collection::vec(any::<u8>(), 11),
            prop::collection::vec((0u8..3, diff_strategy(), any::<bool>()), 0..3),
        )
            .prop_map(|(masks, channels)| {
                let mut index = EventLogIndex::empty();
                index.produces_linear.0 = produces(masks[0]);
                index.produces_persistent.0 = produces(masks[1]);
                index.produces_consumed.0 = produces(masks[2]);
                index.produces_peeked.0 = produces(masks[3]);
                index.produces_copied_by_peek.0 = produces(masks[4]);
                index.produces_touching_base_joins.0 = produces(masks[5]);
                index.produces_mergeable.0 = produces(masks[6]);
                index.consumes_linear_and_peeks.0 = consumes(masks[7]);
                index.consumes_persistent.0 = consumes(masks[8]);
                index.consumes_produced.0 = consumes(masks[9]);
                index.consumes_mergeable.0 = consumes(masks[10]);
                let mut data = NumberChannelsDiff::new();
                for (key, diff, bitmask) in channels {
                    let merge_type = if bitmask {
                        MergeType::BitmaskOr
                    } else {
                        MergeType::IntegerAdd
                    };
                    data.insert(mk_hash(50 + key), (diff, merge_type));
                }
                index.number_channels_data = data;
                index
            })
    }

    /// The pairwise definition `EventLogIndexFold` must reproduce.
    fn pairwise_reference(
        x: &EventLogIndex,
        y: &EventLogIndex,
    ) -> Result<EventLogIndex, HistoryError> {
        let mut number_channels_data = NumberChannelsDiff::new();
        for (key, value) in x
            .number_channels_data
            .iter()
            .chain(y.number_channels_data.iter())
        {
            let (incoming_diff, incoming_mt) = (&value.0, value.1);
            match number_channels_data.get_mut(key) {
                Some(existing) => {
                    if existing.1 != incoming_mt {
                        return Err(HistoryError::MergeError(format!(
                            "MergeType mismatch on channel {:?}: {:?} vs {:?}",
                            key, existing.1, incoming_mt,
                        )));
                    }
                    let prev_diff = existing.0.clone();
                    existing.0 =
                        match combine_mergeable_value(&existing.0, incoming_diff, incoming_mt) {
                            Some(v) => v,
                            None => {
                                return Err(HistoryError::MergeError(format!(
                                    "IntegerAdd overflow combining mergeable channel {:?} ({} + \
                                     {})",
                                    key, prev_diff, incoming_diff,
                                )));
                            }
                        };
                }
                None => {
                    number_channels_data.insert(key.clone(), (incoming_diff.clone(), incoming_mt));
                }
            }
        }

        Ok(EventLogIndex {
            produces_linear: HashableSet(
                x.produces_linear
                    .0
                    .union(&y.produces_linear.0)
                    .cloned()
                    .collect(),
            ),
            produces_persistent: HashableSet(
                x.produces_persistent
                    .0
                    .union(&y.produces_persistent.0)
                    .cloned()
                    .collect(),
            ),
            produces_consumed: HashableSet(
                x.produces_consumed
                    .0
                    .union(&y.produces_consumed.0)
                    .cloned()
                    .collect(),
            ),
            produces_peeked: HashableSet(
                x.produces_peeked
                    .0
                    .union(&y.produces_peeked.0)
                    .cloned()
                    .collect(),
            ),
            produces_copied_by_peek: {
                let created: HashSet<Produce> = produces_created(x)
                    .0
                    .union(&produces_created(y).0)
                    .cloned()
                    .collect();
                HashableSet(
                    x.produces_copied_by_peek
                        .0
                        .union(&y.produces_copied_by_peek.0)
                        .filter(|produce| !created.contains(*produce))
                        .cloned()
                        .collect(),
                )
            },
            //TODO this joins combination is very restrictive. Join might be originated inside
            // aggregated event log - OLD
            produces_touching_base_joins: HashableSet(
                x.produces_touching_base_joins
                    .0
                    .union(&y.produces_touching_base_joins.0)
                    .cloned()
                    .collect(),
            ),
            consumes_linear_and_peeks: HashableSet(
                x.consumes_linear_and_peeks
                    .0
                    .union(&y.consumes_linear_and_peeks.0)
                    .cloned()
                    .collect(),
            ),
            consumes_persistent: HashableSet(
                x.consumes_persistent
                    .0
                    .union(&y.consumes_persistent.0)
                    .cloned()
                    .collect(),
            ),
            consumes_produced: HashableSet(
                x.consumes_produced
                    .0
                    .union(&y.consumes_produced.0)
                    .cloned()
                    .collect(),
            ),
            // Combine mergeable produces and consumes
            produces_mergeable: HashableSet(
                x.produces_mergeable
                    .0
                    .union(&y.produces_mergeable.0)
                    .cloned()
                    .collect(),
            ),
            consumes_mergeable: HashableSet(
                x.consumes_mergeable
                    .0
                    .union(&y.consumes_mergeable.0)
                    .cloned()
                    .collect(),
            ),
            number_channels_data,
        })
    }

    fn pairwise_left_fold(inputs: &[EventLogIndex]) -> Result<EventLogIndex, HistoryError> {
        inputs
            .iter()
            .try_fold(EventLogIndex::empty(), |acc, index| pairwise_reference(&acc, index))
    }

    fn assert_same(
        reference: Result<EventLogIndex, HistoryError>,
        folded: Result<EventLogIndex, HistoryError>,
    ) -> Result<(), TestCaseError> {
        match (reference, folded) {
            (Ok(reference), Ok(folded)) => prop_assert_eq!(reference, folded),
            (Err(reference), Err(folded)) => {
                prop_assert_eq!(format!("{reference:?}"), format!("{folded:?}"))
            }
            (reference, folded) => prop_assert!(
                false,
                "one side failed: reference {:?}, fold {:?}",
                reference.err(),
                folded.err()
            ),
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]

        #[test]
        fn fold_equals_left_fold_of_pairwise_combine(
            inputs in prop::collection::vec(index_strategy(), 0..7),
        ) {
            assert_same(pairwise_left_fold(&inputs), EventLogIndex::combine_all(inputs.iter()))?;
        }

        #[test]
        fn combine_equals_pairwise_reference(
            x in index_strategy(),
            y in index_strategy(),
        ) {
            assert_same(
                pairwise_reference(&x, &y),
                EventLogIndex::combine(&x, &y),
            )?;
        }
    }

    #[test]
    fn a_produce_copied_early_and_created_later_is_not_copied_in_the_result() {
        let mut copies = EventLogIndex::empty();
        copies.produces_copied_by_peek.0.insert(produce(1));
        let unrelated = EventLogIndex::empty();
        let mut creates = EventLogIndex::empty();
        creates.produces_linear.0.insert(produce(1));

        let inputs = [copies, unrelated, creates];
        let folded = EventLogIndex::combine_all(inputs.iter()).unwrap();
        assert!(folded.produces_copied_by_peek.0.is_empty());
        assert_eq!(folded, pairwise_left_fold(&inputs).unwrap());
    }

    #[test]
    fn integer_add_overflow_fails_at_the_same_partial_sum_as_the_pairwise_fold() {
        let half = BigInt::from(1) << 255u32;
        let with = |diff: BigInt| {
            let mut index = EventLogIndex::empty();
            index
                .number_channels_data
                .insert(mk_hash(50), (diff, MergeType::IntegerAdd));
            index
        };
        let inputs = [with(half.clone()), with(half.clone()), with(-half.clone())];

        let folded = EventLogIndex::combine_all(inputs.iter()).unwrap_err();
        let reference = pairwise_left_fold(&inputs).unwrap_err();
        assert_eq!(format!("{folded:?}"), format!("{reference:?}"));
        assert!(format!("{folded:?}").contains("IntegerAdd overflow"));
    }

    #[test]
    fn merge_type_mismatch_fails_with_the_pairwise_error() {
        let with = |merge_type: MergeType| {
            let mut index = EventLogIndex::empty();
            index
                .number_channels_data
                .insert(mk_hash(50), (BigInt::from(1), merge_type));
            index
        };
        let inputs = [with(MergeType::IntegerAdd), with(MergeType::BitmaskOr)];

        let folded = EventLogIndex::combine_all(inputs.iter()).unwrap_err();
        let reference = pairwise_left_fold(&inputs).unwrap_err();
        assert_eq!(format!("{folded:?}"), format!("{reference:?}"));
        assert!(format!("{folded:?}").contains("MergeType mismatch"));
    }

    #[test]
    fn an_empty_fold_is_the_empty_index() {
        assert_eq!(EventLogIndexFold::default().finish(), EventLogIndex::empty());
    }
}
