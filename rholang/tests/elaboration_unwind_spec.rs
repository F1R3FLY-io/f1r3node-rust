use std::collections::HashMap;
use std::panic::AssertUnwindSafe;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use futures::FutureExt;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par, SealOrigin};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::{RevStacks, WalletOwner};
use rholang::rust::interpreter::compiler::compiler::{elaboration_of, Compiler};
use rholang::rust::interpreter::compiler::normalizer::cost_accounting::elaborate;
use rholang::rust::interpreter::reduce::is_elaborated_deployment;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const ALICE: [u8; 65] = [4; 65];
const BOB: [u8; 65] = [9; 65];
const PANICS: [&str; 2] = [
    "contract q(@s, ...r) = { Nil }",
    "select { s <- @Nil => { Nil } }",
];

fn id(key: &[u8]) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }])
}

fn env(key: &[u8]) -> HashMap<String, Par> {
    HashMap::from([("rho:system:deployerId".to_string(), id(key))])
}

fn owner(key: &[u8]) -> WalletOwner {
    WalletOwner::from_public_key(&PublicKey::from_bytes(key)).unwrap()
}

fn origin(key: &[u8], envelope: u8) -> SealOrigin {
    SealOrigin {
        envelope: vec![envelope; 4],
        signers: vec![owner(key).canonical_bytes()],
        phlo_price: 5,
        phlo_limit: 50_000,
    }
}

fn deploy_data(key: &[u8], envelope: u8) -> DeployData {
    DeployData {
        timestamp: 1,
        deployer_id: PublicKey::from_bytes(key),
        deploy_id: vec![envelope; 4],
        cosigners: Vec::new(),
        phlo_price: 5,
        phlo_limit: 50_000,
    }
}

async fn sent(runtime: &RhoRuntimeImpl, channel: &str) -> usize {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .map(|d| d.a.pars.len())
        .sum()
}

#[derive(Debug, PartialEq)]
struct Run {
    errors: Vec<String>,
    sent: usize,
    cost: i64,
}

#[derive(Debug, PartialEq)]
struct Seen {
    left_set_for_alice: Option<bool>,
    a_plain_compile_carries_alices_deployment_seal: bool,
    a_plain_compile_has_sealed_terms: usize,
    plain_source_under_alices_deploy_data: Run,
    plain_source_under_bobs_deploy_data: Run,
    plain_source_under_empty_deploy_data: Run,
    bobs_deploy: Run,
}

async fn plain_run(runtime: &RhoRuntimeImpl, data: DeployData, channel: String, seed: u8) -> Run {
    runtime.set_deploy_data(data).await;
    runtime.reducer.take_elaboration();
    let result = runtime
        .evaluate(
            &format!(r#"@"{channel}"!(1)"#),
            Cost::create(i64::MAX, "plain".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .unwrap();
    Run {
        errors: result.errors.iter().map(|e| format!("{e:?}")).collect(),
        sent: sent(runtime, &channel).await,
        cost: result.cost.value,
    }
}

async fn see(runtime: &RhoRuntimeImpl, round: u8) -> Seen {
    let left_set_for_alice = elaborate::current().map(|elaboration| {
        elaboration.pass && elaboration.origin.signers == vec![owner(&ALICE).canonical_bytes()]
    });
    let plain = Compiler::source_to_adt(r#"@"plain"!(1)"#).unwrap();

    let under_alice = plain_run(
        runtime,
        deploy_data(&ALICE, 1),
        format!("under alice {round}"),
        100 + round,
    )
    .await;
    let under_bob = plain_run(
        runtime,
        deploy_data(&BOB, 2),
        format!("under bob {round}"),
        110 + round,
    )
    .await;
    let under_empty = plain_run(
        runtime,
        DeployData::empty(),
        format!("under empty {round}"),
        120 + round,
    )
    .await;

    let bob_channel = format!("bob {round}");
    runtime.set_deploy_data(deploy_data(&BOB, 50 + round)).await;
    let bob = runtime
        .evaluate(
            &format!(r#"@"{bob_channel}"!(1)"#),
            Cost::create(i64::MAX, "bob".to_string()),
            env(&BOB),
            Blake2b512Random::create_from_bytes(&[50 + round; 32]),
        )
        .await
        .unwrap();

    Seen {
        left_set_for_alice,
        a_plain_compile_carries_alices_deployment_seal: is_elaborated_deployment(
            &plain,
            &origin(&ALICE, 1),
        ),
        a_plain_compile_has_sealed_terms: plain.cost_signed_terms.len(),
        plain_source_under_alices_deploy_data: under_alice,
        plain_source_under_bobs_deploy_data: under_bob,
        plain_source_under_empty_deploy_data: under_empty,
        bobs_deploy: Run {
            errors: bob.errors.iter().map(|e| format!("{e:?}")).collect(),
            sent: sent(runtime, &bob_channel).await,
            cost: bob.cost.value,
        },
    }
}

#[test]
fn a_caught_panic_in_an_elaborated_compile_leaves_no_elaboration_on_the_thread() {
    let on_its_own_thread = std::thread::spawn(|| {
        let reactor = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        reactor.block_on(with_runtime("r17-unwind-", |runtime| async move {
            runtime.set_seal_records(true);
            let stacks = RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap());
            stacks.deposit(&owner(&ALICE), 1_000_000u64.into()).unwrap();
            stacks.deposit(&owner(&BOB), 1_000_000u64.into()).unwrap();

            let before = see(&runtime, 0).await;
            println!("\nR17 before the panic: {before:?}");
            assert_eq!(before.left_set_for_alice, None);
            assert_eq!(before.a_plain_compile_has_sealed_terms, 0);
            for run in [
                &before.plain_source_under_alices_deploy_data,
                &before.plain_source_under_bobs_deploy_data,
                &before.plain_source_under_empty_deploy_data,
                &before.bobs_deploy,
            ] {
                assert!(run.errors.is_empty(), "{run:?}");
                assert_eq!(run.sent, 1);
            }

            for (round, source) in PANICS.into_iter().enumerate() {
                runtime.set_deploy_data(deploy_data(&ALICE, 1)).await;
                let attempt = runtime.evaluate(
                    source,
                    Cost::create(i64::MAX, "r17".to_string()),
                    env(&ALICE),
                    Blake2b512Random::create_from_bytes(&[1; 32]),
                );
                let ended = AssertUnwindSafe(attempt).catch_unwind().await;
                assert!(ended.is_err(), "{source}: the compile step returned");

                let after = see(&runtime, round as u8 + 1).await;
                println!("\nR17 after {source:?}: {after:?}");
                assert_eq!(after, before, "{source}");
            }
        }));
    });
    on_its_own_thread.join().expect("the thread ends");
}

#[test]
fn a_panic_inside_within_restores_the_previous_elaboration() {
    let on_its_own_thread = std::thread::spawn(|| {
        let outer = elaboration_of(origin(&BOB, 2), id(&BOB), false);
        let inner = elaboration_of(origin(&ALICE, 1), id(&ALICE), true);
        assert!(elaborate::current().is_none());
        elaborate::within(Some(outer), || {
            let ended = std::panic::catch_unwind(AssertUnwindSafe(|| {
                elaborate::within(Some(inner), || panic!("inside"))
            }));
            assert!(ended.is_err());
            let restored = elaborate::current().expect("the outer elaboration");
            assert_eq!(restored.origin, origin(&BOB, 2));
            assert!(!restored.pass);
        });
        assert!(elaborate::current().is_none());
        let ended = std::panic::catch_unwind(AssertUnwindSafe(|| {
            elaborate::within(
                Some(elaboration_of(origin(&ALICE, 1), id(&ALICE), true)),
                || panic!("inside"),
            )
        }));
        assert!(ended.is_err());
        assert!(elaborate::current().is_none());
    });
    on_its_own_thread.join().expect("the thread ends");
}
