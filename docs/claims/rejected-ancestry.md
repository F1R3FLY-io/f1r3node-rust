# Rejected ancestry in a merge

## Claim

In the Rust fixtures, the rejection probe preserves the ordered strict-ancestry result or first error. A shallow match after a miss adds at most six metadata reads for either parent order at depths 4, 32 and 99. Duplicate parent edges count against the probe budget before queue growth.

## Scope

The [merger](../../casper/src/rust/merging/dag_merger.rs) checks strict ancestry
against a fixed set of rejected blocks. The reference checks each target in
iteration order and skips the candidate itself. Each call to
`reject_stale_diff_descendants` starts with a fresh cache and budget.

The [Rust fixtures](../cbc-evidence/rejected-ancestry.md) cover stable metadata,
missing parents and the [work bound](../Glossary.md#work-bound) for the probe.
The [claim](../Glossary.md#claim) excludes transient storage failures, elapsed
time and the cost of the ordered fallback.

The [ledger record](../casper/cbc-evidence/casper-src-rust-merging-dag-merger-rs.md#claim-pr1515-rejected-ancestry)
for `PR1515-REJECTED-ANCESTRY` limits the [discharge](../Glossary.md#discharge)
to the listed Rust cases.
