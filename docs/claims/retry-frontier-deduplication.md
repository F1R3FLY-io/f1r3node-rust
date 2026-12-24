# Retry frontier deduplication

## Claim

In the retry frontier regressions, the proposer skips invalid targets and locally held blocks whose sender differs from the validator in the justification. It checks ancestry once per distinct remaining hash per parent, in order of first eligible occurrence, until a target is uncovered or a check fails. A missing target still raises an error when reached.

## Scope

The [block creator](../../casper/src/rust/blocks/proposer/block_creator.rs) checks authorship before deduplication. A placeholder cannot hide the same hash cited by its author. Each parent starts with an empty set of checked hashes. The block retains every validator’s justification.

The [verification report](../cbc-evidence/retry-frontier-deduplication.md) covers the Rust regression cases.
