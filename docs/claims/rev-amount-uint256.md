# Rev Amounts up to 2^256 - 1 Claim

```yaml
claim_id: CLAIM-REV-AMOUNT-256-001
status: pending
scope: rev-stacks
artifacts:
  - casper/src/rust/genesis/contracts/standard_deploys.rs
  - rholang/src/rust/interpreter/reduce.rs
refutation: not-reached
construction: pending
binding: property-tests-and-regression-tests
soak: not-applicable
```

## Status

Pending maintainer acceptance. Property tests and regression tests give binding-tier evidence. No TLA+ model or Rocq theorem covers this claim.

## Claim

Pull request #1379 (issue #1355) changes the Rev amount type from `u64` to `RevAmount`, an unsigned 256-bit integer. For the two `cbc=mandatory` files, the claim has two parts.

### Genesis literals (`standard_deploys.rs`)

`rev_stacks_generator` and `rev_bonds_generator` write each amount with `amount_literal`. For each amount from 0 to 2^256 - 1, the literal compiles to the canonical amount `Par`: an `Int` up to `i64::MAX`, and a `BigInt` above it. The genesis contract reads the same amount back.

A bond stake that `RevAmount` cannot hold is written as a `BigInt` literal of the stake. The genesis contract refuses it.

`pos_v6_generator` writes each initial bond of the protocol 7 PoS contract (`PoSV6.rhox`) as a `BigInt` literal. The contract holds every bond as a `BigInt`, so a stake above `i64::MAX` reaches the contract exactly, and the block close can add, compare, and subtract the bonds.

### Stack payment (`reduce.rs`)

A stack payment counts one unit for each cost signature of a payee and adds the units of all payees in `RevAmount`:

- The unit count of a payee is the number of its signatures. `saturating_add` cannot saturate, because the count is at most the number of stacks.
- The total is the exact sum of the units. If the exact sum is larger than 2^256 - 1, the payment is refused before it writes a cell.
- For each payee list, the total and the units are the same as with the `u64` arithmetic before the change.

## Formal statement

```text
for each a in [0, 2^256 - 1]:
  compile(amount_literal(a)) = amount_par(a)
  amount_arg(amount_par(a)) = a
  stored_amount(amount_par(a)) = a

for each list xs of amounts:
  checked_sum(xs) = Some(sum(xs))   if sum(xs) <= 2^256 - 1
  checked_sum(xs) = None            otherwise
for each a, b:
  saturating_add(a, b) = min(a + b, 2^256 - 1)
```

## Evidence

- `rholang/src/rust/interpreter/accounting/rev_stack/tests.rs`:
  - `every_boundary_amount_literal_compiles_to_the_same_canonical_amount`: 0, 2^256 - 1, and 2^k - 1, 2^k, 2^k + 1 for k in 1, 32, 63, 64, 127, 128, 160, 192, 255.
  - `an_amount_literal_compiles_to_the_same_canonical_amount`: property test over random 256-bit, random 64-bit, and boundary amounts.
  - `checked_sum_is_the_exact_sum_or_refuses_an_overflow` and `saturating_add_is_the_exact_sum_capped_at_the_largest_amount`: property tests against `BigUint` arithmetic.
- `casper/tests/genesis/v6_genesis_wallets_spec.rs`: the genesis generators write wallets and bonds above `i64::MAX` at 18 decimals, and a supply above 2^256 - 1 is refused.
- `casper/tests/v6/pos_bond_admin_spec.rs`: a PoS bond of `2^65+7` settles, withdraws, and returns to the wallet exactly. A PoS bond of 1000 on a native bond above `2^65` settles and releases the rest. A genesis stake of `2^65+3` reaches PoS, and the next block closes succeed.
- `rholang/tests/rev_genesis_spec.rs`: genesis reaches a supply of exactly 2^256 - 1 and refuses an overflowing supply before it writes.
- `rholang/tests/signed_region_spec.rs`: `each_stack_cell_moves_one_unit_from_the_writer_to_the_wallet_at_its_signature` and `a_stack_the_writer_cannot_pay_moves_nothing` pay token stacks through `reduce.rs`.

The work log [task-rev-amount-cbc-evidence-2026-12-15.md](../work-logs/task-rev-amount-cbc-evidence-2026-12-15.md) records the commands, the results, and the mutation checks. The work log [task-rev-amount-pos-bigint-2026-12-17.md](../work-logs/task-rev-amount-pos-bigint-2026-12-17.md) records the evidence for the PoS bonds.

## Tier applicability

The domain of each property is finite (amounts below 2^256), but the property tests sample it and do not cover it. So the claim does not qualify as bounded by design without maintainer review, and `construction` stays `pending`.

## Gate rule

A literal that compiles to another amount, a PoS bond that differs from its genesis stake, a total that differs from the exact sum, or a payment that writes a cell after an overflow refutes this claim and blocks completion.
