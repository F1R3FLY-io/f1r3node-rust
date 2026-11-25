use std::cmp::Ordering;
use std::num::NonZeroU64;
use std::str::FromStr;

use num_bigint::{BigInt, Sign};
use proptest::prelude::*;

use super::U256;
use crate::rust::token_amount::TokenAmount;

fn token_max() -> BigInt { (BigInt::from(1) << 256usize) - 1 }

fn boundary_values() -> Vec<BigInt> {
    vec![
        BigInt::from(0),
        BigInt::from(1),
        BigInt::from(i64::MAX),
        BigInt::from(1) << 63usize,
        BigInt::from(1) << 64usize,
        BigInt::from(1) << 128usize,
        token_max(),
    ]
}

fn wire(value: &BigInt) -> [u8; 32] {
    TokenAmount::new(value.clone())
        .expect("every boundary value is a token amount")
        .to_wire()
}

fn oracle(word: &[u8; 32]) -> BigInt { BigInt::from_bytes_be(Sign::Plus, word) }

fn in_range(value: BigInt) -> Option<BigInt> {
    (value.sign() != Sign::Minus && value <= token_max()).then_some(value)
}

fn limb_word(limbs: [u64; 4]) -> [u8; 32] {
    let mut word = [0u8; 32];
    for (index, limb) in limbs.iter().enumerate() {
        word[index * 8..index * 8 + 8].copy_from_slice(&limb.to_be_bytes());
    }
    word
}

fn limb() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0u64),
        Just(1u64),
        Just(1u64 << 63),
        Just(u64::MAX),
        any::<u64>()
    ]
}

fn word() -> impl Strategy<Value = [u8; 32]> {
    prop_oneof![
        3 => any::<[u8; 32]>(),
        3 => prop::array::uniform4(limb()).prop_map(limb_word),
        2 => prop::sample::select(boundary_values()).prop_map(|value| wire(&value)),
    ]
}

fn factor() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(0u64),
        Just(1u64),
        Just(2u64),
        Just(u64::MAX),
        any::<u64>()
    ]
}

fn divisor() -> impl Strategy<Value = NonZeroU64> {
    prop_oneof![Just(1u64), Just(10u64), Just(u64::MAX), 1..=u64::MAX]
        .prop_map(|value| NonZeroU64::new(value).expect("every generated divisor is positive"))
}

#[test]
fn constants_hold_their_values() {
    assert_eq!(BigInt::from(U256::ZERO), BigInt::from(0));
    assert_eq!(BigInt::from(U256::ONE), BigInt::from(1));
    assert_eq!(BigInt::from(U256::MAX), token_max());
    assert_eq!(U256::default(), U256::ZERO);
    assert!(U256::ZERO.is_zero());
    assert!(!U256::ONE.is_zero());
    assert!(!U256::MAX.is_zero());
}

#[test]
fn boundary_pairs_match_big_integers() {
    let boundaries = boundary_values();
    for first in &boundaries {
        for second in &boundaries {
            let first_amount = U256::from_be_bytes(wire(first));
            let second_amount = U256::from_be_bytes(wire(second));
            assert_eq!(
                first_amount.checked_add(second_amount).map(BigInt::from),
                in_range(first + second)
            );
            assert_eq!(
                first_amount.checked_sub(second_amount).map(BigInt::from),
                in_range(first - second)
            );
            assert_eq!(
                BigInt::from(first_amount.monus(second_amount)),
                (first - second).max(BigInt::from(0))
            );
            assert_eq!(first_amount.cmp(&second_amount), first.cmp(second));
            assert_eq!(
                U256::sum_at_least(&[first_amount, second_amount], U256::MAX),
                first + second >= token_max()
            );
        }
        let amount = U256::from_be_bytes(wire(first));
        for factor in [0u64, 1, 2, u64::MAX] {
            assert_eq!(
                amount.mul_u64(factor).map(BigInt::from),
                in_range(first * factor)
            );
        }
    }
}

#[test]
fn carries_and_borrows_cross_every_limb() {
    let below_limb = U256::from_u64(u64::MAX);
    assert_eq!(
        below_limb.checked_add(U256::ONE),
        Some(U256::from_u128(1u128 << 64))
    );
    assert_eq!(
        U256::from_u128(1u128 << 64).checked_sub(U256::ONE),
        Some(below_limb)
    );
    assert_eq!(U256::MAX.checked_add(U256::ONE), None);
    assert_eq!(U256::MAX.checked_add(U256::ZERO), Some(U256::MAX));
    assert_eq!(U256::ZERO.checked_sub(U256::ONE), None);
    assert_eq!(U256::ZERO.monus(U256::MAX), U256::ZERO);
    assert_eq!(U256::MAX.mul_u64(2), None);
    assert_eq!(U256::MAX.mul_u64(1), Some(U256::MAX));
    assert_eq!(U256::MAX.mul_u64(0), Some(U256::ZERO));
    let largest_divisor = NonZeroU64::new(u64::MAX).expect("u64::MAX is positive");
    let (quotient, remainder) = U256::MAX.div_rem_u64(largest_divisor);
    assert_eq!(
        BigInt::from(quotient) * u64::MAX + remainder,
        token_max(),
        "quotient and remainder recompose the dividend"
    );
}

#[test]
fn sums_compare_without_overflow() {
    assert!(U256::sum_at_least(&[], U256::ZERO));
    assert!(!U256::sum_at_least(&[], U256::ONE));
    assert!(U256::sum_at_least(&[U256::MAX, U256::MAX], U256::MAX));
    assert!(U256::sum_at_least(
        &[U256::MAX, U256::ONE, U256::ZERO],
        U256::MAX
    ));
    assert!(!U256::sum_at_least(
        &[U256::ONE, U256::ONE],
        U256::from_u64(3)
    ));
}

#[test]
fn out_of_range_inputs_are_refused() {
    let above = BigInt::from(1) << 256usize;
    let negative = BigInt::from(-1);
    assert!(U256::try_from(&above).is_err());
    assert!(U256::try_from(&negative).is_err());
    assert!(U256::from_str(&above.to_string()).is_err());
    assert!(U256::from_str("-1").is_err());
    for value in ["", "00", "01", "+1", "-0", "1.0", "1e2", " 1", "1 "] {
        assert!(U256::from_str(value).is_err(), "{value}");
    }
}

proptest! {
    #[test]
    fn checked_add_matches_the_exact_sum(first in word(), second in word()) {
        let actual = U256::from_be_bytes(first)
            .checked_add(U256::from_be_bytes(second))
            .map(BigInt::from);
        prop_assert_eq!(actual, in_range(oracle(&first) + oracle(&second)));
    }

    #[test]
    fn checked_sub_matches_the_exact_difference(first in word(), second in word()) {
        let actual = U256::from_be_bytes(first)
            .checked_sub(U256::from_be_bytes(second))
            .map(BigInt::from);
        prop_assert_eq!(actual, in_range(oracle(&first) - oracle(&second)));
    }

    #[test]
    fn monus_is_the_floored_difference(first in word(), second in word()) {
        let actual = U256::from_be_bytes(first).monus(U256::from_be_bytes(second));
        let expected = (oracle(&first) - oracle(&second)).max(BigInt::from(0));
        prop_assert_eq!(BigInt::from(actual), expected);
    }

    #[test]
    fn mul_u64_matches_the_exact_product(value in word(), factor in factor()) {
        let actual = U256::from_be_bytes(value).mul_u64(factor).map(BigInt::from);
        prop_assert_eq!(actual, in_range(oracle(&value) * factor));
    }

    #[test]
    fn div_rem_u64_matches_integer_division(value in word(), divisor in divisor()) {
        let (quotient, remainder) = U256::from_be_bytes(value).div_rem_u64(divisor);
        let dividend = oracle(&value);
        let divisor_value = BigInt::from(divisor.get());
        prop_assert_eq!(BigInt::from(quotient), &dividend / &divisor_value);
        prop_assert_eq!(BigInt::from(remainder), &dividend % &divisor_value);
    }

    #[test]
    fn sum_at_least_compares_the_exact_total(
        values in prop::collection::vec(word(), 0..8),
        target in word(),
    ) {
        let total: BigInt = values.iter().map(oracle).sum();
        let amounts: Vec<U256> = values.iter().copied().map(U256::from_be_bytes).collect();
        prop_assert_eq!(
            U256::sum_at_least(&amounts, U256::from_be_bytes(target)),
            oracle(&target) <= total
        );
    }

    #[test]
    fn order_matches_the_numeric_order(first in word(), second in word()) {
        let first_amount = U256::from_be_bytes(first);
        let second_amount = U256::from_be_bytes(second);
        let expected = oracle(&first).cmp(&oracle(&second));
        prop_assert_eq!(first_amount.cmp(&second_amount), expected);
        prop_assert_eq!(first_amount.partial_cmp(&second_amount), Some(expected));
        prop_assert_eq!(first_amount == second_amount, expected == Ordering::Equal);
    }

    #[test]
    fn words_match_the_token_amount_encoding(value in word()) {
        let amount = U256::from_be_bytes(value);
        let token = TokenAmount::from_wire(&value).expect("every 32-byte word is a token amount");
        prop_assert_eq!(amount.to_be_bytes(), token.to_wire());
        prop_assert_eq!(U256::from(token.clone()), amount);
        prop_assert_eq!(TokenAmount::from(amount), token);
        prop_assert_eq!(BigInt::from(amount), oracle(&value));
    }

    #[test]
    fn decimal_form_matches_big_integers(value in word()) {
        let amount = U256::from_be_bytes(value);
        let decimal = oracle(&value).to_string();
        prop_assert_eq!(amount.to_string(), decimal.clone());
        prop_assert_eq!(U256::from_str(&decimal), Ok(amount));
        prop_assert_eq!(U256::try_from(&oracle(&value)), Ok(amount));
    }

    #[test]
    fn values_outside_the_range_are_refused(value in word()) {
        let above = oracle(&value) + (BigInt::from(1) << 256usize);
        let below: BigInt = -(oracle(&value) + 1u8);
        for outside in [above, below] {
            prop_assert!(U256::try_from(&outside).is_err());
            prop_assert!(U256::from_str(&outside.to_string()).is_err());
        }
    }

    #[test]
    fn small_integers_convert_exactly(small in any::<u64>(), wide in any::<u128>()) {
        prop_assert_eq!(BigInt::from(U256::from_u64(small)), BigInt::from(small));
        prop_assert_eq!(BigInt::from(U256::from_u128(wide)), BigInt::from(wide));
    }
}
