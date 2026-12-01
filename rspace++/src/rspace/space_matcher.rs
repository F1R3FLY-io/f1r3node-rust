// See rspace/src/main/scala/coop/rchain/rspace/SpaceMatcher.scala

use std::collections::HashMap;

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

pub trait SpaceMatcher<C, P, A, K>: ISpace<C, P, A, K>
where
    C: Clone + std::hash::Hash + Eq + Send + Sync,
    P: Clone + Send + Sync,
    A: Clone + Send + Sync,
    K: Clone + Send + Sync,
{
    /// Searches for a combination of per-channel spatial matches whose
    /// `check_commit` predicate succeeds. Enumeration is DFS across
    /// channels: each channel tries its datums in order, and on commit-fail
    /// the search backtracks to the next datum for the latest channel. The
    /// first-match fast path falls out naturally for unguarded receives, as
    /// `check_commit` is always true there (see `Match::check_commit`).
    ///
    /// On success, `channel_to_indexed_data` is left with the matched data
    /// removed and `rollback` records the pre-call state for each mutated
    /// channel so the caller can undo. On failure, the map is restored to
    /// its pre-call state and `rollback` is left empty.
    fn extract_data_candidates_rollback<F>(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channel_pattern_pairs: &[(C, P)],
        channel_to_indexed_data: &mut HashMap<C, IndexedData<A>>,
        rollback: &mut Vec<(C, IndexedData<A>)>,
        check_commit: F,
    ) -> Option<Vec<ConsumeCandidate<C, A>>>
    where
        F: Fn(&[A]) -> bool,
    {
        // Short-circuit: if any channel in isolation has no datum matching
        // its pattern, no combination can succeed. Keeps failing receives
        // at O(sum(count_i)) work instead of degenerating to O(product) as
        // the DFS enumerates combinations only to discover there was never
        // going to be a match on one of the channels.
        for (channel, pattern) in channel_pattern_pairs {
            let data = channel_to_indexed_data.get(channel)?;
            if !data
                .iter()
                .any(|(datum, _)| matcher.get(pattern, &datum.a).is_some())
            {
                return None;
            }
        }

        let mut acc: Vec<ConsumeCandidate<C, A>> = Vec::with_capacity(channel_pattern_pairs.len());
        if self.dfs_candidate_combination(
            matcher,
            channel_pattern_pairs,
            channel_to_indexed_data,
            rollback,
            &check_commit,
            0,
            &mut acc,
        ) {
            Some(acc)
        } else {
            debug_assert!(rollback.is_empty(), "failed DFS must leave rollback empty");
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dfs_candidate_combination<F>(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channel_pattern_pairs: &[(C, P)],
        channel_to_indexed_data: &mut HashMap<C, IndexedData<A>>,
        rollback: &mut Vec<(C, IndexedData<A>)>,
        check_commit: &F,
        idx: usize,
        acc: &mut Vec<ConsumeCandidate<C, A>>,
    ) -> bool
    where
        F: Fn(&[A]) -> bool,
    {
        if idx == channel_pattern_pairs.len() {
            let matched: Vec<A> = acc.iter().map(|c| c.datum.a.clone()).collect();
            return check_commit(&matched);
        }
        let (channel, pattern) = &channel_pattern_pairs[idx];

        // Snapshot this channel's current data (which already reflects any
        // consumption by earlier channels in `channel_pattern_pairs`). We
        // iterate it and never mutate the snapshot itself; mutations go
        // into `channel_to_indexed_data`, and are undone before we return
        // false.
        let data: IndexedData<A> = match channel_to_indexed_data.get(channel) {
            Some(d) => d.clone(),
            None => return false,
        };

        let rollback_mark = rollback.len();
        // Original pre-call state for THIS channel at THIS DFS level. Saved
        // once, on the first mutation we push through this channel at this
        // level, and used to restore before returning false.
        let mut saved_original: Option<IndexedData<A>> = None;
        let match_start = std::time::Instant::now();
        let mut attempts: u64 = 0;

        for (data_idx, (datum, data_index)) in data.iter().enumerate() {
            attempts += 1;
            // Probe by reference — no whole-pattern/whole-datum clone per attempt.
            let Some(mat) = matcher.get(pattern, &datum.a) else {
                continue;
            };

            let remaining: IndexedData<A> = if datum.persist {
                data.clone()
            } else {
                let mut r = Vec::with_capacity(data.len().saturating_sub(1));
                r.extend_from_slice(&data[..data_idx]);
                r.extend_from_slice(&data[data_idx + 1..]);
                r
            };

            let candidate = ConsumeCandidate {
                channel: channel.clone(),
                datum: Datum {
                    a: mat,
                    persist: datum.persist,
                    source: datum.source.clone(),
                    size: datum.size,
                },
                removed_datum: datum.a.clone(),
                datum_index: *data_index,
            };

            if saved_original.is_none() {
                // First mutation at this DFS level for this channel: capture
                // the original for both our local restore-on-fail and the
                // caller's rollback.
                if let Some(original) = channel_to_indexed_data.insert(channel.clone(), remaining) {
                    saved_original = Some(original.clone());
                    rollback.push((channel.clone(), original));
                }
            } else {
                // Subsequent try at this level: overwrite in place without
                // appending to rollback (the first entry already names the
                // pre-call state).
                channel_to_indexed_data.insert(channel.clone(), remaining);
            }

            acc.push(candidate);
            if self.dfs_candidate_combination(
                matcher,
                channel_pattern_pairs,
                channel_to_indexed_data,
                rollback,
                check_commit,
                idx + 1,
                acc,
            ) {
                metrics::counter!("rspace.matcher.get_calls", "source" => "rspace")
                    .increment(attempts);
                metrics::counter!("rspace.matcher.fold_match_ns", "source" => "rspace")
                    .increment(match_start.elapsed().as_nanos() as u64);
                return true;
            }
            acc.pop();
        }

        metrics::counter!("rspace.matcher.get_calls", "source" => "rspace").increment(attempts);
        metrics::counter!("rspace.matcher.fold_match_ns", "source" => "rspace")
            .increment(match_start.elapsed().as_nanos() as u64);

        // All datum choices for this channel failed. Restore this channel
        // to its pre-call state and drop the single rollback entry we added
        // at this level (if any).
        if let Some(original) = saved_original {
            channel_to_indexed_data.insert(channel.clone(), original);
            rollback.truncate(rollback_mark);
        }
        false
    }

    /// Non-rollback version for consume path (no speculative matching).
    fn extract_data_candidates<F>(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channel_pattern_pairs: &[(C, P)],
        channel_to_indexed_data: &mut HashMap<C, IndexedData<A>>,
        check_commit: F,
    ) -> Option<Vec<ConsumeCandidate<C, A>>>
    where
        F: Fn(&[A]) -> bool,
    {
        let mut rollback = Vec::new();
        self.extract_data_candidates_rollback(
            matcher,
            channel_pattern_pairs,
            channel_to_indexed_data,
            &mut rollback,
            check_commit,
        )
    }

    fn extract_first_match(
        &self,
        matcher: &Box<dyn Match<P, A, K>>,
        channels: Vec<C>,
        match_candidates: Vec<(std::sync::Arc<WaitingContinuation<P, K>>, i32)>,
        mut channel_to_index_data: HashMap<C, IndexedData<A>>,
    ) -> Option<ProduceCandidate<C, P, A, K>> {
        metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);
        for (cont, index) in &match_candidates {
            metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_CANDIDATES_ITERATED_METRIC, "source" => RSPACE_METRICS_SOURCE)
                .increment(1);
            let __pair_start = std::time::Instant::now();
            let channel_pattern_pairs: Vec<(C, P)> = channels
                .iter()
                .cloned()
                .zip(cont.patterns.iter().cloned())
                .collect();
            metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_PAIR_CONSTRUCTION_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
                .increment(__pair_start.elapsed().as_nanos() as u64);

            let mut rollback = Vec::new();
            // The commit predicate fires AFTER every channel has produced a
            // spatial match. It gates `where`-clause guards and participates
            // in the DFS so a guard-fail backtracks to the next datum
            // combination rather than silently blocking (fix for #1049).
            let data_candidates = self.extract_data_candidates_rollback(
                matcher,
                &channel_pattern_pairs,
                &mut channel_to_index_data,
                &mut rollback,
                |matched| matcher.check_commit(&cont.continuation, matched),
            );

            if let Some(data_candidates) = data_candidates {
                metrics::counter!(RSPACE_MATCHER_EXTRACT_FIRST_MATCH_SUCCESS_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(1);
                return Some(ProduceCandidate {
                    channels,
                    // Deref-clone the inner continuation only on a successful
                    // match — failed probes never deep-clone.
                    continuation: (**cont).clone(),
                    continuation_index: *index,
                    data_candidates,
                });
            }

            // DFS already restored the map to pre-call state on failure, so
            // `rollback` is empty here — but call `restore` anyway for
            // forward compatibility with callers that may want to inspect
            // partial progress in the future.
            restore(&mut channel_to_index_data, rollback);
        }
        None
    }
}

/// Undoes speculative matches newest first, so a channel matched more than
/// once ends at the state it had before the first match.
fn restore<C: std::hash::Hash + Eq, D>(
    channel_to_index_data: &mut HashMap<C, Vec<D>>,
    rollback: Vec<(C, Vec<D>)>,
) {
    for (channel, original) in rollback.into_iter().rev() {
        channel_to_index_data.insert(channel, original);
    }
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
            ("b".to_string(), vec![(datum("b", "2"), 0)]),
        ]);

        let matched = space.extract_first_match(&matcher, channels, candidates, data);

        assert_eq!(
            matched.map(|candidate| candidate.continuation.continuation),
            Some("second".to_string())
        );
    }
}
