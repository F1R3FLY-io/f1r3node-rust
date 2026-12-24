// See block-storage/src/test/scala/coop/rchain/blockstorage/dag/BlockDagStorageTest.scala
// See block-storage/src/test/scala/coop/rchain/blockstorage/dag/BlockDagKeyValueStorageTest.scala

use std::collections::{HashMap, HashSet};

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use models::rust::block_hash::BlockHash;
use models::rust::block_implicits::{
    block_element_gen, block_elements_with_parents_gen, block_with_new_hashes_gen,
    get_random_block, get_random_block_default,
};
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{BlockMessage, Bond, Justification};
use models::rust::validator::Validator;
use once_cell::sync::Lazy;
use proptest::prelude::ProptestConfig;
use proptest::proptest;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use shared::rust::store::key_value_store::KvStoreError;
use tokio::runtime::Runtime;

fn init_logger() { shared::rust::tracing_init::init_for_tests(); }

fn sibling() -> BlockHash { BlockHash::from(vec![0xEE; 32]) }

fn equivocation() -> block_storage::rust::dag::block_dag_key_value_storage::InsertMode {
    block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Equivocation {
        sibling: sibling(),
    }
}

fn genesis_block() -> BlockMessage {
    get_random_block(
        Some(0),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![]),
        None,
        None,
        None,
        Some(vec![]),
        None,
        None,
    )
}

fn chain_block(number: i64, parents: Vec<BlockHash>) -> BlockMessage {
    get_random_block(
        Some(number),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(parents),
        Some(vec![]),
        None,
        None,
        Some(vec![]),
        None,
        None,
    )
}

async fn create_dag_storage(genesis: &BlockMessage) -> BlockDagKeyValueStorage {
    let mut kvm = InMemoryStoreManager::new();
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    dag_storage
        .insert(
            genesis,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .unwrap();
    dag_storage
}

fn proptest_config() -> ProptestConfig {
    init_logger();

    ProptestConfig {
        cases: 5,
        max_shrink_iters: 5,
        ..ProptestConfig::default()
    }
}

static RUNTIME: Lazy<Runtime> = Lazy::new(|| Runtime::new().unwrap());

struct BlockLookup {
    block_metadata: Option<BlockMetadata>,
    latest_message_hash: Option<BlockHash>,
    latest_message: Option<BlockMetadata>,
    children: Option<imbl::HashSet<BlockHash>>,
    contains: bool,
}

struct LookupResult {
    list: Vec<BlockLookup>,
    latest_message_hashes: imbl::HashMap<Validator, BlockHash>,
    latest_messages: HashMap<Validator, BlockMetadata>,
    topo_sort: Vec<Vec<BlockHash>>,
    latest_block_number: i64,
}

fn lookup_elements(
    block_elements: &[BlockMessage],
    dag_storage: &BlockDagKeyValueStorage,
    topo_sort_start_block_number: Option<i64>,
) -> LookupResult {
    let topo_sort_start_block_number = topo_sort_start_block_number.unwrap_or(0);
    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    let list: Vec<BlockLookup> = block_elements
        .iter()
        .map(|block_element| {
            let block_metadata = dag.lookup(&block_element.block_hash).unwrap();
            let latest_message_hash = dag.latest_message_hash(&block_element.sender);
            let latest_message = dag.latest_message(&block_element.sender).unwrap();
            let children = dag.children(&block_element.block_hash).unwrap();
            let contains = dag.contains(&block_element.block_hash).unwrap();
            BlockLookup {
                block_metadata,
                latest_message_hash,
                latest_message,
                children,
                contains,
            }
        })
        .collect();

    let latest_message_hashes = dag.latest_message_hashes();
    let latest_messages = dag.latest_messages().unwrap();
    let topo_sort = dag.topo_sort(topo_sort_start_block_number, None).unwrap();
    let latest_block_number = dag.latest_block_number();
    LookupResult {
        list,
        latest_message_hashes,
        latest_messages,
        topo_sort,
        latest_block_number,
    }
}

fn test_lookup_elements_result(
    lookup_result: &LookupResult,
    block_elements: &[BlockMessage],
    genesis: &BlockMessage,
) {
    let LookupResult {
        list,
        latest_message_hashes,
        latest_messages,
        topo_sort,
        latest_block_number,
    } = lookup_result;

    let expected_metadata = |index: usize| {
        let element = &block_elements[index];
        let sibling = block_elements[..index]
            .iter()
            .filter(|earlier| {
                !element.sender.is_empty()
                    && earlier.sender == element.sender
                    && earlier.seq_num == element.seq_num
                    && earlier.block_hash != element.block_hash
            })
            .map(|earlier| earlier.block_hash.clone())
            .min();
        BlockMetadata::from_block(element, sibling, None, None)
    };

    let real_latest_messages = block_elements.iter().enumerate().fold(
        HashMap::new(),
        |mut acc, (index, block_element)| {
            if !block_element.sender.is_empty() {
                acc.insert(block_element.sender.clone(), expected_metadata(index));
            }
            acc
        },
    );

    list.iter().zip(block_elements.iter()).enumerate().for_each(
        |(index, (block_lookup, block_element))| {
            let BlockLookup {
                block_metadata,
                latest_message_hash,
                latest_message,
                children,
                contains,
            } = block_lookup;
            assert_eq!(*block_metadata, Some(expected_metadata(index)));

            assert_eq!(
                *latest_message_hash,
                real_latest_messages
                    .get(&block_element.sender)
                    .map(|metadata| metadata.block_hash.clone())
            );

            assert_eq!(
                *latest_message,
                real_latest_messages.get(&block_element.sender).cloned()
            );

            let children_set = children.as_ref().map(|dash_set| {
                let mut set = HashSet::new();
                for item in dash_set.iter() {
                    set.insert(item.clone());
                }
                set
            });

            let expected_children: HashSet<BlockHash> = block_elements
                .iter()
                .filter(|b| {
                    b.header
                        .parents_hash_list
                        .contains(&block_element.block_hash)
                })
                .map(|b| b.block_hash.clone())
                .collect();

            assert_eq!(children_set, Some(expected_children));
            assert!(*contains);
        },
    );

    let filtered_latest_message_hashes: HashMap<_, _> = latest_message_hashes
        .iter()
        .filter(|(_, hash)| **hash != genesis.block_hash)
        .map(|(validator, hash)| (validator.clone(), hash.clone()))
        .collect();

    let expected_latest_message_hashes: HashMap<_, _> = real_latest_messages
        .iter()
        .map(|(validator, metadata)| (validator.clone(), metadata.block_hash.clone()))
        .collect();

    assert_eq!(
        filtered_latest_message_hashes,
        expected_latest_message_hashes
    );

    let filtered_latest_messages: HashMap<_, _> = latest_messages
        .iter()
        .filter(|(_, metadata)| metadata.block_hash != genesis.block_hash)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    assert_eq!(filtered_latest_messages, real_latest_messages);

    // Verify topo sort
    fn normalize(topo_sort: &[Vec<BlockHash>]) -> Vec<Vec<BlockHash>> {
        if topo_sort.len() == 1 && topo_sort[0].is_empty() {
            Vec::new()
        } else {
            topo_sort.to_vec()
        }
    }

    let real_topo_sort = normalize(&[block_elements
        .iter()
        .enumerate()
        .filter(|(index, _)| !expected_metadata(*index).is_invalid())
        .map(|(_, b)| b.block_hash.clone())
        .collect::<Vec<_>>()]);

    assert_eq!(topo_sort.len(), real_topo_sort.len());

    for (topo_sort_level, real_topo_sort_level) in topo_sort.iter().zip(real_topo_sort.iter()) {
        let topo_sort_set: HashSet<BlockHash> = topo_sort_level
            .iter()
            .filter(|&hash| *hash != genesis.block_hash)
            .cloned()
            .collect();

        let real_topo_sort_set: HashSet<BlockHash> = real_topo_sort_level.iter().cloned().collect();

        assert_eq!(topo_sort_set, real_topo_sort_set);
    }

    assert_eq!(*latest_block_number, topo_sort.len() as i64);
}

#[test]
fn dag_storage_should_be_able_to_lookup_a_stored_block() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
      let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

      for block_element in &block_elements {
        dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
      }

      let dag = dag_storage.get_representation().expect("dag representation");

      let block_element_lookups = block_elements.iter().map(|block_element| {
        let block_metadata = dag.lookup(&block_element.block_hash).unwrap();
        let latest_message_hash = dag.latest_message_hash(&block_element.sender);
        let latest_message = dag.latest_message(&block_element.sender).unwrap();
        (block_metadata, latest_message_hash, latest_message)
      });

      let latest_message_hashes = dag.latest_message_hashes();
      let latest_messages = dag.latest_messages().unwrap();

      block_element_lookups.zip(block_elements.clone()).for_each(|((block_metadata, latest_message_hash, latest_message), block_element)| {
        assert_eq!(block_metadata, Some(BlockMetadata::from_block(&block_element, None, None, None)));
        assert_eq!(latest_message_hash, Some(block_element.block_hash.clone()));
        assert_eq!(latest_message, Some(BlockMetadata::from_block(&block_element, None, None, None)));
      });

      assert_eq!(latest_message_hashes.len(), block_elements.len() + 1);
      assert_eq!(latest_messages.len(), block_elements.len() + 1);
    });
}

// GAP-2 / GAP-4 (FV precondition): `is_dag_ancestor` is the trusted ancestry primitive
// that the FORMALLY-VERIFIED finalized-floor (`casper/finality/floor.rs`) and the safety
// clique oracle (`casper/safety/clique_oracle.rs`) both ASSUME — the Rocq
// (`CliqueOracle.v`/`Selection.v`/`Foundation.v`) models ancestry only ABSTRACTLY as
// `anc_of`. Its block-number prune (`block_number(current) <= stop_height => stop
// descending`) is sound only when block numbers are strictly monotone along parent
// edges (`wf_dag`) — a precondition BLOCK VALIDATION enforces (`block_number = 1 + max
// parent number`, mirrored by GuardBridge's `validated_block`) and that
// `block_elements_with_parents_gen` respects. This test discharges the trusted-primitive
// gap: on random well-formed DAGs, `is_dag_ancestor` (WITH the prune) computes EXACTLY
// the reflexive-transitive closure over parents — the abstract `anc_of` relation the
// proofs reason about. (The demoted height-map contiguity `assert!` at
// `block_metadata_store.rs:388` is a separate, stronger diagnostic — monotonicity, not
// contiguity, is the property the prune relies on, and it is what this test exercises.)
#[test]
fn is_dag_ancestor_matches_reflexive_transitive_closure_over_parents() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
      let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));
      for be in &block_elements {
        dag_storage.insert(be, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).expect("insert block element");
      }
      let dag = dag_storage.get_representation().expect("dag representation");

      // Ground-truth parent map from the block metadata (genesis has no parents).
      let mut parents: std::collections::HashMap<prost::bytes::Bytes, Vec<prost::bytes::Bytes>> =
          std::collections::HashMap::new();
      parents.insert(genesis.block_hash.clone(), Vec::new());
      for be in &block_elements {
        let meta = BlockMetadata::from_block(be, None, None, None);
        parents.insert(meta.block_hash.clone(), meta.parents.clone());
      }

      // Reference: reflexive-transitive closure over parents, with NO prune.
      let reachable = |anc: &prost::bytes::Bytes, desc: &prost::bytes::Bytes| -> bool {
        if anc == desc { return true; }
        let mut stack = vec![desc.clone()];
        let mut seen: std::collections::HashSet<prost::bytes::Bytes> = std::collections::HashSet::new();
        while let Some(cur) = stack.pop() {
          if !seen.insert(cur.clone()) { continue; }
          if cur == *anc { return true; }
          if let Some(ps) = parents.get(&cur) { for p in ps { stack.push(p.clone()); } }
        }
        false
      };

      let all: Vec<prost::bytes::Bytes> = std::iter::once(genesis.block_hash.clone())
          .chain(block_elements.iter().map(|b| b.block_hash.clone()))
          .collect();
      for a in &all {
        for b in &all {
          let got = dag.is_dag_ancestor(a, b).expect("is_dag_ancestor");
          let want = reachable(a, b);
          assert_eq!(got, want,
            "is_dag_ancestor mismatch (prune unsound?): a={:?} b={:?} got={} closure={}",
            a, b, got, want);
        }
      }
    });
}

#[test]
fn dag_storage_should_be_able_to_handle_checking_if_contains_a_block_with_empty_hash() {
    let genesis = genesis_block();
    let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));
    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    let contains = dag.contains(&prost::bytes::Bytes::new()).unwrap();
    assert!(!contains);
}

#[test]
fn dag_storage_should_be_able_to_restore_state_on_startup() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
      let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

      for block_element in &block_elements {
        dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
      }

      let result = lookup_elements(&block_elements, &dag_storage, None);
      test_lookup_elements_result(&result, &block_elements, &genesis);
    });
}

#[test]
fn dag_storage_should_be_able_to_restore_latest_messages_with_genesis_with_empty_sender_field() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
      let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

      let mut block_elements_with_genesis = block_elements.clone();
      if let Some(first) = block_elements_with_genesis.first_mut() {
          first.sender = prost::bytes::Bytes::new();
      }

      for block_element in &block_elements_with_genesis {
        dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
      }

      let result = lookup_elements(&block_elements_with_genesis, &dag_storage, None);
      test_lookup_elements_result(&result, &block_elements_with_genesis, &genesis);
    });
}

#[test]
fn dag_storage_should_be_able_to_restore_state_from_the_previous_two_instances() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(first_block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10),
      second_block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
        let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

        for block_element in &first_block_elements {
            dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
        }

        for block_element in &second_block_elements {
            dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
        }

        let mut all_block_elements = first_block_elements.clone();
        all_block_elements.extend(second_block_elements.clone());
        let result = lookup_elements(&all_block_elements, &dag_storage, None);
        test_lookup_elements_result(&result, &all_block_elements, &genesis);
    });
}

#[test]
fn dag_storage_should_be_able_to_restore_after_squashing_latest_messages() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
        proptest!(proptest_config(), |(
            second_block_elements in block_with_new_hashes_gen(block_elements.clone()),
            third_block_elements in block_with_new_hashes_gen(block_elements.clone())
        )| {
            let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

            for block_element in &block_elements {
                dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
            }

            for block_element in &second_block_elements {
                dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
            }

            for block_element in &third_block_elements {
                dag_storage.insert(block_element, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
            }

            let mut all_block_elements = block_elements.clone();
            all_block_elements.extend(second_block_elements.clone());
            all_block_elements.extend(third_block_elements.clone());

            let result = lookup_elements(&block_elements, &dag_storage, None);
            test_lookup_elements_result(&result, &all_block_elements, &genesis);
        });
    });
}

#[test]
fn dag_storage_should_be_able_to_restore_invalid_blocks_on_startup() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
      let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

      for block_element in &block_elements {
        dag_storage.insert(block_element, equivocation()).unwrap();
      }

      let dag = dag_storage.get_representation().expect("dag representation");
      let senders: HashSet<_> = block_elements.iter().map(|b| b.sender.clone()).collect();
      let mut held = HashSet::new();
      for sender in &senders {
        held.extend(dag.equivocations_of(sender).expect("equivocations"));
      }
      assert_eq!(held, block_elements.into_iter().map(|b| BlockMetadata::from_block(&b, Some(sibling()), None, None)).collect::<HashSet<_>>());
    });
}

#[test]
fn dag_storage_should_advance_latest_message_to_invalid_block_from_same_sender() {
    // Inserting an invalid block with an advancing sequence number updates the
    // sender's latest message. Required for equivocation detection via
    // `invalid_latest_messages` to fire on validators that have a prior valid
    // block.
    let genesis = genesis_block();
    let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

    let valid_block = get_random_block(
        Some(1),
        Some(1),
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &valid_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let invalid_block = get_random_block(
        Some(2),
        Some(valid_block.seq_num + 1),
        None,
        None,
        Some(valid_block.sender.clone()),
        None,
        None,
        Some(vec![valid_block.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage.insert(&invalid_block, equivocation()).unwrap();

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    assert_eq!(
        dag.latest_message_hash(&valid_block.sender),
        Some(invalid_block.block_hash.clone())
    );

    let invalid_latest_messages = dag.invalid_latest_messages().unwrap();
    assert_eq!(
        invalid_latest_messages.get(&valid_block.sender),
        Some(&invalid_block.block_hash)
    );
}

/// Inserting an OLDER block by a sender must not move that sender's latest
/// message backward. Settled-history admission inserts old blocks at runtime
/// — a straggler a joiner's restore missed, arriving while the sender's real
/// latest message is a hundred blocks ahead — so the sequence-monotone guard
/// on the latest-message update is what keeps admission from rewriting any
/// validator's position. (Insertion ORDER is an optimization, not what this
/// depends on.)
#[test]
fn dag_storage_keeps_latest_message_when_an_older_block_arrives() {
    let genesis = genesis_block();
    let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

    let newer = get_random_block(
        Some(5),
        Some(5),
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &newer,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let older = get_random_block(
        Some(2),
        Some(2),
        None,
        None,
        Some(newer.sender.clone()),
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &older,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    assert_eq!(
        dag.latest_message_hash(&newer.sender),
        Some(newer.block_hash.clone()),
        "an old block arriving late must not regress its sender's latest message"
    );
}

/// A `SettledHistory` insert leaves latest messages untouched entirely: the
/// sender's slot does not advance even for a HIGHER sequence number (the
/// cross-shard pollution shape — a foreign block wearing a shared validator
/// key), and the block's bond set seeds no newly-bonded slots (a sub-anchor
/// bond set is stale testimony).
#[test]
fn dag_storage_settled_history_insert_never_touches_latest_messages() {
    let genesis = genesis_block();
    let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

    let live_head = get_random_block(
        Some(39),
        Some(5),
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        Some(vec![]),
        None,
        None,
    );
    dag_storage
        .insert(
            &live_head,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let unseen_validator = get_random_block_default().sender;
    let settled = get_random_block(
        Some(6),
        Some(live_head.seq_num + 35),
        None,
        None,
        Some(live_head.sender.clone()),
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        Some(vec![Bond {
            validator: unseen_validator.clone(),
            stake: 100.into(),
        }]),
        None,
        None,
    );
    dag_storage
        .insert(
            &settled,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::SettledHistory,
        )
        .unwrap();

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    assert!(
        dag.contains(&settled.block_hash).unwrap(),
        "the settled block itself must be in the DAG"
    );
    assert_eq!(
        dag.latest_message_hash(&live_head.sender),
        Some(live_head.block_hash.clone()),
        "a settled-history insert must not advance its sender's latest message"
    );
    assert_eq!(
        dag.latest_message_hash(&unseen_validator),
        None,
        "a settled-history insert must not seed newly-bonded latest-message slots"
    );
}

/// Every deploy in a validated inserted body resolves to its carrier; an
/// equivocation's contents are unjudged at insert and resolve to nothing.
#[test]
fn deploy_appearance_resolves_validated_bodies_and_ignores_equivocations() {
    let genesis = genesis_block();
    proptest!(proptest_config(), |(block_elements in block_elements_with_parents_gen(genesis.clone(), 0, 10))| {
      for mode in [
          block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
          equivocation(),
      ] {
          let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));

          for block_element in &block_elements {
            dag_storage.insert(block_element, mode.clone()).unwrap();
          }

          let dag = dag_storage.get_representation().expect("dag representation");
          let mut deploy_sigs = Vec::new();
          let mut block_hashes = Vec::new();

          for block in &block_elements {
              for deploy in &block.body.deploys {
                  deploy_sigs.push(deploy.deploy.sig.clone());
                  block_hashes.push(block.block_hash.clone());
              }
          }

          let deploy_lookups: Vec<Option<BlockHash>> = deploy_sigs
              .iter()
              .map(|sig| dag.deploy_canonical_appearance(sig).unwrap())
              .collect();

          let expected: Vec<Option<BlockHash>> = match mode {
              block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Equivocation { .. } =>
                  vec![None; deploy_sigs.len()],
              _ => block_hashes.iter().map(|h| Some(h.clone())).collect(),
          };
          assert_eq!(deploy_lookups, expected, "mode {:?}", mode);
      }
    });
}

#[test]
fn dag_storage_should_be_able_to_handle_blocks_with_invalid_numbers() {
    proptest!(proptest_config(), |(genesis in block_element_gen(None, None, None, None, None, None, None, None, None, None, None, None, None, None),
      block in block_element_gen(None, None, None, None, None, None, None, None, None, None, None, None, None, None))| {
        let dag_storage = RUNTIME.block_on(create_dag_storage(&genesis));
        let mut invalid_block = block.clone();
        invalid_block.body.state.block_number = 1000;
        dag_storage.insert(&genesis, block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal).unwrap();
        dag_storage.insert(&invalid_block, equivocation()).unwrap();
    });
}

#[tokio::test]
async fn recording_of_new_directly_finalized_block_should_record_finalized_all_non_finalized_ancestors_of_lfb(
) {
    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    dag_storage
        .insert(
            &genesis,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .unwrap();

    let b1 = get_random_block(
        Some(1),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &b1,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let b2 = get_random_block(
        Some(2),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![b1.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &b2,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let b3 = get_random_block(
        Some(3),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![b2.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &b3,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let b4 = get_random_block(
        Some(4),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![b3.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    let dag = dag_storage
        .insert(
            &b4,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    assert!(dag.lookup_unsafe(&genesis.block_hash).unwrap().finalized);
    assert!(dag.is_finalized(&genesis.block_hash).unwrap());

    assert!(!dag.lookup_unsafe(&b1.block_hash).unwrap().finalized);
    assert!(!dag.is_finalized(&b1.block_hash).unwrap());

    assert!(!dag.lookup_unsafe(&b2.block_hash).unwrap().finalized);
    assert!(!dag.is_finalized(&b2.block_hash).unwrap());

    assert!(!dag.lookup_unsafe(&b3.block_hash).unwrap().finalized);
    assert!(!dag.is_finalized(&b3.block_hash).unwrap());

    assert!(!dag.lookup_unsafe(&b4.block_hash).unwrap().finalized);
    assert!(!dag.is_finalized(&b4.block_hash).unwrap());

    let effects = std::sync::Arc::new(std::sync::Mutex::new(HashSet::new()));
    let effects_clone = effects.clone();
    dag_storage
        .record_directly_finalized(
            b3.block_hash.clone(),
            1.0,
            move |blocks: &HashSet<BlockHash>| {
                let blocks = blocks.clone();
                let effects_clone = effects_clone.clone();
                Box::pin(async move {
                    let mut effects_guard = effects_clone.lock().unwrap();
                    effects_guard.extend(blocks.iter().cloned());
                    Ok(())
                })
            },
        )
        .await
        .unwrap();

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    assert_eq!(dag.last_finalized_block(), b3.block_hash);
    assert!(dag.is_finalized(&b1.block_hash).unwrap());
    assert!(dag.is_finalized(&b2.block_hash).unwrap());
    assert!(dag.is_finalized(&b3.block_hash).unwrap());
    assert!(!dag.is_finalized(&b4.block_hash).unwrap());

    let b1_meta = dag.lookup_unsafe(&b1.block_hash).unwrap();
    assert!(b1_meta.finalized);
    assert!(!b1_meta.directly_finalized);

    let b2_meta = dag.lookup_unsafe(&b2.block_hash).unwrap();
    assert!(b2_meta.finalized);
    assert!(!b2_meta.directly_finalized);

    let b3_meta = dag.lookup_unsafe(&b3.block_hash).unwrap();
    assert!(b3_meta.finalized);
    assert!(b3_meta.directly_finalized);

    let b4_meta = dag.lookup_unsafe(&b4.block_hash).unwrap();
    assert!(!b4_meta.finalized);
    assert!(!b4_meta.directly_finalized);

    // Check that all finalized blocks were captured in the effects
    let finalized_effects = effects.lock().unwrap();
    let expected_effects = HashSet::from([
        b1.block_hash.clone(),
        b2.block_hash.clone(),
        b3.block_hash.clone(),
    ]);
    assert_eq!(*finalized_effects, expected_effects);
}

/// A restored (truncated) DAG holds blocks whose parent edges reach BELOW the
/// restore horizon: the parent hash is referenced but the block is not held.
/// Such an ancestor is settled by the restore contract — everything under the
/// shipped window is finalized ancestry — so the finalization sweep must mark
/// the HELD unfinalized ancestry and never descend into unheld blocks. The
/// unguarded walk erred with MissingBlock on the first sub-horizon parent and
/// failed the entire finalizer run, permanently: the same ancestry re-walks
/// every run, so a restored node's LFB froze at its restore-era floor while
/// the shard finalized on (CI lifecycle joiner3, 366 identical failures).
#[tokio::test]
async fn finalization_sweep_treats_unheld_parents_as_settled_ancestry() {
    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    dag_storage
        .insert(
            &genesis,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .unwrap();

    let b1 = get_random_block(
        Some(1),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &b1,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    // b2's second parent is a merge edge to a block below the restore
    // horizon: referenced, never held.
    let sub_horizon_parent = BlockHash::from(vec![0x5b; 32]);
    let b2 = get_random_block(
        Some(2),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![b1.block_hash.clone(), sub_horizon_parent.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &b2,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    let b3 = get_random_block(
        Some(3),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![b2.block_hash.clone()]),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    dag_storage
        .insert(
            &b3,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .unwrap();

    dag_storage
        .record_directly_finalized(b3.block_hash.clone(), 1.0, |_| async { Ok(()) })
        .await
        .expect("the sweep must not descend into unheld sub-horizon ancestry");

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    assert_eq!(dag.last_finalized_block(), b3.block_hash);
    assert!(dag.is_finalized(&b1.block_hash).unwrap());
    assert!(dag.is_finalized(&b2.block_hash).unwrap());
    assert!(dag.is_finalized(&b3.block_hash).unwrap());
    assert!(
        !dag.contains(&sub_horizon_parent).unwrap(),
        "staging: the sub-horizon parent must not be held"
    );
}

#[test]
fn find_returns_some_for_valid_even_length_truncated_hash() {
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;
        let dag = dag_storage
            .get_representation()
            .expect("dag representation");
        let full_hex = hex::encode(&*genesis.block_hash);
        let prefix = &full_hex[..6];
        match dag.find(prefix) {
            Ok(Some(found)) => assert_eq!(found, genesis.block_hash),
            Ok(None) => panic!("find() returned None for known prefix {prefix}"),
            Err(e) => panic!("find() returned Err for valid hex prefix: {e:?}"),
        }
    });
}

#[test]
fn find_returns_some_for_valid_odd_length_truncated_hash() {
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;
        let dag = dag_storage
            .get_representation()
            .expect("dag representation");
        let full_hex = hex::encode(&*genesis.block_hash);
        let prefix = &full_hex[..5];
        match dag.find(prefix) {
            Ok(Some(found)) => assert_eq!(found, genesis.block_hash),
            Ok(None) => panic!("find() returned None for known odd prefix {prefix}"),
            Err(e) => panic!("find() returned Err for valid odd hex prefix: {e:?}"),
        }
    });
}

#[test]
fn find_returns_err_for_invalid_hex_input() {
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;
        let dag = dag_storage
            .get_representation()
            .expect("dag representation");
        match dag.find("zzzz") {
            Err(_) => {}
            Ok(other) => panic!("find() should return Err for non-hex input, got {other:?}"),
        }
        match dag.find("zzzzz") {
            Err(_) => {}
            Ok(other) => {
                panic!("find() should return Err for odd-length non-hex input, got {other:?}")
            }
        }
    });
}

#[test]
fn find_returns_ok_none_for_unknown_valid_prefix() {
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;
        let dag = dag_storage
            .get_representation()
            .expect("dag representation");
        // "deadbeef" is a valid hex string but extremely unlikely to match
        // the genesis hash prefix.
        match dag.find("deadbeef") {
            Ok(None) => {}
            Ok(Some(h)) => {
                // Allow the (cosmologically improbable) case where the genesis
                // hash actually starts with deadbeef.
                assert!(hex::encode(&*h).starts_with("deadbeef"));
            }
            Err(e) => panic!("find() returned Err for valid hex prefix: {e:?}"),
        }
    });
}

/// A re-included sig's canonical appearance is a function of the DAG, not
/// of node-local insertion order: whichever order the two carriers arrive
/// in, the answer is the latest inclusion by (height, hash).
#[test]
fn deploy_appearance_is_insertion_order_independent() {
    use models::rust::block_implicits::processed_deploy_gen;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::TestRunner;

    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let mut runner = TestRunner::default();
        let deploy = processed_deploy_gen()
            .new_tree(&mut runner)
            .unwrap()
            .current();

        for reversed in [false, true] {
            let genesis = genesis_block();
            let dag_storage = create_dag_storage(&genesis).await;
            let mk = |height: i64| {
                get_random_block(
                    Some(height),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(vec![genesis.block_hash.clone()]),
                    None,
                    Some(vec![deploy.clone()]),
                    None,
                    Some(vec![]),
                    None,
                    None,
                )
            };
            let early = mk(1);
            let late = mk(2);
            let order = if reversed {
                [&late, &early]
            } else {
                [&early, &late]
            };
            for b in order {
                dag_storage
                    .insert(
                        b,
                        block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
                    )
                    .expect("insert carrier");
            }
            let dag = dag_storage
                .get_representation()
                .expect("dag representation");
            assert_eq!(
                dag.deploy_canonical_appearance(&deploy.deploy.sig)
                    .expect("appearance lookup"),
                Some(late.block_hash.clone()),
                "reversed={}: the canonical appearance is the latest \
                 inclusion by (height, hash), independent of which carrier \
                 this node inserted first",
                reversed
            );
        }
    });
}

/// An appearance is a block that CARRIES the deploy. A rejection record
/// event at a greater height than the inclusion must not become the
/// canonical appearance: the record's block does not hold the deploy, and
/// naming it sends every consumer that fetches the block looking for a
/// deploy that is not in its deploy list.
#[test]
fn canonical_appearance_is_the_latest_inclusion_never_a_record_carrier() {
    use models::rust::block_implicits::processed_deploy_gen;
    use models::rust::casper::protocol::casper_message::RejectedDeploy;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::TestRunner;

    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let mut runner = TestRunner::default();
        let deploy = processed_deploy_gen()
            .new_tree(&mut runner)
            .unwrap()
            .current();

        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;

        let inclusion = get_random_block(
            Some(1),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![genesis.block_hash.clone()]),
            None,
            Some(vec![deploy.clone()]),
            None,
            Some(vec![]),
            None,
            None,
        );
        let mut rejecting_merge = get_random_block(
            Some(2),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![inclusion.block_hash.clone()]),
            None,
            Some(vec![]),
            None,
            Some(vec![]),
            None,
            None,
        );
        rejecting_merge.body.rejected_deploys = vec![RejectedDeploy {
            sig: deploy.deploy.sig.clone(),
            duplicate: false,
            carrier: inclusion.block_hash.clone(),
        }];

        for b in [&inclusion, &rejecting_merge] {
            dag_storage
                .insert(
                    b,
                    block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
                )
                .expect("insert block");
        }

        let dag = dag_storage
            .get_representation()
            .expect("dag representation");
        assert_eq!(
            dag.deploy_canonical_appearance(&deploy.deploy.sig)
                .expect("appearance lookup"),
            Some(inclusion.block_hash.clone()),
            "the record event at height 2 outranks the inclusion by height, \
             but its block does not carry the deploy — the appearance must \
             stay on the inclusion carrier"
        );
    });
}

/// The ingest rides `insert`'s body pass: a valid block's executions and
/// records project into per-sig lifecycle rows, an equivocation's body
/// contributes none until `record_deploy_events` after its contents are
/// judged, and EVERY block's body sigs — valid and invalid alike — land in
/// the repeat-deploy carrier index, which must cover the same block
/// universe the ancestor scan reads.
#[test]
fn insert_projects_lifecycle_events_and_carrier_entries() {
    use models::rust::block_implicits::processed_deploy_gen;
    use models::rust::casper::protocol::casper_message::RejectedDeploy;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::TestRunner;

    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;

        let mut runner = TestRunner::default();
        let executed = processed_deploy_gen()
            .new_tree(&mut runner)
            .unwrap()
            .current();
        let rejected_sig = prost::bytes::Bytes::from(vec![0xAA; 70]);
        let carrier = prost::bytes::Bytes::from(vec![0xBB; 32]);

        let mut valid_block = get_random_block(
            Some(1),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![genesis.block_hash.clone()]),
            None,
            Some(vec![executed.clone()]),
            None,
            Some(vec![]),
            None,
            None,
        );
        valid_block.body.rejected_deploys = vec![RejectedDeploy {
            sig: rejected_sig.clone(),
            duplicate: true,
            carrier: carrier.clone(),
        }];
        dag_storage
            .insert(
                &valid_block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
            )
            .expect("insert valid block");

        let invalid_deploy = processed_deploy_gen()
            .new_tree(&mut runner)
            .unwrap()
            .current();
        let invalid_block = get_random_block(
            Some(1),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![genesis.block_hash.clone()]),
            None,
            Some(vec![invalid_deploy.clone()]),
            None,
            Some(vec![]),
            None,
            None,
        );
        dag_storage
            .insert(
                &invalid_block,
                equivocation(),
            )
            .expect("insert invalid block");

        let dag = dag_storage
            .get_representation()
            .expect("dag representation");

        let included_row = dag
            .deploy_lifecycle_events(&executed.deploy.sig)
            .expect("read row")
            .expect("executed deploy has a row");
        assert_eq!(
            included_row.valid_after,
            Some(executed.deploy.data.valid_after_block_number),
            "the first inclusion records the deploy's window start"
        );
        assert!(
            matches!(
                included_row.events.as_slice(),
                [block_storage::rust::dag::deploy_lifecycle_types::LifecycleEvent {
                    height: 1,
                    kind: block_storage::rust::dag::deploy_lifecycle_types::LifecycleEventKind::Included { is_failed: false },
                    ..
                }]
            ),
            "one Included event at the block's height; got {:?}",
            included_row.events
        );

        let rejected_row = dag
            .deploy_lifecycle_events(&rejected_sig)
            .expect("read row")
            .expect("rejected sig has a row");
        assert!(
            matches!(
                rejected_row.events.as_slice(),
                [block_storage::rust::dag::deploy_lifecycle_types::LifecycleEvent {
                    kind: block_storage::rust::dag::deploy_lifecycle_types::LifecycleEventKind::Rejected { duplicate: true, .. },
                    ..
                }]
            ),
            "one Rejected event carrying the record's duplicate flag; got {:?}",
            rejected_row.events
        );

        assert!(
            dag.deploy_lifecycle_events(&invalid_deploy.deploy.sig)
                .expect("read row")
                .is_none(),
            "an equivocation's body contributes no lifecycle events at insert"
        );
        assert!(
            dag.deploy_canonical_appearance(&invalid_deploy.deploy.sig)
                .expect("appearance")
                .is_none(),
            "an equivocation's unjudged body is not where a deploy appears"
        );
        assert!(
            !dag.carrier_index_proves_absence(&invalid_deploy.deploy.sig)
                .expect("probe"),
            "an invalid carrier is in the carrier index and routes to the exact scan"
        );
        assert!(
            !dag.carrier_index_proves_absence(&executed.deploy.sig)
                .expect("probe"),
            "a valid carrier is in the carrier index"
        );
        assert!(
            dag.carrier_index_proves_absence(b"never-carried-sig")
                .expect("probe"),
            "a fresh sig has no carrier"
        );

        for _ in 0..2 {
            dag_storage
                .record_deploy_events(&invalid_block)
                .expect("record a judged equivocation's deploys");
        }
        let judged_row = dag
            .deploy_lifecycle_events(&invalid_deploy.deploy.sig)
            .expect("read row")
            .expect("a judged equivocation's deploy has a row");
        assert!(
            matches!(
                judged_row.events.as_slice(),
                [block_storage::rust::dag::deploy_lifecycle_types::LifecycleEvent {
                    kind: block_storage::rust::dag::deploy_lifecycle_types::LifecycleEventKind::Included { .. },
                    ..
                }]
            ),
            "one Included event however often it is recorded; got {:?}",
            judged_row.events
        );
        assert_eq!(
            dag.deploy_canonical_appearance(&invalid_deploy.deploy.sig)
                .expect("appearance"),
            Some(invalid_block.block_hash.clone()),
            "a judged equivocation is where its deploy appears"
        );
    });
}

/// The watermark is written once per database: nothing on an empty DAG, where
/// the history root is not yet known, the next height above the current max on
/// an existing one, and never overwritten on a later start.
#[test]
fn carrier_watermark_initializes_once_per_database() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
        assert_eq!(
            dag_storage.ensure_carrier_watermark().unwrap(),
            None,
            "an empty database cannot yet know where its history is rooted"
        );

        let genesis = genesis_block();
        dag_storage.insert(&genesis, InsertMode::Approved).unwrap();
        let block = chain_block(1, vec![genesis.block_hash.clone()]);
        dag_storage.insert(&block, InsertMode::Normal).unwrap();
        assert_eq!(
            dag_storage.record_carrier_coverage_from(0).unwrap(),
            0,
            "a genesis-rooted node is complete from 0"
        );
        assert_eq!(
            dag_storage.record_carrier_coverage_from(140_343).unwrap(),
            0,
            "the watermark is write-once"
        );
        assert_eq!(
            dag_storage.ensure_carrier_watermark().unwrap(),
            Some(0),
            "a later start does not overwrite it"
        );

        // A database that predates the index gets max height + 1: the
        // fast path stays off until the scan window clears the heights
        // the index never saw.
        let mut kvm2 = InMemoryStoreManager::new();
        let pre_existing = BlockDagKeyValueStorage::new(&mut kvm2).await.unwrap();
        let genesis2 = genesis_block();
        pre_existing
            .insert(&genesis2, InsertMode::Approved)
            .unwrap();
        let b1 = chain_block(1, vec![genesis2.block_hash.clone()]);
        pre_existing.insert(&b1, InsertMode::Normal).unwrap();
        let dag = pre_existing.get_representation().unwrap();
        assert_eq!(dag.carrier_index_watermark().unwrap(), None);
        assert_eq!(pre_existing.ensure_carrier_watermark().unwrap(), Some(2));
        let dag = pre_existing.get_representation().unwrap();
        assert_eq!(dag.carrier_index_watermark().unwrap(), Some(2));
    });
}

/// Crash-retry idempotence for the ingest-first window: the ingest half
/// of an insert ran (lifecycle rows and carrier entries written), the
/// metadata add was lost, and the block is redelivered — the re-run must
/// not duplicate lifecycle events or carrier entries. The pre-crash
/// state is staged through the public fixture handles, because the
/// cfg-gated corruption helpers are unreachable from this crate's own
/// integration tests (a crate cannot dev-depend on itself).
#[test]
fn insert_retry_after_ingest_first_crash_does_not_duplicate_events() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use block_storage::rust::dag::deploy_lifecycle_types::{LifecycleEvent, LifecycleEventKind};
    use models::rust::block_implicits::processed_deploy_gen;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::TestRunner;

    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
        dag_storage.insert(&genesis, InsertMode::Approved).unwrap();

        let mut runner = TestRunner::default();
        let deploy = processed_deploy_gen()
            .new_tree(&mut runner)
            .unwrap()
            .current();
        let block = get_random_block(
            Some(1),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![genesis.block_hash.clone()]),
            None,
            Some(vec![deploy.clone()]),
            None,
            Some(vec![]),
            None,
            None,
        );

        // Stage the crash: the ingest half ran, the metadata add did not.
        let dag = dag_storage.get_representation().unwrap();
        dag.carrier_index
            .write()
            .record_once(
                &deploy.deploy.sig,
                &models::rust::deploy_seed::deploy_name_seed(&deploy.deploy),
                1,
                block.block_hash.to_vec(),
            )
            .unwrap();
        dag.lifecycle
            .write()
            .append_event_once(
                &deploy.deploy.sig,
                Some(deploy.deploy.data.valid_after_block_number),
                LifecycleEvent {
                    height: 1,
                    block_hash: block.block_hash.to_vec(),
                    kind: LifecycleEventKind::Included {
                        is_failed: deploy.is_failed,
                    },
                },
            )
            .unwrap();

        // Redelivery: the block arrives again and inserts normally.
        dag_storage.insert(&block, InsertMode::Normal).unwrap();

        let dag = dag_storage.get_representation().unwrap();
        let row = dag
            .deploy_lifecycle_events(&deploy.deploy.sig)
            .unwrap()
            .expect("row exists");
        assert_eq!(
            row.events.len(),
            1,
            "the redelivery re-run must not duplicate the Included event"
        );
        assert!(
            !dag.carrier_index_proves_absence(&deploy.deploy.sig)
                .unwrap(),
            "the carrier entry stands"
        );
        assert_eq!(
            dag.deploy_canonical_appearance(&deploy.deploy.sig).unwrap(),
            Some(block.block_hash.clone()),
            "after the successful re-insert the appearance resolves"
        );
    });
}

/// Orphan events from a crash inside the ingest-first window never resolve
/// as a canonical appearance: the visibility filter drops events whose
/// block is not in the DAG set.
#[test]
fn orphan_lifecycle_event_is_not_a_canonical_appearance() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use block_storage::rust::dag::deploy_lifecycle_types::{LifecycleEvent, LifecycleEventKind};

    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let genesis = genesis_block();
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
        dag_storage.insert(&genesis, InsertMode::Approved).unwrap();

        let dag = dag_storage.get_representation().unwrap();
        let phantom_block: Vec<u8> = vec![0xEE; 32];
        dag.carrier_index
            .write()
            .record_once(b"orphan-sig", b"orphan-seed", 1, phantom_block.clone())
            .unwrap();
        dag.lifecycle
            .write()
            .append_events(b"orphan-sig", Some(0), vec![LifecycleEvent {
                height: 1,
                block_hash: phantom_block,
                kind: LifecycleEventKind::Included { is_failed: false },
            }])
            .unwrap();

        assert!(
            dag.deploy_canonical_appearance(b"orphan-sig")
                .unwrap()
                .is_none(),
            "an event for a never-DAG-visible block must not resolve"
        );
        assert!(
            !dag.carrier_index_proves_absence(b"orphan-sig").unwrap(),
            "the orphan carrier entry still routes the sig to the exact scan"
        );
    });
}

// The bound has to follow blocks admitted at a LOWER value back down: tracking
// the highest value seen instead would skip a scan those blocks still need.
#[tokio::test]
async fn a_lower_finalization_round_does_not_block_a_later_raise() {
    init_logger();

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;

    let mut chain = vec![genesis.clone()];
    for n in 1..=3 {
        let parent = chain.last().unwrap().block_hash.clone();
        let block = get_random_block(
            Some(n),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![parent]),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        dag_storage
            .insert(
                &block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
            )
            .unwrap();
        chain.push(block);
    }

    let ft_of = |storage: &BlockDagKeyValueStorage, hash: &BlockHash| {
        storage
            .get_representation()
            .expect("dag representation")
            .lookup_unsafe(hash)
            .expect("metadata")
            .fault_tolerance_value
    };

    // Round 1: a high value. Every finalized block ends at or above it.
    dag_storage
        .record_directly_finalized(chain[1].block_hash.clone(), 0.9, |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(ft_of(&dag_storage, &chain[1].block_hash), 0.9);

    // Round 2: a lower value. It admits b2 at 0.4 and must not drag b1 down.
    dag_storage
        .record_directly_finalized(chain[2].block_hash.clone(), 0.4, |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(
        ft_of(&dag_storage, &chain[1].block_hash),
        0.9,
        "a lower round must never lower an already-higher value"
    );
    assert_eq!(ft_of(&dag_storage, &chain[2].block_hash), 0.4);

    // Round 3: above round 2 but below round 1. b2 sits at 0.4 and must be
    // raised — this is the scan that a highest-value-seen bound would skip.
    dag_storage
        .record_directly_finalized(chain[3].block_hash.clone(), 0.5, |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(
        ft_of(&dag_storage, &chain[2].block_hash),
        0.5,
        "the block admitted at 0.4 must be raised to 0.5"
    );
    assert_eq!(ft_of(&dag_storage, &chain[3].block_hash), 0.5);
    assert_eq!(
        ft_of(&dag_storage, &chain[1].block_hash),
        0.9,
        "the highest value still stands"
    );
}

/// A restored (truncated) DAG holds a window of blocks whose deepest
/// parent references point below the truncation boundary, and LFS
/// populate marks only the ANCHOR finalized — the window itself, the
/// anchor's own ancestry included, carries no finality marks. Adopting a
/// new LFB above the anchor must therefore walk unmarked window branches,
/// and that walk must treat an unheld parent as the horizon (everything
/// below the boundary is below the anchor's floor, i.e. settled), never
/// as an error: erroring aborts the adoption and wedges the finalizer
/// forever while the chain grows past it.
#[test]
fn truncated_window_finalization_walk_terminates_at_the_horizon() {
    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();

        // Never inserted: the parent reference below the truncation boundary.
        let below_boundary = get_random_block(
            Some(2),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![]),
            None,
            None,
            None,
            Some(vec![]),
            None,
            None,
        );

        let make = |number: i64, parents: Vec<BlockHash>| {
            get_random_block(
                Some(number),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(parents),
                None,
                None,
                None,
                Some(vec![]),
                None,
                None,
            )
        };
        let b3 = make(3, vec![below_boundary.block_hash.clone()]);
        let b4 = make(4, vec![b3.block_hash.clone()]);
        let anchor = make(5, vec![b4.block_hash.clone()]);
        // Multi-parent: the finalized anchor plus an unmarked window block,
        // so the marking walk cannot stop at the anchor alone.
        let b6 = make(6, vec![anchor.block_hash.clone(), b4.block_hash.clone()]);

        // LFS populate order: anchor (Approved — the only finality mark),
        // then the window, newest to oldest, then post-restore admission.
        let mode_approved =
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved;
        let mode_normal = block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal;
        dag_storage.insert(&anchor, mode_approved).unwrap();
        dag_storage.insert(&b4, mode_normal.clone()).unwrap();
        dag_storage.insert(&b3, mode_normal.clone()).unwrap();
        dag_storage.insert(&b6, mode_normal).unwrap();

        let result = dag_storage
            .record_directly_finalized(b6.block_hash.clone(), 1.0, |_| async { Ok(()) })
            .await;
        assert!(
            result.is_ok(),
            "adopting an LFB above a truncated window must terminate the \
             finalized-ancestry marking walk at the horizon, not abort on the \
             unheld parent: {:?}",
            result.err()
        );

        let dag = dag_storage.get_representation().unwrap();
        assert_eq!(
            dag.last_finalized_block(),
            b6.block_hash,
            "the adoption must land: the LFB pointer moves to the new block"
        );
        for (name, hash) in [
            ("b6", &b6.block_hash),
            ("b4", &b4.block_hash),
            ("b3", &b3.block_hash),
        ] {
            assert!(
                dag.is_finalized(hash).unwrap(),
                "{name} is held ancestry of the adopted LFB and must be marked finalized"
            );
        }
        assert!(
            !dag.contains(&below_boundary.block_hash).unwrap(),
            "the below-boundary reference stays unheld: the walk terminates \
             there without inventing an entry for it"
        );
    });
}

/// The newly-bonded latest-message placeholder must be network-uniform:
/// every node seeds the same slot with the same value, or the joiner's
/// first self-justifying proposal reads as an equivocation on whichever
/// side seeded differently. Ceremony nodes derive genesis from their
/// height-0 block; a truncated node holds no height-0 block and must use
/// the LEARNED genesis hash — never the block that happens to be inserted
/// at seeding time, which is right on no node.
#[test]
fn newly_bonded_placeholder_is_the_learned_genesis_on_a_truncated_dag() {
    init_logger();
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();

        let make = |number: i64, parents: Vec<BlockHash>| {
            get_random_block(
                Some(number),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(parents),
                None,
                None,
                None,
                Some(vec![]),
                None,
                None,
            )
        };

        // Truncated window: the anchor's own parent is never inserted, and
        // no height-0 block exists anywhere in this DAG.
        let below_boundary = make(4, vec![]);
        let anchor = make(5, vec![below_boundary.block_hash.clone()]);
        dag_storage
            .insert(
                &anchor,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();

        // The genesis hash this node learned during restore.
        let genesis = make(0, vec![]);
        dag_storage
            .record_genesis_hash(genesis.block_hash.clone())
            .unwrap();

        // A bonding block: its bonds name a validator that has no latest
        // message and appears in no justification — the newly-bonded case.
        let new_validator = Validator::from(vec![7u8; 65]);
        let bonding_block = get_random_block(
            Some(6),
            None,
            None,
            None,
            Some(Validator::from(vec![9u8; 65])),
            None,
            None,
            Some(vec![anchor.block_hash.clone()]),
            Some(vec![]),
            None,
            None,
            Some(vec![models::rust::casper::protocol::casper_message::Bond {
                validator: new_validator.clone(),
                stake: 100.into(),
            }]),
            None,
            None,
        );
        assert_ne!(
            bonding_block.sender, new_validator,
            "fixture: the joiner must not be the inserting block's sender"
        );
        dag_storage
            .insert(
                &bonding_block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
            )
            .unwrap();

        let dag = dag_storage.get_representation().unwrap();
        assert_eq!(
            dag.latest_message_hash(&new_validator),
            Some(genesis.block_hash.clone()),
            "the newly-bonded slot on a truncated node must be seeded with the \
             learned genesis hash, not with whatever block was being inserted \
             (got {:?}, inserting block was {})",
            dag.latest_message_hash(&new_validator)
                .map(|h| hex::encode(&h)),
            hex::encode(&bonding_block.block_hash),
        );
    });
}

#[tokio::test]
async fn representation_exposes_navigation_and_error_paths() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;

    let b1 = chain_block(1, vec![genesis.block_hash.clone()]);
    let b2 = chain_block(2, vec![b1.block_hash.clone()]);
    let c1 = chain_block(1, vec![genesis.block_hash.clone()]);
    for block in [&b1, &b2, &c1] {
        dag_storage.insert(block, InsertMode::Normal).unwrap();
    }

    let self_justifying_validator = Validator::from(vec![8u8; 65]);
    let sj = get_random_block(
        Some(1),
        Some(1),
        None,
        None,
        Some(self_justifying_validator.clone()),
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        Some(vec![Justification {
            validator: self_justifying_validator,
            latest_block_hash: genesis.block_hash.clone(),
        }]),
        None,
        None,
        Some(vec![]),
        None,
        None,
    );
    dag_storage.insert(&sj, InsertMode::Normal).unwrap();

    let dag = dag_storage.get_representation().unwrap();
    let missing = BlockHash::from(vec![0x77; 32]);

    assert_eq!(dag.get_max_height(), 3);
    assert_eq!(dag.latest_block_number(), 3);
    assert_eq!(dag.block_number(&genesis.block_hash).unwrap(), Some(0));
    assert_eq!(dag.block_number(&missing).unwrap(), None);
    assert!(matches!(
        dag.block_number_unsafe(&missing),
        Err(KvStoreError::MissingBlock { .. })
    ));
    assert_eq!(dag.lookup(&missing).unwrap(), None);
    assert_eq!(dag.children(&missing).unwrap(), None);

    assert_eq!(
        dag.main_parent(&b2.block_hash).unwrap(),
        Some(b1.block_hash.clone())
    );
    assert_eq!(dag.parents_unsafe(&b2.block_hash).unwrap(), vec![b1
        .block_hash
        .clone()]);

    assert!(dag
        .is_in_main_chain(&genesis.block_hash, &b2.block_hash)
        .unwrap());
    assert!(!dag
        .is_in_main_chain(&b2.block_hash, &genesis.block_hash)
        .unwrap());
    assert!(!dag
        .is_in_main_chain(&c1.block_hash, &b2.block_hash)
        .unwrap());

    assert_eq!(
        dag.main_parent_chain(b2.block_hash.clone(), 0).unwrap(),
        vec![b1.block_hash.clone(), genesis.block_hash.clone()]
    );

    assert!(matches!(
        dag.self_justification(&missing),
        Err(KvStoreError::MissingBlock { .. })
    ));
    assert_eq!(dag.self_justification(&b1.block_hash).unwrap(), None);
    assert_eq!(
        dag.self_justification(&sj.block_hash).unwrap(),
        Some(genesis.block_hash.clone())
    );

    let descendants = dag.descendants(&genesis.block_hash).unwrap();
    for block in [&b1, &b2, &c1, &sj] {
        assert!(descendants.contains(&block.block_hash));
    }
    assert!(!descendants.contains(&genesis.block_hash));
    assert_eq!(dag.descendants(&b2.block_hash).unwrap(), HashSet::new());

    assert_eq!(
        dag.ancestors(b2.block_hash.clone(), |_| true).unwrap(),
        HashSet::from([b1.block_hash.clone(), genesis.block_hash.clone()])
    );
    assert_eq!(
        dag.with_ancestors(b2.block_hash.clone(), |_| true).unwrap(),
        HashSet::from([
            b2.block_hash.clone(),
            b1.block_hash.clone(),
            genesis.block_hash.clone()
        ])
    );

    let non_finalized = dag.non_finalized_blocks().unwrap();
    assert!(!non_finalized.contains(&genesis.block_hash));
    for block in [&b1, &b2, &c1] {
        assert!(non_finalized.contains(&block.block_hash));
    }

    assert_eq!(
        dag.lookups_unsafe(vec![b1.block_hash.clone(), b2.block_hash.clone()])
            .unwrap()
            .len(),
        2
    );
    assert!(dag.lookups_unsafe(vec![missing.clone()]).is_err());
    assert!(matches!(
        dag.latest_message_hash_unsafe(&Validator::from(vec![0xEE; 65])),
        Err(KvStoreError::InvalidArgument(_))
    ));

    let sorted = dag.topo_sort(0, Some(1)).unwrap();
    assert_eq!(sorted.len(), 2);
    assert!(dag.topo_sort(5, Some(1)).is_err());

    let no_invalid = dag
        .invalid_latest_messages_from_hashes(&HashMap::from([(
            Validator::from(vec![0xEF; 65]),
            missing.clone(),
        )]))
        .unwrap();
    assert!(no_invalid.is_empty());
}

#[tokio::test]
async fn an_equivocation_insert_is_found_by_its_sender() {
    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    let invalid_block = chain_block(1, vec![genesis.block_hash.clone()]);
    dag_storage.insert(&invalid_block, equivocation()).unwrap();

    let dag = dag_storage.get_representation().unwrap();
    let held: Vec<_> = dag
        .equivocations_of(&invalid_block.sender)
        .unwrap()
        .into_iter()
        .map(|metadata| metadata.block_hash)
        .collect();
    assert_eq!(held, vec![invalid_block.block_hash.clone()]);
}

#[tokio::test]
async fn a_held_pair_is_recorded_whatever_path_delivered_its_second_block() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    for mode in [InsertMode::Normal, InsertMode::SettledHistory] {
        let genesis = genesis_block();
        let dag_storage = create_dag_storage(&genesis).await;
        let first = chain_block(1, vec![genesis.block_hash.clone()]);
        let mut second = first.clone();
        second.block_hash = BlockHash::from(vec![0xAB; 32]);
        second.extra_bytes = vec![1].into();
        dag_storage.insert(&first, InsertMode::Normal).unwrap();
        dag_storage.insert(&second, mode.clone()).unwrap();

        let dag = dag_storage.get_representation().unwrap();
        let recorded: Vec<_> = dag
            .equivocations_of(&first.sender)
            .unwrap()
            .into_iter()
            .map(|metadata| (metadata.block_hash, metadata.equivocates))
            .collect();
        assert_eq!(
            recorded,
            vec![(second.block_hash.clone(), Some(first.block_hash.clone()))],
            "{mode:?}"
        );
    }
}

#[tokio::test]
async fn insert_rejects_malformed_blocks_and_tolerates_duplicates() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;

    let bad_sender = get_random_block(
        Some(1),
        None,
        None,
        None,
        Some(Validator::from(vec![1u8; 3])),
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        Some(vec![]),
        None,
        None,
        Some(vec![]),
        None,
        None,
    );
    assert!(matches!(
        dag_storage.insert(&bad_sender, InsertMode::Normal),
        Err(KvStoreError::InvalidArgument(_))
    ));

    let bad_hash = get_random_block(
        Some(1),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        Some(vec![]),
        None,
        None,
        Some(vec![]),
        None,
        Some(Box::new(|_| BlockHash::from(vec![1u8; 4]))),
    );
    assert!(matches!(
        dag_storage.insert(&bad_hash, InsertMode::Normal),
        Err(KvStoreError::InvalidArgument(_))
    ));

    let generation_before = dag_storage.current_generation();
    dag_storage.insert(&genesis, InsertMode::Normal).unwrap();
    assert_eq!(
        dag_storage.current_generation(),
        generation_before,
        "a duplicate insert must not advance the DAG generation"
    );

    let b1 = chain_block(1, vec![genesis.block_hash.clone()]);
    dag_storage.insert(&b1, InsertMode::Normal).unwrap();
    assert_eq!(dag_storage.current_generation(), generation_before + 1);
}

#[tokio::test]
async fn genesis_hash_register_is_write_once() {
    let mut kvm = InMemoryStoreManager::new();
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    assert_eq!(dag_storage.genesis_hash().unwrap(), None);

    let learned = BlockHash::from(vec![0x11; 32]);
    dag_storage.record_genesis_hash(learned.clone()).unwrap();
    assert_eq!(dag_storage.genesis_hash().unwrap(), Some(learned.clone()));

    dag_storage.record_genesis_hash(learned).unwrap();
    assert!(matches!(
        dag_storage.record_genesis_hash(BlockHash::from(vec![0x22; 32])),
        Err(KvStoreError::InvalidArgument(_))
    ));
}

#[tokio::test]
async fn genesis_hash_is_derived_from_the_held_height_zero_block() {
    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    assert_eq!(
        dag_storage.genesis_hash().unwrap(),
        Some(genesis.block_hash.clone())
    );
}

#[tokio::test]
async fn floor_and_frontier_caches_round_trip() {
    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    let dag = dag_storage.get_representation().unwrap();

    let block = BlockHash::from(vec![0x31; 32]);
    let floor = BlockHash::from(vec![0x32; 32]);
    assert_eq!(dag.get_cached_floor(&block).unwrap(), None);
    dag.put_cached_floor(block.clone(), floor.clone()).unwrap();
    assert_eq!(dag.get_cached_floor(&block).unwrap(), Some(floor));

    let frontier = BlockHash::from(vec![0x33; 32]);
    assert_eq!(dag.get_cached_frontier(&block).unwrap(), None);
    dag.put_cached_frontier(block.clone(), frontier.clone())
        .unwrap();
    assert_eq!(dag.get_cached_frontier(&block).unwrap(), Some(frontier));
}

#[tokio::test]
async fn deploy_terminal_is_write_once_and_prunes_the_open_row() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use block_storage::rust::dag::deploy_lifecycle_types::{TerminalRecord, TerminalState};
    use models::rust::block_implicits::processed_deploy_gen;
    use proptest::strategy::{Strategy, ValueTree};
    use proptest::test_runner::TestRunner;

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    let deploy = processed_deploy_gen()
        .new_tree(&mut TestRunner::default())
        .unwrap()
        .current();
    let carrier = get_random_block(
        Some(1),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(vec![genesis.block_hash.clone()]),
        Some(vec![]),
        Some(vec![deploy.clone()]),
        None,
        Some(vec![]),
        None,
        None,
    );
    dag_storage.insert(&carrier, InsertMode::Normal).unwrap();

    let dag = dag_storage.get_representation().unwrap();
    let sig = deploy.deploy.sig.clone();
    assert_eq!(dag.deploy_terminal(&sig).unwrap(), None);
    assert!(dag
        .open_lifecycle_rows()
        .unwrap()
        .iter()
        .any(|(open, _)| *open == sig.to_vec()));

    let first = TerminalRecord {
        state: TerminalState::Finalized,
        rejection_count: 0,
        latest_height: 1,
        latest_block_hash: carrier.block_hash.to_vec(),
    };
    let survivor = dag
        .put_deploy_terminal_if_absent(&sig, first.clone())
        .unwrap();
    assert_eq!(survivor, first);

    let second = TerminalRecord {
        state: TerminalState::Expired,
        rejection_count: 9,
        latest_height: 5,
        latest_block_hash: vec![],
    };
    let survivor = dag.put_deploy_terminal_if_absent(&sig, second).unwrap();
    assert_eq!(survivor, first, "the first terminal write must stand");
    assert_eq!(dag.deploy_terminal(&sig).unwrap(), Some(first));
    assert!(!dag
        .open_lifecycle_rows()
        .unwrap()
        .iter()
        .any(|(open, _)| *open == sig.to_vec()));
    assert_eq!(
        dag.deploy_canonical_appearance(&sig).unwrap(),
        Some(carrier.block_hash.clone())
    );
}

#[tokio::test]
async fn record_directly_finalized_rejects_unknown_hashes_and_propagates_effect_errors() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    let b1 = chain_block(1, vec![genesis.block_hash.clone()]);
    dag_storage.insert(&b1, InsertMode::Normal).unwrap();

    let unknown = BlockHash::from(vec![0x99; 32]);
    let result = dag_storage
        .record_directly_finalized(unknown, 1.0, |_| async { Ok(()) })
        .await;
    assert!(matches!(result, Err(KvStoreError::InvalidArgument(_))));

    let result = dag_storage
        .record_directly_finalized(b1.block_hash.clone(), 1.0, |_| async {
            Err(KvStoreError::IoError("effect failed".to_string()))
        })
        .await;
    assert!(matches!(result, Err(KvStoreError::IoError(_))));
    let dag = dag_storage.get_representation().unwrap();
    assert!(
        dag.is_finalized(&b1.block_hash).unwrap(),
        "the commit is durable before its effects run"
    );
    assert_eq!(dag.last_finalized_block(), b1.block_hash);
    let pending = dag_storage.pending_finalization_events().unwrap();
    assert_eq!(
        pending.len(),
        1,
        "a failed effect leaves its marker pending"
    );
    assert_eq!(pending[0].directly.0, b1.block_hash);
}

#[tokio::test]
async fn recovery_snapshot_waits_for_in_flight_finalization() {
    use std::future::{poll_fn, Future};
    use std::task::Poll;

    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use tokio::sync::oneshot;

    let genesis = genesis_block();
    let storage = create_dag_storage(&genesis).await;
    let block = chain_block(1, vec![genesis.block_hash]);
    storage.insert(&block, InsertMode::Normal).unwrap();

    let (published, observed) = oneshot::channel();
    let (finish, resume) = oneshot::channel();
    let mut pause_effect = Some((published, resume));
    let writer = storage.clone();
    let hash = block.block_hash.clone();
    let finalization = tokio::spawn(async move {
        writer
            .record_directly_finalized(hash, 1.0, |_| {
                let pause = pause_effect.take();
                async move {
                    if let Some((published, resume)) = pause {
                        published.send(()).unwrap();
                        resume.await.unwrap();
                    }
                    Ok(())
                }
            })
            .await
            .unwrap();
    });

    observed.await.unwrap();
    assert!(storage
        .get_representation()
        .unwrap()
        .is_finalized(&block.block_hash)
        .unwrap());
    let snapshot = storage.get_representation_after_finalization();
    tokio::pin!(snapshot);
    assert!(poll_fn(|cx| Poll::Ready(snapshot.as_mut().poll(cx).is_pending())).await);
    finish.send(()).unwrap();

    let snapshot = snapshot.await.unwrap();
    assert!(snapshot.is_finalized(&block.block_hash).unwrap());
    finalization.await.unwrap();
}

/// Genesis can reach the DAG as an ordinary block before the approved-block
/// handshake completes. The approved insert is the only thing that marks it
/// finalized, and it returns early on a block already stored, so the mark is
/// skipped — while the API answers `isFinalized` from exactly that mark.
///
/// Nothing repairs it later: the finalization sweep gates descent on
/// `!is_finalized`, so it stops at the first finalized ancestor and never
/// reaches a genesis left behind under one.
#[tokio::test]
async fn genesis_is_finalized_even_when_it_reached_the_dag_before_the_approved_insert() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let mut kvm = InMemoryStoreManager::new();
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();

    let genesis = genesis_block();
    dag_storage.insert(&genesis, InsertMode::Normal).unwrap();
    assert!(matches!(
        dag_storage.get_representation(),
        Err(shared::rust::store::key_value_store::KvStoreError::LastFinalizedBlockUninitialized)
    ));
    dag_storage.insert(&genesis, InsertMode::Approved).unwrap();

    let dag = dag_storage.get_representation().unwrap();
    assert!(
        dag.is_finalized(&genesis.block_hash).unwrap(),
        "the approved insert marks genesis finalized however it first arrived"
    );

    let b1 = chain_block(1, vec![genesis.block_hash.clone()]);
    let b2 = chain_block(2, vec![b1.block_hash.clone()]);
    dag_storage.insert(&b1, InsertMode::Normal).unwrap();
    dag_storage.insert(&b2, InsertMode::Normal).unwrap();
    dag_storage
        .record_directly_finalized(b1.block_hash.clone(), 1.0, |_| async { Ok(()) })
        .await
        .unwrap();
    dag_storage
        .record_directly_finalized(b2.block_hash.clone(), 1.0, |_| async { Ok(()) })
        .await
        .unwrap();

    let dag = dag_storage.get_representation().unwrap();
    assert!(
        dag.is_finalized(&genesis.block_hash).unwrap(),
        "the sweep stops at the first finalized ancestor, so a genesis missed \
         at insert stays unfinalized for the life of the node"
    );
}

/// The same race on the LFS restore path, where the approved block is the
/// trimmed anchor rather than genesis. The anchor is the only finalized seed a
/// restored node has, and floors derive forward from it, so an anchor that
/// reached the DAG as settled history before the approved insert must still
/// become the last finalized block.
#[tokio::test]
async fn a_restore_anchor_is_finalized_even_when_it_reached_the_dag_as_settled_history() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let mut kvm = InMemoryStoreManager::new();
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();

    let genesis = genesis_block();
    dag_storage.insert(&genesis, InsertMode::Approved).unwrap();

    let anchor = chain_block(5, vec![BlockHash::from(vec![0xaa; 32])]);
    dag_storage
        .insert(&anchor, InsertMode::SettledHistory)
        .unwrap();
    dag_storage.insert(&anchor, InsertMode::Approved).unwrap();

    let dag = dag_storage.get_representation().unwrap();
    assert!(
        dag.is_finalized(&anchor.block_hash).unwrap(),
        "the approved insert marks the restore anchor however it first arrived"
    );
    assert_eq!(
        dag.last_finalized_block(),
        anchor.block_hash,
        "the anchor is the seed every derived floor descends from"
    );
}

async fn chain_of_three(
    kvm: &mut InMemoryStoreManager,
) -> (
    BlockDagKeyValueStorage,
    BlockMessage,
    BlockMessage,
    BlockMessage,
    BlockMessage,
) {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    let genesis = genesis_block();
    let b1 = chain_block(1, vec![genesis.block_hash.clone()]);
    let b2 = chain_block(2, vec![b1.block_hash.clone()]);
    let b3 = chain_block(3, vec![b2.block_hash.clone()]);
    let dag_storage = BlockDagKeyValueStorage::new(kvm).await.unwrap();
    dag_storage.insert(&genesis, InsertMode::Approved).unwrap();
    for block in [&b1, &b2, &b3] {
        dag_storage.insert(block, InsertMode::Normal).unwrap();
    }
    (dag_storage, genesis, b1, b2, b3)
}

#[tokio::test]
async fn commit_lfb_writes_metadata_marker_and_pointer_together() {
    use block_storage::rust::dag::finalization_commit::CommitOutcome;
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, _genesis, b1, b2, _b3) = chain_of_three(&mut kvm).await;

    let outcome = dag_storage
        .commit_lfb(b2.block_hash.clone(), 0.5, |_, _| Ok(()))
        .unwrap();
    let CommitOutcome::Committed(marker) = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    assert_eq!(marker.commit_epoch, 1);
    assert_eq!(marker.height, 2);
    assert_eq!(marker.finalized_in_order(), vec![
        b1.block_hash.clone(),
        b2.block_hash.clone()
    ]);

    let dag = dag_storage.get_representation().unwrap();
    assert_eq!(dag.last_finalized_block(), b2.block_hash);
    assert!(dag.is_finalized(&b1.block_hash).unwrap());
    let pointer = dag_storage.lfb_pointer().unwrap().unwrap();
    assert_eq!(pointer.hash.0, b2.block_hash);
    assert_eq!(pointer.commit_epoch, 1);
    assert_eq!(dag_storage.pending_finalization_events().unwrap(), vec![
        marker
    ]);
}

#[tokio::test]
async fn commit_lfb_gives_validation_the_blocks_the_commit_finalizes() {
    use std::collections::HashSet;

    use block_storage::rust::dag::finalization_commit::CommitOutcome;
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, _genesis, b1, b2, b3) = chain_of_three(&mut kvm).await;

    let mut seen = None;
    let outcome = dag_storage
        .commit_lfb(b3.block_hash.clone(), 0.5, |_, finalizing| {
            seen = Some(finalizing.clone());
            Ok(())
        })
        .unwrap();
    let CommitOutcome::Committed(marker) = outcome else {
        panic!("expected a commit, got {outcome:?}");
    };
    let recorded: HashSet<BlockHash> = marker
        .indirect_sorted
        .iter()
        .map(|hash| hash.0.clone())
        .collect();
    assert_eq!(
        seen,
        Some(HashSet::from([
            b1.block_hash.clone(),
            b2.block_hash.clone()
        ])),
        "validation sees the indirectly finalized blocks"
    );
    assert_eq!(
        seen,
        Some(recorded),
        "validation sees the same set that the commit records"
    );
}

#[tokio::test]
async fn a_refused_commit_changes_nothing() {
    use block_storage::rust::dag::finalization_commit::{CommitOutcome, CommitRefusal};
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, genesis, b1, b2, _b3) = chain_of_three(&mut kvm).await;

    let outcome = dag_storage
        .commit_lfb(b2.block_hash.clone(), 0.5, |_, _| {
            Err(CommitRefusal::StateChanged("test".to_string()))
        })
        .unwrap();
    assert_eq!(
        outcome,
        CommitOutcome::Refused(CommitRefusal::StateChanged("test".to_string()))
    );
    let dag = dag_storage.get_representation().unwrap();
    assert_eq!(dag.last_finalized_block(), genesis.block_hash);
    assert!(!dag.is_finalized(&b1.block_hash).unwrap());
    assert!(dag_storage.lfb_pointer().unwrap().is_none());
    assert!(dag_storage
        .pending_finalization_events()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn an_unpublished_commit_survives_a_restart_with_its_epoch() {
    use block_storage::rust::dag::finalization_commit::CommitOutcome;
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, _genesis, _b1, b2, b3) = chain_of_three(&mut kvm).await;

    let CommitOutcome::Committed(first) = dag_storage
        .commit_lfb(b2.block_hash.clone(), 0.5, |_, _| Ok(()))
        .unwrap()
    else {
        panic!("expected a commit");
    };
    dag_storage
        .mark_events_published(first.commit_epoch)
        .unwrap();
    let CommitOutcome::Committed(second) = dag_storage
        .commit_lfb(b3.block_hash.clone(), 0.5, |_, _| Ok(()))
        .unwrap()
    else {
        panic!("expected a commit");
    };
    assert_eq!(second.commit_epoch, 2);
    drop(dag_storage);

    let restarted = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    let pending = restarted.pending_finalization_events().unwrap();
    assert_eq!(pending, vec![second.clone()]);
    assert_eq!(
        restarted
            .get_representation()
            .unwrap()
            .last_finalized_block(),
        b3.block_hash
    );
    restarted
        .mark_events_published(second.commit_epoch)
        .unwrap();
    assert!(restarted.pending_finalization_events().unwrap().is_empty());
}

#[tokio::test]
async fn commit_lfb_refuses_a_block_not_in_the_dag() {
    use block_storage::rust::dag::finalization_commit::{CommitOutcome, CommitRefusal};
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, genesis, _b1, _b2, _b3) = chain_of_three(&mut kvm).await;

    // A fabricated hash never inserted into the dag. commit_lfb must short-
    // circuit with NotInDag before invoking the validate closure.
    let orphan: BlockHash = BlockHash::from(vec![0xAAu8; 32]);
    let mut validate_called = false;
    let outcome = dag_storage
        .commit_lfb(orphan.clone(), 0.5, |_, _| {
            validate_called = true;
            Ok(())
        })
        .unwrap();
    assert_eq!(outcome, CommitOutcome::Refused(CommitRefusal::NotInDag));
    assert!(
        !validate_called,
        "a candidate missing from the dag must be refused before validation runs",
    );
    let dag = dag_storage.get_representation().unwrap();
    assert_eq!(
        dag.last_finalized_block(),
        genesis.block_hash,
        "a refused commit must leave the LFB unchanged",
    );
    assert!(
        dag_storage.lfb_pointer().unwrap().is_none(),
        "a refused commit must not install an LFB pointer",
    );
}

#[tokio::test]
async fn the_lfb_pointer_never_moves_down() {
    use block_storage::rust::dag::finalization_commit::CommitOutcome;
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, _genesis, b1, _b2, b3) = chain_of_three(&mut kvm).await;

    let committed = |outcome: CommitOutcome| matches!(outcome, CommitOutcome::Committed(_));
    assert!(committed(
        dag_storage
            .commit_lfb(b3.block_hash.clone(), 0.5, |_, _| Ok(()))
            .unwrap()
    ));
    assert!(committed(
        dag_storage
            .commit_lfb(b1.block_hash.clone(), 0.5, |_, _| Ok(()))
            .unwrap()
    ));
    let pointer = dag_storage.lfb_pointer().unwrap().unwrap();
    assert_eq!(pointer.hash.0, b3.block_hash);
    assert_eq!(pointer.commit_epoch, 2);
}

#[tokio::test]
async fn the_in_memory_mirror_matches_a_fresh_load_from_the_stores() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    let mut kvm = InMemoryStoreManager::new();
    let genesis = genesis_block();
    let validator_a = Validator::from(vec![0xa1; 65]);
    let validator_b = Validator::from(vec![0xb1; 65]);
    let block_from = |number: i64, parents: Vec<BlockHash>, sender: &Validator, seq: i32| {
        let mut block = chain_block(number, parents);
        block.sender = sender.clone();
        block.seq_num = seq;
        block
    };
    let a1 = block_from(1, vec![genesis.block_hash.clone()], &validator_a, 1);
    let b1 = block_from(1, vec![genesis.block_hash.clone()], &validator_b, 1);
    let a2 = block_from(2, vec![a1.block_hash.clone()], &validator_a, 2);
    let b2 = block_from(2, vec![b1.block_hash.clone()], &validator_b, 2);
    let mut bad = b2.clone();
    bad.block_hash = BlockHash::from(vec![0xb2; 32]);

    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    dag_storage.insert(&genesis, InsertMode::Approved).unwrap();
    dag_storage.insert(&a1, InsertMode::Normal).unwrap();
    dag_storage.insert(&b1, InsertMode::Normal).unwrap();
    dag_storage.insert(&a2, InsertMode::Normal).unwrap();
    dag_storage.insert(&b2, InsertMode::Normal).unwrap();
    dag_storage
        .insert(&bad, InsertMode::Equivocation {
            sibling: b2.block_hash.clone(),
        })
        .unwrap();

    let live = dag_storage.get_representation().unwrap();
    assert_eq!(
        live.latest_message_hashes().get(&validator_a),
        Some(&a2.block_hash)
    );
    assert_eq!(
        live.equivocations_of(&validator_b)
            .unwrap()
            .iter()
            .map(|metadata| (metadata.block_hash.clone(), metadata.sender.clone()))
            .collect::<HashMap<_, _>>(),
        HashMap::from([(bad.block_hash.clone(), validator_b.clone())])
    );
    assert!(dag_storage.contains_block(&a2.block_hash));
    assert!(!dag_storage.contains_block(&BlockHash::from(vec![0x42; 32])));
    assert_eq!(live.equivocations_of(&validator_b).unwrap(), vec![live
        .lookup_unsafe(&bad.block_hash)
        .unwrap()]);
    drop(dag_storage);

    let restarted = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    let loaded = restarted.get_representation().unwrap();
    assert_eq!(loaded.latest_message_hashes(), live.latest_message_hashes());
    assert_eq!(
        loaded.equivocations_of(&validator_b).unwrap(),
        live.equivocations_of(&validator_b).unwrap()
    );
}

#[tokio::test]
async fn contains_block_agrees_with_the_representation_through_bootstrap() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    let mut kvm = InMemoryStoreManager::new();
    let dag_storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    let genesis = genesis_block();
    let b1 = chain_block(1, vec![genesis.block_hash.clone()]);
    let reference = |hash: &BlockHash| {
        dag_storage
            .get_representation()
            .and_then(|dag| dag.contains(hash))
            .unwrap_or(false)
    };
    let steps: [Option<(&BlockMessage, InsertMode)>; 3] = [
        None,
        Some((&genesis, InsertMode::Approved)),
        Some((&b1, InsertMode::Normal)),
    ];
    for step in steps {
        if let Some((block, mode)) = step {
            dag_storage.insert(block, mode).unwrap();
        }
        for hash in [&genesis.block_hash, &b1.block_hash] {
            assert_eq!(dag_storage.contains_block(hash), reference(hash));
        }
    }
    assert!(dag_storage.contains_block(&b1.block_hash));
}

#[tokio::test]
async fn the_order_floor_moves_on_its_own_and_bounds_the_lfb() {
    use block_storage::rust::dag::finalization_commit::{
        CommitOutcome, CommitRefusal, OrderOutcome,
    };
    let mut kvm = InMemoryStoreManager::new();
    let (dag_storage, genesis, b1, b2, b3) = chain_of_three(&mut kvm).await;
    assert_eq!(dag_storage.order_floor().unwrap(), genesis.block_hash);

    let OrderOutcome::Committed(pointer) = dag_storage
        .commit_order(b2.block_hash.clone(), |_, now| {
            assert_eq!(*now, genesis.block_hash);
            Ok(())
        })
        .unwrap()
    else {
        panic!("the order floor moves");
    };
    assert_eq!((pointer.height, pointer.commit_epoch), (2, 1));
    assert_eq!(dag_storage.order_floor().unwrap(), b2.block_hash);
    assert_eq!(
        dag_storage
            .get_representation()
            .unwrap()
            .last_finalized_block(),
        genesis.block_hash,
        "the order floor does not finalize state"
    );
    assert!(dag_storage
        .pending_finalization_events()
        .unwrap()
        .is_empty());
    assert!(matches!(
        dag_storage
            .commit_order(b1.block_hash.clone(), |_, _| Ok(()))
            .unwrap(),
        OrderOutcome::Refused(CommitRefusal::NotHigher { lfb_height: 2 })
    ));

    assert!(matches!(
        dag_storage
            .commit_lfb(b3.block_hash.clone(), 0.5, |_, _| Ok(()))
            .unwrap(),
        CommitOutcome::Refused(CommitRefusal::StateChanged(_))
    ));
    assert!(matches!(
        dag_storage
            .commit_lfb(b1.block_hash.clone(), 0.5, |_, _| Ok(()))
            .unwrap(),
        CommitOutcome::Committed(_)
    ));
    dag_storage.check_floor_order().unwrap();

    let reopened = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
    assert_eq!(reopened.order_floor().unwrap(), b2.block_hash);
    assert_eq!(
        reopened
            .get_representation()
            .unwrap()
            .last_finalized_block(),
        b1.block_hash
    );
    reopened.check_floor_order().unwrap();
}
#[tokio::test]
async fn the_insert_observer_hears_each_inserted_block_once_in_every_mode() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    let (observer, mut inserted) = tokio::sync::mpsc::unbounded_channel();
    dag_storage.set_insert_observer(observer).unwrap();
    let (second_observer, _) = tokio::sync::mpsc::unbounded_channel();
    assert!(dag_storage.set_insert_observer(second_observer).is_err());

    let valid = chain_block(1, vec![genesis.block_hash.clone()]);
    let invalid = chain_block(1, vec![genesis.block_hash.clone()]);
    let settled = chain_block(1, vec![genesis.block_hash.clone()]);
    dag_storage.insert(&valid, InsertMode::Normal).unwrap();
    dag_storage
        .insert(&invalid, InsertMode::Equivocation {
            sibling: valid.block_hash.clone(),
        })
        .unwrap();
    dag_storage
        .insert(&settled, InsertMode::SettledHistory)
        .unwrap();
    dag_storage.insert(&valid, InsertMode::Normal).unwrap();
    dag_storage
        .clone()
        .insert(&genesis, InsertMode::Normal)
        .unwrap();

    let mut heard = Vec::new();
    while let Ok(hash) = inserted.try_recv() {
        heard.push(hash);
    }
    assert_eq!(heard, vec![
        valid.block_hash.clone(),
        invalid.block_hash.clone(),
        settled.block_hash.clone()
    ]);
}

#[tokio::test]
async fn the_latest_message_read_agrees_with_the_representation() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let genesis = genesis_block();
    let dag_storage = create_dag_storage(&genesis).await;
    let block = chain_block(1, vec![genesis.block_hash.clone()]);
    dag_storage.insert(&block, InsertMode::Normal).unwrap();

    let representation = dag_storage.get_representation().unwrap();
    let unknown = prost::bytes::Bytes::from_static(b"no such validator");
    for validator in [&genesis.sender, &block.sender, &unknown] {
        assert_eq!(
            dag_storage.latest_message_hash(validator).unwrap(),
            representation.latest_message_hash(validator)
        );
    }
    assert_eq!(
        dag_storage.latest_message_hash(&block.sender).unwrap(),
        Some(block.block_hash.clone())
    );
}

#[tokio::test]
async fn bigint_metadata_survives_restart() {
    let mut manager = InMemoryStoreManager::new();
    let storage = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
    let mut genesis = genesis_block();
    genesis.body.state.bonds = vec![Bond {
        validator: vec![1u8; 33].into(),
        stake: "100000000000000000000".parse().unwrap(),
    }];
    storage
        .insert(
            &genesis,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .unwrap();
    drop(storage);
    let restarted = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
    let representation = restarted.get_representation().unwrap();
    assert_eq!(
        representation
            .lookup(&genesis.block_hash)
            .unwrap()
            .unwrap()
            .weight_map
            .values()
            .next(),
        Some(&genesis.body.state.bonds[0].stake)
    );
}

#[tokio::test]
async fn bigint_metadata_reopen_rejects_out_of_range_persisted_weights() {
    use models::rust::block_hash::BlockHashSerde;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    let mut manager = InMemoryStoreManager::new();
    let storage = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
    let mut genesis = genesis_block();
    let amount = "100000000000000000000";
    genesis.body.state.bonds = vec![Bond {
        validator: vec![1u8; 33].into(),
        stake: amount.parse().unwrap(),
    }];
    storage
        .insert(
            &genesis,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .unwrap();
    drop(storage);
    let raw = manager.store("block-metadata".to_string()).await.unwrap();
    let key = bincode::serialize(&BlockHashSerde(genesis.block_hash)).unwrap();
    let mut value = raw.get_one(&key).unwrap().unwrap();
    let offset = value
        .windows(amount.len())
        .position(|bytes| bytes == amount.as_bytes())
        .unwrap();
    value[offset] = b'-';
    raw.put_one(key, value).unwrap();
    assert!(BlockDagKeyValueStorage::new(&mut manager).await.is_err());
}
