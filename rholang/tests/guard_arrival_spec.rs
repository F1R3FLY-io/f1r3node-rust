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
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;
use rspace_plus_plus::rspace::trace::event::{Event, GuardCharge, IOEvent};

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

struct PayerOnly(u64);

impl Funding for PayerOnly {
    fn gates(&self, record: &SealRecord) -> bool {
        matches!(record.owner, WalletOwner::Unforgeable(_))
    }

    fn limit(&self, _wallet: &WalletOwner) -> RevAmount { RevAmount::from(self.0) }
}

struct Deploy {
    errors: Vec<InterpreterError>,
    charges: Vec<GuardCharge>,
    work: u64,
}

async fn deploy(
    runtime: &mut RhoRuntimeImpl,
    source: &str,
    price: u64,
    limit: &Arc<Limit>,
    seed: u8,
) -> Deploy {
    deploy_funded(
        runtime,
        source,
        price,
        MembraneMeter::play(limit.clone()),
        seed,
    )
    .await
}

async fn deploy_funded(
    runtime: &mut RhoRuntimeImpl,
    source: &str,
    price: u64,
    meter: Arc<MembraneMeter>,
    seed: u8,
) -> Deploy {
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
    let mut env = HashMap::new();
    env.insert("rho:system:deployerId".to_string(), Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: ALICE.to_vec(),
            })),
        }],
        ..Par::default()
    });
    let cost = Cost::create(i64::MAX, "guard arrival spec".to_string());
    let errors = runtime
        .evaluate(
            source,
            cost,
            env,
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .expect("evaluation runs")
        .errors;
    let work = runtime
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
        .sum();
    let log = runtime.create_soft_checkpoint().await.log;
    let charges = log
        .into_iter()
        .flat_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => produce.guard_charges,
            Event::IoEvent(IOEvent::Consume(consume)) => consume.guard_charges,
            _ => vec![],
        })
        .collect();
    Deploy {
        errors,
        charges,
        work,
    }
}

async fn fired(runtime: &RhoRuntimeImpl) -> bool {
    !runtime
        .get_data(&RhoString::create_par("fired".to_string()))
        .await
        .is_empty()
}

const RECEIVE: &str = r#"new t1 in { for(@r <- @"c" where {% r == 1 %}[t1]) { @"fired"!(true) } }"#;
const HOLDS: &str = r#"@"c"!(1)"#;
const DOES_NOT_HOLD: &str = r#"@"c"!(2)"#;

async fn in_runtime<F, Fut>(f: F)
where
    F: FnOnce(RhoRuntimeImpl) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    with_runtime("guard-arrival-", |runtime| async move {
        runtime.set_seal_records(true);
        f(runtime).await
    })
    .await
}

#[tokio::test]
async fn a_funded_guard_is_charged_once_to_its_payer_and_the_receive_fires() {
    in_runtime(|mut runtime| async move {
        let limit = Arc::new(Limit(AtomicU64::new(1_000_000)));
        let receive = deploy(&mut runtime, RECEIVE, 1, &limit, 1).await;
        assert!(receive.errors.is_empty(), "{:?}", receive.errors);
        assert!(receive.charges.is_empty());
        let send = deploy(&mut runtime, HOLDS, 1, &limit, 2).await;
        assert!(send.errors.is_empty(), "{:?}", send.errors);
        assert_eq!(send.charges.len(), 1);
        assert!(!send.charges[0].starved);
        assert!(send.charges[0].phlo > 0);
        assert_eq!(send.work, send.charges[0].phlo as u64);
        assert!(fired(&runtime).await);
    })
    .await;
}

#[tokio::test]
async fn a_guard_that_does_not_hold_is_charged_and_a_later_arrival_charges_only_the_new_candidate()
{
    in_runtime(|mut runtime| async move {
        let limit = Arc::new(Limit(AtomicU64::new(1_000_000)));
        deploy(&mut runtime, RECEIVE, 1, &limit, 1).await;
        let first = deploy(&mut runtime, DOES_NOT_HOLD, 1, &limit, 2).await;
        assert_eq!(first.charges.len(), 1);
        assert!(!first.charges[0].starved);
        assert!(!fired(&runtime).await);
        let second = deploy(&mut runtime, DOES_NOT_HOLD, 1, &limit, 3).await;
        assert_eq!(second.charges.len(), 1);
        assert_eq!(second.charges[0].phlo, first.charges[0].phlo);
        assert!(!fired(&runtime).await);
    })
    .await;
}

#[tokio::test]
async fn an_underfunded_receive_is_drained_and_starved_and_recovers_when_refunded() {
    in_runtime(|mut runtime| async move {
        let rich = Arc::new(Limit(AtomicU64::new(1_000_000)));
        let poor = Arc::new(Limit(AtomicU64::new(15)));
        deploy(&mut runtime, RECEIVE, 1, &rich, 1).await;
        let send = deploy(&mut runtime, HOLDS, 1, &poor, 2).await;
        assert!(send.errors.is_empty(), "{:?}", send.errors);
        assert_eq!(send.charges.len(), 1);
        assert!(send.charges[0].starved);
        let drained = send.charges[0].phlo;
        assert!(drained > 0 && drained <= 15, "{drained}");
        assert_eq!(send.work, drained as u64);
        assert!(!fired(&runtime).await);

        let refunded = deploy(&mut runtime, DOES_NOT_HOLD, 1, &rich, 3).await;
        assert_eq!(refunded.charges.len(), 1);
        assert!(!refunded.charges[0].starved);
        assert!(refunded.charges[0].phlo > 2 * drained);
        assert_eq!(refunded.work, refunded.charges[0].phlo as u64);
        assert!(!fired(&runtime).await);

        let matching = deploy(&mut runtime, HOLDS, 1, &rich, 4).await;
        assert!(!matching.charges[0].starved);
        assert!(fired(&runtime).await);
    })
    .await;
}

#[tokio::test]
async fn a_later_arrival_at_an_empty_payer_does_no_guard_work_and_charges_nothing() {
    in_runtime(|mut runtime| async move {
        let rich = Arc::new(Limit(AtomicU64::new(1_000_000)));
        let empty = Arc::new(Limit(AtomicU64::new(0)));
        deploy(&mut runtime, RECEIVE, 1, &rich, 1).await;
        let first = deploy(&mut runtime, HOLDS, 1, &empty, 2).await;
        assert_eq!(first.charges.len(), 1);
        assert!(first.charges[0].starved);
        assert_eq!(first.charges[0].phlo, 0);
        let second = deploy(&mut runtime, HOLDS, 1, &empty, 3).await;
        assert!(second.charges.is_empty(), "{:?}", second.charges);
        assert_eq!(second.work, 0);
        assert!(!fired(&runtime).await);
    })
    .await;
}

#[tokio::test]
async fn at_price_zero_no_receive_is_starved() {
    in_runtime(|mut runtime| async move {
        let empty = Arc::new(Limit(AtomicU64::new(0)));
        deploy(&mut runtime, RECEIVE, 0, &empty, 1).await;
        let send = deploy(&mut runtime, HOLDS, 0, &empty, 2).await;
        assert!(send.errors.is_empty(), "{:?}", send.errors);
        assert_eq!(send.charges.len(), 1);
        assert!(!send.charges[0].starved);
        assert!(fired(&runtime).await);
    })
    .await;
}

#[tokio::test]
async fn a_receive_that_arrives_at_waiting_data_is_charged_on_its_own_event() {
    in_runtime(|mut runtime| async move {
        let rich = Arc::new(Limit(AtomicU64::new(1_000_000)));
        deploy(&mut runtime, DOES_NOT_HOLD, 1, &rich, 1).await;
        deploy(&mut runtime, HOLDS, 1, &rich, 2).await;
        let receive = deploy(&mut runtime, RECEIVE, 1, &rich, 3).await;
        assert!(receive.errors.is_empty(), "{:?}", receive.errors);
        assert_eq!(receive.charges.len(), 1);
        assert!(!receive.charges[0].starved);
        assert_eq!(receive.work, receive.charges[0].phlo as u64);
        assert!(fired(&runtime).await);
    })
    .await;
}

#[tokio::test]
async fn the_budget_is_that_of_the_guards_payer_when_the_meter_does_not_gate_the_receive() {
    in_runtime(|mut runtime| async move {
        let rich = Arc::new(Limit(AtomicU64::new(1_000_000)));
        deploy(&mut runtime, RECEIVE, 1, &rich, 1).await;
        let send = deploy_funded(
            &mut runtime,
            HOLDS,
            1,
            MembraneMeter::play(Arc::new(PayerOnly(15))),
            2,
        )
        .await;
        assert!(send.errors.is_empty(), "{:?}", send.errors);
        let charges = send.charges;
        assert_eq!(charges.len(), 1);
        assert!(charges[0].starved);
        assert!(
            charges[0].phlo > 0 && charges[0].phlo <= 15,
            "{:?}",
            charges[0]
        );
        assert!(!fired(&runtime).await);
    })
    .await;
}
