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
Settlement propagation and replay integration remain separate tasks.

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
