# CbC Evidence: scripts/casper-soak/src/bin/casper-replay-pressure.rs

jltatbeach accepted this bounded binding in PR #1327 comment 7619265061 and signed the corrected acceptance payload. Node correctness and live execution are outside this discharge.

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
    "docs/claims/casper-soak-replay-pressure.md": "7242d110c4a3d9ede91c7bf0ae885a3ce95ad2d90c9de8692f74771d903f4b07"
  },
  "adapter": "embedded",
  "status": "discharged",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "accepted-controlled-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261210-02/report.json",
    "sha256": "13b20debdb1b535fbf3e3f227a7338c585f989eb66405d7042cb6eb0859b00d0"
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
  "verified_at": "2026-12-11T12:00:02Z",
  "pending": [],
  "accepted_by": "jltatbeach",
  "previous_ledger": {
    "commit": "bf5f1ebb7ae72f5698ea354e429697c452d52e50",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-src-bin-casper-replay-pressure-rs.md",
    "sha256": "47aa50edef43f47bc5e641762b9e9439145fb23ff59a081df802526ade500d3d"
  }
}
```
