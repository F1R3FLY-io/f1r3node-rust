use crypto::rust::suite::backend::DEFAULT_BACKEND;
use crypto::rust::suite::ids::DigestId;
use rspace_plus_plus::rspace::hashing::storage_digest::set_storage_digest;

#[ctor::ctor]
fn select_sha_384() {
    set_storage_digest(DigestId::Sha384, DEFAULT_BACKEND)
        .expect("the storage digest is set before the first hash");
}

#[path = "export_import_tests.rs"]
mod export_import_tests;
#[path = "history/mod.rs"]
mod history;
#[path = "hot_store_spec.rs"]
mod hot_store_spec;
#[path = "install_test.rs"]
mod install_test;
#[path = "replay_rspace_tests.rs"]
mod replay_rspace_tests;
#[path = "state_walk_tests.rs"]
mod state_walk_tests;
#[path = "storage_actions_test.rs"]
mod storage_actions_test;

mod sha_384 {
    use std::sync::Arc;

    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::hashing::storage_digest::{
        storage_digest_id, storage_digest_len,
    };
    use rspace_plus_plus::rspace::history::cold_gc::ColdGc;
    use rspace_plus_plus::rspace::history::cold_gc_lmdb::LmdbColdGc;
    use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
    use rspace_plus_plus::rspace::history::radix_tree::{
        Item, Node, empty_node, encode, hash_node, try_decode,
    };
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
    use shared::rust::store::key_value_store::KeyValueStore;

    use super::*;

    const SHA_384_OF_ABC: &str = "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
                                  8086072ba1e7cc2358baeca134c825a7";
    const SHA_384_OF_NOTHING: &str = "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da\
                                      274edebfe76f65fbd51ad2f14898b95b";

    fn put_node(store: &dyn KeyValueStore, node: &Node) -> Blake2b256Hash {
        let (hash, bytes) = hash_node(node);
        store.put(vec![(hash.clone(), bytes)]).unwrap();
        Blake2b256Hash::from_bytes(hash)
    }

    fn two_leaf_node() -> (Node, Blake2b256Hash, Blake2b256Hash) {
        let leaf_a = Blake2b256Hash::new(b"leaf a");
        let leaf_b = Blake2b256Hash::new(b"leaf b");
        let mut node = empty_node();
        node[0] = Item::Leaf {
            prefix: vec![0x01],
            value: leaf_a.bytes(),
        };
        node[1] = Item::Leaf {
            prefix: vec![0x02],
            value: leaf_b.bytes(),
        };
        (node, leaf_a, leaf_b)
    }

    #[test]
    fn the_storage_digest_of_this_binary_is_sha_384() {
        assert_eq!(storage_digest_id(), DigestId::Sha384);
        assert_eq!(storage_digest_len(), 48);
    }

    #[test]
    fn a_different_digest_is_refused() {
        assert!(set_storage_digest(DigestId::Blake2b256, DEFAULT_BACKEND).is_err());
        assert_eq!(storage_digest_id(), DigestId::Sha384);
    }

    #[test]
    fn a_storage_hash_is_the_sha_384_digest() {
        let hash = Blake2b256Hash::new(b"abc");
        assert_eq!(hash.bytes().len(), 48);
        assert_eq!(hex::encode(hash.bytes()), SHA_384_OF_ABC);
    }

    #[test]
    fn the_empty_root_is_the_sha_384_digest_of_the_empty_node() {
        assert!(encode(&empty_node()).is_empty());
        assert_eq!(hex::encode(RadixHistory::empty_root_node_hash().bytes()), SHA_384_OF_NOTHING);
    }

    #[test]
    fn a_node_with_48_byte_values_keeps_its_bytes_through_the_codec() {
        let (mut node, leaf_a, _) = two_leaf_node();
        node[7] = Item::NodePtr {
            prefix: vec![0xAA; 127],
            ptr: leaf_a.bytes(),
        };
        let bytes = encode(&node);
        assert_eq!(bytes.len(), (2 + 1 + 48) * 2 + 2 + 127 + 48);
        assert_eq!(try_decode(&bytes).unwrap(), node);
    }

    #[test]
    fn a_node_with_a_32_byte_value_is_refused_by_the_decoder() {
        let mut bytes = vec![0x00, 0x01, 0x01];
        bytes.extend(vec![0x5C; 32]);
        assert!(try_decode(&bytes).is_err());
    }

    #[test]
    fn the_cold_sweep_keeps_live_leaves_and_removes_the_orphan() {
        let (node, leaf_a, leaf_b) = two_leaf_node();
        let history: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let root = put_node(history.as_ref(), &node);
        let orphan = Blake2b256Hash::new(b"orphan");
        let cold_key = |hash: &Blake2b256Hash| bincode::serialize(hash).unwrap();
        assert_eq!(cold_key(&leaf_a).len(), 8 + 48);

        let cold: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        cold.put(vec![
            (cold_key(&leaf_a), vec![0x01]),
            (cold_key(&leaf_b), vec![0x02]),
            (cold_key(&orphan), vec![0x99]),
        ])
        .unwrap();

        let gc = LmdbColdGc::new(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        );
        let previous = RadixHistory::empty_root_node_hash();
        gc.on_checkpoint(&root, &previous, history.as_ref())
            .unwrap();
        assert_eq!(gc.refcount(&leaf_a).unwrap(), 1);

        let report = gc.sweep(cold.as_ref()).unwrap();
        assert_eq!(report.scanned, 3);
        assert_eq!(report.deleted, 1);
        assert!(cold.get_one(&cold_key(&leaf_a)).unwrap().is_some());
        assert!(cold.get_one(&cold_key(&leaf_b)).unwrap().is_some());
        assert!(cold.get_one(&cold_key(&orphan)).unwrap().is_none());
    }
}
