//! Added by G3 (DR-135): a fired body runs in the context of its seal (plan
//! S3, rules R1, A1 and R11).
//!
//! With an owner binding, a fired owner body opens the regions of its owner
//! at the owner's price. A system body runs for its caller: its residue
//! records the caller, and a process that it holds runs for the caller. An
//! owner on a client lane, and a run without a binding, keep the behavior of
//! dev: the body runs for the running deployment at its price.
//!
//! Each scenario is a sequence of runs on one tuple space. Each run has its
//! own signer and price, so a stored region tells which context opened it.
//!
//! Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a system body has
//! no caller. It runs in residue mode with no owner, and so does a process that it receives: the
//! running deployment pays (F:267, F:530). Its residue records no caller. A process that an owner
//! body receives runs under the owner's membrane at the owner's price, now and in a later firing
//! of a receive that the body stored (F:305). No region records a caller, and no term is held.

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
// Added by the ca-canary merge of 2026-11-25 (F:307): the signature of a held name.
use models::rhoapi::cost_signature;
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the deployer's name
// of term 2.
use models::rhoapi::g_unforgeable::UnfInstance;
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no region records a caller.
// It was:
// use models::rhoapi::{CostCaller, CostRegion, CostSignature};
use models::rhoapi::{CostRegion, CostSignature};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
use models::rhoapi::{GPrincipalId, GUnforgeable};
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use models::rust::utils::new_gstring_par;
// Added by G3 (DR-135, S4).
// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no test reads the rejected row of
// held work. It was:
// use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationCompletion;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

use super::*;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the 32-byte stored price and the BigInt
// value of a U256 amount.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no test builds a
// caller or a held price. It was:
// use crate::rust::interpreter::accounting::authority::{stored_price, stored_price_bytes};
use crate::rust::interpreter::accounting::authority::stored_price;
// Changed by G3 (DR-135, S4): the owners of these tests have purses.
// use crate::rust::interpreter::accounting::authority::{
//     is_unit_cost_signature, sig_to_cost_signature,
// };
// use crate::rust::interpreter::accounting::owner_funding::{
//     OwnerFundingBinding, OwnerPurseSet, OwnerTable,
// };
use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, is_unit_cost_signature, sig_to_cost_signature,
};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): identity (i), the
// persistent rekey and the kind of a COMM row.
use crate::rust::interpreter::accounting::authority::{
    has_origin_identity, rekeyed_key, AuthorityByteEventKind,
};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the data-only mask of
// a COMM row.
use crate::rust::interpreter::accounting::byte_receipts::data_only_bit;
// Added by G3 (DR-135, S4): the refusals of held work and of a stack.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no work is held, so no test reads
// the refused attempt of held work. It was:
// use crate::rust::interpreter::accounting::native_phlo_rules::{
//     NativeAttemptStage, NativeBudgetAttempt,
// };
use crate::rust::interpreter::accounting::native_phlo_rules::NativeAttemptStage;
// Changed by G3 (DR-135, S4): the purses of the owners (the old import is
// above).
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the key ground of the
// deployer of term 2.
use crate::rust::interpreter::accounting::principal_ground_v61;
use crate::rust::interpreter::accounting::test_support::exact;
// Added by G3 (DR-135, S4).
// Changed by the ca-canary merge of 2026-11-25 (ruling 2): the only test that read a stack datum
// on a signature channel is retired. It was:
// use crate::rust::interpreter::accounting::SignatureChannel;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use crate::rust::interpreter::test_utils::resources::create_runtimes;

/// The price of the run that stores an owner's process.
const STORE_PRICE: u64 = 7;
/// The price of the run that fires a stored process.
const FIRE_PRICE: u64 = 11;
/// The price of a later run that fires residue.
const LATER_PRICE: u64 = 13;

// Changed by the ca-canary merge of 2026-11-25 (F:307): the owner check refuses a seal that
// names a wallet that is neither a signer of the running membrane nor held by it. Each role is
// co-signed by the spelled identities that the seals of these tests name, and it keeps its own
// base atom, so its lane never equals the lane of a seal. The roles were:
// fn storer() -> Sig { Sig::Ground(vec![1]) }
// fn firer() -> Sig { Sig::Ground(vec![2]) }
// fn later_firer() -> Sig { Sig::Ground(vec![3]) }
fn storer() -> Sig { cosigned(vec![1]) }

fn firer() -> Sig { cosigned(vec![2]) }

fn later_firer() -> Sig { cosigned(vec![3]) }

/// Added by the ca-canary merge of 2026-11-25 (F:307): the base atom `ground`, co-signed by
/// every spelled identity that the seals of these tests name.
fn cosigned(ground: Vec<u8>) -> Sig {
    ["owner", "sender", "other_sender", "caller", "w", "client"]
        .into_iter()
        .fold(Sig::Ground(ground), |signature, name| {
            Sig::And(
                Box::new(signature),
                Box::new(Sig::Ground(canon_ground(name))),
            )
        })
}

/// The signature that the surface signature `[ name ]` gives.
fn named(name: &str) -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(canon_ground(name))).expect("a ground signature")
}

fn signature_of(signer: &Sig) -> CostSignature {
    sig_to_cost_signature(signer).expect("a ground signature")
}

// Changed by G3 (DR-135, S4): S4 refuses the work of an owner that cannot
// pay, so the owners of these runs have purses with budgets. S3 located no
// purse.
// /// The purse locator of these tests. S3 locates no purse.
// fn no_purse(_: &CostSignature) -> Option<OwnerPurseSet> { None }
/// The purse locator of these tests: each signature is one purse, whose
/// custody is the lane of the signature.
fn test_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

/// Added by G3 (DR-135, S4): the budget of a funded owner of these tests.
const FUNDED: u64 = u64::MAX / 4;

/// Added by G3 (DR-135, S4): every signature that owns or holds work in
/// these tests.
fn test_owners() -> Vec<CostSignature> {
    let mut owners: Vec<CostSignature> =
        ["owner", "sender", "other_sender", "caller", "w", "client"]
            .into_iter()
            .map(named)
            .collect();
    owners.extend(
        [storer(), firer(), later_firer(), fourth()]
            .iter()
            .map(signature_of),
    );
    owners
}

/// Added by G3 (DR-135, S4): a binding whose client lanes are the lanes of
/// `client` and whose full table lists `budgets`.
fn funded_binding(client: &[Sig], budgets: &[(CostSignature, u64)]) -> Arc<OwnerFundingBinding> {
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = budgets
        .iter()
        .map(|(signature, budget)| {
            let custody = cost_signature_to_sig(signature)
                .expect("a canonical signature")
                .lane_hash();
            (custody, OwnerTableEntry {
                // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1
                // owner-table switch): the entry has no signature and a funded byte of
                // false. It was: `signature: signature.clone(),`
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a table budget is a U256
                // token amount (D1); the helper keeps its u64 budgets and widens them. It was:
                // `budget: *budget,`
                budget: U256::from_u64(*budget),
                funded: false,
            })
        })
        .collect();
    entries.sort_by_key(|(custody, _)| *custody);
    let room = entries.len();
    Arc::new(OwnerFundingBinding::new(
        client.iter().map(Sig::lane_hash).collect(),
        test_purse,
        OwnerTable::new(entries, room).expect("distinct custody keys"),
    ))
}

// Changed by G3 (DR-135, S4): every owner of these tests can pay.
// /// A binding whose client lanes are the lanes of `client`.
// fn binding(client: &[Sig]) -> Arc<OwnerFundingBinding> {
//     Arc::new(OwnerFundingBinding::new(
//         client.iter().map(Sig::lane_hash).collect(),
//         no_purse,
//         OwnerTable::empty(0),
//     ))
// }
/// A binding whose client lanes are the lanes of `client`. Every owner of
/// these tests has the budget `FUNDED`.
fn binding(client: &[Sig]) -> Arc<OwnerFundingBinding> {
    let budgets: Vec<(CostSignature, u64)> = test_owners()
        .into_iter()
        .map(|signature| (signature, FUNDED))
        .collect();
    funded_binding(client, &budgets)
}

async fn fresh_runtime() -> RhoRuntimeImpl {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
}

/// Plays `term` natively for `signer` at `price`, with `binding` when it is
/// set.
async fn play(
    runtime: &mut RhoRuntimeImpl,
    deploy: &[u8],
    signer: Sig,
    price: u64,
    binding: Option<Arc<OwnerFundingBinding>>,
    term: &str,
) {
    runtime.cost.set_deploy_signature_funded(deploy, signer);
    let config = priced_config(1_000_000, [1; 4], price);
    let config = match binding {
        Some(binding) => config.with_owner_funding(binding),
        None => config,
    };
    let evaluation = runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
            None,
            config,
        )
        .await
        .expect("the native evaluation runs");
    assert!(
        evaluation.errors.is_empty(),
        "{}: {:?}",
        String::from_utf8_lossy(deploy),
        evaluation.errors
    );
}

/// Evaluates `term` as system work, as genesis does: without a native
/// configuration and for the Unit signature. Its unsigned surfaces open Unit
/// regions, so its stored processes carry system seals (DR-101).
async fn evaluate_as_system(runtime: &mut RhoRuntimeImpl, deploy: &[u8], term: &str) {
    runtime.cost.set_deploy_signature_funded(deploy, Sig::Unit);
    let evaluation = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
        )
        .await
        .expect("the system evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
}

fn channel(name: &str) -> models::rhoapi::Par {
    new_gstring_par(name.to_string(), Vec::new(), false)
}

/// The seal regions of the one datum on `name`.
async fn datum_seal(runtime: &RhoRuntimeImpl, name: &str) -> Vec<CostRegion> {
    let data = runtime.get_data(&channel(name)).await;
    assert_eq!(data.len(), 1, "one datum stays on {name}");
    data[0]
        .a
        .cost_authority
        .clone()
        .expect("the stored datum has a seal")
        .regions
}

/// The seal regions of the one continuation on `name`.
async fn continuation_seal(runtime: &RhoRuntimeImpl, name: &str) -> Vec<CostRegion> {
    let continuations = runtime.get_continuations(vec![channel(name)]).await;
    assert_eq!(continuations.len(), 1, "one continuation waits on {name}");
    continuations[0]
        .continuation
        .cost_authority
        .clone()
        .expect("the stored continuation has a seal")
        .regions
}

/// The signature and price of each region.
fn openers(regions: &[CostRegion]) -> Vec<(CostSignature, u64)> {
    regions
        .iter()
        .map(|region| {
            (
                region.signature.clone().expect("a region signature"),
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a region price is stored
                // as 32 big-endian bytes (D4). The helper decodes it and narrows the small test
                // price to the u64 of its callers.
                // region.price,
                u64::try_from(exact(
                    stored_price(&region.price).expect("a 32-byte region price"),
                ))
                .expect("a small test price"),
            )
        })
        .collect()
}

fn is_system(regions: &[CostRegion]) -> bool {
    !regions.is_empty()
        && regions.iter().all(|region| {
            is_unit_cost_signature(region.signature.as_ref().expect("a region signature"))
        })
}

/// The binding of a run of `runner`: none when `extra` is none, else a
/// binding whose client lanes are the lanes of `runner` and of `extra`.
fn run_binding(runner: &Sig, extra: Option<&[Sig]>) -> Option<Arc<OwnerFundingBinding>> {
    extra.map(|extra| {
        let mut client = Vec::with_capacity(1 + extra.len());
        client.push(runner.clone());
        client.extend_from_slice(extra);
        binding(&client)
    })
}

/// Two stored bodies that `SIGNER` seals. The first receive has a signed
/// bind, so its body is unsigned. The second receive is signed, so uniform
/// signing signs its body too.
const STORED_BODIES: &str = r#"
for ({% @n <- @"g3-bind-in" %}[ SIGNER ]) { @"g3-bind-out"!(n) } |
{% for (@n <- @"g3-signed-in") { @"g3-signed-out"!(n) } %}[ SIGNER ]
"#;

/// What the two fired bodies of `STORED_BODIES` store: the signature and
/// price of the region of each datum that a body sends.
struct OwnerBodyOutcome {
    /// The unsigned send of the body of the signed bind. It opens a region
    /// of the context in which the body runs.
    bind_body: Vec<(CostSignature, u64)>,
    /// The signed send of the body of the signed receive. Its region has the
    /// signature of the term and the price of the context.
    signed_body: Vec<(CostSignature, u64)>,
}

/// `STORED_BODIES` for `name` are stored at `STORE_PRICE` and fired by
/// another signer at `FIRE_PRICE`, with the binding of `extra`.
async fn owner_body_outcome(name: &str, extra: Option<&[Sig]>) -> OwnerBodyOutcome {
    let mut runtime = fresh_runtime().await;
    play(
        &mut runtime,
        b"g3-owner-store",
        storer(),
        STORE_PRICE,
        None,
        &STORED_BODIES.replace("SIGNER", name),
    )
    .await;
    for name_in in ["g3-bind-in", "g3-signed-in"] {
        assert_eq!(
            openers(&continuation_seal(&runtime, name_in).await),
            vec![(named(name), STORE_PRICE)],
            "the body on {name_in} is sealed by {name} at the storing price"
        );
    }
    play(
        &mut runtime,
        b"g3-owner-fire",
        firer(),
        FIRE_PRICE,
        run_binding(&firer(), extra),
        r#"@"g3-bind-in"!(5) | @"g3-signed-in"!(6)"#,
    )
    .await;
    OwnerBodyOutcome {
        bind_body: openers(&datum_seal(&runtime, "g3-bind-out").await),
        signed_body: openers(&datum_seal(&runtime, "g3-signed-out").await),
    }
}

/// What a scenario with a system body observes.
struct SystemBodyOutcome {
    /// The regions of the datum that a held process stored in the run that
    /// fired the system body.
    held_now: Vec<(CostSignature, u64)>,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): only the callers of its
    // regions were read, and a region has no caller. `system_body_outcome` still checks that the
    // residue carries a system seal. It was:
    // /// The seal of the residue continuation that the system body stored.
    // residue: Vec<CostRegion>,
    /// The regions of the datum that a held process stored when a later run
    /// fired the residue.
    held_later: Vec<(CostSignature, u64)>,
}

/// A system contract fires for `name` in one run, and its residue fires in
/// a later run of a third signer. Each run has the binding of `extra`.
///
/// - The system work stores the contract with a system seal.
/// - The firing run sends a process to the contract under the signature
///   `name`. No region records a caller yet, so the single owner of the data
///   seals is the caller. The body runs the process that it holds, and it
///   stores residue that waits for a second process.
/// - The later run sends the second process to the residue. The residue
///   records the caller, so the held second process runs for the caller.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): the system body has no
/// caller. It runs the process that it receives in residue mode, and its residue records no
/// caller, so the second process runs in residue mode too.
async fn system_body_outcome(name: &str, extra: Option<&[Sig]>) -> SystemBodyOutcome {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(
        &mut runtime,
        b"g3-system-store",
        r#"for (p <= @"g3-system") { *p | for (q <- @"g3-system-later") { *q } }"#,
    )
    .await;
    assert!(
        is_system(&continuation_seal(&runtime, "g3-system").await),
        "the contract carries a system seal"
    );
    play(
        &mut runtime,
        b"g3-system-fire",
        firer(),
        FIRE_PRICE,
        run_binding(&firer(), extra),
        &r#"{% @"g3-system"!({ @"g3-held-now"!(2) }) %}[ SIGNER ]"#.replace("SIGNER", name),
    )
    .await;
    let held_now = openers(&datum_seal(&runtime, "g3-held-now").await);
    let residue = continuation_seal(&runtime, "g3-system-later").await;
    assert!(is_system(&residue), "the residue carries a system seal");
    play(
        &mut runtime,
        b"g3-system-later",
        later_firer(),
        LATER_PRICE,
        run_binding(&later_firer(), extra),
        r#"@"g3-system-later"!({ @"g3-held-later"!(3) })"#,
    )
    .await;
    let held_later = openers(&datum_seal(&runtime, "g3-held-later").await);
    SystemBodyOutcome {
        held_now,
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // residue,
        held_later,
    }
}

/// Added by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): whether `openers` are the
/// openers of residue: at least one region, and each region Unit-signed.
fn residue_openers(openers: &[(CostSignature, u64)]) -> bool {
    !openers.is_empty()
        && openers
            .iter()
            .all(|(signature, _)| is_unit_cost_signature(signature))
}

/// R1: a fired owner body runs for its owner, at the price that the owner's
/// stored seal recorded, and not for the running deployment at its price.
/// An unsigned surface of the body opens a region of the owner, and a
/// signed surface takes the owner's price.
#[tokio::test]
async fn a_fired_body_opens_regions_of_its_owner() {
    let outcome = owner_body_outcome("owner", Some(&[])).await;
    let owner = vec![(named("owner"), STORE_PRICE)];
    assert_eq!(
        outcome.bind_body, owner,
        "an unsigned surface opens a region of the owner"
    );
    assert_eq!(
        outcome.signed_body, owner,
        "a signed surface takes the price of the owner"
    );
}

/// A1: a system body runs for its caller. A process that it holds runs for
/// the caller, and its residue records the caller.
///
/// Changed by G3 (DR-135, S3b T8): a later run that fires the residue sends
/// the second process itself. K then holds the recorded caller `owner` and
/// the holder `later_firer` of the second process, so the residue body has
/// no caller, and the second process runs for its own sender `later_firer`
/// at LATER_PRICE. S3 charged `owner` for the process of `later_firer`, and
/// Rule H fixes this.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308; A6): inverted. The
/// system body has no caller, so it runs the process that it receives in residue mode, now and in
/// the later firing of its residue: both data are Unit residue, and the running deployment pays.
/// No residue region records a caller, because a region has no caller field. The test was
/// `a_held_process_in_a_system_body_runs_for_its_recorded_caller`.
#[tokio::test]
async fn a_held_process_in_a_system_body_runs_in_residue_mode() {
    let outcome = system_body_outcome("owner", Some(&[])).await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308; A6). It was:
    // let caller = (named("owner"), FIRE_PRICE);
    // assert_eq!(outcome.held_now, vec![caller.clone()]);
    // assert!(outcome.residue.iter().all(|region| region.caller
    //     == Some(CostCaller {
    //         signature: Some(caller.0.clone()),
    //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a caller price is stored as
    //         // 32 big-endian bytes (D4); the u64 test price widens. It was: `price: caller.1,`
    //         price: stored_price_bytes(U256::from_u64(caller.1)),
    //     })));
    // // assert_eq!(outcome.held_later, vec![caller]);
    // assert_eq!(outcome.held_later, vec![(
    //     signature_of(&later_firer()),
    //     LATER_PRICE
    // )]);
    assert!(
        residue_openers(&outcome.held_now),
        "the received process runs in residue mode: {:?}",
        outcome.held_now
    );
    assert!(
        residue_openers(&outcome.held_later),
        "the process that the residue receives runs in residue mode: {:?}",
        outcome.held_later
    );
}

/// An owner on a client lane is no owner: the running deployment pays for
/// its own lanes, as on dev. The same holds for the caller of a system
/// body, so its residue records no caller.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): the owner part is
/// unchanged. A system body has no caller, so the processes that it and its residue receive run
/// in residue mode, and no region records a caller.
#[tokio::test]
async fn a_client_lane_owner_runs_for_the_running_deployment() {
    let client = [Sig::Ground(canon_ground("client"))];
    let outcome = owner_body_outcome("client", Some(&client)).await;
    assert_eq!(
        outcome.bind_body,
        vec![(signature_of(&firer()), FIRE_PRICE)],
        "an unsigned surface opens a region of the running deployment"
    );
    assert_eq!(
        outcome.signed_body,
        vec![(named("client"), FIRE_PRICE)],
        "a signed surface takes the price of the running deployment"
    );
    let outcome = system_body_outcome("client", Some(&client)).await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): the received
    // processes run in residue mode, and no region has a caller field. It was:
    // assert_eq!(outcome.held_now, vec![(signature_of(&firer()), FIRE_PRICE)]);
    // // Changed by G3 (DR-135, S3b T8): H6 keeps a caller on a client lane, so
    // // the residue records the client caller. Its held process still runs for
    // // the running deployment (T1).
    // // assert!(outcome.residue.iter().all(|region| region.caller.is_none()));
    // assert!(outcome.residue.iter().all(|region| region.caller
    //     == Some(CostCaller {
    //         signature: Some(named("client")),
    //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a caller price is stored as
    //         // 32 big-endian bytes (D4); the u64 test price widens. It was: `price: FIRE_PRICE,`
    //         price: stored_price_bytes(U256::from_u64(FIRE_PRICE)),
    //     })));
    // assert_eq!(outcome.held_later, vec![(
    //     signature_of(&later_firer()),
    //     LATER_PRICE
    // )]);
    assert!(residue_openers(&outcome.held_now), "{:?}", outcome.held_now);
    assert!(
        residue_openers(&outcome.held_later),
        "{:?}",
        outcome.held_later
    );
}

/// R11: without a binding every fired body runs as on dev. An owner body
/// runs for the running deployment at its price, a held process runs
/// outside the system seal for the running deployment, and residue records
/// no caller.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308; change 2): the owner
/// part is unchanged. A system body runs the process that it receives in residue mode, with or
/// without a binding, so the data that the processes leave now and later are Unit residue. No
/// region has a caller field. The test was `no_binding_keeps_dev_dispatch`.
#[tokio::test]
async fn no_binding_keeps_dev_owner_dispatch_and_system_bodies_run_in_residue_mode() {
    let outcome = owner_body_outcome("owner", None).await;
    assert_eq!(outcome.bind_body, vec![(
        signature_of(&firer()),
        FIRE_PRICE
    )]);
    assert_eq!(outcome.signed_body, vec![(named("owner"), FIRE_PRICE)]);
    let outcome = system_body_outcome("owner", None).await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308; change 2). It
    // was:
    // assert_eq!(outcome.held_now, vec![(signature_of(&firer()), FIRE_PRICE)]);
    // assert!(outcome.residue.iter().all(|region| region.caller.is_none()));
    // assert_eq!(outcome.held_later, vec![(
    //     signature_of(&later_firer()),
    //     LATER_PRICE
    // )]);
    assert!(residue_openers(&outcome.held_now), "{:?}", outcome.held_now);
    assert!(
        residue_openers(&outcome.held_later),
        "{:?}",
        outcome.held_later
    );
}

// ---- Added by G3 (DR-135, S3b): Rule H, a held process runs for the sender
// of its value (design §13). Each scenario stores an owner body or a system
// contract, fires it with a value of a known sender, and reads the region of
// the datum that the held code sends. The sender `sender` signs its sends, so
// its regions never sit on a client lane.

/// Added by G3 (DR-135, S3b): the signer and price of a fourth run.
// Changed by the ca-canary merge of 2026-11-25 (F:307): co-signed like the other roles. It was:
// fn fourth() -> Sig { Sig::Ground(vec![4]) }
fn fourth() -> Sig { cosigned(vec![4]) }

/// Added by G3 (DR-135, S3b).
const FOURTH_PRICE: u64 = 17;

/// Added by G3 (DR-135, S3b): `play`, keeping the evaluation for its
/// observations.
async fn play_observed(
    runtime: &mut RhoRuntimeImpl,
    deploy: &[u8],
    signer: Sig,
    price: u64,
    binding: Option<Arc<OwnerFundingBinding>>,
    term: &str,
) -> crate::rust::interpreter::interpreter::EvaluateResult {
    runtime.cost.set_deploy_signature_funded(deploy, signer);
    let config = priced_config(1_000_000, [1; 4], price);
    let config = match binding {
        Some(binding) => config.with_owner_funding(binding),
        None => config,
    };
    let evaluation = runtime
        .evaluate_with_native_phlo(
            term,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(deploy),
            None,
            config,
        )
        .await
        .expect("the native evaluation runs");
    assert!(
        evaluation.errors.is_empty(),
        "{}: {:?}",
        String::from_utf8_lossy(deploy),
        evaluation.errors
    );
    evaluation
}

/// Added by G3 (DR-135, S3b): stores `term` as the owner `owner` at
/// STORE_PRICE, without a binding.
async fn store(runtime: &mut RhoRuntimeImpl, deploy: &[u8], term: &str) {
    play(runtime, deploy, storer(), STORE_PRICE, None, term).await;
}

/// Added by G3 (DR-135, S3b): a run of `signer` at `price`, with the binding
/// whose client lane is the signer's lane when `bound` holds.
async fn run_as(
    runtime: &mut RhoRuntimeImpl,
    deploy: &[u8],
    signer: Sig,
    price: u64,
    bound: bool,
    term: &str,
) {
    let no_extra: &[Sig] = &[];
    let binding = run_binding(&signer, bound.then_some(no_extra));
    play(runtime, deploy, signer, price, binding, term).await;
}

/// Added by G3 (DR-135, S3b): the openers of every datum on `name`, sorted.
async fn data_openers(runtime: &RhoRuntimeImpl, name: &str) -> Vec<Vec<(CostSignature, u64)>> {
    let mut openers_of: Vec<Vec<(CostSignature, u64)>> = runtime
        .get_data(&channel(name))
        .await
        .into_iter()
        .map(|datum| {
            openers(
                &datum
                    .a
                    .cost_authority
                    .expect("a stored datum has a seal")
                    .regions,
            )
        })
        .collect();
    openers_of.sort_by_key(|openers| format!("{openers:?}"));
    openers_of
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no region records a caller
// (`datum_callers`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '588,596p'

/// Added by G3 (DR-135, S3b): the stored body of the one continuation on
/// `name`.
async fn continuation_body(runtime: &RhoRuntimeImpl, name: &str) -> models::rhoapi::Par {
    let continuations = runtime.get_continuations(vec![channel(name)]).await;
    assert_eq!(continuations.len(), 1, "one continuation waits on {name}");
    match continuations[0].continuation.tagged_cont.as_ref() {
        Some(models::rhoapi::tagged_continuation::TaggedCont::ParBody(body)) => {
            body.body.clone().expect("a stored body")
        }
        other => panic!("a stored Rholang body on {name}, found {other:?}"),
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so no value can
// hold a held term (`holds_held_term`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '611,616p'

fn sender_at(price: u64) -> Vec<(CostSignature, u64)> { vec![(named("sender"), price)] }

fn owner_at_store() -> Vec<(CostSignature, u64)> { vec![(named("owner"), STORE_PRICE)] }

fn signer_at(signer: &Sig, price: u64) -> Vec<(CostSignature, u64)> {
    vec![(signature_of(signer), price)]
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no region records a caller,
// so no test names a recorded caller or the Unit sentinel of T12 (`caller_named`, `sentinel`).
// Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '626,645p'

/// Case 1 (H0, H1): an owner body runs a process that it binds for the
/// sender of the process, not for the owner. The process of a client sender
/// runs for the running deployment, whose lane it is.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:524; A2): inverted. With a
/// binding, the owner body runs the process of the sealed sender and the process of the client
/// under the owner's membrane, at the owner's price. Without a binding both run for the running
/// deployment, as before. The test was `a_process_held_in_an_owner_body_runs_for_its_sender`.
#[tokio::test]
async fn a_process_received_in_an_owner_body_runs_for_the_owner() {
    for bound in [true, false] {
        let mut runtime = fresh_runtime().await;
        store(
            &mut runtime,
            b"r1-store",
            r#"for ({% @code <- @"r1-in" %}[ owner ]) { code } |
               for ({% @code <- @"r1-client-in" %}[ owner ]) { code }"#,
        )
        .await;
        run_as(
            &mut runtime,
            b"r1-fire",
            firer(),
            FIRE_PRICE,
            bound,
            r#"{% @"r1-in"!({ @"r1-out"!(1) }) %}[ sender ] |
               @"r1-client-in"!({ @"r1-client-out"!(2) })"#,
        )
        .await;
        let (out, client) = (
            datum_seal(&runtime, "r1-out").await,
            datum_seal(&runtime, "r1-client-out").await,
        );
        match bound {
            true => {
                // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:524; A2). It was:
                // assert_eq!(openers(&out), sender_at(FIRE_PRICE));
                // assert_eq!(openers(&client), signer_at(&firer(), FIRE_PRICE));
                assert_eq!(openers(&out), owner_at_store());
                assert_eq!(openers(&client), owner_at_store());
            }
            false => {
                assert_eq!(openers(&out), signer_at(&firer(), FIRE_PRICE));
                assert_eq!(openers(&client), signer_at(&firer(), FIRE_PRICE));
            }
        }
    }
}

/// Case 2 (H2, H4): a stored body that captures a held process keeps the
/// process's sender and price in a held term, and a later firing in another
/// deployment runs it for the sender at the sender's price.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:256, F:264, F:305; A4): inverted. The
/// stored body holds no held term, and a later firing in another deployment runs the captured
/// process under the membrane of the stored receive, for its owner at the owner's price. The test
/// was `a_held_process_that_substitution_stores_keeps_its_sender_and_price`.
#[tokio::test]
async fn a_process_that_substitution_stores_runs_later_for_the_owner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r2-store",
        r#"for ({% @code <- @"r2-in" %}[ owner ]) { for (_ <- @"r2-tick") { code } }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r2-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r2-in"!({ @"r2-out"!(1) }) %}[ sender ]"#,
    )
    .await;
    let stored = continuation_body(&runtime, "r2-tick").await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; A4): no term is held. It was:
    // assert_eq!(stored.cost_signed_terms.len(), 1, "{stored:?}");
    // // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a held price is stored as 32
    // // big-endian bytes (D4); the u64 test price widens. It was:
    // // `assert_eq!(stored.cost_signed_terms[0].held_price, Some(FIRE_PRICE));`
    // assert_eq!(
    //     stored.cost_signed_terms[0].held_price,
    //     Some(stored_price_bytes(U256::from_u64(FIRE_PRICE)))
    // );
    // assert_eq!(stored.cost_signed_terms[0].signature, Some(named("sender")));
    assert!(stored.cost_signed_terms.is_empty(), "{stored:?}");
    run_as(
        &mut runtime,
        b"r2-later",
        later_firer(),
        LATER_PRICE,
        true,
        r#"@"r2-tick"!(Nil)"#,
    )
    .await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r2-out").await),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:256, F:264, F:305; A4). It was:
        // sender_at(FIRE_PRICE)
        owner_at_store()
    );
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no datum records a
// holder or a caller (`a_resent_held_process_records_its_holder`). Restore (the text is
// unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '734,775p'

/// Case 3 (H5, T12): a datum that mixes the sender's code with the owner's
/// own code records the Unit sentinel, which names no holder.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
/// caller field, so the datum records no holder by construction. The datum takes the region that
/// its context opens: the owner's region at the owner's price.
#[tokio::test]
async fn a_mixed_resend_records_no_holder() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r4-store",
        r#"for ({% @code <- @"r4-in" %}[ owner ]) { @"r4-out"!(code, { @"r4-own"!(0) }) }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r4-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r4-in"!({ @"r4-run"!(1) }) %}[ sender ]"#,
    )
    .await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
    // assert_eq!(datum_callers(&runtime, "r4-out").await, vec![sentinel()]);
    assert_eq!(
        openers(&datum_seal(&runtime, "r4-out").await),
        owner_at_store()
    );
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no datum records a
// holder or a caller (`a_tagged_forward_records_its_sender`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '800,837p'

/// T12: a forward that mixes the sender's process with the owner's own code
/// records the Unit sentinel, so a later run of both charges the runner, and
/// neither the owner nor the sender.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
/// caller field, so the forward records no sentinel. The later run still charges the runner,
/// because the code runs under the membrane of the receive that takes it.
#[tokio::test]
async fn a_mixed_forward_charges_the_runner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r6-store",
        r#"for ({% @msg <- @"r6-in" %}[ owner ]) { @"r6-ret"!((msg, { @"r6-own"!(0) })) }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r6-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r6-in"!({ @"r6-run"!(1) }) %}[ sender ]"#,
    )
    .await;
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
    // caller field, so the datum records no sentinel. It was:
    // assert_eq!(datum_callers(&runtime, "r6-ret").await, vec![sentinel()]);
    run_as(
        &mut runtime,
        b"r6-later",
        later_firer(),
        LATER_PRICE,
        true,
        r#"for (@(m, own) <- @"r6-ret") { m | own }"#,
    )
    .await;
    let runner = signer_at(&later_firer(), LATER_PRICE);
    assert_eq!(openers(&datum_seal(&runtime, "r6-run").await), runner);
    assert_eq!(openers(&datum_seal(&runtime, "r6-own").await), runner);
}

/// Added by G3 (DR-135, S3b review): a forward that carries the processes of
/// two senders records the Unit sentinel, because its holders do not reduce
/// to one agreed holder. A later run of both processes then charges the
/// runner, and never the owner that forwarded them (T12, the forwarder-pays
/// case).
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
/// caller field, so the forward records no sentinel. The later run still charges the runner,
/// because the code runs under the membrane of the receive that takes it.
#[tokio::test]
async fn a_forward_of_two_senders_code_charges_the_runner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r22-store",
        r#"for ({% @a <- @"r22-x" %}[ owner ] & {% @b <- @"r22-y" %}[ owner ]) {
             @"r22-out"!((a, b))
           }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r22-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r22-x"!({ @"r22-a"!(1) }) %}[ sender ] |
           {% @"r22-y"!({ @"r22-b"!(1) }) %}[ other_sender ]"#,
    )
    .await;
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
    // caller field, so the datum records no sentinel. It was:
    // assert_eq!(datum_callers(&runtime, "r22-out").await, vec![sentinel()]);
    run_as(
        &mut runtime,
        b"r22-later",
        later_firer(),
        LATER_PRICE,
        true,
        r#"for (@(a, b) <- @"r22-out") { a | b }"#,
    )
    .await;
    let runner = signer_at(&later_firer(), LATER_PRICE);
    assert_eq!(openers(&datum_seal(&runtime, "r22-a").await), runner);
    assert_eq!(openers(&datum_seal(&runtime, "r22-b").await), runner);
}

/// Case 4: a pattern that binds parts of one datum gives each part the
/// datum's sender.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): inverted. A part that a pattern
/// binds runs under the membrane of the owner body that receives it, for the owner at the owner's
/// price. The test was `a_pattern_bound_subterm_runs_for_its_sender`.
#[tokio::test]
async fn a_pattern_bound_subterm_runs_for_the_owner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r7-store",
        r#"for ({% @(a, b) <- @"r7-in" %}[ owner ]) { a }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r7-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r7-in"!(({ @"r7-out"!(1) }, 7)) %}[ sender ]"#,
    )
    .await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r7-out").await),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // sender_at(FIRE_PRICE)
        owner_at_store()
    );
}

/// Case 5 (H3): the stored match scenario of `a_match_extract_runs_for_its_sender`
/// and `a_matched_literal_runs_for_the_owner`.
/// (Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the first test is now
/// `a_match_extract_runs_for_the_owner`.)
async fn match_scenario() -> RhoRuntimeImpl {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r8-store",
        r#"for ({% @data <- @"r8-in" %}[ owner ]) {
             match data { (p, _) => p } |
             match ({ @"r8-own"!(1) }, 0) { (q, _) => q }
           }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r8-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r8-in"!(({ @"r8-out"!(1) }, 0)) %}[ sender ]"#,
    )
    .await;
    runtime
}

/// Case 5 (H3): a match on a held variable binds its parts for the
/// variable's holder.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): inverted. A part that a match
/// extracts from received data runs under the membrane of the owner body, for the owner at the
/// owner's price. The test was `a_match_extract_runs_for_its_sender`.
#[tokio::test]
async fn a_match_extract_runs_for_the_owner() {
    let runtime = match_scenario().await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r8-out").await),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // sender_at(FIRE_PRICE)
        owner_at_store()
    );
}

/// Case 5 (D2): a match on a literal of the owner gives its parts no holder,
/// so they run for the owner.
#[tokio::test]
async fn a_matched_literal_runs_for_the_owner() {
    let runtime = match_scenario().await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r8-own").await),
        owner_at_store()
    );
}

/// Case 6 (H1, M5): the method scenario of
/// `a_method_on_a_held_target_runs_for_its_holder` and
/// `a_method_with_owner_code_runs_for_the_owner`.
/// (Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the first test is now
/// `a_method_on_a_received_target_runs_for_the_owner`.)
async fn method_scenario() -> RhoRuntimeImpl {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r9-store",
        r#"for ({% @list <- @"r9-in" %}[ owner ]) {
             list.nth(0) | (list ++ [{ @"r9-own"!(1) }]).nth(1)
           }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r9-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r9-in"!([{ @"r9-out"!(1) }]) %}[ sender ]"#,
    )
    .await;
    runtime
}

/// Case 6 (H1): a method on a held target with code-free arguments runs for
/// the target's holder.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): inverted. A method on a received
/// target runs under the membrane of the owner body, for the owner at the owner's price. The test
/// was `a_method_on_a_held_target_runs_for_its_holder`.
#[tokio::test]
async fn a_method_on_a_received_target_runs_for_the_owner() {
    let runtime = method_scenario().await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r9-out").await),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // sender_at(FIRE_PRICE)
        owner_at_store()
    );
}

/// Case 6 (M5): a method whose target mixes in the owner's code has no
/// holder, so the owner's code runs for the owner.
#[tokio::test]
async fn a_method_with_owner_code_runs_for_the_owner() {
    let runtime = method_scenario().await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r9-own").await),
        owner_at_store()
    );
}

/// Case 7 (H0): in a join, each value runs for the sender of its own datum.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): inverted. In a join, each
/// received value runs under the membrane of the owner body, for the owner at the owner's price.
/// The test was `a_join_runs_each_held_process_for_its_own_sender`.
#[tokio::test]
async fn a_join_runs_each_received_process_for_the_owner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r10-store",
        r#"for ({% @a <- @"r10-x" %}[ owner ] & {% @b <- @"r10-y" %}[ owner ]) { a | b }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r10-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r10-x"!({ @"r10-a"!(1) }) %}[ sender ] | @"r10-y"!({ @"r10-b"!(1) })"#,
    )
    .await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r10-a").await),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // sender_at(FIRE_PRICE)
        owner_at_store()
    );
    assert_eq!(
        openers(&datum_seal(&runtime, "r10-b").await),
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // signer_at(&firer(), FIRE_PRICE)
        owner_at_store()
    );
}

/// Added by G3 (DR-135, S3b): the shape of `Either.map2` and
/// `Either."map2 <-"` (Either.rho:99-157), as system work on `NAME`.
const EITHER: &str = r#"
contract @"NAME"(@"map2", @a, @b, @f, return) = {
  match (a, b) {
    ((true, va), (true, vb)) => {
      new ret in {
        match f {
          { for (x, y, r <- fName) { _ } } => {
            f | fName!(va, vb, *ret) | for (@v <- ret) { return!((true, v)) }
          }
        }
      }
    }
  }
} |
contract @"NAME"(@"map2 <-", aCh, bCh, @f, return) = {
  for (@a <- aCh) { for (@b <- bCh) { @"NAME"!("map2", a, b, f, *return) } }
}
"#;

async fn either_runtime(name: &str) -> RhoRuntimeImpl {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(&mut runtime, b"either-store", &EITHER.replace("NAME", name)).await;
    runtime
}

/// Case 8 (H6, H3): map2 runs the function of its caller for that caller.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308; change 2): inverted. The
/// Either body is a system body with no caller, so it runs `f` in residue mode: the datum that
/// `f` leaves is Unit residue, and the running deployment pays. The test was
/// `either_map2_runs_f_for_the_caller_that_passed_it`.
#[tokio::test]
async fn either_map2_runs_f_in_residue_mode() {
    let mut runtime = either_runtime("r11-either").await;
    run_as(
        &mut runtime,
        b"r11-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"new ret in {
             {% @"r11-either"!("map2", (true, 1), (true, 2),
                  for (@x, @y, r <- @"r11-f") { r!(y) | @"r11-ran"!(1) }, *ret) %}[ caller ]
           }"#,
    )
    .await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308; change 2). It was:
    // assert_eq!(openers(&datum_seal(&runtime, "r11-ran").await), vec![(
    //     named("caller"),
    //     FIRE_PRICE
    // )]);
    let ran = openers(&datum_seal(&runtime, "r11-ran").await);
    assert!(residue_openers(&ran), "{ran:?}");
}

/// C8 (H2, H5, H6): a client puts its function into the "map2 <-" chain,
/// and an owner feeds the chain in a later deployment. The function runs for
/// the client that passed it, never for the owner that feeds the chain.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): re-specified. The function
/// runs in a system body with no caller, so it no longer runs for the client that passed it. It
/// still never runs for the owner that feeds the chain.
#[tokio::test]
async fn a_client_map2_chain_never_charges_the_owner_that_feeds_it() {
    let mut runtime = either_runtime("r12-either").await;
    run_as(
        &mut runtime,
        b"r12-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"@"r12-either"!("map2 <-", "r12-a", "r12-b",
             for (@x, @y, r <- @"r12-f") { r!(y) | @"r12-ran"!(1) }, "r12-ret")"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r12-feed",
        later_firer(),
        LATER_PRICE,
        true,
        r#"@"r12-a"!((true, 1)) | @"r12-b"!((true, 2))"#,
    )
    .await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
    // assert_eq!(
    //     openers(&datum_seal(&runtime, "r12-ran").await),
    //     signer_at(&firer(), FIRE_PRICE)
    // );
    let ran = openers(&datum_seal(&runtime, "r12-ran").await);
    assert!(
        ran.iter()
            .all(|(signature, _)| *signature != signature_of(&later_firer())),
        "{ran:?}"
    );
}

/// 6c (H2, H5, H6): the owner `w` feeds the chain with a value that carries
/// code, and the last COMM fires in another deployment. The body that runs
/// the function then has two code holders, so the function runs for the
/// deployment of the last COMM (D5), and never for the feeding owner.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): re-specified. The function
/// runs in a system body with no caller, so the test no longer names the deployment that it runs
/// for. It still never runs for the feeding owner.
#[tokio::test]
async fn a_code_carrying_map2_chain_never_draws_the_feeding_owner() {
    let mut runtime = either_runtime("r13-either").await;
    run_as(
        &mut runtime,
        b"r13-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"@"r13-either"!("map2 <-", "r13-a", "r13-b",
             for (@x, @y, r <- @"r13-f") { r!(y) | @"r13-ran"!(1) }, "r13-ret")"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r13-feed",
        later_firer(),
        LATER_PRICE,
        true,
        r#"{% @"r13-a"!((true, { @"r13-w"!(1) })) %}[ w ]"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r13-last",
        fourth(),
        FOURTH_PRICE,
        true,
        r#"@"r13-b"!((true, 2))"#,
    )
    .await;
    let ran = openers(&datum_seal(&runtime, "r13-ran").await);
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
    // assert_eq!(ran, signer_at(&fourth(), FOURTH_PRICE));
    assert!(ran.iter().all(|(signature, _)| *signature != named("w")));
}

/// Case 9: a client's process runs for the running deployment while the
/// client runs, and for the client as an owner when it runs later in another
/// deployment, both at the client's price.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:256, F:264, F:305; A4): inverted. The
/// owner body runs the client's process under the owner's membrane now, and again in the later
/// firing of the receive that it stored: both runs are the owner's work at the owner's price. The
/// test was `a_client_sender_pays_now_and_as_an_owner_later`.
#[tokio::test]
async fn a_client_senders_process_is_the_owners_work_now_and_later() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r14-store",
        r#"for ({% @code <- @"r14-in" %}[ owner ]) { code | for (_ <- @"r14-tick") { code } }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r14-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"@"r14-in"!({ @"r14-out"!(1) })"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r14-later",
        later_firer(),
        LATER_PRICE,
        true,
        r#"@"r14-tick"!(Nil)"#,
    )
    .await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:256, F:264, F:305; A4). It was:
    // let client = signer_at(&firer(), FIRE_PRICE);
    // assert_eq!(data_openers(&runtime, "r14-out").await, vec![
    //     client.clone(),
    //     client
    // ]);
    assert_eq!(data_openers(&runtime, "r14-out").await, vec![
        owner_at_store(),
        owner_at_store()
    ]);
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): residue records no
// caller, and no term is held (`a_residue_caller_is_the_holder_of_its_datum`,
// `a_held_term_is_transparent_without_a_binding`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '1222,1297p'

/// R11 and H7: without a binding, held processes run as on dev: for the
/// running deployment, with no holder recorded and no held term stored.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
/// caller field and no signed term has a held price, so the checks that no holder is recorded and
/// that no held term is stored hold by construction and are removed.
#[tokio::test]
async fn no_binding_keeps_dev_held_processes() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r17-store",
        r#"for ({% @code <- @"r17-in" %}[ owner ]) {
             code | @"r17-out"!(code) | for (_ <- @"r17-tick") { code }
           } |
           for ({% @data <- @"r17-match" %}[ owner ]) { match data { (p, _) => p } } |
           for ({% @list <- @"r17-list" %}[ owner ]) { list.nth(0) }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r17-fire",
        firer(),
        FIRE_PRICE,
        false,
        r#"{% @"r17-in"!({ @"r17-run"!(1) }) %}[ sender ] |
           {% @"r17-match"!(({ @"r17-matched"!(1) }, 0)) %}[ sender ] |
           {% @"r17-list"!([{ @"r17-listed"!(1) }]) %}[ sender ]"#,
    )
    .await;
    let running = signer_at(&firer(), FIRE_PRICE);
    assert_eq!(openers(&datum_seal(&runtime, "r17-run").await), running);
    assert_eq!(openers(&datum_seal(&runtime, "r17-matched").await), running);
    assert_eq!(openers(&datum_seal(&runtime, "r17-listed").await), running);
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
    // assert_eq!(datum_callers(&runtime, "r17-out").await, vec![None]);
    // assert!(!holds_held_term(
    //     &continuation_body(&runtime, "r17-tick").await
    // ));
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no stored body keeps a held marker
// or a holder (`a_deferred_resend_from_a_stored_body_keeps_its_holder`,
// `a_deferred_forward_of_a_match_part_keeps_its_holder`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '1335,1422p'

/// The state of `data_only_system_calls_keep_dev_bytes` with or without a
/// binding: the seals of the forwarded data and the stored batch body.
async fn data_only_state(bound: bool) -> (String, String, String) {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(
        &mut runtime,
        b"r20-system",
        r#"for (@x <= @"r20-sys") { @"r20-out"!(x) } |
           for (@transfers <= @"r20-batch") { for (_ <- @"r20-tick") { @"r20-out2"!(transfers) } }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r20-fire",
        firer(),
        FIRE_PRICE,
        bound,
        r#"{% @"r20-sys"!(42) %}[ sender ] | {% @"r20-batch"!([1, 2, 3]) %}[ sender ]"#,
    )
    .await;
    let stored = format!(
        "{:?}",
        runtime.get_continuations(vec![channel("r20-tick")]).await
    );
    run_as(
        &mut runtime,
        b"r20-later",
        later_firer(),
        LATER_PRICE,
        bound,
        r#"@"r20-tick"!(Nil)"#,
    )
    .await;
    (
        format!("{:?}", runtime.get_data(&channel("r20-out")).await),
        format!("{:?}", runtime.get_data(&channel("r20-out2")).await),
        stored,
    )
}

/// 5d (H6, M2): system calls whose data carry no code keep the bytes of
/// dev: no caller on their residue and no held marker in their stored
/// bodies, as in SystemVault's `transferBatch`.
#[tokio::test]
async fn data_only_system_calls_keep_dev_bytes() {
    assert_eq!(data_only_state(true).await, data_only_state(false).await);
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no run stores a held marker, so
// none is stripped (`stripped_datum`, `markers_are_stripped_without_a_binding`). Restore (the text
// is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '1472,1520p'

/// M6 (T13): every non-Unit region that native execution creates or stores
/// has a price above 0 and at least the smallest checked price of the runs,
/// which the policy minimum bounds. Held work and residue callers keep the
/// prices of earlier runs.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no work is held and
/// no residue records a caller. Received work takes the price of the membrane that runs it.
#[tokio::test]
async fn every_native_region_has_a_price_of_at_least_the_policy_minimum() {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(
        &mut runtime,
        b"m6-system",
        r#"for (@v <= @"m6-sys") { @"m6-res"!(v) }"#,
    )
    .await;
    let mut evaluations = Vec::new();
    for (deploy, signer, price, term) in [
        (
            b"m6-store".as_slice(),
            storer(),
            STORE_PRICE,
            r#"for ({% @code <- @"m6-in" %}[ owner ]) { code | for (_ <- @"m6-tick") { code } }"#,
        ),
        (
            b"m6-fire",
            firer(),
            FIRE_PRICE,
            r#"{% @"m6-in"!({ @"m6-out"!(1) }) %}[ sender ] | {% @"m6-sys"!({ @"m6-out2"!(2) }) %}[ sender ]"#,
        ),
        (
            b"m6-later",
            later_firer(),
            LATER_PRICE,
            r#"@"m6-tick"!(Nil) | for (@p <- @"m6-res") { p }"#,
        ),
    ] {
        let binding = run_binding(&signer, Some(&[]));
        evaluations.push(play_observed(&mut runtime, deploy, signer, price, binding, term).await);
    }
    let mut regions: Vec<CostRegion> = evaluations
        .iter()
        .flat_map(|evaluation| evaluation.byte_observations.rows.iter())
        .flat_map(|row| row.authority.regions.iter().cloned())
        .collect();
    for name in ["m6-out", "m6-out2"] {
        for datum in runtime.get_data(&channel(name)).await {
            regions.extend(datum.a.cost_authority.expect("a seal").regions);
        }
    }
    let priced: Vec<&CostRegion> = regions
        .iter()
        .filter(|region| {
            !is_unit_cost_signature(region.signature.as_ref().expect("a region signature"))
        })
        .collect();
    assert!(priced.len() >= 6, "the runs observe their regions");
    // STORE_PRICE is the smallest checked price of the runs, and it is above
    // 0, so a region at or above it is above 0 too.
    const { assert!(STORE_PRICE > 0) };
    assert!(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a region price is stored as 32
        // big-endian bytes (D4); the test decodes it and widens the u64 store price. It was:
        // `priced.iter().all(|region| region.price >= STORE_PRICE),`
        priced.iter().all(|region| {
            stored_price(&region.price).expect("a 32-byte region price")
                >= U256::from_u64(STORE_PRICE)
        }),
        "{priced:?}"
    );
}

/// Added by G3 (DR-135, S3b): one random held scenario of the properties: a
/// sender (named or the client) sends a process to an owner body, which runs
/// it now, stores it, and re-sends it. A later run fires the stored body and
/// runs the re-sent process. The result is the runtime and the holder that
/// the held work must run for.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the second result is the
/// sender's signature at its price, which received work never opens.
async fn held_scenario(
    named_sender: bool,
    price: u64,
    bound: bool,
) -> (RhoRuntimeImpl, Vec<(CostSignature, u64)>) {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"p-store",
        r#"for ({% @code <- @"p-in" %}[ owner ]) {
             code | for (_ <- @"p-tick") { code } | @"p-resend"!(code)
           }"#,
    )
    .await;
    let send = match named_sender {
        true => r#"{% @"p-in"!({ @"p-out"!(1) }) %}[ sender ]"#,
        false => r#"@"p-in"!({ @"p-out"!(1) })"#,
    };
    run_as(&mut runtime, b"p-fire", firer(), price, bound, send).await;
    run_as(
        &mut runtime,
        b"p-later",
        later_firer(),
        LATER_PRICE,
        bound,
        r#"@"p-tick"!(Nil) | for (@p <- @"p-resend") { p }"#,
    )
    .await;
    let holder = match named_sender {
        true => sender_at(price),
        false => signer_at(&firer(), price),
    };
    (runtime, holder)
}

/// Added by G3 (DR-135, S3b): a small tokio runtime for one case of a
/// property.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(6))]

    /// Every region that held work opens is a region of the holder.
    ///
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): re-specified. Every region
    /// that the received work opens is a region of the membrane that runs it, never of the sender:
    /// the owner's for the run in the owner body and for the run at the tick, and the later
    /// firer's for the copy that its own receive takes. The test was
    /// `held_work_opens_only_holder_regions`.
    #[test]
    fn received_work_opens_only_regions_of_the_running_membrane(named_sender in proptest::bool::ANY, price in 1_u64..40) {
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // let (runtime, holder) = block_on(held_scenario(named_sender, price, true));
        // let out = block_on(data_openers(&runtime, "p-out"));
        // proptest::prop_assert_eq!(out.len(), 3);
        // for openers in &out {
        //     proptest::prop_assert!(openers.iter().all(|(signature, _)| *signature == holder[0].0));
        // }
        let (runtime, sender) = block_on(held_scenario(named_sender, price, true));
        let out = block_on(data_openers(&runtime, "p-out"));
        proptest::prop_assert_eq!(out.len(), 3);
        let membranes = [named("owner"), signature_of(&later_firer())];
        for openers in &out {
            proptest::prop_assert!(openers.iter().all(|(signature, _)| membranes.contains(signature)
                && *signature != sender[0].0));
        }
    }

    /// Every region that held work opens records the holder's price, also
    /// when the work runs in a later deployment at another price.
    ///
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): re-specified. Every region
    /// that the received work opens records the price of the membrane that runs it, for every
    /// price of the sender: the owner's for the two runs of the owner, and the later firer's for
    /// the copy that its own receive takes. The test was `held_regions_record_the_holder_price`.
    #[test]
    fn received_work_regions_record_the_running_membranes_price(named_sender in proptest::bool::ANY, price in 1_u64..40) {
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // let (runtime, holder) = block_on(held_scenario(named_sender, price, true));
        // let out = block_on(data_openers(&runtime, "p-out"));
        // proptest::prop_assert_eq!(out, vec![holder.clone(), holder.clone(), holder]);
        let (runtime, _) = block_on(held_scenario(named_sender, price, true));
        let out = block_on(data_openers(&runtime, "p-out"));
        let mut expected = vec![
            owner_at_store(),
            owner_at_store(),
            signer_at(&later_firer(), LATER_PRICE),
        ];
        expected.sort_by_key(|openers| format!("{openers:?}"));
        proptest::prop_assert_eq!(out, expected);
    }

    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no run stores a held term
    // (`no_value_or_datum_contains_a_held_term`). Restore (the text is unchanged):
    // git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '1665,1674p'

    /// Without a binding, no stored body holds a held term, no seal records
    /// a caller, and the held work runs for the running deployments, as on
    /// dev.
    ///
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region has a
    /// caller field and no signed term has a held price, so the checks of callers and held terms
    /// hold by construction and are removed.
    #[test]
    fn without_a_binding_bodies_and_seals_equal_dev(named_sender in proptest::bool::ANY, price in 1_u64..40) {
        let (runtime, _) = block_on(held_scenario(named_sender, price, false));
        let out = block_on(data_openers(&runtime, "p-out"));
        let mut expected = vec![
            signer_at(&firer(), price),
            signer_at(&later_firer(), LATER_PRICE),
            signer_at(&later_firer(), LATER_PRICE),
        ];
        expected.sort_by_key(|openers| format!("{openers:?}"));
        proptest::prop_assert_eq!(out, expected);
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
        // for name in ["p-out", "p-resend"] {
        //     let data = block_on(runtime.get_data(&channel(name)));
        //     proptest::prop_assert!(data.iter().all(|datum| datum
        //         .a
        //         .cost_authority
        //         .as_ref()
        //         .is_none_or(|seal| seal.regions.iter().all(|region| region.caller.is_none()))));
        // }
        // let continuations = block_on(runtime.get_continuations(vec![channel("p-tick")]));
        // proptest::prop_assert!(!holds_held_term(&continuations));
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no work is held, so no held work
// is refused (the section of held work whose holder cannot pay, and `held_tick`). Restore (the
// text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '1703,1761p'

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no work is held, so no holder is
// drawn and no OwnerRefused is recorded for held work (ARB3 Q3 item 4). The merge changed this
// text (DR-139 item 21), so no commit holds it, and it stays here as a comment. It was:
// /// Added by G3 (DR-135, S4, Rule H §13.5): held work whose holder cannot pay
// /// records the decision OwnerRefused for its introduction and stores
// /// nothing, and the run continues: it has no error, and the owner's own send
// /// in the same body is stored. The journal check with the binding of the run
// /// confirms the refusal, because the listed purse of the holder is empty.
// #[tokio::test]
// async fn held_work_whose_holder_cannot_pay_records_owner_refused_and_the_run_continues() {
//     let (runtime, evaluation, binding) = held_tick("r45", r#"@"r45-out"!(1)"#, 0).await;
//     assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
//     assert_eq!(
//         openers(&datum_seal(&runtime, "r45-after").await),
//         owner_at_store()
//     );
//     assert!(runtime.get_data(&channel("r45-out")).await.is_empty());
//     let recording = evaluation
//         .native_budget_recording
//         .expect("a native run records");
//     let refused: Vec<&NativeBudgetAttempt> = recording
//         .attempts
//         .iter()
//         .filter(|attempt| attempt.owner_refused)
//         .collect();
//     assert_eq!(refused.len(), 1);
//     assert!(!refused[0].granted);
//     assert_eq!(
//         refused[0].occurrence.stage,
//         NativeAttemptStage::ProduceIntroduction
//     );
//     assert_eq!(
//         openers(&refused[0].observation.authority.regions),
//         sender_at(FIRE_PRICE)
//     );
//     let rows = evaluation
//         .native_operation_recording
//         .expect("a native run journals");
//     assert!(rows.iter().any(|row| {
//         row.completion == RSpaceOperationCompletion::Rejected
//             && row.comm.is_none()
//             // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
//             // && matches!(row.introduction, NativeObservationLink::Attempt(index)
//             && matches!(row.introduction, Some(NativeObservationLink::Attempt(index))
//                 if recording.attempts[index].owner_refused)
//     }));
//     with_priced_contract(1_000_000, [1; 4], LATER_PRICE, |contract| {
//         contract
//             .check_operation_journal_with_owners(
//                 recording.session,
//                 &recording,
//                 rows,
//                 journal_limits(),
//                 Some(&binding),
//             )
//             .expect("the journal check confirms the refusal");
//     });
// }

// Retired by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): a token
// stack is a native REV payment of one unit per cell from the writer's wallet
// to the wallet of each cell. The reducer no longer stores the stack datum on
// the signature channel, records a stack birth, or refuses a stack introduction
// through the owner's purse, which this test checks, and a spelled cell such as
// `sender` names no wallet. Greg's signed_region_spec and rev_wallet_spec cover
// the REV stacks. Restore:
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs
// /// Added by G3 (DR-135, S4, SA5): a token stack that held work produces is
// /// refused at its introduction when its holder cannot pay. The stack
// /// transfer is then aborted, so the run records no birth whose stack was
// /// never stored. A funded holder stores the stack and records its birth.
// #[tokio::test]
// async fn a_refused_stack_produce_aborts_its_transfer() {
//     let stack = SignatureChannel::from_sig(&Sig::Ground(canon_ground("sender"))).par;
//     let (runtime, evaluation, _) = held_tick("r46", "sender :: ()", FUNDED).await;
//     assert_eq!(evaluation.authority_stack_births.len(), 1);
//     assert_eq!(runtime.get_data(&stack).await.len(), 1);
//     let (runtime, evaluation, _) = held_tick("r47", "sender :: ()", 0).await;
//     assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
//     assert!(evaluation
//         .native_budget_recording
//         .expect("a native run records")
//         .attempts
//         .iter()
//         .any(|attempt| attempt.owner_refused));
//     assert!(evaluation.authority_stack_births.is_empty());
//     assert!(runtime.get_data(&stack).await.is_empty());
//     assert_eq!(
//         openers(&datum_seal(&runtime, "r47-after").await),
//         owner_at_store()
//     );
// }

// ---- Added by G3 (DR-135, S5): the owner checks of the play matcher with
// owner funding (R5, A5, R9).

/// Added by G3 (DR-135, S5): a binding whose client lanes are the lanes of
/// `client` and whose full table lists every test owner at `FUNDED`, except
/// the named owners in `budgets`, which have their budgets.
fn binding_with(client: &[Sig], budgets: &[(&str, u64)]) -> Arc<OwnerFundingBinding> {
    let listed: Vec<(CostSignature, u64)> = test_owners()
        .into_iter()
        .map(
            |signature| match budgets.iter().find(|(name, _)| named(name) == signature) {
                Some((_, budget)) => (signature, *budget),
                None => (signature, FUNDED),
            },
        )
        .collect();
    funded_binding(client, &listed)
}

/// Added by the ca-canary merge of 2026-11-25 (F:307): the signature of the
/// name in the one datum on `name`. A seal that a `new` binds names this
/// signature once the reducer substitutes it.
async fn sent_name_signature(runtime: &RhoRuntimeImpl, name: &str) -> CostSignature {
    let data = runtime.get_data(&channel(name)).await;
    assert_eq!(data.len(), 1, "one datum on {name}");
    let sent = data[0].a.pars.first().expect("the datum carries the name");
    CostSignature {
        value: Some(cost_signature::Value::Name(
            ParSortMatcher::sort_match(sent).term,
        )),
    }
}

/// Added by G3 (DR-135, S5): the custody of the purse of the named owner.
fn custody_of(name: &str) -> [u8; 32] {
    cost_signature_to_sig(&named(name))
        .expect("a canonical signature")
        .lane_hash()
}

/// Added by G3 (DR-135, S5): the owner debits that the fold of the journal of
/// `evaluation` rebuilds. The journal check with `binding` must accept the
/// run, under the contract of `play_observed` at `price`.
fn fold_debits(
    evaluation: &crate::rust::interpreter::interpreter::EvaluateResult,
    binding: &OwnerFundingBinding,
    price: u64,
) -> ResourceMultiset<[u8; 32]> {
    let recording = evaluation
        .native_budget_recording
        .as_ref()
        .expect("a native run records");
    let rows = evaluation
        .native_operation_recording
        .clone()
        .expect("a native run journals");
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner debits are a TokenMultiset
    // of U256 token amounts (D1). The helper narrows the small test debits to the u64
    // ResourceMultiset of its callers.
    // with_priced_contract(1_000_000, [1; 4], price, |contract| {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the helper also
    // checks that the COMM and byte sums of each billed purse add up to its debit. It was:
    // let debits = with_priced_contract(1_000_000, [1; 4], price, |contract| {
    //     contract
    //         .check_operation_journal_with_owners(
    //             recording.session,
    //             recording,
    //             rows,
    //             journal_limits(),
    //             Some(binding),
    //         )
    //         .expect("the journal check accepts the run")
    //         .budget_evidence()
    //         .owner()
    //         .expect("an owner fold")
    //         .ledger()
    // // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the helper narrows the small U256
    // // test debits to the u64 ResourceMultiset of its callers.
    // //         .debits()
    // //         .clone()
    // // })
    // // }
    //         .debits()
    //         .clone()
    // });
    let (debits, per_purse) = with_priced_contract(1_000_000, [1; 4], price, |contract| {
        let checked = contract
            .check_operation_journal_with_owners(
                recording.session,
                recording,
                rows,
                journal_limits(),
                Some(binding),
            )
            .expect("the journal check accepts the run");
        let ledger = checked
            .budget_evidence()
            .owner()
            .expect("an owner fold")
            .ledger();
        (ledger.debits().clone(), ledger.per_purse().clone())
    });
    assert_eq!(
        per_purse.len(),
        debits.0.len(),
        "each billed purse has its COMM and byte sums"
    );
    for (custody, totals) in &per_purse {
        assert_eq!(
            totals.rev(),
            Some(debits.get(custody)),
            "the COMM and byte REV of a purse add up to its debit"
        );
    }
    ResourceMultiset(
        debits
            .0
            .into_iter()
            .map(|(custody, debit)| {
                (
                    custody,
                    u64::try_from(exact(debit)).expect("a small test debit"),
                )
            })
            .collect(),
    )
}

fn integers(
    data: &[rspace_plus_plus::rspace::internal::Datum<models::rhoapi::ListParWithRandom>],
) -> Vec<i64> {
    let mut values: Vec<i64> = data
        .iter()
        .flat_map(|datum| datum.a.pars.iter())
        .flat_map(|par| par.exprs.iter())
        .filter_map(|expr| match expr.expr_instance {
            Some(models::rhoapi::expr::ExprInstance::GInt(value)) => Some(value),
            _ => None,
        })
        .collect();
    values.sort_unstable();
    values
}

/// Added by G3 (DR-135, S5, R5): a datum whose owner cannot pay its share of
/// a COMM fails the item test, so it is skipped like a pattern miss, and the
/// receive takes the datum whose owner can pay. Over fresh runs, whose data
/// orders are random, the receive never takes the unfunded datum. The fold
/// draws nothing from the unfunded owner.
#[tokio::test]
async fn a_datum_whose_owner_cannot_pay_is_skipped_like_a_pattern_miss() {
    for run in 0..8_u8 {
        let mut runtime = fresh_runtime().await;
        store(
            &mut runtime,
            &[b'r', 51, run],
            r#"{% @"r51-in"!(1) %}[ sender ] | {% @"r51-in"!(2) %}[ other_sender ]"#,
        )
        .await;
        let binding = binding_with(&[firer()], &[("sender", 0)]);
        let evaluation = play_observed(
            &mut runtime,
            &[b'f', 51, run],
            firer(),
            FIRE_PRICE,
            Some(Arc::clone(&binding)),
            r#"for (@x <- @"r51-in") { @"r51-out"!(x) }"#,
        )
        .await;
        assert_eq!(
            integers(&runtime.get_data(&channel("r51-out")).await),
            vec![2]
        );
        assert_eq!(integers(&runtime.get_data(&channel("r51-in")).await), vec![
            1
        ]);
        let debits = fold_debits(&evaluation, &binding, FIRE_PRICE);
        assert_eq!(debits.get(&custody_of("sender")), 0);
        assert!(debits.get(&custody_of("other_sender")) > 0);
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): no region records a
// caller (`a_recorded_caller_is_never_charged_at_the_comm`). Restore (the text is unchanged):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs | sed -n '1980,2020p'

/// Added by G3 (DR-135, S5, A5): the lollipop `[ owner -o w ]` re-signs the
/// body of the receive with `w`, so the body runs for `w`. A COMM that fires
/// it needs `w` to keep a positive budget. An empty purse of `w` refuses the
/// COMM: the datum is stored, the continuation waits, and the journal records
/// the refusal on the produce row. A funded `w` lets the COMM fire.
///
/// Changed by the ca-canary merge of 2026-11-25 (F:307): the re-signed body
/// runs in the membrane of `owner`, and the owner check admits there only a
/// signer of that membrane or a held name. The transferee `w` is a name that
/// the storing run creates, and the binding lists the purse of its signature.
#[tokio::test]
async fn an_unfunded_transferee_refuses_the_comm_and_both_items_stay() {
    for (budget, fires) in [(0, false), (FUNDED, true)] {
        let mut runtime = fresh_runtime().await;
        // Changed by the ca-canary merge of 2026-11-25 (F:307): the transferee is a held
        // name. It was:
        // store(
        //     &mut runtime,
        //     b"r54-store",
        //     r#"{% for (@x <- @"r54-in") { @"r54-out"!(x) } %}[ owner -o w ]"#,
        // )
        // .await;
        // let binding = binding_with(&[firer()], &[("w", budget)]);
        store(
            &mut runtime,
            b"r54-store",
            r#"new w in {
                 {% for (@x <- @"r54-in") { @"r54-out"!(x) } %}[ owner -o w ] |
                 @"r54-w"!(*w)
               }"#,
        )
        .await;
        let mut budgets: Vec<(CostSignature, u64)> = test_owners()
            .into_iter()
            .map(|signature| (signature, FUNDED))
            .collect();
        budgets.push((sent_name_signature(&runtime, "r54-w").await, budget));
        let binding = funded_binding(&[firer()], &budgets);
        let evaluation = play_observed(
            &mut runtime,
            b"r54-fire",
            firer(),
            FIRE_PRICE,
            Some(Arc::clone(&binding)),
            r#"@"r54-in"!(1)"#,
        )
        .await;
        let refusals: usize = evaluation
            .native_operation_recording
            .as_ref()
            .expect("a native run journals")
            .iter()
            .map(|row| row.refusals.len())
            .sum();
        match fires {
            false => {
                assert_eq!(integers(&runtime.get_data(&channel("r54-in")).await), vec![
                    1
                ]);
                assert_eq!(
                    runtime
                        .get_continuations(vec![channel("r54-in")])
                        .await
                        .len(),
                    1
                );
                assert!(runtime.get_data(&channel("r54-out")).await.is_empty());
                assert_eq!(refusals, 1);
            }
            true => {
                assert_eq!(
                    integers(&runtime.get_data(&channel("r54-out")).await),
                    vec![1]
                );
                assert_eq!(refusals, 0);
            }
        }
        fold_debits(&evaluation, &binding, FIRE_PRICE);
    }
}

/// Added by G3 (DR-135, S5, R9): a peek COMM pays for the restoration of the
/// datum that it reads. The attempt of the COMM records the restoration's
/// introduction, with the identity of the datum's produce, the datum stays
/// stored, and the journal check accepts the run.
#[tokio::test]
async fn a_peek_records_its_restoration_and_the_journal_folds() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r53-store",
        r#"{% @"r53-in"!(7) %}[ sender ]"#,
    )
    .await;
    let binding = binding_with(&[firer()], &[]);
    let evaluation = play_observed(
        &mut runtime,
        b"r53-fire",
        firer(),
        FIRE_PRICE,
        Some(Arc::clone(&binding)),
        r#"for (@x <<- @"r53-in") { @"r53-out"!(x) }"#,
    )
    .await;
    assert_eq!(integers(&runtime.get_data(&channel("r53-in")).await), vec![
        7
    ]);
    assert_eq!(
        integers(&runtime.get_data(&channel("r53-out")).await),
        vec![7]
    );
    let recording = evaluation
        .native_budget_recording
        .as_ref()
        .expect("a native run records");
    let restorations: Vec<[u8; 32]> = recording
        .attempts
        .iter()
        .filter(|attempt| attempt.occurrence.stage == NativeAttemptStage::Comm)
        .flat_map(|attempt| {
            attempt
                .restorations
                .iter()
                .map(|restoration| restoration.event_id)
        })
        .collect();
    assert_eq!(restorations.len(), 1);
    assert!(recording.attempts.iter().any(|attempt| {
        attempt.occurrence.stage == NativeAttemptStage::ProduceIntroduction
            && attempt.observation.event_id == restorations[0]
            && attempt.granted
    }));
    assert!(fold_debits(&evaluation, &binding, FIRE_PRICE).get(&custody_of("sender")) > 0);
    // Added by G3 (DR-135, G-4): the play observation of the restoration has
    // the owner charge that the COMM reserved for it. So the granted
    // restoration bills its reservation and draws nothing again, and the run
    // bills every draw from the purse of the sender.
    let restoration = recording
        .attempts
        .iter()
        .position(|attempt| {
            attempt.occurrence.stage == NativeAttemptStage::ProduceIntroduction
                && attempt.observation.event_id == restorations[0]
                && attempt.granted
        })
        .expect("the restoration is introduced");
    let rows = evaluation
        .native_operation_recording
        .clone()
        .expect("a native run journals");
    with_priced_contract(1_000_000, [1; 4], FIRE_PRICE, |contract| {
        let checked = contract
            .check_operation_journal_with_owners(
                recording.session,
                recording,
                rows,
                journal_limits(),
                Some(&binding),
            )
            .expect("the journal check accepts the run");
        let fold = checked.budget_evidence().owner().expect("an owner fold");
        let sender = custody_of("sender");
        assert_eq!(
            fold.remaining_at(&sender, restoration),
            fold.remaining_at(&sender, restoration + 1),
            "the restoration draws nothing again"
        );
        let remaining = fold
            .remaining_at(&sender, recording.attempts.len())
            .expect("the sender is listed");
        assert_eq!(
            fold.ledger().debits().get(&sender),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining budget and the
            // debits are U256 token amounts (D1); U256 has no `-`, so the bill is a checked
            // difference. It was: `FUNDED - remaining,`
            U256::from_u64(FUNDED)
                .checked_sub(remaining)
                .expect("the purse covers its draws"),
            "the run bills every draw from the purse of the sender"
        );
    });
}

/// Added by G3 (DR-135, S5, R8): the introduction of an owner body's send is
/// refused when the owner has paid the COMM that fired the body and has no
/// budget left. The send stores nothing, and the run continues: it has no
/// error, and the other send of the run is stored. A calibration run measures
/// the owner's share of the COMM, which is the budget of the second run.
#[tokio::test]
async fn an_owner_refused_introduction_stores_nothing_and_the_run_continues() {
    let scenario = |budget: u64| async move {
        let mut runtime = fresh_runtime().await;
        store(
            &mut runtime,
            b"r50-store",
            r#"for ({% @x <- @"r50-in" %}[ owner ]) { @"r50-out"!(x) }"#,
        )
        .await;
        let binding = binding_with(&[firer()], &[("owner", budget)]);
        let evaluation = play_observed(
            &mut runtime,
            b"r50-fire",
            firer(),
            FIRE_PRICE,
            Some(Arc::clone(&binding)),
            r#"@"r50-in"!(1) | @"r50-side"!(2)"#,
        )
        .await;
        (runtime, evaluation, binding)
    };
    let (_, calibration, binding) = scenario(FUNDED).await;
    let recording = calibration
        .native_budget_recording
        .as_ref()
        .expect("a native run records");
    let introduction = recording
        .attempts
        .iter()
        .find(|attempt| {
            attempt.occurrence.stage == NativeAttemptStage::ProduceIntroduction
                && openers(&attempt.observation.authority.regions) == owner_at_store()
        })
        .expect("the owner introduces its send");
    let introduction_share = introduction
        .observation
        .measurement
        .expect("a measured introduction")
        .introduction_bytes
        * STORE_PRICE;
    let total = fold_debits(&calibration, &binding, FIRE_PRICE).get(&custody_of("owner"));
    let comm_share = total - introduction_share;
    assert!(comm_share > 0 && introduction_share > 0);

    let (runtime, evaluation, binding) = scenario(comm_share).await;
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    assert!(runtime.get_data(&channel("r50-out")).await.is_empty());
    assert_eq!(
        integers(&runtime.get_data(&channel("r50-side")).await),
        vec![2]
    );
    let recording = evaluation
        .native_budget_recording
        .as_ref()
        .expect("a native run records");
    assert_eq!(
        recording
            .attempts
            .iter()
            .filter(|attempt| attempt.owner_refused)
            .count(),
        1
    );
    assert_eq!(
        fold_debits(&evaluation, &binding, FIRE_PRICE).get(&custody_of("owner")),
        comm_share
    );
}

// ---- Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, design C+): the
// item test of a data owner, the deployer's seal of term 2, and the two scope decisions of rule
// (ii) (the coordinator's decisions 1 and 2 on the red-team of design C+).

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the COMM rows of
/// `evaluation`.
fn comm_rows(
    evaluation: &crate::rust::interpreter::interpreter::EvaluateResult,
) -> Vec<&crate::rust::interpreter::accounting::byte_receipts::ByteObservation> {
    evaluation
        .byte_observations
        .rows
        .iter()
        .filter(|row| row.kind == AuthorityByteEventKind::Comm)
        .map(|row| row.as_ref())
        .collect()
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, the item test; F:265,
/// F:367): the item test asks the owner of a datum for what the owner pays at the COMM. The owner
/// of a datum that a client's receive takes is D under design C+ and pays only its cell, so a
/// budget of one cell admits the datum: `sender`, whose seal has 1 unit, pays 1 x 7 = 7, and the
/// fold draws 7. One unit of REV less refuses it, and the datum is skipped like a pattern miss.
/// It binds DataOwnerPaysCell (control RowItemTest, which asks the owner for the whole row).
#[tokio::test]
async fn the_item_test_admits_a_data_owner_that_covers_only_its_cell() {
    for (budget, admitted) in [(STORE_PRICE, true), (STORE_PRICE - 1, false)] {
        let mut runtime = fresh_runtime().await;
        store(
            &mut runtime,
            b"item-store",
            r#"{% @"item-in"!(1) %}[ sender ]"#,
        )
        .await;
        let binding = binding_with(&[firer()], &[("sender", budget)]);
        let evaluation = play_observed(
            &mut runtime,
            b"item-fire",
            firer(),
            FIRE_PRICE,
            Some(Arc::clone(&binding)),
            r#"for (@x <- @"item-in") { @"item-out"!(x) }"#,
        )
        .await;
        let debits = fold_debits(&evaluation, &binding, FIRE_PRICE);
        let (taken, left, drawn) = match admitted {
            true => (vec![1], Vec::new(), STORE_PRICE),
            false => (Vec::new(), vec![1], 0),
        };
        assert_eq!(
            integers(&runtime.get_data(&channel("item-out")).await),
            taken,
            "budget {budget}"
        );
        assert_eq!(
            integers(&runtime.get_data(&channel("item-in")).await),
            left,
            "budget {budget}"
        );
        assert_eq!(debits.get(&custody_of("sender")), drawn, "budget {budget}");
    }
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, collapse (iii)):
/// term 2 of casper's `surfaces_under_one_seal_pay_once`. A receive sealed by `[d]`, the
/// deployer's own name, and an undecorated send of the same run meet. The seal's region has a
/// Name signature and the send's implicit region a Ground signature, so their identities (i)
/// differ, but both name the deployer's wallet and both are code of the running deployment: one
/// membrane (F:204). Collapse (iii) keeps the region of the continuation's seal, so the COMM row
/// has one region, `[d]`, and no mask. It binds OneCellPerMembrane (control EncodingSplit).
#[tokio::test]
async fn a_deployer_seal_and_the_implicit_region_of_one_run_are_one_region() {
    const KEY: [u8; 65] = [4; 65];
    let mut runtime = fresh_runtime().await;
    runtime
        .cost
        .set_deploy_signature_funded(b"term-2", Sig::Ground(principal_ground_v61(&KEY)));
    let deployer_id = models::rhoapi::Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrincipalIdBody(GPrincipalId {
            key_family: 1,
            public_key: KEY.to_vec(),
        })),
    }]);
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"new d(`rho:system:deployerId`) in { {% for (_ <- @"q") { Nil } %}[d] | @"q"!(1) }"#,
            HashMap::from([("rho:system:deployerId".to_owned(), deployer_id)]),
            Blake2b512Random::create_from_bytes(b"term-2"),
            None,
            priced_config(1_000_000, [1; 4], FIRE_PRICE),
        )
        .await
        .expect("the native evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    let deploy_id = runtime.cost.deploy_id();
    let introduction = |kind: AuthorityByteEventKind| {
        let regions: Vec<&CostRegion> = evaluation
            .byte_observations
            .rows
            .iter()
            .filter(|row| row.kind == kind)
            .flat_map(|row| row.authority.regions.iter())
            .collect();
        assert_eq!(regions.len(), 1, "{kind:?}");
        regions[0].clone()
    };
    let seal = introduction(AuthorityByteEventKind::ConsumeIntroduction);
    let implicit = introduction(AuthorityByteEventKind::ProduceIntroduction);
    assert!(matches!(
        seal.signature
            .as_ref()
            .and_then(|signature| signature.value.as_ref()),
        Some(cost_signature::Value::Name(_))
    ));
    assert_eq!(
        implicit.signature,
        Some(signature_of(&Sig::Ground(principal_ground_v61(&KEY))))
    );
    assert!(has_origin_identity(&seal, &deploy_id));
    assert!(has_origin_identity(&implicit, &deploy_id));
    assert_ne!(seal.instance_id, implicit.instance_id);
    let rows = comm_rows(&evaluation);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].authority.regions, vec![seal]);
    assert!(rows[0].data_only.is_empty());
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 1): a body on
/// the client's lane runs in the running deployment's membrane, because its seal has the
/// deployment's identity (i), and it forwards foreign code to the deployment's own receive. The
/// datum records the holder of the code as its caller, and the region that records a caller
/// keeps the entropy identity of its occurrence. So it never shares identity (i) with the
/// receive's region, whose terms have no caller (SA2): the COMM fires with no identity conflict
/// and costs two cells, as before design C+. The receive's region pays the row, and the caller
/// region pays its cell. It binds CanonicalIds (control CallerSharedId).
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:204, F:305; RT3 Q5): re-specified. The
/// datum records no caller, so the send of the client body takes the region that its context
/// opens: the running deployment's region, with the deployment's identity (i). It meets the
/// deployment's own receive, whose region has the same terms, so collapse (iii) gives one region:
/// the COMM costs one cell, as one membrane does, and the row has no data-only bit. It binds
/// OneCellPerMembrane (control CallerRecorded). The test was
/// `a_client_body_forwarding_foreign_code_to_its_own_receive_keeps_todays_cells`.
#[tokio::test]
async fn a_client_body_forwarding_foreign_code_to_its_own_receive_pays_one_cell() {
    let mut runtime = fresh_runtime().await;
    let client = [firer(), Sig::Ground(canon_ground("client"))];
    let evaluation = play_observed(
        &mut runtime,
        b"caller-forward",
        firer(),
        FIRE_PRICE,
        Some(binding(&client)),
        r#"for ({% @code <- @"cf-in" %}[ client ]) { @"cf-out"!(code) } |
           {% @"cf-in"!({ @"cf-run"!(1) }) %}[ sender ] |
           for (@p <- @"cf-out") { Nil }"#,
    )
    .await;
    let deploy_id = runtime.cost.deploy_id();
    assert!(runtime.get_data(&channel("cf-out")).await.is_empty());
    assert!(runtime
        .get_continuations(vec![channel("cf-out")])
        .await
        .is_empty());
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:204, F:305; RT3 Q5): no region
    // records a caller, so the row of the forwarded datum is the COMM row whose regions are all
    // regions of the running deployment. It is one cell. It was:
    // let forwarded: Vec<_> = comm_rows(&evaluation)
    //     .into_iter()
    //     .filter(|row| {
    //         row.authority
    //             .regions
    //             .iter()
    //             .any(|region| region.caller.is_some())
    //     })
    //     .collect();
    // assert_eq!(forwarded.len(), 1, "one COMM takes the forwarded datum");
    // let row = forwarded[0];
    // assert_eq!(
    //     row.authority.regions.len(),
    //     2,
    //     "two cells, as before design C+"
    // );
    // for (position, region) in row.authority.regions.iter().enumerate() {
    //     assert_eq!(
    //         openers(std::slice::from_ref(region)),
    //         signer_at(&firer(), FIRE_PRICE)
    //     );
    //     match region.caller.is_some() {
    //         true => {
    //             assert_eq!(region.caller, caller_named("sender", FIRE_PRICE));
    //             assert!(!has_origin_identity(region, &deploy_id));
    //             assert!(data_only_bit(&row.data_only, position));
    //         }
    //         false => {
    //             assert!(has_origin_identity(region, &deploy_id));
    //             assert!(!data_only_bit(&row.data_only, position));
    //         }
    //     }
    // }
    let rows = comm_rows(&evaluation);
    assert_eq!(rows.len(), 2, "the COMM on cf-in and the COMM on cf-out");
    let running = signer_at(&firer(), FIRE_PRICE);
    let forwarded: Vec<_> = rows
        .into_iter()
        .filter(|row| {
            row.authority
                .regions
                .iter()
                .all(|region| openers(std::slice::from_ref(region)) == running)
        })
        .collect();
    assert_eq!(forwarded.len(), 1, "one COMM takes the forwarded datum");
    let row = forwarded[0];
    assert_eq!(
        row.authority.regions.len(),
        1,
        "the forwarded datum and the receive are one membrane, so the row is one cell"
    );
    assert!(has_origin_identity(&row.authority.regions[0], &deploy_id));
    assert!(row.data_only.is_empty());
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 2): a
/// contract of the client that an earlier deployment installed runs, when a later deployment of
/// the client fires it, with no owner, as the client's own code does (the client's lane). Its seal
/// has the identity (i) of the earlier deployment, so its body keeps the entropy identity, and the
/// COMM of the body's send with the firing deployment's own receive has two regions: one cell for
/// the earlier membrane and one for the firing deployment's code (F:204). The COMM that fires the
/// contract has two regions too: the contract's seal, rekeyed by the COMM because a contract is
/// persistent, and the firing deployment's send. Rule (ii) in every body of the client's lane
/// would give the body's region the firing deployment's identity (i) and merge it with the
/// receive's region. It binds MembraneIsOneOrigin (control ClientLaneWide).
#[tokio::test]
async fn an_earlier_client_contract_and_the_firing_deployments_code_pay_two_cells() {
    let mut runtime = fresh_runtime().await;
    let lane = || run_binding(&firer(), Some(&[]));
    play(
        &mut runtime,
        b"lane-install",
        firer(),
        FIRE_PRICE,
        lane(),
        r#"contract @"lane-svc"(_) = { @"lane-out"!(1) }"#,
    )
    .await;
    let install = runtime.cost.deploy_id();
    let contract_seal = continuation_seal(&runtime, "lane-svc").await;
    assert_eq!(contract_seal.len(), 1);
    assert!(has_origin_identity(&contract_seal[0], &install));
    let contract_key: [u8; 32] = contract_seal[0]
        .instance_id
        .as_slice()
        .try_into()
        .expect("a 32-byte identity");
    let evaluation = play_observed(
        &mut runtime,
        b"lane-fire",
        firer(),
        FIRE_PRICE,
        lane(),
        r#"@"lane-svc"!(0) | for (_ <- @"lane-out") { Nil }"#,
    )
    .await;
    let fire = runtime.cost.deploy_id();
    assert_ne!(install, fire);
    let persistent: std::collections::BTreeSet<[u8; 32]> = [contract_key].into_iter().collect();
    let rows = comm_rows(&evaluation);
    assert_eq!(rows.len(), 2);
    let mut fired = 0;
    let mut forwarded = 0;
    for row in rows {
        assert_eq!(row.authority.regions.len(), 2, "two cells");
        assert_eq!(
            openers(&row.authority.regions),
            [
                signer_at(&firer(), FIRE_PRICE),
                signer_at(&firer(), FIRE_PRICE)
            ]
            .concat()
        );
        let own: Vec<bool> = row
            .authority
            .regions
            .iter()
            .map(|region| has_origin_identity(region, &fire))
            .collect();
        assert_eq!(
            own.iter().filter(|own| **own).count(),
            1,
            "one region of the firing code"
        );
        let rekeyed_seal = rekeyed_key(contract_key, &persistent, row.event_id);
        match row
            .authority
            .regions
            .iter()
            .position(|region| region.instance_id.as_slice() == rekeyed_seal.as_slice())
        {
            Some(position) => {
                fired += 1;
                assert!(!own[position]);
                for index in 0..2 {
                    assert_eq!(data_only_bit(&row.data_only, index), own[index]);
                }
            }
            None => {
                forwarded += 1;
                for (index, region) in row.authority.regions.iter().enumerate() {
                    assert!(!has_origin_identity(region, &install));
                    assert_eq!(data_only_bit(&row.data_only, index), !own[index]);
                }
            }
        }
    }
    assert_eq!((fired, forwarded), (1, 1));
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_solely_signed_value_from_held_data_is_admitted_in_the_owner_body_that_it_names() {
    let mallory = Sig::Ground(canon_ground("mallory"));
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-var-store",
        r#"for ({% @code <- @"r19-var-in" %}[ owner ]) { code }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r19-var-fire",
        mallory,
        FIRE_PRICE,
        true,
        r#"@"r19-var-in"!({% @"r19-var-out"!(1) %}[ owner ])"#,
    )
    .await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r19-var-out").await),
        owner_at_store(),
        "the seal of owner is checked against the membrane of owner's body that runs it, and \
         owner pays at owner's price (F:306, F:524)"
    );
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_sealed_datum_that_another_deployment_runs_is_refused() {
    let mallory = Sig::Ground(canon_ground("mallory"));
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-d4-store",
        r#"{% @"r19-d4-sealed"!({% @"r19-d4-ran"!(1) %}[ owner ]) %}[ owner ]"#,
    )
    .await;
    runtime
        .cost
        .set_deploy_signature_funded(b"r19-d4-run", mallory.clone());
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"for (@p <- @"r19-d4-sealed") { p }"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"r19-d4-run"),
            None,
            priced_config(1_000_000, [1; 4], FIRE_PRICE).with_owner_funding(binding(&[mallory])),
        )
        .await
        .expect("the native evaluation runs");
    let ran = data_openers(&runtime, "r19-d4-ran").await;
    assert!(
        evaluation.errors.iter().any(|error| format!("{error:?}")
            .contains("a signed term may name only the signatures of the deployment's signers")),
        "a seal of owner that mallory's deployment runs names neither a signer of it nor a \
         wallet that it holds, so it is refused and not lifted (F:307); errors {:?}, the \
         regions on r19-d4-ran {ran:?}",
        evaluation.errors
    );
    assert!(ran.is_empty(), "{ran:?}");
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_solely_signed_element_of_held_data_is_admitted_at_the_method_exit() {
    let mallory = Sig::Ground(canon_ground("mallory"));
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-method-store",
        r#"for ({% @list <- @"r19-method-in" %}[ owner ]) { list.nth(0) }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r19-method-fire",
        mallory,
        FIRE_PRICE,
        true,
        r#"@"r19-method-in"!([{% @"r19-method-out"!(1) %}[ owner ]])"#,
    )
    .await;
    assert_eq!(
        openers(&datum_seal(&runtime, "r19-method-out").await),
        owner_at_store(),
        "an element of held data that is solely signed by owner is checked against the \
         membrane of owner's body that runs it (F:306, F:524)"
    );
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
#[tokio::test]
async fn a_seal_of_the_sender_in_held_data_is_refused_in_an_owner_body() {
    let mallory = Sig::Ground(canon_ground("mallory"));
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-d3-store",
        r#"for ({% @code <- @"r19-d3-in" %}[ owner ]) { code }"#,
    )
    .await;
    runtime
        .cost
        .set_deploy_signature_funded(b"r19-d3-run", mallory.clone());
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"@"r19-d3-in"!({% @"r19-d3-out"!(1) %}[ mallory ])"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"r19-d3-run"),
            None,
            priced_config(1_000_000, [1; 4], FIRE_PRICE).with_owner_funding(binding(&[mallory])),
        )
        .await
        .expect("the native evaluation runs");
    let out = data_openers(&runtime, "r19-d3-out").await;
    assert!(
        evaluation.errors.iter().any(|error| format!("{error:?}")
            .contains("a signed term may name only the signatures of the deployment's signers")),
        "the seal of mallory is checked against the membrane of owner's body that runs it, and \
         not against the deployment that wrote it, so it is refused (F:204, F:306); errors \
         {:?}, the regions on r19-d3-out {out:?}",
        evaluation.errors
    );
    assert!(out.is_empty(), "{out:?}");
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:306, F:524; ARB3 Q4; D5): inverted. The
// mixed value runs inline under the membrane of owner's body, so the seal of owner is checked
// against that membrane and admitted, at owner's price. The test was
// `a_seal_in_mixed_held_data_runs_for_its_holder_and_is_refused`.
#[tokio::test]
async fn a_seal_in_mixed_received_data_is_admitted_in_the_owner_body() {
    let mallory = Sig::Ground(canon_ground("mallory"));
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-d5-store",
        r#"for ({% @code <- @"r19-d5-in" %}[ owner ]) { code }"#,
    )
    .await;
    runtime
        .cost
        .set_deploy_signature_funded(b"r19-d5-run", mallory.clone());
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"@"r19-d5-in"!({% @"r19-d5-out"!(1) %}[ owner ] | @"r19-d5-side"!(2))"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"r19-d5-run"),
            None,
            priced_config(1_000_000, [1; 4], FIRE_PRICE).with_owner_funding(binding(&[mallory])),
        )
        .await
        .expect("the native evaluation runs");
    let out = data_openers(&runtime, "r19-d5-out").await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:306, F:524; ARB3 Q4; D5). It was:
    // assert!(
    //     evaluation.errors.iter().any(|error| format!("{error:?}")
    //         .contains("a signed term may name only the signatures of the deployment's signers")),
    //     "mixed held data runs for its holder mallory, whose deployment does not sign for owner \
    //      (residual D5); errors {:?}, the regions on r19-d5-out {out:?}",
    //     evaluation.errors
    // );
    // assert!(out.is_empty(), "{out:?}");
    assert!(
        evaluation.errors.is_empty(),
        "the seal of owner is checked against the membrane of owner's body that runs the mixed \
         value, and admitted (F:306, F:524); errors {:?}, the regions on r19-d5-out {out:?}",
        evaluation.errors
    );
    assert_eq!(out, vec![owner_at_store()]);
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:306; ARB3 Q4; path 2): inverted.
// The stored body holds no held term, so no signed term in it names the sender. The later firing
// runs the stored receive's body under owner's membrane, so the seal of owner is checked against
// that membrane and admitted, at owner's price. The test was
// `a_held_term_whose_body_is_a_signed_value_runs_for_its_holder`.
#[tokio::test]
async fn a_signed_value_that_a_stored_body_captures_is_admitted_for_the_owner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-p2-store",
        r#"for ({% @code <- @"r19-p2-in" %}[ owner ]) { for (_ <- @"r19-p2-tick") { code } }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"r19-p2-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"r19-p2-in"!({% @"r19-p2-out"!(1) %}[ owner ]) %}[ sender ]"#,
    )
    .await;
    let stored = continuation_body(&runtime, "r19-p2-tick").await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; path 2). It was:
    // assert!(holds_held_term(&stored), "{stored:?}");
    // assert_eq!(stored.cost_signed_terms[0].signature, Some(named("sender")));
    assert!(
        stored
            .cost_signed_terms
            .iter()
            .all(|term| term.signature != Some(named("sender"))),
        "{stored:?}"
    );
    runtime
        .cost
        .set_deploy_signature_funded(b"r19-p2-later", later_firer());
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"@"r19-p2-tick"!(Nil)"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"r19-p2-later"),
            None,
            priced_config(1_000_000, [1; 4], LATER_PRICE)
                .with_owner_funding(binding(&[later_firer()])),
        )
        .await
        .expect("the native evaluation runs");
    let out = data_openers(&runtime, "r19-p2-out").await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:306; ARB3 Q4; path 2). It
    // was:
    // assert!(
    //     evaluation.errors.iter().any(|error| format!("{error:?}")
    //         .contains("a signed term may name only the signatures of the deployment's signers")),
    //     "the held term runs for its holder sender, whose membrane does not name owner \
    //      (residual path 2); errors {:?}, the regions on r19-p2-out {out:?}",
    //     evaluation.errors
    // );
    // assert!(out.is_empty(), "{out:?}");
    assert!(
        evaluation.errors.is_empty(),
        "the seal of owner is checked against the membrane of the stored receive of owner, and \
         admitted (F:306); errors {:?}, the regions on r19-p2-out {out:?}",
        evaluation.errors
    );
    assert_eq!(out, vec![owner_at_store()]);
}

// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:308; change 4; path 3): inverted as
// `a_solely_signed_value_in_a_system_body_is_refused` below. No commit holds this text, so it
// stays here. It was:
// // Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
// #[tokio::test]
// async fn a_solely_signed_value_in_a_system_body_is_checked_against_its_caller() {
//     let mut runtime = fresh_runtime().await;
//     evaluate_as_system(
//         &mut runtime,
//         b"r19-sys-store",
//         r#"for (p <= @"r19-sys") { *p }"#,
//     )
//     .await;
//     run_as(
//         &mut runtime,
//         b"r19-sys-caller",
//         firer(),
//         FIRE_PRICE,
//         true,
//         r#"{% @"r19-sys"!({% @"r19-sys-caller-out"!(1) %}[ sender ]) %}[ sender ]"#,
//     )
//     .await;
//     assert_eq!(
//         openers(&datum_seal(&runtime, "r19-sys-caller-out").await),
//         sender_at(FIRE_PRICE),
//         "a system body runs a held value for its caller at the caller's price (residual path 3)"
//     );
//     runtime
//         .cost
//         .set_deploy_signature_funded(b"r19-sys-owner", firer());
//     let evaluation = runtime
//         .evaluate_with_native_phlo(
//             r#"{% @"r19-sys"!({% @"r19-sys-owner-out"!(1) %}[ owner ]) %}[ sender ]"#,
//             HashMap::new(),
//             Blake2b512Random::create_from_bytes(b"r19-sys-owner"),
//             None,
//             priced_config(1_000_000, [1; 4], FIRE_PRICE).with_owner_funding(binding(&[firer()])),
//         )
//         .await
//         .expect("the native evaluation runs");
//     let out = data_openers(&runtime, "r19-sys-owner-out").await;
//     assert!(
//         evaluation.errors.iter().any(|error| format!("{error:?}")
//             .contains("a signed term may name only the signatures of the deployment's signers")),
//         "the seal of owner is checked against the caller sender, not against the running \
//          deployment, which signs for owner (residual path 3); errors {:?}, the regions on \
//          r19-sys-owner-out {out:?}",
//         evaluation.errors
//     );
//     assert!(out.is_empty(), "{out:?}");
// }

// Added by the ca-canary merge of 2026-12-01 (DR-146; F:308; change 4; path 3): the inverse of
// `a_solely_signed_value_in_a_system_body_is_checked_against_its_caller`. A system body has no
// seal record, so a solely signed value that it runs is refused whichever wallet its seal names,
// the sender's or the owner's, and neither value leaves a datum.
#[tokio::test]
async fn a_solely_signed_value_in_a_system_body_is_refused() {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(
        &mut runtime,
        b"r19-sys-store",
        r#"for (p <= @"r19-sys") { *p }"#,
    )
    .await;
    let mut outcomes = Vec::with_capacity(2);
    for (name, deploy, out) in [
        ("sender", b"r19-sys-caller".as_slice(), "r19-sys-caller-out"),
        ("owner", b"r19-sys-owner".as_slice(), "r19-sys-owner-out"),
    ] {
        runtime.cost.set_deploy_signature_funded(deploy, firer());
        let evaluation = runtime
            .evaluate_with_native_phlo(
                &r#"{% @"r19-sys"!({% @"OUT"!(1) %}[ NAME ]) %}[ sender ]"#
                    .replace("OUT", out)
                    .replace("NAME", name),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(deploy),
                None,
                priced_config(1_000_000, [1; 4], FIRE_PRICE)
                    .with_owner_funding(binding(&[firer()])),
            )
            .await
            .expect("the native evaluation runs");
        let refused = evaluation.errors.iter().any(|error| {
            format!("{error:?}")
                .contains("a signed term may name only the signatures of the deployment's signers")
        });
        outcomes.push((name, refused, data_openers(&runtime, out).await));
    }
    assert_eq!(
        outcomes,
        vec![("sender", true, Vec::new()), ("owner", true, Vec::new())],
        "(seal, refused, the regions of the data that the sealed value sends): a system body has \
         no seal record (F:308)"
    );
}

// Added by the ca-canary merge of 2026-11-30 (R-19; arbitration of 2026-11-30, section 2).
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q4): inverted. The stack runs
// under the membrane of owner's body that receives it, so the stored bytes of its mint are charged
// under owner's region. The test was `a_stack_signed_only_by_a_kind_in_held_data_runs_for_its_holder`.
#[tokio::test]
async fn a_stack_signed_only_by_a_kind_in_received_data_runs_for_the_owner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"r19-kind-store",
        r#"for ({% @code <- @"r19-kind-in" %}[ owner ]) { code }"#,
    )
    .await;
    let evaluation = play_observed(
        &mut runtime,
        b"r19-kind-fire",
        firer(),
        FIRE_PRICE,
        run_binding(&firer(), Some(&[])),
        r#"new kind, slot in { @"r19-kind-in"!({% slot :: () %}[ kind ]) }"#,
    )
    .await;
    assert!(
        runtime.get_data(&channel("r19-kind-in")).await.is_empty(),
        "owner's body fires"
    );
    let introductions: Vec<Vec<CostRegion>> = evaluation
        .native_budget_recording
        .expect("a native run records")
        .attempts
        .iter()
        .filter(|attempt| {
            matches!(
                attempt.occurrence.stage,
                NativeAttemptStage::ProduceIntroduction
            )
        })
        .map(|attempt| attempt.observation.authority.regions.clone())
        .collect();
    assert!(
        introductions.len() >= 2,
        "the client's send and the deposit of the mint: {introductions:?}"
    );
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q4). It was:
    // assert!(
    //     introductions
    //         .iter()
    //         .flatten()
    //         .all(|region| region.signature != Some(named("owner"))),
    //     "a stack signed only by a kind keeps the switch to its holder, so no stored byte of its \
    //      mint is charged under owner's seal (residual of R-19): {introductions:?}"
    // );
    assert!(
        introductions
            .iter()
            .flatten()
            .any(|region| region.signature == Some(named("owner"))),
        "a stack signed only by a kind runs under owner's membrane, so stored bytes of its mint \
         are charged under owner's region: {introductions:?}"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A2: with an owner binding, an owner body runs
// the unsealed process of a sealed sender and of a client under the owner's membrane, at the
// owner's price; the inverse of a_process_held_in_an_owner_body_runs_for_its_sender (F:305, F:524)).
#[tokio::test]
async fn an_owner_body_runs_received_processes_under_its_membrane_at_its_price() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"a2-store",
        r#"for ({% @code <- @"a2-in" %}[ owner ]) { code } |
           for ({% @code <- @"a2-client-in" %}[ owner ]) { code }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"a2-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"a2-in"!({ @"a2-out"!(1) }) %}[ sender ] |
           @"a2-client-in"!({ @"a2-client-out"!(2) })"#,
    )
    .await;
    assert_eq!(
        (
            openers(&datum_seal(&runtime, "a2-out").await),
            openers(&datum_seal(&runtime, "a2-client-out").await)
        ),
        (owner_at_store(), owner_at_store()),
        "the process of the sender and the process of the client run under the owner's membrane"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A4: a later firing of a receive that an owner
// body stored with a sender's code in it charges the owner of the stored seal at the owner's price;
// the inverse of a_held_process_that_substitution_stores_keeps_its_sender_and_price (F:256, F:264,
// F:305)).
#[tokio::test]
async fn a_later_firing_of_captured_code_charges_the_owner_of_the_stored_seal() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"a4-store",
        r#"for ({% @code <- @"a4-in" %}[ owner ]) { for (_ <- @"a4-tick") { code } }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"a4-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"{% @"a4-in"!({ @"a4-out"!(1) }) %}[ sender ]"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"a4-later",
        later_firer(),
        LATER_PRICE,
        true,
        r#"@"a4-tick"!(Nil)"#,
    )
    .await;
    assert_eq!(
        openers(&datum_seal(&runtime, "a4-out").await),
        owner_at_store(),
        "the captured code runs under the membrane of the stored receive"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A4: an owner body runs a client's code now and
// again in a later firing of the receive that it stored, both times for the owner at the owner's
// price; the inverse of a_client_sender_pays_now_and_as_an_owner_later (F:256, F:264, F:305)).
#[tokio::test]
async fn a_clients_code_that_an_owner_body_runs_now_and_later_charges_the_owner() {
    let mut runtime = fresh_runtime().await;
    store(
        &mut runtime,
        b"a4c-store",
        r#"for ({% @code <- @"a4c-in" %}[ owner ]) { code | for (_ <- @"a4c-tick") { code } }"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"a4c-fire",
        firer(),
        FIRE_PRICE,
        true,
        r#"@"a4c-in"!({ @"a4c-out"!(1) })"#,
    )
    .await;
    run_as(
        &mut runtime,
        b"a4c-later",
        later_firer(),
        LATER_PRICE,
        true,
        r#"@"a4c-tick"!(Nil)"#,
    )
    .await;
    assert_eq!(
        data_openers(&runtime, "a4c-out").await,
        vec![owner_at_store(), owner_at_store()],
        "both runs of the client's code are the owner's work"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A5: a persistent re-run never charges the
// sender: a persistent copy (`y!!(code)`) that two receives of owner run, and a persistent receive
// of the storer that runs two copies, run each copy under the membrane of the receive, so each run
// completes as the work of the receive's owner (F:305; DR-135, "Scope of repeated runs")).
#[tokio::test]
async fn a_persistent_rerun_of_a_senders_code_never_charges_the_sender() {
    let cases = [
        (
            "persistent copy",
            r#"for ({% @code <- @"a5-in" %}[ owner ]) { code } |
               for ({% @code <- @"a5-in" %}[ owner ]) { code }"#,
            r#"{% @"a5-in"!!({ @"a5-out"!(1) }) %}[ sender ]"#,
        ),
        (
            "persistent receive",
            r#"for (@code <= @"a5-in") { code }"#,
            r#"{% @"a5-in"!({ @"a5-out"!(1) }) | @"a5-in"!({ @"a5-out"!(2) }) %}[ sender ]"#,
        ),
    ];
    let mut observed = Vec::with_capacity(cases.len());
    for (case, stored, sent) in cases {
        let mut runtime = fresh_runtime().await;
        store(&mut runtime, b"a5-store", stored).await;
        runtime
            .cost
            .set_deploy_signature_funded(b"a5-fire", firer());
        let evaluation = runtime
            .evaluate_with_native_phlo(
                sent,
                HashMap::new(),
                Blake2b512Random::create_from_bytes(b"a5-fire"),
                None,
                priced_config(1_000_000, [1; 4], FIRE_PRICE)
                    .with_owner_funding(binding(&[firer()])),
            )
            .await
            .expect("the native evaluation runs");
        observed.push((
            case,
            evaluation.errors,
            data_openers(&runtime, "a5-out").await,
        ));
    }
    let storer_at_store = signer_at(&storer(), STORE_PRICE);
    assert_eq!(
        observed,
        vec![
            ("persistent copy", Vec::new(), vec![
                owner_at_store(),
                owner_at_store()
            ]),
            ("persistent receive", Vec::new(), vec![
                storer_at_store.clone(),
                storer_at_store
            ]),
        ],
        "(case, errors, the regions of the data that the runs send): each run of the sender's code \
         completes as the work of the receive's owner"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A6: with or without an owner binding, a system
// body runs the process that it receives in residue mode: the data that the process leaves now and
// in a later firing are Unit residue, and the residue records no caller; the inverse of
// a_held_process_in_a_system_body_runs_for_its_recorded_caller (F:267, F:305, F:308)).
#[tokio::test]
async fn a_system_body_runs_received_processes_in_residue_mode() {
    let no_extra: &[Sig] = &[];
    let unit = |openers: &[(CostSignature, u64)]| {
        !openers.is_empty()
            && openers
                .iter()
                .all(|(signature, _)| is_unit_cost_signature(signature))
    };
    let mut wrong = Vec::with_capacity(2);
    for extra in [Some(no_extra), None] {
        let outcome = system_body_outcome("owner", extra).await;
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): the change removes
        // the caller field, so no residue region records a caller by construction. It was:
        // let callers: Vec<Option<CostCaller>> = outcome
        //     .residue
        //     .iter()
        //     .map(|region| region.caller.clone())
        //     .collect();
        // if !(unit(&outcome.held_now)
        //     && callers.iter().all(Option::is_none)
        //     && unit(&outcome.held_later))
        // {
        //     wrong.push(format!(
        //         "binding {}: held now {:?}, residue callers {callers:?}, held later {:?}",
        //         extra.is_some(),
        //         outcome.held_now,
        //         outcome.held_later
        //     ));
        // }
        if !(unit(&outcome.held_now) && unit(&outcome.held_later)) {
            wrong.push(format!(
                "binding {}: held now {:?}, held later {:?}",
                extra.is_some(),
                outcome.held_now,
                outcome.held_later
            ));
        }
    }
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller
    // field. It was:
    // "a system body's received processes leave Unit residue and record no caller: {wrong:#?}"
    assert!(
        wrong.is_empty(),
        "a system body's received processes leave Unit residue: {wrong:#?}"
    );
}

// Added by the ca-canary merge of 2026-12-01 (DR-146; A8, path 3: a system body has no seal record,
// so a seal in code that it receives is refused whichever signer it names, the sender or the owner
// that the firer co-signs; the inverse of
// a_solely_signed_value_in_a_system_body_is_checked_against_its_caller (F:308; change 4)).
#[tokio::test]
async fn a_seal_in_code_that_a_system_body_receives_has_no_authority() {
    let mut runtime = fresh_runtime().await;
    evaluate_as_system(
        &mut runtime,
        b"a8-sys-store",
        r#"for (p <= @"a8-sys") { *p }"#,
    )
    .await;
    let mut outcomes = Vec::with_capacity(2);
    for (name, deploy) in [
        ("sender", b"a8-sys-sender".as_slice()),
        ("owner", b"a8-sys-owner".as_slice()),
    ] {
        runtime.cost.set_deploy_signature_funded(deploy, firer());
        let evaluation = runtime
            .evaluate_with_native_phlo(
                &r#"{% @"a8-sys"!({% @"a8-sys-NAME-out"!(1) %}[ NAME ]) %}[ sender ]"#
                    .replace("NAME", name),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(deploy),
                None,
                priced_config(1_000_000, [1; 4], FIRE_PRICE)
                    .with_owner_funding(binding(&[firer()])),
            )
            .await
            .expect("the native evaluation runs");
        outcomes.push((
            name,
            !evaluation.errors.is_empty(),
            data_openers(&runtime, &format!("a8-sys-{name}-out")).await,
        ));
    }
    assert_eq!(
        outcomes,
        vec![("sender", true, Vec::new()), ("owner", true, Vec::new())],
        "(seal, refused, the regions of the data that the sealed code sends)"
    );
}
