use std::num::NonZeroUsize;

use super::deploy_envelope::DeployEnvelopeLimits;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the native
// evidence sections. Restore:
// git show 14b867d52:models/src/rust/cost_protocol_limits.rs | sed -n '4,4p'
use super::phlo_controls::PhloControlsLimits;
use super::phlo_intent::PhloFundingIntentLimits;
use super::phlo_wire::PhloWireLimits;
use super::signed_phlo_deploy::FundedDeployLimits;

#[derive(Clone, Copy, Debug)]
pub struct OfferedFundedProtocolLimits {
    pub envelope: DeployEnvelopeLimits,
    pub evidence: PhloWireLimits,
    // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the
    // limits of the funding-case and prepaid-delta sections, which retire with the native evidence
    // sections. The encoded authority bound keeps its value 262,144 as `V6_ENCODED_AUTHORITY_BYTES`
    // in casper production_limits.rs. Restore:
    // git show 14b867d52:models/src/rust/cost_protocol_limits.rs | sed -n '14,15p'
    pub deploy_log_events: usize,
    pub deploy_log_items: usize,
    pub deploy_log_bytes: usize,
}

pub fn offered_funded_v6_limits() -> OfferedFundedProtocolLimits {
    let controls = PhloControlsLimits {
        wire: PhloWireLimits {
            total_bytes: 65_536,
            field_bytes: 32_768,
        },
        owners: 64,
        schedules: 4,
        total_classes: 32,
    };
    let funding = PhloFundingIntentLimits {
        wire: PhloWireLimits {
            total_bytes: 262_144,
            field_bytes: 131_072,
        },
        controls,
        sources: 64,
        resource_permissions: 1_024,
        authority_nodes: 4_096,
    };
    OfferedFundedProtocolLimits {
        envelope: DeployEnvelopeLimits {
            payload: FundedDeployLimits {
                deploy_bytes: 1_048_576,
                signing: PhloWireLimits {
                    total_bytes: 524_288,
                    field_bytes: 262_144,
                },
                funding,
            },
            members: NonZeroUsize::new(64).expect("positive protocol member limit"),
        },
        evidence: PhloWireLimits {
            total_bytes: 4_194_304,
            field_bytes: 1_048_576,
        },
        // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the
        // values of the retired section limits. Restore:
        // git show 14b867d52:models/src/rust/cost_protocol_limits.rs | sed -n '57,77p'
        deploy_log_events: 65_536,
        deploy_log_items: 262_144,
        deploy_log_bytes: 8_388_608,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_limits_bound_each_nested_wire_below_its_parent() {
        let limits = offered_funded_v6_limits();
        let funding = limits.envelope.payload.funding;
        assert!(limits.envelope.payload.deploy_bytes >= funding.wire.total_bytes);
        assert!(limits.envelope.payload.signing.total_bytes >= funding.wire.total_bytes);
        assert!(funding.wire.field_bytes >= funding.controls.wire.total_bytes);
        assert!(funding.controls.wire.field_bytes <= funding.controls.wire.total_bytes);
        assert_eq!(limits.envelope.members.get(), funding.sources);
        assert!(limits.evidence.total_bytes >= limits.evidence.field_bytes);
        // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the
        // asserts on the retired section limits. Restore:
        // git show 14b867d52:models/src/rust/cost_protocol_limits.rs | sed -n '98,99p'
        assert!(limits.deploy_log_events <= limits.deploy_log_items);
        assert!(limits.deploy_log_bytes >= limits.evidence.total_bytes);
        // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the
        // assert on the retired funding-case limits. Restore:
        // git show 14b867d52:models/src/rust/cost_protocol_limits.rs | sed -n '102,105p'
    }
}
