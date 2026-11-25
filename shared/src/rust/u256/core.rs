use std::cmp::Ordering;
use std::num::NonZeroU64;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
const LIMB_BASE: u128 = 0x1_0000_0000_0000_0000;

#[cfg_attr(verus_keep_ghost, verus_verify)]
const BYTE_BASE: u64 = 0x100;

#[cfg_attr(verus_keep_ghost, verus_verify(external_derive))]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct U256([u64; 4]);

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn limbs_value(limbs: [u64; 4]) -> nat {
        (((limbs[0] as int * 0x1_0000_0000_0000_0000 + limbs[1] as int) * 0x1_0000_0000_0000_0000
            + limbs[2] as int) * 0x1_0000_0000_0000_0000 + limbs[3] as int) as nat
    }

    pub open spec fn token_max() -> nat {
        (0x1_0000_0000_0000_0000int * 0x1_0000_0000_0000_0000 * 0x1_0000_0000_0000_0000
            * 0x1_0000_0000_0000_0000 - 1) as nat
    }

    pub open spec fn value_order(first: nat, second: nat) -> Ordering {
        if first < second {
            Ordering::Less
        } else if first == second {
            Ordering::Equal
        } else {
            Ordering::Greater
        }
    }

    pub open spec fn limb_bytes_value(bytes: [u8; 8]) -> nat {
        (((((((bytes[0] as int * 256 + bytes[1] as int) * 256 + bytes[2] as int) * 256
            + bytes[3] as int) * 256 + bytes[4] as int) * 256 + bytes[5] as int) * 256
            + bytes[6] as int) * 256 + bytes[7] as int) as nat
    }

    pub open spec fn byte_group_value(bytes: [u8; 32], start: int) -> nat {
        (((((((bytes[start] as int * 256 + bytes[start + 1] as int) * 256
            + bytes[start + 2] as int) * 256 + bytes[start + 3] as int) * 256
            + bytes[start + 4] as int) * 256 + bytes[start + 5] as int) * 256
            + bytes[start + 6] as int) * 256 + bytes[start + 7] as int) as nat
    }

    pub open spec fn bytes_value(bytes: [u8; 32]) -> nat {
        (((byte_group_value(bytes, 0) * 0x1_0000_0000_0000_0000 + byte_group_value(bytes, 8))
            * 0x1_0000_0000_0000_0000 + byte_group_value(bytes, 16)) * 0x1_0000_0000_0000_0000
            + byte_group_value(bytes, 24)) as nat
    }

    pub open spec fn values_total(values: Seq<U256>) -> nat
        decreases values.len(),
    {
        if values.len() == 0 {
            0
        } else {
            values_total(values.drop_last()) + values.last()@
        }
    }

    impl View for U256 {
        type V = nat;

        closed spec fn view(&self) -> nat {
            limbs_value(self.0)
        }
    }

    impl vstd::std_specs::cmp::PartialOrdSpecImpl for U256 {
        open spec fn obeys_partial_cmp_spec() -> bool {
            true
        }

        open spec fn partial_cmp_spec(&self, other: &Self) -> Option<Ordering> {
            Some(value_order(self@, other@))
        }
    }

    impl vstd::std_specs::cmp::OrdSpecImpl for U256 {
        open spec fn obeys_cmp_spec() -> bool {
            true
        }

        open spec fn cmp_spec(&self, other: &Self) -> Ordering {
            value_order(self@, other@)
        }
    }

    pub proof fn lemma_value_within_token_max(value: U256)
        ensures
            value@ <= token_max(),
    {
    }

    pub proof fn lemma_value_injective(first: U256, second: U256)
        requires
            first@ == second@,
        ensures
            first == second,
    {
        assert(first.0[0] == second.0[0]);
        assert(first.0[1] == second.0[1]);
        assert(first.0[2] == second.0[2]);
        assert(first.0[3] == second.0[3]);
        assert(first.0 =~= second.0);
    }

    proof fn lemma_byte_group_injective(first: [u8; 32], second: [u8; 32], start: int)
        requires
            0 <= start <= 24,
            byte_group_value(first, start) == byte_group_value(second, start),
        ensures
            forall|index: int| start <= index < start + 8 ==> #[trigger] first[index] == second[index],
    {
        assert(first[start] == second[start]);
        assert(first[start + 1] == second[start + 1]);
        assert(first[start + 2] == second[start + 2]);
        assert(first[start + 3] == second[start + 3]);
        assert(first[start + 4] == second[start + 4]);
        assert(first[start + 5] == second[start + 5]);
        assert(first[start + 6] == second[start + 6]);
        assert(first[start + 7] == second[start + 7]);
    }

    pub proof fn lemma_bytes_value_injective(first: [u8; 32], second: [u8; 32])
        requires
            bytes_value(first) == bytes_value(second),
        ensures
            first == second,
    {
        assert(byte_group_value(first, 0) == byte_group_value(second, 0));
        assert(byte_group_value(first, 8) == byte_group_value(second, 8));
        assert(byte_group_value(first, 16) == byte_group_value(second, 16));
        assert(byte_group_value(first, 24) == byte_group_value(second, 24));
        lemma_byte_group_injective(first, second, 0);
        lemma_byte_group_injective(first, second, 8);
        lemma_byte_group_injective(first, second, 16);
        lemma_byte_group_injective(first, second, 24);
        assert(first =~= second);
    }

    pub proof fn lemma_values_total_prefix(values: Seq<U256>, index: int)
        requires
            0 <= index < values.len(),
        ensures
            values_total(values.subrange(0, index + 1))
                == values_total(values.subrange(0, index)) + values[index]@,
    {
        assert(values.subrange(0, index + 1).drop_last() =~= values.subrange(0, index));
    }

    pub proof fn lemma_values_total_monotone(values: Seq<U256>, index: int)
        requires
            0 <= index <= values.len(),
        ensures
            values_total(values.subrange(0, index)) <= values_total(values),
        decreases values.len() - index,
    {
        if index < values.len() {
            lemma_values_total_monotone(values, index + 1);
            lemma_values_total_prefix(values, index);
        } else {
            assert(values.subrange(0, index) =~= values);
        }
    }

    fn value_round_trip(value: U256) -> (result: U256)
        ensures
            result == value,
    {
        let result = from_be_bytes(value.to_be_bytes());
        proof {
            lemma_value_injective(result, value);
        }
        result
    }

    fn bytes_round_trip(bytes: [u8; 32]) -> (result: [u8; 32])
        ensures
            result == bytes,
    {
        let result = from_be_bytes(bytes).to_be_bytes();
        proof {
            lemma_bytes_value_injective(result, bytes);
        }
        result
    }
}

impl U256 {
    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(ensures Self::ZERO@ == 0))]
    pub const ZERO: Self = U256([0, 0, 0, 0]);

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(ensures Self::ONE@ == 1))]
    pub const ONE: Self = U256([0, 0, 0, 1]);

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(ensures Self::MAX@ == token_max()))]
    pub const MAX: Self = U256([u64::MAX, u64::MAX, u64::MAX, u64::MAX]);

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            result == (self@ == 0),
    ))]
    pub fn is_zero(self) -> bool {
        self.0[0] == 0 && self.0[1] == 0 && self.0[2] == 0 && self.0[3] == 0
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            result == (self@ < other@),
    ))]
    fn less_than(self, other: Self) -> bool {
        if self.0[0] != other.0[0] {
            return self.0[0] < other.0[0];
        }
        if self.0[1] != other.0[1] {
            return self.0[1] < other.0[1];
        }
        if self.0[2] != other.0[2] {
            return self.0[2] < other.0[2];
        }
        self.0[3] < other.0[3]
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            result == value_order(self@, other@),
    ))]
    fn compare(self, other: Self) -> Ordering {
        if self.less_than(other) {
            Ordering::Less
        } else if other.less_than(self) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            match result {
                Some(sum) => self@ + rhs@ <= token_max() && sum@ == self@ + rhs@,
                None => self@ + rhs@ > token_max(),
            },
    ))]
    pub fn checked_add(self, rhs: Self) -> Option<Self> {
        let lowest = self.0[3] as u128 + rhs.0[3] as u128;
        let third = self.0[2] as u128 + rhs.0[2] as u128 + lowest / LIMB_BASE;
        let second = self.0[1] as u128 + rhs.0[1] as u128 + third / LIMB_BASE;
        let highest = self.0[0] as u128 + rhs.0[0] as u128 + second / LIMB_BASE;
        if highest >= LIMB_BASE {
            return None;
        }
        Some(U256([
            highest as u64,
            (second % LIMB_BASE) as u64,
            (third % LIMB_BASE) as u64,
            (lowest % LIMB_BASE) as u64,
        ]))
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            match result {
                Some(difference) => rhs@ <= self@ && difference@ == self@ - rhs@,
                None => self@ < rhs@,
            },
    ))]
    pub fn checked_sub(self, rhs: Self) -> Option<Self> {
        let lowest = self.0[3] as u128 + LIMB_BASE - rhs.0[3] as u128;
        let lowest_borrow = 1 - lowest / LIMB_BASE;
        let third = self.0[2] as u128 + LIMB_BASE - rhs.0[2] as u128 - lowest_borrow;
        let third_borrow = 1 - third / LIMB_BASE;
        let second = self.0[1] as u128 + LIMB_BASE - rhs.0[1] as u128 - third_borrow;
        let second_borrow = 1 - second / LIMB_BASE;
        let highest = self.0[0] as u128 + LIMB_BASE - rhs.0[0] as u128 - second_borrow;
        if highest < LIMB_BASE {
            return None;
        }
        Some(U256([
            (highest % LIMB_BASE) as u64,
            (second % LIMB_BASE) as u64,
            (third % LIMB_BASE) as u64,
            (lowest % LIMB_BASE) as u64,
        ]))
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            result@ == if rhs@ <= self@ { (self@ - rhs@) as nat } else { 0 },
    ))]
    pub fn monus(self, rhs: Self) -> Self {
        match self.checked_sub(rhs) {
            Some(difference) => difference,
            None => U256::ZERO,
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            match result {
                Some(product) => self@ * (factor as nat) <= token_max()
                    && product@ == self@ * (factor as nat),
                None => self@ * (factor as nat) > token_max(),
            },
    ))]
    pub fn mul_u64(self, factor: u64) -> Option<Self> {
        let wide_factor = factor as u128;
        let highest_limb = self.0[0] as u128;
        let second_limb = self.0[1] as u128;
        let third_limb = self.0[2] as u128;
        let lowest_limb = self.0[3] as u128;
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(highest_limb * wide_factor <= 0xFFFF_FFFF_FFFF_FFFE_0000_0000_0000_0001)
                by (nonlinear_arith)
                requires
                    highest_limb < 0x1_0000_0000_0000_0000,
                    wide_factor < 0x1_0000_0000_0000_0000;
            assert(second_limb * wide_factor <= 0xFFFF_FFFF_FFFF_FFFE_0000_0000_0000_0001)
                by (nonlinear_arith)
                requires
                    second_limb < 0x1_0000_0000_0000_0000,
                    wide_factor < 0x1_0000_0000_0000_0000;
            assert(third_limb * wide_factor <= 0xFFFF_FFFF_FFFF_FFFE_0000_0000_0000_0001)
                by (nonlinear_arith)
                requires
                    third_limb < 0x1_0000_0000_0000_0000,
                    wide_factor < 0x1_0000_0000_0000_0000;
            assert(lowest_limb * wide_factor <= 0xFFFF_FFFF_FFFF_FFFE_0000_0000_0000_0001)
                by (nonlinear_arith)
                requires
                    lowest_limb < 0x1_0000_0000_0000_0000,
                    wide_factor < 0x1_0000_0000_0000_0000;
            assert(self@ * (factor as nat)
                == ((highest_limb * wide_factor * 0x1_0000_0000_0000_0000
                    + second_limb * wide_factor) * 0x1_0000_0000_0000_0000
                    + third_limb * wide_factor) * 0x1_0000_0000_0000_0000
                    + lowest_limb * wide_factor)
                by (nonlinear_arith)
                requires
                    self@ == ((highest_limb * 0x1_0000_0000_0000_0000 + second_limb)
                        * 0x1_0000_0000_0000_0000 + third_limb) * 0x1_0000_0000_0000_0000
                        + lowest_limb,
                    factor as int == wide_factor as int;
        }
        let lowest = lowest_limb * wide_factor;
        let third = third_limb * wide_factor + lowest / LIMB_BASE;
        let second = second_limb * wide_factor + third / LIMB_BASE;
        let highest = highest_limb * wide_factor + second / LIMB_BASE;
        if highest >= LIMB_BASE {
            return None;
        }
        Some(U256([
            highest as u64,
            (second % LIMB_BASE) as u64,
            (third % LIMB_BASE) as u64,
            (lowest % LIMB_BASE) as u64,
        ]))
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            result.1 < divisor@,
            result.0@ * (divisor@ as nat) + result.1 as nat == self@,
    ))]
    pub fn div_rem_u64(self, divisor: NonZeroU64) -> (Self, u64) {
        let wide_divisor = divisor.get() as u128;
        #[cfg(verus_keep_ghost)]
        proof! {
            vstd::std_specs::nonzero::axiom_nonzero_is_not_zero(divisor);
        }
        let highest = self.0[0] as u128;
        let highest_quotient = highest / wide_divisor;
        let highest_remainder = highest % wide_divisor;
        #[cfg(verus_keep_ghost)]
        proof! {
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(highest as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_mod_pos_bound(highest as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_multiply_divide_lt(
                highest as int,
                wide_divisor as int,
                0x1_0000_0000_0000_0000,
            );
        }
        let second = highest_remainder * LIMB_BASE + self.0[1] as u128;
        let second_quotient = second / wide_divisor;
        let second_remainder = second % wide_divisor;
        #[cfg(verus_keep_ghost)]
        proof! {
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(second as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_mod_pos_bound(second as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_multiply_divide_lt(
                second as int,
                wide_divisor as int,
                0x1_0000_0000_0000_0000,
            );
        }
        let third = second_remainder * LIMB_BASE + self.0[2] as u128;
        let third_quotient = third / wide_divisor;
        let third_remainder = third % wide_divisor;
        #[cfg(verus_keep_ghost)]
        proof! {
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(third as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_mod_pos_bound(third as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_multiply_divide_lt(
                third as int,
                wide_divisor as int,
                0x1_0000_0000_0000_0000,
            );
        }
        let lowest = third_remainder * LIMB_BASE + self.0[3] as u128;
        let lowest_quotient = lowest / wide_divisor;
        let lowest_remainder = lowest % wide_divisor;
        #[cfg(verus_keep_ghost)]
        proof! {
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(lowest as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_mod_pos_bound(lowest as int, wide_divisor as int);
            vstd::arithmetic::div_mod::lemma_multiply_divide_lt(
                lowest as int,
                wide_divisor as int,
                0x1_0000_0000_0000_0000,
            );
        }
        let quotient = U256([
            highest_quotient as u64,
            second_quotient as u64,
            third_quotient as u64,
            lowest_quotient as u64,
        ]);
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(quotient@ * (divisor@ as nat) + lowest_remainder as nat == self@)
                by (nonlinear_arith)
                requires
                    self@ == ((highest as int * 0x1_0000_0000_0000_0000 + self.0[1] as int)
                        * 0x1_0000_0000_0000_0000 + self.0[2] as int) * 0x1_0000_0000_0000_0000
                        + self.0[3] as int,
                    quotient@ == ((highest_quotient as int * 0x1_0000_0000_0000_0000
                        + second_quotient as int) * 0x1_0000_0000_0000_0000
                        + third_quotient as int) * 0x1_0000_0000_0000_0000
                        + lowest_quotient as int,
                    divisor@ as int == wide_divisor as int,
                    highest as int == wide_divisor * highest_quotient + highest_remainder,
                    second as int == highest_remainder * 0x1_0000_0000_0000_0000 + self.0[1] as int,
                    second as int == wide_divisor * second_quotient + second_remainder,
                    third as int == second_remainder * 0x1_0000_0000_0000_0000 + self.0[2] as int,
                    third as int == wide_divisor * third_quotient + third_remainder,
                    lowest as int == third_remainder * 0x1_0000_0000_0000_0000 + self.0[3] as int,
                    lowest as int == wide_divisor * lowest_quotient + lowest_remainder;
        }
        (quotient, lowest_remainder as u64)
    }

    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(result =>
        ensures
            bytes_value(result) == self@,
    ))]
    pub fn to_be_bytes(self) -> [u8; 32] {
        let highest = limb_to_be_bytes(self.0[0]);
        let second = limb_to_be_bytes(self.0[1]);
        let third = limb_to_be_bytes(self.0[2]);
        let lowest = limb_to_be_bytes(self.0[3]);
        [
            highest[0], highest[1], highest[2], highest[3], highest[4], highest[5], highest[6],
            highest[7], second[0], second[1], second[2], second[3], second[4], second[5],
            second[6], second[7], third[0], third[1], third[2], third[3], third[4], third[5],
            third[6], third[7], lowest[0], lowest[1], lowest[2], lowest[3], lowest[4], lowest[5],
            lowest[6], lowest[7],
        ]
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures
        result@ == value as nat,
))]
pub const fn from_u64(value: u64) -> U256 { U256([0, 0, 0, value]) }

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures
        result@ == value as nat,
))]
pub fn from_u128(value: u128) -> U256 {
    U256([0, 0, (value / LIMB_BASE) as u64, (value % LIMB_BASE) as u64])
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures
        result == (target@ <= values_total(values@)),
))]
pub fn sum_at_least(values: &[U256], target: U256) -> bool {
    let mut total = U256::ZERO;
    let mut index: usize = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= values@.len(),
            total@ == values_total(values@.subrange(0, index as int)),
        decreases values@.len() - index,
    ))]
    while index < values.len() {
        if !total.less_than(target) {
            #[cfg(verus_keep_ghost)]
            proof! {
                lemma_values_total_monotone(values@, index as int);
            }
            return true;
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            lemma_values_total_prefix(values@, index as int);
            lemma_values_total_monotone(values@, index as int + 1);
        }
        match total.checked_add(values[index]) {
            Some(next) => total = next,
            None => {
                #[cfg(verus_keep_ghost)]
                proof! {
                    lemma_value_within_token_max(target);
                }
                return true;
            }
        }
        index += 1;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(values@.subrange(0, index as int) =~= values@);
    }
    !total.less_than(target)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures
        result@ == bytes_value(bytes),
))]
pub fn from_be_bytes(bytes: [u8; 32]) -> U256 {
    U256([
        group_from_be_bytes(&bytes, 0),
        group_from_be_bytes(&bytes, 8),
        group_from_be_bytes(&bytes, 16),
        group_from_be_bytes(&bytes, 24),
    ])
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures
        limb_bytes_value(result) == limb as nat,
))]
fn limb_to_be_bytes(limb: u64) -> [u8; 8] {
    let byte7 = limb % BYTE_BASE;
    let rest7 = limb / BYTE_BASE;
    let byte6 = rest7 % BYTE_BASE;
    let rest6 = rest7 / BYTE_BASE;
    let byte5 = rest6 % BYTE_BASE;
    let rest5 = rest6 / BYTE_BASE;
    let byte4 = rest5 % BYTE_BASE;
    let rest4 = rest5 / BYTE_BASE;
    let byte3 = rest4 % BYTE_BASE;
    let rest3 = rest4 / BYTE_BASE;
    let byte2 = rest3 % BYTE_BASE;
    let rest2 = rest3 / BYTE_BASE;
    let byte1 = rest2 % BYTE_BASE;
    let byte0 = rest2 / BYTE_BASE;
    [
        byte0 as u8,
        byte1 as u8,
        byte2 as u8,
        byte3 as u8,
        byte4 as u8,
        byte5 as u8,
        byte6 as u8,
        byte7 as u8,
    ]
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    requires
        start <= 24,
    ensures
        result as nat == byte_group_value(*bytes, start as int),
))]
fn group_from_be_bytes(bytes: &[u8; 32], start: usize) -> u64 {
    let mut group = bytes[start] as u64;
    group = group * BYTE_BASE + bytes[start + 1] as u64;
    group = group * BYTE_BASE + bytes[start + 2] as u64;
    group = group * BYTE_BASE + bytes[start + 3] as u64;
    group = group * BYTE_BASE + bytes[start + 4] as u64;
    group = group * BYTE_BASE + bytes[start + 5] as u64;
    group = group * BYTE_BASE + bytes[start + 6] as u64;
    group * BYTE_BASE + bytes[start + 7] as u64
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl PartialOrd for U256 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl Ord for U256 {
    fn cmp(&self, other: &Self) -> Ordering { self.compare(*other) }
}
