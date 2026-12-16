//! The votes each finalized floor's state records, kept per node so a floor
//! is read from state once, and a later floor only where a vote may have
//! landed since.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, ClaimId, Statement};
use models::rust::validator::Validator;

use super::claims::ClaimRecord;
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

/// The vote a state records on each claim, by each voter that has voted, as
/// (sequence number of the block that cast it, yea). A record keeps the vote
/// of the latest block that cast one.
pub type Recorded = HashMap<ClaimId, HashMap<Validator, (i64, bool)>>;

/// How many floors' records are kept.
const FLOORS_KEPT: usize = 64;

#[derive(Default)]
struct State {
    /// The sequence numbers of the blocks this node admitted that vote on a
    /// claim, by claim and voter.
    cast: HashMap<ClaimId, HashMap<Validator, BTreeSet<i64>>>,
    /// Recent floors' records, by floor number.
    floors: BTreeMap<i64, (BlockHash, Arc<Recorded>)>,
}

#[derive(Default)]
pub struct VoteTally {
    state: parking_lot::Mutex<State>,
}

impl VoteTally {
    pub fn new() -> Self { Self::default() }

    /// Notes the votes `block` carries.
    pub fn observe(&self, block: &BlockMessage) {
        self.note(
            &block.sender,
            i64::from(block.seq_num),
            &block.body.statements,
        );
    }

    /// Notes the votes of every block `dag` holds numbered `from` or above,
    /// as a node restarted or restored holds them.
    pub fn rebuild(&self, dag: &KeyValueDagRepresentation, from: i64) -> Result<(), CasperError> {
        for (hash, statements) in dag.statements.votes_from(from)? {
            let block = dag.lookup_unsafe(&hash)?;
            self.note(&block.sender, i64::from(block.sequence_number), &statements);
        }
        Ok(())
    }

    fn note(&self, sender: &Validator, sequence: i64, statements: &[Statement]) {
        let mut state = self.state.lock();
        for statement in statements {
            if let Statement::Vote { claim, .. } = statement {
                state
                    .cast
                    .entry(claim.clone())
                    .or_default()
                    .entry(sender.clone())
                    .or_default()
                    .insert(sequence);
            }
        }
    }

    /// The votes the state of the finalized block `floor`, numbered
    /// `floor_number` with post-state `floor_state`, records on each claim of
    /// `open`, the claims open there.
    ///
    /// A floor's records are those of the highest floor below it it was
    /// derived from, read again only where a block this node holds cast a
    /// vote later than the one they show: finalized blocks are each other's
    /// ancestors, and a record only ever takes a later vote, so nothing else
    /// on those channels can have changed. A claim the earlier floor did not
    /// have open is read for its whole electorate.
    pub async fn at(
        &self,
        runtime_manager: &RuntimeManager,
        floor: &BlockHash,
        floor_number: i64,
        floor_state: &StateHash,
        open: &[ClaimRecord],
    ) -> Result<Arc<Recorded>, CasperError> {
        let (mut recorded, keys) = {
            let state = self.state.lock();
            if let Some((hash, cached)) = state.floors.get(&floor_number) {
                if hash == floor {
                    return Ok(cached.clone());
                }
            }
            let base = state
                .floors
                .range(..floor_number)
                .next_back()
                .map(|(_, (_, recorded))| recorded.clone());
            let mut recorded = Recorded::new();
            let mut keys = Vec::new();
            for record in open {
                match base.as_ref().and_then(|base| base.get(&record.claim)) {
                    Some(prior) => {
                        recorded.insert(record.claim.clone(), prior.clone());
                        let cast = state.cast.get(&record.claim);
                        for (voter, sequences) in cast.into_iter().flatten() {
                            let landed = prior.get(voter).map(|(sequence, _)| *sequence);
                            let pending = sequences
                                .last()
                                .is_some_and(|latest| landed.is_none_or(|landed| landed < *latest));
                            if pending {
                                keys.push((record.claim.clone(), voter.clone()));
                            }
                        }
                    }
                    None => {
                        recorded.insert(record.claim.clone(), HashMap::new());
                        keys.extend(
                            record
                                .electorate
                                .iter()
                                .map(|bond| (record.claim.clone(), bond.validator.clone())),
                        );
                    }
                }
            }
            (recorded, keys)
        };

        let read = runtime_manager.recorded_votes(floor_state, &keys).await?;
        for ((claim, voter), vote) in keys.into_iter().zip(read) {
            let votes = recorded
                .get_mut(&claim)
                .expect("every key names a claim open at the floor");
            match vote {
                Some(vote) => votes.insert(voter, vote),
                None => votes.remove(&voter),
            };
        }
        let recorded = Arc::new(recorded);

        let mut state = self.state.lock();
        state
            .floors
            .insert(floor_number, (floor.clone(), recorded.clone()));
        while state.floors.len() > FLOORS_KEPT {
            state.floors.pop_first();
        }
        let State { cast, floors } = &mut *state;
        cast.retain(|claim, _| {
            floors
                .values()
                .any(|(_, recorded)| recorded.contains_key(claim))
        });
        Ok(recorded)
    }
}
