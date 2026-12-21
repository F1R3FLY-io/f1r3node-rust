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

fn phlo() -> Cost { Cost::create(100_000_000, "CA-30".to_string()) }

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
    search: i64,
    booked: BTreeMap<Vec<u8>, u64>,
    phlo_in_all: u64,
}

fn figures(errors: Vec<String>, counter: i64, search: i64, booked: BTreeMap<Vec<u8>, u64>) -> Figures {
    let phlo_in_all = counter as u64 + booked.values().sum::<u64>();
    Figures {
        errors,
        counter,
        search,
        booked,
        phlo_in_all,
    }
}

fn searched(costs: &[Cost]) -> i64 {
    costs
        .iter()
        .filter(|cost| cost.operation == "search")
        .map(|cost| cost.value)
        .sum()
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
        Pair { play, replay }
    }

    async fn step(&mut self, source: &str, seed: u8) -> Step {
        let shown =
            |errors: &[rholang::rust::interpreter::errors::InterpreterError]| -> Vec<String> {
                errors.iter().map(ToString::to_string).collect()
            };
        prepare(&self.play, seed, MembraneMeter::play(limit())).await;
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
            searched(&play_charges),
            booked(&self.play),
        );

        prepare(&self.replay, seed, MembraneMeter::replay(limit())).await;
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
            searched(&replay_charges),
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

fn waiting(length: usize) -> String {
    format!(
        "for (_ <- @\"send-one\") {{ @\"u\"!(\"{}\") }} | \
         for (_ <- @\"receive\") {{ for (@d <- @\"u\") {{ @\"received\"!(1) }} }}",
        "x".repeat(length)
    )
}

fn pull(trigger: &str) -> String { format!(r#"@"{trigger}"!(Nil)"#) }

async fn receive_of_a_string_of(length: usize) -> Step {
    let mut pair = Pair::new().await;
    for (seed, source) in [(2, waiting(length)), (3, pull("send-one"))] {
        let step = pair.step(&source, seed).await;
        assert!(step.play.errors.is_empty(), "{:?}", step.play.errors);
        assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all, deploy {seed}");
    }
    let step = pair.step(&pull("receive"), 4).await;
    println!(
        "\nCA-30 string of {length}\n  play:   {:?}\n  replay: {:?}",
        step.play, step.replay
    );
    assert_eq!(step.replay_data, Ok(()), "replay uses every recorded event");
    assert_eq!(step.replay.errors, step.play.errors, "errors");
    assert!(step.roots_equal, "post-state roots");
    assert!(step.same_charges, "the charges that are not a search");
    assert_eq!(step.replay.search, 0, "replay charges no search as it goes");
    assert_eq!(
        step.replay.counter - step.play.counter,
        step.play.search,
        "replay adds to the counter the search that play charged under a seal"
    );
    step
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refund_smaller_than_the_seals_other_charges_gives_one_total() {
    let step = receive_of_a_string_of(200).await;
    assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refund_larger_than_the_seals_other_charges_on_replay_gives_one_total() {
    let step = receive_of_a_string_of(400).await;
    assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refund_larger_than_the_seals_other_charges_on_both_sides_gives_one_total() {
    let step = receive_of_a_string_of(2000).await;
    assert_eq!(step.replay.phlo_in_all, step.play.phlo_in_all, "phlo in all");
}
