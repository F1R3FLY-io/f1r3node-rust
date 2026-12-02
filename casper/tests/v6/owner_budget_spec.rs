// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, design section 6): the
// owner-budget rows of model M2. An owner's budget is its free REV at the block's pre-state R (its
// balance less the block's commitments) divided by the number n of admitted runs (S3, F:368).
// The n runs together never draw more than the free amount, every run gets the same share, and
// draws made during the block do not change it.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use casper::rust::errors::CasperError;
use casper::rust::v6::gate::{
    CommitmentTable, GateEntry, GateOutcome, Refusal, Verdict, WalletReader,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b): the post-drain
// checks of replay are tested here too. It was:
// use casper::rust::v6::meter::{v6_purse_of, OwnerBudgets};
use casper::rust::v6::meter::{owner_end_check, v6_purse_of, OwnerBudgets};
use casper::rust::v6::surface::BlockPurses;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::CostSignature;
use models::rust::deploy_id::DeployIdV6;
use num_bigint::BigInt;
use proptest::prelude::*;
use rholang::rust::interpreter::accounting::owner_funding::{
    OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
use rholang::rust::interpreter::accounting::principal_ground_v61;
use rholang::rust::interpreter::accounting::rev_stack::region::signature_owner;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, RevAmount, WalletOwner,
};
use shared::rust::u256::U256;

struct Ledger {
    balance: Mutex<RevAmount>,
    reads: AtomicUsize,
}

struct LiveReader(Arc<Ledger>);

impl WalletReader for LiveReader {
    fn balance(&self, _owner: &WalletOwner) -> Result<RevAmount, CasperError> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        Ok(*self.0.balance.lock()?)
    }
}

fn ledger(balance: RevAmount) -> Arc<Ledger> {
    Arc::new(Ledger {
        balance: Mutex::new(balance),
        reads: AtomicUsize::new(0),
    })
}

fn draw(ledger: &Ledger, amount: RevAmount) {
    let mut balance = ledger.balance.lock().expect("the ledger lock");
    *balance = balance
        .checked_sub(amount)
        .expect("a draw within the balance");
}

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn deploy_id(i: usize) -> DeployIdV6 {
    let mut id = [0u8; 32];
    id[24..].copy_from_slice(&u64::try_from(i).expect("a small index").to_be_bytes());
    DeployIdV6::try_from(id.as_slice()).expect("a 32-byte deploy id")
}

fn gate(admitted: usize, refused: usize) -> GateOutcome {
    let mut entries = Vec::with_capacity(admitted + refused);
    for i in 0..admitted + refused {
        entries.push(GateEntry {
            deploy_id: deploy_id(i),
            delta: 10,
            verdict: match i < admitted {
                true => Verdict::Admitted,
                false => Verdict::Refused(Refusal::InvalidTerms),
            },
            commitments: Vec::new(),
        });
    }
    GateOutcome {
        entries,
        table: CommitmentTable::default(),
    }
}

fn held(owner: &WalletOwner, amount: RevAmount) -> CommitmentTable {
    CommitmentTable::from_committed(std::collections::BTreeMap::from([(
        wallet_channel_id(owner),
        amount,
    )]))
}

fn budgets(ledger: &Arc<Ledger>, held: CommitmentTable, gate: &GateOutcome) -> OwnerBudgets {
    let purses = Arc::new(BlockPurses::new(
        Box::new(LiveReader(Arc::clone(ledger))),
        held,
    ));
    OwnerBudgets::new(purses, gate)
}

fn owner_purse() -> (WalletOwner, OwnerPurse) {
    let public_key = Secp256k1.new_key_pair().1;
    let signature = CostSignature {
        value: Some(CostSignatureValue::Ground(principal_ground_v61(
            &public_key.bytes,
        ))),
    };
    let owner = signature_owner(&signature).expect("a ground signature names a wallet");
    match v6_purse_of(&signature) {
        Some(OwnerPurseSet::Single(purse)) => (owner, purse),
        other => panic!("a single purse was expected, got {other:?}"),
    }
}

fn listed(budgets: &OwnerBudgets, purse: &OwnerPurse) -> U256 {
    let table = budgets
        .table(std::slice::from_ref(purse), &OwnerTable::empty(4))
        .expect("the owner table is built");
    table
        .get(&purse.custody)
        .expect("the purse is listed")
        .budget
}

proptest! {
    #[test]
    fn n_budgets_never_pass_the_free_amount(
        balance in any::<u128>(),
        committed in any::<u128>(),
        admitted in 0usize..12,
        refused in 0usize..4,
    ) {
        let (owner, _) = owner_purse();
        let balance = U256::from_u128(balance);
        let committed = U256::from_u128(committed);
        let budgets = budgets(&ledger(balance), held(&owner, committed), &gate(admitted, refused));
        let budget = budgets.budget(&owner).expect("the budget reads");
        let free = BigInt::from(balance.monus(committed));
        let runs = BigInt::from(admitted.max(1));
        let drawn = BigInt::from(budget) * &runs;
        prop_assert!(drawn <= free, "n budgets never pass the free amount");
        prop_assert!(free - drawn < runs, "the budget is the floor of free / n");
    }
}

#[test]
fn the_owner_share_is_fixed_at_the_pre_state() {
    let (owner, purse) = owner_purse();
    let book = ledger(rev(1_000));
    let budgets = budgets(&book, held(&owner, rev(100)), &gate(3, 1));
    let budget = budgets.budget(&owner).expect("the budget reads");
    assert_eq!(budget, rev(300), "(1000 - 100) / 3 admitted runs");
    assert_eq!(listed(&budgets, &purse), budget);
    assert_eq!(
        book.reads.load(Ordering::SeqCst),
        1,
        "the pre-state balance is read once"
    );

    let recorded = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(4))
        .expect("the owner table is built");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G item
    // 5): replay verifies each entry that it read, with the signature that it read, not each entry
    // of the table with the table's signature (check 17). It was:
    // assert!(budgets.check(&recorded).is_ok());
    let reads = std::collections::BTreeMap::from([(purse.custody, purse.signature.clone())]);
    assert!(budgets.verify_reads(&reads, &recorded).is_ok());
    for forged in [rev(301), rev(299)] {
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch,
        // S5-R): the entry has no signature and a funded byte. It was:
        // let table = OwnerTable::new(
        //     vec![(purse.custody, OwnerTableEntry {
        //         signature: purse.signature.clone(),
        //         budget: forged,
        //     })],
        //     4,
        // )
        // .expect("one entry fits the room");
        let table = OwnerTable::new(
            vec![(purse.custody, OwnerTableEntry {
                budget: forged,
                funded: false,
            })],
            4,
        )
        .expect("one entry fits the room");
        // assert!(
        //     budgets.check(&table).is_err(),
        //     "a recorded budget of {forged} is not the budget at the pre-state"
        // );
        assert!(
            budgets.verify_reads(&reads, &table).is_err(),
            "a recorded budget of {forged} is not the budget at the pre-state"
        );
    }
}

#[test]
fn every_run_gets_the_same_owner_share() {
    let (owner, purse) = owner_purse();
    let book = ledger(rev(1_000));
    let budgets = budgets(&book, CommitmentTable::default(), &gate(4, 0));
    let shares: Vec<U256> = (0..4).map(|_| listed(&budgets, &purse)).collect();
    assert_eq!(
        shares,
        vec![rev(250); 4],
        "each of the 4 runs gets free / 4, not what is left"
    );
    assert_eq!(budgets.budget(&owner).expect("the budget reads"), rev(250));
}

#[test]
fn earlier_draws_do_not_change_a_later_share() {
    let (owner, purse) = owner_purse();
    let book = ledger(rev(900));
    let budgets = budgets(&book, CommitmentTable::default(), &gate(3, 0));
    let first = listed(&budgets, &purse);
    assert_eq!(first, rev(300));
    draw(&book, first);
    let second = listed(&budgets, &purse);
    draw(&book, second);
    let third = listed(&budgets, &purse);
    assert_eq!((second, third), (rev(300), rev(300)));
    assert_eq!(budgets.budget(&owner).expect("the budget reads"), rev(300));
    assert_eq!(*book.balance.lock().expect("the ledger lock"), rev(300));
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; revision 2 Part 4,
// option G with rule RC): the post-drain checks of replay. `verify_reads` checks each listed entry
// that replay read, with the signature that it read, at the pre-state R: `purse_owner`, the budget
// and the funded byte (section 4, check 17). `owner_end_check` requires that replay consulted no
// unlisted purse while its table had room (check 10). The maps stand for replay's read log
// (`OwnerReplayLog::take_reads` and `take_consulted`). Each test names the invariant, control or
// probe of `NativeOwnerRefusal` (option G section, rule RC) that it binds.
fn read_log(purses: &[&OwnerPurse]) -> std::collections::BTreeMap<[u8; 32], CostSignature> {
    let mut log = std::collections::BTreeMap::new();
    for purse in purses {
        log.insert(purse.custody, purse.signature.clone());
    }
    log
}

// Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch, S5-R): the
// entry has no signature, and the funded byte is a parameter. It was:
// fn forged_table(purse: &OwnerPurse, budget: U256, room: usize) -> OwnerTable {
//     OwnerTable::new(
//         vec![(purse.custody, OwnerTableEntry {
//             signature: purse.signature.clone(),
//             budget,
//         })],
//         room,
//     )
//     .expect("one entry fits the room")
// }
fn forged_table(purse: &OwnerPurse, budget: U256, room: usize) -> OwnerTable {
    funded_table(purse, budget, false, room)
}

fn funded_table(purse: &OwnerPurse, budget: U256, funded: bool, room: usize) -> OwnerTable {
    OwnerTable::new(
        vec![(purse.custody, OwnerTableEntry { budget, funded })],
        room,
    )
    .expect("one entry fits the room")
}

struct FailingReader(fn() -> CasperError);

impl WalletReader for FailingReader {
    fn balance(&self, _owner: &WalletOwner) -> Result<RevAmount, CasperError> { Err((self.0)()) }
}

// P; binds `ForgedEntryRejected` and `HonestFinalPassAccepted` (an honest table passes): the
// entries that play listed at R pass the verification of the entries that replay read, and a read
// log with no entry passes too.
#[test]
fn replay_verifies_read_entries_after_the_drain() {
    let (owner, purse) = owner_purse();
    let book = ledger(rev(1_000));
    let budgets = budgets(&book, held(&owner, rev(100)), &gate(3, 1));
    let played = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(4))
        .expect("the owner table is built");
    assert!(budgets.verify_reads(&read_log(&[&purse]), &played).is_ok());
    assert!(budgets.verify_reads(&read_log(&[]), &played).is_ok());
}

// NC; binds `ForgedEntryRejected` (control `UnverifiedReadEntry`): a read entry whose budget is not
// the budget at R is rejected.
#[test]
fn replay_rejects_a_read_entry_with_a_wrong_budget() {
    let (owner, purse) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let honest = budgets.budget(&owner).expect("the budget reads");
    assert!(budgets
        .verify_reads(&read_log(&[&purse]), &forged_table(&purse, honest, 4))
        .is_ok());
    let raised = honest.checked_add(rev(1)).expect("a small sum");
    assert!(
        budgets
            .verify_reads(&read_log(&[&purse]), &forged_table(&purse, raised, 4))
            .is_err(),
        "a budget above the budget at R is rejected"
    );
}

// NC; binds `ForgedEntryRejected` (control `UnverifiedReadEntry`): a single purse holds no joint
// wallet, so its funded byte at R is 0, and an entry marked funded is rejected.
#[test]
fn replay_rejects_a_read_entry_with_a_wrong_funded_byte() {
    let (owner, purse) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let honest = budgets.budget(&owner).expect("the budget reads");
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch,
    // S5-R): the funded byte is part of the entry. It was:
    // let marked = forged_table(&purse, honest, 4)
    //     .with_funded(std::collections::BTreeSet::from([purse.custody]))
    //     .expect("the mark names a listed purse");
    let marked = funded_table(&purse, honest, true, 4);
    assert!(
        budgets.verify_reads(&read_log(&[&purse]), &marked).is_err(),
        "a funded byte that differs from R is rejected"
    );
}

// NC; binds `DrawOwnersVerified` (control `UnloggedDraw`): a read that pairs a custody with the
// signature of another wallet names no owner of that purse.
#[test]
fn verify_reads_rejects_a_signature_of_another_custody() {
    let (owner, purse) = owner_purse();
    let (_, other) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let honest = budgets.budget(&owner).expect("the budget reads");
    let crossed = std::collections::BTreeMap::from([(purse.custody, other.signature.clone())]);
    assert!(budgets
        .verify_reads(&crossed, &forged_table(&purse, honest, 4))
        .is_err());
}

// NC; binds `ForgedEntryRejected`: a read of a purse that the table does not list is rejected.
#[test]
fn verify_reads_rejects_a_read_of_an_unlisted_purse() {
    let (owner, purse) = owner_purse();
    let (_, other) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let honest = budgets.budget(&owner).expect("the budget reads");
    assert!(budgets
        .verify_reads(&read_log(&[&other]), &forged_table(&purse, honest, 4))
        .is_err());
}

// P; section 4, check 17: a store read error of the verification keeps its class, so an
// availability error is a Fault (`is_availability`) and every other error is Differs.
#[test]
fn verification_read_error_is_classified() {
    let (_, purse) = owner_purse();
    let cases: [(fn() -> CasperError, bool); 2] = [
        (
            || CasperError::PreStateFundingRead("the pre-state is not held".to_string()),
            true,
        ),
        (
            || CasperError::RuntimeError("a malformed balance".to_string()),
            false,
        ),
    ];
    for (error, availability) in cases {
        let purses = Arc::new(BlockPurses::new(
            Box::new(FailingReader(error)),
            CommitmentTable::default(),
        ));
        let budgets = OwnerBudgets::new(purses, &gate(1, 0));
        let failed = budgets
            .verify_reads(&read_log(&[&purse]), &forged_table(&purse, rev(1), 4))
            .expect_err("a failed read fails the verification");
        assert_eq!(failed.is_availability(), availability, "{failed:?}");
    }
}

// P; binds `DiscoveryTerminates` and `HonestFinalPassAccepted`: a full table ends discovery, so an
// unlisted purse that replay consulted passes the end check.
#[test]
fn end_check_passes_with_a_full_table() {
    let (owner, purse) = owner_purse();
    let (_, other) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let full = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(1))
        .expect("the owner table is built");
    assert!(!full.has_room());
    assert!(owner_end_check(&read_log(&[&other]), &full).is_ok());
}

// P; binds `FixpointReplaysAsToday` (U4 under G): a final pass with room consulted no unlisted
// purse, so the end check passes.
#[test]
fn pass_with_room_records_no_unlisted_consultation() {
    let (owner, purse) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let with_room = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(4))
        .expect("the owner table is built");
    assert!(with_room.has_room());
    assert!(owner_end_check(&read_log(&[]), &with_room).is_ok());
}

// NC; binds `OmittedPurseRejected` (control `NoEndCheck`): a pass that omitted a consulted purse
// while its table had room is rejected.
#[test]
fn replay_end_check_rejects_an_omitted_consulted_purse() {
    let (owner, purse) = owner_purse();
    let (_, omitted) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let with_room = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(4))
        .expect("the owner table is built");
    assert!(owner_end_check(&read_log(&[&omitted]), &with_room).is_err());
}

// Rule RC rows (ruling of 2026-11-28 07:59 UTC). No deployment reaches a join that names one
// channel twice (the normalizer rejects equal channels, p_input_normalizer.rs:471-486, and
// eval_receive issues no consume when two channels resolve to one name, reduce.rs:2476-2481), so
// the walk of a repeated channel is tested in rspace++ (selection tests). These rows bind casper's
// half: what replay concludes from the read log that rule RC gives on each probe's trace.

// NC; binds `OmittedPurseRejected` and the probe `NoRejectedForgedRepeat` (control
// `RestrictedCollector`): on the repeated join, rule RC collects the unlisted owner X that replay
// consulted up to the pick, so a shipped pass that omitted X with room is rejected.
#[test]
fn a_forged_pass_of_a_repeated_join_is_rejected() {
    let (owner, purse) = owner_purse();
    let (_, x) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let shipped = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(2))
        .expect("the owner table is built");
    assert!(budgets.verify_reads(&read_log(&[&purse]), &shipped).is_ok());
    assert!(owner_end_check(&read_log(&[&x]), &shipped).is_err());
}

// P; binds `HonestFinalPassAccepted` and the probe `NoHonestRepeatFinal`: on an honest final pass of
// the repeated join (after a relisting), rule RC collects nothing (Rocq
// `rc_honest_final_pass_collects_nothing`), and the read entries verify.
#[test]
fn an_honest_final_pass_of_a_repeated_join_is_accepted() {
    let (owner, purse) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let relisted = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(2))
        .expect("the owner table is built");
    assert!(budgets
        .verify_reads(&read_log(&[&purse]), &relisted)
        .is_ok());
    assert!(owner_end_check(&read_log(&[]), &relisted).is_ok());
}

// P; binds the probe `NoRepeatJoinFires`: a join on the repeated channel that fires has no Stored
// check there, so replay consulted no unlisted purse, and the listed owner that paid is a verified
// read.
#[test]
fn a_repeated_channel_join_that_fires_is_accepted() {
    let (owner, purse) = owner_purse();
    let budgets = budgets(&ledger(rev(1_000)), held(&owner, rev(100)), &gate(3, 1));
    let listed = budgets
        .table(std::slice::from_ref(&purse), &OwnerTable::empty(1))
        .expect("the owner table is built");
    assert!(budgets.verify_reads(&read_log(&[&purse]), &listed).is_ok());
    assert!(owner_end_check(&read_log(&[]), &listed).is_ok());
}
