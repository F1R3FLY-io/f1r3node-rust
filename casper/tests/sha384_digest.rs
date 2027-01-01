use casper::rust::util::proto_util::{block_commitment, commitment_hash, hash_block};
use crypto::rust::suite::active::{active_digest_id, active_digest_len, set_active_digest};
use crypto::rust::suite::ids::{BackendId, DigestId};
use models::rust::block_hash;
use models::rust::casper::protocol::casper_message::{
    BlockCommitment, BlockMessage, Body, F1r3flyState, Header, Justification,
};
use prost::bytes::Bytes;

#[ctor::ctor]
fn use_sha_384() {
    set_active_digest(DigestId::Sha384, BackendId::AwsLc)
        .expect("SHA-384 is set before the first use of the digest");
}

#[path = "engine/wal_payload_sync_spec.rs"]
mod wal_payload_sync_spec;

#[path = "engine/snapshot_sync_spec.rs"]
mod snapshot_sync_spec;

fn block() -> BlockMessage {
    BlockMessage {
        signatures: Vec::new(),
        block_hash: Bytes::new(),
        header: Header {
            parents_hash_list: vec![Bytes::from(vec![0xAA; 48])],
            timestamp: 1_700_000_000_000,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::from(vec![1u8; 48]),
                post_state_hash: Bytes::from(vec![2u8; 48]),
                bonds: vec![],
                block_number: 7,
            },
            deploys: vec![],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![Justification {
            validator: Bytes::from(vec![3u8; 65]).into(),
            latest_block_hash: Bytes::from(vec![4u8; 48]),
        }],
        sender: Bytes::from(vec![3u8; 65]).into(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: "secp256k1".to_string(),
        shard_id: "test-shard".to_string(),
        extra_bytes: Bytes::new(),
    }
}

#[test]
fn the_process_digest_is_sha_384() {
    assert_eq!(active_digest_id(), DigestId::Sha384);
    assert_eq!(active_digest_len(), 48);
    assert_eq!(block_hash::length(), 48);
}

#[test]
fn a_block_hash_is_48_bytes_and_does_not_change_between_calls() {
    let b = block();
    let hash = hash_block(&b);
    assert_eq!(hash.len(), 48);
    assert_eq!(hash, hash_block(&b));
}

#[test]
fn every_root_in_the_commitment_is_48_bytes() {
    let commitment = block_commitment(&block());
    assert_eq!(commitment.bonds_root.len(), 48);
    assert_eq!(commitment.justifications_root.len(), 48);
    assert_eq!(commitment.rejected_root.len(), 48);
    assert_eq!(commitment.applied_from_scope_root.len(), 48);
    assert_eq!(commitment.deploys_root.len(), 48);
    assert_eq!(commitment.deploys_root.as_bytes(), &[0u8; 48][..]);
    assert_ne!(commitment.justifications_root.as_bytes(), &[0u8; 48][..]);
}

#[test]
fn the_commitment_gives_the_block_hash_after_a_wire_round_trip() {
    let b = block();
    let commitment = block_commitment(&b);
    let restored =
        BlockCommitment::from_proto(commitment.to_proto()).expect("48-byte roots are accepted");
    assert_eq!(restored, commitment);
    assert_eq!(commitment_hash(&restored), hash_block(&b));
}

#[test]
fn a_commitment_with_a_32_byte_root_is_refused() {
    let mut proto = block_commitment(&block()).to_proto();
    proto.bonds_root = Bytes::from(vec![0u8; 32]);
    let error = BlockCommitment::from_proto(proto).expect_err("a 32-byte root is refused");
    assert!(error.contains("32 bytes, not 48"), "{error}");
}

#[test]
fn a_change_in_a_committed_field_changes_the_block_hash() {
    let b = block();
    let hash = hash_block(&b);

    let mut other = b.clone();
    other.body.state.post_state_hash = Bytes::from(vec![9u8; 48]);
    assert_ne!(hash_block(&other), hash);

    let mut other = b.clone();
    other.justifications[0].latest_block_hash = Bytes::from(vec![9u8; 48]);
    assert_ne!(hash_block(&other), hash);

    let mut other = b;
    other.seq_num = 2;
    assert_ne!(hash_block(&other), hash);
}

#[test]
fn a_footprint_channel_is_48_bytes() {
    use casper::rust::v6::footprint::{Footprint, FootprintCellProto, READ};

    let cell = |length: usize| FootprintCellProto {
        channel: Bytes::from(vec![5u8; length]),
        access: READ,
    };
    let footprint = Footprint::from_proto(vec![cell(48)]).expect("a 48-byte channel is accepted");
    assert_eq!(footprint.to_proto(), vec![cell(48)]);
    let error = Footprint::from_proto(vec![cell(32)]).expect_err("a 32-byte channel is refused");
    assert!(error.contains("48 bytes"), "{error}");
}

#[test]
fn only_a_suite_with_the_process_digest_can_start() {
    use casper::rust::v6::resource_policy::activate_suite;
    use crypto::rust::suite::ids::SuiteId;

    assert_eq!(
        activate_suite(Some(SuiteId::Cnsa2V1), BackendId::AwsLc),
        Ok(())
    );
    for suite in [SuiteId::Classical1, SuiteId::Pq1, SuiteId::Hybrid1] {
        let error = activate_suite(Some(suite), BackendId::AwsLc).unwrap_err();
        assert!(error.contains("cannot start in this process"), "{error}");
    }
    let error = activate_suite(None, BackendId::AwsLc).unwrap_err();
    assert!(
        error.starts_with("a shard without a suite cannot start"),
        "{error}"
    );
}
