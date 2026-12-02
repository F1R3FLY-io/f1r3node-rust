//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
//! step 5): the REV natives in native replay (lanes/I/recfmt-design.md 9.7). Each test plays a
//! deploy on a runtime over a pre-state with funded wallets and replays its trace in a native
//! session over the same pre-state. The natives of the replay read and write their cells through
//! the session's cell view, and the replay's changes give the root of play's changes.

use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrincipalId, GUnforgeable};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::history_repository::HistoryRepository;
use rspace_plus_plus::rspace::hot_store::{HotStore, HotStoreInstances};
use rspace_plus_plus::rspace::hot_store_action::HotStoreAction;

use super::*;
use crate::rust::interpreter::accounting::rev_stack::bond::bond_owner;
use crate::rust::interpreter::accounting::rev_stack::native::{
    handle, rev_wallet_definition, REV_WALLET_URN,
};
use crate::rust::interpreter::accounting::rev_stack::reserve::{set_reservation, Reservation};
use crate::rust::interpreter::accounting::rev_stack::{
    HotStoreCells, RevAmount, RevStacks, WalletOwner,
};
use crate::rust::interpreter::accounting::{principal_ground_v61, Sig};
use crate::rust::interpreter::contract_call::ContractCall;
use crate::rust::interpreter::rho_type::RhoString;
use crate::rust::interpreter::system_processes::{BodyRefs, FixedChannels};
use crate::rust::interpreter::util::vault_address::VaultAddress;

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6):
// the stored bytes of the REV natives in metered runs.
mod native_wallet_bytes;

type RhoSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
type History = Arc<
    Box<
        dyn HistoryRepository<Par, BindPattern, ListParWithRandom, TaggedContinuation>
            + Send
            + Sync,
    >,
>;
type Actions = Vec<HotStoreAction<Par, BindPattern, ListParWithRandom, TaggedContinuation>>;

const PAYER_KEY: [u8; 65] = [4; 65];
const PAYEE_KEY: [u8; 65] = [5; 65];
const OTHER_KEY: [u8; 65] = [6; 65];
const LIMIT: u64 = 1_000_000;
const WEIGHTS: [u64; 4] = [1, 1, 1, 1];
const PRICE: u64 = 1;
const BLOCK_NUMBER: i64 = 7;

fn payer() -> WalletOwner {
    WalletOwner::from_ground(&principal_ground_v61(&PAYER_KEY))
        .expect("a key ground names a wallet")
}

fn key_wallet(key: &[u8; 65]) -> WalletOwner {
    WalletOwner::from_deployer_id(key).expect("a key names a wallet")
}

fn address(key: &[u8; 65]) -> String {
    VaultAddress::from_deployer_id(key.to_vec())
        .expect("a key names an address")
        .to_base58()
}

fn hex(key: &[u8; 65]) -> String {
    let mut text = String::with_capacity(key.len() * 2);
    for byte in key {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn out() -> Par { models::rust::utils::new_gstring_par("out".to_owned(), Vec::new(), false) }

/// The deploy's `rho:system:deployerId`, the principal of the payer's key as casper binds it.
fn compile(term: &str) -> Par {
    let deployer_id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrincipalIdBody(GPrincipalId {
            key_family: 1,
            public_key: PAYER_KEY.to_vec(),
        })),
    }]);
    Compiler::source_to_adt_with_normalizer_env(
        term,
        HashMap::from([("rho:system:deployerId".to_owned(), deployer_id)]),
    )
    .expect("the term compiles")
}

fn rand() -> Blake2b512Random { Blake2b512Random::create_from_bytes(b"rev cells") }

/// A budget for one native run, signed by the payer's key ground.
fn metered_budget() -> RuntimeBudget {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_signature_funded(b"rev cells", Sig::Ground(principal_ground_v61(&PAYER_KEY)));
    budget
        .reset_for_native_execution(priced_config(LIMIT, WEIGHTS, PRICE))
        .expect("a native configuration");
    budget
}

/// The root of a checkpoint of `actions` over `history`: the mid_root of one run.
fn merged_root(history: &History, actions: Actions) -> Blake2b256Hash {
    history.checkpoint(actions).root()
}

/// Where the replay writes the hold that play wrote before the evaluation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HoldStore {
    /// The session's cell view, as `replay_one` writes it.
    Session,
    /// A separate hot store over the pre-state, as a pooled runtime would hold it.
    Pooled,
}

struct Case<'a> {
    term: &'a str,
    /// A term run in the genesis phase before the pre-state checkpoint.
    setup: Option<&'a str>,
    deposits: &'a [(WalletOwner, u64)],
    /// A hold on the payer's wallet, written before the evaluation.
    hold: Option<(u64, HoldStore)>,
    /// The replay's `rho:rev:wallet`: the registered definition or the negative control's.
    replay_wallet: fn() -> Definition,
    /// The wallets whose balances the test compares.
    wallets: &'a [WalletOwner],
}

#[derive(Debug)]
struct Outcome {
    played: Result<(), InterpreterError>,
    replayed: Result<(), InterpreterError>,
    complete: Result<(), RSpaceError>,
    play_root: Blake2b256Hash,
    replay_root: Option<Blake2b256Hash>,
    play_changes: usize,
    replay_changes: Option<usize>,
    play_out: Vec<Par>,
    replay_out: Option<Vec<Par>>,
    play_balances: Vec<RevAmount>,
    replay_balances: Option<Vec<RevAmount>>,
}

impl Outcome {
    fn replayed_as_played(&self) -> bool {
        self.replayed.is_ok()
            && self.complete.is_ok()
            && self.replay_root == Some(self.play_root.clone())
            && self.replay_out.as_ref() == Some(&self.play_out)
            && self.replay_balances.as_ref() == Some(&self.play_balances)
    }
}

/// The values of the data on `out`.
fn out_values(data: Vec<Datum<ListParWithRandom>>) -> Vec<Par> {
    let mut values = Vec::with_capacity(data.len());
    for datum in data {
        values.extend(datum.a.pars);
    }
    values
}

async fn run_setup(play: &RhoSpace, setup: &str) {
    let budget = metered_budget();
    let (reducer, _, _, _) = create_rho_env(
        play.clone(),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut Vec::new(),
        budget.clone(),
        ExternalServices::noop(),
        crate::rust::interpreter::io::handle_table::FileHandleTable::new(),
    )
    .await
    .expect("a setup environment");
    reducer
        .genesis_phase
        .store(true, std::sync::atomic::Ordering::Release);
    let scope = budget.enter_comm_accounting_scope();
    let (result, _) = reducer
        .inj_with_observation(
            compile(setup),
            Blake2b512Random::create_from_bytes(b"rev cells setup"),
        )
        .await;
    drop(scope);
    result.expect("the setup runs");
}

async fn play_and_replay(case: Case<'_>) -> Outcome {
    let mut stores = InMemoryStoreManager::new();
    let (play, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("in-memory stores"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("a play space");
    let deposits = RevStacks::over_hot_store(play.get_store());
    for (owner, amount) in case.deposits {
        deposits
            .deposit(owner, RevAmount::from_u64(*amount))
            .expect("a deposit");
    }
    if let Some(setup) = case.setup {
        run_setup(&play, setup).await;
    }
    play.create_checkpoint().await.expect("the pre-state");
    let history = play.get_history_repository();
    let parsed = compile(case.term);

    let budget = metered_budget();
    let (reducer, block_data, _, _) = create_rho_env(
        play.clone(),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![rev_wallet_definition()],
        budget.clone(),
        ExternalServices::noop(),
        crate::rust::interpreter::io::handle_table::FileHandleTable::new(),
    )
    .await
    .expect("a play environment");
    block_data.write().await.block_number = BLOCK_NUMBER;
    let held = |amount: u64| Reservation {
        visible: RevAmount::ZERO,
        held: RevAmount::from_u64(amount),
    };
    if let Some((amount, _)) = case.hold {
        set_reservation(&HotStoreCells(play.get_store()), &payer(), held(amount))
            .expect("play's hold");
    }
    let scope = budget.enter_comm_accounting_scope();
    let (played, _) = reducer.inj_with_observation(parsed.clone(), rand()).await;
    drop(scope);
    let play_store = play.get_store();
    let play_changes = play_store.changes();
    let play_changes_count = play_changes.len();
    let play_root = merged_root(&history, play_changes);
    let play_out = out_values(play_store.get_data(&out()));
    let play_stacks = RevStacks::over_hot_store(play_store);
    let mut play_balances = Vec::with_capacity(case.wallets.len());
    for wallet in case.wallets {
        play_balances.push(play_stacks.balance(wallet).expect("a play balance"));
    }

    let recording = budget
        .native_budget_recording()
        .expect("a budget recording")
        .expect("a native run");
    let operations = budget
        .native_operation_recording()
        .expect("an operation recording")
        .expect("a native run");
    let log = play.create_soft_checkpoint().await.log;
    let trace = with_priced_contract(LIMIT, WEIGHTS, PRICE, |contract| {
        contract
            .check_operation_journal(recording.session, &recording, operations, journal_limits())
            .expect("a checked journal")
    })
    .bind_trace(log.into(), NativeOperationTraceLimits {
        events: 10_000,
        source_entries: 100_000,
        source_bytes: 100_000_000,
        telemetry_items: 10_000,
        telemetry_bytes: 10_000_000,
    })
    .expect("a bound trace");

    let mut environment = create_native_replay_env(
        trace,
        history.clone(),
        Arc::new(Box::new(Matcher)),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![(case.replay_wallet)()],
        metered_budget(),
        ExternalServices::noop(),
    )
    .await
    .expect("a replay environment");
    environment.block_data.write().await.block_number = BLOCK_NUMBER;
    match case.hold {
        Some((amount, HoldStore::Session)) => {
            let cells = environment.cells().expect("the session's cells");
            set_reservation(cells.as_ref(), &payer(), held(amount)).expect("replay's hold");
        }
        Some((amount, HoldStore::Pooled)) => {
            let reader = history
                .get_history_reader(&history.root())
                .expect("a pre-state reader");
            let pooled = Arc::new(HotStoreInstances::create_from_hr(reader.base()));
            set_reservation(&HotStoreCells(pooled), &payer(), held(amount))
                .expect("the pooled hold");
        }
        None => {}
    }
    let (replayed, _) = tokio::time::timeout(
        Duration::from_secs(30),
        environment.evaluate_raw(parsed, rand()),
    )
    .await
    .expect("the replay completes");
    let complete = environment.check_complete().await;
    let replay_actions = environment.changes().await.ok();
    let replay_changes = replay_actions.as_ref().map(Vec::len);
    let replay_root = replay_actions.map(|actions| merged_root(&history, actions));
    let replay_out = environment.get_data(&out()).await.ok().map(out_values);
    let replay_balances = match environment.cells() {
        Ok(cells) => {
            let stacks = RevStacks::new(cells);
            let mut balances = Vec::with_capacity(case.wallets.len());
            for wallet in case.wallets {
                balances.push(stacks.balance(wallet).expect("a replay balance"));
            }
            Some(balances)
        }
        Err(_) => None,
    };
    Outcome {
        played,
        replayed,
        complete,
        play_root,
        replay_root,
        play_changes: play_changes_count,
        replay_changes,
        play_out,
        replay_out,
        play_balances,
        replay_balances,
    }
}

fn reply(success: bool, value: Par) -> Par {
    crate::rust::interpreter::rho_type::RhoTuple2::create_par((
        crate::rust::interpreter::rho_type::RhoBoolean::create_par(success),
        value,
    ))
}

fn transfer_term(amount: u64) -> String {
    format!(
        "new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{ w!(\"transfer\", (*d, \"{}\", \
         {amount}), \"out\") }}",
        address(&PAYEE_KEY)
    )
}

/// recfmt 9.7: a wallet transfer replays in the native session, with and without a hold that
/// refuses it. The replay's natives read the pre-state through the cell view, write through it,
/// and the replay's changes give play's root, reply and balances.
#[tokio::test]
async fn rev_wallet_transfer_replays_in_native_session() {
    assert_eq!(payer(), key_wallet(&PAYER_KEY));
    let term = transfer_term(700);
    let wallets = [payer(), key_wallet(&PAYEE_KEY)];
    let deposits = [(payer(), 1000)];
    let paid = play_and_replay(Case {
        term: &term,
        setup: None,
        deposits: &deposits,
        hold: None,
        replay_wallet: rev_wallet_definition,
        wallets: &wallets,
    })
    .await;
    assert!(paid.played.is_ok(), "{paid:?}");
    assert_eq!(paid.play_out, [reply(true, Par::default())]);
    assert_eq!(paid.play_balances, [
        RevAmount::from_u64(300),
        RevAmount::from_u64(700)
    ]);
    assert!(paid.replayed_as_played(), "{paid:?}");

    let refused = play_and_replay(Case {
        term: &term,
        setup: None,
        deposits: &deposits,
        hold: Some((500, HoldStore::Session)),
        replay_wallet: rev_wallet_definition,
        wallets: &wallets,
    })
    .await;
    assert_eq!(refused.play_out, [reply(
        false,
        RhoString::create_par("Insufficient funds".to_owned())
    )]);
    assert_eq!(refused.play_balances, [
        RevAmount::from_u64(1000),
        RevAmount::ZERO
    ]);
    assert!(refused.replayed_as_played(), "{refused:?}");
}

/// recfmt 9.1(d) and 9.7 (the same mid_root): the replay's changes list only the entries that
/// a write changed, so they are fewer than the hot store's, which also lists every entry that
/// play read; both give the same root over the pre-state.
#[tokio::test]
async fn session_changes_merge_like_hot_store_changes() {
    let term = transfer_term(250);
    let wallets = [payer(), key_wallet(&PAYEE_KEY)];
    let outcome = play_and_replay(Case {
        term: &term,
        setup: None,
        deposits: &[(payer(), 1000)],
        hold: None,
        replay_wallet: rev_wallet_definition,
        wallets: &wallets,
    })
    .await;
    assert!(outcome.replayed_as_played(), "{outcome:?}");
    let replay_changes = outcome.replay_changes.expect("the replay's changes");
    assert!(replay_changes > 0);
    assert!(replay_changes < outcome.play_changes, "{outcome:?}");
}

/// recfmt 9.6 and 9.7: `rho:rev:bond` and the bond admin natives, which the PoS contract
/// reaches through a channel that genesis captured, replay in the native session.
#[tokio::test]
async fn rev_bond_and_admin_replay_in_native_session() {
    let setup = "new rba(`rho:rev:bondAdmin`) in { contract @\"admin\"(@command, @argument, ack) \
                 = { rba!(command, argument, *ack) } }";
    let term = format!(
        "new rb(`rho:rev:bond`), d(`rho:system:deployerId`), k in {{ rb!(\"bond\", (*d, 50), *k) \
         | for (_ <- k) {{ @\"admin\"!(\"release\", (\"{}\".hexToBytes(), 20), \"out\") }} }}",
        hex(&PAYER_KEY)
    );
    let wallets = [payer(), bond_owner(&PAYER_KEY)];
    let outcome = play_and_replay(Case {
        term: &term,
        setup: Some(setup),
        deposits: &[(payer(), 1000)],
        hold: None,
        replay_wallet: rev_wallet_definition,
        wallets: &wallets,
    })
    .await;
    assert!(outcome.played.is_ok(), "{outcome:?}");
    assert_eq!(outcome.play_out, [reply(true, Par::default())]);
    assert_eq!(outcome.play_balances, [
        RevAmount::from_u64(970),
        RevAmount::from_u64(30)
    ]);
    assert!(outcome.replayed_as_played(), "{outcome:?}");
}

/// recfmt 9.5 and 9.7: moves out of two independent wallets race in the replay (DR-132), with
/// no lock across wallets; every interleaving gives play's state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn independent_wallet_moves_interleave_in_replay() {
    let term = format!(
        "new w(`rho:rev:wallet`), d(`rho:system:deployerId`), first, second, k in {{ \
         w!(\"transfer\", (*d, *first, 10), *k) | w!(\"transfer\", (*d, *second, 10), *k) | \
         for (_ <- k) {{ for (_ <- k) {{ w!(\"transfer\", (*first, \"{}\", 3), \"out\") | \
         w!(\"transfer\", (*second, \"{}\", 4), \"out\") }} }} }}",
        address(&PAYEE_KEY),
        address(&OTHER_KEY)
    );
    let wallets = [payer(), key_wallet(&PAYEE_KEY), key_wallet(&OTHER_KEY)];
    for _ in 0..8 {
        let outcome = play_and_replay(Case {
            term: &term,
            setup: None,
            deposits: &[(payer(), 1000)],
            hold: None,
            replay_wallet: rev_wallet_definition,
            wallets: &wallets,
        })
        .await;
        assert!(outcome.played.is_ok(), "{outcome:?}");
        assert_eq!(outcome.play_out, [
            reply(true, Par::default()),
            reply(true, Par::default())
        ]);
        assert_eq!(outcome.play_balances, [
            RevAmount::from_u64(980),
            RevAmount::from_u64(3),
            RevAmount::from_u64(4)
        ]);
        assert!(outcome.replayed_as_played(), "{outcome:?}");
    }
}

/// The replay backend without its `cells` override: the trait's default wraps `hot_store()`,
/// which native execution does not have.
struct DefaultCells(ExecutionSpace);

#[async_trait]
impl ExecutionBackend for DefaultCells {
    async fn consume(
        &self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persistent: bool,
        peeks: std::collections::BTreeSet<i32>,
    ) -> Result<ConsumeResult, RSpaceError> {
        self.0
            .consume(channels, patterns, continuation, persistent, peeks)
            .await
    }

    async fn produce(
        &self,
        channel: Par,
        data: ListParWithRandom,
        persistent: bool,
    ) -> Result<ProduceResult, RSpaceError> {
        self.0.produce(channel, data, persistent).await
    }

    async fn get_joins(&self, channel: Par) -> Result<Vec<Vec<Par>>, RSpaceError> {
        self.0.get_joins(channel).await
    }

    async fn is_replay(&self) -> bool { self.0.is_replay().await }

    async fn update_produce(
        &self,
        original: &Produce,
        updated: Produce,
    ) -> Result<(), RSpaceError> {
        self.0.update_produce(original, updated).await
    }

    fn hot_store(
        &self,
    ) -> Option<Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>>
    {
        self.0.hot_store()
    }
}

/// `rho:rev:wallet` as the replay ran it before the cell view: the native reads the cells of
/// the backend's default.
fn default_cells_wallet() -> Definition {
    Definition {
        urn: REV_WALLET_URN.to_string(),
        fixed_channel: FixedChannels::rev_wallet(),
        arity: 3,
        body_ref: BodyRefs::REV_WALLET,
        handler: Box::new(|ctx| {
            Box::new(move |args| {
                let ctx = ctx.clone();
                Box::pin(async move {
                    let invalid =
                        || InterpreterError::ReduceError("invalid wallet call".to_owned());
                    let call = ContractCall {
                        dispatcher: ctx.dispatcher.clone(),
                    };
                    let (produce, _, _, values) = call.unapply(args).ok_or_else(invalid)?;
                    let [command, argument, ack] = values.as_slice() else {
                        return Err(invalid());
                    };
                    let command = RhoString::unapply(command).ok_or_else(invalid)?;
                    let space = ctx.dispatcher.reducer()?.space.clone();
                    let cells = DefaultCells(space).cells();
                    let response = handle(cells, &command, argument, &[], None, BLOCK_NUMBER, None)
                        .ok_or_else(invalid)?;
                    produce(&[response], ack).await
                })
            })
        }),
        remainder: None,
    }
}

/// recfmt 9.7, negative control: without the override, the replay's wallet native finds no
/// cells (the default `None`, today's bug), its reply differs from play's, and the replay
/// fails.
#[tokio::test]
async fn native_execution_without_cells_differs() {
    let term = transfer_term(700);
    let wallets = [payer(), key_wallet(&PAYEE_KEY)];
    let outcome = play_and_replay(Case {
        term: &term,
        setup: None,
        deposits: &[(payer(), 1000)],
        hold: None,
        replay_wallet: default_cells_wallet,
        wallets: &wallets,
    })
    .await;
    assert!(outcome.played.is_ok(), "{outcome:?}");
    assert_eq!(outcome.play_out, [reply(true, Par::default())]);
    assert!(
        outcome.replayed.is_err() || outcome.complete.is_err(),
        "{outcome:?}"
    );
    assert!(!outcome.replayed_as_played());
}

/// recfmt 9.7, negative control: a hold that the replay writes on a pooled runtime's store, and
/// not through the session's cells, is not seen by `kept()` inside the evaluation. The transfer
/// that play refused then succeeds in the replay, and the replay fails.
#[tokio::test]
async fn replay_one_with_pooled_runtime_cells_differs() {
    let term = transfer_term(700);
    let wallets = [payer(), key_wallet(&PAYEE_KEY)];
    let outcome = play_and_replay(Case {
        term: &term,
        setup: None,
        deposits: &[(payer(), 1000)],
        hold: Some((500, HoldStore::Pooled)),
        replay_wallet: rev_wallet_definition,
        wallets: &wallets,
    })
    .await;
    assert_eq!(outcome.play_out, [reply(
        false,
        RhoString::create_par("Insufficient funds".to_owned())
    )]);
    assert!(
        outcome.replayed.is_err() || outcome.complete.is_err(),
        "{outcome:?}"
    );
    assert!(!outcome.replayed_as_played());
}
