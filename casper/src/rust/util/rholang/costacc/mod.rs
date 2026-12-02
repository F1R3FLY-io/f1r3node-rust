// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
// `CheckBalance` system deploy, which nothing uses after the change: its only users were dev's
// balance tests in runtime_manager_test.rs, which retire. Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/check_balance.rs
// pub mod check_balance;
pub mod close_block_deploy;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the
// conversion module (REV stacks; the gate refuses conversion parts). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/conversion.rs casper/src/rust/util/rholang/costacc/conversion
// pub mod conversion;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2): direct
// wallet funding (REV stacks; the v6 meter funds owners). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/direct_wallet_funding.rs casper/src/rust/util/rholang/costacc/direct_wallet_funding
// pub mod direct_wallet_funding;
// Added by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2): the
// exploratory dry run moved here from direct_wallet_funding/execution/dry_run.rs, which retires.
pub mod dry_run;
pub mod genesis_resource_policy;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the
// monetary cursor (vault settlement). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/monetary_cursor.rs
// pub mod monetary_cursor;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the offered
// acceptance recorder, which nothing writes after the change. Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/offered_acceptance.rs
// pub mod offered_acceptance;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the offered
// candidate assembler (the branch producer retires). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/offered_candidate.rs
// pub mod offered_candidate;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the offered
// settlement context. Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/offered_context.rs
// pub mod offered_context;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): offered
// grants (grants survive through Greg's grant.rs). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/offered_grants.rs
// pub mod offered_grants;
pub mod offered_evidence;
pub mod offered_only;
pub mod owner_offer;
pub mod production_limits;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): prepaid
// receipts (REV stacks). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/prepaid_receipts.rs casper/src/rust/util/rholang/costacc/prepaid_receipts
// pub mod prepaid_receipts;
pub mod slash_deploy;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the purse
// supply (vault settlement). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/supply.rs
// pub mod supply;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the supply
// reader (vault settlement). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/supply_reader.rs
// pub mod supply_reader;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the v6 merge
// rule (order-then-execute replaces it). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/v6_merge
// pub mod v6_merge;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the vault
// cost deploy (vault settlement). Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/vault_cost_deploy.rs casper/src/rust/util/rholang/costacc/vault_cost_deploy
// pub mod vault_cost_deploy;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the vault
// payer. Its custody key retires with the owner-direct offer, its only user (owner_offer.rs).
// Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/costacc/vault_payer.rs
// pub mod vault_payer;
