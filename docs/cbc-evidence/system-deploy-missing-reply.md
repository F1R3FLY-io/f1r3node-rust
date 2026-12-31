# System-deploy missing reply verification

Six Casper regressions and one node regression support the [claim](../claims/system-deploy-missing-reply.md).

## Verification

`cargo test --locked -p casper --test mod -- missing_payment_reply_spec missing_system_deploy_reply replay_system_deploy_without_reply integration_t_invalid_transaction_block_exception` passed all six tests.

`cargo test --locked -p node --test proposer_instance_spec` passed the worker test.

| Regression | Assertion |
| --- | --- |
| `missing_system_deploy_reply_returns_error_and_runtime_can_run_again` | Normal play returns `ConsumeFailed` and the runtime completes a subsequent system deploy. |
| `missing_system_deploy_reply_still_returns_error_during_replay` | A missing replay reply returns `ConsumeFailed` when no replay data remains. |
| `replay_system_deploy_without_reply_reports_leftover_replay_data` | Leftover replay data produces `ReplayFailure::InternalError`. |
| `integration_t_invalid_transaction_block_exception` | A closeBlock replay mismatch retains the `BlockException` verdict. |
| `missing_precharge_reply_allows_heartbeat_with_queued_deploys` | With chargeDeploy unavailable, the heartbeat creates a block with closeBlock, removes the first deploy and retains the second. |
| `missing_refund_reply_allows_heartbeat_with_queued_deploys` | With refundDeploy unavailable, the same proposal creates a block with closeBlock and leaves the second deploy queued. |
| `proposer_handles_heartbeat_after_missing_precharge_reply` | A manual request returns NoNewDeploys and removes the affected deploy. A heartbeat through the same worker then succeeds. Each request has a 30-second timeout. |

Both two-deploy tests failed on the block creator at `8a9384e61` before the retry change. With the change, each test observes an empty user deploy list and a successful closeBlock in the same proposal. Recovery from missing closeBlock and slash replies is outside this claim.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/rholang/replay_runtime.rs` | `01feff43615e96cc5b334ff1d39c4e288517cc51045771c742dda7215248810a` |
| `casper/src/rust/rholang/runtime.rs` | `c6fcc9501d8588c02262bbc81205ee3c6e478d8fc281f5a4c892deefa77e3dab` |
| `casper/src/rust/blocks/proposer/block_creator.rs` | `a7d7b51eaf61c968248a34814d48e47c70cb70fd4cd17a573b5ebdcfa555f15d` |
| `casper/tests/util/rholang/runtime_manager_test.rs` | `d3f45860c7f775a537faa75d5d5ed3aecaa81526a6ce9928add21965d03eb784` |
| `casper/tests/batch1/missing_payment_reply_spec.rs` | `1ea89a30d38b252b8f18aba8d9654a5b7a20e1e4602ebc07e5b09bb7b3814b52` |
| `casper/tests/helper/missing_payment_reply.rs` | `00a75b656f57129cd5fd79eae8dfdcdc53130e7defc0cf3c498ba2d190576e4f` |
| `node/tests/proposer_instance_spec.rs` | `84f650ce97b84cbf8eef6a7b97bc40238e140d27f0b0e17376a4b95fc11aaf56` |
| `casper/tests/slashing/integration_t_invalid_transaction_block_exception.rs` | `605182df107195971d63bb85772a74c4dfb29f20ccff6ff6356991afd45fd289` |

## Merge with report capture

Pull request #1340 merged `dev` at `1e4097936`. The merged `casper/src/rust/rholang/replay_runtime.rs` also contains the report capture of that pull request. The other files in the input identity table did not change.

The same seven regressions ran on the merged source at `1e4097936`:

- `cargo test -p casper --test mod -- missing_payment_reply_spec missing_system_deploy_reply replay_system_deploy_without_reply integration_t_invalid_transaction_block_exception` passed all six tests.
- `cargo test -p node --test proposer_instance_spec` passed the worker test.

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/rholang/replay_runtime.rs` | `413816e99883e9ebb5ab3f26c4ec1fa260e0aeb6c6d74cf4c5c488702a9d6e3d` |
