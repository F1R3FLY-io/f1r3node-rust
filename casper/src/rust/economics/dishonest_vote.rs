//! Nays on overflow claims that the voter's own validated history contradicts.
//!
//! A block cites, for each validator, the latest block of it its sender holds
//! as valid, and its sender's view credited every block it admitted as valid.
//! So each block of the claimant that the voter's own blocks cite, the vote
//! block first, was credited in the voter's view, whichever of two twins the
//! voter received first. Each such block outside a freeze spilled at least its
//! reward less the claimant's stake in its committee into the claimant's
//! overflow, whatever the voter's bucket stood at. That sum, less what the
//! claimant was paid, is overflow every honest view holds, and a nay on a
//! claim for no more is dishonest. The blocks counted are named by hashes the
//! voter signed, so every judge counts the same ones.

use std::collections::{BTreeMap, HashSet};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimFamily, ClaimId, FreezeInterval, OverflowTestimony, Statement,
};
use models::rust::validator::Validator;
use num_bigint::BigInt;
use shared::rust::store::key_value_store::MissingBlockContext;

use super::bucket_view::{recorded_chain, Observation};
use super::reward::{RewardParams, PPM};
use crate::rust::errors::CasperError;

/// What judging a nay reads besides the nay: the height of the judging
/// block's floor, how far below a floor the claimant's blocks count, and the
/// reward rules.
#[derive(Clone, Copy)]
pub struct Judge<'a> {
    pub dag: &'a KeyValueDagRepresentation,
    pub floor_number: i64,
    pub reach: i64,
    pub reward: &'a RewardParams,
}

/// Where a voter's testimony starts: the claimant's block its vote cites, and
/// the voter's own block before the vote.
#[derive(Clone, Copy)]
pub struct Testimony<'h> {
    pub voter: &'h Validator,
    pub cited: Option<&'h BlockHash>,
    pub previous: Option<&'h BlockHash>,
}

fn held(
    dag: &KeyValueDagRepresentation,
    hash: &BlockHash,
    context: &'static str,
) -> Result<models::rust::block_metadata::BlockMetadata, CasperError> {
    dag.lookup(hash)?
        .ok_or_else(|| CasperError::BlockNotHeld(hash.clone(), MissingBlockContext::new(context)))
}

/// One counted block of the claimant: its number, the number of the voter's
/// block that cites it, and its spill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spill {
    pub number: i64,
    pub cited_at: i64,
    pub spill: BigInt,
}

/// The spill of each of `claimant`'s blocks that `testimony` cites, the
/// vote's citation and then each of the voter's own blocks' from `previous`
/// down by previous block while they are numbered `lowest` or above, each
/// counted once, numbered `lowest` or above and outside `freezes`. A block
/// this node does not hold is `BlockNotHeld`.
pub fn spills(
    dag: &KeyValueDagRepresentation,
    testimony: Testimony,
    claimant: &Validator,
    freezes: &[FreezeInterval],
    lowest: i64,
    reward: &RewardParams,
) -> Result<Vec<Spill>, CasperError> {
    let chains = freezes
        .iter()
        .map(|interval| recorded_chain(dag, &interval.from_hash, lowest))
        .collect::<Result<Vec<_>, CasperError>>()?;
    let mut seen: HashSet<BlockHash> = HashSet::new();
    let mut spills = Vec::new();
    let mut count = |hash: &BlockHash, cited_at: i64| -> Result<(), CasperError> {
        if !seen.insert(hash.clone()) {
            return Ok(());
        }
        let block = held(dag, hash, "claimant block a voter cites")?;
        if block.sender != *claimant
            || block.block_number < lowest
            || freezes.iter().zip(&chains).any(|(interval, chain)| {
                interval.covers(block.block_number, Some(chain.contains(hash)))
            })
        {
            return Ok(());
        }
        let observation = Observation::read(dag, &block, reward.previous_reach)?;
        if let Some(stake) = observation
            .committee
            .get(claimant)
            .filter(|stake| **stake > BigInt::from(0))
        {
            let spill = (observation.reward(reward) - stake * PPM).max(BigInt::from(0));
            spills.push(Spill {
                number: block.block_number,
                cited_at,
                spill,
            });
        }
        Ok(())
    };
    if let Some(cited) = testimony.cited {
        count(cited, i64::MAX)?;
    }
    let mut cursor = testimony.previous.cloned();
    while let Some(hash) = cursor {
        let own = held(dag, &hash, "voter chain")?;
        if own.sender != *testimony.voter || own.block_number < lowest {
            break;
        }
        if let Some(cited) = own
            .justifications
            .iter()
            .find(|justification| justification.validator == *claimant)
        {
            count(&cited.latest_block_hash, own.block_number)?;
        }
        cursor = dag.self_justification(&hash)?;
    }
    Ok(spills)
}

/// Whether the spills counted at cutoff `lowest`, less what `testimony`
/// records as paid, cover the amount the nay refused. Spills counted from a
/// lower cutoff answer exactly: a block counts at `lowest` when it and the
/// voter's block citing it are numbered `lowest` or above.
fn proves(spills: &[Spill], lowest: i64, testimony: &OverflowTestimony) -> bool {
    let spilled: BigInt = spills
        .iter()
        .filter(|spill| spill.number >= lowest && spill.cited_at >= lowest)
        .map(|spill| &spill.spill)
        .sum();
    let provable = (spilled - testimony.claimed_total.as_bigint() * PPM).max(BigInt::from(0));
    testimony.amount.as_bigint() * PPM <= provable
}

/// The lowest block number counted for a nay carrying `testimony`, judged at
/// a floor numbered `floor_number`: the reach below the higher of that floor
/// and the vote's, so no judge counts more than the voter could.
fn lowest(testimony: &OverflowTestimony, floor_number: i64, reach: i64) -> i64 {
    testimony
        .floor_number
        .max(floor_number)
        .saturating_sub(reach)
}

/// Whether a nay on `claimant`'s claim carrying `nay`, in a block whose
/// voter's testimony starts at `testimony`, is one that block's own history
/// proves dishonest at the vote's floor.
pub fn contradicted(
    dag: &KeyValueDagRepresentation,
    testimony: Testimony,
    claimant: &Validator,
    nay: &OverflowTestimony,
    reach: i64,
    reward: &RewardParams,
) -> Result<bool, CasperError> {
    let lowest = lowest(nay, nay.floor_number, reach);
    let spills = spills(dag, testimony, claimant, &nay.freezes, lowest, reward)?;
    Ok(proves(&spills, lowest, nay))
}

/// A held block's nay on an overflow claim: what it records, and where its
/// voter's testimony starts.
struct HeldNay {
    number: i64,
    voter: Validator,
    nay: OverflowTestimony,
    cited: Option<BlockHash>,
    previous: Option<BlockHash>,
}

impl HeldNay {
    fn testimony(&self) -> Testimony<'_> {
        Testimony {
            voter: &self.voter,
            cited: self.cited.as_ref(),
            previous: self.previous.as_ref(),
        }
    }
}

/// The nay on `claim` with testimony that the held block `vote_block`
/// carries. `Err` names what the block does not show.
fn nay_of(
    dag: &KeyValueDagRepresentation,
    vote_block: &BlockHash,
    claim: &ClaimId,
) -> Result<Result<HeldNay, &'static str>, CasperError> {
    let block = held(dag, vote_block, "vote block")?;
    if claim.family != ClaimFamily::Overflow {
        return Ok(Err("the claim is not an overflow claim"));
    }
    let nay = dag
        .statements
        .votes_of(block.block_number, vote_block)?
        .into_iter()
        .find_map(|statement| match statement {
            Statement::Vote {
                claim: voted,
                yea: false,
                testimony,
            } if voted == *claim => testimony,
            _ => None,
        });
    let Some(nay) = nay else {
        return Ok(Err("the block carries no nay with testimony on the claim"));
    };
    let cited_by = |validator: &Validator| {
        block
            .justifications
            .iter()
            .find(|justification| justification.validator == *validator)
            .map(|justification| justification.latest_block_hash.clone())
    };
    Ok(Ok(HeldNay {
        number: block.block_number,
        cited: cited_by(&claim.target),
        previous: cited_by(&block.sender),
        voter: block.sender,
        nay,
    }))
}

/// Whether the nay on `claim` in the held block `vote_block` is proven
/// dishonest by `judge`. `Err` names why not.
pub fn proves_nay(
    judge: &Judge,
    vote_block: &BlockHash,
    claim: &ClaimId,
) -> Result<Result<(), &'static str>, CasperError> {
    let held = match nay_of(judge.dag, vote_block, claim)? {
        Ok(held) => held,
        Err(reason) => return Ok(Err(reason)),
    };
    if held.number < judge.floor_number.saturating_sub(judge.reach) {
        return Ok(Err(
            "the vote block is below the reach of the judging floor",
        ));
    }
    let lowest = lowest(&held.nay, judge.floor_number, judge.reach);
    let spills = spills(
        judge.dag,
        held.testimony(),
        &claim.target,
        &held.nay.freezes,
        lowest,
        judge.reward,
    )?;
    Ok(match proves(&spills, lowest, &held.nay) {
        true => Ok(()),
        false => Err("the voter's own history does not contradict the nay"),
    })
}

/// One held nay on an overflow claim: the block carrying it, its number and
/// sender.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Nay {
    pub number: i64,
    pub vote_block: BlockHash,
    pub accused: Validator,
    pub claim: ClaimId,
}

/// The spills counted for a nay from cutoff `from`, which answer any higher
/// cutoff exactly.
struct Counted {
    from: i64,
    nay: OverflowTestimony,
    spills: Vec<Spill>,
}

/// The nays on overflow claims this node holds, which its proposer may offer
/// as evidence, each judged once per cutoff below the one it last counted
/// from.
#[derive(Default)]
pub struct Accusations {
    held: parking_lot::Mutex<BTreeMap<Nay, Option<Counted>>>,
}

impl Accusations {
    pub fn new() -> Self { Self::default() }

    /// Notes the nays with testimony that `block` carries.
    pub fn observe(&self, block: &BlockMessage) {
        self.note(
            block.body.state.block_number,
            &block.block_hash,
            &block.sender,
            &block.body.statements,
        );
    }

    /// Notes the nays of every block `dag` holds numbered `from` or above.
    pub fn rebuild(&self, dag: &KeyValueDagRepresentation, from: i64) -> Result<(), CasperError> {
        for (hash, statements) in dag.statements.votes_from(from)? {
            let block = dag.lookup_unsafe(&hash)?;
            self.note(block.block_number, &hash, &block.sender, &statements);
        }
        Ok(())
    }

    fn note(
        &self,
        number: i64,
        vote_block: &BlockHash,
        sender: &Validator,
        statements: &[Statement],
    ) {
        let mut held = self.held.lock();
        for statement in statements {
            if let Statement::Vote {
                claim,
                yea: false,
                testimony: Some(_),
            } = statement
            {
                held.entry(Nay {
                    number,
                    vote_block: vote_block.clone(),
                    accused: sender.clone(),
                    claim: claim.clone(),
                })
                .or_insert(None);
            }
        }
    }

    /// The oldest nay of `accused` that `judge` proves dishonest, if any.
    /// Nays below the reach of the judge's floor are dropped: no later floor
    /// counts them.
    pub fn proven_against(
        &self,
        judge: &Judge,
        accused: &Validator,
    ) -> Result<Option<Nay>, CasperError> {
        let below = judge.floor_number.saturating_sub(judge.reach);
        let mut held = self.held.lock();
        held.retain(|nay, _| nay.number >= below);
        for (nay, counted) in held.iter_mut() {
            if nay.accused != *accused {
                continue;
            }
            if let Some(kept) = counted.as_ref() {
                let lowest = lowest(&kept.nay, judge.floor_number, judge.reach);
                if kept.from <= lowest {
                    if proves(&kept.spills, lowest, &kept.nay) {
                        return Ok(Some(nay.clone()));
                    }
                    continue;
                }
            }
            let read = match nay_of(judge.dag, &nay.vote_block, &nay.claim)? {
                Ok(read) => read,
                Err(_) => continue,
            };
            let lowest = lowest(&read.nay, judge.floor_number, judge.reach);
            let spills = spills(
                judge.dag,
                read.testimony(),
                &nay.claim.target,
                &read.nay.freezes,
                lowest,
                judge.reward,
            )?;
            let proven = proves(&spills, lowest, &read.nay);
            *counted = Some(Counted {
                from: lowest,
                nay: read.nay,
                spills,
            });
            if proven {
                return Ok(Some(nay.clone()));
            }
        }
        Ok(None)
    }
}
