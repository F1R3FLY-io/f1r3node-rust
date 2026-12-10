use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

#[test]
fn concurrent_let_compiles_to_one_join_receive() {
    let par =
        Compiler::source_to_adt("let x0 <- 0 & x1 <- 1 & x2 <- 2 in { @9!(*x0 | *x1 | *x2) }")
            .expect("concurrent let compiles");

    let new = par.news.first().expect("let creates private channels");
    let body = new.p.as_ref().expect("new has a body");

    assert_eq!(body.receives.len(), 1);
    assert_eq!(body.receives[0].binds.len(), 3);
}

#[test]
fn concurrent_let_with_failed_pattern_keeps_one_join_receive() {
    let par = Compiler::source_to_adt("let @1 <- 1 & @5 <- 2 in { @9!(0) }")
        .expect("concurrent let compiles");

    let new = par.news.first().expect("let creates private channels");
    let body = new.p.as_ref().expect("new has a body");

    assert_eq!(body.receives.len(), 1);
    assert_eq!(body.receives[0].binds.len(), 2);
}

#[tokio::test]
async fn failed_concurrent_let_match_does_not_consume_an_earlier_datum() {
    with_runtime("concurrent-let-join-", |mut runtime| async move {
        let before = runtime.get_hot_changes().await;
        let initial_data: usize = before.values().map(|row| row.data.len()).sum();

        let result = runtime
            .evaluate_with_term("let @1 <- 1 & @5 <- 2 in { @9!(0) }")
            .await
            .expect("concurrent let evaluates");
        assert!(result.errors.is_empty(), "{:?}", result.errors);

        let after = runtime.get_hot_changes().await;
        let final_data: usize = after.values().map(|row| row.data.len()).sum();
        assert_eq!(final_data, initial_data + 2);
    })
    .await;
}
