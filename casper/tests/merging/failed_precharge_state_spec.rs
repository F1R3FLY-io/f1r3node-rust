use std::collections::{HashMap, HashSet};

use casper::rust::errors::CasperError;
use casper::rust::merging::{block_index, dag_merger};
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::replay_failure::ReplayFailure;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    Event, ProcessedDeploy, ProcessedSystemDeploy,
};
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::rho_type::RhoBigInt;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use super::support::{block_hash, dag_with_children, merge_blocks, IndexedBlock};
use crate::util::rholang::resources::with_runtime_manager;

async fn index_and_replay(
    manager: &RuntimeManager,
    base: &Bytes,
    hash: BlockHash,
    data: BlockData,
    post: Bytes,
    processed: Vec<ProcessedDeploy>,
    system: Vec<ProcessedSystemDeploy>,
) -> (IndexedBlock, IndexedBlock) {
    assert!(manager.replay_cache.is_none());
    let index = |state: &Bytes| {
        let metadata = manager
            .load_mergeable_channels(state, data.sender.bytes.clone(), data.seq_num)
            .unwrap();
        let chains = block_index::new(
            &hash,
            data.block_number,
            &processed,
            &system,
            &Blake2b256Hash::from_bytes_prost(base),
            &Blake2b256Hash::from_bytes_prost(state),
            &manager.get_history_repo(),
            &metadata,
        )
        .unwrap()
        .deploy_chains;
        let seeds = processed
            .iter()
            .map(|pd| {
                (
                    pd.deploy.sig.clone(),
                    models::rust::deploy_seed::deploy_name_seed(&pd.deploy),
                )
            })
            .collect();
        IndexedBlock {
            hash: hash.clone(),
            number: data.block_number,
            post_state: state.clone(),
            chains,
            seeds,
        }
    };
    let played = index(&post);
    let replayed = manager
        .replay_compute_state(base, processed.clone(), system.clone(), &data, None, false)
        .await
        .unwrap();
    assert_eq!(replayed, post);
    (played, index(&replayed))
}

async fn sibling_indices(
    manager: &RuntimeManager,
    base: &Bytes,
    key: PrivateKey,
    sender: PublicKey,
    shard_id: String,
    hash: BlockHash,
) -> (IndexedBlock, IndexedBlock) {
    let sibling_deploy = construct_deploy::source_deploy(
        "Nil".to_string(),
        3,
        Some(1_000),
        Some(1.into()),
        Some(key),
        None,
        Some(shard_id),
    )
    .unwrap();
    let sibling_data = BlockData {
        time_stamp: 3,
        block_number: 1,
        sender,
        seq_num: 1,
    };
    let (post, deploys, system) = manager
        .compute_state(
            base,
            vec![sibling_deploy],
            vec![],
            sibling_data.clone(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(deploys.len(), 1);
    assert!(!deploys[0].is_failed);
    index_and_replay(manager, base, hash, sibling_data, post, deploys, system).await
}

async fn balance(manager: &RuntimeManager, state: &Bytes, address: &str) -> Option<BigInt> {
    let term = format!(
        r#"new return, lookup(`rho:registry:lookup`), registry, found in {{
            lookup!(`rho:vault:system`, *registry) |
            for (@(_, system) <- registry) {{
                @system!("findOrCreate", "{address}", *found) |
                for (@(true, vault) <- found) {{ @vault!("balance", *return) }}
            }}
        }}"#
    );
    let (values, _) = manager
        .play_exploratory_deploy(term, state, None, vec![])
        .await
        .unwrap();
    values.first().and_then(RhoBigInt::unapply)
}

#[tokio::test]
async fn failed_precharge_effects_are_available_to_the_merge_index() {
    with_runtime_manager(|manager, genesis, genesis_block| async move {
        let start = &genesis_block.body.state.post_state_hash;
        let (unfunded_key, _) = Secp256k1.new_key_pair();
        let deploy = construct_deploy::source_deploy(
            "Nil".to_string(),
            1,
            Some(1_000),
            Some(1.into()),
            Some(unfunded_key),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let signature = deploy.sig.clone();
        let data = BlockData {
            time_stamp: 1,
            block_number: 1,
            sender: genesis.validator_pks()[0].clone(),
            seq_num: 1,
        };
        let (post, processed, system) = manager
            .compute_state(
                start,
                vec![deploy],
                vec![],
                data.clone(),
                Some(HashMap::new()),
            )
            .await
            .unwrap();
        assert_eq!(processed.len(), 1);
        assert!(processed[0].is_failed);
        assert!(processed[0]
            .system_deploy_error
            .as_deref()
            .is_some_and(|error| error.contains("Insufficient funds")));
        assert_ne!(
            &post, start,
            "the failed precharge must leave effects for this fixture"
        );
        assert!(!processed[0].deploy_log.is_empty());
        assert_eq!(processed[0].user_log, 0..0);
        assert_eq!(processed[0].cost.cost, 0);

        let mergeable = manager
            .load_mergeable_channels(&post, data.sender.bytes.clone(), 1)
            .unwrap();
        let mut extra_event = processed.clone();
        extra_event[0]
            .deploy_log
            .insert(0, processed[0].deploy_log[0].clone());
        let mut changed_event = processed.clone();
        let produce = changed_event[0]
            .deploy_log
            .iter_mut()
            .find_map(|event| match event {
                Event::Produce(produce) => Some(produce),
                _ => None,
            })
            .unwrap();
        produce.persistent = !produce.persistent;
        for invalid in [extra_event, changed_event] {
            assert!(matches!(
                manager
                    .replay_compute_state(start, invalid, system.clone(), &data, None, false)
                    .await,
                Err(CasperError::ReplayFailure(
                    ReplayFailure::SearchMismatch { .. }
                ))
            ));
        }
        for invalid in [0..1, 1..1, 0..processed[0].deploy_log.len()] {
            let mut changed = processed.clone();
            changed[0].user_log = invalid;
            assert!(matches!(
                block_index::new(
                    &block_hash(159),
                    1,
                    &changed,
                    &system,
                    &Blake2b256Hash::from_bytes_prost(start),
                    &Blake2b256Hash::from_bytes_prost(&post),
                    &manager.get_history_repo(),
                    &mergeable,
                ),
                Err(CasperError::ReplayFailure(
                    ReplayFailure::SearchMismatch { .. }
                ))
            ));
            assert!(matches!(
                manager
                    .replay_compute_state(start, changed, system.clone(), &data, None, false)
                    .await,
                Err(CasperError::ReplayFailure(
                    ReplayFailure::SearchMismatch { .. }
                ))
            ));
        }
        let mut wrong_cost = processed.clone();
        wrong_cost[0].cost.cost = 1;
        assert!(matches!(
            manager
                .replay_compute_state(start, wrong_cost, system.clone(), &data, None, false)
                .await,
            Err(CasperError::ReplayFailure(
                ReplayFailure::ReplayCostMismatch { .. }
            ))
        ));
        let mut wrong_status = processed.clone();
        wrong_status[0].is_failed = false;
        assert!(matches!(
            manager
                .replay_compute_state(start, wrong_status, system.clone(), &data, None, false)
                .await,
            Err(CasperError::ReplayFailure(
                ReplayFailure::ReplayStatusMismatch { .. }
            ))
        ));
        let index = block_index::new(
            &block_hash(159),
            1,
            &processed,
            &system,
            &Blake2b256Hash::from_bytes_prost(start),
            &Blake2b256Hash::from_bytes_prost(&post),
            &manager.get_history_repo(),
            &mergeable,
        )
        .unwrap();
        assert!(
            index.deploy_chains.iter().any(|chain| chain
                .deploys_with_cost
                .0
                .iter()
                .any(|deploy| deploy.deploy_id == signature)),
            "precharge changed the committed state, but its chain is unavailable to the merge"
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn merge_keeps_a_funded_vault_callable_after_its_creation_precharge_failed() {
    with_runtime_manager(|mut manager, genesis, genesis_block| async move {
        manager.replay_cache = None;
        let base = &genesis_block.body.state.post_state_hash;
        let genesis_hash = BlockHash::from(genesis_block.block_hash.to_vec());
        let validators = genesis.validator_pks();
        let (unfunded_key, payer) = Secp256k1.new_key_pair();
        let payer_address = VaultAddress::from_public_key(&payer).unwrap().to_base58();

        let failed_charge = construct_deploy::source_deploy(
            "Nil".to_string(),
            1,
            Some(1_000),
            Some(1.into()),
            Some(unfunded_key.clone()),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let donor_address = VaultAddress::from_public_key(&construct_deploy::DEFAULT_PUB)
            .unwrap()
            .to_base58();
        let transfer = format!(
            r#"new lookup(`rho:registry:lookup`), registry, found, auth, ret,
                    deployer(`rho:system:deployerId`) in {{
                lookup!(`rho:vault:system`, *registry) |
                for (@(_, system) <- registry) {{
                    @system!("findOrCreate", "{donor_address}", *found) |
                    @system!("deployerAuthKey", *deployer, *auth) |
                    for (@(true, vault) <- found & key <- auth) {{
                        @vault!("transfer", "{payer_address}", 10000, *key, *ret)
                    }}
                }}
            }}"#
        );
        let funding = construct_deploy::source_deploy(
            transfer.clone(),
            2,
            Some(1_000_000),
            Some(1.into()),
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let funding_sig = funding.sig.clone();
        let failed_sig = failed_charge.sig.clone();
        let deploys = vec![failed_charge.clone(), funding.clone()];

        let block_data = BlockData {
            time_stamp: 2,
            block_number: 1,
            sender: validators[0].clone(),
            seq_num: 1,
        };
        let (post_state, processed, system) = manager
            .compute_state(base, deploys, vec![], block_data.clone(), None)
            .await
            .unwrap();
        assert_eq!(processed.len(), 2);
        let failed = processed
            .iter()
            .find(|p| p.deploy.sig == failed_sig)
            .unwrap();
        assert!(failed.is_failed);
        assert!(failed
            .system_deploy_error
            .as_deref()
            .is_some_and(|error| error.contains("Insufficient funds")));
        assert!(processed
            .iter()
            .any(|p| p.deploy.sig == funding_sig && !p.is_failed));
        let expected = Some(BigInt::from(10_000));
        assert_eq!(
            balance(&manager, &post_state, &payer_address).await,
            expected
        );

        let (funded, replayed_funded) = index_and_replay(
            &manager,
            base,
            block_hash(160),
            block_data,
            post_state,
            processed,
            system,
        )
        .await;
        let (sibling, replayed_sibling) = sibling_indices(
            &manager,
            base,
            genesis.genesis_vaults[1].0.clone(),
            validators[1].clone(),
            genesis_block.shard_id.clone(),
            block_hash(161),
        )
        .await;
        assert_eq!(
            balance(&manager, &sibling.post_state, &payer_address).await,
            Some(BigInt::from(0))
        );

        let branches = [&funded, &sibling];
        let dag = dag_with_children(&genesis_hash, &branches);
        let merged = merge_blocks(&manager, &dag, &genesis_hash, base, &branches, None);
        assert!(merged.rejected.is_empty());
        assert!(merged.applied.contains(&funding_sig));
        assert!(!merged.applied.contains(&failed_sig));

        let (settled_state, rejected, applied) = dag_merger::merge(
            &dag,
            &genesis_hash,
            &Blake2b256Hash::from_bytes_prost(base),
            |_| Ok(funded.chains.clone()),
            &manager.get_history_repo(),
            dag_merger::cost_optimal_rejection_alg(),
            Some(HashSet::from([funded.hash.clone()])),
            50,
            50,
            &|_| Ok(false),
            &|sig| Ok(sig == &funding_sig),
            &HashSet::new(),
            &HashMap::new(),
            &dag_merger::NameSeeds {
                of_scope_deploys: funded.seeds.clone(),
                held_by_base: HashMap::new(),
            },
            &[],
        )
        .unwrap();
        assert!(rejected.is_empty(), "the funding transfer already settled");
        assert_eq!(applied, HashSet::from([funding_sig.clone()]));
        assert_eq!(
            balance(&manager, &settled_state.to_bytes_prost(), &payer_address).await,
            expected
        );

        let held = HashMap::from([(
            funded.seeds[&failed_sig].clone(),
            sibling.seeds.keys().next().unwrap().clone(),
        )]);
        let conflict = super::support::merge_blocks_with_base_seeds(
            &manager,
            &dag,
            &genesis_hash,
            base,
            &branches,
            None,
            held,
        );
        assert!(conflict.rejected.contains(&failed_sig));
        assert!(!conflict.applied.contains(&failed_sig));
        assert!(conflict.rejected.contains(&funding_sig));
        assert!(!conflict.applied.contains(&funding_sig));
        assert_eq!(
            balance(&manager, &conflict.state, &payer_address).await,
            Some(BigInt::from(0))
        );
        assert_eq!(
            balance(&manager, &merged.state, &payer_address).await,
            expected
        );

        let replay_branches = [&replayed_sibling, &replayed_funded];
        let replay_dag = dag_with_children(&genesis_hash, &replay_branches);
        let replay_merge = merge_blocks(
            &manager,
            &replay_dag,
            &genesis_hash,
            base,
            &replay_branches,
            None,
        );
        assert_eq!(replay_merge.state, merged.state);
        assert_eq!(replay_merge.applied, merged.applied);
        assert_eq!(replay_merge.rejected, merged.rejected);

        let next = construct_deploy::source_deploy(
            "Nil".to_string(),
            4,
            Some(1_000),
            Some(1.into()),
            Some(unfunded_key),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let child_data = BlockData {
            time_stamp: 4,
            block_number: 2,
            sender: validators[0].clone(),
            seq_num: 2,
        };
        let (child_state, child_deploys, child_system) = manager
            .compute_state(&merged.state, vec![next], vec![], child_data.clone(), None)
            .await
            .unwrap();
        assert_eq!(child_deploys.len(), 1);
        assert!(!child_deploys[0].is_failed);
        let child_replay = manager
            .replay_compute_state(
                &replay_merge.state,
                child_deploys,
                child_system,
                &child_data,
                None,
                false,
            )
            .await
            .unwrap();
        assert_eq!(child_replay, child_state);

        let no_funds_data = BlockData {
            time_stamp: 1,
            block_number: 1,
            sender: validators[0].clone(),
            seq_num: 1,
        };
        let (post, failed, sys) = manager
            .compute_state(
                base,
                vec![failed_charge.clone()],
                vec![],
                no_funds_data.clone(),
                None,
            )
            .await
            .unwrap();
        assert!(failed[0].is_failed);
        let (no_funds, _) = index_and_replay(
            &manager,
            base,
            block_hash(159),
            no_funds_data,
            post,
            failed,
            sys,
        )
        .await;
        let successful = super::support::index_block(
            &manager,
            base,
            vec![funding, failed_charge.clone()],
            &validators[1],
            block_hash(162),
            1,
        )
        .await;
        for other in [&no_funds, &funded] {
            let copies = [other, &successful];
            let copies_dag = dag_with_children(&genesis_hash, &copies);
            let resolved = merge_blocks(&manager, &copies_dag, &genesis_hash, base, &copies, None);
            assert!(resolved.rejected.is_empty());
            assert!(resolved.applied.contains(&failed_sig));
            assert!(resolved.applied.contains(&funding_sig));
            assert_eq!(resolved.state, successful.post_state);
        }

        let other_funding = construct_deploy::source_deploy(
            transfer,
            5,
            Some(1_000_000),
            Some(1.into()),
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let other_sig = other_funding.sig.clone();
        assert_ne!(other_sig, funding_sig);
        let other_success = super::support::index_block(
            &manager,
            base,
            vec![other_funding, failed_charge],
            &validators[1],
            block_hash(158),
            1,
        )
        .await;
        let merge_copies = |copies: [&IndexedBlock; 2], settled: Option<&Bytes>| {
            let dag = dag_with_children(&genesis_hash, &copies);
            dag_merger::merge(
                &dag,
                &genesis_hash,
                &Blake2b256Hash::from_bytes_prost(base),
                |hash| {
                    Ok(copies
                        .iter()
                        .find(|b| b.hash == hash)
                        .unwrap()
                        .chains
                        .clone())
                },
                &manager.get_history_repo(),
                dag_merger::cost_optimal_rejection_alg(),
                Some(copies.iter().map(|b| b.hash.clone()).collect()),
                0,
                50,
                &|_| Ok(false),
                &|sig| Ok(Some(sig) == settled),
                &HashSet::new(),
                &HashMap::new(),
                &dag_merger::NameSeeds {
                    of_scope_deploys: copies.iter().flat_map(|b| b.seeds.clone()).collect(),
                    held_by_base: HashMap::new(),
                },
                &[],
            )
            .unwrap()
        };
        let copies = [&funded, &other_success];
        let (ordinary, lost, kept) = merge_copies(copies, None);
        assert_eq!(ordinary.to_bytes_prost(), other_success.post_state);
        assert_eq!(kept, HashSet::from([other_sig.clone(), failed_sig]));
        assert!(lost.iter().any(|r| r.sig == funding_sig && !r.duplicate));

        let result = merge_copies(copies, Some(&funding_sig));
        assert_eq!(
            result,
            merge_copies([&other_success, &funded], Some(&funding_sig))
        );
        let (state, rejected, applied) = result;
        assert!(!rejected.iter().any(|r| r.sig == funding_sig));
        assert_eq!(applied, HashSet::from([funding_sig]));
        assert!(rejected.iter().any(|r| r.sig == other_sig && !r.duplicate));
        assert_eq!(state.to_bytes_prost(), funded.post_state);
        assert_eq!(
            balance(&manager, &state.to_bytes_prost(), &payer_address).await,
            expected
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn user_execution_failure_fee_survives_merge() {
    const USER_CHANNEL: &str = "failed-user-deploy-rollback";

    with_runtime_manager(|mut manager, genesis, genesis_block| async move {
        manager.replay_cache = None;
        let base = &genesis_block.body.state.post_state_hash;
        let genesis_hash = BlockHash::from(genesis_block.block_hash.to_vec());
        let validators = genesis.validator_pks();
        let deployer = VaultAddress::from_public_key(&construct_deploy::DEFAULT_PUB)
            .unwrap()
            .to_base58();
        let failing = construct_deploy::source_deploy(
            format!(
                r#"@"{USER_CHANNEL}"!!("user write") |
                   for (_ <- @"{USER_CHANNEL}") {{ new x in {{ x!(1 / 0) }} }}"#
            ),
            2,
            Some(100_000),
            Some(1.into()),
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let sig = failing.sig.clone();

        let block_data = BlockData {
            time_stamp: 2,
            block_number: 1,
            sender: validators[0].clone(),
            seq_num: 1,
        };
        let (post_state, processed, system) = manager
            .compute_state(
                base,
                vec![failing],
                vec![],
                block_data.clone(),
                Some(HashMap::new()),
            )
            .await
            .unwrap();
        assert!(processed[0].is_failed, "fixture: deploy must fail");
        assert!(
            processed[0].system_deploy_error.is_none(),
            "fixture: user-execution failure"
        );
        assert!(
            !processed[0].user_log.is_empty(),
            "fixture: the user term must record events before it fails"
        );
        assert!(
            super::support::channel_values(&manager, &post_state, USER_CHANNEL)
                .await
                .is_empty(),
            "the failed deploy must roll back its user write"
        );
        let base_balance = balance(&manager, base, &deployer).await;
        let post_balance = balance(&manager, &post_state, &deployer).await;
        assert_ne!(
            base_balance, post_balance,
            "fixture: the failed deploy must be charged"
        );

        let user = &processed[0].user_log;
        let len = processed[0].deploy_log.len();
        for invalid_range in [
            0..0,
            user.start - 1..user.end,
            user.start..user.start,
            user.start..user.end + 1,
            user.start..len,
            user.start..len + 1,
        ] {
            let mut invalid = processed.clone();
            invalid[0].user_log = invalid_range;
            assert!(matches!(
                manager
                    .replay_compute_state(base, invalid, system.clone(), &block_data, None, false)
                    .await,
                Err(CasperError::ReplayFailure(
                    ReplayFailure::SearchMismatch { .. }
                ))
            ));
        }
        let (failed_block, replayed_failed) = index_and_replay(
            &manager,
            base,
            block_hash(170),
            block_data,
            post_state,
            processed,
            system,
        )
        .await;
        let (sibling, replayed_sibling) = sibling_indices(
            &manager,
            base,
            genesis.genesis_vaults[1].0.clone(),
            validators[1].clone(),
            genesis_block.shard_id.clone(),
            block_hash(171),
        )
        .await;
        let branches = [&failed_block, &sibling];
        let dag = dag_with_children(&genesis_hash, &branches);
        let merged = merge_blocks(&manager, &dag, &genesis_hash, base, &branches, None);
        let reversed = [&replayed_sibling, &replayed_failed];
        let replayed = merge_blocks(&manager, &dag, &genesis_hash, base, &reversed, None);
        assert_eq!(replayed.state, merged.state);
        assert_eq!(replayed.applied, merged.applied);
        assert_eq!(replayed.rejected, merged.rejected);
        let merged_balance = balance(&manager, &merged.state, &deployer).await;
        assert_eq!(merged_balance, post_balance);
        assert!(!merged.applied.contains(&sig));
        assert!(!merged.rejected.contains(&sig));
        assert!(
            super::support::channel_values(&manager, &merged.state, USER_CHANNEL)
                .await
                .is_empty(),
            "merge must not restore the rolled-back user write"
        );
    })
    .await
    .unwrap();
}
