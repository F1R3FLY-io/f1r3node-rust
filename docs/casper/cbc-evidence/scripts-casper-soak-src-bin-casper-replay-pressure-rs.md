# CbC Evidence: scripts/casper-soak/src/bin/casper-replay-pressure.rs

jltatbeach accepted this bounded binding in PR #1201 review 6265291926. Node correctness and live execution are outside this discharge.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/bin/casper-replay-pressure.rs",
    "id": "scripts-casper-soak-src-bin-casper-replay-pressure-rs",
    "commit": "a26b74e9e52ce00efc0a36af60af042f0afad77c",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "dabed1a839bf0bf13866e437dbfda8b10622efb23b98b6949939f5209ce71740"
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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-bin-casper-replay-pressure-rs.md",
    "sha256": "a3ba7977ab62922bbc2c9e4738787992d0217c5c232f29d7aa7bd503a1bc453b"
  }
}
```
