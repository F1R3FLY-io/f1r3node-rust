#![allow(clippy::mutable_key_type)]
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
use block_storage::rust::dag::deploy_lifecycle_types::DeployLifecycleTables;
// Added by the dev merge of 2026-11-18 (DR-138): offered blocks compute from
// pending envelopes.
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the
// pending-candidate import of the retired offered batch play. Restore:
// git show 14b867d52:casper/tests/merging/rejected_sibling_chain_spec.rs | sed -n '10,10p'
use casper::rust::errors::CasperError;
use casper::rust::merging::deploy_chain_index::DeployChainIndex;
use casper::rust::merging::{block_index, dag_merger};
// Changed by the dev merge of 2026-11-18 (DR-138): offered deploys (DR-134).
// use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
// use crypto::rust::signatures::signed::Signed;
use models::rhoapi::expr::ExprInstance;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
// use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::utils::new_gstring_par;
use parking_lot::RwLock as PlRwLock;
use prost::bytes::Bytes;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

// Changed by the dev merge of 2026-11-18 (DR-138): each test runs on an offered
// genesis that funds one searched signer for each deploy role.
// use crate::util::rholang::resources::with_runtime_manager;
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the signer
// helpers moved to util/genesis_builder.rs when helper/cursor_signers.rs retired. It was:
// git show 14b867d52:casper/tests/merging/rejected_sibling_chain_spec.rs | sed -n '36,38p'
use crate::helper::offered_deploy::{self as construct_deploy, OfferedDeploy};
use crate::util::genesis_builder::{
    chained_signers, offered_v6_genesis_with_signers, GenesisContext,
};
use crate::util::rholang::resources::{adopted_policy, with_runtime_manager_on};

const SHARED_CHANNEL: &str = "issue-873-shared";
const CONFLICT_CHANNEL: &str = "issue-873-conflict";

/// Added by the dev merge of 2026-11-18 (DR-138): the number of signers, one
/// for each deploy role of the largest test.
const SIGNERS: usize = 6;

/// Added by the dev merge of 2026-11-18 (DR-138): the signers and an offered
/// genesis with a vault for each. Every deploy role has its own signer.
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the cost
// cursors retire with the vault settlement, so the signers need no disjoint creation buckets
// (DR-119, DR-120), and the doc keeps its first two sentences. It was:
// git show 14b867d52:casper/tests/merging/rejected_sibling_chain_spec.rs | sed -n '48,58p'
async fn offered_signer_genesis() -> (Vec<(PrivateKey, PublicKey)>, GenesisContext) {
    let signers = chained_signers("issue-873-spec-signer", SIGNERS);
    let genesis = offered_v6_genesis_with_signers(4, &signers).await;
    (signers, genesis)
}

fn block_hash(seed: u8) -> BlockHash { Bytes::from(vec![seed; 32]) }

// Changed by the dev merge of 2026-11-18 (DR-138): an offered deploy.
// fn deploy(source: &str, sec: &PrivateKey) -> Signed<DeployData> {
fn deploy(source: &str, sec: &PrivateKey) -> OfferedDeploy {
    construct_deploy::source_deploy_now_full(
        source.to_string(),
        None,
        None,
        Some(sec.clone()),
        None,
        None,
    )
    .unwrap()
}

struct IndexedBlock {
    hash: BlockHash,
    number: i64,
    post_state: Bytes,
    chains: Vec<DeployChainIndex>,
    seeds: HashMap<Bytes, Vec<u8>>,
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; plan section
// 8.4): the v6 executor plays the block's offered deploys, because the branch's offered batch play
// retires. The index holds each run's user log over the pre-state and the merged root of the runs,
// as dev's index holds each deploy's log over the pre-state and the post-state. The deploys of one
// block do not conflict, so every run merges. The settlement and the close are not indexed: dev's
// deploys paid no stored-byte phlo. The executor reads the shard policy from the pre-state, so the
// adopted policy is unused. It was:
// git show 14b867d52:casper/tests/merging/rejected_sibling_chain_spec.rs | sed -n '86,167p'
async fn index_block(
    runtime_manager: &RuntimeManager,
    _adopted: &AdoptedResourcePolicy,
    pre_state: &Bytes,
    deploys: Vec<OfferedDeploy>,
    creator: &PublicKey,
    hash: BlockHash,
    number: i64,
) -> IndexedBlock {
    let deploy_count = deploys.len();
    let block_data = BlockData {
        time_stamp: deploys[0].envelope.body().time_stamp,
        seq_num: 1,
        block_number: number,
        sender: creator.clone(),
    };
    let executed =
        casper::rust::v6::executor::EnvelopeExecutor::new(Arc::new(runtime_manager.clone()), 2)
            .execute(
                pre_state,
                deploys.into_iter().map(|deploy| deploy.envelope).collect(),
                block_data,
            )
            .await
            .expect("the offered block executes");
    assert_eq!(executed.processed.len(), deploy_count);
    assert!(executed.merged.iter().all(|merged| *merged));
    assert!(executed.processed.iter().all(|run| !run.is_failed));
    let seeds: HashMap<Bytes, Vec<u8>> = executed
        .processed
        .iter()
        .map(|run| {
            (
                Bytes::copy_from_slice(run.envelope.identity().as_bytes()),
                run.envelope.name_seed(),
            )
        })
        .collect();
    let runs: Vec<IndexedRun<'_>> = executed
        .processed
        .iter()
        .zip(&executed.runs)
        .map(|(processed, run)| IndexedRun {
            processed,
            cost: run
                .comm_phlo
                .checked_add(run.byte_phlo)
                .expect("a run's phlo fits a u64"),
        })
        .collect();
    let chains = block_index::new(
        &hash,
        number,
        &runs,
        &Vec::new(),
        &Blake2b256Hash::from_bytes_prost(pre_state),
        &Blake2b256Hash::from_bytes_prost(&executed.mid_root),
        &runtime_manager.get_history_repo(),
        &vec![
            rspace_plus_plus::rspace::merger::merging_logic::NumberChannelsDiff::new();
            deploy_count
        ],
    )
    .expect("the block indexes")
    .deploy_chains;
    IndexedBlock {
        hash,
        number,
        post_state: executed.mid_root.clone(),
        chains,
        seeds,
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1; plan section 8.4): a played envelope as the
// block index reads a deploy. Its cost is the run's phlo (COMMs and stored bytes), and its log is
// the run's user log.
struct IndexedRun<'a> {
    processed: &'a casper::rust::v6::run::ProcessedEnvelope,
    cost: u64,
}

impl block_index::ProcessedIndexDeploy for IndexedRun<'_> {
    fn identity_bytes(&self) -> &[u8] { self.processed.envelope.identity().as_bytes() }

    fn valid_after_block_number(&self) -> i64 {
        self.processed.envelope.body().valid_after_block_number
    }

    fn deploy_log(&self) -> &[models::rust::casper::protocol::casper_message::Event] {
        &self.processed.deploy_log
    }

    fn cost(&self) -> u64 { self.cost }

    fn is_failed(&self) -> bool { self.processed.is_failed }
}

fn dag_with_children(genesis: &BlockHash, children: &[&IndexedBlock]) -> KeyValueDagRepresentation {
    let with_parents: Vec<(&IndexedBlock, BlockHash)> = children
        .iter()
        .map(|block| (*block, genesis.clone()))
        .collect();
    dag_with_parents(genesis, &with_parents)
}

fn dag_with_parents(
    genesis: &BlockHash,
    blocks: &[(&IndexedBlock, BlockHash)],
) -> KeyValueDagRepresentation {
    let mut dag_set = imbl::HashSet::new();
    let mut block_number_map = imbl::HashMap::new();
    let mut main_parent_map = imbl::HashMap::new();
    let mut height_map = imbl::OrdMap::new();
    let mut child_map: imbl::HashMap<BlockHash, imbl::HashSet<BlockHash>> = imbl::HashMap::new();
    let mut metadata_store = BlockMetadataStore::new(KeyValueTypedStoreImpl::new(Arc::new(
        InMemoryKeyValueStore::new(),
    )));
    let entries = std::iter::once((genesis, 0i64, None)).chain(
        blocks
            .iter()
            .map(|(block, parent)| (&block.hash, block.number, Some(parent))),
    );
    for (hash, number, parent) in entries {
        dag_set.insert(hash.clone());
        block_number_map.insert(hash.clone(), number);
        height_map
            .entry(number)
            .or_insert_with(imbl::HashSet::new)
            .insert(hash.clone());
        if let Some(parent) = parent {
            main_parent_map.insert(hash.clone(), parent.clone());
            child_map
                .entry(parent.clone())
                .or_default()
                .insert(hash.clone());
            metadata_store
                .add(BlockMetadata {
                    block_hash: hash.clone(),
                    parents: vec![parent.clone()],
                    sender: Bytes::new(),
                    justifications: vec![],
                    weight_map: BTreeMap::new(),
                    block_number: number,
                    sequence_number: 1,
                    equivocates: None,
                    directly_finalized: false,
                    finalized: false,
                    fault_tolerance_value: 0.0,
                    merge_base: Bytes::new(),
                })
                .unwrap();
        }
    }
    let mut finalized_blocks_set = imbl::HashSet::new();
    finalized_blocks_set.insert(genesis.clone());

    block_storage::rust::dag::block_dag_key_value_storage::DagFixture {
        history: None,
        view_sequence: u64::MAX,
        view_max_height: None,
        pruning_cutoff: 0,
        dag_set,
        latest_messages_map: imbl::HashMap::new(),
        child_map,
        height_map,
        block_number_map,
        main_parent_map,
        self_justification_map: imbl::HashMap::new(),
        last_finalized_block_hash: genesis.clone(),
        finalized_blocks_set,
        block_metadata_index: Arc::new(PlRwLock::new(metadata_store)),
        floor_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
        frontier_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
        lifecycle: Arc::new(PlRwLock::new(DeployLifecycleTables::in_memory())),
        carrier_index: Arc::new(PlRwLock::new(
            block_storage::rust::dag::carrier_index::CarrierIndex::in_memory(),
        )),
    }
    .build()
}

struct MergeOutcome {
    merged_state: Bytes,
    shared_values: Vec<String>,
    rejected: HashSet<Bytes>,
    applied: HashSet<Bytes>,
}

async fn channel_values(
    runtime_manager: &RuntimeManager,
    state: &Bytes,
    channel: &str,
) -> Vec<String> {
    let data = runtime_manager
        .get_data(
            state.clone(),
            &new_gstring_par(channel.to_string(), vec![], false),
        )
        .await
        .unwrap();
    let mut values: Vec<String> = data
        .iter()
        .flat_map(|par| par.exprs.iter())
        .filter_map(|expr| match &expr.expr_instance {
            Some(ExprInstance::GString(s)) => Some(s.clone()),
            Some(ExprInstance::GInt(n)) => Some(n.to_string()),
            _ => None,
        })
        .collect();
    values.sort();
    values
}

async fn merge_on_genesis(
    runtime_manager: &RuntimeManager,
    genesis: &BlockHash,
    base_state: &Bytes,
    blocks: Vec<IndexedBlock>,
    expensive_sig: Option<Bytes>,
) -> MergeOutcome {
    let dag = dag_with_children(genesis, &blocks.iter().collect::<Vec<_>>());
    merge_in_dag(
        runtime_manager,
        dag,
        genesis,
        base_state,
        blocks,
        expensive_sig,
    )
    .await
}

async fn merge_in_dag(
    runtime_manager: &RuntimeManager,
    dag: KeyValueDagRepresentation,
    genesis: &BlockHash,
    base_state: &Bytes,
    blocks: Vec<IndexedBlock>,
    expensive_sig: Option<Bytes>,
) -> MergeOutcome {
    let scope: HashSet<BlockHash> = blocks.iter().map(|block| block.hash.clone()).collect();
    let name_seeds = dag_merger::NameSeeds {
        of_scope_deploys: blocks
            .iter()
            .flat_map(|block| block.seeds.iter())
            .map(|(sig, seed)| (sig.clone(), seed.clone()))
            .collect(),
        held_by_base: HashMap::new(),
    };
    let (merged_state, rejected, applied) = dag_merger::merge(
        &dag,
        genesis,
        &Blake2b256Hash::from_bytes_prost(base_state),
        move |hash: &BlockHash| -> Result<Vec<DeployChainIndex>, CasperError> {
            Ok(blocks
                .iter()
                .find(|block| block.hash == *hash)
                .map(|block| block.chains.clone())
                .unwrap_or_default())
        },
        &runtime_manager.get_history_repo(),
        move |chain: &DeployChainIndex| {
            if chain
                .deploys_with_cost
                .0
                .iter()
                .any(|d| Some(&d.deploy_id) == expensive_sig.as_ref())
            {
                1_000_000
            } else {
                chain.deploys_with_cost.0.iter().map(|d| d.cost).sum()
            }
        },
        Some(scope),
        0,
        50,
        &|_| Ok(false),
        &|_| Ok(false),
        &HashSet::new(),
        &HashMap::new(),
        &name_seeds,
        casper::rust::merging::conflict_set_merger::RejectionSearch::EXHAUSTIVE,
    )
    .expect("merge");

    let merged_state = merged_state.to_bytes_prost();
    let shared_values = channel_values(runtime_manager, &merged_state, SHARED_CHANNEL).await;
    let rejected: HashSet<Bytes> = rejected.iter().map(|r| r.sig.clone()).collect();
    assert!(
        rejected.is_disjoint(&applied),
        "a deploy is both rejected and applied: rejected={rejected:?} applied={applied:?}"
    );
    MergeOutcome {
        merged_state,
        shared_values,
        rejected,
        applied,
    }
}

fn assert_independent_chains(block: &IndexedBlock, first: &Bytes, second: &Bytes) {
    let chain_of = |sig: &Bytes| {
        block
            .chains
            .iter()
            .position(|chain| {
                chain
                    .deploys_with_cost
                    .0
                    .iter()
                    .any(|d| d.deploy_id == *sig)
            })
            .unwrap()
    };
    assert_ne!(
        chain_of(first),
        chain_of(second),
        "the two deploys must be independent deploy chains of one block"
    );
}

/// Issue #873: block B holds two independent deploys that both send to one
/// non-mergeable channel. D2 also sends to a channel on which a deploy of a
/// sibling block waits, so the merge rejects the chain of D2. The chain of D1
/// carries the block diff of the shared channel, which holds the datum of D2,
/// so the merge must reject it too: the merged state never holds the datum of
/// a rejected deploy.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_sibling_chain_does_not_apply_the_datum_of_a_rejected_sibling() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered signer genesis.
    // with_runtime_manager(
    let (signers, genesis) = offered_signer_genesis().await;
    with_runtime_manager_on(
        genesis,
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let base_state = genesis_block.body.state.post_state_hash.clone();
            let genesis = BlockHash::from(genesis_block.block_hash.to_vec());
            // let vaults = &genesis_context.genesis_vaults;
            let vaults = &signers;
            let validators = &genesis_context.validator_key_pairs;

            let d1 = deploy(&format!(r#"@"{SHARED_CHANNEL}"!("d1")"#), &vaults[0].0);
            let d2 = deploy(
                &format!(r#"@"{SHARED_CHANNEL}"!("d2") | @"{CONFLICT_CHANNEL}"!(0)"#),
                &vaults[1].0,
            );
            let waiter = deploy(
                &format!(r#"for (_ <- @"{CONFLICT_CHANNEL}") {{ Nil }}"#),
                &vaults[2].0,
            );
            let (d1_sig, d2_sig, waiter_sig) = (d1.sig.clone(), d2.sig.clone(), waiter.sig.clone());

            let block_b = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![d1, d2],
                &validators[0].1,
                block_hash(0xB1),
                1,
            )
            .await;
            assert_independent_chains(&block_b, &d1_sig, &d2_sig);
            let block_c = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![waiter],
                &validators[1].1,
                block_hash(0xC1),
                1,
            )
            .await;

            let outcome = merge_on_genesis(
                &runtime_manager,
                &genesis,
                &base_state,
                vec![block_b, block_c],
                Some(waiter_sig.clone()),
            )
            .await;

            assert!(
                outcome.rejected.contains(&d2_sig),
                "the merge must reject D2, which races the waiter of block C"
            );
            assert!(
                outcome.applied.contains(&waiter_sig),
                "the merge must keep the waiter of block C"
            );
            assert_eq!(
                outcome.shared_values,
                Vec::<String>::new(),
                "the shared channel must hold no datum of a rejected deploy"
            );
            assert!(
            outcome.rejected.contains(&d1_sig),
            "D1 shares a non-mergeable channel with the rejected D2, so it must be rejected too"
        );
        },
    )
    .await
    .unwrap()
}

/// Issue #873, recovery path: D2 of block B is re-proposed in block B2, so the
/// merge drops the stale chain of D2 in B as a duplicate. The sibling chain of
/// D1 in B still carries the block diff of the shared channel with the stale
/// datum of D2. The merge must reject that sibling, so the shared channel holds
/// only the datum of the fresh copy of D2.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_sibling_chain_does_not_apply_the_stale_datum_of_a_deduplicated_sibling() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered signer genesis.
    // with_runtime_manager(
    let (signers, genesis) = offered_signer_genesis().await;
    with_runtime_manager_on(
        genesis,
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let base_state = genesis_block.body.state.post_state_hash.clone();
            let genesis = BlockHash::from(genesis_block.block_hash.to_vec());
            // let vaults = &genesis_context.genesis_vaults;
            let vaults = &signers;
            let validators = &genesis_context.validator_key_pairs;

            let d1 = deploy(&format!(r#"@"{SHARED_CHANNEL}"!("d1")"#), &vaults[0].0);
            let d2 = deploy(
                &format!(
                    r#"new bd(`rho:block:data`), bdCh in {{
                     bd!(*bdCh) |
                     for (@number, @_, @_ <- bdCh) {{
                       @"{SHARED_CHANNEL}"!("d2@${{n}}" %% {{"n": number}})
                     }}
                   }}"#
                ),
                &vaults[1].0,
            );
            let (d1_sig, d2_sig) = (d1.sig.clone(), d2.sig.clone());

            let block_b = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![d1, d2.clone()],
                &validators[0].1,
                block_hash(0xB1),
                1,
            )
            .await;
            assert_independent_chains(&block_b, &d1_sig, &d2_sig);
            let block_b2 = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![d2],
                &validators[1].1,
                block_hash(0xB2),
                2,
            )
            .await;

            let outcome = merge_on_genesis(
                &runtime_manager,
                &genesis,
                &base_state,
                vec![block_b, block_b2],
                None,
            )
            .await;

            assert!(
                outcome.applied.contains(&d2_sig),
                "the merge must apply the fresh copy of D2 from block B2"
            );
            assert_eq!(
                outcome.shared_values,
                vec!["d2@2".to_string()],
                "the shared channel must hold only the datum of the fresh copy of D2"
            );
            assert!(
            outcome.rejected.contains(&d1_sig),
            "D1 shares a non-mergeable channel with the dropped stale D2, so it must be rejected"
        );
        },
    )
    .await
    .unwrap()
}

fn chain_with(block: &IndexedBlock, sig: &Bytes) -> DeployChainIndex {
    block
        .chains
        .iter()
        .find(|chain| {
            chain
                .deploys_with_cost
                .0
                .iter()
                .any(|d| d.deploy_id == *sig)
        })
        .cloned()
        .unwrap()
}

/// Review of #895: the sibling rejection runs inside the retry loop, so the
/// branch walk sees the final survivor set. The base holds `5` on an untagged
/// cell. Block A holds X, which feeds R in block B and K in block C, so X, R
/// and K form one branch. R consumes `5`, K writes `7`, and Z, a sibling of R
/// in B, loses to W of block D. R shares a channel with Z, so the merge rejects
/// R. The merge must not fail, and the cell keeps `5` next to the `7` of K.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sibling_rejection_of_a_cell_consumer_keeps_the_merge_consistent() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered signer genesis.
    // with_runtime_manager(
    let (signers, genesis) = offered_signer_genesis().await;
    with_runtime_manager_on(
        genesis,
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let genesis_state = genesis_block.body.state.post_state_hash.clone();
            // let vaults = &genesis_context.genesis_vaults;
            let vaults = &signers;
            let validators = &genesis_context.validator_key_pairs;
            let vault = |i: usize| &vaults[i % vaults.len()].0;
            let validator = |i: usize| &validators[i % validators.len()].1;

            let p = deploy(r#"@"issue-873-cell"!(5)"#, vault(0));
            let x = deploy(r#"@"issue-873-a"!(0) | @"issue-873-b"!(0)"#, vault(1));
            let r = deploy(
                &format!(
                    r#"for (_ <- @"issue-873-a"; _ <- @"issue-873-cell") {{ @"{SHARED_CHANNEL}"!("r") }} |
                   new pad in {{ for (_ <- pad; _ <- pad; _ <- pad) {{ Nil }} | pad!(1) | pad!(2) | pad!(3) }}"#
                ),
                vault(2),
            );
            let z = deploy(
                &format!(r#"@"{SHARED_CHANNEL}"!("z") | @"{CONFLICT_CHANNEL}"!(0)"#),
                vault(3),
            );
            let k = deploy(r#"for (_ <- @"issue-873-b") { @"issue-873-cell"!(7) }"#, vault(4));
            let w = deploy(
                &format!(r#"for (_ <- @"{CONFLICT_CHANNEL}") {{ Nil }}"#),
                vault(5),
            );
            let (x_sig, r_sig, z_sig, k_sig, w_sig) = (
                x.sig.clone(),
                r.sig.clone(),
                z.sig.clone(),
                k.sig.clone(),
                w.sig.clone(),
            );

            let block_p =
                index_block(&runtime_manager, &adopted, &genesis_state, vec![p], validator(0), block_hash(0xA0), 0)
                    .await;
            let block_a =
                index_block(&runtime_manager, &adopted, &block_p.post_state, vec![x], validator(1), block_hash(0xA1), 1)
                    .await;
            let block_b = index_block(
                &runtime_manager,
                &adopted,
                &block_a.post_state,
                vec![r, z],
                validator(2),
                block_hash(0xB1),
                2,
            )
            .await;
            assert_independent_chains(&block_b, &r_sig, &z_sig);
            let block_c =
                index_block(&runtime_manager, &adopted, &block_a.post_state, vec![k], validator(3), block_hash(0xC1), 2)
                    .await;
            let block_d =
                index_block(&runtime_manager, &adopted, &block_p.post_state, vec![w], validator(0), block_hash(0xD1), 1)
                    .await;
            assert!(
                chain_with(&block_b, &r_sig) < chain_with(&block_c, &k_sig),
                "R must sort before K, as in the review scenario"
            );

            let root = block_p.hash.clone();
            let base_state = block_p.post_state.clone();
            let dag = dag_with_parents(
                &root,
                &[
                    (&block_a, root.clone()),
                    (&block_b, block_a.hash.clone()),
                    (&block_c, block_a.hash.clone()),
                    (&block_d, root.clone()),
                ],
            );
            let outcome = merge_in_dag(
                &runtime_manager,
                dag,
                &root,
                &base_state,
                vec![block_a, block_b, block_c, block_d],
                Some(w_sig.clone()),
            )
            .await;

            assert!(outcome.rejected.contains(&z_sig), "Z must lose to W");
            assert!(outcome.applied.contains(&w_sig), "the merge must keep W");
            assert!(outcome.applied.contains(&x_sig), "the merge must keep X");
            assert!(
                outcome.rejected.contains(&r_sig),
                "R shares a non-mergeable channel with the rejected Z"
            );
            assert!(
                outcome.applied.contains(&k_sig),
                "K writes an untagged cell, so the merge keeps it without R"
            );
            assert_eq!(
                channel_values(&runtime_manager, &outcome.merged_state, "issue-873-cell").await,
                vec!["5".to_string(), "7".to_string()],
                "the cell must keep the base value that the rejected R consumed, next to the 7 of K"
            );
        },
    )
    .await
    .unwrap()
}

/// The lineage expansion runs inside the retry loop, so conflict resolution
/// runs again without the chains it rejects. Q in block B and S in block E
/// both consume the base's one datum on a race channel, and Q costs more, so
/// S loses to Q. B descends from block A2, whose Z loses to W, so the
/// expansion rejects Q. S lost only to Q, so the merge must keep it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chain_that_lost_only_to_a_lineage_rejected_chain_is_kept() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered signer genesis.
    // with_runtime_manager(
    let (signers, genesis) = offered_signer_genesis().await;
    with_runtime_manager_on(
        genesis,
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let genesis_state = genesis_block.body.state.post_state_hash.clone();
            // let vaults = &genesis_context.genesis_vaults;
            let vaults = &signers;
            let validators = &genesis_context.validator_key_pairs;
            let vault = |i: usize| &vaults[i % vaults.len()].0;
            let validator = |i: usize| &validators[i % validators.len()].1;
            const RACE: &str = "issue-873-race";
            const WON: &str = "issue-873-won";

            let p = deploy(&format!(r#"@"{RACE}"!(0)"#), vault(0));
            let z = deploy(&format!(r#"@"{CONFLICT_CHANNEL}"!(0)"#), vault(3));
            let q = deploy(
                &format!(
                    r#"for (_ <- @"{RACE}") {{ Nil }} |
                   new pad in {{ for (_ <- pad; _ <- pad; _ <- pad) {{ Nil }} | pad!(1) | pad!(2) | pad!(3) }}"#
                ),
                vault(2),
            );
            let s = deploy(&format!(r#"for (_ <- @"{RACE}") {{ @"{WON}"!(0) }}"#), vault(4));
            let w = deploy(
                &format!(r#"for (_ <- @"{CONFLICT_CHANNEL}") {{ Nil }}"#),
                vault(5),
            );
            let (q_sig, s_sig, z_sig, w_sig) =
                (q.sig.clone(), s.sig.clone(), z.sig.clone(), w.sig.clone());

            let block_p = index_block(&runtime_manager, &adopted, &genesis_state, vec![p], validator(0), block_hash(0xA0), 0).await;
            let block_a2 = index_block(&runtime_manager, &adopted, &block_p.post_state, vec![z], validator(2), block_hash(0xA2), 1).await;
            let block_b = index_block(&runtime_manager, &adopted, &block_a2.post_state, vec![q], validator(2), block_hash(0xB1), 2).await;
            let block_e = index_block(&runtime_manager, &adopted, &block_p.post_state, vec![s], validator(3), block_hash(0xE1), 1).await;
            let block_d = index_block(&runtime_manager, &adopted, &block_p.post_state, vec![w], validator(0), block_hash(0xD1), 1).await;
            let cost = |chain: DeployChainIndex| -> u64 {
                chain.deploys_with_cost.0.iter().map(|d| d.cost).sum()
            };
            assert!(
                cost(chain_with(&block_b, &q_sig)) > cost(chain_with(&block_e, &s_sig)),
                "Q must cost more than S, so S loses the race to Q"
            );

            let root = block_p.hash.clone();
            let base_state = block_p.post_state.clone();
            let dag = dag_with_parents(
                &root,
                &[
                    (&block_a2, root.clone()),
                    (&block_b, block_a2.hash.clone()),
                    (&block_e, root.clone()),
                    (&block_d, root.clone()),
                ],
            );
            let outcome = merge_in_dag(
                &runtime_manager,
                dag,
                &root,
                &base_state,
                vec![block_a2, block_b, block_e, block_d],
                Some(w_sig.clone()),
            )
            .await;

            assert!(outcome.rejected.contains(&z_sig), "Z must lose to W");
            assert!(outcome.applied.contains(&w_sig), "the merge must keep W");
            assert!(
                outcome.rejected.contains(&q_sig),
                "block B descends from the rejected block A2"
            );
            assert!(
                outcome.applied.contains(&s_sig),
                "S lost only to Q, which the lineage expansion rejected, so the merge must keep S"
            );
            assert_eq!(
                channel_values(&runtime_manager, &outcome.merged_state, WON).await,
                vec!["0".to_string()],
                "the kept S must take the race datum"
            );
        },
    )
    .await
    .unwrap()
}

/// A seed twin of `y`, signed by the same key at the same timestamp, whose
/// signature sorts before `y`'s, so the merge keeps it and drops `y`.
// Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): an offered deploy
// seeds its names with its identity (DR-71), so two distinct offered deploys
// never share a seed. The twin is a distinct offered deploy at the same
// timestamp, signed by `key`, and the tests give `y` the seed of the twin in
// the merge's name-seed input (`share_seed`). The tests pass a signer other
// than the signer of `y`, so the twin races no cursor cell of `y` (DR-120).
// The offered builders ignore the phlo limit, so the search varies the sent
// value instead.
// fn seed_twin_sorting_first(y: &Signed<DeployData>, key: &PrivateKey) -> Signed<DeployData> {
//     (0..256)
//         .map(|i| {
//             construct_deploy::source_deploy(
//                 r#"@"issue-873-twin"!(0)"#.to_string(),
//                 y.data.time_stamp,
//                 Some(y.data.phlo_limit + 1 + i),
//                 None,
//                 Some(key.clone()),
//                 Some(y.data.valid_after_block_number),
//                 None,
//             )
//             .unwrap()
//         })
//         .find(|x| x.sig < y.sig)
//         .expect("a seed twin whose signature sorts first")
// }
fn seed_twin_sorting_first(y: &OfferedDeploy, key: &PrivateKey) -> OfferedDeploy {
    let body = y.envelope.body();
    (0..256)
        .map(|i| {
            construct_deploy::source_deploy(
                format!(r#"@"issue-873-twin"!({i})"#),
                body.time_stamp,
                None,
                None,
                Some(key.clone()),
                Some(body.valid_after_block_number),
                None,
            )
            .expect("a twin offer")
        })
        .find(|x| x.sig < y.sig)
        .expect("a seed twin whose signature sorts first")
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-SEED): gives the deploy
/// `reuser` of `block` the name seed of `owner` in `owner_block`, the seed
/// collision of two distinct deploys that the seed-twin tests need.
fn share_seed(block: &mut IndexedBlock, reuser: &Bytes, owner_block: &IndexedBlock, owner: &Bytes) {
    let seed = owner_block
        .seeds
        .get(owner)
        .cloned()
        .expect("the twin has a name seed");
    block.seeds.insert(reuser.clone(), seed);
}

// Changed by the dev merge of 2026-11-18 (DR-138): an offered deploy.
// fn send_at(term: &str, timestamp: i64, key: &PrivateKey) -> Signed<DeployData> {
fn send_at(term: &str, timestamp: i64, key: &PrivateKey) -> OfferedDeploy {
    construct_deploy::source_deploy(
        term.to_string(),
        timestamp,
        Some(1_000_000),
        None,
        Some(key.clone()),
        None,
        None,
    )
    .unwrap()
}

/// The merge keeps one deploy per name seed and drops a chain carrying another
/// (`NameSeeds::split_reused`). Block B holds Y, a seed twin of X in block A,
/// and S, an independent send to the channel Y sends to. The merge keeps X and
/// drops Y, so S, which carries B's diff of that channel with Y's datum, must
/// go too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_sibling_chain_does_not_apply_the_datum_of_a_dropped_seed_twin() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered signer genesis.
    // with_runtime_manager(
    let (signers, genesis) = offered_signer_genesis().await;
    with_runtime_manager_on(
        genesis,
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let base_state = genesis_block.body.state.post_state_hash.clone();
            let genesis = BlockHash::from(genesis_block.block_hash.to_vec());
            // let vaults = &genesis_context.genesis_vaults;
            let vaults = &signers;
            let validators = &genesis_context.validator_key_pairs;

            let y = send_at(&format!(r#"@"{SHARED_CHANNEL}"!("y")"#), 7, &vaults[1].0);
            // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): the twin has its
            // own signer, so it races no cursor cell of Y (DR-120).
            // let x = seed_twin_sorting_first(&y, &vaults[1].0);
            let x = seed_twin_sorting_first(&y, &vaults[2].0);
            let s = deploy(&format!(r#"@"{SHARED_CHANNEL}"!("s")"#), &vaults[0].0);
            let (x_sig, y_sig, s_sig) = (x.sig.clone(), y.sig.clone(), s.sig.clone());

            let block_a = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![x],
                &validators[0].1,
                block_hash(0xA1),
                1,
            )
            .await;
            // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): Y takes the seed
            // of X in the merge input.
            // let block_b = index_block(
            let mut block_b = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![s, y],
                &validators[1].1,
                block_hash(0xB1),
                1,
            )
            .await;
            share_seed(&mut block_b, &y_sig, &block_a, &x_sig);
            assert_independent_chains(&block_b, &s_sig, &y_sig);

            let outcome = merge_on_genesis(
                &runtime_manager,
                &genesis,
                &base_state,
                vec![block_a, block_b],
                None,
            )
            .await;

            assert!(
                outcome.applied.contains(&x_sig),
                "the merge keeps the seed twin X"
            );
            assert!(
                !outcome.applied.contains(&y_sig),
                "the merge drops Y, which reuses X's seed"
            );
            assert_eq!(
                outcome.shared_values,
                Vec::<String>::new(),
                "the shared channel must hold no datum of the dropped seed twin"
            );
            assert!(
                outcome.rejected.contains(&s_sig),
                "S shares a non-mergeable channel with the dropped Y, so it must be rejected"
            );
        },
    )
    .await
    .unwrap()
}

/// The lineage form of the case above: block B holds only Y, a seed twin of X
/// in block A, and block B2, built on B, sends to a channel Y does not touch.
/// The merge drops Y, so B2's chain, computed on a state holding Y's effect,
/// must go too, as for any chain descending from removed work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_descendant_of_a_dropped_seed_twin_does_not_apply_its_stale_diff() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered signer genesis.
    // with_runtime_manager(
    let (signers, genesis) = offered_signer_genesis().await;
    with_runtime_manager_on(
        genesis,
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let base_state = genesis_block.body.state.post_state_hash.clone();
            let genesis = BlockHash::from(genesis_block.block_hash.to_vec());
            // let vaults = &genesis_context.genesis_vaults;
            let vaults = &signers;
            let validators = &genesis_context.validator_key_pairs;
            const OUT: &str = "issue-873-seed-out";

            let y = send_at(&format!(r#"@"{SHARED_CHANNEL}"!("y")"#), 7, &vaults[1].0);
            // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): the twin has its
            // own signer, so it races no cursor cell of Y (DR-120).
            // let x = seed_twin_sorting_first(&y, &vaults[1].0);
            let x = seed_twin_sorting_first(&y, &vaults[2].0);
            let t = deploy(&format!(r#"@"{OUT}"!("t")"#), &vaults[0].0);
            let (x_sig, y_sig, t_sig) = (x.sig.clone(), y.sig.clone(), t.sig.clone());

            let block_a = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![x],
                &validators[0].1,
                block_hash(0xA1),
                1,
            )
            .await;
            // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): Y takes the seed
            // of X in the merge input.
            // let block_b = index_block(
            let mut block_b = index_block(
                &runtime_manager,
                &adopted,
                &base_state,
                vec![y],
                &validators[1].1,
                block_hash(0xB1),
                1,
            )
            .await;
            share_seed(&mut block_b, &y_sig, &block_a, &x_sig);
            let block_b2 = index_block(
                &runtime_manager,
                &adopted,
                &block_b.post_state,
                vec![t],
                &validators[2].1,
                block_hash(0xB2),
                2,
            )
            .await;
            let dag = dag_with_parents(&genesis, &[
                (&block_a, genesis.clone()),
                (&block_b, genesis.clone()),
                (&block_b2, block_b.hash.clone()),
            ]);

            let outcome = merge_in_dag(
                &runtime_manager,
                dag,
                &genesis,
                &base_state,
                vec![block_a, block_b, block_b2],
                None,
            )
            .await;

            assert!(
                outcome.applied.contains(&x_sig),
                "the merge keeps the seed twin X"
            );
            assert!(
                !outcome.applied.contains(&y_sig),
                "the merge drops Y, which reuses X's seed"
            );
            assert_eq!(
                channel_values(&runtime_manager, &outcome.merged_state, OUT).await,
                Vec::<String>::new(),
                "the merged state must hold nothing from a descendant of the dropped seed twin"
            );
            assert!(
                outcome.rejected.contains(&t_sig),
                "block B2 descends from block B, whose Y the merge dropped"
            );
        },
    )
    .await
    .unwrap()
}
