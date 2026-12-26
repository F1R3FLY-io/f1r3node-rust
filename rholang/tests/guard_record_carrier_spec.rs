use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use tokio::runtime::{Builder, Runtime};

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

async fn leader_and_follower() -> (RhoRuntimeImpl, RhoRuntimeImpl) {
    let (honest_leader, recorded) = (true, true);
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let _ = honest_leader;
    let (space, _) =
        Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
    let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let leader = create_rho_runtime(
        space,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the leader runtime starts");
    let follower = create_replay_rho_runtime(
        replay,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the follower runtime starts");
    for runtime in [&leader, &follower] {
        runtime.cost.set(Cost::unsafe_max());
        runtime.set_seal_records(recorded);
    }
    (leader, follower)
}

const ALICE: [u8; 65] = [4; 65];

fn deployer_env() -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: ALICE.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn run(runtime: &RhoRuntimeImpl, term: &str) -> (Vec<String>, i64) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![1],
            cosigners: vec![],
            phlo_price: 0,
            phlo_limit: 0,
        })
        .await;
    let result = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[1; 32]),
        )
        .await
        .expect("the deploy evaluates");
    (
        result.errors.iter().map(|error| format!("{error:?}")).collect(),
        result.cost.value,
    )
}

async fn fired(runtime: &RhoRuntimeImpl) -> usize {
    runtime
        .get_data(&RhoString::create_par("fired".to_string()))
        .await
        .len()
}


#[derive(Clone, Copy, Debug, PartialEq)]
enum Arrival {
    SendFirst,
    ReceiveFirst,
    EightThreads,
}

fn scheduler(arrival: Arrival) -> Runtime {
    match arrival {
        Arrival::SendFirst => Builder::new_current_thread().enable_all().build(),
        Arrival::ReceiveFirst => Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build(),
        Arrival::EightThreads => Builder::new_multi_thread()
            .worker_threads(8)
            .enable_all()
            .build(),
    }
    .expect("the scheduler starts")
}

fn on<T, F>(scheduler: &Runtime, work: F) -> T
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    scheduler.block_on(async { tokio::spawn(work).await.expect("the task ends") })
}

fn without_records(log: &[Event]) -> Vec<Event> {
    log.iter()
        .cloned()
        .map(|event| match event {
            Event::IoEvent(IOEvent::Produce(mut produce)) => {
                produce.guard_charges.clear();
                Event::IoEvent(IOEvent::Produce(produce))
            }
            Event::IoEvent(IOEvent::Consume(mut consume)) => {
                consume.guard_charges.clear();
                Event::IoEvent(IOEvent::Consume(consume))
            }
            Event::Comm(mut comm) => {
                comm.consume.guard_charges.clear();
                for produce in &mut comm.produces {
                    produce.guard_charges.clear();
                }
                comm.times_repeated = comm
                    .times_repeated
                    .into_iter()
                    .map(|(mut produce, times)| {
                        produce.guard_charges.clear();
                        (produce, times)
                    })
                    .collect();
                Event::Comm(comm)
            }
        })
        .collect()
}

fn shown(log: &[Event]) -> Vec<String> { log.iter().map(|event| format!("{event:?}")).collect() }

fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

fn carriers(log: &[Event]) -> Vec<String> {
    log.iter()
        .filter_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) if !produce.guard_charges.is_empty() => {
                Some(format!(
                    "send {:?}",
                    produce
                        .guard_charges
                        .iter()
                        .map(|charge| (charge.phlo, charge.starved))
                        .collect::<Vec<_>>()
                ))
            }
            Event::IoEvent(IOEvent::Consume(consume)) if !consume.guard_charges.is_empty() => {
                Some(format!(
                    "receive {:?}",
                    consume
                        .guard_charges
                        .iter()
                        .map(|charge| (charge.phlo, charge.starved))
                        .collect::<Vec<_>>()
                ))
            }
            _ => None,
        })
        .collect()
}

fn records_in_comms(log: &[Event]) -> usize {
    log.iter()
        .map(|event| match event {
            Event::Comm(comm) => {
                comm.consume.guard_charges.len()
                    + comm
                        .produces
                        .iter()
                        .map(|produce| produce.guard_charges.len())
                        .sum::<usize>()
            }
            _ => 0,
        })
        .sum()
}

#[derive(Clone, Debug, PartialEq)]
struct Ledger {
    comms: BTreeMap<String, u64>,
    work: u64,
}

fn ledger(runtime: &RhoRuntimeImpl) -> Ledger {
    let work = runtime.cost.comm_ledger().take_work().values().sum();
    let comms = runtime
        .cost
        .comm_ledger()
        .take_surfaces()
        .into_iter()
        .map(|(surface, comms)| (format!("{surface:?}"), comms))
        .collect();
    Ledger { comms, work }
}

#[derive(Clone, Debug, PartialEq)]
struct Played {
    log: Vec<Event>,
    root: Blake2b256Hash,
    fired: usize,
    cost: i64,
    ledger: Ledger,
}

async fn play(term: String) -> Played {
    let (mut leader, _) = leader_and_follower().await;
    leader.cost.comm_ledger().reset();
    let (errors, cost) = run(&leader, &term).await;
    assert!(errors.is_empty(), "{errors:?}");
    let ledger = ledger(&leader);
    let fired = fired(&leader).await;
    let checkpoint = leader.create_checkpoint().await;
    Played {
        log: checkpoint.log,
        root: checkpoint.root,
        fired,
        cost,
        ledger,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Replayed {
    errors: Vec<String>,
    refusal: Option<String>,
    root: Blake2b256Hash,
    fired: usize,
    cost: i64,
    ledger: Ledger,
    log: Vec<String>,
}

async fn replay(term: String, log: Vec<Event>) -> Replayed {
    let (_, mut follower) = leader_and_follower().await;
    follower.cost.comm_ledger().reset();
    follower
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![1],
            cosigners: vec![],
            phlo_price: 0,
            phlo_limit: 0,
        })
        .await;
    let result = replay_charged(
        &mut follower,
        log,
        &term,
        Cost::unsafe_max(),
        deployer_env(),
        Blake2b512Random::create_from_bytes(&[1; 32]),
    )
    .await;
    let (errors, cost) = match result {
        Ok(result) => (
            result.errors.iter().map(|error| format!("{error:?}")).collect(),
            result.cost.value,
        ),
        Err(error) => (vec![format!("{error:?}")], -1),
    };
    let refusal = follower
        .check_replay_data()
        .await
        .err()
        .map(|error| format!("{error:?}"));
    let ledger = ledger(&follower);
    let fired = fired(&follower).await;
    let checkpoint = follower.create_checkpoint().await;
    Replayed {
        errors,
        refusal,
        root: checkpoint.root,
        fired,
        cost,
        ledger,
        log: shown(&checkpoint.log),
    }
}

const ONE_DATUM: &str =
    r#"new ch in { ch!(5) | for (@r <- ch where r > 2) { @"fired"!(r) } }"#;
const TWO_DATA: &str =
    r#"new ch in { ch!(1) | ch!(5) | for (@r <- ch where r > 2) { @"fired"!(r) } }"#;

fn forced(term: &str, arrival: Arrival) -> Played {
    on(&scheduler(arrival), play(term.to_string()))
}

fn agrees(played: &Played, replayed: &Replayed, context: &str) {
    assert_eq!(replayed.errors, Vec::<String>::new(), "{context}");
    assert_eq!(replayed.refusal, None, "{context}");
    assert_eq!(replayed.root, played.root, "{context}");
    assert_eq!(replayed.fired, played.fired, "{context}");
    assert_eq!(replayed.cost, played.cost, "{context}");
    assert_eq!(replayed.ledger.comms, played.ledger.comms, "{context}");
    assert_eq!(replayed.log, Vec::<String>::new(), "{context}");
}

fn replays_under_every_arrival(term: &str, played: &Played, name: &str) {
    let mut first: Option<Replayed> = None;
    for under in [Arrival::SendFirst, Arrival::ReceiveFirst] {
        let replayed = on(&scheduler(under), replay(term.to_string(), played.log.clone()));
        agrees(played, &replayed, &format!("{name} replayed under {under:?}"));
        match &first {
            Some(first) => assert_eq!(&replayed, first, "{name} under {under:?}"),
            None => first = Some(replayed),
        }
    }
    let eight = scheduler(Arrival::EightThreads);
    for round in 0..200 {
        let replayed = on(&eight, replay(term.to_string(), played.log.clone()));
        agrees(played, &replayed, &format!("{name} at 8 threads, round {round}"));
        assert_eq!(Some(&replayed), first.as_ref(), "{name} at 8 threads, round {round}");
    }
}

#[test]
fn the_two_arrival_orders_put_the_record_on_different_events_and_change_nothing_else() {
    let a = forced(ONE_DATUM, Arrival::SendFirst);
    let b = forced(ONE_DATUM, Arrival::ReceiveFirst);
    assert_eq!(carriers(&a.log), ["receive [(14, false)]"]);
    assert_eq!(carriers(&b.log), ["send [(14, false)]"]);
    assert_eq!((records_in_comms(&a.log), records_in_comms(&b.log)), (0, 0));
    assert_eq!(
        sorted(shown(&without_records(&a.log))),
        sorted(shown(&without_records(&b.log)))
    );
    assert_ne!(shown(&without_records(&a.log)), shown(&without_records(&b.log)));
    assert_eq!(
        shown(&without_records(&a.log))[2..],
        shown(&without_records(&b.log))[2..]
    );
    assert_eq!((a.root, a.fired, a.cost, &a.ledger), (b.root, b.fired, b.cost, &b.ledger));
    assert_eq!((a.fired, a.cost), (1, 719));
}

#[test]
fn replay_accepts_either_log_under_either_arrival_order_and_at_eight_threads() {
    for (arrival, name) in [(Arrival::SendFirst, "log A"), (Arrival::ReceiveFirst, "log B")] {
        let played = forced(ONE_DATUM, arrival);
        replays_under_every_arrival(ONE_DATUM, &played, name);
    }
}

#[test]
fn with_a_datum_that_fails_the_arrival_order_also_changes_the_cost_of_play() {
    let a = forced(TWO_DATA, Arrival::SendFirst);
    let b = forced(TWO_DATA, Arrival::ReceiveFirst);
    assert_eq!(carriers(&a.log), ["receive [(28, false)]"]);
    assert_eq!(carriers(&b.log), ["send [(14, false)]", "send [(14, false)]"]);
    assert_eq!(
        sorted(shown(&without_records(&a.log))),
        sorted(shown(&without_records(&b.log)))
    );
    assert_eq!((a.root, a.fired, &a.ledger.comms), (b.root, b.fired, &b.ledger.comms));
    assert_eq!((a.cost, b.cost), (929, 953));
    assert_eq!((a.ledger.work, b.ledger.work), (957, 981));
}

#[test]
fn replay_accepts_either_log_of_the_failing_datum_under_either_arrival_order() {
    for (arrival, name) in [(Arrival::SendFirst, "log A"), (Arrival::ReceiveFirst, "log B")] {
        let played = forced(TWO_DATA, arrival);
        replays_under_every_arrival(TWO_DATA, &played, name);
    }
}

#[test]
fn every_log_that_eight_threads_play_replays_to_its_own_play() {
    for term in [ONE_DATUM, TWO_DATA] {
        let eight = scheduler(Arrival::EightThreads);
        let mut seen: BTreeMap<(Vec<String>, Vec<String>), (Played, usize)> = BTreeMap::new();
        for _ in 0..200 {
            let played = on(&eight, play(term.to_string()));
            let key = (carriers(&played.log), shown(&played.log));
            seen.entry(key).or_insert((played, 0)).1 += 1;
        }
        for ((carriers, _), (played, times)) in &seen {
            println!("SEEN {term} | {carriers:?} | {times} of 200 | cost {} work {} fired {}", played.cost, played.ledger.work, played.fired);
            for under in [Arrival::SendFirst, Arrival::ReceiveFirst, Arrival::EightThreads] {
                let scheduler = scheduler(under);
                for round in 0..20 {
                    let replayed = on(&scheduler, replay(term.to_string(), played.log.clone()));
                    agrees(played, &replayed, &format!("{carriers:?} under {under:?}, round {round}"));
                }
            }
        }
        let roots: Vec<_> = seen.values().map(|(played, _)| played.root.clone()).collect();
        assert!(roots.windows(2).all(|pair| pair[0] == pair[1]), "{term}");
    }
}
