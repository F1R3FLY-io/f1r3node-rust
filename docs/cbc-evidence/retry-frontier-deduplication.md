# Retry frontier verification

At `1db794e56`, six Rust regressions in [block_creator.rs](../../casper/src/rust/blocks/proposer/block_creator.rs) check the [claim](../claims/retry-frontier-deduplication.md).

- With repeated genesis and recent hashes, the first parent misses the recent target. The second parent covers both. Each parent receives exactly two ancestry checks in the same order. The invalid target receives none.
- With 100 distinct targets, the check visits all 100 in input order.
- An uncovered target stops the check before a later missing target. When reached, the missing target produces `MissingBlock` with its original hash, including in the in-memory DAG test.
- Deploy preparation defers a retry across sibling parents and admits it with a covering parent, a self-reference or an expired deferral lease.

```text
cargo test --locked -p casper --lib rust::blocks::proposer::block_creator::tests::retry_frontier_
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 885 filtered out; finished in 0.01s
```
