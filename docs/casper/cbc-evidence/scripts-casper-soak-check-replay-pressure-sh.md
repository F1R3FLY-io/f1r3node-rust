# CbC Evidence: scripts/casper-soak/check-replay-pressure.sh

The controlled fixtures pass at the revision with the v7 series names. The binding waits for a new human acceptance. Node correctness and live execution are outside this claim.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/check-replay-pressure.sh",
    "id": "scripts-casper-soak-check-replay-pressure-sh",
    "commit": "3dd58ad32e5338af58a2c643dd81ffa848867406",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "c4c3d01641615644bf397533a287844a4f56caab60aab3299ffa72db5841a2e8"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "7242d110c4a3d9ede91c7bf0ae885a3ce95ad2d90c9de8692f74771d903f4b07"
  },
  "adapter": "embedded",
  "status": "pending",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "controlled-fixtures-awaiting-binding-review",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261211-01/report.json",
    "sha256": "ec9b97668b01f3449958ccb38ae338de229f41fb1068f580ebf09bc05acc3f7d"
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
  "verified_at": "2026-12-12T04:09:46Z",
  "pending": [
    "human-binding-acceptance"
  ],
  "previous_ledger": {
    "commit": "3dd58ad32e5338af58a2c643dd81ffa848867406",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-check-replay-pressure-sh.md",
    "sha256": "6f65ab479847399cd1881624c25db53f64e0442b01ed77e05c0b81456dbd65f4"
  }
}
```
