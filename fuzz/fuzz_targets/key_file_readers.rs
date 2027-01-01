#![no_main]

use crypto::rust::private_key::PrivateKey;
use crypto::rust::suite::error::SuiteError;
use crypto::rust::suite::ids::{BackendId, SchemeId};
use crypto::rust::suite::key_file::{
    private_key_from_der, private_key_from_encrypted_pem, private_key_to_der,
};
use libfuzzer_sys::fuzz_target;

const PASSWORD: &str = "password";
const SCHEME: SchemeId = SchemeId::MlDsa87;
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn agreed(
    left: Result<PrivateKey, SuiteError>,
    right: Result<PrivateKey, SuiteError>,
) -> Option<PrivateKey> {
    match (left, right) {
        (Ok(left), Ok(right)) => {
            assert!(left == right, "the backends read different keys");
            Some(left)
        }
        (Err(_), Err(_)) => None,
        (left, right) => panic!(
            "the backends disagree: the first accepts is {}, the second accepts is {}",
            left.is_ok(),
            right.is_ok()
        ),
    }
}

fn written(key: &PrivateKey) -> Vec<u8> {
    let left = private_key_to_der(BackendId::AwsLc, SCHEME, key).expect("an accepted key is written");
    let right =
        private_key_to_der(BackendId::RustCrypto, SCHEME, key).expect("an accepted key is written");
    assert!(left.as_slice() == right.as_slice(), "the backends write different bytes");
    left.to_vec()
}

fn read_text(text: &str) {
    let left = private_key_from_encrypted_pem(BackendId::AwsLc, SCHEME, text, PASSWORD);
    let right = private_key_from_encrypted_pem(BackendId::RustCrypto, SCHEME, text, PASSWORD);
    if let Some(key) = agreed(left, right) {
        let der = written(&key);
        let again = agreed(
            private_key_from_der(BackendId::AwsLc, SCHEME, &der),
            private_key_from_der(BackendId::RustCrypto, SCHEME, &der),
        );
        assert!(again == Some(key), "a key that was read is not read again");
    }
}

fn armoured(data: &[u8]) -> String {
    let mut text = String::from("-----BEGIN ENCRYPTED PRIVATE KEY-----\n");
    let mut column = 0;
    for chunk in data.chunks(3) {
        let group = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let indexes = [
            group[0] >> 2,
            ((group[0] & 0x03) << 4) | (group[1] >> 4),
            ((group[1] & 0x0f) << 2) | (group[2] >> 6),
            group[2] & 0x3f,
        ];
        for (position, index) in indexes.iter().enumerate() {
            if position <= chunk.len() {
                text.push(ALPHABET[usize::from(*index)] as char);
            } else {
                text.push('=');
            }
        }
        column += 4;
        if column == 64 {
            text.push('\n');
            column = 0;
        }
    }
    if column != 0 {
        text.push('\n');
    }
    text.push_str("-----END ENCRYPTED PRIVATE KEY-----\n");
    text
}

fuzz_target!(|data: &[u8]| {
    let read = agreed(
        private_key_from_der(BackendId::AwsLc, SCHEME, data),
        private_key_from_der(BackendId::RustCrypto, SCHEME, data),
    );
    if let Some(key) = read {
        assert!(written(&key) == data, "an accepted key is not written back to the same bytes");
    }

    read_text(&String::from_utf8_lossy(data));
    read_text(&armoured(data));
});
