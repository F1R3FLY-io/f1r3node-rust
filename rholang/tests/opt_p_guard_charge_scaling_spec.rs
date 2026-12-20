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
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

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
