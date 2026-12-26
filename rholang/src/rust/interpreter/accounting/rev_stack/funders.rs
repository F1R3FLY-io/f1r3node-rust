use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, ListParWithRandom, Par};
use num_bigint::BigUint;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

use super::amount::{amount_par, stored_amount};
use super::ops::CellStore;
use super::owner::WalletOwner;
use super::{RevAmount, RevStackError};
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

fn malformed() -> RevStackError {
    RevStackError::CorruptWallet("a funder share is malformed".into())
}

pub fn shares(store: &dyn CellStore, process: &WalletOwner) -> Result<Shares, RevStackError> {
    let mut out: Shares = Vec::new();
    for d in store.get_data(&ledger_channel(process)) {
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
                amount_par(amount),
            ))],
            random_state: Vec::new(),
            seal: None,
        };
        let source = Produce::create(&channel, &a, false);
        let size = crate::rust::interpreter::matcher::r#match::data_size(&a);
        store.put_datum(&channel, Datum {
            a,
            persist: false,
            source,
            size,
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
        .map_or(RevAmount::ZERO, |(_, a)| a))
}

pub fn credit(
    store: &dyn CellStore,
    process: &WalletOwner,
    funder: &WalletOwner,
    amount: RevAmount,
) -> Result<(), RevStackError> {
    let mut all = shares(store, process)?;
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

pub fn pro_rata(shares: &Shares, amount: RevAmount) -> Vec<RevAmount> {
    let total: BigUint = shares.iter().map(|(_, a)| a.to_biguint()).sum();
    if total == BigUint::ZERO {
        return vec![RevAmount::ZERO; shares.len()];
    }
    let amount = amount.to_biguint().min(total.clone());
    let mut parts: Vec<BigUint> = Vec::with_capacity(shares.len());
    let mut remainders: Vec<(BigUint, usize)> = Vec::with_capacity(shares.len());
    for (i, (_, s)) in shares.iter().enumerate() {
        let exact = &amount * s.to_biguint();
        parts.push(&exact / &total);
        remainders.push((exact % &total, i));
    }
    let mut left = &amount - parts.iter().sum::<BigUint>();
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, i) in remainders {
        if left == BigUint::ZERO {
            break;
        }
        parts[i] += 1u8;
        left -= 1u8;
    }
    parts
        .iter()
        .map(|p| RevAmount::from_biguint(p).expect("a share part never exceeds its share"))
        .collect()
}

pub fn draw(
    store: &dyn CellStore,
    process: &WalletOwner,
    amount: RevAmount,
) -> Result<Shares, RevStackError> {
    let all = shares(store, process)?;
    let parts = pro_rata(&all, amount);
    let drawn: Shares = all
        .iter()
        .zip(&parts)
        .map(|((f, _), p)| (f.clone(), *p))
        .filter(|(_, p)| !p.is_zero())
        .collect();
    let left: Shares = all
        .into_iter()
        .zip(parts)
        .map(|((f, s), p)| (f, s.saturating_sub(p)))
        .collect();
    write(store, process, &left)?;
    Ok(drawn)
}

pub fn refuse(
    store: &dyn CellStore,
    process: &WalletOwner,
    funder: &WalletOwner,
    amount: RevAmount,
) -> Result<(), RevStackError> {
    let mut all = shares(store, process)?;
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

#[cfg(test)]
mod tests {
    use super::{pro_rata, Shares};
    use crate::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};

    fn shares(amounts: &[u64]) -> Shares {
        amounts
            .iter()
            .enumerate()
            .map(|(i, a)| {
                (
                    WalletOwner::Unforgeable(vec![i as u8; 32]),
                    RevAmount::from(*a),
                )
            })
            .collect()
    }

    #[test]
    fn a_draw_is_split_by_largest_remainder() {
        let split = |held: &[u64], amount: u64| -> Vec<u64> {
            pro_rata(&shares(held), RevAmount::from(amount))
                .into_iter()
                .map(|p| p.to_u64().unwrap())
                .collect()
        };
        assert_eq!(split(&[1, 1, 1], 2), vec![1, 1, 0]);
        assert_eq!(split(&[50, 30, 20], 10), vec![5, 3, 2]);
        assert_eq!(split(&[2, 1], 2), vec![1, 1]);
        assert_eq!(split(&[7, 0, 3], 5), vec![4, 0, 1]);
        assert_eq!(split(&[5, 5], 20), vec![5, 5]);
        assert_eq!(split(&[], 3), Vec::<u64>::new());
    }

    #[test]
    fn a_draw_never_takes_more_than_it_asks_or_a_share_holds() {
        let s = shares(&[13, 29, 1, 57]);
        for amount in 0..=100u64 {
            let parts = pro_rata(&s, RevAmount::from(amount));
            assert_eq!(
                RevAmount::checked_sum(parts.iter().copied()),
                Some(RevAmount::from(amount))
            );
            assert!(parts.iter().zip(&s).all(|(p, (_, h))| p <= h));
        }
    }

    #[test]
    fn a_draw_splits_shares_above_u64_exactly() {
        let big = RevAmount::from(u64::MAX as u128 * 3);
        let held: Shares = vec![
            (WalletOwner::Unforgeable(vec![1; 32]), big),
            (WalletOwner::Unforgeable(vec![2; 32]), big),
        ];
        let parts = pro_rata(&held, big);
        assert_eq!(RevAmount::checked_sum(parts.iter().copied()), Some(big));
        assert!(parts.iter().zip(&held).all(|(p, (_, h))| p <= h));
        assert_eq!(pro_rata(&held, RevAmount::MAX), vec![big, big]);
    }
}
