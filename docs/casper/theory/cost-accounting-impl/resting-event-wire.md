# RestingCOMM event wire

A `RestingCOMM` records a rendezvous between a stored continuation and stored data.
The event has no arriving produce or consume operation.
Its address includes the continuation index and each producer with its data index, in bind order.

## Protobuf contract

[`CasperMessage.proto`](../../../../models/src/main/protobuf/CasperMessage.proto) defines the event alternatives.
Protocol Buffers, abbreviated protobuf, assigns a distinct field tag to each alternative.

| `EventProto` tag | Event | Compatibility rule |
|---|---|---|
| 1 | `ProduceEventProto` | Preserve the historical fields and bytes. |
| 2 | `ConsumeEventProto` | Preserve the historical fields and bytes. |
| 3 | `CommEventProto` | Preserve the historical fields and bytes. |
| 4 | `RestingCommEventProto` | Require the authenticated `CostV2` epoch before execution. |

Tag 4 is an additive alternative.
It does not encode a resting rendezvous as an ordinary `COMM`.
The protobuf event contains no epoch selector.

| Resting field | Tag | Representation and rule |
|---|---|---|
| `consume` | 1 | Required stored continuation source. Preserve its hash, channel hashes, and persistence flag. |
| `continuationIndex` | 2 | Unsigned 64-bit wire value within the native store range. |
| `orderedProduces` | 3 | Producer records in bind order, including repeated channels. |
| `orderedDataIndices` | 4 | One unsigned 64-bit index for each producer, in the same order. |
| `peeks` | 5 | Strictly increasing, nonnegative bind indices within the producer list. |

The native store uses `i32` indices.
Therefore, each continuation or data index must satisfy the following bound:

```math
0 \leq i \leq 2^{31}-1.
```

The wire type does not expand the native address domain.
Conversion uses `u64::try_from` when encoding native indices and `i32::try_from` when decoding them.
A negative native index or an excessive wire value must fail conversion.

The consume channel count, producer count, and data-index count must agree.
Source hashes and channel hashes must contain exactly 32 bytes.
Each stored producer must have `times_repeated = 0`.
An empty roster passes structural validation when its other fields are valid.
Execution and replay must still establish that the address identifies an admissible rendezvous.

Neither serialization nor structural decoding sorts or deduplicates the producer and data-index lists.
For example, repeated channel `c` with indices `[1, 2]` differs from the same channel roster with indices `[2, 1]`.
The producer payload also retains its persistence, determinism, output, and failure fields.

## Authorization boundary

`Event::from_proto` validates the structural event.
It cannot authenticate the genesis policy.
`OfferedProcessedDeploy::validate_for_epoch` requires the epoch supplied by the adopted genesis policy.

The authorized path has four steps:

1. Decode the event and validate its address.
2. Load and adopt the authenticated genesis policy.
3. Validate the offered deploy against the adopted event epoch.
4. Use the epoch-aware converter for native execution or replay.

`Legacy` and `CostV1` reject resting events.
`CostV2` permits structurally valid resting events.
An activated policy with an unsupported protocol version cannot produce an adopted epoch.
Legacy processed deploy decoding also rejects tag 4.

`to_proto` and `from_proto` provide structural conversion.
Successful conversion alone does not authorize execution.
Callers must retain the epoch check at the authenticated boundary.
The native converter requires the supplied epoch in both directions.
Settlement propagation follows the transaction boundaries below.
Replay integration remains a separate task.

## Native event conversion

[`event_converter.rs`](../../../../casper/src/rust/util/event_converter.rs) converts between native RSpace events and typed Casper events.
Its `to_casper_event_for_epoch` and `to_rspace_event_for_epoch` functions accept the adopted event epoch.
The compatibility wrappers select `Legacy` and therefore reject resting events.

The encoder checks each signed native index before conversion to `u64`.
The decoder validates the typed event before conversion to native indices.
Both functions preserve producer order, repeated records, data-index order, and canonical peek indices.
Neither function maps a resting event to the historical `COMM` alternative.

Native identity excludes producer determinism, output bytes, and failure flags.
The conversion must preserve these payload fields in addition to the native identity.
The generated properties compare those fields separately after the native and protobuf round trip.

Historical `COMM` decoding retains its existing producer sorting and repetition handling.
Its compatibility property compares that behavior across epochs.
The property does not apply resting-event ordering rules to historical `COMM` events.

## Formal correspondence and property tests

[`RestingCommObserver.v`](../../../../formal/rocq/cost_accounted_rho/theories/RestingCommObserver.v) specifies event identity and epoch separation.
The model represents source identities as natural numbers and ordered addresses as lists.
It does not implement protobuf encoding, hash validation, or machine integer conversion.
The Rust properties below check those representation details against the existing implementation.

The formal module compiles with Rocq, and `coqchk` independently checks its compiled proof terms.
All 16 declarations have no global assumptions.
The wire task extracts these four laws:

| Formal law | Rust property | Behavior checked |
|---|---|---|
| `old_epoch_refuses_resting_conversion_and_decode` | `offered_resting_wire_epoch_property` | Old epochs reject a resting event before and after protobuf transport. |
| `cost_v2_resting_roundtrip_preserves_exact_ordered_address` | `resting_wire_preserves_every_field` | Encoding and decoding preserve every event field. |
| `resting_never_aliases_historical_comm` | `resting_wire_preserves_every_field` | The encoded event uses tag 4 and decodes as the resting variant. |
| `v1_v6_and_v7_preserve_old_event_identity` | `historical_wire_roundtrip_preserves_every_field` | Historical variants retain every field and their original tags. |

`resting_wire_preserves_repeated_channels_and_permutation_identity` extracts the model's reversed-index example as a generated property.
It holds channel identities constant and changes only the ordered data indices.
The resulting bytes must differ.

`resting_wire_rejects_malformed_addresses` mutates valid generated events.
It checks missing consume fields, all arity mismatches, both index overflows, all hash locations, nonzero repetition, and invalid peeks.
Peek mutations cover negative, out-of-range, duplicate, and descending indices.
Each property runs 256 cases by default.

The native converter extracts the same four conversion laws:

| Formal law | Native property | Behavior checked |
|---|---|---|
| `old_epoch_refuses_resting_conversion_and_decode` | `resting_conversion_refuses_old_epochs` | Both old epochs and both compatibility wrappers reject resting events. |
| `cost_v2_resting_roundtrip_preserves_exact_ordered_address` | `resting_conversion_preserves_full_payload_and_identity` | Native and protobuf transport preserve the address, identity, and producer payload. |
| `resting_never_aliases_historical_comm` | `resting_conversion_preserves_full_payload_and_identity` | Both typed representations retain their resting alternative. |
| `v1_v6_and_v7_preserve_old_event_identity` | `historical_conversion_is_identical_across_epochs` | Historical conversion and normalization remain equal across all three epochs. |

`resting_conversion_preserves_duplicate_rows_and_index_order` keeps every producer record equal and exchanges two distinct data indices.
The encoded events must differ, and decoding must preserve the exchanged order.
`resting_conversion_rejects_invalid_native_and_wire_addresses` checks negative native indices and excessive wire indices at the converter boundary.
It also checks invalid arity, negative or duplicate peeks, malformed hashes, and repetition metadata.
The empty-roster example uses the maximum native continuation index.
The native properties run 256 cases with 2 through 12 producer rows.

`historical_event_wire_goldens` pins independent byte fixtures for all three historical tags.
The fixtures include persistence, repetition, determinism, output, failure, duplicate producers, repeated channels, and peek fields.
`resting_wire_accepts_empty_roster_and_maximum_store_address` covers the empty roster and the maximum continuation index.
The generated properties also include zero and maximum data indices.

The existing `adopted_event_epoch_is_exactly_policy_versioned` property checks unsupported activated versions.
It corresponds to `adopted_epoch_is_exactly_policy_versioned` in
[`ProtocolVersionLifecycle.v`](../../../../formal/rocq/finalized_floor/theories/ProtocolVersionLifecycle.v).
Its current generator covers versions 1 through 63 and both activation states.
The formal law quantifies over all natural-number versions.

The remaining observer declarations concern lifecycle transitions, native records, and affected-channel observation.
They remain part of the native observer and converter verification scope.
The byte tests do not establish atomic retirement, funding, or replay correctness.

## Conversion failure and settlement

Event conversion returns a `Result`.
A conversion failure must leave no successful settlement receipt.
The caller restores state at its existing transaction boundary.

| Caller | Restoration after a fatal error |
|---|---|
| `play_system_deploy` | Reset to its supplied `state_hash`. The guarded body includes mergeable-data reads after checkpoint creation. |
| `play_deploys_for_state` | Reset to `start_hash` when precharge, user processing, or refund returns an error. |
| `play_deploys_for_genesis` | Reset to `start_hash` if any deploy in the batch returns an error. |
| `with_soft_transaction` | Restore its existing checkpoint on an error or a false completion flag. |
| `process_deploy` | Keep its existing post-precharge checkpoint restoration. |
| Direct wallet and prepaid settlement | Keep their existing enclosing checkpoint restoration. |
| Offered production | Keep its existing reset to `execution_root` after candidate assembly fails. |

The three root-based callers share a private `restore_on_error` helper in [`runtime.rs`](../../../../casper/src/rust/rholang/runtime.rs).
The helper returns successful values without polling the restoration future.
An action error triggers restoration.
Successful restoration preserves the original error.
Failed restoration returns the restoration error and cannot return a success receipt.
The initial root reset remains outside the guarded action.

Successful execution performs no additional checkpoint, log drain, counter reset, or event clone.
This preserves existing log prefixes and producer repetition metadata.
After successful restoration, a fatal error leaves the supplied root in place and clears provisional logs and counters.
A soft rollback restores the captured store, log, and counters instead.
An ordinary user failure remains a receipt and follows the existing charge and refund rules.
Neither error handler changes `RuntimeBudget`.

[`SettlementConversionRollback.v`](../../../../formal/rocq/cost_accounted_rho/theories/SettlementConversionRollback.v) proves the local `Result` composition.
Its ten declarations passed compilation and independent kernel checking before the Rust changes.
The [receipt](../../../../formal/rocq/cost_accounted_rho/evidence/20261122-settlement-rollback-r1/proof-receipt.json) records the exact source hash.
The [property map](../../../../formal/rocq/cost_accounted_rho/property-maps/SettlementConversionRollback.json) links every declaration to a generated Rust property.

The proof assumes the existing reset and checkpoint operations implement their stated restoration behavior.
Failed reset leaves the resulting state unconstrained.
Attempted-work preservation requires restoration to leave the accounting observation unchanged.
The existing `EvaluationTransactionIsolation` laws establish the accounting projection used here.
The proof does not cover cancellation or a panic during restoration.

Generated runtime tests use actual tuplespace mutations and the production helper.
They exercise valid `CostV2` conversion, old-epoch refusal, restoration failure, and soft rollback with a nonempty log prefix and repetition counters.
Public caller tests cover system-result failure, a later genesis record authorization failure, precharge failure, and ordinary user-failure receipts.
The custom system fixture does not generate a resting rendezvous.
Conversion refusal reaches the shared helper after actual runtime effects.

Offered-log properties check exact Resting payloads, duplicate producer order, and native-to-Casper shape agreement.
They test exact and insufficient limits for events, items, bytes, and clone bytes, plus arithmetic overflow.
These are logical capacity checks.
They do not measure allocator usage or resident memory.
The existing adopted epoch, byte-charge calculation, and clone checks remain unchanged.
The focused validation passed 18 distinct tests across the retained runs.
These include six settlement properties, three offered-log checks, and nine converter checks.
The [evidence index](../../../../formal/rocq/cost_accounted_rho/evidence/20261122-settlement-rollback-r1/index.json) records each passing selector and its source hashes.
The index retains the initial fixture failures and their successful focused reruns.

## Resting listening queries

`BlockAPI` obtains the event epoch from its adopted resource policy.
An absent policy retains `Legacy`.
Both listening callers propagate query errors through `?`.
The query rejects a resting event outside `CostV2`.
Each matching caller passes the same epoch to its `RuntimeManager` history read.
The existing read signatures remain `Legacy` delegates.

The epoch-specific `channel_hashes_for_epoch` helper computes query channel keys.
The query compares the complete sorted query group with a sorted copy of the stored consume keys.
A singleton query also matches any stored producer key.
A query with multiple channels cannot use the producer alternative.
The query does not change stored order, repeated rows, or event bytes.

The historical event branches use the same channel keys as the live epoch-specific event constructors.
`Produce` requires one matching channel. `Consume` requires the exact channel group.
`COMM` uses the same group-or-singleton selection as the resting branch.
The query does not use the current structural hash or a tuple hash as a producer key.

The block scan retains its ordered first-match behavior.
It does not validate an unvisited log suffix after a match.
The [local model](../../../../formal/rocq/cost_accounted_rho/theories/RestingListeningQuery.v) proves six query laws.
Its [receipt](../../../../formal/rocq/cost_accounted_rho/evidence/20261123-resting-listening-r1/proof-before-rust.json) checks the model and its two dependencies before Rust edits.
The [property map](../../../../formal/rocq/cost_accounted_rho/property-maps/RestingListeningQuery.json) records exact implementation boundaries.

Four generated BlockAPI properties cover channel selection, epoch refusal, historical constructor matching, and ordered short-circuit behavior.
The historical property creates native events through `Produce::create_for_epoch` and `Consume::create_for_epoch`, then uses the existing event converter.
Its expected matches use the source channel identities, including repeated channels and cost-bearing channels in the supported epochs.
It checks successful singleton and group queries, unrelated channels, and unchanged event bytes.

The caller control loads a policy from actual genesis state and rebuilds a valid offered receipt.
The control writes data and a continuation through `checkpoint_for_epoch(CostV2)`.
The matching resting event reaches both history reads, which return the exact stored payloads.
The control also checks nonmatching queries and refusal without a policy.
It establishes query selection, history epoch propagation, and returned payloads, not block replay or state-root equality.

The existing `channel_cost_fold_rejects_malformed_canonical_key` test supplies the malformed-key boundary in `models`.
The new `generated_malformed_channel_key_routing_refuses` property varies nesting, prefix length, and cost presence.
It checks that scalar and grouped channel routing preserve the canonical-key error.
The BlockAPI branch preserves that error text through its existing `eyre!` API conversion before `?`.
The caller fixture does not use an invalid block or an unchecked channel constructor.

The second Rust batch exposed a historical query-key mismatch. The retained receipts include its failing seed and three integration failures.
The actual `CostV2` caller control and both malformed-key controls passed that batch.
The third batch passed all five query checks and all three existing listening API tests.
Both unchanged malformed-key controls retain their passing second-batch results.
These ten tests complete the scoped query checks.
Task 14587 repairs the epoch and raw-row path in state changes.
Task 14589 rejects empty affected consume groups before history reads.
Task 14588 covers the remaining block-consumer and replay controls.
Actual proposed-versus-validated `CostV2` root equality also requires task 12038.

## Reproduction

Run the focused model tests from the node workspace:

```bash
cargo test --locked -p models --lib resting_wire
cargo test --locked -p models --lib historical_event_wire_goldens
cargo test --locked -p models --lib historical_wire_roundtrip_preserves_every_field
cargo test --locked -p models --lib offered_processed_wire_preserves_signed_envelope_and_rejects_changed_cost
cargo test --locked -p models --lib resting_event
cargo test --locked -p models --lib legacy_processed_deploy_refuses_cost_v2_resting_event
```

Run the native converter examples and generated properties:

```bash
cargo test --locked -p casper --lib rust::util::event_converter::tests:: -- --nocapture
```

Run the listening query properties and caller control:

```bash
cargo test --locked -p casper --lib rust::api::block_api::resting_listening_tests:: -- --nocapture
cargo test --locked -p models --lib generated_malformed_channel_key_routing_refuses -- --nocapture
cargo test --locked -p models --lib channel_cost_fold_rejects_malformed_canonical_key -- --nocapture
cargo test --locked -p casper --test mod api::listening_name_api_test:: -- --nocapture
```

Run the settlement properties and existing offered-log control:

```bash
cargo test --locked -p casper --lib rust::rholang::runtime::settlement_tests:: -- --nocapture
cargo test --locked -p casper --lib rust::util::rholang::costacc::offered_candidate::tests:: -- --nocapture
```

Check the local composition proof with bounded resources:

```bash
systemd-run --user --scope -p MemoryMax=2G -p MemorySwapMax=0 -p CPUQuota=100% \
  python3 formal/rocq/cost_accounted_rho/evidence/20261122-settlement-rollback-r1/check-proof.py
```

Run the existing authenticated-version property when its source or policy implementation changes:

```bash
cargo test --locked -p casper --lib adopted_event_epoch_is_exactly_policy_versioned
```

Compile and independently check the event model:

```bash
coqc -Q formal/rocq/cost_accounted_rho/theories CostAccountedRho \
  formal/rocq/cost_accounted_rho/theories/RestingCommObserver.v
coqchk -Q formal/rocq/cost_accounted_rho/theories CostAccountedRho \
  CostAccountedRho.RestingCommObserver
```

If the environment selects an unstable Cargo code-generation backend, add `-Zcodegen-backend` before the Cargo subcommand.
