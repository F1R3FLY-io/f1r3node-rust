// casper/src/rust/report_store.rs
// See casper/src/main/scala/coop/rchain/casper/ReportStore.scala

use std::sync::Arc;

// BlockEventInfo is defined in models/src/main/protobuf/DeployServiceCommon.proto line 224
// It's in the "casper" package, compiled via build.rs and included in models::casper
use models::casper::{
    BlockEventInfo, DeployInfo, DeployInfoWithEventData, LightBlockInfo,
    SystemDeployInfoWithEventData,
};
use prost::Message;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};
use shared::rust::store::key_value_typed_store::KeyValueTypedStore;
use shared::rust::{BitVector, ByteString};

pub type ReportStore = CompressedBlockEventInfoStore;

/// A `BlockEventInfo` kept in its protobuf encoding.
///
/// A decoded report takes about 25 times its encoded size on the heap: a
/// 64-transfer block encodes to 45 MiB and decodes to 1.1 GiB (#1536). A
/// reader that needs some deploys, such as the transfers of a deploy, decodes
/// them one at a time with [`Self::for_each_deploy`] or [`Self::find_deploy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedBlockReport(Vec<u8>);

#[derive(Debug, thiserror::Error)]
pub enum ReportDecodeError {
    #[error("malformed block report: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("malformed block report: a field runs past the end of the report")]
    Truncated,
}

/// Field numbers of `BlockEventInfo` and `DeployInfoWithEventData` in
/// `DeployServiceCommon.proto`.
const BLOCK_INFO_FIELD: u32 = 1;
const DEPLOYS_FIELD: u32 = 2;
const SYSTEM_DEPLOYS_FIELD: u32 = 3;
const POST_STATE_HASH_FIELD: u32 = 4;
const DEPLOY_INFO_FIELD: u32 = 1;

impl EncodedBlockReport {
    pub fn new(bytes: Vec<u8>) -> Self { Self(bytes) }

    pub fn encode(report: &BlockEventInfo) -> Self { Self(report.encode_to_vec()) }

    pub fn as_bytes(&self) -> &[u8] { &self.0 }

    pub fn decode(&self) -> Result<BlockEventInfo, ReportDecodeError> {
        Ok(BlockEventInfo::decode(self.0.as_slice())?)
    }

    /// Sets the block info of a report that has none, as a captured report.
    /// Protobuf merges concatenated encodings, so this appends the field.
    pub fn with_block_info(mut self, block_info: LightBlockInfo) -> Self {
        let mut field = Vec::new();
        prost::encoding::message::encode(BLOCK_INFO_FIELD, &block_info, &mut field);
        self.0.extend_from_slice(&field);
        self
    }

    /// The post-state hash, read without decoding the deploys.
    pub fn post_state_hash(&self) -> Result<Vec<u8>, ReportDecodeError> {
        let mut post_state_hash = Vec::new();
        length_delimited_fields(&self.0, |field, value| {
            // A repeated scalar field keeps its last value.
            if field == POST_STATE_HASH_FIELD {
                post_state_hash = value.to_vec();
            }
            Ok(())
        })?;
        Ok(post_state_hash)
    }

    /// The block info, or `None` when the report has none.
    pub fn block_info(&self) -> Result<Option<LightBlockInfo>, ReportDecodeError> {
        let mut block_info: Option<LightBlockInfo> = None;
        length_delimited_fields(&self.0, |field, value| {
            // Occurrences of a message field merge into one value.
            if field == BLOCK_INFO_FIELD {
                block_info
                    .get_or_insert_with(Default::default)
                    .merge(value)?;
            }
            Ok(())
        })?;
        Ok(block_info)
    }

    /// Decodes the user deploys one at a time, in order.
    pub fn for_each_deploy(
        &self,
        visit: impl FnMut(DeployInfoWithEventData),
    ) -> Result<(), ReportDecodeError> {
        self.for_each_message(DEPLOYS_FIELD, visit)
    }

    /// Decodes the system deploys one at a time, in order.
    pub fn for_each_system_deploy(
        &self,
        visit: impl FnMut(SystemDeployInfoWithEventData),
    ) -> Result<(), ReportDecodeError> {
        self.for_each_message(SYSTEM_DEPLOYS_FIELD, visit)
    }

    /// Decodes only the `DeployInfo` of each user deploy, in order.
    pub fn for_each_deploy_info(
        &self,
        mut visit: impl FnMut(DeployInfo),
    ) -> Result<(), ReportDecodeError> {
        length_delimited_fields(&self.0, |field, value| {
            if field == DEPLOYS_FIELD {
                visit(deploy_info(value)?);
            }
            Ok(())
        })
    }

    /// The deploy with signature `sig`. Only its `DeployInfo` is decoded for
    /// the other deploys.
    pub fn find_deploy(
        &self,
        sig: &str,
    ) -> Result<Option<DeployInfoWithEventData>, ReportDecodeError> {
        let mut found = None;
        length_delimited_fields(&self.0, |field, value| {
            if field == DEPLOYS_FIELD && found.is_none() && deploy_info(value)?.sig == sig {
                found = Some(DeployInfoWithEventData::decode(value)?);
            }
            Ok(())
        })?;
        Ok(found)
    }

    fn for_each_message<M: Message + Default>(
        &self,
        field_number: u32,
        mut visit: impl FnMut(M),
    ) -> Result<(), ReportDecodeError> {
        length_delimited_fields(&self.0, |field, value| {
            if field == field_number {
                visit(M::decode(value)?);
            }
            Ok(())
        })
    }
}

/// The `DeployInfo` of an encoded `DeployInfoWithEventData`, without its events.
fn deploy_info(deploy: &[u8]) -> Result<DeployInfo, ReportDecodeError> {
    let mut info = DeployInfo::default();
    length_delimited_fields(deploy, |field, value| {
        if field == DEPLOY_INFO_FIELD {
            info.merge(value)?;
        }
        Ok(())
    })?;
    Ok(info)
}

/// Calls `visit` with the number and value of each length-delimited field of
/// an encoded message, and skips fields of other wire types.
fn length_delimited_fields(
    mut buf: &[u8],
    mut visit: impl FnMut(u32, &[u8]) -> Result<(), ReportDecodeError>,
) -> Result<(), ReportDecodeError> {
    use prost::encoding::{decode_key, decode_varint, skip_field, DecodeContext, WireType};

    while !buf.is_empty() {
        let (field, wire_type) = decode_key(&mut buf)?;
        if wire_type != WireType::LengthDelimited {
            skip_field(wire_type, field, &mut buf, DecodeContext::default())?;
            continue;
        }
        let len =
            usize::try_from(decode_varint(&mut buf)?).map_err(|_| ReportDecodeError::Truncated)?;
        if len > buf.len() {
            return Err(ReportDecodeError::Truncated);
        }
        let (value, rest) = buf.split_at(len);
        visit(field, value)?;
        buf = rest;
    }
    Ok(())
}

pub async fn report_store(kvm: &mut dyn KeyValueStoreManager) -> Result<ReportStore, KvStoreError> {
    let store = kvm.store("reporting-cache".to_string()).await?;
    Ok(CompressedBlockEventInfoStore::new(store))
}

#[derive(Clone)]
pub struct CompressedBlockEventInfoStore {
    store: Arc<dyn KeyValueStore>,
}

impl CompressedBlockEventInfoStore {
    pub fn new(store: Arc<dyn KeyValueStore>) -> Self { Self { store } }

    /// Encode key - ByteString passes through as-is
    fn encode_key(&self, key: &ByteString) -> Result<BitVector, KvStoreError> { Ok(key.clone()) }

    /// Decode key - ByteString passes through as-is
    fn decode_key(&self, encoded_key: &BitVector) -> Result<ByteString, KvStoreError> {
        Ok(encoded_key.clone())
    }

    /// The report at `key`, decompressed but not decoded.
    pub fn get_encoded(
        &self,
        key: &ByteString,
    ) -> Result<Option<EncodedBlockReport>, KvStoreError> {
        let value = self.store.get(&vec![self.encode_key(key)?])?;
        value
            .into_iter()
            .next()
            .flatten()
            .map(|bytes| decompress_bytes(&bytes).map(EncodedBlockReport::new))
            .transpose()
    }

    /// Stores an encoded report without decoding it.
    pub fn put_encoded(
        &self,
        key: ByteString,
        report: &EncodedBlockReport,
    ) -> Result<(), KvStoreError> {
        self.store.put(vec![(
            self.encode_key(&key)?,
            compress_bytes(report.as_bytes()),
        )])
    }

    /// Encode value with compression
    fn encode_value(&self, value: &BlockEventInfo) -> Result<BitVector, KvStoreError> {
        let proto_bytes = value.encode_to_vec();
        Ok(compress_bytes(&proto_bytes))
    }

    /// Decode value with decompression
    fn decode_value(&self, encoded_value: &BitVector) -> Result<BlockEventInfo, KvStoreError> {
        let decompressed = decompress_bytes(encoded_value)?;
        BlockEventInfo::decode(&*decompressed).map_err(|e| {
            KvStoreError::SerializationError(format!("BlockEventInfo decoding error: {}", e))
        })
    }

    /// Delete the reports stored under `keys`; returns how many existed and
    /// their stored (compressed) size in bytes. Writes nothing when none of
    /// `keys` is stored.
    pub fn delete_measured(&self, keys: Vec<ByteString>) -> Result<(usize, u64), KvStoreError> {
        let keys_encoded = keys
            .iter()
            .map(|key| self.encode_key(key))
            .collect::<Result<Vec<_>, _>>()?;
        let values = self.store.get(&keys_encoded)?;
        let (stored, stored_bytes) = keys_encoded.into_iter().zip(values).fold(
            (Vec::new(), 0u64),
            |(mut stored, bytes), (key, value)| match value {
                Some(value) => {
                    stored.push(key);
                    (stored, bytes + value.len() as u64)
                }
                None => (stored, bytes),
            },
        );
        if stored.is_empty() {
            return Ok((0, 0));
        }
        let deleted = self.store.delete(stored)?;
        Ok((deleted, stored_bytes))
    }
}

impl KeyValueTypedStore<ByteString, BlockEventInfo> for CompressedBlockEventInfoStore {
    fn get(&self, keys: &Vec<ByteString>) -> Result<Vec<Option<BlockEventInfo>>, KvStoreError> {
        let keys_encoded = keys
            .iter()
            .map(|key| self.encode_key(key))
            .collect::<Result<Vec<_>, _>>()?;

        let values_bytes = self.store.get(&keys_encoded)?;

        values_bytes
            .iter()
            .map(|value_opt| {
                value_opt
                    .as_ref()
                    .map(|bytes| self.decode_value(bytes))
                    .transpose()
            })
            .collect()
    }

    fn put(&self, kv_pairs: Vec<(ByteString, BlockEventInfo)>) -> Result<(), KvStoreError> {
        let pairs_encoded = kv_pairs
            .iter()
            .map(
                |(key, value)| -> Result<(BitVector, BitVector), KvStoreError> {
                    Ok((self.encode_key(key)?, self.encode_value(value)?))
                },
            )
            .collect::<Result<Vec<_>, KvStoreError>>()?;

        self.store.put(pairs_encoded)
    }

    fn delete(&self, keys: Vec<ByteString>) -> Result<(), KvStoreError> {
        let keys_encoded = keys
            .iter()
            .map(|key| self.encode_key(key))
            .collect::<Result<Vec<_>, _>>()?;

        self.store.delete(keys_encoded)?;
        Ok(())
    }

    fn contains(&self, keys: Vec<ByteString>) -> Result<Vec<bool>, KvStoreError> {
        let keys_encoded = keys
            .iter()
            .map(|key| self.encode_key(key))
            .collect::<Result<Vec<_>, _>>()?;

        let results = self.store.get(&keys_encoded)?;
        Ok(results.iter().map(|r| r.is_some()).collect())
    }

    fn collect<F, T>(&self, mut f: F) -> Result<Vec<T>, KvStoreError>
    where F: FnMut((&ByteString, &BlockEventInfo)) -> Option<T> {
        let store_map = self.store.to_map()?;
        let mut result = Vec::new();

        for (key_bytes, value_bytes) in store_map {
            let key = self.decode_key(&key_bytes)?;
            let value = self.decode_value(&value_bytes)?;

            if let Some(item) = f((&key, &value)) {
                result.push(item);
            }
        }

        Ok(result)
    }

    fn to_map(
        &self,
    ) -> Result<std::collections::HashMap<ByteString, BlockEventInfo>, KvStoreError> {
        let mut result = std::collections::HashMap::new();
        let store_map = self.store.to_map()?;

        for (key_bytes, value_bytes) in store_map {
            let key = self.decode_key(&key_bytes)?;
            let value = self.decode_value(&value_bytes)?;
            result.insert(key, value);
        }

        Ok(result)
    }

    fn non_empty(&self) -> Result<bool, KvStoreError> { self.store.non_empty() }
}

/// Compress bytes using LZ4 with varint length prefix (compatible with Java LZ4CompressorWithLength)
fn compress_bytes(bytes: &[u8]) -> Vec<u8> {
    use prost::encoding::encode_varint;

    let compressed = lz4_flex::compress(bytes);
    let mut result = Vec::new();

    // Encode original (decompressed) length as varint to match Java format
    encode_varint(bytes.len() as u64, &mut result);
    result.extend_from_slice(&compressed);
    result
}

/// Decompress bytes using LZ4 with varint length prefix (compatible with Java LZ4DecompressorWithLength)
fn decompress_bytes(bytes: &[u8]) -> Result<Vec<u8>, KvStoreError> {
    use std::io::Cursor;

    use prost::encoding::decode_varint;

    let mut cursor = Cursor::new(bytes);

    // Decode varint length prefix (matching Java format)
    let decompressed_length = decode_varint(&mut cursor).map_err(|e| {
        KvStoreError::SerializationError(format!("Failed to decode varint length: {}", e))
    })? as usize;

    let compressed_data = &bytes[cursor.position() as usize..];

    // Decompress with the decoded length
    lz4_flex::decompress(compressed_data, decompressed_length)
        .map_err(|e| KvStoreError::SerializationError(format!("LZ4 decompression failed: {}", e)))
}

#[cfg(test)]
mod tests {
    use models::casper::{
        report_proto, DeployInfo, ReportProduceProto, ReportProto, SingleReport,
        SystemDeployInfoWithEventData,
    };
    use models::rhoapi::{Expr, ListParWithRandom, Par};
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;

    use super::*;

    fn produce(value: i64) -> ReportProto {
        let par = Par {
            exprs: vec![Expr {
                expr_instance: Some(models::rhoapi::expr::ExprInstance::GInt(value)),
            }],
            ..Default::default()
        };
        ReportProto {
            report: Some(report_proto::Report::Produce(ReportProduceProto {
                channel: Some(par.clone()),
                data: Some(ListParWithRandom {
                    pars: vec![par],
                    ..Default::default()
                }),
            })),
        }
    }

    fn deploy(sig: &str, events: i64) -> DeployInfoWithEventData {
        DeployInfoWithEventData {
            deploy_info: Some(DeployInfo {
                sig: sig.to_string(),
                deployer: format!("deployer of {sig}"),
                ..Default::default()
            })
            .into(),
            report: vec![SingleReport {
                events: (0..events).map(produce).collect(),
                phase: 2,
            }],
        }
    }

    fn report() -> BlockEventInfo {
        BlockEventInfo {
            block_info: Some(LightBlockInfo {
                block_hash: "block".to_string(),
                ..Default::default()
            })
            .into(),
            deploys: vec![deploy("a", 3), deploy("b", 0), deploy("c", 5)],
            system_deploys: vec![SystemDeployInfoWithEventData {
                system_deploy: None.into(),
                report: vec![SingleReport {
                    events: vec![produce(9)],
                    phase: 0,
                }],
            }],
            post_state_hash: vec![7u8; 32].into(),
        }
    }

    #[test]
    fn streamed_deploys_and_post_state_match_the_decoded_report() {
        let report = report();
        let encoded = EncodedBlockReport::encode(&report);

        let mut streamed = Vec::new();
        encoded
            .for_each_deploy(|deploy| streamed.push(deploy))
            .unwrap();
        assert_eq!(streamed, report.deploys);
        let mut system = Vec::new();
        encoded
            .for_each_system_deploy(|deploy| system.push(deploy))
            .unwrap();
        assert_eq!(system, report.system_deploys);
        let mut infos = Vec::new();
        encoded
            .for_each_deploy_info(|info| infos.push(Some(info)))
            .unwrap();
        let expected_infos: Vec<_> = report
            .deploys
            .iter()
            .map(|d| d.deploy_info.clone())
            .collect();
        assert_eq!(infos, expected_infos);
        assert_eq!(encoded.block_info().unwrap(), report.block_info);
        assert_eq!(
            encoded.post_state_hash().unwrap(),
            report.post_state_hash.to_vec()
        );
        assert_eq!(encoded.decode().unwrap(), report);
    }

    #[test]
    fn find_deploy_returns_only_the_deploy_with_the_signature() {
        let report = report();
        let encoded = EncodedBlockReport::encode(&report);

        for expected in &report.deploys {
            let sig = &expected.deploy_info.as_ref().unwrap().sig;
            assert_eq!(encoded.find_deploy(sig).unwrap().as_ref(), Some(expected));
        }
        assert_eq!(encoded.find_deploy("missing").unwrap(), None);
    }

    #[test]
    fn block_info_added_to_an_encoding_without_one_decodes_as_set() {
        let report = report();
        let block_info = report.block_info.clone().unwrap();
        let mut without = report.clone();
        without.block_info = None.into();

        let encoded = EncodedBlockReport::encode(&without).with_block_info(block_info);
        assert_eq!(encoded.decode().unwrap(), report);
    }

    #[test]
    fn a_truncated_report_is_refused() {
        let bytes = EncodedBlockReport::encode(&report()).as_bytes().to_vec();
        let truncated = EncodedBlockReport::new(bytes[..bytes.len() - 3].to_vec());

        assert!(truncated.for_each_deploy(|_| {}).is_err());
        assert!(truncated.post_state_hash().is_err());
        assert!(truncated.find_deploy("missing").is_err());
    }

    #[test]
    fn encoded_and_decoded_entries_are_interchangeable_in_the_store() {
        let store = CompressedBlockEventInfoStore::new(Arc::new(InMemoryKeyValueStore::new()));
        let report = report();
        let (typed, encoded) = (b"typed".to_vec(), b"encoded".to_vec());

        store.put(vec![(typed.clone(), report.clone())]).unwrap();
        store
            .put_encoded(encoded.clone(), &EncodedBlockReport::encode(&report))
            .unwrap();

        assert_eq!(
            store
                .get_encoded(&typed)
                .unwrap()
                .unwrap()
                .decode()
                .unwrap(),
            report
        );
        assert_eq!(store.get(&vec![encoded]).unwrap(), vec![Some(report)]);
        assert_eq!(store.get_encoded(&b"missing".to_vec()).unwrap(), None);
    }
}
