// Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 to 9; step 6): the tests of the
// declared per-firing limit.

use std::collections::BTreeMap;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8).
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8).
use std::time::Duration;

// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crossbeam_queue::SegQueue;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crypto::rust::hash::blake2b256::Blake2b256;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::connective::ConnectiveInstance;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{
    Bundle, Connective, ConnectiveBody, CostRegion, CostSignature, CostSignedTerm, CostStack,
    EList, EMap, EMethod, Expr, If, KeyValuePair, Match, MatchCase, New, Par, Receive, ReceiveBind,
    Send,
};
use models::rust::rholang::dismantle::dismantle_term;
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use proptest::prelude::*;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8).
use rspace_plus_plus::rspace::errors::RSpaceError;
use shared::rust::u256::U256;

// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, B2-1 of S5-R).
use super::firing_exhaust;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8).
use super::ScopeTask;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use super::{close_firing_id, CloseFiring};
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1).
use super::{comm_scope, firing_step, FiringExhausted, FiringState};
use super::{
    fill_firing_limits, fill_unsorted, lowest_firing_limit, seal_firing_limit, Finished,
    FiringHolder, FiringHolds, FiringPlan, FiringScope, FiringShortfall, PendingDraw,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crate::rust::interpreter::accounting::native_runtime::NativeFiringUsage;
use crate::rust::interpreter::accounting::owner_funding::{OwnerPurse, OwnerPurseSet};
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8).
use crate::rust::interpreter::accounting::NativeObservationLink;
use crate::rust::interpreter::compiler::compiler::Compiler;
use crate::rust::interpreter::errors::InterpreterError;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8).
use crate::rust::interpreter::execution_space::EvaluationProgress;

const WRITER_LIMIT: u64 = 424_242;
const DEEP_NESTING: usize = 100_000;
const SMALL_STACK_BYTES: usize = 256 * 1024;

fn ground(byte: u8) -> CostSignature {
    CostSignature {
        value: Some(CostSignatureValue::Ground(vec![byte; 4])),
    }
}

fn unit() -> CostSignature {
    CostSignature {
        value: Some(CostSignatureValue::Unit(true)),
    }
}

fn region(signature: CostSignature, firing_limit: Option<u64>) -> CostRegion {
    CostRegion {
        signature: Some(signature),
        firing_limit,
        ..CostRegion::default()
    }
}

fn signed_nil(firing_limit: Option<u64>) -> CostSignedTerm {
    CostSignedTerm {
        body: Some(Par::default()),
        signature: Some(ground(1)),
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // held_price: None,
        firing_limit,
    }
}

fn holding(term: CostSignedTerm) -> Par {
    Par {
        cost_signed_terms: vec![term],
        ..Par::default()
    }
}

fn quote_of(term: CostSignedTerm) -> CostSignature {
    CostSignature {
        value: Some(CostSignatureValue::Quote(holding(term))),
    }
}

/// The firing limits of the signed terms of `par` in pre-order, through signed bodies, sends,
/// `new` bodies and receive bodies.
fn limits(par: &Par) -> Vec<Option<u64>> {
    let mut found = Vec::new();
    let mut work = vec![par];
    while let Some(current) = work.pop() {
        let mut children = Vec::new();
        for term in &current.cost_signed_terms {
            found.push(term.firing_limit);
            children.extend(term.body.iter());
        }
        for send in &current.sends {
            children.extend(send.chan.iter().chain(&send.data));
        }
        for new in &current.news {
            children.extend(new.p.iter());
        }
        for receive in &current.receives {
            children.extend(receive.body.iter());
        }
        work.extend(children.into_iter().rev());
    }
    found
}

#[test]
fn the_lowest_firing_limit_ignores_a_missing_limit() {
    assert_eq!(lowest_firing_limit(Some(3), Some(5)), Some(3));
    assert_eq!(lowest_firing_limit(Some(5), None), Some(5));
    assert_eq!(lowest_firing_limit(None, Some(5)), Some(5));
    assert_eq!(lowest_firing_limit(None, None), None);
}

#[test]
fn a_seal_is_bounded_by_the_lowest_limit_of_its_owner_regions() {
    let seal = [
        region(ground(1), Some(9)),
        region(unit(), Some(1)),
        region(ground(2), Some(4)),
        region(ground(3), None),
    ];
    assert_eq!(seal_firing_limit(&seal), Some(4));
    assert_eq!(seal_firing_limit(&seal[..2]), Some(9));
    assert_eq!(seal_firing_limit(&seal[1..2]), None);
    assert_eq!(seal_firing_limit(std::iter::empty()), None);
}

#[test]
fn a_nested_undeclared_seal_takes_its_writers_limit() {
    for (source, filled) in [
        (r#"{% Nil %}[ s ]"#, vec![Some(WRITER_LIMIT)]),
        (r#"{% Nil %}[ s ; 7 ]"#, vec![Some(7)]),
        (r#"{% @"c"!(0) | {% Nil %}[ t ] %}[ s ; 9 ]"#, vec![
            Some(9),
            Some(WRITER_LIMIT),
        ]),
        (r#"{% @"c"!(0) | {% Nil %}[ t ; 2 ] %}[ s ]"#, vec![
            Some(WRITER_LIMIT),
            Some(2),
        ]),
        (
            r#"{% for (@y <- @"c") { {% Nil %}[ t ] } %}[ s ; 8 ]"#,
            vec![Some(8), Some(WRITER_LIMIT)],
        ),
    ] {
        let mut par = Compiler::source_to_adt(source).expect("the seal compiles");
        fill_firing_limits(&mut par, WRITER_LIMIT);
        assert_eq!(limits(&par), filled, "{source}");
    }
}

#[test]
fn the_fill_reaches_every_position_of_a_term() {
    let t = || signed_nil(None);
    let mut par = Par {
        sends: vec![Send {
            chan: Some(holding(t())),
            data: vec![holding(t())],
            ..Send::default()
        }],
        receives: vec![Receive {
            binds: vec![ReceiveBind {
                patterns: vec![holding(t())],
                source: Some(holding(t())),
                cost_signature: Some(quote_of(t())),
                ..ReceiveBind::default()
            }],
            body: Some(holding(t())),
            condition: Some(holding(t())),
            ..Receive::default()
        }],
        news: vec![New {
            bind_count: 1,
            p: Some(holding(t())),
            uri: vec!["rho:test:limit".to_string()],
            injections: BTreeMap::from([("rho:test:limit".to_string(), holding(t()))]),
            ..New::default()
        }],
        matches: vec![Match {
            target: Some(holding(t())),
            cases: vec![MatchCase {
                pattern: Some(holding(t())),
                source: Some(holding(t())),
                guard: Some(holding(t())),
                ..MatchCase::default()
            }],
            ..Match::default()
        }],
        bundles: vec![Bundle {
            body: Some(holding(t())),
            ..Bundle::default()
        }],
        conditionals: vec![If {
            condition: Some(holding(t())),
            if_true: Some(holding(t())),
            if_false: Some(holding(t())),
            ..If::default()
        }],
        connectives: vec![
            Connective {
                connective_instance: Some(ConnectiveInstance::ConnNotBody(holding(t()))),
            },
            Connective {
                connective_instance: Some(ConnectiveInstance::ConnAndBody(ConnectiveBody {
                    ps: vec![holding(t())],
                })),
            },
        ],
        exprs: vec![
            Expr {
                expr_instance: Some(ExprInstance::EListBody(EList {
                    ps: vec![holding(t())],
                    ..EList::default()
                })),
            },
            Expr {
                expr_instance: Some(ExprInstance::EMapBody(EMap {
                    kvs: vec![KeyValuePair {
                        key: Some(holding(t())),
                        value: Some(holding(t())),
                    }],
                    ..EMap::default()
                })),
            },
            Expr {
                expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                    target: Some(holding(t())),
                    arguments: vec![holding(t())],
                    ..EMethod::default()
                })),
            },
        ],
        cost_signed_terms: vec![CostSignedTerm {
            signature: Some(quote_of(t())),
            ..t()
        }],
        cost_stacks: vec![CostStack {
            cells: vec![quote_of(t())],
        }],
        ..Par::default()
    };
    let before = format!("{par:?}");
    let unfilled = before.matches("firing_limit: None").count();
    assert_eq!(unfilled, 27);
    assert!(fill_unsorted(&mut par, WRITER_LIMIT));
    let after = format!("{par:?}");
    assert_eq!(after.matches("firing_limit: None").count(), 0);
    assert_eq!(
        after
            .matches(&format!("firing_limit: Some({WRITER_LIMIT})"))
            .count(),
        unfilled
    );
}

#[test]
fn a_filled_term_is_sorted_again() {
    let mut par = Compiler::source_to_adt(r#"{% Nil %}[ s ] | {% Nil %}[ s ; 3 ] | @"c"!(0)"#)
        .expect("the seals compile");
    fill_firing_limits(&mut par, WRITER_LIMIT);
    assert_eq!(ParSortMatcher::sort_match(&par).term, par);
    let mut declared = par.clone();
    fill_firing_limits(&mut declared, 1);
    assert_eq!(declared, par, "a filled term has no seal left to fill");
}

#[test]
fn the_fill_of_one_hundred_thousand_nested_seals_stays_on_a_small_stack() {
    let mut par = Par::default();
    for _ in 0..DEEP_NESTING {
        par = holding(CostSignedTerm {
            body: Some(par),
            ..signed_nil(None)
        });
    }
    let par = std::thread::Builder::new()
        .name("firing-fill-small-stack".to_string())
        .stack_size(SMALL_STACK_BYTES)
        .spawn(move || {
            let mut par = par;
            fill_firing_limits(&mut par, WRITER_LIMIT);
            par
        })
        .expect("spawn the small-stack thread")
        .join()
        .expect("the fill stays within a small stack");
    let mut depth = 0;
    let mut current = &par;
    while let [term] = current.cost_signed_terms.as_slice() {
        assert_eq!(term.firing_limit, Some(WRITER_LIMIT));
        depth += 1;
        current = term.body.as_ref().expect("a signed body");
    }
    assert_eq!(depth, DEEP_NESTING);
    dismantle_term(par);
}

fn purse(byte: u8) -> OwnerPurse {
    OwnerPurse {
        custody: [byte; 32],
        signature: ground(byte),
    }
}

fn holder(byte: u8, price: u64) -> FiringHolder {
    FiringHolder {
        custody: [byte; 32],
        signature: ground(byte),
        purses: OwnerPurseSet::Single(purse(byte)),
        price: U256::from_u64(price),
    }
}

fn plan(bound: u64, payer: u8, holders: impl IntoIterator<Item = FiringHolder>) -> FiringPlan {
    let mut sorted = BTreeMap::new();
    for holder in holders {
        sorted.entry(holder.custody).or_insert(holder);
    }
    FiringPlan {
        bound,
        payer: [payer; 32],
        holders: sorted.into_values().collect(),
    }
}

fn draw(byte: u8, amount: u64) -> PendingDraw {
    PendingDraw {
        custody: [byte; 32],
        amount: U256::from_u64(amount),
    }
}

/// The outcome of a firing that takes `charges` in order: `None` when it is exhausted, else
/// its usage and its draws in custody order.
fn outcome(plan: &FiringPlan, charges: &[(u8, u64, u64)]) -> Option<(u64, Vec<PendingDraw>)> {
    let scope = FiringScope::new(plan.clone());
    for &(byte, usage, amount) in charges {
        let _refused = scope.owner_charge(&[[byte; 32]], usage, 0, vec![draw(byte, amount)]);
    }
    match scope.finish() {
        Finished::Exhausted { .. } => None,
        Finished::Within {
            used, mut draws, ..
        } => {
            draws.sort_by(|left, right| {
                left.custody
                    .cmp(&right.custody)
                    .then_with(|| left.amount.cmp(&right.amount))
            });
            Some((used, draws))
        }
    }
}

fn charges_and_order() -> impl Strategy<Value = (Vec<(u8, u64, u64)>, Vec<(u8, u64, u64)>)> {
    prop::collection::vec((0u8..4, 0u64..20, 0u64..60), 0..8).prop_flat_map(|charges| {
        let shuffled = Just(charges.clone()).prop_shuffle();
        (Just(charges), shuffled)
    })
}

proptest! {
    #[test]
    fn exhaustion_does_not_depend_on_the_order_of_the_charges(
        bound in 0u64..50,
        (charges, reordered) in charges_and_order(),
    ) {
        let plan = plan(bound, 0, [holder(0, 1), holder(1, 2), holder(2, 3)]);
        prop_assert_eq!(outcome(&plan, &charges), outcome(&plan, &reordered));
    }

    #[test]
    fn the_holds_of_a_run_never_pass_its_share_whatever_their_order(
        (plans, reordered) in prop::collection::vec(
            (0u64..20, prop::collection::vec((0u8..3, 1u64..5), 1..4)),
            0..6,
        )
        .prop_flat_map(|plans| {
            let shuffled = Just(plans.clone()).prop_shuffle();
            (Just(plans), shuffled)
        }),
        shares in prop::array::uniform3(0u64..200),
    ) {
        let share = |custody: &[u8; 32]| U256::from_u64(shares[usize::from(custody[0])]);
        for order in [&plans, &reordered] {
            let mut holds = FiringHolds::default();
            for (bound, holders) in order.iter() {
                let plan = plan(
                    *bound,
                    holders[0].0,
                    holders.iter().map(|&(byte, price)| holder(byte, price)),
                );
                let before = holds.clone();
                match holds.admit(&plan, &share) {
                    Ok(()) => {
                        for held in plan.holders.iter() {
                            prop_assert_eq!(
                                holds.held(&held.custody),
                                before
                                    .held(&held.custody)
                                    .checked_add(held.hold(plan.bound).expect("a small hold"))
                                    .expect("a small total")
                            );
                        }
                    }
                    Err(FiringShortfall) => prop_assert_eq!(&holds, &before),
                }
                for byte in 0u8..3 {
                    prop_assert!(holds.held(&[byte; 32]) <= share(&[byte; 32]));
                }
            }
        }
    }
}

#[test]
fn a_bound_stays_held_after_its_firing_ends() {
    let share = |_: &[u8; 32]| U256::from_u64(30);
    let first = plan(10, 1, [holder(1, 2)]);
    let mut holds = FiringHolds::default();
    holds
        .admit(&first, &share)
        .expect("the first hold fits the share");
    let scope = FiringScope::new(first.clone());
    scope
        .owner_charge(&[[1; 32]], 4, 0, vec![draw(1, 8)])
        .expect("the charge stays within the bound");
    match scope.finish() {
        Finished::Within { used, draws, .. } => {
            assert_eq!(used, 4);
            assert_eq!(draws, vec![draw(1, 8)]);
        }
        Finished::Exhausted { .. } => panic!("the firing stays within its bound"),
    }
    assert_eq!(holds.held(&[1; 32]), U256::from_u64(20));
    assert_eq!(
        holds.admit(&first, &share),
        Err(FiringShortfall),
        "the ended firing still holds its whole bound"
    );
    assert_eq!(holds.held(&[1; 32]), U256::from_u64(20));
}

#[test]
fn a_charge_by_a_purse_that_is_no_holder_exhausts_the_firing() {
    let scope = FiringScope::new(plan(100, 1, [holder(1, 1)]));
    assert!(matches!(
        scope.owner_charge(&[[2; 32]], 1, 0, vec![draw(2, 1)]),
        Err(InterpreterError::FiringExhausted)
    ));
    assert!(matches!(
        scope.owner_charge(&[[1; 32]], 1, 0, vec![draw(1, 1)]),
        Err(InterpreterError::FiringExhausted)
    ));
    assert!(scope.is_exhausted());
}

#[test]
fn a_draw_above_its_hold_exhausts_the_firing() {
    let scope = FiringScope::new(plan(10, 1, [holder(1, 2)]));
    scope
        .owner_charge(&[[1; 32]], 2, 0, vec![draw(1, 20)])
        .expect("a draw of exactly the hold fits");
    assert!(matches!(
        scope.owner_charge(&[[1; 32]], 0, 0, vec![draw(1, 1)]),
        Err(InterpreterError::FiringExhausted)
    ));
}

#[test]
fn an_exhausted_firing_pays_its_bound_and_drops_its_operations() {
    let scope = FiringScope::new(plan(5, 3, [holder(1, 1), holder(3, 1)]));
    scope.defer(Box::new(|| Box::pin(async { Ok(()) })));
    scope
        .owner_charge(&[[1; 32]], 5, 0, vec![draw(1, 5)])
        .expect("a usage of exactly the bound fits");
    assert!(matches!(
        scope.owner_charge(&[[3; 32]], 1, 0, vec![draw(3, 1)]),
        Err(InterpreterError::FiringExhausted)
    ));
    scope.defer(Box::new(|| Box::pin(async { Ok(()) })));
    match scope.finish() {
        Finished::Exhausted {
            payer,
            bound,
            comm_used,
        } => {
            assert_eq!(payer, [3; 32]);
            assert_eq!(bound, 5);
            assert_eq!(comm_used, 0);
        }
        Finished::Within { .. } => panic!("the firing passed its bound"),
    }
}

#[test]
fn a_firing_within_its_bound_keeps_its_deferred_operations_in_order() {
    let scope = FiringScope::new(plan(5, 1, [holder(1, 1)]));
    for _ in 0..3 {
        scope.defer(Box::new(|| Box::pin(async { Ok(()) })));
    }
    match scope.finish() {
        Finished::Within {
            used,
            draws,
            deferred,
        } => {
            assert_eq!(used, 0);
            assert!(draws.is_empty());
            assert_eq!(deferred.len(), 3);
        }
        Finished::Exhausted { .. } => panic!("the firing charged nothing"),
    }
}

#[test]
fn each_purse_of_a_compound_holder_holds_the_compound_hold() {
    let compound = FiringHolder {
        custody: [9; 32],
        signature: ground(9),
        purses: OwnerPurseSet::Compound {
            vault: purse(9),
            atoms: Arc::from([purse(4), purse(5)]),
        },
        price: U256::from_u64(2),
    };
    let plan = plan(10, 9, [compound, holder(4, 1)]);
    assert_eq!(plan.purse_hold(&[9; 32]), Some(U256::from_u64(20)));
    assert_eq!(plan.purse_hold(&[5; 32]), Some(U256::from_u64(20)));
    assert_eq!(plan.purse_hold(&[4; 32]), Some(U256::from_u64(30)));
    assert_eq!(plan.purse_hold(&[6; 32]), None);
    let scope = FiringScope::new(plan);
    scope
        .owner_charge(&[[4; 32], [5; 32]], 3, 0, vec![draw(4, 6), draw(5, 6)])
        .expect("the atoms of a holder are holders");
}

proptest! {
    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-4):
    /// `FiringScope::charge` is `firing_step`, the step that the fold shares, so the scope and the
    /// fold take the same steps on the same charges (Rocq `NativeFiringRecord`:
    /// `scope_flag_fold_equals_play`; TLA `InScopeChargesFoldToHolds`).
    #[test]
    fn the_scope_and_the_fold_take_the_same_firing_steps(
        bound in 0u64..8,
        charges in proptest::collection::vec((1u8..4, 0u64..4, 0u64..6), 0..6),
    ) {
        let firing = plan(bound, 1, [holder(1, 1), holder(2, 2)]);
        let scope = FiringScope::new(firing.clone());
        let mut state = FiringState::default();
        for &(byte, usage, amount) in &charges {
            let through_scope = scope.owner_charge(&[[byte; 32]], usage, 0, vec![draw(byte, amount)]);
            let through_step =
                firing_step(&mut state, &firing, &[[byte; 32]], usage, 0, vec![draw(byte, amount)]);
            prop_assert_eq!(through_scope.is_ok(), through_step.is_ok());
            prop_assert!(
                through_scope.is_ok() || matches!(through_scope, Err(InterpreterError::FiringExhausted))
            );
            prop_assert!(through_step.is_ok() || through_step == Err(FiringExhausted));
        }
        prop_assert_eq!(scope.is_exhausted(), state.exhausted);
        match scope.finish() {
            Finished::Within { used, draws, .. } => {
                prop_assert!(!state.exhausted);
                prop_assert_eq!(used, state.used);
                prop_assert_eq!(draws, state.pending.clone());
            }
            Finished::Exhausted { bound: exhausted_bound, .. } => {
                prop_assert!(state.exhausted);
                prop_assert_eq!(exhausted_bound, bound);
            }
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8): the
/// id of a scope is the index of the COMM attempt that opened it, and a firing with no recorded
/// COMM attempt (the close) has none.
#[test]
fn a_scope_carries_the_index_of_the_comm_attempt_that_opened_it() {
    let firing = plan(5, 1, [holder(1, 1)]);
    assert_eq!(FiringScope::new(firing.clone()).id(), None);
    assert_eq!(FiringScope::opened_by(firing, 7).id(), Some(7));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8): the
/// invariant "a COMM recorded as a retry cannot open a scope". A COMM recorded as an attempt
/// opens the scope with the attempt's index; a COMM with no recorded charge opens a scope with no
/// id; a retry link, or an introduction's precharge link, is an invariant violation.
#[test]
fn a_comm_recorded_as_a_retry_cannot_open_a_scope() {
    let firing = plan(5, 1, [holder(1, 1)]);
    assert!(matches!(
        comm_scope(firing.clone(), Some(NativeObservationLink::Retry(3))),
        Err(InterpreterError::BugFoundError(_))
    ));
    assert!(matches!(
        comm_scope(firing.clone(), Some(NativeObservationLink::Precharged(2))),
        Err(InterpreterError::BugFoundError(_))
    ));
    assert_eq!(
        comm_scope(firing.clone(), Some(NativeObservationLink::Attempt(4)))
            .expect("a COMM recorded as an attempt opens a scope")
            .id(),
        Some(4)
    );
    assert_eq!(
        comm_scope(firing, None)
            .expect("a COMM of the close opens a scope")
            .id(),
        None
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 2; R3-4): only
/// granted charges that owner purses pay reach the scope (TLA `InScopeChargesFoldToHolds`). A
/// charge that no owner purse pays is an invariant violation and counts nothing toward the bound.
#[test]
fn a_charge_that_no_owner_purse_pays_never_counts_toward_a_firing() {
    let scope = FiringScope::new(plan(2, 1, [holder(1, 1)]));
    assert!(matches!(
        scope.owner_charge(&[], 5, 5, Vec::new()),
        Err(InterpreterError::BugFoundError(_))
    ));
    assert!(!scope.is_exhausted());
    scope
        .owner_charge(&[[1; 32]], 2, 0, vec![draw(1, 2)])
        .expect("the owner charge fits the bound");
    match scope.finish() {
        Finished::Within { used, draws, .. } => {
            assert_eq!(used, 2);
            assert_eq!(draws, vec![draw(1, 2)]);
        }
        Finished::Exhausted { .. } => panic!("the client charge counted toward the bound"),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8): how
/// long a wait that ends when the code under test is correct may take.
const ENDS_WITHIN: Duration = Duration::from_secs(30);

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8): how
/// long a wait that must not end is observed.
const STAYS_OPEN_FOR: Duration = Duration::from_millis(200);

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8): the
/// progress word of an evaluation, reduced to its count of live tasks, with the count after each
/// change.
#[derive(Default)]
struct CountedProgress {
    live: AtomicIsize,
    counts: std::sync::Mutex<Vec<isize>>,
}

impl CountedProgress {
    fn counting(live: isize) -> Arc<Self> {
        let progress = Arc::new(Self::default());
        progress.live.store(live, Ordering::SeqCst);
        progress
    }

    fn change(&self, by: isize) {
        let live = self.live.fetch_add(by, Ordering::SeqCst) + by;
        self.counts.lock().expect("the counts").push(live);
    }

    fn counts(&self) -> Vec<isize> { self.counts.lock().expect("the counts").clone() }
}

impl EvaluationProgress for CountedProgress {
    fn begin(&self) -> Result<(), RSpaceError> { Ok(()) }

    fn enter(&self) { self.change(1) }

    fn finish(&self) { self.change(-1) }

    fn close(&self) {}

    fn identity(&self) -> usize { 0 }
}

fn evaluation_progress(progress: &Arc<CountedProgress>) -> Arc<dyn EvaluationProgress> {
    Arc::clone(progress) as Arc<dyn EvaluationProgress>
}

fn within_usage(finished: Finished) -> u64 {
    match finished {
        Finished::Within { used, .. } => used,
        Finished::Exhausted { .. } => panic!("the firing stays within its bound"),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8): a
/// firing finishes only after every task that inherited its scope has ended. A task that the
/// scope's body spawns through `inherit` counts from its spawn, so the wait for the scope's tasks
/// lasts until the task ends, and the task's charge counts in the firing. Control: a firing that
/// finishes while the task runs does not see the task's charge.
#[tokio::test]
async fn a_firing_waits_for_every_task_that_inherited_its_scope() {
    for wait in [true, false] {
        let firing = Arc::new(FiringScope::new(plan(10, 1, [holder(1, 1)])));
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::async_yields_async): the
        // scope's body keeps the handle of the task that it spawns, so the scope does not return an
        // awaitable value; the test awaits the task after the scope ends, as before. It was:
        // let task = super::scope(Arc::clone(&firing), async move {
        //     tokio::spawn(super::inherit(async move {
        //         released.await.expect("the test releases the task");
        //         super::current()
        //             .expect("the task inherits the firing")
        //             .charge(&[[1; 32]], 4, 0, Vec::new())
        //     }))
        // })
        // .await;
        let mut spawned = None;
        super::scope(Arc::clone(&firing), async {
            spawned = Some(tokio::spawn(super::inherit(async move {
                released.await.expect("the test releases the task");
                super::current()
                    .expect("the task inherits the firing")
                    .owner_charge(&[[1; 32]], 4, 0, Vec::new())
            })));
        })
        .await;
        let task = spawned.expect("the scope's body spawns the task");
        let used = match wait {
            true => {
                assert!(
                    tokio::time::timeout(STAYS_OPEN_FOR, firing.tasks_ended(None))
                        .await
                        .is_err(),
                    "the wait lasts while the task runs"
                );
                release.send(()).expect("the task waits for its release");
                tokio::time::timeout(ENDS_WITHIN, firing.tasks_ended(None))
                    .await
                    .expect("the wait ends with the task");
                within_usage(firing.finish())
            }
            false => {
                let used = within_usage(firing.finish());
                release.send(()).expect("the task waits for its release");
                used
            }
        };
        tokio::time::timeout(ENDS_WITHIN, task)
            .await
            .expect("the task ends")
            .expect("the task was not aborted")
            .expect("the task's charge fits the bound");
        let expected = match wait {
            true => 4,
            false => 0,
        };
        assert_eq!(used, expected, "the firing waited for its task: {wait}");
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8): while
/// a task waits for the tasks of a firing, it does not count in the progress of its evaluation,
/// so a replay whose other tasks all wait on recorded operations is declared stalled (the stall
/// rule of trace/replay/progress.rs). The task that ends last counts the waiter again before it
/// stops counting itself, so the count never falls to the parked tasks alone between the two,
/// and no false stall is declared. The evaluation counts the waiter and the task: 1 while the
/// waiter waits, 2 when the task ends and counts the waiter, 1 when the task stops counting.
#[tokio::test]
async fn the_waiter_of_a_firing_hands_its_count_to_the_last_task() {
    let firing = Arc::new(FiringScope::new(plan(10, 1, [holder(1, 1)])));
    let progress = CountedProgress::counting(2);
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let task = {
        let in_scope = ScopeTask::enter(Arc::clone(&firing));
        let progress = evaluation_progress(&progress);
        tokio::spawn(async move {
            released.await.expect("the test releases the task");
            drop(in_scope);
            progress.finish();
        })
    };
    let waiter = {
        let firing = Arc::clone(&firing);
        let progress = evaluation_progress(&progress);
        tokio::spawn(async move { firing.tasks_ended(Some(progress)).await })
    };
    tokio::time::timeout(ENDS_WITHIN, async {
        while progress.counts().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the waiter starts to wait");
    assert_eq!(
        progress.counts(),
        [1],
        "the waiter does not count while it waits"
    );
    release.send(()).expect("the task waits for its release");
    tokio::time::timeout(ENDS_WITHIN, task)
        .await
        .expect("the task ends")
        .expect("the task was not aborted");
    tokio::time::timeout(ENDS_WITHIN, waiter)
        .await
        .expect("the wait ends")
        .expect("the waiter was not aborted");
    assert_eq!(
        progress.counts(),
        [1, 2, 1],
        "the last task counts the waiter again before it stops counting"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 8): a wait
/// that ends before the last task of the firing ends, as a cancelled wait does, counts its waiter
/// again, once: the end of the last task then counts nothing more. A wait on a firing with no
/// running task returns at once and leaves the count alone.
#[tokio::test]
async fn a_cancelled_wait_counts_its_waiter_again_once() {
    let firing = Arc::new(FiringScope::new(plan(10, 1, [holder(1, 1)])));
    let progress = CountedProgress::counting(2);
    let in_scope = ScopeTask::enter(Arc::clone(&firing));
    assert!(
        tokio::time::timeout(
            STAYS_OPEN_FOR,
            firing.tasks_ended(Some(evaluation_progress(&progress)))
        )
        .await
        .is_err(),
        "the task still runs"
    );
    assert_eq!(progress.counts(), [1, 2]);
    drop(in_scope);
    assert_eq!(progress.counts(), [1, 2], "the waiter is counted once");
    tokio::time::timeout(
        ENDS_WITHIN,
        firing.tasks_ended(Some(evaluation_progress(&progress))),
    )
    .await
    .expect("no task runs");
    assert_eq!(progress.counts(), [1, 2]);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6): a scope that collects a firing of the close adds the firing to the collection when
/// it finishes, with the summed usage of its charges within the bound and with the bound when it
/// is exhausted. A scope with no collection adds nothing.
#[test]
fn a_close_firing_is_collected_with_its_usage_when_it_finishes() {
    let firing = plan(10, 1, [holder(1, 1)]);
    let finished = Arc::new(SegQueue::new());
    let collected = |id: u8| {
        FiringScope::new(firing.clone()).collected_by(Some(
            CloseFiring::started([id; 32], &firing, Arc::clone(&finished))
                .expect("the payer of the plan is a holder"),
        ))
    };
    let within = collected(7);
    within
        .owner_charge(&[[1; 32]], 4, 0, vec![draw(1, 4)])
        .expect("the first charge fits");
    within
        .owner_charge(&[[1; 32]], 3, 0, vec![draw(1, 3)])
        .expect("the second charge fits");
    assert!(matches!(within.finish(), Finished::Within { used: 7, .. }));
    let exhausted = collected(8);
    assert!(matches!(
        exhausted.owner_charge(&[[1; 32]], 11, 0, vec![draw(1, 1)]),
        Err(InterpreterError::FiringExhausted)
    ));
    assert!(matches!(exhausted.finish(), Finished::Exhausted {
        bound: 10,
        ..
    }));
    let uncollected = FiringScope::new(firing.clone());
    uncollected
        .owner_charge(&[[1; 32]], 2, 0, vec![draw(1, 2)])
        .expect("the charge fits");
    assert!(matches!(uncollected.finish(), Finished::Within {
        used: 2,
        ..
    }));
    let mut firings = Vec::with_capacity(finished.len());
    while let Some(firing) = finished.pop() {
        firings.push(firing);
    }
    assert_eq!(firings, vec![
        NativeFiringUsage {
            firing_id: [7; 32],
            payer: vec![[1; 32]],
            bound: 10,
            charged: 7,
            exhausted: false,
        },
        NativeFiringUsage {
            firing_id: [8; 32],
            payer: vec![[1; 32]],
            bound: 10,
            charged: 10,
            exhausted: true,
        },
    ]);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6; design :2053-2057): the id of a firing of the close is Blake2b256("f1r3node:firing:v1"
/// ‖ `merged_rand`), where `merged_rand` merges the random state of the body with the random
/// states of the data, in that order. A COMM with no data has no id.
#[test]
fn a_close_firing_id_hashes_the_domain_and_the_merged_random_state() {
    let seeds: [&[u8]; 3] = [b"body", b"first datum", b"second datum"];
    let body = models::rhoapi::ParWithRandom {
        random_state: Blake2b512Random::create_from_bytes(seeds[0]).to_bytes(),
        ..Default::default()
    };
    let mut data = Vec::with_capacity(2);
    data.extend(
        seeds[1..]
            .iter()
            .map(|seed| models::rhoapi::ListParWithRandom {
                random_state: Blake2b512Random::create_from_bytes(seed).to_bytes(),
                ..Default::default()
            }),
    );
    let mut randoms = Vec::with_capacity(seeds.len());
    randoms.extend(
        seeds
            .iter()
            .map(|seed| Blake2b512Random::create_from_bytes(seed)),
    );
    let merged_rand = Blake2b512Random::merge(randoms).to_bytes();
    let mut input = Vec::with_capacity(b"f1r3node:firing:v1".len() + merged_rand.len());
    input.extend_from_slice(b"f1r3node:firing:v1");
    input.extend_from_slice(&merged_rand);
    assert_eq!(
        close_firing_id(&body, &data)
            .expect("a COMM with data has an id")
            .to_vec(),
        Blake2b256::hash(input)
    );
    assert!(matches!(
        close_firing_id(&body, &[]),
        Err(InterpreterError::BugFoundError(_))
    ));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request B2-1 of
/// S5-R; recording-format revision 2, Point 1 (b)): the fold exhausts a firing for a charge that
/// the holds cannot cover. The pending draws are dropped, and every later step is refused.
#[test]
fn firing_exhaust_exhausts_the_fold_state_and_drops_its_draws() {
    let firing = plan(10, 1, [holder(1, 1)]);
    let mut state = FiringState::default();
    firing_step(&mut state, &firing, &[[1; 32]], 2, 0, vec![draw(1, 2)])
        .expect("the first step fits");
    assert_eq!(state.pending, vec![draw(1, 2)]);
    firing_exhaust(&mut state);
    assert!(state.exhausted);
    assert!(
        state.pending.is_empty(),
        "exhaustion drops the pending draws"
    );
    assert_eq!(
        firing_step(&mut state, &firing, &[[1; 32]], 1, 0, vec![draw(1, 1)]),
        Err(FiringExhausted),
        "exhaustion is sticky"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request B2-1 of
/// S5-R; recording-format revision 2, Point 1 (a)): the recorder exhausts a scope for a charge that
/// the holds cannot cover. The deferred operations are dropped, a later charge is refused, and the
/// firing finishes exhausted with its bound.
#[test]
fn exhausting_a_scope_refuses_later_charges_and_finishes_exhausted() {
    let scope = FiringScope::new(plan(10, 1, [holder(1, 1)]));
    scope
        .owner_charge(&[[1; 32]], 3, 0, vec![draw(1, 3)])
        .expect("the charge fits");
    scope.defer(Box::new(|| Box::pin(async { Ok(()) })));
    scope.exhaust();
    assert!(scope.is_exhausted());
    assert!(
        scope
            .state
            .lock()
            .expect("the firing state")
            .deferred
            .is_empty(),
        "exhaustion drops the deferred operations"
    );
    assert!(matches!(
        scope.owner_charge(&[[1; 32]], 1, 0, vec![draw(1, 1)]),
        Err(InterpreterError::FiringExhausted)
    ));
    assert!(matches!(
        scope.finish(),
        Finished::Exhausted { payer, bound: 10, comm_used: 0 } if payer == [1; 32]
    ));
}
