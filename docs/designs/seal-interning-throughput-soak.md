---
status: proposed
---

# Seal-Interning Throughput Soak

## Objective

Show the throughput effect of seal interning on a Protocol 7 shard.
Seal interning is the work in [PR #1322](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1322).
It memoizes seal attribution on the COMM path and interns vault addresses.
Its commits state that charges, stored bytes, and the execution record do not change.

This [soak profile](../Glossary.md#soak-profile) checks two results under one workload:

1. **Equivalence.** The change does not change any block that the shard produces or accepts.
2. **Gain.** The candidate does more work, or the same work in less time, than the baseline.

The [replay-pressure soak](replay-pressure-soak.md) compares Protocol 7 with the regular train.
This profile compares two Protocol 7 builds that differ only by the seal-interning commits.

## Status

This design is proposed and not ratified.
The decisions in [Open decisions](#open-decisions) need maintainer answers before implementation.
Implementation follows in [PR #1327](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1327) after ratification.

## Roles and pins

| Role | Revision | Configuration |
| --- | --- | --- |
| Candidate | The `ca/perf-seal-interning` head at the run | `protocol-version = 7` through the replay-pressure overlay |
| Baseline | The candidate head with the seal-interning commits reverted (see below) | The same overlay |
| Integration suite | The system-integration revision that the replay-pressure profile pins | The same revision for both roles |

The branch has two kinds of commits after its `ca-canary` merge base:

| Kind | Commits | Effect |
| --- | --- | --- |
| Performance | `9482dc11c7`, `e5e178df76`, `c1f93b1f3a` | Address interning and memoized seal attribution |
| Behavior | `6012d3a2c2`, `f02749d88c` | The PoSV6 quarantine length and the join kind of signed and linear binds |
| Harness | `c57e8f29ac`, `4730ea43ed` | The L1 reducer runner, lock probes, and report |

The behavior commits change the genesis contract and the normalizer.
A baseline at the merge base would therefore differ in behavior, not only in speed.
The baseline is the candidate head with the three performance commits reverted.
The run plan records the revert commit and the binary digest of each role.

The run records the identity values of the replay-pressure profile for each role.
These are the node commit, the binary digests, the effective configuration and its digest, and the genesis hash.
A version string is not an identity.

## Run stages

```mermaid
flowchart TD
    P[Preflight: pins, revert check, overlay, genesis inputs] --> G[Fresh genesis ceremony]
    G --> I[Identity capture on every node]
    I --> S[Setup smoke]
    S --> R[Rate ramp on both roles: choose the shared rate]
    R --> F[Fixed-rate run: candidate]
    R --> B[Fixed-rate run: baseline]
    F --> X[Cross-build replay check]
    B --> X
    X --> V[Per-provider verdicts]
    G -- ceremony fails --> K[blocked]
    I -- wrong or missing identity --> K
    S -- setup does not settle --> K
```

The preflight, ceremony, identity capture, setup smoke, rate ramp, and fixed-rate phases are those of the replay-pressure profile.
This includes Amendment 3 of that design if the maintainer ratifies it.
The rate ramp, the phase durations, the seed, and the topology are the same for both roles in one provider pair.
The two roles of a pair run on the same host, one after the other.

The preflight also checks the revert.
The tree difference between the two roles must contain only the files of the three performance commits.

## Workload

The base workload is the replay-pressure workload: `test_capacity_ramp` with `CAPACITY_WORKLOAD=mix`.
Seal interning acts on COMM events that carry sealed names and vault transfers.
The workload mix must therefore include a kind that does many such COMM events in each deploy.

Decision D3 selects this kind.
The L1 sealed COMM forms from `4730ea43ed` give the shape.
Each kind must stay within the phlo limits of the Protocol 7 shard, as in the replay-pressure workload.

## Equivalence

The change must not change execution.
A different block on one build is a defect, not a performance difference.
The profile checks equivalence with a cross-build observer.

- In each fixed-rate run, the readonly node runs the binary of the other role.
- The observer validates every block that the validators produce.
- The observer must accept every block, with no replay mismatch and no invalid-block record.
- The LFB of the observer must follow the LFB of the validators to the end of the drain.

A replay mismatch, an invalid block, or an observer stall gives the outcome `non-passing`.
The reason names the role, the block hash, and the first different field when the node reports it.

The same seed on two shards does not give the same blocks, because timing changes the DAG.
The profile therefore does not compare block hashes between the two runs.

## Observations

The profile keeps the observations of the replay-pressure profile for work, retries, finalization, liveness, and A-LIN.
It adds these series on every required node:

| Group | Series |
| --- | --- |
| Replay time per deploy | `block.replay.phase.user-deploys.time` and `block.replay.phase.user-deploys.work` |
| Replay stages | `block.replay.runtime.execute.time`, `block.replay.runtime.lock-wait.time`, `block.processing.stage.replay.time` |
| Proposer time | `block-creator.compute-deploys-checkpoint.time`, `proposer.create.time` |
| Validation | `block.validation.time` |
| Cross-build check | Observer replay results, invalid-block records, and observer LFB height |

The `work` series records the number of user deploys in each replayed block.
The replay time per deploy is the sum of `user-deploys.time` over the window, divided by the sum of `user-deploys.work`.
The collector reads the histogram sums at the start and the end of the measured window.
It does not use samples from the warmup or the drain.

A missing series is unknown.
It never becomes zero time or a passing value.
This follows `MissingIsUnknown` in the [harness claim](../claims/casper-soak-harness.md).

### L1 reducer evidence

The harness commits add `scripts/bench/scaling/run-l1-sweep.sh` and `scaling_report`.
They measure the reducer alone over processor counts, with optional lock probes.
The profile keeps an L1 sweep for each role as supporting evidence.

- Both roles build `bench_par_scaling` from their own revision with the `scaling-probes` feature.
- Both sweeps use the same host, workloads, widths, depths, meters, and repetitions.
- The report gives the USL fit and the lock wait for each site.

The L1 sweep explains a node result. It does not give a verdict.
The L1 sweep needs Linux with `taskset` and `lscpu`.

## Verdicts

The profile reports Docker and subprocess pairs separately.
It uses the outcomes of the replay-pressure profile, with these changes:

| Outcome | Condition |
| --- | --- |
| `blocked` | As in the replay-pressure profile, or a revert check that fails |
| `incomplete` | A launched run without a required observation, or a window with fewer than the minimum replayed blocks of D4 |
| `non-passing` | A cross-build mismatch, an A-LIN event, or a candidate liveness failure |
| `comparison` | Both roles have valid evidence |
| `qualified` | The candidate passes identity, smoke, A-LIN, and the cross-build check with full coverage |

### Gain verdict

The gain verdict decides whether the candidate is faster.
The candidate is faster when all these conditions are true:

- The candidate is `qualified`.
- The sustained rate of the candidate is at least the sustained rate of the baseline.
- The ratio of the replay time per deploy, candidate over baseline, is below the limit of D2.
- The 95% bootstrap interval of that ratio is below 1.

The bootstrap resamples whole blocks within the measured window of each role.
The run reports the ratio, its interval, the block counts, and the same ratio for each replay stage.
It also reports the proposer and validation ratios. These ratios do not change the verdict.

## Implementation

The implementation follows the decision on D1.
Either choice adds these items:

- Identity, collection, and verdict code with tests for the revert check, coverage, and the gain verdict.
- A run adapter that builds both roles, starts the readonly node with the other binary, and runs the L1 sweep.
- A profile claim under `docs/claims/` under the existing [harness claim](../claims/casper-soak-harness.md).

The profile source is CbC-mandatory, like the other profile sources.
See [CbC verification tiers](../cbc-verification-tiers.md).

## CI and release routing

The profile needs no change under `.github/` or `.mergify.yml`.
If it needs a new workflow input, that change goes to `dev` first as a separate pull request.
Then it goes through promotion and `ca-sync`.
See [CI parity](../ci.md#ci-parity).

## Open decisions

1. **D1 Profile shape.** Option A: a new mode of the replay-pressure profile, with same-protocol roles. It reuses the ceremony, identity, smoke, ramp, and collector code. Option B: a separate profile module, checker, and claim. Proposed: option A.
2. **D2 Gain limit.** The largest ratio of replay time per deploy that counts as a gain. Proposed: 0.90, that is, at least 10% faster.
3. **D3 Workload kind.** The deploy kind that drives sealed COMM events at node level. Proposed: a `seal` kind in the capacity harness, with the shape of the L1 sealed COMM forms. This needs a system-integration change.
4. **D4 Minimum sample.** The smallest number of replayed blocks in each measured window. Proposed: 500 for each role on each provider.
5. **D5 Cross-build observer.** Option A: the readonly node runs the other binary in each run, as above. Option B: a separate replay of the recorded blocks after the run. Proposed: option A.
6. **D6 Baseline.** The candidate head with the three performance commits reverted, as above. The alternative is the `ca-canary` merge base, which also differs in behavior. Proposed: the revert.
