# CbC Evidence: scripts/casper-soak/check-replay-pressure.sh

The controlled fixtures pass at the per-session revision. The binding waits for a new human acceptance. Node correctness and live execution are outside this claim.

```json
{
  "artifact": {
    "path": "scripts/casper-soak/check-replay-pressure.sh",
    "id": "scripts-casper-soak-check-replay-pressure-sh",
    "commit": "ac00ee223365f4ddc47b50191b23efbd645054ea",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "da8a397990fbd8bf0ebfd1d76c49786eae22a09ab21610c1bf9bd9d018cde587"
  },
  "claim": "docs/claims/casper-soak-replay-pressure.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-009"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-replay-pressure.md": "514cd94511e6f71a7032c84b39c59b8be14b4819618eb7302dd5e698d58ea28a"
  },
  "adapter": "embedded",
  "status": "pending",
  "scope": "controlled-replay-pressure-profile",
  "evidence": {
    "kind": "controlled-fixtures-awaiting-binding-review",
    "ref": "docs/casper/cbc-evidence/runs/casper-replay-pressure-20261209-02/report.json",
    "sha256": "bce3c496fbaf415efae3c000294bfb57a86310e5752444347dd4785e56615d2e"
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
  "verified_at": "2026-12-09T17:52:27Z",
  "pending": [
    "human-binding-acceptance"
  ],
  "previous_ledger": {
    "commit": "ac00ee223365f4ddc47b50191b23efbd645054ea",
    "path": "docs/casper/cbc-evidence/scripts-casper-soak-check-replay-pressure-sh.md",
    "sha256": "eba458d3a9612748c11afaaf88d91174d98b5cce26bd5d51c67202248aed9137"
  }
}
```
