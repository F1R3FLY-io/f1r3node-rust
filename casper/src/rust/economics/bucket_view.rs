use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::num::NonZeroU32;
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{ClaimFamily, FreezeInterval};
use models::rust::validator::Validator;
use num_bigint::BigInt;
use shared::rust::store::key_value_store::MissingBlockContext;
use shared::rust::token_amount::TokenAmount;

use super::claims::{ClaimRecord, ClaimTerms};
use super::reward::{compute_reward, fresh_in, Committee, ParentFact, RewardParams, PPM};
use crate::rust::errors::CasperError;
use crate::rust::rholang::runtime::FloorState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeakyBucketParams {
    /// Fraction of capacity a bucket loses per observed block.
    pub lambda_ppm: u64,
    /// Level below which a validator is a candidate for ejection, as a
    /// fraction of capacity.
    pub theta_eject_ppm: u64,
    /// How many observed blocks a level must stay below the threshold before
    /// the validator is ejectable.
    pub eject_observation_blocks: u64,
    /// Blocks an ejection claim stays open before the contract lets another be
    /// opened against the same target.
    pub claim_deadline_blocks: i64,
    /// How far below the finalized floor a block can still be judged. The
    /// view keeps the blocks it observed back to there.
    pub retention_window_blocks: i64,
    /// How far below a judging block's floor a nay's evidence counts the
    /// claimant's blocks.
    pub evidence_reach_blocks: i64,
    /// Most votes one block may carry.
    pub vote_list_bound: NonZeroU32,
    pub reward: RewardParams,
}

#[cfg(any(test, feature = "test-utils"))]
impl LeakyBucketParams {
    /// The shipped genesis values, read through the chain's own checks, on a
    /// chain of parent depth 25, deploy lifespan 300 and epoch 10 000.
    pub fn shipped() -> Self {
        let genesis = crate::rust::genesis::contracts::proof_of_stake::LeakyBucketGenesis::SHIPPED;
        crate::rust::chain_parameters::ChainParameters::checked(|name| {
            Ok(BigInt::from(match name {
                "faultToleranceThresholdPpm" => 670_000,
                "maxParentDepth" => 25,
                "deployLifespan" => 300,
                "minPhloPrice" => 1,
                "epochLength" => 10_000,
                "maxPhloLimit" => 20_000_000,
                "quarantineLength" => 50_000,
                "lambdaBasePpm" => genesis.lambda_base_ppm,
                "thetaEjectPpm" => genesis.theta_eject_ppm,
                "ejectObservationBlocks" => genesis.eject_observation_blocks,
                "breadthExponent" => genesis.breadth_exponent,
                "recencyReferencePpm" => genesis.recency_reference_ppm,
                "voteListBound" => genesis.vote_list_bound,
                "rewardRatePpm" => genesis.reward_rate_ppm,
                other => return Err(format!("no {other}")),
            }))
        })
        .expect("the shipped values are in range")
        .leaky_bucket
    }
}

/// For each freeze, by the block it starts from, the frozen validator's
/// blocks on its chain below that block.
type Chains = HashMap<BlockHash, Arc<HashSet<BlockHash>>>;

/// `from_hash` and the blocks below it on its sender's own chain, each the
/// previous block of the one above, down to those numbered `lowest`. Empty
/// for an empty `from_hash`. A block this node does not hold is
/// `BlockNotHeld`.
pub fn recorded_chain(
    dag: &KeyValueDagRepresentation,
    from_hash: &BlockHash,
    lowest: i64,
) -> Result<HashSet<BlockHash>, CasperError> {
    let mut chain = HashSet::new();
    let mut cursor = (!from_hash.is_empty()).then(|| from_hash.clone());
    while let Some(hash) = cursor {
        let block = dag.lookup(&hash)?.ok_or_else(|| {
            CasperError::BlockNotHeld(
                hash.clone(),
                MissingBlockContext::new("a block on a frozen validator's recorded chain"),
            )
        })?;
        if block.block_number < lowest {
            break;
        }
        chain.insert(hash.clone());
        cursor = dag.self_justification(&hash)?;
    }
    Ok(chain)
}

/// What one floor's state records about the buckets: each validator's
/// freezes, oldest first, and the overflow it has been paid in all; and,
/// when read with the DAG, the recorded chain of each freeze.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Knowledge {
    floor_number: i64,
    freezes: HashMap<Validator, Vec<FreezeInterval>>,
    claimed_total: HashMap<Validator, TokenAmount>,
    chains: Chains,
}

impl Knowledge {
    /// What `floor`, the state of block `floor_number`, records, without the
    /// recorded chains a view needs to apply its freezes.
    pub fn of(floor: &FloorState, floor_number: i64) -> Self {
        Self {
            floor_number,
            freezes: floor.freezes.iter().cloned().collect(),
            claimed_total: floor
                .claimed
                .iter()
                .map(|claimed| (claimed.validator.clone(), claimed.total.clone()))
                .collect(),
            chains: Chains::new(),
        }
    }

    /// What `floor` records, with the recorded chain of each of its freezes
    /// read from `dag` down to the blocks numbered `lowest`.
    pub fn read(
        dag: &KeyValueDagRepresentation,
        floor: &FloorState,
        floor_number: i64,
        lowest: i64,
    ) -> Result<Self, CasperError> {
        let mut knowledge = Self::of(floor, floor_number);
        for interval in floor.freezes.iter().flat_map(|(_, intervals)| intervals) {
            let chain = recorded_chain(dag, &interval.from_hash, lowest)?;
            knowledge
                .chains
                .insert(interval.from_hash.clone(), Arc::new(chain));
        }
        Ok(knowledge)
    }

    /// The number of the block whose state this is.
    pub fn floor_number(&self) -> i64 { self.floor_number }

    /// A validator the state records no ejection for has never been frozen.
    pub fn freezes_of(&self, validator: &Validator) -> &[FreezeInterval] {
        self.freezes
            .get(validator)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// A validator the state records no payment for has been paid nothing.
    pub fn claimed_total(&self, validator: &Validator) -> TokenAmount {
        self.claimed_total
            .get(validator)
            .cloned()
            .unwrap_or_else(TokenAmount::zero)
    }

    fn is_ejected(&self, validator: &Validator) -> bool {
        self.freezes_of(validator)
            .iter()
            .any(|interval| interval.rejoin.is_none())
    }
}

/// The freezes in effect for `validator` under `knowledge`: those its floor
/// records, and every closed one in `remembered` that the floor no longer
/// records because the epoch sweep dropped it for age. The sweep drops a
/// freeze only once its rejoin plus the retention window lies below the
/// sweeping block, which is at or below the floor; a closed freeze the floor
/// lacks for any other reason opened above the floor, after its rejoin.
fn effective<'k>(
    knowledge: &'k Knowledge,
    remembered: &HashMap<Validator, Vec<FreezeInterval>>,
    validator: &Validator,
    window: i64,
) -> Cow<'k, [FreezeInterval]> {
    let recorded = knowledge.freezes_of(validator);
    let Some(known) = remembered.get(validator) else {
        return Cow::Borrowed(recorded);
    };
    let aged: Vec<FreezeInterval> = known
        .iter()
        .filter(|interval| {
            interval
                .rejoin
                .as_ref()
                .is_some_and(|rejoin| rejoin.at.saturating_add(window) < knowledge.floor_number)
                && !recorded.iter().any(|kept| kept.from == interval.from)
        })
        .cloned()
        .collect();
    if aged.is_empty() {
        return Cow::Borrowed(recorded);
    }
    let mut all = aged;
    all.extend_from_slice(recorded);
    all.sort_by_key(|interval| interval.from);
    Cow::Owned(all)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BucketEntry {
    /// In units of `1 / PPM` of a bond unit: the drain is a fraction of
    /// capacity and would round to nothing in whole bond units for any bond
    /// below `1 / lambda`.
    level: BigInt,
    /// Same units as the level: everything credited, before any payment is
    /// taken off.
    overflow: BigInt,
    /// Positive.
    capacity: BigInt,
    /// Consecutive observations below the threshold, counted only while this
    /// validator is in the observed block's committee and not frozen, so a
    /// frozen bucket neither advances its window nor forgets it.
    blocks_below_threshold: u64,
    /// The block of the latest rejoin this entry has applied.
    refilled_through: Option<i64>,
}

impl BucketEntry {
    /// Starts full: the level answers "is this validator earning now?", and a
    /// validator that has just joined the committee has not yet had the
    /// chance to fail. Starting at zero would make every new member
    /// immediately ejectable.
    fn full(capacity: BigInt) -> Self {
        Self {
            level: Self::scaled(&capacity),
            overflow: BigInt::from(0),
            capacity,
            blocks_below_threshold: 0,
            refilled_through: None,
        }
    }

    /// Starts at the ejection threshold, for a validator first seen while
    /// frozen: the ejection is the record that its electorate held it below
    /// this level.
    fn at_threshold(capacity: BigInt, theta_eject_ppm: u64) -> Self {
        Self {
            level: &capacity * theta_eject_ppm,
            ..Self::full(capacity)
        }
    }

    fn scaled(capacity: &BigInt) -> BigInt { capacity * PPM }

    fn threshold(&self, theta_eject_ppm: u64) -> BigInt { &self.capacity * theta_eject_ppm }

    fn decay(&mut self, lambda_ppm: u64) {
        self.level -= &self.capacity * lambda_ppm;
        if self.level < BigInt::from(0) {
            self.level = BigInt::from(0);
        }
    }

    fn fill(&mut self, reward: &BigInt) {
        let headroom = (Self::scaled(&self.capacity) - &self.level).max(BigInt::from(0));
        let into_level = reward.min(&headroom).clone();
        self.overflow += reward - &into_level;
        self.level += into_level;
    }

    /// Holds the level's share of capacity fixed, so a bond change moves a
    /// validator neither towards nor away from its own threshold. Clamping
    /// instead would let a draining validator refill by unbonding.
    fn reseat(&mut self, capacity: &BigInt) {
        if *capacity != self.capacity {
            self.level = &self.level * capacity / &self.capacity;
            self.capacity = capacity.clone();
        }
    }

    /// A rejoin fills the bucket to capacity, and whatever of `credit` that
    /// refill did not need becomes overflow.
    fn rejoin(&mut self, credit: BigInt) {
        let full = Self::scaled(&self.capacity);
        let refill = &full - &self.level;
        self.level = full;
        if credit > refill {
            self.overflow += credit - refill;
        }
        self.blocks_below_threshold = 0;
    }

    /// Applies every rejoin paid below block `before` that this entry has not
    /// applied yet. One paid at or below `uncredited_through` predates the
    /// view, so it refills the level and credits nothing.
    fn refill(&mut self, freezes: &[FreezeInterval], before: i64, uncredited_through: i64) {
        for rejoin in freezes
            .iter()
            .filter_map(|interval| interval.rejoin.as_ref())
        {
            if rejoin.at < before && self.refilled_through.is_none_or(|at| rejoin.at > at) {
                let credit = if rejoin.at > uncredited_through {
                    rejoin.topup.as_bigint() * PPM
                } else {
                    BigInt::from(0)
                };
                self.rejoin(credit);
                self.refilled_through = Some(rejoin.at);
            }
        }
    }

    /// Records the rejoins paid below block `before` as applied, for an entry
    /// that starts full there.
    fn mark_refilled(&mut self, freezes: &[FreezeInterval], before: i64) {
        self.refilled_through = freezes
            .iter()
            .filter_map(|interval| interval.rejoin.as_ref())
            .map(|rejoin| rejoin.at)
            .filter(|at| *at < before)
            .max();
    }

    /// Below the ejection threshold right now, however briefly.
    fn is_drained(&self, theta_eject_ppm: u64) -> bool {
        self.level < self.threshold(theta_eject_ppm)
    }

    fn observe_threshold(&mut self, theta_eject_ppm: u64) {
        if self.is_drained(theta_eject_ppm) {
            self.blocks_below_threshold = self.blocks_below_threshold.saturating_add(1);
        } else {
            self.blocks_below_threshold = 0;
        }
    }
}

/// What this node's view decides under one floor: the ejections it offers,
/// the validators it finds drained, how far below capacity each bucket
/// stands, which a rejoin's topup must cover, and the overflow each validator
/// is owed, which a claim may not exceed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeakyBucketProposal {
    pub ejection_offers: Vec<Validator>,
    pub drained: HashSet<Validator>,
    /// Capacity less level, in units of `1 / PPM` of a bond unit.
    pub shortfall: HashMap<Validator, BigInt>,
    /// Overflow less what has been paid, in units of `1 / PPM` of a bond unit.
    pub overflow: HashMap<Validator, BigInt>,
}

/// Decides a block's votes from what its floor's state records.
pub type LeakyBucketDecision = Arc<dyn Fn(&Knowledge) -> LeakyBucketProposal + Send + Sync>;

#[cfg(any(test, feature = "test-utils"))]
impl LeakyBucketProposal {
    /// Finds nobody drained, every bucket full and no overflow owed.
    pub fn abstaining() -> Self {
        Self {
            ejection_offers: Vec::new(),
            drained: HashSet::new(),
            shortfall: HashMap::new(),
            overflow: HashMap::new(),
        }
    }

    /// This proposal, whatever the floor records.
    pub fn fixed(self) -> LeakyBucketDecision { Arc::new(move |_| self.clone()) }
}

impl LeakyBucketProposal {
    pub fn votes_yea(&self, record: &ClaimRecord) -> bool {
        let zero = BigInt::from(0);
        match &record.terms {
            ClaimTerms::Eject => self.drained.contains(&record.claim.target),
            ClaimTerms::Rejoin { topup, .. } => {
                // A validator with no bucket here is full, as a new entry
                // starts (`BucketEntry::full`).
                let shortfall = self.shortfall.get(&record.claim.target).unwrap_or(&zero);
                topup.as_bigint() * PPM >= *shortfall
            }
            ClaimTerms::Overflow { amount } => {
                // A validator with no bucket here has earned nothing in this
                // view, as a new entry starts with no overflow.
                let overflow = self.overflow.get(&record.claim.target).unwrap_or(&zero);
                *overflow >= amount.as_bigint() * PPM
            }
        }
    }
}

/// The view as it stands: every tracked bucket under the latest reconciled
/// floor, and the committee at the tip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewSnapshot {
    pub reconciled_floor: i64,
    pub credited_from: i64,
    pub tip_height: i64,
    /// In identity order.
    pub tip_committee: Vec<Validator>,
    /// In identity order.
    pub buckets: Vec<BucketSnapshot>,
    /// Each target with its claim's opening block, in identity order.
    pub open_ejection_claims: Vec<(Validator, i64)>,
    /// In identity order.
    pub slashed: Vec<Validator>,
}

/// One validator's bucket. Level, threshold and overflow are in units of
/// `1 / PPM` of a bond unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BucketSnapshot {
    pub validator: Validator,
    pub capacity: BigInt,
    pub level: BigInt,
    pub threshold: BigInt,
    pub drained: bool,
    /// Consecutive observations below the threshold.
    pub blocks_below_threshold: u64,
    /// Everything credited, before payments are taken off.
    pub overflow: BigInt,
    /// Bond units paid out of the overflow since the view began crediting.
    pub paid: BigInt,
    pub ejected: bool,
}

/// What one accepted block contributes to the buckets. `committee` is the
/// block's own bonds, which validation has already checked against the
/// committee on the block's floor.
#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub block_hash: BlockHash,
    pub sender: Validator,
    pub block_number: i64,
    pub committee: Committee,
    pub parents: Vec<ParentFact>,
    /// The other members whose new blocks this block acknowledges since its
    /// sender's previous one.
    pub fresh: Vec<Validator>,
}

impl Observation {
    /// What `block`, whose parents are `parents` and whose newly acknowledged
    /// members are `fresh`, contributes. Read from the DAG's record of the
    /// block, which outlives its body.
    pub fn of(block: &BlockMetadata, parents: &[BlockMetadata], fresh: Vec<Validator>) -> Self {
        Self {
            block_hash: block.block_hash.clone(),
            sender: block.sender.clone(),
            block_number: block.block_number,
            committee: block
                .weight_map
                .iter()
                .map(|(validator, stake)| (validator.clone(), stake.as_bigint().clone()))
                .collect(),
            parents: parents
                .iter()
                .map(|parent| ParentFact {
                    sender: parent.sender.clone(),
                    block_number: parent.block_number,
                })
                .collect(),
            fresh,
        }
    }

    /// What the held block `block` contributes, its parents and its sender's
    /// previous block read from `dag`. A block this node does not hold is
    /// `BlockNotHeld`.
    pub fn read(
        dag: &KeyValueDagRepresentation,
        block: &BlockMetadata,
        previous_reach: i64,
    ) -> Result<Self, CasperError> {
        let parents = block
            .parents
            .iter()
            .map(|parent| {
                dag.lookup(parent)?.ok_or_else(|| {
                    CasperError::BlockNotHeld(
                        parent.clone(),
                        MissingBlockContext::new("observed block parent"),
                    )
                })
            })
            .collect::<Result<Vec<_>, CasperError>>()?;
        let fresh = fresh_in(
            dag,
            &block.sender,
            &block.justifications,
            block.block_number,
            previous_reach,
        )?;
        Ok(Self::of(block, &parents, fresh))
    }

    /// The reward the block earns its sender.
    pub fn reward(&self, params: &RewardParams) -> BigInt {
        compute_reward(
            &self.committee,
            &self.sender,
            &self.fresh,
            &self.parents,
            self.block_number,
            params,
        )
    }
}

/// One observed block as the buckets need it.
struct Logged {
    hash: BlockHash,
    number: i64,
    sender: Validator,
    /// Positive stakes only.
    committee: Arc<BTreeMap<Validator, BigInt>>,
    reward: BigInt,
}

impl LeakyBucketParams {
    /// Folds one block into `validator`'s entry. A block whose committee
    /// leaves the validator out does not touch it: it stops draining and
    /// keeps its overflow, which a validator on its way out of the bond can
    /// still claim. A block one of its freezes covers only seats it.
    fn step(
        &self,
        entry: &mut Option<BucketEntry>,
        validator: &Validator,
        block: &Logged,
        freezes: &[FreezeInterval],
        chains: &Chains,
        uncredited_through: i64,
    ) {
        let Some(capacity) = block.committee.get(validator) else {
            return;
        };
        let frozen = freezes.iter().any(|interval| {
            let own_on_chain = (block.sender == *validator).then(|| {
                chains
                    .get(&interval.from_hash)
                    .expect("a view holds the recorded chain of every freeze it applies")
                    .contains(&block.hash)
            });
            interval.covers(block.number, own_on_chain)
        });
        let entry = match entry {
            Some(entry) => {
                entry.refill(freezes, block.number, uncredited_through);
                entry.reseat(capacity);
                if frozen {
                    return;
                }
                entry.decay(self.lambda_ppm);
                entry
            }
            None => {
                let mut fresh = if frozen {
                    BucketEntry::at_threshold(capacity.clone(), self.theta_eject_ppm)
                } else {
                    BucketEntry::full(capacity.clone())
                };
                fresh.mark_refilled(freezes, block.number);
                let entry = entry.insert(fresh);
                if frozen {
                    return;
                }
                entry
            }
        };
        if block.sender == *validator {
            entry.fill(&block.reward);
        }
        entry.observe_threshold(self.theta_eject_ppm);
    }
}

/// This node's view of every committee member's earning capacity, one bucket
/// per validator. Node-local, not consensus state: levels depend on which
/// blocks this node accepted and in what order, so two nodes legitimately
/// disagree about the same validator. What a floor records — the freezes and
/// the payments — is objective, and the view answers under any floor's record.
pub struct BucketView {
    state: parking_lot::Mutex<ViewState>,
    params: LeakyBucketParams,
}

#[derive(Default)]
struct ViewState {
    /// Each tracked validator's entry after `base` and the whole log, under
    /// `known`. A rejoin no block above it has followed yet is applied on read.
    live: HashMap<Validator, BucketEntry>,
    /// Each entry after the blocks pruned from the front of the log.
    base: HashMap<Validator, BucketEntry>,
    /// The observed blocks not yet pruned, in the order this node accepted
    /// them, which is not their number order.
    log: VecDeque<Logged>,
    /// One map per distinct committee the log holds.
    committees: HashSet<Arc<BTreeMap<Validator, BigInt>>>,
    /// What the latest reconciled floor records.
    known: Knowledge,
    /// The closed freezes the reconciled floors have recorded, kept while the
    /// validator holds stake, so a freeze the epoch sweep drops still covers
    /// its blocks, including one admitted late.
    remembered: HashMap<Validator, Vec<FreezeInterval>>,
    /// The recorded chain of each freeze in `known` and `remembered`.
    chains: Chains,
    baseline: Baseline,
    /// Validators a floor has shown slashed: their key holds no stake, and
    /// it stays in the bonds so it can never bond again. A late block that
    /// still lists one is not let back into the view.
    slashed: HashSet<Validator>,
    tip: Tip,
    /// The target and opening block of each ejection claim the latest
    /// reconciled floor holds open.
    ejection_claims: BTreeMap<Validator, i64>,
}

/// Where the view's credit begins: the first block number it observes, and
/// what each validator was paid before the view began crediting it. A rejoin
/// paid below that block refilled a level the view never held, and a payment
/// made before it drew on overflow the view never credited.
#[derive(Default)]
struct Baseline {
    credited_from: i64,
    paid_before: HashMap<Validator, BigInt>,
}

/// The highest-numbered block observed: its committee is who can currently be
/// ejected.
#[derive(Default)]
struct Tip {
    height: i64,
    committee: HashSet<Validator>,
}

impl ViewState {
    fn uncredited_through(&self) -> i64 { self.baseline.credited_from.saturating_sub(1) }

    /// What `knowledge` shows `validator` paid since the view's credit began.
    fn paid_since_baseline(&self, validator: &Validator, knowledge: &Knowledge) -> BigInt {
        let zero = BigInt::from(0);
        // Paid nothing before the view began when the starting floor recorded
        // no payment to it.
        let before = self.baseline.paid_before.get(validator).unwrap_or(&zero);
        (knowledge.claimed_total(validator).into_bigint() - before).max(zero)
    }

    fn replay(
        &self,
        params: &LeakyBucketParams,
        validator: &Validator,
        freezes: &[FreezeInterval],
        chains: &Chains,
    ) -> Option<BucketEntry> {
        let uncredited_through = self.uncredited_through();
        let mut entry = self.base.get(validator).cloned();
        for block in &self.log {
            params.step(
                &mut entry,
                validator,
                block,
                freezes,
                chains,
                uncredited_through,
            );
        }
        entry
    }
}

impl BucketView {
    pub fn new(params: LeakyBucketParams) -> Self {
        Self {
            state: parking_lot::Mutex::new(ViewState::default()),
            params,
        }
    }

    pub fn params(&self) -> &LeakyBucketParams { &self.params }

    /// The decision this view makes for `own`'s proposals.
    pub fn decision(self: &Arc<Self>, own: Validator) -> LeakyBucketDecision {
        let view = self.clone();
        Arc::new(move |knowledge| view.proposal_at(&own, knowledge))
    }

    /// Starts the view at `floor`, which `knowledge` reads, for a node that
    /// will observe the blocks it holds from `credited_from` up. A view that
    /// is never begun credits from block 0 with nothing paid before it, as a
    /// node starting from genesis does.
    ///
    /// The floor records every payment made at or above `credited_from`, since
    /// the epoch sweep drops one only once it lies a retention window below
    /// the sweeping block, and `credited_from` is no further below the floor.
    pub fn begin(&self, floor: &FloorState, knowledge: Knowledge, credited_from: i64) {
        let paid_before = floor
            .claimed
            .iter()
            .map(|claimed| {
                let since: BigInt = claimed
                    .payments
                    .iter()
                    .filter(|payment| payment.at >= credited_from)
                    .map(|payment| payment.amount.as_bigint())
                    .sum();
                (claimed.validator.clone(), claimed.total.as_bigint() - since)
            })
            .collect();
        self.state.lock().baseline = Baseline {
            credited_from,
            paid_before,
        };
        self.reconcile(floor, knowledge);
    }

    /// The view as it stands, with every rejoin the floor records applied.
    pub fn snapshot(&self) -> ViewSnapshot {
        let state = self.state.lock();
        let uncredited_through = state.uncredited_through();
        let mut buckets: Vec<BucketSnapshot> = state
            .live
            .iter()
            .map(|(validator, live)| {
                let mut entry = live.clone();
                entry.refill(
                    &effective(
                        &state.known,
                        &state.remembered,
                        validator,
                        self.params.retention_window_blocks,
                    ),
                    i64::MAX,
                    uncredited_through,
                );
                BucketSnapshot {
                    validator: validator.clone(),
                    threshold: entry.threshold(self.params.theta_eject_ppm),
                    drained: entry.is_drained(self.params.theta_eject_ppm),
                    blocks_below_threshold: entry.blocks_below_threshold,
                    capacity: entry.capacity,
                    level: entry.level,
                    overflow: entry.overflow,
                    paid: state.paid_since_baseline(validator, &state.known),
                    ejected: state.known.is_ejected(validator),
                }
            })
            .collect();
        buckets.sort_by(|a, b| a.validator.cmp(&b.validator));
        let mut tip_committee: Vec<Validator> = state.tip.committee.iter().cloned().collect();
        tip_committee.sort();
        let mut slashed: Vec<Validator> = state.slashed.iter().cloned().collect();
        slashed.sort();
        ViewSnapshot {
            reconciled_floor: state.known.floor_number,
            credited_from: state.baseline.credited_from,
            tip_height: state.tip.height,
            tip_committee,
            buckets,
            open_ejection_claims: state
                .ejection_claims
                .iter()
                .map(|(target, opened_at)| (target.clone(), *opened_at))
                .collect(),
            slashed,
        }
    }

    /// Whether the latest reconciled floor holds an ejection claim against
    /// `target` open.
    pub fn ejection_claim_open(&self, target: &Validator) -> bool {
        self.state.lock().ejection_claims.contains_key(target)
    }

    /// Validators ejected as of the latest reconciled floor.
    pub fn ejected(&self) -> HashSet<Validator> {
        let state = self.state.lock();
        state
            .known
            .freezes
            .keys()
            .filter(|validator| state.known.is_ejected(validator))
            .cloned()
            .collect()
    }

    /// Folds one accepted block in: every member's bucket drains by one
    /// block, and the sender's refills by the block's reward.
    pub fn observe(&self, observation: &Observation) {
        let committee: BTreeMap<Validator, BigInt> = observation
            .committee
            .iter()
            .filter(|(_, stake)| **stake > BigInt::from(0))
            .map(|(validator, stake)| (validator.clone(), stake.clone()))
            .collect();
        if committee.is_empty() {
            return;
        }
        let reward = observation.reward(&self.params.reward);

        let mut state = self.state.lock();
        if observation.block_number >= state.tip.height {
            state.tip.height = observation.block_number;
            state.tip.committee = committee.keys().cloned().collect();
        }

        let committee = match state.committees.get(&committee) {
            Some(shared) => shared.clone(),
            None => {
                let shared = Arc::new(committee);
                state.committees.insert(shared.clone());
                shared
            }
        };
        let block = Logged {
            hash: observation.block_hash.clone(),
            number: observation.block_number,
            sender: observation.sender.clone(),
            committee,
            reward,
        };
        let uncredited_through = state.uncredited_through();
        let window = self.params.retention_window_blocks;
        let ViewState {
            live,
            known,
            remembered,
            chains,
            slashed,
            ..
        } = &mut *state;
        for validator in block.committee.keys().filter(|v| !slashed.contains(*v)) {
            let mut entry = live.get(validator).cloned();
            self.params.step(
                &mut entry,
                validator,
                &block,
                &effective(known, remembered, validator, window),
                chains,
                uncredited_through,
            );
            if let Some(entry) = entry {
                live.insert(validator.clone(), entry);
            }
        }
        state.log.push_back(block);
    }

    /// Brings the view into line with the finalized floor's state `floor`,
    /// which `knowledge` reads with its freezes' recorded chains.
    ///
    /// Drops every entry whose validator no longer holds a bond in the system,
    /// keeping those that do: seated, unseated-but-bonded, and unbonding in
    /// quarantine, the last of which may still have overflow to claim.
    /// Membership is read as positive stake rather than key presence, because
    /// slashing leaves a zero-stake key in the bonds as a tombstone against
    /// re-bonding.
    ///
    /// A validator whose freezes the floor records differently from before is
    /// rebuilt from the log, so a freeze covers the same blocks whenever this
    /// node learns of it.
    pub fn reconcile(&self, floor: &FloorState, knowledge: Knowledge) {
        let in_play: HashSet<&Validator> = floor
            .bonds
            .iter()
            .chain(floor.withdrawers.iter())
            .filter(|bond| !bond.stake.is_zero())
            .map(|bond| &bond.validator)
            .collect();
        let floor_number = knowledge.floor_number;
        let window = self.params.retention_window_blocks;

        let mut state = self.state.lock();
        state.slashed.extend(
            floor
                .bonds
                .iter()
                .chain(floor.withdrawers.iter())
                .filter(|bond| bond.stake.is_zero())
                .map(|bond| bond.validator.clone()),
        );
        // A validator that bonds again starts a new entry, which must not be
        // debited what it was paid before it left.
        let departed: Vec<Validator> = state
            .live
            .keys()
            .chain(state.base.keys())
            .filter(|validator| !in_play.contains(validator))
            .cloned()
            .collect();
        for validator in departed {
            let paid = knowledge.claimed_total(&validator).into_bigint();
            state.baseline.paid_before.insert(validator, paid);
        }
        state
            .live
            .retain(|validator, _| in_play.contains(validator));
        state
            .base
            .retain(|validator, _| in_play.contains(validator));
        state
            .remembered
            .retain(|validator, _| in_play.contains(validator));
        for (from_hash, chain) in &knowledge.chains {
            state.chains.insert(from_hash.clone(), chain.clone());
        }

        let rebuilt: Vec<(Validator, Option<BucketEntry>)> = state
            .live
            .keys()
            .filter_map(|validator| {
                let freezes = effective(&knowledge, &state.remembered, validator, window);
                (freezes != effective(&state.known, &state.remembered, validator, window)).then(
                    || {
                        (
                            validator.clone(),
                            state.replay(&self.params, validator, &freezes, &state.chains),
                        )
                    },
                )
            })
            .collect();
        for (validator, entry) in rebuilt {
            match entry {
                Some(entry) => state.live.insert(validator, entry),
                None => state.live.remove(&validator),
            };
        }
        for (validator, intervals) in &knowledge.freezes {
            let kept = state.remembered.entry(validator.clone()).or_default();
            for interval in intervals
                .iter()
                .filter(|interval| interval.rejoin.is_some())
            {
                match kept.iter_mut().find(|known| known.from == interval.from) {
                    Some(known) => *known = interval.clone(),
                    None => kept.push(interval.clone()),
                }
            }
        }
        state.known = knowledge;
        let applied: HashSet<BlockHash> = state
            .known
            .freezes
            .values()
            .chain(state.remembered.values())
            .flatten()
            .map(|interval| interval.from_hash.clone())
            .collect();
        state
            .chains
            .retain(|from_hash, _| applied.contains(from_hash));
        state.ejection_claims = floor
            .claims
            .iter()
            .filter(|record| record.claim.family == ClaimFamily::Eject)
            .map(|record| (record.claim.target.clone(), record.claim.opened_at))
            .collect();

        let keep_from = floor_number.saturating_sub(window);
        let uncredited_through = state.uncredited_through();
        while let Some(block) = state.log.pop_front_if(|block| block.number < keep_from) {
            let ViewState {
                base,
                known,
                remembered,
                chains,
                slashed,
                ..
            } = &mut *state;
            for validator in block.committee.keys().filter(|v| !slashed.contains(*v)) {
                let mut entry = base.get(validator).cloned();
                self.params.step(
                    &mut entry,
                    validator,
                    &block,
                    &effective(known, remembered, validator, window),
                    chains,
                    uncredited_through,
                );
                if let Some(entry) = entry {
                    base.insert(validator.clone(), entry);
                }
            }
        }
        state
            .committees
            .retain(|committee| Arc::strong_count(committee) > 1);
    }

    /// What this view decides under the latest floor it reconciled.
    pub fn proposal(&self, own: &Validator) -> LeakyBucketProposal {
        let known = self.state.lock().known.clone();
        self.proposal_at(own, &known)
    }

    /// What this view decides under what `knowledge`'s floor records: every
    /// bucket as that floor's freezes leave it, and overflow less what that
    /// floor shows paid since this view began.
    ///
    /// Ejection offers go lowest identity first so map order cannot decide
    /// them. Only a current committee member qualifies, and never `own`: a
    /// validator knows its own production exactly, so its view of itself is
    /// no evidence. The observation window counts this node's own
    /// observations rather than a span of block numbers, because admission
    /// order is not monotone in block number across sibling branches.
    pub fn proposal_at(&self, own: &Validator, knowledge: &Knowledge) -> LeakyBucketProposal {
        let state = self.state.lock();
        let uncredited_through = state.uncredited_through();
        let retention = self.params.retention_window_blocks;
        let mut chains = state.chains.clone();
        for (from_hash, chain) in &knowledge.chains {
            chains.insert(from_hash.clone(), chain.clone());
        }
        let entries: Vec<(&Validator, BucketEntry)> = state
            .live
            .iter()
            .map(|(validator, live)| {
                let freezes = effective(knowledge, &state.remembered, validator, retention);
                let mut entry = if freezes
                    == effective(&state.known, &state.remembered, validator, retention)
                {
                    live.clone()
                } else {
                    state
                        .replay(&self.params, validator, &freezes, &chains)
                        .expect(
                            "a tracked validator is rebuilt from the base and log that built it",
                        )
                };
                entry.refill(&freezes, i64::MAX, uncredited_through);
                (validator, entry)
            })
            .collect();

        let theta = self.params.theta_eject_ppm;
        let window = self.params.eject_observation_blocks;
        let mut ejection_offers: Vec<Validator> = entries
            .iter()
            .filter(|(validator, entry)| {
                *validator != own
                    && !knowledge.is_ejected(validator)
                    && entry.blocks_below_threshold >= window
                    && state.tip.committee.contains(*validator)
            })
            .map(|(validator, _)| (*validator).clone())
            .collect();
        ejection_offers.sort();

        LeakyBucketProposal {
            ejection_offers,
            drained: entries
                .iter()
                .filter(|(_, entry)| entry.is_drained(theta))
                .map(|(validator, _)| (*validator).clone())
                .collect(),
            shortfall: entries
                .iter()
                .map(|(validator, entry)| {
                    (
                        (*validator).clone(),
                        (BucketEntry::scaled(&entry.capacity) - &entry.level).max(BigInt::from(0)),
                    )
                })
                .collect(),
            overflow: entries
                .iter()
                .map(|(validator, entry)| {
                    let paid = state.paid_since_baseline(validator, knowledge) * PPM;
                    (
                        (*validator).clone(),
                        (&entry.overflow - paid).max(BigInt::from(0)),
                    )
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use models::rust::casper::protocol::casper_message::{Bond, Rejoin};
    use prost::bytes::Bytes;

    use super::*;
    use crate::rust::rholang::runtime::{Claimed, Payment};

    fn validator(byte: u8) -> Validator { Bytes::from(vec![byte; models::rust::validator::LENGTH]) }

    /// The shipped parameters with a drain of 1% a block and a fifty-block
    /// window, so a member crosses the threshold in eleven blocks and becomes
    /// ejectable in sixty-one. The mechanics are the same at any drain; the
    /// shipped one takes some seven hundred blocks to show them.
    fn fast() -> LeakyBucketParams {
        LeakyBucketParams {
            lambda_ppm: 10_000,
            eject_observation_blocks: 50,
            ..LeakyBucketParams::shipped()
        }
    }

    /// One validator's bucket as the view holds it under its latest floor,
    /// before payments are taken off. The level and overflow are in units of
    /// `1 / PPM` of a bond unit.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct BucketStatus {
        level: u128,
        overflow: u128,
        capacity: u64,
        blocks_below_threshold: u64,
    }

    impl BucketView {
        fn status_of(&self, validator: &Validator) -> Option<BucketStatus> {
            self.snapshot()
                .buckets
                .into_iter()
                .find(|bucket| bucket.validator == *validator)
                .map(|bucket| BucketStatus {
                    level: small(&bucket.level),
                    overflow: small(&bucket.overflow),
                    capacity: u64::try_from(&bucket.capacity).expect("test capacities fit u64"),
                    blocks_below_threshold: bucket.blocks_below_threshold,
                })
        }

        fn tracked(&self) -> usize { self.state.lock().live.len() }

        fn logged(&self) -> usize { self.state.lock().log.len() }

        /// How many committee maps the log holds.
        fn committee_maps(&self) -> usize {
            let state = self.state.lock();
            let mut maps: Vec<*const BTreeMap<Validator, BigInt>> = state
                .log
                .iter()
                .map(|block| Arc::as_ptr(&block.committee))
                .collect();
            maps.sort();
            maps.dedup();
            maps.len()
        }
    }

    /// Blocks of two committees admitted interleaved, as blocks either side
    /// of an epoch boundary are, share one map per committee.
    #[test]
    fn interleaved_committees_share_one_map_each() {
        let view = BucketView::new(fast());
        let before = [(1, 10), (2, 10)];
        let after = [(1, 10), (2, 10), (3, 10)];
        for number in 1..=20 {
            let committee: &[(u8, i64)] = if number % 2 == 0 { &before } else { &after };
            view.observe(&observation(number, 1, &[2], committee));
        }
        assert_eq!(view.logged(), 20);
        assert_eq!(view.committee_maps(), 2);

        let past_window = 21 + view.params().retention_window_blocks;
        view.settle(&floor(bonds(&after), vec![]), past_window);
        assert_eq!(view.logged(), 0);
        assert_eq!(
            view.state.lock().committees.len(),
            0,
            "pruned maps are released"
        );
    }

    /// An observer outside every committee in these tests.
    const OBSERVER: u8 = 0xEE;

    /// Whether the view finds `target` drained.
    fn drained(view: &BucketView, target: &Validator) -> bool {
        view.proposal(&validator(OBSERVER)).drained.contains(target)
    }

    fn targets(view: &BucketView) -> Vec<Validator> {
        view.proposal(&validator(OBSERVER)).ejection_offers
    }

    /// Whether the view offers `target` for ejection.
    fn ejectable(view: &BucketView, target: &Validator) -> bool { targets(view).contains(target) }

    /// The overflow the view holds for `target`, payments taken off.
    fn owed(view: &BucketView, target: &Validator) -> u128 {
        small(
            view.proposal(&validator(OBSERVER))
                .overflow
                .get(target)
                .expect("tracked"),
        )
    }

    fn small(value: &BigInt) -> u128 { u128::try_from(value).expect("test amounts fit u128") }

    fn stake(value: i64) -> TokenAmount {
        TokenAmount::new(BigInt::from(value)).expect("test stakes are non-negative")
    }

    fn floor(bonds: Vec<Bond>, withdrawers: Vec<Bond>) -> FloorState {
        FloorState {
            bonds,
            active_validators: Vec::new(),
            withdrawers,
            freezes: Vec::new(),
            claimed: Vec::new(),
            claims: Vec::new(),
            grace_ends: Vec::new(),
        }
    }

    /// `committee`'s floor, holding `target` frozen by `intervals`.
    fn frozen_floor(
        committee: &[(u8, i64)],
        target: u8,
        intervals: &[FreezeInterval],
    ) -> FloorState {
        FloorState {
            freezes: vec![(validator(target), intervals.to_vec())],
            ..floor(bonds(committee), vec![])
        }
    }

    /// The hash of a test block: its number, sender and sequence number.
    fn obs_hash(number: i64, sender: u8, sequence: i64) -> BlockHash {
        Bytes::from(
            [
                number.to_le_bytes().as_slice(),
                &[sender],
                &sequence.to_le_bytes(),
            ]
            .concat(),
        )
    }

    /// A freeze's start, unique per opening block in these tests.
    fn freeze_start(from: i64) -> BlockHash { Bytes::from(from.to_le_bytes().to_vec()) }

    /// `validator`'s chain below a freeze from `from`: its blocks numbered
    /// below `from`, each carrying its number as its sequence number, as
    /// `observation` builds them.
    fn chain_below(validator: &Validator, from: i64) -> HashSet<BlockHash> {
        (0..from)
            .map(|number| obs_hash(number, validator[0], number))
            .collect()
    }

    /// What `floor`, the state of block `number`, records, with the chain
    /// below each of its freezes as `chain_below` builds it.
    fn knowing(floor: &FloorState, number: i64) -> Knowledge {
        let mut knowledge = Knowledge::of(floor, number);
        for (validator, intervals) in &floor.freezes {
            for interval in intervals {
                let chain = Arc::new(chain_below(validator, interval.from));
                if let Some(other) = knowledge
                    .chains
                    .insert(interval.from_hash.clone(), chain.clone())
                {
                    assert_eq!(other, chain, "two freezes in one test share a start");
                }
            }
        }
        knowledge
    }

    impl BucketView {
        fn settle(&self, floor: &FloorState, number: i64) {
            self.reconcile(floor, knowing(floor, number));
        }

        fn start(&self, floor: &FloorState, number: i64, credited_from: i64) {
            self.begin(floor, knowing(floor, number), credited_from);
        }
    }

    fn open_from(from: i64) -> FreezeInterval {
        FreezeInterval {
            from,
            from_hash: freeze_start(from),
            rejoin: None,
        }
    }

    fn closed(from: i64, at: i64, topup: i64) -> FreezeInterval {
        FreezeInterval {
            from,
            from_hash: freeze_start(from),
            rejoin: Some(Rejoin {
                at,
                topup: stake(topup),
            }),
        }
    }

    fn entry(capacity: u64) -> BucketEntry { BucketEntry::full(BigInt::from(capacity)) }

    fn bonds(stakes: &[(u8, i64)]) -> Vec<Bond> {
        stakes
            .iter()
            .map(|(byte, value)| Bond {
                validator: validator(*byte),
                stake: stake(*value),
            })
            .collect()
    }

    /// One block's contribution: sent by `sender` at `number`, citing a parent
    /// from each of `parent_senders` one height back and acknowledging new
    /// work from each of them, under `committee`.
    fn observation(
        number: i64,
        sender: u8,
        parent_senders: &[u8],
        committee: &[(u8, i64)],
    ) -> Observation {
        Observation {
            block_hash: obs_hash(number, sender, number),
            sender: validator(sender),
            block_number: number,
            committee: committee
                .iter()
                .map(|(byte, stake)| (validator(*byte), BigInt::from(*stake)))
                .collect(),
            parents: parent_senders
                .iter()
                .map(|byte| ParentFact {
                    sender: validator(*byte),
                    block_number: number - 1,
                })
                .collect(),
            fresh: parent_senders
                .iter()
                .filter(|byte| **byte != sender)
                .map(|byte| validator(*byte))
                .collect(),
        }
    }

    fn paying(rate_ppm: u64) -> RewardParams {
        RewardParams {
            reward_rate_ppm: rate_ppm,
            ..fast().reward
        }
    }

    /// Isolates the bucket arithmetic from the reward: nothing refills, so
    /// every level is the starting level less the drains applied to it.
    fn rewardless() -> BucketView {
        BucketView::new(LeakyBucketParams {
            reward: paying(0),
            ..fast()
        })
    }

    fn with_rate(rate_ppm: u64) -> BucketView {
        BucketView::new(LeakyBucketParams {
            reward: paying(rate_ppm),
            ..fast()
        })
    }

    /// In a committee of two equal stakes of 1 000, a block citing both
    /// members scores 0.75 at full recency and so earns `0.75 · rate · 2 ·
    /// 1 000`: 9 999 bond units at this rate, a whole number, so a payment in
    /// whole units can clear it.
    const WHOLE_UNITS_FOR_TWO: u64 = 6_666_000;

    /// The rate at which, in a committee of four equal stakes of 1 000, a
    /// block citing all four with recency saturated earns `bond_units`: it
    /// scores `1 − (1/4)² = 0.9375`, so earns `0.9375 · rate · 4 · 1 000`.
    fn rate_paying_four(bond_units: u64) -> u64 { (bond_units * PPM).div_ceil(3_750) }

    /// The level and overflow of `bucket`.
    fn held(bucket: &BucketEntry) -> (u128, u128) {
        (small(&bucket.level), small(&bucket.overflow))
    }

    /// A slashed validator keeps a zero-stake key in the bonds as a tombstone
    /// against re-bonding, so only its stake tells it apart from a live
    /// member.
    #[test]
    fn reconcile_drops_a_slashed_validator_still_named_by_bonds() {
        let view = BucketView::new(fast());
        view.observe(&observation(1, 1, &[1], &[(1, 100), (2, 100)]));
        assert_eq!(view.tracked(), 2);

        view.settle(&floor(bonds(&[(1, 100), (2, 0)]), vec![]), 0);

        assert!(view.status_of(&validator(1)).is_some(), "still bonded");
        assert!(
            view.status_of(&validator(2)).is_none(),
            "a zero-stake bond has left the system"
        );
    }

    /// The view knows the ejection claims and ejections its latest floor
    /// records, and forgets a claim once a later floor no longer holds it.
    #[test]
    fn reconcile_tracks_the_floors_open_ejection_claims_and_ejections() {
        use models::rust::casper::protocol::casper_message::ClaimId;
        let claim = |family: ClaimFamily, target: u8, opened_at: i64| ClaimRecord {
            claim: ClaimId {
                family,
                target: validator(target),
                opened_at,
                proposer: validator(1),
            },
            electorate: bonds(&[(1, 100)]),
            terms: match family {
                ClaimFamily::Eject => ClaimTerms::Eject,
                _ => ClaimTerms::Overflow { amount: stake(1) },
            },
        };
        let committee = [(1, 100), (2, 100), (3, 100), (4, 100)];
        let view = BucketView::new(fast());
        view.settle(
            &FloorState {
                claims: vec![
                    claim(ClaimFamily::Eject, 2, 7),
                    claim(ClaimFamily::Overflow, 3, 8),
                ],
                ..frozen_floor(&committee, 4, &[open_from(5)])
            },
            9,
        );

        assert!(view.ejection_claim_open(&validator(2)));
        assert!(!view.ejection_claim_open(&validator(3)), "not an ejection");
        assert_eq!(view.snapshot().open_ejection_claims, vec![(
            validator(2),
            7
        )]);
        assert_eq!(view.ejected(), HashSet::from([validator(4)]));

        view.settle(&frozen_floor(&committee, 4, &[closed(5, 10, 1)]), 11);
        assert!(!view.ejection_claim_open(&validator(2)), "resolved");
        assert!(view.ejected().is_empty(), "rejoined");
    }

    /// An unbonding validator is retained through quarantine: its bond has
    /// left the bonds for the withdrawers map, and it may still have overflow
    /// to claim before the payout completes.
    #[test]
    fn reconcile_retains_a_withdrawer_and_drops_it_after_payout() {
        let view = BucketView::new(fast());
        view.observe(&observation(1, 1, &[1], &[(1, 100), (2, 100)]));

        view.settle(&floor(bonds(&[(1, 100)]), bonds(&[(2, 100)])), 0);
        assert!(
            view.status_of(&validator(2)).is_some(),
            "a quarantined withdrawer keeps its entry"
        );

        view.settle(&floor(bonds(&[(1, 100)]), vec![]), 0);
        assert!(
            view.status_of(&validator(2)).is_none(),
            "the payout completed, so the bond has left the system"
        );
    }

    /// A bonded validator that has stopped appearing in committees is frozen,
    /// not dropped: it may still be owed overflow.
    #[test]
    fn reconcile_retains_a_bonded_validator_absent_from_the_committee() {
        let view = BucketView::new(fast());
        view.observe(&observation(1, 1, &[1], &[(1, 100), (2, 100)]));
        let before = view.status_of(&validator(2)).expect("tracked");

        view.observe(&observation(2, 1, &[1], &[(1, 100)]));
        view.settle(&floor(bonds(&[(1, 100), (2, 100)]), vec![]), 0);

        let after = view.status_of(&validator(2)).expect("still tracked");
        assert_eq!(
            before.level, after.level,
            "an absent member's level is frozen, not drained"
        );
    }

    #[test]
    fn decay_removes_lambda_of_capacity_per_block_and_floors_at_zero() {
        let mut bucket = entry(1_000);
        bucket.decay(10_000);
        assert_eq!(
            small(&bucket.level),
            990_000_000,
            "1% of capacity per block"
        );
        for _ in 0..200 {
            bucket.decay(10_000);
        }
        assert_eq!(
            small(&bucket.level),
            0,
            "the level floors rather than going negative"
        );
    }

    /// `(1 − θ)/λ` decays land the level exactly on the threshold, and the
    /// ejection test is a strict `<`, so the crossing is one block later. The
    /// count is independent of capacity — `θ·C` and `λ·C` both scale with
    /// `C` — down to a bond of 1, because the level is denominated below the
    /// bond unit.
    #[test]
    fn the_threshold_crossing_is_independent_of_capacity() {
        for capacity in [1u64, 3, 5, 7, 100, 1_000, 1_000_000] {
            let mut bucket = entry(capacity);
            let threshold = bucket.threshold(900_000);
            let mut blocks = 0;
            while bucket.level >= threshold {
                bucket.decay(10_000);
                blocks += 1;
            }
            assert_eq!(
                blocks, 11,
                "capacity {capacity} should cross on the same block regardless of size"
            );
        }
    }

    #[test]
    fn fill_tops_up_the_level_then_spills_to_overflow() {
        let mut bucket = entry(1_000);
        bucket.decay(10_000);
        assert_eq!(small(&bucket.level), 990_000_000);

        bucket.fill(&BigInt::from(5_000_000));
        assert_eq!(held(&bucket), (995_000_000, 0));

        bucket.fill(&BigInt::from(100_000_000));
        assert_eq!(
            held(&bucket),
            (1_000_000_000, 95_000_000),
            "the level caps at capacity and the remainder becomes overflow"
        );
    }

    #[test]
    fn overflow_never_refills_the_level() {
        let mut bucket = entry(1_000);
        bucket.fill(&BigInt::from(500_000_000));
        assert_eq!(held(&bucket), (1_000_000_000, 500_000_000));
        for _ in 0..50 {
            bucket.decay(10_000);
        }
        assert_eq!(
            held(&bucket),
            (500_000_000, 500_000_000),
            "a drained level does not draw on overflow, even below the threshold"
        );
    }

    /// Changing the bond holds the level's share of capacity fixed, so it
    /// moves the validator neither towards nor away from its own threshold.
    /// Overflow is untouched: a bond change is not earnings.
    #[test]
    fn reseating_a_bond_preserves_the_level_as_a_share_of_capacity() {
        let drained = |capacity| {
            let mut bucket = entry(capacity);
            bucket.fill(&BigInt::from(50_000_000));
            for _ in 0..11 {
                bucket.decay(10_000);
            }
            bucket
        };

        let mut shrunk = drained(1_000);
        assert!(shrunk.level < shrunk.threshold(900_000));
        shrunk.reseat(&BigInt::from(400));
        assert_eq!(
            (held(&shrunk), small(&shrunk.capacity)),
            ((356_000_000, 50_000_000), 400)
        );
        assert!(
            shrunk.level < shrunk.threshold(900_000),
            "unbonding must not rescue a draining validator"
        );

        let mut grown = drained(1_000);
        grown.reseat(&BigInt::from(3_000));
        assert_eq!(small(&grown.level), 2_670_000_000);
        assert!(
            grown.level < grown.threshold(900_000),
            "the share of capacity is unchanged, so the position is unchanged"
        );
    }

    /// A bond can be the largest token amount, so the reseat is reachable
    /// with two such bonds.
    #[test]
    fn reseating_between_the_largest_permitted_bonds_holds_the_share() {
        let largest = TokenAmount::max().into_bigint();
        let mut bucket = BucketEntry::full(largest.clone());
        bucket.decay(10_000);

        bucket.reseat(&(largest - 1));

        let capacity = bucket.capacity.clone();
        assert!(
            bucket.level >= &capacity * 989_999u64 && bucket.level < &capacity * 990_001u64,
            "the level must still be 99% of the new capacity, got {}",
            bucket.level
        );
    }

    #[test]
    fn the_observation_window_counts_consecutive_blocks_below_the_threshold() {
        let mut bucket = entry(1_000);
        for _ in 0..11 {
            bucket.decay(10_000);
        }
        bucket.observe_threshold(900_000);
        assert_eq!(bucket.blocks_below_threshold, 1);

        bucket.observe_threshold(900_000);
        assert_eq!(
            bucket.blocks_below_threshold, 2,
            "each observation below the threshold adds one"
        );

        bucket.fill(&BigInt::from(1_000_000_000));
        bucket.observe_threshold(900_000);
        assert_eq!(
            bucket.blocks_below_threshold, 0,
            "producing a block clears the window"
        );
    }

    /// The window is a count of this node's observations, so it cannot be
    /// satisfied by the spread between block numbers. Admission follows a
    /// topological order, under which a low-numbered sibling branch can
    /// arrive after a much higher-numbered one.
    #[test]
    fn the_ejection_window_counts_observations_not_block_numbers() {
        let view = rewardless();
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        for number in 1_000..=1_010i64 {
            view.observe(&observation(number, 1, &[1], &committee));
        }
        let poised = view.status_of(&validator(2)).expect("tracked");
        assert_eq!(
            (poised.level, poised.blocks_below_threshold),
            (900_000_000, 0)
        );

        // A sibling 1005 blocks lower opens the window, and one more
        // observation follows it.
        view.observe(&observation(5, 1, &[1], &committee));
        view.observe(&observation(1_011, 1, &[1], &committee));
        assert_eq!(
            view.status_of(&validator(2))
                .expect("tracked")
                .blocks_below_threshold,
            2
        );
        assert!(
            !ejectable(&view, &validator(2)),
            "two observations cannot satisfy a fifty-observation window"
        );

        for number in 1_012..=1_059i64 {
            view.observe(&observation(number, 1, &[1], &committee));
        }
        assert!(ejectable(&view, &validator(2)), "fifty observations do");
    }

    /// Small bonds, every one of them below `1 / lambda`: the drain has to
    /// bite at that size.
    #[test]
    fn the_drain_bites_at_the_smallest_bonds() {
        for bond in [1u64, 3, 5, 7] {
            let mut bucket = entry(bond);
            bucket.decay(10_000);
            assert_eq!(
                small(&bucket.level),
                bond as u128 * 990_000,
                "bond {bond} must lose 1% of itself"
            );
        }

        // Validators 1 and 2 alternate, each acknowledging the other. The
        // poorer share is 2 acknowledging 1: breadth 1/16, so 1 − (15/16)² =
        // 0.12, at recency 1/2. Over its two blocks it drains 2% of its stake
        // and earns 0.06 · rate · 4 of it, so 0.2 holds it with margin.
        let view = with_rate(200_000);
        let committee = [(1u8, 1i64), (2, 3), (3, 5), (4, 7)];
        for number in 0..=70i64 {
            let (sender, other) = if number % 2 == 0 { (1, 2) } else { (2, 1) };
            view.observe(&observation(number, sender, &[other], &committee));
        }
        for byte in [3u8, 4] {
            assert!(
                drained(&view, &validator(byte)),
                "validator {byte} produced nothing across 71 blocks"
            );
            assert!(ejectable(&view, &validator(byte)));
        }
        for byte in [1u8, 2] {
            assert!(
                !drained(&view, &validator(byte)),
                "producer {byte} stays above the threshold"
            );
        }
    }

    /// The whole path: a three-member committee where one member never
    /// produces. Members are seated full on first sight, drain on every block,
    /// the producer refills, and only the silent member reaches the ejection
    /// window.
    #[test]
    fn a_silent_member_becomes_ejectable_while_producers_do_not() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000)];
        // Each producer acknowledges the other: breadth 1/3, so 1 − (2/3)² =
        // 0.56, at recency 1/2. Over its two blocks it drains 2% of its stake
        // and earns 0.28 · rate · 3 of it, so 0.1 holds it with margin.
        let view = with_rate(100_000);

        view.observe(&observation(0, 1, &[], &committee));
        // Validators 1 and 2 alternate; 3 never proposes.
        for number in 1..=70i64 {
            let (sender, other) = if number % 2 == 0 { (1, 2) } else { (2, 1) };
            view.observe(&observation(number, sender, &[other], &committee));
        }

        assert_eq!(view.tracked(), 3, "every committee member is seated");

        let silent = view
            .status_of(&validator(3))
            .expect("silent member tracked");
        assert_eq!(silent.capacity, 1_000);
        assert!(
            drained(&view, &validator(3)),
            "a member that never produced has drained below the threshold, level {}",
            silent.level
        );
        assert_eq!(
            silent.overflow, 0,
            "a member that never produced has earned nothing"
        );
        assert!(
            ejectable(&view, &validator(3)),
            "the silent member has been below the threshold for the whole window"
        );

        for producer in [validator(1), validator(2)] {
            assert!(
                !drained(&view, &producer),
                "a producing member stays above the threshold"
            );
            assert!(
                !ejectable(&view, &producer),
                "a producing member must never reach the ejection window"
            );
        }
    }

    /// A snapshot shows each member's bucket against its threshold and the
    /// committee at the tip.
    #[test]
    fn a_snapshot_shows_a_silent_member_draining_and_the_producers_holding() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000)];
        let view = with_rate(100_000);
        view.observe(&observation(0, 1, &[], &committee));
        for number in 1..=71i64 {
            let (sender, other) = if number % 2 == 0 { (1, 2) } else { (2, 1) };
            view.observe(&observation(number, sender, &[other], &committee));
        }

        let snapshot = view.snapshot();
        assert_eq!(snapshot.tip_height, 71);
        assert_eq!(snapshot.tip_committee, vec![
            validator(1),
            validator(2),
            validator(3)
        ]);
        let buckets: Vec<&Validator> = snapshot.buckets.iter().map(|b| &b.validator).collect();
        assert_eq!(buckets, vec![&validator(1), &validator(2), &validator(3)]);
        for bucket in &snapshot.buckets {
            assert_eq!(small(&bucket.capacity), 1_000);
            assert_eq!(
                small(&bucket.threshold),
                1_000 * view.params().theta_eject_ppm as u128
            );
            assert_eq!(bucket.drained, bucket.level < bucket.threshold);
            assert!(!bucket.ejected);
        }
        let silent = &snapshot.buckets[2];
        assert!(silent.drained);
        assert!(silent.blocks_below_threshold >= view.params().eject_observation_blocks);
        assert_eq!(small(&silent.overflow), 0);
        assert!(snapshot.buckets[..2]
            .iter()
            .all(|producer| !producer.drained));
    }

    /// The liveness test profile: a silent member of a four-member committee
    /// drains below the threshold within about twenty blocks and becomes
    /// ejectable ten blocks later, while members producing in turn never
    /// drain.
    #[test]
    fn the_test_profile_ejects_a_silent_member_within_thirty_blocks_and_spares_the_producers() {
        let view = BucketView::new(LeakyBucketParams {
            lambda_ppm: 5_000,
            eject_observation_blocks: 10,
            reward: RewardParams {
                reward_rate_ppm: 50_000,
                ..LeakyBucketParams::shipped().reward
            },
            ..LeakyBucketParams::shipped()
        });
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000), (4, 1_000)];
        let producers = [1u8, 2, 3];
        view.observe(&observation(0, 1, &[], &committee));
        let (mut drained_at, mut ejectable_at) = (None, None);
        for number in 1..=60i64 {
            let sender = producers[number as usize % producers.len()];
            let others: Vec<u8> = producers
                .iter()
                .copied()
                .filter(|producer| *producer != sender)
                .collect();
            view.observe(&observation(number, sender, &others, &committee));
            if drained_at.is_none() && drained(&view, &validator(4)) {
                drained_at = Some(number);
            }
            if ejectable_at.is_none() && ejectable(&view, &validator(4)) {
                ejectable_at = Some(number);
            }
            for producer in producers {
                assert!(
                    !drained(&view, &validator(producer)),
                    "producer {producer} drained at block {number}"
                );
            }
        }
        let (drained_at, ejectable_at) = (
            drained_at.expect("the silent member drains"),
            ejectable_at.expect("the silent member becomes ejectable"),
        );
        assert!(
            (19..=21).contains(&drained_at),
            "drained at block {drained_at}"
        );
        assert!(
            ejectable_at <= drained_at + 10,
            "ejectable at block {ejectable_at}, drained at {drained_at}"
        );
    }

    /// Ordered by identity rather than by map order, so the same observations
    /// always produce the same offers.
    #[test]
    fn candidates_are_ordered_by_identity() {
        let committee = [(9u8, 1_000i64), (3, 1_000), (7, 1_000), (1, 1_000)];
        let view = rewardless();
        for number in 0..=70i64 {
            view.observe(&observation(number, 9, &[9], &committee));
        }

        assert_eq!(targets(&view), vec![
            validator(1),
            validator(3),
            validator(7),
            validator(9)
        ]);
    }

    #[test]
    fn a_node_never_offers_itself() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = rewardless();
        for number in 0..=70i64 {
            view.observe(&observation(number, 1, &[1], &committee));
        }
        assert!(ejectable(&view, &validator(1)));
        assert_eq!(view.proposal(&validator(1)).ejection_offers, vec![
            validator(2)
        ]);
    }

    #[test]
    fn there_is_no_candidate_while_every_member_is_earning() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        // Each acknowledges the other: breadth 1/2 gives 0.75, at recency
        // 1/2, so 0.375 · rate · 2 of the stake a block against 2% drained
        // between blocks; 0.1 holds with margin.
        let view = with_rate(100_000);
        for number in 0..=70i64 {
            let (sender, other) = if number % 2 == 0 { (1, 2) } else { (2, 1) };
            view.observe(&observation(number, sender, &[other], &committee));
        }
        assert!(targets(&view).is_empty());
    }

    /// A validator that leaves the committee keeps its entry and its
    /// overflow — it can still be owed earnings — and stops draining.
    #[test]
    fn leaving_the_committee_freezes_the_bucket_and_keeps_overflow() {
        let full = [(1u8, 1_000i64), (2, 1_000)];
        let reduced = [(1u8, 1_000i64)];

        // Validator 2 acknowledges 1's block: 0.75 at recency 1/2, so 0.375 ·
        // rate · 2 of its stake, far past its capacity at a rate of 2.
        let view = with_rate(2_000_000);

        view.observe(&observation(0, 1, &[], &full));
        view.observe(&observation(1, 2, &[1], &full));
        let before = view.status_of(&validator(2)).expect("departing tracked");
        assert!(before.overflow > 0, "the departing member earned overflow");

        view.observe(&observation(2, 1, &[2], &reduced));
        let after_status = view.status_of(&validator(2)).expect("entry retained");
        assert_eq!(
            after_status, before,
            "an absent member's bucket is frozen whole: same level, same overflow"
        );
    }

    /// Validators 1 and 3 produce, validator 2 is silent.
    const TRIO: [(u8, i64); 3] = [(1, 1_000), (2, 1_000), (3, 1_000)];

    /// Block `number` of the trio: 1 and 3 alternate, each acknowledging the
    /// other's last block.
    fn producing(number: i64, committee: &[(u8, i64)]) -> Observation {
        let (sender, other) = if number % 2 == 0 { (1, 3) } else { (3, 1) };
        observation(number, sender, &[other], committee)
    }

    /// Validator 2 drains while 1 and 3 produce. Breadth 1/3 gives 1 − (2/3)²
    /// = 0.56, at recency 1/2: a producer earns 0.28 · rate · 3 of its stake
    /// a block against 2% drained between its blocks, so a rate of 0.1 holds
    /// it with margin.
    fn draining_second_member() -> BucketView {
        let view = with_rate(100_000);
        for number in 0..=70i64 {
            view.observe(&producing(number, &TRIO));
        }
        view
    }

    /// A frozen bucket stays past the window for as long as it is kept, and a
    /// member outside the tip's committee is not offered.
    #[test]
    fn a_member_that_left_the_committee_is_not_a_candidate() {
        let view = draining_second_member();
        assert_eq!(targets(&view), vec![validator(2)]);

        view.observe(&observation(71, 1, &[3], &[(1, 1_000), (3, 1_000)]));
        assert!(
            view.status_of(&validator(2))
                .expect("tracked")
                .blocks_below_threshold
                >= fast().eject_observation_blocks,
            "its bucket is frozen, not reset"
        );
        assert!(targets(&view).is_empty());
    }

    /// An ejected validator's bucket is frozen: it neither drains nor counts
    /// towards a new ejection.
    #[test]
    fn an_ejected_validators_bucket_is_frozen() {
        let view = draining_second_member();
        let before = view.status_of(&validator(2)).expect("tracked");
        view.settle(&frozen_floor(&TRIO, 2, &[open_from(71)]), 71);
        for number in 72..=200i64 {
            view.observe(&producing(number, &TRIO));
        }
        assert_eq!(view.status_of(&validator(2)), Some(before));
        assert!(targets(&view).is_empty());
    }

    /// A frozen validator's own block built on parents below its freeze
    /// carries a low number but a sequence number past the freeze, and
    /// credits it nothing.
    #[test]
    fn a_frozen_validators_backdated_block_credits_nothing() {
        let view = draining_second_member();
        view.settle(&frozen_floor(&TRIO, 2, &[open_from(71)]), 71);
        let before = view.status_of(&validator(2)).expect("tracked");
        let backdated = Observation {
            block_hash: obs_hash(60, 2, 75),
            ..observation(60, 2, &[1, 3], &TRIO)
        };
        view.observe(&backdated);
        assert_eq!(view.status_of(&validator(2)), Some(before));
    }

    /// A recovery may reuse a sequence number of the frozen validator's chain
    /// below its freeze, on a block numbered below it. Off that chain, it
    /// credits nothing, while the block of the chain at that number counts.
    #[test]
    fn a_reused_sequence_number_off_the_recorded_chain_credits_nothing() {
        let floor = frozen_floor(&TRIO, 2, &[open_from(71)]);
        let reused = |view: &BucketView, hash: BlockHash| {
            view.settle(&floor, 71);
            let before = view.status_of(&validator(2)).expect("tracked");
            view.observe(&Observation {
                block_hash: hash,
                ..observation(60, 2, &[1, 3], &TRIO)
            });
            (before, view.status_of(&validator(2)).expect("tracked"))
        };

        let (before, after) = reused(&draining_second_member(), obs_hash(60, 2, 60));
        assert!(after.level > before.level, "the block of the chain counts");

        let mut recovery = obs_hash(60, 2, 60).to_vec();
        recovery.push(0xEC);
        let (before, after) = reused(&draining_second_member(), Bytes::from(recovery));
        assert_eq!(after, before, "the recovery off the chain credits nothing");
    }

    /// A paid rejoin fills the bucket and credits what the refill did not
    /// need to overflow, once.
    #[test]
    fn a_paid_rejoin_refills_once_and_credits_the_surplus() {
        let view = draining_second_member();
        view.settle(&floor(bonds(&TRIO), vec![]), 70);
        let before = view.status_of(&validator(2)).expect("tracked");
        let refill = before.capacity as u128 * PPM as u128 - before.level;

        // More than the whole capacity, so some of it must be surplus.
        let rejoined = frozen_floor(&TRIO, 2, &[closed(75, 90, 2_000)]);
        view.settle(&rejoined, 90);
        let after = view.status_of(&validator(2)).expect("tracked");
        assert_eq!(after.level, after.capacity as u128 * PPM as u128);
        assert_eq!(
            after.overflow,
            before.overflow + 2_000 * PPM as u128 - refill
        );
        assert_eq!(after.blocks_below_threshold, 0);

        view.settle(&rejoined, 91);
        assert_eq!(
            view.status_of(&validator(2)),
            Some(after),
            "the same rejoin applies once"
        );
        view.observe(&producing(92, &TRIO));
        let next = view.status_of(&validator(2)).expect("tracked");
        assert_eq!(
            next.overflow, after.overflow,
            "a block after the rejoin does not apply it again"
        );
    }

    /// A rejoin paid below the block a view credits from predates its view:
    /// the level refills, and the view credits none of the topup it may
    /// already have been paid back.
    #[test]
    fn a_rejoin_paid_before_the_view_began_refills_without_crediting() {
        let view = draining_second_member();
        let before = view.status_of(&validator(2)).expect("tracked");
        view.start(&frozen_floor(&TRIO, 2, &[closed(71, 72, 500)]), 72, 73);
        let after = view.status_of(&validator(2)).expect("tracked");
        assert_eq!(after.level, after.capacity as u128 * PPM as u128);
        assert_eq!(after.overflow, before.overflow);
    }

    /// A rejoin applies before the first block numbered above it, wherever
    /// that block arrives in admission order.
    #[test]
    fn a_rejoin_applies_before_the_first_block_numbered_above_it() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = rewardless();
        view.settle(&floor(bonds(&committee), vec![]), 0);
        for number in 1..=20i64 {
            view.observe(&observation(number, 1, &[1], &committee));
        }
        view.settle(&frozen_floor(&committee, 2, &[closed(5, 10, 0)]), 20);
        let status = view.status_of(&validator(2)).expect("tracked");
        let full = 1_000u128 * PPM as u128;
        let drain = 1_000u128 * fast().lambda_ppm as u128;
        assert_eq!(
            status.level,
            full - 10 * drain,
            "full after the rejoin at 10, then the ten blocks above it drain"
        );
    }

    fn claimed_floor(committee: &[(u8, i64)], total: i64) -> FloorState {
        FloorState {
            claimed: vec![Claimed {
                validator: validator(2),
                total: stake(total),
                payments: Vec::new(),
            }],
            ..floor(bonds(committee), vec![])
        }
    }

    /// Payments come off the overflow as the floor's running total grows,
    /// once each, and a view that credited less than was paid stops at zero.
    #[test]
    fn a_paid_claim_debits_overflow_once_and_stops_at_zero() {
        let view = draining_second_member();
        view.settle(&floor(bonds(&TRIO), vec![]), 70);
        let rejoined = [closed(75, 90, 2_000)];
        view.settle(&frozen_floor(&TRIO, 2, &rejoined), 90);
        let at = |total: i64| FloorState {
            freezes: vec![(validator(2), rejoined.to_vec())],
            ..claimed_floor(&TRIO, total)
        };
        let before = owed(&view, &validator(2));

        view.settle(&at(10), 100);
        let after = owed(&view, &validator(2));
        assert_eq!(after, before - 10 * PPM as u128);
        view.settle(&at(10), 101);
        assert_eq!(
            owed(&view, &validator(2)),
            after,
            "the same total debits once"
        );

        view.settle(&at(i64::MAX / 2), 102);
        assert_eq!(owed(&view, &validator(2)), 0);
    }

    /// A validator that leaves the bond and bonds again is not debited, in its
    /// new entry, what it was paid before it left.
    #[test]
    fn a_returning_validator_is_not_debited_what_it_was_paid_before_leaving() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = with_rate(WHOLE_UNITS_FOR_TWO);
        view.settle(&floor(bonds(&committee), vec![]), 0);
        view.observe(&observation(1, 2, &[1, 2], &committee));
        let paid = (view.status_of(&validator(2)).expect("tracked").overflow / PPM as u128) as i64;
        view.settle(&claimed_floor(&committee, paid), 1);
        assert_eq!(
            owed(&view, &validator(2)),
            0,
            "the first stake's overflow is paid"
        );

        let left = FloorState {
            claimed: claimed_floor(&committee, paid).claimed,
            ..floor(bonds(&[(1, 1_000)]), vec![])
        };
        view.settle(&left, 2);
        assert!(
            view.status_of(&validator(2)).is_none(),
            "its stake has left"
        );

        view.settle(&claimed_floor(&committee, paid), 3);
        view.observe(&observation(4, 2, &[1, 2], &committee));
        let credited = view
            .status_of(&validator(2))
            .expect("bonded again")
            .overflow;
        assert!(credited > 0);
        assert_eq!(owed(&view, &validator(2)), credited);
    }

    /// Payments made below the block a view credits from drew on overflow it
    /// never credited, so they are not taken off.
    #[test]
    fn payments_before_the_view_began_are_not_taken_off() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = with_rate(WHOLE_UNITS_FOR_TWO);
        view.start(&claimed_floor(&committee, 7), 0, 1);
        view.observe(&observation(1, 2, &[1, 2], &committee));
        let credited = view.status_of(&validator(2)).expect("tracked").overflow;
        assert!(credited > 0);
        assert_eq!(owed(&view, &validator(2)), credited);
    }

    /// A view rebuilt over blocks a claim was already paid from takes that
    /// payment off, though its starting floor recorded it.
    #[test]
    fn a_payment_inside_the_credited_span_is_taken_off_a_begun_view() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = with_rate(WHOLE_UNITS_FOR_TWO);
        let paid = FloorState {
            claimed: vec![Claimed {
                validator: validator(2),
                total: stake(7),
                payments: vec![
                    Payment {
                        at: 1,
                        amount: stake(3),
                    },
                    Payment {
                        at: 4,
                        amount: stake(4),
                    },
                ],
            }],
            ..floor(bonds(&committee), vec![])
        };
        view.start(&paid, 5, 2);
        for number in 2..=6i64 {
            view.observe(&observation(number, 2, &[1, 2], &committee));
        }
        let credited = view.status_of(&validator(2)).expect("tracked").overflow;
        assert!(credited > 4 * PPM as u128);
        assert_eq!(
            owed(&view, &validator(2)),
            credited - 4 * PPM as u128,
            "the payment at 4 drew on blocks this view credits; the one at 1 did not"
        );
    }

    /// A freeze covers the same blocks however late a view learns of it: two
    /// views of the same blocks, one told of the ejection before them and one
    /// after, credit the same.
    #[test]
    fn a_freeze_covers_the_same_blocks_whenever_a_view_learns_of_it() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000), (4, 1_000)];
        let ejected = frozen_floor(&committee, 2, &[open_from(3)]);
        let early = with_rate(rate_paying_four(500));
        let late = with_rate(rate_paying_four(500));
        early.settle(&floor(bonds(&committee), vec![]), 0);
        late.settle(&floor(bonds(&committee), vec![]), 0);
        early.settle(&ejected, 0);
        for number in 1..=8i64 {
            let sender = (number % 4 + 1) as u8;
            let block = observation(number, sender, &[1, 2, 3, 4], &committee);
            early.observe(&block);
            late.observe(&block);
        }
        late.settle(&ejected, 8);
        assert_eq!(
            early.status_of(&validator(2)),
            late.status_of(&validator(2)),
            "the same blocks under the same freeze credit the same"
        );
    }

    /// The log keeps only the blocks the retention window still covers below
    /// the floor, and what it prunes stays in the entries.
    #[test]
    fn the_log_is_pruned_below_the_retention_window_and_its_blocks_stay_counted() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let params = LeakyBucketParams {
            retention_window_blocks: 10,
            reward: paying(WHOLE_UNITS_FOR_TWO / 2),
            ..fast()
        };
        let pruned = BucketView::new(params);
        let kept = BucketView::new(LeakyBucketParams {
            retention_window_blocks: i64::MAX,
            ..params
        });
        for view in [&pruned, &kept] {
            view.settle(&floor(bonds(&committee), vec![]), 0);
            for number in 1..=50i64 {
                let sender = (number % 2 + 1) as u8;
                view.observe(&observation(number, sender, &[1, 2], &committee));
            }
            view.settle(&floor(bonds(&committee), vec![]), 50);
        }
        assert_eq!(pruned.logged(), 11, "blocks 40 through 50");
        assert_eq!(kept.logged(), 50);
        assert_eq!(
            pruned.status_of(&validator(2)),
            kept.status_of(&validator(2))
        );

        let ejected = frozen_floor(&committee, 2, &[open_from(45)]);
        for view in [&pruned, &kept] {
            view.settle(&ejected, 50);
        }
        assert_eq!(
            pruned.status_of(&validator(2)),
            kept.status_of(&validator(2)),
            "a freeze inside the window rebuilds from what the log kept"
        );
    }

    /// A closed freeze the epoch sweep drops for age still covers its blocks,
    /// both when a later floor no longer records it and when a proposal is
    /// decided under such a floor.
    #[test]
    fn a_freeze_the_epoch_sweep_drops_still_covers_its_blocks() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let params = LeakyBucketParams {
            retention_window_blocks: 10,
            reward: paying(WHOLE_UNITS_FOR_TWO / 2),
            ..fast()
        };
        let swept = BucketView::new(params);
        let kept = BucketView::new(LeakyBucketParams {
            retention_window_blocks: i64::MAX,
            ..params
        });
        let freeze = [closed(5, 8, 0)];
        for view in [&swept, &kept] {
            view.settle(&floor(bonds(&committee), vec![]), 0);
            for number in 1..=30i64 {
                let sender = (number % 2 + 1) as u8;
                view.observe(&observation(number, sender, &[1, 2], &committee));
            }
            view.settle(&frozen_floor(&committee, 2, &freeze), 10);
        }
        let without_it = floor(bonds(&committee), vec![]);
        let at_19 = knowing(&without_it, 19);
        assert_eq!(
            swept.proposal_at(&validator(OBSERVER), &at_19),
            swept.proposal(&validator(OBSERVER)),
            "a floor past the freeze's window decides as one that records it"
        );

        swept.settle(&without_it, 19);
        kept.settle(&frozen_floor(&committee, 2, &freeze), 19);
        assert_eq!(
            swept.status_of(&validator(2)),
            kept.status_of(&validator(2)),
            "the floor that swept the freeze leaves the bucket as one that kept it"
        );
    }

    /// The same blocks, in the same order, under the same floor, leave the
    /// same proposal whether the view learned that floor's freezes before the
    /// blocks or after them.
    mod replay {
        use proptest::prelude::*;

        use super::*;

        const W: u8 = 2;

        fn interval_set() -> impl Strategy<Value = Vec<FreezeInterval>> {
            prop::collection::vec((1i64..60, 0i64..30, 0i64..3_000, prop::bool::ANY), 0..3)
                .prop_map(|raw| {
                    let mut from = 0;
                    let mut intervals = Vec::new();
                    for (gap, length, topup, closed) in raw {
                        from += gap;
                        if closed {
                            let at = from + length;
                            intervals.push(super::closed(from, at, topup));
                            from = at + 1;
                        } else {
                            intervals.push(open_from(from));
                            break;
                        }
                    }
                    intervals
                })
        }

        proptest! {
            #![proptest_config(ProptestConfig { cases: 1024, .. ProptestConfig::default() })]

            #[test]
            fn replay_under_a_floor_equals_a_view_that_knew_it_from_the_start(
                rate in prop_oneof![0u64..30_000, 0u64..6_000_000],
                order in Just((1i64..=150).collect::<Vec<_>>()).prop_shuffle(),
                senders in prop::collection::vec(1u8..=4, 150),
                learn_at in 0usize..150,
                intervals in interval_set(),
            ) {
                let committee = [(1u8, 1_000i64), (W, 1_000), (3, 700), (4, 1_300)];
                let early = with_rate(rate);
                let late = with_rate(rate);
                let never = with_rate(rate);
                let empty = floor(bonds(&committee), vec![]);
                let frozen = frozen_floor(&committee, W, &intervals);
                for view in [&early, &late, &never] {
                    view.settle(&empty, 0);
                }
                early.settle(&frozen, 0);
                for (index, number) in order.iter().enumerate() {
                    if index == learn_at {
                        late.settle(&frozen, 0);
                    }
                    let sender = senders[*number as usize - 1];
                    let block = observation(*number, sender, &[1, 2, 3, 4], &committee);
                    for view in [&early, &late, &never] {
                        view.observe(&block);
                    }
                }
                let knowledge = knowing(&frozen, 0);
                let expected = early.proposal_at(&validator(OBSERVER), &knowledge);
                prop_assert_eq!(&late.proposal_at(&validator(OBSERVER), &knowledge), &expected);
                prop_assert_eq!(&never.proposal_at(&validator(OBSERVER), &knowledge), &expected);
                prop_assert_eq!(late.status_of(&validator(W)), early.status_of(&validator(W)));

                // A floor far enough above every closed freeze that the epoch
                // sweep has dropped them all.
                let open: Vec<FreezeInterval> = intervals
                    .iter()
                    .filter(|interval| interval.rejoin.is_none())
                    .cloned()
                    .collect();
                let last_rejoin = intervals
                    .iter()
                    .filter_map(|interval| interval.rejoin.as_ref().map(|rejoin| rejoin.at))
                    .max()
                    .unwrap_or(0);
                let swept_at = last_rejoin + fast().retention_window_blocks + 1;
                let swept = knowing(&frozen_floor(&committee, W, &open), swept_at);
                for view in [&early, &late] {
                    prop_assert_eq!(&view.proposal_at(&validator(OBSERVER), &swept), &expected);
                }
            }
        }
    }

    /// A freeze stops the drain, not the bond: a stake that changes while
    /// frozen moves the level with it, so the shortfall a rejoin must cover
    /// and the surplus it credits are measured against the stake held.
    #[test]
    fn a_bond_change_during_a_freeze_reseats_the_frozen_bucket() {
        let full = [(1u8, 1_000i64), (2, 1_000)];
        let halved = [(1u8, 1_000i64), (2, 500)];
        let view = rewardless();
        view.settle(&floor(bonds(&full), vec![]), 0);
        for number in 1..=20i64 {
            view.observe(&observation(number, 1, &[1], &full));
        }
        view.settle(&frozen_floor(&halved, 2, &[open_from(21)]), 20);
        for number in 21..=30i64 {
            view.observe(&observation(number, 1, &[1], &halved));
        }
        let shortfall = small(&view.proposal(&validator(OBSERVER)).shortfall[&validator(2)]);
        assert_eq!(
            shortfall,
            95 * PPM as u128,
            "19 drains leave 81% of the bond, so 19% of the 500 held is short"
        );

        view.settle(&frozen_floor(&halved, 2, &[closed(21, 30, 150)]), 30);
        view.observe(&observation(31, 1, &[1], &halved));
        assert_eq!(
            view.status_of(&validator(2)).expect("tracked").overflow,
            55 * PPM as u128,
            "a topup of 150 refills the 95 short and credits the rest"
        );
    }

    /// A late block numbered below a slash still lists the slashed validator,
    /// but the view does not let it back in.
    #[test]
    fn a_late_block_does_not_bring_back_a_slashed_validator() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = BucketView::new(fast());
        view.settle(&floor(bonds(&committee), vec![]), 0);
        for number in 1..=10i64 {
            view.observe(&observation(number, 1, &[1, 2], &committee));
        }
        view.settle(&floor(bonds(&[(1, 1_000), (2, 0)]), vec![]), 10);
        view.observe(&observation(5, 2, &[1, 2], &committee));
        assert!(view.status_of(&validator(2)).is_none());
    }

    /// A member this node first sees while it is ejected is kept, frozen at
    /// the threshold its ejection found it below.
    #[test]
    fn a_member_first_seen_ejected_starts_at_the_threshold() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let view = BucketView::new(fast());
        view.settle(&frozen_floor(&committee, 2, &[open_from(0)]), 0);
        for number in 1..=100i64 {
            view.observe(&observation(number, 1, &[1], &committee));
        }
        let entry = view.status_of(&validator(2)).expect("an entry is kept");
        assert_eq!(
            entry.level,
            entry.capacity as u128 * fast().theta_eject_ppm as u128
        );
    }

    /// A view rebuilt after an ejection that lies below its window cannot see
    /// the drain, so the shortfall it holds is the one the ejection proved:
    /// from the threshold to full.
    #[test]
    fn a_view_rebuilt_during_a_grace_holds_only_the_proven_shortfall() {
        let committee = [(1u8, 1_000i64), (2, 1_000)];
        let rebuilt = rewardless();
        rebuilt.start(&frozen_floor(&committee, 2, &[open_from(30)]), 100, 50);
        for number in 50..=100i64 {
            rebuilt.observe(&observation(number, 1, &[1], &committee));
        }
        assert_eq!(
            small(&rebuilt.proposal(&validator(OBSERVER)).shortfall[&validator(2)]),
            100 * PPM as u128,
            "a tenth of the bond lifts it from the threshold to full"
        );
    }

    fn reward_of(view: &BucketView, observation: &Observation) -> u128 {
        small(&observation.reward(&view.params().reward))
    }

    /// The published bound `Cum_W(V) − C(W) − ClaimedOverflow_W` is not a
    /// lower bound on what an honest view holds: the bucket refills as often
    /// as it drains, so over time it absorbs far more than `C(W)`. Here a
    /// member earns less each turn than it drains between turns, so its
    /// overflow stays nothing while that bound grows.
    #[test]
    fn the_cumulative_bound_exceeds_an_honest_view_once_drain_absorbs_the_reward() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000), (4, 1_000)];
        // 20 a turn against 4 drains of 10 between turns. Every member enters
        // full, so the member proposes only once it has drained below that.
        let view = with_rate(rate_paying_four(20));
        let mut cum = 0u128;
        for number in 1..=400i64 {
            let sender = ((number + 1) % 4 + 1) as u8;
            let block = observation(number, sender, &[1, 2, 3, 4], &committee);
            if sender == 2 {
                cum += reward_of(&view, &block);
            }
            view.observe(&block);
        }
        let capacity = 1_000u128 * PPM as u128;
        let bound = cum - capacity;
        let overflow = view.status_of(&validator(2)).expect("tracked").overflow;
        assert_eq!(overflow, 0, "the honest view holds no overflow");
        assert!(bound > 0, "yet the bound claims {bound} of it");
    }

    /// A reward above `(1 − θ) · C(W)` need not lift an empty bucket past the
    /// threshold: from empty, crossing `θ · C` takes `θ · C`.
    #[test]
    fn a_reward_above_the_complement_need_not_lift_an_empty_bucket_past_the_threshold() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000), (4, 1_000)];
        let view = with_rate(rate_paying_four(500));
        for number in 1..=150i64 {
            let sender = [1u8, 3, 4][number as usize % 3];
            view.observe(&observation(number, sender, &[1, 3, 4], &committee));
        }
        assert_eq!(
            view.status_of(&validator(2)).expect("tracked").level,
            0,
            "the silent member has drained to nothing"
        );
        let block = observation(151, 2, &[1, 3, 4], &committee);
        let reward = reward_of(&view, &block);
        view.observe(&block);

        let capacity = 1_000u128 * PPM as u128;
        let theta = view.params().theta_eject_ppm as u128;
        assert!(
            reward * PPM as u128 > (PPM as u128 - theta) * capacity,
            "the reward clears (1 − θ) · C"
        );
        assert!(
            drained(&view, &validator(2)),
            "yet the honest view still finds it drained, so its yea is honest"
        );
    }

    /// A frozen view credits nothing from W's blocks, so a bound summing every
    /// W-block regardless claims overflow the view never held.
    #[test]
    fn a_bound_over_every_w_block_counts_blocks_a_frozen_view_never_credits() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000), (4, 1_000)];
        let view = with_rate(rate_paying_four(500));
        view.settle(&frozen_floor(&committee, 2, &[open_from(0)]), 0);
        let mut cum = 0u128;
        for number in 1..=40i64 {
            let sender = (number % 4 + 1) as u8;
            let block = observation(number, sender, &[1, 2, 3, 4], &committee);
            if sender == 2 {
                cum += reward_of(&view, &block);
            }
            view.observe(&block);
        }
        let capacity = 1_000u128 * PPM as u128;
        assert_eq!(view.status_of(&validator(2)).expect("tracked").overflow, 0);
        assert!(
            cum > capacity,
            "the bound claims {} for a view that credited nothing",
            cum - capacity
        );
    }

    /// A fresh W-block's reward cannot prove a yea on ejecting W dishonest,
    /// whatever its size: the view keeps draining with every block it accepts
    /// before voting, and nothing bounds how many it accepts. Here a reward
    /// that alone fills the bucket is followed by twenty blocks from the rest,
    /// and the honest view finds W drained.
    #[test]
    fn any_fresh_reward_drains_away_before_the_vote() {
        let committee = [(1u8, 1_000i64), (2, 1_000), (3, 1_000), (4, 1_000)];
        let view = with_rate(rate_paying_four(5_000));
        let block = observation(1, 2, &[1, 2, 3, 4], &committee);
        let reward = reward_of(&view, &block);
        view.observe(&block);
        let capacity = 1_000u128 * PPM as u128;
        assert!(reward >= capacity, "the reward alone fills the bucket");
        for number in 2..=21i64 {
            let sender = [1u8, 3, 4][number as usize % 3];
            view.observe(&observation(number, sender, &[1, 2, 3, 4], &committee));
        }
        assert!(
            drained(&view, &validator(2)),
            "an honest view votes yea on ejecting W after W's fresh block"
        );
    }

    /// The bound a nay is slashed on sums blocks of the claimant that the
    /// voter's view credited, a subset of every block it observed. Summed over
    /// every observed block, it still never exceeds what the view holds.
    mod strict_bound {
        use proptest::prelude::*;

        use super::*;

        const W: u8 = 2;

        #[derive(Clone, Debug)]
        struct Block {
            sender: u8,
            parents: Vec<u8>,
            w_stake: i64,
        }

        /// What the floor records at one stage: the first `starts` freezes are
        /// known, the first `ends` of them with their rejoins, and `claimed`
        /// has been paid.
        #[derive(Clone, Copy, Debug)]
        struct Stage {
            starts: usize,
            ends: usize,
            claimed: i64,
        }

        fn known(intervals: &[FreezeInterval], stage: Stage) -> Vec<FreezeInterval> {
            intervals
                .iter()
                .take(stage.starts)
                .enumerate()
                .map(|(index, interval)| FreezeInterval {
                    from: interval.from,
                    from_hash: interval.from_hash.clone(),
                    rejoin: if index < stage.ends {
                        interval.rejoin.clone()
                    } else {
                        None
                    },
                })
                .collect()
        }

        fn stage_floor(intervals: &[FreezeInterval], stage: Stage) -> FloorState {
            let base = [(1u8, 1_000i64), (W, 1_000), (3, 700), (4, 1_300)];
            FloorState {
                claimed: vec![Claimed {
                    validator: validator(W),
                    total: stake(stage.claimed),
                    payments: Vec::new(),
                }],
                ..frozen_floor(&base, W, &known(intervals, stage))
            }
        }

        fn intervals() -> impl Strategy<Value = Vec<FreezeInterval>> {
            prop::collection::vec((1i64..80, 0i64..40, 0i64..3_000), 0..4).prop_map(|raw| {
                let mut from = 0;
                raw.into_iter()
                    .map(|(gap, length, topup)| {
                        from += gap;
                        let at = from + length;
                        let interval = closed(from, at, topup);
                        from = at + 1;
                        interval
                    })
                    .collect()
            })
        }

        fn blocks(count: usize) -> impl Strategy<Value = Vec<Block>> {
            prop::collection::vec(
                (1u8..=4, prop::collection::vec(1u8..=4, 0..4), 1i64..2_000).prop_map(
                    |(sender, parents, w_stake)| Block {
                        sender,
                        parents,
                        w_stake,
                    },
                ),
                count,
            )
        }

        /// What happens between admissions: nothing, the floor advancing a
        /// stage, or a payment.
        #[derive(Clone, Copy, Debug)]
        enum Between {
            Nothing,
            Advance,
            Pay(i64),
        }

        fn between() -> impl Strategy<Value = Between> {
            prop_oneof![
                6 => Just(Between::Nothing),
                2 => Just(Between::Advance),
                1 => (0i64..3_000).prop_map(Between::Pay),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig { cases: 4096, .. ProptestConfig::default() })]

            /// The bound — `Σ max(0, R(P) − C_P(W))` over the W-blocks a
            /// floor's freezes leave uncovered, less all W was ever paid by
            /// that floor — never exceeds the overflow an honest view holds
            /// under that same floor, whatever it drained, in whatever order
            /// it accepted the blocks, and however far its own floor lags or
            /// leads the one asked about.
            #[test]
            fn the_strict_bound_never_exceeds_an_honest_view_under_the_same_floor(
                rate in prop_oneof![0u64..30_000, 0u64..6_000_000],
                intervals in intervals(),
                block_list in blocks(200),
                order in Just((1i64..=200).collect::<Vec<_>>()).prop_shuffle(),
                gaps in prop::collection::vec(between(), 200),
                asked in prop::collection::vec(0usize..64, 200),
            ) {
                let view = with_rate(rate);
                let mut stages = vec![Stage { starts: 0, ends: 0, claimed: 0 }];
                view.settle(&stage_floor(&intervals, stages[0]), 0);
                let mut observed: Vec<(i64, Observation)> = Vec::new();
                for (step, number) in order.iter().enumerate() {
                    let current = *stages.last().expect("a stage");
                    match gaps[step] {
                        Between::Nothing => {}
                        Between::Advance => {
                            let next = if current.ends < current.starts {
                                Stage { ends: current.ends + 1, ..current }
                            } else if current.starts < intervals.len() {
                                Stage { starts: current.starts + 1, ..current }
                            } else {
                                current
                            };
                            stages.push(next);
                            view.settle(&stage_floor(&intervals, next), 0);
                        }
                        Between::Pay(amount) => {
                            let next = Stage { claimed: current.claimed + amount, ..current };
                            stages.push(next);
                            view.settle(&stage_floor(&intervals, next), 0);
                        }
                    }
                    let block = &block_list[*number as usize - 1];
                    let base = [(1u8, 1_000i64), (3, 700), (4, 1_300)];
                    let mut committee = base.to_vec();
                    committee.push((W, block.w_stake));
                    let observation = observation(*number, block.sender, &block.parents, &committee);
                    view.observe(&observation);
                    observed.push((block.w_stake, observation));

                    let stage = stages[asked[step] % stages.len()];
                    let frozen = known(&intervals, stage);
                    let spill: u128 = observed
                        .iter()
                        .filter(|(_, obs)| obs.sender == validator(W))
                        .filter(|(_, obs)| {
                            !frozen.iter().any(|interval| {
                                interval.covers(
                                    obs.block_number,
                                    Some(
                                        chain_below(&validator(W), interval.from)
                                            .contains(&obs.block_hash),
                                    ),
                                )
                            })
                        })
                        .map(|(w_stake, obs)| {
                            reward_of(&view, obs).saturating_sub(*w_stake as u128 * PPM as u128)
                        })
                        .sum();
                    let bound = spill.saturating_sub(stage.claimed as u128 * PPM as u128);
                    let holds = view
                        .proposal_at(&validator(OBSERVER), &knowing(&stage_floor(&intervals, stage), 0))
                        .overflow
                        .get(&validator(W))
                        .map(small)
                        .unwrap_or(0);
                    prop_assert!(bound <= holds, "bound {} over overflow {}", bound, holds);
                }
            }
        }
    }
}
