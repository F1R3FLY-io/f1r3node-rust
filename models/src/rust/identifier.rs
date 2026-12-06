use crypto::rust::public_key::PublicKey;

use super::validator::Validator;

pub type ValidatorId = Validator;

pub type DeployId = shared::rust::ByteString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentifierRule {
    RawBytes,
}

impl IdentifierRule {
    pub const CURRENT: IdentifierRule = IdentifierRule::RawBytes;

    pub fn validator_id(self, public_key: &PublicKey) -> ValidatorId {
        match self {
            IdentifierRule::RawBytes => public_key.bytes.clone(),
        }
    }

    pub fn validator_public_key(self, validator: &ValidatorId) -> Option<PublicKey> {
        match self {
            IdentifierRule::RawBytes => Some(PublicKey::new(validator.clone())),
        }
    }

    pub fn deploy_id(self, signature: &[u8]) -> DeployId {
        match self {
            IdentifierRule::RawBytes => signature.to_vec(),
        }
    }
}

pub fn validator_id(public_key: &PublicKey) -> ValidatorId {
    IdentifierRule::CURRENT.validator_id(public_key)
}

pub fn validator_public_key(validator: &ValidatorId) -> PublicKey {
    IdentifierRule::CURRENT
        .validator_public_key(validator)
        .expect("the raw-bytes rule keeps the public key in the identifier")
}

pub fn deploy_id(signature: &[u8]) -> DeployId { IdentifierRule::CURRENT.deploy_id(signature) }

#[cfg(test)]
mod tests {
    use super::*;

    const PUBLIC_KEY: &str = "04f700a417754b775d95421973bdbdadb2d23c8a5af46f1829b1431f5c136e549e8a0d61aa0c793f1a614f8e437711c7758473c6ceb0859ac7e9e07911ca66b5c4";

    fn public_key() -> PublicKey {
        PublicKey::from_bytes(&hex::decode(PUBLIC_KEY).expect("the public key is valid hex"))
    }

    #[test]
    fn the_validator_identifier_is_the_public_key_bytes() {
        assert_eq!(hex::encode(validator_id(&public_key())), PUBLIC_KEY);
    }

    #[test]
    fn the_public_key_is_recovered_from_the_identifier() {
        let id = validator_id(&public_key());
        assert_eq!(validator_public_key(&id), public_key());
        assert_eq!(
            IdentifierRule::RawBytes.validator_public_key(&id),
            Some(public_key())
        );
    }

    #[test]
    fn the_deploy_identifier_is_the_signature_bytes() {
        let signature = [0x30u8, 0x45, 0x02, 0x21, 0x00, 0xb9];
        assert_eq!(deploy_id(&signature), signature.to_vec());
        assert!(deploy_id(&[]).is_empty());
    }

    #[test]
    fn the_current_rule_is_raw_bytes() {
        assert_eq!(IdentifierRule::CURRENT, IdentifierRule::RawBytes);
    }
}
