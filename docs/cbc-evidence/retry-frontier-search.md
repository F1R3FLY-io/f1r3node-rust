# Retry frontier search verification

The [block creator tests](../../casper/src/rust/blocks/proposer/block_creator.rs)
check the [search claim](../claims/retry-frontier-search.md). The ledger
records the worktree base `937a66289`. The tested candidate has the following
SHA-256 digest for `block_creator.rs`.

```text
2a008dabad79c76cd262ee7dc0f1e2e12078d8281efea18bf7fbab10f9bd9ab7
```

The formatting check, Clippy and the focused tests passed with the pinned Rust
toolchain.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked -p casper --lib retry_frontier_
```

```text
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 938 filtered out; finished in 0.10s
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
