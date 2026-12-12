# CbC Evidence: scripts/casper-soak/src/bin/casper-replay-pressure.rs

jltatbeach accepted this bounded binding in PR #1351 comment 7644300892 and signed the acceptance payload. Node correctness and live execution are outside this discharge.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/bin/casper-replay-pressure.rs",
    "id": "scripts-casper-soak-src-bin-casper-replay-pressure-rs",
    "commit": "3dd58ad32e5338af58a2c643dd81ffa848867406",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "dabed1a839bf0bf13866e437dbfda8b10622efb23b98b6949939f5209ce71740"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "7bb55cd165bad83c2951b0bddd67552e34d80ffc8d98203171491780fb0a9d5f"
  },
  "adapter": "embedded",
  "status": "discharged",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "accepted-controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261211-01/report.json",
    "sha256": "4a004c490382917631e709d81bdeb542b69636e1d51d2cad4192d3e5ec18700c"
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
  "verified_at": "2026-12-12T04:25:04Z",
  "pending": [],
  "accepted_by": "jltatbeach",
  "previous_ledger": {
    "commit": "7ac21f8c87f1eb5f6d87b1dcd356a053e81239db",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-bin-casper-replay-pressure-rs.md",
    "sha256": "1edc6e4e239ef8b244c8806efb0df08d6dd3dffd40b61edd35586f98b06dd5da"
  }
}
```
