# CbC Evidence: scripts/casper-soak/run-replay-pressure.sh

- **Status:** pending
- **Adapter:** embedded
- **Commit:** 88677e4a69d9070b10be0d8b4a68a86b0049c29d
- **Verified:** 2026-12-26T20:18:44Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/run-replay-pressure.sh",
    "id": "scripts-casper-soak-run-replay-pressure-sh",
    "commit": "88677e4a69d9070b10be0d8b4a68a86b0049c29d",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "ffb77a8096710d4b095aa785bf0b82f3b98fb19dc1225a6ab122cbcbc155124e"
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
  "verification_id": "44b9ae75-fb33-423f-9b18-5dee95f16f11",
  "inputs": {
    "artifact": "scripts/casper-soak/run-replay-pressure.sh",
    "source_sha256": "ffb77a8096710d4b095aa785bf0b82f3b98fb19dc1225a6ab122cbcbc155124e",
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
