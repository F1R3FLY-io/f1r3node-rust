//! Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
//! F6): the stored bytes of the REV natives in metered runs (S1a N1-N5, F6, F9). These are the
//! tests of native_wallet_bytes_spec that need a metered runtime (T1, T5, T6, T9, T11) and the F6
//! tests of the recording format (lanes/I/recfmt-design.md section 5). Each written datum of a move
//! is one `NativeStored` row: a produce source, a granted introduction, no COMM and no event in the
//! log.

use models::rhoapi::{CostSignature, GPrivate};
use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationCompletion;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent, Produce};
use shared::rust::u256::U256;

use super::*;
use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, sig_to_cost_signature, AuthorityByteEventKind,
};
use crate::rust::interpreter::accounting::byte_accounting::{
    produce_introduction_charge, produce_introduction_identity_of_hash, ByteCharge,
};
use crate::rust::interpreter::accounting::byte_receipts::{
    ByteObservation, ByteObservationSnapshot,
};
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
use crate::rust::interpreter::accounting::rev_stack::cell::{cell_amount, make_cell};
use crate::rust::interpreter::accounting::rev_stack::journal::{entries, open_journal};
use crate::rust::interpreter::accounting::rev_stack::native::handle_metered;
use crate::rust::interpreter::accounting::rev_stack::store_meter::{
    CellView, NativeStoreMeter, SpaceStoreMeter, StoreCharge, WrittenDatum,
};
use crate::rust::interpreter::accounting::rev_stack::{wallet_channel_of, CellStore, TokenKind};
use crate::rust::interpreter::accounting::{
    CheckedNativeOperationTrace, NativeBudgetRecording, NativeOperationRecord,
    NativeOperationSource, NativeOperationTraceError, NativeProduceSource,
};
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
use crate::rust::interpreter::rho_type::RhoName;

/// The id of the unforgeable name whose wallet the system and owner bodies move from.
const SLOT_ID: u8 = 9;
/// The URN through which a deploy names that slot.
const SLOT_URN: &str = "rho:test:slot";
/// The budget of a funded owner.
const FUNDED: u64 = u64::MAX / 4;

fn slot_name() -> GPrivate {
    GPrivate {
        id: vec![SLOT_ID; 32],
    }
}

fn slot_wallet() -> WalletOwner { WalletOwner::from_unforgeable(&slot_name()) }

/// A deploy term of the payer, which can also name the slot.
fn deploy_term(term: &str) -> Par {
    let deployer_id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrincipalIdBody(GPrincipalId {
            key_family: 1,
            public_key: PAYER_KEY.to_vec(),
        })),
    }]);
    Compiler::source_to_adt_with_normalizer_env(
        term,
        HashMap::from([
            ("rho:system:deployerId".to_owned(), deployer_id),
            (SLOT_URN.to_owned(), RhoName::create_par(slot_name())),
        ]),
    )
    .expect("the term compiles")
}

fn payer_signature() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(principal_ground_v61(&PAYER_KEY)))
        .expect("a ground signature")
}

fn owner_signature() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(canon_ground("owner"))).expect("a ground signature")
}

/// The deployment that stores the owner body: it co-signs `owner`, whose seal the body takes
/// (F:307).
fn storer() -> Sig {
    Sig::And(
        Box::new(Sig::Ground(vec![1])),
        Box::new(Sig::Ground(canon_ground("owner"))),
    )
}

fn cell(owner: &WalletOwner, amount: u64) -> WrittenDatum {
    let channel = wallet_channel_of(owner, &TokenKind::rev());
    let datum =
        make_cell(&channel, RevAmount::from_u64(amount)).expect("a positive amount makes a cell");
    (channel, datum)
}

fn channel_hash(channel: &Par) -> [u8; 32] {
    Produce::create(channel, &0u8, false)
        .channel_hash
        .0
        .as_slice()
        .try_into()
        .expect("a channel digest has 32 bytes")
}

/// A budget of the payer's deployment with the limit `limit`, and the owner funding of
/// `binding`.
fn budget_for(limit: u64, binding: Option<&Arc<OwnerFundingBinding>>) -> RuntimeBudget {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_signature_funded(b"rev cells", Sig::Ground(principal_ground_v61(&PAYER_KEY)));
    let config = priced_config(limit, WEIGHTS, PRICE);
    let config = match binding {
        Some(binding) => config.with_owner_funding(Arc::clone(binding)),
        None => config,
    };
    budget
        .reset_for_native_execution(config)
        .expect("a native configuration");
    budget
}

/// The purse locator of these tests: each signature is one purse, whose custody is its lane.
fn test_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

/// The owner funding of a run of the payer: the table funds `owner` and the payer.
fn owner_binding() -> Arc<OwnerFundingBinding> {
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = [owner_signature(), payer_signature()]
        .into_iter()
        .map(|signature| {
            let custody = cost_signature_to_sig(&signature)
                .expect("a canonical signature")
                .lane_hash();
            (custody, OwnerTableEntry {
                budget: U256::from_u64(FUNDED),
                funded: false,
            })
        })
        .collect();
    entries.sort_by_key(|(custody, _)| *custody);
    let room = entries.len();
    Arc::new(OwnerFundingBinding::new(
        [Sig::Ground(principal_ground_v61(&PAYER_KEY)).lane_hash()]
            .into_iter()
            .collect(),
        test_purse,
        OwnerTable::new(entries, room).expect("distinct custody keys"),
    ))
}

/// A metered run of the payer's deployment over a pre-state with funded wallets.
struct Run {
    term: String,
    deposits: Vec<(WalletOwner, u64)>,
    /// A term run in the genesis phase before the pre-state checkpoint.
    setup: Option<String>,
    /// A term stored by `storer` before the pre-state checkpoint.
    owner_store: Option<String>,
    binding: Option<Arc<OwnerFundingBinding>>,
    /// Whether the run's journal is open, as for every user run (v6/executor.rs:297, :377).
    journal: bool,
    limit: u64,
    /// The replay's `rho:rev:wallet`.
    replay_wallet: fn() -> Definition,
}

impl Run {
    fn new(term: String) -> Self {
        Self {
            term,
            deposits: vec![(payer(), 1000)],
            setup: None,
            owner_store: None,
            binding: None,
            journal: true,
            limit: LIMIT,
            replay_wallet: rev_wallet_definition,
        }
    }
}

struct Played {
    result: Result<(), InterpreterError>,
    store: Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
    history: History,
    parsed: Par,
    recording: NativeBudgetRecording,
    operations: Arc<[NativeOperationRecord]>,
    observations: ByteObservationSnapshot,
    log: Vec<Event>,
    root: Blake2b256Hash,
}

struct Replayed {
    result: Result<(), InterpreterError>,
    complete: Result<(), RSpaceError>,
    usage: Option<u64>,
    root: Option<Blake2b256Hash>,
    observations: ByteObservationSnapshot,
}

impl Replayed {
    fn as_played(&self, played: &Played) -> bool {
        self.result.is_ok()
            && self.complete.is_ok()
            && self.usage == Some(played.recording.used)
            && self.root.as_ref() == Some(&played.root)
    }
}

async fn run_owner_store(space: &RhoSpace, term: &str) {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_signature_funded(b"owner store", storer());
    budget
        .reset_for_native_execution(priced_config(LIMIT, WEIGHTS, PRICE))
        .expect("the store run starts");
    let (reducer, _, _, _) = create_rho_env(
        space.clone(),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![rev_wallet_definition()],
        budget.clone(),
        ExternalServices::noop(),
        crate::rust::interpreter::io::handle_table::FileHandleTable::new(),
    )
    .await
    .expect("a store environment");
    let scope = budget.enter_comm_accounting_scope();
    let (result, _) = reducer
        .inj_with_observation(
            Compiler::source_to_adt(term).expect("the store term compiles"),
            Blake2b512Random::create_from_bytes(b"owner store"),
        )
        .await;
    drop(scope);
    result.expect("the store runs");
}

/// Runs `setup` in the genesis phase, as `run_setup` does, in an environment with
/// `rho:rev:wallet`, so that a stored body can name the wallet.
async fn run_wallet_setup(space: &RhoSpace, setup: &str) {
    let budget = metered_budget();
    let (reducer, _, _, _) = create_rho_env(
        space.clone(),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![rev_wallet_definition()],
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
            Blake2b512Random::create_from_bytes(b"native wallet bytes setup"),
        )
        .await;
    drop(scope);
    result.expect("the setup runs");
}

async fn play(run: &Run) -> Played {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("in-memory stores"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("a play space");
    let deposits = RevStacks::over_hot_store(space.get_store());
    for (owner, amount) in &run.deposits {
        deposits
            .deposit(owner, RevAmount::from_u64(*amount))
            .expect("a deposit");
    }
    if let Some(setup) = &run.setup {
        run_wallet_setup(&space, setup).await;
    }
    if let Some(store) = &run.owner_store {
        run_owner_store(&space, store).await;
    }
    space.create_checkpoint().await.expect("the pre-state");
    let history = space.get_history_repository();
    let parsed = deploy_term(&run.term);
    let budget = budget_for(run.limit, run.binding.as_ref());
    let (reducer, block_data, _, _) = create_rho_env(
        space.clone(),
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
    if run.journal {
        open_journal(&HotStoreCells(space.get_store())).expect("play's journal opens");
    }
    let scope = budget.enter_comm_accounting_scope();
    let (result, _) = reducer.inj_with_observation(parsed.clone(), rand()).await;
    let observations = budget.byte_observations();
    drop(scope);
    let store = space.get_store();
    let root = merged_root(&history, store.changes());
    let recording = budget
        .native_budget_recording()
        .expect("a budget recording")
        .expect("a native run");
    let operations = budget
        .native_operation_recording()
        .expect("an operation recording")
        .expect("a native run");
    let log = space.create_soft_checkpoint().await.log;
    Played {
        result,
        store,
        history,
        parsed,
        recording,
        operations,
        observations,
        log,
        root,
    }
}

fn trace_limits() -> NativeOperationTraceLimits {
    NativeOperationTraceLimits {
        events: 10_000,
        source_entries: 100_000,
        source_bytes: 100_000_000,
        telemetry_items: 10_000,
        telemetry_bytes: 10_000_000,
    }
}

/// Checks `operations` against play's recording and binds them to play's event log.
fn bind(
    played: &Played,
    run: &Run,
    operations: Arc<[NativeOperationRecord]>,
) -> Result<CheckedNativeOperationTrace, String> {
    let checked = with_priced_contract(run.limit, WEIGHTS, PRICE, |contract| {
        contract.check_operation_journal_with_owners(
            played.recording.session,
            &played.recording,
            operations,
            journal_limits(),
            run.binding.as_deref(),
        )
    })
    .map_err(|error| format!("journal: {error:?}"))?;
    checked
        .bind_trace(played.log.clone().into(), trace_limits())
        .map_err(|error| format!("trace: {error:?}"))
}

async fn replay(played: &Played, run: &Run) -> Replayed {
    let trace = bind(played, run, Arc::clone(&played.operations)).expect("a bound trace");
    let mut environment = create_native_replay_env(
        trace,
        played.history.clone(),
        Arc::new(Box::new(Matcher)),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![(run.replay_wallet)()],
        budget_for(run.limit, run.binding.as_ref()),
        ExternalServices::noop(),
    )
    .await
    .expect("a replay environment");
    environment.block_data.write().await.block_number = BLOCK_NUMBER;
    if run.journal {
        let cells = environment.cells().expect("the session's cells");
        open_journal(cells.as_ref()).expect("the replay's journal opens");
    }
    let (result, _) = tokio::time::timeout(
        Duration::from_secs(30),
        environment.evaluate_raw(played.parsed.clone(), rand()),
    )
    .await
    .expect("the replay completes");
    let complete = environment.check_complete().await;
    let usage = environment.completed_usage().await.ok();
    let root = environment
        .changes()
        .await
        .ok()
        .map(|actions| merged_root(&played.history, actions));
    let observations = {
        let budget = environment.accounting_budget();
        let _scope = budget.enter_comm_accounting_scope();
        budget.byte_observations()
    };
    Replayed {
        result,
        complete,
        usage,
        root,
        observations,
    }
}

fn native_store_rows(operations: &[NativeOperationRecord]) -> Vec<&NativeOperationRecord> {
    operations
        .iter()
        .filter(|row| row.completion == RSpaceOperationCompletion::NativeStored)
        .collect()
}

fn produce_source(row: &NativeOperationRecord) -> &NativeProduceSource {
    match &row.source {
        NativeOperationSource::Produce(source) => source,
        NativeOperationSource::Consume(_) => panic!("the row has a produce source"),
    }
}

fn is_on(row: &NativeOperationRecord, channel: &Par) -> bool {
    matches!(&row.source, NativeOperationSource::Produce(source)
        if source.channel == channel_hash(channel))
}

/// The observation of the introduction of `row`.
fn observation<'a>(
    observations: &'a ByteObservationSnapshot,
    row: &NativeOperationRecord,
) -> &'a ByteObservation {
    let identity = produce_introduction_identity_of_hash(&produce_source(row).hash);
    observations
        .rows
        .iter()
        .find(|observed| observed.event_id == identity)
        .map(|observed| &**observed)
        .expect("the row's introduction is observed")
}

/// The introduction of the wallet's reply on `out`.
fn reply_observation(played: &Played) -> &ByteObservation {
    let row = played
        .operations
        .iter()
        .find(|row| is_on(row, &out()))
        .expect("the reply is recorded");
    observation(&played.observations, row)
}

type Measured = ([u8; 32], u64, u64, u64);

fn measured(channel: [u8; 32], charge: ByteCharge) -> Measured {
    (
        channel,
        charge.introduction_bytes,
        charge.transfer_bytes,
        charge.trace_bytes,
    )
}

/// The native-store rows of a run measure exactly `expected`, one produce introduction each, as
/// `produce_introduction_charge` of the datums that `make_cell` builds.
fn assert_charged(
    observations: &ByteObservationSnapshot,
    operations: &[NativeOperationRecord],
    expected: &[WrittenDatum],
) {
    let rows = native_store_rows(operations);
    let mut observed = Vec::with_capacity(rows.len());
    for row in &rows {
        let introduction = observation(observations, row);
        assert_eq!(
            introduction.kind,
            AuthorityByteEventKind::ProduceIntroduction
        );
        assert!(row.comm.is_none() && row.refusals.is_empty());
        observed.push(measured(
            produce_source(row).channel,
            introduction.measurement.expect("a measured introduction"),
        ));
    }
    let mut wanted = Vec::with_capacity(expected.len());
    for (channel, datum) in expected {
        wanted.push(measured(
            channel_hash(channel),
            produce_introduction_charge(channel, &datum.a).expect("a cell measures"),
        ));
    }
    observed.sort_unstable();
    wanted.sort_unstable();
    assert_eq!(observed, wanted);
}

/// Every native-store row of `played` is paid by the authority of the wallet's reply (S1a N2),
/// whose regions all carry `signature`.
fn assert_paid_by(played: &Played, signature: &CostSignature) {
    let reply = reply_observation(played);
    for row in native_store_rows(&played.operations) {
        assert_eq!(
            observation(&played.observations, row).authority,
            reply.authority
        );
    }
    assert!(!reply.authority.regions.is_empty());
    assert!(
        reply
            .authority
            .regions
            .iter()
            .all(|region| region.signature.as_ref() == Some(signature)),
        "{:?}",
        reply.authority
    );
}

fn payee() -> WalletOwner { key_wallet(&PAYEE_KEY) }

/// S1a N1 and N2, T1 (NativeCellStorage `StoredBytesPaid`, `ChargedToResolvedRegion`; Rocq
/// `native_charge_is_canonical_introduction`, `kept_storage_is_paid`): with the journal open, a
/// transfer records its move in the journal and pays one native-store produce introduction for
/// each datum of its journal-closed effect on the state that the call reads: the payer's
/// remainder and the payee's deposit. The calling region pays, as it pays the reply.
#[tokio::test]
async fn a_journaled_transfer_charges_the_deposit_cell_to_the_calling_region() {
    let played = play(&Run::new(transfer_term(700))).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    assert_charged(&played.observations, &played.operations, &[
        cell(&payer(), 300),
        cell(&payee(), 700),
    ]);
    assert_paid_by(&played, &payer_signature());
    let cells = HotStoreCells(played.store.clone());
    assert_eq!(entries(&cells).expect("the journal reads").len(), 1);
    let stacks = RevStacks::new(Arc::new(cells));
    assert_eq!(
        stacks.balance(&payer()).expect("a balance"),
        RevAmount::from_u64(1000)
    );
}

/// S1a N2, T5 (NativeCellStorage `ChargedToResolvedRegion`; Rocq
/// `residue_call_charges_firing_payer`; DR-101 item 2): a contract that genesis stored forwards
/// to `rho:rev:wallet`. Its body runs under a system seal, which resolves to the firing
/// deployment, so the deployment pays the stored bytes of the move. The replay charges the same.
#[tokio::test]
async fn a_wallet_call_from_a_system_body_charges_the_firing_deployment() {
    let run = Run {
        deposits: vec![(slot_wallet(), 1000)],
        setup: Some(
            "new w(`rho:rev:wallet`) in { contract @\"forward\"(@slot, @to, @amount, ack) = { \
             w!(\"transfer\", (slot, to, amount), *ack) } }"
                .to_owned(),
        ),
        ..Run::new(format!(
            "new s(`{SLOT_URN}`) in {{ @\"forward\"!(*s, \"{}\", 700, \"out\") }}",
            address(&PAYEE_KEY)
        ))
    };
    let played = play(&run).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    assert_charged(&played.observations, &played.operations, &[
        cell(&slot_wallet(), 300),
        cell(&payee(), 700),
    ]);
    assert_paid_by(&played, &payer_signature());
    let replayed = replay(&played, &run).await;
    assert!(replayed.as_played(&played));
    assert_charged(&replayed.observations, &played.operations, &[
        cell(&slot_wallet(), 300),
        cell(&payee(), 700),
    ]);
}

/// S1a N2, T6 (NativeCellStorage `ChargedToResolvedRegion`; DR-135 R1): a body that `owner`
/// stored under its seal moves REV through `rho:rev:wallet` when the payer's deployment fires it.
/// The seal resolves to itself, so `owner` pays the stored bytes of the move. The replay charges
/// the same.
#[tokio::test]
async fn a_wallet_call_from_an_owner_body_charges_the_owner() {
    let run = Run {
        deposits: vec![(slot_wallet(), 1000)],
        owner_store: Some(
            "new w(`rho:rev:wallet`) in { {% for (@slot, @to, @amount, ack <- @\"owned-pay\") { \
             w!(\"transfer\", (slot, to, amount), *ack) } %}[ owner ] }"
                .to_owned(),
        ),
        binding: Some(owner_binding()),
        ..Run::new(format!(
            "new s(`{SLOT_URN}`) in {{ @\"owned-pay\"!(*s, \"{}\", 700, \"out\") }}",
            address(&PAYEE_KEY)
        ))
    };
    let played = play(&run).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    assert_charged(&played.observations, &played.operations, &[
        cell(&slot_wallet(), 300),
        cell(&payee(), 700),
    ]);
    assert_paid_by(&played, &owner_signature());
    let replayed = replay(&played, &run).await;
    assert!(replayed.as_played(&played));
}

/// S1a N3, T9: at a limit one below the cost of the run up to the end of the move's charges, the
/// bound refuses the move's last native-store charge. The run fails, and the move writes no
/// journal entry and no cell, because the charge comes before any write. The limit is found by
/// bisection on whether the run reaches the wallet's reply, which follows the charges.
#[tokio::test]
async fn a_charge_refused_by_the_bound_leaves_no_journal_entry() {
    let term = transfer_term(700);
    let reaches_reply = |played: &Played| played.operations.iter().any(|row| is_on(row, &out()));
    let full = play(&Run::new(term.clone())).await;
    assert!(full.result.is_ok(), "{:?}", full.result);
    assert!(reaches_reply(&full));
    let (mut low, mut high) = (1, full.recording.used);
    assert!(!reaches_reply(
        &play(&Run {
            limit: low,
            ..Run::new(term.clone())
        })
        .await
    ));
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        let played = play(&Run {
            limit: middle,
            ..Run::new(term.clone())
        })
        .await;
        match reaches_reply(&played) {
            true => high = middle,
            false => low = middle,
        }
    }
    let played = play(&Run {
        limit: high - 1,
        ..Run::new(term)
    })
    .await;
    assert!(played.result.is_err());
    assert!(!reaches_reply(&played));
    assert_eq!(native_store_rows(&played.operations).len(), 1);
    assert!(played.operations.iter().any(|row| {
        row.completion == RSpaceOperationCompletion::Rejected
            && is_on(row, &wallet_channel_of(&payee(), &TokenKind::rev()))
    }));
    let cells: Arc<dyn CellStore> = Arc::new(HotStoreCells(played.store.clone()));
    assert!(entries(cells.as_ref())
        .expect("the journal reads")
        .is_empty());
    let stacks = RevStacks::new(cells);
    assert_eq!(
        stacks.balance(&payer()).expect("a balance"),
        RevAmount::from_u64(1000)
    );
    assert_eq!(
        stacks.balance(&payee()).expect("a balance"),
        RevAmount::ZERO
    );
}

/// S1a N1-N3, T11: a peek of the wallet's reply restores the reply under its first registration
/// (reduce.rs:1905-1913) and does not run the move again, so the move's cells are charged once,
/// as without the peek.
#[tokio::test]
async fn a_peeked_reply_does_not_recharge_cell_bytes() {
    let peeked = play(&Run::new(format!(
        "new w(`rho:rev:wallet`), d(`rho:system:deployerId`), k in {{ w!(\"transfer\", (*d, \
         \"{}\", 700), *k) | for (@r <<- k) {{ @\"out\"!(r) }} }}",
        address(&PAYEE_KEY)
    )))
    .await;
    assert!(peeked.result.is_ok(), "{:?}", peeked.result);
    assert_eq!(out_values(peeked.store.get_data(&out())), [reply(
        true,
        Par::default()
    )]);
    let plain = play(&Run::new(transfer_term(700))).await;
    assert!(plain.result.is_ok(), "{:?}", plain.result);
    let expected = [cell(&payer(), 300), cell(&payee(), 700)];
    assert_charged(&peeked.observations, &peeked.operations, &expected);
    assert_charged(&plain.observations, &plain.operations, &expected);
}

/// F6 (P): a native-store row has width 0 in `bind_trace`: the journal of a transfer binds to a
/// log that has no event for its native-store rows, every event of the log is bound, and no
/// event of the log is the produce of a native-store row. `native_user_event_count` is casper's
/// (S5-C).
#[tokio::test]
async fn native_store_row_binds_no_user_event() {
    let run = Run::new(transfer_term(700));
    let played = play(&run).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    let stored = native_store_rows(&played.operations);
    assert_eq!(stored.len(), 2);
    let trace = bind(&played, &run, Arc::clone(&played.operations)).expect("the journal binds");
    assert_eq!(trace.event_count(), played.log.len());
    let mut bound = 0;
    for slot in 0..trace.operation_count() {
        let row = trace.operation(slot).expect("a bound row");
        if row.completion == RSpaceOperationCompletion::NativeStored {
            assert_eq!(trace.events(slot).map(<[Event]>::len), Some(0));
            bound += 1;
        }
    }
    assert_eq!(bound, stored.len());
    let hashes: Vec<[u8; 32]> = stored.iter().map(|row| produce_source(row).hash).collect();
    assert!(played.log.iter().all(|event| match event {
        Event::IoEvent(IOEvent::Produce(produce)) => !hashes
            .iter()
            .any(|hash| hash.as_slice() == produce.hash.0.as_slice()),
        _ => true,
    }));
}

/// F6, negative control: a native-store row recorded as `Stored` has width 1, so the journal
/// needs an event that the log does not have, and the binding fails on coverage
/// (arbitration F6: `Stored` with width 1 and no event).
#[tokio::test]
async fn stored_completion_without_event_fails_binding() {
    let run = Run::new(transfer_term(700));
    let played = play(&run).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    let mut rows = played.operations.to_vec();
    let mut changed = 0;
    for row in &mut rows {
        if row.completion == RSpaceOperationCompletion::NativeStored {
            row.completion = RSpaceOperationCompletion::Stored;
            changed += 1;
        }
    }
    assert_eq!(changed, 2);
    assert!(bind(&played, &run, Arc::clone(&played.operations)).is_ok());
    assert_eq!(
        bind(&played, &run, rows.into()).err(),
        Some(format!("trace: {:?}", NativeOperationTraceError::Coverage))
    );
}

/// F6 (P), design T3 (NativeCellStorage `ReplayMatchesPlay`; Rocq
/// `native_charge_is_a_function_of_the_call`): a deployment with three moves, two of them
/// parallel moves to one receiver, replays with the same native-store charges, the same
/// completed usage and the same root, with the journal open (a user run) and closed (the close's
/// rule, F9). Both measurements are complete.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn play_and_replay_charge_native_cell_bytes_equally() {
    let term = format!(
        "new w(`rho:rev:wallet`), d(`rho:system:deployerId`) in {{ w!(\"transfer\", (*d, \"{}\", \
         10), \"out\") | w!(\"transfer\", (*d, \"{}\", 20), \"out\") | w!(\"transfer\", (*d, \
         \"{}\", 30), \"out\") }}",
        address(&PAYEE_KEY),
        address(&PAYEE_KEY),
        address(&OTHER_KEY)
    );
    let other = key_wallet(&OTHER_KEY);
    let expected = [
        cell(&payer(), 990),
        cell(&payee(), 10),
        cell(&payer(), 980),
        cell(&payee(), 20),
        cell(&payer(), 970),
        cell(&other, 30),
    ];
    for journal in [true, false] {
        for _ in 0..4 {
            let run = Run {
                journal,
                ..Run::new(term.clone())
            };
            let played = play(&run).await;
            assert!(played.result.is_ok(), "{:?}", played.result);
            assert_charged(&played.observations, &played.operations, &expected);
            let replayed = replay(&played, &run).await;
            assert!(replayed.as_played(&played), "journal open: {journal}");
            assert_charged(&replayed.observations, &played.operations, &expected);
            for row in native_store_rows(&played.operations) {
                let (play_charge, replay_charge) = (
                    observation(&played.observations, row),
                    observation(&replayed.observations, row),
                );
                assert_eq!(play_charge.authority, replay_charge.authority);
                assert_eq!(play_charge.measurement, replay_charge.measurement);
            }
            assert!(played.observations.has_complete_measurements());
            assert!(replayed.observations.has_complete_measurements());
        }
    }
}

/// A meter that charges another datum for the last written datum of a move: its amount plus 1.
struct OtherDatumMeter(SpaceStoreMeter);

#[async_trait]
impl NativeStoreMeter for OtherDatumMeter {
    fn metered(&self) -> bool { self.0.metered() }

    fn pre_state(&self) -> Option<Arc<dyn CellView>> { self.0.pre_state() }

    async fn store_charge(
        &self,
        written: &[WrittenDatum],
    ) -> Result<StoreCharge, InterpreterError> {
        let mut other = written.to_vec();
        if let Some((channel, datum)) = other.last_mut() {
            let amount = cell_amount(datum).expect("a written datum of a transfer is a cell");
            *datum = make_cell(
                channel,
                amount
                    .checked_add(RevAmount::ONE)
                    .expect("a test amount has a successor"),
            )
            .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        }
        self.0.store_charge(&other).await
    }
}

/// `rho:rev:wallet` whose meter charges another datum than the one that play charged.
fn other_datum_wallet() -> Definition {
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
                    let (seal, random_state) = args
                        .0
                        .first()
                        .map(|call| (call.cost_authority.clone(), call.random_state.clone()))
                        .unwrap_or_default();
                    let call = ContractCall {
                        dispatcher: ctx.dispatcher.clone(),
                    };
                    let (produce, _, _, values) = call.unapply(args).ok_or_else(invalid)?;
                    let [command, argument, ack] = values.as_slice() else {
                        return Err(invalid());
                    };
                    let command = RhoString::unapply(command).ok_or_else(invalid)?;
                    let reducer = ctx.dispatcher.reducer()?;
                    let meter = OtherDatumMeter(SpaceStoreMeter::for_call(
                        Arc::clone(&reducer),
                        seal,
                        random_state,
                    ));
                    let response = handle_metered(
                        reducer.space.cells(),
                        &meter,
                        &command,
                        argument,
                        &[payer()],
                        None,
                        BLOCK_NUMBER,
                        None,
                    )
                    .await?
                    .ok_or_else(invalid)?;
                    produce(&[response], ack).await
                })
            })
        }),
        remainder: None,
    }
}

/// F6, negative control (recfmt-design.md section 4, check 6): a replay whose native charges a
/// datum other than the one that play charged finds no row with that source, so the replay fails.
#[tokio::test]
async fn replay_rejects_a_native_store_row_with_another_datum() {
    let run = Run {
        replay_wallet: other_datum_wallet,
        ..Run::new(transfer_term(700))
    };
    let played = play(&run).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    let replayed = replay(&played, &run).await;
    assert!(
        replayed.result.is_err() || replayed.complete.is_err(),
        "{:?} {:?}",
        replayed.result,
        replayed.complete
    );
    assert!(!replayed.as_played(&played));
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 8; F8;
// lanes/S5R/requests-for-S6.md, "Tests that S6 owns"): the stored bytes of stack payments, on this
// harness.
mod stack_payments;
