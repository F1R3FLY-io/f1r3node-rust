use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::registry::DEFAULT_PUBLIC_KEY_LENGTH;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::{searches_cost, Cost};
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rholang::rust::interpreter::test_utils::scaling_workloads::Workload;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::Event;
use serde_json::json;
use shared::rust::lock_probe;

const PAYER: [u8; DEFAULT_PUBLIC_KEY_LENGTH] = {
    let mut key = [7u8; DEFAULT_PUBLIC_KEY_LENGTH];
    key[0] = 4;
    key
};

struct Committed;

impl Funding for Committed {
    fn gates(&self, _record: &SealRecord) -> bool { false }

    fn limit(&self, _wallet: &WalletOwner) -> RevAmount { RevAmount::MAX }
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
    warmup: usize,
    repetitions: usize,
    label: String,
}

fn usage() -> ! {
    eprintln!(
        "usage: bench_par_scaling --workload a1|a2|a3 --width N --depth K --threads P \
         [--meter legacy|seals|v6] [--mode play|replay] [--warmup 3] [--repetitions 10] \
         [--blocking-threads 4] [--label TEXT]"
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
        warmup: 3,
        repetitions: 10,
        label: String::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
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
            "--meter" => {
                config.meter = match value.as_str() {
                    "legacy" => Meter::Legacy,
                    "seals" => Meter::Seals,
                    "v6" => Meter::V6,
                    _ => usage(),
                }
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
    config
}

fn deployer_env() -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: PAYER.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn arm(runtime: &RhoRuntimeImpl, meter: Meter, replay: bool) {
    if meter == Meter::Legacy {
        return;
    }
    runtime.set_seal_records(true);
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&PAYER),
            deploy_id: vec![1; 32],
            cosigners: Vec::new(),
            phlo_price: 1,
            phlo_limit: 0,
        })
        .await;
    if meter == Meter::Seals {
        return;
    }
    let funding: Arc<dyn Funding> = Arc::new(Committed);
    runtime.set_funding(Some(if replay {
        MembraneMeter::replay(funding)
    } else {
        MembraneMeter::play(funding)
    }));
    runtime.cost.charge_storage_left_in_space();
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
    events: usize,
    phlo: i64,
    replay_eval_ns: u128,
    locks: serde_json::Value,
    invalid: Option<String>,
}

async fn one(config: &Config, source: &str) -> Measured {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("a store");
    let (mut play, mut replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let rand = Blake2b512Random::create_from_bytes(&[11; 32]);
    let env = match config.meter {
        Meter::Legacy => HashMap::new(),
        Meter::Seals | Meter::V6 => deployer_env(),
    };
    arm(&play, config.meter, false).await;
    arm(&replay, config.meter, true).await;

    let mut invalid = None;
    let timed_replay = config.mode == Mode::Replay;
    let before_locks = probes();
    let before = usage_now();
    let started = Instant::now();
    let played = play
        .evaluate(source, Cost::unsafe_max(), env.clone(), rand.clone())
        .await;
    let mut wall_ns = started.elapsed().as_nanos();
    let mut after = usage_now();
    let mut after_locks = probes();
    let mut phlo = 0;
    match &played {
        Ok(result) if result.errors.is_empty() => phlo = result.cost.value,
        Ok(result) => invalid = Some(format!("play errors: {:?}", result.errors)),
        Err(error) => invalid = Some(format!("play failed: {error:?}")),
    }
    let log = play.take_event_log().await;
    let events = log.len();
    let comms = log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count() as u64;
    let expected = config.workload.expected_comms(config.width, config.depth);
    if invalid.is_none() && comms != expected {
        invalid = Some(format!("{comms} COMMs, expected {expected}"));
    }

    let mut before = before;
    let mut before_locks = before_locks;
    let mut replay_eval_ns = 0u128;
    if invalid.is_none() {
        let replay_before_locks = probes();
        let replay_before = usage_now();
        let replay_started = Instant::now();
        let term_log = 0..log.len();
        if let Err(error) = replay.rig(log).await {
            invalid = Some(format!("rig failed: {error:?}"));
        } else {
            let pre_state = replay.create_soft_checkpoint().await;
            let eval_started = Instant::now();
            let mut replayed = replay.evaluate(source, Cost::unsafe_max(), env, rand).await;
            replay_eval_ns = eval_started.elapsed().as_nanos();
            if let Ok(result) = &mut replayed {
                if result.pays_for_search() {
                    match replay.search_work(&pre_state, term_log).await {
                        Ok(work) => result.charge_search(searches_cost(&work), i64::MAX),
                        Err(error) => invalid = Some(format!("search work failed: {error:?}")),
                    }
                }
            }
            let replay_wall = replay_started.elapsed().as_nanos();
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

    Measured {
        wall_ns,
        cpu_ns: after.cpu_ns - before.cpu_ns,
        voluntary: after.voluntary - before.voluntary,
        involuntary: after.involuntary - before.involuntary,
        comms,
        events,
        phlo,
        replay_eval_ns,
        locks: serde_json::Value::Object(locks),
        invalid,
    }
}

fn main() {
    let config = parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.threads)
        .max_blocking_threads(config.blocking_threads)
        .enable_all()
        .build()
        .expect("a runtime");
    let affinity = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    let source = config.workload.source(config.width, config.depth);
    runtime.block_on(async {
        for repetition in 0..config.warmup + config.repetitions {
            let measured = tokio::spawn({
                let source = source.clone();
                let config = Config {
                    label: config.label.clone(),
                    ..config_copy(&config)
                };
                async move { one(&config, &source).await }
            })
            .await
            .expect("a repetition");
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
        warmup: config.warmup,
        repetitions: config.repetitions,
        label: String::new(),
    }
}
