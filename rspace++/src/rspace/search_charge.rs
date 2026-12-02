// A send or receive pays, before it searches, for the work its search could
// do: every datum and pattern pair it could try, and how large each pair is. A
// receive pays for the data waiting on its channels; a send for the data each
// waiting receive on its channel could take. Replay does not search; it
// recomputes the same charge from the deploy's log.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::ops::AddAssign;
use std::sync::Arc;

use proptest_derive::Arbitrary;
use serde::{Deserialize, Serialize};

use super::errors::RSpaceError;
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::hashing::stable_hash_provider::hash;
use super::hot_store::HotStore;
use super::trace::event::{COMM, Consume, Event, IOEvent, Produce};

/// What one search could examine: the datum and pattern pairs it could try,
/// and the sum of each pair's sizes as the matcher measures them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchWork {
    pub candidates: u64,
    pub bytes: u64,
}

/// A receive's guard, in the matcher's size unit: evaluating it against a
/// candidate walks the guard once, binds the candidate, and walks the bound
/// data again for each variable reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Arbitrary)]
pub struct GuardSize {
    pub size: usize,
    pub references: usize,
}

impl SearchWork {
    /// Per-channel pattern-matching work: `count` data totalling `size`
    /// bytes, each probed against a pattern of `pattern_size`, by
    /// `receives` receives. No guard component — guard enumeration is
    /// priced once per receive via [`SearchWork::of_guard`], since it
    /// scales with the product of per-channel data counts, not their
    /// sum.
    pub(crate) fn of(count: usize, size: usize, pattern_size: usize, receives: usize) -> Self {
        let (count, size, receives) = (count as u64, size as u64, receives as u64);
        let per_receive = size.saturating_add(count.saturating_mul(pattern_size as u64));
        SearchWork {
            candidates: receives.saturating_mul(count),
            bytes: receives.saturating_mul(per_receive),
        }
    }

    /// Per-receive guard enumeration work for one receive that has a
    /// `where` clause. The DFS worst case evaluates the guard once per
    /// combination of per-channel data, where `combinations` is the
    /// product of the receive's channels' data counts and `total_size`
    /// is the sum of those channels' data bytes.
    ///
    /// Charged once per receive searched (so `receives` multiplies the
    /// per-receive cost), mirroring how produce iterates waiting
    /// continuations on its channel's join groups.
    ///
    /// The `Combinations` and `TotalSize` newtypes force the caller to
    /// build `combinations` and `total_size` via
    /// [`SearchWork::combinations_of`] and [`SearchWork::total_size_of`]. A
    /// plain `.product()` over `usize` wraps silently on a pathological
    /// guarded join and under-charges the search; keeping those
    /// field-private newtypes out of reach of ad-hoc construction pins the
    /// saturation invariant at the type boundary.
    pub(crate) fn of_guard(
        combinations: Combinations,
        total_size: TotalSize,
        guard: GuardSize,
        receives: usize,
    ) -> Self {
        let receives = receives as u64;
        let combinations = combinations.0;
        let total_size = total_size.0;
        // Each guard evaluation walks the guard once and walks each of
        // its variable references once over the combined bound data.
        // An extra +1 on the reference count accounts for the initial
        // bind pass.
        let per_eval = (guard.size as u64)
            .saturating_add(total_size.saturating_mul(guard.references as u64 + 1));
        SearchWork {
            candidates: receives.saturating_mul(combinations),
            bytes: receives.saturating_mul(combinations.saturating_mul(per_eval)),
        }
    }

    /// Saturating product of per-channel data counts, for the
    /// `combinations` argument to [`SearchWork::of_guard`]. Uses `u64`
    /// throughout so the product does not wrap on 32-bit hosts or when
    /// millions of datums pile up on many channels.
    pub(crate) fn combinations_of<'a, I>(counts: I) -> Combinations
    where I: IntoIterator<Item = &'a usize> {
        Combinations(
            counts
                .into_iter()
                .fold(1u64, |acc, c| acc.saturating_mul(*c as u64)),
        )
    }

    /// Saturating sum of per-channel data bytes, for the `total_size`
    /// argument to [`SearchWork::of_guard`].
    pub(crate) fn total_size_of<'a, I>(sizes: I) -> TotalSize
    where I: IntoIterator<Item = &'a usize> {
        TotalSize(
            sizes
                .into_iter()
                .fold(0u64, |acc, s| acc.saturating_add(*s as u64)),
        )
    }
}

/// The saturated product of per-channel data counts for one receive's
/// guard enumeration. The inner field is private to this module so the
/// only way to construct a `Combinations` is via
/// [`SearchWork::combinations_of`], which uses saturating arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Combinations(u64);

/// The saturated sum of per-channel data bytes for one receive's guard
/// enumeration. Field-private for the same reason as [`Combinations`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TotalSize(u64);

impl AddAssign for SearchWork {
    fn add_assign(&mut self, other: Self) {
        self.candidates = self.candidates.saturating_add(other.candidates);
        self.bytes = self.bytes.saturating_add(other.bytes);
    }
}

/// Pays for one search; `false` when the deploy cannot.
pub type SearchCharger = Arc<dyn Fn(SearchWork) -> bool + Send + Sync>;

tokio::task_local! {
    static CHARGER: SearchCharger;
}

/// Runs `future` with `charger` paying for the searches its sends and
/// receives make.
pub async fn charged<F: Future>(charger: SearchCharger, future: F) -> F::Output {
    CHARGER.scope(charger, future).await
}

/// Runs `future` with its searches free: a read the node makes for itself,
/// such as a system deploy reading its result back, which no deploy pays for
/// and no deploy's log records.
pub async fn uncharged<F: Future>(future: F) -> F::Output {
    CHARGER.scope(Arc::new(|_| true), future).await
}

/// Charges the running operation for `work`. Outside [[charged]], a space
/// that `required` charging has run a search no deploy pays for, which is a
/// bug; any other space searches for free.
pub(crate) fn charge(work: SearchWork, required: bool) -> Result<(), RSpaceError> {
    match CHARGER.try_with(|charger| charger(work)) {
        Ok(true) => Ok(()),
        Ok(false) => Err(RSpaceError::OutOfPhlogistons),
        Err(_) if required => Err(RSpaceError::BugFoundError(
            "a search ran outside the charging scope its space requires".to_string(),
        )),
        Err(_) => Ok(()),
    }
}

/// A receive's channel hashes in the order its channels are stored under.
/// Receives on the same channels in another order wait in another group.
type Group = Vec<Blake2b256Hash>;

/// The data waiting on one channel, by datum hash, with their count and
/// summed size.
#[derive(Default)]
struct Waiting {
    data: HashMap<Blake2b256Hash, usize>,
    count: usize,
    size: usize,
}

/// A receive replay made: its channels in the order it named them, with its
/// patterns' and guard's sizes.
#[derive(Clone)]
pub struct ReceiveNote<C> {
    pub channels: Vec<C>,
    pub pattern_sizes: Vec<usize>,
    pub guard_size: Option<GuardSize>,
}

/// The sizes a search charges a receive for.
#[derive(Clone)]
struct ReceiveSizes {
    patterns: Vec<usize>,
    guard: Option<GuardSize>,
}

/// What replay saw a deploy's term make: each channel by hash, and each
/// receive and datum it made, by the receive's and the datum's hashes.
pub struct TermOperations<C> {
    pub channels: HashMap<Blake2b256Hash, C>,
    pub receives: HashMap<Blake2b256Hash, ReceiveNote<C>>,
    pub data_sizes: HashMap<Blake2b256Hash, usize>,
}

/// The waiting data and receives a deploy's term saw, rebuilt in log order.
struct Walk<'a, C, P, A, K> {
    store: &'a dyn HotStore<C, P, A, K>,
    channels: HashMap<Blake2b256Hash, C>,
    groups: HashMap<Blake2b256Hash, Group>,
    receive_sizes: HashMap<Blake2b256Hash, ReceiveSizes>,
    data_sizes: HashMap<Blake2b256Hash, usize>,
    data: HashMap<Blake2b256Hash, Waiting>,
    receives: HashMap<Group, HashMap<Blake2b256Hash, usize>>,
    joins: HashMap<Blake2b256Hash, HashSet<Group>>,
    latest: HashMap<Blake2b256Hash, usize>,
}

/// The work each charge for the searches of `log` paid for: one per receive
/// and one per join group a send searched, as play charges them. `log` is the
/// events one deploy's term logged, in the order play
/// performed them, `store` the state the term started from, and `term` what
/// replay saw the term make.
pub fn walk_work<C, P, A, K>(
    store: &dyn HotStore<C, P, A, K>,
    term: &TermOperations<C>,
    log: &[Event],
) -> Result<Vec<SearchWork>, RSpaceError>
where
    C: Clone + serde::Serialize + std::hash::Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    let mut walk = Walk {
        store,
        channels: term.channels.clone(),
        groups: term
            .receives
            .iter()
            .map(|(receive, note)| (receive.clone(), note.channels.iter().map(hash).collect()))
            .collect(),
        receive_sizes: term
            .receives
            .iter()
            .map(|(receive, note)| {
                (receive.clone(), ReceiveSizes {
                    patterns: note.pattern_sizes.clone(),
                    guard: note.guard_size,
                })
            })
            .collect(),
        data_sizes: term.data_sizes.clone(),
        data: HashMap::new(),
        receives: HashMap::new(),
        joins: HashMap::new(),
        latest: HashMap::new(),
    };
    let mut work = Vec::new();
    for (position, event) in log.iter().enumerate() {
        match event {
            Event::IoEvent(IOEvent::Produce(produce)) => {
                work.extend(walk.produce(produce)?);
                walk.latest.insert(produce.hash.clone(), position);
            }
            Event::IoEvent(IOEvent::Consume(consume)) => {
                work.push(walk.consume(consume)?);
                walk.latest.insert(consume.hash.clone(), position);
            }
            Event::Comm(comm) => walk.comm(comm)?,
        }
    }
    Ok(work)
}

fn mismatch(detail: String) -> RSpaceError { RSpaceError::SearchMismatch(detail) }

impl<C, P, A, K> Walk<'_, C, P, A, K>
where
    C: Clone + serde::Serialize + std::hash::Hash + Eq,
    P: Clone,
    A: Clone,
    K: Clone,
{
    fn channel(&self, channel_hash: &Blake2b256Hash) -> Result<&C, RSpaceError> {
        self.channels.get(channel_hash).ok_or_else(|| {
            mismatch(format!("the log names channel {channel_hash} that replay never used"))
        })
    }

    fn data_size(&self, datum: &Blake2b256Hash) -> Result<usize, RSpaceError> {
        self.data_sizes.get(datum).copied().ok_or_else(|| {
            mismatch(format!(
                "the log names datum {datum}, which replay never sent and no search found waiting"
            ))
        })
    }

    fn data_on(&mut self, channel_hash: &Blake2b256Hash) -> Result<&mut Waiting, RSpaceError> {
        if !self.data.contains_key(channel_hash) {
            let mut waiting = Waiting::default();
            for datum in self.store.get_data_arc(self.channel(channel_hash)?) {
                let size = *self
                    .data_sizes
                    .entry(datum.source.hash.clone())
                    .or_insert(datum.size);
                *waiting.data.entry(datum.source.hash.clone()).or_default() += 1;
                waiting.count += 1;
                waiting.size += size;
            }
            self.data.insert(channel_hash.clone(), waiting);
        }
        Ok(self.data.get_mut(channel_hash).expect("loaded above"))
    }

    /// The count and summed size of the data waiting on a channel.
    fn totals(&mut self, channel_hash: &Blake2b256Hash) -> Result<(usize, usize), RSpaceError> {
        let waiting = self.data_on(channel_hash)?;
        Ok((waiting.count, waiting.size))
    }

    /// The receives waiting in `group`. Loading them from the store records
    /// the group and sizes of each.
    fn receives_on(
        &mut self,
        group: &Group,
    ) -> Result<&mut HashMap<Blake2b256Hash, usize>, RSpaceError> {
        if !self.receives.contains_key(group) {
            let channels = group
                .iter()
                .map(|h| self.channel(h).cloned())
                .collect::<Result<Vec<C>, _>>()?;
            let mut waiting = HashMap::new();
            for receive in self.store.get_continuations_arc(&channels) {
                self.groups
                    .entry(receive.source.hash.clone())
                    .or_insert_with(|| group.clone());
                self.receive_sizes
                    .entry(receive.source.hash.clone())
                    .or_insert_with(|| ReceiveSizes {
                        patterns: receive.pattern_sizes.clone(),
                        guard: receive.guard_size,
                    });
                *waiting.entry(receive.source.hash.clone()).or_default() += 1;
            }
            self.receives.insert(group.clone(), waiting);
        }
        Ok(self.receives.get_mut(group).expect("loaded above"))
    }

    /// The group a receive waits in: one the term made, or one waiting
    /// before it in a group a send has since loaded.
    fn group_of(&self, receive: &Blake2b256Hash) -> Result<Group, RSpaceError> {
        self.groups.get(receive).cloned().ok_or_else(|| {
            mismatch(format!(
                "the log names receive {receive}, which replay never made and no send found \
                 waiting"
            ))
        })
    }

    fn sizes_of(&self, receive: &Blake2b256Hash) -> ReceiveSizes {
        self.receive_sizes
            .get(receive)
            .cloned()
            .expect("a receive's sizes are recorded with its group")
    }

    /// The join groups on a channel, each with its waiting receives loaded.
    fn joins_on(
        &mut self,
        channel_hash: &Blake2b256Hash,
    ) -> Result<&mut HashSet<Group>, RSpaceError> {
        if !self.joins.contains_key(channel_hash) {
            let mut groups = HashSet::new();
            for channels in self.store.get_joins(self.channel(channel_hash)?) {
                let group: Group = channels.iter().map(hash).collect();
                for (joined_hash, joined) in group.iter().zip(channels) {
                    self.channels.entry(joined_hash.clone()).or_insert(joined);
                }
                self.receives_on(&group)?;
                groups.insert(group);
            }
            self.joins.insert(channel_hash.clone(), groups);
        }
        Ok(self.joins.get_mut(channel_hash).expect("loaded above"))
    }

    fn produce(&mut self, produce: &Produce) -> Result<Vec<SearchWork>, RSpaceError> {
        let sent_size = self.data_size(&produce.hash)?;
        let groups: Vec<Group> = self
            .joins_on(&produce.channel_hash)?
            .iter()
            .cloned()
            .collect();
        let mut charges = Vec::with_capacity(groups.len());
        for group in groups {
            let mut work = SearchWork::default();
            let mut totals = Vec::with_capacity(group.len());
            for channel_hash in &group {
                let (count, size) = self.totals(channel_hash)?;
                totals.push(if *channel_hash == produce.channel_hash {
                    (count + 1, size + sent_size)
                } else {
                    (count, size)
                });
            }
            let receives: Vec<(Blake2b256Hash, usize)> = self
                .receives
                .get(&group)
                .expect("every join group is loaded with its receives")
                .iter()
                .map(|(receive, count)| (receive.clone(), *count))
                .collect();
            for (receive, count) in receives {
                let sizes = self.sizes_of(&receive);
                for ((data, size), pattern_size) in totals.iter().zip(&sizes.patterns) {
                    work += SearchWork::of(*data, *size, *pattern_size, count);
                }
                if let Some(guard) = sizes.guard {
                    let combinations = SearchWork::combinations_of(totals.iter().map(|(c, _)| c));
                    let total_size = SearchWork::total_size_of(totals.iter().map(|(_, s)| s));
                    work += SearchWork::of_guard(combinations, total_size, guard, count);
                }
            }
            charges.push(work);
        }
        let waiting = self.data_on(&produce.channel_hash)?;
        *waiting.data.entry(produce.hash.clone()).or_default() += 1;
        waiting.count += 1;
        waiting.size += sent_size;
        Ok(charges)
    }

    fn consume(&mut self, consume: &Consume) -> Result<SearchWork, RSpaceError> {
        let group = self.group_of(&consume.hash)?;
        let mut work = SearchWork::default();
        let sizes = self.sizes_of(&consume.hash);
        let mut totals: Vec<(usize, usize)> = Vec::with_capacity(group.len());
        for (channel_hash, pattern_size) in group.iter().zip(&sizes.patterns) {
            let (count, size) = self.totals(channel_hash)?;
            work += SearchWork::of(count, size, *pattern_size, 1);
            totals.push((count, size));
        }
        if let Some(guard) = sizes.guard {
            let combinations = SearchWork::combinations_of(totals.iter().map(|(c, _)| c));
            let total_size = SearchWork::total_size_of(totals.iter().map(|(_, s)| s));
            work += SearchWork::of_guard(combinations, total_size, guard, 1);
        }
        *self
            .receives_on(&group)?
            .entry(consume.hash.clone())
            .or_default() += 1;
        for channel_hash in &group {
            self.joins_on(channel_hash)?.insert(group.clone());
        }
        Ok(work)
    }

    /// Removes what a COMM consumed. The participant logged last is the
    /// operation that found the match on arrival and so was never stored;
    /// every other participant was waiting and stays only if it persists.
    fn comm(&mut self, comm: &COMM) -> Result<(), RSpaceError> {
        let consume_position = self.latest.get(&comm.consume.hash).copied();
        let produce_positions: Vec<Option<usize>> = comm
            .produces
            .iter()
            .map(|produce| self.latest.get(&produce.hash).copied())
            .collect();
        let trigger = produce_positions
            .iter()
            .copied()
            .chain(std::iter::once(consume_position))
            .flatten()
            .max();
        let triggered = |position: Option<usize>| trigger.is_some() && position == trigger;

        if !comm.consume.persistent || triggered(consume_position) {
            let group = self.group_of(&comm.consume.hash)?;
            take(self.receives_on(&group)?, &comm.consume.hash, "receive")?;
        }
        for (produce, position) in comm.produces.iter().zip(produce_positions) {
            if !produce.persistent || triggered(position) {
                let size = self.data_size(&produce.hash)?;
                let waiting = self.data_on(&produce.channel_hash)?;
                take(&mut waiting.data, &produce.hash, "datum")?;
                waiting.count -= 1;
                waiting.size -= size;
            }
        }
        Ok(())
    }
}

fn take(
    waiting: &mut HashMap<Blake2b256Hash, usize>,
    hash: &Blake2b256Hash,
    what: &str,
) -> Result<(), RSpaceError> {
    match waiting.get_mut(hash) {
        Some(count) if *count > 1 => {
            *count -= 1;
            Ok(())
        }
        Some(_) => {
            waiting.remove(hash);
            Ok(())
        }
        None => Err(mismatch(format!(
            "a COMM takes {what} {hash}, which is not waiting at that point in the log"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUARD: GuardSize = GuardSize {
        size: 2,
        references: 3,
    };

    #[test]
    fn combinations_of_saturates_at_u64_max_on_pathological_product() {
        // A pathological guarded join across many channels, each with a
        // large but non-overflowing data count. The product would wrap a
        // `usize` on any host (even 64-bit) long before it saturates.
        // `combinations_of` must saturate to `u64::MAX` rather than wrap,
        // so the resulting charge cannot be bypassed by piling on data.
        let per_channel: usize = 1usize << 40;
        let counts = [per_channel; 4];
        let c = SearchWork::combinations_of(counts.iter());
        assert_eq!(c, Combinations(u64::MAX), "product saturates instead of wrapping");
    }

    #[test]
    fn combinations_of_empty_is_one_and_non_empty_is_the_product() {
        // Empty case: no channels → one combination (the zero-channel
        // combination). Degenerate but should return 1 so an unguarded
        // receive with no channels still prices correctly.
        assert_eq!(SearchWork::combinations_of(std::iter::empty::<&usize>()), Combinations(1));
        let counts = [3usize, 4, 5];
        assert_eq!(SearchWork::combinations_of(counts.iter()), Combinations(60));
    }

    #[test]
    fn total_size_of_saturates_at_u64_max() {
        let per_channel: usize = (u64::MAX / 2) as usize;
        let sizes = [per_channel; 4];
        let s = SearchWork::total_size_of(sizes.iter());
        assert_eq!(s, TotalSize(u64::MAX), "sum saturates instead of wrapping");
    }

    #[test]
    fn of_guard_saturates_when_combinations_overflow_the_bytes_product() {
        // Even with a modest guard, a saturated `combinations` input
        // must not wrap the bytes product: SearchWork.bytes should
        // saturate too.
        let work = SearchWork::of_guard(Combinations(u64::MAX), TotalSize(1_000), GUARD, 1);
        assert_eq!(work.candidates, u64::MAX);
        assert_eq!(work.bytes, u64::MAX);
    }

    #[test]
    fn of_guard_zero_combinations_is_zero_work() {
        // Any channel with no data makes the product zero, and the
        // guard is never evaluated.
        let work = SearchWork::of_guard(Combinations(0), TotalSize(0), GUARD, 1);
        assert_eq!(work.candidates, 0);
        assert_eq!(work.bytes, 0);
    }
}
