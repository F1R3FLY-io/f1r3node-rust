---
status: ratified
ratification: https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6133298759
cross_references:
  - purpose: evidence
    repository: https://github.com/F1R3FLY-io/system-integration
    checkout: ../../../system-integration
    revision: 54f89b684fb64aa0357e23d266d734782f17cb62
    path: integration-tests/test/tests/custom/test_capacity.py
    url: https://github.com/F1R3FLY-io/system-integration/blob/54f89b684fb64aa0357e23d266d734782f17cb62/integration-tests/test/tests/custom/test_capacity.py
  - purpose: evidence
    repository: https://github.com/F1R3FLY-io/system-integration
    checkout: ../../../system-integration
    revision: 54f89b684fb64aa0357e23d266d734782f17cb62
    path: integration-tests/test/infra/workloads.py
    url: https://github.com/F1R3FLY-io/system-integration/blob/54f89b684fb64aa0357e23d266d734782f17cb62/integration-tests/test/infra/workloads.py
  - purpose: evidence
    repository: https://github.com/F1R3FLY-io/system-integration
    checkout: ../../../system-integration
    revision: 54f89b684fb64aa0357e23d266d734782f17cb62
    path: conf/rust.conf
    url: https://github.com/F1R3FLY-io/system-integration/blob/54f89b684fb64aa0357e23d266d734782f17cb62/conf/rust.conf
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
The 60-hour soak that gates a `ca-release` tag keeps its current criteria.
See [soak gates](../ci.md#soak-gates).

## Status

The maintainer ratified this design on 2026-12-01 ([review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6133298759)).
The branch `ca/feature-protocol-7-replay-pressure-soak` targets `ca-canary`.
It merges after [PR #1118](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1118).
Before the merge, the maintainer back-merges and runs `ca-sync`.

## Roles and pins

| Role | Revision | Configuration |
| --- | --- | --- |
| Accounting candidate | The `ca-canary` commit that contains PR #1118, pinned at the run | Fresh genesis, `protocol-version = 7` through a candidate-only overlay |
| Regular-train baseline | The `master` head, pinned at the run | The stock suite configuration |
| Integration suite | system-integration `54f89b68` | The same revision for both roles |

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
The candidate run therefore uses a candidate-only overlay of `conf/rust.conf` that sets `protocol-version = 7`.
The run keeps the overlay and its digest with the evidence.
The baseline uses the stock configuration.

The run uses fresh data directories and a separate test shard.
The ceremony master and the genesis validators use the same configuration, bonds, and funded wallets.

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
A failed smoke stays in the evidence as a non-passing candidate result.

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
A separate scaling ramp runs both roles at a sequence of n values.
The ramp follows these rules:

- The ramp has at least 4 values of n.
- The largest value is at least 8 times the smallest value.
- Each step runs for 15 minutes and collects samples on every required node.
- Both roles use the same n values, workload mix, seed, and topology within one provider pair.

The run controls the deploy rate, not n.
The value of n for each block is a measurement.
The fit uses the n that the run records for each block, not the rate of the step.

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
| A-LIN | `v6.linearizer.alin-holds` and `finalizer.commit.alin-violations` on the candidate |
| Scaling time | For each linearization step that emits blocks: n, and the time of the step (`v6.linearizer.advance.time`) on the candidate. For each merge: n, and the sum of `dag.merge.branches.time`, `dag.merge.conflicts-map.time`, and `dag.merge.rejection-options.time` on the baseline. |

The timer `v6.linearizer.advance.time` measures one linearization step.
It starts immediately before `Linearizer::advance` and stops after the last block of the step is emitted.
It does not include replay or execution.

`Linearizer::advance` alone reads only DAG metadata, so its time does not grow with the number of deploys.
One step can emit more than one block, so the sample unit is the emitting step, not the block.
Each emitting step also writes one `linearized blocks` log line with n, the elapsed time, and the hashes of the emitted blocks.
The profile pairs n with the time from that line.
The timer goes in the same `ca/` pull request as the A-LIN counter registration.

A missing sample is unknown.
It never becomes zero latency, zero work, or a passing value.
This follows `MissingIsUnknown` in the [harness claim](../claims/casper-soak-harness.md).

### A-LIN

The qualification target is zero increases in both counters over the measured window while the LFB advances.
The run keeps the samples and deltas for each counter on each required node.
Each sample records the node identity, the sample count, and the timestamp.
Restarts and counter resets stay visible.

The counters increase only when their event occurs.
A clean node can therefore omit both series.
The preflight must show actual samples for each required series.

A separate node change on `ca-canary` registers both counters with the value 0 when the node starts.
That change goes in its own `ca/` pull request from `ca-canary`.
The profile does not infer a zero from a missing series.
Until that change merges, a clean candidate cannot qualify.
On the baseline, the A-LIN verdict is not applicable.

## Verdicts

The profile reports Docker and subprocess pairs separately.
It uses these outcomes:

| Outcome | Condition |
| --- | --- |
| `blocked` | A wrong or unavailable startup identity, a failed genesis ceremony, or a failed setup smoke |
| `incomplete` | A launched run without a required observation |
| `non-passing` | An observed product failure, an A-LIN event, or a candidate liveness failure |
| `comparison` | Both roles have valid evidence. A baseline failure under the common workload is a comparison result. |
| `qualified` | The candidate passes the setup smoke, the identity checks, and the A-LIN target with full coverage |

A Protocol 6 diagnostic cannot give a Protocol 7 verdict.
A local subprocess run gives evidence for the subprocess provider only.

### Scaling verdict

The scaling verdict decides whether the candidate is better.
For each role and each provider, the run fits the slope of log(time) against log(n) over the scaling ramp.
The fit uses the measured n of each baseline block and of each candidate emitting step.
The scaling ramp section describes the measurement.
The candidate is better when all these conditions are true:

- The candidate slope is at most 1.2.
- The baseline slope is at least 1.8 under the same workload.
- The candidate is also `qualified`: no A-LIN event and no liveness failure.

A fixed cost for each block can make a quadratic curve look flatter at small n.
At the smallest n of the ramp, the median baseline merge time must be at least 5 times its median for blocks with no deploys.
If it is not, the ramp starts at a larger n.

A step without samples makes the scaling verdict `incomplete`.

## Implementation

The profile follows the structure of the existing campaign profiles in `scripts/casper-soak/src/profiles/`.
It adds these files:

- `scripts/casper-soak/src/profiles/replay_pressure.rs` with `identity`, `prepare`, `generate`, `collect`, and `classify`.
- A run adapter that supplies the candidate configuration overlay and the binary paths to the pinned suite.
- Tests for the identity, coverage, and verdict rules.
- A new profile claim under `docs/claims/`.

A separate `ca/` pull request from `ca-canary` changes the node:

- It registers `v6.linearizer.alin-holds` and `finalizer.commit.alin-violations` with the value 0 at node start.
- It adds the `v6.linearizer.advance.time` timer, with one sample for each emitting linearization step.

The new claim is under the existing harness contract.
The [harness claim](../claims/casper-soak-harness.md) supplies the identity, evidence completeness, and verdict rules.
The [version and phlo claim](../claims/casper-soak-version-phlo.md) and the [merge and accounting claim](../claims/casper-soak-merge-accounting.md) supply related interface contracts.
The profile source is CbC-mandatory, like the other profile sources.
See [CbC verification tiers](../cbc-verification-tiers.md).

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
