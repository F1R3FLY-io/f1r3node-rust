# Issue 1355 decisions: uint256 amounts in sealed cost accounting

Issue [#1355](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1355). Branch `issue-1355`, cut from `ca-canary` (fbf833ecf).

On a shard with 18 decimals, the old bound of `i64::MAX` atomic units let genesis allocate less than 9.23 whole tokens in total. This patch carries wallet balances, validator stakes, total issuance and native transfers in the range `0..=2^256-1`. It replaces decision 7 of [P2-02](P2-02.md).

| # | Decision | Alternatives | Reason | Reversible |
|---|----------|--------------|--------|------------|
| 1 | `RevAmount` is a 256-bit unsigned value type with checked and saturating arithmetic. `MAX_AMOUNT` is `2^256-1`. | `TokenAmount` (a range-checked `BigInt`). The `ruint` crate. | The type is `Copy`, so call sites keep their form. It adds no dependency. | Yes |
| 2 | A stored amount (wallet cell, genesis supply, legacy bonds, journal entry, reservation, funder share) is a Rholang `Int` when it is at most `i64::MAX`, else a `BigInt`. A reader refuses the other form of a value, so each value has one encoding. | Always `BigInt`. | An amount that the old bound admits keeps its old bytes, so its state root does not change. | Before a shard holds an amount above `i64::MAX` |
| 3 | A native process returns an amount in the same form as decision 2. It accepts an argument as an `Int` or a `BigInt`. | Always return a `BigInt`. | Contracts that compare a balance with an `Int` keep working. | Yes |
| 4 | Genesis writes an amount above `i64::MAX` as a Rholang `BigInt` literal (`<digits>n`) in the `mint` and `bonds` terms. Genesis, and `mint` and `bonds` again, refuse a wallet total, a bond total or a combined supply above `2^256-1` before they write a datum. | — | The issue's acceptance criteria. | Yes |
| 5 | Fees stay `u64`: phlo times price, the gate commitments, the settlement debits and credits, and the surface charges. The wallet that pays a fee holds a `RevAmount`. | Widen the fees. | Their protobuf fields are `u64`, and a fee that overflows `u64` is still refused as before. | Yes |
| 6 | A recorded native transfer keeps `amount` (field 4) for a value up to `u64::MAX`. A larger value sets `amount` to 0 and puts 32 big-endian bytes in the new field `wide_amount` (field 8). The decoder refuses both fields set, a wide value that fits in `u64`, and a wide value that is not 32 bytes. | Change field 4 to bytes. | A transfer up to `u64::MAX` encodes to the same bytes as before. | Before a block holds a wide transfer |
| 7 | Sums over many wallets (the conservation audit, the settlement check, the journal overdraft check, the observed mints of a kind) use `BigUint`. The index stores a mint total as minimal big-endian bytes and reads the old 16-byte values. | Saturate at `2^256-1`. | The sum of many valid balances can be larger than one amount, and a saturated sum could hide a broken conservation. | Yes |
| 8 | The protocol 7 PoS contract (`PoSV6.rhox`) holds every bond amount as a `BigInt`. Genesis writes the initial bonds as `BigInt` literals. `"bond"` accepts an `Int` or a `BigInt` and stores the `BigInt`. The pending-bond settlement converts the native bond balance with `toBigInt()` before it compares and subtracts. | Keep `Int` bonds and refuse a bond above `i64::MAX`. | Rholang refuses arithmetic that mixes `Int` and `BigInt`. With `Int` bonds, a native bond above `i64::MAX` stops the settlement in `closeBlock`, and a genesis stake above `i64::MAX` does not compile. | Before a shard holds a bond above `i64::MAX` |

## Compatibility boundary

- State: an amount up to `i64::MAX` has the same encoding as before (decision 2). Blocks and state that hold only such amounts replay to the same roots. The PoS contract of a new protocol 7 genesis holds `BigInt` bonds (decision 8), so a new genesis has a different root. A running shard keeps the PoS code that its genesis installed.
- Blocks: a fee field and a transfer up to `u64::MAX` have the same encoding as before (decisions 5 and 6).
- An amount above `i64::MAX` in state, or a transfer above `u64::MAX` in a block, needs this release on every validator. Start a shard that uses such amounts from a new genesis with this release.

## Tests

- `rholang/tests/rev_genesis_spec.rs`: 5 tokens in a wallet and 5 tokens in a bond at 18 decimals; a wallet above `u64::MAX` and a bond above `i64::MAX`; a supply of exactly `2^256-1`, then one more unit refused; wallet-only, bond-only and combined overflow refused with no partial state; negative, zero and too-wide amounts refused.
- `casper/tests/genesis/v6_genesis_wallets_spec.rs`: a protocol 7 genesis at 18 decimals reads back exact wallet, bond and supply values, replays to the same post-state root and builds again to the same root. Genesis refuses wallet, bond and combined overflow.
- `rev_stack::tests`, `funders::tests`, `conservation::tests`, `settle::proto_tests`: cell round trips up to `2^256-1`, pro-rata draws above `u64::MAX`, mint totals above `2^256-1`, and the canonical wide transfer amount.
- `casper/tests/v6/gated_executor_spec.rs`: a deploy moves `2^65` from a wallet funded above `2^70` and pays its fees. The block holds one canonical wide transfer amount. The audit shows a supply above `u64::MAX` that is conserved. A new executor replays the block to the same post-state root.
- `casper/tests/v6/pos_bond_admin_spec.rs`: a PoS bond of `2^65+7` settles, withdraws and returns to the wallet exactly. A PoS bond of 1000 on a native bond above `2^65` settles and releases the rest. A genesis stake of `2^65+3` reaches PoS and the next closes succeed.
