//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 6, request R-8): the reducer
//! arms the close turns of a close replay as the progress of its evaluation, so that a forged
//! close order stalls and the replay ends Differs instead of waiting forever (C1). Model 6.4
//! (`NativeCloseOrder.tla`, scenario `bothWays`): `ForgedOrderRejected` and `StallIsDiffers` on
//! the cyclic record and on a phantom id, `CloseReplayNoDeadlock` on the honest record; control
//! `NoProgressWord` (no stall is declared, so the forged replay waits forever).
//!
//! Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
//! Point 6): the close keeps no journal, so play and replay each collect the firings that finish
//! during the close (`RuntimeBudget::take_close_firings`), and the two collections agree (block
//! tag 22).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{CostSignature, GDeployerId, GUnforgeable, Par};
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::u256::U256;

use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, sig_to_cost_signature,
};
use crate::rust::interpreter::accounting::native_phlo_rules::{
    native_resource_compatibility_rule, NativeBudgetTraceLimits, NativePhloDimension,
    NativePhloRegionLimits,
};
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
use crate::rust::interpreter::accounting::phlo_controls::PhloScheduleBinding;
use crate::rust::interpreter::accounting::rev_stack::close_order::step_id;
use crate::rust::interpreter::accounting::rev_stack::{
    CloseChannelOrder, CloseHandle, CloseHolds, CloseOrder, CloseOrderError, CloseTurns, RevAmount,
    RevStackError, RevStacks, WalletOwner,
};
use crate::rust::interpreter::accounting::{principal_ground_v61, NativeRuntimeConfig, Sig};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use crate::rust::interpreter::test_utils::resources::create_runtimes;
use crate::rust::interpreter::util::evaluation_random;

const BOTH_WAYS: &str = r#"new x(`rho:system:deployerId`), y(`rho:system:cosignerId:0`) in {
    {% y :: () %}[ x ] | {% x :: () %}[ y ]
}"#;

const KEY_X: [u8; 65] = [4; 65];

const KEY_Y: [u8; 65] = [9; 65];

const BOTH_WAYS_TERMS: usize = 2;

const RANDOM_SEED: &[u8] = b"close order replay";

const BALANCE: u64 = 10;

const CALL_STEPS: u64 = 8;

const REPLAY_BOUND: Duration = Duration::from_secs(60);

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): a
/// close whose COMM fires a continuation that `x` sealed with the firing limit 5, with a datum
/// that `y` sent.
const CLOSE_FIRED: &str = r#"new x(`rho:system:deployerId`), y(`rho:system:cosignerId:0`) in {
    {% for (@v <- @"close-fired") { Nil } %}[ x ; 5 ] | {% @"close-fired"!(1) %}[ y ]
}"#;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
/// same close with a seal that declares no limit. The close has no signed limit to fill it with,
/// so its COMM starts no firing.
const CLOSE_UNLIMITED: &str = r#"new x(`rho:system:deployerId`), y(`rho:system:cosignerId:0`) in {
    {% for (@v <- @"close-fired") { Nil } %}[ x ] | {% @"close-fired"!(1) %}[ y ]
}"#;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
const CLOSE_FIRING_LIMIT: u64 = 5;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
/// fields of a firing of the close: `firing_id`, `payer`, `bound`, `charged` and `exhausted`.
type CloseFiringFields = ([u8; 32], Vec<[u8; 32]>, u64, u64, bool);

struct NoHold(CloseHandle);

impl CloseHolds for NoHold {
    fn hold(&self, _: &WalletOwner) -> Result<RevAmount, RevStackError> { Ok(RevAmount::ZERO) }

    fn close_order(&self) -> Option<CloseHandle> { Some(self.0.clone()) }
}

fn ground(key: &[u8]) -> Sig { Sig::Ground(principal_ground_v61(key)) }

fn signer(key: &[u8]) -> CostSignature {
    sig_to_cost_signature(&ground(key)).expect("a ground signature")
}

fn owner(key: &[u8]) -> WalletOwner {
    WalletOwner::from_public_key(&PublicKey::from_bytes(key)).expect("a 65-byte key owns a wallet")
}

fn deployer_id(key: &[u8]) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }])
}

fn signer_env() -> HashMap<String, Par> {
    HashMap::from([
        ("rho:system:deployerId".to_string(), deployer_id(&KEY_X)),
        ("rho:system:cosignerId:0".to_string(), deployer_id(&KEY_Y)),
    ])
}

fn purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
/// signature that a seal `[ x ]` of the close carries, the name of the deployer id of `key`.
fn seal_signature(key: &[u8]) -> CostSignature {
    CostSignature {
        value: Some(models::rhoapi::cost_signature::Value::Name(deployer_id(
            key,
        ))),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
// table also lists the seal signature of each signer, so that a COMM of a continuation that a
// signer sealed passes the item test of its owner. The loop was:
// let mut entries: Vec<([u8; 32], OwnerTableEntry)> = Vec::with_capacity(2);
// for key in [KEY_X, KEY_Y] {
//     let signature = signer(&key);
//     let custody = cost_signature_to_sig(&signature)
//         .expect("a canonical signature")
//         .lane_hash();
//     entries.push((custody, OwnerTableEntry {
//         signature,
//         budget: U256::from_u64(u64::MAX / 4),
//     }));
// }
fn binding() -> Arc<OwnerFundingBinding> {
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = Vec::with_capacity(4);
    for key in [KEY_X, KEY_Y] {
        for signature in [signer(&key), seal_signature(&key)] {
            let custody = cost_signature_to_sig(&signature)
                .expect("a canonical signature")
                .lane_hash();
            entries.push((custody, OwnerTableEntry {
                budget: U256::from_u64(u64::MAX / 4),
                funded: false,
            }));
        }
    }
    entries.sort_by_key(|(custody, _)| *custody);
    let room = entries.len();
    Arc::new(OwnerFundingBinding::new(
        BTreeSet::new(),
        purse,
        OwnerTable::new(entries, room).expect("distinct custody keys"),
    ))
}

fn schedule_descriptor() -> PhloScheduleV1<'static> {
    PhloScheduleV1 {
        protocol_version: 6,
        network: b"native-test",
        shard: b"root",
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: 8,
        classes: NativePhloDimension::ALL
            .into_iter()
            .zip([1; 4])
            .zip([b"c".as_slice(), b"i", b"t", b"r"])
            .map(|((dimension, weight), name)| dimension.resource_class(name, weight))
            .collect(),
        actual_price: U256::ZERO,
        compatibility_rule: native_resource_compatibility_rule(),
    }
}

fn close_config(handle: CloseHandle) -> NativeRuntimeConfig {
    let descriptor = schedule_descriptor();
    let schedule = PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS)
        .expect("a schedule binding");
    NativeRuntimeConfig::owner_only(
        &schedule,
        NativeBudgetTraceLimits {
            attempts: 100_000,
            path_segments: 4096,
            regions: NativePhloRegionLimits {
                regions: 1000,
                encoded_authority_bytes: 10_000_000,
            },
        },
        binding(),
        Arc::new(NoHold(handle)),
    )
    .expect("an owner-only configuration")
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().expect("a hot store"))
}

fn balances(runtime: &RhoRuntimeImpl) -> [RevAmount; 2] {
    [KEY_X, KEY_Y].map(|key| {
        stacks(runtime)
            .balance(&owner(&key))
            .expect("a wallet balance")
    })
}

struct CloseRun {
    errors: Vec<InterpreterError>,
    balances: [RevAmount; 2],
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10):
    // the firings of the close, sorted.
    firings: Vec<CloseFiringFields>,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
// close evaluates `term`, and the run keeps the firings of the close. It was:
// async fn close_run(handle: CloseHandle) -> CloseRun {
async fn close_run(term: &str, handle: CloseHandle) -> CloseRun {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (mut runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    for key in [KEY_X, KEY_Y] {
        stacks(&runtime)
            .deposit(&owner(&key), RevAmount::from_u64(BALANCE))
            .expect("a deposit");
    }
    let pre_state = runtime.create_checkpoint().await;
    runtime
        .reset(&pre_state.root)
        .await
        .expect("the close starts at its pre-state, which holds the deposits");
    runtime.cost.set_deploy_signature_funded(
        RANDOM_SEED,
        Sig::And(Box::new(ground(&KEY_X)), Box::new(ground(&KEY_Y))),
    );
    let evaluation = tokio::time::timeout(
        REPLAY_BOUND,
        runtime.evaluate_with_native_phlo(
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request
            // R-10). It was:
            // BOTH_WAYS,
            term,
            signer_env(),
            Blake2b512Random::create_from_bytes(RANDOM_SEED),
            None,
            close_config(handle),
        ),
    )
    .await
    .expect("the close evaluation ends")
    .expect("the close evaluation runs");
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
    let mut firings = Vec::with_capacity(1);
    firings.extend(runtime.cost.take_close_firings().into_iter().map(|firing| {
        (
            firing.firing_id,
            firing.payer,
            firing.bound,
            firing.charged,
            firing.exhausted,
        )
    }));
    firings.sort_unstable();
    CloseRun {
        errors: evaluation.errors,
        balances: balances(&runtime),
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request
        // R-10).
        firings,
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10): the
// replay evaluates `term`. It was:
// async fn replay(entries: &[CloseChannelOrder]) -> (CloseRun, Result<(), CloseOrderError>) {
//     let turns =
//         Arc::new(CloseTurns::from_entries(entries).expect("a recorded close order decodes"));
//     let run = close_run(CloseHandle::Replay(Arc::clone(&turns))).await;
async fn replay(
    term: &str,
    entries: &[CloseChannelOrder],
) -> (CloseRun, Result<(), CloseOrderError>) {
    let turns =
        Arc::new(CloseTurns::from_entries(entries).expect("a recorded close order decodes"));
    let run = close_run(term, CloseHandle::Replay(Arc::clone(&turns))).await;
    (run, turns.outcome())
}

fn call_steps(term: usize) -> Vec<Vec<u8>> {
    let root = Blake2b512Random::create_from_bytes(RANDOM_SEED);
    let random_state = evaluation_random(&root, term, BOTH_WAYS_TERMS)
        .expect("a term of the close")
        .to_bytes();
    (0..CALL_STEPS)
        .map(|step| step_id(&random_state, step).to_vec())
        .collect()
}

fn call_of(id: &[u8], calls: &[Vec<Vec<u8>>]) -> usize {
    calls
        .iter()
        .position(|steps| steps.iter().any(|step| step == id))
        .expect("every recorded step belongs to a stack term of the close")
}

fn forged_cyclic(honest: &[CloseChannelOrder], calls: &[Vec<Vec<u8>>]) -> Vec<CloseChannelOrder> {
    honest
        .iter()
        .map(|entry| {
            let own = calls
                .iter()
                .position(|steps| entry.steps.contains(&steps[0]))
                .expect("each channel of the close is the payer channel of one stack term");
            let (own_steps, other_steps): (Vec<Vec<u8>>, Vec<Vec<u8>>) = entry
                .steps
                .iter()
                .cloned()
                .partition(|step| call_of(step, calls) == own);
            assert!(
                !own_steps.is_empty() && !other_steps.is_empty(),
                "each payer channel holds steps of both terms"
            );
            let mut steps = Vec::with_capacity(entry.steps.len());
            steps.extend(other_steps);
            steps.extend(own_steps);
            CloseChannelOrder {
                channel: entry.channel.clone(),
                steps,
            }
        })
        .collect()
}

async fn honest_record() -> (Vec<CloseChannelOrder>, CloseRun) {
    let order = Arc::new(CloseOrder::new());
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
    // It was:
    // let played = close_run(CloseHandle::Play(Arc::clone(&order))).await;
    let played = close_run(BOTH_WAYS, CloseHandle::Play(Arc::clone(&order))).await;
    assert!(played.errors.is_empty(), "{:?}", played.errors);
    assert_eq!(order.outcome(), Ok(()), "play keeps the close invariants");
    let entries = order.entries();
    assert_eq!(
        entries.len(),
        2,
        "the close takes steps on the wallets of x and y"
    );
    (entries, played)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_honest_close_order_replays_through_the_reducer() {
    let (honest, played) = honest_record().await;
    assert_eq!(
        played.balances,
        [RevAmount::from_u64(BALANCE); 2],
        "each wallet pays one unit and receives one"
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
    // It was:
    // let (replayed, outcome) = replay(&honest).await;
    let (replayed, outcome) = replay(BOTH_WAYS, &honest).await;
    assert!(replayed.errors.is_empty(), "{:?}", replayed.errors);
    assert_eq!(outcome, Ok(()), "the replay consumes every recorded list");
    assert_eq!(replayed.balances, played.balances);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cyclic_close_order_stalls_through_the_reducer() {
    let (honest, _) = honest_record().await;
    let calls: Vec<Vec<Vec<u8>>> = (0..BOTH_WAYS_TERMS).map(call_steps).collect();
    for entry in &honest {
        for step in &entry.steps {
            call_of(step, &calls);
        }
    }
    let forged = forged_cyclic(&honest, &calls);
    assert_ne!(forged, honest);
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
    // It was:
    // let (replayed, outcome) = replay(&forged).await;
    let (replayed, outcome) = replay(BOTH_WAYS, &forged).await;
    assert_eq!(
        outcome,
        Err(CloseOrderError::Stalled),
        "each term waits for a later step of the other, so the close turns declare the stall"
    );
    assert!(
        !replayed.errors.is_empty(),
        "the stalled payments fail the close replay"
    );
    assert_eq!(
        replayed.balances,
        [RevAmount::from_u64(BALANCE); 2],
        "no step of a cyclic record moves a unit"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phantom_close_step_stalls_through_the_reducer() {
    let (honest, _) = honest_record().await;
    let mut forged = honest.clone();
    forged[0]
        .steps
        .insert(0, step_id(b"no call has this random state", 0).to_vec());
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
    // It was:
    // let (replayed, outcome) = replay(&forged).await;
    let (replayed, outcome) = replay(BOTH_WAYS, &forged).await;
    assert_eq!(
        outcome,
        Err(CloseOrderError::Stalled),
        "a phantom id before the first step stalls the replay"
    );
    assert!(
        !replayed.errors.is_empty(),
        "the stalled payments fail the close replay"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6): the close keeps no journal, so each role collects the firings that finish during the
/// close. A COMM of the close that fires a continuation sealed by `x` with the firing limit 5 is
/// collected in play with its payer, its bound and its verdict, and replay collects the same
/// firings. Control: the same close with a seal that declares no limit starts no firing and
/// collects none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_fired_firing_is_collected_alike_in_play_and_replay() {
    let order = Arc::new(CloseOrder::new());
    let played = close_run(CLOSE_FIRED, CloseHandle::Play(Arc::clone(&order))).await;
    assert!(played.errors.is_empty(), "{:?}", played.errors);
    assert_eq!(order.outcome(), Ok(()), "play keeps the close invariants");
    let payer = cost_signature_to_sig(&seal_signature(&KEY_X))
        .expect("a canonical signature")
        .lane_hash();
    let [(firing_id, firing_payer, bound, charged, exhausted)] = played.firings.as_slice() else {
        panic!(
            "the close fires one sealed continuation: {:?}",
            played.firings
        );
    };
    assert_eq!(firing_payer, &vec![payer], "x pays the firing of its seal");
    assert_eq!(*bound, CLOSE_FIRING_LIMIT);
    assert!(!exhausted, "the firing stays within its bound");
    assert!(
        charged <= bound,
        "a firing within its bound charges at most its bound"
    );
    assert_ne!(*firing_id, [0; 32]);
    let (replayed, outcome) = replay(CLOSE_FIRED, &order.entries()).await;
    assert!(replayed.errors.is_empty(), "{:?}", replayed.errors);
    assert_eq!(outcome, Ok(()), "the replay consumes every recorded list");
    assert_eq!(
        replayed.firings, played.firings,
        "replay collects the firings that play collected"
    );
    let unlimited = close_run(
        CLOSE_UNLIMITED,
        CloseHandle::Play(Arc::new(CloseOrder::new())),
    )
    .await;
    assert!(unlimited.errors.is_empty(), "{:?}", unlimited.errors);
    assert!(
        unlimited.firings.is_empty(),
        "a COMM that starts no firing is not collected: {:?}",
        unlimited.firings
    );
}
