# System-deploy missing reply verification

The [claim](../claims/system-deploy-missing-reply.md) is supported by six Casper regressions.

## Verification

`cargo test -p casper --test mod -- missing_payment_reply_spec missing_system_deploy_reply replay_system_deploy_without_reply integration_t_invalid_transaction_block_exception` passed all six tests.

| Regression | Assertion |
| --- | --- |
| `missing_system_deploy_reply_returns_error_and_runtime_can_run_again` | Normal play returns `ConsumeFailed` and the runtime completes a subsequent system deploy. |
| `missing_system_deploy_reply_still_returns_error_during_replay` | A missing replay reply returns `ConsumeFailed` when no replay data remains. |
| `replay_system_deploy_without_reply_reports_leftover_replay_data` | Leftover replay data produces `ReplayFailure::InternalError`. |
| `integration_t_invalid_transaction_block_exception` | A closeBlock replay mismatch retains the `BlockException` verdict. |
| `missing_precharge_reply_quarantines_deploy_and_allows_next_block` | With chargeDeploy unavailable, the deploy leaves storage and the next proposal creates a block. |
| `missing_refund_reply_quarantines_deploy_and_allows_next_block` | With refundDeploy unavailable, the deploy leaves storage and the next proposal creates a block. |

The standalone nodes allow empty blocks. The tests exercise single-deploy quarantine and subsequent heartbeat creation. Batch reduction follows the existing payment error path in `block_creator.rs`. Recovery from missing closeBlock and slash replies is outside this claim.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/rholang/replay_runtime.rs` | `01feff43615e96cc5b334ff1d39c4e288517cc51045771c742dda7215248810a` |
| `casper/src/rust/rholang/runtime.rs` | `c6fcc9501d8588c02262bbc81205ee3c6e478d8fc281f5a4c892deefa77e3dab` |
| `casper/src/rust/blocks/proposer/block_creator.rs` | `cae92ece8c0cc766a028dd2de93aa3fc17190cfd899cf29c4dc3f643c03b1c78` |
| `casper/tests/util/rholang/runtime_manager_test.rs` | `d3f45860c7f775a537faa75d5d5ed3aecaa81526a6ce9928add21965d03eb784` |
| `casper/tests/batch1/missing_payment_reply_spec.rs` | `14631960a5cc6295a3d81f853870326dfcda7ee366bf307973731ecec79a2593` |
| `casper/tests/slashing/integration_t_invalid_transaction_block_exception.rs` | `605182df107195971d63bb85772a74c4dfb29f20ccff6ff6356991afd45fd289` |
