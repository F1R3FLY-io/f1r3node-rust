// OPT-P workloads W1..W7: each runs in process, played and replayed, with a
// size parameter. The harness asserts play and replay reach the same
// post-state root (so a workload is a valid measurement target, not a
// behaviour change) and reports, per workload, the counts it can read in the
// workspace: COMMs, guard charges, seal phlo, and the perf-counters snapshot
// (zero until Sessions Q/R/S add call sites on top of the perf-counters
// feature). Times are not measured here; they run on Meredith's hosts.
//
// Gated on f1r3lang-ddl because W3/W4/W6 install and use a theory. Run the
// correctness tests with:
//   cargo test -p rholang --features f1r3lang-ddl --test opt_workloads
// Run the baseline count report with:
//   cargo test -p rholang --features "f1r3lang-ddl shared/perf-counters" \
//     --test opt_workloads -- --ignored --nocapture baseline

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
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::replay_charged;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use rspace_plus_plus::rspace::trace::Log;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use shared::rust::perf_counters::{self, Snapshot};

const ALICE: [u8; 65] = [4; 65];

// A fresh seed per deploy; see `run`.
static DEPLOY_SEED: AtomicU64 = AtomicU64::new(1);
const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const THEORY: &str = "RegexNullable";

// For W9 (term size). A Monoid Elem term is built from `One` ("1", one
// constructor) and `Mult` ("(x*y)"); a right-nested chain of m Mults has
// 2m+1 constructors, so k in {3,31,127} is m in {1,15,63}.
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
const PAD: &str = "                    ";
const RETURNS_YES: &str = "c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> \
                           RegexNullable:Computation`nReturn(yes,nNil)`)";

fn pattern(text: &str) -> String {
    format!("RegexNullable:Pattern`{text}{PAD}`")
}

struct Limit(AtomicU64);
impl Funding for Limit {
    fn gates(&self, _record: &SealRecord) -> bool { true }
    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => self.0.load(Ordering::Relaxed),
            _ => 1_000_000_000_000_000,
        }
    }
}
// The deployer/seal wallet must cover each COMM's hold (phlo_limit*price plus
// overhead, ~1e9+130 per COMM). Fund it well above any workload's total so
// `seal::holds_comm` admits the COMM in play; at 1e9 the holds were refused
// and COMMs silently never fired.
fn limit(phlo: u64) -> Arc<Limit> { Arc::new(Limit(AtomicU64::new(phlo))) }
fn phlo() -> Cost { Cost::create(1_000_000_000, "opt workloads".to_string()) }

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

fn env() -> HashMap<String, Par> {
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId { public_key: ALICE.to_vec() })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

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
                phlo_limit: 1_000_000_000,
            })
            .await;
        self.runtime.set_funding(Some(meter));
    }
    fn seal_phlo(&self) -> u64 {
        // All seal payers, not only unforgeable ones. An earlier
        // unforgeable-only filter excluded the produce-storage charge, which
        // rides the deployer's public-key wallet, so every workload's seal
        // column under-reported (see P-006); summing all payers is correct.
        self.runtime.cost.comm_ledger().take_work().iter().map(|(_, p)| p).sum()
    }
}

struct Pair {
    play: Side,
    replay: Side,
}

#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    produces: usize,
    consumes: usize,
    comms: usize,
    guard_charges: usize,
    seal_phlo: u64,
    cost: u64,
    counters: Snapshot,
}

impl Pair {
    async fn new() -> Pair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) = Space::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let play = create_rho_runtime(space, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
            .await
            .expect("play runtime");
        let replay = create_replay_rho_runtime(replay, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
            .await
            .expect("replay runtime");
        play.set_seal_records(true);
        replay.set_seal_records(true);
        let mut pair = Pair { play: Side { runtime: play }, replay: Side { runtime: replay } };
        let root = pair.play.runtime.create_checkpoint().await.root;
        pair.replay.runtime.reset(&root).await.unwrap();
        pair
    }

    async fn roots(&mut self) -> (Blake2b256Hash, Blake2b256Hash) {
        (
            self.play.runtime.create_checkpoint().await.root,
            self.replay.runtime.create_checkpoint().await.root,
        )
    }

    // Play then replay one deploy; assert equal post-state; return its counts.
    // Each deploy draws a fresh seed, so `new` names never collide across
    // deploys in one runtime (a fixed seed makes them repeat and piles data
    // up on shared channels). Play and replay share the one seed.
    async fn run(&mut self, source: &str, _seed: u8) -> Counts {
        let d = DEPLOY_SEED.fetch_add(1, Ordering::Relaxed);
        let bytes = d.to_be_bytes();
        self.play.prepare(d as u8, MembraneMeter::play(limit(1_000_000_000_000_000))).await;
        perf_counters::reset();
        let before = perf_counters::snapshot();
        let result = self
            .play
            .runtime
            .evaluate(source, phlo(), env(), Blake2b512Random::create_from_bytes(&bytes))
            .await
            .expect("play runs");
        let counters = perf_counters::snapshot().since(&before);
        assert!(result.errors.is_empty(), "deploy {d} play errors: {:?}", result.errors);
        let log = self.play.runtime.take_event_log().await;
        let counts = Counts {
            produces: log.iter().filter(|e| matches!(e, Event::IoEvent(IOEvent::Produce(_)))).count(),
            consumes: log.iter().filter(|e| matches!(e, Event::IoEvent(IOEvent::Consume(_)))).count(),
            comms: log.iter().filter(|e| matches!(e, Event::Comm(_))).count(),
            guard_charges: guard_charges(&log),
            seal_phlo: self.play.seal_phlo(),
            cost: result.cost.value as u64,
            counters,
        };

        self.replay.prepare(d as u8, MembraneMeter::replay(limit(1_000_000_000_000_000))).await;
        let replayed = replay_charged(
            &mut self.replay.runtime,
            log,
            source,
            phlo(),
            env(),
            Blake2b512Random::create_from_bytes(&bytes),
        )
        .await
        .expect("replay runs");
        assert!(replayed.errors.is_empty(), "deploy {d} replay errors: {:?}", replayed.errors);
        self.replay.runtime.check_replay_data().await.expect("replay uses every event");
        let (play, replay) = self.roots().await;
        assert_eq!(play, replay, "post-state root after deploy {d}");
        counts
    }

    async fn install(&mut self, seed: u8) -> Counts {
        self.run(&install_source(THEORY, REGEX), seed).await
    }
}

fn guard_charges(log: &Log) -> usize {
    log.iter()
        .map(|e| match e {
            Event::IoEvent(IOEvent::Produce(p)) => p.guard_charges.len(),
            Event::IoEvent(IOEvent::Consume(c)) => c.guard_charges.len(),
            _ => 0,
        })
        .sum()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---- workload sources -----------------------------------------------------

fn install_source(name: &str, theory: &str) -> String {
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(theory.as_bytes())
    )
}

// W1: n plain COMMs in a wide par, each on its own channel.
fn w1(n: usize) -> String {
    let parts: Vec<String> = (0..n)
        .map(|i| format!(r#"@"c{i}"!({i}) | for (@x <- @"c{i}") {{ @"w1-done"!(x) }}"#))
        .collect();
    format!("new _unused in {{ {} }}", parts.join(" | "))
}

// W2: n sealed COMMs under one seal, with a compound continuation body.
fn w2(n: usize) -> String {
    let parts: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"@"s{i}"!({i}) | for (@x <- @"s{i}" where {{% true %}}[t1]) {{ @"w2-a"!(x) | @"w2-b"!(x + 1) }}"#
            )
        })
        .collect();
    format!("new t1 in {{ {} }}", parts.join(" | "))
}

// W5: n where-receives with a boolean guard, fired by arrival.
fn w5(n: usize) -> String {
    let parts: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"for (@x <- @"g{i}" where {{% x == {i} %}}[t1]) {{ @"w5-done"!(x) }} | @"g{i}"!({i})"#
            )
        })
        .collect();
    format!("new t1 in {{ {} }}", parts.join(" | "))
}

// W4: n sends and receives of theory terms on a typed channel.
fn w4(n: usize) -> String {
    let parts: Vec<String> = (0..n)
        .flat_map(|i| {
            [
                format!(r#"for (@{THEORY}:Pattern`${{c}}{PAD}` <- s) {{ @"w4-done{i}"!(true) }}"#),
                format!("s!({})", pattern(".*")),
            ]
        })
        .collect();
    format!("new s : {THEORY}, t1 in {{ {} }}", parts.join(" | "))
}

// W6: n where-receives with a generated-logic condition on a typed channel.
fn w6(n: usize) -> String {
    let parts: Vec<String> = (0..n)
        .flat_map(|i| {
            [
                format!(
                    r#"for (@{THEORY}:Pattern`${{c}}{PAD}` <- s where {{% {RETURNS_YES} %}}[t1]) {{ @"w6-done{i}"!(true) }}"#
                ),
                format!("s!({})", pattern(".*")),
            ]
        })
        .collect();
    format!("new s : {THEORY}, t1 in {{ {} }}", parts.join(" | "))
}

// W7: a mixed block — plain, sealed, and boolean-guarded COMMs together.
fn w7(n: usize) -> String {
    format!(
        "new t1 in {{ {} | {} | {} }}",
        {
            let p: Vec<String> = (0..n).map(|i| format!(r#"@"m{i}"!({i}) | for (@x <- @"m{i}") {{ @"w7-plain"!(x) }}"#)).collect();
            p.join(" | ")
        },
        {
            let p: Vec<String> = (0..n).map(|i| format!(r#"@"ms{i}"!({i}) | for (@x <- @"ms{i}" where {{% true %}}[t1]) {{ @"w7-seal"!(x) }}"#)).collect();
            p.join(" | ")
        },
        {
            let p: Vec<String> = (0..n).map(|i| format!(r#"for (@x <- @"mg{i}" where {{% x == {i} %}}[t1]) {{ @"w7-guard"!(x) }} | @"mg{i}"!({i})"#)).collect();
            p.join(" | ")
        },
    )
}

// A Monoid Elem term with `k` constructors (k odd: k = 2m+1 Mults around
// One), e.g. k=3 -> "(1*1)", k=5 -> "(1*(1*1))".
fn monoid_term(k: usize) -> String {
    let m = k.saturating_sub(1) / 2;
    let mut t = "1".to_string();
    for _ in 0..m {
        t = format!("(1*{t})");
    }
    t
}

// W9: n sends and receives of a Monoid term of k constructors, each pair on
// its own typed channel. Exercises term size, which W1-W8 do not. The
// receive pattern is the same ground term, so each pair fires one COMM.
fn w9(n: usize, k: usize) -> String {
    let term = monoid_term(k);
    let parts: Vec<String> = (0..n)
        .map(|i| {
            format!(
                "new s{i} : Monoid in {{ s{i}!(Monoid:Elem`{term}`) | for (@Monoid:Elem`{term}` <- s{i}) {{ @\"w9-done{i}\"!(true) }} }}"
            )
        })
        .collect();
    parts.join(" | ")
}

// W8: n data on one channel with a single waiting receive, for Q's suspect 1
// (a receive's search matches every stored datum on its channel). The one
// receive matches only the highest value, so its search scans all n data.
fn w8(n: usize) -> String {
    let sends: Vec<String> = (0..n).map(|i| format!(r#"@"w8c"!({i})"#)).collect();
    format!(
        r#"new _unused in {{ {} | for (@{} <- @"w8c") {{ @"w8-done"!(true) }} }}"#,
        sends.join(" | "),
        n.saturating_sub(1)
    )
}

// W10: n data on one channel with a receive that matches EVERY datum (a bare
// variable pattern), for Q. Where W8's pattern matches only one datum, here
// all n are matches, so the pass sees n candidates and the search matches
// every stored datum.
fn w10(n: usize) -> String {
    let sends: Vec<String> = (0..n).map(|i| format!(r#"@"w10c"!({i})"#)).collect();
    format!(
        r#"new _unused in {{ {} | for (@x <- @"w10c") {{ @"w10-done"!(x) }} }}"#,
        sends.join(" | ")
    )
}

// W11: a two-channel join with n data on one channel and a single send
// arriving on the other, for Q. Two deploys over SHARED named channels so the
// join is genuinely waiting when the send lands, and only the second deploy is
// measured. Deploy 1 (`w11_setup`) installs the join and parks n data on c1;
// c2 is empty, so nothing fires. Deploy 2 (`W11_SEND`) sends one datum on c2,
// which is the measured event: a send arriving at a waiting join, searching
// the product of c1's n data with c2's one datum (n combinations). In a single
// deploy the receive is reduced after the sends, so it would instead measure a
// receive arriving at a join — the thing Q flagged.
fn w11_setup(n: usize) -> String {
    let sends: Vec<String> = (0..n).map(|i| format!(r#"@"w11c1"!({i})"#)).collect();
    format!(
        r#"{} | for (@x <- @"w11c1" & @y <- @"w11c2") {{ @"w11-done"!(x) }}"#,
        sends.join(" | ")
    )
}

const W11_SEND: &str = r#"@"w11c2"!(0)"#;

// ---- correctness: each workload plays and replays to the same root --------

#[tokio::test]
async fn w1_plain_comms_play_and_replay() {
    let mut pair = Pair::new().await;
    let _ = pair.run(&w1(8), 1).await;
}

#[tokio::test]
async fn w2_sealed_comms_play_and_replay() {
    let mut pair = Pair::new().await;
    let _ = pair.run(&w2(8), 1).await;
}

#[tokio::test]
async fn w3_theory_install_small_and_large() {
    let mut pair = Pair::new().await;
    let _ = pair.install(1).await;
}

#[tokio::test]
async fn w4_theory_terms_on_typed_channels() {
    let mut pair = Pair::new().await;
    pair.install(1).await;
    let _ = pair.run(&w4(4), 2).await;
}

#[tokio::test]
async fn w5_boolean_guard_by_arrival() {
    let mut pair = Pair::new().await;
    let _ = pair.run(&w5(8), 1).await;
}

#[tokio::test]
async fn w6_generated_logic_condition() {
    let mut pair = Pair::new().await;
    pair.install(1).await;
    let _ = pair.run(&w6(4), 2).await;
}

#[tokio::test]
async fn w7_mixed_block() {
    let mut pair = Pair::new().await;
    let _ = pair.run(&w7(4), 1).await;
}

#[tokio::test]
async fn w8_data_on_one_channel_with_one_receive() {
    let mut pair = Pair::new().await;
    let _ = pair.run(&w8(8), 1).await;
}

#[tokio::test]
async fn w9_term_size_pairs() {
    let mut pair = Pair::new().await;
    let _ = pair.run(&install_source("Monoid", MONOID), 1).await;
    let counts = pair.run(&w9(2, 31), 2).await;
    assert!(counts.comms > 0, "W9 fires a COMM per pair");
}

#[tokio::test]
async fn w10_receive_matches_every_datum() {
    let mut pair = Pair::new().await;
    let counts = pair.run(&w10(8), 1).await;
    assert!(counts.comms > 0, "W10 fires a COMM");
}

#[tokio::test]
async fn w11_join_with_arriving_send() {
    let mut pair = Pair::new().await;
    let setup = pair.run(&w11_setup(8), 1).await;
    assert_eq!(setup.comms, 0, "W11 setup parks the join; nothing fires until c2 arrives");
    let counts = pair.run(W11_SEND, 2).await;
    assert!(counts.comms > 0, "W11's join fires on the arriving send");
}

// ---- baseline: per-workload counts, printed ------------------------------

#[tokio::test]
#[ignore = "OPT-P baseline counts; run with --ignored --nocapture and shared/perf-counters"]
async fn baseline() {
    let sizes = [1usize, 8, 32, 64];
    println!("perf-counters compiled in: {}", perf_counters::enabled());
    for size in sizes {
        report("W1", &w1(size), size, false).await;
        report("W2", &w2(size), size, false).await;
        report("W5", &w5(size), size, false).await;
        report("W7", &w7(size), size, false).await;
        report("W8", &w8(size), size, false).await;
        report("W10", &w10(size), size, false).await;
        report("W11", &w11_setup(size), size, false).await;
    }
    for size in [1usize, 4, 16] {
        report("W3", "", size, true).await;
        report("W4", &w4(size), size, true).await;
        report("W6", &w6(size), size, true).await;
    }
    // W9 varies term size k (constructors), not the pair count; its own loop
    // installs Monoid. Four pairs each, so comms is 4 at every k.
    for k in [3usize, 31, 127] {
        let mut pair = Pair::new().await;
        pair.run(&install_source("Monoid", MONOID), 1).await;
        let counts = pair.run(&w9(4, k), 2).await;
        assert!(counts.comms > 0, "W9 k={k} fired no COMM in play");
        print!(
            "W9 k={k}: produces={} consumes={} comms={} guard_charges={} seal_phlo={} cost={}",
            counts.produces, counts.consumes, counts.comms, counts.guard_charges, counts.seal_phlo, counts.cost
        );
        for (cname, value) in counts.counters.rows() {
            if value != 0 {
                print!(" {cname}={value}");
            }
        }
        println!();
    }
}

async fn report(name: &str, source: &str, size: usize, needs_theory: bool) {
    let mut pair = Pair::new().await;
    if needs_theory {
        pair.install(1).await;
    }
    let counts = if name == "W3" {
        let mut last = Counts::default();
        for _ in 0..size {
            last = pair.install(9).await;
        }
        last
    } else if name == "W11" {
        // Deploy 1 parks the join + n data (uncounted); deploy 2 is the
        // measured send arriving at the waiting join. `source` is the setup.
        pair.run(source, 1).await;
        pair.run(W11_SEND, 2).await
    } else {
        pair.run(source, 2).await
    };
    // W3 is a theory install (no user COMM); every other workload is meant
    // to fire at least one COMM in play. A zero here is the holds_comm
    // starvation Session Q found, not a real measurement.
    if name != "W3" {
        assert!(counts.comms > 0, "{name} size={size} fired no COMM in play (holds_comm starvation?)");
    }
    print!(
        "{name} size={size}: produces={} consumes={} comms={} guard_charges={} seal_phlo={} cost={}",
        counts.produces, counts.consumes, counts.comms, counts.guard_charges, counts.seal_phlo, counts.cost
    );
    for (cname, value) in counts.counters.rows() {
        if value != 0 {
            print!(" {cname}={value}");
        }
    }
    println!();
}
