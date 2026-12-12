//! A validator whose restore lost both its latest blocks and its signing
//! record asks its peers which of its blocks they hold; this is that request.

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::dag::recovery_lines::{ChainEnd, Side};
use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Contradiction, LinkedBlock, LyingCommitmentEvidence, RecoveryIntent,
    RecoveryState, Statement,
};
use prost::bytes::Bytes as ByteString;

use crate::rust::errors::CasperError;
use crate::rust::validator_identity::ValidatorIdentity;

/// What the validator signs: every field of the intent and the chain it is
/// for, each length-prefixed, so no intent is valid on another chain.
fn digest(validator: &[u8], recovery_id: &[u8], anchor_hash: &[u8], chain_id: &[u8]) -> Vec<u8> {
    let mut preimage = Vec::new();
    for field in [validator, recovery_id, anchor_hash, chain_id] {
        preimage.extend_from_slice(&(field.len() as u32).to_le_bytes());
        preimage.extend_from_slice(field);
    }
    Blake2b256::hash(preimage)
}

pub fn sign_intent(
    identity: &ValidatorIdentity,
    state: &RecoveryState,
    chain_id: &BlockHash,
) -> RecoveryIntent {
    let validator = identity.public_key.bytes.clone();
    let signature = identity.signature(&digest(
        &validator,
        &state.recovery_id,
        &state.anchor_hash,
        chain_id,
    ));
    RecoveryIntent {
        validator,
        recovery_id: state.recovery_id.clone(),
        anchor_hash: state.anchor_hash.clone(),
        sig: signature.sig,
    }
}

/// The intent this node's validator sends while it recovers on `chain_id`:
/// a restore left `state`, and the signing record names no block of the key
/// there. Once the key signs on the chain again, the record protects it.
pub fn pending_intent(
    identity: &ValidatorIdentity,
    record: &crate::rust::signing_record::SigningRecord,
    state: Option<RecoveryState>,
    chain_id: &BlockHash,
) -> Option<RecoveryIntent> {
    let state = state?;
    record
        .last_signed_on(chain_id)
        .is_none()
        .then(|| sign_intent(identity, &state, chain_id))
}

/// Whether `intent` is signed by its validator for the chain `chain_id`.
pub fn signed_for(intent: &RecoveryIntent, chain_id: &BlockHash) -> bool {
    Secp256k1.verify(
        &digest(
            &intent.validator,
            &intent.recovery_id,
            &intent.anchor_hash,
            chain_id,
        ),
        &intent.sig,
        &intent.validator,
    )
}

/// A recovery commitment's fields.
struct Promise<'a> {
    target: &'a ByteString,
    latest_hash: &'a ByteString,
    latest_seq: i32,
    since_epoch: i64,
}

fn promise(statement: &Statement) -> Option<Promise<'_>> {
    match statement {
        Statement::RecoveryCommitment {
            target,
            latest_hash,
            latest_seq,
            since_epoch,
            ..
        } => Some(Promise {
            target,
            latest_hash,
            latest_seq: *latest_seq,
            since_epoch: *since_epoch,
        }),
        Statement::CommitteeHandoff { .. } | Statement::Recovery { .. } => None,
    }
}

/// The committee a recovery of `own` is weighed against: every member but
/// `own`, whose stake cannot vouch for its own recovery.
fn others_of(
    committee: &[models::rust::casper::protocol::casper_message::Bond],
    own: &[u8],
) -> Vec<models::rust::casper::protocol::casper_message::Bond> {
    committee
        .iter()
        .filter(|bond| bond.validator.as_ref() != own)
        .cloned()
        .collect()
}

/// A block that commits to a validator's recovery, and the block of the
/// validator it names, with its sequence number.
pub struct Committer {
    pub block: BlockMessage,
    pub latest_hash: ByteString,
    pub latest_seq: i32,
}

/// The committers to `own`'s recovery `recovery_id` among `justifications`,
/// in validator order: the cited blocks of other validators that carry a
/// commitment to `own` with that id.
pub fn committers(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    genesis: &BlockHash,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
) -> Result<Vec<Committer>, CasperError> {
    let mut sorted: Vec<_> = justifications.iter().collect();
    sorted.sort_by(|a, b| a.validator.cmp(&b.validator));
    let mut committers = Vec::new();
    for justification in sorted {
        if justification.validator.as_ref() == own || justification.latest_block_hash == *genesis {
            continue;
        }
        let cited = dag.lookup_unsafe(&justification.latest_block_hash)?;
        let commitment = dag
            .recovery_commitments
            .commitments_of(cited.block_number, &justification.latest_block_hash)?
            .into_iter()
            .find_map(|statement| match statement {
                Statement::RecoveryCommitment {
                    target,
                    recovery_id: id,
                    latest_hash,
                    latest_seq,
                    ..
                } if target.as_ref() == own && id == *recovery_id => {
                    Some((latest_hash, latest_seq))
                }
                _ => None,
            });
        let Some((latest_hash, latest_seq)) = commitment else {
            continue;
        };
        let block = block_store
            .get(&justification.latest_block_hash)?
            .ok_or_else(|| {
                CasperError::BlockNotHeld(
                    justification.latest_block_hash.clone(),
                    shared::rust::store::key_value_store::MissingBlockContext::new(
                        "recovery committer block",
                    ),
                )
            })?;
        committers.push(Committer {
            block,
            latest_hash,
            latest_seq,
        });
    }
    Ok(committers)
}

/// Why `block`'s recovery is invalid, if it carries one. Its committers are
/// the senders of the blocks it cites that carry a commitment to its sender
/// with its recovery id. They must hold a quorum of its bonds, the sender
/// left out, weighed as finality weighs stake. It continues above the
/// highest block they committed to, which every other committed block is
/// at or below in the sender's chain, and no two name different blocks at
/// one sequence number. A validator recovers at most once an epoch.
pub fn recovery_fault(
    block: &BlockMessage,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    genesis: &crate::rust::committee_handoff::Genesis,
    threshold: crate::rust::safety::clique_oracle::FtThreshold,
    epoch_length: i32,
) -> Result<Option<&'static str>, CasperError> {
    let recoveries: Vec<&Statement> = block
        .body
        .statements
        .iter()
        .filter(|statement| matches!(statement, Statement::Recovery { .. }))
        .collect();
    let Some(Statement::Recovery {
        recovery_id,
        recovered_to,
        unheard,
    }) = recoveries.first().copied()
    else {
        return Ok(None);
    };
    if recoveries.len() > 1 {
        return Ok(Some("it carries two recoveries"));
    }

    let found = committers(
        &block.sender,
        recovery_id,
        &block.justifications,
        &genesis.hash,
        dag,
        block_store,
    )?;
    let signed: Vec<_> = found
        .iter()
        .map(|committer| crate::rust::util::proto_util::block_commitment(&committer.block))
        .collect();
    let committed: Vec<(ByteString, i32)> = found
        .into_iter()
        .map(|committer| (committer.latest_hash, committer.latest_seq))
        .collect();
    let committee = others_of(&block.body.state.bonds, &block.sender);
    if crate::rust::committee_handoff::heard_quorum(
        &signed, unheard, &committee, genesis, threshold,
    )
    .is_err()
    {
        return Ok(Some("its committers do not hold a quorum"));
    }

    let named: Vec<&(ByteString, i32)> = committed
        .iter()
        .filter(|(hash, _)| !hash.is_empty())
        .collect();
    if named
        .iter()
        .any(|(hash, seq)| named.iter().any(|(other, at)| at == seq && other != hash))
    {
        return Ok(Some(
            "its committers name two blocks of the validator at one sequence number",
        ));
    }
    let highest = named.into_iter().max_by_key(|(_, seq)| *seq);
    let expected: ByteString = highest.map_or_else(ByteString::new, |(hash, _)| hash.clone());
    if *recovered_to != expected {
        return Ok(Some(
            "it does not continue above the highest committed block",
        ));
    }
    let own_latest = cited_latest(block, &block.sender, dag)?;
    if own_latest.as_ref().map(|(hash, _)| hash)
        != (!recovered_to.is_empty()).then_some(recovered_to)
    {
        return Ok(Some("its own previous block is not the one it recovers to"));
    }
    for (hash, seq) in committed.iter().filter(|(hash, _)| !hash.is_empty()) {
        let mut cursor = recovered_to.clone();
        loop {
            let meta = dag.lookup_unsafe(&cursor)?;
            if meta.sequence_number == *seq {
                if cursor != *hash {
                    return Ok(Some(
                        "its committers name two blocks of the validator at one sequence number",
                    ));
                }
                break;
            }
            if meta.sequence_number < *seq {
                return Ok(Some("a committed block is not in the chain it recovers"));
            }
            match dag.self_justification(&cursor)? {
                Some(previous) if previous != genesis.hash => cursor = previous,
                _ => return Ok(Some("a committed block is not in the chain it recovers")),
            }
        }
    }

    let epoch = crate::rust::committee_handoff::FloorCommittees::epoch_of(
        block.body.state.block_number,
        epoch_length,
    )?;
    let mut cursor = (!recovered_to.is_empty()).then(|| recovered_to.clone());
    while let Some(hash) = cursor {
        let meta = dag.lookup_unsafe(&hash)?;
        if crate::rust::committee_handoff::FloorCommittees::epoch_of(
            meta.block_number,
            epoch_length,
        )? < epoch
        {
            break;
        }
        let recovered_here = dag
            .recovery_commitments
            .commitments_of(meta.block_number, &hash)?
            .iter()
            .any(|statement| matches!(statement, Statement::Recovery { .. }));
        if recovered_here {
            return Ok(Some("its validator already recovered in this epoch"));
        }
        cursor = dag
            .self_justification(&hash)?
            .filter(|previous| *previous != genesis.hash);
    }
    Ok(None)
}

/// Whether the target's chain, from `cited` down to above `latest_seq`,
/// holds the recovery `recovery_id`: then the promise is kept, and blocks
/// descending from it may be cited.
fn fulfilled(
    cited: &BlockHash,
    latest_seq: i32,
    recovery_id: &ByteString,
    dag: &KeyValueDagRepresentation,
) -> Result<bool, CasperError> {
    let mut cursor = Some(cited.clone());
    while let Some(hash) = cursor {
        let Some(meta) = dag.lookup(&hash)? else {
            return Ok(false);
        };
        if meta.sequence_number <= latest_seq {
            return Ok(false);
        }
        let recovered_here = dag
            .recovery_commitments
            .commitments_of(meta.block_number, &hash)?
            .iter()
            .any(|statement| {
                matches!(statement, Statement::Recovery { recovery_id: id, .. } if id == recovery_id)
            });
        if recovered_here {
            return Ok(true);
        }
        cursor = dag.self_justification(&hash)?;
    }
    Ok(false)
}

/// Whether `statement`, a commitment, is kept by the target block `cited`.
fn kept_by(
    statement: &Statement,
    cited: Option<&BlockHash>,
    dag: &KeyValueDagRepresentation,
) -> Result<bool, CasperError> {
    match (statement, cited) {
        (
            Statement::RecoveryCommitment {
                recovery_id,
                latest_seq,
                ..
            },
            Some(cited),
        ) => fulfilled(cited, *latest_seq, recovery_id, dag),
        _ => Ok(false),
    }
}

/// The recovery `own` may sign as its next block, citing `justifications`:
/// the committers among them hold a quorum of `committee` with the proofs it
/// needs, and it continues above the highest block they committed to.
/// `None` while they do not.
pub fn recovery_statement(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    committee: &[models::rust::casper::protocol::casper_message::Bond],
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    genesis: &crate::rust::committee_handoff::Genesis,
    threshold: crate::rust::safety::clique_oracle::FtThreshold,
) -> Result<Option<Statement>, CasperError> {
    let assessed = assess(
        own,
        recovery_id,
        justifications,
        committee,
        dag,
        block_store,
        genesis,
        threshold,
    )?;
    let Some(unheard) = assessed.unheard else {
        return Ok(None);
    };
    let mut highest: Option<(ByteString, i32)> = None;
    for (latest_hash, latest_seq) in assessed.named {
        if !latest_hash.is_empty() && highest.as_ref().is_none_or(|(_, seq)| latest_seq > *seq) {
            highest = Some((latest_hash, latest_seq));
        }
    }
    Ok(Some(Statement::Recovery {
        recovery_id: recovery_id.clone(),
        recovered_to: highest.map_or_else(ByteString::new, |(hash, _)| hash),
        unheard,
    }))
}

/// The committers to `own`'s recovery among `justifications`: their blocks,
/// the block of `own` each names, the committee without `own` they are
/// weighed against, and the unheard proofs with which they hold its quorum,
/// `None` while they hold none.
struct Assessment {
    blocks: Vec<BlockMessage>,
    named: Vec<(ByteString, i32)>,
    others: Vec<models::rust::casper::protocol::casper_message::Bond>,
    unheard: Option<Vec<models::rust::casper::protocol::casper_message::Unheard>>,
}

#[allow(clippy::too_many_arguments)]
fn assess(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    committee: &[models::rust::casper::protocol::casper_message::Bond],
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    genesis: &crate::rust::committee_handoff::Genesis,
    threshold: crate::rust::safety::clique_oracle::FtThreshold,
) -> Result<Assessment, CasperError> {
    let (blocks, named): (Vec<_>, Vec<_>) = committers(
        own,
        recovery_id,
        justifications,
        &genesis.hash,
        dag,
        block_store,
    )?
    .into_iter()
    .map(|committer| {
        (
            committer.block,
            (committer.latest_hash, committer.latest_seq),
        )
    })
    .unzip();
    let others = others_of(committee, own);
    let unheard =
        crate::rust::committee_handoff::quorum_proofs(&blocks, &others, genesis, threshold);
    Ok(Assessment {
        blocks,
        named,
        others,
        unheard,
    })
}

/// How far a validator's recovery has come: its committers, their stake and
/// the committee's with the validator left out, and whether they hold the
/// quorum its recovery needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryProgress {
    pub committers: usize,
    pub committed_stake: num_bigint::BigInt,
    pub committee_stake: num_bigint::BigInt,
    pub quorum: bool,
}

/// The progress of `own`'s recovery `recovery_id` over `justifications` and
/// `committee`, weighed as [`recovery_statement`] weighs it.
#[allow(clippy::too_many_arguments)]
pub fn recovery_progress(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    committee: &[models::rust::casper::protocol::casper_message::Bond],
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    genesis: &crate::rust::committee_handoff::Genesis,
    threshold: crate::rust::safety::clique_oracle::FtThreshold,
) -> Result<RecoveryProgress, CasperError> {
    let assessed = assess(
        own,
        recovery_id,
        justifications,
        committee,
        dag,
        block_store,
        genesis,
        threshold,
    )?;
    let stake_of = |validator: &ByteString| {
        assessed
            .others
            .iter()
            .find(|bond| bond.validator == *validator)
            .map_or_else(num_bigint::BigInt::default, |bond| bond.stake.to_bigint())
    };
    Ok(RecoveryProgress {
        committers: assessed.blocks.len(),
        committed_stake: assessed
            .blocks
            .iter()
            .map(|block| stake_of(&block.sender))
            .sum(),
        committee_stake: assessed
            .others
            .iter()
            .map(|bond| bond.stake.to_bigint())
            .sum(),
        quorum: assessed.unheard.is_some(),
    })
}

/// The progress of `own`'s recovery `recovery_id` in `snapshot`: its
/// justifications, against the committee its bonds name.
pub fn snapshot_progress(
    snapshot: &crate::rust::casper::CasperSnapshot,
    own: &[u8],
    recovery_id: &ByteString,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
) -> Result<RecoveryProgress, CasperError> {
    let genesis = crate::rust::committee_handoff::held_genesis(block_store, &snapshot.chain_id)?;
    let justifications: Vec<_> = snapshot.justifications.iter().cloned().collect();
    recovery_progress(
        own,
        recovery_id,
        &justifications,
        &committee_of(&snapshot.on_chain_state.bonds_map)?,
        &snapshot.dag,
        block_store,
        &crate::rust::committee_handoff::Genesis::of(&genesis),
        crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
            snapshot
                .on_chain_state
                .shard_conf
                .fault_tolerance_threshold_ppm,
        ),
    )
}

/// Sets the recovery gauges: whether this node's validator recovers, and the
/// stake that has committed to its recovery.
pub fn report_progress(progress: Option<&RecoveryProgress>) {
    use num_traits::ToPrimitive;

    use crate::rust::metrics_constants::{
        CASPER_METRICS_SOURCE, RECOVERY_COMMITTED_STAKE_METRIC, RECOVERY_RECOVERING_METRIC,
    };
    metrics::gauge!(RECOVERY_RECOVERING_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(if progress.is_some() { 1.0 } else { 0.0 });
    let committed = progress
        .map(|progress| {
            progress
                .committed_stake
                .to_f64()
                .expect("a BigInt always converts to a float")
        })
        .unwrap_or(0.0);
    metrics::gauge!(RECOVERY_COMMITTED_STAKE_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(committed);
}

/// The committee a snapshot's bonds name, as a block's bonds list it.
pub fn committee_of(
    bonds_map: &std::collections::HashMap<models::rust::validator::Validator, num_bigint::BigInt>,
) -> Result<Vec<models::rust::casper::protocol::casper_message::Bond>, CasperError> {
    bonds_map
        .iter()
        .map(|(validator, stake)| {
            Ok(models::rust::casper::protocol::casper_message::Bond {
                validator: validator.clone(),
                stake: shared::rust::token_amount::TokenAmount::new(stake.clone())
                    .map_err(|error| CasperError::RuntimeError(format!("stake: {error}")))?,
            })
        })
        .collect()
}

/// The floor `block` commits.
fn floor_of(block: &BlockMessage) -> Option<&BlockHash> {
    block
        .body
        .state
        .floor
        .as_ref()
        .map(|floor| &floor.floor_hash)
}

/// The lowest block of `target` above `seq` on its chain that is finalized at
/// `floor`: one on a line the `named` block's line left behind is the
/// target's stale history, which the shard ignores whatever merged it. A
/// floor this node does not hold is judged by the floor check, so it
/// finalizes nothing here.
fn finalized_block_above(
    floor: Option<&BlockHash>,
    target: &[u8],
    named: Option<&BlockHash>,
    seq: i32,
    dag: &KeyValueDagRepresentation,
) -> Result<Option<BlockHash>, CasperError> {
    let Some(floor) = floor else {
        return Ok(None);
    };
    if !dag.contains(floor)? {
        return Ok(None);
    }
    let target = ByteString::copy_from_slice(target);
    let mut above = seq;
    while let Some(next) = above.checked_add(1) {
        above = next;
        let held = dag.blocks_at(&target, above)?;
        if held.is_empty() {
            return Ok(None);
        }
        for hash in held {
            if dag.is_dag_ancestor(&hash, floor)? && !left_behind(named, &hash, dag)? {
                return Ok(Some(hash));
            }
        }
    }
    Ok(None)
}

/// Whether `block` stands on a line the `named` block's line left behind.
fn left_behind(
    named: Option<&BlockHash>,
    block: &BlockHash,
    dag: &KeyValueDagRepresentation,
) -> Result<bool, CasperError> {
    let Some(named) = named else {
        return Ok(false);
    };
    Ok(dag.recovered_side(
        ChainEnd::held(&dag.lookup_unsafe(named)?),
        ChainEnd::held(&dag.lookup_unsafe(block)?),
    )? == Some(Side::First))
}

/// The target's chains, by previous block, from `later` and from `named`
/// down to where they meet, each block with its link; `named`'s chain is
/// empty when `later` descends from it, and when it names no block. `None`
/// when a body is not held or the chains do not meet among the held blocks.
fn line_chains(
    later: &BlockHash,
    named: Option<&BlockHash>,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
) -> Result<Option<(Vec<LinkedBlock>, Vec<LinkedBlock>)>, CasperError> {
    let linked = |hash: &BlockHash| -> Result<Option<LinkedBlock>, CasperError> {
        Ok(block_store.get(hash)?.and_then(|block| {
            crate::rust::util::proto_util::evidence_link(&block).map(|link| LinkedBlock {
                block: crate::rust::util::proto_util::block_commitment(&block),
                link,
            })
        }))
    };
    let Some(named) = named else {
        return Ok(linked(later)?.map(|top| (vec![top], Vec::new())));
    };
    let Some([above, named]) = dag.walk_to_meeting(
        ChainEnd::held(&dag.lookup_unsafe(later)?),
        ChainEnd::held(&dag.lookup_unsafe(named)?),
    )?
    else {
        return Ok(None);
    };
    let link_all = |steps: Vec<ChainEnd>| -> Result<Option<Vec<LinkedBlock>>, CasperError> {
        let mut chain = Vec::with_capacity(steps.len());
        for step in steps {
            let Some(linked) = linked(step.hash())? else {
                return Ok(None);
            };
            chain.push(linked);
        }
        Ok(Some(chain))
    };
    let (Some(above), Some(named)) = (link_all(above)?, link_all(named)?) else {
        return Ok(None);
    };
    Ok(Some((above, named)))
}

/// The proof that `block`, which validation refused, carries a new recovery
/// commitment its own blocks show false: a later block of the target on the
/// target's chain, finalized by the block's own floor or cited by its
/// sender's previous block. `None` when it carries no such commitment, or
/// this node does not hold the blocks the proof needs.
pub fn lie_evidence(
    block: &BlockMessage,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
) -> Result<Option<LyingCommitmentEvidence>, CasperError> {
    use crate::rust::util::proto_util;

    let Some(link) = proto_util::evidence_link(block) else {
        return Ok(None);
    };
    let previous_hash = link.previous.justification.latest_block_hash.clone();
    let previous = if previous_hash == block.header.chain_id {
        None
    } else {
        match block_store.get(&previous_hash)? {
            Some(previous) => Some(previous),
            None => return Ok(None),
        }
    };
    for statement in made_commitments(block, previous.as_ref()) {
        let p = promise(statement).expect("only commitments are made");
        let named = (!p.latest_hash.is_empty()).then_some(p.latest_hash);
        let floor = floor_of(block);
        let (later, contradiction) =
            match finalized_block_above(floor, p.target, named, p.latest_seq, dag)? {
                Some(later) => {
                    let floor = floor.expect("a block finalizes nothing without a floor");
                    let Some(path) = crate::rust::committee_handoff::parent_path(
                        floor,
                        &later,
                        dag.lookup_unsafe(&later)?.block_number,
                        block_store,
                    )?
                    else {
                        continue;
                    };
                    (
                        later,
                        Contradiction::Finalized(
                            path.iter().map(proto_util::block_commitment).collect(),
                        ),
                    )
                }
                None => {
                    let Some(entry) = previous
                        .as_ref()
                        .and_then(|previous| proto_util::justification_entry(previous, p.target))
                    else {
                        continue;
                    };
                    let cited = entry.justification.latest_block_hash.clone();
                    let Some(cited_meta) = dag.lookup(&cited)? else {
                        continue;
                    };
                    if cited_meta.sequence_number <= p.latest_seq
                        || left_behind(named, &cited, dag)?
                    {
                        continue;
                    }
                    (cited, Contradiction::Cited(entry))
                }
            };
        let Some((above, named)) = line_chains(&later, named, dag, block_store)? else {
            continue;
        };
        return Ok(Some(LyingCommitmentEvidence {
            block: LinkedBlock {
                block: proto_util::block_commitment(block),
                link,
            },
            previous: previous.as_ref().and_then(|previous| {
                proto_util::evidence_link(previous).map(|link| LinkedBlock {
                    block: proto_util::block_commitment(previous),
                    link,
                })
            }),
            contradiction,
            above,
            named,
        }));
    }
    Ok(None)
}

/// A commitment made in `since_epoch` binds until the end of the epoch after.
fn live_in(since_epoch: i64, epoch: i64) -> bool { epoch <= since_epoch + 1 }

/// The block of `validator` that `block` cites as its latest, and its
/// sequence number; `None` when it cites none, or only the genesis
/// placeholder of a validator not yet heard from.
fn cited_latest(
    block: &BlockMessage,
    validator: &[u8],
    dag: &KeyValueDagRepresentation,
) -> Result<Option<(BlockHash, i32)>, CasperError> {
    let Some(justification) = block
        .justifications
        .iter()
        .find(|justification| justification.validator.as_ref() == validator)
    else {
        return Ok(None);
    };
    if justification.latest_block_hash == block.header.chain_id {
        return Ok(None);
    }
    let cited = dag.lookup_unsafe(&justification.latest_block_hash)?;
    Ok(Some((
        justification.latest_block_hash.clone(),
        cited.sequence_number,
    )))
}

/// Why `block`'s recovery commitments are invalid, if they are. A block
/// restates every commitment its sender's previous block carries that is
/// still live, makes a new one only for a bonded target it holds no live one
/// for, naming the target's block it cites as latest and no lower than any
/// block on the target's chain its floor finalizes, and cites no block of a target
/// above the sequence number it committed to.
pub fn commitments_fault(
    block: &BlockMessage,
    dag: &KeyValueDagRepresentation,
    epoch_length: i32,
) -> Result<Option<&'static str>, CasperError> {
    let carried: Vec<&Statement> = block
        .body
        .statements
        .iter()
        .filter(|statement| promise(statement).is_some())
        .collect();
    let previous = match cited_latest(block, &block.sender, dag)? {
        Some((previous, _)) => {
            let number = dag.lookup_unsafe(&previous)?.block_number;
            dag.recovery_commitments.commitments_of(number, &previous)?
        }
        None => Vec::new(),
    };
    if carried.is_empty() && previous.is_empty() {
        return Ok(None);
    }
    let epoch = crate::rust::committee_handoff::FloorCommittees::epoch_of(
        block.body.state.block_number,
        epoch_length,
    )?;
    let mut inherited: Vec<Statement> = Vec::new();
    for statement in previous {
        let Some(p) = promise(&statement) else {
            continue;
        };
        let cited = cited_latest(block, p.target, dag)?.map(|(hash, _)| hash);
        if live_in(p.since_epoch, epoch) && !kept_by(&statement, cited.as_ref(), dag)? {
            inherited.push(statement);
        }
    }
    for statement in &carried {
        let p = promise(statement).expect("only commitments are carried");
        let cited = cited_latest(block, p.target, dag)?.map(|(hash, _)| hash);
        if kept_by(statement, cited.as_ref(), dag)? {
            return Ok(Some(
                "it restates a recovery commitment its target's recovery kept",
            ));
        }
    }
    if inherited
        .iter()
        .any(|statement| !carried.contains(&statement))
    {
        return Ok(Some(
            "it drops a live recovery commitment of its sender's previous block",
        ));
    }

    let mut targets = std::collections::HashSet::new();
    for statement in carried {
        let p = promise(statement).expect("only commitments are carried");
        if !targets.insert(p.target.clone()) {
            return Ok(Some("it carries two recovery commitments for one target"));
        }
        if !live_in(p.since_epoch, epoch) {
            return Ok(Some("it restates a recovery commitment that has lapsed"));
        }
        if !inherited.contains(statement) {
            if !block
                .body
                .state
                .bonds
                .iter()
                .any(|bond| bond.validator == *p.target)
            {
                return Ok(Some("it commits for a validator not bonded in it"));
            }
            let cited = cited_latest(block, p.target, dag)?;
            let names_cited = match &cited {
                Some((hash, seq)) => p.latest_hash == hash && p.latest_seq == *seq,
                None => p.latest_hash.is_empty() && p.latest_seq == 0,
            };
            if p.since_epoch != epoch || !names_cited {
                return Ok(Some(
                    "its new recovery commitment does not name the target's block it cites, in \
                     its epoch",
                ));
            }
            let named = (!p.latest_hash.is_empty()).then_some(p.latest_hash);
            if finalized_block_above(floor_of(block), p.target, named, p.latest_seq, dag)?.is_some()
            {
                return Ok(Some(
                    "its new recovery commitment names a block below one its floor finalizes",
                ));
            }
        }
        if cited_latest(block, p.target, dag)?.is_some_and(|(_, seq)| seq > p.latest_seq) {
            return Ok(Some(
                "it cites a block of a target above the sequence it committed to",
            ));
        }
        for parent in &block.header.parents_hash_list {
            let parent = dag.lookup_unsafe(parent)?;
            if parent.sender == *p.target && parent.sequence_number > p.latest_seq {
                return Ok(Some(
                    "it builds on a block of a target above the sequence it committed to",
                ));
            }
        }
    }
    Ok(None)
}

/// Rewrites `latest` so that this validator's next block keeps its promises:
/// each target its latest block holds a commitment for is cited at the block
/// committed to, never above it, in parents and justifications alike. A
/// promise of no block cites the genesis placeholder.
pub fn cite_committed(
    latest: &mut std::collections::HashMap<ByteString, BlockHash>,
    own: &[u8],
    dag: &KeyValueDagRepresentation,
    genesis: &BlockHash,
) -> Result<(), CasperError> {
    let Some(own_latest) = latest.get(own).cloned() else {
        return Ok(());
    };
    if own_latest == *genesis {
        return Ok(());
    }
    let number = dag.lookup_unsafe(&own_latest)?.block_number;
    for statement in dag
        .recovery_commitments
        .commitments_of(number, &own_latest)?
    {
        let Some(p) = promise(&statement) else {
            continue;
        };
        let Some(current) = latest.get(p.target).cloned() else {
            continue;
        };
        if current != *genesis
            && dag.lookup_unsafe(&current)?.sequence_number > p.latest_seq
            && !kept_by(&statement, Some(&current), dag)?
        {
            let committed = if p.latest_hash.is_empty() {
                genesis.clone()
            } else {
                p.latest_hash.clone()
            };
            latest.insert(p.target.clone(), committed);
        }
    }
    Ok(())
}

/// The commitments a validator's next block carries: those restated from its
/// latest block, then those it makes to answer kept intents.
#[derive(Debug, Default, PartialEq)]
pub struct Owed {
    pub restated: Vec<Statement>,
    pub made: Vec<Statement>,
}

/// The commitments this validator, `own`, carries in its next block over
/// `floor`: every live one its latest block carries, then one for each kept
/// intent of another validator whose target it holds no live commitment for,
/// naming the target's block `justifications` cite, unless a later block of
/// the target is finalized at `floor`. A commitment for itself would hold its
/// own next block to an older one of its blocks, which it would sign again.
pub fn owed_commitments(
    own: &[u8],
    own_latest: Option<&BlockHash>,
    intents: &[RecoveryIntent],
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    bonds: &[models::rust::casper::protocol::casper_message::Bond],
    floor: Option<&BlockHash>,
    dag: &KeyValueDagRepresentation,
    genesis: &BlockHash,
    block_number: i64,
    epoch_length: i32,
) -> Result<Owed, CasperError> {
    let previous = match own_latest.filter(|hash| *hash != genesis) {
        Some(hash) => {
            let number = dag.lookup_unsafe(hash)?.block_number;
            dag.recovery_commitments.commitments_of(number, hash)?
        }
        None => Vec::new(),
    };
    if previous.is_empty() && intents.is_empty() {
        return Ok(Owed::default());
    }
    let epoch =
        crate::rust::committee_handoff::FloorCommittees::epoch_of(block_number, epoch_length)?;
    let cited_of = |target: &[u8]| {
        justifications
            .iter()
            .find(|justification| justification.validator.as_ref() == target)
            .map(|justification| justification.latest_block_hash.clone())
            .filter(|hash| hash != genesis)
    };
    let mut owed = Owed::default();
    for statement in previous {
        let Some(p) = promise(&statement) else {
            continue;
        };
        if live_in(p.since_epoch, epoch) && !kept_by(&statement, cited_of(p.target).as_ref(), dag)?
        {
            owed.restated.push(statement);
        }
    }
    for intent in intents {
        let committed = owed
            .restated
            .iter()
            .any(|statement| promise(statement).is_some_and(|p| *p.target == intent.validator));
        let bonded = bonds.iter().any(|bond| bond.validator == intent.validator);
        if committed || !bonded || intent.validator.as_ref() == own {
            continue;
        }
        let (latest_hash, latest_seq) = match cited_of(&intent.validator) {
            Some(hash) => {
                let seq = dag.lookup_unsafe(&hash)?.sequence_number;
                (hash, seq)
            }
            None => (ByteString::new(), 0),
        };
        let named = (!latest_hash.is_empty()).then_some(&latest_hash);
        if finalized_block_above(floor, &intent.validator, named, latest_seq, dag)?.is_some() {
            continue;
        }
        owed.made.push(Statement::RecoveryCommitment {
            target: intent.validator.clone(),
            recovery_id: intent.recovery_id.clone(),
            latest_hash,
            latest_seq,
            since_epoch: epoch,
        });
    }
    Ok(owed)
}

/// The recovery commitments `block` makes: those it carries that its
/// sender's `previous` block does not. A sender's first block makes every
/// commitment it carries.
pub fn made_commitments<'a>(
    block: &'a BlockMessage,
    previous: Option<&'a BlockMessage>,
) -> impl Iterator<Item = &'a Statement> {
    let made_before: &[Statement] = previous.map_or(&[], |previous| &previous.body.statements);
    block
        .body
        .statements
        .iter()
        .filter(move |statement| promise(statement).is_some() && !made_before.contains(statement))
}

#[cfg(test)]
mod tests {
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use prost::bytes::Bytes;

    use super::*;

    #[test]
    fn a_validator_asks_its_peers_only_while_its_record_names_no_block_on_the_chain() {
        use models::rust::block_implicits::get_random_block_default;

        use crate::rust::signing_record::SigningRecord;

        let (secret, _) = Secp256k1.new_key_pair();
        let identity = ValidatorIdentity::new(&secret);
        let directory = tempfile::tempdir().expect("temporary directory");
        let record =
            SigningRecord::open(&directory.path().join("record"), &identity.public_key.bytes)
                .expect("record");
        let chain: BlockHash = Bytes::from_static(&[1; 32]);
        let other_chain: BlockHash = Bytes::from_static(&[9; 32]);
        let state = || {
            Some(RecoveryState {
                recovery_id: Bytes::from_static(&[2; 32]),
                anchor_hash: Bytes::from_static(&[3; 32]),
            })
        };

        assert_eq!(pending_intent(&identity, &record, None, &chain), None);
        let intent = pending_intent(&identity, &record, state(), &chain).expect("intent");
        assert!(signed_for(&intent, &chain));

        let mut signed = get_random_block_default();
        signed.header.chain_id = other_chain.clone();
        signed.seq_num = 1;
        record
            .record(&identity.sign_block(&signed))
            .expect("record");
        assert!(
            pending_intent(&identity, &record, state(), &chain).is_some(),
            "a block on another chain does not protect this one"
        );
        assert_eq!(
            pending_intent(&identity, &record, state(), &other_chain),
            None,
            "the record protects the chain it names a block on"
        );
    }

    /// A recovery needs finality's quorum of the committee without its own
    /// validator: more than half, and more than (1 + θ)/2, of the others'
    /// stake. Each row names the stakes of the validator and its peers, how
    /// many peers commit, θ in ppm, and whether that is a quorum.
    #[test]
    fn a_recovery_needs_finality_s_quorum_of_the_others_and_nothing_more() {
        use models::rust::block_implicits::get_random_block_default;
        use models::rust::casper::protocol::casper_message::Bond;

        use crate::rust::committee_handoff::{quorum_proofs, Genesis};
        use crate::rust::safety::clique_oracle::FtThreshold;

        let quorum = |stakes: &[u64], committing: usize, ppm: i64| {
            let members: Vec<ValidatorIdentity> = stakes
                .iter()
                .map(|_| {
                    let (secret, _) = Secp256k1.new_key_pair();
                    ValidatorIdentity::new(&secret)
                })
                .collect();
            let committee: Vec<Bond> = members
                .iter()
                .zip(stakes)
                .map(|(member, stake)| Bond {
                    validator: member.public_key.bytes.clone().into(),
                    stake: (*stake).into(),
                })
                .collect();
            let genesis = Genesis {
                hash: Bytes::from_static(&[9; 32]),
                bonds: committee.clone(),
            };
            let recovering = &members[0].public_key.bytes;
            let blocks: Vec<BlockMessage> = members[1..=committing]
                .iter()
                .map(|member| member.sign_block(&get_random_block_default()))
                .collect();
            quorum_proofs(
                &blocks,
                &others_of(&committee, recovering),
                &genesis,
                FtThreshold::from_ppm(ppm),
            )
            .is_some()
        };

        for (stakes, committing, ppm, expected, case) in [
            (
                &[10, 10, 10][..],
                1,
                100_000,
                false,
                "3 validators, one of two peers",
            ),
            (
                &[10, 10, 10][..],
                2,
                100_000,
                true,
                "3 validators, both peers",
            ),
            (
                &[10, 10, 10][..],
                1,
                670_000,
                false,
                "3 validators at 0.67, one peer",
            ),
            (
                &[10, 10, 10][..],
                2,
                670_000,
                true,
                "3 validators at 0.67, both peers",
            ),
            (
                &[10, 10, 10, 10][..],
                1,
                100_000,
                false,
                "4 validators, one of three",
            ),
            (
                &[10, 10, 10, 10][..],
                2,
                100_000,
                true,
                "4 validators, two of three",
            ),
            (
                &[10, 10, 10, 10][..],
                2,
                670_000,
                false,
                "4 validators at 0.67, two of three",
            ),
            (
                &[10, 10, 10, 10][..],
                3,
                670_000,
                true,
                "4 validators at 0.67, all three",
            ),
            (&[10, 10, 10, 10][..], 1, 0, false, "θ = 0, one of three"),
            (
                &[10, 10, 10, 10][..],
                2,
                0,
                true,
                "θ = 0, a strict majority",
            ),
            (
                &[10, 10][..],
                1,
                100_000,
                true,
                "2 validators, the one peer",
            ),
            (
                &[10, 11, 9][..],
                1,
                100_000,
                false,
                "exactly (1 + θ)/2 is not more",
            ),
            (
                &[10, 11, 9][..],
                2,
                100_000,
                true,
                "both of the unequal peers",
            ),
        ] {
            assert_eq!(quorum(stakes, committing, ppm), expected, "{case}");
        }
    }

    #[test]
    fn a_commitment_binds_through_the_epoch_after_the_one_it_was_made_in() {
        assert!(live_in(4, 4));
        assert!(live_in(4, 5));
        assert!(!live_in(4, 6));
    }

    #[test]
    fn an_intent_holds_only_for_its_chain_and_as_signed() {
        let (secret, _) = Secp256k1.new_key_pair();
        let identity = ValidatorIdentity::new(&secret);
        let chain: BlockHash = Bytes::from_static(&[1; 32]);
        let intent = sign_intent(
            &identity,
            &RecoveryState {
                recovery_id: Bytes::from_static(&[2; 32]),
                anchor_hash: Bytes::from_static(&[3; 32]),
            },
            &chain,
        );

        assert!(signed_for(&intent, &chain));
        assert!(!signed_for(&intent, &Bytes::from_static(&[9; 32])));
        let mut other_anchor = intent.clone();
        other_anchor.anchor_hash = Bytes::from_static(&[4; 32]);
        assert!(!signed_for(&other_anchor, &chain));
    }
}
