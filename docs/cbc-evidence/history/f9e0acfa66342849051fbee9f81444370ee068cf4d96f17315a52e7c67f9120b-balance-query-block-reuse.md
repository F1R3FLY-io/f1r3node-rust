# Balance-query block reuse: verification report

The [claim](../claims/balance-query-block-reuse.md) covers the balance-query preparation change at commit `b645e8c012333f514a93a76b65f0a0b8e168a2f6`.

## Review basis

The [review of PR 1345](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1345#pullrequestreview-6301133984) identifies the four regression tests as suitable evidence and requests a discharged record. `git check-attr cbc cbc-acceptance -- casper/src/rust/api/block_api.rs` reports `mandatory` and `unspecified`. This record uses the rust-regression adapter. It does not claim formal-model or kernel-proof results.

## Completed verification

The completed release regression run used the repository test lock and two test threads. Result: 4 passed, 0 failed, 1297 filtered out; 3.46 seconds.

Reproduce the regression run with:

```bash
CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_LTO=false CARGO_INCREMENTAL=0 bash scripts/ci/run-tests.sh cargo test --offline --locked --release -p casper --test mod api::state_query_reads_spec -j 2 -- --test-threads=2
```

| Regression | Assertion |
| --- | --- |
| `state_query_reads_the_verified_body_once` | Latest and explicit targets each read the body store once and return the expected value, target hash, and height. |
| `state_query_preserves_target_errors_and_busy_precedence` | Malformed, missing, unavailable and pruned bodies retain their classifications. Valid targets and resolvable prefixes return busy when capacity is exhausted. Prefixes return not-found after capacity is released. |
| `state_query_still_verifies_deploy_signatures` | A stored block with an invalid deploy signature is rejected. |
| `state_query_keeps_validator_read_restriction` | A validator in normal mode cannot execute the query. |

## Source correspondence and limits

- `get_block_message` extracts the existing lookup and DAG-membership classification. `KeyValueBlockStore::get` still calls `BlockMessage::from_proto`; deploy-signature verification is not bypassed.
- `query_state` passes the verified body into `run_exploratory`, selects its post-state and retains `pre_check_state_retention`.
- The extracted executor keeps the existing permit, execution budget, runtime call, permit ownership in the spawned task, timeout handling, and pruning-race translation. These are source-review findings. The four tests do not independently exercise every timeout or pruning interleaving.
- The body-read counter is gated by the existing `test-internals` feature. Builds without that feature contain no counter increment.
- The ledger writer archives the historical reconciliation record. That claim remains pending in history and is not discharged by this claim.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/api/block_api.rs` | `5bb38487b023c7b262a06631a0bdd5d01a039d537dc6479e64d19842a6e4017f` |
| `node/src/rust/api/web_api.rs` | `ebfa1e11d2f8a93b143526a407a6bead1d53819946a84e415aade0ffbc873595` |
| `block-storage/src/rust/key_value_block_store.rs` | `4d1b498c7033d66692750e7ca9435a6206fbe7322f8311da975661bc48fdee5f` |
| `casper/tests/api/state_query_reads_spec.rs` | `539dc1129b44632aa7cedf5d0ef2197a6a96444d8af6c633d5be7824a32bc389` |

