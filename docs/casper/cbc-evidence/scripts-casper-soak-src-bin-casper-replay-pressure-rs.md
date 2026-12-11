# CbC Evidence: scripts/casper-soak/src/bin/casper-replay-pressure.rs

jltatbeach accepted this bounded binding in PR #1327 comment 7619265061 and signed the acceptance payload. Node correctness and live execution are outside this discharge.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/bin/casper-replay-pressure.rs",
    "id": "scripts-casper-soak-src-bin-casper-replay-pressure-rs",
    "commit": "ba8fb77522e8ccefc2ceed0b4828e32731ad0f75",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "dabed1a839bf0bf13866e437dbfda8b10622efb23b98b6949939f5209ce71740"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "9bb461ae2663f57f48acf58a525ac350bc4931e2d7faf46c150b36bac9be3b8e"
  },
  "adapter": "embedded",
  "status": "discharged",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "accepted-controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261210-01/report.json",
    "sha256": "d88d1fb94d2d215ed460d5ca192e0041365811026cb6ac29b58894ba4543061f"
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
  "verified_at": "2026-12-11T11:47:24Z",
  "pending": [],
  "accepted_by": "jltatbeach",
  "previous_ledger": {
    "commit": "f8d0faea03ec21d21f2df5ff8412bd4d06ca096a",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-bin-casper-replay-pressure-rs.md",
    "sha256": "e2dca00c92928ae8786d270416df75a3b358c9ffb84795de78b1e1132f24f9ac"
  }
}
```
