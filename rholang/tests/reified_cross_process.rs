//! P9 step 3: N2, determinism across processes, and the replay of native space state across
//! blocks (P9 design v2, section 6, amendments A13, A14 and A16; plan revision M-5).
//!
//! Each test starts its own binary again with `current_exe()` and a role variable, and each child
//! runs one role in a fresh process (`support::process`). The children keep their stores in a run
//! directory under `RRS_SCRATCH`, or under `target/verification/reified-rspaces/scratch`, and
//! never in the RAM-backed temporary directory of the host. Every deploy runs in native execution
//! at the v6 limits (decision 69).
//!
//! | Test | Property |
//! |---|---|
//! | `n2_cross_process_post_state_equal` | On each racing runtime, the child `n2-{workers}` plays one deploy set in a fresh process over an in-memory store. The parent certifies each record of the child from the empty root, as a validator in another process does (decisions 93 and 111). |
//! | `space_cross_block_replay` | The child `propose` plays three blocks over one LMDB store. Block 1 creates a durable space of each family and an agent space, with records and waiters. Block 2 uses them, fires the waiters of block 1, and creates and ends a `temp` space and a `seq` space inside each deploy. Block 3 runs joins, PathMap prefix deliveries and agent calls. The child `validate` opens the store in another process and certifies each deploy once from its pre-state. The parent certifies every record of the child `propose` from the empty root, and it checks the deliveries. The test runs on each racing runtime (decisions 93 and 111). |
//!
//! The deploy set of N2 holds the 24 family programs with the qualifiers `default` and `temp`,
//! two VectorDB programs with queries, the six HashSet families with `seq`, and the six deploys of
//! the conformance kit of the reference agent. The PathMap family programs make prefix
//! deliveries. The role of a child names its step and its racing runtime (`role_runtime`,
//! decision 111). The child `validate` and the parent each certify each deploy once, as two
//! validators do (amendment A16). In the replay across blocks, each family
//! forwards its deliveries to a channel of its own, and the parent checks the deliveries of each
//! family after its run.

#[path = "support/mod.rs"]
mod support;

use models::rust::space_factory_urn::SpaceQualifier;
use support::blocks::{
    block_families, blocks, deliveries, Deploy, AGENT_OUT, HASHSET_LIMIT, VECTORDB_CTOR,
};
use support::family_programs::{kit_deploys, space_program, Profiles};
use support::native::{NativeChain, AMPLE_LIMIT};
use support::process::{
    certify_record, play_recorded, read_records, role_runtime, run_directory, write_records, Child,
    DeployRecord,
};
use support::props::{racing_runtime, RACING_WORKERS};

// The phlo limit of the HashSet deploys, the constructor of the VectorDB spaces and `Deploy`
// moved to `support::blocks` (P9 step 4), which the LFS suite shares.

/// Plays `deploys` in order on `chain` and returns the record of each deploy.
async fn play_all(chain: &mut NativeChain, deploys: &[Deploy]) -> Vec<DeployRecord> {
    let mut records = Vec::with_capacity(deploys.len());
    for deploy in deploys {
        let (_, record) = play_recorded(chain, &deploy.term, &deploy.label, deploy.limit).await;
        records.push(record);
    }
    records
}

// ─── N2 ────────────────────────────────────────────────────────────────────────────────────────

/// The child processes of N2.
const N2: Child<'static> = Child {
    test: "n2_cross_process_post_state_equal",
    role_variable: "RRS_P9_N2_ROLE",
    directory_variable: "RRS_P9_N2_DIR",
};

/// A VectorDB program of the outer store `outer`: two records, a list query and a waiter with a
/// threshold, so the space makes a list delivery and a fire with a score.
fn vectordb_program(outer: &str) -> String {
    space_program(
        &format!("rho:space:{outer}:vectordb"),
        VECTORDB_CTOR,
        r#"a!([1.0, 0.0]) | a!([0.6, 0.8]) |
for (@xs <- a ~ ([1.0, 0.0]; k=2)) { out!(["list", xs]) } |
for (@y <- b ~ ([0.0, 1.0]; threshold=0.9)) { out!(["near", y]) } | b!([0.0, 1.0])"#,
    )
}

/// The deploy set of N2, in order. Changed by decision 146: the profiles give the family
/// programs and the programs of the unit families.
fn n2_deploys() -> Vec<Deploy> {
    let profiles = Profiles::built_in();
    let mut deploys = Vec::with_capacity(64);
    for qualifier in [SpaceQualifier::Default, SpaceQualifier::Temp] {
        for profile in profiles.plain() {
            deploys.push(Deploy::new(
                format!("n2 {}:{qualifier}", profile.label()),
                profile.program(qualifier),
                AMPLE_LIMIT,
            ));
        }
    }
    for outer in ["hashmap", "vector"] {
        deploys.push(Deploy::new(
            format!("n2 {outer}:vectordb"),
            vectordb_program(outer),
            AMPLE_LIMIT,
        ));
    }
    for profile in profiles.units() {
        deploys.push(Deploy::new(
            format!("n2 {}:seq", profile.label()),
            profile.program(SpaceQualifier::Seq),
            HASHSET_LIMIT,
        ));
    }
    for (step, term) in kit_deploys().into_iter().enumerate() {
        deploys.push(Deploy::new(format!("n2 kit {step}"), term, AMPLE_LIMIT));
    }
    deploys
}

/// One run of the deploy set of N2 on a fresh native chain over an in-memory store.
async fn n2_run() -> Vec<DeployRecord> {
    let mut chain = NativeChain::new().await;
    play_all(&mut chain, &n2_deploys()).await
}

/// N2 (amendment A14, decisions 93 and 111): on each racing runtime, a child process plays the
/// deploy set, and the parent certifies the record of each deploy.
#[test]
fn n2_cross_process_post_state_equal() {
    if let Some((role, directory)) = N2.role() {
        let (_, workers) = role_runtime(&role);
        let records = racing_runtime(workers).block_on(n2_run());
        write_records(&directory, &role, &records);
        return;
    }
    for workers in RACING_WORKERS {
        racing_runtime(workers).block_on(n2_certified(workers));
    }
}

/// Added by decision 93 (decision 111): runs the child `n2-{workers}` and certifies each of its
/// records in this process from the empty root, as a validator in another process does.
async fn n2_certified(workers: usize) {
    let role = format!("n2-{workers}");
    let directory = run_directory(&role);
    N2.spawn(&role, &directory).await;
    let records = read_records(&directory, &role);
    let deploys = n2_deploys();
    assert_eq!(
        records.len(),
        deploys.len(),
        "{role}: the child plays every deploy"
    );
    for pair in records.windows(2) {
        assert_eq!(
            pair[1].pre_root, pair[0].post_root,
            "{}: each deploy starts at the root of the deploy before it",
            pair[1].label
        );
    }
    let mut validator = NativeChain::new().await;
    assert_eq!(
        records.first().map(DeployRecord::pre),
        Some(validator.history().root()),
        "{role}: the first deploy starts at the empty root"
    );
    for (record, deploy) in records.iter().zip(&deploys) {
        assert_eq!(
            record.label, deploy.label,
            "{role}: the records follow the deploy set"
        );
        certify_record(&mut validator, record, deploy.limit).await;
    }
    std::fs::remove_dir_all(&directory).expect("remove the run directory");
}

// ─── The replay across blocks ──────────────────────────────────────────────────────────────────

/// The child processes of the replay across blocks.
const REPLAY: Child<'static> = Child {
    test: "space_cross_block_replay",
    role_variable: "RRS_P9_REPLAY_ROLE",
    directory_variable: "RRS_P9_REPLAY_DIR",
};

// The families of the blocks, their stash and delivery channels, `with_stash`, the agent
// channel, the ephemeral spaces of block 2 and the deploys of the three blocks moved to
// `support::blocks` (P9 step 4), which the LFS suite shares.

/// The three blocks of the replay across blocks, in order (`support::blocks`).
fn replay_deploys() -> Vec<Deploy> { blocks().into_iter().flatten().collect() }

/// The replay across blocks (amendment A16): the child `propose` plays the three blocks over one
/// LMDB store, the child `validate` certifies each deploy once from its pre-state in another
/// process. The parent certifies each record from the empty root in its own process, on each
/// racing runtime.
#[test]
fn space_cross_block_replay() {
    if let Some((role, directory)) = REPLAY.role() {
        let store = directory.join("lmdb");
        let (step, workers) = role_runtime(&role);
        return racing_runtime(workers).block_on(async {
            match step {
                "propose" => {
                    let mut chain = NativeChain::open(&store, None).await;
                    let records = play_all(&mut chain, &replay_deploys()).await;
                    write_records(&directory, "propose", &records);
                }
                "validate" => {
                    let records = read_records(&directory, "propose");
                    let first = records.first().expect("the blocks have deploys");
                    let mut chain = NativeChain::open(&store, Some(&first.pre())).await;
                    for (record, deploy) in records.iter().zip(replay_deploys()) {
                        certify_record(&mut chain, record, deploy.limit).await;
                    }
                }
                other => panic!("unknown role {other}"),
            }
        });
    }
    for workers in RACING_WORKERS {
        racing_runtime(workers).block_on(cross_block_run(workers));
    }
}

/// Added by decisions 93 and 111: one run of [`space_cross_block_replay`] on the racing runtime
/// with `workers` workers.
async fn cross_block_run(workers: usize) {
    let directory = run_directory(&format!("cross-block-replay-{workers}"));
    REPLAY
        .spawn(&format!("propose-{workers}"), &directory)
        .await;
    REPLAY
        .spawn(&format!("validate-{workers}"), &directory)
        .await;
    let proposed = read_records(&directory, "propose");
    for pair in proposed.windows(2) {
        assert_eq!(
            pair[1].pre_root, pair[0].post_root,
            "{}: each deploy starts at the root of the deploy before it",
            pair[1].label
        );
    }
    let mut warm = NativeChain::new().await;
    let deploys = replay_deploys();
    assert_eq!(
        proposed.len(),
        deploys.len(),
        "the child propose plays every deploy"
    );
    assert_eq!(
        proposed.first().map(DeployRecord::pre),
        Some(warm.history().root()),
        "the first deploy starts at the empty root"
    );
    for (record, deploy) in proposed.iter().zip(&deploys) {
        assert_eq!(record.label, deploy.label, "the records follow the blocks");
        certify_record(&mut warm, record, deploy.limit).await;
    }
    let last = proposed.last().expect("the blocks have deploys");
    warm.reset(&last.post()).await;
    for family in block_families() {
        let mut expected = vec!["fired", "join", "seq", "take", "temp"];
        if family.label.starts_with("pathmap:") {
            expected.push("prefix");
        }
        expected.sort_unstable();
        assert_eq!(
            tags_on(&warm, &deliveries(&family.label)).await,
            expected,
            "{}: the deliveries of the three blocks",
            family.label
        );
    }
    assert_eq!(
        tags_on(&warm, AGENT_OUT).await,
        vec!["agent call", "agent fired", "agent take"],
        "the deliveries of the agent space"
    );
    std::fs::remove_dir_all(&directory).expect("remove the run directory");
}

/// The tags of the deliveries `[tag, …]` on the public channel `channel` of `chain`, sorted.
async fn tags_on(chain: &NativeChain, channel: &str) -> Vec<String> {
    let mut tags: Vec<String> = chain
        .values(channel)
        .await
        .iter()
        .flatten()
        .filter_map(|value| match value.exprs.as_slice() {
            [models::rhoapi::Expr {
                expr_instance: Some(models::rhoapi::expr::ExprInstance::EListBody(list)),
            }] => match list.ps.first().map(|first| first.exprs.as_slice()) {
                Some(
                    [models::rhoapi::Expr {
                        expr_instance: Some(models::rhoapi::expr::ExprInstance::GString(tag)),
                    }],
                ) => Some(tag.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    tags.sort_unstable();
    tags
}
