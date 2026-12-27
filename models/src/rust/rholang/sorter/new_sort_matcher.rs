// See models/src/main/scala/coop/rchain/models/rholang/sorter/NewSortMatcher.scala

use super::par_sort_matcher::ParSortMatcher;
use super::reified_sorter::sort_space_types;
use super::score_tree::{ScoreAtom, ScoredTerm, Tree};
use super::sortable::Sortable;
use crate::rhoapi::New;
use crate::rust::rholang::sorter::score_tree::Score;

pub struct NewSortMatcher;

impl Sortable<New> for NewSortMatcher {
    fn sort_match(n: &New) -> ScoredTerm<New> {
        let sorted_par = ParSortMatcher::sort_match(
            n.p.as_ref()
                .expect("p field on New was None, should be Some"),
        );

        let mut sorted_uri = n.uri.clone();
        sorted_uri.sort();

        let uri_score = if !sorted_uri.is_empty() {
            sorted_uri
                .iter()
                .map(|s| Tree::<ScoreAtom>::create_leaf_from_string(s.clone()))
                .collect()
        } else {
            vec![Tree::<ScoreAtom>::create_leaf_from_i64(
                Score::ABSENT as i64,
            )]
        };

        let injections_score = if !n.injections.is_empty() {
            n.injections
                .iter()
                .map(|(k, v)| {
                    let scored_term = ParSortMatcher::sort_match(v);
                    Tree::<ScoreAtom>::create_node_from_string(k.clone(), vec![scored_term.score])
                })
                .collect()
        } else {
            vec![Tree::<ScoreAtom>::create_leaf_from_i64(
                Score::ABSENT as i64,
            )]
        };

        let (space_types, annotation_score) = sort_space_types(&n.space_types);

        ScoredTerm {
            term: New {
                bind_count: n.bind_count,
                p: Some(sorted_par.term),
                uri: sorted_uri,
                injections: n.injections.clone(),
                locally_free: n.locally_free.clone(),
                space_types,
            },
            score: Tree::Node(
                std::iter::once(Tree::<ScoreAtom>::create_leaf_from_i64(Score::NEW as i64))
                    .chain(std::iter::once(Tree::<ScoreAtom>::create_leaf_from_i64(
                        n.bind_count as i64,
                    )))
                    .chain(uri_score.into_iter())
                    .chain(injections_score.into_iter())
                    .chain(std::iter::once(sorted_par.score))
                    .chain(annotation_score)
                    .collect(),
            ),
        }
    }
}
