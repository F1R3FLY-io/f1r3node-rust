# System-deploy missing reply: verification report

The [claim](../claims/system-deploy-missing-reply.md) covers the system-deploy missing-reply path at commit `dc286a4fc6b7d36cd64844fc1aa3111bf10d87d8`.

## Review basis

`git check-attr cbc cbc-acceptance -- casper/src/rust/rholang/replay_runtime.rs` reports `mandatory` and `unspecified`. This record uses the rust-regression adapter. It does not claim formal-model or kernel-proof results.

## Completed verification

- `cargo test -p casper --test mod util::rholang::runtime_manager_test` — 51 passed, 0 failed, 1256 filtered out.
- `cargo test -p casper --test mod slashing::integration_t_invalid_transaction_block_exception` — 1 passed.
- `cargo test -p node --test proposer_instance_spec` — 1 passed.
- `cargo fmt --all -- --check` and `git diff --check` passed.

| Regression | Assertion |
| --- | --- |
| `missing_system_deploy_reply_returns_error_and_runtime_can_run_again` | Normal play returns `ConsumeFailed` without panicking and the same runtime can execute a subsequent system deploy. |
| `missing_system_deploy_reply_still_returns_error_during_replay` | Replay returns `ConsumeFailed` when the system deploy returns no reply. |
| `replay_system_deploy_without_reply_reports_leftover_replay_data` | Replay reports leftover replay data as `ReplayFailure::InternalError` while preserving the existing block verdict classification. |
| `proposer_worker_survives_failed_propose_and_handles_next_request` | The first proposal fails with `ConsumeFailed` and the same worker handles the next request. |
| `integration_t_invalid_transaction_block_exception` | Existing closeBlock replay mismatch still produces `BlockException` rather than `InvalidTransaction`. |

## Source correspondence and limits

- `RuntimeOps::eval_system_deploy` returns `ConsumeFailed` for any system deploy that consumes no reply; the shared fallback covers precharge, refund, slash and closeBlock.
- `ReplayRuntimeOps::replay_system_deploy_internal` calls `check_replay_data()` only on the `ConsumeFailed` path. Expected system-deploy user errors take the `Either::Left` result path and do not enter this check.
- `ProposerInstance` and its public signature are unchanged; the existing worker error branch converts `propose` errors into failure results and continues serving the queue.
- The replay leftover error is reported as `ReplayFailure::InternalError` with the replay-space error. Using `UnusedCOMMEvent` was tested and changed the block verdict from `BlockException` to `InvalidTransaction`; the existing classification is retained.
- The tests exercise targeted runtime and worker paths. They do not prove every possible system-deploy failure or replay interleaving; no new formal model or kernel proof is claimed.

## Input identity

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/rholang/replay_runtime.rs` | `01feff43615e96cc5b334ff1d39c4e288517cc51045771c742dda7215248810a` |
| `casper/src/rust/rholang/runtime.rs` | `79c76534936290ffb67e76e4f056e8d6a8ad701172f0b35bd1b47ec57de75374` |
| `casper/tests/util/rholang/runtime_manager_test.rs` | `11ee1d435c6650a16b3218e839da31ef38379cd81a906b2a78e7126f8ccef36f` |
| `node/tests/proposer_instance_spec.rs` | `d2b7ba6e5532e2dd9895f40f236b1b4814c686591feb6f12ea3b96104289d6a5` |
