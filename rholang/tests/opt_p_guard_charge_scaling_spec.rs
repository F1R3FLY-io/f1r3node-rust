//! OPT-P item 2 — settling Session R's quadratic guard-charge finding on
//! this branch, in play and in replay.
//!
//! N equal data on one channel and a single guarded receive that never fires
//! (a repeated-hole equality pattern). R measured guard phlo growing as N²
//! while allocations grow linearly. The mechanism is the per-arrival search
//! pre-charge (`SearchWork::of_guard`, charged in `search_charge::charge`
//! before the search): it is computed from the channel's data count, data
//! sizes and the guard's size, so each arrival is charged in proportion to
//! EVERY datum then on the channel, not only the newly arrived one. Over N
//! arrivals of N equal data that is O(N²·datum-size); the per-datum guard
//! price itself is linear in the datum's size and independent of N.
//!
//! Classification: (a) every arrival charged for every candidate. Not (b) —
//! a single guard decision's price tracks one datum's size, not the channel
//! size. Diverges from the stated by-arrival intent (each arrival pays for
//! its new candidates only), so it is a charging discrepancy, not intended.
//!
//! This test pins the shape (guard delta super-linear in N; play and replay
//! charge identically) so a by-arrival fix must flatten it to linear.
//!
//! Run:
//!   cargo test -p rholang --features f1r3lang-ddl \
//!     --test opt_p_guard_charge_scaling_spec -- --nocapture

#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{BindPattern, GDeployerId, GUnforgeable, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::Event;

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
static SEED: AtomicU64 = AtomicU64::new(1);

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

fn phlo() -> Cost {
    Cost::create(i64::MAX, "opt-p guard scaling".to_string())
}

struct Pair {
    play: RhoRuntimeImpl,
    replay: RhoRuntimeImpl,
}
impl Pair {
    async fn new() -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) = Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let play = create_rho_runtime(space, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
            .await
            .expect("play");
        let replay = create_replay_rho_runtime(replay, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
            .await
            .expect("replay");
        let mut pair = Pair { play, replay };
        let root = pair.play.create_checkpoint().await.root;
        pair.replay.reset(&root).await.unwrap();
        pair
    }

    // Each deploy gets its own seed, so `new` names do not collide across
    // deploys in one runtime. Returns (play_cost, replay_cost).
    async fn run(&mut self, source: &str) -> (i64, i64) {
        let seed = SEED.fetch_add(1, Ordering::Relaxed);
        let rand = Blake2b512Random::create_from_bytes(&seed.to_be_bytes());
        let played = self
            .play
            .evaluate(source, phlo(), HashMap::new(), rand.clone())
            .await
            .expect("play runs");
        assert!(played.errors.is_empty(), "play errors: {:?}", played.errors);
        let log = self.play.take_event_log().await;
        let replayed = replay_charged(&mut self.replay, log, source, phlo(), HashMap::new(), rand)
            .await
            .expect("replay runs");
        assert!(replayed.errors.is_empty(), "replay errors: {:?}", replayed.errors);
        self.replay.check_replay_data().await.expect("replay uses every event");
        (played.cost.value, replayed.cost.value)
    }
}

fn install_deploy() -> String {
    let hex: String = MONOID.bytes().map(|b| format!("{b:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("Monoid", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed"!(r) }}
           }}"#
    )
}

// A Monoid Elem term of k constructors (k odd): right-nested Mults.
fn term_k(k: usize) -> String {
    let m = k.saturating_sub(1) / 2;
    let mut t = "1".to_string();
    for _ in 0..m {
        t = format!("(1*{t})");
    }
    t
}

// Storage-charge trace (P-006): a large term sent and immediately consumed
// (transient) vs sent and left on the channel (stays), vs a persistent send.
// If a staying datum costs ~2.5 phlo/stored byte while the transient one is
// cheap, storage is charged for what remains, not for a send that is
// consumed in the same deploy.
// Fresh installed runtime, one deploy, play only: returns (cost, comms) so
// each storage case is isolated (no datum carried over from a prior case).
async fn measure(source: &str) -> (i64, usize) {
    let mut pair = Pair::new().await;
    pair.run(&install_deploy()).await;
    let seed = SEED.fetch_add(1, Ordering::Relaxed);
    let out = pair
        .play
        .evaluate(source, phlo(), HashMap::new(), Blake2b512Random::create_from_bytes(&seed.to_be_bytes()))
        .await
        .expect("runs");
    assert!(out.errors.is_empty(), "errors: {:?}", out.errors);
    let log = pair.play.take_event_log().await;
    let comms = log.iter().filter(|e| matches!(e, Event::Comm(_))).count();
    (out.cost.value, comms)
}

struct Wallet(u64);
impl Funding for Wallet {
    fn gates(&self, _r: &SealRecord) -> bool {
        true
    }
    fn limit(&self, _w: &WalletOwner) -> RevAmount {
        self.0 as RevAmount
    }
}

// Same as `measure` but with seal records on and a funded deployer wallet —
// the mode the node runs and that opt_workloads/W9 uses. Returns (cost,
// comms, seal_phlo).
async fn measure_sealed(source: &str) -> (i64, usize, u64) {
    const ALICE: [u8; 65] = [4; 65];
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, _) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let mut play = create_rho_runtime(space, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
        .await
        .expect("play");
    play.set_seal_records(true);
    play.set_deploy_data(DeployData {
        timestamp: 1,
        deployer_id: PublicKey::from_bytes(&ALICE),
        deploy_id: vec![7],
        cosigners: vec![],
        phlo_price: 1,
        phlo_limit: 1_000_000_000,
    })
    .await;
    play.set_funding(Some(MembraneMeter::play(Arc::new(Wallet(1_000_000_000_000_000)))));
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId { public_key: ALICE.to_vec() })),
        }],
        ..Par::default()
    };
    let env = HashMap::from([("rho:system:deployerId".to_string(), id)]);
    // install Monoid on this runtime
    let s0 = SEED.fetch_add(1, Ordering::Relaxed);
    play.evaluate(&install_deploy(), phlo(), env.clone(), Blake2b512Random::create_from_bytes(&s0.to_be_bytes()))
        .await
        .expect("install");
    play.take_event_log().await;
    let s1 = SEED.fetch_add(1, Ordering::Relaxed);
    let out = play
        .evaluate(source, Cost::create(1_000_000_000, "storage".to_string()), env, Blake2b512Random::create_from_bytes(&s1.to_be_bytes()))
        .await
        .expect("runs");
    assert!(out.errors.is_empty(), "errors: {:?}", out.errors);
    let log = play.take_event_log().await;
    let comms = log.iter().filter(|e| matches!(e, Event::Comm(_))).count();
    // All seal payers, not only unforgeable ones: the deployer's wallet is a
    // public-key owner, so an unforgeable-only filter hid the real charge.
    let seal_phlo: u64 = play.cost.comm_ledger().take_work().iter().map(|(_, p)| p).sum();
    (out.cost.value, comms, seal_phlo)
}

// Node's path (seal records, funded wallet), keeping the meter handle so the
// wallet hold can be read. Returns every ledger a deploy touches here:
// (deploy cost, seal work, wallet hold). Settlement is a casper-crate concern
// and not part of this interpreter deploy (addressed by reading in P-006).
async fn ledgers_sealed(source: &str) -> (i64, u64, u64) {
    const ALICE: [u8; 65] = [4; 65];
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, _) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    let mut play = create_rho_runtime(space, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
        .await
        .expect("play");
    play.set_seal_records(true);
    play.set_deploy_data(DeployData {
        timestamp: 1,
        deployer_id: PublicKey::from_bytes(&ALICE),
        deploy_id: vec![7],
        cosigners: vec![],
        phlo_price: 1,
        phlo_limit: 1_000_000_000,
    })
    .await;
    let meter = MembraneMeter::play(Arc::new(Wallet(1_000_000_000_000_000)));
    play.set_funding(Some(meter.clone()));
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId { public_key: ALICE.to_vec() })),
        }],
        ..Par::default()
    };
    let env = HashMap::from([("rho:system:deployerId".to_string(), id)]);
    let s0 = SEED.fetch_add(1, Ordering::Relaxed);
    play.evaluate(&install_deploy(), phlo(), env.clone(), Blake2b512Random::create_from_bytes(&s0.to_be_bytes()))
        .await
        .expect("install");
    play.take_event_log().await;
    play.cost.comm_ledger().take_work();
    meter.take();
    let s1 = SEED.fetch_add(1, Ordering::Relaxed);
    let out = play
        .evaluate(source, Cost::create(1_000_000_000, "storage".to_string()), env, Blake2b512Random::create_from_bytes(&s1.to_be_bytes()))
        .await
        .expect("runs");
    assert!(out.errors.is_empty(), "errors: {:?}", out.errors);
    let seal: u64 = play.cost.comm_ledger().take_work().iter().map(|(_, p)| p).sum();
    let hold: u64 = meter.take().held.values().sum();
    (out.cost.value, seal, hold)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn storage_ledgers_for_a_staying_datum_sealed() {
    // The node's path: seal records on, funded wallet, a 127-constructor datum
    // (28,718 stored bytes) left waiting. Report every ledger that moves,
    // against an empty deploy as the baseline.
    let t = term_k(127);
    let (bc, bs, bh) = ledgers_sealed("Nil").await;
    let (sc, ss, sh) = ledgers_sealed(&format!("new s : Monoid in {{ s!(Monoid:Elem`{t}`) }}")).await;
    let (pc, ps, ph) = ledgers_sealed(&format!("new s : Monoid in {{ s!!(Monoid:Elem`{t}`) }}")).await;
    println!("LEDGERS baseline(Nil):      cost={bc} seal={bs} hold={bh}");
    println!("LEDGERS stay(s!(T)):        cost={sc} seal={ss} hold={sh}");
    println!("LEDGERS persist(s!!(T)):    cost={pc} seal={ps} hold={ph}");
    println!("LEDGERS staying datum is 28,718 stored bytes; deltas vs baseline: stay cost={} seal={} hold={}", sc - bc, ss as i64 - bs as i64, sh as i64 - bh as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn storage_charge_trace() {
    for k in [3usize, 31, 127] {
        let t = term_k(k);
        let transient = format!("new s : Monoid in {{ s!(Monoid:Elem`{t}`) | for (@Monoid:Elem`{t}` <- s) {{ @\"d\"!(true) }} }}");
        let stay = format!("new s : Monoid in {{ s!(Monoid:Elem`{t}`) }}");
        let persist = format!("new s : Monoid in {{ s!!(Monoid:Elem`{t}`) }}");
        let (tc, tcomms) = measure(&transient).await;
        let (sc, scomms) = measure(&stay).await;
        let (pc, pcomms) = measure(&persist).await;
        println!("STORAGE no-seal k={k}: transient(cost={tc} comms={tcomms}) stay(cost={sc} comms={scomms}) persist(cost={pc} comms={pcomms})");
        let (tcs, tcommss, tsp) = measure_sealed(&transient).await;
        let (scs, scommss, ssp) = measure_sealed(&stay).await;
        let (pcs, pcommss, psp) = measure_sealed(&persist).await;
        println!("STORAGE seal   k={k}: transient(cost={tcs} comms={tcommss} seal={tsp}) stay(cost={scs} comms={scommss} seal={ssp}) persist(cost={pcs} comms={pcommss} seal={psp})");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_of_a_guarded_receive_grows_quadratically_in_candidates() {
    let mut pair = Pair::new().await;
    let (p, r) = pair.run(&install_deploy()).await;
    assert_eq!(p, r, "install charges the same on play and replay");

    // Datum of a fixed size; the guard is a repeated hole (requires the two
    // halves equal), so the receive never fires.
    let datum = "s!(Monoid:Elem`((1*1)*((1*1)*1))`)";
    let program = |candidates: usize, pattern: &str| {
        let sends = vec![datum.to_string(); candidates].join(" | ");
        format!("new s : Monoid in {{ {sends} | for(@Monoid:Elem`{pattern}` <- s) {{ @\"fired\"!(true) }} }}")
    };

    // Range kept where the small fixed datum stays in the quadratic regime;
    // Session R's canonical run (f1r3lang_opt_r_runtime.rs, 65-constructor
    // data) shows the same N² growth out to N=16.
    let mut deltas = Vec::new();
    for candidates in [1usize, 2, 4, 8] {
        let (gp, gr) = pair.run(&program(candidates, "(${f}*${f})")).await;
        let (np, nr) = pair.run(&program(candidates, "(${f}*1)")).await;
        assert_eq!(gp, gr, "guarded: play and replay charge the same (candidates={candidates})");
        assert_eq!(np, nr, "no-guard: play and replay charge the same (candidates={candidates})");
        let delta = gp - np; // guard-attributable phlo
        println!("candidates={candidates} guard_phlo={gp} no_guard_phlo={np} guard_delta={delta}");
        deltas.push((candidates, delta));
    }

    // The guard-attributable phlo is super-linear in N: doubling N more than
    // doubles it. By-arrival charging would keep it linear.
    let d1 = deltas[0].1 as f64;
    let d_last = deltas[deltas.len() - 1].1 as f64; // N = 8
    assert!(
        d_last > 16.0 * d1,
        "guard delta must be super-linear in candidates (N=8 vs N=1 ~64x quadratic, ~8x linear): d1={d1}, d8={d_last}"
    );
    // The per-doubling growth factor must exceed the ~2x a linear charge
    // would show; quadratic gives ~4x.
    for w in deltas.windows(2) {
        let (n0, a) = (w[0].0 as f64, w[0].1 as f64);
        let (n1, b) = (w[1].0 as f64, w[1].1 as f64);
        let ratio = b / a;
        assert!(
            ratio > 3.0,
            "doubling candidates {n0}->{n1} multiplied guard phlo by {ratio:.2}; a linear charge would be ~2x, quadratic ~4x"
        );
    }
}
