pub mod block_dag_key_value_storage;
pub mod carrier_index;
pub mod committee_handoff_index;
pub mod recovery_commitment_index;
pub mod recovery_records;
pub mod recovery_lines;
pub mod block_metadata_store;
pub mod dag_history_index;
pub mod dag_gc_store;
pub(crate) mod dag_persistence;
pub mod deploy_lifecycle_types;
pub mod finalization_commit;
pub mod soak_snapshot;

use serde::de::DeserializeOwned;
use serde::Serialize;
use shared::rust::store::key_value_store::KvStoreError;

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, KvStoreError> {
    Ok(bincode::serialize(value)?)
}

fn decode<T: DeserializeOwned>(value: &[u8]) -> Result<T, KvStoreError> {
    Ok(bincode::deserialize(value)?)
}
