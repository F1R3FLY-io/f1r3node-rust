//! Rebuilding a node's bucket view from the blocks it holds.
//!
//! The view lives in memory, so a node that restarts, or that joined from a
//! snapshot, holds blocks it never observed. Each is replayed through the
//! same observation an accepted block gets, oldest first, after the view has
//! learned what the node's finalized block records.

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use models::rust::block::state_hash::StateHash;

use super::bucket_view::{BucketView, Observation};
use super::reward::fresh_in;
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

/// Begins `view` at `finalized_state`, the post-state of the DAG's last
/// finalized block, crediting from the retention window below that block,
/// then observes the blocks held from there upwards.
pub async fn rebuild(
    view: &BucketView,
    dag: &KeyValueDagRepresentation,
    finalized_state: &StateHash,
    runtime_manager: &RuntimeManager,
) -> Result<(), CasperError> {
    let floor = runtime_manager.floor_state(finalized_state).await?;
    let floor_number = dag.block_number_unsafe(&dag.last_finalized_block())?;
    let from = floor_number
        .saturating_sub(view.params().retention_window_blocks)
        .max(0);
    view.begin(&floor, floor_number, from);
    observe_held(view, dag, from)
}

/// Observes every block the DAG holds from height `from` upwards that block
/// admission observed: each judged valid, which leaves out equivocations and
/// settled history. By height and then by hash. Observations are read from
/// the DAG's records, so blocks whose bodies have been collected are observed
/// too.
///
/// A block with a parent, or a previous block of its sender, that this node
/// does not hold is passed over: its reward cannot be recomputed.
fn observe_held(
    view: &BucketView,
    dag: &KeyValueDagRepresentation,
    from: i64,
) -> Result<(), CasperError> {
    for mut height in dag.topo_sort(from, None)? {
        height.sort();
        for hash in height {
            let metadata = dag.lookup_unsafe(&hash)?;
            if metadata.is_invalid() || metadata.settled_history || metadata.parents.is_empty() {
                continue;
            }
            let mut parents = Vec::with_capacity(metadata.parents.len());
            for parent in &metadata.parents {
                match dag.lookup(parent)? {
                    Some(parent) => parents.push(parent),
                    None => break,
                }
            }
            if parents.len() != metadata.parents.len() {
                continue;
            }
            let fresh = match fresh_in(
                dag,
                &metadata.sender,
                &metadata.justifications,
                metadata.block_number,
                view.params().reward.previous_reach,
            ) {
                Ok(fresh) => fresh,
                Err(CasperError::BlockNotHeld(..)) => continue,
                Err(error) => return Err(error),
            };
            view.observe(&Observation::of(&metadata, &parents, fresh));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use block_storage::rust::dag::block_dag_key_value_storage::{
        BlockDagKeyValueStorage, InsertMode,
    };
    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::{BlockMessage, Bond};
    use models::rust::validator::Validator;
    use prost::bytes::Bytes;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    use super::*;
    use crate::rust::economics::bucket_view::LeakyBucketParams;

    fn validator(byte: u8) -> Validator { Bytes::from(vec![byte; models::rust::validator::LENGTH]) }

    fn block(number: i64, sender: u8, parents: Vec<Bytes>, bonds: &[(u8, u64)]) -> BlockMessage {
        get_random_block(
            Some(number),
            Some(number as i32),
            None,
            None,
            Some(validator(sender)),
            None,
            Some(number),
            Some(parents),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(
                bonds
                    .iter()
                    .map(|(byte, stake)| Bond {
                        validator: validator(*byte),
                        stake: (*stake).into(),
                    })
                    .collect(),
            ),
            Some("test".to_string()),
            None,
        )
    }

    /// A block admitted unjudged as settled history never had its bonds
    /// checked against its floor, and block admission never observes it, so a
    /// rebuilt view does not observe it either.
    #[tokio::test]
    async fn a_rebuilt_view_passes_over_settled_history() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("dag storage");
        let genesis = block(0, 0, Vec::new(), &[(1, 100), (2, 100)]);
        let judged = block(1, 1, vec![genesis.block_hash.clone()], &[
            (1, 100),
            (2, 100),
        ]);
        let settled = block(1, 3, vec![genesis.block_hash.clone()], &[(3, 1_000_000)]);
        storage
            .insert(&genesis, InsertMode::Approved)
            .expect("insert");
        storage.insert(&judged, InsertMode::Normal).expect("insert");
        storage
            .insert(&settled, InsertMode::SettledHistory)
            .expect("insert");

        let view = BucketView::new(LeakyBucketParams::shipped());
        observe_held(&view, &storage.get_representation().expect("dag"), 0).expect("rebuild");

        let tracked: Vec<Validator> = view
            .snapshot()
            .buckets
            .into_iter()
            .map(|bucket| bucket.validator)
            .collect();
        assert_eq!(tracked, vec![validator(1), validator(2)]);
    }
}
