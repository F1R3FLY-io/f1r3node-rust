use std::collections::{HashMap, HashSet, VecDeque};

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, KeyValueDagRepresentation,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, ExecutionEntry};
use prost::bytes::Bytes;

use super::block_record::BlockRecord;
use super::body::V6Records;
use super::conservation::{index_rows, partial_index_row};
use super::core::record_statuses;
use super::engine::{open_canonical_store, unreadable_envelopes};
use super::record::{ExecutionRecord, VoidReason};
use super::store::{ImportedPosition, RecordStore};
use crate::rust::errors::CasperError;

pub struct RestoredWindow {
    pub lowest_height: i64,
    pub covered_from: i64,
    pub deploy_lifespan: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Import {
    AlreadyExecuted,
    Imported { positions: usize, contiguous: bool },
}

struct Member {
    number: i64,
    parents: Vec<BlockHash>,
}

fn refused(detail: String) -> CasperError {
    CasperError::RuntimeError(format!("v6 checkpoint import: {detail}"))
}

fn name(hash: &BlockHash) -> String { PrettyPrinter::build_string_bytes(hash) }

fn history_of(
    approved: &BlockHash,
    lowest_height: i64,
    dag: &KeyValueDagRepresentation,
) -> Result<HashMap<BlockHash, Member>, CasperError> {
    let mut history = HashMap::new();
    let mut queue = VecDeque::from([approved.clone()]);
    while let Some(hash) = queue.pop_front() {
        if history.contains_key(&hash) {
            continue;
        }
        let Some(metadata) = dag.lookup(&hash)? else {
            continue;
        };
        if metadata.block_number < lowest_height {
            continue;
        }
        queue.extend(metadata.parents.iter().cloned());
        history.insert(hash, Member {
            number: metadata.block_number,
            parents: metadata.parents,
        });
    }
    Ok(history)
}

fn with_ancestors(
    roots: impl Iterator<Item = BlockHash>,
    history: &HashMap<BlockHash, Member>,
) -> HashSet<BlockHash> {
    let mut reached = HashSet::with_capacity(history.len());
    let mut queue: VecDeque<BlockHash> = roots.collect();
    while let Some(hash) = queue.pop_front() {
        let Some(member) = history.get(&hash) else {
            continue;
        };
        if reached.insert(hash) {
            queue.extend(member.parents.iter().cloned());
        }
    }
    reached
}

struct Citers<'a> {
    blocks: &'a KeyValueBlockStore,
    last: Option<(BlockHash, Vec<BlockRecord>)>,
}

impl Citers<'_> {
    fn records(&mut self, citer: &BlockHash) -> Result<&[BlockRecord], CasperError> {
        if self.last.as_ref().is_none_or(|(held, _)| held != citer) {
            let block = self
                .blocks
                .get(citer)?
                .ok_or_else(|| refused(format!("the citing block {} is not held", name(citer))))?;
            let records = match &block.body.v6 {
                Some(body) => body.decode_records::<BlockRecord>().map_err(refused)?,
                None => Vec::new(),
            };
            self.last = Some((citer.clone(), records));
        }
        Ok(self
            .last
            .as_ref()
            .map_or(&[][..], |(_, records)| records.as_slice()))
    }
}

pub fn import_checkpoint(
    approved: &BlockMessage,
    entries: &HashMap<BlockHash, ExecutionEntry>,
    window: &RestoredWindow,
    block_store: &KeyValueBlockStore,
    dag_storage: &BlockDagKeyValueStorage,
) -> Result<Import, CasperError> {
    let attestation = approved
        .body
        .v6
        .as_ref()
        .and_then(|body| body.attestation.as_ref())
        .ok_or_else(|| refused("the approved block has no attestation".into()))?;
    let checkpoint = &attestation.block_hash;
    let opened = open_canonical_store(approved, block_store, dag_storage)?;
    let mut store = opened.store;
    if RecordStore::<BlockRecord>::executed(&store, checkpoint).is_some() {
        return Ok(Import::AlreadyExecuted);
    }

    let dag = dag_storage.get_representation()?;
    let history = history_of(&approved.block_hash, window.lowest_height, &dag)?;
    if !history.contains_key(checkpoint) {
        return Err(refused(format!(
            "the attested block {} is below the restored blocks, which start at height {}; a \
             later approved block is needed",
            name(checkpoint),
            window.lowest_height
        )));
    }
    let end = entries
        .get(checkpoint)
        .filter(|entry| !entry.citer_hash.is_empty())
        .ok_or_else(|| {
            refused(format!(
                "the bootstrap sent no execution of the attested block {}",
                name(checkpoint)
            ))
        })?;
    if end.root != attestation.root {
        return Err(refused(format!(
            "the bootstrap's root for {} is not the attested root",
            name(checkpoint)
        )));
    }

    let mut executed: Vec<&ExecutionEntry> = history
        .iter()
        .filter(|(_, member)| member.number > 0)
        .filter_map(|(hash, _)| entries.get(hash))
        .filter(|entry| !entry.citer_hash.is_empty() && entry.position <= end.position)
        .collect();
    executed.sort_by_key(|entry| entry.position);
    if let Some(pair) = executed
        .windows(2)
        .find(|pair| pair[0].position == pair[1].position)
    {
        return Err(refused(format!(
            "{} and {} have the same position",
            name(&pair[0].block_hash),
            name(&pair[1].block_hash)
        )));
    }
    let claimed: HashSet<&BlockHash> = executed.iter().map(|entry| &entry.block_hash).collect();
    let settled = with_ancestors(claimed.iter().map(|hash| (*hash).clone()), &history);
    let known = |hash: &BlockHash| {
        claimed.contains(hash) || history.get(hash).is_some_and(|member| member.number == 0)
    };

    let mut statuses_from: Option<i64> = None;
    for (hash, member) in &history {
        if known(hash) {
            continue;
        }
        if settled.contains(hash) {
            if member.number >= window.covered_from {
                return Err(refused(format!(
                    "the bootstrap sent no execution of {}, an ancestor of an executed block",
                    name(hash)
                )));
            }
            continue;
        }
        if !entries.contains_key(hash) {
            return Err(refused(format!(
                "the bootstrap did not answer for {}",
                name(hash)
            )));
        }
        if let Some(parent) = member.parents.iter().find(|parent| {
            !known(parent) && (settled.contains(*parent) || !history.contains_key(*parent))
        }) {
            return Err(refused(format!(
                "the parent {} of the block {}, which is not executed, has no known execution",
                name(parent),
                name(hash)
            )));
        }
        let block = block_store
            .get(hash)?
            .ok_or_else(|| refused(format!("the block {} is not held", name(hash))))?;
        for deploy in &block.body.deploys {
            let earliest_run = deploy
                .deploy
                .data
                .valid_after_block_number
                .max(member.number - window.deploy_lifespan)
                + 1;
            statuses_from =
                Some(statuses_from.map_or(earliest_run, |earliest| earliest.min(earliest_run)));
        }
    }
    if let Some(earliest_run) = statuses_from {
        if window.covered_from > earliest_run.max(1) {
            return Err(refused(format!(
                "a deploy that is not executed may have run from height {earliest_run}, but the \
                 held blocks start at height {}; a later approved block is needed",
                window.covered_from
            )));
        }
    }

    let first_missing = RecordStore::<BlockRecord>::canonical_len(&store) as u64;
    let contiguous = (first_missing..=end.position).count()
        == executed
            .iter()
            .filter(|entry| entry.position >= first_missing)
            .count();
    let mut citers = Citers {
        blocks: block_store,
        last: None,
    };
    let mut positions = Vec::with_capacity(executed.len());
    let mut settlements = Vec::new();
    let mut previous: Option<(u64, Bytes)> = None;
    for entry in executed {
        let target = &entry.block_hash;
        let position = usize::try_from(entry.position)
            .map_err(|_| refused(format!("the position of {} is too large", name(target))))?;
        let stored_root = RecordStore::<BlockRecord>::executed(&store, target);
        let stored_block = RecordStore::<BlockRecord>::canonical_at(&store, position);
        if stored_root.as_ref().is_some_and(|root| *root != entry.root)
            || stored_block.as_ref().is_some_and(|block| block != target)
        {
            return Err(refused(format!(
                "this node's stored execution disagrees with the bootstrap at {}",
                name(target)
            )));
        }
        let before = match &previous {
            Some((last, root)) if last + 1 == entry.position => Some(root.clone()),
            _ => position
                .checked_sub(1)
                .and_then(|index| RecordStore::<BlockRecord>::canonical_at(&store, index))
                .and_then(|block| RecordStore::<BlockRecord>::executed(&store, &block)),
        };
        let record = citers
            .records(&entry.citer_hash)?
            .iter()
            .find(|record| {
                record.target() == target
                    && *record.post_root() == entry.root
                    && before.as_ref().is_none_or(|root| record.pre_root() == root)
            })
            .ok_or_else(|| {
                refused(format!(
                    "{} carries no record that takes the canonical state to {} at {}",
                    name(&entry.citer_hash),
                    hex::encode(&entry.root),
                    name(target)
                ))
            })?;
        let block = block_store
            .get(target)?
            .ok_or_else(|| refused(format!("the block {} is not held", name(target))))?;
        if !record.envelope_ids().iter().eq(block
            .body
            .deploys
            .iter()
            .map(|deploy| &deploy.deploy.sig))
        {
            return Err(refused(format!(
                "the record of {} does not name its deploys",
                name(target)
            )));
        }
        let unreadable = match record.void_reason() {
            Some(VoidReason::UnreadableTerms) => unreadable_envelopes(&block),
            _ => Vec::new(),
        };
        positions.push(ImportedPosition {
            position,
            target: target.clone(),
            root: entry.root.clone(),
            citer: entry.citer_hash.clone(),
            statuses: record_statuses(
                record,
                block.body.state.block_number,
                entry.position,
                &unreadable,
            ),
        });
        if contiguous && record.void_reason().is_none() {
            if let Some(settlement) = record.settlement() {
                settlements.push((block, settlement.clone()));
            }
        }
        previous = Some((entry.position, entry.root.clone()));
    }
    let rows = if contiguous {
        index_rows(
            settlements
                .iter()
                .map(|(block, settlement)| (block, settlement)),
        )
    } else {
        vec![partial_index_row()]
    };
    let imported = positions.len();
    store.import(positions, rows)?;
    Ok(Import::Imported {
        positions: imported,
        contiguous,
    })
}
