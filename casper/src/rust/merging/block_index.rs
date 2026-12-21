// See casper/src/main/scala/coop/rchain/casper/merging/BlockIndex.scala

use std::collections::{HashMap, HashSet};

use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    Event, ProcessedDeploy, ProcessedSystemDeploy, SystemDeployData,
};
use rholang::rust::interpreter::rho_runtime::RhoHistoryRepository;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex;
use rspace_plus_plus::rspace::merger::merging_logic;
use rspace_plus_plus::rspace::merger::merging_logic::NumberChannelsDiff;
use rspace_plus_plus::rspace::trace::event::Produce;

use crate::rust::errors::CasperError;
use crate::rust::merging::deploy_chain_index::DeployChainIndex;
use crate::rust::merging::deploy_index::DeployIndex;
use crate::rust::metrics_constants::{
    BLOCK_INDEX_CREATED_CELL_LINK_METRIC, MERGING_METRICS_SOURCE,
};
use crate::rust::util::event_converter;
use crate::rust::util::rholang::system_deploy_util::validate_failed_deploy_log;

#[derive(Clone)]
pub struct BlockIndex {
    pub block_hash: BlockHash,
    pub deploy_chains: Vec<DeployChainIndex>,
}

/// Issue #1304: `get_history_reader` is fallible when the retention sweep
/// has already deleted the pre-state. Returning the error here (instead of
/// `unwrap`) lets validation classify it as `AwaitingState` through
/// `BlockError::from_validation_error`, so the ingest tracker defers the
/// block instead of counting a panicked attempt for up to an hour.
pub fn create_event_log_index(
    events: &[Event],
    history_repository: RhoHistoryRepository,
    pre_state_hash: &Blake2b256Hash,
    mergeable_chs: NumberChannelsDiff,
) -> Result<EventLogIndex, CasperError> {
    let pre_state_reader = history_repository
        .get_history_reader(pre_state_hash)
        .map_err(CasperError::HistoryError)?;

    let produce_exists_in_pre_state = |p: &Produce| {
        pre_state_reader
            .get_data(&p.channel_hash)
            .is_ok_and(|data| data.iter().any(|d| d.source == *p))
    };

    let produce_touches_pre_state_join = |p: &Produce| {
        pre_state_reader
            .get_joins(&p.channel_hash)
            .is_ok_and(|joins| joins.iter().any(|j| j.len() > 1))
    };

    Ok(EventLogIndex::new(
        events
            .iter()
            .map(event_converter::to_rspace_event)
            .collect(),
        produce_exists_in_pre_state,
        produce_touches_pre_state_join,
        mergeable_chs,
    ))
}

/// `merging_logic::depends`, plus a link through a number cell the block's
/// pre-state lacks: the deploy that creates such a cell and a deploy that reads
/// the value it left belong to one chain. `depends` ignores number-cell values
/// so that writers of an existing cell stay independent, but a reader of a
/// fresh cell has no value without its creator.
fn depends_within_block(
    target: &EventLogIndex,
    source: &EventLogIndex,
    cells_created_in_block: &HashSet<Blake2b256Hash>,
) -> bool {
    if merging_logic::depends(target, source) {
        return true;
    }
    let linked = merging_logic::produces_created_and_not_destroyed(source)
        .0
        .iter()
        .filter(|produce| cells_created_in_block.contains(&produce.channel_hash))
        .any(|produce| {
            target.produces_consumed.0.contains(produce)
                || target.produces_peeked.0.contains(produce)
        });
    if linked {
        metrics::counter!(BLOCK_INDEX_CREATED_CELL_LINK_METRIC, "source" => MERGING_METRICS_SOURCE)
            .increment(1);
    }
    linked
}

pub fn new(
    block_hash: &BlockHash,
    block_number: i64,
    usr_processed_deploys: &Vec<ProcessedDeploy>,
    sys_processed_deploys: &Vec<ProcessedSystemDeploy>,
    pre_state_hash: &Blake2b256Hash,
    post_state_hash: &Blake2b256Hash,
    history_repository: &RhoHistoryRepository,
    mergeable_chs: &Vec<NumberChannelsDiff>,
) -> Result<BlockIndex, CasperError> {
    // Connect mergeable channels data with processed deploys by index
    let usr_count = usr_processed_deploys.len();
    let sys_count = sys_processed_deploys.len();
    let deploy_count = usr_count + sys_count;
    let mrg_count = mergeable_chs.len();
    if mrg_count != deploy_count {
        let msg = format!(
            "Mergeable channel count mismatch for block {}: mergeable_maps={}, deploys={}",
            hex::encode(&block_hash[..std::cmp::min(10, block_hash.len())]),
            mrg_count,
            deploy_count
        );
        tracing::error!(
            block_hash = %hex::encode(&block_hash[..std::cmp::min(10, block_hash.len())]),
            mergeable_maps = mrg_count,
            deploys = deploy_count,
            "mergeable channel count does not match deploy count"
        );
        return Err(CasperError::RuntimeError(msg));
    }
    let aligned_mergeable_chs = mergeable_chs.clone();

    // Connect deploy with corresponding mergeable channels map
    let (usr_mergeable_chs, sys_mergeable_chs) = aligned_mergeable_chs.split_at(usr_count);
    let usr_deploys_with_mergeable: Vec<_> = usr_processed_deploys
        .iter()
        .zip(usr_mergeable_chs.iter())
        .collect();
    let sys_deploys_with_mergeable: Vec<_> = sys_processed_deploys
        .iter()
        .zip(sys_mergeable_chs.iter())
        .collect();

    let mut usr_deploy_indices = Vec::new();
    let mut failed_deploys = HashSet::new();
    for (deploy, merge_chs) in usr_deploys_with_mergeable {
        validate_failed_deploy_log(deploy)?;
        if deploy.is_failed {
            failed_deploys.insert(&deploy.deploy.sig);
        }
        // A failed deploy rolls back its user events but keeps cost accounting effects.
        let persisted;
        let events = if deploy.is_failed && !deploy.user_log.is_empty() {
            persisted = deploy.deploy_log[..deploy.user_log.start]
                .iter()
                .chain(&deploy.deploy_log[deploy.user_log.end..])
                .cloned()
                .collect::<Vec<_>>();
            &persisted
        } else {
            &deploy.deploy_log
        };
        let event_log_index = create_event_log_index(
            events,
            history_repository.clone(),
            pre_state_hash,
            merge_chs.clone(),
        )?;
        usr_deploy_indices.push(DeployIndex {
            deploy_id: deploy.deploy.sig.clone(),
            cost: deploy.cost.cost,
            event_log_index,
        });
    }

    // Create system deploy indices - collect successful system deploys
    let mut sys_deploy_indices = Vec::new();
    for (sys_deploy, merge_chs) in sys_deploys_with_mergeable {
        match sys_deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy,
                event_list,
            } => {
                let (sig, cost) = match system_deploy {
                    SystemDeployData::Slash { .. } => {
                        let mut sig_bytes = block_hash.to_vec();
                        sig_bytes.extend_from_slice(DeployIndex::SYS_SLASH_DEPLOY_ID);
                        (sig_bytes.into(), DeployIndex::SYS_SLASH_DEPLOY_COST)
                    }
                    SystemDeployData::CloseBlockSystemDeployData => {
                        let mut sig_bytes = block_hash.to_vec();
                        sig_bytes.extend_from_slice(DeployIndex::SYS_CLOSE_BLOCK_DEPLOY_ID);
                        (sig_bytes.into(), DeployIndex::SYS_CLOSE_BLOCK_DEPLOY_COST)
                    }
                    SystemDeployData::Empty => {
                        let mut sig_bytes = block_hash.to_vec();
                        sig_bytes.extend_from_slice(DeployIndex::SYS_EMPTY_DEPLOY_ID);
                        (sig_bytes.into(), DeployIndex::SYS_EMPTY_DEPLOY_COST)
                    }
                };

                let event_log_index = create_event_log_index(
                    event_list,
                    history_repository.clone(),
                    pre_state_hash,
                    merge_chs.clone(),
                )?;

                let deploy_index = DeployIndex {
                    deploy_id: sig,
                    cost,
                    event_log_index,
                };

                sys_deploy_indices.push(deploy_index);
            }
            ProcessedSystemDeploy::Failed { .. } => {
                // Skip failed system deploys
            }
        }
    }

    // Combine all deploy indices
    let mut all_deploy_indices = usr_deploy_indices;
    all_deploy_indices.extend(sys_deploy_indices);

    let pre_state_reader = history_repository
        .get_history_reader(pre_state_hash)
        .map_err(CasperError::HistoryError)?;
    let mut pre_state_holds: HashMap<Blake2b256Hash, bool> = HashMap::new();
    for cell in all_deploy_indices
        .iter()
        .flat_map(|d| d.event_log_index.number_channels_data.keys())
    {
        if !pre_state_holds.contains_key(cell) {
            let held = !pre_state_reader
                .get_data(cell)
                .map_err(CasperError::HistoryError)?
                .is_empty();
            pre_state_holds.insert(cell.clone(), held);
        }
    }
    let cells_created_in_block: HashSet<Blake2b256Hash> = pre_state_holds
        .into_iter()
        .filter(|(_, held)| !held)
        .map(|(cell, _)| cell)
        .collect();

    // Here deploys from a single block are examined. Atm deploys in block are executed sequentially,
    // so all conflicts are resolved according to order of sequential execution.
    // Therefore there won't be any conflicts between event logs. But there can be dependencies.
    let deploy_chains = merging_logic::compute_related_sets(
        &all_deploy_indices.into_iter().collect(),
        |l: &DeployIndex, r: &DeployIndex| {
            depends_within_block(
                &l.event_log_index,
                &r.event_log_index,
                &cells_created_in_block,
            )
        },
    );

    // Validity windows per user deploy sig, for the merge-time window rule.
    // System deploys carry no window and are absent by construction.
    let deploy_windows: std::collections::HashMap<prost::bytes::Bytes, i64> = usr_processed_deploys
        .iter()
        .map(|d| (d.deploy.sig.clone(), d.deploy.data.valid_after_block_number))
        .collect();

    // Convert deploy chains to DeployChainIndex
    let mut deploy_chain_indices = Vec::new();
    for deploy_chain in deploy_chains.0.iter() {
        let mut chain_index = DeployChainIndex::new(
            deploy_chain,
            pre_state_hash,
            post_state_hash,
            history_repository.clone(),
            block_hash.clone(),
            block_number,
            deploy_windows.clone(),
        )
        .map_err(|e| CasperError::HistoryError(e))?;
        chain_index.failed_deploys = deploy_chain
            .0
            .iter()
            .filter(|deploy| failed_deploys.contains(&deploy.deploy_id))
            .map(|deploy| deploy.deploy_id.clone())
            .collect();
        deploy_chain_indices.push(chain_index);
    }

    Ok(BlockIndex {
        block_hash: block_hash.clone(),
        deploy_chains: deploy_chain_indices,
    })
}
