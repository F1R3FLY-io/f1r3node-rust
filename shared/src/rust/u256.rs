mod core;

#[cfg(test)]
mod tests;

use std::fmt;
use std::str::FromStr;

use num_bigint::{BigInt, Sign};

pub use self::core::U256;
use crate::rust::token_amount::TokenAmount;

impl U256 {
    pub const fn from_u64(value: u64) -> Self { self::core::from_u64(value) }

    pub fn from_u128(value: u128) -> Self { self::core::from_u128(value) }

    pub fn sum_at_least(values: &[Self], target: Self) -> bool {
        self::core::sum_at_least(values, target)
    }

    pub fn from_be_bytes(bytes: [u8; 32]) -> Self { self::core::from_be_bytes(bytes) }
}

impl From<TokenAmount> for U256 {
    fn from(value: TokenAmount) -> Self { Self::from_be_bytes(value.to_wire()) }
}

impl From<U256> for TokenAmount {
    fn from(value: U256) -> Self {
        TokenAmount::from_wire(&value.to_be_bytes())
            .expect("a 32-byte big-endian word is always a token amount")
    }
}

impl From<U256> for BigInt {
    fn from(value: U256) -> Self { BigInt::from_bytes_be(Sign::Plus, &value.to_be_bytes()) }
}

impl TryFrom<&BigInt> for U256 {
    type Error = String;

    fn try_from(value: &BigInt) -> Result<Self, String> {
        TokenAmount::new(value.clone()).map(Self::from)
    }
}

impl fmt::Display for U256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { BigInt::from(*self).fmt(f) }
}

impl FromStr for U256 {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> { TokenAmount::parse(value).map(Self::from) }
}
