# CbC Evidence: scripts/casper-soak/tests/replay_pressure.rs

The controlled fixtures pass at the per-session revision. The binding waits for a new human acceptance. Node correctness and live execution are outside this claim.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/tests/replay_pressure.rs",
    "id": "scripts-casper-soak-tests-replay-pressure-rs",
    "commit": "ba8fb77522e8ccefc2ceed0b4828e32731ad0f75",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "9c653b6c76b63a07b32bfdc94df7447497b4ca5750322d5f4a9a5259e26e1342"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "d66619fabe8d23c69fafcd8277b00801ab8e8c24bcab0463268d0479a1a4eb5d"
  },
  "adapter": "embedded",
  "status": "pending",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "controlled-fixtures-awaiting-binding-review",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261210-01/report.json",
    "sha256": "372d5c2b382cf85f5649cab6880ec85131d5d518a5f05c04369f2395a1831740"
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
  "verified_at": "2026-12-10T22:42:09Z",
  "pending": [
    "human-binding-acceptance"
  ],
  "previous_ledger": {
    "commit": "ba8fb77522e8ccefc2ceed0b4828e32731ad0f75",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-tests-replay-pressure-rs.md",
    "sha256": "28459bfd607dfa106675ee541f76a09e1e974d79f80741dd5dfb83197100db6c"
  }
}
```
