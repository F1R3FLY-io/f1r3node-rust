# Repeat-Deploy Carrier-Index Equivalence Claim

```yaml
claim_id: CLAIM-FINALITY-002
artifacts:
  - casper/src/rust/validate.rs
  - block-storage/src/rust/dag/carrier_index.rs
  - block-storage/src/rust/dag/block_dag_key_value_storage.rs
status: pending
adapter: agentic
mechanization: formal/tlaplus/carrier_index/CarrierIndex.tla
references:
  - https://github.com/F1R3FLY-io/f1r3node-rust/issues/24
  - https://github.com/F1R3FLY-io/f1r3node-rust/actions/runs/33707959088
  - docs/casper/design/cbc-repair-plan.md
  - docs/casper/CONSENSUS_PHILOSOPHY.md
```

## Context

`Validate::repeat_deploy` rejects a signature carried by a parent-scope ancestor inside the expiration window.

The carrier index can remove absent signatures from that scan. The index must not change the reference verdict.

Run 33707959088 used the PR #382 revision and still had six completed finalization failures.

The worst iteration measured 171.5 ms in `repeat_deploy`, 752.6 ms in `merge_call`, and 965 ms in replay.

This claim constrains the carrier fast path. It does not claim that the carrier index resolves issue #24.

## Reference predicate

```text
repeat(parents, sig, start) :=
  exists block in parent_scope(parents) :
    block.height >= start AND sig in block.body.deploys
```

The reference path returns `BlockNotHeld` when required ancestry or a required body is unavailable.

## Claim statements

### C1 — Complete carrier recording

Every DAG-visible block at or above watermark `W` and prune cutoff `P` has one carrier entry for each distinct signature in `block.body.deploys`.

For a new block with DAG persistence, the same transaction commits the carrier rows and DAG membership. If the transaction aborts, neither change takes effect.

Without DAG persistence, the carrier write must finish before the block becomes DAG-visible. A later failure can leave an orphan carrier. A hit on that carrier uses the reference scan.

Redelivery must not create a second entry for the same signature and block hash.

### C2 — Sound absence proof

The fast path can use index absence only when `W <= max(start, 0)` and `P <= max(start, 0)`, where `P` is the recorded prune cutoff.

Pruning follows the node LFB, so a scan can start below `P`. Two cases reach it: a block that carries a deploy older than its tip window (issue #944), and a late block whose tip window starts below the cutoff. Both use the reference scan.

A prune walk runs concurrently with validation. Validation reads `P` again after the probes and discards the absences if `P` moved above the start.

Under that gate, an absent index row proves that the reference predicate is false for that signature.

An index hit is not a repeat verdict. The hit routes to the reference scope and window check.

### C3 — Read-failure refusal

A watermark read failure or carrier-row read failure gives no absence proof.

After either failure, validation must run the reference scan or return its typed unavailable-history result.

The implementation must not convert unreadable index state into acceptance.

### C4 — Retention safety

Pruning can remove only entries below the recorded prune cutoff `P`. A prune walk records `P` (`prune-cutoff`) before it removes a row, and `P` never decreases.

Pruning must preserve C2 for all later validation calls.

A stale or repeated prune request must not remove a required carrier.

A prune walk writes the carrier table in chunks of at most `PRUNE_WRITE_CHUNK` (1024) rows. It records its cutoff (`last-prune`) only after every chunk is written.

A walk that fails part way leaves the stride open, so the next walk finishes the same prune. A partial prune removes only entries below the cutoff, so it preserves C2.

Tests in `carrier_index.rs` (PR #695, 2026-10-10):

- `a_prune_walk_writes_the_carrier_table_in_a_bounded_number_of_batches`
- `a_prune_walk_writes_no_batch_larger_than_the_write_chunk`
- `a_prune_that_fails_part_way_is_finished_by_the_next_walk`. A mutation that writes `last-prune` before the data fails this test. The test also requires the failed walk to have recorded `P`.

### C5 — Verdict equivalence

For each generated DAG, candidate block, expiration window, and storage-availability pattern:

```text
indexed_verdict = reference_scan_verdict
```

The comparison includes valid, invalid, and approved carriers. It also includes forks, missing bodies, and missing ancestors.

### C6 — Absence-path work bound

For `S` distinct candidate signatures after retry exemptions:

```text
carrier_row_reads <= S
ancestor_metadata_visits = 0
ancestor_body_reads = 0
```

The bound applies after watermark engagement when every candidate signature is absent.

A hit can use the reference scan until a scope-aware replacement has a separate discharged claim.

### C7 — Diagnostic isolation

Counters, timers, and forced-path controls are node-local test and diagnostic inputs.

They must not change block validity, admission, parent selection, merge output, or finality.

## Formal model

The [carrier-index model](../../formal/tlaplus/carrier_index/README.md) covers carrier writes, DAG publication, crashes, read failures, and pruning.

The clean configuration uses atomic carrier and DAG publication. It requires carrier completeness, no unpublished carrier in the initially empty model, and sound absence proofs.

The DAG-first control violates `IndexCompleteForWindow`. The read-failure control uses atomic publication and violates `AbsenceProofSound`.

The [construction proof](../../formal/rocq/dag_insert/README.md) establishes completeness and uniqueness over persisted insert histories that satisfy those properties initially. It also establishes that such inserts preserve the absence of orphans when that property holds initially. The [construction report](../cbc-evidence/runs/dag-insert-construction-20261128-01/report.json) binds the proof and the Rust tests to the insert sources.

C5 includes missing ancestry and bodies. The index can exclude every signature before the reference scan reads history. An absence result establishes the signature predicate, and the reference scan also checks whether history is available. Equivalence of the complete typed verdict remains open, along with the soak requirement. See [`Validate::repeat_deploy`](../../casper/src/rust/validate.rs).

## Production bridge

The deterministic bridge has four layers:

1. Run a `proptest` operation trace against `CarrierIndex` and an independent reference map.
2. Generate bounded DAGs and compare forced-index results with forced-reference-scan results.
3. Fuzz insert, crash, restart, prune, read-failure, and validation sequences against the same oracle.
4. Run the fixed soak profile and record carrier, merge, replay, and finalization measurements.

Property tests and fuzzing are not proof authority. They connect the model to production code and search larger bounded input spaces.

`block-storage/tests/carrier_index_property_test.rs` now runs 512 generated operation traces against an independent reference map.

The test covers record idempotence, write-once watermark behavior, strided pruning, and absence results. This passing test is baseline evidence.

The first residual-repair property must target the measured work bound and fail current production for the expected reason. The complete validation differential remains open.

## Required generated cases

The DAG generator must vary these inputs:

- linear and multi-parent ancestry
- valid, invalid, and approved carriers
- a carrier inside and outside parent scope
- heights below, at, and above the expiration start
- watermark below, at, and above the scan start
- fresh signatures, repeated signatures, and repeated signatures on another fork
- missing ancestor metadata and missing block bodies
- index-row and watermark read failures
- abort of the persisted carrier and DAG publication transaction
- interruption between separate carrier and DAG writes when DAG persistence is absent
- pruning before and after the scan start advances
- insertion and parent-order permutations

The generator must retain failing seeds and minimize each failure.

## Performance and soak gate

Telemetry must report these counts for each validation:

- watermark gate engaged
- watermark gate not ready
- index absence
- index hit
- index read failure
- fallback scan
- ancestor metadata visited
- ancestor bodies read

The report must separate merge and replay sub-stage work.

A candidate repair must show which measured bound changed. Total stage time alone does not prove fast-path engagement.

Do not discharge this claim until forced-path differential tests pass and completed soaks have no finalization-limit failures.
