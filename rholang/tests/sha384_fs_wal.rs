use crypto::rust::suite::active::set_active_digest;
use crypto::rust::suite::ids::{BackendId, DigestId};

#[ctor::ctor]
fn use_sha_384() {
    set_active_digest(DigestId::Sha384, BackendId::AwsLc)
        .expect("SHA-384 is set before the first use of the digest");
}

#[path = "fs_wal_spec.rs"]
mod fs_wal_spec;

#[path = "fileio_replay_spec.rs"]
mod fileio_replay_spec;

mod sha_384 {
    use std::path::PathBuf;

    use crypto::rust::suite::active::{active_digest_id, active_digest_len};
    use crypto::rust::suite::ids::DigestId;
    use crypto::rust::suite::value::DigestValue;
    use rholang::rust::interpreter::io::snapshot::{
        decode_wal_slice, encode_wal_slice, hashes_sidecar_path, read_hashes_sidecar,
        read_snapshot_bytes, referenced_payload_hashes, snapshot_blob, snapshot_path,
        write_snapshot,
    };
    use rholang::rust::interpreter::io::snapshot_chunk::{
        build_merkle_proof, chunk_snapshot, empty_snapshot_root, snapshot_merkle_root,
        verify_chunk_hash, verify_merkle_proof,
    };
    use rholang::rust::interpreter::io::wal::{
        no_ack_hash, PayloadRef, WalEntry, WalOp, WalOutcome,
    };

    fn entry(i: u8) -> WalEntry {
        WalEntry {
            op: WalOp::Write,
            path: PathBuf::from(format!("/tmp/f{i}.txt")),
            extra_path: None,
            offset: Some(u64::from(i)),
            length: Some(3),
            payload_ref: Some(PayloadRef::hash(&[i, i, i])),
            mode_bits: None,
            owner: None,
            group: None,
            outcome: WalOutcome::Success,
        }
    }

    #[test]
    fn the_process_digest_is_sha_384() {
        assert_eq!(active_digest_id(), DigestId::Sha384);
        assert_eq!(active_digest_len(), 48);
    }

    #[test]
    fn a_payload_hash_is_48_bytes() {
        let PayloadRef::Hash(hash) = PayloadRef::hash(b"payload") else {
            panic!("the hash constructor gives a hash");
        };
        assert_eq!(hash.len(), 48);
        assert_eq!(no_ack_hash().as_bytes(), &[0u8; 48][..]);
    }

    #[test]
    fn a_wal_slice_with_48_byte_hashes_decodes_to_the_same_entries() {
        let entries: Vec<WalEntry> = (0u8..5).map(entry).collect();
        let bytes = encode_wal_slice(&entries);
        assert_eq!(
            decode_wal_slice(&bytes).expect("the slice decodes"),
            entries
        );
        assert!(decode_wal_slice(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn a_snapshot_is_written_and_read_by_its_48_byte_root() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let entries: Vec<WalEntry> = (0u8..9).map(entry).collect();
        let blob = snapshot_blob(&entries);
        assert_eq!(blob.root.len(), 48);
        assert_eq!(blob.merkle_root.len(), 48);

        let (path, root, merkle_root) =
            write_snapshot(dir.path(), &entries).expect("the snapshot is written");
        assert_eq!(root, blob.root);
        assert_eq!(merkle_root, blob.merkle_root);
        assert_eq!(path, snapshot_path(dir.path(), &root));
        let name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .expect("a file name");
        assert_eq!(name.len(), 96);

        let bytes = read_snapshot_bytes(dir.path(), &root).expect("the snapshot is read");
        assert_eq!(
            decode_wal_slice(&bytes).expect("the snapshot decodes"),
            entries
        );

        let other = DigestValue::zero(48);
        assert!(read_snapshot_bytes(dir.path(), &other).is_err());
    }

    #[test]
    fn the_hash_list_beside_a_snapshot_holds_48_byte_hashes() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let entries: Vec<WalEntry> = (0u8..4).map(entry).collect();
        let (_, root, _) = write_snapshot(dir.path(), &entries).expect("the snapshot is written");
        let expected = referenced_payload_hashes(&entries);
        assert_eq!(expected.len(), 4);
        assert!(expected.iter().all(|hash| hash.len() == 48));
        let found =
            read_hashes_sidecar(&hashes_sidecar_path(dir.path(), &root)).expect("the list is read");
        assert_eq!(found, expected);
    }

    #[test]
    fn chunk_proofs_verify_against_a_48_byte_root() {
        assert_eq!(empty_snapshot_root().as_bytes(), &[0u8; 48][..]);
        assert_eq!(snapshot_merkle_root(&[]), empty_snapshot_root());

        let bytes: Vec<u8> = (0..9_500_000u32).map(|i| (i % 251) as u8).collect();
        let chunks = chunk_snapshot(&bytes);
        assert_eq!(chunks.len(), 3);
        let hashes: Vec<DigestValue> = chunks.iter().map(|chunk| chunk.hash).collect();
        let root = snapshot_merkle_root(&hashes);
        assert_eq!(root.len(), 48);
        for chunk in &chunks {
            assert_eq!(chunk.hash.len(), 48);
            assert!(verify_chunk_hash(chunk));
            let proof = build_merkle_proof(&hashes, chunk.index).expect("the index is in range");
            assert!(verify_merkle_proof(&root, &chunk.hash, &proof));
            assert!(!verify_merkle_proof(
                &DigestValue::zero(48),
                &chunk.hash,
                &proof
            ));
        }
    }
}
