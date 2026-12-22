# Carrier-Index Model

## Model-to-code map

| Model action | Rust surface |
| --- | --- |
| `PublishAtomic` | `DagPersistence::publish_with` commits carrier rows and DAG membership in the same transaction. |
| `RecordBlock` | `CarrierIndex::record_block` writes carrier rows when DAG persistence is absent. |
| `PublishBlock` | The metadata index publishes the block when DAG persistence is absent. |
| `AdvanceWindow` | `KeyValueDagRepresentation::prune_carriers_below` |
| `FailRead` | Failure from `carrier_index_watermark` or `carrier_index_proves_absence` |
| `Crash` | A failed atomic transaction leaves the committed state intact. On the separate path, an interruption can leave a committed carrier row. |

## Configurations

| Configuration | Expected result | Purpose |
| --- | --- | --- |
| `MC_CarrierIndex.cfg` | Clean | Atomic publication preserves carrier completeness and absence soundness. Each indexed carrier belongs to a published block in this initially empty model. |
| `MC_CarrierIndex_dag_first_pre_fix.cfg` | `IndexCompleteForWindow` violation | DAG-first publication permits a visible block without its carrier entries. |
| `MC_CarrierIndex_read_failure_pre_fix.cfg` | `AbsenceProofSound` violation | With atomic publication, treating a read failure as absence can still accept a carried signature. |

The configurations use two signatures and three blocks at heights zero through two. The scan start ranges from zero through two. The model covers signature carriers, publication, pruning, and read failure. The LMDB regression in [bounded_dag_test.rs](../../../block-storage/tests/bounded_dag_test.rs) checks seed-carrier and lifecycle rows and checks rollback after an error in the transaction.

The baseline and both negative controls are registered in `scripts/ci/check-tla-invariants.sh`.

Each negative control must exit with TLC code 12 and report its expected invariant violation. A clean control, another invariant violation, or a tool failure fails the gate.

`scripts/ci/test-check-tla-invariants.sh` tests result classification and workflow routing through the real gate with a verifier-process fixture. That fixture is not formal proof evidence.

Pull requests and pushes run this baseline and both controls in the bounded tier, `check-tla-invariants.sh --soak-pr`, alongside the replay and soak-disk models.

This tier uses two workers and a fixed two-minute limit per configuration. The workflow allows 15 minutes for the complete job.

Scheduled and manual runs retain the existing full configuration list. Hosted confirmation of the new pull-request route remains pending.
