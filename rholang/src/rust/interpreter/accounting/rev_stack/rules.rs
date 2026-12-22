use models::rhoapi::Par;

use super::hooks::{domain_channel, read_single, write_single};
use super::ops::CellStore;
use super::{RevAmount, RevStackError};
use crate::rust::interpreter::rho_type::{RhoNumber, RhoString};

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
    install(
        store,
        &amount_rules_channel(),
        AMOUNT_RULES_TAG,
        RhoNumber::create_par(WIDE_AMOUNT_BITS),
        "amount",
    )
}

pub const CREDIT_RULES_CHANNEL_DOMAIN: &[u8] = b"f1r3fly/rev-stack/credit-rules/v1";

const CREDIT_RULES_TAG: &str = "credit-rules";

pub const COMBINED_CREDITS: &str = "combined";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreditRules {
    Separate,
    Combined,
}

impl CreditRules {
    pub fn at(store: &dyn CellStore) -> Result<Self, RevStackError> {
        match read_single(store, &credit_rules_channel(), CREDIT_RULES_TAG)? {
            None => Ok(CreditRules::Separate),
            Some(rules) if RhoString::unapply(&rules).as_deref() == Some(COMBINED_CREDITS) => {
                Ok(CreditRules::Combined)
            }
            Some(_) => Err(RevStackError::CorruptWallet(
                "the credit rules datum is malformed".into(),
            )),
        }
    }
}

pub fn credit_rules_channel() -> Par { domain_channel(CREDIT_RULES_CHANNEL_DOMAIN) }

pub fn install_combined_credits(store: &dyn CellStore) -> Result<(), RevStackError> {
    install(
        store,
        &credit_rules_channel(),
        CREDIT_RULES_TAG,
        RhoString::create_par(COMBINED_CREDITS.to_string()),
        "credit",
    )
}

fn install(
    store: &dyn CellStore,
    channel: &Par,
    tag: &str,
    value: Par,
    name: &str,
) -> Result<(), RevStackError> {
    if !store.get_data_checked(channel)?.is_empty() {
        return Err(RevStackError::CorruptWallet(format!(
            "the {name} rules are already installed"
        )));
    }
    if !store
        .get_data_checked(&super::genesis::supply_channel())?
        .is_empty()
    {
        return Err(RevStackError::CorruptWallet(format!(
            "the {name} rules come before the first genesis mint"
        )));
    }
    write_single(store, channel, tag, value)
}
