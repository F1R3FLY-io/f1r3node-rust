//! Claims recorded in PoS state, and the votes cast on them.

use std::collections::{HashMap, HashSet};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, ClaimId, ClaimOutcome, ClaimResolution, OverflowTestimony, Statement,
    SystemDeployData,
};
use models::rust::validator::Validator;
use num_bigint::BigInt;
use shared::rust::token_amount::TokenAmount;

use super::bucket_view::{Knowledge, LeakyBucketParams};
use crate::rust::errors::CasperError;
use crate::rust::rholang::runtime::FloorState;
use crate::rust::safety::clique_oracle::{ft_decides_exact, FtThreshold};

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

/// What a finalized floor shows: each validator's latest block in its view,
/// who has been slashed by it, who holds a seat on its committee, and what its
/// state records of the buckets.
pub struct FloorView {
    pub hash: BlockHash,
    pub number: i64,
    pub knowledge: Knowledge,
    latest: HashMap<Validator, BlockHash>,
    slashed: HashSet<Validator>,
    seated: HashSet<Validator>,
}

impl FloorView {
    /// A slashed validator keeps its key with no stake, in the bonds or, if
    /// it was unbonding, among the withdrawers; a validator that unbonded
    /// honestly keeps its stake there until paid out.
    pub fn new(floor: &BlockMetadata, state: &FloorState) -> Self {
        let mut latest: HashMap<Validator, BlockHash> = floor
            .justifications
            .iter()
            .map(|justification| {
                (
                    justification.validator.clone(),
                    justification.latest_block_hash.clone(),
                )
            })
            .collect();
        latest.insert(floor.sender.clone(), floor.block_hash.clone());
        let slashed = state
            .bonds
            .iter()
            .chain(state.withdrawers.iter())
            .filter(|bond| bond.stake.is_zero())
            .map(|bond| bond.validator.clone())
            .collect();
        let seated = state
            .committee()
            .filter(|bond| !bond.stake.is_zero())
            .map(|bond| bond.validator.clone())
            .collect();
        Self {
            hash: floor.block_hash.clone(),
            number: floor.block_number,
            knowledge: Knowledge::of(state, floor.block_number),
            latest,
            slashed,
            seated,
        }
    }
}

impl ClaimRecord {
    /// Whether a block whose floor is at `floor_number` may resolve this
    /// claim. Votes count once a floor shows them, so the tally decides
    /// whenever it crosses, however far past the deadline the floor lies; a
    /// rejoin may pass only at a floor within its grace.
    pub fn is_decidable_at(&self, floor_number: i64) -> bool {
        match self.terms {
            ClaimTerms::Eject | ClaimTerms::Overflow { .. } => true,
            ClaimTerms::Rejoin { grace_end, .. } => floor_number <= grace_end,
        }
    }
}

fn counted<'e>(
    electorate: &'e [Bond],
    slashed: &'e HashSet<Validator>,
) -> impl Iterator<Item = &'e Bond> {
    electorate
        .iter()
        .filter(move |bond| !bond.stake.is_zero() && !slashed.contains(&bond.validator))
}

/// The outcome `vote_of` gives a claim with `electorate`, decided as
/// finality decides: it passes when its yea stake clears the fault-tolerance
/// threshold over the counted electorate, and fails when its nay stake does.
/// A voter in `slashed` counts in neither the votes nor the electorate. A
/// member outside `seated` that has not voted counts for nothing either: it
/// holds no seat, so it can never vote.
pub fn tally(
    electorate: &[Bond],
    slashed: &HashSet<Validator>,
    seated: &HashSet<Validator>,
    threshold: FtThreshold,
    vote_of: impl Fn(&Validator) -> Option<bool>,
) -> Option<ClaimOutcome> {
    let (mut total, mut yea, mut nay) = (BigInt::from(0), BigInt::from(0), BigInt::from(0));
    for bond in counted(electorate, slashed) {
        let stake = bond.stake.as_bigint();
        match vote_of(&bond.validator) {
            Some(true) => yea += stake,
            Some(false) => nay += stake,
            None if seated.contains(&bond.validator) => {}
            None => continue,
        }
        total += stake;
    }
    let decides = |side: &BigInt| {
        ft_decides_exact(
            side.clone(),
            side.clone(),
            total.clone(),
            threshold.num,
            threshold.den,
            false,
        )
    };
    if decides(&yea) {
        Some(ClaimOutcome::Pass)
    } else if decides(&nay) {
        Some(ClaimOutcome::Fail)
    } else {
        None
    }
}

impl VoteHistory<'_> {
    /// The outcome the votes visible at `floor` give each claim that floor may
    /// decide, oldest claim first, per [`tally`].
    pub fn resolutions(
        &self,
        records: &[ClaimRecord],
        floor: &FloorView,
        threshold: FtThreshold,
    ) -> Result<Vec<ClaimResolution>, CasperError> {
        let mut open: Vec<&ClaimRecord> = records
            .iter()
            .filter(|record| record.is_decidable_at(floor.number))
            .collect();
        open.sort_by(oldest_first);

        let mut claims_by_voter: HashMap<Validator, Vec<&ClaimId>> = HashMap::new();
        for record in &open {
            for bond in counted(&record.electorate, &floor.slashed) {
                claims_by_voter
                    .entry(bond.validator.clone())
                    .or_default()
                    .push(&record.claim);
            }
        }
        let mut votes: HashMap<(&ClaimId, Validator), bool> = HashMap::new();
        for (voter, claims) in claims_by_voter {
            let Some(latest) = floor.latest.get(&voter) else {
                continue;
            };
            for (claim, yea) in self.votes_at_or_below(&voter, latest, claims)? {
                votes.insert((claim, voter.clone()), yea);
            }
        }

        let mut resolutions = Vec::new();
        for record in open {
            let Some(outcome) = tally(
                &record.electorate,
                &floor.slashed,
                &floor.seated,
                threshold,
                |voter| votes.get(&(&record.claim, voter.clone())).copied(),
            ) else {
                continue;
            };
            let mut resolution = ClaimResolution {
                claim: record.claim.clone(),
                outcome,
                from_sequence: None,
            };
            if resolution.freezes_target() {
                resolution.from_sequence = Some(self.sequence_at(&resolution.claim.target, floor)?);
            }
            resolutions.push(resolution);
        }
        Ok(resolutions)
    }

    /// `validator`'s sequence number in its latest block at `floor`, or 0 if
    /// the floor holds no block of its own: its slot then holds genesis or
    /// another sender's block, and every block it signs is above 0.
    fn sequence_at(&self, validator: &Validator, floor: &FloorView) -> Result<i64, CasperError> {
        let Some(latest) = floor.latest.get(validator) else {
            return Ok(0);
        };
        let metadata = self.dag.lookup_unsafe(latest)?;
        Ok(if metadata.sender == *validator {
            i64::from(metadata.sequence_number)
        } else {
            0
        })
    }
}

/// What a block whose floor is `floor`, holding `state`, must resolve: the
/// claims whose tally crossed there, the ejected validators whose grace that
/// floor has passed, and the claims whose deadline it has reached undecided.
/// Nothing when it must resolve nothing.
pub fn required_resolution(
    dag: &KeyValueDagRepresentation,
    floor: &FloorView,
    state: &FloorState,
    claim_deadline: i64,
    threshold: FtThreshold,
) -> Result<Option<SystemDeployData>, CasperError> {
    let resolutions = VoteHistory::new(dag).resolutions(&state.claims, floor, threshold)?;
    let mut grace_expiries: Vec<Validator> = state
        .grace_ends
        .iter()
        .filter(|(_, grace_end)| *grace_end < floor.number)
        .map(|(validator, _)| validator.clone())
        .collect();
    grace_expiries.sort();
    let mut expiries: Vec<ClaimId> = state
        .claims
        .iter()
        .filter(|record| {
            record.claim.opened_at.saturating_add(claim_deadline) <= floor.number
                && !resolutions
                    .iter()
                    .any(|resolution| resolution.claim == record.claim)
        })
        .map(|record| record.claim.clone())
        .collect();
    expiries.sort();
    if resolutions.is_empty() && grace_expiries.is_empty() && expiries.is_empty() {
        return Ok(None);
    }
    Ok(Some(SystemDeployData::ResolveClaims {
        resolutions,
        grace_expiries,
        expiries,
        floor_hash: floor.hash.clone(),
        floor_number: floor.number,
    }))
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
