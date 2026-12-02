//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the tests
//! of the close order (recording format revision 2 Part 4, close order; rev1 :1015-1025), each
//! bound to an invariant or a control of model `NativeCloseOrder`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::{cost_signature, CostSignature, GPrivate, ListParWithRandom, Par};
use models::rust::utils::new_etuple_par;
use prost::Message;
use rspace_plus_plus::rspace::internal::Datum;

use super::bond::{self, bond_owner};
use super::cell::amount_par;
use super::close_hold::CloseHolds;
use super::close_order::{
    in_close_call, step_id, turn_free, CloseCall, CloseChannelOrder, CloseHandle, CloseOrder,
    CloseOrderError, CloseTurns, StepId,
};
use super::close_steps::{mint_in_close, pay_stacks_in_close};
use super::compute::compute_wallet_owner;
use super::delegation::delegation_owner;
use super::hooks::{install_genesis_hooks, rev_hook, rev_hook_channel, HookAuthority};
use super::journal::{open_journal, JournalEntry};
use super::kind::{stack_kind, TokenKind};
use super::ops::{CellStore, RevStacks};
use super::owner::WalletOwner;
use super::process::process_owner;
use super::store_meter::{
    refused_reply, succeeded, CellOverlay, CellView, LiveCells, NativeStoreMeter, StoreCharge,
    WrittenDatum,
};
use super::{funders, native, wallet_channel, wallet_channel_id_of, RevAmount, RevStackError};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::execution_space::EvaluationProgress;
use crate::rust::interpreter::reduce::{spawn_counted, with_counted_evaluation};
use crate::rust::interpreter::rho_type::{
    RhoBoolean, RhoByteArray, RhoDeployerId, RhoMap, RhoName, RhoNumber, RhoString, RhoTuple2,
};

const BLOCK: i64 = 5;

type CellState = BTreeMap<Vec<u8>, Vec<Datum<ListParWithRandom>>>;
type Reply = Result<Option<Par>, InterpreterError>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct MemCells(Mutex<HashMap<Par, Vec<Datum<ListParWithRandom>>>>);

impl MemCells {
    fn fork(&self) -> Arc<MemCells> { Arc::new(MemCells(Mutex::new(lock(&self.0).clone()))) }

    fn state(&self) -> CellState {
        lock(&self.0)
            .iter()
            .filter(|(_, data)| !data.is_empty())
            .map(|(channel, data)| (channel.encode_to_vec(), data.clone()))
            .collect()
    }
}

impl CellStore for MemCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        lock(&self.0).get(channel).cloned().unwrap_or_default()
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        lock(&self.0)
            .entry(channel.clone())
            .or_default()
            .insert(0, datum);
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        let mut map = lock(&self.0);
        let data = map.entry(channel.clone()).or_default();
        match usize::try_from(index) {
            Ok(position) if position < data.len() => {
                data.remove(position);
                Ok(())
            }
            _ => Err(RevStackError::Store(format!("index {index} out of bounds"))),
        }
    }
}

struct TestHolds {
    handle: CloseHandle,
}

impl TestHolds {
    fn play(order: &Arc<CloseOrder>) -> Self {
        TestHolds {
            handle: CloseHandle::Play(Arc::clone(order)),
        }
    }

    fn replay(turns: &Arc<CloseTurns>) -> Self {
        TestHolds {
            handle: CloseHandle::Replay(Arc::clone(turns)),
        }
    }
}

impl CloseHolds for TestHolds {
    fn hold(&self, _owner: &WalletOwner) -> Result<RevAmount, RevStackError> { Ok(RevAmount::ZERO) }

    fn close_order(&self) -> Option<CloseHandle> { Some(self.handle.clone()) }
}

#[derive(Default)]
struct TestMeter {
    pre_state: Option<Arc<dyn CellView>>,
    refuses: bool,
    budget: Option<Budget>,
    charges: Mutex<Vec<Vec<WrittenDatum>>>,
    paid: Mutex<Vec<Vec<WrittenDatum>>>,
}

/// A close budget that checks each charge alone against a constant room, at a price for each
/// stored byte, and draws nothing (case-2 record C2-2, option α).
#[derive(Clone, Copy)]
struct Budget {
    room: usize,
    price: usize,
}

impl TestMeter {
    fn unmetered() -> Arc<Self> { Arc::new(TestMeter::default()) }

    fn on_pre_state(pre_state: Arc<MemCells>) -> Arc<Self> {
        let cells: Arc<dyn CellStore> = pre_state;
        Arc::new(TestMeter {
            pre_state: Some(Arc::new(LiveCells(cells))),
            ..TestMeter::default()
        })
    }

    fn refusing(pre_state: Arc<MemCells>) -> Arc<Self> {
        let cells: Arc<dyn CellStore> = pre_state;
        Arc::new(TestMeter {
            pre_state: Some(Arc::new(LiveCells(cells))),
            refuses: true,
            ..TestMeter::default()
        })
    }

    fn budgeted(pre_state: Arc<MemCells>, room: usize, price: usize) -> Arc<Self> {
        let cells: Arc<dyn CellStore> = pre_state;
        Arc::new(TestMeter {
            pre_state: Some(Arc::new(LiveCells(cells))),
            budget: Some(Budget { room, price }),
            ..TestMeter::default()
        })
    }

    fn charges(&self) -> Vec<String> {
        let mut charges: Vec<String> = lock(&self.charges)
            .iter()
            .map(|written| format!("{written:?}"))
            .collect();
        charges.sort();
        charges
    }

    /// The stored bytes of the paid charges on each channel, keyed as `MemCells::state` keys them.
    fn paid_bytes(&self) -> BTreeMap<Vec<u8>, usize> {
        let mut bytes = BTreeMap::new();
        for (channel, datum) in lock(&self.paid).iter().flatten() {
            *bytes.entry(channel.encode_to_vec()).or_insert(0) += datum.a.encoded_len();
        }
        bytes
    }
}

#[async_trait]
impl NativeStoreMeter for TestMeter {
    fn metered(&self) -> bool { self.pre_state.is_some() }

    fn pre_state(&self) -> Option<Arc<dyn CellView>> { self.pre_state.clone() }

    async fn store_charge(
        &self,
        written: &[WrittenDatum],
    ) -> Result<StoreCharge, InterpreterError> {
        lock(&self.charges).push(written.to_vec());
        let verdict = match (self.refuses, self.budget) {
            (true, _) => StoreCharge::Refused,
            (false, Some(budget)) if budget.price * stored_bytes(written) > budget.room => {
                StoreCharge::Refused
            }
            (false, _) => StoreCharge::Paid,
        };
        match verdict {
            StoreCharge::Paid => lock(&self.paid).push(written.to_vec()),
            StoreCharge::Refused => {}
        }
        Ok(verdict)
    }
}

#[derive(Clone)]
enum Target {
    Wallet,
    Bond,
    Admin,
    Mint {
        kind: TokenKind,
        payee: WalletOwner,
        amount: RevAmount,
    },
    Stack {
        kind: TokenKind,
        writer: WalletOwner,
        payees: Vec<(WalletOwner, RevAmount)>,
    },
}

#[derive(Clone)]
struct Call {
    target: Target,
    command: &'static str,
    arg: Par,
    signers: Vec<WalletOwner>,
    seal: Option<WalletOwner>,
    block: i64,
    state: Vec<u8>,
}

impl Call {
    fn new(target: Target, command: &'static str, arg: Par, state: &[u8]) -> Self {
        Call {
            target,
            command,
            arg,
            signers: Vec::new(),
            seal: None,
            block: BLOCK,
            state: state.to_vec(),
        }
    }

    fn wallet(command: &'static str, arg: Par, state: &[u8]) -> Self {
        Call::new(Target::Wallet, command, arg, state)
    }

    fn bond(command: &'static str, arg: Par, state: &[u8]) -> Self {
        Call::new(Target::Bond, command, arg, state)
    }

    fn admin(command: &'static str, arg: Par, state: &[u8]) -> Self {
        Call::new(Target::Admin, command, arg, state)
    }

    fn mint(kind: &TokenKind, payee: WalletOwner, amount: u64, state: &[u8]) -> Self {
        let target = Target::Mint {
            kind: kind.clone(),
            payee,
            amount: rev(amount),
        };
        Call::new(target, "mint", Par::default(), state)
    }

    fn stack(
        kind: &TokenKind,
        writer: WalletOwner,
        payees: Vec<(WalletOwner, RevAmount)>,
        state: &[u8],
    ) -> Self {
        let target = Target::Stack {
            kind: kind.clone(),
            writer,
            payees,
        };
        Call::new(target, "stack payment", Par::default(), state)
    }

    fn signed(mut self, signers: &[WalletOwner]) -> Self {
        self.signers = signers.to_vec();
        self
    }

    fn sealed(mut self, seal: WalletOwner) -> Self {
        self.seal = Some(seal);
        self
    }

    fn at(mut self, block: i64) -> Self {
        self.block = block;
        self
    }

    fn label(&self) -> String {
        format!(
            "{} ({})",
            self.command,
            String::from_utf8_lossy(&self.state)
        )
    }
}

fn direct(call: &Call, cells: Arc<dyn CellStore>, holds: &TestHolds) -> Option<Par> {
    let holds: &dyn CloseHolds = holds;
    match &call.target {
        Target::Wallet => native::handle(
            Some(cells),
            call.command,
            &call.arg,
            &call.signers,
            call.seal.as_ref(),
            call.block,
            Some(holds),
        ),
        Target::Bond => bond::handle(
            Some(cells),
            call.command,
            &call.arg,
            &call.signers,
            &call.state,
            Some(holds),
        ),
        Target::Admin => bond::admin_handle(Some(cells), call.command, &call.arg),
        Target::Mint { .. } | Target::Stack { .. } => {
            panic!("{}: the reducer runs this call", call.label())
        }
    }
}

async fn driven(
    call: &Call,
    cells: Arc<dyn CellStore>,
    meter: &dyn NativeStoreMeter,
    holds: &TestHolds,
) -> Reply {
    let holds: &dyn CloseHolds = holds;
    let context = CloseCall::for_close(Some(holds), || call.state.clone());
    let refused = |reason: String| {
        InterpreterError::ReduceError(format!("a token stack cannot be paid: {reason}"))
    };
    in_close_call(context, async move {
        match &call.target {
            Target::Wallet => {
                native::handle_metered(
                    Some(cells),
                    meter,
                    call.command,
                    &call.arg,
                    &call.signers,
                    call.seal.as_ref(),
                    call.block,
                    Some(holds),
                )
                .await
            }
            Target::Bond => {
                bond::handle_metered(
                    Some(cells),
                    meter,
                    call.command,
                    &call.arg,
                    &call.signers,
                    &call.state,
                    Some(holds),
                )
                .await
            }
            Target::Admin => bond::admin_handle_async(Some(cells), call.command, &call.arg).await,
            Target::Mint {
                kind,
                payee,
                amount,
            } => {
                let wallets = RevStacks::new(cells).of_kind(kind);
                let minted = JournalEntry::mint(kind.clone(), payee.clone(), *amount)
                    .map_err(|error| refused(error.to_string()))?;
                mint_in_close(&wallets, vec![minted], false, &refused)
                    .await
                    .map(|()| Some(Par::default()))
            }
            Target::Stack {
                kind,
                writer,
                payees,
            } => {
                let wallets = RevStacks::new(cells).of_kind(kind);
                let total = payees
                    .iter()
                    .try_fold(RevAmount::ZERO, |sum, (_, units)| sum.checked_add(*units))
                    .expect("the total of a test stack fits");
                pay_stacks_in_close(
                    &wallets,
                    writer,
                    RevAmount::ZERO,
                    total,
                    payees.clone(),
                    &refused,
                )
                .await
                .map(|()| Some(Par::default()))
            }
        }
    })
    .await
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
/// metered REV native called with `holds` and no close call, as Path A calls it (C2-4).
async fn undriven(
    call: &Call,
    cells: Arc<dyn CellStore>,
    meter: &dyn NativeStoreMeter,
    holds: Option<&dyn CloseHolds>,
) -> Reply {
    match &call.target {
        Target::Wallet => {
            native::handle_metered(
                Some(cells),
                meter,
                call.command,
                &call.arg,
                &call.signers,
                call.seal.as_ref(),
                call.block,
                holds,
            )
            .await
        }
        Target::Bond => {
            bond::handle_metered(
                Some(cells),
                meter,
                call.command,
                &call.arg,
                &call.signers,
                &call.state,
                holds,
            )
            .await
        }
        _ => panic!("{}: not a metered REV native", call.label()),
    }
}

struct Run {
    replies: Vec<Reply>,
    entries: Vec<CloseChannelOrder>,
    state: CellState,
    outcome: Result<(), CloseOrderError>,
}

fn not_run(calls: usize) -> Vec<Reply> {
    vec![
        Err(InterpreterError::BugFoundError(
            "the call did not run".to_string()
        ));
        calls
    ]
}

async fn play(world: &MemCells, calls: &[Call], order: &[usize], meter: Arc<TestMeter>) -> Run {
    let cells = world.fork();
    let close = Arc::new(CloseOrder::new());
    let holds = TestHolds::play(&close);
    let mut replies = not_run(calls.len());
    for &index in order {
        replies[index] = driven(&calls[index], cells.clone(), meter.as_ref(), &holds).await;
    }
    Run {
        replies,
        entries: close.entries(),
        state: cells.state(),
        outcome: close.outcome(),
    }
}

async fn play_concurrently(world: &MemCells, calls: &[Call], meter: Arc<TestMeter>) -> Run {
    let cells = world.fork();
    let close = Arc::new(CloseOrder::new());
    let holds = Arc::new(TestHolds::play(&close));
    let mut tasks = Vec::with_capacity(calls.len());
    for call in calls.iter().cloned() {
        let (cells, holds, meter) = (Arc::clone(&cells), Arc::clone(&holds), Arc::clone(&meter));
        tasks.push(tokio::spawn(async move {
            driven(&call, cells, meter.as_ref(), holds.as_ref()).await
        }));
    }
    let mut replies = Vec::with_capacity(calls.len());
    for task in tasks {
        replies.push(task.await.expect("a play task ends"));
    }
    Run {
        replies,
        entries: close.entries(),
        state: cells.state(),
        outcome: close.outcome(),
    }
}

async fn replay(
    world: &MemCells,
    calls: &[Call],
    entries: &[CloseChannelOrder],
    late: &[usize],
    meter: Arc<TestMeter>,
) -> Run {
    let cells = world.fork();
    let turns =
        Arc::new(CloseTurns::from_entries(entries).expect("a recorded close order decodes"));
    let holds = Arc::new(TestHolds::replay(&turns));
    let replies = Arc::new(Mutex::new(not_run(calls.len())));
    let progress: Arc<dyn EvaluationProgress> = turns.clone();
    let root = {
        let (cells, holds, replies) =
            (Arc::clone(&cells), Arc::clone(&holds), Arc::clone(&replies));
        let (calls, late) = (calls.to_vec(), late.to_vec());
        async move {
            for (index, call) in calls.into_iter().enumerate() {
                let (cells, holds, meter, replies) = (
                    Arc::clone(&cells),
                    Arc::clone(&holds),
                    Arc::clone(&meter),
                    Arc::clone(&replies),
                );
                let delayed = late.contains(&index);
                let _abort = spawn_counted(async move {
                    if delayed {
                        tokio::time::sleep(Duration::from_millis(40)).await;
                    }
                    let reply = driven(&call, cells, meter.as_ref(), holds.as_ref()).await;
                    lock(&replies)[index] = reply;
                    Ok(())
                });
            }
        }
    };
    let (_, errors) = tokio::time::timeout(
        Duration::from_secs(60),
        with_counted_evaluation(progress, root),
    )
    .await
    .expect("the close replay ends")
    .expect("the close replay begins");
    assert!(errors.is_empty(), "the replay's tasks end: {errors:?}");
    let replies = lock(&replies).clone();
    Run {
        replies,
        entries: entries.to_vec(),
        state: cells.state(),
        outcome: turns.outcome(),
    }
}

fn assert_replayed(played: &Run, replayed: &Run, label: &str) {
    assert_eq!(played.outcome, Ok(()), "{label}: play keeps the invariants");
    assert_eq!(
        replayed.outcome,
        Ok(()),
        "{label}: replay consumes every recorded list"
    );
    assert_eq!(
        replayed.replies, played.replies,
        "{label}: replay gives the replies of play"
    );
    assert_eq!(
        replayed.state, played.state,
        "{label}: replay writes the cells of play"
    );
}

async fn both_ways(world: &MemCells, calls: &[Call], label: &str) -> Vec<Run> {
    let mut plays = Vec::with_capacity(2);
    for order in [[0usize, 1], [1, 0]] {
        let played = play(world, calls, &order, TestMeter::unmetered()).await;
        let replayed = replay(
            world,
            calls,
            &played.entries,
            &order[..1],
            TestMeter::unmetered(),
        )
        .await;
        assert_replayed(
            &played,
            &replayed,
            &format!("{label}, play order {order:?}"),
        );
        plays.push(played);
    }
    plays
}

fn flag(reply: &Reply) -> Option<bool> {
    let value = reply.as_ref().ok()?.as_ref()?;
    let (flag, _) = RhoTuple2::unapply(value)?;
    RhoBoolean::unapply(&flag)
}

fn flags(run: &Run) -> Vec<Option<bool>> { run.replies.iter().map(flag).collect() }

fn refusal(message: &str) -> Par {
    RhoTuple2::create_par((
        RhoBoolean::create_par(false),
        RhoString::create_par(message.to_string()),
    ))
}

fn rev(amount: u64) -> RevAmount { RevAmount::from_u64(amount) }

fn name(id: &[u8]) -> Par { RhoName::create_par(GPrivate { id: id.to_vec() }) }

fn slot(id: &[u8]) -> WalletOwner { WalletOwner::from_unforgeable(&GPrivate { id: id.to_vec() }) }

fn number(value: i64) -> Par { RhoNumber::create_par(value) }

fn key() -> (Vec<u8>, WalletOwner) {
    let (_secret, public) = Secp256k1.new_key_pair();
    let bytes = public.bytes.to_vec();
    let owner = WalletOwner::from_deployer_id(&bytes).expect("a public key is a deployer id");
    (bytes, owner)
}

fn deposit(cells: &Arc<MemCells>, owner: &WalletOwner, amount: u64) {
    RevStacks::new(cells.clone())
        .deposit(owner, rev(amount))
        .expect("a deposit outside the close");
}

fn channel(owner: &WalletOwner) -> Vec<u8> { wallet_channel_id_of(owner, &TokenKind::rev()) }

fn kind_of(id: &[u8]) -> TokenKind {
    let signature = CostSignature {
        value: Some(cost_signature::Value::Name(name(id))),
    };
    stack_kind(&signature)
        .expect("an unforgeable name is a kind")
        .kind
}

fn transfer(from: &[u8], to: &[u8], amount: i64, state: &[u8]) -> Call {
    let arg = new_etuple_par(vec![name(from), name(to), number(amount)]);
    Call::wallet("transfer", arg, state)
}

fn ordered(mut lists: Vec<(Vec<u8>, Vec<StepId>)>) -> Vec<CloseChannelOrder> {
    lists.sort_by(|left, right| left.0.cmp(&right.0));
    lists
        .into_iter()
        .map(|(channel, steps)| CloseChannelOrder {
            channel,
            steps: steps.iter().map(|id| id.to_vec()).collect(),
        })
        .collect()
}

fn exposures(pairs: &[(&[u8], i64)]) -> Par {
    RhoMap::create_par(
        pairs
            .iter()
            .map(|(delegator_pk, amount)| {
                (
                    RhoByteArray::create_par(delegator_pk.to_vec()),
                    number(*amount),
                )
            })
            .collect(),
    )
}

fn install_quorum(world: &Arc<MemCells>, quorum: &WalletOwner) {
    let authority =
        HookAuthority::new(vec![quorum.clone()], 1).expect("a one-member hook authority");
    install_genesis_hooks(world.as_ref(), &authority).expect("the genesis hooks install");
}

fn entry(channel: u8, steps: &[[u8; 32]]) -> CloseChannelOrder {
    CloseChannelOrder {
        channel: vec![channel; 32],
        steps: steps.iter().map(|id| id.to_vec()).collect(),
    }
}

/// The stored bytes of written datums, the measure of the close's per-channel claim (A4): the
/// encoded length of each datum's pars and random state.
fn stored_bytes(written: &[WrittenDatum]) -> usize {
    written.iter().map(|(_, datum)| datum.a.encoded_len()).sum()
}

fn channel_bytes(state: &CellState) -> BTreeMap<Vec<u8>, usize> {
    state
        .iter()
        .map(|(channel, data)| {
            let bytes: usize = data.iter().map(|datum| datum.a.encoded_len()).sum();
            (channel.clone(), bytes)
        })
        .collect()
}

/// ChannelBytesPaid (model 6.5; A4): after the close, the bytes on each channel are at most the
/// bytes on it at the close's pre-state plus the bytes paid on it.
fn assert_channel_bytes_paid(pre: &CellState, run: &Run, meter: &TestMeter, label: &str) {
    let (before, paid) = (channel_bytes(pre), meter.paid_bytes());
    for (channel, after) in channel_bytes(&run.state) {
        let bound =
            before.get(&channel).copied().unwrap_or(0) + paid.get(&channel).copied().unwrap_or(0);
        assert!(
            after <= bound,
            "{label}: channel {} holds {after} bytes, above its pre-state and paid bytes {bound}",
            hex::encode(&channel)
        );
    }
}

fn deposit_amount(cells: &Arc<MemCells>, owner: &WalletOwner, amount: RevAmount) {
    RevStacks::new(cells.clone())
        .deposit(owner, amount)
        .expect("a deposit outside the close");
}

fn transfer_amount(from: &[u8], to: &[u8], amount: RevAmount, state: &[u8]) -> Call {
    let arg = new_etuple_par(vec![name(from), name(to), amount_par(amount)]);
    Call::wallet("transfer", arg, state)
}

/// The encoded length of a stored amount, which steps up where its signed big-endian bytes grow.
fn amount_bytes(amount: u128) -> usize { amount_par(RevAmount::from_u128(amount)).encoded_len() }

/// The calls that Rule A meters in the close (C2-1, C2-5).
fn metered_command(call: &Call) -> bool {
    match &call.target {
        Target::Wallet => matches!(
            call.command,
            "transfer"
                | "fundGrant"
                | "drawGrant"
                | "returnGrant"
                | "spendCompute"
                | "fund"
                | "refuse"
                | "replaceHook"
        ),
        Target::Bond => matches!(call.command, "bond" | "delegate"),
        _ => false,
    }
}

/// Trace depositThenSpend of model 6.5: a {2}, b {1}; transfer a→b 2; transfer b→c 3.
fn deposit_then_spend() -> (Arc<MemCells>, [Call; 2]) {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"a"), 2);
    deposit(&world, &slot(b"b"), 1);
    let calls = [
        transfer(b"a", b"b", 2, b"depositThenSpend t1"),
        transfer(b"b", b"c", 3, b"depositThenSpend t2"),
    ];
    (world, calls)
}

/// Trace fundThenRefuse of model 6.5: a {2}, p {0} with an empty ledger; fund a→p 1; refuse the
/// share of a in p.
fn fund_then_refuse() -> (Arc<MemCells>, [Call; 2]) {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    let (funder_pk, funder) = key();
    deposit(&world, &funder, 2);
    let process = RhoString::create_par("a process with an empty ledger".to_string());
    let funder_id = RhoDeployerId::create_par(funder_pk);
    let calls = [
        Call::wallet(
            "fund",
            new_etuple_par(vec![funder_id.clone(), process.clone(), number(1)]),
            b"fundThenRefuse t1",
        )
        .signed(std::slice::from_ref(&funder)),
        Call::wallet(
            "refuse",
            new_etuple_par(vec![process, funder_id]),
            b"fundThenRefuse t2",
        )
        .signed(std::slice::from_ref(&quorum)),
    ];
    (world, calls)
}

/// Rule A (case-2 record C2-1) on a trace of two metered calls whose second call fits only after
/// the first: in either play order, the second call ends with the reply of `handle` on the close's
/// pre-state, takes no step, writes nothing and pays nothing, and replay gives the outcomes and
/// the charges of play. Returns the charges of the first call alone.
async fn assert_refused_on_pre_state(
    world: &Arc<MemCells>,
    calls: &[Call; 2],
    label: &str,
) -> Vec<String> {
    let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
    let pre_reply = direct(&calls[1], world.fork(), &setup_holds);
    assert_eq!(
        flag(&Ok(pre_reply.clone())),
        Some(false),
        "{label}: the second call refuses on the close's pre-state"
    );
    let alone_meter = TestMeter::on_pre_state(world.fork());
    let alone = play(world, &calls[..1], &[0], Arc::clone(&alone_meter)).await;
    assert_eq!(flags(&alone), [Some(true)], "{label}: the first call");
    let ids: Vec<Vec<u8>> = (0..8u64)
        .map(|index| step_id(&calls[1].state, index).to_vec())
        .collect();
    for order in [[0usize, 1], [1, 0]] {
        let label = format!("{label}, play order {order:?}");
        let play_meter = TestMeter::on_pre_state(world.fork());
        let played = play(world, calls, &order, Arc::clone(&play_meter)).await;
        assert_eq!(
            played.replies[1],
            Ok(pre_reply.clone()),
            "{label}: the reply of the dry run on the close's pre-state"
        );
        assert_eq!(
            played.replies[0], alone.replies[0],
            "{label}: the first call"
        );
        assert_eq!(
            played.state, alone.state,
            "{label}: the refused call writes nothing"
        );
        assert!(
            played
                .entries
                .iter()
                .flat_map(|list| &list.steps)
                .all(|id| !ids.contains(id)),
            "{label}: the refused call takes no step"
        );
        assert_eq!(
            play_meter.charges(),
            alone_meter.charges(),
            "{label}: only the first call pays"
        );
        let replay_meter = TestMeter::on_pre_state(world.fork());
        let replayed = replay(
            world,
            calls,
            &played.entries,
            &order[..1],
            Arc::clone(&replay_meter),
        )
        .await;
        assert_replayed(&played, &replayed, &label);
        assert_eq!(
            replay_meter.charges(),
            play_meter.charges(),
            "{label}: replay charges what play charged"
        );
    }
    alone_meter.charges()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
/// equivalence test of R3-1, the premise of CloseOutcomesMatch that each task of model 6.4 runs
/// the operations of its native. For each REV native, the step driver of the close gives the
/// reply and the cells of `handle` with the journal closed, and takes one turn for each wallet,
/// funders and hook step. Row 11 of the case-2 arbitration: with the meter on, the driver gives
/// the same replies, refusals included; a metered move that its dry run on the close's pre-state
/// refuses takes no step (C2-1, Rule A), and a metered move that succeeds pays once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_drivers_match_handle_with_the_journal_closed() {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    let (key_pk, key_owner) = key();
    let (validator_pk, validator) = key();
    let (delegator_pk, delegator) = key();
    deposit(&world, &slot(b"payer"), 100);
    deposit(&world, &key_owner, 100);
    deposit(&world, &delegator, 20);
    deposit(&world, &compute_wallet_owner(), 50);
    deposit(&world, &bond_owner(&validator_pk), 40);
    deposit(&world, &delegation_owner(&delegator_pk, &validator_pk), 30);
    let kind_name = name(b"a token kind");
    RevStacks::new(world.clone())
        .of_kind(&kind_of(b"a token kind"))
        .deposit(&slot(b"payer"), rev(9))
        .expect("a deposit of a kind");
    let process = RhoString::create_par("a funded process".to_string());
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let hook = RhoString::create_par("an installed rev hook".to_string());
    let key_id = RhoDeployerId::create_par(key_pk.clone());
    let validator_bytes = RhoByteArray::create_par(validator_pk.clone());
    let delegator_bytes = RhoByteArray::create_par(delegator_pk.clone());
    let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
    for setup in [
        Call::wallet(
            "fund",
            new_etuple_par(vec![key_id.clone(), process.clone(), number(10)]),
            b"setup fund",
        )
        .signed(std::slice::from_ref(&key_owner)),
        Call::wallet(
            "fundGrant",
            new_etuple_par(vec![key_id.clone(), grant.clone(), number(10)]),
            b"setup fund grant",
        )
        .signed(std::slice::from_ref(&key_owner)),
    ] {
        let reply = direct(&setup, world.clone(), &setup_holds);
        assert_eq!(flag(&Ok(reply)), Some(true), "{}", setup.label());
    }
    let payee_and_five = new_etuple_par(vec![name(b"payee"), number(5)]);
    let cases: Vec<(Call, usize)> = vec![
        (Call::wallet("find", name(b"payer"), b"find"), 0),
        (Call::wallet("balance", name(b"payer"), b"balance"), 1),
        (
            Call::wallet(
                "kindBalance",
                new_etuple_par(vec![kind_name, name(b"payer")]),
                b"kind balance",
            ),
            1,
        ),
        (transfer(b"payer", b"payee", 30, b"transfer"), 2),
        (transfer(b"payer", b"payee", 500, b"overdrawn transfer"), 1),
        (
            Call::wallet(
                "fundGrant",
                new_etuple_par(vec![key_id.clone(), grant.clone(), number(7)]),
                b"fund grant",
            )
            .signed(std::slice::from_ref(&key_owner)),
            3,
        ),
        (
            Call::wallet(
                "drawGrant",
                new_etuple_par(vec![grant.clone(), name(b"payee"), number(4)]),
                b"draw grant",
            ),
            3,
        ),
        (
            Call::wallet(
                "returnGrant",
                new_etuple_par(vec![grant.clone(), key_id.clone()]),
                b"return grant",
            )
            .at(11),
            4,
        ),
        (
            Call::wallet("spendCompute", payee_and_five.clone(), b"quorum spend")
                .sealed(quorum.clone()),
            2,
        ),
        (
            Call::wallet("spendCompute", payee_and_five, b"hook spend")
                .sealed(process_owner(&hook)),
            1,
        ),
        (
            Call::wallet("replaceHook", hook.clone(), b"replace hook").sealed(quorum.clone()),
            1,
        ),
        (
            Call::wallet("replaceHook", hook.clone(), b"outsider replace")
                .sealed(slot(b"outsider")),
            0,
        ),
        (
            Call::wallet("grantBalance", grant.clone(), b"grant balance"),
            1,
        ),
        (
            Call::wallet(
                "fund",
                new_etuple_par(vec![key_id.clone(), process.clone(), number(6)]),
                b"fund",
            )
            .signed(std::slice::from_ref(&key_owner)),
            3,
        ),
        (
            Call::wallet(
                "share",
                new_etuple_par(vec![process.clone(), key_id.clone()]),
                b"share",
            ),
            1,
        ),
        (
            Call::wallet(
                "refuse",
                new_etuple_par(vec![process.clone(), key_id.clone()]),
                b"refuse",
            )
            .signed(std::slice::from_ref(&quorum)),
            4,
        ),
        (
            Call::bond(
                "bond",
                new_etuple_par(vec![key_id.clone(), number(8)]),
                b"bond",
            )
            .signed(std::slice::from_ref(&key_owner)),
            2,
        ),
        (
            Call::bond("balance", validator_bytes.clone(), b"bond balance"),
            1,
        ),
        (
            Call::bond(
                "handle",
                RhoDeployerId::create_par(validator_pk.clone()),
                b"validator handle",
            )
            .signed(std::slice::from_ref(&validator)),
            0,
        ),
        (
            Call::bond(
                "delegate",
                new_etuple_par(vec![
                    RhoDeployerId::create_par(delegator_pk.clone()),
                    validator_bytes.clone(),
                    number(3),
                ]),
                b"delegate",
            )
            .signed(std::slice::from_ref(&delegator)),
            0,
        ),
        (
            Call::bond(
                "delegationBalance",
                new_etuple_par(vec![delegator_bytes.clone(), validator_bytes.clone()]),
                b"delegation balance",
            ),
            1,
        ),
        (
            Call::admin(
                "release",
                new_etuple_par(vec![validator_bytes.clone(), number(15)]),
                b"release",
            ),
            2,
        ),
        (
            Call::admin(
                "release",
                new_etuple_par(vec![validator_bytes.clone(), number(400)]),
                b"overdrawn release",
            ),
            1,
        ),
        (Call::admin("slash", validator_bytes.clone(), b"slash"), 3),
        (
            Call::admin("handleOf", validator_bytes.clone(), b"handle of"),
            0,
        ),
        (
            Call::admin(
                "releaseDelegation",
                new_etuple_par(vec![
                    delegator_bytes.clone(),
                    validator_bytes.clone(),
                    number(12),
                ]),
                b"release delegation",
            ),
            2,
        ),
        (
            Call::admin(
                "slashExposure",
                new_etuple_par(vec![
                    validator_bytes.clone(),
                    number(10),
                    exposures(&[(delegator_pk.as_slice(), 5)]),
                    exposures(&[]),
                ]),
                b"slash exposure",
            ),
            6,
        ),
    ];
    let meter = TestMeter::unmetered();
    for (call, steps) in &cases {
        let label = call.label();
        let direct_cells = world.fork();
        let expected = direct(call, direct_cells.clone(), &setup_holds);
        let order = Arc::new(CloseOrder::new());
        let driven_cells = world.fork();
        let actual = driven(
            call,
            driven_cells.clone(),
            meter.as_ref(),
            &TestHolds::play(&order),
        )
        .await
        .unwrap_or_else(|error| panic!("{label}: the driven call fails: {error}"));
        assert_eq!(actual, expected, "{label}: the reply of `handle`");
        assert_eq!(
            driven_cells.state(),
            direct_cells.state(),
            "{label}: the cells of `handle`"
        );
        assert_eq!(order.outcome(), Ok(()), "{label}: no invariant breaks");
        let taken: usize = order.entries().iter().map(|entry| entry.steps.len()).sum();
        assert_eq!(taken, *steps, "{label}: the steps of the driver");
        let metered = TestMeter::on_pre_state(world.fork());
        let metered_order = Arc::new(CloseOrder::new());
        let metered_cells = world.fork();
        let metered_reply = driven(
            call,
            metered_cells.clone(),
            metered.as_ref(),
            &TestHolds::play(&metered_order),
        )
        .await
        .unwrap_or_else(|error| panic!("{label}: the metered driven call fails: {error}"));
        assert_eq!(
            metered_reply, expected,
            "{label}: with the meter on, the reply of `handle`, refusals included"
        );
        assert_eq!(
            metered_cells.state(),
            direct_cells.state(),
            "{label}: with the meter on, the cells of `handle`"
        );
        assert_eq!(metered_order.outcome(), Ok(()), "{label}: metered");
        let accepted = expected.as_ref().is_some_and(succeeded);
        let metered_steps = match (metered_command(call), accepted) {
            (true, false) => 0,
            _ => *steps,
        };
        let metered_taken: usize = metered_order
            .entries()
            .iter()
            .map(|entry| entry.steps.len())
            .sum();
        assert_eq!(
            metered_taken, metered_steps,
            "{label}: with the meter on, a metered move that its dry run refuses takes no step"
        );
        assert_eq!(
            metered.charges().len(),
            usize::from(metered_command(call) && accepted),
            "{label}: a metered move that succeeds pays once"
        );
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch on trace q7; control CloseOrderDropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_overdraw_moves_replay_in_play_order() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"b"), 1);
    deposit(&world, &slot(b"b"), 1);
    let calls = [
        transfer(b"b", b"a", 1, b"q7 t1"),
        transfer(b"b", b"a", 2, b"q7 t2"),
    ];
    let plays = both_ways(&world, &calls, "q7").await;
    assert_eq!(
        flags(&plays[0]),
        [Some(true), Some(false)],
        "after t1 the wallet holds 1, so t2 is refused"
    );
    assert_eq!(
        flags(&plays[1]),
        [Some(false), Some(true)],
        "after t2 the wallet is empty, so t1 is refused"
    );
    for round in 0..8 {
        let played = play_concurrently(&world, &calls, TestMeter::unmetered()).await;
        let first = played
            .replies
            .iter()
            .position(|reply| flag(reply) == Some(true))
            .expect("one transfer of q7 is admitted");
        let replayed = replay(
            &world,
            &calls,
            &played.entries,
            &[first],
            TestMeter::unmetered(),
        )
        .await;
        assert_replayed(&played, &replayed, &format!("q7, concurrent round {round}"));
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch and CloseReplayNoDeadlock on the both-ways trace; controls
/// SourceWalletOnly and UpfrontTurns.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_spend_and_deposit_on_one_wallet_replay_in_play_order() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"a"), 1);
    deposit(&world, &slot(b"b"), 2);
    let calls = [
        transfer(b"a", b"b", 1, b"both ways t1"),
        transfer(b"b", b"a", 1, b"both ways t2"),
    ];
    let plays = both_ways(&world, &calls, "both ways").await;
    for played in &plays {
        assert_eq!(
            flags(played),
            [Some(true), Some(true)],
            "both transfers are admitted in either order"
        );
    }
    assert_ne!(
        plays[0].state, plays[1].state,
        "b holds one cell after t1 then t2, and two cells after t2 then t1"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch and FundersLedgerExact for a credit and a pro-rata draw of one ledger;
/// control UnguardedFunders.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_funders_credit_and_draw_replay_in_play_order() {
    let world = Arc::new(MemCells::default());
    let (first_pk, first) = key();
    let (second_pk, second) = key();
    deposit(&world, &first, 20);
    deposit(&world, &second, 20);
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let setup = Call::wallet(
        "fundGrant",
        new_etuple_par(vec![
            RhoDeployerId::create_par(first_pk),
            grant.clone(),
            number(6),
        ]),
        b"setup",
    )
    .signed(std::slice::from_ref(&first));
    let reply = direct(
        &setup,
        world.clone(),
        &TestHolds::play(&Arc::new(CloseOrder::new())),
    );
    assert_eq!(
        flag(&Ok(reply)),
        Some(true),
        "the first funder funds the grant"
    );
    let calls = [
        Call::wallet(
            "fundGrant",
            new_etuple_par(vec![
                RhoDeployerId::create_par(second_pk),
                grant.clone(),
                number(4),
            ]),
            b"credit",
        )
        .signed(std::slice::from_ref(&second)),
        Call::wallet(
            "drawGrant",
            new_etuple_par(vec![grant, name(b"payee"), number(5)]),
            b"draw",
        ),
    ];
    let plays = both_ways(&world, &calls, "funders credit and draw").await;
    for played in &plays {
        assert_eq!(
            flags(played),
            [Some(true), Some(true)],
            "both moves are admitted"
        );
    }
    assert_ne!(
        plays[0].state, plays[1].state,
        "the pro-rata draw leaves different shares in the two orders"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch for a balance read, which is a wallet step; control MoveRevOnly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_balance_read_replays_in_play_order() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"read"), 4);
    deposit(&world, &slot(b"source"), 6);
    let calls = [
        Call::wallet("balance", name(b"read"), b"balance read"),
        transfer(b"source", b"read", 6, b"deposit"),
    ];
    let plays = both_ways(&world, &calls, "balance read").await;
    assert_ne!(
        plays[0].replies[0], plays[1].replies[0],
        "the read sees the deposit only when the deposit comes first"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// StallIsDiffers; control CloseOrderDropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_replay_without_order_differs() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"payer"), 10);
    let calls = [transfer(b"payer", b"payee", 3, b"unordered")];
    let played = play(&world, &calls, &[0], TestMeter::unmetered()).await;
    assert_eq!(
        played.entries.len(),
        2,
        "play records the lists of the payer and of the payee"
    );
    let replayed = replay(&world, &calls, &[], &[], TestMeter::unmetered()).await;
    assert_eq!(
        replayed.outcome,
        Err(CloseOrderError::Stalled),
        "a replay with no recorded order stalls, which is Differs"
    );
    assert!(replayed.replies[0].is_err(), "the stalled call fails");
    assert_eq!(
        replayed.state,
        world.state(),
        "the stalled replay moves nothing"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// StallIsDiffers; control SourceWalletOnly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_replay_with_source_only_order_differs() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"first payer"), 10);
    deposit(&world, &slot(b"second payer"), 10);
    let calls = [
        transfer(b"first payer", b"payee", 3, b"first"),
        transfer(b"second payer", b"payee", 2, b"second"),
    ];
    let played = play(&world, &calls, &[0, 1], TestMeter::unmetered()).await;
    let sources: BTreeSet<Vec<u8>> = [
        channel(&slot(b"first payer")),
        channel(&slot(b"second payer")),
    ]
    .into_iter()
    .collect();
    let source_only: Vec<CloseChannelOrder> = played
        .entries
        .iter()
        .filter(|entry| sources.contains(&entry.channel))
        .cloned()
        .collect();
    assert_eq!(source_only.len(), 2, "play records both source lists");
    assert_eq!(
        played.entries.len(),
        3,
        "play also records the list of the destination"
    );
    let replayed = replay(&world, &calls, &source_only, &[], TestMeter::unmetered()).await;
    assert_eq!(
        replayed.outcome,
        Err(CloseOrderError::Stalled),
        "the deposits have no recorded turn, so the replay stalls, which is Differs"
    );
    assert!(replayed.replies.iter().all(Result::is_err));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// ForgedOrderRejected, StallIsDiffers and CloseReplayNoDeadlock on the cyclic record of C1;
/// control NoProgressWord.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_replay_with_cyclic_order_stalls_as_differs() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"x"), 10);
    deposit(&world, &slot(b"y"), 10);
    let calls = [
        transfer(b"x", b"y", 1, b"cyclic a"),
        transfer(b"y", b"x", 1, b"cyclic b"),
    ];
    let honest = play(&world, &calls, &[0, 1], TestMeter::unmetered()).await;
    let accepted = replay(&world, &calls, &honest.entries, &[], TestMeter::unmetered()).await;
    assert_replayed(&honest, &accepted, "the honest record of the same calls");
    let (a1, a2) = (step_id(b"cyclic a", 0), step_id(b"cyclic a", 1));
    let (b1, b2) = (step_id(b"cyclic b", 0), step_id(b"cyclic b", 1));
    let forged = ordered(vec![
        (channel(&slot(b"x")), vec![b2, a1]),
        (channel(&slot(b"y")), vec![a2, b1]),
    ]);
    let replayed = replay(&world, &calls, &forged, &[], TestMeter::unmetered()).await;
    assert_eq!(
        replayed.outcome,
        Err(CloseOrderError::Stalled),
        "each task waits for a later step of the other, so the progress word declares the stall"
    );
    assert!(replayed.replies.iter().all(Result::is_err));
    assert_eq!(
        replayed.state,
        world.state(),
        "no step of a cyclic record runs"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// ForgedOrderRejected and StallIsDiffers for a phantom id; control OrderUnchecked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_replay_with_phantom_id_stalls_as_differs() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"x"), 10);
    let calls = [transfer(b"x", b"y", 1, b"phantom")];
    let phantom = step_id(b"no call has this random state", 0);
    let (spend, deposit_id) = (step_id(b"phantom", 0), step_id(b"phantom", 1));
    let front = ordered(vec![
        (channel(&slot(b"x")), vec![phantom, spend]),
        (channel(&slot(b"y")), vec![deposit_id]),
    ]);
    let stalled = replay(&world, &calls, &front, &[], TestMeter::unmetered()).await;
    assert_eq!(
        stalled.outcome,
        Err(CloseOrderError::Stalled),
        "a phantom id before a step stalls the replay"
    );
    let end = ordered(vec![
        (channel(&slot(b"x")), vec![spend]),
        (channel(&slot(b"y")), vec![deposit_id, phantom]),
    ]);
    let surplus = replay(&world, &calls, &end, &[], TestMeter::unmetered()).await;
    assert_eq!(
        flag(&surplus.replies[0]),
        Some(true),
        "the call itself runs"
    );
    assert_eq!(
        surplus.outcome,
        Err(CloseOrderError::Unconsumed(hex::encode(channel(&slot(
            b"y"
        ))))),
        "a phantom id after the last step leaves its list unconsumed, which is Differs"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 26; step 5, close order): the
/// first corner case of F9 with T8, RefusedMoveUncharged on trace q7 in play and in replay; control
/// ChargeOutsideStep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refused_close_move_is_not_charged() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"b"), 1);
    deposit(&world, &slot(b"b"), 1);
    let calls = [
        transfer(b"b", b"a", 1, b"q7 t1"),
        transfer(b"b", b"a", 2, b"q7 t2"),
    ];
    for order in [[0usize, 1], [1, 0]] {
        let label = format!("q7, play order {order:?}");
        let refused = order[1];
        let play_meter = TestMeter::on_pre_state(world.fork());
        let played = play(&world, &calls, &order, Arc::clone(&play_meter)).await;
        assert_eq!(
            played.replies[refused],
            Ok(Some(refusal("Insufficient funds"))),
            "{label}: both moves fit the pre-state, and the live cells refuse the second"
        );
        assert_eq!(
            play_meter.charges().len(),
            1,
            "{label}: play charges only the move whose step accepts"
        );
        let replay_meter = TestMeter::on_pre_state(world.fork());
        let replayed = replay(
            &world,
            &calls,
            &played.entries,
            &order[..1],
            Arc::clone(&replay_meter),
        )
        .await;
        assert_replayed(&played, &replayed, &label);
        assert_eq!(
            replay_meter.charges(),
            play_meter.charges(),
            "{label}: replay charges what play charged"
        );
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): C2-10
/// and row 15 of the case-2 arbitration, today's R8 path in the close: a charge that the owner
/// refuses writes nothing and replies `refused_reply()`, and its step's turn is recorded in play
/// and consumed in replay. CloseOutcomesMatch with an explicit budget (model 6.5); model 6.4
/// leaves a budget that refuses a close charge outside.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_close_charge_writes_nothing_and_takes_its_turn() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"payer"), 10);
    let calls = [transfer(b"payer", b"payee", 3, b"refused charge")];
    let play_meter = TestMeter::refusing(world.fork());
    let played = play(&world, &calls, &[0], Arc::clone(&play_meter)).await;
    assert_eq!(
        played.replies[0],
        Ok(Some(refused_reply())),
        "the owner refuses the charge (R8)"
    );
    assert_eq!(
        played.state,
        world.state(),
        "a refused charge writes nothing"
    );
    assert_eq!(
        played.entries,
        ordered(vec![(channel(&slot(b"payer")), vec![step_id(
            b"refused charge",
            0
        )])]),
        "the refused spend's turn is recorded, and the call takes no later step"
    );
    assert_eq!(
        play_meter.charges().len(),
        1,
        "play asks the owner once, inside the spend's step"
    );
    let replay_meter = TestMeter::refusing(world.fork());
    let replayed = replay(
        &world,
        &calls,
        &played.entries,
        &[],
        Arc::clone(&replay_meter),
    )
    .await;
    assert_replayed(&played, &replayed, "a refused close charge");
    assert_eq!(
        replay_meter.charges(),
        play_meter.charges(),
        "replay asks for the charge that play asked for"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
/// guard of C2-4 against Path A in the close; control ChargeOutsideStep of model 6.4, which refutes
/// RefusedMoveUncharged. A metered REV native called with close holds and no close call fails as
/// an invariant violation before it charges, writes or takes a step: a transfer, a bond and a
/// delegation deposit. The transfer and the bond in their close calls, with the block's close
/// handle, run through their step drivers and replay. A call with no close holds (the close of a
/// block with no meter policy) runs as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_holds_without_a_close_call_are_an_invariant_error() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"payer"), 10);
    let (bonder_pk, bonder) = key();
    deposit(&world, &bonder, 10);
    let (delegator_pk, delegator) = key();
    let (validator_pk, _) = key();
    deposit(&world, &delegator, 10);
    let calls = [
        transfer(b"payer", b"payee", 3, b"guarded transfer"),
        Call::bond(
            "bond",
            new_etuple_par(vec![RhoDeployerId::create_par(bonder_pk), number(4)]),
            b"guarded bond",
        )
        .signed(std::slice::from_ref(&bonder)),
    ];
    let delegate = Call::bond(
        "delegate",
        new_etuple_par(vec![
            RhoDeployerId::create_par(delegator_pk),
            RhoByteArray::create_par(validator_pk),
            number(3),
        ]),
        b"guarded delegate",
    )
    .signed(std::slice::from_ref(&delegator));
    let violations = [
        "a rho:rev:wallet call has close holds but no close call",
        "a rho:rev:bond call has close holds but no close call",
        "a rho:rev:bond call has close holds but no close call",
    ];
    let order = Arc::new(CloseOrder::new());
    let holds = TestHolds::play(&order);
    for (call, violation) in calls.iter().chain([&delegate]).zip(violations) {
        let cells = world.fork();
        let meter = TestMeter::on_pre_state(world.fork());
        let reply = undriven(call, cells.clone(), meter.as_ref(), Some(&holds)).await;
        assert_eq!(
            reply,
            Err(InterpreterError::BugFoundError(violation.to_string())),
            "{}: close holds with no close call are an invariant violation",
            call.label()
        );
        assert_eq!(cells.state(), world.state(), "{}: no write", call.label());
        assert!(meter.charges().is_empty(), "{}: no charge", call.label());
    }
    assert_eq!(order.outcome(), Ok(()), "the guard fails before any stripe");
    assert!(order.entries().is_empty(), "the guarded calls take no step");
    let play_meter = TestMeter::on_pre_state(world.fork());
    let played = play(&world, &calls, &[0, 1], Arc::clone(&play_meter)).await;
    assert_eq!(
        flags(&played),
        vec![Some(true), Some(true)],
        "in their close calls the calls run through their drivers"
    );
    assert_eq!(play_meter.charges().len(), 2, "each move pays in its step");
    let replay_meter = TestMeter::on_pre_state(world.fork());
    let replayed = replay(
        &world,
        &calls,
        &played.entries,
        &[],
        Arc::clone(&replay_meter),
    )
    .await;
    assert_replayed(&played, &replayed, "the close with its handle");
    assert_eq!(replay_meter.charges(), play_meter.charges());
    for call in &calls {
        let cells = world.fork();
        let reply = undriven(call, cells.clone(), TestMeter::unmetered().as_ref(), None).await;
        assert_eq!(
            flag(&reply),
            Some(true),
            "{}: with no close holds the call runs as before",
            call.label()
        );
        assert_ne!(cells.state(), world.state(), "{}: it moves", call.label());
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 1
/// of the case-2 arbitration (Rule A, C2-1) on trace depositThenSpend of model 6.5. The second
/// transfer fits only after the deposit of the first, so in either play order it gets the reply
/// of the close's pre-state, writes nothing, takes no turn and pays nothing, and replay equals
/// play. PreAcceptance and MeteredWriteIsPaid; control DryRunFailureLive.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_move_that_fits_only_after_a_deposit_in_the_close_is_refused() {
    let (world, calls) = deposit_then_spend();
    let charges = assert_refused_on_pre_state(&world, &calls, "depositThenSpend").await;
    assert_eq!(
        charges.len(),
        1,
        "the first transfer pays its written datums"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 2
/// of the case-2 arbitration (Rule A, C2-1) on trace fundThenRefuse of model 6.5. The funder has
/// no share at the close's pre-state, so in either play order the refuse gets the reply of that
/// pre-state, writes nothing, takes no turn and pays nothing, and replay equals play.
/// PreAcceptance and MeteredWriteIsPaid; control DryRunFailureLive.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_refuse_of_a_share_credited_in_the_close_is_refused() {
    let (world, calls) = fund_then_refuse();
    let charges = assert_refused_on_pre_state(&world, &calls, "fundThenRefuse").await;
    assert_eq!(charges.len(), 1, "the fund pays its written datums");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 3
/// of the case-2 arbitration (Rule A, C2-1), trace fundThenRefuse with returnGrant for refuse: a
/// fundGrant in the close credits the funder's first share of the grant, and the returnGrant
/// gets the reply of the close's pre-state in either play order. returnGrant is a residual of
/// model 6.5 (lane K3, open item 2): no model invariant bounds it, and the arbiter's table lets
/// refuse stand for it, so this test checks the code alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_return_grant_of_a_share_credited_in_the_close_is_refused() {
    let world = Arc::new(MemCells::default());
    let (funder_pk, funder) = key();
    deposit(&world, &funder, 2);
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let funder_id = RhoDeployerId::create_par(funder_pk);
    let calls = [
        Call::wallet(
            "fundGrant",
            new_etuple_par(vec![funder_id.clone(), grant.clone(), number(1)]),
            b"fundThenReturn t1",
        )
        .signed(std::slice::from_ref(&funder))
        .at(11),
        Call::wallet(
            "returnGrant",
            new_etuple_par(vec![grant, funder_id]),
            b"fundThenReturn t2",
        )
        .at(11),
    ];
    let charges = assert_refused_on_pre_state(&world, &calls, "fundThenReturn").await;
    assert_eq!(charges.len(), 1, "the fundGrant pays its written datums");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 4
/// of the case-2 arbitration (C2-1, C2-5) on trace hookWrite of model 6.5. The spendCompute is
/// sealed by the hook that the replaceHook installs in the close, so in either play order it
/// gets the reply of the close's pre-state, where the installed hook is the noop hook; the
/// replaceHook pays its hook datum. MeteredWriteIsPaid on hookWrite.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spend_compute_sealed_by_a_hook_replaced_in_the_close_is_refused() {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    deposit(&world, &compute_wallet_owner(), 1);
    let hook = RhoString::create_par("a hook installed in the close".to_string());
    let calls = [
        Call::wallet("replaceHook", hook.clone(), b"hookWrite t1").sealed(quorum),
        Call::wallet(
            "spendCompute",
            new_etuple_par(vec![name(b"a"), number(1)]),
            b"hookWrite t2",
        )
        .sealed(process_owner(&hook)),
    ];
    let charges = assert_refused_on_pre_state(&world, &calls, "hookWrite").await;
    assert_eq!(charges.len(), 1, "the replaceHook pays its hook datum");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 5
/// of the case-2 arbitration (C2-1). A metered call that its dry run on the close's pre-state
/// refuses ends with the reply of `handle` on that pre-state, byte for byte; the close order
/// holds no id of it, it writes nothing and it pays nothing, in play and in replay.
/// ChargeOrderFree (its id conjunct) and CloseOutcomesMatch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dry_run_refusal_is_the_closepre_reply_and_takes_no_turn() {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    let (payer_pk, payer) = key();
    deposit(&world, &payer, 5);
    deposit(&world, &compute_wallet_owner(), 5);
    let payer_id = RhoDeployerId::create_par(payer_pk);
    let process = RhoString::create_par("a process with no funders".to_string());
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let hook = RhoString::create_par("a hook that is not installed".to_string());
    let signed = std::slice::from_ref(&payer);
    let calls = [
        transfer(b"empty", b"payee", 1, b"transfer from an empty wallet"),
        Call::wallet(
            "transfer",
            new_etuple_par(vec![payer_id.clone(), name(b"payee"), number(9)]),
            b"overdrawn transfer",
        )
        .signed(signed),
        Call::wallet(
            "fund",
            new_etuple_par(vec![payer_id.clone(), process.clone(), number(9)]),
            b"overdrawn fund",
        )
        .signed(signed),
        Call::wallet(
            "fundGrant",
            new_etuple_par(vec![payer_id.clone(), grant.clone(), number(9)]),
            b"overdrawn fund grant",
        )
        .signed(signed),
        Call::wallet(
            "drawGrant",
            new_etuple_par(vec![grant.clone(), name(b"payee"), number(1)]),
            b"draw before the grant opens",
        )
        .at(0),
        Call::wallet(
            "returnGrant",
            new_etuple_par(vec![grant, payer_id.clone()]),
            b"return of no share",
        )
        .at(11),
        Call::wallet(
            "refuse",
            new_etuple_par(vec![process, payer_id.clone()]),
            b"refuse of no share",
        )
        .signed(std::slice::from_ref(&quorum)),
        Call::wallet(
            "spendCompute",
            new_etuple_par(vec![name(b"payee"), number(1)]),
            b"spend under a hook that is not installed",
        )
        .sealed(process_owner(&hook)),
        Call::wallet("replaceHook", hook, b"replace by an outsider").sealed(slot(b"outsider")),
        Call::bond(
            "bond",
            new_etuple_par(vec![payer_id, number(9)]),
            b"overdrawn bond",
        )
        .signed(signed),
    ];
    let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
    for call in &calls {
        let label = call.label();
        assert!(metered_command(call), "{label}: a metered move");
        let pre_reply = direct(call, world.fork(), &setup_holds);
        assert_eq!(
            flag(&Ok(pre_reply.clone())),
            Some(false),
            "{label}: refuses on the close's pre-state"
        );
        let meter = TestMeter::on_pre_state(world.fork());
        let played = play(&world, std::slice::from_ref(call), &[0], Arc::clone(&meter)).await;
        let bytes = |reply: &Reply| {
            reply
                .as_ref()
                .ok()
                .and_then(|reply| reply.as_ref().map(Message::encode_to_vec))
        };
        assert_eq!(
            bytes(&played.replies[0]),
            bytes(&Ok(pre_reply)),
            "{label}: the reply of `handle` on the close's pre-state, byte for byte"
        );
        assert!(
            played.entries.is_empty(),
            "{label}: no id in the close order"
        );
        assert_eq!(played.outcome, Ok(()), "{label}");
        assert_eq!(played.state, world.state(), "{label}: no write");
        assert!(meter.charges().is_empty(), "{label}: no charge");
        let replay_meter = TestMeter::on_pre_state(world.fork());
        let replayed = replay(
            &world,
            std::slice::from_ref(call),
            &played.entries,
            &[],
            Arc::clone(&replay_meter),
        )
        .await;
        assert_replayed(&played, &replayed, &label);
        assert!(
            replay_meter.charges().is_empty(),
            "{label}: no charge in replay"
        );
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 6
/// of the case-2 arbitration (C2-5, C2-6). replaceHook in the close pays written(replaceHook) on
/// the close's pre-state at its hook write: the new hook datum, and nothing when the new datum is
/// byte-identical to the installed one; replay charges what play charged. MeteredWriteIsPaid.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replace_hook_in_the_close_pays_its_hook_datum() {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    let hook_channel = rev_hook_channel();
    let new_hook = RhoString::create_par("a hook installed in the close".to_string());
    for (hook, label, pays) in [
        (new_hook, "a new hook", true),
        (Par::default(), "the installed noop hook again", false),
    ] {
        let calls = [Call::wallet("replaceHook", hook, label.as_bytes()).sealed(quorum.clone())];
        let play_meter = TestMeter::on_pre_state(world.fork());
        let played = play(&world, &calls, &[0], Arc::clone(&play_meter)).await;
        assert_eq!(flags(&played), [Some(true)], "{label}: the quorum replaces");
        let written: Vec<WrittenDatum> = match pays {
            true => played.state[&hook_channel.encode_to_vec()]
                .iter()
                .map(|datum| (hook_channel.clone(), datum.clone()))
                .collect(),
            false => Vec::new(),
        };
        assert_eq!(
            play_meter.charges(),
            vec![format!("{written:?}")],
            "{label}: one charge, at the hook write"
        );
        let replay_meter = TestMeter::on_pre_state(world.fork());
        let replayed = replay(
            &world,
            &calls,
            &played.entries,
            &[],
            Arc::clone(&replay_meter),
        )
        .await;
        assert_replayed(&played, &replayed, label);
        assert_eq!(replay_meter.charges(), play_meter.charges(), "{label}");
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 7
/// of the case-2 arbitration, the end-of-call check of C2-6 (MeteredWriteIsPaid in its runtime
/// form). A journal-open branch is the one write of a driver that does not pass through a
/// step's write, and the close never takes it (its journal is closed). With the journal opened,
/// a metered transfer accepts its journal entry with its charge still pending, and the call
/// fails as an invariant violation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_call_that_writes_with_a_pending_charge_is_a_bug() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"payer"), 10);
    open_journal(world.as_ref()).expect("the journal opens");
    let calls = [transfer(b"payer", b"payee", 3, b"a journaled transfer")];
    let meter = TestMeter::on_pre_state(world.fork());
    let played = play(&world, &calls, &[0], Arc::clone(&meter)).await;
    assert_eq!(
        played.replies[0],
        Err(InterpreterError::BugFoundError(
            "a close call accepted a write with its charge pending".to_string()
        )),
        "a write with a pending charge"
    );
    assert_ne!(played.state, world.state(), "the journal entry is written");
    assert!(meter.charges().is_empty(), "nobody paid for it");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 8
/// of the case-2 arbitration, ChannelBytesPaid (model 6.5) with the length steps of T14, on trace
/// depositThenSpend with other amounts. A stored amount's length steps up at 128 and at 2^63
/// (signed big-endian bytes); the arbiter's 255/256 and 2^64 are also run. In either play order,
/// on every channel, the bytes after the close are at most the bytes at the close's pre-state
/// plus the bytes paid on that channel. Control DryRunFailureLive: a transfer that fits only
/// after the deposit is refused, so its receiver's channel holds nothing unpaid.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_channel_bytes_are_paid_after_a_deposit_then_spend() {
    assert!(
        amount_bytes(128) > amount_bytes(127),
        "a length step at 128"
    );
    assert!(
        amount_bytes(1 << 63) > amount_bytes((1 << 63) - 1),
        "a step at 2^63"
    );
    let cases: [(u128, u128, u128, u128); 8] = [
        (1, 127, 1, 128),
        (1, 127, 1, 127),
        (100, 100, 100, 1),
        (256, 255, 1, 256),
        (1, 255, 1, 255),
        (1 << 63, (1 << 63) - 1, 1, 1 << 63),
        (1 << 64, (1 << 64) - 1, 1, 1 << 64),
        (1, (1 << 64) - 1, 1, (1 << 64) - 1),
    ];
    for (a, b, x, y) in cases {
        let world = Arc::new(MemCells::default());
        deposit_amount(&world, &slot(b"a"), RevAmount::from_u128(a));
        deposit_amount(&world, &slot(b"b"), RevAmount::from_u128(b));
        let calls = [
            transfer_amount(b"a", b"b", RevAmount::from_u128(x), b"deposit"),
            transfer_amount(b"b", b"c", RevAmount::from_u128(y), b"spend"),
        ];
        for order in [[0usize, 1], [1, 0]] {
            let label = format!("a {{{a}}}, b {{{b}}}, a to b {x}, b to c {y}, order {order:?}");
            let play_meter = TestMeter::on_pre_state(world.fork());
            let played = play(&world, &calls, &order, Arc::clone(&play_meter)).await;
            assert_eq!(flag(&played.replies[0]), Some(true), "{label}: the deposit");
            assert_eq!(
                flag(&played.replies[1]),
                Some(b >= y),
                "{label}: the spend is accepted exactly when it fits the close's pre-state"
            );
            assert_channel_bytes_paid(&world.state(), &played, &play_meter, &label);
            let replay_meter = TestMeter::on_pre_state(world.fork());
            let replayed = replay(
                &world,
                &calls,
                &played.entries,
                &order[..1],
                Arc::clone(&replay_meter),
            )
            .await;
            assert_replayed(&played, &replayed, &label);
            assert_eq!(replay_meter.charges(), play_meter.charges(), "{label}");
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 9
/// of the case-2 arbitration, ChannelBytesPaid (model 6.5) on trace lenCross, a refuse payout. A
/// funder's share of 255, or of 127, gets 1 more from a fund in the close; the refuse pays for
/// the share that it reads on the close's pre-state and pays out the share that it reads live.
/// In either play order, on every channel, the bytes after the close are at most the bytes at
/// the close's pre-state plus the bytes paid on that channel.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_refuse_payout_bytes_are_paid_per_channel() {
    for share in [255u64, 127] {
        let world = Arc::new(MemCells::default());
        let quorum = slot(b"quorum");
        install_quorum(&world, &quorum);
        let (funder_pk, funder) = key();
        deposit(&world, &funder, share + 10);
        let process = RhoString::create_par("a funded process".to_string());
        let funder_id = RhoDeployerId::create_par(funder_pk);
        let share_number = i64::try_from(share).expect("a small share");
        let setup = Call::wallet(
            "fund",
            new_etuple_par(vec![
                funder_id.clone(),
                process.clone(),
                number(share_number),
            ]),
            b"setup fund",
        )
        .signed(std::slice::from_ref(&funder));
        let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
        let funded = direct(&setup, world.clone(), &setup_holds);
        assert_eq!(flag(&Ok(funded)), Some(true), "the setup fund");
        let calls = [
            Call::wallet(
                "fund",
                new_etuple_par(vec![funder_id.clone(), process.clone(), number(1)]),
                b"fund one more",
            )
            .signed(std::slice::from_ref(&funder)),
            Call::wallet(
                "refuse",
                new_etuple_par(vec![process, funder_id]),
                b"refuse the share",
            )
            .signed(std::slice::from_ref(&quorum)),
        ];
        for order in [[0usize, 1], [1, 0]] {
            let label = format!("a share of {share}, play order {order:?}");
            let play_meter = TestMeter::on_pre_state(world.fork());
            let played = play(&world, &calls, &order, Arc::clone(&play_meter)).await;
            assert_eq!(flags(&played), [Some(true), Some(true)], "{label}");
            assert_channel_bytes_paid(&world.state(), &played, &play_meter, &label);
            let replay_meter = TestMeter::on_pre_state(world.fork());
            let replayed = replay(
                &world,
                &calls,
                &played.entries,
                &order[..1],
                Arc::clone(&replay_meter),
            )
            .await;
            assert_replayed(&played, &replayed, &label);
            assert_eq!(replay_meter.charges(), play_meter.charges(), "{label}");
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): row 12
/// of the case-2 arbitration, ChargeOrderFree (model 6.5) on traces depositThenSpend and
/// fundThenRefuse: the charges of the close are the same in either play order, and replay
/// charges what play charged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_moves_charge_the_same_in_either_order() {
    for ((world, calls), label) in [
        (deposit_then_spend(), "depositThenSpend"),
        (fund_then_refuse(), "fundThenRefuse"),
    ] {
        let mut charged = Vec::with_capacity(2);
        for order in [[0usize, 1], [1, 0]] {
            let label = format!("{label}, play order {order:?}");
            let play_meter = TestMeter::on_pre_state(world.fork());
            let played = play(&world, &calls, &order, Arc::clone(&play_meter)).await;
            let replay_meter = TestMeter::on_pre_state(world.fork());
            let replayed = replay(
                &world,
                &calls,
                &played.entries,
                &order[..1],
                Arc::clone(&replay_meter),
            )
            .await;
            assert_replayed(&played, &replayed, &label);
            assert_eq!(replay_meter.charges(), play_meter.charges(), "{label}");
            charged.push(play_meter.charges());
        }
        assert!(!charged[0].is_empty(), "{label}: the close charges");
        assert_eq!(
            charged[0], charged[1],
            "{label}: the charges do not depend on the order"
        );
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 20 and 26; step 5, close order): row 14
/// of the case-2 arbitration, CloseVerdictOrderFree (model 6.5); control ClosePurseRace. Each close
/// charge is checked alone against its owner's budget and nothing is drawn within the close
/// (C2-2, option α). Two moves of one owner on two wallets: with room 0 (D9) both priced charges
/// are refused in either order and nothing is written; with room for one charge both are
/// accepted in either order, where a purse drawn within the close would refuse the later one;
/// at price 0 both are accepted. Replay gives the verdicts of play. The test meter stands for
/// the close's owner budget; casper's binding of D9 and of O-11 is lane S5-C's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_priced_close_charge_is_refused_in_either_order_under_d9() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"wallet one"), 10);
    deposit(&world, &slot(b"wallet two"), 10);
    let calls = [
        transfer(b"wallet one", b"payee", 3, b"first charge"),
        transfer(b"wallet two", b"payee", 3, b"second charge"),
    ];
    let mut alone = Vec::with_capacity(calls.len());
    for call in &calls {
        let meter = TestMeter::on_pre_state(world.fork());
        play(&world, std::slice::from_ref(call), &[0], Arc::clone(&meter)).await;
        alone.push(meter.paid_bytes().values().sum::<usize>());
    }
    let one_charge = alone.iter().copied().max().expect("two charges");
    let least = alone.iter().copied().min().expect("two charges");
    assert!(least > 0, "each charge is priced");
    assert!(
        alone.iter().sum::<usize>() > one_charge,
        "a purse drawn within the close holds room for one charge only"
    );
    for (room, price, accepted, label) in [
        (0, 1, false, "room 0 (D9)"),
        (one_charge, 1, true, "room for one charge, nothing drawn"),
        (0, 0, true, "price 0"),
    ] {
        for order in [[0usize, 1], [1, 0]] {
            let label = format!("{label}, play order {order:?}");
            let play_meter = TestMeter::budgeted(world.fork(), room, price);
            let played = play(&world, &calls, &order, Arc::clone(&play_meter)).await;
            assert_eq!(
                flags(&played),
                [Some(accepted), Some(accepted)],
                "{label}: the verdicts do not depend on the order"
            );
            if !accepted {
                assert_eq!(
                    played.replies,
                    vec![Ok(Some(refused_reply())); 2],
                    "{label}: R8"
                );
                assert_eq!(played.state, world.state(), "{label}: nothing is written");
            }
            let replay_meter = TestMeter::budgeted(world.fork(), room, price);
            let replayed = replay(
                &world,
                &calls,
                &played.entries,
                &order[..1],
                Arc::clone(&replay_meter),
            )
            .await;
            assert_replayed(&played, &replayed, &label);
            assert_eq!(replay_meter.charges(), play_meter.charges(), "{label}");
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): C2-1
/// with A3 not adopted. Rule A and PreAcceptance (model 6.5) constrain only the calls whose meter
/// is on (`Metered`); a call whose meter is off keeps live acceptance. A transfer whose meter is
/// off that fits only after a deposit in the close is accepted, and so is a release
/// (an admin native, unmetered by design, C2-9) that fits only after a bond in the close; replay
/// gives the outcomes of play.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unmetered_close_move_keeps_live_acceptance() {
    let (world, calls) = deposit_then_spend();
    let plays = both_ways(&world, &calls, "depositThenSpend with the meter off").await;
    assert_eq!(
        flags(&plays[0]),
        [Some(true), Some(true)],
        "after the deposit, the spend fits live and is accepted"
    );
    assert_eq!(
        flags(&plays[1]),
        [Some(true), Some(false)],
        "before the deposit, the spend does not fit"
    );
    let world = Arc::new(MemCells::default());
    let (validator_pk, validator) = key();
    deposit(&world, &validator, 20);
    deposit(&world, &bond_owner(&validator_pk), 40);
    let calls = [
        Call::bond(
            "bond",
            new_etuple_par(vec![
                RhoDeployerId::create_par(validator_pk.clone()),
                number(5),
            ]),
            b"a bond in the close",
        )
        .signed(std::slice::from_ref(&validator)),
        Call::admin(
            "release",
            new_etuple_par(vec![RhoByteArray::create_par(validator_pk), number(45)]),
            b"a release after the bond",
        ),
    ];
    for (order, expected) in [
        ([0usize, 1], [Some(true), Some(true)]),
        ([1, 0], [Some(true), Some(false)]),
    ] {
        let label = format!("bond and release, play order {order:?}");
        let play_meter = TestMeter::on_pre_state(world.fork());
        let played = play(&world, &calls, &order, Arc::clone(&play_meter)).await;
        assert_eq!(flags(&played), expected, "{label}: live acceptance");
        let replay_meter = TestMeter::on_pre_state(world.fork());
        let replayed = replay(
            &world,
            &calls,
            &played.entries,
            &order[..1],
            Arc::clone(&replay_meter),
        )
        .await;
        assert_replayed(&played, &replayed, &label);
        assert_eq!(replay_meter.charges(), play_meter.charges(), "{label}");
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
/// returnGrant under Rule A (C2-1). returnGrant is a residual of model 6.5 (lane K3, open item 2):
/// no model invariant bounds it, and this test checks the code alone. A returnGrant that its dry
/// run on the close's pre-state refuses (the grant has not closed, or the funder holds no share)
/// writes nothing, takes no step and pays nothing; one whose owner cannot pay (R8) writes
/// nothing either; replay gives the outcomes of play.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_return_grant_writes_nothing() {
    let world = Arc::new(MemCells::default());
    let (funder_pk, funder) = key();
    let (stranger_pk, _) = key();
    deposit(&world, &funder, 20);
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let funder_id = RhoDeployerId::create_par(funder_pk);
    let setup = Call::wallet(
        "fundGrant",
        new_etuple_par(vec![funder_id.clone(), grant.clone(), number(5)]),
        b"setup fund grant",
    )
    .signed(std::slice::from_ref(&funder));
    let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
    let funded = direct(&setup, world.clone(), &setup_holds);
    assert_eq!(flag(&Ok(funded)), Some(true), "the setup fundGrant");
    let refused_on_pre_state = [
        Call::wallet(
            "returnGrant",
            new_etuple_par(vec![grant.clone(), funder_id.clone()]),
            b"a return before the grant closes",
        )
        .at(10),
        Call::wallet(
            "returnGrant",
            new_etuple_par(vec![grant.clone(), RhoDeployerId::create_par(stranger_pk)]),
            b"a return of no share",
        )
        .at(11),
    ];
    for call in &refused_on_pre_state {
        let label = call.label();
        let pre_reply = direct(call, world.fork(), &setup_holds);
        assert_eq!(flag(&Ok(pre_reply.clone())), Some(false), "{label}");
        let meter = TestMeter::on_pre_state(world.fork());
        let played = play(&world, std::slice::from_ref(call), &[0], Arc::clone(&meter)).await;
        assert_eq!(
            played.replies[0],
            Ok(pre_reply),
            "{label}: the dry run's reply"
        );
        assert!(played.entries.is_empty(), "{label}: no step");
        assert_eq!(played.state, world.state(), "{label}: no write");
        assert!(meter.charges().is_empty(), "{label}: no charge");
        let replayed = replay(
            &world,
            std::slice::from_ref(call),
            &played.entries,
            &[],
            TestMeter::on_pre_state(world.fork()),
        )
        .await;
        assert_replayed(&played, &replayed, &label);
    }
    let calls = [Call::wallet(
        "returnGrant",
        new_etuple_par(vec![grant, funder_id]),
        b"a return that its owner cannot pay for",
    )
    .at(11)];
    let play_meter = TestMeter::refusing(world.fork());
    let played = play(&world, &calls, &[0], Arc::clone(&play_meter)).await;
    assert_eq!(played.replies[0], Ok(Some(refused_reply())), "R8");
    assert_eq!(
        played.state,
        world.state(),
        "a refused charge writes nothing"
    );
    assert_eq!(play_meter.charges().len(), 1, "the owner is asked once");
    let replay_meter = TestMeter::refusing(world.fork());
    let replayed = replay(
        &world,
        &calls,
        &played.entries,
        &[],
        Arc::clone(&replay_meter),
    )
    .await;
    assert_replayed(&played, &replayed, "a returnGrant refused by its owner");
    assert_eq!(replay_meter.charges(), play_meter.charges());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
/// returnGrant under Rule A (C2-1, C2-6). returnGrant is a residual of model 6.5 (lane K3, open
/// item 2): no model invariant bounds it, and this test checks the code alone. An accepted
/// returnGrant pays written(returnGrant) on the close's pre-state once, at its first accepted
/// write: the datums that its journal-closed effect leaves on an overlay of that pre-state, the
/// funder's payout among them; replay charges what play charged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_accepted_return_grant_pays_its_stored_bytes() {
    let world = Arc::new(MemCells::default());
    let (funder_pk, funder) = key();
    let (other_pk, other) = key();
    deposit(&world, &funder, 20);
    deposit(&world, &other, 20);
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let funder_id = RhoDeployerId::create_par(funder_pk);
    let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
    for (payer_id, payer, amount) in [
        (funder_id.clone(), &funder, 5),
        (RhoDeployerId::create_par(other_pk), &other, 3),
    ] {
        let setup = Call::wallet(
            "fundGrant",
            new_etuple_par(vec![payer_id, grant.clone(), number(amount)]),
            b"setup fund grant",
        )
        .signed(std::slice::from_ref(payer));
        let funded = direct(&setup, world.clone(), &setup_holds);
        assert_eq!(flag(&Ok(funded)), Some(true), "the setup fundGrant");
    }
    let calls = [Call::wallet(
        "returnGrant",
        new_etuple_par(vec![grant, funder_id]),
        b"an accepted return",
    )
    .at(11)];
    let pre_state: Arc<dyn CellStore> = world.fork();
    let overlay = Arc::new(CellOverlay::new(Arc::new(LiveCells(pre_state))));
    let dry = direct(&calls[0], overlay.clone(), &setup_holds);
    assert_eq!(flag(&Ok(dry)), Some(true), "the dry run accepts");
    let written = overlay.written();
    let funder_wallet = wallet_channel(&funder);
    assert!(
        written.iter().any(|(channel, _)| *channel == funder_wallet),
        "the funder's payout is written"
    );
    let play_meter = TestMeter::on_pre_state(world.fork());
    let played = play(&world, &calls, &[0], Arc::clone(&play_meter)).await;
    assert_eq!(flags(&played), [Some(true)], "the return");
    assert_eq!(
        play_meter.charges(),
        vec![format!("{written:?}")],
        "one charge of written(returnGrant) on the close's pre-state"
    );
    let replay_meter = TestMeter::on_pre_state(world.fork());
    let replayed = replay(
        &world,
        &calls,
        &played.entries,
        &[],
        Arc::clone(&replay_meter),
    )
    .await;
    assert_replayed(&played, &replayed, "an accepted returnGrant");
    assert_eq!(replay_meter.charges(), play_meter.charges());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// FundersLedgerExact (N5) for concurrent credits and draws of one ledger; control
/// UnguardedFunders.
#[test]
fn funders_operations_are_atomic_under_concurrency() {
    let cells = Arc::new(MemCells::default());
    let process = process_owner(&RhoString::create_par("a funded process".to_string()));
    let funders: Vec<WalletOwner> = (0..8u8).map(|index| slot(&[b'f', index])).collect();
    let crediting: Vec<_> = funders
        .iter()
        .cloned()
        .map(|funder| {
            let (cells, process) = (Arc::clone(&cells), process.clone());
            std::thread::spawn(move || {
                for _ in 0..25 {
                    funders::credit(cells.as_ref(), &process, &funder, rev(1)).expect("a credit");
                }
            })
        })
        .collect();
    for thread in crediting {
        thread.join().expect("a crediting thread ends");
    }
    for funder in &funders {
        assert_eq!(
            funders::share(cells.as_ref(), &process, funder),
            Ok(rev(25)),
            "no credit is lost"
        );
    }
    let drawing: Vec<_> = (0..4)
        .map(|_| {
            let (cells, process) = (Arc::clone(&cells), process.clone());
            std::thread::spawn(move || {
                let mut drawn = RevAmount::ZERO;
                for _ in 0..10 {
                    for (_, part) in
                        funders::draw(cells.as_ref(), &process, rev(2)).expect("a draw")
                    {
                        drawn = drawn.checked_add(part).expect("a drawn total fits");
                    }
                }
                drawn
            })
        })
        .collect();
    let mut drawn = RevAmount::ZERO;
    for thread in drawing {
        let part = thread.join().expect("a drawing thread ends");
        drawn = drawn.checked_add(part).expect("a drawn total fits");
    }
    let mut left = RevAmount::ZERO;
    for funder in &funders {
        let share = funders::share(cells.as_ref(), &process, funder).expect("a share");
        left = left.checked_add(share).expect("a total of shares fits");
    }
    assert_eq!(drawn, rev(80), "every draw takes its whole amount");
    assert_eq!(left.checked_add(drawn), Some(rev(200)), "no draw is lost");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseReplayNoDeadlock (C2) with more waiting natives than workers; control BlockingWait.
#[test]
fn close_steps_never_block_a_worker() {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime with two workers");
        let runs = runtime.block_on(async {
            let world = Arc::new(MemCells::default());
            let calls: Vec<Call> = (0..8u8)
                .map(|index| {
                    deposit(&world, &slot(&[b'p', index]), 5);
                    transfer(&[b'p', index], b"shared payee", 1, &[b's', index])
                })
                .collect();
            let reversed: Vec<usize> = (0..calls.len()).rev().collect();
            let played = play(&world, &calls, &reversed, TestMeter::unmetered()).await;
            let replayed =
                replay(&world, &calls, &played.entries, &[], TestMeter::unmetered()).await;
            (played, replayed)
        });
        sender.send(runs).expect("the test thread waits");
    });
    let (played, replayed) = receiver
        .recv_timeout(Duration::from_secs(120))
        .expect("the replay of eight waiting natives on two workers completes");
    assert_replayed(&played, &replayed, "eight natives on two workers");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch on the PoS double release (PoSV6 collectDue); control MoveRevOnly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pos_parallel_releases_replay_in_play_order() {
    let world = Arc::new(MemCells::default());
    let (validator_pk, _validator) = key();
    deposit(&world, &bond_owner(&validator_pk), 1);
    deposit(&world, &bond_owner(&validator_pk), 1);
    let release = |amount: i64, state: &[u8]| {
        let arg = new_etuple_par(vec![
            RhoByteArray::create_par(validator_pk.clone()),
            number(amount),
        ]);
        Call::admin("release", arg, state)
    };
    let calls = [
        release(1, b"due release of 1"),
        release(2, b"due release of 2"),
    ];
    let plays = both_ways(&world, &calls, "PoS double release").await;
    assert_eq!(
        flags(&plays[0]),
        [Some(true), Some(false)],
        "after the release of 1 the bond holds 1"
    );
    assert_eq!(
        flags(&plays[1]),
        [Some(false), Some(true)],
        "after the release of 2 the bond is empty"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch for the bond and the bond balance read; control MoveRevOnly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bond_balance_and_bond_take_turns() {
    let world = Arc::new(MemCells::default());
    let (bonder_pk, bonder) = key();
    deposit(&world, &bonder, 20);
    let calls = [
        Call::bond(
            "bond",
            new_etuple_par(vec![
                RhoDeployerId::create_par(bonder_pk.clone()),
                number(5),
            ]),
            b"bond",
        )
        .signed(std::slice::from_ref(&bonder)),
        Call::bond(
            "balance",
            RhoByteArray::create_par(bonder_pk),
            b"bond balance",
        ),
    ];
    let plays = both_ways(&world, &calls, "bond and bond balance").await;
    assert_ne!(
        plays[0].replies[1], plays[1].replies[1],
        "the bond balance reads the bond only after it"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch on trace refuseFund, and on fundGrant with returnGrant, whose amounts are
/// read at their own turns (R3-1); control UpfrontAmount.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fund_refuse_and_return_grant_take_turns() {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    let (funder_pk, funder) = key();
    deposit(&world, &funder, 50);
    let process = RhoString::create_par("a funded process".to_string());
    let grant = new_etuple_par(vec![name(b"grant"), number(1), number(10)]);
    let funder_id = RhoDeployerId::create_par(funder_pk);
    let setup_holds = TestHolds::play(&Arc::new(CloseOrder::new()));
    for setup in [
        Call::wallet(
            "fund",
            new_etuple_par(vec![funder_id.clone(), process.clone(), number(5)]),
            b"setup fund",
        ),
        Call::wallet(
            "fundGrant",
            new_etuple_par(vec![funder_id.clone(), grant.clone(), number(5)]),
            b"setup fund grant",
        ),
    ] {
        let setup = setup.signed(std::slice::from_ref(&funder));
        let reply = direct(&setup, world.clone(), &setup_holds);
        assert_eq!(flag(&Ok(reply)), Some(true), "{}", setup.label());
    }
    let refuse_calls = [
        Call::wallet(
            "fund",
            new_etuple_par(vec![funder_id.clone(), process.clone(), number(3)]),
            b"fund",
        )
        .signed(std::slice::from_ref(&funder)),
        Call::wallet(
            "refuse",
            new_etuple_par(vec![process, funder_id.clone()]),
            b"refuse",
        )
        .signed(std::slice::from_ref(&quorum)),
    ];
    let plays = both_ways(&world, &refuse_calls, "fund and refuse").await;
    assert_ne!(
        plays[0].state, plays[1].state,
        "refuse moves the share that it reads at its own turn"
    );
    let return_calls = [
        Call::wallet(
            "fundGrant",
            new_etuple_par(vec![funder_id.clone(), grant.clone(), number(3)]),
            b"fund grant",
        )
        .signed(std::slice::from_ref(&funder))
        .at(11),
        Call::wallet(
            "returnGrant",
            new_etuple_par(vec![grant, funder_id]),
            b"return grant",
        )
        .at(11),
    ];
    let plays = both_ways(&world, &return_calls, "fund grant and return grant").await;
    assert_ne!(
        plays[0].state, plays[1].state,
        "returnGrant moves the share that it reads at its own turn"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch on the hook-write trace; control MoveRevOnly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hook_replace_and_read_ordered() {
    let world = Arc::new(MemCells::default());
    let quorum = slot(b"quorum");
    install_quorum(&world, &quorum);
    deposit(&world, &compute_wallet_owner(), 1);
    let hook = RhoString::create_par("an installed rev hook".to_string());
    let calls = [
        Call::wallet("replaceHook", hook.clone(), b"replace hook").sealed(quorum),
        Call::wallet(
            "spendCompute",
            new_etuple_par(vec![name(b"a"), number(1)]),
            b"spend compute",
        )
        .sealed(process_owner(&hook)),
    ];
    let plays = both_ways(&world, &calls, "hook write").await;
    assert_eq!(
        flags(&plays[0]),
        [Some(true), Some(true)],
        "after the replacement the seal of the installed hook spends"
    );
    assert_eq!(
        flags(&plays[1]),
        [Some(true), Some(false)],
        "before the replacement the noop hook refuses the seal"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// CloseOutcomesMatch on the stack-payment trace: the mint deposit and the stack payment's
/// balance read, spend and deposit take turns (R3-7 (c)); control MoveRevOnly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stack_payment_in_the_close_takes_turns() {
    let world = Arc::new(MemCells::default());
    let kind = kind_of(b"the kind of the stack-payment trace");
    let calls = [
        Call::mint(&kind, slot(b"q"), 1, b"mint to q"),
        Call::stack(
            &kind,
            slot(b"q"),
            vec![(slot(b"r"), rev(1))],
            b"stack payment from q",
        ),
    ];
    let plays = both_ways(&world, &calls, "stack payment").await;
    assert!(
        plays[0].replies.iter().all(Result::is_ok),
        "after the mint, q pays r"
    );
    assert!(
        plays[1].replies[0].is_ok() && plays[1].replies[1].is_err(),
        "before the mint, q cannot pay r"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18, 19 and 26; step 5, close order): F9
/// with C3, ChargeOrderFree on traces q7 and both ways; controls DryRunTakesTurns and
/// LiveCellCharge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dry_run_takes_no_turn() {
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"b"), 1);
    deposit(&world, &slot(b"b"), 1);
    let calls = [
        transfer(b"b", b"a", 1, b"q7 t1"),
        transfer(b"b", b"a", 2, b"q7 t2"),
    ];
    let play_meter = TestMeter::on_pre_state(world.fork());
    let played = play(&world, &calls, &[0, 1], Arc::clone(&play_meter)).await;
    assert_eq!(
        played.outcome,
        Ok(()),
        "the dry runs take stripes with no step and break no invariant"
    );
    assert_eq!(
        played.entries,
        ordered(vec![
            (channel(&slot(b"b")), vec![
                step_id(b"q7 t1", 0),
                step_id(b"q7 t2", 0)
            ]),
            (channel(&slot(b"a")), vec![step_id(b"q7 t1", 1)]),
        ]),
        "the order holds the steps of the drivers and none of the dry runs"
    );
    let replay_meter = TestMeter::on_pre_state(world.fork());
    let replayed = replay(
        &world,
        &calls,
        &played.entries,
        &[0],
        Arc::clone(&replay_meter),
    )
    .await;
    assert_replayed(&played, &replayed, "metered q7");
    assert_eq!(replay_meter.charges(), play_meter.charges());
    let world = Arc::new(MemCells::default());
    deposit(&world, &slot(b"a"), 1);
    deposit(&world, &slot(b"b"), 2);
    let calls = [
        transfer(b"a", b"b", 1, b"both ways t1"),
        transfer(b"b", b"a", 1, b"both ways t2"),
    ];
    let mut charged = Vec::with_capacity(2);
    for order in [[0usize, 1], [1, 0]] {
        let meter = TestMeter::on_pre_state(world.fork());
        let played = play(&world, &calls, &order, Arc::clone(&meter)).await;
        assert_eq!(played.outcome, Ok(()));
        charged.push(meter.charges());
    }
    assert_eq!(charged[0].len(), 2, "each move pays one charge");
    assert_eq!(
        charged[0], charged[1],
        "each charge is the dry run on the close's pre-state, in either order"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): R3-7 (b),
/// the stripes with no step that controls CloseOrderDropped, SourceWalletOnly and MoveRevOnly
/// take. In the close, a wallet, funders or hook stripe taken with a close handle and no step is
/// an invariant violation, in play and in replay. Outside the close and under the dry-run
/// marker, a stripe takes no turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stripe_without_a_call_context_in_the_close_is_an_invariant_error() {
    let cells = Arc::new(MemCells::default());
    deposit(&cells, &slot(b"wallet"), 10);
    let process = process_owner(&RhoString::create_par("a funded process".to_string()));
    let stacks = RevStacks::new(cells.clone());
    let uncovered = || -> Vec<Result<(), RevStackError>> {
        vec![
            stacks.balance(&slot(b"wallet")).map(|_| ()),
            funders::share(cells.as_ref(), &process, &slot(b"funder")).map(|_| ()),
            rev_hook(cells.as_ref()).map(|_| ()),
        ]
    };
    assert!(
        uncovered().iter().all(Result::is_ok),
        "with no close handle, a stripe takes no turn"
    );
    let violation = "the close order is violated: a stripe taken with a close handle and no step";
    let order = Arc::new(CloseOrder::new());
    let turns = Arc::new(CloseTurns::from_entries(&[]).expect("an empty close order decodes"));
    for handle in [
        CloseHandle::Play(Arc::clone(&order)),
        CloseHandle::Replay(Arc::clone(&turns)),
    ] {
        let call = CloseCall::new(b"uncovered".to_vec(), handle);
        let (broken, marked) = in_close_call(Some(call), async {
            (
                uncovered(),
                turn_free(|| stacks.balance(&slot(b"wallet")).is_ok()),
            )
        })
        .await;
        assert_eq!(
            broken,
            vec![Err(RevStackError::Store(violation.to_string())); 3],
            "each stripe with no step fails"
        );
        assert!(marked, "under the dry-run marker a stripe takes no turn");
    }
    let expected = Err(CloseOrderError::Violation(
        "a stripe taken with a close handle and no step".to_string(),
    ));
    assert_eq!(order.outcome(), expected, "play reports the violation");
    assert!(order.entries().is_empty(), "play records no step");
    assert_eq!(turns.outcome(), expected, "replay reports the violation");
    assert!(matches!(
        InterpreterError::from(CloseOrderError::Violation(String::new())),
        InterpreterError::BugFoundError(_)
    ));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): L4 and
/// CloseOutcomesMatch for the ids of model 6.4, which abstract H(random state, index). Step
/// indices are varints: a stack payment with 150 payees takes 301 steps and replays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn step_index_beyond_255() {
    let state = b"a stack payment with 150 payees";
    let ids: Vec<[u8; 32]> = (0..301u64).map(|index| step_id(state, index)).collect();
    let distinct: BTreeSet<[u8; 32]> = ids.iter().copied().collect();
    assert_eq!(
        distinct.len(),
        ids.len(),
        "every index below 301 names its own step"
    );
    assert_ne!(step_id(state, 255), step_id(state, 256));
    assert_ne!(step_id(state, 1), step_id(state, 257));
    assert_ne!(step_id(b"ab", 0x63), step_id(b"a", 0x6263));
    let world = Arc::new(MemCells::default());
    let writer = slot(b"writer");
    deposit(&world, &writer, 1000);
    let payees: Vec<(WalletOwner, RevAmount)> = (0..150u16)
        .map(|index| (slot(&index.to_be_bytes()), rev(1)))
        .collect();
    let calls = [Call::stack(
        &TokenKind::rev(),
        writer.clone(),
        payees.clone(),
        state,
    )];
    let played = play(&world, &calls, &[0], TestMeter::unmetered()).await;
    let lists: BTreeMap<Vec<u8>, Vec<Vec<u8>>> = played
        .entries
        .iter()
        .map(|entry| (entry.channel.clone(), entry.steps.clone()))
        .collect();
    let mut writer_steps = Vec::with_capacity(151);
    writer_steps.push(step_id(state, 0).to_vec());
    writer_steps.extend((0..150u64).map(|payee| step_id(state, 2 * payee + 1).to_vec()));
    assert_eq!(
        lists.get(&channel(&writer)),
        Some(&writer_steps),
        "the writer's list holds the balance read and the 150 spends"
    );
    for (index, (payee, _)) in (0u64..).zip(&payees) {
        assert_eq!(
            lists.get(&channel(payee)),
            Some(&vec![step_id(state, 2 * index + 2).to_vec()]),
            "the list of payee {index} holds its deposit"
        );
    }
    let replayed = replay(&world, &calls, &played.entries, &[], TestMeter::unmetered()).await;
    assert_replayed(&played, &replayed, "a stack payment with 150 payees");
}

#[derive(Clone, PartialEq, ::prost::Message)]
struct CloseOrderField {
    #[prost(message, repeated, tag = "23")]
    close_order: Vec<CloseChannelOrder>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): open
/// question 13 and R3-9, the records of ForgedOrderRejected, whose lists model 6.4 does not
/// bound. The decoder sets no count bound: 2,000 channels and a list of 70,000 steps decode,
/// bounded only by the bytes of the message.
#[test]
fn close_order_decodes_any_count_within_the_message_size() {
    let channels: BTreeSet<[u8; 32]> = (0..2_000u64)
        .map(|index| step_id(b"channel", index))
        .collect();
    let mut entries: Vec<CloseChannelOrder> = channels
        .iter()
        .map(|channel| CloseChannelOrder {
            channel: channel.to_vec(),
            steps: vec![step_id(b"step", 0).to_vec()],
        })
        .collect();
    entries[0].steps = (0..70_000u64)
        .map(|index| step_id(b"long list", index).to_vec())
        .collect();
    let record = CloseOrderField {
        close_order: entries,
    };
    let bytes = record.encode_to_vec();
    assert!(
        bytes.len() > 70_000 * 32,
        "the message holds every id of the long list"
    );
    let decoded = CloseOrderField::decode(bytes.as_slice()).expect("the record decodes");
    assert_eq!(decoded, record);
    let turns = CloseTurns::from_entries(&decoded.close_order).expect("no count bound applies");
    assert_eq!(
        turns.outcome(),
        Err(CloseOrderError::Unconsumed(hex::encode(
            &decoded.close_order[0].channel
        ))),
        "the decoded turns wait for their steps"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
/// ForgedOrderRejected for malformed records: the decoder of tag 23 requires strictly
/// ascending channels, non-empty lists and 32-byte ids.
#[test]
fn close_order_decoder_rejects_unsorted_channels_or_empty_lists() {
    let id = step_id(b"call", 0);
    assert!(CloseTurns::from_entries(&[entry(1, &[id]), entry(2, &[id])]).is_ok());
    assert_eq!(
        CloseTurns::from_entries(&[entry(2, &[id]), entry(1, &[id])]).err(),
        Some(CloseOrderError::UnsortedChannels)
    );
    assert_eq!(
        CloseTurns::from_entries(&[entry(1, &[id]), entry(1, &[id])]).err(),
        Some(CloseOrderError::UnsortedChannels)
    );
    assert_eq!(
        CloseTurns::from_entries(&[entry(1, &[])]).err(),
        Some(CloseOrderError::EmptyList)
    );
    let short = CloseChannelOrder {
        channel: vec![1; 31],
        steps: vec![id.to_vec()],
    };
    assert_eq!(
        CloseTurns::from_entries(&[short]).err(),
        Some(CloseOrderError::IdLength(31))
    );
    let long_step = CloseChannelOrder {
        channel: vec![1; 32],
        steps: vec![vec![0; 33]],
    };
    assert_eq!(
        CloseTurns::from_entries(&[long_step]).err(),
        Some(CloseOrderError::IdLength(33))
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7;
/// case-2 record C2-7, request R-CO-5): a mint in the close pays the stored bytes of its deposits
/// through the reducer's close branch (`mint_in_close_metered`), which decides the charge by the
/// mint's dry run on the close's pre-state. MeteredWriteIsPaid (model 6.5): the metered mint
/// writes, and its one charge is paid and holds exactly the datums that the mint wrote.
/// ChannelBytesPaid (model 6.5): on every channel, the bytes after the close are at most the bytes
/// at the close's pre-state plus the bytes paid on that channel. Controls: an owner who cannot pay
/// fails the mint, which writes nothing and pays nothing (C2-7, R8); an unmetered close charges
/// nothing and writes as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_mint_pays_its_stored_bytes() {
    async fn close_mint(
        world: &MemCells,
        kind: &TokenKind,
        payee: &WalletOwner,
        meter: &TestMeter,
    ) -> Run {
        let cells = world.fork();
        let close = Arc::new(CloseOrder::new());
        let holds = TestHolds::play(&close);
        let holds: &dyn CloseHolds = &holds;
        let context = CloseCall::for_close(Some(holds), || b"a close mint".to_vec());
        let refused = |reason: String| {
            InterpreterError::ReduceError(format!(
                "a token stack of a kind cannot be minted: {reason}"
            ))
        };
        let store: Arc<dyn CellStore> = cells.clone();
        let wallets = RevStacks::new(Arc::clone(&store)).of_kind(kind);
        let minted =
            JournalEntry::mint(kind.clone(), payee.clone(), rev(5)).expect("a test mint entry");
        let reply = in_close_call(
            context,
            crate::rust::interpreter::reduce::mint_in_close_metered(
                &wallets,
                &store,
                vec![minted],
                false,
                &refused,
                meter,
            ),
        )
        .await
        .map(|()| Some(Par::default()));
        Run {
            replies: vec![reply],
            entries: close.entries(),
            state: cells.state(),
            outcome: close.outcome(),
        }
    }
    fn added(pre: &CellState, post: &CellState) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut added = Vec::new();
        for (channel, data) in post {
            let mut before: Vec<Vec<u8>> = pre
                .get(channel)
                .map(|data| data.iter().map(|datum| datum.a.encode_to_vec()).collect())
                .unwrap_or_default();
            for datum in data {
                let bytes = datum.a.encode_to_vec();
                match before.iter().position(|old| *old == bytes) {
                    Some(index) => {
                        before.swap_remove(index);
                    }
                    None => added.push((channel.clone(), bytes)),
                }
            }
        }
        added.sort();
        added
    }
    fn paid(meter: &TestMeter) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut paid: Vec<(Vec<u8>, Vec<u8>)> = lock(&meter.paid)
            .iter()
            .flatten()
            .map(|(channel, datum)| (channel.encode_to_vec(), datum.a.encode_to_vec()))
            .collect();
        paid.sort();
        paid
    }

    let world = Arc::new(MemCells::default());
    let kind = kind_of(b"the kind of a close mint");
    let payee = slot(b"the payee of a close mint");

    let meter = TestMeter::on_pre_state(world.fork());
    let played = close_mint(&world, &kind, &payee, &meter).await;
    assert_eq!(played.outcome, Ok(()), "the close keeps its invariants");
    assert_eq!(
        played.replies,
        vec![Ok(Some(Par::default()))],
        "the mint succeeds"
    );
    let written = added(&world.state(), &played.state);
    assert_eq!(written.len(), 1, "the mint writes one cell");
    assert_eq!(lock(&meter.charges).len(), 1, "the mint is charged once");
    assert_eq!(
        paid(&meter),
        written,
        "MeteredWriteIsPaid: the paid charge holds exactly the datums that the mint wrote"
    );
    assert_channel_bytes_paid(&world.state(), &played, &meter, "a close mint");

    let refusing = TestMeter::refusing(world.fork());
    let refused = close_mint(&world, &kind, &payee, &refusing).await;
    assert!(
        matches!(&refused.replies[0], Err(InterpreterError::ReduceError(message))
            if message.contains("the owner cannot pay the stored bytes of this move")),
        "an owner who cannot pay fails the mint: {:?}",
        refused.replies[0]
    );
    assert_eq!(
        refused.state,
        world.state(),
        "a refused mint writes nothing"
    );
    assert!(paid(&refusing).is_empty(), "a refused mint pays nothing");
    assert_channel_bytes_paid(&world.state(), &refused, &refusing, "a refused close mint");

    let unmetered = TestMeter::unmetered();
    let free = close_mint(&world, &kind, &payee, &unmetered).await;
    assert_eq!(
        free.replies,
        vec![Ok(Some(Par::default()))],
        "an unmetered mint succeeds"
    );
    assert_eq!(
        free.state, played.state,
        "an unmetered mint writes what a metered one writes"
    );
    assert!(
        lock(&unmetered.charges).is_empty(),
        "an unmetered close charges nothing"
    );
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
/// case-2 record C2-7, request R-CO-5): a stack payment in the close pays the stored bytes of the
/// datums that it writes through the reducer's close branch (`pay_stacks_in_close_metered`), which
/// decides the charge by the payment's dry run on the close's pre-state. MeteredWriteIsPaid (model
/// 6.5): the metered payment writes, and its one charge is paid and holds exactly the datums that
/// the payment wrote: the writer's change cell and the payee's cell, not the spent cell.
/// ChannelBytesPaid (model 6.5): on every channel, the bytes after the close are at most the bytes
/// at the close's pre-state plus the bytes paid on that channel. Controls: an owner who cannot pay
/// fails the payment, which writes nothing and pays nothing (C2-7, R8); a payment that its dry run
/// on the close's pre-state refuses is refused at once and charges nothing (C2-1, Rule A).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stack_payment_pays_its_stored_bytes_in_the_close() {
    async fn close_payment(
        world: &MemCells,
        writer: &WalletOwner,
        payee: &WalletOwner,
        amount: RevAmount,
        meter: &TestMeter,
    ) -> Run {
        let cells = world.fork();
        let close = Arc::new(CloseOrder::new());
        let holds = TestHolds::play(&close);
        let holds: &dyn CloseHolds = &holds;
        let context = CloseCall::for_close(Some(holds), || b"a close stack payment".to_vec());
        let refused = |reason: String| {
            InterpreterError::ReduceError(format!("a token stack cannot be paid: {reason}"))
        };
        let store: Arc<dyn CellStore> = cells.clone();
        let wallets = RevStacks::new(Arc::clone(&store)).of_kind(&TokenKind::rev());
        let reply = in_close_call(
            context,
            crate::rust::interpreter::reduce::pay_stacks_in_close_metered(
                &wallets,
                &store,
                writer,
                RevAmount::ZERO,
                amount,
                vec![(payee.clone(), amount)],
                &refused,
                meter,
            ),
        )
        .await
        .map(|()| Some(Par::default()));
        Run {
            replies: vec![reply],
            entries: close.entries(),
            state: cells.state(),
            outcome: close.outcome(),
        }
    }
    fn added(pre: &CellState, post: &CellState) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut added = Vec::new();
        for (channel, data) in post {
            let mut before: Vec<Vec<u8>> = pre
                .get(channel)
                .map(|data| data.iter().map(|datum| datum.a.encode_to_vec()).collect())
                .unwrap_or_default();
            for datum in data {
                let bytes = datum.a.encode_to_vec();
                match before.iter().position(|old| *old == bytes) {
                    Some(index) => {
                        before.swap_remove(index);
                    }
                    None => added.push((channel.clone(), bytes)),
                }
            }
        }
        added.sort();
        added
    }
    fn paid(meter: &TestMeter) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut paid: Vec<(Vec<u8>, Vec<u8>)> = lock(&meter.paid)
            .iter()
            .flatten()
            .map(|(channel, datum)| (channel.encode_to_vec(), datum.a.encode_to_vec()))
            .collect();
        paid.sort();
        paid
    }

    let world = Arc::new(MemCells::default());
    let writer = slot(b"the writer of a close stack payment");
    let payee = slot(b"the payee of a close stack payment");
    deposit(&world, &writer, 10);

    let meter = TestMeter::on_pre_state(world.fork());
    let played = close_payment(&world, &writer, &payee, rev(3), &meter).await;
    assert_eq!(played.outcome, Ok(()), "the close keeps its invariants");
    assert_eq!(
        played.replies,
        vec![Ok(Some(Par::default()))],
        "the payment succeeds"
    );
    let written = added(&world.state(), &played.state);
    assert_eq!(
        written.len(),
        2,
        "the payment writes the writer's change cell and the payee's cell"
    );
    assert_eq!(lock(&meter.charges).len(), 1, "the payment is charged once");
    assert_eq!(
        paid(&meter),
        written,
        "MeteredWriteIsPaid: the paid charge holds exactly the datums that the payment wrote"
    );
    assert_channel_bytes_paid(&world.state(), &played, &meter, "a close stack payment");

    let refusing = TestMeter::refusing(world.fork());
    let refused = close_payment(&world, &writer, &payee, rev(3), &refusing).await;
    assert!(
        matches!(&refused.replies[0], Err(InterpreterError::ReduceError(message))
            if message.contains("the owner cannot pay the stored bytes of this move")),
        "an owner who cannot pay fails the payment: {:?}",
        refused.replies[0]
    );
    assert_eq!(
        refused.state,
        world.state(),
        "a refused payment writes nothing"
    );
    assert!(paid(&refusing).is_empty(), "a refused payment pays nothing");
    assert_channel_bytes_paid(
        &world.state(),
        &refused,
        &refusing,
        "a refused close stack payment",
    );

    let overdraw = TestMeter::on_pre_state(world.fork());
    let overdrawn = close_payment(&world, &writer, &payee, rev(11), &overdraw).await;
    assert!(
        matches!(&overdrawn.replies[0], Err(InterpreterError::ReduceError(message))
            if message.contains("the stack needs 11")),
        "a payment above the pre-state balance is refused by its dry run: {:?}",
        overdrawn.replies[0]
    );
    assert_eq!(
        overdrawn.state,
        world.state(),
        "a payment refused by its dry run writes nothing"
    );
    assert!(
        lock(&overdraw.charges).is_empty(),
        "a payment refused by its dry run charges nothing"
    );
}
