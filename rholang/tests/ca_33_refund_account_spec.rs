use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
use rholang::rust::interpreter::contract_call::ContractCall;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::system_processes::{byte_name, Definition, DeployData};
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const ALICE: [u8; 65] = [4; 65];
const FUNDS: u64 = 1_000_000;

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

fn phlo() -> Cost { Cost::create(100_000_000, "CA-33".to_string()) }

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

fn booked(runtime: &RhoRuntimeImpl) -> BTreeMap<Vec<u8>, u64> {
    runtime
        .cost
        .comm_ledger()
        .take_work()
        .into_iter()
        .map(|(surface, phlo)| (surface.map(|surface| surface.envelope).unwrap_or_default(), phlo))
        .collect()
}

#[derive(Debug)]
struct Figures {
    errors: Vec<String>,
    counter: i64,
    booked: BTreeMap<Vec<u8>, u64>,
    phlo_in_all: u64,
}

fn figures(errors: Vec<String>, counter: i64, booked: BTreeMap<Vec<u8>, u64>) -> Figures {
    let phlo_in_all = counter as u64 + booked.values().sum::<u64>();
    Figures {
        errors,
        counter,
        booked,
        phlo_in_all,
    }
}

struct Pair {
    play: RhoRuntimeImpl,
    replay: RhoRuntimeImpl,
    left_in_space: bool,
}

#[derive(Debug, PartialEq)]
enum Second {
    Answer,
    Receive,
}

struct Step {
    second: Second,
    play: Figures,
    replay: Figures,
    replay_data: Result<(), String>,
    roots_equal: bool,
}

impl Pair {
    async fn new(play_order: Order, replay_order: Order) -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) =
            Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let mut play = create_rho_runtime(
            space,
            Arc::new(HashMap::new()),
            true,
            &mut held(play_order),
            ExternalServices::noop(),
        )
        .await
        .expect("the play runtime starts");
        let mut replay = create_replay_rho_runtime(
            replay,
            Arc::new(HashMap::new()),
            true,
            &mut held(replay_order),
            ExternalServices::noop(),
        )
        .await
        .expect("the replay runtime starts");
        play.set_seal_records(true);
        replay.set_seal_records(true);
        let root = play.create_checkpoint().await.root;
        replay.reset(&root).await.unwrap();
        Pair {
            play,
            replay,
            left_in_space: false,
        }
    }

    async fn step(&mut self, source: &str, seed: u8) -> Step {
        let shown =
            |errors: &[rholang::rust::interpreter::errors::InterpreterError]| -> Vec<String> {
                errors.iter().map(ToString::to_string).collect()
            };
        prepare(&self.play, seed, MembraneMeter::play(limit())).await;
        if self.left_in_space {
            self.play.cost.charge_storage_left_in_space();
        }
        self.play.cost.clear_log();
        let result = self
            .play
            .evaluate(source, phlo(), env(), Blake2b512Random::create_from_bytes(&[seed]))
            .await
            .expect("play runs");
        let log = self.play.take_event_log().await;
        let last = log.iter().rposition(|event| matches!(event, Event::Comm(_)));
        let second = match last.and_then(|at| at.checked_sub(1)).map(|at| &log[at]) {
            Some(Event::IoEvent(IOEvent::Consume(_))) => Second::Receive,
            _ => Second::Answer,
        };
        let play = figures(
            shown(&result.errors),
            result.cost.value,
            booked(&self.play),
        );

        prepare(&self.replay, seed, MembraneMeter::replay(limit())).await;
        if self.left_in_space {
            self.replay.cost.charge_storage_left_in_space();
        }
        self.replay.cost.clear_log();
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
        let in_the_ledger = booked(&self.replay);
        let _ = self.replay.take_event_log().await;
        let replay = figures(
            shown(&result.errors),
            result.cost.value,
            in_the_ledger,
        );

        let roots_equal = self.play.create_checkpoint().await.root
            == self.replay.create_checkpoint().await.root;
        Step {
            second,
            play,
            replay,
            replay_data,
            roots_equal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    ReceiveSecond,
    AnswerSecond,
}

const SHORT: Duration = Duration::from_millis(100);
const HELD: Duration = Duration::from_millis(500);

fn answers_after(urn: &str, channel: u8, wait: Duration) -> Definition {
    Definition {
        urn: urn.to_string(),
        fixed_channel: byte_name(channel),
        arity: 1,
        body_ref: channel as i64,
        handler: Box::new(move |context| {
            Box::new(move |arguments| {
                let call = ContractCall {
                    dispatcher: context.dispatcher.clone(),
                };
                Box::pin(async move {
                    let Some((produce, _, _, arguments)) = call.unapply(arguments) else {
                        return Err(InterpreterError::BugFoundError("CA-33: not a call".to_string()));
                    };
                    let [ack] = arguments.as_slice() else {
                        return Err(InterpreterError::BugFoundError("CA-33: one argument".to_string()));
                    };
                    tokio::time::sleep(wait).await;
                    let answer = vec![Par::default()];
                    produce(&answer, ack).await?;
                    Ok(answer)
                })
            })
        }),
        remainder: None,
    }
}

fn held(order: Order) -> Vec<Definition> {
    let (answer, receive) = match order {
        Order::ReceiveSecond => (SHORT, HELD),
        Order::AnswerSecond => (HELD, SHORT),
    };
    vec![
        answers_after("test:ca-33:answer", 201, answer),
        answers_after("test:ca-33:release", 202, receive),
    ]
}

const RACE: &str = r#"new answer(`test:ca-33:answer`), release(`test:ca-33:release`), ack, go in {
  answer!(*ack) | release!(*go) | for (_ <- go) { for (@_ <- ack) { Nil } }
}"#;

async fn one_deploy(play: Order, replay: Order, left_in_space: bool) -> Step {
    let mut pair = Pair::new(play, replay).await;
    pair.left_in_space = left_in_space;
    let step = pair.step(RACE, 2).await;
    assert!(step.play.errors.is_empty(), "{:?}", step.play.errors);
    assert_eq!(step.replay.errors, step.play.errors);
    assert_eq!(step.replay_data, Ok(()), "replay uses every recorded event");
    assert!(step.roots_equal, "post-state roots");
    let expected = match play {
        Order::ReceiveSecond => Second::Receive,
        Order::AnswerSecond => Second::Answer,
    };
    assert_eq!(step.second, expected, "the order on play, from the event log");
    step
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn under_the_left_in_space_rule_of_the_v6_executor_the_order_changes_nothing() {
    let mut seen = Vec::new();
    for (play, replay) in [
        (Order::ReceiveSecond, Order::ReceiveSecond),
        (Order::AnswerSecond, Order::AnswerSecond),
        (Order::AnswerSecond, Order::ReceiveSecond),
        (Order::ReceiveSecond, Order::AnswerSecond),
    ] {
        let step = one_deploy(play, replay, true).await;
        assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "{play:?}, {replay:?}");
        seen.push((
            step.play.counter,
            step.play.booked.clone(),
            step.replay.counter,
            step.replay.booked.clone(),
        ));
    }
    assert!(seen.iter().all(|figures| *figures == seen[0]), "{seen:?}");
}

const ANSWER: i64 = 38;

fn of_no_seal(figures: &Figures) -> u64 { figures.booked.get(&Vec::new()).copied().unwrap_or(0) }

fn of_the_seals(figures: &Figures) -> u64 {
    figures
        .booked
        .iter()
        .filter(|(envelope, _)| !envelope.is_empty())
        .map(|(_, phlo)| *phlo)
        .sum()
}

fn the_refund_is_with_no_seal(receive_second: &Figures, answer_second: &Figures) {
    assert_eq!(
        of_no_seal(receive_second) + ANSWER as u64,
        of_no_seal(answer_second),
        "the work of no seal"
    );
    assert_eq!(
        receive_second.phlo_in_all + ANSWER as u64,
        answer_second.phlo_in_all,
        "phlo in all"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_refund_of_an_answer_goes_to_no_seal_when_the_receive_arrives_second() {
    let receive_second = one_deploy(Order::ReceiveSecond, Order::ReceiveSecond, false).await;
    let answer_second = one_deploy(Order::AnswerSecond, Order::AnswerSecond, false).await;
    the_refund_is_with_no_seal(&receive_second.play, &answer_second.play);
    the_refund_is_with_no_seal(&receive_second.replay, &answer_second.replay);
    assert_eq!(receive_second.play.counter + ANSWER, answer_second.play.counter);
    assert_eq!(
        of_the_seals(&receive_second.play),
        of_the_seals(&answer_second.play) + ANSWER as u64
    );
    for step in [&receive_second, &answer_second] {
        assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn play_with_the_answer_second_and_replay_with_the_receive_second_differ_by_the_refund() {
    let step = one_deploy(Order::AnswerSecond, Order::ReceiveSecond, false).await;
    the_refund_is_with_no_seal(&step.replay, &step.play);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn play_with_the_receive_second_and_replay_with_the_answer_second_differ_by_the_refund() {
    let step = one_deploy(Order::ReceiveSecond, Order::AnswerSecond, false).await;
    the_refund_is_with_no_seal(&step.play, &step.replay);
}
