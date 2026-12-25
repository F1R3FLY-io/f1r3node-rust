# Failed deploy accounting verification

These Rust regressions provide binding evidence for the [claims](../claims/failed-deploy-merge-accounting.md).

- Both branch orders preserve the settled funding transfer and a vault balance of 10,000. Without settlement, the successful copy wins.
- Failed user execution retains the fee and rolls back user writes. Accounting effects do not finalize a failed deploy.
- Replay rejects inconsistent status, cost, and event boundaries. Source review confirms that validation precedes the cache lookup and the cache key includes the failed deploy.
- The parent state cache distinguishes the main parent and ignores secondary parent order.

```text
cargo test --locked -p casper --test mod merging::
test result: ok. 38 passed; 0 failed; 3 ignored; 0 measured; 1295 filtered out; finished in 78.88s
cargo test --locked -p casper --lib -- deploy_lifecycle::tests deploy_chain_index::tests
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 862 filtered out; finished in 3.13s
```
