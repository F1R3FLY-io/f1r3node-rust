# System-deploy missing reply

## Claim

When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.

## Scope

[RuntimeOps](../../casper/src/rust/rholang/runtime.rs) attaches the deploy signature to payment failures. The [block creator](../../casper/src/rust/blocks/proposer/block_creator.rs) reduces the batch and removes the isolated deploy from local proposal storage. When the [block proposal](../casper/GLOSSARY.md#block-proposal) permits an empty block, the payment retry omits user and dummy deploys and retains slash and closeBlock. A system-only attempt cannot trigger another payment retry. [ReplayRuntimeOps](../../casper/src/rust/rholang/replay_runtime.rs) checks replay data on a missing reply.

A missing closeBlock or slash reply has no associated user deploy. Recovery for those operations is outside the quarantine claim.

## Verification

The [verification report](../cbc-evidence/system-deploy-missing-reply.md) covers normal execution, replay, heartbeat block creation and two requests through one worker.
