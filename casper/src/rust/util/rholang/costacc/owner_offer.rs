// Added by DR-134 (DR-66 item 2): the owner-direct offer of a client.
//
// On protocol 6 a node accepts only offered-funded deploys. A client such as
// `node deploy` signs an owner-direct offer: the signer's own vault funds every
// class of the signer's own principal lane, under the genesis schedule of the
// shard at the signed price. The REV ceiling of the offer is the phlo limit
// times the price plus the fixed fee. The source caps and the total exposure
// equal that ceiling, so the owner consents to the same maximum cost as a dev
// deploy with the same phlo limit and price.
//
// Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
// owner-direct offer retires. Its one source is not a paying wallet, so every protocol-6 node
// refuses its intent, and the node CLI signs the exact offer of `DeployRuntime::offer`
// (casper/src/rust/util/comm/deploy_runtime.rs). The module keeps the default resource schedule and
// policy of the shipped configurations. The text above described the retired offer.

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; the user's
// ruling of 2026-11-29): the imports of the retired owner-direct offer retire. It was:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/owner_offer.rs | sed -n '11,45p'
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleError, PhloScheduleV1};
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    native_resource_compatibility_rule, NativePhloDimension,
};
use shared::rust::u256::U256;

/// The network of the default resource schedule.
pub const DEFAULT_RESOURCE_NETWORK: &[u8] = b"test";

/// The resource schedule of the shipped configurations for `shard`: the native
/// classes compute, introduction, transfer and trace at weight 1, settled in
/// atomic REV at 8 decimals under the native compatibility rule. The schedule
/// has price 0, as a genesis policy stores it.
pub fn default_resource_schedule(shard: &str) -> PhloScheduleV1<'_> {
    let identities: [&[u8]; 4] = [b"compute", b"introduction", b"transfer", b"trace"];
    PhloScheduleV1 {
        protocol_version: 6,
        network: DEFAULT_RESOURCE_NETWORK,
        shard: shard.as_bytes(),
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: 8,
        classes: NativePhloDimension::ALL
            .into_iter()
            .zip(identities)
            .map(|(dimension, identity)| dimension.resource_class(identity, 1))
            .collect(),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token
        // amount. It was:
        // actual_price: 0,
        actual_price: U256::ZERO,
        compatibility_rule: native_resource_compatibility_rule(),
    }
}

/// The active protocol-6 genesis policy of the default resource schedule. The
/// shipped configurations carry its hexadecimal encoding as `resource-policy`.
pub fn default_resource_policy(shard: &str) -> Result<PhloGenesisPolicy, PhloScheduleError> {
    Ok(
        PhloGenesisPolicy::from_schedule(&default_resource_schedule(shard))?
            .with_offered_funded_v6_active(),
    )
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; the user's
// ruling of 2026-11-29): the owner-direct offer `owner_direct_offer` and its error helper. Every
// protocol-6 node refuses the offer's intent, and the node CLI signs the exact offer of
// `DeployRuntime::offer`. The custody key of the retired `vault_payer` (vault_payer.rs:120-124 and
// :136-140) is not kept either, because the offer was its only user. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/owner_offer.rs | sed -n '85,212p'

#[cfg(test)]
mod tests {
    use super::*;

    // Retired by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): `body`,
    // the deploy body of the retired owner-direct offer tests. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/costacc/owner_offer.rs | sed -n '217,229p'

    #[test]
    fn the_default_resource_policy_binds_protocol_6_and_the_shard() {
        let policy = default_resource_policy("root").expect("the default policy forms");
        assert!(policy.offered_funded_v6_active());
        policy
            .validate_context(6, "root", 8)
            .expect("the default policy binds protocol 6, the shard and 8 decimals");
        assert!(policy.validate_context(6, "other", 8).is_err());
        let encoded = policy.encode().expect("the default policy encodes");
        assert_eq!(
            PhloGenesisPolicy::decode(&encoded).expect("the default policy decodes"),
            policy
        );
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
    // tests of the retired owner-direct offer. Its ceiling refusal moved to the exact offer of the
    // node CLI (casper/tests/v6/gate_spec.rs,
    // the_cli_offer_refuses_a_ceiling_above_2_pow_256_minus_1), and
    // the_cli_intent_on_protocol_6_passes_b1 checks the caps, the fee, the resources and the
    // conversion of the exact intent. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/costacc/owner_offer.rs | sed -n '245,375p'
}
