use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployId, GUnforgeable, Par};
use models::rust::normalizer_env::with_deployer_id;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::costs::Cost;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use rholang::rust::interpreter::accounting::rev_stack::{native, RevStacks, WalletOwner};
use rholang::rust::interpreter::accounting::rev_stack::{
    native, RevAmount, RevStacks, WalletOwner,
};
use rholang::rust::interpreter::accounting::{
    funding_sig_compound, funding_sig_single, principal_ground_v61,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// replies are `BigInt`s. It was:
// use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString, RhoTuple2};
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoString, RhoTuple2};
use rholang::rust::interpreter::system_processes::{DeployAuthority, DeployData};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03). It
// was:
// use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rholang::rust::interpreter::test_utils::resources::create_v6_runtimes;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

fn phlo() -> Cost { Cost::create(i64::MAX, "rev wallet spec".to_string()) }

fn rand() -> Blake2b512Random { Blake2b512Random::create_from_bytes(&[]) }

struct Key {
    pk: PublicKey,
    owner: WalletOwner,
    address: String,
}

fn key() -> Key {
    let (_, pk) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    Key { pk, owner, address }
}

async fn runtimes() -> (RhoRuntimeImpl, RhoRuntimeImpl) {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
    // a protocol-6 runtime registers `rho:rev:wallet`. It was:
    // let (runtime, replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let (runtime, replay, _) = create_v6_runtimes(store, false).await;
    (runtime, replay)
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
}

async fn sign_as(runtime: &RhoRuntimeImpl, signer: &Key) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            authority: DeployAuthority::Legacy(signer.pk.clone()),
            deploy_id: vec![1],
        })
        .await;
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::cloned_ref_to_slice_refs):
    // the signer slice borrows the key. It was:
    // install_signers(runtime, &[signer.pk.clone()]);
    install_signers(runtime, std::slice::from_ref(&signer.pk));
}

async fn eval_as(runtime: &RhoRuntimeImpl, signer: &Key, term: &str) -> Vec<String> {
    sign_as(runtime, signer).await;
    let result = runtime
        .evaluate(term, phlo(), with_deployer_id(&signer.pk), rand())
        .await
        .unwrap();
    result.errors.iter().map(|e| e.to_string()).collect()
}

async fn take(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|d| d.a.pars)
        .collect()
}

fn either(par: &Par) -> (bool, Par) {
    let (flag, value) = RhoTuple2::unapply(par).expect("an (ok, value) pair");
    (RhoBoolean::unapply(&flag).expect("a boolean"), value)
}

fn transfer_term(to: &str, amount: i64) -> String {
    format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
             w!("transfer", (*deployerId, "{to}", {amount}), "out")
           }}"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transfer_moves_rev_from_the_deployer_to_the_payee() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();

    let errors = eval_as(&runtime, &alice, &transfer_term(&bob.address, 300)).await;
    assert!(errors.is_empty(), "{errors:?}");

    let out = take(&runtime, "out").await;
    assert_eq!(out.len(), 1);
    assert_eq!(either(&out[0]), (true, Par::default()));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 700);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(700)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 300);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(300)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn balance_reads_the_wallet_by_address() {
    let (runtime, _) = runtimes().await;
    let alice = key();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 40).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(40))
        .unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 2).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(2))
        .unwrap();

    let term = format!(
        r#"new w(`rho:rev:wallet`) in {{ w!("balance", "{}", "out") }}"#,
        alice.address
    );
    assert!(eval_as(&runtime, &alice, &term).await.is_empty());
    let out = take(&runtime, "out").await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(either(&out[0]), (true, RhoNumber::create_par(42)));
    assert_eq!(
        either(&out[0]),
        (true, RhoBigInt::create_par(&BigInt::from(42u64)))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_overdraft_is_refused_and_changes_nothing() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 100).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(100))
        .unwrap();

    assert!(eval_as(&runtime, &alice, &transfer_term(&bob.address, 101))
        .await
        .is_empty());
    let out = take(&runtime, "out").await;
    assert_eq!(
        either(&out[0]),
        (
            false,
            RhoString::create_par("Insufficient funds".to_string())
        )
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 100);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(100)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 0);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(0)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_deployer_id_can_pay() {
    let (runtime, _) = runtimes().await;
    let (alice, mallory) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 100).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(100))
        .unwrap();

    let term = format!(
        r#"new w(`rho:rev:wallet`) in {{ w!("transfer", ("{}", "{}", 50), "out") }}"#,
        alice.address, mallory.address
    );
    assert!(eval_as(&runtime, &mallory, &term).await.is_empty());
    let (ok, _) = either(&take(&runtime, "out").await[0]);
    assert!(!ok);

    assert!(
        eval_as(&runtime, &mallory, &transfer_term(&mallory.address, 50))
            .await
            .is_empty()
    );
    let (ok, _) = either(&take(&runtime, "out").await[0]);
    assert!(!ok, "mallory's own wallet is empty");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 100);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(100)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_amounts_are_refused() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 100).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(100))
        .unwrap();
    for amount in [0, -5] {
        assert!(
            eval_as(&runtime, &alice, &transfer_term(&bob.address, amount))
                .await
                .is_empty()
        );
        let out = take(&runtime, "out").await;
        let (ok, _) = either(out.last().unwrap());
        assert!(!ok, "amount {amount} was accepted");
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 100);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(100)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn find_returns_a_handle_that_cannot_read_or_write_the_wallet() {
    let (runtime, _) = runtimes().await;
    let alice = key();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 100).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(100))
        .unwrap();

    let find = format!(
        r#"new w(`rho:rev:wallet`) in {{ w!("find", "{}", "out") }}"#,
        alice.address
    );
    assert!(eval_as(&runtime, &alice, &find).await.is_empty());
    let (ok, handle) = either(&take(&runtime, "out").await[0]);
    assert!(ok);
    assert_eq!(handle.bundles.len(), 1);
    assert!(!handle.bundles[0].read_flag && !handle.bundles[0].write_flag);

    let steal = r#"for (@(_, h) <- @"out") { for (@cell <- h) { @"stolen"!(cell) } }"#;
    let mint = r#"for (@(_, h) <- @"out") { @h!(("rev", 1000000)) }"#;
    for term in [steal, mint] {
        let errors = eval_as(&runtime, &alice, term).await;
        assert!(!errors.is_empty(), "{term} was not refused");
        assert!(
            eval_as(&runtime, &alice, &find).await.is_empty(),
            "re-publish the handle"
        );
    }
    assert!(take(&runtime, "stolen").await.is_empty());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 100);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(100)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn play_and_replay_reach_the_same_state() {
    let (mut runtime, mut replay) = runtimes().await;
    let (alice, bob, carol) = (key(), key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&bob.owner, 500).unwrap();
    stacks(&runtime)
        .deposit(&bob.owner, RevAmount::from_u64(500))
        .unwrap();
    let start = runtime.create_checkpoint().await.root;

    let term = format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
             w!("transfer", (*deployerId, "{bob}", 10), "out") |
             w!("transfer", (*deployerId, "{carol}", 20), "out") |
             w!("transfer", (*deployerId, "{bob}", 30), "out")
           }}"#,
        bob = bob.address,
        carol = carol.address
    );
    assert!(eval_as(&runtime, &alice, &term).await.is_empty());
    let played = runtime.create_checkpoint().await;

    replay.reset(&start).await.unwrap();
    replay.rig(played.log.clone()).await.unwrap();
    let errors = eval_as(&replay, &alice, &term).await;
    assert!(errors.is_empty(), "{errors:?}");
    replay.check_replay_data().await.unwrap();
    let replayed = replay.create_checkpoint().await;

    assert_eq!(played.root, replayed.root);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 940);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(940)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 540);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(540)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&carol.owner).unwrap(), 20);
    assert_eq!(
        stacks(&runtime).balance(&carol.owner).unwrap(),
        RevAmount::from_u64(20)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&replay).balance(&carol.owner).unwrap(), 20);
    assert_eq!(
        stacks(&replay).balance(&carol.owner).unwrap(),
        RevAmount::from_u64(20)
    );
}

fn deploy_id(sig: &[u8]) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId { sig: sig.to_vec() })),
    }])
}

async fn eval_deploy(runtime: &RhoRuntimeImpl, signer: &Key, sig: &[u8], term: &str) {
    sign_as(runtime, signer).await;
    let mut env = with_deployer_id(&signer.pk);
    env.insert("rho:system:deployId".to_string(), deploy_id(sig));
    let result = runtime.evaluate(term, phlo(), env, rand()).await.unwrap();
    assert!(result.errors.is_empty(), "{:?}", result.errors);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cli_transfer_term_pays_and_reports_on_the_deploy_id() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // let term = native::transfer_term(&bob.address, 125).unwrap();
    let term = native::transfer_term(&bob.address, RevAmount::from_u64(125)).unwrap();
    eval_deploy(&runtime, &alice, b"sig-1", &term).await;

    let reported = runtime.get_data(&deploy_id(b"sig-1")).await;
    assert_eq!(reported.len(), 1);
    assert_eq!(either(&reported[0].a.pars[0]), (true, Par::default()));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 875);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(875)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 125);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(125)
    );

    let query = native::balance_term(&bob.address).unwrap();
    eval_as(&runtime, &alice, &query.replace("*return", "\"bal\"")).await;
    let result = take(&runtime, "bal").await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(native::parse_balance(&result[0]), Ok(125));
    assert_eq!(
        native::parse_balance(&result[0]),
        Ok(RevAmount::from_u64(125))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_vault_demo_scripts_run_on_the_native_path() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();

    let transfer =
        include_str!("../examples/vault_demo/3.transfer_funds.rho").replace("%TO", &bob.address);
    assert!(eval_as(&runtime, &alice, &transfer).await.is_empty());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 100);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(100)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 900);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(900)
    );

    let check = include_str!("../examples/vault_demo/2.check_balance.rho")
        .replace("%VAULT_ADDR", &bob.address);
    assert!(eval_as(&runtime, &bob, &check).await.is_empty());

    let bad = include_str!("../examples/vault_demo/3.transfer_funds.rho").replace("%TO", "lala");
    assert!(eval_as(&runtime, &alice, &bad).await.is_empty());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 900);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(900)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_deployer_id_cannot_pay_for_another_deployer() {
    let (runtime, _) = runtimes().await;
    let (alice, mallory) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 100).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(100))
        .unwrap();
    let leak = r#"new deployerId(`rho:system:deployerId`) in { @"leak"!(*deployerId) }"#;
    assert!(eval_as(&runtime, &alice, leak).await.is_empty());
    let steal = format!(
        r#"new w(`rho:rev:wallet`) in {{
             for (@id <- @"leak") {{ w!("transfer", (id, "{}", 60), "out") }}
           }}"#,
        mallory.address
    );
    assert!(eval_as(&runtime, &mallory, &steal).await.is_empty());
    let (ok, _) = either(&take(&runtime, "out").await[0]);
    assert!(!ok);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 100);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(100)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&mallory.owner).unwrap(), 0);
    assert_eq!(
        stacks(&runtime).balance(&mallory.owner).unwrap(),
        RevAmount::from_u64(0)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_joint_wallet_is_read_and_funded_through_a_tuple_of_owners() {
    let (runtime, _) = runtimes().await;
    let (alice, carol) = (key(), key());
    let pair = WalletOwner::compound(vec![carol.owner.clone(), alice.owner.clone()]).unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();
    let fund = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{
             w!("transfer", (*d, ("{}", "{}"), 300), "out") |
             w!("balance", ("{}", "{}"), "bal")
           }}"#,
        alice.address, carol.address, carol.address, alice.address
    );
    assert!(eval_as(&runtime, &alice, &fund).await.is_empty());
    let (ok, _) = either(&take(&runtime, "out").await[0]);
    assert!(ok);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&pair).unwrap(), 300);
    assert_eq!(
        stacks(&runtime).balance(&pair).unwrap(),
        RevAmount::from_u64(300)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 700);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(700)
    );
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

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
// only a protocol-6 runtime registers `rho:rev:wallet`, in play and in replay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rho_rev_wallet_is_absent_on_a_runtime_that_is_not_protocol_6() {
    use rholang::rust::interpreter::test_utils::resources::create_runtimes;
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm
        .r_space_stores()
        .await
        .expect("an in-memory store manager makes the space stores");
    let (legacy, legacy_replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    for runtime in [&legacy, &legacy_replay] {
        assert!(!runtime.reducer.urn_map.contains_key(native::REV_WALLET_URN));
    }
    let alice = key();
    let term = format!(
        r#"new w(`rho:rev:wallet`) in {{ w!("balance", "{}", "out") }}"#,
        alice.address
    );
    assert!(!eval_as(&legacy, &alice, &term).await.is_empty());
    assert!(take(&legacy, "out").await.is_empty());

    let (runtime, replay) = runtimes().await;
    for runtime in [&runtime, &replay] {
        assert!(runtime.reducer.urn_map.contains_key(native::REV_WALLET_URN));
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): a
// transfer takes dev's `BigInt` amounts at the Rholang surface (Q11), and a
// balance above i64::MAX reads back exactly.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bigint_transfer_above_i64_max_moves_exactly() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    let whole = RevAmount::from_u128(u128::MAX);
    let sent = RevAmount::from_u128(u128::from(u64::MAX) + 1);
    stacks(&runtime)
        .deposit(&alice.owner, whole)
        .expect("a deposit above i64::MAX");
    let term = native::transfer_term(&bob.address, sent).expect("a valid transfer term");
    eval_deploy(&runtime, &alice, b"sig-above-i64", &term).await;
    let rest = whole.checked_sub(sent).expect("the transfer is covered");
    assert_eq!(stacks(&runtime).balance(&alice.owner), Ok(rest));
    assert_eq!(stacks(&runtime).balance(&bob.owner), Ok(sent));

    let query = format!(
        r#"new w(`rho:rev:wallet`) in {{ w!("balance", "{}", "out") }}"#,
        bob.address
    );
    assert!(eval_as(&runtime, &bob, &query).await.is_empty());
    let out = take(&runtime, "out").await;
    assert_eq!(
        either(&out[0]),
        (true, RhoBigInt::create_par(&BigInt::from(sent)))
    );
    assert_eq!(native::parse_balance(&out[0]), Ok(sent));
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): an
// amount below zero or above 2^256 - 1 is refused and moves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bigint_amount_outside_the_token_range_is_refused() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(100))
        .expect("a deposit");
    let beyond = BigInt::from(RevAmount::MAX) + 1u32;
    for amount in [BigInt::from(-1), beyond] {
        let term = format!(
            r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
                 w!("transfer", (*deployerId, "{}", {amount}n), "out")
               }}"#,
            bob.address
        );
        assert!(eval_as(&runtime, &alice, &term).await.is_empty());
        let out = take(&runtime, "out").await;
        let (ok, _) = either(out.last().expect("a reply"));
        assert!(!ok, "amount {amount} was accepted");
    }
    assert_eq!(
        stacks(&runtime).balance(&alice.owner),
        Ok(RevAmount::from_u64(100))
    );
}
