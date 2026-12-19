# Merge-recovery soak workflow: CbC review of the staged merge

The staged merge of `e06e81fa` and `0c9f0d29` has workflow SHA-256 `3a6eca1f083eeaf011f421121c39a8dbd5e27f797bf17db4e9900366ac434fd8`. The incoming change replaces the segment's GitHub-token checkpoint dispatch with an OCI function call and updates the workflow input and Pages artifact action. The campaign admission and soak-runner steps outside that wiring are unchanged by this merge.

## Completed checks

The [soak-cleanup verification report](runs/soak-cleanup-20261214-02/report.json) binds the current workflow and segment-action hashes. The existing signed set approval for that report matches the current manifest. With the repository's pinned public signer list configured as local trust, `cbc status` reports `CLAIM-SOAK-CLEANUP-001` discharged for both files.

The four local release-gate commands in the [test-script report](../../cbc-evidence/soak-gate-test-merge-20261215.md) passed. They cover the new checkpoint-dispatch fixture and workflow wiring.

The [campaign gate](runs/casper-campaign-merge-20261215/report.json) ran against a [source inventory](runs/casper-campaign-merge-20261215/source-before.sha256) that remained unchanged through the run. It used the verifier JAR pinned in the campaign plan and exited 0. The [model report](runs/casper-campaign-merge-20261215/models/report.json) records one clean TLC configuration and five expected-violation configurations, all with their required exits. Controller fixtures, three Rust model-runner regressions, reservation checks, and 133 planner checks also passed. The gate report still says `claim_discharge: pending`, `binding: pending`, and `soak: pending`.

## Remaining claim work

| Claim | Current status | Required evidence that is still missing |
| --- | --- | --- |
| [Campaign execution](../../claims/casper-campaign-execution.md) | Pending | Source-bound review and acceptance of the full campaign controller and workflow, qualified workload and deployed provider conditions, and live campaign evidence. Local provider fixtures do not establish these conditions. |
| [Soak harness](../../claims/casper-soak-harness.md) | Pending | Approved baseline profiles and terminal outcomes, the linked-claim audit, and merged-runtime evidence required by the claim's task checklist. Local fixtures do not establish a live soak. |

The [binding acceptance](../../Glossary.md#binding-acceptance) already recorded for soak cleanup does not accept these two claims. Neither claim has a waiver. Their workflow ledger records remain pending against the current source. The full strict CbC diff gate therefore retains one workflow gap.

| File | SHA-256 |
| --- | --- |
| `.github/workflows/merge-recovery-soak.yml` | `3a6eca1f083eeaf011f421121c39a8dbd5e27f797bf17db4e9900366ac434fd8` |
| `.github/actions/soak-segment/action.yml` | `056945960b212be2f0855f7355aa2743df1468d01c555ccbfba50a282c3a42e3` |
| `docs/claims/casper-campaign-execution.md` | `1574f70fc5b1f432b7bf1fa98a6deca125d3221e3b29864686a42da70a2b31bb` |
| `docs/claims/casper-soak-harness.md` | `92c82d3eb42331aa2fda2e6c53dd4b74dd3a1cd166855dd0c2db4b38cdbbda2c` |
