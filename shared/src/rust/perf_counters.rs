// Process-wide performance counters for the OPT-P optimization survey.
//
// The counters are gated behind the `perf-counters` cargo feature of this
// crate. With the feature OFF (the default), `count` and `add` are inlined
// empty functions, the storage does not exist, and a release build of a
// caller optimizes the call away: no atomics, no branches, no behaviour
// change. With the feature ON, each counter is a process-wide atomic that a
// workload reads through `snapshot` and clears through `reset`.
//
// The `Counter` enum and the read API (`get`, `snapshot`, `reset`) exist in
// both builds so that bench and workload code compiles the same way whether
// or not the feature is on; with the feature off they report zero.
//
// Sessions Q, R and S add call sites with `count(Counter::X, n)` (or the
// `perf_count!` macro), each in its own layer. The counter set beyond
// `ParseItem` (guard arrival/search decisions, datum and continuation
// clones with their byte counts, history reads, charges made, term_reflect,
// rule_attempt, price_call, source_compile, where_check) was added at the
// request of Sessions Q and S; this crate owns the enum, the call sites stay
// in their crates. `GuardEval` remains where Session Q placed it. This file
// publishes the API only and adds no call site, so the feature still changes
// nothing on its own.

use core::fmt;

/// The quantities the survey counts. Keep this list and `ALL` in step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Counter {
    /// Heap allocations made.
    AllocCount,
    /// Bytes requested from the allocator.
    AllocBytes,
    /// Bytes fed to a hash function.
    BytesHashed,
    /// Hot reads served from the tuple-space store. History reads are
    /// counted separately as `HistoryRead`.
    StoreRead,
    /// Writes into the tuple-space store.
    StoreWrite,
    /// Lock acquisitions (mutex or rwlock), successful.
    LockAcquire,
    /// Calls into the matcher (pattern match / check-commit).
    MatcherCall,
    /// Guard evaluations (where-clause conditions decided). Placed by
    /// Session Q in rspace++; distinct from the arrival/search decision
    /// counters below.
    GuardEval,
    /// Items produced or consumed by the parser.
    ParseItem,
    /// Guard decisions taken in the arrival pass.
    GuardArrival,
    /// Guard decisions taken in the search.
    GuardSearch,
    /// Datum clones.
    DatumClone,
    /// Bytes copied by datum clones.
    DatumCloneBytes,
    /// Continuation clones.
    ContClone,
    /// Bytes copied by continuation clones.
    ContCloneBytes,
    /// History reads (store reads that miss the hot layer).
    HistoryRead,
    /// Charges made against cost or a payer ledger.
    ChargeMade,
    /// Term reflections (reflect/reify of a quoted process).
    TermReflect,
    /// Rewrite-rule application attempts.
    RuleAttempt,
    /// Price computations (cost-of-work calls).
    PriceCall,
    /// Source compilations (parse-through-to-term of a source unit).
    SourceCompile,
    /// Where-condition checks (a where-clause's own evaluation).
    WhereCheck,
}

impl Counter {
    /// Every counter, in index order. `as usize` on a variant is its index.
    pub const ALL: [Counter; 22] = [
        Counter::AllocCount,
        Counter::AllocBytes,
        Counter::BytesHashed,
        Counter::StoreRead,
        Counter::StoreWrite,
        Counter::LockAcquire,
        Counter::MatcherCall,
        Counter::GuardEval,
        Counter::ParseItem,
        Counter::GuardArrival,
        Counter::GuardSearch,
        Counter::DatumClone,
        Counter::DatumCloneBytes,
        Counter::ContClone,
        Counter::ContCloneBytes,
        Counter::HistoryRead,
        Counter::ChargeMade,
        Counter::TermReflect,
        Counter::RuleAttempt,
        Counter::PriceCall,
        Counter::SourceCompile,
        Counter::WhereCheck,
    ];

    /// A short stable name, for ledger rows and report lines.
    pub const fn name(self) -> &'static str {
        match self {
            Counter::AllocCount => "alloc_count",
            Counter::AllocBytes => "alloc_bytes",
            Counter::BytesHashed => "bytes_hashed",
            Counter::StoreRead => "store_read",
            Counter::StoreWrite => "store_write",
            Counter::LockAcquire => "lock_acquire",
            Counter::MatcherCall => "matcher_call",
            Counter::GuardEval => "guard_eval",
            Counter::ParseItem => "parse_item",
            Counter::GuardArrival => "guard_arrival",
            Counter::GuardSearch => "guard_search",
            Counter::DatumClone => "datum_clone",
            Counter::DatumCloneBytes => "datum_clone_bytes",
            Counter::ContClone => "cont_clone",
            Counter::ContCloneBytes => "cont_clone_bytes",
            Counter::HistoryRead => "history_read",
            Counter::ChargeMade => "charge_made",
            Counter::TermReflect => "term_reflect",
            Counter::RuleAttempt => "rule_attempt",
            Counter::PriceCall => "price_call",
            Counter::SourceCompile => "source_compile",
            Counter::WhereCheck => "where_check",
        }
    }
}

impl fmt::Display for Counter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A reading of every counter, taken together. Index by `Counter as usize`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub values: [u64; Counter::ALL.len()],
}

impl Snapshot {
    pub fn get(&self, counter: Counter) -> u64 {
        self.values[counter as usize]
    }

    /// The per-counter difference `self - earlier`, saturating at zero.
    pub fn since(&self, earlier: &Snapshot) -> Snapshot {
        let mut values = [0u64; Counter::ALL.len()];
        for i in 0..values.len() {
            values[i] = self.values[i].saturating_sub(earlier.values[i]);
        }
        Snapshot { values }
    }

    /// Rows `(name, value)` in `Counter::ALL` order, for reporting.
    pub fn rows(&self) -> Vec<(&'static str, u64)> {
        Counter::ALL
            .iter()
            .map(|c| (c.name(), self.values[*c as usize]))
            .collect()
    }
}

#[cfg(feature = "perf-counters")]
mod imp {
    use super::{Counter, Snapshot};
    use std::sync::atomic::{AtomicU64, Ordering};

    static CELLS: [AtomicU64; Counter::ALL.len()] = {
        // One initializer per counter; keep the length in step with ALL.
        [
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
            AtomicU64::new(0),
        ]
    };

    #[inline]
    pub fn add(counter: Counter, n: u64) {
        CELLS[counter as usize].fetch_add(n, Ordering::Relaxed);
    }

    pub fn get(counter: Counter) -> u64 {
        CELLS[counter as usize].load(Ordering::Relaxed)
    }

    pub fn snapshot() -> Snapshot {
        let mut values = [0u64; Counter::ALL.len()];
        for (i, cell) in CELLS.iter().enumerate() {
            values[i] = cell.load(Ordering::Relaxed);
        }
        Snapshot { values }
    }

    pub fn reset() {
        for cell in CELLS.iter() {
            cell.store(0, Ordering::Relaxed);
        }
    }

    pub const fn enabled() -> bool {
        true
    }
}

#[cfg(not(feature = "perf-counters"))]
mod imp {
    use super::{Counter, Snapshot};

    #[inline(always)]
    pub fn add(_counter: Counter, _n: u64) {}

    #[inline(always)]
    pub fn get(_counter: Counter) -> u64 {
        0
    }

    #[inline(always)]
    pub fn snapshot() -> Snapshot {
        Snapshot::default()
    }

    #[inline(always)]
    pub fn reset() {}

    pub const fn enabled() -> bool {
        false
    }
}

/// Add `n` to a counter. With the feature off this is an inlined no-op.
#[inline(always)]
pub fn add(counter: Counter, n: u64) {
    imp::add(counter, n);
}

/// Add one to a counter.
#[inline(always)]
pub fn count(counter: Counter) {
    imp::add(counter, 1);
}

/// The current value of one counter (zero when the feature is off).
pub fn get(counter: Counter) -> u64 {
    imp::get(counter)
}

/// A reading of every counter (all zero when the feature is off).
pub fn snapshot() -> Snapshot {
    imp::snapshot()
}

/// Clear every counter (no-op when the feature is off).
pub fn reset() {
    imp::reset();
}

/// Whether the counters are compiled in. `false` in a default build.
pub const fn enabled() -> bool {
    imp::enabled()
}

/// `perf_count!(Counter::StoreRead)` adds one; `perf_count!(c, n)` adds `n`.
/// A thin wrapper over `count`/`add` so call sites read uniformly; it is the
/// same inlined no-op when the feature is off.
#[macro_export]
macro_rules! perf_count {
    ($counter:expr) => {
        $crate::rust::perf_counters::count($counter)
    };
    ($counter:expr, $n:expr) => {
        $crate::rust::perf_counters::add($counter, $n)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_indices_line_up() {
        for (i, c) in Counter::ALL.iter().enumerate() {
            assert_eq!(*c as usize, i);
            assert!(!c.name().is_empty());
        }
    }

    #[test]
    fn the_read_api_is_present_in_both_builds() {
        // Off: zeros and no-ops. On: add then read.
        reset();
        let before = snapshot();
        add(Counter::StoreRead, 3);
        count(Counter::StoreRead);
        let after = snapshot();
        let delta = after.since(&before);
        if enabled() {
            assert_eq!(delta.get(Counter::StoreRead), 4);
        } else {
            assert_eq!(delta.get(Counter::StoreRead), 0);
            assert_eq!(after, Snapshot::default());
        }
        reset();
    }
}
