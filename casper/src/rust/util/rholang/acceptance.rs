// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1 and
// correction 3; review decision Q1 (a)): the offered candidate checks (`check_offer_terms`,
// `select_signed_schedule`, `prepare_offered_candidate`), the publication, settlement and replay
// permits, the state-bound observations, the monetary cursor read and the fixed fee. The v6 gate
// and meter run the same checks on every envelope; only the offered candidate limits stay, for the
// v6 meter. Restore:
// git restore --source=14b867d52 -- casper/src/rust/util/rholang/acceptance.rs casper/src/rust/util/rholang/acceptance/tests.rs
use models::rust::phlo_intent::PhloFundingIntentV3Limits;

#[derive(Clone, Copy, Debug)]
pub struct OfferedCandidateLimits {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the V3 limits. It was:
    // pub funding: PhloFundingIntentV2Limits,
    pub funding: PhloFundingIntentV3Limits,
    pub max_phlo_limit: u64,
}
