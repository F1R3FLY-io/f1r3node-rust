use casper::rust::genesis::contracts::standard_deploys;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::normalizer_env::with_deployer_id;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::costs::Cost;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, P2-03): the runtime
// registers `rho:rev:wallet` through its definition, the wallet replies with a `BigInt` balance,
// the branch's deploy data names its authority, and amounts are U256. The replaced lines were
// `use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString, RhoTuple2};` and
// `use rholang::rust::interpreter::system_processes::DeployData;`.
use rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition;
use rholang::rust::interpreter::accounting::rev_stack::{RevStacks, WalletOwner};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R10): only
// the two retired transfer tests used `RhoBigInt`, `RhoBoolean` and `RhoTuple2`. It was:
// use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoString, RhoTuple2};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the facade tests read
// the refusal pairs and the BigInt balances of the facade. It was:
// use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoString, RhoTuple2};
use rholang::rust::interpreter::system_processes::{DeployAuthority, DeployData};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::u256::U256;

const REGISTRY: &str = include_str!("../../../src/main/resources/Registry.rho");
const SYSTEM_VAULT_V6: &str = include_str!("../../../src/main/resources/SystemVaultV6.rho");

struct Key {
    pk: PublicKey,
    owner: WalletOwner,
    address: String,
}

fn key() -> Key {
    let (_, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    Key { pk, owner, address }
}

fn phlo() -> Cost { Cost::create(i64::MAX, "system vault v6".to_string()) }

fn rand(seed: u64) -> Blake2b512Random { Blake2b512Random::create_from_bytes(&seed.to_be_bytes()) }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): a wallet amount is a U256.
fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

async fn eval(runtime: &RhoRuntimeImpl, signer: &Key, term: &str, seed: u64) {
    let result = runtime
        .evaluate(term, phlo(), with_deployer_id(&signer.pk), rand(seed))
        .await
        .unwrap();
    assert!(result.errors.is_empty(), "{:?}", result.errors);
}

async fn eval_signed(runtime: &RhoRuntimeImpl, signer: &Key, term: &str, seed: u64) {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6, plan E.1): the branch's deploy
    // data names the deploy's authority and has no cosigner, price or limit field. The replaced
    // lines were `deployer_id: signer.pk.clone(),`, `cosigners: Vec::new(),`, `phlo_price: 0,` and
    // `phlo_limit: 0,`.
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            authority: DeployAuthority::Legacy(signer.pk.clone()),
            deploy_id: seed.to_be_bytes().to_vec(),
        })
        .await;
    eval(runtime, signer, term, seed).await;
}

fn system_key(private_key_hex: &str) -> Key {
    let sk = PrivateKey::from_bytes(&hex::decode(private_key_hex).unwrap());
    let pk = Secp256k1.to_public(&sk);
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    Key { pk, owner, address }
}

async fn runtime_with_facade() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): a protocol-6 runtime
    // registers `rho:rev:wallet` through its definition. The replaced line was
    // `let (runtime, _, _) = create_runtimes(store, true, &mut Vec::new()).await;`.
    let (runtime, _, _) = create_runtimes(store, true, &mut vec![rev_wallet_definition()]).await;
    let registry = system_key(standard_deploys::REGISTRY_PK);
    eval(&runtime, &registry, REGISTRY, 1).await;
    let vault = system_key(standard_deploys::SYSTEM_VAULT_PK);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6, step 5 of the merge
    // plan): the branch's deploy data names the deploy's authority, and the merged rholang has no
    // seal records; the branch meter of step 5 takes their place. The replaced lines were
    // `deployer_id: vault.pk.clone(),`, `cosigners: Vec::new(),`, `phlo_price: 0,`,
    // `phlo_limit: 0,` and:
    // runtime.set_seal_records(true);
    runtime
        .set_deploy_data(DeployData {
            timestamp: standard_deploys::SYSTEM_VAULT_TIMESTAMP,
            authority: DeployAuthority::Legacy(vault.pk.clone()),
            deploy_id: vec![2],
        })
        .await;
    eval(&runtime, &vault, SYSTEM_VAULT_V6, 2).await;
    runtime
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R10): only
// the two retired transfer tests used this item. It was:
// fn either(par: &Par) -> (bool, Par) {
//     let (flag, value) = RhoTuple2::unapply(par).unwrap();
//     (RhoBoolean::unapply(&flag).unwrap(), value)
// }

fn with_system_vault(body: &str) -> String {
    format!(
        r#"new rl(`rho:registry:lookup`), deployerId(`rho:system:deployerId`), svCh in {{
             rl!(`rho:vault:system`, *svCh) |
             for (@(_, SystemVault) <- svCh) {{ {body} }}
           }}"#
    )
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R10): only
// the two retired transfer tests used this item. It was:
// fn transfer(to: &str, amount: i64, out: &str) -> String {
//     format!(
//         r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`) in {{
//              w!("transfer", (*deployerId, "{to}", {amount}), "{out}")
//            }}"#
//     )
// }

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented test
// `a_native_transfer_shows_in_the_facades_balance`, which needed Greg's seal records, which are not
// adopted; the ruling on R10 retired it. This merge had changed its amounts to U256 and its balance
// reply to a BigInt, and it had removed the suffix `_under_seal_records` from its name. Restore the
// test as ca-canary had it:
// git show 3c5d4fe4c:casper/tests/util/rholang/system_vault_v6_test.rs | sed -n '126,158p'

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G6): the commented test
// `a_native_overdraft_is_refused`, which needed Greg's seal records, which are not adopted; the
// ruling on R10 retired it. This merge had changed its amounts to U256 and had removed the suffix
// `_under_seal_records` from its name. Restore the test as ca-canary had it:
// git show 3c5d4fe4c:casper/tests/util/rholang/system_vault_v6_test.rs | sed -n '160,170p'

// Retired by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the facade answers a
// vault transfer with a refusal, and the_facade_refuses_a_transfer_and_moves_nothing replaces this
// test (lane J design sections 5.1 and 6.4). Its call, a `transfer` sent to SystemVault itself,
// still gets no answer, because the facade answers `transfer` only on a vault, as the legacy API
// does. This merge had changed its amounts to U256 (`rev(1_000)` and `U256::ZERO`). Restore the
// test the_facade_has_no_transfer from:
// git show 3c5d4fe4c:casper/tests/util/rholang/system_vault_v6_test.rs

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
const VAULT_TRANSFER_REFUSAL: &str = "A vault transfer is not available on protocol 6. Move REV with rho:rev:wallet at the top level of your own deployment (decision 70).";

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
const AUTHORIZATION_KEY_REFUSAL: &str = "An authorization key is not available on protocol 6. Move REV with rho:rev:wallet at the top level of your own deployment (decision 70).";

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the flag and the message
// of a refusal.
fn refusal(reply: &Par) -> (bool, String) {
    let (flag, message) = RhoTuple2::unapply(reply).expect("a facade reply is a pair");
    (
        RhoBoolean::unapply(&flag).expect("the first item of a facade reply is a Boolean"),
        RhoString::unapply(&message).expect("a refusal carries a message"),
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_facade_refuses_a_transfer_and_moves_nothing() {
    let runtime = runtime_with_facade().await;
    let (alice, bob) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(1_000))
        .expect("the deposit lands");
    let call = with_system_vault(&format!(
        r#"new vaultCh in {{
             @SystemVault!("findOrCreate", "{}", *vaultCh) |
             for (@(true, vault) <- vaultCh) {{
               @vault!("transfer", "{}", 100, *deployerId, "out")
             }}
           }}"#,
        alice.address, bob.address
    ));
    eval_signed(&runtime, &alice, &call, 10).await;
    let replies = take(&runtime, "out").await;
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(
        refusal(&replies[0]),
        (false, VAULT_TRANSFER_REFUSAL.to_string())
    );
    assert_eq!(
        stacks(&runtime)
            .balance(&alice.owner)
            .expect("the payer's balance reads"),
        rev(1_000)
    );
    assert_eq!(
        stacks(&runtime)
            .balance(&bob.owner)
            .expect("the payee's balance reads"),
        U256::ZERO
    );
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_facade_finds_or_creates_a_vault_that_reads_its_balance() {
    let runtime = runtime_with_facade().await;
    let (alice, bob) = (key(), key());
    stacks(&runtime)
        .deposit(&alice.owner, rev(250))
        .expect("the deposit lands");
    let call = with_system_vault(&format!(
        r#"new aliceCh, bobCh in {{
             @SystemVault!("findOrCreate", "{}", *aliceCh) |
             @SystemVault!("findOrCreate", "{}", *bobCh) |
             for (@(true, vault) <- aliceCh) {{
               @"aliceVault"!(vault) |
               @vault!("balance", "aliceBalance")
             }} |
             for (@(true, vault) <- bobCh) {{ @vault!("balance", "bobBalance") }}
           }}"#,
        alice.address, bob.address
    ));
    eval_signed(&runtime, &alice, &call, 10).await;
    let vaults = take(&runtime, "aliceVault").await;
    assert_eq!(vaults.len(), 1, "{vaults:?}");
    assert_eq!(vaults[0].bundles.len(), 1, "a vault is a bundle");
    let mut replies = take(&runtime, "aliceBalance").await;
    replies.extend(take(&runtime, "bobBalance").await);
    let balances: Vec<Option<BigInt>> = replies.iter().map(RhoBigInt::unapply).collect();
    assert_eq!(balances, vec![
        Some(BigInt::from(250)),
        Some(BigInt::from(0))
    ]);
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_facade_refuses_the_authorization_keys() {
    let runtime = runtime_with_facade().await;
    let alice = key();
    let call = with_system_vault(
        r#"new seed in {
             @SystemVault!("deployerAuthKey", *deployerId, "deployerKey") |
             @SystemVault!("unforgeableAuthKey", *seed, "unforgeableKey")
           }"#,
    );
    eval_signed(&runtime, &alice, &call, 10).await;
    for channel in ["deployerKey", "unforgeableKey"] {
        let replies = take(&runtime, channel).await;
        assert_eq!(replies.len(), 1, "{channel}: {replies:?}");
        assert_eq!(
            refusal(&replies[0]),
            (false, AUTHORIZATION_KEY_REFUSAL.to_string()),
            "{channel}"
        );
    }
}
