#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): residual capacities and transfer
// amounts are dev's token amounts, U256 values in [0, 2^256 - 1].
#[cfg(verus_keep_ghost)]
use super::token_max;
use super::U256;

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): forward, reverse and amount were
// u64 values bounded by u64::MAX, which cannot hold dev's token amounts. The u64 version was:
// #[cfg_attr(verus_keep_ghost, verus_verify)]
// #[cfg_attr(verus_keep_ghost, verus_spec(result =>
//     ensures
//         match result {
//             Some((next_forward, next_reverse)) =>
//                 amount <= forward && reverse as int + amount as int <= u64::MAX as int
//                 && next_forward as int + amount as int == forward as int
//                 && next_reverse as int == reverse as int + amount as int
//                 && next_forward as int + next_reverse as int == forward as int + reverse as int,
//             None => amount > forward || reverse as int + amount as int > u64::MAX as int,
//         },
// ))]
// pub(super) fn checked_residual_transfer(
//     forward: u64,
//     reverse: u64,
//     amount: u64,
// ) -> Option<(u64, u64)> {
//     Some((forward.checked_sub(amount)?, reverse.checked_add(amount)?))
// }
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures
        match result {
            Some((next_forward, next_reverse)) =>
                amount@ <= forward@ && reverse@ + amount@ <= token_max()
                && next_forward@ + amount@ == forward@
                && next_reverse@ == reverse@ + amount@
                && next_forward@ + next_reverse@ == forward@ + reverse@,
            None => amount@ > forward@ || reverse@ + amount@ > token_max(),
        },
))]
pub(super) fn checked_residual_transfer(
    forward: U256,
    reverse: U256,
    amount: U256,
) -> Option<(U256, U256)> {
    Some((forward.checked_sub(amount)?, reverse.checked_add(amount)?))
}
