# CbC Evidence: scripts/casper-soak/src/bin/casper-replay-pressure.rs

- **Status:** discharged
- **Adapter:** embedded
- **Commit:** ad26fe7c3e26670bf24e255064cfa04aaf84c491
- **Verified:** 2026-12-26T20:27:27Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/bin/casper-replay-pressure.rs",
    "id": "scripts-casper-soak-src-bin-casper-replay-pressure-rs",
    "commit": "ad26fe7c3e26670bf24e255064cfa04aaf84c491",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "b89f6d59427368e17f5ad11f325388723de3f31c21424714b01f83aac0849e0b"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "84e98ab83e3b8690a8c890d813410bf7382dfd1dd5986006e48fb2e166cf4178"
  },
  "adapter": "embedded",
  "status": "discharged",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "accepted-controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261226-01/report.json",
    "sha256": "0ae30bf76de342dc6fc37024342026984671382f2d97c4869ac37244dc37fde9"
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
  "verified_at": "2026-12-26T20:27:27Z",
  "pending": [],
  "accepted_by": "jltatbeach",
  "approval_ref": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/1533#pullrequestreview-6516887109",
  "previous_ledger": {
    "commit": "ad26fe7c3e26670bf24e255064cfa04aaf84c491",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-bin-casper-replay-pressure-rs.md",
    "sha256": "5b8f7d43eddc5878e8665e318cdcc8944b9538cb9eae2ef17e7237c1ae3354fb"
  },
  "verification_id": "b2e6c79d-7e96-4b92-a7a7-c39cd58d3611",
  "inputs": {
    "artifact": "scripts/casper-soak/src/bin/casper-replay-pressure.rs",
    "source_sha256": "b89f6d59427368e17f5ad11f325388723de3f31c21424714b01f83aac0849e0b",
    "claim": {
      "path": "docs/claims/casper-soak-replay-pressure.md",
      "sha256": "84e98ab83e3b8690a8c890d813410bf7382dfd1dd5986006e48fb2e166cf4178"
    }
  },
  "evidence_files": {
    "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261226-01/report.json": "0ae30bf76de342dc6fc37024342026984671382f2d97c4869ac37244dc37fde9"
  }
}
```
