use std::collections::VecDeque;
use std::sync::Arc;

use models::rust::casper::protocol::casper_message::{
    DeferredItem, StoreItemsMessageRequest, StoreValuePart, StoreValuePartRequest,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::state::rspace_importer::{RSpaceImporter, RSpaceImporterInstance};

use crate::rust::engine::lfs_tuple_space_requester::{state_page_byte_budget, StatePartPath};
use crate::rust::errors::CasperError;

pub const MAX_VALUE_BYTES: u64 = u32::MAX as u64;

pub fn page_request(
    path: &StatePartPath,
    page_size: i32,
    max_stream_message_size: u64,
) -> StoreItemsMessageRequest {
    StoreItemsMessageRequest {
        start_path: path.clone(),
        skip: 0,
        take: page_size,
        max_bytes: state_page_byte_budget(max_stream_message_size),
        accepts_deferred: true,
        value_part: None,
    }
}

pub fn value_part_request(
    path: &StatePartPath,
    part: StoreValuePartRequest,
    max_stream_message_size: u64,
) -> StoreItemsMessageRequest {
    StoreItemsMessageRequest {
        start_path: path.clone(),
        skip: 0,
        take: 0,
        max_bytes: state_page_byte_budget(max_stream_message_size),
        accepts_deferred: true,
        value_part: Some(part),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeferredValue {
    pub key: Blake2b256Hash,
    pub size: u64,
    pub kind: u8,
}

pub fn missing_values(
    items: Vec<DeferredItem>,
    kinds: Vec<u8>,
    importer: &dyn RSpaceImporter,
) -> Result<Vec<DeferredValue>, String> {
    if let Some(item) = items
        .iter()
        .find(|item| !(1..=MAX_VALUE_BYTES).contains(&item.size))
    {
        return Err(format!(
            "Deferred value {} has an invalid size of {} bytes",
            item.key, item.size
        ));
    }
    let keys: Vec<Blake2b256Hash> = items.iter().map(|item| item.key.clone()).collect();
    Ok(items
        .into_iter()
        .zip(kinds)
        .zip(importer.has_data_items(&keys))
        .filter(|(_, held)| !held)
        .map(|((item, kind), _)| DeferredValue {
            key: item.key,
            size: item.size,
            kind,
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartOutcome {
    Ignored,
    Repeated,
    Advanced,
    Complete,
}

#[derive(Debug)]
pub struct ValueFetch {
    values: VecDeque<DeferredValue>,
    buffer: Vec<u8>,
    furthest: u64,
}

impl ValueFetch {
    pub fn new(values: Vec<DeferredValue>) -> Option<Self> {
        (!values.is_empty()).then(|| Self {
            values: values.into(),
            buffer: Vec::new(),
            furthest: 0,
        })
    }

    pub fn next_part(&self) -> Option<StoreValuePartRequest> {
        self.values.front().map(|value| StoreValuePartRequest {
            key: value.key.clone(),
            offset: self.buffer.len() as u64,
        })
    }

    pub async fn receive(
        &mut self,
        part: StoreValuePart,
        importer: &Arc<dyn RSpaceImporter>,
    ) -> Result<PartOutcome, CasperError> {
        let Some(value) = self.values.front() else {
            return Ok(PartOutcome::Ignored);
        };
        let received = self.buffer.len() as u64;
        if part.key != value.key || part.offset != received {
            tracing::debug!(key = %part.key, offset = part.offset, "Ignoring a stale value part");
            return Ok(PartOutcome::Ignored);
        }
        let end = received + part.content.len() as u64;
        if part.content.is_empty() || end > value.size {
            tracing::warn!(
                key = %part.key,
                offset = part.offset,
                bytes = part.content.len(),
                size = value.size,
                "Ignoring a value part that does not fit its value"
            );
            return Ok(PartOutcome::Ignored);
        }

        self.buffer.extend_from_slice(&part.content);
        let advanced = end > self.furthest;
        self.furthest = self.furthest.max(end);
        if end < value.size {
            return Ok(if advanced {
                PartOutcome::Advanced
            } else {
                PartOutcome::Repeated
            });
        }

        let DeferredValue { key, kind, .. } = value.clone();
        let bytes = std::mem::take(&mut self.buffer);
        let importer = importer.clone();
        let imported = tokio::task::spawn_blocking(move || {
            RSpaceImporterInstance::validate_data_item(&key, &bytes, kind)
                .map(|()| importer.set_data_items(vec![(key, bytes)]))
        })
        .await
        .map_err(|e| CasperError::RuntimeError(format!("State value import failed: {}", e)))?;
        if let Err(error) = imported {
            tracing::warn!(%error, "Rejected an invalid state value; it will be requested again");
            return Ok(PartOutcome::Repeated);
        }

        self.values.pop_front();
        self.furthest = 0;
        Ok(if self.values.is_empty() {
            PartOutcome::Complete
        } else {
            PartOutcome::Advanced
        })
    }
}
