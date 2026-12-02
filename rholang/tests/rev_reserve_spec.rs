use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::normalizer_env::with_deployer_id;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::reserve::{
    clear_reservation, reservation, set_reservation, Reservation,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use rholang::rust::interpreter::accounting::rev_stack::{HotStoreCells, RevStacks, WalletOwner};
use rholang::rust::interpreter::accounting::rev_stack::{
    HotStoreCells, RevAmount, RevStacks, WalletOwner,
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

fn phlo() -> Cost { Cost::create(i64::MAX, "rev reserve spec".to_string()) }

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

fn transfer_term(to: &str, amount: i64, out: &str) -> String {
    format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
             w!("transfer", (*deployerId, "{to}", {amount}), "{out}")
           }}"#
    )
}

fn balance_term(address: &str, out: &str) -> String {
    format!(r#"new w(`rho:rev:wallet`) in {{ w!("balance", "{address}", "{out}") }}"#)
}

fn cells(runtime: &RhoRuntimeImpl) -> HotStoreCells {
    HotStoreCells(runtime.reducer.space.hot_store().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_sees_its_visible_balance_and_cannot_spend_held_rev() {
    let (runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();
    set_reservation(&cells(&runtime), &alice.owner, Reservation {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // visible: 300,
        visible: RevAmount::from_u64(300),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // held: 500,
        held: RevAmount::from_u64(500),
    })
    .unwrap();

    assert!(
        eval_as(&runtime, &alice, &balance_term(&alice.address, "b"))
            .await
            .is_empty()
    );
    assert_eq!(
        either(&take(&runtime, "b").await[0]),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // (true, RhoNumber::create_par(700))
        (true, RhoBigInt::create_par(&BigInt::from(700u64)))
    );

    assert!(
        eval_as(&runtime, &alice, &transfer_term(&bob.address, 501, "t1"))
            .await
            .is_empty()
    );
    let (ok, _) = either(&take(&runtime, "t1").await[0]);
    assert!(!ok);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 1_000);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(1_000)
    );

    assert!(
        eval_as(&runtime, &alice, &transfer_term(&bob.address, 500, "t2"))
            .await
            .is_empty()
    );
    assert_eq!(
        either(&take(&runtime, "t2").await[0]),
        (true, Par::default())
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 500);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(500)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 500);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(500)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cleared_reservation_leaves_no_trace_in_the_state() {
    let (mut runtime, _) = runtimes().await;
    let alice = key();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();
    let before = runtime.create_checkpoint().await.root;
    set_reservation(&cells(&runtime), &alice.owner, Reservation {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // visible: 10,
        visible: RevAmount::from_u64(10),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // held: 20,
        held: RevAmount::from_u64(20),
    })
    .unwrap();
    assert_eq!(
        reservation(&cells(&runtime), &alice.owner).unwrap().held,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // 20
        RevAmount::from_u64(20)
    );
    clear_reservation(&cells(&runtime), &alice.owner).unwrap();
    assert_eq!(
        reservation(&cells(&runtime), &alice.owner).unwrap(),
        Reservation::default()
    );
    assert_eq!(runtime.create_checkpoint().await.root, before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_journal_holds_transfers_out_of_the_state() {
    use rholang::rust::interpreter::accounting::rev_stack::journal::{
        close_journal, journal_open, journal_overdrawn, open_journal, JournalEntry,
    };
    let (mut runtime, _) = runtimes().await;
    let (alice, bob) = (key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();
    let before = runtime.create_checkpoint().await.root;
    open_journal(&cells(&runtime)).unwrap();
    assert!(journal_open(&cells(&runtime)));

    assert!(
        eval_as(&runtime, &alice, &transfer_term(&bob.address, 600, "j1"))
            .await
            .is_empty()
    );
    assert_eq!(
        either(&take(&runtime, "j1").await[0]),
        (true, Par::default())
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 1_000);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(1_000)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 0);
    assert_eq!(
        stacks(&runtime).balance(&bob.owner).unwrap(),
        RevAmount::from_u64(0)
    );
    assert!(
        eval_as(&runtime, &alice, &balance_term(&alice.address, "jb"))
            .await
            .is_empty()
    );
    assert_eq!(
        either(&take(&runtime, "jb").await[0]),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // (true, RhoNumber::create_par(1_000))
        (true, RhoBigInt::create_par(&BigInt::from(1_000u64)))
    );
    assert!(!journal_overdrawn(std::sync::Arc::new(cells(&runtime))).unwrap());
    assert!(
        eval_as(&runtime, &alice, &transfer_term(&bob.address, 401, "j2"))
            .await
            .is_empty()
    );
    assert_eq!(
        either(&take(&runtime, "j2").await[0]),
        (true, Par::default())
    );
    assert!(
        eval_as(&runtime, &alice, &transfer_term(&bob.address, 1_001, "j4"))
            .await
            .is_empty()
    );
    assert!(!either(&take(&runtime, "j4").await[0]).0);
    assert!(journal_overdrawn(std::sync::Arc::new(cells(&runtime))).unwrap());

    sign_as(&runtime, &bob).await;
    let forged = runtime
        .evaluate(
            &transfer_term(&bob.address, 100, "j3"),
            phlo(),
            with_deployer_id(&alice.pk),
            rand(),
        )
        .await
        .unwrap();
    assert!(forged.errors.is_empty());
    let (ok, why) = either(&take(&runtime, "j3").await[0]);
    assert!(!ok);
    assert_eq!(
        RhoString::unapply(&why).as_deref(),
        Some("the payer must be a signer of this deployment")
    );

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
    // `RevAmount` (U256); each `RevAmount::from_u64(n)` here was the literal `n`.
    let journal = close_journal(&cells(&runtime)).unwrap();
    assert_eq!(journal, vec![
        JournalEntry::transfer(
            alice.owner.clone(),
            bob.owner.clone(),
            RevAmount::from_u64(401)
        ),
        JournalEntry::transfer(
            alice.owner.clone(),
            bob.owner.clone(),
            RevAmount::from_u64(600)
        ),
    ]);
    assert!(!journal_open(&cells(&runtime)));
    let _ = before;
}

#[tokio::test]
async fn a_journal_closes_to_the_same_entries_in_any_recording_order() {
    use rholang::rust::interpreter::accounting::rev_stack::journal::{
        close_journal, open_journal, record, JournalEntry,
    };
    use rholang::rust::interpreter::accounting::rev_stack::TokenKind;
    let (play, replay) = runtimes().await;
    let (alice, bob, carol) = (key(), key(), key());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
    // `RevAmount` (U256); each `RevAmount::from_u64(n)` here was the literal `n`.
    let moves = [
        JournalEntry::transfer(
            alice.owner.clone(),
            bob.owner.clone(),
            RevAmount::from_u64(300),
        ),
        JournalEntry::transfer(
            alice.owner.clone(),
            carol.owner.clone(),
            RevAmount::from_u64(200),
        ),
        JournalEntry::transfer(
            alice.owner.clone(),
            bob.owner.clone(),
            RevAmount::from_u64(100),
        ),
        JournalEntry::transfer_of(
            TokenKind::from_name(vec![7; 32]).unwrap(),
            alice.owner.clone(),
            bob.owner.clone(),
            RevAmount::from_u64(100),
        ),
        JournalEntry::mint(
            TokenKind::from_name(vec![7; 32]).unwrap(),
            carol.owner.clone(),
            RevAmount::from_u64(5),
        )
        .unwrap(),
    ];
    open_journal(&cells(&play)).unwrap();
    for m in &moves {
        record(&cells(&play), m).unwrap();
    }
    open_journal(&cells(&replay)).unwrap();
    for m in moves.iter().rev() {
        record(&cells(&replay), m).unwrap();
    }
    let played = close_journal(&cells(&play)).unwrap();
    let replayed = close_journal(&cells(&replay)).unwrap();
    assert_eq!(played.len(), 5);
    assert_eq!(played, replayed);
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
