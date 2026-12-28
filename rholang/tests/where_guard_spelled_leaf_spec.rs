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
use rholang::rust::interpreter::interpreter::EvaluateResult;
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
use rspace_plus_plus::rspace::trace::event::{Event, GuardCharge, IOEvent};
use rspace_plus_plus::rspace::trace::Log;

const ALICE: [u8; 65] = [4; 65];

struct Limit(AtomicU64);

impl Funding for Limit {
    fn gates(&self, _record: &SealRecord) -> bool { true }

    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => RevAmount::from(self.0.load(Ordering::Relaxed)),
            _ => RevAmount::from_u64(1_000_000_000),
        }
    }
}

fn limit(phlo: u64) -> Arc<Limit> { Arc::new(Limit(AtomicU64::new(phlo))) }

fn phlo() -> Cost { Cost::create(100_000_000, "where end to end".to_string()) }

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

struct Side {
    runtime: RhoRuntimeImpl,
}

impl Side {
    async fn prepare(&self, seed: u8, meter: Arc<MembraneMeter>) {
        self.runtime
            .set_deploy_data(DeployData {
                timestamp: 1,
                deployer_id: PublicKey::from_bytes(&ALICE),
                deploy_id: vec![seed],
                cosigners: vec![],
                phlo_price: 1,
                phlo_limit: 1_000_000,
            })
            .await;
        self.runtime.set_funding(Some(meter));
    }

    fn work(&self) -> (u64, u64) {
        let work = self.runtime.cost.comm_ledger().take_work();
        let of_seals = work
            .iter()
            .filter(|(surface, _)| {
                surface.as_ref().is_some_and(|surface| {
                    matches!(
                        WalletOwner::from_canonical_bytes(&surface.owner),
                        Some(WalletOwner::Unforgeable(_))
                    )
                })
            })
            .map(|(_, phlo)| phlo)
            .sum();
        (of_seals, work.values().sum())
    }
}

struct Pair {
    play: Side,
    replay: Side,
    checkpoints: bool,
    funds: u64,
}

struct Played {
    errors: Vec<String>,
    charges: Vec<GuardCharge>,
    work: u64,
    comms: usize,
}

fn charges(log: &Log) -> Vec<GuardCharge> {
    log.iter()
        .flat_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => produce.guard_charges.clone(),
            Event::IoEvent(IOEvent::Consume(consume)) => consume.guard_charges.clone(),
            _ => vec![],
        })
        .collect()
}

fn env(extra: &[(&str, Par)]) -> HashMap<String, Par> {
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: ALICE.to_vec(),
            })),
        }],
        ..Par::default()
    };
    let mut env = HashMap::from([("rho:system:deployerId".to_string(), id)]);
    for (uri, par) in extra {
        env.insert(uri.to_string(), par.clone());
    }
    env
}

impl Pair {
    async fn new() -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) =
            Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let play = create_rho_runtime(
            space,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the play runtime starts");
        let replay = create_replay_rho_runtime(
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
        let mut pair = Pair {
            play: Side { runtime: play },
            replay: Side { runtime: replay },
            checkpoints: true,
            funds: 1_000_000,
        };
        let root = pair.play.runtime.create_checkpoint().await.root;
        pair.replay.runtime.reset(&root).await.unwrap();
        pair
    }

    async fn step(&mut self, source: &str, seed: u8, extra: &[(&str, Par)]) -> Played {
        let played = self.attempt(source, seed, extra).await;
        assert!(played.errors.is_empty(), "errors: {:?}", played.errors);
        played
    }

    async fn attempt(&mut self, source: &str, seed: u8, extra: &[(&str, Par)]) -> Played {
        let funds = self.funds;
        self.play
            .prepare(seed, MembraneMeter::play(limit(funds)))
            .await;
        self.play.runtime.cost.charge_storage_left_in_space();
        let result = self
            .play
            .runtime
            .evaluate(
                source,
                phlo(),
                env(extra),
                Blake2b512Random::create_from_bytes(&[seed]),
            )
            .await
            .expect("play runs");
        let shown = |result: &EvaluateResult| {
            result
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        let errors = shown(&result);
        let cost = result.cost.value;
        let log = self.play.runtime.take_event_log().await;
        let (work, booked) = self.play.work();
        let played = Played {
            errors,
            charges: charges(&log),
            work,
            comms: log
                .iter()
                .filter(|event| matches!(event, Event::Comm(_)))
                .count(),
        };

        self.replay
            .prepare(seed, MembraneMeter::replay(limit(funds)))
            .await;
        self.replay.runtime.cost.charge_storage_left_in_space();
        let result = replay_charged(
            &mut self.replay.runtime,
            log,
            source,
            phlo(),
            env(extra),
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .expect("replay runs");
        assert_eq!(shown(&result), played.errors, "errors on replay");
        self.replay
            .runtime
            .check_replay_data()
            .await
            .expect("replay uses every recorded event");
        let (work_on_replay, booked_on_replay) = self.replay.work();
        assert_eq!(
            work_on_replay, played.work,
            "phlo of the seals on replay, deploy {seed}"
        );
        assert_eq!(
            result.cost.value as u64 + booked_on_replay,
            cost as u64 + booked,
            "phlo in all on replay, deploy {seed}"
        );
        if self.checkpoints {
            let (play, replay) = self.roots().await;
            assert_eq!(play, replay, "post-state root after deploy {seed}");
        }
        played
    }

    async fn roots(&mut self) -> (Blake2b256Hash, Blake2b256Hash) {
        (
            self.play.runtime.create_checkpoint().await.root,
            self.replay.runtime.create_checkpoint().await.root,
        )
    }

    async fn fired(&self) -> usize {
        self.play
            .runtime
            .get_data(&RhoString::create_par(FIRED.to_string()))
            .await
            .len()
    }
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

const FIRED: &str = "guard-fired";
const INSTALL_SEED: u8 = 1;

fn theory(sort: &str, carrier: &str) -> String {
    format!(
        r#"Theory G() {{
  Types {{ noadmit {sort} = {carrier}; E; }}
  Exports {{ E; }}
  Terms {{
    C . x:{sort} |- "c(" x ")" : E;
    D . x:{sort} |- "d(" x ")" : E;
  }} }}"#
    )
}

struct Outcome {
    errors: Vec<String>,
    comms: usize,
    fired: usize,
    charges: usize,
}

async fn case(sort: &str, carrier: &str, guard: &str, sent: &str) -> Outcome {
    let mut pair = Pair::new().await;
    pair.checkpoints = true;
    let install = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("G", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(theory(sort, carrier).as_bytes())
    );
    pair.step(&install, INSTALL_SEED, &[]).await;
    let source = format!(
        "new s : G in {{ for (@G:E`${{t}}` <- s where t matches ({guard})) {{ @\"{FIRED}\"!(true) }} | \
         s!(G:E`{sent}`) }}"
    );
    let played = pair.attempt(&source, 2, &[]).await;
    Outcome {
        errors: played.errors,
        comms: played.comms,
        fired: pair.fired().await,
        charges: played.charges.len(),
    }
}

const KINDS: [(&str, &str, &str, &str); 14] = [
    ("Bool", "bool", "true", "false"),
    ("Int", "i64", "-7", "7"),
    ("String", "String", "\"ab\"", "\"ac\""),
    ("Int32", "i32", "-7i32", "7i32"),
    ("UInt8", "u8", "255u8", "254u8"),
    ("UInt16", "u16", "65535u16", "255u16"),
    ("UInt32", "u32", "7u32", "8u32"),
    ("UInt64", "u64", "7u64", "8u64"),
    ("BigInt", "BigInt", "7n", "8n"),
    ("BigRat", "BigRat", "3r", "4r"),
    ("FixedPoint", "Fixed", "1.50p2", "1.5p1"),
    ("Float64", "f64", "0.0f64", "-0.0f64"),
    ("Float32", "f32", "1.5f32", "1.25f32"),
    ("Word", "String", "\"ab\"", "\"\""),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_that_spells_a_scalar_fires_on_the_equal_value_and_on_no_other_played_and_replayed()
{
    for (sort, carrier, value, neighbour) in KINDS {
        let spelled = format!("G:E`c({value})`");

        let equal = case(sort, carrier, &spelled, &format!("c({value})")).await;
        assert_eq!(equal.errors, Vec::<String>::new(), "{sort}");
        assert_eq!(
            (equal.comms, equal.fired, equal.charges),
            (1, 1, 1),
            "{sort}: equal value"
        );

        for (name, sent) in [
            ("a neighbour", format!("c({neighbour})")),
            ("another constructor", format!("d({value})")),
        ] {
            let other = case(sort, carrier, &spelled, &sent).await;
            assert_eq!(other.errors, Vec::<String>::new(), "{sort}: {name}");
            assert_eq!(
                (other.comms, other.fired, other.charges),
                (0, 0, 1),
                "{sort}: {name}"
            );
        }
    }
}
