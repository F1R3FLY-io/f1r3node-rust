// See rholang/src/test/scala/coop/rchain/rholang/interpreter/ReduceSpec.scala

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::connective::ConnectiveInstance::VarRefBody;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, Bundle, Connective, EDiv, EEq, EList, EMatches, EMethod, EMinus, EMinusMinus,
    EMod, EMult, ENeg, EPercentPercent, EPlus, EPlusPlus, ETuple, Expr, GDeployId, GPrivate,
    GUnforgeable, ListParWithRandom, Match, MatchCase, New, Par, ParWithRandom, Receive,
    ReceiveBind, Send, TaggedContinuation, VarRef,
};
use models::rust::par_map::ParMap;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set::ParSet;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::string_ops::StringOps;
use models::rust::utils::{
    new_boundvar_par, new_bundle_par, new_elist_expr, new_elist_par, new_eplus_par,
    new_eplus_par_gint, new_etuple_par, new_freevar_par, new_freevar_var, new_gbool_expr,
    new_gbool_par, new_gint_expr, new_gint_par, new_gstring_expr, new_gstring_par,
    new_wildcard_par,
};
use prost::Message;
use rholang::rust::interpreter::accounting::cost_accounting::CostAccounting;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::matcher::r#match::{data_size, Matcher};
use rholang::rust::interpreter::reduce::DebruijnInterpreter;
use rholang::rust::interpreter::rho_runtime::RhoISpace;
use rholang::rust::interpreter::test_utils::persistent_store_tester::create_test_space;
use rspace_plus_plus::rspace::internal::{Datum, Row, WaitingContinuation};
use rspace_plus_plus::rspace::r#match::Match as SpaceMatch;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

fn rand() -> Blake2b512Random { Blake2b512Random::create_from_bytes(&Vec::new()) }

struct DataMapEntry {
    data: Vec<Par>,
    rand: Blake2b512Random,
}

fn stored_datum(channel: &Par, data: ListParWithRandom) -> Datum<ListParWithRandom> {
    let size = data_size(&data);
    Datum::create(channel, data, false, size)
}

fn map_data(
    elements: HashMap<Par, (Vec<Par>, Blake2b512Random)>,
) -> HashMap<Vec<Par>, Row<BindPattern, ListParWithRandom, TaggedContinuation>> {
    let mapped_entries = elements.into_iter().map(|(channel, (data, rand))| {
        let entry = DataMapEntry { data, rand };

        let row = Row {
            data: vec![stored_datum(&channel, ListParWithRandom {
                pars: entry.data.clone(),
                random_state: entry.rand.to_bytes(),
                seal: None,
            })],
            wks: vec![],
        };

        (vec![channel], row)
    });

    mapped_entries.collect()
}

fn check_continuation(
    result: HashMap<Vec<Par>, Row<BindPattern, ListParWithRandom, TaggedContinuation>>,
    channels: Vec<Par>,
    bind_patterns: Vec<BindPattern>,
    body: ParWithRandom,
) -> bool {
    let mut expected_result = HashMap::new();
    expected_result.insert(channels.clone(), Row {
        data: Vec::new(),
        wks: vec![WaitingContinuation::create(
            &channels,
            &bind_patterns,
            &TaggedContinuation {
                tagged_cont: Some(TaggedCont::ParBody(body)),
                guard: None,
                seal: None,
            },
            false,
            BTreeSet::new(),
            bind_patterns
                .iter()
                .map(|pattern| Matcher.pattern_size(pattern))
                .collect(),
            None,
        )],
    });

    if result.len() != expected_result.len() {
        return false;
    }

    for (key, value) in &result {
        if let Some(expected_value) = expected_result.get(key) {
            if value != expected_value {
                return false;
            }
        } else {
            return false;
        }
    }

    true
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_simple_addition() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let add_expr = new_eplus_par_gint(7, 8, Vec::new(), false);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&add_expr, &env);
    let expected = vec![new_gint_expr(15)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_long_addition() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let add_expr = new_eplus_par_gint(i64::MAX, i64::MAX, Vec::new(), false);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&add_expr, &env);
    let expected = vec![new_gint_expr(i64::MAX.wrapping_mul(2))];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_simple_division() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let div_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EDivBody(EDiv {
            p1: Some(new_gint_par(15, Vec::new(), false)),
            p2: Some(new_gint_par(3, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&div_expr, &env);
    let expected = vec![new_gint_expr(5)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_return_error_for_division_by_zero() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let div_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EDivBody(EDiv {
            p1: Some(new_gint_par(1, Vec::new(), false)),
            p2: Some(new_gint_par(0, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&div_expr, &env);

    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        InterpreterError::ReduceError("Division by zero".to_string())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_simple_modulo() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let mod_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EModBody(EMod {
            p1: Some(new_gint_par(17, Vec::new(), false)),
            p2: Some(new_gint_par(5, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&mod_expr, &env);
    let expected = vec![new_gint_expr(2)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_return_error_for_modulo_by_zero() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let mod_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EModBody(EMod {
            p1: Some(new_gint_par(1, Vec::new(), false)),
            p2: Some(new_gint_par(0, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&mod_expr, &env);

    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        InterpreterError::ReduceError("Modulo by zero".to_string())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_simple_multiplication() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let mult_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMultBody(EMult {
            p1: Some(new_gint_par(3, Vec::new(), false)),
            p2: Some(new_gint_par(5, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&mult_expr, &env);
    let expected = vec![new_gint_expr(15)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_return_error_for_multiplication_overflow() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let mult_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMultBody(EMult {
            p1: Some(new_gint_par(i64::MAX, Vec::new(), false)),
            p2: Some(new_gint_par(2, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&mult_expr, &env);

    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        InterpreterError::ReduceError(format!(
            "Arithmetic overflow in multiplication: {} * {}",
            i64::MAX,
            2
        ))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_simple_subtraction() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let sub_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMinusBody(EMinus {
            p1: Some(new_gint_par(10, Vec::new(), false)),
            p2: Some(new_gint_par(3, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&sub_expr, &env);
    let expected = vec![new_gint_expr(7)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_simple_negation() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let neg_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ENegBody(ENeg {
            p: Some(new_gint_par(5, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&neg_expr, &env);
    let expected = vec![new_gint_expr(-5)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_return_error_for_negation_overflow() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let neg_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ENegBody(ENeg {
            p: Some(new_gint_par(i64::MIN, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&neg_expr, &env);

    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        InterpreterError::ReduceError("Arithmetic overflow in negation".to_string())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_return_error_for_division_overflow() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let div_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EDivBody(EDiv {
            p1: Some(new_gint_par(i64::MIN, Vec::new(), false)),
            p2: Some(new_gint_par(-1, Vec::new(), false)),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&div_expr, &env);

    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err(),
        InterpreterError::ReduceError("Arithmetic overflow in division".to_string())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_leave_ground_values_alone() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let ground_expr = new_gint_par(7, Vec::new(), false);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&ground_expr, &env);
    let expected = vec![new_gint_expr(7)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_handle_equality_between_arbitary_processes() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let eq_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EEqBody(EEq {
            p1: Some(GPrivateBuilder::new_par_from_string(String::from(
                "private_name",
            ))),
            p2: Some(GPrivateBuilder::new_par_from_string(String::from(
                "private_name",
            ))),
        })),
    }]);
    let env: Env<Par> = Env::new();
    let result = reducer.eval_expr(&eq_expr, &env);
    let expected = vec![new_gbool_expr(true)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_expr_should_substitute_before_comparison() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let eq_expr = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EEqBody(EEq {
            p1: Some(new_boundvar_par(0, Vec::new(), false)),
            p2: Some(new_boundvar_par(1, Vec::new(), false)),
        })),
    }]);

    let mut env: Env<Par> = Env::new();
    env = env.put(Par::default());
    env = env.put(Par::default());

    let result = reducer.eval_expr(&eq_expr, &env);
    let expected = vec![new_gbool_expr(true)];

    assert!(result.is_ok());
    assert_eq!(result.unwrap().exprs, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_bundle_should_evaluate_contents_of_bundle() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let channel = new_gstring_par(String::from("channel"), Vec::new(), false);
    let bundle_send = Par::default().with_bundles(vec![Bundle {
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(channel.clone()),
            data: vec![
                new_gint_par(7, Vec::new(), false),
                new_gint_par(8, Vec::new(), false),
                new_gint_par(9, Vec::new(), false),
            ],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        write_flag: false,
        read_flag: false,
    }]);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(bundle_send, &env, split_rand.clone()).await;
    assert!(result.is_ok());
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        channel,
        (
            vec![
                new_gint_par(7, Vec::new(), false),
                new_gint_par(8, Vec::new(), false),
                new_gint_par(9, Vec::new(), false),
            ],
            split_rand,
        ),
    );
    let expected_result = map_data(expected_elements);
    assert_eq!(space.to_map().await, expected_result);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_bundle_should_throw_an_error_if_names_are_used_against_their_polarity_1() {
    let (_space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    /* for (n <- @bundle+ { y } ) { }  -> for (n <- y) { }
     */
    let y = new_gstring_par(String::from("y"), Vec::new(), false);
    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![Par::default()],
            source: Some(new_bundle_par(y, true, false)),
            remainder: None,
            free_count: 0,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 0,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(receive, &env, rand()).await;
    assert!(result.is_err());
    if let Err(e) = result {
        assert_eq!(
            e,
            InterpreterError::ReduceError(String::from(
                "Trying to read from non-readable channel."
            ))
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_bundle_should_throw_an_error_if_names_are_used_against_their_polarity_2() {
    let (_space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    /* @bundle- { x } !(7) -> x!(7)
     */
    let x = new_gstring_par(String::from("channel"), Vec::new(), false);
    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_bundle_par(x, false, true)),
        data: vec![new_gint_par(7, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(send, &env, rand()).await;
    assert!(result.is_err());
    if let Err(e) = result {
        assert_eq!(
            e,
            InterpreterError::ReduceError(String::from("Trying to send on non-writeable channel."))
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_should_place_something_in_the_tuplespace() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let channel = new_gstring_par(String::from("channel"), Vec::new(), false);
    let split_rand = rand().split_byte(0);
    let send = Par::default().with_sends(vec![Send {
        chan: Some(channel.clone()),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    reducer.eval(send, &env, split_rand.clone()).await.unwrap();

    let result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        channel,
        (
            vec![
                new_gint_par(7, Vec::new(), false),
                new_gint_par(8, Vec::new(), false),
                new_gint_par(9, Vec::new(), false),
            ],
            split_rand,
        ),
    );
    let expected_result = map_data(expected_elements);
    assert_eq!(result, expected_result);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_par_with_129_sends_should_not_overflow_random_split() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let n = 129;
    let sends: Vec<Send> = (0..n)
        .map(|i| Send {
            chan: Some(new_gstring_par(format!("c{i}"), Vec::new(), false)),
            data: vec![new_gint_par(i, Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        })
        .collect();
    let par = Par::default().with_sends(sends);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(par, &env, rand().split_byte(0)).await;
    assert!(result.is_ok(), "reduction failed: {result:?}");

    let tuplespace = space.to_map().await;
    assert_eq!(tuplespace.len(), n as usize);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_should_verify_that_bundle_is_writeable_before_sending_on_bundle() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);

    /* @bundle+ { x } !(7) -> x!(7)
     */
    let channel = new_gstring_par(String::from("channel"), Vec::new(), false);
    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_bundle_par(channel.clone(), true, false)),
        data: vec![new_gint_par(7, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    reducer.eval(send, &env, split_rand.clone()).await.unwrap();

    let result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        channel,
        (vec![new_gint_par(7, Vec::new(), false)], split_rand),
    );
    let expected_result = map_data(expected_elements);
    assert_eq!(result, expected_result);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_single_channel_receive_should_place_something_in_the_tuplespace() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let channel = new_gstring_par(String::from("channel"), Vec::new(), false);
    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![
                new_freevar_par(0, Vec::new()),
                new_freevar_par(1, Vec::new()),
                new_freevar_par(2, Vec::new()),
            ],
            source: Some(channel.clone()),
            remainder: None,
            free_count: 0,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 3,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(receive, &env, split_rand.clone())
        .await
        .unwrap();

    let result = space.to_map().await;
    let bind_pattern = BindPattern {
        patterns: vec![
            new_freevar_par(0, Vec::new()),
            new_freevar_par(1, Vec::new()),
            new_freevar_par(2, Vec::new()),
        ],
        remainder: None,
        free_count: 0,
    };

    assert!(check_continuation(
        result,
        vec![channel],
        vec![bind_pattern],
        ParWithRandom {
            body: Some(Par::default()),
            random_state: split_rand.to_bytes()
        }
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_single_channel_receive_should_verify_that_bundle_is_readable_if_receiving_on_bundle(
) {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(1);

    /* for (@Nil <- @bundle- { y } ) { }  -> for (n <- y) { }
     */
    let y = new_gstring_par(String::from("y"), Vec::new(), false);
    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![Par::default()],
            source: Some(new_bundle_par(y.clone(), false, true)),
            remainder: None,
            free_count: 0,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 0,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(receive, &env, split_rand.clone())
        .await
        .unwrap();

    let result = space.to_map().await;
    assert!(check_continuation(
        result,
        vec![y],
        vec![BindPattern {
            patterns: vec![Par::default()],
            remainder: None,
            free_count: 0,
        }],
        ParWithRandom {
            body: Some(Par::default()),
            random_state: split_rand.to_bytes()
        }
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_pipe_receive_should_meet_in_the_tuple_space_and_proceed() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand0 = rand().split_byte(0);
    let split_rand1 = rand().split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1.clone(), split_rand0.clone()]);
    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par(String::from("channel"), Vec::new(), false)),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![
                new_freevar_par(0, Vec::new()),
                new_freevar_par(1, Vec::new()),
                new_freevar_par(2, Vec::new()),
            ],
            source: Some(new_gstring_par("channel".to_string(), Vec::new(), false)),
            remainder: None,
            free_count: 3,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
            data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        persistent: false,
        peek: false,
        bind_count: 3,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(send.clone(), &env, split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .eval(receive.clone(), &env, split_rand1.clone())
        .await
        .is_ok());

    let send_result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par(String::from("result"), Vec::new(), false),
        (
            vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            merge_rand,
        ),
    );
    assert_eq!(send_result, map_data(expected_elements.clone()));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .eval(receive, &env, split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer.eval(send, &env, split_rand0.clone()).await.is_ok());

    let receive_result = space.to_map().await;
    assert_eq!(receive_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_pipe_receive_with_peek_should_meet_in_the_tuple_space_and_proceed() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let channel = new_gstring_par("channel".to_string(), Vec::new(), false);
    let result_channel = new_gstring_par("result".to_string(), Vec::new(), false);

    let split_rand0 = rand().split_byte(0);
    let split_rand1 = rand().split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1.clone(), split_rand0.clone()]);

    let send = Par::default().with_sends(vec![Send {
        chan: Some(channel.clone()),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![
                new_freevar_par(0, Vec::new()),
                new_freevar_par(1, Vec::new()),
                new_freevar_par(2, Vec::new()),
            ],
            source: Some(channel.clone()),
            remainder: None,
            free_count: 3,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(result_channel.clone()),
            data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        persistent: false,
        peek: true,
        bind_count: 3,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        channel,
        (
            vec![
                new_gint_par(7, Vec::new(), false),
                new_gint_par(8, Vec::new(), false),
                new_gint_par(9, Vec::new(), false),
            ],
            split_rand0.clone(),
        ),
    );
    expected_elements.insert(
        result_channel,
        (
            vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            merge_rand,
        ),
    );

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(send.clone(), &env, split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .eval(receive.clone(), &env, split_rand1.clone())
        .await
        .is_ok());

    let send_result = space.to_map().await;
    assert_eq!(send_result, map_data(expected_elements.clone()));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .eval(receive, &env, split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer.eval(send, &env, split_rand0.clone()).await.is_ok());

    let receive_result = space.to_map().await;
    assert_eq!(receive_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_pipe_receive_when_whole_list_is_bound_to_list_remainder_should_meet_in_the_tuple_space_and_proceed(
) {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    // for(@[...a] <- @"channel") { … } | @"channel"!([7,8,9])
    let channel = new_gstring_par("channel".to_string(), Vec::new(), false);
    let result_channel = new_gstring_par("result".to_string(), Vec::new(), false);
    let split_rand0 = rand().split_byte(0);
    let split_rand1 = rand().split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1.clone(), split_rand0.clone()]);

    let send = Par::default().with_sends(vec![Send {
        chan: Some(channel.clone()),
        data: vec![new_elist_par(
            vec![
                new_gint_par(7, Vec::new(), false),
                new_gint_par(8, Vec::new(), false),
                new_gint_par(9, Vec::new(), false),
            ],
            Vec::new(),
            false,
            None,
            Vec::new(),
            false,
        )],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_elist_par(
                vec![new_freevar_par(0, Vec::new())],
                Vec::new(),
                true,
                Some(new_freevar_var(0)),
                Vec::new(),
                false,
            )],
            source: Some(channel.clone()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(result_channel.clone()),
            data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(send.clone(), &env, split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .eval(receive.clone(), &env, split_rand1.clone())
        .await
        .is_ok());

    let send_result = space.to_map().await;

    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        result_channel,
        (
            vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            merge_rand,
        ),
    );
    assert_eq!(send_result, map_data(expected_elements.clone()));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .eval(receive, &env, split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer.eval(send, &env, split_rand0.clone()).await.is_ok());

    let receive_result = space.to_map().await;
    assert_eq!(receive_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_on_seven_plus_eight_pipe_receive_on_fifteen_should_meet_in_the_tuple_space_and_proceed(
) {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand0 = rand().split_byte(0);
    let split_rand1 = rand().split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1.clone(), split_rand0.clone()]);

    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_eplus_par_gint(7, 8, Vec::new(), false)),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![
                new_freevar_par(0, Vec::new()),
                new_freevar_par(1, Vec::new()),
                new_freevar_par(2, Vec::new()),
            ],
            source: Some(new_gint_par(15, Vec::new(), false)),
            remainder: None,
            free_count: 3,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
            data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        persistent: false,
        peek: false,
        bind_count: 3,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(send.clone(), &env, split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .eval(receive.clone(), &env, split_rand1.clone())
        .await
        .is_ok());

    let send_result = space.to_map().await;

    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            merge_rand,
        ),
    );
    assert_eq!(send_result, map_data(expected_elements.clone()));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .eval(receive, &env, split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer.eval(send, &env, split_rand0.clone()).await.is_ok());

    let receive_result = space.to_map().await;
    assert_eq!(receive_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_of_receive_pipe_receive_should_meet_in_the_tuple_space_and_proceed() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let base_rand = rand().split_byte(2);
    let split_rand0 = base_rand.split_byte(0);
    let split_rand1 = base_rand.split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1.clone(), split_rand0.clone()]);

    let simple_receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_gint_par(2, Vec::new(), false)],
            source: Some(new_gint_par(2, Vec::new(), false)),
            remainder: None,
            free_count: 0,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 0,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_gint_par(1, Vec::new(), false)),
        data: vec![simple_receive.clone()],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(new_gint_par(1, Vec::new(), false)),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(new_boundvar_par(0, Vec::new(), false)),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(send.clone(), &env, split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .eval(receive.clone(), &env, split_rand1.clone())
        .await
        .is_ok());

    let send_result = space.to_map().await;
    let channels = vec![new_gint_par(2, Vec::new(), false)];
    // Because they are evaluated separately, nothing is split.
    assert!(check_continuation(
        send_result,
        channels.clone(),
        vec![BindPattern {
            patterns: vec![new_gint_par(2, Vec::new(), false)],
            remainder: None,
            free_count: 0,
        }],
        ParWithRandom {
            body: Some(Par::default()),
            random_state: merge_rand.to_bytes(),
        },
    ));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .eval(receive, &env, split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer.eval(send, &env, split_rand0.clone()).await.is_ok());

    let receive_result = space.to_map().await;
    assert!(check_continuation(
        receive_result,
        channels.clone(),
        vec![BindPattern {
            patterns: vec![new_gint_par(2, Vec::new(), false)],
            remainder: None,
            free_count: 0,
        }],
        ParWithRandom {
            body: Some(Par::default()),
            random_state: merge_rand.to_bytes(),
        },
    ));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let mut par_param = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(new_gint_par(1, Vec::new(), false)),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(new_boundvar_par(0, Vec::new(), false)),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);
    par_param = par_param.with_sends(vec![Send {
        chan: Some(new_gint_par(1, Vec::new(), false)),
        data: vec![simple_receive],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    assert!(reducer.eval(par_param, &env, base_rand).await.is_ok());

    let both_result = space.to_map().await;
    assert!(check_continuation(
        both_result,
        channels,
        vec![BindPattern {
            patterns: vec![new_gint_par(2, Vec::new(), false)],
            remainder: None,
            free_count: 0,
        }],
        ParWithRandom {
            body: Some(Par::default()),
            random_state: merge_rand.to_bytes(),
        },
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn simple_match_should_capture_and_add_to_the_environment() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let mut pattern = Par::default().with_sends(vec![Send {
        chan: Some(new_freevar_par(0, Vec::new())),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_freevar_par(1, Vec::new()),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: true,
        params: None,
    }]);
    pattern.connective_used = true;

    let send_target = Par::default().with_sends(vec![Send {
        chan: Some(new_boundvar_par(1, Vec::new(), false)),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_boundvar_par(0, Vec::new(), false),
        ],
        persistent: false,
        locally_free: vec![0b00000011],
        connective_used: false,
        params: None,
    }]);

    let match_term = Par::default().with_matches(vec![Match {
        target: Some(send_target),
        cases: vec![MatchCase {
            pattern: Some(pattern),
            source: Some(Par::default().with_sends(vec![Send {
                chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
                data: vec![
                    new_boundvar_par(1, Vec::new(), false),
                    new_boundvar_par(0, Vec::new(), false),
                ],
                persistent: false,
                locally_free: vec![0b00000011],
                connective_used: false,
                params: None,
            }])),
            free_count: 2,
            guard: None,
        }],
        locally_free: Vec::new(),
        connective_used: false,
    }]);

    let mut env: Env<Par> = Env::new();
    env = env.put(GPrivateBuilder::new_par_from_string("one".to_string()));
    env = env.put(GPrivateBuilder::new_par_from_string("zero".to_string()));
    assert!(reducer
        .eval(match_term.clone(), &env, split_rand.clone())
        .await
        .is_ok());

    let match_result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![
                GPrivateBuilder::new_par_from_string("one".to_string()),
                GPrivateBuilder::new_par_from_string("zero".to_string()),
            ],
            split_rand,
        ),
    );
    assert_eq!(match_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_pipe_send_pipe_receive_join_should_meet_in_tuplespace_and_proceed() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand0 = rand().split_byte(0);
    let split_rand1 = rand().split_byte(1);
    let split_rand2 = rand().split_byte(2);
    let merge_rand = Blake2b512Random::merge(vec![
        split_rand2.clone(),
        split_rand0.clone(),
        split_rand1.clone(),
    ]);

    let send1 = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("channel1".to_string(), Vec::new(), false)),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let send2 = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("channel2".to_string(), Vec::new(), false)),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![
                    new_freevar_par(0, Vec::new()),
                    new_freevar_par(1, Vec::new()),
                    new_freevar_par(2, Vec::new()),
                ],
                source: Some(new_gstring_par("channel1".to_string(), Vec::new(), false)),
                remainder: None,
                free_count: 3,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![
                    new_freevar_par(0, Vec::new()),
                    new_freevar_par(1, Vec::new()),
                    new_freevar_par(2, Vec::new()),
                ],
                source: Some(new_gstring_par("channel2".to_string(), Vec::new(), false)),
                remainder: None,
                free_count: 3,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
            data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        persistent: false,
        peek: false,
        bind_count: 3,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    assert!(reducer
        .inj(send1.clone(), split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .inj(send2.clone(), split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer
        .inj(receive.clone(), split_rand2.clone())
        .await
        .is_ok());

    let send_result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            merge_rand,
        ),
    );
    assert_eq!(send_result, map_data(expected_elements.clone()));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .inj(receive.clone(), split_rand2.clone())
        .await
        .is_ok());
    assert!(reducer
        .inj(send1.clone(), split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .inj(send2.clone(), split_rand1.clone())
        .await
        .is_ok());

    let receive_result = space.to_map().await;
    assert_eq!(receive_result, map_data(expected_elements.clone()));

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .inj(send1.clone(), split_rand0.clone())
        .await
        .is_ok());
    assert!(reducer
        .inj(receive.clone(), split_rand2.clone())
        .await
        .is_ok());
    assert!(reducer
        .inj(send2.clone(), split_rand1.clone())
        .await
        .is_ok());

    let inter_leaved_result = space.to_map().await;
    assert_eq!(inter_leaved_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_send_with_remainder_receive_should_capture_the_remainder() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand0 = rand().split_byte(0);
    let split_rand1 = rand().split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1.clone(), split_rand0.clone()]);

    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("channel".to_string(), Vec::new(), false)),
        data: vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![],
            source: Some(new_gstring_par("channel".to_string(), Vec::new(), false)),
            remainder: Some(new_freevar_var(0)),
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default().with_sends(vec![Send {
            chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
            data: vec![new_boundvar_par(0, Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])),
        persistent: false,
        peek: false,
        bind_count: 0,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let env = Env::new();
    assert!(reducer
        .eval(receive.clone(), &env, split_rand1.clone())
        .await
        .is_ok());
    assert!(reducer
        .eval(send.clone(), &env, split_rand0.clone())
        .await
        .is_ok());

    let result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_elist_par(
                vec![
                    new_gint_par(7, Vec::new(), false),
                    new_gint_par(8, Vec::new(), false),
                    new_gint_par(9, Vec::new(), false),
                ],
                Vec::new(),
                false,
                None,
                Vec::new(),
                false,
            )],
            merge_rand,
        ),
    );
    assert_eq!(result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_nth_method_should_pick_out_the_nth_item_from_a_list() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let nth_call = Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "nth".to_string(),
            target: Some(new_elist_par(
                vec![
                    new_gint_par(7, Vec::new(), false),
                    new_gint_par(8, Vec::new(), false),
                    new_gint_par(9, Vec::new(), false),
                ],
                Vec::new(),
                false,
                None,
                Vec::new(),
                false,
            )),
            arguments: vec![new_gint_par(2, Vec::new(), false)],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    };

    let env = Env::new();
    let direct_result = reducer.eval_expr_to_par(&nth_call, &env).unwrap();
    assert_eq!(new_gint_par(9, Vec::new(), false), direct_result);

    let nth_call_eval_to_send = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "nth".to_string(),
            target: Some(new_elist_par(
                vec![
                    new_gint_par(7, Vec::new(), false),
                    Par::default().with_sends(vec![Send {
                        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
                        data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
                        persistent: false,
                        locally_free: Vec::new(),
                        connective_used: false,
                        params: None,
                    }]),
                    new_gint_par(9, Vec::new(), false),
                    new_gint_par(10, Vec::new(), false),
                ],
                Vec::new(),
                false,
                None,
                Vec::new(),
                false,
            )),
            arguments: vec![new_gint_par(1, Vec::new(), false)],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    }]);

    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    assert!(reducer
        .eval(nth_call_eval_to_send, &env, split_rand.clone())
        .await
        .is_ok());

    let indirect_result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
            split_rand,
        ),
    );
    assert_eq!(indirect_result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_nth_method_should_pick_out_the_nth_item_from_a_byte_array() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let nth_call = Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "nth".to_string(),
            target: Some(Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GByteArray(vec![1, 2, 255])),
            }])),
            arguments: vec![new_gint_par(2, Vec::new(), false)],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    };

    let env = Env::new();
    let direct_result = reducer.eval_expr_to_par(&nth_call, &env).unwrap();
    assert_eq!(new_gint_par(255, Vec::new(), false), direct_result);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_length_method_should_get_length_of_byte_array() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let nth_call = Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "length".to_string(),
            target: Some(Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GByteArray(vec![1, 2, 255])),
            }])),
            arguments: vec![],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    };

    let env = Env::new();
    let direct_result = reducer.eval_expr_to_par(&nth_call, &env).unwrap();
    assert_eq!(new_gint_par(3, Vec::new(), false), direct_result);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_new_should_use_deterministic_names_and_provide_urn_based_resources() {
    let split_rand = rand().split_byte(42);
    let mut result_rand = rand().split_byte(42);
    let chosen_name = result_rand.next();
    let result0_rand = result_rand.split_byte(0);
    let result1_rand = result_rand.split_byte(1);

    let new = Par::default().with_news(vec![New {
        bind_count: 2,
        p: Some(Par::default().with_sends(vec![
            Send {
                chan: Some(new_gstring_par("result0".to_string(), Vec::new(), false)),
                data: vec![new_boundvar_par(0, Vec::new(), false)],
                persistent: false,
                locally_free: vec![0],
                connective_used: false,
                params: None,
            },
            Send {
                chan: Some(new_gstring_par("result1".to_string(), Vec::new(), false)),
                data: vec![new_boundvar_par(1, Vec::new(), false)],
                persistent: false,
                locally_free: vec![1],
                connective_used: false,
                params: None,
            },
        ])),
        uri: vec!["rho:test:foo".to_string()],
        injections: BTreeMap::new(),
        locally_free: vec![0b00000011],
        space_types: Vec::new(),
    }]);

    let cost = CostAccounting::empty_cost();
    let mut urn_map = HashMap::new();
    urn_map.insert(
        "rho:test:foo".to_string(),
        Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![42] })),
        }]),
    );

    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let space = RSpace::create(store, Arc::new(Box::new(Matcher))).unwrap();
    let rspace: RhoISpace = Arc::new(Box::new(space.clone()));
    let reducer = DebruijnInterpreter::new(
        rspace,
        Arc::new(urn_map),
        Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
        Arc::new(std::collections::HashMap::new()),
        cost.clone(),
    );
    cost.set(Cost::unsafe_max());
    let env = Env::new();
    assert!(reducer.eval(new, &env, split_rand).await.is_ok());
    let result = space.to_map().await;

    let channel0 = new_gstring_par("result0".to_string(), Vec::new(), false);
    let channel1 = new_gstring_par("result1".to_string(), Vec::new(), false);

    let mut expected_result = HashMap::new();
    expected_result.insert(vec![channel0.clone()], Row {
        data: vec![stored_datum(&channel0, ListParWithRandom {
            pars: vec![Par::default().with_unforgeables(vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![42] })),
            }])],
            random_state: result0_rand.to_bytes(),
            seal: None,
        })],
        wks: vec![],
    });

    expected_result.insert(vec![channel1.clone()], Row {
        data: vec![stored_datum(&channel1, ListParWithRandom {
            pars: vec![Par::default().with_unforgeables(vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                    id: chosen_name.iter().map(|&x| x as u8).collect::<Vec<u8>>(),
                })),
            }])],
            random_state: result1_rand.to_bytes(),
            seal: None,
        })],
        wks: vec![],
    });

    assert_eq!(result, expected_result);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_nth_method_in_send_position_should_change_what_is_sent() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let nth_call_eval_to_send = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "nth".to_string(),
            target: Some(new_elist_par(
                vec![
                    new_gint_par(7, Vec::new(), false),
                    Par::default().with_sends(vec![Send {
                        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
                        data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
                        persistent: false,
                        locally_free: Vec::new(),
                        connective_used: false,
                        params: None,
                    }]),
                    new_gint_par(9, Vec::new(), false),
                    new_gint_par(10, Vec::new(), false),
                ],
                Vec::new(),
                false,
                None,
                Vec::new(),
                false,
            )),
            arguments: vec![new_gint_par(1, Vec::new(), false)],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    }]);

    let send = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![nth_call_eval_to_send],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env = Env::new();
    assert!(reducer.eval(send, &env, split_rand.clone()).await.is_ok());
    let result = space.to_map().await;

    let channel = new_gstring_par("result".to_string(), Vec::new(), false);
    let mut expected_result = HashMap::new();
    expected_result.insert(
        channel.clone(),
        (
            vec![Par::default().with_sends(vec![Send {
                chan: Some(channel),
                data: vec![new_gstring_par("Success".to_string(), Vec::new(), false)],
                persistent: false,
                locally_free: Vec::new(),
                connective_used: false,
                params: None,
            }])],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_a_method_should_substitute_target_before_evaluating() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let hex_to_bytes_call = Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "hexToBytes".to_string(),
            target: Some(new_boundvar_par(0, Vec::new(), false)),
            arguments: vec![],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    };

    let mut env = Env::new();
    env = env.put(new_gstring_par("deadbeef".to_string(), Vec::new(), false));
    let direct_result = reducer.eval_expr_to_par(&hex_to_bytes_call, &env).unwrap();
    assert_eq!(
        direct_result,
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::GByteArray(StringOps::unsafe_decode_hex(
                "deadbeef".to_string()
            )))
        }])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_byte_array_method_on_any_process_should_return_that_process_serialized() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let proc = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(new_gstring_par("channel".to_string(), Vec::new(), false)),
            remainder: None,
            free_count: 0,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: None,
    }]);

    let serialized_process = proc.encode_to_vec();
    let to_byte_array_call = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toByteArray".to_string(),
                target: Some(proc),
                arguments: Vec::new(),
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }])],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(to_byte_array_call, &env, split_rand.clone())
        .await
        .is_ok());
    let result = space.to_map().await;
    let mut expected_result = HashMap::new();
    expected_result.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GByteArray(serialized_process)),
            }])],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_byte_array_method_on_any_process_should_substitute_before_serialization() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let unsub_proc = Par::default().with_news(vec![New {
        bind_count: 1,
        p: Some(new_boundvar_par(1, Vec::new(), false)),
        uri: Vec::new(),
        injections: BTreeMap::new(),
        locally_free: vec![0],
        space_types: Vec::new(),
    }]);
    let sub_proc = Par::default().with_news(vec![New {
        bind_count: 1,
        p: Some({
            let mut p = GPrivateBuilder::new_par_from_string("zero".to_string());
            p.locally_free = vec![0];
            p
        }),
        uri: Vec::new(),
        injections: BTreeMap::new(),
        locally_free: vec![],
        space_types: Vec::new(),
    }]);

    let serialized_process = sub_proc.encode_to_vec();
    let to_byte_array_call = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toByteArray".to_string(),
                target: Some(unsub_proc),
                arguments: Vec::new(),
                locally_free: vec![0],
                connective_used: false,
            })),
        }])],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let mut env: Env<Par> = Env::new();
    env = env.put(GPrivateBuilder::new_par_from_string("one".to_string()));
    env = env.put(GPrivateBuilder::new_par_from_string("zero".to_string()));

    assert!(reducer
        .eval(to_byte_array_call, &env, split_rand.clone())
        .await
        .is_ok());
    let result = space.to_map().await;
    let mut expected_result = HashMap::new();
    expected_result.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GByteArray(serialized_process)),
            }])],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_string_method_on_deploy_id_return_that_id_serialized() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;
    let split_rand = rand().split_byte(0);

    let deploy_id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
            sig: "deployId".as_bytes().to_vec(),
        })),
    }]);

    let to_string_call = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toString".to_string(),
                target: Some(deploy_id),
                arguments: vec![],
                locally_free: vec![],
                connective_used: false,
            })),
        }])],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();

    assert!(reducer
        .eval(to_string_call, &env, split_rand.clone())
        .await
        .is_ok());

    let result = space.to_map().await;
    let mut expected_result = HashMap::new();
    expected_result.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GString("6465706c6f794964".into())),
            }])],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_byte_array_method_on_any_process_should_return_an_error_when_to_byte_array_is_called_with_arguments(
) {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let to_byte_array_call = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "toByteArray".to_string(),
            target: Some(new_gint_par(1, Vec::new(), false)),
            arguments: vec![new_gint_par(1, Vec::new(), false)],
            locally_free: vec![],
            connective_used: false,
        })),
    }]);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(to_byte_array_call, &env, rand()).await;
    assert!(result.is_err());
    assert_eq!(
        result,
        Err(InterpreterError::MethodArgumentNumberMismatch {
            method: String::from("toByteArray"),
            expected: 0,
            actual: 1
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_hex_to_bytes_should_transform_encoded_string_to_byte_array_not_the_rholang_term() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let test_string = String::from("testing testing");
    let base16_repr = hex::encode(test_string.clone());
    let proc = new_gstring_par(base16_repr, Vec::new(), false);

    let to_byte_array_call = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "hexToBytes".to_string(),
                target: Some(proc),
                arguments: Vec::new(),
                locally_free: vec![],
                connective_used: false,
            })),
        }])],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(to_byte_array_call, &env, split_rand.clone())
        .await
        .is_ok());
    let result = space.to_map().await;
    let mut expected_result = HashMap::new();
    expected_result.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GByteArray(test_string.as_bytes().to_vec())),
            }])],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_bytes_to_hex_should_transform_byte_array_to_hex_string_not_the_rholang_term() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let base16_repr = String::from("0123456789abcdef");
    let test_bytes = StringOps::unsafe_decode_hex(base16_repr.clone());
    let proc = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GByteArray(test_bytes)),
    }]);

    let to_string_call = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "bytesToHex".to_string(),
                target: Some(proc),
                arguments: Vec::new(),
                locally_free: vec![],
                connective_used: false,
            })),
        }])],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(to_string_call, &env, split_rand.clone())
        .await
        .is_ok());
    let result = space.to_map().await;
    let mut expected_result = HashMap::new();
    expected_result.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par(base16_repr, Vec::new(), false)],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_utf8_bytes_should_transform_string_to_utf8_byte_array_not_the_rholang_term() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_rand = rand().split_byte(0);
    let test_string = String::from("testing testing");
    let proc = new_gstring_par(test_string.clone(), Vec::new(), false);

    let to_utf8_bytes_call = Par::default().with_sends(vec![Send {
        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
        data: vec![Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toUtf8Bytes".to_string(),
                target: Some(proc),
                arguments: Vec::new(),
                locally_free: vec![],
                connective_used: false,
            })),
        }])],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    assert!(reducer
        .eval(to_utf8_bytes_call, &env, split_rand.clone())
        .await
        .is_ok());
    let result = space.to_map().await;
    let mut expected_result = HashMap::new();
    expected_result.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GByteArray(test_string.as_bytes().to_vec())),
            }])],
            split_rand,
        ),
    );
    assert_eq!(result, map_data(expected_result));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_utf8_bytes_should_return_an_error_when_to_utf8_bytes_is_called_with_arguments()
{
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let to_utf8_bytes_call = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "toUtf8Bytes".to_string(),
            target: Some(new_gint_par(1, Vec::new(), false)),
            arguments: vec![new_gint_par(1, Vec::new(), false)],
            locally_free: vec![],
            connective_used: false,
        })),
    }]);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(to_utf8_bytes_call, &env, rand()).await;
    assert!(result.is_err());
    assert_eq!(
        result,
        Err(InterpreterError::MethodArgumentNumberMismatch {
            method: String::from("toUtf8Bytes"),
            expected: 0,
            actual: 1
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eval_of_to_utf8_bytes_should_return_an_error_when_to_utf8_bytes_is_evaluated_on_a_non_string(
) {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let to_utf8_bytes_call = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMethodBody(EMethod {
            method_name: "toUtf8Bytes".to_string(),
            target: Some(new_gint_par(44, Vec::new(), false)),
            arguments: vec![],
            locally_free: vec![],
            connective_used: false,
        })),
    }]);

    let env: Env<Par> = Env::new();
    let result = reducer.eval(to_utf8_bytes_call, &env, rand()).await;
    assert!(result.is_err());
    assert_eq!(
        result,
        Err(InterpreterError::MethodNotDefined {
            method: "toUtf8Bytes".to_string(),
            other_type: String::from("int")
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn variable_references_should_be_substituted_before_being_used() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let mut split_rand_result = rand().split_byte(3);
    let split_rand_src = rand().split_byte(3);
    split_rand_result.next();
    let merge_rand = Blake2b512Random::merge(vec![
        split_rand_result.split_byte(1),
        split_rand_result.split_byte(0),
    ]);

    let proc = Par::default().with_news(vec![New {
        bind_count: 1,
        p: Some(
            Par::default()
                .with_sends(vec![Send {
                    chan: Some(new_boundvar_par(0, Vec::new(), false)),
                    data: vec![new_boundvar_par(0, Vec::new(), false)],
                    persistent: false,
                    locally_free: Vec::new(),
                    connective_used: false,
                    params: None,
                }])
                .with_receives(vec![Receive {
                    binds: vec![ReceiveBind {
                        patterns: vec![Par::default().with_connectives(vec![Connective {
                            connective_instance: Some(VarRefBody(VarRef { index: 0, depth: 1 })),
                        }])],
                        source: Some(new_boundvar_par(0, Vec::new(), false)),
                        remainder: None,
                        free_count: 0,
                        cost_signature: None,
                        query_spec: None,
                    }],
                    body: Some(Par::default().with_sends(vec![Send {
                        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
                        data: vec![new_gstring_par("true".to_string(), Vec::new(), false)],
                        persistent: false,
                        locally_free: Vec::new(),
                        connective_used: false,
                        params: None,
                    }])),
                    persistent: false,
                    peek: false,
                    bind_count: 0,
                    locally_free: Vec::new(),
                    connective_used: false,
                    condition: None,
                }]),
        ),
        uri: Vec::new(),
        injections: BTreeMap::new(),
        locally_free: vec![],
        space_types: Vec::new(),
    }]);

    let env = Env::new();
    let res = reducer
        .eval(proc.clone(), &env, split_rand_src.clone())
        .await;
    assert!(res.is_ok());

    let result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par("true".to_string(), Vec::new(), false)],
            merge_rand.clone(),
        ),
    );
    println!("\nmerge rand");
    merge_rand.debug_str();
    assert_eq!(result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn variable_references_should_be_substituted_before_being_used_in_a_match() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let mut split_rand_result = rand().split_byte(4);
    let split_rand_src = rand().split_byte(4);
    let _ = split_rand_result.next();

    let proc = Par::default().with_news(vec![New {
        bind_count: 1,
        p: Some(Par::default().with_matches(vec![Match {
            target: Some(new_boundvar_par(0, Vec::new(), false)),
            cases: vec![MatchCase {
                pattern: Some(Par::default().with_connectives(vec![Connective {
                    connective_instance: Some(VarRefBody(VarRef { index: 0, depth: 1 })),
                }])),
                source: Some(Par::default().with_sends(vec![Send {
                    chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
                    data: vec![new_gstring_par("true".to_string(), Vec::new(), false)],
                    persistent: false,
                    locally_free: Vec::new(),
                    connective_used: false,
                    params: None,
                }])),
                free_count: 0,
                guard: None,
            }],
            locally_free: Vec::new(),
            connective_used: false,
        }])),
        uri: Vec::new(),
        injections: BTreeMap::new(),
        locally_free: vec![],
        space_types: Vec::new(),
    }]);

    let env = Env::new();
    let res = reducer
        .eval(proc.clone(), &env, split_rand_src.clone())
        .await;
    assert!(res.is_ok());

    let result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par("true".to_string(), Vec::new(), false)],
            split_rand_result,
        ),
    );
    assert_eq!(result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn variable_references_should_reference_a_variable_that_comes_from_a_match_in_tuplespace() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let base_rand = rand().split_byte(7);
    let split_rand0 = base_rand.split_byte(0);
    let split_rand1 = base_rand.split_byte(1);
    let merge_rand = Blake2b512Random::merge(vec![split_rand1, split_rand0]);

    let proc = Par::default()
        .with_sends(vec![Send {
            chan: Some(new_gint_par(7, Vec::new(), false)),
            data: vec![new_gint_par(10, Vec::new(), false)],
            persistent: false,
            locally_free: Vec::new(),
            connective_used: false,
            params: None,
        }])
        .with_receives(vec![Receive {
            binds: vec![ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(new_gint_par(7, Vec::new(), false)),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            }],
            body: Some(Par::default().with_matches(vec![Match {
                target: Some(new_gint_par(10, Vec::new(), false)),
                cases: vec![MatchCase {
                    pattern: Some(Par::default().with_connectives(vec![Connective {
                        connective_instance: Some(VarRefBody(VarRef { index: 0, depth: 1 })),
                    }])),
                    source: Some(Par::default().with_sends(vec![Send {
                        chan: Some(new_gstring_par("result".to_string(), Vec::new(), false)),
                        data: vec![new_gstring_par("true".to_string(), Vec::new(), false)],
                        persistent: false,
                        locally_free: Vec::new(),
                        connective_used: false,
                        params: None,
                    }])),
                    free_count: 0,
                    guard: None,
                }],
                locally_free: Vec::new(),
                connective_used: false,
            }])),
            persistent: false,
            peek: false,
            bind_count: 0,
            locally_free: Vec::new(),
            connective_used: false,
            condition: None,
        }]);

    let env = Env::new();
    let res = reducer.eval(proc.clone(), &env, base_rand.clone()).await;
    assert!(res.is_ok());

    let result = space.to_map().await;
    let mut expected_elements = HashMap::new();
    expected_elements.insert(
        new_gstring_par("result".to_string(), Vec::new(), false),
        (
            vec![new_gstring_par("true".to_string(), Vec::new(), false)],
            merge_rand,
        ),
    );
    assert_eq!(result, map_data(expected_elements));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_matches_one_should_return_true() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMatchesBody(EMatches {
                target: Some(new_gint_par(1, Vec::new(), false)),
                pattern: Some(new_gint_par(1, Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gbool_expr(true)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_matches_zero_should_return_false() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMatchesBody(EMatches {
                target: Some(new_gint_par(1, Vec::new(), false)),
                pattern: Some(new_gint_par(0, Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gbool_expr(false)])
}

// "1 matches _"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_matches_wildcard_should_return_true() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMatchesBody(EMatches {
                target: Some(new_gint_par(1, Vec::new(), false)),
                pattern: Some(new_wildcard_par(Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gbool_expr(true)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn x_matches_one_should_return_true_when_x_is_bound_to_one() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let mut env = Env::new();
    env = env.put(new_gint_par(1, Vec::new(), false));
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMatchesBody(EMatches {
                target: Some(new_boundvar_par(0, Vec::new(), false)),
                pattern: Some(new_gint_par(1, Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gbool_expr(true)])
}

// "1 matches =x"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_matches_equal_sign_x_should_return_true_when_x_is_bound_to_one() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let mut env = Env::new();
    env = env.put(new_gint_par(1, Vec::new(), false));
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMatchesBody(EMatches {
                target: Some(new_gint_par(1, Vec::new(), false)),
                pattern: Some(Par::default().with_connectives(vec![Connective {
                    connective_instance: Some(VarRefBody(VarRef { index: 0, depth: 1 })),
                }])),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gbool_expr(true)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn length_should_return_the_length_of_the_string() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "length".to_string(),
                target: Some(new_gstring_par("abc".to_string(), Vec::new(), false)),
                arguments: Vec::new(),
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gint_expr(3)])
}

// "'abcabac'.slice(3, 6)" should "return 'aba'"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_1() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(new_gstring_par("abcabac".to_string(), Vec::new(), false)),
                arguments: vec![
                    new_gint_par(3, Vec::new(), false),
                    new_gint_par(6, Vec::new(), false),
                ],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr(
        "aba".to_string()
    )])
}

// "'abcabcac'.slice(2,1)" should "return empty string"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_2() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(new_gstring_par("abcabac".to_string(), Vec::new(), false)),
                arguments: vec![
                    new_gint_par(2, Vec::new(), false),
                    new_gint_par(1, Vec::new(), false),
                ],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr("".to_string())])
}

// "'abcabcac'.slice(8,9)" should "return empty string"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_3() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(new_gstring_par("abcabac".to_string(), Vec::new(), false)),
                arguments: vec![
                    new_gint_par(8, Vec::new(), false),
                    new_gint_par(9, Vec::new(), false),
                ],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr("".to_string())])
}

// "'abcabcac'.slice(-2,2)" should "return 'ab'"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_4() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(new_gstring_par("abcabac".to_string(), Vec::new(), false)),
                arguments: vec![
                    new_gint_par(-2, Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr("ab".to_string())])
}

// "'Hello, ${name}!' % {'name': 'Alice'}" should "return 'Hello, Alice!"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn percent_percent_should_work_correctly() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPercentPercentBody(EPercentPercent {
                p1: Some(new_gstring_par(
                    "Hello, ${name}!".to_string(),
                    Vec::new(),
                    false,
                )),
                p2: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
                        ParMap::create_from_vec(vec![(
                            new_gstring_par("name".to_string(), Vec::new(), false),
                            new_gstring_par("Alice".to_string(), Vec::new(), false),
                        )]),
                    ))),
                }])),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr(
        "Hello, Alice!".to_string()
    )])
}

// "'abc' ++ 'def'" should "return 'abcdef"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plus_plus_should_work_correctly_with_string() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusPlusBody(EPlusPlus {
                p1: Some(new_gstring_par("abc".to_string(), Vec::new(), false)),
                p2: Some(new_gstring_par("def".to_string(), Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr(
        "abcdef".to_string()
    )])
}

// "ByteArray('dead') ++ ByteArray('beef)'" should "return ByteArray('deadbeef')"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plus_plus_should_work_correctly_with_byte_array() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusPlusBody(EPlusPlus {
                p1: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GByteArray(StringOps::unsafe_decode_hex(
                        "dead".to_string(),
                    ))),
                }])),
                p2: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GByteArray(StringOps::unsafe_decode_hex(
                        "beef".to_string(),
                    ))),
                }])),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::GByteArray(StringOps::unsafe_decode_hex(
            "deadbeef".to_string(),
        ))),
    }])
}

fn interpolate(base: String, substitutes: Vec<(Par, Par)>) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EPercentPercentBody(EPercentPercent {
            p1: Some(new_gstring_par(base, Vec::new(), false)),
            p2: Some(Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
                    ParMap::create_from_vec(substitutes),
                ))),
            }])),
        })),
    }])
}
// "'${a} ${b}' % {'a': '1 ${b}', 'b': '2 ${a}'" should "return '1 ${b} 2 ${a}"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interpolate_should_work_correctly() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &interpolate("${a} ${b}".to_string(), vec![
            (
                new_gstring_par("a".to_string(), Vec::new(), false),
                new_gstring_par("1 ${b}".to_string(), Vec::new(), false),
            ),
            (
                new_gstring_par("b".to_string(), Vec::new(), false),
                new_gstring_par("2 ${a}".to_string(), Vec::new(), false),
            ),
        ]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr(
        "1 ${b} 2 ${a}".to_string()
    )])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interpolate_should_interpolate_boolean_values() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &interpolate("${a} ${b}".to_string(), vec![
            (
                new_gstring_par("a".to_string(), Vec::new(), false),
                new_gbool_par(false, Vec::new(), false),
            ),
            (
                new_gstring_par("b".to_string(), Vec::new(), false),
                new_gbool_par(true, Vec::new(), false),
            ),
        ]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr(
        "false true".to_string()
    )])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interpolate_should_interpolate_uris() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &interpolate("${a} ${b}".to_string(), vec![
            (
                new_gstring_par("a".to_string(), Vec::new(), false),
                Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GUri("testUriA".to_string())),
                }]),
            ),
            (
                new_gstring_par("b".to_string(), Vec::new(), false),
                Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GUri("testUriB".to_string())),
                }]),
            ),
        ]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr(
        "testUriA testUriB".to_string()
    )])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn length_should_return_the_length_of_the_list() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let list = new_elist_par(
        vec![
            new_gint_par(0, Vec::new(), false),
            new_gint_par(1, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "length".to_string(),
                target: Some(list),
                arguments: vec![],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gint_expr(4)])
}

// "[3, 7, 2, 9, 4, 3, 7].slice(3, 5)" should "return [9, 4]"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_with_list_1() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let list = new_elist_par(
        vec![
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
            new_gint_par(4, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(list),
                arguments: vec![
                    new_gint_par(3, Vec::new(), false),
                    new_gint_par(5, Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EListBody(EList {
            ps: vec![
                new_gint_par(9, Vec::new(), false),
                new_gint_par(4, Vec::new(), false),
            ],
            locally_free: Vec::new(),
            connective_used: false,
            remainder: None
        }))
    }])
}

// "[3, 7, 2, 9, 4, 3, 7].slice(5, 4)" should "return []"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_with_list_2() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let list = new_elist_par(
        vec![
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
            new_gint_par(4, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(list),
                arguments: vec![
                    new_gint_par(5, Vec::new(), false),
                    new_gint_par(4, Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EListBody(EList {
            ps: vec![],
            locally_free: Vec::new(),
            connective_used: false,
            remainder: None
        }))
    }])
}

// "[3, 7, 2, 9, 4, 3, 7].slice(7, 8)" should "return []"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_with_list_3() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let list = new_elist_par(
        vec![
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
            new_gint_par(4, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(list),
                arguments: vec![
                    new_gint_par(7, Vec::new(), false),
                    new_gint_par(8, Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EListBody(EList {
            ps: vec![],
            locally_free: Vec::new(),
            connective_used: false,
            remainder: None
        }))
    }])
}

// "[3, 7, 2, 9, 4, 3, 7].slice(-2, 2)" should "return [3, 7]"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slice_should_work_correctly_with_list_4() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let list = new_elist_par(
        vec![
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
            new_gint_par(4, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "slice".to_string(),
                target: Some(list),
                arguments: vec![
                    new_gint_par(-2, Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EListBody(EList {
            ps: vec![
                new_gint_par(3, Vec::new(), false),
                new_gint_par(7, Vec::new(), false),
            ],
            locally_free: Vec::new(),
            connective_used: false,
            remainder: None
        }))
    }])
}

// "[3, 2, 9] ++ [6, 1, 7]" should "return [3, 2, 9, 6, 1, 7]"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plus_plus_should_work_correctly_with_list() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let lhs_list = new_elist_par(
        vec![
            new_gint_par(3, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );
    let rhs_list = new_elist_par(
        vec![
            new_gint_par(6, Vec::new(), false),
            new_gint_par(1, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None,
        Vec::new(),
        false,
    );

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusPlusBody(EPlusPlus {
                p1: Some(lhs_list),
                p2: Some(rhs_list),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_elist_expr(
        vec![
            new_gint_par(3, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(9, Vec::new(), false),
            new_gint_par(6, Vec::new(), false),
            new_gint_par(1, Vec::new(), false),
            new_gint_par(7, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None
    )])
}

// "{1: 'a', 2: 'b'}.getOrElse(1, 'c')" should "return 'a'"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_or_else_method_should_work_correctly_1() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "getOrElse".to_string(),
                target: Some(map),
                arguments: vec![
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr("a".to_string())])
}

// "{1: 'a', 2: 'b'}.getOrElse(3, 'c')" should "return 'c'"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_or_else_method_should_work_correctly_2() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "getOrElse".to_string(),
                target: Some(map),
                arguments: vec![
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gstring_expr("c".to_string())])
}

// "{1: 'a', 2: 'b'}.set(3, 'c')" should "return {1: 'a', 2: 'b', 3: 'c'}"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_method_should_work_correctly_1() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "set".to_string(),
                target: Some(map),
                arguments: vec![
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

// "{1: 'a', 2: 'b'}.set(2, 'c')" should "return {1: 'a', 2: 'c'}"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn set_method_should_work_correctly_2() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "set".to_string(),
                target: Some(map),
                arguments: vec![
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

// "{1: 'a', 2: 'b', 3: 'c'}.keys()" should "return Set(1, 2, 3)"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn keys_method_should_work_correctly() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "keys".to_string(),
                target: Some(map),
                arguments: vec![],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ])
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn size_method_should_work_correctly_emap() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "size".to_string(),
                target: Some(map),
                arguments: vec![],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gint_expr(3)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn size_method_should_work_correctly_with_eset() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "size".to_string(),
                target: Some(set),
                arguments: vec![],
                locally_free: vec![],
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_gint_expr(3)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plus_method_should_work_correctly_with_eset() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusBody(EPlus {
                p1: Some(set),
                p2: Some(new_gint_par(3, Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ]),
        ))),
    }])
}

// "{1: 'a', 2: 'b', 3: 'c'} - 3" should "return {1: 'a', 2: 'b'}"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn minus_method_should_work_correctly_with_emap() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMinusBody(EMinus {
                p1: Some(map),
                p2: Some(new_gint_par(3, Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn minus_method_should_work_correctly_with_eset() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMinusBody(EMinus {
                p1: Some(set),
                p2: Some(new_gint_par(3, Vec::new(), false)),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plus_plus_method_should_work_correctly_with_eset() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let lhs_set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ]),
        ))),
    }]);
    let rhs_set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(3, Vec::new(), false),
                new_gint_par(4, Vec::new(), false),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusPlusBody(EPlusPlus {
                p1: Some(lhs_set),
                p2: Some(rhs_set),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
                new_gint_par(4, Vec::new(), false),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plus_plus_method_with_map_should_return_union() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let lhs_map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);
    let rhs_map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(4, Vec::new(), false),
                    new_gstring_par("d".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EPlusPlusBody(EPlusPlus {
                p1: Some(lhs_map),
                p2: Some(rhs_map),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(3, Vec::new(), false),
                    new_gstring_par("c".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(4, Vec::new(), false),
                    new_gstring_par("d".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn minus_minus_method_should_work_correctly_with_eset() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let lhs_set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
                new_gint_par(4, Vec::new(), false),
            ]),
        ))),
    }]);
    let rhs_set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMinusMinusBody(EMinusMinus {
                p1: Some(lhs_set),
                p2: Some(rhs_set),
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(3, Vec::new(), false),
                new_gint_par(4, Vec::new(), false),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn get_method_on_set_should_not_be_defined() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let set = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "get".to_string(),
                target: Some(set),
                arguments: vec![new_gint_par(1, Vec::new(), false)],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodNotDefined {
            method: "get".to_string(),
            other_type: "set".to_string()
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn add_method_on_map_should_not_be_defined() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let map = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gint_par(1, Vec::new(), false),
                    new_gstring_par("a".to_string(), Vec::new(), false),
                ),
                (
                    new_gint_par(2, Vec::new(), false),
                    new_gstring_par("b".to_string(), Vec::new(), false),
                ),
            ]),
        ))),
    }]);

    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "add".to_string(),
                target: Some(map),
                arguments: vec![new_gint_par(1, Vec::new(), false)],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodNotDefined {
            method: "add".to_string(),
            other_type: "map".to_string()
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_list_method_should_error_when_called_with_arguments() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toList".to_string(),
                target: Some(new_elist_par(
                    vec![],
                    Vec::new(),
                    false,
                    None,
                    Vec::new(),
                    false,
                )),
                arguments: vec![new_gint_par(1, Vec::new(), false)],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodArgumentNumberMismatch {
            method: "to_list".to_string(),
            expected: 0,
            actual: 1
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_list_method_should_transform_set_into_list() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toList".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
                        ParSet::create_from_vec(vec![
                            new_gint_par(1, Vec::new(), false),
                            new_gint_par(2, Vec::new(), false),
                            new_gint_par(3, Vec::new(), false),
                        ]),
                    ))),
                }])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_elist_expr(
        vec![
            new_gint_par(1, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None
    )])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_list_method_should_transform_map_into_list_of_tuples() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toList".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
                        ParMap::create_from_vec(vec![
                            (
                                new_gstring_par("a".to_string(), Vec::new(), false),
                                new_gint_par(1, Vec::new(), false),
                            ),
                            (
                                new_gstring_par("b".to_string(), Vec::new(), false),
                                new_gint_par(2, Vec::new(), false),
                            ),
                            (
                                new_gstring_par("c".to_string(), Vec::new(), false),
                                new_gint_par(3, Vec::new(), false),
                            ),
                        ]),
                    ))),
                }])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_elist_expr(
        vec![
            new_etuple_par(vec![
                new_gstring_par("a".to_string(), Vec::new(), false),
                new_gint_par(1, Vec::new(), false),
            ]),
            new_etuple_par(vec![
                new_gstring_par("b".to_string(), Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ]),
            new_etuple_par(vec![
                new_gstring_par("c".to_string(), Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ])
        ],
        Vec::new(),
        false,
        None
    )])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_list_method_should_transform_tuple_into_list() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toList".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                        ps: vec![
                            new_gint_par(1, Vec::new(), false),
                            new_gint_par(2, Vec::new(), false),
                            new_gint_par(3, Vec::new(), false),
                        ],
                        locally_free: Vec::new(),
                        connective_used: false,
                    })),
                }])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![new_elist_expr(
        vec![
            new_gint_par(1, Vec::new(), false),
            new_gint_par(2, Vec::new(), false),
            new_gint_par(3, Vec::new(), false),
        ],
        Vec::new(),
        false,
        None
    )])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_turn_list_into_set() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toSet".to_string(),
                target: Some(new_elist_par(
                    vec![
                        new_gint_par(1, Vec::new(), false),
                        new_gint_par(2, Vec::new(), false),
                        new_gint_par(3, Vec::new(), false),
                    ],
                    Vec::new(),
                    false,
                    None,
                    Vec::new(),
                    false,
                )),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_turn_list_with_duplicate_into_set_without_duplicate() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toSet".to_string(),
                target: Some(new_elist_par(
                    vec![
                        new_gint_par(1, Vec::new(), false),
                        new_gint_par(1, Vec::new(), false),
                    ],
                    Vec::new(),
                    false,
                    None,
                    Vec::new(),
                    false,
                )),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![new_gint_par(1, Vec::new(), false)]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_turn_empty_list_into_empty_set() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toSet".to_string(),
                target: Some(new_elist_par(
                    vec![],
                    Vec::new(),
                    false,
                    None,
                    Vec::new(),
                    false,
                )),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_transform_list_of_tuples_into_map() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(Par::default().with_exprs(vec![new_elist_expr(
                    vec![
                        new_etuple_par(vec![
                            new_gstring_par("a".to_string(), Vec::new(), false),
                            new_gint_par(1, Vec::new(), false),
                        ]),
                        new_etuple_par(vec![
                            new_gstring_par("b".to_string(), Vec::new(), false),
                            new_gint_par(2, Vec::new(), false),
                        ]),
                        new_etuple_par(vec![
                            new_gstring_par("c".to_string(), Vec::new(), false),
                            new_gint_par(3, Vec::new(), false),
                        ]),
                    ],
                    Vec::new(),
                    false,
                    None,
                )])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );
    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gstring_par("a".to_string(), Vec::new(), false),
                    new_gint_par(1, Vec::new(), false),
                ),
                (
                    new_gstring_par("b".to_string(), Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ),
                (
                    new_gstring_par("c".to_string(), Vec::new(), false),
                    new_gint_par(3, Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_transform_set_of_tuples_into_map() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
                        ParSet::create_from_vec(vec![
                            new_etuple_par(vec![
                                new_gstring_par("a".to_string(), Vec::new(), false),
                                new_gint_par(1, Vec::new(), false),
                            ]),
                            new_etuple_par(vec![
                                new_gstring_par("b".to_string(), Vec::new(), false),
                                new_gint_par(2, Vec::new(), false),
                            ]),
                            new_etuple_par(vec![
                                new_gstring_par("c".to_string(), Vec::new(), false),
                                new_gint_par(3, Vec::new(), false),
                            ]),
                        ]),
                    ))),
                }])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gstring_par("a".to_string(), Vec::new(), false),
                    new_gint_par(1, Vec::new(), false),
                ),
                (
                    new_gstring_par("b".to_string(), Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ),
                (
                    new_gstring_par("c".to_string(), Vec::new(), false),
                    new_gint_par(3, Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_turn_map_into_set() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toSet".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
                        ParMap::create_from_vec(vec![
                            (
                                new_gstring_par("a".to_string(), Vec::new(), false),
                                new_gint_par(1, Vec::new(), false),
                            ),
                            (
                                new_gstring_par("b".to_string(), Vec::new(), false),
                                new_gint_par(2, Vec::new(), false),
                            ),
                            (
                                new_gstring_par("c".to_string(), Vec::new(), false),
                                new_gint_par(3, Vec::new(), false),
                            ),
                        ]),
                    ))),
                }])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_etuple_par(vec![
                    new_gstring_par("a".to_string(), Vec::new(), false),
                    new_gint_par(1, Vec::new(), false),
                ]),
                new_etuple_par(vec![
                    new_gstring_par("b".to_string(), Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ]),
                new_etuple_par(vec![
                    new_gstring_par("c".to_string(), Vec::new(), false),
                    new_gint_par(3, Vec::new(), false),
                ]),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_correctly_do_put_operations() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(Par::default().with_exprs(vec![new_elist_expr(
                    vec![
                        new_etuple_par(vec![
                            new_gstring_par("a".to_string(), Vec::new(), false),
                            new_gint_par(1, Vec::new(), false),
                        ]),
                        new_etuple_par(vec![
                            new_gstring_par("a".to_string(), Vec::new(), false),
                            new_gint_par(2, Vec::new(), false),
                        ]),
                    ],
                    Vec::new(),
                    false,
                    None,
                )])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![(
                new_gstring_par("a".to_string(), Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
            ),]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_turn_empty_list_into_empty_map() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(Par::default().with_exprs(vec![new_elist_expr(
                    vec![],
                    Vec::new(),
                    false,
                    None,
                )])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_not_change_the_object_it_is_applied_on() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
                ParSet::create_from_vec(vec![
                    new_gint_par(1, Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                    new_gint_par(3, Vec::new(), false),
                ]),
            ))),
        }]),
        &env,
    );

    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
            ParSet::create_from_vec(vec![
                new_gint_par(1, Vec::new(), false),
                new_gint_par(2, Vec::new(), false),
                new_gint_par(3, Vec::new(), false),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_not_change_the_object_it_is_applied_on() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
                        ParMap::create_from_vec(vec![
                            (
                                new_gstring_par("a".to_string(), Vec::new(), false),
                                new_gint_par(1, Vec::new(), false),
                            ),
                            (
                                new_gstring_par("b".to_string(), Vec::new(), false),
                                new_gint_par(2, Vec::new(), false),
                            ),
                            (
                                new_gstring_par("c".to_string(), Vec::new(), false),
                                new_gint_par(3, Vec::new(), false),
                            ),
                        ]),
                    ))),
                }])),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_ok());
    assert_eq!(res.unwrap().exprs, vec![Expr {
        expr_instance: Some(ExprInstance::EMapBody(ParMapTypeMapper::par_map_to_emap(
            ParMap::create_from_vec(vec![
                (
                    new_gstring_par("a".to_string(), Vec::new(), false),
                    new_gint_par(1, Vec::new(), false),
                ),
                (
                    new_gstring_par("b".to_string(), Vec::new(), false),
                    new_gint_par(2, Vec::new(), false),
                ),
                (
                    new_gstring_par("c".to_string(), Vec::new(), false),
                    new_gint_par(3, Vec::new(), false),
                ),
            ]),
        ))),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_throw_error_if_not_called_with_correct_types() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(new_elist_par(
                    vec![
                        new_gstring_par("a".to_string(), Vec::new(), false),
                        new_etuple_par(vec![
                            new_gstring_par("b".to_string(), Vec::new(), false),
                            new_gint_par(2, Vec::new(), false),
                        ]),
                    ],
                    Vec::new(),
                    false,
                    None,
                    Vec::new(),
                    false,
                )),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodNotDefined {
            method: "to_map".to_string(),
            other_type: "types except List[(K,V)]".to_string()
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_throw_error_when_called_with_arguments() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(new_elist_par(
                    vec![new_etuple_par(vec![
                        new_gstring_par("b".to_string(), Vec::new(), false),
                        new_gint_par(2, Vec::new(), false),
                    ])],
                    Vec::new(),
                    false,
                    None,
                    Vec::new(),
                    false,
                )),
                arguments: vec![new_gint_par(2, Vec::new(), false)],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodArgumentNumberMismatch {
            method: "to_map".to_string(),
            expected: 0,
            actual: 1
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_map_method_should_throw_error_when_called_on_an_int() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toMap".to_string(),
                target: Some(new_gint_par(2, Vec::new(), false)),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodNotDefined {
            method: "to_map".to_string(),
            other_type: "int".to_string()
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_throw_error_when_called_with_arguments() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toSet".to_string(),
                target: Some(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::ESetBody(ParSetTypeMapper::par_set_to_eset(
                        ParSet::create_from_vec(vec![]),
                    ))),
                }])),
                arguments: vec![new_gint_par(2, Vec::new(), false)],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodArgumentNumberMismatch {
            method: "to_set".to_string(),
            expected: 0,
            actual: 1
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn to_set_method_should_throw_error_when_called_on_an_int() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let res = reducer.eval_expr(
        &Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EMethodBody(EMethod {
                method_name: "toSet".to_string(),
                target: Some(new_gint_par(2, Vec::new(), false)),
                arguments: vec![],
                locally_free: Vec::new(),
                connective_used: false,
            })),
        }]),
        &env,
    );

    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::MethodNotDefined {
            method: "to_set".to_string(),
            other_type: "int".to_string()
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn term_split_size_max_should_be_evaluated_for_max_size() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let p = New {
        bind_count: 1,
        p: Some(Par::default()),
        uri: vec![],
        injections: BTreeMap::new(),
        locally_free: vec![],
        space_types: Vec::new(),
    };
    let news = vec![p; i16::MAX as usize];
    let proc = Par::default().with_news(news);

    let res = reducer.eval(proc, &env, rand()).await;
    assert!(res.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn term_split_size_max_should_limited_to_max_value() {
    let (_, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let env = Env::new();
    let p = New {
        bind_count: 1,
        p: Some(Par::default()),
        uri: vec![],
        injections: BTreeMap::new(),
        locally_free: vec![],
        space_types: Vec::new(),
    };
    let news = vec![p; i16::MAX as usize + 1];
    let proc = Par::default().with_news(news);

    let res = reducer.eval(proc, &env, rand()).await;
    assert!(res.is_err());
    assert_eq!(
        res,
        Err(InterpreterError::ReduceError(
            "The number of terms in the Par is 32768, which exceeds the limit of 32767".to_string()
        ))
    )
}

// =====================================================================
// Phase 7: receive guard runtime — `where` clause on for-comprehensions
// evaluated inside the rspace matcher (plan §3.5 / Option 3).
// =====================================================================

/// Build a guard Par expressing `BoundVar(0) > GInt(0)`. The matcher
/// resolves BoundVar(0) to the bind's first bound variable.
fn guard_first_bound_gt_zero() -> Par {
    let p1 = new_boundvar_par(0, models::create_bit_vector(&[0]), false);
    let p2 = new_gint_par(0, Vec::new(), false);
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EGtBody(models::rhoapi::EGt {
            p1: Some(p1),
            p2: Some(p2),
        })),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receive_with_true_guard_should_consume_message() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_send = rand().split_byte(0);
    let split_recv = rand().split_byte(1);
    let chan = new_gstring_par("c".to_string(), Vec::new(), false);

    // Send 5 (positive → guard `x > 0` passes).
    let send = Par::default().with_sends(vec![Send {
        chan: Some(chan.clone()),
        data: vec![new_gint_par(5, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(chan.clone()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_first_bound_gt_zero()),
    }]);

    let env: Env<Par> = Env::new();
    reducer.eval(send, &env, split_send).await.unwrap();
    reducer.eval(receive, &env, split_recv).await.unwrap();

    let result = space.to_map().await;
    assert!(
        result.is_empty(),
        "tuple space should be empty after guard-true match: {result:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receive_with_false_guard_should_leave_data_and_continuation() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let split_send = rand().split_byte(0);
    let split_recv = rand().split_byte(1);
    let chan = new_gstring_par("c".to_string(), Vec::new(), false);

    // Send -3 (non-positive → guard `x > 0` fails).
    let send = Par::default().with_sends(vec![Send {
        chan: Some(chan.clone()),
        data: vec![new_gint_par(-3, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(chan.clone()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_first_bound_gt_zero()),
    }]);

    let env: Env<Par> = Env::new();
    reducer.eval(send, &env, split_send).await.unwrap();
    reducer.eval(receive, &env, split_recv).await.unwrap();

    let result = space.to_map().await;
    let row = result
        .get(&vec![chan.clone()])
        .expect("channel should still hold state after guard-fail");
    assert_eq!(
        row.data.len(),
        1,
        "the unmatched datum stays in the tuple space"
    );
    assert_eq!(row.wks.len(), 1, "the continuation stays installed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn receive_with_guard_filters_among_multiple_messages() {
    // Send -1 first (guard fails), then send 7 (guard passes). Verify
    // only the matching message is consumed and the continuation fires.
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan = new_gstring_par("c".to_string(), Vec::new(), false);
    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(chan.clone()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_first_bound_gt_zero()),
    }]);

    let send_neg = Par::default().with_sends(vec![Send {
        chan: Some(chan.clone()),
        data: vec![new_gint_par(-1, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let send_pos = Par::default().with_sends(vec![Send {
        chan: Some(chan.clone()),
        data: vec![new_gint_par(7, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(receive, &env, rand().split_byte(0))
        .await
        .unwrap();
    reducer
        .eval(send_neg.clone(), &env, rand().split_byte(1))
        .await
        .unwrap();
    // After send_neg: guard failed, the -1 datum stays AND the
    // continuation stays installed.
    let mid = space.to_map().await;
    let mid_row = mid.get(&vec![chan.clone()]).expect("state present");
    assert_eq!(mid_row.data.len(), 1, "rejected datum stays");
    assert_eq!(mid_row.wks.len(), 1, "continuation stays");

    reducer
        .eval(send_pos, &env, rand().split_byte(2))
        .await
        .unwrap();

    let final_state = space.to_map().await;
    let final_row = final_state.get(&vec![chan]).expect("state present");
    // The 7 was consumed (guard true); the -1 still sitting there.
    assert_eq!(final_row.data.len(), 1, "the rejected -1 still sits there");
    assert_eq!(final_row.wks.len(), 0, "continuation fired and was removed");
}

// =====================================================================
// Phase 9: cross-channel multi-bind `where` guards (plan §7.12). The
// guard now lives on the TaggedContinuation and is evaluated by the
// matcher coordinator after every spatial bind has matched, so it can
// reference variables bound by *any* of the binds.
// =====================================================================

/// Build a guard expressing `BoundVar(0) + BoundVar(1) > GInt(10)`.
/// In a two-bind receive `for(@x <- a; @y <- b)` the parser would emit
/// BoundVar(0) for the most recently bound name (y) and BoundVar(1) for
/// the previously bound name (x). The matcher concatenates bind 0's
/// pars with bind 1's pars and pushes them into rho-pure-eval's Env in
/// that order, so this guard reads as `x + y > 10`.
fn guard_cross_bind_sum_gt_ten() -> Par {
    let lhs = new_eplus_par(
        new_boundvar_par(1, models::create_bit_vector(&[1]), false),
        new_boundvar_par(0, models::create_bit_vector(&[0]), false),
    );
    let rhs = new_gint_par(10, Vec::new(), false);
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EGtBody(models::rhoapi::EGt {
            p1: Some(lhs),
            p2: Some(rhs),
        })),
    }])
}

/// Build a non-commutative guard `BoundVar(1) > 100 && BoundVar(0) < 100`,
/// which reads as `x > 100 && y < 100` for `for(@x <- a & @y <- b)`. If the
/// matcher ever swapped the bind order on the env stack (so x and y were
/// resolved from each other's slots), this guard would fire on the wrong
/// data, which the commutative `x + y > 10` guard cannot detect.
fn guard_cross_bind_x_gt_100_and_y_lt_100() -> Par {
    let x = new_boundvar_par(1, models::create_bit_vector(&[1]), false);
    let y = new_boundvar_par(0, models::create_bit_vector(&[0]), false);
    let x_gt_100 = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EGtBody(models::rhoapi::EGt {
            p1: Some(x),
            p2: Some(new_gint_par(100, Vec::new(), false)),
        })),
    }]);
    let y_lt_100 = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ELtBody(models::rhoapi::ELt {
            p1: Some(y),
            p2: Some(new_gint_par(100, Vec::new(), false)),
        })),
    }]);
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EAndBody(models::rhoapi::EAnd {
            p1: Some(x_gt_100),
            p2: Some(y_lt_100),
        })),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_bind_guard_should_commit_when_combined_predicate_holds() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan_a = new_gstring_par("a".to_string(), Vec::new(), false);
    let chan_b = new_gstring_par("b".to_string(), Vec::new(), false);

    // 3 + 15 = 18 > 10 → guard passes → both messages consumed,
    // continuation fires, tuple space ends up empty.
    let send_a = Par::default().with_sends(vec![Send {
        chan: Some(chan_a.clone()),
        data: vec![new_gint_par(3, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    let send_b = Par::default().with_sends(vec![Send {
        chan: Some(chan_b.clone()),
        data: vec![new_gint_par(15, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_a.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_b.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_sum_gt_ten()),
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(send_a, &env, rand().split_byte(0))
        .await
        .unwrap();
    reducer
        .eval(send_b, &env, rand().split_byte(1))
        .await
        .unwrap();
    reducer
        .eval(receive, &env, rand().split_byte(2))
        .await
        .unwrap();

    let result = space.to_map().await;
    assert!(
        result.is_empty(),
        "tuple space should be empty after cross-bind guard passes: {result:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_bind_guard_should_leave_data_when_combined_predicate_fails() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan_a = new_gstring_par("a".to_string(), Vec::new(), false);
    let chan_b = new_gstring_par("b".to_string(), Vec::new(), false);

    // 3 + 5 = 8 ≤ 10 → guard fails → neither bind commits. Both data
    // points stay in their channels and the continuation gets installed.
    let send_a = Par::default().with_sends(vec![Send {
        chan: Some(chan_a.clone()),
        data: vec![new_gint_par(3, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    let send_b = Par::default().with_sends(vec![Send {
        chan: Some(chan_b.clone()),
        data: vec![new_gint_par(5, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_a.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_b.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_sum_gt_ten()),
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(send_a, &env, rand().split_byte(0))
        .await
        .unwrap();
    reducer
        .eval(send_b, &env, rand().split_byte(1))
        .await
        .unwrap();
    reducer
        .eval(receive, &env, rand().split_byte(2))
        .await
        .unwrap();

    let result = space.to_map().await;
    // to_map only surfaces single-channel keys; multi-channel
    // continuation keys aren't enumerated here. We still verify the
    // *data* stays put — if the guard had passed and committed, both
    // data entries would have been removed.
    let row_a = result.get(&vec![chan_a]).expect("chan a state present");
    assert_eq!(row_a.data.len(), 1, "rejected datum on a stays");
    let row_b = result.get(&vec![chan_b]).expect("chan b state present");
    assert_eq!(row_b.data.len(), 1, "rejected datum on b stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_bind_guard_filters_among_multiple_messages() {
    // Send a=3 b=5 first (sum 8, guard fails → both stay), then send
    // b=20 (a=3 still there, sum 23, guard passes). Verify the second
    // pair gets consumed and the first pair stays in the tuple space.
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan_a = new_gstring_par("a".to_string(), Vec::new(), false);
    let chan_b = new_gstring_par("b".to_string(), Vec::new(), false);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_a.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_b.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_sum_gt_ten()),
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(receive, &env, rand().split_byte(0))
        .await
        .unwrap();

    // First pair: a=3, b=5 → guard fails, both stay.
    let send_a_small = Par::default().with_sends(vec![Send {
        chan: Some(chan_a.clone()),
        data: vec![new_gint_par(3, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    let send_b_small = Par::default().with_sends(vec![Send {
        chan: Some(chan_b.clone()),
        data: vec![new_gint_par(5, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    reducer
        .eval(send_a_small, &env, rand().split_byte(1))
        .await
        .unwrap();
    reducer
        .eval(send_b_small, &env, rand().split_byte(2))
        .await
        .unwrap();

    let mid = space.to_map().await;
    // After the failing pair: data for both channels still sitting in
    // the tuple space (the receive didn't commit). to_map can't show
    // the multi-channel wk, so we check via data presence.
    assert_eq!(
        mid.get(&vec![chan_a.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0),
        1,
        "rejected a=3 stays after first pair"
    );
    assert_eq!(
        mid.get(&vec![chan_b.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0),
        1,
        "rejected b=5 stays after first pair"
    );

    // Second pair: send b=20 (paired with the still-present a=3 → 23 > 10).
    let send_b_big = Par::default().with_sends(vec![Send {
        chan: Some(chan_b.clone()),
        data: vec![new_gint_par(20, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    reducer
        .eval(send_b_big, &env, rand().split_byte(3))
        .await
        .unwrap();

    let final_state = space.to_map().await;
    // a=3 should be consumed; the rejected b=5 stays put.
    assert!(
        final_state
            .get(&vec![chan_a])
            .map(|r| r.data.is_empty())
            .unwrap_or(true),
        "a=3 was consumed when guard finally passed"
    );
    let final_b = final_state.get(&vec![chan_b]).expect("chan b state");
    assert_eq!(final_b.data.len(), 1, "the rejected b=5 still sits there");
}

// Non-commutative cross-bind guard: would catch a swap of bind 0 / bind 1
// indices on the env stack — a regression the commutative `x + y > 10`
// guard above can't detect because addition is order-insensitive.
//
// Receive: `for (@x <- a & @y <- b where x > 100 && y < 100) { ... }`
//   x = BoundVar(1), y = BoundVar(0).
// Data: a=200, b=50 → x=200, y=50 → x>100 ∧ y<100 → true → fires.
// If indices were swapped: x=50, y=200 → false ∧ false → would NOT fire.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_bind_guard_non_commutative_fires_with_correct_index_assignment() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan_a = new_gstring_par("a".to_string(), Vec::new(), false);
    let chan_b = new_gstring_par("b".to_string(), Vec::new(), false);

    let send_a = Par::default().with_sends(vec![Send {
        chan: Some(chan_a.clone()),
        data: vec![new_gint_par(200, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    let send_b = Par::default().with_sends(vec![Send {
        chan: Some(chan_b.clone()),
        data: vec![new_gint_par(50, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_a.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_b.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_x_gt_100_and_y_lt_100()),
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(send_a, &env, rand().split_byte(0))
        .await
        .unwrap();
    reducer
        .eval(send_b, &env, rand().split_byte(1))
        .await
        .unwrap();
    reducer
        .eval(receive, &env, rand().split_byte(2))
        .await
        .unwrap();

    let result = space.to_map().await;
    assert!(
        result.is_empty(),
        "tuple space empty: guard with correct index→bind mapping fires; got {result:?}"
    );
}

// Mirror test: same guard, swapped data values. Would-be-true if and only
// if the index→bind mapping were reversed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_bind_guard_non_commutative_does_not_fire_when_data_violates_per_bind_order() {
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan_a = new_gstring_par("a".to_string(), Vec::new(), false);
    let chan_b = new_gstring_par("b".to_string(), Vec::new(), false);

    // Reversed values: a=50, b=200 → x=50, y=200 → x>100 is false →
    // guard fails → both data stay in their channels.
    let send_a = Par::default().with_sends(vec![Send {
        chan: Some(chan_a.clone()),
        data: vec![new_gint_par(50, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);
    let send_b = Par::default().with_sends(vec![Send {
        chan: Some(chan_b.clone()),
        data: vec![new_gint_par(200, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }]);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_a.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_b.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_x_gt_100_and_y_lt_100()),
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(send_a, &env, rand().split_byte(0))
        .await
        .unwrap();
    reducer
        .eval(send_b, &env, rand().split_byte(1))
        .await
        .unwrap();
    reducer
        .eval(receive, &env, rand().split_byte(2))
        .await
        .unwrap();

    let result = space.to_map().await;
    let row_a = result.get(&vec![chan_a]).expect("chan a state present");
    assert_eq!(row_a.data.len(), 1, "rejected a=50 stays");
    let row_b = result.get(&vec![chan_b]).expect("chan b state present");
    assert_eq!(row_b.data.len(), 1, "rejected b=200 stays");
}

// =====================================================================
// Issue #1049: a `where` guard must try every spatial match on each
// channel, not just the first. The DFS in SpaceMatcher now backtracks
// past guard-fail combinations on both the consume and produce paths.
// =====================================================================

/// Build a guard expressing `BoundVar(0) < GInt(0)`, for single-bind
/// receives `for (@x <- c where x < 0)`.
fn guard_first_bound_lt_zero() -> Par {
    let p1 = new_boundvar_par(0, models::create_bit_vector(&[0]), false);
    let p2 = new_gint_par(0, Vec::new(), false);
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ELtBody(models::rhoapi::ELt {
            p1: Some(p1),
            p2: Some(p2),
        })),
    }])
}

/// Build a cross-bind guard `BoundVar(1) < GInt(0)`, reading as `x < 0`
/// for the join `for (@x <- c & @y <- d where x < 0)`. The guard only
/// constrains x; y is irrelevant.
fn guard_cross_bind_first_lt_zero() -> Par {
    let x = new_boundvar_par(1, models::create_bit_vector(&[1]), false);
    let zero = new_gint_par(0, Vec::new(), false);
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ELtBody(models::rhoapi::ELt {
            p1: Some(x),
            p2: Some(zero),
        })),
    }])
}

fn gint_send(channel: &Par, value: i64) -> Par {
    Par::default().with_sends(vec![Send {
        chan: Some(channel.clone()),
        data: vec![new_gint_par(value, Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }])
}

/// A Par that, when reduced, fires `out!("FIRED")` — our positive
/// observable signal that a `where`-guarded receive committed.
fn fire_signal_body(out: &Par) -> Par {
    Par::default().with_sends(vec![Send {
        chan: Some(out.clone()),
        data: vec![new_gstring_par("FIRED".to_string(), Vec::new(), false)],
        persistent: false,
        locally_free: Vec::new(),
        connective_used: false,
        params: None,
    }])
}

/// Number of trials to drive down the probability that a first-match
/// regression accidentally passes under random shuffle. With `k = 10`
/// positives + 1 negative per trial, the worst-case per-trial chance
/// of accidental pass is 1/11; across `TRIALS = 5` the chance of a
/// regression passing all trials is `(1/11)^5 ≈ 6e-6`, below the
/// level we would tolerate in CI.
const WHERE_GUARD_TRIALS: u8 = 5;
const WHERE_GUARD_POSITIVES: i64 = 10;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn where_guard_retries_past_rejected_first_match_consume_side() {
    // Issue #1049 reproduction, strengthened against random-shuffle
    // false positives: k positive datums + 1 negative sit in the tuple
    // space before the receive runs. The consume-path DFS must
    // backtrack past every positive to reach the negative. We assert
    // the receive fired by a positive signal on an `out` channel,
    // independent of which datum shuffle surfaces first, and repeat
    // the scenario across fresh spaces so a first-match regression
    // has only `(1/(k+1))^TRIALS` chance of slipping through.
    let chan = new_gstring_par("c".to_string(), Vec::new(), false);
    let out = new_gstring_par("out".to_string(), Vec::new(), false);
    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(chan.clone()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(fire_signal_body(&out)),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_first_bound_lt_zero()),
    }]);

    for trial in 0..WHERE_GUARD_TRIALS {
        let (space, reducer) =
            create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
                .await;
        let env: Env<Par> = Env::new();
        // k positives, then one negative — order of installation is
        // irrelevant because the store shuffles before the search.
        for i in 0..WHERE_GUARD_POSITIVES {
            reducer
                .eval(
                    gint_send(&chan, i + 1),
                    &env,
                    rand().split_byte(trial).split_byte(i as u8),
                )
                .await
                .unwrap();
        }
        reducer
            .eval(
                gint_send(&chan, -5),
                &env,
                rand().split_byte(trial).split_byte(255),
            )
            .await
            .unwrap();
        reducer
            .eval(
                receive.clone(),
                &env,
                rand().split_byte(trial).split_byte(254),
            )
            .await
            .unwrap();

        let result = space.to_map().await;
        let fired = result
            .get(&vec![out.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            fired, 1,
            "trial {trial}: out channel should have exactly one FIRED signal"
        );
        let c_data = result
            .get(&vec![chan.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            c_data, WHERE_GUARD_POSITIVES as usize,
            "trial {trial}: the k positives should remain, the negative consumed"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn where_guard_retries_past_rejected_first_match_produce_side_join() {
    // Produce-path exercise for the DFS backtracking. A join receive
    // `for (@x <- c & @y <- d where x < 0)` waits with k positive
    // datums already on c (each stored because the receive couldn't
    // commit without any d data). When d!(0) arrives, the DFS must
    // backtrack past every positive on c to find the negative in the
    // already-stored data — a scenario the old first-match code never
    // completed. (The single-channel produce variant was deleted: the
    // incoming datum is prepended to the search list and always
    // tried first, so it never exercises backtracking regardless.)
    let chan_c = new_gstring_par("c".to_string(), Vec::new(), false);
    let chan_d = new_gstring_par("d".to_string(), Vec::new(), false);
    let out = new_gstring_par("out".to_string(), Vec::new(), false);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_c.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_d.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(fire_signal_body(&out)),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_first_lt_zero()),
    }]);

    for trial in 0..WHERE_GUARD_TRIALS {
        let (space, reducer) =
            create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
                .await;
        let env: Env<Par> = Env::new();
        reducer
            .eval(
                receive.clone(),
                &env,
                rand().split_byte(trial).split_byte(0),
            )
            .await
            .unwrap();
        // k positives then the negative all land on c. None fire the
        // receive yet because d is still empty.
        for i in 0..WHERE_GUARD_POSITIVES {
            reducer
                .eval(
                    gint_send(&chan_c, i + 1),
                    &env,
                    rand().split_byte(trial).split_byte(i as u8 + 1),
                )
                .await
                .unwrap();
        }
        reducer
            .eval(
                gint_send(&chan_c, -5),
                &env,
                rand().split_byte(trial).split_byte(254),
            )
            .await
            .unwrap();
        // d!(0) arrives — the produce-side DFS now sees c with k+1
        // data and must find the negative to commit.
        reducer
            .eval(
                gint_send(&chan_d, 0),
                &env,
                rand().split_byte(trial).split_byte(255),
            )
            .await
            .unwrap();

        let result = space.to_map().await;
        let fired = result
            .get(&vec![out.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            fired, 1,
            "trial {trial}: out channel should have exactly one FIRED signal"
        );
        let c_data = result
            .get(&vec![chan_c.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            c_data, WHERE_GUARD_POSITIVES as usize,
            "trial {trial}: the k positives remain, the negative consumed"
        );
        let d_data = result
            .get(&vec![chan_d.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            d_data, 0,
            "trial {trial}: d=0 was consumed by the passing combination"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn where_guard_retries_past_rejected_first_match_join() {
    // Issue #1049 join variant, strengthened the same way. After k
    // positive sends on c, one negative on c, and a d!(0), the join
    // receive `for (@x <- c & @y <- d where x < 0)` must commit on
    // (c = -5, d = 0). Signal via an `out` channel; repeat across
    // trials so random shuffle can't mask a first-match regression.
    let chan_c = new_gstring_par("c".to_string(), Vec::new(), false);
    let chan_d = new_gstring_par("d".to_string(), Vec::new(), false);
    let out = new_gstring_par("out".to_string(), Vec::new(), false);

    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_c.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
            ReceiveBind {
                patterns: vec![new_freevar_par(0, Vec::new())],
                source: Some(chan_d.clone()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
                query_spec: None,
            },
        ],
        body: Some(fire_signal_body(&out)),
        persistent: false,
        peek: false,
        bind_count: 2,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_cross_bind_first_lt_zero()),
    }]);

    for trial in 0..WHERE_GUARD_TRIALS {
        let (space, reducer) =
            create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
                .await;
        let env: Env<Par> = Env::new();
        for i in 0..WHERE_GUARD_POSITIVES {
            reducer
                .eval(
                    gint_send(&chan_c, i + 1),
                    &env,
                    rand().split_byte(trial).split_byte(i as u8),
                )
                .await
                .unwrap();
        }
        reducer
            .eval(
                gint_send(&chan_c, -5),
                &env,
                rand().split_byte(trial).split_byte(253),
            )
            .await
            .unwrap();
        reducer
            .eval(
                gint_send(&chan_d, 0),
                &env,
                rand().split_byte(trial).split_byte(254),
            )
            .await
            .unwrap();
        reducer
            .eval(
                receive.clone(),
                &env,
                rand().split_byte(trial).split_byte(255),
            )
            .await
            .unwrap();

        let result = space.to_map().await;
        let fired = result
            .get(&vec![out.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            fired, 1,
            "trial {trial}: out channel should have exactly one FIRED signal"
        );
        let c_data = result
            .get(&vec![chan_c.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(
            c_data, WHERE_GUARD_POSITIVES as usize,
            "trial {trial}: the k positives on c remain"
        );
        let d_data = result
            .get(&vec![chan_d.clone()])
            .map(|r| r.data.len())
            .unwrap_or(0);
        assert_eq!(d_data, 0, "trial {trial}: d=0 consumed");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn where_guard_exhausts_and_stores_continuation() {
    // Every datum on the channel fails the guard; the DFS tries every
    // combination (here: every datum), concludes there is no commit,
    // and the receive is installed waiting. Nothing gets consumed.
    let (space, reducer) =
        create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
            .await;

    let chan = new_gstring_par("c".to_string(), Vec::new(), false);
    let receive = Par::default().with_receives(vec![Receive {
        binds: vec![ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(chan.clone()),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }],
        body: Some(Par::default()),
        persistent: false,
        peek: false,
        bind_count: 1,
        locally_free: Vec::new(),
        connective_used: false,
        condition: Some(guard_first_bound_lt_zero()),
    }]);

    let env: Env<Par> = Env::new();
    reducer
        .eval(gint_send(&chan, 1), &env, rand().split_byte(0))
        .await
        .unwrap();
    reducer
        .eval(gint_send(&chan, 2), &env, rand().split_byte(1))
        .await
        .unwrap();
    reducer
        .eval(gint_send(&chan, 3), &env, rand().split_byte(2))
        .await
        .unwrap();
    reducer
        .eval(receive, &env, rand().split_byte(3))
        .await
        .unwrap();

    let result = space.to_map().await;
    let row = result.get(&vec![chan]).expect("c state present");
    assert_eq!(row.data.len(), 3, "all three positive datums stay");
    assert_eq!(row.wks.len(), 1, "the continuation is installed waiting");
}
