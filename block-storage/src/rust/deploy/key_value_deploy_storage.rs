// See block-storage/src/main/scala/coop/rchain/blockstorage/deploy/KeyValueDeployStorage.scala

use std::collections::{HashMap, HashSet, VecDeque};
use std::marker::PhantomData;
// Added by the dev merge of 2026-11-18 (DR-138, P-POOL): the pool totals
// count the envelope rows once per opened store.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeLimits, StoredDeployEnvelope};
use models::rust::deploy_id::{DeployIdV6, DeployLookupId};
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};
use shared::rust::store::key_value_typed_store::KeyValueTypedStore;
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
use shared::rust::{BitVector, ByteString};

pub const MAX_ENVELOPE_REJECTIONS: usize = 4096;
pub const MAX_ENVELOPE_REJECTION_REASON_BYTES: usize = 1024;

#[derive(Clone, Debug)]
pub enum PendingDeployCandidate {
    Legacy(Signed<DeployData>),
    Envelope(DeployEnvelope),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvelopeRejection {
    pub deploy_id: DeployIdV6,
    pub pre_state_root: Option<ByteString>,
    pub block_number: i64,
    pub reason: String,
}

// Changed by the ca-canary merge of 2026-11-25 (A4 G10): the bounds are
// ca-canary's configured `offer_rejection_log_capacity` and
// `offer_rejection_reason_bytes`. A capacity of zero turns the log off.
struct EnvelopeRejectionEntries {
    capacity: usize,
    reason_bytes: usize,
    order: VecDeque<DeployIdV6>,
    entries: HashMap<DeployIdV6, EnvelopeRejection>,
}

impl EnvelopeRejectionEntries {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            reason_bytes: MAX_ENVELOPE_REJECTION_REASON_BYTES,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    fn evict_to_capacity(&mut self) {
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }
}

impl Default for EnvelopeRejectionEntries {
    fn default() -> Self { Self::with_capacity(MAX_ENVELOPE_REJECTIONS) }
}

#[derive(Clone, Default)]
pub struct EnvelopeRejectionLog(Arc<parking_lot::Mutex<EnvelopeRejectionEntries>>);

impl EnvelopeRejectionLog {
    #[cfg(test)]
    fn with_capacity(capacity: usize) -> Self {
        Self(Arc::new(parking_lot::Mutex::new(
            EnvelopeRejectionEntries::with_capacity(capacity),
        )))
    }

    fn set_bounds(&self, capacity: usize, reason_bytes: usize) {
        let mut log = self.0.lock();
        log.capacity = capacity;
        log.reason_bytes = reason_bytes;
        log.evict_to_capacity();
    }

    // Changed by the ca-canary merge of 2026-11-25 (A4 G10): the bounds are
    // read under the lock, because `set_bounds` can change them.
    // fn record(&self, mut rejection: EnvelopeRejection) {
    //     if rejection.reason.len() > MAX_ENVELOPE_REJECTION_REASON_BYTES {
    //         let mut end = MAX_ENVELOPE_REJECTION_REASON_BYTES;
    //         while !rejection.reason.is_char_boundary(end) {
    //             end -= 1;
    //         }
    //         rejection.reason.truncate(end);
    //     }
    //     let deploy_id = rejection.deploy_id;
    //     let mut log = self.0.lock();
    //     if log.entries.insert(deploy_id, rejection).is_none() {
    //         log.order.push_back(deploy_id);
    //     }
    //     while log.order.len() > log.capacity {
    //         if let Some(oldest) = log.order.pop_front() {
    //             log.entries.remove(&oldest);
    //         }
    //     }
    // }
    fn record(&self, mut rejection: EnvelopeRejection) {
        let mut log = self.0.lock();
        if log.capacity == 0 {
            return;
        }
        if rejection.reason.len() > log.reason_bytes {
            let mut end = log.reason_bytes;
            while !rejection.reason.is_char_boundary(end) {
                end -= 1;
            }
            rejection.reason.truncate(end);
        }
        let deploy_id = rejection.deploy_id;
        if log.entries.insert(deploy_id, rejection).is_none() {
            log.order.push_back(deploy_id);
        }
        log.evict_to_capacity();
    }

    fn get(&self, deploy_id: &DeployIdV6) -> Option<EnvelopeRejection> {
        self.0.lock().entries.get(deploy_id).cloned()
    }

    fn clear(&self, deploy_id: &DeployIdV6) {
        let mut log = self.0.lock();
        if log.entries.remove(deploy_id).is_some() {
            log.order.retain(|recorded| recorded != deploy_id);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize { self.0.lock().entries.len() }

    #[cfg(test)]
    fn ordered_ids(&self) -> Vec<DeployIdV6> { self.0.lock().order.iter().copied().collect() }
}

// Changed by the dev merge of 2026-11-18 (DR-138): dev's pool sizes.
// use super::deploy_record_quarantine::DeployRecordQuarantine;
use super::deploy_record_quarantine::{DeployRecordQuarantine, StoredSizes};

pub const DEPLOY_STORAGE_DB: &str = "deploy_storage";
pub const DEPLOY_STORAGE_QUARANTINE_DB: &str = "deploy_storage_quarantine";
pub const REJECTED_DEPLOY_BUFFER_DB: &str = "rejected_deploy_buffer";
pub const REJECTED_DEPLOY_BUFFER_QUARANTINE_DB: &str = "rejected_deploy_buffer_quarantine";
pub const DEPLOY_STORAGE_SEEDS_DB: &str = "deploy_storage_seeds";
pub const REJECTED_DEPLOY_BUFFER_SEEDS_DB: &str = "rejected_deploy_buffer_seeds";

const DEPLOY_STORE_SIZE_METRIC: &str = "deploy.store.size";
const DEPLOY_STORE_BYTES_METRIC: &str = "deploy.store.bytes";
const DEPLOY_STORE_READ_ALL_DECODED_METRIC: &str = "deploy-store.read-all.decoded";

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    serde::Deserialize,
    serde::Serialize
)]
#[serde(rename_all = "kebab-case", deny_unknown_fields, default)]
pub struct DeployPoolLimits {
    pub max_records: usize,
    pub max_bytes: u64,
}

impl Default for DeployPoolLimits {
    fn default() -> Self {
        Self {
            max_records: 512,
            max_bytes: 16 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolRefusal {
    TooLarge {
        record_bytes: u64,
        limit: u64,
    },
    Full {
        resource: &'static str,
        required: u64,
        limit: u64,
    },
}

impl DeployPoolLimits {
    fn refusal(&self, sizes: &StoredSizes, record_bytes: u64) -> Option<PoolRefusal> {
        if record_bytes > self.max_bytes {
            return Some(PoolRefusal::TooLarge {
                record_bytes,
                limit: self.max_bytes,
            });
        }
        if sizes.records() >= self.max_records {
            return Some(PoolRefusal::Full {
                resource: "records",
                required: sizes.records() as u64 + 1,
                limit: self.max_records as u64,
            });
        }
        let required = sizes.bytes().saturating_add(record_bytes);
        (required > self.max_bytes).then_some(PoolRefusal::Full {
            resource: "bytes",
            required,
            limit: self.max_bytes,
        })
    }
}

pub trait DeployStoreName {
    const NAME: &'static str;
    const QUARANTINE_NAME: &'static str;
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): only a
    // store with an envelope table names one; the rejected-deploy buffer has none. It was:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '185,185p'
    const ENVELOPE_NAME: Option<&'static str> = None;
    // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): dev's seed store.
    const SEEDS_NAME: &'static str;
    const SIZE_WARNING_THRESHOLD: Option<usize> = None;
}

#[derive(Clone)]
pub struct DeployStorageName;

impl DeployStoreName for DeployStorageName {
    const NAME: &'static str = DEPLOY_STORAGE_DB;
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // deploy storage is the store with an envelope table. It was:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '196,196p'
    const ENVELOPE_NAME: Option<&'static str> = Some("deploy_envelope_storage");
    const QUARANTINE_NAME: &'static str = DEPLOY_STORAGE_QUARANTINE_DB;
    const SEEDS_NAME: &'static str = DEPLOY_STORAGE_SEEDS_DB;
}

#[derive(Clone)]
pub struct RejectedDeployBufferName;

impl DeployStoreName for RejectedDeployBufferName {
    const NAME: &'static str = REJECTED_DEPLOY_BUFFER_DB;
    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // envelope table of the rejected-deploy buffer. Offered recovery was its only writer and reader
    // and retires; the buffer keeps the tables of 3c5d4fe4c. Restore:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '206,206p'
    const QUARANTINE_NAME: &'static str = REJECTED_DEPLOY_BUFFER_QUARANTINE_DB;
    const SEEDS_NAME: &'static str = REJECTED_DEPLOY_BUFFER_SEEDS_DB;
    const SIZE_WARNING_THRESHOLD: Option<usize> = Some(1_000);
}

/// Deploys sharing a name seed create the same unforgeable names, so a store
/// admits at most one of them through its checked insert. `seeds` maps each
/// claimed seed to the sig holding it, and that sig back to the seed, so a
/// removal by sig releases the claim without reading the record. A claim is
/// written before its record and released after its record is deleted, so a
/// claim may briefly name a sig with no record yet; claims whose record never
/// arrived are dropped when the store opens.
#[derive(Clone)]
pub struct KeyValueDeployStore<N: DeployStoreName> {
    pub store: KeyValueTypedStoreImpl<ByteString, Signed<DeployData>>,
    quarantine: DeployRecordQuarantine,
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): `None`
    // for a store without an envelope table. It was:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '223,223p'
    pub envelope_store: Option<KeyValueTypedStoreImpl<ByteString, StoredDeployEnvelope>>,
    pub envelope_rejections: EnvelopeRejectionLog,
    envelope_operations: Arc<parking_lot::Mutex<()>>,
    // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): dev's seed store.
    seeds: Arc<dyn KeyValueStore>,
    // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): set when dev's
    // pool totals hold the envelope rows.
    envelopes_counted: Arc<AtomicBool>,
    _name: PhantomData<N>,
}

pub struct PreparedDeploy {
    key: BitVector,
    value: BitVector,
    sig: ByteString,
    seed: ByteString,
}

pub struct DeployRecordSnapshot {
    key: BitVector,
    value: Option<BitVector>,
    verified: bool,
}

impl DeployRecordSnapshot {
    pub fn is_present(&self) -> bool { self.verified }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PreparedInsertResult {
    Inserted,
    AlreadyPresent,
    Changed,
    /// Another deploy holds this deploy's name seed.
    SeedHeld(ByteString),
    Refused(PoolRefusal),
}

// Added by the dev merge of 2026-11-18 (DR-138, P-POOL): an offered envelope
// encoded once for dev's pool check and insert, as `PreparedDeploy` is.
pub struct PreparedEnvelope {
    deploy_id: DeployIdV6,
    key: BitVector,
    value: BitVector,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EnvelopeInsertResult {
    Inserted,
    AlreadyPresent,
    Refused(PoolRefusal),
}

#[derive(Debug)]
pub enum DeployPreparationError {
    InvalidSignature,
    UnsupportedAlgorithm(String),
    Serialization(KvStoreError),
}

impl From<DeployPreparationError> for KvStoreError {
    fn from(error: DeployPreparationError) -> Self {
        match error {
            DeployPreparationError::InvalidSignature => {
                Self::SerializationError("Invalid deploy signature".to_string())
            }
            DeployPreparationError::UnsupportedAlgorithm(algorithm) => {
                Self::SerializationError(format!("Unknown signature algorithm: {algorithm}"))
            }
            DeployPreparationError::Serialization(error) => error,
        }
    }
}

pub type KeyValueDeployStorage = KeyValueDeployStore<DeployStorageName>;
/// Per-node local buffer of deploys rejected during multi-parent merge.
///
/// When the merge algorithm drops a deploy from the canonical merged state,
/// its data is placed here so the block creator can re-propose it in a
/// subsequent block. Each validator maintains its own buffer; there is no
/// cross-validator coordination.
pub type KeyValueRejectedDeployBuffer = KeyValueDeployStore<RejectedDeployBufferName>;

impl<N: DeployStoreName> KeyValueDeployStore<N> {
    pub async fn new(kvm: &mut impl KeyValueStoreManager) -> Result<Self, KvStoreError> {
        let kv_store = kvm.store(N::NAME.to_string()).await?;
        let quarantine_kv_store = kvm.store(N::QUARANTINE_NAME.to_string()).await?;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): a
        // store opens an envelope table only when it names one. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '310,310p'
        let envelopes = match N::ENVELOPE_NAME {
            Some(name) => Some(kvm.store(name.to_string()).await?),
            None => None,
        };
        // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): dev's seed
        // store joins the branch's envelope store.
        // Self::from_stores(kv_store, quarantine_kv_store, envelopes)
        let seeds_kv_store = kvm.store(N::SEEDS_NAME.to_string()).await?;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // shared constructor takes the envelope table when the store has one. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '315,315p'
        Self::from_key_value_stores(kv_store, quarantine_kv_store, envelopes, seeds_kv_store)
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // constructor that both stores share; the `from_stores` of each store names its tables. It was:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '318,318p'
    fn from_key_value_stores(
        store: Arc<dyn KeyValueStore>,
        quarantine: Arc<dyn KeyValueStore>,
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope table is optional. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '321,321p'
        envelopes: Option<Arc<dyn KeyValueStore>>,
        // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): dev's seed store.
        seeds: Arc<dyn KeyValueStore>,
    ) -> Result<Self, KvStoreError> {
        let quarantine = DeployRecordQuarantine::new(N::NAME, quarantine);
        let storage = Self {
            store: KeyValueTypedStoreImpl::with_value_codec(
                store,
                super::deploy_codec::encode,
                super::deploy_codec::decode,
            ),
            // Changed by the dev merge of 2026-11-18 (DR-138): dev builds the
            // quarantine before the storage and adds the seed store; the
            // branch adds the envelope store.
            // quarantine: DeployRecordQuarantine::new(N::NAME, quarantine),
            quarantine,
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // `None` without an envelope table. It was:
            // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '337,337p'
            envelope_store: envelopes.map(KeyValueTypedStoreImpl::new),
            envelope_rejections: EnvelopeRejectionLog::default(),
            envelope_operations: Arc::new(parking_lot::Mutex::new(())),
            seeds,
            envelopes_counted: Arc::default(),
            _name: PhantomData,
        };
        storage.quarantine.restore_readable(&storage.store)?;
        storage.drop_claims_without_records()?;
        Ok(storage)
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the deploy
// storage is the store with an envelope table: its constructor takes the table, and the envelope
// writes are its methods alone. The rejected-deploy buffer has no envelope table.
impl KeyValueDeployStorage {
    pub fn from_stores(
        store: Arc<dyn KeyValueStore>,
        quarantine: Arc<dyn KeyValueStore>,
        envelopes: Arc<dyn KeyValueStore>,
        seeds: Arc<dyn KeyValueStore>,
    ) -> Result<Self, KvStoreError> {
        Self::from_key_value_stores(store, quarantine, Some(envelopes), seeds)
    }

    fn envelope_table(
        &self,
    ) -> Result<&KeyValueTypedStoreImpl<ByteString, StoredDeployEnvelope>, KvStoreError> {
        self.envelope_store.as_ref().ok_or_else(|| {
            KvStoreError::InvalidArgument("the deploy storage has no envelope table".to_string())
        })
    }

    pub fn add_envelopes(&self, envelopes: &[DeployEnvelope]) -> Result<(), KvStoreError> {
        let mut entries = Vec::with_capacity(envelopes.len());
        for envelope in envelopes {
            let DeployLookupId::V6(deploy_id) = envelope.identity() else {
                return Err(KvStoreError::InvalidArgument(
                    "legacy deploys belong in the legacy rejected-deploy table".to_string(),
                ));
            };
            // Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): each row
            // is encoded here, so dev's pool totals charge its stored value, as
            // dev's `add_prepared` does.
            // let stored =
            //     StoredDeployEnvelope::new(envelope).map_err(KvStoreError::SerializationError)?;
            // entries.push((deploy_id.as_ref().to_vec(), stored));
            entries.push(self.envelope_row(deploy_id, envelope)?);
        }
        // self.envelope_store.put(entries)
        let sized: Vec<_> = entries
            .iter()
            .map(|(key, value)| (key.clone(), value.len() as u64))
            .collect();
        let mut sizes = self.sizes()?;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope table of the deploy storage. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '371,371p'
        self.envelope_table()?.raw_store().put(entries)?;
        for (key, len) in sized {
            sizes.insert(key, len);
        }
        Self::publish(&sizes);
        Ok(())
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): an envelope row
    // as the envelope store encodes it.
    fn envelope_row(
        &self,
        deploy_id: &DeployIdV6,
        envelope: &DeployEnvelope,
    ) -> Result<(BitVector, BitVector), KvStoreError> {
        let stored =
            StoredDeployEnvelope::new(envelope).map_err(KvStoreError::SerializationError)?;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope table of the deploy storage. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '388,392p'
        let envelope_store = self.envelope_table()?;
        Ok((
            envelope_store.encode_key(&deploy_id.as_ref().to_vec())?,
            envelope_store.encode_value(&stored)?,
        ))
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
// rejected-deploy buffer opens the stores of 3c5d4fe4c, without an envelope table.
impl KeyValueRejectedDeployBuffer {
    pub fn from_stores(
        store: Arc<dyn KeyValueStore>,
        quarantine: Arc<dyn KeyValueStore>,
        seeds: Arc<dyn KeyValueStore>,
    ) -> Result<Self, KvStoreError> {
        Self::from_key_value_stores(store, quarantine, None, seeds)
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the methods of
// both stores continue.
impl<N: DeployStoreName> KeyValueDeployStore<N> {
    pub fn get_by_sig(&self, sig: &[u8]) -> Result<Option<Signed<DeployData>>, KvStoreError> {
        let key: ByteString = sig.to_vec();
        let results = self.store.get(&vec![key])?;
        Ok(results.into_iter().next().flatten())
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): dev's seed claims
    // and pool sizes. A legacy record claims `deploy_name_seed`, the seed its
    // names derive from. An offered envelope claims no seed: its names derive
    // from its identity (DR-71), and the envelope store is keyed by that
    // identity, so no other envelope can share its seed.
    const SEED_HOLDER: u8 = 0;
    const SIG_SEED: u8 = 1;

    fn tagged(tag: u8, bytes: &[u8]) -> ByteString {
        let mut key = Vec::with_capacity(bytes.len() + 1);
        key.push(tag);
        key.extend_from_slice(bytes);
        key
    }

    fn drop_claims_without_records(&self) -> Result<(), KvStoreError> {
        for (key, value) in self.seeds.to_map()? {
            let sig = match key.split_first() {
                Some((&Self::SEED_HOLDER, _)) => value.clone(),
                Some((&Self::SIG_SEED, sig)) => sig.to_vec(),
                _ => {
                    return Err(KvStoreError::InvalidArgument(format!(
                        "{} holds a seed claim key with no known tag",
                        N::SEEDS_NAME
                    )))
                }
            };
            if !self.contains_sig(&sig)? {
                self.seeds.delete_if_value(&key, &value)?;
            }
        }
        Ok(())
    }

    /// The sig holding `seed` here, if any. A holder may be mid-insert, so
    /// its record is not yet guaranteed to exist.
    pub fn seed_holder(&self, seed: &[u8]) -> Result<Option<ByteString>, KvStoreError> {
        self.seeds.get_one(&Self::tagged(Self::SEED_HOLDER, seed))
    }

    /// Claims `seed` for `sig`, returning the other sig holding it, if any.
    fn claim_seed(&self, seed: &[u8], sig: &[u8]) -> Result<Option<ByteString>, KvStoreError> {
        let holder_key = Self::tagged(Self::SEED_HOLDER, seed);
        loop {
            let held = self
                .seeds
                .put_one_if_absent(holder_key.clone(), sig.to_vec())?;
            if !held {
                match self.seeds.get_one(&holder_key)? {
                    Some(holder) if holder == sig => {}
                    Some(holder) => return Ok(Some(holder)),
                    None => continue,
                }
            }
            self.seeds
                .put_one(Self::tagged(Self::SIG_SEED, sig), seed.to_vec())?;
            return Ok(None);
        }
    }

    fn release_seed_of(&self, sig: &[u8]) -> Result<(), KvStoreError> {
        let sig_key = Self::tagged(Self::SIG_SEED, sig);
        if let Some(seed) = self.seeds.get_one(&sig_key)? {
            self.seeds
                .delete_if_value(&Self::tagged(Self::SEED_HOLDER, &seed), &sig.to_vec())?;
            self.seeds.delete_if_value(&sig_key, &seed)?;
        }
        Ok(())
    }

    // Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): the records of
    // a store are its legacy rows and its envelope rows, so dev's pool totals
    // also count the envelope rows, once per opened store.
    // fn sizes(&self) -> Result<parking_lot::MutexGuard<'_, StoredSizes>, KvStoreError> {
    //     let mut sizes = self.quarantine.sizes().lock();
    //     sizes.load(&self.store)?;
    //     Ok(sizes)
    // }
    fn sizes(&self) -> Result<parking_lot::MutexGuard<'_, StoredSizes>, KvStoreError> {
        let mut sizes = self.quarantine.sizes().lock();
        sizes.load(&self.store)?;
        if !self.envelopes_counted.load(Ordering::Relaxed) {
            let mut rows = Vec::new();
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the envelope rows of a store with an envelope table. It was:
            // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '484,489p'
            if let Some(envelope_store) = &self.envelope_store {
                envelope_store
                    .raw_store()
                    .iterate_while(&mut |key, value| {
                        rows.push((key, value.len() as u64));
                        Ok(true)
                    })?;
            }
            for (key, len) in rows {
                sizes.insert(key, len);
            }
            self.envelopes_counted.store(true, Ordering::Relaxed);
        }
        Ok(sizes)
    }

    fn publish(sizes: &StoredSizes) {
        metrics::gauge!(DEPLOY_STORE_SIZE_METRIC, "store" => N::NAME).set(sizes.records() as f64);
        metrics::gauge!(DEPLOY_STORE_BYTES_METRIC, "store" => N::NAME).set(sizes.bytes() as f64);
    }

    pub fn refusal(
        &self,
        deploy: &PreparedDeploy,
        limits: DeployPoolLimits,
    ) -> Result<Option<PoolRefusal>, KvStoreError> {
        Ok(limits.refusal(&*self.sizes()?, deploy.value.len() as u64))
    }

    pub fn add(&self, deploys: Vec<Signed<DeployData>>) -> Result<(), KvStoreError> {
        let prepared = deploys
            .iter()
            .map(|deploy| self.prepare(deploy))
            .collect::<Result<Vec<_>, _>>()?;
        self.add_prepared(prepared)
    }

    pub fn prepare(&self, deploy: &Signed<DeployData>) -> Result<PreparedDeploy, KvStoreError> {
        let value = self.store.encode_value(deploy)?;
        self.prepare_value(deploy, value)
    }

    pub fn prepare_checked(
        &self,
        deploy: &Signed<DeployData>,
    ) -> Result<PreparedDeploy, DeployPreparationError> {
        let value = super::deploy_codec::encode_checked(deploy)?;
        self.prepare_value(deploy, value)
            .map_err(DeployPreparationError::Serialization)
    }

    fn prepare_value(
        &self,
        deploy: &Signed<DeployData>,
        value: BitVector,
    ) -> Result<PreparedDeploy, KvStoreError> {
        Ok(PreparedDeploy {
            key: self.store.encode_key(&deploy.sig.to_vec())?,
            value,
            sig: deploy.sig.to_vec(),
            seed: models::rust::deploy_seed::deploy_name_seed(deploy),
        })
    }

    /// Stores every deploy, including one whose seed another deploy holds:
    /// these are deploys the node already carries, not new submissions.
    pub fn add_prepared(&self, deploys: Vec<PreparedDeploy>) -> Result<(), KvStoreError> {
        for deploy in &deploys {
            self.claim_seed(&deploy.seed, &deploy.sig)?;
        }
        let records: Vec<_> = deploys
            .into_iter()
            .map(|deploy| (deploy.key, deploy.value))
            .collect();
        let sized: Vec<_> = records
            .iter()
            .map(|(key, value)| (key.clone(), value.len() as u64))
            .collect();
        let mut sizes = self.sizes()?;
        self.store.raw_store().put(records)?;
        for (key, len) in sized {
            sizes.insert(key, len);
        }
        Self::publish(&sizes);
        Ok(())
    }

    pub fn add_prepared_if_absent(&self, deploy: PreparedDeploy) -> Result<bool, KvStoreError> {
        if self.quarantine.contains(&self.store, &deploy.key)? {
            return Ok(false);
        }
        self.claim_seed(&deploy.seed, &deploy.sig)?;
        let inserted = {
            let mut sizes = self.sizes()?;
            let len = deploy.value.len() as u64;
            let inserted = self
                .store
                .raw_store()
                .put_one_if_absent(deploy.key.clone(), deploy.value)?;
            if inserted {
                sizes.insert(deploy.key.clone(), len);
                Self::publish(&sizes);
            }
            inserted
        };
        if !inserted && !self.quarantine.contains(&self.store, &deploy.key)? {
            return Err(KvStoreError::InvalidArgument(
                "Deploy insertion was blocked by an invalid or concurrently changed record"
                    .to_string(),
            ));
        }
        Ok(inserted)
    }

    /// Atomically insert a deploy by signature, returning false when it already exists.
    pub fn add_if_absent(&self, deploy: Signed<DeployData>) -> Result<bool, KvStoreError> {
        self.add_prepared_if_absent(self.prepare(&deploy)?)
    }

    pub fn contains_sig(&self, sig: &[u8]) -> Result<bool, KvStoreError> {
        // Changed by the dev merge of 2026-11-18 (DR-138): dev checks a legacy
        // record through the quarantine, which verifies it on read (class a).
        // An identity that names a protocol-6 envelope still counts (DR-116
        // gap G6).
        // let key: ByteString = sig.to_vec();
        // // Changed by DR-116 (gap G6): a lookup identity can also name a
        // // protocol-6 envelope.
        // // Ok(self
        // //     .store
        // //     .contains(vec![key])?
        // //     .into_iter()
        // //     .next()
        // //     .unwrap_or(false))
        // if self
        //     .store
        //     .contains(vec![key])?
        //     .into_iter()
        //     .next()
        //     .unwrap_or(false)
        // {
        //     return Ok(true);
        // }
        if self
            .quarantine
            .contains(&self.store, &self.store.encode_key(&sig.to_vec())?)?
        {
            return Ok(true);
        }
        match DeployIdV6::try_from(sig) {
            Ok(deploy_id) => self.contains_envelope_id(&deploy_id),
            Err(_) => Ok(false),
        }
    }

    // Added by the dev merge of 2026-11-18 (DR-138): dev's snapshot-checked
    // insertion of a prepared legacy deploy, with its pool limits and seed
    // claim (dev PR #1025).
    pub fn inspect_sig(&self, sig: &[u8]) -> Result<DeployRecordSnapshot, KvStoreError> {
        let key = self.store.encode_key(&sig.to_vec())?;
        let (value, verified) = self.quarantine.inspect(&self.store, &key)?;
        Ok(DeployRecordSnapshot {
            key,
            value,
            verified,
        })
    }

    pub fn matches_snapshot(&self, snapshot: &DeployRecordSnapshot) -> Result<bool, KvStoreError> {
        Ok(self.store.raw_store().get_one(&snapshot.key)? == snapshot.value)
    }

    pub fn add_prepared_if_unchanged(
        &self,
        deploy: &PreparedDeploy,
        snapshot: &DeployRecordSnapshot,
        limits: DeployPoolLimits,
    ) -> Result<PreparedInsertResult, KvStoreError> {
        if deploy.key != snapshot.key {
            return Err(KvStoreError::InvalidArgument(
                "Deploy snapshot belongs to a different signature".to_string(),
            ));
        }
        let mut sizes = self.sizes()?;
        if !self.matches_snapshot(snapshot)? {
            return Ok(PreparedInsertResult::Changed);
        }
        if snapshot.verified {
            return Ok(PreparedInsertResult::AlreadyPresent);
        }
        if snapshot.value.is_some() {
            return Err(KvStoreError::InvalidArgument(
                "Deploy insertion was blocked by an invalid record".to_string(),
            ));
        }
        let len = deploy.value.len() as u64;
        if let Some(refusal) = limits.refusal(&sizes, len) {
            return Ok(PreparedInsertResult::Refused(refusal));
        }
        if let Some(holder) = self.claim_seed(&deploy.seed, &deploy.sig)? {
            return Ok(PreparedInsertResult::SeedHeld(holder));
        }
        let inserted = self
            .store
            .raw_store()
            .put_one_if_absent(deploy.key.clone(), deploy.value.clone())?;
        if !inserted {
            return Ok(PreparedInsertResult::Changed);
        }
        sizes.insert(deploy.key.clone(), len);
        Self::publish(&sizes);
        Ok(PreparedInsertResult::Inserted)
    }

    pub fn contains_envelope_id(&self, deploy_id: &DeployIdV6) -> Result<bool, KvStoreError> {
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): a
        // store without an envelope table holds no envelope. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '696,701p'
        match &self.envelope_store {
            Some(envelope_store) => Ok(envelope_store
                .contains(vec![deploy_id.as_ref().to_vec()])?
                .into_iter()
                .next()
                .unwrap_or(false)),
            None => Ok(false),
        }
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the envelope
// admission, quarantine and rejection log of the deploy storage, the store with an envelope table.
// The rejection log is the deploy storage's alone in 3c5d4fe4c too.
impl KeyValueDeployStorage {
    // Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): the unchecked
    // insert charges dev's pool totals, as dev's `add_prepared_if_absent`
    // does, through the checked insert with no limit.
    pub fn add_envelope_if_absent(&self, envelope: &DeployEnvelope) -> Result<bool, KvStoreError> {
        // let _operation = self.envelope_operations.lock();
        // let DeployLookupId::V6(deploy_id) = envelope.identity() else {
        //     return Err(KvStoreError::InvalidArgument(
        //         "legacy envelopes belong in legacy deploy storage".to_string(),
        //     ));
        // };
        // let stored =
        //     StoredDeployEnvelope::new(envelope).map_err(KvStoreError::SerializationError)?;
        // let inserted = self
        //     .envelope_store
        //     .put_one_if_absent(deploy_id.as_ref().to_vec(), stored)?;
        // if inserted {
        //     self.envelope_rejections.clear(deploy_id);
        // }
        // Ok(inserted)
        let unlimited = DeployPoolLimits {
            max_records: usize::MAX,
            max_bytes: u64::MAX,
        };
        match self.add_envelope_within(&self.prepare_envelope(envelope)?, unlimited)? {
            EnvelopeInsertResult::Inserted => Ok(true),
            EnvelopeInsertResult::AlreadyPresent => Ok(false),
            EnvelopeInsertResult::Refused(refusal) => Err(KvStoreError::InvalidArgument(format!(
                "a pool without limits refused an envelope: {refusal:?}"
            ))),
        }
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): dev's pool check
    // and checked insert for an offered envelope (dev PR #1025). The check
    // holds the pool totals across the insert, so concurrent submissions fill
    // the last slot once.
    pub fn prepare_envelope(
        &self,
        envelope: &DeployEnvelope,
    ) -> Result<PreparedEnvelope, KvStoreError> {
        let DeployLookupId::V6(deploy_id) = envelope.identity() else {
            return Err(KvStoreError::InvalidArgument(
                "legacy envelopes belong in legacy deploy storage".to_string(),
            ));
        };
        let (key, value) = self.envelope_row(deploy_id, envelope)?;
        Ok(PreparedEnvelope {
            deploy_id: *deploy_id,
            key,
            value,
        })
    }

    pub fn envelope_refusal(
        &self,
        envelope: &PreparedEnvelope,
        limits: DeployPoolLimits,
    ) -> Result<Option<PoolRefusal>, KvStoreError> {
        Ok(limits.refusal(&*self.sizes()?, envelope.value.len() as u64))
    }

    pub fn add_envelope_within(
        &self,
        envelope: &PreparedEnvelope,
        limits: DeployPoolLimits,
    ) -> Result<EnvelopeInsertResult, KvStoreError> {
        let _operation = self.envelope_operations.lock();
        {
            let mut sizes = self.sizes()?;
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the envelope table of the deploy storage. It was:
            // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '773,773p'
            let store = self.envelope_table()?.raw_store();
            if let [true] = store.contains(&vec![envelope.key.clone()])?.as_slice() {
                return Ok(EnvelopeInsertResult::AlreadyPresent);
            }
            let len = envelope.value.len() as u64;
            if let Some(refusal) = limits.refusal(&sizes, len) {
                return Ok(EnvelopeInsertResult::Refused(refusal));
            }
            if !store.put_one_if_absent(envelope.key.clone(), envelope.value.clone())? {
                return Ok(EnvelopeInsertResult::AlreadyPresent);
            }
            sizes.insert(envelope.key.clone(), len);
            Self::publish(&sizes);
        }
        self.envelope_rejections.clear(&envelope.deploy_id);
        Ok(EnvelopeInsertResult::Inserted)
    }

    pub fn quarantine_envelope(&self, rejection: EnvelopeRejection) -> Result<bool, KvStoreError> {
        let _operation = self.envelope_operations.lock();
        let removed = self.remove_envelope_by_id(&rejection.deploy_id)?;
        self.envelope_rejections.record(rejection);
        Ok(removed)
    }

    pub fn envelope_rejection(&self, deploy_id: &DeployIdV6) -> Option<EnvelopeRejection> {
        self.envelope_rejections.get(deploy_id)
    }

    // Added by the ca-canary merge of 2026-11-25 (A4 G10): ca-canary's
    // configured rejection-log bounds apply to the envelope rejection log.
    pub fn set_rejection_log_bounds(&self, capacity: usize, reason_bytes: usize) {
        self.envelope_rejections.set_bounds(capacity, reason_bytes)
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the methods of
// both stores continue.
impl<N: DeployStoreName> KeyValueDeployStore<N> {
    pub fn remove_envelope_by_id(&self, deploy_id: &DeployIdV6) -> Result<bool, KvStoreError> {
        // Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): a
        // store without an envelope table holds no envelope to remove.
        let Some(envelope_store) = &self.envelope_store else {
            return Ok(false);
        };
        let key: ByteString = deploy_id.as_ref().to_vec();
        // Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): the deletion
        // releases the row's charge in dev's pool totals, as dev's
        // `delete_keys` does.
        // Ok(self
        //     .envelope_store
        //     .raw_store()
        //     .delete(vec![self.envelope_store.encode_key(&key)?])?
        //     > 0)
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope table of the store. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '812,814p'
        let key = envelope_store.encode_key(&key)?;
        let mut sizes = self.sizes()?;
        let removed = envelope_store.raw_store().delete(vec![key.clone()])?;
        sizes.remove(&key);
        Self::publish(&sizes);
        Ok(removed > 0)
    }

    /// The signature of every stored deploy, read from the keys without
    /// decoding a deploy.
    pub fn sigs(&self) -> Result<Vec<ByteString>, KvStoreError> {
        // Changed by the dev merge of 2026-11-18 (DR-138): dev reads the legacy
        // signatures through the quarantine, which skips a damaged record
        // (class a). The protocol-6 envelope identities follow (DR-116 gap G6).
        // let mut sigs = Vec::new();
        // self.store.raw_store().iterate_while(&mut |key, _| {
        //     sigs.push(self.store.decode_key(&key)?);
        //     Ok(true)
        // })?;
        let mut sigs = self.quarantine.sigs(&self.store)?;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope identities of a store with an envelope table. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '832,837p'
        if let Some(envelope_store) = &self.envelope_store {
            envelope_store.raw_store().iterate_while(&mut |key, _| {
                sigs.push(envelope_store.decode_key(&key)?);
                Ok(true)
            })?;
        }
        Ok(sigs)
    }

    pub fn remove(&self, deploys: Vec<Signed<DeployData>>) -> Result<(), KvStoreError> {
        let keys = deploys
            .iter()
            .map(|deploy| self.store.encode_key(&deploy.sig.to_vec()))
            .collect::<Result<Vec<_>, _>>()?;
        self.delete_keys(keys)?;
        for deploy in &deploys {
            self.release_seed_of(&deploy.sig)?;
        }
        Ok(())
    }

    pub fn remove_by_sig(&self, sig: &[u8]) -> Result<bool, KvStoreError> {
        let key: ByteString = sig.to_vec();
        // Changed by the dev merge of 2026-11-18 (DR-138): dev deletes a legacy
        // record through `delete_keys`, which keeps the pool sizes, and
        // releases its seed claim (class a). An identity that names a
        // protocol-6 envelope still removes the envelope (DR-116 gap G6).
        // if self
        //     .store
        //     .raw_store()
        //     .delete(vec![self.store.encode_key(&key)?])?
        //     > 0
        // {
        //     return Ok(true);
        // }
        let key = self.store.encode_key(&key)?;
        let removed = self.delete_keys(vec![key])? > 0;
        self.release_seed_of(sig)?;
        if removed {
            return Ok(true);
        }
        match DeployIdV6::try_from(sig) {
            Ok(deploy_id) => self.remove_envelope_by_id(&deploy_id),
            Err(_) => Ok(false),
        }
    }

    // Added by the dev merge of 2026-11-18 (DR-138): dev's deletion, which
    // keeps the pool sizes.
    fn delete_keys(&self, keys: Vec<BitVector>) -> Result<usize, KvStoreError> {
        let mut sizes = self.sizes()?;
        let removed = self.store.raw_store().delete(keys.clone())?;
        for key in &keys {
            sizes.remove(key);
        }
        Self::publish(&sizes);
        Ok(removed)
    }

    pub fn any<F>(&self, predicate: F) -> Result<bool, KvStoreError>
    where F: FnMut(&Signed<DeployData>) -> Result<bool, KvStoreError> {
        self.quarantine.any(&self.store, predicate)
    }

    pub fn read_all(&self) -> Result<HashSet<Signed<DeployData>>, KvStoreError> {
        let all = self.quarantine.read_all(&self.store)?;
        // Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): once the pool
        // totals hold the envelope rows, a read reports them, as every write
        // does. A read still never scans for the totals.
        // metrics::gauge!(DEPLOY_STORE_SIZE_METRIC, "store" => N::NAME).set(all.len() as f64);
        match self.envelopes_counted.load(Ordering::Relaxed) {
            true => Self::publish(&self.quarantine.sizes().lock()),
            false => {
                metrics::gauge!(DEPLOY_STORE_SIZE_METRIC, "store" => N::NAME).set(all.len() as f64)
            }
        }
        metrics::counter!(DEPLOY_STORE_READ_ALL_DECODED_METRIC, "store" => N::NAME)
            .increment(all.len() as u64);
        if let Some(limit) = N::SIZE_WARNING_THRESHOLD {
            if all.len() > limit {
                tracing::warn!(
                    store = N::NAME,
                    size = all.len(),
                    limit,
                    "deploy store above size warning threshold"
                );
            }
        }
        Ok(all)
    }

    /// Check if the storage contains any pending deploys. O(1) time and space.
    pub fn non_empty(&self) -> Result<bool, KvStoreError> {
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): a
        // store without an envelope table checks its legacy table, as in 3c5d4fe4c. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '925,925p'
        match &self.envelope_store {
            Some(envelope_store) => Ok(self.store.non_empty()? || envelope_store.non_empty()?),
            None => self.store.non_empty(),
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (ruling 3): the pending
    // count is the pool total, which counts the v6.1 envelope rows and the
    // legacy rows. ca-canary counted the legacy rows only.
    // pub fn pending_count(&self) -> Result<Option<usize>, KvStoreError> {
    //     self.store.raw_store().entry_count()
    // }
    pub fn pending_count(&self) -> Result<Option<usize>, KvStoreError> {
        Ok(Some(self.sizes()?.records()))
    }
}

impl KeyValueDeployStore<DeployStorageName> {
    pub fn read_all_envelopes(
        &self,
        limits: DeployEnvelopeLimits,
    ) -> Result<Vec<PendingDeployCandidate>, KvStoreError> {
        let mut envelopes = self
            .read_all()?
            .into_iter()
            .map(PendingDeployCandidate::Legacy)
            .collect::<Vec<_>>();
        let legacy_count = envelopes.len();
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope table of the deploy storage. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '940,940p'
        for (key, stored) in self.envelope_table()?.to_map()? {
            let deploy_id = DeployIdV6::try_from(key.as_slice())
                .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
            let envelope = stored
                .decode(&DeployLookupId::V6(deploy_id), limits)
                .map_err(KvStoreError::SerializationError)?;
            envelopes.push(PendingDeployCandidate::Envelope(envelope));
        }
        metrics::counter!(DEPLOY_STORE_READ_ALL_DECODED_METRIC, "store" => DEPLOY_STORAGE_DB)
            .increment((envelopes.len() - legacy_count) as u64);
        metrics::gauge!(DEPLOY_STORE_SIZE_METRIC, "store" => DEPLOY_STORAGE_DB)
            .set(envelopes.len() as f64);
        envelopes.sort_by(|left, right| {
            let left_id = match left {
                PendingDeployCandidate::Legacy(deploy) => deploy.sig.as_ref(),
                PendingDeployCandidate::Envelope(deploy) => deploy.identity().as_bytes(),
            };
            let right_id = match right {
                PendingDeployCandidate::Legacy(deploy) => deploy.sig.as_ref(),
                PendingDeployCandidate::Envelope(deploy) => deploy.identity().as_bytes(),
            };
            left_id.cmp(right_id)
        });
        Ok(envelopes)
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; decision Q8):
// `read_all_envelopes` of the rejected-deploy buffer, which only offered recovery read
// (interpreter_util.rs, block_creator.rs, block_admission.rs). Restore:
// git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '967,987p'

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroUsize;
    use std::sync::{Arc, Barrier};

    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signed::Cosigned;
    use metrics_util::debugging::{DebugValue, DebuggingRecorder};
    use models::rust::cost_deploy_data::DeployData as CostDeployData;
    use models::rust::phlo_controls::PhloControlsLimits;
    use models::rust::phlo_intent::PhloFundingIntentLimits;
    use models::rust::phlo_wire::PhloWireLimits;
    use models::rust::signed_phlo_deploy::FundedDeployLimits;
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use shared::rust::store::key_value_store::KeyValueStore;

    use super::*;

    fn deploy(time_stamp: i64) -> Signed<DeployData> {
        Signed::create(
            DeployData {
                term: "Nil".to_string(),
                time_stamp,
                phlo_price: (1).into(),
                phlo_limit: 100_000,
                valid_after_block_number: 0,
                shard_id: "root".to_string(),
                expiration_timestamp: None,
                parameters: Vec::new(),
            },
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[1; 32]),
        )
        .unwrap()
    }

    pub(crate) fn envelope_limits() -> DeployEnvelopeLimits {
        let wire = PhloWireLimits {
            total_bytes: 1_048_576,
            field_bytes: 524_288,
        };
        DeployEnvelopeLimits {
            payload: FundedDeployLimits {
                deploy_bytes: 2_097_152,
                signing: wire,
                funding: PhloFundingIntentLimits {
                    wire,
                    controls: PhloControlsLimits {
                        wire,
                        owners: 64,
                        schedules: 4,
                        total_classes: 16,
                    },
                    sources: 64,
                    resource_permissions: 1024,
                    authority_nodes: 4096,
                },
            },
            members: NonZeroUsize::new(64).unwrap(),
        }
    }

    pub(crate) fn body_envelope() -> DeployEnvelope {
        let body = CostDeployData {
            parameters: Vec::new(),
            term: "Nil".to_string(),
            language: "rholang".to_string(),
            time_stamp: 1,
            valid_after_block_number: 0,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
        };
        let signed = Cosigned::create_single_envelope(
            body,
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[2; 32]),
        )
        .unwrap();
        DeployEnvelope::from_body_envelope(signed).unwrap()
    }

    #[tokio::test]
    async fn envelope_storage_preserves_legacy_rows_and_v6_identity() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let legacy = deploy(5);
        let envelope = body_envelope();
        let DeployLookupId::V6(id) = envelope.identity() else {
            panic!("expected v6 identity")
        };
        storage.add_if_absent(legacy.clone()).unwrap();
        assert!(storage.add_envelope_if_absent(&envelope).unwrap());
        assert!(!storage.add_envelope_if_absent(&envelope).unwrap());
        assert!(storage.contains_envelope_id(id).unwrap());
        assert!(storage.contains_sig(&legacy.sig).unwrap());
        let identities = storage.sigs().unwrap();
        assert_eq!(identities.len(), 2);
        assert!(identities.contains(&legacy.sig.to_vec()));
        assert!(identities.contains(&id.as_ref().to_vec()));
        assert!(storage.non_empty().unwrap());
        let candidates = storage.read_all_envelopes(envelope_limits()).unwrap();
        assert!(candidates.iter().any(|candidate| matches!(candidate, PendingDeployCandidate::Legacy(deploy) if deploy == &legacy)));
        assert!(candidates.iter().any(|candidate| matches!(candidate, PendingDeployCandidate::Envelope(deploy) if deploy == &envelope)));
        assert!(storage.remove_envelope_by_id(id).unwrap());
        assert!(!storage.contains_envelope_id(id).unwrap());
        assert!(storage.contains_sig(&legacy.sig).unwrap());
        assert_eq!(storage.sigs().unwrap(), vec![legacy.sig.to_vec()]);
        let reopened = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        assert_eq!(
            reopened
                .read_all_envelopes(envelope_limits())
                .unwrap()
                .len(),
            1
        );
    }

    /// DR-116 (gap G6): the identity lookups take a deploy identity. A 32-byte
    /// key names the envelope table.
    #[tokio::test]
    async fn the_identity_lookups_name_an_envelope_by_its_deploy_id() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let legacy = deploy(5);
        let envelope = body_envelope();
        let DeployLookupId::V6(id) = envelope.identity() else {
            panic!("expected v6 identity")
        };
        let id = *id;
        storage.add_if_absent(legacy.clone()).unwrap();
        assert!(storage.add_envelope_if_absent(&envelope).unwrap());
        assert!(storage.contains_sig(id.as_ref()).unwrap());
        assert!(!storage.contains_sig(&[7; 32]).unwrap());
        assert!(storage.remove_by_sig(id.as_ref()).unwrap());
        assert!(!storage.contains_sig(id.as_ref()).unwrap());
        assert!(!storage.remove_by_sig(id.as_ref()).unwrap());
        assert!(storage.contains_sig(&legacy.sig).unwrap());
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
    // ported from the retired buffer test `an_envelope_stored_under_another_identity_fails_closed`
    // (module `rejected_envelope_tests`). The pool reader decodes each row under its key, as the
    // retired buffer reader did, so a row stored under another identity fails closed.
    #[tokio::test]
    async fn a_pool_envelope_stored_under_another_identity_fails_closed() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("the deploy pool opens");
        let stored = StoredDeployEnvelope::new(&body_envelope()).expect("the envelope encodes");
        storage
            .envelope_table()
            .expect("the deploy storage has an envelope table")
            .put(vec![(vec![7; 32], stored)])
            .expect("the row is written");
        assert!(storage.read_all_envelopes(envelope_limits()).is_err());
    }

    fn rejection(deploy_id: DeployIdV6, reason: &str) -> EnvelopeRejection {
        EnvelopeRejection {
            deploy_id,
            pre_state_root: Some(vec![9; 32]),
            block_number: 7,
            reason: reason.to_string(),
        }
    }

    #[tokio::test]
    async fn quarantine_removes_envelope_records_status_and_readmission_clears_it() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("in-memory deploy storage opens");
        let envelope = body_envelope();
        let DeployLookupId::V6(id) = envelope.identity() else {
            panic!("expected v6 identity")
        };
        let id = *id;
        assert!(storage
            .add_envelope_if_absent(&envelope)
            .expect("envelope insert succeeds"));
        assert!(storage
            .quarantine_envelope(rejection(id, "no feasible signed assignment"))
            .expect("quarantine succeeds"));
        assert!(!storage
            .contains_envelope_id(&id)
            .expect("envelope lookup succeeds"));
        assert_eq!(
            storage.envelope_rejection(&id),
            Some(rejection(id, "no feasible signed assignment"))
        );
        assert!(!storage
            .quarantine_envelope(rejection(id, "second decision"))
            .expect("repeated quarantine succeeds"));
        assert_eq!(
            storage
                .envelope_rejection(&id)
                .map(|recorded| recorded.reason),
            Some("second decision".to_string())
        );
        assert_eq!(storage.envelope_rejections.len(), 1);
        assert!(storage
            .add_envelope_if_absent(&envelope)
            .expect("readmission succeeds"));
        assert_eq!(storage.envelope_rejection(&id), None);
        assert_eq!(storage.envelope_rejections.len(), 0);
    }

    fn deploy_id_at(index: u64) -> DeployIdV6 {
        let mut bytes = [0u8; DeployIdV6::LENGTH];
        bytes[..8].copy_from_slice(&index.to_be_bytes());
        DeployIdV6::try_from(bytes.as_slice()).expect("32-byte deploy id")
    }

    #[test]
    fn envelope_rejection_log_is_bounded_fifo_with_bounded_reasons() {
        let log = EnvelopeRejectionLog::default();
        let total = MAX_ENVELOPE_REJECTIONS as u64 + 10;
        for index in 0..total {
            log.record(rejection(deploy_id_at(index), "x"));
        }
        assert_eq!(log.len(), MAX_ENVELOPE_REJECTIONS);
        assert_eq!(log.get(&deploy_id_at(9)), None);
        assert!(log.get(&deploy_id_at(10)).is_some());
        assert!(log.get(&deploy_id_at(total - 1)).is_some());

        let long = "é".repeat(MAX_ENVELOPE_REJECTION_REASON_BYTES);
        log.record(rejection(deploy_id_at(u64::MAX), &long));
        let recorded = log
            .get(&deploy_id_at(u64::MAX))
            .expect("long reason recorded")
            .reason;
        assert!(recorded.len() <= MAX_ENVELOPE_REJECTION_REASON_BYTES);
        assert!(long.starts_with(&recorded));
        assert_eq!(log.len(), MAX_ENVELOPE_REJECTIONS);
    }

    #[derive(Clone, Debug)]
    enum LogOperation {
        Record(u64, String),
        Clear(u64),
        // Added by the ca-canary merge of 2026-11-25 (A4 G10).
        SetBounds(usize, usize),
    }

    fn log_operation() -> impl proptest::strategy::Strategy<Value = LogOperation> {
        use proptest::prelude::*;
        prop_oneof![
            3 => (0u64..6, "[a-zé]{0,600}")
                .prop_map(|(id, reason)| LogOperation::Record(id, reason)),
            1 => (0u64..6).prop_map(LogOperation::Clear),
            1 => (0usize..5, prop_oneof![Just(MAX_ENVELOPE_REJECTION_REASON_BYTES), 0usize..64])
                .prop_map(|(capacity, reason_bytes)| LogOperation::SetBounds(capacity, reason_bytes)),
        ]
    }

    // Changed by the ca-canary merge of 2026-11-25 (A4 G10): the bound is a
    // parameter, because `set_bounds` sets it.
    // fn bounded_reason(reason: &str) -> String {
    //     let mut end = reason.len().min(MAX_ENVELOPE_REJECTION_REASON_BYTES);
    //     while !reason.is_char_boundary(end) {
    //         end -= 1;
    //     }
    //     reason[..end].to_string()
    // }
    fn bounded_reason(reason: &str, reason_bytes: usize) -> String {
        let mut end = reason.len().min(reason_bytes);
        while !reason.is_char_boundary(end) {
            end -= 1;
        }
        reason[..end].to_string()
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

        /// Extracted from `OfferedCandidateQuarantine.tla`: `LogBounded`,
        /// `LogDistinct`, `PendingNotLogged` (clear on readmission), and
        /// `QuarantineAppendsAndEvictsOldest`, checked against a reference
        /// bounded FIFO. The ca-canary merge of 2026-11-25 adds
        /// `set_bounds`: a smaller capacity evicts the oldest entries, a
        /// capacity of zero turns the log off, and later reasons take the
        /// new byte bound.
        #[test]
        fn envelope_rejection_log_matches_bounded_fifo_reference(
            initial_capacity in 1usize..5,
            operations in proptest::collection::vec(log_operation(), 0..48),
        ) {
            let log = EnvelopeRejectionLog::with_capacity(initial_capacity);
            let mut capacity = initial_capacity;
            let mut reason_bytes = MAX_ENVELOPE_REJECTION_REASON_BYTES;
            let mut reference: Vec<(DeployIdV6, String)> = Vec::with_capacity(initial_capacity + 1);
            for operation in operations {
                match operation {
                    LogOperation::Record(index, reason) => {
                        let deploy_id = deploy_id_at(index);
                        log.record(rejection(deploy_id, &reason));
                        let reason = bounded_reason(&reason, reason_bytes);
                        match (capacity, reference.iter_mut().find(|(id, _)| *id == deploy_id)) {
                            (0, _) => {}
                            (_, Some(entry)) => entry.1 = reason,
                            (_, None) => {
                                reference.push((deploy_id, reason));
                                if reference.len() > capacity {
                                    reference.remove(0);
                                }
                            }
                        }
                    }
                    LogOperation::Clear(index) => {
                        let deploy_id = deploy_id_at(index);
                        log.clear(&deploy_id);
                        reference.retain(|(id, _)| *id != deploy_id);
                        proptest::prop_assert_eq!(log.get(&deploy_id), None);
                    }
                    LogOperation::SetBounds(new_capacity, new_reason_bytes) => {
                        log.set_bounds(new_capacity, new_reason_bytes);
                        capacity = new_capacity;
                        reason_bytes = new_reason_bytes;
                        let excess = reference.len().saturating_sub(capacity);
                        reference.drain(..excess);
                    }
                }
                let ordered = log.ordered_ids();
                proptest::prop_assert!(ordered.len() <= capacity);
                proptest::prop_assert_eq!(ordered.len(), log.len());
                let distinct: HashSet<DeployIdV6> = ordered.iter().copied().collect();
                proptest::prop_assert_eq!(distinct.len(), ordered.len());
                proptest::prop_assert_eq!(
                    ordered,
                    reference.iter().map(|(id, _)| *id).collect::<Vec<_>>()
                );
                for (deploy_id, reason) in &reference {
                    let recorded = log.get(deploy_id).expect("reference entry is recorded");
                    proptest::prop_assert!(recorded.reason.len() <= MAX_ENVELOPE_REJECTION_REASON_BYTES);
                    proptest::prop_assert_eq!(&recorded.reason, reason);
                }
            }
        }
    }

    // Added by the dev merge of 2026-11-18 (DR-138): dev's seed fixtures.
    /// A distinct deploy with `deploy(time_stamp)`'s name seed.
    fn seed_twin(time_stamp: i64) -> Signed<DeployData> {
        let mut twin = deploy(time_stamp);
        twin.data.phlo_limit += 1;
        Signed::create(
            twin.data,
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[1; 32]),
        )
        .unwrap()
    }

    fn seed(deploy: &Signed<DeployData>) -> ByteString {
        models::rust::deploy_seed::deploy_name_seed(deploy)
    }

    // Changed by the ca-canary merge of 2026-11-25 (A4 G10): ca-canary's
    // `record_rejection_removes_the_offer_records_why_and_resubmission_clears_it`
    // is `quarantine_removes_envelope_records_status_and_readmission_clears_it`
    // once it is keyed by the v6.1 deploy id. Restore ca-canary's test with
    // `git show 3c5d4fe4c:block-storage/src/rust/deploy/key_value_deploy_storage.rs`.

    #[tokio::test]
    async fn the_rejection_log_takes_configured_bounds() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("in-memory deploy storage opens");
        storage.set_rejection_log_bounds(2, 4);
        for index in 1..=3 {
            storage
                .quarantine_envelope(EnvelopeRejection {
                    deploy_id: deploy_id_at(index),
                    pre_state_root: None,
                    block_number: index as i64,
                    reason: "too long a reason".to_string(),
                })
                .expect("quarantine succeeds");
        }
        assert!(storage.envelope_rejection(&deploy_id_at(1)).is_none());
        assert_eq!(
            storage
                .envelope_rejection(&deploy_id_at(3))
                .expect("the newest rejection is recorded")
                .reason,
            "too "
        );
    }

    #[test]
    fn shrinking_the_bounds_evicts_the_oldest_and_zero_turns_the_log_off() {
        let log = EnvelopeRejectionLog::default();
        for index in 0..10 {
            log.record(rejection(deploy_id_at(index), "x"));
        }
        log.set_bounds(4, 8);
        assert_eq!(log.len(), 4);
        assert!(log.get(&deploy_id_at(5)).is_none());
        assert!(log.get(&deploy_id_at(6)).is_some());
        log.set_bounds(0, 8);
        assert_eq!(log.len(), 0);
        log.record(rejection(deploy_id_at(11), "x"));
        assert_eq!(log.len(), 0);
    }

    #[tokio::test]
    async fn storage_round_trips_add_contains_read_and_remove() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        assert!(!storage.non_empty().unwrap());

        let (d1, d2) = (deploy(1), deploy(2));
        storage.add(vec![d1.clone(), d2.clone()]).unwrap();

        assert!(storage.non_empty().unwrap());
        assert!(storage.contains_sig(&d1.sig).unwrap());
        assert!(!storage.contains_sig(&[0u8; 64]).unwrap());
        assert_eq!(
            storage.read_all().unwrap(),
            HashSet::from([d1.clone(), d2.clone()])
        );
        assert_eq!(
            storage.seed_holder(&seed(&d1)).unwrap(),
            Some(d1.sig.to_vec())
        );
        assert_eq!(
            storage.seed_holder(&seed(&d2)).unwrap(),
            Some(d2.sig.to_vec())
        );

        assert!(storage.any(|d| Ok(d.data.time_stamp == 2)).unwrap());
        assert!(!storage.any(|d| Ok(d.data.time_stamp == 99)).unwrap());

        storage.remove(vec![d2.clone()]).unwrap();
        assert_eq!(storage.read_all().unwrap(), HashSet::from([d1.clone()]));
        assert_eq!(storage.seed_holder(&seed(&d2)).unwrap(), None);

        assert!(storage.remove_by_sig(&d1.sig).unwrap());
        assert!(!storage.remove_by_sig(&d1.sig).unwrap());
        assert!(!storage.non_empty().unwrap());
        assert_eq!(storage.seed_holder(&seed(&d1)).unwrap(), None);
    }

    async fn buffer() -> KeyValueRejectedDeployBuffer {
        let mut kvm = InMemoryStoreManager::new();
        KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap()
    }

    #[tokio::test]
    async fn add_read_all_and_non_empty() {
        let buffer = buffer().await;
        assert!(!buffer.non_empty().unwrap());

        let (d1, d2) = (deploy(1), deploy(2));
        buffer.add(vec![d1.clone(), d2.clone()]).unwrap();

        assert!(buffer.non_empty().unwrap());
        assert_eq!(buffer.read_all().unwrap(), HashSet::from([d1, d2]));
    }

    #[tokio::test]
    async fn remove_deletes_listed_deploys() {
        let buffer = buffer().await;
        let (d1, d2) = (deploy(1), deploy(2));
        buffer.add(vec![d1.clone(), d2.clone()]).unwrap();

        buffer.remove(vec![d2]).unwrap();
        assert_eq!(buffer.read_all().unwrap(), HashSet::from([d1]));
    }

    #[tokio::test]
    async fn remove_by_sig_reports_presence() {
        let buffer = buffer().await;
        let d1 = deploy(1);
        buffer.add(vec![d1.clone()]).unwrap();

        assert!(buffer.remove_by_sig(&d1.sig).unwrap());
        assert!(!buffer.remove_by_sig(&d1.sig).unwrap());
        assert!(!buffer.contains_sig(&d1.sig).unwrap());
        assert!(!buffer.non_empty().unwrap());
    }

    #[test]
    fn concurrent_signature_removals_report_one_actual_delete() {
        let storage = KeyValueDeployStorage::from_stores(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap();
        let valid = deploy(1);
        storage.add(vec![valid.clone()]).unwrap();
        let barrier = Arc::new(Barrier::new(16));
        let handles: Vec<_> = (0..16)
            .map(|_| {
                let storage = storage.clone();
                let sig = valid.sig.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    storage.remove_by_sig(&sig).unwrap()
                })
            })
            .collect();
        assert_eq!(
            handles
                .into_iter()
                .map(|handle| usize::from(handle.join().unwrap()))
                .sum::<usize>(),
            1
        );
        assert!(!storage.contains_sig(&valid.sig).unwrap());
    }

    #[tokio::test]
    async fn read_all_reports_the_size_of_each_store() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let buffer = KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap();
        storage.add(vec![deploy(1), deploy(2)]).unwrap();
        buffer.add(vec![deploy(3)]).unwrap();

        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        metrics::with_local_recorder(&recorder, || {
            storage.read_all().unwrap();
            buffer.read_all().unwrap();
        });

        let sizes: HashMap<String, f64> = snapshotter
            .snapshot()
            .into_vec()
            .into_iter()
            .filter(|(key, ..)| key.key().name() == DEPLOY_STORE_SIZE_METRIC)
            .filter_map(|(key, _, _, value)| match value {
                DebugValue::Gauge(size) => key
                    .key()
                    .labels()
                    .find(|label| label.key() == "store")
                    .map(|label| (label.value().to_string(), size.into_inner())),
                _ => None,
            })
            .collect();
        assert_eq!(
            sizes,
            HashMap::from([
                ("deploy_storage".to_string(), 2.0),
                ("rejected_deploy_buffer".to_string(), 1.0),
            ])
        );
    }

    #[tokio::test]
    async fn writes_publish_the_totals_of_every_stored_record_after_a_reopen() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let buffer = KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap();
        storage.add(vec![deploy(1), deploy(2)]).unwrap();
        buffer.add(vec![deploy(3)]).unwrap();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let buffer = KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap();
        let bytes =
            |store: &KeyValueDeployStorage, ts| store.prepare(&deploy(ts)).unwrap().value.len();
        let buffer_bytes = buffer.prepare(&deploy(3)).unwrap().value.len()
            + buffer.prepare(&deploy(4)).unwrap().value.len();

        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        metrics::with_local_recorder(&recorder, || {
            storage.add(vec![deploy(5)]).unwrap();
            buffer.add(vec![deploy(4)]).unwrap();
        });

        let gauges: HashMap<(String, String), f64> = snapshotter
            .snapshot()
            .into_vec()
            .into_iter()
            .filter_map(|(key, _, _, value)| match value {
                DebugValue::Gauge(value) => key
                    .key()
                    .labels()
                    .find(|label| label.key() == "store")
                    .map(|label| {
                        (
                            (key.key().name().to_string(), label.value().to_string()),
                            value.into_inner(),
                        )
                    }),
                _ => None,
            })
            .collect();
        let gauge = |name: &str, store: &str| gauges[&(name.to_string(), store.to_string())];
        assert_eq!(gauge(DEPLOY_STORE_SIZE_METRIC, "deploy_storage"), 3.0);
        assert_eq!(
            gauge(DEPLOY_STORE_BYTES_METRIC, "deploy_storage"),
            (bytes(&storage, 1) + bytes(&storage, 2) + bytes(&storage, 5)) as f64
        );
        assert_eq!(
            gauge(DEPLOY_STORE_SIZE_METRIC, "rejected_deploy_buffer"),
            2.0
        );
        assert_eq!(
            gauge(DEPLOY_STORE_BYTES_METRIC, "rejected_deploy_buffer"),
            buffer_bytes as f64
        );
    }

    #[tokio::test]
    async fn read_all_counts_each_decoded_deploy_of_each_store() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let buffer = KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap();
        storage.add(vec![deploy(1), deploy(2)]).unwrap();
        buffer.add(vec![deploy(3)]).unwrap();

        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        metrics::with_local_recorder(&recorder, || {
            storage.read_all().unwrap();
            storage.read_all().unwrap();
            buffer.read_all().unwrap();
        });

        let decoded: HashMap<String, u64> = snapshotter
            .snapshot()
            .into_vec()
            .into_iter()
            .filter(|(key, ..)| key.key().name() == DEPLOY_STORE_READ_ALL_DECODED_METRIC)
            .filter_map(|(key, _, _, value)| match value {
                DebugValue::Counter(count) => key
                    .key()
                    .labels()
                    .find(|label| label.key() == "store")
                    .map(|label| (label.value().to_string(), count)),
                _ => None,
            })
            .collect();
        assert_eq!(
            decoded,
            HashMap::from([
                ("deploy_storage".to_string(), 4),
                ("rejected_deploy_buffer".to_string(), 1),
            ])
        );
    }

    #[tokio::test]
    async fn add_if_absent_reports_the_duplicate() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let d1 = deploy(1);
        assert!(storage.add_if_absent(d1.clone()).unwrap());
        assert!(!storage.add_if_absent(d1).unwrap());
        assert_eq!(storage.read_all().unwrap().len(), 1);
    }

    #[test]
    fn prepared_deploy_keeps_the_verified_bytes_when_the_source_changes() {
        let storage = KeyValueDeployStorage::from_stores(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap();
        let mut source = deploy(1);
        let expected = source.clone();
        let prepared = storage.prepare(&source).unwrap();
        assert!(!storage.non_empty().unwrap());

        source.data.phlo_limit += 1;
        assert!(storage.prepare(&source).is_err());
        assert!(storage.add_prepared_if_absent(prepared).unwrap());
        assert_eq!(storage.read_all().unwrap(), HashSet::from([expected]));
    }

    #[test]
    fn checked_insertion_rejects_an_outdated_absence_snapshot_and_a_seed_twin() {
        let live: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let quarantine: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let seeds: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let storage = KeyValueDeployStorage::from_stores(
            live.clone(),
            quarantine.clone(),
            Arc::new(InMemoryKeyValueStore::new()),
            seeds.clone(),
        )
        .unwrap();
        let candidate = deploy(1);
        let absent = storage.inspect_sig(&candidate.sig).unwrap();
        assert!(!absent.is_present());
        storage.add(vec![candidate.clone()]).unwrap();
        assert_eq!(
            storage
                .add_prepared_if_unchanged(
                    &storage.prepare(&candidate).unwrap(),
                    &absent,
                    DeployPoolLimits::default()
                )
                .unwrap(),
            PreparedInsertResult::Changed
        );
        let present = storage.inspect_sig(&candidate.sig).unwrap();
        assert!(present.is_present());
        assert_eq!(
            storage
                .add_prepared_if_unchanged(
                    &storage.prepare(&candidate).unwrap(),
                    &present,
                    DeployPoolLimits::default()
                )
                .unwrap(),
            PreparedInsertResult::AlreadyPresent
        );

        let twin = seed_twin(1);
        assert_ne!(twin.sig, candidate.sig);
        let twin_absent = storage.inspect_sig(&twin.sig).unwrap();
        assert_eq!(
            storage
                .add_prepared_if_unchanged(
                    &storage.prepare(&twin).unwrap(),
                    &twin_absent,
                    DeployPoolLimits::default()
                )
                .unwrap(),
            PreparedInsertResult::SeedHeld(candidate.sig.to_vec())
        );
        assert!(!storage.contains_sig(&twin.sig).unwrap());

        storage.remove(vec![candidate.clone()]).unwrap();
        assert_eq!(
            storage
                .add_prepared_if_unchanged(
                    &storage.prepare(&twin).unwrap(),
                    &twin_absent,
                    DeployPoolLimits::default()
                )
                .unwrap(),
            PreparedInsertResult::Inserted
        );

        let unrecorded = deploy(2);
        seeds
            .put_one(
                KeyValueDeployStorage::tagged(
                    KeyValueDeployStorage::SEED_HOLDER,
                    &seed(&unrecorded),
                ),
                unrecorded.sig.to_vec(),
            )
            .unwrap();
        seeds
            .put_one(
                KeyValueDeployStorage::tagged(KeyValueDeployStorage::SIG_SEED, &unrecorded.sig),
                seed(&unrecorded),
            )
            .unwrap();
        let reopened = KeyValueDeployStorage::from_stores(
            live,
            quarantine,
            Arc::new(InMemoryKeyValueStore::new()),
            seeds.clone(),
        )
        .unwrap();
        assert_eq!(reopened.seed_holder(&seed(&unrecorded)).unwrap(), None);
        assert_eq!(
            seeds
                .get_one(&KeyValueDeployStorage::tagged(
                    KeyValueDeployStorage::SIG_SEED,
                    &unrecorded.sig
                ))
                .unwrap(),
            None
        );
        assert_eq!(
            reopened.seed_holder(&seed(&twin)).unwrap(),
            Some(twin.sig.to_vec())
        );
    }

    #[test]
    fn checked_insertion_requires_a_fresh_snapshot_after_quarantining() {
        let live: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let quarantine: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let storage = KeyValueDeployStorage::from_stores(
            live.clone(),
            quarantine.clone(),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap();
        let candidate = deploy(1);
        let key = storage.store.encode_key(&candidate.sig.to_vec()).unwrap();
        live.put_one(key.clone(), vec![0xff]).unwrap();
        let damaged = storage.inspect_sig(&candidate.sig).unwrap();
        assert!(!damaged.is_present());
        assert_eq!(
            storage
                .add_prepared_if_unchanged(
                    &storage.prepare(&candidate).unwrap(),
                    &damaged,
                    DeployPoolLimits::default()
                )
                .unwrap(),
            PreparedInsertResult::Changed
        );
        let absent = storage.inspect_sig(&candidate.sig).unwrap();
        assert_eq!(
            storage
                .add_prepared_if_unchanged(
                    &storage.prepare(&candidate).unwrap(),
                    &absent,
                    DeployPoolLimits::default()
                )
                .unwrap(),
            PreparedInsertResult::Inserted
        );
        assert_eq!(quarantine.get_one(&key).unwrap(), Some(vec![0xff]));
        assert_eq!(storage.read_all().unwrap(), HashSet::from([candidate]));
    }

    #[test]
    fn checked_insertion_does_not_decode_an_already_inspected_duplicate() {
        let mut storage = KeyValueDeployStorage::from_stores(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap();
        let candidate = deploy(1);
        storage.add(vec![candidate.clone()]).unwrap();
        let present = storage.inspect_sig(&candidate.sig).unwrap();
        let prepared = storage.prepare(&candidate).unwrap();
        storage.store = KeyValueTypedStoreImpl::with_value_codec(
            storage.store.raw_store().clone(),
            super::super::deploy_codec::encode,
            |_| panic!("A checked insertion must not decode or verify a record"),
        );
        assert_eq!(
            storage
                .add_prepared_if_unchanged(&prepared, &present, DeployPoolLimits::default())
                .unwrap(),
            PreparedInsertResult::AlreadyPresent
        );
    }

    #[test]
    fn prepared_deploy_is_encoded_once_and_inserted_once_across_handles() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static ENCODED: AtomicUsize = AtomicUsize::new(0);
        fn encode(deploy: &Signed<DeployData>) -> Result<BitVector, KvStoreError> {
            ENCODED.fetch_add(1, Ordering::SeqCst);
            super::super::deploy_codec::encode(deploy)
        }

        let mut storage = KeyValueDeployStorage::from_stores(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap();
        storage.store = KeyValueTypedStoreImpl::with_value_codec(
            storage.store.raw_store().clone(),
            encode,
            super::super::deploy_codec::decode,
        );
        let source = deploy(1);
        let prepared = (0..8)
            .map(|_| storage.prepare(&source).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ENCODED.load(Ordering::SeqCst), 8);
        assert!(!storage.non_empty().unwrap());
        let barrier = Arc::new(Barrier::new(8));
        let handles = prepared
            .into_iter()
            .map(|prepared| {
                let storage = storage.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    storage.add_prepared_if_absent(prepared).unwrap()
                })
            })
            .collect::<Vec<_>>();
        let inserted = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|inserted| *inserted)
            .count();
        assert_eq!(inserted, 1);
        assert_eq!(ENCODED.load(Ordering::SeqCst), 8);
        assert_eq!(storage.read_all().unwrap(), HashSet::from([source]));
    }

    #[tokio::test]
    async fn the_two_stores_open_separate_lmdb_stores() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        let buffer = KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap();
        storage.add(vec![deploy(1)]).unwrap();
        assert!(storage.non_empty().unwrap());
        assert!(!buffer.non_empty().unwrap());
    }

    #[test]
    fn add_if_absent_is_atomic_across_storage_handles() {
        let store: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let storage = KeyValueDeployStorage::from_stores(
            store,
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap();
        let deploy = Signed::create(
            DeployData {
                term: "Nil".to_string(),
                time_stamp: 1,
                phlo_price: (1).into(),
                phlo_limit: 100_000,
                valid_after_block_number: 0,
                shard_id: "root".to_string(),
                expiration_timestamp: None,
                parameters: Vec::new(),
            },
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[1; 32]),
        )
        .unwrap();
        let barrier = Arc::new(Barrier::new(32));

        let handles = (0..32)
            .map(|_| {
                let storage = storage.clone();
                let deploy = deploy.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    storage.add_if_absent(deploy).unwrap()
                })
            })
            .collect::<Vec<_>>();

        let inserted = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|inserted| *inserted)
            .count();

        assert_eq!(inserted, 1);
        assert_eq!(storage.read_all().unwrap().len(), 1);
    }

    fn in_memory_storage() -> KeyValueDeployStorage {
        KeyValueDeployStorage::from_stores(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
        .unwrap()
    }

    fn admit(
        storage: &KeyValueDeployStorage,
        candidate: &Signed<DeployData>,
        limits: DeployPoolLimits,
    ) -> PreparedInsertResult {
        let snapshot = storage.inspect_sig(&candidate.sig).unwrap();
        storage
            .add_prepared_if_unchanged(&storage.prepare(candidate).unwrap(), &snapshot, limits)
            .unwrap()
    }

    fn totals(storage: &KeyValueDeployStorage) -> (usize, u64) {
        let sizes = storage.sizes().unwrap();
        (sizes.records(), sizes.bytes())
    }

    fn record_bytes(storage: &KeyValueDeployStorage, candidate: &Signed<DeployData>) -> u64 {
        storage.prepare(candidate).unwrap().value.len() as u64
    }

    #[test]
    fn totals_follow_inserts_overwrites_and_deletions() {
        let storage = in_memory_storage();
        let (d1, d2) = (deploy(1), deploy(2));
        let (b1, b2) = (record_bytes(&storage, &d1), record_bytes(&storage, &d2));
        storage.add(vec![d1.clone(), d2.clone()]).unwrap();
        assert_eq!(totals(&storage), (2, b1 + b2));
        storage.add(vec![d1.clone()]).unwrap();
        assert_eq!(totals(&storage), (2, b1 + b2));
        assert!(storage.remove_by_sig(&d1.sig).unwrap());
        assert!(!storage.remove_by_sig(&d1.sig).unwrap());
        assert_eq!(totals(&storage), (1, b2));
        storage.remove(vec![d2]).unwrap();
        assert_eq!(totals(&storage), (0, 0));
    }

    #[test]
    fn the_record_limit_refuses_the_next_deploy_and_a_duplicate_comes_first() {
        let storage = in_memory_storage();
        let limits = DeployPoolLimits {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        assert_eq!(
            admit(&storage, &deploy(1), limits),
            PreparedInsertResult::Inserted
        );
        assert_eq!(
            admit(&storage, &deploy(2), limits),
            PreparedInsertResult::Inserted
        );
        assert_eq!(
            admit(&storage, &deploy(3), limits),
            PreparedInsertResult::Refused(PoolRefusal::Full {
                resource: "records",
                required: 3,
                limit: 2,
            })
        );
        assert_eq!(
            admit(&storage, &deploy(1), limits),
            PreparedInsertResult::AlreadyPresent
        );
        assert!(!storage.contains_sig(&deploy(3).sig).unwrap());
        assert!(storage.remove_by_sig(&deploy(1).sig).unwrap());
        assert_eq!(
            admit(&storage, &deploy(3), limits),
            PreparedInsertResult::Inserted
        );
    }

    #[test]
    fn the_byte_limit_refuses_the_total_and_an_oversized_record_even_when_empty() {
        let storage = in_memory_storage();
        let one = record_bytes(&storage, &deploy(1));
        let limits = DeployPoolLimits {
            max_records: 128,
            max_bytes: one,
        };
        assert_eq!(
            admit(&storage, &deploy(1), DeployPoolLimits {
                max_bytes: one - 1,
                ..limits
            }),
            PreparedInsertResult::Refused(PoolRefusal::TooLarge {
                record_bytes: one,
                limit: one - 1,
            })
        );
        assert_eq!(
            admit(&storage, &deploy(1), limits),
            PreparedInsertResult::Inserted
        );
        assert!(matches!(
            admit(&storage, &deploy(2), limits),
            PreparedInsertResult::Refused(PoolRefusal::Full {
                resource: "bytes",
                ..
            })
        ));
    }

    #[test]
    fn concurrent_submissions_admit_exactly_one_into_the_last_slot() {
        let storage = in_memory_storage();
        let limits = DeployPoolLimits {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let barrier = Arc::new(Barrier::new(16));
        let handles = (0..16)
            .map(|index| {
                let storage = storage.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let candidate = deploy(100 + index);
                    barrier.wait();
                    admit(&storage, &candidate, limits)
                })
            })
            .collect::<Vec<_>>();
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == PreparedInsertResult::Inserted)
                .count(),
            1
        );
        assert!(results.iter().all(|result| matches!(
            result,
            PreparedInsertResult::Inserted | PreparedInsertResult::Refused(_)
        )));
        assert_eq!(totals(&storage).0, 1);
    }

    #[tokio::test]
    async fn a_reopened_store_counts_every_stored_record_and_refuses_above_a_lowered_limit() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        storage.add(vec![deploy(1), deploy(2), deploy(3)]).unwrap();
        let expected = totals(&storage);
        let reopened = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
        assert_eq!(totals(&reopened), expected);
        let lowered = DeployPoolLimits {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        assert!(matches!(
            admit(&reopened, &deploy(4), lowered),
            PreparedInsertResult::Refused(PoolRefusal::Full {
                resource: "records",
                ..
            })
        ));
        assert_eq!(reopened.read_all().unwrap().len(), 3);
    }

    #[test]
    fn a_quarantined_record_releases_its_charge() {
        let live: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let seeds: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let storage = KeyValueDeployStorage::from_stores(
            live.clone(),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            seeds.clone(),
        )
        .unwrap();
        storage.add(vec![deploy(1)]).unwrap();
        let damaged = deploy(2);
        let key = storage.store.encode_key(&damaged.sig.to_vec()).unwrap();
        let reopened = KeyValueDeployStorage::from_stores(
            live.clone(),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            seeds.clone(),
        )
        .unwrap();
        live.put_one(key, vec![0xff]).unwrap();
        let counted = KeyValueDeployStorage::from_stores(
            live,
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
            seeds,
        )
        .unwrap();
        assert_eq!(totals(&counted).0, 2);
        assert_eq!(counted.read_all().unwrap(), HashSet::from([deploy(1)]));
        assert_eq!(totals(&counted), totals(&reopened));
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): dev's pool-limit
    // tests for the offered-envelope pool, and the totals invariant.
    pub(crate) fn envelope_at(time_stamp: i64) -> DeployEnvelope {
        let body = CostDeployData {
            parameters: Vec::new(),
            term: "Nil".to_string(),
            language: "rholang".to_string(),
            time_stamp,
            valid_after_block_number: 0,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
        };
        let signed = Cosigned::create_single_envelope(
            body,
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[2; 32]),
        )
        .expect("the fixture body signs");
        DeployEnvelope::from_body_envelope(signed).expect("the fixture body forms an envelope")
    }

    fn envelope_id(envelope: &DeployEnvelope) -> DeployIdV6 {
        match envelope.identity() {
            DeployLookupId::V6(deploy_id) => *deploy_id,
            DeployLookupId::Legacy(_) => panic!("the fixture envelope has a protocol-6 identity"),
        }
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): only the
    // deploy storage admits envelopes. It was:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '2092,2093p'
    fn admit_envelope(
        storage: &KeyValueDeployStorage,
        envelope: &DeployEnvelope,
        limits: DeployPoolLimits,
    ) -> EnvelopeInsertResult {
        let prepared = storage
            .prepare_envelope(envelope)
            .expect("the envelope encodes");
        storage
            .add_envelope_within(&prepared, limits)
            .expect("the checked insert runs")
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): only the
    // deploy storage encodes envelopes. It was:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '2105,2108p'
    fn envelope_bytes(storage: &KeyValueDeployStorage, envelope: &DeployEnvelope) -> u64 {
        storage
            .prepare_envelope(envelope)
            .expect("the envelope encodes")
            .value
            .len() as u64
    }

    fn pool_totals<N: DeployStoreName>(storage: &KeyValueDeployStore<N>) -> (usize, u64) {
        let sizes = storage.sizes().expect("the pool totals load");
        (sizes.records(), sizes.bytes())
    }

    fn store_gauges(
        snapshotter: &metrics_util::debugging::Snapshotter,
    ) -> HashMap<(String, String), f64> {
        snapshotter
            .snapshot()
            .into_vec()
            .into_iter()
            .filter_map(|(key, _, _, value)| match value {
                DebugValue::Gauge(value) => key
                    .key()
                    .labels()
                    .find(|label| label.key() == "store")
                    .map(|label| {
                        (
                            (key.key().name().to_string(), label.value().to_string()),
                            value.into_inner(),
                        )
                    }),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_record_limit_refuses_the_next_envelope_and_a_duplicate_comes_first() {
        let storage = in_memory_storage();
        let limits = DeployPoolLimits {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        let (first, second, third) = (envelope_at(1), envelope_at(2), envelope_at(3));
        assert_eq!(
            admit_envelope(&storage, &first, limits),
            EnvelopeInsertResult::Inserted
        );
        assert_eq!(
            admit_envelope(&storage, &second, limits),
            EnvelopeInsertResult::Inserted
        );
        let full = PoolRefusal::Full {
            resource: "records",
            required: 3,
            limit: 2,
        };
        let prepared = storage
            .prepare_envelope(&third)
            .expect("the envelope encodes");
        assert_eq!(
            storage
                .envelope_refusal(&prepared, limits)
                .expect("the pool check runs"),
            Some(full)
        );
        assert_eq!(
            admit_envelope(&storage, &third, limits),
            EnvelopeInsertResult::Refused(full)
        );
        assert_eq!(
            admit_envelope(&storage, &first, limits),
            EnvelopeInsertResult::AlreadyPresent
        );
        assert!(!storage
            .contains_envelope_id(&envelope_id(&third))
            .expect("the envelope lookup runs"));
        assert!(storage
            .remove_envelope_by_id(&envelope_id(&first))
            .expect("the removal runs"));
        assert_eq!(
            admit_envelope(&storage, &third, limits),
            EnvelopeInsertResult::Inserted
        );
    }

    #[test]
    fn the_byte_limit_refuses_the_total_and_an_oversized_envelope_even_when_empty() {
        let storage = in_memory_storage();
        let first = envelope_at(1);
        let one = envelope_bytes(&storage, &first);
        let limits = DeployPoolLimits {
            max_records: 128,
            max_bytes: one,
        };
        assert_eq!(
            admit_envelope(&storage, &first, DeployPoolLimits {
                max_bytes: one - 1,
                ..limits
            }),
            EnvelopeInsertResult::Refused(PoolRefusal::TooLarge {
                record_bytes: one,
                limit: one - 1,
            })
        );
        assert_eq!(pool_totals(&storage), (0, 0));
        assert_eq!(
            admit_envelope(&storage, &first, limits),
            EnvelopeInsertResult::Inserted
        );
        assert!(matches!(
            admit_envelope(&storage, &envelope_at(2), limits),
            EnvelopeInsertResult::Refused(PoolRefusal::Full {
                resource: "bytes",
                ..
            })
        ));
    }

    #[test]
    fn legacy_records_and_envelopes_share_the_pool_totals() {
        let storage = in_memory_storage();
        let legacy = deploy(1);
        let envelope = envelope_at(1);
        storage
            .add(vec![legacy.clone()])
            .expect("the legacy record is stored");
        assert_eq!(
            admit_envelope(&storage, &envelope, DeployPoolLimits::default()),
            EnvelopeInsertResult::Inserted
        );
        assert_eq!(
            pool_totals(&storage),
            (
                2,
                record_bytes(&storage, &legacy) + envelope_bytes(&storage, &envelope)
            )
        );
        let two = DeployPoolLimits {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        let full = PoolRefusal::Full {
            resource: "records",
            required: 3,
            limit: 2,
        };
        assert_eq!(
            admit_envelope(&storage, &envelope_at(2), two),
            EnvelopeInsertResult::Refused(full)
        );
        assert_eq!(
            admit(&storage, &deploy(2), two),
            PreparedInsertResult::Refused(full)
        );
    }

    #[test]
    fn each_envelope_removal_releases_its_charge_once() {
        let storage = in_memory_storage();
        let envelopes = [envelope_at(1), envelope_at(2), envelope_at(3)];
        let mut bytes = Vec::with_capacity(envelopes.len());
        for envelope in &envelopes {
            assert!(storage
                .add_envelope_if_absent(envelope)
                .expect("the envelope is stored"));
            bytes.push(envelope_bytes(&storage, envelope));
        }
        assert_eq!(pool_totals(&storage), (3, bytes.iter().sum()));
        let first = envelope_id(&envelopes[0]);
        assert!(storage
            .remove_envelope_by_id(&first)
            .expect("the removal runs"));
        assert!(!storage
            .remove_envelope_by_id(&first)
            .expect("the repeated removal runs"));
        assert_eq!(pool_totals(&storage), (2, bytes[1] + bytes[2]));
        let second = envelope_id(&envelopes[1]);
        assert!(storage
            .quarantine_envelope(rejection(second, "no feasible signed assignment"))
            .expect("the quarantine runs"));
        assert!(!storage
            .quarantine_envelope(rejection(second, "second decision"))
            .expect("the repeated quarantine runs"));
        assert_eq!(pool_totals(&storage), (1, bytes[2]));
        let third = envelope_id(&envelopes[2]);
        assert!(storage
            .remove_by_sig(third.as_ref())
            .expect("the removal by identity runs"));
        assert!(!storage
            .remove_by_sig(third.as_ref())
            .expect("the repeated removal by identity runs"));
        assert_eq!(pool_totals(&storage), (0, 0));
    }

    #[test]
    fn concurrent_envelope_submissions_admit_exactly_one_into_the_last_slot() {
        let storage = in_memory_storage();
        let limits = DeployPoolLimits {
            max_records: 1,
            max_bytes: u64::MAX,
        };
        let barrier = Arc::new(Barrier::new(16));
        let handles = (0..16)
            .map(|index| {
                let storage = storage.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let prepared = storage
                        .prepare_envelope(&envelope_at(100 + index))
                        .expect("the envelope encodes");
                    barrier.wait();
                    storage
                        .add_envelope_within(&prepared, limits)
                        .expect("the checked insert runs")
                })
            })
            .collect::<Vec<_>>();
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("the submission thread completes"))
            .collect();
        assert_eq!(
            results
                .iter()
                .filter(|result| **result == EnvelopeInsertResult::Inserted)
                .count(),
            1
        );
        assert!(results.iter().all(|result| matches!(
            result,
            EnvelopeInsertResult::Inserted | EnvelopeInsertResult::Refused(_)
        )));
        assert_eq!(pool_totals(&storage).0, 1);
    }

    #[tokio::test]
    async fn a_reopened_store_counts_every_envelope_and_refuses_above_a_lowered_limit() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("the deploy storage opens");
        storage
            .add(vec![deploy(1)])
            .expect("the legacy record is stored");
        for time_stamp in 1..=2 {
            assert!(storage
                .add_envelope_if_absent(&envelope_at(time_stamp))
                .expect("the envelope is stored"));
        }
        let (records, bytes) = pool_totals(&storage);
        assert_eq!(records, 3);
        let reopened = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("the deploy storage reopens");
        let late = reopened
            .prepare_envelope(&envelope_at(3))
            .expect("the envelope encodes");
        let late_bytes = late.value.len() as u64;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // envelope table of the deploy storage. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '2367,2368p'
        reopened
            .envelope_table()
            .expect("the deploy storage has an envelope table")
            .raw_store()
            .put_one(late.key, late.value)
            .expect("the raw row is written");
        assert_eq!(pool_totals(&reopened), (records + 1, bytes + late_bytes));
        let lowered = DeployPoolLimits {
            max_records: 2,
            max_bytes: u64::MAX,
        };
        assert!(matches!(
            admit_envelope(&reopened, &envelope_at(4), lowered),
            EnvelopeInsertResult::Refused(PoolRefusal::Full {
                resource: "records",
                ..
            })
        ));
        assert_eq!(
            reopened
                .read_all_envelopes(envelope_limits())
                .expect("the pool reads")
                .len(),
            4
        );
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
    // `the_buffer_counts_its_envelopes_without_a_limit`, which checks the pool totals of the
    // envelope table of the rejected-deploy buffer. That table retires with offered recovery, its
    // only writer; the totals of the deploy storage keep their tests
    // (`legacy_records_and_envelopes_share_the_pool_totals` and the pool property test). Restore:
    // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '2393,2441p'

    #[tokio::test]
    async fn a_read_reports_the_pool_totals_once_they_hold_the_envelope_rows() {
        let mut kvm = InMemoryStoreManager::new();
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // property belongs to the store with an envelope table, the deploy storage; the
        // rejected-deploy buffer has none. It was:
        // git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '2445,2469p'
        let storage = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("the deploy storage opens");
        storage
            .add_envelopes(&[envelope_at(1), envelope_at(2)])
            .expect("the envelopes are stored");
        storage
            .add(vec![deploy(3)])
            .expect("the legacy record is stored");

        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let read = metrics::with_local_recorder(&recorder, || {
            storage.read_all().expect("the deploy storage reads")
        });

        assert_eq!(read.len(), 1);
        let gauges = store_gauges(&snapshotter);
        assert_eq!(
            gauges[&(
                DEPLOY_STORE_SIZE_METRIC.to_string(),
                DEPLOY_STORAGE_DB.to_string()
            )],
            3.0
        );
    }

    #[derive(Clone, Debug)]
    enum PoolOperation {
        Admit(usize),
        Store(usize),
        Buffer(Vec<usize>),
        Remove(usize),
        RemoveBySig(usize),
        Quarantine(usize),
        AddLegacy(usize),
        RemoveLegacy(usize),
        Reopen,
    }

    const POOL_ENVELOPES: usize = 6;
    const POOL_LEGACY: usize = 3;

    fn pool_envelopes() -> &'static [DeployEnvelope] {
        static ENVELOPES: std::sync::OnceLock<Vec<DeployEnvelope>> = std::sync::OnceLock::new();
        ENVELOPES.get_or_init(|| {
            (0..POOL_ENVELOPES as i64)
                .map(|index| envelope_at(10 + index))
                .collect()
        })
    }

    fn pool_legacy() -> &'static [Signed<DeployData>] {
        static LEGACY: std::sync::OnceLock<Vec<Signed<DeployData>>> = std::sync::OnceLock::new();
        LEGACY.get_or_init(|| {
            (0..POOL_LEGACY as i64)
                .map(|index| deploy(20 + index))
                .collect()
        })
    }

    fn pool_operation() -> impl proptest::strategy::Strategy<Value = PoolOperation> {
        use proptest::prelude::*;
        prop_oneof![
            4 => (0..POOL_ENVELOPES).prop_map(PoolOperation::Admit),
            1 => (0..POOL_ENVELOPES).prop_map(PoolOperation::Store),
            1 => proptest::collection::vec(0..POOL_ENVELOPES, 0..4).prop_map(PoolOperation::Buffer),
            2 => (0..POOL_ENVELOPES).prop_map(PoolOperation::Remove),
            1 => (0..POOL_ENVELOPES).prop_map(PoolOperation::RemoveBySig),
            1 => (0..POOL_ENVELOPES).prop_map(PoolOperation::Quarantine),
            1 => (0..POOL_LEGACY).prop_map(PoolOperation::AddLegacy),
            1 => (0..POOL_LEGACY).prop_map(PoolOperation::RemoveLegacy),
            1 => Just(PoolOperation::Reopen),
        ]
    }

    struct PoolStores {
        live: Arc<dyn KeyValueStore>,
        quarantine: Arc<dyn KeyValueStore>,
        envelopes: Arc<dyn KeyValueStore>,
        seeds: Arc<dyn KeyValueStore>,
    }

    impl PoolStores {
        fn new() -> Self {
            Self {
                live: Arc::new(InMemoryKeyValueStore::new()),
                quarantine: Arc::new(InMemoryKeyValueStore::new()),
                envelopes: Arc::new(InMemoryKeyValueStore::new()),
                seeds: Arc::new(InMemoryKeyValueStore::new()),
            }
        }

        fn open(&self) -> KeyValueDeployStorage {
            KeyValueDeployStorage::from_stores(
                self.live.clone(),
                self.quarantine.clone(),
                self.envelopes.clone(),
                self.seeds.clone(),
            )
            .expect("the pool opens")
        }

        fn rows(&self) -> [std::collections::BTreeMap<Vec<u8>, Vec<u8>>; 2] {
            [
                self.live.to_map().expect("the legacy table lists its rows"),
                self.envelopes
                    .to_map()
                    .expect("the envelope table lists its rows"),
            ]
        }

        fn row_totals(&self) -> (usize, u64) {
            self.rows()
                .iter()
                .flat_map(|rows| rows.values())
                .fold((0, 0), |(records, bytes), value| {
                    (records + 1, bytes + value.len() as u64)
                })
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(128))]

        /// The pool totals equal the rows of both tables after every
        /// operation. The checked insert matches a reference decision; an
        /// admitted envelope leaves the totals within the limits, and a
        /// refused or duplicate one changes no row.
        #[test]
        fn pool_totals_match_the_stored_rows_and_admission_respects_the_limits(
            max_records in 1usize..6,
            byte_slots in 1u64..7,
            operations in proptest::collection::vec(pool_operation(), 0..40),
        ) {
            let stores = PoolStores::new();
            let mut storage = stores.open();
            let envelopes = pool_envelopes();
            let legacy = pool_legacy();
            let limits = DeployPoolLimits {
                max_records,
                max_bytes: byte_slots * envelope_bytes(&storage, &envelopes[0]),
            };
            for operation in operations {
                match operation {
                    PoolOperation::Admit(index) => {
                        let envelope = &envelopes[index];
                        let len = envelope_bytes(&storage, envelope);
                        let present = storage
                            .contains_envelope_id(&envelope_id(envelope))
                            .expect("the envelope lookup runs");
                        let (records, bytes) = stores.row_totals();
                        let expected = if present {
                            EnvelopeInsertResult::AlreadyPresent
                        } else if len > limits.max_bytes {
                            EnvelopeInsertResult::Refused(PoolRefusal::TooLarge {
                                record_bytes: len,
                                limit: limits.max_bytes,
                            })
                        } else if records >= limits.max_records {
                            EnvelopeInsertResult::Refused(PoolRefusal::Full {
                                resource: "records",
                                required: records as u64 + 1,
                                limit: limits.max_records as u64,
                            })
                        } else if bytes + len > limits.max_bytes {
                            EnvelopeInsertResult::Refused(PoolRefusal::Full {
                                resource: "bytes",
                                required: bytes + len,
                                limit: limits.max_bytes,
                            })
                        } else {
                            EnvelopeInsertResult::Inserted
                        };
                        let before = stores.rows();
                        let result = admit_envelope(&storage, envelope, limits);
                        proptest::prop_assert_eq!(&result, &expected);
                        match result {
                            EnvelopeInsertResult::Inserted => {
                                let (records, bytes) = pool_totals(&storage);
                                proptest::prop_assert!(records <= limits.max_records);
                                proptest::prop_assert!(bytes <= limits.max_bytes);
                            }
                            EnvelopeInsertResult::AlreadyPresent | EnvelopeInsertResult::Refused(_) => {
                                proptest::prop_assert_eq!(stores.rows(), before);
                            }
                        }
                    }
                    PoolOperation::Store(index) => {
                        storage
                            .add_envelope_if_absent(&envelopes[index])
                            .expect("the unchecked insert runs");
                    }
                    PoolOperation::Buffer(indices) => {
                        let batch: Vec<_> =
                            indices.iter().map(|index| envelopes[*index].clone()).collect();
                        storage.add_envelopes(&batch).expect("the batch is stored");
                    }
                    PoolOperation::Remove(index) => {
                        storage
                            .remove_envelope_by_id(&envelope_id(&envelopes[index]))
                            .expect("the removal runs");
                    }
                    PoolOperation::RemoveBySig(index) => {
                        storage
                            .remove_by_sig(envelope_id(&envelopes[index]).as_ref())
                            .expect("the removal by identity runs");
                    }
                    PoolOperation::Quarantine(index) => {
                        storage
                            .quarantine_envelope(rejection(envelope_id(&envelopes[index]), "infeasible"))
                            .expect("the quarantine runs");
                    }
                    PoolOperation::AddLegacy(index) => storage
                        .add(vec![legacy[index].clone()])
                        .expect("the legacy record is stored"),
                    PoolOperation::RemoveLegacy(index) => storage
                        .remove(vec![legacy[index].clone()])
                        .expect("the legacy record is removed"),
                    PoolOperation::Reopen => storage = stores.open(),
                }
                proptest::prop_assert_eq!(pool_totals(&storage), stores.row_totals());
            }
        }
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the module `rejected_envelope_tests` of the envelope table of the rejected-deploy buffer, which
// offered recovery used. The pool tests `envelope_storage_preserves_legacy_rows_and_v6_identity`
// and `the_identity_lookups_name_an_envelope_by_its_deploy_id` check the same store code, and
// `a_pool_envelope_stored_under_another_identity_fails_closed` is the port of the third test.
// Restore:
// git show 14b867d52:block-storage/src/rust/deploy/key_value_deploy_storage.rs | sed -n '2672,2778p'
