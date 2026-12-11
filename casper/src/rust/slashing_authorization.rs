//! Authorization of `Slash` system deploys.
//!
//! A slash carries its own evidence: two blocks one sender signed at one
//! sequence number, each with the previous block it names and the statements
//! it carries. The proposer and every receiver apply the same rule to
//! it, and the rule reads only the evidence and the stake a slash can take
//! at the block's floor, its bonds and any stake in quarantine, so honest
//! nodes reach the same verdict whatever order they saw the equivocation in
//! and whichever of its blocks they hold.

use std::collections::{BTreeSet, HashMap, HashSet};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::dag::recovery_lines::recovery_id_of;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, EquivocationEvidence, ProcessedSystemDeploy, SystemDeployData,
};
use models::rust::validator::{self, Validator};
use num_bigint::BigInt;

use crate::rust::casper::CasperSnapshot;
use crate::rust::errors::CasperError;
use crate::rust::util::proto_util;
use crate::rust::validate::Validate;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlashAuthError {
    #[error("slash deploy issuer does not match block sender (block={block_hash}, issuer={issuer}, sender={sender})")]
    IssuerMismatch {
        block_hash: String,
        issuer: String,
        sender: String,
    },
    #[error("slash evidence is not an equivocation: {reason}")]
    NotAnEquivocation { reason: &'static str },
    #[error("slash deploy target {validator} holds no stake a slash can take")]
    NothingToSlash { validator: String },
    #[error("duplicate slash deploy target in block (validator {validator})")]
    DuplicateTarget { validator: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct AuthorizedSlashCandidate {
    pub offender: Validator,
    pub evidence: EquivocationEvidence,
}

/// Predecessor of a sequence number used as the *exclusive* lower bound for
/// self-justification walks. The boundary is `seq_num <= 0`, not `<= 1`:
/// sequence 1 is a valid genesis-child and must round-trip to `Some(0)`.
pub fn checked_base_seq(seq_num: i32) -> Option<i32> {
    if seq_num <= 0 {
        None
    } else {
        Some(seq_num - 1)
    }
}

/// Successor of a `u64` sequence width, narrowed to the wire-format `i32`.
/// The double check (`u64::checked_add` then `i32::try_from`) saturates to
/// `None` on either u64 overflow or i32 truncation — silently wrapping would
/// let an attacker craft a sequence-number rollover.
pub fn checked_next_seq(max_seq: u64) -> Option<i32> {
    max_seq
        .checked_add(1)
        .and_then(|seq| i32::try_from(seq).ok())
}

/// The validator `evidence` proves equivocated on the chain `chain_id` of
/// shard `shard_id`: both commitments hash to blocks their common sender
/// signed for that chain, at one sequence number, and the two hashes differ
/// and are in order. The two blocks name one previous block, so they are where
/// the sender's chains part, and they carry the same recovery or none: blocks
/// carrying different recoveries stand on different lines of their sender,
/// as the DAG judges them, and are no equivocation.
pub fn equivocator_proven_by(
    evidence: &EquivocationEvidence,
    shard_id: &str,
    chain_id: &[u8],
) -> Result<Validator, SlashAuthError> {
    let reject = |reason| Err(SlashAuthError::NotAnEquivocation { reason });
    let (first, second) = (&evidence.first, &evidence.second);
    if [first, second]
        .iter()
        .any(|block| block.shard_id != shard_id || block.header.chain_id != chain_id)
    {
        return reject("a block belongs to another shard or chain");
    }
    if first.sender != second.sender {
        return reject("the blocks have different senders");
    }
    if first.sender.len() != validator::LENGTH {
        return reject("the sender is not a validator key");
    }
    if first.seq_num != second.seq_num {
        return reject("the blocks have different sequence numbers");
    }
    let first_hash = proto_util::commitment_hash(first);
    let second_hash = proto_util::commitment_hash(second);
    if first_hash == second_hash {
        return reject("the two blocks are one block");
    }
    if first_hash > second_hash {
        return reject("the blocks are not ordered by hash");
    }
    if !Validate::commitment_signature(first, &first_hash)
        || !Validate::commitment_signature(second, &second_hash)
    {
        return reject("a block is not signed by its sender");
    }
    let (Some(first_previous), Some(second_previous)) = (
        proto_util::linked_previous(&evidence.first_link, first),
        proto_util::linked_previous(&evidence.second_link, second),
    ) else {
        return reject("a block's previous block or statements are not shown");
    };
    if first_previous != second_previous {
        return reject("the blocks do not name one previous block");
    }
    if recovery_id_of(&evidence.first_link.statements)
        != recovery_id_of(&evidence.second_link.statements)
    {
        return reject("a recovery separates the blocks");
    }
    Ok(first.sender.clone())
}

/// The evidence for the equivocation `invalid` is stored with: the pair of
/// blocks below it and its sibling where the sender's two chains part, which
/// name one previous block.
fn evidence_for(
    invalid: &BlockMetadata,
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
) -> Result<EquivocationEvidence, CasperError> {
    let sibling = invalid.equivocates.clone().ok_or_else(|| {
        CasperError::RuntimeError(format!(
            "invalid block {} is stored without its pair",
            hex::encode(&invalid.block_hash)
        ))
    })?;
    let (mut a, mut b) = (invalid.block_hash.clone(), sibling);
    loop {
        match (dag.self_justification(&a)?, dag.self_justification(&b)?) {
            (Some(below_a), Some(below_b)) if below_a != below_b => {
                a = below_a;
                b = below_b;
            }
            _ => break,
        }
    }
    let body = |hash: &BlockHash| {
        block_store.get(hash)?.ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "block {} of a recorded equivocation is not in the block store",
                hex::encode(hash)
            ))
        })
    };
    proto_util::equivocation_evidence(&body(&a)?, &body(&b)?).ok_or_else(|| {
        CasperError::RuntimeError(format!(
            "a block of the equivocation recorded on {} does not name its sender",
            hex::encode(&invalid.block_hash)
        ))
    })
}

/// The slashes the block being built issues: one per offender this node
/// holds an equivocation of and `slashable` holds stake for, with evidence
/// every receiver authorizes. Where an offender has several, the one recorded
/// on the lowest block hash is used, so every node holding the same
/// equivocations issues the same slashes.
pub fn authorized_slash_candidates(
    snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    slashable: &HashMap<Validator, BigInt>,
) -> Result<Vec<AuthorizedSlashCandidate>, CasperError> {
    let offenders: BTreeSet<&Validator> = slashable.keys().collect();
    let mut candidates = Vec::new();
    for offender in offenders {
        let mut recorded = snapshot.dag.equivocations_of(offender)?;
        recorded.sort_by(|left, right| left.block_hash.cmp(&right.block_hash));
        for invalid in recorded {
            let evidence = evidence_for(&invalid, &snapshot.dag, block_store)?;
            if equivocator_proven_by(
                &evidence,
                &snapshot.on_chain_state.shard_conf.shard_name,
                &snapshot.chain_id,
            )
            .is_ok()
            {
                candidates.push(AuthorizedSlashCandidate {
                    offender: offender.clone(),
                    evidence,
                });
                break;
            }
        }
    }
    Ok(candidates)
}

/// Every succeeded `Slash` system deploy in `block` must be issued by the
/// block's sender, carry evidence that proves an equivocation on the chain
/// `chain_id` of shard `shard_id`, target a validator `slashable` holds stake
/// for, and be the block's only slash of that validator. Any violation
/// rejects the block as `InvalidBlock::UnauthorizedSlashDeploy`.
pub fn validate_received_slash_deploys(
    block: &BlockMessage,
    slashable: &HashMap<Validator, BigInt>,
    shard_id: &str,
    chain_id: &[u8],
) -> Result<(), CasperError> {
    let mut slashed = HashSet::new();
    for system_deploy in &block.body.system_deploys {
        let ProcessedSystemDeploy::Succeeded {
            system_deploy:
                SystemDeployData::Slash {
                    evidence,
                    issuer_public_key,
                },
            ..
        } = system_deploy
        else {
            continue;
        };

        if issuer_public_key.bytes.is_empty() || issuer_public_key.bytes != block.sender {
            return Err(SlashAuthError::IssuerMismatch {
                block_hash: hex::encode(&block.block_hash),
                issuer: hex::encode(&issuer_public_key.bytes),
                sender: hex::encode(&block.sender),
            }
            .into());
        }
        let offender = equivocator_proven_by(evidence, shard_id, chain_id)?;
        if !slashable
            .get(&offender)
            .is_some_and(|stake| *stake > BigInt::from(0))
        {
            return Err(SlashAuthError::NothingToSlash {
                validator: hex::encode(&offender),
            }
            .into());
        }
        if !slashed.insert(offender.clone()) {
            return Err(SlashAuthError::DuplicateTarget {
                validator: hex::encode(&offender),
            }
            .into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::{
        BlockCommitment, EvidenceLink, Justification, Statement,
    };
    use prost::bytes::Bytes;

    use super::*;

    const SHARD: &str = "root";
    const CHAIN: [u8; 32] = [0xC1; 32];
    const PREVIOUS: [u8; 32] = [0xAA; 32];

    /// A block of `shard` and `chain` at `seq_num` signed by the key
    /// `secret`, distinguished by `nonce`, naming `previous` as its sender's
    /// previous block and carrying `statements`.
    fn block_for(
        secret: &PrivateKey,
        seq_num: i32,
        nonce: u8,
        shard: &str,
        chain: &[u8],
        previous: &[u8],
        statements: Vec<Statement>,
    ) -> BlockMessage {
        let secp = Secp256k1;
        let mut block = get_random_block_default();
        block.sender = secp.to_public(secret).bytes.into();
        block.sig_algorithm = Secp256k1::name();
        block.seq_num = seq_num;
        block.extra_bytes = vec![nonce].into();
        block.shard_id = shard.to_string();
        block.header.chain_id = chain.to_vec().into();
        block.justifications = vec![Justification {
            validator: block.sender.clone(),
            latest_block_hash: Bytes::copy_from_slice(previous),
        }];
        block.body.statements = statements;
        let hash = proto_util::hash_block(&block);
        block.sig = secp.sign(&hash, &secret.bytes).into();
        block
    }

    /// A block's commitment and link.
    fn shown(block: &BlockMessage) -> (BlockCommitment, EvidenceLink) {
        (
            proto_util::block_commitment(block),
            proto_util::evidence_link(block).expect("the block names its sender"),
        )
    }

    fn signed_for(
        secret: &PrivateKey,
        seq_num: i32,
        nonce: u8,
        shard: &str,
        chain: &[u8],
    ) -> (BlockCommitment, EvidenceLink) {
        shown(&block_for(
            secret,
            seq_num,
            nonce,
            shard,
            chain,
            &PREVIOUS,
            Vec::new(),
        ))
    }

    fn signed_commitment(
        secret: &PrivateKey,
        seq_num: i32,
        nonce: u8,
    ) -> (BlockCommitment, EvidenceLink) {
        signed_for(secret, seq_num, nonce, SHARD, &CHAIN)
    }

    fn in_order(
        (first, first_link): (BlockCommitment, EvidenceLink),
        (second, second_link): (BlockCommitment, EvidenceLink),
    ) -> EquivocationEvidence {
        EquivocationEvidence {
            first,
            second,
            first_link,
            second_link,
        }
    }

    fn ordered(
        a: (BlockCommitment, EvidenceLink),
        b: (BlockCommitment, EvidenceLink),
    ) -> EquivocationEvidence {
        if proto_util::commitment_hash(&a.0) < proto_util::commitment_hash(&b.0) {
            in_order(a, b)
        } else {
            in_order(b, a)
        }
    }

    fn key(byte: u8) -> PrivateKey { PrivateKey::from_bytes(&[byte; 32]) }

    fn recovery() -> Statement {
        Statement::Recovery {
            recovery_id: Bytes::from_static(&[7; 32]),
            recovered_to: Bytes::copy_from_slice(&PREVIOUS),
            unheard: Vec::new(),
        }
    }

    #[test]
    fn two_signed_blocks_at_one_sequence_number_prove_their_sender() {
        let secret = key(0x11);
        let evidence = ordered(
            signed_commitment(&secret, 4, 1),
            signed_commitment(&secret, 4, 2),
        );
        assert_eq!(
            equivocator_proven_by(&evidence, SHARD, &CHAIN),
            Ok(evidence.first.sender.clone())
        );
    }

    /// Two blocks of one recovery at one sequence number are an equivocation
    /// like any other; a recovery and a block it left behind are none, nor
    /// are two recoveries with different ids, two blocks that do not name one
    /// previous block, or a block whose previous block or statements its
    /// evidence does not show.
    #[test]
    fn a_slash_cites_where_the_chains_part_and_no_recovery_separates() {
        let secret = key(0x11);
        let plain = |nonce| {
            shown(&block_for(
                &secret,
                4,
                nonce,
                SHARD,
                &CHAIN,
                &PREVIOUS,
                Vec::new(),
            ))
        };
        let recovering = |nonce| {
            shown(&block_for(
                &secret,
                4,
                nonce,
                SHARD,
                &CHAIN,
                &PREVIOUS,
                vec![recovery()],
            ))
        };
        let elsewhere = shown(&block_for(
            &secret,
            4,
            3,
            SHARD,
            &CHAIN,
            &[0xBB; 32],
            Vec::new(),
        ));

        let twin_recoveries = ordered(recovering(1), recovering(2));
        assert_eq!(
            equivocator_proven_by(&twin_recoveries, SHARD, &CHAIN),
            Ok(twin_recoveries.first.sender.clone())
        );

        let later_recovery = shown(&block_for(&secret, 4, 4, SHARD, &CHAIN, &PREVIOUS, vec![
            Statement::Recovery {
                recovery_id: Bytes::from_static(&[9; 32]),
                recovered_to: Bytes::copy_from_slice(&PREVIOUS),
                unheard: Vec::new(),
            },
        ]));

        let mut hidden = ordered(plain(1), plain(2));
        hidden.first_link.statements.push(recovery());
        for (name, evidence, reason) in [
            (
                "one recovery",
                ordered(plain(1), recovering(2)),
                "a recovery separates the blocks",
            ),
            (
                "recoveries with different ids",
                ordered(recovering(1), later_recovery),
                "a recovery separates the blocks",
            ),
            (
                "different previous blocks",
                ordered(plain(1), elsewhere),
                "the blocks do not name one previous block",
            ),
            (
                "statements the block does not carry",
                hidden,
                "a block's previous block or statements are not shown",
            ),
        ] {
            assert_eq!(
                equivocator_proven_by(&evidence, SHARD, &CHAIN),
                Err(SlashAuthError::NotAnEquivocation { reason }),
                "{name}"
            );
        }
    }

    #[test]
    fn evidence_that_is_not_an_equivocation_is_rejected() {
        let secret = key(0x11);
        let a = signed_commitment(&secret, 4, 1);
        let b = signed_commitment(&secret, 4, 2);
        let pair = ordered(a.clone(), b.clone());

        let same_block = in_order(a.clone(), a.clone());
        let different_seq = ordered(a.clone(), signed_commitment(&secret, 5, 2));
        let different_sender = ordered(a.clone(), signed_commitment(&key(0x22), 4, 2));
        let unordered = EquivocationEvidence {
            first: pair.second.clone(),
            second: pair.first.clone(),
            first_link: pair.second_link.clone(),
            second_link: pair.first_link.clone(),
        };
        let mut forged = pair.clone();
        forged.second.sig = signed_commitment(&key(0x22), 4, 2).0.sig;
        let mut altered_block = b.clone();
        altered_block.0.post_state_hash = vec![0xAB; 32].into();
        let altered = ordered(a.clone(), altered_block);
        let short_sender = {
            let (mut a, mut b) = (a.clone(), b.clone());
            a.0.sender = vec![0x04; 33].into();
            b.0.sender = a.0.sender.clone();
            ordered(a, b)
        };
        let other_shard = ordered(a.clone(), signed_for(&secret, 4, 2, "other", &CHAIN));
        let other_chain = ordered(a.clone(), signed_for(&secret, 4, 2, SHARD, &[0xC2; 32]));

        for (name, evidence, reason) in [
            (
                "a sender that is not a validator key",
                short_sender,
                "the sender is not a validator key",
            ),
            (
                "a block of another shard",
                other_shard,
                "a block belongs to another shard or chain",
            ),
            (
                "a block of another chain",
                other_chain,
                "a block belongs to another shard or chain",
            ),
            ("same block", same_block, "the two blocks are one block"),
            (
                "different sequence numbers",
                different_seq,
                "the blocks have different sequence numbers",
            ),
            (
                "different senders",
                different_sender,
                "the blocks have different senders",
            ),
            ("unordered", unordered, "the blocks are not ordered by hash"),
            (
                "forged signature",
                forged,
                "a block is not signed by its sender",
            ),
            (
                "content altered after signing",
                altered,
                "a block is not signed by its sender",
            ),
        ] {
            assert_eq!(
                equivocator_proven_by(&evidence, SHARD, &CHAIN),
                Err(SlashAuthError::NotAnEquivocation { reason }),
                "{name}"
            );
        }
    }
}

// Kani proofs — symbolic-model-check the sequence-number helpers.
// CI does not currently run kani; run locally with `cargo kani -p casper`.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn checked_base_seq_rejects_nonpositive() {
        let seq: i32 = kani::any();
        kani::assume(seq <= 0);
        assert_eq!(checked_base_seq(seq), None);
    }

    #[kani::proof]
    fn checked_base_seq_matches_positive_i32_predecessor() {
        let seq: i32 = kani::any();
        kani::assume(seq > 0);
        assert_eq!(checked_base_seq(seq), Some(seq - 1));
    }

    #[kani::proof]
    fn checked_next_seq_matches_i32_successor() {
        let seq: u64 = kani::any();
        let expected = seq.checked_add(1).and_then(|next| i32::try_from(next).ok());
        assert_eq!(checked_next_seq(seq), expected);
    }
}
