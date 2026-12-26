---
status: ratified
ratification: https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6133298759
cross_references:
  - purpose: evidence
    repository: https://github.com/F1R3FLY-io/system-integration
    checkout: ../../../system-integration
    revision: 407bf1ed5da795ffe20b4031a8a6f49fcdedc58b
    path: integration-tests/test/tests/custom/test_capacity.py
    url: https://github.com/F1R3FLY-io/system-integration/blob/407bf1ed5da795ffe20b4031a8a6f49fcdedc58b/integration-tests/test/tests/custom/test_capacity.py
  - purpose: evidence
    repository: https://github.com/F1R3FLY-io/system-integration
    checkout: ../../../system-integration
    revision: 407bf1ed5da795ffe20b4031a8a6f49fcdedc58b
    path: integration-tests/test/infra/workloads.py
    url: https://github.com/F1R3FLY-io/system-integration/blob/407bf1ed5da795ffe20b4031a8a6f49fcdedc58b/integration-tests/test/infra/workloads.py
  - purpose: evidence
    repository: https://github.com/F1R3FLY-io/system-integration
    checkout: ../../../system-integration
    revision: 407bf1ed5da795ffe20b4031a8a6f49fcdedc58b
    path: conf/rust.conf
    url: https://github.com/F1R3FLY-io/system-integration/blob/407bf1ed5da795ffe20b4031a8a6f49fcdedc58b/conf/rust.conf
---

# Protocol 7 Replay-Pressure Soak

## Objective

Compare the Protocol 7 accounting path with the regular release train under the same replay-pressure workload.
Qualify the Protocol 7 candidate for liveness and A-LIN under that load.
Report the work that each shard completed, so that a latency difference can be checked against the work done.

The paired run measures a difference between two pinned builds.

### The meaning of "better"

The maintainer decided on 2026-11-29 that "better" means asymptotic performance.
The A-LIN path of the candidate must scale as O(n).
The merge of the regular train scales as O(n²).
The value n is the number of deploys in the merge scope of each block.
For the candidate, n is the number of user deploys in the blocks that one linearization step emits.
The quadratic steps of the regular train are `branches` and `conflicts_map` (see the original analysis in [issue #24](https://github.com/F1R3FLY-io/f1r3node-rust/issues/24)).

Issue #24 closes when this comparison shows that the candidate is better.
[Issue #1213](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1213) tracks the comparison runs and their results.

The adaptive-execution soak in [PR #714](https://github.com/F1R3FLY-io/f1r3node-rust/pull/714) qualifies the controller across hardware tiers.
The 60-hour soak that gates a `ca-release` tag keeps its current criteria.
See [soak gates](../ci.md#soak-gates).

## Status

The maintainer ratified this design on 2026-12-01 ([review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6133298759)).
Amendment 1 changed the scaling rules on 2026-12-02 ([review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6142831051)).
Amendment 2 added the fit-quality checks on 2026-12-02 ([review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6142892225)).
Amendment 3 (proposed on 2026-12-09, not ratified) gives each run stage its own shard and evidence. See [Amendment 3](#amendment-3-proposed-2026-12-09).

Amendment 4 renamed the linearizer series on 2026-12-11. See [Amendment 4](#amendment-4-2026-12-11).

Track the paired measurements in [#1213](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1213).
Keep [#24](https://github.com/F1R3FLY-io/f1r3node-rust/issues/24) open until the comparison supports the scaling verdict and a maintainer accepts any flags.

## Roles and pins

| Role | Revision | Configuration |
| --- | --- | --- |
| Accounting candidate | A `ca-canary` commit with the Protocol 7 runtime from [PR #1118](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1118) and candidate telemetry from [PR #1234](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1234) | Fresh genesis, `protocol-version = 7` through a candidate-only overlay |
| Regular-train baseline | The stock `master` head after promotion brings in the merge samples from [PR #1236](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1236) | The stock suite configuration |
| Integration suite | system-integration `407bf1ed` | The same revision for both roles |

The run records these values for each role:

- The node commit, and the digests of the node and deploy-queue binaries or images.
- The effective configuration file and its digest.
- The genesis hash that the nodes adopt.
- The provider, the host, and the resource envelope.

A version string is not an identity.
A build from a source archive reports a version string that does not name its commit.
The binary digest is the identity.

The run plan pins the candidate and the baseline at the same time, before the rate ramps.
The pins do not change during a comparison.

## Run stages

```mermaid
flowchart TD
    P[Preflight: pins, config overlay, genesis inputs] --> G[Fresh genesis ceremony]
    G --> I[Identity capture on every node]
    I --> S[Setup smoke]
    S --> R[Rate ramp on both roles: choose the shared rate]
    R --> F[Fixed-rate run: candidate]
    R --> B[Fixed-rate run: baseline]
    R --> N[Scaling ramp over n: both roles]
    F --> V[Per-provider verdicts]
    B --> V
    N --> V
    G -- ceremony fails --> X[blocked]
    I -- wrong or missing identity --> X
    S -- setup does not settle --> X
```

### Preflight

The stock suite configuration selects Protocol 1.
The candidate overlay sets `protocol-version = 7` and `allow-pending-protocol = true` in `conf/rust.conf`.
The suite checks that `conf/standalone-dev.conf` has the same protocol. The runner applies both settings to that copy too.
The run keeps the overlay and its digest with the evidence.
The baseline uses the stock configuration.

The run uses fresh data directories and a separate test shard.
The ceremony master and the genesis validators use the same configuration, bonds, and funded wallets.

The run captures `INFO` events for `f1r3fly.v6` on the candidate and `f1r3fly.merge.sample` on the baseline.

### Identity capture

The run waits for HTTP 200 from `GET /api/ready` on each node.
Then it saves the `GET /api/status` response of each node.
On the candidate, every node must report `casperProtocolVersion = 7` and `accountingAuthorityVersion = 8`.
A null, missing, or different value blocks the candidate.
The `f1r3fly.v6` log line that names the Protocol 7 executor is supporting evidence only.

### Setup smoke

The setup smoke runs the workload setup without a measured phase.
It passes only when these conditions are all true:

- Every setup deploy reaches a terminal outcome.
- The LFB advances on every node.
- The required telemetry series have samples on every required node.

The ramp and the paired runs start only after the smoke passes.
A failed smoke stays in the evidence, and its outcome is `blocked`.

### Ramp and fixed rate

A rate ramp runs on each role.
Each ramp uses the steps of the capacity harness: 1, 2, 3, 4, 6, and 8 deploys per second.
Each step holds for 600 seconds.
The run keeps the pressure signals of each step with the evidence.

Pressure has the meaning of the capacity harness.
At the end of the step, the LFB spread, the depth from the tip to the LFB, or the block-ingest backlog still grows.
A step where the submitter falls behind its target rate is not valid.
A role sustains a valid step that ends without pressure.
The sustained rate of a role is its highest sustained step.
The shared rate is the lower of the two sustained rates.

Before the paired runs, the plan pins these values:

- The rate, the workload mix, and its parameters.
- The seed, the sender setup, and the retry rule.
- The phase durations and the total duration.
- The validator topology: four validators, one boot node, and one readonly node.

Both roles use the same values within one provider pair.

Each fixed-rate run has these phases:

| Phase | Duration |
| --- | --- |
| Warmup | 10 minutes |
| Measured window | 60 minutes |
| Drain | 10 minutes, or until finality passes every window that the run signed |

At the finalization p95 of 38 to 45 seconds that the regular soaks recorded, a 60-minute window has about 80 latency periods.

### Hosts

The two roles of a provider pair run on the same host, one after the other.
No other run uses that host while a pair runs.
The Docker pair and the subprocess pair can run on separate hosts at the same time.
The verdicts do not compare the two providers, so a difference between the hosts does not change a verdict.

### Scaling ramp over n

The rate ramp chooses one rate, so it cannot show how the time grows with n.
A separate scaling ramp runs both roles at a sequence of rates.
The run controls the deploy rate, not n.
The value of n for each sample is a measurement.

The ramp follows these rules:

- The steps use the rates of the capacity harness, from 1 deploy per second up to the shared rate.
- Each step runs for 15 minutes and collects samples on every required node.
- Both roles use the same rates, workload mix, seed, and topology within one provider pair.

A candidate sample is one emitting linearization step.
A baseline sample is one merge computation.
The fit uses the measured n of each sample, not the rate of the step.

The fit for a role needs a spread of measured n.
The positive n values must have at least 4 distinct values.
The largest positive n must be at least 8 times the smallest positive n.
If a role does not meet both conditions, its scaling verdict is `incomplete`.
Samples with n = 0 stay out of the fit.
On the baseline, they are the control for the fixed cost of each merge.

## Workload

The workload is the capacity harness `test_capacity_ramp` at the pinned suite, with `CAPACITY_WORKLOAD=mix` and `CAPACITY_RESUBMIT=1`.
Execution-heavy `call` deploys create the replay load.
`CAPACITY_CONTRACTS` sets the number of contracts.

The default mix does not include `payload`.
`CAPACITY_PAYLOAD_BYTES` has no effect unless the mix includes `payload`.
At the default size of 262,144 bytes, a `payload` deploy declares 27,214,400 phlo.
That is more than the default Protocol 7 demand cap of 5,845,811 phlo.

Each workload kind must stay within the limits of both shards.
The preflight compares each declared phlo limit with the live `maxPhloLimit` of both shards.
It compares each price with both `minPhloPrice` values.
The run keeps the effective policy and limits with the evidence.

## Observations

| Group | Fields |
| --- | --- |
| Work completed | Accepted, finalized, refused, abandoned, and expired counts for each phase. Per-deploy outcomes. Unsettled work. |
| Retries | Refusal attempts and resubmissions, separate from final deploy outcomes |
| Finalization | Finalization p95 in seconds for each phase, with sample count and interval |
| Liveness | LFB height for each node over time, stalls and their durations, drain and convergence results |
| Replay and execution work | The stage metrics that `scripts/bench/extend-issue24-metrics.sh` adds |
| A-LIN | `v7.linearizer.alin-holds` and `finalizer.commit.alin-violations` on the candidate |
| Scaling time | For each linearization step that emits blocks: n, and the time of the step (`v7.linearizer.advance.time`) on the candidate. For each merge computation: n, and the times of the `branches`, `conflicts_map`, and `rejection_options` stages on the baseline. |

The timer `v7.linearizer.advance.time` measures one linearization step.
It starts immediately before `Linearizer::advance` and stops after the last block of the step is emitted.
It does not include replay or execution.

`Linearizer::advance` alone reads only DAG metadata, so its time does not grow with the number of deploys.
One step can emit more than one block, so the sample unit is the emitting step, not the block.
Each emitting step also writes one `linearized blocks` log line with n, the elapsed time, and the hashes of the emitted blocks.
The profile pairs n with the time from that line.
PR #1234 adds the timer and registers the A-LIN counters.

Before PR #1236, `master` reports the three stage times in histograms and counts deploy chains in the merge debug lines.
PR #1236 adds one log line for each resolver pass of a merge computation.
The line has the target `f1r3fly.merge.sample`.
It gives n, the time of each of the three stages, the scope anchor hash, and the number of merged blocks.

Here n is the number of user deploys in the merge set that the resolver times.
That set is the merge scope without the chains that depend on late chains.
System deploys are not counted.

The change reaches `master` through promotion before the paired runs.
Until then, the baseline scaling verdict is `incomplete`.

Each resolver pass is one sample, also when the node computes the same scope again or retries the resolver in one merge.
The node does that work each time, so a repeated computation is not removed.
Different merges can have the same scope anchor and block count.
The collector therefore identifies a sample by its node and its position in the log.
A resubmitted deploy counts once in each merge scope that includes it.

A missing sample is unknown.
It never becomes zero latency, zero work, or a passing value.
This follows `MissingIsUnknown` in the [harness claim](../claims/casper-soak-harness.md).

### A-LIN

The qualification target is zero increases in both counters over the measured window while the LFB advances.
The run keeps the samples and deltas for each counter on each required node.
Each sample records the node identity, the sample count, and the timestamp.
Restarts and counter resets stay visible.

PR #1234 registers both counters with the value 0 when the node starts.
Each counter increases only when its event occurs.
The preflight must show actual samples for each required series.
The profile does not infer a zero from a missing series.
On the baseline, the A-LIN verdict is not applicable.

## Verdicts

The profile reports Docker and subprocess pairs separately.
It uses these outcomes:

| Outcome | Condition |
| --- | --- |
| `blocked` | A wrong or unavailable startup identity, a failed genesis ceremony, or a failed setup smoke |
| `incomplete` | A launched run without a required observation |
| `non-passing` | An observed product failure, an A-LIN event, or a candidate liveness failure |
| `comparison` | Both roles have valid evidence. A baseline product failure under the common workload is comparison evidence. It does not block the run. |
| `qualified` | The candidate passes the setup smoke, the identity checks, and the A-LIN target with full coverage |

A Protocol 6 diagnostic cannot give a Protocol 7 verdict.
A local subprocess run gives evidence for the subprocess provider only.

### Scaling verdict

The scaling verdict decides whether the candidate is better.
For each role and each provider, the run fits the slope of log(time) against log(n) over the scaling ramp.
The fit uses the samples and the spread rule of the scaling ramp section.
The baseline time of a sample is the sum of its three stage times.
The run also reports the slope of each stage.
The candidate is better when all these conditions are true:

- The candidate slope is at most 1.2.
- The baseline slope is at least 1.8 under the same workload.
- The candidate is also `qualified`: no A-LIN event and no liveness failure.

A fixed cost for each block can make a quadratic curve look flatter at small n.
At the smallest positive n of the ramp, the median baseline merge time must be at least 5 times its median for merges with n = 0.
If it is not, the fit starts at a larger n, and the spread rule applies again.
If the baseline has no samples with n = 0, the scaling verdict is `incomplete`.

A step without samples makes the scaling verdict `incomplete`.

### Fit quality

The fit range is the range after the fixed-cost rule, so it can start at a larger n than the ramp.
For each log-log fit, the run reports R², the sample count, and the range of measured n in the fit range.
If log(time) is constant, the run reports R² as undefined.
The run keeps each residual with its sample identifier, measured n, and rate step.
A reviewer uses these values to look for outliers and patterns in the residuals.

The primary fit keeps all eligible samples, outliers included, and supplies the verdict slope.
For each verdict slope, the run also does two sensitivity checks in the same fit range:

- It computes the slope again with each sample left out, one at a time.
- It computes the slope again with each rate step left out, one at a time.

For each check, the run reports the smallest and largest slopes and the samples or steps that give them.
The run flags each omission that changes whether the slope meets its limit or breaks the spread rule.

A flagged verdict stays in the report with its flags.
A flagged verdict that the candidate is better cannot close issue #24 alone.
A member of `@F1R3FLY-io/ci-maintainers` must review the flags and accept the verdict first.

## Implementation

The profile follows the structure of the existing campaign profiles in `scripts/casper-soak/src/profiles/`.
It adds these files:

- `scripts/casper-soak/src/profiles/replay_pressure.rs` with `identity`, `prepare`, `generate`, `collect`, and `classify`.
- A run adapter that supplies the candidate configuration overlay and the binary paths to the pinned suite.
- Tests for the identity, coverage, and verdict rules.
- A new profile claim under `docs/claims/`.

PR #1234 targets this design branch and adds the candidate telemetry.

- It registers `v7.linearizer.alin-holds` and `finalizer.commit.alin-violations` with the value 0 at node start.
- It adds the `v7.linearizer.advance.time` timer, with one sample for each emitting linearization step.

The runner checks the ancestry of both revisions for the telemetry changes in [Roles and pins](#roles-and-pins).

The new claim is under the existing harness contract.
The [harness claim](../claims/casper-soak-harness.md) supplies the identity, evidence completeness, and verdict rules.
The [version and phlo claim](../claims/casper-soak-version-phlo.md) and the [merge and accounting claim](../claims/casper-soak-merge-accounting.md) supply related interface contracts.
The profile source is CbC-mandatory, like the other profile sources.
See [CbC verification tiers](../cbc-verification-tiers.md).

### Local comparison

Run the [profile](../Glossary.md#soak-profile) from the repository root on a dedicated host.
Use a new output directory for each command.
The suite checkout must have the pinned commit, a matching `poetry.lock`, and a test environment in `.venv`.
Set `PYTEST_BIN` to select a different pytest executable.

```bash
bash scripts/casper-soak/run-replay-pressure.sh preflight subprocess ../system-integration target/replay-preflight
bash scripts/casper-soak/run-replay-pressure.sh smoke subprocess ../system-integration target/replay-smoke
bash scripts/casper-soak/run-replay-pressure.sh run subprocess ../system-integration target/replay-pair
```

`preflight` checks test discovery for both protocols without starting nodes.
`smoke` checks setup on both revisions.
`run` repeats setup before the ramps and fixed windows.
By default, the runner resolves local `ca-canary` and `origin/master` once per invocation.
Set `CANDIDATE_REF` and `BASELINE_REF` to the commit IDs in `pins.json` to repeat a pair.
The subprocess provider builds each source archive in its own Cargo target directory.
For the Docker pair, select `docker` and set `CANDIDATE_IMAGE` and `BASELINE_IMAGE` to the corresponding image references with `@sha256:` digests.
Verify the image provenance against each revision before the run.

Keep the output private. Each session retains the suite evidence, logs, pytest exit code, and a `raw.sha256` manifest.
The collector assigns identity records in filename order.
It reports the change in finalized height and counts retry errors separately from queue refusals.
It computes finalization latency for deploys submitted in the measured window.

The suite takes counter snapshots at readiness, step start, step end, and drain.
If the A-LIN counters change, the collector uses the timestamped node events to reconstruct the counter values at the start and end of the measured hour.
It counts events at the start and excludes events at the end. Setup, warmup, and drain events remain available for review.
A counter reset, missing measurement, or mismatch between event counts and counter values leaves the series incomplete.

The runner retains a failed capacity test when the suite reports a failed step, a stall during drain, a convergence failure, or a state problem.
A candidate failure gives a `non-passing` verdict. The report lists baseline failures separately.
If either ramp cannot supply a sustained rate, the runner classifies the available evidence and skips the fixed and scaling stages.
An unexplained pytest failure stops the run.
The scaling fit uses timed events inside each step. It excludes partial and catch-up steps on the candidate.
Missing samples leave the scaling verdict incomplete. The report identifies each affected role, node, and rate.
Check `status.json` for the failed stage or verdict and `report.json` for the slopes, spread, and sensitivity flags.
The runner does not close issues.

## CI and release routing

The profile needs no change under `.github/` or `.mergify.yml`.
If it needs a new workflow input or dispatch argument, that change goes to `dev` first, as a separate pull request.
Then it goes through promotion and `ca-sync`.
See [CI parity](../ci.md#ci-parity).

A `ca-item` soak can qualify the profile before promotion.
The 60-hour soak on the exact `ca-release` head still gates the tag.

## Results of the first runs

These runs were local subprocess runs.
They do not qualify any build.

| Run | Build | Result |
| --- | --- | --- |
| Protocol 6 diagnostic | `ca-canary` `7a684d9fd` | `blocked`: the four-validator Protocol 6 genesis ceremony does not complete on this base |
| Pre-merge Protocol 7 candidate | PR #1118 head `964d6df3a` | `blocked`: identity passed on the captured nodes, but workload setup did not settle |

The candidate result is reported on [PR #1118](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1118#issuecomment-7230998214).
The paired comparison waits for a candidate that passes the setup smoke.

## Decisions

Decided on 2026-11-29: the meaning of "better" (O(n) against O(n²)) and the value of n (deploys in the merge scope of each block).
[Issue #1213](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1213) records these decisions.

The maintainer selected these answers to the open decisions on 2026-12-01:

1. **Baseline.** The run pins the `master` head at the run, at the same time as the candidate.
2. **Shared rate.** Both roles run a rate ramp, and the shared rate is the lower sustained rate.
3. **Zero A-LIN samples.** A separate `ca/` pull request from `ca-canary` registers both counters with the value 0 at node start.
4. **Durations.** A 10-minute warmup, a 60-minute measured window, and a 10-minute drain for each fixed-rate run. Scaling steps of 15 minutes.
5. **Hosts.** The Docker pair and the subprocess pair can run on separate hosts at the same time. The roles of one pair share one host and run one after the other.
6. **Tracker.** EPIC-032 and US-016 in the task tracker.
7. **Scaling verdict.** At least 4 values of n and a span of at least 8 times. A candidate slope of at most 1.2 and a baseline slope of at least 1.8. The fit uses the measured n of each block. The smallest n must give a baseline merge time of at least 5 times its value for blocks with no deploys.

Ratified 2026-12-01 by jeffrey-l-turner. Proof: [approving review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6133298759).

### Amendment 1 (2026-12-02)

This amendment changes decision 7 and the rules that apply it.

1. **Sample unit.** A candidate sample is one emitting linearization step, not one block. One step can emit more than one block. A baseline sample is one merge computation.
2. **Baseline sample source.** A pull request into `dev` adds one log line for each merge computation, with n and the time of each stage. It reaches `master` through promotion before the paired runs.
3. **Spread rule.** The fit for a role needs at least 4 distinct positive measured n values, and the largest is at least 8 times the smallest. Otherwise the scaling verdict is `incomplete`. Samples with n = 0 stay out of the fit and are the baseline control.
4. **Setup smoke.** A failed setup smoke has the outcome `blocked`.

Ratified 2026-12-02 by jeffrey-l-turner. Proof: [ratifying review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6142831051).

### Amendment 2 (2026-12-02)

This amendment adds fit-quality checks to decision 7.

1. **Fit report.** Each log-log fit reports R², the sample count, the range of measured n, and each residual. The fit range is the range after the fixed-cost rule.
2. **Sensitivity checks.** The run computes each verdict slope again with each sample left out, and again with each rate step left out. It flags each omission that changes whether the slope meets its limit or breaks the spread rule.
3. **Flagged verdicts.** A flagged verdict stays in the report with its flags. A flagged verdict that the candidate is better closes issue #24 only after a member of `@F1R3FLY-io/ci-maintainers` reviews the flags and accepts the verdict.

Ratified 2026-12-02 by jeffrey-l-turner. Proof: [ratifying review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6142892225).

### Amendment 3 (proposed 2026-12-09)

This amendment changes the run stages and the evidence source. It is not ratified.

1. **Shard for each stage.** Each `test_capacity_ramp` session builds a new shard with a fresh genesis ceremony. The run therefore has one session, and one shard, for each role and each stage: `setup_smoke`, `rate_ramp`, `fixed_rate`, and `scaling_ramp`.
2. **Gates for each stage.** Each session has its own ceremony, identity, and smoke records. Each record names its stage. The identity of a node must match the genesis of the ceremony in the same session. A failed, missing, or wrong record in any session gives the outcome `blocked`. The reason names the role and the stage.
3. **Evidence source.** The suite at `407bf1ed` uses `CAPACITY_EVIDENCE_DIR` to save the ceremony, node identities, smoke result, node logs, and the `/metrics` text at each phase boundary.
4. **Baseline sample fields.** The `f1r3fly.merge.sample` line gives the stage times in seconds and the block count as `scope_blocks`. The record producer converts each time to whole nanoseconds, rounded to the nearest value, and records `scope_blocks` as `block_count`.

### Amendment 4 (2026-12-11)

This amendment renames two series. It changes no rule.

1. **Series names.** The series `v7.linearizer.alin-holds` and `v7.linearizer.advance.time` had the prefix `v6` before this amendment. The old prefix came from the name of the `casper/src/rust/v6` module. The series measure Protocol 7, and the node supports no protocol 6. The maintainer selected the new names on 2026-12-11.
2. **Profile.** The profile reads `v7.linearizer.alin-holds`. A record that names the old series counts as a missing observation.
3. **Records.** Records that were written before this amendment keep the old names.
