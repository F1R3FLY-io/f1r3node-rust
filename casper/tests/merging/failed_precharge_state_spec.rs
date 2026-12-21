use std::collections::HashMap;

use casper::rust::merging::block_index;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_hash::BlockHash;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::rho_type::RhoBigInt;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use super::support::{block_hash, dag_with_children, index_block, merge_blocks, IndexedBlock};
use crate::util::rholang::resources::with_runtime_manager;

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
        let sender = genesis.validator_pks()[0].clone();
        let (post, processed, system) = manager
            .compute_state(
                start,
                vec![deploy],
                vec![],
                BlockData {
                    time_stamp: 1,
                    block_number: 1,
                    sender: sender.clone(),
                    seq_num: 1,
                },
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

        let mergeable = manager
            .load_mergeable_channels(&post, sender.bytes, 1)
            .unwrap();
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
    with_runtime_manager(|manager, genesis, genesis_block| async move {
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
            transfer,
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
        let deploys = vec![failed_charge, funding];
        let seeds = deploys
            .iter()
            .map(|deploy| {
                (
                    deploy.sig.clone(),
                    models::rust::deploy_seed::deploy_name_seed(deploy),
                )
            })
            .collect();
        let hash = block_hash(160);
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
        let replayed_parent = manager
            .replay_compute_state(
                base,
                processed.clone(),
                system.clone(),
                &block_data,
                None,
                false,
            )
            .await
            .unwrap();
        assert_eq!(replayed_parent, post_state);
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

        let metadata = manager
            .load_mergeable_channels(&post_state, validators[0].bytes.clone(), 1)
            .unwrap();
        let index = block_index::new(
            &hash,
            1,
            &processed,
            &system,
            &Blake2b256Hash::from_bytes_prost(base),
            &Blake2b256Hash::from_bytes_prost(&post_state),
            &manager.get_history_repo(),
            &metadata,
        )
        .unwrap();
        let funded = IndexedBlock {
            hash,
            number: 1,
            post_state,
            chains: index.deploy_chains,
            seeds,
        };

        let sibling_deploy = construct_deploy::source_deploy(
            "Nil".to_string(),
            3,
            Some(1_000),
            Some(1.into()),
            Some(genesis.genesis_vaults[1].0.clone()),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let sibling = index_block(
            &manager,
            base,
            vec![sibling_deploy],
            &validators[1],
            block_hash(161),
            1,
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
        assert!(merged.applied.contains(&failed_sig));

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

        let replay_branches = [&sibling, &funded];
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
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn user_execution_failure_fee_survives_merge() {
    const USER_CHANNEL: &str = "failed-user-deploy-rollback";

    with_runtime_manager(|manager, genesis, genesis_block| async move {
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
        let seeds = HashMap::from([(
            failing.sig.clone(),
            models::rust::deploy_seed::deploy_name_seed(&failing),
        )]);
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
                block_data,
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

        let metadata = manager
            .load_mergeable_channels(&post_state, validators[0].bytes.clone(), 1)
            .unwrap();
        let index = block_index::new(
            &block_hash(170),
            1,
            &processed,
            &system,
            &Blake2b256Hash::from_bytes_prost(base),
            &Blake2b256Hash::from_bytes_prost(&post_state),
            &manager.get_history_repo(),
            &metadata,
        )
        .unwrap();
        let failed_block = IndexedBlock {
            hash: block_hash(170),
            number: 1,
            post_state,
            chains: index.deploy_chains,
            seeds,
        };
        let sibling_deploy = construct_deploy::source_deploy(
            "Nil".to_string(),
            3,
            Some(1_000),
            Some(1.into()),
            Some(genesis.genesis_vaults[1].0.clone()),
            None,
            Some(genesis_block.shard_id.clone()),
        )
        .unwrap();
        let sibling = index_block(
            &manager,
            base,
            vec![sibling_deploy],
            &validators[1],
            block_hash(171),
            1,
        )
        .await;
        let branches = [&failed_block, &sibling];
        let dag = dag_with_children(&genesis_hash, &branches);
        let merged = merge_blocks(&manager, &dag, &genesis_hash, base, &branches, None);
        let merged_balance = balance(&manager, &merged.state, &deployer).await;
        assert_eq!(merged_balance, post_balance);
        assert!(merged.applied.contains(&sig));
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
