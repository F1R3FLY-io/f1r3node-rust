// See casper/src/test/scala/coop/rchain/casper/util/rholang/RuntimeManagerTest.scala

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the invalid-block maps of the runtime manager's offered compute and replay and
// the maps of the retired DAG-merge tests; no remaining test uses a map. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3,3p'
// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; plan
// section 8.4): the protocol-6 executor shares the runtime manager.
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the insert modes of the DAG inserts of the retired merge tests; no remaining
// test inserts a block. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '6,6p'
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the offered compute of the runtime manager retires, so no test passes pending
// candidates. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '7,8p'
use casper::rust::errors::CasperError;
use casper::rust::rholang::replay_runtime::ReplayRuntimeOps;
use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::util::construct_deploy;
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): an import
// whose only user, `balance_deploy_should_compute_rev_balances`, retires. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '13,13p'
use casper::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
// Disabled by DR-134 (DR-66 item 3): both system deploys are deleted with the
// legacy meter.
// use casper::rust::util::rholang::costacc::pre_charge_deploy::PreChargeDeploy;
// use casper::rust::util::rholang::costacc::refund_deploy::RefundDeploy;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the replay failures of the runtime manager's offered replay, which the tests
// no longer match. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '19,19p'
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::system_deploy::SystemDeployTrait;
use casper::rust::util::rholang::system_deploy_result::SystemDeployResult;
use casper::rust::util::rholang::system_deploy_user_error::SystemDeployUserError;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the close seeds of the runtime manager's offered plays, which retire; the
// protocol-6 executor runs no close. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '24,24p'
// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; plan
// section 8.4): the tests play and replay offers on the protocol-6 executor and read the records of
// protocol-6 blocks.
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::run::EnvelopeRun;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
// Disabled by DR-134 (DR-65, gap G2): only the disabled legacy helpers
// `compute_state` and `replay_compute_state` below named a body-only deploy.
// use crypto::rust::signatures::signed::Signed;
// Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.3; review F5): the cost of an offered processed deploy, which the tests no longer lower.
// Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '29,29p'
use models::rust::block::state_hash::StateHash;
// Changed by DR-134 (DR-66 item 1): offered compute returns processed user
// deploys.
// use models::rust::casper::protocol::casper_message::{
//     DeployData, ProcessedDeploy, ProcessedSystemDeploy,
// };
// Changed by DR-134 (DR-65, gap G2): `DeployData` and `ProcessedDeploy` served
// only the disabled legacy helpers below.
// use models::rust::casper::protocol::casper_message::{
//     DeployData, ProcessedDeploy, ProcessedSystemDeploy, ProcessedUserDeploy,
// };
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the tests read the processed envelopes of the protocol-6 executor, and they
// pass envelopes to it. It was:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '41,41p'
use models::rust::casper::protocol::casper_message::ProcessedSystemDeploy;
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::utils::{new_elist_par, new_gint_par, new_gstring_par};
// Changed by DR-134 (DR-66 item 3): `Cost` and `Env` served only the disabled
// legacy parse-charge test.
// use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
// use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::nesting::MAX_NESTING_DEPTH;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;

// Added by DR-134 (DR-66 item 1): offered deploys. The legacy builder stays
// for the exploratory reads, the legacy-meter tests and the tests that need
// gap G2.
use crate::helper::offered_deploy;
use crate::helper::offered_deploy::OfferedDeploy;
// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): the multi-parent tests run on a protocol-6 network.
use crate::helper::test_node::TestNode;
use crate::helper::v6_network;
use crate::util::genesis_builder::GenesisContext;
// Changed by DR-134 (DR-66 item 1): the adopted policy of the test genesis.
// use crate::util::rholang::resources::with_runtime_manager;
use crate::util::rholang::resources::{adopted_policy, with_runtime_manager};

enum SystemDeployReplayResult<A> {
    ReplaySucceeded {
        state_hash: StateHash,
        result: A,
    },
    ReplayFailed {
        system_deploy_error: SystemDeployUserError,
    },
}

// Disabled by DR-134 (DR-65, gap G2): the last callers of these two legacy
// helpers, `replay_attribution_preserves_success_failure_and_cache_paths` and
// the legacy-meter tests, now use the offered helpers below or are disabled.
// Protocol 6 refuses the body-only deploys that these helpers play.
// async fn compute_state(
//     runtime_manager: &mut RuntimeManager,
//     genesis_context: &GenesisContext,
//     deploy: Signed<DeployData>,
//     state_hash: &StateHash,
// ) -> (StateHash, ProcessedDeploy) {
//     let time_stamp = deploy.data.time_stamp;
//     let (new_state_hash, processed_deploys, _extra) = runtime_manager
//         .compute_state(
//             state_hash,
//             vec![deploy],
//             Vec::new(), // No system deploys
//             BlockData {
//                 time_stamp,
//                 block_number: 0,
//                 sender: genesis_context.validator_pks()[0].clone(),
//                 seq_num: 0,
//             },
//             None,
//         )
//         .await
//         .unwrap();
//
//     let result = processed_deploys.into_iter().next().unwrap();
//     (new_state_hash, result)
// }
//
// async fn replay_compute_state(
//     runtime_manager: &mut RuntimeManager,
//     genesis_context: &GenesisContext,
//     processed_deploy: ProcessedDeploy,
//     state_hash: &StateHash,
// ) -> Result<StateHash, CasperError> {
//     let time_stamp = processed_deploy.deploy.data.time_stamp;
//     runtime_manager
//         .replay_compute_state(
//             state_hash,
//             vec![processed_deploy],
//             Vec::new(),
//             &BlockData {
//                 time_stamp,
//                 block_number: 0,
//                 sender: genesis_context.validator_pks()[0].clone(),
//                 seq_num: 0,
//             },
//             None,
//             false,
//         )
//         .await
// }

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the offered compute and replay of the runtime manager retire. The two helpers
// play one offer as a protocol-6 block on the executor and replay it from its recorded runs and
// gate entries; play returns the settled root with the executed block, and the replay checks the
// settled root of play. It was:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '128,195p'
async fn compute_offered_state(
    runtime_manager: &mut RuntimeManager,
    genesis_context: &GenesisContext,
    deploy: OfferedDeploy,
    state_hash: &StateHash,
) -> (StateHash, ExecutedBlock) {
    let block_data = offered_block_data(genesis_context, deploy.envelope.body().time_stamp);
    let played = execute_offers(
        runtime_manager,
        vec![deploy.envelope],
        state_hash,
        block_data,
    )
    .await;
    (played.settled_root.clone(), played)
}

async fn replay_offered_state(
    runtime_manager: &mut RuntimeManager,
    genesis_context: &GenesisContext,
    played: ExecutedBlock,
    state_hash: &StateHash,
    expected_post_state: &StateHash,
) -> Result<StateHash, CasperError> {
    let time_stamp = played.processed[0].envelope.body().time_stamp;
    let block_data = offered_block_data(genesis_context, time_stamp);
    let replayed = replay_offers(runtime_manager, &played, state_hash, block_data).await?;
    match replayed.settled_root == expected_post_state {
        true => Ok(replayed.settled_root),
        false => Err(CasperError::RuntimeError(format!(
            "the replay settled at {} and play at {}",
            hex::encode(&replayed.settled_root),
            hex::encode(expected_post_state)
        ))),
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; plan
// section 8.4): the block data of a block of one offer, the play of envelopes as one protocol-6
// block on the executor (plan section 8.4, the seam), and the replay of a played block from its
// recorded runs and gate entries.
fn offered_block_data(genesis_context: &GenesisContext, time_stamp: i64) -> BlockData {
    BlockData {
        time_stamp,
        block_number: 0,
        sender: genesis_context.validator_pks()[0].clone(),
        seq_num: 0,
    }
}

async fn execute_offers(
    runtime_manager: &RuntimeManager,
    envelopes: Vec<DeployEnvelope>,
    pre_state: &StateHash,
    block_data: BlockData,
) -> ExecutedBlock {
    EnvelopeExecutor::new(Arc::new(runtime_manager.clone()), 2)
        .execute(pre_state, envelopes, block_data)
        .await
        .expect("the protocol-6 block executes")
}

async fn replay_offers(
    runtime_manager: &RuntimeManager,
    played: &ExecutedBlock,
    pre_state: &StateHash,
    block_data: BlockData,
) -> Result<ExecutedBlock, CasperError> {
    EnvelopeExecutor::new(Arc::new(runtime_manager.clone()), 2)
        .replay(
            pre_state,
            played.processed.clone(),
            &played.gate.entries,
            block_data,
        )
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_parameters_compute_and_replay_the_same_state() {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signed::Cosigned;
    use models::rust::cost_protocol_limits::offered_funded_v6_limits;
    use models::rust::deploy_envelope::DeployEnvelopeRef;
    use models::rust::deploy_parameters::{DeployMapEntry, DeployParameter, RholangValue};
    use models::rust::signed_phlo_deploy::OfferedFundedDeploy;

    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let pre_state = genesis_block.body.state.post_state_hash;
            let offer = offered_deploy::source_deploy_now_full(
                "new input(`rho:deploy:param:input`) in { @\"parameter-result\"!(*input) }".into(),
                Some(1_000_000),
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let DeployEnvelopeRef::OfferedFunded(offer) = offer.envelope.view() else {
                panic!("expected an offer");
            };
            let mut data = offer.data.body().clone();
            data.parameters = vec![DeployParameter {
                name: "input".into(),
                value: RholangValue::Tuple(vec![
                    RholangValue::Nil,
                    RholangValue::Uri("rho:io:stdout".into()),
                    RholangValue::List(vec![RholangValue::Int(-1), RholangValue::Bytes(vec![255])]),
                    RholangValue::Set(vec![RholangValue::Int(2), RholangValue::Int(1)]),
                    RholangValue::Map(vec![DeployMapEntry {
                        key: RholangValue::String("key".into()),
                        value: RholangValue::Bool(false),
                    }]),
                ]),
            }];
            let payload = OfferedFundedDeploy::new(
                data,
                offer.data.funding_intent().to_vec(),
                offer.data.phlo_limit(),
                offer.data.phlo_price(),
                offered_funded_v6_limits().envelope.payload,
            )
            .unwrap();
            let signed = Cosigned::create_single_envelope(
                payload,
                Box::new(Secp256k1),
                construct_deploy::DEFAULT_SEC.clone(),
            )
            .unwrap();
            let deploy = OfferedDeploy::from_proto(OfferedFundedDeploy::to_proto(&signed).unwrap());
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): play gives the executed protocol-6 block, whose offer
            // completes, and the offer's envelope makes the round trip through its proto form
            // before the replay. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '250,254p'
            let (post_state, mut processed) =
                compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &pre_state)
                    .await;
            assert_eq!(
                processed.outcomes,
                vec![EnvelopeOutcome::Completed],
                "{:?}",
                processed.runs
            );
            let entry = &mut processed.processed[0];
            let proto = entry.envelope.to_proto().expect("the offer encodes");
            entry.envelope = DeployEnvelope::from_proto(proto, offered_funded_v6_limits().envelope)
                .expect("the offer decodes");
            let replay_state = replay_offered_state(
                &mut runtime_manager,
                &genesis_context,
                processed,
                &pre_state,
                &post_state,
            )
            .await
            .unwrap();
            assert_ne!(post_state, pre_state);
            assert_eq!(replay_state, post_state);
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn comput_state_should_charge_for_deploys() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let gen_post_state = genesis_block.body.state.post_state_hash;
            let source = r#"
            new rl(`rho:registry:lookup`), listOpsCh in {
                rl!(`rho:lang:listOps`, *listOpsCh) |
                for(x <- listOpsCh){
                    Nil
                }
            }
            "#;

            // TODO: Prohibit negative gas prices and gas limits in deploys. - OLD
            // TODO: Make minimum maximum yield for deploy parameter of node. - OLD
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploy = construct_deploy::source_deploy_now_full(
            let deploy = offered_deploy::source_deploy_now_full(
                source.to_string(),
                Some(100000),
                None,
                None,
                None,
                None,
            )
            .unwrap();

            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let (new_state_hash, processed_deploy) = compute_state(
            let (new_state_hash, processed_deploy) = compute_offered_state(
                &mut runtime_manager,
                &genesis_context,
                deploy,
                &gen_post_state,
            )
            .await;

            // Changed by DR-134 (DR-66 item 1): the offered replay checks the
            // post-state that play computed.
            // let replay_state_hash = replay_compute_state(
            //     &mut runtime_manager,
            //     &genesis_context,
            //     processed_deploy,
            //     &gen_post_state,
            // )
            let replay_state_hash = replay_offered_state(
                &mut runtime_manager,
                &genesis_context,
                processed_deploy,
                &gen_post_state,
                &new_state_hash,
            )
            .await
            .unwrap();

            assert!(new_state_hash != gen_post_state && replay_state_hash == new_state_hash);
        },
    )
    .await
    .unwrap()
}

fn bitmask_flags_deploy(body: &str) -> OfferedDeploy {
    offered_deploy::source_deploy_now_full(
        format!(r#"new t(`rho:system:bitmaskMergeableTag`) in {{ {body} }}"#),
        Some(1_000_000),
        None,
        None,
        None,
        None,
    )
    .unwrap()
}

async fn play_and_replay_bitmask_deploy(
    runtime_manager: &mut RuntimeManager,
    genesis_context: &GenesisContext,
    body: &str,
    state_hash: &StateHash,
) -> (StateHash, bool) {
    let (new_state_hash, processed_deploy) = compute_offered_state(
        runtime_manager,
        genesis_context,
        bitmask_flags_deploy(body),
        state_hash,
    )
    .await;
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the executed block gives the outcome of the offer, and a bitmask deploy
    // completes or fails as a user failure (meter.rs `reject_bitmask_clears`). It was:
    // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '360,360p'
    let is_failed = match processed_deploy.outcomes.as_slice() {
        [EnvelopeOutcome::Completed] => false,
        [EnvelopeOutcome::UserFailure] => true,
        outcomes => panic!("a bitmask deploy completes or fails: {outcomes:?}"),
    };
    let replay_state_hash = replay_offered_state(
        runtime_manager,
        genesis_context,
        processed_deploy,
        state_hash,
        &new_state_hash,
    )
    .await
    .unwrap();
    assert_eq!(replay_state_hash, new_state_hash);
    (new_state_hash, is_failed)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deploy_that_clears_bitmask_or_bits_fails_in_play_and_replay() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let gen_post_state = genesis_block.body.state.post_state_hash;
            let rewrite = |value: i64| {
                format!(r#"for (@_ <- @(*t, "flags-534")) {{ @(*t, "flags-534")!({value}) }}"#)
            };

            let (with_flags, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"@(*t, "flags-534")!(5)"#,
                &gen_post_state,
            )
            .await;
            assert!(!failed);

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                &rewrite(4),
                &with_flags,
            )
            .await;
            assert!(
                failed,
                "clearing bit 0 of a BitmaskOr channel must fail the deploy"
            );

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                &rewrite(7),
                &with_flags,
            )
            .await;
            assert!(
                !failed,
                "setting bits on a BitmaskOr channel must still succeed"
            );

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"@(*t, "own-534")!(5) | for (@_ <- @(*t, "own-534")) { @(*t, "own-534")!(4) }"#,
                &with_flags,
            )
            .await;
            assert!(!failed, "a deploy may clear bits it set itself");

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"for (@_ <- @(*t, "flags-534")) { Nil }"#,
                &with_flags,
            )
            .await;
            assert!(
                failed,
                "consuming a BitmaskOr value without putting it back must fail"
            );

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"for (@_ <- @(*t, "flags-534")) { @(*t, "flags-534")!({"k": 1}) }"#,
                &with_flags,
            )
            .await;
            assert!(
                failed,
                "replacing a BitmaskOr value with non-numeric data must fail"
            );

            let (with_join, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"for (@_ <- @(*t, "flags-534") & @_ <- @"go-534") { Nil }"#,
                &with_flags,
            )
            .await;
            assert!(!failed);
            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"@"go-534"!(Nil)"#,
                &with_join,
            )
            .await;
            assert!(
                failed,
                "draining a BitmaskOr value through a waiting join must fail"
            );
        },
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_at_the_nesting_limit_is_stored_read_back_and_replayed() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered
            // deploys): both deploys are offers. It was:
            // let store = construct_deploy::source_deploy_now_full(
            let store = offered_deploy::source_deploy_now_full(
                format!(
                    r#"new loop in {{
                         contract loop(@x, @n) = {{
                           if (n > 0) {{ loop!([x], n - 1) }} else {{ @"deep-value"!(x) }}
                         }} |
                         loop!(0, {})
                       }}"#,
                    MAX_NESTING_DEPTH - 8
                ),
                None,
                None,
                None,
                None,
                None,
            )
            .expect("the store offer");
            // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered
            // deploys). It was:
            // let read = construct_deploy::source_deploy_now_full(
            let read = offered_deploy::source_deploy_now_full(
                r#"for (@x <- @"deep-value") { @"deep-value-read"!(x) }"#.to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .expect("the read offer");

            let mut state = genesis_block.body.state.post_state_hash;
            for deploy in [store, read] {
                // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered
                // deploys): the offered compute and replay run under the
                // adopted policy of the test genesis, and the replay checks the
                // post-state that play computed. It was:
                // let (next, processed) =
                //     compute_state(&mut runtime_manager, &genesis_context, deploy, &state).await;
                // assert!(!processed.is_failed, "{:?}", processed.system_deploy_error);
                // let replayed =
                //     replay_compute_state(&mut runtime_manager, &genesis_context, processed, &state)
                //         .await
                //         .unwrap();
                let (next, processed) =
                    compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &state)
                        .await;
                // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section
                // 1; review F5; plan section 8.4): the offer completes in the executed block. It
                // was:
                // sed -n '529,529p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__util__rholang__runtime_manager_test.rs
                assert_eq!(
                    processed.outcomes,
                    vec![EnvelopeOutcome::Completed],
                    "{processed:?}"
                );
                let replayed = replay_offered_state(
                    &mut runtime_manager,
                    &genesis_context,
                    processed,
                    &state,
                    &next,
                )
                .await
                .expect("the offered replay");
                assert_eq!(replayed, next);
                state = next;
            }

            let mut expected = new_gint_par(0, Vec::new(), false);
            for _ in 0..MAX_NESTING_DEPTH - 8 {
                expected =
                    new_elist_par(vec![expected], Vec::new(), false, None, Vec::new(), false);
            }
            let read_back = runtime_manager
                .get_data(
                    state,
                    &new_gstring_par("deep-value-read".to_string(), Vec::new(), false),
                )
                .await
                .unwrap();
            assert_eq!(read_back, vec![expected]);
        },
    )
    .await
    .unwrap()
}

// Disabled by the ca-canary merge of 2026-11-25 (ruling D1, DR-131): the
// reducer's match is unlimited and uncharged. Cost accounting meters only COMMs
// and stored bytes, so a match has no per-step charge and the 100,000-phlo case
// cannot run out of phlo. The test and its helper are kept as they came from
// ca-canary; restore with
// `git show 3c5d4fe4c:casper/tests/util/rholang/runtime_manager_test.rs`.
// /// `match { 0 | … | ints-1 | "s0" | … | "s9" } { { String | … | rest } => … }`
// /// with ten `String` connectives: each scans past every int, so the match
// /// needs work that grows with `ints` and the cost ten times over.
// fn ten_string_connectives_match(ints: usize) -> String {
//     let target = (0..ints)
//         .map(|i| i.to_string())
//         .chain((0..10).map(|i| format!("\"s{i}\"")))
//         .collect::<Vec<_>>()
//         .join(" | ");
//     let pattern = ["String"; 10].join(" | ");
//     format!(
//         r#"match {{ {target} }} {{ {{ {pattern} | rest }} => {{ @"matched"!(1) }} _ => {{ @"unmatched"!(1) }} }}"#
//     )
// }
//
// /// A `match` is charged per step: with the phlo for its steps it matches, and
// /// without it the deploy fails out of phlo; both replay identically.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn a_match_is_charged_per_step_and_replays_identically() {
//     with_runtime_manager(
//         |mut runtime_manager, genesis_context, genesis_block| async move {
//             for (phlo_limit, fails) in [(1_000_000, false), (100_000, true)] {
//                 let state = genesis_block.body.state.post_state_hash.clone();
//                 let deploy = construct_deploy::source_deploy_now_full(
//                     ten_string_connectives_match(1000),
//                     Some(phlo_limit),
//                     None,
//                     None,
//                     None,
//                     None,
//                 )
//                 .unwrap();
//                 let (next, processed) =
//                     compute_state(&mut runtime_manager, &genesis_context, deploy, &state).await;
//                 assert_eq!(processed.is_failed, fails, "phlo limit {phlo_limit}");
//                 let replayed =
//                     replay_compute_state(&mut runtime_manager, &genesis_context, processed, &state)
//                         .await
//                         .unwrap();
//                 assert_eq!(replayed, next);
//                 if !fails {
//                     let taken = runtime_manager
//                         .get_data(
//                             next,
//                             &new_gstring_par("matched".to_string(), Vec::new(), false),
//                         )
//                         .await
//                         .unwrap();
//                     assert_eq!(taken, vec![new_gint_par(1, Vec::new(), false)]);
//                 }
//             }
//         },
//     )
//     .await
//     .unwrap()
// }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploys_failing_on_the_nesting_limit_replay_identically() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let state = genesis_block.body.state.post_state_hash;
            let too_deep_at_runtime = "new loop in { contract loop(@x, @n) = { if (n > 0) { loop!([x], n - 1) } else { @0!(x) } } | loop!(0, 1000) }".to_string();
            let too_deep_to_compile = format!(
                "@0!({}0{})",
                "[".repeat(MAX_NESTING_DEPTH + 1),
                "]".repeat(MAX_NESTING_DEPTH + 1)
            );
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): each source has its protocol-6 outcome. The value built
            // too deep at run time fails the run as a user failure, and the gate refuses the term
            // that does not compile, so that offer does not run (meter.rs `classify`, gate.rs
            // `Refusal::InvalidTerms`). It was:
            // git show 3c5d4fe4c:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '480,480p'
            for (source, expected) in [
                (too_deep_at_runtime, EnvelopeOutcome::UserFailure),
                (too_deep_to_compile, EnvelopeOutcome::NotRun),
            ] {
                // Changed by the ca-canary merge of 2026-11-25 (DR-134, offered
                // deploys): the deploy is an offer, computed and replayed under
                // the adopted policy of the test genesis. It was:
                // let deploy = construct_deploy::source_deploy_now_full(
                //     source, None, None, None, None, None,
                // )
                // .unwrap();
                // let (next, processed) =
                //     compute_state(&mut runtime_manager, &genesis_context, deploy, &state).await;
                // assert!(processed.is_failed);
                // let cost = processed.cost;
                // let replayed = replay_compute_state(
                //     &mut runtime_manager,
                //     &genesis_context,
                //     processed,
                //     &state,
                // )
                // .await
                // .unwrap();
                let deploy =
                    offered_deploy::source_deploy_now_full(source, None, None, None, None, None)
                        .expect("the offer");
                let (next, processed) =
                    compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &state)
                        .await;
                // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section
                // 1; review F5; plan section 8.4): the outcome of the offer and the COMM and
                // stored-byte phlo of its run. It was:
                // sed -n '662,663p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__util__rholang__runtime_manager_test.rs
                assert_eq!(processed.outcomes, vec![expected]);
                let cost = processed.runs[0].phlo_used();
                let replayed = replay_offered_state(
                    &mut runtime_manager,
                    &genesis_context,
                    processed,
                    &state,
                    &next,
                )
                .await
                .expect("the offered replay");
                assert_eq!(replayed, next, "replay of a deploy costing {cost:?}");
            }
        },
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bitmask_or_writes_that_keep_every_bit_still_succeed() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let gen_post_state = genesis_block.body.state.post_state_hash;

            let (with_leaf, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"@(*t, "leaf-534")!(0)"#,
                &gen_post_state,
            )
            .await;
            assert!(!failed);

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"for (@_ <- @(*t, "leaf-534")) { @(*t, "leaf-534")!({"k": 1}) }"#,
                &with_leaf,
            )
            .await;
            assert!(!failed, "a zero bitmap may become a TreeHashMap leaf");

            let (_, failed) = play_and_replay_bitmask_deploy(
                &mut runtime_manager,
                &genesis_context,
                r#"new insert(`rho:registry:insertArbitrary`), uri in { insert!("value-534", *uri) }"#,
                &gen_post_state,
            )
            .await;
            assert!(!failed, "a registry insert must still succeed");
        },
    )
    .await
    .unwrap()
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the play-budget tests `an_exhausted_play_budget_still_carries_exactly_one_deploy` and
// `an_ample_play_budget_carries_the_whole_pool` with their probe offers. Their property is the play
// budget of the runtime manager's play of user deploys. DR-134 refused that play for body-only
// deploys, D.1 retires it for offers, and the base runtime ignores the budget (runtime.rs
// `_play_budget`); the protocol-6 engine and proposer have no play budget (the F5 list names each
// test). Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '512,691p'

async fn compare_successful_system_deploys<S: SystemDeployTrait, F>(
    runtime_manager: &mut RuntimeManager,
    genesis_context: &GenesisContext,
    start_state: &StateHash,
    play_system_deploy: &mut S,
    replay_system_deploy: &mut S,
    result_assertion: F,
) -> Result<StateHash, CasperError>
where
    F: Fn(&S::Result) -> bool,
    <S as SystemDeployTrait>::Result: PartialEq,
{
    let runtime = runtime_manager.spawn_runtime().await.unwrap();
    {
        runtime
            .set_block_data(BlockData {
                time_stamp: 0,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            })
            .await;
    }

    let mut runtime_ops = RuntimeOps::new(runtime);
    let play_system_result = runtime_ops
        .play_system_deploy(start_state, play_system_deploy)
        .await?;

    match play_system_result {
        SystemDeployResult::PlaySucceeded {
            state_hash: final_play_state_hash,
            processed_system_deploy,
            mergeable_channels: _,
            result: play_result,
        } => {
            result_assertion(&play_result);

            let replay_runtime = runtime_manager.spawn_replay_runtime().await.unwrap();
            {
                replay_runtime
                    .set_block_data(BlockData {
                        time_stamp: 0,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    })
                    .await;
            }

            let replay_runtime_ops = ReplayRuntimeOps::new_from_runtime(replay_runtime);
            let replay_system_result = exec_replay_system_deploy(
                replay_runtime_ops,
                start_state,
                replay_system_deploy,
                &processed_system_deploy,
            )
            .await?;

            match replay_system_result {
                SystemDeployReplayResult::ReplaySucceeded {
                    state_hash: final_replay_state_hash,
                    result: replay_result,
                } => {
                    assert!(final_play_state_hash == final_replay_state_hash);
                    assert!(play_result == replay_result);
                    Ok(final_replay_state_hash)
                }

                SystemDeployReplayResult::ReplayFailed {
                    system_deploy_error,
                } => panic!(
                    "Unexpected user error during replay: {:?}",
                    system_deploy_error
                ),
            }
        }

        SystemDeployResult::PlayFailed {
            processed_system_deploy,
        } => panic!(
            "Unexpected system error during play: {:?}",
            processed_system_deploy
        ),
    }
}

async fn exec_replay_system_deploy<S: SystemDeployTrait>(
    mut replay_runtime_ops: ReplayRuntimeOps,
    state_hash: &StateHash,
    system_deploy: &mut S,
    processed_system_deploy: &ProcessedSystemDeploy,
) -> Result<SystemDeployReplayResult<S::Result>, CasperError> {
    let expected_failure = match processed_system_deploy {
        ProcessedSystemDeploy::Failed { error_msg, .. } => Some(error_msg.clone()),
        _ => None,
    };

    replay_runtime_ops
        .rig_system_deploy(processed_system_deploy)
        .await?;
    replay_runtime_ops
        .runtime_ops
        .runtime
        .reset(&Blake2b256Hash::from_bytes_prost(state_hash))
        .await?;

    let (value, eval_res) = replay_runtime_ops
        .replay_system_deploy_internal(system_deploy, &expected_failure)
        .await?;

    replay_runtime_ops
        .check_replay_data_with_fix(eval_res.errors.is_empty())
        .await?;

    match (value, eval_res) {
        (Either::Right(result), _) => {
            let checkpoint = replay_runtime_ops
                .runtime_ops
                .runtime
                .create_checkpoint()
                .await;

            Ok(SystemDeployReplayResult::ReplaySucceeded {
                state_hash: checkpoint.root.to_bytes_prost(),
                result,
            })
        }

        (Either::Left(error), _) => Ok(SystemDeployReplayResult::ReplayFailed {
            system_deploy_error: error,
        }),
    }
}

// Unchanged by the dev merge of 2026-11-18 (DR-138, class d): dev's only change
// here gives the legacy pre-charge and refund amounts the `TokenAmount` type.
// DR-134 deleted those deploys, so the test stays disabled.
// Disabled by DR-134 (DR-66 item 3, user answer Q6 "Delete"): this test plays
// the PreChargeDeploy and RefundDeploy system deploys of the legacy meter. The
// meter and both deploys are deleted. The offered settlement covers the same
// behavior: the payer pays the measured cost and keeps the rest, checked by
// a_failed_offered_deploy_keeps_its_charge_when_its_block_is_a_merged_branch
// (casper/tests/api/offered_funded_api_test.rs) and
// general_wallet_cost_settlement_advances_both_cursors_once
// (casper/tests/util/rholang/cost_vault_settlement_test.rs).
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn pre_charge_deploy_should_reduce_user_account_balance_by_correct_amount() {
//     with_runtime_manager(
//         |mut runtime_manager, genesis_context, genesis_block| async move {
//             let user_pk = construct_deploy::DEFAULT_PUB.clone();
//             let state_hash_0 = compare_successful_system_deploys(
//                 &mut runtime_manager,
//                 &genesis_context,
//                 &genesis_block.body.state.post_state_hash,
//                 &mut PreChargeDeploy {
//                     charge_amount: 9000000,
//                     pk: user_pk.clone(),
//                     rand: Blake2b512Random::create_from_bytes(&[0]),
//                 },
//                 &mut PreChargeDeploy {
//                     charge_amount: 9000000,
//                     pk: user_pk.clone(),
//                     rand: Blake2b512Random::create_from_bytes(&[0]),
//                 },
//                 |_| true,
//             )
//             .await
//             .unwrap();
//
//             let state_hash_1 = compare_successful_system_deploys(
//                 &mut runtime_manager,
//                 &genesis_context,
//                 &state_hash_0,
//                 &mut CheckBalance {
//                     pk: user_pk.clone(),
//                     rand: Blake2b512Random::create_from_bytes(&[1]),
//                 },
//                 &mut CheckBalance {
//                     pk: user_pk.clone(),
//                     rand: Blake2b512Random::create_from_bytes(&[1]),
//                 },
//                 |result| *result == 0,
//             )
//             .await
//             .unwrap();
//
//             let state_hash_2 = compare_successful_system_deploys(
//                 &mut runtime_manager,
//                 &genesis_context,
//                 &state_hash_1,
//                 &mut RefundDeploy {
//                     refund_amount: 9000000,
//                     rand: Blake2b512Random::create_from_bytes(&[2]),
//                 },
//                 &mut RefundDeploy {
//                     refund_amount: 9000000,
//                     rand: Blake2b512Random::create_from_bytes(&[2]),
//                 },
//                 |_| true,
//             )
//             .await
//             .unwrap();
//
//             let _ = compare_successful_system_deploys(
//                 &mut runtime_manager,
//                 &genesis_context,
//                 &state_hash_2,
//                 &mut CheckBalance {
//                     pk: user_pk.clone(),
//                     rand: Blake2b512Random::create_from_bytes(&[3]),
//                 },
//                 &mut CheckBalance {
//                     pk: user_pk,
//                     rand: Blake2b512Random::create_from_bytes(&[3]),
//                 },
//                 |result| *result == 9000000,
//             )
//             .await
//             .unwrap();
//         },
//     )
//     .await
//     .unwrap()
// }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_block_should_make_epoch_change_and_reward_validator() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let _ = compare_successful_system_deploys(
                &mut runtime_manager,
                &genesis_context,
                &genesis_block.body.state.post_state_hash,
                &mut CloseBlockDeploy {
                    initial_rand: Blake2b512Random::create_from_bytes(&[0]),
                },
                &mut CloseBlockDeploy {
                    initial_rand: Blake2b512Random::create_from_bytes(&[0]),
                },
                |_| true,
            )
            .await
            .unwrap();
        },
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_block_replay_should_fail_with_different_random_seed() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let res = compare_successful_system_deploys(
                &mut runtime_manager,
                &genesis_context,
                &genesis_block.body.state.post_state_hash,
                &mut CloseBlockDeploy {
                    initial_rand: Blake2b512Random::create_from_bytes(&[0]),
                },
                &mut CloseBlockDeploy {
                    initial_rand: Blake2b512Random::create_from_bytes(&[1]),
                },
                |_| true,
            )
            .await;

            assert!(res.is_err());
        },
    )
    .await
    .unwrap();
}

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
// `balance_deploy_should_compute_rev_balances`, which reads the balance of the default key's vault
// at genesis with dev's `CheckBalance` system deploy. On a protocol-6 genesis the deploy fails to
// consume its result (`SystemRuntimeError(ConsumeFailed)` in the baseline run), because the REV of
// each vault lives in its native wallet, and no protocol-6 path runs the deploy. The balance at
// genesis is read natively by
// genesis_builder::offered_vault_tests::offered_genesis_funds_genesis_vaults_and_keeps_validator_vaults_empty,
// which supersedes the test. Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '968,993p'

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_state_should_capture_rholang_errors() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let bad_rholang =
                r#" for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) } | @"x"!(1) | @"y"!("hi") "#;
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploy = construct_deploy::source_deploy_now_full(
            let deploy = offered_deploy::source_deploy_now_full(
                bad_rholang.to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let result = compute_state(
            let result = compute_offered_state(
                &mut runtime_manager,
                &genesis_context,
                deploy,
                &genesis_block.body.state.post_state_hash,
            )
            .await;

            // Changed by DR-134 (DR-66 item 1).
            // assert!(result.1.is_failed);
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the offer fails as a user failure in the executed
            // block. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1025,1025p'
            assert_eq!(result.1.outcomes, vec![EnvelopeOutcome::UserFailure]);
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_state_then_compute_bonds_should_be_replayable_after_all() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let gps = genesis_block.body.state.post_state_hash;

            let s0 = "@1!(1)";
            let s1 = "@2!(2)";
            let s2 = "for(@a <- @1){ @123!(5 * a) }";

            // Deploys must carry DISTINCT timestamps. Signing is deterministic
            // (RFC 6979), so two deploys with identical DeployData (same source,
            // deployer, phlo, and millisecond timestamp) produce the SAME
            // signature. Pre-charge/refund random seeds are derived from that
            // signature (system_deploy_util), so identical signatures alias the
            // unforgeable purse channels across blocks, over-filling the
            // single-value NonNegativeNumber cells. The Scala original avoided
            // this via a monotonic LogicalTime; here we allocate a distinct
            // timestamp per deploy across both blocks. s0 and s3 share the source
            // "@1!(1)" specifically, so distinct timestamps are load-bearing.
            let base_ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            // Changed by DR-134 (DR-65, gap G2): offers of one signer
            // (DEFAULT_SEC), so every COMM of the two blocks is between deploys
            // of that signer. The distinct timestamps stay load-bearing: two
            // offers with the same signer, term and timestamp are the same
            // envelope, and s0 and s3 share their term. They also give each
            // batch the canonical order of the lists below.
            // let deploys0 = vec![s0, s1, s2]
            //     .into_iter()
            //     .enumerate()
            //     .map(|(i, s)| {
            //         construct_deploy::source_deploy(
            //             s.to_string(),
            //             base_ts + i as i64,
            //             Some(1000000),
            //             None,
            //             None,
            //             None,
            //             None,
            //         )
            //         .unwrap()
            //     })
            //     .collect::<Vec<_>>();
            let deploys0 = vec![s0, s1, s2]
                .into_iter()
                .enumerate()
                .map(|(i, s)| {
                    offered_deploy::source_deploy(
                        s.to_string(),
                        base_ts + i as i64,
                        Some(1000000),
                        None,
                        None,
                        None,
                        None,
                    )
                    .expect("an offer of block 0 builds")
                })
                .collect::<Vec<_>>();

            let s3 = "@1!(1)";
            let s4 = "for(@a <- @2){ @456!(5 * a) }";

            // Changed by DR-134 (DR-65, gap G2): offers of the same signer.
            // let deploys1 = vec![s3, s4]
            //     .into_iter()
            //     .enumerate()
            //     .map(|(i, s)| {
            //         construct_deploy::source_deploy(
            //             s.to_string(),
            //             base_ts + 3 + i as i64,
            //             Some(1000000),
            //             None,
            //             None,
            //             None,
            //             None,
            //         )
            //         .unwrap()
            //     })
            //     .collect::<Vec<_>>();
            let deploys1 = vec![s3, s4]
                .into_iter()
                .enumerate()
                .map(|(i, s)| {
                    offered_deploy::source_deploy(
                        s.to_string(),
                        base_ts + 3 + i as i64,
                        Some(1000000),
                        None,
                        None,
                        None,
                        None,
                    )
                    .expect("an offer of block 1 builds")
                })
                .collect::<Vec<_>>();

            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the batch plays as a protocol-6 block on the executor.
            // The executor runs no close; the close play and replay are covered by
            // `close_block_should_make_epoch_change_and_reward_validator`,
            // `close_block_replay_should_fail_with_different_random_seed` and
            // `a_block_record_replays_and_a_tampered_one_does_not`. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1138,1191p'
            let block_data = BlockData {
                time_stamp: time,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            };
            let played_0 = execute_offers(
                &runtime_manager,
                deploys0.into_iter().map(|deploy| deploy.envelope).collect(),
                &gps,
                block_data.clone(),
            )
            .await;
            assert_eq!(
                played_0.processed.len(),
                3,
                "block 0 carries its whole batch"
            );
            let play_state_hash_0 = played_0.settled_root.clone();

            let bonds0 = runtime_manager
                .compute_bonds(&play_state_hash_0)
                .await
                .unwrap();

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the replay of the block from its recorded runs and gate
            // entries. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1198,1233p'
            let replay_state_hash_0 =
                replay_offers(&runtime_manager, &played_0, &gps, block_data.clone())
                    .await
                    .expect("block 0 replays")
                    .settled_root;

            assert!(play_state_hash_0 == replay_state_hash_0);

            let bonds1 = runtime_manager
                .compute_bonds(&play_state_hash_0)
                .await
                .unwrap();

            assert!(bonds0 == bonds1);

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the batch plays as a protocol-6 block on the executor.
            // It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1244,1291p'
            let played_1 = execute_offers(
                &runtime_manager,
                deploys1.into_iter().map(|deploy| deploy.envelope).collect(),
                &play_state_hash_0,
                block_data.clone(),
            )
            .await;
            assert_eq!(
                played_1.processed.len(),
                2,
                "block 1 carries its whole batch"
            );
            let play_state_hash_1 = played_1.settled_root.clone();

            let bonds2 = runtime_manager
                .compute_bonds(&play_state_hash_1)
                .await
                .unwrap();

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the replay of the block from its recorded runs and gate
            // entries. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1298,1333p'
            let replay_state_hash_1 =
                replay_offers(&runtime_manager, &played_1, &play_state_hash_0, block_data)
                    .await
                    .expect("block 1 replays")
                    .settled_root;

            assert!(play_state_hash_1 == replay_state_hash_1);

            let bonds3 = runtime_manager
                .compute_bonds(&play_state_hash_1)
                .await
                .unwrap();

            assert!(bonds2 == bonds3);
        },
    )
    .await
    .unwrap();
}

// Disabled by I6 (epic 8946, D3): legacy accounting is forbidden under v6.
// This test asserted the legacy charge of the source length for a failed
// legacy body-only deploy. Its term parses and fails at run time with
// `OperatorExpectedError` (`1 + "hi"`). The offered forms are
// `an_operator_error_after_a_join_is_published_as_a_charged_user_failure` and,
// for a term that does not parse,
// `a_term_that_does_not_parse_is_rejected_at_submission_without_charge` in
// `casper/tests/api/offered_funded_api_test.rs`.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn compute_state_should_capture_rholang_parsing_errors_and_charge_for_parsing() {
//     with_runtime_manager(
//         |mut runtime_manager, genesis_context, genesis_block| async move {
//             let bad_rholang =
//                 r#" for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) } | @"x"!(1) | @"y"!("hi") "#;
//             let deploy = construct_deploy::source_deploy_now_full(
//                 bad_rholang.to_string(),
//                 None,
//                 None,
//                 None,
//                 None,
//                 None,
//             )
//             .unwrap();
//
//             let result = compute_state(
//                 &mut runtime_manager,
//                 &genesis_context,
//                 deploy,
//                 &genesis_block.body.state.post_state_hash,
//             )
//             .await;
//
//             assert!(result.1.is_failed);
//             assert!(result.1.cost.cost == bad_rholang.len() as u64);
//         },
//     )
//     .await
//     .unwrap();
// }

// Disabled by DR-134 (DR-66 item 3, user answer Q6 "Delete"): this test
// measures the parse charge and the reduction cost of the legacy meter inside
// a legacy scope. The legacy meter and its scope are deleted. A cost-accounted
// deploy pays only for its COMMs and its storage bytes, and has no parse
// charge. comput_state_should_charge_for_deploys (this file) checks that an
// offered deploy is charged.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn compute_state_should_charge_for_parsing_and_execution() {
//     with_runtime_manager(
//         |mut runtime_manager, genesis_context, genesis_block| async move {
//             let correct_rholang =
//                 r#" for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) | @"x"!(1) | @"y"!(2) } "#;
//             let rand = Blake2b512Random::create_from_bytes(&Vec::new());
//             let inital_phlo = Cost::unsafe_max();
//             let deploy = construct_deploy::source_deploy_now_full(
//                 correct_rholang.to_string(),
//                 None,
//                 None,
//                 None,
//                 None,
//                 None,
//             )
//             .unwrap();
//
//             let runtime = runtime_manager.spawn_runtime().await.unwrap();
//             runtime.cost.set(inital_phlo.clone());
//             let _legacy_scope = runtime.cost.enter_legacy_scope();
//             let term = Compiler::source_to_adt(&deploy.data.term).unwrap();
//             let _ = runtime.inj(term, Env::new(), rand).await;
//             let phlos_left = runtime.cost.get();
//             let reduction_cost = inital_phlo - phlos_left;
//
//             let parsing_cost = Cost::create(correct_rholang.len() as i64, "parsing");
//
//             let result = compute_state(
//                 &mut runtime_manager,
//                 &genesis_context,
//                 deploy,
//                 &genesis_block.body.state.post_state_hash,
//             )
//             .await;
//
//             assert_eq!(
//                 result.1.cost.cost,
//                 (reduction_cost + parsing_cost).value as u64
//             );
//         },
//     )
//     .await
//     .unwrap();
// }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn capture_result_should_return_the_value_at_the_specified_channel_after_a_rholang_computation(
) {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            // Changed by DR-134 (DR-66 item 1): the computed deploy is an
            // offered deploy. The exploratory read below keeps a legacy deploy.
            // let deployo0 = construct_deploy::source_deploy_now_full(
            let deployo0 = offered_deploy::source_deploy_now_full(
                r#"
                        new rl(`rho:registry:lookup`), NonNegativeNumberCh in {
                        rl!(`rho:lang:nonNegativeNumber`, *NonNegativeNumberCh) |
                        for(@(_, NonNegativeNumber) <- NonNegativeNumberCh) {
                          @NonNegativeNumber!(37, "nn")
                        }
                      }
                "#
                .to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let result0 = compute_state(
            let result0 = compute_offered_state(
                &mut runtime_manager,
                &genesis_context,
                deployo0,
                &genesis_block.body.state.post_state_hash,
            )
            .await;

            let hash = result0.0;
            let deployo1 = construct_deploy::source_deploy_now_full(
                r#"
                new return in { for(nn <- @"nn"){ nn!("value", *return) } }
                "#
                .to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            // Added by DR-134 (DR-71): the capture is the native dry run of the
            // adopted policy.
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the exploratory dry run of the deploy's term, signer key and parameters, which the
            // retired wrapper `capture_results` ran. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1494,1497p'
            let (result1, _) = runtime_manager
                .play_exploratory_dry_run(
                    deployo1.data.term.clone(),
                    &hash,
                    Some(deployo1.pk.clone()),
                    &adopted,
                    deployo1.data.parameters.clone(),
                )
                .await
                .expect("the dry run of the deploy runs");

            assert!(result1.len() == 1);
            assert!(result1[0] == ParBuilderUtil::mk_term("37n").unwrap());
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn capture_result_should_handle_multiple_results_and_no_results_appropriately() {
    // Changed by DR-134 (DR-71): the capture takes the adopted policy.
    // with_runtime_manager(|runtime_manager, _, _| async move {
    with_runtime_manager(|runtime_manager, _, genesis_block| async move {
        let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
        let n = 8;
        let returns = (1..=n)
            .map(|i| format!("return!({})", i))
            .collect::<Vec<_>>();
        let term = format!("new return in {{ {} }}", returns.join("|"));
        let term_no_res = format!("new x, return in {{ {} }}", returns.join("|"));
        let deploy =
            construct_deploy::source_deploy(term, 0, None, None, None, None, None).unwrap();
        let deploy_no_res =
            construct_deploy::source_deploy(term_no_res, 0, None, None, None, None, None).unwrap();

        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // exploratory dry run of the deploy's term, signer key and parameters, which the retired
        // wrapper `capture_results` ran. It was:
        // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1524,1536p'
        let (many_results, _) = runtime_manager
            .play_exploratory_dry_run(
                deploy.data.term.clone(),
                &RuntimeManager::empty_state_hash_fixed(),
                Some(deploy.pk.clone()),
                &adopted,
                deploy.data.parameters.clone(),
            )
            .await
            .expect("the dry run of the deploy runs");

        let (no_results, _) = runtime_manager
            .play_exploratory_dry_run(
                deploy_no_res.data.term.clone(),
                &RuntimeManager::empty_state_hash_fixed(),
                Some(deploy_no_res.pk.clone()),
                &adopted,
                deploy_no_res.data.parameters.clone(),
            )
            .await
            .expect("the dry run of the deploy without results runs");

        assert!(no_results.is_empty());
        assert!(many_results.len() == n);
        assert!((1..=n)
            .all(|i| many_results.contains(&ParBuilderUtil::mk_term(&i.to_string()).unwrap())));
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn capture_result_should_throw_error_if_execution_fails() {
    // Changed by DR-134 (DR-71): the capture takes the adopted policy.
    // with_runtime_manager(|runtime_manager, _, _| async move {
    with_runtime_manager(|runtime_manager, _, genesis_block| async move {
        let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
        let deploy = construct_deploy::source_deploy(
            "new return in { return.undefined() }".to_string(),
            0,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();

        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // exploratory dry run of the deploy's term, signer key and parameters, which the retired
        // wrapper `capture_results` ran. It was:
        // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1564,1566p'
        let result = runtime_manager
            .play_exploratory_dry_run(
                deploy.data.term.clone(),
                &RuntimeManager::empty_state_hash_fixed(),
                Some(deploy.pk.clone()),
                &adopted,
                deploy.data.parameters.clone(),
            )
            .await;

        assert!(result.is_err());
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn empty_state_hash_should_not_remember_previous_hot_store_state() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            // Changed by DR-134 (DR-66 item 1): offered deploys.
            // let deploy1 = construct_deploy::basic_deploy_data(0, None, None).unwrap();
            // let deploy2 = construct_deploy::basic_deploy_data(0, None, None).unwrap();
            let deploy1 = offered_deploy::basic_deploy_data(0, None, None).unwrap();
            let deploy2 = offered_deploy::basic_deploy_data(0, None, None).unwrap();

            let hash1 = RuntimeManager::empty_state_hash_fixed();
            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let _ = compute_state(
            let _ = compute_offered_state(
                &mut runtime_manager,
                &genesis_context,
                deploy1,
                &genesis_block.body.state.post_state_hash,
            )
            .await;

            let hash2 = RuntimeManager::empty_state_hash_fixed();
            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let _ = compute_state(
            let _ = compute_offered_state(
                &mut runtime_manager,
                &genesis_context,
                deploy2,
                &genesis_block.body.state.post_state_hash,
            )
            .await;

            assert!(hash1 == hash2);
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_state_should_be_replayed_by_replay_compute_state() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploy = construct_deploy::source_deploy_now_full(
            let deploy = offered_deploy::source_deploy_now_full(
                // Changed by DR-134 (DR-66 item 1): the term drops the last
                // closing brace of dev's term. That brace closes no block, so
                // dev's term does not parse (line 18, column 13 of the term).
                // The check of an offered deploy refuses a term that does not
                // parse before execution (`analysis_rejection` in
                // casper/src/rust/util/rholang/costacc/direct_wallet_funding/execution/gate.rs),
                // so play rejected the candidate and returned no processed
                // deploy to replay. The term of the Scala original
                // (RuntimeManagerTest.scala) has no such brace. The removed
                // line of the term, after the line `              }`:
                //             }
                r#"
                  new deployerId(`rho:system:deployerId`),
                  rl(`rho:registry:lookup`),
                  revAddressOps(`rho:vault:address`),
                  revAddressCh,
                  revVaultCh in {
                  rl!(`rho:vault:system`, *revVaultCh) |
                  revAddressOps!("fromDeployerId", *deployerId, *revAddressCh) |
                  for(@userRevAddress <- revAddressCh & @(_, revVault) <- revVaultCh){
                    new userVaultCh in {
                    @revVault!("findOrCreate", userRevAddress, *userVaultCh) |
                    for(@(true, userVault) <- userVaultCh){
                    @userVault!("balance", "IGNORE")
                    }
                  }
                }
              }
                "#
                .to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis();

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the offer plays as a protocol-6 block on the executor,
            // and the replay of its recorded runs and gate entries checks the settled root of play.
            // The executor runs no close; the close tests above and
            // `a_block_record_replays_and_a_tampered_one_does_not` cover the replay of a close. It
            // was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1663,1723p'
            let genesis_post_state = genesis_block.body.state.post_state_hash;
            let block_data = BlockData {
                time_stamp: time as i64,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            };
            let played = execute_offers(
                &runtime_manager,
                vec![deploy.envelope],
                &genesis_post_state,
                block_data.clone(),
            )
            .await;
            let play_post_state = played.settled_root.clone();
            let replay_compute_state_result =
                replay_offers(&runtime_manager, &played, &genesis_post_state, block_data)
                    .await
                    .expect("the block replays")
                    .settled_root;

            assert!(play_post_state == replay_compute_state_result);
        },
    )
    .await
    .unwrap();
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// `replay_attribution_preserves_success_failure_and_cache_paths`, which checks the stage metrics
// and the replay cache of the runtime manager's replay of a user deploy. DR-134 refused that replay
// for body-only deploys and D.1 retires it for offers; the protocol-6 executor replays offers
// without the runtime manager's replay cache and stage metrics (the F5 list names the test).
// Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1732,1831p'

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_state_should_charge_deploys_separately() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            // Changed by DR-134 (DR-65, gap G2): the cost of an offered deploy is
            // its native cost (its COMMs and its stored bytes at the schedule
            // price). There is no precharge and no refund.
            // fn deploy_cost(p: &[ProcessedDeploy]) -> u64 { p.iter().map(|d| d.cost.cost).sum() }
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the cost of an offer is the COMM and stored-byte phlo
            // of its run on the protocol-6 executor. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1841,1843p'
            fn deploy_cost(runs: &[EnvelopeRun]) -> u64 {
                runs.iter().map(EnvelopeRun::phlo_used).sum()
            }

            // Changed by DR-134 (DR-65, gap G2): offers of one signer
            // (DEFAULT_SEC). Each one is the same envelope as the offer of the
            // same term below, because the signer, the term and the timestamp
            // are the same, so the compound batch holds both of them.
            // let deploy0 = construct_deploy::source_deploy(
            let deploy0 = offered_deploy::source_deploy(
                r#"for(@x <- @"w") { @"z"!("Got x") } "#.to_string(),
                123,
                None,
                None,
                None,
                None,
                None,
            )
            .expect("offer 0 builds");

            // Changed by DR-134 (DR-65, gap G2): an offer of the same signer.
            // let deploy1 = construct_deploy::source_deploy(
            let deploy1 = offered_deploy::source_deploy(
                r#"for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) | @"x"!(1) | @"y"!(10) } "#
                    .to_string(),
                123,
                None,
                None,
                None,
                None,
                None,
            )
            .expect("offer 1 builds");

            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis();

            let genesis_post_state = genesis_block.body.state.post_state_hash;
            let block_data = BlockData {
                time_stamp: time as i64,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            };
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): each offer plays alone, and both offers play as one
            // block, as protocol-6 blocks on the executor, which runs no close. An offer alone is
            // the same envelope as in the batch, because its signer, term and timestamp are the
            // same. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '1887,2028p'
            let first_deploy = execute_offers(
                &runtime_manager,
                vec![deploy0.envelope.clone()],
                &genesis_post_state,
                block_data.clone(),
            )
            .await
            .runs;
            let second_deploy = execute_offers(
                &runtime_manager,
                vec![deploy1.envelope.clone()],
                &genesis_post_state,
                block_data.clone(),
            )
            .await
            .runs;
            let compound_deploy = execute_offers(
                &runtime_manager,
                vec![deploy0.envelope, deploy1.envelope],
                &genesis_post_state,
                block_data,
            )
            .await
            .runs;

            assert!(first_deploy.len() == 1);
            assert!(second_deploy.len() == 1);
            assert!(compound_deploy.len() == 2);

            let first_deploy_cost = deploy_cost(&first_deploy);
            let second_deploy_cost = deploy_cost(&second_deploy);
            let compound_deploy_cost = deploy_cost(&compound_deploy);

            assert!(first_deploy_cost < compound_deploy_cost);
            assert!(second_deploy_cost < compound_deploy_cost);

            // Changed by DR-134 (DR-65, gap G2): an offered deploy is matched by
            // its envelope identity.
            // let matched_first = compound_deploy
            //     .iter()
            //     .find(|d| d.deploy == first_deploy[0].deploy)
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): a run is matched by the deploy id of its offer. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2046,2050p'
            let matched_first = compound_deploy
                .iter()
                .find(|run| run.deploy_id == first_deploy[0].deploy_id)
                .cloned()
                .expect("Expected at least one matching deploy");
            assert_eq!(first_deploy_cost, deploy_cost(&[matched_first]));

            // Changed by DR-134 (DR-65, gap G2): matched by envelope identity.
            // let matched_second = compound_deploy
            //     .iter()
            //     .find(|d| d.deploy == second_deploy[0].deploy)
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): matched by deploy id. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2057,2061p'
            let matched_second = compound_deploy
                .iter()
                .find(|run| run.deploy_id == second_deploy[0].deploy_id)
                .cloned()
                .expect("Expected at least one matching deploy");
            assert_eq!(second_deploy_cost, deploy_cost(&[matched_second]));

            assert_eq!(first_deploy_cost + second_deploy_cost, compound_deploy_cost);
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_state_should_just_work() {
    with_runtime_manager(|mut runtime_manager, genesis_context, genesis_block| async move {
      let gen_post_state = genesis_block.body.state.post_state_hash;
      // Changed by DR-134 (DR-66 item 1): each of the nine contracts starts at
      // depth 1, not 2. At depth 2 the term makes 999 sends and 999 COMMs,
      // and each of them adds a measured region. The purse bindings of those
      // regions pass the per-deploy binding byte limit of protocol 6
      // (`custody_bytes` in models/src/rust/cost_protocol_limits.rs, which
      // casper/src/rust/util/rholang/costacc/production_limits.rs binds), so
      // the offered compute rejected the candidate ("native purse binding
      // byte limit exceeded", `locate_purses` in
      // rholang/src/rust/interpreter/accounting/native_phlo_rules/measurements/regions/purses.rs).
      // At depth 1 the term makes 99 sends and 99 COMMs. It keeps the nine
      // contracts, their tenfold fan-out and their recursion. The replaced
      // lines of the term:
      //         d1!(2) |
      //         d2!(2) |
      //         d3!(2) |
      //         d4!(2) |
      //         d5!(2) |
      //         d6!(2) |
      //         d7!(2) |
      //         d8!(2) |
      //         d9!(2)
      let source =  r#"
      new d1,d2,d3,d4,d5,d6,d7,d8,d9 in {
        contract d1(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1) | d1!(depth - 1)
          }
        } |
        contract d2(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1) | d2!(depth - 1)
          }
        } |
        contract d3(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1) | d3!(depth - 1)
          }
        } |
        contract d4(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1) | d4!(depth - 1)
          }
        } |
        contract d5(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1) | d5!(depth - 1)
          }
        } |
        contract d6(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1) | d6!(depth - 1)
          }
        } |
        contract d7(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1) | d7!(depth - 1)
          }
        } |
        contract d8(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1) | d8!(depth - 1)
          }
        } |
        contract d9(@depth) = {
          if (depth <= 0) {
            Nil
          } else {
            d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1) | d9!(depth - 1)
          }
        } |
        d1!(1) |
        d2!(1) |
        d3!(1) |
        d4!(1) |
        d5!(1) |
        d6!(1) |
        d7!(1) |
        d8!(1) |
        d9!(1)
      }
      "#.to_string();

      // Changed by DR-134 (DR-66 item 1): an offered deploy, its offered compute,
      // and its offered replay, which checks the post-state that play computed.
      // let deploy = construct_deploy::source_deploy_now_full(source, Some(i64::MAX - 2), None, None, None, None).unwrap();
      // let (play_state_hash1, processed_deploy) = compute_state(&mut runtime_manager, &genesis_context, deploy, &gen_post_state).await;
      // let replay_compute_state_result = replay_compute_state(&mut runtime_manager, &genesis_context, processed_deploy, &gen_post_state).await.unwrap();
      let deploy = offered_deploy::source_deploy_now_full(source, Some(i64::MAX - 2), None, None, None, None).unwrap();
      let (play_state_hash1, processed_deploy) = compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &gen_post_state).await;
      let replay_compute_state_result = replay_offered_state(&mut runtime_manager, &genesis_context, processed_deploy, &gen_post_state, &play_state_hash1).await.unwrap();
      assert!(play_state_hash1 == replay_compute_state_result);
      assert!(play_state_hash1 != gen_post_state);
    })
        .await
        .unwrap()
}

// Changed by DR-134 (DR-66 item 1): `invalid_replay` plays a body-only deploy,
// which protocol 6 refuses ("body-only deploys are not supported",
// casper/src/rust/util/rholang/costacc/offered_only.rs). Its offered form is
// `invalid_offered_replay` below.
// async fn invalid_replay(source: String) -> Result<StateHash, CasperError> {
//     with_runtime_manager(
//         |runtime_manager, genesis_context, genesis_block| async move {
//             let deploy = construct_deploy::source_deploy_now_full(
//                 source,
//                 Some(10000),
//                 None,
//                 None,
//                 None,
//                 None,
//             )
//             .unwrap();
//
//             let time = SystemTime::now()
//                 .duration_since(UNIX_EPOCH)
//                 .unwrap()
//                 .as_millis() as i64;
//
//             let gen_post_state = genesis_block.body.state.post_state_hash;
//             let block_data = BlockData {
//                 time_stamp: time,
//                 block_number: 0,
//                 sender: genesis_context.validator_pks()[0].clone(),
//                 seq_num: 0,
//             };
//
//             let invalid_blocks = HashMap::new();
//
//             let (_, processed_deploys, processed_system_deploys) = runtime_manager
//                 .compute_state(
//                     &gen_post_state,
//                     vec![deploy],
//                     vec![
//                         casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
//                             CloseBlockDeploy {
//                                 initial_rand:
//                                     system_deploy_util::generate_close_deploy_random_seed_from_pk(
//                                         block_data.sender.clone(),
//                                         block_data.seq_num,
//                                     ),
//                             },
//                         ),
//                     ],
//                     block_data.clone(),
//                     Some(invalid_blocks.clone()),
//                 )
//                 .await
//                 .unwrap();
//             let processed_deploy = processed_deploys.into_iter().next().unwrap();
//             let processed_deploy_cost = processed_deploy.cost.cost;
//
//             let invalid_processed_deploy = ProcessedDeploy {
//                 cost: PCost {
//                     cost: processed_deploy_cost - 1,
//                 },
//                 ..processed_deploy
//             };
//
//             let result = runtime_manager
//                 .replay_compute_state(
//                     &gen_post_state,
//                     vec![invalid_processed_deploy],
//                     processed_system_deploys,
//                     &block_data,
//                     Some(invalid_blocks),
//                     false,
//                 )
//                 .await;
//
//             result
//         },
//     )
//     .await?
// }

// Changed by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.3; review F5; plan section 8.4): `invalid_offered_replay` plays the offer as a protocol-6 block
// on the executor, checks that the honest replay settles at the settled root of play, and replays
// the block with the recorded stored-byte phlo of its run one phlo above the replayed phlo, as
// dev's `invalid_replay` replays a changed cost. The executor's replay refuses a recorded
// stored-byte phlo that differs from its replay (meter.rs `replay`). The committed evidence, its
// wallet receipt and their lowering (`lower_committed_usage`) retire with the branch vault
// settlement. It was:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2267,2508p'
const RECORDED_COST_DISCREPANCY: &str =
    "the recorded stored-byte phlo of the run differs from its replay";

async fn invalid_offered_replay(
    source: String,
    failed: bool,
) -> (u64, u64, Result<StateHash, CasperError>) {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let deploy =
                offered_deploy::source_deploy_now_full(source, Some(10000), None, None, None, None)
                    .expect("an offered test deploy builds");
            let pre_state = genesis_block.body.state.post_state_hash;
            let (post_state, played) =
                compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &pre_state)
                    .await;
            let expected = match failed {
                true => EnvelopeOutcome::UserFailure,
                false => EnvelopeOutcome::Completed,
            };
            assert_eq!(
                played.outcomes,
                vec![expected],
                "play publishes the expected outcome"
            );
            let replay_post_state = replay_offered_state(
                &mut runtime_manager,
                &genesis_context,
                played.clone(),
                &pre_state,
                &post_state,
            )
            .await
            .expect("the replay accepts the block that play executed");
            assert_eq!(replay_post_state, post_state);
            let replay_cost = played.processed[0].byte_phlo;
            let initial_cost = replay_cost
                .checked_add(1)
                .expect("the stored-byte phlo of a test run is small");
            let mut changed = played;
            changed.processed[0].byte_phlo = initial_cost;
            let changed_replay = replay_offered_state(
                &mut runtime_manager,
                &genesis_context,
                changed,
                &pre_state,
                &post_state,
            )
            .await;
            (initial_cost, replay_cost, changed_replay)
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replaycomputestate_should_catch_discrepancies_in_initial_and_replay_cost_when_no_errors_are_thrown(
) {
    // Changed by DR-134 (DR-66 item 1): the offered form. The lowered cost is
    // one less than the replay cost, and the processed deploy that carries it
    // is rejected.
    // let result = invalid_replay("@0!(0) | for(@0 <- @0){ Nil }".to_string()).await;
    // match result {
    //     Err(CasperError::ReplayFailure(ReplayFailure::ReplayCostMismatch {
    //         initial_cost,
    //         replay_cost,
    //     })) => {
    //         assert_eq!(initial_cost.checked_add(1), Some(replay_cost));
    //     }
    //     _ => panic!("Expected ReplayCostMismatch error"),
    // }
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the recorded stored-byte phlo is one phlo above the replayed phlo, and the
    // replay refuses it. It was:
    // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2526,2540p'
    let (initial_cost, replay_cost, changed_replay) =
        invalid_offered_replay("@0!(0) | for(@0 <- @0){ Nil }".to_string(), false).await;
    assert_eq!(replay_cost.checked_add(1), Some(initial_cost));
    let error = changed_replay.expect_err("replay rejects the changed stored-byte phlo");
    assert!(
        error.to_string().contains(RECORDED_COST_DISCREPANCY),
        "replay rejects the changed stored-byte phlo as a cost discrepancy: {error}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replaycomputestate_should_not_catch_discrepancies_in_initial_and_replay_cost_when_user_errors_are_thrown(
) {
    // Changed by DR-134 (DR-66 item 1): the offered form, for a deploy that
    // throws a user error. Dev expects the discrepancy to be caught here too.
    // A failed offered deploy is charged its measured usage, and its cost has
    // the same binding to its evidence.
    // let result = invalid_replay("@0!(0) | for(@x <- @0){ x.undefined() }".to_string()).await;
    // match result {
    //     Err(CasperError::ReplayFailure(ReplayFailure::ReplayCostMismatch {
    //         initial_cost,
    //         replay_cost,
    //     })) => {
    //         assert_eq!(initial_cost.checked_add(1), Some(replay_cost));
    //     }
    //     _ => panic!("Expected ReplayCostMismatch error"),
    // }
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the offer fails as a user failure, the recorded stored-byte phlo is one
    // phlo above the replayed phlo, and the replay refuses it. It was:
    // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2560,2574p'
    let (initial_cost, replay_cost, changed_replay) =
        invalid_offered_replay("@0!(0) | for(@x <- @0){ x.undefined() }".to_string(), true).await;
    assert_eq!(replay_cost.checked_add(1), Some(initial_cost));
    let error = changed_replay.expect_err("replay rejects the changed stored-byte phlo");
    assert!(
        error.to_string().contains(RECORDED_COST_DISCREPANCY),
        "replay rejects the changed stored-byte phlo as a cost discrepancy: {error}"
    );
}

// This is additional test for sorting with joins and channels inside joins.
// - after reverted PR https://github.com/rchain/rchain/pull/2436
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn joins_should_be_replayed_correctly() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let term = r#"
            new a, b, c, d in {
              for (_ <- a & _ <- b) { Nil } |
              for (_ <- a & _ <- c) { Nil } |
              for (_ <- a & _ <- d) { Nil }
            }
            "#;

            // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the adopted policy of the runtime manager's offered
            // compute and replay, which retire. Restore:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2591,2593p'
            let gen_post_state = genesis_block.body.state.post_state_hash;
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploy = construct_deploy::source_deploy_now_full(
            let deploy = offered_deploy::source_deploy_now_full(
                term.to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: time,
                block_number: 1,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 1,
            };

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the offer plays as a protocol-6 block on the executor
            // and replays from its recorded runs and gate entries. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2619,2658p'
            let played = execute_offers(
                &runtime_manager,
                vec![deploy.envelope],
                &gen_post_state,
                block_data.clone(),
            )
            .await;
            let state_hash = played.settled_root.clone();
            let replay_state_hash =
                replay_offers(&runtime_manager, &played, &gen_post_state, block_data)
                    .await
                    .expect("the block replays")
                    .settled_root;

            assert_eq!(hex::encode(&state_hash), hex::encode(&replay_state_hash));
        },
    )
    .await
    .unwrap();
}

/// Reproduce ReplayCostMismatch with duplicate channel sends (bridge.rho pattern).
///
/// Uses two independent RuntimeManagers sharing the same genesis RSpace scope.
/// The first plays the deploy (hot store populated from execution).
/// The second replays with a fresh hot store (loads from history).
/// This simulates the block creator vs replayer divergence.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_on_independent_runtime_should_match_play_cost_for_duplicate_sends() {
    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    crate::init_logger();
    let genesis_context = crate::util::rholang::resources::genesis_context()
        .await
        .unwrap();
    let genesis_block = genesis_context.genesis_block.clone();
    let genesis_post_state = genesis_block.body.state.post_state_hash.clone();

    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the third runtime manager, which loaded the adopted policy of the offered
    // compute and replay; both retire. Restore:
    // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2691,2696p'

    let mut failures = Vec::new();
    for attempt in 0..10 {
        let mut kvm_play = mk_test_rnode_store_manager_from_genesis(&genesis_context);
        let (rm_play, _) = mk_runtime_manager_with_history_at(&mut *kvm_play).await;

        // Changed by DR-134 (DR-66 item 1): an offered deploy.
        // let deploy = construct_deploy::source_deploy_now_full(
        let deploy = offered_deploy::source_deploy_now_full(
            bridge_rho.clone(),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();

        let play_block_data = BlockData {
            // Changed by DR-134 (DR-66 item 1).
            // time_stamp: deploy.data.time_stamp,
            time_stamp: deploy.envelope.body().time_stamp,
            block_number: 1,
            sender: genesis_context.validator_pks()[0].clone(),
            seq_num: 1,
        };

        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the offer plays as a protocol-6 block on the executor of the play
        // manager. It was:
        // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2724,2749p'
        let played = execute_offers(
            &rm_play,
            vec![deploy.envelope],
            &genesis_post_state,
            play_block_data.clone(),
        )
        .await;
        let play_cost = played.runs[0].phlo_used();

        let mut kvm_replay = mk_test_rnode_store_manager_from_genesis(&genesis_context);
        let (rm_replay, _) = mk_runtime_manager_with_history_at(&mut *kvm_replay).await;

        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the executor of the replay manager replays the block from its
        // recorded runs and gate entries, and the replay must reach the settled root and the COMM
        // and stored-byte phlo of play. It was:
        // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2754,2782p'
        let charges = |block: &ExecutedBlock| -> Vec<(u64, u64)> {
            block
                .runs
                .iter()
                .map(|run| (run.comm_phlo, run.byte_phlo))
                .collect()
        };
        match replay_offers(&rm_replay, &played, &genesis_post_state, play_block_data).await {
            Ok(replayed) => {
                if replayed.settled_root != played.settled_root
                    || charges(&replayed) != charges(&played)
                {
                    failures.push(format!(
                        "attempt {}: play_cost={}, play {:?} and replay {:?}",
                        attempt,
                        play_cost,
                        charges(&played),
                        charges(&replayed)
                    ));
                }
            }
            Err(e) => {
                failures.push(format!(
                    "attempt {}: play_cost={}, {:?}",
                    attempt, play_cost, e
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "ReplayCostMismatch in {}/10 attempts:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cross_deploy_bridge_full_admin_flow() {
    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    crate::init_logger();
    let genesis_context = crate::util::rholang::resources::genesis_context()
        .await
        .unwrap();
    let genesis_post_state = genesis_context
        .genesis_block
        .body
        .state
        .post_state_hash
        .clone();

    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (rm, _) = mk_runtime_manager_with_history_at(&mut *kvm).await;
    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the adopted policy of the runtime manager's offered compute, which
    // retires. Restore:
    // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2817,2819p'

    let uri_regex = regex::Regex::new(r"rho:id:[a-zA-Z0-9]+").unwrap();

    let make_deploy_id_par = |sig: &[u8]| -> models::rhoapi::Par {
        models::rhoapi::Par {
            unforgeables: vec![models::rhoapi::GUnforgeable {
                unf_instance: Some(models::rhoapi::g_unforgeable::UnfInstance::GDeployIdBody(
                    models::rhoapi::GDeployId { sig: sig.to_vec() },
                )),
            }],
            ..Default::default()
        }
    };

    let mut block_number = 0u64;
    let mut current_state = genesis_post_state.clone();

    // Step 1: Deploy bridge.rho
    tracing::info!("Step 1: Deploying bridge.rho");
    block_number += 1;
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let deploy1 =
    //     construct_deploy::source_deploy_now_full(bridge_rho, None, None, None, None, None).unwrap();
    let deploy1 =
        offered_deploy::source_deploy_now_full(bridge_rho, None, None, None, None, None).unwrap();

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the offer plays as a protocol-6 block on the executor, and the outcome and
    // run of the executed block give the result. It was:
    // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2846,2896p'
    let deploy1_id = deploy1.sig.clone();
    let played_1 = execute_offers(&rm, vec![deploy1.envelope], &current_state, BlockData {
        time_stamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("the clock is after the epoch")
            .as_millis() as i64,
        block_number: block_number as i64,
        sender: genesis_context.validator_pks()[0].clone(),
        seq_num: block_number as i32,
    })
    .await;
    let post_state_1 = played_1.settled_root.clone();
    assert_eq!(
        played_1.outcomes,
        vec![EnvelopeOutcome::Completed],
        "Step 1: bridge deploy failed: {:?}",
        played_1.runs[0].failure
    );
    tracing::info!(
        "Step 1: cost={}, events={}",
        played_1.runs[0].phlo_used(),
        played_1.processed[0].deploy_log.len()
    );

    let deploy1_data = rm
        .get_data(
            post_state_1.clone(),
            // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of an
            // offered deploy is its identity.
            // &make_deploy_id_par(&pd1_vec[0].deploy.sig),
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the identity of the offer. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '2904,2904p'
            &make_deploy_id_par(&deploy1_id),
        )
        .await
        .unwrap();
    assert!(
        !deploy1_data.is_empty(),
        "Step 1: bridge deploy wrote no data to deployId"
    );

    let data_str = format!("{:?}", deploy1_data);
    let uris: Vec<String> = uri_regex
        .find_iter(&data_str)
        .map(|m| m.as_str().to_string())
        .collect();
    let mut unique_uris: Vec<String> = Vec::new();
    for uri in &uris {
        if !unique_uris.contains(uri) {
            unique_uris.push(uri.clone());
        }
    }
    assert!(
        unique_uris.len() >= 2,
        "Expected at least 2 URIs, got: {:?}",
        unique_uris
    );
    let query_uri = unique_uris[0].clone();
    let admin_uri = unique_uris.last().unwrap().clone();
    tracing::info!("  queryUri: {}, adminUri: {}", query_uri, admin_uri);
    current_state = post_state_1;

    // Steps 2-7: getNonce + admin calls
    let steps: Vec<(&str, String)> = vec![
        (
            "getNonce",
            format!(
                r#"
new deployId(`rho:system:deployId`),
    lookup(`rho:registry:lookup`),
    queryCh, ret
in {{
  lookup!(`{}`, *queryCh) |
  for (query <- queryCh) {{
    query!("getNonce", Nil, *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
                query_uri
            ),
        ),
        (
            "setVerifier",
            format!(
                r#"
new deployId(`rho:system:deployId`), deployerId(`rho:system:deployerId`),
    lookup(`rho:registry:lookup`), VaultAddress(`rho:vault:address`),
    adminBridgeCh, callerAddrCh, ret
in {{
  lookup!(`{}`, *adminBridgeCh) |
  VaultAddress!("fromDeployerId", *deployerId, *callerAddrCh) |
  for (adminBridge <- adminBridgeCh; @callerAddr <- callerAddrCh) {{
    adminBridge!("setVerifier", callerAddr, "verifier_v2", *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
                admin_uri
            ),
        ),
        (
            "setRelayer",
            format!(
                r#"
new deployId(`rho:system:deployId`), deployerId(`rho:system:deployerId`),
    lookup(`rho:registry:lookup`), VaultAddress(`rho:vault:address`),
    adminBridgeCh, callerAddrCh, ret
in {{
  lookup!(`{}`, *adminBridgeCh) |
  VaultAddress!("fromDeployerId", *deployerId, *callerAddrCh) |
  for (adminBridge <- adminBridgeCh; @callerAddr <- callerAddrCh) {{
    adminBridge!("setRelayer", callerAddr, "relayer_addr_1", *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
                admin_uri
            ),
        ),
        (
            "setRequiredSignatures",
            format!(
                r#"
new deployId(`rho:system:deployId`), deployerId(`rho:system:deployerId`),
    lookup(`rho:registry:lookup`), VaultAddress(`rho:vault:address`),
    adminBridgeCh, callerAddrCh, ret
in {{
  lookup!(`{}`, *adminBridgeCh) |
  VaultAddress!("fromDeployerId", *deployerId, *callerAddrCh) |
  for (adminBridge <- adminBridgeCh; @callerAddr <- callerAddrCh) {{
    adminBridge!("setRequiredSignatures", callerAddr, 2, *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
                admin_uri
            ),
        ),
        (
            "addOracle",
            format!(
                r#"
new deployId(`rho:system:deployId`), deployerId(`rho:system:deployerId`),
    lookup(`rho:registry:lookup`), VaultAddress(`rho:vault:address`),
    adminBridgeCh, callerAddrCh, ret
in {{
  lookup!(`{}`, *adminBridgeCh) |
  VaultAddress!("fromDeployerId", *deployerId, *callerAddrCh) |
  for (adminBridge <- adminBridgeCh; @callerAddr <- callerAddrCh) {{
    adminBridge!("addOracle", callerAddr, "oracle-4", *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
                admin_uri
            ),
        ),
        (
            "removeOracle",
            format!(
                r#"
new deployId(`rho:system:deployId`), deployerId(`rho:system:deployerId`),
    lookup(`rho:registry:lookup`), VaultAddress(`rho:vault:address`),
    adminBridgeCh, callerAddrCh, ret
in {{
  lookup!(`{}`, *adminBridgeCh) |
  VaultAddress!("fromDeployerId", *deployerId, *callerAddrCh) |
  for (adminBridge <- adminBridgeCh; @callerAddr <- callerAddrCh) {{
    adminBridge!("removeOracle", callerAddr, "oracle-4", *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
                admin_uri
            ),
        ),
    ];

    let mut failures = Vec::new();
    for (name, code) in &steps {
        block_number += 1;
        tracing::info!("{}", name);

        // Changed by DR-134 (DR-66 item 1): an offered deploy.
        // let deploy =
        //     construct_deploy::source_deploy_now_full(code.clone(), None, None, None, None, None)
        //         .unwrap();
        let deploy =
            offered_deploy::source_deploy_now_full(code.clone(), None, None, None, None, None)
                .unwrap();

        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the offer plays as a protocol-6 block on the executor, and the
        // outcome and run of the executed block give the result. It was:
        // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3064,3105p'
        let deploy_id = deploy.sig.clone();
        let played = execute_offers(&rm, vec![deploy.envelope], &current_state, BlockData {
            time_stamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("the clock is after the epoch")
                .as_millis() as i64,
            block_number: block_number as i64,
            sender: genesis_context.validator_pks()[0].clone(),
            seq_num: block_number as i32,
        })
        .await;
        let post_state_n = played.settled_root.clone();
        let cost = played.runs[0].phlo_used();
        let events = played.processed[0].deploy_log.len();
        assert_eq!(
            played.outcomes,
            vec![EnvelopeOutcome::Completed],
            "{}: deploy failed: {:?}",
            name,
            played.runs[0].failure
        );
        let deploy_data = rm
            .get_data(
                post_state_n.clone(),
                // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of
                // an offered deploy is its identity.
                // &make_deploy_id_par(&pdn_vec[0].deploy.sig),
                // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section
                // 1; review F5; plan section 8.4): the identity of the offer. It was:
                // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3112,3112p'
                &make_deploy_id_par(&deploy_id),
            )
            .await
            .unwrap();
        let has_data = !deploy_data.is_empty();
        // Changed by DR-134 (DR-66 item 1).
        // tracing::info!(
        //     "  {}: cost={}, events={}, deployId_data={}",
        //     name,
        //     pdn.cost.cost,
        //     pdn.deploy_log.len(),
        //     has_data
        // );
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the phlo and the events of the run. It was:
        // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3125,3131p'
        tracing::info!(
            "  {}: cost={}, events={}, deployId_data={}",
            name,
            cost,
            events,
            has_data
        );

        if !has_data {
            // Changed by DR-134 (DR-66 item 1).
            // failures.push(format!(
            //     "{} returned no data. cost={}, events={}",
            //     name,
            //     pdn.cost.cost,
            //     pdn.deploy_log.len()
            // ));
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the phlo and the events of the run. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3141,3146p'
            failures.push(format!(
                "{} returned no data. cost={}, events={}",
                name, cost, events
            ));
        }
        current_state = post_state_n;
    }

    assert!(
        failures.is_empty(),
        "Bridge admin API failures:\n{}",
        failures.join("\n")
    );
}

// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): two sibling blocks of genesis, proposed by validators 0 and 1 before
// either sees the other, and an empty child of both, proposed by validator 2, on a protocol-6
// network of three nodes. The engine executes both parents before the child: the linearizer orders
// the parents first (linearizer.rs `epoch_order`), and each block executes on the post root of the
// block before it (core.rs `next_action`, engine.rs `execute_after`). The records return in the
// order left, right, child, and `deploy_id_par` names the deployId channel of an offer.
async fn sibling_blocks_and_child(
    left: &[OfferedDeploy],
    right: &[OfferedDeploy],
) -> (Vec<TestNode>, Vec<BlockRecord>) {
    let genesis = v6_network::v6_genesis().await;
    let mut nodes = TestNode::create_v6_network(genesis, 3)
        .await
        .expect("a protocol-6 network of three nodes");
    let left_block = v6_network::propose(&nodes[0], left).await;
    let right_block = v6_network::propose(&nodes[1], right).await;
    v6_network::broadcast(&mut nodes, &left_block).await;
    v6_network::broadcast(&mut nodes, &right_block).await;
    let child = v6_network::propose_and_broadcast(&mut nodes, 2, &[]).await;
    for sibling in [&left_block, &right_block] {
        assert!(
            child.header.parents_hash_list.contains(&sibling.block_hash),
            "the child merges both siblings"
        );
    }
    let mut records = Vec::with_capacity(3);
    for block in [&left_block, &right_block, &child] {
        let record = v6_network::records_of(&mut nodes, &block.block_hash)
            .await
            .into_iter()
            .next()
            .expect("the validators hold the record of the block");
        records.push(record);
    }
    (nodes, records)
}

fn deploy_id_par(deploy_id: &[u8]) -> models::rhoapi::Par {
    models::rhoapi::Par {
        unforgeables: vec![models::rhoapi::GUnforgeable {
            unf_instance: Some(models::rhoapi::g_unforgeable::UnfInstance::GDeployIdBody(
                models::rhoapi::GDeployId {
                    sig: deploy_id.to_vec(),
                },
            )),
        }],
        ..Default::default()
    }
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the bridge deploy and an empty block are sibling blocks of a protocol-6
// network, an empty child merges them, and the query runs in a block that descends from the child.
// The runtime manager's offered checkpoints and its DAG merge of user deploys retire. It was:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3158,3629p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bridge_query_survives_multi_parent_merge() {
    crate::init_logger();
    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");
    let bridge_deploy =
        offered_deploy::source_deploy_now_full(bridge_rho, None, None, None, None, None)
            .expect("the bridge offer builds");
    let bridge_id = bridge_deploy.sig.clone();
    let (mut nodes, records) = sibling_blocks_and_child(&[bridge_deploy], &[]).await;
    assert_eq!(
        records[0].entries()[0].executed.outcome,
        EnvelopeOutcome::Completed,
        "Bridge deploy failed"
    );
    let bridge_data = nodes[0]
        .runtime_manager
        .get_data(records[0].post_root().clone(), &deploy_id_par(&bridge_id))
        .await
        .expect("the deployId data of the bridge deploy reads");
    assert!(
        !bridge_data.is_empty(),
        "Bridge deploy wrote no data to deployId"
    );

    let uri_regex = regex::Regex::new(r"rho:id:[a-zA-Z0-9]+").expect("the URI pattern compiles");
    let data_str = format!("{:?}", bridge_data);
    let mut unique_uris: Vec<String> = Vec::new();
    for uri in uri_regex.find_iter(&data_str) {
        let uri = uri.as_str().to_string();
        if !unique_uris.contains(&uri) {
            unique_uris.push(uri);
        }
    }
    assert!(
        unique_uris.len() >= 2,
        "Expected at least 2 URIs, got: {:?}",
        unique_uris
    );

    let get_nonce_rho = format!(
        r#"
new deployId(`rho:system:deployId`),
    lookup(`rho:registry:lookup`),
    queryCh, ret
in {{
  lookup!(`{}`, *queryCh) |
  for (query <- queryCh) {{
    query!("getNonce", Nil, *ret) |
    for (@result <- ret) {{ deployId!(result) }}
  }}
}}
"#,
        unique_uris[0]
    );
    let query_deploy =
        offered_deploy::source_deploy_now_full(get_nonce_rho, None, None, None, None, None)
            .expect("the query offer builds");
    let query_id = query_deploy.sig.clone();
    let query_block = v6_network::propose_and_broadcast(&mut nodes, 0, &[query_deploy]).await;
    let query_record = v6_network::records_of(&mut nodes, &query_block.block_hash)
        .await
        .into_iter()
        .next()
        .expect("the validators hold the record of the query block");
    assert_eq!(
        query_record.entries()[0].executed.outcome,
        EnvelopeOutcome::Completed,
        "Query deploy failed"
    );
    let query_data = nodes[0]
        .runtime_manager
        .get_data(query_record.post_root().clone(), &deploy_id_par(&query_id))
        .await
        .expect("the deployId data of the query deploy reads");
    assert!(
        !query_data.is_empty(),
        "Bridge query returned empty deployId after multi-parent merge. \
         The merge did not preserve the bridge's registry entries when \
         combining a bridge branch with an empty sibling branch."
    );
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// plan section 8.4): the two bridge deploys run in sibling blocks of a protocol-6 network, and an
// empty child merges them; the child's record holds the data of both contracts, because the engine
// executes both parents before the child. The raw race of the two inserts and the zero rejections
// of the DAG merge belong to the runtime manager's offered checkpoints and its DAG merge of user
// deploys, which retire (the F5 list names the parts). It was:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '3631,4262p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_registry_inserts_should_not_conflict() {
    crate::init_logger();
    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");
    let deploy_a = offered_deploy::source_deploy_now_full(
        bridge_rho.clone(),
        None,
        None,
        Some(construct_deploy::DEFAULT_SEC.clone()),
        None,
        None,
    )
    .expect("the bridge offer of key A builds");
    let deploy_b = offered_deploy::source_deploy_now_full(
        bridge_rho,
        None,
        None,
        Some(construct_deploy::DEFAULT_SEC2.clone()),
        None,
        None,
    )
    .expect("the bridge offer of key B builds");
    let contracts = [("A", deploy_a.sig.clone()), ("B", deploy_b.sig.clone())];
    let (nodes, records) = sibling_blocks_and_child(&[deploy_a], &[deploy_b]).await;
    for ((name, _), record) in contracts.iter().zip(&records) {
        assert_eq!(
            record.entries()[0].executed.outcome,
            EnvelopeOutcome::Completed,
            "Contract {name} failed"
        );
    }
    for (name, deploy_id) in &contracts {
        let data = nodes[0]
            .runtime_manager
            .get_data(records[2].post_root().clone(), &deploy_id_par(deploy_id))
            .await
            .expect("the deployId data reads");
        assert!(
            !data.is_empty(),
            "Contract {name} data missing from merged state"
        );
    }
}

/// Verifies that exploratory deploy can query user-deployed contracts
/// through the registry. The `contract` keyword is reserved in Rholang,
/// so variable names in the query must not use it.
///
/// Also verifies that play_exploratory_deploy propagates errors (previously
/// errors were silently swallowed, returning empty results).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exploratory_deploy_async_contract_query() {
    // Changed by DR-134 (DR-66 item 1): the contract key is a funded genesis key.
    // use crypto::rust::signatures::signatures_alg::SignaturesAlg;

    // Changed by DR-134 (DR-66 item 1, DR-71): the contract installs through an
    // offered deploy, and the reads take the adopted policy.
    // with_runtime_manager(
    //     |runtime_manager, _genesis_context, genesis_block| async move {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let genesis_state = genesis_block.body.state.post_state_hash.clone();
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;

            // Deploy a contract with a persistent state channel + persistent consume
            let contract_rho = r#"
new return, stateCh, queryCh,
    insertArbitrary(`rho:registry:insertArbitrary`)
in {
  stateCh!(42) |
  contract queryCh(@method, ret) = {
    for (@v <- stateCh) {
      stateCh!(v) |
      ret!(v)
    }
  } |
  new uriCh in {
    insertArbitrary!(bundle+{*queryCh}, *uriCh) |
    for (@uri <- uriCh) {
      return!(uri)
    }
  }
}
"#;

            // Changed by DR-134 (DR-66 item 1): every user deploy is an offered
            // deploy, so the contract installs through one, signed by the funded
            // default key. The return channel of an offered deploy is the first
            // name of its identity rng, so the URI is read there at the
            // post-state. The names of an exploratory read derive from its own
            // dry-run identity, so they cannot collide with the contract's names.
            // // Use a unique key to avoid GPrivate collision with exploratory deploy's DEFAULT_SEC
            // let (contract_key, _) = crypto::rust::signatures::secp256k1::Secp256k1.new_key_pair();
            // let deploy = construct_deploy::source_deploy(
            //     contract_rho.to_string(),
            //     0,
            //     Some(500_000_000),
            //     None,
            //     Some(contract_key),
            //     None,
            //     None,
            // )
            // .unwrap();
            //
            // // Deploy and read URI via capture_results
            // let uri_pars = runtime_manager
            //     .capture_results(&genesis_state, &deploy)
            //     .await
            //     .expect("deploy contract");
            let deploy = offered_deploy::source_deploy(
                contract_rho.to_string(),
                0,
                Some(500_000_000),
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let deploy_identity = deploy.sig.clone();
            let (post_state, processed) = compute_offered_state(
                &mut runtime_manager,
                &genesis_context,
                deploy,
                &genesis_state,
            )
            .await;
            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the offer completes in the executed block. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '4347,4351p'
            assert_eq!(
                processed.outcomes,
                vec![EnvelopeOutcome::Completed],
                "the contract deploy failed: {:?} at {} phlo",
                processed.runs[0].failure,
                processed.runs[0].phlo_used()
            );
            let mut return_rand = casper::rust::util::rholang::tools::Tools::user_identity_rng(
                deploy_identity.as_ref(),
            );
            let return_name = models::rhoapi::Par::default().with_unforgeables(vec![
                models::rhoapi::GUnforgeable {
                    unf_instance: Some(models::rhoapi::g_unforgeable::UnfInstance::GPrivateBody(
                        models::rhoapi::GPrivate {
                            id: return_rand.next().into_iter().map(|b| b as u8).collect(),
                        },
                    )),
                },
            ]);
            let uri_pars = runtime_manager
                .get_data(post_state.clone(), &return_name)
                .await
                .expect("read the contract URI");
            assert!(!uri_pars.is_empty(), "Contract deploy returned no URI");

            let uri_str = format!("{:?}", uri_pars[0]);
            let uri_regex = regex::Regex::new(r"rho:id:[a-zA-Z0-9]+").unwrap();
            let uri = uri_regex
                .find(&uri_str)
                .expect("No rho:id URI found")
                .as_str()
                .to_string();

            // Changed by DR-134 (DR-66 item 3): the offered compute above made the
            // post-state; the legacy evaluate is deleted with the legacy meter.
            // // Checkpoint via a fresh runtime so exploratory deploy can see the state
            // let runtime = runtime_manager.spawn_runtime().await.unwrap();
            // let mut runtime_ops = RuntimeOps::new(runtime);
            // runtime_ops
            //     .runtime
            //     .reset(&Blake2b256Hash::from_bytes_prost(&genesis_state))
            //     .await
            //     .expect("reset");
            // let eval_result = runtime_ops.evaluate(&deploy).await.expect("evaluate");
            // assert!(
            //     eval_result.errors.is_empty(),
            //     "Deploy errors: {:?}",
            //     eval_result.errors
            // );
            // let checkpoint = runtime_ops.runtime.create_checkpoint().await;
            // let post_state: StateHash = checkpoint.root.to_bytes_prost();
            tracing::info!(
                "Contract at {}, post_state={}",
                uri,
                hex::encode(&post_state[..8])
            );

            // Query with correct variable names (NOT using reserved word 'contract')
            let query_term = format!(
                r#"new ret, lookup(`rho:registry:lookup`), ch in {{
                lookup!(`{}`, *ch) |
                for (c <- ch) {{
                    c!("get", *ret)
                }}
            }}"#,
                uri
            );
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the exploratory dry run, which the retired wrapper `play_exploratory_deploy` called
            // with the same arguments. The line was
            // `.play_exploratory_deploy(query_term, &post_state, None, &adopted, Vec::new())`.
            let (query_result, _) = runtime_manager
                .play_exploratory_dry_run(query_term, &post_state, None, &adopted, Vec::new())
                .await
                .expect("query exploratory deploy");
            tracing::info!("Query with correct var name: {} pars", query_result.len());
            assert_eq!(
                query_result.len(),
                1,
                "Query should return 1 par (the value 42)"
            );

            // Verify play_exploratory_dry_run propagates parse errors (not swallows them)
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the comment named the retired wrapper `play_exploratory_deploy`.
            let bad_term = format!(
                r#"new ret, lookup(`rho:registry:lookup`), ch in {{
                lookup!(`{}`, *ch) |
                for (contract <- ch) {{
                    contract!("get", *ret)
                }}
            }}"#,
                uri
            );
            // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
            // the exploratory dry run, which the retired wrapper `play_exploratory_deploy` called
            // with the same arguments. The line was
            // `.play_exploratory_deploy(bad_term, &post_state, None, &adopted, Vec::new())`.
            let bad_result = runtime_manager
                .play_exploratory_dry_run(bad_term, &post_state, None, &adopted, Vec::new())
                .await;
            assert!(
                bad_result.is_err(),
                "Using reserved word 'contract' as var name should return Err, not empty Ok"
            );
        },
    )
    .await
    .unwrap();
}

/// Reproduces the replay determinism issue seen with tokio::spawn.
/// Deploys a contract with parallel composition, plays it, then replays it.
/// If tokio::spawn introduces non-deterministic evaluation order, the replay
/// cost will differ from the play cost, causing ReplayCostMismatch.
///
/// Run: cargo test -p casper --test mod --release parallel_replay_determinism -- --nocapture
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_replay_determinism() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the adopted policy of the runtime manager's offered
            // compute and replay, which retire. Restore:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '4456,4458p'
            let gps = genesis_block.body.state.post_state_hash;

            // Registry lookup — system process with internal parallel composition
            let parallel_contract = r#"
                new rl(`rho:registry:lookup`), ch in {
                    rl!(`rho:vault:system`, *ch)
                }
            "#;

            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploy = construct_deploy::source_deploy_now_full(
            let deploy = offered_deploy::source_deploy_now_full(
                parallel_contract.to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();

            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: time,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            };

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): the offer plays as a protocol-6 block on the executor,
            // which runs no close, and replays from its recorded runs and gate entries. Play and
            // replay must reach the same settled root and the same COMM and stored-byte phlo, and a
            // replay that refuses the recorded stored-byte phlo of the run (meter.rs `replay`) is
            // the determinism failure that the cost mismatch of dev's replay reported. It was:
            // git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '4492,4583p'
            let played = execute_offers(
                &runtime_manager,
                vec![deploy.envelope],
                &gps,
                block_data.clone(),
            )
            .await;
            let play_cost = played.runs[0].phlo_used();
            let play_event_count = played.processed[0].deploy_log.len();

            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut hasher = DefaultHasher::new();
            for ev in &played.processed[0].deploy_log {
                format!("{:?}", ev).hash(&mut hasher);
            }
            let event_log_hash = hasher.finish();

            println!(
                "Play: cost={}, outcome={:?}, events={}, event_hash={:016x}, state={:?}",
                play_cost,
                played.outcomes[0],
                play_event_count,
                event_log_hash,
                &played.settled_root[..8]
            );

            let charges = |block: &ExecutedBlock| -> Vec<(u64, u64)> {
                block
                    .runs
                    .iter()
                    .map(|run| (run.comm_phlo, run.byte_phlo))
                    .collect()
            };
            match replay_offers(&runtime_manager, &played, &gps, block_data).await {
                Ok(replayed) => {
                    println!(
                        "Replay succeeded, state match: {}",
                        replayed.settled_root == played.settled_root
                    );
                    assert_eq!(
                        charges(&replayed),
                        charges(&played),
                        "REPLAY DETERMINISM FAILURE: the replay phlo differs from the play phlo. \
                         This indicates non-deterministic evaluation order in parallel composition."
                    );
                    assert_eq!(
                        replayed.settled_root, played.settled_root,
                        "Play and replay produced different state hashes"
                    );
                }
                Err(error) if error.to_string().contains(RECORDED_COST_DISCREPANCY) => {
                    panic!(
                        "REPLAY DETERMINISM FAILURE: play cost={} but the replay refused it: {}. \
                         This indicates non-deterministic evaluation order in parallel \
                         composition.",
                        play_cost, error
                    );
                }
                Err(e) => {
                    panic!("Replay failed: {:?}", e);
                }
            }
        },
    )
    .await
    .unwrap();
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// `stale_diff_application_corrupts_merged_state`, the guard of the rejection expansion of the DAG
// merge of user deploys. Its blocks come from the runtime manager's offered checkpoints, which
// retire, and protocol-6 blocks are not merged: the engine executes them in their linear order
// (linearizer.rs `epoch_order`, core.rs `next_action`), so no block's diffs apply to another
// pre-state (the F5 list names the test). Restore:
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '4590,5233p'

/// Protocol fault-tolerance-threshold round-trip (floor-divergence regression,
/// 2026-07-15). The FTT is a CONSENSUS value: the finalized-floor oracle runs
/// on it, and the floor decides the multi-parent merge base — a validated,
/// node-identical quantity. It must therefore be baked into the PoS contract
/// at genesis and be readable back from ANY post-state, because
/// `hash_set_casper` adopts the on-chain ppm over local configuration at node
/// startup. The regression this pins: a readonly observer running a different
/// LOCAL fault-tolerance-threshold (0.1 vs the validators' 0.33) certified
/// blocks finalized that no validator did, derived a different merge floor,
/// and permanently invalidated the proposers' blocks
/// (ComputedPreStateMismatch → UnknownRootError cascade in
/// test_fault_tolerance_asymmetric_bonds / test_validator_failure_recovery).
/// With the ppm on-chain, two nodes with ANY local configs read the same
/// protocol value — the floor threshold ceases to be node-local.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fault_tolerance_threshold_ppm_round_trips_through_genesis() {
    use crate::util::genesis_builder::GenesisBuilder;
    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    // The asymmetric-bonds shard's threshold (0.33 → 330_000 ppm): a value the
    // default test conf (ppm 0) can never produce by accident.
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.fault_tolerance_threshold_ppm = 330_000;

    let genesis_context = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis with protocol FTT");
    let post_state = genesis_context
        .genesis_block
        .body
        .state
        .post_state_hash
        .clone();

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (runtime_manager, _history) = mk_runtime_manager_with_history_at(&mut *kvm).await;

    // Two independent reads model two nodes with DIFFERENT local configs: the
    // local threshold is not an input to the read, so both adopt 330_000.
    let first = runtime_manager
        .get_fault_tolerance_threshold_ppm(&post_state)
        .await
        .expect("on-chain FTT query");
    let second = runtime_manager
        .get_fault_tolerance_threshold_ppm(&post_state)
        .await
        .expect("on-chain FTT query (second node)");

    assert_eq!(
        first,
        Some(330_000),
        "genesis must bake the protocol fault-tolerance threshold into the PoS \
         contract and expose it via getFaultToleranceThresholdPpm"
    );
    assert_eq!(
        first, second,
        "every node must read the identical protocol threshold from chain state"
    );
}

/// Consensus-parameters round-trip: genesis bakes (max-parent-depth,
/// deploy-lifespan, min-phlo-price, epoch-length, max-phlo-limit) into the PoS
/// contract and any node can read them back from any post-state — the same
/// shard-uniformity mechanism as the protocol FTT, extended to the parameters
/// the validity rules (parent spread, expiry, repeat-deploy, phlo floor, phlo
/// cap) fork on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn consensus_parameters_round_trip_through_genesis() {
    use crate::util::genesis_builder::GenesisBuilder;
    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    // Values the test-genesis defaults (15, 50, 0, 1000) can never produce by accident.
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.max_parent_depth = 21;
    parameters.2.proof_of_stake.deploy_lifespan = 70;
    parameters.2.proof_of_stake.min_phlo_price = (3).into();
    parameters.2.proof_of_stake.epoch_length = 9;
    parameters.2.proof_of_stake.max_phlo_limit = 7_000_000;

    let genesis_context = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis with consensus parameters");
    let post_state = genesis_context
        .genesis_block
        .body
        .state
        .post_state_hash
        .clone();

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (runtime_manager, _history) = mk_runtime_manager_with_history_at(&mut *kvm).await;

    let read = runtime_manager
        .get_consensus_parameters(&post_state)
        .await
        .expect("on-chain consensus-parameters query");

    assert_eq!(
        read,
        Some(casper::rust::rholang::runtime::ConsensusParameters {
            max_parent_depth: 21,
            deploy_lifespan: 70,
            min_phlo_price: 3.into(),
            epoch_length: 9,
            max_phlo_limit: 7_000_000,
        }),
        "genesis must bake the consensus parameters into the PoS contract and \
         expose them via getConsensusParameters"
    );
}

/// The read choke point's range gates: a chain carrying values the validity
/// rules are undefined under must fail the read (and with it, startup) —
/// never be adopted, never fall back to local configuration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn consensus_parameters_read_rejects_out_of_range_values() {
    use crate::util::genesis_builder::GenesisBuilder;
    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    // Casper tests bypass node-side startup validation, so genesis can bake
    // a zero parent depth — exactly the hostile-chain shape the gate guards.
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.max_parent_depth = 0;

    let genesis_context = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis with out-of-range parameters");
    let post_state = genesis_context
        .genesis_block
        .body
        .state
        .post_state_hash
        .clone();

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (runtime_manager, _history) = mk_runtime_manager_with_history_at(&mut *kvm).await;

    let read = runtime_manager.get_consensus_parameters(&post_state).await;
    let err = read.expect_err("a zero maxParentDepth must fail the strict read");
    assert!(
        err.to_string().contains("maxParentDepth out of range"),
        "the error must name the offending parameter, got: {err}"
    );
}

/// A chain whose phlo cap admits no deploy fails the strict read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn consensus_parameters_read_rejects_a_non_positive_phlo_cap() {
    use crate::util::genesis_builder::GenesisBuilder;
    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.max_phlo_limit = 0;

    let genesis_context = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis with a zero phlo cap");
    let post_state = genesis_context
        .genesis_block
        .body
        .state
        .post_state_hash
        .clone();

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (runtime_manager, _history) = mk_runtime_manager_with_history_at(&mut *kvm).await;

    let err = runtime_manager
        .get_consensus_parameters(&post_state)
        .await
        .expect_err("a zero maxPhloLimit must fail the strict read");
    assert!(
        err.to_string().contains("maxPhloLimit out of range"),
        "the error must name the offending parameter, got: {err}"
    );
}

/// The adoption gap this pins: a node whose LOCAL configuration diverges from
/// the chain must still RUN the on-chain consensus parameters — local config
/// is not a fork input. `hash_set_casper` is the single adoption point (the
/// protocol-FTT precedent); before adoption, a divergent node would accept
/// blocks its peers reject (parent spread, expiry, repeat window, phlo floor).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn consensus_parameters_are_adopted_from_chain_over_local_config() {
    use std::sync::{Arc, Mutex};

    use block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer;
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::blocks::ingest::block_ingest::IngestHandle;
    use casper::rust::casper::{hash_set_casper, CasperShardConf, MultiParentCasper};
    use casper::rust::estimator::Estimator;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use shared::rust::shared::f1r3fly_events::F1r3flyEvents;

    use crate::util::genesis_builder::GenesisBuilder;
    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, key_value_deploy_storage_from_dyn,
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.max_parent_depth = 21;
    parameters.2.proof_of_stake.deploy_lifespan = 70;
    parameters.2.proof_of_stake.min_phlo_price = (3).into();
    parameters.2.proof_of_stake.epoch_length = 9;
    parameters.2.proof_of_stake.max_phlo_limit = 7_000_000;

    let genesis_context = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis with consensus parameters");

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (runtime_manager, _history) = mk_runtime_manager_with_history_at(&mut *kvm).await;
    let block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let block_dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");
    let deploy_storage = key_value_deploy_storage_from_dyn(&mut *kvm)
        .await
        .expect("deploy storage");
    let mut buffer_kvm = InMemoryStoreManager::new();
    let rejected_deploy_buffer = Arc::new(Mutex::new(
        KeyValueRejectedDeployBuffer::new(&mut buffer_kvm)
            .await
            .expect("rejected buffer"),
    ));

    let (ingest, _ports) = IngestHandle::open(block_store.clone(), block_dag_storage.clone())
        .expect("block ingest opens on a fresh DAG storage");

    // Local conf diverges from the chain on every value.
    let mut local_conf = CasperShardConf::new();
    local_conf.max_parent_depth = 15;
    local_conf.deploy_lifespan = 50;
    local_conf.min_phlo_price = (1).into();
    local_conf.epoch_length = 10000;
    // Added by DR-134 (DR-66 item 5): a node configures the shard of its
    // genesis, which the adopted resource policy checks (DR-99).
    local_conf.shard_name = genesis_context.genesis_block.shard_id.clone();
    local_conf.max_phlo_limit = 20_000_000;

    let casper = hash_set_casper(
        ingest,
        F1r3flyEvents::new(),
        Arc::new(runtime_manager),
        Estimator::apply(),
        block_store,
        block_dag_storage,
        deploy_storage,
        rejected_deploy_buffer,
        None,
        local_conf,
        genesis_context.genesis_block.clone(),
        casper::rust::heartbeat_signal::new_heartbeat_signal_ref(),
    )
    .await
    .expect("hash_set_casper");

    let adopted = casper.casper_shard_conf();
    assert_eq!(
        (
            adopted.max_parent_depth,
            adopted.deploy_lifespan,
            adopted.min_phlo_price.clone(),
            adopted.epoch_length,
            adopted.max_phlo_limit
        ),
        (21, 70, 3.into(), 9, 7_000_000),
        "the on-chain consensus parameters must be adopted over local configuration"
    );
}

/// Strict exploratory-query regression (PR #122 review r3588246166): the
/// lenient exploratory path degrades a runtime EXECUTION FAILURE into an
/// empty result — indistinguishable from "the queried contract method does
/// not exist". For a consensus parameter (the protocol fault-tolerance
/// threshold) that conflation silently routes a transient failure into the
/// local-config fallback and re-opens node-local finalized-floor divergence.
/// The strict variant used by `get_fault_tolerance_threshold_ppm` must
/// PROPAGATE the failure instead, so node startup fails loudly rather than
/// running divergent. This pins the contrast on the same failing term.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn strict_exploratory_query_propagates_execution_failure() {
    with_runtime_manager(
        |runtime_manager, _genesis_context, genesis_block| async move {
            let post_state = genesis_block.body.state.post_state_hash;
            // Fails at reduce time (division by zero evaluated for the send).
            let failing_source = r#"new x in { x!(1 / 0) }"#;
            let failing_par =
                Compiler::source_to_adt(failing_source).expect("compile failing term");

            let runtime = runtime_manager.spawn_runtime().await.unwrap();
            let mut ops = RuntimeOps::new(runtime);

            // Lenient path (display/API callers): degrades to an empty result.
            let lenient = ops
                .play_exploratory_par(failing_par.clone(), &post_state)
                .await;
            assert!(
                matches!(&lenient, Ok(pars) if pars.is_empty()),
                "lenient exploratory path degrades execution failure to an empty \
             result (the hazard the strict variant exists to avoid); got {:?}",
                lenient
            );

            // Strict path (consensus reads): the same failure must propagate.
            let strict = ops
                .play_exploratory_par_strict(failing_par, &post_state)
                .await;
            assert!(
                strict.is_err(),
                "strict exploratory path must propagate an execution failure — \
             degrading it to an empty result would be indistinguishable from \
             'getter absent' and re-open node-local divergence; got {:?}",
                strict
            );
        },
    )
    .await
    .expect("with_runtime_manager");
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// `recompute_materializes_mergeable_entry_for_own_block`, which checks the recompute of the
// mergeable entry of a block of user deploys. The recompute replays the body deploys of the block
// (runtime_manager.rs `ensure_mergeable_entry`), the runtime manager's offered play retires, and
// the protocol-6 executor saves no mergeable channels (the F5 list names the test). Restore:
// sed -n '5779,5922p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__util__rholang__runtime_manager_test.rs

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// `gc_collects_mergeable_data_that_the_recompute_cannot_rebuild`, which checks the garbage
// collection of the mergeable data of user-deploy blocks against the same recompute. Its blocks
// come from the runtime manager's offered play, which retires, and the protocol-6 executor saves no
// mergeable channels (the F5 list names the test). Restore:
// sed -n '5924,6231p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__util__rholang__runtime_manager_test.rs

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the batch tests of the runtime manager's offered play, which retire with their file. Restore:
// git restore --source=14b867d52 -- casper/tests/util/rholang/offered_batch_runtime_test.rs and
// git apply ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__util__rholang__offered_batch_runtime_test.rs.merge-edits.patch
// and
// git show 14b867d52:casper/tests/util/rholang/runtime_manager_test.rs | sed -n '5983,5987p'
