# DAG insert Rocq gate

```yaml
claim_id: CLAIM-DAG-INSERT-PROOF-GATE-001
status: discharged
artifacts:
  - scripts/ci/check-formal-invariants.sh
```

The [Rocq runner](../../scripts/ci/check-formal-invariants.sh) checks the DAG insert sources for prohibited declarations. It compiles the project, kernel-checks the exported module, and requires closed assumptions for all eight named theorems.

The [construction report](../cbc-evidence/runs/dag-insert-construction-20261128-01/report.json) records the full runner result and the refusal controls for a prohibited declaration and an open assumption.
