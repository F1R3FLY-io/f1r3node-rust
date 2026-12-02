//! Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α;
//! s5c-part3b-decisions.md, R-11): the close budgets of the close's binding. Each close charge
//! is checked alone against its owner's closePre budget, and nothing is drawn within the close.
//!
//! The tests bind model 6.5 (NativeCloseOrder.tla): `CloseVerdictOrderFree`, each verdict on a
//! charge is the verdict of option α, with the control `ClosePurseRaceUnsafe`
//! (NativeCloseOrderClosePurseRaceUnsafe.cfg), where a charge is checked against the budget less
//! the charges that the role paid before it. The runtime tests in play and replay are in
//! native_runtime/tests/close_budgets.rs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use thiserror::Error;

use super::*;
use crate::rust::interpreter::accounting::native_phlo_rules::OwnerReservation;

/// The closePre budget of the owner `purse(1)`.
const BUDGET: u64 = 20;
/// The amount of the first charge, within `BUDGET`.
const FIRST: u128 = 12;
/// The amount of the second charge, within `BUDGET`. With `FIRST` it is above `BUDGET`.
const SECOND: u128 = 15;
// Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::redundant_comparisons): each
// charge is checked against `BUDGET` in its own assertion. It was:
// const _: () = assert!(FIRST <= BUDGET as u128 && SECOND <= BUDGET as u128);
const _: () = assert!(FIRST <= BUDGET as u128);
const _: () = assert!(SECOND <= BUDGET as u128);
const _: () = assert!(FIRST + SECOND > BUDGET as u128);

/// A close budget source that gives `BUDGET` to `purse(1)` and 0 to every other purse, counts
/// its reads and can fail.
struct CountingBudgets {
    fails: bool,
    reads: AtomicUsize,
}

impl CountingBudgets {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            fails: false,
            reads: AtomicUsize::new(0),
        })
    }

    fn failing() -> Arc<Self> {
        Arc::new(Self {
            fails: true,
            reads: AtomicUsize::new(0),
        })
    }

    fn reads(&self) -> usize { self.reads.load(Ordering::SeqCst) }
}

/// The error of a balance read at the block's pre-state.
#[derive(Debug, Error)]
#[error("an unreadable wallet at the pre-state")]
struct UnreadableWallet;

impl CloseOwnerBudgets for CountingBudgets {
    fn close_budget(&self, purse: &OwnerPurse) -> Result<U256, PreStateFundingError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        match (self.fails, *purse == purse_one()) {
            (true, _) => Err(PreStateFundingError(Arc::new(UnreadableWallet))),
            (false, true) => Ok(U256::from_u64(BUDGET)),
            (false, false) => Ok(U256::ZERO),
        }
    }
}

fn purse_one() -> OwnerPurse { purse(1) }

/// The binding of the close: no client lane, an empty table with no room, and `budgets`.
fn close_binding(budgets: &Arc<CountingBudgets>) -> OwnerFundingBinding {
    OwnerFundingBinding::new(BTreeSet::new(), locate, OwnerTable::empty(0))
        .with_close_budgets(budgets.clone())
}

/// A charge of `amount` on the owner purse `purse`.
fn owner_charge(purse: OwnerPurse, amount: u128) -> OwnerCharge {
    charge(vec![single_share(purse, amount)])
}

/// CloseVerdictOrderFree: two charges of one owner, each within its closePre budget and
/// together above it, pass in either order, and neither changes the budget. The source is read
/// once for the custody, and the check notes no purse.
#[test]
fn close_charges_of_one_owner_pass_alone_in_either_order() {
    let first = owner_charge(purse_one(), FIRST);
    let second = owner_charge(purse_one(), SECOND);
    for (label, order) in [
        ("first, second", [&first, &second]),
        ("second, first", [&second, &first]),
    ] {
        let budgets = CountingBudgets::new();
        let binding = close_binding(&budgets);
        for charge in order {
            assert_eq!(
                binding.close_check(charge),
                Some(Ok(())),
                "{label}: each charge passes alone"
            );
        }
        assert_eq!(
            binding.close_budget(&purse_one()),
            Some(U256::from_u64(BUDGET)),
            "{label}: nothing is drawn within the close"
        );
        assert_eq!(budgets.reads(), 1, "{label}: one read for the custody");
        assert!(binding.take_notes().is_empty(), "{label}: no note");
        assert!(binding.pre_state_funding_fault().is_none(), "{label}");
    }
    let above = owner_charge(purse_one(), u128::from(BUDGET) + 1);
    let binding = close_binding(&CountingBudgets::new());
    assert_eq!(
        binding.close_check(&above),
        Some(Err(OwnerShortfall)),
        "a charge above the budget is refused alone"
    );
}

/// ClosePurseRaceUnsafe: with the budget drawn within the close, as the ledger of a run draws
/// it, the later of the two charges is refused, in either order.
#[test]
fn a_drawn_close_purse_refuses_the_later_charge() {
    let first = owner_charge(purse_one(), FIRST);
    let second = owner_charge(purse_one(), SECOND);
    let listed = OwnerTable::new(
        vec![(purse_one().custody, OwnerTableEntry {
            budget: U256::from_u64(BUDGET),
            funded: false,
        })],
        1,
    )
    .expect("one listed purse");
    for (label, [earlier, later]) in [
        ("first, second", [&first, &second]),
        ("second, first", [&second, &first]),
    ] {
        let mut ledger = OwnerReservation::new(listed.clone());
        let draws = ledger
            .allocate_parts(earlier, UnlistedRule::Play, None)
            .expect("the earlier charge is within the budget");
        ledger.grant(&draws, earlier).expect("the grant applies");
        assert_eq!(
            ledger.allocate_parts(later, UnlistedRule::Play, None),
            Err(OwnerShortfall),
            "{label}: the drawn purse refuses the later charge"
        );
    }
}

/// A read error of a closePre budget goes to the binding's fault slot, as a failed read of the
/// pre-state source does: the charge sees the placeholder 0, the slot keeps the first error, and
/// nothing more is read.
#[test]
fn a_close_budget_read_error_sets_the_fault_and_gives_the_placeholder() {
    let budgets = CountingBudgets::failing();
    let binding = close_binding(&budgets);
    assert_eq!(
        binding.close_check(&owner_charge(purse_one(), FIRST)),
        Some(Err(OwnerShortfall)),
        "the charge sees the placeholder 0"
    );
    let fault = binding
        .pre_state_funding_fault()
        .expect("the read error is in the fault slot");
    assert_eq!(fault.0.to_string(), UnreadableWallet.to_string());
    assert_eq!(binding.close_budget(&purse(2)), Some(U256::ZERO));
    assert_eq!(binding.close_budget(&purse_one()), Some(U256::ZERO));
    assert_eq!(budgets.reads(), 1, "the binding reads nothing more");
    assert_eq!(
        binding.close_check(&owner_charge(purse_one(), 0)),
        Some(Ok(())),
        "a charge of 0 passes with the placeholder"
    );
    let noted = close_binding(&CountingBudgets::new());
    noted.note_pre_state_funding_fault(PreStateFundingError(Arc::new(UnreadableWallet)));
    assert_eq!(
        noted.close_budget(&purse_one()),
        Some(U256::ZERO),
        "a fault that Casper notes stops the reads too"
    );
}

/// A binding without close budgets keeps the allocation of a run: it has no close check and no
/// close budget.
#[test]
fn a_binding_without_close_budgets_has_no_close_check() {
    let binding = OwnerFundingBinding::new(BTreeSet::new(), locate, OwnerTable::empty(0));
    assert_eq!(binding.close_check(&owner_charge(purse_one(), FIRST)), None);
    assert_eq!(binding.close_budget(&purse_one()), None);
}
