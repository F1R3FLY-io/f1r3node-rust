use models::rhoapi::{ListParWithRandom, Par};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

use super::amount::{amount_par, stored_amount};
use super::{RevAmount, RevStackError};
use crate::rust::interpreter::rho_type::{RhoString, RhoTuple2};

pub const CELL_TAG: &str = "rev";

pub fn make_cell(
    channel: &Par,
    amount: RevAmount,
) -> Result<Datum<ListParWithRandom>, RevStackError> {
    if amount.is_zero() {
        return Err(RevStackError::InvalidAmount(amount));
    }
    let a = ListParWithRandom {
        pars: vec![RhoTuple2::create_par((
            RhoString::create_par(CELL_TAG.to_string()),
            amount_par(amount),
        ))],
        random_state: Vec::new(),
        seal: None,
    };
    let source = Produce::create(channel, &a, false);
    let size = crate::rust::interpreter::matcher::r#match::data_size(&a);
    Ok(Datum {
        a,
        persist: false,
        source,
        size,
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
    stored_amount(&amount).filter(|amount| !amount.is_zero())
}
