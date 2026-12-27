# Cost accounting telemetry charts on the soak dashboard

Status: the maintainer approved this design on 2026-12-12, with the three open decisions as proposed.

## Purpose

The [cost accounting](../Glossary.md#cost-accounting) release train adds node metrics that `dev` and `master` do not have.
The soak dashboard shows none of them.
This design adds two charts that show the cost of the accounting and its conservation result.

## Scope

The change adds two panels to each dashboard series.
The change does not add a gate, a threshold, or a column in the run table.
The change does not touch the integration harness in the system-integration repository.

## Source of the values

The soak runner already reads the `/metrics` endpoint of each node at each monitor snapshot.
`scrape_node_memory_timeseries` in `scripts/run-merge-recovery-soak.sh` does this for the memory gauges.
The same response body contains the cost accounting metrics when the node under test has them.

The runner will write one `SOAK_METRIC` line for each value to `cost-accounting-metrics.log` in the iteration directory.
`scripts/bench/collect-soak-metrics.sh` already reads `*.log` files in that directory.
The collector, the summary, and the aggregation need no code change.

## Metrics

The node exports the two time metrics as bucket histograms.
The smallest bucket is 1 ms, and one envelope is usually shorter than that.
A percentile from the buckets is thus not useful.
The runner calculates a mean from the `_sum` and `_count` series instead.

| Registry key | Node metric | Value of one sample |
| --- | --- | --- |
| `ca_envelope_mean_us` | `v6.envelope.time`, or `v7.envelope.time` after PR #1351 | Mean time for each envelope since the previous snapshot of that node, in microseconds |
| `ca_seal_attribution_mean_us` | `accounting.seal-attribution.time` | Mean seal attribution time for each envelope since the previous snapshot, in microseconds |
| `ca_conservation_audit_failures` | `v6.conservation.audit.failures` | Counter value of the node at the snapshot |
| `ca_conservation_audit_runs` | `v6.conservation.audit.runs` | Counter value of the node at the snapshot |

Each sample adds the `play` and `replay` phases together.
The runner keeps the previous `_sum` and `_count` of each node in a state file in the iteration directory.
A snapshot with no new envelopes writes no time sample.
A node without these metrics writes no line, so a soak of `dev` or `master` code records nothing.

The registry declares the keys with the `track` policy and no `max_abs` limit.
The time keys aggregate `p50`, `p95`, and `max`.
The counter keys aggregate `max`.

## Panels

| Panel | Series | Unit | Empty state |
| --- | --- | --- | --- |
| Cost accounting overhead | envelope p95, seal attribution p95 | µs for each envelope | "Awaiting the first cost accounting sample." |
| Conservation audit failures | failures, with the audit run count in the caption | failures on one node in one iteration | The same empty state. A zero badge shows when all values are 0. |

`accounting.seal-attribution.spans` and `finalizer.cursor.yields` get no panel.

## Affected files

| File | Change |
| --- | --- |
| `scripts/run-merge-recovery-soak.sh` | Write the `SOAK_METRIC` lines from the existing scrape |
| `scripts/bench/soak-metrics.json` | Declare the four keys |
| `scripts/soak-charts/src/main.rs` and its tests | Two panels |
| `.github/dashboard/index.html`, `.github/dashboard/preview.rs` | Two panels and sample data |
| `scripts/bench/test-run-merge-recovery-soak.sh` | Cover the new lines and the summary values |
| `docs/soak-benchmarks.md`, `docs/Glossary.md` | Describe the two panels and their terms |

## Cleanup claim

`scripts/run-merge-recovery-soak.sh` and its test are artifacts of `CLAIM-SOAK-CLEANUP-001`.
The change needs a new cleanup package and one signed set approval.
PR #1353 also rewrites the 25 cleanup ledgers.
Record the package for this branch after PR #1353 merges into `dev` and `dev` is merged into this branch.

## Assumptions and limits

- The scrape works only for the Docker provider, as it does today for the memory gauges.
- The fresh shard of each iteration starts its counters at 0.
- The panels stay empty on the `master` and `dev` series until those branches contain cost accounting code.
- The `ca-release` series exists only after PR #1353 merges. The panels apply to each series, so that series gets them without more work.
- The envelope metric is recorded only after PR #1351 merges into `ca-canary`.
- A mean hides rare slow envelopes. A later change can add the bucket counts if the mean is not sufficient.
- A node restart in an iteration resets the counters. The runner detects a reset when a count or a sum decreases, and it then uses the new values without the previous snapshot.
- The audit failure count and the audit run count are cumulative values of a node, not values for one snapshot. The iteration value is the maximum.
- The runner adds the `v6` and the `v7` envelope series. A node exports only one of them, because PR #1351 renames the metric.

## Approved decisions

1. Mean in microseconds from `_sum` and `_count`, as proposed, or a bucket percentile with millisecond resolution.
2. `play` and `replay` together, as proposed, or `replay` only.
3. No gate on conservation audit failures, as proposed, or a soak failure when the count is above 0.
