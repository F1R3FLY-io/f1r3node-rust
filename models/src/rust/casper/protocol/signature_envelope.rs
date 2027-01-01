use crypto::rust::suite::context::SchemeSignature;
use crypto::rust::suite::ids::{SchemeId, SuiteId};
use crypto::rust::suite::registry;
use prost::bytes::Bytes;

use crate::casper::SchemeSignatureProto;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureEnvelope {
    suite: SuiteId,
    signatures: Vec<SchemeSignature>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireSignatures {
    pub sig_algorithm: String,
    pub sig: Bytes,
    pub signatures: Vec<SchemeSignatureProto>,
}

impl SignatureEnvelope {
    pub fn new(suite: SuiteId, signatures: Vec<SchemeSignature>) -> Result<Self, String> {
        let expected = registry::suite(suite).signatures;
        if signatures.len() != expected.len() {
            return Err(format!(
                "suite {} needs {} signatures, not {}",
                suite.name(),
                expected.len(),
                signatures.len()
            ));
        }
        for (position, (signature, scheme)) in signatures.iter().zip(expected).enumerate() {
            if signature.scheme != *scheme {
                return Err(format!(
                    "signature {position} of suite {} must be {}, not {}",
                    suite.name(),
                    scheme.name(),
                    signature.scheme.name()
                ));
            }
            if signature.bytes.is_empty() {
                return Err(format!(
                    "signature {position} of suite {} is empty",
                    suite.name()
                ));
            }
        }
        Ok(SignatureEnvelope { suite, signatures })
    }

    pub fn suite(&self) -> SuiteId { self.suite }

    pub fn signatures(&self) -> &[SchemeSignature] { &self.signatures }

    pub fn to_wire(&self) -> WireSignatures {
        WireSignatures {
            sig_algorithm: self.suite.name().to_string(),
            sig: Bytes::new(),
            signatures: self
                .signatures
                .iter()
                .map(|signature| SchemeSignatureProto {
                    scheme: signature.scheme.name().to_string(),
                    sig: Bytes::copy_from_slice(&signature.bytes),
                })
                .collect(),
        }
    }

    pub fn from_wire(
        shard_suite: SuiteId,
        sig_algorithm: &str,
        sig: &[u8],
        signatures: &[SchemeSignatureProto],
    ) -> Result<Self, String> {
        if sig_algorithm != shard_suite.name() {
            return Err(format!(
                "the message names {sig_algorithm}, and the suite of the shard is {}",
                shard_suite.name()
            ));
        }
        if !sig.is_empty() {
            return Err(format!(
                "a message of suite {} must leave the single signature field empty",
                shard_suite.name()
            ));
        }
        let parsed = signatures
            .iter()
            .enumerate()
            .map(|(position, signature)| {
                SchemeId::from_name(&signature.scheme)
                    .map(|scheme| SchemeSignature {
                        scheme,
                        bytes: signature.sig.to_vec(),
                    })
                    .ok_or_else(|| {
                        format!(
                            "signature {position} names an unknown scheme {}",
                            signature.scheme
                        )
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(shard_suite, parsed)
    }
}

pub fn is_suite_name(sig_algorithm: &str) -> bool { SuiteId::from_name(sig_algorithm).is_some() }

#[cfg(test)]
mod tests {
    use crypto::rust::suite::context::SuiteCrypto;
    use crypto::rust::suite::ids::BackendId;
    use crypto::rust::suite::scheme::{Domain, SignedMessageKind};
    use prost::Message;

    use super::*;
    use crate::casper::{BlockMessageProto, DeployCosignature, DeployDataProto, Signature};

    const SUITES: [SuiteId; 4] = [
        SuiteId::Classical1,
        SuiteId::Pq1,
        SuiteId::Cnsa2V1,
        SuiteId::Hybrid1,
    ];

    fn signed(
        suite: SuiteId,
        message: &[u8],
    ) -> (
        SuiteCrypto,
        Vec<crypto::rust::public_key::PublicKey>,
        SignatureEnvelope,
    ) {
        let crypto = SuiteCrypto::new(suite, BackendId::AwsLc).expect("the suite is available");
        let keys = crypto.generate().expect("keys are generated");
        let domain = Domain::new("test-shard", SignedMessageKind::Block);
        let signatures = crypto
            .sign(&keys.secret, &domain, message)
            .expect("the message is signed");
        let envelope = SignatureEnvelope::new(suite, signatures).expect("one signature per scheme");
        (crypto, keys.public, envelope)
    }

    #[test]
    fn an_envelope_round_trips_through_each_message_for_every_suite() {
        for suite in SUITES {
            let message = b"the bytes that are signed";
            let (crypto, public, envelope) = signed(suite, message);
            let wire = envelope.to_wire();
            assert_eq!(wire.sig_algorithm, suite.name());
            assert!(wire.sig.is_empty());
            assert_eq!(
                wire.signatures.len(),
                registry::suite(suite).signatures.len()
            );

            let block = BlockMessageProto {
                sig: wire.sig.clone(),
                sig_algorithm: wire.sig_algorithm.clone(),
                signatures: wire.signatures.clone(),
                ..Default::default()
            };
            let block = BlockMessageProto::decode(block.encode_to_vec().as_slice()).unwrap();
            let deploy = DeployDataProto {
                sig: wire.sig.clone(),
                sig_algorithm: wire.sig_algorithm.clone(),
                signatures: wire.signatures.clone(),
                ..Default::default()
            };
            let deploy = DeployDataProto::decode(deploy.encode_to_vec().as_slice()).unwrap();
            let cosignature = DeployCosignature {
                sig: wire.sig.clone(),
                sig_algorithm: wire.sig_algorithm.clone(),
                signatures: wire.signatures.clone(),
                ..Default::default()
            };
            let cosignature =
                DeployCosignature::decode(cosignature.encode_to_vec().as_slice()).unwrap();
            let approval = Signature {
                sig: wire.sig.clone(),
                algorithm: wire.sig_algorithm.clone(),
                signatures: wire.signatures.clone(),
                ..Default::default()
            };
            let approval = Signature::decode(approval.encode_to_vec().as_slice()).unwrap();

            let read = [
                SignatureEnvelope::from_wire(
                    suite,
                    &block.sig_algorithm,
                    &block.sig,
                    &block.signatures,
                ),
                SignatureEnvelope::from_wire(
                    suite,
                    &deploy.sig_algorithm,
                    &deploy.sig,
                    &deploy.signatures,
                ),
                SignatureEnvelope::from_wire(
                    suite,
                    &cosignature.sig_algorithm,
                    &cosignature.sig,
                    &cosignature.signatures,
                ),
                SignatureEnvelope::from_wire(
                    suite,
                    &approval.algorithm,
                    &approval.sig,
                    &approval.signatures,
                ),
            ];
            let domain = Domain::new("test-shard", SignedMessageKind::Block);
            for envelope_read in read {
                let envelope_read = envelope_read.expect("the envelope is accepted");
                assert_eq!(envelope_read, envelope);
                assert!(crypto.verify(&public, &domain, message, envelope_read.signatures()));
                assert!(!crypto.verify(
                    &public,
                    &domain,
                    b"other bytes",
                    envelope_read.signatures()
                ));
            }
        }
    }

    #[test]
    fn a_message_without_the_list_keeps_its_bytes() {
        let block = BlockMessageProto {
            sig: Bytes::from_static(&[1, 2, 3]),
            sig_algorithm: "secp256k1".to_string(),
            shard_id: "root".to_string(),
            ..Default::default()
        };
        assert_eq!(
            hex::encode(block.encode_to_vec()),
            "3a030102034209736563703235366b314a04726f6f74"
        );
        let deploy = DeployDataProto {
            sig: Bytes::from_static(&[1, 2, 3]),
            sig_algorithm: "secp256k1".to_string(),
            ..Default::default()
        };
        assert_eq!(
            hex::encode(deploy.encode_to_vec()),
            "22030102032a09736563703235366b31"
        );
    }

    #[test]
    fn a_message_of_another_suite_is_refused() {
        let (_, _, envelope) = signed(SuiteId::Pq1, b"message");
        let wire = envelope.to_wire();
        let error = SignatureEnvelope::from_wire(
            SuiteId::Hybrid1,
            &wire.sig_algorithm,
            &wire.sig,
            &wire.signatures,
        )
        .unwrap_err();
        assert_eq!(
            error,
            "the message names pq-1, and the suite of the shard is hybrid-1"
        );
        let error =
            SignatureEnvelope::from_wire(SuiteId::Pq1, "secp256k1", &wire.sig, &wire.signatures)
                .unwrap_err();
        assert_eq!(
            error,
            "the message names secp256k1, and the suite of the shard is pq-1"
        );
    }

    #[test]
    fn a_message_that_also_fills_the_single_signature_is_refused() {
        let (_, _, envelope) = signed(SuiteId::Pq1, b"message");
        let wire = envelope.to_wire();
        let error =
            SignatureEnvelope::from_wire(SuiteId::Pq1, &wire.sig_algorithm, &[1], &wire.signatures)
                .unwrap_err();
        assert!(
            error.contains("must leave the single signature field empty"),
            "{error}"
        );
    }

    #[test]
    fn a_list_that_is_not_one_signature_per_scheme_in_suite_order_is_refused() {
        let (_, _, envelope) = signed(SuiteId::Hybrid1, b"message");
        let wire = envelope.to_wire();
        assert_eq!(wire.signatures.len(), 2);
        let read = |list: &[SchemeSignatureProto]| {
            SignatureEnvelope::from_wire(SuiteId::Hybrid1, &wire.sig_algorithm, &wire.sig, list)
        };

        assert_eq!(
            read(&[]).unwrap_err(),
            "suite hybrid-1 needs 2 signatures, not 0"
        );
        assert_eq!(
            read(&wire.signatures[..1]).unwrap_err(),
            "suite hybrid-1 needs 2 signatures, not 1"
        );
        let mut three = wire.signatures.clone();
        three.push(wire.signatures[0].clone());
        assert_eq!(
            read(&three).unwrap_err(),
            "suite hybrid-1 needs 2 signatures, not 3"
        );

        let swapped = vec![wire.signatures[1].clone(), wire.signatures[0].clone()];
        assert!(read(&swapped)
            .unwrap_err()
            .starts_with("signature 0 of suite hybrid-1 must be"));

        let mut unknown = wire.signatures.clone();
        unknown[1].scheme = "ml-dsa-99".to_string();
        assert_eq!(
            read(&unknown).unwrap_err(),
            "signature 1 names an unknown scheme ml-dsa-99"
        );

        let mut empty = wire.signatures.clone();
        empty[0].sig = Bytes::new();
        assert_eq!(
            read(&empty).unwrap_err(),
            "signature 0 of suite hybrid-1 is empty"
        );
    }

    #[test]
    fn a_suite_name_is_told_from_an_algorithm_name() {
        for suite in SUITES {
            assert!(is_suite_name(suite.name()));
        }
        assert!(!is_suite_name("secp256k1"));
        assert!(!is_suite_name(""));
    }
}
