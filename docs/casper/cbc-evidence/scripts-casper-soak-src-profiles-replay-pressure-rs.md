# CbC Evidence: scripts/casper-soak/src/profiles/replay_pressure.rs

- **Status:** discharged
- **Adapter:** embedded
- **Commit:** ad26fe7c3e26670bf24e255064cfa04aaf84c491
- **Verified:** 2026-12-26T20:27:27Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/profiles/replay_pressure.rs",
    "id": "scripts-casper-soak-src-profiles-replay-pressure-rs",
    "commit": "ad26fe7c3e26670bf24e255064cfa04aaf84c491",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "a8645fb54952df0a9cdb870c4fd4ebd79c63efe5b747464b2a61149d6e0a09fb"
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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-profiles-replay-pressure-rs.md",
    "sha256": "b56175af98a28810971e965a36a61a92f203e62afadf01dbb76676bb81c6ef8e"
  },
  "verification_id": "7370fb56-2b04-456f-a706-dbe2de29eae1",
  "inputs": {
    "artifact": "scripts/casper-soak/src/profiles/replay_pressure.rs",
    "source_sha256": "a8645fb54952df0a9cdb870c4fd4ebd79c63efe5b747464b2a61149d6e0a09fb",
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
