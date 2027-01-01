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
    "commit": "3615fcc8901246065f77cc01d63c014a88ca33f3"
  },
  "claim": "In the retry frontier regressions, the proposer skips invalid targets and locally held blocks whose sender differs from the validator in the justification. It checks ancestry once per distinct remaining hash per parent, in order of first eligible occurrence, until a target is uncovered or a check fails. A missing target still raises an error when reached.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/retry-frontier-deduplication.md"
  },
  "verified_at": "2026-12-24T10:25:30Z",
  "claim_id": "RETRY-FRONTIER-DEDUPLICATION",
  "schema": "cbc-claim/v1",
  "verification_id": "88e36a57-f7f4-45c6-9bc8-d4a66e72ae86",
  "inputs": {
    "artifact": "casper/src/rust/blocks/proposer/block_creator.rs",
    "source_sha256": "14abb56ed8402fc56a2b890177fa636566de012725dfef95d9fbf0946cc74ca4",
    "claim": {
      "path": "docs/claims/retry-frontier-deduplication.md",
      "sha256": "d227ba9b4c4b95d3e90f5860a7197a26d242b7fbe7a432c2482b9522c2906cca"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/retry-frontier-deduplication.md": "82713ec9e16fb7d3f85bb1027aefcad33545917848bdc7e4160aad95753b3598"
  }
}
```


## Claim RETRY-FRONTIER-SEARCH

```json
{
  "artifact": {
    "path": "casper/src/rust/blocks/proposer/block_creator.rs",
    "commit": "0eab6593a"
  },
  "claim": "Under stable DAG metadata, the retry frontier regressions preserve coverage and the first reachable storage error. Sharing an ordered queue reduces parent reads on the tested branches of unequal length. Reaching the checkpoint limit does not stop the search.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/retry-frontier-search.md"
  },
  "verified_at": "2026-12-30T18:50:38Z",
  "claim_id": "RETRY-FRONTIER-SEARCH",
  "schema": "cbc-claim/v1",
  "verification_id": "fef07855-5dfa-415c-9e12-d1caf9e57a74",
  "inputs": {
    "artifact": "casper/src/rust/blocks/proposer/block_creator.rs",
    "source_sha256": "326201daf5e3dccb020ba7f8e723db253e5d7fb0c0e987891ecdc64136e17d1d",
    "claim": {
      "path": "docs/claims/retry-frontier-search.md",
      "sha256": "42c5f06db408b1a170dddee02b79acd00dcaa23b428050aedc236b6426cc5cab"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/retry-frontier-search.md": "c1f14bb3ca7d97256c731589bdf325008c7c88f7e021e297845020f32c29d431"
  }
}
```
