# Cost Accounting Release Soak Dashboard Series

## Status

The maintainer approved this design on 2026-12-11, with the two proposals in "Open decisions".

## Objective

Publish each [60h stability soak](../Glossary.md#60h-stability-soak) of the `ca-release` release train gate as a dashboard series.
The series shows the performance of the [cost accounting](../Glossary.md#cost-accounting) branches before they reach `master`.

The maintainer selected these requirements on 2026-12-11:

- The series slug is `ca-release`, and the dashboard address is `?series=ca-release`.
- A `ca-release` run is compared with the previous `ca-release` run, not with a `master` run.
- The series updates during a run, from the segment checkpoints.
- The top-level `README.md` shows a badge and one line of text for the series.
- The series is temporary. When the release train merges into `master`, the dashboard becomes one set of tabs again.

## Current behavior

A gate run of the soak workflow has `gate` set to `ca-item` or `ca-release`.
A `ca-release` run has the kind `weekend` and a 60 hour window, and it runs the benchmark segments.

- The aggregate step reads the baseline from `data/history.json`, the `master` series. The run verdict then feeds the `Soak Gate (60h)` status.
- The publish job and the checkpoint publish job do not run for a gate run. A gate run therefore publishes no series.
- The dashboard, the chart renderer, and the Pages workflow know two series, `weekend` and `daily`.

## Design

### Series identity

The schedule gate job gives two new outputs, `publish_series` and `publish_suffix`.
The name `series` is not used, because the workflow has a restart input with that name.

| Run | `publish_series` | `publish_suffix` |
| --- | --- | --- |
| Scheduled or manual 60h run | `weekend` | empty |
| Scheduled or manual 22h run | `daily` | `-daily` |
| Gate run `ca-release` | `ca-release` | `-ca-release` |
| Gate run `ca-item` | `daily` | `-daily` |

Each consumer selects its files from these outputs and no longer from `kind`.
The kind stays the source for the window length, the benchmark segments, and the concurrency group.
A `ca-item` gate run keeps its `dev` baseline, and its publish job does not run.

The report aggregator records the series as `run.series` in each summary and verdict.
The badge label and the dashboard repair script read this field.
A record without the field uses `run.kind`.

```mermaid
flowchart LR
    G[Gate run ca-release] --> A[Aggregate step]
    H[history-ca-release.json] -->|baseline| A
    A --> V[Run verdict]
    V --> S["Soak Gate (60h) status"]
    A --> P[Publish job]
    C[Segment checkpoints] --> K[Checkpoint publish job]
    P --> D[Pages data files with suffix -ca-release]
    K --> D
    D --> T[Dashboard tab ca-release]
    D --> B[README badge]
```

### Baseline and verdict

The aggregate step reads the baseline from the history file of the run series.
A `ca-release` run therefore uses `data/history-ca-release.json`.

This change alters the gate verdict of the release train:

- The first `ca-release` run has no baseline. Its verdict uses the absolute limits only.
- A later run is compared with the newest completed `ca-release` run that is not a restarted run.
- A `ca-release` run no longer fails because it differs from a `master` run.

### Publication

The publish job of `merge-recovery-soak.yml` runs for a `ca-release` gate run, and it does not run for a `ca-item` gate run.
The job carries all three series forward at each deploy, because a Pages deploy replaces the complete site.
The `ca-release` history has no length limit, as for the `weekend` series.

The publish job of `soak-checkpoint-publish.yml` runs for a `ca-release` gate run.
It replaces only the `latest-*` files of that series. The gate status job of that workflow does not change.

`soak-dashboard-pages.yml` carries the third series forward and accepts `ca-release` as a series to repair.
It also gives the third series a grey "no data" badge and an empty report until the first run.

### Dashboard, charts, and README

- `scripts/soak-charts` accepts `--series ca-release` and writes `charts-manifest-ca-release.json`.
- `.github/dashboard/index.html` gets a third tab, "Cost Accounting", with the hint "60h · ca-release".
- `README.md` gets the badge `soak · ca-release` from `data/badge-soak-ca-release.json`, and one line of text.
- `docs/soak-benchmarks.md` describes the third series.

This first change adds no chart for the seal series of PR #1351. Those series have data only after that change reaches the soaked branch.

### Verification and evidence

`.github/workflows/merge-recovery-soak.yml` is a cleanup artifact of `CLAIM-SOAK-CLEANUP-001`.
A change to it needs a new cleanup package and one signed set approval from the maintainer.
The package depends on the ledgers of PR #1352, so that pull request merges into `dev` first.

The change adds or extends these checks:

- the chart renderer test for the third series
- the dashboard restore test and the report aggregator test
- the gate test in `.github/scripts/test-soak-gate.sh`

The local preview, `scripts/preview-soak-dashboard.sh`, shows the third tab with sample data.

### Rollout

The gate soaks use the workflow from `master`.
The change therefore has an effect only after `dev` is promoted to `master`.
The `ca-*` branches need no change.

A weekend or daily soak that started before the promotion publishes from its original workflow revision.
That revision carries forward only the two older series, and a Pages deployment replaces the complete site.
Its last publication can thus remove the `ca-release` files and the tab.
Before the first `ca-release` dispatch, let each soak that started before the promotion complete its publication, or stop it.
If an older publisher removes the series, restore it with a manual dispatch of `soak-dashboard-pages.yml`.

### Baseline lookup

The workflow reads the series history five times at most before it gives up.
The verdict records the result as `baseline_lookup`: `found`, `bootstrap`, or `failed`.
A run is a bootstrap run only when the history has no eligible run or does not exist.
A failed lookup is not a bootstrap run.

For a release train gate soak of a `ca-*` branch, a failed lookup is a warning in the verdict and the report.
It does not fail that verdict.
The maintainer chose that warning on 2026-12-12, because a Pages failure must not discard a completed gate soak.
A reviewer of a gate result must read the warning: the gate then has no performance comparison.
For the scheduled and manual soaks of `master` and `dev`, a failed lookup fails the verdict.

## Unification

When the release train merges into `master`, the cost accounting code is the `master` code.
The dashboard then returns to the tabs `60h Stability` and `Dev Integration`.

The planned steps, in one later pull request and one manual dispatch:

1. A manual dispatch of `soak-dashboard-pages.yml` copies the `ca-release` files to the `weekend` files. The `ca-release` history becomes the 60h baseline.
2. The pull request removes the `ca-release` series from the workflows, the dashboard, the chart renderer, and `README.md`.
3. The next scheduled 60h run on `master` is compared with the last `ca-release` run.

The design keeps the three series in one table for each consumer, so step 2 removes one row from each table.

## Open decisions

The maintainer approved these two proposals on 2026-12-11.

1. The 22h tab at unification. No 22h cost accounting series exists, because a `ca-item` gate run belongs to one pull request and has no benchmark segments. The `daily` history stays, and the first `dev` run after the merge continues it.
2. The earlier `master` 60h history at unification. It moves to a file `data/history-pre-ca.json` that no tab reads.

## Limits

- This design does not change the `ca-item` gate.
- This design does not change the absolute limits of the verdict.
- No soak ran with this design. A human STE review of this document is pending.
