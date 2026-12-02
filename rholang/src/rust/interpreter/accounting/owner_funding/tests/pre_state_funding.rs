//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit of
//! an unlisted compound vault, read from the block's pre-state R (lanes/S5R/s3u-design.md as
//! corrected by the arbitration of U1-U3 and U5).
//!
//! The tests bind the results of lane K (dr139-bullets.md, "Step 5, owner allocation: K7 and
//! S3-U"): the Rocq theorems `funded_never_rule_two`, `s3u_share_meets_s3`,
//! `funded_transferee_needs_vault`, `unfunded_transferee_keeps_the_or_test` and
//! `replay_bit_from_r_matches_play` (TokenConservation.v, Section 8), and the TLA+ invariants
//! `FundedNeverRuleTwo`, `FundedTransfereeNeedsVault` and `ReplayMatchesPlay`
//! (CompoundOwnerAllocation.tla) with their controls `UnlistedFallsBackToRuleTwo`,
//! `FundedTransfereePassesByAtoms` and `ReplayReadsLiveBit`. The replay results are bound by the
//! runtime tests in trep/session/execution/tests/owner_replay/pre_state_funding.rs.
//!
//! The compound owner of these tests is `compound(&[1, 2])` with the vault `vault_of` and the
//! atoms `purse(1)` and `purse(2)`. Its region has price 3, usage 4 and COMM usage 2, so its
//! share is 12 and one part is 6: a COMM part of 3 and a byte part of 3.

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use proptest::prelude::*;
use thiserror::Error;

use super::*;
use crate::rust::interpreter::accounting::firing::{FiringHolder, FiringPlan};

/// The part of one atom, or of a funded vault, in the share of `joint_charge`.
const PART: u64 = 6;

/// A source that gives one bit to every vault, counts its reads and can fail.
struct CountingSource {
    funded: bool,
    fails: bool,
    reads: AtomicUsize,
}

impl CountingSource {
    fn new(funded: bool) -> Arc<Self> {
        Arc::new(Self {
            funded,
            fails: false,
            reads: AtomicUsize::new(0),
        })
    }

    fn failing() -> Arc<Self> {
        Arc::new(Self {
            funded: false,
            fails: true,
            reads: AtomicUsize::new(0),
        })
    }

    fn reads(&self) -> usize { self.reads.load(Ordering::SeqCst) }
}

/// The deterministic error of a wallet read at R (U1), as Casper's reader returns it.
#[derive(Debug, Error)]
#[error("a corrupt wallet at the pre-state")]
struct CorruptWallet;

impl PreStateFunding for CountingSource {
    fn joint_wallet_funded(&self, _vault: &OwnerPurse) -> Result<bool, PreStateFundingError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        match self.fails {
            true => Err(PreStateFundingError(Arc::new(CorruptWallet))),
            false => Ok(self.funded),
        }
    }
}

/// The compound owner: its signature, its vault and its two atoms.
fn joint() -> (CostSignature, OwnerPurse, OwnerPurse, OwnerPurse) {
    let signature = compound(&[1, 2]);
    let vault = vault_of(&signature);
    (signature, vault, purse(1), purse(2))
}

/// A table that lists each purse of `listed` with its budget, with `room` places.
fn table(listed: &[(&OwnerPurse, u64)], room: usize) -> OwnerTable {
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = listed
        .iter()
        .map(|(purse, budget)| {
            (purse.custody, OwnerTableEntry {
                budget: U256::from_u64(*budget),
                funded: false,
            })
        })
        .collect();
    entries.sort_by_key(|(custody, _)| *custody);
    OwnerTable::new(entries, room).expect("an ascending table within its room")
}

/// `table` with the funded byte of the listed purse `custody` set.
fn mark_funded(table: OwnerTable, custody: &[u8; 32]) -> OwnerTable {
    assert!(table.get(custody).is_some(), "a mark on a listed purse");
    let mut entries = Vec::with_capacity(table.len());
    entries.extend(table.entries().iter().map(|(key, entry)| {
        (*key, OwnerTableEntry {
            budget: entry.budget,
            funded: entry.funded || key == custody,
        })
    }));
    OwnerTable::new(entries, table.room()).expect("the same keys within the same room")
}

/// The binding of a v6 run over `table`, which reads unlisted vaults from `source`.
fn sourced(table: OwnerTable, source: &Arc<CountingSource>) -> OwnerFundingBinding {
    OwnerFundingBinding::with_pre_state_funding(BTreeSet::new(), locate, table, source.clone())
}

/// The binding before S3-U: no source, so an unlisted vault is never funded.
fn unsourced(table: OwnerTable) -> OwnerFundingBinding {
    OwnerFundingBinding::new(BTreeSet::new(), locate, table)
}

/// The authority of one region of `signature` at `price`.
fn authority_at(signature: &CostSignature, price: U256) -> CostAuthority {
    let region = priced_cost_region(signature, b"joint wallet", 0, price).expect("a region");
    canonical_authority(&CostAuthority {
        regions: vec![region],
    })
    .expect("a canonical authority")
}

/// The owner charge of one region of `signature` at price 3, with usage 4 and COMM usage 2.
fn joint_charge(binding: &OwnerFundingBinding, signature: &CostSignature) -> OwnerCharge {
    binding
        .owner_charge(&authority_at(signature, U256::from_u64(3)), &[4], &[2])
        .expect("an owner charge")
}

/// `allocate` with the budgets of `table` and its room.
fn allocate_in(
    owned: &OwnerCharge,
    table: &OwnerTable,
    rule: UnlistedRule,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the allocation
    // takes an `OwnerSink`. It was:
    // notes: Option<&OwnerNotes>,
    notes: Option<&dyn OwnerSink>,
) -> Result<TokenMultiset<[u8; 32]>, OwnerShortfall> {
    allocate(
        owned,
        &|purse: &OwnerPurse| table.budget(&purse.custody),
        rule,
        table.has_room(),
        notes,
    )
}

/// The charge of a COMM whose only owner term is the A5 transferee `transferee`, with the bit
/// of `binding`, as `owner_charge_with_extras` sets it.
fn transferee_charge(
    binding: &OwnerFundingBinding,
    transferee: &Option<OwnerPurseSet>,
) -> OwnerCharge {
    OwnerCharge {
        transferee: Some(transferee.clone()),
        transferee_vault_funded: binding.transferee_vault_funded(transferee),
        ..OwnerCharge::default()
    }
}

/// FundedNeverRuleTwo (TLA+) and `funded_never_rule_two` (Rocq): the joint wallet of the vault
/// holds REV at R, and the table lists only the atoms, with budgets that could pay Rule 2.
/// With no room, Play, Strict and Lenient make the share a shortfall, and Strict does so with
/// room too. The control is the bit before S3-U (UnlistedFallsBackToRuleTwo,
/// `nc_unlisted_falls_back_to_rule_two`): a binding with no source takes the vault as not
/// funded, and the atoms pay by Rule 2.
#[test]
fn an_unlisted_funded_vault_never_pays_by_rule_two() {
    let (signature, _, a, b) = joint();
    let source = CountingSource::new(true);
    let cases: [(usize, &[UnlistedRule]); 2] = [
        (2, &[
            UnlistedRule::Play,
            UnlistedRule::Strict,
            UnlistedRule::Lenient,
        ]),
        (3, &[UnlistedRule::Strict]),
    ];
    for (room, rules) in cases {
        let listed = table(&[(&a, 100), (&b, 100)], room);
        let binding = sourced(listed.clone(), &source);
        let owned = joint_charge(&binding, &signature);
        assert!(owned.shares[0].vault_funded, "room {room}: the bit of R");
        let control = unsourced(listed.clone());
        let before = joint_charge(&control, &signature);
        assert!(!before.shares[0].vault_funded, "room {room}: no source");
        for rule in rules {
            assert_eq!(
                allocate_in(&owned, &listed, *rule, None),
                Err(OwnerShortfall),
                "room {room}, {rule:?}: a funded vault never falls back to Rule 2"
            );
            assert_eq!(
                allocate_in(&before, &listed, *rule, None),
                Ok(multiset(&[(a.custody, PART), (b.custody, PART)])),
                "room {room}, {rule:?}: the control pays by Rule 2"
            );
        }
    }
}

/// Play with room (U4: the fixpoint pass): the funded vault that the table does not list is
/// noted and its share is a shortfall, and its atoms are not consulted, because they never pay
/// for a funded vault. Unfunded, the vault and the first atom are noted. The next pass lists
/// the vault with the mark of R, and the vault pays one part, with no note. The pass that the
/// OwnerTable stop records belongs to part 3.
#[test]
fn an_unlisted_funded_vault_with_room_is_noted_and_short_in_play() {
    let (signature, vault, a, _) = joint();
    let funded = CountingSource::new(true);
    let empty = table(&[], 4);
    let binding = sourced(empty.clone(), &funded);
    let owned = joint_charge(&binding, &signature);
    assert_eq!(
        allocate_in(&owned, &empty, UnlistedRule::Play, Some(binding.notes())),
        Err(OwnerShortfall)
    );
    assert_eq!(binding.take_notes(), vec![vault.clone()]);

    let unfunded = CountingSource::new(false);
    let binding = sourced(empty.clone(), &unfunded);
    let owned = joint_charge(&binding, &signature);
    assert_eq!(
        allocate_in(&owned, &empty, UnlistedRule::Play, Some(binding.notes())),
        Err(OwnerShortfall)
    );
    let mut noted = vec![vault.clone(), a];
    noted.sort_unstable();
    assert_eq!(binding.take_notes(), noted);

    let next = mark_funded(table(&[(&vault, PART)], 4), &vault.custody);
    let reads = funded.reads();
    let binding = sourced(next.clone(), &funded);
    let owned = joint_charge(&binding, &signature);
    assert_eq!(funded.reads(), reads, "a listed vault gives its mark");
    assert_eq!(
        allocate_in(&owned, &next, UnlistedRule::Play, Some(binding.notes())),
        Ok(multiset(&[(vault.custody, PART)]))
    );
    assert!(binding.take_notes().is_empty());
}

/// `s3u_share_meets_s3` (Rocq), the case outside rule S3: under Lenient with room an unlisted
/// vault has the unbounded budget, so a funded vault pays one part even when its atoms hold
/// nothing. The fixpoint pass of play lists every purse that it consulted, so this case reaches
/// no compared result (ReplayMatchesPlay).
#[test]
fn an_unlisted_funded_vault_with_room_passes_under_lenient() {
    let (signature, vault, a, b) = joint();
    let source = CountingSource::new(true);
    let listed = table(&[(&a, 0), (&b, 0)], 3);
    let binding = sourced(listed.clone(), &source);
    let owned = joint_charge(&binding, &signature);
    assert_eq!(
        allocate_in(&owned, &listed, UnlistedRule::Lenient, None),
        Ok(multiset(&[(vault.custody, PART)]))
    );
}

/// The joint wallet holds no REV at R: the bit is false, and every rule gives the result of a
/// binding with no source. Play with room notes the vault and pays by Rule 2, Strict and
/// Lenient with no room pay by Rule 2, and Lenient with room pays one part from the unbounded
/// vault.
#[test]
fn an_unlisted_unfunded_vault_keeps_rule_two_and_its_note() {
    let (signature, vault, a, b) = joint();
    let source = CountingSource::new(false);
    let rule_two = multiset(&[(a.custody, PART), (b.custody, PART)]);
    let cases = [
        (3, UnlistedRule::Play, Ok(rule_two.clone()), vec![
            vault.clone()
        ]),
        (2, UnlistedRule::Play, Ok(rule_two.clone()), Vec::new()),
        (2, UnlistedRule::Strict, Ok(rule_two.clone()), Vec::new()),
        (2, UnlistedRule::Lenient, Ok(rule_two), Vec::new()),
        (
            3,
            UnlistedRule::Lenient,
            Ok(multiset(&[(vault.custody, PART)])),
            Vec::new(),
        ),
    ];
    for (room, rule, expected, noted) in cases {
        let listed = table(&[(&a, 100), (&b, 100)], room);
        let binding = sourced(listed.clone(), &source);
        let control = unsourced(listed.clone());
        let owned = joint_charge(&binding, &signature);
        assert!(!owned.shares[0].vault_funded);
        assert_eq!(owned, joint_charge(&control, &signature));
        assert_eq!(
            allocate_in(&owned, &listed, rule, Some(binding.notes())),
            expected,
            "room {room}, {rule:?}"
        );
        assert_eq!(binding.take_notes(), noted, "room {room}, {rule:?}");
    }
}

/// The source is read only for a compound share with a positive amount whose vault the table
/// does not list, once for each charge that holds one (Casper's reader caches the balance of
/// R). A listed vault, a single purse, a share at price 0, a share above TOKEN_MAX, a region
/// without usage, a client region, a Unit region, a forgeable compound and a single or absent
/// transferee read nothing.
#[test]
fn the_source_is_read_only_for_unlisted_priced_compound_vaults() {
    let (signature, vault, a, b) = joint();
    let source = CountingSource::new(true);
    let listed = table(&[(&a, 100), (&b, 100)], 2);
    let binding = sourced(listed.clone(), &source);
    let owned = |authority: &CostAuthority, usage: u64| {
        binding
            .owner_charge(authority, &[usage], &[0])
            .expect("an owner charge")
    };
    let free = owned(&authority_at(&signature, U256::ZERO), 4);
    assert_eq!(free.shares.len(), 1);
    assert!(!free.shares[0].vault_funded);
    let above = owned(&authority_at(&signature, U256::MAX), 4);
    assert_eq!(above.shares[0].amount, None);
    assert!(owned(&authority_at(&signature, U256::from_u64(3)), 0)
        .shares
        .is_empty());
    assert!(
        owned(&authority_at(&ground(1), U256::from_u64(3)), 4).shares[0]
            .purses
            .is_some()
    );
    let forgeable = compound(&[1, FORGEABLE]);
    assert_eq!(
        owned(&authority_at(&forgeable, U256::from_u64(3)), 4).shares[0].purses,
        None
    );
    let unit_region = canonical_authority(&CostAuthority {
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a residue region
        // has no caller. It was:
        // regions: vec![residue(b"a unit region", None)],
        regions: vec![residue(b"a unit region")],
    })
    .expect("a canonical authority");
    assert!(owned(&unit_region, 4).shares.is_empty());
    let client = OwnerFundingBinding::with_pre_state_funding(
        BTreeSet::from([lane(&signature)]),
        locate,
        listed.clone(),
        source.clone(),
    );
    assert!(client
        .owner_charge(&authority_at(&signature, U256::from_u64(3)), &[4], &[0])
        .expect("an owner charge")
        .shares
        .is_empty());
    let single: Option<OwnerPurseSet> = Some(OwnerPurseSet::Single(a.clone()));
    assert!(!binding.transferee_vault_funded(&single));
    assert!(!binding.transferee_vault_funded(&None));
    let marked = mark_funded(
        table(&[(&vault, 0), (&a, 100), (&b, 100)], 3),
        &vault.custody,
    );
    let listed_vault = sourced(marked, &source);
    assert!(joint_charge(&listed_vault, &signature).shares[0].vault_funded);
    assert_eq!(source.reads(), 0, "no read so far");

    assert!(joint_charge(&binding, &signature).shares[0].vault_funded);
    assert_eq!(source.reads(), 1);
    assert!(binding.transferee_vault_funded(&locate(&signature)));
    assert_eq!(source.reads(), 2);
    assert!(joint_charge(&binding, &signature).shares[0].vault_funded);
    assert_eq!(source.reads(), 3, "the binding does not cache the bit");
}

/// FundedTransfereeNeedsVault (TLA+), `funded_transferee_needs_vault` and
/// `unfunded_transferee_keeps_the_or_test` (Rocq): a compound transferee whose joint wallet
/// holds REV at R passes A5 only with a positive vault, listed or not, however much its atoms
/// hold; an unfunded one passes by its atoms. The control is A5 before S3-U
/// (FundedTransfereePassesByAtoms, `nc_funded_transferee_passes_by_atoms`): with the bit
/// ignored, the funded transferee passes by its atoms.
#[test]
fn a_funded_transferee_needs_a_positive_vault() {
    let (signature, vault, a, b) = joint();
    let transferee = locate(&signature);
    let funded = CountingSource::new(true);
    let unfunded = CountingSource::new(false);

    let marked = mark_funded(table(&[(&vault, 0), (&a, 5), (&b, 5)], 3), &vault.custody);
    let listed = sourced(marked.clone(), &funded);
    let owned = transferee_charge(&listed, &transferee);
    assert!(owned.transferee_vault_funded);
    assert_eq!(
        allocate_in(&owned, &marked, UnlistedRule::Strict, None),
        Err(OwnerShortfall),
        "a listed funded vault at 0"
    );
    let mut remaining = |purse: &OwnerPurse| marked.budget(&purse.custody).unwrap_or(U256::ZERO);
    assert!(
        transferee_funded(&transferee, false, &mut remaining),
        "the control: the atoms pass A5 when the bit is ignored"
    );
    assert!(!transferee_funded(&transferee, true, &mut remaining));

    let atoms = table(&[(&a, 5), (&b, 5)], 2);
    let unlisted = sourced(atoms.clone(), &funded);
    let owned = transferee_charge(&unlisted, &transferee);
    assert!(owned.transferee_vault_funded);
    for rule in [
        UnlistedRule::Play,
        UnlistedRule::Strict,
        UnlistedRule::Lenient,
    ] {
        assert_eq!(
            allocate_in(&owned, &atoms, rule, None),
            Err(OwnerShortfall),
            "{rule:?}: an unlisted funded vault at 0"
        );
    }

    let unmarked = table(&[(&vault, 0), (&a, 5), (&b, 5)], 3);
    for binding in [
        sourced(unmarked.clone(), &unfunded),
        unsourced(unmarked.clone()),
    ] {
        let owned = transferee_charge(&binding, &transferee);
        assert!(!owned.transferee_vault_funded);
        assert_eq!(
            allocate_in(&owned, &unmarked, UnlistedRule::Strict, None),
            Ok(TokenMultiset::default()),
            "an unfunded vault passes by its atoms"
        );
    }
    let unfunded_unlisted = sourced(atoms.clone(), &unfunded);
    let owned = transferee_charge(&unfunded_unlisted, &transferee);
    assert_eq!(
        allocate_in(&owned, &atoms, UnlistedRule::Strict, None),
        Ok(TokenMultiset::default())
    );

    let rich = mark_funded(table(&[(&vault, 1), (&a, 0), (&b, 0)], 3), &vault.custody);
    let owned = transferee_charge(&sourced(rich.clone(), &funded), &transferee);
    assert_eq!(
        allocate_in(&owned, &rich, UnlistedRule::Strict, None),
        Ok(TokenMultiset::default()),
        "a funded vault with a positive budget passes"
    );
}

/// U1-U3: a read error of the source is kept in the fault slot with the source's own error,
/// so that Casper returns it (play) or classifies it (replay). The bit of the failed read is
/// the placeholder true, and the binding reads nothing more: a later vault and a later charge
/// take the placeholder, and a listed vault keeps its mark. A binding whose reads succeed has
/// no fault.
#[test]
fn a_source_error_sets_the_fault_and_stops_further_reads() {
    let (signature, vault, a, b) = joint();
    let failing = CountingSource::failing();
    let listed = table(&[(&a, 100), (&b, 100)], 2);
    let binding = sourced(listed.clone(), &failing);
    assert!(binding.pre_state_funding_fault().is_none());
    let owned = joint_charge(&binding, &signature);
    assert!(
        owned.shares[0].vault_funded,
        "the placeholder of a void run"
    );
    assert_eq!(failing.reads(), 1);
    let fault = binding
        .pre_state_funding_fault()
        .expect("the read error is kept");
    assert!(
        fault.0.downcast_ref::<CorruptWallet>().is_some(),
        "the fault keeps the error of the source: {fault}"
    );
    let other = vault_of(&compound(&[3, 4]));
    assert!(binding.vault_funded(&other));
    assert!(joint_charge(&binding, &signature).shares[0].vault_funded);
    assert_eq!(failing.reads(), 1, "no read after the fault");

    let marked = table(&[(&vault, 0), (&a, 100), (&b, 100)], 3);
    let listed_vault = sourced(marked, &failing);
    assert!(
        !listed_vault.vault_funded(&vault),
        "a listed vault gives its mark"
    );
    assert!(listed_vault.pre_state_funding_fault().is_none());

    let reading = CountingSource::new(false);
    let healthy = sourced(listed, &reading);
    assert!(!joint_charge(&healthy, &signature).shares[0].vault_funded);
    assert!(healthy.pre_state_funding_fault().is_none());
}

/// Added by the ca-canary merge of 2026-11-28 (request R-13 of S5-C; C2-8): a fault that Casper
/// notes from outside the binding (the read of a close hold) has the effect of a failed read of
/// the source. The slot keeps the first error, the binding reads nothing more and gives the
/// placeholder true, and a listed vault keeps its mark.
#[test]
fn a_noted_fault_has_the_effect_of_a_failed_source_read() {
    let (signature, vault, a, b) = joint();
    let reading = CountingSource::new(false);
    let binding = sourced(table(&[(&a, 100), (&b, 100)], 2), &reading);
    binding.note_pre_state_funding_fault(PreStateFundingError(Arc::new(CorruptWallet)));
    binding.note_pre_state_funding_fault(PreStateFundingError(Arc::new(std::fmt::Error)));
    let fault = binding
        .pre_state_funding_fault()
        .expect("the noted error is kept");
    assert!(
        fault.0.downcast_ref::<CorruptWallet>().is_some(),
        "the slot keeps the first error: {fault}"
    );
    assert!(
        binding.vault_funded(&vault),
        "the placeholder of a void run"
    );
    assert!(joint_charge(&binding, &signature).shares[0].vault_funded);
    assert_eq!(reading.reads(), 0, "no read after the fault");

    let listed_vault = sourced(table(&[(&vault, 0), (&a, 100), (&b, 100)], 3), &reading);
    listed_vault.note_pre_state_funding_fault(PreStateFundingError(Arc::new(CorruptWallet)));
    assert!(
        !listed_vault.vault_funded(&vault),
        "a listed vault gives its mark"
    );
    assert_eq!(reading.reads(), 0);
}

/// Lane K's side finding on `hold_shares`: the hold share of a firing holder takes the funded
/// bit of an owner share, through the same function. The hold of an unlisted funded vault is a
/// shortfall under Strict, as its owner share is; with no source it falls back to Rule 2, as
/// before S3-U. A holder at price 0 reads nothing.
#[test]
fn hold_shares_take_the_funded_bit_of_owner_shares() {
    let (signature, vault, a, b) = joint();
    let plan = |price: u64| FiringPlan {
        bound: 4,
        payer: vault.custody,
        holders: Arc::from([FiringHolder {
            custody: vault.custody,
            signature: signature.clone(),
            purses: locate(&signature).expect("the purses of the compound"),
            price: U256::from_u64(price),
        }]),
    };
    let source = CountingSource::new(true);
    let listed = table(&[(&a, 100), (&b, 100)], 2);
    let binding = sourced(listed.clone(), &source);
    let holds = binding.hold_shares(&plan(0)).expect("the hold shares");
    assert!(!holds[0].vault_funded);
    assert_eq!(source.reads(), 0, "a hold at price 0 reads nothing");

    let holds = binding.hold_shares(&plan(3)).expect("the hold shares");
    // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): the
    // hold share of the two-leaf holder is the share of the work 4 under its two leaves,
    // 3 * (2 * 4) = 24, so each atom holds the whole bound at the price 3, 12. It was:
    // assert_eq!(holds[0].amount, Some(U256::from_u64(12)));
    assert_eq!(holds[0].amount, Some(U256::from_u64(24)));
    assert!(holds[0].vault_funded);
    assert_eq!(source.reads(), 1);
    assert_eq!(
        holds[0].vault_funded,
        joint_charge(&binding, &signature).shares[0].vault_funded,
        "one function gives both bits"
    );
    assert_eq!(
        allocate_in(&charge(holds), &listed, UnlistedRule::Strict, None),
        Err(OwnerShortfall)
    );

    let control = unsourced(listed.clone());
    let holds = control.hold_shares(&plan(3)).expect("the hold shares");
    assert!(!holds[0].vault_funded);
    // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): under
    // Rule 2 each atom holds the whole bound 4 at the price 3, 12, not half of it. It was:
    // assert_eq!(
    //     allocate_in(&charge(holds), &listed, UnlistedRule::Strict, None),
    //     Ok(multiset(&[(a.custody, PART), (b.custody, PART)]))
    // );
    assert_eq!(
        allocate_in(&charge(holds), &listed, UnlistedRule::Strict, None),
        Ok(multiset(&[(a.custody, 12), (b.custody, 12)]))
    );
}

/// The atoms of a compound of the property test: two distinct atoms, three, or one repeated.
fn arb_atoms() -> impl Strategy<Value = Vec<u8>> {
    prop::sample::select(vec![vec![1_u8, 2], vec![1, 2, 3], vec![1, 1]])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// `funded_never_rule_two` and `s3u_share_meets_s3` (Rocq), FundedNeverRuleTwo (TLA+): for
    /// every charge of a compound owner, every table (the vault and each atom listed or not, with
    /// any budget, and room or none) and every rule, a vault whose joint wallet holds REV at R
    /// never draws from its atoms. A grant draws one part of each priced share from the vault,
    /// and an unlisted vault pays only under Lenient with room. With the bit false a listed vault
    /// never pays, as rule S3 says. Casper marks a listed vault by the same balance at R.
    #[test]
    fn funded_vaults_never_draw_from_atoms(
        atoms in arb_atoms(),
        prices in prop::collection::vec(0_u64..4, 1..4),
        parts in prop::collection::vec(0_u64..6, 3),
        vault_budget in prop::option::of(0_u64..40),
        atom_budgets in prop::collection::vec(prop::option::of(0_u64..40), 3),
        funded in any::<bool>(),
        rule in arb_rule(),
        extra_room in 0_usize..2,
    ) {
        let signature = compound(&atoms);
        let vault = vault_of(&signature);
        let units = atoms.len() as u64;
        let mut distinct = atoms.clone();
        distinct.dedup();
        let mut listed: Vec<(OwnerPurse, u64)> = Vec::with_capacity(1 + distinct.len());
        if let Some(budget) = vault_budget {
            listed.push((vault.clone(), budget));
        }
        for (byte, budget) in distinct.iter().zip(&atom_budgets) {
            if let Some(budget) = budget {
                listed.push((purse(*byte), *budget));
            }
        }
        let room = listed.len() + extra_room;
        let entries: Vec<(&OwnerPurse, u64)> =
            listed.iter().map(|(purse, budget)| (purse, *budget)).collect();
        let mut owners = table(&entries, room);
        if funded && vault_budget.is_some() {
            owners = mark_funded(owners, &vault.custody);
        }
        let source = CountingSource::new(funded);
        let binding = sourced(owners.clone(), &source);
        let mut priced = Vec::with_capacity(prices.len());
        for (index, price) in prices.iter().enumerate() {
            priced.push(
                priced_cost_region(&signature, &[index as u8], 0, U256::from_u64(*price))
                    .expect("a region"),
            );
        }
        let authority = canonical_authority(&CostAuthority { regions: priced })
            .expect("a canonical authority");
        let count = authority.regions.len();
        let usages: Vec<u64> = parts[..count].iter().map(|part| part * units).collect();
        let comm_usages: Vec<u64> = parts[..count].iter().map(|part| part / 2 * units).collect();
        let owned = binding
            .owner_charge(&authority, &usages, &comm_usages)
            .expect("an owner charge");
        let mut paid_parts = U256::ZERO;
        for share in &owned.shares {
            let amount = share.amount.expect("a small amount");
            if !amount.is_zero() {
                prop_assert_eq!(share.vault_funded, funded);
                let (part, remainder) =
                    amount.div_rem_u64(NonZeroU64::new(units).expect("a compound has units"));
                prop_assert_eq!(remainder, 0);
                paid_parts = paid_parts.checked_add(part).expect("a small sum");
            }
        }
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the notes are
        // the sink of the allocation. It was:
        // let notes = matches!(rule, UnlistedRule::Play).then(|| binding.notes());
        let notes = matches!(rule, UnlistedRule::Play).then(|| binding.notes() as &dyn OwnerSink);
        let result = allocate(
            &owned,
            &|purse: &OwnerPurse| owners.budget(&purse.custody),
            rule,
            owners.has_room(),
            notes,
        );
        if let Ok(draws) = result {
            match funded {
                true => {
                    for byte in &distinct {
                        prop_assert_eq!(draws.get(&[*byte; 32]), U256::ZERO);
                    }
                    prop_assert_eq!(draws.get(&vault.custody), paid_parts);
                    if vault_budget.is_none() && !paid_parts.is_zero() {
                        prop_assert!(
                            matches!(rule, UnlistedRule::Lenient) && owners.has_room()
                        );
                    }
                }
                false => {
                    if vault_budget.is_some() {
                        prop_assert_eq!(draws.get(&vault.custody), U256::ZERO);
                    }
                }
            }
        }
    }
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change 3): each purse
/// of a compound holder holds the whole bound at the hold price. A compound seal does not split
/// the charge (F:296), the bound of a firing is held against its owner's wallet (F:368), and
/// DR-140 item 7 holds `bound * price_w` for each purse `w`, as `FiringPlan::purse_hold` gives.
/// Under Rule 2 each atom holds it, and a funded joint wallet holds it once. Before the change
/// the allocation split the hold over the atoms, and refused an odd bound that does not split.
#[test]
fn each_purse_of_a_compound_holder_holds_the_whole_bound() {
    let (signature, vault, a, b) = joint();
    let plan = |bound: u64| FiringPlan {
        bound,
        payer: vault.custody,
        holders: Arc::from([FiringHolder {
            custody: vault.custody,
            signature: signature.clone(),
            purses: locate(&signature).expect("the purses of the compound"),
            price: U256::from_u64(3),
        }]),
    };
    let atoms = table(&[(&a, 100), (&b, 100)], 2);
    let rule_two = unsourced(atoms.clone());
    let joint_wallet = mark_funded(
        table(&[(&vault, 100), (&a, 100), (&b, 100)], 3),
        &vault.custody,
    );
    let rule_three = unsourced(joint_wallet.clone());
    for bound in [4_u64, 5] {
        let holds = rule_two.hold_shares(&plan(bound)).expect("the hold shares");
        assert_eq!(
            allocate_in(&charge(holds), &atoms, UnlistedRule::Strict, None),
            Ok(multiset(&[(a.custody, 3 * bound), (b.custody, 3 * bound)])),
            "each atom holds the bound {bound} at the price 3"
        );
        let holds = rule_three
            .hold_shares(&plan(bound))
            .expect("the hold shares");
        assert!(holds[0].vault_funded);
        assert_eq!(
            allocate_in(&charge(holds), &joint_wallet, UnlistedRule::Strict, None),
            Ok(multiset(&[(vault.custody, 3 * bound)])),
            "the funded joint wallet holds the bound {bound} at the price 3 once"
        );
    }
}
