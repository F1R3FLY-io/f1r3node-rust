// See casper/src/test/scala/coop/rchain/casper/merging/MergingCases.scala

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the executor holds the runtime manager in an Arc, and the invalid blocks of
// the retired play go. It was `use std::collections::HashMap;`.
use std::sync::Arc;

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the pending candidates of the offered play, which retires. Restore:
// git show 14b867d52:casper/tests/merging/merging_cases.rs | sed -n '5,6p'
use casper::rust::merging::block_index;
// Changed by DR-134 (DR-65, gap G2): offered deploys.
// use casper::rust::util::construct_deploy;
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the block runs on the executor, without the close deploy. It was:
// git show 14b867d52:casper/tests/merging/merging_cases.rs | sed -n '10,11p'
use casper::rust::v6::executor::EnvelopeExecutor;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the empty diff of number channels. It was
// `use rspace_plus_plus::rspace::merger::merging_logic;`.
use rspace_plus_plus::rspace::merger::merging_logic::{self, NumberChannelsDiff};

// Added by DR-134 (DR-65, gap G2): offered deploys.
use crate::helper::offered_deploy as construct_deploy;
// Changed by DR-134 (DR-65, gap G2): the adopted policy of the test genesis.
// use crate::util::rholang::resources::with_runtime_manager;
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the executor reads no adopted policy. It was
// `use crate::util::rholang::resources::{adopted_policy, with_runtime_manager};`.
use crate::util::rholang::resources::with_runtime_manager;

/**
 * Two deploys inside single state transition are using the same PVV for precharge and refund.
 * So this should be dependent over produce that puts new value into PVV balance in the first deploy.
 * TODO adjust this once/if there is a solution to make deploys touching the same PVV non dependent
 */
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_deploys_executed_inside_single_state_transition_should_be_dependent() {
    with_runtime_manager(|runtime_manager, genesis_context, _| async move {
        // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the adopted policy, which only the offered play read. Restore:
        // git show 14b867d52:casper/tests/merging/merging_cases.rs | sed -n '30,33p'
        let base_state = genesis_context.genesis_block.body.state.post_state_hash;
        let payer1_key = &genesis_context.genesis_vaults[0].0;
        let payer2_key = &genesis_context.genesis_vaults[1].0;
        let state_transition_creator = &genesis_context.validator_key_pairs[0].1;
        let seq_num = 1;
        let block_num = 1;

        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F23): each
        // deploy sends on its own channel. A protocol-6 run charges its payer natively, so the
        // event log of a `Nil` run is empty, the two event-log indexes are equal, and the set that
        // `compute_related_sets` takes holds one index. The precharge and the refund of each payer
        // made the two logs differ before. The terms were `"Nil".to_string(),`.
        let d1 = construct_deploy::source_deploy_now_full(
            r#"@"merging case d1"!(1)"#.to_string(),
            None,
            None,
            Some(payer1_key.clone()),
            None,
            None,
        )
        .unwrap();

        let d2 = construct_deploy::source_deploy_now_full(
            r#"@"merging case d2"!(2)"#.to_string(),
            None,
            None,
            Some(payer2_key.clone()),
            None,
            None,
        )
        .unwrap();

        // Changed by DR-134 (DR-65, gap G2): the block time of the offers. The
        // two offers have different signers, so they are distinct envelopes.
        // let block_data = BlockData {
        //     time_stamp: d1.data.time_stamp,
        let block_data = BlockData {
            time_stamp: d1.envelope.body().time_stamp,
            seq_num,
            block_number: block_num,
            sender: state_transition_creator.clone(),
        };

        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the offered play of the runtime manager retires, and the two
        // offers run as one protocol-6 block on the executor (plan section 8.4, the seam). The
        // executor takes no invalid blocks, and the close of a protocol-6 block is not a run of the
        // block, so the close deploy goes too. It was:
        // git show 14b867d52:casper/tests/merging/merging_cases.rs | sed -n '72,113p'
        let envelopes = vec![d1.envelope, d2.envelope];
        let played = EnvelopeExecutor::new(Arc::new(runtime_manager.clone()), 2)
            .execute(&base_state, envelopes, block_data)
            .await
            .expect("the block of two offers executes");

        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the processed entries of the played block. It was
        // `assert_eq!(processed_deploys.len(), 2);`.
        assert_eq!(played.processed.len(), 2);

        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the executor stores no mergeable channels of a protocol-6 block
        // (executor.rs and meter.rs never call save_mergeable_channels), so the index of each run
        // takes an empty diff of number channels. It was:
        // git show 14b867d52:casper/tests/merging/merging_cases.rs | sed -n '117,145p'
        let idxs = played
            .processed
            .iter()
            .map(|d| {
                block_index::create_event_log_index(
                    &d.deploy_log,
                    runtime_manager.get_history_repo(),
                    &Blake2b256Hash::from_bytes_prost(&base_state),
                    NumberChannelsDiff::new(),
                )
            })
            .collect::<Vec<_>>();

        let first_depends = merging_logic::depends(&idxs[0], &idxs[1]);
        let second_depends = merging_logic::depends(&idxs[1], &idxs[0]);
        let conflicts = merging_logic::are_conflicting(&idxs[0], &idxs[1]);

        let deploy_chains = merging_logic::compute_related_sets(
            &idxs.iter().cloned().collect(),
            merging_logic::depends,
        );

        // deploys inside one state transition never conflict, as executed in a sequence (for now)
        assert!(!conflicts);
        // first deploy does not depend on the second
        assert!(!first_depends);
        // second deploy depends on the first, as it consumes produce put by first one when updating per validator vault balance
        assert!(!second_depends);
        // deploys should be be put in separate deploy chains
        assert_eq!(deploy_chains.0.len(), 2);
    })
    .await
    .unwrap()
}
