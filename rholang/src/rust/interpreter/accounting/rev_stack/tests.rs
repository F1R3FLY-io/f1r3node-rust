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

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
fn rev(amount: u64) -> RevAmount { RevAmount::from_u64(amount) }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
fn amount(value: u64) -> RevAmount { RevAmount::from_u64(value) }

fn unforgeable(id: &[u8]) -> WalletOwner {
    WalletOwner::from_unforgeable(&GPrivate { id: id.to_vec() })
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// proptest! {
//     #![proptest_config(ProptestConfig::with_cases(64))]
//
//     #[test]
//     fn deposits_commute(amounts in prop::collection::vec(1u64..1_000_000, 1..24), seed in any::<u64>()) {
//         let owner = unforgeable(b"wallet");
//         let (store_a, a) = mem_stacks();
//         let (store_b, b) = mem_stacks();
//
//         for x in &amounts {
//             a.deposit(&owner, *x).unwrap();
//         }
//         let mut shuffled = amounts.clone();
//         let mut s = seed;
//         for i in (1..shuffled.len()).rev() {
//             s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
//             shuffled.swap(i, (s >> 33) as usize % (i + 1));
//         }
//         for x in &shuffled {
//             b.deposit(&owner, *x).unwrap();
//         }
//
//         let total: u64 = amounts.iter().sum();
//         prop_assert_eq!(a.balance(&owner).unwrap(), total);
//         prop_assert_eq!(b.balance(&owner).unwrap(), total);
//         prop_assert_eq!(store_a.get_data(&wallet_channel(&owner)).len(), amounts.len());
//
//         prop_assert_eq!(a.combine(&owner).unwrap(), total);
//         prop_assert_eq!(b.combine(&owner).unwrap(), total);
//         let cells_a = store_a.get_data(&wallet_channel(&owner));
//         let cells_b = store_b.get_data(&wallet_channel(&owner));
//         prop_assert_eq!(cells_a.len(), 1);
//         prop_assert_eq!(&cells_a, &cells_b);
//     }
// }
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

        let total = rev(amounts.iter().sum());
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[tokio::test]
// async fn deposits_commute_to_same_state_root() {
//     let alice = unforgeable(b"alice");
//     let bob = unforgeable(b"bob");
//     let deposits = [
//         (&alice, 5u64),
//         (&bob, 7),
//         (&alice, 11),
//         (&bob, 13),
//         (&alice, 17),
//     ];
//
//     let s1 = rspace().await;
//     let r1 = rspace_stacks(&s1);
//     for (w, x) in deposits.iter() {
//         r1.deposit(w, *x).unwrap();
//     }
//     let s2 = rspace().await;
//     let r2 = rspace_stacks(&s2);
//     for (w, x) in deposits.iter().rev() {
//         r2.deposit(w, *x).unwrap();
//     }
//     for r in [&r1, &r2] {
//         assert_eq!(r.combine(&alice).unwrap(), 33);
//         assert_eq!(r.combine(&bob).unwrap(), 20);
//     }
//     assert_eq!(root(&s1).await, root(&s2).await);
//
//     let s3 = rspace().await;
//     let r3 = rspace_stacks(&s3);
//     r3.deposit(&alice, 33).unwrap();
//     r3.deposit(&bob, 20).unwrap();
//     assert_eq!(root(&s1).await, root(&s3).await);
// }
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
        assert_eq!(r.combine(&alice).unwrap(), rev(33));
        assert_eq!(r.combine(&bob).unwrap(), rev(20));
    }
    assert_eq!(root(&s1).await, root(&s2).await);

    let s3 = rspace().await;
    let r3 = rspace_stacks(&s3);
    r3.deposit(&alice, rev(33)).unwrap();
    r3.deposit(&bob, rev(20)).unwrap();
    assert_eq!(root(&s1).await, root(&s3).await);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[tokio::test]
// async fn concurrent_deposits_all_land() {
//     let space = rspace().await;
//     let stacks = rspace_stacks(&space);
//     let payee = unforgeable(b"payee");
//     std::thread::scope(|scope| {
//         for t in 0..8u64 {
//             let (stacks, payee) = (&stacks, &payee);
//             scope.spawn(move || {
//                 for i in 1..=50u64 {
//                     stacks.deposit(payee, t * 100 + i).unwrap();
//                 }
//             });
//         }
//     });
//     let expected: u64 = (0..8u64)
//         .map(|t| (1..=50u64).map(|i| t * 100 + i).sum::<u64>())
//         .sum();
//     assert_eq!(stacks.balance(&payee).unwrap(), expected);
//     assert_eq!(
//         space.get_store().get_data(&wallet_channel(&payee)).len(),
//         400
//     );
// }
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
    assert_eq!(stacks.balance(&payee).unwrap(), rev(expected));
    assert_eq!(
        space.get_store().get_data(&wallet_channel(&payee)).len(),
        400
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn spend_combines_and_refuses_overdraft() {
//     let (store, stacks) = mem_stacks();
//     let w = unforgeable(b"w");
//     for x in [10, 20, 30] {
//         stacks.deposit(&w, x).unwrap();
//     }
//     assert_eq!(stacks.spend(&w, 25).unwrap(), 35);
//     assert_eq!(store.get_data(&wallet_channel(&w)).len(), 1);
//
//     assert_eq!(
//         stacks.spend(&w, 40),
//         Err(RevStackError::InsufficientFunds {
//             balance: 35,
//             requested: 40
//         })
//     );
//     assert_eq!(stacks.balance(&w).unwrap(), 35);
//
//     assert_eq!(stacks.spend(&w, 35).unwrap(), 0);
//     assert!(store.get_data(&wallet_channel(&w)).is_empty());
//     assert_eq!(stacks.balance(&w).unwrap(), 0);
// }
#[test]
fn spend_combines_and_refuses_overdraft() {
    let (store, stacks) = mem_stacks();
    let w = unforgeable(b"w");
    for x in [10u64, 20, 30] {
        stacks.deposit(&w, rev(x)).unwrap();
    }
    assert_eq!(stacks.spend(&w, rev(25)).unwrap(), rev(35));
    assert_eq!(store.get_data(&wallet_channel(&w)).len(), 1);

    assert_eq!(
        stacks.spend(&w, rev(40)),
        Err(RevStackError::InsufficientFunds {
            balance: rev(35),
            requested: rev(40)
        })
    );
    assert_eq!(stacks.balance(&w).unwrap(), rev(35));

    assert_eq!(stacks.spend(&w, rev(35)).unwrap(), RevAmount::ZERO);
    assert!(store.get_data(&wallet_channel(&w)).is_empty());
    assert_eq!(stacks.balance(&w).unwrap(), RevAmount::ZERO);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[tokio::test]
// async fn spends_from_one_wallet_serialize() {
//     let space = rspace().await;
//     let stacks = rspace_stacks(&space);
//     let w = unforgeable(b"hot-wallet");
//     let other = unforgeable(b"other-wallet");
//     stacks.deposit(&w, 1_000).unwrap();
//     stacks.deposit(&other, 1_000).unwrap();
//
//     let spent = Mutex::new(0u64);
//     let refused = Mutex::new(0u64);
//     std::thread::scope(|scope| {
//         for t in 0..8u64 {
//             let (stacks, w, other, spent, refused) = (&stacks, &w, &other, &spent, &refused);
//             scope.spawn(move || {
//                 for i in 0..40u64 {
//                     let amount = 1 + (t * 7 + i * 3) % 13;
//                     match stacks.spend(w, amount) {
//                         Ok(_) => *spent.lock().unwrap() += amount,
//                         Err(RevStackError::InsufficientFunds { .. }) => {
//                             *refused.lock().unwrap() += 1
//                         }
//                         Err(e) => panic!("unexpected error: {e}"),
//                     }
//                     stacks.spend(other, 1).ok();
//                 }
//             });
//         }
//         let (stacks, w) = (&stacks, &w);
//         scope.spawn(move || {
//             for _ in 0..100 {
//                 stacks.deposit(w, 2).unwrap();
//             }
//         });
//     });
//
//     let spent = *spent.lock().unwrap();
//     assert!(
//         *refused.lock().unwrap() > 0,
//         "the test should drive the wallet dry"
//     );
//     assert_eq!(stacks.balance(&w).unwrap(), 1_000 + 200 - spent);
//     assert_eq!(stacks.balance(&other).unwrap(), 1_000 - 320);
// }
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
    assert_eq!(stacks.balance(&w).unwrap(), rev(1_000 + 200 - spent));
    assert_eq!(stacks.balance(&other).unwrap(), rev(1_000 - 320));
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn key_and_wallets_txt_address_find_same_wallet() {
//     let (pk_bytes, from_key) = key_owner();
//
//     let address = VaultAddress::from_deployer_id(pk_bytes.clone())
//         .unwrap()
//         .to_base58();
//     let wallets_txt = format!("{address},1000000\n");
//     let line = wallets_txt.lines().next().unwrap();
//     let (addr_field, balance_field) = line.split_once(',').unwrap();
//     let from_file = WalletOwner::from_address(addr_field).unwrap();
//
//     assert_eq!(from_key, from_file);
//     assert_eq!(wallet_channel(&from_key), wallet_channel(&from_file));
//
//     let (_, stacks) = mem_stacks();
//     stacks
//         .deposit(&from_file, balance_field.parse().unwrap())
//         .unwrap();
//     assert_eq!(stacks.balance(&from_key).unwrap(), 1_000_000);
// }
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
        .deposit(&from_file, balance_field.parse().unwrap())
        .unwrap();
    assert_eq!(stacks.balance(&from_key).unwrap(), rev(1_000_000));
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn cells_round_trip_and_reject_bad_amounts() {
//     let channel = wallet_channel(&unforgeable(b"c"));
//     let cell = make_cell(&channel, 42).unwrap();
//     assert_eq!(cell_amount(&cell), Some(42));
//     assert!(!cell.persist);
//     assert_eq!(make_cell(&channel, 0), Err(RevStackError::InvalidAmount(0)));
//     assert_eq!(
//         make_cell(&channel, MAX_AMOUNT + 1),
//         Err(RevStackError::InvalidAmount(MAX_AMOUNT + 1))
//     );
//     assert!(make_cell(&channel, MAX_AMOUNT).is_ok());
// }
#[test]
fn cells_round_trip_and_reject_bad_amounts() {
    let channel = wallet_channel(&unforgeable(b"c"));
    let cell = make_cell(&channel, rev(42)).expect("a positive amount makes a cell");
    assert_eq!(cell_amount(&cell), Some(rev(42)));
    assert!(!cell.persist);
    assert_eq!(
        make_cell(&channel, RevAmount::ZERO),
        Err(RevStackError::InvalidAmount(RevAmount::ZERO))
    );
    let largest = make_cell(&channel, MAX_AMOUNT).expect("the largest amount makes a cell");
    assert_eq!(cell_amount(&largest), Some(MAX_AMOUNT));
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn zero_deposit_writes_nothing() {
//     let (store, stacks) = mem_stacks();
//     let w = unforgeable(b"z");
//     stacks.deposit(&w, 0).unwrap();
//     assert!(store.get_data(&wallet_channel(&w)).is_empty());
// }
#[test]
fn zero_deposit_writes_nothing() {
    let (store, stacks) = mem_stacks();
    let w = unforgeable(b"z");
    stacks.deposit(&w, RevAmount::ZERO).unwrap();
    assert!(store.get_data(&wallet_channel(&w)).is_empty());
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn overflowing_wallet_is_refused() {
//     let (_, stacks) = mem_stacks();
//     let w = unforgeable(b"big");
//     stacks.deposit(&w, MAX_AMOUNT).unwrap();
//     stacks.deposit(&w, 1).unwrap();
//     assert_eq!(stacks.balance(&w), Err(RevStackError::Overflow));
//     assert_eq!(stacks.spend(&w, 1), Err(RevStackError::Overflow));
// }
#[test]
fn overflowing_wallet_is_refused() {
    let (_, stacks) = mem_stacks();
    let w = unforgeable(b"big");
    stacks.deposit(&w, MAX_AMOUNT).unwrap();
    stacks.deposit(&w, rev(1)).unwrap();
    assert_eq!(stacks.balance(&w), Err(RevStackError::Overflow));
    assert_eq!(stacks.spend(&w, rev(1)), Err(RevStackError::Overflow));
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn foreign_datum_marks_wallet_corrupt() {
//     let (store, stacks) = mem_stacks();
//     let w = unforgeable(b"corrupt");
//     let channel = wallet_channel(&w);
//     let mut bad = make_cell(&channel, 5).unwrap();
//     bad.persist = true;
//     store.put_datum(&channel, bad);
//     assert!(matches!(
//         stacks.balance(&w),
//         Err(RevStackError::CorruptWallet(_))
//     ));
// }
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn term_builders_accept_only_valid_addresses_and_amounts() {
//     let (pk, _) = key_owner();
//     let address = VaultAddress::from_deployer_id(pk).unwrap().to_base58();
//
//     let transfer = super::native::transfer_term(&address, 5).unwrap();
//     assert!(transfer.contains(&format!("\"{address}\", 5")));
//     assert!(super::native::balance_term(&address)
//         .unwrap()
//         .contains(&address));
//
//     let injected = format!("{address}\"), *deployId) | @\"x\"!(\"y");
//     for bad in ["", "lala", injected.as_str()] {
//         assert!(super::native::transfer_term(bad, 5).is_err(), "{bad}");
//         assert!(super::native::balance_term(bad).is_err(), "{bad}");
//     }
//     assert!(super::native::transfer_term(&address, 0).is_err());
//     assert!(super::native::transfer_term(&address, -1).is_err());
//     let bond = super::native::bond_term(1_000).unwrap();
//     assert!(bond.contains("rb!(\"bond\", (*deployerId, 1000)"));
//     assert!(bond.contains("@PoS!(\"bond\", receipt, 1000, *deployId, *deployId)"));
//     assert!(crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&bond).is_ok());
//     assert!(super::native::bond_term(0).is_err());
//     let withdraw = super::native::withdraw_term();
//     assert!(withdraw.contains("rb!(\"handle\", *deployerId, *handleCh)"));
//     assert!(withdraw.contains("@PoS!(\"withdraw\", handle, *deployId)"));
//     assert!(
//         crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&withdraw).is_ok()
//     );
// }
#[test]
fn term_builders_accept_only_valid_addresses_and_amounts() {
    let (pk, _) = key_owner();
    let address = VaultAddress::from_deployer_id(pk).unwrap().to_base58();

    let transfer = super::native::transfer_term(&address, rev(5)).expect("a valid transfer");
    assert!(transfer.contains(&format!("\"{address}\", 5n")));
    assert!(super::native::balance_term(&address)
        .unwrap()
        .contains(&address));

    let injected = format!("{address}\"), *deployId) | @\"x\"!(\"y");
    for bad in ["", "lala", injected.as_str()] {
        assert!(super::native::transfer_term(bad, rev(5)).is_err(), "{bad}");
        assert!(super::native::balance_term(bad).is_err(), "{bad}");
    }
    assert!(super::native::transfer_term(&address, RevAmount::ZERO).is_err());
    let bond = super::native::bond_term(rev(1_000)).expect("a valid bond");
    assert!(bond.contains("rb!(\"bond\", (*deployerId, 1000n)"));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoS takes the
    // stake as a BigInt. It was:
    // assert!(bond.contains("@PoS!(\"bond\", receipt, 1000, *deployId, *deployId)"));
    assert!(bond.contains("@PoS!(\"bond\", receipt, 1000n, *deployId, *deployId)"));
    assert!(crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&bond).is_ok());
    assert!(super::native::bond_term(RevAmount::ZERO).is_err());
    let withdraw = super::native::withdraw_term();
    assert!(withdraw.contains("rb!(\"handle\", *deployerId, *handleCh)"));
    assert!(withdraw.contains("@PoS!(\"withdraw\", handle, *deployId)"));
    assert!(
        crate::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&withdraw).is_ok()
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn balance_results_parse() {
//     use crate::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString, RhoTuple2};
//     let ok = RhoTuple2::create_par((RhoBoolean::create_par(true), RhoNumber::create_par(42)));
//     assert_eq!(super::native::parse_balance(&ok), Ok(42));
//     let failed = RhoTuple2::create_par((
//         RhoBoolean::create_par(false),
//         RhoString::create_par("invalid".to_string()),
//     ));
//     assert_eq!(
//         super::native::parse_balance(&failed),
//         Err("invalid".to_string())
//     );
//     assert!(super::native::parse_balance(&RhoNumber::create_par(1)).is_err());
// }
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

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn kinds_are_located_stacks_apart_from_rev() {
//     let (_, rev) = mem_stacks();
//     let kind = TokenKind::from_name(vec![3; 32]).unwrap();
//     let tokens = rev.of_kind(&kind);
//     let owner = unforgeable(&[1; 32]);
//     let other = unforgeable(&[2; 32]);
//     tokens.deposit(&owner, 5).unwrap();
//     rev.deposit(&owner, 100).unwrap();
//     tokens.transfer(&owner, &other, 2).unwrap();
//     assert_eq!(tokens.balance(&owner).unwrap(), 3);
//     assert_eq!(tokens.balance(&other).unwrap(), 2);
//     assert_eq!(rev.balance(&owner).unwrap(), 100);
//     assert_eq!(rev.balance(&other).unwrap(), 0);
//     assert!(tokens.spend(&other, 3).is_err());
// }
#[test]
fn kinds_are_located_stacks_apart_from_rev() {
    let (_, rev) = mem_stacks();
    let kind = TokenKind::from_name(vec![3; 32]).unwrap();
    let tokens = rev.of_kind(&kind);
    let owner = unforgeable(&[1; 32]);
    let other = unforgeable(&[2; 32]);
    tokens.deposit(&owner, amount(5)).unwrap();
    rev.deposit(&owner, amount(100)).unwrap();
    tokens.transfer(&owner, &other, amount(2)).unwrap();
    assert_eq!(tokens.balance(&owner).unwrap(), amount(3));
    assert_eq!(tokens.balance(&other).unwrap(), amount(2));
    assert_eq!(rev.balance(&owner).unwrap(), amount(100));
    assert_eq!(rev.balance(&other).unwrap(), RevAmount::ZERO);
    assert!(tokens.spend(&other, amount(3)).is_err());
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn the_journal_marks_mints_and_keeps_kinds_apart() {
//     use super::journal::{
//         close_journal, entries, journaled_transfer, journaled_transfers, net, open_journal, record,
//         JournalEntry, Source,
//     };
//     let (store, _) = mem_stacks();
//     let cells: &dyn CellStore = store.as_ref();
//     let kind = TokenKind::from_name(vec![3; 32]).unwrap();
//     let (alice, bob) = (unforgeable(&[1; 32]), unforgeable(&[2; 32]));
//     open_journal(cells).unwrap();
//     let mint = JournalEntry::mint(kind.clone(), alice.clone(), 4).unwrap();
//     assert!(mint.is_mint());
//     record(cells, &mint).unwrap();
//     assert!(journaled_transfers(cells, 0, 0, &kind, &alice, &[(bob.clone(), 3)]).is_err());
//     journaled_transfers(cells, 3, 0, &kind, &alice, &[(bob.clone(), 3)]).unwrap();
//     assert!(journaled_transfers(cells, 3, 0, &kind, &alice, &[(bob.clone(), 4)]).is_err());
//     assert!(journaled_transfer(
//         cells,
//         0,
//         0,
//         JournalEntry::transfer(alice.clone(), bob.clone(), 1)
//     )
//     .is_err());
//     assert_eq!(net(cells, &kind, &alice).unwrap(), (3, 4));
//     assert_eq!(net(cells, &TokenKind::rev(), &alice).unwrap(), (0, 0));
//     assert_eq!(entries(cells).unwrap(), vec![
//         mint.clone(),
//         JournalEntry::transfer_of(kind.clone(), alice.clone(), bob.clone(), 3)
//     ]);
//     assert_eq!(close_journal(cells).unwrap()[0].from, Source::Mint);
// }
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
    assert!(
        journaled_transfers(cells, RevAmount::ZERO, RevAmount::ZERO, &kind, &alice, &[(
            bob.clone(),
            rev(3)
        )])
        .is_err()
    );
    journaled_transfers(cells, rev(3), RevAmount::ZERO, &kind, &alice, &[(
        bob.clone(),
        rev(3),
    )])
    .unwrap();
    assert!(
        journaled_transfers(cells, rev(3), RevAmount::ZERO, &kind, &alice, &[(
            bob.clone(),
            rev(4)
        )])
        .is_err()
    );
    assert!(journaled_transfer(
        cells,
        RevAmount::ZERO,
        RevAmount::ZERO,
        JournalEntry::transfer(alice.clone(), bob.clone(), rev(1))
    )
    .is_err());
    assert_eq!(net(cells, &kind, &alice).unwrap(), (rev(3), rev(4)));
    assert_eq!(
        net(cells, &TokenKind::rev(), &alice).unwrap(),
        (RevAmount::ZERO, RevAmount::ZERO)
    );
    assert_eq!(entries(cells).unwrap(), vec![
        mint.clone(),
        JournalEntry::transfer_of(kind.clone(), alice.clone(), bob.clone(), rev(3))
    ]);
    assert_eq!(close_journal(cells).unwrap()[0].from, Source::Mint);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// amounts are token amounts. It was:
// #[test]
// fn no_journal_entry_can_mint_rev() {
//     use super::journal::{entries, journaled_transfer, open_journal, record, JournalEntry, Source};
//     let (store, _) = mem_stacks();
//     let cells: &dyn CellStore = store.as_ref();
//     let alice = unforgeable(&[1; 32]);
//     open_journal(cells).unwrap();
//     assert_eq!(
//         JournalEntry::mint(TokenKind::rev(), alice.clone(), 1),
//         Err(RevStackError::RevMint)
//     );
//     let forged = JournalEntry {
//         kind: TokenKind::rev(),
//         from: Source::Mint,
//         to: alice.clone(),
//         amount: 1,
//     };
//     assert_eq!(record(cells, &forged), Err(RevStackError::RevMint));
//     assert_eq!(
//         journaled_transfer(cells, 0, 0, forged),
//         Err(RevStackError::RevMint)
//     );
//     assert!(entries(cells).unwrap().is_empty());
// }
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

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// tests of model M5 (NativeSettlementU256) on the REV stacks.
fn above_i64() -> RevAmount {
    RevAmount::from_u128(u128::MAX)
        .checked_add(rev(1))
        .expect("2^128 is a token amount")
}

#[tokio::test]
async fn a_balance_above_i64_max_reads_back_exactly() {
    let space = rspace().await;
    let stacks = rspace_stacks(&space);
    let w = unforgeable(b"whale");
    let big = above_i64();
    stacks.deposit(&w, big).expect("a deposit above i64::MAX");
    stacks
        .deposit(&w, big)
        .expect("a second deposit above i64::MAX");
    let total = big.checked_add(big).expect("2^129 is a token amount");
    assert_eq!(stacks.balance(&w), Ok(total));
    assert_eq!(stacks.combine(&w), Ok(total));
    assert_eq!(space.get_store().get_data(&wallet_channel(&w)).len(), 1);
    assert_eq!(stacks.spend(&w, big), Ok(big));
    assert_eq!(stacks.balance(&w), Ok(big));
}

#[test]
fn an_overflowing_transfer_or_bond_is_refused() {
    use super::genesis::{mint, mint_bonds};
    use super::journal::{journaled_transfers, open_journal};
    let (store, stacks) = mem_stacks();
    let (alice, bob, carol) = (
        unforgeable(b"alice"),
        unforgeable(b"bob"),
        unforgeable(b"carol"),
    );
    stacks
        .deposit(&alice, MAX_AMOUNT)
        .expect("the largest amount");
    stacks
        .deposit(&alice, rev(1))
        .expect("a cell is not checked against its wallet");
    assert_eq!(
        stacks.transfer(&alice, &bob, rev(1)),
        Err(RevStackError::Overflow)
    );
    let cells: &dyn CellStore = store.as_ref();
    open_journal(cells).expect("a journal opens");
    assert_eq!(
        journaled_transfers(
            cells,
            MAX_AMOUNT,
            RevAmount::ZERO,
            &TokenKind::rev(),
            &carol,
            &[(alice.clone(), MAX_AMOUNT), (bob.clone(), rev(1))],
        ),
        Err(RevStackError::InvalidAmount(RevAmount::MAX))
    );
    let (fresh, _) = mem_stacks();
    assert_eq!(
        mint(fresh.clone(), &[
            (bob.clone(), MAX_AMOUNT),
            (carol.clone(), rev(1))
        ]),
        Err(RevStackError::Overflow)
    );
    assert_eq!(
        mint_bonds(fresh, &[(vec![1; 65], MAX_AMOUNT), (vec![2; 65], rev(1))]),
        Err(RevStackError::Overflow)
    );
}

#[test]
fn a_cell_round_trips_through_gbigint() {
    use num_bigint::BigInt;

    use super::cell::CELL_TAG;
    use crate::rust::interpreter::rho_type::{bigint_to_bytes, RhoNumber, RhoString, RhoTuple2};
    let channel = wallet_channel(&unforgeable(b"cell"));
    for amount in [rev(1), above_i64(), MAX_AMOUNT] {
        let cell = make_cell(&channel, amount).expect("a positive amount makes a cell");
        let [par] = cell.a.pars.as_slice() else {
            panic!("a cell holds one tuple");
        };
        let (_, stored) = RhoTuple2::unapply(par).expect("a cell is a tuple");
        assert_eq!(
            stored.exprs[0].expr_instance,
            Some(models::rhoapi::expr::ExprInstance::GBigInt(
                bigint_to_bytes(&BigInt::from(amount))
            ))
        );
        assert_eq!(cell_amount(&cell), Some(amount));
    }
    let mut legacy = make_cell(&channel, rev(5)).expect("a cell");
    legacy.a.pars = vec![RhoTuple2::create_par((
        RhoString::create_par(CELL_TAG.to_string()),
        RhoNumber::create_par(5),
    ))];
    assert_eq!(cell_amount(&legacy), None);
}

#[tokio::test]
async fn a_balance_reply_is_a_bigint() {
    use num_bigint::BigInt;

    use crate::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoString, RhoTuple2};
    let space = rspace().await;
    let stacks = rspace_stacks(&space);
    let (pk, owner) = key_owner();
    let address = VaultAddress::from_deployer_id(pk)
        .expect("a valid key")
        .to_base58();
    let big = above_i64();
    stacks
        .deposit(&owner, big)
        .expect("a deposit above i64::MAX");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the handler
    // takes the close hold, absent outside the close (S7b). It was:
    // let reply = super::native::handle(
    //     Some(space.get_store()),
    //     "balance",
    //     &RhoString::create_par(address),
    //     &[],
    //     None,
    //     0,
    // )
    // .expect("balance is a command");
    let reply = super::native::handle(
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
        // replay; step 5): the handler takes a `CellStore`. It was:
        // Some(space.get_store()),
        Some(Arc::new(HotStoreCells(space.get_store()))),
        "balance",
        &RhoString::create_par(address),
        &[],
        None,
        0,
        None,
    )
    .expect("balance is a command");
    let (flag, value) = RhoTuple2::unapply(&reply).expect("a reply is a pair");
    assert_eq!(RhoBoolean::unapply(&flag), Some(true));
    assert_eq!(value, RhoBigInt::create_par(&BigInt::from(big)));
    assert_eq!(super::native::parse_balance(&reply), Ok(big));
}

#[test]
fn surface_amounts_take_int_or_bigint_in_the_token_range() {
    use num_bigint::BigInt;

    use super::cell::surface_amount;
    use crate::rust::interpreter::rho_type::{RhoBigInt, RhoNumber, RhoString};
    let beyond = BigInt::from(MAX_AMOUNT) + 1u32;
    assert_eq!(surface_amount(&RhoNumber::create_par(5)), Some(rev(5)));
    assert_eq!(surface_amount(&RhoNumber::create_par(-1)), None);
    assert_eq!(
        surface_amount(&RhoBigInt::create_par(&BigInt::from(MAX_AMOUNT))),
        Some(MAX_AMOUNT)
    );
    assert_eq!(surface_amount(&RhoBigInt::create_par(&beyond)), None);
    assert_eq!(
        surface_amount(&RhoBigInt::create_par(&BigInt::from(-1))),
        None
    );
    assert_eq!(
        surface_amount(&RhoString::create_par("5".to_string())),
        None
    );
}

#[test]
fn term_builders_pass_bigints_above_i64_max() {
    use crate::rust::interpreter::compiler::compiler::Compiler;
    let (pk, _) = key_owner();
    let address = VaultAddress::from_deployer_id(pk)
        .expect("a valid key")
        .to_base58();
    let big = above_i64();
    let transfer = super::native::transfer_term(&address, big).expect("a valid transfer");
    assert!(transfer.contains(&format!("\"{address}\", {big}n")));
    assert!(Compiler::source_to_adt(&transfer).is_ok());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a stake is a
    // BigInt, so a stake above i64::MAX bonds, and the term passes it to the native bond and to
    // PoS. It was:
    // assert!(super::native::bond_term(big).is_err());
    // let largest_stake = rev(i64::MAX.unsigned_abs());
    // assert!(super::native::bond_term(largest_stake).is_ok());
    let bond = super::native::bond_term(big).expect("a stake above i64::MAX bonds");
    assert_eq!(bond.matches(&format!("{big}n")).count(), 2, "{bond}");
    assert!(bond.contains(&format!(
        "@PoS!(\"bond\", receipt, {big}n, *deployId, *deployId)"
    )));
    assert!(Compiler::source_to_adt(&bond).is_ok());
    let max = rev(i64::MAX.unsigned_abs());
    let bond = super::native::bond_term(max).expect("a stake of i64::MAX bonds");
    assert!(bond.contains(&format!(
        "@PoS!(\"bond\", receipt, {max}n, *deployId, *deployId)"
    )));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the amount that a move
/// out of a wallet keeps is the larger of its held reservation and its close hold (S7b; model
/// `WalletOutflowAdmission`, invariant `CloseNeverShort`). Without a close hold it is the held
/// reservation. The hold of another wallet does not apply, and an error of the close hold is
/// the error of `kept`.
#[test]
fn kept_is_the_larger_of_the_reservation_and_the_close_hold() {
    use super::close_hold::{kept, CloseHolds};
    use super::reserve::{set_reservation, Reservation};

    struct Holds {
        owner: WalletOwner,
        hold: Option<RevAmount>,
    }

    impl CloseHolds for Holds {
        fn hold(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
            match (*owner == self.owner, self.hold) {
                (true, Some(hold)) => Ok(hold),
                (true, None) => Err(RevStackError::Overflow),
                (false, _) => Ok(RevAmount::ZERO),
            }
        }
    }

    let (_, owner) = key_owner();
    let other = unforgeable(b"another wallet");
    let amounts = [RevAmount::ZERO, rev(1), rev(5), rev(8), MAX_AMOUNT];
    for held in amounts {
        let (store, stacks) = mem_stacks();
        set_reservation(store.as_ref(), &owner, Reservation {
            visible: held,
            held,
        })
        .expect("a reservation");
        assert_eq!(kept(&stacks, &owner, None), Ok(held));
        for hold in amounts {
            let holds = Holds {
                owner: owner.clone(),
                hold: Some(hold),
            };
            assert_eq!(
                kept(&stacks, &owner, Some(&holds)),
                Ok(held.max(hold)),
                "held {held}, close hold {hold}"
            );
            assert_eq!(
                kept(&stacks, &other, Some(&holds)),
                Ok(RevAmount::ZERO),
                "the hold of another wallet does not apply"
            );
        }
        let failing = Holds {
            owner: owner.clone(),
            hold: None,
        };
        assert_eq!(
            kept(&stacks, &owner, Some(&failing)),
            Err(RevStackError::Overflow)
        );
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): a `transfer` of the
/// `rho:rev:wallet` native keeps the close hold of its payer (S7b): a hold of the whole
/// balance refuses a move of one unit and moves nothing, and a hold of the balance less one
/// admits it.
#[tokio::test]
async fn a_native_transfer_keeps_the_close_hold() {
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{ETuple, Expr, GUnforgeable};

    use super::close_hold::CloseHolds;
    use crate::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoTuple2};

    struct PayerHold {
        payer: WalletOwner,
        hold: RevAmount,
    }

    impl CloseHolds for PayerHold {
        fn hold(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
            match *owner == self.payer {
                true => Ok(self.hold),
                false => Ok(RevAmount::ZERO),
            }
        }
    }

    let name = |id: &[u8]| {
        Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: id.to_vec() })),
        }])
    };
    let space = rspace().await;
    let stacks = rspace_stacks(&space);
    let payer = unforgeable(b"close payer");
    stacks.deposit(&payer, rev(10)).expect("a deposit");
    let arg = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ETupleBody(ETuple {
            ps: vec![
                name(b"close payer"),
                name(b"close payee"),
                RhoNumber::create_par(1),
            ],
            ..ETuple::default()
        })),
    }]);
    let transfer = |hold: u64| {
        let holds = PayerHold {
            payer: payer.clone(),
            hold: rev(hold),
        };
        let reply = super::native::handle(
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
            // replay; step 5): the handler takes a `CellStore`. It was:
            // Some(space.get_store()),
            Some(Arc::new(HotStoreCells(space.get_store()))),
            "transfer",
            &arg,
            &[],
            None,
            0,
            Some(&holds),
        )
        .expect("transfer is a command");
        let (flag, _) = RhoTuple2::unapply(&reply).expect("a reply is a pair");
        RhoBoolean::unapply(&flag).expect("a boolean flag")
    };
    assert!(
        !transfer(10),
        "a hold of the whole balance refuses the move"
    );
    assert_eq!(stacks.balance(&payer).expect("a balance"), rev(10));
    assert!(
        transfer(9),
        "a hold of the balance less one admits the move"
    );
    assert_eq!(stacks.balance(&payer).expect("a balance"), rev(9));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): `rho:rev:bond`
/// `delegate` keeps `kept(from)` on both journal paths (lane J design D-f (c); S7b). With the
/// journal open it records one transfer to the escrow and moves no cell; with the journal
/// closed it moves the cells. On both paths a deposit above the balance less the held
/// reservation is refused and writes nothing.
#[test]
fn a_delegation_deposit_keeps_the_held_reservation_on_both_journal_paths() {
    use models::rust::utils::new_etuple_par;

    use super::delegation::{delegation_owner, delegation_receipt_key};
    use super::journal::{entries, open_journal, JournalEntry};
    use super::reserve::{set_reservation, Reservation};
    use crate::rust::interpreter::rho_type::{
        RhoBoolean, RhoByteArray, RhoDeployerId, RhoNumber, RhoString, RhoTuple2,
    };

    let (delegator_pk, delegator) = key_owner();
    let validator_pk = vec![5u8; 65];
    let escrow = delegation_owner(&delegator_pk, &validator_pk);
    let delegate = |store: &Arc<MemCells>, value: i64| {
        let cells: Arc<dyn CellStore> = store.clone();
        let arg = new_etuple_par(vec![
            RhoDeployerId::create_par(delegator_pk.clone()),
            RhoByteArray::create_par(validator_pk.clone()),
            RhoNumber::create_par(value),
        ]);
        let reply = super::bond::handle(
            Some(cells),
            "delegate",
            &arg,
            std::slice::from_ref(&delegator),
            b"delegation random state",
            None,
        )
        .expect("delegate is a rho:rev:bond command");
        let (flag, value) = RhoTuple2::unapply(&reply).expect("a reply is a pair");
        (RhoBoolean::unapply(&flag).expect("a boolean flag"), value)
    };
    for journal in [false, true] {
        let (store, stacks) = mem_stacks();
        stacks.deposit(&delegator, rev(10)).expect("a deposit");
        set_reservation(store.as_ref(), &delegator, Reservation {
            visible: rev(6),
            held: rev(6),
        })
        .expect("a reservation");
        if journal {
            open_journal(store.as_ref()).expect("an open journal");
        }
        let (ok, message) = delegate(&store, 5);
        assert!(
            !ok,
            "journal open {journal}: 5 is above the balance less the hold"
        );
        assert_eq!(
            RhoString::unapply(&message).as_deref(),
            Some("Insufficient funds")
        );
        let (ok, receipt) = delegate(&store, 4);
        assert!(ok, "journal open {journal}: 4 is the balance less the hold");
        assert_eq!(
            delegation_receipt_key(&receipt),
            Ok((delegator_pk.clone(), validator_pk.clone()))
        );
        let recorded = entries(store.as_ref()).expect("a readable journal");
        match journal {
            true => {
                assert_eq!(recorded, vec![JournalEntry::transfer(
                    delegator.clone(),
                    escrow.clone(),
                    rev(4)
                )]);
                assert_eq!(stacks.balance(&delegator).expect("a balance"), rev(10));
                assert_eq!(stacks.balance(&escrow).expect("a balance"), RevAmount::ZERO);
            }
            false => {
                assert!(recorded.is_empty(), "{recorded:?}");
                assert_eq!(stacks.balance(&delegator).expect("a balance"), rev(6));
                assert_eq!(stacks.balance(&escrow).expect("a balance"), rev(4));
            }
        }
    }
}
