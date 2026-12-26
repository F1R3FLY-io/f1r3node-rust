# CbC Evidence: scripts/casper-soak/tests/replay_pressure.rs

- **Status:** pending
- **Adapter:** embedded
- **Commit:** 88677e4a69d9070b10be0d8b4a68a86b0049c29d
- **Verified:** 2026-12-26T20:18:44Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/tests/replay_pressure.rs",
    "id": "scripts-casper-soak-tests-replay-pressure-rs",
    "commit": "88677e4a69d9070b10be0d8b4a68a86b0049c29d",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "d74e58b4e7d81a643b66dd6134c53095dbf521bae1a985dcc58f110cefbd71a9"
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
  "verification_id": "1a24e4f9-93e4-40b8-8222-d03325fc9504",
  "inputs": {
    "artifact": "scripts/casper-soak/tests/replay_pressure.rs",
    "source_sha256": "d74e58b4e7d81a643b66dd6134c53095dbf521bae1a985dcc58f110cefbd71a9",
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
