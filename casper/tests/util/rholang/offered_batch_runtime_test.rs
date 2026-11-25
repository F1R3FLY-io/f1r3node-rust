// Added by DR-134 (DR-65, gap G2): batches of offered members at the runtime
// manager. A batch plays and replays as one block, replay requires the
// canonical order, a member must execute from the settled root of the member
// before it, the decision pass checks every member before the first runtime
// entry, and dev's play budget stops a batch between members.
//
// Added by DR-136 (T0a, ncs-node-02): the H7 harness at the end of this file,
// and the imports that it uses.
//
// Changed by DR-136 (H7, ncs-node-45): the T0 test replaces the smoke test and
// the control, and the helpers and imports that only they used are removed.
//
// Added by DR-136 (F-aa, ncs-node-49): the block report test at the end of this
// file, and the imports that it uses (`reporting_casper`, `ReportContext`,
// `ExternalServices`, `TestNode` and `mk_test_rnode_store_manager_shared`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use casper::rust::genesis::contracts::fs_genesis::{
    fs_genesis_uri, BundleConsensusMode, BundleEntry, BundleEntryKind, BUNDLE_ROOT_PREFIX,
};
use casper::rust::genesis::contracts::standard_deploys::FS_GENERATOR_PUB_KEY;
use casper::rust::reporting_casper::{self, ReportContext};
use casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
use casper::rust::util::rholang::costacc::offered_acceptance::{
    OfferedCheckRole, OfferedUsageKind,
};
use models::rust::casper::protocol::casper_message::ProcessedSystemDeploy;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::io::path::identity::Root;

use super::*;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::{
    mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_from_genesis,
    mk_test_rnode_store_manager_shared,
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

// Added by DR-136 (T0a, ncs-node-03); changed by DR-136 (H7, ncs-node-45): the
// H7 case of the gate ncs-fdr-12. Before the fix, the self-replay of the
// proposer ran the `Fs` calls of the member again, on the directory that the
// play had already changed, and rejected the member. With the self-replay
// echo (`FileHandleTable::self_replay_echo`), that self-replay takes the
// recorded replies, so the member ships. A validator still runs each `Fs`
// call again, on its own directory.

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

/// Changed by DR-136 (H7, ncs-node-45): case 5, `w+` on a new file, a write of
/// 272 bytes, then close, as in the gate ncs-fdr-12. The play ships the
/// member and writes the file. The full replay of the block, as a validator
/// runs it on its own empty directory, reaches the post-state of the play and
/// writes the same file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_create_and_write_272_bytes_ships_and_a_validator_replay_agrees() {
    let bytes: Vec<u8> = (0..=u8::MAX).cycle().take(272).collect();
    with_h7_runtime_manager(&[], |run| async move {
        let term = h7_term("r+", &h7_change_body("create-write-272.bin", "w+", &bytes));
        let play = h7_play_alone(&run, &term).await;
        let (state, users, systems) = play
            .result
            .expect("the self-replay of the proposer accepts the create and the write");
        assert_eq!(users.len(), 1, "the member ships");
        assert_eq!(
            users[0].identity_bytes(),
            play.offered.envelope.identity().as_bytes(),
            "the shipped deploy is the member"
        );
        assert!(!users[0].is_failed(), "the member does not fail");
        assert_eq!(
            std::fs::read(run.dir.join("create-write-272.bin"))
                .expect("the created file is on disk"),
            bytes,
            "the play writes the file"
        );
        // A validator replays the block on its own empty directory: the entry
        // of "h7" in the registry of the manager now names a fresh directory,
        // and every runtime of the manager reads that registry.
        let validator_dir = tempfile::Builder::new()
            .prefix("h7-validator-")
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .expect("the validator directory is created under CARGO_TARGET_TMPDIR");
        let validator_path = validator_dir
            .path()
            .canonicalize()
            .expect("the validator directory canonicalizes");
        run.runtime_manager.root_registry.register(
            PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{H7_BUNDLE}")),
            Root::capture(&validator_path).expect("the validator directory is captured as a root"),
        );
        // Dev's replay cache answers a replay of the same block on the node
        // that played it. Without the mergeable entry the cache falls back to
        // the full replay, as for a validator.
        let block_data = batch_block_data(&run.genesis_context, 1);
        run.runtime_manager
            .delete_mergeable_channels(&state, block_data.sender.bytes.clone(), block_data.seq_num)
            .expect("the mergeable entry of the play is deleted");
        let replayed = replay_batch(
            &run.runtime_manager,
            &run.adopted,
            &play.start,
            users,
            systems,
            &block_data,
            &state,
        )
        .await
        .expect("validators replay the create and the write");
        assert_eq!(replayed, state);
        assert_eq!(
            std::fs::read(validator_path.join("create-write-272.bin"))
                .expect("the replay creates the file in the validator directory"),
            bytes,
            "the replay of a validator writes the same file"
        );
        drop(validator_dir);
    })
    .await
}

// Added by DR-136 (F-aa, ncs-node-49): a block report replays a block that this
// node has already applied. Before the fix, the report ran each `Fs` call of the
// block again on the live bundle directory, which is at the post-state of the
// block or later. So a report of an old block removed a file that a later block
// wrote, or wrote the old bytes to it again (H9). With the echo on the report
// path (`FileHandleTable::self_replay_echo`), the report takes the recorded
// replies and touches no file.

/// A body for [`h7_term`] that removes `name` and sends
/// `["removeFile", reply]` on the deploy id.
fn h7_remove_body(name: &str) -> String {
    format!(
        r#"for (@reply <- @dir!?("removeFile", "{name}")) {{ deployId!(["removeFile", reply]) }}"#
    )
}

/// Added by DR-136 (F-aa, ncs-node-49): block 1 creates x with "AAAA", and
/// block 2 removes x. Then a write gives x "BBBB", as a later block does. The
/// report of block 2 and then the report of block 1 each reach the post-state
/// of their block, and x holds "BBBB" after each report.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h7_a_block_report_leaves_the_live_directory_unchanged() {
    crate::init_logger();
    let genesis_context = h7_genesis().await.clone();
    let bundle_dir = tempfile::Builder::new()
        .prefix("h7-report-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("the H7 directory is created under CARGO_TARGET_TMPDIR");
    let dir = bundle_dir
        .path()
        .canonicalize()
        .expect("the H7 directory canonicalizes");
    let x = dir.join("x");
    let mut node = TestNode::standalone(genesis_context.clone())
        .await
        .expect("a standalone node starts on the H7 genesis");
    node.runtime_manager.root_registry.register(
        PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{H7_BUNDLE}")),
        Root::capture(&dir).expect("the H7 directory is captured as a root"),
    );
    let shard_id = Some(genesis_context.genesis_block.shard_id.clone());
    let create = offered_deploy::source_deploy_now(
        h7_term("r+", &h7_change_body("x", "w+", b"AAAA")),
        None,
        None,
        shard_id.clone(),
    )
    .expect("the deploy that creates x builds");
    let block_1 = node
        .add_block_from_deploys(&[create])
        .await
        .expect("block 1 is created and valid");
    assert_eq!(std::fs::read(&x).expect("block 1 creates x"), b"AAAA");
    let remove = offered_deploy::source_deploy_now(
        h7_term("r+", &h7_remove_body("x")),
        None,
        None,
        shard_id,
    )
    .expect("the deploy that removes x builds");
    let block_2 = node
        .add_block_from_deploys(&[remove])
        .await
        .expect("block 2 is created and valid");
    assert!(!x.exists(), "block 2 removes x");
    std::fs::write(&x, b"BBBB").expect("a later write gives x \"BBBB\"");
    let mut rspace_kvm =
        mk_test_rnode_store_manager_shared(genesis_context.rspace_scope_id.clone());
    let rspace_store = rspace_kvm
        .r_space_stores()
        .await
        .expect("the shared RSpace stores open");
    let reporter = reporting_casper::rho_reporter(
        &rspace_store,
        // Changed by the dev merge of 2026-11-18 (DR-138): dev's reporter takes no DAG store.
        // &node.block_dag_storage,
        node.runtime_manager.replay_lock(),
        ExternalServices::noop(),
    );
    for (name, block) in [("block 2", &block_2), ("block 1", &block_1)] {
        let report = reporter
            .trace_in(block, ReportContext {
                runtime_manager: &node.runtime_manager,
                adopted: node.casper.adopted_resource_policy.as_ref(),
            })
            .await
            .unwrap_or_else(|error| panic!("the report of {name} succeeds: {error}"));
        assert_eq!(
            report.post_state_hash,
            block.body.state.post_state_hash.to_vec(),
            "the report of {name} reaches the post-state of {name}"
        );
        assert_eq!(
            std::fs::read(&x)
                .unwrap_or_else(|error| panic!("x exists after the report of {name}: {error}")),
            b"BBBB",
            "the report of {name} leaves x unchanged"
        );
    }
    drop(bundle_dir);
}
