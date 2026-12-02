// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12, model M3): the imports of
// `BTreeMap`, `BlockRecordProto`, `DeployIdV6`, `prost::Message` and `U256` are new, for the
// two-envelope record test.
use std::collections::BTreeMap;
use std::sync::Arc;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): a deploy is a v6.1
// envelope. The replaced line was
// `use casper::rust::util::construct_deploy::{self, DEFAULT_SEC, DEFAULT_SEC2};`.
use casper::rust::util::construct_deploy::{DEFAULT_SEC, DEFAULT_SEC2};
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, BlockRecordProto, EnvelopeOutcome};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::record::ExecutionRecord;
use crypto::rust::private_key::PrivateKey;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1). The replaced import was
// `BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,`.
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use models::rust::deploy_id::DeployIdV6;
use prost::bytes::Bytes;
use prost::Message;
use shared::rust::u256::U256;

use crate::util::rholang::resources::with_runtime_manager;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the body entry is an
// ordered v6.1 envelope with the same signed limit and price. It was:
// fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> ProcessedDeploy {
//     ProcessedDeploy::empty(
//         construct_deploy::source_deploy(
//             term.to_string(),
//             ts,
//             Some(100_000),
//             Some(0.into()),
//             Some(sec.clone()),
//             None,
//             Some("root".to_string()),
//         )
//         .unwrap(),
//     )
// }
//
// fn block(sender: Bytes, deploys: Vec<ProcessedDeploy>) -> BlockMessage {
fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> ProcessedUserDeploy {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the price is the test
    // shard's minimum price 1, because the gate refuses a price below the shard minimum
    // (phlo_controls.rs:264). It was:
    // OfferedProcessedDeploy::ordered(super::v6_envelope(sec, ts, term, 100_000, 0))
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(sec, ts, term, 100_000, 1))
            .expect("an ordered body entry"),
    )
}

fn block(sender: Bytes, deploys: Vec<ProcessedUserDeploy>) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from_static(b"v6-block-executor"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender,
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12, model M3): the outcome, the COMM
// phlo and the stored-byte phlo of each envelope of a record, keyed by its DeployIdV6.
fn charges(record: &BlockRecord) -> BTreeMap<DeployIdV6, (EnvelopeOutcome, u64, u64)> {
    record
        .executed()
        .into_iter()
        .map(|e| (e.envelope_id, (e.outcome, e.comm_phlo, e.byte_phlo)))
        .collect()
}

#[tokio::test]
async fn a_block_record_replays_and_a_tampered_one_does_not() {
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let executor = BlockExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        let b = block(sender, vec![
            envelope("new x in { x!(1) | for (_ <- x) { Nil } }", 1, &DEFAULT_SEC),
            envelope("@\"v6-be-race\"!(1)", 2, &DEFAULT_SEC2),
            envelope("for (_ <- @\"v6-be-race\") { Nil }", 3, &DEFAULT_SEC),
        ]);

        let record = executor
            .execute(&pre_root, &b)
            .await
            .expect("the block executes");
        let outcomes: Vec<_> = record.executed().iter().map(|e| e.outcome).collect();
        assert_eq!(outcomes, vec![
            EnvelopeOutcome::Completed,
            EnvelopeOutcome::Completed,
            EnvelopeOutcome::Conflicted,
        ]);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R1):
        // the branch meter charges a COMM one Compute unit for each region occurrence of its
        // authority, and the send and the receive of this COMM are two occurrences of the
        // deployment's region at weight 1 (native_phlo_rules/execution.rs:649-696), so the COMM
        // phlo is 2 (measured 2 in test-2). It was:
        // assert_eq!(record.executed()[0].comm_phlo, 1);
        // Changed by the ca-canary merge of 2026-11-30 (DR-139 item 14; attribution, rule (ii)):
        // the send and the receive of one run form one region, so the meter charges this COMM
        // once and the COMM phlo is 1 again, as on ca-canary (measured 1 in the post-apply run of
        // 2026-11-30). It was:
        // assert_eq!(record.executed()[0].comm_phlo, 2);
        assert_eq!(record.executed()[0].comm_phlo, 1);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): the record
        // holds the stored-byte phlo. Step 5 of the merge plan re-pins this value under the branch
        // meter. The replaced line was
        // `assert!(record.executed().iter().all(|e| e.compute_phlo > 0));`.
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 18; step 5, re-pin R1,
        // S1a pins that move): the pin is the rule, not a byte figure. The settlement balances,
        // and at price 1 the compute wallet receives the stored-byte phlo of the charged entries.
        // It was:
        // assert!(record.executed().iter().all(|e| e.byte_phlo > 0));
        let settlement = record
            .settlement()
            .expect("the record holds its settlement");
        assert!(settlement.is_balanced(), "{settlement:?}");
        let stored = record.executed().iter().fold(0u64, |sum, e| {
            sum.checked_add(e.byte_phlo)
                .expect("the byte phlo is small")
        });
        assert_eq!(settlement.compute_credit, U256::from_u64(stored));
        assert_eq!(record.pre_root(), &pre_root);
        assert_ne!(record.mid_root(), &pre_root);
        assert!(!record.system_deploys().is_empty());

        let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
        assert_eq!(decoded, record);
        let post = executor
            .replay(&decoded, &b)
            .await
            .expect("the record replays");
        assert_eq!(&post, record.post_root());

        let mut proto_bytes = record.encode().to_vec();
        let mid = record.mid_root().clone();
        let at = proto_bytes
            .windows(mid.len())
            .position(|w| w == mid.as_ref())
            .unwrap();
        proto_bytes[at] ^= 1;
        let forged = BlockRecord::decode(&proto_bytes).expect("still well formed");
        assert!(executor.replay(&forged, &b).await.is_err());

        let mut reordered = b.clone();
        reordered.body.deploys.swap(0, 1);
        assert!(executor.replay(&record, &reordered).await.is_err());
    })
    .await
    .unwrap();
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12, model M3 `RecordReplay`): two v6.1
// envelopes in one block store on one channel. The record keys each entry by the envelope's
// DeployIdV6, so both envelopes run and replay accepts the honest record (HonestRecordAccepted).
// Each envelope has the same charge in either block order (OrderIndependentCharge). Replay refuses
// a record with a changed charge or a changed settlement (RecordedEqualsRecomputed). Replay also
// refuses a record that gives both envelopes one key. A key by the legacy signature does that,
// because the signature is empty for every v6.1 envelope (the failing configuration
// KeyByLegacySig).
#[tokio::test]
async fn a_two_envelope_record_keys_each_entry_by_deploy_id_and_replays() {
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let executor = BlockExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5): two runs that
        // send integers on one channel conflict (exit_spec.rs:622-626), and runs that send
        // strings on one channel append and both complete (exit_spec.rs:615-621). The test needs
        // both envelopes to complete. It was:
        // let first = envelope("@\"v6-be-m3\"!(1)", 1, &DEFAULT_SEC);
        // let second = envelope("@\"v6-be-m3\"!(2)", 2, &DEFAULT_SEC2);
        let first = envelope("@\"v6-be-m3\"!(\"a\")", 1, &DEFAULT_SEC);
        let second = envelope("@\"v6-be-m3\"!(\"b\")", 2, &DEFAULT_SEC2);
        let ids: Vec<DeployIdV6> = [&first, &second]
            .into_iter()
            .map(|entry| {
                DeployIdV6::try_from(entry.identity_bytes())
                    .expect("a v6.1 entry is named by its DeployIdV6")
            })
            .collect();
        assert_ne!(ids[0], ids[1]);
        let b = block(sender.clone(), vec![first.clone(), second.clone()]);

        let record = executor
            .execute(&pre_root, &b)
            .await
            .expect("the block executes");
        assert_eq!(record.envelope_ids(), ids.as_slice());
        let executed = record.executed();
        assert_eq!(
            executed.iter().map(|e| e.envelope_id).collect::<Vec<_>>(),
            ids
        );
        assert!(executed
            .iter()
            .all(|e| e.outcome == EnvelopeOutcome::Completed));
        assert_eq!(
            record
                .gate()
                .iter()
                .map(|g| g.deploy_id)
                .collect::<Vec<_>>(),
            ids
        );
        let post = executor
            .replay(&record, &b)
            .await
            .expect("the honest record replays");
        assert_eq!(&post, record.post_root());

        let mut reversed = block(sender, vec![second, first]);
        reversed.block_hash = Bytes::from_static(b"v6-block-executor-reversed");
        let reversed_record = executor
            .execute(&pre_root, &reversed)
            .await
            .expect("the reversed block executes");
        assert_eq!(charges(&reversed_record), charges(&record));
        let reversed_post = executor
            .replay(&reversed_record, &reversed)
            .await
            .expect("the honest reversed record replays");
        assert_eq!(&reversed_post, reversed_record.post_root());

        let mut changed_charge =
            BlockRecordProto::decode(record.encode()).expect("the record proto decodes");
        changed_charge.entries[1].comm_phlo = changed_charge.entries[1]
            .comm_phlo
            .checked_add(1)
            .expect("the COMM phlo is small");
        let changed_charge =
            BlockRecord::decode(&changed_charge.encode_to_vec()).expect("still well formed");
        assert!(executor.replay(&changed_charge, &b).await.is_err());

        let mut settlement = record
            .settlement()
            .expect("the record holds its settlement")
            .clone();
        settlement.proposer_credit = settlement
            .proposer_credit
            .checked_add(U256::from_u64(1))
            .expect("the credit is within range");
        let changed_settlement = record.clone().with_settlement(settlement);
        assert!(executor.replay(&changed_settlement, &b).await.is_err());

        let mut one_key =
            BlockRecordProto::decode(record.encode()).expect("the record proto decodes");
        let key = one_key.entries[0].envelope_id.clone();
        one_key.entries[1].envelope_id = key.clone();
        if let Some(gate) = one_key.gate.get_mut(1) {
            gate.deploy_id = key;
        }
        let refused = match BlockRecord::decode(&one_key.encode_to_vec()) {
            Ok(one_key) => executor.replay(&one_key, &b).await.is_err(),
            Err(_) => true,
        };
        assert!(
            refused,
            "a record that gives both envelopes one key is accepted"
        );
    })
    .await
    .unwrap();
}
