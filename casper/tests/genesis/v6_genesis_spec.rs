use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::genesis_policy::read_genesis_policy;
use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V6, PROTOCOL_V8};
use crypto::rust::suite::ids::SuiteId;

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

fn policy() -> ShardResourcePolicy {
    ShardResourcePolicy {
        block_records: 16,
        block_record_bytes: 1 << 20,
        max_envelopes: 32,
        demand_cap: 500_000,
        ..ShardResourcePolicy::default()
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
    assert!(block.body.deploys.iter().all(|d| !d.is_failed));
    let read = read_genesis_policy(&rm, &block.body.state.post_state_hash)
        .await
        .expect("the policy reads back");
    assert_eq!(read, Some(policy()));
}

#[tokio::test]
async fn a_legacy_genesis_holds_no_resource_policy() {
    let rm = runtime_manager().await;
    let genesis = parameters(1);
    let block = Genesis::create_genesis_block(&rm, &genesis)
        .await
        .expect("a legacy genesis builds");
    let read = read_genesis_policy(&rm, &block.body.state.post_state_hash)
        .await
        .expect("the query runs");
    assert_eq!(read, None);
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
    let zero = ShardResourcePolicy {
        max_envelopes: 0,
        ..policy()
    };
    assert!(
        Genesis::create_genesis_block_with_policy(&rm, &parameters(PROTOCOL_V6), Some(&zero))
            .await
            .is_err()
    );
}

fn policy_with(suite: SuiteId) -> ShardResourcePolicy {
    ShardResourcePolicy {
        suite: Some(suite),
        ..policy()
    }
}

#[tokio::test]
async fn a_protocol_8_genesis_holds_its_suite() {
    let rm = runtime_manager().await;
    let genesis = parameters(PROTOCOL_V8);
    let with_suite = policy_with(SuiteId::Classical1);
    let block = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&with_suite))
        .await
        .expect("a protocol 8 genesis builds");
    assert_eq!(block.header.version, PROTOCOL_V8);
    assert!(block.body.deploys.iter().all(|d| !d.is_failed));
    let read = read_genesis_policy(&rm, &block.body.state.post_state_hash)
        .await
        .expect("the policy reads back");
    assert_eq!(read, Some(with_suite));
}

#[tokio::test]
async fn a_protocol_8_genesis_holds_the_key_set_of_each_validator() {
    use casper::rust::genesis::contracts::validator::Validator;
    use crypto::rust::public_key::PublicKey;
    use crypto::rust::suite::backend::DEFAULT_BACKEND;
    use crypto::rust::suite::context::SuiteCrypto;

    for suite in [SuiteId::Classical1, SuiteId::Pq1, SuiteId::Hybrid1] {
        let name = suite.name();
        let crypto = SuiteCrypto::new(suite, DEFAULT_BACKEND).unwrap();
        let rm = runtime_manager().await;
        let mut genesis = parameters(PROTOCOL_V8);
        let mut expected: Vec<(Vec<u8>, Vec<PublicKey>)> = Vec::new();
        genesis.proof_of_stake.validators = [100u64, 250]
            .into_iter()
            .map(|stake| {
                let keys = crypto.generate().unwrap().public;
                let identifier = crypto.key_identifier(&keys).unwrap();
                expected.push((identifier.clone(), keys.clone()));
                Validator {
                    pk: PublicKey::from_bytes(&identifier),
                    stake: stake.into(),
                    keys,
                }
            })
            .collect();
        expected.sort_by(|a, b| a.0.cmp(&b.0));

        let block =
            Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy_with(suite)))
                .await
                .unwrap_or_else(|error| panic!("a {name} genesis builds: {error:?}"));
        assert!(block.body.deploys.iter().all(|d| !d.is_failed), "{name}");

        let mut read: Vec<(Vec<u8>, Vec<PublicKey>)> = rm
            .compute_key_sets(&block.body.state.post_state_hash)
            .await
            .expect("the key sets read back")
            .into_iter()
            .map(|(validator, keys)| (validator.to_vec(), keys))
            .collect();
        read.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(read, expected, "{name}");

        let bonds: Vec<Vec<u8>> = block
            .body
            .state
            .bonds
            .iter()
            .map(|bond| bond.validator.to_vec())
            .collect();
        for (identifier, _) in &expected {
            assert!(bonds.contains(identifier), "{name}");
        }
    }
}

#[tokio::test]
async fn a_genesis_without_key_sets_gives_none() {
    let rm = runtime_manager().await;
    let genesis = parameters(PROTOCOL_V6);
    let block = Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&policy()))
        .await
        .expect("a protocol 6 genesis builds");
    let read = rm
        .compute_key_sets(&block.body.state.post_state_hash)
        .await
        .expect("the query runs");
    assert!(read.is_empty());
}

#[tokio::test]
async fn the_suite_and_the_protocol_version_must_agree() {
    let rm = runtime_manager().await;
    let error = |result: Result<_, casper::rust::errors::CasperError>| match result {
        Ok(_) => panic!("the genesis must be refused"),
        Err(error) => error.to_string(),
    };

    let no_suite =
        Genesis::create_genesis_block_with_policy(&rm, &parameters(PROTOCOL_V8), Some(&policy()))
            .await;
    assert!(error(no_suite.map(|_| ())).contains("a protocol 8 genesis needs a suite"));

    let suite_on_6 = Genesis::create_genesis_block_with_policy(
        &rm,
        &parameters(PROTOCOL_V6),
        Some(&policy_with(SuiteId::Pq1)),
    )
    .await;
    assert!(error(suite_on_6.map(|_| ()))
        .contains("suite pq-1 needs a protocol 8 genesis, not version 6"));

    let no_policy =
        Genesis::create_genesis_block_with_policy(&rm, &parameters(PROTOCOL_V8), None).await;
    assert!(
        error(no_policy.map(|_| ())).contains("a protocol 8 genesis needs a shard resource policy")
    );

    let suite_on_7 = Genesis::create_genesis_block_with_policy(
        &rm,
        &parameters(7),
        Some(&policy_with(SuiteId::Pq1)),
    )
    .await;
    assert!(suite_on_7.is_err());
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
