# CbC Evidence: scripts/casper-soak/run-replay-pressure.sh

- **Status:** pending
- **Adapter:** embedded
- **Commit:** fc2d2a2526a720fa5249f9b4711634c6513a2a2b
- **Verified:** 2026-12-26T19:55:27Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/run-replay-pressure.sh",
    "id": "scripts-casper-soak-run-replay-pressure-sh",
    "commit": "fc2d2a2526a720fa5249f9b4711634c6513a2a2b",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "bef1b5038ff2714328e2e386d3109cfca4474398e207c67564e64b6a81e34bdc"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "f885f2cddb7829761bbc2558b2c31fbf26f1ea4b6abf4ae7abd7df10991b86be"
  },
  "adapter": "embedded",
  "status": "pending",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261226-01/report.json",
    "sha256": "6d41947d531c146edbf28c0378f2b8317e3e84eaed13aedab028864885b31546"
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
  "verified_at": "2026-12-26T19:55:27Z",
  "pending": [
    "Maintainer review of the six harness artifacts"
  ],
  "verification_id": "f9253654-0fb7-4253-b31b-bdd6cd16344f",
  "inputs": {
    "artifact": "scripts/casper-soak/run-replay-pressure.sh",
    "source_sha256": "bef1b5038ff2714328e2e386d3109cfca4474398e207c67564e64b6a81e34bdc",
    "claim": {
      "path": "docs/claims/casper-soak-replay-pressure.md",
      "sha256": "f885f2cddb7829761bbc2558b2c31fbf26f1ea4b6abf4ae7abd7df10991b86be"
    }
  },
  "evidence_files": {
    "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261226-01/report.json": "6d41947d531c146edbf28c0378f2b8317e3e84eaed13aedab028864885b31546"
  }
}
```
