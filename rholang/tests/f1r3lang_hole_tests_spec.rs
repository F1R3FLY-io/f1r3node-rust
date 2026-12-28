#![cfg(feature = "f1r3lang-ddl")]

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{EList, EMethod, ESet, Expr, Par, Send};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::theory_check::{tested_fill, HoleTest};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_ground::{
    element_checked, node, scalar_par, ELEMENT_SORT,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rholang::rust::interpreter::{collection_kind, element_ground, scalar_kind};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const LABEL: &str =
    "f1r3lang-theory:abababababababababababababababababababababababababababababababab";
const AMPLE: i64 = 10_000_000;

fn expr(instance: ExprInstance) -> Par { scalar_par(instance) }

fn int(value: i64) -> Par { expr(ExprInstance::GInt(value)) }

fn list(ps: Vec<Par>) -> Par {
    expr(ExprInstance::EListBody(EList {
        ps,
        ..Default::default()
    }))
}

fn set(ps: Vec<Par>) -> Par {
    expr(ExprInstance::ESetBody(ESet {
        ps,
        ..Default::default()
    }))
}

fn ground() -> Par { node(LABEL, "Lit", vec![int(7)]) }

fn with_element(par: Par, index: usize, element: Par) -> Par {
    let mut par = par;
    match par.exprs[0].expr_instance.as_mut() {
        Some(ExprInstance::EListBody(list)) => list.ps[index] = element,
        _ => panic!("not a node"),
    }
    par
}

fn not_ground() -> Par {
    with_element(
        ground(),
        1,
        mettail_rholang_codegen::ground_marker_tag_par(LABEL, false),
    )
}

fn boxed(child: Par) -> Par { with_element(node(LABEL, "Box", vec![ground()]), 2, child) }

fn send(datum: Par) -> Par {
    Par::default().with_sends(vec![Send {
        chan: Some(expr(ExprInstance::GString("out".to_string()))),
        data: vec![datum],
        ..Default::default()
    }])
}

async fn inject(runtime: &RhoRuntimeImpl, par: &Par) -> (Option<String>, i64) {
    runtime.cost.set(Cost::create(AMPLE, "hole tests"));
    let result = runtime
        .reducer
        .inj(par.clone(), Blake2b512Random::create_from_bytes(&[7]))
        .await;
    (
        result.err().map(|error| match error {
            InterpreterError::OutOfPhlogistonsError => "out of phlo".to_string(),
            other => other.to_string(),
        }),
        AMPLE - runtime.cost.get().value,
    )
}

async fn stored(runtime: &RhoRuntimeImpl) -> Vec<Vec<u8>> {
    runtime
        .get_data(&expr(ExprInstance::GString("out".to_string())))
        .await
        .into_iter()
        .flat_map(|datum| datum.a.pars)
        .map(|par| par.encode_to_vec())
        .collect()
}

struct Run {
    error: Option<String>,
    spent: i64,
    out: Vec<Vec<u8>>,
}

async fn play_and_replay(par: &Par) -> Run {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut play_rt, replay_rt, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let (error, spent) = inject(&play_rt, par).await;
    let out = stored(&play_rt).await;
    let log = play_rt.take_event_log().await;
    replay_rt.rig(log).await.expect("rig");
    let (replay_error, replay_spent) = inject(&replay_rt, par).await;
    assert_eq!(error, replay_error, "play and replay give the same error");
    assert_eq!(spent, replay_spent, "play and replay spend the same");
    assert_eq!(
        out,
        stored(&replay_rt).await,
        "play and replay store the same"
    );
    Run { error, spent, out }
}

fn method(par: &Par) -> &EMethod {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::EMethodBody(method)),
        }] => method,
        _ => panic!("not one method call"),
    }
}

#[test]
fn the_fill_of_a_hole_is_wrapped_by_what_its_sort_asks() {
    assert_eq!(ELEMENT_SORT, "F1r3langTerm");
    let variable = models::rust::utils::new_boundvar_par(2, models::create_bit_vector(&[2]), false);

    let scalar = tested_fill(variable.clone(), HoleTest::Scalar("Int32"), 0);
    assert_eq!(method(&scalar).method_name, scalar_kind::METHOD);
    assert_eq!(method(&scalar).target.as_ref(), Some(&variable));

    let element = tested_fill(variable.clone(), HoleTest::Element, 0);
    assert_eq!(element, element_checked(variable.clone()));
    assert_eq!(method(&element).method_name, element_ground::METHOD);
    assert_eq!(method(&element).target.as_ref(), Some(&variable));
    assert!(method(&element).arguments.is_empty());

    let collection = tested_fill(variable.clone(), HoleTest::Collection("Set"), 0);
    let outer = method(&collection);
    assert_eq!(outer.method_name, element_ground::METHOD);
    let inner = method(outer.target.as_ref().unwrap());
    assert_eq!(inner.method_name, collection_kind::METHOD);
    assert_eq!(inner.target.as_ref(), Some(&variable));
    assert_eq!(inner.arguments, vec![expr(ExprInstance::GString(
        "Set".to_string()
    ))]);
    for wrapped in [&scalar, &element, &collection] {
        assert_eq!(wrapped.locally_free, variable.locally_free);
    }
}

#[tokio::test]
async fn a_value_at_the_element_sort_is_stored_bare_when_ground_and_refused_when_not() {
    let plain = play_and_replay(&send(node(LABEL, "Box", vec![ground()]))).await;
    assert_eq!(plain.error, None);

    let filled = boxed(tested_fill(ground(), HoleTest::Element, 0));
    let run = play_and_replay(&send(filled)).await;
    assert_eq!(run.error, None);
    assert_eq!(run.out, plain.out);
    assert_eq!(run.spent - plain.spent, 10);

    let refused = boxed(tested_fill(not_ground(), HoleTest::Element, 0));
    let run = play_and_replay(&send(refused)).await;
    assert!(
        run.error
            .as_deref()
            .is_some_and(|error| error.contains(element_ground::NOT_GROUND)),
        "{:?}",
        run.error
    );
    assert!(run.out.is_empty());
}

#[tokio::test]
async fn a_value_at_a_collection_sort_is_tested_for_its_kind_and_then_for_its_elements() {
    let elements = list(vec![int(1), ground()]);
    let plain = play_and_replay(&send(boxed(elements.clone()))).await;
    assert_eq!(plain.error, None);

    let filled = boxed(tested_fill(
        elements.clone(),
        HoleTest::Collection("List"),
        0,
    ));
    let run = play_and_replay(&send(filled)).await;
    assert_eq!(run.error, None);
    assert_eq!(run.out, plain.out);
    assert_eq!(run.spent - plain.spent, 23);

    let wrong = boxed(tested_fill(
        set(vec![int(1)]),
        HoleTest::Collection("List"),
        0,
    ));
    let run = play_and_replay(&send(wrong)).await;
    assert!(
        run.error
            .as_deref()
            .is_some_and(|error| error.contains(&collection_kind::not_of_kind("List", "a set"))),
        "{:?}",
        run.error
    );
    assert!(run.out.is_empty());

    let open = boxed(tested_fill(
        list(vec![int(1), not_ground()]),
        HoleTest::Collection("List"),
        0,
    ));
    let run = play_and_replay(&send(open)).await;
    assert!(
        run.error
            .as_deref()
            .is_some_and(|error| error.contains(element_ground::NOT_GROUND)),
        "{:?}",
        run.error
    );
    assert!(run.out.is_empty());

    let both = boxed(tested_fill(
        set(vec![not_ground()]),
        HoleTest::Collection("List"),
        0,
    ));
    let run = play_and_replay(&send(both)).await;
    assert!(
        run.error
            .as_deref()
            .is_some_and(|error| error.contains(&collection_kind::not_of_kind("List", "a set"))),
        "{:?}",
        run.error
    );
}
