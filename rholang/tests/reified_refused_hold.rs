//! The refused hold of rule R7 under a test meter of v6.
//!
//! Added by R.10 of the replay design and C5 of the cost mapping (items D2, C5.7 and C5.2). Each
//! sealed deploy runs as the v6 executor runs it. Seal records are on, a membrane meter is the
//! funding, the storage rule is `LeftInSpace`, the COMM ledger is fresh and searches are free. A
//! replay runtime at the pre-state replays the log under a replay meter with the same funding.
//! The deploys name the space only through injected names, so no host COMM needs a hold.

#[path = "support/mod.rs"]
mod support;

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::Par;
use models::rust::normalizer_env::with_deployer_id;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter, Metered};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::system_processes::DeployData;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::trace::event::Event;
use support::agent::int;
use support::certify::{initial_phlo, verdict, Certification};
use support::session::{comms_on, data_channel, injected, Injections, Session, Space, PHLO};

/// The key of the deployer ALICE, as in `seal_wiring_spec.rs`.
const ALICE: [u8; 65] = [4; 65];

/// The key of the deployer BOB, as in `seal_wiring_spec.rs`.
const BOB: [u8; 65] = [9; 65];

/// The phlo limit in the seal record of each deploy. A fire needs this phlo of each firing wallet
/// of its waiter.
const SEAL_LIMIT: u64 = 1_000;

/// The need of one sealed datum in the meter. A COMM that removes a datum needs the phlo price of
/// the seal of the datum from each wallet of its purse. [`configure`] sets the phlo price of each
/// deploy to 1.
const DATUM_PRICE: RevAmount = RevAmount::from_u64(1);

/// The runs of the race check. Each run plays the race on a fresh session.
const RACE_RUNS: usize = 4;

/// The wallet of the deployer with the key `key`.
fn owner(key: &[u8; 65]) -> WalletOwner {
    WalletOwner::from_public_key(&PublicKey::from_bytes(key))
        .expect("a key of 65 bytes names a wallet")
}

/// What `metered` holds of the wallet of the deployer with the key `key`, or 0.
fn held_of(metered: &Metered, key: &[u8; 65]) -> RevAmount {
    metered
        .held
        .get(&owner(key).canonical_bytes())
        .copied()
        .unwrap_or(RevAmount::ZERO)
}

/// The funding of a sealed deploy. Every seal gates its COMMs. The wallet in `limited` has its own
/// limit, and every other wallet has no limit.
struct Wallets {
    limited: Option<(WalletOwner, RevAmount)>,
}

impl Wallets {
    /// Funds without a limit.
    fn open() -> Self { Wallets { limited: None } }

    /// Funds in which `wallet` has the limit `limit`.
    fn limited(wallet: WalletOwner, limit: RevAmount) -> Self {
        Wallets {
            limited: Some((wallet, limit)),
        }
    }
}

impl Funding for Wallets {
    fn gates(&self, _record: &SealRecord) -> bool { true }

    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match &self.limited {
            Some((limited, limit)) if limited == wallet => *limit,
            Some(_) | None => RevAmount::MAX,
        }
    }
}

/// One sealed deploy: its source, its label and the key of its deployer.
struct Sealed<'a> {
    source: &'a str,
    label: &'a str,
    key: &'a [u8; 65],
}

/// Sets up `runtime` for `deploy` with the meter `meter`, as the v6 executor sets up each deploy.
/// The caller takes the free-search guard and drops it after the evaluation.
async fn configure(runtime: &RhoRuntimeImpl, deploy: &Sealed<'_>, meter: &Arc<MembraneMeter>) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(deploy.key),
            deploy_id: deploy.label.as_bytes().to_vec(),
            cosigners: Vec::new(),
            phlo_price: 1,
            phlo_limit: SEAL_LIMIT,
        })
        .await;
    runtime.set_seal_records(true);
    runtime.set_funding(Some(Arc::clone(meter)));
    runtime.cost.charge_storage_left_in_space();
    runtime.cost.comm_ledger().reset();
}

/// A sealed play: its result, its log, the roots around it, its random state and the holds of
/// its meter.
struct SealedPlay {
    result: EvaluateResult,
    log: Vec<Event>,
    pre_root: Blake2b256Hash,
    root: Blake2b256Hash,
    random: Blake2b512Random,
    metered: Metered,
}

/// Plays `deploy` on the runtime of `session` under a play meter over `funding`. A failed deploy
/// goes back to its pre-state, as Casper settles it.
async fn play_sealed(
    session: &mut Session,
    deploy: &Sealed<'_>,
    injections: &Injections,
    funding: Arc<dyn Funding>,
) -> SealedPlay {
    let runtime = &mut session.play;
    let pre_root = runtime.get_root().await;
    let fallback = runtime.create_soft_checkpoint().await;
    let meter = MembraneMeter::play(funding);
    configure(runtime, deploy, &meter).await;
    let free_searches = runtime.cost.free_searches();
    let random = Blake2b512Random::create_from_bytes(deploy.label.as_bytes());
    let mut env = with_deployer_id(&PublicKey::from_bytes(deploy.key));
    env.extend(injections.clone());
    let result = runtime
        .evaluate(deploy.source, initial_phlo(PHLO), env, random.clone())
        .await
        .unwrap_or_else(|error| panic!("{}: play returns no result: {error:?}", deploy.label));
    drop(free_searches);
    runtime.set_funding(None);
    let log = runtime.take_event_log().await;
    let root = match result.errors.is_empty() {
        true => runtime.create_checkpoint().await.root,
        false => {
            runtime.revert_to_soft_checkpoint(fallback).await;
            pre_root.clone()
        }
    };
    SealedPlay {
        result,
        log,
        pre_root,
        root,
        random,
        metered: meter.take(),
    }
}

/// Replays `played` on a replay runtime at its pre-state under a replay meter over `funding`. The
/// set-up is the set-up of play. Searches are free, so replay adds no search charge. The data
/// check and the checkpoint follow `certify` of the support harness.
async fn replay_sealed(
    session: &Session,
    deploy: &Sealed<'_>,
    injections: &Injections,
    played: &SealedPlay,
    funding: Arc<dyn Funding>,
) -> (Certification, Metered) {
    let mut runtime = session.validator().runtime(&played.pre_root).await;
    let meter = MembraneMeter::replay(funding);
    configure(&runtime, deploy, &meter).await;
    let free_searches = runtime.cost.free_searches();
    let fallback = runtime.create_soft_checkpoint().await;
    runtime
        .rig(played.log.clone())
        .await
        .expect("the replay runtime rigs the log of play");
    let mut env = with_deployer_id(&PublicKey::from_bytes(deploy.key));
    env.extend(injections.clone());
    let evaluation = runtime
        .evaluate(
            deploy.source,
            initial_phlo(PHLO),
            env,
            played.random.clone(),
        )
        .await;
    let failed = !matches!(&evaluation, Ok(result) if result.errors.is_empty());
    if failed {
        runtime.revert_to_soft_checkpoint(fallback).await;
    }
    drop(free_searches);
    runtime.set_funding(None);
    let complete = match runtime.check_replay_data().await {
        Ok(()) => Ok(()),
        Err(InterpreterError::RSpaceError(RSpaceError::UnusedCommEvent { .. })) if failed => {
            runtime
                .rig(Vec::new())
                .await
                .map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    };
    let root = match &complete {
        Ok(()) => Ok(runtime.create_checkpoint().await.root),
        Err(error) => Err(error.clone()),
    };
    (
        Certification {
            evaluation,
            complete,
            root,
        },
        meter.take(),
    )
}

/// Plays `deploy` under `funding` and certifies the play under the same funding. The result is the
/// play and the holds of the replay meter.
async fn run_sealed(
    session: &mut Session,
    deploy: &Sealed<'_>,
    injections: &Injections,
    funding: Arc<dyn Funding>,
) -> (SealedPlay, Metered) {
    let played = play_sealed(session, deploy, injections, Arc::clone(&funding)).await;
    let (certification, replayed) =
        replay_sealed(session, deploy, injections, &played, funding).await;
    let root = played.result.errors.is_empty().then_some(&played.root);
    if let Err(differences) = verdict(&played.result, root, &certification) {
        panic!(
            "{}: replay does not reproduce play: {differences}",
            deploy.label
        );
    }
    (played, replayed)
}

/// A session with a `hashmap:queue` space, and the injected names of its two names.
async fn queue_session() -> (Session, Space, Injections) {
    let mut session = Session::new().await;
    let space = session
        .setup("rho:space:hashmap:queue", "\"default\"")
        .await;
    let injections = HashMap::from([
        (injected("a"), space.a.clone()),
        (injected("b"), space.b.clone()),
    ]);
    (session, space, injections)
}

/// A deploy that parks `count` waiters on `a`. Each waiter sends what it takes to
/// `@"rrs-fired"`.
fn waiters_source(count: usize) -> String {
    let waiters: Vec<String> = (0..count)
        .map(|index| format!("for (@x{index} <- a) {{ @\"rrs-fired\"!(x{index}) }}"))
        .collect();
    format!(
        "new a(`{}`) in {{ {} }}",
        injected("a"),
        waiters.join(" | ")
    )
}

/// A deploy that sends each of `values` on the injected name `name`, in parallel.
fn sends_source(name: &str, values: &[i64]) -> String {
    let sends: Vec<String> = values
        .iter()
        .map(|value| format!("{name}!({value})"))
        .collect();
    format!(
        "new {name}(`{}`) in {{ {} }}",
        injected(name),
        sends.join(" | ")
    )
}

/// Added by R.10 of the replay design and C5 of the cost mapping (items D2 and C5.7, rule R7).
/// A refused hold with a fire of the program excludes the fire and stores the send.
///
/// ALICE parks a waiter on `a`, so the counter record of `a` carries her seal. Then BOB sends on
/// `a`, and the wallet of ALICE admits only the price of that record. The fire of the waiter
/// needs more of her wallet, so the meter refuses the hold. The job stages again without the fire
/// and stores the send. The control run with funds fires the waiter.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_hold_with_a_program_fire_stores_the_send() {
    let waiters = waiters_source(1);
    let send = sends_source("a", &[1]);
    let park = Sealed {
        source: &waiters,
        label: "rrs-r7-park",
        key: &ALICE,
    };
    let offer = Sealed {
        source: &send,
        label: "rrs-r7-offer",
        key: &BOB,
    };
    for refused in [true, false] {
        let (mut session, space, injections) = queue_session().await;
        let (parked, _) =
            run_sealed(&mut session, &park, &injections, Arc::new(Wallets::open())).await;
        assert!(
            parked.result.errors.is_empty(),
            "{:?}",
            parked.result.errors
        );
        assert_eq!(
            session.parked(space.space, &space.a).await.len(),
            1,
            "the waiter parks"
        );
        let funding: Arc<dyn Funding> = match refused {
            true => Arc::new(Wallets::limited(owner(&ALICE), DATUM_PRICE)),
            false => Arc::new(Wallets::open()),
        };
        let (offered, replayed) = run_sealed(&mut session, &offer, &injections, funding).await;
        assert!(
            offered.result.errors.is_empty(),
            "refused {refused}: {:?}",
            offered.result.errors
        );
        assert_eq!(
            replayed, offered.metered,
            "refused {refused}: replay holds what play held"
        );
        let fires = comms_on(&offered.log, &data_channel(space.space, &space.a));
        let waiting = session.parked(space.space, &space.a).await.len();
        let stored: Vec<Vec<Par>> = session
            .records(space.space, &space.a)
            .await
            .into_iter()
            .map(|(_, payload, _)| payload)
            .collect();
        let delivered = session.values("rrs-fired").await;
        let alice = held_of(&offered.metered, &ALICE);
        assert!(
            held_of(&offered.metered, &BOB) > 0,
            "refused {refused}: BOB pays for his job"
        );
        match refused {
            true => {
                assert_eq!(
                    (fires, waiting),
                    (0, 1),
                    "the fire is excluded and the waiter stays"
                );
                assert_eq!(stored, vec![vec![int(1)]], "the send is stored");
                assert!(delivered.is_empty(), "the body never runs");
                assert_eq!(
                    alice, DATUM_PRICE,
                    "ALICE pays for her counter record and no fire"
                );
            }
            false => {
                assert_eq!(
                    (fires, waiting),
                    (1, 0),
                    "with funds the send fires the waiter"
                );
                assert!(stored.is_empty(), "the fired send stores nothing");
                assert_eq!(delivered, vec![vec![int(1)]], "the body runs");
                assert!(
                    alice > DATUM_PRICE.saturating_add(RevAmount::from_u64(SEAL_LIMIT)),
                    "the fire holds the phlo limit of the waiter of ALICE: {alice}"
                );
            }
        }
    }
}

/// Added by R.10 of the replay design and C5 of the cost mapping (items D2 and C5.7, rule R7).
/// A refused hold without a fire of the program stores the anchor alone.
///
/// ALICE sends on `b`, which has no waiter, and her wallet has no funds. The anchor COMM needs
/// her wallet, so the meter refuses the hold. No program fire is left, so the job stores its
/// anchor alone and the send applies nothing. The control run with funds stores the send.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_hold_without_a_program_fire_stores_the_anchor_alone() {
    let send = sends_source("b", &[1]);
    let deploy = Sealed {
        source: &send,
        label: "rrs-r7-alone",
        key: &ALICE,
    };
    for refused in [true, false] {
        let (mut session, space, injections) = queue_session().await;
        let funding: Arc<dyn Funding> = match refused {
            true => Arc::new(Wallets::limited(owner(&ALICE), RevAmount::ZERO)),
            false => Arc::new(Wallets::open()),
        };
        let (played, replayed) = run_sealed(&mut session, &deploy, &injections, funding).await;
        assert!(
            played.result.errors.is_empty(),
            "refused {refused}: {:?}",
            played.result.errors
        );
        assert_eq!(
            replayed, played.metered,
            "refused {refused}: replay holds what play held"
        );
        let signature = space.labels().signature(&played.log);
        let stored = session.records(space.space, &space.b).await.len();
        match refused {
            true => {
                assert_eq!(
                    signature,
                    vec!["C C".to_string()],
                    "the anchor is stored alone"
                );
                assert_eq!(stored, 0, "the send applies nothing");
                assert_eq!(
                    played.metered,
                    Metered::default(),
                    "the meter holds nothing"
                );
            }
            false => {
                assert_eq!(
                    signature.first().map(String::as_str),
                    Some("C C"),
                    "the job starts with its anchor"
                );
                assert_eq!(stored, 1, "with funds the send is stored");
                assert!(
                    played
                        .metered
                        .held
                        .contains_key(&owner(&ALICE).canonical_bytes()),
                    "the anchor COMM holds the wallet of ALICE"
                );
            }
        }
    }
}

/// Added by C5 of the cost mapping (items C5.2 and C1.2). Two jobs of one deploy race for one
/// wallet, and the meter admits one hold.
///
/// ALICE parks two waiters on `a`. BOB sends 1 and 2 on `a` in parallel. Two runs with funds
/// measure what the wallet of ALICE pays for one fire and for two fires. Her limit then admits one
/// fire and not two. One job commits its fire, and the hold of the other job is refused. That job
/// stages again and stores its send, and replay certifies the deploy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn racing_jobs_hold_one_wallet_once() {
    let waiters = waiters_source(2);
    let single = sends_source("a", &[1]);
    let race = sends_source("a", &[1, 2]);
    let park = Sealed {
        source: &waiters,
        label: "rrs-c52-park",
        key: &ALICE,
    };
    let offers = [
        Sealed {
            source: &single,
            label: "rrs-c52-single",
            key: &BOB,
        },
        Sealed {
            source: &race,
            label: "rrs-c52-race",
            key: &BOB,
        },
    ];
    let mut funded = Vec::with_capacity(offers.len());
    for (fires, offer) in [1, 2].into_iter().zip(&offers) {
        let (mut session, space, injections) = queue_session().await;
        run_sealed(&mut session, &park, &injections, Arc::new(Wallets::open())).await;
        let (played, _) =
            run_sealed(&mut session, offer, &injections, Arc::new(Wallets::open())).await;
        assert_eq!(
            comms_on(&played.log, &data_channel(space.space, &space.a)),
            fires,
            "{}: with funds each send fires",
            offer.label
        );
        funded.push(held_of(&played.metered, &ALICE));
    }
    let [one, two] = <[RevAmount; 2]>::try_from(funded).expect("two funded runs");
    let fire = two
        .checked_sub(one)
        .expect("a second fire holds more of the wallet of ALICE");
    assert!(fire > 0, "a fire holds the wallet of ALICE");
    let one_and_half = one.saturating_add(fire.div_u64(2));
    let race_offer = &offers[1];
    for run in 0..RACE_RUNS {
        let (mut session, space, injections) = queue_session().await;
        run_sealed(&mut session, &park, &injections, Arc::new(Wallets::open())).await;
        let funding: Arc<dyn Funding> = Arc::new(Wallets::limited(owner(&ALICE), one_and_half));
        let (raced, replayed) = run_sealed(&mut session, race_offer, &injections, funding).await;
        assert!(
            raced.result.errors.is_empty(),
            "run {run}: {:?}",
            raced.result.errors
        );
        assert_eq!(
            comms_on(&raced.log, &data_channel(space.space, &space.a)),
            1,
            "run {run}: one job fires"
        );
        assert_eq!(
            session.records(space.space, &space.a).await.len(),
            1,
            "run {run}: the refused job stores its send"
        );
        assert_eq!(
            session.parked(space.space, &space.a).await.len(),
            1,
            "run {run}: one waiter is left"
        );
        assert_eq!(
            held_of(&raced.metered, &ALICE),
            one,
            "run {run}: the wallet of ALICE pays for one fire"
        );
        assert_eq!(
            replayed, raced.metered,
            "run {run}: replay holds what play held"
        );
    }
}
