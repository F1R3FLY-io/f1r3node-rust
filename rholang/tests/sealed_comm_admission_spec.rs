// Pins where a cross-deploy send to a receive wrapped in the outer seal
// of the normative form, {% for (...) { ... } %}[s], is refused. The gate
// is the seal check `admits_comm` (accounting/rev_stack/seal.rs), reached
// from the matcher's `check_commit` (matcher/match.rs), NOT rule A1's
// "a search a send starts must use that send" and NOT the where-guard.
// `admits_comm` calls `holds_comm`, which asks the sending deploy's meter
// to hold the COMM's `comm_needs` on the sealed receive's firing wallet;
// a gated wallet that cannot cover the receive's bound makes the hold
// fail, so no COMM is made. The receive without the membrane has no seal
// record, its comm_needs are trivial, and the same send is taken.

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const ALICE: [u8; 65] = [4; 65];
const BOB: [u8; 65] = [7; 65];

// Gates every seal record; each wallet holds `per_wallet`.
struct Gate {
    per_wallet: RevAmount,
}

impl Funding for Gate {
    fn gates(&self, _record: &SealRecord) -> bool { true }

    fn limit(&self, _wallet: &WalletOwner) -> RevAmount { self.per_wallet }
}

fn env(key: &[u8]) -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn deploy(
    runtime: &RhoRuntimeImpl,
    source: &str,
    deployer: &[u8],
    seed: u8,
    price: u64,
    phlo_limit: u64,
    meter: Arc<MembraneMeter>,
) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(deployer),
            deploy_id: vec![seed],
            cosigners: vec![],
            phlo_price: price,
            phlo_limit,
        })
        .await;
    runtime.set_funding(Some(meter));
    let result = runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "sealed comm admission spec".to_string()),
            env(deployer),
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .expect("evaluation runs");
    assert!(
        result.errors.is_empty(),
        "deploy {seed}: {:?}",
        result.errors
    );
}

async fn fired(runtime: &RhoRuntimeImpl) -> usize {
    runtime
        .get_data(&RhoString::create_par("fired".to_string()))
        .await
        .len()
}

// Both wallets hold a billion: enough for any send-side comm_need here.
fn funded() -> Arc<MembraneMeter> {
    MembraneMeter::play(Arc::new(Gate {
        per_wallet: RevAmount::from_u64(1_000_000_000),
    }))
}

// A send-side bound small enough for `funded`, and a sealed-receive bound
// larger than any wallet, so only the receive-side need of a sealed COMM
// exceeds the wallet.
const SMALL_LIMIT: u64 = 10_000;
const HUGE_LIMIT: u64 = 1_000_000_000_000;

// The outer seal of the normative form around the whole receive.
const SEALED: &str =
    r#"new d(`rho:system:deployerId`) in { {% for (@x <- @"c") { @"fired"!(x) } %}[d] }"#;
// The same receive without the membrane.
const PLAIN: &str = r#"for (@x <- @"c") { @"fired"!(x) }"#;
const SEND: &str = r#"@"c"!(1)"#;

async fn in_runtime<F, Fut>(f: F)
where
    F: FnOnce(RhoRuntimeImpl) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    with_runtime("sealed-comm-", |runtime| async move {
        runtime.set_seal_records(true);
        f(runtime).await
    })
    .await
}

#[tokio::test]
async fn a_plain_cross_deploy_comm_is_admitted_when_both_wallets_cover_their_needs() {
    in_runtime(|runtime| async move {
        deploy(&runtime, PLAIN, &ALICE, 1, 1, SMALL_LIMIT, funded()).await;
        deploy(&runtime, SEND, &BOB, 2, 1, SMALL_LIMIT, funded()).await;
        assert_eq!(
            fired(&runtime).await,
            1,
            "an unsealed cross-deploy COMM is admitted"
        );
    })
    .await;
}

#[tokio::test]
async fn a_sealed_whole_receive_refuses_the_same_send_when_its_bound_exceeds_its_wallet() {
    in_runtime(|runtime| async move {
        // The only change from the plain test is the membrane and the
        // receive's bound: its receive-side comm_need is HUGE_LIMIT, over
        // the wallet, so admits_comm's hold fails and no COMM is made.
        deploy(&runtime, SEALED, &ALICE, 1, 1, HUGE_LIMIT, funded()).await;
        deploy(&runtime, SEND, &BOB, 2, 1, SMALL_LIMIT, funded()).await;
        assert_eq!(fired(&runtime).await, 0, "the sealed receive takes no send");
        assert_eq!(
            runtime
                .get_data(&RhoString::create_par("c".to_string()))
                .await
                .len(),
            1,
            "the send waits on the channel"
        );
    })
    .await;
}

#[tokio::test]
async fn a_sealed_whole_receive_within_its_bound_takes_the_send() {
    in_runtime(|runtime| async move {
        // Same membrane, but a bound the wallet covers: the COMM is held
        // and made. Isolates the gate as the priced hold in admits_comm.
        deploy(&runtime, SEALED, &ALICE, 1, 1, SMALL_LIMIT, funded()).await;
        deploy(&runtime, SEND, &BOB, 2, 1, SMALL_LIMIT, funded()).await;
        assert_eq!(
            fired(&runtime).await,
            1,
            "a sealed COMM within its bound is admitted"
        );
    })
    .await;
}

#[tokio::test]
async fn at_price_zero_the_sealed_receive_takes_the_send_whatever_its_bound() {
    in_runtime(|runtime| async move {
        deploy(&runtime, SEALED, &ALICE, 1, 0, HUGE_LIMIT, funded()).await;
        deploy(&runtime, SEND, &BOB, 2, 0, HUGE_LIMIT, funded()).await;
        assert_eq!(
            fired(&runtime).await,
            1,
            "a price-zero sealed COMM is admitted"
        );
    })
    .await;
}
