# Rejected ancestry verification

## Ordered results

The [merger tests](../../casper/src/rust/merging/dag_merger.rs) check the
[claim](../claims/rejected-ancestry.md) by comparing the probe and its fallback
with a loop over
[`is_dag_ancestor`](../../block-storage/src/rust/dag/block_dag_key_value_storage.rs).
Both paths use the same target set and iteration order.

The probe stops expanding a block at or below the lowest target height.
With strictly decreasing parent heights, no target can occur below that block.
Only a completed negative walk adds entries to `clear`. A possible match,
a failed read or an exhausted budget leaves the ordered search responsible
for the result. It resumes after any first target already ruled out.

| Test | Check |
| --- | --- |
| `rejected_ancestry_matches_pairwise_across_rounds_and_parent_orders` | Compare all eight candidates for each rejection set and both parent orders. |
| `rejected_ancestry_preserves_the_first_error_or_match` | Vary the position of missing parents relative to the match. Compare the first error or result and check that partial walks add no cache entries. |
| `lineage_expansion_exempts_pinned_chains_and_the_rejected_source_itself` | Keep pinned chains and skip self-matches. |

## Shallow matches

`rejected_ancestry_keeps_shallow_matches_cheap_after_a_miss` initializes the
minimum height with an unrelated miss. The first target is two edges away.
The other target is at height 1. The unrelated parent starts a chain down to
height 1. The fixture leaves the height map cold and counts
[`BlockMetadataStore::get`](../../block-storage/src/rust/dag/block_metadata_store.rs)
calls for the next candidate, including the fallback.

On `78c545b9062fd312fbe09b0946f880379b52c47d` with only the test and
counter added, the first case failed at depth 99. The depth-first probe
and fallback made 208 reads. The ordered search made 7.

The breadth-first probe queues both parents ahead of any grandparent.
It stops at the edge to the first target. A temporary print of the test
counters gave these results.

| First parent | Unrelated branch depths | Ordered reads | Probe and fallback reads |
| --- | --- | ---: | ---: |
| Short path | 4, 32, 99 | 7 | 11 |
| Unrelated branch | 4, 32, 99 | 8 | 14 |

The test limits the ordered search to eight reads and the probe overhead
to six. These limits apply to the two-parent fixture.

## Probe budget

The [work bound](../Glossary.md#work-bound) is 4,096 units per call to
`reject_stale_diff_descendants`. The probe charges one unit per target
height, walk start and parent edge. It charges the entire parent list before
it enqueues any parent, including the cost of duplicate edges. Each queue
entry requires a charged start or edge. Each pop requests at most one height
and one parent list. The probe can therefore pop at most 4,096 entries
across all candidates in that call. The budget excludes the cost of loading
the parent list before the charge and the cost of the ordered search.

`rejected_ancestry_charges_the_whole_fanout_before_enqueueing` varies the
budget from 0 to 6. Only 6 units cover two targets, one start and three
copies of the same edge. Smaller budgets leave the cache empty.

## Reproduction

```sh
bash scripts/ci/run-tests.sh cargo test --release --locked -p casper --lib --test mod 'merging::'
```

With the diagnostic print removed, 61 unit tests and 36 integration tests
passed. The runner ignored three integration tests. The passing tests
include the [uncached replay of the surviving transfer](../../casper/tests/merging/rejected_sibling_chain_spec.rs).
