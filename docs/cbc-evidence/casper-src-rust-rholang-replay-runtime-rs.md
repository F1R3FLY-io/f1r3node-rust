# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs

## Claim SYSTEM-DEPLOY-MISSING-REPLY

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** 8a9384e61028596316f54b68418319c52e793ce2
- **Verified:** 2026-12-21T12:32:34.5735603+00:00

Claim:

> When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "SYSTEM-DEPLOY-MISSING-REPLY",
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "8a9384e61028596316f54b68418319c52e793ce2"
  },
  "claim": "When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/system-deploy-missing-reply.md"
  },
  "verified_at": "2026-12-21T12:32:34.5735603+00:00",
  "verification_id": "832188a6-cec5-4a14-9bda-1aa12c4276e5",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "01feff43615e96cc5b334ff1d39c4e288517cc51045771c742dda7215248810a",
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

## Claim FAILED-DEPLOY-ACCOUNTING

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** ba53cb11346f8ca6e152faa01a09141158a162e3
- **Verified:** 2026-12-21T14:40:50.589894+00:00

Claim:

> Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "FAILED-DEPLOY-ACCOUNTING",
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "ba53cb11346f8ca6e152faa01a09141158a162e3"
  },
  "claim": "Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-21T14:40:50.589894+00:00",
  "verification_id": "c4cc8af0-db12-4779-b56e-c34a7655a497",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "8b9a0078c1880bdc5c41794c2dc7ac51aaeff01bd8d81a3b8bae5cd495ac4a36",
    "claim": {
      "path": "docs/claims/failed-deploy-merge-accounting.md",
      "sha256": "8793ab6f267562814065addfed79c783eaeb11151751682a28bc4e990dce5351"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/failed-deploy-merge-accounting.md": "f1045725376ea1b967a67fbdce08f352424494b3c89f0bbe77582e9a77df7b99"
  }
}
```
