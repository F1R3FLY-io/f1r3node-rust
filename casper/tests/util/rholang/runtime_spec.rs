// See casper/src/test/scala/coop/rchain/casper/util/rholang/RuntimeSpec.scala

use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::genesis::genesis::Genesis;
use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::tools::Tools;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{create_runtime_from_kv_store, RhoRuntime};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn empty_state_hash_should_be_the_same_as_hard_coded_cached_value() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let runtime = create_runtime_from_kv_store(
        store,
        Genesis::default_mergeable_tags_arc(),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(Matcher)),
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
    .await
    .unwrap();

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
        Genesis::default_mergeable_tags_arc(),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(Matcher)),
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
    .await
    .unwrap();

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
    // Updated 2026-04-29 by Phase 9 of where-clauses-and-match-guards
    // (plan §7.12). The guard moved from BindPattern.condition to
    // TaggedContinuation.guard, re-encoding the bootstrap registry's
    // installed continuations and patterns. The "without_hard_fork"
    // name now refers to the post-fork baseline; further unintended
    // drift would still be caught.
    // Changed by G3 (DR-135): stored seals carry the region price, so every
    // stored region also holds a price and the tag of an absent caller in the
    // bincode that RSpace hashes, and the root changes (measured on
    // 2026-10-19).
    // let expected_hash = Blake2b256Hash::from_hex(
    //     "b1995ca995a2b700303559675f1a6f07232972285ed0b2657ea1f0e48681f745",
    // );
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): every stored price has exactly 32
    // bytes (D4). The bincode that RSpace hashes holds a 32-byte vector (40 bytes with its length)
    // for each stored price in place of a u64 (8 bytes), so the root changes (measured on
    // 2026-11-24).
    // let expected_hash = Blake2b256Hash::from_hex(
    //     "3ced75535459db0d9988001cfb88272c22112f901faa2c218cda20374eed4e42",
    // );
    // Changed by the ca-canary merge of 2026-11-30 (DR-140 items 1 and 4; DR-139 item 14,
    // attribution, rule (ii), decision 2): two changes move the root. First, every stored region
    // holds a firing limit (`CostRegion.firing_limit`, set to the implicit firing limit of an
    // opened region), so the root moved from 3859b783 to b121deb7 (measured from 2026-11-26 to
    // 2026-11-28). Other merged changes of that window can also be in this step. Second, a
    // top-level opened region takes the origin identity of its deployment, so the instance id
    // of every stored top-level region changes, and the root moved to e4a56352 (measured before
    // and after the deletion apply of 2026-11-30). It was:
    // let expected_hash = Blake2b256Hash::from_hex(
    //     "3859b783e23c4e57005ab767a17c91bfd74075a80a2825268db49d002adbfffa",
    // );
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no stored region
    // holds the tag of an absent caller, and no stored signed term the tag of an absent held
    // price, in the bincode that RSpace hashes, so the root moved from e4a56352 to 5a5c37e1
    // (measured on 2026-12-01). It was:
    // let expected_hash = Blake2b256Hash::from_hex(
    //     "e4a56352bbe83b613685e6cb54b7b3de1b056647d0d6ddc77ea51f9b519168f3",
    // );
    let expected_hash = Blake2b256Hash::from_hex(
        "5a5c37e13d3c78c95cb555a7c9998d1ac65146af9a49c83eabca9903225dd3d5",
    );

    assert_eq!(expected_hash, checkpoint.root);
}
