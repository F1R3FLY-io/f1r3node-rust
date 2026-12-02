//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the order
//! of the journal-closed cell steps in the close (recording format revision 2, section 7, design
//! O2 with C1-C3, R3-1 and R3-7; model `NativeCloseOrder`). Play appends the id of each wallet,
//! funders and hook step to its channel's list inside the step's stripe. Replay runs each step
//! only when its channel's cursor names the step's id, and a stall of the replay is Differs.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crypto::rust::hash::blake2b256::Blake2b256;
use rspace_plus_plus::rspace::errors::RSpaceError;
use tokio::sync::Notify;

use super::close_hold::CloseHolds;
use super::RevStackError;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::execution_space::EvaluationProgress;
use crate::rust::interpreter::reduce::counted_task;

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the domain
/// of a step id (recording format revision 2, section 2).
pub const CLOSE_STEP_DOMAIN: &[u8] = b"f1r3node:close-step:v1";

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order).
pub type StepId = [u8; 32];

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order).
pub type ChannelId = [u8; 32];

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the id of
/// the `index`-th step of a call, Blake2b256(domain ‖ varint(len(random_state)) ‖ random_state ‖
/// varint(index)). The index is a varint with no bound (L4).
pub fn step_id(random_state: &[u8], index: u64) -> StepId {
    let mut input = Vec::with_capacity(CLOSE_STEP_DOMAIN.len() + 20 + random_state.len());
    input.extend_from_slice(CLOSE_STEP_DOMAIN);
    prost::encoding::encode_varint(random_state.len() as u64, &mut input);
    input.extend_from_slice(random_state);
    prost::encoding::encode_varint(index, &mut input);
    Blake2b256::hash(input)
        .try_into()
        .expect("a Blake2b256 hash is 32 bytes")
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a channel
/// id of a step, which is a Blake2b256 hash.
pub(crate) fn channel_id(id: &[u8]) -> Result<ChannelId, CloseOrderError> {
    id.try_into()
        .map_err(|_| CloseOrderError::IdLength(id.len()))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): one channel
/// of block tag 23 `close_order`. Channels are strictly ascending, every list is non-empty and
/// every id is 32 bytes. The record is bounded by bytes only (R3-9).
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseChannelOrder {
    #[prost(bytes = "vec", tag = "1")]
    pub channel: Vec<u8>,
    #[prost(bytes = "vec", repeated, tag = "2")]
    pub steps: Vec<Vec<u8>>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CloseOrderError {
    #[error("the close order's channels are not strictly ascending")]
    UnsortedChannels,
    #[error("the close order holds an empty list")]
    EmptyList,
    #[error("a close order id is {0} bytes, not 32")]
    IdLength(usize),
    #[error("the close replay stalled: every live task waits for a turn")]
    Stalled,
    #[error("a close step ran outside the counted tasks of the close replay")]
    Uncounted,
    #[error("the close order is violated: {0}")]
    Violation(String),
    #[error("the close order's list of channel {0} is not consumed")]
    Unconsumed(String),
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a broken
/// invariant of the close order is a bug; any other close-order failure ends the call.
impl From<CloseOrderError> for InterpreterError {
    fn from(error: CloseOrderError) -> Self {
        match error {
            CloseOrderError::Violation(_) => InterpreterError::BugFoundError(error.to_string()),
            other => InterpreterError::ReduceError(other.to_string()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
/// block's close order in play or its recorded turns in replay. The handle marks the close
/// (R3-7 (b)).
#[derive(Clone)]
pub enum CloseHandle {
    Play(Arc<CloseOrder>),
    Replay(Arc<CloseTurns>),
}

impl CloseHandle {
    fn take_turn(&self, step: &OpenStep) -> Result<(), CloseOrderError> {
        match self {
            CloseHandle::Play(order) => {
                order.append(&step.channel, step.id);
                Ok(())
            }
            CloseHandle::Replay(turns) => turns.take_turn(&step.channel, &step.id),
        }
    }

    fn violate(&self, message: &str) {
        match self {
            CloseHandle::Play(order) => order.violate(message),
            CloseHandle::Replay(turns) => turns.violate(message),
        }
    }
}

const GATES: usize = 256;

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the lists
/// of play, one per channel, in the order in which the steps took their stripes. A step holds
/// its channel's gate for its whole length, so a charged spend stays one step across the await
/// of its charge (T8 with C2).
pub struct CloseOrder {
    lists: Mutex<BTreeMap<ChannelId, Vec<StepId>>>,
    gates: Vec<tokio::sync::Mutex<()>>,
    violation: Mutex<Option<String>>,
}

impl Default for CloseOrder {
    fn default() -> Self { Self::new() }
}

impl CloseOrder {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order).
    pub fn new() -> Self {
        CloseOrder {
            lists: Mutex::new(BTreeMap::new()),
            gates: (0..GATES).map(|_| tokio::sync::Mutex::new(())).collect(),
            violation: Mutex::new(None),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// entries of block tag 23, with ascending channels and non-empty lists.
    pub fn entries(&self) -> Vec<CloseChannelOrder> {
        let lists = lock(&self.lists);
        let mut entries = Vec::with_capacity(lists.len());
        for (channel, steps) in lists.iter() {
            entries.push(CloseChannelOrder {
                channel: channel.to_vec(),
                steps: steps.iter().map(|id| id.to_vec()).collect(),
            });
        }
        entries
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a
    /// broken invariant of the close order in play, such as a stripe taken with a close handle
    /// and no step.
    pub fn outcome(&self) -> Result<(), CloseOrderError> {
        match lock(&self.violation).clone() {
            Some(message) => Err(CloseOrderError::Violation(message)),
            None => Ok(()),
        }
    }

    pub(crate) fn gate(&self, channel: &ChannelId) -> &tokio::sync::Mutex<()> {
        &self.gates[usize::from(channel[0]) % GATES]
    }

    fn append(&self, channel: &ChannelId, id: StepId) {
        lock(&self.lists).entry(*channel).or_default().push(id);
    }

    fn violate(&self, message: &str) {
        lock(&self.violation).get_or_insert_with(|| message.to_string());
    }
}

const FIELD: u64 = (1 << 31) - 1;
const PARKED: u64 = 1;
const LIVE: u64 = 1 << 31;
const STALLED: u64 = 1 << 62;
const CLOSED: u64 = 1 << 63;

fn parked(word: u64) -> u64 { word & FIELD }

fn live(word: u64) -> u64 { (word >> 31) & FIELD }

fn stalls(word: u64) -> bool {
    word & (STALLED | CLOSED) == 0 && live(word) != 0 && parked(word) == live(word)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
/// progress word of the close replay (C1), with the protocol of native replay's `check_and_park`
/// (trace/replay/progress.rs).
struct TurnProgress {
    word: AtomicU64,
}

impl TurnProgress {
    fn new() -> Self {
        Self {
            word: AtomicU64::new(0),
        }
    }

    fn begin(&self) -> bool {
        self.word
            .compare_exchange(0, LIVE, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn enter(&self) {
        let old = self.word.fetch_add(LIVE, Ordering::AcqRel);
        assert!(
            live(old) < FIELD,
            "close replay live tasks exceed the progress word"
        );
    }

    fn finish(&self) -> bool {
        let old = self.word.fetch_sub(LIVE, Ordering::AcqRel);
        debug_assert!(live(old) != 0, "close replay finished an uncounted task");
        stalls(old.wrapping_sub(LIVE))
    }

    fn close(&self) {
        let _ = self
            .word
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |word| {
                (live(word) != 0).then_some(word | CLOSED)
            });
    }

    fn armed(&self) -> bool {
        let word = self.word.load(Ordering::Acquire);
        word & (STALLED | CLOSED) == 0 && live(word) != 0
    }

    fn park(&self) -> bool {
        let old = self.word.fetch_add(PARKED, Ordering::AcqRel);
        debug_assert!(
            parked(old) < live(old),
            "close replay parked more waiters than live tasks"
        );
        stalls(old + PARKED)
    }

    fn unpark(&self) {
        let old = self.word.fetch_sub(PARKED, Ordering::AcqRel);
        debug_assert!(
            parked(old) != 0,
            "close replay unparked an uncounted waiter"
        );
    }

    fn wake_all(&self) { self.word.fetch_and(!FIELD, Ordering::AcqRel); }

    fn declare_stall(&self) -> bool {
        self.word
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |word| {
                (word & (STALLED | CLOSED) == 0).then_some(word | STALLED)
            })
            .is_ok()
    }
}

#[derive(Debug, Default)]
struct Registration {
    parked_at: Option<u64>,
}

impl Registration {
    fn park(&mut self, progress: &TurnProgress, version: u64) -> bool {
        if self.parked_at == Some(version) {
            return false;
        }
        self.parked_at = Some(version);
        progress.park()
    }

    fn leave(&mut self, progress: &TurnProgress, version: u64) {
        if self.parked_at.take() == Some(version) {
            progress.unpark();
        }
    }

    fn held(&self) -> bool { self.parked_at.is_some() }
}

#[derive(Debug, PartialEq, Eq)]
enum WaitDecision {
    Ready,
    Park,
    Stall,
}

struct RecordedList {
    steps: Vec<StepId>,
    cursor: usize,
}

struct TurnState {
    lists: BTreeMap<ChannelId, RecordedList>,
    version: u64,
    stalled: bool,
    violation: Option<String>,
}

impl TurnState {
    fn names(&self, channel: &ChannelId, id: &StepId) -> bool {
        self.lists
            .get(channel)
            .and_then(|list| list.steps.get(list.cursor))
            == Some(id)
    }

    fn ready(&self, channel: &ChannelId, id: &StepId) -> Result<bool, CloseOrderError> {
        if let Some(message) = &self.violation {
            return Err(CloseOrderError::Violation(message.clone()));
        }
        if self.stalled {
            return Err(CloseOrderError::Stalled);
        }
        Ok(self.names(channel, id))
    }

    fn bump(&mut self) { self.version = self.version.wrapping_add(1); }
}

fn check_and_park(
    state: &mut TurnState,
    progress: &TurnProgress,
    registration: &mut Registration,
    ready: Result<bool, CloseOrderError>,
    counted: bool,
) -> Result<WaitDecision, CloseOrderError> {
    match ready {
        Ok(false) if counted => {
            if registration.park(progress, state.version) && stall(state, progress) {
                registration.parked_at = None;
                Ok(WaitDecision::Stall)
            } else {
                Ok(WaitDecision::Park)
            }
        }
        Ok(false) => Ok(WaitDecision::Park),
        Ok(true) => {
            registration.leave(progress, state.version);
            Ok(WaitDecision::Ready)
        }
        Err(error) => {
            registration.leave(progress, state.version);
            Err(error)
        }
    }
}

fn stall(state: &mut TurnState, progress: &TurnProgress) -> bool {
    if !progress.declare_stall() {
        return false;
    }
    state.stalled = true;
    state.bump();
    progress.wake_all();
    true
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
/// recorded lists of the close in replay, each with its cursor (C1, C2).
pub struct CloseTurns {
    state: Mutex<TurnState>,
    changed: Notify,
    progress: TurnProgress,
    counted: fn(usize) -> bool,
}

struct TurnWait<'a> {
    turns: &'a CloseTurns,
    registration: Registration,
}

impl Drop for TurnWait<'_> {
    fn drop(&mut self) {
        if self.registration.held() {
            let state = lock(&self.turns.state);
            self.registration.leave(&self.turns.progress, state.version);
        }
    }
}

impl CloseTurns {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// turns of block tag 23. The decoder requires strictly ascending channels, non-empty lists
    /// and 32-byte ids, and sets no count bound.
    pub fn from_entries(entries: &[CloseChannelOrder]) -> Result<Self, CloseOrderError> {
        Self::with_task_counter(entries, counted_task)
    }

    pub(crate) fn with_task_counter(
        entries: &[CloseChannelOrder],
        counted: fn(usize) -> bool,
    ) -> Result<Self, CloseOrderError> {
        let mut lists = BTreeMap::new();
        let mut previous: Option<ChannelId> = None;
        for entry in entries {
            let channel = channel_id(&entry.channel)?;
            if previous.is_some_and(|previous| previous >= channel) {
                return Err(CloseOrderError::UnsortedChannels);
            }
            if entry.steps.is_empty() {
                return Err(CloseOrderError::EmptyList);
            }
            let mut steps = Vec::with_capacity(entry.steps.len());
            for step in &entry.steps {
                steps.push(channel_id(step)?);
            }
            lists.insert(channel, RecordedList { steps, cursor: 0 });
            previous = Some(channel);
        }
        Ok(CloseTurns {
            state: Mutex::new(TurnState {
                lists,
                version: 0,
                stalled: false,
                violation: None,
            }),
            changed: Notify::new(),
            progress: TurnProgress::new(),
            counted,
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): waits
    /// until the cursor of `channel` names `id`. A waiter parks and holds no worker (C2). When
    /// every counted task is parked, the replay stalls (C1).
    pub async fn wait(&self, channel: &ChannelId, id: &StepId) -> Result<(), CloseOrderError> {
        let counted = self.counted()?;
        let mut wait = TurnWait {
            turns: self,
            registration: Registration::default(),
        };
        loop {
            let notification = self.changed.notified();
            tokio::pin!(notification);
            notification.as_mut().enable();
            {
                let mut state = lock(&self.state);
                let ready = state.ready(channel, id);
                match check_and_park(
                    &mut state,
                    &self.progress,
                    &mut wait.registration,
                    ready,
                    counted,
                )? {
                    WaitDecision::Ready => return Ok(()),
                    WaitDecision::Park => {}
                    WaitDecision::Stall => {
                        drop(state);
                        self.changed.notify_waiters();
                        return Err(CloseOrderError::Stalled);
                    }
                }
            }
            notification.await;
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): a
    /// stall, a broken invariant or a list that is not consumed. Each is Differs.
    pub fn outcome(&self) -> Result<(), CloseOrderError> {
        let state = lock(&self.state);
        if state.stalled {
            return Err(CloseOrderError::Stalled);
        }
        if let Some(message) = &state.violation {
            return Err(CloseOrderError::Violation(message.clone()));
        }
        match state
            .lists
            .iter()
            .find(|(_, list)| list.cursor < list.steps.len())
        {
            Some((channel, _)) => Err(CloseOrderError::Unconsumed(hex::encode(channel))),
            None => Ok(()),
        }
    }

    fn counted(&self) -> Result<bool, CloseOrderError> {
        let counted = (self.counted)(self.identity_value());
        if !counted && self.progress.armed() {
            return Err(CloseOrderError::Uncounted);
        }
        Ok(counted)
    }

    fn identity_value(&self) -> usize { self as *const Self as usize }

    fn take_turn(&self, channel: &ChannelId, id: &StepId) -> Result<(), CloseOrderError> {
        let mut state = lock(&self.state);
        match state.lists.get_mut(channel) {
            Some(list) if list.steps.get(list.cursor) == Some(id) => list.cursor += 1,
            _ => {
                drop(state);
                let message = "a step took a turn that its channel's cursor does not name";
                self.violate(message);
                return Err(CloseOrderError::Violation(message.to_string()));
            }
        }
        state.bump();
        self.progress.wake_all();
        drop(state);
        self.changed.notify_waiters();
        Ok(())
    }

    fn violate(&self, message: &str) {
        let mut state = lock(&self.state);
        if state.violation.is_none() {
            state.violation = Some(message.to_string());
        }
        state.bump();
        self.progress.wake_all();
        drop(state);
        self.changed.notify_waiters();
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the close
/// replay counts the live tasks of its evaluations, as native replay does (C1). Casper's close
/// replay backend gives it as its `evaluation_progress`.
impl EvaluationProgress for CloseTurns {
    fn begin(&self) -> Result<(), RSpaceError> {
        let state = lock(&self.state);
        if state.stalled || state.violation.is_some() || !self.progress.begin() {
            return Err(RSpaceError::BugFoundError(
                "the close replay cannot begin an evaluation: its progress is not idle".to_string(),
            ));
        }
        Ok(())
    }

    fn enter(&self) { self.progress.enter(); }

    fn finish(&self) {
        if self.progress.finish() {
            let mut state = lock(&self.state);
            if stall(&mut state, &self.progress) {
                drop(state);
                self.changed.notify_waiters();
            }
        }
    }

    fn close(&self) { self.progress.close(); }

    fn identity(&self) -> usize { self.identity_value() }
}

#[derive(Clone, Copy)]
struct OpenStep {
    channel: ChannelId,
    id: StepId,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the call
/// context of one REV native, admin call or stack payment in the close (C3, R3-7): its random
/// state, its step counter, the block's close handle and its open step.
pub struct CloseCall {
    random_state: Vec<u8>,
    next: AtomicU64,
    handle: CloseHandle,
    open: Mutex<Option<OpenStep>>,
    violation: Mutex<Option<String>>,
}

impl CloseCall {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order).
    pub fn new(random_state: Vec<u8>, handle: CloseHandle) -> Self {
        CloseCall {
            random_state,
            next: AtomicU64::new(0),
            handle,
            open: Mutex::new(None),
            violation: Mutex::new(None),
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
    /// call context of a call whose runtime has `close_holds`, when they carry the block's close
    /// handle. Outside the close there is none.
    pub fn for_close(
        close_holds: Option<&dyn CloseHolds>,
        random_state: impl FnOnce() -> Vec<u8>,
    ) -> Option<Self> {
        close_holds
            .and_then(|holds| holds.close_order())
            .map(|handle| CloseCall::new(random_state(), handle))
    }

    pub(crate) fn handle(&self) -> &CloseHandle { &self.handle }

    pub(crate) fn open(&self, channel: ChannelId) -> StepId {
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        let id = step_id(&self.random_state, index);
        let earlier = lock(&self.open).replace(OpenStep { channel, id });
        if earlier.is_some() {
            self.violation("a step opened while another step of its call was open");
        }
        id
    }

    pub(crate) fn settle(&self) -> Result<(), CloseOrderError> {
        let step = lock(&self.open).take();
        if let Some(step) = step {
            if let Err(error) = self.handle.take_turn(&step) {
                self.record(&error.to_string());
                return Err(error);
            }
        }
        match lock(&self.violation).clone() {
            Some(message) => Err(CloseOrderError::Violation(message)),
            None => Ok(()),
        }
    }

    fn consume(&self, channel: &[u8]) -> Result<(), CloseOrderError> {
        let step = lock(&self.open).take();
        match step {
            Some(step) if step.channel.as_slice() == channel => {
                self.handle.take_turn(&step).inspect_err(|error| {
                    self.record(&error.to_string());
                })
            }
            Some(_) => Err(self.violation("a stripe on another channel than its step's")),
            None => Err(self.violation("a stripe taken with a close handle and no step")),
        }
    }

    fn violation(&self, message: &str) -> CloseOrderError {
        self.record(message);
        self.handle.violate(message);
        CloseOrderError::Violation(message.to_string())
    }

    fn record(&self, message: &str) {
        lock(&self.violation).get_or_insert_with(|| message.to_string());
    }
}

tokio::task_local! {
    static CLOSE_CALL: Arc<CloseCall>;
    static TURN_FREE: ();
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): runs
/// `future` in the call context `call`, or as it is when there is none (C3).
pub async fn in_close_call<F: Future>(call: Option<CloseCall>, future: F) -> F::Output {
    match call {
        Some(call) => CLOSE_CALL.scope(Arc::new(call), future).await,
        None => future.await,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): whether
/// the task runs a call of the close.
pub fn close_call_active() -> bool { CLOSE_CALL.try_with(|_| ()).is_ok() }

pub(crate) fn current_call() -> Option<Arc<CloseCall>> { CLOSE_CALL.try_with(Arc::clone).ok() }

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 26; step 5, close order): F9's
/// dry run (refinement 2, R3-7 (b)) and the reads of the close's pre-state take no turn. A
/// task-local value cannot be unset inside its scope, so a marker covers them.
pub(crate) fn turn_free<T>(run: impl FnOnce() -> T) -> T { TURN_FREE.sync_scope((), run) }

pub(crate) async fn turn_free_async<F: Future>(future: F) -> F::Output {
    TURN_FREE.scope((), future).await
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the turn of
/// a stripe on `channel`, inside the stripe. Play appends the open step's id, and replay advances
/// the cursor that names it. A stripe taken with a close handle and no step is the invariant
/// violation of R3-7 (b).
pub(crate) fn stripe_turn(channel: &[u8]) -> Result<(), RevStackError> {
    if TURN_FREE.try_with(|_| ()).is_ok() {
        return Ok(());
    }
    match CLOSE_CALL.try_with(|call| call.consume(channel)) {
        Ok(Err(error)) => Err(RevStackError::Store(error.to_string())),
        _ => Ok(()),
    }
}
