# Balance-query block reuse: merged-source verification

The [claim](../claims/balance-query-block-reuse.md) applies to the staged merge of `e06e81fa` and `0c9f0d29`. This report checks the merged source with SHA-256 `a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f` on 2026-12-15. The claim uses the Rust regression binding; this report makes no formal-model claim.

## Release regressions

Each command used the repository test lock through `just test` and finished with exit 0.

| Command suffix after `just test cargo test --locked --offline --release -p casper` | Passed | Failed |
| --- | ---: | ---: |
| `--test mod api::state_query_reads_spec` | 4 | 0 |
| `--test mod api::exploratory_deploy_api_test` | 6 | 0 |
| `--test mod api::block_query_response_api_test` | 6 | 0 |
| `--test mod protocol_7_exploratory_api_preserves_stored_origins_and_state` | 1 | 0 |

The state-query tests cover one verified body read for latest and explicit targets, hash-prefix resolution, target-error precedence over a busy permit, invalid deploy signatures, and the validator restriction. The added protocol 7 test calls the public exploratory API at an attesting block. It checks the stored contract's result and checks that a query write did not persist.

## Source correspondence

- [Block API](../../casper/src/rust/api/block_api.rs) resolves the target before acquiring exploratory capacity. `get_block_message` reads the body once, retains DAG membership and body-availability classification, and returns the verified block to `run_exploratory`.
- `run_exploratory` retains the retention pre-check, state-root selection, permit ownership, timeout, and pruning-race translation. It passes the selected block's protocol version to `play_exploratory_deploy_for_protocol`. This is the semantic amendment that keeps protocol 7 stored origins during an [execution attempt](../Glossary.md#execution-attempt).
- [Block storage](../../block-storage/src/rust/key_value_block_store.rs) decodes the stored body and checks deploy signatures. [Web API](../../node/src/rust/api/web_api.rs) passes each optional target to the shared exploratory entry point and returns the selected block's full hash and height. The [gRPC exploratory handler](../../node/src/rust/api/deploy_grpc_service_v1.rs) also uses that entry point.

The body-read counter tests the shared Block API entry point. The source review establishes how the HTTP and gRPC callers reach it. The regressions do not independently exercise every pruning interleaving or timeout.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/api/block_api.rs` | `a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f` |
| `node/src/rust/api/web_api.rs` | `47b4be01ae3dcc8e417ba0b2f9ec94f5e6247e524ab9303f5040d7147e8afbcf` |
| `node/src/rust/api/deploy_grpc_service_v1.rs` | `3628900ef5260da63cef4534a0bc5a47d5e632492312f4c680a01fcda129cb21` |
| `block-storage/src/rust/key_value_block_store.rs` | `4d1b498c7033d66692750e7ca9435a6206fbe7322f8311da975661bc48fdee5f` |
| `casper/tests/api/state_query_reads_spec.rs` | `db5b051266921b4f982896a7abf129e495393d9754b841f05f4626a26647d5ed` |
| `casper/tests/multi_node/v6_order_then_execute.rs` | `7019c105a707ad8bbb776d0889efae1455b0e417db1db4b1b089344abcc3e5d6` |

This report adds current-source evidence to the [earlier balance-query report](balance-query-block-reuse.md). It does not change the separate deploy-reconciliation waiver.
