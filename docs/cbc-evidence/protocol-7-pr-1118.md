# Protocol 7 verification for PR #1118

The production code is from revision `827c848418824b6e28b94d83befb299a48eb7e7b`.
The binding tests include the working-tree changes listed in the source inventory.

| Claim | Scope |
| --- | --- |
| [Protocol 7 deploy verdicts](../claims/protocol-7-verdict.md) | Executor outcome lookup and the decision at the current verdict basis |
| [Protocol 7 state reads](../claims/protocol-7-state-read.md) | Data and continuation reads at the validated attested root |
| [Protocol 7 adoption](../claims/protocol-7-adoption.md) | Executor selection and adoption of the protocol 7 deploy limits |

## Verification

- TLC 2.19 found 144 distinct states in the clean Protocol 7 model. The four negative controls violated the configured invariants with exit 12. The [model documentation](../../formal/rocq/protocol7/README.md) gives the finite domains and commands.
- Rocq 9.1.1 compiled `Protocol7.MainTheorem`. The kernel check passed, and `Print Assumptions` reported all 11 theorems closed under the global context. These theorems cover the decision functions under the inputs stated in the claims.
- The 108 selected Casper library tests passed. They include outcome persistence and read errors, verdict bounds, activation and resource policy, attested-root validation, and the floor suite.
- Nine integration tests passed. They cover the startup adoption paths, the legacy read controls, and the Protocol 7 data, continuation, and completed-verdict test.

The new claims cover settlement at an available basis. The [liveness requirement for settlement without a new block](../casper/CONSENSUS_PROTOCOL.md#settlement-without-a-new-block) remains pending implementation.

## Inherited evidence

The [buffer and signed reconciliation gap issue](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1230) tracks its original maintainer decisions.
The separate [chain quarantine claim](../claims/chain-quarantine-length.md) also awaits independent review.
All 15 signed reconciliation integration tests passed on this source.
The open refutation and construction obligations for signed reconciliation remain under the inherited claim.

The floor source in the [original accepted record](history/15a91e8ab6b86e3cc207a3eb69a9b1ab65ada5a33352e4c3dac922d1be3a13c9-casper-src-rust-finality-floor-rs.md) has SHA-256
`7117333be2da372587e4f8327f8085281e5ea9bf4dbab16180e83e1139280f64`.
The `ca-canary` base already has a different digest
`e4d736af90a6930828690be42e01e9ccae47e6f3366c0c6706b59f8f3e5a2a07`.
The PR delta in `floor.rs` changes its A-LIN tests, and the finalizer now selects the matching protocol 7 policy.

The current Rust run includes 46 floor tests and 52 observer tests.
`MC_PairedForkChoice` passed with 203 distinct states.
`MC_PairedForkChoice_floor_unsafe` exited 12 on `HeadNotFloor`.
These runs supply updated evidence for the floor binding.
Maintainer review of the inherited source changes and the previous acceptance scope remains pending.

## Source inventory

```text
2a9e8f70bbb7034991fd67a9c3e251ba07d14f4af7bd5fe8000cc508a0fef94d  block-storage/src/rust/dag/deploy_lifecycle_types.rs
0ba994c6540d006eb16104ec6d7f7d99c446a6f895ded68a5cb23f5499929537  casper/src/rust/api/block_api.rs
fe33f07b9cde6dd43e7d24b30f74c3abfb43e3c9100f2a56d413571c6e294cfa  casper/src/rust/api/deploy_reconciliation.rs
383519451db749a64c30ccfdc2d6e8a0ffea1565b6105ce34d4c7f2d73fc19ae  casper/src/rust/casper.rs
585936813260186b64ca9cc7b43a4dbc8fec1a16907cfcc9ddd0e924258352d1  casper/src/rust/engine/casper_launch.rs
c8e3ea660e16f7a5817c1a3e4006e3f3873259f07bf2d9486787bb898cfbbd57  casper/src/rust/engine/multi_parent_casper/finalization_runner.rs
09a44832eb7848db6c41e354b92710ea5a60ad16da29ff65f98abc1195d8bb50  casper/src/rust/engine/multi_parent_casper/validation_dispatcher.rs
cf7ebac0555cd8eaef394d36ba3d7f52395ad1dab57ee2f8644e97ebb96555fc  casper/src/rust/finality/deploy_lifecycle.rs
c5d0f770903707d4f6ebbf86f4992252a6c52ae3d899a816d5bf908b2119b932  casper/src/rust/finality/floor.rs
08d921a953e50cc75667c5b83eeaed3538f5b286c42eaeb69f1577a75ae4e348  casper/src/rust/util/rholang/runtime_manager.rs
bc6cae7aef6020688415cbda1d7dd98a3c80bbc3c1dff8a1146b65115171e7ee  casper/src/rust/v6/core.rs
0c807e33ebc920550ab9094fa8dc06a227032222b7b1b5f82612b254886ebcff  casper/src/rust/v6/engine.rs
ef78858df4cac2ffac2d4b6b4b42e51dd33ff5fd031a756dc08d987c76122b63  casper/src/rust/v6/genesis_policy.rs
e6332679d7d1776e6149d53ab4a87dfd26027fe23f1814c43e39d3f1b1954d46  casper/src/rust/v6/resource_policy.rs
fdaa96581a9c1a23fc12d838ca96d216fe5337025752d507ebcdfca1df15c7c2  casper/src/rust/v6/store.rs
886496d8c08a4c5eceb3138f3e2dac74fa114f709cab1a768e5e8695c23839e3  casper/src/rust/v6/validity.rs
3da6284629df6ead98f4925b62c3c2cb52c02993ba8c7a02d32726e39b5c7db7  casper/tests/api/deploy_reconciliation_test.rs
26d73cbbb7b0646f6035b87c8090ed8caada179fccf4d8ea5ff0ea8ec852b5e7  casper/tests/api/listening_name_api_test.rs
2d6ca92c0634daece2cd80734edd15cb2f4860702175f1057c138d4e14232cff  casper/tests/engine/casper_launch_spec.rs
c64b86235782ba40f73ca251a992d3a4d1ce5658bb3e8428259d84a5d54965bd  casper/tests/multi_node/v6_order_then_execute.rs
f937620b877013660c72a9c1334102e51489ba7d5c194d8d0d00361f48719013  casper/tests/soak_observer.rs
c007214aad05afbcd100c0e37fd18b166463147b5fa2e1e797743ab814b15a49  docs/claims/casper-node-fork-choice-observation.md
aaade0deafda4545fce67f39e78ef49f6faea6aeeb4012de3035ebdce9b949d6  docs/claims/deploy-reconciliation.md
b041519602548ee976dd61c6bf27a59445a61aff685f95471da44de13d70a2e3  docs/claims/protocol-7-adoption.md
6bec83f946654add531a1ba8948875a2e57f6871aaa889dd24fd21fa5f469694  docs/claims/protocol-7-state-read.md
3728319bf8a2a51c83b9c7ffa2177bf7eeb10d52c6d42541e6751f29236e9c75  docs/claims/protocol-7-verdict.md
9541f79ae84433bad2d731a4ddc3bd25cd9af517af0fc25f148a761ffc4802c6  formal/rocq/protocol7/_CoqProject
098082ec6ea23b6c63d720626df2edc6ebb533e3ca754543920091c71fda83dc  formal/rocq/protocol7/theories/MainTheorem.v
7950b94d8614da48ee7fec9a87070ef7015b3188990a60d166156d331b30bea1  formal/tlaplus/node_observation/MC_PairedForkChoice_floor_unsafe.cfg
3659d38b5cd9a85e5b5522d350f069430be4fb5c2567f49bbf5cff48be69ece5  formal/tlaplus/node_observation/MC_PairedForkChoice_floor_unsafe.tla
a20795e6d1d0fcc90afc016514e9989f8e5cbf458b3cf6acc45580a4816cc149  formal/tlaplus/node_observation/MC_PairedForkChoice.cfg
5bb80ef366f1cdec7a0d16a69ccd402b66fe6423c705706c281efe1ff5fb455e  formal/tlaplus/node_observation/MC_PairedForkChoice.tla
7e29de074c760b09c245a74d53b5e21e641c90f655cc7c38c74f3c2f6a4a6223  formal/tlaplus/node_observation/PairedForkChoice.tla
8983a41ad6e11e887307d374462a679a625b8304041d6f4403ba322171d63a8c  formal/tlaplus/protocol7/Protocol7_early_failure_unsafe.cfg
51d3edaa6ce0ef2097edd42c7eb46e95101812c8c4fd368e02ace3386c4f8b19  formal/tlaplus/protocol7/Protocol7_legacy_fallback_unsafe.cfg
257395780069c6ed5f4f1e1bcfe82350724585f55b72fe7a1d4686414c7054a8  formal/tlaplus/protocol7/Protocol7_log_filter_unsafe.cfg
88fa07ffdb4af02d11cf48fd3fb9c6fa5ee46a6db6e16728a534d0d5d89931c0  formal/tlaplus/protocol7/Protocol7_read_error_unsafe.cfg
0fe4b2d69d37194ce4d59eff6631423d4709d66e59efee39772269f1f6362bc0  formal/tlaplus/protocol7/Protocol7.cfg
229b2f59a117b852dd06d20fd3ca0f3be8c6fb1cd8231a330718a93f7e062b4c  formal/tlaplus/protocol7/Protocol7.tla
```
