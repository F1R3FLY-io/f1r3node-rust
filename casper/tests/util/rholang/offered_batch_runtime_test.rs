// Added by DR-134 (DR-65, gap G2): batches of offered members at the runtime
// manager. A batch plays and replays as one block, replay requires the
// canonical order, a member must execute from the settled root of the member
// before it, the decision pass checks every member before the first runtime
// entry, and dev's play budget stops a batch between members.
//
// Added by DR-136 (T0a, ncs-node-02): the H7 harness at the end of this file,
// and the imports that it uses.

use std::path::{Path, PathBuf};
use std::time::Duration;

use casper::rust::genesis::contracts::fs_genesis::{
    fs_genesis_uri, BundleConsensusMode, BundleEntry, BundleEntryKind, BUNDLE_ROOT_PREFIX,
};
use casper::rust::genesis::contracts::standard_deploys::FS_GENERATOR_PUB_KEY;
use casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
use casper::rust::util::rholang::costacc::offered_acceptance::{
    OfferedCheckRole, OfferedUsageKind,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{Expr, GDeployId, GUnforgeable, Par};
use models::rust::casper::protocol::casper_message::ProcessedSystemDeploy;
use rholang::rust::interpreter::io::path::identity::Root;

use super::*;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::{
    mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
};

fn batch_block_data(genesis_context: &GenesisContext, time_stamp: i64) -> BlockData {
    BlockData {
        time_stamp,
        block_number: 0,
        sender: genesis_context.validator_pks()[0].clone(),
        seq_num: 0,
    }
}

/// An owner-direct offer of `term` at `time_stamp`, signed by `secret`.
fn member(
    term: &str,
    time_stamp: i64,
    secret: Option<crypto::rust::private_key::PrivateKey>,
) -> OfferedDeploy {
    offered_deploy::source_deploy(term.to_string(), time_stamp, None, None, secret, None, None)
        .expect("an offered batch member builds")
}

/// Plays `members` as one batch from `start`, with no system deploy.
async fn play_batch(
    runtime_manager: &RuntimeManager,
    adopted: &AdoptedResourcePolicy,
    start: &StateHash,
    members: &[OfferedDeploy],
    block_data: BlockData,
    budget: Option<Duration>,
) -> Result<
    (
        StateHash,
        Vec<ProcessedUserDeploy>,
        Vec<ProcessedSystemDeploy>,
    ),
    CasperError,
> {
    let (state, users, systems, _bonds, leaves) = runtime_manager
        .compute_state_with_bonds_envelopes(
            start,
            members
                .iter()
                .map(|member| PendingDeployCandidate::Envelope(member.envelope.clone()))
                .collect(),
            Vec::new(),
            block_data,
            None,
            budget,
            Some(adopted),
        )
        .await?;
    let expected = users
        .iter()
        .map(casper::rust::util::proto_util::hash_processed_user_deploy_leaf)
        .chain(
            systems
                .iter()
                .map(casper::rust::util::proto_util::hash_processed_system_deploy_leaf),
        )
        .collect::<Vec<_>>();
    assert_eq!(leaves, expected);
    Ok((state, users, systems))
}

/// Replays `users` as the batch of one block from `start`.
async fn replay_batch(
    runtime_manager: &RuntimeManager,
    adopted: &AdoptedResourcePolicy,
    start: &StateHash,
    users: Vec<ProcessedUserDeploy>,
    systems: Vec<ProcessedSystemDeploy>,
    block_data: &BlockData,
    expected: &StateHash,
) -> Result<StateHash, CasperError> {
    runtime_manager
        .replay_compute_state_envelopes_with_policy(
            start,
            users,
            systems,
            block_data,
            Some(HashMap::new()),
            false,
            Some(adopted),
            Some(expected),
        )
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_same_signer_pair_plays_and_replays_as_one_batch() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let start = genesis_block.body.state.post_state_hash.clone();
            let members = [
                member("@\"batch-a\"!(1)", 1, None),
                member("@\"batch-b\"!(2)", 2, None),
            ];
            let block_data = batch_block_data(&genesis_context, 2);
            let (state, users, systems) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &members,
                block_data.clone(),
                None,
            )
            .await
            .expect("the batch plays");
            assert_eq!(users.len(), 2, "both members ship");
            assert!(users.iter().all(|user| !user.is_failed()));
            use prost::Message;
            let mut stripped = users[0].to_proto();
            assert!(stripped.native_cost_evidence.take().is_some());
            assert_ne!(
                casper::rust::util::proto_util::hash_processed_user_deploy_leaf(&users[0]),
                crypto::rust::hash::merkle::hash_leaf_tagged(0x10, &stripped.encode_to_vec()),
            );
            let mut block = genesis_block.clone();
            block.body.deploys = users.clone();
            block.body.system_deploys = systems.clone();
            let leaves = users
                .iter()
                .map(casper::rust::util::proto_util::hash_processed_user_deploy_leaf)
                .chain(
                    systems
                        .iter()
                        .map(casper::rust::util::proto_util::hash_processed_system_deploy_leaf),
                )
                .collect::<Vec<_>>();
            assert_eq!(
                casper::rust::util::proto_util::hash_block(&block),
                casper::rust::util::proto_util::hash_block_with_leaves(&block, &leaves),
            );
            // Dev's replay cache answers a replay of the same block on the node
            // that played it. Without the mergeable entry the cache falls back to
            // the full replay, as for a validator.
            runtime_manager
                .delete_mergeable_channels(
                    &state,
                    block_data.sender.bytes.clone(),
                    block_data.seq_num,
                )
                .expect("the mergeable entry of the play is deleted");
            let replayed = replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                users,
                systems,
                &block_data,
                &state,
            )
            .await
            .expect("validators replay the batch");
            assert_eq!(replayed, state);
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn different_signers_play_and_replay_as_one_batch() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let start = genesis_block.body.state.post_state_hash.clone();
            let members = [
                member("@\"batch-a\"!(1)", 1, None),
                member(
                    "@\"batch-b\"!(2)",
                    2,
                    Some(construct_deploy::DEFAULT_SEC2.clone()),
                ),
            ];
            let block_data = batch_block_data(&genesis_context, 2);
            let (state, users, systems) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &members,
                block_data.clone(),
                None,
            )
            .await
            .expect("the batch plays");
            assert_eq!(users.len(), 2);
            // Dev's replay cache answers a replay of the same block on the node
            // that played it. Without the mergeable entry the cache falls back to
            // the full replay, as for a validator.
            runtime_manager
                .delete_mergeable_channels(
                    &state,
                    block_data.sender.bytes.clone(),
                    block_data.seq_num,
                )
                .expect("the mergeable entry of the play is deleted");
            let replayed = replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                users,
                systems,
                &block_data,
                &state,
            )
            .await
            .expect("validators replay the batch");
            assert_eq!(replayed, state);
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_rejects_a_batch_out_of_canonical_order_or_with_a_repeated_member() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let start = genesis_block.body.state.post_state_hash.clone();
            let members = [
                member("@\"batch-a\"!(1)", 1, None),
                member("@\"batch-b\"!(2)", 2, None),
            ];
            let block_data = batch_block_data(&genesis_context, 2);
            let (state, users, systems) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &members,
                block_data.clone(),
                None,
            )
            .await
            .expect("the batch plays");
            let swapped: Vec<ProcessedUserDeploy> = users.iter().rev().cloned().collect();
            let error = replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                swapped,
                systems.clone(),
                &block_data,
                &state,
            )
            .await
            .expect_err("a swapped batch is rejected");
            assert!(error.to_string().contains("canonical order"), "{error}");
            let repeated = vec![users[0].clone(), users[0].clone()];
            let error = replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                repeated,
                systems,
                &block_data,
                &state,
            )
            .await
            .expect_err("a repeated member is rejected");
            assert!(error.to_string().contains("canonical order"), "{error}");
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

/// A member that play executed from R0 cannot follow another member in a
/// batch, because a later member executes from the settled root of the member
/// before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_rejects_a_member_that_executed_from_another_root() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let start = genesis_block.body.state.post_state_hash.clone();
            let first = member("@\"batch-a\"!(1)", 1, None);
            let second = member("@\"batch-b\"!(2)", 2, None);
            let block_data = batch_block_data(&genesis_context, 2);
            let (_, mut alone_first, _) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                std::slice::from_ref(&first),
                block_data.clone(),
                None,
            )
            .await
            .expect("the first member plays alone");
            let (_, alone_second, _) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                std::slice::from_ref(&second),
                block_data.clone(),
                None,
            )
            .await
            .expect("the second member plays alone");
            let (state, _, systems) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &[first, second],
                block_data.clone(),
                None,
            )
            .await
            .expect("the batch plays");
            alone_first.extend(alone_second);
            replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                alone_first,
                systems,
                &block_data,
                &state,
            )
            .await
            .expect_err("the second member executed from R0, not from the root of the first");
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

/// GateBeforeExecute: the decision pass records the check of every member
/// before the first member enters its runtime.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_checks_of_a_batch_precede_every_runtime_entry() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let start = genesis_block.body.state.post_state_hash.clone();
            let members = [
                member("@\"batch-a\"!(1)", 1, None),
                member("@\"batch-b\"!(2)", 2, None),
                member(
                    "@\"batch-c\"!(3)",
                    3,
                    Some(construct_deploy::DEFAULT_SEC2.clone()),
                ),
            ];
            let block_data = batch_block_data(&genesis_context, 3);
            play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &members,
                block_data,
                None,
            )
            .await
            .expect("the batch plays");
            let usages = runtime_manager.offered_budget_usages();
            let last_check = usages
                .iter()
                .rposition(|usage| {
                    matches!(
                        usage.kind,
                        OfferedUsageKind::Check(OfferedCheckRole::Play, _)
                    )
                })
                .expect("play records its checks");
            let first_entry = usages
                .iter()
                .position(|usage| matches!(usage.kind, OfferedUsageKind::PlayRuntimeEntry))
                .expect("play records its runtime entries");
            assert!(
                last_check < first_entry,
                "every check precedes every runtime entry: {usages:?}"
            );
            assert_eq!(
                usages
                    .iter()
                    .filter(|usage| matches!(
                        usage.kind,
                        OfferedUsageKind::Check(OfferedCheckRole::Play, _)
                    ))
                    .count(),
                3,
                "play checks each member once"
            );
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

/// O-10: a zero budget stops a batch of one signer after its first member.
/// The members share a purse, so the first member runs again from R0 alone.
/// The result equals the play of that member alone in its post-state, cost,
/// failure flag and identity, and validators accept the shipped prefix.
///
/// Racing evaluation (DR-132) can order the events of two plays of one deploy
/// differently, so the deploy logs and the native evidence of two plays need
/// not be equal byte for byte. The first draft compared the whole processed
/// deploys and failed for that reason only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_truncated_same_signer_batch_equals_its_first_member_alone() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let start = genesis_block.body.state.post_state_hash.clone();
            let first = member("@\"budget-a\"!(1)", 1, None);
            let second = member("@\"budget-b\"!(2)", 2, None);
            let block_data = batch_block_data(&genesis_context, 2);
            let (truncated_state, truncated, truncated_systems) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &[first.clone(), second],
                block_data.clone(),
                Some(Duration::ZERO),
            )
            .await
            .expect("the truncated batch plays");
            assert_eq!(truncated.len(), 1, "a zero budget ships exactly one member");
            runtime_manager
                .delete_mergeable_channels(
                    &truncated_state,
                    block_data.sender.bytes.clone(),
                    block_data.seq_num,
                )
                .expect("the mergeable entry of the truncated play is deleted");
            let replayed = replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                truncated.clone(),
                truncated_systems,
                &block_data,
                &truncated_state,
            )
            .await
            .expect("validators accept the shipped prefix");
            assert_eq!(replayed, truncated_state);
            let (alone_state, alone, _) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                std::slice::from_ref(&first),
                block_data,
                None,
            )
            .await
            .expect("the first member plays alone");
            assert_eq!(truncated_state, alone_state);
            // assert_eq!(truncated, alone, "the shipped member equals its play alone");
            assert_eq!(truncated[0].identity_bytes(), alone[0].identity_bytes());
            assert_eq!(
                truncated[0].cost(),
                alone[0].cost(),
                "the shipped member costs what it costs alone"
            );
            assert_eq!(truncated[0].is_failed(), alone[0].is_failed());
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

/// Added by G3 (DR-135, S8): T23, truncation condition (c). W stores a datum,
/// and a batch of two members follows: X reads W's datum, and W signs V. W's
/// purse is in X's owner table, and X's later holds count V's hold on W's
/// purse. A zero budget stops the batch after X. X and V share no funding
/// group, and no guard rolled back, so only condition (c) makes the shipped
/// prefix run again from R0 without V. Validators then compute X's owner
/// budget without V's hold, as the shipped run did, and accept the prefix.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dropped_member_holding_a_shipped_owner_purse_reruns_the_prefix() {
    with_runtime_manager(
        |runtime_manager, genesis_context, genesis_block| async move {
            let adopted = adopted_policy(&runtime_manager, &genesis_block).await;
            let genesis = genesis_block.body.state.post_state_hash.clone();
            let writer = Some(construct_deploy::DEFAULT_SEC2.clone());
            let (start, stored, _) = play_batch(
                &runtime_manager,
                &adopted,
                &genesis,
                &[member("@\"t23-data\"!(1)", 1, writer.clone())],
                batch_block_data(&genesis_context, 1),
                None,
            )
            .await
            .expect("W stores its datum");
            assert!(!stored[0].is_failed());
            let reader = member("for (_ <- @\"t23-data\") { Nil }", 2, None);
            let dropped = member("@\"t23-dropped\"!(1)", 3, writer);
            let block_data = batch_block_data(&genesis_context, 3);
            let (state, shipped, systems) = play_batch(
                &runtime_manager,
                &adopted,
                &start,
                &[reader.clone(), dropped],
                block_data.clone(),
                Some(Duration::ZERO),
            )
            .await
            .expect("the truncated batch plays");
            assert_eq!(shipped.len(), 1, "a zero budget ships X alone");
            assert_eq!(
                shipped[0].identity_bytes(),
                reader.envelope.identity().as_bytes()
            );
            assert!(!shipped[0].is_failed(), "X reads W's datum");
            runtime_manager
                .delete_mergeable_channels(
                    &state,
                    block_data.sender.bytes.clone(),
                    block_data.seq_num,
                )
                .expect("the mergeable entry of the truncated play is deleted");
            let replayed = replay_batch(
                &runtime_manager,
                &adopted,
                &start,
                shipped,
                systems,
                &block_data,
                &state,
            )
            .await
            .expect("validators accept the shipped prefix");
            assert_eq!(replayed, state);
        },
    )
    .await
    .expect("the runtime manager of the test genesis starts")
}

// Added by DR-136 (T0a, ncs-node-02): the H7 harness. The genesis has one
// bundle entry, the consensus `r+` directory "h7". The genesis term holds only
// the logical root `/@bundle/h7`; the on-disk directory of the entry comes from
// the root registry of the runtime manager. So one cached genesis serves every
// H7 test, and each test registers a fresh directory under
// `CARGO_TARGET_TMPDIR` as that root. User deploys cannot bind
// `rho:io:fs:native:*` (`filter_fs_native_urns`), so the deploys reach the
// directory through the Fs agent of the genesis, as a client does.

/// The logical name of the H7 bundle entry.
const H7_BUNDLE: &str = "h7";

/// The 16 bytes of `seed.bin` in an H7 directory.
const H7_SEED: &[u8; 16] = b"h7-seed-16-bytes";

/// The H7 genesis, built once for each test process.
static H7_GENESIS: tokio::sync::OnceCell<GenesisContext> = tokio::sync::OnceCell::const_new();

/// Builds the H7 genesis. The entry needs an existing directory at genesis
/// time; the tests do not use this placeholder, because each test registers
/// its own directory as the root of the entry.
async fn h7_genesis() -> &'static GenesisContext {
    H7_GENESIS
        .get_or_init(|| async {
            let placeholder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("h7-genesis-root");
            std::fs::create_dir_all(&placeholder)
                .expect("the placeholder directory of the H7 genesis is created");
            let entry = BundleEntry::try_new(
                H7_BUNDLE.to_string(),
                placeholder
                    .canonicalize()
                    .expect("the placeholder directory of the H7 genesis canonicalizes"),
                BundleEntryKind::Dir,
                "r+".to_string(),
                BundleConsensusMode::Consensus,
            )
            .expect("the H7 bundle entry is valid");
            let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
            parameters.2.fs_bundle = vec![entry];
            GenesisBuilder::new()
                .build_genesis_with_parameters(Some(parameters))
                .await
                .expect("the H7 genesis builds")
        })
        .await
}

/// A runtime manager on the H7 genesis, with the directory of its "h7" root.
struct H7Run {
    runtime_manager: RuntimeManager,
    adopted: AdoptedResourcePolicy,
    genesis_context: GenesisContext,
    dir: PathBuf,
}

/// Runs `f` on a runtime manager of the H7 genesis. The root of "h7" is a
/// fresh directory under `CARGO_TARGET_TMPDIR` (not `/tmp`) that holds
/// `seeds`. The directory and the stores live until `f` completes.
async fn with_h7_runtime_manager<F, Fut, R>(seeds: &[(&str, &[u8])], f: F) -> R
where
    F: FnOnce(H7Run) -> Fut,
    Fut: std::future::Future<Output = R>,
{
    crate::init_logger();
    let genesis_context = h7_genesis().await.clone();
    let bundle_dir = tempfile::Builder::new()
        .prefix("h7-bundle-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("the H7 directory is created under CARGO_TARGET_TMPDIR");
    let dir = bundle_dir
        .path()
        .canonicalize()
        .expect("the H7 directory canonicalizes");
    for &(name, bytes) in seeds {
        std::fs::write(dir.join(name), bytes).expect("an H7 seed file is written");
    }
    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    let (runtime_manager, _history_repo) = mk_runtime_manager_with_history_at(&mut *kvm).await;
    runtime_manager.root_registry.register(
        PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{H7_BUNDLE}")),
        Root::capture(&dir).expect("the H7 directory is captured as a root"),
    );
    let adopted = adopted_policy(&runtime_manager, &genesis_context.genesis_block).await;
    let result = f(H7Run {
        runtime_manager,
        adopted,
        genesis_context,
        dir,
    })
    .await;
    drop(bundle_dir);
    result
}

/// A deploy that opens the H7 directory with `dir_mode` through the Fs agent of
/// the genesis, then runs `body` with `dir` bound to the directory. A failed
/// open sends `["openDir", reply]` on the deploy id.
fn h7_term(dir_mode: &str, body: &str) -> String {
    let fs_uri = fs_genesis_uri(&FS_GENERATOR_PUB_KEY);
    format!(
        r#"new deployId(`rho:system:deployId`), rl(`rho:registry:lookup`), fsCh in {{
  rl!(`{fs_uri}`, *fsCh) |
  for (@(_, fs) <- fsCh) {{
    for (@opened <- @fs!?("openDir", "{H7_BUNDLE}", {{"mode": "{dir_mode}"}})) {{
      match opened {{
        [true, dir] => {{
{body}
        }}
        _ => {{ deployId!(["openDir", opened]) }}
      }}
    }}
  }}
}}"#
    )
}

/// A body for [`h7_term`] that opens `name` with `r`, reads its length in
/// bytes and closes it. It sends `true` on the deploy id when the file holds
/// `expected` and the close succeeds. A failed open sends
/// `["openFile", reply]`.
fn h7_read_body(name: &str, expected: &[u8]) -> String {
    let expected_hex = hex::encode(expected);
    let length = expected.len();
    format!(
        r#"for (@reply <- @dir!?("openFile", "{name}", {{"mode": "r"}})) {{
  match reply {{
    [true, file] => {{
      for (@readReply <- @file!?("readN", {length})) {{
        for (@closeReply <- @file!?("close")) {{
          deployId!((readReply == [true, "{expected_hex}".hexToBytes()]) and (closeReply == [true]))
        }}
      }}
    }}
    _ => {{ deployId!(["openFile", reply]) }}
  }}
}}"#
    )
}

/// The data that `user` sent on its deploy id in `state`.
async fn h7_reply(
    runtime_manager: &RuntimeManager,
    state: &StateHash,
    user: &ProcessedUserDeploy,
) -> Vec<Par> {
    let deploy_id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
                sig: user.identity_bytes().to_vec(),
            })),
        }],
        ..Default::default()
    };
    runtime_manager
        .get_data(state.clone(), &deploy_id)
        .await
        .expect("the data at the deploy id is read")
}

/// `data` is the single Rholang value `true`.
fn h7_is_true(data: &[Par]) -> bool {
    matches!(
        data,
        [par] if matches!(
            par.exprs.as_slice(),
            [Expr {
                expr_instance: Some(ExprInstance::GBool(true)),
                ..
            }]
        )
    )
}

/// Added by DR-136 (T0a, ncs-node-02): the smoke test of the H7 harness on the
/// unchanged production code. An offered deploy reads `seed.bin` through the
/// Fs agent. The play ships the deploy, the reply is `true`, the file is
/// unchanged, and the full replay of the block, as a validator runs it,
/// reaches the post-state of the play.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_harness_reads_a_seeded_file() {
    with_h7_runtime_manager(&[("seed.bin", H7_SEED.as_slice())], |run| async move {
        let start = run
            .genesis_context
            .genesis_block
            .body
            .state
            .post_state_hash
            .clone();
        let read = member(&h7_term("r", &h7_read_body("seed.bin", H7_SEED)), 1, None);
        let block_data = batch_block_data(&run.genesis_context, 1);
        let (state, users, systems) = play_batch(
            &run.runtime_manager,
            &run.adopted,
            &start,
            std::slice::from_ref(&read),
            block_data.clone(),
            None,
        )
        .await
        .expect("the read plays");
        assert_eq!(users.len(), 1, "the read ships");
        assert!(!users[0].is_failed(), "the read does not fail");
        let reply = h7_reply(&run.runtime_manager, &state, &users[0]).await;
        assert!(h7_is_true(&reply), "the read returns the seed: {reply:?}");
        assert_eq!(
            std::fs::read(run.dir.join("seed.bin")).expect("seed.bin is read"),
            H7_SEED,
            "a read leaves seed.bin unchanged"
        );
        // Dev's replay cache answers a replay of the same block on the node
        // that played it. Without the mergeable entry the cache falls back to
        // the full replay, as for a validator.
        run.runtime_manager
            .delete_mergeable_channels(&state, block_data.sender.bytes.clone(), block_data.seq_num)
            .expect("the mergeable entry of the play is deleted");
        let replayed = replay_batch(
            &run.runtime_manager,
            &run.adopted,
            &start,
            users,
            systems,
            &block_data,
            &state,
        )
        .await
        .expect("validators replay the read");
        assert_eq!(replayed, state);
    })
    .await
}

// Added by DR-136 (T0a, ncs-node-03): the five H7 cases that the experiments
// observed (E3 and the gate ncs-fdr-12). Each test plays one member alone on
// the unchanged production code. H8 predicts that the self-replay of the
// producer rejects the member with a native replay error, and that the change
// of the play stays on disk.

/// A body for [`h7_term`] that opens `name` with `file_mode`, writes `bytes`
/// at the start of the file unless `bytes` is empty, and closes the file. It
/// sends `[writeReply, closeReply]` on the deploy id, or
/// `["opened", closeReply]` when there is no write. A failed open sends
/// `["openFile", reply]`.
fn h7_change_body(name: &str, file_mode: &str, bytes: &[u8]) -> String {
    let write_and_close = match bytes {
        [] => r#"for (@closeReply <- @file!?("close")) { deployId!(["opened", closeReply]) }"#
            .to_string(),
        _ => format!(
            r#"for (@writeReply <- @file!?("writeByteArray", "{}".hexToBytes())) {{
        for (@closeReply <- @file!?("close")) {{ deployId!([writeReply, closeReply]) }}
      }}"#,
            hex::encode(bytes)
        ),
    };
    format!(
        r#"for (@reply <- @dir!?("openFile", "{name}", {{"mode": "{file_mode}"}})) {{
  match reply {{
    [true, file] => {{
      {write_and_close}
    }}
    _ => {{ deployId!(["openFile", reply]) }}
  }}
}}"#
    )
}

/// One H7 member, played alone from the post-state of the genesis.
struct H7Play {
    offered: OfferedDeploy,
    start: StateHash,
    result: Result<
        (
            StateHash,
            Vec<ProcessedUserDeploy>,
            Vec<ProcessedSystemDeploy>,
        ),
        CasperError,
    >,
}

/// Plays `term` as the only member of a block on the H7 genesis.
async fn h7_play_alone(run: &H7Run, term: &str) -> H7Play {
    let start = run
        .genesis_context
        .genesis_block
        .body
        .state
        .post_state_hash
        .clone();
    let offered = member(term, 1, None);
    let result = play_batch(
        &run.runtime_manager,
        &run.adopted,
        &start,
        std::slice::from_ref(&offered),
        batch_block_data(&run.genesis_context, 1),
        None,
    )
    .await;
    H7Play {
        offered,
        start,
        result,
    }
}

/// H8: the self-replay of the producer rejects the member alone, at the
/// pre-state of the block, with a native replay error. The reason is printed
/// for the record.
fn h7_assert_rejected_by_native_replay(case: &str, play: H7Play) {
    match play.result {
        Err(CasperError::OfferedCandidateRejected(rejection)) => {
            println!("H7 {case}: rejected: {}", rejection.reason);
            assert_eq!(
                rejection.deploy_id.as_array().as_slice(),
                play.offered.envelope.identity().as_bytes(),
                "H7 {case}: the rejection names the member"
            );
            assert_eq!(
                rejection.pre_state_root, play.start,
                "H7 {case}: the rejection is at the pre-state of the block"
            );
            assert!(
                rejection.group.is_empty(),
                "H7 {case}: a member alone has no group"
            );
            assert!(
                rejection.reason.contains("native replay"),
                "H7 {case}: the self-replay rejects the member: {}",
                rejection.reason
            );
        }
        Err(error) => panic!("H7 {case}: expected a native replay rejection, got: {error}"),
        Ok((_, users, _)) => panic!(
            "H7 {case}: expected a native replay rejection, but {} member(s) shipped (failed: {:?})",
            users.len(),
            users
                .iter()
                .map(ProcessedUserDeploy::is_failed)
                .collect::<Vec<_>>()
        ),
    }
}

/// Added by DR-136 (T0a, ncs-node-03): case 1, `w+` on a new file, then
/// close. E3: rejected, "incomplete operations"; a new file of 0 bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_observed_create_is_rejected_and_stays_on_disk() {
    with_h7_runtime_manager(&[], |run| async move {
        let term = h7_term("r+", &h7_change_body("create.bin", "w+", &[]));
        h7_assert_rejected_by_native_replay("create", h7_play_alone(&run, &term).await);
        assert_eq!(
            std::fs::read(run.dir.join("create.bin")).expect("the created file is on disk"),
            b"",
            "the create of the play stays on disk"
        );
    })
    .await
}

/// Added by DR-136 (T0a, ncs-node-03): case 2, `w+` on a 16-byte seed, then
/// close. E3: rejected, "incomplete operations"; the file has 0 bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_observed_truncate_is_rejected_and_stays_on_disk() {
    with_h7_runtime_manager(&[("truncate.bin", H7_SEED.as_slice())], |run| async move {
        let term = h7_term("r+", &h7_change_body("truncate.bin", "w+", &[]));
        h7_assert_rejected_by_native_replay("truncate", h7_play_alone(&run, &term).await);
        assert_eq!(
            std::fs::read(run.dir.join("truncate.bin")).expect("the truncated file is on disk"),
            b"",
            "the truncation of the play stays on disk"
        );
    })
    .await
}

/// Added by DR-136 (T0a, ncs-node-03): case 3, `w+` on a new file, a write of
/// 4 bytes, then close. E3: rejected, "native replay stalled"; a new file of
/// 4 bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_observed_create_and_write_4_bytes_is_rejected_and_stays_on_disk() {
    with_h7_runtime_manager(&[], |run| async move {
        let term = h7_term("r+", &h7_change_body("create-write-4.bin", "w+", b"ABCD"));
        h7_assert_rejected_by_native_replay(
            "create and write 4 bytes",
            h7_play_alone(&run, &term).await,
        );
        assert_eq!(
            std::fs::read(run.dir.join("create-write-4.bin")).expect("the created file is on disk"),
            b"ABCD",
            "the create and the write of the play stay on disk"
        );
    })
    .await
}

/// Added by DR-136 (T0a, ncs-node-03): case 4, `r+` on a 16-byte seed and a
/// write of 32 bytes at offset 0, then close. E3: rejected, "incomplete
/// operations"; the file has 32 bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_observed_extend_is_rejected_and_stays_on_disk() {
    const EXTENSION: [u8; 32] = [b'G'; 32];
    with_h7_runtime_manager(&[("extend.bin", H7_SEED.as_slice())], |run| async move {
        let term = h7_term("r+", &h7_change_body("extend.bin", "r+", &EXTENSION));
        h7_assert_rejected_by_native_replay("extend", h7_play_alone(&run, &term).await);
        assert_eq!(
            std::fs::read(run.dir.join("extend.bin")).expect("the extended file is on disk"),
            EXTENSION,
            "the extension of the play stays on disk"
        );
    })
    .await
}

/// Added by DR-136 (T0a, ncs-node-03): case 5, `w+` on a new file, a write of
/// 272 bytes, then close. The gate ncs-fdr-12: rejected, "incomplete
/// operations"; a new file of 272 bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_observed_create_and_write_272_bytes_is_rejected_and_stays_on_disk() {
    let bytes: Vec<u8> = (0..=u8::MAX).cycle().take(272).collect();
    with_h7_runtime_manager(&[], |run| async move {
        let term = h7_term("r+", &h7_change_body("create-write-272.bin", "w+", &bytes));
        h7_assert_rejected_by_native_replay(
            "create and write 272 bytes",
            h7_play_alone(&run, &term).await,
        );
        assert_eq!(
            std::fs::read(run.dir.join("create-write-272.bin"))
                .expect("the created file is on disk"),
            bytes,
            "the create and the write of the play stay on disk"
        );
    })
    .await
}
