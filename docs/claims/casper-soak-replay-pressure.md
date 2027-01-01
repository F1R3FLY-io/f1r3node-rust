# Casper Replay-Pressure Profile Claim

```yaml
claim_id: CLAIM-CASPER-SOAK-009
status: discharged
adapter: embedded
scope: harness-profile
profile_implementation: capacity-evidence
decisions: [EPIC-032]
pre_run_tasks: [TASK-032-2, TASK-032-3]
run_tasks: [TASK-032-4]
artifacts:
  - scripts/casper-soak/src/profiles/replay_pressure.rs
  - scripts/casper-soak/src/bin/casper-replay-pressure.rs
  - scripts/casper-soak/tests/replay_pressure.rs
  - scripts/casper-soak/check-replay-pressure.sh
  - scripts/casper-soak/run-replay-pressure.sh
  - scripts/casper-soak/src/bin/replay_capture/mod.rs
refutation: controlled-fixtures-pass
construction: not-applicable
construction_assumptions: null
binding: passed
soak: pending
registry: standalone
```

## Scope

This [claim](../Glossary.md#claim) verifies the plan checks, the run adapter, the collector, and the classifier of the replay-pressure [soak profile](../Glossary.md#soak-profile).
The Rust node is the system under test. It is not a proof artifact.

The claim does not prove the node's consensus, merge, replay, or accounting implementation.
It does not show that the Protocol 7 candidate is better than the baseline.
Only a paired run under TASK-032-4 can give that result.

The [design](../designs/replay-pressure-soak.md) defines the roles, pins, run stages, observations, and verdicts.
Its decisions and both amendments of 2026-12-02 are the specification for this profile.

## Profile contract

The [common interface contract](../casper/design/soak-interface-contract.md) defines record types, correlation, and source bindings.
The [harness claim](./casper-soak-harness.md) defines provenance and the `MissingIsUnknown` rule.
This profile uses both without change.

The plan pins two roles: the candidate and the baseline.
Each role pins its node revision, node binary, deploy-queue binary, configuration, and, for Docker, its image digest.
The plan also pins the system-integration suite revision and the digest of its stock `conf/rust.conf`.

The candidate overlay sets `casper.genesis-block-data.protocol-version` to 7.
The evidence suite also requires `allow-pending-protocol = true` in that section.
The baseline configuration is the stock file.

The plan must match the ratified values:

- Rate ramp: 1, 2, 3, 4, 6, and 8 deploys per second, with 600-second steps.
- Fixed-rate run: a 600-second warmup, a 3600-second measured window, and a 600-second drain.
- Scaling ramp: 900-second steps at the rates up to the shared rate.
- Topology: four validators, one boot node, and one readonly node.
- Workload: `test_capacity_ramp` with the `mix` workload and resubmission.

A plan with other values is `invalid_input`.
A workload kind above a role's shard Phlo limit or below its minimum Phlo price blocks the run before launch.

## Outcomes

The classifier uses the outcomes of the design and the [scenario verdict](../Glossary.md#scenario-verdict) `invalid_input` of the contract.

| Outcome | Condition in the profile |
| --- | --- |
| `invalid_input` | A plan that differs from the pins, a fatal transport defect, an unsupported session stage, or a fixed run off the planned rate or phases |
| `blocked` | A blocked plan, or in any session: a failed or missing ceremony, a wrong or missing node identity, or a failed setup smoke |
| `incomplete` | A launched run without a required observation |
| `non-passing` | A candidate product failure or an A-LIN event |
| `comparison` | Both roles have valid evidence |

A baseline product failure stays in the report as comparison evidence.
It does not make the candidate non-passing.

The candidate qualification is separate from the outcome.
It is `qualified`, `incomplete`, or `non-passing`.
A missing A-LIN series or a missing candidate fixed run makes it `incomplete`.

## Rate ramp

A ramp step is valid when the submitter stays at its target rate.
A valid step without pressure is sustained.
The sustained rate of a role is the highest sustained step.
The shared rate is the lower sustained rate of the two roles.
A missing ramp step leaves the shared rate unknown, and the scaling verdict is then `incomplete`.

## Scaling verdict

The required nodes are the four validators and the readonly node.
Each scaling step needs samples from each required node.
A missing step sample on a required node makes the scaling verdict `incomplete`.

Each role gets a least-squares fit of log(time) on log(n):

- The baseline needs samples with n = 0 as its control. Without them, its verdict is `incomplete`.
- The fixed-cost rule starts the baseline fit at the smallest n with a median time of at least 5 times the n = 0 median.
- The spread rule needs at least 4 distinct positive n values in the fit range, and the largest is at least 8 times the smallest.
- The candidate slope limit is 1.2. The baseline slope limit is 1.8.

Each fit reports its slope, intercept, R², sample count, n range, and each residual.
R² is null when log(time) does not change.

The sensitivity checks fit each role again with each sample left out and with each rate step left out.
A check is flagged when an omission changes whether the slope meets its limit, breaks the spread rule, or leaves no fit.

The scaling verdict is `better` when the candidate is qualified and both slopes meet their limits.
A flagged `better` verdict sets `review_required`.
It closes issue #24 only after a member of `ci-maintainers` reviews the flags and accepts the verdict.

## Run adapter

The `adapter` subcommand prepares one role and one stage for the pinned suite.
It checks the stock configuration, both binaries, and the Docker image against the plan before it writes any file.

It writes a complete `rust.conf`, an `env.json` with the `F1R3FLY_*` binary paths and the `CAPACITY_*` settings, and an `adapter.json` record.
The suite reads `conf/rust.conf` from its checkout.
Each role therefore needs its own suite checkout at the pinned revision.

Each role has one session, and one shard, for each of the stages `setup_smoke`, `rate_ramp`, `fixed_rate`, and `scaling_ramp`.
Each ceremony, identity, and smoke record names its stage.
The profile checks each node identity against the genesis of the ceremony in the same session.
This rule follows the proposed Amendment 3 of the [design](../designs/replay-pressure-soak.md#amendment-3-proposed-2026-12-09).

The [local runner](../designs/replay-pressure-soak.md#local-comparison) pins suite revision `407bf1ed` for evidence collection.
The `capture` subcommand checks the adapter, ceremony, identities, and smoke evidence for each session.
It converts the capacity rows, deploy records, A-LIN counters, and timed log events into observations for the existing classifier.
The earlier suite pin remains valid for legacy plans and the seal-interning mode.

## Seal-interning mode

The [seal-interning design](../designs/seal-interning-throughput-soak.md) adds a same-protocol mode to this profile.
The plan selects the mode with `"mode": "seal-interning"`.

- Both roles use the same Protocol 7 overlay and the labels for protocol 7 and accounting authority 8.
- The baseline revision is the revert commit, and the revert covers exactly the three performance commits.
- The workload contains the `seal` kind. The plan has no scaling ramp.
- A changed file outside the performance files, or an empty revert, blocks the run before launch.
- The sessions are `setup_smoke`, `rate_ramp`, and `fixed_rate`.
- In the `fixed_rate` session, the readonly node runs the binary of the other role.
- A-LIN applies to both roles. A baseline A-LIN event is a baseline failure.
- Each role needs one `cross_build` record from the readonly node. A replay mismatch, an invalid block, or an observer stall is a product failure.
- Each role needs `replay_block` records from every validator and at least 500 distinct blocks. Otherwise the run is `incomplete`.

The gain verdict is `faster` when the candidate is qualified and these conditions are true:

- The seal-attribution time per deploy, candidate over baseline, is at most 1/15.
- The upper end of the 95% bootstrap interval of that ratio is at most 1/15.
- The envelope time per deploy, candidate over baseline, is at most 1.
- The sustained rate of the candidate is at least the sustained rate of the baseline.

The bootstrap resamples whole blocks with a generator that the plan seed selects, so a run gives the same interval each time.
The run adapter does not support this mode yet. TASK-032-9 adds that support.

## Controlled implementation

The standalone `casper-replay-pressure` binary calls the profile plan checks, the generator, the collector, and the classifier.

The 38 fixture tests use synthetic transcripts with known slopes and known gains.
They cover:

- A complete pair with a `better` verdict, R² of 1, and no flags.
- Eight synthetic capacity sessions, missing counter evidence, an incorrect hold time, and exclusions at the scaling window boundary.
- Numeric finality changes, retry errors, reproducible identity order, and a pytest failure without a capacity failure.
- A candidate stall, a failed baseline convergence check, an interrupted ramp, and a missing scaling log.
- A-LIN events at the measurement boundaries and counter increases without matching events.
- The report binding of the profile identity, the plan digest, and the retained sources.
- Plan values that differ from the ratified pins, and a changed profile digest.
- A workload above a shard limit, a wrong or missing identity, a failed ceremony, and a failed smoke.
- A genesis mismatch in one session, a missing session, and an unsupported session stage.
- The shared rate, an invalid step, and a missing step.
- A fixed run at a different rate or with different phases.
- An A-LIN increase, a missing A-LIN series, and a baseline A-LIN record.
- Baseline and candidate product failures.
- A missing node sample, missing zero-n controls, the fixed-cost rule, and a narrow spread.
- A constant log(time), and an omission that crosses the baseline limit and flags a `better` verdict.
- Transport defects: a conflicting copy, a different run ID, a sequence regression, and a repeated position.
- The overlay, the adapter, and the fit, spread, and limit functions.
- In the seal-interning mode: a pair with a 20-times gain, the revert plan values, a revert outside the performance files, and an empty revert.
- In the seal-interning mode: an observer that runs the wrong build, a cross-build mismatch, an observer stall, and a missing cross-build record.
- In the seal-interning mode: fewer than 500 replayed blocks, a validator without blocks, a gain below 15 times, a slower replay, and a higher baseline rate.
- In the seal-interning mode: a baseline A-LIN event, observations of the other mode, and a deterministic bootstrap.

`check-replay-pressure.sh` runs these tests in release mode.
It also checks the profile identity against the source digests and confirms that no source changed during the check.

## Refutation without a model

This claim has no TLA+ model.
On 2026-12-09, the user chose the design scope with a check script and no model.
The [refutation](../Glossary.md#refutation) tier is therefore `controlled-fixtures-pass`, not `bounded-safety-pass`.
The fixtures show the classifier rules on the tested transcripts only.

The claim is not registered in `formal/tlaplus/casper_soak/verification-plan.jsonc`.
That file is an artifact of the discharged harness claim, and a change to it needs a new verification of that claim.
`check-casper-claims` therefore does not audit this claim.

## Verification review

The [current report](../casper/cbc-evidence/runs/casper-replay-pressure-20261226-02/report.json) records the controlled checks for six artifacts after the review fixes.
The [signed acceptance report](../casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261226-01/report.json) links the review to the source and evidence digests.
The [previous report](../casper/cbc-evidence/runs/casper-replay-pressure-20261211-01/report.json) covers the earlier four artifacts.

## Phase obligations

TASK-032-4 runs the paired comparison with a candidate that passes the setup smoke.
The run must record the pins in the plan, use the adapter for each role and stage, and keep the evidence for the `run` subcommand.

A correct harness can report a non-passing candidate.
Passing harness verification does not convert that result into a passing soak.

## Human acceptance

On 2026-12-26 (UTC), jltatbeach approved the [binding](../Glossary.md#binding) for all six artifacts in [PR #1533](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1533#pullrequestreview-6516887109) at revision `ad26fe7c3e`.
The signature covers the claim, the six sources, the six pending ledgers, and the review package `casper-replay-pressure-20261226-02`.
The 38 controlled tests cover evidence capture and classification. The decision to use a fresh shard for each stage remains open in issue #1532.

### Earlier reviews

On 2026-12-12 (UTC), jltatbeach accepted the bounded binding in a PR #1351 comment at revision `7ac21f8c87`:

> I accept the bounded replay-pressure harness binding of CLAIM-CASPER-SOAK-009, including the seal-interning mode and the v7 series names, as recorded in review package casper-replay-pressure-20261211-01 at 7ac21f8c87f1eb5f6d87b1dcd356a053e81239db.

jltatbeach also signed the acceptance payload with an SSH key in the `cbc-acceptance` namespace.
The payload binds this specification, the four artifacts, the four pending ledgers, and the review package `casper-replay-pressure-20261211-01`.
The [acceptance report](../casper/cbc-evidence/runs/casper-replay-pressure-acceptance-20261211-01/report.json) records the payload, the signature, and the digests after this metadata-only change.

The acceptance of 2026-12-11 in a PR #1327 comment applied to revision `f8d0faea03` and to package `casper-replay-pressure-acceptance-20261210-02`.
The profile then changed to read the series `v7.linearizer.alin-holds`.
The December 12 acceptance replaced the earlier acceptance for that revision.

## Limits of discharge

This discharge covers only the controlled harness binding.
Node correctness, the suite adapters, the system-integration seal deploy kind, live execution, and the paired comparison stay outside this discharge.
The soak stays `pending` until TASK-032-4.
