# Atomic publication of DAG insert rows

```yaml
claim_id: CLAIM-DAG-INSERT-BATCH-001
artifacts:
  - block-storage/src/rust/dag/carrier_index.rs
  - block-storage/src/rust/dag/block_dag_key_value_storage.rs
status: discharged
adapter: manual
mechanization: formal/tlaplus/carrier_index/CarrierIndex.tla
task: issue #1151
references:
  - https://github.com/F1R3FLY-io/f1r3node-rust/issues/1151   # DAG insert holds the global lock for 2 to 4 s
  - docs/designs/adaptive-execution.md                        # section 10.4.1, Track A item from issue #1151
  - docs/claims/repeat-deploy-carrier-index-equivalence.md
```

## Context

`BlockDagKeyValueStorage::insert` holds the DAG global write lock when it publishes a block. The separate row batches and DAG publication previously used up to four commits in the same LMDB environment. Issue #1151 tracks the time that writers held this lock and the resulting delays for readers.

`CarrierIndex::block_rows` and `DeployLifecycleTables::pending_event_rows` compute the rows. `DagPersistence::publish_with` commits the encoded rows with DAG membership and metadata.

## Definitions

- A **row batch** contains the changed rows for one table. Each key occurs at most once in its batch.
- The **reference writers** apply `CarrierIndex::record_once` once per deploy and `DeployLifecycleTables::append_event_once` once per included deploy or rejected record, in block order.

## Claim statements

**P1. Bounded writes.** One transaction publishes a new persisted block and all changed signature-carrier, seed-carrier, and lifecycle event rows. Without DAG persistence, each batch writer calls `put` at most once per table. Redelivery of a published block writes no carrier or event rows. An approval on redelivery can still update DAG metadata.

**P2. Equivalence.** For each sequence of successful inserts from the same initial rows, the batched and reference writers produce the same rows in the three derived tables. Both apply the same eligibility rules. This includes shared seeds, terminal signatures, rejected records, and redelivery.

**P3. Atomic publication.** With DAG persistence, one commit makes DAG membership, metadata, and all staged carrier and event rows visible. An abort leaves the previous committed rows and membership intact. Without DAG persistence, the separate writers finish before the metadata index publishes the block. The separate path can leave derived rows after a failure before publication.

## Scope and premises

- The persisted path uses one `AtomicStoreGroup` in the DAG LMDB environment. The LMDB transaction supplies all-or-nothing commit. The derived rows use the same key and value encoders as the typed stores.
- The insert holds the DAG global write lock. It holds each derived table's write lock from row preparation through the commit. This protects against concurrent changes to the rows read during preparation.
- Signatures in the block body contribute carrier rows. Rejection records contribute lifecycle events only. The lifecycle writer skips terminal signatures. Explicit `InsertMode::Equivocation` defers its lifecycle events to a later call to `record_deploy_events`.
- P3 concerns the publication transaction. A subsequent error refreshing the in-memory view can occur after the durable commit. Existing rows from an older version are outside the rollback claim.

## Tiers

| Property | Tier reached | Evidence |
|---|---|---|
| P1 | Construction and binding | Rocq checks unique dirty keys for each table (`dag_insert_one_write_per_table`) and one commit or no change for each insert (`dag_insert_one_commit_or_no_change`). The model does not count `put` calls. One write for each table follows from `DagPersistence::publish_with`, which writes all staged rows in one transaction. Counting-store tests check the standalone batch writers. |
| P2 | Construction and binding | Rocq proves pointwise row equality with the per-item writers for all insert histories. A Rust generator compares persisted insert histories with an independent per-item writer. |
| P3 | Refutation, construction, and binding | TLC checks the signature-carrier projection. Rocq checks commit, abort, and publication order. The LMDB regression checks rollback, retry, and redelivery for publication and the three derived tables. |

## Discharge record

The [construction proof](../../formal/rocq/dag_insert/README.md) maps the theorems to the Rust code and states the storage premises. The [construction report](../cbc-evidence/runs/dag-insert-construction-20261128-01/report.json) binds the kernel check and Rust results to their inputs.

The [atomic publication report](../cbc-evidence/runs/dag-insert-atomic-20261128-01/report.json) records the TLC results and the original LMDB regression comparison. The [separate batch report](../cbc-evidence/runs/dag-insert-batch-20261125-01/report.json) records the prior table batches.
