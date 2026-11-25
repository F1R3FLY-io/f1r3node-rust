use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signatures_alg::SignaturesAlgFactory;
use crypto::rust::signatures::signed::Signed;
use prost::Message;
use serde::{Deserialize, Serialize};

use crate::casper::DeployDataProto;
use crate::rust::casper::protocol::casper_message::DeployData;
use crate::rust::deploy_parameters::validate_parameters;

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

/// A signed deploy as the HTTP API carries it: the deploy data plus the
/// hex-encoded deployer key and signature.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DeployRequest {
    pub data: DeployData,
    pub deployer: String,
    pub signature: String,
    #[serde(rename = "sigAlgorithm")]
    pub sig_algorithm: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeployRequestError {
    #[error("Invalid deploy amount: {0}")]
    Amount(String),
    #[error("Invalid deploy parameters: {0}")]
    Parameters(String),
    #[error("Public key is not valid base16 format: {0}")]
    DeployerHex(String),
    #[error("Signature is not valid base16 format: {0}")]
    SignatureHex(String),
    #[error("Signature algorithm not supported: {0}")]
    UnsupportedAlgorithm(String),
    #[error("Invalid signature: the signature does not verify for this deployer and deploy data")]
    Unverified,
}

impl DeployRequest {
    pub fn from_signed(deploy: &Signed<DeployData>) -> Self {
        Self {
            data: deploy.data.clone(),
            deployer: hex::encode(&deploy.pk.bytes),
            signature: hex::encode(&deploy.sig),
            sig_algorithm: deploy.sig_algorithm.name(),
        }
    }

    /// Decodes the request and verifies its signature.
    pub fn to_signed(&self) -> Result<Signed<DeployData>, DeployRequestError> {
        self.data
            .validate_amounts()
            .map_err(DeployRequestError::Amount)?;
        validate_parameters(&self.data.parameters)
            .map_err(|error| DeployRequestError::Parameters(error.to_string()))?;
        let pk_bytes = hex::decode(&self.deployer)
            .map_err(|error| DeployRequestError::DeployerHex(error.to_string()))?;
        let sig_bytes = hex::decode(&self.signature)
            .map_err(|error| DeployRequestError::SignatureHex(error.to_string()))?;
        let sig_algorithm = SignaturesAlgFactory::apply(&self.sig_algorithm)
            .ok_or_else(|| DeployRequestError::UnsupportedAlgorithm(self.sig_algorithm.clone()))?;
        Signed::from_signed_data(
            self.data.clone(),
            PublicKey::from_bytes(&pk_bytes),
            sig_bytes.into(),
            sig_algorithm,
        )
        .ok_or(DeployRequestError::Unverified)
    }
}

#[cfg(test)]
mod tests {
    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;

    use super::*;
    use crate::rust::deploy_parameters::{DeployParameter, RholangValue};

    fn sample_deploy_data() -> DeployData {
        DeployData {
            term: "new x in { x!(1) }".to_string(),
            time_stamp: 1,
            phlo_price: 1.into(),
            phlo_limit: 1000,
            valid_after_block_number: 0,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            parameters: Vec::new(),
        }
    }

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

    #[test]
    fn a_signed_deploy_round_trips_through_the_request() {
        let deploy = Signed::create(
            sample_deploy_data(),
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[1; 32]),
        )
        .unwrap();
        let mut request = DeployRequest::from_signed(&deploy);
        assert_eq!(request.to_signed().unwrap(), deploy);
        request.sig_algorithm = "ed25519".to_string();
        assert_eq!(
            request.to_signed().unwrap_err().to_string(),
            "Signature algorithm not supported: ed25519"
        );
    }

    #[test]
    fn deploy_parameters_survive_json_and_reject_tampering() {
        let (sk, _) = Secp256k1.new_key_pair();
        let mut data = sample_deploy_data();
        data.parameters = vec![DeployParameter {
            name: "input".into(),
            value: RholangValue::List(vec![RholangValue::Int(-42), RholangValue::Nil]),
        }];
        let signed = Signed::create(data, Box::new(Secp256k1), sk).unwrap();
        let json = serde_json::to_string(&DeployRequest::from_signed(&signed)).unwrap();
        let mut restored: DeployRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.to_signed().unwrap(), signed);
        restored.data.parameters[0].value = RholangValue::Nil;
        assert_eq!(restored.to_signed(), Err(DeployRequestError::Unverified));
        restored.data.parameters[0].name = "invalid:name".into();
        assert!(restored
            .to_signed()
            .unwrap_err()
            .to_string()
            .contains("Invalid deploy parameters"));
        assert!(
            serde_json::from_str::<DeployRequest>(&serde_json::to_string(&restored).unwrap())
                .is_err()
        );
    }

    #[test]
    fn malformed_requests_name_their_fault() {
        let base = DeployRequest {
            data: sample_deploy_data(),
            deployer: "zz".to_string(),
            signature: "00".to_string(),
            sig_algorithm: "secp256k1".to_string(),
        };
        assert!(matches!(
            base.to_signed(),
            Err(DeployRequestError::DeployerHex(_))
        ));

        let mut negative_limit = base.clone();
        negative_limit.data.phlo_limit = -1;
        assert!(matches!(
            negative_limit.to_signed(),
            Err(DeployRequestError::Amount(_))
        ));

        let bad_sig_hex = DeployRequest {
            deployer: "00".to_string(),
            signature: "zz".to_string(),
            ..base.clone()
        };
        assert!(matches!(
            bad_sig_hex.to_signed(),
            Err(DeployRequestError::SignatureHex(_))
        ));

        let unsupported = DeployRequest {
            deployer: "00".to_string(),
            signature: "00".to_string(),
            sig_algorithm: "rot13".to_string(),
            ..base.clone()
        };
        assert_eq!(
            unsupported.to_signed(),
            Err(DeployRequestError::UnsupportedAlgorithm(
                "rot13".to_string()
            ))
        );

        let (_sk, pk) = Secp256k1.new_key_pair();
        let wrong_sig = DeployRequest {
            deployer: hex::encode(&pk.bytes),
            signature: "0011".to_string(),
            ..base
        };
        assert!(wrong_sig.to_signed().is_err());
    }
}
