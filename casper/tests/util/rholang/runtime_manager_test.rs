// See casper/src/test/scala/coop/rchain/casper/util/rholang/RuntimeManagerTest.scala

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
// Added by DR-134 (DR-66 item 1): offered compute takes pending candidates.
use block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate;
use casper::rust::errors::CasperError;
use casper::rust::rholang::replay_runtime::ReplayRuntimeOps;
use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::costacc::check_balance::CheckBalance;
use casper::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
// Disabled by DR-134 (DR-66 item 3): both system deploys are deleted with the
// legacy meter.
// use casper::rust::util::rholang::costacc::pre_charge_deploy::PreChargeDeploy;
// use casper::rust::util::rholang::costacc::refund_deploy::RefundDeploy;
use casper::rust::util::rholang::replay_failure::ReplayFailure;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::system_deploy::SystemDeployTrait;
use casper::rust::util::rholang::system_deploy_result::SystemDeployResult;
use casper::rust::util::rholang::system_deploy_user_error::SystemDeployUserError;
use casper::rust::util::rholang::system_deploy_util;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
// Disabled by DR-134 (DR-65, gap G2): only the disabled legacy helpers
// `compute_state` and `replay_compute_state` below named a body-only deploy.
// use crypto::rust::signatures::signed::Signed;
use models::rhoapi::PCost;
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
use models::rust::casper::protocol::casper_message::{ProcessedSystemDeploy, ProcessedUserDeploy};
// Changed by DR-134 (DR-66 item 3): `Cost` and `Env` served only the disabled
// legacy parse-charge test.
// use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
// use rholang::rust::interpreter::env::Env;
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

// Changed by DR-134 (DR-65, gap G2): the legacy helpers above are disabled, so
// the doc comment below no longer says that they stay. The former doc lines 2
// and 3:
// /// the adopted policy of the test genesis. The legacy helper above stays for the
// /// legacy-meter test and the legacy replay-attribution test.
/// Added by DR-134 (DR-66 item 1): `compute_state` for one offered deploy, under
/// the adopted policy of the test genesis. The legacy helpers above are
/// disabled, and this helper replaces them.
async fn compute_offered_state(
    runtime_manager: &mut RuntimeManager,
    genesis_context: &GenesisContext,
    deploy: OfferedDeploy,
    state_hash: &StateHash,
) -> (StateHash, ProcessedUserDeploy) {
    let time_stamp = deploy.envelope.body().time_stamp;
    let adopted = adopted_policy(runtime_manager, &genesis_context.genesis_block).await;
    let (new_state_hash, processed_deploys, _system, _bonds, _leaves) = runtime_manager
        .compute_state_with_bonds_envelopes(
            state_hash,
            vec![PendingDeployCandidate::Envelope(deploy.envelope)],
            Vec::new(), // No system deploys
            BlockData {
                time_stamp,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            },
            None,
            None,
            Some(&adopted),
        )
        .await
        .unwrap();

    let result = processed_deploys.into_iter().next().unwrap();
    (new_state_hash, result)
}

/// Added by DR-134 (DR-66 item 1): `replay_compute_state` for one offered
/// deploy, under the adopted policy of the test genesis. An offered replay
/// checks the post-state that play computed, so the caller passes it.
async fn replay_offered_state(
    runtime_manager: &mut RuntimeManager,
    genesis_context: &GenesisContext,
    processed_deploy: ProcessedUserDeploy,
    state_hash: &StateHash,
    expected_post_state: &StateHash,
) -> Result<StateHash, CasperError> {
    let time_stamp = processed_deploy.timestamp();
    let adopted = adopted_policy(runtime_manager, &genesis_context.genesis_block).await;
    runtime_manager
        .replay_compute_state_envelopes_with_policy(
            state_hash,
            vec![processed_deploy],
            Vec::new(),
            &BlockData {
                time_stamp,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            },
            None,
            false,
            Some(&adopted),
            Some(expected_post_state),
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
            let (post_state, processed) =
                compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &pre_state)
                    .await;
            assert!(!processed.is_failed());
            let processed = ProcessedUserDeploy::from_proto(processed.to_proto()).unwrap();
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
        Some(100000),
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
    let is_failed = processed_deploy.is_failed();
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

/// Builds three distinct, individually-cheap deploys for the play-budget tests.
// Changed by DR-134 (DR-65, gap G2): the three deploys are offers of one
// signer (DEFAULT_SEC), which one block carries as a batch. Each offer takes
// its own timestamp, so the canonical order of the batch is the order below.
// fn three_budget_probe_deploys() -> Vec<Signed<DeployData>> {
//     [
//         "@\"budget-a\"!(1)",
//         "@\"budget-b\"!(2)",
//         "@\"budget-c\"!(3)",
//     ]
//     .iter()
//     .map(|source| {
//         construct_deploy::source_deploy_now_full(
//             source.to_string(),
//             Some(100000),
//             None,
//             None,
//             None,
//             None,
//         )
//         .unwrap()
//     })
//     .collect()
// }
fn three_budget_probe_deploys() -> Vec<OfferedDeploy> {
    let base_time_stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64;
    [
        "@\"budget-a\"!(1)",
        "@\"budget-b\"!(2)",
        "@\"budget-c\"!(3)",
    ]
    .iter()
    .zip(0i64..)
    .map(|(source, offset)| {
        offered_deploy::source_deploy(
            source.to_string(),
            base_time_stamp + offset,
            Some(100000),
            None,
            None,
            None,
            None,
        )
        .expect("a play-budget probe offer builds")
    })
    .collect()
}

#[tokio::test]
async fn an_exhausted_play_budget_still_carries_exactly_one_deploy() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let gen_post_state = genesis_block.body.state.post_state_hash;
            let deploys = three_budget_probe_deploys();
            // Changed by DR-134 (DR-65, gap G2): the block time of the offers.
            // let time_stamp = deploys[0].data.time_stamp;
            let time_stamp = deploys[0].envelope.body().time_stamp;
            // Added by DR-134 (DR-65, gap G2): the offered play takes the
            // adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_context.genesis_block).await;

            // Changed by DR-134 (DR-65, gap G2): the offered play of the batch.
            // The three offers share the signer's purse, so they form one
            // funding group. The zero budget stops the batch after its first
            // member, the group then holds a shipped and a dropped member, and
            // the first member runs again from the block pre-state alone (O-10).
            // let (_state, processed, _sys, _bonds, _leaves) = runtime_manager
            //     .compute_state_with_bonds(
            //         &gen_post_state,
            //         deploys,
            //         Vec::new(),
            //         BlockData {
            //             time_stamp,
            //             block_number: 0,
            //             sender: genesis_context.validator_pks()[0].clone(),
            //             seq_num: 0,
            //         },
            //         None,
            //         Some(std::time::Duration::ZERO),
            //     )
            //     .await
            //     .unwrap();
            let (_state, processed, _sys, _bonds, _leaves) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &gen_post_state,
                    deploys
                        .into_iter()
                        .map(|deploy| PendingDeployCandidate::Envelope(deploy.envelope))
                        .collect(),
                    Vec::new(),
                    BlockData {
                        time_stamp,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    },
                    None,
                    Some(std::time::Duration::ZERO),
                    Some(&adopted),
                )
                .await
                .expect("the offered batch plays under a zero budget");

            // The floor: a spent budget defers the remainder but must never
            // produce an empty carrier — that would be starvation by budget.
            assert_eq!(
                processed.len(),
                1,
                "a zero budget must carry exactly the first deploy and defer the rest"
            );
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn an_ample_play_budget_carries_the_whole_pool() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let gen_post_state = genesis_block.body.state.post_state_hash;
            let deploys = three_budget_probe_deploys();
            // Changed by DR-134 (DR-65, gap G2): the block time of the offers.
            // let time_stamp = deploys[0].data.time_stamp;
            let time_stamp = deploys[0].envelope.body().time_stamp;
            // Added by DR-134 (DR-65, gap G2): the offered play takes the
            // adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_context.genesis_block).await;

            // Changed by DR-134 (DR-65, gap G2): the offered play of the batch.
            // let (_state, processed, _sys, _bonds, _leaves) = runtime_manager
            //     .compute_state_with_bonds(
            //         &gen_post_state,
            //         deploys,
            //         Vec::new(),
            //         BlockData {
            //             time_stamp,
            //             block_number: 0,
            //             sender: genesis_context.validator_pks()[0].clone(),
            //             seq_num: 0,
            //         },
            //         None,
            //         Some(std::time::Duration::from_secs(120)),
            //     )
            //     .await
            //     .unwrap();
            let (_state, processed, _sys, _bonds, _leaves) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &gen_post_state,
                    deploys
                        .into_iter()
                        .map(|deploy| PendingDeployCandidate::Envelope(deploy.envelope))
                        .collect(),
                    Vec::new(),
                    BlockData {
                        time_stamp,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    },
                    None,
                    Some(std::time::Duration::from_secs(120)),
                    Some(&adopted),
                )
                .await
                .expect("the offered batch plays under an ample budget");

            assert_eq!(
                processed.len(),
                3,
                "an unspent budget must not defer anything"
            );
        },
    )
    .await
    .unwrap()
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn balance_deploy_should_compute_rev_balances() {
    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            let user_pk = construct_deploy::DEFAULT_PUB.clone();
            let _ = compare_successful_system_deploys(
                &mut runtime_manager,
                &genesis_context,
                &genesis_block.body.state.post_state_hash,
                &mut CheckBalance {
                    pk: user_pk.clone(),
                    rand: Blake2b512Random::create_from_bytes(&[]),
                },
                &mut CheckBalance {
                    pk: user_pk.clone(),
                    rand: Blake2b512Random::create_from_bytes(&[]),
                },
                |result| *result == 9000000.into(),
            )
            .await
            .unwrap();
        },
    )
    .await
    .unwrap();
}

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
            assert!(result.1.is_failed());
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

            // Added by DR-134 (DR-65, gap G2): the offered play and replay take
            // the adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_context.genesis_block).await;

            // Changed by DR-134 (DR-65, gap G2): the offered play of the batch.
            // let (play_state_hash_0, processed_deploys_0, processed_sys_deploys_0) = runtime_manager
            //     .compute_state(
            //         &gps,
            //         deploys0,
            let (
                play_state_hash_0,
                processed_deploys_0,
                processed_sys_deploys_0,
                _bonds_0,
                _leaves,
            ) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &gps,
                    deploys0
                        .into_iter()
                        .map(|deploy| PendingDeployCandidate::Envelope(deploy.envelope))
                        .collect(),
                    vec![
                        casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                            CloseBlockDeploy {
                                initial_rand:
                                    system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                        genesis_context.validator_pks()[0].clone(),
                                        0,
                                    ),
                            },
                        ),
                    ],
                    BlockData {
                        time_stamp: time,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    },
                    None,
                    // Added by DR-134 (DR-65, gap G2): no play budget, as
                    // `compute_state` passes none, and the adopted policy.
                    None,
                    Some(&adopted),
                )
                .await
                .expect("block 0 plays");
            // Added by DR-134 (DR-65, gap G2): the block carries all three
            // offers.
            assert_eq!(
                processed_deploys_0.len(),
                3,
                "block 0 carries its whole batch"
            );

            let bonds0 = runtime_manager
                .compute_bonds(&play_state_hash_0)
                .await
                .unwrap();

            // Changed by DR-134 (DR-65, gap G2): the offered replay of the
            // batch checks the post-state that play computed.
            // let replay_state_hash_0 = runtime_manager
            //     .replay_compute_state(
            //         &gps,
            //         processed_deploys_0,
            //         processed_sys_deploys_0,
            //         &BlockData {
            //             time_stamp: time,
            //             block_number: 0,
            //             sender: genesis_context.validator_pks()[0].clone(),
            //             seq_num: 0,
            //         },
            //         None,
            //         false,
            //     )
            //     .await
            //     .unwrap();
            let replay_state_hash_0 = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &gps,
                    processed_deploys_0,
                    processed_sys_deploys_0,
                    &BlockData {
                        time_stamp: time,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    },
                    None,
                    false,
                    Some(&adopted),
                    Some(&play_state_hash_0),
                )
                .await
                .expect("block 0 replays");

            assert!(play_state_hash_0 == replay_state_hash_0);

            let bonds1 = runtime_manager
                .compute_bonds(&play_state_hash_0)
                .await
                .unwrap();

            assert!(bonds0 == bonds1);

            // Changed by DR-134 (DR-65, gap G2): the offered play of the batch.
            // let (play_state_hash_1, processed_deploys_1, processed_sys_deploys_1) = runtime_manager
            //     .compute_state(
            //         &play_state_hash_0,
            //         deploys1,
            let (
                play_state_hash_1,
                processed_deploys_1,
                processed_sys_deploys_1,
                _bonds_1,
                _leaves,
            ) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &play_state_hash_0,
                    deploys1
                        .into_iter()
                        .map(|deploy| PendingDeployCandidate::Envelope(deploy.envelope))
                        .collect(),
                    vec![
                        casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                            CloseBlockDeploy {
                                initial_rand:
                                    system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                        genesis_context.validator_pks()[0].clone(),
                                        0,
                                    ),
                            },
                        ),
                    ],
                    BlockData {
                        time_stamp: time,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    },
                    None,
                    // Added by DR-134 (DR-65, gap G2).
                    None,
                    Some(&adopted),
                )
                .await
                .expect("block 1 plays");
            // Added by DR-134 (DR-65, gap G2).
            assert_eq!(
                processed_deploys_1.len(),
                2,
                "block 1 carries its whole batch"
            );

            let bonds2 = runtime_manager
                .compute_bonds(&play_state_hash_1)
                .await
                .unwrap();

            // Changed by DR-134 (DR-65, gap G2): the offered replay of the
            // batch checks the post-state that play computed.
            // let replay_state_hash_1 = runtime_manager
            //     .replay_compute_state(
            //         &play_state_hash_0,
            //         processed_deploys_1,
            //         processed_sys_deploys_1,
            //         &BlockData {
            //             time_stamp: time,
            //             block_number: 0,
            //             sender: genesis_context.validator_pks()[0].clone(),
            //             seq_num: 0,
            //         },
            //         None,
            //         false,
            //     )
            //     .await
            //     .unwrap();
            let replay_state_hash_1 = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &play_state_hash_0,
                    processed_deploys_1,
                    processed_sys_deploys_1,
                    &BlockData {
                        time_stamp: time,
                        block_number: 0,
                        sender: genesis_context.validator_pks()[0].clone(),
                        seq_num: 0,
                    },
                    None,
                    false,
                    Some(&adopted),
                    Some(&play_state_hash_1),
                )
                .await
                .expect("block 1 replays");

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
            let result1 = runtime_manager
                .capture_results(&hash, &deployo1, &adopted)
                .await
                .unwrap();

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

        let many_results = runtime_manager
            .capture_results(&RuntimeManager::empty_state_hash_fixed(), &deploy, &adopted)
            .await
            .unwrap();

        let no_results = runtime_manager
            .capture_results(
                &RuntimeManager::empty_state_hash_fixed(),
                &deploy_no_res,
                &adopted,
            )
            .await
            .unwrap();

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

        let result = runtime_manager
            .capture_results(&RuntimeManager::empty_state_hash_fixed(), &deploy, &adopted)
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

            // Added by DR-134 (DR-66 item 1): offered compute and replay take
            // the adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let genesis_post_state = genesis_block.body.state.post_state_hash;
            let block_data = BlockData {
                time_stamp: time as i64,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            };

            let invalid_blocks = HashMap::new();
            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let (play_post_state, processed_deploys, processed_system_deploys) = runtime_manager
            //     .compute_state(
            //         &genesis_post_state,
            //         vec![deploy],
            let (play_post_state, processed_deploys, processed_system_deploys, _bonds, _leaves) =
                runtime_manager
                    .compute_state_with_bonds_envelopes(
                        &genesis_post_state,
                        vec![PendingDeployCandidate::Envelope(deploy.envelope)],
                        vec![
                            casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                                CloseBlockDeploy {
                                    initial_rand:
                                        system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                            block_data.sender.clone(),
                                            block_data.seq_num,
                                        ),
                                },
                            ),
                        ],
                        block_data.clone(),
                        Some(invalid_blocks.clone()),
                        // Added by DR-134 (DR-66 item 1): no play budget, as
                        // `compute_state` passes none, and the adopted policy.
                        None,
                        Some(&adopted),
                    )
                    .await
                    .unwrap();

            // Changed by DR-134 (DR-66 item 1): the offered replay checks the
            // post-state that play computed.
            // let replay_compute_state_result = runtime_manager
            //     .replay_compute_state(
            let replay_compute_state_result = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &genesis_post_state,
                    processed_deploys,
                    processed_system_deploys,
                    &block_data,
                    Some(invalid_blocks),
                    false,
                    // Added by DR-134 (DR-66 item 1).
                    Some(&adopted),
                    Some(&play_post_state),
                )
                .await
                .unwrap();

            assert!(play_post_state == replay_compute_state_result);
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn replay_attribution_preserves_success_failure_and_cache_paths() {
    use metrics_util::debugging::{DebugValue, DebuggingRecorder};

    with_runtime_manager(
        |mut runtime_manager, genesis_context, genesis_block| async move {
            // Changed by DR-134 (DR-65, gap G2): an offered deploy. Protocol 6
            // refuses the body-only deploy of dev.
            // let deploy = construct_deploy::source_deploy_now_full(
            let deploy = offered_deploy::source_deploy_now_full(
                "@\"attribution\"!(1)".to_string(),
                None,
                None,
                None,
                None,
                None,
            )
            .expect("an offered attribution deploy builds");
            let initial = genesis_block.body.state.post_state_hash;
            // Changed by DR-134 (DR-65, gap G2): the offered compute.
            // let (expected, processed) =
            //     compute_state(&mut runtime_manager, &genesis_context, deploy, &initial).await;
            let (expected, processed) =
                compute_offered_state(&mut runtime_manager, &genesis_context, deploy, &initial)
                    .await;
            runtime_manager
                .delete_mergeable_channels(
                    &expected,
                    genesis_context.validator_pks()[0].bytes.clone(),
                    0,
                )
                .unwrap();
            for attempt in 0..3 {
                // Changed by DR-134 (DR-65, gap G2): an offered deploy binds its
                // cost to its committed evidence, so the failing attempt lowers
                // the usage by one phlo everywhere the deploy commits it
                // (`lower_committed_usage` below). That deploy decodes, and
                // replay rejects it, as dev's replay rejects the lowered cost.
                // let mut candidate = processed.clone();
                // if attempt == 0 {
                //     candidate.cost.cost -= 1;
                // }
                let candidate = match attempt {
                    0 => ProcessedUserDeploy::from_proto(lower_committed_usage(&processed))
                        .expect("the consistently lowered deploy decodes"),
                    _ => processed.clone(),
                };
                let recorder = DebuggingRecorder::new();
                let snapshotter = recorder.snapshotter();
                let guard = metrics::set_default_local_recorder(&recorder);
                // Changed by DR-134 (DR-65, gap G2): the offered replay, which
                // checks the post-state that play computed.
                // let result = replay_compute_state(
                //     &mut runtime_manager,
                //     &genesis_context,
                //     candidate,
                //     &initial,
                // )
                // .await;
                let result = replay_offered_state(
                    &mut runtime_manager,
                    &genesis_context,
                    candidate,
                    &initial,
                    &expected,
                )
                .await;
                drop(guard);
                if attempt == 0 {
                    assert!(result.is_err());
                } else {
                    assert_eq!(result.unwrap(), expected);
                }
                let snapshot = snapshotter.snapshot().into_vec();
                for (stage, count) in [
                    ("lock-wait", usize::from(attempt != 2)),
                    ("execute", usize::from(attempt != 2)),
                    ("save-mergeable", usize::from(attempt == 1)),
                ] {
                    let name = format!("block.replay.runtime.{stage}.time");
                    let actual: usize = snapshot
                        .iter()
                        .filter(|(key, _, _, _)| key.key().name() == name)
                        .map(|(_, _, _, value)| match value {
                            DebugValue::Histogram(values) => {
                                assert!(values.iter().all(|value| value.into_inner().is_finite()
                                    && value.into_inner() >= 0.0));
                                values.len()
                            }
                            _ => 0,
                        })
                        .sum();
                    assert_eq!(actual, count, "{name}, attempt={attempt}");
                }
            }
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_state_should_charge_deploys_separately() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            // Changed by DR-134 (DR-65, gap G2): the cost of an offered deploy is
            // its native cost (its COMMs and its stored bytes at the schedule
            // price). There is no precharge and no refund.
            // fn deploy_cost(p: &[ProcessedDeploy]) -> u64 { p.iter().map(|d| d.cost.cost).sum() }
            fn deploy_cost(p: &[ProcessedUserDeploy]) -> u64 {
                p.iter().map(|d| d.cost().cost).sum()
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
            // Added by DR-134 (DR-65, gap G2): the offered play takes the
            // adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_context.genesis_block).await;

            let invalid_blocks = HashMap::new();
            // Changed by DR-134 (DR-65, gap G2): the offered play of the first
            // offer alone.
            // let (_, first_deploy, _) = runtime_manager
            //     .compute_state(
            //         &genesis_post_state,
            //         vec![construct_deploy::source_deploy(
            //             r#"for(@x <- @"w") { @"z"!("Got x") } "#.to_string(),
            //             123,
            //             None,
            //             None,
            //             None,
            //             None,
            //             None,
            //         )
            //         .unwrap()],
            let (_, first_deploy, _, _, _leaves) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &genesis_post_state,
                    vec![PendingDeployCandidate::Envelope(
                        offered_deploy::source_deploy(
                            r#"for(@x <- @"w") { @"z"!("Got x") } "#.to_string(),
                            123,
                            None,
                            None,
                            None,
                            None,
                            None,
                        )
                        .expect("offer 0 builds")
                        .envelope,
                    )],
                    vec![
                        casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                            CloseBlockDeploy {
                                initial_rand:
                                    system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                        block_data.sender.clone(),
                                        block_data.seq_num,
                                    ),
                            },
                        ),
                    ],
                    block_data.clone(),
                    Some(invalid_blocks.clone()),
                    // Added by DR-134 (DR-65, gap G2): no play budget, as
                    // `compute_state` passes none, and the adopted policy.
                    None,
                    Some(&adopted),
                )
                .await
                .expect("the first offer plays alone");

            // Changed by DR-134 (DR-65, gap G2): the offered play of the second
            // offer alone.
            // let (_, second_deploy, _) = runtime_manager
            //     .compute_state(
            //         &genesis_post_state,
            //         vec![construct_deploy::source_deploy(
            //             r#"for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) | @"x"!(1) | @"y"!(10) } "#
            //                 .to_string(),
            //             123,
            //             None,
            //             None,
            //             None,
            //             None,
            //             None,
            //         )
            //         .unwrap()],
            let (_, second_deploy, _, _, _leaves) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &genesis_post_state,
                    vec![PendingDeployCandidate::Envelope(
                        offered_deploy::source_deploy(
                            r#"for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) | @"x"!(1) | @"y"!(10) } "#
                                .to_string(),
                            123,
                            None,
                            None,
                            None,
                            None,
                            None,
                        )
                        .expect("offer 1 builds")
                        .envelope,
                    )],
                    vec![
                        casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                            CloseBlockDeploy {
                                initial_rand:
                                    system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                        block_data.sender.clone(),
                                        block_data.seq_num,
                                    ),
                            },
                        ),
                    ],
                    block_data.clone(),
                    Some(invalid_blocks.clone()),
                    // Added by DR-134 (DR-65, gap G2).
                    None,
                    Some(&adopted),
                )
                .await
                .expect("the second offer plays alone");

            // Changed by DR-134 (DR-65, gap G2): the offered play of the batch of
            // both offers.
            // let (_, compound_deploy, _) = runtime_manager
            //     .compute_state(
            //         &genesis_post_state,
            //         vec![deploy0, deploy1],
            let (_, compound_deploy, _, _, _leaves) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &genesis_post_state,
                    vec![
                        PendingDeployCandidate::Envelope(deploy0.envelope),
                        PendingDeployCandidate::Envelope(deploy1.envelope),
                    ],
                    vec![
                        casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                            CloseBlockDeploy {
                                initial_rand:
                                    system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                        block_data.sender.clone(),
                                        block_data.seq_num,
                                    ),
                            },
                        ),
                    ],
                    block_data.clone(),
                    Some(invalid_blocks.clone()),
                    // Added by DR-134 (DR-65, gap G2).
                    None,
                    Some(&adopted),
                )
                .await
                .expect("the batch of both offers plays");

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
            let matched_first = compound_deploy
                .iter()
                .find(|d| d.identity_bytes() == first_deploy[0].identity_bytes())
                .cloned()
                .expect("Expected at least one matching deploy");
            assert_eq!(first_deploy_cost, deploy_cost(&[matched_first]));

            // Changed by DR-134 (DR-65, gap G2): matched by envelope identity.
            // let matched_second = compound_deploy
            //     .iter()
            //     .find(|d| d.deploy == second_deploy[0].deploy)
            let matched_second = compound_deploy
                .iter()
                .find(|d| d.identity_bytes() == second_deploy[0].identity_bytes())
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

/// Added by DR-134 (DR-66 item 1): the rejection of an offered processed
/// deploy whose cost differs from the usage that its committed evidence
/// holds (`OfferedProcessedDeploy::evidence` in
/// models/src/rust/casper/protocol/offered_processed_deploy.rs).
const OFFERED_COST_DISCREPANCY: &str =
    "processed funded deploy differs from its signed offer or evidence";

/// Added by DR-134 (DR-66 item 1): `invalid_replay` for an offered deploy.
/// Play runs the deploy with the close-block system deploy, as
/// `invalid_replay` does, and `failed` is the failure flag that play must
/// publish. The offered replay of the play result must reach the play
/// post-state. That replay rejects a measured usage other than the usage
/// that the evidence commits (`replay_native_offered_witness` in
/// casper/src/rust/util/rholang/costacc/direct_wallet_funding/execution/replay.rs),
/// so the committed usage is the replay cost. The proto form of the processed
/// deploy then carries the play cost minus 1, as `invalid_replay` sets it.
/// An offered processed deploy binds its cost to its committed evidence, so
/// no offered processed deploy holds that cost, and the replay, which checks
/// the same binding again, never receives it. The result is the lowered cost,
/// the replay cost and the decode of the lowered proto form.
// Changed by DR-134 (DR-66 item 1): the result also holds the replay of the
// processed deploy whose usage `lower_committed_usage` lowers by one phlo in
// every place that the deploy commits it. That deploy decodes, so replay must
// reject it, as dev's replay rejects the lowered cost.
// async fn invalid_offered_replay(
//     source: String,
//     failed: bool,
// ) -> (u64, u64, Result<ProcessedUserDeploy, String>) {
async fn invalid_offered_replay(
    source: String,
    failed: bool,
) -> (
    u64,
    u64,
    Result<ProcessedUserDeploy, String>,
    Result<StateHash, CasperError>,
) {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let deploy = offered_deploy::source_deploy_now_full(
                source,
                Some(10000),
                None,
                None,
                None,
                None,
            )
            .expect("an offered test deploy builds");

            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("the clock is after the epoch")
                .as_millis() as i64;

            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let gen_post_state = genesis_block.body.state.post_state_hash;
            let block_data = BlockData {
                time_stamp: time,
                block_number: 0,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
            };

            let invalid_blocks = HashMap::new();

            let (play_post_state, processed_deploys, processed_system_deploys, _bonds, _leaves) =
                runtime_manager
                    .compute_state_with_bonds_envelopes(
                        &gen_post_state,
                        vec![PendingDeployCandidate::Envelope(deploy.envelope)],
                        vec![
                            casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                                CloseBlockDeploy {
                                    initial_rand:
                                        system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                            block_data.sender.clone(),
                                            block_data.seq_num,
                                        ),
                                },
                            ),
                        ],
                        block_data.clone(),
                        Some(invalid_blocks.clone()),
                        None,
                        Some(&adopted),
                    )
                    .await
                    .expect("play runs the offered deploy");
            let processed_deploy = processed_deploys
                .first()
                .expect("play returns the offered deploy")
                .clone();
            assert_eq!(
                processed_deploy.is_failed(),
                failed,
                "play publishes the expected failure flag"
            );
            let processed_deploy_cost = processed_deploy.cost().cost;

            let replay_post_state = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &gen_post_state,
                    processed_deploys,
                    // Changed by DR-134 (DR-66 item 1): the lowered replay
                    // below takes the same system deploys.
                    // processed_system_deploys,
                    processed_system_deploys.clone(),
                    &block_data,
                    // Changed by DR-134 (DR-66 item 1).
                    // Some(invalid_blocks),
                    Some(invalid_blocks.clone()),
                    false,
                    Some(&adopted),
                    Some(&play_post_state),
                )
                .await
                .expect("the offered replay accepts the deploy that play processed");
            assert_eq!(replay_post_state, play_post_state);
            let replay_cost = processed_deploy
                .as_offered()
                .expect("play processes an offered deploy")
                .evidence(models::rust::cost_protocol_limits::offered_funded_v6_limits().evidence)
                .expect("the committed evidence decodes")
                .phlo_used;

            let initial_cost = processed_deploy_cost
                .checked_sub(1)
                .expect("the play cost is positive");
            let mut invalid_proto = processed_deploy.to_proto();
            invalid_proto.cost = Some(PCost { cost: initial_cost });
            // Added by DR-134 (DR-66 item 1): the deploy that commits the
            // lowered usage everywhere decodes, and replay receives it.
            let lowered = ProcessedUserDeploy::from_proto(lower_committed_usage(&processed_deploy))
                .expect("the consistently lowered deploy satisfies every binding of its type");
            assert_eq!(lowered.cost().cost, initial_cost);
            let lowered_replay = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &gen_post_state,
                    vec![lowered],
                    processed_system_deploys,
                    &block_data,
                    Some(invalid_blocks),
                    false,
                    Some(&adopted),
                    Some(&play_post_state),
                )
                .await;
            // Changed by DR-134 (DR-66 item 1): the replay of the lowered
            // deploy is part of the result.
            // (
            //     initial_cost,
            //     replay_cost,
            //     ProcessedUserDeploy::from_proto(invalid_proto),
            // )
            (
                initial_cost,
                replay_cost,
                ProcessedUserDeploy::from_proto(invalid_proto),
                lowered_replay,
            )
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

/// Added by DR-134 (DR-66 item 1): the proto form of `processed` with its usage
/// lowered by one phlo in every place that the processed deploy commits it:
/// the cost, the committed usage and the fresh phlo of the evidence, and the
/// resource debit and post balance of the wallet receipt. The lowered form
/// satisfies every binding of the offered processed deploy type, so only the
/// replay of the run can reject it.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price and the receipt amounts are
// U256 token amounts, so the lowered receipt uses checked U256 arithmetic (it used u128 and u64
// `-=` and `+=`).
fn lower_committed_usage(processed: &ProcessedUserDeploy) -> models::casper::ProcessedDeployProto {
    use models::rust::native_wallet_receipt::{NativeWalletReceiptLimits, NativeWalletReceiptV1};
    use models::rust::phlo_wire::PhloWireLimits;

    let protocol = models::rust::cost_protocol_limits::offered_funded_v6_limits();
    let offered = processed
        .as_offered()
        .expect("play processes an offered deploy");
    let mut evidence = offered
        .evidence(protocol.evidence)
        .expect("the committed evidence decodes");
    let wallet_limits = NativeWalletReceiptLimits {
        wire: PhloWireLimits {
            total_bytes: protocol.evidence.field_bytes,
            field_bytes: protocol.evidence.field_bytes,
        },
        payers: protocol.envelope.payload.funding.sources,
    };
    let mut wallet = NativeWalletReceiptV1::decode(evidence.wallet_settlement, wallet_limits)
        .expect("the committed wallet receipt decodes");
    assert_eq!(
        evidence.retained_phlo, 0,
        "an owner-direct offer retains no phlo"
    );
    assert_eq!(wallet.rows.len(), 1, "an owner-direct offer has one payer");
    let price = evidence.phlo_price;
    evidence.phlo_used = evidence
        .phlo_used
        .checked_sub(1)
        .expect("the committed usage is positive");
    evidence.fresh_phlo = evidence
        .fresh_phlo
        .checked_sub(1)
        .expect("the fresh phlo is positive");
    wallet.resource_rev = wallet
        .resource_rev
        .checked_sub(price)
        .expect("the receipt pays for at least one phlo");
    wallet.rows[0].resource_rev = wallet.rows[0]
        .resource_rev
        .checked_sub(price)
        .expect("the row pays for at least one phlo");
    wallet.rows[0].post_balance = wallet.rows[0]
        .post_balance
        .checked_add(price)
        .expect("a test balance stays below 2^256-1");
    let wallet_bytes = wallet
        .encode(wallet_limits)
        .expect("the lowered wallet receipt encodes");
    evidence.wallet_settlement = &wallet_bytes;
    let evidence_bytes = evidence
        .encode(protocol.evidence)
        .expect("the lowered evidence encodes");
    let mut proto = processed.to_proto();
    proto.cost = Some(PCost {
        cost: evidence.phlo_used,
    });
    proto.native_cost_evidence = Some(evidence_bytes.into());
    proto
}

/// Added by DR-134 (DR-66 item 1): the replay rejection of a deploy whose
/// committed usage is lower than the usage that the run records
/// (`decode_committed_runtime_recording` in
/// casper/src/rust/util/rholang/costacc/offered_evidence.rs).
const OFFERED_REPLAY_COST_DISCREPANCY: &str =
    "native budget recording differs from committed offer or usage";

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
    // Changed by DR-134 (DR-66 item 1): the replay of the consistently
    // lowered deploy is also checked.
    // let (initial_cost, replay_cost, invalid) =
    let (initial_cost, replay_cost, invalid, lowered_replay) =
        invalid_offered_replay("@0!(0) | for(@0 <- @0){ Nil }".to_string(), false).await;
    assert_eq!(initial_cost.checked_add(1), Some(replay_cost));
    assert_eq!(
        invalid.expect_err("a processed deploy with the lowered cost is rejected"),
        OFFERED_COST_DISCREPANCY
    );
    let error = lowered_replay.expect_err("replay rejects the consistently lowered usage");
    assert!(
        error.to_string().contains(OFFERED_REPLAY_COST_DISCREPANCY),
        "replay rejects the lowered usage as a cost discrepancy: {error}"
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
    // Changed by DR-134 (DR-66 item 1): the replay of the consistently
    // lowered deploy is also checked.
    // let (initial_cost, replay_cost, invalid) =
    let (initial_cost, replay_cost, invalid, lowered_replay) =
        invalid_offered_replay("@0!(0) | for(@x <- @0){ x.undefined() }".to_string(), true).await;
    assert_eq!(initial_cost.checked_add(1), Some(replay_cost));
    assert_eq!(
        invalid.expect_err("a processed deploy with the lowered cost is rejected"),
        OFFERED_COST_DISCREPANCY
    );
    let error = lowered_replay.expect_err("replay rejects the consistently lowered usage");
    assert!(
        error.to_string().contains(OFFERED_REPLAY_COST_DISCREPANCY),
        "replay rejects the lowered usage as a cost discrepancy: {error}"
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

            // Added by DR-134 (DR-66 item 1): offered compute and replay take
            // the adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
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

            let invalid_blocks = HashMap::new();
            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let (state_hash, processed_deploys, processed_sys_deploys) = runtime_manager
            //     .compute_state(
            //         &gen_post_state,
            //         vec![deploy],
            let (state_hash, processed_deploys, processed_sys_deploys, _bonds, _leaves) =
                runtime_manager
                    .compute_state_with_bonds_envelopes(
                        &gen_post_state,
                        vec![PendingDeployCandidate::Envelope(deploy.envelope)],
                        Vec::new(), // No system deploys
                        block_data.clone(),
                        Some(invalid_blocks.clone()),
                        // Added by DR-134 (DR-66 item 1): no play budget, as
                        // `compute_state` passes none, and the adopted policy.
                        None,
                        Some(&adopted),
                    )
                    .await
                    .unwrap();

            // Changed by DR-134 (DR-66 item 1): the offered replay checks the
            // post-state that play computed.
            // let replay_state_hash = runtime_manager
            //     .replay_compute_state(
            let replay_state_hash = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &gen_post_state,
                    processed_deploys,
                    processed_sys_deploys,
                    &block_data,
                    Some(invalid_blocks),
                    false,
                    // Added by DR-134 (DR-66 item 1).
                    Some(&adopted),
                    Some(&state_hash),
                )
                .await
                .unwrap();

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

    // Added by DR-134 (DR-66 item 1): offered compute and replay take the
    // adopted policy of the test genesis. A third runtime manager loads it, so
    // that the play and replay managers run no other evaluation.
    let mut kvm_policy = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (rm_policy, _) = mk_runtime_manager_with_history_at(&mut *kvm_policy).await;
    let adopted = adopted_policy(&rm_policy, &genesis_block).await;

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

        // Changed by DR-134 (DR-66 item 1): the offered compute. The replay
        // below checks the play post-state.
        // let (_play_post, play_deploys, play_sys_deploys) = rm_play
        //     .compute_state(
        //         &genesis_post_state,
        //         vec![deploy],
        //         Vec::new(),
        //         play_block_data.clone(),
        //         None,
        //     )
        let (play_post, play_deploys, play_sys_deploys, _bonds, _leaves) = rm_play
            .compute_state_with_bonds_envelopes(
                &genesis_post_state,
                vec![PendingDeployCandidate::Envelope(deploy.envelope)],
                Vec::new(),
                play_block_data.clone(),
                None,
                None,
                Some(&adopted),
            )
            .await
            .unwrap();

        // Changed by DR-134 (DR-66 item 1).
        // let play_cost = play_deploys[0].cost.cost;
        let play_cost = play_deploys[0].cost().cost;

        let mut kvm_replay = mk_test_rnode_store_manager_from_genesis(&genesis_context);
        let (rm_replay, _) = mk_runtime_manager_with_history_at(&mut *kvm_replay).await;

        // Changed by DR-134 (DR-66 item 1): the offered replay.
        // let replay_result = rm_replay
        //     .replay_compute_state(
        let replay_result = rm_replay
            .replay_compute_state_envelopes_with_policy(
                &genesis_post_state,
                play_deploys,
                play_sys_deploys,
                &play_block_data,
                None,
                false,
                // Added by DR-134 (DR-66 item 1).
                Some(&adopted),
                Some(&play_post),
            )
            .await;

        match replay_result {
            Ok(_) => {}
            Err(CasperError::ReplayFailure(ref failure)) => {
                failures.push(format!(
                    "attempt {}: play_cost={}, {:?}",
                    attempt, play_cost, failure
                ));
            }
            Err(e) => {
                failures.push(format!("attempt {}: {:?}", attempt, e));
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
    // Added by DR-134 (DR-66 item 1): offered compute takes the adopted policy
    // of the test genesis.
    let adopted = adopted_policy(&rm, &genesis_context.genesis_block).await;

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

    // Changed by DR-134 (DR-66 item 1): the offered compute.
    // let (post_state_1, pd1_vec, _) = rm
    //     .compute_state(
    //         &current_state,
    //         vec![deploy1],
    let (post_state_1, pd1_vec, _, _bonds, _leaves) = rm
        .compute_state_with_bonds_envelopes(
            &current_state,
            vec![PendingDeployCandidate::Envelope(deploy1.envelope)],
            Vec::new(),
            BlockData {
                time_stamp: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64,
                block_number: block_number as i64,
                sender: genesis_context.validator_pks()[0].clone(),
                seq_num: block_number as i32,
            },
            None,
            // Added by DR-134 (DR-66 item 1): no play budget, as
            // `compute_state` passes none, and the adopted policy.
            None,
            Some(&adopted),
        )
        .await
        .unwrap();

    let pd1 = &pd1_vec[0];
    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !pd1.is_failed,
    //     "Step 1: bridge deploy failed: {:?}",
    //     pd1.system_deploy_error
    // );
    // tracing::info!(
    //     "Step 1: cost={}, events={}",
    //     pd1.cost.cost,
    //     pd1.deploy_log.len()
    // );
    assert!(
        !pd1.is_failed(),
        "Step 1: bridge deploy failed: {:?}",
        pd1.cost()
    );
    tracing::info!(
        "Step 1: cost={}, events={}",
        pd1.cost().cost,
        pd1.deploy_log().len()
    );

    let deploy1_data = rm
        .get_data(
            post_state_1.clone(),
            // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of an
            // offered deploy is its identity.
            // &make_deploy_id_par(&pd1_vec[0].deploy.sig),
            &make_deploy_id_par(pd1_vec[0].identity_bytes()),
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

        // Changed by DR-134 (DR-66 item 1): the offered compute.
        // let (post_state_n, pdn_vec, _) = rm
        //     .compute_state(
        //         &current_state,
        //         vec![deploy],
        let (post_state_n, pdn_vec, _, _bonds, _leaves) = rm
            .compute_state_with_bonds_envelopes(
                &current_state,
                vec![PendingDeployCandidate::Envelope(deploy.envelope)],
                Vec::new(),
                BlockData {
                    time_stamp: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_millis() as i64,
                    block_number: block_number as i64,
                    sender: genesis_context.validator_pks()[0].clone(),
                    seq_num: block_number as i32,
                },
                None,
                // Added by DR-134 (DR-66 item 1): no play budget, as
                // `compute_state` passes none, and the adopted policy.
                None,
                Some(&adopted),
            )
            .await
            .unwrap();

        let pdn = &pdn_vec[0];
        // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
        // system deploy error. The message shows its charged cost.
        // assert!(
        //     !pdn.is_failed,
        //     "{}: deploy failed: {:?}",
        //     name, pdn.system_deploy_error
        // );
        assert!(
            !pdn.is_failed(),
            "{}: deploy failed: {:?}",
            name,
            pdn.cost()
        );
        let deploy_data = rm
            .get_data(
                post_state_n.clone(),
                // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of
                // an offered deploy is its identity.
                // &make_deploy_id_par(&pdn_vec[0].deploy.sig),
                &make_deploy_id_par(pdn_vec[0].identity_bytes()),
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
        tracing::info!(
            "  {}: cost={}, events={}, deployId_data={}",
            name,
            pdn.cost().cost,
            pdn.deploy_log().len(),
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
            failures.push(format!(
                "{} returned no data. cost={}, events={}",
                name,
                pdn.cost().cost,
                pdn.deploy_log().len()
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

/// Tests that bridge registry entries survive multi-parent DAG merge.
///
/// Deploys bridge.rho on block A (from genesis), creates empty block B (from
/// genesis, sibling branch), merges [A, B] via compute_parents_post_state,
/// then queries getNonce from the merged state.
///
/// Reproduces: system-integration docs/TODO.md "Contract query deploy returns
/// empty deployId after finalization (intermittent)"
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bridge_query_survives_multi_parent_merge() {
    use std::collections::HashMap;

    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
    use casper::rust::genesis::genesis::Genesis;
    use casper::rust::util::proto_util;
    // Changed by DR-134 (DR-66 item 1): the deploys of blocks A and Q take the
    // offered checkpoint. The empty block B keeps the legacy checkpoint.
    // use casper::rust::util::rholang::interpreter_util::{
    //     compute_deploys_checkpoint, compute_parents_post_state,
    // };
    use casper::rust::util::rholang::interpreter_util::{
        compute_deploys_checkpoint, compute_deploys_checkpoint_envelopes,
        compute_parents_post_state,
    };
    use dashmap::DashSet;
    use models::rust::block_hash::BlockHash;
    use models::rust::block_implicits;
    use rholang::rust::interpreter::external_services::ExternalServices;

    // Changed by DR-134 (DR-66 item 1): the shard configuration of an offered
    // snapshot.
    // use crate::util::rholang::resources::{
    //     block_dag_storage_from_dyn, mergeable_store_from_dyn,
    //     mk_test_rnode_store_manager_from_genesis,
    // };
    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, mergeable_store_from_dyn,
        mk_test_rnode_store_manager_from_genesis, offered_shard_conf,
    };

    crate::init_logger();
    let genesis_context = crate::util::rholang::resources::genesis_context()
        .await
        .unwrap();
    let genesis_block = genesis_context.genesis_block.clone();
    let genesis_hash = genesis_block.block_hash.clone();
    let genesis_state = proto_util::post_state_hash(&genesis_block);
    let genesis_bonds = genesis_block.body.state.bonds.clone();
    let validator: prost::bytes::Bytes = genesis_context.validator_pks()[0].bytes.clone();
    let shard_name = genesis_block.shard_id.clone();

    // Create all stores from the same KVM (shared genesis scope)
    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);

    let rspace_store = kvm.r_space_stores().await.expect("rspace stores");
    let mergeable_store = mergeable_store_from_dyn(&mut *kvm)
        .await
        .expect("mergeable store");
    let (rm, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );
    // Added by DR-134 (DR-66 item 1): an offered checkpoint takes the adopted
    // policy of the test genesis.
    let adopted = adopted_policy(&rm, &genesis_block).await;

    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");

    block_store
        .put_block_message(&genesis_block)
        .expect("store genesis");
    dag_storage
        .insert(
            &genesis_block,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
        )
        .expect("dag genesis");

    let now_millis = || -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    };

    let mk_snapshot = |lfb: &BlockHash| -> CasperSnapshot {
        let mut snapshot = CasperSnapshot::new(
            dag_storage
                .get_representation()
                .expect("dag representation"),
            dag_storage
                .genesis_hash()
                .expect("genesis hash")
                .expect("genesis is held"),
        );
        snapshot.last_finalized_block = lfb.clone();
        let mut max_seq_nums: HashMap<prost::bytes::Bytes, u64> = HashMap::new();
        max_seq_nums.insert(validator.clone(), 0);
        snapshot.max_seq_nums = max_seq_nums;
        let mut shard_conf = CasperShardConf::new();
        shard_conf.shard_name = shard_name.clone();
        // Added by DR-134 (DR-66 item 1): an offered checkpoint adopts the
        // genesis policy again under this shard configuration.
        let offered = offered_shard_conf(&genesis_block);
        shard_conf.casper_version = offered.casper_version;
        shard_conf.min_phlo_price = offered.min_phlo_price;
        shard_conf.max_parent_depth = 0;
        shard_conf.deploy_lifespan = 50;
        let mut bonds_map = HashMap::new();
        bonds_map.insert(validator.clone(), 100.into());
        snapshot.on_chain_state = OnChainCasperState {
            shard_conf,
            bonds_map,
            active_validators: vec![validator.clone()],
        };
        snapshot.deploys_in_scope = std::sync::Arc::new(DashSet::new());
        snapshot
    };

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

    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");

    // --- Block A: bridge deploy from genesis ---
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let bridge_deploy =
    //     construct_deploy::source_deploy_now_full(bridge_rho, None, None, None, None, None).unwrap();
    let bridge_deploy =
        offered_deploy::source_deploy_now_full(bridge_rho, None, None, None, None, None).unwrap();

    let block_a_raw = block_implicits::get_random_block(
        Some(1),
        Some(1),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(bridge_deploy)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );

    let parents_a = vec![genesis_block.clone()];
    // Changed by DR-134 (DR-66 item 1): the offered candidate.
    // let deploys_a = proto_util::deploys(&block_a_raw)
    //     .into_iter()
    //     .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //     .collect();
    let deploys_a = vec![PendingDeployCandidate::Envelope(bridge_deploy.envelope)];
    let snapshot_a = mk_snapshot(&genesis_hash);
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_a = compute_deploys_checkpoint(
    //     &mut block_store,
    //     parents_a,
    //     deploys_a,
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &snapshot_a,
    //     &rm,
    //     BlockData::from_block(&block_a_raw),
    let checkpoint_a = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        parents_a,
        deploys_a,
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &snapshot_a,
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_a_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block A");

    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_a.deploys[0].is_failed,
    //     "Bridge deploy failed: {:?}",
    //     checkpoint_a.deploys[0].system_deploy_error
    // );
    assert!(
        !checkpoint_a.deploys[0].is_failed(),
        "Bridge deploy failed: {:?}",
        checkpoint_a.deploys[0].cost()
    );

    let mut block_a = block_a_raw;
    block_a.body.state.post_state_hash = checkpoint_a.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_a.body.deploys = checkpoint_a
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_a.body.deploys = checkpoint_a.deploys.clone();
    block_a.body.system_deploys = checkpoint_a.system_deploys;
    block_a.body.state.bonds = checkpoint_a.bonds;
    block_store.put_block_message(&block_a).expect("store A");
    dag_storage
        .insert(
            &block_a,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .expect("dag A");

    // Verify bridge wrote data and extract queryUri
    let bridge_data = rm
        .get_data(
            checkpoint_a.post_state_hash.clone(),
            // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of an
            // offered deploy is its identity.
            // &make_deploy_id_par(&checkpoint_a.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_a.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();
    assert!(
        !bridge_data.is_empty(),
        "Bridge deploy wrote no data to deployId"
    );

    let uri_regex = regex::Regex::new(r"rho:id:[a-zA-Z0-9]+").unwrap();
    let data_str = format!("{:?}", bridge_data);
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

    // --- Block B: empty block from genesis (sibling branch) ---
    let block_b_raw = block_implicits::get_random_block(
        Some(1),
        Some(2),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        Some(1),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );

    let parents_b = vec![genesis_block.clone()];
    let snapshot_b = mk_snapshot(&genesis_hash);
    let checkpoint_b = compute_deploys_checkpoint(
        &mut block_store,
        parents_b,
        Vec::new(),
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &snapshot_b,
        &rm,
        BlockData::from_block(&block_b_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block B");

    let mut block_b = block_b_raw;
    block_b.body.state.post_state_hash = checkpoint_b.post_state_hash.clone();
    block_b.body.deploys = checkpoint_b.deploys.into_iter().map(Into::into).collect();
    block_b.body.system_deploys = checkpoint_b.system_deploys;
    block_b.body.state.bonds = checkpoint_b.bonds;
    block_store.put_block_message(&block_b).expect("store B");
    dag_storage
        .insert(
            &block_b,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .expect("dag B");

    // --- Merge [A, B] ---
    let parents = vec![block_a.clone(), block_b.clone()];
    let snapshot_merge = mk_snapshot(&genesis_hash);
    let latest_messages: std::collections::BTreeMap<_, _> = snapshot_merge
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let merged = compute_parents_post_state(
        &block_store,
        parents,
        &snapshot_merge,
        &rm,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("merge parents");

    assert!(
        merged.rejected_user.is_empty(),
        "Merge rejected deploys: {:?}",
        merged
            .rejected_user
            .iter()
            .map(|record| hex::encode(&record.sig[..8.min(record.sig.len())]))
            .collect::<Vec<_>>()
    );

    // --- Query getNonce from merged state ---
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
        query_uri
    );

    // Changed by DR-134 (DR-66 item 1): an offered deploy. Block A is an
    // ancestor of the query block, so its signer can sign this deploy too.
    // let query_deploy =
    //     construct_deploy::source_deploy_now_full(get_nonce_rho, None, None, None, None, None)
    //         .unwrap();
    let query_deploy =
        offered_deploy::source_deploy_now_full(get_nonce_rho, None, None, None, None, None)
            .unwrap();

    let query_block_raw = block_implicits::get_random_block(
        Some(2),
        Some(3),
        Some(merged.state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![block_a.block_hash.clone(), block_b.block_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope.
        // Some(vec![ProcessedDeploy::empty(query_deploy)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );

    let parents_q = vec![block_a.clone(), block_b.clone()];
    // Changed by DR-134 (DR-66 item 1): the offered candidate.
    // let deploys_q = proto_util::deploys(&query_block_raw)
    //     .into_iter()
    //     .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //     .collect();
    let deploys_q = vec![PendingDeployCandidate::Envelope(query_deploy.envelope)];
    let snapshot_q = mk_snapshot(&genesis_hash);
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_q = compute_deploys_checkpoint(
    //     &mut block_store,
    //     parents_q,
    //     deploys_q,
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &snapshot_q,
    //     &rm,
    //     BlockData::from_block(&query_block_raw),
    let checkpoint_q = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        parents_q,
        deploys_q,
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &snapshot_q,
        &rm,
        Some(&adopted),
        BlockData::from_block(&query_block_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute query block");

    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_q.deploys[0].is_failed,
    //     "Query deploy failed: {:?}",
    //     checkpoint_q.deploys[0].system_deploy_error
    // );
    assert!(
        !checkpoint_q.deploys[0].is_failed(),
        "Query deploy failed: {:?}",
        checkpoint_q.deploys[0].cost()
    );

    let query_data = rm
        .get_data(
            checkpoint_q.post_state_hash,
            // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of an
            // offered deploy is its identity.
            // &make_deploy_id_par(&checkpoint_q.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_q.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();

    assert!(
        !query_data.is_empty(),
        "Bridge query returned empty deployId after multi-parent merge. \
         The merge did not preserve the bridge's registry entries when \
         combining a bridge branch with an empty sibling branch."
    );
}

/// Two independent contracts both call insertArbitrary, inserting DISTINCT
/// registry leaves from sibling branches. They genuinely RACE at the raw level —
/// both read-modify-write the SAME shared TreeHashMap internal-node produce
/// channels (`racesForSameIOEvent: produceRaces=2`) — yet because they touch
/// DIFFERENT leaves the merge keeps BOTH. The correct outcome is therefore
/// `rejected == 0` with both contracts' data present in the merged state
/// (verified below). The raw race is asserted so `rejected == 0` is not a
/// vacuous merge of disjoint branches.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_registry_inserts_should_not_conflict() {
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
    use casper::rust::genesis::genesis::Genesis;
    use casper::rust::util::proto_util;
    // Changed by DR-134 (DR-66 item 1): blocks A and B take the offered
    // checkpoint.
    // use casper::rust::util::rholang::interpreter_util::{
    //     compute_deploys_checkpoint, compute_parents_post_state,
    // };
    use casper::rust::util::rholang::interpreter_util::{
        compute_deploys_checkpoint_envelopes, compute_parents_post_state,
    };
    use dashmap::DashSet;
    use models::rust::block_hash::BlockHash;
    use models::rust::block_implicits;
    use rholang::rust::interpreter::external_services::ExternalServices;

    // Changed by DR-134 (DR-66 item 1): the shard configuration of an offered
    // snapshot.
    // use crate::util::rholang::resources::{
    //     block_dag_storage_from_dyn, mergeable_store_from_dyn,
    //     mk_test_rnode_store_manager_from_genesis,
    // };
    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, mergeable_store_from_dyn,
        mk_test_rnode_store_manager_from_genesis, offered_shard_conf,
    };

    crate::init_logger();
    let genesis_context = crate::util::rholang::resources::genesis_context()
        .await
        .unwrap();
    let genesis_block = genesis_context.genesis_block.clone();
    let genesis_hash = genesis_block.block_hash.clone();
    let genesis_state = proto_util::post_state_hash(&genesis_block);
    let genesis_bonds = genesis_block.body.state.bonds.clone();
    let validator: prost::bytes::Bytes = genesis_context.validator_pks()[0].bytes.clone();
    let shard_name = genesis_block.shard_id.clone();

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let rspace_store = kvm.r_space_stores().await.expect("rspace stores");
    let mergeable_store = mergeable_store_from_dyn(&mut *kvm)
        .await
        .expect("mergeable store");
    let (rm, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );
    // Added by DR-134 (DR-66 item 1): an offered checkpoint takes the adopted
    // policy of the test genesis.
    let adopted = adopted_policy(&rm, &genesis_block).await;

    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");

    block_store
        .put_block_message(&genesis_block)
        .expect("store genesis");
    dag_storage
        .insert(&genesis_block, InsertMode::Approved)
        .expect("dag genesis");

    let now_millis = || -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    };

    let mk_snapshot = |lfb: &BlockHash| -> CasperSnapshot {
        let mut snapshot = CasperSnapshot::new(
            dag_storage
                .get_representation()
                .expect("dag representation"),
            dag_storage
                .genesis_hash()
                .expect("genesis hash")
                .expect("genesis is held"),
        );
        snapshot.last_finalized_block = lfb.clone();
        let mut max_seq_nums: HashMap<prost::bytes::Bytes, u64> = HashMap::new();
        max_seq_nums.insert(validator.clone(), 0);
        snapshot.max_seq_nums = max_seq_nums;
        let mut shard_conf = CasperShardConf::new();
        shard_conf.shard_name = shard_name.clone();
        // Added by DR-134 (DR-66 item 1): an offered checkpoint adopts the
        // genesis policy again under this shard configuration.
        let offered = offered_shard_conf(&genesis_block);
        shard_conf.casper_version = offered.casper_version;
        shard_conf.min_phlo_price = offered.min_phlo_price;
        shard_conf.max_parent_depth = 0;
        shard_conf.deploy_lifespan = 50;
        let mut bonds_map = HashMap::new();
        bonds_map.insert(validator.clone(), 100.into());
        snapshot.on_chain_state = OnChainCasperState {
            shard_conf,
            bonds_map,
            active_validators: vec![validator.clone()],
        };
        snapshot.deploys_in_scope = std::sync::Arc::new(DashSet::new());
        snapshot
    };

    // Both blocks deploy bridge-v2.rho — a complex contract with vault operations,
    // registry inserts, and many shared channel interactions.
    // Use different genesis validator keys so both deployers have funded vaults.
    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");

    // Use DEFAULT_SEC / DEFAULT_SEC2 — these have funded vaults (9M balance) in genesis.
    // Validator keys have 0 balance and can't deploy.
    let key_a = construct_deploy::DEFAULT_SEC.clone();
    let key_b = construct_deploy::DEFAULT_SEC2.clone();

    // --- Block A: bridge deploy from genesis (funded deployer A) ---
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let deploy_a = construct_deploy::source_deploy_now_full(
    let deploy_a = offered_deploy::source_deploy_now_full(
        bridge_rho.clone(),
        None,
        None,
        Some(key_a),
        None,
        None,
    )
    .unwrap();

    let block_a_raw = block_implicits::get_random_block(
        Some(1),
        Some(1),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(deploy_a)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );

    let parents_a = vec![genesis_block.clone()];
    // Changed by DR-134 (DR-66 item 1): the offered candidate.
    // let deploys_a = proto_util::deploys(&block_a_raw)
    //     .into_iter()
    //     .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //     .collect();
    let deploys_a = vec![PendingDeployCandidate::Envelope(deploy_a.envelope)];
    let snapshot_a = mk_snapshot(&genesis_hash);
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_a = compute_deploys_checkpoint(
    //     &mut block_store,
    //     parents_a,
    //     deploys_a,
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &snapshot_a,
    //     &rm,
    //     BlockData::from_block(&block_a_raw),
    let checkpoint_a = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        parents_a,
        deploys_a,
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &snapshot_a,
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_a_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block A");

    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_a.deploys[0].is_failed,
    //     "Contract A deploy failed: {:?}",
    //     checkpoint_a.deploys[0].system_deploy_error
    // );
    // tracing::info!(
    //     "Block A: cost={}, events={}",
    //     checkpoint_a.deploys[0].cost.cost,
    //     checkpoint_a.deploys[0].deploy_log.len()
    // );
    assert!(
        !checkpoint_a.deploys[0].is_failed(),
        "Contract A deploy failed: {:?}",
        checkpoint_a.deploys[0].cost()
    );
    tracing::info!(
        "Block A: cost={}, events={}",
        checkpoint_a.deploys[0].cost().cost,
        checkpoint_a.deploys[0].deploy_log().len()
    );

    let mut block_a = block_a_raw;
    block_a.body.state.post_state_hash = checkpoint_a.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_a.body.deploys = checkpoint_a
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_a.body.deploys = checkpoint_a.deploys.clone();
    block_a.body.system_deploys = checkpoint_a.system_deploys;
    block_a.body.state.bonds = checkpoint_a.bonds;
    block_store.put_block_message(&block_a).expect("store A");
    dag_storage
        .insert(&block_a, InsertMode::Normal)
        .expect("dag A");

    // --- Block B: second bridge deploy from genesis (sibling branch, funded deployer B) ---
    // Changed by DR-134 (DR-66 item 1): an offered deploy. Its key differs from
    // the key of the sibling block A.
    // let deploy_b =
    //     construct_deploy::source_deploy_now_full(bridge_rho, None, None, Some(key_b), None, None)
    //         .unwrap();
    let deploy_b =
        offered_deploy::source_deploy_now_full(bridge_rho, None, None, Some(key_b), None, None)
            .unwrap();

    let block_b_raw = block_implicits::get_random_block(
        Some(1),
        Some(2),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(deploy_b)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );

    let parents_b = vec![genesis_block.clone()];
    // Changed by DR-134 (DR-66 item 1): the offered candidate.
    // let deploys_b = proto_util::deploys(&block_b_raw)
    //     .into_iter()
    //     .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //     .collect();
    let deploys_b = vec![PendingDeployCandidate::Envelope(deploy_b.envelope)];
    let snapshot_b = mk_snapshot(&genesis_hash);
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_b = compute_deploys_checkpoint(
    //     &mut block_store,
    //     parents_b,
    //     deploys_b,
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &snapshot_b,
    //     &rm,
    //     BlockData::from_block(&block_b_raw),
    let checkpoint_b = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        parents_b,
        deploys_b,
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &snapshot_b,
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_b_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block B");

    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_b.deploys[0].is_failed,
    //     "Contract B deploy failed: {:?}",
    //     checkpoint_b.deploys[0].system_deploy_error
    // );
    // tracing::info!(
    //     "Block B: cost={}, events={}",
    //     checkpoint_b.deploys[0].cost.cost,
    //     checkpoint_b.deploys[0].deploy_log.len()
    // );
    assert!(
        !checkpoint_b.deploys[0].is_failed(),
        "Contract B deploy failed: {:?}",
        checkpoint_b.deploys[0].cost()
    );
    tracing::info!(
        "Block B: cost={}, events={}",
        checkpoint_b.deploys[0].cost().cost,
        checkpoint_b.deploys[0].deploy_log().len()
    );

    let mut block_b = block_b_raw;
    block_b.body.state.post_state_hash = checkpoint_b.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_b.body.deploys = checkpoint_b
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_b.body.deploys = checkpoint_b.deploys.clone();
    block_b.body.system_deploys = checkpoint_b.system_deploys;
    block_b.body.state.bonds = checkpoint_b.bonds;
    block_store.put_block_message(&block_b).expect("store B");
    dag_storage
        .insert(&block_b, InsertMode::Normal)
        .expect("dag B");

    // Analyze conflict between the two deploys' event logs BEFORE merge
    {
        use casper::rust::merging::block_index::create_event_log_index;
        use rspace_plus_plus::rspace::merger::merging_logic::{conflict_reason, conflicts};

        let history_repo = rm.get_history_repo();
        let genesis_hash_b256 =
            rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes_prost(
                &genesis_state,
            );

        let eli_a = create_event_log_index(
            // Changed by DR-134 (DR-66 item 1).
            // &checkpoint_a.deploys[0].deploy_log,
            checkpoint_a.deploys[0].deploy_log(),
            history_repo.clone(),
            &genesis_hash_b256,
            std::collections::BTreeMap::new(),
        );
        let eli_b = create_event_log_index(
            // Changed by DR-134 (DR-66 item 1).
            // &checkpoint_b.deploys[0].deploy_log,
            checkpoint_b.deploys[0].deploy_log(),
            history_repo.clone(),
            &genesis_hash_b256,
            std::collections::BTreeMap::new(),
        );

        let reason = conflict_reason(&eli_a, &eli_b);
        let conflict_channels = conflicts(&eli_a, &eli_b);
        tracing::info!(
            "Conflict analysis: reason={:?}, conflicting_channels={}",
            reason,
            conflict_channels.0.len(),
        );
        for ch in &conflict_channels.0 {
            tracing::info!("  conflicting channel: {}", hex::encode(&ch.0[..8]));
        }

        // Find which produces are racing
        let shared_produces: std::collections::HashSet<_> = eli_a
            .produces_consumed
            .0
            .intersection(&eli_b.produces_consumed.0)
            .cloned()
            .collect();
        let mergeable_produces: std::collections::HashSet<_> = eli_a
            .produces_mergeable
            .0
            .intersection(&eli_b.produces_mergeable.0)
            .cloned()
            .collect();
        let racing_produces: Vec<_> = shared_produces
            .difference(&mergeable_produces)
            .filter(|p| !p.persistent)
            .collect();
        tracing::info!("Racing produces: {}", racing_produces.len());
        // Non-vacuity: the two inserts must GENUINELY race on shared internal-node
        // produce channels, else `rejected == 0` below would be a trivial merge of
        // disjoint branches.
        assert!(
            !racing_produces.is_empty(),
            "expected a genuine shared-channel race between the two registry inserts \
             (else the no-conflict assertion is vacuous); got 0 racing produces"
        );
        // Collect racing channel hashes for COMM tracing
        let racing_channels: std::collections::HashSet<_> = racing_produces
            .iter()
            .map(|p| p.channel_hash.clone())
            .collect();

        // Search deploy A's event log for COMMs involving racing channels
        // Changed by DR-134 (DR-66 item 1).
        // tracing::info!(
        //     "Searching deploy A events ({} total) for racing channels...",
        //     checkpoint_a.deploys[0].deploy_log.len()
        // );
        // for (idx, event) in checkpoint_a.deploys[0].deploy_log.iter().enumerate() {
        tracing::info!(
            "Searching deploy A events ({} total) for racing channels...",
            checkpoint_a.deploys[0].deploy_log().len()
        );
        for (idx, event) in checkpoint_a.deploys[0].deploy_log().iter().enumerate() {
            use models::rust::casper::protocol::casper_message::Event as CasperEvent;
            match event {
                CasperEvent::Comm(comm) => {
                    let consume_channels: Vec<String> = comm
                        .consume
                        .channels_hashes
                        .iter()
                        .map(|h| hex::encode(&h[..std::cmp::min(8, h.len())]))
                        .collect();
                    let produce_channels: Vec<String> = comm
                        .produces
                        .iter()
                        .map(|p| {
                            hex::encode(&p.channels_hash[..std::cmp::min(8, p.channels_hash.len())])
                        })
                        .collect();
                    // Check if any racing channel is in this COMM's produces
                    for p in &comm.produces {
                        let ch = rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes_prost(&p.channels_hash);
                        if racing_channels.contains(&ch) {
                            tracing::info!(
                                "  A event[{}] COMM: consume_channels={:?}, produce_channels={:?}, peeks={:?}, persistent_consume={}",
                                idx, consume_channels, produce_channels, comm.peeks, comm.consume.persistent,
                            );
                        }
                    }
                }
                CasperEvent::Produce(p) => {
                    let ch = rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes_prost(&p.channels_hash);
                    if racing_channels.contains(&ch) {
                        tracing::info!(
                            "  A event[{}] IOProduce: channel={}, persistent={}, output_len={}",
                            idx,
                            hex::encode(
                                &p.channels_hash[..std::cmp::min(8, p.channels_hash.len())]
                            ),
                            p.persistent,
                            p.output_value.len(),
                        );
                    }
                }
                CasperEvent::Consume(c) => {
                    for h in &c.channels_hashes {
                        let ch = rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes_prost(h);
                        if racing_channels.contains(&ch) {
                            tracing::info!(
                                "  A event[{}] IOConsume: channels={:?}, persistent={}",
                                idx,
                                c.channels_hashes
                                    .iter()
                                    .map(|h| hex::encode(&h[..std::cmp::min(8, h.len())]))
                                    .collect::<Vec<_>>(),
                                c.persistent,
                            );
                        }
                    }
                }
            }
        }

        for p in &racing_produces {
            // Decode the output_value to see what data is being raced for
            let output_str: Vec<String> = p
                .output_value
                .iter()
                .map(|v| {
                    format!(
                        "raw({} bytes, first8={})",
                        v.len(),
                        hex::encode(&v[..std::cmp::min(8, v.len())])
                    )
                })
                .collect();
            tracing::info!(
                "  racing produce: channel={}, hash={}, persistent={}, output={:?}",
                hex::encode(&p.channel_hash.0[..8]),
                hex::encode(&p.hash.0[..8]),
                p.persistent,
                output_str,
            );
        }
    }

    // --- Merge [A, B] ---
    let parents = vec![block_a.clone(), block_b.clone()];
    let snapshot_merge = mk_snapshot(&genesis_hash);
    let latest_messages: std::collections::BTreeMap<_, _> = snapshot_merge
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let merged = compute_parents_post_state(
        &block_store,
        parents,
        &snapshot_merge,
        &rm,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("merge parents");

    tracing::info!(
        "Merge result: rejected={}, merged_state={}",
        merged.rejected_user.len(),
        hex::encode(&merged.state[..8]),
    );

    if !merged.rejected_user.is_empty() {
        let rejected_sigs: Vec<String> = merged
            .rejected_user
            .iter()
            .map(|record| hex::encode(&record.sig[..std::cmp::min(8, record.sig.len())]))
            .collect();
        tracing::warn!(
            "CONFLICT DETECTED: {} deploys rejected: {:?}",
            merged.rejected_user.len(),
            rejected_sigs,
        );

        // Identify which deploy was rejected
        // Changed by DR-134 (DR-66 item 1): a rejection record of an offered
        // deploy carries its identity.
        // let a_sig = hex::encode(&checkpoint_a.deploys[0].deploy.sig[..8]);
        // let b_sig = hex::encode(&checkpoint_b.deploys[0].deploy.sig[..8]);
        let a_sig = hex::encode(&checkpoint_a.deploys[0].identity_bytes()[..8]);
        let b_sig = hex::encode(&checkpoint_b.deploys[0].identity_bytes()[..8]);
        let a_rejected = rejected_sigs.contains(&a_sig);
        let b_rejected = rejected_sigs.contains(&b_sig);
        tracing::warn!(
            "  Contract A ({}): {}",
            a_sig,
            if a_rejected { "REJECTED" } else { "kept" },
        );
        tracing::warn!(
            "  Contract B ({}): {}",
            b_sig,
            if b_rejected { "REJECTED" } else { "kept" },
        );
    }

    // They raw-race on the shared TreeHashMap internal-node produce channels
    // (asserted non-empty above) but write DISTINCT leaves, so the merge must
    // keep both inserts.
    assert!(
        merged.rejected_user.is_empty(),
        "concurrent insertArbitrary to DISTINCT registry leaves must merge with 0 \
         rejected; got {} rejected.",
        merged.rejected_user.len(),
    );

    // Verify both URIs accessible from merged state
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

    let data_a = rm
        .get_data(
            merged.state.clone(),
            // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of an
            // offered deploy is its identity.
            // &make_deploy_id_par(&checkpoint_a.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_a.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();
    let data_b = rm
        .get_data(
            merged.state.clone(),
            // Changed by DR-134 (DR-66 item 1).
            // &make_deploy_id_par(&checkpoint_b.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_b.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();
    tracing::info!("Contract A data in merged state: {} pars", data_a.len());
    tracing::info!("Contract B data in merged state: {} pars", data_b.len());

    assert!(
        !data_a.is_empty(),
        "Contract A data missing from merged state"
    );
    assert!(
        !data_b.is_empty(),
        "Contract B data missing from merged state"
    );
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
            assert!(
                !processed.is_failed(),
                "the contract deploy failed at cost {:?}",
                processed.cost()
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
            let (query_result, _) = runtime_manager
                .play_exploratory_deploy(query_term, &post_state, None, &adopted, Vec::new())
                .await
                .expect("query exploratory deploy");
            tracing::info!("Query with correct var name: {} pars", query_result.len());
            assert_eq!(
                query_result.len(),
                1,
                "Query should return 1 par (the value 42)"
            );

            // Verify play_exploratory_deploy propagates parse errors (not swallows them)
            let bad_term = format!(
                r#"new ret, lookup(`rho:registry:lookup`), ch in {{
                lookup!(`{}`, *ch) |
                for (contract <- ch) {{
                    contract!("get", *ret)
                }}
            }}"#,
                uri
            );
            let bad_result = runtime_manager
                .play_exploratory_deploy(bad_term, &post_state, None, &adopted, Vec::new())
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
            // Added by DR-134 (DR-66 item 1): offered compute and replay take
            // the adopted policy of the test genesis.
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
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

            // Play the deploy with CloseBlockDeploy system deploy
            // Changed by DR-134 (DR-66 item 1): the offered compute.
            // let (play_state, processed_deploys, processed_sys_deploys) = runtime_manager
            //     .compute_state(
            //         &gps,
            //         vec![deploy],
            let (play_state, processed_deploys, processed_sys_deploys, _bonds, _leaves) = runtime_manager
                .compute_state_with_bonds_envelopes(
                    &gps,
                    vec![PendingDeployCandidate::Envelope(deploy.envelope)],
                    vec![
                        casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                            CloseBlockDeploy {
                                initial_rand:
                                    system_deploy_util::generate_close_deploy_random_seed_from_pk(
                                        block_data.sender.clone(),
                                        block_data.seq_num,
                                    ),
                            },
                        ),
                    ],
                    block_data.clone(),
                    None,
                    // Added by DR-134 (DR-66 item 1): no play budget, as
                    // `compute_state` passes none, and the adopted policy.
                    None,
                    Some(&adopted),
                )
                .await
                .unwrap();

            // Changed by DR-134 (DR-66 item 1).
            // let play_cost = processed_deploys[0].cost.cost;
            // let play_failed = processed_deploys[0].is_failed;
            // let play_event_count = processed_deploys[0].deploy_log.len();
            let play_cost = processed_deploys[0].cost().cost;
            let play_failed = processed_deploys[0].is_failed();
            let play_event_count = processed_deploys[0].deploy_log().len();
            let sys_deploy_count = processed_sys_deploys.len();

            // Hash the event log for comparison
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut hasher = DefaultHasher::new();
            // Changed by DR-134 (DR-66 item 1).
            // for ev in &processed_deploys[0].deploy_log {
            for ev in processed_deploys[0].deploy_log() {
                format!("{:?}", ev).hash(&mut hasher);
            }
            let event_log_hash = hasher.finish();

            println!("Play: cost={}, failed={}, events={}, sys_deploys={}, event_hash={:016x}, state={:?}",
                play_cost, play_failed, play_event_count, sys_deploy_count, event_log_hash, &play_state[..8]);

            // Replay the same deploy — must produce identical state and cost
            // Changed by DR-134 (DR-66 item 1): the offered replay checks the
            // post-state that play computed.
            // let replay_state = runtime_manager
            //     .replay_compute_state(
            let replay_state = runtime_manager
                .replay_compute_state_envelopes_with_policy(
                    &gps,
                    processed_deploys,
                    processed_sys_deploys,
                    &block_data,
                    None,
                    false,
                    // Added by DR-134 (DR-66 item 1).
                    Some(&adopted),
                    Some(&play_state),
                )
                .await;

            match replay_state {
                Ok(state) => {
                    println!("Replay succeeded, state match: {}", state == play_state);
                    assert_eq!(state, play_state, "Play and replay produced different state hashes");
                }
                Err(CasperError::ReplayFailure(ReplayFailure::ReplayCostMismatch {
                    initial_cost,
                    replay_cost,
                })) => {
                    panic!(
                        "REPLAY DETERMINISM FAILURE: play cost={} but replay cost={}. \
                         This indicates non-deterministic evaluation order in parallel composition.",
                        initial_cost, replay_cost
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

/// Regression guard for the rejection-expansion behavior in `DagMerger::merge`.
///
/// DAG shape:
///
///        genesis (LCA)
///         /     \
///        BA      BB       bridge(key_A), bridge(key_B) — conflict on shared system channels
///        |       |
///        BC      BD       trivial writes by the same deployer as the ancestor
///
/// `compute_parents_post_state([BC, BD])` drives a merge whose scope is
/// `{BA, BB, BC, BD}`. One of BA/BB is rejected by conflict resolution.
/// Without rejection expansion, the descendant of the rejected block retains
/// pre-computed diffs against a pre-state that no longer materializes — the
/// merged post-state ends up with the descendant's writes present but the
/// ancestor's writes absent, which is internally inconsistent.
///
/// The expansion in DagMerger rejects the descendant's chains as well, so the
/// assertion below — "no ancestor-rejected-but-descendant-surviving" — holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stale_diff_application_corrupts_merged_state() {
    use std::collections::HashSet;

    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
    use casper::rust::genesis::genesis::Genesis;
    use casper::rust::util::proto_util;
    // Changed by DR-134 (DR-66 item 1): blocks A to D take the offered
    // checkpoint.
    // use casper::rust::util::rholang::interpreter_util::{
    //     compute_deploys_checkpoint, compute_parents_post_state,
    // };
    use casper::rust::util::rholang::interpreter_util::{
        compute_deploys_checkpoint_envelopes, compute_parents_post_state,
    };
    use dashmap::DashSet;
    use models::rust::block_hash::BlockHash;
    use models::rust::block_implicits;
    use rholang::rust::interpreter::external_services::ExternalServices;

    // Changed by DR-134 (DR-66 item 1): the shard configuration of an offered
    // snapshot.
    // use crate::util::rholang::resources::{
    //     block_dag_storage_from_dyn, mergeable_store_from_dyn,
    //     mk_test_rnode_store_manager_from_genesis,
    // };
    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, mergeable_store_from_dyn,
        mk_test_rnode_store_manager_from_genesis, offered_shard_conf,
    };

    crate::init_logger();
    let genesis_context = crate::util::rholang::resources::genesis_context()
        .await
        .unwrap();
    let genesis_block = genesis_context.genesis_block.clone();
    let genesis_hash = genesis_block.block_hash.clone();
    let genesis_state = proto_util::post_state_hash(&genesis_block);
    let genesis_bonds = genesis_block.body.state.bonds.clone();
    let validator: prost::bytes::Bytes = genesis_context.validator_pks()[0].bytes.clone();
    let shard_name = genesis_block.shard_id.clone();

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let rspace_store = kvm.r_space_stores().await.expect("rspace stores");
    let mergeable_store = mergeable_store_from_dyn(&mut *kvm)
        .await
        .expect("mergeable store");
    let (rm, _) = RuntimeManager::create_with_history(
        rspace_store,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );
    // Added by DR-134 (DR-66 item 1): an offered checkpoint takes the adopted
    // policy of the test genesis.
    let adopted = adopted_policy(&rm, &genesis_block).await;

    let mut block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");

    block_store
        .put_block_message(&genesis_block)
        .expect("store genesis");
    dag_storage
        .insert(&genesis_block, InsertMode::Approved)
        .expect("dag genesis");

    let now_millis = || -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    };

    let mk_snapshot = |lfb: &BlockHash| -> CasperSnapshot {
        let mut snapshot = CasperSnapshot::new(
            dag_storage
                .get_representation()
                .expect("dag representation"),
            dag_storage
                .genesis_hash()
                .expect("genesis hash")
                .expect("genesis is held"),
        );
        snapshot.last_finalized_block = lfb.clone();
        let mut max_seq_nums: HashMap<prost::bytes::Bytes, u64> = HashMap::new();
        max_seq_nums.insert(validator.clone(), 0);
        snapshot.max_seq_nums = max_seq_nums;
        let mut shard_conf = CasperShardConf::new();
        shard_conf.shard_name = shard_name.clone();
        // Added by DR-134 (DR-66 item 1): an offered checkpoint adopts the
        // genesis policy again under this shard configuration.
        let offered = offered_shard_conf(&genesis_block);
        shard_conf.casper_version = offered.casper_version;
        shard_conf.min_phlo_price = offered.min_phlo_price;
        shard_conf.max_parent_depth = 0;
        shard_conf.deploy_lifespan = 50;
        let mut bonds_map = HashMap::new();
        bonds_map.insert(validator.clone(), 100.into());
        snapshot.on_chain_state = OnChainCasperState {
            shard_conf,
            bonds_map,
            active_validators: vec![validator.clone()],
        };
        snapshot.deploys_in_scope = std::sync::Arc::new(DashSet::new());
        snapshot
    };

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

    let bridge_rho = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge.rho"),
    )
    .expect("Failed to read bridge.rho");

    let key_a = construct_deploy::DEFAULT_SEC.clone();
    let key_b = construct_deploy::DEFAULT_SEC2.clone();

    let trivial_rho = r#"
new deployId(`rho:system:deployId`) in {
  deployId!("descendant-tag")
}
"#
    .to_string();

    // ── Block A: bridge deployed by key_a, parent = genesis ──
    // Changed by DR-134 (DR-66 item 1): an offered deploy. Its key differs
    // from the key of the sibling block B.
    // let deploy_a = construct_deploy::source_deploy_now_full(
    let deploy_a = offered_deploy::source_deploy_now_full(
        bridge_rho.clone(),
        None,
        None,
        Some(key_a.clone()),
        None,
        None,
    )
    .unwrap();
    let block_a_raw = block_implicits::get_random_block(
        Some(1),
        Some(1),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(deploy_a)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_a = compute_deploys_checkpoint(
    //     &mut block_store,
    //     vec![genesis_block.clone()],
    //     proto_util::deploys(&block_a_raw)
    //         .into_iter()
    //         .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //         .collect(),
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &mk_snapshot(&genesis_hash),
    //     &rm,
    //     BlockData::from_block(&block_a_raw),
    let checkpoint_a = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        vec![genesis_block.clone()],
        vec![PendingDeployCandidate::Envelope(deploy_a.envelope)],
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &mk_snapshot(&genesis_hash),
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_a_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block A");
    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_a.deploys[0].is_failed,
    //     "Bridge A failed: {:?}",
    //     checkpoint_a.deploys[0].system_deploy_error
    // );
    assert!(
        !checkpoint_a.deploys[0].is_failed(),
        "Bridge A failed: {:?}",
        checkpoint_a.deploys[0].cost()
    );
    let mut block_a = block_a_raw;
    block_a.body.state.post_state_hash = checkpoint_a.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_a.body.deploys = checkpoint_a
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_a.body.deploys = checkpoint_a.deploys.clone();
    block_a.body.system_deploys = checkpoint_a.system_deploys;
    block_a.body.state.bonds = checkpoint_a.bonds;
    block_store.put_block_message(&block_a).expect("store A");
    dag_storage
        .insert(&block_a, InsertMode::Normal)
        .expect("dag A");

    // ── Block B: bridge deployed by key_b, parent = genesis (sibling of A) ──
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let deploy_b = construct_deploy::source_deploy_now_full(
    let deploy_b = offered_deploy::source_deploy_now_full(
        bridge_rho,
        None,
        None,
        Some(key_b.clone()),
        None,
        None,
    )
    .unwrap();
    let block_b_raw = block_implicits::get_random_block(
        Some(1),
        Some(2),
        Some(genesis_state.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(deploy_b)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_b = compute_deploys_checkpoint(
    //     &mut block_store,
    //     vec![genesis_block.clone()],
    //     proto_util::deploys(&block_b_raw)
    //         .into_iter()
    //         .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //         .collect(),
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &mk_snapshot(&genesis_hash),
    //     &rm,
    //     BlockData::from_block(&block_b_raw),
    let checkpoint_b = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        vec![genesis_block.clone()],
        vec![PendingDeployCandidate::Envelope(deploy_b.envelope)],
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &mk_snapshot(&genesis_hash),
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_b_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block B");
    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_b.deploys[0].is_failed,
    //     "Bridge B failed: {:?}",
    //     checkpoint_b.deploys[0].system_deploy_error
    // );
    assert!(
        !checkpoint_b.deploys[0].is_failed(),
        "Bridge B failed: {:?}",
        checkpoint_b.deploys[0].cost()
    );
    let mut block_b = block_b_raw;
    block_b.body.state.post_state_hash = checkpoint_b.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_b.body.deploys = checkpoint_b
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_b.body.deploys = checkpoint_b.deploys.clone();
    block_b.body.system_deploys = checkpoint_b.system_deploys;
    block_b.body.state.bonds = checkpoint_b.bonds;
    block_store.put_block_message(&block_b).expect("store B");
    dag_storage
        .insert(&block_b, InsertMode::Normal)
        .expect("dag B");

    // ── Block C: trivial deploy by key_a, parent = A ──
    // Changed by DR-134 (DR-66 item 1): an offered deploy. Block A, the parent,
    // has the same signer, and the sibling block D has another key.
    // let deploy_c = construct_deploy::source_deploy_now_full(
    let deploy_c = offered_deploy::source_deploy_now_full(
        trivial_rho.clone(),
        None,
        None,
        Some(key_a),
        None,
        None,
    )
    .unwrap();
    let block_c_raw = block_implicits::get_random_block(
        Some(2),
        Some(3),
        Some(checkpoint_a.post_state_hash.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![block_a.block_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(deploy_c)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_c = compute_deploys_checkpoint(
    //     &mut block_store,
    //     vec![block_a.clone()],
    //     proto_util::deploys(&block_c_raw)
    //         .into_iter()
    //         .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //         .collect(),
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &mk_snapshot(&genesis_hash),
    //     &rm,
    //     BlockData::from_block(&block_c_raw),
    let checkpoint_c = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        vec![block_a.clone()],
        vec![PendingDeployCandidate::Envelope(deploy_c.envelope)],
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &mk_snapshot(&genesis_hash),
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_c_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block C");
    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_c.deploys[0].is_failed,
    //     "Trivial C failed: {:?}",
    //     checkpoint_c.deploys[0].system_deploy_error
    // );
    assert!(
        !checkpoint_c.deploys[0].is_failed(),
        "Trivial C failed: {:?}",
        checkpoint_c.deploys[0].cost()
    );
    let mut block_c = block_c_raw;
    block_c.body.state.post_state_hash = checkpoint_c.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_c.body.deploys = checkpoint_c
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_c.body.deploys = checkpoint_c.deploys.clone();
    block_c.body.system_deploys = checkpoint_c.system_deploys;
    block_c.body.state.bonds = checkpoint_c.bonds;
    block_store.put_block_message(&block_c).expect("store C");
    dag_storage
        .insert(&block_c, InsertMode::Normal)
        .expect("dag C");

    // ── Block D: trivial deploy by key_b, parent = B ──
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let deploy_d =
    //     construct_deploy::source_deploy_now_full(trivial_rho, None, None, Some(key_b), None, None)
    //         .unwrap();
    let deploy_d =
        offered_deploy::source_deploy_now_full(trivial_rho, None, None, Some(key_b), None, None)
            .unwrap();
    let block_d_raw = block_implicits::get_random_block(
        Some(2),
        Some(4),
        Some(checkpoint_b.post_state_hash.clone()),
        Some(StateHash::default()),
        Some(validator.clone()),
        // Changed by DR-134 (DR-66 item 1): the block carries the genesis
        // version.
        // Some(1),
        Some(genesis_block.header.version),
        Some(now_millis()),
        Some(vec![block_b.block_hash.clone()]),
        Some(Vec::new()),
        // Changed by DR-134 (DR-66 item 1): the offered checkpoint below takes
        // the envelope, and the block takes its processed deploy.
        // Some(vec![ProcessedDeploy::empty(deploy_d)]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_bonds.clone()),
        Some(shard_name.clone()),
        None,
    );
    // Changed by DR-134 (DR-66 item 1): the offered checkpoint.
    // let checkpoint_d = compute_deploys_checkpoint(
    //     &mut block_store,
    //     vec![block_b.clone()],
    //     proto_util::deploys(&block_d_raw)
    //         .into_iter()
    //         .map(|d| d.as_legacy().expect("legacy fixture").deploy.clone())
    //         .collect(),
    //     Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
    //     &mk_snapshot(&genesis_hash),
    //     &rm,
    //     BlockData::from_block(&block_d_raw),
    let checkpoint_d = compute_deploys_checkpoint_envelopes(
        &mut block_store,
        vec![block_b.clone()],
        vec![PendingDeployCandidate::Envelope(deploy_d.envelope)],
        Vec::<casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum>::new(),
        &mk_snapshot(&genesis_hash),
        &rm,
        Some(&adopted),
        BlockData::from_block(&block_d_raw),
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("compute block D");
    // Changed by DR-134 (DR-66 item 1): an offered processed deploy has no
    // system deploy error. The message shows its charged cost.
    // assert!(
    //     !checkpoint_d.deploys[0].is_failed,
    //     "Trivial D failed: {:?}",
    //     checkpoint_d.deploys[0].system_deploy_error
    // );
    assert!(
        !checkpoint_d.deploys[0].is_failed(),
        "Trivial D failed: {:?}",
        checkpoint_d.deploys[0].cost()
    );
    let mut block_d = block_d_raw;
    block_d.body.state.post_state_hash = checkpoint_d.post_state_hash.clone();
    // Changed by DR-134 (DR-66 item 1): the envelope checkpoint holds
    // processed user deploys.
    // block_d.body.deploys = checkpoint_d
    //     .deploys
    //     .clone()
    //     .into_iter()
    //     .map(Into::into)
    //     .collect();
    block_d.body.deploys = checkpoint_d.deploys.clone();
    block_d.body.system_deploys = checkpoint_d.system_deploys;
    block_d.body.state.bonds = checkpoint_d.bonds;
    block_store.put_block_message(&block_d).expect("store D");
    dag_storage
        .insert(&block_d, InsertMode::Normal)
        .expect("dag D");

    // ── Merge [C, D] — simulates what a validator would compute when proposing
    //    a multi-parent block with parents [BC, BD]. LCA is genesis.
    let snapshot_cd = mk_snapshot(&genesis_hash);
    let latest_messages: std::collections::BTreeMap<_, _> = snapshot_cd
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let merged = compute_parents_post_state(
        &block_store,
        vec![block_c.clone(), block_d.clone()],
        &snapshot_cd,
        &rm,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("merge [C, D]");

    let rejected_set: HashSet<prost::bytes::Bytes> = merged
        .rejected_user
        .iter()
        .map(|record| record.sig.clone())
        .collect();
    // Changed by DR-134 (DR-66 item 1): a rejection record of an offered
    // deploy carries its identity.
    // let ba_rejected = rejected_set.contains(&checkpoint_a.deploys[0].deploy.sig);
    // let bb_rejected = rejected_set.contains(&checkpoint_b.deploys[0].deploy.sig);
    // let bc_rejected = rejected_set.contains(&checkpoint_c.deploys[0].deploy.sig);
    // let bd_rejected = rejected_set.contains(&checkpoint_d.deploys[0].deploy.sig);
    let ba_rejected = rejected_set.contains(checkpoint_a.deploys[0].identity_bytes());
    let bb_rejected = rejected_set.contains(checkpoint_b.deploys[0].identity_bytes());
    let bc_rejected = rejected_set.contains(checkpoint_c.deploys[0].identity_bytes());
    let bd_rejected = rejected_set.contains(checkpoint_d.deploys[0].identity_bytes());

    tracing::info!("──────── Rejection outcome ────────");
    tracing::info!(
        "BA (bridge, key_A)                 rejected: {}",
        ba_rejected
    );
    tracing::info!(
        "BB (bridge, key_B)                 rejected: {}",
        bb_rejected
    );
    tracing::info!(
        "BC (trivial, key_A, child of BA)   rejected: {}",
        bc_rejected
    );
    tracing::info!(
        "BD (trivial, key_B, child of BB)   rejected: {}",
        bd_rejected
    );
    tracing::info!("Total rejected: {} deploys", merged.rejected_user.len());

    // Changed by DR-134 (DR-66 item 1): `rho:system:deployId` of an offered
    // deploy is its identity.
    let ba_data = rm
        .get_data(
            merged.state.clone(),
            // &make_deploy_id_par(&checkpoint_a.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_a.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();
    let bb_data = rm
        .get_data(
            merged.state.clone(),
            // &make_deploy_id_par(&checkpoint_b.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_b.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();
    let bc_data = rm
        .get_data(
            merged.state.clone(),
            // &make_deploy_id_par(&checkpoint_c.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_c.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();
    let bd_data = rm
        .get_data(
            merged.state.clone(),
            // &make_deploy_id_par(&checkpoint_d.deploys[0].deploy.sig),
            &make_deploy_id_par(checkpoint_d.deploys[0].identity_bytes()),
        )
        .await
        .unwrap();

    tracing::info!("──────── State presence in merged post-state ────────");
    tracing::info!("BA bridge data  pars: {}", ba_data.len());
    tracing::info!("BB bridge data  pars: {}", bb_data.len());
    tracing::info!("BC trivial data pars: {}", bc_data.len());
    tracing::info!("BD trivial data pars: {}", bd_data.len());

    let bc_orphaned = ba_rejected && !bc_rejected && ba_data.is_empty() && !bc_data.is_empty();
    let bd_orphaned = bb_rejected && !bd_rejected && bb_data.is_empty() && !bd_data.is_empty();

    assert!(
        !bc_orphaned && !bd_orphaned,
        "STALE-DIFF BUG REPRODUCED: descendant of rejected block has state present \
         in merged post-state while its ancestor's state is absent. \
         bc_orphaned={} (ba_rejected={}, bc_rejected={}, ba_empty={}, bc_present={}); \
         bd_orphaned={} (bb_rejected={}, bd_rejected={}, bb_empty={}, bd_present={}).",
        bc_orphaned,
        ba_rejected,
        bc_rejected,
        ba_data.is_empty(),
        !bc_data.is_empty(),
        bd_orphaned,
        bb_rejected,
        bd_rejected,
        bb_data.is_empty(),
        !bd_data.is_empty(),
    );
}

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
/// deploy-lifespan, min-phlo-price) into the PoS contract and any node can
/// read them back from any post-state — the same shard-uniformity mechanism
/// as the protocol FTT, extended to the parameters the validity rules
/// (parent spread, expiry, repeat-deploy, phlo floor) fork on.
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
            adopted.epoch_length
        ),
        (21, 70, 3.into(), 9),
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

/// Probe: does the mergeable-entry recompute actually materialize the entry?
///
/// `ensure_scope_mergeable_present` treats a missing mergeable entry as
/// recoverable — a deterministic full replay reconstructs it. This exercises
/// that remedy on the one shape where the replay cache can answer first: a
/// block this node computed itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recompute_materializes_mergeable_entry_for_own_block() {
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header,
    };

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

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (rm, _) = mk_runtime_manager_with_history_at(&mut *kvm).await;
    // Added by DR-134 (DR-66 item 1): offered compute takes the adopted policy
    // of the test genesis.
    let adopted = adopted_policy(&rm, &genesis_context.genesis_block).await;

    let sender = genesis_context.validator_pks()[0].clone();
    let seq_num: i32 = 7;
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let deploy = construct_deploy::source_deploy_now_full(
    let deploy = offered_deploy::source_deploy_now_full(
        r#"@"probe"!(1)"#.to_string(),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();

    // Propose-side compute: persists the mergeable entry AND populates the
    // replay cache under (pre_state, sender, seq, payload).
    // Changed by DR-134 (DR-66 item 1): the offered compute. It persists the
    // mergeable entry. The offered path has no replay cache.
    // let (post_state, processed_deploys, processed_system_deploys) = rm
    //     .compute_state(
    //         &genesis_post_state,
    //         vec![deploy],
    let (post_state, processed_deploys, processed_system_deploys, _bonds, _leaves) = rm
        .compute_state_with_bonds_envelopes(
            &genesis_post_state,
            vec![PendingDeployCandidate::Envelope(deploy.envelope)],
            Vec::new(),
            BlockData {
                time_stamp: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64,
                block_number: 1,
                sender: sender.clone(),
                seq_num,
            },
            None,
            // Added by DR-134 (DR-66 item 1): no play budget, as
            // `compute_state` passes none, and the adopted policy.
            None,
            Some(&adopted),
        )
        .await
        .unwrap();

    let block = BlockMessage {
        block_hash: prost::bytes::Bytes::from(vec![9u8; 32]),
        header: Header {
            // Non-empty so the block is not treated as genesis, matching the
            // `is_genesis = false` the compute path hashed into the cache key.
            parents_hash_list: vec![prost::bytes::Bytes::from(vec![1u8; 32])],
            timestamp: 1,
            // Changed by DR-134 (DR-66 item 1): the block carries the genesis
            // version.
            // version: 1,
            version: genesis_context.genesis_block.header.version,
            extra_bytes: prost::bytes::Bytes::new(),
            chain_id: prost::bytes::Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: genesis_post_state.clone(),
                post_state_hash: post_state.clone(),
                bonds: vec![],
                block_number: 1,
            },
            // Changed by DR-134 (DR-66 item 1): the offered compute returns
            // processed user deploys.
            // deploys: processed_deploys.into_iter().map(Into::into).collect(),
            deploys: processed_deploys,
            rejected_deploys: vec![],
            system_deploys: processed_system_deploys,
            extra_bytes: prost::bytes::Bytes::new(),
            applied_from_scope: vec![],
            merge_base: prost::bytes::Bytes::new(),
        },
        justifications: vec![],
        sender: sender.bytes.clone(),
        seq_num,
        sig: prost::bytes::Bytes::new(),
        sig_algorithm: "secp256k1".to_string(),
        shard_id: "root".to_string(),
        extra_bytes: prost::bytes::Bytes::new(),
    };

    // Step 1: the compute path's write is visible under the key the block declares.
    assert!(
        rm.has_mergeable_entry(&block).unwrap(),
        "compute_state must persist the mergeable entry under the block's own key"
    );

    // Step 2: erase it, standing in for whatever removed it in production.
    let deleted = rm
        .delete_mergeable_channels(&post_state, sender.bytes.clone(), seq_num)
        .unwrap();
    assert!(deleted, "entry must exist before deletion");
    assert!(!rm.has_mergeable_entry(&block).unwrap());

    // Step 3: the documented remedy must actually restore it.
    // Changed by DR-134 (DR-66): the recompute of an offered block takes the
    // adopted policy.
    // rm.ensure_mergeable_entry(&block, HashMap::new())
    rm.ensure_mergeable_entry(&block, HashMap::new(), Some(&adopted))
        .await
        .expect("recompute must materialize the mergeable entry");
    assert!(
        rm.has_mergeable_entry(&block).unwrap(),
        "after recompute the entry must be present under the block's declared key"
    );
}

/// The CI failure, end to end, from the production components.
///
/// `mergeable_channels_gc` measures its retention window below the node's LIVE
/// floor. A merge, however, reads mergeable data for the blocks above the floor
/// carried by the block being VALIDATED, which lags whenever its proposer
/// lagged. The two are independent, so GC collects data a lagging merge still
/// needs — and the recompute meant to rebuild it returns without persisting
/// anything whenever the replay cache answers first, which is exactly the case
/// for a block this node proposed itself.
///
/// Both halves run as production code here: the real `collect_garbage` makes
/// the deletion decision and performs it, and the real `ensure_mergeable_entry`
/// attempts the repair. The failure this reproduces is classified as
/// `BlockException` -> `InvalidTransaction`, which `is_slashable`, so it records
/// evidence against the proposer of the block being validated.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gc_collects_mergeable_data_that_the_recompute_cannot_rebuild() {
    use std::sync::Arc;

    use block_storage::rust::dag::block_dag_key_value_storage::{
        BlockDagKeyValueStorage, InsertMode,
    };
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::casper::CasperShardConf;
    use casper::rust::util::mergeable_channels_gc;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, F1r3flyState, Header,
    };
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    use crate::util::rholang::resources::{
        mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    };

    /// Synthetic chain hash. The real block replaces the entry at LAGGING_HEIGHT.
    fn chain_hash(n: u8) -> prost::bytes::Bytes { prost::bytes::Bytes::from(vec![n; 32]) }

    // The node's live floor sits at the tip of a finalized chain; the block the
    // lagging merge still needs sits far below it.
    const TIP: u8 = 20;
    const LAGGING_HEIGHT: u8 = 5;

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

    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (rm, _) = mk_runtime_manager_with_history_at(&mut *kvm).await;
    let rm = Arc::new(rm);
    let block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");

    let sender = genesis_context.validator_pks()[0].clone();
    let seq_num: i32 = 7;
    // Added by DR-134 (DR-66 item 1): offered compute takes the adopted policy
    // of the test genesis.
    let adopted = adopted_policy(&rm, &genesis_context.genesis_block).await;
    // Changed by DR-134 (DR-66 item 1): an offered deploy.
    // let deploy = construct_deploy::source_deploy_now_full(
    let deploy = offered_deploy::source_deploy_now_full(
        r#"@"gc-horizon"!(1)"#.to_string(),
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();

    // The propose-side path: persists the mergeable entry AND warms the replay
    // cache under (pre_state, sender, seq, payload) — the shape that makes the
    // later recompute a no-op.
    // Changed by DR-134 (DR-66 item 1): the offered compute. It persists the
    // mergeable entry. The offered path has no replay cache.
    // let (post_state, processed_deploys, processed_system_deploys) = rm
    //     .compute_state(
    //         &genesis_post_state,
    //         vec![deploy],
    let (post_state, processed_deploys, processed_system_deploys, _bonds, _leaves) = rm
        .compute_state_with_bonds_envelopes(
            &genesis_post_state,
            vec![PendingDeployCandidate::Envelope(deploy.envelope)],
            Vec::new(),
            BlockData {
                time_stamp: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64,
                block_number: LAGGING_HEIGHT as i64,
                sender: sender.clone(),
                seq_num,
            },
            None,
            // Added by DR-134 (DR-66 item 1): no play budget, as
            // `compute_state` passes none, and the adopted policy.
            None,
            Some(&adopted),
        )
        .await
        .unwrap();

    let lagging_block = BlockMessage {
        block_hash: chain_hash(LAGGING_HEIGHT),
        header: Header {
            parents_hash_list: vec![chain_hash(LAGGING_HEIGHT - 1)],
            timestamp: 1,
            // Changed by DR-134 (DR-66 item 1): the block carries the genesis
            // version.
            // version: 1,
            version: genesis_context.genesis_block.header.version,
            extra_bytes: prost::bytes::Bytes::new(),
            chain_id: prost::bytes::Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: genesis_post_state.clone(),
                post_state_hash: post_state.clone(),
                bonds: vec![],
                block_number: LAGGING_HEIGHT as i64,
            },
            // Changed by DR-134 (DR-66 item 1): the offered compute returns
            // processed user deploys.
            // deploys: processed_deploys.into_iter().map(Into::into).collect(),
            deploys: processed_deploys,
            rejected_deploys: vec![],
            system_deploys: processed_system_deploys,
            extra_bytes: prost::bytes::Bytes::new(),
            applied_from_scope: vec![],
            merge_base: prost::bytes::Bytes::new(),
        },
        justifications: vec![],
        sender: sender.bytes.clone(),
        seq_num,
        sig: prost::bytes::Bytes::new(),
        sig_algorithm: "secp256k1".to_string(),
        shard_id: "root".to_string(),
        extra_bytes: prost::bytes::Bytes::new(),
    };
    block_store
        .put(lagging_block.block_hash.clone(), &lagging_block)
        .expect("store the lagging block");

    assert!(
        rm.has_mergeable_entry(&lagging_block).unwrap(),
        "precondition: the propose path persisted the entry under the block's key"
    );

    // A linear finalized chain 0..=TIP by one validator. The block at
    // LAGGING_HEIGHT is the real one above; the rest are synthetic and absent
    // from the block store, so GC skips them.
    let mut dag_manager = InMemoryStoreManager::new();
    let dag_storage = BlockDagKeyValueStorage::new_with_hot_window(&mut dag_manager, 2)
        .await
        .expect("DAG storage");
    for n in 0..=TIP {
        let mut block = lagging_block.clone();
        block.block_hash = chain_hash(n);
        block.body.state.block_number = n as i64;
        block.seq_num = n as i32 + seq_num - LAGGING_HEIGHT as i32;
        block.header.parents_hash_list = if n == 0 {
            vec![]
        } else {
            vec![chain_hash(n - 1)]
        };
        if n != LAGGING_HEIGHT {
            block.body.deploys.clear();
            block.body.system_deploys.clear();
        }
        drop(
            dag_storage
                .insert(
                    &block,
                    if n == 0 {
                        InsertMode::Approved
                    } else {
                        InsertMode::Normal
                    },
                )
                .expect("publish chain block"),
        );
    }
    dag_storage
        .record_directly_finalized(chain_hash(TIP), 1.0, |_| async { Ok(()) })
        .await
        .expect("finalize synthetic chain");
    let dag = dag_storage.get_representation().expect("DAG view");
    assert!(dag.resident_counts().blocks < usize::from(TIP));
    assert!(dag
        .contains(&chain_hash(LAGGING_HEIGHT))
        .expect("cold membership"));

    let mut conf = CasperShardConf::new();
    conf.max_parent_depth = 3;
    conf.mergeable_channels_gc_depth_buffer = 1;
    let mut gc_sweep = mergeable_channels_gc::GcSweep::new();
    let effective_anchor = std::sync::atomic::AtomicI64::new(0);
    assert_eq!(
        mergeable_channels_gc::collect_garbage(
            &mut gc_sweep,
            &dag_storage,
            &block_store,
            &rm,
            &conf,
            &effective_anchor,
        )
        .await
        .unwrap(),
        mergeable_channels_gc::GcProgress::Complete {
            deleted: 0,
            blocks_deleted: 0,
        }
    );
    assert!(rm.has_mergeable_entry(&lagging_block).unwrap());
    assert!(dag.get_cached_floor(&chain_hash(TIP)).unwrap().is_none());
    assert!(dag_storage
        .gc_store()
        .discovery_state()
        .unwrap()
        .claimed_ceiling
        .is_none());

    // The node's live floor is the chain tip. Seeding the persisted floor cache
    // is how a node that already derived this floor answers — GC reads it
    // through the same door.
    dag.put_cached_floor(chain_hash(TIP), chain_hash(TIP))
        .expect("seed the live floor");

    // The active-validator filter in `collect_garbage` reads the floor block's
    // post-state hash to resolve the PoS bonded committee, so the tip block
    // must be in the block store. The synthetic chain re-uses the lagging
    // block's post-state at every height, which is the real genesis state
    // (no state advance in this test), so the genesis bonds are the active
    // committee and the chain validator (`sender`) stays in the filter set.
    let mut tip_block = lagging_block.clone();
    tip_block.block_hash = chain_hash(TIP);
    tip_block.body.state.block_number = TIP as i64;
    tip_block.seq_num = TIP as i32 + seq_num - LAGGING_HEIGHT as i32;
    tip_block.header.parents_hash_list = vec![chain_hash(TIP - 1)];
    tip_block.body.deploys.clear();
    tip_block.body.system_deploys.clear();
    block_store
        .put(tip_block.block_hash.clone(), &tip_block)
        .expect("store the synthetic tip block so GC can resolve its post-state");

    // Production GC: the block sits 15 below the live floor, past the 4-block
    // allowance, so its data is released.
    drop(dag);
    let mut deleted = 0;
    let mut completed = false;
    for _ in 0..100 {
        match mergeable_channels_gc::collect_garbage(
            &mut gc_sweep,
            &dag_storage,
            &block_store,
            &rm,
            &conf,
            &effective_anchor,
        )
        .await
        .expect("collect_garbage")
        {
            mergeable_channels_gc::GcProgress::Yielded { deleted: count, .. } => deleted += count,
            mergeable_channels_gc::GcProgress::Complete { deleted: count, .. } => {
                deleted += count;
                completed = true;
                break;
            }
        }
    }
    assert!(completed, "resumable GC must complete this bounded chain");
    assert_eq!(
        deleted,
        1,
        "GC must collect the lagging block's mergeable data (it is {} below the \
         live floor, past the {}-block allowance)",
        TIP - LAGGING_HEIGHT,
        conf.max_parent_depth + conf.mergeable_channels_gc_depth_buffer,
    );
    assert!(
        !rm.has_mergeable_entry(&lagging_block).unwrap(),
        "GC deleted the entry a merge anchored on the block's own floor still needs"
    );

    // Production repair. A merge that reaches this block calls exactly this,
    // and it must materialize the entry.
    // Changed by DR-134 (DR-66): the recompute of an offered block takes the
    // adopted policy.
    // rm.ensure_mergeable_entry(&lagging_block, HashMap::new())
    rm.ensure_mergeable_entry(&lagging_block, HashMap::new(), Some(&adopted))
        .await
        .expect(
            "the recompute must rebuild what GC collected; failing here is the CI \
             error, which becomes a slashable InvalidTransaction",
        );
    assert!(
        rm.has_mergeable_entry(&lagging_block).unwrap(),
        "after the recompute the entry must be present under the block's declared key"
    );
}

// Added by DR-134 (DR-65, gap G2): the batch tests of the runtime manager. The
// module is declared here and not in `util/rholang/mod.rs`, so the step changes
// no test module list that the branch shares with dev.
#[path = "offered_batch_runtime_test.rs"]
mod offered_batch_runtime_test;
