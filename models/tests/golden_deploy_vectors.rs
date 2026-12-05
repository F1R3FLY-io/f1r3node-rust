use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signatures_alg::SignaturesAlgFactory;
use crypto::rust::signatures::signed::{Signed, ToMessage};
use models::casper::DeployDataProto;
use models::rust::casper::protocol::casper_message::DeployData;
use prost::Message;

const SECRET_KEY: &str = "a68a6e6cca30f81bd24a719f3145d20e8424bd7b396309b0708a16c7d8000b76";

const SECP256K1_SIGNATURE: &str = "3045022100b9591e07f4cdd0d4c9335441e88fe38a2c8a2b2625234b94317a35133d61a0f902203b6ba0a9d3d27deabdb391df841049d96ad1c77f42ed3fdf09d9678ffdcf510e";
const SECP256K1_WIRE_DIGEST: &str =
    "0a0f8860e391008d6f7431cc8f302a742088a2ec163a072c7918cdc90eb43e41";
const SECP256K1_ETH_SIGNATURE: &str = "b580640d6f5874a84c0384418b97d039da220fc721c7a2c5faf53779734c3e5876e9f8998acd143dea99456f45b5a6711bc25b93d97197deb86b3a9feeeecdce";
const SECP256K1_ETH_WIRE_DIGEST: &str =
    "e413205876f388f167362b7144ac9806c3d2979f556b06b7e495fb072b7d8dc6";
const SECP256K1_PREIMAGE_DIGEST: &str =
    "343734aa5daef6cd8d73e4343e42cc47bd219faa472e9b5c8c40900ceb35a168";
const SECP256K1_ETH_PREIMAGE_DIGEST: &str =
    "7229f9131d56cf83416d1ac856163a3dcdede1b338ed1775242442c6e0aca414";
const UNKNOWN_NAME_PREIMAGE_DIGEST: &str =
    "343734aa5daef6cd8d73e4343e42cc47bd219faa472e9b5c8c40900ceb35a168";

fn deploy_data() -> DeployData {
    DeployData {
        term: "new out(`rho:io:stdout`) in { out!(\"golden\") }".to_string(),
        time_stamp: 1_700_000_000_000,
        phlo_price: 1.into(),
        phlo_limit: 90_000,
        valid_after_block_number: 7,
        shard_id: "root".to_string(),
        expiration_timestamp: Some(1_700_000_600_000),
        parameters: Vec::new(),
        cosignatures: Vec::new(),
        required_cosigners: Vec::new(),
    }
}

fn signed(algorithm: &str) -> Signed<DeployData> {
    let secret_key =
        PrivateKey::from_bytes(&hex::decode(SECRET_KEY).expect("the secret key is valid hex"));
    let algorithm = SignaturesAlgFactory::apply(algorithm).expect("the algorithm is registered");
    Signed::create(deploy_data(), algorithm, secret_key).expect("the deploy signs")
}

fn wire_bytes(signed: &Signed<DeployData>) -> Vec<u8> {
    DeployData::to_proto_ref(signed).encode_to_vec()
}

fn assert_vector(algorithm: &str, signature: &str, wire_digest: &str) {
    let signed = signed(algorithm);
    assert_eq!(hex::encode(&signed.sig), signature, "{algorithm} signature");
    let wire = wire_bytes(&signed);
    assert_eq!(
        hex::encode(Blake2b256::hash(wire.clone())),
        wire_digest,
        "{algorithm} wire bytes"
    );
    let proto = DeployDataProto::decode(wire.as_slice()).expect("the wire bytes decode");
    assert_eq!(proto.sig_algorithm, algorithm);
    let decoded = DeployData::from_proto(proto).expect("the stored deploy verifies");
    assert_eq!(decoded.sig, signed.sig);
    assert_eq!(decoded.pk, signed.pk);
    assert_eq!(decoded.data, signed.data);
}

#[test]
fn secp256k1_deploy_is_unchanged() {
    assert_vector("secp256k1", SECP256K1_SIGNATURE, SECP256K1_WIRE_DIGEST);
}

#[test]
fn secp256k1_eth_deploy_is_unchanged() {
    assert_vector(
        "secp256k1:eth",
        SECP256K1_ETH_SIGNATURE,
        SECP256K1_ETH_WIRE_DIGEST,
    );
}

#[test]
fn signing_preimage_digests_are_unchanged() {
    let payload = deploy_data().to_message().encode_to_vec();
    for (name, expected) in [
        ("secp256k1", SECP256K1_PREIMAGE_DIGEST),
        ("secp256k1:eth", SECP256K1_ETH_PREIMAGE_DIGEST),
        ("no-such-algorithm", UNKNOWN_NAME_PREIMAGE_DIGEST),
    ] {
        assert_eq!(
            hex::encode(Signed::<DeployData>::signature_hash(name, payload.clone())),
            expected,
            "{name}"
        );
    }
}

#[test]
fn a_deploy_with_an_unknown_algorithm_is_rejected() {
    let mut proto = DeployData::to_proto_ref(&signed("secp256k1"));
    proto.sig_algorithm = "ed25519".to_string();
    assert!(DeployData::from_proto(proto).is_err());
}

#[test]
fn a_deploy_with_an_altered_term_is_rejected() {
    let mut proto = DeployData::to_proto_ref(&signed("secp256k1"));
    proto.term.push(' ');
    assert!(DeployData::from_proto(proto).is_err());
}
