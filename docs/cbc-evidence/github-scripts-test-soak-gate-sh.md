# CbC Evidence: .github/scripts/test-soak-gate.sh

- **Status:** discharged
- **Adapter:** shell-regression
- **Commit:** e06e81fa
- **Verified:** 2026-12-15T17:18:28Z

Claim:

> docs/claims/soak-release-gates.md

```json
{
  "artifact": {
    "commit": "e06e81fa",
    "working_tree": true,
    "merge_head": "0c9f0d29",
    "path": ".github/scripts/test-soak-gate.sh"
  },
  "claim": "docs/claims/soak-release-gates.md",
  "adapter": "shell-regression",
  "status": "discharged",
  "scope": "changed-soak-gate-test-binding",
  "evidence": {
    "kind": "source-bound-script-tests",
    "ref": "docs/cbc-evidence/soak-gate-test-merge-20261215.md",
    "detail": "Four local gate and workflow fixture commands passed; live soak obligations remain pending"
  },
  "tiers": {
    "refutation": "not-claimed",
    "construction": "not-applicable",
    "binding": "passed"
  },
  "soak": "pending",
  "verified_at": "2026-12-15T17:18:28Z",
  "verification_id": "020a012f-7fef-4d7f-9724-b848174f942c",
  "inputs": {
    "artifact": ".github/scripts/test-soak-gate.sh",
    "source_sha256": "7c5fc1655a65fd21930c5802923d0a9311b6d670129176e2106abe63248e5a7d",
    "claim": {
      "path": "docs/claims/soak-release-gates.md",
      "sha256": "484316c05819799bd7b7ab1ba6818c7c445572e1e4aae7dc7c92d7caba978e79"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/soak-gate-test-merge-20261215.md": "139679759af7e4e68491d488d3ffbaac8d8b9fe28414c360b4e965617aeaf7f6"
  }
}
```
