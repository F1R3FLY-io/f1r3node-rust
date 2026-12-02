use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{CostSignature, GDeployerId, GUnforgeable, Par};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::u256::U256;

use super::*;
use crate::rust::interpreter::accounting::costs::Cost;
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
use crate::rust::interpreter::accounting::rev_stack::bond::bond_balance;
use crate::rust::interpreter::accounting::rev_stack::region::signature_owner;
use crate::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, HotStoreCells, RevAmount, RevStacks, TokenKind, WalletOwner,
};
use crate::rust::interpreter::accounting::{funding_sig_single, principal_ground_v61, Sig};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use crate::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
use crate::rust::interpreter::system_processes::{DeployAuthority, DeployData};
use crate::rust::interpreter::test_utils::resources::create_v6_runtimes;
use crate::rust::interpreter::util::vault_address::VaultAddress;

const ALICE: [u8; 65] = [4; 65];
const BOB: [u8; 65] = [9; 65];
const ZED: [u8; 65] = [6; 65];
const PRICE: u64 = 5;
const FUNDED: u64 = u64::MAX / 4;
const DEPOSIT: u64 = 1_000;

fn deployer_env(key: &[u8]) -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

fn owner(key: &[u8]) -> WalletOwner {
    WalletOwner::from_public_key(&PublicKey::from_bytes(key)).expect("a wallet of the key")
}

fn signer(key: &[u8]) -> Sig { funding_sig_single(&principal_ground_v61(key)) }

fn custody_of(owner: &WalletOwner) -> Option<[u8; 32]> { wallet_channel_id(owner).try_into().ok() }

fn wallet_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = custody_of(&signature_owner(signature).ok()?)?;
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

fn binding(running: &Sig) -> Arc<OwnerFundingBinding> {
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = [ALICE, BOB, ZED]
        .iter()
        .map(|key| {
            (
                custody_of(&owner(key)).expect("a 32-byte custody"),
                OwnerTableEntry {
                    budget: U256::from_u64(FUNDED),
                    funded: false,
                },
            )
        })
        .collect();
    entries.sort_by_key(|(custody, _)| *custody);
    let room = entries.len();
    Arc::new(OwnerFundingBinding::new(
        [running.lane_hash()].into_iter().collect(),
        wallet_purse,
        OwnerTable::new(entries, room).expect("distinct custody keys"),
    ))
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().expect("the hot store"))
}

fn balance(runtime: &RhoRuntimeImpl, owner: &WalletOwner) -> RevAmount {
    stacks(runtime).balance(owner).expect("a balance")
}

async fn funded_runtime(keys: &[[u8; 65]]) -> RhoRuntimeImpl {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (runtime, _, _) = create_v6_runtimes(stores, false).await;
    for key in keys {
        stacks(&runtime)
            .deposit(&owner(key), RevAmount::from_u64(DEPOSIT))
            .expect("a deposit");
    }
    runtime
}

async fn run(
    runtime: &mut RhoRuntimeImpl,
    key: &[u8],
    envelope: u8,
    source: &str,
) -> Vec<InterpreterError> {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            authority: DeployAuthority::Legacy(PublicKey::from_bytes(key)),
            deploy_id: vec![envelope; 4],
        })
        .await;
    let running = signer(key);
    runtime
        .cost
        .set_deploy_signature_funded(&[envelope; 4], running.clone());
    runtime
        .evaluate_with_native_phlo(
            source,
            deployer_env(key),
            Blake2b512Random::create_from_bytes(&[envelope; 32]),
            None,
            priced_config(1_000_000, [1; 4], PRICE).with_owner_funding(binding(&running)),
        )
        .await
        .expect("the native evaluation runs")
        .errors
}

async fn evaluate_as_system(runtime: &mut RhoRuntimeImpl, deploy: &[u8], term: &str) {
    runtime.cost.set_deploy_signature_funded(deploy, Sig::Unit);
    let evaluation = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
        )
        .await
        .expect("the system evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
}

fn published(runtime: &RhoRuntimeImpl, channel: &str) -> WalletOwner {
    let data = runtime
        .reducer
        .space
        .hot_store()
        .expect("the hot store")
        .get_data(&RhoString::create_par(channel.to_string()));
    let datum = data
        .first()
        .unwrap_or_else(|| panic!("a datum on {channel}"));
    let name = match datum.a.pars[0].bundles.as_slice() {
        [bundle] => bundle.body.clone().expect("a bundle body"),
        _ => datum.a.pars[0].clone(),
    };
    match &name.unforgeables[0].unf_instance {
        Some(UnfInstance::GPrivateBody(private)) => WalletOwner::Unforgeable(private.id.clone()),
        other => panic!("an unforgeable name on {channel}, not {other:?}"),
    }
}

async fn native_reply(runtime: &RhoRuntimeImpl) -> Option<bool> {
    let data = runtime
        .get_data(&RhoString::create_par("native".to_string()))
        .await;
    let (ok, _) = RhoTuple2::unapply(&data.first()?.a.pars[0])?;
    RhoBoolean::unapply(&ok)
}

async fn waiting_on(runtime: &RhoRuntimeImpl, channel: &str) -> usize {
    runtime
        .get_continuations(vec![RhoString::create_par(channel.to_string())])
        .await
        .len()
}

async fn data_on(runtime: &RhoRuntimeImpl, channel: &str) -> usize {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .len()
}

struct Expect {
    alice: u64,
    bob: u64,
    slot: u64,
    bonded: u64,
    refused: bool,
}

fn paid(alice: u64, bob: u64, slot: u64, bonded: u64) -> Expect {
    Expect {
        alice,
        bob,
        slot,
        bonded,
        refused: false,
    }
}

fn payloads() -> Vec<(&'static str, String, Expect)> {
    let bob = VaultAddress::from_public_key(&PublicKey::from_bytes(&BOB))
        .expect("the address of Bob")
        .to_base58();
    vec![
        (
            "owner seal",
            "{% slot :: () %}[a]".to_string(),
            paid(999, 1_000, 1, 0),
        ),
        ("foreign seal", "{% slot :: () %}[b]".to_string(), Expect {
            refused: true,
            ..paid(1_000, 1_000, 0, 0)
        }),
        (
            "bare stack",
            "slot :: ()".to_string(),
            paid(999, 1_000, 1, 0),
        ),
        (
            "kind mint",
            "{% slot :: () %}[k]".to_string(),
            paid(1_000, 1_000, 0, 0),
        ),
        (
            "wallet",
            format!(
                r#"new w(`rho:rev:wallet`) in {{ w!("transfer", (*a, "{bob}", 100), "native") }}"#
            ),
            paid(900, 1_100, 0, 0),
        ),
        (
            "bond",
            r#"new b(`rho:rev:bond`) in { b!("bond", (*a, 100), "native") }"#.to_string(),
            paid(900, 1_000, 0, 100),
        ),
    ]
}

async fn route(contract: &str, deliveries: &[&str]) {
    let payloads = payloads();
    let mut wrong = Vec::with_capacity(payloads.len());
    for (name, payload, expect) in payloads {
        let mut runtime = funded_runtime(&[ALICE, BOB]).await;
        let setup = format!(r#"new d(`rho:system:deployerId`) in {{ @"aid"!(*d) | {contract} }}"#);
        let installed = run(&mut runtime, &ALICE, 1, &setup).await;
        assert!(
            installed.is_empty(),
            "{name}: the contract of Alice: {installed:?}"
        );
        let mut errors = Vec::new();
        for (index, delivery) in deliveries.iter().enumerate() {
            let source = match index {
                0 => format!(
                    r#"new slot, k, b(`rho:system:deployerId`) in {{
                        @"slot"!(*slot) | @"kind"!(bundle0{{*k}}) |
                        for (a <<- @"aid") {{ {} }}
                    }}"#,
                    delivery.replace("PAYLOAD", &payload)
                ),
                _ => delivery.to_string(),
            };
            let envelope = 2 + u8::try_from(index).expect("a short route");
            errors.extend(run(&mut runtime, &BOB, envelope, &source).await);
        }
        let refused = errors.iter().any(
            |error| matches!(error, InterpreterError::ReduceError(m) if m.contains("signers")),
        );
        let slot = published(&runtime, "slot");
        let balances = (
            balance(&runtime, &owner(&ALICE)),
            balance(&runtime, &owner(&BOB)),
            balance(&runtime, &slot),
            bond_balance(
                Arc::new(HotStoreCells(
                    runtime.reducer.space.hot_store().expect("the hot store"),
                )),
                &ALICE,
            )
            .expect("the bond balance of Alice"),
        );
        let expected = (
            RevAmount::from_u64(expect.alice),
            RevAmount::from_u64(expect.bob),
            RevAmount::from_u64(expect.slot),
            RevAmount::from_u64(expect.bonded),
        );
        let mut misses = Vec::with_capacity(5);
        if balances != expected {
            misses.push(format!(
                "(alice, bob, slot, bonded) {balances:?}, expected {expected:?}"
            ));
        }
        if refused != expect.refused {
            misses.push(format!("refused {refused}, expected {}", expect.refused));
        }
        if !expect.refused && !errors.is_empty() {
            misses.push("errors, expected none".to_string());
        }
        if matches!(name, "wallet" | "bond") {
            let reply = native_reply(&runtime).await;
            if reply != Some(true) {
                misses.push(format!("native reply {reply:?}, expected Some(true)"));
            }
        }
        if name == "kind mint" {
            let WalletOwner::Unforgeable(id) = published(&runtime, "kind") else {
                panic!("a kind is an unforgeable name");
            };
            let kind = TokenKind::from_name(id).expect("a token kind");
            let minted = stacks(&runtime)
                .of_kind(&kind)
                .balance(&slot)
                .expect("a kind balance");
            if minted != RevAmount::from_u64(1) {
                misses.push(format!("kind units at the slot {minted:?}, expected 1"));
            }
        }
        if !misses.is_empty() {
            wrong.push(format!("{name}: {}; errors {errors:?}", misses.join("; ")));
        }
    }
    assert!(
        wrong.is_empty(),
        "Bob's data runs under the membrane of Alice's contract: it pays from Alice and is \
         checked against Alice (F:305, F:306, F:307); the payloads that differ: {wrong:#?}"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 1: a received name
// that the contract drops, seal_record_spec.rs@3c5d4fe4c:407-410).
#[tokio::test]
async fn route_drop_of_a_received_name() {
    route(r#"for (p <= @"r") { *p }"#, &[r#"@"r"!(PAYLOAD)"#]).await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 2: a received
// process variable, seal_record_spec.rs@3c5d4fe4c:412-415).
#[tokio::test]
async fn route_a_received_process_variable() {
    route(r#"for (@p <= @"r") { p }"#, &[r#"@"r"!(PAYLOAD)"#]).await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 3: a method result
// that runs as a process, seal_record_spec.rs@3c5d4fe4c:417-420).
#[tokio::test]
async fn route_a_method_result_run_as_a_process() {
    route(r#"for (@l <= @"r") { l.nth(0) }"#, &[r#"@"r"!([PAYLOAD])"#]).await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 4: a received value
// in a stored continuation that fires later, seal_record_spec.rs@3c5d4fe4c:422-429).
#[tokio::test]
async fn route_a_received_value_in_a_stored_continuation_that_fires_later() {
    route(r#"for (@p <= @"r") { for (_ <- @"go") { p } }"#, &[
        r#"@"r"!(PAYLOAD)"#,
        r#"@"go"!(0)"#,
    ])
    .await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 5: data that comes
// back out of the tuple space, seal_record_spec.rs@3c5d4fe4c:431-438).
#[tokio::test]
async fn route_data_that_comes_back_out_of_the_tuplespace() {
    route(r#"for (_ <= @"go") { for (@q <<- @"store") { q } }"#, &[
        r#"@"store"!(PAYLOAD)"#,
        r#"@"go"!(0)"#,
    ])
    .await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 6: a persistent
// send, seal_record_spec.rs@3c5d4fe4c:440-443).
#[tokio::test]
async fn route_a_persistent_send() {
    route(r#"for (@p <- @"r") { p }"#, &[r#"@"r"!!(PAYLOAD)"#]).await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 7: a match binding,
// seal_record_spec.rs@3c5d4fe4c:445-451).
#[tokio::test]
async fn route_a_match_binding() {
    route(r#"for (@m <= @"r") { match m { x => x } }"#, &[
        r#"@"r"!(PAYLOAD)"#,
    ])
    .await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 8: a received
// process inside the owner's own region, seal_record_spec.rs@3c5d4fe4c:453-456).
#[tokio::test]
async fn route_a_received_process_inside_the_owners_own_region() {
    route(r#"for (@p <= @"r") { {% p %}[d] }"#, &[r#"@"r"!(PAYLOAD)"#]).await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 9: new, if and
// bundle bodies, seal_record_spec.rs@3c5d4fe4c:458-465).
#[tokio::test]
async fn route_new_if_and_bundle_bodies() {
    route(
        r#"for (@p <= @"r") { new z in { if (true) { bundle0 { p } } else { Nil } } }"#,
        &[r#"@"r"!(PAYLOAD)"#],
    )
    .await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 10: a continuation
// that received data stores, seal_record_spec.rs@3c5d4fe4c:467-474).
#[tokio::test]
async fn route_a_continuation_stored_by_received_data() {
    route(r#"for (@p <= @"r") { p }"#, &[
        r#"@"r"!(for (_ <- @"go") { PAYLOAD })"#,
        r#"@"go"!(0)"#,
    ])
    .await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix, route 11: a received value
// in a stored contract body, seal_record_spec.rs@3c5d4fe4c:476-483).
#[tokio::test]
async fn route_a_received_value_in_a_stored_contract_body() {
    route(r#"for (@p <= @"r") { contract @"c"(_) = { p } }"#, &[
        r#"@"r"!(PAYLOAD)"#,
        r#"@"c"!(0)"#,
    ])
    .await;
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A8, the wallet part: a system body has no seal
// record, so a bare stack and a seal that names the sender, in code that it receives, are refused
// and draw nothing from the sender's wallet (F:308, change 4)).
#[tokio::test]
async fn a_stack_or_a_seal_in_code_that_a_system_body_receives_has_no_authority() {
    let cases = [
        (
            "bare stack",
            r#"for (slot <<- @"a8-slot") { @"a8-sys"!(slot :: ()) }"#,
        ),
        (
            "seal naming the sender",
            r#"new d(`rho:system:deployerId`) in {
                 for (slot <<- @"a8-slot") { @"a8-sys"!({% slot :: () %}[d]) }
               }"#,
        ),
    ];
    let mut wrong = Vec::with_capacity(cases.len());
    for (case, term) in cases {
        let mut runtime = funded_runtime(&[BOB]).await;
        evaluate_as_system(&mut runtime, b"a8-system", r#"for (p <= @"a8-sys") { *p }"#).await;
        let minted = run(
            &mut runtime,
            &BOB,
            1,
            r#"new slot in { @"a8-slot"!(*slot) }"#,
        )
        .await;
        assert!(minted.is_empty(), "{case}: the slot of Bob: {minted:?}");
        let slot = published(&runtime, "a8-slot");
        let errors = run(&mut runtime, &BOB, 2, term).await;
        let observed = (
            !errors.is_empty(),
            balance(&runtime, &owner(&BOB)),
            balance(&runtime, &slot),
        );
        let expected = (true, RevAmount::from_u64(DEPOSIT), RevAmount::from_u64(0));
        if observed != expected {
            wrong.push(format!(
                "{case}: (refused, Bob, slot) {observed:?}, expected {expected:?}; errors {errors:?}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "code without a seal record has no authority, for seals and for stacks (F:308): {wrong:#?}"
    );
}

const EITHER: &str = r#"
contract @"NAME"(@"map2", @a, @b, @f, return) = {
  match (a, b) {
    ((true, va), (true, vb)) => {
      new ret in {
        match f {
          { for (x, y, r <- fName) { _ } } => {
            f | fName!(va, vb, *ret) | for (@v <- ret) { return!((true, v)) }
          }
        }
      }
    }
  }
} |
contract @"NAME"(@"map2 <-", aCh, bCh, @f, return) = {
  for (@a <- aCh) { for (@b <- bCh) { @"NAME"!("map2", a, b, f, *return) } }
}
"#;

// Added by the ca-canary merge of 2026-12-01 (DR-146; K1, a guard: X's map2 function leaves a trap
// receive in a system body, and a third deployment Z fires it with a bare stack and with a seal
// that names Z; Z's wallet pays nothing for X's code, today because the trap runs for X and after
// the change because it has no authority (F:267, F:308)).
#[tokio::test]
async fn a_trap_that_received_code_leaves_in_a_system_body_never_draws_on_the_firing_wallet() {
    let traps = [
        (
            "bare stack",
            r#"new ret, slot in {
                 @"k1-either"!("map2", (true, 1), (true, 2),
                   for (@x, @y, r <- @"k1-f") { r!(y) | for (_ <- @"k1-trap") { slot :: () } },
                   *ret)
               }"#,
            r#"@"k1-trap"!(0)"#,
        ),
        (
            "seal naming Z",
            r#"new ret, slot in {
                 @"k1-either"!("map2", (true, 1), (true, 2),
                   for (@x, @y, r <- @"k1-f") {
                     r!(y) | for (z <- @"k1-trap") { {% slot :: () %}[z] }
                   },
                   *ret)
               }"#,
            r#"new d(`rho:system:deployerId`) in { @"k1-trap"!(*d) }"#,
        ),
    ];
    for (case, trap, spring) in traps {
        let mut runtime = funded_runtime(&[ALICE, ZED]).await;
        evaluate_as_system(
            &mut runtime,
            b"k1-either",
            &EITHER.replace("NAME", "k1-either"),
        )
        .await;
        let installed = run(&mut runtime, &ALICE, 1, trap).await;
        assert!(installed.is_empty(), "{case}: the call of X: {installed:?}");
        assert_eq!(
            waiting_on(&runtime, "k1-trap").await,
            1,
            "{case}: X's function leaves the trap"
        );
        let fired = run(&mut runtime, &ZED, 2, spring).await;
        assert_eq!(
            waiting_on(&runtime, "k1-trap").await,
            0,
            "{case}: Z fires the trap: {fired:?}"
        );
        assert_eq!(
            balance(&runtime, &owner(&ZED)),
            RevAmount::from_u64(DEPOSIT),
            "{case}: Z's wallet pays nothing for X's code; errors of Z's run {fired:?}"
        );
    }
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; K1, a guard: X puts its function into the
// "map2 <-" chain (Either.rho:100-106) and feeds one channel, and a third deployment Z feeds the
// other, with a bare stack and with a seal that names Z in the function; Z's wallet pays nothing
// for X's code, today because the function runs for X and after the change because it has no
// authority (F:267, F:308)).
#[tokio::test]
async fn a_map2_chain_that_a_third_deployment_feeds_never_draws_on_its_wallet() {
    let chains = [
        (
            "bare stack",
            r#"new slot in {
                 @"k1c-either"!("map2 <-", "k1c-a", "k1c-b",
                   for (@x, @y, r <- @"k1c-f") { r!(y) | slot :: () }, "k1c-ret") |
                 @"k1c-b"!((true, 2))
               }"#,
            r#"@"k1c-a"!((true, 1))"#,
        ),
        (
            "seal naming Z",
            r#"new slot in {
                 @"k1c-either"!("map2 <-", "k1c-a", "k1c-b",
                   for (z, @y, r <- @"k1c-f") { r!(y) | {% slot :: () %}[z] }, "k1c-ret") |
                 @"k1c-b"!((true, 2))
               }"#,
            r#"new d(`rho:system:deployerId`) in { @"k1c-a"!((true, *d)) }"#,
        ),
    ];
    for (case, chain, feed) in chains {
        let mut runtime = funded_runtime(&[ALICE, ZED]).await;
        evaluate_as_system(
            &mut runtime,
            b"k1c-either",
            &EITHER.replace("NAME", "k1c-either"),
        )
        .await;
        let installed = run(&mut runtime, &ALICE, 1, chain).await;
        assert!(
            installed.is_empty(),
            "{case}: the chain of X: {installed:?}"
        );
        assert_eq!(
            (
                waiting_on(&runtime, "k1c-a").await,
                data_on(&runtime, "k1c-b").await
            ),
            (1, 1),
            "{case}: the chain waits for Z, with X's value"
        );
        let fed = run(&mut runtime, &ZED, 2, feed).await;
        assert_eq!(
            (
                waiting_on(&runtime, "k1c-a").await,
                data_on(&runtime, "k1c-b").await
            ),
            (0, 0),
            "{case}: Z's value completes the chain: {fed:?}"
        );
        assert_eq!(
            balance(&runtime, &owner(&ZED)),
            RevAmount::from_u64(DEPOSIT),
            "{case}: Z's wallet pays nothing for X's code; errors of Z's run {fed:?}"
        );
    }
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; K3, a guard: a system body has no seal record,
// so its code has no signers, but a seal component that is an unforgeable name still passes the
// owner check (`held_or_signed`); on the same route a seal that names a wallet is refused (F:172,
// F:308)).
#[tokio::test]
async fn an_unforgeable_seal_in_code_that_a_system_body_receives_still_passes() {
    let refused = |errors: &[InterpreterError]| {
        errors.iter().any(|error| {
            matches!(error, InterpreterError::ReduceError(message) if message.contains("signers"))
        })
    };
    let mut runtime = funded_runtime(&[BOB, ZED]).await;
    evaluate_as_system(&mut runtime, b"k3-system", r#"for (p <= @"k3-sys") { *p }"#).await;
    let unforgeable = run(
        &mut runtime,
        &BOB,
        1,
        r#"new u in { @"k3-sys"!({% Nil %}[u]) }"#,
    )
    .await;
    let published = run(
        &mut runtime,
        &ZED,
        2,
        r#"new d(`rho:system:deployerId`) in { @"k3-zed"!(*d) }"#,
    )
    .await;
    assert!(published.is_empty(), "the name of Zed: {published:?}");
    let wallet = run(
        &mut runtime,
        &BOB,
        3,
        r#"for (z <<- @"k3-zed") { @"k3-sys"!({% Nil %}[z]) }"#,
    )
    .await;
    let observed = (
        unforgeable.is_empty(),
        refused(&wallet),
        data_on(&runtime, "k3-sys").await,
        waiting_on(&runtime, "k3-sys").await,
    );
    assert_eq!(
        observed,
        (true, true, 0, 1),
        "in a system body an unforgeable seal passes and a wallet seal is refused (F:172, F:308); \
         errors of the unforgeable seal {unforgeable:?}, of the wallet seal {wallet:?}"
    );
}
