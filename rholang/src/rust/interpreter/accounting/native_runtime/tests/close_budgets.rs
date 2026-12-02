//! Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α;
//! s5c-part3b-decisions.md, R-11): the owner charges of the close under the close budgets of
//! its binding, in play and in replay. The owner `owner` seals one datum on each of two
//! channels at price `STORE_PRICE`. The close takes the two data in a fixed order, so each of
//! its two COMMs charges the owner. Under option α, each charge is checked alone against the
//! owner's closePre budget and nothing is drawn, so both COMMs fire in either order, with a
//! budget below the sum of the two charges.
//!
//! The tests bind model 6.5 (NativeCloseOrder.tla) `CloseVerdictOrderFree`, with the control
//! `ClosePurseRaceUnsafe` (NativeCloseOrderClosePurseRaceUnsafe.cfg): with the budget drawn
//! within the close, as the ledger of a run draws it, the later COMM is refused.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{CostSignature, Par};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::u256::U256;

use super::*;
use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, sig_to_cost_signature,
};
use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloRegionLimits;
use crate::rust::interpreter::accounting::owner_funding::{
    CloseOwnerBudgets, OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
    PreStateFundingError,
};
use crate::rust::interpreter::accounting::phlo_controls::PhloScheduleBinding;
use crate::rust::interpreter::accounting::rev_stack::{
    CloseHolds, RevAmount, RevStackError, WalletOwner,
};
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::interpreter::EvaluateResult;
use crate::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use crate::rust::interpreter::test_utils::resources::create_runtimes;

/// The bound of the run that stores the owner's data.
const LIMIT: u64 = 1_000_000;
/// The weights of every run: every byte class costs one unit.
const WEIGHTS: [u64; 4] = [1; 4];
/// The price of the run that stores the owner's data, which the data's regions carry.
const STORE_PRICE: u64 = 7;
/// A budget that no charge of these tests reaches.
const AMPLE: u64 = u64::MAX / 4;
/// The two channels of the owner's data.
const CHANNELS: [&str; 2] = ["close-budget-a", "close-budget-b"];
/// The owner seals one datum on each channel.
const STORE: &str =
    r#"{% @"close-budget-a"!(1) %}[ owner ] | {% @"close-budget-b"!(1) %}[ owner ]"#;
/// The close takes the datum on `close-budget-a`, then the datum on `close-budget-b`.
const A_THEN_B: &str = r#"for (@x <- @"close-budget-a") { for (@y <- @"close-budget-b") { Nil } }"#;
/// The close takes the two data in the other order.
const B_THEN_A: &str = r#"for (@y <- @"close-budget-b") { for (@x <- @"close-budget-a") { Nil } }"#;
const STORE_SEED: &[u8] = b"close budgets store";
const CLOSE_SEED: &[u8] = b"close budgets close";

/// The close holds of these tests: no hold on any wallet.
struct NoHold;

impl CloseHolds for NoHold {
    fn hold(&self, _: &WalletOwner) -> Result<RevAmount, RevStackError> { Ok(RevAmount::ZERO) }
}

/// The closePre budgets of these tests: `budget` for the owner's purse and 0 for every other
/// purse. It counts its reads.
struct OwnerBudget {
    budget: U256,
    reads: AtomicUsize,
}

impl OwnerBudget {
    fn reads(&self) -> usize { self.reads.load(Ordering::SeqCst) }
}

impl CloseOwnerBudgets for OwnerBudget {
    fn close_budget(&self, purse: &OwnerPurse) -> Result<U256, PreStateFundingError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        match *purse == owner_purse() {
            true => Ok(self.budget),
            false => Ok(U256::ZERO),
        }
    }
}

/// The signature that the surface signature `[ owner ]` gives.
fn owner() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(canon_ground("owner"))).expect("a ground signature")
}

/// The purse of a signature: one purse whose custody is the lane of the signature.
fn lane_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

fn owner_purse() -> OwnerPurse {
    match lane_purse(&owner()) {
        Some(OwnerPurseSet::Single(purse)) => purse,
        located => panic!("the owner has one purse: {located:?}"),
    }
}

/// The binding of the close under option α, with the closePre budget `budget` for the owner.
fn close_budget_binding(budget: U256) -> (Arc<OwnerFundingBinding>, Arc<OwnerBudget>) {
    let budgets = Arc::new(OwnerBudget {
        budget,
        reads: AtomicUsize::new(0),
    });
    let binding = OwnerFundingBinding::new(BTreeSet::new(), lane_purse, OwnerTable::empty(0))
        .with_close_budgets(budgets.clone());
    (Arc::new(binding), budgets)
}

/// The binding of the close with a budget that is drawn: a full table that lists the owner's
/// purse with `budget`, as the ledger of a run draws it.
fn drawn_binding(budget: U256) -> Arc<OwnerFundingBinding> {
    let purse = owner_purse();
    let table = OwnerTable::new(
        vec![(purse.custody, OwnerTableEntry {
            budget,
            funded: false,
        })],
        1,
    )
    .expect("one listed purse");
    Arc::new(OwnerFundingBinding::new(BTreeSet::new(), lane_purse, table))
}

/// The owner-only configuration of a close with `binding`.
fn close_config(binding: Arc<OwnerFundingBinding>) -> NativeRuntimeConfig {
    let descriptor = native_schedule(WEIGHTS, 0);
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
        binding,
        Arc::new(NoHold),
    )
    .expect("an owner-only configuration")
}

fn channel(name: &str) -> Par {
    models::rust::utils::new_gstring_par(name.to_owned(), Vec::new(), false)
}

/// A play runtime and a replay runtime over one store, and the pre-state of the close: the
/// owner's two data, stored by a run of the owner at `STORE_PRICE`.
async fn stored() -> (RhoRuntimeImpl, RhoRuntimeImpl, Checkpoint) {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (mut runtime, replay, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
        .cost
        .set_deploy_signature_funded(STORE_SEED, Sig::Ground(canon_ground("owner")));
    let evaluation = runtime
        .evaluate_with_native_phlo(
            STORE,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(STORE_SEED),
            None,
            priced_config(LIMIT, WEIGHTS, STORE_PRICE),
        )
        .await
        .expect("the store evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let pre_state = runtime.create_checkpoint().await;
    (runtime, replay, pre_state)
}

/// Evaluates `term` as the close, for the Unit signature of system work, with `binding`.
async fn close(
    runtime: &mut RhoRuntimeImpl,
    term: &str,
    binding: Arc<OwnerFundingBinding>,
) -> EvaluateResult {
    runtime
        .cost
        .set_deploy_signature_funded(CLOSE_SEED, Sig::Unit);
    runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(CLOSE_SEED),
            None,
            close_config(binding),
        )
        .await
        .expect("the close evaluation runs")
}

/// The number of data that remain on each of `CHANNELS`.
async fn remaining(runtime: &RhoRuntimeImpl) -> [usize; 2] {
    let mut counts = [0; 2];
    for (count, name) in counts.iter_mut().zip(CHANNELS) {
        *count = runtime.get_data(&channel(name)).await.len();
    }
    counts
}

/// The sum of the owner's two charges when the close runs `term`: the owner's debit under a
/// drawn budget that no charge reaches.
async fn charged(term: &str) -> U256 {
    let (mut runtime, _, _) = stored().await;
    let evaluation = close(&mut runtime, term, drawn_binding(U256::from_u64(AMPLE))).await;
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    assert_eq!(remaining(&runtime).await, [0, 0], "both COMMs fire");
    runtime
        .cost
        .native_owner_ledger()
        .expect("an owner ledger")
        .debits()
        .get(&owner_purse().custody)
}

/// CloseVerdictOrderFree: under option α, a budget of the sum of the two charges less 1 lets
/// both COMMs fire in either order, in play and in replay. Each charge is within the budget,
/// because the other charge is at least 1. The budget is read once for the custody in each
/// role, nothing is drawn, and the binding has no fault.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_charges_of_one_owner_fire_alone_in_either_order() {
    let sum = charged(A_THEN_B).await;
    assert_eq!(sum, charged(B_THEN_A).await, "the two orders charge alike");
    assert!(sum > U256::ONE, "two positive charges: {sum:?}");
    let budget = sum.checked_sub(U256::ONE).expect("a positive charge sum");
    for term in [A_THEN_B, B_THEN_A] {
        let (mut runtime, mut replay, pre_state) = stored().await;
        let (binding, budgets) = close_budget_binding(budget);
        let played = close(&mut runtime, term, Arc::clone(&binding)).await;
        assert!(played.errors.is_empty(), "{term}: {:?}", played.errors);
        assert_eq!(remaining(&runtime).await, [0, 0], "{term}: both COMMs fire");
        assert_eq!(budgets.reads(), 1, "{term}: one read for the custody");
        assert!(binding.pre_state_funding_fault().is_none(), "{term}");
        assert!(binding.take_notes().is_empty(), "{term}: no note");
        assert!(
            runtime
                .cost
                .native_owner_ledger()
                .expect("an owner ledger")
                .debits()
                .0
                .is_empty(),
            "{term}: nothing is drawn within the close"
        );
        let played_state = runtime.create_checkpoint().await;
        replay
            .reset(&pre_state.root)
            .await
            .expect("the replay starts at the pre-state");
        replay
            .rig(played_state.log.clone())
            .await
            .expect("the replay takes the play log");
        let (replay_binding, replay_budgets) = close_budget_binding(budget);
        let replayed = close(&mut replay, term, Arc::clone(&replay_binding)).await;
        assert!(replayed.errors.is_empty(), "{term}: {:?}", replayed.errors);
        replay
            .check_replay_data()
            .await
            .expect("the replay consumes the play log");
        assert_eq!(
            remaining(&replay).await,
            [0, 0],
            "{term}: both COMMs fire in replay"
        );
        assert_eq!(replay_budgets.reads(), 1, "{term}: one read in replay");
        assert!(replay_binding.pre_state_funding_fault().is_none(), "{term}");
        assert_eq!(
            replay.create_checkpoint().await.root,
            played_state.root,
            "{term}: replay reaches the state of play"
        );
    }
}

/// ClosePurseRaceUnsafe: with the same budget drawn within the close, the later COMM is
/// refused, in either order, and its datum remains.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drawn_close_budget_refuses_the_later_charge() {
    let sum = charged(A_THEN_B).await;
    let budget = sum.checked_sub(U256::ONE).expect("a positive charge sum");
    for (term, left) in [(A_THEN_B, [0, 1]), (B_THEN_A, [1, 0])] {
        let (mut runtime, _, _) = stored().await;
        close(&mut runtime, term, drawn_binding(budget)).await;
        assert_eq!(
            remaining(&runtime).await,
            left,
            "{term}: the drawn budget refuses the later COMM"
        );
    }
}
