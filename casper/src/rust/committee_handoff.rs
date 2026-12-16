//! Committee handoffs: members of a committee name the committee that follows
//! it, by root, in blocks whose finalized floor knows both; a quorum of those
//! blocks becomes a handoff record in PoS. PoS keeps each changed committee
//! until its handoff is recorded, and records are made oldest first, so a
//! handoff can be recorded however far the floor has moved on.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    AnchorProof, BlockCommitment, BlockMessage, Bond, HandoffRecord, Statement, Unheard,
};
use num_bigint::BigInt;
use prost::bytes::Bytes;
use shared::rust::store::key_value_store::MissingBlockContext;

use crate::rust::chain_parameters::ChainParameters;
use crate::rust::errors::CasperError;
use crate::rust::finality::floor_context::FloorContext;
use crate::rust::safety::clique_oracle::{ft_decides_exact, FtThreshold};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validate::Validate;

/// The committees PoS keeps at a finalized floor, by the first epoch each
/// serves: the latest recorded handoff's (epoch 0's before any), and each
/// later changed committee whose handoff is not recorded yet.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorCommittees {
    pub epoch: i64,
    by_epoch: BTreeMap<i64, Vec<Bond>>,
}

impl FloorCommittees {
    pub fn epoch_of(floor_number: i64, epoch_length: i32) -> Result<i64, CasperError> {
        if epoch_length < 1 {
            return Err(CasperError::RuntimeError(format!(
                "epoch length {epoch_length} is not positive"
            )));
        }
        Ok(floor_number / i64::from(epoch_length))
    }

    pub async fn read(
        floor: &FloorContext,
        epoch_length: i32,
        runtime_manager: &RuntimeManager,
    ) -> Result<Self, CasperError> {
        Ok(Self {
            epoch: Self::epoch_of(floor.floor.block_number, epoch_length)?,
            by_epoch: runtime_manager.committees(&floor.floor_state).await?,
        })
    }

    /// The committee serving `epoch`, for any epoch from the latest recorded
    /// handoff's on.
    pub fn committee(&self, epoch: i64) -> Option<&[Bond]> {
        self.by_epoch
            .range(..=epoch)
            .next_back()
            .map(|(_, committee)| committee.as_slice())
    }

    /// The changed epochs whose handoff is not recorded, oldest first. Records
    /// are made in this order, each weighed against the committee before.
    pub fn unrecorded(&self) -> impl Iterator<Item = i64> + '_ {
        self.by_epoch.keys().skip(1).copied()
    }

    /// The handoff of the committee that starts serving at `epoch`, while it
    /// is not recorded.
    pub fn handoff(&self, epoch: i64) -> Option<Statement> {
        self.unrecorded().find(|unrecorded| *unrecorded == epoch)?;
        Some(Statement::CommitteeHandoff {
            epoch,
            committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(&self.by_epoch[&epoch])),
        })
    }
}

/// What a node knows of its chain's genesis to weigh a committee: its hash,
/// which a justification names for a validator not yet heard from, and its
/// bonds, the first committee, whose members always count.
#[derive(Clone, Debug, PartialEq)]
pub struct Genesis {
    pub hash: BlockHash,
    pub bonds: Vec<Bond>,
}

impl Genesis {
    pub fn of(block: &BlockMessage) -> Self {
        Self {
            hash: block.block_hash.clone(),
            bonds: block.body.state.bonds.clone(),
        }
    }
}

/// The genesis block `hash` names, which every node holds.
pub fn held_genesis(
    block_store: &KeyValueBlockStore,
    hash: &BlockHash,
) -> Result<BlockMessage, CasperError> {
    block_store
        .get(hash)?
        .ok_or_else(|| CasperError::BlockNotHeld(hash.clone(), MissingBlockContext::new("genesis")))
}

/// Whether `commitments` hold a finality quorum of `committee`: each is a
/// block its sender signed, the senders are distinct members, and their stake
/// decides as finality's rule does.
///
/// The quorum is weighed as finality weighs it: a member that genesis did not
/// bond counts only once it has been heard from. A member is left out only
/// with proof, from every signer's justifications, that the signer had not
/// heard from it.
pub fn heard_quorum(
    commitments: &[BlockCommitment],
    unheard: &[Unheard],
    committee: &[Bond],
    genesis: &Genesis,
    threshold: FtThreshold,
) -> Result<(), String> {
    let mut left_out = HashSet::new();
    for member in unheard {
        if !committee
            .iter()
            .any(|bond| bond.validator == member.validator)
        {
            return Err("an unheard validator is not in the committee".to_string());
        }
        if genesis
            .bonds
            .iter()
            .any(|bond| bond.validator == member.validator)
        {
            return Err("genesis bonded an unheard validator, so it counts".to_string());
        }
        let proven = member.proofs.len() == commitments.len()
            && member
                .proofs
                .iter()
                .zip(commitments)
                .all(|(proof, commitment)| {
                    proto_util::proves_unheard(proof, commitment, &member.validator, &genesis.hash)
                });
        if !proven {
            return Err("a signer had heard from a validator left out".to_string());
        }
        if !left_out.insert(member.validator.clone()) {
            return Err("one validator is left out twice".to_string());
        }
    }
    let mut signers = HashSet::new();
    let mut signed_stake = BigInt::from(0);
    for commitment in commitments {
        if !Validate::commitment_signature(commitment, &proto_util::commitment_hash(commitment)) {
            return Err("a commitment is not signed by its sender".to_string());
        }
        if left_out.contains(&commitment.sender) {
            return Err("a signer is left out".to_string());
        }
        let stake = committee
            .iter()
            .find(|bond| bond.validator == commitment.sender)
            .ok_or("a signer is not in the committee")?;
        if !signers.insert(commitment.sender.clone()) {
            return Err("two commitments have one sender".to_string());
        }
        signed_stake += stake.stake.to_bigint();
    }
    let total: BigInt = committee
        .iter()
        .filter(|bond| !left_out.contains(&bond.validator))
        .map(|bond| bond.stake.to_bigint())
        .sum();
    if ft_decides_exact(
        signed_stake.clone(),
        signed_stake,
        total,
        threshold.num,
        threshold.den,
        true,
    ) {
        Ok(())
    } else {
        Err("the signers do not hold a quorum of the committee".to_string())
    }
}

/// The unheard proofs with which the signers of `blocks` hold a quorum of
/// `committee`: none when they hold it counting every member, else a proof
/// for each member genesis did not bond and none of them had heard from.
/// `None` when they hold no quorum either way.
pub(crate) fn quorum_proofs(
    blocks: &[BlockMessage],
    committee: &[Bond],
    genesis: &Genesis,
    threshold: FtThreshold,
) -> Option<Vec<Unheard>> {
    let commitments: Vec<BlockCommitment> =
        blocks.iter().map(proto_util::block_commitment).collect();
    if heard_quorum(&commitments, &[], committee, genesis, threshold).is_ok() {
        return Some(Vec::new());
    }
    let unheard: Vec<Unheard> = committee
        .iter()
        .filter(|bond| {
            !genesis
                .bonds
                .iter()
                .any(|bonded| bonded.validator == bond.validator)
                && !blocks.iter().any(|block| block.sender == bond.validator)
        })
        .filter_map(|bond| {
            blocks
                .iter()
                .map(|block| proto_util::unheard_proof(block, &bond.validator, &genesis.hash))
                .collect::<Option<Vec<_>>>()
                .map(|proofs| Unheard {
                    validator: bond.validator.clone(),
                    proofs,
                })
        })
        .collect();
    heard_quorum(&commitments, &unheard, committee, genesis, threshold)
        .is_ok()
        .then_some(unheard)
}

/// Whether `record` proves its committee: each commitment's statements carry
/// the handoff of that committee, as its proof shows, and the signers hold a
/// quorum of `prior`, the committee before, as [`heard_quorum`] weighs it.
pub fn verify_record(
    record: &HandoffRecord,
    prior: &[Bond],
    genesis: &Genesis,
    threshold: FtThreshold,
) -> Result<(), String> {
    let handoff = Statement::CommitteeHandoff {
        epoch: record.epoch,
        committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(&record.committee)),
    };
    if record.handoff_proofs.len() != record.commitments.len()
        || record
            .commitments
            .iter()
            .zip(&record.handoff_proofs)
            .any(|(commitment, proof)| {
                !proto_util::proves_statement(&commitment.statements_root, &handoff, proof)
            })
    {
        return Err("a commitment does not carry the record's handoff".to_string());
    }
    heard_quorum(
        &record.commitments,
        &record.unheard,
        prior,
        genesis,
        threshold,
    )
}

/// The most handoff records one page carries.
pub const RECORDS_PAGE: usize = 64;

/// The recorded epochs of the next page above `after_epoch`, up to
/// `up_to_epoch`, oldest first.
pub fn records_page(recorded: &BTreeSet<i64>, after_epoch: i64, up_to_epoch: i64) -> Vec<i64> {
    if up_to_epoch <= after_epoch {
        return Vec::new();
    }
    recorded
        .range(after_epoch + 1..=up_to_epoch)
        .take(RECORDS_PAGE)
        .copied()
        .collect()
}

/// The latest handoff record PoS holds in `state` at or below `epoch`.
pub async fn latest_record_at(
    runtime_manager: &RuntimeManager,
    state: &BlockHash,
    epoch: i64,
) -> Result<Option<HandoffRecord>, CasperError> {
    let recorded = runtime_manager.recorded_epochs(state).await?;
    let Some(latest) = recorded.range(..=epoch).next_back().copied() else {
        return Ok(None);
    };
    runtime_manager
        .handoff_records(state, &[latest])
        .await?
        .remove(&latest)
        .map(Some)
        .ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "PoS lists epoch {latest} as recorded but holds no record of it"
            ))
        })
}

/// The committee a joiner derives from its pinned genesis, following the
/// handoff records one at a time, oldest first.
pub struct CommitteeChain {
    genesis: Genesis,
    epoch: i64,
    committee: Vec<Bond>,
}

impl CommitteeChain {
    /// Starts at the genesis `proof` commits, which must be the one whose
    /// hash this node pins.
    pub fn from_genesis(proof: &AnchorProof, genesis_hash: &BlockHash) -> Result<Self, String> {
        if proto_util::commitment_hash(&proof.genesis) != *genesis_hash {
            return Err("its genesis commitment is not of this node's genesis".to_string());
        }
        if proof.genesis.bonds_root != proto_util::bonds_root(&proof.genesis_bonds) {
            return Err("its genesis bonds are not the ones genesis commits".to_string());
        }
        Ok(Self {
            genesis: Genesis {
                hash: genesis_hash.clone(),
                bonds: proof.genesis_bonds.clone(),
            },
            epoch: 0,
            committee: proof.genesis_bonds.clone(),
        })
    }

    /// The epoch of the last record followed, 0 at genesis.
    pub fn epoch(&self) -> i64 { self.epoch }

    /// Follows `record`, which must be of a later epoch than the last one and
    /// signed by a quorum of the committee derived so far.
    pub fn follow(&mut self, record: &HandoffRecord, threshold: FtThreshold) -> Result<(), String> {
        if record.epoch <= self.epoch {
            return Err(format!(
                "the handoff record of epoch {} does not follow epoch {}",
                record.epoch, self.epoch
            ));
        }
        verify_record(record, &self.committee, &self.genesis, threshold)
            .map_err(|reason| format!("the handoff record of epoch {}: {reason}", record.epoch))?;
        self.epoch = record.epoch;
        self.committee = record.committee.clone();
        Ok(())
    }
}

/// The epoch whose committee weighs `anchor`: that of its finalized floor,
/// whose committee its bonds are.
pub fn anchor_epoch(anchor: &BlockMessage, epoch_length: i32) -> Result<i64, String> {
    let floor = anchor
        .body
        .state
        .floor
        .as_ref()
        .ok_or("the anchor commits no finalized floor")?;
    FloorCommittees::epoch_of(floor.floor_number, epoch_length).map_err(|e| e.to_string())
}

/// The proof a joiner checks with [`verify_anchor`] that `anchor`, this
/// node's last finalized block, is on its chain. `last_record` is the latest
/// handoff record PoS holds in the anchor's state at or below its floor
/// epoch, whose committee weighs the anchor, genesis's when there is none.
/// Each witness is the block of a member of that committee nearest the anchor
/// by parents, the anchor itself included. An honest validator signs only
/// blocks it found valid, its own included. One walk up the anchor's
/// descendants finds the witnesses, and stops once they hold a quorum.
/// `None` when the witnesses this node holds are no quorum.
pub fn anchor_proof(
    anchor: &BlockMessage,
    genesis: &BlockMessage,
    last_record: Option<&HandoffRecord>,
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    threshold: FtThreshold,
) -> Result<Option<AnchorProof>, CasperError> {
    let committee = last_record
        .map_or(&genesis.body.state.bonds, |record| &record.committee)
        .clone();
    let members: HashSet<&Bytes> = committee.iter().map(|bond| &bond.validator).collect();
    let witnessed = Witnessed {
        anchor,
        genesis,
        last_record,
        committee: &committee,
        block_store,
        threshold,
    };
    let mut nearest: BTreeMap<Bytes, BlockHash> = BTreeMap::new();
    let mut parent_of: BTreeMap<BlockHash, BlockHash> = BTreeMap::new();
    if members.contains(&anchor.sender) {
        nearest.insert(anchor.sender.clone(), anchor.block_hash.clone());
        if witnessed.may_hold(&nearest) {
            if let Some(proof) = witnessed.proof(&nearest, &parent_of)? {
                return Ok(Some(proof));
            }
        }
    }
    let mut queue = std::collections::VecDeque::from([anchor.block_hash.clone()]);
    while nearest.len() < members.len() {
        let Some(hash) = queue.pop_front() else {
            break;
        };
        for child in dag.children(&hash)?.into_iter().flatten() {
            if child == anchor.block_hash || parent_of.contains_key(&child) {
                continue;
            }
            let Some(meta) = dag.lookup(&child)? else {
                continue;
            };
            parent_of.insert(child.clone(), hash.clone());
            if members.contains(&meta.sender) && !nearest.contains_key(&meta.sender) {
                nearest.insert(meta.sender, child.clone());
                if witnessed.may_hold(&nearest) {
                    if let Some(proof) = witnessed.proof(&nearest, &parent_of)? {
                        return Ok(Some(proof));
                    }
                }
            }
            queue.push_back(child);
        }
    }
    Ok(None)
}

/// What an anchor proof is built from, apart from the witnesses found.
struct Witnessed<'a> {
    anchor: &'a BlockMessage,
    genesis: &'a BlockMessage,
    last_record: Option<&'a HandoffRecord>,
    committee: &'a [Bond],
    block_store: &'a KeyValueBlockStore,
    threshold: FtThreshold,
}

impl Witnessed<'_> {
    /// Whether the members `nearest` names could hold a quorum: their stake
    /// against the committee's, less the most stake a proof can leave out as
    /// unheard, every member genesis did not bond and none of them is.
    fn may_hold(&self, nearest: &BTreeMap<Bytes, BlockHash>) -> bool {
        let genesis_bonded = |validator: &Bytes| {
            self.genesis
                .body
                .state
                .bonds
                .iter()
                .any(|bond| bond.validator == *validator)
        };
        let mut found = BigInt::from(0);
        let mut total = BigInt::from(0);
        for member in self.committee {
            let stake = member.stake.to_bigint();
            if nearest.contains_key(&member.validator) {
                found += &stake;
                total += stake;
            } else if genesis_bonded(&member.validator) {
                total += stake;
            }
        }
        ft_decides_exact(
            found.clone(),
            found,
            total,
            self.threshold.num,
            self.threshold.den,
            true,
        )
    }

    /// The proof the witnesses `nearest` give, each with its chain of parents
    /// down to the anchor in `parent_of`; `None` while they hold no quorum.
    fn proof(
        &self,
        nearest: &BTreeMap<Bytes, BlockHash>,
        parent_of: &BTreeMap<BlockHash, BlockHash>,
    ) -> Result<Option<AnchorProof>, CasperError> {
        let (anchor, genesis, committee) = (self.anchor, self.genesis, self.committee);
        let (block_store, threshold, last_record) =
            (self.block_store, self.threshold, self.last_record);
        let mut paths = Vec::new();
        for member in committee {
            let Some(top) = nearest.get(&member.validator) else {
                continue;
            };
            let mut path = Vec::new();
            let mut cursor = top.clone();
            let complete = loop {
                let Some(block) = block_store.get(&cursor)? else {
                    break false;
                };
                path.push(block);
                match parent_of.get(&cursor) {
                    Some(parent) if *parent != anchor.block_hash => cursor = parent.clone(),
                    _ => break true,
                }
            };
            if complete {
                paths.push(path);
            }
        }
        let tops: Vec<BlockMessage> = paths.iter().map(|path| path[0].clone()).collect();
        let genesis_facts = Genesis::of(genesis);
        let Some(unheard) = quorum_proofs(&tops, committee, &genesis_facts, threshold) else {
            return Ok(None);
        };
        Ok(Some(AnchorProof {
            genesis: proto_util::block_commitment(genesis),
            genesis_bonds: genesis.body.state.bonds.clone(),
            witnesses: paths
                .iter()
                .map(|path| path.iter().map(proto_util::block_commitment).collect())
                .collect(),
            unheard,
            last_record_epoch: last_record.map_or(0, |record| record.epoch),
        }))
    }
}

/// The shortest chain of parents from `from` down to a block whose parents
/// include `to`, at `to_number`, `from` first; empty when `from` is `to`, and
/// `None` when `from` does not build on it.
pub fn parent_path(
    from: &BlockHash,
    to: &BlockHash,
    to_number: i64,
    block_store: &KeyValueBlockStore,
) -> Result<Option<Vec<BlockMessage>>, CasperError> {
    if from == to {
        return Ok(Some(Vec::new()));
    }
    let mut child_of: BTreeMap<BlockHash, BlockHash> = BTreeMap::new();
    let mut held: BTreeMap<BlockHash, BlockMessage> = BTreeMap::new();
    let mut queue = std::collections::VecDeque::from([from.clone()]);
    while let Some(hash) = queue.pop_front() {
        let Some(block) = block_store.get(&hash)? else {
            continue;
        };
        if block.body.state.block_number <= to_number {
            continue;
        }
        if block.header.parents_hash_list.contains(to) {
            let mut path = vec![block];
            let mut below = hash;
            while let Some(child) = child_of.get(&below) {
                path.push(held[child].clone());
                below = child.clone();
            }
            path.reverse();
            return Ok(Some(path));
        }
        for parent in &block.header.parents_hash_list {
            if !child_of.contains_key(parent) && *parent != *from {
                child_of.insert(parent.clone(), hash.clone());
                queue.push_back(parent.clone());
            }
        }
        held.insert(hash, block);
    }
    Ok(None)
}

/// Whether `proof` shows that `anchor` is on `chain`'s genesis's chain: the
/// handoff record the proof names is at or below the anchor's floor epoch;
/// the anchor's bonds are in the committee `chain` has derived; and a quorum
/// of it signed the anchor or blocks building on it.
///
/// The bonds are checked against the derived committee, never used for the
/// weighing: they are the anchor's own claim, and a forged anchor could name
/// only the validators its forger controls. A peer that names an earlier
/// epoch, or holds records back, leaves an older committee, which either does
/// not hold the anchor's bonds or soundly proves it.
pub fn verify_anchor(
    anchor: &BlockMessage,
    proof: &AnchorProof,
    chain: &CommitteeChain,
    epoch_length: i32,
    threshold: FtThreshold,
) -> Result<(), String> {
    if proof.last_record_epoch > anchor_epoch(anchor, epoch_length)? {
        return Err("it names a handoff record after the anchor's floor epoch".to_string());
    }
    let genesis = &chain.genesis;
    let anchor_committee = &chain.committee;
    let derived: BTreeMap<&[u8], &Bond> = anchor_committee
        .iter()
        .map(|bond| (bond.validator.as_ref(), bond))
        .collect();
    if anchor.body.state.bonds.iter().any(|bond| {
        derived
            .get(bond.validator.as_ref())
            .is_none_or(|member| member.stake != bond.stake)
    }) {
        return Err(
            "its bonds are not in the committee its records derive; a handoff may not be \
             recorded yet"
                .to_string(),
        );
    }

    let mut signed = Vec::with_capacity(proof.witnesses.len());
    for path in &proof.witnesses {
        let (top, below) = path.split_first().ok_or("a witness path is empty")?;
        let mut last = top;
        for commitment in below {
            if !last
                .header
                .parents_hash_list
                .contains(&proto_util::commitment_hash(commitment))
            {
                return Err("a witness path does not follow parents".to_string());
            }
            last = commitment;
        }
        let reaches_anchor = proto_util::commitment_hash(last) == anchor.block_hash
            || last.header.parents_hash_list.contains(&anchor.block_hash);
        if !reaches_anchor {
            return Err("a witness path does not reach the anchor".to_string());
        }
        signed.push(top.clone());
    }
    heard_quorum(
        &signed,
        &proof.unheard,
        anchor_committee,
        genesis,
        threshold,
    )
    .map_err(|reason| format!("its witnesses: {reason}"))
}

/// Why `block`'s committee handoff or handoff record is invalid, if it is: a
/// block carries at most one handoff, of a committee its finalized floor
/// knows, and at most one handoff record, of the oldest handoff its floor
/// has not recorded. Recovery commitments are judged in `recovery`.
pub async fn handoff_fault(
    block: &BlockMessage,
    record: Option<&HandoffRecord>,
    floor: &FloorContext,
    genesis_hash: &BlockHash,
    block_store: &KeyValueBlockStore,
    chain: &ChainParameters,
    runtime_manager: &RuntimeManager,
) -> Result<Option<&'static str>, CasperError> {
    let handoffs: Vec<&Statement> = block
        .body
        .statements
        .iter()
        .filter(|statement| matches!(statement, Statement::CommitteeHandoff { .. }))
        .collect();
    if handoffs.len() > 1 {
        return Ok(Some("it carries two committee handoffs"));
    }
    let committees = FloorCommittees::read(floor, chain.epoch_length, runtime_manager).await?;
    if handoffs.into_iter().any(|statement| match statement {
        Statement::CommitteeHandoff { epoch, .. } => {
            committees.handoff(*epoch).as_ref() != Some(statement)
        }
        Statement::RecoveryCommitment { .. }
        | Statement::Recovery { .. }
        | Statement::Vote { .. } => false,
    }) {
        return Ok(Some(
            "its committee handoff is not one its finalized floor calls for",
        ));
    }
    if let Some(record) = record {
        let genesis = held_genesis(block_store, genesis_hash)?;
        let threshold = FtThreshold::from_ppm(chain.fault_tolerance_threshold_ppm);
        let root = Bytes::copy_from_slice(&proto_util::bonds_root(&record.committee));
        let proven = committees.unrecorded().next() == Some(record.epoch)
            && committees.handoff(record.epoch)
                == Some(Statement::CommitteeHandoff {
                    epoch: record.epoch,
                    committee_root: root,
                })
            && committees.committee(record.epoch - 1).is_some_and(|prior| {
                verify_record(record, prior, &Genesis::of(&genesis), threshold).is_ok()
            });
        if !proven {
            return Ok(Some(
                "its handoff record is not a proven record of the oldest handoff its finalized \
                 floor has not recorded",
            ));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::block_hash::BlockHash;
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::{Justification, Unheard};

    use super::*;
    use crate::rust::validator_identity::ValidatorIdentity;

    fn identity() -> ValidatorIdentity {
        let (secret, _) = Secp256k1.new_key_pair();
        ValidatorIdentity::new(&secret)
    }

    fn bond(identity: &ValidatorIdentity, stake: u64) -> Bond {
        Bond {
            validator: identity.public_key.bytes.clone().into(),
            stake: stake.into(),
        }
    }

    fn handoff(epoch: i64, committee: &[Bond]) -> Statement {
        Statement::CommitteeHandoff {
            epoch,
            committee_root: Bytes::copy_from_slice(&proto_util::bonds_root(committee)),
        }
    }

    fn handoff_block(
        signer: &ValidatorIdentity,
        statement: Statement,
        justifications: Vec<Justification>,
    ) -> BlockMessage {
        let mut block = get_random_block_default();
        block.body.statements = vec![statement];
        block.justifications = justifications;
        signer.sign_block(&block)
    }

    fn genesis_bonding(bonds: Vec<Bond>) -> Genesis {
        Genesis {
            hash: get_random_block_default().block_hash,
            bonds,
        }
    }

    fn justification(of: &ValidatorIdentity, latest: &BlockHash) -> Justification {
        Justification {
            validator: of.public_key.bytes.clone().into(),
            latest_block_hash: latest.clone(),
        }
    }

    #[test]
    fn a_record_holds_only_when_distinct_members_of_the_committee_before_hold_a_quorum() {
        let members = [identity(), identity(), identity()];
        let prior: Vec<Bond> = members.iter().map(|member| bond(member, 1)).collect();
        let genesis = genesis_bonding(prior.clone());
        let committee = vec![bond(&identity(), 5)];
        let threshold = FtThreshold::from_ppm(100_000);
        let record = |blocks: Vec<BlockMessage>| shown_record(4, &committee, &blocks, Vec::new());
        let by =
            |signer: &ValidatorIdentity| handoff_block(signer, handoff(4, &committee), Vec::new());
        let committing = |signer: &ValidatorIdentity| {
            let mut block = handoff_block(signer, handoff(4, &committee), Vec::new());
            block.body.statements.push(Statement::RecoveryCommitment {
                target: Bytes::from_static(&[3; 65]),
                recovery_id: Bytes::from_static(&[7; 32]),
                latest_hash: Bytes::from_static(&[8; 32]),
                latest_seq: 2,
                since_epoch: 4,
            });
            signer.sign_block(&block)
        };

        let verify =
            |blocks: Vec<BlockMessage>| verify_record(&record(blocks), &prior, &genesis, threshold);

        assert_eq!(verify(vec![by(&members[0]), by(&members[1])]), Ok(()));
        assert_eq!(
            verify(vec![committing(&members[0]), committing(&members[1])]),
            Ok(()),
            "a handoff counts whatever else its block carries"
        );
        assert!(verify(vec![by(&members[0])]).is_err());
        assert!(verify(vec![by(&members[0]), by(&members[0])]).is_err());
        assert!(verify(vec![by(&members[0]), by(&identity())]).is_err());
        let other_committee = vec![bond(&identity(), 5)];
        assert!(verify(vec![
            by(&members[0]),
            handoff_block(&members[1], handoff(4, &other_committee), Vec::new())
        ])
        .is_err());
        let mut unproven = record(vec![by(&members[0]), by(&members[1])]);
        unproven.handoff_proofs.pop();
        assert!(
            verify_record(&unproven, &prior, &genesis, threshold).is_err(),
            "every commitment needs its proof"
        );
    }

    /// The record of `epoch`'s `committee` from `blocks`, each with the proof
    /// of that handoff among its statements, or of its first statement where
    /// it does not carry it.
    fn shown_record(
        epoch: i64,
        committee: &[Bond],
        blocks: &[BlockMessage],
        unheard: Vec<Unheard>,
    ) -> HandoffRecord {
        HandoffRecord {
            epoch,
            committee: committee.to_vec(),
            commitments: blocks.iter().map(proto_util::block_commitment).collect(),
            unheard,
            handoff_proofs: blocks
                .iter()
                .map(|block| {
                    proto_util::statement_proof(&block.body.statements, &handoff(epoch, committee))
                        .or_else(|| {
                            proto_util::statement_proof(
                                &block.body.statements,
                                &block.body.statements[0],
                            )
                        })
                        .expect("a handoff block carries a statement")
                })
                .collect(),
        }
    }

    /// Genesis bonded `a`, `b` and `c`; `newcomer` bonded later with more
    /// stake than all three. `a` and `b` sign. Finality counts the newcomer
    /// only once heard from, and so does the record.
    #[test]
    fn a_record_weighs_only_the_newcomers_its_signers_heard_from() {
        let (a, b, c, newcomer) = (identity(), identity(), identity(), identity());
        let genesis = genesis_bonding(vec![bond(&a, 1), bond(&b, 1), bond(&c, 1)]);
        let prior = vec![bond(&a, 1), bond(&b, 1), bond(&c, 1), bond(&newcomer, 10)];
        let committee = vec![bond(&identity(), 5)];
        let threshold = FtThreshold::from_ppm(100_000);
        let seen: BlockHash = vec![7; 32].into();
        let view = |heard_newcomer: bool| {
            let mut justifications = vec![justification(&a, &seen), justification(&b, &seen)];
            if heard_newcomer {
                justifications.push(justification(&newcomer, &seen));
            }
            justifications
        };
        let left_out = |who: &ValidatorIdentity, blocks: &[&BlockMessage]| Unheard {
            validator: who.public_key.bytes.clone().into(),
            proofs: blocks
                .iter()
                .map(|block| {
                    proto_util::unheard_proof(block, &who.public_key.bytes, &genesis.hash)
                        .expect("the signer had not heard from it")
                })
                .collect(),
        };
        let record = |blocks: &[&BlockMessage], unheard| {
            let blocks: Vec<BlockMessage> = blocks.iter().map(|b| (*b).clone()).collect();
            shown_record(4, &committee, &blocks, unheard)
        };
        let by_a = handoff_block(&a, handoff(4, &committee), view(false));
        let by_b = handoff_block(&b, handoff(4, &committee), view(false));
        let signers = [&by_a, &by_b];

        assert!(
            verify_record(&record(&signers, Vec::new()), &prior, &genesis, threshold).is_err(),
            "counting the silent newcomer, two of thirteen is no quorum"
        );
        assert_eq!(
            verify_record(
                &record(&signers, vec![left_out(&newcomer, &signers)]),
                &prior,
                &genesis,
                threshold
            ),
            Ok(()),
            "left out with proof, two of three is a quorum"
        );
        assert!(
            verify_record(
                &record(&signers, vec![
                    left_out(&newcomer, &signers),
                    left_out(&c, &signers)
                ]),
                &prior,
                &genesis,
                threshold
            )
            .is_err(),
            "a validator genesis bonded always counts"
        );

        let heard_by_b = handoff_block(&b, handoff(4, &committee), view(true));
        assert_eq!(
            proto_util::unheard_proof(&heard_by_b, &newcomer.public_key.bytes, &genesis.hash),
            None
        );
        let borrowed = left_out(&newcomer, &[&by_a, &by_a]);
        assert!(
            verify_record(
                &record(&[&by_a, &heard_by_b], vec![borrowed]),
                &prior,
                &genesis,
                threshold
            )
            .is_err(),
            "one signer that heard from the newcomer keeps it in"
        );
    }

    #[test]
    fn an_anchor_proof_holds_only_with_this_nodes_genesis_and_its_bonds() {
        use models::rust::casper::protocol::casper_message::FinalizedFloor;

        let mut genesis = get_random_block_default();
        genesis.header.parents_hash_list = Vec::new();
        genesis.body.state.bonds = vec![bond(&identity(), 1), bond(&identity(), 2)];
        genesis.sig = Bytes::new();
        genesis.block_hash = proto_util::hash_block(&genesis);
        let mut anchor = get_random_block_default();
        anchor.body.state.bonds = genesis.body.state.bonds.clone();
        anchor.body.state.floor = Some(FinalizedFloor {
            floor_hash: genesis.block_hash.clone(),
            floor_number: 0,
            frontier_hash: genesis.block_hash.clone(),
            frontier_number: 0,
        });
        let proof = AnchorProof {
            genesis: proto_util::block_commitment(&genesis),
            genesis_bonds: genesis.body.state.bonds.clone(),
            witnesses: Vec::new(),
            unheard: Vec::new(),
            last_record_epoch: 0,
        };
        let check = |proof: &AnchorProof, genesis_hash: &BlockHash| {
            CommitteeChain::from_genesis(proof, genesis_hash).and_then(|chain| {
                verify_anchor(&anchor, proof, &chain, 4, FtThreshold::from_ppm(100_000))
            })
        };

        assert_eq!(
            check(&proof, &get_random_block_default().block_hash),
            Err("its genesis commitment is not of this node's genesis".to_string())
        );
        let mut other_bonds = proof.clone();
        other_bonds.genesis_bonds = vec![bond(&identity(), 1)];
        assert_eq!(
            check(&other_bonds, &genesis.block_hash),
            Err("its genesis bonds are not the ones genesis commits".to_string())
        );
        assert!(
            check(&proof, &genesis.block_hash)
                .is_err_and(|reason| reason.starts_with("its witnesses")),
            "past genesis, the witnesses decide"
        );
    }

    #[test]
    fn a_page_holds_the_recorded_epochs_in_range_oldest_first_and_at_most_a_page() {
        let recorded: BTreeSet<i64> = (1..=200).map(|epoch| epoch * 2).collect();

        assert_eq!(records_page(&recorded, 0, 7), vec![2, 4, 6]);
        assert_eq!(records_page(&recorded, 4, 8), vec![6, 8]);
        assert_eq!(records_page(&recorded, 400, 500), Vec::<i64>::new());
        assert_eq!(records_page(&recorded, 8, 8), Vec::<i64>::new());
        let page = records_page(&recorded, 0, 400);
        assert_eq!(page.len(), RECORDS_PAGE);
        assert_eq!(page.first(), Some(&2));
        assert_eq!(
            records_page(&recorded, *page.last().expect("a full page"), 400).first(),
            Some(&(2 * RECORDS_PAGE as i64 + 2)),
            "the next page starts after the last one"
        );
    }

    /// `b`, serving from epoch 2, is the latest recorded handoff's committee;
    /// `c` from epoch 6 and `d` from epoch 9 wait for their records.
    #[test]
    fn a_floor_knows_each_committee_by_epoch_and_the_handoffs_left_to_record() {
        let [b, c, d] = [(); 3].map(|_| vec![bond(&identity(), 1)]);
        let floor = FloorCommittees {
            epoch: 8,
            by_epoch: BTreeMap::from([(2, b.clone()), (6, c.clone()), (9, d.clone())]),
        };

        assert_eq!(floor.committee(5), Some(b.as_slice()));
        assert_eq!(floor.committee(8), Some(c.as_slice()));
        assert_eq!(floor.committee(9), Some(d.as_slice()));
        assert_eq!(floor.unrecorded().collect::<Vec<_>>(), vec![6, 9]);
        assert_eq!(
            floor.handoff(2),
            None,
            "a recorded handoff is not made again"
        );
        assert_eq!(floor.handoff(7), None, "epoch 7 kept its committee");
        assert_eq!(floor.handoff(9), Some(handoff(9, &d)));
    }
}
