# DAG insert construction proof

The model covers any finite sequence of insert attempts. Block, signature, and seed identifiers are natural numbers with equality. Heights and lifecycle window starts are integers. The model imposes no limit on blocks, rows, deploys, or attempts.

Each step starts from committed rows and receives the terminal signature set for that step. Both writer models use the same input order and eligibility rules. The initial rows can include records from an earlier version. The carrier history theorems preserve completeness, uniqueness, and the absence of orphans when the respective property holds initially.

| Model | Rust surface | Scope |
| --- | --- | --- |
| `stage_step`, `staged`, `dirty_keys` | `CarrierIndex::block_rows` and `DeployLifecycleTables::pending_event_rows` | A pending row shadows the committed row for its key. Clean cache entries are observationally equivalent to rereads while the corresponding guard is held. |
| `edit_signature`, `edit_seed`, `edit_lifecycle` | Carrier and lifecycle row updates | Preserve order and the first accepted payload for each duplicate key. The seed row includes the signature in its duplicate key. The lifecycle row uses the event kind and block hash. |
| `prepare`, `atomic_publish` | `insert_internal_steps`, `DagPersistence::publish_with`, and `AtomicStoreGroup::transaction` | With persistence, the insert holds the lifecycle guard, and the carrier guard when the block has deploys, from row preparation through commit. The LMDB transaction supplies the atomic visibility and rollback contract. Both paths use the same typed key and value encoding. |
| `separate_snapshot` | Insert without DAG persistence | The seed, signature, and lifecycle writes precede DAG membership. The model includes the intermediate states that can remain after a failed write. |

| Claim | Exported theorems |
| --- | --- |
| CLAIM-DAG-INSERT-BATCH-001 P1 | `dag_insert_one_write_per_table`, `dag_insert_one_commit_or_no_change` |
| CLAIM-DAG-INSERT-BATCH-001 P2 | `dag_insert_batch_rows_equivalent`, `dag_insert_history_equivalent` |
| CLAIM-DAG-INSERT-BATCH-001 P3 | `dag_insert_one_commit_or_no_change`, `dag_insert_separate_publication_order` |
| CLAIM-FINALITY-002 C1, insert history | `dag_insert_history_carriers_complete`, `dag_insert_history_carriers_unique`, `dag_insert_history_no_orphans` |

The atomic model treats DAG membership and the block publication record as one component. It abstracts approval changes to an already published block and excludes the in-memory view refresh after commit. Pruning, read failures, and full repeat-deploy verdict equivalence remain outside this proof.

Run the [Rocq gate](../../../scripts/ci/check-formal-invariants.sh) with `--rocq`. The gate compiles the project, checks `DagInsert.MainTheorem` with `coqchk`, and checks all eight theorem statements for closed assumptions. The [Rust binding tests](../../../block-storage/tests/bounded_dag_test.rs) compare generated insert histories with an independent per-item writer and exercise rollback with LMDB.
