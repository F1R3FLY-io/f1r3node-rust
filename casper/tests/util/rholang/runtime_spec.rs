// See casper/src/test/scala/coop/rchain/casper/util/rholang/RuntimeSpec.scala

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::test_utils::util::rholang::durable_backend::RSPACE_BACKEND_VARIABLE;
use casper::rust::test_utils::util::rholang::resources as library_resources;
use casper::rust::test_utils::util::rholang::resources::{
    create_persisted_temp_dir, mk_test_rnode_store_manager,
};
use casper::rust::util::proto_util;
use casper::rust::util::rholang::interpreter_util;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::tools::Tools;
use models::rust::block::state_hash::StateHash;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{create_runtime_from_kv_store, RhoRuntime};
use rspace_plus_plus::rspace::errors::RootError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use shared::rust::test_process::{run_child_probe, ProbeOutcome, ALLOW_EXPECTED_PROBE_CORE};

use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources;
use crate::util::rholang::resources::{
    block_dag_storage_from_dyn, mk_dummy_casper_snapshot, mk_runtime_manager_at,
};

const DURABLE_EMPTY_STATE_HASH_FILE: &str = "CASPER_DURABLE_EMPTY_STATE_HASH_FILE";

async fn durable_store_manager(prefix: &str) -> impl KeyValueStoreManager {
    let mut manager = mk_test_rnode_store_manager(create_persisted_temp_dir(prefix));
    manager
        .select_rspace_backend("rspace", RSpaceBackendSelection::Durable)
        .await
        .expect("an unused store manager accepts the durable selection");
    manager
}

async fn executable_durable_empty_state_hash() -> StateHash {
    let mut manager = durable_store_manager("casper-durable-empty-state-").await;
    let store = manager
        .r_space_stores()
        .await
        .expect("the RSpace stores open on the durable backend");
    let runtime = create_runtime_from_kv_store(
        store,
        Arc::new(Genesis::default_mergeable_tags()),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(Matcher)),
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
    .await;
    RuntimeOps::new(runtime)
        .empty_state_hash()
        .await
        .expect("the durable empty state is computed")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn empty_state_hash_should_be_the_same_as_hard_coded_cached_value() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let runtime = create_runtime_from_kv_store(
        store,
        std::sync::Arc::new(Genesis::default_mergeable_tags()),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(Matcher)),
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
    .await;

    let hard_coded_hash = RuntimeManager::empty_state_hash_fixed();
    let mut runtime_ops = RuntimeOps::new(runtime);
    let empty_root_hash = runtime_ops.empty_state_hash().await.unwrap();

    let empty_hash_hard_coded = Blake2b256Hash::from_bytes_prost(&hard_coded_hash);
    let empty_hash = Blake2b256Hash::from_bytes_prost(&empty_root_hash);

    assert_eq!(empty_hash_hard_coded, empty_hash);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let mut runtime = create_runtime_from_kv_store(
        store,
        std::sync::Arc::new(Genesis::default_mergeable_tags()),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(Matcher)),
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
    .await;

    let contract = r#"
         new a in {
           @"2"!(10)|
           @2!("test")|
           @"3"!!(3)|
           @42!!("1")|
           for (@t <- a){Nil}|
           for (@num <- @"3"&@num2 <- @1){10}|
           for (@_ <= @"4"){"3"}|
           for (@_ <= @"5"& @num3 <= @5){Nil}|
           for (@3 <- @44){new g in {Nil}}|
           for (@_ <- @"55"& @num3 <- @55){Nil}
         }
        "#
    .trim_start();

    let random = Tools::rng(&Blake2b256Hash::from_bytes(vec![0; 1]).bytes());
    let r = runtime
        .evaluate(contract, Cost::unsafe_max(), HashMap::new(), random)
        .await;

    assert!(r.is_ok());
    assert!(r.unwrap().errors.is_empty());

    let checkpoint = runtime.create_checkpoint().await;
    // Re-measured 2026-08-18 after the authoritative ParBag cutover. The
    // previous b3eeba… constant described an intermediate encoding, while the
    // executable fixed corpus deterministically retains this root.
    let expected_hash = Blake2b256Hash::from_hex(
        "7830aa3ecfe105a8b4f9a32c446168f6b39fda44419c0511c9692cf66626c2dd",
    );

    assert_eq!(expected_hash, checkpoint.root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn durable_empty_state_hash_is_the_pinned_durable_constant() {
    let pinned = hex::encode(RuntimeManager::durable_empty_state_hash_fixed());
    assert_eq!(
        hex::encode(executable_durable_empty_state_hash().await),
        pinned,
        "the executable empty-runtime constructor gives the pinned durable constant in this \
         process"
    );

    let child_hash_file =
        create_persisted_temp_dir("casper-durable-empty-state-child-").join("hash");
    let mut child = std::process::Command::new(
        std::env::current_exe().expect("the path of the test binary is known"),
    );
    child
        .args([
            "--ignored",
            "--exact",
            "util::rholang::runtime_spec::durable_empty_state_hash_child",
            "--nocapture",
        ])
        .env(DURABLE_EMPTY_STATE_HASH_FILE, &child_hash_file)
        .env_remove(ALLOW_EXPECTED_PROBE_CORE);
    let outcome =
        tokio::task::spawn_blocking(move || run_child_probe(&mut child, Duration::from_secs(300)))
            .await
            .expect("the thread that waits for the child process ends")
            .expect("the child process runs");
    match outcome {
        ProbeOutcome::Passed => {}
        ProbeOutcome::Failed(failure) => {
            panic!("the child process did not compute the durable empty state: {failure:?}")
        }
    }
    assert_eq!(
        std::fs::read_to_string(&child_hash_file)
            .expect("the child process wrote the hash that it computed"),
        pinned,
        "the executable empty-runtime constructor gives the pinned durable constant in a child \
         process"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "child process of durable_empty_state_hash_is_the_pinned_durable_constant"]
async fn durable_empty_state_hash_child() {
    let Some(hash_file) = std::env::var_os(DURABLE_EMPTY_STATE_HASH_FILE) else {
        return;
    };
    std::fs::write(
        hash_file,
        hex::encode(executable_durable_empty_state_hash().await),
    )
    .expect("the child process writes the hash that it computed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn durable_genesis_is_created_and_replayed() {
    let mut manager = durable_store_manager("casper-durable-genesis-").await;
    let mut runtime_manager = mk_runtime_manager_at(&mut manager, None).await;
    runtime_manager.replay_cache = None;
    runtime_manager.state_hash_cache = None;
    let (_, _, genesis_parameters) =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    let genesis = Genesis::create_genesis_block(&runtime_manager, &genesis_parameters)
        .await
        .expect("the genesis block is created on the durable runtime manager");
    assert_eq!(
        hex::encode(runtime_manager.empty_state_hash()),
        hex::encode(proto_util::pre_state_hash(&genesis)),
        "the durable genesis replay did not start from the durable empty state"
    );

    let block_store = KeyValueBlockStore::create_from_kvm(&mut manager)
        .await
        .expect("the block store opens");
    block_store
        .put(genesis.block_hash.clone(), &genesis)
        .expect("the genesis block is stored");
    let mut snapshot = mk_dummy_casper_snapshot();
    snapshot.dag = block_dag_storage_from_dyn(&mut manager)
        .await
        .expect("the DAG storage opens")
        .insert(&genesis, InsertMode::Approved)
        .expect("the genesis block is inserted into the DAG");
    let validation = interpreter_util::validate_block_checkpoint(
        &genesis,
        &block_store,
        &mut snapshot,
        &runtime_manager,
        None,
    )
    .await
    .expect("the validation of the durable genesis block ends without an error");
    match validation {
        Either::Right(Some(post_state_hash)) => assert_eq!(
            hex::encode(post_state_hash),
            hex::encode(proto_util::post_state_hash(&genesis)),
            "genesis creation and genesis replay agree on the post-state hash"
        ),
        Either::Right(None) => panic!("the durable genesis replay gave no post-state hash"),
        Either::Left(block_error) => {
            panic!("the durable genesis block is refused: {block_error:?}")
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_backend_reports_its_own_empty_state_hash() {
    let mut lmdb =
        mk_test_rnode_store_manager(create_persisted_temp_dir("casper-lmdb-empty-state-"));
    let lmdb_hash = mk_runtime_manager_at(&mut lmdb, None)
        .await
        .empty_state_hash();
    let mut durable = durable_store_manager("casper-durable-empty-state-").await;
    let durable_hash = mk_runtime_manager_at(&mut durable, None)
        .await
        .empty_state_hash();

    assert_eq!(
        hex::encode(&lmdb_hash),
        hex::encode(RuntimeManager::empty_state_hash_fixed()),
        "an LMDB runtime manager reports the LMDB empty-state hash"
    );
    assert_eq!(
        hex::encode(&durable_hash),
        hex::encode(RuntimeManager::durable_empty_state_hash_fixed()),
        "a durable runtime manager reports the durable empty-state hash"
    );
    assert_ne!(
        lmdb_hash, durable_hash,
        "the two backends have different empty-state hashes"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_durable_seam_serves_one_store_per_rspace_scope() {
    type SingleScope = fn(String) -> Box<dyn KeyValueStoreManager>;
    type DualScope = fn(String, String) -> Box<dyn KeyValueStoreManager>;
    let fixture_copies: [(SingleScope, DualScope); 2] = [
        (
            library_resources::mk_test_rnode_store_manager_shared,
            |node_scope: String, rspace_scope: String| -> Box<dyn KeyValueStoreManager> {
                Box::new(
                    library_resources::mk_test_rnode_store_manager_with_dual_scope(
                        node_scope,
                        rspace_scope,
                    ),
                )
            },
        ),
        (
            resources::mk_test_rnode_store_manager_shared,
            |node_scope: String, rspace_scope: String| -> Box<dyn KeyValueStoreManager> {
                Box::new(resources::mk_test_rnode_store_manager_with_dual_scope(
                    node_scope,
                    rspace_scope,
                ))
            },
        ),
    ];
    for (single_scope, dual_scope) in fixture_copies {
        let scope = resources::generate_scope_id();
        let first = single_scope(scope.clone()).state_authority("rspace").await;
        let second = dual_scope(resources::generate_scope_id(), scope)
            .state_authority("rspace")
            .await;
        let other = single_scope(resources::generate_scope_id())
            .state_authority("rspace")
            .await;
        let first_root = first
            .as_ref()
            .map(|authority| authority.current_verified_root());
        match std::env::var(RSPACE_BACKEND_VARIABLE).as_deref() {
            Ok("durable") => {
                assert!(
                    matches!(first_root, Ok(Err(RootError::BackendMismatch(_)))),
                    "the fixture manager did not select the durable backend"
                );
                assert!(
                    matches!(
                        (&first, &second),
                        (Ok(first), Ok(second)) if Arc::ptr_eq(first, second)
                    ),
                    "a second manager of the scope did not return the scope's durable authority"
                );
                assert!(
                    matches!(
                        (&first, &other),
                        (Ok(first), Ok(other)) if !Arc::ptr_eq(first, other)
                    ),
                    "a manager of another scope returned the first scope's authority"
                );
            }
            _ => assert!(
                matches!(first_root, Ok(Ok(_))),
                "the fixture manager did not serve the legacy backend although the variable \
                 does not select the durable one"
            ),
        }
    }
}
