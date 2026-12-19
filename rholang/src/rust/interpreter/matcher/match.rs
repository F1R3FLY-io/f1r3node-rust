use std::marker::{Send, Sync};

use models::rust::rholang::implicits::vector_par;
use models::rust::utils::{new_elist_expr, to_vec};
use prost::Message;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::search_charge::GuardSize;

use super::exports::*;
use crate::rust::interpreter::guard;
use rspace_plus_plus::rspace::guard_pass::{GuardBudget, GuardWork};
use super::fold_match::FoldMatch;
use super::spatial_matcher::SpatialMatcherContext;

/// The size of a datum as a search is priced: its terms only, since matching
/// never walks its random state.
pub fn data_size(data: &ListParWithRandom) -> usize {
    data.pars.iter().map(|par| par.encoded_len()).sum()
}

#[derive(Clone, Default)]
pub struct Matcher;

// Matcher must implement Send + Sync to satisfy Match trait bounds
unsafe impl Send for Matcher {}
unsafe impl Sync for Matcher {}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/storage/package.scala - matchListPar
impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for Matcher {
    fn get(&self, pattern: &BindPattern, data: &ListParWithRandom) -> Option<ListParWithRandom> {
        let mut spatial_matcher =
            SpatialMatcherContext::new(data.encoded_len() + pattern.encoded_len());

        // Match against borrowed pattern/data — fold_match clones only the
        // per-element head pairs it actually walks, not the whole vectors.
        let fold_match_result =
            spatial_matcher.fold_match(&data.pars, &pattern.patterns, pattern.remainder.clone());
        let match_result = match fold_match_result {
            Some(pars) => Some((spatial_matcher.free_map, pars)),
            None => None,
        };

        // Only on a successful match do we allocate the result (and clone the
        // datum's random_state); failed probes allocate nothing.
        match match_result {
            Some((mut free_map, caught_rem)) => {
                let remainder_map = match &pattern.remainder {
                    Some(Var {
                        var_instance: Some(FreeVar(level)),
                    }) => {
                        free_map.insert(
                            *level,
                            vector_par(Vec::new(), false).with_exprs(vec![new_elist_expr(
                                caught_rem,
                                Vec::new(),
                                false,
                                None,
                            )]),
                        );
                        free_map
                    }
                    _ => free_map,
                };

                let bound_pars = to_vec(remainder_map, pattern.free_count);

                Some(ListParWithRandom {
                    pars: bound_pars,
                    random_state: data.random_state.clone(),
                    seal: data.seal.clone(),
                })
            }
            None => None,
        }
    }

    fn pattern_size(&self, pattern: &BindPattern) -> usize { pattern.encoded_len() }

    fn data_size(&self, data: &ListParWithRandom) -> usize { data_size(data) }

    fn charges_guard(&self, k: &TaggedContinuation) -> bool { guard::charges(k) }

    fn admits_waiting(&self, k: &TaggedContinuation) -> bool { !k.starved }

    fn guard_budget(&self, k: &TaggedContinuation) -> GuardBudget { guard::arrival_budget(k) }

    fn guard_charge(&self, k: &TaggedContinuation, phlo: i64) -> bool { guard::charge(k, phlo) }

    fn is_starved(&self, k: &TaggedContinuation) -> bool { k.starved }

    fn marked_starved(&self, k: &TaggedContinuation, starved: bool) -> Option<TaggedContinuation> {
        Some(TaggedContinuation {
            starved,
            ..k.clone()
        })
    }

    fn guard_work(
        &self,
        k: &TaggedContinuation,
        matched: &[ListParWithRandom],
        budget: i64,
    ) -> Option<GuardWork> {
        #[cfg(feature = "f1r3lang-ddl")]
        return crate::rust::interpreter::f1r3lang_oslf::work(k, matched, budget);
        #[cfg(not(feature = "f1r3lang-ddl"))]
        guard::work(k, matched, budget)
    }

    fn guard_size(&self, k: &TaggedContinuation) -> Option<GuardSize> {
        let whole = k.guard.as_ref()?;
        let guard = guard::recognise(whole)?;
        Some(GuardSize {
            size: whole.encoded_len(),
            references: rho_pure_eval::variable_references_with(
                guard.condition,
                guard::collections_of(k),
            ),
        })
    }

    /// Cross-channel `where`-clause guard. Called by the matcher
    /// coordinator after every spatial bind has produced a
    /// `ListParWithRandom`. The bound variables of every bind are
    /// concatenated in receive-bind order (matching the De Bruijn
    /// indices the parser assigned), then the guard expression is
    /// evaluated via rho-pure-eval. Returns true iff it reduces to
    /// `GBool(true)`. Anything else (false, non-bool, error) means
    /// guard-fail and the consume stays uncommitted. See plan §7.12.
    fn check_commit(&self, k: &TaggedContinuation, matched: &[ListParWithRandom]) -> bool {
        guard_holds(k, matched)
            && crate::rust::interpreter::accounting::rev_stack::seal::admits_comm(k, matched)
    }
}

fn guard_holds(k: &TaggedContinuation, matched: &[ListParWithRandom]) -> bool {
    #[cfg(feature = "f1r3lang-ddl")]
    let decision = crate::rust::interpreter::f1r3lang_oslf::decide(k, matched, &guard::unlimited());
    #[cfg(not(feature = "f1r3lang-ddl"))]
    let decision = guard::decide(k, matched, &guard::unlimited());
    decision.is_none_or(|decision| decision.verdict == guard::Verdict::Holds)
}
