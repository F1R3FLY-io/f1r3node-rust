//! W1 multi-sig showcase — the cost-accounting MULTI-SIGNATURE TREASURY as a
//! NATIVE integration test.
//!
//! `examples/multi_sig_treasury.rho` centers on joint authority: 2-of-2 and
//! 3-of-3 compound `(*)` signatures, the combined-cell co-signed token, a 2-of-3
//! quorum built from racing pairs over a one-shot grant, lollipop `-o` delegation,
//! a `new`-bound ring-fenced reserve key, the receive-side per-clause signed join
//! `{% y <- x %}[s]`, and a `# P` charter signature. Compiling + running it
//! validates the W1 normalizer on every joint-authority surface form.
//!
//! REV STACKS AND THE OWNER CHECK (the ca-canary merge of 2026-11-25). A token
//! stack `s :: ()` is a REV payment of one unit per cell from the writer's
//! wallet to the wallet of each cell, and the node refuses any seal naming a
//! wallet that the running deployment neither signs nor holds. The test signs
//! the treasury's deployment with one key and funds that key's wallet. Every
//! trustee and officer is a `new`-bound name, so its seals pass. The test
//! asserts the GUARD-enforced conservation invariant (every `pay` / `release`
//! `match` re-emits both cells on both branches, so MONEY is conserved in every
//! interleaving: Treasury 500 + Quorum_grant 40 + Reserve 100 = 640, no cell
//! ever negative, the one-shot grant released exactly once) and that the
//! deployer pays exactly one REV unit per stack cell. A refused seal fails its
//! whole deployment, so the thief runs as a deployment of its own: the owner
//! check refuses it, and the Reserve pool is unchanged.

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

const TREASURY: &str = include_str!("../../../examples/multi_sig_treasury.rho");

// Added by the ca-canary merge of 2026-11-25 (ruling 2, F:307): the deployer
// of the treasury, its opening REV, and the cells of the treasury's stacks.
// Each cell costs the deployer one REV unit.
const DEPLOYER_KEY: [u8; 65] = [4; 65];
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
// const OPENING_REV: RevAmount = 100;
// const TREASURY_CELLS: RevAmount = 29;
const OPENING_REV: RevAmount = RevAmount::from_u64(100);
const TREASURY_CELLS: RevAmount = RevAmount::from_u64(29);

/// Added by the ca-canary merge of 2026-11-25 (F:307): the signer of the
/// thief's deployment, which is not the name that the thief spells.
const THIEF_KEY: [u8; 65] = [5; 65];

/// Added by the ca-canary merge of 2026-11-25 (F:307): the THIEF section of
/// the treasury. The seal spells `reserveSig` outside the scope that binds the
/// reserve key, so the attempt runs as a deployment of its own.
const THIEF: &str =
    r#"new r in { {% @"pay"!("Reserve", "Mallory_cash", 100, *r) %}[ reserveSig ] }"#;

/// Added by the ca-canary merge of 2026-11-25: the cash cells of the three
/// non-crossing pools.
const MONEY_CELLS: [&str; 15] = [
    "Treasury",
    "Dave_cash",
    "Doug_cash",
    "Frank_cash",
    "Erin_cash",
    "Heidi_cash",
    "Niaj_cash",
    "Olivia_cash",
    "Peggy_cash",
    "Ivan_cash",
    "Judy_cash",
    "Quorum_grant",
    "Grace_cash",
    "Reserve",
    "Mallory_cash",
];

async fn fresh_runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("in-memory rspace stores");
    let (runtime, _replay, _hist) = create_runtimes(store, false, &mut Vec::new()).await;
    runtime
}

/// The multi-sig treasury NORMALIZES under native recognition — every joint-authority
/// surface form (2-of-2 / 3-of-3 compound, combined-cell token, lollipop, `#P`
/// charter sig, per-clause signed join) is recognized end-to-end with no
/// double-metering gate emitted.
#[test]
fn treasury_normalizes_under_native_recognition() {
    Compiler::source_to_adt(TREASURY).expect("the multi-sig treasury must normalize natively");
}

/// Sum the integer values currently resting on the named (quoted-string) cells,
/// asserting none is negative. After the program reaches quiescence each cell
/// holds exactly its final value (every PAY/RELEASE re-produces the cells it
/// consumes), so the sum is the conserved money total.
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

/// The treasury RUNS to completion natively and the GUARD-enforced conservation
/// invariant holds: MONEY total 640 (Treasury 500 + Quorum_grant 40 + Reserve 100),
/// no cell negative — across all twelve cash cells of the three non-crossing pools.
#[tokio::test]
async fn treasury_runs_and_conserves_money() {
    let mut runtime = fresh_runtime().await;
    // Added by the ca-canary merge of 2026-11-25 (ruling 2): the deployment is
    // signed by a key whose wallet pays the treasury's stacks.
    let deployer = sign_and_fund(&runtime, b"multi-sig-treasury", &DEPLOYER_KEY, OPENING_REV);
    let result = runtime
        .evaluate_with_phlo(TREASURY, Cost::create(500_000_000, "multi_sig_treasury"))
        .await
        .expect("the multi-sig treasury must evaluate without a harness-level error");
    assert!(
        result.errors.is_empty(),
        "the treasury must run to completion without runtime errors: {:?}",
        result.errors
    );

    // MONEY ledger — the three non-crossing pools, conserved at their opening total.
    let money = cell_total(&runtime, &[
        // Treasury pool
        "Treasury",
        "Dave_cash",
        "Doug_cash",
        "Frank_cash",
        "Erin_cash",
        "Heidi_cash",
        "Niaj_cash",
        "Olivia_cash",
        "Peggy_cash",
        "Ivan_cash",
        "Judy_cash",
        // Quorum pool
        "Quorum_grant",
        "Grace_cash",
        // Reserve pool
        "Reserve",
        "Mallory_cash",
    ])
    .await;
    assert_eq!(
        money, 640,
        "MONEY is conserved at its opening total (Treasury 500 + Quorum_grant 40 + Reserve 100 = 640)"
    );

    // Added by the ca-canary merge of 2026-11-25 (ruling 2): each stack cell
    // moves one REV unit from the deployer's wallet.
    assert_eq!(
        rev_balance(&runtime, &deployer),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // OPENING_REV - TREASURY_CELLS,
        OPENING_REV
            .checked_sub(TREASURY_CELLS)
            .expect("the opening balance covers the cells"),
        "the deployer pays one REV unit per stack cell"
    );

    // Added by the ca-canary merge of 2026-11-25 (F:307): the owner check
    // refuses the thief, its deployment fails and is reverted, and the Reserve
    // pool keeps its opening balances.
    sign_with_key(&runtime, b"multi-sig-treasury-thief", &THIEF_KEY);
    let refused = runtime
        .evaluate_with_phlo(THIEF, Cost::create(500_000_000, "multi_sig_treasury_thief"))
        .await
        .expect("the thief's deployment evaluates");
    assert!(
        matches!(
            refused.errors.as_slice(),
            [InterpreterError::ReduceError(message)] if message.starts_with(OWNER_CHECK_REFUSAL)
        ),
        "the owner check refuses the thief: {:?}",
        refused.errors
    );
    assert_eq!(
        cell_total(&runtime, &["Reserve"]).await,
        100,
        "the Reserve keeps its 100"
    );
    assert_eq!(
        cell_total(&runtime, &["Mallory_cash"]).await,
        0,
        "the thief gains nothing"
    );
    assert_eq!(cell_total(&runtime, &MONEY_CELLS).await, 640);
}
