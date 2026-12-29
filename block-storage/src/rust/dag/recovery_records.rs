//! What this node keeps of other validators' recoveries, each kind in a store
//! of its own: the intents it will commit to, by validator, and the false
//! recovery commitments it holds proof of, by offender.

use std::sync::Arc;

use models::casper::{LyingCommitmentEvidenceProto, RecoveryIntentProto};
use models::rust::casper::protocol::casper_message::{LyingCommitmentEvidence, RecoveryIntent};
use prost::Message;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

#[derive(Clone)]
pub struct RecoveryRecords {
    intents: Arc<dyn KeyValueStore>,
    lies: Arc<dyn KeyValueStore>,
}

impl RecoveryRecords {
    pub fn new(intents: Arc<dyn KeyValueStore>, lies: Arc<dyn KeyValueStore>) -> Self {
        Self { intents, lies }
    }

    pub fn in_memory() -> Self {
        Self::new(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
    }

    fn decode_intent(bytes: &[u8]) -> Result<RecoveryIntent, KvStoreError> {
        RecoveryIntentProto::decode(bytes)
            .map(RecoveryIntent::from_proto)
            .map_err(|err| {
                KvStoreError::SerializationError(format!(
                    "Recovery intent decoding error. Cause: {err}"
                ))
            })
    }

    /// Keeps a peer's recovery intent until this node commits to it; a newer
    /// intent of the same validator replaces it.
    pub fn put_intent(&self, intent: &RecoveryIntent) -> Result<(), KvStoreError> {
        self.intents.put_one(
            intent.validator.to_vec(),
            intent.clone().to_proto().encode_to_vec(),
        )
    }

    /// The recovery intents kept and not yet committed to, by validator.
    pub fn intents(&self) -> Result<Vec<RecoveryIntent>, KvStoreError> {
        let mut intents = Vec::new();
        let mut after: Option<Vec<u8>> = None;
        loop {
            let page = self.intents.scan_page(after.as_deref(), 256)?;
            for (_, value) in &page.rows {
                intents.push(Self::decode_intent(value)?);
            }
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(intents),
            }
        }
    }

    /// Drops `validator`'s kept intent for the recovery `recovery_id`; a newer
    /// intent of it stays, even one kept while this runs.
    pub fn remove_intent(&self, validator: &[u8], recovery_id: &[u8]) -> Result<(), KvStoreError> {
        let key = validator.to_vec();
        let Some(bytes) = self.intents.get_one(&key)? else {
            return Ok(());
        };
        if Self::decode_intent(&bytes)?.recovery_id.as_ref() != recovery_id {
            return Ok(());
        }
        self.intents.delete_if_value(&key, &bytes).map(|_| ())
    }

    /// Keeps `evidence` that `offender` made a false recovery commitment, one
    /// per offender. It stays: a slash it proves may still be owed.
    pub fn put_lie(
        &self,
        offender: &[u8],
        evidence: &LyingCommitmentEvidence,
    ) -> Result<(), KvStoreError> {
        self.lies
            .put_one(offender.to_vec(), evidence.to_proto().encode_to_vec())
    }

    /// The false recovery commitment kept against `offender`, if any.
    pub fn lie_of(&self, offender: &[u8]) -> Result<Option<LyingCommitmentEvidence>, KvStoreError> {
        self.lies
            .get_one(&offender.to_vec())?
            .map(|bytes| {
                LyingCommitmentEvidenceProto::decode(&*bytes)
                    .map_err(|err| err.to_string())
                    .and_then(LyingCommitmentEvidence::from_proto)
                    .map_err(|err| {
                        KvStoreError::SerializationError(format!(
                            "False recovery commitment decoding error. Cause: {err}"
                        ))
                    })
            })
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use prost::bytes::Bytes;

    use super::*;

    fn intent(validator: u8, recovery_id: u8) -> RecoveryIntent {
        RecoveryIntent {
            validator: Bytes::from(vec![validator; 65]),
            recovery_id: Bytes::from(vec![recovery_id; 32]),
            anchor_hash: Bytes::from_static(&[9; 32]),
            sig: Bytes::from_static(&[7; 64]),
        }
    }

    #[test]
    fn a_validator_s_newer_intent_replaces_its_older_and_is_not_removed_for_it() {
        let records = RecoveryRecords::in_memory();
        records.put_intent(&intent(1, 1)).unwrap();
        records.put_intent(&intent(2, 1)).unwrap();
        records.put_intent(&intent(1, 2)).unwrap();
        let mut kept = records.intents().unwrap();
        kept.sort_by(|a, b| a.validator.cmp(&b.validator));
        assert_eq!(kept, vec![intent(1, 2), intent(2, 1)]);

        records.remove_intent(&[1; 65], &[1; 32]).unwrap();
        assert_eq!(
            records.intents().unwrap().len(),
            2,
            "the newer intent stays"
        );
        records.remove_intent(&[1; 65], &[2; 32]).unwrap();
        assert_eq!(records.intents().unwrap(), vec![intent(2, 1)]);
    }
}
