# Task 14589: Empty affected consume groups

An external Resting event can contain an empty consume group. The event index can classify that nonpersistent consume as affected. The old join path then accessed channel zero. Native and replay consume APIs already reject empty groups.

`StateChange::new` now rejects any empty affected group before history reads. It returns `HistoryError::MergeError` with the fixed empty-group message. The guard preserves the existing worker for every nonempty roster. It does not skip a malformed group or change event bytes.

The local model proves four guard laws. `coqc` and `coqchk` passed before Rust under a 2 GiB limit with no swap. The receipt is `formal/rocq/cost_accounted_rho/evidence/20261123-empty-consume-r1/proof-before-rust.json`. The worker retains the checked task 14587 row-selection contract.

Two generated properties use 64 cases each. Actual Resting events pass through `EventLogIndex::new` into `StateChange::new`. A malformed history row proves that the empty-group error occurs before history decoding. Varied event positions, repeated channels, and empty-log controls preserve the exact boundary. Both generated guard properties passed in the shared models run. Complete replay-state equality remains outside this component.

The guard commit follows the complete task 14587 worker commit. The query commit follows both merger commits. The shared test receipt retains the complete tested tree hashes. Final acceptance audits remain deferred.

The scoped component is complete. Task 14588 owns the separate mergeable-key defect in progress note 30450. The four merge-number regression failures remain in the unchanged receipt. This record does not claim that all tests passed. Final acceptance audits remain deferred.
