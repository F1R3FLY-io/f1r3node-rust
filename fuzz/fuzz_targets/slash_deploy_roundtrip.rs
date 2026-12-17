//! `slash_deploy_roundtrip` — proto idempotency for `SystemDeployData::Slash`.
//!
//! Invariant: `from_proto(slash.to_proto()) == slash` for every slash whose
//! evidence is two arbitrary block commitments and their links, an arbitrary
//! false recovery commitment, or an arbitrary nay's block and claim. No input
//! is filtered: every field takes any value of its type, and the slash carries
//! it unchecked.

#![no_main]

use crypto::rust::hash::merkle::MerkleProof;
use crypto::rust::public_key::PublicKey;
use libfuzzer_sys::fuzz_target;
use models::rust::casper::protocol::casper_message::{
    BlockCommitment, ClaimFamily, ClaimId, Contradiction, DishonestVoteEvidence,
    EquivocationEvidence, EvidenceLink, FinalizedFloor, FreezeInterval, Header, Justification,
    JustificationEntry, LinkedBlock, LyingCommitmentEvidence, OverflowTestimony,
    ProcessedSystemDeploy, Rejoin, SlashEvidence, Statement, SystemDeployData,
};
use prost::bytes::Bytes;
use shared::rust::token_amount::TokenAmount;

fn amount(wire: [u8; 32]) -> TokenAmount {
    TokenAmount::from_wire(&wire).expect("every 32-byte value is a token amount")
}

#[derive(arbitrary::Arbitrary, Debug)]
enum FamilyInput {
    Eject,
    Rejoin,
    Overflow,
}

#[derive(arbitrary::Arbitrary, Debug)]
struct ClaimInput {
    family: FamilyInput,
    target: Vec<u8>,
    opened_at: i64,
    proposer: Vec<u8>,
}

impl ClaimInput {
    fn claim(self) -> ClaimId {
        ClaimId {
            family: match self.family {
                FamilyInput::Eject => ClaimFamily::Eject,
                FamilyInput::Rejoin => ClaimFamily::Rejoin,
                FamilyInput::Overflow => ClaimFamily::Overflow,
            },
            target: self.target.into(),
            opened_at: self.opened_at,
            proposer: self.proposer.into(),
        }
    }
}

#[derive(arbitrary::Arbitrary, Debug)]
struct TestimonyInput {
    amount: [u8; 32],
    floor_number: i64,
    claimed_total: [u8; 32],
    freezes: Vec<(i64, Vec<u8>, Option<(i64, [u8; 32])>)>,
}

impl TestimonyInput {
    fn testimony(self) -> OverflowTestimony {
        OverflowTestimony {
            amount: amount(self.amount),
            floor_number: self.floor_number,
            claimed_total: amount(self.claimed_total),
            freezes: self
                .freezes
                .into_iter()
                .map(|(from, from_hash, rejoin)| FreezeInterval {
                    from,
                    from_hash: from_hash.into(),
                    rejoin: rejoin.map(|(at, topup)| Rejoin {
                        at,
                        topup: amount(topup),
                    }),
                })
                .collect(),
        }
    }
}

#[derive(arbitrary::Arbitrary, Debug)]
struct VoteInput {
    claim: ClaimInput,
    yea: bool,
    testimony: Option<TestimonyInput>,
}

#[derive(arbitrary::Arbitrary, Debug)]
struct CommitmentInput {
    parents: Vec<Vec<u8>>,
    timestamp: i64,
    version: i64,
    header_extra_bytes: Vec<u8>,
    chain_id: Vec<u8>,
    pre_state_hash: Vec<u8>,
    post_state_hash: Vec<u8>,
    bonds_root: [u8; 32],
    justifications_root: [u8; 32],
    block_number: i64,
    rejected_root: [u8; 32],
    applied_from_scope_root: [u8; 32],
    statements_root: [u8; 32],
    floor: Option<(Vec<u8>, i64, Vec<u8>, i64)>,
    merge_base: Vec<u8>,
    body_extra_bytes: Vec<u8>,
    sender: Vec<u8>,
    sig_algorithm: String,
    seq_num: i32,
    shard_id: String,
    extra_bytes: Vec<u8>,
    deploys_root: [u8; 32],
    sig: Vec<u8>,
}

impl CommitmentInput {
    fn commitment(self) -> BlockCommitment {
        BlockCommitment {
            header: Header {
                parents_hash_list: self.parents.into_iter().map(Bytes::from).collect(),
                timestamp: self.timestamp,
                version: self.version,
                extra_bytes: self.header_extra_bytes.into(),
                chain_id: self.chain_id.into(),
            },
            pre_state_hash: self.pre_state_hash.into(),
            post_state_hash: self.post_state_hash.into(),
            bonds_root: self.bonds_root,
            justifications_root: self.justifications_root,
            block_number: self.block_number,
            rejected_root: self.rejected_root,
            applied_from_scope_root: self.applied_from_scope_root,
            statements_root: self.statements_root,
            floor: self.floor.map(
                |(floor_hash, floor_number, frontier_hash, frontier_number)| FinalizedFloor {
                    floor_hash: floor_hash.into(),
                    floor_number,
                    frontier_hash: frontier_hash.into(),
                    frontier_number,
                },
            ),
            merge_base: self.merge_base.into(),
            body_extra_bytes: self.body_extra_bytes.into(),
            sender: self.sender.into(),
            sig_algorithm: self.sig_algorithm,
            seq_num: self.seq_num,
            shard_id: self.shard_id,
            extra_bytes: self.extra_bytes.into(),
            deploys_root: self.deploys_root,
            sig: self.sig.into(),
        }
    }
}

#[derive(arbitrary::Arbitrary, Debug)]
struct LinkInput {
    justification_count: u32,
    justifications_tree: [u8; 32],
    validator: Vec<u8>,
    previous: Vec<u8>,
    index: u32,
    siblings: Vec<([u8; 32], bool)>,
    recovery: Option<(Vec<u8>, Vec<u8>)>,
    votes: Vec<VoteInput>,
    withheld_roots: Vec<[u8; 32]>,
}

impl LinkInput {
    fn link(self) -> EvidenceLink {
        EvidenceLink {
            justification_count: self.justification_count,
            justifications_tree: self.justifications_tree,
            previous: JustificationEntry {
                justification: Justification {
                    validator: self.validator.into(),
                    latest_block_hash: self.previous.into(),
                },
                proof: MerkleProof {
                    index: self.index,
                    siblings: self.siblings,
                },
            },
            statements: self
                .recovery
                .into_iter()
                .map(|(recovery_id, recovered_to)| Statement::Recovery {
                    recovery_id: recovery_id.into(),
                    recovered_to: recovered_to.into(),
                    unheard: Vec::new(),
                })
                .chain(self.votes.into_iter().map(|vote| Statement::Vote {
                    claim: vote.claim.claim(),
                    yea: vote.yea,
                    testimony: vote.testimony.map(TestimonyInput::testimony),
                }))
                .collect(),
            withheld_roots: self.withheld_roots,
        }
    }
}

#[derive(arbitrary::Arbitrary, Debug)]
struct LinkedInput {
    block: CommitmentInput,
    link: LinkInput,
}

impl LinkedInput {
    fn linked(self) -> LinkedBlock {
        LinkedBlock {
            block: self.block.commitment(),
            link: self.link.link(),
        }
    }
}

#[derive(arbitrary::Arbitrary, Debug)]
enum EvidenceInput {
    Equivocation {
        first: CommitmentInput,
        second: CommitmentInput,
        first_link: LinkInput,
        second_link: LinkInput,
    },
    Lie {
        block: LinkedInput,
        previous: Option<LinkedInput>,
        cited: Option<LinkInput>,
        floor_path: Vec<CommitmentInput>,
        above: Vec<LinkedInput>,
        named: Vec<LinkedInput>,
    },
    DishonestVote {
        vote_block: CommitmentInput,
        claim: ClaimInput,
    },
}

impl EvidenceInput {
    fn evidence(self) -> SlashEvidence {
        match self {
            Self::Equivocation {
                first,
                second,
                first_link,
                second_link,
            } => SlashEvidence::Equivocation(EquivocationEvidence {
                first: first.commitment(),
                second: second.commitment(),
                first_link: first_link.link(),
                second_link: second_link.link(),
            }),
            Self::Lie {
                block,
                previous,
                cited,
                floor_path,
                above,
                named,
            } => SlashEvidence::LyingCommitment(Box::new(LyingCommitmentEvidence {
                block: block.linked(),
                previous: previous.map(LinkedInput::linked),
                contradiction: match cited {
                    Some(cited) => Contradiction::Cited(cited.link().previous),
                    None => Contradiction::Finalized(
                        floor_path
                            .into_iter()
                            .map(CommitmentInput::commitment)
                            .collect(),
                    ),
                },
                above: above.into_iter().map(LinkedInput::linked).collect(),
                named: named.into_iter().map(LinkedInput::linked).collect(),
            })),
            Self::DishonestVote { vote_block, claim } => {
                SlashEvidence::DishonestVote(Box::new(DishonestVoteEvidence {
                    vote_block: vote_block.commitment(),
                    claim: claim.claim(),
                }))
            }
        }
    }
}

#[derive(arbitrary::Arbitrary, Debug)]
struct Input {
    evidence: EvidenceInput,
    issuer_public_key: Vec<u8>,
}

fuzz_target!(|input: Input| {
    let processed = ProcessedSystemDeploy::Succeeded {
        event_list: Vec::new(),
        system_deploy: SystemDeployData::create_slash(
            input.evidence.evidence(),
            PublicKey::from_bytes(&Bytes::from(input.issuer_public_key)),
        ),
    };

    let decoded = ProcessedSystemDeploy::from_proto(processed.clone().to_proto())
        .expect("slash deploy roundtrip");

    assert_eq!(decoded, processed);
});
