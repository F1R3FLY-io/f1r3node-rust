use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::{BindPattern, GPrivate, ListParWithRandom, Par, TaggedContinuation};
use proptest::prelude::*;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

use super::cell::{cell_amount, make_cell};
use super::*;
use crate::rust::interpreter::matcher::r#match::Matcher;
use crate::rust::interpreter::util::vault_address::VaultAddress;

fn rev(n: u64) -> RevAmount { RevAmount::from(n) }

#[derive(Default)]
struct MemCells(Mutex<HashMap<Par, Vec<Datum<ListParWithRandom>>>>);

impl CellStore for MemCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.0
            .lock()
            .unwrap()
            .get(channel)
            .cloned()
            .unwrap_or_default()
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        self.0
            .lock()
            .unwrap()
            .entry(channel.clone())
            .or_default()
            .insert(0, datum);
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        let mut map = self.0.lock().unwrap();
        let data = map.entry(channel.clone()).or_default();
        if index < 0 || index as usize >= data.len() {
            return Err(RevStackError::Store(format!("index {index} out of bounds")));
        }
        data.remove(index as usize);
        Ok(())
    }
}

fn mem_stacks() -> (Arc<MemCells>, RevStacks) {
    let store = Arc::new(MemCells::default());
    let stacks = RevStacks::new(store.clone());
    (store, stacks)
}

type RhoSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

async fn rspace() -> RhoSpace {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    RSpace::create(store, Arc::new(Box::new(Matcher))).unwrap()
}

fn rspace_stacks(space: &RhoSpace) -> RevStacks { RevStacks::over_hot_store(space.get_store()) }

async fn root(space: &RhoSpace) -> Blake2b256Hash { space.create_checkpoint().await.unwrap().root }

fn key_owner() -> (Vec<u8>, WalletOwner) {
    let (_sk, pk) = Secp256k1.new_key_pair();
    let bytes = pk.bytes.to_vec();
    (
        bytes.clone(),
        WalletOwner::from_deployer_id(&bytes).unwrap(),
    )
}

fn unforgeable(id: &[u8]) -> WalletOwner {
    WalletOwner::from_unforgeable(&GPrivate { id: id.to_vec() })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn deposits_commute(amounts in prop::collection::vec(1u64..1_000_000, 1..24), seed in any::<u64>()) {
        let owner = unforgeable(b"wallet");
        let (store_a, a) = mem_stacks();
        let (store_b, b) = mem_stacks();

        for x in &amounts {
            a.deposit(&owner, rev(*x)).unwrap();
        }
        let mut shuffled = amounts.clone();
        let mut s = seed;
        for i in (1..shuffled.len()).rev() {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            shuffled.swap(i, (s >> 33) as usize % (i + 1));
        }
        for x in &shuffled {
            b.deposit(&owner, rev(*x)).unwrap();
        }

        let total: u64 = amounts.iter().sum();
        prop_assert_eq!(a.balance(&owner).unwrap(), total);
        prop_assert_eq!(b.balance(&owner).unwrap(), total);
        prop_assert_eq!(store_a.get_data(&wallet_channel(&owner)).len(), amounts.len());

        prop_assert_eq!(a.combine(&owner).unwrap(), total);
        prop_assert_eq!(b.combine(&owner).unwrap(), total);
        let cells_a = store_a.get_data(&wallet_channel(&owner));
        let cells_b = store_b.get_data(&wallet_channel(&owner));
        prop_assert_eq!(cells_a.len(), 1);
        prop_assert_eq!(&cells_a, &cells_b);
    }
}

#[tokio::test]
async fn deposits_commute_to_same_state_root() {
    let alice = unforgeable(b"alice");
    let bob = unforgeable(b"bob");
    let deposits = [
        (&alice, 5u64),
        (&bob, 7),
        (&alice, 11),
        (&bob, 13),
        (&alice, 17),
    ];

    let s1 = rspace().await;
    let r1 = rspace_stacks(&s1);
    for (w, x) in deposits.iter() {
        r1.deposit(w, rev(*x)).unwrap();
    }
    let s2 = rspace().await;
    let r2 = rspace_stacks(&s2);
    for (w, x) in deposits.iter().rev() {
        r2.deposit(w, rev(*x)).unwrap();
    }
    for r in [&r1, &r2] {
        assert_eq!(r.combine(&alice).unwrap(), 33);
        assert_eq!(r.combine(&bob).unwrap(), 20);
    }
    assert_eq!(root(&s1).await, root(&s2).await);

    let s3 = rspace().await;
    let r3 = rspace_stacks(&s3);
    r3.deposit(&alice, rev(33)).unwrap();
    r3.deposit(&bob, rev(20)).unwrap();
    assert_eq!(root(&s1).await, root(&s3).await);
}

#[tokio::test]
async fn concurrent_deposits_all_land() {
    let space = rspace().await;
    let stacks = rspace_stacks(&space);
    let payee = unforgeable(b"payee");
    std::thread::scope(|scope| {
        for t in 0..8u64 {
            let (stacks, payee) = (&stacks, &payee);
            scope.spawn(move || {
                for i in 1..=50u64 {
                    stacks.deposit(payee, rev(t * 100 + i)).unwrap();
                }
            });
        }
    });
    let expected: u64 = (0..8u64)
        .map(|t| (1..=50u64).map(|i| t * 100 + i).sum::<u64>())
        .sum();
    assert_eq!(stacks.balance(&payee).unwrap(), expected);
    assert_eq!(
        space.get_store().get_data(&wallet_channel(&payee)).len(),
        400
    );
}

#[test]
fn spend_combines_and_refuses_overdraft() {
    let (store, stacks) = mem_stacks();
    let w = unforgeable(b"w");
    for x in [10, 20, 30] {
        stacks.deposit(&w, rev(x)).unwrap();
    }
    assert_eq!(stacks.spend(&w, rev(25)).unwrap(), 35);
    assert_eq!(store.get_data(&wallet_channel(&w)).len(), 1);

    assert_eq!(
        stacks.spend(&w, rev(40)),
        Err(RevStackError::InsufficientFunds {
            balance: rev(35),
            requested: rev(40)
        })
    );
    assert_eq!(stacks.balance(&w).unwrap(), 35);

    assert_eq!(stacks.spend(&w, rev(35)).unwrap(), 0);
    assert!(store.get_data(&wallet_channel(&w)).is_empty());
    assert_eq!(stacks.balance(&w).unwrap(), 0);
}

#[tokio::test]
async fn spends_from_one_wallet_serialize() {
    let space = rspace().await;
    let stacks = rspace_stacks(&space);
    let w = unforgeable(b"hot-wallet");
    let other = unforgeable(b"other-wallet");
    stacks.deposit(&w, rev(1_000)).unwrap();
    stacks.deposit(&other, rev(1_000)).unwrap();

    let spent = Mutex::new(0u64);
    let refused = Mutex::new(0u64);
    std::thread::scope(|scope| {
        for t in 0..8u64 {
            let (stacks, w, other, spent, refused) = (&stacks, &w, &other, &spent, &refused);
            scope.spawn(move || {
                for i in 0..40u64 {
                    let amount = 1 + (t * 7 + i * 3) % 13;
                    match stacks.spend(w, rev(amount)) {
                        Ok(_) => *spent.lock().unwrap() += amount,
                        Err(RevStackError::InsufficientFunds { .. }) => {
                            *refused.lock().unwrap() += 1
                        }
                        Err(e) => panic!("unexpected error: {e}"),
                    }
                    stacks.spend(other, rev(1)).ok();
                }
            });
        }
        let (stacks, w) = (&stacks, &w);
        scope.spawn(move || {
            for _ in 0..100 {
                stacks.deposit(w, rev(2)).unwrap();
            }
        });
    });

    let spent = *spent.lock().unwrap();
    assert!(
        *refused.lock().unwrap() > 0,
        "the test should drive the wallet dry"
    );
    assert_eq!(stacks.balance(&w).unwrap(), 1_000 + 200 - spent);
    assert_eq!(stacks.balance(&other).unwrap(), 1_000 - 320);
}

#[test]
fn key_and_wallets_txt_address_find_same_wallet() {
    let (pk_bytes, from_key) = key_owner();

    let address = VaultAddress::from_deployer_id(pk_bytes.clone())
        .unwrap()
        .to_base58();
    let wallets_txt = format!("{address},1000000\n");
    let line = wallets_txt.lines().next().unwrap();
    let (addr_field, balance_field) = line.split_once(',').unwrap();
    let from_file = WalletOwner::from_address(addr_field).unwrap();

    assert_eq!(from_key, from_file);
    assert_eq!(wallet_channel(&from_key), wallet_channel(&from_file));

    let (_, stacks) = mem_stacks();
    stacks
        .deposit(&from_file, rev(balance_field.parse().unwrap()))
        .unwrap();
    assert_eq!(stacks.balance(&from_key).unwrap(), 1_000_000);
}

#[test]
fn distinct_owners_have_distinct_wallets() {
    let (_, k1) = key_owner();
    let (_, k2) = key_owner();
    let u1 = unforgeable(b"u1");
    let u2 = unforgeable(b"u2");
    let owners = [
        k1.clone(),
        k2.clone(),
        u1.clone(),
        u2.clone(),
        WalletOwner::compound(vec![k1, u1]).unwrap(),
    ];
    for (i, a) in owners.iter().enumerate() {
        for b in owners.iter().skip(i + 1) {
            assert_ne!(wallet_channel(a), wallet_channel(b), "{a:?} vs {b:?}");
        }
    }
}

#[test]
fn unforgeable_wallet_is_not_the_name_itself() {
    let name = GPrivate {
        id: b"some-name".to_vec(),
    };
    let owner = WalletOwner::from_unforgeable(&name);
    assert_ne!(wallet_channel_id(&owner), name.id);
}

#[test]
fn invalid_owners_are_refused() {
    assert!(WalletOwner::from_address("not-an-address").is_err());
    assert!(WalletOwner::from_deployer_id(&[1, 2, 3]).is_err());
    assert!(WalletOwner::compound(vec![]).is_err());
}

#[test]
fn compound_is_canonical() {
    let (_, k) = key_owner();
    let a = unforgeable(b"a");
    let b = unforgeable(b"b");

    let ab = WalletOwner::compound(vec![a.clone(), b.clone()]).unwrap();
    let ba = WalletOwner::compound(vec![b.clone(), a.clone()]).unwrap();
    assert_eq!(wallet_channel(&ab), wallet_channel(&ba));

    let left = WalletOwner::compound(vec![ab.clone(), k.clone()]).unwrap();
    let right = WalletOwner::compound(vec![
        a.clone(),
        WalletOwner::compound(vec![b.clone(), k.clone()]).unwrap(),
    ])
    .unwrap();
    let flat = WalletOwner::compound(vec![k.clone(), b.clone(), a.clone()]).unwrap();
    assert_eq!(left, right);
    assert_eq!(left, flat);

    assert_eq!(WalletOwner::compound(vec![a.clone()]).unwrap(), a);
    let aa = WalletOwner::compound(vec![a.clone(), a.clone()]).unwrap();
    assert_ne!(wallet_channel(&aa), wallet_channel(&a));
}

#[test]
fn cells_round_trip_and_reject_bad_amounts() {
    let channel = wallet_channel(&unforgeable(b"c"));
    let cell = make_cell(&channel, rev(42)).unwrap();
    assert_eq!(cell_amount(&cell), Some(rev(42)));
    assert!(!cell.persist);
    assert_eq!(
        make_cell(&channel, RevAmount::ZERO),
        Err(RevStackError::InvalidAmount(RevAmount::ZERO))
    );
    for amount in [
        rev(i64::MAX as u64),
        rev(i64::MAX as u64 + 1),
        rev(u64::MAX),
        RevAmount::from(u64::MAX as u128 + 1),
        MAX_AMOUNT,
    ] {
        let cell = make_cell(&channel, amount).unwrap();
        assert_eq!(cell_amount(&cell), Some(amount));
    }
}

#[test]
fn zero_deposit_writes_nothing() {
    let (store, stacks) = mem_stacks();
    let w = unforgeable(b"z");
    stacks.deposit(&w, RevAmount::ZERO).unwrap();
    assert!(store.get_data(&wallet_channel(&w)).is_empty());
}

#[test]
fn overflowing_wallet_is_refused() {
    let (_, stacks) = mem_stacks();
    let w = unforgeable(b"big");
    stacks.deposit(&w, MAX_AMOUNT).unwrap();
    stacks.deposit(&w, rev(1)).unwrap();
    assert_eq!(stacks.balance(&w), Err(RevStackError::Overflow));
    assert_eq!(stacks.spend(&w, rev(1)), Err(RevStackError::Overflow));
}

#[test]
fn foreign_datum_marks_wallet_corrupt() {
    let (store, stacks) = mem_stacks();
    let w = unforgeable(b"corrupt");
    let channel = wallet_channel(&w);
    let mut bad = make_cell(&channel, rev(5)).unwrap();
    bad.persist = true;
    store.put_datum(&channel, bad);
    assert!(matches!(
        stacks.balance(&w),
        Err(RevStackError::CorruptWallet(_))
    ));
}

#[test]
fn term_builders_accept_only_valid_addresses_and_amounts() {
    let (pk, _) = key_owner();
    let address = VaultAddress::from_deployer_id(pk).unwrap().to_base58();

    let transfer = super::native::transfer_term(&address, 5).unwrap();
    assert!(transfer.contains(&format!("\"{address}\", 5")));
    assert!(super::native::balance_term(&address)
        .unwrap()
        .contains(&address));

    let injected = format!("{address}\"), *deployId) | @\"x\"!(\"y");
    for bad in ["", "lala", injected.as_str()] {
        assert!(super::native::transfer_term(bad, 5).is_err(), "{bad}");
        assert!(super::native::balance_term(bad).is_err(), "{bad}");
    }
    assert!(super::native::transfer_term(&address, 0).is_err());
    assert!(super::native::transfer_term(&address, -1).is_err());
    let bond = super::native::bond_term(1_000).unwrap();
    assert!(bond.contains("rb!(\"bond\", (*deployerId, 1000)"));
    assert!(bond.contains("@PoS!(\"bond\", receipt, 1000, *deployId, *deployId)"));
    assert!(crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&bond).is_ok());
    assert!(super::native::bond_term(0).is_err());
    let withdraw = super::native::withdraw_term();
    assert!(withdraw.contains("rb!(\"handle\", *deployerId, *handleCh)"));
    assert!(withdraw.contains("@PoS!(\"withdraw\", handle, *deployId)"));
    assert!(
        crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&withdraw).is_ok()
    );
}

#[test]
fn balance_results_parse() {
    use crate::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString, RhoTuple2};
    let ok = RhoTuple2::create_par((RhoBoolean::create_par(true), RhoNumber::create_par(42)));
    assert_eq!(super::native::parse_balance(&ok), Ok(rev(42)));
    let failed = RhoTuple2::create_par((
        RhoBoolean::create_par(false),
        RhoString::create_par("invalid".to_string()),
    ));
    assert_eq!(
        super::native::parse_balance(&failed),
        Err("invalid".to_string())
    );
    assert!(super::native::parse_balance(&RhoNumber::create_par(1)).is_err());
}

#[test]
fn kinds_are_located_stacks_apart_from_rev() {
    let (_, rev) = mem_stacks();
    let kind = TokenKind::from_name(vec![3; 32]).unwrap();
    let tokens = rev.of_kind(&kind);
    let owner = unforgeable(&[1; 32]);
    let other = unforgeable(&[2; 32]);
    tokens.deposit(&owner, RevAmount::from(5u64)).unwrap();
    rev.deposit(&owner, RevAmount::from(100u64)).unwrap();
    tokens
        .transfer(&owner, &other, RevAmount::from(2u64))
        .unwrap();
    assert_eq!(tokens.balance(&owner).unwrap(), 3);
    assert_eq!(tokens.balance(&other).unwrap(), 2);
    assert_eq!(rev.balance(&owner).unwrap(), 100);
    assert_eq!(rev.balance(&other).unwrap(), 0);
    assert!(tokens.spend(&other, RevAmount::from(3u64)).is_err());
}

#[test]
fn the_journal_marks_mints_and_keeps_kinds_apart() {
    use super::journal::{
        close_journal, entries, journaled_transfer, journaled_transfers, net, open_journal, record,
        JournalEntry, Source,
    };
    let (store, _) = mem_stacks();
    let cells: &dyn CellStore = store.as_ref();
    let kind = TokenKind::from_name(vec![3; 32]).unwrap();
    let (alice, bob) = (unforgeable(&[1; 32]), unforgeable(&[2; 32]));
    open_journal(cells).unwrap();
    let mint = JournalEntry::mint(kind.clone(), alice.clone(), rev(4)).unwrap();
    assert!(mint.is_mint());
    record(cells, &mint).unwrap();
    let zero = RevAmount::ZERO;
    assert!(
        journaled_transfers(cells, zero, zero, &kind, &alice, &[(bob.clone(), rev(3))]).is_err()
    );
    journaled_transfers(cells, rev(3), zero, &kind, &alice, &[(bob.clone(), rev(3))]).unwrap();
    assert!(
        journaled_transfers(cells, rev(3), zero, &kind, &alice, &[(bob.clone(), rev(4))]).is_err()
    );
    assert!(journaled_transfer(
        cells,
        zero,
        zero,
        JournalEntry::transfer(alice.clone(), bob.clone(), rev(1))
    )
    .is_err());
    assert_eq!(net(cells, &kind, &alice).unwrap(), (rev(3), rev(4)));
    assert_eq!(net(cells, &TokenKind::rev(), &alice).unwrap(), (zero, zero));
    assert_eq!(entries(cells).unwrap(), vec![
        mint.clone(),
        JournalEntry::transfer_of(kind.clone(), alice.clone(), bob.clone(), rev(3))
    ]);
    assert_eq!(close_journal(cells).unwrap()[0].from, Source::Mint);
}

#[test]
fn no_journal_entry_can_mint_rev() {
    use super::journal::{entries, journaled_transfer, open_journal, record, JournalEntry, Source};
    let (store, _) = mem_stacks();
    let cells: &dyn CellStore = store.as_ref();
    let alice = unforgeable(&[1; 32]);
    open_journal(cells).unwrap();
    assert_eq!(
        JournalEntry::mint(TokenKind::rev(), alice.clone(), rev(1)),
        Err(RevStackError::RevMint)
    );
    let forged = JournalEntry {
        kind: TokenKind::rev(),
        from: Source::Mint,
        to: alice.clone(),
        amount: rev(1),
    };
    assert_eq!(record(cells, &forged), Err(RevStackError::RevMint));
    assert_eq!(
        journaled_transfer(cells, RevAmount::ZERO, RevAmount::ZERO, forged),
        Err(RevStackError::RevMint)
    );
    assert!(entries(cells).unwrap().is_empty());
}

fn boundary_amounts() -> Vec<RevAmount> {
    let pow2 =
        |bits: u32| RevAmount::from_biguint(&(num_bigint::BigUint::from(1u8) << bits)).unwrap();
    let mut amounts = vec![RevAmount::ZERO, MAX_AMOUNT];
    for bits in [1, 32, 63, 64, 127, 128, 160, 192, 255] {
        let power = pow2(bits);
        amounts.push(power);
        amounts.push(power.saturating_sub(rev(1)));
        amounts.push(power.saturating_add(rev(1)));
    }
    amounts
}

fn any_amount() -> impl Strategy<Value = RevAmount> {
    prop_oneof![
        any::<[u8; 32]>().prop_map(RevAmount::from_be_bytes),
        any::<u64>().prop_map(RevAmount::from),
        prop::sample::select(boundary_amounts()),
    ]
}

fn literal_round_trip(amount: RevAmount) {
    use super::amount::{amount_arg, amount_literal, amount_par, stored_amount};
    let par = crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(
        &amount_literal(amount),
    )
    .unwrap();
    assert_eq!(
        amount_arg(&par, AmountRules::Unsigned256),
        Some(amount),
        "{amount}"
    );
    assert_eq!(stored_amount(&par), Some(amount), "{amount}");
    assert_eq!(par, amount_par(amount), "{amount}");
}

#[test]
fn every_boundary_amount_literal_compiles_to_the_same_canonical_amount() {
    for amount in boundary_amounts() {
        literal_round_trip(amount);
    }
}

struct LeafLost {
    cells: MemCells,
    channel: Par,
    lost: std::sync::atomic::AtomicBool,
}

impl LeafLost {
    fn is_lost(&self, channel: &Par) -> bool {
        *channel == self.channel && self.lost.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl CellStore for LeafLost {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        if self.is_lost(channel) {
            return Vec::new();
        }
        self.cells.get_data(channel)
    }

    fn get_data_checked(
        &self,
        channel: &Par,
    ) -> Result<Vec<Datum<ListParWithRandom>>, RevStackError> {
        if self.is_lost(channel) {
            return Err(RevStackError::Store(
                "the cold store is missing a leaf".into(),
            ));
        }
        Ok(self.cells.get_data(channel))
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        self.cells.put_datum(channel, datum)
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        self.cells.remove_datum(channel, index)
    }
}

#[test]
fn a_lost_credit_rules_leaf_stops_a_credit_before_a_wallet_changes() {
    let store = Arc::new(LeafLost {
        cells: MemCells::default(),
        channel: rules::credit_rules_channel(),
        lost: Default::default(),
    });
    let stacks = RevStacks::new(store.clone());
    let (_, alice) = key_owner();
    let (_, bob) = key_owner();
    stacks.deposit(&alice, rev(10)).unwrap();
    stacks.deposit(&bob, rev(4)).unwrap();
    assert_eq!(
        CreditRules::at(store.as_ref()).unwrap(),
        CreditRules::Separate
    );

    store.lost.store(true, std::sync::atomic::Ordering::SeqCst);
    let wallets = [wallet_channel(&alice), wallet_channel(&bob)];
    let before: Vec<_> = wallets.iter().map(|c| store.get_data(c)).collect();
    assert!(matches!(
        CreditRules::at(store.as_ref()),
        Err(RevStackError::Store(_))
    ));
    assert!(matches!(
        stacks.deposit(&alice, rev(5)),
        Err(RevStackError::Store(_))
    ));
    assert!(matches!(
        stacks.transfer(&alice, &bob, rev(3)),
        Err(RevStackError::Store(_))
    ));
    let after: Vec<_> = wallets.iter().map(|c| store.get_data(c)).collect();
    assert_eq!(after, before);
    assert_eq!(stacks.balance(&alice).unwrap(), 10);
    assert_eq!(stacks.balance(&bob).unwrap(), 4);
}

#[test]
fn a_transfer_to_a_corrupt_wallet_leaves_both_wallets_unchanged() {
    let (store, stacks) = mem_stacks();
    rules::install_combined_credits(store.as_ref()).unwrap();
    let (_, alice) = key_owner();
    let bob = unforgeable(b"corrupt");
    stacks.deposit(&alice, rev(10)).unwrap();
    let bob_channel = wallet_channel(&bob);
    let mut bad = make_cell(&bob_channel, rev(5)).unwrap();
    bad.persist = true;
    store.put_datum(&bob_channel, bad);

    let wallets = [wallet_channel(&alice), bob_channel];
    let before: Vec<_> = wallets.iter().map(|c| store.get_data(c)).collect();
    assert!(matches!(
        stacks.transfer(&alice, &bob, rev(3)),
        Err(RevStackError::CorruptWallet(_))
    ));
    let after: Vec<_> = wallets.iter().map(|c| store.get_data(c)).collect();
    assert_eq!(after, before);
    assert_eq!(stacks.balance(&alice).unwrap(), 10);
}

#[test]
fn a_lost_wallet_leaf_stops_a_combined_credit_before_the_wallet_is_rewritten() {
    let (_, alice) = key_owner();
    let store = Arc::new(LeafLost {
        cells: MemCells::default(),
        channel: wallet_channel(&alice),
        lost: Default::default(),
    });
    let stacks = RevStacks::new(store.clone());
    rules::install_combined_credits(store.as_ref()).unwrap();
    stacks.deposit(&alice, rev(10)).unwrap();
    let channel = wallet_channel(&alice);
    let before = store.cells.get_data(&channel);

    store.lost.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(matches!(
        stacks.deposit(&alice, rev(5)),
        Err(RevStackError::Store(_))
    ));
    assert!(matches!(
        stacks.balance(&alice),
        Err(RevStackError::Store(_))
    ));
    assert_eq!(store.cells.get_data(&channel), before);

    store.lost.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(stacks.balance(&alice).unwrap(), 10);
}

#[tokio::test]
async fn a_credit_to_a_funded_wallet_needs_a_readable_rules_leaf_in_play_and_replay() {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let cold = stores.cold.clone();
    let (space, replay) = RSpace::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let (_, alice) = key_owner();
    let channel = wallet_channel(&alice);
    rspace_stacks(&space).deposit(&alice, rev(10)).unwrap();
    let funded = root(&space).await;
    let leaves_before: std::collections::HashSet<_> = cold.to_map().unwrap().into_keys().collect();
    rules::install_combined_credits(rspace_stacks(&space).cells()).unwrap();
    let ruled = root(&space).await;
    let rules_leaves: Vec<_> = cold
        .to_map()
        .unwrap()
        .into_keys()
        .filter(|k| !leaves_before.contains(k))
        .collect();
    assert_eq!(rules_leaves.len(), 1);

    for (root, cells) in [(&funded, 2), (&ruled, 1)] {
        space.reset(root).await.unwrap();
        replay.reset(root).await.unwrap();
        for hot in [space.get_store(), replay.get_store()] {
            let stacks = RevStacks::over_hot_store(hot);
            stacks.deposit(&alice, rev(5)).unwrap();
            assert_eq!(stacks.cells().get_data(&channel).len(), cells);
            assert_eq!(stacks.balance(&alice).unwrap(), 15);
        }
    }

    cold.delete(rules_leaves).unwrap();
    space.reset(&ruled).await.unwrap();
    replay.reset(&ruled).await.unwrap();
    for hot in [space.get_store(), replay.get_store()] {
        let stacks = RevStacks::over_hot_store(hot);
        let before = stacks.cells().get_data(&channel);
        assert_eq!(before.len(), 1);
        assert!(matches!(
            stacks.deposit(&alice, rev(5)),
            Err(RevStackError::Store(_))
        ));
        assert_eq!(stacks.cells().get_data(&channel), before);
        assert_eq!(stacks.balance(&alice).unwrap(), 10);
    }
}

#[tokio::test]
async fn a_wallet_leaf_that_returns_after_a_permissive_read_is_read_from_history() {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let cold = stores.cold.clone();
    let (space, _replay) = RSpace::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let (_, alice) = key_owner();
    let channel = wallet_channel(&alice);
    let leaves_before: std::collections::HashSet<_> = cold.to_map().unwrap().into_keys().collect();
    rspace_stacks(&space).deposit(&alice, rev(10)).unwrap();
    let funded = root(&space).await;
    let wallet_leaves: Vec<_> = cold
        .to_map()
        .unwrap()
        .into_iter()
        .filter(|(k, _)| !leaves_before.contains(k))
        .collect();
    assert_eq!(wallet_leaves.len(), 1);

    cold.delete(wallet_leaves.iter().map(|(k, _)| k.clone()).collect())
        .unwrap();
    space.reset(&funded).await.unwrap();
    let stacks = rspace_stacks(&space);
    assert!(stacks.cells().get_data(&channel).is_empty());

    cold.put(wallet_leaves).unwrap();
    assert_eq!(stacks.balance(&alice).unwrap(), 10);
    stacks.deposit(&alice, rev(5)).unwrap();
    assert_eq!(stacks.balance(&alice).unwrap(), 15);
}

proptest! {
    #[test]
    fn an_amount_literal_compiles_to_the_same_canonical_amount(amount in any_amount()) {
        literal_round_trip(amount);
    }

    #[test]
    fn checked_sum_is_the_exact_sum_or_refuses_an_overflow(
        amounts in prop::collection::vec(any_amount(), 0..6)
    ) {
        let exact: num_bigint::BigUint = amounts.iter().map(|amount| amount.to_biguint()).sum();
        match RevAmount::checked_sum(amounts.iter().copied()) {
            Some(total) => prop_assert_eq!(total.to_biguint(), exact),
            None => prop_assert!(exact > MAX_AMOUNT.to_biguint()),
        }
    }

    #[test]
    fn saturating_add_is_the_exact_sum_capped_at_the_largest_amount(
        left in any_amount(),
        right in any_amount()
    ) {
        let exact = left.to_biguint() + right.to_biguint();
        let expected = exact.min(MAX_AMOUNT.to_biguint());
        prop_assert_eq!(left.saturating_add(right).to_biguint(), expected);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn settling_the_net_flow_leaves_the_cells_of_deposits_then_spends(
        held in prop::collection::vec(0u64..1_000, 0..4),
        credits in prop::collection::vec(0u64..1_000, 0..5),
        debits in prop::collection::vec(0u64..1_000, 1..5),
    ) {
        let owner = unforgeable(b"payer");
        let (store_a, a) = mem_stacks();
        let (store_b, b) = mem_stacks();
        for x in &held {
            a.deposit(&owner, rev(*x)).unwrap();
            b.deposit(&owner, rev(*x)).unwrap();
        }
        let sequential = credits
            .iter()
            .try_for_each(|x| a.deposit(&owner, rev(*x)))
            .and_then(|_| debits.iter().try_for_each(|x| a.spend(&owner, rev(*x)).map(|_| ())));
        let credit = rev(credits.iter().sum());
        let debit = rev(debits.iter().sum());
        let net = b.settle_net(&owner, credit, debit);
        prop_assert_eq!(sequential.is_ok(), net.is_ok());
        if let Ok(remaining) = net {
            prop_assert_eq!(a.balance(&owner).unwrap(), remaining);
            prop_assert_eq!(
                store_a.get_data(&wallet_channel(&owner)),
                store_b.get_data(&wallet_channel(&owner))
            );
        }
    }
}

#[test]
fn settling_a_net_flow_near_the_maximum_does_not_pass_through_an_excess() {
    let owner = unforgeable(b"payer");
    let (store, stacks) = mem_stacks();
    let half = RevAmount::from_be_bytes({
        let mut bytes = [0u8; 32];
        bytes[0] = 0x80;
        bytes
    });
    let held = half.checked_add(rev(1_000_000)).unwrap();
    stacks.deposit(&owner, held).unwrap();
    assert_eq!(stacks.settle_net(&owner, half, half).unwrap(), held);
    assert_eq!(store.get_data(&wallet_channel(&owner)).len(), 1);
    assert_eq!(
        stacks
            .settle_net(&owner, half, half.checked_add(rev(7)).unwrap())
            .unwrap(),
        held.checked_sub(rev(7)).unwrap()
    );
    assert_eq!(
        stacks.settle_net(&owner, RevAmount::ZERO, RevAmount::MAX),
        Err(RevStackError::InsufficientFunds {
            balance: held.checked_sub(rev(7)).unwrap(),
            requested: RevAmount::MAX,
        })
    );
    assert_eq!(
        stacks.settle_net(&owner, RevAmount::MAX, half),
        Err(RevStackError::Overflow)
    );
    assert_eq!(
        stacks.balance(&owner).unwrap(),
        held.checked_sub(rev(7)).unwrap()
    );
}

#[test]
fn recorded_work_above_u64_moves_the_exact_amount() {
    use std::collections::BTreeMap;

    use crate::rust::interpreter::accounting::comm_ledger::Surface;

    let owner = unforgeable(b"installer");
    let (store, stacks) = mem_stacks();
    let funded = RevAmount::from(1u128 << 100);
    stacks.deposit(&owner, funded).unwrap();
    let surface = |envelope: &[u8], phlo_price: u64| Surface {
        owner: owner.canonical_bytes(),
        envelope: envelope.to_vec(),
        phlo_price,
    };
    let work = BTreeMap::from([
        (Some(surface(b"first", u64::MAX)), 80_000u64),
        (Some(surface(b"second", 1 << 40)), 1 << 30),
        (None, 5),
    ]);
    let owed = 80_000u128 * u64::MAX as u128 + (1u128 << 70);
    assert!(owed > u64::MAX as u128);
    let charged = super::compute::charge_recorded_work(store.clone(), &work).unwrap();
    assert_eq!(charged, RevAmount::from(owed));
    assert_eq!(
        stacks.balance(&owner).unwrap(),
        funded.checked_sub(RevAmount::from(owed)).unwrap()
    );
    assert_eq!(
        stacks
            .balance(&super::compute::compute_wallet_owner())
            .unwrap(),
        RevAmount::from(owed)
    );
}
