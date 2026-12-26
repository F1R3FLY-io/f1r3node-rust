# Protocol 7 verification for PR #1376

PR #1376 removes the pre-state hash from a protocol 7 block.
The production code is from revision `b7e257b5dfc740dc77c6b19e27d90f09bec75db6`.
The formal models, the claim, and the documents include the working-tree changes listed in the source inventory.

| Claim | Scope |
| --- | --- |
| [Protocol 7 state reads](../claims/protocol-7-state-read.md) | Data and continuation reads at the validated attested root, with an empty pre-state field |

This record adds to the [record for PR #1118](protocol-7-pr-1118.md). It does not replace the evidence for the verdict and adoption claims.

## Change to the claim inputs

Before PR #1376, validation required that the pre-state hash and the post-state hash both equal the attested root.
The proof and the model used that equality.
After PR #1376, validation requires an empty pre-state hash and a post-state hash that equals the attested root.
The read at the attested root now depends on one more step: `proto_util::pre_state_hash` selects the post-state hash for a block with the v6 body extension.

The model and the theorem now contain that step.
`v7_reads_attested_root` assumes only that the post-state root equals the attested root, and it holds for any pre-state value.

## Verification

- TLC 2.19 found 144 distinct states in the clean Protocol 7 model, with exit 0. The five negative controls violated the configured invariants with exit 12. The new control `Protocol7_pre_field_unsafe.cfg` reads the pre-state field of a protocol 7 block and violates `StateReadExact`.
- Rocq 9.1.1 compiled `Protocol7.MainTheorem`. `Print Assumptions` reported `v7_reads_attested_root` and `v1_log_filter` closed under the global context. The kernel check of the module passed.
- The 317 tests of the `casper` crate whose name contains `v6` passed. They include the structural check tests `a_pre_state_hash_is_refused` and `the_post_state_hash_must_be_the_attested_root`.
- The unit test `pre_state_hash_of_a_v6_block_is_its_post_state_hash` passed.
- Ten integration tests passed: the seven tests of `v6_order_then_execute.rs` and the three protocol 1 read controls of `listening_name_api_test.rs`. `protocol_7_exposes_attested_data_continuations_and_a_completed_verdict` reads data at the pre-state and at the post-state of a protocol 7 block that the v6 engine created.

## Not covered

- The record covers the state-read claim only. The other claims of the changed `cbc=mandatory` files have no new evidence in this record.
- Maintainer review of this record is pending.

## Source inventory

```text
42ea262ac87aa7407f7a8adfe6a63a6ce411e195216f30039f30c53cc7aff61a  casper/src/rust/api/block_api.rs
e6e8deefe323258892425d0485c394d741155661b628be9d44e8058faac495af  casper/src/rust/blocks/ingest/validation_worker.rs
705421a90fe9600c0b372778f036a7f2cfeb2185cc7602abe4b010b7cfb4ecde  casper/src/rust/engine/initializing.rs
33f54758dacbdebf82f4a8d1d88be6c782aff6dc03dbfbe7a79c02809a182f00  casper/src/rust/engine/multi_parent_casper/validation_dispatcher.rs
a46e3539f1a4e6c543fa47e448328fd99ba7699e8e7fbade034ab8070be69ed5  casper/src/rust/util/proto_util.rs
53512022bd1d0af066d4bc62c2f7564a6f950c03aacb1d51ecf3a5e591629534  casper/src/rust/util/rholang/interpreter_util.rs
87a22d1276d628a08a64e2c80ac7b1f35f92a48820c0e8123dad14c1eda067a3  casper/src/rust/util/rholang/runtime_manager.rs
8a3e31466706554570edc56e159fd76fbb5c1cda3772747eacfd9c93d588dcd2  casper/src/rust/util/rspace_history_horizon.rs
994e9f0179777831a59c3b73eb293d52a8c9484f0421635012e0c1c08198b39f  casper/src/rust/v6/engine.rs
a5468b1a4bfe0de218e982c78c81d6a58ee9a6729dc44bc48418abe524690f3a  casper/src/rust/v6/validity.rs
26d73cbbb7b0646f6035b87c8090ed8caada179fccf4d8ea5ff0ea8ec852b5e7  casper/tests/api/listening_name_api_test.rs
76a50bc832b25d6c9680fcb45520d6a34371646492ef128ff68a1e494cc22dea  casper/tests/multi_node/v6_order_then_execute.rs
7f8b91d48d6946995a6d340eb8d385b503c99e4364cdf1f785153afb8f988e3f  casper/tests/v6/exit_spec.rs
71eef62957e9f23c04c286d88dfed327cef17f6ffadbc2649decc25f91edb7e4  docs/claims/protocol-7-state-read.md
9541f79ae84433bad2d731a4ddc3bd25cd9af517af0fc25f148a761ffc4802c6  formal/rocq/protocol7/_CoqProject
70e69d2cbff26f03a0e550aeae10bdd0d5848dfc51dcd418ee754de575689716  formal/rocq/protocol7/theories/MainTheorem.v
380382b972cd63a0a3732a2368f29c3bd3aa7ae047a46ad1b6d925cd67506d8f  formal/tlaplus/protocol7/Protocol7.tla
8983a41ad6e11e887307d374462a679a625b8304041d6f4403ba322171d63a8c  formal/tlaplus/protocol7/Protocol7_early_failure_unsafe.cfg
51d3edaa6ce0ef2097edd42c7eb46e95101812c8c4fd368e02ace3386c4f8b19  formal/tlaplus/protocol7/Protocol7_legacy_fallback_unsafe.cfg
257395780069c6ed5f4f1e1bcfe82350724585f55b72fe7a1d4686414c7054a8  formal/tlaplus/protocol7/Protocol7_log_filter_unsafe.cfg
822f27c94180b80ac5173c6f8770670cfe5358d79371d8403ee805f8bd74404c  formal/tlaplus/protocol7/Protocol7_pre_field_unsafe.cfg
88fa07ffdb4af02d11cf48fd3fb9c6fa5ee46a6db6e16728a534d0d5d89931c0  formal/tlaplus/protocol7/Protocol7_read_error_unsafe.cfg
0fe4b2d69d37194ce4d59eff6631423d4709d66e59efee39772269f1f6362bc0  formal/tlaplus/protocol7/Protocol7.cfg
```
