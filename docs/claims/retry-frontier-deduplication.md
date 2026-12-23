# Retry frontier deduplication

## Claim

In the retry frontier regressions, the proposer checks each valid latest-message hash at most once per parent, in order of first occurrence. It stops at the first uncovered target and checks the next parent independently. A missing block still raises an error when the check reaches it.

## Scope

The [block creator](../../casper/src/rust/blocks/proposer/block_creator.rs) filters invalid targets before deduplication. Validators can share a latest-message hash, but the block retains their individual justifications. Distinct targets still use separate ancestry checks.

The [verification report](../cbc-evidence/retry-frontier-deduplication.md) covers the Rust regression cases.
