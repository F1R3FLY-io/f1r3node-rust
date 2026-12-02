// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-29): the module of
// `carrier_record_spec`, whose two tests check the rejection records of the legacy merge. A
// protocol-6 block carries no merge results (v6/validity.rs, "a v6 block carries no merge results
// and no system deploys"; the same rule in 3c5d4fe4c), so both tests stop at their staging
// preconditions on the protocol-6 network, and the file is deleted. Restore:
// git restore --source=14b867d52 -- casper/tests/batch2/carrier_record_spec.rs and
// git apply ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__batch2__carrier_record_spec.rs.merge-edits.patch
// and git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '1,1p'
pub mod clique_edge_stall_spec;
pub mod clique_oracle_metadata_reads_spec;
pub mod clique_oracle_test;
pub mod cursor_slot_test;
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the module of
// `dedup_orphan_recovery_spec`, whose test checks the orphan path of offered recovery (the file is
// deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '5,5p'
pub mod estimator_test;
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the module of
// `exactly_once_spec`, whose four tests check the merge and recovery of offered deploys (the file
// is deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '7,7p'
pub mod finalized_eviction_spec;
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the module of
// `finalized_win_pending_rejection_spec`, whose three tests check the populate and purge of offered
// recovery (the file is deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '9,9p'
pub mod floor_cap_deadlock_spec;
pub mod floor_derivation_reuse_spec;
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the module of
// `floor_erasure_reproduction_spec`, whose test checks the floor of the merge of offered deploys
// (the file is deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '12,12p'
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R2): the module of
// `floor_fork_reproduction_spec`, whose test needs a merge that rejects one contender chain (the file is deleted). Restore:
// cp -p ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__floor_fork_reproduction_spec.rs casper/tests/batch2/floor_fork_reproduction_spec.rs
// and git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '13,13p'
pub mod floor_lag_repeat_deploy_spec;
pub mod floor_of_view_test;
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R3): the module of
// `floor_stall_reproduction_spec`, whose test checks the merged post-state of a stale-based merge and its rejection choice (the file is deleted). Restore:
// cp -p ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__floor_stall_reproduction_spec.rs casper/tests/batch2/floor_stall_reproduction_spec.rs
// and git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '16,16p'
pub mod limited_parent_depth_spec;
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R13): the module of
// `low_base_merge_rejection_spec`, whose test needs a merge that rejects a deploy over a lower base (the file is deleted). Restore:
// cp -p ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__low_base_merge_rejection_spec.rs casper/tests/batch2/low_base_merge_rejection_spec.rs
// and git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '18,18p'
pub mod loss_priority_spec;
pub mod lmdb_key_value_store_spec;
pub mod map_cell_convergence_spec;
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R4): the module of
// `merge_window_spec`, whose test needs a merge that rejects a late carrier with a record (the file is deleted). Restore:
// git restore --source=14b867d52 -- casper/tests/batch2/merge_window_spec.rs
// and git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '22,22p'
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the module of
// `multi_validator_recovery_spec`, whose test checks the dedup of a re-proposed offer of offered
// recovery (the file is deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '23,23p'
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R8): the module of
// `netted_noop_merge_spec`, whose test checks the state-diff netting of the legacy merge (the file is deleted). Restore:
// git restore --source=14b867d52 -- casper/tests/batch2/netted_noop_merge_spec.rs
// and git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '24,24p'
pub mod orphan_reinclusion_spec;
pub mod parent_depth_fork_choice_spec;
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the modules of
// `populate_cache_shadow_spec` (the buffer populate of offered recovery) and `recovery_cycle_spec`
// (the recovery cycle and the purses of the branch vault settlement); both files are deleted.
// Restore: git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '27,28p'
pub mod recovery_repeat_deploy_misfire_spec;
// Retired by the ca-canary merge of 2026-11-28 (D.1; keystone ruling; review F5): the module of
// `retry_gate_spec`, whose three tests check the retry gate of offered recovery (the file is
// deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '30,30p'
pub mod settled_membership_spec;
pub mod rholang_build_test;
pub mod same_sender_transfer_spec;
pub mod rnode_key_value_store_manager_spec;
pub mod scope_walk_metadata_reads_spec;
pub mod single_parent_casper_spec;
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-30): the module
// of `slash_recovery_spec`, whose six tests check how a slash survives a multi-parent merge and who
// issues it; slash execution arrives in B6 (v6/slash.rs:24-34) (the file is deleted). Restore:
// git show 14b867d52:casper/tests/batch2/mod.rs | sed -n '37,37p'
pub mod staging;
pub mod state_facts_spec;
pub mod validate_commit_test;
pub mod validate_test;
pub mod verdict_convergence_spec;
