# Rev Credit Combined Cell Claim

```yaml
claim_id: CLAIM-REV-CREDIT-COMBINED-001
status: pending
scope: rev-stacks
artifacts:
  - casper/src/rust/genesis/contracts/standard_deploys.rs
refutation: not-reached
construction: pending
binding: regression-tests
soak: not-applicable
```

## Status

Pending maintainer acceptance. Regression tests give binding-tier evidence. No TLA+ model or Rocq theorem covers this claim.

## Claim

`rev_credits_generator` writes the native genesis deploy that installs the combined credit rules. Genesis runs this deploy before the first mint. On a shard with these rules, each credit leaves the wallet with one cell that holds the exact sum. On a shard without them, a credit adds a separate cell, and the recorded blocks replay to their recorded roots.

## Formal statement

```text
cells(w): the multiset of the amounts of the cells of wallet w
{a}: the multiset with one occurrence of a
M + N: the multiset sum, which adds the multiplicities of each amount
for each amount a > 0 and each wallet w with sum(cells(w)) + a <= 2^256 - 1:
  Combined: cells(deposit(w, a)) = {sum(cells(w)) + a}
  Separate: cells(deposit(w, a)) = cells(w) + {a}
```

The claim does not specify an order of the cells. The hot store puts a new cell first, and the serializer sorts the encoded cells.

## Evidence

The [decision record](../rev-stacks/decisions/issue-1419.md) lists the tests. The [work log](../work-logs/task-1419-combined-credits-2026-12-21.md) records the commands and the mutation checks.

## Gate rule

A genesis that mints before it installs the rules, a wallet with more than one cell under the combined rules, a balance that differs from the sum of the credits, or a changed root of a block without the rules refutes this claim and blocks completion.
