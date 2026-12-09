# CbC Evidence: scripts/casper-soak/tests/replay_pressure.rs

jltatbeach accepted this bounded binding in PR #1201 review 6265291926. Node correctness and live execution are outside this discharge.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/tests/replay_pressure.rs",
    "id": "scripts-casper-soak-tests-replay-pressure-rs",
    "commit": "a26b74e9e52ce00efc0a36af60af042f0afad77c",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "67d64c89bd8b5d20cf0b7bf8c4948f794bc21e54cd633a988ab8c042d33fa58b"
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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-tests-replay-pressure-rs.md",
    "sha256": "6b4fbf97bb1e3f7db4691fc7aa22686113568780ef4024d6bb93443a5f4f86cc"
  }
}
```
