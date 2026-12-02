//! Added by G3 (DR-135): the tests of the owner ledger primitives (plan S1).
//!
//! The purse locator of these tests is a plain function, as Casper's
//! `purse_of` is. A ground below `FORGEABLE` is an unforgeable purse with
//! custody `[byte; 32]`. A ground at or above `FORGEABLE` is forgeable. A
//! compound of unforgeable grounds has a vault whose custody is the digest of
//! the compound, and one atom purse for each element.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::cost_signature::Value;
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the module no longer imports
// `CostSignedTerm`, which `signed_body` and two comm-transferee tests build. It was:
// use models::rhoapi::{CostAuthority, CostRegion, CostSignature, CostSignatureCompound};
use models::rhoapi::{
    CostAuthority, CostRegion, CostSignature, CostSignatureCompound, CostSignedTerm,
};
use models::rust::rholang::sorter::cost_accounting_sorter::sort_signature;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle of the token-amount
// tests (`exact`) replaces BigUint, because a U256 converts to a BigInt.
// use num_bigint::BigUint;
use num_bigint::BigInt;
use proptest::prelude::*;
use prost::Message;

use super::*;
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): the module no longer
// imports `stored_price_bytes`, and the residue fixture still stores a price. It was:
// use crate::rust::interpreter::accounting::authority::canonical_authority;
use crate::rust::interpreter::accounting::authority::{canonical_authority, stored_price_bytes};
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the BigInt oracle and the token-range
// generator of the U256 tests.
use crate::rust::interpreter::accounting::test_support::{exact, token_amount};

/// The first ground byte of a forgeable signature.
const FORGEABLE: u8 = 0xF0;

/// The first ground byte of a client signature. Client bytes lie in
/// `CLIENT..FORGEABLE`.
const CLIENT: u8 = 0xC0;

fn ground(byte: u8) -> CostSignature {
    CostSignature {
        value: Some(Value::Ground(vec![byte; 4])),
    }
}

fn compound(bytes: &[u8]) -> CostSignature {
    sort_signature(&CostSignature {
        value: Some(Value::Compound(CostSignatureCompound {
            elements: bytes.iter().map(|byte| ground(*byte)).collect(),
        })),
    })
    .term
}

fn unit() -> CostSignature {
    CostSignature {
        value: Some(Value::Unit(true)),
    }
}

fn purse(byte: u8) -> OwnerPurse {
    OwnerPurse {
        custody: [byte; 32],
        signature: ground(byte),
    }
}

/// The vault of a compound: its custody is the digest of the compound, which
/// no atom custody `[byte; 32]` equals.
fn vault_of(signature: &CostSignature) -> OwnerPurse {
    OwnerPurse {
        custody: Blake2b256::hash(signature.encode_to_vec())
            .try_into()
            .expect("a 32-byte digest"),
        signature: signature.clone(),
    }
}

fn locate_atom(signature: &CostSignature) -> Option<OwnerPurse> {
    match signature.value.as_ref()? {
        Value::Ground(bytes) => match bytes.first() {
            Some(byte) if *byte < FORGEABLE => Some(purse(*byte)),
            _ => None,
        },
        _ => None,
    }
}

fn locate(signature: &CostSignature) -> Option<OwnerPurseSet> {
    match signature.value.as_ref()? {
        Value::Compound(compound) => {
            let mut atoms = Vec::with_capacity(compound.elements.len());
            for element in &compound.elements {
                atoms.push(locate_atom(element)?);
            }
            Some(OwnerPurseSet::Compound {
                vault: vault_of(signature),
                atoms: atoms.into(),
            })
        }
        _ => locate_atom(signature).map(OwnerPurseSet::Single),
    }
}

fn lane(signature: &CostSignature) -> [u8; 32] {
    cost_signature_to_sig(signature)
        .expect("a canonical signature")
        .lane_hash()
}

fn binding(client: &[CostSignature], table: OwnerTable) -> OwnerFundingBinding {
    OwnerFundingBinding::new(client.iter().map(lane).collect(), locate, table)
}

/// A view that lists `budgets` and records every purse that it answers.
fn recording_view<'a>(
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token amounts (D1).
    //     budgets: &'a BTreeMap<[u8; 32], u64>,
    //     consulted: &'a RefCell<BTreeSet<[u8; 32]>>,
    // ) -> impl Fn(&OwnerPurse) -> Option<u64> + 'a {
    budgets: &'a BTreeMap<[u8; 32], U256>,
    consulted: &'a RefCell<BTreeSet<[u8; 32]>>,
) -> impl Fn(&OwnerPurse) -> Option<U256> + 'a {
    move |purse| {
        consulted.borrow_mut().insert(purse.custody);
        budgets.get(&purse.custody).copied()
    }
}

fn single_share(purse: OwnerPurse, amount: u128) -> OwnerRegionShare {
    OwnerRegionShare {
        purses: Some(OwnerPurseSet::Single(purse)),
        units: 1,
        usage: u64::try_from(amount).unwrap_or(u64::MAX),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a share amount is an optional
        // U256 token amount, None above the token maximum (D1); the helper keeps its u128 amount
        // and widens it.
        // amount,
        amount: Some(U256::from_u128(amount)),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): the share
        // of a helper has no COMM part, and its vault is not marked funded.
        comm_usage: 0,
        comm_amount: Some(U256::ZERO),
        vault_funded: false,
    }
}

fn compound_share(vault: OwnerPurse, atoms: Vec<OwnerPurse>, amount: u128) -> OwnerRegionShare {
    OwnerRegionShare {
        units: atoms.len() as u64,
        purses: Some(OwnerPurseSet::Compound {
            vault,
            atoms: atoms.into(),
        }),
        usage: u64::try_from(amount).unwrap_or(u64::MAX),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a share amount is an optional
        // U256 token amount, None above the token maximum (D1); the helper keeps its u128 amount
        // and widens it.
        // amount,
        amount: Some(U256::from_u128(amount)),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): the share
        // of a helper has no COMM part, and its vault is not marked funded.
        comm_usage: 0,
        comm_amount: Some(U256::ZERO),
        vault_funded: false,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): `compound_share` of a
/// vault that the table marks funded (S3).
fn funded_share(vault: OwnerPurse, atoms: Vec<OwnerPurse>, amount: u128) -> OwnerRegionShare {
    OwnerRegionShare {
        vault_funded: true,
        ..compound_share(vault, atoms, amount)
    }
}

fn charge(shares: Vec<OwnerRegionShare>) -> OwnerCharge {
    OwnerCharge {
        shares,
        transferee: None,
        restorations: Vec::new(),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U).
        transferee_vault_funded: false,
        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5).
        holds: Vec::new(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the allocator draws U256 token amounts
// into a TokenMultiset (D1); the helper keeps its u64 entries and widens them.
// fn multiset(entries: &[([u8; 32], u64)]) -> ResourceMultiset<[u8; 32]> {
//     ResourceMultiset(
//         entries
//             .iter()
//             .copied()
//             .filter(|(_, amount)| *amount > 0)
//             .collect(),
//     )
// }
fn multiset(entries: &[([u8; 32], u64)]) -> TokenMultiset<[u8; 32]> {
    TokenMultiset(
        entries
            .iter()
            .copied()
            .filter(|(_, amount)| *amount > 0)
            .map(|(custody, amount)| (custody, U256::from_u64(amount)))
            .collect(),
    )
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): Rule 3 takes one part
// once, from a vault that the table marks funded (S3). The documentation was:
// /// Rule 3 and Rule 2 on a compound of two atoms: the vault pays the whole
// /// share when it can, else each atom pays half when both can, else nothing.
/// Rule 3 and Rule 2 on a compound of two atoms: a funded vault pays one
/// part, half the share, or the share is a shortfall; a vault that is not
/// funded never pays, and each atom pays half when both can, else nothing.
/// A repeated atom pays once for each occurrence. The charge of a compound
/// region carries its leaf units and its atom purses.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token amounts (D1),
// so the views of the u64 budget tables of this test widen each budget.
#[test]
fn compound_owner_pays_by_vault_or_equal_shares() {
    let signature = compound(&[1, 2]);
    let vault = vault_of(&signature);
    let (a, b) = (purse(1), purse(2));
    let share = charge(vec![compound_share(
        vault.clone(),
        vec![a.clone(), b.clone()],
        10,
    )]);
    let run = |budgets: &[([u8; 32], u64)]| {
        let budgets: BTreeMap<_, _> = budgets.iter().copied().collect();
        allocate(
            &share,
            &|purse: &OwnerPurse| budgets.get(&purse.custody).copied().map(U256::from_u64),
            UnlistedRule::Strict,
            false,
            None,
        )
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): a listed vault that
    // the table does not mark funded never pays, so Rule 2 applies (S3). It was:
    // assert_eq!(
    //     run(&[(vault.custody, 10), (a.custody, 5), (b.custody, 5)]),
    //     Ok(multiset(&[(vault.custody, 10)])),
    //     "Rule 3: a funded vault pays the whole share"
    // );
    assert_eq!(
        run(&[(vault.custody, 10), (a.custody, 5), (b.custody, 5)]),
        Ok(multiset(&[(a.custody, 5), (b.custody, 5)])),
        "Rule 2: a vault that is not funded never pays"
    );
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): Rule 3 once, with no
    // fallback to Rule 2 (S3).
    let funded = charge(vec![funded_share(
        vault.clone(),
        vec![a.clone(), b.clone()],
        10,
    )]);
    let run_funded = |budgets: &[([u8; 32], u64)]| {
        let budgets: BTreeMap<_, _> = budgets.iter().copied().collect();
        allocate(
            &funded,
            &|purse: &OwnerPurse| budgets.get(&purse.custody).copied().map(U256::from_u64),
            UnlistedRule::Strict,
            false,
            None,
        )
    };
    assert_eq!(
        run_funded(&[(vault.custody, 10), (a.custody, 5), (b.custody, 5)]),
        Ok(multiset(&[(vault.custody, 5)])),
        "Rule 3: a funded vault pays one part once"
    );
    assert_eq!(
        run_funded(&[(vault.custody, 5), (a.custody, 0), (b.custody, 0)]),
        Ok(multiset(&[(vault.custody, 5)])),
        "Rule 3 does not draw the atoms"
    );
    assert_eq!(
        run_funded(&[(vault.custody, 4), (a.custody, 5), (b.custody, 5)]),
        Err(OwnerShortfall),
        "a funded vault short of one part is a shortfall, with no fallback to Rule 2"
    );
    assert_eq!(
        run(&[(vault.custody, 9), (a.custody, 5), (b.custody, 5)]),
        Ok(multiset(&[(a.custody, 5), (b.custody, 5)])),
        "Rule 2: each atom pays an equal part"
    );
    assert_eq!(
        run(&[(vault.custody, 9), (a.custody, 5), (b.custody, 4)]),
        Err(OwnerShortfall),
        "an atom short of its part refuses the whole share"
    );
    assert_eq!(
        run(&[(a.custody, 5), (b.custody, 5)]),
        Ok(multiset(&[(a.custody, 5), (b.custody, 5)])),
        "an unlisted vault has budget 0 under the strict rule"
    );

    let doubled = charge(vec![compound_share(
        vault.clone(),
        vec![a.clone(), a.clone()],
        10,
    )]);
    let run_doubled = |budget: u64| {
        allocate(
            &doubled,
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a U256 token
            // amount (D1); the closure keeps its u64 budget and widens it.
            // &|purse: &OwnerPurse| (purse.custody == a.custody).then_some(budget),
            &|purse: &OwnerPurse| (purse.custody == a.custody).then_some(U256::from_u64(budget)),
            UnlistedRule::Strict,
            false,
            None,
        )
    };
    assert_eq!(run_doubled(10), Ok(multiset(&[(a.custody, 10)])));
    assert_eq!(run_doubled(9), Err(OwnerShortfall));

    // A later share on an atom sees the atom's Rule 2 part.
    let then_single = charge(vec![
        compound_share(vault.clone(), vec![a.clone(), b.clone()], 10),
        single_share(a.clone(), 3),
    ]);
    let run_then_single = |budget_of_a: u64| {
        let budgets: BTreeMap<_, _> =
            [(vault.custody, 9), (a.custody, budget_of_a), (b.custody, 5)].into();
        allocate(
            &then_single,
            &|purse: &OwnerPurse| budgets.get(&purse.custody).copied().map(U256::from_u64),
            UnlistedRule::Strict,
            false,
            None,
        )
    };
    assert_eq!(
        run_then_single(8),
        Ok(multiset(&[(a.custody, 8), (b.custody, 5)]))
    );
    assert_eq!(run_then_single(7), Err(OwnerShortfall));

    // The charge of a region signed by the compound, at price 3 with usage 4.
    let binding = binding(&[], OwnerTable::empty(8));
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so the
    // literal amounts widen. It was: `let region = priced_cost_region(&signature, b"compound
    // owner", 0, 3).expect("a region");`
    let region =
        priced_cost_region(&signature, b"compound owner", 0, U256::from_u64(3)).expect("a region");
    let authority = canonical_authority(&CostAuthority {
        regions: vec![region],
    })
    .expect("a canonical authority");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the charge also
    // takes the COMM part of each usage. It was:
    // let owned = binding
    //     .owner_charge(&authority, &[4])
    //     .expect("an owner charge");
    let owned = binding
        .owner_charge(&authority, &[4], &[0])
        .expect("an owner charge");
    assert_eq!(owned.shares.len(), 1);
    assert_eq!(owned.shares[0].units, 2);
    assert_eq!(owned.shares[0].usage, 4);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the share amount is an optional U256
    // token amount (D1).
    // assert_eq!(owned.shares[0].amount, 12);
    assert_eq!(owned.shares[0].amount, Some(U256::from_u64(12)));
    assert_eq!(owned.shares[0].purses, locate(&signature));
    let budgets: BTreeMap<_, _> = [(vault.custody, 11), (a.custody, 6), (b.custody, 6)].into();
    assert_eq!(
        allocate(
            &owned,
            &|purse: &OwnerPurse| budgets.get(&purse.custody).copied().map(U256::from_u64),
            UnlistedRule::Strict,
            false,
            None,
        ),
        Ok(multiset(&[(a.custody, 6), (b.custody, 6)]))
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): owner Rule 2 and the
/// lane payers of casper agree on a repeated component (step5-design, the row "Owner Rule 2 and
/// `lane_payers` agree on a repeated component"). The atoms of a compound keep each occurrence,
/// and the share of a region signed by a ⊗ a has two leaf units, so Rule 2 takes `per` from `a`
/// once for each occurrence: `2 × per` in all. A budget of one unit less is a shortfall, and
/// a ⊗ a ⊗ b draws `2 × per` from `a` and `per` from `b`.
#[test]
fn rule_two_takes_each_repeated_atom_once_per_occurrence() {
    let (a, b) = (purse(1), purse(2));
    let doubled = compound(&[1, 1]);
    assert_eq!(
        locate(&doubled),
        Some(OwnerPurseSet::Compound {
            vault: vault_of(&doubled),
            atoms: vec![a.clone(), a.clone()].into(),
        }),
        "the atoms of a ⊗ a keep both occurrences"
    );
    let per = 7u64;
    let run = |signature: &CostSignature, atoms: Vec<OwnerPurse>, budgets: &[([u8; 32], u64)]| {
        let units = u64::try_from(atoms.len()).expect("a small count");
        let share = charge(vec![compound_share(
            vault_of(signature),
            atoms,
            u128::from(units * per),
        )]);
        let budgets: BTreeMap<_, _> = budgets.iter().copied().collect();
        allocate(
            &share,
            &|purse: &OwnerPurse| budgets.get(&purse.custody).copied().map(U256::from_u64),
            UnlistedRule::Strict,
            false,
            None,
        )
    };
    assert_eq!(
        run(&doubled, vec![a.clone(), a.clone()], &[(
            a.custody,
            2 * per
        )]),
        Ok(multiset(&[(a.custody, 2 * per)])),
        "a ⊗ a draws 2 × per from a"
    );
    assert_eq!(
        run(&doubled, vec![a.clone(), a.clone()], &[(
            a.custody,
            2 * per - 1
        )]),
        Err(OwnerShortfall),
        "a repeated atom is not drawn once for both occurrences"
    );
    let tripled = compound(&[1, 1, 2]);
    assert_eq!(
        run(&tripled, vec![a.clone(), a.clone(), b.clone()], &[
            (a.custody, 2 * per),
            (b.custody, per)
        ]),
        Ok(multiset(&[(a.custody, 2 * per), (b.custody, per)])),
        "a ⊗ a ⊗ b draws 2 × per from a and per from b"
    );

    let binding = binding(&[], OwnerTable::empty(8));
    let region =
        priced_cost_region(&doubled, b"doubled owner", 0, U256::from_u64(per)).expect("a region");
    let authority = canonical_authority(&CostAuthority {
        regions: vec![region],
    })
    .expect("a canonical authority");
    let owned = binding
        .owner_charge(&authority, &[2], &[0])
        .expect("an owner charge");
    assert_eq!(owned.shares.len(), 1);
    assert_eq!(owned.shares[0].units, 2, "a ⊗ a has two leaf units");
    assert_eq!(owned.shares[0].amount, Some(U256::from_u64(2 * per)));
    assert_eq!(owned.shares[0].purses, locate(&doubled));
    let draw = |budget: u64| {
        allocate(
            &owned,
            &|purse: &OwnerPurse| (purse.custody == a.custody).then_some(U256::from_u64(budget)),
            UnlistedRule::Strict,
            false,
            None,
        )
    };
    assert_eq!(draw(2 * per), Ok(multiset(&[(a.custody, 2 * per)])));
    assert_eq!(draw(2 * per - 1), Err(OwnerShortfall));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): Rule 3 by balance (S3,
/// round 1 finding 9). The table marks a listed joint wallet funded by its balance at R, which
/// can be positive while its budget `free(W) / n` is 0. The share of a marked vault with
/// budget 0 is a shortfall, and its atoms are not drawn, however much they hold. Unmarked, the
/// same vault pays nothing and its atoms pay under Rule 2. With a budget, a marked vault pays
/// one part, and its COMM and byte sums are those of one part. Only a listed purse can be
/// marked.
#[test]
fn a_funded_joint_wallet_with_a_zero_budget_is_a_shortfall() {
    let signature = compound(&[1, 2]);
    let vault = vault_of(&signature);
    let (a, b) = (purse(1), purse(2));
    let table_with = |vault_budget: u64, funded: bool| {
        let entries: BTreeMap<[u8; 32], OwnerTableEntry> = [
            (vault.custody, OwnerTableEntry {
                budget: U256::from_u64(vault_budget),
                funded,
            }),
            (a.custody, OwnerTableEntry {
                budget: U256::from_u64(100),
                funded: false,
            }),
            (b.custody, OwnerTableEntry {
                budget: U256::from_u64(100),
                funded: false,
            }),
        ]
        .into();
        OwnerTable::new(entries.into_iter().collect(), 4)
            .expect("an ascending table within its room")
    };
    let unmarked = table_with(0, false);
    let marked = table_with(0, true);
    assert!(
        !marked.is_funded(&purse(9), None),
        "only a listed purse can be marked funded"
    );
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; review3 R3-6 (a)): the
    // read takes the purse and a sink. It was:
    // assert!(marked.is_funded(&vault.custody));
    // assert!(!unmarked.is_funded(&vault.custody));
    assert!(marked.is_funded(&vault, None));
    assert!(!unmarked.is_funded(&vault, None));

    // A region of the joint wallet at price 3, with usage 4 of which 2 is COMM.
    let region =
        priced_cost_region(&signature, b"joint wallet", 0, U256::from_u64(3)).expect("a region");
    let authority = canonical_authority(&CostAuthority {
        regions: vec![region],
    })
    .expect("a canonical authority");
    let allocate_with = |table: &OwnerTable| {
        let owned = binding(&[], table.clone())
            .owner_charge(&authority, &[4], &[2])
            .expect("an owner charge");
        let draws = allocate_parts(
            &owned,
            &|purse: &OwnerPurse| table.budget(&purse.custody),
            UnlistedRule::Strict,
            table.has_room(),
            None,
        );
        (owned, draws)
    };

    let (funded_charge, funded_draws) = allocate_with(&marked);
    assert_eq!(funded_charge.shares.len(), 1);
    assert!(funded_charge.shares[0].vault_funded);
    assert_eq!(funded_charge.shares[0].comm_usage, 2);
    assert_eq!(funded_charge.shares[0].comm_amount, Some(U256::from_u64(6)));
    assert_eq!(
        funded_draws.map(|draws| draws.total),
        Err(OwnerShortfall),
        "a funded joint wallet with budget 0 is a shortfall, with no fallback to Rule 2"
    );

    let (unfunded_charge, unfunded_draws) = allocate_with(&unmarked);
    assert!(!unfunded_charge.shares[0].vault_funded);
    let unfunded_draws = unfunded_draws.expect("Rule 2 pays");
    assert_eq!(
        unfunded_draws.total,
        multiset(&[(a.custody, 6), (b.custody, 6)]),
        "Rule 2 applies when the joint wallet's balance at R is 0"
    );
    let per_atom = OwnerPurseTotals {
        comm_phlo: 1,
        byte_phlo: 1,
        comm_rev: U256::from_u64(3),
        byte_rev: U256::from_u64(3),
    };
    assert_eq!(
        unfunded_draws.main_totals,
        BTreeMap::from([(a.custody, per_atom), (b.custody, per_atom)])
    );

    let rich = table_with(6, true);
    let (_, rich_draws) = allocate_with(&rich);
    let rich_draws = rich_draws.expect("Rule 3 pays");
    assert_eq!(
        rich_draws.total,
        multiset(&[(vault.custody, 6)]),
        "a funded joint wallet pays one part once"
    );
    assert_eq!(
        rich_draws.main_totals,
        BTreeMap::from([(vault.custody, per_atom)])
    );
}

/// The owner table keeps strictly ascending custodies within its room, finds
/// an entry by binary search, and `take_notes` returns each unlisted noted
/// custody once, in custody order, with the smallest signature.
#[test]
fn the_owner_table_and_its_notes_keep_their_order() {
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch): an
    // entry carries no signature and has a funded byte. It was:
    // let entry = |budget: u64| OwnerTableEntry {
    //     signature: ground(1),
    //     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a table budget is a U256 token
    //     // amount (D1); the closure keeps its u64 budget and widens it.
    //     // budget,
    //     budget: U256::from_u64(budget),
    // };
    let entry = |budget: u64| OwnerTableEntry {
        budget: U256::from_u64(budget),
        funded: false,
    };
    assert_eq!(
        OwnerTable::new(vec![([2; 32], entry(1)), ([1; 32], entry(1))], 4),
        Err(OwnerTableError::NotAscending)
    );
    assert_eq!(
        OwnerTable::new(vec![([1; 32], entry(1)), ([1; 32], entry(1))], 4),
        Err(OwnerTableError::NotAscending)
    );
    assert_eq!(
        OwnerTable::new(vec![([1; 32], entry(1)), ([2; 32], entry(1))], 1),
        Err(OwnerTableError::OverRoom)
    );
    let table = OwnerTable::new(vec![([1; 32], entry(5)), ([3; 32], entry(7))], 3)
        .expect("an ascending table within its room");
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a table budget is a U256 token
    // amount (D1).
    // assert_eq!(table.budget(&[1; 32]), Some(5));
    // assert_eq!(table.budget(&[3; 32]), Some(7));
    assert_eq!(table.budget(&[1; 32]), Some(U256::from_u64(5)));
    assert_eq!(table.budget(&[3; 32]), Some(U256::from_u64(7)));
    assert_eq!(table.budget(&[2; 32]), None);
    assert!(table.has_room());
    assert!(!OwnerTable::empty(0).has_room());

    let binding = binding(&[], table);
    assert!(!binding.notes().any());
    for noted in [purse(4), purse(1), purse(2), purse(4)] {
        binding.notes().note(noted);
    }
    binding.notes().note(OwnerPurse {
        custody: [2; 32],
        signature: ground(0),
    });
    assert!(binding.notes().any());
    assert_eq!(binding.take_notes(), vec![
        OwnerPurse {
            custody: [2; 32],
            signature: ground(0),
        },
        purse(4),
    ]);
    assert!(!binding.notes().any());
    assert!(binding.take_notes().is_empty());
}

/// A region signature of the property tests: Unit, a client ground, an
/// owner ground, a forgeable ground, or a compound of owner grounds.
fn arb_signature() -> impl Strategy<Value = CostSignature> {
    prop_oneof![
        Just(unit()),
        (CLIENT..FORGEABLE).prop_map(ground),
        (0..CLIENT).prop_map(ground),
        (FORGEABLE..=u8::MAX).prop_map(ground),
        prop::collection::vec(0..CLIENT, 2..5).prop_map(|bytes| compound(&bytes)),
        prop::collection::vec(prop_oneof![0..CLIENT, FORGEABLE..=u8::MAX], 2..4)
            .prop_map(|bytes| compound(&bytes)),
    ]
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): prices are U256 token amounts (D1), so
// the generator adds the token range to the old u64 cases.
// fn arb_price() -> impl Strategy<Value = u64> {
//     prop_oneof![Just(0_u64), Just(u64::MAX), 1_u64..1000, any::<u64>()]
// }
fn arb_price() -> impl Strategy<Value = U256> {
    prop_oneof![
        Just(U256::ZERO),
        Just(U256::from_u64(u64::MAX)),
        (1_u64..1000).prop_map(U256::from_u64),
        any::<u64>().prop_map(U256::from_u64),
        token_amount(),
    ]
}

/// The leaf count of a test signature.
fn leaves(signature: &CostSignature) -> u64 {
    match signature.value.as_ref() {
        Some(Value::Compound(compound)) => compound.elements.len() as u64,
        Some(Value::Unit(_)) => 0,
        _ => 1,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The shares of a charge are the owner regions with usage, in region
    /// order, and they sum to the owner usage times the region price. Unit
    /// and client regions have no share. A forgeable owner has a share with
    /// no purse.
    /// (DR-138 item 22 corrected this text: an amount is a U256 token amount, and a share whose
    /// product exceeds the token maximum has no amount, so the amounts sum to the products only
    /// when each product fits.)
    #[test]
    fn owner_shares_sum_to_owner_usage_times_price(
        regions in prop::collection::vec((arb_signature(), arb_price()), 1..12),
        usages in prop::collection::vec(prop_oneof![Just(0_u64), Just(u64::MAX), any::<u64>()], 12),
        client in prop::collection::vec(CLIENT..FORGEABLE, 0..4),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM part of
        // each usage is the smaller of this and the usage.
        comm_parts in prop::collection::vec(prop_oneof![Just(0_u64), Just(u64::MAX), any::<u64>()], 12),
    ) {
        let client: Vec<_> = client.into_iter().map(ground).collect();
        let binding = binding(&client, OwnerTable::empty(8));
        let authority = canonical_authority(&CostAuthority {
            regions: regions
                .iter()
                .enumerate()
                .map(|(index, (signature, price))| {
                    priced_cost_region(signature, &index.to_le_bytes(), 0, *price)
                        .expect("a canonical region")
                })
                .collect(),
        })
        .expect("distinct region identities");
        let usages = &usages[..authority.regions.len()];
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the charge also
        // takes the COMM part of each usage. It was:
        // let owned = binding.owner_charge(&authority, usages).expect("an owner charge");
        let comm_usages: Vec<u64> = usages
            .iter()
            .zip(&comm_parts)
            .map(|(usage, part)| (*usage).min(*part))
            .collect();
        let owned = binding
            .owner_charge(&authority, usages, &comm_usages)
            .expect("an owner charge");

        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an amount is a U256 token
        // amount, None when the product of the usage and the price exceeds the token maximum (D1).
        // The BigInt oracle computes each product, and the amounts sum to the products only when
        // each product fits.
        // let mut expected_total = BigUint::from(0_u8);
        let mut expected_total = BigInt::from(0_u8);
        let mut every_amount_fits = true;
        let mut expected_shares = Vec::new();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the loop also
        // reads the COMM part of each usage. It was:
        // for (region, usage) in authority.regions.iter().zip(usages) {
        for ((region, usage), comm_usage) in authority.regions.iter().zip(usages).zip(&comm_usages) {
            let signature = region.signature.as_ref().expect("a signature");
            let is_client = client.iter().any(|client| lane(client) == lane(signature));
            if *usage == 0 || is_unit_cost_signature(signature) || is_client {
                prop_assert_eq!(
                    binding.is_owner_region(region).expect("a canonical region"),
                    !is_unit_cost_signature(signature) && !is_client
                );
                continue;
            }
            prop_assert!(binding.is_owner_region(region).expect("a canonical region"));
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an amount is a U256 token
            // amount, None when the product of the usage and the price exceeds the token maximum
            // (D1). The BigInt oracle computes each product, and the amounts sum to the products
            // only when each product fits.
            // let amount = u128::from(*usage) * u128::from(region.price);
            // expected_total += BigUint::from(amount);
            let price = stored_price(&region.price).expect("a canonical region has a stored price");
            let product = BigInt::from(*usage) * exact(price);
            let amount = U256::try_from(&product).ok();
            every_amount_fits &= amount.is_some();
            expected_total += product;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): a share
            // also keeps its COMM usage and amount, and an empty table marks no vault funded. It
            // was:
            // expected_shares.push(OwnerRegionShare {
            //     purses: locate(signature),
            //     units: leaves(signature),
            //     usage: *usage,
            //     amount,
            // });
            let comm_amount = U256::try_from(&(BigInt::from(*comm_usage) * exact(price))).ok();
            expected_shares.push(OwnerRegionShare {
                purses: locate(signature),
                units: leaves(signature),
                usage: *usage,
                amount,
                comm_usage: *comm_usage,
                comm_amount,
                vault_funded: false,
            });
        }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an amount is a U256 token
        // amount, None when the product of the usage and the price exceeds the token maximum (D1).
        // The BigInt oracle computes each product, and the amounts sum to the products only when
        // each product fits.
        // prop_assert_eq!(owned.shares.iter().map(|share| BigUint::from(share.amount)).sum::<BigUint>(), expected_total);
        prop_assert_eq!(
            owned.shares.iter().map(|share| share.amount.map(exact)).sum::<Option<BigInt>>(),
            every_amount_fits.then_some(expected_total)
        );
        prop_assert_eq!(&owned.shares, &expected_shares);
        prop_assert_eq!(owned.transferee, None);
        prop_assert!(owned.restorations.is_empty());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM usages
        // must match the authority too. It was:
        // prop_assert_eq!(
        //     binding.owner_charge(&authority, &usages[1..]),
        //     Err(AuthorityError::MissingAuthority),
        //     "usages of another authority are rejected"
        // );
        prop_assert_eq!(
            binding.owner_charge(&authority, &usages[1..], &comm_usages[1..]),
            Err(AuthorityError::MissingAuthority),
            "usages of another authority are rejected"
        );
        prop_assert_eq!(
            binding.owner_charge(&authority, usages, &comm_usages[1..]),
            Err(AuthorityError::MissingAuthority),
            "COMM usages of another authority are rejected"
        );
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): Rule 3 takes one
    // part once, from a vault that the table marks funded, with no fallback (S3). The
    // documentation was:
    // /// A compound share is paid exactly: by the vault when its budget covers
    // /// the share (Rule 3), else by every atom with one equal part for each
    // /// occurrence (Rule 2), else not at all. Rule 2 never draws the vault, and
    // /// a refused share draws nothing.
    /// A compound share is paid exactly: by a funded vault with one part
    /// when its budget covers the part (Rule 3), else not at all; by every
    /// atom of a vault that is not funded, with one equal part for each
    /// occurrence (Rule 2), else not at all. Rule 2 never draws the vault, and
    /// a refused share draws nothing.
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the parts and the budgets are U256
    // token amounts (D1), so the generators add the token range. A part times the units above the
    // token maximum gives a share without an amount, which is refused. The share sets its amount
    // directly, because the helper widens a u128 amount, and the allocation does not read the
    // usage. The BigInt oracle checks the atom budgets and the draws. It was:
    // #[test]
    // fn compound_split_is_exact_and_all_or_nothing(
    //     atom_bytes in prop::collection::vec(1_u8..5, 2..6),
    //     part in prop_oneof![Just(0_u64), 1_u64..1000, Just(u64::MAX / 8)],
    //     vault_slack in 0_u64..3,
    //     vault_budget in prop_oneof![Just(0_u64), 0_u64..4000, Just(u64::MAX)],
    //     atom_budgets in prop::collection::vec(prop_oneof![Just(0_u64), 0_u64..6000, Just(u64::MAX)], 4),
    // ) {
    //     let signature = compound(&atom_bytes);
    //     let Some(OwnerPurseSet::Compound { vault, atoms }) = locate(&signature) else {
    //         panic!("a compound of owner grounds has compound purses");
    //     };
    //     let units = atoms.len() as u128;
    //     let amount = u128::from(part) * units;
    //     let mut budgets: BTreeMap<[u8; 32], u64> = BTreeMap::new();
    //     budgets.insert(vault.custody, if vault_slack == 0 {
    //         u64::try_from(amount).unwrap_or(u64::MAX)
    //     } else {
    //         vault_budget
    //     });
    //     for (index, byte) in (1_u8..5).enumerate() {
    //         budgets.insert([byte; 32], atom_budgets[index]);
    //     }
    //     let owned = charge(vec![compound_share(vault.clone(), atoms.to_vec(), amount)]);
    //     let result = allocate(
    //         &owned,
    //         &|purse: &OwnerPurse| budgets.get(&purse.custody).copied(),
    //         UnlistedRule::Strict,
    //         false,
    //         None,
    //     );
    //
    //     let mut multiplicity: BTreeMap<[u8; 32], u128> = BTreeMap::new();
    //     for atom in atoms.iter() {
    //         *multiplicity.entry(atom.custody).or_insert(0) += 1;
    //     }
    //     let vault_pays = u128::from(budgets[&vault.custody]) >= amount;
    //     let atoms_pay = multiplicity.iter().all(|(custody, count)| {
    //         u128::from(budgets[custody]) >= u128::from(part) * count
    //     });
    //     let expected = if amount == 0 {
    //         Ok(ResourceMultiset::default())
    //     } else if vault_pays {
    //         Ok(multiset(&[(vault.custody, u64::try_from(amount).expect("covered by a u64 budget"))]))
    //     } else if atoms_pay {
    //         Ok(ResourceMultiset(
    //             multiplicity
    //                 .iter()
    //                 .map(|(custody, count)| {
    //                     (*custody, u64::try_from(u128::from(part) * count).expect("covered by a u64 budget"))
    //                 })
    //                 .filter(|(_, amount)| *amount > 0)
    //                 .collect(),
    //         ))
    //     } else {
    //         Err(OwnerShortfall)
    //     };
    //     prop_assert_eq!(&result, &expected);
    //     if let Ok(draws) = result {
    //         prop_assert_eq!(draws.0.values().map(|amount| u128::from(*amount)).sum::<u128>(), amount);
    //         if !vault_pays {
    //             prop_assert_eq!(draws.get(&vault.custody), 0);
    //         }
    //     }
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the test also draws
    // whether the vault is funded, and a funded vault pays one part (S3). It was:
    // #[test]
    // fn compound_split_is_exact_and_all_or_nothing(
    //     atom_bytes in prop::collection::vec(1_u8..5, 2..6),
    //     part in prop_oneof![
    //         Just(U256::ZERO),
    //         (1_u64..1000).prop_map(U256::from_u64),
    //         Just(U256::from_u64(u64::MAX / 8)),
    //         token_amount(),
    //     ],
    //     vault_slack in 0_u64..3,
    //     vault_budget in prop_oneof![
    //         Just(U256::ZERO),
    //         (0_u64..4000).prop_map(U256::from_u64),
    //         Just(U256::from_u64(u64::MAX)),
    //         token_amount(),
    //     ],
    //     atom_budgets in prop::collection::vec(
    //         prop_oneof![
    //             Just(U256::ZERO),
    //             (0_u64..6000).prop_map(U256::from_u64),
    //             Just(U256::from_u64(u64::MAX)),
    //             token_amount(),
    //         ],
    //         4,
    //     ),
    // ) {
    //     let signature = compound(&atom_bytes);
    //     let Some(OwnerPurseSet::Compound { vault, atoms }) = locate(&signature) else {
    //         panic!("a compound of owner grounds has compound purses");
    //     };
    //     let units = atoms.len() as u64;
    //     let amount = part.mul_u64(units);
    //     let mut budgets: BTreeMap<[u8; 32], U256> = BTreeMap::new();
    //     budgets.insert(vault.custody, if vault_slack == 0 {
    //         amount.unwrap_or(U256::MAX)
    //     } else {
    //         vault_budget
    //     });
    //     for (index, byte) in (1_u8..5).enumerate() {
    //         budgets.insert([byte; 32], atom_budgets[index]);
    //     }
    //     let owned = charge(vec![OwnerRegionShare {
    //         amount,
    //         ..compound_share(vault.clone(), atoms.to_vec(), 0)
    //     }]);
    //     let result = allocate(
    //         &owned,
    //         &|purse: &OwnerPurse| budgets.get(&purse.custody).copied(),
    //         UnlistedRule::Strict,
    //         false,
    //         None,
    //     );
    //
    //     let mut multiplicity: BTreeMap<[u8; 32], u64> = BTreeMap::new();
    //     for atom in atoms.iter() {
    //         *multiplicity.entry(atom.custody).or_insert(0) += 1;
    //     }
    //     let vault_pays = amount.is_some_and(|amount| budgets[&vault.custody] >= amount);
    //     let atoms_pay = multiplicity.iter().all(|(custody, count)| {
    //         exact(budgets[custody]) >= exact(part) * BigInt::from(*count)
    //     });
    //     let expected = match amount {
    //         None => Err(OwnerShortfall),
    //         Some(amount) if amount.is_zero() => Ok(TokenMultiset::default()),
    //         Some(amount) if vault_pays => Ok(TokenMultiset(BTreeMap::from([(vault.custody, amount)]))),
    //         Some(_) if atoms_pay => Ok(TokenMultiset(
    //             multiplicity
    //                 .iter()
    //                 .map(|(custody, count)| {
    //                     (*custody, part.mul_u64(*count).expect("an equal part of a token amount fits"))
    //                 })
    //                 .filter(|(_, amount)| !amount.is_zero())
    //                 .collect(),
    //         )),
    //         Some(_) => Err(OwnerShortfall),
    //     };
    //     prop_assert_eq!(&result, &expected);
    //     if let Ok(draws) = result {
    //         prop_assert_eq!(
    //             draws.0.values().map(|amount| exact(*amount)).sum::<BigInt>(),
    //             exact(amount.expect("a granted share has an amount"))
    //         );
    //         if !vault_pays {
    //             prop_assert_eq!(draws.get(&vault.custody), U256::ZERO);
    //         }
    //     }
    // }
    #[test]
    fn compound_split_is_exact_and_all_or_nothing(
        atom_bytes in prop::collection::vec(1_u8..5, 2..6),
        part in prop_oneof![
            Just(U256::ZERO),
            (1_u64..1000).prop_map(U256::from_u64),
            Just(U256::from_u64(u64::MAX / 8)),
            token_amount(),
        ],
        vault_slack in 0_u64..3,
        vault_budget in prop_oneof![
            Just(U256::ZERO),
            (0_u64..4000).prop_map(U256::from_u64),
            Just(U256::from_u64(u64::MAX)),
            token_amount(),
        ],
        atom_budgets in prop::collection::vec(
            prop_oneof![
                Just(U256::ZERO),
                (0_u64..6000).prop_map(U256::from_u64),
                Just(U256::from_u64(u64::MAX)),
                token_amount(),
            ],
            4,
        ),
        funded in any::<bool>(),
    ) {
        let signature = compound(&atom_bytes);
        let Some(OwnerPurseSet::Compound { vault, atoms }) = locate(&signature) else {
            panic!("a compound of owner grounds has compound purses");
        };
        let units = atoms.len() as u64;
        let amount = part.mul_u64(units);
        let mut budgets: BTreeMap<[u8; 32], U256> = BTreeMap::new();
        budgets.insert(vault.custody, match vault_slack {
            0 => part,
            1 => part.monus(U256::ONE),
            _ => vault_budget,
        });
        for (index, byte) in (1_u8..5).enumerate() {
            budgets.insert([byte; 32], atom_budgets[index]);
        }
        let owned = charge(vec![OwnerRegionShare {
            amount,
            vault_funded: funded,
            ..compound_share(vault.clone(), atoms.to_vec(), 0)
        }]);
        let result = allocate(
            &owned,
            &|purse: &OwnerPurse| budgets.get(&purse.custody).copied(),
            UnlistedRule::Strict,
            false,
            None,
        );

        let mut multiplicity: BTreeMap<[u8; 32], u64> = BTreeMap::new();
        for atom in atoms.iter() {
            *multiplicity.entry(atom.custody).or_insert(0) += 1;
        }
        let vault_pays = funded && budgets[&vault.custody] >= part;
        let atoms_pay = multiplicity.iter().all(|(custody, count)| {
            exact(budgets[custody]) >= exact(part) * BigInt::from(*count)
        });
        let expected = match amount {
            None => Err(OwnerShortfall),
            Some(amount) if amount.is_zero() => Ok(TokenMultiset::default()),
            Some(_) if vault_pays => Ok(TokenMultiset(BTreeMap::from([(vault.custody, part)]))),
            Some(_) if funded => Err(OwnerShortfall),
            Some(_) if atoms_pay => Ok(TokenMultiset(
                multiplicity
                    .iter()
                    .map(|(custody, count)| {
                        (*custody, part.mul_u64(*count).expect("an equal part of a token amount fits"))
                    })
                    .filter(|(_, amount)| !amount.is_zero())
                    .collect(),
            )),
            Some(_) => Err(OwnerShortfall),
        };
        prop_assert_eq!(&result, &expected);
        if let Ok(draws) = result {
            let paid = match funded {
                true => exact(part),
                false => exact(amount.expect("a granted share has an amount")),
            };
            prop_assert_eq!(draws.0.values().map(|amount| exact(*amount)).sum::<BigInt>(), paid);
            if !vault_pays {
                prop_assert_eq!(draws.get(&vault.custody), U256::ZERO);
            }
        }
    }
}

/// A random owner charge over the purses `[byte; 32]` for bytes `1..8`, with
/// single and compound shares, a transferee and one level of restorations.
fn arb_charge() -> impl Strategy<Value = OwnerCharge> {
    let purse_set = prop_oneof![
        Just(None),
        (1_u8..8).prop_map(|byte| Some(OwnerPurseSet::Single(purse(byte)))),
        (1_u8..8, prop::collection::vec(1_u8..8, 2..4)).prop_map(|(vault, atoms)| {
            Some(OwnerPurseSet::Compound {
                vault: purse(vault),
                atoms: atoms.into_iter().map(purse).collect::<Vec<_>>().into(),
            })
        }),
    ];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a share amount is an optional U256
    // token amount (D1). A price of 1 gives the old amounts; token-range prices add amounts above
    // the u64 maximum and products above the token maximum, which have no amount.
    // let share = (purse_set.clone(), prop_oneof![
    //     Just(0_u64),
    //     1_u64..200,
    //     Just(u64::MAX / 4),
    //     Just(u64::MAX)
    // ])
    //     .prop_map(|(purses, part)| {
    //         let units = match purses.as_ref() {
    //             Some(OwnerPurseSet::Compound { atoms, .. }) => atoms.len() as u64,
    //             _ => 1,
    //         };
    //         OwnerRegionShare {
    //             purses,
    //             units,
    //             usage: part,
    //             amount: u128::from(part) * u128::from(units),
    //         }
    //     });
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): a share also
    // has a COMM part and, for a compound, a funded mark. Its usage is the part times the units,
    // as in a region of the meter, so that every part of a compound share divides by its units;
    // a compound part is at most `u64::MAX / units`. It was:
    // let share = (
    //     purse_set.clone(),
    //     prop_oneof![Just(0_u64), 1_u64..200, Just(u64::MAX / 4), Just(u64::MAX)],
    //     prop_oneof![Just(U256::ONE), token_amount()],
    // )
    //     .prop_map(|(purses, part, price)| {
    //         let units = match purses.as_ref() {
    //             Some(OwnerPurseSet::Compound { atoms, .. }) => atoms.len() as u64,
    //             _ => 1,
    //         };
    //         OwnerRegionShare {
    //             purses,
    //             units,
    //             usage: part,
    //             amount: price.mul_u64(part).and_then(|amount| amount.mul_u64(units)),
    //         }
    //     });
    let share = (
        purse_set.clone(),
        prop_oneof![Just(0_u64), 1_u64..200, Just(u64::MAX / 4), Just(u64::MAX)],
        prop_oneof![Just(U256::ONE), token_amount()],
        prop_oneof![Just(0_u64), 0_u64..200, Just(u64::MAX)],
        any::<bool>(),
    )
        .prop_map(|(purses, part, price, comm, funded)| {
            let units = match purses.as_ref() {
                Some(OwnerPurseSet::Compound { atoms, .. }) => atoms.len() as u64,
                _ => 1,
            };
            let part = part.min(u64::MAX / units);
            let comm_part = comm.min(part);
            OwnerRegionShare {
                vault_funded: funded
                    && matches!(purses.as_ref(), Some(OwnerPurseSet::Compound { .. })),
                purses,
                units,
                usage: part * units,
                amount: price.mul_u64(part).and_then(|amount| amount.mul_u64(units)),
                comm_usage: comm_part * units,
                comm_amount: price
                    .mul_u64(comm_part)
                    .and_then(|amount| amount.mul_u64(units)),
            }
        });
    let shares = prop::collection::vec(share, 0..5);
    (
        shares.clone(),
        prop_oneof![Just(None), purse_set.prop_map(Some)],
        prop::collection::vec(shares, 0..3),
    )
        .prop_map(|(shares, transferee, restorations)| OwnerCharge {
            shares,
            transferee,
            restorations: restorations
                .into_iter()
                .enumerate()
                .map(|(index, shares)| ([index as u8; 32], charge(shares)))
                .collect(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U).
            transferee_vault_funded: false,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5).
            holds: Vec::new(),
        })
}

fn arb_rule() -> impl Strategy<Value = UnlistedRule> {
    prop_oneof![
        Just(UnlistedRule::Play),
        Just(UnlistedRule::Strict),
        Just(UnlistedRule::Lenient),
    ]
}

/// The budgets of a listed subset of the purses `1..8`.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token amounts (D1),
// so the generator adds the token range to the old u64 cases.
// fn arb_listed() -> impl Strategy<Value = BTreeMap<[u8; 32], u64>> {
//     prop::collection::btree_map(
//         (1_u8..8).prop_map(|byte| [byte; 32]),
//         prop_oneof![Just(0_u64), 0_u64..1000, Just(u64::MAX)],
//         0..8,
//     )
// }
fn arb_listed() -> impl Strategy<Value = BTreeMap<[u8; 32], U256>> {
    prop::collection::btree_map(
        (1_u8..8).prop_map(|byte| [byte; 32]),
        prop_oneof![
            Just(U256::ZERO),
            (0_u64..1000).prop_map(U256::from_u64),
            Just(U256::from_u64(u64::MAX)),
            token_amount(),
        ],
        0..8,
    )
}

/// Every share of a charge and of its restorations, in allocation order.
fn every_share(charge: &OwnerCharge) -> Vec<&OwnerRegionShare> {
    let mut shares: Vec<&OwnerRegionShare> = charge.shares.iter().collect();
    for (_, restoration) in &charge.restorations {
        shares.extend(restoration.shares.iter());
    }
    shares
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): the least and
/// the most of `value` that a granted allocation pays for `shares` (S3). A share without an
/// amount, or with amount 0, pays nothing. A single share pays all of its value. A compound
/// share whose vault the table marks funded pays one part, `value / units` (Rule 3). A compound
/// share whose unlisted vault has a budget (`unlisted_vault_pays`) pays one part when the vault
/// pays and all of it when the atoms pay (Rule 2). Any other compound share pays all of it under
/// Rule 2.
fn paid_bounds(
    shares: &[&OwnerRegionShare],
    value: &dyn Fn(&OwnerRegionShare) -> BigInt,
    unlisted_vault_pays: &dyn Fn(&OwnerPurse) -> bool,
) -> (BigInt, BigInt) {
    let mut least = BigInt::from(0_u8);
    let mut most = BigInt::from(0_u8);
    for share in shares {
        if share.amount.is_none_or(|amount| amount.is_zero()) {
            continue;
        }
        let whole = value(share);
        let part = &whole / BigInt::from(share.units.max(1));
        match share.purses.as_ref() {
            Some(OwnerPurseSet::Compound { .. }) if share.vault_funded => {
                least += &part;
                most += part;
            }
            Some(OwnerPurseSet::Compound { vault, .. }) if unlisted_vault_pays(vault) => {
                least += part;
                most += whole;
            }
            _ => {
                least += &whole;
                most += whole;
            }
        }
    }
    (least, most)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the values of a share
/// that the sums of each purse split: the REV, the COMM REV, the byte REV, the COMM phlo and
/// the byte phlo.
fn share_values() -> [Box<dyn Fn(&OwnerRegionShare) -> BigInt>; 5] {
    let amount = |share: &OwnerRegionShare| share.amount.map(exact).unwrap_or_default();
    let comm_amount = |share: &OwnerRegionShare| share.comm_amount.map(exact).unwrap_or_default();
    [
        Box::new(amount),
        Box::new(comm_amount),
        Box::new(move |share: &OwnerRegionShare| amount(share) - comm_amount(share)),
        Box::new(|share: &OwnerRegionShare| BigInt::from(share.comm_usage)),
        Box::new(|share: &OwnerRegionShare| {
            BigInt::from(share.usage) - BigInt::from(share.comm_usage)
        }),
    ]
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the same five values
/// summed over the purse sums of one part.
fn totals_values(totals: &BTreeMap<[u8; 32], OwnerPurseTotals>) -> [BigInt; 5] {
    let mut sums: [BigInt; 5] = Default::default();
    for purse in totals.values() {
        sums[0] += exact(purse.rev().expect("the REV of a purse fits"));
        sums[1] += exact(purse.comm_rev);
        sums[2] += exact(purse.byte_rev);
        sums[3] += BigInt::from(purse.comm_phlo);
        sums[4] += BigInt::from(purse.byte_phlo);
    }
    sums
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Whatever the view, the rule and the room, a granted allocation draws
    /// each purse within its budget, pays every share exactly, and leaves
    /// each transferee a positive budget (A5). An unlisted purse pays only
    /// under the lenient rule with a free room.
    /// (The ca-canary merge of 2026-11-25, DR-139 item 25, step 5, corrected this text: every
    /// share is paid by its rule, and a compound share whose vault pays costs one part.)
    #[test]
    fn allocate_never_overdraws_any_view(
        owned in arb_charge(),
        listed in arb_listed(),
        rule in arb_rule(),
        room_free in any::<bool>(),
    ) {
        let notes = OwnerNotes::default();
        let result = allocate(
            &owned,
            &|purse: &OwnerPurse| listed.get(&purse.custody).copied(),
            rule,
            room_free,
            Some(&notes),
        );
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): budgets and draws are U256 token
        // amounts (D1). The lenient budget of an unlisted purse is the U256 maximum (it was
        // u128::MAX), and the BigInt oracle sums the draws and the shares. A granted share has an
        // amount; this replaces the u64 bound of the old budgets.
        // let budget = |custody: &[u8; 32]| -> u128 {
        //     match (listed.get(custody), rule, room_free) {
        //         (Some(budget), _, _) => u128::from(*budget),
        //         (None, UnlistedRule::Lenient, true) => u128::MAX,
        //         (None, _, _) => 0,
        //     }
        // };
        // if let Ok(draws) = result {
        //     for (custody, amount) in &draws.0 {
        //         prop_assert!(u128::from(*amount) <= budget(custody), "an overdrawn purse");
        //     }
        //     let paid: u128 = draws.0.values().map(|amount| u128::from(*amount)).sum();
        //     let owed: u128 = every_share(&owned).iter().map(|share| share.amount).sum();
        //     prop_assert_eq!(paid, owed, "every share is paid exactly");
        //     prop_assert!(
        //         every_share(&owned).iter().all(|share| share.amount <= u128::from(u64::MAX)),
        //         "no share above u64::MAX is granted"
        //     );
        //     let remaining =
        //         |purse: &OwnerPurse| budget(&purse.custody) - u128::from(draws.get(&purse.custody));
        //     if let Some(transferee) = owned.transferee.as_ref() {
        //         match transferee {
        //             None => prop_assert!(false, "a forgeable transferee never passes"),
        //             Some(OwnerPurseSet::Single(purse)) => prop_assert!(remaining(purse) > 0),
        //             Some(OwnerPurseSet::Compound { vault, atoms }) => prop_assert!(
        //                 remaining(vault) > 0 || atoms.iter().all(|atom| remaining(atom) > 0)
        //             ),
        //         }
        //     }
        // }
        let budget = |custody: &[u8; 32]| -> U256 {
            match (listed.get(custody), rule, room_free) {
                (Some(budget), _, _) => *budget,
                (None, UnlistedRule::Lenient, true) => U256::MAX,
                (None, _, _) => U256::ZERO,
            }
        };
        if let Ok(draws) = result {
            for (custody, amount) in &draws.0 {
                prop_assert!(*amount <= budget(custody), "an overdrawn purse");
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): a compound
            // share whose vault pays costs one part (S3), so the draws lie between the bounds of
            // `paid_bounds`, which are equal when no vault can pay. It was:
            // let paid: BigInt = draws.0.values().map(|amount| exact(*amount)).sum();
            // let owed: BigInt = every_share(&owned).iter().filter_map(|share| share.amount).map(exact).sum();
            // prop_assert_eq!(paid, owed, "every share is paid exactly");
            let paid: BigInt = draws.0.values().map(|amount| exact(*amount)).sum();
            let unlisted_vault_pays = |vault: &OwnerPurse| {
                !listed.contains_key(&vault.custody)
                    && matches!(rule, UnlistedRule::Lenient)
                    && room_free
            };
            let [rev, ..] = share_values();
            let (least, most) = paid_bounds(&every_share(&owned), &rev, &unlisted_vault_pays);
            prop_assert!(least <= paid && paid <= most, "every share is paid by its rule");
            prop_assert!(
                every_share(&owned).iter().all(|share| share.amount.is_some()),
                "no share above the token maximum is granted"
            );
            let remaining = |purse: &OwnerPurse| {
                budget(&purse.custody)
                    .checked_sub(draws.get(&purse.custody))
                    .expect("a granted draw stays within its budget")
            };
            if let Some(transferee) = owned.transferee.as_ref() {
                match transferee {
                    None => prop_assert!(false, "a forgeable transferee never passes"),
                    Some(OwnerPurseSet::Single(purse)) => prop_assert!(!remaining(purse).is_zero()),
                    Some(OwnerPurseSet::Compound { vault, atoms }) => prop_assert!(
                        !remaining(vault).is_zero() || atoms.iter().all(|atom| !remaining(atom).is_zero())
                    ),
                }
            }
        }
    }

    /// An unlisted purse has budget 0 in play: play decides as the strict
    /// rule does, and as the strict rule with the purse listed at 0. Play
    /// notes exactly the unlisted purses that the allocation consulted, each
    /// once, when the table has room, and none when the table is full.
    #[test]
    fn unknown_purse_is_zero_and_noted_in_play(
        owned in arb_charge(),
        listed in arb_listed(),
        room_free in any::<bool>(),
    ) {
        let consulted = RefCell::new(BTreeSet::new());
        let strict = allocate(
            &owned,
            &recording_view(&listed, &consulted),
            UnlistedRule::Strict,
            room_free,
            None,
        );
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token
        // amounts (D1).
        // let zeroed: BTreeMap<[u8; 32], u64> = (1_u8..8)
        //     .map(|byte| ([byte; 32], listed.get(&[byte; 32]).copied().unwrap_or(0)))
        //     .collect();
        let zeroed: BTreeMap<[u8; 32], U256> = (1_u8..8)
            .map(|byte| ([byte; 32], listed.get(&[byte; 32]).copied().unwrap_or(U256::ZERO)))
            .collect();
        let listed_at_zero = allocate(
            &owned,
            &|purse: &OwnerPurse| zeroed.get(&purse.custody).copied(),
            UnlistedRule::Strict,
            room_free,
            None,
        );
        let notes = OwnerNotes::default();
        let play = allocate(
            &owned,
            &|purse: &OwnerPurse| listed.get(&purse.custody).copied(),
            UnlistedRule::Play,
            room_free,
            Some(&notes),
        );
        prop_assert_eq!(&play, &strict);
        prop_assert_eq!(&play, &listed_at_zero);

        let noted = notes.drain();
        let noted_set: BTreeSet<[u8; 32]> = noted.iter().map(|purse| purse.custody).collect();
        prop_assert_eq!(noted.len(), noted_set.len(), "each purse is noted once");
        let expected: BTreeSet<[u8; 32]> = if room_free {
            consulted
                .borrow()
                .iter()
                .filter(|custody| !listed.contains_key(*custody))
                .copied()
                .collect()
        } else {
            BTreeSet::new()
        };
        prop_assert_eq!(noted_set, expected);
        prop_assert!(!notes.any());
    }

    /// Added by G3 (DR-135, G-4): `allocate_parts` decides as `allocate`
    /// does and draws the same total. The main part pays exactly the shares
    /// of the main charge, each restoration part pays exactly the shares of
    /// its restoration, and the parts sum to the total.
    /// (The ca-canary merge of 2026-11-25, DR-139 items 3 and 25, step 5, corrected this text: a
    /// share pays by its rule, one part when a vault pays (`paid_bounds`), and each part also
    /// keeps the COMM and byte sums of each purse, whose REV is the purse's draw.)
    #[test]
    fn allocate_parts_splits_the_draws_by_part(
        owned in arb_charge(),
        listed in arb_listed(),
        rule in arb_rule(),
        room_free in any::<bool>(),
    ) {
        let view = |purse: &OwnerPurse| listed.get(&purse.custody).copied();
        let whole = allocate(&owned, &view, rule, room_free, None);
        let parts = allocate_parts(&owned, &view, rule, room_free, None);
        prop_assert_eq!(whole.as_ref().ok(), parts.as_ref().ok().map(|draws| &draws.total));
        prop_assert_eq!(whole.is_ok(), parts.is_ok());
        if let Ok(parts) = parts {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): draws and share amounts are
            // U256 token amounts in a TokenMultiset (D1), so the BigInt oracle sums them; a granted
            // share has an amount.
            // let paid = |draws: &ResourceMultiset<[u8; 32]>| -> u128 {
            //     draws.0.values().map(|amount| u128::from(*amount)).sum()
            // };
            // let owed = |charge: &OwnerCharge| -> u128 {
            //     charge.shares.iter().map(|share| share.amount).sum()
            // };
            let paid = |draws: &TokenMultiset<[u8; 32]>| -> BigInt {
                draws.0.values().map(|amount| exact(*amount)).sum()
            };
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): a
            // compound share whose vault pays costs one part (S3), so each part lies between the
            // bounds of `paid_bounds`. The draws of each purse in a part equal its COMM and byte
            // sums, and each sum of the part lies between its bounds too. It was:
            // let owed = |charge: &OwnerCharge| -> BigInt {
            //     charge
            //         .shares
            //         .iter()
            //         .map(|share| exact(share.amount.expect("a granted share has an amount")))
            //         .sum()
            // };
            // prop_assert_eq!(parts.restorations.len(), owned.restorations.len());
            // prop_assert_eq!(paid(&parts.main), owed(&owned));
            // let mut sum = parts.main.clone();
            // for (part, (_, restoration)) in parts.restorations.iter().zip(&owned.restorations) {
            //     prop_assert_eq!(paid(part), owed(restoration));
            //     sum = sum.checked_add(part).expect("the parts of a granted allocation fit");
            // }
            // prop_assert_eq!(sum, parts.total);
            let unlisted_vault_pays = |vault: &OwnerPurse| {
                !listed.contains_key(&vault.custody)
                    && matches!(rule, UnlistedRule::Lenient)
                    && room_free
            };
            let values = share_values();
            let check_part = |draws: &TokenMultiset<[u8; 32]>,
                              totals: &BTreeMap<[u8; 32], OwnerPurseTotals>,
                              charge: &OwnerCharge|
             -> Result<(), TestCaseError> {
                prop_assert_eq!(draws.0.len(), totals.len());
                for (custody, purse) in totals {
                    prop_assert_eq!(purse.rev(), Some(draws.get(custody)));
                }
                let sums = totals_values(totals);
                prop_assert_eq!(&sums[0], &paid(draws));
                let shares: Vec<&OwnerRegionShare> = charge.shares.iter().collect();
                for (value, sum) in values.iter().zip(&sums) {
                    let (least, most) = paid_bounds(&shares, value.as_ref(), &unlisted_vault_pays);
                    prop_assert!(least <= *sum && *sum <= most, "each sum of a part is paid by its rule");
                }
                Ok(())
            };
            prop_assert_eq!(parts.restorations.len(), owned.restorations.len());
            prop_assert_eq!(parts.restoration_totals.len(), owned.restorations.len());
            check_part(&parts.main, &parts.main_totals, &owned)?;
            let mut sum = parts.main.clone();
            for ((part, totals), (_, restoration)) in parts
                .restorations
                .iter()
                .zip(&parts.restoration_totals)
                .zip(&owned.restorations)
            {
                check_part(part, totals, restoration)?;
                sum = sum.checked_add(part).expect("the parts of a granted allocation fit");
            }
            prop_assert_eq!(sum, parts.total);
        }
    }
}

/// The binding tells a client region from an owner region by the lane of
/// its signature. A Unit region is neither, and a region without a signature
/// is an error. The binding locates purses with its locator and keeps its
/// table.
#[test]
fn the_binding_tells_client_and_owner_regions_apart() {
    let client = ground(CLIENT);
    let owner = ground(1);
    let binding = binding(std::slice::from_ref(&client), OwnerTable::empty(2));
    let region = |signature: &CostSignature| {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so
        // the literal amounts widen. It was: `priced_cost_region(signature, b"binding", 0,
        // 5).expect("a region")`
        priced_cost_region(signature, b"binding", 0, U256::from_u64(5)).expect("a region")
    };
    assert!(binding
        .is_client_signature(&client)
        .expect("a canonical signature"));
    assert!(!binding
        .is_client_signature(&owner)
        .expect("a canonical signature"));
    assert!(!binding.is_owner_region(&region(&client)).expect("a region"));
    assert!(binding.is_owner_region(&region(&owner)).expect("a region"));
    assert!(!binding.is_owner_region(&region(&unit())).expect("a region"));
    assert_eq!(
        binding.is_owner_region(&CostRegion::default()),
        Err(AuthorityError::MissingSignature)
    );
    assert_eq!(
        binding.locate(&owner),
        Some(OwnerPurseSet::Single(purse(1)))
    );
    assert_eq!(binding.locate(&ground(FORGEABLE)), None);
    assert_eq!(binding.table(), &OwnerTable::empty(2));
}

// Added by G3 (DR-135, S3): the context of a fired body (R1, A1, R11).

/// A region of `signature` at `price`, with an identity from `entropy`.
fn priced(signature: &CostSignature, entropy: &[u8], price: u64) -> CostRegion {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1); the
    // helper keeps its u64 price and widens it.
    // priced_cost_region(signature, entropy, 0, price).expect("a region")
    priced_cost_region(signature, entropy, 0, U256::from_u64(price)).expect("a region")
}

/// A Unit residue region with identity `id` that records `caller`.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a residue region records
/// no caller, so the fixture takes none.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
// fn residue(id: &[u8], caller: Option<&RegionOwner>) -> CostRegion {
fn residue(id: &[u8]) -> CostRegion {
    CostRegion {
        instance_id: Blake2b256::hash(id.to_vec()),
        signature: Some(unit()),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so
        // the literal amounts widen. It was: `price: 0,`
        price: stored_price_bytes(U256::ZERO),
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // caller: caller.map(|owner| CostCaller {
        //     signature: Some(owner.signature.clone()),
        //     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a stored price is 32 bytes
        //     // (D4): the bytes of the U256 owner price.
        //     // price: owner.price,
        //     price: stored_price_bytes(owner.price),
        // }),
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
        firing_limit: None,
    }
}

/// A seal of `regions` in the given order. A context reads regions in seal
/// order, so the tests keep the order explicit.
fn sealed(regions: Vec<CostRegion>) -> CostAuthority { CostAuthority { regions } }

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context of a fired body reads
// no data, so no test builds a datum (`datum`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding/tests.rs | sed -n '1031,1039p'

fn region_owner(signature: CostSignature, price: u64) -> RegionOwner {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner price is a U256 token
    // amount (D1); the helper keeps its u64 price and widens it.
    // RegionOwner { signature, price }
    RegionOwner {
        signature,
        price: U256::from_u64(price),
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6).
        firing_limit: None,
    }
}

fn owner_context(signature: CostSignature, price: u64) -> BodyContext {
    BodyContext {
        system: false,
        owner: Some(region_owner(signature, price)),
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
        // caller: None,
        // // Added by G3 (DR-135, S3b): the data of these tests bind no value.
        // held: HeldMap::default(),
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)).
        own_origin: false,
    }
}

/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body has no
/// caller, so the context of a system body takes none.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
// fn system_context(caller: Option<RegionOwner>) -> BodyContext {
fn system_context() -> BodyContext {
    BodyContext {
        system: true,
        owner: None,
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
        // caller,
        // // Added by G3 (DR-135, S3b): the data of these tests bind no value.
        // held: HeldMap::default(),
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)).
        own_origin: false,
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context of a fired body reads
// no data, so no test builds a datum that binds code (`code`, `binding_datum`). Restore (the text
// is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding/tests.rs | sed -n '1071,1086p'

/// A compound whose elements are out of canonical order.
fn unsorted_compound() -> CostSignature {
    let signature = CostSignature {
        value: Some(Value::Compound(CostSignatureCompound {
            elements: vec![ground(2), ground(1)],
        })),
    };
    assert_eq!(
        canonical_cost_signature(&signature),
        Err(AuthorityError::NonCanonicalSignature),
        "the fixture is not canonical"
    );
    signature
}

/// Without a binding, a fired body runs in the DR-101 context of dev (R11):
/// the system flag alone. The seals are not read, so even a malformed seal
/// gives that context.
#[test]
fn without_a_binding_the_body_context_is_the_dev_context() {
    let owner = sealed(vec![priced(&ground(1), b"owner", 7)]);
    let malformed = sealed(vec![CostRegion::default()]);
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads no data. It
    // was:
    // let data = [datum(owner.clone()), datum(malformed.clone())];
    for system in [false, true] {
        for seal in [None, Some(&owner), Some(&malformed)] {
            assert_eq!(
                // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution,
                // decision 9): the running deploy id, which no seal of this test has. It was:
                // body_context(None, seal, &data, system).expect("no binding reads no seal"),
                // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads
                // no data and so no deploy id. It was:
                // body_context(None, seal, &data, &[0; 32], system)
                //     .expect("no binding reads no seal"),
                body_context(None, seal, system).expect("no binding reads no seal"),
                BodyContext {
                    system,
                    owner: None,
                    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308).
                    // It was:
                    // caller: None,
                    // // Added by G3 (DR-135, S3b): no held values (H7).
                    // held: HeldMap::default(),
                    // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)).
                    own_origin: false,
                }
            );
        }
    }
}

/// A fired owner body runs for the distinct canonical non-Unit signatures of
/// its seal (R1). One signature stays as it is. Several form their canonical
/// compound, whose flatten keeps the multiplicity of each atom. The price is
/// the minimum price of their regions. An owner on a client lane is no
/// owner, because the running deployment pays for its own lanes.
#[test]
fn an_owner_body_runs_for_the_owner_of_its_seal() {
    let binding = binding(&[ground(CLIENT)], OwnerTable::empty(2));
    let context = |regions: Vec<CostRegion>| {
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
        // the running deploy id, which no seal of this test has. It was:
        // body_context(Some(&binding), Some(&sealed(regions)), &[], false)
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads no data
        // and so no deploy id. It was:
        // body_context(Some(&binding), Some(&sealed(regions)), &[], &[0; 32], false)
        //     .expect("a well-formed seal")
        body_context(Some(&binding), Some(&sealed(regions)), false).expect("a well-formed seal")
    };
    assert_eq!(
        context(vec![priced(&ground(1), b"a", 7)]),
        owner_context(ground(1), 7)
    );
    assert_eq!(
        context(vec![
            priced(&ground(1), b"a", 9),
            priced(&ground(1), b"b", 7)
        ]),
        owner_context(ground(1), 7),
        "one signature in two regions is one owner at the lower price"
    );
    assert_eq!(
        context(vec![
            priced(&ground(2), b"a", 5),
            priced(&unit(), b"u", 1),
            priced(&ground(1), b"b", 7),
        ]),
        owner_context(compound(&[1, 2]), 5),
        "two signatures are their compound, and a Unit region names no owner"
    );
    assert_eq!(
        context(vec![
            priced(&compound(&[1, 2]), b"a", 3),
            priced(&ground(1), b"b", 4)
        ]),
        owner_context(compound(&[1, 1, 2]), 3),
        "the flatten of a compound and its atom keeps the repeated atom"
    );
    assert_eq!(
        context(vec![priced(&ground(CLIENT), b"a", 7)]),
        BodyContext::default(),
        "an owner on a client lane is no owner"
    );
    assert_eq!(
        context(vec![
            priced(&ground(CLIENT), b"a", 7),
            priced(&ground(1), b"b", 7)
        ]),
        owner_context(compound(&[1, CLIENT]), 7),
        "a compound with a client atom is not on the client lane"
    );
    assert_eq!(
        context(vec![priced(&unit(), b"u", 0)]),
        BodyContext::default()
    );
    assert_eq!(
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
        // the running deploy id, which no seal of this test has. It was:
        // body_context(Some(&binding), None, &[], false).expect("no seal"),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads no data
        // and so no deploy id. It was:
        // body_context(Some(&binding), None, &[], &[0; 32], false).expect("no seal"),
        body_context(Some(&binding), None, false).expect("no seal"),
        BodyContext::default()
    );
}

// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): re-specified as
// `a_system_body_runs_in_residue_mode_with_no_caller` below. A system body reads no recorded
// caller and no data. It was:
// /// A fired system body runs for its caller (A1): the first caller that a
// /// region of its seal records, else the first caller that a datum records,
// /// in data order, else the single owner of the data seals at the minimum
// /// price of its regions. A Unit caller names no owner, so the search goes
// /// on. A caller on a client lane is no caller.
// #[test]
// fn a_system_body_runs_for_its_recorded_caller() {
//     let binding = binding(&[ground(CLIENT)], OwnerTable::empty(2));
//     let context = |seal: CostAuthority, data: &[ListParWithRandom]| {
//         // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
//         // the running deploy id, which no seal of this test has. It was:
//         // body_context(Some(&binding), Some(&seal), data, true).expect("well-formed seals")
//         body_context(Some(&binding), Some(&seal), data, &[0; 32], true).expect("well-formed seals")
//     };
//     let first = region_owner(ground(3), 11);
//     let second = region_owner(ground(4), 5);
//     let third = region_owner(ground(5), 6);
//     let unit_caller = region_owner(unit(), 2);
//     let plain = || sealed(vec![residue(b"plain", None)]);
//
//     assert_eq!(
//         context(
//             sealed(vec![residue(b"r1", None), residue(b"r2", Some(&first))]),
//             &[datum(sealed(vec![residue(b"d", Some(&second))]))],
//         ),
//         system_context(Some(first.clone())),
//         "a caller of the seal comes before a caller of the data"
//     );
//     assert_eq!(
//         context(plain(), &[
//             datum(plain()),
//             datum(sealed(vec![residue(b"d1", Some(&second))])),
//             datum(sealed(vec![residue(b"d2", Some(&third))])),
//         ]),
//         // Changed by G3 (DR-135, S3b H6): a datum that binds no value carries
//         // no code, so it adds no member to K.
//         // system_context(Some(second.clone())),
//         // "the first caller of the data in data order"
//         system_context(None),
//         "data that bind no value name no caller"
//     );
//     let owned_data = [
//         datum(sealed(vec![
//             residue(b"d", Some(&unit_caller)),
//             priced(&ground(6), b"a", 8),
//             priced(&ground(CLIENT), b"c", 1),
//             priced(&unit(), b"u", 1),
//         ])),
//         datum(sealed(vec![priced(&ground(6), b"b", 6)])),
//     ];
//     assert_eq!(
//         context(sealed(vec![residue(b"r", Some(&unit_caller))]), &owned_data),
//         // Changed by G3 (DR-135, S3b H6): the data-owner fallback of S3 is
//         // gone, and data that bind no value carry no code.
//         // system_context(Some(region_owner(ground(6), 6))),
//         // "without a recorded caller, the single owner of the data seals"
//         system_context(None),
//         "without a code-carrying datum, no caller"
//     );
//     assert_eq!(
//         context(plain(), &[
//             datum(sealed(vec![priced(&ground(6), b"a", 8)])),
//             datum(sealed(vec![priced(&ground(7), b"b", 6)])),
//         ]),
//         system_context(None),
//         "two owners of the data seals name no caller"
//     );
//     assert_eq!(
//         context(
//             sealed(vec![residue(b"r", Some(&region_owner(ground(CLIENT), 4)))]),
//             &[datum(sealed(vec![priced(&ground(6), b"a", 8)]))],
//         ),
//         // Changed by G3 (DR-135, S3b H6): K keeps a caller on a client lane.
//         // A held process of the body then runs for the running deployment.
//         // system_context(None),
//         // "a recorded caller on a client lane is no caller"
//         system_context(Some(region_owner(ground(CLIENT), 4))),
//         "a recorded caller on a client lane is the caller"
//     );
//     assert_eq!(context(plain(), &[]), system_context(None));
//     assert_eq!(
//         // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
//         // the running deploy id, which no seal of this test has. It was:
//         // body_context(Some(&binding), None, &[], true).expect("no seal"),
//         body_context(Some(&binding), None, &[], &[0; 32], true).expect("no seal"),
//         system_context(None)
//     );
// }

/// Added by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a fired system body runs in
/// residue mode. Its context has no owner and no caller, for each seal of the test and for no
/// seal. A residue region records no caller, and the context reads no data, so the work of the
/// body is charged to the running deployment (F:267, F:530). It replaces
/// `a_system_body_runs_for_its_recorded_caller`.
#[test]
fn a_system_body_runs_in_residue_mode_with_no_caller() {
    let binding = binding(&[ground(CLIENT)], OwnerTable::empty(2));
    let seals = [
        Some(sealed(vec![residue(b"r1"), residue(b"r2")])),
        Some(sealed(vec![residue(b"plain")])),
        None,
    ];
    for seal in &seals {
        assert_eq!(
            body_context(Some(&binding), seal.as_ref(), true).expect("a system body reads no seal"),
            system_context(),
            "a system body has no owner and no caller"
        );
    }
}

/// Whether `result` is the run error of a malformed stored seal.
fn is_run_error(result: Result<BodyContext, InterpreterError>) -> bool {
    match result {
        Err(InterpreterError::ReduceError(message)) => message.contains("malformed"),
        _ => false,
    }
}

/// A stored seal comes from the reducer, so a malformed region or recorded
/// caller is a run error, never a missing owner. A Unit caller is well
/// formed and names no owner.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a region records no
/// caller, and the context of a system body reads neither its seal nor data. So a malformed seal of
/// an owner body is a run error, and a system body with a malformed seal runs in residue mode.
#[test]
fn a_malformed_stored_seal_is_a_run_error() {
    let binding = binding(&[ground(CLIENT)], OwnerTable::empty(2));
    for region in [CostRegion::default(), CostRegion {
        signature: Some(unsorted_compound()),
        ..priced(&ground(1), b"a", 1)
    }] {
        let seal = sealed(vec![region.clone()]);
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads no data
        // and so no deploy id. It was:
        // assert!(is_run_error(body_context(
        //     Some(&binding),
        //     Some(&seal),
        //     &[],
        //     // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
        //     // the running deploy id, which no seal of this test has.
        //     &[0; 32],
        //     false
        // )));
        assert!(is_run_error(body_context(
            Some(&binding),
            Some(&seal),
            false
        )));
        // Changed by G3 (DR-135, S3b H6): Rule H reads the seal of a datum
        // that binds a value, so the malformed datum binds code.
        // assert!(is_run_error(body_context(
        //     Some(&binding),
        //     Some(&sealed(vec![residue(b"r", None)])),
        //     &[datum(seal)],
        //     true
        // )));
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a system
        // body reads neither its seal nor data, so it runs in residue mode. It was:
        // assert!(is_run_error(body_context(
        //     Some(&binding),
        //     Some(&sealed(vec![residue(b"r", None)])),
        //     &[binding_datum(seal, vec![code()])],
        //     // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
        //     // the running deploy id, which no seal of this test has.
        //     &[0; 32],
        //     true
        // )));
        assert_eq!(
            body_context(Some(&binding), Some(&seal), true).expect("a system body reads no seal"),
            system_context()
        );
    }
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region records no
    // caller, so no caller is malformed and no caller is Unit. It was:
    // for caller in [
    //     CostCaller {
    //         signature: None,
    //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
    //         // so the literal amounts widen. It was: `price: 1,`
    //         price: stored_price_bytes(U256::ONE),
    //     },
    //     CostCaller {
    //         signature: Some(unsorted_compound()),
    //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
    //         // so the literal amounts widen. It was: `price: 1,`
    //         price: stored_price_bytes(U256::ONE),
    //     },
    // ] {
    //     let region = CostRegion {
    //         caller: Some(caller),
    //         ..residue(b"r", None)
    //     };
    //     assert!(is_run_error(body_context(
    //         Some(&binding),
    //         Some(&sealed(vec![region.clone()])),
    //         &[],
    //         // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
    //         // the running deploy id, which no seal of this test has.
    //         &[0; 32],
    //         true
    //     )));
    //     // Changed by G3 (DR-135, S3b H6): the malformed datum binds code, so
    //     // Rule H reads its seal.
    //     // assert!(is_run_error(body_context(
    //     //     Some(&binding),
    //     //     Some(&sealed(vec![residue(b"s", None)])),
    //     //     &[datum(sealed(vec![region]))],
    //     //     true
    //     // )));
    //     assert!(is_run_error(body_context(
    //         Some(&binding),
    //         Some(&sealed(vec![residue(b"s", None)])),
    //         &[binding_datum(sealed(vec![region]), vec![code()])],
    //         // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
    //         // the running deploy id, which no seal of this test has.
    //         &[0; 32],
    //         true
    //     )));
    // }
    // assert_eq!(
    //     body_context(
    //         Some(&binding),
    //         Some(&sealed(vec![residue(b"r", Some(&region_owner(unit(), 1)))])),
    //         &[],
    //         // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9):
    //         // the running deploy id, which no seal of this test has.
    //         &[0; 32],
    //         true
    //     )
    //     .expect("a Unit caller is well formed"),
    //     system_context(None)
    // );
}

/// Added by G3 (DR-135, S5): a continuation whose body is `body`, sealed by
/// `seal`.
fn continuation_of(body: Par, seal: Option<CostAuthority>) -> TaggedContinuation {
    TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(models::rhoapi::ParWithRandom {
            body: Some(body),
            random_state: Vec::new(),
        })),
        guard: None,
        cost_authority: seal,
    }
}

/// Added by G3 (DR-135, S5): a body that is one signed term, a held term when
/// `held_price` is set.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so the body is
/// one surface signed term.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
// fn signed_body(signature: CostSignature, held_price: Option<u64>) -> Par {
fn signed_body(signature: CostSignature) -> Par {
    Par {
        cost_signed_terms: vec![CostSignedTerm {
            body: Some(Par::default()),
            signature: Some(signature),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a held price is stored as 32
            // bytes (D4); the helper keeps its u64 price and widens it.
            // held_price,
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // held_price: held_price.map(|price| stored_price_bytes(U256::from_u64(price))),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
            firing_limit: None,
        }],
        ..Par::default()
    }
}

/// Added by G3 (DR-135, S5, A5 and Rule H §13.5): the transferee of a COMM is
/// the signer of a continuation body that is one signed term. A held term
/// keeps its stored signature, also as the body of a system continuation. A
/// signer on a client lane is no transferee, and neither is a body that holds
/// more than one term. A forgeable signer has no purses. A surface signed
/// term that names a bound value takes the value from the data of the COMM:
/// the result changes when the bound name is on a client lane.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so the first two
/// checks are surface signed terms whose signature names no bound value: the term keeps its
/// signature, also as the body of a system continuation. Each call of `signed_body` lost its held
/// price argument (`Some(3)` in the first two checks, `None` in the others).
#[test]
fn the_transferee_of_a_comm_is_the_signer_of_its_body() {
    let budget =
        RuntimeBudget::new(crate::rust::interpreter::accounting::costs::Cost::unsafe_max());
    let client_name =
        models::rust::utils::new_gstring_par("client-name".to_string(), Vec::new(), false);
    let client_name_signature = CostSignature {
        value: Some(Value::Name(client_name.clone())),
    };
    let binding = binding(
        &[ground(CLIENT), client_name_signature],
        OwnerTable::empty(4),
    );
    let system_seal = CostAuthority {
        regions: vec![
            crate::rust::interpreter::accounting::authority::cost_region(&unit(), b"system", 0)
                .expect("a Unit region"),
        ],
    };
    let transferee = |body: Par, seal: Option<CostAuthority>, data: &[&ListParWithRandom]| {
        comm_transferee(&binding, &budget, &continuation_of(body, seal), data)
            .expect("a well-formed body")
    };
    assert_eq!(
        transferee(signed_body(ground(1)), None, &[]),
        Some(locate(&ground(1)))
    );
    assert_eq!(
        transferee(signed_body(ground(1)), Some(system_seal), &[]),
        Some(locate(&ground(1)))
    );
    assert_eq!(
        transferee(signed_body(ground(2)), None, &[]),
        Some(locate(&ground(2)))
    );
    assert_eq!(transferee(signed_body(ground(CLIENT)), None, &[]), None);
    assert_eq!(
        transferee(signed_body(ground(FORGEABLE)), None, &[]),
        Some(None)
    );
    let mut two_terms = signed_body(ground(1));
    two_terms
        .cost_signed_terms
        .push(two_terms.cost_signed_terms[0].clone());
    assert_eq!(transferee(two_terms, None, &[]), None);
    let unsigned = Par::default();
    assert_eq!(transferee(unsigned, None, &[]), None);

    let bound = CostSignature {
        value: Some(Value::BoundLevel(0)),
    };
    let bound_to = |name: Par| ListParWithRandom {
        pars: vec![name],
        ..Default::default()
    };
    let other_name =
        models::rust::utils::new_gstring_par("other-name".to_string(), Vec::new(), false);
    assert_eq!(
        transferee(signed_body(bound.clone()), None, &[&bound_to(client_name)]),
        None,
        "the bound name is on a client lane"
    );
    assert_eq!(
        transferee(signed_body(bound), None, &[&bound_to(other_name)]),
        Some(None),
        "the bound name locates no purse of the test locator"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format F5,
/// H1; revision 2 open question 4): a `comm_transferee` that substitutes a bound signer from the
/// data of the COMM charges nothing: the budget is unchanged after it, so building a COMM after
/// its ticket (H1) adds no charge.
#[test]
fn comm_transferee_substitution_charges_nothing() {
    let budget =
        RuntimeBudget::new(crate::rust::interpreter::accounting::costs::Cost::unsafe_max());
    let binding = binding(&[ground(CLIENT)], OwnerTable::empty(4));
    let bound = CostSignature {
        value: Some(Value::BoundLevel(0)),
    };
    let signer = models::rust::utils::new_gstring_par("signer-name".to_string(), Vec::new(), false);
    let datum = ListParWithRandom {
        pars: vec![signer],
        ..Default::default()
    };
    let state = |budget: &RuntimeBudget| {
        (
            budget.get(),
            budget.total_cost(),
            budget.get_log(),
            budget.cost_trace_event_count(),
            budget.authority_events(),
        )
    };
    let before = state(&budget);
    let substituted = comm_transferee(
        &binding,
        &budget,
        &continuation_of(signed_body(bound), None),
        &[&datum],
    )
    .expect("a well-formed body");
    assert_eq!(substituted, Some(None), "the bound signer was substituted");
    assert_eq!(state(&budget), before);
}

// Added by the ca-canary merge of 2026-11-30 (R-18; arbitration of 2026-11-30, section 1).
#[test]
fn a_stack_signed_with_a_kind_has_no_comm_transferee() {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{Bundle, CostStack, GPrivate, GUnforgeable};
    use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
    use models::rust::rholang::sorter::sortable::Sortable;
    let budget =
        RuntimeBudget::new(crate::rust::interpreter::accounting::costs::Cost::unsafe_max());
    let binding = binding(&[ground(CLIENT)], OwnerTable::empty(4));
    let private =
        ParSortMatcher::sort_match(&Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![7; 32] })),
        }]))
        .term;
    let read_only = Par::default().with_bundles(vec![Bundle {
        body: Some(private.clone()),
        write_flag: false,
        read_flag: false,
    }]);
    let bound = CostSignature {
        value: Some(Value::BoundLevel(0)),
    };
    let new_bound_kind = CostSignature {
        value: Some(Value::Name(private.clone())),
    };
    let kind_and_payer = sort_signature(&CostSignature {
        value: Some(Value::Compound(CostSignatureCompound {
            elements: vec![bound.clone(), ground(1)],
        })),
    })
    .term;
    let stack = |signature: CostSignature| Par {
        cost_signed_terms: vec![CostSignedTerm {
            body: Some(Par {
                cost_stacks: vec![CostStack {
                    cells: vec![ground(2)],
                }],
                ..Par::default()
            }),
            signature: Some(signature),
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // held_price: None,
            firing_limit: None,
        }],
        ..Par::default()
    };
    let received = |name: &Par| ListParWithRandom {
        pars: vec![name.clone()],
        ..Default::default()
    };
    let transferee = |signature: CostSignature, data: &[&ListParWithRandom]| {
        comm_transferee(
            &binding,
            &budget,
            &continuation_of(stack(signature), None),
            data,
        )
        .expect("a well-formed body")
    };
    assert_eq!(
        [
            transferee(bound.clone(), &[&received(&private)]),
            transferee(bound, &[&received(&read_only)]),
            transferee(kind_and_payer, &[&received(&private)]),
            transferee(new_bound_kind, &[]),
        ],
        [None, None, None, None],
        "a stack signed with a kind's name mints, and with its read-only bundle transfers \
         (F:502, D42): it opens no region, so no wallet of its signature is the transferee of A5"
    );
}

// Added by the ca-canary merge of 2026-11-30 (R-18; arbitration of 2026-11-30, section 1).
#[test]
fn a_rev_stack_and_a_signed_body_that_is_no_stack_keep_their_comm_transferee() {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{CostStack, GPrivate, GUnforgeable};
    use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
    use models::rust::rholang::sorter::sortable::Sortable;
    let budget =
        RuntimeBudget::new(crate::rust::interpreter::accounting::costs::Cost::unsafe_max());
    let binding = binding(&[ground(CLIENT)], OwnerTable::empty(4));
    let kind = CostSignature {
        value: Some(Value::Name(
            ParSortMatcher::sort_match(&Par::default().with_unforgeables(vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![7; 32] })),
            }]))
            .term,
        )),
    };
    let rev_stack = Par {
        cost_signed_terms: vec![CostSignedTerm {
            body: Some(Par {
                cost_stacks: vec![CostStack {
                    cells: vec![ground(2)],
                }],
                ..Par::default()
            }),
            signature: Some(ground(1)),
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // held_price: None,
            firing_limit: None,
        }],
        ..Par::default()
    };
    let transferee = |body: Par| {
        comm_transferee(&binding, &budget, &continuation_of(body, None), &[])
            .expect("a well-formed body")
    };
    assert_eq!(
        transferee(rev_stack),
        Some(locate(&ground(1))),
        "a REV stack under a wallet seal opens its seal's region, and that seal pays (F:204)"
    );
    assert_eq!(
        transferee(signed_body(ground(1))),
        Some(locate(&ground(1))),
        "a signed body that is no stack runs for its signer (A5)"
    );
    assert_eq!(
        transferee(signed_body(kind.clone())),
        Some(locate(&kind)),
        "a body that is no stack runs for its signer, also when the signer is a kind's name (A5)"
    );
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:306): no value takes a held
// switch, so `seal_names_a_wallet` and this test of it retire with the switch (RT3 Q9). No commit
// holds the text, so it stays here as a comment. It was:
// // Added by the ca-canary merge of 2026-12-01 (R-19; arbitration of 2026-11-30, section 2, (a')).
// #[test]
// fn only_a_seal_that_names_a_wallet_skips_the_held_switch() {
//     use models::rhoapi::g_unforgeable::UnfInstance;
//     use models::rhoapi::{Bundle, CostStack, GPrivate, GUnforgeable};
//     use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
//     use models::rust::rholang::sorter::sortable::Sortable;
//     let private = |id: u8| {
//         ParSortMatcher::sort_match(&Par::default().with_unforgeables(vec![GUnforgeable {
//             unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![id; 32] })),
//         }]))
//         .term
//     };
//     let named = |name: Par| CostSignature {
//         value: Some(Value::Name(name)),
//     };
//     let read_only = |name: Par| {
//         named(Par::default().with_bundles(vec![Bundle {
//             body: Some(name),
//             write_flag: false,
//             read_flag: false,
//         }]))
//     };
//     let both = |left: CostSignature, right: CostSignature| {
//         sort_signature(&CostSignature {
//             value: Some(Value::Compound(CostSignatureCompound {
//                 elements: vec![left, right],
//             })),
//         })
//         .term
//     };
//     let stack = Par {
//         cost_stacks: vec![CostStack {
//             cells: vec![ground(2)],
//         }],
//         ..Par::default()
//     };
//     let nil = Par::default();
//     let term = |body: &Par, signature: Option<CostSignature>| CostSignedTerm {
//         body: Some(body.clone()),
//         signature,
//         held_price: None,
//         firing_limit: None,
//     };
//     let names =
//         |body: &Par, signature: CostSignature| seal_names_a_wallet(&term(body, Some(signature)));
//     assert_eq!(
//         [
//             names(&nil, ground(1)),
//             names(&nil, named(private(7))),
//             names(&stack, ground(1)),
//             names(&stack, both(named(private(7)), ground(1))),
//         ],
//         [true; 4],
//         "a key, an unforgeable name, the seal of a REV stack and the payer of a kind stack name a \
//          wallet, so a value that is solely such a term takes no held switch (F:306)"
//     );
//     assert_eq!(
//         [
//             names(&stack, named(private(7))),
//             names(&stack, read_only(private(7))),
//             names(&stack, both(named(private(7)), named(private(8)))),
//             names(&nil, unit()),
//             names(&stack, unit()),
//             seal_names_a_wallet(&term(&nil, None)),
//         ],
//         [false; 6],
//         "a stack signed only by kinds, a Unit seal and a term without a seal name no wallet, so \
//          the value keeps the held switch, as before (R-19, (a'))"
//     );
// }

/// Added by G3 (DR-135, S6): a random owner charge like `arb_charge`, whose
/// amounts stay far below `u64::MAX`. So no purse ever draws `u64::MAX`, and
/// a budget of `u64::MAX` stands for an unbounded budget in the oracle of
/// `the_unlisted_rule_matches_a_brute_force_oracle`.
/// (DR-138 item 22 corrected this text: budgets are U256 token amounts, so the unbounded budget of
/// that oracle is `U256::MAX`, which is also the budget of an unlisted purse under the lenient
/// rule with room.)
fn arb_small_charge() -> impl Strategy<Value = OwnerCharge> {
    let purse_set = prop_oneof![
        Just(None),
        (1_u8..8).prop_map(|byte| Some(OwnerPurseSet::Single(purse(byte)))),
        (1_u8..8, prop::collection::vec(1_u8..8, 2..4)).prop_map(|(vault, atoms)| {
            Some(OwnerPurseSet::Compound {
                vault: purse(vault),
                atoms: atoms.into_iter().map(purse).collect::<Vec<_>>().into(),
            })
        }),
    ];
    let share = (purse_set.clone(), 0_u64..200).prop_map(|(purses, part)| {
        let units = match purses.as_ref() {
            Some(OwnerPurseSet::Compound { atoms, .. }) => atoms.len() as u64,
            _ => 1,
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): the usage
        // is the part times the units, as in a region of the meter, so that the usage of a
        // compound share divides by its units; the share has no COMM part, and the oracle marks
        // vaults funded. It was:
        // OwnerRegionShare {
        //     purses,
        //     units,
        //     usage: part,
        //     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a share amount is an
        //     // optional U256 token amount (D1); the small parts always fit.
        //     // amount: u128::from(part) * u128::from(units),
        //     amount: U256::from_u64(part).mul_u64(units),
        // }
        OwnerRegionShare {
            purses,
            units,
            usage: part * units,
            amount: U256::from_u64(part).mul_u64(units),
            comm_usage: 0,
            comm_amount: Some(U256::ZERO),
            vault_funded: false,
        }
    });
    let shares = prop::collection::vec(share, 0..5);
    (
        shares.clone(),
        prop_oneof![Just(None), purse_set.prop_map(Some)],
        prop::collection::vec(shares, 0..3),
    )
        .prop_map(|(shares, transferee, restorations)| OwnerCharge {
            shares,
            transferee,
            restorations: restorations
                .into_iter()
                .enumerate()
                .map(|(index, shares)| ([index as u8; 32], charge(shares)))
                .collect(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U).
            transferee_vault_funded: false,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5).
            holds: Vec::new(),
        })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the custody of the vault
/// of every compound share of `owned` and of its restorations.
fn compound_vaults(owned: &OwnerCharge) -> BTreeSet<[u8; 32]> {
    every_share(owned)
        .into_iter()
        .filter_map(|share| match share.purses.as_ref() {
            Some(OwnerPurseSet::Compound { vault, .. }) => Some(vault.custody),
            Some(OwnerPurseSet::Single(_)) | None => None,
        })
        .collect()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): `owned` with every
/// compound share whose vault is in `funded` marked funded, as `owner_charge` marks the shares
/// of a vault that the table marks (S3). A restoration has no restorations of its own.
fn with_marks(owned: &OwnerCharge, funded: &BTreeSet<[u8; 32]>) -> OwnerCharge {
    let mark = |shares: &mut [OwnerRegionShare]| {
        for share in shares {
            if let Some(OwnerPurseSet::Compound { vault, .. }) = share.purses.as_ref() {
                share.vault_funded |= funded.contains(&vault.custody);
            }
        }
    };
    let mut marked = owned.clone();
    mark(&mut marked.shares);
    for (_, restoration) in &mut marked.restorations {
        mark(&mut restoration.shares);
    }
    marked
}

/// Added by G3 (DR-135, S6): the custody of every purse that `owned` names in
/// its shares, its restorations and its transferee.
fn named_purses(owned: &OwnerCharge) -> BTreeSet<[u8; 32]> {
    let mut purses = BTreeSet::new();
    let mut sets: Vec<&OwnerPurseSet> = every_share(owned)
        .into_iter()
        .filter_map(|share| share.purses.as_ref())
        .collect();
    if let Some(Some(transferee)) = owned.transferee.as_ref() {
        sets.push(transferee);
    }
    for set in sets {
        match set {
            OwnerPurseSet::Single(purse) => {
                purses.insert(purse.custody);
            }
            OwnerPurseSet::Compound { vault, atoms } => {
                purses.insert(vault.custody);
                purses.extend(atoms.iter().map(|atom| atom.custody));
            }
        }
    }
    purses
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Added by G3 (DR-135, S6, SA8): each replay decision follows its
    /// unlisted rule, by a brute-force oracle. The oracle gives each unlisted
    /// purse of the charge every budget of {0, 1, u64::MAX} in turn and
    /// allocates with every purse listed. With room in the table, the item
    /// test of the Stored rule passes when some assignment pays, and a
    /// refusal shows a shortfall when no assignment pays. The item test of a
    /// refused tuple passes when the assignment of 0 pays. A full table gives
    /// every unlisted purse 0.
    /// (DR-138 item 22 corrected this text: the budgets of the oracle are {0, 1, `U256::MAX`}, because
    /// budgets are U256 token amounts.)
    /// (The ca-canary merge of 2026-11-25, DR-139 item 25, step 5, corrected this text: the oracle
    /// also lists each unlisted compound vault funded or not, because the run of play that lists
    /// a noted vault marks it by its balance at R (S3). The assignment of 0 lists no vault funded.)
    /// (Changed by the ca-canary merge of 2026-11-28, group C, option G, rev2 F10 common part item
    /// 2: the three replay tests are Play-0, so each passes or shows a shortfall exactly as the
    /// assignment of 0 does, with room or not.)
    #[test]
    fn the_unlisted_rule_matches_a_brute_force_oracle(
        owned in arb_small_charge(),
        listed in arb_listed(),
        room_free in any::<bool>(),
    ) {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token
        // amounts (D1), and `U256::MAX` is the unbounded budget.
        // const BUDGETS: [u64; 3] = [0, 1, u64::MAX];
        const BUDGETS: [U256; 3] = [U256::ZERO, U256::ONE, U256::MAX];
        let unlisted: Vec<[u8; 32]> = named_purses(&owned)
            .into_iter()
            .filter(|custody| !listed.contains_key(custody))
            .collect();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token
        // amounts (D1).
        // let pays = |assignment: &[u64]| {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): an assignment
        // also marks a set of unlisted vaults funded (S3). It was:
        // let pays = |assignment: &[U256]| {
        //     let view = |purse: &OwnerPurse| {
        //         listed.get(&purse.custody).copied().or_else(|| {
        //             unlisted
        //                 .iter()
        //                 .position(|custody| *custody == purse.custody)
        //                 .map(|slot| assignment[slot])
        //         })
        //     };
        //     allocate(&owned, &view, UnlistedRule::Strict, false, None).is_ok()
        // };
        let pays = |assignment: &[U256], funded: &BTreeSet<[u8; 32]>| {
            let view = |purse: &OwnerPurse| {
                listed.get(&purse.custody).copied().or_else(|| {
                    unlisted
                        .iter()
                        .position(|custody| *custody == purse.custody)
                        .map(|slot| assignment[slot])
                })
            };
            allocate(&with_marks(&owned, funded), &view, UnlistedRule::Strict, false, None).is_ok()
        };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets are U256 token
        // amounts (D1).
        // let mut assignment = vec![0_u64; unlisted.len()];
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): a slot of an
        // unlisted vault also takes each funded mark, so it has twice the options (S3). It was:
        // let mut assignment = vec![U256::ZERO; unlisted.len()];
        // let zero_pays = pays(&assignment);
        // let mut some_pays = zero_pays;
        // let assignments = BUDGETS.len().pow(unlisted.len() as u32);
        // for index in 1..assignments {
        //     if some_pays {
        //         break;
        //     }
        //     let mut rest = index;
        //     for slot in assignment.iter_mut() {
        //         *slot = BUDGETS[rest % BUDGETS.len()];
        //         rest /= BUDGETS.len();
        //     }
        //     some_pays = pays(&assignment);
        // }
        let vaults = compound_vaults(&owned);
        let options: Vec<usize> = unlisted
            .iter()
            .map(|custody| match vaults.contains(custody) {
                true => 2 * BUDGETS.len(),
                false => BUDGETS.len(),
            })
            .collect();
        let mut assignment = vec![U256::ZERO; unlisted.len()];
        let mut funded = BTreeSet::new();
        let zero_pays = pays(&assignment, &funded);
        let mut some_pays = zero_pays;
        let assignments: usize = options.iter().product();
        for index in 1..assignments {
            if some_pays {
                break;
            }
            let mut rest = index;
            funded.clear();
            for ((slot, custody), count) in assignment.iter_mut().zip(&unlisted).zip(&options) {
                let option = rest % count;
                rest /= count;
                *slot = BUDGETS[option % BUDGETS.len()];
                if option >= BUDGETS.len() {
                    funded.insert(*custody);
                }
            }
            some_pays = pays(&assignment, &funded);
        }
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part
        // item 2): the three replay tests are Play-0, so an unlisted purse pays 0 in each of them
        // and `some_pays` decides none of them. It was:
        // let lenient_pays = match room_free {
        //     true => some_pays,
        //     false => zero_pays,
        // };
        // let view = |purse: &OwnerPurse| listed.get(&purse.custody).copied();
        // prop_assert_eq!(stored_item_passes(&owned, &view, room_free), lenient_pays);
        // prop_assert_eq!(refused_item_passes(&owned, &view, room_free), zero_pays);
        // prop_assert_eq!(refusal_shortfall(&owned, &view, room_free), !lenient_pays);
        let _ = some_pays;
        let view = |purse: &OwnerPurse| listed.get(&purse.custody).copied();
        prop_assert_eq!(stored_item_passes(&owned, &view, room_free, None), zero_pays);
        prop_assert_eq!(refused_item_passes(&owned, &view, room_free, None), zero_pays);
        prop_assert_eq!(refusal_shortfall(&owned, &view, room_free, None), !zero_pays);
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the tests of the
// funded bit of an unlisted compound vault, read from the pre-state R.
mod pre_state_funding;

// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the tests of
// the close budgets of the close's binding.
mod close_budgets;

// Added by the ca-canary merge of 2026-11-28 (R-6 B3): the signer of a seal sorts and
// deduplicates its signatures by their identity encoding. The history store writes every
// `locally_free` as empty bytes, so a stored copy of a process and its in-memory copy have one
// identity encoding and two prost encodings. A seal whose two regions carry the two copies of
// one signature has that signature as its signer, as a seal with one of the regions has.
#[test]
fn a_seal_signer_takes_the_stored_and_the_in_memory_copy_of_a_signature_once() {
    use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
    use models::rust::rholang::sorter::sortable::Sortable;

    use crate::rust::interpreter::accounting::authority::signature_identity_encoding;
    use crate::rust::interpreter::compiler::compiler::Compiler;

    let process = ParSortMatcher::sort_match(
        &Compiler::source_to_adt(r#"for (x <- @"c") { @"out"!(*x) }"#)
            .expect("the process compiles"),
    )
    .term;
    let stored: models::rhoapi::Par =
        bincode::deserialize(&bincode::serialize(&process).expect("a par serializes"))
            .expect("a serialized par deserializes");
    let in_memory = CostSignature {
        value: Some(Value::Quote(process)),
    };
    let stored = CostSignature {
        value: Some(Value::Quote(stored)),
    };
    assert_ne!(in_memory.encode_to_vec(), stored.encode_to_vec());
    assert_eq!(
        signature_identity_encoding(in_memory.clone()),
        signature_identity_encoding(stored.clone())
    );
    let price = U256::from_u64(1);
    let both = CostAuthority {
        regions: vec![
            priced_cost_region(&in_memory, b"in memory", 0, price).expect("a priced region"),
            priced_cost_region(&stored, b"stored", 0, price).expect("a priced region"),
        ],
    };
    let one = CostAuthority {
        regions: vec![priced_cost_region(&stored, b"stored", 0, price).expect("a priced region")],
    };
    let signer = seal_signer(&both)
        .expect("the seal has canonical signatures")
        .expect("the seal has a signer");
    let expected = seal_signer(&one)
        .expect("the seal has canonical signatures")
        .expect("the seal has a signer");
    assert_eq!(
        signature_identity_encoding(signer.signature),
        signature_identity_encoding(expected.signature)
    );
    assert_eq!(signer.price, expected.price);
    assert_eq!(signer.firing_limit, expected.firing_limit);
}

// Added by the ca-canary merge of 2026-11-28 (group C, option G): the tests of the owner sinks,
// Play-0 at the replayable sites, the read log, C_U and the billed signatures.
mod owner_sink;
