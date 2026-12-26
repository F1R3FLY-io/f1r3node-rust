use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::{parsing_cost, searches_cost, Cost};
use rholang::rust::interpreter::accounting::has_cost::HasCost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use crypto::rust::hash::blake2b256::Blake2b256;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::reduce::is_elaborated_deployment;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rholang::rust::interpreter::test_utils::scaling_workloads::{
    Cell, Form, Guard, Payload, Shape, Workload,
};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use serde_json::json;
use shared::rust::lock_probe;

const PAYER: [u8; 65] = {
    let mut key = [7u8; 65];
    key[0] = 4;
    key
};

const COSIGNER: [u8; 65] = {
    let mut key = [9u8; 65];
    key[0] = 4;
    key
};

const INSTALLER: [u8; 65] = {
    let mut key = [5u8; 65];
    key[0] = 4;
    key
};

/// The bound of one firing of stored code, set by its installer.
const FIRING_LIMIT: u64 = 1_000_000;

/// Funding that gates every seal whose owner the running envelope did not
/// commit, as the block executor's does, and never runs dry.
struct Committed(Vec<WalletOwner>);

impl Funding for Committed {
    fn gates(&self, record: &SealRecord) -> bool { !self.0.contains(&record.owner) }

    fn limit(&self, _wallet: &WalletOwner) -> RevAmount { RevAmount::MAX }
}

/// One envelope: who signed it and what it commits.
#[derive(Clone)]
struct Envelope {
    deployer: [u8; 65],
    cosigner: Option<[u8; 65]>,
    id: u8,
    phlo_limit: u64,
}

impl Envelope {
    fn measured(form: Form) -> Self {
        Envelope {
            deployer: PAYER,
            cosigner: form.cosigned().then_some(COSIGNER),
            id: 1,
            phlo_limit: 0,
        }
    }

    fn installer() -> Self {
        Envelope {
            deployer: INSTALLER,
            cosigner: None,
            id: 2,
            phlo_limit: FIRING_LIMIT,
        }
    }

    fn owner(key: &[u8; 65]) -> WalletOwner {
        WalletOwner::from_public_key(&PublicKey::from_bytes(key)).expect("an owner")
    }

    /// The wallets this envelope commits: each signer's, and the signers'
    /// joint wallet when it is cosigned.
    fn committed(&self) -> Vec<WalletOwner> {
        let deployer = Self::owner(&self.deployer);
        match &self.cosigner {
            Some(cosigner) => {
                let cosigner = Self::owner(cosigner);
                let joint = WalletOwner::compound(vec![deployer.clone(), cosigner.clone()])
                    .expect("a compound owner");
                vec![deployer, cosigner, joint]
            }
            None => vec![deployer],
        }
    }

    fn env(&self) -> HashMap<String, Par> {
        let id = |key: &[u8; 65]| {
            Par::default().with_unforgeables(vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                    public_key: key.to_vec(),
                })),
            }])
        };
        let mut env = HashMap::from([("rho:system:deployerId".to_string(), id(&self.deployer))]);
        if let Some(cosigner) = &self.cosigner {
            env.insert("rho:system:cosignerId:0".to_string(), id(cosigner));
        }
        env
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Meter {
    Legacy,
    Seals,
    V6,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Play,
    Replay,
}

struct Config {
    workload: Workload,
    width: usize,
    depth: usize,
    threads: usize,
    blocking_threads: usize,
    meter: Meter,
    mode: Mode,
    form: Form,
    free_searches: bool,
    warmup: usize,
    repetitions: usize,
    label: String,
    cell: Option<Cell>,
    csv: bool,
    counts: bool,
    stages: bool,
    reduce_seconds: Option<u64>,
}

fn usage() -> ! {
    eprintln!(
        "usage: bench_par_scaling --workload a1|a2|a3 --width N --depth K --threads P \
         [--meter legacy|seals|v6] [--mode play|replay] [--warmup 3] [--repetitions 10] \
         [--blocking-threads 4] [--label TEXT] \
         [--form one|two-same|two-foreign|compound] [--searches charged|free] \
         [--guard none|true|structural|behavioral|scalar] \
         [--payload number|builtin-term|monoid3|wide31|regex] [--shape distinct|shared] \
         [--csv] [--counts] [--header] [--stages] \
         [--reduce-seconds N]\n\
         A form other than `one` seals its own terms: it takes --workload a1 and a meter \
         other than legacy.\n\
         --searches free runs as the block executor does, which does not charge for \
         searching. It is always in force for --form two-foreign under --meter v6: there \
         play charges a gated firing's searches to the installer, and the search charge \
         that replay adds afterwards has no payer to split by.\n\
         --guard, --payload or --shape selects a cell: --width guarded COMMs, each of one \
         send and one receive, under --meter v6 and --form one. It takes the place of \
         --workload, and --depth is not read.\n\
         --csv prints two rows for each repetition, play and replay. --counts runs the cell \
         once and prints its counters and no time. --header prints the header of the rows \
         and stops. A cell that does not fire is a row with its refusal and no time.\n\
         --stages runs the evaluation as its stages, each timed apart: setup (replay: rig and \
         soft checkpoint), compile (parse and normalize), reduce, after (replay: the search \
         work). The stage columns of --csv are filled only under --stages. The lock columns \
         are filled only in a build with the feature scaling-probes.\n\
         --reduce-seconds N compiles the source once and then, for N seconds, repeats the \
         reduce stage of play on a fresh space each pass, for a sampler. It prints nothing \
         on stdout. On stderr it prints one line for each pass, `pass N FROM TO COMMS`, with \
         the Unix time in milliseconds at which that pass's reduce began and ended, and a \
         last line with the passes, each checked for its COMMs. Setup of a pass is \
         under sampled_setup and its reduce under sampled_reduce."
    );
    std::process::exit(2)
}

fn parse() -> Config {
    let mut config = Config {
        workload: Workload::Antichain,
        width: 32,
        depth: 256,
        threads: 1,
        blocking_threads: 4,
        meter: Meter::V6,
        mode: Mode::Play,
        form: Form::One,
        free_searches: false,
        warmup: 3,
        repetitions: 10,
        label: String::new(),
        cell: None,
        csv: false,
        counts: false,
        stages: false,
        reduce_seconds: None,
    };
    let mut header = false;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--csv" => {
                config.csv = true;
                continue;
            }
            "--counts" => {
                config.counts = true;
                continue;
            }
            "--header" => {
                header = true;
                continue;
            }
            "--stages" => {
                config.stages = true;
                continue;
            }
            _ => {}
        }
        let value = args.next().unwrap_or_else(|| usage());
        let number = || value.parse::<usize>().unwrap_or_else(|_| usage());
        match flag.as_str() {
            "--workload" => config.workload = Workload::parse(&value).unwrap_or_else(|| usage()),
            "--width" => config.width = number(),
            "--depth" => config.depth = number(),
            "--threads" => config.threads = number().max(1),
            "--blocking-threads" => config.blocking_threads = number().max(1),
            "--warmup" => config.warmup = number(),
            "--repetitions" => config.repetitions = number().max(1),
            "--label" => config.label = value.clone(),
            "--form" => config.form = Form::parse(&value).unwrap_or_else(|| usage()),
            "--searches" => {
                config.free_searches = match value.as_str() {
                    "charged" => false,
                    "free" => true,
                    _ => usage(),
                }
            }
            "--meter" => {
                config.meter = match value.as_str() {
                    "legacy" => Meter::Legacy,
                    "seals" => Meter::Seals,
                    "v6" => Meter::V6,
                    _ => usage(),
                }
            }
            "--guard" => {
                config.cell.get_or_insert(FIRST_CELL).guard =
                    Guard::parse(&value).unwrap_or_else(|| usage())
            }
            "--payload" => {
                config.cell.get_or_insert(FIRST_CELL).payload =
                    Payload::parse(&value).unwrap_or_else(|| usage())
            }
            "--shape" => {
                config.cell.get_or_insert(FIRST_CELL).shape =
                    Shape::parse(&value).unwrap_or_else(|| usage())
            }
            "--reduce-seconds" => {
                config.reduce_seconds = Some(value.parse().unwrap_or_else(|_| usage()))
            }
            "--mode" => {
                config.mode = match value.as_str() {
                    "play" => Mode::Play,
                    "replay" => Mode::Replay,
                    _ => usage(),
                }
            }
            _ => usage(),
        }
    }
    if config.form != Form::One
        && (config.workload != Workload::Antichain || config.meter == Meter::Legacy)
    {
        usage()
    }
    if config.form == Form::TwoForeign && config.meter == Meter::V6 {
        config.free_searches = true;
    }
    if config.cell.is_some() && (config.form != Form::One || config.meter != Meter::V6) {
        usage()
    }
    if header {
        println!(
            "{}",
            if config.counts && lock_probe::enabled() {
                COUNTS_LOCKS_HEADER
            } else if config.counts {
                COUNTS_HEADER
            } else {
                CSV_HEADER
            }
        );
        std::process::exit(0)
    }
    if (config.csv || config.counts) && config.cell.is_none() || config.csv && config.counts {
        usage()
    }
    if config.counts {
        config.warmup = 0;
        config.repetitions = 1;
    }
    config
}

const FIRST_CELL: Cell = Cell {
    guard: Guard::None,
    payload: Payload::Number,
    shape: Shape::Distinct,
};

const CSV_HEADER: &str = "guard,payload,shape,threads,mode,comms,wall_s,comm_per_s,\
                          comm_per_s_per_thread,decisions,phlo_per_comm,repetition,commit,note,\
                          setup_wall_s,setup_cpu_s,compile_wall_s,compile_cpu_s,reduce_wall_s,\
                          reduce_cpu_s,after_wall_s,after_cpu_s,cost_state_acq,\
                          cost_state_contended,cost_state_wait_s,cost_log_acq,cost_log_contended,\
                          cost_log_wait_s,comm_ledger_acq,comm_ledger_contended,\
                          comm_ledger_wait_s,event_log_acq,event_log_contended,event_log_wait_s,\
                          replay_data_acq,replay_data_contended,replay_data_wait_s,\
                          parse_wall_s,parse_cpu_s,sort_check_wall_s,sort_check_cpu_s,\
                          elaborate_wall_s,elaborate_cpu_s,normalize_wall_s,normalize_cpu_s,\
                          par_sort_wall_s,par_sort_cpu_s,theory_lookup_wall_s,theory_lookups,\
                          typed_terms,typed_term_bytes,parser_table_builds,\
                          storage_rule_acq,storage_rule_contended,storage_rule_wait_s";

const COUNTS_LOCKS_HEADER: &str = "guard,payload,shape,threads,width,mode,site,acquisitions,\
                                   contended,acquisitions_per_comm";

#[derive(Clone, Copy, Default)]
struct Span {
    wall_ns: u128,
    cpu_ns: u128,
}

#[derive(Clone, Copy, Default)]
struct Stages {
    setup: Span,
    compile: Span,
    reduce: Span,
    after: Span,
    detail: CompileDetail,
}

#[derive(Clone, Copy, Default)]
struct CompileDetail {
    parse: Span,
    sort_check: Span,
    elaborate: Span,
    normalize: Span,
    par_sort: Span,
    lookup_wall_ns: u128,
    lookups: u64,
    typed_terms: u64,
    typed_term_bytes: u64,
    table_builds: u64,
    split: bool,
}

struct Mark {
    started: Instant,
    cpu_ns: u128,
}

impl Mark {
    fn now() -> Self {
        Mark {
            cpu_ns: usage_now().cpu_ns,
            started: Instant::now(),
        }
    }

    fn span(&self) -> Span {
        Span {
            wall_ns: self.started.elapsed().as_nanos(),
            cpu_ns: usage_now().cpu_ns - self.cpu_ns,
        }
    }
}

type Locks = Vec<(&'static str, lock_probe::SiteCounts)>;

fn locks_since(before: &HashMap<&'static str, lock_probe::SiteCounts>) -> Locks {
    lock_probe::snapshot()
        .into_iter()
        .map(|(name, counts)| {
            let base = before.get(name).copied().unwrap_or_default();
            (name, lock_probe::SiteCounts {
                acquisitions: counts.acquisitions - base.acquisitions,
                contended: counts.contended - base.contended,
                wait_ns: counts.wait_ns - base.wait_ns,
            })
        })
        .collect()
}

#[cfg(feature = "f1r3lang-ddl")]
mod split {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Instant;

    use models::rhoapi::{Par, SealOrigin};
    use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
    use models::rust::rholang::sorter::sortable::Sortable;
    use rholang::rust::interpreter::accounting::_cost;
    use rholang::rust::interpreter::accounting::costs::parsing_cost;
    use rholang::rust::interpreter::compiler::compiler::elaboration_of;
    use rholang::rust::interpreter::compiler::exports::ProcVisitInputs;
    use rholang::rust::interpreter::compiler::normalize::normalize_ann_proc;
    use rholang::rust::interpreter::compiler::normalizer::cost_accounting::elaborate;
    use rholang::rust::interpreter::compiler::theory_check::{
        self, InstalledTheories, TheoryContext, TheoryLookup, WhereParts,
    };
    use rholang::rust::interpreter::compiler::sort_check;
    use rholang::rust::interpreter::errors::InterpreterError;
    use rholang::rust::interpreter::f1r3lang_ddl::InstalledTheory;
    use rholang::rust::interpreter::f1r3lang_holes::SortOrder;

    use super::{CompileDetail, Mark};

    #[derive(Default)]
    struct Seen {
        wall_ns: u128,
        lookups: u64,
        terms: u64,
        bytes: u64,
        builds: u64,
    }

    fn images() -> &'static Mutex<HashSet<usize>> {
        static IMAGES: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
        IMAGES.get_or_init(Default::default)
    }

    struct Probed {
        inner: InstalledTheories,
        seen: Arc<Mutex<Seen>>,
    }

    impl Probed {
        fn note(&self, started: Instant, image: Option<&Arc<InstalledTheory>>) {
            let wall_ns = started.elapsed().as_nanos();
            let built = image.is_some_and(|image| {
                images()
                    .lock()
                    .expect("the images seen")
                    .insert(Arc::as_ptr(image) as usize)
            });
            let mut seen = self.seen.lock().expect("the lookups seen");
            seen.wall_ns += wall_ns;
            seen.lookups += 1;
            seen.builds += built as u64;
        }
    }

    impl TheoryLookup for Probed {
        fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
            let started = Instant::now();
            let found = self.inner.theory(name);
            self.note(started, found.as_ref().ok().and_then(Option::as_ref));
            found
        }

        fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
            let started = Instant::now();
            let found = self.inner.sort_order(name);
            self.note(started, None);
            found
        }

        fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
            let started = Instant::now();
            let found = self.inner.where_parts(name);
            self.note(
                started,
                found
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|parts| &parts.parser),
            );
            found
        }
    }

    pub fn compile(
        lookup: Option<InstalledTheories>,
        cost: _cost,
        source: &str,
        env: HashMap<String, Par>,
        origin: Option<SealOrigin>,
        detail: &mut CompileDetail,
    ) -> Result<Par, InterpreterError> {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let context = lookup.map(|inner| {
            let lookup: Arc<dyn TheoryLookup> = Arc::new(Probed {
                inner,
                seen: seen.clone(),
            });
            let counted = seen.clone();
            TheoryContext {
                lookup,
                charge: Arc::new(move |body: &str| {
                    let mut seen = counted.lock().expect("the terms seen");
                    seen.terms += 1;
                    seen.bytes += body.len() as u64;
                    drop(seen);
                    cost.charge(parsing_cost(body))
                }),
                allowance_per_byte: theory_check::CONVERSION_ALLOWANCE_PER_BYTE,
            }
        });
        let elaboration = match origin {
            Some(origin) => {
                let deployer = env.get("rho:system:deployerId").cloned().ok_or_else(|| {
                    InterpreterError::NormalizerError(
                        "elaboration needs the deployer's identity in the normalizer environment"
                            .to_string(),
                    )
                })?;
                Some(elaboration_of(origin, deployer, true))
            }
            None => None,
        };
        let compiled = theory_check::within(context, || {
            elaborate::within(elaboration, || {
                let mark = Mark::now();
                let parser = rholang_parser::RholangParser::new();
                let parsed = parser.parse(source);
                detail.parse = mark.span();
                let procs = match parsed {
                    validated::Validated::Good(procs) => procs,
                    validated::Validated::Fail(failures) => {
                        return Err(InterpreterError::ParserError(format!(
                            "Parse failed: {} failures",
                            failures.len()
                        )))
                    }
                };
                if procs.len() != 1 {
                    return Err(InterpreterError::ParserError(format!(
                        "Expected single process, got {}",
                        procs.len()
                    )));
                }
                let proc = procs.into_iter().next().expect("one process");
                let mark = Mark::now();
                let notes = sort_check::check_noting(&proc);
                detail.sort_check = mark.span();
                let notes = notes?;
                let mark = Mark::now();
                let proc = if elaborate::current().is_some_and(|e| e.pass) {
                    elaborate::elaborate(proc, &parser)?
                } else {
                    proc
                };
                detail.elaborate = mark.span();
                sort_check::with_notes(notes, true, || {
                    theory_check::with_source(source, || {
                        let mark = Mark::now();
                        let normalized = theory_check::reading_ahead(&parser, &proc, || {
                            normalize_ann_proc(&proc, ProcVisitInputs::new(), &env, &parser)
                        });
                        detail.normalize = mark.span();
                        let normalized = normalized?;
                        if normalized.free_map.count() > 0 {
                            return Err(InterpreterError::NormalizerError(
                                "the term has free variables, wildcards or connectives at the \
                                 top level"
                                    .to_string(),
                            ));
                        }
                        let mark = Mark::now();
                        let sorted = ParSortMatcher::sort_match(&normalized.par).term;
                        detail.par_sort = mark.span();
                        Ok(sorted)
                    })
                })
            })
        });
        let seen = seen.lock().expect("the lookups seen");
        detail.lookup_wall_ns = seen.wall_ns;
        detail.lookups = seen.lookups;
        detail.typed_terms = seen.terms;
        detail.typed_term_bytes = seen.bytes;
        detail.table_builds = seen.builds;
        detail.split = true;
        compiled
    }
}

async fn compiled(
    runtime: &RhoRuntimeImpl,
    source: &str,
    env: HashMap<String, Par>,
    detail: Option<&mut CompileDetail>,
) -> Result<Par, InterpreterError> {
    let elaboration = if runtime.reducer.take_elaboration() {
        runtime.reducer.elaboration_origin().await
    } else {
        None
    };
    runtime.cost.set(Cost::unsafe_max());
    runtime.cost.charge(parsing_cost(source))?;
    #[cfg(feature = "f1r3lang-ddl")]
    if let Some(detail) = detail {
        use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
        use rholang::rust::interpreter::compiler::theory_check::InstalledTheories;
        let lookup = runtime
            .reducer
            .space
            .hot_store()
            .map(|store| InstalledTheories(HotStoreCells(store)));
        let parsed = split::compile(
            lookup,
            runtime.cost.clone(),
            source,
            env,
            elaboration.clone(),
            detail,
        )?;
        if let Some(origin) = &elaboration {
            if !is_elaborated_deployment(&parsed, origin) {
                return Err(InterpreterError::ReduceError(
                    "a user deployment reaches the reducer only in its elaborated form"
                        .to_string(),
                ));
            }
        }
        return Ok(parsed);
    }
    #[cfg(not(feature = "f1r3lang-ddl"))]
    let _ = detail;
    let compile = || match elaboration.clone() {
        Some(origin) => Compiler::source_to_adt_elaborated(source, env, origin),
        None => Compiler::source_to_adt_with_normalizer_env(source, env),
    };
    #[cfg(feature = "f1r3lang-ddl")]
    let compiled = {
        use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
        use rholang::rust::interpreter::compiler::theory_check::{
            self, InstalledTheories, TheoryContext, TheoryLookup,
        };
        let context = runtime.reducer.space.hot_store().map(|store| {
            let cost = runtime.cost.clone();
            let lookup: Arc<dyn TheoryLookup> = Arc::new(InstalledTheories(HotStoreCells(store)));
            TheoryContext {
                lookup,
                charge: Arc::new(move |body: &str| cost.charge(parsing_cost(body))),
                allowance_per_byte: theory_check::CONVERSION_ALLOWANCE_PER_BYTE,
            }
        });
        theory_check::within(context, compile)
    };
    #[cfg(not(feature = "f1r3lang-ddl"))]
    let compiled = compile();
    let parsed = compiled?;
    if let Some(origin) = &elaboration {
        if !is_elaborated_deployment(&parsed, origin) {
            return Err(InterpreterError::ReduceError(
                "a user deployment reaches the reducer only in its elaborated form".to_string(),
            ));
        }
    }
    Ok(parsed)
}

#[cfg(feature = "f1r3lang-ddl")]
async fn same_compile(
    runtime: &RhoRuntimeImpl,
    source: &str,
    env: HashMap<String, Par>,
) -> Result<(), String> {
    use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
    use rholang::rust::interpreter::compiler::theory_check::{
        self, InstalledTheories, TheoryContext, TheoryLookup,
    };
    let origin = runtime.reducer.elaboration_origin().await;
    let lookup = || {
        runtime
            .reducer
            .space
            .hot_store()
            .map(|store| InstalledTheories(HotStoreCells(store)))
    };
    let by_stages = split::compile(
        lookup(),
        runtime.cost.clone(),
        source,
        env.clone(),
        origin.clone(),
        &mut CompileDetail::default(),
    )
    .map_err(|error| format!("the split compile failed: {error}"))?;
    let context = lookup().map(|inner| {
        let cost = runtime.cost.clone();
        let lookup: Arc<dyn TheoryLookup> = Arc::new(inner);
        TheoryContext {
            lookup,
            charge: Arc::new(move |body: &str| cost.charge(parsing_cost(body))),
            allowance_per_byte: theory_check::CONVERSION_ALLOWANCE_PER_BYTE,
        }
    });
    let whole = theory_check::within(context, || match origin {
        Some(origin) => Compiler::source_to_adt_elaborated(source, env, origin),
        None => Compiler::source_to_adt_with_normalizer_env(source, env),
    })
    .map_err(|error| format!("the compiler failed: {error}"))?;
    if by_stages == whole {
        Ok(())
    } else {
        Err("the split compile and the compiler give different terms".to_string())
    }
}

async fn staged(
    runtime: &RhoRuntimeImpl,
    source: &str,
    env: HashMap<String, Par>,
    rand: Blake2b512Random,
    stages: &mut Stages,
) -> Result<EvaluateResult, InterpreterError> {
    let initial = Cost::unsafe_max();
    let mark = Mark::now();
    let compiled = compiled(runtime, source, env, Some(&mut stages.detail)).await;
    stages.compile = mark.span();
    let parsed = compiled?;
    let mark = Mark::now();
    let reduced = runtime.reducer.inj(parsed, rand).await;
    stages.reduce = mark.span();
    reduced?;
    let mark = Mark::now();
    let charged = initial - runtime.cost.get();
    let cost = Cost::create(
        charged.value.saturating_sub(runtime.cost.credits()),
        charged.operation,
    );
    stages.after = mark.span();
    Ok(EvaluateResult {
        cost,
        errors: Vec::new(),
        mergeable: HashMap::new(),
    })
}

#[inline(never)]
async fn sampled_reduce(
    runtime: &RhoRuntimeImpl,
    parsed: Par,
    rand: Blake2b512Random,
) -> Result<(), InterpreterError> {
    runtime.reducer.inj(parsed, rand).await
}

#[inline(never)]
async fn sampled_setup(
    config: &Config,
    install_source: Option<&str>,
    envelope: &Envelope,
) -> Result<RhoRuntimeImpl, String> {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("a store");
    let (mut play, mut replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    if let Some(install_source) = install_source {
        install(&mut play, &mut replay, config.meter, install_source).await?;
    }
    arm(&play, config.meter, false, envelope).await;
    play.cost.comm_ledger().reset();
    Ok(play)
}

fn unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or(0)
}

async fn reduce_loop(
    config: &Config,
    install_source: Option<&str>,
    source: &str,
    seconds: u64,
) -> Result<u64, String> {
    let rand = Blake2b512Random::create_from_bytes(&[11; 32]);
    let envelope = Envelope::measured(config.form);
    let env = match config.meter {
        Meter::Legacy => HashMap::new(),
        Meter::Seals | Meter::V6 => envelope.env(),
    };
    let expected = match (&config.cell, config.form) {
        (Some(cell), _) => cell.expected_comms(config.width),
        (None, Form::One) => config.workload.expected_comms(config.width, config.depth),
        (None, form) => form.expected_comms(config.width, config.depth),
    };
    let mut parsed: Option<Par> = None;
    let mut passes = 0u64;
    let started = Instant::now();
    loop {
        let mut play = sampled_setup(config, install_source, &envelope).await?;
        let term = match &parsed {
            Some(term) => {
                play.reducer.take_elaboration();
                play.cost.set(Cost::unsafe_max());
                term.clone()
            }
            None => {
                let term = compiled(&play, source, env.clone(), None)
                    .await
                    .map_err(|error| format!("compile failed: {error}"))?;
                parsed = Some(term.clone());
                term
            }
        };
        let reduce_from = unix_ms();
        sampled_reduce(&play, term, rand.clone())
            .await
            .map_err(|error| format!("reduce failed: {error}"))?;
        let reduce_to = unix_ms();
        let comms = play
            .take_event_log()
            .await
            .iter()
            .filter(|event| matches!(event, Event::Comm(_)))
            .count() as u64;
        if comms != expected {
            return Err(format!(
                "pass {passes}: {comms} COMMs, expected {expected}"
            ));
        }
        passes += 1;
        eprintln!("pass {passes} {reduce_from} {reduce_to} {comms}");
        if started.elapsed().as_secs() >= seconds {
            return Ok(passes);
        }
    }
}

const COUNTS_HEADER: &str = "guard,payload,shape,threads,width,measurable,comms,decisions,events,\
                             phlo,phlo_per_comm,cells,surfaces,work_phlo,note,event_log_hash,\
                             ledger_hash";

fn quoted(note: &str) -> String {
    if note.is_empty() {
        return String::new();
    }
    let flat: String = note
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    format!("\"{}\"", flat.replace('"', "\"\""))
}

fn csv_rows(config: &Config, cell: &Cell, repetition: usize, run: Result<&Measured, &str>) {
    let commit = option_env!("SCALING_COMMIT").unwrap_or("");
    for mode in ["play", "replay"] {
        let lead = format!(
            "{},{},{},{},{mode}",
            cell.guard.id(),
            cell.payload.id(),
            cell.shape.id(),
            config.threads
        );
        match run {
            Ok(measured) => {
                let wall_ns = if mode == "play" {
                    measured.play_wall_ns
                } else {
                    measured.replay_wall_ns
                };
                let seconds = wall_ns as f64 / 1e9;
                let rate = measured.comms as f64 / seconds;
                let (stages, locks) = if mode == "play" {
                    (&measured.play_stages, &measured.play_locks)
                } else {
                    (&measured.replay_stages, &measured.replay_locks)
                };
                let spans = [stages.setup, stages.compile, stages.reduce, stages.after]
                    .iter()
                    .map(|span| {
                        if config.stages {
                            format!(",{},{}", span.wall_ns as f64 / 1e9, span.cpu_ns as f64 / 1e9)
                        } else {
                            ",,".to_string()
                        }
                    })
                    .collect::<String>();
                let site = |(_, name): &(lock_probe::Site, &str)| {
                    match locks.iter().find(|(site, _)| site == name) {
                        Some((_, counts)) => format!(
                            ",{},{},{}",
                            counts.acquisitions,
                            counts.contended,
                            counts.wait_ns as f64 / 1e9
                        ),
                        None => ",,,".to_string(),
                    }
                };
                let sites = lock_probe::SITES[..5].iter().map(site).collect::<String>();
                let later_sites = lock_probe::SITES[5..].iter().map(site).collect::<String>();
                let detail = &stages.detail;
                let detail = if config.stages && detail.split {
                    let spans = [
                        detail.parse,
                        detail.sort_check,
                        detail.elaborate,
                        detail.normalize,
                        detail.par_sort,
                    ]
                    .iter()
                    .map(|span| {
                        format!(",{},{}", span.wall_ns as f64 / 1e9, span.cpu_ns as f64 / 1e9)
                    })
                    .collect::<String>();
                    format!(
                        "{spans},{},{},{},{},{}",
                        detail.lookup_wall_ns as f64 / 1e9,
                        detail.lookups,
                        detail.typed_terms,
                        detail.typed_term_bytes,
                        detail.table_builds
                    )
                } else {
                    ",".repeat(15)
                };
                println!(
                    "{lead},{},{seconds},{rate},{},{},{},{repetition},{commit},\
                     {spans}{sites}{detail}{later_sites}",
                    measured.comms,
                    rate / config.threads as f64,
                    measured.decisions,
                    measured.phlo as f64 / measured.comms.max(1) as f64,
                );
            }
            Err(note) => println!("{lead},,,,,,,,{commit},{}", quoted(note)),
        }
    }
}

fn counts_locks(config: &Config, cell: &Cell, measured: &Measured) {
    for (mode, locks) in [
        ("play", &measured.play_locks),
        ("replay", &measured.replay_locks),
    ] {
        for (site, counts) in locks {
            println!(
                "{},{},{},{},{},{mode},{site},{},{},{}",
                cell.guard.id(),
                cell.payload.id(),
                cell.shape.id(),
                config.threads,
                config.width,
                counts.acquisitions,
                counts.contended,
                counts.acquisitions as f64 / measured.comms.max(1) as f64,
            );
        }
    }
}

fn counts_row(config: &Config, cell: &Cell, run: Result<&Measured, &str>) {
    let lead = format!(
        "{},{},{},{},{}",
        cell.guard.id(),
        cell.payload.id(),
        cell.shape.id(),
        config.threads,
        config.width
    );
    match run {
        Ok(measured) => println!(
            "{lead},{},{},{},{},{},{},{},{},{},{},{},{}",
            if measured.invalid.is_none() {
                "yes"
            } else {
                "no"
            },
            measured.comms,
            measured.decisions,
            measured.events,
            measured.phlo,
            measured.phlo as f64 / measured.comms.max(1) as f64,
            measured.tally.cells,
            measured.tally.surfaces,
            measured.tally.work_phlo,
            quoted(measured.invalid.as_deref().unwrap_or("")),
            hex::encode(measured.log_hash),
            hex::encode(measured.tally.hash),
        ),
        Err(note) => println!("{lead},no,,,,,,,,,{},,", quoted(note)),
    }
}

async fn arm(runtime: &RhoRuntimeImpl, meter: Meter, replay: bool, envelope: &Envelope) {
    if meter == Meter::Legacy {
        return;
    }
    runtime.set_seal_records(true);
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&envelope.deployer),
            deploy_id: vec![envelope.id; 32],
            cosigners: envelope
                .cosigner
                .iter()
                .map(|key| PublicKey::from_bytes(key))
                .collect(),
            phlo_price: 1,
            phlo_limit: envelope.phlo_limit,
        })
        .await;
    if meter == Meter::Seals {
        return;
    }
    let funding: Arc<dyn Funding> = Arc::new(Committed(envelope.committed()));
    runtime.set_funding(Some(if replay {
        MembraneMeter::replay(funding)
    } else {
        MembraneMeter::play(funding)
    }));
    runtime.cost.charge_storage_left_in_space();
}

/// What the ledger counted for one run: its surfaces, their cells and the
/// phlo of work charged to them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Tally {
    surfaces: usize,
    cells: u64,
    work_phlo: u64,
    hash: [u8; 32],
}

fn hashed(bytes: Vec<u8>) -> [u8; 32] {
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&Blake2b256::hash(bytes));
    hash
}

fn log_hash(log: &[Event]) -> [u8; 32] {
    let mut each: Vec<[u8; 32]> = log
        .iter()
        .map(|event| hashed(format!("{event:?}").into_bytes()))
        .collect();
    each.sort_unstable();
    hashed(each.concat())
}

fn take_tally(runtime: &RhoRuntimeImpl) -> Tally {
    let ledger = runtime.cost.comm_ledger();
    let surfaces = ledger.take_surfaces();
    let work = ledger.take_work();
    Tally {
        surfaces: surfaces.len(),
        cells: surfaces.values().sum(),
        work_phlo: work.values().sum(),
        hash: hashed(format!("{surfaces:?}{work:?}").into_bytes()),
    }
}

/// Evaluates the term the measured run depends on, under the installer's
/// envelope, on the play runtime and then, from its log, on the replay one.
async fn install(
    play: &mut RhoRuntimeImpl,
    replay: &mut RhoRuntimeImpl,
    meter: Meter,
    source: &str,
) -> Result<(), String> {
    let envelope = Envelope::installer();
    let rand = Blake2b512Random::create_from_bytes(&[13; 32]);
    arm(play, meter, false, &envelope).await;
    let played = play
        .evaluate(source, Cost::unsafe_max(), envelope.env(), rand.clone())
        .await
        .map_err(|error| format!("install failed: {error:?}"))?;
    if !played.errors.is_empty() {
        return Err(format!("install errors: {:?}", played.errors));
    }
    let log = play.take_event_log().await;
    arm(replay, meter, true, &envelope).await;
    replay
        .rig(log)
        .await
        .map_err(|error| format!("install rig failed: {error:?}"))?;
    let replayed = replay
        .evaluate(source, Cost::unsafe_max(), envelope.env(), rand)
        .await
        .map_err(|error| format!("install replay failed: {error:?}"))?;
    if !replayed.errors.is_empty() {
        return Err(format!("install replay errors: {:?}", replayed.errors));
    }
    replay
        .check_replay_data()
        .await
        .map_err(|error| format!("install replay left events: {error:?}"))?;
    play.cost.comm_ledger().reset();
    replay.cost.comm_ledger().reset();
    Ok(())
}

struct Usage {
    cpu_ns: u128,
    voluntary: i64,
    involuntary: i64,
}

fn usage_now() -> Usage {
    let mut raw: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut raw) };
    let time = |t: libc::timeval| t.tv_sec as u128 * 1_000_000_000 + t.tv_usec as u128 * 1_000;
    Usage {
        cpu_ns: time(raw.ru_utime) + time(raw.ru_stime),
        voluntary: raw.ru_nvcsw,
        involuntary: raw.ru_nivcsw,
    }
}

fn probes() -> HashMap<&'static str, lock_probe::SiteCounts> {
    lock_probe::snapshot().into_iter().collect()
}

struct Measured {
    wall_ns: u128,
    cpu_ns: u128,
    voluntary: i64,
    involuntary: i64,
    comms: u64,
    decisions: u64,
    log_hash: [u8; 32],
    play_wall_ns: u128,
    replay_wall_ns: u128,
    play_stages: Stages,
    replay_stages: Stages,
    play_locks: Locks,
    replay_locks: Locks,
    events: usize,
    phlo: i64,
    tally: Tally,
    replay_eval_ns: u128,
    locks: serde_json::Value,
    invalid: Option<String>,
}

async fn one(config: &Config, install_source: Option<&str>, source: &str) -> Measured {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("a store");
    let (mut play, mut replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let rand = Blake2b512Random::create_from_bytes(&[11; 32]);
    let envelope = Envelope::measured(config.form);
    let env = match config.meter {
        Meter::Legacy => HashMap::new(),
        Meter::Seals | Meter::V6 => envelope.env(),
    };
    let mut invalid = None;
    if let Some(install_source) = install_source {
        invalid = install(&mut play, &mut replay, config.meter, install_source)
            .await
            .err();
    }
    arm(&play, config.meter, false, &envelope).await;
    arm(&replay, config.meter, true, &envelope).await;
    play.cost.comm_ledger().reset();
    replay.cost.comm_ledger().reset();
    let _free_searches = config
        .free_searches
        .then(|| (play.cost.free_searches(), replay.cost.free_searches()));

    let timed_replay = config.mode == Mode::Replay;
    let before_locks = probes();
    let before = usage_now();
    let started = Instant::now();
    let mut play_stages = Stages::default();
    let mut replay_stages = Stages::default();
    let played = if config.stages {
        staged(&play, source, env.clone(), rand.clone(), &mut play_stages).await
    } else {
        play.evaluate(source, Cost::unsafe_max(), env.clone(), rand.clone())
            .await
    };
    let mut wall_ns = started.elapsed().as_nanos();
    let play_wall_ns = wall_ns;
    let play_locks = locks_since(&before_locks);
    let mut replay_locks = Locks::new();
    let mut replay_wall_ns = 0u128;
    let mut after = usage_now();
    let mut after_locks = probes();
    let mut phlo = 0;
    match &played {
        Ok(result) if result.errors.is_empty() => phlo = result.cost.value,
        Ok(result) if config.cell.is_some() => {
            invalid = Some(format!(
                "play errors: {}",
                result
                    .errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            ))
        }
        Ok(result) => invalid = Some(format!("play errors: {:?}", result.errors)),
        Err(error) => invalid = Some(format!("play failed: {error:?}")),
    }
    let log = play.take_event_log().await;
    let events = log.len();
    let comms = log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count() as u64;
    let log_hash = log_hash(&log);
    let decisions = log
        .iter()
        .map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => produce.guard_charges.len(),
            Event::IoEvent(IOEvent::Consume(consume)) => consume.guard_charges.len(),
            _ => 0,
        })
        .sum::<usize>() as u64;
    let tally = take_tally(&play);
    let expected = match (&config.cell, config.form) {
        (Some(cell), _) => cell.expected_comms(config.width),
        (None, Form::One) => config.workload.expected_comms(config.width, config.depth),
        (None, form) => form.expected_comms(config.width, config.depth),
    };
    if invalid.is_none() && comms != expected {
        invalid = Some(format!("{comms} COMMs, expected {expected}"));
    }
    if let (None, Some(cell)) = (&invalid, &config.cell) {
        let (least, most) = cell.expected_decisions(config.width);
        if decisions < least || decisions > most {
            invalid = Some(format!(
                "the guard was decided {decisions} times, expected {least} to {most}"
            ));
        }
    }
    // The ledger counts cells only where seals are recorded.
    let expected_cells = match (config.meter, config.workload, &config.cell) {
        (_, _, Some(cell)) => Some(cell.expected_comms(config.width)),
        (Meter::Legacy, _, None) => None,
        (_, Workload::Antichain, None) => {
            Some(config.form.expected_cells(config.width, config.depth))
        }
        _ => None,
    };
    if let (None, Some(cells)) = (&invalid, expected_cells) {
        if tally.cells != cells {
            invalid = Some(format!("{} cells, expected {cells}", tally.cells));
        }
    }

    let mut before = before;
    let mut before_locks = before_locks;
    let mut replay_eval_ns = 0u128;
    if invalid.is_none() {
        let replay_before_locks = probes();
        let replay_before = usage_now();
        let replay_started = Instant::now();
        let term_log = 0..log.len();
        let setup = Mark::now();
        if let Err(error) = replay.rig(log).await {
            invalid = Some(format!("rig failed: {error:?}"));
        } else {
            let pre_state = replay.create_soft_checkpoint().await;
            replay_stages.setup = setup.span();
            let eval_started = Instant::now();
            let mut replayed = if config.stages {
                staged(&replay, source, env.clone(), rand, &mut replay_stages).await
            } else {
                replay.evaluate(source, Cost::unsafe_max(), env.clone(), rand).await
            };
            replay_eval_ns = eval_started.elapsed().as_nanos();
            let search = Mark::now();
            if let Ok(result) = &mut replayed {
                if result.pays_for_search() && !config.free_searches {
                    match replay.search_work(&pre_state, term_log).await {
                        Ok(work) => result.charge_search(
                            searches_cost(&work),
                            i64::MAX,
                            replay.cost().credits(),
                        ),
                        Err(error) => invalid = Some(format!("search work failed: {error:?}")),
                    }
                }
            }
            let search = search.span();
            replay_stages.after.wall_ns += search.wall_ns;
            replay_stages.after.cpu_ns += search.cpu_ns;
            let replay_wall = replay_started.elapsed().as_nanos();
            replay_wall_ns = replay_wall;
            replay_locks = locks_since(&replay_before_locks);
            let replay_after = usage_now();
            let replay_after_locks = probes();
            match &replayed {
                Ok(result) if !result.errors.is_empty() => {
                    invalid = Some(format!("replay errors: {:?}", result.errors))
                }
                Ok(result) if result.cost.value != phlo => {
                    invalid = Some(format!(
                        "replay cost {} differs from play cost {phlo}",
                        result.cost.value
                    ))
                }
                Err(error) => invalid = Some(format!("replay failed: {error:?}")),
                Ok(_) => {}
            }
            if invalid.is_none() {
                if let Err(error) = replay.check_replay_data().await {
                    invalid = Some(format!("replay left events: {error:?}"));
                }
            }
            // Replay's ledger lacks the search charge that is added afterwards,
            // so the work it counted is compared only when searches are free.
            let mut replay_tally = take_tally(&replay);
            replay_tally.hash = tally.hash;
            if !config.free_searches {
                replay_tally.work_phlo = tally.work_phlo;
            }
            if invalid.is_none() && replay_tally != tally {
                invalid = Some(format!(
                    "replay tally {replay_tally:?} differs from play tally {tally:?}"
                ));
            }
            if timed_replay {
                wall_ns = replay_wall;
                before = replay_before;
                after = replay_after;
                before_locks = replay_before_locks;
                after_locks = replay_after_locks;
            }
        }
    }

    let locks: serde_json::Map<String, serde_json::Value> = after_locks
        .iter()
        .map(|(name, counts)| {
            let base = before_locks.get(name).copied().unwrap_or_default();
            (
                name.to_string(),
                json!({
                    "acquisitions": counts.acquisitions - base.acquisitions,
                    "contended": counts.contended - base.contended,
                    "wait_ns": counts.wait_ns - base.wait_ns,
                }),
            )
        })
        .collect();

    #[cfg(feature = "f1r3lang-ddl")]
    if config.stages && invalid.is_none() {
        invalid = same_compile(&play, source, env).await.err();
    }

    Measured {
        wall_ns,
        cpu_ns: after.cpu_ns - before.cpu_ns,
        voluntary: after.voluntary - before.voluntary,
        involuntary: after.involuntary - before.involuntary,
        comms,
        decisions,
        log_hash,
        play_wall_ns,
        replay_wall_ns,
        play_stages,
        replay_stages,
        play_locks,
        replay_locks,
        events,
        phlo,
        tally,
        replay_eval_ns,
        locks: serde_json::Value::Object(locks),
        invalid,
    }
}

#[cfg(feature = "bench-mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let config = parse();
    #[cfg(feature = "f1r3lang-ddl")]
    {
        use rholang::rust::interpreter::compiler::threads;
        assert!(
            threads::set_pool_threads(config.threads),
            "the compile pool was made before its size was set"
        );
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.threads)
        .max_blocking_threads(config.blocking_threads)
        .enable_all()
        .build()
        .expect("a runtime");
    let affinity = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    if let Some(cell) = &config.cell {
        if let Some(note) = cell.unwritable() {
            if config.counts {
                counts_row(&config, cell, Err(note));
            } else if config.csv {
                csv_rows(&config, cell, 0, Err(note));
            } else {
                println!(
                    "{}",
                    json!({
                        "layer": "L1",
                        "guard": cell.guard.id(),
                        "payload": cell.payload.id(),
                        "shape": cell.shape.id(),
                        "valid": false,
                        "invalid": note,
                    })
                );
            }
            return;
        }
    }
    let (install_source, source) = match (&config.cell, config.form) {
        (Some(cell), _) => {
            let sources = cell.sources(config.width);
            (sources.install, sources.run)
        }
        (None, Form::One) => (None, config.workload.source(config.width, config.depth)),
        (None, form) => {
            let sources = form.sources(config.width, config.depth);
            (sources.install, sources.run)
        }
    };
    if let Some(seconds) = config.reduce_seconds {
        let looped = runtime.block_on(async {
            tokio::spawn({
                let source = source.clone();
                let install_source = install_source.clone();
                let config = config_copy(&config);
                async move {
                    reduce_loop(&config, install_source.as_deref(), &source, seconds).await
                }
            })
            .await
            .expect("the reduce loop")
        });
        match looped {
            Ok(passes) => eprintln!("reduce passes: {passes}, each valid"),
            Err(note) => {
                eprintln!("not measurable: {note}");
                std::process::exit(1)
            }
        }
        return;
    }
    runtime.block_on(async {
        for repetition in 0..config.warmup + config.repetitions {
            let measured = tokio::spawn({
                let source = source.clone();
                let install_source = install_source.clone();
                let config = Config {
                    label: config.label.clone(),
                    ..config_copy(&config)
                };
                async move { one(&config, install_source.as_deref(), &source).await }
            })
            .await
            .expect("a repetition");
            if let Some(cell) = &config.cell {
                if config.counts {
                    if lock_probe::enabled() && measured.invalid.is_none() {
                        counts_locks(&config, cell, &measured);
                    } else {
                        counts_row(&config, cell, Ok(&measured));
                    }
                    continue;
                }
                if config.csv {
                    if let Some(note) = &measured.invalid {
                        csv_rows(&config, cell, 0, Err(note));
                        break;
                    }
                    if repetition >= config.warmup {
                        csv_rows(&config, cell, repetition - config.warmup, Ok(&measured));
                    }
                    continue;
                }
            }
            if repetition < config.warmup {
                continue;
            }
            let seconds = measured.wall_ns as f64 / 1e9;
            println!(
                "{}",
                json!({
                    "layer": "L1",
                    "label": config.label,
                    "commit": option_env!("SCALING_COMMIT").unwrap_or(""),
                    "workload": config.workload.id(),
                    "form": config.form.id(),
                    "searches": if config.free_searches { "free" } else { "charged" },
                    "guard": config.cell.map(|cell| cell.guard.id()),
                    "payload": config.cell.map(|cell| cell.payload.id()),
                    "shape": config.cell.map(|cell| cell.shape.id()),
                    "decisions": measured.decisions,
                    "event_log_hash": hex::encode(measured.log_hash),
                    "ledger_hash": hex::encode(measured.tally.hash),
                    "width": config.width,
                    "depth": config.depth,
                    "meter": match config.meter {
                        Meter::Legacy => "legacy",
                        Meter::Seals => "seals",
                        Meter::V6 => "v6",
                    },
                    "mode": if config.mode == Mode::Replay { "replay" } else { "play" },
                    "processors": config.threads,
                    "affinity": affinity,
                    "blocking_threads": config.blocking_threads,
                    "repetition": repetition - config.warmup,
                    "wall_ns": measured.wall_ns as u64,
                    "cpu_ns": measured.cpu_ns as u64,
                    "cpu_use": measured.cpu_ns as f64
                        / (measured.wall_ns as f64 * config.threads as f64),
                    "voluntary_switches": measured.voluntary,
                    "involuntary_switches": measured.involuntary,
                    "comms": measured.comms,
                    "events": measured.events,
                    "phlo": measured.phlo,
                    "surfaces": measured.tally.surfaces,
                    "cells": measured.tally.cells,
                    "work_phlo": measured.tally.work_phlo,
                    "replay_eval_ns": measured.replay_eval_ns as u64,
                    "comms_per_second": measured.comms as f64 / seconds,
                    "events_per_second": measured.events as f64 / seconds,
                    "probes": lock_probe::enabled(),
                    "locks": measured.locks,
                    "valid": measured.invalid.is_none(),
                    "invalid": measured.invalid,
                })
            );
        }
    });
}

fn config_copy(config: &Config) -> Config {
    Config {
        workload: config.workload,
        width: config.width,
        depth: config.depth,
        threads: config.threads,
        blocking_threads: config.blocking_threads,
        meter: config.meter,
        mode: config.mode,
        form: config.form,
        free_searches: config.free_searches,
        warmup: config.warmup,
        repetitions: config.repetitions,
        label: String::new(),
        cell: config.cell,
        csv: config.csv,
        counts: config.counts,
        stages: config.stages,
        reduce_seconds: config.reduce_seconds,
    }
}
