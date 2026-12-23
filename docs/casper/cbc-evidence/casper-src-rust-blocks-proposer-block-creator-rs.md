# CbC Evidence: casper/src/rust/blocks/proposer/block_creator.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** 8a9384e61028596316f54b68418319c52e793ce2
- **Verified:** 2026-12-21T12:32:37.8978288+00:00

Claim:

> When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.

```json
{
  "claim_id": "PR1429-SYSTEM-DEPLOY-MISSING-REPLY",
  "schema": "cbc-claim/v1",
  "artifact": {
    "path": "casper/src/rust/blocks/proposer/block_creator.rs",
    "commit": "8a9384e61028596316f54b68418319c52e793ce2"
  },
  "claim": "When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/system-deploy-missing-reply.md"
  },
  "verified_at": "2026-12-21T12:32:37.8978288+00:00",
  "verification_id": "f8c361a3-29c0-48ac-ab3d-0896113bea2e",
  "inputs": {
    "artifact": "casper/src/rust/blocks/proposer/block_creator.rs",
    "source_sha256": "a7d7b51eaf61c968248a34814d48e47c70cb70fd4cd17a573b5ebdcfa555f15d",
    "claim": {
      "path": "docs/claims/system-deploy-missing-reply.md",
      "sha256": "2bdfe92d1f3348058e7bc4b62495049ab684d048d8a85a9137551f6abec273c4"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/system-deploy-missing-reply.md": "53dcf383938cac0dba504104953f441f11d87f3df5869baab0589ea001377317"
  }
}
```


## Claim RETRY-FRONTIER-DEDUPLICATION

```json
{
  "artifact": {
    "path": "casper/src/rust/blocks/proposer/block_creator.rs",
    "commit": "1db794e5616f7a1673388a33ae3f2b59a985daac"
  },
  "claim": "In the retry frontier regressions, the proposer checks each valid latest-message hash at most once per parent, in order of first occurrence. It stops at the first uncovered target and checks the next parent independently. A missing block still raises an error when the check reaches it.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/retry-frontier-deduplication.md"
  },
  "verified_at": "2026-12-23T13:46:06Z",
  "claim_id": "RETRY-FRONTIER-DEDUPLICATION",
  "schema": "cbc-claim/v1",
  "verification_id": "378c3f81-2db6-4a23-a8e6-33e7adb8252b",
  "inputs": {
    "artifact": "casper/src/rust/blocks/proposer/block_creator.rs",
    "source_sha256": "f04ad7107ccb700c7a4d303fc0c8b7bdc0b66e1a1fff0607f027a14ebb26b453",
    "claim": {
      "path": "docs/claims/retry-frontier-deduplication.md",
      "sha256": "3ad3667b9a77e7cfe2787ca5cd367b90c6739bbb2bf64c91a8df4c42c8159846"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/retry-frontier-deduplication.md": "b2e9e31438f0b1da6f690651e7a7e0a08b76ced9a2198ef6b4e7196756125af2"
  }
}
```
