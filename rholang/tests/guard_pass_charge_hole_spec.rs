//! OPT-P item 4 — settling Session Q's Q-01 ("a persistent datum taken by
//! two binds is decided by the search and never priced by the arrival pass")
//! at the rholang surface.
//!
//! The RSpace-level mechanism is confirmed by two unit tests on the exact
//! functions Q-01 cites:
//!   * rspace++ guard_pass.rs::tests::
//!       the_pass_refuses_two_binds_on_one_channel_taking_the_same_datum
//!     — `is_candidate` requires distinct datum indices, so the pass never
//!       prices a candidate that takes one datum for two binds on a channel.
//!   * rspace++ space_matcher.rs::tests::
//!       dfs_admits_one_persistent_datum_for_two_binds_on_one_channel
//!     — `dfs_over_matches` does not put a persistent datum in `used`, so the
//!       search admits exactly that candidate.
//! Together they are the asymmetry: refused by the pass (never priced),
//! admitted by the search (commits). Because guard pricing happens only in
//! the pass, the guard decision that admits such a COMM is charged nothing.
//!
//! This file settles reachability from rholang SOURCE. Q-01 predicts the
//! behaviour for the term
//!     for (@x <- @"q" & @y <- @"q" where {% x == y %}[t1]) { ... } | @"q"!!(1)
//! but that term does not parse: the front end rejects a join whose two
//! binds name the SAME channel literally. The hole is therefore not
//! reachable through a literal same-channel join. It IS expressible through
//! aliasing — two distinct bind variables that resolve to one channel at
//! runtime — which the parser accepts; that is the form a reproduction must
//! use. (Driving the aliased form to a committed, charged COMM needs the
//! seal/funding path and is not settled here.)

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{create_rho_runtime, RhoRuntime, RhoRuntimeImpl};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

type Space = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
static SEED: AtomicU64 = AtomicU64::new(1);

async fn runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, _) = Space::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
    create_rho_runtime(space, Arc::new(HashMap::new()), true, &mut Vec::new(), ExternalServices::noop())
        .await
        .expect("runtime")
}

async fn errors_of(r: &RhoRuntimeImpl, src: &str) -> Vec<String> {
    let seed = SEED.fetch_add(1, Ordering::Relaxed);
    let out = r
        .evaluate(src, Cost::create(i64::MAX, "q01".to_string()), HashMap::new(), Blake2b512Random::create_from_bytes(&seed.to_be_bytes()))
        .await
        .expect("evaluation runs");
    out.errors.iter().map(|e| e.to_string()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn q01_literal_same_channel_join_is_a_parser_error() {
    let r = runtime().await;
    // Q-01's exact predicted term.
    let errors = errors_of(
        &r,
        r#"new t1 in { for (@x <- @"q" & @y <- @"q" where {% x == y %}[t1]) { @"q01-done"!(x) } | @"q"!!(1) }"#,
    )
    .await;
    assert!(
        errors.iter().any(|e| e.contains("same channel")),
        "a literal same-channel join must be rejected by the parser, got: {errors:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn q01_aliased_same_channel_join_parses() {
    let r = runtime().await;
    // Two distinct bind variables u, v that resolve to one channel c: the
    // parser's same-channel check is syntactic and does not catch this, so
    // the join installs a two-binds-on-one-channel consume at runtime — the
    // form that reaches the RSpace-level hole.
    let errors = errors_of(
        &r,
        r#"new c, a, b, t1 in {
             c!!(1) | a!(*c) | b!(*c) |
             for (u <- a & v <- b) {
               for (@x <- u & @y <- v where {% x == y %}[t1]) { @"q01-done"!(x) }
             }
           }"#,
    )
    .await;
    // The parser accepts it: no parser error and, in particular, no
    // same-channel rejection. (A later reduce error from the minimal
    // deployer env here is not a parse failure and is not the point.)
    assert!(
        !errors.iter().any(|e| e.contains("Parser error") || e.contains("same channel")),
        "the aliased same-channel join must not be rejected by the parser, got: {errors:?}"
    );
}
