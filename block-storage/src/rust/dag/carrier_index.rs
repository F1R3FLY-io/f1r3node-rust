// Repeat-deploy carrier index: a dedicated per-signature record of every
// carrier block in the DAG — valid, invalid, and settled alike — kept
// OUTSIDE the deploy-lifecycle tables so it carries no lifecycle
// semantics to violate (rows prune by height, never by terminal writes)
// and shares no keyspace with attacker-influencable rows (the maintainer
// review of PR #382 demonstrated a completeness-marker forgery through an
// unverified `rejected_deploys` sig landing in the events table).
//
// Completeness contract: `insert` records a block's body sigs here BEFORE
// the block becomes DAG-visible. The persisted height watermark W is the
// height since which that contract has held on this database; the fast
// path engages only for scan windows that start at or above W, so no
// startup backfill is ever needed. Rows below the node's own expiration
// window are pruned on finalization, and the recorded prune cutoff bounds
// the fast path from below as W does: a late block's window can start
// under it.
//
// The same contract covers a second table: per unforgeable-name seed, every
// carrier of a deploy with that seed, with the deploy's sig. It has its own
// watermark, because a database that predates it holds sig rows from heights
// whose seeds were never recorded.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::sync::Arc;

use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use serde::{Deserialize, Serialize};
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};
use shared::rust::store::key_value_typed_store::KeyValueTypedStore;
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
use shared::rust::ByteString;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarrierEntry {
    pub height: i64,
    pub block_hash: ByteString,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedCarrierEntry {
    pub height: i64,
    pub block_hash: ByteString,
    pub sig: ByteString,
}

pub struct CarrierRows {
    seeds: Vec<(ByteString, Vec<SeedCarrierEntry>)>,
    sigs: Vec<(ByteString, Vec<CarrierEntry>)>,
}

pub struct EncodedCarrierRows {
    pub seeds: Vec<(Vec<u8>, Vec<u8>)>,
    pub sigs: Vec<(Vec<u8>, Vec<u8>)>,
}

#[derive(Clone)]
pub struct CarrierIndex {
    carriers: KeyValueTypedStoreImpl<ByteString, Vec<CarrierEntry>>,
    seed_carriers: KeyValueTypedStoreImpl<ByteString, Vec<SeedCarrierEntry>>,
    meta: KeyValueTypedStoreImpl<String, i64>,
}

impl CarrierIndex {
    const WATERMARK_KEY: &'static str = "watermark";
    const SEED_WATERMARK_KEY: &'static str = "seed-watermark";
    const LAST_PRUNE_KEY: &'static str = "last-prune";
    const PRUNE_CUTOFF_KEY: &'static str = "prune-cutoff";
    /// Pruning walks the whole table, so it runs only when the cutoff has
    /// advanced by at least this many blocks since the last walk.
    const PRUNE_STRIDE: i64 = 64;
    const PRUNE_WRITE_CHUNK: usize = 1024;

    pub fn new(
        carriers_kv: Arc<dyn KeyValueStore>,
        seed_carriers_kv: Arc<dyn KeyValueStore>,
        meta_kv: Arc<dyn KeyValueStore>,
    ) -> Self {
        Self {
            carriers: KeyValueTypedStoreImpl::new(carriers_kv),
            seed_carriers: KeyValueTypedStoreImpl::new(seed_carriers_kv),
            meta: KeyValueTypedStoreImpl::new(meta_kv),
        }
    }

    /// In-memory index for test fixtures that build a representation from
    /// raw components.
    pub fn in_memory() -> Self {
        Self {
            carriers: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            seed_carriers: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            meta: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
        }
    }

    /// Record one carrier for a deploy, under its sig and its name seed.
    /// Idempotent per (key, block_hash), so a crash-then-redelivery re-run
    /// writes nothing twice.
    pub fn record_once(
        &self,
        sig: &[u8],
        seed: &[u8],
        height: i64,
        block_hash: ByteString,
    ) -> Result<(), KvStoreError> {
        self.record_block(height, &block_hash, &[(sig.to_vec(), seed.to_vec())])
    }

    pub fn record_block(
        &self,
        height: i64,
        block_hash: &ByteString,
        deploys: &[(ByteString, ByteString)],
    ) -> Result<(), KvStoreError> {
        let rows = self.block_rows(height, block_hash, deploys)?;
        if !rows.seeds.is_empty() {
            self.seed_carriers.put(rows.seeds)?;
        }
        if !rows.sigs.is_empty() {
            self.carriers.put(rows.sigs)?;
        }
        Ok(())
    }

    pub fn block_rows(
        &self,
        height: i64,
        block_hash: &ByteString,
        deploys: &[(ByteString, ByteString)],
    ) -> Result<CarrierRows, KvStoreError> {
        let mut seed_rows: BTreeMap<ByteString, (Vec<SeedCarrierEntry>, bool)> = BTreeMap::new();
        let mut sig_rows: BTreeMap<ByteString, (Vec<CarrierEntry>, bool)> = BTreeMap::new();
        for (sig, seed) in deploys {
            let (seed_row, seed_dirty) = match seed_rows.entry(seed.clone()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    entry.insert((self.seed_carriers.get_one(seed)?.unwrap_or_default(), false))
                }
            };
            if !seed_row
                .iter()
                .any(|e| e.block_hash == *block_hash && e.sig == *sig)
            {
                seed_row.push(SeedCarrierEntry {
                    height,
                    block_hash: block_hash.clone(),
                    sig: sig.clone(),
                });
                *seed_dirty = true;
            }
            let (row, dirty) = match sig_rows.entry(sig.clone()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    entry.insert((self.carriers.get_one(sig)?.unwrap_or_default(), false))
                }
            };
            if !row.iter().any(|e| e.block_hash == *block_hash) {
                row.push(CarrierEntry {
                    height,
                    block_hash: block_hash.clone(),
                });
                *dirty = true;
            }
        }
        Ok(CarrierRows {
            seeds: seed_rows
                .into_iter()
                .filter_map(|(seed, (row, dirty))| dirty.then_some((seed, row)))
                .collect(),
            sigs: sig_rows
                .into_iter()
                .filter_map(|(sig, (row, dirty))| dirty.then_some((sig, row)))
                .collect(),
        })
    }

    pub fn encode_rows(&self, rows: CarrierRows) -> Result<EncodedCarrierRows, KvStoreError> {
        Ok(EncodedCarrierRows {
            seeds: rows
                .seeds
                .iter()
                .map(|(seed, row)| {
                    Ok((
                        self.seed_carriers.encode_key(seed)?,
                        self.seed_carriers.encode_value(row)?,
                    ))
                })
                .collect::<Result<_, KvStoreError>>()?,
            sigs: rows
                .sigs
                .iter()
                .map(|(sig, row)| {
                    Ok((
                        self.carriers.encode_key(sig)?,
                        self.carriers.encode_value(row)?,
                    ))
                })
                .collect::<Result<_, KvStoreError>>()?,
        })
    }

    /// True when the index holds NO carrier of another sig with this seed.
    /// Sound as an absence proof only when the caller's window starts at or
    /// above both the seed watermark and the prune cutoff.
    pub fn seed_proves_unshared(&self, seed: &[u8], sig: &[u8]) -> Result<bool, KvStoreError> {
        Ok(self.other_seed_carrier(seed, sig)?.is_none())
    }

    /// The sig of an indexed carrier with this seed other than `sig`.
    pub fn other_seed_carrier(
        &self,
        seed: &[u8],
        sig: &[u8],
    ) -> Result<Option<ByteString>, KvStoreError> {
        Ok(self
            .seed_carriers
            .get_one(&seed.to_vec())?
            .and_then(|row| row.into_iter().find(|e| e.sig != sig).map(|e| e.sig)))
    }

    pub fn seed_watermark(&self) -> Result<Option<i64>, KvStoreError> {
        self.meta.get_one(&Self::SEED_WATERMARK_KEY.to_string())
    }

    /// True when the index holds NO carrier for the sig. Sound as an
    /// absence proof only when the caller's scan window starts at or
    /// above both the watermark and the prune cutoff.
    pub fn proves_absence(&self, sig: &[u8]) -> Result<bool, KvStoreError> {
        Ok(self
            .carriers
            .get_one(&sig.to_vec())?
            .is_none_or(|row| row.is_empty()))
    }

    pub fn watermark(&self) -> Result<Option<i64>, KvStoreError> {
        self.meta.get_one(&Self::WATERMARK_KEY.to_string())
    }

    /// The highest cutoff any prune walk has started with. Rows below it
    /// may be gone; rows at or above it are all present.
    pub fn prune_cutoff(&self) -> Result<Option<i64>, KvStoreError> {
        self.meta.get_one(&Self::PRUNE_CUTOFF_KEY.to_string())
    }

    /// First-boot initialization: records the height since which every
    /// insert routes through the carrier recording, for each table that has
    /// none yet. Returns the effective sig watermark (the stored one on every
    /// later start).
    pub fn set_watermark_if_absent(&self, w: i64) -> Result<i64, KvStoreError> {
        if self.seed_watermark()?.is_none() {
            self.meta.put_one(Self::SEED_WATERMARK_KEY.to_string(), w)?;
        }
        if let Some(existing) = self.watermark()? {
            return Ok(existing);
        }
        self.meta.put_one(Self::WATERMARK_KEY.to_string(), w)?;
        Ok(w)
    }

    /// Drop entries below the cutoff. The cutoff is recorded before any row
    /// is removed, so a reader that sees `prune_cutoff` at or below its scan
    /// start after probing knows the walk removed no row it read. Strided:
    /// the full-table walk runs only when the cutoff advanced by
    /// `PRUNE_STRIDE` since the last completed walk. Returns the number of
    /// sig entries removed; the seed table holds one entry per sig entry.
    pub fn prune_below(&self, cutoff: i64) -> Result<u64, KvStoreError> {
        let last = self
            .meta
            .get_one(&Self::LAST_PRUNE_KEY.to_string())?
            .unwrap_or(i64::MIN);
        if last != i64::MIN && cutoff < last.saturating_add(Self::PRUNE_STRIDE) {
            return Ok(0);
        }
        if self
            .prune_cutoff()?
            .is_none_or(|recorded| recorded < cutoff)
        {
            self.meta
                .put_one(Self::PRUNE_CUTOFF_KEY.to_string(), cutoff)?;
        }
        let mut removed: u64 = 0;
        let mut emptied: Vec<ByteString> = Vec::new();
        let mut trimmed: Vec<(ByteString, Vec<CarrierEntry>)> = Vec::new();
        for (sig, row) in self.carriers.to_map()? {
            let kept: Vec<CarrierEntry> =
                row.iter().filter(|e| e.height >= cutoff).cloned().collect();
            if kept.len() == row.len() {
                continue;
            }
            removed += (row.len() - kept.len()) as u64;
            if kept.is_empty() {
                emptied.push(sig);
            } else {
                trimmed.push((sig, kept));
            }
        }
        for chunk in emptied.chunks(Self::PRUNE_WRITE_CHUNK) {
            self.carriers.delete(chunk.to_vec())?;
        }
        for chunk in trimmed.chunks(Self::PRUNE_WRITE_CHUNK) {
            self.carriers.put(chunk.to_vec())?;
        }
        let mut emptied_seeds: Vec<ByteString> = Vec::new();
        let mut trimmed_seeds: Vec<(ByteString, Vec<SeedCarrierEntry>)> = Vec::new();
        for (seed, row) in self.seed_carriers.to_map()? {
            let kept: Vec<SeedCarrierEntry> =
                row.iter().filter(|e| e.height >= cutoff).cloned().collect();
            if kept.len() == row.len() {
                continue;
            }
            if kept.is_empty() {
                emptied_seeds.push(seed);
            } else {
                trimmed_seeds.push((seed, kept));
            }
        }
        for chunk in emptied_seeds.chunks(Self::PRUNE_WRITE_CHUNK) {
            self.seed_carriers.delete(chunk.to_vec())?;
        }
        for chunk in trimmed_seeds.chunks(Self::PRUNE_WRITE_CHUNK) {
            self.seed_carriers.put(chunk.to_vec())?;
        }
        self.meta
            .put_one(Self::LAST_PRUNE_KEY.to_string(), cutoff)?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl CarrierIndex {
        /// A carrier whose deploy has a name seed of its own.
        fn record_sig_once(
            &self,
            sig: &[u8],
            height: i64,
            block_hash: ByteString,
        ) -> Result<(), KvStoreError> {
            self.record_once(sig, sig, height, block_hash)
        }
    }

    #[test]
    fn a_seed_carried_by_another_sig_is_not_proven_unshared() {
        let index = CarrierIndex::in_memory();
        assert!(index.seed_proves_unshared(b"seed", b"a").expect("probe"));
        index
            .record_once(b"a", b"seed", 5, vec![1; 32])
            .expect("record");
        assert!(index.seed_proves_unshared(b"seed", b"a").expect("probe"));
        assert!(!index.seed_proves_unshared(b"seed", b"b").expect("probe"));
        index
            .record_once(b"a", b"seed", 5, vec![1; 32])
            .expect("re-record");
        let row = index
            .seed_carriers
            .get_one(&b"seed".to_vec())
            .expect("read")
            .expect("row");
        assert_eq!(row.len(), 1, "redelivery must not duplicate");
    }

    #[test]
    fn the_seed_watermark_is_set_once_and_alongside_an_older_sig_watermark() {
        let index = CarrierIndex::in_memory();
        index
            .meta
            .put_one(CarrierIndex::WATERMARK_KEY.to_string(), 3)
            .expect("an older database's sig watermark");
        assert_eq!(index.set_watermark_if_absent(40).expect("set"), 3);
        assert_eq!(index.seed_watermark().expect("read"), Some(40));
        assert_eq!(index.set_watermark_if_absent(90).expect("re-set"), 3);
        assert_eq!(index.seed_watermark().expect("read"), Some(40));
    }

    #[test]
    fn prune_drops_seed_carriers_below_the_cutoff() {
        let index = CarrierIndex::in_memory();
        index
            .record_once(b"a", b"seed", 10, vec![1; 32])
            .expect("record");
        index
            .record_once(b"b", b"seed", 500, vec![2; 32])
            .expect("record");
        index.prune_below(400).expect("prune");
        assert!(index.seed_proves_unshared(b"seed", b"b").expect("probe"));
        assert!(!index.seed_proves_unshared(b"seed", b"a").expect("probe"));
    }

    #[test]
    fn record_is_idempotent_per_block_and_absence_flips_on_first_carrier() {
        let index = CarrierIndex::in_memory();
        assert!(index.proves_absence(b"sig").expect("probe"));
        index
            .record_sig_once(b"sig", 5, vec![1; 32])
            .expect("record");
        index
            .record_sig_once(b"sig", 5, vec![1; 32])
            .expect("re-record");
        assert!(!index.proves_absence(b"sig").expect("probe"));
        let row = index
            .carriers
            .get_one(&b"sig".to_vec())
            .expect("read")
            .expect("row");
        assert_eq!(row.len(), 1, "redelivery must not duplicate");
    }

    #[test]
    fn watermark_is_write_once() {
        let index = CarrierIndex::in_memory();
        assert_eq!(index.watermark().expect("read"), None);
        assert_eq!(index.set_watermark_if_absent(7).expect("set"), 7);
        assert_eq!(index.set_watermark_if_absent(99).expect("re-set"), 7);
        assert_eq!(index.watermark().expect("read"), Some(7));
    }

    #[derive(Clone)]
    struct WriteCountingStore {
        inner: InMemoryKeyValueStore,
        writes: Arc<std::sync::atomic::AtomicUsize>,
        largest_batch: Arc<std::sync::atomic::AtomicUsize>,
        fail_puts: Arc<std::sync::atomic::AtomicBool>,
    }

    impl KeyValueStore for WriteCountingStore {
        fn as_any(&self) -> &dyn std::any::Any { self }

        fn get(
            &self,
            keys: &Vec<shared::rust::ByteBuffer>,
        ) -> Result<Vec<Option<shared::rust::ByteBuffer>>, KvStoreError> {
            self.inner.get(keys)
        }

        fn put(
            &self,
            kv_pairs: Vec<(shared::rust::ByteBuffer, shared::rust::ByteBuffer)>,
        ) -> Result<(), KvStoreError> {
            if self.fail_puts.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(KvStoreError::IoError("injected put failure".to_string()));
            }
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.largest_batch
                .fetch_max(kv_pairs.len(), std::sync::atomic::Ordering::SeqCst);
            self.inner.put(kv_pairs)
        }

        fn put_one_if_absent(
            &self,
            key: shared::rust::ByteBuffer,
            value: shared::rust::ByteBuffer,
        ) -> Result<bool, KvStoreError> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.put_one_if_absent(key, value)
        }

        fn delete_if_value(&self, key: &Vec<u8>, expected: &Vec<u8>) -> Result<bool, KvStoreError> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.delete_if_value(key, expected)
        }

        fn delete(&self, keys: Vec<shared::rust::ByteBuffer>) -> Result<usize, KvStoreError> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.largest_batch
                .fetch_max(keys.len(), std::sync::atomic::Ordering::SeqCst);
            self.inner.delete(keys)
        }

        fn iterate(
            &self,
            f: fn(shared::rust::ByteBuffer, shared::rust::ByteBuffer),
        ) -> Result<(), KvStoreError> {
            self.inner.iterate(f)
        }

        fn iterate_while(
            &self,
            f: &mut dyn FnMut(
                shared::rust::ByteBuffer,
                shared::rust::ByteBuffer,
            ) -> Result<bool, KvStoreError>,
        ) -> Result<(), KvStoreError> {
            self.inner.iterate_while(f)
        }

        fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

        fn to_map(
            &self,
        ) -> Result<
            std::collections::BTreeMap<shared::rust::ByteBuffer, shared::rust::ByteBuffer>,
            KvStoreError,
        > {
            self.inner.to_map()
        }

        fn print_store(&self) -> Result<(), KvStoreError> { self.inner.print_store() }

        fn non_empty(&self) -> Result<bool, KvStoreError> { self.inner.non_empty() }

        fn size_bytes(&self) -> usize { self.inner.size_bytes() }
    }

    fn counting_store(writes: &Arc<std::sync::atomic::AtomicUsize>) -> WriteCountingStore {
        WriteCountingStore {
            inner: InMemoryKeyValueStore::new(),
            writes: writes.clone(),
            largest_batch: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            fail_puts: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn block_deploys(count: u8) -> Vec<(ByteString, ByteString)> {
        (0..count)
            .map(|i| (vec![b's', i], vec![b'n', i % 3]))
            .collect()
    }

    #[test]
    fn a_block_records_its_carriers_in_one_write_for_each_table() {
        let carrier_writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seed_writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let index = CarrierIndex::new(
            Arc::new(counting_store(&carrier_writes)),
            Arc::new(counting_store(&seed_writes)),
            Arc::new(InMemoryKeyValueStore::new()),
        );
        let deploys = block_deploys(20);

        index
            .record_block(7, &vec![9; 32], &deploys)
            .expect("record block");

        assert_eq!(carrier_writes.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(seed_writes.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn a_redelivered_block_writes_nothing() {
        let carrier_writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seed_writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let index = CarrierIndex::new(
            Arc::new(counting_store(&carrier_writes)),
            Arc::new(counting_store(&seed_writes)),
            Arc::new(InMemoryKeyValueStore::new()),
        );
        let deploys = block_deploys(20);
        index
            .record_block(7, &vec![9; 32], &deploys)
            .expect("record block");
        carrier_writes.store(0, std::sync::atomic::Ordering::SeqCst);
        seed_writes.store(0, std::sync::atomic::Ordering::SeqCst);

        index
            .record_block(7, &vec![9; 32], &deploys)
            .expect("redeliver block");

        assert_eq!(carrier_writes.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(seed_writes.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    fn pre_change_record_once(
        index: &CarrierIndex,
        sig: &[u8],
        seed: &[u8],
        height: i64,
        block_hash: ByteString,
    ) -> Result<(), KvStoreError> {
        let mut seed_row = index
            .seed_carriers
            .get_one(&seed.to_vec())?
            .unwrap_or_default();
        if !seed_row
            .iter()
            .any(|e| e.block_hash == block_hash && e.sig == sig)
        {
            seed_row.push(SeedCarrierEntry {
                height,
                block_hash: block_hash.clone(),
                sig: sig.to_vec(),
            });
            index.seed_carriers.put_one(seed.to_vec(), seed_row)?;
        }
        let mut row = index.carriers.get_one(&sig.to_vec())?.unwrap_or_default();
        if row.iter().any(|e| e.block_hash == block_hash) {
            return Ok(());
        }
        row.push(CarrierEntry { height, block_hash });
        index.carriers.put_one(sig.to_vec(), row)
    }

    fn blocks_with_repeats() -> Vec<(i64, ByteString, Vec<(ByteString, ByteString)>)> {
        let mut with_duplicate = block_deploys(20);
        with_duplicate.push(with_duplicate[4].clone());
        vec![
            (7, vec![9; 32], with_duplicate),
            (8, vec![8; 32], block_deploys(12)),
            (7, vec![9; 32], block_deploys(20)),
        ]
    }

    #[test]
    fn a_block_record_matches_the_pre_change_per_deploy_writer() {
        let batched = CarrierIndex::in_memory();
        let reference = CarrierIndex::in_memory();
        for (height, block, deploys) in blocks_with_repeats() {
            batched
                .record_block(height, &block, &deploys)
                .expect("record block");
            for (sig, seed) in &deploys {
                pre_change_record_once(&reference, sig, seed, height, block.clone())
                    .expect("record deploy");
            }
        }

        assert_eq!(
            batched.carriers.to_map().expect("read"),
            reference.carriers.to_map().expect("read")
        );
        assert_eq!(
            batched.seed_carriers.to_map().expect("read"),
            reference.seed_carriers.to_map().expect("read")
        );
    }

    #[test]
    fn a_block_record_stores_one_entry_for_each_carrier() {
        let index = CarrierIndex::in_memory();
        for (height, block, deploys) in blocks_with_repeats() {
            index
                .record_block(height, &block, &deploys)
                .expect("record block");
        }

        let carriers = |sig: &[u8]| {
            index
                .carriers
                .get_one(&sig.to_vec())
                .expect("read")
                .unwrap_or_default()
        };
        assert_eq!(carriers(&[b's', 4]), vec![
            CarrierEntry {
                height: 7,
                block_hash: vec![9; 32],
            },
            CarrierEntry {
                height: 8,
                block_hash: vec![8; 32],
            },
        ]);
        assert_eq!(carriers(&[b's', 15]), vec![CarrierEntry {
            height: 7,
            block_hash: vec![9; 32],
        }]);
        let seed_row = index
            .seed_carriers
            .get_one(&vec![b'n', 0])
            .expect("read")
            .expect("row");
        let mut stored: Vec<(i64, ByteString)> =
            seed_row.into_iter().map(|e| (e.height, e.sig)).collect();
        stored.sort();
        let mut expected: Vec<(i64, ByteString)> = (0u8..20)
            .filter(|i| i % 3 == 0)
            .map(|i| (7, vec![b's', i]))
            .chain((0u8..12).filter(|i| i % 3 == 0).map(|i| (8, vec![b's', i])))
            .collect();
        expected.sort();
        assert_eq!(stored, expected);
    }

    #[test]
    fn a_prune_walk_writes_the_carrier_table_in_a_bounded_number_of_batches() {
        let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let carriers = WriteCountingStore {
            inner: InMemoryKeyValueStore::new(),
            writes: writes.clone(),
            largest_batch: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            fail_puts: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let index = CarrierIndex::new(
            Arc::new(carriers),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        );
        for i in 0u32..200 {
            let sig = format!("old-{i}").into_bytes();
            index
                .record_sig_once(&sig, 10, vec![1; 32])
                .expect("record");
            let sig = format!("mixed-{i}").into_bytes();
            index
                .record_sig_once(&sig, 10, vec![2; 32])
                .expect("record");
            index
                .record_sig_once(&sig, 500, vec![3; 32])
                .expect("record");
        }
        writes.store(0, std::sync::atomic::Ordering::SeqCst);

        let removed = index.prune_below(400).expect("prune");

        assert_eq!(removed, 400);
        assert!(
            writes.load(std::sync::atomic::Ordering::SeqCst) <= 2,
            "a prune walk must not commit once for each changed row"
        );
        assert!(index.proves_absence(b"old-7").expect("probe"));
        assert!(!index.proves_absence(b"mixed-7").expect("probe"));
    }

    #[test]
    fn a_prune_walk_writes_no_batch_larger_than_the_write_chunk() {
        let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let largest_batch = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let carriers = WriteCountingStore {
            inner: InMemoryKeyValueStore::new(),
            writes: writes.clone(),
            largest_batch: largest_batch.clone(),
            fail_puts: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let index = CarrierIndex::new(
            Arc::new(carriers),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        );
        let rows = 2 * CarrierIndex::PRUNE_WRITE_CHUNK + 1;
        for i in 0..rows {
            let sig = format!("old-{i}").into_bytes();
            index
                .record_sig_once(&sig, 10, vec![1; 32])
                .expect("record");
        }
        largest_batch.store(0, std::sync::atomic::Ordering::SeqCst);
        writes.store(0, std::sync::atomic::Ordering::SeqCst);

        let removed = index.prune_below(400).expect("prune");

        assert_eq!(removed, rows as u64);
        assert!(
            largest_batch.load(std::sync::atomic::Ordering::SeqCst)
                <= CarrierIndex::PRUNE_WRITE_CHUNK
        );
        assert_eq!(writes.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert!(index
            .proves_absence(format!("old-{}", rows - 1).as_bytes())
            .expect("probe"));
    }

    #[test]
    fn a_prune_that_fails_part_way_is_finished_by_the_next_walk() {
        let fail_puts = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let carriers = WriteCountingStore {
            inner: InMemoryKeyValueStore::new(),
            writes: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            largest_batch: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            fail_puts: fail_puts.clone(),
        };
        let index = CarrierIndex::new(
            Arc::new(carriers),
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        );
        for i in 0u32..50 {
            index
                .record_sig_once(format!("old-{i}").as_bytes(), 10, vec![1; 32])
                .expect("record");
            let mixed = format!("mixed-{i}").into_bytes();
            index
                .record_sig_once(&mixed, 10, vec![2; 32])
                .expect("record");
            index
                .record_sig_once(&mixed, 500, vec![3; 32])
                .expect("record");
        }

        fail_puts.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(index.prune_below(400).is_err());
        fail_puts.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            index.prune_cutoff().expect("cutoff"),
            Some(400),
            "a walk that removed rows and then failed has recorded its cutoff"
        );

        let removed = index.prune_below(400).expect("re-run");

        assert_eq!(
            removed, 50,
            "the re-run trims the rows the failed walk left"
        );
        for i in 0u32..50 {
            assert!(index
                .proves_absence(format!("old-{i}").as_bytes())
                .expect("probe"));
            let row = index
                .carriers
                .get_one(&format!("mixed-{i}").into_bytes())
                .expect("read")
                .expect("row");
            assert_eq!(row, vec![CarrierEntry {
                height: 500,
                block_hash: vec![3; 32]
            }]);
        }
        assert_eq!(
            index.prune_below(401).expect("inside stride"),
            0,
            "a completed walk records its cutoff"
        );
    }

    #[test]
    fn prune_drops_below_cutoff_and_strides() {
        let index = CarrierIndex::in_memory();
        index
            .record_sig_once(b"old", 10, vec![1; 32])
            .expect("record");
        index
            .record_sig_once(b"mixed", 10, vec![2; 32])
            .expect("record");
        index
            .record_sig_once(b"mixed", 500, vec![3; 32])
            .expect("record");
        index
            .record_sig_once(b"new", 500, vec![4; 32])
            .expect("record");

        let removed = index.prune_below(400).expect("prune");
        assert_eq!(removed, 2);
        assert!(
            index.proves_absence(b"old").expect("probe"),
            "empty row deleted"
        );
        assert!(!index.proves_absence(b"mixed").expect("probe"));
        assert!(!index.proves_absence(b"new").expect("probe"));

        index
            .record_sig_once(b"late", 401, vec![5; 32])
            .expect("record");
        let removed = index.prune_below(402).expect("prune inside stride");
        assert_eq!(removed, 0, "a cutoff inside the stride does not walk");
        let removed = index.prune_below(400 + 64).expect("prune at stride");
        assert_eq!(removed, 1, "the stride boundary walks again");
    }
}
