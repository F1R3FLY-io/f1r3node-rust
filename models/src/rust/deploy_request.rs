use base64::engine::general_purpose::STANDARD;
use base64::Engine;
// Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
// 2026-11-29): the imports of the body-only `DeployRequest`, which retires. Restore:
// git show 14b867d52:models/src/rust/deploy_request.rs | sed -n '3,5p'
use prost::Message;
use serde::{Deserialize, Serialize};

use crate::casper::DeployDataProto;
// Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
// 2026-11-29): the imports of the body-only `DeployRequest`, which retires. Restore:
// git show 14b867d52:models/src/rust/deploy_request.rs | sed -n '10,11p'

// Added by the dev merge of 2026-11-18 (DR-138 item 18): the offered-funded
// deploy as the HTTP API carries it, the canonical base64 of its canonical
// `DeployDataProto`. It moved here from the node's web API, so that the node
// and the deploy queue share it, as dev moved `DeployRequest` here for the
// queue. A plain comment keeps the node's OpenAPI schema unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct OfferedDeployRequest {
    #[serde(rename = "deployDataProtoBase64")]
    pub deploy_data_proto_base64: String,
}

/// Added by the dev merge of 2026-11-18 (DR-138 item 18): why an offered
/// request does not decode. The messages are the node's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OfferedDeployRequestError {
    #[error("Invalid offered-funded base64: {0}")]
    Base64(String),
    #[error("Offered-funded base64 is not canonical")]
    NonCanonicalBase64,
    #[error("Invalid offered-funded protobuf: {0}")]
    Protobuf(String),
    #[error("Offered-funded protobuf is not canonical")]
    NonCanonicalProtobuf,
}

impl OfferedDeployRequest {
    /// The request that carries the encoded deploy `wire`.
    pub fn from_wire(wire: &[u8]) -> Self {
        Self {
            deploy_data_proto_base64: STANDARD.encode(wire),
        }
    }

    /// The request that carries `proto`.
    pub fn from_proto(proto: &DeployDataProto) -> Self { Self::from_wire(&proto.encode_to_vec()) }

    /// Decodes the deploy. The base64 and the protobuf must both be canonical,
    /// so one deploy has one request.
    pub fn to_proto(&self) -> Result<DeployDataProto, OfferedDeployRequestError> {
        let wire = STANDARD
            .decode(&self.deploy_data_proto_base64)
            .map_err(|error| OfferedDeployRequestError::Base64(error.to_string()))?;
        if STANDARD.encode(&wire) != self.deploy_data_proto_base64 {
            return Err(OfferedDeployRequestError::NonCanonicalBase64);
        }
        let proto = DeployDataProto::decode(wire.as_slice())
            .map_err(|error| OfferedDeployRequestError::Protobuf(error.to_string()))?;
        if proto.encode_to_vec() != wire {
            return Err(OfferedDeployRequestError::NonCanonicalProtobuf);
        }
        Ok(proto)
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
// 2026-11-29): `DeployRequest` and `DeployRequestError`, the body-only deploy of the node's route
// `POST /api/deploy` and the deploy queue's mirror of it. Both routes retire: a node that runs
// Casper refused every body-only deploy. Offers take `OfferedDeployRequest`, and gRPC `doDeploy`
// decodes a body-only deploy from its protobuf. Restore:
// git show 14b867d52:models/src/rust/deploy_request.rs | sed -n '67,125p'

#[cfg(test)]
mod tests {
    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): the imports of the tests of the retired `DeployRequest`. Restore:
    // git show 14b867d52:models/src/rust/deploy_request.rs | sed -n '129,131p'

    use super::*;
    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): the import and the sample deploy of the tests of the retired `DeployRequest`.
    // Restore:
    // git show 14b867d52:models/src/rust/deploy_request.rs | sed -n '134,148p'

    // Added by the dev merge of 2026-11-18 (DR-138 item 18): an offered request
    // carries one canonical encoding of one canonical protobuf, and each other
    // request fails with the node's message.
    #[test]
    fn an_offered_request_decodes_only_its_canonical_encoding() {
        let proto = DeployDataProto {
            term: "Nil".to_string(),
            phlo_limit: 7,
            ..Default::default()
        };
        let request = OfferedDeployRequest::from_proto(&proto);
        assert_eq!(request.to_proto(), Ok(proto.clone()));
        assert_eq!(
            OfferedDeployRequest::from_wire(&proto.encode_to_vec()),
            request
        );
        let json = serde_json::to_value(&request).expect("the request serializes");
        assert_eq!(
            json,
            serde_json::json!({ "deployDataProtoBase64": request.deploy_data_proto_base64 })
        );

        let invalid = OfferedDeployRequest {
            deploy_data_proto_base64: "!".to_string(),
        };
        assert!(invalid
            .to_proto()
            .unwrap_err()
            .to_string()
            .starts_with("Invalid offered-funded base64: "));

        let wire = proto.encode_to_vec();
        assert_ne!(wire.len() % 3, 0, "the test protobuf needs base64 padding");
        let unpadded = OfferedDeployRequest {
            deploy_data_proto_base64: base64::engine::general_purpose::STANDARD_NO_PAD
                .encode(&wire),
        };
        assert!(unpadded.to_proto().is_err());

        let mut noncanonical = wire;
        noncanonical.extend_from_slice(&[0x38, 0x00]);
        assert_eq!(
            OfferedDeployRequest::from_wire(&noncanonical).to_proto(),
            Err(OfferedDeployRequestError::NonCanonicalProtobuf)
        );
        assert_eq!(
            OfferedDeployRequestError::NonCanonicalProtobuf.to_string(),
            "Offered-funded protobuf is not canonical"
        );

        let garbage = OfferedDeployRequest::from_wire(&[0xff, 0xff, 0xff]);
        assert!(matches!(
            garbage.to_proto(),
            Err(OfferedDeployRequestError::Protobuf(_))
        ));
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): `a_signed_deploy_round_trips_through_the_request`,
    // `deploy_parameters_survive_json_and_reject_tampering` and
    // `malformed_requests_name_their_fault`, the tests of the retired `DeployRequest`. Restore:
    // git show 14b867d52:models/src/rust/deploy_request.rs | sed -n '206,299p'
}
