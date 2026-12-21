# Report capture model registration claim

```yaml
claim_id: CLAIM-REPORT-CAPTURE-REGISTRATION-001
status: discharged-pending-acceptance
artifacts:
  - scripts/ci/check-tla-invariants.sh
  - scripts/ci/test-check-tla-invariants.sh
  - scripts/ci/check-formal-invariants.sh
```

The [TLA+ gate](../../scripts/ci/check-tla-invariants.sh) must evaluate all six report capture configurations in both the full and pull request tiers. The positive configuration must complete with every invariant satisfied. Each negative control must report the invariant in the table.

| Configuration | Expected result |
| --- | --- |
| `ReportCapture.cfg` | All invariants hold |
| `LoggerFeedback.cfg` | `CoreEquivalent` fails |
| `DrainTouchesCore.cfg` | `CoreEquivalent` fails |
| `CaptureErrorAborts.cfg` | `CoreEquivalent` fails |
| `SubmitWithoutCheck.cfg` | `UsedReportMatchesBlock` fails |
| `CaptureSurvivesRetry.cfg` | `ReportFromAcceptedRun` fails |

The [gate fixture](../../scripts/ci/test-check-tla-invariants.sh) must check that both tiers include all six configurations.

The [Rocq runner](../../scripts/ci/check-formal-invariants.sh) must build and check the ReportCapture project. All five listed theorems must report closed assumptions. The source scan must fail on a prohibited declaration. Before the build, the runner must check the [source digest manifest](../cbc-evidence/runs/report-capture-20261217-01/sources.sha256) and fail when a listed file differs from its digest.

The [report capture evidence report](../../formal/tlaplus/report_capture/README.md) records the model results.

## Evidence

- The PR tier of the TLA+ gate passed 21 clean configurations and 112 negative controls, including the six report capture configurations.
- The gate fixture passed. It reported that all 112 negative controls classify exactly in both tiers.
- The full Rocq gate passed with the ReportCapture project and five closed theorems.
- A scratch `Admitted` declaration in `Capture.v` made the Rocq gate fail with a prohibited declaration error.
- The manifest check (`shasum -a 256 --check --quiet --strict`) passed on the committed sources. One added byte in `Capture.v` made it fail. The full Rocq gate with this check was not run locally; the pull request CI runs it.
- The input inventory of the formal gate (`scripts/ci/check-formal-gate.sh`) contains the source digest manifest. The gate test changes only the manifest and requires that the receipt is rejected. The test fails when the inventory does not contain the manifest.
- Merging `dev` added the `finalized_floor/MC_ParentStateCache` model branch next to the report capture branch in `check-tla-invariants.sh`. Both branches remain.
