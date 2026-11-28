# Task 14600: Numeric merge epoch operations

Numeric merge operations now require the caller's `EventCodecEpoch`.
The previous implementation decoded current-layout bytes and generated unversioned event identities.
That combination did not match the existing epoch-bound history codec.
Task 14601 carries the adopted epoch through the production callers.

The numeric helpers use one epoch for added rows, retained base rows, random states, output identity, and output bytes.
The scalar datum encoder comes from the existing vector encoder's loop body.
The vector encoder still sorts the same complete rows and preserves duplicate rows.
The numeric arithmetic, authority merge, random-state ordering, and rejection rules remain unchanged.

The caller supplies authenticated context.
The byte layout does not identify the epoch and a wrong decoder does not necessarily reject every input.
These helpers do not infer an epoch from bytes, channel values, or merge rules.
The numeric predicate still returns false when its selected decoder fails.
The merge operation returns the existing typed history errors.

## Proof reuse

The immutable [checkpoint](../../formal/rocq/cost_accounted_rho/evidence/20261123-numeric-epoch-operations-r1/proof-reuse-before-rust.json) precedes the Rust edits.
It pins the production inputs and both existing models.
No new arithmetic, routing, or codec theorem was needed.

`EpochBoundHistoryIndex.v` matches the checked dependency in the task 14587 receipt.
Its routing and authenticated-read laws supply the caller premises for task 14601.
`NativeSourceEncoding.v` matches task 11449 progress 24932 and commit `4f1167bfa`.
That record reports compilation, 18 closed assumption checks, and kernel verification.
Its original target logs were removed during disk cleanup.
The checkpoint identifies this recorded evidence limit.

The [property map](../../formal/rocq/cost_accounted_rho/property-maps/NumericMergeEpochOperations.json) states each reused law's scope.
The models do not prove arbitrary Rust serializers or hash injectivity.
Historical host-work limits are outside this change.

## Behavioral coverage

Six generated properties use 64 cases each.
The byte oracle uses the existing model encoder and complete serialized source fields.
It does not rely on `Produce` equality, which compares only the identity hash.

| Property | Contract |
| --- | --- |
| `generated_numeric_epoch_scalar_and_leaf_bytes` | Exact scalar and sorted vector framing, duplicates, suffix behavior, and complete decoded fields. |
| `generated_numeric_epoch_output_matches_actual_event_constructor` | All epochs, both merge operations, output bytes, source identity, authority, and original random state. |
| `generated_numeric_epoch_retained_base_uses_exact_bytes` | Exact removal bytes determine whether base authority survives. |
| `generated_numeric_epoch_random_order_and_duplicates` | Input order and duplicate rows preserve the existing random-state result. |
| `generated_numeric_epoch_overfill_and_decode_refusal` | Cardinality refusal and malformed-input propagation use the selected decoder. |
| `generated_numeric_epoch_cost_layout_refusals` | Legacy rejects cost data, CostV1 rejects branch layout, and numeric merge rejects resource stacks. |

Existing ordinary fixtures now construct and encode explicit Legacy data.
Accounting fixtures construct and encode explicit CostV2 data.
The following native-communication control still creates fresh CostV1 sources from its payloads.
It does not reuse CostV2 event identities.
All existing accounting and arithmetic assertions remain.

The shared batch ran the complete numeric helper module:

```sh
cargo test --locked -p rholang --lib rust::interpreter::merging::rholang_merging_logic:: -- --test-threads=1
```

Task 14601 also retains the four existing `merge_number_channel_spec` cases.
Those cases previously failed at the rejected-deploy assertions.
Their failure receipt remains under task 14587 and is assigned to task 14588.
The numeric helper properties do not establish proposed-versus-validated CostV2 replay equality.

## Current result

Rust formatting and scoped whitespace checks passed.
The shared batch passed all 41 numeric helper tests on November 27, 2026.
All six generated epoch properties passed with 64 cases configured for each property.
The test harness reported no failures or ignored tests.

The immutable [Rust receipt](../../formal/rocq/cost_accounted_rho/evidence/20261123-numeric-epoch-operations-r1/rust-r1-check-1.json) records the command, source hashes, resource limits, and log hash.
The [test log](../../formal/rocq/cost_accounted_rho/evidence/20261123-numeric-epoch-operations-r1/rust-r1-check-1.log) lists all 41 passing tests.
The four implementation and test files for this component still match their recorded hashes.
The run used one build job, a 14 GiB memory limit, and no swap.
Its total duration was 137.9 seconds.

Task 14601 caller validation remains separate.
Its first Casper command stopped at a test import error before any tests ran.
The corrected caller batch passed all 68 tests without failures.
Its immutable [summary](../../formal/rocq/cost_accounted_rho/evidence/20261123-numeric-epoch-propagation-r1/rust-r3-summary.json) links six passing receipts.
Those receipts cover one runtime, 25 DAG, 34 v6, four numeric, two finalized-state, and two settlement tests.
The combined component and caller total is 109 passing tests.
The earlier failure receipts remain unchanged.
No final acceptance audit or commit is claimed.
