use crypto::rust::signatures::signed::Signed;
use prost::Message;

use crate::casper::DeployDataProto;
use crate::rust::casper::protocol::casper_message::DeployData;

/// The bytes every unforgeable name a deploy creates is derived from. Two
/// deploys with equal seeds create the same names, so the seed is also the
/// identity under which at most one deploy may take effect. Proto3 omits a
/// zero field, so a deploy with no valid-after block seeds as
/// (deployer, timestamp) alone.
pub fn name_seed(deployer: &[u8], timestamp: i64, valid_after_block_number: i64) -> Vec<u8> {
    DeployDataProto {
        deployer: deployer.to_vec().into(),
        timestamp,
        valid_after_block_number,
        ..Default::default()
    }
    .encode_to_vec()
}

pub fn deploy_name_seed(deploy: &Signed<DeployData>) -> Vec<u8> {
    name_seed(
        &deploy.pk.bytes,
        deploy.data.time_stamp,
        deploy.data.valid_after_block_number,
    )
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-SEED): the domain of the
/// name seed of a protocol-6 deployment (DR-71).
pub const IDENTITY_NAME_SEED_DOMAIN: &[u8] = b"f1r3node:user-deploy-unforgeable:v6";

/// Added by the dev merge of 2026-11-18 (DR-138, P-SEED): the name seed of a
/// protocol-6 deployment. Its unforgeable names derive from its identity
/// (DR-71), so two deployments share this seed only if they share an
/// identity. A seed of `name_seed` is a protobuf encoding, whose first byte
/// is a valid tag; the first byte of this seed, `f` (0x66), has the invalid
/// wire type 6. So the two kinds of seed never collide.
pub fn identity_name_seed(identity: &[u8]) -> Vec<u8> {
    let mut seed = Vec::with_capacity(
        IDENTITY_NAME_SEED_DOMAIN
            .len()
            .saturating_add(identity.len()),
    );
    seed.extend_from_slice(IDENTITY_NAME_SEED_DOMAIN);
    seed.extend_from_slice(identity);
    seed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_covers_deployer_timestamp_and_valid_after_block() {
        let base = name_seed(&[4, 1], 7, 315);
        assert_eq!(base, name_seed(&[4, 1], 7, 315));
        assert_ne!(base, name_seed(&[4, 2], 7, 315));
        assert_ne!(base, name_seed(&[4, 1], 8, 315));
        assert_ne!(base, name_seed(&[4, 1], 7, 316));
    }

    #[test]
    fn a_zero_valid_after_block_seeds_as_deployer_and_timestamp() {
        let without = DeployDataProto {
            deployer: vec![4, 1].into(),
            timestamp: 7,
            ..Default::default()
        }
        .encode_to_vec();
        assert_eq!(name_seed(&[4, 1], 7, 0), without);
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-SEED).
    #[test]
    fn an_identity_seed_is_its_domain_and_identity() {
        let identity = [7u8; 32];
        let seed = identity_name_seed(&identity);
        assert_eq!(
            &seed[..IDENTITY_NAME_SEED_DOMAIN.len()],
            IDENTITY_NAME_SEED_DOMAIN
        );
        assert_eq!(&seed[IDENTITY_NAME_SEED_DOMAIN.len()..], identity);
        assert_ne!(identity_name_seed(&[8u8; 32]), seed);
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): no seed of
    // `name_seed` starts with the first byte of an identity seed, so a legacy
    // deploy and a protocol-6 deployment never share a seed.
    proptest::proptest! {
        #[test]
        fn a_legacy_seed_never_starts_like_an_identity_seed(
            deployer in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..70),
            timestamp in proptest::prelude::any::<i64>(),
            valid_after_block_number in proptest::prelude::any::<i64>(),
        ) {
            let seed = name_seed(&deployer, timestamp, valid_after_block_number);
            proptest::prop_assert_ne!(seed.first(), IDENTITY_NAME_SEED_DOMAIN.first());
        }
    }
}
