mod base_protection_spec;
mod finalized_protection_spec;
mod conflict_detection_perf_spec;
mod merge_number_channel_spec;
mod merging_cases;
mod rejected_sibling_chain_spec;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the issue-746 spec, whose two PoS calls in one block need the sequential play of several user
// deploys in one legacy block; the branch offered batch play gave it that play and retires, legacy
// user deploys do not run on this branch (DR-134), and the v6 executor indexes each run by its own
// changes (merge.rs). The order guard keeps its tests in conflict_set_merger.rs. Restore:
// git restore --source=14b867d52 -- casper/tests/merging/sibling_chains_order_guard_spec.rs and
// git apply ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__merging__sibling_chains_order_guard_spec.rs.merge-edits.patch
// and git show 14b867d52:casper/tests/merging/mod.rs | sed -n '7,7p'
