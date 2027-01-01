use std::sync::Arc;

use crypto::rust::public_key::PublicKey;
use dashmap::DashMap;
use models::rust::identifier::ValidatorId;
use prost::bytes::Bytes;

use crate::rust::shard_signer::ShardSigner;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySetEntry {
    Added,
    Present,
}

#[derive(Debug, Clone)]
pub struct KeySetTable {
    signer: ShardSigner,
    entries: Arc<DashMap<Bytes, Arc<[PublicKey]>>>,
}

impl KeySetTable {
    pub fn new(signer: ShardSigner) -> Self {
        KeySetTable {
            signer,
            entries: Arc::new(DashMap::new()),
        }
    }

    pub fn signer(&self) -> &ShardSigner { &self.signer }

    pub fn len(&self) -> usize { self.entries.len() }

    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    pub fn add(&self, keys: &[PublicKey]) -> Result<(ValidatorId, KeySetEntry), String> {
        let identifier = self.signer.identifier(keys)?;
        let entry = match self.entries.entry(identifier.clone()) {
            dashmap::mapref::entry::Entry::Occupied(_) => KeySetEntry::Present,
            dashmap::mapref::entry::Entry::Vacant(vacant) => {
                vacant.insert(Arc::from(keys));
                KeySetEntry::Added
            }
        };
        Ok((ValidatorId::from_bytes(identifier), entry))
    }

    pub fn add_for(&self, validator: &ValidatorId, keys: &[PublicKey]) -> Result<KeySetEntry, String> {
        let identifier = self.signer.identifier(keys)?;
        if identifier.as_ref() != validator.as_ref() as &[u8] {
            return Err("the keys do not give the identifier of the validator".to_string());
        }
        self.add(keys).map(|(_, entry)| entry)
    }

    pub fn keys(&self, validator: &ValidatorId) -> Option<Arc<[PublicKey]>> {
        self.entries
            .get(validator.as_ref() as &[u8])
            .map(|entry| entry.value().clone())
    }

    pub fn contains(&self, validator: &ValidatorId) -> bool {
        self.entries.contains_key(validator.as_ref() as &[u8])
    }
}

#[cfg(test)]
mod tests {
    use crypto::rust::suite::backend::DEFAULT_BACKEND;
    use crypto::rust::suite::context::SuiteCrypto;
    use crypto::rust::suite::registry::suites;

    use super::*;

    fn table(suite: crypto::rust::suite::ids::SuiteId) -> (KeySetTable, SuiteCrypto) {
        let crypto = SuiteCrypto::new(suite, DEFAULT_BACKEND).unwrap();
        (KeySetTable::new(ShardSigner::Suite(crypto.clone())), crypto)
    }

    #[test]
    fn a_key_set_is_found_by_its_identifier_for_each_suite() {
        for suite in suites() {
            let name = suite.id.name();
            let (table, crypto) = table(suite.id);
            assert!(table.is_empty());
            let keys = crypto.generate().unwrap().public;
            let expected = crypto.key_identifier(&keys).unwrap();

            let (validator, entry) = table.add(&keys).unwrap();
            assert_eq!(entry, KeySetEntry::Added, "{name}");
            assert_eq!(validator.as_ref() as &[u8], expected.as_slice(), "{name}");
            assert_eq!(table.len(), 1);
            assert!(table.contains(&validator));
            assert_eq!(table.keys(&validator).unwrap().as_ref(), keys.as_slice(), "{name}");

            let (again, entry) = table.add(&keys).unwrap();
            assert_eq!(again, validator);
            assert_eq!(entry, KeySetEntry::Present, "{name}");
            assert_eq!(table.len(), 1);
        }
    }

    #[test]
    fn an_identifier_that_is_not_in_the_table_gives_no_keys() {
        for suite in suites() {
            let (table, crypto) = table(suite.id);
            let keys = crypto.generate().unwrap().public;
            let identifier = ValidatorId::from_bytes(crypto.key_identifier(&keys).unwrap().into());
            assert!(table.keys(&identifier).is_none());
            assert!(!table.contains(&identifier));
        }
    }

    #[test]
    fn keys_are_not_added_under_the_identifier_of_other_keys() {
        for suite in suites() {
            let name = suite.id.name();
            let (table, crypto) = table(suite.id);
            let keys = crypto.generate().unwrap().public;
            let other = crypto.generate().unwrap().public;
            let identifier = ValidatorId::from_bytes(crypto.key_identifier(&keys).unwrap().into());

            assert!(table.add_for(&identifier, &other).is_err(), "{name}");
            assert!(table.is_empty(), "{name}");
            assert_eq!(table.add_for(&identifier, &keys), Ok(KeySetEntry::Added), "{name}");
            assert_eq!(table.add_for(&identifier, &keys), Ok(KeySetEntry::Present), "{name}");
            assert!(table.add(&[]).is_err(), "{name}");
            assert_eq!(table.len(), 1, "{name}");
        }
    }

    #[test]
    fn a_copy_of_the_table_sees_the_same_entries() {
        let suite = suites()[0].id;
        let (table, crypto) = table(suite);
        let copy = table.clone();
        let keys = crypto.generate().unwrap().public;
        let (validator, _) = table.add(&keys).unwrap();
        assert!(copy.contains(&validator));
        assert_eq!(copy.len(), 1);
    }
}
