//! A validator whose restore lost both its latest blocks and its signing
//! record asks its peers which of its blocks they hold; this is that request.

use std::collections::HashMap;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::dag::recovery_lines::{walk_to_meeting, ChainEnd, Side};
use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockCommitment, BlockMessage, Contradiction, LinkedBlock, LyingCommitmentEvidence,
    RecoveryAnswer, RecoveryIntent, RecoveryState, Statement,
};
use prost::bytes::Bytes as ByteString;

use crate::rust::errors::CasperError;
use crate::rust::safety::clique_oracle::{ft_decides_exact, CliqueOracle, FtThreshold};
use crate::rust::util::proto_util::commitment_hash;
use crate::rust::validate::Validate;
use crate::rust::validator_identity::ValidatorIdentity;

/// The target of validator recovery's logs: intents, commitments, citations
/// they pin, and recoveries.
pub const LOG_TARGET: &str = "f1r3fly.casper.validator_recovery";

fn short(hash: &[u8]) -> String {
    models::rust::casper::pretty_printer::PrettyPrinter::build_string_bytes(hash)
}

fn short_or_none(hash: Option<&[u8]>) -> String { hash.map_or_else(|| "none".to_string(), short) }

/// A hash that may be empty, which names no block.
fn short_or_empty(hash: &[u8]) -> String { short_or_none((!hash.is_empty()).then_some(hash)) }

fn short_at(depended_on: &Option<(BlockHash, i32)>) -> String {
    depended_on.as_ref().map_or_else(
        || "none".to_string(),
        |(hash, seq)| format!("{} at {seq}", short(hash)),
    )
}

/// Why a block's recovery or recovery commitments are invalid, with the
/// blocks and sequence numbers that decided it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryFault {
    #[error("it carries two recoveries")]
    TwoRecoveries,
    #[error(
        "its committers do not hold a quorum ({members_committed} committee members committed)"
    )]
    NoQuorum { members_committed: usize },
    #[error(
        "its committers name two blocks of the validator at one sequence number ({} and {} at \
         {seq})",
        short(.first),
        short(.second)
    )]
    TwoBlocksAtOneSequence {
        seq: i32,
        first: BlockHash,
        second: BlockHash,
    },
    #[error(
        "it does not continue above the highest committed block (recovered to {}, highest \
         committed {})",
        short_or_empty(.recovered_to),
        short_or_empty(.highest)
    )]
    NotAboveHighestCommitted {
        recovered_to: ByteString,
        highest: ByteString,
    },
    #[error(
        "its own previous block is not the one it recovers to (previous {}, recovered to {})",
        short_or_none(.previous.as_deref()),
        short_or_empty(.recovered_to)
    )]
    PreviousNotRecoveredTo {
        previous: Option<BlockHash>,
        recovered_to: ByteString,
    },
    #[error(
        "a committed block is not in the chain it recovers ({} at {seq})",
        short(.committed)
    )]
    CommittedNotInChain { committed: BlockHash, seq: i32 },
    #[error(
        "its validator already recovered in this epoch ({} in epoch {epoch})",
        short(.earlier)
    )]
    AlreadyRecoveredInEpoch { earlier: BlockHash, epoch: i64 },
    #[error(
        "it restates a recovery commitment its target's recovery kept (target {}, kept by {})",
        short(.target),
        short(.depended_on)
    )]
    RestatesKept {
        target: ByteString,
        depended_on: BlockHash,
    },
    #[error(
        "it drops a live recovery commitment of its sender's previous block (target {})",
        short(.target)
    )]
    DropsLive { target: ByteString },
    #[error(
        "it carries two recovery commitments for one target (target {})",
        short(.target)
    )]
    TwoForOneTarget { target: ByteString },
    #[error(
        "it restates a recovery commitment that has lapsed (target {}, made in epoch \
         {since_epoch}, block in epoch {epoch})",
        short(.target)
    )]
    RestatesLapsed {
        target: ByteString,
        since_epoch: i64,
        epoch: i64,
    },
    #[error(
        "it commits for a validator not bonded in it (target {})",
        short(.target)
    )]
    TargetNotBonded { target: ByteString },
    #[error(
        "its new recovery commitment does not name the target's block it depends on, in its \
         epoch (target {}, names {} at {named_seq} in epoch {since_epoch}, depends on {} in \
         epoch {epoch})",
        short(.target),
        short_or_empty(.named),
        short_at(.depended_on)
    )]
    NewDoesNotNameDependedOn {
        target: ByteString,
        named: ByteString,
        named_seq: i32,
        depended_on: Option<(BlockHash, i32)>,
        since_epoch: i64,
        epoch: i64,
    },
    #[error(
        "its new recovery commitment names a block below one its floor finalizes (target {}, \
         names sequence {named_seq}, floor finalizes {})",
        short(.target),
        short(.finalized)
    )]
    NamesBelowFinalized {
        target: ByteString,
        named_seq: i32,
        finalized: BlockHash,
    },
    #[error(
        "it cites a block of a target above the sequence it committed to (target {}, \
         committed to {committed_seq}, cites {} at {cited_seq})",
        short(.target),
        short(.cited)
    )]
    CitesAbove {
        target: ByteString,
        committed_seq: i32,
        cited: BlockHash,
        cited_seq: i32,
    },
    #[error(
        "it builds on a block of a target above the sequence it committed to (target {}, \
         committed to {committed_seq}, parent {} at {parent_seq})",
        short(.target),
        short(.parent)
    )]
    BuildsOnAbove {
        target: ByteString,
        committed_seq: i32,
        parent: BlockHash,
        parent_seq: i32,
    },
}

/// What a validator signs: every field and the chain it is for, each
/// length-prefixed, so nothing signed here is valid on another chain.
fn digest(fields: &[&[u8]]) -> Vec<u8> {
    let mut preimage = Vec::new();
    for field in fields {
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
    let signature = identity.signature(&digest(&[
        &validator,
        &state.recovery_id,
        &state.anchor_hash,
        chain_id,
    ]));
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

/// What this validator has learned from its peers since its node started: the
/// last block of its own that each holds. Its data and its signing record can
/// both be older than blocks it signed, so it signs nothing until a finality
/// quorum has answered and it holds every block the answers name.
#[derive(Debug, Clone)]
pub struct StartCheck {
    pub recovery_id: ByteString,
    /// Whether the signing record names a block of this chain.
    pub recorded: bool,
    pub answers: HashMap<ByteString, Option<BlockCommitment>>,
}

impl StartCheck {
    pub fn new(recorded: bool) -> Self {
        Self {
            recovery_id: rand::random::<[u8; 32]>().to_vec().into(),
            recorded,
            answers: HashMap::new(),
        }
    }

    /// The intent that asks peers for the last block they hold: it names no
    /// anchor, so none commits to it.
    pub fn intent(&self, identity: &ValidatorIdentity, chain_id: &BlockHash) -> RecoveryIntent {
        let question = RecoveryState {
            recovery_id: self.recovery_id.clone(),
            anchor_hash: ByteString::new(),
        };
        sign_intent(identity, &question, chain_id)
    }

    /// Keeps `answer` when it answers this check and proves what it names: a
    /// block of this chain that `own` signed.
    pub fn note(&mut self, own: &[u8], answer: RecoveryAnswer, chain_id: &BlockHash) -> bool {
        let latest_hash = answer.latest.as_ref().map(commitment_hash);
        let proven = answer.recovery_id == self.recovery_id
            && Secp256k1.verify(
                &answer_digest(
                    &answer.validator,
                    &answer.recovery_id,
                    latest_hash.as_ref(),
                    chain_id,
                ),
                &answer.sig,
                &answer.validator,
            )
            && answer
                .latest
                .iter()
                .zip(&latest_hash)
                .all(|(latest, hash)| {
                    latest.sender.as_ref() == own
                        && latest.header.chain_id == *chain_id
                        && Validate::commitment_signature(latest, hash)
                });
        if proven {
            self.answers.insert(answer.validator, answer.latest);
        }
        proven
    }

    /// Whether the validators that answered hold, with `own`, the quorum
    /// finality needs in `snapshot`, weighed as finality weighs it: while they
    /// do not, the shard could not finalize without the others either.
    pub fn quorum(
        &self,
        own: &ByteString,
        snapshot: &crate::rust::casper::CasperSnapshot,
    ) -> Result<bool, CasperError> {
        let weights = CliqueOracle::participating_weight_map(
            snapshot.on_chain_state.bonds_map.clone(),
            &snapshot.dag,
            &snapshot.dag.latest_message_hashes().into_iter().collect(),
        )?;
        let answered: num_bigint::BigInt = weights
            .iter()
            .filter(|(validator, _)| *validator == own || self.answers.contains_key(*validator))
            .map(|(_, stake)| stake)
            .sum();
        let total: num_bigint::BigInt = weights.values().sum();
        let threshold = FtThreshold::from_ppm(
            snapshot
                .on_chain_state
                .shard_conf
                .fault_tolerance_threshold_ppm,
        );
        let quorum = ft_decides_exact(
            answered.clone(),
            answered.clone(),
            total.clone(),
            threshold.num,
            threshold.den,
            true,
        );
        if !quorum {
            tracing::info!(
                target: LOG_TARGET,
                %answered,
                %total,
                "Not proposing: this validator asked its peers for the last block of its they \
                 hold, and those that answered hold no quorum with it yet"
            );
        }
        Ok(quorum)
    }
}

/// `identity`'s answer to `intent`: `latest`, the last block of the asking
/// validator it holds.
pub fn sign_answer(
    identity: &ValidatorIdentity,
    intent: &RecoveryIntent,
    latest: Option<BlockCommitment>,
    chain_id: &BlockHash,
) -> RecoveryAnswer {
    let validator = identity.public_key.bytes.clone();
    let latest_hash = latest.as_ref().map(commitment_hash);
    let signature = identity.signature(&answer_digest(
        &validator,
        &intent.recovery_id,
        latest_hash.as_ref(),
        chain_id,
    ));
    RecoveryAnswer {
        validator,
        recovery_id: intent.recovery_id.clone(),
        latest,
        sig: signature.sig,
    }
}

/// What an answer signs. The leading name keeps it apart from what an intent
/// signs: the asker chooses the id, and an answer must never pass for an
/// intent of the validator that gave it.
fn answer_digest(
    validator: &[u8],
    recovery_id: &[u8],
    latest_hash: Option<&BlockHash>,
    chain_id: &[u8],
) -> Vec<u8> {
    digest(&[
        b"recovery answer",
        validator,
        recovery_id,
        latest_hash.map_or(&[], |hash| hash.as_ref()),
        chain_id,
    ])
}

/// Whether `intent` is signed by its validator for the chain `chain_id`.
pub fn signed_for(intent: &RecoveryIntent, chain_id: &BlockHash) -> bool {
    Secp256k1.verify(
        &digest(&[
            &intent.validator,
            &intent.recovery_id,
            &intent.anchor_hash,
            chain_id,
        ]),
        &intent.sig,
        &intent.validator,
    )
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

/// Whether `validator` holds stake in `committee`. A committer outside the
/// committee a recovery is weighed against adds no stake to it, but the block
/// it names still bounds the block the recovery continues above.
fn is_member(
    committee: &[models::rust::casper::protocol::casper_message::Bond],
    validator: &[u8],
) -> bool {
    committee
        .iter()
        .any(|bond| bond.validator.as_ref() == validator)
}

/// A block that commits to a validator's recovery, and the block of the
/// validator it names, with its sequence number.
pub struct Committer {
    pub block: BlockMessage,
    pub latest_hash: ByteString,
    pub latest_seq: i32,
}

/// The committers to `own`'s recovery `recovery_id` among `justifications`,
/// in their order: the cited blocks of other validators that carry a
/// commitment to `own` with that id, live in `epoch`, the recovery's. A
/// committer whose commitment lapsed is no longer bound by it.
pub fn committers(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    epoch: i64,
    genesis: &BlockHash,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
) -> Result<Vec<Committer>, CasperError> {
    let mut committers = Vec::new();
    for justification in justifications {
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
                    since_epoch,
                } if target.as_ref() == own
                    && id == *recovery_id
                    && live_in(since_epoch, epoch) =>
                {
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
/// with its recovery id, live in its epoch. Those among its bonds, the sender left out, must
/// hold a quorum of them, weighed as finality weighs stake. It continues
/// above the highest block any committer committed to, which every other
/// committed block is at or below in the sender's chain, and no two name
/// different blocks at one sequence number. A validator recovers at most
/// once an epoch.
pub fn recovery_fault(
    block: &BlockMessage,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    genesis: &crate::rust::committee_handoff::Genesis,
    threshold: crate::rust::safety::clique_oracle::FtThreshold,
    epoch_length: i32,
) -> Result<Option<RecoveryFault>, CasperError> {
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
        return Ok(Some(RecoveryFault::TwoRecoveries));
    }

    let epoch = crate::rust::committee_handoff::FloorCommittees::epoch_of(
        block.body.state.block_number,
        epoch_length,
    )?;
    let found = committers(
        &block.sender,
        recovery_id,
        &block.justifications,
        epoch,
        &genesis.hash,
        dag,
        block_store,
    )?;
    let committee = others_of(&block.body.state.bonds, &block.sender);
    let signed: Vec<_> = found
        .iter()
        .filter(|committer| is_member(&committee, &committer.block.sender))
        .map(|committer| crate::rust::util::proto_util::block_commitment(&committer.block))
        .collect();
    let committed: Vec<(ByteString, i32)> = found
        .into_iter()
        .map(|committer| (committer.latest_hash, committer.latest_seq))
        .collect();
    if crate::rust::committee_handoff::heard_quorum(
        &signed, unheard, &committee, genesis, threshold,
    )
    .is_err()
    {
        return Ok(Some(RecoveryFault::NoQuorum {
            members_committed: signed.len(),
        }));
    }

    let named: Vec<&(ByteString, i32)> = committed
        .iter()
        .filter(|(hash, _)| !hash.is_empty())
        .collect();
    for (hash, seq) in &named {
        if let Some((other, _)) = named.iter().find(|(other, at)| at == seq && other != hash) {
            return Ok(Some(RecoveryFault::TwoBlocksAtOneSequence {
                seq: *seq,
                first: hash.clone(),
                second: other.clone(),
            }));
        }
    }
    let highest = named.into_iter().max_by_key(|(_, seq)| *seq);
    let expected: ByteString = highest.map_or_else(ByteString::new, |(hash, _)| hash.clone());
    if *recovered_to != expected {
        return Ok(Some(RecoveryFault::NotAboveHighestCommitted {
            recovered_to: recovered_to.clone(),
            highest: expected,
        }));
    }
    let own_latest = block_depends_on(block, &block.sender, &genesis.hash, dag)?;
    if own_latest.as_ref().map(|(hash, _)| hash)
        != (!recovered_to.is_empty()).then_some(recovered_to)
    {
        return Ok(Some(RecoveryFault::PreviousNotRecoveredTo {
            previous: own_latest.map(|(hash, _)| hash),
            recovered_to: recovered_to.clone(),
        }));
    }
    for (hash, seq) in committed.iter().filter(|(hash, _)| !hash.is_empty()) {
        let mut at_seq = None;
        for meta in chain_below(recovered_to.clone(), dag) {
            let meta = meta?;
            if meta.sequence_number <= *seq {
                at_seq = (meta.sequence_number == *seq).then_some(meta.block_hash);
                break;
            }
        }
        match at_seq {
            Some(held) if held != *hash => {
                return Ok(Some(RecoveryFault::TwoBlocksAtOneSequence {
                    seq: *seq,
                    first: hash.clone(),
                    second: held,
                }))
            }
            Some(_) => {}
            None => {
                return Ok(Some(RecoveryFault::CommittedNotInChain {
                    committed: hash.clone(),
                    seq: *seq,
                }))
            }
        }
    }

    if recovered_to.is_empty() {
        return Ok(None);
    }
    for meta in chain_below(recovered_to.clone(), dag) {
        let meta = meta?;
        if crate::rust::committee_handoff::FloorCommittees::epoch_of(
            meta.block_number,
            epoch_length,
        )? < epoch
        {
            break;
        }
        let recovered_here = dag
            .recovery_commitments
            .commitments_of(meta.block_number, &meta.block_hash)?
            .iter()
            .any(|statement| matches!(statement, Statement::Recovery { .. }));
        if recovered_here {
            return Ok(Some(RecoveryFault::AlreadyRecoveredInEpoch {
                earlier: meta.block_hash,
                epoch,
            }));
        }
    }
    Ok(None)
}

/// The blocks of a validator's chain from `top` down, by the previous block
/// each names, genesis last. A block this node does not hold is a missing
/// block.
fn chain_below(
    top: BlockHash,
    dag: &KeyValueDagRepresentation,
) -> impl Iterator<Item = Result<models::rust::block_metadata::BlockMetadata, CasperError>> + '_ {
    let mut cursor = Some(top);
    std::iter::from_fn(move || {
        let hash = cursor.take()?;
        Some(
            dag.lookup_unsafe(&hash)
                .map_err(CasperError::from)
                .and_then(|meta| {
                    cursor = dag.self_justification(&hash)?;
                    Ok(meta)
                }),
        )
    })
}

/// Whether the target's chain from `cited` holds the recovery `recovery_id`
/// above where it meets the chain of the committed block `latest_hash`:
/// then the promise is kept, and blocks descending from it may be cited.
/// When the committed block is in `cited`'s chain they meet there; a
/// recovery on another line kept it too, since it continues below the
/// committed block. A promise of no block is kept by the recovery above
/// `latest_seq`. A block of the walk this node does not hold is a missing
/// block, since it may be the recovery.
fn fulfilled(
    cited: &BlockHash,
    latest_hash: &ByteString,
    latest_seq: i32,
    recovery_id: &ByteString,
    dag: &KeyValueDagRepresentation,
) -> Result<bool, CasperError> {
    if latest_hash.is_empty() {
        return recovered_above(cited, latest_seq, recovery_id, dag);
    }
    let end = |hash: &BlockHash| dag.lookup_unsafe(hash).map(|meta| ChainEnd::held(&meta));
    let Some([above_meeting, _]) =
        walk_to_meeting(end(cited)?, end(latest_hash)?, |hash| dag.lookup(hash))?
    else {
        return Ok(false);
    };
    for block in above_meeting {
        if block.recovery(&dag.recovery_commitments)?.as_ref() == Some(recovery_id) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the target's chain, from `cited` down to above `latest_seq`,
/// holds the recovery `recovery_id`.
fn recovered_above(
    cited: &BlockHash,
    latest_seq: i32,
    recovery_id: &ByteString,
    dag: &KeyValueDagRepresentation,
) -> Result<bool, CasperError> {
    for meta in chain_below(cited.clone(), dag) {
        let meta = meta?;
        if meta.sequence_number <= latest_seq {
            return Ok(false);
        }
        let recovered_here = dag
            .recovery_commitments
            .commitments_of(meta.block_number, &meta.block_hash)?
            .iter()
            .any(|statement| {
                matches!(statement, Statement::Recovery { recovery_id: id, .. } if id == recovery_id)
            });
        if recovered_here {
            return Ok(true);
        }
        // Sequence numbers fall by one along a chain, so the previous block
        // is at or below the committed one.
        if meta.sequence_number - 1 <= latest_seq {
            return Ok(false);
        }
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
                latest_hash,
                latest_seq,
                ..
            },
            Some(cited),
        ) => fulfilled(cited, latest_hash, *latest_seq, recovery_id, dag),
        _ => Ok(false),
    }
}

/// The recovery `own` may sign as its next block, in `epoch`, citing
/// `justifications`: the committers among them that are members of
/// `committee` hold a quorum of it with the proofs it needs, and it continues
/// above the highest block any committer committed to. `None` while they do
/// not.
#[allow(clippy::too_many_arguments)]
pub fn recovery_statement(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    epoch: i64,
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
        epoch,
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

/// The committers to `own`'s recovery among `justifications`: the blocks of
/// those in the committee without `own`, which they are weighed against, the
/// block of `own` each committer names, and the unheard proofs with which
/// the members hold its quorum, `None` while they hold none.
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
    epoch: i64,
    committee: &[models::rust::casper::protocol::casper_message::Bond],
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    genesis: &crate::rust::committee_handoff::Genesis,
    threshold: crate::rust::safety::clique_oracle::FtThreshold,
) -> Result<Assessment, CasperError> {
    let found = committers(
        own,
        recovery_id,
        justifications,
        epoch,
        &genesis.hash,
        dag,
        block_store,
    )?;
    let others = others_of(committee, own);
    let named = found
        .iter()
        .map(|committer| (committer.latest_hash.clone(), committer.latest_seq))
        .collect();
    let blocks: Vec<BlockMessage> = found
        .into_iter()
        .filter(|committer| is_member(&others, &committer.block.sender))
        .map(|committer| committer.block)
        .collect();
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

/// The progress of `own`'s recovery `recovery_id` in `epoch` over
/// `justifications` and `committee`, weighed as [`recovery_statement`] weighs
/// it.
#[allow(clippy::too_many_arguments)]
pub fn recovery_progress(
    own: &[u8],
    recovery_id: &ByteString,
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    epoch: i64,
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
        epoch,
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
/// justifications, against the committee of the floor a block built on it
/// commits, which is the committee that block's recovery is weighed against.
pub async fn snapshot_progress(
    snapshot: &crate::rust::casper::CasperSnapshot,
    own: &[u8],
    recovery_id: &ByteString,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
    runtime_manager: &crate::rust::util::rholang::runtime_manager::RuntimeManager,
) -> Result<RecoveryProgress, CasperError> {
    let floor =
        crate::rust::blocks::proposer::block_creator::derive_floor_context(snapshot, block_store)
            .await?
            .ok_or_else(crate::rust::blocks::proposer::block_creator::no_floor_for_bonds)?;
    let committee =
        crate::rust::finality::floor::floor_committee(runtime_manager, &floor.floor_state).await?;
    let genesis = crate::rust::committee_handoff::held_genesis(block_store, &snapshot.chain_id)?;
    let mut justifications: Vec<_> = snapshot.justifications.iter().cloned().collect();
    justifications.sort_by(|a, b| a.validator.cmp(&b.validator));
    recovery_progress(
        own,
        recovery_id,
        &justifications,
        next_block_epoch(snapshot)?,
        &committee,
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

/// The epoch of the block this node builds on `snapshot`.
pub fn next_block_epoch(
    snapshot: &crate::rust::casper::CasperSnapshot,
) -> Result<i64, CasperError> {
    let next_block_num = snapshot.max_block_num.checked_add(1).ok_or_else(|| {
        CasperError::RuntimeError(format!(
            "block number {} has no successor",
            snapshot.max_block_num
        ))
    })?;
    crate::rust::committee_handoff::FloorCommittees::epoch_of(
        next_block_num,
        snapshot.on_chain_state.shard_conf.epoch_length,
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
/// finalizes nothing here. A sequence number with no held block ends the
/// target's chain only if the chain of its latest block does not pass
/// through it: a block there that this node does not hold is a missing block.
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
            return match unheld_on_latest_chain(&target, above, dag)? {
                Some(missing) => Err(CasperError::BlockNotHeld(
                    missing,
                    shared::rust::store::key_value_store::MissingBlockContext::new(
                        "recovery commitment target chain",
                    ),
                )),
                None => Ok(None),
            };
        }
        for hash in held {
            if dag.is_dag_ancestor(&hash, floor)? && !left_behind(named, &hash, dag)? {
                return Ok(Some(hash));
            }
        }
    }
    Ok(None)
}

/// The first block this node does not hold on the chain of `target`'s latest
/// block, walking down to sequence number `seq`; `None` when every block of
/// that span is held, or `target` has signed nothing.
fn unheld_on_latest_chain(
    target: &ByteString,
    seq: i32,
    dag: &KeyValueDagRepresentation,
) -> Result<Option<BlockHash>, CasperError> {
    let Some(latest) = dag.latest_message_hash(target) else {
        return Ok(None);
    };
    for meta in chain_below(latest, dag) {
        match meta {
            Ok(meta) if meta.sender != *target || meta.sequence_number <= seq => return Ok(None),
            Ok(_) => {}
            Err(CasperError::BlockNotHeld(missing, _)) => return Ok(Some(missing)),
            Err(error) => return Err(error),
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

/// `result`, with a block this node does not hold read as no answer: a proof
/// is built only from held blocks.
fn unless_missing<T>(result: Result<T, CasperError>) -> Result<Option<T>, CasperError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(CasperError::BlockNotHeld(..)) => Ok(None),
        Err(error) => Err(error),
    }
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
    let Some(Some([above, named])) = unless_missing(
        dag.walk_to_meeting(
            ChainEnd::held(&dag.lookup_unsafe(later)?),
            ChainEnd::held(&dag.lookup_unsafe(named)?),
        )
        .map_err(CasperError::from),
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
    genesis: &BlockHash,
    dag: &KeyValueDagRepresentation,
    block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
) -> Result<Option<LyingCommitmentEvidence>, CasperError> {
    use crate::rust::util::proto_util;

    let Some(link) = proto_util::evidence_link(block) else {
        return Ok(None);
    };
    let previous_hash = link.previous.justification.latest_block_hash.clone();
    let previous = if previous_hash == *genesis {
        None
    } else {
        match block_store.get(&previous_hash)? {
            Some(previous) => Some(previous),
            None => return Ok(None),
        }
    };
    for statement in made_commitments(block, previous.as_ref()) {
        let Statement::RecoveryCommitment {
            target,
            latest_hash,
            latest_seq,
            ..
        } = statement
        else {
            unreachable!("only commitments are made")
        };
        let named = (!latest_hash.is_empty()).then_some(latest_hash);
        let floor = floor_of(block);
        let Some(finalized) = unless_missing(finalized_block_above(
            floor,
            target,
            named,
            *latest_seq,
            dag,
        ))?
        else {
            continue;
        };
        let (later, contradiction) = match finalized {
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
                    .and_then(|previous| proto_util::justification_entry(previous, target))
                else {
                    continue;
                };
                let cited = entry.justification.latest_block_hash.clone();
                let Some(cited_meta) = dag.lookup(&cited)? else {
                    continue;
                };
                if cited_meta.sequence_number <= *latest_seq
                    || unless_missing(left_behind(named, &cited, dag))?.is_none_or(|behind| behind)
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

/// The block of `validator` that a block with `justifications` and `parents`
/// depends on, and its sequence number: the one it cites as latest or, when
/// it cites none, its highest parent of `validator`. A validator outside the
/// committee of the block's main parent is not cited, yet its block may be a
/// parent. `None` when the block depends on no block of `validator`, or cites
/// only the genesis placeholder of a validator not yet heard from.
fn depended_on(
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    parents: &[BlockHash],
    validator: &[u8],
    genesis: &BlockHash,
    dag: &KeyValueDagRepresentation,
) -> Result<Option<(BlockHash, i32)>, CasperError> {
    if let Some(justification) = justifications
        .iter()
        .find(|justification| justification.validator.as_ref() == validator)
    {
        let hash = &justification.latest_block_hash;
        if hash == genesis {
            return Ok(None);
        }
        return Ok(Some((
            hash.clone(),
            dag.lookup_unsafe(hash)?.sequence_number,
        )));
    }
    let mut highest: Option<(BlockHash, i32)> = None;
    for parent in parents {
        let meta = dag.lookup_unsafe(parent)?;
        if meta.sender.as_ref() == validator
            && highest
                .as_ref()
                .is_none_or(|(_, seq)| meta.sequence_number > *seq)
        {
            highest = Some((parent.clone(), meta.sequence_number));
        }
    }
    Ok(highest)
}

/// The block of `validator` that `block` depends on, as [`depended_on`]
/// finds it.
fn block_depends_on(
    block: &BlockMessage,
    validator: &[u8],
    genesis: &BlockHash,
    dag: &KeyValueDagRepresentation,
) -> Result<Option<(BlockHash, i32)>, CasperError> {
    depended_on(
        &block.justifications,
        &block.header.parents_hash_list,
        validator,
        genesis,
        dag,
    )
}

/// Why `block`'s recovery commitments are invalid, if they are. A block
/// restates every commitment its sender's previous block carries that is
/// still live and not kept, makes a new one only for a bonded target it holds
/// no live one for, naming the target's block it depends on and no lower than
/// any block on the target's chain its floor finalizes, and depends on no
/// block of a target above the sequence number it committed to.
pub fn commitments_fault(
    block: &BlockMessage,
    genesis: &BlockHash,
    dag: &KeyValueDagRepresentation,
    epoch_length: i32,
) -> Result<Option<RecoveryFault>, CasperError> {
    let carried: Vec<&Statement> = block
        .body
        .statements
        .iter()
        .filter(|statement| matches!(statement, Statement::RecoveryCommitment { .. }))
        .collect();
    let previous = match block_depends_on(block, &block.sender, genesis, dag)? {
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
        let Statement::RecoveryCommitment {
            target,
            since_epoch,
            ..
        } = &statement
        else {
            continue;
        };
        let cited = block_depends_on(block, target, genesis, dag)?.map(|(hash, _)| hash);
        if live_in(*since_epoch, epoch) && !kept_by(&statement, cited.as_ref(), dag)? {
            inherited.push(statement);
        }
    }
    for statement in &carried {
        let Statement::RecoveryCommitment { target, .. } = statement else {
            unreachable!("only commitments are carried")
        };
        if let Some((depended_on, _)) = block_depends_on(block, target, genesis, dag)? {
            if kept_by(statement, Some(&depended_on), dag)? {
                return Ok(Some(RecoveryFault::RestatesKept {
                    target: target.clone(),
                    depended_on,
                }));
            }
        }
    }
    if let Some(Statement::RecoveryCommitment { target, .. }) = inherited
        .iter()
        .find(|statement| !carried.contains(statement))
    {
        return Ok(Some(RecoveryFault::DropsLive {
            target: target.clone(),
        }));
    }

    let mut targets = std::collections::HashSet::new();
    for statement in carried {
        let Statement::RecoveryCommitment {
            target,
            latest_hash,
            latest_seq,
            since_epoch,
            ..
        } = statement
        else {
            unreachable!("only commitments are carried")
        };
        if !targets.insert(target.clone()) {
            return Ok(Some(RecoveryFault::TwoForOneTarget {
                target: target.clone(),
            }));
        }
        if !live_in(*since_epoch, epoch) {
            return Ok(Some(RecoveryFault::RestatesLapsed {
                target: target.clone(),
                since_epoch: *since_epoch,
                epoch,
            }));
        }
        let depended_on = block_depends_on(block, target, genesis, dag)?;
        if !inherited.contains(statement) {
            if !block
                .body
                .state
                .bonds
                .iter()
                .any(|bond| bond.validator == *target)
            {
                return Ok(Some(RecoveryFault::TargetNotBonded {
                    target: target.clone(),
                }));
            }
            let names_depended_on = match &depended_on {
                Some((hash, seq)) => latest_hash == hash && latest_seq == seq,
                None => latest_hash.is_empty() && *latest_seq == 0,
            };
            if *since_epoch != epoch || !names_depended_on {
                return Ok(Some(RecoveryFault::NewDoesNotNameDependedOn {
                    target: target.clone(),
                    named: latest_hash.clone(),
                    named_seq: *latest_seq,
                    depended_on,
                    since_epoch: *since_epoch,
                    epoch,
                }));
            }
            let named = (!latest_hash.is_empty()).then_some(latest_hash);
            if let Some(finalized) =
                finalized_block_above(floor_of(block), target, named, *latest_seq, dag)?
            {
                return Ok(Some(RecoveryFault::NamesBelowFinalized {
                    target: target.clone(),
                    named_seq: *latest_seq,
                    finalized,
                }));
            }
        }
        if let Some((cited, cited_seq)) = depended_on {
            if cited_seq > *latest_seq {
                return Ok(Some(RecoveryFault::CitesAbove {
                    target: target.clone(),
                    committed_seq: *latest_seq,
                    cited,
                    cited_seq,
                }));
            }
        }
        for parent in &block.header.parents_hash_list {
            let parent = dag.lookup_unsafe(parent)?;
            if parent.sender == *target && parent.sequence_number > *latest_seq {
                return Ok(Some(RecoveryFault::BuildsOnAbove {
                    target: target.clone(),
                    committed_seq: *latest_seq,
                    parent: parent.block_hash,
                    parent_seq: parent.sequence_number,
                }));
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
        let Statement::RecoveryCommitment {
            target,
            latest_hash,
            latest_seq,
            ..
        } = &statement
        else {
            continue;
        };
        let Some(current) = latest.get(target).cloned() else {
            continue;
        };
        if current != *genesis
            && dag.lookup_unsafe(&current)?.sequence_number > *latest_seq
            && !kept_by(&statement, Some(&current), dag)?
        {
            let committed = if latest_hash.is_empty() {
                genesis.clone()
            } else {
                latest_hash.clone()
            };
            tracing::debug!(
                target: LOG_TARGET,
                target_validator = %short(target),
                latest = %short(&current),
                cited = %short(&committed),
                committed_seq = latest_seq,
                "Citing a target at the block committed to, not its latest"
            );
            latest.insert(target.clone(), committed);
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

/// The commitments this validator, `own`, carries in its next block, which
/// cites `justifications` and builds on `parents` over `floor`: every live one
/// its previous block carries that the target's block it depends on does not
/// keep, then one for each kept intent of another validator whose target it
/// holds no live commitment for, naming the target's block it depends on,
/// unless a later block of the target is finalized at `floor`. It judges them
/// as validation judges the block, by [`depended_on`]. A commitment for itself would hold its
/// own next block to an older one of its blocks, which it would sign again.
/// A recovery this node already holds needs no commitment: none made now
/// can count toward it, and no later block would keep it.
#[allow(clippy::too_many_arguments)]
pub fn owed_commitments(
    own: &[u8],
    intents: &[RecoveryIntent],
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    parents: &[BlockHash],
    bonds: &[models::rust::casper::protocol::casper_message::Bond],
    floor: Option<&BlockHash>,
    dag: &KeyValueDagRepresentation,
    genesis: &BlockHash,
    block_number: i64,
    epoch_length: i32,
) -> Result<Owed, CasperError> {
    let depended = |validator: &[u8]| depended_on(justifications, parents, validator, genesis, dag);
    let previous = match depended(own)? {
        Some((hash, _)) => {
            let number = dag.lookup_unsafe(&hash)?.block_number;
            dag.recovery_commitments.commitments_of(number, &hash)?
        }
        None => Vec::new(),
    };
    if previous.is_empty() && intents.is_empty() {
        return Ok(Owed::default());
    }
    let epoch =
        crate::rust::committee_handoff::FloorCommittees::epoch_of(block_number, epoch_length)?;
    let mut owed = Owed::default();
    for statement in previous {
        let Statement::RecoveryCommitment {
            target,
            recovery_id,
            latest_seq,
            since_epoch,
            ..
        } = &statement
        else {
            continue;
        };
        let (target_v, id) = (short(target), short(recovery_id));
        let depended_on_target = depended(target)?.map(|(hash, _)| hash);
        let depended_on_shown = short_or_none(depended_on_target.as_deref());
        if !live_in(*since_epoch, epoch) {
            tracing::info!(
                target: LOG_TARGET,
                target_validator = %target_v,
                recovery_id = %id,
                since_epoch,
                epoch,
                "A recovery commitment lapsed; this validator no longer carries it"
            );
        } else if kept_by(&statement, depended_on_target.as_ref(), dag)? {
            tracing::info!(
                target: LOG_TARGET,
                target_validator = %target_v,
                recovery_id = %id,
                kept_by = %depended_on_shown,
                "A recovery commitment was kept by its target's recovery; this validator no \
                 longer carries it"
            );
        } else {
            tracing::debug!(
                target: LOG_TARGET,
                target_validator = %target_v,
                recovery_id = %id,
                committed_seq = latest_seq,
                depended_on = %depended_on_shown,
                "Restating a live recovery commitment"
            );
            owed.restated.push(statement);
        }
    }
    for intent in intents {
        let (target_v, id) = (short(&intent.validator), short(&intent.recovery_id));
        let skip = |reason: &str| {
            tracing::debug!(
                target: LOG_TARGET,
                target_validator = %target_v,
                recovery_id = %id,
                reason,
                "Making no recovery commitment for a kept intent"
            );
        };
        if owed.restated.iter().any(|statement| {
            matches!(statement, Statement::RecoveryCommitment { target, .. } if *target == intent.validator)
        }) {
            skip("a live commitment to its validator is restated");
            continue;
        }
        if !bonds.iter().any(|bond| bond.validator == intent.validator) {
            skip("its validator is not bonded in this block");
            continue;
        }
        if intent.validator.as_ref() == own {
            skip("it is this validator's own intent");
            continue;
        }
        if dag
            .recovery_commitments
            .holds_recovery(&intent.validator, &intent.recovery_id)?
        {
            skip("this node holds its recovery");
            continue;
        }
        let (latest_hash, latest_seq) = match depended(&intent.validator)? {
            Some(depended) => depended,
            None => (ByteString::new(), 0),
        };
        let named = (!latest_hash.is_empty()).then_some(&latest_hash);
        if finalized_block_above(floor, &intent.validator, named, latest_seq, dag)?.is_some() {
            skip("this block's floor finalizes a later block of its validator");
            continue;
        }
        tracing::info!(
            target: LOG_TARGET,
            target_validator = %target_v,
            recovery_id = %id,
            names = %short_or_none(named.map(|hash| hash.as_ref())),
            named_seq = latest_seq,
            since_epoch = epoch,
            "Making a recovery commitment"
        );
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
    block.body.statements.iter().filter(move |statement| {
        matches!(statement, Statement::RecoveryCommitment { .. })
            && !made_before.contains(statement)
    })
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

        for (stakes, committing, ppm, expected) in [
            (&[10, 10, 10][..], 1, 100_000, false),
            (&[10, 10, 10][..], 2, 100_000, true),
            (&[10, 10, 10][..], 1, 670_000, false),
            (&[10, 10, 10][..], 2, 670_000, true),
            (&[10, 10, 10, 10][..], 1, 100_000, false),
            (&[10, 10, 10, 10][..], 2, 100_000, true),
            (&[10, 10, 10, 10][..], 2, 670_000, false),
            (&[10, 10, 10, 10][..], 3, 670_000, true),
            (&[10, 10, 10, 10][..], 1, 0, false),
            (&[10, 10, 10, 10][..], 2, 0, true),
            (&[10, 10][..], 1, 100_000, true),
            // 11 of 20 is exactly (1 + θ)/2, which is not more.
            (&[10, 11, 9][..], 1, 100_000, false),
            (&[10, 11, 9][..], 2, 100_000, true),
        ] {
            assert_eq!(
                quorum(stakes, committing, ppm),
                expected,
                "stakes {stakes:?}, {committing} committing, θ {ppm} ppm"
            );
        }
    }

    #[test]
    fn a_commitment_binds_through_the_epoch_after_the_one_it_was_made_in() {
        assert!(live_in(4, 4));
        assert!(live_in(4, 5));
        assert!(!live_in(4, 6));
    }

    /// A peer's answer counts only for the check it answers, on its chain,
    /// naming a block the asker signed; and since the asker chooses the id,
    /// it never passes for a recovery intent of the peer.
    #[test]
    fn an_answer_counts_only_for_its_check_and_a_block_the_asker_signed() {
        use models::rust::block_implicits::get_random_block_default;

        use crate::rust::util::proto_util::block_commitment;

        let new_identity = || {
            let (secret, _) = Secp256k1.new_key_pair();
            ValidatorIdentity::new(&secret)
        };
        let (asker, peer) = (new_identity(), new_identity());
        let own = asker.public_key.bytes.clone();
        let chain: BlockHash = Bytes::from_static(&[1; 32]);
        let other_chain: BlockHash = Bytes::from_static(&[9; 32]);
        let block_of = |identity: &ValidatorIdentity, chain: &BlockHash| {
            let mut block = get_random_block_default();
            block.header.chain_id = chain.clone();
            block_commitment(&identity.sign_block(&block))
        };
        let mut check = StartCheck::new(true);
        let intent = check.intent(&asker, &chain);
        assert!(signed_for(&intent, &chain));

        let named = block_of(&asker, &chain);
        let answer = sign_answer(&peer, &intent, Some(named.clone()), &chain);
        let mut forged = named.clone();
        forged.seq_num += 1;
        let mut altered = answer.clone();
        altered.latest = None;
        let another_check = StartCheck::new(true).intent(&asker, &chain);
        for refused in [
            sign_answer(&peer, &intent, Some(forged), &chain),
            sign_answer(&peer, &intent, Some(block_of(&peer, &chain)), &chain),
            sign_answer(&peer, &intent, Some(block_of(&asker, &other_chain)), &chain),
            sign_answer(&peer, &intent, None, &other_chain),
            sign_answer(&peer, &another_check, None, &chain),
            altered,
        ] {
            assert!(!check.note(&own, refused, &chain));
        }
        assert!(check.answers.is_empty());

        let as_an_intent = RecoveryIntent {
            validator: answer.validator.clone(),
            recovery_id: answer.recovery_id.clone(),
            anchor_hash: commitment_hash(&named),
            sig: answer.sig.clone(),
        };
        assert!(!signed_for(&as_an_intent, &chain));
        assert!(check.note(&own, answer, &chain));
        assert_eq!(check.answers.len(), 1);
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
