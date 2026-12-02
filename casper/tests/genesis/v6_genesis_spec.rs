use casper::rust::errors::CasperError;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::costacc::offered_only::PROTOCOL_6_GENESIS_REQUIRED;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::genesis_policy::read_genesis_policy;
use casper::rust::v6::resource_policy::{ShardGenesisPolicy, ShardResourcePolicy, PROTOCOL_V6};

use crate::helper::offered_deploy::offered_v6_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

fn parameters(version: i64) -> Genesis {
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = version;
    genesis
}

async fn runtime_manager() -> RuntimeManager {
    mk_runtime_manager("v6-genesis", Some(Genesis::default_mergeable_tags_arc())).await
}

// Changed by the ca-canary merge of 2026-11-25 (row F2(a)): a protocol-6
// genesis holds the composite policy, these caps with the offered schedule.
// It was:
// fn policy() -> ShardResourcePolicy {
//     ShardResourcePolicy {
//         block_records: 16,
//         block_record_bytes: 1 << 20,
//         max_envelopes: 32,
//         demand_cap: 500_000,
//         ..ShardResourcePolicy::default()
//     }
// }
fn policy() -> ShardGenesisPolicy {
    ShardGenesisPolicy {
        caps: ShardResourcePolicy {
            block_records: 16,
            block_record_bytes: 1 << 20,
            max_envelopes: 32,
            demand_cap: 500_000,
            ..ShardResourcePolicy::default()
        },
        schedule: offered_v6_policy(),
    }
}

#[tokio::test]
async fn a_protocol_6_genesis_holds_its_resource_policy() {
    let rm = runtime_manager().await;
    let genesis = parameters(PROTOCOL_V6);
    let block = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy()))
        .await
        .expect("a protocol 6 genesis builds");
    assert_eq!(block.header.version, PROTOCOL_V6);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4; step 5, a build fix found by
    // lane S5-C): a ProcessedUserDeploy gives its failure through a method. The line was
    // `assert!(block.body.deploys.iter().all(|d| !d.is_failed));`.
    assert!(block.body.deploys.iter().all(|d| !d.is_failed()));
    let read = read_genesis_policy(&rm, &block.body.state.post_state_hash)
        .await
        .expect("the policy reads back");
    assert_eq!(read, Some(policy()));
}

// Changed by the ca-canary merge of 2026-11-25 (row F2(a)): a genesis needs the
// active protocol-6 policy (DR-134), so a legacy genesis is refused and no
// legacy state holds a policy to read. It was:
// #[tokio::test]
// async fn a_legacy_genesis_holds_no_resource_policy() {
//     let rm = runtime_manager().await;
//     let genesis = parameters(1);
//     let block = Genesis::create_genesis_block(&rm, &genesis)
//         .await
//         .expect("a legacy genesis builds");
//     let read = read_genesis_policy(&rm, &block.body.state.post_state_hash)
//         .await
//         .expect("the query runs");
//     assert_eq!(read, None);
// }
#[tokio::test]
async fn a_legacy_genesis_is_refused() {
    let rm = runtime_manager().await;
    let genesis = parameters(1);
    assert!(matches!(
        Genesis::create_genesis_block(&rm, &genesis).await,
        Err(CasperError::RuntimeError(message)) if message == PROTOCOL_6_GENESIS_REQUIRED
    ));
}

#[tokio::test]
async fn the_policy_and_the_protocol_version_must_agree() {
    let rm = runtime_manager().await;
    assert!(
        Genesis::create_genesis_block_with_policy(&rm, &parameters(1), Some(&policy()))
            .await
            .is_err()
    );
    assert!(
        Genesis::create_genesis_block_with_policy(&rm, &parameters(PROTOCOL_V6), None)
            .await
            .is_err()
    );
    // Changed by the ca-canary merge of 2026-11-25 (row F2(a)): the zero caps sit
    // inside the composite policy, with the offered schedule. It was:
    // let zero = ShardResourcePolicy {
    //     max_envelopes: 0,
    //     ..policy()
    // };
    let zero = ShardGenesisPolicy {
        caps: ShardResourcePolicy {
            max_envelopes: 0,
            ..policy().caps
        },
        ..policy()
    };
    assert!(
        Genesis::create_genesis_block_with_policy(&rm, &parameters(PROTOCOL_V6), Some(&zero))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_attested_root_validator_source_reads_the_floor_committee() {
    use casper::rust::finality::floor::floor_committee;
    use casper::rust::v6::body::Attestation;
    use casper::rust::v6::validators::{AttestedRootValidators, ValidatorSetSource};

    let rm = std::sync::Arc::new(runtime_manager().await);
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &parameters(PROTOCOL_V6), Some(&policy()))
            .await
            .expect("a protocol 6 genesis builds");
    let root = block.body.state.post_state_hash.clone();
    let expected = floor_committee(&rm, &root).await.unwrap();
    assert!(!expected.is_empty());
    let source = AttestedRootValidators::new(rm.clone());
    let attestation = Attestation {
        block_hash: block.block_hash.clone(),
        root,
    };
    assert_eq!(source.bonds(&attestation, 1).await.unwrap(), expected);
}
