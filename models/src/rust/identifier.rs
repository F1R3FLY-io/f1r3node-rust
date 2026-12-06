use crypto::rust::public_key::PublicKey;
use prost::bytes::Bytes;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValidatorId(Bytes);

impl ValidatorId {
    pub const fn new() -> Self { ValidatorId(Bytes::new()) }

    pub const fn from_bytes(bytes: Bytes) -> Self { ValidatorId(bytes) }

    pub fn from_slice(bytes: &[u8]) -> Self { ValidatorId(Bytes::copy_from_slice(bytes)) }

    pub fn as_bytes(&self) -> &Bytes { &self.0 }

    pub fn into_bytes(self) -> Bytes { self.0 }
}

impl std::ops::Deref for ValidatorId {
    type Target = [u8];

    fn deref(&self) -> &[u8] { &self.0 }
}

impl std::borrow::Borrow<Bytes> for ValidatorId {
    fn borrow(&self) -> &Bytes { &self.0 }
}

impl std::borrow::Borrow<[u8]> for ValidatorId {
    fn borrow(&self) -> &[u8] { &self.0 }
}

impl PartialEq<Vec<u8>> for ValidatorId {
    fn eq(&self, other: &Vec<u8>) -> bool { self.0.as_ref() == other.as_slice() }
}

impl PartialEq<[u8]> for ValidatorId {
    fn eq(&self, other: &[u8]) -> bool { self.0.as_ref() == other }
}

impl AsRef<[u8]> for ValidatorId {
    fn as_ref(&self) -> &[u8] { &self.0 }
}

impl From<Bytes> for ValidatorId {
    fn from(bytes: Bytes) -> Self { ValidatorId(bytes) }
}

impl From<Vec<u8>> for ValidatorId {
    fn from(bytes: Vec<u8>) -> Self { ValidatorId(Bytes::from(bytes)) }
}

impl From<ValidatorId> for Bytes {
    fn from(validator: ValidatorId) -> Self { validator.0 }
}

impl From<ValidatorId> for Vec<u8> {
    fn from(validator: ValidatorId) -> Self { validator.0.to_vec() }
}

impl PartialEq<Bytes> for ValidatorId {
    fn eq(&self, other: &Bytes) -> bool { &self.0 == other }
}

impl PartialEq<ValidatorId> for Bytes {
    fn eq(&self, other: &ValidatorId) -> bool { self == &other.0 }
}

pub mod serde_validator_weight_map {
    use std::collections::BTreeMap;

    use prost::bytes::Bytes;
    use shared::rust::token_amount::TokenAmount;

    use super::ValidatorId;

    pub fn serialize<S>(
        map: &BTreeMap<ValidatorId, TokenAmount>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let raw: BTreeMap<Bytes, TokenAmount> = map
            .iter()
            .map(|(validator, stake)| (validator.as_bytes().clone(), stake.clone()))
            .collect();
        shared::rust::serde_btreemap_bytes::serialize(&raw, serializer)
    }

    pub fn deserialize<'de, D>(
        deserializer: D,
    ) -> Result<BTreeMap<ValidatorId, TokenAmount>, D::Error>
    where D: serde::Deserializer<'de> {
        Ok(
            shared::rust::serde_btreemap_bytes::deserialize(deserializer)?
                .into_iter()
                .map(|(validator, stake)| (ValidatorId::from_bytes(validator), stake))
                .collect(),
        )
    }
}

pub mod serde_validator_id {
    use super::ValidatorId;

    pub fn serialize<S>(validator: &ValidatorId, serializer: S) -> Result<S::Ok, S::Error>
    where S: serde::Serializer {
        shared::rust::serde_bytes::serialize(validator.as_bytes(), serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<ValidatorId, D::Error>
    where D: serde::Deserializer<'de> {
        shared::rust::serde_bytes::deserialize(deserializer).map(ValidatorId::from_bytes)
    }
}

pub type DeployId = shared::rust::ByteString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentifierRule {
    RawBytes,
}

impl IdentifierRule {
    pub const CURRENT: IdentifierRule = IdentifierRule::RawBytes;

    pub fn validator_id(self, public_key: &PublicKey) -> ValidatorId {
        match self {
            IdentifierRule::RawBytes => ValidatorId::from_bytes(public_key.bytes.clone()),
        }
    }

    pub fn validator_public_key(self, validator: &ValidatorId) -> Option<PublicKey> {
        match self {
            IdentifierRule::RawBytes => Some(PublicKey::new(validator.as_bytes().clone())),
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
    fn a_validator_identifier_orders_and_hashes_as_its_bytes() {
        use std::collections::{BTreeSet, HashMap};

        let raw = [vec![2u8, 0], vec![1u8, 9], vec![1u8], Vec::new()];
        let ordered: Vec<Vec<u8>> = raw
            .iter()
            .cloned()
            .map(ValidatorId::from)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(Vec::from)
            .collect();
        let expected: Vec<Vec<u8>> = raw
            .iter()
            .cloned()
            .map(Bytes::from)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|bytes| bytes.to_vec())
            .collect();
        assert_eq!(ordered, expected);

        let map: HashMap<ValidatorId, u8> = HashMap::from([(ValidatorId::from(vec![7u8, 7]), 1)]);
        assert_eq!(map.get(&Bytes::from(vec![7u8, 7])), Some(&1));
        assert_eq!(map.get([7u8, 7].as_slice()), Some(&1));
        assert_eq!(map.get(&ValidatorId::from_slice(&[7, 7])), Some(&1));
    }

    #[test]
    fn a_validator_identifier_compares_with_its_bytes() {
        let id = validator_id(&public_key());
        assert_eq!(id, public_key().bytes);
        assert_eq!(public_key().bytes, id);
        assert_eq!(id, public_key().bytes.to_vec());
        assert_eq!(Bytes::from(id.clone()), public_key().bytes);
        assert_eq!(id.len(), 65);
        assert!(ValidatorId::new().is_empty());
        assert_eq!(ValidatorId::default(), ValidatorId::new());
    }

    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Typed {
        #[serde(with = "super::serde_validator_id")]
        validator: ValidatorId,
        #[serde(with = "super::serde_validator_weight_map")]
        weights: std::collections::BTreeMap<ValidatorId, shared::rust::token_amount::TokenAmount>,
    }

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Raw {
        #[serde(with = "shared::rust::serde_bytes")]
        validator: Bytes,
        #[serde(with = "shared::rust::serde_btreemap_bytes")]
        weights: std::collections::BTreeMap<Bytes, shared::rust::token_amount::TokenAmount>,
    }

    #[test]
    fn the_stored_form_is_the_stored_form_of_the_bytes() {
        let typed = Typed {
            validator: ValidatorId::from(vec![4u8, 0xf7]),
            weights: [
                (ValidatorId::from(vec![1u8]), 10.into()),
                (ValidatorId::from(vec![2u8, 3]), 20.into()),
            ]
            .into(),
        };
        let raw = Raw {
            validator: Bytes::from(vec![4u8, 0xf7]),
            weights: [
                (Bytes::from(vec![1u8]), 10.into()),
                (Bytes::from(vec![2u8, 3]), 20.into()),
            ]
            .into(),
        };
        let stored = bincode::serialize(&typed).unwrap();
        assert_eq!(stored, bincode::serialize(&raw).unwrap());
        assert_eq!(bincode::deserialize::<Typed>(&stored).unwrap(), typed);
    }

    #[test]
    fn the_current_rule_is_raw_bytes() {
        assert_eq!(IdentifierRule::CURRENT, IdentifierRule::RawBytes);
    }
}
