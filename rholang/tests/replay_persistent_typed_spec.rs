#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use rspace_plus_plus::rspace::trace::Log;

const ALICE: [u8; 65] = [4; 65];
const FUNDS: u64 = 1_000_000;

const MONOID: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
  Equations {
    (Mult (Mult x y) z) == (Mult x (Mult y z));
    (Mult x (One)) == x;
    (Mult (One) x) == x;
  }
}
"#;

struct Limit(AtomicU64);

impl Funding for Limit {
    fn gates(&self, _record: &SealRecord) -> bool { true }

    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => self.0.load(Ordering::Relaxed),
            _ => 1_000_000_000,
        }
    }
}

fn limit() -> Arc<Limit> { Arc::new(Limit(AtomicU64::new(FUNDS))) }

fn phlo() -> Cost { Cost::create(100_000_000, "replay persistent typed".to_string()) }

fn env() -> HashMap<String, Par> {
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: ALICE.to_vec(),
            })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

async fn prepare(runtime: &RhoRuntimeImpl, seed: u8, meter: Arc<MembraneMeter>) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![seed],
            cosigners: vec![],
            phlo_price: 1,
            phlo_limit: 1_000_000,
        })
        .await;
    runtime.set_funding(Some(meter));
}

fn booked(runtime: &RhoRuntimeImpl) -> u64 {
    runtime.cost.comm_ledger().take_work().values().sum()
}

#[derive(Debug)]
struct Figures {
    errors: Vec<String>,
    counter: i64,
    booked: u64,
    phlo_in_all: u64,
    comms: usize,
    guard_charges: Vec<(i64, bool)>,
}

fn figures(errors: Vec<String>, counter: i64, booked: u64, log: &Log) -> Figures {
    Figures {
        errors,
        counter,
        booked,
        phlo_in_all: counter as u64 + booked,
        comms: log
            .iter()
            .filter(|event| matches!(event, Event::Comm(_)))
            .count(),
        guard_charges: log
            .iter()
            .flat_map(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) => produce.guard_charges.clone(),
                Event::IoEvent(IOEvent::Consume(consume)) => consume.guard_charges.clone(),
                _ => vec![],
            })
            .map(|charge| (charge.phlo, charge.starved))
            .collect(),
    }
}

struct Pair {
    play: RhoRuntimeImpl,
    replay: RhoRuntimeImpl,
}

struct Step {
    play: Figures,
    replay: Figures,
    replay_data: Result<(), String>,
    roots_equal: bool,
}

impl Pair {
    async fn new() -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) =
            Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let mut play = create_rho_runtime(
            space,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the play runtime starts");
        let mut replay = create_replay_rho_runtime(
            replay,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the replay runtime starts");
        play.set_seal_records(true);
        replay.set_seal_records(true);
        let root = play.create_checkpoint().await.root;
        replay.reset(&root).await.unwrap();
        Pair { play, replay }
    }

    async fn step(&mut self, source: &str, seed: u8) -> Step {
        let shown =
            |errors: &[rholang::rust::interpreter::errors::InterpreterError]| -> Vec<String> {
                errors.iter().map(ToString::to_string).collect()
            };
        prepare(&self.play, seed, MembraneMeter::play(limit())).await;
        let result = self
            .play
            .evaluate(source, phlo(), env(), Blake2b512Random::create_from_bytes(&[seed]))
            .await
            .expect("play runs");
        let log = self.play.take_event_log().await;
        let play = figures(shown(&result.errors), result.cost.value, booked(&self.play), &log);

        prepare(&self.replay, seed, MembraneMeter::replay(limit())).await;
        let result = replay_charged(
            &mut self.replay,
            log,
            source,
            phlo(),
            env(),
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .expect("replay runs");
        let replay_data = self
            .replay
            .check_replay_data()
            .await
            .map_err(|error| format!("{error:?}"));
        let replay_booked = booked(&self.replay);
        let replay_log = self.replay.take_event_log().await;
        let replay =
            figures(shown(&result.errors), result.cost.value, replay_booked, &replay_log);

        let roots_equal = self.play.create_checkpoint().await.root
            == self.replay.create_checkpoint().await.root;
        Step {
            play,
            replay,
            replay_data,
            roots_equal,
        }
    }

    async fn count(&self, mark: &str) -> usize {
        self.play
            .get_data(&RhoString::create_par(mark.to_string()))
            .await
            .len()
    }
}

fn install() -> String {
    let hex: String = MONOID.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("Monoid", "{hex}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#
    )
}

fn pull(trigger: &str) -> String { format!(r#"@"{trigger}"!(Nil)"#) }

const TYPED_SENDS: &str = "for (_ <- @\"send-one\") { s!(Monoid:Elem`1`) } | \
                           for (_ <- @\"send-two\") { s!(Monoid:Elem`(1*1)`) }";
const UNTYPED_SENDS: &str = "for (_ <- @\"send-one\") { @\"u\"!(1) } | \
                             for (_ <- @\"send-two\") { @\"u\"!(2) }";

fn typed(receive: &str) -> String {
    format!(
        "new s : Monoid in {{ {TYPED_SENDS} | \
         for (_ <- @\"receive\") {{ for (@Monoid:Elem`${{d}}` {receive} s) {{ @\"received\"!(1) }} }} }}"
    )
}

fn untyped(receive: &str) -> String {
    format!(
        "{UNTYPED_SENDS} | \
         for (_ <- @\"receive\") {{ for (@d {receive} @\"u\") {{ @\"received\"!(1) }} }}"
    )
}

async fn run(name: &str, program: &str, pulls: &[&str]) -> (Step, usize) {
    let mut pair = Pair::new().await;
    let installed = pair.step(&install(), 1).await;
    assert!(installed.play.errors.is_empty(), "{:?}", installed.play.errors);
    agrees(&installed);
    let waiting = pair.step(program, 2).await;
    assert!(waiting.play.errors.is_empty(), "{:?}", waiting.play.errors);
    agrees(&waiting);
    let mut last = waiting;
    for (index, trigger) in pulls.iter().enumerate() {
        last = pair.step(&pull(trigger), 3 + index as u8).await;
        println!(
            "\nREPLAY-PERSISTENT-TYPED {name} / {trigger}\n  play:   {:?}\n  replay: {:?}\n  \
             replay_data={:?} roots_equal={}",
            last.play, last.replay, last.replay_data, last.roots_equal
        );
    }
    let received = pair.count("received").await;
    println!("REPLAY-PERSISTENT-TYPED {name}: received on play = {received}");
    (last, received)
}

fn agrees(step: &Step) {
    assert_eq!(step.replay_data, Ok(()), "replay uses every recorded event");
    assert_eq!(step.replay.errors, step.play.errors, "errors");
    assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
    assert!(step.roots_equal, "post-state roots");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_persistent_receive_on_a_typed_channel_with_two_data_waiting_replays_as_it_played() {
    let (step, _) = run(
        "typed, persistent, two data",
        &typed("<="),
        &["send-one", "send-two", "receive"],
    )
    .await;
    agrees(&step);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn control_typed_persistent_one_datum() {
    let (step, received) =
        run("typed, persistent, one datum", &typed("<="), &["send-one", "receive"]).await;
    agrees(&step);
    assert_eq!(received, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_linear_receive_on_a_typed_channel_with_two_data_waiting_replays_as_it_played() {
    let (step, received) = run(
        "typed, linear, two data",
        &typed("<-"),
        &["send-one", "send-two", "receive"],
    )
    .await;
    agrees(&step);
    assert_eq!(received, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn control_untyped_persistent_two_data() {
    let (step, received) = run(
        "untyped, persistent, two data",
        &untyped("<="),
        &["send-one", "send-two", "receive"],
    )
    .await;
    agrees(&step);
    assert_eq!(received, 2);
}
