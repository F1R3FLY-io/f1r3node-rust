// See models/src/main/scala/coop/rchain/models/rholang/sorter/MatchSortMatcher.scala

use super::score_tree::ScoredTerm;
use super::sortable::Sortable;
use crate::rhoapi::{Match, MatchCase, Par};
use crate::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use crate::rust::rholang::sorter::score_tree::{Score, ScoreAtom, Tree};

pub struct MatchSortMatcher;

impl Sortable<Match> for MatchSortMatcher {
    fn sort_match(m: &Match) -> ScoredTerm<Match> {
        fn sort_case(match_case: &MatchCase) -> ScoredTerm<MatchCase> {
            let sorted_pattern = ParSortMatcher::sort_match(
                match_case
                    .pattern
                    .as_ref()
                    .expect("pattern field on MatchCase was None, should be Some"),
            );
            let sorted_body = ParSortMatcher::sort_match(
                match_case
                    .source
                    .as_ref()
                    .expect("source field on MatchCase was None, should be Some"),
            );
            let free_count_score =
                Tree::<ScoreAtom>::create_leaf_from_i64(match_case.free_count as i64);

            // The optional `where` guard: if absent, sort the empty Par
            // and contribute a stable but non-empty score node so that
            // un-guarded cases still hash deterministically. Collapse
            // `Some(empty Par)` to `None` so the wire term is the same
            // either way — the four guard sites already treat empty as
            // absent, so we mustn't leak the distinction here.
            let (guard_term, guard_score) = match match_case.guard.as_ref() {
                Some(g) if g != &Par::default() => {
                    let sorted = ParSortMatcher::sort_match(g);
                    (Some(sorted.term), sorted.score)
                }
                _ => {
                    let sorted = ParSortMatcher::sort_match(&Par::default());
                    (None, sorted.score)
                }
            };

            ScoredTerm {
                term: MatchCase {
                    pattern: Some(sorted_pattern.term),
                    source: Some(sorted_body.term),
                    free_count: match_case.free_count,
                    guard: guard_term,
                },
                score: Tree::Node(vec![
                    sorted_pattern.score,
                    sorted_body.score,
                    free_count_score,
                    guard_score,
                ]),
            }
        }

        let sorted_value = ParSortMatcher::sort_match(
            m.target
                .as_ref()
                .expect("target field on Match was None, should be Some"),
        );
        let (case_terms, case_scores): (Vec<MatchCase>, Vec<Tree<ScoreAtom>>) = m
            .cases
            .iter()
            .map(|c| {
                let s = sort_case(c);
                (s.term, s.score)
            })
            .unzip();
        let connective_used_score = if m.connective_used { 1 } else { 0 };

        ScoredTerm {
            term: Match {
                target: Some(sorted_value.term),
                cases: case_terms,
                locally_free: m.locally_free.clone(),
                connective_used: m.connective_used,
            },
            score: Tree::<ScoreAtom>::create_node_from_i32(
                Score::MATCH,
                vec![sorted_value.score]
                    .into_iter()
                    .chain(case_scores)
                    .chain(vec![Tree::<ScoreAtom>::create_leaf_from_i64(
                        connective_used_score,
                    )])
                    .collect(),
            ),
        }
    }
}
