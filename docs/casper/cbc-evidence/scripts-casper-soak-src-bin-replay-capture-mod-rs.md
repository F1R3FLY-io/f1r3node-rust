# CbC Evidence: scripts/casper-soak/src/bin/replay_capture/mod.rs

- **Status:** discharged
- **Adapter:** embedded
- **Commit:** ad26fe7c3e26670bf24e255064cfa04aaf84c491
- **Verified:** 2026-12-26T20:27:27Z

Claim:

> docs/claims/casper-soak-replay-pressure.md

```json
{
  "artifact": {
    "path": "scripts/casper-soak/src/bin/replay_capture/mod.rs",
    "id": "scripts-casper-soak-src-bin-replay-capture-mod-rs",
    "commit": "ad26fe7c3e26670bf24e255064cfa04aaf84c491",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "8251214437bb2c12871e4451af966a9eea4d11c7e05118560a8adaf3659316b5"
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
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-bin-replay-capture-mod-rs.md",
    "sha256": "defc1a84ab324e06b9f91ec8f7f102031d8c9946aa8ba91b0843fe0614e1b71a"
  },
  "verification_id": "fcbdf2d8-30e6-44da-8022-e10bd4110119",
  "inputs": {
    "artifact": "scripts/casper-soak/src/bin/replay_capture/mod.rs",
    "source_sha256": "8251214437bb2c12871e4451af966a9eea4d11c7e05118560a8adaf3659316b5",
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
