// See rspace/src/main/scala/coop/rchain/rspace/SpaceMatcher.scala

use std::collections::{HashMap, HashSet};
use shared::rust::perf_counters as perf;

use super::r#match::Match;
use super::rspace_interface::ISpace;
use crate::rspace::internal::{
    ConsumeCandidate, Datum, IndexedData, ProduceCandidate, WaitingContinuation,
};
use crate::rspace::metrics_constants::{
    RSPACE_MATCHER_EXTRACT_FIRST_MATCH_CALLS_METRIC,
    RSPACE_MATCHER_EXTRACT_FIRST_MATCH_CANDIDATES_ITERATED_METRIC,
    RSPACE_MATCHER_EXTRACT_FIRST_MATCH_PAIR_CONSTRUCTION_NS_METRIC,
    RSPACE_MATCHER_EXTRACT_FIRST_MATCH_SUCCESS_METRIC, RSPACE_METRICS_SOURCE,
};

/// One datum that spatially matched a channel's pattern, as produced by a
/// single `Match::get` call at the start of the search.
struct MatchEntry<A: Clone> {
    /// Position of the matched datum in the caller's `IndexedData` slice.
    /// Used by the DFS to skip duplicate consumption on same-channel joins.
    data_idx: usize,
    datum: Datum<A>,
    removed_datum: A,
    datum_index: i32,
}

pub trait SpaceMatcher<C, P, A, K>: ISpace<C, P, A, K>
where
    C: Clone + std::hash::Hash + Eq + Send + Sync,
    P: Clone + Send + Sync,
    A: Clone + Send + Sync,
    K: Clone + Send + Sync,
{
    /// Searches for a combination of per-channel spatial matches whose
    /// `check_commit` predicate succeeds.
    ///
    /// Each `(channel, datum, pattern)` is probed by `Match::get` exactly
    /// once, up front, into a per-channel match list. The DFS then
    /// enumerates combinations of indices into those lists — pure index
    /// arithmetic + one `check_commit` call per full combination — so the
    /// matcher work the search actually performs is O(sum(count_i)),
    /// matching what `SearchWork::of` charges for the patterns, and the
    /// guard work scales with the product of per-channel match lists,
    /// matching what `SearchWork::of_guard` charges for the guard. The
    /// first-match fast path falls out naturally for unguarded receives:
    /// the default-true `check_commit` accepts the first full combination.
    ///
    /// `channel_to_indexed_data` is read but never mutated. On success the
    /// returned candidates carry the `datum_index` the caller needs to
    /// remove from the store.
    fn extract_data_candidates<F>(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channel_pattern_pairs: &[(C, P)],
        channel_to_indexed_data: &HashMap<C, IndexedData<A>>,
        check_commit: F,
    ) -> Option<Vec<ConsumeCandidate<C, A>>>
    where
        F: Fn(&[A]) -> bool,
    {
        self.extract_data_candidates_using(
            matcher,
            channel_pattern_pairs,
            channel_to_indexed_data,
            None,
            check_commit,
        )
    }

    fn extract_data_candidates_using<F>(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channel_pattern_pairs: &[(C, P)],
        channel_to_indexed_data: &HashMap<C, IndexedData<A>>,
        required_datum_index: Option<i32>,
        check_commit: F,
    ) -> Option<Vec<ConsumeCandidate<C, A>>>
    where
        F: Fn(&[A]) -> bool,
    {
        // Precompute per-channel match lists. Any channel whose list is
        // empty short-circuits the whole search — no combination can
        // succeed. One `matcher.get` call per `(channel, datum, pattern)`,
        // metrics counter below reports exactly that count.
        let match_start = std::time::Instant::now();
        let mut probes: u64 = 0;
        let mut per_channel: Vec<Vec<MatchEntry<A>>> =
            Vec::with_capacity(channel_pattern_pairs.len());
        for (channel, pattern) in channel_pattern_pairs {
            let data = channel_to_indexed_data.get(channel)?;
            let mut matches: Vec<MatchEntry<A>> = Vec::new();
            for (data_idx, (datum, data_index)) in data.iter().enumerate() {
                probes += 1;
                // Probe by reference — no whole-pattern/whole-datum clone per attempt.
                if let Some(mat) = matcher.get(pattern, &datum.a) {
                    perf::count(perf::Counter::DatumClone);
                    perf::add(perf::Counter::DatumCloneBytes, datum.size as u64);
                    matches.push(MatchEntry {
                        data_idx,
                        datum: Datum {
                            a: mat,
                            persist: datum.persist,
                            source: datum.source.clone(),
                            size: datum.size,
                        },
                        removed_datum: datum.a.clone(),
                        datum_index: *data_index,
                    });
                }
            }
            if matches.is_empty() {
                perf::add(perf::Counter::MatcherCall, probes);
                metrics::counter!("rspace.matcher.get_calls", "source" => "rspace")
                    .increment(probes);
                metrics::counter!("rspace.matcher.fold_match_ns", "source" => "rspace")
                    .increment(match_start.elapsed().as_nanos() as u64);
                return None;
            }
            per_channel.push(matches);
        }
        perf::add(perf::Counter::MatcherCall, probes);
        metrics::counter!("rspace.matcher.get_calls", "source" => "rspace").increment(probes);
        metrics::counter!("rspace.matcher.fold_match_ns", "source" => "rspace")
            .increment(match_start.elapsed().as_nanos() as u64);

        // DFS over match-list indices. The matcher is not invoked here.
        let mut acc: Vec<usize> = Vec::with_capacity(channel_pattern_pairs.len());
        // Used-index tracking makes same-channel joins correct without
        // mutating `channel_to_indexed_data`. Entry is `(channel, datum_idx)`
        // where `datum_idx` is the position in the caller's original data
        // vector (same as `MatchEntry::data_idx`). A persistent datum can
        // be reused across binds of the same channel, so it is never
        // inserted into `used`.
        let mut used: HashSet<(C, usize)> = HashSet::new();
        if dfs_over_matches(
            channel_pattern_pairs,
            &per_channel,
            required_datum_index,
            &check_commit,
            0,
            &mut used,
            &mut acc,
        ) {
            let candidates: Vec<ConsumeCandidate<C, A>> = acc
                .iter()
                .enumerate()
                .map(|(idx, &match_idx)| {
                    let entry = &per_channel[idx][match_idx];
                    let (channel, _) = &channel_pattern_pairs[idx];
                    perf::add(perf::Counter::DatumClone, 2);
                    perf::add(perf::Counter::DatumCloneBytes, 2 * entry.datum.size as u64);
                    ConsumeCandidate {
                        channel: channel.clone(),
                        datum: entry.datum.clone(),
                        removed_datum: entry.removed_datum.clone(),
                        datum_index: entry.datum_index,
                    }
                })
                .collect();
            Some(candidates)
        } else {
            None
        }
    }

fn heeds_starved_mark(&self) -> bool { true }

    fn send_must_be_used(&self) -> bool { true }

        fn extract_first_match(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channels: Vec<C>,
        match_candidates: Vec<(std::sync::Arc<WaitingContinuation<P, K>>, i32)>,
        channel_to_index_data: HashMap<C, IndexedData<A>>,
    ) -> Option<ProduceCandidate<C, P, A, K>> {
        metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        for (cont, index) in &match_candidates {
            metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_CANDIDATES_ITERATED_METRIC, "source" => RSPACE_METRICS_SOURCE)
                .increment(1);
            if self.heeds_starved_mark() && !matcher.admits_waiting(&cont.continuation) {
                continue;
            }
            let __pair_start = std::time::Instant::now();
            let channel_pattern_pairs: Vec<(C, P)> = channels
                .iter()
                .cloned()
                .zip(cont.patterns.iter().cloned())
                .collect();
            metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_PAIR_CONSTRUCTION_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
                .increment(__pair_start.elapsed().as_nanos() as u64);

            // The commit predicate fires AFTER every channel has produced a
            // spatial match. It gates `where`-clause guards and participates
            // in the DFS so a guard-fail backtracks to the next datum
            // combination rather than silently blocking (fix for #1049).
            let data_candidates = self.extract_data_candidates_using(
                matcher,
                &channel_pattern_pairs,
                &channel_to_index_data,
                self.send_must_be_used().then_some(ARRIVING_DATUM_INDEX),
                |matched| {
                    if cont.guard_size.is_some() {
                        perf::count(perf::Counter::GuardEval);
                        perf::count(perf::Counter::GuardSearch);
                    }
                    matcher.check_commit(&cont.continuation, matched)
                },
            );

            if let Some(data_candidates) = data_candidates {
                metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_SUCCESS_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                return Some(ProduceCandidate {
                    channels,
                    // Deref-clone the inner continuation only on a successful
                    // match — failed probes never deep-clone.
                    continuation: {
                        perf::count(perf::Counter::ContClone);
                        (**cont).clone()
                    },
                    continuation_index: *index,
                    data_candidates,
                });
            }
        }
        None
    }
}

pub const ARRIVING_DATUM_INDEX: i32 = -1;

/// DFS over the Cartesian product of precomputed per-channel match lists.
/// Does not invoke the matcher — just iterates indices and evaluates
/// `check_commit` at the leaf. Same-channel joins are handled by the
/// `used` set, which blocks the same non-persistent datum from being
/// consumed by two binds of the same channel.
fn dfs_over_matches<C, A, F>(
    channel_pattern_pairs: &[(C, impl Sized)],
    per_channel: &[Vec<MatchEntry<A>>],
    required_datum_index: Option<i32>,
    check_commit: &F,
    idx: usize,
    used: &mut HashSet<(C, usize)>,
    acc: &mut Vec<usize>,
) -> bool
where
    C: Clone + std::hash::Hash + Eq,
    A: Clone,
    F: Fn(&[A]) -> bool,
{
    if idx == channel_pattern_pairs.len() {
        if let Some(required) = required_datum_index {
            let uses_it = acc
                .iter()
                .enumerate()
                .any(|(i, &match_idx)| per_channel[i][match_idx].datum_index == required);
            if !uses_it {
                return false;
            }
        }
        let matched: Vec<A> = acc
            .iter()
            .enumerate()
            .map(|(i, &match_idx)| {
                perf::count(perf::Counter::DatumClone);
                perf::add(
                    perf::Counter::DatumCloneBytes,
                    per_channel[i][match_idx].datum.size as u64,
                );
                per_channel[i][match_idx].datum.a.clone()
            })
            .collect();
        perf::count(perf::Counter::MatcherCall);
        return check_commit(&matched);
    }
    let (channel, _) = &channel_pattern_pairs[idx];
    for (match_idx, entry) in per_channel[idx].iter().enumerate() {
        // A non-persistent datum already consumed by an earlier bind on
        // the same channel cannot be consumed again. Persistent datums
        // are not tracked — they can appear in multiple binds.
        if !entry.datum.persist && used.contains(&(channel.clone(), entry.data_idx)) {
            continue;
        }
        let mark = if !entry.datum.persist {
            used.insert((channel.clone(), entry.data_idx));
            true
        } else {
            false
        };
        acc.push(match_idx);
        if dfs_over_matches(
            channel_pattern_pairs,
            per_channel,
            required_datum_index,
            check_commit,
            idx + 1,
            used,
            acc,
        ) {
            return true;
        }
        acc.pop();
        if mark {
            used.remove(&(channel.clone(), entry.data_idx));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashMap};
    use std::sync::Arc;

    use serde::{Deserialize, Serialize};

    use super::SpaceMatcher;
    use crate::rspace::internal::{Datum, WaitingContinuation};
    use crate::rspace::r#match::Match;
    use crate::rspace::rspace::RSpace;
    use crate::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use crate::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use crate::rspace::trace::event::Consume;

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    enum Pattern {
        #[default]
        Any,
        Exactly(String),
    }

    struct PatternMatch;

    impl Match<Pattern, String, String> for PatternMatch {
        fn pattern_size(&self, _: &Pattern) -> usize { 1 }

        fn data_size(&self, a: &String) -> usize { a.len() }

        fn get(&self, pattern: &Pattern, a: &String) -> Option<String> {
            match pattern {
                Pattern::Any => Some(a.clone()),
                Pattern::Exactly(expected) => (expected == a).then(|| a.clone()),
            }
        }
    }

    fn continuation(
        channels: &[String],
        patterns: Vec<Pattern>,
        body: &str,
    ) -> Arc<WaitingContinuation<Pattern, String>> {
        let body = body.to_string();
        Arc::new(WaitingContinuation {
            source: Consume::create(&channels.to_vec(), &patterns, &body, false),
            pattern_sizes: vec![1; patterns.len()],
            guard_size: None,
            patterns,
            continuation: body,
            persist: false,
            peeks: BTreeSet::new(),
        })
    }

    fn datum(channel: &str, value: &str) -> Arc<Datum<String>> {
        Arc::new(Datum::create(&channel.to_string(), value.to_string(), false, value.len()))
    }

    #[tokio::test]
    async fn a_candidate_that_fails_after_matching_one_channel_twice_leaves_its_data_for_the_next()
    {
        let mut kvm = InMemoryStoreManager::new();
        let space: RSpace<String, Pattern, String, String> =
            RSpace::create(kvm.r_space_stores().await.unwrap(), Arc::new(Box::new(PatternMatch)))
                .unwrap();
        let matcher: Box<dyn Match<Pattern, String, String>> = Box::new(PatternMatch);

        let channels = vec!["a".to_string(), "a".to_string(), "b".to_string()];
        let first = Pattern::Exactly("1".to_string());
        let second = Pattern::Exactly("2".to_string());
        let candidates = vec![
            (continuation(&channels, vec![Pattern::Any, Pattern::Any, first], "first"), 0),
            (continuation(&channels, vec![Pattern::Any, Pattern::Any, second], "second"), 1),
        ];
        let data = HashMap::from([
            ("a".to_string(), vec![(datum("a", "x"), 0), (datum("a", "y"), 1)]),
            ("b".to_string(), vec![(datum("b", "2"), super::ARRIVING_DATUM_INDEX)]),
        ]);

        let matched = space.extract_first_match(&matcher, channels, candidates, data);

        assert_eq!(
            matched.map(|candidate| candidate.continuation.continuation),
            Some("second".to_string())
        );
    }

    #[tokio::test]
    async fn dfs_backtracks_through_multiple_datums_on_same_channel_for_guarded_receive() {
        // DFS has to reach the second matching datum on channel `c` even
        // though the first one spatially matches. Covers the #1049 fix
        // at the `extract_data_candidates` level without going through
        // the full RSpace produce/consume path.
        let mut kvm = InMemoryStoreManager::new();
        let space: RSpace<String, Pattern, String, String> =
            RSpace::create(kvm.r_space_stores().await.unwrap(), Arc::new(Box::new(PatternMatch)))
                .unwrap();
        let matcher: Box<dyn Match<Pattern, String, String>> = Box::new(PatternMatch);

        let pairs = vec![("c".to_string(), Pattern::Any)];
        let data = HashMap::from([("c".to_string(), vec![
            (datum("c", "reject"), 0),
            (datum("c", "reject"), 1),
            (datum("c", "accept"), 2),
        ])]);

        let result = space.extract_data_candidates(&matcher, &pairs, &data, |matched| {
            matched.first().map(|v| v == "accept").unwrap_or(false)
        });

        assert!(result.is_some(), "DFS reached the accepting datum");
        let candidates = result.unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].datum.a, "accept");
        assert_eq!(candidates[0].datum_index, 2);
    }

    #[tokio::test]
    async fn dfs_admits_one_persistent_datum_for_two_binds_on_one_channel() {
        // Session Q finding (OPT-P item 4): the search does not track a
        // persistent datum in its `used` set, so two binds on one channel
        // can both take the single persistent datum. The guard pass refuses
        // this candidate (see guard_pass::is_candidate), so it is never
        // priced — yet the search commits it.
        let mut kvm = InMemoryStoreManager::new();
        let space: RSpace<String, Pattern, String, String> =
            RSpace::create(kvm.r_space_stores().await.unwrap(), Arc::new(Box::new(PatternMatch)))
                .unwrap();
        let matcher: Box<dyn Match<Pattern, String, String>> = Box::new(PatternMatch);

        // Two binds on the one channel `c`.
        let pairs = vec![("c".to_string(), Pattern::Any), ("c".to_string(), Pattern::Any)];
        let takes_both = |m: &[String]| m.len() == 2 && m.iter().all(|v| v == "p");

        // A single PERSISTENT datum: the search takes it for both binds.
        let persistent = Arc::new(Datum::create(&"c".to_string(), "p".to_string(), true, 1));
        let data = HashMap::from([("c".to_string(), vec![(persistent, 0)])]);
        let got = space.extract_data_candidates(&matcher, &pairs, &data, takes_both);
        assert!(got.is_some(), "the search commits two binds on the one persistent datum");

        // A single NON-persistent datum: the `used` set blocks the second bind.
        let ephemeral = Arc::new(Datum::create(&"c".to_string(), "p".to_string(), false, 1));
        let data = HashMap::from([("c".to_string(), vec![(ephemeral, 0)])]);
        let none = space.extract_data_candidates(&matcher, &pairs, &data, takes_both);
        assert!(none.is_none(), "a non-persistent datum cannot fill both binds");
    }

    #[tokio::test]
    async fn dfs_returns_none_when_no_datum_on_a_channel_matches() {
        // Any channel with no matching datum short-circuits the search —
        // this is the fast path that keeps unguarded joins with a dead
        // channel at O(sum(count_i)) rather than O(product).
        let mut kvm = InMemoryStoreManager::new();
        let space: RSpace<String, Pattern, String, String> =
            RSpace::create(kvm.r_space_stores().await.unwrap(), Arc::new(Box::new(PatternMatch)))
                .unwrap();
        let matcher: Box<dyn Match<Pattern, String, String>> = Box::new(PatternMatch);

        let pairs = vec![
            ("a".to_string(), Pattern::Any),
            ("b".to_string(), Pattern::Exactly("will-never-match".to_string())),
        ];
        let data = HashMap::from([
            ("a".to_string(), vec![(datum("a", "x"), 0)]),
            ("b".to_string(), vec![(datum("b", "y"), 0)]),
        ]);

        let result: Option<Vec<_>> =
            space.extract_data_candidates(&matcher, &pairs, &data, |_| true);
        assert!(result.is_none());
    }

    #[tokio::test]
    async fn matcher_get_is_called_once_per_channel_datum_pattern() {
        // Pattern work is priced per channel once by `SearchWork::of`, so
        // the DFS must not re-probe the matcher as it enumerates
        // combinations. We instrument the matcher to count calls, run a
        // 2-channel join that forces full backtracking (guard always
        // false), and assert the matcher was called exactly
        // sum(data_len per channel) times — not sum * product.
        use std::sync::atomic::{AtomicU64, Ordering};

        struct CountingMatch(Arc<AtomicU64>);

        impl Match<Pattern, String, String> for CountingMatch {
            fn pattern_size(&self, _: &Pattern) -> usize { 1 }

            fn data_size(&self, a: &String) -> usize { a.len() }

            fn get(&self, pattern: &Pattern, a: &String) -> Option<String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                match pattern {
                    Pattern::Any => Some(a.clone()),
                    Pattern::Exactly(expected) => (expected == a).then(|| a.clone()),
                }
            }
        }

        let calls = Arc::new(AtomicU64::new(0));
        let mut kvm = InMemoryStoreManager::new();
        let space: RSpace<String, Pattern, String, String> = RSpace::create(
            kvm.r_space_stores().await.unwrap(),
            Arc::new(Box::new(CountingMatch(calls.clone()))),
        )
        .unwrap();
        let matcher: Box<dyn Match<Pattern, String, String>> =
            Box::new(CountingMatch(calls.clone()));

        let data_per_channel = 10usize;
        let pairs = vec![("a".to_string(), Pattern::Any), ("b".to_string(), Pattern::Any)];
        let data = HashMap::from([
            (
                "a".to_string(),
                (0..data_per_channel)
                    .map(|i| (datum("a", &format!("a-{i}")), i as i32))
                    .collect::<Vec<_>>(),
            ),
            (
                "b".to_string(),
                (0..data_per_channel)
                    .map(|i| (datum("b", &format!("b-{i}")), i as i32))
                    .collect::<Vec<_>>(),
            ),
        ]);

        let _ = space.extract_data_candidates(&matcher, &pairs, &data, |_| false);

        // Expected: `data_per_channel` matcher calls per channel, twice
        // for the two channels — not 2 * data_per_channel^2 as the
        // old DFS would have incurred.
        let expected = (2 * data_per_channel) as u64;
        let actual = calls.load(Ordering::SeqCst);
        assert_eq!(
            actual, expected,
            "matcher was called {actual} times for a 2x{data_per_channel} join; should be \
             {expected} (one probe per channel-datum pair)"
        );
    }
}
