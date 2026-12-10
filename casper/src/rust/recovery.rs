//! A validator whose restore lost both its latest blocks and its signing
//! record asks its peers which of its blocks they hold; this is that request.

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, RecoveryIntent, RecoveryState, Statement,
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
        Statement::CommitteeHandoff { .. } => None,
    }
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
/// for, naming the target's block it cites as latest, and cites no block of a
/// target above the sequence number it committed to.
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
    let inherited: Vec<Statement> = previous
        .into_iter()
        .filter(|statement| promise(statement).is_some_and(|p| live_in(p.since_epoch, epoch)))
        .collect();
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
        if current != *genesis && dag.lookup_unsafe(&current)?.sequence_number > p.latest_seq {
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

/// The commitments this validator's next block carries: every live one its
/// latest block carries, then one for each kept intent whose target it holds
/// no live commitment for, naming the target's block `justifications` cite.
pub fn owed_commitments(
    own_latest: Option<&BlockHash>,
    intents: &[RecoveryIntent],
    justifications: &[models::rust::casper::protocol::casper_message::Justification],
    bonds: &[models::rust::casper::protocol::casper_message::Bond],
    dag: &KeyValueDagRepresentation,
    genesis: &BlockHash,
    block_number: i64,
    epoch_length: i32,
) -> Result<Vec<Statement>, CasperError> {
    let previous = match own_latest.filter(|hash| *hash != genesis) {
        Some(hash) => {
            let number = dag.lookup_unsafe(hash)?.block_number;
            dag.recovery_commitments.commitments_of(number, hash)?
        }
        None => Vec::new(),
    };
    if previous.is_empty() && intents.is_empty() {
        return Ok(Vec::new());
    }
    let epoch =
        crate::rust::committee_handoff::FloorCommittees::epoch_of(block_number, epoch_length)?;
    let mut owed: Vec<Statement> = previous
        .into_iter()
        .filter(|statement| promise(statement).is_some_and(|p| live_in(p.since_epoch, epoch)))
        .collect();
    for intent in intents {
        let committed = owed
            .iter()
            .any(|statement| promise(statement).is_some_and(|p| *p.target == intent.validator));
        let bonded = bonds.iter().any(|bond| bond.validator == intent.validator);
        if committed || !bonded {
            continue;
        }
        let cited = justifications
            .iter()
            .find(|justification| justification.validator == intent.validator)
            .map(|justification| justification.latest_block_hash.clone())
            .filter(|hash| hash != genesis);
        let (latest_hash, latest_seq) = match cited {
            Some(hash) => {
                let seq = dag.lookup_unsafe(&hash)?.sequence_number;
                (hash, seq)
            }
            None => (ByteString::new(), 0),
        };
        owed.push(Statement::RecoveryCommitment {
            target: intent.validator.clone(),
            recovery_id: intent.recovery_id.clone(),
            latest_hash,
            latest_seq,
            since_epoch: epoch,
        });
    }
    Ok(owed)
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
