// Added by DR-134 (DR-71 verification obligations): the exploratory estimate is
// a native unfunded dry run. It equals the measured phlo of the same term
// executed as a funded offer of the same key at the same root, and it leaves
// the root unchanged.

use std::time::{SystemTime, UNIX_EPOCH};

use casper::rust::api::block_api::BlockAPI;
// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F32): the phlo limit
// of the dry run, which the funded offer signs.
use casper::rust::util::rholang::runtime_manager::ExploratoryDeployConfig;
// Added by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10): the record of
// the offer's block and the receipt route of protocol 6.
use casper::rust::v6::receipt::OfferedStatus;
use casper::rust::v6::record::ExecutionRecord;
use rspace_plus_plus::rspace::history::Either;

// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F32): the offer
// signs the limit of the dry run (`owner_offer_limited`). It was:
// use crate::helper::offered_deploy::owner_direct_offer;
use crate::helper::offered_deploy::{owner_offer_limited, TEST_SHARD};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const TERM: &str = r#"new x, out in { x!(1) | for (@v <- x) { out!(v) | @"dry_run_out"!(v) } }"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_dry_run_estimate_equals_the_measured_phlo_of_the_funded_offer() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; plan section 7, risk R3): the
    // engine fixes the record of a block only after a finalizing stake orders the block, so the one
    // node of the network is the only validator of the genesis. It was:
    // git show 14b867d52:casper/tests/evaluation_scopes/exploratory_dry_run_spec.rs | sed -n '19,22p'
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("the protocol-6 genesis builds");
    let mut nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, None)
        .await
        .expect("a one-validator network");
    let policy = nodes[0]
        .casper
        .adopted_resource_policy
        .clone()
        .expect("the offered genesis has an adopted policy");
    let root = genesis.genesis_block.body.state.post_state_hash.clone();
    let owner = genesis.genesis_vaults[0].clone();

    let (_, estimate) = nodes[0]
        .runtime_manager
        .play_exploratory_dry_run(
            TERM.to_string(),
            &root,
            Some(owner.1.clone()),
            &policy,
            Vec::new(),
        )
        .await
        .expect("the dry run measures the term");
    assert!(estimate > 0, "the term communicates and introduces data");
    let (_, again) = nodes[0]
        .runtime_manager
        .play_exploratory_dry_run(
            TERM.to_string(),
            &root,
            Some(owner.1.clone()),
            &policy,
            Vec::new(),
        )
        .await
        .expect("a second dry run at the same root");
    assert_eq!(again, estimate, "the dry run leaves the root unchanged");

    let time_stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64;
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F32): the offer
    // signs the phlo limit of the dry run, the exploratory limit of the test runtime manager
    // (`ExploratoryDeployConfig::for_tests`, 5,000,000). An implicit seal of a run takes the signed
    // limit of its deployment (owner_funding.rs `implicit_firing_limit`, DR-140 item 4), and a cost
    // region that the run stores holds it as a varint (`CostRegion.firing_limit`), so the stored
    // bytes of a run depend on the encoded length of its signed limit. The offer's default limit,
    // 1,000,000 (`OFFER_PHLO_LIMIT`), encodes in one byte less than 5,000,000, and the receipt was 5
    // phlo below the estimate. It was:
    // let offer = owner_direct_offer(&owner, time_stamp, TERM.to_string());
    let offer = owner_offer_limited(
        &owner,
        time_stamp,
        TERM.to_string(),
        0,
        TEST_SHARD.to_string(),
        u64::try_from(ExploratoryDeployConfig::for_tests().phlo_limit)
            .expect("the exploratory limit of the tests is positive"),
    );
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer.clone(), &None, false, "root")
        .await
        .expect("the offer is admitted");
    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("the offer's block is created");
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; plan section 7, risk R3): the
    // record of a protocol-6 block holds the root where its offers ran, so the check reads the
    // record below. It was:
    // git show 14b867d52:casper/tests/evaluation_scopes/exploratory_dry_run_spec.rs | sed -n '71,74p'
    assert!(matches!(
        nodes[0]
            .process_block(block.clone())
            .await
            .expect("the block is processed"),
        Either::Right(_)
    ));
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; plan
    // section 7, risk R3): the engine runs the offer after the linearizer orders its block. The
    // record of the block shows the root where the offer ran, and the receipt of protocol 6 gives
    // its phlo for COMMs and stored bytes. The wallet settlement receipt retires. It was:
    // git show 14b867d52:casper/tests/evaluation_scopes/exploratory_dry_run_spec.rs | sed -n '82,90p'
    let record = crate::helper::v6_network::records_of(&mut nodes, &block.block_hash)
        .await
        .into_iter()
        .next()
        .expect("the node holds the record of the offer's block");
    assert_eq!(
        record.pre_root(),
        &root,
        "the funded offer runs at the dry run's root"
    );
    let receipt = match BlockAPI::offered_status(&nodes[0].engine_cell, &offer.deploy_id)
        .await
        .expect("the receipt query runs")
    {
        OfferedStatus::Executed(receipt) => receipt,
        other => panic!("the node holds the offer's receipt, found {other:?}"),
    };
    assert_eq!(
        receipt.comm_phlo.saturating_add(receipt.compute_phlo),
        estimate,
        "the estimate equals the funded offer's measured phlo"
    );
}
