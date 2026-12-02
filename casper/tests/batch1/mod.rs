mod multi_parent_casper_bonding_spec;
mod multi_parent_casper_communication_spec;
mod multi_parent_casper_deploy_spec;
mod multi_parent_casper_finalization_spec;
mod silent_bonded_validator_spec;
mod multi_parent_casper_merge_spec;
mod minority_fork_recovery_spec;
mod multi_parent_casper_reporting_spec;
mod multi_parent_casper_rholang_spec;
mod multi_parent_casper_smoke_spec;
// Changed by DR-134 (DR-70): the report shape of the legacy meter (its
// PRECHARGE, USER and REFUND batches and the genesis precharge) no longer
// exists, because only offered deploys execute. DR-70 comments the historical
// spec out; offered block reports are checked by block_report_api_test and
// multi_parent_casper_reporting_spec.
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
// commented module line of `precharge_report_shape_spec`, which no compiled target included and
// whose legacy report shape DR-134 retired (the file is deleted). Restore:
// git show 14b867d52:casper/tests/batch1/mod.rs | sed -n '16,16p'
