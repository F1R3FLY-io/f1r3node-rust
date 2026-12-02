//! The deploy that the queue holds.
//!
//! Added by the dev merge of 2026-11-18 (DR-138 item 18). The node of this
//! branch takes only offered-funded deploys (DR-134), so the queue holds only
//! those. The queue decodes a submission as the node decodes one
//! (`DeployEnvelope::decode_offered_submission`) and keys it by its identity,
//! the deploy id that the node reports in its deploy answer, its block and
//! verdict events and its status lookup. A body-only deploy is decoded and
//! verified as dev decodes it, and then refused with the node's answer.

use models::casper::DeployDataProto;
use models::rust::casper::protocol::casper_message::DeployData as BodyOnlyDeployData;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
// Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
// 2026-11-29): the body-only `DeployRequest` served `from_deploy_request`, which retires. It was:
// git show 14b867d52:deploy-queue/src/deploy.rs | sed -n '14,14p'
use models::rust::deploy_request::OfferedDeployRequest;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the retired offered version is
// routed to its explicit refusal. The import was:
// use models::rust::signed_phlo_deploy::OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION;
use models::rust::signed_phlo_deploy::{
    OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION,
    RETIRED_OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION,
};
use prost::Message;
use shared::rust::token_amount::TokenAmount;

use crate::error::IntakeError;

/// The node's answer to a body-only deploy while Casper runs (DR-134).
pub const BODY_ONLY_REFUSAL: &str = "new deploys require offered-funded cost accounting";

/// An offered-funded deploy, checked as the node checks a submission before
/// its own admission rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedDeploy {
    envelope: DeployEnvelope,
    id: Vec<u8>,
    phlo_price: TokenAmount,
    phlo_limit: i64,
    wire: Vec<u8>,
}

impl QueuedDeploy {
    /// Decodes an offered-funded submission: the fixed v6 byte limit, the
    /// offered-funded format, the signatures and the canonical encoding.
    pub fn offered(proto: DeployDataProto) -> Result<Self, IntakeError> {
        let wire = proto.encode_to_vec();
        let envelope = DeployEnvelope::decode_offered_submission(proto)
            .map_err(IntakeError::IllegalArgument)?;
        let DeployEnvelopeRef::OfferedFunded(offer) = envelope.view() else {
            return Err(IntakeError::IllegalArgument(
                "expected offered-funded envelope".to_string(),
            ));
        };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the signed price is a U256, which
        // dev's TokenAmount holds without loss, so the nonnegative refusal is gone. It was:
        // let phlo_price = u64::try_from(offer.data.phlo_price())
        //     .map(TokenAmount::from)
        //     .map_err(|_| {
        //         IntakeError::IllegalArgument("offered phloPrice must be nonnegative".to_string())
        //     })?;
        let phlo_price = TokenAmount::from(offer.data.phlo_price());
        let phlo_limit = offer.data.phlo_limit();
        Ok(Self {
            id: envelope.identity().as_bytes().to_vec(),
            envelope,
            phlo_price,
            phlo_limit,
            wire,
        })
    }

    /// The deploy that the node's `POST /api/deploy/offered` takes.
    pub fn from_offered_request(request: &OfferedDeployRequest) -> Result<Self, IntakeError> {
        let proto = request
            .to_proto()
            .map_err(|error| IntakeError::IllegalArgument(error.to_string()))?;
        Self::offered(proto)
    }

    /// The deploy that a gRPC `doDeploy` call carries, taken as the node's
    /// `submit_deploy` takes it: an offered-funded authorization is decoded as
    /// an offered deploy, and any other deploy is decoded and verified as dev
    /// decodes it and then refused, as the node refuses it.
    pub fn from_deploy_proto(proto: DeployDataProto) -> Result<Self, IntakeError> {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a retired offered authorization
        // goes to the offered decoder too, which refuses it with the message that names its
        // replacement (decision 4); the body-only decoder would refuse it as a legacy deploy. It
        // was:
        // let offered = proto
        //     .authorization_v61
        //     .as_ref()
        //     .is_some_and(|authorization| {
        //         authorization.format_version == OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION
        //     });
        let offered = proto
            .authorization_v61
            .as_ref()
            .is_some_and(|authorization| {
                matches!(
                    authorization.format_version,
                    OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION
                        | RETIRED_OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION
                )
            });
        if offered {
            return Self::offered(proto);
        }
        BodyOnlyDeployData::from_proto(proto).map_err(IntakeError::IllegalArgument)?;
        Err(IntakeError::IllegalArgument(BODY_ONLY_REFUSAL.to_string()))
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): `from_deploy_request`, the decode of the retired body-only routes, which refused
    // every deploy. A body-only deploy still reaches the queue on gRPC `doDeploy`, which
    // `from_deploy_proto` refuses. Restore:
    // git show 14b867d52:deploy-queue/src/deploy.rs | sed -n '111,118p'

    /// The deploy id, which the node keys the deploy by.
    pub fn id(&self) -> &[u8] { &self.id }

    /// The key of the primary signer, which the node reports as the deployer.
    pub fn deployer(&self) -> &[u8] { &self.envelope.primary().pk.bytes }

    pub fn shard_id(&self) -> &str { &self.envelope.body().shard_id }

    /// The signed price per phlo.
    pub fn phlo_price(&self) -> &TokenAmount { &self.phlo_price }

    /// The signed phlo limit.
    pub fn phlo_limit(&self) -> i64 { self.phlo_limit }

    pub fn valid_after_block_number(&self) -> i64 { self.envelope.body().valid_after_block_number }

    pub fn expiration_timestamp(&self) -> Option<i64> { self.envelope.body().expiration_timestamp }

    pub fn is_expired_at(&self, now_millis: i64) -> bool {
        self.envelope.body().is_expired_at(now_millis)
    }

    /// The canonical `DeployDataProto` encoding, which the queue stores and
    /// releases unchanged.
    pub fn wire(&self) -> &[u8] { &self.wire }
}

/// The node request that releases a stored deploy.
pub fn release_request(stored: &[u8]) -> OfferedDeployRequest {
    OfferedDeployRequest::from_wire(stored)
}
