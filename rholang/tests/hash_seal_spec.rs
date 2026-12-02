use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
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
use rholang::rust::interpreter::rho_type::{RhoNumber, RhoString};
use rholang::rust::interpreter::system_processes::{DeployAuthority, DeployData};
use rholang::rust::interpreter::test_utils::resources::with_runtime;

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

async fn run_as(runtime: &RhoRuntimeImpl, key: &[u8], source: &str) -> Vec<InterpreterError> {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            authority: DeployAuthority::Legacy(PublicKey::from_bytes(key)),
            deploy_id: vec![1],
        })
        .await;
    install_signers(runtime, &[PublicKey::from_bytes(key)]);
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "hash seal spec".to_string()),
            deployer_env(key),
            Blake2b512Random::create_from_bytes(&[]),
        )
        .await
        .expect("evaluation runs")
        .errors
}

// Changed by the ca-canary merge of 2026-11-25 (DR-128): the branch raises a
// URN refusal in `eval_new` as the user-class `TermStructureError`, so a
// refusal is either variant.
fn refused(errors: &[InterpreterError], reason: &str) -> bool {
    errors.iter().any(|error| {
        matches!(
            error,
            InterpreterError::ReduceError(message) | InterpreterError::TermStructureError(message)
                if message.contains(reason)
        )
    })
}

async fn sent(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|d| d.a.pars)
        .collect()
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
}

#[tokio::test]
async fn a_term_sealed_with_its_own_hash_runs_without_a_signer() {
    with_runtime("hash-seal-", |runtime| async move {
        let source = r#"{% @"out"!(1) %}[# { @"out"!(1) }]"#;
        let errors = run_as(&runtime, &ALICE, source).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(sent(&runtime, "out").await, vec![RhoNumber::create_par(1)]);
    })
    .await;
}

#[tokio::test]
async fn a_hash_seal_on_any_other_body_is_refused() {
    with_runtime("hash-seal-", |runtime| async move {
        let errors = run_as(&runtime, &ALICE, r#"{% Nil %}[# { @"out"!(1) }]"#).await;
        assert!(refused(&errors, "only when its body is P"), "{errors:?}");
        let errors = run_as(&runtime, &ALICE, r#"{% @"out"!(2) %}[# { @"out"!(1) }]"#).await;
        assert!(refused(&errors, "only when its body is P"), "{errors:?}");
        assert!(sent(&runtime, "out").await.is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_hash_seal_on_a_bind_is_refused() {
    with_runtime("hash-seal-", |runtime| async move {
        let source = r#"for ({% @y <- @"c" %}[# { Nil }]) { Nil }"#;
        let errors = run_as(&runtime, &ALICE, source).await;
        assert!(refused(&errors, "only when its body is P"), "{errors:?}");
    })
    .await;
}

#[tokio::test]
async fn a_compound_with_a_hash_seal_needs_the_other_components_signers() {
    with_runtime("hash-seal-", |runtime| async move {
        let own = r#"new d(`rho:system:deployerId`) in {
            {% @"joint"!(1) %}[d (*) # { @"joint"!(1) }]
        }"#;
        assert!(run_as(&runtime, &ALICE, own).await.is_empty());
        assert_eq!(sent(&runtime, "joint").await, vec![RhoNumber::create_par(
            1
        )]);
        let foreign = r#"{% @"joint"!(2) %}[bob (*) # { @"joint"!(2) }]"#;
        let errors = run_as(&runtime, &ALICE, foreign).await;
        assert!(refused(&errors, "deployment's signers"), "{errors:?}");
    })
    .await;
}

#[tokio::test]
async fn a_stored_hash_sealed_term_runs_for_any_deployment_that_fires_it() {
    with_runtime("hash-seal-", |runtime| async move {
        let store = r#"@"held"!({% @"ran"!(1) %}[# { @"ran"!(1) }])"#;
        assert!(run_as(&runtime, &ALICE, store).await.is_empty());
        let errors = run_as(&runtime, &CAROL, r#"for (@p <- @"held") { p }"#).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(sent(&runtime, "ran").await, vec![RhoNumber::create_par(1)]);
    })
    .await;
}

#[tokio::test]
async fn a_stack_cell_naming_a_hash_deposits_into_that_process_wallet() {
    with_runtime("hash-seal-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 100).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(100))
            .unwrap();
        let errors = run_as(
            &runtime,
            &ALICE,
            r#"# { @"c"!(1) } :: # { @"c"!(1) } :: ()"#,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        let process = Compiler::source_to_adt(r#"@"c"!(1)"#).unwrap();
        assert_eq!(
            stacks(&runtime).balance(&process_owner(&process)).unwrap(),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
            // 2
            RevAmount::from_u64(2)
        );
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&owner(&ALICE)).unwrap(), 98);
        assert_eq!(
            stacks(&runtime).balance(&owner(&ALICE)).unwrap(),
            RevAmount::from_u64(98)
        );
    })
    .await;
}

#[tokio::test]
async fn each_instance_of_a_hash_sealed_template_has_its_own_wallet() {
    with_runtime("hash-seal-", |runtime| async move {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // stacks(&runtime).deposit(&owner(&ALICE), 100).unwrap();
        stacks(&runtime)
            .deposit(&owner(&ALICE), RevAmount::from_u64(100))
            .unwrap();
        let template = r#"for (@x <= @"in") { {% @"out"!(x) %}[# { @"out"!(x) }] } |
                          @"in"!(1) | @"in"!(2)"#;
        let errors = run_as(&runtime, &ALICE, template).await;
        assert!(errors.is_empty(), "{errors:?}");
        let mut out = sent(&runtime, "out").await;
        out.sort_by_key(RhoNumber::unapply);
        assert_eq!(out, vec![
            RhoNumber::create_par(1),
            RhoNumber::create_par(2)
        ]);
        let errors = run_as(&runtime, &ALICE, r#"# { @"out"!(1) } :: ()"#).await;
        assert!(errors.is_empty(), "{errors:?}");
        let one = process_owner(&Compiler::source_to_adt(r#"@"out"!(1)"#).unwrap());
        let two = process_owner(&Compiler::source_to_adt(r#"@"out"!(2)"#).unwrap());
        assert_ne!(one, two);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&one).unwrap(), 1);
        assert_eq!(
            stacks(&runtime).balance(&one).unwrap(),
            RevAmount::from_u64(1)
        );
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // assert_eq!(stacks(&runtime).balance(&two).unwrap(), 0);
        assert_eq!(
            stacks(&runtime).balance(&two).unwrap(),
            RevAmount::from_u64(0)
        );
    })
    .await;
}

#[tokio::test]
async fn a_hash_seal_is_checked_on_the_substituted_process() {
    with_runtime("hash-seal-", |runtime| async move {
        let same = r#"for (@x <- @"a") { {% @"y"!(1) %}[# { @"y"!(x) }] } | @"a"!(1)"#;
        let errors = run_as(&runtime, &ALICE, same).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(sent(&runtime, "y").await, vec![RhoNumber::create_par(1)]);
        let other = r#"for (@x <- @"b") { {% @"z"!(1) %}[# { @"z"!(x) }] } | @"b"!(2)"#;
        let errors = run_as(&runtime, &ALICE, other).await;
        assert!(refused(&errors, "only when its body is P"), "{errors:?}");
        assert!(sent(&runtime, "z").await.is_empty());
    })
    .await;
}

#[tokio::test]
async fn a_hash_sealed_region_may_not_read_the_running_deployment() {
    use rholang::rust::interpreter::accounting::rev_stack::process::self_sealed_envelope;
    with_runtime("hash-seal-", |runtime| async move {
        // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented
        // switch `set_seal_records(true)`, Greg's seal-record mode, which is not adopted. Restore:
        // sed -n '238,241p' ~/.claude/plans/ca-merge-d4-pre-apply/rholang__tests__hash_seal_spec.rs
        let block = r#"{% new b(`rho:block:data`) in { b!("blk") } %}
                       [# { new b(`rho:block:data`) in { b!("blk") } }]"#;
        let errors = run_as(&runtime, &ALICE, block).await;
        assert!(refused(&errors, "answers from the running deployment"), "{errors:?}");

        let built = r#"{% new lookup(`rho:internal:registry_lookup`), ret in {
                            lookup!("rho:deploy:" ++ "data", *ret) |
                            for (d <- ret) { @"got"!(true) }
                          } %}
                       [# { new lookup(`rho:internal:registry_lookup`), ret in {
                            lookup!("rho:deploy:" ++ "data", *ret) |
                            for (d <- ret) { @"got"!(true) }
                          } }]"#;
        let errors = run_as(&runtime, &ALICE, built).await;
        assert!(refused(&errors, "answers from the running deployment"), "{errors:?}");
        assert!(sent(&runtime, "got").await.is_empty());

        let outside = r#"new lookup(`rho:internal:registry_lookup`), fresh, ret in {
                           lookup!("rho:deploy:" ++ "data", *ret) | for (d <- ret) { @"plain"!(true) }
                         }"#;
        assert!(run_as(&runtime, &ALICE, outside).await.is_empty());
        assert_eq!(sent(&runtime, "plain").await.len(), 1);

        let author = r#"@"held"!({% new d(`rho:system:deployerId`) in { @"who"!(*d) } %}
                                [# { new d(`rho:system:deployerId`) in { @"who"!(*d) } }])"#;
        assert!(run_as(&runtime, &ALICE, author).await.is_empty());
        let errors = run_as(&runtime, &CAROL, r#"for (@p <- @"held") { p }"#).await;
        assert!(errors.is_empty(), "{errors:?}");
        let who = sent(&runtime, "who").await;
        assert_eq!(who.len(), 1);
        assert_eq!(who[0], deployer_env(&ALICE)["rho:system:deployerId"]);

        let own = r#"{% new d(`rho:system:deployerId`) in { @"who"!(*d) } %}
                     [# { new d(`rho:system:deployerId`) in { @"who"!(*d) } }]"#;
        let term = Compiler::source_to_adt_with_normalizer_env(own, deployer_env(&ALICE)).unwrap();
        assert!(self_sealed_envelope(&term).is_some());
    })
    .await;
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented helper
// `with_seal_records` and its two tests, which needed Greg's seal-record mode (not adopted);
// without it they equal `a_hash_seal_is_checked_on_the_substituted_process` and
// `each_instance_of_a_hash_sealed_template_has_its_own_wallet`. Restore:
// sed -n '282,333p' ~/.claude/plans/ca-merge-d4-pre-apply/rholang__tests__hash_seal_spec.rs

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
