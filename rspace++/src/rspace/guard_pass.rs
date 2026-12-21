use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::internal::Datum;
use super::r#match::Match;
use shared::rust::perf_counters as perf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardVerdict {
    Holds,
    DoesNotHold,
    Undecided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardWork {
    pub verdict: GuardVerdict,
    pub phlo: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub candidates: usize,
    pub phlo: i64,
    pub starved: bool,
}

pub const UNBOUNDED: Option<i64> = None;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardBudget {
    NotAnArrival,
    Unbounded,
    Phlo(i64),
}

struct Matched<A> {
    hash: Blake2b256Hash,
    index: usize,
    value: A,
}

pub fn pass<P, A: Clone, K, C: PartialEq>(
    matcher: &dyn Match<P, A, K>,
    channels: &[C],
    patterns: &[P],
    continuation: &K,
    data: &[Vec<&Datum<A>>],
    arrived: Option<(&C, &Blake2b256Hash)>,
    budget: Option<i64>,
) -> Option<Outcome> {
    if !matcher.charges_guard(continuation) {
        return None;
    }
    let mut outcome = Outcome {
        candidates: 0,
        phlo: 0,
        starved: false,
    };
    if channels.len() != patterns.len() || channels.len() != data.len() || channels.is_empty() {
        return Some(outcome);
    }
    let per_bind: Vec<Vec<Matched<A>>> = patterns
        .iter()
        .zip(data)
        .map(|(pattern, on_channel)| {
            perf::add(perf::Counter::MatcherCall, on_channel.len() as u64);
            let mut matched: Vec<Matched<A>> = on_channel
                .iter()
                .enumerate()
                .filter_map(|(index, datum)| {
                    matcher.get(pattern, &datum.a).map(|value| Matched {
                        hash: datum.source.hash.clone(),
                        index,
                        value,
                    })
                })
                .collect();
            matched.sort_by(|a, b| a.hash.cmp(&b.hash).then(a.index.cmp(&b.index)));
            matched
        })
        .collect();
    if per_bind.iter().any(Vec::is_empty) {
        return Some(outcome);
    }
    let budget = budget.map(|phlo| phlo.max(0));
    let mut choice = vec![0usize; per_bind.len()];
    loop {
        if is_candidate(channels, &per_bind, &choice, arrived) {
            let values: Vec<A> = choice
                .iter()
                .zip(&per_bind)
                .map(|(&at, bind)| bind[at].value.clone())
                .collect();
            let left = budget.map_or(i64::MAX, |phlo| phlo.saturating_sub(outcome.phlo));
            let Some(work) = matcher.guard_work(continuation, &values, left) else {
                return Some(outcome);
            };
            perf::count(perf::Counter::GuardEval);
            perf::count(perf::Counter::GuardArrival);
            outcome.candidates += 1;
            outcome.phlo = outcome.phlo.saturating_add(work.phlo.clamp(0, left));
            if work.verdict == GuardVerdict::Undecided {
                outcome.starved = true;
                return Some(outcome);
            }
        }
        if !advance(&mut choice, &per_bind) {
            return Some(outcome);
        }
    }
}

fn is_candidate<A, C: PartialEq>(
    channels: &[C],
    per_bind: &[Vec<Matched<A>>],
    choice: &[usize],
    arrived: Option<(&C, &Blake2b256Hash)>,
) -> bool {
    let picked = |bind: usize| &per_bind[bind][choice[bind]];
    let distinct = (0..choice.len()).all(|i| {
        (0..i).all(|j| channels[i] != channels[j] || picked(i).index != picked(j).index)
    });
    let new = match arrived {
        None => true,
        Some((channel, hash)) => {
            (0..choice.len()).any(|i| &channels[i] == channel && &picked(i).hash == hash)
        }
    };
    distinct && new
}

fn advance<A>(choice: &mut [usize], per_bind: &[Vec<Matched<A>>]) -> bool {
    for bind in (0..choice.len()).rev() {
        if choice[bind] + 1 < per_bind[bind].len() {
            choice[bind] += 1;
            return true;
        }
        choice[bind] = 0;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn on(data: &[Datum<i64>]) -> Vec<&Datum<i64>> { data.iter().collect() }
    use crate::rspace::trace::event::Produce;

    struct Toy {
        each: i64,
        seen: Mutex<Vec<Vec<i64>>>,
    }

    impl Toy {
        fn costing(each: i64) -> Toy {
            Toy {
                each,
                seen: Mutex::new(Vec::new()),
            }
        }

        fn seen(&self) -> Vec<Vec<i64>> { self.seen.lock().unwrap().clone() }
    }

    impl Match<i64, i64, Option<i64>> for Toy {
        fn get(&self, pattern: &i64, datum: &i64) -> Option<i64> {
            (datum >= pattern).then_some(*datum)
        }

        fn pattern_size(&self, _: &i64) -> usize { 1 }

        fn data_size(&self, _: &i64) -> usize { 1 }

        fn charges_guard(&self, threshold: &Option<i64>) -> bool { threshold.is_some() }

        fn guard_work(
            &self,
            threshold: &Option<i64>,
            matched: &[i64],
            budget: i64,
        ) -> Option<GuardWork> {
            let threshold = (*threshold)?;
            if budget < self.each {
                return Some(GuardWork {
                    verdict: GuardVerdict::Undecided,
                    phlo: budget,
                });
            }
            self.seen.lock().unwrap().push(matched.to_vec());
            let verdict = if matched.iter().sum::<i64>() > threshold {
                GuardVerdict::Holds
            } else {
                GuardVerdict::DoesNotHold
            };
            Some(GuardWork {
                verdict,
                phlo: self.each,
            })
        }
    }

    fn hash(byte: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![byte; 32]) }

    fn datum(value: i64, byte: u8) -> Datum<i64> {
        Datum {
            a: value,
            persist: false,
            source: Produce::new(hash(0), hash(byte), false),
            size: 1,
        }
    }

    const GUARDED: Option<i64> = Some(0);

    #[test]
    fn a_receive_without_a_charged_guard_does_no_pass() {
        let toy = Toy::costing(1);
        let data = [datum(1, 1)];
        assert_eq!(pass(&toy, &["c"], &[0], &None, &[on(&data)], None, UNBOUNDED), None);
        assert!(toy.seen().is_empty());
    }

    #[test]
    fn the_pass_refuses_two_binds_on_one_channel_taking_the_same_datum() {
        // Session Q finding (OPT-P item 4): `is_candidate` requires distinct
        // datum indices for binds on the same channel, so it refuses the
        // candidate that the search (`space_matcher::dfs_over_matches`)
        // admits for a persistent datum. Because pricing happens only in the
        // pass, a candidate the pass refuses is never charged for its guard.
        let m = |index: usize| Matched { hash: hash(1), index, value: 1i64 };
        let channels = ["c", "c"];
        // Both binds take datum index 0 on channel c: refused by the pass.
        let same = vec![vec![m(0)], vec![m(0)]];
        assert!(
            !is_candidate(&channels, &same, &[0, 0], None),
            "the pass refuses two binds taking the same datum on one channel"
        );
        // Distinct data on the two binds is a valid candidate.
        let distinct = vec![vec![m(0)], vec![m(1)]];
        assert!(
            is_candidate(&channels, &distinct, &[0, 0], None),
            "distinct data on the two binds is priced as usual"
        );
    }

    #[test]
    fn an_arriving_receive_runs_every_candidate_in_data_hash_order_with_no_early_stop() {
        let toy = Toy::costing(3);
        let data = [datum(30, 3), datum(10, 1), datum(20, 2)];
        let outcome = pass(&toy, &["c"], &[0], &GUARDED, &[on(&data)], None, UNBOUNDED);
        assert_eq!(
            outcome,
            Some(Outcome {
                candidates: 3,
                phlo: 9,
                starved: false,
            })
        );
        assert_eq!(toy.seen(), vec![vec![10], vec![20], vec![30]]);
    }

    #[test]
    fn data_the_pattern_refuses_are_not_candidates() {
        let toy = Toy::costing(1);
        let data = [datum(5, 1), datum(50, 2)];
        let outcome = pass(&toy, &["c"], &[10], &GUARDED, &[on(&data)], None, UNBOUNDED).unwrap();
        assert_eq!(outcome.candidates, 1);
        assert_eq!(toy.seen(), vec![vec![50]]);
    }

    #[test]
    fn an_arriving_datum_makes_new_only_the_candidates_that_contain_it() {
        let toy = Toy::costing(1);
        let left = [datum(1, 1), datum(2, 2)];
        let right = [datum(10, 5), datum(20, 6), datum(30, 7)];
        let arrived = hash(6);
        let outcome = pass(
            &toy,
            &["c", "d"],
            &[0, 0],
            &GUARDED,
            &[on(&left), on(&right)],
            Some((&"d", &arrived)),
            UNBOUNDED,
        )
        .unwrap();
        assert_eq!(outcome.candidates, 2);
        assert_eq!(toy.seen(), vec![vec![1, 20], vec![2, 20]]);
    }

    #[test]
    fn a_join_with_an_empty_channel_has_no_candidate() {
        let toy = Toy::costing(1);
        let left = [datum(1, 1)];
        let right: [Datum<i64>; 0] = [];
        let outcome =
            pass(&toy, &["c", "d"], &[0, 0], &GUARDED, &[on(&left), on(&right)], None, UNBOUNDED).unwrap();
        assert_eq!(
            outcome,
            Outcome {
                candidates: 0,
                phlo: 0,
                starved: false,
            }
        );
    }

    #[test]
    fn two_binds_on_one_channel_never_take_the_same_datum() {
        let toy = Toy::costing(1);
        let data = [datum(1, 1), datum(2, 2)];
        let outcome =
            pass(&toy, &["c", "c"], &[0, 0], &GUARDED, &[on(&data), on(&data)], None, UNBOUNDED).unwrap();
        assert_eq!(outcome.candidates, 2);
        assert_eq!(toy.seen(), vec![vec![1, 2], vec![2, 1]]);
    }

    #[test]
    fn an_exhausted_budget_stops_the_pass_charges_the_work_done_and_starves() {
        let toy = Toy::costing(4);
        let data = [datum(10, 1), datum(20, 2), datum(30, 3)];
        let outcome = pass(&toy, &["c"], &[0], &GUARDED, &[on(&data)], None, Some(10)).unwrap();
        assert_eq!(
            outcome,
            Outcome {
                candidates: 3,
                phlo: 10,
                starved: true,
            }
        );
        assert_eq!(toy.seen(), vec![vec![10], vec![20]]);
    }

    #[test]
    fn a_budget_that_exactly_covers_the_work_does_not_starve() {
        let toy = Toy::costing(4);
        let data = [datum(10, 1), datum(20, 2)];
        let outcome = pass(&toy, &["c"], &[0], &GUARDED, &[on(&data)], None, Some(8)).unwrap();
        assert_eq!(
            outcome,
            Outcome {
                candidates: 2,
                phlo: 8,
                starved: false,
            }
        );
    }

    #[test]
    fn an_empty_budget_does_no_guard_work_charges_nothing_and_starves() {
        let toy = Toy::costing(4);
        let data = [datum(10, 1), datum(20, 2)];
        for budget in [0, -5] {
            let outcome = pass(&toy, &["c"], &[0], &GUARDED, &[on(&data)], None, Some(budget)).unwrap();
            assert_eq!(
                outcome,
                Outcome {
                    candidates: 1,
                    phlo: 0,
                    starved: true,
                }
            );
        }
        assert!(toy.seen().is_empty());
    }

    #[test]
    fn an_empty_budget_with_no_new_candidate_does_not_starve() {
        let toy = Toy::costing(4);
        let data = [datum(10, 1)];
        let arrived = hash(9);
        let outcome =
            pass(&toy, &["c"], &[0], &GUARDED, &[on(&data)], Some((&"c", &arrived)), Some(0)).unwrap();
        assert_eq!(
            outcome,
            Outcome {
                candidates: 0,
                phlo: 0,
                starved: false,
            }
        );
    }

    #[test]
    fn an_unbounded_budget_never_starves() {
        let toy = Toy::costing(i64::MAX / 4);
        let data: Vec<Datum<i64>> = (1..=8).map(|n| datum(n, n as u8)).collect();
        let outcome = pass(&toy, &["c"], &[0], &GUARDED, &[on(&data)], None, UNBOUNDED).unwrap();
        assert_eq!(outcome.candidates, 8);
        assert!(!outcome.starved);
    }

    #[test]
    fn the_charge_never_passes_the_budget_even_if_the_matcher_reports_more() {
        struct Greedy;
        impl Match<i64, i64, Option<i64>> for Greedy {
            fn get(&self, _: &i64, datum: &i64) -> Option<i64> { Some(*datum) }

            fn pattern_size(&self, _: &i64) -> usize { 1 }

            fn data_size(&self, _: &i64) -> usize { 1 }

            fn charges_guard(&self, _: &Option<i64>) -> bool { true }

            fn guard_work(&self, _: &Option<i64>, _: &[i64], _: i64) -> Option<GuardWork> {
                Some(GuardWork {
                    verdict: GuardVerdict::Undecided,
                    phlo: 1_000,
                })
            }
        }
        let data = [datum(10, 1)];
        let outcome = pass(&Greedy, &["c"], &[0], &GUARDED, &[on(&data)], None, Some(7)).unwrap();
        assert_eq!(outcome.phlo, 7);
        assert!(outcome.starved);
    }
}
