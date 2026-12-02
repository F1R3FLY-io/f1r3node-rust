//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): the public κ entry point
//! of record tags 16 and 20 (S5). For one envelope it gives the usage that the native meter of
//! play recorded: the whole usage without owner funding, and with owner funding the client
//! usage, which the bound counts. The Compute dimension goes to tag 16 and the byte dimensions
//! go to tag 20.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::CostSignature;
use models::rust::phlo_schedule::PhloGenesisPolicy;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

use super::*;
use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, sig_to_cost_signature,
};
use crate::rust::interpreter::accounting::native_phlo_rules::{
    native_kappa, NativeKappa, NativePhloRegionLimits,
};
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
use crate::rust::interpreter::accounting::phlo_controls::PhloScheduleBinding;
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::interpreter::EvaluateResult;
use crate::rust::interpreter::rho_runtime::RhoRuntimeImpl;
use crate::rust::interpreter::test_utils::resources::create_runtimes;

/// The region limits of `priced_config`.
const LIMITS: NativePhloRegionLimits = NativePhloRegionLimits {
    regions: 1000,
    encoded_authority_bytes: 10_000_000,
};

/// The price of every run of these tests.
const PRICE: u64 = 5;

/// One envelope with one COMM between two processes of its signer.
const ENVELOPE: &str = r#"@"kappa"!(1) | for (_ <- @"kappa") { Nil }"#;

fn client() -> Sig { Sig::Ground(vec![0x51]) }

/// The signer that stores the owner's process. It co-signs the owner, so it may seal with it.
fn storer() -> Sig {
    Sig::And(
        Box::new(Sig::Ground(vec![0x52])),
        Box::new(Sig::Ground(canon_ground("owner"))),
    )
}

/// The signature that the surface signature `[ owner ]` gives.
fn owner() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(canon_ground("owner"))).expect("a ground signature")
}

/// Each signature is one purse, whose custody is the lane of the signature.
fn single_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

/// A binding whose client lane is the lane of `client()` and whose table lists the owner with
/// a budget that pays every share of these tests.
fn owner_binding() -> Arc<OwnerFundingBinding> {
    let owner = owner();
    let custody = cost_signature_to_sig(&owner)
        .expect("a canonical signature")
        .lane_hash();
    Arc::new(OwnerFundingBinding::new(
        BTreeSet::from([client().lane_hash()]),
        single_purse,
        OwnerTable::new(
            vec![(custody, OwnerTableEntry {
                budget: U256::from_u64(u64::MAX / 4),
                funded: false,
            })],
            1,
        )
        .expect("one custody key"),
    ))
}

async fn fresh_runtime() -> RhoRuntimeImpl {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
}

/// Plays `term` natively as the deployment `deploy` of `signer`, with `weights` at `PRICE` and
/// the owner funding `owners` when it is set.
async fn play(
    runtime: &mut RhoRuntimeImpl,
    deploy: &[u8],
    signer: Sig,
    weights: [u64; 4],
    owners: Option<Arc<OwnerFundingBinding>>,
    term: &str,
) -> EvaluateResult {
    runtime.cost.set_deploy_signature_funded(deploy, signer);
    let config = priced_config(1_000_000, weights, PRICE);
    let config = match owners {
        Some(owners) => config.with_owner_funding(owners),
        None => config,
    };
    let evaluation = runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
            None,
            config,
        )
        .await
        .expect("the native evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    evaluation
}

/// The κ of `evaluation` with the meter of `weights` at `PRICE`, which play used.
fn kappa(
    evaluation: &EvaluateResult,
    weights: [u64; 4],
    owners: Option<&OwnerFundingBinding>,
) -> NativeKappa {
    let descriptor = native_schedule(weights, PRICE);
    let schedule = PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS)
        .expect("a schedule binding");
    native_kappa(&schedule, &evaluation.byte_observations, LIMITS, owners)
        .expect("the κ of the run")
}

/// The usage and the client usage that the native meter of the last run recorded.
fn recorded(runtime: &RhoRuntimeImpl) -> (u64, u64) {
    let state = runtime
        .cost
        .authority_state
        .lock()
        .expect("authority state");
    let native = state.native.as_ref().expect("the native state of the run");
    (native.reservation.used(), native.reservation.client_used())
}

/// Plays `ENVELOPE` with `weights` on a fresh runtime and gives its κ and the usage that the
/// meter recorded, after checking that they agree.
async fn envelope_kappa(weights: [u64; 4]) -> (NativeKappa, u64) {
    let mut runtime = fresh_runtime().await;
    let evaluation = play(
        &mut runtime,
        b"kappa run",
        client(),
        weights,
        None,
        ENVELOPE,
    )
    .await;
    let measured = kappa(&evaluation, weights, None);
    let (used, client_used) = recorded(&runtime);
    assert_eq!(evaluation.native_phlo_usage, Some(used));
    assert_eq!(
        client_used, used,
        "without owner funding the client pays the whole usage"
    );
    assert_eq!(
        measured.total(),
        Some(used),
        "the κ with the weights {weights:?}"
    );
    (measured, used)
}

#[tokio::test]
async fn the_kappa_of_an_envelope_is_the_usage_that_the_native_meter_records() {
    let (whole, used) = envelope_kappa([1, 1, 1, 1]).await;
    let (comm, comm_used) = envelope_kappa([1, 0, 0, 0]).await;
    let (bytes, byte_used) = envelope_kappa([0, 1, 1, 1]).await;
    assert!(comm_used > 0 && byte_used > 0, "{comm_used} {byte_used}");
    assert_eq!(comm, NativeKappa {
        comm_phlo: comm_used,
        byte_phlo: 0,
    });
    assert_eq!(bytes, NativeKappa {
        comm_phlo: 0,
        byte_phlo: byte_used,
    });
    assert_eq!(
        whole,
        NativeKappa {
            comm_phlo: comm_used,
            byte_phlo: byte_used,
        },
        "the Compute dimension goes to tag 16 and the byte dimensions go to tag 20"
    );
    assert_eq!(Some(used), comm_used.checked_add(byte_used));
}

#[tokio::test]
async fn the_kappa_with_owner_funding_leaves_out_the_priced_owner_shares() {
    let mut runtime = fresh_runtime().await;
    play(
        &mut runtime,
        b"kappa store",
        storer(),
        [1; 4],
        None,
        r#"{% for (@n <- @"kappa-in") { Nil } %}[ owner ]"#,
    )
    .await;
    let binding = owner_binding();
    let evaluation = play(
        &mut runtime,
        b"kappa fire",
        client(),
        [1; 4],
        Some(Arc::clone(&binding)),
        r#"@"kappa-in"!(5)"#,
    )
    .await;
    let (used, client_used) = recorded(&runtime);
    assert_eq!(evaluation.native_phlo_usage, Some(used));
    let whole_kappa = kappa(&evaluation, [1; 4], None);
    let client_kappa = kappa(&evaluation, [1; 4], Some(&binding));
    assert_eq!(whole_kappa.total(), Some(used));
    assert_eq!(
        client_kappa.total(),
        Some(client_used),
        "the client κ is the usage that the bound counts"
    );
    assert!(
        client_used < used,
        "the owner pays its share of the COMM: {client_used} {used}"
    );
    assert!(
        client_kappa.comm_phlo < whole_kappa.comm_phlo,
        "the owner's COMM share leaves tag 16: {client_kappa:?} {whole_kappa:?}"
    );
}
