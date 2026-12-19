# Protocol 7 state reads: merged-source verification

This report checks the [protocol 7 state-read claim](../claims/protocol-7-state-read.md) against the staged merge of `e06e81fa` and `0c9f0d29` on 2026-12-15. The merged [Block API](../../casper/src/rust/api/block_api.rs) has SHA-256 `a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f`.

## Refutation and construction

| Check | Result |
| --- | --- |
| TLC 2.19, `Protocol7.cfg` | Exit 0; 144 distinct states; no invariant violation |
| TLC, `Protocol7_log_filter_unsafe.cfg` | Exit 12; expected `StateReadExact` violation |
| TLC, `Protocol7_pre_field_unsafe.cfg` | Exit 12; expected `StateReadExact` violation |
| Rocq 9.1.1, `coqc -Q theories Protocol7 theories/MainTheorem.v` | Exit 0 |
| `coqchk -Q theories Protocol7 Protocol7.MainTheorem` | Exit 0; module checked |
| `Print Assumptions v7_reads_attested_root` and `Print Assumptions v1_log_filter` | Both closed under the global context |

The TLC results cover the configured finite instance. The Rocq theorems cover the root-selection decision under their stated assumptions. The [formal package](../../formal/rocq/protocol7/README.md) names the trusted block-validation and runtime-lookup inputs.

## Rust binding

All checks used `just test cargo test --locked --offline --release -p casper` and exited 0.

| Test filter | Passed | Failed |
| --- | ---: | ---: |
| `--lib rust::v6::validity::tests` | 16 | 0 |
| `--lib pre_state_hash_of_a_v6_block_is_its_post_state_hash` | 1 | 0 |
| `--lib a_protocol_7_block_reads_state_for_any_name_and_a_protocol_1_block_needs_its_log` | 1 | 0 |
| `--test mod api::listening_name_api_test` | 3 | 0 |
| `--test mod protocol_7_exposes_attested_data_continuations_and_a_completed_verdict` | 1 | 0 |
| `--test mod protocol_7_exploratory_api_preserves_stored_origins_and_state` | 1 | 0 |

The validity checks require an empty protocol 7 pre-state field and a post-state root equal to the attested root. `reads_state_at` reads any name for a block with the protocol 7 body extension, including an empty deploy log, while protocol 1 keeps its log filter. `get_data_with_block_info` selects `proto_util::pre_state_hash` or `post_state_hash`; `get_continuations_with_block_info` selects the post-state root. For protocol 7, `proto_util::pre_state_hash` also selects the post-state root. The public API tests read data and continuations from a produced protocol 7 block and exercise protocol 1 controls. The merged exploratory path passes the selected block's version to the runtime.

This binding checks the named state-read decision. It does not claim that the formal model proves the whole execution or storage system.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/api/block_api.rs` | `a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f` |
| `casper/src/rust/util/proto_util.rs` | `a46e3539f1a4e6c543fa47e448328fd99ba7699e8e7fbade034ab8070be69ed5` |
| `casper/src/rust/v6/validity.rs` | `a5468b1a4bfe0de218e982c78c81d6a58ee9a6729dc44bc48418abe524690f3a` |
| `casper/tests/api/listening_name_api_test.rs` | `26d73cbbb7b0646f6035b87c8090ed8ca179fccf4d8ea5ff0ea8ec852b5e7` |
| `casper/tests/multi_node/v6_order_then_execute.rs` | `7019c105a707ad8bbb776d0889efae1455b0e417db1db4b1b089344abcc3e5d6` |
| `formal/rocq/protocol7/theories/MainTheorem.v` | `3b0061da698bae0c85fc06d41aa749ef4a0f129e88855d99ebb43163a8ad6e95` |
| `formal/tlaplus/protocol7/Protocol7.tla` | `fe7c718d6efc4202abeeb403294d842e38c260d7639f4e70fa6df9b6fcd24afa` |
| `formal/tlaplus/protocol7/Protocol7.cfg` | `c29a488dbf5e10bc5a9fb0d79970cc256d4634cfd8221e0d13f4e868053cf56f` |
| `formal/tlaplus/protocol7/Protocol7_log_filter_unsafe.cfg` | `257395780069c6ed5f4f1e1bcfe82350724585f55b72fe7a1d4686414c7054a8` |
| `formal/tlaplus/protocol7/Protocol7_pre_field_unsafe.cfg` | `822f27c94180b80ac5173c6f8770670cfe5358d79371d8403ee805f8bd74404c` |

This report adds current-source evidence to the [earlier protocol 7 report](protocol-7-pr-1376.md).
