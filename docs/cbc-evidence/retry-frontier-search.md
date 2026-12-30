# Retry frontier search verification

The [block creator tests](../../casper/src/rust/blocks/proposer/block_creator.rs)
check the [search claim](../claims/retry-frontier-search.md). The ledger
records the worktree base `0eab6593a`. The tested candidate has the following
SHA-256 digest for `block_creator.rs`.

```text
326201daf5e3dccb020ba7f8e723db253e5d7fb0c0e987891ecdc64136e17d1d
```

The formatting check, Clippy and the focused tests passed with the pinned Rust
toolchain.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
bash scripts/ci/run-tests.sh cargo test --release --locked -p casper --lib retry_frontier_
```

```text
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 938 filtered out; finished in 0.02s
```

## Work on shared history

`compare_retry_frontier` uses the same in-memory DAG and input order for
both runs. It compares the full result with
[`is_dag_ancestor_metered`](../../block-storage/src/rust/dag/block_dag_key_value_storage.rs).
The reference meter counts parent metadata lookups. The candidate counts
calls to `parents_unsafe`. Both counts exclude sender and height lookups.

Blocks 0 through 96 form a chain. Five siblings, 97 through 101, name block
96 as their parent. An optional last parent, 102, merges 97 and 98.
Fifteen validators cite genesis before the authors cite their own blocks.

| Message order | Selected parents | Covers all | Reference reads | Candidate reads |
| --- | --- | --- | ---: | ---: |
| 8, 32, 97, 98 | Five siblings | No | 770 | 97 |
| 32, 8, 97, 98 | Five siblings | No | 770 | 97 |
| 8, 32, 97, 98 | Siblings then 102 | Yes | 930 | 104 |
| 32, 8, 97, 98 | Siblings then 102 | Yes | 930 | 104 |
| 97, 98, 8, 32 | Five siblings | No | 0 | 0 |
| 97, 98, 8, 32 | Siblings then 102 | Yes | 160 | 92 |

For the first row the initial walk still reads 89 parent lists to reach
block 8. Four more parents each require two reads. The cost of the first
walk can still grow with the full history. These counts measure work on
this fixture. They do not predict elapsed time on a running network.

## Branches of unequal length

Five tips extend block 97 by 16, 17, 18, 19 and 20 blocks. In the shared
history, block 33 lists blocks 98 and 32 in that order. Both sit at height
32 and point to block 31. The targets start with blocks 8 and 32 in either
order, followed by the tips from highest to lowest.

When the walk seeks block 32 first, it prunes block 98 before reaching
32. When it seeks block 8 first, the visit to 98 means that 32 sets no
new minimum height. Both cases require a separate check for the other
target. By the time the tips reach block 97, each walk has discovered more
than 16 blocks. They still reach the same ordered queue at height 96.

| Message order | Reference reads | First 16 discoveries only | With height samples |
| --- | ---: | ---: | ---: |
| 8 then 32 | 956 | 956 | 344 |
| 32 then 8 | 956 | 956 | 344 |

The first tip needs 187 reads for the old targets. The next four tips
need 156 in total to reach the saved queues. One more read rules out
coverage of the second highest tip by the highest tip. No parent covers
the entire frontier.

A separate chain of 200 links has a checkpoint opportunity at every block.
The walk retains 32 queues and reads all 200 parent lists to reach the
target. Reuse depends on a matching queue. A wide frontier or a late
convergence can still require a full walk.

## Error order and packaging

- On a truncated DAG the first target can prune a branch that the next
  target needs. The next search restarts and reports the missing hash.
  Reversing two pending branches changes whether the search reaches that
  error before its target. The tests compare the error and accessor.
- A full answer cache and a queue of nine hashes still allow the first
  parent lookup error to propagate. A target waiting later in that queue
  cannot establish coverage.
- The [deduplication regressions](retry-frontier-deduplication.md) check
  invalid targets, repeated hashes, author mismatches, missing metadata
  and early exit. A parent covers itself. A merge reaches its second parent.
- With settled rejections at heights 58 and 59, sibling parents admit only
  the older retry at height 62. A covering parent admits both. The
  [lease](../casper/GLOSSARY.md#retry-frontier-lease) test also checks an
  unknown rejection height alongside ages three and four.
