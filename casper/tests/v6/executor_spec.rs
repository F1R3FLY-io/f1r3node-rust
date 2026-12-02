// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R2): the
// storage test pins the settlement rule instead of a comparison with dev's run, so the imports of
// that run are unused, and `U256` is new for the rule. It was:
// use std::collections::HashMap;
// use std::sync::Arc;
//
// use casper::rust::rholang::runtime::RuntimeOps;
// use casper::rust::util::construct_deploy::{self, DEFAULT_PUB, DEFAULT_SEC, DEFAULT_SEC2};
// use casper::rust::v6::executor::EnvelopeExecutor;
// use crypto::rust::private_key::PrivateKey;
// use crypto::rust::signatures::signed::Signed;
// use models::rust::casper::protocol::casper_message::DeployData;
// use models::rust::deploy_envelope::DeployEnvelope;
// use rholang::rust::interpreter::rho_runtime::RhoRuntime;
// use rholang::rust::interpreter::system_processes::BlockData;
// use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use std::sync::Arc;

use casper::rust::util::construct_deploy::{DEFAULT_PUB, DEFAULT_SEC, DEFAULT_SEC2};
use casper::rust::v6::executor::EnvelopeExecutor;
use crypto::rust::private_key::PrivateKey;
use models::rust::deploy_envelope::DeployEnvelope;
use rholang::rust::interpreter::system_processes::BlockData;
use shared::rust::u256::U256;

use crate::util::rholang::resources::with_runtime_manager;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the executor runs v6.1
// envelopes, and the legacy deploy remains for dev's run in the storage test. The replaced line
// was `fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> Signed<DeployData> {`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R2): the
// storage test no longer runs dev's runtime, so the legacy deploy is unused. It was:
// fn legacy(term: &str, ts: i64, sec: &PrivateKey) -> Signed<DeployData> {
//     construct_deploy::source_deploy(
//         term.to_string(),
//         ts,
//         Some(100_000),
//         Some(0.into()),
//         Some(sec.clone()),
//         None,
//         Some("root".to_string()),
//     )
//     .unwrap()
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): a v6.1 envelope with the
// same signed limit and price.
fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> DeployEnvelope {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the price is the test
    // shard's minimum price 1, because the gate refuses a price below the shard minimum
    // (phlo_controls.rs:264). It was:
    // super::v6_envelope(sec, ts, term, 100_000, 0)
    super::v6_envelope(sec, ts, term, 100_000, 1)
}

fn block_data() -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: DEFAULT_PUB.clone(),
        seq_num: 1,
    }
}

#[tokio::test]
async fn execute_and_replay_agree_and_record_comm_and_compute_phlo() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let envelopes = vec![
            envelope(
                "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }",
                1,
                &DEFAULT_SEC,
            ),
            envelope("@\"v6-shared\"!(7)", 2, &DEFAULT_SEC2),
            envelope("new y in { y!(3) }", 3, &DEFAULT_SEC),
        ];

        let executed = executor
            .execute(&pre_root, envelopes, block_data())
            .await
            .expect("the block executes");
        assert_eq!(executed.runs.len(), 3);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R2):
        // the branch meter charges a COMM one Compute unit for each region occurrence of its
        // authority, and each of the two COMMs on `x` has two occurrences of the deployment's
        // region at weight 1 (native_phlo_rules/execution.rs:649-696), so the COMM phlo is 4
        // (measured 4 in test-2). It was:
        // assert_eq!(executed.runs[0].comm_phlo, 2);
        // Changed by the ca-canary merge of 2026-11-30 (DR-139 item 14; attribution, rule (ii)):
        // the send and the receive of one run form one region, so the meter charges each of the
        // two COMMs on `x` once and the COMM phlo is 2 again, as on ca-canary (measured 2 in the
        // post-apply run of 2026-11-30). It was:
        // assert_eq!(executed.runs[0].comm_phlo, 4);
        assert_eq!(executed.runs[0].comm_phlo, 2);
        assert_eq!(executed.runs[1].comm_phlo, 0);
        assert_eq!(executed.runs[2].comm_phlo, 0);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): a run holds
        // its stored-byte phlo. Step 5 of the merge plan re-pins this value under the branch
        // meter. The replaced line was
        // `assert!(executed.runs.iter().all(|run| run.compute_phlo > 0));`.
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 18; step 5, re-pin R2,
        // S1a pins that move): the pin is the rule, not a byte figure. The settlement balances,
        // and at price 1 the compute wallet receives the stored-byte phlo of the runs. It was:
        // assert!(executed.runs.iter().all(|run| run.byte_phlo > 0));
        assert!(
            executed.settlement.is_balanced(),
            "{:?}",
            executed.settlement
        );
        let stored = executed.runs.iter().fold(0u64, |sum, run| {
            sum.checked_add(run.byte_phlo)
                .expect("the byte phlo is small")
        });
        assert_eq!(executed.settlement.compute_credit, U256::from_u64(stored));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run
        // holds its failure class (S5). The line was `assert!(executed.runs.iter().all(|run| !run.failed));`.
        assert!(executed.runs.iter().all(|run| !run.failed()));
        assert_eq!(executed.merged, vec![true, true, true]);
        assert_ne!(executed.mid_root, pre_root);

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays");
        assert_eq!(replayed.mid_root, executed.mid_root);
        assert_eq!(replayed.merged, executed.merged);
        for (recorded, again) in executed.runs.iter().zip(&replayed.runs) {
            assert_eq!(recorded.recorded().mismatch(again), None);
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_conflicting_envelope_loses_in_block_order() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let envelopes = vec![
            envelope("@\"v6-race\"!(1)", 1, &DEFAULT_SEC),
            envelope("for (_ <- @\"v6-race\") { Nil }", 2, &DEFAULT_SEC2),
        ];
        let executed = executor
            .execute(&pre_root, envelopes, block_data())
            .await
            .expect("the block executes");
        assert_eq!(executed.merged, vec![true, false]);

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays");
        assert_eq!(replayed.mid_root, executed.mid_root);
        assert_eq!(replayed.merged, executed.merged);
    })
    .await
    .unwrap();
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, decision O-7): the
// test now checks that the settlement balances, that the compute wallet receives the stored-byte
// phlo of the runs, and that replay agrees, and its name says so. It was:
// async fn envelopes_pay_only_the_storage_they_leave_and_replay_agrees() {
#[tokio::test]
async fn the_settlement_balances_credits_the_stored_byte_phlo_and_replay_agrees() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let pre_root = genesis.body.state.post_state_hash.clone();
        let matched = "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }";
        let mixed = "new x, p, k in { x!!(1) | for (_ <- x) { Nil } | for (_ <- x) { Nil } | \
                     p!(2) | for (_ <<- p) { Nil } | contract k(@n) = { Nil } | k!(3) | k!(4) }";

        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, re-pin R2):
        // the test pins the settlement rule below instead of a comparison with dev's cost, so
        // dev's run is unused. It was:
        // let mut dev = RuntimeOps::new(runtime_manager.spawn_runtime().await.unwrap());
        // dev.runtime
        //     .reset(&Blake2b256Hash::from_bytes_prost(&pre_root))
        //     .await
        //     .unwrap();
        // dev.runtime.set_block_data(block_data()).await;
        // dev.runtime.set_invalid_blocks(HashMap::new()).await;
        // let (dev_matched, _) = dev
        //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced line was
        //     // `.process_deploy(envelope(matched, 1, &DEFAULT_SEC))`.
        //     .process_deploy(legacy(matched, 1, &DEFAULT_SEC))
        //     .await
        //     .unwrap();

        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let executed = executor
            .execute(
                &pre_root,
                vec![
                    envelope(matched, 1, &DEFAULT_SEC),
                    envelope(mixed, 2, &DEFAULT_SEC2),
                ],
                block_data(),
            )
            .await
            .expect("the block executes");
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the run
        // holds its failure class (S5). The line was `assert!(executed.runs.iter().all(|run| !run.failed));`.
        assert!(executed.runs.iter().all(|run| !run.failed()));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131). Step 5 of
        // the merge plan re-pins this comparison under the branch meter. The replaced line was
        // `assert!(executed.runs[0].compute_phlo < dev_matched.cost.cost);`.
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 18; step 5, re-pin R2,
        // S1a pins that move): the comparison with dev's cost does not hold under the branch
        // meter (it failed in test-2), and the design re-pins this site to the settlement rule:
        // the settlement balances, and at price 1 the compute wallet receives the stored-byte
        // phlo of the runs. It was:
        // assert!(executed.runs[0].byte_phlo < dev_matched.cost.cost);
        assert!(
            executed.settlement.is_balanced(),
            "{:?}",
            executed.settlement
        );
        let stored = executed.runs.iter().fold(0u64, |sum, run| {
            sum.checked_add(run.byte_phlo)
                .expect("the byte phlo is small")
        });
        assert_eq!(executed.settlement.compute_credit, U256::from_u64(stored));

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays with the same storage charge");
        assert_eq!(replayed.mid_root, executed.mid_root);
        for (recorded, again) in executed.runs.iter().zip(&replayed.runs) {
            assert_eq!(recorded.recorded().mismatch(again), None);
        }
    })
    .await
    .unwrap();
}
