# CbC Evidence: scripts/casper-soak/run-replay-pressure.sh

- **Status:** discharged
- **Adapter:** embedded
- **Commit:** ad26fe7c3e26670bf24e255064cfa04aaf84c491
- **Verified:** 2026-12-26T20:27:27Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/run-replay-pressure.sh",
    "id": "scripts-casper-soak-run-replay-pressure-sh",
    "commit": "ad26fe7c3e26670bf24e255064cfa04aaf84c491",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "ffb77a8096710d4b095aa785bf0b82f3b98fb19dc1225a6ab122cbcbc155124e"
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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-run-replay-pressure-sh.md",
    "sha256": "ad9f43ea60042a294bca3f76386c0ec11344a9e205e647e11b2e9328b39cc937"
  },
  "verification_id": "aa76b151-73e4-4172-ae20-e45193b27be1",
  "inputs": {
    "artifact": "scripts/casper-soak/run-replay-pressure.sh",
    "source_sha256": "ffb77a8096710d4b095aa785bf0b82f3b98fb19dc1225a6ab122cbcbc155124e",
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
