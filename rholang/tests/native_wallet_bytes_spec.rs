//! Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
//! F6): the stored bytes of the native REV moves at their handler (S1a N1-N3, F6, F9). Each test
//! runs the metered handler of `rho:rev:wallet` on an in-memory cell store that counts its writes,
//! with a meter that records the written datums of each charge. The tests that need a metered
//! runtime (T1, T3, T5, T6, T9, T11 and the F6 replay tests) are crate unit tests beside the replay
//! of the REV natives (rev_cells/native_wallet_bytes.rs), because their runtime fixtures are
//! private to the crate.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, ListParWithRandom, Par};
use models::rust::utils::{new_etuple_par, new_gint_par, new_gstring_par};
use proptest::prelude::*;
use prost::Message;
use rholang::rust::interpreter::accounting::byte_accounting::produce_introduction_charge;
use rholang::rust::interpreter::accounting::rev_stack::cell::{make_cell, stored_amount};
use rholang::rust::interpreter::accounting::rev_stack::funders::shares;
use rholang::rust::interpreter::accounting::rev_stack::journal::{entries, open_journal};
use rholang::rust::interpreter::accounting::rev_stack::native::handle_metered;
use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
use rholang::rust::interpreter::accounting::rev_stack::store_meter::{
    refused_reply, CellView, LiveCells, NativeStoreMeter, StoreCharge, WrittenDatum,
};
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_of, CellStore, RevAmount, RevStackError, RevStacks, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoByteArray, RhoString, RhoTuple2};
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::internal::Datum;

const PAYER: [u8; 65] = [4; 65];
const PAYEE: [u8; 65] = [5; 65];
const OTHER: [u8; 65] = [6; 65];
const BLOCK_NUMBER: i64 = 7;

type Data = HashMap<Par, Vec<Datum<ListParWithRandom>>>;

#[derive(Default)]
struct Cells {
    data: Data,
    puts: Vec<WrittenDatum>,
    removed: Vec<WrittenDatum>,
}

/// An in-memory cell store with the semantics of the hot store (a put prepends; a removal is
/// bounds-checked) that keeps its puts and its removed datums in order.
#[derive(Default)]
struct CountingCells(Mutex<Cells>);

impl CountingCells {
    fn cells(&self) -> std::sync::MutexGuard<'_, Cells> { self.0.lock().expect("cells lock") }

    fn snapshot(&self) -> Arc<dyn CellView> { Arc::new(Snapshot(self.cells().data.clone())) }

    fn clear_log(&self) {
        let mut cells = self.cells();
        cells.puts.clear();
        cells.removed.clear();
    }

    fn log(&self) -> (Vec<WrittenDatum>, Vec<WrittenDatum>) {
        let cells = self.cells();
        (cells.puts.clone(), cells.removed.clone())
    }

    /// The puts that change content: each put less one byte-identical removed datum of the same
    /// channel, as the counting store saw them.
    fn content_puts(&self) -> Vec<WrittenDatum> {
        let (puts, removed) = self.log();
        let mut left = removed;
        let mut changed = Vec::with_capacity(puts.len());
        for put in puts {
            match left.iter().position(|datum| *datum == put) {
                Some(position) => {
                    left.swap_remove(position);
                }
                None => changed.push(put),
            }
        }
        changed
    }

    /// The encoded bytes of the data on `channel`.
    fn bytes(&self, channel: &Par) -> usize {
        self.get_data(channel)
            .iter()
            .map(|datum| datum.a.encoded_len())
            .sum()
    }
}

impl CellStore for CountingCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.cells().data.get(channel).cloned().unwrap_or_default()
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        let mut cells = self.cells();
        cells.puts.push((channel.clone(), datum.clone()));
        cells
            .data
            .entry(channel.clone())
            .or_default()
            .insert(0, datum);
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        let mut cells = self.cells();
        let Cells { data, removed, .. } = &mut *cells;
        let stored = data.entry(channel.clone()).or_default();
        let position = usize::try_from(index)
            .ok()
            .filter(|position| *position < stored.len())
            .ok_or_else(|| {
                RevStackError::Store(format!(
                    "Index {} out of bounds when removing datum (len={})",
                    index,
                    stored.len()
                ))
            })?;
        removed.push((channel.clone(), stored.remove(position)));
        Ok(())
    }
}

/// A frozen copy of a store's data: the pre-state of a close.
struct Snapshot(Data);

impl CellView for Snapshot {
    fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.0.get(channel).cloned().unwrap_or_default()
    }
}

/// A meter that records the written datums of each charge and pays or refuses them.
struct RecordingMeter {
    pre_state: Option<Arc<dyn CellView>>,
    charge: StoreCharge,
    charges: Mutex<Vec<Vec<WrittenDatum>>>,
}

impl RecordingMeter {
    fn new(pre_state: Arc<dyn CellView>, charge: StoreCharge) -> Self {
        Self {
            pre_state: Some(pre_state),
            charge,
            charges: Mutex::new(Vec::new()),
        }
    }

    fn charges(&self) -> Vec<Vec<WrittenDatum>> { self.charges.lock().expect("meter lock").clone() }
}

#[async_trait]
impl NativeStoreMeter for RecordingMeter {
    fn metered(&self) -> bool { true }

    fn pre_state(&self) -> Option<Arc<dyn CellView>> { self.pre_state.clone() }

    async fn store_charge(
        &self,
        written: &[WrittenDatum],
    ) -> Result<StoreCharge, InterpreterError> {
        self.charges
            .lock()
            .expect("meter lock")
            .push(written.to_vec());
        Ok(self.charge)
    }
}

fn owner(key: &[u8; 65]) -> WalletOwner {
    WalletOwner::from_deployer_id(key).expect("a key names a wallet")
}

fn channel(owner: &WalletOwner) -> Par { wallet_channel_of(owner, &TokenKind::rev()) }

fn deployer(key: &[u8; 65]) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }])
}

fn address(key: &[u8; 65]) -> Par {
    let address = VaultAddress::from_deployer_id(key.to_vec())
        .expect("a key names an address")
        .to_base58();
    new_gstring_par(address, Vec::new(), false)
}

fn amount(value: u64) -> Par {
    new_gint_par(
        i64::try_from(value).expect("a test amount fits an Int"),
        Vec::new(),
        false,
    )
}

fn transfer(from: &[u8; 65], to: &[u8; 65], value: u64) -> Par {
    new_etuple_par(vec![deployer(from), address(to), amount(value)])
}

fn fund(from: &[u8; 65], process: &Par, value: u64) -> Par {
    new_etuple_par(vec![deployer(from), process.clone(), amount(value)])
}

/// The cell of `value` on the wallet of `owner`, as `make_cell` builds it.
fn cell(owner: &WalletOwner, value: u64) -> WrittenDatum {
    let channel = channel(owner);
    let datum =
        make_cell(&channel, RevAmount::from_u64(value)).expect("a positive amount makes a cell");
    (channel, datum)
}

fn success() -> Par { RhoTuple2::create_par((RhoBoolean::create_par(true), Par::default())) }

fn failure(message: &str) -> Par {
    RhoTuple2::create_par((
        RhoBoolean::create_par(false),
        RhoString::create_par(message.to_owned()),
    ))
}

/// A store whose wallets hold one cell for each deposit, with an empty write log.
fn funded(deposits: &[(WalletOwner, u64)]) -> Arc<CountingCells> {
    let store = Arc::new(CountingCells::default());
    let stacks = RevStacks::new(store.clone());
    for (owner, value) in deposits {
        stacks
            .deposit(owner, RevAmount::from_u64(*value))
            .expect("a deposit");
    }
    store.clear_log();
    store
}

async fn call(
    store: &Arc<CountingCells>,
    meter: &RecordingMeter,
    command: &str,
    argument: &Par,
    signers: &[WalletOwner],
) -> Par {
    let cells: Arc<dyn CellStore> = store.clone();
    handle_metered(
        Some(cells),
        meter,
        command,
        argument,
        signers,
        None,
        BLOCK_NUMBER,
        None,
    )
    .await
    .expect("the call returns a reply")
    .expect("the command is a wallet command")
}

/// One journal-closed move with the journal closed and the store's state as the pre-state of its
/// close (F9). Returns the reply and the datums that the move paid for.
async fn close_move(
    store: &Arc<CountingCells>,
    command: &str,
    argument: &Par,
    signers: &[WalletOwner],
) -> (Par, Vec<WrittenDatum>) {
    let meter = RecordingMeter::new(store.snapshot(), StoreCharge::Paid);
    let reply = call(store, &meter, command, argument, signers).await;
    let mut charges = meter.charges();
    assert!(charges.len() <= 1, "a move pays once");
    (reply, charges.pop().unwrap_or_default())
}

/// The produce-introduction bytes of `written` (byte_accounting.rs:121-130).
fn introduction_bytes(written: &[WrittenDatum]) -> u64 {
    written
        .iter()
        .map(|(channel, datum)| {
            produce_introduction_charge(channel, &datum.a)
                .expect("a cell measures")
                .introduction_bytes
        })
        .sum()
}

/// The funder and the share of a funder record.
fn funder_record(datum: &Datum<ListParWithRandom>) -> Option<(WalletOwner, RevAmount)> {
    let [par] = datum.a.pars.as_slice() else {
        return None;
    };
    let (funder, share) = RhoTuple2::unapply(par)?;
    let funder = WalletOwner::from_canonical_bytes(&RhoByteArray::unapply(&funder)?)?;
    Some((funder, stored_amount(&share)?))
}

/// S1a N1, T2 (NativeCellStorage `StoredBytesPaid` part 1; Rocq
/// `native_charge_is_canonical_introduction`): with the journal closed, a transfer pays for
/// exactly the datums whose content it puts, as a counting store sees them. They are the payer's
/// remainder cell and the payee's deposit cell, as `make_cell` builds them.
#[tokio::test]
async fn a_direct_transfer_charges_exactly_the_datums_it_adds() {
    let (payer, payee) = (owner(&PAYER), owner(&PAYEE));
    let store = funded(&[(payer.clone(), 1000)]);
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::cloned_ref_to_slice_refs):
    // the signer slice borrows the owner. It was:
    // let (reply, charged) = close_move(&store, "transfer", &transfer(&PAYER, &PAYEE, 700), &[
    //     payer.clone()
    // ])
    // .await;
    let (reply, charged) = close_move(
        &store,
        "transfer",
        &transfer(&PAYER, &PAYEE, 700),
        std::slice::from_ref(&payer),
    )
    .await;
    assert_eq!(reply, success());
    assert_eq!(charged, store.content_puts());
    assert_eq!(charged, vec![cell(&payer, 300), cell(&payee, 700)]);
    let (_, removed) = store.log();
    assert_eq!(removed, vec![cell(&payer, 1000)]);
}

/// S1a N1, T4 (NativeCellStorage `NoRemovalCredit`; Rocq `rewrites_and_combines_credit_nothing`):
/// spends on a three-cell wallet and a settlement combine remove cells, so the stored bytes of a
/// wallet fall, but no removal credits a charge: the paid total never decreases, and each move
/// pays exactly the introduction bytes of the cells that it adds.
#[tokio::test]
async fn removals_rewrites_and_combines_credit_nothing() {
    let (payer, payee) = (owner(&PAYER), owner(&PAYEE));
    let store = funded(&[
        (payer.clone(), 100),
        (payer.clone(), 200),
        (payer.clone(), 300),
    ]);
    let mut paid = Vec::with_capacity(4);
    paid.push(0);

    let before = store.bytes(&channel(&payer));
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::cloned_ref_to_slice_refs):
    // the signer slice borrows the owner. It was:
    // let (reply, charged) = close_move(&store, "transfer", &transfer(&PAYER, &PAYEE, 50), &[
    //     payer.clone()
    // ])
    // .await;
    let (reply, charged) = close_move(
        &store,
        "transfer",
        &transfer(&PAYER, &PAYEE, 50),
        std::slice::from_ref(&payer),
    )
    .await;
    assert_eq!(reply, success());
    assert_eq!(charged, vec![cell(&payer, 550), cell(&payee, 50)]);
    let (_, removed) = store.log();
    assert_eq!(removed.len(), 3);
    assert!(store.bytes(&channel(&payer)) < before);
    paid.push(paid[paid.len() - 1] + introduction_bytes(&charged));

    store.clear_log();
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::cloned_ref_to_slice_refs):
    // the signer slice borrows the owner. It was:
    // let (reply, charged) = close_move(&store, "transfer", &transfer(&PAYER, &PAYEE, 550), &[
    //     payer.clone()
    // ])
    // .await;
    let (reply, charged) = close_move(
        &store,
        "transfer",
        &transfer(&PAYER, &PAYEE, 550),
        std::slice::from_ref(&payer),
    )
    .await;
    assert_eq!(reply, success());
    assert_eq!(charged, vec![cell(&payee, 550)]);
    assert_eq!(store.bytes(&channel(&payer)), 0);
    paid.push(paid[paid.len() - 1] + introduction_bytes(&charged));

    let before = store.bytes(&channel(&payee));
    let stacks = RevStacks::new(store.clone());
    assert_eq!(
        stacks.combine(&payee).expect("the settlement combine"),
        RevAmount::from_u64(600)
    );
    assert!(store.bytes(&channel(&payee)) < before);
    paid.push(paid[paid.len() - 1]);

    assert!(paid.windows(2).all(|pair| pair[0] <= pair[1]), "{paid:?}");
    assert_eq!(
        paid[paid.len() - 1],
        introduction_bytes(&[cell(&payer, 550), cell(&payee, 50), cell(&payee, 550)])
    );
}

/// S1a N1 and Q1 (NativeCellStorage `ChargeIsWrittenContent`; control `RePutCharged`): a fund
/// that changes a funder's share pays for the changed record. The ledger write removes every
/// record of the process and puts back the others unchanged (funders.rs:67-107), and these
/// byte-identical re-puts pay nothing.
#[tokio::test]
async fn a_changed_funder_share_is_charged_and_an_identical_re_put_is_not() {
    let (first, second) = (owner(&PAYER), owner(&OTHER));
    let process = new_gstring_par("a funded process".to_owned(), Vec::new(), false);
    let wallet = process_owner(&process);
    let store = funded(&[(first.clone(), 1000), (second.clone(), 1000)]);
    let (reply, _) = close_move(
        &store,
        "fund",
        &fund(&PAYER, &process, 10),
        // Changed by the ca-canary merge of 2026-11-30 (gate G2,
        // clippy::cloned_ref_to_slice_refs): the signer slice borrows the owner. It was:
        // &[first.clone()],
        std::slice::from_ref(&first),
    )
    .await;
    assert_eq!(reply, success());
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::cloned_ref_to_slice_refs):
    // the signer slice borrows the owner. It was:
    // let (reply, _) = close_move(&store, "fund", &fund(&OTHER, &process, 20), &[
    //     second.clone()
    // ])
    // .await;
    let (reply, _) = close_move(
        &store,
        "fund",
        &fund(&OTHER, &process, 20),
        std::slice::from_ref(&second),
    )
    .await;
    assert_eq!(reply, success());
    let mut expected = vec![
        (first.clone(), RevAmount::from_u64(10)),
        (second.clone(), RevAmount::from_u64(20)),
    ];
    expected.sort_by_cached_key(|(funder, _)| funder.canonical_bytes());
    assert_eq!(
        shares(store.as_ref(), &wallet).expect("the shares read"),
        expected
    );

    store.clear_log();
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::cloned_ref_to_slice_refs):
    // the signer slice borrows the owner. It was:
    // let (reply, charged) =
    //     close_move(&store, "fund", &fund(&PAYER, &process, 5), &[first.clone()]).await;
    let (reply, charged) = close_move(
        &store,
        "fund",
        &fund(&PAYER, &process, 5),
        std::slice::from_ref(&first),
    )
    .await;
    assert_eq!(reply, success());
    assert_eq!(charged.len(), 3, "{charged:?}");
    assert_eq!(charged[0], cell(&first, 985));
    assert_eq!(charged[1], cell(&wallet, 5));
    assert_eq!(
        funder_record(&charged[2].1),
        Some((first.clone(), RevAmount::from_u64(15)))
    );
    assert_eq!(charged, store.content_puts());

    let (puts, removed) = store.log();
    let unchanged = puts
        .iter()
        .find(|(_, datum)| funder_record(datum) == Some((second.clone(), RevAmount::from_u64(20))))
        .expect("the ledger write puts back the unchanged share");
    assert!(removed.contains(unchanged));
    assert!(!charged.contains(unchanged));
}

/// S1a N3, T8 (NativeCellStorage `StoredBytesPaid`): a move that the wallet refuses for lack of
/// funds pays nothing and writes nothing, with the journal closed and with it open: the meter
/// sees no charge, the journal has no entry and no cell changes.
#[tokio::test]
async fn a_refused_move_charges_no_cell_bytes() {
    let payer = owner(&PAYER);
    for journal in [false, true] {
        let store = funded(&[(payer.clone(), 1000)]);
        if journal {
            open_journal(store.as_ref()).expect("the journal opens");
            store.clear_log();
        }
        let meter = RecordingMeter::new(store.snapshot(), StoreCharge::Paid);
        let reply = call(
            &store,
            &meter,
            "transfer",
            &transfer(&PAYER, &PAYEE, 2000),
            // Changed by the ca-canary merge of 2026-11-30 (gate G2,
            // clippy::cloned_ref_to_slice_refs): the signer slice borrows the owner. It was:
            // &[payer.clone()],
            std::slice::from_ref(&payer),
        )
        .await;
        assert_eq!(
            reply,
            failure("Insufficient funds"),
            "journal open: {journal}"
        );
        assert!(meter.charges().is_empty(), "journal open: {journal}");
        assert!(entries(store.as_ref())
            .expect("the journal reads")
            .is_empty());
        assert_eq!(store.log(), (Vec::new(), Vec::new()));
    }
}

/// F6 and S1a N3 (R8): when the owner of the call's region cannot pay the stored bytes of a move,
/// the meter refuses the charge, the move writes nothing, and the reply is the refusal. The
/// charge covers the move's written datums, and it comes before any write, with the journal
/// closed and with it open.
#[tokio::test]
async fn refused_native_store_charge_writes_nothing() {
    let (payer, payee) = (owner(&PAYER), owner(&PAYEE));
    for journal in [false, true] {
        let store = funded(&[(payer.clone(), 1000)]);
        if journal {
            open_journal(store.as_ref()).expect("the journal opens");
            store.clear_log();
        }
        let meter = RecordingMeter::new(store.snapshot(), StoreCharge::Refused);
        let reply = call(
            &store,
            &meter,
            "transfer",
            &transfer(&PAYER, &PAYEE, 700),
            // Changed by the ca-canary merge of 2026-11-30 (gate G2,
            // clippy::cloned_ref_to_slice_refs): the signer slice borrows the owner. It was:
            // &[payer.clone()],
            std::slice::from_ref(&payer),
        )
        .await;
        assert_eq!(reply, refused_reply(), "journal open: {journal}");
        assert_eq!(meter.charges(), vec![vec![
            cell(&payer, 300),
            cell(&payee, 700)
        ]]);
        assert!(entries(store.as_ref())
            .expect("the journal reads")
            .is_empty());
        assert_eq!(store.log(), (Vec::new(), Vec::new()));
        let stacks = RevStacks::new(store.clone());
        assert_eq!(
            stacks.balance(&payer).expect("a balance"),
            RevAmount::from_u64(1000)
        );
        assert_eq!(stacks.balance(&payee).expect("a balance"), RevAmount::ZERO);
    }
}

// Added by the ca-canary merge of 2026-11-30 (gate G2, clippy::type_complexity): the type of the
// view that `close_moves` gives the charge of each move.
type ChargeView = fn(&Arc<CountingCells>, &Arc<dyn CellView>) -> Arc<dyn CellView>;

/// Runs two journal-closed moves out of wallet a, of 1 and of 2, in `order`, after the pre-state
/// that lane K's one-owner probe uses: a holds the cells 2 and 2. `view` gives the state that the
/// charge of each move reads. Returns the charged datums of each amount and the final balances.
async fn close_moves(
    order: [u64; 2],
    // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::type_complexity): the
    // parameter names its type. It was:
    // view: fn(&Arc<CountingCells>, &Arc<dyn CellView>) -> Arc<dyn CellView>,
    view: ChargeView,
) -> (Vec<(u64, Vec<WrittenDatum>)>, [RevAmount; 2]) {
    let (from, to) = (owner(&PAYER), owner(&PAYEE));
    let store = funded(&[(from.clone(), 2), (from.clone(), 2)]);
    let close = store.snapshot();
    let mut charged = Vec::with_capacity(order.len());
    for value in order {
        let meter = RecordingMeter::new(view(&store, &close), StoreCharge::Paid);
        let reply = call(
            &store,
            &meter,
            "transfer",
            &transfer(&PAYER, &PAYEE, value),
            // Changed by the ca-canary merge of 2026-11-30 (gate G2,
            // clippy::cloned_ref_to_slice_refs): the signer slice borrows the owner. It was:
            // &[from.clone()],
            std::slice::from_ref(&from),
        )
        .await;
        assert_eq!(reply, success());
        let mut charges = meter.charges();
        assert_eq!(charges.len(), 1);
        charged.push((value, charges.pop().expect("one charge")));
    }
    charged.sort_by_key(|(value, _)| *value);
    let stacks = RevStacks::new(store.clone());
    (charged, [
        stacks.balance(&from).expect("a balance"),
        stacks.balance(&to).expect("a balance"),
    ])
}

fn close_pre_state(_: &Arc<CountingCells>, close: &Arc<dyn CellView>) -> Arc<dyn CellView> {
    Arc::clone(close)
}

fn read_state(store: &Arc<CountingCells>, _: &Arc<dyn CellView>) -> Arc<dyn CellView> {
    let cells: Arc<dyn CellStore> = store.clone();
    Arc::new(LiveCells(cells))
}

/// F9 (Rocq `close_charge_is_order_free`; TLA+ NativeCellStorage `ReplayMatchesPlay`, 2,971,448
/// states): with the journal closed, the charge of each close move is written(move) on the
/// pre-state of the close, for that move alone. Two close moves out of one wallet then pay for
/// the same datums in either order: the move of 1 pays for the remainder 3 and the deposit 1, and
/// the move of 2 only for the deposit 2, because its remainder 2 has the bytes of a removed cell.
#[tokio::test]
async fn close_moves_charge_the_same_in_either_order() {
    let (from, to) = (owner(&PAYER), owner(&PAYEE));
    let (forward, forward_balances) = close_moves([1, 2], close_pre_state).await;
    let (backward, backward_balances) = close_moves([2, 1], close_pre_state).await;
    assert_eq!(forward, backward);
    assert_eq!(forward, vec![
        (1, vec![cell(&from, 3), cell(&to, 1)]),
        (2, vec![cell(&to, 2)])
    ]);
    assert_eq!(forward_balances, backward_balances);
    assert_eq!(forward_balances, [
        RevAmount::from_u64(1),
        RevAmount::from_u64(3)
    ]);
}

/// F9, negative control (Rocq `nc_read_state_overlay_draws_depend_on_order`; TLA+
/// `NativeCellStorageReadStateOverlayUnsafe`): with the rule that F9 replaces, the state that
/// each move reads, the same two close moves pay for different datums in the two orders, so a
/// replay that applies them in the other order would charge differently.
#[tokio::test]
async fn read_state_overlay_charges_depend_on_order() {
    let (forward, forward_balances) = close_moves([1, 2], read_state).await;
    let (backward, backward_balances) = close_moves([2, 1], read_state).await;
    assert_eq!(forward_balances, backward_balances);
    assert_ne!(forward, backward);
}

/// A token amount below 2^255 with a random number of leading zero bytes, so that the sum of two
/// of them is a token amount and the lengths of their encodings vary.
fn token_amount() -> impl Strategy<Value = RevAmount> {
    (0usize..=32, any::<[u8; 32]>()).prop_map(|(zeros, mut bytes)| {
        bytes[..zeros].fill(0);
        bytes[0] &= 0x7f;
        RevAmount::from_be_bytes(bytes)
    })
}

/// The bytes of the cell of `value` on `channel`: the encoded stored datum and its introduction
/// charge. A zero amount stores no cell (ops.rs:203-218), so its bytes are 0.
fn cell_bytes(channel: &Par, value: RevAmount) -> [u64; 2] {
    if value.is_zero() {
        return [0, 0];
    }
    let datum = make_cell(channel, value).expect("a positive amount makes a cell");
    let stored = u64::try_from(datum.a.encoded_len()).expect("a cell length fits u64");
    let charged = produce_introduction_charge(channel, &datum.a)
        .expect("a cell measures")
        .introduction_bytes;
    [stored, charged]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// S1a, Model, T14 (NativeCellStorage `StoredBytesPaid` part 2; Rocq
    /// `close_bytes_paid_per_channel`, `amount_bytes_monotone`, `amount_bytes_subadditive`): the
    /// bytes of a `GBigInt` cell are monotone and subadditive in the amount, zero included:
    /// |cell(a)| <= |cell(a + b)| <= |cell(a)| + |cell(b)|.
    #[test]
    fn gbigint_cell_bytes_are_monotone_and_subadditive_in_the_amount(
        a in token_amount(),
        b in token_amount(),
    ) {
        let channel = channel(&owner(&PAYER));
        let sum = a.checked_add(b).expect("two amounts below 2^255 add to a token amount");
        let (left, right, total) = (cell_bytes(&channel, a), cell_bytes(&channel, b), cell_bytes(&channel, sum));
        for measure in 0..2 {
            prop_assert!(left[measure] <= total[measure]);
            prop_assert!(right[measure] <= total[measure]);
            prop_assert!(total[measure] <= left[measure] + right[measure]);
        }
    }
}
