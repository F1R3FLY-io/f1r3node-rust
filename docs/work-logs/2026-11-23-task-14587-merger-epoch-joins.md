# Task 14587: Epoch-selected join rows

The chain index now passes the authenticated event epoch into `StateChange::new`. The join path uses the existing binary reader and epoch-selected decoder. Datum and continuation differences retain their existing binary operations.

The join path decodes every pre-state row, then every post-state row, before selection. It routes decoded channels with `channel_hashes_for_epoch`. It retains the first matching original row, including accepted suffix bytes. It does not serialize the decoded channels again. Decoder and route failures return through the existing error types.

The local model proves eight row-selection laws. `coqc` and `coqchk` passed before the Rust edits under a 2 GiB limit with no swap. The receipt is `formal/rocq/cost_accounted_rho/evidence/20261123-merger-epoch-joins-r1/proof-before-rust.json`. The receipt also checks the unchanged `EpochBoundHistoryIndex` dependency. Scalar codec and channel-key contracts remain separate reused premises.

Seven generated properties use 64 cases each. The properties cover all three epochs, exact bytes, repeated channel identities, row order, error order, suffix retention, and absent joins. The public `StateChange` property uses actual Par codecs and valid continuation rows. It passes the result through the existing binary merger. This local root comparison does not establish complete CostV2 replay equivalence.

The source update covers three chain-index call sites and five existing `StateChange` call sites. Existing String-based tests pass `Legacy`. Existing listening API checks cover the observed block-index path. Seven task properties and four existing StateChange controls passed. Two guard properties also passed in the shared models run. All three historical listening API checks passed. All four merge-number regression cases failed at rejected-deploy equality. The failed receipt remains unchanged. The property map lists the exact Cargo filters.

An external empty nonpersistent Resting consume can reach the existing first-channel access. Native and replay consume APIs reject this input. Task 14589 adds the corresponding affected-consume refusal and external-log regression. The separate guard supplies the nonempty premise before the task 14587 worker. Task 14588 also retains full consumer and replay-state requirements.

The proposed commit order is 14587, 14589, then 14582. Historical API controls depend on the epoch-selected row repair. Receipts retain the complete tested source hashes. Per-commit registration snapshots do not replace those receipts.

The rejection phase does not read `StateChange`. The rejection phase completes before the merger reads join rows. Existing mergeable maps use current-format channel hashes. Live legacy events use legacy-format channel hashes. Exact key membership therefore loses the mergeable exemption. `merge-number-diagnosis.json` records unchanged HEAD source hashes and the call sequence. The separate routing defect requires its own finite repair. No baseline run or repaired result is claimed.

The scoped component is complete. Task 14588 owns the separate mergeable-key defect in progress note 30450. The four merge-number regression failures remain in the unchanged receipt. This record does not claim that all tests passed. Final acceptance audits remain deferred.
