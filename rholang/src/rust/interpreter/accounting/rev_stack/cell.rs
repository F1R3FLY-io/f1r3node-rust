use models::rhoapi::{ListParWithRandom, Par};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
use num_bigint::BigInt;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): a
// cell holds its amount as a `GBigInt`. It was:
// use super::{RevAmount, RevStackError, MAX_AMOUNT};
// use crate::rust::interpreter::rho_type::{RhoNumber, RhoString, RhoTuple2};
use super::{RevAmount, RevStackError};
use crate::rust::interpreter::rho_type::{RhoBigInt, RhoNumber, RhoString, RhoTuple2};

pub const CELL_TAG: &str = "rev";

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the one
// encoding of a stored REV amount.
pub fn amount_par(amount: RevAmount) -> Par { RhoBigInt::create_par(&BigInt::from(amount)) }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): a stored
// amount is a `GBigInt` in the token range.
pub fn stored_amount(par: &Par) -> Option<RevAmount> {
    RevAmount::try_from(&RhoBigInt::unapply(par)?).ok()
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): an amount
// that Rholang code passes is an `Int` or a `BigInt` in the token range (Q11).
pub fn surface_amount(par: &Par) -> Option<RevAmount> {
    match (RhoNumber::unapply(par), RhoBigInt::unapply(par)) {
        (Some(number), _) => u64::try_from(number).ok().map(RevAmount::from_u64),
        (None, Some(big)) => RevAmount::try_from(&big).ok(),
        (None, None) => None,
    }
}

pub fn make_cell(
    channel: &Par,
    amount: RevAmount,
) -> Result<Datum<ListParWithRandom>, RevStackError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // if amount == 0 || amount > MAX_AMOUNT {
    if amount.is_zero() {
        return Err(RevStackError::InvalidAmount(amount));
    }
    let a = ListParWithRandom {
        pars: vec![RhoTuple2::create_par((
            RhoString::create_par(CELL_TAG.to_string()),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3,
            // step 3). It was:
            // RhoNumber::create_par(amount as i64),
            amount_par(amount),
        ))],
        random_state: Vec::new(),
        cost_authority: None,
        cost_stack: None,
    };
    let source = Produce::create(channel, &a, false);
    Ok(Datum {
        a,
        persist: false,
        source,
    })
}

pub fn cell_amount(datum: &Datum<ListParWithRandom>) -> Option<RevAmount> {
    if datum.persist {
        return None;
    }
    let [par] = datum.a.pars.as_slice() else {
        return None;
    };
    let (tag, amount) = RhoTuple2::unapply(par)?;
    if RhoString::unapply(&tag)?.as_str() != CELL_TAG {
        return None;
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
    // It was:
    // let amount = RhoNumber::unapply(&amount)?;
    // if amount <= 0 {
    //     return None;
    // }
    // Some(amount as RevAmount)
    let amount = stored_amount(&amount)?;
    if amount.is_zero() {
        return None;
    }
    Some(amount)
}
