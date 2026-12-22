use std::collections::{BTreeMap, HashMap};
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
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::rspace::RSpace;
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

fn without_search(costs: &[Cost]) -> Vec<(String, i64)> {
    let mut charges: Vec<(String, i64)> = costs
        .iter()
        .filter(|cost| cost.operation != "search")
        .map(|cost| (cost.operation.to_string(), cost.value))
        .collect();
    charges.sort();
    charges
}

struct Pair {
    play: RhoRuntimeImpl,
    replay: RhoRuntimeImpl,
    left_in_space: bool,
}

struct Step {
    play: Figures,
    replay: Figures,
    same_charges: bool,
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
        let play_charges = self.play.cost.get_log();
        let log = self.play.take_event_log().await;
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
        let replay_charges = self.replay.cost.get_log();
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
            play,
            replay,
            same_charges: without_search(&play_charges) == without_search(&replay_charges),
            replay_data,
            roots_equal,
        }
    }
}

fn held(gap: usize, the_call: bool) -> String {
    let mut chain = String::from("t0!(Nil)");
    let mut names = vec!["t0".to_string()];
    for step in 0..gap {
        names.push(format!("t{}", step + 1));
        chain.push_str(&format!(" | for (_ <- t{step}) {{ t{}!(Nil) }}", step + 1));
    }
    let call = r#"so!("CA-33", *ack)"#;
    let receive = "for (@_ <- ack) { Nil }";
    let (first, last) = if the_call { (receive, call) } else { (call, receive) };
    format!(
        "new so(`rho:io:stdoutAck`), ack, u, {} in {{ u!(Nil) | for (_ <- u) {{ {first} }} | {chain} | for (_ <- t{gap}) {{ {last} }} }}",
        names.join(", ")
    )
}

async fn one_deploy(source: &str) -> Step { one_deploy_under(source, false).await }

async fn one_deploy_under(source: &str, left_in_space: bool) -> Step {
    let mut pair = Pair::new().await;
    pair.left_in_space = left_in_space;
    let step = pair.step(source, 2).await;
    assert!(step.play.errors.is_empty(), "{:?}", step.play.errors);
    assert_eq!(step.replay_data, Ok(()), "replay uses every recorded event");
    assert!(step.roots_equal, "post-state roots");
    step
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

fn the_refund_moves(receive_second: &Step, answer_second: &Step) {
    for (receive, answer) in [
        (&receive_second.play, &answer_second.play),
        (&receive_second.replay, &answer_second.replay),
    ] {
        assert_eq!(receive.counter + ANSWER, answer.counter, "the deploy counter");
        assert_eq!(of_no_seal(receive) + ANSWER as u64, of_no_seal(answer), "the work of no seal");
        assert_eq!(of_the_seals(receive), of_the_seals(answer) + ANSWER as u64, "the work of the seals");
    }
    for step in [receive_second, answer_second] {
        assert!(step.same_charges, "play and replay take the same charges");
        assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_refund_of_an_answer_goes_to_no_seal_when_the_receive_arrives_second() {
    for gap in [3, 6] {
        let receive_second = one_deploy(&held(gap, false)).await;
        let answer_second = one_deploy(&held(gap, true)).await;
        the_refund_moves(&receive_second, &answer_second);
    }
}

async fn fired(gap: usize, the_call: bool) -> Step {
    let mut pair = Pair::new().await;
    let installed = pair
        .step(&format!("for (_ <- @\"ca-33-go\") {{ {} }}", held(gap, the_call)), 2)
        .await;
    assert!(installed.play.errors.is_empty(), "{:?}", installed.play.errors);
    let step = pair.step("@\"ca-33-go\"!(Nil)", 3).await;
    assert!(step.play.errors.is_empty(), "{:?}", step.play.errors);
    assert_eq!(step.replay_data, Ok(()), "replay uses every recorded event");
    assert!(step.roots_equal, "post-state roots");
    step
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_same_holds_inside_a_continuation_that_another_deploy_fires() {
    let receive_second = fired(3, false).await;
    let answer_second = fired(3, true).await;
    the_refund_moves(&receive_second, &answer_second);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn under_the_left_in_space_rule_of_the_v6_executor_the_order_changes_nothing() {
    for gap in [3, 6] {
        let receive_second = one_deploy_under(&held(gap, false), true).await;
        let answer_second = one_deploy_under(&held(gap, true), true).await;
        for (receive, answer) in [
            (&receive_second.play, &answer_second.play),
            (&receive_second.replay, &answer_second.replay),
        ] {
            assert_eq!(receive.counter, answer.counter, "the deploy counter");
            assert_eq!(receive.booked, answer.booked, "the work of each seal and of no seal");
        }
        for step in [&receive_second, &answer_second] {
            assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
        }
    }
}
