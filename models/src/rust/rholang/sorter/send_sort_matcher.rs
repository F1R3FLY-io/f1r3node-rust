// See models/src/main/scala/coop/rchain/models/rholang/sorter/SendSortMatcher.scala

use super::par_sort_matcher::ParSortMatcher;
use super::reified_sorter::sort_send_params;
use super::score_tree::{Score, ScoreAtom, ScoredTerm, Tree};
use super::sortable::Sortable;
use crate::rhoapi::{Par, Send};

pub struct SendSortMatcher;

impl Sortable<Send> for SendSortMatcher {
    fn sort_match(s: &Send) -> ScoredTerm<Send> {
        let sorted_chan = ParSortMatcher::sort_match(
            s.chan
                .as_ref()
                .expect("channel field on Send was None, should be Some"),
        );

        let (data_terms, data_scores): (Vec<Par>, Vec<Tree<ScoreAtom>>) = s
            .data
            .iter()
            .map(|p| {
                let sp = ParSortMatcher::sort_match(p);
                (sp.term, sp.score)
            })
            .unzip();

        let (sorted_params, params_score) = match s.params.as_ref().map(sort_send_params) {
            Some(sorted) => (Some(sorted.term), Some(sorted.score)),
            None => (None, None),
        };

        let sorted_send = Send {
            chan: Some(sorted_chan.term),
            data: data_terms,
            persistent: s.persistent,
            locally_free: s.locally_free.clone(),
            connective_used: s.connective_used,
            params: sorted_params,
        };

        let persistent_score: i64 = if s.persistent { 1 } else { 0 };
        let connective_used_score: i64 = if s.connective_used { 1 } else { 0 };
        let send_score = Tree::<ScoreAtom>::create_node_from_i32(
            Score::SEND,
            vec![
                Tree::<ScoreAtom>::create_leaf_from_i64(persistent_score),
                sorted_chan.score,
            ]
            .into_iter()
            .chain(data_scores)
            .chain(vec![Tree::<ScoreAtom>::create_leaf_from_i64(
                connective_used_score,
            )])
            .chain(params_score)
            .collect(),
        );

        ScoredTerm {
            term: sorted_send,
            score: send_score,
        }
    }
}
