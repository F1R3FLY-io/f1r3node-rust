//! Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
//! F6): the stored bytes of the native REV moves (S1a N1-N6). A move pays one produce introduction
//! for each datum of `written(move)`: the datums that the move's journal-closed effect puts on
//! an in-memory overlay, less each put that is byte-identical to a datum that the same effect
//! removed. With the journal open, the overlay's base is the state that the call reads. With
//! the journal closed, the base is the pre-state of the close, and the overlay holds this move
//! alone (F9). The charge comes before any write of the move (N3).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use models::rhoapi::{BindPattern, CostAuthority, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hot_store::{HotStore, HotStoreState};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::close_order::turn_free;
use super::journal::{journal_open, marker_channel};
use super::ops::CellStore;
use super::RevStackError;
use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::byte_accounting::produce_introduction_identity;
use crate::rust::interpreter::accounting::RuntimeBudget;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::execution_space::ExecutionSpace;
use crate::rust::interpreter::reduce::ReducerCore;
use crate::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};

/// A written datum and its channel.
pub type WrittenDatum = (Par, Datum<ListParWithRandom>);

/// The data of each channel in the state that the charge of a move reads.
pub trait CellView: Send + Sync {
    fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>>;
}

/// The state that the call reads: the space's token cells.
pub struct LiveCells(pub Arc<dyn CellStore>);

impl CellView for LiveCells {
    fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> { self.0.get_data(channel) }
}

/// The pre-state of a hot store: its history at the root of its last reset, which the close
/// runs from.
pub struct HotStorePreState {
    store: Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
    unchanged: HotStoreState<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
}

impl HotStorePreState {
    pub fn new(
        store: Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>,
    ) -> Self {
        Self {
            store,
            unchanged: HotStoreState::default(),
        }
    }
}

impl CellView for HotStorePreState {
    fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.store.get_data_at(&self.unchanged, channel)
    }
}

#[derive(Default)]
struct OverlayState {
    data: HashMap<Par, Vec<Datum<ListParWithRandom>>>,
    puts: Vec<WrittenDatum>,
    removed: Vec<WrittenDatum>,
}

/// An in-memory overlay of a `CellView`. It hides the journal marker, so a move on it takes
/// its journal-closed path. Its writes stay in the overlay, which keeps the puts in order and
/// the removed datums. A put prepends and a removal has the bounds of `HotStore`.
pub struct CellOverlay {
    base: Arc<dyn CellView>,
    state: Mutex<OverlayState>,
}

impl CellOverlay {
    pub fn new(base: Arc<dyn CellView>) -> Self {
        let mut data = HashMap::with_capacity(1);
        data.insert(marker_channel(), Vec::new());
        Self {
            base,
            state: Mutex::new(OverlayState {
                data,
                ..OverlayState::default()
            }),
        }
    }

    /// `written(move)`: the puts in their order, less each put that is byte-identical to a
    /// removed datum of the same channel. Each removed datum cancels one put.
    pub fn written(&self) -> Vec<WrittenDatum> {
        let state = self.state.lock().expect("cell overlay lock");
        let mut removed = HashMap::<&WrittenDatum, usize>::with_capacity(state.removed.len());
        for datum in &state.removed {
            *removed.entry(datum).or_insert(0) += 1;
        }
        let mut written = Vec::with_capacity(state.puts.len());
        for put in &state.puts {
            match removed.get_mut(put) {
                Some(count) if *count > 0 => *count -= 1,
                _ => written.push(put.clone()),
            }
        }
        written
    }

    fn with_channel<T>(
        &self,
        channel: &Par,
        operation: impl FnOnce(&mut Vec<Datum<ListParWithRandom>>, &mut OverlayState) -> T,
    ) -> T {
        let mut state = self.state.lock().expect("cell overlay lock");
        let mut data = match state.data.remove(channel) {
            Some(data) => data,
            None => self.base.data(channel),
        };
        let result = operation(&mut data, &mut state);
        state.data.insert(channel.clone(), data);
        result
    }
}

impl CellStore for CellOverlay {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.with_channel(channel, |data, _| data.clone())
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        self.with_channel(channel, |data, state| {
            state.puts.push((channel.clone(), datum.clone()));
            data.insert(0, datum);
        })
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        self.with_channel(channel, |data, state| {
            let position = usize::try_from(index)
                .ok()
                .filter(|position| *position < data.len())
                .ok_or_else(|| {
                    RevStackError::Store(format!(
                        "Index {} out of bounds when removing datum (len={})",
                        index,
                        data.len()
                    ))
                })?;
            state.removed.push((channel.clone(), data.remove(position)));
            Ok(())
        })
    }
}

/// The result of the charge of a move's written datums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreCharge {
    /// Each written datum is paid. A move that fails, or a context that meters nothing (N5),
    /// pays nothing.
    Paid,
    /// The owner of the call's region cannot pay a datum (R8), so the move writes nothing.
    Refused,
}

/// The meter of the stored bytes of one native call (S1a N1-N5).
#[async_trait]
pub trait NativeStoreMeter: Send + Sync {
    /// Whether the call's context meters stored bytes (N5).
    fn metered(&self) -> bool;

    /// The pre-state of the close, which the charge of a journal-closed move reads (F9).
    fn pre_state(&self) -> Option<Arc<dyn CellView>>;

    /// Charges one produce introduction for each datum of `written`, in order (N1-N3).
    async fn store_charge(&self, written: &[WrittenDatum])
        -> Result<StoreCharge, InterpreterError>;
}

enum Payer {
    Authority(CostAuthority),
    Seal {
        reducer: Arc<ReducerCore>,
        seal: Option<CostAuthority>,
    },
}

/// The store meter of a runtime's space. The payer is the authority of the call's reply (N2).
/// The source of the i-th written datum is the produce of the datum's pars with the random
/// state `random_state ‖ i` (N4), so two calls never share an identity.
pub struct SpaceStoreMeter {
    space: ExecutionSpace,
    budget: RuntimeBudget,
    payer: Payer,
    random_state: Vec<u8>,
}

impl SpaceStoreMeter {
    /// The meter of a payment whose payer is `authority`, such as a stack payment (F8).
    pub fn new(
        space: ExecutionSpace,
        budget: RuntimeBudget,
        authority: CostAuthority,
        random_state: Vec<u8>,
    ) -> Self {
        Self {
            space,
            budget,
            payer: Payer::Authority(authority),
            random_state,
        }
    }

    /// The meter of a native call with the seal and the random state of its message. The
    /// reducer resolves the payer as it resolves the authority of the call's reply,
    /// `seal_introduction_authority(seal, random_state)`, when the call first pays.
    pub fn for_call(
        reducer: Arc<ReducerCore>,
        seal: Option<CostAuthority>,
        random_state: Vec<u8>,
    ) -> Self {
        Self {
            space: reducer.space.clone(),
            budget: reducer.metering.budget(),
            payer: Payer::Seal { reducer, seal },
            random_state,
        }
    }

    fn authority(&self) -> Result<Cow<'_, CostAuthority>, InterpreterError> {
        match &self.payer {
            Payer::Authority(authority) => Ok(Cow::Borrowed(authority)),
            Payer::Seal { reducer, seal } => reducer
                .seal_introduction_authority(seal.as_ref(), &self.random_state)
                .map(Cow::Owned),
        }
    }
}

/// The source datum of the `index`-th written datum: the datum's pars with the random state
/// `random_state ‖ index`, the index as 8 big-endian bytes.
pub fn native_store_source(
    random_state: &[u8],
    index: usize,
    datum: &ListParWithRandom,
) -> ListParWithRandom {
    let mut state = Vec::with_capacity(random_state.len() + 8);
    state.extend_from_slice(random_state);
    state.extend_from_slice(&(index as u64).to_be_bytes());
    ListParWithRandom {
        pars: datum.pars.clone(),
        random_state: state,
        cost_authority: None,
        cost_stack: None,
    }
}

#[async_trait]
impl NativeStoreMeter for SpaceStoreMeter {
    fn metered(&self) -> bool {
        self.budget.has_comm_accounting_scope() && !self.budget.is_unmetered()
    }

    fn pre_state(&self) -> Option<Arc<dyn CellView>> { self.space.pre_state_cells() }

    async fn store_charge(
        &self,
        written: &[WrittenDatum],
    ) -> Result<StoreCharge, InterpreterError> {
        if written.is_empty() || !self.metered() {
            return Ok(StoreCharge::Paid);
        }
        let authority = self.authority()?;
        for (index, (channel, datum)) in written.iter().enumerate() {
            let source = native_store_source(&self.random_state, index, &datum.a);
            let identity = produce_introduction_identity(&Produce::create(channel, &source, false));
            self.budget.register_introduction(
                identity,
                AuthorityByteEventKind::ProduceIntroduction,
                authority.as_ref(),
                None,
            )?;
            match self
                .space
                .observe_native_store(channel.clone(), source, datum.a.clone())
                .await
            {
                Ok(()) => {}
                Err(RSpaceError::IntroductionRefused) => return Ok(StoreCharge::Refused),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(StoreCharge::Paid)
    }
}

/// Charges the written datums of the move that `run` makes on an overlay, before the move
/// writes (N3). `run` makes the move's journal-closed effect and returns the move's reply. With
/// the journal open, the overlay's base is `cells`; with the journal closed, it is the meter's
/// pre-state (F9). A move that fails on the overlay pays nothing.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): `run`
// returns the move's reply, which `move_charge` gives a call that its dry run refuses (case-2
// record C2-1, Rule A). The second sentence of the doc comment was: "`run` makes the move's
// journal-closed effect and returns whether the move succeeds."
pub async fn charge_move(
    cells: &Arc<dyn CellStore>,
    meter: &dyn NativeStoreMeter,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // the dry run gives its reply (C2-1). It was:
    // run: impl FnOnce(Arc<dyn CellStore>) -> bool + Send,
    run: impl FnOnce(Arc<dyn CellStore>) -> Option<Par> + Send,
) -> Result<StoreCharge, InterpreterError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // the decision is `move_charge`, which decides every charge of a native move, in and out of the
    // close. It was:
    // if !meter.metered() {
    //     return Ok(StoreCharge::Paid);
    // }
    // let base: Arc<dyn CellView> = match journal_open(cells.as_ref()) {
    //     true => Arc::new(LiveCells(Arc::clone(cells))),
    //     false => meter.pre_state().ok_or_else(|| {
    //         InterpreterError::BugFoundError(
    //             "the space gives no pre-state for a journal-closed native move".to_string(),
    //         )
    //     })?,
    // };
    // let overlay = Arc::new(CellOverlay::new(base));
    // let view: Arc<dyn CellStore> = overlay.clone();
    // let written = match run(view) {
    //     true => overlay.written(),
    //     false => return Ok(StoreCharge::Paid),
    // };
    // meter.charge(&written).await
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // outside the close, a move that its dry run refuses pays nothing and the run gives its reply,
    // as before (C2-1 applies Rule A in the close only). It was:
    // match move_charge(cells, meter, run)? {
    //     MoveCharge::Free => Ok(StoreCharge::Paid),
    //     MoveCharge::Due(written) => meter.charge(&written).await,
    // }
    match move_charge(cells, meter, run)? {
        MoveCharge::Free | MoveCharge::Refused(_) => Ok(StoreCharge::Paid),
        MoveCharge::Due(written) => meter.store_charge(&written).await,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
/// charge of a native move: nothing, or the written datums of its dry run.
pub enum MoveCharge {
    Free,
    Due(Vec<WrittenDatum>),
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
    // dry run refuses, and its reply is the reply of the call (case-2 record C2-1, Rule A).
    Refused(Par),
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
/// charge decision of `charge_move`, with no payment. In the close, the step driver applies it
/// inside the call's first accepted write (T8, C2-6). The dry run takes no turn: it runs under the
/// marker of `turn_free` (refinement 2, R3-7 (b)). `run` makes the move's journal-closed effect
/// and returns the move's reply. With the meter off, the move is `Free`. With the meter on, a
/// dry run that succeeds is `Due` with its written datums, and a dry run that refuses is
/// `Refused` with its reply (C2-1, Rule A).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): the
// doc comment's second sentence was: "In the close, the step driver applies it inside the call's
// first spend (T8)."
pub fn move_charge(
    cells: &Arc<dyn CellStore>,
    meter: &dyn NativeStoreMeter,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order):
    // the dry run gives its reply, which a refused call returns (C2-1). It was:
    // run: impl FnOnce(Arc<dyn CellStore>) -> bool,
    run: impl FnOnce(Arc<dyn CellStore>) -> Option<Par>,
) -> Result<MoveCharge, InterpreterError> {
    if !meter.metered() {
        return Ok(MoveCharge::Free);
    }
    let base: Arc<dyn CellView> = match journal_open(cells.as_ref()) {
        true => Arc::new(LiveCells(Arc::clone(cells))),
        false => meter.pre_state().ok_or_else(|| {
            InterpreterError::BugFoundError(
                "the space gives no pre-state for a journal-closed native move".to_string(),
            )
        })?,
    };
    let overlay = Arc::new(CellOverlay::new(base));
    let view: Arc<dyn CellStore> = overlay.clone();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 19 and 26; step 5, close order): a
    // dry run that refuses gives its reply, and only a meter that is off makes a move `Free`
    // (C2-1). A metered move always replies. It was:
    // match turn_free(|| run(view)) {
    //     true => Ok(MoveCharge::Due(overlay.written())),
    //     false => Ok(MoveCharge::Free),
    // }
    match turn_free(|| run(view)) {
        Some(reply) if succeeded(&reply) => Ok(MoveCharge::Due(overlay.written())),
        Some(reply) => Ok(MoveCharge::Refused(reply)),
        None => Err(InterpreterError::BugFoundError(
            "a metered native move gives no reply on its dry run".to_string(),
        )),
    }
}

/// Whether a native reply is `(true, value)`.
pub fn succeeded(reply: &Par) -> bool {
    RhoTuple2::unapply(reply).and_then(|(flag, _)| RhoBoolean::unapply(&flag)) == Some(true)
}

/// The reply of a move whose stored bytes the owner of the call's region cannot pay (R8).
pub fn refused_reply() -> Par {
    RhoTuple2::create_par((
        RhoBoolean::create_par(false),
        RhoString::create_par("the owner cannot pay the stored bytes of this move".to_string()),
    ))
}
