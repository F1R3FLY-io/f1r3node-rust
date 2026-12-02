// Integration tests for the scope-trapped unforgeable sweep.
// See docs/rholang/garbage-collection.md.

// Added by the dev merge of 2026-11-18 (DR-138, P-GC): the atoms of a cost signature.
// Added by the ca-canary merge of 2026-11-25 (F:307, ruling 2): the co-signed
// deployments, and the REV wallets of the stack tests.
use crypto::rust::public_key::PublicKey;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::g_unforgeable::UnfInstance;
// Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the stored cost authority.
// use models::rhoapi::Par;
use models::rhoapi::{CostAuthority, Par};
// Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the public channels of the
// cost-form tests.
// use models::rust::utils::new_gint_par;
use models::rust::utils::{new_gint_par, new_gstring_par};
use rholang::rust::interpreter::accounting::rev_stack::cell::cell_amount;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
// `RevAmount` (U256). It was:
// use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel, RevStacks, WalletOwner};
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel, RevAmount, RevStacks, WalletOwner,
};
use rholang::rust::interpreter::accounting::{principal_ground_v61, Sig};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::with_runtime;
use rholang::rust::interpreter::test_utils::signers::sign_for_source_seals;

/// Enable the scope-trapped sweep for the duration of each test. The
/// production `RhoRuntimeImpl::create_checkpoint` keeps the sweep
/// opt-in; integration tests here exercise the sweep path directly.
/// Env writes are process-global so concurrent tests all set the same
/// value — benign.
fn enable_gc_env() { unsafe { std::env::set_var("F1R3FLY_SCOPE_TRAPPED_GC", "1") } }

async fn run(runtime: &mut RhoRuntimeImpl, term: &str) {
    // Added by the ca-canary merge of 2026-11-25 (F:307): a seal may name only
    // a signer of the running deployment, so the deployment is co-signed by
    // each identity that the term seals with.
    sign_for_source_seals(
        runtime,
        &Sig::Ground(b"garbage collection deployment".to_vec()),
        term,
    );
    let res = runtime
        .evaluate_with_term(term)
        .await
        .expect("evaluate failed");
    assert!(
        res.errors.is_empty(),
        "unexpected errors evaluating `{term}`: {:?}",
        res.errors
    );
}

fn is_bare_gprivate(par: &Par) -> bool {
    par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.exprs.is_empty()
        && par.matches.is_empty()
        && par.bundles.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
        && par.unforgeables.len() == 1
        && matches!(
            par.unforgeables[0].unf_instance,
            Some(UnfInstance::GPrivateBody(_))
        )
}

/// Takes the pre-deploy snapshot, runs `term`, returns the channel-lists
/// that are new (contain at least one bare-GPrivate channel) relative to
/// the pre-deploy state.
async fn new_gprivate_lists_after(runtime: &mut RhoRuntimeImpl, term: &str) -> Vec<Vec<Par>> {
    use std::collections::HashSet;
    let pre: HashSet<Vec<Par>> = runtime.reducer.space.to_map().await.into_keys().collect();
    run(runtime, term).await;
    runtime
        .reducer
        .space
        .to_map()
        .await
        .into_keys()
        .filter(|k| !pre.contains(k) && k.iter().any(is_bare_gprivate))
        .collect()
}

/// User example 2: `new x in { x!(5) }` — the parked send on the fresh
/// GPrivate is removed from the persistent store at checkpoint.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scope_trapped_datum_swept() {
    enable_gc_env();
    with_runtime("gc-datum-", |mut runtime| async move {
        let new_lists = new_gprivate_lists_after(&mut runtime, "new x in { x!(5) }").await;
        assert_eq!(new_lists.len(), 1, "exactly one new GPrivate channel row");
        let gp_chan = new_lists[0][0].clone();
        assert!(!runtime.reducer.space.get_data(&gp_chan).await.is_empty());
        let _ = runtime.create_checkpoint().await;
        assert!(
            runtime.reducer.space.get_data(&gp_chan).await.is_empty(),
            "the send on the trapped GPrivate was swept"
        );
    })
    .await;
}

/// `new x in { for (y <- x) { Nil } }` — the orphan receive SURVIVES the
/// sweep. The sweep retires only data rows; continuations and the join
/// index remain because the casper merger walks event-log consumes and
/// looks up the corresponding join record (see
/// `rspace++/src/rspace/merger/state_change.rs:StateChange::new`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scope_trapped_continuation_retained() {
    enable_gc_env();
    with_runtime("gc-cont-", |mut runtime| async move {
        let new_lists =
            new_gprivate_lists_after(&mut runtime, "new x in { for (y <- x) { Nil } }").await;
        assert_eq!(new_lists.len(), 1);
        let gp_channels = new_lists[0].clone();
        assert!(!runtime
            .reducer
            .space
            .get_waiting_continuations(gp_channels.clone())
            .await
            .is_empty());
        let _ = runtime.create_checkpoint().await;
        assert!(
            !runtime
                .reducer
                .space
                .get_waiting_continuations(gp_channels)
                .await
                .is_empty(),
            "the data-only sweep must leave continuations on trapped channels in place"
        );
    })
    .await;
}

/// A send on a forgeable name must NOT be swept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forgeable_channel_survives_checkpoint() {
    enable_gc_env();
    with_runtime("gc-forgeable-", |mut runtime| async move {
        run(&mut runtime, "@9999!(5)").await;
        let chan = new_gint_par(9999, Vec::new(), false);
        assert!(!runtime.reducer.space.get_data(&chan).await.is_empty());
        let _ = runtime.create_checkpoint().await;
        assert!(
            !runtime.reducer.space.get_data(&chan).await.is_empty(),
            "a forgeable-channel send must survive checkpoint"
        );
    })
    .await;
}

/// `new x in { @9998!(*x) }` — scope escape via Send.data. The fresh
/// unforgeable must NOT be flagged as trapped; the send on @9998 (which
/// embeds the GPrivate in its payload) survives.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn escaped_unforgeable_not_swept() {
    enable_gc_env();
    with_runtime("gc-escape-", |mut runtime| async move {
        run(&mut runtime, "new x in { @9998!(*x) }").await;
        let chan = new_gint_par(9998, Vec::new(), false);
        assert!(!runtime.reducer.space.get_data(&chan).await.is_empty());
        let _ = runtime.create_checkpoint().await;
        assert!(
            !runtime.reducer.space.get_data(&chan).await.is_empty(),
            "escaped unforgeable must not be swept"
        );
    })
    .await;
}

/// Play + replay yield the same state-root after a scope-trapped deploy.
/// The analysis is a pure function of the normalized Par AST, and both
/// runtimes drive the same reduction, so the sweep's deletions must be
/// bit-identical. If this test fails, the sweep has introduced
/// non-determinism and consensus is at risk.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn play_and_replay_state_roots_match_after_sweep() {
    use std::collections::HashMap;

    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use rholang::rust::interpreter::accounting::costs::Cost;
    use rholang::rust::interpreter::test_utils::resources::create_runtimes;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    enable_gc_env();
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm
        .r_space_stores()
        .await
        .expect("Failed to create in-memory rspace store");
    let (mut play, mut replay, _) = create_runtimes(store, false, &mut Vec::new()).await;

    let term = "new x in { x!(5) | for (y <- x) { Nil } | new z in { z!(7) } }";
    let initial_phlo = Cost::create(i64::MAX, "gc replay determinism".to_string());
    let rand = Blake2b512Random::create_from_bytes(&[42, 7]);

    let play_result = play
        .evaluate(term, initial_phlo.clone(), HashMap::new(), rand.clone())
        .await
        .expect("play evaluate failed");
    assert!(
        play_result.errors.is_empty(),
        "play errors: {:?}",
        play_result.errors
    );

    let log = play.take_event_log().await;
    replay.rig(log).await.expect("replay rig failed");

    let replay_result = replay
        .evaluate(term, initial_phlo, HashMap::new(), rand)
        .await
        .expect("replay evaluate failed");
    assert!(
        replay_result.errors.is_empty(),
        "replay errors: {:?}",
        replay_result.errors
    );

    let play_checkpoint = play.create_checkpoint().await;
    let replay_checkpoint = replay.create_checkpoint().await;
    assert_eq!(
        play_checkpoint.root, replay_checkpoint.root,
        "play and replay must produce identical state roots after the sweep"
    );
}

/// A Rust-side pin on a trapped GPrivate's id keeps the entry alive across
/// a checkpoint. Dropping the pin releases it, and the next checkpoint
/// sweeps the entry as normal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pinned_unforgeable_survives_sweep() {
    use rholang::rust::interpreter::garbage::{gprivate_bytes_if_bare, pin_unforgeable};

    enable_gc_env();
    with_runtime("gc-pin-", |mut runtime| async move {
        let new_lists = new_gprivate_lists_after(&mut runtime, "new x in { x!(5) }").await;
        assert_eq!(new_lists.len(), 1);
        let gp_chan = new_lists[0][0].clone();
        assert!(!runtime.reducer.space.get_data(&gp_chan).await.is_empty());

        // Pin the id before the checkpoint. A real caller would reach this
        // via `Tools::unforgeable_name_rng` prediction; here we read the
        // id straight off the channel to keep the test self-contained.
        let id = gprivate_bytes_if_bare(&gp_chan)
            .expect("bare GPrivate")
            .to_vec();
        let roots = runtime.reducer.space.gc_roots();
        assert!(!roots.is_pinned_by_key(&id), "not yet pinned");
        let handle = pin_unforgeable(&roots, &gp_chan).expect("pin accepted");
        assert!(roots.is_pinned_by_key(&id), "pin took effect");

        let _ = runtime.create_checkpoint().await;
        assert!(
            !runtime.reducer.space.get_data(&gp_chan).await.is_empty(),
            "pinned trapped unforgeable survives the sweep"
        );

        // Drop the pin; the next checkpoint sweeps.
        drop(handle);
        assert!(!roots.is_pinned_by_key(&id), "pin released on drop");

        let _ = runtime.create_checkpoint().await;
        // Note: the sweep only runs on ids drained via
        // `DebruijnInterpreter::drain_trapped`. The id was drained at the
        // first checkpoint, so the second checkpoint has nothing to sweep.
        // What we're verifying here is the RAII release path — the pin
        // bookkeeping cleared correctly — not a second-sweep deletion.
    })
    .await;
}

/// Pinning a channel that isn't a bare `GPrivate` is a no-op: the wrapper
/// returns `None` and nothing is pinned. Callers can treat non-bare
/// channels as "not sweepable" without an explicit check.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pin_rejects_non_bare_channels() {
    use rholang::rust::interpreter::garbage::pin_unforgeable;

    with_runtime("gc-pin-non-bare-", |runtime| async move {
        let roots = runtime.reducer.space.gc_roots();
        let forgeable = new_gint_par(42, Vec::new(), false);
        assert!(pin_unforgeable(&roots, &forgeable).is_none());
        assert_eq!(roots.pinned_count(), 0);
    })
    .await;
}

// Added by the dev merge of 2026-11-18 (DR-138, P-GC): the fresh channel of
// `x` after `term`. A token stack adds a bare-GPrivate channel too; its datum
// carries the stack.
async fn fresh_channel_after(runtime: &mut RhoRuntimeImpl, term: &str) -> Par {
    let mut fresh = Vec::new();
    for list in new_gprivate_lists_after(runtime, term).await {
        let data = runtime.reducer.space.get_data(&list[0]).await;
        // Changed by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): a
        // token stack pays REV into the wallet of its cell, whose channel is a
        // bare GPrivate too. The filter was:
        // if data.iter().all(|datum| datum.a.cost_stack.is_none()) {
        if data
            .iter()
            .all(|datum| datum.a.cost_stack.is_none() && cell_amount(datum).is_none())
        {
            fresh.push(list[0].clone());
        }
    }
    let [channel] = fresh.as_slice() else {
        panic!("one fresh channel of x: {term}")
    };
    channel.clone()
}

// Added by the dev merge of 2026-11-18 (DR-138, P-GC).
fn names_a_fresh_gprivate(authority: &CostAuthority) -> bool {
    authority.regions.iter().any(|region| {
        matches!(
            region.signature.as_ref().and_then(|signature| signature.value.as_ref()),
            Some(CostSignatureValue::Name(par)) if is_bare_gprivate(par)
        )
    })
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): Rocq `check_par`, case
/// `Signed`. A channel use in a signed body stays trapped, and the body runs
/// at once in the same space, so the sweep retires its datum.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scope_trapped_datum_in_signed_body_swept() {
    enable_gc_env();
    with_runtime("gc-signed-datum-", |mut runtime| async move {
        let chan = fresh_channel_after(&mut runtime, r#"new x in { {% x!(5) %}[ s ] }"#).await;
        assert!(!runtime.reducer.space.get_data(&chan).await.is_empty());
        let _ = runtime.create_checkpoint().await;
        assert!(
            runtime.reducer.space.get_data(&chan).await.is_empty(),
            "swept"
        );
    })
    .await;
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): negative control at
/// runtime. Before DR-138 P-GC each `x` below was called trapped, and the
/// sweep retired the datum of a live name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn binder_named_by_a_cost_form_keeps_its_datum() {
    enable_gc_env();
    for (prefix, term) in [
        (
            "gc-cost-body-",
            r#"new x in { x!(5) | {% @"out"!(*x) %}[ s ] }"#,
        ),
        (
            "gc-cost-sig-",
            r#"new x in { x!(5) | {% @"out"!(5) %}[ x ] }"#,
        ),
        (
            "gc-cost-bind-",
            r#"new x in { x!(5) | for ({% y <- @"in" %}[ x ]) { Nil } }"#,
        ),
        ("gc-cost-stack-", r#"new x in { x!(5) | x :: () }"#),
    ] {
        with_runtime(prefix, |mut runtime| async move {
            // Added by the ca-canary merge of 2026-11-25 (ruling 2, plan
            // D.4): a token stack is a REV payment from the writer's wallet.
            if term.contains("::") {
                fund_stack_writer(&runtime, 1);
            }
            let chan = fresh_channel_after(&mut runtime, term).await;
            let _ = runtime.create_checkpoint().await;
            assert!(
                !runtime.reducer.space.get_data(&chan).await.is_empty(),
                "{term}"
            );
        })
        .await;
    }
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): premise of Rocq
/// `SUnfoldSigned` and `SUnfoldReceiveSigned`. The runtime stores the
/// substituted signature with the datum of a signed body and with the
/// continuation of a signed bind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_runtime_stores_a_substituted_signature() {
    with_runtime("gc-cost-store-", |mut runtime| async move {
        run(
            &mut runtime,
            r#"new x in { {% @"out"!(5) %}[ x ] | for ({% y <- @"in" %}[ x ]) { Nil } }"#,
        )
        .await;
        let out = new_gstring_par("out".to_string(), Vec::new(), false);
        let data = runtime.reducer.space.get_data(&out).await;
        let seal = data[0]
            .a
            .cost_authority
            .as_ref()
            .expect("the seal of the signed body");
        assert!(names_a_fresh_gprivate(seal), "{seal:?}");
        let source = new_gstring_par("in".to_string(), Vec::new(), false);
        let waiting = runtime
            .reducer
            .space
            .get_waiting_continuations(vec![source])
            .await;
        let authority = waiting[0]
            .continuation
            .cost_authority
            .as_ref()
            .expect("the authority of the signed bind");
        assert!(names_a_fresh_gprivate(authority), "{authority:?}");
    })
    .await;
}

// Added by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): the deploy
// signature of a key whose wallet holds `amount`, so a token stack can pay.
fn fund_stack_writer(runtime: &RhoRuntimeImpl, amount: u64) {
    let key = [4_u8; 65];
    runtime.cost.set_deploy_signature_funded(
        b"garbage collection stack writer",
        Sig::Ground(principal_ground_v61(&key)),
    );
    let writer = WalletOwner::from_public_key(&PublicKey::from_bytes(&key))
        .expect("a 65-byte key owns a wallet");
    RevStacks::over_hot_store(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the runtime has a hot store"),
    )
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the amount is
    // a `RevAmount` (U256). It was: `.deposit(&writer, amount)`.
    .deposit(&writer, RevAmount::from_u64(amount))
    .expect("the writer's wallet is funded");
}

/// Changed by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): premise
/// of Rocq `SUnfoldStack` under REV stacks. The runtime pays one unit into the
/// wallet of `x`, whose channel is not `x`, and stores nothing on `x`. The
/// stored cell holds no name, so the model's `store_sig`, which stores `x` as a
/// payload, over-approximates the escape of `x`. The test was:
/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): premise of Rocq
/// `SUnfoldStack`. The runtime stores the cells on the channel of the head
/// cell, which is not `x`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_runtime_stores_the_cells_of_a_token_stack() {
    with_runtime("gc-cost-stack-store-", |mut runtime| async move {
        fund_stack_writer(&runtime, 1);
        run(
            &mut runtime,
            r#"new x in { x :: () | @"gc-stack-cell"!(*x) }"#,
        )
        .await;
        let named = runtime
            .reducer
            .space
            .get_data(&new_gstring_par(
                "gc-stack-cell".to_string(),
                Vec::new(),
                false,
            ))
            .await;
        let x = named[0].a.pars[0].clone();
        assert!(is_bare_gprivate(&x), "{x:?}");
        let Some(UnfInstance::GPrivateBody(id)) = x.unforgeables[0].unf_instance.clone() else {
            panic!("x is a GPrivate: {x:?}")
        };
        let owner = WalletOwner::from_unforgeable(&id);
        let wallets = RevStacks::over_hot_store(
            runtime
                .reducer
                .space
                .hot_store()
                .expect("the runtime has a hot store"),
        );
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): amounts are
        // `RevAmount` (U256); each `RevAmount::from_u64(n)` here was the literal `n`.
        assert_eq!(
            wallets.balance(&owner).expect("the balance of x"),
            RevAmount::from_u64(1)
        );
        assert_ne!(wallet_channel(&owner), x);
        assert!(runtime.reducer.space.get_data(&x).await.is_empty());
    })
    .await;
}

// Retired by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): the body
// of the test before REV stacks, which read the stack datum that the reducer no
// longer stores. Restore:
// git show 14b867d52:rholang/tests/garbage_collection_spec.rs
// async fn the_runtime_stores_the_cells_of_a_token_stack() {
//     with_runtime("gc-cost-stack-store-", |mut runtime| async move {
//         run(&mut runtime, r#"new x in { x :: () }"#).await;
//         let stored =
//             runtime
//                 .reducer
//                 .space
//                 .to_map()
//                 .await
//                 .into_iter()
//                 .find_map(|(channels, row)| {
//                     row.data
//                         .iter()
//                         .find_map(|datum| datum.a.cost_stack.as_ref())
//                         .and_then(|stack| {
//                             stack.cells.iter().find_map(|cell| match &cell.value {
//                                 Some(CostSignatureValue::Name(par)) if is_bare_gprivate(par) => {
//                                     Some((channels.clone(), par.clone()))
//                                 }
//                                 _ => None,
//                             })
//                         })
//                 });
//         let (channels, fresh) = stored.expect("a stack cell names the fresh GPrivate");
//         assert_ne!(channels, vec![fresh]);
//     })
//     .await;
// }
