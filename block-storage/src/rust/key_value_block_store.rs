// See block-storage/src/main/scala/coop/rchain/blockstorage/KeyValueBlockStore.scala

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use models::casper::{
    ApprovedBlockProto, BlockMessageProto, LyingCommitmentEvidenceProto, RecoveryIntentProto,
    RecoveryStateProto,
};
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, BlockMessage, LyingCommitmentEvidence, RecoveryIntent, RecoveryState,
};

const RECOVERY_STATE_KEY: [u8; 1] = [43];
const RECOVERY_INTENT_PREFIX: [u8; 1] = [44];
const LIE_PREFIX: [u8; 1] = [45];
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};
use shared::rust::store::soak_snapshot::SnapshotError;

use crate::rust::pending_blocks::{
    PendingBlockLimits, PendingBlocks, PendingClass, PendingInsert, PendingUsage,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDecodeLimits {
    pub max_compressed_bytes: usize,
    pub max_decompressed_bytes: usize,
    pub max_expansion_ratio: usize,
}

impl BlockDecodeLimits {
    pub fn validate(&self) -> Result<(), SnapshotError> {
        if self.max_compressed_bytes == 0
            || self.max_decompressed_bytes == 0
            || self.max_expansion_ratio == 0
        {
            return Err(SnapshotError::InvalidLimits(
                "block decode limits must be positive".to_string(),
            ));
        }
        Ok(())
    }

    fn check_compressed_length(&self, observed: usize) -> Result<(), SnapshotError> {
        if observed > self.max_compressed_bytes {
            return Err(SnapshotError::LimitExceeded {
                kind: "compressed block bytes",
                limit: self.max_compressed_bytes,
                observed,
            });
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct KeyValueBlockStore {
    store: Arc<dyn KeyValueStore>,
    store_approved_block: Arc<dyn KeyValueStore>,
    approved_block_key: [u8; 1],
    pending: Arc<PendingBlocks>,
    claimed: Arc<Mutex<HashMap<BlockHash, usize>>>,
    #[cfg(feature = "test-internals")]
    test_body_reads: Arc<std::sync::atomic::AtomicUsize>,
}

/// Bodies on disk that their holder reads until it drops these claims.
/// `discard_stored` keeps a claimed body.
pub struct BodyClaims {
    store: KeyValueBlockStore,
    held: Mutex<HashSet<BlockHash>>,
}

impl BodyClaims {
    /// Claims `block_hash` and reports whether its body is on disk. A body
    /// that is not on disk is left unclaimed.
    pub fn claim_stored(&self, block_hash: &BlockHash) -> Result<bool, KvStoreError> {
        let newly = self.hold(block_hash);
        let stored = self.store.disk_contains(block_hash);
        if !matches!(stored, Ok(true)) && newly {
            self.release(block_hash);
        }
        stored
    }

    /// Claims `block_hash`, then writes its body.
    pub fn put(&self, block_hash: BlockHash, block: &BlockMessage) -> Result<(), KvStoreError> {
        self.hold(&block_hash);
        self.store.put(block_hash, block)
    }

    fn hold(&self, block_hash: &BlockHash) -> bool {
        let mut held = self.held.lock().expect("body claims lock poisoned");
        if !held.insert(block_hash.clone()) {
            return false;
        }
        *self
            .store
            .claimed
            .lock()
            .expect("block store claims lock poisoned")
            .entry(block_hash.clone())
            .or_insert(0) += 1;
        true
    }

    fn release(&self, block_hash: &BlockHash) {
        self.held
            .lock()
            .expect("body claims lock poisoned")
            .remove(block_hash);
        self.store.unclaim(block_hash);
    }
}

impl Drop for BodyClaims {
    fn drop(&mut self) {
        let held = std::mem::take(&mut *self.held.lock().expect("body claims lock poisoned"));
        for block_hash in held {
            self.store.unclaim(&block_hash);
        }
    }
}

thread_local! {
    static BLOCK_PROTO_DECOMPRESS_BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static DEPLOY_SIG_DECOMPRESS_BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

impl KeyValueBlockStore {
    // Keep a small bounded decompression scratch buffer per thread to prevent
    // long-lived memory retention from repeatedly decoding block payloads.
    const DECOMPRESS_BUFFER_RETAIN_BYTES: usize = 65_536;
    const DEPLOY_SIG_CACHE_MAX_ENTRIES: usize = 1_024;
    const MIN_DEPLOY_SIG_BYTES: usize = 32;

    pub fn new(
        store: Arc<dyn KeyValueStore>,
        store_approved_block: Arc<dyn KeyValueStore>,
    ) -> Self {
        Self::with_pending_limits(store, store_approved_block, PendingBlockLimits::default())
    }

    pub fn with_pending_limits(
        store: Arc<dyn KeyValueStore>,
        store_approved_block: Arc<dyn KeyValueStore>,
        pending_limits: PendingBlockLimits,
    ) -> Self {
        Self {
            store,
            store_approved_block,
            approved_block_key: [42],
            pending: Arc::new(PendingBlocks::new(pending_limits)),
            claimed: Arc::default(),
            #[cfg(feature = "test-internals")]
            test_body_reads: Arc::default(),
        }
    }

    pub fn claims(&self) -> BodyClaims {
        BodyClaims {
            store: self.clone(),
            held: Mutex::default(),
        }
    }

    fn unclaim(&self, block_hash: &BlockHash) {
        let mut claimed = self
            .claimed
            .lock()
            .expect("block store claims lock poisoned");
        if let Some(count) = claimed.get_mut(block_hash) {
            *count -= 1;
            if *count == 0 {
                claimed.remove(block_hash);
            }
        }
    }

    pub async fn create_from_kvm(kvm: &mut dyn KeyValueStoreManager) -> Result<Self, KvStoreError> {
        let store = kvm.store("blocks".to_string()).await?;
        let store_approved_block = kvm.store("blocks-approved".to_string()).await?;
        Ok(Self::new(store, store_approved_block))
    }

    fn error_block(hash: BlockHash, cause: String) -> String {
        format!(
            "Block decoding error, hash {}. Cause: {}",
            PrettyPrinter::build_string_bytes(&hash),
            cause
        )
    }

    pub fn get(&self, block_hash: &BlockHash) -> Result<Option<BlockMessage>, KvStoreError> {
        #[cfg(feature = "test-internals")]
        self.test_body_reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let bytes = self.store.get_one(&block_hash.to_vec())?;
        if bytes.is_none() {
            return Ok(self.pending.get(block_hash));
        }
        let bytes = bytes.unwrap();
        let block_proto = Self::bytes_to_block_proto(&bytes)?;
        let block = BlockMessage::from_proto(block_proto);
        match block {
            Ok(block) => Ok(Some(block)),
            Err(err) => Err(KvStoreError::SerializationError(Self::error_block(
                block_hash.clone(),
                err.to_string(),
            ))),
        }
    }

    /// The protobuf encoding of a block, read from the stored bytes without
    /// decoding the block.
    pub fn get_encoded(&self, block_hash: &BlockHash) -> Result<Option<Vec<u8>>, KvStoreError> {
        match self.store.get_one(&block_hash.to_vec())? {
            Some(bytes) => Self::decompress_block_bytes(&bytes).map(Some),
            None => Ok(self
                .pending
                .get_encoded(block_hash)
                .map(|encoded| encoded.to_vec())),
        }
    }

    #[cfg(feature = "test-internals")]
    pub fn test_body_reads(&self) -> usize {
        self.test_body_reads
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /**
     * See block-storage/src/main/scala/coop/rchain/blockstorage/BlockStoreSyntax.scala
     *
     * Get block, "unsafe" because method expects block already in the block store.
     */
    pub fn get_unsafe(&self, block_hash: &BlockHash) -> BlockMessage {
        let err_msg = format!(
            "BlockStore is missing hash: {}",
            PrettyPrinter::build_string_bytes(block_hash),
        );
        self.get(block_hash).expect(&err_msg).expect(&err_msg)
    }

    /// Fast path used by deploy scans to avoid full BlockMessage conversion.
    /// A block that is not stored reports `false` — callers that cannot treat
    /// an unread block as an answer want `has_any_deploy_sig_strict`.
    pub fn has_any_deploy_sig(
        &self,
        block_hash: &BlockHash,
        deploy_sigs: &HashSet<Vec<u8>>,
    ) -> Result<bool, KvStoreError> {
        Ok(self
            .has_any_deploy_sig_opt(block_hash, deploy_sigs)?
            .unwrap_or(false))
    }

    /// As `has_any_deploy_sig`, but a block whose body is absent is a storage
    /// gap rather than a negative answer. The duplicate scan in
    /// `Validate::repeat_deploy` reads a `false` as "this ancestor does not
    /// carry the sig", so conflating the two admits the repeat it exists to
    /// reject — and after an LFS restore the DAG legitimately knows about
    /// blocks whose bodies were never downloaded.
    pub fn has_any_deploy_sig_strict(
        &self,
        block_hash: &BlockHash,
        deploy_sigs: &HashSet<Vec<u8>>,
    ) -> Result<bool, KvStoreError> {
        self.has_any_deploy_sig_opt(block_hash, deploy_sigs)?
            .ok_or_else(|| {
                KvStoreError::KeyNotFound(format!(
                    "BlockStore is missing hash: {}",
                    PrettyPrinter::build_string_bytes(block_hash),
                ))
            })
    }

    /// `None` when the block is not in the store; `Some(has_any)` otherwise.
    fn has_any_deploy_sig_opt(
        &self,
        block_hash: &BlockHash,
        deploy_sigs: &HashSet<Vec<u8>>,
    ) -> Result<Option<bool>, KvStoreError> {
        if deploy_sigs.is_empty() {
            return Ok(Some(false));
        }
        Ok(self.deploy_identities(block_hash)?.map(|identities| {
            identities
                .iter()
                .any(|identity| deploy_sigs.contains(&identity.sig))
        }))
    }

    /// Fetch KEPT rejected deploy signatures for a block without decoding a
    /// full BlockMessage. Returns the `body.rejected_deploys[*].sig` values
    /// of non-duplicate records only: a duplicate-flagged record discarded a
    /// redundant copy and does not dispute the sig's standing win, so
    /// disposition readers skip it. Most blocks have none; only multi-parent
    /// merge blocks that dropped a conflicting deploy populate this list.
    pub fn rejected_deploy_sigs(
        &self,
        block_hash: &BlockHash,
    ) -> Result<Option<Vec<Vec<u8>>>, KvStoreError> {
        self.with_deploy_sig_entry(block_hash, |entry| {
            if let Some(sigs) = entry.rejected.get() {
                return Ok(self.disk_contains(block_hash)?.then(|| (**sigs).clone()));
            }
            let Some(bytes) = self.store.get_one(&block_hash.to_vec())? else {
                return Ok(None);
            };
            let body = Self::decode_block_deploy_sigs(&bytes)?;
            Ok(Some(Arc::unwrap_or_clone(
                entry.kept_rejections(body.rejected_deploys),
            )))
        })
    }

    /// Fetch deploy signatures for a block without decoding a full BlockMessage.
    /// Uses the same bounded shared cache as `has_any_deploy_sig`.
    pub fn deploy_sigs(
        &self,
        block_hash: &BlockHash,
    ) -> Result<Option<Vec<Vec<u8>>>, KvStoreError> {
        Ok(self.deploy_identities(block_hash)?.map(|identities| {
            identities
                .iter()
                .map(|identity| identity.sig.clone())
                .collect()
        }))
    }

    /// Each deploy's signature, unforgeable-name seed and valid-after block,
    /// without decoding a full BlockMessage. Served from a bounded shared
    /// cache.
    pub fn deploy_identities(
        &self,
        block_hash: &BlockHash,
    ) -> Result<Option<Arc<Vec<DeployIdentity>>>, KvStoreError> {
        self.with_deploy_sig_entry(block_hash, |entry| {
            if let Some(identities) = entry.identities.get() {
                return Ok(Some(identities.clone()));
            }
            Ok(self
                .read_deploy_scope(block_hash, entry)?
                .map(|scope| scope.identities))
        })
    }

    pub fn deploys_for_scope(
        &self,
        block_hash: &BlockHash,
    ) -> Result<Option<BlockDeployScope>, KvStoreError> {
        self.with_deploy_sig_entry(block_hash, |entry| {
            if let (Some(identities), Some(rejected)) =
                (entry.identities.get(), entry.rejected.get())
            {
                return Ok(Some(BlockDeployScope {
                    identities: identities.clone(),
                    rejected: self.disk_contains(block_hash)?.then(|| rejected.clone()),
                }));
            }
            self.read_deploy_scope(block_hash, entry)
        })
    }

    fn read_deploy_scope(
        &self,
        block_hash: &BlockHash,
        entry: &DeploySigEntry,
    ) -> Result<Option<BlockDeployScope>, KvStoreError> {
        let bytes = match self.store.get_one(&block_hash.to_vec())? {
            Some(bytes) => bytes,
            None => {
                return Ok(entry.identities.get().map(|identities| BlockDeployScope {
                    identities: identities.clone(),
                    rejected: None,
                }))
            }
        };
        let body = Self::decode_block_deploy_sigs(&bytes)?;
        let identities = match entry.identities.get() {
            Some(identities) => identities.clone(),
            None => {
                let decoded = Arc::new(Self::decode_deploy_identities(block_hash, body.deploys)?);
                entry.identities.get_or_init(|| decoded).clone()
            }
        };
        let rejected = entry.kept_rejections(body.rejected_deploys);
        Ok(Some(BlockDeployScope {
            identities,
            rejected: Some(rejected),
        }))
    }

    fn decode_deploy_identities(
        block_hash: &BlockHash,
        deploys: Vec<BlockDeploySigsProcessedDeploy>,
    ) -> Result<Vec<DeployIdentity>, KvStoreError> {
        deploys
            .into_iter()
            .map(|processed_deploy| {
                let deploy = processed_deploy.deploy.ok_or_else(|| {
                    KvStoreError::SerializationError(Self::error_block(
                        block_hash.clone(),
                        "Missing deploy field".to_string(),
                    ))
                })?;
                if deploy.sig.len() < Self::MIN_DEPLOY_SIG_BYTES {
                    return Err(KvStoreError::SerializationError(Self::error_block(
                        block_hash.clone(),
                        format!("Invalid deploy signature length: {}", deploy.sig.len()),
                    )));
                }
                let seed = models::rust::deploy_seed::name_seed(
                    &deploy.deployer,
                    deploy.timestamp,
                    deploy.valid_after_block_number,
                );
                Ok(DeployIdentity {
                    sig: deploy.sig,
                    seed,
                    valid_after_block_number: deploy.valid_after_block_number,
                })
            })
            .collect()
    }

    pub fn put(&self, block_hash: BlockHash, block: &BlockMessage) -> Result<(), KvStoreError> {
        let block_proto = block.to_proto();
        let bytes = Self::block_proto_to_bytes(&block_proto);
        self.store.put_one(block_hash.to_vec(), bytes)?;
        Self::forget_deploy_sigs(&block_hash);
        self.pending.remove(&block_hash);
        Ok(())
    }

    pub fn put_block_message(&self, block: &BlockMessage) -> Result<(), KvStoreError> {
        self.put(block.block_hash.clone(), block)
    }

    pub fn remove_if_matches(&self, expected: &BlockMessage) -> Result<bool, KvStoreError> {
        let key = expected.block_hash.to_vec();
        let Some(bytes) = self.store.get_one(&key)? else {
            return Ok(false);
        };
        let actual = BlockMessage::from_proto(Self::bytes_to_block_proto(&bytes)?)
            .map_err(KvStoreError::SerializationError)?;
        if actual != *expected || !self.store.delete_if_value(&key, &bytes)? {
            return Ok(false);
        }
        Self::forget_deploy_sigs(&expected.block_hash);
        Ok(true)
    }

    /// Hold `block` in the pending area as `encoded`, its encoding.
    pub fn put_pending(
        &self,
        block: &BlockMessage,
        encoded: Bytes,
        class: PendingClass,
    ) -> Result<PendingInsert, KvStoreError> {
        let outcome = self.pending.insert(block, encoded, class);
        // `put` writes the body before it removes the pending copy, so whichever
        // of the two runs second removes it.
        if self.disk_contains(&block.block_hash)? {
            self.pending.remove(&block.block_hash);
            return Ok(PendingInsert::Accepted);
        }
        Ok(outcome)
    }

    pub fn persist_block(&self, block: &BlockMessage) -> Result<(), KvStoreError> {
        if self.disk_contains(&block.block_hash)? {
            self.pending.remove(&block.block_hash);
            return Ok(());
        }
        self.put(block.block_hash.clone(), block)
    }

    pub fn discard_pending(&self, block_hash: &BlockHash) -> bool {
        self.pending.remove(block_hash)
    }

    pub fn discard_copy(&self, block: &BlockMessage) -> Result<bool, KvStoreError> {
        let key = block.block_hash.to_vec();
        let Some(bytes) = self.store.get_one(&key)? else {
            return Ok(self.pending.remove_if(&block.block_hash, block));
        };
        let stored = BlockMessage::from_proto(Self::bytes_to_block_proto(&bytes)?).ok();
        if stored.as_ref() != Some(block) {
            return Ok(false);
        }
        self.store.delete_if_value(&key, &bytes)
    }

    /// Delete the body stored on disk for `block_hash`, if there is one and no
    /// `BodyClaims` holds it. The delete compares against the bytes just read,
    /// so a body rewritten in between stays.
    pub fn discard_stored(&self, block_hash: &BlockHash) -> Result<bool, KvStoreError> {
        let claimed = self
            .claimed
            .lock()
            .expect("block store claims lock poisoned");
        if claimed.contains_key(block_hash) {
            return Ok(false);
        }
        let key = block_hash.to_vec();
        let Some(bytes) = self.store.get_one(&key)? else {
            return Ok(false);
        };
        self.store.delete_if_value(&key, &bytes)
    }

    pub fn is_pending(&self, block_hash: &BlockHash) -> bool { self.pending.contains(block_hash) }

    pub fn pending_blocks(&self) -> &PendingBlocks { &self.pending }

    pub fn set_pending_limits(&self, limits: PendingBlockLimits) { self.pending.set_limits(limits) }

    pub fn pending_usage(&self) -> PendingUsage { self.pending.usage() }

    fn disk_contains(&self, block_hash: &BlockHash) -> Result<bool, KvStoreError> {
        Ok(self
            .store
            .contains(&vec![block_hash.to_vec()])?
            .first()
            .copied()
            .unwrap_or(false))
    }

    pub fn contains(&self, block_hash: &BlockHash) -> Result<bool, KvStoreError> {
        match self.get(block_hash) {
            Ok(Some(_)) => Ok(true),
            Ok(None) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Key-existence check against the underlying store, skipping the
    /// decompression and protobuf decode that `contains` (via `get`) pays.
    /// The cheap availability probe for callers revalidating cached
    /// per-block facts against THIS store.
    pub fn contains_key(&self, block_hash: &BlockHash) -> Result<bool, KvStoreError> {
        Ok(self.disk_contains(block_hash)? || self.pending.contains(block_hash))
    }

    fn error_approved_block(cause: String) -> String {
        format!("Approved block decoding error. Cause: {}", cause)
    }

    pub fn get_approved_block(&self) -> Result<Option<ApprovedBlock>, KvStoreError> {
        let bytes = self
            .store_approved_block
            .get_one(&self.approved_block_key.to_vec())?;

        if bytes.is_none() {
            return Ok(None);
        }

        let bytes = bytes.unwrap();
        let block_proto = ApprovedBlockProto::decode(&*bytes).map_err(|err| {
            KvStoreError::SerializationError(Self::error_approved_block(err.to_string()))
        })?;
        let block = ApprovedBlock::from_proto(block_proto).map_err(|err| {
            KvStoreError::SerializationError(Self::error_approved_block(err.to_string()))
        })?;
        Ok(Some(block))
    }

    pub fn put_approved_block(&self, block: &ApprovedBlock) -> Result<(), KvStoreError> {
        let block_proto = block.clone().to_proto();
        let bytes = block_proto.encode_to_vec();
        self.store_approved_block
            .put_one(self.approved_block_key.to_vec(), bytes)
    }

    /// The recovery the last restore started, kept beside the approved block
    /// so a restart keeps it.
    pub fn get_recovery_state(&self) -> Result<Option<RecoveryState>, KvStoreError> {
        self.store_approved_block
            .get_one(&RECOVERY_STATE_KEY.to_vec())?
            .map(|bytes| {
                RecoveryStateProto::decode(&*bytes)
                    .map(RecoveryState::from_proto)
                    .map_err(|err| {
                        KvStoreError::SerializationError(format!(
                            "Recovery state decoding error. Cause: {err}"
                        ))
                    })
            })
            .transpose()
    }

    /// Ends the recovery: this node signed its recovery block.
    pub fn clear_recovery_state(&self) -> Result<(), KvStoreError> {
        self.store_approved_block
            .delete(vec![RECOVERY_STATE_KEY.to_vec()])
            .map(|_| ())
    }

    pub fn put_recovery_state(&self, state: &RecoveryState) -> Result<(), KvStoreError> {
        self.store_approved_block.put_one(
            RECOVERY_STATE_KEY.to_vec(),
            state.to_proto().encode_to_vec(),
        )
    }

    /// Keeps a peer's recovery intent until this node commits to it; a newer
    /// intent of the same validator replaces it.
    pub fn put_recovery_intent(&self, intent: &RecoveryIntent) -> Result<(), KvStoreError> {
        let mut key = RECOVERY_INTENT_PREFIX.to_vec();
        key.extend_from_slice(&intent.validator);
        self.store_approved_block
            .put_one(key, intent.clone().to_proto().encode_to_vec())
    }

    /// The recovery intents kept and not yet committed to, by validator.
    pub fn recovery_intents(&self) -> Result<Vec<RecoveryIntent>, KvStoreError> {
        let mut intents = Vec::new();
        let mut after: Option<Vec<u8>> = None;
        loop {
            let page = self.store_approved_block.scan_page(after.as_deref(), 256)?;
            for (key, value) in &page.rows {
                if key.first() == Some(&RECOVERY_INTENT_PREFIX[0]) {
                    let proto = RecoveryIntentProto::decode(value.as_slice()).map_err(|err| {
                        KvStoreError::SerializationError(format!(
                            "Recovery intent decoding error. Cause: {err}"
                        ))
                    })?;
                    intents.push(RecoveryIntent::from_proto(proto));
                }
            }
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(intents),
            }
        }
    }

    /// Keeps `evidence` that `offender` made a false recovery commitment, until
    /// a slash takes its stake; one per offender.
    pub fn put_lie(
        &self,
        offender: &[u8],
        evidence: &LyingCommitmentEvidence,
    ) -> Result<(), KvStoreError> {
        let mut key = LIE_PREFIX.to_vec();
        key.extend_from_slice(offender);
        self.store_approved_block
            .put_one(key, evidence.to_proto().encode_to_vec())
    }

    /// The false recovery commitment kept against `offender`, if any.
    pub fn lie_of(&self, offender: &[u8]) -> Result<Option<LyingCommitmentEvidence>, KvStoreError> {
        let mut key = LIE_PREFIX.to_vec();
        key.extend_from_slice(offender);
        self.store_approved_block
            .get_one(&key)?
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

    /// Drops `validator`'s kept intent for the recovery `recovery_id`; a newer
    /// intent of it stays.
    pub fn remove_recovery_intent(
        &self,
        validator: &[u8],
        recovery_id: &[u8],
    ) -> Result<(), KvStoreError> {
        let mut key = RECOVERY_INTENT_PREFIX.to_vec();
        key.extend_from_slice(validator);
        let Some(bytes) = self.store_approved_block.get_one(&key)? else {
            return Ok(());
        };
        let kept = RecoveryIntentProto::decode(bytes.as_slice()).map_err(|err| {
            KvStoreError::SerializationError(format!(
                "Recovery intent decoding error. Cause: {err}"
            ))
        })?;
        if kept.recovery_id.as_ref() != recovery_id {
            return Ok(());
        }
        self.store_approved_block.delete(vec![key]).map(|_| ())
    }

    pub fn soak_capture_store(&self) -> &Arc<dyn KeyValueStore> { &self.store }

    pub fn soak_block_key(block_hash: &BlockHash) -> Vec<u8> { block_hash.to_vec() }

    pub fn decode_block_bounded(
        bytes: &[u8],
        limits: &BlockDecodeLimits,
    ) -> Result<BlockMessage, SnapshotError> {
        use std::io::Cursor;

        use prost::encoding::decode_varint;

        limits.validate()?;
        limits.check_compressed_length(bytes.len())?;
        let mut cursor = Cursor::new(bytes);
        let declared = decode_varint(&mut cursor).map_err(|err| {
            SnapshotError::Malformed(format!("block length prefix is not a varint: {err}"))
        })?;
        let decompressed_length = usize::try_from(declared).map_err(|_| {
            SnapshotError::Malformed(format!(
                "block length prefix {declared} does not fit the address space"
            ))
        })?;
        if decompressed_length > limits.max_decompressed_bytes {
            return Err(SnapshotError::LimitExceeded {
                kind: "decompressed block bytes",
                limit: limits.max_decompressed_bytes,
                observed: decompressed_length,
            });
        }
        let compressed_data = &bytes[cursor.position() as usize..];
        let expansion_ceiling = compressed_data
            .len()
            .saturating_mul(limits.max_expansion_ratio);
        if decompressed_length > expansion_ceiling {
            return Err(SnapshotError::LimitExceeded {
                kind: "decode expansion bytes",
                limit: expansion_ceiling,
                observed: decompressed_length,
            });
        }
        let mut output = vec![0u8; decompressed_length];
        let written = lz4_flex::decompress_into(compressed_data, &mut output).map_err(|err| {
            SnapshotError::Malformed(format!("block decompression failed: {err}"))
        })?;
        if written != decompressed_length {
            return Err(SnapshotError::Malformed(format!(
                "block length prefix declares {decompressed_length} bytes but decompression produced {written}"
            )));
        }
        let proto = BlockMessageProto::decode(output.as_slice())
            .map_err(|err| SnapshotError::Malformed(format!("block proto decode failed: {err}")))?;
        BlockMessage::from_proto(proto).map_err(|err| {
            SnapshotError::Malformed(format!("block message conversion failed: {err}"))
        })
    }

    fn bytes_to_block_proto(bytes: &[u8]) -> Result<BlockMessageProto, KvStoreError> {
        use std::io::Cursor;

        use prost::encoding::decode_varint;

        let mut cursor = Cursor::new(bytes);
        let decompressed_length = decode_varint(&mut cursor).map_err(|err| {
            KvStoreError::SerializationError(format!(
                "Failed to decode varint length prefix: {err}"
            ))
        })? as usize;

        let compressed_data = &bytes[cursor.position() as usize..];
        let max_retain_bytes = Self::decode_buffer_retain_bytes();
        BLOCK_PROTO_DECOMPRESS_BUFFER.with(|buffer| {
            let mut output_buf = buffer.borrow_mut();
            if output_buf.len() < decompressed_length {
                output_buf.resize(decompressed_length, 0u8);
            }
            let output = &mut output_buf[..decompressed_length];

            lz4_flex::decompress_into(compressed_data, output).map_err(|err| {
                KvStoreError::SerializationError(format!("Decompress of block failed: {err}"))
            })?;

            let decode_result = BlockMessageProto::decode(&*output)
                .map_err(|err| KvStoreError::SerializationError(err.to_string()));

            // Avoid retaining very large per-thread scratch buffers indefinitely.
            if output_buf.capacity() > max_retain_bytes {
                output_buf.clear();
                output_buf.shrink_to(max_retain_bytes);
            }

            decode_result
        })
    }

    fn decompress_block_bytes(bytes: &[u8]) -> Result<Vec<u8>, KvStoreError> {
        use std::io::Cursor;

        use prost::encoding::decode_varint;

        let mut cursor = Cursor::new(bytes);
        let decompressed_length = decode_varint(&mut cursor).map_err(|err| {
            KvStoreError::SerializationError(format!(
                "Failed to decode varint length prefix: {err}"
            ))
        })? as usize;
        let mut output = vec![0u8; decompressed_length];
        let written = lz4_flex::decompress_into(&bytes[cursor.position() as usize..], &mut output)
            .map_err(|err| {
                KvStoreError::SerializationError(format!("Decompress of block failed: {err}"))
            })?;
        if written != decompressed_length {
            return Err(KvStoreError::SerializationError(format!(
                "Decompressed block is {written} bytes, its prefix declares {decompressed_length}"
            )));
        }
        Ok(output)
    }

    fn decode_block_deploy_sigs(bytes: &[u8]) -> Result<BlockDeploySigsBody, KvStoreError> {
        use std::io::Cursor;

        use prost::encoding::decode_varint;

        let mut cursor = Cursor::new(bytes);
        let decompressed_length = decode_varint(&mut cursor).map_err(|err| {
            KvStoreError::SerializationError(format!(
                "Failed to decode varint length prefix: {err}"
            ))
        })? as usize;

        let compressed_data = &bytes[cursor.position() as usize..];
        let max_retain_bytes = Self::decode_buffer_retain_bytes();
        DEPLOY_SIG_DECOMPRESS_BUFFER.with(|buffer| {
            let mut output_buf = buffer.borrow_mut();
            if output_buf.len() < decompressed_length {
                output_buf.resize(decompressed_length, 0u8);
            }
            let output = &mut output_buf[..decompressed_length];

            lz4_flex::decompress_into(compressed_data, output).map_err(|err| {
                KvStoreError::SerializationError(format!("Decompress of block failed: {err}"))
            })?;

            let decode_result = BlockMessageDeploySigIndex::decode(&*output)
                .map_err(|err| KvStoreError::SerializationError(err.to_string()))
                .and_then(|proto| {
                    proto.body.ok_or_else(|| {
                        KvStoreError::SerializationError("Missing body field".to_string())
                    })
                });

            if output_buf.capacity() > max_retain_bytes {
                output_buf.clear();
                output_buf.shrink_to(max_retain_bytes);
            }

            decode_result
        })
    }

    fn block_proto_to_bytes(block_proto: &BlockMessageProto) -> Vec<u8> {
        Self::compress_bytes(&block_proto.encode_to_vec())
    }

    fn with_deploy_sig_entry<T>(
        &self,
        hash: &BlockHash,
        read: impl FnOnce(&DeploySigEntry) -> Result<T, KvStoreError>,
    ) -> Result<T, KvStoreError> {
        let mut cache = Self::deploy_sig_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let owner = Arc::downgrade(&self.store);
        if let Some(entry) = cache
            .entries
            .get(hash)
            .filter(|e| e.store.ptr_eq(&owner))
            .cloned()
        {
            drop(cache);
            return read(&entry);
        }
        let entry = cache.begin_read(hash, owner);
        drop(cache);
        let result = read(&entry);
        Self::deploy_sig_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .finish_read(hash, &entry);
        result
    }

    fn forget_deploy_sigs(hash: &BlockHash) {
        let mut cache = Self::deploy_sig_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.loading.remove(hash);
        if cache.entries.remove(hash).is_some() {
            cache.order.retain(|key| key != hash);
        }
    }

    fn deploy_sig_cache() -> &'static Mutex<DeploySigCache> {
        static CACHE: OnceLock<Mutex<DeploySigCache>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(DeploySigCache::default()))
    }

    fn decode_buffer_retain_bytes() -> usize { Self::DECOMPRESS_BUFFER_RETAIN_BYTES }

    #[cfg(test)]
    fn block_proto_decode_buffer_capacity_for_test() -> usize {
        BLOCK_PROTO_DECOMPRESS_BUFFER.with(|buffer| buffer.borrow().capacity())
    }

    /// Compress bytes with varint length prefix (compatible with Java LZ4CompressorWithLength)
    fn compress_bytes(bytes: &[u8]) -> Vec<u8> {
        use prost::encoding::encode_varint;

        let compressed = lz4_flex::compress(bytes);
        let mut result = Vec::new();

        // Encode original (decompressed) length as varint to match Java format
        encode_varint(bytes.len() as u64, &mut result);
        result.extend_from_slice(&compressed);
        result
    }
}

/// What identifies a deploy carried in a block: its signature, and the
/// unforgeable-name seed it shares with any deploy creating the same names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployIdentity {
    pub sig: Vec<u8>,
    pub seed: Vec<u8>,
    pub valid_after_block_number: i64,
}

#[derive(Default)]
struct DeploySigCache {
    entries: HashMap<BlockHash, Arc<DeploySigEntry>>,
    order: VecDeque<BlockHash>,
    loading: HashMap<BlockHash, (Arc<DeploySigEntry>, usize)>,
}

pub struct BlockDeployScope {
    pub identities: Arc<Vec<DeployIdentity>>,
    pub rejected: Option<Arc<Vec<Vec<u8>>>>,
}

impl DeploySigCache {
    fn begin_read(
        &mut self,
        hash: &BlockHash,
        owner: Weak<dyn KeyValueStore>,
    ) -> Arc<DeploySigEntry> {
        if let Some((entry, readers)) = self.loading.get_mut(hash) {
            if entry.store.ptr_eq(&owner) {
                *readers += 1;
                return entry.clone();
            }
        }
        let entry = Arc::new(DeploySigEntry {
            store: owner,
            identities: OnceLock::new(),
            rejected: OnceLock::new(),
        });
        self.loading.insert(hash.clone(), (entry.clone(), 1));
        entry
    }

    fn finish_read(&mut self, hash: &BlockHash, entry: &Arc<DeploySigEntry>) {
        let Some((slot, readers)) = self.loading.get_mut(hash) else {
            return;
        };
        if !Arc::ptr_eq(slot, entry) {
            return;
        }
        if entry.identities.get().is_none() && entry.rejected.get().is_none() {
            *readers -= 1;
            if *readers == 0 {
                self.loading.remove(hash);
            }
            return;
        }
        self.loading.remove(hash);
        if self.entries.insert(hash.clone(), entry.clone()).is_none() {
            self.order.push_back(hash.clone());
            if self.order.len() > KeyValueBlockStore::DEPLOY_SIG_CACHE_MAX_ENTRIES {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                }
            }
        }
    }
}

struct DeploySigEntry {
    store: Weak<dyn KeyValueStore>,
    identities: OnceLock<Arc<Vec<DeployIdentity>>>,
    rejected: OnceLock<Arc<Vec<Vec<u8>>>>,
}

impl DeploySigEntry {
    fn kept_rejections(&self, records: Vec<BlockDeploySigsRejectedDeploy>) -> Arc<Vec<Vec<u8>>> {
        let mut sigs: Vec<_> = records
            .into_iter()
            .filter(|r| !r.duplicate)
            .map(|r| r.sig)
            .collect();
        sigs.shrink_to_fit();
        let size =
            sigs.capacity() * size_of::<Vec<u8>>() + sigs.iter().map(Vec::capacity).sum::<usize>();
        let sigs = Arc::new(sigs);
        if size <= 16 * 1024 {
            let _ = self.rejected.set(sigs.clone());
        }
        sigs
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
struct BlockMessageDeploySigIndex {
    #[prost(message, optional, tag = "3")]
    body: Option<BlockDeploySigsBody>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
struct BlockDeploySigsBody {
    #[prost(message, repeated, tag = "2")]
    deploys: Vec<BlockDeploySigsProcessedDeploy>,
    #[prost(message, repeated, tag = "5")]
    rejected_deploys: Vec<BlockDeploySigsRejectedDeploy>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
struct BlockDeploySigsProcessedDeploy {
    #[prost(message, optional, tag = "1")]
    deploy: Option<BlockDeploySigsDeploy>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
struct BlockDeploySigsDeploy {
    #[prost(bytes = "vec", tag = "1")]
    deployer: Vec<u8>,
    #[prost(int64, tag = "3")]
    timestamp: i64,
    #[prost(bytes = "vec", tag = "4")]
    sig: Vec<u8>,
    #[prost(int64, tag = "10")]
    valid_after_block_number: i64,
}

#[derive(Clone, PartialEq, ::prost::Message)]
struct BlockDeploySigsRejectedDeploy {
    #[prost(bytes = "vec", tag = "1")]
    sig: Vec<u8>,
    #[prost(bool, tag = "2")]
    duplicate: bool,
}

// See block-storage/src/test/scala/coop/rchain/blockstorage/KeyValueBlockStoreSpec.scala

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use models::rust::block_implicits::{block_element_gen, processed_deploy_gen};
    use models::rust::casper::protocol::casper_message::ApprovedBlockCandidate;
    use proptest::prelude::*;
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    use shared::rust::{ByteBuffer, ByteString};

    use super::*;

    fn encoded(block: &BlockMessage) -> Bytes { Bytes::from(block.to_proto().encode_to_vec()) }

    struct MockKeyValueStore {
        get_result: Option<ByteString>,
        input_keys: Arc<Mutex<Vec<ByteString>>>,
        input_puts: Arc<Mutex<Vec<ByteString>>>,
        presence_probes: std::sync::atomic::AtomicUsize,
        fail_reads: std::sync::atomic::AtomicBool,
    }

    impl MockKeyValueStore {
        fn new(get_result: Option<Vec<u8>>) -> Self {
            Self {
                get_result,
                input_keys: Arc::new(Mutex::new(Vec::new())),
                input_puts: Arc::new(Mutex::new(Vec::new())),
                presence_probes: Default::default(),
                fail_reads: Default::default(),
            }
        }

        fn update_input_keys(&self, keys: Vec<ByteString>) {
            self.input_keys.lock().unwrap().extend(keys);
        }
    }

    impl KeyValueStore for MockKeyValueStore {
        fn as_any(&self) -> &dyn std::any::Any { self }

        fn contains(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<bool>, KvStoreError> {
            if self.fail_reads.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(KvStoreError::InvalidArgument(
                    "test store unavailable".into(),
                ));
            }
            self.presence_probes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(vec![self.get_result.is_some(); keys.len()])
        }

        fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
            if self.fail_reads.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(KvStoreError::InvalidArgument(
                    "test store unavailable".into(),
                ));
            }
            self.update_input_keys(keys.to_vec());
            Ok(vec![self.get_result.clone()])
        }

        fn put(
            &self,
            kv_pairs: Vec<(shared::rust::ByteBuffer, shared::rust::ByteBuffer)>,
        ) -> Result<(), KvStoreError> {
            self.input_keys
                .lock()
                .unwrap()
                .extend(kv_pairs.iter().map(|(k, _)| k.clone()));
            self.input_puts
                .lock()
                .unwrap()
                .extend(kv_pairs.iter().map(|(_, v)| v.clone()));
            Ok(())
        }

        fn put_one_if_absent(
            &self,
            key: shared::rust::ByteBuffer,
            value: shared::rust::ByteBuffer,
        ) -> Result<bool, KvStoreError> {
            if self.get_result.is_some() {
                return Ok(false);
            }
            self.put(vec![(key, value)])?;
            Ok(true)
        }

        fn delete_if_value(&self, key: &Vec<u8>, expected: &Vec<u8>) -> Result<bool, KvStoreError> {
            let _ = (key, expected);
            Err(KvStoreError::InvalidArgument(
                "conditional deletion is not supported by this test store".to_string(),
            ))
        }

        fn delete(&self, _keys: Vec<shared::rust::ByteBuffer>) -> Result<usize, KvStoreError> {
            todo!()
        }

        fn iterate(
            &self,
            _f: fn(shared::rust::ByteBuffer, shared::rust::ByteBuffer),
        ) -> Result<(), KvStoreError> {
            todo!()
        }

        fn iterate_while(
            &self,
            _f: &mut dyn FnMut(
                shared::rust::ByteBuffer,
                shared::rust::ByteBuffer,
            ) -> Result<bool, KvStoreError>,
        ) -> Result<(), KvStoreError> {
            todo!()
        }

        fn clone_box(&self) -> Box<dyn KeyValueStore> { todo!() }

        fn to_map(
            &self,
        ) -> Result<
            std::collections::BTreeMap<shared::rust::ByteBuffer, shared::rust::ByteBuffer>,
            KvStoreError,
        > {
            todo!()
        }

        fn print_store(&self) -> Result<(), KvStoreError> { Ok(()) }

        fn size_bytes(&self) -> usize { todo!() }

        fn non_empty(&self) -> Result<bool, KvStoreError> { todo!() }
    }

    pub struct NotImplementedKV;

    impl KeyValueStore for NotImplementedKV {
        fn as_any(&self) -> &dyn std::any::Any { self }

        fn get(&self, _keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
            todo!()
        }

        fn put(&self, _kv_pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
            todo!()
        }

        fn put_one_if_absent(
            &self,
            _key: ByteBuffer,
            _value: ByteBuffer,
        ) -> Result<bool, KvStoreError> {
            todo!()
        }

        fn delete_if_value(&self, key: &Vec<u8>, expected: &Vec<u8>) -> Result<bool, KvStoreError> {
            let _ = (key, expected);
            Err(KvStoreError::InvalidArgument(
                "conditional deletion is not supported by this test store".to_string(),
            ))
        }

        fn delete(&self, _keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> { todo!() }

        fn iterate(&self, _f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> { todo!() }

        fn iterate_while(
            &self,
            _f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
        ) -> Result<(), KvStoreError> {
            todo!()
        }

        fn clone_box(&self) -> Box<dyn KeyValueStore> { todo!() }

        fn to_map(
            &self,
        ) -> Result<std::collections::BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
            todo!()
        }

        fn print_store(&self) -> Result<(), KvStoreError> { todo!() }

        fn size_bytes(&self) -> usize { todo!() }

        fn non_empty(&self) -> Result<bool, KvStoreError> { todo!() }
    }

    fn to_approved_block(block: BlockMessage) -> ApprovedBlock {
        let candidate = ApprovedBlockCandidate {
            block,
            required_sigs: 0,
        };
        ApprovedBlock {
            candidate,
            sigs: vec![],
            anchor_proof: None,
        }
    }

    fn vm_rss_kb() -> Option<usize> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        status
            .lines()
            .find(|line| line.starts_with("VmRSS:"))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<usize>().ok())
    }

    fn kb_to_mib(kb: usize) -> f64 { kb as f64 / 1024.0 }

    fn delta_kb_to_mib(delta_kb: isize) -> f64 { delta_kb as f64 / 1024.0 }

    fn bytes_to_mib(bytes: usize) -> f64 { bytes as f64 / (1024.0 * 1024.0) }

    proptest! {
        #![proptest_config(ProptestConfig {
          cases: 5,
          failure_persistence: None,
          .. ProptestConfig::default()
      })]

      /**
        * Block store tests.
        */
      #[test]
      fn block_store_should_get_data_from_underlying_key_value_store(block in block_element_gen(None, None, None, None, None, None, None, None, None, None, None, None, None, None),
        key_string in any::<String>()) {
          let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.clone().to_proto());
          let kv = MockKeyValueStore::new(Some(block_bytes));
          let input_keys = Arc::clone(&kv.input_keys);
          let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));

          let key = key_string.into_bytes();
          let result = bs.get(&key.clone().into());
          assert!(result.is_ok());
          assert_eq!(*input_keys.lock().unwrap(), vec![key]);
          assert_eq!(result.unwrap(), Some(block));
      }

      #[test]
      fn block_store_should_not_get_data_if_not_exists_in_underlying_key_value_store(key_string in any::<String>()) {
          let kv = MockKeyValueStore::new(None);
          let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));
          let key = key_string.into_bytes();
          let result = bs.get(&key.into());
          assert!(result.is_ok());
          assert_eq!(result.unwrap(), None);
      }

      #[test]
      fn block_store_should_put_data_to_underlying_key_value_store(block in block_element_gen(None, None, None, None, None, None, None, None, None, None, None, None, None, None)) {
          let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.clone().to_proto());
          let kv = MockKeyValueStore::new(Some(block_bytes.clone()));
          let input_keys = Arc::clone(&kv.input_keys);
          let input_puts = Arc::clone(&kv.input_puts);
          let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));

          let result = bs.put_block_message(&block);
          assert!(result.is_ok());
          assert_eq!(*input_keys.lock().unwrap(), vec![block.block_hash.to_vec()]);
          assert_eq!(*input_puts.lock().unwrap(), vec![block_bytes]);
      }

      /**
        * Approved block store
        */
      #[test]
      fn block_store_should_get_approved_block_from_underlying_key_value_store(block in block_element_gen(None, None, None, None, None, None, None, None, None, None, None, None, None, None)) {
          let approved_block = to_approved_block(block);
          let approved_block_bytes = approved_block.clone().to_proto().encode_to_vec();
          let kv = MockKeyValueStore::new(Some(approved_block_bytes));
          let input_keys = Arc::clone(&kv.input_keys);
          let bs = KeyValueBlockStore::new(Arc::new(NotImplementedKV), Arc::new(kv));

          let result = bs.get_approved_block();
          assert!(result.is_ok());
          assert_eq!(*input_keys.lock().unwrap(), vec![bs.approved_block_key]);
          assert_eq!(result.unwrap(), Some(approved_block));
      }

      #[test]
      fn block_store_should_not_get_approved_block_if_not_exists_in_underlying_key_value_store(_s in any::<String>()) {
          let kv = MockKeyValueStore::new(None);
          let bs = KeyValueBlockStore::new(Arc::new(NotImplementedKV), Arc::new(kv));
          let result = bs.get_approved_block();
          assert!(result.is_ok());
          assert_eq!(result.unwrap(), None);
      }

      #[test]
      fn block_store_should_put_approved_block_to_underlying_key_value_store(block in block_element_gen(None, None, None, None, None, None, None, None, None, None, None, None, None, None)) {
          let approved_block = to_approved_block(block);
          let approved_block_bytes = approved_block.clone().to_proto().encode_to_vec();
          let kv = MockKeyValueStore::new(Some(approved_block_bytes.clone()));
          let input_keys = Arc::clone(&kv.input_keys);
          let input_puts = Arc::clone(&kv.input_puts);
          let bs = KeyValueBlockStore::new(Arc::new(NotImplementedKV), Arc::new(kv));

          let result = bs.put_approved_block(&approved_block);
          assert!(result.is_ok());
          assert_eq!(*input_keys.lock().unwrap(), vec![bs.approved_block_key]);
          assert_eq!(*input_puts.lock().unwrap(), vec![approved_block_bytes]);
      }
    }

    #[test]
    fn has_any_deploy_sig_returns_true_or_false_and_caches() {
        let deploy = processed_deploy_gen()
            .new_tree(&mut TestRunner::default())
            .unwrap()
            .current();
        let block = block_element_gen(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        )
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current();

        let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let kv = MockKeyValueStore::new(Some(block_bytes));
        let input_keys = Arc::clone(&kv.input_keys);
        let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));

        let matching_sig = HashSet::from([deploy.deploy.sig.to_vec()]);
        let not_matching_sig = HashSet::from([vec![0u8]]);

        let has_matching = bs.has_any_deploy_sig(&block.block_hash.clone(), &matching_sig);
        assert!(has_matching.is_ok());
        assert!(has_matching.unwrap());

        let has_not_matching = bs.has_any_deploy_sig(&block.block_hash.clone(), &not_matching_sig);
        assert!(has_not_matching.is_ok());
        assert!(!has_not_matching.unwrap());

        let repeated_lookup = bs
            .has_any_deploy_sig(&block.block_hash.clone(), &not_matching_sig)
            .unwrap();
        assert!(!repeated_lookup);
        assert_eq!(*input_keys.lock().unwrap(), vec![block.block_hash.to_vec()]);
    }

    #[test]
    fn bytes_to_block_proto_should_not_retain_oversized_decode_buffers() {
        let mut block = block_element_gen(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        )
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current();

        let oversized_payload_len = KeyValueBlockStore::decode_buffer_retain_bytes()
            .saturating_mul(8)
            .max(256 * 1024);
        block.extra_bytes = vec![0xAB; oversized_payload_len].into();

        let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let retain_limit = KeyValueBlockStore::decode_buffer_retain_bytes();
        let mut last_rss = vm_rss_kb();
        let baseline_rss = last_rss;
        let baseline_cap = KeyValueBlockStore::block_proto_decode_buffer_capacity_for_test();

        println!(
            "decode baseline: cap={}B ({:.2} MiB), retain_limit={}B ({:.2} MiB), rss={}KB ({:.2} MiB)",
            baseline_cap,
            bytes_to_mib(baseline_cap),
            retain_limit,
            bytes_to_mib(retain_limit),
            baseline_rss.unwrap_or(0),
            baseline_rss.map(kb_to_mib).unwrap_or(0.0),
        );

        for i in 0..16 {
            let decode_result = KeyValueBlockStore::bytes_to_block_proto(&block_bytes);
            assert!(decode_result.is_ok(), "block decode must succeed");

            if matches!(i + 1, 1 | 2 | 4 | 8 | 16) {
                let cap = KeyValueBlockStore::block_proto_decode_buffer_capacity_for_test();
                let rss = vm_rss_kb();

                let cap_delta_from_limit = cap as isize - retain_limit as isize;
                let cap_delta_from_base = cap as isize - baseline_cap as isize;

                let (rss_value, rss_delta_iter, rss_delta_total) =
                    match (rss, last_rss, baseline_rss) {
                        (Some(curr), Some(prev), Some(base)) => (
                            curr,
                            curr as isize - prev as isize,
                            curr as isize - base as isize,
                        ),
                        (Some(curr), _, _) => (curr, 0, 0),
                        _ => (0, 0, 0),
                    };

                println!(
                    "decode iter #{:>2}: cap={}B ({:.2} MiB) delta_base={:+}B delta_limit={:+}B rss={}KB ({:.2} MiB) rss_delta_iter={:+}KB ({:+.2} MiB) rss_delta_total={:+}KB ({:+.2} MiB)",
                    i + 1,
                    cap,
                    bytes_to_mib(cap),
                    cap_delta_from_base,
                    cap_delta_from_limit,
                    rss_value,
                    kb_to_mib(rss_value),
                    rss_delta_iter,
                    delta_kb_to_mib(rss_delta_iter),
                    rss_delta_total,
                    delta_kb_to_mib(rss_delta_total),
                );

                last_rss = rss;
            }
        }

        let retained_capacity = KeyValueBlockStore::block_proto_decode_buffer_capacity_for_test();
        assert!(
            retained_capacity <= retain_limit,
            "decode buffer retained capacity {} > configured retain limit {}",
            retained_capacity,
            retain_limit
        );
    }

    fn random_block() -> BlockMessage {
        block_element_gen(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        )
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current()
    }

    #[tokio::test]
    async fn create_from_kvm_round_trips_blocks_and_approved_block() {
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

        let mut kvm = InMemoryStoreManager::new();
        let bs = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();
        let block = random_block();

        assert!(!bs.contains(&block.block_hash).unwrap());
        assert!(!bs.contains_key(&block.block_hash).unwrap());

        bs.put_block_message(&block).unwrap();
        assert!(bs.contains(&block.block_hash).unwrap());
        assert!(bs.contains_key(&block.block_hash).unwrap());
        assert_eq!(bs.get(&block.block_hash).unwrap(), Some(block.clone()));
        assert_eq!(bs.get_unsafe(&block.block_hash), block);

        assert_eq!(bs.get_approved_block().unwrap(), None);
        let approved = to_approved_block(block);
        bs.put_approved_block(&approved).unwrap();
        assert_eq!(bs.get_approved_block().unwrap(), Some(approved));
    }

    #[test]
    fn get_reports_a_serialization_error_for_corrupt_stored_bytes() {
        let mut bytes = Vec::new();
        prost::encoding::encode_varint(100, &mut bytes);
        bytes.extend_from_slice(&[0xFF, 0x00, 0xAB]);
        let kv = MockKeyValueStore::new(Some(bytes));
        let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));

        let result = bs.get(&BlockHash::from(vec![0xD1; 32]));
        assert!(matches!(result, Err(KvStoreError::SerializationError(_))));
    }

    #[test]
    fn get_approved_block_reports_a_serialization_error_for_corrupt_bytes() {
        let kv = MockKeyValueStore::new(Some(vec![0xFF; 8]));
        let bs = KeyValueBlockStore::new(Arc::new(NotImplementedKV), Arc::new(kv));

        let result = bs.get_approved_block();
        assert!(matches!(result, Err(KvStoreError::SerializationError(_))));
    }

    #[test]
    fn has_any_deploy_sig_with_an_empty_sig_set_never_touches_the_store() {
        let bs = KeyValueBlockStore::new(Arc::new(NotImplementedKV), Arc::new(NotImplementedKV));
        let hash = BlockHash::from(vec![0xD2; 32]);

        assert!(!bs.has_any_deploy_sig(&hash, &HashSet::new()).unwrap());
        assert!(!bs
            .has_any_deploy_sig_strict(&hash, &HashSet::new())
            .unwrap());
    }

    #[test]
    fn a_missing_block_is_false_for_lenient_and_an_error_for_strict() {
        let sigs = HashSet::from([vec![1u8; 64]]);
        let hash = BlockHash::from(vec![0xD3; 32]);

        let bs = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(None)),
            Arc::new(NotImplementedKV),
        );
        assert!(!bs.has_any_deploy_sig(&hash, &sigs).unwrap());

        let bs = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(None)),
            Arc::new(NotImplementedKV),
        );
        assert!(matches!(
            bs.has_any_deploy_sig_strict(&hash, &sigs),
            Err(KvStoreError::KeyNotFound(_))
        ));
    }

    #[test]
    fn deploy_sigs_returns_the_block_sigs_and_caches_them() {
        let deploy = processed_deploy_gen()
            .new_tree(&mut TestRunner::default())
            .unwrap()
            .current();
        let block = block_element_gen(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        )
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current();
        let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let kv = MockKeyValueStore::new(Some(block_bytes));
        let input_keys = Arc::clone(&kv.input_keys);
        let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));

        let sigs = bs.deploy_sigs(&block.block_hash).unwrap();
        assert_eq!(sigs, Some(vec![deploy.deploy.sig.to_vec()]));

        let cached = bs.deploy_sigs(&block.block_hash).unwrap();
        assert_eq!(cached, Some(vec![deploy.deploy.sig.to_vec()]));
        assert_eq!(
            input_keys.lock().unwrap().len(),
            1,
            "the second lookup must be served from the cache"
        );

        let missing_store = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(None)),
            Arc::new(NotImplementedKV),
        );
        assert_eq!(
            missing_store
                .deploy_sigs(&BlockHash::from(vec![0xD4; 32]))
                .unwrap(),
            None
        );
    }

    #[test]
    fn deploy_identities_pair_each_sig_with_its_name_seed() {
        let deploy = processed_deploy_gen()
            .new_tree(&mut TestRunner::default())
            .unwrap()
            .current();
        let block = block_element_gen(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        )
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current();
        let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let bs = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(Some(block_bytes))),
            Arc::new(NotImplementedKV),
        );

        assert_eq!(
            bs.deploy_identities(&block.block_hash)
                .unwrap()
                .map(|identities| identities.as_ref().clone()),
            Some(vec![DeployIdentity {
                sig: deploy.deploy.sig.to_vec(),
                seed: models::rust::deploy_seed::deploy_name_seed(&deploy.deploy),
                valid_after_block_number: deploy.deploy.data.valid_after_block_number,
            }])
        );

        let missing_store = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(None)),
            Arc::new(NotImplementedKV),
        );
        assert_eq!(
            missing_store
                .deploy_identities(&BlockHash::from(vec![0xD6; 32]))
                .unwrap(),
            None
        );
    }

    #[test]
    fn rejected_deploy_sigs_keeps_only_non_duplicate_records() {
        use models::rust::casper::protocol::casper_message::RejectedDeploy;

        let mut block = random_block();
        let kept_sig = prost::bytes::Bytes::from(vec![0xAA; 70]);
        let duplicate_sig = prost::bytes::Bytes::from(vec![0xBB; 70]);
        block.body.rejected_deploys = vec![
            RejectedDeploy {
                sig: kept_sig.clone(),
                duplicate: false,
                carrier: prost::bytes::Bytes::from(vec![0xCC; 32]),
            },
            RejectedDeploy {
                sig: duplicate_sig,
                duplicate: true,
                carrier: prost::bytes::Bytes::from(vec![0xCC; 32]),
            },
        ];
        let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let bs = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(Some(block_bytes))),
            Arc::new(NotImplementedKV),
        );

        assert_eq!(
            bs.rejected_deploy_sigs(&block.block_hash).unwrap(),
            Some(vec![kept_sig.to_vec()])
        );

        let missing_store = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(None)),
            Arc::new(NotImplementedKV),
        );
        assert_eq!(
            missing_store
                .rejected_deploy_sigs(&BlockHash::from(vec![0xD5; 32]))
                .unwrap(),
            None
        );
    }

    #[test]
    fn scope_readers_share_one_body_read_and_cache_empty_rejections() {
        let mut block = random_block();
        block.body.rejected_deploys.clear();
        let bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let disk = Arc::new(MockKeyValueStore::new(Some(bytes)));
        let store = KeyValueBlockStore::new(disk.clone(), Arc::new(NotImplementedKV));

        let first = store.deploys_for_scope(&block.block_hash).unwrap().unwrap();
        assert!(first.rejected.unwrap().is_empty());
        for _ in 0..2 {
            let warm = store.deploys_for_scope(&block.block_hash).unwrap().unwrap();
            assert_eq!(warm.identities, first.identities);
            assert!(warm.rejected.unwrap().is_empty());
        }
        assert_eq!(disk.input_keys.lock().unwrap().len(), 1);
        assert_eq!(
            disk.presence_probes
                .load(std::sync::atomic::Ordering::Relaxed),
            2
        );
        assert_eq!(
            store.rejected_deploy_sigs(&block.block_hash).unwrap(),
            Some(Vec::new())
        );
        assert_eq!(disk.input_keys.lock().unwrap().len(), 1);
        disk.fail_reads
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(
            store.deploys_for_scope(&block.block_hash),
            Err(KvStoreError::InvalidArgument(_))
        ));
        assert!(matches!(
            store.rejected_deploy_sigs(&block.block_hash),
            Err(KvStoreError::InvalidArgument(_))
        ));
        assert!(matches!(
            store.deploys_for_scope(&BlockHash::from(vec![2; 32])),
            Err(KvStoreError::InvalidArgument(_))
        ));
    }

    #[test]
    fn cached_rejections_follow_the_disk_copy_across_removal_and_replacement() {
        use models::rust::casper::protocol::casper_message::RejectedDeploy;

        let (store, disk) = in_mem_store();
        let other_handle = KeyValueBlockStore::new(disk.clone(), Arc::new(NotImplementedKV));
        let mut block = random_block();
        let hash = block.block_hash.clone();
        block.body.rejected_deploys.clear();
        assert_eq!(store.rejected_deploy_sigs(&hash).unwrap(), None);
        store.put_block_message(&block).unwrap();
        let old_entry = KeyValueBlockStore::deploy_sig_cache()
            .lock()
            .unwrap()
            .begin_read(&hash, Arc::downgrade(&disk));
        let sig = vec![0xA2; 64];
        let mut replacement = block.clone();
        replacement.body.rejected_deploys.push(RejectedDeploy {
            sig: sig.clone().into(),
            duplicate: false,
            carrier: hash.clone(),
        });
        other_handle.put_block_message(&replacement).unwrap();
        old_entry.kept_rejections(Vec::new());
        KeyValueBlockStore::deploy_sig_cache()
            .lock()
            .unwrap()
            .finish_read(&hash, &old_entry);
        assert_eq!(
            store.rejected_deploy_sigs(&hash).unwrap(),
            Some(vec![sig.clone()])
        );
        assert!(!store.discard_copy(&block).unwrap());
        assert_eq!(
            store.rejected_deploy_sigs(&hash).unwrap(),
            Some(vec![sig.clone()])
        );
        assert!(store.discard_stored(&hash).unwrap());
        assert_eq!(store.rejected_deploy_sigs(&hash).unwrap(), None);
        assert!(store.deploys_for_scope(&hash).unwrap().is_none());
        store.put_block_message(&block).unwrap();
        assert_eq!(store.rejected_deploy_sigs(&hash).unwrap(), Some(Vec::new()));
        assert!(other_handle.remove_if_matches(&block).unwrap());
        assert_eq!(store.rejected_deploy_sigs(&hash).unwrap(), None);
        store.put_block_message(&replacement).unwrap();
        assert_eq!(store.rejected_deploy_sigs(&hash).unwrap(), Some(vec![sig]));
        assert!(other_handle.discard_copy(&replacement).unwrap());
        assert_eq!(store.rejected_deploy_sigs(&hash).unwrap(), None);
    }

    #[test]
    fn rejections_are_scoped_to_the_store_and_visibility_of_the_persisted_body() {
        let (first, disk) = in_mem_store();
        let (second, _) = in_mem_store();
        let mut block = random_block();
        block.body.rejected_deploys.clear();
        let hash = &block.block_hash;
        first.put_block_message(&block).unwrap();
        assert!(first
            .deploys_for_scope(hash)
            .unwrap()
            .unwrap()
            .rejected
            .unwrap()
            .is_empty());
        assert_eq!(first.rejected_deploy_sigs(hash).unwrap(), Some(Vec::new()));
        assert_eq!(second.rejected_deploy_sigs(hash).unwrap(), None);
        assert_eq!(first.rejected_deploy_sigs(hash).unwrap(), Some(Vec::new()));
        assert_eq!(disk.delete(vec![hash.to_vec()]).unwrap(), 1);
        assert_eq!(first.rejected_deploy_sigs(hash).unwrap(), None);
        let pruned = first.deploys_for_scope(hash).unwrap().unwrap();
        assert!(pruned.rejected.is_none());
        first
            .put_pending(&block, encoded(&block), PendingClass::Solicited)
            .unwrap();
        assert!(first.is_pending(hash));
        assert_eq!(first.rejected_deploy_sigs(hash).unwrap(), None);
    }

    #[test]
    fn scope_preserves_known_identities_when_gc_or_discard_removes_the_body() {
        let (store, _) = in_mem_store();
        let block = random_block();
        let hash = &block.block_hash;
        for discard_copy in [false, true] {
            store.put_block_message(&block).unwrap();
            let kept = store.deploys_for_scope(hash).unwrap().unwrap();
            assert!(kept.rejected.is_some());
            if discard_copy {
                assert!(store.discard_copy(&block).unwrap());
            } else {
                assert!(store.discard_stored(hash).unwrap());
            }
            let pruned = store.deploys_for_scope(hash).unwrap().unwrap();
            assert_eq!(pruned.identities, kept.identities);
            assert_eq!(pruned.rejected, None);
            assert_eq!(store.rejected_deploy_sigs(hash).unwrap(), None);
        }
        store.put_block_message(&block).unwrap();
        store.deploys_for_scope(hash).unwrap().unwrap();
        assert!(store.remove_if_matches(&block).unwrap());
        assert!(store.deploys_for_scope(hash).unwrap().is_none());
    }

    #[test]
    fn deploy_sig_cache_bounds_entries_and_skips_large_rejection_lists() {
        let (_, disk) = in_mem_store();
        let mut cache = DeploySigCache::default();
        let first_hash = BlockHash::from(vec![0xff; 32]);
        let entry = cache.begin_read(&first_hash, Arc::downgrade(&disk));
        let oversized = vec![42; 16 * 1024];
        assert_eq!(
            entry.kept_rejections(vec![BlockDeploySigsRejectedDeploy {
                sig: oversized.clone(),
                duplicate: false,
            }]),
            Arc::new(vec![oversized])
        );
        assert!(entry.rejected.get().is_none());
        let mut reserved = Vec::with_capacity(16 * 1024);
        reserved.push(42);
        let sigs = entry.kept_rejections(vec![BlockDeploySigsRejectedDeploy {
            sig: reserved,
            duplicate: false,
        }]);
        assert_eq!(sigs.as_slice(), &[vec![42]]);
        assert!(entry.rejected.get().is_none());
        let duplicate = BlockDeploySigsRejectedDeploy {
            sig: vec![1; 64],
            duplicate: true,
        };
        let compact = entry.kept_rejections(vec![duplicate; 1024]);
        assert!(compact.is_empty());
        assert_eq!(compact.capacity(), 0);
        cache.finish_read(&first_hash, &entry);
        for n in 1..KeyValueBlockStore::DEPLOY_SIG_CACHE_MAX_ENTRIES {
            let hash = BlockHash::from(n.to_le_bytes().to_vec());
            let entry = cache.begin_read(&hash, Arc::downgrade(&disk));
            entry.kept_rejections(vec![]);
            cache.finish_read(&hash, &entry);
        }
        let missing = BlockHash::from(vec![0xAA; 32]);
        let read1 = cache.begin_read(&missing, Arc::downgrade(&disk));
        let read2 = cache.begin_read(&missing, Arc::downgrade(&disk));
        cache.finish_read(&missing, &read1);
        cache.finish_read(&missing, &read2);
        assert!(cache.loading.is_empty());
        assert!(cache.entries.contains_key(&first_hash));
        let entry = cache.begin_read(&missing, Arc::downgrade(&disk));
        entry.kept_rejections(vec![]);
        cache.finish_read(&missing, &entry);
        assert_eq!(
            cache.entries.len(),
            KeyValueBlockStore::DEPLOY_SIG_CACHE_MAX_ENTRIES
        );
        assert!(!cache.entries.contains_key(&first_hash));
    }

    #[test]
    fn missing_and_failed_lookups_leave_pruned_identities_available() {
        let (store, _) = in_mem_store();
        let block = random_block();
        store.put_block_message(&block).unwrap();
        let ids = store.deploy_identities(&block.block_hash).unwrap().unwrap();
        assert!(store.discard_stored(&block.block_hash).unwrap());
        let disk = Arc::new(MockKeyValueStore::new(None));
        let failing = KeyValueBlockStore::new(disk.clone(), Arc::new(NotImplementedKV));
        disk.fail_reads
            .store(true, std::sync::atomic::Ordering::Relaxed);
        for i in 0..KeyValueBlockStore::DEPLOY_SIG_CACHE_MAX_ENTRIES {
            let hash = BlockHash::from([b"absent".as_slice(), &i.to_le_bytes()].concat());
            assert!(store.deploys_for_scope(&hash).unwrap().is_none());
            assert!(failing.deploys_for_scope(&hash).is_err());
        }
        let scope = store.deploys_for_scope(&block.block_hash).unwrap().unwrap();
        assert!(Arc::ptr_eq(&scope.identities, &ids));
        assert!(scope.rejected.is_none());
    }

    #[test]
    fn oversized_rejections_reread_the_body_and_reuse_cached_identities() {
        use models::rust::casper::protocol::casper_message::RejectedDeploy;

        let mut block = random_block();
        let sig = vec![7; 16 * 1024];
        block.body.rejected_deploys = vec![RejectedDeploy {
            sig: sig.clone().into(),
            duplicate: false,
            carrier: block.block_hash.clone(),
        }];
        let disk = Arc::new(MockKeyValueStore::new(Some(
            KeyValueBlockStore::block_proto_to_bytes(&block.to_proto()),
        )));
        let store = KeyValueBlockStore::new(disk.clone(), Arc::new(NotImplementedKV));
        let identities = store.deploy_identities(&block.block_hash).unwrap().unwrap();
        for _ in 0..2 {
            let scope = store.deploys_for_scope(&block.block_hash).unwrap().unwrap();
            assert!(Arc::ptr_eq(&identities, &scope.identities));
            assert_eq!(
                scope.rejected.unwrap().as_slice(),
                std::slice::from_ref(&sig)
            );
        }
        assert_eq!(disk.input_keys.lock().unwrap().len(), 3);
    }

    #[test]
    fn pending_body_survives_a_failed_disk_presence_check() {
        let block = random_block();
        let disk = Arc::new(MockKeyValueStore::new(None));
        let store = KeyValueBlockStore::new(disk.clone(), Arc::new(NotImplementedKV));
        store
            .put_pending(&block, encoded(&block), PendingClass::Solicited)
            .unwrap();
        disk.fail_reads
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(store.persist_block(&block).is_err());
        assert!(store.is_pending(&block.block_hash));
    }

    #[test]
    fn a_short_deploy_sig_is_a_serialization_error() {
        let mut deploy = processed_deploy_gen()
            .new_tree(&mut TestRunner::default())
            .unwrap()
            .current();
        deploy.deploy.sig = prost::bytes::Bytes::from(vec![1u8; 4]);
        let block = block_element_gen(
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
        )
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current();
        let block_bytes = KeyValueBlockStore::block_proto_to_bytes(&block.to_proto());
        let bs = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(Some(block_bytes.clone()))),
            Arc::new(NotImplementedKV),
        );

        let sigs = HashSet::from([vec![9u8; 64]]);
        assert!(matches!(
            bs.has_any_deploy_sig(&block.block_hash, &sigs),
            Err(KvStoreError::SerializationError(_))
        ));

        let bs = KeyValueBlockStore::new(
            Arc::new(MockKeyValueStore::new(Some(block_bytes))),
            Arc::new(NotImplementedKV),
        );
        assert!(matches!(
            bs.deploy_sigs(&block.block_hash),
            Err(KvStoreError::SerializationError(_))
        ));
    }

    fn in_mem_store() -> (KeyValueBlockStore, Arc<dyn KeyValueStore>) {
        let disk: Arc<dyn KeyValueStore> = Arc::new(
            rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore::new(),
        );
        let approved: Arc<dyn KeyValueStore> = Arc::new(
            rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore::new(),
        );
        (KeyValueBlockStore::new(disk.clone(), approved), disk)
    }

    #[test]
    fn remove_if_matches_preserves_a_replacement_and_removes_the_expected_copy() {
        let (store, disk) = in_mem_store();
        let original = models::rust::block_implicits::get_random_block_default();
        let mut damaged = original.clone();
        damaged.extra_bytes = prost::bytes::Bytes::from_static(b"corrupt copy");

        assert!(!store.remove_if_matches(&damaged).unwrap());
        store.put_block_message(&original).unwrap();
        assert!(!store.remove_if_matches(&damaged).unwrap());
        assert_eq!(
            store.get(&original.block_hash).unwrap(),
            Some(original.clone())
        );
        store.put_block_message(&damaged).unwrap();
        assert!(store.remove_if_matches(&damaged).unwrap());
        assert!(disk
            .get_one(&original.block_hash.to_vec())
            .unwrap()
            .is_none());
        assert!(store.get(&original.block_hash).unwrap().is_none());
    }

    #[test]
    fn get_encoded_returns_the_encoding_of_a_stored_or_pending_block() {
        let (bs, _) = in_mem_store();
        let stored = models::rust::block_implicits::get_random_block_default();
        let pending = models::rust::block_implicits::get_random_block_default();
        bs.put_block_message(&stored).unwrap();
        bs.put_pending(&pending, encoded(&pending), PendingClass::Unsolicited)
            .unwrap();

        for block in [&stored, &pending] {
            let encoded = bs
                .get_encoded(&block.block_hash)
                .unwrap()
                .expect("block present");
            assert_eq!(encoded, block.to_proto().encode_to_vec());
        }
        assert_eq!(bs.get_encoded(&BlockHash::from(vec![1; 32])).unwrap(), None);
    }

    #[test]
    fn get_encoded_reports_a_serialization_error_for_corrupt_stored_bytes() {
        let mut bytes = Vec::new();
        prost::encoding::encode_varint(100, &mut bytes);
        bytes.extend_from_slice(&[0xFF, 0x00, 0xAB]);
        let kv = MockKeyValueStore::new(Some(bytes));
        let bs = KeyValueBlockStore::new(Arc::new(kv), Arc::new(NotImplementedKV));

        assert!(matches!(
            bs.get_encoded(&BlockHash::from(vec![0xD1; 32])),
            Err(KvStoreError::SerializationError(_))
        ));
    }

    #[test]
    fn pending_block_is_readable_but_not_written_to_disk() {
        let (bs, disk) = in_mem_store();
        let block = models::rust::block_implicits::get_random_block_default();
        let hash = block.block_hash.clone();

        assert_eq!(
            bs.put_pending(&block, encoded(&block), PendingClass::Unsolicited)
                .unwrap(),
            PendingInsert::Accepted
        );

        assert!(disk.get_one(&hash.to_vec()).unwrap().is_none());
        assert_eq!(bs.get(&hash).unwrap(), Some(block.clone()));
        assert!(bs.contains(&hash).unwrap());
        assert!(bs.contains_key(&hash).unwrap());
        assert!(bs.is_pending(&hash));
        assert!(bs.clone().is_pending(&hash));
    }

    #[test]
    fn persist_block_moves_a_pending_block_to_disk() {
        let (bs, disk) = in_mem_store();
        let block = models::rust::block_implicits::get_random_block_default();
        let hash = block.block_hash.clone();
        bs.put_pending(&block, encoded(&block), PendingClass::Solicited)
            .unwrap();

        bs.persist_block(&block).unwrap();

        assert!(disk.get_one(&hash.to_vec()).unwrap().is_some());
        assert!(!bs.is_pending(&hash));
        assert_eq!(bs.get(&hash).unwrap(), Some(block.clone()));
        bs.persist_block(&block).unwrap();
        assert_eq!(bs.get(&hash).unwrap(), Some(block));
    }

    #[test]
    fn persist_block_writes_a_block_that_the_pending_area_no_longer_holds() {
        let (bs, disk) = in_mem_store();
        let discarded = models::rust::block_implicits::get_random_block_default();
        bs.put_pending(&discarded, encoded(&discarded), PendingClass::Unsolicited)
            .unwrap();
        assert!(bs.discard_pending(&discarded.block_hash));
        assert!(bs.get(&discarded.block_hash).unwrap().is_none());

        bs.persist_block(&discarded).unwrap();

        assert!(disk
            .get_one(&discarded.block_hash.to_vec())
            .unwrap()
            .is_some());
        assert_eq!(bs.get(&discarded.block_hash).unwrap(), Some(discarded));
    }

    #[test]
    fn pending_usage_reports_the_area_totals() {
        let (bs, _disk) = in_mem_store();
        let block = models::rust::block_implicits::get_random_block_default();
        bs.put_pending(&block, encoded(&block), PendingClass::Unsolicited)
            .unwrap();
        let usage = bs.pending_usage();
        assert_eq!(usage.blocks, 1);
        assert_eq!(usage.bytes, bs.pending_blocks().bytes());
        assert_eq!(usage.by_sender.get(&block.sender), Some(&1));
    }

    #[test]
    fn put_and_discard_clear_the_pending_entry() {
        let (bs, disk) = in_mem_store();
        let stored = models::rust::block_implicits::get_random_block_default();
        bs.put_pending(&stored, encoded(&stored), PendingClass::Unsolicited)
            .unwrap();
        bs.put_block_message(&stored).unwrap();
        assert!(!bs.is_pending(&stored.block_hash));
        assert!(disk.get_one(&stored.block_hash.to_vec()).unwrap().is_some());

        let dropped = models::rust::block_implicits::get_random_block_default();
        bs.put_pending(&dropped, encoded(&dropped), PendingClass::Unsolicited)
            .unwrap();
        assert!(bs.discard_pending(&dropped.block_hash));
        assert!(bs.get(&dropped.block_hash).unwrap().is_none());
        assert!(!bs.contains_key(&dropped.block_hash).unwrap());
    }

    #[test]
    fn a_block_already_on_disk_is_not_held_as_pending() {
        let (bs, _disk) = in_mem_store();
        let block = models::rust::block_implicits::get_random_block_default();
        bs.put_block_message(&block).unwrap();
        assert_eq!(
            bs.put_pending(&block, encoded(&block), PendingClass::Unsolicited)
                .unwrap(),
            PendingInsert::Accepted
        );
        assert!(!bs.is_pending(&block.block_hash));
    }

    #[test]
    fn a_block_already_on_disk_is_accepted_when_the_pending_area_is_full() {
        let (bs, _disk) = in_mem_store();
        let block = models::rust::block_implicits::get_random_block_default();
        bs.put_block_message(&block).unwrap();
        bs.set_pending_limits(PendingBlockLimits {
            max_blocks: 0,
            max_bytes: 0,
            max_per_sender: 0,
        });
        assert_eq!(
            bs.put_pending(&block, encoded(&block), PendingClass::Solicited)
                .unwrap(),
            PendingInsert::Accepted
        );
        assert!(!bs.is_pending(&block.block_hash));
        assert_eq!(bs.pending_usage().blocks, 0);
    }

    #[test]
    fn discard_copy_removes_only_the_matching_body() {
        let (bs, _disk) = in_mem_store();
        let stored = models::rust::block_implicits::get_random_block_default();
        bs.put_block_message(&stored).unwrap();
        let mut other = stored.clone();
        other.seq_num += 1;
        assert!(!bs.discard_copy(&other).unwrap());
        assert_eq!(bs.get(&stored.block_hash).unwrap(), Some(stored.clone()));
        assert!(bs.discard_copy(&stored).unwrap());
        assert_eq!(bs.get(&stored.block_hash).unwrap(), None);

        let pending = models::rust::block_implicits::get_random_block_default();
        bs.put_pending(&pending, encoded(&pending), PendingClass::Unsolicited)
            .unwrap();
        assert!(bs.discard_copy(&pending).unwrap());
        assert!(!bs.is_pending(&pending.block_hash));
    }

    #[test]
    fn a_claimed_body_stays_on_disk_until_its_claims_are_dropped() {
        let (bs, _disk) = in_mem_store();
        let stored = models::rust::block_implicits::get_random_block_default();
        bs.put_block_message(&stored).unwrap();

        let claims = bs.claims();
        assert!(claims.claim_stored(&stored.block_hash).unwrap());
        assert!(!bs.discard_stored(&stored.block_hash).unwrap());
        assert_eq!(bs.get(&stored.block_hash).unwrap(), Some(stored.clone()));

        drop(claims);
        assert!(bs.discard_stored(&stored.block_hash).unwrap());
        assert_eq!(bs.get(&stored.block_hash).unwrap(), None);
    }

    #[test]
    fn a_body_written_through_claims_is_claimed() {
        let (bs, _disk) = in_mem_store();
        let block = models::rust::block_implicits::get_random_block_default();
        let claims = bs.claims();
        claims.put(block.block_hash.clone(), &block).unwrap();
        assert!(!bs.discard_stored(&block.block_hash).unwrap());
        drop(claims);
        assert!(bs.discard_stored(&block.block_hash).unwrap());
    }

    #[test]
    fn a_body_held_only_in_the_pending_area_is_not_claimed() {
        let (bs, _disk) = in_mem_store();
        let pending = models::rust::block_implicits::get_random_block_default();
        bs.put_pending(&pending, encoded(&pending), PendingClass::Unsolicited)
            .unwrap();
        let claims = bs.claims();
        assert!(!claims.claim_stored(&pending.block_hash).unwrap());

        bs.put_block_message(&pending).unwrap();
        assert!(bs.discard_stored(&pending.block_hash).unwrap());
    }

    #[test]
    fn a_body_stays_claimed_while_any_holder_claims_it() {
        let (bs, _disk) = in_mem_store();
        let stored = models::rust::block_implicits::get_random_block_default();
        bs.put_block_message(&stored).unwrap();
        let first = bs.claims();
        let second = bs.claims();
        assert!(first.claim_stored(&stored.block_hash).unwrap());
        assert!(second.claim_stored(&stored.block_hash).unwrap());

        drop(first);
        assert!(!bs.discard_stored(&stored.block_hash).unwrap());
        drop(second);
        assert!(bs.discard_stored(&stored.block_hash).unwrap());
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn decode_limits_validate_iff_all_positive() {
        let limits = BlockDecodeLimits {
            max_compressed_bytes: kani::any(),
            max_decompressed_bytes: kani::any(),
            max_expansion_ratio: kani::any(),
        };
        let positive = limits.max_compressed_bytes > 0
            && limits.max_decompressed_bytes > 0
            && limits.max_expansion_ratio > 0;
        assert_eq!(limits.validate().is_ok(), positive);
    }

    #[kani::proof]
    fn compressed_input_preflight_is_exact() {
        let limits = BlockDecodeLimits {
            max_compressed_bytes: kani::any(),
            max_decompressed_bytes: kani::any(),
            max_expansion_ratio: kani::any(),
        };
        let len: usize = kani::any();
        match limits.check_compressed_length(len) {
            Err(SnapshotError::LimitExceeded {
                limit, observed, ..
            }) => {
                assert!(len > limits.max_compressed_bytes);
                assert_eq!(limit, limits.max_compressed_bytes);
                assert_eq!(observed, len);
            }
            Ok(()) => assert!(len <= limits.max_compressed_bytes),
            _ => panic!("The compressed length check returned an unrelated error."),
        }
    }
}
