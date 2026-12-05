use crate::rust::hash::blake2b256::Blake2b256;
use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;
use crate::rust::signatures::signatures_alg::{SignaturesAlg, SignaturesAlgFactory};

const SECRET_KEY: &str = "a68a6e6cca30f81bd24a719f3145d20e8424bd7b396309b0708a16c7d8000b76";
const MESSAGE: &[u8] = b"f1r3node golden vector";

const PUBLIC_KEY: &str = "04f700a417754b775d95421973bdbdadb2d23c8a5af46f1829b1431f5c136e549e8a0d61aa0c793f1a614f8e437711c7758473c6ceb0859ac7e9e07911ca66b5c4";
const MESSAGE_DIGEST: &str = "9df08e1a499ac983c51203247b1058ca80b23a3779deaa6bddf34286f5d8e061";
const SECP256K1_SIGNATURE: &str = "30450221009cdbe9a6363cdd83b66ba3c809afebf191422e6d55aa182fd6044ef162d0112502205203b3c17f0a385bb7e7191a5cbb33f741bd5d432fb6624bacd3107ac49fc971";
const SECP256K1_ETH_SIGNATURE: &str = "9cdbe9a6363cdd83b66ba3c809afebf191422e6d55aa182fd6044ef162d011255203b3c17f0a385bb7e7191a5cbb33f741bd5d432fb6624bacd3107ac49fc971";

fn secret_key() -> PrivateKey {
    PrivateKey::from_bytes(&hex::decode(SECRET_KEY).expect("the secret key is valid hex"))
}

fn algorithm(name: &str) -> Box<dyn SignaturesAlg> {
    SignaturesAlgFactory::apply(name).expect("the algorithm is registered")
}

#[test]
fn accepted_names_are_unchanged() {
    for (requested, canonical) in [
        ("secp256k1", "secp256k1"),
        ("secp256k1:eth", "secp256k1:eth"),
        ("secp256k1-eth", "secp256k1:eth"),
    ] {
        assert_eq!(algorithm(requested).name(), canonical);
    }
    for rejected in ["", "ed25519", "SECP256K1", "secp256k1 ", "ml-dsa-87", "rsa"] {
        assert!(
            SignaturesAlgFactory::apply(rejected).is_none(),
            "{rejected:?} must not resolve"
        );
    }
}

#[cfg(feature = "schnorr_secp256k1_experimental")]
#[test]
fn accepted_experimental_names_are_unchanged() {
    for name in ["schnorr-secp256k1", "frost-secp256k1"] {
        assert_eq!(algorithm(name).name(), name);
    }
}

#[cfg(not(feature = "schnorr_secp256k1_experimental"))]
#[test]
fn experimental_names_do_not_resolve_without_the_feature() {
    for name in ["schnorr-secp256k1", "frost-secp256k1"] {
        assert!(SignaturesAlgFactory::apply(name).is_none());
    }
}

#[test]
fn signature_lengths_are_unchanged() {
    assert_eq!(algorithm("secp256k1").sig_length(), 32);
    assert_eq!(algorithm("secp256k1:eth").sig_length(), 32);
}

#[test]
fn public_key_derivation_is_unchanged() {
    for name in ["secp256k1", "secp256k1:eth"] {
        let public_key = algorithm(name).to_public(&secret_key());
        assert_eq!(hex::encode(&public_key.bytes), PUBLIC_KEY, "{name}");
    }
}

#[test]
fn message_digest_is_unchanged() {
    assert_eq!(
        hex::encode(Blake2b256::hash(MESSAGE.to_vec())),
        MESSAGE_DIGEST
    );
}

#[test]
fn secp256k1_signature_is_unchanged() {
    let digest = Blake2b256::hash(MESSAGE.to_vec());
    let secp256k1 = algorithm("secp256k1");
    let signature = secp256k1.sign_with_private_key(&digest, &secret_key());
    assert_eq!(hex::encode(&signature), SECP256K1_SIGNATURE);
    let public_key = hex::decode(PUBLIC_KEY).expect("the public key is valid hex");
    assert!(secp256k1.verify(&digest, &signature, &public_key));
}

#[test]
fn secp256k1_eth_signature_is_unchanged() {
    let digest = Blake2b256::hash(MESSAGE.to_vec());
    let secp256k1_eth = algorithm("secp256k1:eth");
    let signature = secp256k1_eth.sign_with_private_key(&digest, &secret_key());
    assert_eq!(hex::encode(&signature), SECP256K1_ETH_SIGNATURE);
    let public_key = hex::decode(PUBLIC_KEY).expect("the public key is valid hex");
    assert!(secp256k1_eth.verify(&digest, &signature, &public_key));
}

#[test]
fn stored_signatures_still_verify() {
    let digest = hex::decode(MESSAGE_DIGEST).expect("the digest is valid hex");
    let public_key = hex::decode(PUBLIC_KEY).expect("the public key is valid hex");
    for (name, signature) in [
        ("secp256k1", SECP256K1_SIGNATURE),
        ("secp256k1:eth", SECP256K1_ETH_SIGNATURE),
    ] {
        let signature = hex::decode(signature).expect("the signature is valid hex");
        assert!(
            algorithm(name).verify(&digest, &signature, &public_key),
            "{name}"
        );
        let mut altered = digest.clone();
        altered[0] ^= 1;
        assert!(
            !algorithm(name).verify(&altered, &signature, &public_key),
            "{name}"
        );
    }
}

#[test]
fn public_key_validation_is_unchanged() {
    let public_key = hex::decode(PUBLIC_KEY).expect("the public key is valid hex");
    assert!(PublicKey::validate_secp256k1_bytes(&public_key).is_ok());
    assert!(PublicKey::validate_secp256k1_hex(PUBLIC_KEY).is_ok());

    let short = PublicKey::validate_secp256k1_bytes(&public_key[..64])
        .expect_err("a 64-byte key is refused");
    assert_eq!(
        short.to_string(),
        "public key must be a 65-byte uncompressed secp256k1 key (0x04-prefixed), got 64 bytes"
    );

    let mut compressed_prefix = public_key.clone();
    compressed_prefix[0] = 0x02;
    assert!(PublicKey::validate_secp256k1_bytes(&compressed_prefix).is_err());

    let mut off_curve = public_key;
    off_curve[64] ^= 1;
    assert!(PublicKey::validate_secp256k1_bytes(&off_curve).is_err());
}
