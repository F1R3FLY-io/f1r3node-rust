use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::conservation::{check_at, AuditSchedule, Conservation, WalletIndex};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::util::vault_address::VaultAddress;

use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    Party { sk, pk }
}

fn owner(p: &Party) -> WalletOwner { WalletOwner::from_public_key(&p.pk).unwrap() }

async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, BlockMessage) {
    let rm = mk_runtime_manager(
        "v6-conservation",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V7;
    genesis.vaults = funded
        .iter()
        .map(|(p, balance)| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: shared::rust::token_amount::TokenAmount::new((*balance).into())
                .unwrap(),
        })
        .collect();
    let block = Genesis::create_genesis_block_with_policy(
        &rm,
        &genesis,
        Some(&ShardResourcePolicy::default()),
    )
    .await
    .unwrap();
    (Arc::new(rm), block)
}

fn block(proposer: &Party, deploys: Vec<ProcessedDeploy>, number: i64) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from(format!("v6-conservation-{number}").into_bytes()),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: number,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

fn transfer(from: &Party, to: &Party, amount: u64) -> ProcessedDeploy {
    let address = VaultAddress::from_public_key(&to.pk).unwrap().to_base58();
    let term = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{
             w!("transfer", (*d, "{address}", {amount}), "out")
           }}"#
    );
    deploy(from, term, 1)
}

fn deploy(from: &Party, term: String, timestamp: i64) -> ProcessedDeploy {
    deploy_with_phlo_limit(from, term, timestamp, 1_000)
}

fn deploy_with_phlo_limit(
    from: &Party,
    term: String,
    timestamp: i64,
    phlo_limit: i64,
) -> ProcessedDeploy {
    ProcessedDeploy::empty(
        construct_deploy::source_deploy(
            term,
            timestamp,
            Some(phlo_limit),
            Some(2.into()),
            Some(from.sk.clone()),
            None,
            Some("root".to_string()),
        )
        .unwrap(),
    )
}

fn rev(
    audits: &[casper::rust::v6::conservation::KindAudit],
) -> &casper::rust::v6::conservation::KindAudit {
    audits
        .iter()
        .find(|a| a.kind == TokenKind::rev())
        .expect("REV is always audited")
}

#[tokio::test]
async fn canonical_reports_preserve_native_calls_results_and_delayed_continuations() {
    use casper::rust::v6::record::ExecutionRecord;
    use rholang::rust::interpreter::rho_type::{RhoString, RhoTuple2};
    use rholang::rust::interpreter::system_processes::FixedChannels;
    use rspace_plus_plus::rspace::reporting_rspace::{ReportPhase, ReportingEvent};

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let executor = BlockExecutor::new(rm.clone(), 2);
    let mut root = genesis.body.state.post_state_hash.clone();
    for (number, amount, success) in [(1, 600, true), (2, 1_000_000, false)] {
        let b = block(&proposer, vec![transfer(&alice, &bob, amount)], number);
        let record = executor.execute(&root, &b).await.unwrap();
        let before = casper::rust::v6::genesis_wallets::read_wallet_balance(
            &rm,
            record.post_root(),
            &owner(&bob),
        )
        .await
        .unwrap();
        let mut previous = None;
        for _ in 0..2 {
            let report = BlockExecutor::report(rm.clone(), &record, &b, &Default::default())
                .await
                .unwrap();
            let deploy = &report.deploy_report_result[0];
            assert!(!deploy.processed_deploy.is_failed);
            let events: Vec<_> = deploy
                .events
                .iter()
                .flat_map(|batch| {
                    assert_eq!(batch.phase, ReportPhase::User);
                    &batch.events
                })
                .collect();
            let calls: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    ReportingEvent::ReportingComm(comm)
                        if comm.consume.channels == vec![FixedChannels::rev_wallet()] =>
                    {
                        Some(&comm.produces[0].data.pars)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(calls.len(), 1);
            assert_eq!(
                RhoString::unapply(&calls[0][0]).as_deref(),
                Some("transfer")
            );
            let Some(models::rhoapi::expr::ExprInstance::ETupleBody(arguments)) =
                &calls[0][1].exprs[0].expr_instance
            else {
                panic!("native transfer arguments must be retained")
            };
            assert_eq!(arguments.ps.len(), 3);
            assert_eq!(
                rholang::rust::interpreter::rho_type::RhoDeployerId::unapply(&arguments.ps[0]),
                Some(alice.pk.bytes.to_vec())
            );
            assert_eq!(
                RhoString::unapply(&arguments.ps[1]),
                Some(VaultAddress::from_public_key(&bob.pk).unwrap().to_base58())
            );
            assert_eq!(
                rholang::rust::interpreter::rho_type::RhoNumber::unapply(&arguments.ps[2]),
                Some(amount as i64)
            );
            let returned: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    ReportingEvent::ReportingProduce(produce) if produce.channel == calls[0][2] => {
                        Some(&produce.data.pars)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(returned.len(), 1);
            let (result, _) = RhoTuple2::unapply(&returned[0][0]).unwrap();
            assert_eq!(
                rholang::rust::interpreter::rho_type::RhoBoolean::unapply(&result),
                Some(success)
            );
            if let Some(prior) = previous {
                assert_eq!(deploy.events, prior);
            }
            previous = Some(deploy.events.clone());
        }
        assert_eq!(
            casper::rust::v6::genesis_wallets::read_wallet_balance(
                &rm,
                record.post_root(),
                &owner(&bob),
            )
            .await
            .unwrap(),
            before
        );
        root = record.post_root().clone();
    }

    let address = VaultAddress::from_public_key(&bob.pk).unwrap().to_base58();
    let term = format!(
        r#"new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{
        w!("transfer", (*d, "{address}", 7), "later") |
        for (_ <- @"release"; result <- @"later") {{ @"finished"!(*result) }}
    }}"#
    );
    let start = block(
        &proposer,
        vec![deploy_with_phlo_limit(&alice, term, 3, 10_000)],
        3,
    );
    let record = executor.execute(&root, &start).await.unwrap();
    let start_report = BlockExecutor::report(rm.clone(), &record, &start, &Default::default())
        .await
        .unwrap();
    assert!(
        !start_report.deploy_report_result[0]
            .processed_deploy
            .is_failed,
        "delayed continuation outcome={:?}, compute_phlo={}, void={:?}",
        record.executed()[0].outcome,
        record.executed()[0].compute_phlo,
        record.void_reason(),
    );
    let finish = block(
        &proposer,
        vec![deploy(&alice, "@\"release\"!(Nil)".into(), 4)],
        4,
    );
    let finished = executor.execute(record.post_root(), &finish).await.unwrap();
    let report = BlockExecutor::report(rm.clone(), &finished, &finish, &Default::default())
        .await
        .unwrap();
    assert!(report.deploy_report_result[0].events.iter().flat_map(|batch| &batch.events)
        .any(|event| matches!(event, ReportingEvent::ReportingComm(comm)
            if comm.consume.channels.iter().any(|channel| RhoString::unapply(channel).as_deref() == Some("later")))));
    assert!(!rm
        .get_data(
            record.post_root().clone(),
            &RhoString::create_par("later".into())
        )
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn the_genesis_index_accounts_for_the_whole_supply() {
    let (alice, bob) = (party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000), (&bob, 7)]).await;
    let index = WalletIndex::from_genesis(&genesis);
    assert!(index
        .wallets(&TokenKind::rev())
        .any(|w| *w == wallet_channel_id(&owner(&alice))));
    let audits = check_at(&rm, &genesis.body.state.post_state_hash, &index)
        .await
        .unwrap();
    let rev = rev(&audits);
    assert!(rev.minted > 100_007);
    assert!(rev.conserved(), "{rev:?}");
}

#[tokio::test]
async fn late_restore_recovers_canonical_execution_and_priors_without_moving_the_lfb() {
    use block_storage::rust::dag::block_dag_key_value_storage::{
        BlockDagKeyValueStorage, InsertMode,
    };
    use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::v6::body::{Attestation, V6Body, V6Records};
    use casper::rust::v6::genesis_wallets::read_wallet_balance;
    use casper::rust::v6::record::{ExecutionRecord, Prior, PriorStatus};
    use casper::rust::v6::V6Engine;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    fn ordered(
        block: &mut BlockMessage,
        parent: &BlockMessage,
        checkpoint: Attestation,
        records: &[casper::rust::v6::block_record::BlockRecord],
    ) {
        block.block_hash = Bytes::from(vec![block.body.state.block_number as u8; 32]);
        block.header.version = PROTOCOL_V7;
        block.header.parents_hash_list = vec![parent.block_hash.clone()];
        block.seq_num = block.body.state.block_number as i32;
        block.body.merge_base = parent.block_hash.clone();
        block.body.state.bonds = parent.body.state.bonds.clone();
        block.body.state.pre_state_hash = checkpoint.root.clone();
        block.body.state.post_state_hash = checkpoint.root.clone();
        block.body.v6 = Some(V6Body::with_records(checkpoint, records));
    }

    let (alice, bob, proposer) = (party(), party(), party());
    let (established, genesis) = shard(&[(&alice, 100_000)]).await;
    let executor = BlockExecutor::new(established.clone(), 2);
    let at_genesis = Attestation {
        block_hash: genesis.block_hash.clone(),
        root: genesis.body.state.post_state_hash.clone(),
    };
    let initial = transfer(&alice, &bob, 600);
    let mut first = block(&proposer, vec![initial.clone()], 1);
    ordered(&mut first, &genesis, at_genesis.clone(), &[]);
    let first_record = executor.execute(&at_genesis.root, &first).await.unwrap();
    let checkpoint = Attestation {
        block_hash: first.block_hash.clone(),
        root: first_record.post_root().clone(),
    };
    let mut approved = block(
        &proposer,
        vec![initial.clone(), transfer(&alice, &bob, 100)],
        2,
    );
    ordered(
        &mut approved,
        &first,
        checkpoint.clone(),
        std::slice::from_ref(&first_record),
    );
    let prior = Prior::from([(initial.deploy.sig.clone(), PriorStatus::Included)]);
    let approved_record = executor
        .execute_after(&checkpoint.root, &approved, &prior)
        .await
        .unwrap();
    assert_ne!(
        approved_record.post_root(),
        &approved.body.state.post_state_hash
    );

    let mut manager = InMemoryStoreManager::new();
    let storage = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
    let blocks = KeyValueBlockStore::create_from_kvm(&mut manager)
        .await
        .unwrap();
    let deploys = Arc::new(KeyValueDeployStorage::new(&mut manager).await.unwrap());
    for b in [&genesis, &first, &approved] {
        blocks.put(b.block_hash.clone(), b).unwrap();
        storage
            .insert(
                b,
                if b == &genesis {
                    InsertMode::Approved
                } else {
                    InsertMode::Normal
                },
            )
            .unwrap();
    }
    storage
        .record_directly_finalized(approved.block_hash.clone(), 1.0, |_| async { Ok(()) })
        .await
        .unwrap();
    let floor = storage.get_representation().unwrap().last_finalized_block();
    let order = storage.order_floor().unwrap();
    let joiner = Arc::new(
        mk_runtime_manager(
            "v6-late-restore",
            Some(Genesis::default_mergeable_tags_arc()),
        )
        .await,
    );
    let open = |anchor: &BlockMessage| {
        V6Engine::new(
            anchor,
            joiner.clone(),
            blocks.clone(),
            storage.clone(),
            deploys.clone(),
            32,
            8,
            ShardResourcePolicy::default(),
            1,
            1,
            50,
        )
    };
    let restored = open(&approved).unwrap();
    assert_eq!(restored.attestation(), at_genesis);
    restored.restore_approved(&genesis, &joiner).await.unwrap();
    assert_eq!(restored.executed(&approved.block_hash), None);
    restored.restore_approved(&approved, &joiner).await.unwrap();
    assert_eq!(
        restored.executed(&first.block_hash),
        Some(checkpoint.root.clone())
    );
    assert_eq!(restored.executed(&approved.block_hash), None);
    assert_eq!(
        read_wallet_balance(&joiner, &checkpoint.root, &owner(&bob))
            .await
            .unwrap(),
        600
    );
    assert_eq!(
        storage.get_representation().unwrap().last_finalized_block(),
        floor
    );
    assert_eq!(storage.order_floor().unwrap(), order);

    let mut wrong = approved.clone();
    let wrong_root = genesis.body.state.post_state_hash.clone();
    wrong.body.state.pre_state_hash = wrong_root.clone();
    wrong.body.state.post_state_hash = wrong_root.clone();
    wrong
        .body
        .v6
        .as_mut()
        .unwrap()
        .attestation
        .as_mut()
        .unwrap()
        .root = wrong_root;
    assert!(restored
        .restore_approved(&wrong, &joiner)
        .await
        .unwrap_err()
        .to_string()
        .contains("disagrees"));

    drop(restored);
    let resumed = open(&approved).unwrap();
    resumed.restore_approved(&approved, &joiner).await.unwrap();
    assert_eq!(resumed.canonical_len(), 2);
    let mut next = block(&proposer, vec![], 3);
    ordered(
        &mut next,
        &approved,
        checkpoint.clone(),
        std::slice::from_ref(&approved_record),
    );
    blocks.put(next.block_hash.clone(), &next).unwrap();
    storage.insert(&next, InsertMode::Normal).unwrap();
    storage
        .commit_order(next.block_hash.clone(), |_, _| Ok(()))
        .unwrap();
    for _ in 0..16 {
        if resumed.executed(&approved.block_hash).is_some() {
            break;
        }
        assert!(resumed.tick().await.unwrap());
    }
    assert_eq!(
        resumed.executed(&approved.block_hash).as_ref(),
        Some(approved_record.post_root())
    );
    assert_eq!(
        read_wallet_balance(&joiner, approved_record.post_root(), &owner(&bob))
            .await
            .unwrap(),
        700
    );
    let (_, restored_prior) = resumed.report_context(&approved).unwrap().unwrap();
    assert_eq!(restored_prior, prior);
    let report =
        BlockExecutor::report(joiner.clone(), &approved_record, &approved, &restored_prior)
            .await
            .unwrap();
    assert!(report.deploy_report_result[0].processed_deploy.is_failed);
    assert!(!report.deploy_report_result[1].processed_deploy.is_failed);
    assert!(resumed.evidence().is_empty());
    assert!(blocks.remove_if_matches(&genesis).unwrap());
    let pruned_restart = open(&approved).unwrap();
    pruned_restart
        .restore_approved(&approved, &joiner)
        .await
        .unwrap();
    assert_eq!(pruned_restart.canonical_len(), resumed.canonical_len());
    assert_eq!(
        pruned_restart.conservation().unwrap().index(),
        resumed.conservation().unwrap().index()
    );

    let mut missing_manager = InMemoryStoreManager::new();
    let missing_storage = BlockDagKeyValueStorage::new(&mut missing_manager)
        .await
        .unwrap();
    missing_storage
        .record_genesis_hash(genesis.block_hash.clone())
        .unwrap();
    let missing_blocks = KeyValueBlockStore::create_from_kvm(&mut missing_manager)
        .await
        .unwrap();
    let missing_deploys = Arc::new(
        KeyValueDeployStorage::new(&mut missing_manager)
            .await
            .unwrap(),
    );
    let missing = V6Engine::new(
        &approved,
        joiner,
        missing_blocks,
        missing_storage.clone(),
        missing_deploys,
        32,
        8,
        ShardResourcePolicy::default(),
        1,
        1,
        50,
    );
    assert!(missing
        .err()
        .unwrap()
        .to_string()
        .contains("requires the genesis body"));
    assert!(casper::rust::v6::store::LmdbRecordStore::<casper::rust::v6::block_record::BlockRecord>::stored_anchor(
        missing_storage.v6_executor_state().as_ref()).unwrap().is_none());
}

#[tokio::test]
async fn an_index_that_misses_a_funded_wallet_fails_the_audit() {
    let alice = party();
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let full = WalletIndex::from_genesis(&genesis);
    let mut partial = WalletIndex::default();
    for wallet in full.wallets(&TokenKind::rev()) {
        if *wallet != wallet_channel_id(&owner(&alice)) {
            partial.insert(TokenKind::rev(), wallet.clone());
        }
    }
    let audits = check_at(&rm, &genesis.body.state.post_state_hash, &partial)
        .await
        .unwrap();
    assert!(!rev(&audits).conserved());
}

#[tokio::test]
async fn play_and_replay_audit_on_schedule_and_index_the_new_wallets() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let pre = genesis.body.state.post_state_hash.clone();
    let conservation = Conservation::new(
        AuditSchedule { interval: 1 },
        WalletIndex::from_genesis(&genesis),
    );
    let executor = BlockExecutor::new(rm.clone(), 2).with_conservation(conservation.clone());
    let b = block(&proposer, vec![transfer(&alice, &bob, 600)], 1);

    let record = executor
        .execute(&pre, &b)
        .await
        .expect("the block executes");
    let settlement = record.settlement().expect("a settlement");
    assert!(settlement.debited() > 0, "the transfer is charged");
    let (number, audits) = conservation.last().expect("the audit ran in play");
    assert_eq!(number, 1);
    assert!(rev(&audits).conserved(), "{:?}", rev(&audits));
    assert_eq!(conservation.failures(), 0);
    let index = conservation.index();
    for wallet in [
        wallet_channel_id(&owner(&bob)),
        wallet_channel_id(&owner(&proposer)),
    ] {
        assert!(index.wallets(&TokenKind::rev()).any(|w| *w == wallet));
    }

    let replayer = Conservation::new(
        AuditSchedule { interval: 1 },
        WalletIndex::from_genesis(&genesis),
    );
    let post = BlockExecutor::new(rm.clone(), 2)
        .with_conservation(replayer.clone())
        .replay(&record, &b)
        .await
        .expect("the block replays");
    assert_eq!(
        &post,
        casper::rust::v6::record::ExecutionRecord::post_root(&record)
    );
    let (number, audits) = replayer.last().expect("the audit ran in replay");
    assert_eq!(number, 1);
    assert!(rev(&audits).conserved());
    assert_eq!(replayer.failures(), 0);
}

#[tokio::test]
async fn an_off_schedule_block_is_not_audited() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let conservation = Conservation::new(
        AuditSchedule { interval: 4 },
        WalletIndex::from_genesis(&genesis),
    );
    BlockExecutor::new(rm.clone(), 2)
        .with_conservation(conservation.clone())
        .execute(
            &genesis.body.state.post_state_hash,
            &block(&proposer, vec![], 3),
        )
        .await
        .expect("the block executes");
    assert!(conservation.last().is_none());
    assert!(conservation
        .index()
        .wallets(&TokenKind::rev())
        .any(|w| *w == wallet_channel_id(&owner(&proposer))));
}

#[tokio::test]
async fn a_minted_kind_is_audited_against_its_mints() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let conservation = Conservation::new(
        AuditSchedule { interval: 1 },
        WalletIndex::from_genesis(&genesis),
    );
    let executor = BlockExecutor::new(rm.clone(), 2).with_conservation(conservation.clone());
    let mint = r#"new k, d(`rho:system:deployerId`) in {
        {% d :: d :: d :: () %}[k] | @"pub"!(bundle0{*k})
    }"#;
    let first = block(&proposer, vec![deploy(&alice, mint.to_string(), 1)], 1);
    let minted = executor
        .execute(&genesis.body.state.post_state_hash, &first)
        .await
        .expect("the mint executes");
    let give = r#"new slot in {
        for (kind <<- @"pub") { {% slot :: slot :: () %}[kind] } | @"slot"!(*slot)
    }"#;
    let second = block(&proposer, vec![deploy(&alice, give.to_string(), 2)], 2);
    executor
        .execute(
            casper::rust::v6::record::ExecutionRecord::post_root(&minted),
            &second,
        )
        .await
        .expect("the transfer executes");

    let (number, audits) = conservation.last().expect("the audit ran");
    assert_eq!(number, 2);
    assert_eq!(conservation.failures(), 0);
    assert!(rev(&audits).conserved());
    let [kind] = audits
        .iter()
        .filter(|a| !a.kind.is_rev())
        .collect::<Vec<_>>()[..]
    else {
        panic!("one issued kind: {audits:?}");
    };
    assert_eq!(kind.minted, 3);
    assert_eq!(kind.held, 3);
    assert_eq!(kind.wallets, 2);
    assert!(kind.conserved());
}

async fn memory_store() -> Arc<dyn shared::rust::store::key_value_store::KeyValueStore> {
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager::new()
        .store("v6-executor-state".to_string())
        .await
        .unwrap()
}

#[tokio::test]
async fn replaying_a_minting_block_counts_its_mints_once() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let conservation = Conservation::new(
        AuditSchedule { interval: 1 },
        WalletIndex::from_genesis(&genesis),
    );
    let executor = BlockExecutor::new(rm.clone(), 2).with_conservation(conservation.clone());
    let mint = r#"new k, d(`rho:system:deployerId`) in { {% d :: d :: d :: () %}[k] }"#;
    let first = block(&proposer, vec![deploy(&alice, mint.to_string(), 1)], 1);
    let record = executor
        .execute(&genesis.body.state.post_state_hash, &first)
        .await
        .expect("the mint executes");
    executor
        .replay(&record, &first)
        .await
        .expect("the mint replays");
    let (_, audits) = conservation.last().expect("the audit ran");
    let kind = audits
        .iter()
        .find(|a| !a.kind.is_rev())
        .expect("the minted kind is audited");
    assert_eq!(kind.minted, 3);
    assert!(kind.conserved(), "{kind:?}");
    assert_eq!(conservation.failures(), 0);
}

#[tokio::test]
async fn the_wallet_index_survives_a_restart() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    let store = memory_store().await;
    let schedule = AuditSchedule { interval: 1 };
    let conservation = Conservation::open(schedule, &genesis, store.clone()).unwrap();
    let executor = BlockExecutor::new(rm.clone(), 2).with_conservation(conservation.clone());
    let paid = block(&proposer, vec![transfer(&alice, &bob, 700)], 1);
    executor
        .execute(&genesis.body.state.post_state_hash, &paid)
        .await
        .expect("the transfer executes");
    let bob_wallet = wallet_channel_id(&owner(&bob));
    assert!(conservation
        .index()
        .wallets(&TokenKind::rev())
        .any(|w| *w == bob_wallet));

    let reopened = Conservation::open(schedule, &genesis, store).unwrap();
    assert_eq!(reopened.index(), {
        let mut index = conservation.index();
        index.take_fresh();
        index
    });
    assert!(reopened
        .index()
        .wallets(&TokenKind::rev())
        .any(|w| *w == bob_wallet));
    let fresh = Conservation::open(schedule, &genesis, memory_store().await).unwrap();
    assert!(!fresh
        .index()
        .wallets(&TokenKind::rev())
        .any(|w| *w == bob_wallet));
}

#[tokio::test]
#[ignore = "measurement: the audit's cost by index size"]
async fn audit_time_by_index_size() {
    let alice = party();
    let (rm, genesis) = shard(&[(&alice, 100_000)]).await;
    for size in [100usize, 1_000, 10_000] {
        let mut index = WalletIndex::from_genesis(&genesis);
        for i in 0..size {
            index.insert(TokenKind::rev(), (i as u64).to_be_bytes().repeat(4));
        }
        let started = std::time::Instant::now();
        let audits = check_at(&rm, &genesis.body.state.post_state_hash, &index)
            .await
            .unwrap();
        println!(
            "wallets={} audit={:?}",
            index.len(&TokenKind::rev()),
            started.elapsed()
        );
        assert!(rev(&audits).conserved());
    }
}
