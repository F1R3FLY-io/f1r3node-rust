use shared::rust::u256::U256;
use thiserror::Error;

use super::{
    check_phlo_controls, CheckedPhloControls, PhloControlsError, PhloEnvironment, PhloSchedule,
    SignedPhloControls,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhloOffer {
    pub limit: i64,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered price is the signed
    // 256-bit token amount of the offered deploy. The field was:
    // pub price: i64,
    pub price: U256,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckedPhloOffer<'a> {
    offer: PhloOffer,
    controls: CheckedPhloControls<'a>,
}

impl<'a> CheckedPhloOffer<'a> {
    pub fn offer(self) -> PhloOffer { self.offer }

    pub fn controls(self) -> CheckedPhloControls<'a> { self.controls }
}

impl<'a> CheckedPhloControls<'a> {
    pub fn bind_offer(self, offer: PhloOffer) -> Result<CheckedPhloOffer<'a>, PhloOfferError> {
        check_offer_fields(offer, self.terms(), self.schedule())?;
        Ok(CheckedPhloOffer {
            offer,
            controls: self,
        })
    }
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PhloOfferError {
    #[error("offered phlo limit must be nonnegative")]
    NegativeLimit,
    // Unchanged by the dev merge of 2026-11-18 (DR-138 item 22): no longer produced, because the
    // offered price is an unsigned token amount; the variant stays so that the error type keeps
    // its variants (D15).
    #[error("offered phlo price must be nonnegative")]
    NegativePrice,
    #[error("funding limit differs from the offered phlo limit")]
    LimitMismatch,
    #[error("schedule price differs from the offered phlo price")]
    PriceMismatch,
    #[error(transparent)]
    Controls(#[from] PhloControlsError),
}

fn check_offer_fields(
    offer: PhloOffer,
    terms: SignedPhloControls<'_>,
    schedule: PhloSchedule<'_>,
) -> Result<(), PhloOfferError> {
    let limit = u64::try_from(offer.limit).map_err(|_| PhloOfferError::NegativeLimit)?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered price is already an
    // unsigned token amount, so it is compared with the schedule price directly. The
    // conversion and comparison were:
    // let price = u64::try_from(offer.price).map_err(|_| PhloOfferError::NegativePrice)?;
    // ...
    // if price != schedule.actual_price {
    if limit != terms.limit {
        return Err(PhloOfferError::LimitMismatch);
    }
    if offer.price != schedule.actual_price {
        return Err(PhloOfferError::PriceMismatch);
    }
    Ok(())
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minimum price and the machine
// maximum are token amounts. The parameters were:
//     minimum_price: u64,
//     machine_max: u64,
pub fn check_offered_phlo_controls<'a>(
    environment: PhloEnvironment<'_>,
    minimum_price: U256,
    machine_max: U256,
    offer: PhloOffer,
    terms: SignedPhloControls<'a>,
    schedule: PhloSchedule<'a>,
    resource_bound: u64,
) -> Result<CheckedPhloOffer<'a>, PhloOfferError> {
    check_offer_fields(offer, terms, schedule)?;
    let controls = check_phlo_controls(
        environment,
        minimum_price,
        machine_max,
        terms,
        schedule,
        resource_bound,
    )?;
    Ok(CheckedPhloOffer { offer, controls })
}

#[cfg(test)]
mod tests;
