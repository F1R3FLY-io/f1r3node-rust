use casper::rust::block_status::ValidBlock;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const INIT_MAP: &str = r#"
new rl(`rho:registry:lookup`), thmCh, mapCh, ack in {
  rl!(`rho:lang:treeHashMap`, *thmCh) |
  for (thm <- thmCh) {
    thm!("init", 1, *mapCh) |
    for (@map <- mapCh) {
      thm!("set", map, "k", 0, *ack) |
      for (_ <- ack) { @"registry-merge-map"!(map) }
    }
  }
}
"#;

fn set_key(key: &str, value: i64) -> String {
    format!(
        r#"
new rl(`rho:registry:lookup`), thmCh, ack in {{
  rl!(`rho:lang:treeHashMap`, *thmCh) |
  for (thm <- thmCh) {{
    for (@map <<- @"registry-merge-map") {{
      thm!("set", map, "{key}", {value}, *ack)
    }}
  }}
}}
"#
    )
}

fn assert_no_failed_deploys(block: &BlockMessage) {
    assert!(
        block.body.deploys.iter().all(|deploy| !deploy.is_failed()),
        "a deploy failed in block {}: {:?}",
        hex::encode(&block.block_hash[..block.block_hash.len().min(8)]),
        block
            .body
            .deploys
            .iter()
            .map(|deploy| deploy
                .as_legacy()
                .and_then(|legacy| legacy.system_deploy_error.clone()))
            .collect::<Vec<_>>()
    );
}

/// Two sibling blocks write `key1` and `key2` into one TreeHashMap that already
/// holds `"k"`. Returns whether each write was rejected in the merge block.
async fn merge_two_writes(key1: &str, key2: &str) -> (bool, bool) {
    crate::init_logger();

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(genesis, 3, None, None, None, None)
        .await
        .unwrap();
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let deploy = |source: String, sec, offset: i64| {
        construct_deploy::source_deploy(
            source,
            now + offset,
            Some(5_000_000),
            None,
            Some(sec),
            None,
            Some(shard_id.clone()),
        )
        .unwrap()
    };

    let base = nodes[0]
        .add_block_from_deploys(&[deploy(
            INIT_MAP.to_string(),
            construct_deploy::DEFAULT_SEC.clone(),
            0,
        )])
        .await
        .expect("validator 0 proposes the map");
    assert_no_failed_deploys(&base);
    TestNode::sync_all(&mut nodes).await.unwrap();

    let write1 = deploy(set_key(key1, 1), construct_deploy::DEFAULT_SEC.clone(), 1);
    // Changed by DR-134 (gap G3): one key signs the seed and every reader.
    // Changed by G3 (DR-135): dev's signer returns, and the writer's purse
    // funds the read.
    // let write2 = deploy(set_key(key2, 2), construct_deploy::DEFAULT_SEC.clone(), 2);
    let write2 = deploy(set_key(key2, 2), construct_deploy::DEFAULT_SEC2.clone(), 2);
    // Changed by G3 (DR-135, S9): bug 11004, empty filler siblings (G3 S9).
    // `write2` and a nil deploy of the same signer in sibling blocks both
    // create that signer's cost cursors, and the merge keeps only one.
    // let nil_sibling = deploy("Nil".to_string(), construct_deploy::DEFAULT_SEC2.clone(), 3);
    let trigger = deploy("Nil".to_string(), construct_deploy::DEFAULT_SEC.clone(), 4);

    let block1 = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&write1))
        .await
        .expect("validator 0 writes");
    let block2 = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&write2))
        .await
        .expect("validator 1 writes");
    // Changed by G3 (DR-135, S9): bug 11004, empty filler siblings (G3 S9).
    // nodes[2]
    //     .add_block_from_deploys(std::slice::from_ref(&nil_sibling))
    //     .await
    //     .expect("validator 2 proposes a sibling");
    nodes[2]
        .add_block_from_deploys(&[])
        .await
        .expect("validator 2 proposes an empty sibling");
    assert_no_failed_deploys(&block1);
    assert_no_failed_deploys(&block2);
    TestNode::sync_all(&mut nodes).await.unwrap();

    let merge_block = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&trigger))
        .await
        .expect("validator 0 proposes the merge block");
    assert!(merge_block.header.parents_hash_list.len() >= 2);

    for node in nodes[1..].iter_mut() {
        let status = node.process_block(merge_block.clone()).await.unwrap();
        assert_eq!(status, Either::Right(ValidBlock::Valid));
    }

    let rejected: Vec<_> = merge_block
        .body
        .rejected_deploys
        .iter()
        .map(|rejected| rejected.sig.clone())
        .collect();
    (
        rejected.contains(&write1.sig),
        rejected.contains(&write2.sig),
    )
}

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R12):
// `concurrent_writes_to_the_same_registry_key_reject_exactly_one`, which checks that the merge of two
// writes to one registry leaf rejects exactly one. A protocol-6 block carries no rejected deploys
// (v6/validity.rs). Restore:
// sed -n '156,164p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__multi_node__registry_key_merge.rs

/// New keys in different leaves only set bits in the shared interior bitmap,
/// which BitmaskOr merges, so neither write is rejected.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_to_different_registry_keys_reject_none() {
    let (write1_rejected, write2_rejected) = merge_two_writes("a", "b").await;
    assert!(
        !write1_rejected && !write2_rejected,
        "write1_rejected={write1_rejected}, write2_rejected={write2_rejected}"
    );
}
