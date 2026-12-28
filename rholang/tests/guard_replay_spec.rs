use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::{create_runtimes, replay_charged};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, GuardCharge, IOEvent};
use rspace_plus_plus::rspace::trace::Log;

const ALICE: [u8; 65] = [4; 65];
const RICH: u64 = 1_000_000;
const POOR: u64 = 15;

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

struct OwnWallet;

impl Funding for OwnWallet {
    fn gates(&self, record: &SealRecord) -> bool {
        matches!(record.owner, WalletOwner::Unforgeable(_))
    }

    fn limit(&self, _wallet: &WalletOwner) -> RevAmount { RevAmount::from(RICH) }
}

fn limit(phlo: u64) -> Arc<Limit> { Arc::new(Limit(AtomicU64::new(phlo))) }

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

fn phlo() -> Cost { Cost::create(i64::MAX, "guard replay spec".to_string()) }

async fn prepare(runtime: &RhoRuntimeImpl, seed: u8, meter: Arc<MembraneMeter>) {
    prepare_at(runtime, seed, meter, 1).await
}

async fn prepare_at(runtime: &RhoRuntimeImpl, seed: u8, meter: Arc<MembraneMeter>, price: u64) {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![seed],
            cosigners: vec![],
            phlo_price: price,
            phlo_limit: 1_000_000,
        })
        .await;
    runtime.set_funding(Some(meter));
}

fn guard_work(runtime: &RhoRuntimeImpl) -> u64 {
    runtime
        .cost
        .comm_ledger()
        .take_work()
        .into_iter()
        .filter(|(surface, _)| {
            surface.as_ref().is_some_and(|surface| {
                matches!(
                    WalletOwner::from_canonical_bytes(&surface.owner),
                    Some(WalletOwner::Unforgeable(_))
                )
            })
        })
        .map(|(_, phlo)| phlo)
        .sum()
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

fn comms(log: &Log) -> usize {
    log.iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count()
}

fn rewrite(log: &mut Log, change: impl Fn(&mut Vec<GuardCharge>)) {
    for event in log.iter_mut() {
        match event {
            Event::IoEvent(IOEvent::Produce(produce)) => change(&mut produce.guard_charges),
            Event::IoEvent(IOEvent::Consume(consume)) => change(&mut consume.guard_charges),
            _ => {}
        }
    }
}

struct Pair {
    play: RhoRuntimeImpl,
    replay: RhoRuntimeImpl,
}

struct Played {
    log: Log,
    work: u64,
    source: String,
    seed: u8,
}

impl Pair {
    async fn new() -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let store = kvm.r_space_stores().await.expect("stores");
        let (play, replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
        play.set_seal_records(true);
        replay.set_seal_records(true);
        Pair { play, replay }
    }

    async fn play(&mut self, source: &str, seed: u8, funds: u64) -> Played {
        prepare(&self.play, seed, MembraneMeter::play(limit(funds))).await;
        let result = self
            .play
            .evaluate(
                source,
                phlo(),
                env(),
                Blake2b512Random::create_from_bytes(&[seed]),
            )
            .await
            .expect("play runs");
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        Played {
            log: self.play.take_event_log().await,
            work: guard_work(&self.play),
            source: source.to_string(),
            seed,
        }
    }

    async fn play_within(
        &mut self,
        source: &str,
        seed: u8,
        price: u64,
        counter: i64,
    ) -> Result<Played, (Played, String)> {
        prepare_at(
            &self.play,
            seed,
            MembraneMeter::play(Arc::new(OwnWallet)),
            price,
        )
        .await;
        let result = self
            .play
            .evaluate(
                source,
                Cost::create(counter, "guard replay spec".to_string()),
                env(),
                Blake2b512Random::create_from_bytes(&[seed]),
            )
            .await
            .expect("play runs");
        let played = Played {
            log: self.play.take_event_log().await,
            work: guard_work(&self.play),
            source: source.to_string(),
            seed,
        };
        match result.errors.is_empty() {
            true => Ok(played),
            false => Err((played, format!("{:?}", result.errors))),
        }
    }

    async fn replay_within(
        &mut self,
        played: &Played,
        price: u64,
        counter: i64,
    ) -> Result<(), String> {
        prepare_at(
            &self.replay,
            played.seed,
            MembraneMeter::replay(Arc::new(OwnWallet)),
            price,
        )
        .await;
        let result = replay_charged(
            &mut self.replay,
            played.log.clone(),
            &played.source,
            Cost::create(counter, "guard replay spec".to_string()),
            env(),
            Blake2b512Random::create_from_bytes(&[played.seed]),
        )
        .await
        .map_err(|error| format!("{error:?}"))?;
        if !result.errors.is_empty() {
            return Err(format!("the term failed: {:?}", result.errors));
        }
        self.replay
            .check_replay_data()
            .await
            .map_err(|error| format!("{error:?}"))
    }

    async fn replay(&mut self, played: &Played, log: Log, funds: u64) -> Result<u64, String> {
        prepare(
            &self.replay,
            played.seed,
            MembraneMeter::replay(limit(funds)),
        )
        .await;
        let result = replay_charged(
            &mut self.replay,
            log,
            &played.source,
            phlo(),
            env(),
            Blake2b512Random::create_from_bytes(&[played.seed]),
        )
        .await
        .map_err(|error| format!("{error:?}"))?;
        if !result.errors.is_empty() {
            return Err(format!("{:?}", result.errors));
        }
        self.replay
            .check_replay_data()
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok(guard_work(&self.replay))
    }

    async fn step(&mut self, source: &str, seed: u8, funds: u64) -> Played {
        let played = self.play(source, seed, funds).await;
        let work = self
            .replay(&played, played.log.clone(), funds)
            .await
            .expect("replay accepts play's log");
        assert_eq!(work, played.work, "guard phlo counted, deploy {seed}");
        self.same_state(seed).await;
        played
    }

    async fn roots(&mut self) -> (Blake2b256Hash, Blake2b256Hash) {
        (
            self.play.create_checkpoint().await.root,
            self.replay.create_checkpoint().await.root,
        )
    }

    async fn same_state(&mut self, seed: u8) {
        let (play, replay) = self.roots().await;
        assert_eq!(play, replay, "post-state hash after deploy {seed}");
    }

    async fn fired(&self, name: &str) -> usize {
        self.play
            .get_data(&RhoString::create_par(name.to_string()))
            .await
            .len()
    }
}

const ONE: &str = r#"new t1 in { for(@r <- @"c" where {% r == 1 %}[t1]) { @"fired"!(true) } }"#;
const TWO: &str = r#"new t1 in {
  for(@r <- @"c" where {% r == 1 %}[t1]) { @"one"!(r) } |
  for(@r <- @"c" where {% r == 2 %}[t1]) { @"two"!(r) } |
  for(@r <- @"c" where {% r >= 1 %}[t1]) { @"any"!(r) }
}"#;
const SEND_1: &str = r#"@"c"!(1)"#;
const SEND_2: &str = r#"@"c"!(2)"#;

#[tokio::test]
async fn play_and_replay_give_equal_post_state_hashes_over_64_runs() {
    for run in 0..64 {
        let mut pair = Pair::new().await;
        pair.step(TWO, 1, RICH).await;
        let starved = pair.step(SEND_2, 2, POOR).await;
        assert!(
            charges(&starved.log).iter().any(|charge| charge.starved),
            "run {run}: {:?}",
            charges(&starved.log)
        );
        let recovered = pair.step(SEND_1, 3, RICH).await;
        assert!(charges(&recovered.log).iter().all(|charge| !charge.starved));
        pair.step(SEND_2, 4, RICH).await;
        pair.step(SEND_1, 5, POOR).await;
        pair.step(SEND_2, 6, RICH).await;
    }
}

#[tokio::test]
async fn an_underfunded_receive_is_drained_and_starved_in_play_and_replay() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let starved = pair.step(SEND_1, 2, POOR).await;
    let record = charges(&starved.log);
    assert_eq!(record.len(), 1);
    assert!(record[0].starved);
    assert!(record[0].phlo > 0 && record[0].phlo as u64 <= POOR);
    assert_eq!(starved.work, record[0].phlo as u64);
    assert_eq!(pair.fired("fired").await, 0);
}

#[tokio::test]
async fn a_starved_receive_recovers_when_its_payer_is_refunded_in_play_and_replay() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let starved = pair.step(SEND_2, 2, POOR).await;
    assert!(charges(&starved.log)[0].starved);
    let recovered = pair.step(SEND_1, 3, RICH).await;
    let record = charges(&recovered.log);
    assert_eq!(record.len(), 1);
    assert!(!record[0].starved);
    assert_eq!(comms(&recovered.log), 1);
    assert_eq!(pair.fired("fired").await, 1);
    assert_eq!(pair.fired("c").await, 1);
}

#[tokio::test]
async fn a_recovered_receive_fires_only_with_the_send_that_arrives() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let starved = pair.step(SEND_1, 2, POOR).await;
    assert!(charges(&starved.log)[0].starved);

    let refunding = pair.step(SEND_2, 3, RICH).await;
    let record = charges(&refunding.log);
    assert_eq!(record.len(), 1);
    assert!(!record[0].starved);
    assert_eq!(comms(&refunding.log), 0);
    assert_eq!(pair.fired("fired").await, 0);
    assert_eq!(pair.fired("c").await, 2, "the refunding send is stored");

    let matching = pair.step(SEND_1, 4, RICH).await;
    assert_eq!(charges(&matching.log)[0].phlo * 2, record[0].phlo);
    let arrived = matching
        .log
        .iter()
        .find_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => Some(produce.hash.clone()),
            _ => None,
        })
        .expect("the send is logged");
    let consumed: Vec<Blake2b256Hash> = matching
        .log
        .iter()
        .filter_map(|event| match event {
            Event::Comm(comm) => Some(comm.produces.iter().map(|p| p.hash.clone())),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(consumed, vec![arrived]);
    assert_eq!(pair.fired("fired").await, 1);
    assert_eq!(pair.fired("c").await, 2, "the two earlier sends still wait");
}

#[tokio::test]
async fn a_record_of_an_early_stop_replays_as_valid_with_the_smaller_charge_and_no_comm() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let stopped = pair.play(SEND_1, 2, POOR).await;
    assert_eq!(comms(&stopped.log), 0);
    let work = pair
        .replay(&stopped, stopped.log.clone(), RICH)
        .await
        .expect("a payer that could cover more does not make the record invalid");
    assert_eq!(work, stopped.work);
    pair.same_state(2).await;

    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let stopped = pair.play(SEND_1, 2, POOR).await;
    let mut at_once = stopped.log.clone();
    rewrite(&mut at_once, |record| {
        for charge in record.iter_mut() {
            charge.phlo = 0;
        }
    });
    let work = pair
        .replay(&stopped, at_once, RICH)
        .await
        .expect("a stop before the first operation is a valid record");
    assert_eq!(work, 0);
    pair.same_state(2).await;
}

async fn refused(change: impl Fn(&mut Vec<GuardCharge>), send: &str, funds: u64) -> String {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let played = pair.play(send, 2, funds).await;
    let mut forged = played.log.clone();
    rewrite(&mut forged, change);
    pair.replay(&played, forged, RICH)
        .await
        .expect_err("replay refuses the record")
}

#[tokio::test]
async fn a_record_that_charges_more_than_the_guard_work_is_refused() {
    let error = refused(
        |record| record.iter_mut().for_each(|c| c.phlo += 1),
        SEND_1,
        RICH,
    )
    .await;
    assert!(error.contains("SearchMismatch"), "{error}");
}

#[tokio::test]
async fn a_record_that_charges_less_without_a_stop_is_refused() {
    let error = refused(
        |record| record.iter_mut().for_each(|c| c.phlo -= 1),
        SEND_2,
        RICH,
    )
    .await;
    assert!(error.contains("SearchMismatch"), "{error}");
}

#[tokio::test]
async fn a_record_of_a_stop_inside_an_operation_is_refused() {
    let error = refused(
        |record| record.iter_mut().for_each(|c| c.phlo += 1),
        SEND_1,
        POOR,
    )
    .await;
    assert!(error.contains("SearchMismatch"), "{error}");
}

#[tokio::test]
async fn a_record_of_a_stop_at_the_full_cost_is_refused() {
    let error = refused(
        |record| record.iter_mut().for_each(|c| c.starved = true),
        SEND_2,
        RICH,
    )
    .await;
    assert!(error.contains("SearchMismatch"), "{error}");
}

#[tokio::test]
async fn an_arrival_that_omits_its_guard_charge_is_refused() {
    let error = refused(|record| record.clear(), SEND_2, RICH).await;
    assert!(error.contains("SearchMismatch"), "{error}");
}

#[tokio::test]
async fn a_charge_for_work_that_is_not_in_the_run_is_refused() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let genuine = pair.step(SEND_2, 2, RICH).await;
    let charge = charges(&genuine.log)[0].clone();
    let played = pair.play(r#"@"elsewhere"!(1)"#, 3, RICH).await;
    let mut forged = played.log.clone();
    rewrite(&mut forged, |record| record.push(charge.clone()));
    let error = pair
        .replay(&played, forged, RICH)
        .await
        .expect_err("replay refuses the record");
    assert!(error.contains("SearchMismatch"), "{error}");
}

#[tokio::test]
async fn a_recorded_charge_that_the_payer_does_not_cover_is_refused() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let played = pair.play(SEND_2, 2, RICH).await;
    let error = pair
        .replay(&played, played.log.clone(), POOR)
        .await
        .expect_err("replay refuses the record");
    assert!(error.contains("does not cover"), "{error}");
}

#[tokio::test]
async fn an_arrival_at_a_starved_receive_with_an_empty_payer_records_nothing_and_replays() {
    let mut pair = Pair::new().await;
    pair.step(ONE, 1, RICH).await;
    let first = pair.step(SEND_1, 2, 0).await;
    assert_eq!(charges(&first.log).len(), 1);
    assert!(charges(&first.log)[0].starved);
    let later = pair.step(SEND_1, 3, 0).await;
    assert!(charges(&later.log).is_empty());
    assert_eq!(later.work, 0);
    assert_eq!(pair.fired("fired").await, 0);

    let played = pair.play(SEND_1, 4, 0).await;
    let mut forged = played.log.clone();
    let receive = charges(&first.log)[0].receive.clone();
    rewrite(&mut forged, |record| {
        record.push(GuardCharge {
            receive: receive.clone(),
            phlo: 0,
            starved: true,
        })
    });
    let error = pair
        .replay(&played, forged, 0)
        .await
        .expect_err("replay refuses an entry that records nothing");
    assert!(error.contains("SearchMismatch"), "{error}");
}

const OWN: &str = r#"for(@r <- @"c" where r == 1) { @"fired"!(true) }"#;

async fn after(receive: &str, price: u64) -> Pair {
    let mut pair = Pair::new().await;
    let played = pair
        .play_within(receive, 1, price, i64::MAX)
        .await
        .map_err(|(_, error)| error)
        .expect("the receive is issued");
    pair.replay_within(&played, price, i64::MAX)
        .await
        .expect("the receive replays");
    pair.same_state(1).await;
    pair
}

async fn smallest_counter_for_the_send(receive: &str, price: u64) -> i64 {
    for counter in 1..400 {
        let mut pair = after(receive, price).await;
        if pair.play_within(SEND_1, 2, price, counter).await.is_ok() {
            return counter;
        }
    }
    panic!("no counter below 400 lets the send run");
}

#[tokio::test]
async fn a_deploy_whose_own_wallet_pays_a_guard_is_stopped_at_its_own_limit() {
    let enough = smallest_counter_for_the_send(OWN, 1).await;
    let mut stopped = None;
    for counter in (1..enough).rev() {
        let mut pair = after(OWN, 1).await;
        if let Err((played, error)) = pair.play_within(SEND_1, 2, 1, counter).await {
            if charges(&played.log).iter().any(|charge| charge.starved) {
                stopped = Some((pair, played, error, counter));
                break;
            }
        }
    }
    let (mut pair, played, error, counter) =
        stopped.expect("below its limit the deploy's own guard starves");
    let record = charges(&played.log);
    assert_eq!(record.len(), 1);
    assert!(
        record[0].phlo <= counter,
        "{:?} within {counter}",
        record[0]
    );
    assert_eq!(comms(&played.log), 0);
    assert!(error.contains("OutOfPhlogistons"), "{error}");
    assert_eq!(pair.fired("fired").await, 0);

    let replayed = pair
        .replay_within(&played, 1, counter)
        .await
        .expect_err("the term runs out of phlo in replay as it did in play");
    assert!(
        replayed.starts_with("the term failed") && replayed.contains("OutOfPhlogistons"),
        "the walk accepts the record and the term fails as in play: {replayed}"
    );

    let mut pair = after(OWN, 1).await;
    let funded = pair
        .play_within(SEND_1, 2, 1, enough)
        .await
        .map_err(|(_, error)| error)
        .expect("the send runs at its limit");
    assert!(!charges(&funded.log)[0].starved);
    pair.replay_within(&funded, 1, enough)
        .await
        .expect("the record replays as valid");
    pair.same_state(2).await;
    assert_eq!(pair.fired("fired").await, 1);
}

#[tokio::test]
async fn the_counter_does_not_bound_a_guard_with_a_separate_payer() {
    let counter = smallest_counter_for_the_send(ONE, 1).await;
    let mut pair = after(ONE, 1).await;
    let played = pair
        .play_within(SEND_1, 2, 1, counter)
        .await
        .map_err(|(_, error)| error)
        .expect("the send runs inside its limit");
    let record = charges(&played.log);
    assert_eq!(record.len(), 1);
    assert!(!record[0].starved, "{:?}", record[0]);
    pair.replay_within(&played, 1, counter)
        .await
        .expect("the record replays as valid");
    pair.same_state(2).await;
    assert_eq!(pair.fired("fired").await, 1);
}

#[tokio::test]
async fn at_price_zero_the_counter_does_not_bound_the_guard() {
    let counter = smallest_counter_for_the_send(OWN, 0).await;
    let mut pair = after(OWN, 0).await;
    let played = pair
        .play_within(SEND_1, 2, 0, counter)
        .await
        .map_err(|(_, error)| error)
        .expect("the send runs inside its limit");
    let record = charges(&played.log);
    assert_eq!(record.len(), 1);
    assert!(!record[0].starved, "{:?}", record[0]);
    pair.replay_within(&played, 0, counter)
        .await
        .expect("the record replays as valid");
    pair.same_state(2).await;
    assert_eq!(pair.fired("fired").await, 1);
}
