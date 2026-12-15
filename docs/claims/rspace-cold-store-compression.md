# Claim: Cold-Store Compression Preserves Canonical State

```yaml
claim_id: CLAIM-RSPACE-COLD-COMPRESSION-001
artifacts:
  - rspace++/src/rspace/history/cold_store_codec.rs
  - rspace++/src/rspace/history/cold_store_codec/tests.rs
  - rspace++/src/rspace/history/history_repository.rs
  - rspace++/src/rspace/history/history_repository_impl.rs
  - rspace++/src/rspace/rspace.rs
  - rspace++/tests/cold_store_compression.rs
status: pending
task: TASK-032-1
mechanization: partial
evidence: docs/cbc-evidence/cold-store-compression-review-2026-11-30.md
```

## Scope

The user requested storage-only cold-leaf compression on 2026-11-26 and removal of redundant hashing on 2026-11-27.
The [implementation record](../improvement-proposals/storage-only-compression-implementation.md) specifies the physical format and experimental limits.
This claim covers the adapter and its integration, not the existing consensus algorithm or the complete LMDB implementation.

## Properties

1. A successful logical read returns the exact canonical value encoded by a valid physical record.
2. Physical compression does not change leaf hashes, keys, exported canonical values, or resulting checkpoint roots.
3. Value reads of corrupt compressed records and malformed raw envelopes return errors rather than absence, empty state, or lower-priority fallback.
4. Active compression and decompression reservations respect the shared operation and accounted scratch limits.
5. A successful conditional deletion removes only a physical row whose canonical value matches the expected value.
6. A concurrent representation replacement cannot cause an unconditional deletion of a different value.
7. Readers, checkpoint writers, importers, and exporters share the codec boundary within a history repository.
8. Valid legacy values above the compression limit remain raw without a new state-validity limit.

## Assumptions and Limits

The pinned bincode layout, LZ4 implementation, Blake2b-256 integrity properties, and atomic backend operations are trusted dependencies.
The resource claim covers codec reservations, not all allocations by callers, batch collections, or the backend.
Generic write validation does not acquire a codec permit. Its hashing work is outside this concurrency bound.
Successful compressed decoding verifies byte identity through lengths, the canonical digest, and the leaf hash.
Raw reads check structure and key encoding without recalculating the content hash.
They trust the existing raw store; they do not detect a structurally valid payload replacement or an incorrect but well-formed hash key.
Generic writes still validate their inputs before storage.

Presence checks report backend membership without value validation.
GC scans physical rows through a restricted adapter method and deletes by the existing reference-count rules.
Neither operation certifies stored value integrity or consumes codec scratch.
Canonical value reads and conditional deletion retain their existing validation.

Checkpoint writes accept a private owned value from the same producer that computes its key and serializes its bytes.
The producer's correspondence between the key and bytes is trusted and covered by regression tests, not a Rust construction proof.
This does not provide authenticity against an attacker who can rewrite both values and their trusted references.

Conditional insertion preserves the first physical representation for each key, including concurrent arrivals after the presence check.
LMDB commits a conditional batch in one transaction.
Other backends do not receive a new atomic multi-key guarantee.
Its conditional-delete retry limit can produce a contention error under persistent replacement.
The adapter does not alter root retention or guarantee that external direct-store tools understand the new physical format.

## Evidence and Remaining Obligations

The [codec tests](../../rspace++/src/rspace/history/cold_store_codec/tests.rs) exercise the production adapter, corruption cases, budget transitions, and deterministic replacement races.
The [integration tests](../../rspace++/tests/cold_store_compression.rs) compare checkpoint roots, exported values, restart behavior, and replay outputs.
Existing RSpace library, import/export, and replay suites provide regression coverage.

The [TLA+ model](../../formal/tlaplus/cold_store_compression/README.md) checks corruption refusal, canonical export, conditional deletion, and shared budget accounting.
Its five deliberate defects must produce the expected counterexamples.
The [Coq proof](../../formal/rocq/cold_store_compression/README.md) establishes 16 abstract representation, deletion, and budget theorems without admitted results or axioms.
Two operation-trace tests compare the production adapter with independent logical-store and reservation models.
Hash-count regressions fail on the original implementation and pass after the 2026-11-27 correction.
They check raw reads, new and repeated conditional batches, and native and binary checkpoint leaves.
The earlier source-bound formal and live reports do not certify this changed implementation.
The 2026-11-29 review regressions cover zero-hash repeated checkpoints and paged GC with corrupt rows and exhausted codec scratch.
GC must preserve retained rows, including damaged rows whose later value reads still fail.
These tests do not prove the complete retention algorithm or crash safety.

| Property | Refutation and binding | Construction status |
| --- | --- | --- |
| 1. Exact logical reads | Codec round trips, malformed records, logical-store traces | Abstract round-trip and accepted-read proofs; Rust byte-parser refinement remains open |
| 2. Canonical identity | Root, replay, export, and import comparisons | Abstract logical-state and deterministic-observer proofs; RSpace and hash implementations are trusted |
| 3. Corruption refusal | Integrity negative control and production error tests | Abstract invalid-record refusal; precise Rust error propagation is tested, not proved |
| 4. Bounded codec work | Three-worker budget model, release control, reservation traces | Arbitrary finite abstract budget traces preserve bounds; exact Rust ownership and allocator accounting remain assumptions |
| 5. Matching conditional deletion | Atomic-delete model and operation traces | Deletion requires the expected canonical value under atomic physical comparison |
| 6. Replacement preservation | Deterministic races and unsafe-delete counterexample | Changed physical rows and different logical values are preserved |
| 7. Shared codec boundary | Checkpoint, transfer, replay, and restart integration tests | Factory and caller integration are not mechanically proved |
| 8. Oversized legacy compatibility | Production oversized-raw regression | No construction proof of the Rust size checks |

These checks are not a complete Rust refinement proof.
The [current review record](../cbc-evidence/cold-store-compression-review-2026-11-30.md) binds fresh checks to the current source files, including the trusted checkpoint producer.
It also records concurrent replay and export measurements, disabled-mode costs, and the remaining unbounded decoder-wait risk.
The new format and concurrency properties still require named maintainer review and resolution of applicable proof gaps.
No new waiver or completed verification status is claimed.
Existing guard-parity evidence does not automatically cover this new codec.
