use super::context::{SchemeSignature, SuiteCrypto};
use super::ids::{BackendId, SchemeId, SuiteId};
use super::scheme::{Domain, SignedMessageKind};
use crate::rust::hash::blake2b256::Blake2b256;
use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;

const SHARD: &str = "root";
const MESSAGE: &[u8] = b"f1r3node golden vector";
const SECP256K1_SECRET_KEY: &str =
    "a68a6e6cca30f81bd24a719f3145d20e8424bd7b396309b0708a16c7d8000b76";
const ML_DSA_87_SEED: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

const DEPLOY_DOMAIN: &str = "663172336e6f64652d7369672d763100000004726f6f7401";
const BLOCK_DOMAIN: &str = "663172336e6f64652d7369672d763100000004726f6f7402";
const HANDSHAKE_DOMAIN: &str = "663172336e6f64652d7369672d763100000004726f6f7403";

const SECP256K1_PUBLIC_KEY: &str = "04f700a417754b775d95421973bdbdadb2d23c8a5af46f1829b1431f5c136e549e8a0d61aa0c793f1a614f8e437711c7758473c6ceb0859ac7e9e07911ca66b5c4";
const ML_DSA_87_PUBLIC_KEY_BLAKE2B_256: &str =
    "ab4174eea745738cffe318d5b17449d978ed1f45ced65739d21768ef87b1e06b";
const SECP256K1_DEPLOY_PREIMAGE: &str =
    "e2ac3b6b5308c223c71b4016fe952338424cadbbf8ccd6f11b9e3916674dc3f3";
const SECP256K1_DEPLOY_SIGNATURE: &str = "30440220430b19726c487ab97d78d0e64a5a889bcb3fc302fd1cc2619d808d2b0ee1a2c50220750f9cd1a4a802f18f980fbfa5f86ea2037110079f1d549aa7c135a6478835bd";
const ML_DSA_87_DEPLOY_SIGNATURE: &str = include_str!("testdata/ml_dsa_87_deploy_signature.hex");

struct SuiteVector {
    suite: SuiteId,
    digest_len: usize,
    message_digest: &'static str,
    key_identifier: &'static str,
}

const SUITE_VECTORS: [SuiteVector; 4] = [
    SuiteVector {
        suite: SuiteId::Classical1,
        digest_len: 32,
        message_digest: "9df08e1a499ac983c51203247b1058ca80b23a3779deaa6bddf34286f5d8e061",
        key_identifier: "30c7c5355d5cf1ef27dd6b8b584f35842affb36957d2e6817121245635f38b5a",
    },
    SuiteVector {
        suite: SuiteId::Pq1,
        digest_len: 32,
        message_digest: "9df08e1a499ac983c51203247b1058ca80b23a3779deaa6bddf34286f5d8e061",
        key_identifier: "b1c3e3567ff087a02f8e541421ebe1614d0c69b74dcce5c3b3a5dcff13e07098",
    },
    SuiteVector {
        suite: SuiteId::Cnsa2V1,
        digest_len: 48,
        message_digest: "d7599818e9a41c4d12dbc46ee185e8c803c67f864f982981a7b1dd4496a6a71c5bbf2dbc3ec73c83f3e1e2aede26c652",
        key_identifier: "06ae565ca515c89871001c064018862fa1c07d977752a971c2d58afbaa8f6516e81383fdf8b17e13b1392e3d2134f00f",
    },
    SuiteVector {
        suite: SuiteId::Hybrid1,
        digest_len: 32,
        message_digest: "9df08e1a499ac983c51203247b1058ca80b23a3779deaa6bddf34286f5d8e061",
        key_identifier: "5e01ce892586881bfe24f479c92af990f50e962f64a206b303eb494d89ddadbb",
    },
];

fn secret_key(scheme: SchemeId) -> PrivateKey {
    let hex = match scheme {
        SchemeId::Secp256k1 => SECP256K1_SECRET_KEY,
        SchemeId::MlDsa87 => ML_DSA_87_SEED,
    };
    PrivateKey::from_bytes(&hex::decode(hex).expect("the secret key is valid hex"))
}

fn secret_keys(crypto: &SuiteCrypto) -> Vec<PrivateKey> {
    crypto
        .suite()
        .signatures
        .iter()
        .map(|scheme| secret_key(*scheme))
        .collect()
}

fn public_keys(crypto: &SuiteCrypto) -> Vec<PublicKey> {
    crypto
        .to_public(&secret_keys(crypto))
        .expect("the fixed keys are valid")
}

fn contexts(suite: SuiteId) -> Vec<SuiteCrypto> {
    let contexts: Vec<SuiteCrypto> = BackendId::ALL
        .iter()
        .filter_map(|backend| SuiteCrypto::new(suite, *backend).ok())
        .collect();
    assert!(!contexts.is_empty(), "no backend provides {}", suite.name());
    contexts
}

fn deploy_domain() -> Domain { Domain::new(SHARD, SignedMessageKind::Deploy) }

fn stored_signature(scheme: SchemeId) -> SchemeSignature {
    let hex = match scheme {
        SchemeId::Secp256k1 => SECP256K1_DEPLOY_SIGNATURE,
        SchemeId::MlDsa87 => ML_DSA_87_DEPLOY_SIGNATURE.trim(),
    };
    SchemeSignature {
        scheme,
        bytes: hex::decode(hex).expect("the stored signature is valid hex"),
    }
}

#[test]
fn signing_domains_are_unchanged() {
    for (kind, expected) in [
        (SignedMessageKind::Deploy, DEPLOY_DOMAIN),
        (SignedMessageKind::Block, BLOCK_DOMAIN),
        (SignedMessageKind::Handshake, HANDSHAKE_DOMAIN),
    ] {
        assert_eq!(hex::encode(Domain::new(SHARD, kind).as_bytes()), expected);
    }
}

#[test]
fn every_backend_derives_the_same_public_keys() {
    for vector in &SUITE_VECTORS {
        for crypto in contexts(vector.suite) {
            for (scheme, key) in crypto.suite().signatures.iter().zip(public_keys(&crypto)) {
                match scheme {
                    SchemeId::Secp256k1 => {
                        assert_eq!(hex::encode(&key.bytes), SECP256K1_PUBLIC_KEY)
                    }
                    SchemeId::MlDsa87 => {
                        assert_eq!(key.bytes.len(), 2592);
                        assert_eq!(
                            hex::encode(Blake2b256::hash(key.bytes.to_vec())),
                            ML_DSA_87_PUBLIC_KEY_BLAKE2B_256
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn every_backend_computes_the_same_digests_and_identifiers() {
    for vector in &SUITE_VECTORS {
        for crypto in contexts(vector.suite) {
            let label = format!("{} on {}", vector.suite.name(), crypto.backend().name());
            assert_eq!(crypto.digest_len(), vector.digest_len, "{label}");
            assert_eq!(
                hex::encode(crypto.digest(MESSAGE)),
                vector.message_digest,
                "{label}"
            );
            let identifier = crypto
                .key_identifier(&public_keys(&crypto))
                .expect("one key for each scheme");
            assert_eq!(identifier.len(), vector.digest_len, "{label}");
            assert_eq!(hex::encode(identifier), vector.key_identifier, "{label}");
        }
    }
}

#[test]
fn the_secp256k1_preimage_and_signature_are_unchanged() {
    for crypto in contexts(SuiteId::Classical1) {
        let scheme = crypto.schemes()[0];
        assert_eq!(
            hex::encode(scheme.preimage(&deploy_domain(), MESSAGE)),
            SECP256K1_DEPLOY_PREIMAGE
        );
        let signatures = crypto
            .sign(&secret_keys(&crypto), &deploy_domain(), MESSAGE)
            .expect("the fixed key signs");
        assert_eq!(
            hex::encode(&signatures[0].bytes),
            SECP256K1_DEPLOY_SIGNATURE
        );
    }
}

#[test]
fn the_ml_dsa_87_preimage_is_the_domain_and_the_message() {
    for crypto in contexts(SuiteId::Pq1) {
        let mut expected = hex::decode(DEPLOY_DOMAIN).expect("the domain is valid hex");
        expected.extend_from_slice(MESSAGE);
        assert_eq!(
            crypto.schemes()[0].preimage(&deploy_domain(), MESSAGE),
            expected
        );
    }
}

#[test]
fn every_backend_accepts_the_stored_signatures() {
    for vector in &SUITE_VECTORS {
        for crypto in contexts(vector.suite) {
            let label = format!("{} on {}", vector.suite.name(), crypto.backend().name());
            let signatures: Vec<SchemeSignature> = crypto
                .suite()
                .signatures
                .iter()
                .map(|scheme| stored_signature(*scheme))
                .collect();
            let keys = public_keys(&crypto);
            assert!(
                crypto.verify(&keys, &deploy_domain(), MESSAGE, &signatures),
                "{label}"
            );
            assert!(
                !crypto.verify(&keys, &deploy_domain(), b"another message", &signatures),
                "{label}"
            );
            assert!(
                !crypto.verify(
                    &keys,
                    &Domain::new(SHARD, SignedMessageKind::Block),
                    MESSAGE,
                    &signatures
                ),
                "{label}"
            );
            assert!(
                !crypto.verify(
                    &keys,
                    &Domain::new("other", SignedMessageKind::Deploy),
                    MESSAGE,
                    &signatures
                ),
                "{label}"
            );
        }
    }
}

#[test]
fn a_fresh_signature_from_every_backend_verifies_on_every_backend() {
    for vector in &SUITE_VECTORS {
        let contexts = contexts(vector.suite);
        for signer in &contexts {
            let signatures = signer
                .sign(&secret_keys(signer), &deploy_domain(), MESSAGE)
                .expect("the fixed keys sign");
            for verifier in &contexts {
                assert!(
                    verifier.verify(
                        &public_keys(verifier),
                        &deploy_domain(),
                        MESSAGE,
                        &signatures
                    ),
                    "{} signed on {}, verified on {}",
                    vector.suite.name(),
                    signer.backend().name(),
                    verifier.backend().name()
                );
            }
        }
    }
}
