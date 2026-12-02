//! Added by the ca-canary merge of 2026-11-25 (DR-139 items 6 and 17; step 5; round 3
//! arbitration, F2): the close's owner-only mode (S7, S7b). A stack payment that the close
//! fires keeps the close hold, with the journal closed or open, and the close observation
//! window counts the work of the close that no owner pays for.
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
//! The close's own work runs for the Unit signature and counts. A row with an owner region
//! does not count, also at price 0.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::CostSignature;
use models::rust::phlo_schedule::PhloGenesisPolicy;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

use super::*;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
// the regions of the rows of a close.
use crate::rust::interpreter::accounting::authority::{
    is_unit_cost_signature, sig_to_cost_signature, stored_price, AuthorityByteEventKind,
};
use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloRegionLimits;
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurseSet, OwnerTable,
};
use crate::rust::interpreter::accounting::phlo_controls::PhloScheduleBinding;
use crate::rust::interpreter::accounting::rev_stack::journal::{entries, open_journal};
use crate::rust::interpreter::accounting::rev_stack::{
    CloseHolds, RevAmount, RevStackError, RevStacks, WalletOwner,
};
use crate::rust::interpreter::accounting::{principal_ground_v61, Sig};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
// the surface signature `[ owner ]`.
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::errors::InterpreterError;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6).
use crate::rust::interpreter::interpreter::EvaluateResult;
use crate::rust::interpreter::rho_runtime::RhoRuntimeImpl;
use crate::rust::interpreter::test_utils::resources::create_runtimes;

/// The key of the wallet that writes the stacks of these tests.
const WRITER_KEY: [u8; 65] = [4; 65];

/// A close hold of `hold` on the wallet `owner`, and 0 on every other wallet.
struct FixedHold {
    owner: WalletOwner,
    hold: RevAmount,
}

impl CloseHolds for FixedHold {
    fn hold(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
        match *owner == self.owner {
            true => Ok(self.hold),
            false => Ok(RevAmount::ZERO),
        }
    }
}

/// The purse locator of these tests: the close's own regions locate no purse.
fn no_purse(_: &CostSignature) -> Option<OwnerPurseSet> { None }

fn writer() -> WalletOwner {
    WalletOwner::from_ground(&principal_ground_v61(&WRITER_KEY))
        .expect("a key ground names a wallet")
}

/// The owner-only configuration of a close whose hold on the writer is `hold`.
fn close_config(hold: RevAmount) -> NativeRuntimeConfig {
    let descriptor = native_schedule([1; 4], 0);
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
        Arc::new(OwnerFundingBinding::new(
            BTreeSet::new(),
            no_purse,
            OwnerTable::empty(0),
        )),
        Arc::new(FixedHold {
            owner: writer(),
            hold,
        }),
    )
    .expect("an owner-only configuration")
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().expect("a hot store"))
}

/// A fresh runtime whose writer wallet holds `balance`.
async fn funded_runtime(balance: u64) -> RhoRuntimeImpl {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    stacks(&runtime)
        .deposit(&writer(), RevAmount::from_u64(balance))
        .expect("a deposit");
    runtime
}

/// Evaluates `term` as the close, written by the writer, with the close hold `hold`.
async fn close_run(
    runtime: &mut RhoRuntimeImpl,
    hold: u64,
    term: &str,
) -> crate::rust::interpreter::interpreter::EvaluateResult {
    runtime
        .cost
        .set_deploy_signature_funded(b"close run", Sig::Ground(principal_ground_v61(&WRITER_KEY)));
    runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"close run"),
            None,
            close_config(RevAmount::from_u64(hold)),
        )
        .await
        .expect("the close evaluation runs")
}

/// A stack of one cell: one unit to a new wallet.
const PAY_ONE: &str = "new payee in { payee :: () }";

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
/// evaluates `term` as the close's own work, which runs for the Unit signature, as system work
/// does, with no close hold.
async fn system_close_run(runtime: &mut RhoRuntimeImpl, term: &str) -> EvaluateResult {
    runtime
        .cost
        .set_deploy_signature_funded(b"system close run", Sig::Unit);
    runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"system close run"),
            None,
            close_config(RevAmount::ZERO),
        )
        .await
        .expect("the close evaluation runs")
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
/// the signature that the surface signature `[ owner ]` gives.
fn owner() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(canon_ground("owner"))).expect("a ground signature")
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
/// stores a receive on `@"close-in"` that the owner seals at price 0, in a run of a signer that
/// co-signs the owner. Its bind is signed, so its body is unsigned.
async fn store_price_zero_owner_receive(runtime: &mut RhoRuntimeImpl) {
    let storer = Sig::And(
        Box::new(Sig::Ground(vec![0x53])),
        Box::new(Sig::Ground(canon_ground("owner"))),
    );
    runtime
        .cost
        .set_deploy_signature_funded(b"owner store", storer);
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"for ({% @n <- @"close-in" %}[ owner ]) { Nil }"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"owner store"),
            None,
            config(1_000_000, [1; 4]),
        )
        .await
        .expect("the store evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
/// the quantities of the rows of `evaluation` whose regions are all Unit regions, from their
/// measurements. The close's binding has no client lane, so these are the rows with no owner
/// region.
fn ownerless_quantities(evaluation: &EvaluateResult) -> CloseObservation {
    let mut expected = CloseObservation::default();
    for row in &evaluation.byte_observations.rows {
        let ownerless = row.authority.regions.iter().all(|region| {
            is_unit_cost_signature(region.signature.as_ref().expect("a region signature"))
        });
        if !ownerless {
            continue;
        }
        let bytes = row.measurement.expect("a measured row");
        expected = CloseObservation {
            comms: expected.comms + u64::from(matches!(row.kind, AuthorityByteEventKind::Comm)),
            introduction_bytes: expected.introduction_bytes + bytes.introduction_bytes,
            transfer_bytes: expected.transfer_bytes + bytes.transfer_bytes,
            trace_bytes: expected.trace_bytes + bytes.trace_bytes,
        };
    }
    expected
}

fn refused(errors: &[InterpreterError]) -> bool {
    errors.iter().any(|error| {
        matches!(error, InterpreterError::ReduceError(message) if message.contains("cannot be paid"))
    })
}

#[tokio::test]
async fn a_close_fired_stack_payment_keeps_the_close_hold() {
    let mut runtime = funded_runtime(10).await;
    let errors = close_run(&mut runtime, 10, PAY_ONE).await.errors;
    assert!(
        refused(&errors),
        "a hold of the whole balance refuses the payment: {errors:?}"
    );
    assert_eq!(
        stacks(&runtime).balance(&writer()).expect("a balance"),
        RevAmount::from_u64(10)
    );
    let errors = close_run(&mut runtime, 9, PAY_ONE).await.errors;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        stacks(&runtime).balance(&writer()).expect("a balance"),
        RevAmount::from_u64(9),
        "a payment within the hold moves at once with the journal closed"
    );

    let mut runtime = funded_runtime(10).await;
    open_journal(stacks(&runtime).cells()).expect("the journal opens");
    let errors = close_run(&mut runtime, 10, PAY_ONE).await.errors;
    assert!(
        refused(&errors),
        "with the journal open, a hold of the whole balance refuses the payment: {errors:?}"
    );
    assert!(entries(stacks(&runtime).cells())
        .expect("the journal entries")
        .is_empty());
    let errors = close_run(&mut runtime, 9, PAY_ONE).await.errors;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        entries(stacks(&runtime).cells())
            .expect("the journal entries")
            .len(),
        1,
        "a payment within the hold is journaled"
    );
}

#[tokio::test]
async fn the_close_observation_counts_the_work_that_no_owner_pays() {
    let mut runtime = funded_runtime(0).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item
    // 6): the close's own work runs for the Unit signature; a signer's regions are owner regions
    // of the close. It was:
    // let evaluation = close_run(&mut runtime, 0, r#"@"x"!(1) | for (_ <- @"x") { Nil }"#).await;
    let evaluation = system_close_run(&mut runtime, r#"@"x"!(1) | for (_ <- @"x") { Nil }"#).await;
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let measured = evaluation
        .byte_observations
        .checked_measurements(usize::MAX)
        .expect("a complete measurement of the close")
        .totals();
    let observed = runtime
        .cost
        .end_close_observation()
        .expect("an owner-only run opens the window");
    assert_eq!(observed.comms, 1);
    assert!(observed.introduction_bytes > 0);
    assert_eq!(
        (
            observed.introduction_bytes,
            observed.transfer_bytes,
            observed.trace_bytes
        ),
        (
            measured.introduction_bytes,
            measured.transfer_bytes,
            measured.trace_bytes
        ),
        "no owner pays for the close's own work, so every row counts"
    );
    assert!(
        runtime.cost.end_close_observation().is_err(),
        "the window closes"
    );
    runtime
        .cost
        .begin_close_observation()
        .expect("the run is still native");
    assert_eq!(
        runtime
            .cost
            .end_close_observation()
            .expect("a window opened at the end of the log"),
        CloseObservation::default()
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5; ruling on open item 6):
/// the close fires a receive that the owner sealed at price 0. Its COMM has an owner region, so
/// it does not count, although the owner's share is 0. The COMM of the close's own Unit work
/// counts.
#[tokio::test]
async fn the_close_observation_leaves_out_a_price_zero_owner_region_and_counts_a_unit_region() {
    let mut runtime = funded_runtime(0).await;
    store_price_zero_owner_receive(&mut runtime).await;
    let evaluation = system_close_run(
        &mut runtime,
        r#"@"close-in"!(1) | @"x"!(1) | for (_ <- @"x") { Nil }"#,
    )
    .await;
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let owner = owner();
    let owner_comms = evaluation
        .byte_observations
        .rows
        .iter()
        .filter(|row| {
            matches!(row.kind, AuthorityByteEventKind::Comm)
                && row.authority.regions.iter().any(|region| {
                    region.signature.as_ref() == Some(&owner)
                        && stored_price(&region.price)
                            .expect("a 32-byte region price")
                            .is_zero()
                })
        })
        .count();
    assert_eq!(
        owner_comms, 1,
        "the close fires the receive that the owner sealed at price 0"
    );
    let observed = runtime
        .cost
        .end_close_observation()
        .expect("an owner-only run opens the window");
    assert_eq!(
        observed.comms, 1,
        "only the COMM of the close's own Unit work counts"
    );
    assert_eq!(observed, ownerless_quantities(&evaluation));
}
