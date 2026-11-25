use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::{Debug, Display};
use std::hash::Hash;
use std::sync::Arc;

use shared::rust::store::key_value_store::KvStoreError;

use crate::rspace::errors::{AuthorityBackendMismatch, HistoryError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::hash_from_hashes;
use crate::rspace::history::history_reader::{HistoryReader, HistoryReaderBase};
use crate::rspace::hot_store::HotStoreState;
use crate::rspace::hot_store_trie_action::{
    HotStoreTrieAction, TrieDeleteAction, TrieInsertAction,
};
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::persistence::{
    ClosureError, DurablePublishedCoreV1, DurableStateRootV1, DurableViewReaderV1, SemanticProfile,
};
use crate::rspace::serializers::cold_store_decode::ColdStoreDecode;
use crate::rspace::serializers::serializers::{
    decode_continuation, decode_datum, encode_continuation_record_into, encode_datum,
    encode_join_record,
};

const PREIMAGE_KEY_LEN: usize = 32;
const ORDERED_GROUP_COUNT_LEN: usize = 4;

type PreimageKeyV1 = [u8; PREIMAGE_KEY_LEN];

type OrderedGroupReadV1<P> = (
    Vec<PreimageKeyV1>,
    Vec<WaitingContinuation<<P as SemanticProfile>::Pattern, <P as SemanticProfile>::Continuation>>,
);

pub(crate) type DurableMergeActionV1<P> = HotStoreTrieAction<
    <P as SemanticProfile>::Channel,
    <P as SemanticProfile>::Pattern,
    <P as SemanticProfile>::Datum,
    <P as SemanticProfile>::Continuation,
>;

pub(crate) type DurableMergeOverlayV1<P> = HotStoreState<
    <P as SemanticProfile>::Channel,
    <P as SemanticProfile>::Pattern,
    <P as SemanticProfile>::Datum,
    <P as SemanticProfile>::Continuation,
>;

pub(crate) struct DurableHistoryReaderV1<P: SemanticProfile> {
    published: DurablePublishedCoreV1<P>,
    root: DurableStateRootV1,
    view: Arc<DurableViewReaderV1<P>>,
}

struct DurableViewBaseReaderV1<P: SemanticProfile> {
    view: Arc<DurableViewReaderV1<P>>,
}

fn preimage_key(key: &Blake2b256Hash) -> Option<&PreimageKeyV1> {
    <&PreimageKeyV1>::try_from(key.0.as_slice()).ok()
}

fn index_refusal(lookup: &str, key: &PreimageKeyV1, refusal: &impl Debug) -> HistoryError {
    HistoryError::KvStoreError(KvStoreError::IoError(format!(
        "the preimage index refused the lookup of {lookup} {}: {refusal:?}",
        hex::encode(key)
    )))
}

fn missing_member(bucket: &PreimageKeyV1, member: &PreimageKeyV1) -> HistoryError {
    HistoryError::KvStoreError(KvStoreError::KeyNotFound(format!(
        "the preimage index records an ordered group under bucket {} but holds no entry for its \
         member channel {}",
        hex::encode(bucket),
        hex::encode(member)
    )))
}

fn read_failure<E: Display>(failure: ClosureError<E>) -> HistoryError {
    match failure {
        ClosureError::Format(error) => HistoryError::DecodeError(error.to_string()),
        ClosureError::Store(error) => {
            HistoryError::KvStoreError(KvStoreError::IoError(error.to_string()))
        }
    }
}

fn ordered_group_prefix(members: &[PreimageKeyV1]) -> Vec<u8> {
    let count = u32::try_from(members.len())
        .expect("an ordered group of the preimage index holds fewer than 2^32 channels");
    let hashes = members.as_flattened();
    let mut prefix = Vec::with_capacity(ORDERED_GROUP_COUNT_LEN + hashes.len());
    prefix.extend_from_slice(&count.to_le_bytes());
    prefix.extend_from_slice(hashes);
    prefix
}

fn split_ordered_group_record(record: &[u8]) -> Option<(Vec<PreimageKeyV1>, &[u8])> {
    let (count, rest) = record.split_first_chunk::<ORDERED_GROUP_COUNT_LEN>()?;
    let hashes_len = usize::try_from(u32::from_le_bytes(*count))
        .ok()?
        .checked_mul(PREIMAGE_KEY_LEN)?;
    let (hashes, body) = rest.split_at_checked(hashes_len)?;
    Some((hashes.as_chunks::<PREIMAGE_KEY_LEN>().0.to_vec(), body))
}

fn bucket_of(members: &[PreimageKeyV1]) -> Blake2b256Hash {
    let hashes = members
        .iter()
        .map(|member| Blake2b256Hash::from_bytes(member.to_vec()))
        .collect();
    hash_from_hashes(&hashes)
}

fn duplicate_action() -> HistoryError {
    HistoryError::ActionError("Cannot process duplicate actions on one key.".to_owned())
}

fn missing_preimage(named: &str, key: &[u8]) -> HistoryError {
    HistoryError::MergeError(format!(
        "a merge action names {named} {} without a preimage",
        hex::encode(key)
    ))
}

fn undecodable_record(kind: &str, key: &[u8], error: &impl Display) -> HistoryError {
    HistoryError::DecodeError(format!(
        "a {kind} record of the merge action on {} does not decode: {error}",
        hex::encode(key)
    ))
}

impl<P: SemanticProfile> DurableHistoryReaderV1<P>
where P::Channel: Clone + Eq + Hash
{
    pub(crate) fn merge_overlay(
        &self,
        actions: Vec<DurableMergeActionV1<P>>,
    ) -> Result<DurableMergeOverlayV1<P>, HistoryError> {
        let mut overlay = HotStoreState {
            continuations: HashMap::new(),
            installed_continuations: HashMap::new(),
            data: HashMap::new(),
            joins: HashMap::new(),
            installed_joins: HashMap::new(),
        };
        for action in actions {
            match action {
                HotStoreTrieAction::TrieInsertAction(
                    TrieInsertAction::TrieInsertBinaryProduce(insert),
                ) => self.merge_data(&insert.hash, &insert.data, &mut overlay)?,
                HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteProduce(
                    delete,
                )) => self.merge_data(&delete.hash, &[], &mut overlay)?,
                HotStoreTrieAction::TrieInsertAction(
                    TrieInsertAction::TrieInsertBinaryConsume(insert),
                ) => self.merge_bucket(&insert.hash, &insert.continuations, &mut overlay)?,
                HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteConsume(
                    delete,
                )) => self.merge_bucket(&delete.hash, &[], &mut overlay)?,
                HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryJoins(
                    _,
                )) |
                HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteJoins(_)) => {}
                HotStoreTrieAction::TrieInsertAction(
                    TrieInsertAction::TrieInsertProduce(_) |
                    TrieInsertAction::TrieInsertCanonicalProduce(_) |
                    TrieInsertAction::TrieInsertCanonicalCollection(_) |
                    TrieInsertAction::TrieInsertJoins(_) |
                    TrieInsertAction::TrieInsertConsume(_),
                ) |
                HotStoreTrieAction::TrieDeleteAction(
                    TrieDeleteAction::TrieDeleteCanonicalCollection(_),
                ) => {
                    return Err(HistoryError::BackendMismatch(AuthorityBackendMismatch::History));
                }
            }
        }
        self.derive_join_memberships(&mut overlay)?;
        Ok(overlay)
    }

    fn merge_data(
        &self,
        key: &Blake2b256Hash,
        records: &[Vec<u8>],
        overlay: &mut DurableMergeOverlayV1<P>,
    ) -> Result<(), HistoryError> {
        let Some(channel) = self.channel(key)? else {
            return Err(missing_preimage("the channel hash", &key.0));
        };
        let Entry::Vacant(merged) = overlay.data.entry(channel) else {
            return Err(duplicate_action());
        };
        let mut data = Vec::with_capacity(records.len());
        for record in records {
            data.push(
                decode_datum(record)
                    .map_err(|error| undecodable_record("datum", &key.0, &error))?,
            );
        }
        merged.insert(data);
        Ok(())
    }

    fn merge_bucket(
        &self,
        key: &Blake2b256Hash,
        records: &[Vec<u8>],
        overlay: &mut DurableMergeOverlayV1<P>,
    ) -> Result<(), HistoryError> {
        let Some(bucket) = preimage_key(key) else {
            return Err(missing_preimage("the bucket key", &key.0));
        };
        let registered = self
            .published
            .ordered_group_preimages(bucket)
            .map_err(|refusal| index_refusal("the ordered groups of bucket", bucket, &refusal))?;
        let mut groups: Vec<OrderedGroupReadV1<P>> = Vec::with_capacity(registered.len());
        groups.extend(registered.into_iter().map(|members| (members, Vec::new())));
        for record in records {
            let Some((listed, body)) = split_ordered_group_record(record) else {
                return Err(HistoryError::DecodeError(format!(
                    "a continuation record of the merge action on {} does not begin with an \
                     ordered group",
                    hex::encode(bucket)
                )));
            };
            let continuation = decode_continuation(body)
                .map_err(|error| undecodable_record("continuation", bucket, &error))?;
            match groups.iter_mut().find(|(members, _)| *members == listed) {
                Some((_, continuations)) => continuations.push(continuation),
                None => groups.push((listed, vec![continuation])),
            }
        }
        if groups.is_empty() {
            return Err(missing_preimage("the bucket key", bucket));
        }
        for (members, continuations) in groups {
            if !continuations.is_empty() && bucket_of(&members) != *key {
                return Err(HistoryError::MergeError(format!(
                    "a continuation record of the merge action on {} names an ordered group that \
                     does not hash to that bucket key",
                    hex::encode(bucket)
                )));
            }
            let mut channels = Vec::with_capacity(members.len());
            for member in &members {
                match self.resolved_channel(member)? {
                    Some(channel) => channels.push(channel),
                    None => return Err(missing_preimage("the member channel hash", member)),
                }
            }
            let Entry::Vacant(merged) = overlay.continuations.entry(channels) else {
                return Err(duplicate_action());
            };
            merged.insert(continuations);
        }
        Ok(())
    }

    fn derive_join_memberships(
        &self,
        overlay: &mut DurableMergeOverlayV1<P>,
    ) -> Result<(), HistoryError> {
        let HotStoreState {
            continuations,
            joins,
            ..
        } = overlay;
        for (channels, merged) in continuations.iter() {
            let held = self
                .view
                .try_get_continuations_canonical(channels)
                .map_err(read_failure)?;
            let gains = match (held.is_empty(), merged.is_empty()) {
                (true, false) => true,
                (false, true) => false,
                (true, true) | (false, false) => continue,
            };
            for (position, channel) in channels.iter().enumerate() {
                if channels[..position].contains(channel) {
                    continue;
                }
                let memberships = match joins.entry(channel.clone()) {
                    Entry::Occupied(known) => known.into_mut(),
                    Entry::Vacant(unread) => unread.insert(
                        self.view
                            .try_get_joins_canonical(channel)
                            .map_err(read_failure)?,
                    ),
                };
                match (gains, memberships.iter().position(|join| join == channels)) {
                    (true, None) => memberships.push(channels.clone()),
                    (false, Some(held_at)) => {
                        memberships.swap_remove(held_at);
                    }
                    (true, Some(_)) | (false, None) => {}
                }
            }
        }
        Ok(())
    }
}

impl<P: SemanticProfile> DurableHistoryReaderV1<P>
where P::Channel: Clone
{
    pub(crate) fn new(
        published: DurablePublishedCoreV1<P>,
        root: DurableStateRootV1,
        view: DurableViewReaderV1<P>,
    ) -> Self {
        Self {
            published,
            root,
            view: Arc::new(view),
        }
    }

    fn channel(&self, key: &Blake2b256Hash) -> Result<Option<P::Channel>, HistoryError> {
        match preimage_key(key) {
            Some(hash) => self.resolved_channel(hash),
            None => Ok(None),
        }
    }

    fn resolved_channel(&self, hash: &PreimageKeyV1) -> Result<Option<P::Channel>, HistoryError> {
        match self.published.channel_preimage(hash) {
            Ok(Some(identity)) => match P::Channel::cold_decode(&identity) {
                Ok(channel) => Ok(Some(channel)),
                Err(error) => Err(HistoryError::DecodeError(format!(
                    "the preimage of channel {} does not decode: {error}",
                    hex::encode(hash)
                ))),
            },
            Ok(None) => Ok(None),
            Err(refusal) => Err(index_refusal("channel", hash, &refusal)),
        }
    }

    fn ordered_group_reads(
        &self,
        key: &Blake2b256Hash,
    ) -> Result<Vec<OrderedGroupReadV1<P>>, HistoryError> {
        let Some(bucket) = preimage_key(key) else {
            return Ok(Vec::new());
        };
        let listed = match self.published.ordered_group_preimages(bucket) {
            Ok(listed) => listed,
            Err(refusal) => {
                return Err(index_refusal("the ordered groups of bucket", bucket, &refusal));
            }
        };
        let mut reads = Vec::with_capacity(listed.len());
        for members in listed {
            let mut channels = Vec::with_capacity(members.len());
            for member in &members {
                match self.resolved_channel(member)? {
                    Some(channel) => channels.push(channel),
                    None => return Err(missing_member(bucket, member)),
                }
            }
            let continuations = self
                .view
                .try_get_continuations_canonical(&channels)
                .map_err(read_failure)?;
            reads.push((members, continuations));
        }
        Ok(reads)
    }
}

impl<P: SemanticProfile>
    HistoryReader<Blake2b256Hash, P::Channel, P::Pattern, P::Datum, P::Continuation>
    for DurableHistoryReaderV1<P>
where P::Channel: Clone
{
    fn root(&self) -> Blake2b256Hash { self.root.into() }

    fn get_data_proj(&self, key: &Blake2b256Hash) -> Result<Vec<Datum<P::Datum>>, HistoryError> {
        match self.channel(key)? {
            Some(channel) => self
                .view
                .try_get_data_canonical(&channel)
                .map_err(read_failure),
            None => Ok(Vec::new()),
        }
    }

    fn get_data_proj_binary(&self, key: &Blake2b256Hash) -> Result<Vec<Vec<u8>>, HistoryError> {
        let data = self.get_data_proj(key)?;
        Ok(data.iter().map(encode_datum).collect())
    }

    fn get_continuations_proj(
        &self,
        key: &Blake2b256Hash,
    ) -> Result<Vec<WaitingContinuation<P::Pattern, P::Continuation>>, HistoryError> {
        let reads = self.ordered_group_reads(key)?;
        let count = reads
            .iter()
            .map(|(_, continuations)| continuations.len())
            .sum();
        let mut continuations = Vec::with_capacity(count);
        for (_, read) in reads {
            continuations.extend(read);
        }
        Ok(continuations)
    }

    fn get_continuations_proj_binary(
        &self,
        key: &Blake2b256Hash,
    ) -> Result<Vec<Vec<u8>>, HistoryError> {
        let reads = self.ordered_group_reads(key)?;
        let count = reads
            .iter()
            .map(|(_, continuations)| continuations.len())
            .sum();
        let mut records = Vec::with_capacity(count);
        for (members, continuations) in reads
            .iter()
            .filter(|(_, continuations)| !continuations.is_empty())
        {
            let mut record_buffer = ordered_group_prefix(members);
            let prefix_len = record_buffer.len();
            for continuation in continuations {
                record_buffer.truncate(prefix_len);
                encode_continuation_record_into(continuation, &mut record_buffer);
                records.push(record_buffer.clone());
            }
        }
        Ok(records)
    }

    fn get_joins_proj(&self, key: &Blake2b256Hash) -> Result<Vec<Vec<P::Channel>>, HistoryError> {
        match self.channel(key)? {
            Some(channel) => self
                .view
                .try_get_joins_canonical(&channel)
                .map_err(read_failure),
            None => Ok(Vec::new()),
        }
    }

    fn get_joins_proj_binary(&self, key: &Blake2b256Hash) -> Result<Vec<Vec<u8>>, HistoryError> {
        let joins = self.get_joins_proj(key)?;
        Ok(joins
            .iter()
            .map(|join| encode_join_record(join.as_slice()))
            .collect())
    }

    fn base(
        &self,
    ) -> Box<dyn HistoryReaderBase<P::Channel, P::Pattern, P::Datum, P::Continuation>> {
        Box::new(DurableViewBaseReaderV1 {
            view: Arc::clone(&self.view),
        })
    }

    fn get_data_proj_generic(&self, key: &P::Channel) -> Vec<Datum<P::Datum>> {
        self.view.get_data_canonical(key)
    }

    fn get_continuations_proj_generic(
        &self,
        key: &Vec<P::Channel>,
    ) -> Vec<WaitingContinuation<P::Pattern, P::Continuation>> {
        self.view.get_continuations_canonical(key)
    }

    fn get_joins_proj_generic(&self, key: &P::Channel) -> Vec<Vec<P::Channel>> {
        self.view.get_joins_canonical(key)
    }
}

impl<P: SemanticProfile> HistoryReaderBase<P::Channel, P::Pattern, P::Datum, P::Continuation>
    for DurableViewBaseReaderV1<P>
where P::Channel: Clone
{
    fn get_data_canonical(&self, key: &P::Channel) -> Vec<Datum<P::Datum>> {
        self.view.get_data_canonical(key)
    }

    fn get_continuations_canonical(
        &self,
        key: &[P::Channel],
    ) -> Vec<WaitingContinuation<P::Pattern, P::Continuation>> {
        self.view.get_continuations_canonical(key)
    }

    fn get_joins_canonical(&self, key: &P::Channel) -> Vec<Vec<P::Channel>> {
        self.view.get_joins_canonical(key)
    }
}
