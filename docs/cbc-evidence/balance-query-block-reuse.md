# Balance-query block reuse: verification report

The [claim](../claims/balance-query-block-reuse.md) covers the shared exploratory target-resolution path used by balance queries and other HTTP/gRPC exploratory callers. The input hashes below identify the reviewed source and regression tests.

## Review basis

The [CbC review of PR 1345](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1345#pullrequestreview-6301133984) identifies the four regression tests as suitable evidence and requests a discharged record. The follow-up also unifies target resolution for the other exploratory callers. `git check-attr cbc cbc-acceptance -- casper/src/rust/api/block_api.rs` reports `mandatory` and `unspecified`. This record uses the rust-regression adapter. It does not claim formal-model or kernel-proof results.

## Completed verification

Release checks on 2026-12-14 used the repository test lock:

| Test module | Passed | Failed |
| --- | ---: | ---: |
| `api::state_query_reads_spec` | 4 | 0 |
| `api::exploratory_deploy_api_test` | 6 | 0 |
| `api::block_query_response_api_test` | 6 | 0 |

Reproduce the regression runs with:

```bash
bash scripts/ci/run-tests.sh cargo test --locked --offline --release -p casper --test mod api::state_query_reads_spec
bash scripts/ci/run-tests.sh cargo test --locked --offline --release -p casper --test mod api::exploratory_deploy_api_test
bash scripts/ci/run-tests.sh cargo test --locked --offline --release -p casper --test mod api::block_query_response_api_test
```

Release Clippy with `-D warnings` passed for the Casper/Node libraries and the Casper integration-test target. The node release build, binary version smoke check, formatting and `git diff --check` passed.

| Regression | Assertion |
| --- | --- |
| `state_query_reads_the_verified_body_once` | Latest and explicit targets each read the body store once and return the expected value, target hash, and height. |
| `state_query_preserves_target_errors_and_busy_precedence` | Malformed, missing, unavailable and pruned bodies retain their classifications. Valid targets and resolvable prefixes return busy when capacity is exhausted. A resolvable prefix executes after capacity is released. |
| `state_query_still_verifies_deploy_signatures` | A stored block with an invalid deploy signature is rejected. |
| `state_query_keeps_validator_read_restriction` | A validator in normal mode cannot execute the query, and target lookup does not take precedence over the read-only restriction. |

## Source correspondence and limits

- `get_block_message` reuses the existing lookup and DAG-membership classification. `KeyValueBlockStore::get` still calls `BlockMessage::from_proto`; deploy-signature verification is not bypassed.
- `exploratory_deploy` checks validator restrictions and resolves the target once through `resolve_exploratory_target`. It passes the verified body into `run_exploratory`, which retains the permit, retention pre-check and requested pre-state/post-state selection.
- Balance, registry, validators, validator, cost estimation and epoch rewards call this entry point without first resolving the body in the Web API. HTTP and gRPC exploratory handlers use the same entry point. This caller correspondence is established by source review; the body-read counter regression exercises the shared entry point, not every HTTP route separately.
- Block-hash syntax and body-availability errors are resolved before capacity acquisition. State-retention checks remain after the permit, so the claim does not assert that every state-related error precedes busy.
- The executor retains the execution budget, runtime call, permit ownership in the spawned task, timeout handling, and pruning-race translation. These are source-review findings. The targeted tests do not independently exercise every timeout, pruning interleaving, pre-state selection or deployer identity.
- Resolvable prefixes now execute through the common path. No cross-request block cache or state pin is introduced.
- Each Web API response reports the resolved block's full hash and height, so a prefix request answers with the hash the query ran against.
- The body-read counter is gated by the existing `test-internals` feature. Builds without that feature contain no counter increment.
- This claim does not discharge the historical deploy-reconciliation claim retained in the ledger history.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/api/block_api.rs` | `fc15efddb3aa53e13707d1d90c69834edbbeeedf256dbee09a1c003f841a33d3` |
| `node/src/rust/api/web_api.rs` | `7d698a8aca5a42dae6e4f862b50b91c40fd5039f321dfa1c90ab0ee5070dcde4` |
| `node/src/rust/api/deploy_grpc_service_v1.rs` | `86719c9ab81aca14bfb814e513a12648614134558623a9d8cd0fbafb4b1b1eed` |
| `block-storage/src/rust/key_value_block_store.rs` | `4d1b498c7033d66692750e7ca9435a6206fbe7322f8311da975661bc48fdee5f` |
| `casper/tests/api/state_query_reads_spec.rs` | `db5b051266921b4f982896a7abf129e495393d9754b841f05f4626a26647d5ed` |
