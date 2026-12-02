use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::region::named_owners;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use rholang::rust::interpreter::accounting::rev_stack::{RevStacks, WalletOwner};
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, RevStacks, WalletOwner};
use rholang::rust::interpreter::accounting::{
    funding_sig_compound, funding_sig_single, principal_ground_v61,
};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// replies are `BigInt`s. It was:
// use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString, RhoTuple2};
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoString, RhoTuple2};
use rholang::rust::interpreter::system_processes::{DeployAuthority, DeployData};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03). It
// was:
// use rholang::rust::interpreter::test_utils::resources::with_runtime;
use rholang::rust::interpreter::test_utils::resources::{with_runtime, with_v6_runtime};

const ALICE: [u8; 65] = [4; 65];
const CAROL: [u8; 65] = [9; 65];

fn deployer_env(key: &[u8]) -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

fn owner(key: &[u8]) -> WalletOwner {
    WalletOwner::from_public_key(&PublicKey::from_bytes(key)).unwrap()
}

fn named(source: &str) -> Vec<WalletOwner> {
    let term = Compiler::source_to_adt_with_normalizer_env(source, deployer_env(&ALICE)).unwrap();
    named_owners(&term)
}

async fn run_as(runtime: &RhoRuntimeImpl, key: &[u8], source: &str) -> Vec<InterpreterError> {
    run_with(runtime, key, &[], source).await
}

async fn run_with(
    runtime: &RhoRuntimeImpl,
    key: &[u8],
    cosigners: &[&[u8]],
    source: &str,
) -> Vec<InterpreterError> {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            authority: DeployAuthority::Legacy(PublicKey::from_bytes(key)),
            deploy_id: vec![1],
        })
        .await;
    install_signers(
        runtime,
        &std::iter::once(PublicKey::from_bytes(key))
            .chain(cosigners.iter().map(|c| PublicKey::from_bytes(c)))
            .collect::<Vec<PublicKey>>(),
    );
    let mut env = deployer_env(key);
    for (i, c) in cosigners.iter().enumerate() {
        let id = deployer_env(c).remove("rho:system:deployerId").unwrap();
        env.insert(format!("rho:system:cosignerId:{i}"), id);
    }
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "signed region spec".to_string()),
            env,
            Blake2b512Random::create_from_bytes(&[]),
        )
        .await
        .expect("evaluation runs")
        .errors
}

fn refused(errors: &[InterpreterError], reason: &str) -> bool {
    errors.iter().any(
        |error| matches!(error, InterpreterError::ReduceError(message) if message.contains(reason)),
    )
}

const OWN: &str = r#"new d(`rho:system:deployerId`) in { {% @"out"!(1) %}[d] }"#;

#[test]
fn the_gate_sees_the_deployer_as_the_only_name_of_an_own_signed_term() {
    assert_eq!(named(OWN), vec![owner(&ALICE)]);
    assert_eq!(
        named(r#"new d(`rho:system:deployerId`) in { for ({% @y <- @"c" %}[d]) { Nil } }"#),
        vec![owner(&ALICE)]
    );
    assert_eq!(named(r#"new x in { x!(1) }"#), vec![]);
    let nested = r#"new d(`rho:system:deployerId`), s in {
        for (kind <<- @"pub") { {% {% s :: () %}[kind] %}[d] }
    }"#;
    assert_eq!(named(nested), vec![owner(&ALICE)]);
    let received = r#"new s in {
        for (a <<- @"aid") { for (kind <<- @"pub") { {% {% s :: () %}[kind] %}[a] } }
    }"#;
    assert_eq!(named(received), vec![]);
    let minted = r#"new k, d(`rho:system:deployerId`) in { {% d :: () %}[k] }"#;
    assert_eq!(named(minted), vec![]);
}

#[test]
fn the_gate_sees_a_foreign_owner_for_any_other_signature() {
    for source in [
        r#"new s in { {% Nil %}[s] }"#,
        r#"{% Nil %}[bob]"#,
        r#"{% Nil %}[# { 1 }]"#,
        r#"new d(`rho:system:deployerId`), s in { {% Nil %}[d (*) s] }"#,
        r#"for (d <- @"k") { {% Nil %}[d] }"#,
        r#"new d(`rho:system:deployerId`) in { [{% Nil %}[d], {% Nil %}[e]] }"#,
    ] {
        let names = named(source);
        assert!(!names.is_empty(), "{source}");
        assert!(names.iter().any(|n| *n != owner(&ALICE)), "{source}");
    }
}

#[tokio::test]
async fn a_signed_term_of_the_deployer_runs_its_body() {
    with_runtime("signed-region-", |runtime| async move {
        assert!(run_as(&runtime, &ALICE, OWN).await.is_empty());
        let probe = r#"for (@1 <- @"out") { {% Nil %}[bob] }"#;
        let errors = run_as(&runtime, &ALICE, probe).await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");
    })
    .await;
}

#[tokio::test]
async fn a_signed_term_of_another_signature_is_refused() {
    with_runtime("signed-region-", |runtime| async move {
        let errors = run_as(&runtime, &ALICE, r#"new s in { {% Nil %}[s] }"#).await;
        assert!(errors.is_empty(), "{errors:?}");
        let errors = run_as(&runtime, &ALICE, r#"{% Nil %}[bob]"#).await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");
    })
    .await;
}

#[tokio::test]
async fn a_signed_bind_must_name_the_deployer() {
    with_runtime("signed-region-", |runtime| async move {
        let own = r#"new d(`rho:system:deployerId`) in { for ({% @y <- @"c" %}[d]) { Nil } }"#;
        assert!(run_as(&runtime, &ALICE, own).await.is_empty());
        let slot = r#"new s in { for ({% @y <- @"c" %}[s]) { Nil } }"#;
        assert!(run_as(&runtime, &ALICE, slot).await.is_empty());
        let foreign = r#"for ({% @y <- @"c" %}[bob]) { Nil }"#;
        let errors = run_as(&runtime, &ALICE, foreign).await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");
    })
    .await;
}

#[tokio::test]
async fn a_stored_signed_term_runs_only_for_its_signer() {
    with_runtime("signed-region-", |runtime| async move {
        let store = r#"new d(`rho:system:deployerId`) in { @"held"!({% Nil %}[d]) }"#;
        assert!(run_as(&runtime, &ALICE, store).await.is_empty());
        let errors = run_as(&runtime, &CAROL, r#"for (@p <- @"held") { p }"#).await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");

        assert!(run_as(&runtime, &ALICE, store).await.is_empty());
        let errors = run_as(&runtime, &ALICE, r#"for (@p <- @"held") { p }"#).await;
        assert!(errors.is_empty(), "{errors:?}");
    })
    .await;
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
}

async fn take(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|d| d.a.pars)
        .collect()
}

#[tokio::test]
async fn each_stack_cell_moves_one_unit_from_the_writer_to_the_wallet_at_its_signature() {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
    // a protocol-6 runtime registers `rho:rev:wallet`. It was:
    // with_runtime("signed-region-", |runtime| async move {
    with_v6_runtime("signed-region-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 1_000).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(1_000))
            .unwrap();
        let source = r#"new w(`rho:rev:wallet`), slot in {
            slot :: slot :: slot :: () | w!("balance", *slot, "slot")
        }"#;
        let errors = run_as(&runtime, &ALICE, source).await;
        assert!(errors.is_empty(), "{errors:?}");
        let reply = take(&runtime, "slot").await;
        let (ok, balance) = RhoTuple2::unapply(&reply[0]).unwrap();
        assert_eq!(RhoBoolean::unapply(&ok), Some(true));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the reply is a `BigInt`. It was:
        // assert_eq!(RhoNumber::unapply(&balance), Some(3));
        assert_eq!(RhoBigInt::unapply(&balance), Some(BigInt::from(3)));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&ALICE)).unwrap(), 997);
        assert_eq!(
            stacks(&runtime).balance(&owner(&ALICE)).unwrap(),
            RevAmount::from_u64(997)
        );
    })
    .await;
}

#[tokio::test]
async fn a_stack_to_the_writers_own_signature_conserves_the_writers_balance() {
    with_runtime("signed-region-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 10).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(10))
            .unwrap();
        let source = r#"new d(`rho:system:deployerId`) in { d :: d :: () }"#;
        assert!(run_as(&runtime, &ALICE, source).await.is_empty());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&ALICE)).unwrap(), 10);
        assert_eq!(
            stacks(&runtime).balance(&owner(&ALICE)).unwrap(),
            RevAmount::from_u64(10)
        );
    })
    .await;
}

#[tokio::test]
async fn a_stack_the_writer_cannot_pay_moves_nothing() {
    with_runtime("signed-region-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 1).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(1))
            .unwrap();
        let errors = run_as(&runtime, &ALICE, "new s, t in { s :: t :: () }").await;
        assert!(refused(&errors, "cannot be paid"), "{errors:?}");
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&ALICE)).unwrap(), 1);
        assert_eq!(
            stacks(&runtime).balance(&owner(&ALICE)).unwrap(),
            RevAmount::from_u64(1)
        );
        let errors = run_as(&runtime, &ALICE, "{% Nil %}[bob] | bob :: ()").await;
        assert!(!errors.is_empty());
    })
    .await;
}

const JOINT: &str = r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {
    {% @"joint"!(1) %}[d (*) c]
}"#;

#[tokio::test]
async fn a_compound_of_signers_runs_and_a_compound_with_a_non_signer_is_refused() {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
    // a protocol-6 runtime registers `rho:rev:wallet`. It was:
    // with_runtime("signed-region-", |runtime| async move {
    with_v6_runtime("signed-region-", |runtime| async move {
        assert!(run_with(&runtime, &ALICE, &[&CAROL], JOINT)
            .await
            .is_empty());
        let errors = run_with(
            &runtime,
            &ALICE,
            &[&CAROL],
            r#"new d(`rho:system:deployerId`) in { {% Nil %}[d (*) bob] }"#,
        )
        .await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");
        let stored = r#"new c(`rho:system:cosignerId:0`) in { @"held"!({% Nil %}[c]) }"#;
        assert!(run_with(&runtime, &ALICE, &[&CAROL], stored)
            .await
            .is_empty());
        let errors = run_as(&runtime, &ALICE, r#"for (@p <- @"held") { p }"#).await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");
    })
    .await;
}

async fn kind_balance(runtime: &RhoRuntimeImpl, key: &[u8], owner: &str) -> i64 {
    let query = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{
             for (@kind <<- @"pub") {{ w!("kindBalance", (kind, {owner}), "kbal") }}
           }}"#
    );
    assert!(run_as(runtime, key, &query).await.is_empty());
    let reply = take(runtime, "kbal").await;
    let (ok, value) = RhoTuple2::unapply(&reply[0]).unwrap();
    assert_eq!(RhoBoolean::unapply(&ok), Some(true));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the reply is a `BigInt`. It was:
    // RhoNumber::unapply(&value).unwrap()
    i64::try_from(&RhoBigInt::unapply(&value).expect("a BigInt balance"))
        .expect("a kind balance of this test fits i64")
}

#[tokio::test]
async fn an_issuer_mints_a_kind_and_holders_move_it_without_touching_rev() {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
    // a protocol-6 runtime registers `rho:rev:wallet`. It was:
    // with_runtime("signed-region-", |runtime| async move {
    with_v6_runtime("signed-region-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 1_000).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(1_000))
            .unwrap();
        let mint = r#"new k, d(`rho:system:deployerId`) in {
            {% d :: d :: d :: () %}[k] | @"pub"!(bundle0{*k})
        }"#;
        assert!(run_as(&runtime, &ALICE, mint).await.is_empty());
        assert_eq!(kind_balance(&runtime, &ALICE, "*d").await, 3);

        let pay = r#"new d(`rho:system:deployerId`) in {
            for (kind <<- @"pub") { {% @"carol-slot" :: () %}[kind] }
        }"#;
        let errors = run_as(&runtime, &ALICE, pay).await;
        assert!(!errors.is_empty(), "a public channel names no wallet");

        let give = r#"new d(`rho:system:deployerId`), ack in {
            for (kind <<- @"pub") { {% d :: () %}[kind] }
        }"#;
        let errors = run_as(&runtime, &ALICE, give).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(kind_balance(&runtime, &ALICE, "*d").await, 3);

        let to_slot = r#"new slot in {
            for (kind <<- @"pub") { {% slot :: slot :: () %}[kind] } | @"slot"!(*slot)
        }"#;
        let errors = run_as(&runtime, &ALICE, to_slot).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(kind_balance(&runtime, &ALICE, "*d").await, 1);
        let query = r#"new w(`rho:rev:wallet`) in {
            for (@kind <<- @"pub") { for (@s <<- @"slot") { w!("kindBalance", (kind, s), "sbal") } }
        }"#;
        assert!(run_as(&runtime, &ALICE, query).await.is_empty());
        let reply = take(&runtime, "sbal").await;
        let (_, value) = RhoTuple2::unapply(&reply[0]).unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the reply is a `BigInt`. It was:
        // assert_eq!(RhoNumber::unapply(&value), Some(2));
        assert_eq!(RhoBigInt::unapply(&value), Some(BigInt::from(2)));

        let errors = run_as(&runtime, &CAROL, give).await;
        assert!(refused(&errors, "of a kind cannot be paid"), "{errors:?}");
        assert_eq!(kind_balance(&runtime, &CAROL, "*d").await, 0);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&ALICE)).unwrap(), 1_000);
        assert_eq!(
            stacks(&runtime).balance(&owner(&ALICE)).unwrap(),
            RevAmount::from_u64(1_000)
        );
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&CAROL)).unwrap(), 0);
        assert_eq!(
            stacks(&runtime).balance(&owner(&CAROL)).unwrap(),
            RevAmount::from_u64(0)
        );
    })
    .await;
}

#[tokio::test]
async fn tokens_of_a_kind_never_pay_where_rev_is_required() {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
    // a protocol-6 runtime registers `rho:rev:wallet`. It was:
    // with_runtime("signed-region-", |runtime| async move {
    with_v6_runtime("signed-region-", |runtime| async move {
        let mint =
            r#"new k, d(`rho:system:deployerId`) in { {% d :: d :: d :: d :: d :: () %}[k] }"#;
        assert!(run_as(&runtime, &CAROL, mint).await.is_empty());
        let pay_rev = r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`), slot in {
            w!("transfer", (*d, *slot, 5), "rev")
        }"#;
        assert!(run_as(&runtime, &CAROL, pay_rev).await.is_empty());
        let reply = take(&runtime, "rev").await;
        let (ok, _) = RhoTuple2::unapply(&reply[0]).unwrap();
        assert_eq!(RhoBoolean::unapply(&ok), Some(false));
        let errors = run_as(
            &runtime,
            &CAROL,
            "new d(`rho:system:deployerId`), s in { s :: () }",
        )
        .await;
        assert!(refused(&errors, "cannot be paid"), "{errors:?}");
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&CAROL)).unwrap(), 0);
        assert_eq!(
            stacks(&runtime).balance(&owner(&CAROL)).unwrap(),
            RevAmount::from_u64(0)
        );
    })
    .await;
}

#[tokio::test]
async fn no_term_can_mint_rev() {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
    // a protocol-6 runtime registers `rho:rev:wallet`. It was:
    // with_runtime("signed-region-", |runtime| async move {
    with_v6_runtime("signed-region-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 10).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(10))
            .unwrap();
        for source in [
            r#"new k, d(`rho:system:deployerId`) in { {% d :: d :: () %}[k] }"#,
            r#"new k, d(`rho:system:deployerId`) in { {% d :: () %}[bundle0{*k}] }"#,
            r#"new k(`rho:rev:wallet`), d(`rho:system:deployerId`) in { {% d :: () %}[k] }"#,
            r#"new k(`rho:registry:lookup`), d(`rho:system:deployerId`) in { {% d :: () %}[k] }"#,
            r#"new d(`rho:system:deployerId`) in { {% d :: d :: () %}[d] }"#,
            r#"new d(`rho:system:deployerId`) in { {% d :: () %}[Nil] }"#,
        ] {
            let _ = run_as(&runtime, &ALICE, source).await;
            let _ = run_as(&runtime, &CAROL, source).await;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
            // assert_eq!(stacks(&runtime).balance(&owner(&ALICE)).unwrap(), 10);
            assert_eq!(
                stacks(&runtime).balance(&owner(&ALICE)).unwrap(),
                RevAmount::from_u64(10)
            );
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
            // assert_eq!(stacks(&runtime).balance(&owner(&CAROL)).unwrap(), 0);
            assert_eq!(
                stacks(&runtime).balance(&owner(&CAROL)).unwrap(),
                RevAmount::from_u64(0)
            );
        }
    })
    .await;
}

// Changed by the ca-canary merge of 2026-11-25 (ruling 3): the signers of a
// deployment come from its v6.1 funding signature, as `funding_sig` builds it
// for an envelope-bound deploy, not from a cosigner list in `DeployData`.
fn install_signers(runtime: &RhoRuntimeImpl, signers: &[PublicKey]) {
    let grounds: Vec<Vec<u8>> = signers
        .iter()
        .map(|signer| principal_ground_v61(&signer.bytes))
        .collect();
    let grounds: Vec<&[u8]> = grounds.iter().map(Vec::as_slice).collect();
    let funding = match grounds.as_slice() {
        [single] => funding_sig_single(single),
        _ => funding_sig_compound(&grounds),
    };
    runtime.cost.set_deploy_signature_funded(&[1], funding);
}
