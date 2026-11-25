use crypto::rust::signatures::signed::{Cosigned, ToMessage};
use prost::Message;
use shared::rust::token_amount::TokenAmount;
use shared::rust::u256::U256;

use super::{check_canonical_offered_funding, encode_signing_payload, FundedDeployLimits};
use crate::casper::DeployDataProto;
use crate::rust::cost_deploy_data::DeployData;

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the signed price is dev's token
// amount, a 32-byte word, so the authorization moves to 0x0006_0004 with payload tag [0, 4]
// (decision 4). It was:
// pub const OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION: u32 = 0x0006_0003;
pub const OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION: u32 = 0x0006_0004;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the retired authorization, which
// signed an 8-byte price. The envelope decoder refuses it with an explicit message (decision 4).
pub const RETIRED_OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION: u32 = 0x0006_0003;
pub const OFFERED_FUNDED_DEPLOY_INTENT_DOMAIN: &[u8] = b"f1r3node:offered-funded-deploy-intent:v1";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct OfferedFundedDeploy {
    body: DeployData,
    funding_intent: Vec<u8>,
    #[serde(rename = "phloLimit")]
    phlo_limit: i64,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token
    // amount, serialized as a decimal string as dev shows token amounts (D6). It was
    // `#[serde(rename = "phloPrice")]` and `phlo_price: i64,`.
    #[serde(
        rename = "phloPrice",
        serialize_with = "shared::rust::decimal::signed::serialize"
    )]
    phlo_price: U256,
    #[serde(skip)]
    signing_payload: Vec<u8>,
}

impl OfferedFundedDeploy {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price parameter was
    // `phlo_price: i64`. A U256 price cannot be negative, so its nonnegative check is gone; the
    // funding check returns the signed price ceiling for the decode bound below (R1, D8).
    pub fn new(
        body: DeployData,
        funding_intent: Vec<u8>,
        phlo_limit: i64,
        phlo_price: U256,
        limits: FundedDeployLimits,
    ) -> Result<Self, String> {
        let limit = u64::try_from(phlo_limit)
            .map_err(|_| "offered phloLimit must be nonnegative".to_string())?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): these lines were
        // `let price = u64::try_from(phlo_price)`
        // `    .map_err(|_| "offered phloPrice must be nonnegative".to_string())?;` and
        // `check_canonical_offered_funding(&funding_intent, limits.funding)?;`.
        let price_ceiling = check_canonical_offered_funding(&funding_intent, limits.funding)?;
        // Added by the dev merge of 2026-11-18 (DR-138 item 22) (R1, D8): phloLimit times the
        // signed price ceiling plus the fixed one-unit fee must be a token amount, the bound that
        // execution applies (phlo_bounds.rs). The fixed fee is the schedule's one-unit fee word
        // (phlo_schedule.rs); models cannot name casper's constant, so U256::ONE stands for it.
        price_ceiling
            .mul_u64(limit)
            .and_then(|charge| charge.checked_add(U256::ONE))
            .ok_or_else(|| "offered maximum charge exceeds 2^256-1".to_string())?;
        let mut proto = body.to_message();
        proto.language.clone_from(&body.language);
        proto.phlo_limit = phlo_limit;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): was
        // `proto.phlo_price = offered_price_to_wire(price);`.
        proto.phlo_price = TokenAmount::from(phlo_price).to_wire().to_vec().into();
        if proto
            .encoded_len()
            .checked_add(prost::encoding::bytes::encoded_len(21, &funding_intent))
            .is_none_or(|size| size > limits.deploy_bytes)
        {
            return Err("funded deploy exceeds its byte limit".to_string());
        }
        let body_intent = body.envelope_intent_v61()?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the payload tag was [0, 3],
        // and the price was signed as `&price.to_be_bytes()`, an 8-byte word. The price is now a
        // 32-byte word.
        let signing_payload = encode_signing_payload(
            [0, 4],
            &[
                OFFERED_FUNDED_DEPLOY_INTENT_DOMAIN,
                &OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION.to_be_bytes(),
                &body_intent,
                &funding_intent,
                &limit.to_be_bytes(),
                &phlo_price.to_be_bytes(),
            ],
            limits.signing,
        )?;
        Ok(Self {
            body,
            funding_intent,
            phlo_limit,
            phlo_price,
            signing_payload,
        })
    }

    pub fn body(&self) -> &DeployData { &self.body }

    pub fn funding_intent(&self) -> &[u8] { &self.funding_intent }

    pub fn signing_payload_len(&self) -> usize { self.signing_payload.len() }

    pub fn phlo_limit(&self) -> i64 { self.phlo_limit }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): returned i64.
    pub fn phlo_price(&self) -> U256 { self.phlo_price }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the REV ceiling, the price
    // times the limit plus the fee, is a U256 token amount, and an overflow keeps its error. It
    // was:
    // pub fn rev_ceiling(&self, fee_rev: u128) -> Result<u128, String> {
    //     u128::try_from(self.phlo_limit)
    //         .ok()
    //         .and_then(|limit| {
    //             u128::try_from(self.phlo_price)
    //                 .ok()
    //                 .and_then(|price| limit.checked_mul(price))
    //         })
    //         .and_then(|amount| amount.checked_add(fee_rev))
    //         .ok_or_else(|| "offered REV ceiling overflows".to_string())
    // }
    pub fn rev_ceiling(&self, fee_rev: U256) -> Result<U256, String> {
        u64::try_from(self.phlo_limit)
            .ok()
            .and_then(|limit| self.phlo_price.mul_u64(limit))
            .and_then(|amount| amount.checked_add(fee_rev))
            .ok_or_else(|| "offered REV ceiling overflows".to_string())
    }

    pub fn from_proto(
        proto: DeployDataProto,
        limits: FundedDeployLimits,
    ) -> Result<Cosigned<Self>, String> {
        if proto.encoded_len() > limits.deploy_bytes {
            return Err("funded deploy exceeds its byte limit".to_string());
        }
        DeployData::from_proto_envelope(
            proto,
            OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION,
            |mut proto| {
                let funding = proto
                    .funding_intent
                    .take()
                    .ok_or_else(|| "funded deploy requires explicit funding consent".to_string())?;
                let limit = proto.phlo_limit;
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): was
                // `let price = offered_price_from_wire(&proto.phlo_price)?;`.
                let price = U256::from(TokenAmount::from_wire(&proto.phlo_price)?);
                Self::new(
                    DeployData::_from_proto(proto)?,
                    funding.to_vec(),
                    limit,
                    price,
                    limits,
                )
            },
        )
    }

    pub fn to_proto(envelope: &Cosigned<Self>) -> Result<DeployDataProto, String> {
        DeployData::to_proto_envelope(
            envelope,
            envelope.data.to_message(),
            OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION,
        )
    }
}

impl ToMessage for OfferedFundedDeploy {
    type Type = DeployDataProto;

    fn to_message(&self) -> Self::Type {
        let mut proto = self.body.to_message();
        proto.language.clone_from(&self.body.language);
        proto.phlo_limit = self.phlo_limit;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is written as
        // dev's 32-byte word with no conversion. It was:
        // proto.phlo_price = u64::try_from(self.phlo_price)
        //     .map(offered_price_to_wire)
        //     .expect("OfferedFundedDeploy::new rejects a negative phloPrice");
        proto.phlo_price = TokenAmount::from(self.phlo_price).to_wire().to_vec().into();
        proto.funding_intent = Some(self.funding_intent.clone().into());
        proto
    }

    fn envelope_intent_v61(&self) -> Result<Vec<u8>, String> { Ok(self.signing_payload.clone()) }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the conversions between the
// i64 price and dev's 32-byte word are retired with the i64 price; the price is a U256 token
// amount end to end (plan step 6, M2). They were:
// fn offered_price_to_wire(price: u64) -> prost::bytes::Bytes {
//     TokenAmount::from(price).to_wire().to_vec().into()
// }
//
// /// Added by the dev merge of 2026-11-18 (DR-138, P-PRICE): the one conversion
// /// of a `TokenAmount` price into an offered price. An offered deploy signs and
// /// settles its price in [0, i64::MAX], so a larger amount fails closed.
// pub fn offered_phlo_price(amount: &TokenAmount) -> Result<i64, String> {
//     i64::try_from(amount.as_bigint())
//         .map_err(|_| "offered phloPrice must not exceed the signed 64-bit range".to_string())
// }
//
// fn offered_price_from_wire(wire: &[u8]) -> Result<i64, String> {
//     let amount = TokenAmount::from_wire(wire)?;
//     offered_phlo_price(&amount)
// }
