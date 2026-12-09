# CbC Evidence: scripts/casper-soak/check-replay-pressure.sh

jltatbeach accepted this bounded binding in PR #1201 review 6265291926. Node correctness and live execution are outside this discharge.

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
    "docs/claims/casper-soak-replay-pressure.md": "6e362c54c0beec250121c0e66be7d9acca77313736c11707e125bdf2affa0547"
  },
  "adapter": "embedded",
  "status": "discharged",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "accepted-controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261209-01/report.json",
    "sha256": "2da26d2e77d0ee6d2bd7dbc4ef7dffca6b06cd683be7f2981df541f63d7afbcd"
  },
  "tiers": {
    "refutation": "controlled-fixtures-pass",
    "construction": "not-applicable",
    "binding": "passed"
  },
  "phase_status": {
    "pre_task_032_4": "discharged"
  },
  "soak": "pending",
  "waiver": null,
  "verified_at": "2026-12-09T17:02:26Z",
  "pending": [],
  "accepted_by": "jltatbeach",
  "previous_ledger": {
    "commit": "49ef335c695cc55a51b987ecb84972f2a38c91bd",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-check-replay-pressure-sh.md",
    "sha256": "a9d69e466a2667836b21b0eea7778699f373180ac791783a3fdcfb82402ea48a"
  }
}
```
