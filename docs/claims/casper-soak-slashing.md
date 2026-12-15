# Casper Slashing Profile Claim

```yaml
claim_id: CLAIM-CASPER-SOAK-006
status: discharged
adapter: embedded
scope: harness-profile
profile_implementation: controlled-transcript
decisions: [D-09]
pre_merge_tasks: [TASK-017-9]
post_merge_tasks: [TASK-018-3, TASK-018-5]
artifacts:
  - scripts/casper-soak/src/profiles/slashing.rs
  - scripts/casper-soak/src/bin/casper-slashing.rs
  - scripts/casper-soak/tests/slashing.rs
  - scripts/casper-soak/check-slashing.sh
  - .github/workflows/casper-slashing.yml
  - formal/tlaplus/casper_soak/profiles/slashing/Slashing.tla
  - formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing.cfg
  - formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_order_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_epoch_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_authorization_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_committee_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/slashing/verification-plan.jsonc
  - formal/tlaplus/casper_soak/profiles/slashing/README.md
refutation: bounded-safety-pass
construction: not-applicable
construction_assumptions: null
binding: passed
soak: pending
```

## Scope

This claim verifies the profile generator, fault scheduling, collector, and verdict classifier. The Rust node is the system under test, not a proof artifact.

It does not prove the node's consensus, storage, cryptography, or accounting implementation. Product failures remain observations for separate node work.

## Profile contract

The [common interface contract](../casper/design/soak-interface-contract.md) defines record types, correlation, verdicts, and source bindings.

The request includes `parent_prestate_digest`, `epoch`, `rebond_epoch`, `scenario_family`, `evidence_fixture`, and `schedule`.

Each evidence descriptor pins `evidence_digest`, `invalid_hash_seed`, `offender`, `stake`, evidence epoch, invalid block hash, validator, sequence, and origin.

A separate pinned expectation defines authorization, recovery outcome, offender deduplication, and the expected seed. The harness compares these values without computing node authorization.

Required observations contain delivery receipts, evidence identity, parent pre-state reference, observed epoch, actual authorization, and recovery outcome.

A positive node transcript must match a reviewed truth-table row. Current synthetic fixtures verify comparison behavior, not node truth-table qualification.

Expected rejection of stale or forged evidence is a passing scenario, not a verifier counterexample.

Source expectations require positive stake, matching epochs, rebond protection, deterministic invalid-hash seeds, current evidence, and offender deduplication.

Inputs are the pinned scenario, expected fixture outcomes, candidate identities, deterministic seed, requested faults, and observed event transcript.

Outputs are coverage acknowledgments, correlated measurements, scenario verdicts, and immutable evidence references.

Pin the evidence scenario, offender identity, epoch, expected outcome, and candidate revision.

Record the actual delivery order, rebond event, restart, and observed authorization result.

Report differences from reviewed fixture expectations without granting slash authority or changing node policy.

## Scenario coverage

- Evidence arrival permutations and merge-lost slash scenarios.
- Same-key rebond, stale epochs, duplicate evidence, and forged-deploy scenarios.
- Missing dependencies and restart during evidence delivery.
- Committee exclusion after an epoch close (issue #1248). The committee must not contain a slashed offender or a member with stake 0.

Unavailable test interfaces produce a blocked scenario, not a passing result. Adding or repairing node interfaces is outside these epics.

## Formal controls and executable fixtures

| Property | Defect knob | Fixture ID | Required fixture result |
| --- | --- | --- | --- |
| EvidenceOrderRecorded | ReuseRequestedOrder | slashing_delivery_order | Request A then B, observe B then A. Retain observed order and report incomplete coverage of the requested order. |
| EpochCorrelationRequired | DropEpochIdentity | slashing_epoch_mismatch | Supply an observation from an unrelated epoch. Quarantine it and report `incomplete`. |
| AuthorizationMismatchReported | SuppressSlashMismatch | slashing_authorization_mismatch | Supply correlated evidence with authorization opposite to the pinned expectation. Expect `product_failure`. |
| CommitteeExclusionReported | IgnoreCommitteeExclusion | slashing_committee_exclusion | After an epoch close, supply a committee that contains the slashed offender with stake 0. Expect `product_failure`. |

A clean fixture uses a complete known transcript. Each negative control mutates profile handling, not the node, and must violate its named property.

TLC explores bounded scenario, event, and outcome states. Real harness fixtures must exercise the profile implementation with matching and mismatching transcripts.

Construction is not applicable under PR #433's harness approach. No Rocq theorem or node-code discharge is required by this claim.

The verified model bound is two scenarios and three observations per scenario. The executable bounds and auxiliary checks remain separate.

## Interface qualification and phase obligations

SI-DEPLOY and SI-QUERY do not qualify evidence delivery order or complete slash-authorization context. Generic process control cannot establish ordered protocol-message delivery.

TASK-017-9 checks synthetic qualification records for delivery receipts, parent pre-state, rebond identity, and epoch-bound authorization observations.

All live requests remain blocked. Actual node interface qualification belongs to TASK-017-12.

The family includes merge-lost slash, missing evidence, forged deploy, rebond, duplicate offender evidence, stale epochs, restart during delivery, and committee exclusion after an epoch close.

Rejection records alone do not authorize slashing. Reconstruction is supplementary, and node bisimilarity proofs remain external to this profile.

TASK-018-3 must adapt evidence encoding, delivery receipts, pre-state/epoch fields, authorization results, merge-rejected recovery observations, and epoch close receipts with committee snapshots.

Pre-merge work defines and verifies the profile against current supported interfaces and controlled transcripts.

After PR #216 merges, adapt the profile interfaces and rerun its model controls, fixtures, and approved soak scenarios with new identities.

A correct harness can report a failed product scenario. Passing harness verification does not convert that product failure into a passing soak.

The [profile guide](../../formal/tlaplus/casper_soak/profiles/slashing/README.md) defines schemas, bounds, and verification commands.

The [work log](../work-logs/task-017-9-slashing.md) records checks and closure. The bounded binding is accepted. The user ratified the workflow tag.

The [harness contract](./casper-soak-harness.md) defines provenance and outcome rules. Deferred policies still require separate approval before activation.

## Bounded binding acceptance

The user accepted Claim006's bounded binding on 2026-09-19:

> accepted for Claim006's bounded binding and go ahead with the assignement for 017-11 to the other agent

The [acceptance record](../casper/cbc-evidence/runs/casper-slashing-acceptance-20260919-01/report.json) binds the 12 unchanged reviewed artifacts, bounded model checks, and executable evidence.

Hosted run `35452747041` verified the same implementation. This acceptance does not establish node correctness or qualify a live adapter.

No policy activation, live campaign, or post-merge execution is authorized.

## Workflow tag ratification

The user ratified the workflow tag on 2026-09-19:

> 017-9 should now be closed out

The [`.gitattributes`](../../.gitattributes) file now marks `.github/workflows/casper-slashing.yml` as `cbc=mandatory` with high weight. The tag matches the four ratified profile workflows.

The [ratification record](../casper/cbc-evidence/runs/casper-slashing-ratification-20260919-01/report.json) binds this specification and the twelve reviewed sources after the decision. The acceptance record keeps its original bytes.

TASK-017-9 is complete. External evidence publication remains pending, and the soak tier remains pending.
