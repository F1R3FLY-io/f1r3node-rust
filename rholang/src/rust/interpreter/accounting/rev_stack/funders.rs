// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, ListParWithRandom, Par};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// pro-rata split is exact.
use num_bigint::BigInt;
use num_traits::Zero;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): a share
// holds its amount as a `GBigInt`.
use super::cell::{amount_par, stored_amount};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_order::stripe_turn;
use super::ops::CellStore;
use super::owner::WalletOwner;
use super::{RevAmount, RevStackError};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
// was:
// use crate::rust::interpreter::rho_type::{RhoByteArray, RhoNumber, RhoTuple2};
use crate::rust::interpreter::rho_type::{RhoByteArray, RhoTuple2};

pub const FUNDERS_DOMAIN: &[u8] = b"f1r3fly/rev-stack/funders/v1";

pub type Shares = Vec<(WalletOwner, RevAmount)>;

fn ledger_channel(process: &WalletOwner) -> Par {
    let mut input = FUNDERS_DOMAIN.to_vec();
    input.extend(process.canonical_bytes());
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: Blake2b256::hash(input),
        })),
    }])
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the id of
/// the ledger channel of `process`, which keys its funders stripe and its close-order list.
pub fn ledger_channel_id(process: &WalletOwner) -> Vec<u8> {
    let mut input = FUNDERS_DOMAIN.to_vec();
    input.extend(process.canonical_bytes());
    Blake2b256::hash(input)
}

const LEDGER_STRIPES: usize = 256;

static LEDGER_LOCKS: LazyLock<Vec<Mutex<()>>> =
    LazyLock::new(|| (0..LEDGER_STRIPES).map(|_| Mutex::new(())).collect());

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the funders
/// stripe of the ledger of `process`. A funders operation is one critical section, which fixes
/// N5, and in the close it takes the step's turn (C3).
fn ledger_lock(process: &WalletOwner) -> Result<MutexGuard<'static, ()>, RevStackError> {
    let id = ledger_channel_id(process);
    let guard = LEDGER_LOCKS[usize::from(id[0]) % LEDGER_STRIPES]
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    stripe_turn(&id)?;
    Ok(guard)
}

fn malformed() -> RevStackError {
    RevStackError::CorruptWallet("a funder share is malformed".into())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the read
// of the ledger is one funders step under the ledger's stripe (C3; N5). It was:
// pub fn shares(store: &dyn CellStore, process: &WalletOwner) -> Result<Shares, RevStackError> {
//     let mut out: Shares = Vec::new();
//     for d in store.get_data(&ledger_channel(process)) {
//         let [par] = d.a.pars.as_slice() else {
//             return Err(malformed());
//         };
//         let (funder, amount) = RhoTuple2::unapply(par).ok_or_else(malformed)?;
//         let funder = RhoByteArray::unapply(&funder)
//             .and_then(|b| WalletOwner::from_canonical_bytes(&b))
//             .ok_or_else(malformed)?;
//         // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
//         // It was:
//         // let amount = RhoNumber::unapply(&amount)
//         //     .filter(|a| *a > 0)
//         //     .ok_or_else(malformed)? as RevAmount;
//         let amount = stored_amount(&amount)
//             .filter(|a| !a.is_zero())
//             .ok_or_else(malformed)?;
//         match out.iter_mut().find(|(f, _)| *f == funder) {
//             Some((_, total)) => *total = total.checked_add(amount).ok_or_else(malformed)?,
//             None => out.push((funder, amount)),
//         }
//     }
//     out.sort_by_cached_key(|(f, _)| f.canonical_bytes());
//     Ok(out)
// }
pub fn shares(store: &dyn CellStore, process: &WalletOwner) -> Result<Shares, RevStackError> {
    let _guard = ledger_lock(process)?;
    ledger_shares(store, process)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the shares
/// of the ledger of `process`. The caller holds the ledger's stripe.
fn ledger_shares(store: &dyn CellStore, process: &WalletOwner) -> Result<Shares, RevStackError> {
    let data = store.get_data(&ledger_channel(process));
    let mut out: Shares = Vec::with_capacity(data.len());
    for d in data {
        let [par] = d.a.pars.as_slice() else {
            return Err(malformed());
        };
        let (funder, amount) = RhoTuple2::unapply(par).ok_or_else(malformed)?;
        let funder = RhoByteArray::unapply(&funder)
            .and_then(|b| WalletOwner::from_canonical_bytes(&b))
            .ok_or_else(malformed)?;
        let amount = stored_amount(&amount)
            .filter(|a| !a.is_zero())
            .ok_or_else(malformed)?;
        match out.iter_mut().find(|(f, _)| *f == funder) {
            Some((_, total)) => *total = total.checked_add(amount).ok_or_else(malformed)?,
            None => out.push((funder, amount)),
        }
    }
    out.sort_by_cached_key(|(f, _)| f.canonical_bytes());
    Ok(out)
}

fn write(
    store: &dyn CellStore,
    process: &WalletOwner,
    shares: &Shares,
) -> Result<(), RevStackError> {
    let channel = ledger_channel(process);
    let n = store.get_data(&channel).len();
    for index in (0..n).rev() {
        store.remove_datum(&channel, index as i32)?;
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
    // was:
    // let mut sorted: Shares = shares.iter().filter(|(_, a)| *a > 0).cloned().collect();
    let mut sorted: Shares = shares
        .iter()
        .filter(|(_, a)| !a.is_zero())
        .cloned()
        .collect();
    sorted.sort_by_cached_key(|(f, _)| f.canonical_bytes());
    for (funder, amount) in sorted {
        let a = ListParWithRandom {
            pars: vec![RhoTuple2::create_par((
                RhoByteArray::create_par(funder.canonical_bytes()),
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
                // It was:
                // RhoNumber::create_par(amount as i64),
                amount_par(amount),
            ))],
            random_state: Vec::new(),
            cost_authority: None,
            cost_stack: None,
        };
        let source = Produce::create(&channel, &a, false);
        store.put_datum(&channel, Datum {
            a,
            persist: false,
            source,
        });
    }
    Ok(())
}

pub fn share(
    store: &dyn CellStore,
    process: &WalletOwner,
    funder: &WalletOwner,
) -> Result<RevAmount, RevStackError> {
    Ok(shares(store, process)?
        .into_iter()
        .find(|(f, _)| f == funder)
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // .map_or(0, |(_, a)| a))
        .map_or(RevAmount::ZERO, |(_, a)| a))
}

pub fn credit(
    store: &dyn CellStore,
    process: &WalletOwner,
    funder: &WalletOwner,
    amount: RevAmount,
) -> Result<(), RevStackError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    // read and the write are one funders step under the ledger's stripe (C3; N5). It was:
    // let mut all = shares(store, process)?;
    let _guard = ledger_lock(process)?;
    let mut all = ledger_shares(store, process)?;
    match all.iter_mut().find(|(f, _)| f == funder) {
        Some((_, total)) => {
            *total = total
                .checked_add(amount)
                .ok_or(RevStackError::InvalidAmount(amount))?
        }
        None => all.push((funder.clone(), amount)),
    }
    write(store, process, &all)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// split is exact in `BigInt`, because a product of two token amounts can
// exceed `u128`. Each part is at most its share, so it is a token amount. It
// was:
// pub fn pro_rata(shares: &Shares, amount: RevAmount) -> Vec<RevAmount> {
//     let total: u128 = shares.iter().map(|(_, a)| *a as u128).sum();
//     if total == 0 {
//         return vec![0; shares.len()];
//     }
//     let amount = (amount as u128).min(total);
//     let mut parts: Vec<u128> = Vec::with_capacity(shares.len());
//     let mut remainders: Vec<(u128, usize)> = Vec::with_capacity(shares.len());
//     for (i, (_, s)) in shares.iter().enumerate() {
//         let exact = amount * *s as u128;
//         parts.push(exact / total);
//         remainders.push((exact % total, i));
//     }
//     let mut left = amount - parts.iter().sum::<u128>();
//     remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
//     for (_, i) in remainders {
//         if left == 0 {
//             break;
//         }
//         parts[i] += 1;
//         left -= 1;
//     }
//     parts.into_iter().map(|p| p as RevAmount).collect()
// }
pub fn pro_rata(shares: &Shares, amount: RevAmount) -> Vec<RevAmount> {
    let total = shares
        .iter()
        .fold(BigInt::zero(), |sum, (_, a)| sum + BigInt::from(*a));
    if total.is_zero() {
        return vec![RevAmount::ZERO; shares.len()];
    }
    let amount = BigInt::from(amount).min(total.clone());
    let mut parts: Vec<BigInt> = Vec::with_capacity(shares.len());
    let mut remainders: Vec<(BigInt, usize)> = Vec::with_capacity(shares.len());
    for (i, (_, s)) in shares.iter().enumerate() {
        let exact = &amount * BigInt::from(*s);
        parts.push(&exact / &total);
        remainders.push((exact % &total, i));
    }
    let mut left = parts.iter().fold(amount, |left, part| left - part);
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in remainders {
        if left.is_zero() {
            break;
        }
        parts[i] += 1u32;
        left -= 1u32;
    }
    parts
        .iter()
        .map(|part| RevAmount::try_from(part).expect("a pro-rata part is at most its share"))
        .collect()
}

pub fn draw(
    store: &dyn CellStore,
    process: &WalletOwner,
    amount: RevAmount,
) -> Result<Shares, RevStackError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    // read and the write are one funders step under the ledger's stripe (C3; N5). It was:
    // let all = shares(store, process)?;
    let _guard = ledger_lock(process)?;
    let all = ledger_shares(store, process)?;
    let parts = pro_rata(&all, amount);
    let drawn: Shares = all
        .iter()
        .zip(&parts)
        .map(|((f, _), p)| (f.clone(), *p))
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // .filter(|(_, p)| *p > 0)
        .filter(|(_, p)| !p.is_zero())
        .collect();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
    // was:
    // let left: Shares = all
    //     .into_iter()
    //     .zip(parts)
    //     .map(|((f, s), p)| (f, s - p))
    //     .collect();
    let left: Shares = all
        .into_iter()
        .zip(parts)
        .map(|((f, s), p)| {
            s.checked_sub(p)
                .map(|rest| (f, rest))
                .ok_or(RevStackError::InsufficientFunds {
                    balance: s,
                    requested: p,
                })
        })
        .collect::<Result<_, _>>()?;
    write(store, process, &left)?;
    Ok(drawn)
}

pub fn refuse(
    store: &dyn CellStore,
    process: &WalletOwner,
    funder: &WalletOwner,
    amount: RevAmount,
) -> Result<(), RevStackError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    // read and the write are one funders step under the ledger's stripe (C3; N5). It was:
    // let mut all = shares(store, process)?;
    let _guard = ledger_lock(process)?;
    let mut all = ledger_shares(store, process)?;
    let Some((_, held)) = all.iter_mut().find(|(f, _)| f == funder) else {
        return Err(RevStackError::InvalidAmount(amount));
    };
    *held = held
        .checked_sub(amount)
        .ok_or(RevStackError::InsufficientFunds {
            balance: *held,
            requested: amount,
        })?;
    write(store, process, &all)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
// tests use token amounts. They were:
// #[cfg(test)]
// mod tests {
//     use super::{pro_rata, Shares};
//     use crate::rust::interpreter::accounting::rev_stack::WalletOwner;
//
//     fn shares(amounts: &[u64]) -> Shares {
//         amounts
//             .iter()
//             .enumerate()
//             .map(|(i, a)| (WalletOwner::Unforgeable(vec![i as u8; 32]), *a))
//             .collect()
//     }
//
//     #[test]
//     fn a_draw_is_split_by_largest_remainder() {
//         assert_eq!(pro_rata(&shares(&[1, 1, 1]), 2), vec![1, 1, 0]);
//         assert_eq!(pro_rata(&shares(&[50, 30, 20]), 10), vec![5, 3, 2]);
//         assert_eq!(pro_rata(&shares(&[2, 1]), 2), vec![1, 1]);
//         assert_eq!(pro_rata(&shares(&[7, 0, 3]), 5), vec![4, 0, 1]);
//         assert_eq!(pro_rata(&shares(&[5, 5]), 20), vec![5, 5]);
//         assert_eq!(pro_rata(&shares(&[]), 3), Vec::<u64>::new());
//     }
//
//     #[test]
//     fn a_draw_never_takes_more_than_it_asks_or_a_share_holds() {
//         let s = shares(&[13, 29, 1, 57]);
//         for amount in 0..=100 {
//             let parts = pro_rata(&s, amount);
//             assert_eq!(parts.iter().sum::<u64>(), amount);
//             assert!(parts.iter().zip(&s).all(|(p, (_, h))| p <= h));
//         }
//     }
// }
#[cfg(test)]
mod tests {
    use super::{pro_rata, Shares};
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3). It
    // was:
    // use crate::rust::interpreter::accounting::rev_stack::WalletOwner;
    use crate::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};

    fn amounts(values: &[u64]) -> Vec<RevAmount> {
        values.iter().copied().map(RevAmount::from_u64).collect()
    }

    fn shares(values: &[RevAmount]) -> Shares {
        values
            .iter()
            .enumerate()
            .map(|(i, a)| (WalletOwner::Unforgeable(vec![i as u8; 32]), *a))
            .collect()
    }

    fn split(held: &[u64], amount: u64) -> Vec<RevAmount> {
        pro_rata(&shares(&amounts(held)), RevAmount::from_u64(amount))
    }

    #[test]
    fn a_draw_is_split_by_largest_remainder() {
        assert_eq!(split(&[1, 1, 1], 2), amounts(&[1, 1, 0]));
        assert_eq!(split(&[50, 30, 20], 10), amounts(&[5, 3, 2]));
        assert_eq!(split(&[2, 1], 2), amounts(&[1, 1]));
        assert_eq!(split(&[7, 0, 3], 5), amounts(&[4, 0, 1]));
        assert_eq!(split(&[5, 5], 20), amounts(&[5, 5]));
        assert_eq!(split(&[], 3), Vec::<RevAmount>::new());
    }

    #[test]
    fn a_draw_never_takes_more_than_it_asks_or_a_share_holds() {
        let held = amounts(&[13, 29, 1, 57]);
        for amount in 0..=100u64 {
            let parts = pro_rata(&shares(&held), RevAmount::from_u64(amount));
            let drawn = parts
                .iter()
                .try_fold(RevAmount::ZERO, |sum, part| sum.checked_add(*part))
                .expect("the parts of a draw sum to a token amount");
            assert_eq!(drawn, RevAmount::from_u64(amount));
            assert!(parts.iter().zip(&held).all(|(p, h)| p <= h));
        }
    }

    #[test]
    fn a_draw_splits_shares_whose_products_exceed_u128_exactly() {
        let half_up = RevAmount::MAX
            .checked_sub(
                RevAmount::MAX
                    .div_rem_u64(std::num::NonZeroU64::new(2).expect("two"))
                    .0,
            )
            .expect("half of the largest amount");
        let half_down = RevAmount::MAX
            .div_rem_u64(std::num::NonZeroU64::new(2).expect("two"))
            .0;
        assert_eq!(
            pro_rata(&shares(&[RevAmount::MAX, RevAmount::MAX]), RevAmount::MAX),
            vec![half_up, half_down]
        );
    }
}
