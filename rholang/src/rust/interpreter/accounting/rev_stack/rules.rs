use models::rhoapi::Par;

use super::hooks::{domain_channel, read_single, write_single};
use super::ops::CellStore;
use super::{RevAmount, RevStackError};
use crate::rust::interpreter::rho_type::RhoNumber;

pub const AMOUNT_RULES_CHANNEL_DOMAIN: &[u8] = b"f1r3fly/rev-stack/amount-rules/v1";

const AMOUNT_RULES_TAG: &str = "amount-rules";

pub const WIDE_AMOUNT_BITS: i64 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountRules {
    Signed64,
    Unsigned256,
}

impl AmountRules {
    pub fn at(store: &dyn CellStore) -> Result<Self, RevStackError> {
        match read_single(store, &amount_rules_channel(), AMOUNT_RULES_TAG)? {
            None => Ok(AmountRules::Signed64),
            Some(bits) if RhoNumber::unapply(&bits) == Some(WIDE_AMOUNT_BITS) => {
                Ok(AmountRules::Unsigned256)
            }
            Some(_) => Err(RevStackError::CorruptWallet(
                "the amount rules datum is malformed".into(),
            )),
        }
    }

    pub fn largest_supply(self) -> RevAmount {
        match self {
            AmountRules::Signed64 => RevAmount::from_u64(i64::MAX as u64),
            AmountRules::Unsigned256 => RevAmount::MAX,
        }
    }
}

pub fn amount_rules_channel() -> Par { domain_channel(AMOUNT_RULES_CHANNEL_DOMAIN) }

pub fn install_wide_amounts(store: &dyn CellStore) -> Result<(), RevStackError> {
    if !store.get_data(&amount_rules_channel()).is_empty() {
        return Err(RevStackError::CorruptWallet(
            "the amount rules are already installed".into(),
        ));
    }
    if !store.get_data(&super::genesis::supply_channel()).is_empty() {
        return Err(RevStackError::CorruptWallet(
            "the amount rules come before the first genesis mint".into(),
        ));
    }
    write_single(
        store,
        &amount_rules_channel(),
        AMOUNT_RULES_TAG,
        RhoNumber::create_par(WIDE_AMOUNT_BITS),
    )
}
