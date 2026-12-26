# CbC Evidence: scripts/casper-soak/check-replay-pressure.sh

- **Status:** discharged
- **Adapter:** embedded
- **Commit:** ad26fe7c3e26670bf24e255064cfa04aaf84c491
- **Verified:** 2026-12-26T20:27:27Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/check-replay-pressure.sh",
    "id": "scripts-casper-soak-check-replay-pressure-sh",
    "commit": "ad26fe7c3e26670bf24e255064cfa04aaf84c491",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "e240516ef251a57dd7c3977735934993b34ea6062434e085d9842d1741201ff5"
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
    "sha256": "7a51d4324128cfdc3c3632265eacd74f0ca4aad35cdf82056c3e9685365dab8d"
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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-check-replay-pressure-sh.md",
    "sha256": "b36b569c3b8a7fe0560f5a47977ca678edbca1c7b4a5c99114cd12b74f4d430f"
  },
  "verification_id": "ba2a1b6b-4fe2-48cf-813a-6a2a2e194025",
  "inputs": {
    "artifact": "scripts/casper-soak/check-replay-pressure.sh",
    "source_sha256": "e240516ef251a57dd7c3977735934993b34ea6062434e085d9842d1741201ff5",
    "claim": {
      "path": "docs/claims/casper-soak-replay-pressure.md",
      "sha256": "84e98ab83e3b8690a8c890d813410bf7382dfd1dd5986006e48fb2e166cf4178"
    }
  },
  "evidence_files": {
    "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261226-01/report.json": "7a51d4324128cfdc3c3632265eacd74f0ca4aad35cdf82056c3e9685365dab8d"
  }
}
```
