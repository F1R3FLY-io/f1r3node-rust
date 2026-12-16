//! Claims recorded in PoS state, and the votes cast on them.

use std::collections::HashMap;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, ClaimId, OverflowTestimony, Statement,
};
use models::rust::validator::Validator;
use shared::rust::token_amount::TokenAmount;

use super::bucket_view::{Knowledge, LeakyBucketParams};
use crate::rust::errors::CasperError;
use crate::rust::rholang::runtime::FloorState;

#[derive(Clone, Debug, PartialEq)]
pub struct ClaimRecord {
    pub claim: ClaimId,
    pub electorate: Vec<Bond>,
    pub terms: ClaimTerms,
}

/// What a claim asks for, beyond its target, by family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimTerms {
    Eject,
    /// `topup` is paid on success. A rejoin can pass only at a floor up to
    /// `grace_end`, so only votes in blocks up to it can count.
    Rejoin {
        topup: TokenAmount,
        grace_end: i64,
    },
    /// `amount` is paid to the claimant on success.
    Overflow {
        amount: TokenAmount,
    },
}

impl ClaimRecord {
    /// Whether a block numbered `block_number` may still vote on this claim.
    pub fn is_open_at(&self, block_number: i64, claim_deadline: i64) -> bool {
        let within_deadline = self.claim.opened_at.saturating_add(claim_deadline) > block_number;
        match self.terms {
            ClaimTerms::Eject | ClaimTerms::Overflow { .. } => within_deadline,
            ClaimTerms::Rejoin { grace_end, .. } => within_deadline && block_number <= grace_end,
        }
    }

    pub fn may_vote(&self, voter: &Validator) -> bool {
        self.electorate
            .iter()
            .any(|bond| bond.validator == voter && !bond.stake.is_zero())
    }
}

/// A validator proposing a block: the block it last proposed, and the number
/// of the block it is proposing.
pub struct Voter<'a> {
    pub validator: &'a Validator,
    pub last_own_block: Option<&'a BlockHash>,
    pub block_number: i64,
}

/// The votes held blocks carry, read from the DAG's statement index.
pub struct VoteHistory<'a> {
    dag: &'a KeyValueDagRepresentation,
}

impl<'a> VoteHistory<'a> {
    pub fn new(dag: &'a KeyValueDagRepresentation) -> Self { Self { dag } }

    /// The vote `voter` cast on each of `claims` in `at` or in a block below
    /// it on `voter`'s own chain, the latest where it voted more than once. A
    /// vote on another branch of an equivocating voter does not count. A vote
    /// on a claim sits in a block numbered above the one that opened it, so
    /// the walk stops there.
    pub fn votes_at_or_below<'c>(
        &self,
        voter: &Validator,
        at: &BlockHash,
        claims: impl IntoIterator<Item = &'c ClaimId>,
    ) -> Result<HashMap<&'c ClaimId, bool>, CasperError> {
        let claims: Vec<&'c ClaimId> = claims.into_iter().collect();
        let mut votes = HashMap::new();
        let Some(lowest_opened) = claims.iter().map(|claim| claim.opened_at).min() else {
            return Ok(votes);
        };
        let mut cursor = at.clone();
        loop {
            let metadata = self.dag.lookup_unsafe(&cursor)?;
            if metadata.block_number <= lowest_opened || metadata.sender != *voter {
                break;
            }
            for statement in self
                .dag
                .statements
                .votes_of(metadata.block_number, &cursor)?
            {
                if let Statement::Vote { claim, yea, .. } = statement {
                    if let Some(claim) = claims.iter().find(|wanted| ***wanted == claim) {
                        votes.entry(*claim).or_insert(yea);
                    }
                }
            }
            match self.dag.self_justification(&cursor)? {
                Some(next) => cursor = next,
                None => break,
            }
        }
        Ok(votes)
    }

    /// The claims `voter` owes a vote on among `records`, those its block's
    /// floor holds: every one open at that block that `voter` may vote on and
    /// has not voted on, oldest first.
    pub fn owed<'r>(
        &self,
        records: &'r [ClaimRecord],
        voter: &Voter,
        claim_deadline: i64,
    ) -> Result<Vec<&'r ClaimRecord>, CasperError> {
        let eligible: Vec<&ClaimRecord> = records
            .iter()
            .filter(|record| {
                record.is_open_at(voter.block_number, claim_deadline)
                    && record.may_vote(voter.validator)
            })
            .collect();
        let voted = match voter.last_own_block {
            Some(at) => self.votes_at_or_below(
                voter.validator,
                at,
                eligible.iter().map(|record| &record.claim),
            )?,
            None => HashMap::new(),
        };
        let mut owed: Vec<&ClaimRecord> = eligible
            .into_iter()
            .filter(|record| !voted.contains_key(&record.claim))
            .collect();
        owed.sort_by(oldest_first);
        Ok(owed)
    }
}

fn oldest_first(a: &&ClaimRecord, b: &&ClaimRecord) -> std::cmp::Ordering {
    (
        a.claim.opened_at,
        &a.claim.target,
        &a.claim.proposer,
        a.claim.family,
    )
        .cmp(&(
            b.claim.opened_at,
            &b.claim.target,
            &b.claim.proposer,
            b.claim.family,
        ))
}

/// Why `block`'s votes are wrong, if they are, against `floor`, the state of
/// its finalized floor numbered `floor_number`: it must vote on exactly the
/// oldest claims it owes there, as many as the vote list bound allows, once
/// each, and each vote must carry exactly the testimony that floor calls for.
pub fn vote_fault(
    block: &BlockMessage,
    dag: &KeyValueDagRepresentation,
    floor: &FloorState,
    floor_number: i64,
    params: &LeakyBucketParams,
) -> Result<Option<&'static str>, CasperError> {
    let last_own_block = block
        .justifications
        .iter()
        .find(|justification| justification.validator == block.sender)
        .map(|justification| &justification.latest_block_hash);
    let voter = Voter {
        validator: &block.sender,
        last_own_block,
        block_number: block.body.state.block_number,
    };
    let required: Vec<&ClaimRecord> = VoteHistory::new(dag)
        .owed(&floor.claims, &voter, params.claim_deadline_blocks)?
        .into_iter()
        .take(params.vote_list_bound.get() as usize)
        .collect();
    let knowledge = Knowledge::of(floor, floor_number);
    let mut voted: Vec<&ClaimId> = Vec::new();
    for statement in &block.body.statements {
        let Statement::Vote {
            claim,
            yea,
            testimony: carried,
        } = statement
        else {
            continue;
        };
        let Some(record) = required.iter().find(|record| record.claim == *claim) else {
            return Ok(Some("it votes on a claim it does not owe a vote on"));
        };
        if voted.contains(&claim) {
            return Ok(Some("it votes twice on one claim"));
        }
        voted.push(claim);
        if *carried != testimony(record, *yea, &knowledge) {
            return Ok(Some(
                "a vote carries testimony other than its floor calls for",
            ));
        }
    }
    if voted.len() < required.len() {
        return Ok(Some("it withholds a vote it owes"));
    }
    Ok(None)
}

/// What a vote on `record` must carry under the floor `knowledge` records:
/// for a nay on an overflow claim, the amount and what that floor records of
/// the claimant; for anything else, nothing.
pub fn testimony(
    record: &ClaimRecord,
    yea: bool,
    knowledge: &Knowledge,
) -> Option<OverflowTestimony> {
    match &record.terms {
        ClaimTerms::Overflow { amount } if !yea => Some(OverflowTestimony {
            amount: amount.clone(),
            floor_number: knowledge.floor_number(),
            claimed_total: knowledge.claimed_total(&record.claim.target),
            freezes: knowledge.freezes_of(&record.claim.target).to_vec(),
        }),
        _ => None,
    }
}
