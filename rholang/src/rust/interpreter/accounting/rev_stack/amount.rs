use std::fmt;

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use models::rust::rholang::implicits::single_expr;
use num_bigint::{BigInt, BigUint, Sign};

use super::rules::AmountRules;
use crate::rust::interpreter::rho_type::{bigint_to_bytes, RhoBigInt, RhoNumber};

pub const AMOUNT_BYTES: usize = 32;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RevAmount {
    hi: u128,
    lo: u128,
}

impl RevAmount {
    pub const ZERO: Self = Self { hi: 0, lo: 0 };
    pub const MAX: Self = Self {
        hi: u128::MAX,
        lo: u128::MAX,
    };

    pub const fn from_u64(value: u64) -> Self {
        Self {
            hi: 0,
            lo: value as u128,
        }
    }

    pub const fn from_u128(value: u128) -> Self { Self { hi: 0, lo: value } }

    pub const fn is_zero(self) -> bool { self.hi == 0 && self.lo == 0 }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        let (lo, carry) = self.lo.overflowing_add(other.lo);
        let hi = self.hi.checked_add(other.hi)?.checked_add(carry as u128)?;
        Some(Self { hi, lo })
    }

    pub fn checked_sub(self, other: Self) -> Option<Self> {
        let (lo, borrow) = self.lo.overflowing_sub(other.lo);
        let hi = self.hi.checked_sub(other.hi)?.checked_sub(borrow as u128)?;
        Some(Self { hi, lo })
    }

    pub fn saturating_add(self, other: Self) -> Self {
        self.checked_add(other).unwrap_or(Self::MAX)
    }

    pub fn saturating_sub(self, other: Self) -> Self {
        self.checked_sub(other).unwrap_or(Self::ZERO)
    }

    pub fn div_u64(self, divisor: u64) -> Self {
        let divisor = divisor as u128;
        let limbs = [
            (self.hi >> 64) as u64,
            self.hi as u64,
            (self.lo >> 64) as u64,
            self.lo as u64,
        ];
        let mut quotient = [0u64; 4];
        let mut remainder: u128 = 0;
        for (q, limb) in quotient.iter_mut().zip(limbs) {
            let current = (remainder << 64) | limb as u128;
            *q = (current / divisor) as u64;
            remainder = current % divisor;
        }
        Self {
            hi: ((quotient[0] as u128) << 64) | quotient[1] as u128,
            lo: ((quotient[2] as u128) << 64) | quotient[3] as u128,
        }
    }

    pub fn checked_sum(amounts: impl IntoIterator<Item = Self>) -> Option<Self> {
        amounts
            .into_iter()
            .try_fold(Self::ZERO, |total, amount| total.checked_add(amount))
    }

    pub fn to_u64(self) -> Option<u64> {
        if self.hi == 0 {
            u64::try_from(self.lo).ok()
        } else {
            None
        }
    }

    pub fn to_i64(self) -> Option<i64> {
        if self.hi == 0 {
            i64::try_from(self.lo).ok()
        } else {
            None
        }
    }

    pub fn to_be_bytes(self) -> [u8; AMOUNT_BYTES] {
        let mut bytes = [0; AMOUNT_BYTES];
        bytes[..16].copy_from_slice(&self.hi.to_be_bytes());
        bytes[16..].copy_from_slice(&self.lo.to_be_bytes());
        bytes
    }

    pub fn from_be_bytes(bytes: [u8; AMOUNT_BYTES]) -> Self {
        let mut hi = [0; 16];
        let mut lo = [0; 16];
        hi.copy_from_slice(&bytes[..16]);
        lo.copy_from_slice(&bytes[16..]);
        Self {
            hi: u128::from_be_bytes(hi),
            lo: u128::from_be_bytes(lo),
        }
    }

    pub fn to_biguint(self) -> BigUint { BigUint::from_bytes_be(&self.to_be_bytes()) }

    pub fn to_bigint(self) -> BigInt { BigInt::from_biguint(Sign::Plus, self.to_biguint()) }

    pub fn from_biguint(value: &BigUint) -> Option<Self> {
        let bytes = value.to_bytes_be();
        if bytes.len() > AMOUNT_BYTES {
            return None;
        }
        let mut wide = [0; AMOUNT_BYTES];
        wide[AMOUNT_BYTES - bytes.len()..].copy_from_slice(&bytes);
        Some(Self::from_be_bytes(wide))
    }

    pub fn from_bigint(value: &BigInt) -> Option<Self> {
        if value.sign() == Sign::Minus {
            return None;
        }
        Self::from_biguint(value.magnitude())
    }
}

impl From<u64> for RevAmount {
    fn from(value: u64) -> Self { Self::from_u64(value) }
}

impl From<u32> for RevAmount {
    fn from(value: u32) -> Self { Self::from_u64(value as u64) }
}

impl From<u128> for RevAmount {
    fn from(value: u128) -> Self { Self::from_u128(value) }
}

impl From<RevAmount> for BigUint {
    fn from(value: RevAmount) -> Self { value.to_biguint() }
}

impl From<RevAmount> for BigInt {
    fn from(value: RevAmount) -> Self { value.to_bigint() }
}

impl PartialEq<u64> for RevAmount {
    fn eq(&self, other: &u64) -> bool { *self == Self::from_u64(*other) }
}

impl PartialOrd<u64> for RevAmount {
    fn partial_cmp(&self, other: &u64) -> Option<std::cmp::Ordering> {
        Some(self.cmp(&Self::from_u64(*other)))
    }
}

impl TryFrom<i64> for RevAmount {
    type Error = ();

    fn try_from(value: i64) -> Result<Self, ()> {
        u64::try_from(value).map(Self::from_u64).map_err(|_| ())
    }
}

impl TryFrom<&BigInt> for RevAmount {
    type Error = ();

    fn try_from(value: &BigInt) -> Result<Self, ()> { Self::from_bigint(value).ok_or(()) }
}

impl fmt::Display for RevAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.hi == 0 {
            self.lo.fmt(f)
        } else {
            self.to_biguint().fmt(f)
        }
    }
}

impl fmt::Debug for RevAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}

pub fn amount_par(amount: RevAmount) -> Par {
    match amount.to_i64() {
        Some(value) => RhoNumber::create_par(value),
        None => RhoBigInt::create_par(&amount.to_bigint()),
    }
}

pub fn stored_amount(par: &Par) -> Option<RevAmount> {
    match single_expr(par) {
        Some(Expr {
            expr_instance: Some(ExprInstance::GInt(value)),
        }) => RevAmount::try_from(value).ok(),
        Some(Expr {
            expr_instance: Some(ExprInstance::GBigInt(bytes)),
        }) => {
            let value = RhoBigInt::unapply(par)?;
            let amount = RevAmount::from_bigint(&value)?;
            let canonical = amount.to_i64().is_none() && bigint_to_bytes(&value) == bytes;
            canonical.then_some(amount)
        }
        _ => None,
    }
}

pub fn amount_arg(par: &Par, rules: AmountRules) -> Option<RevAmount> {
    if let Some(value) = RhoNumber::unapply(par) {
        return RevAmount::try_from(value).ok();
    }
    match rules {
        AmountRules::Signed64 => None,
        AmountRules::Unsigned256 => RevAmount::from_bigint(&RhoBigInt::unapply(par)?),
    }
}

pub fn positive_amount_arg(par: &Par, rules: AmountRules) -> Option<RevAmount> {
    amount_arg(par, rules).filter(|amount| !amount.is_zero())
}

pub fn amount_literal(amount: RevAmount) -> String {
    match amount.to_i64() {
        Some(value) => value.to_string(),
        None => format!("{amount}n"),
    }
}
