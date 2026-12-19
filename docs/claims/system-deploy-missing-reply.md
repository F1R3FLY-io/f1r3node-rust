# System-deploy missing reply

## Claim

A system deploy that returns no reply during normal play returns `ConsumeFailed` without calling the replay-only `check_replay_data()` on the play space. Replay still calls `check_replay_data()` and reports leftover replay data as a `ReplayFailure`. The proposer worker survives the failed proposal and handles the next request.

## Scope

The claim covers `RuntimeOps::eval_system_deploy` in [runtime.rs](../../casper/src/rust/rholang/runtime.rs), `ReplayRuntimeOps::replay_system_deploy_internal` in [replay_runtime.rs](../../casper/src/rust/rholang/replay_runtime.rs), and the existing `ProposerInstance` worker error handling exercised by [proposer_instance_spec.rs](../../node/tests/proposer_instance_spec.rs). The shared fallback covers precharge, refund, slash, and closeBlock system deploys.

The change does not add replay-data recovery or alter the existing block-validity classification for replay mismatches. Leftover replay data remains a replay failure; the existing `BlockException` verdict for closeBlock replay mismatch is preserved.

## Verification

The [verification report](../cbc-evidence/system-deploy-missing-reply.md) maps the claim to Rust regressions and source review. It does not claim a new TLA+ or Rocq proof.
