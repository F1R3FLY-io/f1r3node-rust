//! A finished value is given back at once. A term with a variable in place of each leaf is not
//! finished, so it takes the whole way, and must give the same value for the same charges. After a
//! substitution the protobuf forms are compared, which have the free variables and give the charge.

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    Bundle, EList, EMap, EPlus, ESet, ETuple, EVar, Expr, GDeployerId, GPrivate, GUnforgeable,
    KeyValuePair, Par, Send, Var,
};
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use models::rust::rholang::value::is_sorted_value;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::{var_eval_cost, Cost};
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::substitute::SubstituteTrait;
use rholang::rust::interpreter::test_utils::persistent_store_tester::create_test_space;
use rspace_plus_plus::rspace::rspace::RSpace;

fn expr(instance: ExprInstance) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(instance),
    }])
}

fn name(instance: UnfInstance) -> GUnforgeable {
    GUnforgeable {
        unf_instance: Some(instance),
    }
}

fn private(x: u8) -> GUnforgeable { name(UnfInstance::GPrivateBody(GPrivate { id: vec![x; 32] })) }

fn variable(index: usize) -> Par {
    expr(ExprInstance::EVarBody(EVar {
        v: Some(Var {
            var_instance: Some(VarInstance::BoundVar(index as i32)),
        }),
    }))
}

fn leaf() -> impl Strategy<Value = Par> {
    let deployer = |x| {
        name(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: vec![x; 3],
        }))
    };
    prop_oneof![
        1 => Just(Par::default()),
        1 => any::<bool>().prop_map(|x| expr(ExprInstance::GBool(x))),
        4 => (-2i64..3).prop_map(|x| expr(ExprInstance::GInt(x))),
        3 => "[ab]{0,2}".prop_map(|x| expr(ExprInstance::GString(x))),
        1 => "[ab]{0,2}".prop_map(|x| expr(ExprInstance::GUri(x))),
        1 => prop::collection::vec(0u8..3, 0..3).prop_map(|x| expr(ExprInstance::GByteArray(x))),
        3 => (0u8..3).prop_map(|x| Par::default().with_unforgeables(vec![private(x)])),
        1 => (0u8..2).prop_map(move |x| Par::default().with_unforgeables(vec![deployer(x)])),
    ]
}

/// Now and then a term that only looks like a finished value.
fn spoil(mut par: Par, kind: u32, n: i64) -> Par {
    match kind {
        0 => par.locally_free = vec![5],
        1 => par.connective_used = true,
        2 => par.exprs.push(Expr {
            expr_instance: Some(ExprInstance::GInt(n)),
        }),
        3 => par.unforgeables.push(private(n as u8)),
        4 => par.sends.push(Send {
            chan: Some(variable(0)),
            ..Default::default()
        }),
        5 => {
            let number = |n| Some(expr(ExprInstance::GInt(n)));
            par = expr(ExprInstance::EPlusBody(EPlus {
                p1: number(n),
                p2: number(1),
            }));
        }
        6..10 => {
            let Some(instance) = par.exprs.first_mut().and_then(|e| e.expr_instance.as_mut())
            else {
                return par;
            };
            let (locally_free, connective_used) = match instance {
                ExprInstance::EListBody(x) => (&mut x.locally_free, &mut x.connective_used),
                ExprInstance::ETupleBody(x) => (&mut x.locally_free, &mut x.connective_used),
                ExprInstance::ESetBody(x) => (&mut x.locally_free, &mut x.connective_used),
                ExprInstance::EMapBody(x) => (&mut x.locally_free, &mut x.connective_used),
                _ => return par,
            };
            if kind < 8 {
                *locally_free = vec![3];
            } else {
                *connective_used = true;
            }
        }
        _ => {}
    }
    par
}

fn term() -> impl Strategy<Value = Par> {
    let nested = leaf().prop_recursive(4, 32, 4, |inner| {
        let some = || prop::collection::vec(inner.clone(), 0..4);
        let pair = (inner.clone(), inner.clone()).prop_map(|(key, value)| KeyValuePair {
            key: Some(key),
            value: Some(value),
        });
        let list = some().prop_map(|ps| EList {
            ps,
            ..Default::default()
        });
        let tuple = some().prop_map(|ps| ETuple {
            ps,
            ..Default::default()
        });
        let set = some().prop_map(|ps| ESet {
            ps,
            ..Default::default()
        });
        // The keys of a map are distinct, also when they are sorted.
        let map = prop::collection::vec(pair, 0..4).prop_map(|mut kvs| {
            let mut keys = Vec::new();
            kvs.retain(|kv| {
                let key = ParSortMatcher::sort_match(kv.key.as_ref().expect("a key")).term;
                let fresh = !keys.contains(&key);
                keys.push(key);
                fresh
            });
            EMap {
                kvs,
                ..Default::default()
            }
        });
        let bundle = (inner.clone(), any::<[bool; 2]>()).prop_map(|(body, flags)| Bundle {
            body: Some(body),
            write_flag: flags[0],
            read_flag: flags[1],
        });
        let collection = prop_oneof![
            list.prop_map(|x| expr(ExprInstance::EListBody(x))),
            tuple.prop_map(|x| expr(ExprInstance::ETupleBody(x))),
            set.prop_map(|x| expr(ExprInstance::ESetBody(x))),
            map.prop_map(|x| expr(ExprInstance::EMapBody(x))),
            bundle.prop_map(|x| Par::default().with_bundles(vec![x])),
        ];
        (collection, 0u32..80, 0i64..3).prop_map(|(par, kind, n)| spoil(par, kind, n))
    });
    (nested, 0u32..4).prop_map(|(par, sorted)| match sorted {
        0 => par,
        _ => ParSortMatcher::sort_match(&par).term,
    })
}

fn encoded(par: &Par) -> Vec<u8> { par.encode_to_vec() }

/// Puts a variable in place of each leaf, of `count` leaves in all. Adds to `leaves` the leaf and
/// whether evaluation reaches it, which leaves out the bundles.
fn abstracted(par: &Par, count: usize, reached: bool, leaves: &mut Vec<(Par, bool)>) -> Par {
    let mut par = par.clone();
    let mut inner = |p: &mut Par, reached| *p = abstracted(p, count, reached, leaves);
    let mut is_leaf = par.exprs.len() + par.unforgeables.len() < 2
        && !par.connective_used
        && par.locally_free.is_empty()
        && par.sends.is_empty();
    for bundle in &mut par.bundles {
        is_leaf = false;
        bundle.body.iter_mut().for_each(|p| inner(p, false));
    }
    for instance in par.exprs.iter_mut().flat_map(|e| &mut e.expr_instance) {
        let ps = match instance {
            ExprInstance::EListBody(EList { ps, .. })
            | ExprInstance::ETupleBody(ETuple { ps, .. })
            | ExprInstance::ESetBody(ESet { ps, .. }) => ps,
            ExprInstance::EMapBody(EMap { kvs, .. }) => {
                is_leaf = false;
                for kv in kvs {
                    kv.key.iter_mut().for_each(|p| inner(p, reached));
                    kv.value.iter_mut().for_each(|p| inner(p, reached));
                }
                continue;
            }
            ExprInstance::EPlusBody(_) => {
                is_leaf = false;
                continue;
            }
            _ => continue,
        };
        is_leaf = false;
        ps.iter_mut().for_each(|p| inner(p, reached));
    }
    if is_leaf {
        leaves.push((par, reached));
        return variable(count.saturating_sub(leaves.len()));
    }
    par
}

#[tokio::test]
async fn a_finished_value_is_what_the_whole_way_gives() {
    let (_, reducer) = create_test_space::<RSpace<_, _, _, _>>().await;
    let substitute = &reducer.substitute;
    let evaluate = |par: &Par, env: &Env<Par>| {
        reducer.cost.set(Cost::unsafe_max());
        // Evaluation keeps the order of an unsorted set, and the next step sorts it.
        let value = ParSortMatcher::sort_match(&reducer.eval_expr(par, env).expect("a value"));
        (
            value.term,
            Cost::unsafe_max().value - reducer.cost.get().value,
        )
    };
    let mut runner = TestRunner::deterministic();
    let mut finished = 0;
    for _ in 0..30_000 {
        let par = term().new_tree(&mut runner).expect("a term").current();
        finished += usize::from(is_sorted_value(&par) && !par.exprs.is_empty());
        let mut leaves = Vec::new();
        abstracted(&par, 0, true, &mut leaves);
        let count = leaves.len();
        leaves.clear();
        let open = abstracted(&par, count, true, &mut leaves);
        let env = Env::new().extended(leaves.iter().map(|(leaf, _)| leaf.clone()));

        let sorted = |par: &Par| {
            let par = par.clone();
            encoded(&substitute.substitute(par, 0, &env).expect("a value"))
        };
        assert_eq!(sorted(&par), sorted(&open), "{par:?}");
        let unsorted = |par: &Par| {
            let par = par.clone();
            encoded(
                &substitute
                    .substitute_no_sort(par, 0, &env)
                    .expect("a value"),
            )
        };
        assert_eq!(unsorted(&par), unsorted(&open), "{par:?}");

        let (value, charge) = evaluate(&par, &env);
        let (whole, whole_charge) = evaluate(&open, &env);
        let reached = leaves.iter().filter(|(_, reached)| *reached);
        let variables: i64 = reached.map(|(leaf, _)| var_eval_cost(leaf).value).sum();
        assert_eq!(
            (value, charge + variables),
            (whole, whole_charge),
            "{par:?}"
        );
    }
    assert!(
        (5_000..25_000).contains(&finished),
        "{finished} finished values"
    );
}
