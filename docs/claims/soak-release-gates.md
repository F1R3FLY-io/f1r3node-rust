# Claim: Soak Release Gates

```yaml
claim_id: CLAIM-SOAK-RELEASE-GATE-001
status: pending
artifacts:
  - .github/scripts/report-soak-gate.sh
  - .github/scripts/ca-soak-dispatch.sh
  - .github/scripts/test-soak-gate.sh
  - .github/scripts/test-ca-soak-dispatch.sh
  - .github/workflows/ca-soak-dispatch.yml
  - .github/workflows/merge-recovery-soak.yml
tests:
  - .github/scripts/test-soak-gate.sh
  - .github/scripts/test-ca-soak-dispatch.sh
  - .github/scripts/test-soak-schedule-routing.sh
  - .github/scripts/check-workflow-invariants.sh
references:
  - docs/ci.md
  - .mergify.yml
  - .github/scripts/tag-ca-release.sh
  - .github/workflows/soak-checkpoint-publish.yml
  - .github/actions/soak-segment/action.yml
  - docs/cbc-evidence/github-scripts-report-soak-gate-sh.md
  - docs/cbc-evidence/github-scripts-ca-soak-dispatch-sh.md
  - docs/cbc-evidence/github-scripts-test-soak-gate-sh.md
  - docs/cbc-evidence/github-scripts-test-ca-soak-dispatch-sh.md
  - docs/cbc-evidence/github-workflows-ca-soak-dispatch-yml.md
```

## Claim

Earlier release reports used the identifier of the [formal CI gate](soak-formal-gate.md).
The release [claim](../Glossary.md#claim) now has a separate identifier. Historical approvals retain their original scope.
The release checks cover workflow routing. The [cleanup manifest](../casper/soak-cleanup.json) governs [cleanup admission](../Glossary.md#cleanup-admission) for the shared workflow.

This claim covers optional item soaks and required release soak results for the cost-accounting release train. Merges into `ca-canary` require no soak status or label. `just ca-tag` tags a `ca-release` commit only when it has a successful `Soak Gate (60h)` status.

**Gate result.** A gate run posts `Soak Gate (22h)` (gate `ca-item`) or `Soak Gate (60h)` (gate `ca-release`) on the commit that it soaked, and on no other commit. The status is success only when these four conditions are true:

- The soak job succeeded.
- The soak job reached its completion marker.
- The integration preflight passed.
- The soak verdict is `pass`.

A cancelled soak posts error, and every other result posts failure. A run never replaces the status of a newer run of the same commit.

**Label.** The `ca-soaked` label is added only after a successful `ca-item` result. The pull request must be open into `ca-canary`, and its head must still be the soaked commit. The script then reads the head again, and it removes the label if the head moved. A final `ca-item` result that is not a success removes `ca-soaked` when the head is still the soaked commit.

**Label events.** The `ca-soak` label removes `ca-soaked` before it starts a soak. A push to the pull request by an actor other than Mergify removes `ca-soak` and `ca-soaked`. It also cancels every queued or running soak of that pull request. A Mergify push only merges the base, and it keeps both labels.


**Soak identity.** A gate run soaks an exact commit SHA. It is a full soak of its span: 22 hours for `ca-item` and 60 hours for `ca-release`. It cannot be a canary, a preflight-only run, a run without the preflight, a window restart, a candidate soak, or a scheduled run. Its one restart after an infrastructure failure soaks a full new span.

**Isolation.** A gate run has the concurrency group of its pull request or of `ca-release`. A gate run and a `daily` or `weekend` run therefore never cancel each other. Its soak runner registers under a label of its own run, so its soak job runs only on the VM that the run launched. A gate run publishes no dashboard series.

**Checkpoint progress.** A gate run checkpoint updates only the pending status of its own `Soak Gate` context on the soaked commit. The description gives the hours soaked, the iterations, and the failures. The status job refuses a gate that does not match the series: `ca-item` must be `daily`, and `ca-release` must be `weekend`. A checkpoint never posts a final state, and it never replaces the status of a newer run.

## Implementation surface

| Behavior | Location |
| --- | --- |
| Gate result and label | `.github/scripts/report-soak-gate.sh` (`pending`, `checkpoint`, and `final` modes, the newer-run check, the pull request head checks before and after the label add, the label removal after a failed result) |
| Label and cancellation events | `.github/scripts/ca-soak-dispatch.sh` (`labeled`, `synchronize`, `push`) |
| Event routing | `.github/workflows/ca-soak-dispatch.yml` |
| Gate input validation | `merge-recovery-soak.yml`, job `schedule_gate`, step `resolve` |
| Isolation | `merge-recovery-soak.yml`, the concurrency groups of `launch_runner` and `soak`, `SOAK_LABEL`, the `soak` runs-on, and the `perf_report` condition |
| Restart | `merge-recovery-soak.yml`, job `retry_within_window`, and the deadline of the final segment |
| Verdict | `merge-recovery-soak.yml`, step `verdict` and the `soak` output `verdict` |
| Status jobs | `merge-recovery-soak.yml`, jobs `soak_gate_pending` and `soak_gate_finalize` |
| Checkpoint progress | `merge-recovery-soak.yml` (the `gate` inputs of the checkpoint segments), `.github/actions/soak-segment/action.yml` (step `Publish checkpoint`), and `soak-checkpoint-publish.yml` (the `publish` condition and job `gate_status`) |

## Checks

| Check | Command | Status |
| --- | --- | --- |
| Gate validation, isolation wiring, checkpoint progress and its wiring, gate result, label add and removal, head change during the label add, and newer-run rule | `bash .github/scripts/test-soak-gate.sh` | Green locally |
| Label and cancellation events, cancellation on every page and status, fork and base refusal, trigger and permission wiring | `bash .github/scripts/test-ca-soak-dispatch.sh` | Green locally |
| Daily and weekend routing unchanged | `bash .github/scripts/test-soak-schedule-routing.sh` | Green locally |
| Workflow security invariants | `bash .github/scripts/check-workflow-invariants.sh` | Green locally |

## Obligations

The maintainer accepted the previous claim scope. On 2026-11-10, the maintainer clarified that merges into `ca-canary` must not require a soak. This revision removes that requirement from the claim. Review of the revised claim remains pending. The two live-soak obligations stay open, so the soak tier stays pending.

| Obligation | Status |
| --- | --- |
| Review package with the hosted run of the script tests | Done. `docs/casper/cbc-evidence/runs/soak-release-gates-20261020-02/report.json` at `7d627df83` records the tested commit `d1d691d58` and CI run 39518782040. |
| Previous claim acceptance | Done. jltatbeach accepted the previous package on 2026-10-21 (PR #793, comment 6305076788). `docs/casper/cbc-evidence/runs/soak-release-gates-acceptance-20261021-01/report.json` records that acceptance. |
| Revised claim review | Pending. The revision removes the pre-merge canary soak requirement. |
| Checkpoint progress review | Pending. Gate runs now keep their checkpoints and report them on the pending `Soak Gate` status. |
| First live `ca-item` gate soak after this change reaches `master` | Pending. The dispatcher runs the soak from `master`, so no gate run can start before then. |
| First live `ca-release` gate soak | Pending. It needs the `ca-canary` and `ca-release` branches. |

A green fixture test does not show that a live soak, the Mergify queue, or GitHub event delivery behaves as stated.
