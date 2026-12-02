// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use std::sync::{Arc, Mutex};

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use async_trait::async_trait;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::normalizer_env::with_deployer_id;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use models::rust::utils::new_etuple_par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::bond::{bond_balance, bond_owner};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use rholang::rust::interpreter::accounting::rev_stack::cell::{make_cell, stored_amount};
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use rholang::rust::interpreter::accounting::rev_stack::delegation::{
    delegation_owner, delegation_receipt_key, delegator_handle, delegator_key,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use rholang::rust::interpreter::accounting::rev_stack::journal::{
    close_journal, entries, open_journal,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use rholang::rust::interpreter::accounting::rev_stack::store_meter::{
    refused_reply, CellView, LiveCells, NativeStoreMeter, StoreCharge, WrittenDatum,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use rholang::rust::interpreter::accounting::rev_stack::{HotStoreCells, RevStacks, WalletOwner};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the delegation tests
// call the bond handlers directly and read the token cells. It was:
// use rholang::rust::interpreter::accounting::rev_stack::{
//     HotStoreCells, RevAmount, RevStacks, WalletOwner,
// };
use rholang::rust::interpreter::accounting::rev_stack::{
    bond, wallet_channel_of, CellStore, CloseHolds, HotStoreCells, RevAmount, RevStackError,
    RevStacks, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::accounting::{
    funding_sig_compound, funding_sig_single, principal_ground_v61,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the delegation tests
// build native arguments and read byte-array and name replies. It was:
// use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
use rholang::rust::interpreter::rho_type::{
    RhoBoolean, RhoByteArray, RhoDeployerId, RhoName, RhoNumber, RhoString, RhoTuple2,
};
use rholang::rust::interpreter::system_processes::{DeployAuthority, DeployData};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

fn phlo() -> Cost { Cost::create(i64::MAX, "rev bond spec".to_string()) }

fn rand() -> Blake2b512Random { Blake2b512Random::create_from_bytes(&[]) }

struct Key {
    pk: PublicKey,
    owner: WalletOwner,
}

fn key() -> Key {
    let (_, pk) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    Key { pk, owner }
}

async fn runtimes() -> (RhoRuntimeImpl, RhoRuntimeImpl) {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (runtime, replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    (runtime, replay)
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
}

async fn eval_as(runtime: &RhoRuntimeImpl, signer: &Key, term: &str) -> Vec<String> {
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

fn cells(runtime: &RhoRuntimeImpl) -> std::sync::Arc<HotStoreCells> {
    std::sync::Arc::new(HotStoreCells(runtime.reducer.space.hot_store().unwrap()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deployer_bonds_its_own_rev_natively() {
    let (runtime, _) = runtimes().await;
    let alice = key();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // stacks(&runtime).deposit(&alice.owner, 1_000).unwrap();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from_u64(1_000))
        .unwrap();
    let term = r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {
                    b!("bond", (*deployerId, 300), "out")
                  }"#;
    assert!(eval_as(&runtime, &alice, term).await.is_empty());
    let (ok, receipt) = either(&take(&runtime, "out").await[0]);
    assert!(ok);
    assert_eq!(
        rholang::rust::interpreter::accounting::rev_stack::bond::receipt_key(&receipt),
        Ok(alice.pk.bytes.to_vec()),
        "the reply is a receipt that names the bonder"
    );
    assert!(
        rholang::rust::interpreter::accounting::rev_stack::bond::receipt_key(&Par::default())
            .is_err()
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 700);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(700)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
    // `RevAmount` (U256); each `RevAmount::from_u64(n)` here was the literal `n`.
    assert_eq!(
        bond_balance(cells(&runtime), &alice.pk.bytes).unwrap(),
        RevAmount::from_u64(300)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_holder_of_the_bond_admin_name_can_release_or_slash_a_bond() {
    let (runtime, _) = runtimes().await;
    let (alice, mallory) = (key(), key());
    stacks(&runtime)
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // .deposit(&bond_owner(&alice.pk.bytes), 500)
        .deposit(&bond_owner(&alice.pk.bytes), RevAmount::from_u64(500))
        .unwrap();
    let pk = hex::encode(&alice.pk.bytes);

    let public =
        format!(r#"new b(`rho:rev:bond`) in {{ b!("slash", "{pk}".hexToBytes(), "out") }}"#);
    assert!(!eval_as(&runtime, &mallory, &public).await.is_empty());
    let direct =
        format!(r#"new a(`rho:rev:bondAdmin`) in {{ a!("slash", "{pk}".hexToBytes(), "out") }}"#);
    let errors = eval_as(&runtime, &mallory, &direct).await;
    assert!(
        errors.iter().any(|e| e.contains("reserved for genesis")),
        "{errors:?}"
    );
    let looked_up = format!(
        r#"new lookup(`rho:internal:registry_lookup`), ret in {{
             lookup!("rho:rev:bondAdmin", *ret) |
             for (a <- ret) {{ a!("slash", "{pk}".hexToBytes(), "out") }}
           }}"#
    );
    let errors = eval_as(&runtime, &mallory, &looked_up).await;
    assert!(
        errors.iter().any(|e| e.contains("reserved for genesis")),
        "{errors:?}"
    );
    assert!(take(&runtime, "out").await.is_empty());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
    // `RevAmount` (U256); each `RevAmount::from_u64(n)` here was the literal `n`.
    assert_eq!(
        bond_balance(cells(&runtime), &alice.pk.bytes).unwrap(),
        RevAmount::from_u64(500)
    );

    {
        let _genesis = runtime.enter_genesis_phase();
        let held = r#"new a(`rho:rev:bondAdmin`) in { @"pos-held"!(*a) }"#;
        assert!(eval_as(&runtime, &alice, held).await.is_empty());
    }
    let release = format!(
        r#"for (a <- @"pos-held") {{
             new r in {{
               a!("release", ("{pk}".hexToBytes(), 200), *r) |
               for (@res <- r) {{ @"released"!(res) | a!("slash", "{pk}".hexToBytes(), "slashed") }}
             }}
           }}"#
    );
    assert!(eval_as(&runtime, &mallory, &release).await.is_empty());
    assert!(either(&take(&runtime, "released").await[0]).0);
    assert!(either(&take(&runtime, "slashed").await[0]).0);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
    // assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 200);
    assert_eq!(
        stacks(&runtime).balance(&alice.owner).unwrap(),
        RevAmount::from_u64(200)
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
    // `RevAmount` (U256); each `RevAmount::from_u64(n)` here was the literal `n`.
    assert_eq!(
        bond_balance(cells(&runtime), &alice.pk.bytes).unwrap(),
        RevAmount::from_u64(0)
    );
    assert_eq!(
        stacks(&runtime).balance(&compute_wallet_owner()).unwrap(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It was:
        // 300
        RevAmount::from_u64(300)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_validator_takes_its_handle_only_at_its_own_seal() {
    use rholang::rust::interpreter::accounting::rev_stack::bond::{handle_key, validator_handle};
    let (runtime, _) = runtimes().await;
    let (alice, mallory) = (key(), key());
    let own = r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {
                   @"alice-id"!(*deployerId) | b!("handle", *deployerId, "own")
                 }"#;
    assert!(eval_as(&runtime, &alice, own).await.is_empty());
    let (ok, handle) = either(&take(&runtime, "own").await[0]);
    assert!(ok);
    assert_eq!(handle, validator_handle(&alice.pk.bytes));
    assert_eq!(handle_key(&handle), Ok(alice.pk.bytes.to_vec()));

    let foreign = r#"new b(`rho:rev:bond`) in {
                       for (@a <- @"alice-id") { b!("handle", a, "foreign") }
                     }"#;
    assert!(eval_as(&runtime, &mallory, foreign).await.is_empty());
    let (ok, _) = either(&take(&runtime, "foreign").await[0]);
    assert!(!ok, "a published deployer id gives no handle");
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

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): helpers of the
// delegation escrow tests (lane J design section 6.3).
fn rev(amount: u64) -> RevAmount { RevAmount::from_u64(amount) }

fn hex_of(key: &Key) -> String { hex::encode(&key.pk.bytes) }

async fn v6_runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("in-memory space stores");
    let (runtime, _, _) =
        rholang::rust::interpreter::test_utils::resources::create_v6_runtimes(store, false).await;
    runtime
}

fn balance(runtime: &RhoRuntimeImpl, owner: &WalletOwner) -> RevAmount {
    stacks(runtime).balance(owner).expect("a balance")
}

fn escrow_of(delegator: &Key, validator: &Key) -> WalletOwner {
    delegation_owner(&delegator.pk.bytes, &validator.pk.bytes)
}

async fn reply(runtime: &RhoRuntimeImpl, channel: &str) -> Par {
    let mut data = take(runtime, channel).await;
    assert_eq!(data.len(), 1, "one reply on {channel}");
    data.pop().expect("one reply")
}

fn refusal(par: &Par) -> String {
    let (ok, message) = either(par);
    assert!(!ok, "expected a refusal, got {par:?}");
    RhoString::unapply(&message).expect("a refusal carries a message")
}

fn amount_reply(par: &Par) -> RevAmount {
    let (ok, value) = either(par);
    assert!(ok, "expected an amount, got {par:?}");
    stored_amount(&value).expect("a BigInt amount")
}

async fn hold_admin_name(runtime: &RhoRuntimeImpl, signer: &Key) {
    let _genesis = runtime.enter_genesis_phase();
    let held = r#"new a(`rho:rev:bondAdmin`) in { @"pos-held"!!(*a) }"#;
    assert!(eval_as(runtime, signer, held).await.is_empty());
}

fn delegate_argument(delegator: &Key, validator: &Key, amount: i64) -> Par {
    new_etuple_par(vec![
        RhoDeployerId::create_par(delegator.pk.bytes.to_vec()),
        RhoByteArray::create_par(validator.pk.bytes.to_vec()),
        RhoNumber::create_par(amount),
    ])
}

fn cell(owner: &WalletOwner, value: u64) -> WrittenDatum {
    let channel = wallet_channel_of(owner, &TokenKind::rev());
    let datum = make_cell(&channel, rev(value)).expect("a positive amount makes a cell");
    (channel, datum)
}

struct AnyCloseHold;

impl CloseHolds for AnyCloseHold {
    fn hold(&self, _: &WalletOwner) -> Result<RevAmount, RevStackError> { Ok(RevAmount::ZERO) }
}

struct RecordingMeter {
    pre_state: Arc<dyn CellView>,
    charge: StoreCharge,
    charges: Mutex<Vec<Vec<WrittenDatum>>>,
}

impl RecordingMeter {
    fn new(cells: &Arc<dyn CellStore>, charge: StoreCharge) -> Self {
        Self {
            pre_state: Arc::new(LiveCells(Arc::clone(cells))),
            charge,
            charges: Mutex::new(Vec::new()),
        }
    }

    fn charges(&self) -> Vec<Vec<WrittenDatum>> { self.charges.lock().expect("meter lock").clone() }
}

#[async_trait]
impl NativeStoreMeter for RecordingMeter {
    fn metered(&self) -> bool { true }

    fn pre_state(&self) -> Option<Arc<dyn CellView>> { Some(Arc::clone(&self.pre_state)) }

    async fn store_charge(
        &self,
        written: &[WrittenDatum],
    ) -> Result<StoreCharge, InterpreterError> {
        self.charges
            .lock()
            .expect("meter lock")
            .push(written.to_vec());
        Ok(self.charge)
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `rho:rev:bond`
/// `delegate` moves REV from the deployer's own wallet to the escrow of the pair (delegator,
/// validator) and answers with a receipt that names the pair; `delegationBalance` reads the
/// escrow; each refusal of section 3.3 moves nothing (model `DelegationEscrow`, `Deposit`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delegator_escrows_its_own_rev_natively() {
    let (runtime, _) = runtimes().await;
    let (alice, validator) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(1_000))
        .expect("a deposit");
    let (d, v) = (hex_of(&alice), hex_of(&validator));
    let deposit = format!(
        r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {{
             b!("delegate", (*deployerId, "{v}".hexToBytes(), 300), "delegated")
           }}"#
    );
    assert!(eval_as(&runtime, &alice, &deposit).await.is_empty());
    let (ok, receipt) = either(&reply(&runtime, "delegated").await);
    assert!(ok);
    assert_eq!(
        delegation_receipt_key(&receipt),
        Ok((alice.pk.bytes.to_vec(), validator.pk.bytes.to_vec())),
        "the receipt names the pair"
    );
    assert_eq!(balance(&runtime, &alice.owner), rev(700));
    assert_eq!(balance(&runtime, &escrow_of(&alice, &validator)), rev(300));

    let refused = format!(
        r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {{
             b!("delegate", (*deployerId, "{v}".hexToBytes(), 701), "overdrawn") |
             b!("delegate", (*deployerId, "{v}".hexToBytes()), "arity") |
             b!("delegate", ("{d}".hexToBytes(), "{v}".hexToBytes(), 1), "notAnId") |
             b!("delegate", (*deployerId, "{v}", 1), "notBytes") |
             b!("delegate", (*deployerId, "{v}".hexToBytes(), 0), "zero") |
             b!("delegationBalance", ("{d}".hexToBytes(), "{v}".hexToBytes()), "escrow")
           }}"#
    );
    assert!(eval_as(&runtime, &alice, &refused).await.is_empty());
    for (channel, message) in [
        ("overdrawn", "Insufficient funds"),
        ("arity", "expected a tuple of 3"),
        (
            "notAnId",
            "the delegator must be the deployer's own deployer id",
        ),
        ("notBytes", "expected a public key as bytes"),
        ("zero", "Amount must be positive value"),
    ] {
        assert_eq!(
            refusal(&reply(&runtime, channel).await),
            message,
            "{channel}"
        );
    }
    assert_eq!(amount_reply(&reply(&runtime, "escrow").await), rev(300));
    assert_eq!(balance(&runtime, &alice.owner), rev(700));
    assert_eq!(balance(&runtime, &escrow_of(&alice, &validator)), rev(300));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `releaseDelegation`
/// and `slashExposure` are not commands of `rho:rev:bond`, and `rho:rev:bondAdmin` is reserved
/// for genesis; a holder of the admin name releases an escrow only to the delegator's own
/// wallet and slashes it to the compute wallet (model `DelegationEscrow`, `OnlyAdminMoves` and
/// `ReleaseToOwner`; lane J design section 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_holder_of_the_bond_admin_name_can_release_or_slash_an_escrow() {
    let (runtime, _) = runtimes().await;
    let (alice, validator, mallory) = (key(), key(), key());
    let escrow = escrow_of(&alice, &validator);
    stacks(&runtime)
        .deposit(&escrow, rev(500))
        .expect("a deposit");
    let (d, v) = (hex_of(&alice), hex_of(&validator));
    let release = format!(r#"("{d}".hexToBytes(), "{v}".hexToBytes(), 200)"#);
    let slash = format!(r#"("{v}".hexToBytes(), 0, {{"{d}".hexToBytes(): 300}}, {{}})"#);
    for (command, argument) in [("releaseDelegation", &release), ("slashExposure", &slash)] {
        let public =
            format!(r#"new b(`rho:rev:bond`) in {{ b!("{command}", {argument}, "out") }}"#);
        assert!(
            !eval_as(&runtime, &mallory, &public).await.is_empty(),
            "{command} is not a command of rho:rev:bond"
        );
        let direct =
            format!(r#"new a(`rho:rev:bondAdmin`) in {{ a!("{command}", {argument}, "out") }}"#);
        let errors = eval_as(&runtime, &mallory, &direct).await;
        assert!(
            errors.iter().any(|e| e.contains("reserved for genesis")),
            "{errors:?}"
        );
        let looked_up = format!(
            r#"new lookup(`rho:internal:registry_lookup`), ret in {{
                 lookup!("rho:rev:bondAdmin", *ret) |
                 for (a <- ret) {{ a!("{command}", {argument}, "out") }}
               }}"#
        );
        let errors = eval_as(&runtime, &mallory, &looked_up).await;
        assert!(
            errors.iter().any(|e| e.contains("reserved for genesis")),
            "{errors:?}"
        );
    }
    assert!(take(&runtime, "out").await.is_empty());
    assert_eq!(balance(&runtime, &escrow), rev(500));

    hold_admin_name(&runtime, &alice).await;
    let admin = format!(
        r#"for (admin <- @"pos-held") {{
             new r in {{
               admin!("releaseDelegation", {release}, *r) |
               for (@res <- r) {{
                 @"released"!(res) | admin!("slashExposure", {slash}, "slashed")
               }}
             }}
           }}"#
    );
    assert!(eval_as(&runtime, &mallory, &admin).await.is_empty());
    let (ok, value) = either(&reply(&runtime, "released").await);
    assert!(ok, "the release succeeds");
    assert!(value.is_nil(), "the release answers (true, Nil)");
    assert_eq!(amount_reply(&reply(&runtime, "slashed").await), rev(300));
    assert_eq!(
        balance(&runtime, &alice.owner),
        rev(200),
        "a release pays only the delegator's own wallet"
    );
    assert_eq!(balance(&runtime, &mallory.owner), RevAmount::ZERO);
    assert_eq!(balance(&runtime, &escrow), RevAmount::ZERO);
    assert_eq!(balance(&runtime, &compute_wallet_owner()), rev(300));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `rho:rev:bond`
/// `delegatorHandle` gives a delegator its handle only at its own seal, as `handle` does for a
/// validator; a published deployer id gives neither a handle nor a deposit; `delegatorKey` on
/// `rho:rev:bondAdmin` reads the delegator from the handle (lane J design sections 3.3-3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delegator_takes_its_handle_only_at_its_own_seal() {
    let (runtime, _) = runtimes().await;
    let (alice, mallory, validator) = (key(), key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(100))
        .expect("a deposit");
    let own = r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {
                   @"alice-id"!(*deployerId) | b!("delegatorHandle", *deployerId, "own")
                 }"#;
    assert!(eval_as(&runtime, &alice, own).await.is_empty());
    let (ok, handle) = either(&reply(&runtime, "own").await);
    assert!(ok);
    assert_eq!(handle, delegator_handle(&alice.pk.bytes));
    assert_eq!(delegator_key(&handle), Ok(alice.pk.bytes.to_vec()));

    let v = hex_of(&validator);
    let foreign = format!(
        r#"new b(`rho:rev:bond`) in {{
             for (@a <- @"alice-id") {{
               b!("delegatorHandle", a, "foreign") |
               b!("delegate", (a, "{v}".hexToBytes(), 1), "foreignDeposit")
             }} |
             b!("delegatorHandle", "not an id", "notAnId")
           }}"#
    );
    assert!(eval_as(&runtime, &mallory, &foreign).await.is_empty());
    for (channel, message) in [
        ("foreign", "the delegator must hold the enclosing seal"),
        (
            "foreignDeposit",
            "the delegator must hold the enclosing seal",
        ),
        ("notAnId", "expected the delegator's deployer id"),
    ] {
        assert_eq!(
            refusal(&reply(&runtime, channel).await),
            message,
            "{channel}"
        );
    }
    assert_eq!(balance(&runtime, &alice.owner), rev(100));
    assert_eq!(
        balance(&runtime, &escrow_of(&alice, &validator)),
        RevAmount::ZERO
    );

    hold_admin_name(&runtime, &alice).await;
    let keys = r#"for (admin <- @"pos-held") {
                    for (@(true, h) <- @"own") { admin!("delegatorKey", h, "key") } |
                    admin!("delegatorKey", "not a handle", "unknown")
                  }"#;
    assert!(eval_as(&runtime, &mallory, keys).await.is_empty());
    let (ok, key_bytes) = either(&reply(&runtime, "key").await);
    assert!(ok);
    assert_eq!(
        RhoByteArray::unapply(&key_bytes),
        Some(alice.pk.bytes.to_vec())
    );
    assert_eq!(
        refusal(&reply(&runtime, "unknown").await),
        "Unknown delegator handle"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `delegationReceipt`
/// on `rho:rev:bondAdmin` reads the pair (delegator, validator) from a delegation receipt and
/// refuses a bond receipt, and the bond's `receipt` refuses a delegation receipt (lane J design
/// sections 3.2 and 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delegation_receipt_names_its_pair_and_is_not_a_bond_receipt() {
    let (runtime, _) = runtimes().await;
    let (alice, validator) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(1_000))
        .expect("a deposit");
    let v = hex_of(&validator);
    let deposits = format!(
        r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {{
             b!("delegate", (*deployerId, "{v}".hexToBytes(), 100), "delegated") |
             b!("bond", (*deployerId, 100), "bonded")
           }}"#
    );
    assert!(eval_as(&runtime, &alice, &deposits).await.is_empty());
    let (ok, delegation_receipt) = either(&reply(&runtime, "delegated").await);
    assert!(ok);
    let (ok, bond_receipt) = either(&reply(&runtime, "bonded").await);
    assert!(ok);
    assert_ne!(delegation_receipt, bond_receipt);

    hold_admin_name(&runtime, &alice).await;
    let parse = r#"for (admin <- @"pos-held") {
                     for (@(true, d) <- @"delegated") {
                       admin!("delegationReceipt", d, "pair") | admin!("receipt", d, "asBond")
                     } |
                     for (@(true, r) <- @"bonded") {
                       admin!("delegationReceipt", r, "asDelegation") | admin!("receipt", r, "bond")
                     }
                   }"#;
    assert!(eval_as(&runtime, &alice, parse).await.is_empty());
    let (ok, pair) = either(&reply(&runtime, "pair").await);
    assert!(ok);
    let (delegator_pk, validator_pk) = RhoTuple2::unapply(&pair).expect("a pair of keys");
    assert_eq!(
        RhoByteArray::unapply(&delegator_pk),
        Some(alice.pk.bytes.to_vec())
    );
    assert_eq!(
        RhoByteArray::unapply(&validator_pk),
        Some(validator.pk.bytes.to_vec())
    );
    assert_eq!(
        refusal(&reply(&runtime, "asBond").await),
        "expected a bond receipt from rho:rev:bond"
    );
    assert_eq!(
        refusal(&reply(&runtime, "asDelegation").await),
        "expected a delegation receipt from rho:rev:bond"
    );
    let (ok, bonder) = either(&reply(&runtime, "bond").await);
    assert!(ok);
    assert_eq!(
        RhoByteArray::unapply(&bonder),
        Some(alice.pk.bytes.to_vec())
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): no name that a
/// deployment holds reaches an escrow through the presented-slot path of `rho:rev:wallet`
/// `transfer`: a delegation receipt, a delegator handle and a fresh name each spend their own
/// empty wallet (lane J design section 3.2; fact F15). Only a protocol-6 runtime registers
/// `rho:rev:wallet`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_escrow_is_not_reachable_through_a_presented_slot() {
    let runtime = v6_runtime().await;
    let (alice, mallory, validator) = (key(), key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(1_000))
        .expect("a deposit");
    let v = hex_of(&validator);
    let deposit = format!(
        r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`) in {{
             b!("delegate", (*deployerId, "{v}".hexToBytes(), 300), "delegated") |
             b!("delegatorHandle", *deployerId, "handle")
           }}"#
    );
    assert!(eval_as(&runtime, &alice, &deposit).await.is_empty());
    let escrow = escrow_of(&alice, &validator);
    for channel in ["delegated", "handle"] {
        let (ok, name) = either(&reply(&runtime, channel).await);
        assert!(ok);
        let slot = RhoName::unapply(&name).expect("an unforgeable name");
        assert_ne!(WalletOwner::from_unforgeable(&slot), escrow, "{channel}");
    }
    let to = VaultAddress::from_public_key(&mallory.pk)
        .expect("a valid key has an address")
        .to_base58();
    let steal = format!(
        r#"new w(`rho:rev:wallet`), slot in {{
             for (@(true, r) <- @"delegated") {{ w!("transfer", (r, "{to}", 1), "viaReceipt") }} |
             for (@(true, h) <- @"handle") {{ w!("transfer", (h, "{to}", 1), "viaHandle") }} |
             w!("transfer", (*slot, "{to}", 1), "viaSlot")
           }}"#
    );
    assert!(eval_as(&runtime, &mallory, &steal).await.is_empty());
    for channel in ["viaReceipt", "viaHandle", "viaSlot"] {
        assert_eq!(
            refusal(&reply(&runtime, channel).await),
            "Insufficient funds",
            "{channel}"
        );
    }
    assert_eq!(balance(&runtime, &escrow), rev(300));
    assert_eq!(balance(&runtime, &mallory.owner), RevAmount::ZERO);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): while the journal
/// of a deployment's run is open, `releaseDelegation` and `slashExposure` refuse and move
/// nothing, and `delegatorKey`, which moves nothing, still answers (lane J design section 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_admin_escrow_move_refuses_while_the_journal_is_open() {
    let (runtime, _) = runtimes().await;
    let (alice, validator) = (key(), key());
    let escrow = escrow_of(&alice, &validator);
    stacks(&runtime)
        .deposit(&escrow, rev(500))
        .expect("a deposit");
    hold_admin_name(&runtime, &alice).await;
    let store = cells(&runtime);
    open_journal(store.as_ref()).expect("an open journal");
    let (d, v) = (hex_of(&alice), hex_of(&validator));
    let moves = format!(
        r#"new b(`rho:rev:bond`), deployerId(`rho:system:deployerId`), h in {{
             for (admin <- @"pos-held") {{
               admin!("releaseDelegation", ("{d}".hexToBytes(), "{v}".hexToBytes(), 100), "released") |
               admin!("slashExposure", ("{v}".hexToBytes(), 0, {{"{d}".hexToBytes(): 100}}, {{}}), "slashed") |
               b!("delegatorHandle", *deployerId, *h) |
               for (@(true, handle) <- h) {{ admin!("delegatorKey", handle, "key") }}
             }}
           }}"#
    );
    assert!(eval_as(&runtime, &alice, &moves).await.is_empty());
    for channel in ["released", "slashed"] {
        assert_eq!(
            refusal(&reply(&runtime, channel).await),
            "an escrow moves only outside a deployment's run",
            "{channel}"
        );
    }
    let (ok, key_bytes) = either(&reply(&runtime, "key").await);
    assert!(ok, "delegatorKey moves nothing and answers inside a run");
    assert_eq!(
        RhoByteArray::unapply(&key_bytes),
        Some(alice.pk.bytes.to_vec())
    );
    assert!(entries(store.as_ref())
        .expect("a readable journal")
        .is_empty());
    assert_eq!(balance(&runtime, &escrow), rev(500));
    assert_eq!(balance(&runtime, &compute_wallet_owner()), RevAmount::ZERO);
    close_journal(store.as_ref()).expect("a closed journal");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `slashExposure`
/// checks the bond channel and every escrow before it moves anything, so one short escrow or a
/// short bond refuses the whole slash, as do the argument errors (lane J design section 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slash_exposure_moves_nothing_when_one_escrow_is_short() {
    let (runtime, _) = runtimes().await;
    let (first, second, validator) = (key(), key(), key());
    let bond = bond_owner(&validator.pk.bytes);
    let (first_escrow, second_escrow) = (
        escrow_of(&first, &validator),
        escrow_of(&second, &validator),
    );
    for (owner, value) in [(&bond, 400), (&first_escrow, 100), (&second_escrow, 50)] {
        stacks(&runtime)
            .deposit(owner, rev(value))
            .expect("a deposit");
    }
    hold_admin_name(&runtime, &first).await;
    let (d1, d2, v) = (hex_of(&first), hex_of(&second), hex_of(&validator));
    let slashes = format!(
        r#"for (admin <- @"pos-held") {{
             admin!("slashExposure", ("{v}".hexToBytes(), 400,
                    {{"{d1}".hexToBytes(): 100}}, {{"{d2}".hexToBytes(): 60}}), "shortEscrow") |
             admin!("slashExposure", ("{v}".hexToBytes(), 401,
                    {{"{d1}".hexToBytes(): 100}}, {{}}), "shortBond") |
             admin!("slashExposure", ("{v}".hexToBytes(), 400, "not a map", {{}}), "notAMap") |
             admin!("slashExposure", ("{v}".hexToBytes(), -1, {{}}, {{}}), "negativeStake") |
             admin!("slashExposure", ("{v}".hexToBytes(), 400,
                    {{"{d1}".hexToBytes(): -1}}, {{}}), "negativeExposure")
           }}"#
    );
    assert!(eval_as(&runtime, &first, &slashes).await.is_empty());
    for (channel, message) in [
        (
            "shortEscrow",
            "the escrow of a delegator holds less than its exposure",
        ),
        (
            "shortBond",
            "the bond holds less than the validator's stake",
        ),
        ("notAMap", "expected a map of delegator keys to amounts"),
        ("negativeStake", "expected a non-negative amount"),
        ("negativeExposure", "expected a non-negative amount"),
    ] {
        assert_eq!(
            refusal(&reply(&runtime, channel).await),
            message,
            "{channel}"
        );
    }
    assert_eq!(balance(&runtime, &bond), rev(400));
    assert_eq!(balance(&runtime, &first_escrow), rev(100));
    assert_eq!(balance(&runtime, &second_escrow), rev(50));
    assert_eq!(balance(&runtime, &compute_wallet_owner()), RevAmount::ZERO);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `slashExposure`
/// moves exactly the given self stake out of the bond channel, which also holds an unadmitted
/// deposit, and from each escrow exactly the sum of the delegator's active and pending
/// exposure, which leaves unbacked REV in the escrow (lane J design round 1 F6; model
/// `DelegationEscrow`, `SlashTakesOnlyExposure`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slash_exposure_moves_only_the_given_stake() {
    let (runtime, _) = runtimes().await;
    let (first, second, validator) = (key(), key(), key());
    let bond = bond_owner(&validator.pk.bytes);
    let (first_escrow, second_escrow) = (
        escrow_of(&first, &validator),
        escrow_of(&second, &validator),
    );
    for (owner, value) in [(&bond, 500), (&first_escrow, 150), (&second_escrow, 40)] {
        stacks(&runtime)
            .deposit(owner, rev(value))
            .expect("a deposit");
    }
    hold_admin_name(&runtime, &first).await;
    let (d1, d2, v) = (hex_of(&first), hex_of(&second), hex_of(&validator));
    let slash = format!(
        r#"for (admin <- @"pos-held") {{
             admin!("slashExposure", ("{v}".hexToBytes(), 300,
                    {{"{d1}".hexToBytes(): 100, "{d2}".hexToBytes(): 40}},
                    {{"{d1}".hexToBytes(): 20}}), "slashed")
           }}"#
    );
    assert!(eval_as(&runtime, &first, &slash).await.is_empty());
    assert_eq!(amount_reply(&reply(&runtime, "slashed").await), rev(460));
    assert_eq!(
        balance(&runtime, &bond),
        rev(200),
        "only the stake leaves the bond channel"
    );
    assert_eq!(
        balance(&runtime, &first_escrow),
        rev(30),
        "unbacked REV stays in the escrow"
    );
    assert_eq!(balance(&runtime, &second_escrow), RevAmount::ZERO);
    assert_eq!(balance(&runtime, &compute_wallet_owner()), rev(460));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `rho:rev:bond`
/// `delegate` refuses while close holds are present, whatever their amounts, in the plain and
/// the metered handler, and a refused deposit pays no stored bytes and moves nothing (lane J
/// design round 1 D-f (d); step 5 S7b).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delegation_deposit_refuses_while_the_close_holds_are_present() {
    let (runtime, _) = runtimes().await;
    let (alice, validator) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(100))
        .expect("a deposit");
    let store: Arc<dyn CellStore> = cells(&runtime);
    let argument = delegate_argument(&alice, &validator, 10);
    let signers = [alice.owner.clone()];
    let refused = "a delegation deposit is refused while the block closes";
    let plain = bond::handle(
        Some(Arc::clone(&store)),
        "delegate",
        &argument,
        &signers,
        b"close",
        Some(&AnyCloseHold),
    )
    .expect("delegate is a command of rho:rev:bond");
    assert_eq!(refusal(&plain), refused);
    // Changed by the ca-canary merge of 2026-11-28 (C2-4): close holds mark the close, and the
    // close runs each metered REV native in its close call through its step driver, so a metered
    // call with close holds and no close call fails as an invariant violation (case-2 record
    // C2-4). The metered half runs `delegate` in its close call with the block's close handle
    // (Path B), where the dry run on the close's pre-state refuses (C2-1). It was:
    // let meter = RecordingMeter::new(&store, StoreCharge::Paid);
    // let metered = bond::handle_metered(
    //     Some(Arc::clone(&store)),
    //     &meter,
    //     "delegate",
    //     &argument,
    //     &signers,
    //     b"close",
    //     Some(&AnyCloseHold),
    // )
    // .await
    // .expect("the meter does not fail")
    // .expect("delegate is a command of rho:rev:bond");
    use rholang::rust::interpreter::accounting::rev_stack::close_order::in_close_call;
    use rholang::rust::interpreter::accounting::rev_stack::{CloseCall, CloseHandle, CloseOrder};
    struct ClosingHold(CloseHandle);
    impl CloseHolds for ClosingHold {
        fn hold(&self, _: &WalletOwner) -> Result<RevAmount, RevStackError> { Ok(RevAmount::ZERO) }

        fn close_order(&self) -> Option<CloseHandle> { Some(self.0.clone()) }
    }
    let meter = RecordingMeter::new(&store, StoreCharge::Paid);
    let close = Arc::new(CloseOrder::new());
    let closing = ClosingHold(CloseHandle::Play(Arc::clone(&close)));
    let holds: &dyn CloseHolds = &closing;
    let metered = in_close_call(
        CloseCall::for_close(Some(holds), || b"close".to_vec()),
        bond::handle_metered(
            Some(Arc::clone(&store)),
            &meter,
            "delegate",
            &argument,
            &signers,
            b"close",
            Some(holds),
        ),
    )
    .await
    .expect("the meter does not fail")
    .expect("delegate is a command of rho:rev:bond");
    assert_eq!(refusal(&metered), refused);
    assert!(meter.charges().is_empty(), "a refused deposit pays nothing");
    assert!(
        close.entries().is_empty(),
        "a refused deposit takes no step"
    );
    assert_eq!(balance(&runtime, &alice.owner), rev(100));
    assert_eq!(
        balance(&runtime, &escrow_of(&alice, &validator)),
        RevAmount::ZERO
    );

    let run = bond::handle(Some(store), "delegate", &argument, &signers, b"run", None)
        .expect("delegate is a command of rho:rev:bond");
    assert!(either(&run).0, "without close holds the deposit moves");
    assert_eq!(balance(&runtime, &alice.owner), rev(90));
    assert_eq!(balance(&runtime, &escrow_of(&alice, &validator)), rev(10));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 13, 18 and 19; PoSV6 port; step 5
/// S1a N1-N3): `delegate` pays its stored bytes at the call through the bond's `NativeStoreMeter`
/// path, before it writes: one charge of the delegator's remainder cell and the escrow's deposit
/// cell; when the owner cannot pay, the reply is the refusal of the meter and nothing moves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delegation_deposit_pays_its_stored_bytes_at_the_call() {
    let (runtime, _) = runtimes().await;
    let (alice, validator) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(1_000))
        .expect("a deposit");
    let store: Arc<dyn CellStore> = cells(&runtime);
    let argument = delegate_argument(&alice, &validator, 300);
    let signers = [alice.owner.clone()];
    let escrow = escrow_of(&alice, &validator);
    let written = vec![cell(&alice.owner, 700), cell(&escrow, 300)];

    let refusing = RecordingMeter::new(&store, StoreCharge::Refused);
    let refused = bond::handle_metered(
        Some(Arc::clone(&store)),
        &refusing,
        "delegate",
        &argument,
        &signers,
        b"call",
        None,
    )
    .await
    .expect("the meter does not fail")
    .expect("delegate is a command of rho:rev:bond");
    assert_eq!(refused, refused_reply());
    assert_eq!(refusing.charges(), vec![written.clone()]);
    assert_eq!(balance(&runtime, &alice.owner), rev(1_000));
    assert_eq!(balance(&runtime, &escrow), RevAmount::ZERO);

    let paying = RecordingMeter::new(&store, StoreCharge::Paid);
    let paid = bond::handle_metered(
        Some(store),
        &paying,
        "delegate",
        &argument,
        &signers,
        b"call",
        None,
    )
    .await
    .expect("the meter does not fail")
    .expect("delegate is a command of rho:rev:bond");
    let (ok, receipt) = either(&paid);
    assert!(ok);
    assert_eq!(
        delegation_receipt_key(&receipt),
        Ok((alice.pk.bytes.to_vec(), validator.pk.bytes.to_vec()))
    );
    assert_eq!(paying.charges(), vec![written]);
    assert_eq!(balance(&runtime, &alice.owner), rev(700));
    assert_eq!(balance(&runtime, &escrow), rev(300));
}
