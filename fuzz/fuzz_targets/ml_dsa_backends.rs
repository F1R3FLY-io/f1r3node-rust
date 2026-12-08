#![no_main]

use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::suite::backend::backend;
use crypto::rust::suite::ids::{BackendId, SchemeId};
use libfuzzer_sys::fuzz_target;

#[derive(arbitrary::Arbitrary, Debug)]
struct Input {
    seed: [u8; 32],
    message: Vec<u8>,
    flip_at: u16,
    flip_mask: u8,
    foreign_key: Vec<u8>,
    foreign_signature: Vec<u8>,
}

fuzz_target!(|input: Input| {
    let left = backend(BackendId::AwsLc)
        .scheme(SchemeId::MlDsa87)
        .expect("the default backend provides ML-DSA-87");
    let right = backend(BackendId::RustCrypto)
        .scheme(SchemeId::MlDsa87)
        .expect("the second backend provides ML-DSA-87");

    let secret = PrivateKey::from_bytes(&input.seed);
    let public = left.to_public(&secret).expect("a 32-byte seed is a key");
    assert_eq!(public, right.to_public(&secret).expect("a 32-byte seed is a key"));

    let from_left = left.sign(&secret, &input.message).expect("signing succeeds");
    let from_right = right.sign(&secret, &input.message).expect("signing succeeds");
    assert!(left.verify(&public, &input.message, &from_right));
    assert!(right.verify(&public, &input.message, &from_left));

    let mut changed = from_left.clone();
    let at = usize::from(input.flip_at) % changed.len();
    changed[at] ^= input.flip_mask;
    assert_eq!(
        left.verify(&public, &input.message, &changed),
        right.verify(&public, &input.message, &changed)
    );
    if input.flip_mask != 0 {
        assert!(!right.verify(&public, &input.message, &changed));
    }

    let foreign_key = PublicKey::from_bytes(&input.foreign_key);
    assert_eq!(
        left.verify(&foreign_key, &input.message, &input.foreign_signature),
        right.verify(&foreign_key, &input.message, &input.foreign_signature)
    );
    assert_eq!(
        left.verify(&public, &input.message, &input.foreign_signature),
        right.verify(&public, &input.message, &input.foreign_signature)
    );
});
