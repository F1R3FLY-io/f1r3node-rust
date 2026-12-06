// See models/src/main/scala/coop/rchain/models/Validator.scala
use serde::{Deserialize, Serialize};
use shared::rust::serde_bytes;

pub type Validator = super::identifier::ValidatorId;

pub const LENGTH: usize = crypto::rust::signatures::registry::DEFAULT_PUBLIC_KEY_LENGTH;

#[derive(Default, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct ValidatorSerde(pub Validator);

impl From<Validator> for ValidatorSerde {
    fn from(validator: Validator) -> Self { ValidatorSerde(validator) }
}

impl From<ValidatorSerde> for Validator {
    fn from(wrapper: ValidatorSerde) -> Self { wrapper.0 }
}

impl Serialize for ValidatorSerde {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where S: serde::Serializer {
        serde_bytes::serialize(self.0.as_bytes(), serializer)
    }
}

impl<'de> Deserialize<'de> for ValidatorSerde {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where D: serde::Deserializer<'de> {
        Ok(ValidatorSerde(Validator::from_bytes(
            serde_bytes::deserialize(deserializer)?,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_form_of_a_validator_is_pinned() {
        let wrapper = ValidatorSerde::from(Validator::from(vec![0x04, 0xf7, 0x00, 0xa4]));
        let stored = bincode::serialize(&wrapper).unwrap();
        assert_eq!(hex::encode(&stored), "040000000000000004f700a4");
        let back: ValidatorSerde = bincode::deserialize(&stored).unwrap();
        assert_eq!(back, wrapper);
    }
}
