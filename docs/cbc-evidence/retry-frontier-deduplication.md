# Retry frontier verification

At `3615fcc89`, eight Rust regressions in [block_creator.rs](../../casper/src/rust/blocks/proposer/block_creator.rs) check the [claim](../claims/retry-frontier-deduplication.md).

- The DAG holds genesis and blocks 100 and 101, but lacks block 99. Before the change, following a genesis placeholder from block 101 raised `MissingBlock` for block 99. The proposer now skips that placeholder. A target absent from the DAG still raises `MissingBlock` with its own hash.
- When a different validator cites a block before its author does, the author’s reference still triggers an ancestry check for each parent. Invalid targets require no sender lookup.
- With repeated eligible hashes, the first parent misses the recent target and the second covers both. Each parent receives two ancestry checks in the same order. With 100 distinct targets, the check visits all 100 in input order.
- An uncovered target stops the check before looking up the next sender. A missing target reached after a covered target retains its original error and hash.
- Deploy preparation defers a retry across sibling parents and admits it with a covering parent, a self-reference or an expired deferral lease.

```text
cargo test --locked -p casper --lib rust::blocks::proposer::block_creator::tests::retry_frontier_
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 885 filtered out; finished in 0.01s
```
