use std::collections::BTreeMap;

use super::par_sort_matcher::ParSortMatcher;
use super::score_tree::{Score, ScoreAtom, ScoredTerm, Tree};
use super::sortable::Sortable;
use crate::rhoapi::expr::ExprInstance;
use crate::rhoapi::{EFree, Expr, Par, QuerySpec, SendParams, SpaceAnnotation, UseBlock};

fn absent() -> Tree<ScoreAtom> { Tree::<ScoreAtom>::create_leaf_from_i64(Score::ABSENT as i64) }

fn sort_part(par: Option<&Par>) -> (Option<Par>, Tree<ScoreAtom>) {
    match par {
        Some(par) => {
            let sorted = ParSortMatcher::sort_match(par);
            (Some(sorted.term), sorted.score)
        }
        None => (None, absent()),
    }
}

/// Scores a `UseBlock`. A missing part scores as `ABSENT`, and the node `USE_BLOCK` holds the
/// score of the space and then the score of the body.
pub fn sort_use_block(block: &UseBlock) -> ScoredTerm<UseBlock> {
    let (space, space_score) = sort_part(block.space.as_ref());
    let (body, body_score) = sort_part(block.body.as_ref());
    ScoredTerm {
        term: UseBlock { space, body },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::USE_BLOCK, vec![
            space_score,
            body_score,
        ]),
    }
}

fn sort_param_parts(
    positional: &[Par],
    named: &BTreeMap<String, Par>,
) -> (Vec<Par>, BTreeMap<String, Par>, Vec<Tree<ScoreAtom>>) {
    let mut sorted_positional = Vec::with_capacity(positional.len());
    let mut scores = Vec::with_capacity(positional.len() + named.len());
    for value in positional {
        let sorted = ParSortMatcher::sort_match(value);
        sorted_positional.push(sorted.term);
        scores.push(sorted.score);
    }
    let mut sorted_named = BTreeMap::new();
    for (key, value) in named {
        let sorted = ParSortMatcher::sort_match(value);
        scores.push(Tree::<ScoreAtom>::create_node_from_string(
            key.clone(),
            vec![sorted.score],
        ));
        sorted_named.insert(key.clone(), sorted.term);
    }
    (sorted_positional, sorted_named, scores)
}

/// Scores the `SendParams` of a send. The positional values keep their order. The node
/// `SEND_PARAMS` holds the positional scores and then one node for each key, in key order, which
/// holds the score of its value.
pub fn sort_send_params(params: &SendParams) -> ScoredTerm<SendParams> {
    let (positional, named, scores) = sort_param_parts(&params.positional, &params.named);
    ScoredTerm {
        term: SendParams { positional, named },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::SEND_PARAMS, scores),
    }
}

/// Scores the `QuerySpec` of a receive bind, as `sort_send_params` scores the params of a send.
/// The payload values keep their order. The node `QUERY_SPEC` holds the scores.
pub fn sort_query_spec(query: &QuerySpec) -> ScoredTerm<QuerySpec> {
    let (payload, named, scores) = sort_param_parts(&query.payload, &query.named);
    ScoredTerm {
        term: QuerySpec { payload, named },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::QUERY_SPEC, scores),
    }
}

/// Scores the space annotations of a `new`, one for each binder in binder order. A binder
/// without a space type scores as `ABSENT`. The node `SPACE_ANNOTATION` holds the scores. A `new`
/// without annotations has no such node, so its score does not change.
pub fn sort_space_types(
    space_types: &[SpaceAnnotation],
) -> (Vec<SpaceAnnotation>, Option<Tree<ScoreAtom>>) {
    match space_types {
        [] => (Vec::new(), None),
        _ => {
            let mut sorted = Vec::with_capacity(space_types.len());
            let mut scores = Vec::with_capacity(space_types.len());
            for annotation in space_types {
                let (space, score) = sort_part(annotation.space.as_ref());
                sorted.push(SpaceAnnotation { space });
                scores.push(score);
            }
            (
                sorted,
                Some(Tree::<ScoreAtom>::create_node_from_i32(
                    Score::SPACE_ANNOTATION,
                    scores,
                )),
            )
        }
    }
}

/// Scores `free Th(a…)`. The node `EFREE` holds the theory name and then the scores of the
/// arguments in their order.
pub fn sort_efree(free: &EFree) -> ScoredTerm<Expr> {
    let mut args = Vec::with_capacity(free.args.len());
    let mut scores = Vec::with_capacity(free.args.len() + 1);
    scores.push(Tree::<ScoreAtom>::create_leaf_from_string(
        free.theory.clone(),
    ));
    for arg in &free.args {
        let sorted = ParSortMatcher::sort_match(arg);
        args.push(sorted.term);
        scores.push(sorted.score);
    }
    ScoredTerm {
        term: Expr {
            expr_instance: Some(ExprInstance::EFreeBody(EFree {
                theory: free.theory.clone(),
                args,
            })),
        },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::EFREE, scores),
    }
}

/// Scores the trailing params of a send in their expression form. The node `EPARAMS` holds the
/// scores in the shape of `sort_send_params`.
pub fn sort_eparams(params: &SendParams) -> ScoredTerm<Expr> {
    let (positional, named, scores) = sort_param_parts(&params.positional, &params.named);
    ScoredTerm {
        term: Expr {
            expr_instance: Some(ExprInstance::EParamsBody(SendParams { positional, named })),
        },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::EPARAMS, scores),
    }
}
