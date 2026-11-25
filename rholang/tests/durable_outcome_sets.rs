use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, GPrivate, GUnforgeable, ListParWithRandom, New, Par, Receive, ReceiveBind, Send,
    TaggedContinuation,
};
use models::rust::rholang::sorter::receive_sort_matcher::ReceiveSortMatcher;
use models::rust::rholang::sorter::score_tree::ScoredTerm;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::RuntimeBudget;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::metering::MeteredMachine;
use rholang::rust::interpreter::pretty_printer::PrettyPrinter;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::substitute::{Substitute, SubstituteTrait};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{Datum, WaitingContinuation};
use rspace_plus_plus::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::{
    LmdbDirStoreManager, DURABLE_RSPACE_DIRECTORY_NAME,
};
use rspace_plus_plus::rspace::trace::event::Event;
use rspace_plus_plus::rspace::trace::Log;
use shared::rust::shared::printer::Printer;

const RUNS_PER_PROGRAM: usize = 8;
const RSPACE_PREFIX: &str = "rspace";
const FIRST_DEPLOY_SEED: u8 = 0x31;
const PRIVATE_NAME_PREFIX: &str = "Unforgeable(0x";
const PRIVATE_NAME_PLACEHOLDER: &str = "Unforgeable(private)";
const WRITTEN_PRIVATE_NAME_ID: &[u8] = b"outcome-set-written-private-name";
const LMDB_FILE_NAMES: [&str; 2] = ["data.mdb", "lock.mdb"];

struct ProgramCase {
    name: &'static str,
    deploys: &'static [&'static str],
    outcome_set: &'static [&'static [&'static str]],
}

const SINGLE_RECEIVE: ProgramCase = ProgramCase {
    name: "single-receive",
    deploys: &[r#"@"single-in"!(7) | for (@value <- @"single-in") { @"single-out"!(value + 1) }"#],
    outcome_set: &[&[r#"@"single-out"!(8)"#]],
};

const JOIN: ProgramCase = ProgramCase {
    name: "join",
    deploys: &[concat!(
        r#"@"join-left"!(1) | @"join-right"!(2) | "#,
        r#"for (@left <- @"join-left" & @right <- @"join-right") { @"join-out"!(left, right) } | "#,
        r#"@"idle-left"!(3) | "#,
        r#"for (@left <- @"idle-left" & @right <- @"idle-right") { @"idle-out"!(left, right) }"#,
    )],
    outcome_set: &[&[
        r#"@"join-out"!(1, 2)"#,
        r#"@"idle-left"!(3)"#,
        r#"for (@left <- @"idle-left" & @right <- @"idle-right") { @"idle-out"!(left, right) }"#,
    ]],
};

const PERSISTENT_SEND: ProgramCase = ProgramCase {
    name: "persistent-send",
    deploys: &[concat!(
        r#"@"persistent-in"!!(5) | "#,
        r#"for (@value <- @"persistent-in") { @"persistent-out"!(value) } | "#,
        r#"for (@value <- @"persistent-in") { @"persistent-out"!(value) }"#,
    )],
    outcome_set: &[&[
        r#"@"persistent-in"!!(5)"#,
        r#"@"persistent-out"!(5)"#,
        r#"@"persistent-out"!(5)"#,
    ]],
};

const PEEK: ProgramCase = ProgramCase {
    name: "peek",
    deploys: &[r#"@"peek-in"!(3) | for (@value <<- @"peek-in") { @"peek-out"!(value) }"#],
    outcome_set: &[&[r#"@"peek-in"!(3)"#, r#"@"peek-out"!(3)"#]],
};

const GUARD: ProgramCase = ProgramCase {
    name: "guard",
    deploys: &[concat!(
        r#"@"guard-in"!(4) | @"guard-in"!(10) | "#,
        r#"for (@value <- @"guard-in" where value > 5) { @"guard-out"!(value) } | "#,
        r#"for (@value <- @"guard-in" where value > 20) { @"guard-never"!(value) }"#,
    )],
    outcome_set: &[&[
        r#"@"guard-in"!(4)"#,
        r#"@"guard-out"!(10)"#,
        r#"for (@value <- @"guard-in" where value > 20) { @"guard-never"!(value) }"#,
    ]],
};

const CASE_D: ProgramCase = ProgramCase {
    name: "case-d",
    deploys: &["for (_ <- @(1 + 1) & _ <- @3) { Nil } | for (_ <- @2 & _ <- @(2 + 1)) { Nil }"],
    outcome_set: &[&[
        "for (_ <- @2 & _ <- @3) { Nil }",
        "for (_ <- @2 & _ <- @3) { Nil }",
    ]],
};

const CASE_A: ProgramCase = ProgramCase {
    name: "case-a",
    deploys: &[
        r#"new f in { contract f(x, y) = { for (_ <- x & _ <- y) { Nil } } | f!("a", "b") | f!("b", "a") }"#,
    ],
    outcome_set: &[&[
        "new f in { contract f(x, y) = { for (_ <- x & _ <- y) { Nil } } }",
        r#"for (_ <- @"a" & _ <- @"b") { Nil }"#,
        r#"for (_ <- @"a" & _ <- @"b") { Nil }"#,
    ]],
};

const CASE_F: ProgramCase = ProgramCase {
    name: "case-f",
    deploys: &[
        r#"contract @"f6-join"(x, y) = { for (_ <- x & _ <- y) { Nil } } | @"f6-join"!("a", "b")"#,
        r#"@"f6-join"!("b", "a")"#,
        r#"@"a"!(0)"#,
    ],
    outcome_set: &[&[
        r#"contract @"f6-join"(x, y) = { for (_ <- x & _ <- y) { Nil } }"#,
        r#"for (_ <- @"a" & _ <- @"b") { Nil }"#,
        r#"for (_ <- @"a" & _ <- @"b") { Nil }"#,
        r#"@"a"!(0)"#,
    ]],
};

const TWO_SENDS_ONE_RECEIVE: ProgramCase = ProgramCase {
    name: "two-sends-one-receive",
    deploys: &[concat!(
        r#"@"race-in"!(1) | @"race-in"!(2) | "#,
        r#"for (@value <- @"race-in") { @"race-out"!(value) }"#,
    )],
    outcome_set: &[&[r#"@"race-in"!(2)"#, r#"@"race-out"!(1)"#], &[
        r#"@"race-in"!(1)"#,
        r#"@"race-out"!(2)"#,
    ]],
};

const TWO_RECEIVES_ONE_SEND: ProgramCase = ProgramCase {
    name: "two-receives-one-send",
    deploys: &[concat!(
        r#"@"fork-in"!(1) | "#,
        r#"for (@value <- @"fork-in") { @"fork-left"!(value) } | "#,
        r#"for (@value <- @"fork-in") { @"fork-right"!(value) }"#,
    )],
    outcome_set: &[
        &[
            r#"@"fork-left"!(1)"#,
            r#"for (@value <- @"fork-in") { @"fork-right"!(value) }"#,
        ],
        &[
            r#"@"fork-right"!(1)"#,
            r#"for (@value <- @"fork-in") { @"fork-left"!(value) }"#,
        ],
    ],
};

const JOIN_RACE: ProgramCase = ProgramCase {
    name: "join-race",
    deploys: &[concat!(
        r#"@"race-left"!(1) | @"race-right"!(2) | "#,
        r#"for (@left <- @"race-left" & @right <- @"race-right") { @"race-pair"!(left, right) } | "#,
        r#"for (@alone <- @"race-left") { @"race-single"!(alone) }"#,
    )],
    outcome_set: &[
        &[
            r#"@"race-pair"!(1, 2)"#,
            r#"for (@alone <- @"race-left") { @"race-single"!(alone) }"#,
        ],
        &[
            r#"@"race-right"!(2)"#,
            r#"@"race-single"!(1)"#,
            r#"for (@left <- @"race-left" & @right <- @"race-right") { @"race-pair"!(left, right) }"#,
        ],
    ],
};

const EAGER_OUTCOME: &[&str] = &[r#"@"p"!(0)"#, r#"@"q"!(1)"#];

const FURTHER_DECLARATIVE_OUTCOME: &[&str] = &[
    r#"@"x"!(1)"#,
    r#"for (@2 <- @"x") { @"p"!(0) }"#,
    r#"@"q"!(2)"#,
];

const EAGER_MATCHING: ProgramCase = ProgramCase {
    name: "eager-matching",
    deploys: &[
        r#"@"x"!(1) | for (@2 <- @"x") { @"p"!(0) }"#,
        r#"@"x"!(2) | for (@y <- @"x") { @"q"!(y) }"#,
    ],
    outcome_set: &[EAGER_OUTCOME, FURTHER_DECLARATIVE_OUTCOME],
};

struct PrintedTerm {
    raw: String,
    canonical: String,
}

struct SideTrace {
    keys: BTreeSet<Vec<Par>>,
    roots: Vec<Blake2b256Hash>,
    cost_values: Vec<i64>,
}

struct PlayedDeploys {
    trace: SideTrace,
    logs: Vec<Log>,
    comms_per_deploy: Vec<usize>,
    cost_labels: Vec<String>,
}

struct SideObservation {
    member: Vec<String>,
    contents: Vec<String>,
    roots: Vec<Blake2b256Hash>,
    cost_values: Vec<i64>,
    literal_joins: Vec<(Vec<Par>, usize)>,
}

struct RunObservation {
    play: SideObservation,
    replay: SideObservation,
    comms_per_deploy: Vec<usize>,
    cost_labels: Vec<String>,
}

impl SideTrace {
    fn with_capacity(deploy_count: usize) -> Self {
        SideTrace {
            keys: BTreeSet::new(),
            roots: Vec::with_capacity(deploy_count),
            cost_values: Vec::with_capacity(deploy_count),
        }
    }

    async fn record_deploy(&mut self, runtime: &mut RhoRuntimeImpl, cost_value: i64) {
        self.keys
            .extend(runtime.get_hot_changes().await.into_keys());
        self.roots.push(runtime.create_checkpoint().await.root);
        self.cost_values.push(cost_value);
    }
}

fn initial_phlo() -> Cost { Cost::create(i64::MAX, "durable outcome sets") }

fn deploy_random(deploy_index: usize) -> Blake2b512Random {
    let seed = u8::try_from(usize::from(FIRST_DEPLOY_SEED) + deploy_index)
        .expect("a program of the corpus has few deploys");
    Blake2b512Random::create_from_bytes(&[seed; 32])
}

fn printed(par: &Par) -> String {
    let text = PrettyPrinter::for_consensus().build_string_from_message(par);
    assert!(
        text.len() <= Printer::CONSENSUS_TRIM_AFTER,
        "a term printed wider than the consensus printer's untrimmed width: {text}"
    );
    text
}

fn written_private_name() -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: WRITTEN_PRIVATE_NAME_ID.to_vec(),
        })),
    }])
}

fn opened_private_name(normalized: Par) -> Par {
    match (
        normalized.cardinality(),
        normalized.decode_occurrences::<New>().as_slice(),
    ) {
        (
            1,
            [New {
                bind_count: 1,
                p: Some(body),
                ..
            }],
        ) => {
            let substitute = Substitute {
                metering: MeteredMachine::new(RuntimeBudget::new(Cost::create(
                    0,
                    "written outcome term",
                ))),
            };
            let environment = Env::new().put(written_private_name());
            substitute
                .substitute(body.clone(), 0, &environment)
                .expect("the written private name substitutes into its term")
        }
        _ => normalized,
    }
}

fn written_term(source: &str) -> Par {
    let normalized = Compiler::source_to_adt(source).expect("a written resting term normalizes");
    let term = opened_private_name(normalized);
    assert_eq!(
        (
            term.cardinality(),
            term.family_cardinality::<Send>() + term.family_cardinality::<Receive>()
        ),
        (1, 1),
        "a written resting term is exactly one send or one receive: {source}"
    );
    term
}

fn written_member(terms: &[&str]) -> Vec<String> {
    member_of(
        terms
            .iter()
            .map(|source| printed(&written_term(source)))
            .collect(),
    )
}

fn written_outcome_set(case: &ProgramCase) -> Vec<Vec<String>> {
    case.outcome_set
        .iter()
        .copied()
        .map(written_member)
        .collect()
}

fn private_names_in(text: &str) -> Vec<String> {
    text.match_indices(PRIVATE_NAME_PREFIX)
        .map(|(start, _)| {
            let rest = &text[start..];
            let close = rest
                .find(')')
                .expect("a printed private name closes its parenthesis");
            rest[..=close].to_string()
        })
        .collect()
}

fn member_of(texts: Vec<String>) -> Vec<String> {
    let private_names: BTreeSet<String> = texts
        .iter()
        .flat_map(|text| private_names_in(text))
        .collect();
    let mut member: Vec<String> = match private_names.iter().collect::<Vec<_>>().as_slice() {
        [] => texts,
        [private_name] => texts
            .iter()
            .map(|text| text.replace(private_name.as_str(), PRIVATE_NAME_PLACEHOLDER))
            .collect(),
        several => panic!(
            "a member is normalized with at most one private name, and this one holds {}: \
             {several:?}",
            several.len()
        ),
    };
    member.sort();
    member
}

fn canonical_receive(mut receive: Receive) -> Receive {
    match receive.binds.iter().all(|bind| bind.free_count == 0) {
        true => {
            let mut scored_binds: Vec<ScoredTerm<ReceiveBind>> = std::mem::take(&mut receive.binds)
                .into_iter()
                .map(ReceiveSortMatcher::sort_bind)
                .collect();
            ScoredTerm::sort_vec(&mut scored_binds);
            receive.binds = scored_binds
                .into_iter()
                .map(|scored_bind| scored_bind.term)
                .collect();
            receive
        }
        false => receive,
    }
}

fn send_of(channel: &Par, datum: &Datum<ListParWithRandom>) -> Send {
    Send {
        chan: Some(channel.clone()),
        data: datum.a.pars.clone(),
        persistent: datum.persist,
        locally_free: Vec::new(),
        connective_used: false,
        cost_region: None,
    }
}

fn receive_of(
    channels: &[Par],
    waiting: &WaitingContinuation<BindPattern, TaggedContinuation>,
) -> Option<Receive> {
    assert_eq!(
        waiting.patterns.len(),
        channels.len(),
        "a waiting continuation holds one pattern per channel"
    );
    match waiting.continuation.tagged_cont.as_ref() {
        Some(TaggedCont::ParBody(body)) => Some(Receive {
            binds: waiting
                .patterns
                .iter()
                .zip(channels)
                .map(|(pattern, channel)| ReceiveBind {
                    patterns: pattern.patterns.clone(),
                    source: Some(channel.clone()),
                    remainder: pattern.remainder,
                    free_count: pattern.free_count,
                    cost_region: None,
                })
                .collect(),
            body: body.body.clone(),
            persistent: waiting.persist,
            peek: !waiting.peeks.is_empty(),
            bind_count: waiting
                .patterns
                .iter()
                .map(|pattern| pattern.free_count)
                .sum(),
            locally_free: Vec::new(),
            connective_used: false,
            condition: waiting.continuation.guard.clone(),
            cost_region: None,
        }),
        Some(TaggedCont::ScalaBodyRef(_)) | None => None,
    }
}

async fn resting_terms(
    runtime: &RhoRuntimeImpl,
    keys: &BTreeSet<Vec<Par>>,
) -> (Vec<PrintedTerm>, Vec<(Vec<Par>, usize)>) {
    let mut printed_terms = Vec::with_capacity(keys.len());
    let mut literal_joins = Vec::new();
    for channels in keys {
        if let [channel] = channels.as_slice() {
            for datum in runtime.get_data(channel).await {
                let text = printed(&Par::default().prepend_send(send_of(channel, &datum)));
                printed_terms.push(PrintedTerm {
                    canonical: text.clone(),
                    raw: text,
                });
            }
        }
        let mut resting_receives = 0usize;
        for waiting in runtime.get_continuations(channels.clone()).await {
            if let Some(receive) = receive_of(channels, &waiting) {
                resting_receives += 1;
                printed_terms.push(PrintedTerm {
                    canonical: printed(
                        &Par::default().prepend_receive(canonical_receive(receive.clone())),
                    ),
                    raw: printed(&Par::default().prepend_receive(receive)),
                });
            }
        }
        if let (2, 1..) = (channels.len(), resting_receives) {
            literal_joins.push((channels.clone(), resting_receives));
        }
    }
    (printed_terms, literal_joins)
}

async fn observe_side(runtime: &RhoRuntimeImpl, trace: SideTrace) -> SideObservation {
    let (printed_terms, literal_joins) = resting_terms(runtime, &trace.keys).await;
    let mut contents = Vec::with_capacity(printed_terms.len());
    let mut canonical_texts = Vec::with_capacity(printed_terms.len());
    for PrintedTerm { raw, canonical } in printed_terms {
        contents.push(raw);
        canonical_texts.push(canonical);
    }
    contents.sort();
    SideObservation {
        member: member_of(canonical_texts),
        contents,
        roots: trace.roots,
        cost_values: trace.cost_values,
        literal_joins,
    }
}

async fn play_deploys(
    runtime: &mut RhoRuntimeImpl,
    case: &ProgramCase,
    run_index: usize,
) -> PlayedDeploys {
    let deploy_count = case.deploys.len();
    let mut trace = SideTrace::with_capacity(deploy_count);
    let mut logs = Vec::with_capacity(deploy_count);
    let mut comms_per_deploy = Vec::with_capacity(deploy_count);
    let mut cost_labels = Vec::with_capacity(deploy_count);
    for (deploy_index, deploy) in case.deploys.iter().enumerate() {
        let result = runtime
            .evaluate(
                deploy,
                initial_phlo(),
                HashMap::new(),
                deploy_random(deploy_index),
            )
            .await
            .expect("the play evaluates every deploy of the corpus");
        assert!(
            result.errors.is_empty(),
            "program {} run {run_index}: the play of deploy {deploy_index} reported errors {:?}",
            case.name,
            result.errors
        );
        let log = runtime.take_event_log().await;
        comms_per_deploy.push(
            log.iter()
                .filter(|event| matches!(event, Event::Comm(_)))
                .count(),
        );
        logs.push(log);
        cost_labels.push(result.cost.operation.to_string());
        trace.record_deploy(runtime, result.cost.value).await;
    }
    PlayedDeploys {
        trace,
        logs,
        comms_per_deploy,
        cost_labels,
    }
}

async fn replay_deploys(
    runtime: &mut RhoRuntimeImpl,
    case: &ProgramCase,
    run_index: usize,
    start_root: &Blake2b256Hash,
    logs: Vec<Log>,
) -> SideTrace {
    runtime
        .reset(start_root)
        .await
        .expect("the replay resets to the root the play started from");
    let mut trace = SideTrace::with_capacity(case.deploys.len());
    for (deploy_index, (deploy, log)) in case.deploys.iter().zip(logs).enumerate() {
        runtime
            .rig(log)
            .await
            .expect("the replay rigs the event log of the play");
        let result = runtime
            .evaluate(
                deploy,
                initial_phlo(),
                HashMap::new(),
                deploy_random(deploy_index),
            )
            .await
            .expect("the replay evaluates every deploy of the corpus");
        assert!(
            result.errors.is_empty(),
            "program {} run {run_index}: the replay of deploy {deploy_index} reported errors {:?}",
            case.name,
            result.errors
        );
        runtime
            .check_replay_data()
            .await
            .expect("the replay uses every COMM of the play's event log");
        trace.record_deploy(runtime, result.cost.value).await;
    }
    trace
}

async fn run_once(case: &ProgramCase, run_index: usize) -> RunObservation {
    let directory = tempfile::Builder::new()
        .prefix(&format!("durable-outcome-sets-{}-", case.name))
        .tempdir()
        .expect("a temporary directory under TMPDIR holds the durable store of one run");
    let mut store_manager =
        LmdbDirStoreManager::new(directory.path().to_path_buf(), HashMap::new());
    store_manager
        .select_rspace_backend(RSPACE_PREFIX, RSpaceBackendSelection::Durable)
        .await
        .expect("the store manager selects the durable RSpace backend");
    let stores = store_manager
        .r_space_stores()
        .await
        .expect("the store manager opens the durable RSpace store");
    let (mut play_runtime, mut replay_runtime, _history_repository) =
        create_runtimes(stores, false, &mut Vec::new()).await;
    let start_root = play_runtime.get_root().await;
    let played = play_deploys(&mut play_runtime, case, run_index).await;
    let play = observe_side(&play_runtime, played.trace).await;
    let replayed = replay_deploys(
        &mut replay_runtime,
        case,
        run_index,
        &start_root,
        played.logs,
    )
    .await;
    let replay = observe_side(&replay_runtime, replayed).await;
    assert_durable_store_without_lmdb(case, run_index, directory.path());
    RunObservation {
        play,
        replay,
        comms_per_deploy: played.comms_per_deploy,
        cost_labels: played.cost_labels,
    }
}

fn lmdb_files_under(directory: &Path) -> Vec<PathBuf> {
    let mut pending = vec![directory.to_path_buf()];
    let mut lmdb_files = Vec::new();
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current).expect("a directory of the run lists its entries")
        {
            let entry_path = entry.expect("a directory entry of the run reads").path();
            match (
                entry_path.is_dir(),
                entry_path.file_name().and_then(|name| name.to_str()),
            ) {
                (true, _) => pending.push(entry_path),
                (false, Some(file_name)) if LMDB_FILE_NAMES.contains(&file_name) => {
                    lmdb_files.push(entry_path)
                }
                (false, _) => {}
            }
        }
    }
    lmdb_files
}

fn assert_durable_store_without_lmdb(case: &ProgramCase, run_index: usize, directory: &Path) {
    let durable_directory = directory
        .join(RSPACE_PREFIX)
        .join(DURABLE_RSPACE_DIRECTORY_NAME);
    let durable_entries = std::fs::read_dir(&durable_directory)
        .expect("the store manager created the durable directory of the run")
        .count();
    assert!(
        durable_entries > 0,
        "program {} run {run_index}: the durable directory {} holds no entry after the checkpoints",
        case.name,
        durable_directory.display()
    );
    let lmdb_files = lmdb_files_under(directory);
    assert!(
        lmdb_files.is_empty(),
        "program {} run {run_index}: LMDB files exist under the run's directory: {lmdb_files:?}",
        case.name
    );
    println!(
        "{} run {run_index}: durable store {} holds {durable_entries} entries; no LMDB file under \
         the run's directory",
        case.name,
        durable_directory.display()
    );
}

fn membership(
    case: &ProgramCase,
    written_set: &[Vec<String>],
    side: &str,
    run_index: usize,
    observation: &SideObservation,
) -> usize {
    match written_set
        .iter()
        .position(|member| *member == observation.member)
    {
        Some(member_index) => member_index,
        None => panic!(
            "OS-01 membership failed: program {} ({side} of run {run_index}) ended in {:?}, which \
             is not a member of its written outcome set {:?}",
            case.name, observation.member, written_set
        ),
    }
}

fn assert_replay_matches_play(case: &ProgramCase, run_index: usize, run: &RunObservation) {
    let name = case.name;
    assert_eq!(
        run.replay.member, run.play.member,
        "replay check failed: program {name} run {run_index}: the replay ended in another member \
         than its play"
    );
    assert_eq!(
        run.replay.contents, run.play.contents,
        "replay check failed: program {name} run {run_index}: the replay's contents differ from \
         its play's"
    );
    assert_eq!(
        run.replay.roots, run.play.roots,
        "replay check failed: program {name} run {run_index}: the replay's checkpoint roots differ \
         from its play's"
    );
    assert_eq!(
        run.replay.cost_values, run.play.cost_values,
        "replay check failed: program {name} run {run_index}: the replay's cost values differ \
         from its play's"
    );
    assert!(
        run.play
            .cost_values
            .iter()
            .all(|cost_value| *cost_value > 0),
        "program {name} run {run_index}: a deploy cost nothing, so comparing costs proves \
         nothing: {:?}",
        run.play.cost_values
    );
}

async fn run_program(case: &ProgramCase) -> Vec<RunObservation> {
    let written_set = written_outcome_set(case);
    let mut runs = Vec::with_capacity(RUNS_PER_PROGRAM);
    for run_index in 0..RUNS_PER_PROGRAM {
        let run = run_once(case, run_index).await;
        let play_member = membership(case, &written_set, "play", run_index, &run.play);
        let replay_member = membership(case, &written_set, "replay", run_index, &run.replay);
        println!(
            "{} run {run_index}: play member {play_member}, replay member {replay_member}, roots \
             {:?}, cost values {:?} ({:?}), COMMs per deploy {:?}",
            case.name, run.play.roots, run.play.cost_values, run.cost_labels, run.comms_per_deploy
        );
        println!(
            "{} run {run_index}: member {:?}; contents {:?}",
            case.name, run.play.member, run.play.contents
        );
        assert_replay_matches_play(case, run_index, &run);
        runs.push(run);
    }
    runs
}

fn assert_one_outcome_across_runs(case: &ProgramCase, runs: &[RunObservation]) {
    let (first, _) = runs.split_first().expect("a program runs eight times");
    for (run_index, run) in runs.iter().enumerate() {
        assert_eq!(
            run.play.contents, first.play.contents,
            "OS-02 failed: program {} run {run_index}: the contents differ from run 0's",
            case.name
        );
        assert_eq!(
            run.play.roots, first.play.roots,
            "OS-02 failed: program {} run {run_index}: the checkpoint roots differ from run 0's",
            case.name
        );
    }
    assert_eq!(
        case.outcome_set.len(),
        1,
        "program {} is written with exactly one outcome",
        case.name
    );
}

async fn one_outcome_runs(case: &ProgramCase) -> Vec<RunObservation> {
    let runs = run_program(case).await;
    assert_one_outcome_across_runs(case, &runs);
    runs
}

fn assert_joins_rest_in_two_orders(
    case: &ProgramCase,
    side: &str,
    run_index: usize,
    observation: &SideObservation,
) {
    let described: Vec<String> = observation
        .literal_joins
        .iter()
        .map(|(channels, count)| {
            let printed_channels: Vec<String> = channels.iter().map(printed).collect();
            format!("{count} at [{}]", printed_channels.join(", "))
        })
        .collect();
    let rests_in_two_orders = match observation.literal_joins.as_slice() {
        [(first, 1), (second, 1)] => match (first.as_slice(), second.as_slice()) {
            ([left, right], [reversed_left, reversed_right]) => {
                left == reversed_right && right == reversed_left && left != right
            }
            _ => false,
        },
        _ => false,
    };
    assert!(
        rests_in_two_orders,
        "OS-05 failed: program {} ({side} of run {run_index}): expected two joins, one receive \
         each, resting at one pair of distinct channels in its two orders; found {}",
        case.name,
        described.join("; ")
    );
    println!(
        "OS-05 {} ({side} of run {run_index}): the two joins rest as two receives: {}",
        case.name,
        described.join("; ")
    );
}

async fn assert_join_order_program(case: &ProgramCase) {
    let runs = one_outcome_runs(case).await;
    for (run_index, run) in runs.iter().enumerate() {
        assert_joins_rest_in_two_orders(case, "play", run_index, &run.play);
        assert_joins_rest_in_two_orders(case, "replay", run_index, &run.replay);
    }
}

async fn assert_racy_program(case: &ProgramCase) {
    let runs = run_program(case).await;
    for (run_index, run) in runs.iter().enumerate() {
        assert!(
            run.comms_per_deploy.iter().sum::<usize>() > 0,
            "program {} run {run_index}: the play fired no COMM, so its replay replays nothing",
            case.name
        );
    }
    assert!(
        case.outcome_set.len() > 1,
        "program {} is written with several outcomes",
        case.name
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn single_receive_has_one_outcome_across_eight_runs_and_replay() {
    one_outcome_runs(&SINGLE_RECEIVE).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_has_one_outcome_across_eight_runs_and_replay() { one_outcome_runs(&JOIN).await; }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn persistent_send_has_one_outcome_across_eight_runs_and_replay() {
    one_outcome_runs(&PERSISTENT_SEND).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn peek_has_one_outcome_across_eight_runs_and_replay() { one_outcome_runs(&PEEK).await; }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn guard_has_one_outcome_across_eight_runs_and_replay() { one_outcome_runs(&GUARD).await; }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_d_joins_rest_as_two_receives_in_play_and_replay() {
    assert_join_order_program(&CASE_D).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_a_joins_rest_as_two_receives_in_play_and_replay() {
    assert_join_order_program(&CASE_A).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn case_f_joins_rest_as_two_receives_in_play_and_replay() {
    assert_join_order_program(&CASE_F).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_sends_one_receive_replay_reaches_the_plays_member_root_and_cost() {
    assert_racy_program(&TWO_SENDS_ONE_RECEIVE).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_receives_one_send_replay_reaches_the_plays_member_root_and_cost() {
    assert_racy_program(&TWO_RECEIVES_ONE_SEND).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_race_replay_reaches_the_plays_member_root_and_cost() {
    assert_racy_program(&JOIN_RACE).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eager_matching_case_ends_in_the_eager_outcome_in_every_run() {
    let runs = run_program(&EAGER_MATCHING).await;
    let eager_member = written_member(EAGER_OUTCOME);
    let further_member = written_member(FURTHER_DECLARATIVE_OUTCOME);
    let sides: Vec<(&str, usize, &SideObservation)> = runs
        .iter()
        .enumerate()
        .flat_map(|(run_index, run)| {
            [
                ("play", run_index, &run.play),
                ("replay", run_index, &run.replay),
            ]
        })
        .collect();
    for (side, run_index, observation) in &sides {
        assert_eq!(
            observation.member, eager_member,
            "OS-04 failed: the {side} of eager-matching run {run_index} did not end in the eager \
             outcome"
        );
    }
    let sides_reaching_further_member = sides
        .iter()
        .filter(|(_, _, observation)| observation.member == further_member)
        .count();
    println!(
        "OS-04 eager-matching: the eager member {eager_member:?} was reached by all {} play and \
         replay sides; the further member of the declarative outcome set {further_member:?} was \
         reached by {sides_reaching_further_member}",
        sides.len()
    );
    assert_eq!(
        sides_reaching_further_member, 0,
        "OS-04 failed: a run reached the further member of the declarative outcome set"
    );
    assert_ne!(
        eager_member, further_member,
        "the further declarative member differs from the eager member"
    );
    assert_eq!(
        written_outcome_set(&EAGER_MATCHING),
        vec![eager_member, further_member],
        "the declarative outcome set of the eager-matching case is the eager member and the \
         further member, so it is strictly larger than the eager outcome set"
    );
}
