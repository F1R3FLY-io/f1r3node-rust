#[allow(dead_code)]
#[path = "planned_deep_fixture.rs"]
mod planned_deep_fixture;

use std::collections::BTreeMap;

use models::rhoapi::{
    CostRegion, CostSignature, CostSignatureAtom, Expr, Match, MatchCase, New, Par, Receive,
    ReceiveBind, Send, Var,
};
use models::rust::rholang::match_path::encode_match_path;
use models::rust::rholang::match_schema_tables::ParCursor;
use models::rust::utils::{
    new_elist_par, new_freevar_expr, new_freevar_par, new_gbool_par, new_gint_expr, new_gint_par,
    new_gstring_par,
};
use pathmap::PathMap;
use proptest::prelude::*;
use rspace_plus_plus::rspace::rho_path::{encode_structural_sequence, RhoPathQuery};

#[cfg(feature = "matcher-decline-counters")]
use super::projection_rules::declines;
use super::r#match::rho_path_query_cursor_atom;
use super::recursive_oracle::spatial_matcher::{
    SpatialMatcher as RecursiveSpatialMatcher, SpatialMatcherContext as RecursiveContext,
};
use super::spatial_matcher::{SpatialMatcher, SpatialMatcherContext};
#[cfg(feature = "matcher-decline-counters")]
use super::spatial_matcher_pda::match_dynamic_root_rows_against_themselves;
use super::spatial_matcher_pda::{
    match_ac_query, match_ac_query_acceptance, new_ac_query, new_ac_query_acceptance,
    receive_ac_query, receive_ac_query_acceptance, receive_bind_ac_query,
    receive_bind_ac_query_acceptance,
};
#[cfg(feature = "matcher-decline-counters")]
use super::{dynamic_root_decline_counts, DynamicRootDeclineCounts};

fn gint(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

fn free_variable() -> Par { new_freevar_par(0, Vec::new()) }

fn new_root(observed: Par) -> New {
    New {
        bind_count: 1,
        p: Some(observed),
        ..Default::default()
    }
}

fn receive_bind_root(observed: Par) -> ReceiveBind {
    ReceiveBind {
        patterns: vec![gint(1)],
        source: Some(observed),
        ..Default::default()
    }
}

fn receive_root(observed: Par) -> Receive {
    Receive {
        binds: vec![receive_bind_root(new_gstring_par(
            "dynamic-root".to_owned(),
            Vec::new(),
            false,
        ))],
        connective_used: observed.connective_used(),
        body: Some(observed),
        ..Default::default()
    }
}

fn match_root(observed: Par) -> Match {
    Match {
        target: Some(gint(5)),
        connective_used: observed.connective_used(),
        cases: vec![MatchCase {
            pattern: Some(gint(5)),
            source: Some(observed),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[cfg(feature = "matcher-decline-counters")]
fn send_on(datum: i64) -> Send {
    Send {
        chan: Some(new_gstring_par(
            "dynamic-root".to_owned(),
            Vec::new(),
            false,
        )),
        data: vec![gint(datum)],
        ..Default::default()
    }
}

#[cfg(feature = "matcher-decline-counters")]
fn counts_since(
    before: DynamicRootDeclineCounts,
    after: DynamicRootDeclineCounts,
) -> DynamicRootDeclineCounts {
    DynamicRootDeclineCounts {
        rows_compiled: after.rows_compiled - before.rows_compiled,
        rows_declined: after.rows_declined - before.rows_declined,
        declined_new: after.declined_new - before.declined_new,
        declined_receive: after.declined_receive - before.declined_receive,
        declined_match: after.declined_match - before.declined_match,
        declined_receive_bind: after.declined_receive_bind - before.declined_receive_bind,
        candidate_targets_offered: after.candidate_targets_offered
            - before.candidate_targets_offered,
    }
}

#[cfg(feature = "matcher-decline-counters")]
#[test]
fn dynamic_root_decline_counters_count_every_row_and_each_declined_root() {
    let before = dynamic_root_decline_counts();
    let verdicts = match_dynamic_root_rows_against_themselves(
        vec![new_root(gint(1)), new_root(gint(2))],
        vec![receive_root(gint(1)), receive_root(gint(2))],
        vec![match_root(gint(1)), match_root(gint(2))],
        vec![receive_bind_root(gint(1)), receive_bind_root(gint(2))],
        vec![send_on(1), send_on(2)],
    );
    let counted = counts_since(before, dynamic_root_decline_counts());
    assert_eq!(
        verdicts,
        [Some(()); 5],
        "every two-row AC list matches itself"
    );
    let [declined_new, declined_receive, declined_match, declined_receive_bind] =
        ["New", "Receive", "Match", "ReceiveBind"].map(|root| 2 * u64::from(declines(root)));
    assert_eq!(counted, DynamicRootDeclineCounts {
        rows_compiled: 10,
        rows_declined: declined_new + declined_receive + declined_match + declined_receive_bind,
        declined_new,
        declined_receive,
        declined_match,
        declined_receive_bind,
        ..counted
    });
    assert_eq!(
        DynamicRootDeclineCounts {
            rows_compiled: 10,
            rows_declined: 8,
            declined_new: 2,
            declined_receive: 2,
            declined_match: 2,
            declined_receive_bind: 2,
            candidate_targets_offered: 18,
        }
        .to_string(),
        "matcher-decline-counters rows_compiled=10 rows_declined=8 declined_new=2 \
         declined_receive=2 declined_match=2 declined_receive_bind=2 candidate_targets_offered=18"
    );
}

#[cfg(feature = "matcher-decline-counters")]
#[test]
fn dynamic_root_rows_decline_nothing_and_are_offered_only_their_equal_targets() {
    let before = dynamic_root_decline_counts();
    let verdicts = match_dynamic_root_rows_against_themselves(
        vec![new_root(gint(1)), new_root(gint(2))],
        vec![receive_root(gint(1)), receive_root(gint(2))],
        vec![match_root(gint(1)), match_root(gint(2))],
        vec![receive_bind_root(gint(1)), receive_bind_root(gint(2))],
        vec![send_on(1), send_on(2)],
    );
    let counted = counts_since(before, dynamic_root_decline_counts());
    assert_eq!(
        verdicts,
        [Some(()); 5],
        "every two-row AC list matches itself"
    );
    assert_eq!(
        counted,
        DynamicRootDeclineCounts {
            rows_compiled: 10,
            rows_declined: 0,
            declined_new: 0,
            declined_receive: 0,
            declined_match: 0,
            declined_receive_bind: 0,
            candidate_targets_offered: 10,
        },
        "no dynamic-root row declines its projection, and each row is offered only its equal target"
    );
}

fn assert_retained_prefixes_are_longer_than_one_byte(
    root: &str,
    queries: [Option<RhoPathQuery>; 2],
) {
    for (row, query) in ["ground", "dynamic"].into_iter().zip(queries) {
        let Some(query) = query else {
            panic!("{root}: the {row} AC row compiles no query, so it retains no prefix");
        };
        let retained = query.retained_prefix().len();
        assert!(
            retained > 1,
            "{root}: the {row} AC row retains {retained} bytes, not more than one"
        );
    }
}

#[test]
fn dynamic_root_retained_prefix_is_longer_than_one_byte_for_new() {
    assert_retained_prefixes_are_longer_than_one_byte("New", [
        new_ac_query(new_root(gint(7))),
        new_ac_query(new_root(free_variable())),
    ]);
}

#[test]
fn dynamic_root_retained_prefix_is_longer_than_one_byte_for_receive() {
    assert_retained_prefixes_are_longer_than_one_byte("Receive", [
        receive_ac_query(receive_root(gint(7))),
        receive_ac_query(receive_root(free_variable())),
    ]);
}

#[test]
fn dynamic_root_retained_prefix_is_longer_than_one_byte_for_match() {
    assert_retained_prefixes_are_longer_than_one_byte("Match", [
        match_ac_query(match_root(gint(7))),
        match_ac_query(match_root(free_variable())),
    ]);
}

#[test]
fn dynamic_root_retained_prefix_is_longer_than_one_byte_for_receive_bind() {
    assert_retained_prefixes_are_longer_than_one_byte("ReceiveBind", [
        receive_bind_ac_query(receive_bind_root(gint(7))),
        receive_bind_ac_query(receive_bind_root(free_variable())),
    ]);
}

type MatchOutcome = (Option<()>, BTreeMap<i32, Par>);

fn direct_match<T>(target: T, pattern: T) -> MatchOutcome
where SpatialMatcherContext: SpatialMatcher<T, T> {
    let mut context = SpatialMatcherContext::new();
    let verdict = context.spatial_match(target, pattern);
    (verdict, context.free_map)
}

fn oracle_match<T>(target: T, pattern: T) -> MatchOutcome
where RecursiveContext: RecursiveSpatialMatcher<T, T> {
    let mut context = RecursiveContext::new();
    let verdict = context.spatial_match(target, pattern);
    (verdict, context.free_map)
}

fn oracle_success_is_accepted(
    root: &str,
    oracle: MatchOutcome,
    pda: MatchOutcome,
    acceptance: Option<bool>,
) -> Result<(), TestCaseError> {
    prop_assert!(
        oracle.0.is_some(),
        "{root}: the recursive oracle must accept a pattern that differs only in ignored fields"
    );
    prop_assert_eq!(pda, oracle, "{}: the PDA and the oracle disagree", root);
    prop_assert_eq!(
        acceptance,
        Some(true),
        "{}: the AC row query rejected an oracle success across its ignored fields",
        root
    );
    Ok(())
}

#[derive(Clone, Debug)]
struct IgnoredNewFields {
    uri: Vec<String>,
    injections: BTreeMap<String, Par>,
    locally_free: Vec<u8>,
}

fn ignored_new_fields() -> impl Strategy<Value = IgnoredNewFields> {
    (
        prop::collection::vec(any::<u16>(), 0..3),
        prop::collection::btree_map(any::<u16>(), any::<i16>(), 0..3),
        prop::collection::vec(any::<u8>(), 0..3),
    )
        .prop_map(|(uris, injections, locally_free)| IgnoredNewFields {
            uri: uris
                .into_iter()
                .map(|seed| format!("rho:id:{seed}"))
                .collect(),
            injections: injections
                .into_iter()
                .map(|(name, value)| (format!("rho:io:{name}"), gint(i64::from(value))))
                .collect(),
            locally_free,
        })
}

#[derive(Clone, Debug)]
struct IgnoredMatchFields {
    free_count: i32,
    guard: Option<Par>,
    locally_free: Vec<u8>,
}

fn ignored_match_fields() -> impl Strategy<Value = IgnoredMatchFields> {
    (
        0_i32..4,
        prop::option::of(any::<bool>()),
        prop::collection::vec(any::<u8>(), 0..3),
    )
        .prop_map(|(free_count, guard, locally_free)| IgnoredMatchFields {
            free_count,
            guard: guard.map(|flag| new_gbool_par(flag, Vec::new(), false)),
            locally_free,
        })
}

fn singleton_list(element: Par) -> Par {
    new_elist_par(vec![element], Vec::new(), false, None, Vec::new(), false)
}

fn case_pattern(kind: u8, value: i16) -> Par {
    match kind {
        0 => gint(i64::from(value)),
        1 => free_variable(),
        _ => singleton_list(gint(i64::from(value))),
    }
}

fn ground_or_hole(value: i16, is_hole: bool, level: i32) -> Par {
    if is_hole {
        new_freevar_par(level, Vec::new())
    } else {
        gint(i64::from(value))
    }
}

fn ignored_cost_region() -> impl Strategy<Value = Option<CostRegion>> {
    prop::option::of(
        (
            any::<u32>(),
            any::<u64>(),
            any::<u64>(),
            prop::option::of(prop::collection::vec(any::<u8>(), 0..4)),
            any::<u32>(),
        )
            .prop_map(
                |(version, start_line, end_column, signer, ordinal)| CostRegion {
                    version,
                    start_line,
                    end_column,
                    signer: signer.map(|ground| CostSignature {
                        atoms: vec![CostSignatureAtom {
                            form: Some(models::rhoapi::cost_signature_atom::Form::Ground(ground)),
                        }],
                    }),
                    ordinal,
                    ..Default::default()
                },
            ),
    )
}

#[derive(Clone, Debug)]
struct IgnoredReceiveFields {
    peek: bool,
    bind_count: i32,
    condition: Option<Par>,
    locally_free: Vec<u8>,
    cost_region: Option<CostRegion>,
}

fn ignored_receive_fields() -> impl Strategy<Value = IgnoredReceiveFields> {
    (
        any::<bool>(),
        0_i32..4,
        prop::option::of(any::<bool>()),
        prop::collection::vec(any::<u8>(), 0..3),
        ignored_cost_region(),
    )
        .prop_map(|(peek, bind_count, condition, locally_free, cost_region)| {
            IgnoredReceiveFields {
                peek,
                bind_count,
                condition: condition.map(|flag| new_gbool_par(flag, Vec::new(), false)),
                locally_free,
                cost_region,
            }
        })
}

#[derive(Clone, Debug)]
struct IgnoredReceiveBindFields {
    remainder: Option<Var>,
    free_count: i32,
    cost_region: Option<CostRegion>,
}

fn ignored_receive_bind_fields() -> impl Strategy<Value = IgnoredReceiveBindFields> {
    (prop::option::of(0_i32..3), 0_i32..4, ignored_cost_region()).prop_map(
        |(remainder, free_count, cost_region)| IgnoredReceiveBindFields {
            remainder: remainder.map(|level| Var {
                var_instance: Some(models::rhoapi::var::VarInstance::FreeVar(level)),
            }),
            free_count,
            cost_region,
        },
    )
}

fn bind_of(patterns: Vec<Par>, source: Par, fields: IgnoredReceiveBindFields) -> ReceiveBind {
    ReceiveBind {
        patterns,
        source: Some(source),
        remainder: fields.remainder,
        free_count: fields.free_count,
        cost_region: fields.cost_region,
    }
}

fn bind_patterns(elements: Vec<(u8, i16)>) -> Vec<Par> {
    elements
        .into_iter()
        .map(|(kind, value)| case_pattern(kind, value))
        .collect()
}

fn every_permutation(count: usize) -> Vec<Vec<usize>> {
    let mut order = (0..count).collect::<Vec<_>>();
    let mut permutations = Vec::with_capacity((1..=count).product());
    loop {
        permutations.push(order.clone());
        let Some(pivot) = (1..count)
            .rev()
            .find(|&index| order[index - 1] < order[index])
        else {
            return permutations;
        };
        let successor = (pivot..count)
            .rev()
            .find(|&index| order[index] > order[pivot - 1])
            .expect("a suffix element exceeds the pivot of a non-final permutation");
        order.swap(pivot - 1, successor);
        order[pivot..].reverse();
    }
}

fn every_order_of_the_binds_is_accepted(
    target_binds: &[ReceiveBind],
    body: &Par,
    persistent: bool,
    pattern: &Receive,
) -> Result<(), TestCaseError> {
    for order in every_permutation(target_binds.len()) {
        let binds = order
            .iter()
            .map(|&index| target_binds[index].clone())
            .collect::<Vec<_>>();
        let target = Receive {
            binds: binds.clone(),
            body: Some(body.clone()),
            persistent,
            ..Default::default()
        };
        let oracle = oracle_match(target.clone(), pattern.clone());
        prop_assert!(
            oracle.0.is_some(),
            "Receive: the recursive oracle must accept every order of the target's binds"
        );
        prop_assert_eq!(
            direct_match(target.clone(), pattern.clone()),
            oracle,
            "Receive: the PDA and the oracle disagree on an order of the binds"
        );
        prop_assert_eq!(
            receive_ac_query_acceptance(target, pattern.clone()),
            Some(true),
            "Receive: the AC row query rejected an oracle success across a permutation of its binds"
        );
        for pattern_bind in &pattern.binds {
            for target_bind in &binds {
                if let (Some(()), _) = oracle_match(target_bind.clone(), pattern_bind.clone()) {
                    prop_assert_eq!(
                        receive_bind_ac_query_acceptance(target_bind.clone(), pattern_bind.clone()),
                        Some(true),
                        "ReceiveBind: the AC row query rejected the bind the oracle pairs it with"
                    );
                }
            }
        }
    }
    Ok(())
}

fn obstacle_par(head: Expr, kind: u8, first: i16, second: i16) -> Par {
    match kind {
        0 | 1 => Par::default().with_exprs(vec![head, new_gint_expr(i64::from(second) + 65_536)]),
        _ => Par::default().with_exprs(vec![head]).with_sends(vec![Send {
            chan: Some(gint(i64::from(second))),
            data: vec![gint(i64::from(first))],
            ..Default::default()
        }]),
    }
}

fn multi_component_obstacle(
    kind: u8,
    first: i16,
    second: i16,
    level: i32,
) -> (Par, Par, Option<u32>) {
    let target = obstacle_par(new_gint_expr(i64::from(first)), kind, first, second);
    match kind {
        1 | 3 => (
            target,
            obstacle_par(new_freevar_expr(level), kind, first, second).with_connective_used(true),
            Some(u32::try_from(level).expect("free-variable levels are nonnegative")),
        ),
        _ => (target.clone(), target, None),
    }
}

fn nested_par_is_wildcarded<T>(
    root: &str,
    target: T,
    pattern: T,
    published: &[u32],
    hidden: Option<u32>,
    wrap: Option<fn(T) -> Par>,
    connective_used: bool,
) -> Result<(), TestCaseError>
where
    T: Clone,
    for<'a> ParCursor<'a>: From<&'a T>,
    SpatialMatcherContext: SpatialMatcher<T, T>,
    RecursiveContext: RecursiveSpatialMatcher<T, T>,
{
    let mut captures = PathMap::new();
    let Some(atom) = rho_path_query_cursor_atom(ParCursor::from(&pattern), false, &mut captures)
    else {
        return Err(TestCaseError::fail(format!(
            "{root}: the query declines a root whose only obstacle is a multi-component nested Par"
        )));
    };
    prop_assert_eq!(
        captures.val_count(),
        published.len(),
        "{}: the query publishes other captures than the levels outside the wildcarded Par",
        root
    );
    for level in published {
        prop_assert!(
            captures.contains(level.to_be_bytes()),
            "{}: the query does not publish the outside level {}",
            root,
            level
        );
    }
    if let Some(level) = hidden {
        prop_assert!(
            !captures.contains(level.to_be_bytes()),
            "{}: the query publishes level {} from inside the wildcarded Par",
            root,
            level
        );
    }
    let oracle = oracle_match(target.clone(), pattern.clone());
    prop_assert!(
        oracle.0.is_some(),
        "{}: the recursive oracle must accept the ground instance of the pattern",
        root
    );
    prop_assert_eq!(
        direct_match(target.clone(), pattern.clone()),
        oracle,
        "{}: the PDA and the oracle disagree",
        root
    );
    if let Some(wrap) = wrap {
        let wrapped_target = wrap(target.clone());
        let wrapped_pattern = wrap(pattern).with_connective_used(connective_used);
        let wrapped_oracle = oracle_match::<Par>(wrapped_target.clone(), wrapped_pattern.clone());
        prop_assert!(
            wrapped_oracle.0.is_some(),
            "{}: the recursive oracle must accept the Par that holds the root",
            root
        );
        prop_assert_eq!(
            direct_match::<Par>(wrapped_target, wrapped_pattern),
            wrapped_oracle,
            "{}: the PDA and the oracle disagree on the Par that holds the root",
            root
        );
    }
    let structure =
        encode_structural_sequence([encode_match_path(ParCursor::from(&target)).as_slice()]);
    prop_assert!(
        RhoPathQuery::structural_sequence([atom], false).matches_structure(&structure),
        "{}: the query rejected an oracle success across a multi-component nested Par",
        root
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(64)
    })]

    #[test]
    fn dynamic_root_query_accepts_oracle_successes_across_ignored_fields_for_new(
        bind_count in 0_i32..=4,
        body in any::<i16>(),
        body_is_hole in any::<bool>(),
        target_fields in ignored_new_fields(),
        pattern_fields in ignored_new_fields(),
    ) {
        let target = New {
            bind_count,
            p: Some(gint(i64::from(body))),
            uri: target_fields.uri,
            injections: target_fields.injections,
            locally_free: target_fields.locally_free,
        };
        let pattern = New {
            bind_count,
            p: Some(if body_is_hole {
                free_variable()
            } else {
                gint(i64::from(body))
            }),
            uri: pattern_fields.uri,
            injections: pattern_fields.injections,
            locally_free: pattern_fields.locally_free,
        };
        let acceptance = new_ac_query_acceptance(target.clone(), pattern.clone());
        let oracle = oracle_match(target.clone(), pattern.clone());
        oracle_success_is_accepted("New", oracle, direct_match(target, pattern), acceptance)?;
    }

    #[test]
    fn dynamic_root_query_accepts_oracle_successes_across_ignored_fields_for_match(
        scrutinee in any::<i16>(),
        scrutinee_is_hole in any::<bool>(),
        case_kind in 0_u8..3,
        case_value in any::<i16>(),
        source in any::<i16>(),
        source_is_hole in any::<bool>(),
        target_fields in ignored_match_fields(),
        pattern_fields in ignored_match_fields(),
    ) {
        let case = case_pattern(case_kind, case_value);
        let target = Match {
            target: Some(gint(i64::from(scrutinee))),
            cases: vec![MatchCase {
                pattern: Some(case.clone()),
                source: Some(gint(i64::from(source))),
                free_count: target_fields.free_count,
                guard: target_fields.guard,
            }],
            locally_free: target_fields.locally_free,
            connective_used: false,
        };
        let source_level = i32::from(scrutinee_is_hole);
        let pattern = Match {
            target: Some(if scrutinee_is_hole {
                free_variable()
            } else {
                gint(i64::from(scrutinee))
            }),
            cases: vec![MatchCase {
                pattern: Some(case),
                source: Some(if source_is_hole {
                    new_freevar_par(source_level, Vec::new())
                } else {
                    gint(i64::from(source))
                }),
                free_count: pattern_fields.free_count,
                guard: pattern_fields.guard,
            }],
            locally_free: pattern_fields.locally_free,
            connective_used: scrutinee_is_hole || source_is_hole,
        };
        let acceptance = match_ac_query_acceptance(target.clone(), pattern.clone());
        let oracle = oracle_match(target.clone(), pattern.clone());
        oracle_success_is_accepted("Match", oracle, direct_match(target, pattern), acceptance)?;
    }

    #[test]
    fn dynamic_root_query_accepts_oracle_successes_across_ignored_fields_for_receive(
        persistent in any::<bool>(),
        elements in prop::collection::vec((0_u8..3, any::<i16>()), 0..3),
        source in any::<i16>(),
        source_is_hole in any::<bool>(),
        body in any::<i16>(),
        body_is_hole in any::<bool>(),
        target_fields in ignored_receive_fields(),
        pattern_fields in ignored_receive_fields(),
        target_bind_fields in ignored_receive_bind_fields(),
        pattern_bind_fields in ignored_receive_bind_fields(),
    ) {
        let patterns = bind_patterns(elements);
        let pattern_bind_fields = if source_is_hole {
            pattern_bind_fields
        } else {
            target_bind_fields.clone()
        };
        let target = Receive {
            binds: vec![bind_of(patterns.clone(), gint(i64::from(source)), target_bind_fields)],
            body: Some(gint(i64::from(body))),
            persistent,
            peek: target_fields.peek,
            bind_count: target_fields.bind_count,
            locally_free: target_fields.locally_free,
            connective_used: false,
            condition: target_fields.condition,
            cost_region: target_fields.cost_region,
        };
        let pattern = Receive {
            binds: vec![bind_of(
                patterns,
                ground_or_hole(source, source_is_hole, 0),
                pattern_bind_fields,
            )],
            body: Some(ground_or_hole(body, body_is_hole, i32::from(source_is_hole))),
            persistent,
            peek: pattern_fields.peek,
            bind_count: pattern_fields.bind_count,
            locally_free: pattern_fields.locally_free,
            connective_used: source_is_hole || body_is_hole,
            condition: pattern_fields.condition,
            cost_region: pattern_fields.cost_region,
        };
        let acceptance = receive_ac_query_acceptance(target.clone(), pattern.clone());
        let oracle = oracle_match(target.clone(), pattern.clone());
        oracle_success_is_accepted("Receive", oracle, direct_match(target, pattern), acceptance)?;
    }

    #[test]
    fn dynamic_root_query_accepts_oracle_successes_across_ignored_fields_for_receive_bind(
        elements in prop::collection::vec((0_u8..3, any::<i16>()), 0..4),
        source in any::<i16>(),
        source_is_hole in any::<bool>(),
        target_fields in ignored_receive_bind_fields(),
        pattern_fields in ignored_receive_bind_fields(),
    ) {
        let patterns = bind_patterns(elements);
        let target = bind_of(patterns.clone(), gint(i64::from(source)), target_fields);
        let pattern = bind_of(patterns, ground_or_hole(source, source_is_hole, 0), pattern_fields);
        let acceptance = receive_bind_ac_query_acceptance(target.clone(), pattern.clone());
        let oracle = oracle_match(target.clone(), pattern.clone());
        oracle_success_is_accepted(
            "ReceiveBind",
            oracle,
            direct_match(target, pattern),
            acceptance,
        )?;
    }

    #[test]
    fn dynamic_root_query_accepts_oracle_successes_across_every_permutation_of_two_and_three_binds(
        binds in prop::collection::vec(
            (any::<i16>(), any::<bool>(), prop::option::of((0_u8..3, any::<i16>()))),
            2..=3,
        ),
        persistent in any::<bool>(),
        body in any::<i16>(),
        body_is_hole in any::<bool>(),
    ) {
        let mut holes = 0;
        let mut target_binds = Vec::with_capacity(binds.len());
        let mut pattern_binds = Vec::with_capacity(binds.len());
        for (index, (source, source_is_hole, extra)) in (0_i64..).zip(binds) {
            let patterns = std::iter::once(gint(index))
                .chain(extra.map(|(kind, value)| case_pattern(kind, value)))
                .collect::<Vec<_>>();
            target_binds.push(ReceiveBind {
                patterns: patterns.clone(),
                source: Some(gint(i64::from(source))),
                ..Default::default()
            });
            pattern_binds.push(ReceiveBind {
                patterns,
                source: Some(ground_or_hole(source, source_is_hole, holes)),
                ..Default::default()
            });
            holes += i32::from(source_is_hole);
        }
        let pattern = Receive {
            binds: pattern_binds,
            body: Some(ground_or_hole(body, body_is_hole, holes)),
            persistent,
            connective_used: holes > 0 || body_is_hole,
            ..Default::default()
        };
        every_order_of_the_binds_is_accepted(
            &target_binds,
            &gint(i64::from(body)),
            persistent,
            &pattern,
        )?;
    }

    #[test]
    fn dynamic_root_query_wildcards_a_multi_component_nested_par(
        root in 0_u8..5,
        kind in 0_u8..4,
        first in any::<i16>(),
        second in any::<i16>(),
        outside in any::<i16>(),
        outside_is_hole in any::<bool>(),
    ) {
        const NO_LEVEL: &[u32] = &[];
        const LEVEL_ZERO: &[u32] = &[0];
        let (outside_hole, published) = match (root, outside_is_hole) {
            (0 | 3, _) => (false, NO_LEVEL),
            (1, hole) => (hole, NO_LEVEL),
            (_, true) => (true, LEVEL_ZERO),
            (_, false) => (false, NO_LEVEL),
        };
        let level = i32::from(outside_hole);
        let (target_obstacle, pattern_obstacle, hidden) =
            multi_component_obstacle(kind, first, second, level);
        let connective_used = outside_hole || hidden.is_some();
        let outside_target = gint(i64::from(outside));
        let outside_pattern = ground_or_hole(outside, outside_hole, 0);
        match root {
            0 => nested_par_is_wildcarded(
                "New",
                new_root(target_obstacle),
                new_root(pattern_obstacle),
                published,
                hidden,
                Some(|value: New| Par::default().with_news(vec![value])),
                connective_used,
            )?,
            1 => nested_par_is_wildcarded(
                "Receive",
                Receive {
                    binds: vec![receive_bind_root(outside_target)],
                    body: Some(target_obstacle),
                    ..Default::default()
                },
                Receive {
                    binds: vec![receive_bind_root(outside_pattern)],
                    body: Some(pattern_obstacle),
                    connective_used,
                    ..Default::default()
                },
                published,
                hidden,
                Some(|value: Receive| Par::default().with_receives(vec![value])),
                connective_used,
            )?,
            2 => nested_par_is_wildcarded(
                "Match",
                Match {
                    target: Some(outside_target),
                    cases: vec![MatchCase {
                        pattern: Some(gint(5)),
                        source: Some(target_obstacle),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Match {
                    target: Some(outside_pattern),
                    cases: vec![MatchCase {
                        pattern: Some(gint(5)),
                        source: Some(pattern_obstacle),
                        ..Default::default()
                    }],
                    connective_used,
                    ..Default::default()
                },
                published,
                hidden,
                Some(|value: Match| Par::default().with_matches(vec![value])),
                connective_used,
            )?,
            3 => nested_par_is_wildcarded(
                "ReceiveBind",
                receive_bind_root(target_obstacle),
                receive_bind_root(pattern_obstacle),
                published,
                hidden,
                None,
                connective_used,
            )?,
            _ => nested_par_is_wildcarded(
                "Send",
                Send {
                    chan: Some(outside_target),
                    data: vec![target_obstacle],
                    ..Default::default()
                },
                Send {
                    chan: Some(outside_pattern),
                    data: vec![pattern_obstacle],
                    connective_used,
                    ..Default::default()
                },
                published,
                hidden,
                Some(|value: Send| Par::default().with_sends(vec![value])),
                connective_used,
            )?,
        }
    }
}

const DEEP_ROOT_DEPTH: usize = 4_096;

fn on_a_one_mebibyte_thread(name: &str, check: fn()) {
    std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(1024 * 1024)
        .spawn(check)
        .expect("spawn the 1 MiB depth-4,096 thread")
        .join()
        .expect("the depth-4,096 thread completes on its 1 MiB stack");
}

fn deep_target_body() -> Par {
    Par::wrap_unary_elist(DEEP_ROOT_DEPTH, gint(99))
        .expect("canonical unary-list datum is representable")
}

fn deep_pattern_body() -> Par { planned_deep_fixture::nested_list_pattern(DEEP_ROOT_DEPTH) }

fn assert_deep_root_compiles_and_matches(
    root: &str,
    query: Option<RhoPathQuery>,
    acceptance: Option<bool>,
    matched: MatchOutcome,
) {
    let Some(query) = query else {
        panic!("{root}: the depth-4,096 pattern compiles no query");
    };
    let retained = query.retained_prefix().len();
    assert!(
        retained > 1,
        "{root}: the depth-4,096 query retains {retained} bytes, not more than one"
    );
    assert_eq!(
        acceptance,
        Some(true),
        "{root}: the depth-4,096 query rejects its matching target"
    );
    assert_eq!(
        matched,
        (Some(()), BTreeMap::from([(0, gint(99))])),
        "{root}: the production PDA binds the depth-4,096 terminal"
    );
}

#[test]
fn dynamic_root_depth_4096_pattern_compiles_and_matches_on_a_one_mebibyte_thread_for_new() {
    on_a_one_mebibyte_thread("depth-4096-new-root", || {
        let target = new_root(deep_target_body());
        let pattern = new_root(deep_pattern_body());
        assert_deep_root_compiles_and_matches(
            "New",
            new_ac_query(pattern.clone()),
            new_ac_query_acceptance(target.clone(), pattern.clone()),
            direct_match(target, pattern),
        );
    });
}

#[test]
fn dynamic_root_depth_4096_pattern_compiles_and_matches_on_a_one_mebibyte_thread_for_match() {
    on_a_one_mebibyte_thread("depth-4096-match-root", || {
        let target = match_root(deep_target_body());
        let pattern = match_root(deep_pattern_body());
        assert_deep_root_compiles_and_matches(
            "Match",
            match_ac_query(pattern.clone()),
            match_ac_query_acceptance(target.clone(), pattern.clone()),
            direct_match(target, pattern),
        );
    });
}

#[test]
fn dynamic_root_depth_4096_pattern_compiles_and_matches_on_a_one_mebibyte_thread_for_receive() {
    on_a_one_mebibyte_thread("depth-4096-receive-root", || {
        let target = receive_root(deep_target_body());
        let pattern = receive_root(deep_pattern_body());
        assert_deep_root_compiles_and_matches(
            "Receive",
            receive_ac_query(pattern.clone()),
            receive_ac_query_acceptance(target.clone(), pattern.clone()),
            direct_match(target, pattern),
        );
    });
}

#[test]
fn dynamic_root_depth_4096_pattern_compiles_and_matches_on_a_one_mebibyte_thread_for_receive_bind()
{
    on_a_one_mebibyte_thread("depth-4096-receive-bind-root", || {
        let target = receive_bind_root(deep_target_body());
        let pattern = receive_bind_root(deep_pattern_body());
        assert_deep_root_compiles_and_matches(
            "ReceiveBind",
            receive_bind_ac_query(pattern.clone()),
            receive_bind_ac_query_acceptance(target.clone(), pattern.clone()),
            direct_match(target, pattern),
        );
    });
}
