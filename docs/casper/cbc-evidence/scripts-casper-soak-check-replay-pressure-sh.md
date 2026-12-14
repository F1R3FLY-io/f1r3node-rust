# CbC Evidence: scripts/casper-soak/check-replay-pressure.sh

jltatbeach accepted this bounded binding in PR #1351 comment 7644300892 and signed the acceptance payload. Node correctness and live execution are outside this discharge.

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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-check-replay-pressure-sh.md",
    "sha256": "9442be2b294a108cd71d05d5daae548d172625371311dad95aa12e1afd71fcf9"
  }
}
```
