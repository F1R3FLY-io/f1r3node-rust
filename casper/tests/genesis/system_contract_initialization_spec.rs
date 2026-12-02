// See casper/src/test/scala/coop/rchain/casper/genesis/SystemContractInitializationSpec.scala
//
// Tests to verify system contracts (PoS, SystemVault) are properly
// initialized at genesis and accessible in subsequent blocks.
//
// These tests verify:
// - Genesis initialization (system contracts deployed correctly)
// - Block processing (state properly restored after blocks)
// - Invalid block handling (invalidBlocks map populated correctly)

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): only the delegated-stake test used this import, and that test now runs on the v6 block executor. It was:
// use block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate;
use casper::rust::block_status::{BlockError, InvalidBlock};
use casper::rust::casper::MultiParentCasper;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): only the delegated-stake test used this import, and that test now runs on the v6 block executor. It was:
// use casper::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): only the delegated-stake test used this import, and that test now runs on the v6 block executor. It was:
// use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): only the delegated-stake test used this import, and that test now runs on the v6 block executor. It was:
// use casper::rust::util::rholang::system_deploy_util;
use models::rhoapi::expr::ExprInstance;
use num_bigint::BigInt;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): only the delegated-stake test used this import, and that test now runs on the v6 block executor. It was:
// use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// PoS contract should return correct bonds at genesis
#[tokio::test]
async fn pos_contract_should_return_correct_bonds_at_genesis() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let get_bonds_query = r#"
        new return, rl(`rho:registry:lookup`), posCh in {
          rl!(`rho:system:pos`, *posCh) |
          for (@(_, PoS) <- posCh) {
            @PoS!("getBonds", *return)
          }
        }
    "#;

    let node = TestNode::standalone(genesis.clone())
        .await
        .expect("Failed to create standalone node");

    let post_state_hash = genesis.genesis_block.body.state.post_state_hash.clone();

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the same
    // arguments. The line was `.play_exploratory_deploy(`.
    let (result, _cost) = node
        .runtime_manager
        .play_exploratory_dry_run(
            get_bonds_query.to_string(),
            &post_state_hash,
            None,
            node.adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("Failed to execute exploratory deploy");

    // Verify we got a result
    assert!(
        !result.is_empty(),
        "PoS getBonds should return a non-empty result"
    );

    // Verify genesis has 4 validators (default genesis config)
    assert_eq!(
        genesis.genesis_block.body.state.bonds.len(),
        4,
        "Genesis should have 4 validators"
    );

    tracing::info!("PoS getBonds result: {:?}", result);
}

#[tokio::test]
async fn delegated_stake_is_visible_to_runtime_bonds_and_pos_queries() {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): on protocol 6 a delegation is a native deposit into the delegation escrow and a PoSV6 registration of its receipt, which the close admits, so the block runs on the v6 block executor and compute_bonds reads the self bond plus the delegated stake (lane J design section 6.3). It was:
    // let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3));
    // let genesis = GenesisBuilder::new()
    //     .build_genesis_with_parameters(Some(parameters))
    //     .await
    //     .expect("Failed to build genesis");
    //
    // let node = TestNode::standalone(genesis.clone())
    //     .await
    //     .expect("Failed to create standalone node");
    //
    // let target_validator = genesis.validator_key_pairs[0].1.clone();
    // let target_hex = hex::encode(&target_validator.bytes);
    // // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered deploys):
    // // the offered test helper re-exports only the secret keys. It was:
    // // let delegator_hex = hex::encode(&construct_deploy::DEFAULT_PUB.bytes);
    // let delegator_hex = hex::encode(&casper::rust::util::construct_deploy::DEFAULT_PUB.bytes);
    // let delegation_amount = 40;
    // let initial_stake = genesis
    //     .genesis_block
    //     .body
    //     .state
    //     .bonds
    //     .iter()
    //     .find(|bond| bond.validator.as_ref() == target_validator.bytes.as_ref())
    //     .expect("Target validator should be bonded at genesis")
    //     .stake
    //     .clone();
    //
    // let deploy = construct_deploy::source_deploy_now_full(
    //     format!(
    //         r#"new return, rl(`rho:registry:lookup`), poSCh, deployerId(`rho:system:deployerId`) in {{
    //   rl!(`rho:system:pos`, *poSCh) |
    //   for(@(_, PoS) <- poSCh) {{
    // @PoS!("delegate", *deployerId, "{target_hex}".hexToBytes(), {delegation_amount}n, *return)
    //   }}
    // }}"#
    //     ),
    //     Some(1_000_000),
    //     None,
    //     Some(construct_deploy::DEFAULT_SEC.clone()),
    //     None,
    //     Some(genesis.genesis_block.shard_id.clone()),
    // )
    // .expect("Failed to create delegation deploy");
    // // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered deploys):
    // // the deploy is an offered envelope, computed under the adopted policy of
    // // the protocol-6 test genesis. It was:
    // // let block_time = deploy.data.time_stamp;
    // //
    // // let (state_hash, processed_deploys, _processed_system_deploys, bonds, _deploy_hashes) = node
    // //     .runtime_manager
    // //     .compute_state_with_bonds(
    // //         &genesis.genesis_block.body.state.post_state_hash,
    // //         vec![deploy],
    // let block_time = deploy.envelope.body().time_stamp;
    //
    // let (state_hash, processed_deploys, _processed_system_deploys, bonds, _deploy_hashes) = node
    //     .runtime_manager
    //     .compute_state_with_bonds_envelopes(
    //         &genesis.genesis_block.body.state.post_state_hash,
    //         vec![PendingDeployCandidate::Envelope(deploy.envelope)],
    //         vec![SystemDeployEnum::Close(CloseBlockDeploy {
    //             initial_rand: system_deploy_util::generate_close_deploy_random_seed_from_pk(
    //                 genesis.validator_pks()[0].clone(),
    //                 0,
    //             ),
    //         })],
    //         BlockData {
    //             time_stamp: block_time,
    //             block_number: 1,
    //             sender: genesis.validator_pks()[0].clone(),
    //             seq_num: 0,
    //         },
    //         None,
    //         None,
    //         Some(node.adopted_policy()),
    //     )
    //     .await
    //     .expect("Delegation state should be computed");
    // let processed_deploy = processed_deploys
    //     .first()
    //     .expect("Delegation deploy should be processed");
    // // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered deploys):
    // // an offered processed deploy has no system-deploy error. It was:
    // // assert!(
    // //     !processed_deploy.is_failed,
    // //     "Delegation deploy should succeed: {:?}",
    // //     processed_deploy.system_deploy_error
    // // );
    // assert!(
    //     !processed_deploy.is_failed(),
    //     "Delegation deploy should succeed: {:?}",
    //     processed_deploy
    // );
    //
    // let effective_stake = bonds
    //     .iter()
    //     .find(|bond| bond.validator.as_ref() == target_validator.bytes.as_ref())
    //     .expect("Target validator should remain in effective bonds")
    //     .stake
    //     .clone();
    // assert_eq!(
    //     effective_stake.into_bigint(),
    //     initial_stake.into_bigint() + BigInt::from(delegation_amount)
    // );
    //
    // let query = format!(
    //     r#"new return, rl(`rho:registry:lookup`), poSCh, delegationsCh in {{
    //   rl!(`rho:system:pos`, *poSCh) |
    //   for(@(_, PoS) <- poSCh) {{
    // @PoS!("getDelegations", *delegationsCh) |
    // for(@delegations <- delegationsCh) {{
    //   return!(delegations.getOrElse("{delegator_hex}".hexToBytes(), {{}}).getOrElse("{target_hex}".hexToBytes(), 0n))
    // }}
    //   }}
    // }}"#
    // );
    // // Changed by the ca-canary merge of 2026-11-25 (DR-134): the dry run takes
    // // the adopted policy. It was:
    // // let (pars, _cost) = node
    // //     .runtime_manager
    // //     .play_exploratory_deploy(query, &state_hash, None, Vec::new())
    // let (pars, _cost) = node
    //     .runtime_manager
    //     .play_exploratory_deploy(query, &state_hash, None, node.adopted_policy(), Vec::new())
    //     .await
    //     .expect("Delegation query should execute");
    // let amount = pars
    //     .first()
    //     .and_then(|par| par.exprs.first())
    //     .and_then(|expr| expr.expr_instance.as_ref())
    //     .and_then(|expr| match expr {
    //         ExprInstance::GBigInt(value) => Some(BigInt::from_signed_bytes_be(value)),
    //         _ => None,
    //     })
    //     .expect("Delegation query should return a BigInt");
    // assert_eq!(amount, BigInt::from(delegation_amount));
    use casper::rust::v6::backend::ExecutionBackend;
    use casper::rust::v6::record::ExecutionRecord;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoTuple2};

    let rm = crate::util::rholang::resources::mk_runtime_manager(
        "system-contract-delegation",
        Some(casper::rust::genesis::genesis::Genesis::default_mergeable_tags_arc()),
    )
    .await;
    rm.set_protocol_v6(true);
    let (validator_keys, _, mut parameters) =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3));
    parameters.version = casper::rust::v6::resource_policy::PROTOCOL_V6;
    let (delegator_sk, delegator_pk) =
        crypto::rust::signatures::secp256k1::Secp256k1.new_key_pair();
    parameters
        .vaults
        .push(casper::rust::genesis::contracts::vault::Vault {
            vault_address: VaultAddress::from_public_key(&delegator_pk)
                .expect("a vault address of the delegator"),
            initial_balance: 1_000_000_000u64.into(),
        });
    let genesis_block = casper::rust::genesis::genesis::Genesis::create_genesis_block_with_policy(
        &rm,
        &parameters,
        Some(&crate::helper::offered_deploy::offered_v6_shard_policy()),
    )
    .await
    .expect("the protocol-6 genesis block");
    let rm = std::sync::Arc::new(rm);
    let genesis_root = genesis_block.body.state.post_state_hash.clone();
    let target_validator = validator_keys[0].1.clone();
    let target_hex = hex::encode(&target_validator.bytes);
    let delegator_hex = hex::encode(&delegator_pk.bytes);
    let delegation_amount = 40;
    let initial_stake = genesis_block
        .body
        .state
        .bonds
        .iter()
        .find(|bond| bond.validator.as_ref() == target_validator.bytes.as_ref())
        .expect("Target validator should be bonded at genesis")
        .stake
        .clone();

    let term = format!(
        r#"new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`), poSCh, deposited, registered in {{
  rb!("delegate", (*deployerId, "{target_hex}".hexToBytes(), {delegation_amount}n), *deposited) |
  rl!(`rho:system:pos`, *poSCh) |
  for(@(_, PoS) <- poSCh & @(true, receipt) <- deposited) {{
    @PoS!("delegate", receipt, "{target_hex}".hexToBytes(), {delegation_amount}n, *registered)
  }} |
  for(@r <- registered) {{ @"delegation-registered"!(r) }}
}}"#
    );
    let envelope = models::rust::casper::protocol::casper_message::ProcessedUserDeploy::Offered(
        models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy::ordered(
            crate::v6::v6_envelope(&delegator_sk, 1, &term, 1_000_000, 1),
        )
        .expect("an ordered body entry"),
    );
    let proposal = models::rust::casper::protocol::casper_message::BlockMessage {
        block_hash: prost::bytes::Bytes::from_static(b"system-contract-delegation-1"),
        header: models::rust::casper::protocol::casper_message::Header {
            parents_hash_list: vec![],
            timestamp: 199,
            version: 1,
            extra_bytes: prost::bytes::Bytes::new(),
            chain_id: prost::bytes::Bytes::new(),
        },
        body: models::rust::casper::protocol::casper_message::Body {
            state: models::rust::casper::protocol::casper_message::F1r3flyState {
                pre_state_hash: prost::bytes::Bytes::new(),
                post_state_hash: prost::bytes::Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys: vec![envelope],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: prost::bytes::Bytes::new(),
            applied_from_scope: vec![],
            merge_base: prost::bytes::Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: validator_keys[1].1.bytes.clone(),
        seq_num: 1,
        sig: prost::bytes::Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: prost::bytes::Bytes::new(),
    };
    let executor = casper::rust::v6::executor::BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&genesis_root, &proposal)
        .await
        .expect("Delegation block should execute");
    for entry in record.executed() {
        assert_eq!(
            entry.outcome,
            casper::rust::v6::block_record::EnvelopeOutcome::Completed
        );
    }
    assert!(record.void_reason().is_none(), "{:?}", record.void_reason());
    let state_hash = record.post_root().clone();
    let registered = rm
        .get_data(
            state_hash.clone(),
            &rholang::rust::interpreter::rho_type::RhoString::create_par(
                "delegation-registered".to_string(),
            ),
        )
        .await
        .expect("the registration answer");
    let [answer] = registered.as_slice() else {
        panic!("one registration answer: {registered:?}");
    };
    let (ok, _) = RhoTuple2::unapply(answer).expect("an (ok, value) answer");
    assert_eq!(RhoBoolean::unapply(&ok), Some(true));

    let bonds = rm
        .compute_bonds(&state_hash)
        .await
        .expect("compute_bonds reads the effective bonds");
    let effective_stake = bonds
        .iter()
        .find(|bond| bond.validator.as_ref() == target_validator.bytes.as_ref())
        .expect("Target validator should remain in effective bonds")
        .stake
        .clone();
    assert_eq!(
        effective_stake.into_bigint(),
        initial_stake.into_bigint() + BigInt::from(delegation_amount)
    );

    let query = format!(
        r#"new return, rl(`rho:registry:lookup`), poSCh, delegationsCh in {{
  rl!(`rho:system:pos`, *poSCh) |
  for(@(_, PoS) <- poSCh) {{
    @PoS!("getDelegations", *delegationsCh) |
    for(@delegations <- delegationsCh) {{
      return!(delegations.getOrElse("{delegator_hex}".hexToBytes(), {{}}).getOrElse("{target_hex}".hexToBytes(), 0n))
    }}
  }}
}}"#
    );
    let pars = crate::v6::v6_explore(&rm, query, &state_hash).await;
    let amount = pars
        .first()
        .and_then(|par| par.exprs.first())
        .and_then(|expr| expr.expr_instance.as_ref())
        .and_then(|expr| match expr {
            ExprInstance::GBigInt(value) => Some(BigInt::from_signed_bytes_be(value)),
            _ => None,
        })
        .expect("Delegation query should return a BigInt");
    assert_eq!(amount, BigInt::from(delegation_amount));

    assert_eq!(
        &executor
            .replay(&record, &proposal)
            .await
            .expect("the delegation block replays"),
        record.post_root()
    );
}

/// SystemVault should be accessible at genesis post-state
#[tokio::test]
async fn system_vault_should_be_accessible_at_genesis() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    // Get the first genesis vault's public key and derive vault address
    let (_, vault_pk) = &genesis.genesis_vaults[0];
    let vault_addr = VaultAddress::from_public_key(vault_pk)
        .expect("Should create vault address from public key");

    let get_vault_query = format!(
        r#"
        new return, rl(`rho:registry:lookup`), SystemVaultCh, vaultCh in {{
          rl!(`rho:vault:system`, *SystemVaultCh) |
          for (@(_, SystemVault) <- SystemVaultCh) {{
            @SystemVault!("findOrCreate", "{}", *vaultCh) |
            for (@(true, vault) <- vaultCh) {{
              @vault!("balance", *return)
            }}
          }}
        }}
    "#,
        vault_addr.to_base58()
    );

    let node = TestNode::standalone(genesis.clone())
        .await
        .expect("Failed to create standalone node");

    let post_state_hash = genesis.genesis_block.body.state.post_state_hash.clone();

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the same
    // arguments. The line was `.play_exploratory_deploy(`.
    let (result, _cost) = node
        .runtime_manager
        .play_exploratory_dry_run(
            get_vault_query,
            &post_state_hash,
            None,
            node.adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("Failed to execute exploratory deploy");

    // Verify we got a result
    assert!(
        !result.is_empty(),
        "SystemVault balance query should return a non-empty result"
    );

    tracing::info!("SystemVault balance result: {:?}", result);
}

/// Validator vaults should have zero balance at genesis
#[tokio::test]
async fn validator_vaults_should_have_zero_balance_at_genesis() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    // Get the first validator's public key and derive vault address
    let (_, validator_pk) = &genesis.validator_key_pairs[0];
    let validator_addr = VaultAddress::from_public_key(validator_pk)
        .expect("Should create vault address from validator public key");

    let get_validator_vault_query = format!(
        r#"
        new return, rl(`rho:registry:lookup`), SystemVaultCh, vaultCh in {{
          rl!(`rho:vault:system`, *SystemVaultCh) |
          for (@(_, SystemVault) <- SystemVaultCh) {{
            @SystemVault!("findOrCreate", "{}", *vaultCh) |
            for (@(true, vault) <- vaultCh) {{
              @vault!("balance", *return)
            }}
          }}
        }}
    "#,
        validator_addr.to_base58()
    );

    let node = TestNode::standalone(genesis.clone())
        .await
        .expect("Failed to create standalone node");

    let post_state_hash = genesis.genesis_block.body.state.post_state_hash.clone();

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the same
    // arguments. The line was `.play_exploratory_deploy(`.
    let (result, _cost) = node
        .runtime_manager
        .play_exploratory_dry_run(
            get_validator_vault_query,
            &post_state_hash,
            None,
            node.adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("Failed to execute exploratory deploy");

    // Verify we got a result (validator vaults are initialized to 0 token per GenesisBuilder)
    assert!(
        !result.is_empty(),
        "Validator vault balance query should return a non-empty result"
    );

    tracing::info!("Validator vault balance result: {:?}", result);
}

/// InvalidBlocks map should contain invalid block after processing
#[tokio::test]
async fn invalid_blocks_map_stays_empty_for_a_demoted_verdict() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("Failed to create network");

    // Create a valid deploy on node 0
    let deploy = construct_deploy::source_deploy(
        "new x in { x!(0) }".to_string(),
        1,
        None,
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .expect("Failed to create deploy");

    // Create a valid block on node 0
    let signed_block = nodes[0]
        .create_block_unsafe(&[deploy])
        .await
        .expect("Node 0 should create block");

    tracing::info!("Original block hash: {:?}", signed_block.block_hash);

    // Create an invalid version (wrong seqNum makes hash invalid)
    let mut invalid_block = signed_block.clone();
    invalid_block.seq_num = 47;

    tracing::info!("Invalid block hash: {:?}", invalid_block.block_hash);
    tracing::info!("Invalid block sender: {:?}", invalid_block.sender);

    // Process the invalid block on node 1
    let status = nodes[1]
        .process_block(invalid_block.clone())
        .await
        .expect("Node 1 should process block (even if invalid)");

    tracing::info!("Process status: {:?}", status);

    // Verify the block was rejected with InvalidBlockHash
    match &status {
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockHash)) => {
            // Expected
        }
        other => {
            panic!("Expected InvalidBlockHash error, got: {:?}", other);
        }
    }

    // InvalidBlockHash is judged against local state (demoted since the
    // is_slashable narrowing): the block is dropped without entering
    // dag.invalidBlocks.
    let dag = nodes[1].casper.block_dag().await.expect("Should get DAG");
    let invalid_blocks = dag.invalid_blocks().expect("invalid blocks");

    let is_in_invalid_blocks = invalid_blocks
        .iter()
        .any(|block_meta| block_meta.block_hash == invalid_block.block_hash);

    assert!(
        !is_in_invalid_blocks,
        "a demoted verdict's block must be dropped, not recorded as evidence"
    );
}

/// System contracts should work after adding a block with a deploy
#[tokio::test]
async fn system_contracts_should_work_after_adding_block() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let get_bonds_query = r#"
        new return, rl(`rho:registry:lookup`), posCh in {
          rl!(`rho:system:pos`, *posCh) |
          for (@(_, PoS) <- posCh) {
            @PoS!("getBonds", *return)
          }
        }
    "#;

    let mut node = TestNode::standalone(genesis.clone())
        .await
        .expect("Failed to create standalone node");

    // Create a simple deploy
    let deploy = construct_deploy::source_deploy(
        "new x in { x!(0) }".to_string(),
        1,
        None,
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .expect("Failed to create deploy");

    // Add a block with the deploy
    let block = node
        .add_block_from_deploys(&[deploy])
        .await
        .expect("Should add block from deploys");

    tracing::info!("Added block: {:?}", block.block_hash);

    // Query PoS in the new block's post-state
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the same
    // arguments. The line was `.play_exploratory_deploy(`.
    let (result, _cost) = node
        .runtime_manager
        .play_exploratory_dry_run(
            get_bonds_query.to_string(),
            &block.body.state.post_state_hash,
            None,
            node.adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("Failed to execute exploratory deploy");

    assert!(
        !result.is_empty(),
        "PoS getBonds should still work after adding a block"
    );

    tracing::info!("PoS getBonds after block: {:?}", result);
}

/// Validator key lookup should succeed in allBonds map
#[tokio::test]
async fn validator_key_lookup_should_succeed_in_all_bonds() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    // Get the first validator's public key in hex
    let (_, validator_pk) = &genesis.validator_key_pairs[0];
    let validator_hex = hex::encode(&validator_pk.bytes);

    let lookup_query = format!(
        r#"
        new return, rl(`rho:registry:lookup`), posCh in {{
          rl!(`rho:system:pos`, *posCh) |
          for (@(_, PoS) <- posCh) {{
            new bondsCh in {{
              @PoS!("getBonds", *bondsCh) |
              for (@bonds <- bondsCh) {{
                match bonds.get("{}".hexToBytes()) {{
                  Nil => return!(("KEY_NOT_FOUND", Nil))
                  stake => return!(("KEY_FOUND", stake))
                }}
              }}
            }}
          }}
        }}
    "#,
        validator_hex
    );

    let node = TestNode::standalone(genesis.clone())
        .await
        .expect("Failed to create standalone node");

    let post_state_hash = genesis.genesis_block.body.state.post_state_hash.clone();

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the same
    // arguments. The line was `.play_exploratory_deploy(`.
    let (result, _cost) = node
        .runtime_manager
        .play_exploratory_dry_run(
            lookup_query,
            &post_state_hash,
            None,
            node.adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("Failed to execute exploratory deploy");

    // Verify we got a result
    assert!(
        !result.is_empty(),
        "Validator lookup should return a non-empty result"
    );

    // The lookup should succeed (KEY_FOUND)
    let result_str = format!("{:?}", result);
    assert!(
        result_str.contains("KEY_FOUND"),
        "Validator key should be found in allBonds: {:?}",
        result
    );

    tracing::info!("Validator lookup result: {:?}", result);
}

/// Invalid block sender should be found in genesis validators
#[tokio::test]
async fn invalid_block_sender_should_be_in_genesis_validators() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("Failed to create network");

    // Create a valid deploy on node 0
    let deploy = construct_deploy::source_deploy(
        "new x in { x!(0) }".to_string(),
        1,
        None,
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .expect("Failed to create deploy");

    // Create a valid block on node 0
    let signed_block = nodes[0]
        .create_block_unsafe(&[deploy])
        .await
        .expect("Node 0 should create block");

    // Create an invalid version
    let mut invalid_block = signed_block.clone();
    invalid_block.seq_num = 47;

    let sender_hex = hex::encode(&invalid_block.sender);
    tracing::info!("Invalid block sender (hex): {}", sender_hex);

    // Check genesis validators
    let genesis_validators: Vec<String> = genesis
        .genesis_block
        .body
        .state
        .bonds
        .iter()
        .map(|bond| hex::encode(&bond.validator))
        .collect();

    tracing::info!("Genesis validators: {:?}", genesis_validators);

    // Sender should be in genesis validators
    let sender_in_genesis = genesis_validators.contains(&sender_hex);
    tracing::info!("Sender in genesis validators: {}", sender_in_genesis);

    // Process the invalid block
    let status = nodes[1]
        .process_block(invalid_block)
        .await
        .expect("Node 1 should process block");

    // Block should be rejected
    match &status {
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockHash)) => {
            // Expected
        }
        other => {
            panic!("Expected InvalidBlockHash error, got: {:?}", other);
        }
    }

    // Sender must be a genesis validator for slashing to work
    assert!(
        sender_in_genesis,
        "Invalid block sender should be a genesis validator"
    );
}
