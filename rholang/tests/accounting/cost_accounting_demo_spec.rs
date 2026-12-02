//! W1 Phase 5 — the cost-accounting demo as a NATIVE integration test.
//!
//! `examples/cost_accounting_demo.rho` is the full feature showcase; it exercises
//! EVERY surface form W1 recognizes: ground `[s]`, compound `(*)`, lollipop `-o`,
//! section `# P`, depth-N budget stacks `s :: s :: ()`, ring-fenced `new`-bound
//! signatures, per-clause signed binds `{% y <- x %}[s]`, and the N-ary atomic
//! join. Compiling + running it end-to-end validates the W1 normalizer on the
//! most complex real program.
//!
//! REV STACKS AND THE OWNER CHECK (the ca-canary merge of 2026-11-25). A token
//! stack `s :: ()` is a REV payment of one unit per cell from the writer's
//! wallet to the wallet of each cell, and the node refuses any seal naming a
//! wallet that the running deployment neither signs nor holds. The test signs
//! the demo's deployment with one key and funds that key's wallet. Every actor
//! of the demo is a `new`-bound name, so its seals pass. The test asserts the
//! GUARD-enforced conservation invariants (MONEY total 410 and WIDGET total 83,
//! 67 opening + 16 produced, with no cell ever negative) and that the deployer
//! pays exactly one REV unit per stack cell. A refused seal fails its whole
//! deployment, so each "thief" of the demo runs as a deployment of its own:
//! the owner check refuses it, and the cells of the demo are unchanged.

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
// Added by the ca-canary merge of 2026-11-25 (ruling 2, F:307).
use rholang::rust::interpreter::accounting::rev_stack::RevAmount;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

// Added by the ca-canary merge of 2026-11-25 (ruling 2, F:307).
use super::test_support::{rev_balance, sign_and_fund, sign_with_key, OWNER_CHECK_REFUSAL};

const DEMO: &str = include_str!("../../../examples/cost_accounting_demo.rho");

// Added by the ca-canary merge of 2026-11-25 (ruling 2, F:307): the deployer
// of the demo, its opening REV, and the cells of the demo's stacks. Each cell
// costs the deployer one REV unit.
const DEPLOYER_KEY: [u8; 65] = [4; 65];
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
// const OPENING_REV: RevAmount = 100;
// const DEMO_CELLS: RevAmount = 24;
const OPENING_REV: RevAmount = RevAmount::from_u64(100);
const DEMO_CELLS: RevAmount = RevAmount::from_u64(24);

/// Added by the ca-canary merge of 2026-11-25 (F:307): the signer of each
/// thief's deployment, which is none of the names that the thieves spell.
const THIEF_KEY: [u8; 65] = [5; 65];

/// Added by the ca-canary merge of 2026-11-25 (F:307): the THIEVES section of
/// the demo. Each seal spells a name that the deployment neither signs nor
/// holds, so each attempt runs as a deployment of its own.
const THIEVES: [&str; 3] = [
    r#"new r in { {% @"swap"!("Sue_cash","Whse_cash","Sue_stk","Cy_home", 5, 3, *r) %}[ eve ] }"#,
    r#"new r in { {% @"swap"!("Di_cash","Whse_cash","Sue_stk","Cy_home", 5, 2, *r) %}[ diSig ] }"#,
    r#"for ( {% @ord <- @"Zed_orders" %}[ zedDesk ] ) { @"audit"!(("Zed desk intake", ord)) }"#,
];

/// Added by the ca-canary merge of 2026-11-25: the MONEY and WIDGET cells.
const MONEY_CELLS: [&str; 9] = [
    "Ada_cash",
    "Ben_cash",
    "Cy_cash",
    "Di_cash",
    "Sue_cash",
    "Sam_cash",
    "Whse_cash",
    "Fae_cash",
    "Gus_cash",
];
const WIDGET_CELLS: [&str; 11] = [
    "Fab1_out",
    "Fab2_out",
    "Whse_stk",
    "Sue_stk",
    "Sam_stk",
    "Flash_stk",
    "Ada_home",
    "Ben_home",
    "Cy_home",
    "Fae_home",
    "Gus_home",
];

async fn fresh_runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("in-memory rspace stores");
    let (runtime, _replay, _hist) = create_runtimes(store, false, &mut Vec::new()).await;
    runtime
}

/// The whole feature-rich demo NORMALIZES under native recognition — every
/// surface form (ground / compound / lollipop / `#P` / budget stack / ring-fenced
/// `new`-bound sig / per-clause bind / N-ary join) is recognized end-to-end with
/// no double-metering gate emitted.
#[test]
fn demo_normalizes_under_native_recognition() {
    Compiler::source_to_adt(DEMO).expect("the cost-accounting demo must normalize natively");
}

/// Sum the integer values currently resting on the named (quoted-string) cells,
/// asserting none is negative. After the program reaches quiescence each cell
/// holds exactly its final value (every SWAP/MOVE re-produces the cells it
/// consumes), so the sum is the conserved resource total.
async fn cell_total(runtime: &RhoRuntimeImpl, names: &[&str]) -> i64 {
    let mut total = 0_i64;
    for name in names {
        let channel = Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::GString(name.to_string())),
        }]);
        let data = runtime.get_data(&channel).await;
        let value: i64 = data
            .iter()
            .flat_map(|datum| datum.a.pars.iter())
            .flat_map(|par| par.exprs.iter())
            .filter_map(|expr| match &expr.expr_instance {
                Some(ExprInstance::GInt(n)) => Some(*n),
                _ => None,
            })
            .sum();
        assert!(
            value >= 0,
            "cell `{name}` must never go negative (got {value})"
        );
        total += value;
    }
    total
}

/// The demo RUNS to completion natively and the GUARD-enforced conservation
/// invariants hold: MONEY total 410, WIDGET total 83, no cell negative.
#[tokio::test]
async fn demo_runs_and_conserves_money_and_inventory() {
    let mut runtime = fresh_runtime().await;
    // Added by the ca-canary merge of 2026-11-25 (ruling 2): the deployment is
    // signed by a key whose wallet pays the demo's stacks.
    let deployer = sign_and_fund(
        &runtime,
        b"cost-accounting-demo",
        &DEPLOYER_KEY,
        OPENING_REV,
    );
    let result = runtime
        .evaluate_with_phlo(DEMO, Cost::create(500_000_000, "cost_accounting_demo"))
        .await
        .expect("the demo must evaluate without a harness-level error");
    assert!(
        result.errors.is_empty(),
        "the demo must run to completion without runtime errors: {:?}",
        result.errors
    );

    // MONEY ledger (cash cells) — conserved at its opening total.
    let money = cell_total(&runtime, &[
        "Ada_cash",
        "Ben_cash",
        "Cy_cash",
        "Di_cash",
        "Sue_cash",
        "Sam_cash",
        "Whse_cash",
        "Fae_cash",
        "Gus_cash",
    ])
    .await;
    assert_eq!(money, 410, "MONEY is conserved at its opening total (410)");

    // INVENTORY ledger (stock/home cells) — opening 67 + produced 16 = 83.
    let widgets = cell_total(&runtime, &[
        "Fab1_out",
        "Fab2_out",
        "Whse_stk",
        "Sue_stk",
        "Sam_stk",
        "Flash_stk",
        "Ada_home",
        "Ben_home",
        "Cy_home",
        "Fae_home",
        "Gus_home",
    ])
    .await;
    assert_eq!(
        widgets, 83,
        "WIDGETs are conserved: 67 opening + 16 produced = 83"
    );

    // Added by the ca-canary merge of 2026-11-25 (ruling 2): each stack cell
    // moves one REV unit from the deployer's wallet.
    assert_eq!(
        rev_balance(&runtime, &deployer),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // OPENING_REV - DEMO_CELLS,
        OPENING_REV
            .checked_sub(DEMO_CELLS)
            .expect("the opening balance covers the cells"),
        "the deployer pays one REV unit per stack cell"
    );

    // Added by the ca-canary merge of 2026-11-25 (F:307): the owner check
    // refuses each thief, its deployment fails and is reverted, and the cells
    // of the demo keep their values.
    for thief in THIEVES {
        sign_with_key(&runtime, b"cost-accounting-demo-thief", &THIEF_KEY);
        let refused = runtime
            .evaluate_with_phlo(
                thief,
                Cost::create(500_000_000, "cost_accounting_demo_thief"),
            )
            .await
            .expect("a thief's deployment evaluates");
        assert!(
            matches!(
                refused.errors.as_slice(),
                [InterpreterError::ReduceError(message)] if message.starts_with(OWNER_CHECK_REFUSAL)
            ),
            "the owner check refuses `{thief}`: {:?}",
            refused.errors
        );
    }
    assert_eq!(cell_total(&runtime, &MONEY_CELLS).await, 410);
    assert_eq!(cell_total(&runtime, &WIDGET_CELLS).await, 83);
    assert_eq!(
        cell_total(&runtime, &["Di_cash"]).await,
        40,
        "the cash of Di is unchanged"
    );
    let zed_orders = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GString("Zed_orders".to_string())),
    }]);
    assert_eq!(
        runtime.get_data(&zed_orders).await.len(),
        1,
        "Zed's order rests unconsumed"
    );
}
