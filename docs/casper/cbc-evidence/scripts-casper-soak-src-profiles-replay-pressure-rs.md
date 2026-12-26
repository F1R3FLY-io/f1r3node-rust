# CbC Evidence: scripts/casper-soak/src/profiles/replay_pressure.rs

- **Status:** pending
- **Adapter:** embedded
- **Commit:** 88677e4a69d9070b10be0d8b4a68a86b0049c29d
- **Verified:** 2026-12-26T20:18:44Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/profiles/replay_pressure.rs",
    "id": "scripts-casper-soak-src-profiles-replay-pressure-rs",
    "commit": "88677e4a69d9070b10be0d8b4a68a86b0049c29d",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "a8645fb54952df0a9cdb870c4fd4ebd79c63efe5b747464b2a61149d6e0a09fb"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "1953c5b6db317d1bed35ca1b05ea394737655fc373a41eb729d48930a25f13cc"
  },
  "adapter": "embedded",
  "status": "pending",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261226-02/report.json",
    "sha256": "3cfebbacdc4cd87b051a8a14db02e41b856fe2611827c61105a41cd5ed51ef06"
  },
  "tiers": {
    "refutation": "controlled-fixtures-pass",
    "construction": "not-applicable",
    "binding": "pending"
  },
  "phase_status": {
    "pre_task_032_4": "pending"
  },
  "soak": "pending",
  "waiver": null,
  "verified_at": "2026-12-26T20:18:44Z",
  "pending": [
    "Maintainer review of the six harness artifacts"
  ],
  "verification_id": "9feb4620-5a5d-4dc4-aef3-87b641280ba8",
  "inputs": {
    "artifact": "scripts/casper-soak/src/profiles/replay_pressure.rs",
    "source_sha256": "a8645fb54952df0a9cdb870c4fd4ebd79c63efe5b747464b2a61149d6e0a09fb",
    "claim": {
      "path": "docs/claims/casper-soak-replay-pressure.md",
      "sha256": "1953c5b6db317d1bed35ca1b05ea394737655fc373a41eb729d48930a25f13cc"
    }
  },
  "evidence_files": {
    "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261226-02/report.json": "3cfebbacdc4cd87b051a8a14db02e41b856fe2611827c61105a41cd5ed51ef06"
  }
}
```
