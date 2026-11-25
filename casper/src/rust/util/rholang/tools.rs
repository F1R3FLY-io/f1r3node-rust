// See casper/src/main/scala/coop/rchain/casper/util/rholang/Tools.scala

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::DeployData;
// Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): an envelope's
// name seed selects the seed of its format.
// use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeFormat};
use models::rust::deploy_envelope::DeployEnvelope;

pub struct Tools;

impl Tools {
    pub fn unforgeable_name_rng(
        deployer: &PublicKey,
        timestamp: i64,
        valid_after_block_number: i64,
    ) -> Blake2b512Random {
        rholang::rust::interpreter::merging::mergeable_tags::unforgeable_name_rng(
            deployer,
            timestamp,
            valid_after_block_number,
        )
    }

    pub fn deploy_name_rng(deploy: &Signed<DeployData>) -> Blake2b512Random {
        Self::unforgeable_name_rng(
            &deploy.pk,
            deploy.data.time_stamp,
            deploy.data.valid_after_block_number,
        )
    }

    pub fn rng(signature: &[u8]) -> Blake2b512Random {
        Blake2b512Random::create_from_bytes(signature)
    }

    pub fn user_envelope_rng(deploy: &DeployEnvelope) -> Blake2b512Random {
        // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): the names
        // derive from the envelope's name seed, which dev's one-deploy-per-seed
        // rule keys on. A legacy envelope now also seeds with its valid-after
        // block (dev PR #1025); a zero valid-after block seeds as before.
        // if deploy.format() == DeployEnvelopeFormat::Legacy {
        //     return Self::unforgeable_name_rng(&deploy.primary().pk, deploy.body().time_stamp);
        // }
        // Self::user_identity_rng(deploy.identity().as_bytes())
        Self::rng(&deploy.name_seed())
    }

    /// Added by DR-134 (DR-71): the names of a protocol-6 deployment come from
    /// its identity. The exploratory dry run seeds its names the same way.
    pub fn user_identity_rng(identity: &[u8]) -> Blake2b512Random {
        // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): the seed
        // comes from `identity_name_seed`, which the seed checks also use.
        // let mut seed = b"f1r3node:user-deploy-unforgeable:v6".to_vec();
        // seed.extend_from_slice(identity);
        // Self::rng(&seed)
        Self::rng(&models::rust::deploy_seed::identity_name_seed(identity))
    }
}
