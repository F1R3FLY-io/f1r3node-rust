# CbC Evidence: scripts/casper-soak/check-replay-pressure.sh

The controlled fixtures pass. The binding waits for human acceptance. Node correctness and live execution are outside this claim.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/check-replay-pressure.sh",
    "id": "scripts-casper-soak-check-replay-pressure-sh",
    "commit": "a26b74e9e52ce00efc0a36af60af042f0afad77c",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "4bf4890dfc5454426cf042dfabb97e32fa131908710a5947ebb86b18d73062ce"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "8aeac6f107ae5062ed490eb775ff4b9dd62f4cebb53764e0b7656c1e7bb26ef0"
  },
  "adapter": "embedded",
  "status": "pending",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "controlled-fixtures-awaiting-binding-review",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261209-01/report.json",
    "sha256": "358182f4f33eddf4dfcdb5fda556bc784cab1431d6d663c55d1a963590b68e11"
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
  "verified_at": "2026-12-09T16:55:08Z",
  "pending": [
    "human-binding-acceptance"
  ]
}
```
