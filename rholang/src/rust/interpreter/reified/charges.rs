//! The charges of the host operation of each row of a space transaction (cost mapping C1.1,
//! rulings B5, B6 and B8).
//!
//! Each produce or consume row of a space transaction is one host operation, and a COMM row is
//! the result of the row that triggered it. A row charges through the functions with which
//! `ChargingRSpace` charges a host operation (`storage::charging_rspace`), in the order of a host
//! operation (step 7 of R.4 of the replay design):
//!
//! | Step | Host operation of `ca-canary` | Row of a space transaction |
//! |---|---|---|
//! | Checks and issue | `check_nesting`, then `produce_issue` or `consume_issue` with `charge_reserving` | [`HostCharges::issue`], before the row logs its event |
//! | Log | `RSpace` logs the event | The substrate logs the event of the row |
//! | Search | `search_charge::charge` in the scope of the charger | When searches are not free, the play host charges the search work in the scope of [`search_charger`] (decision D29) |
//! | Result | `handle_result`, or `left_in_space_match` under `LeftInSpace` | [`HostCharges::result`], after the row applied |
//!
//! The metering code of `ca-canary` does not change. This module only composes its functions.
//!
//! The first row of a job charges its issue before CHECK-READY (step 1 of R.4,
//! [`JobCharges::charge_first`]). The commit then skips the issue of that row, once. A job whose
//! commits did not use that charge re-issues its operation as precharged
//! ([`JobCharges::first_unused`], decision D13).
//!
//! A row that issues a stored record again charges in the host form of `ca-canary`, under
//! `membrane::settling` ([`RowClass`]).
//!
//! In play under the v6 meter, the job holds the needs of the COMMs of a transaction before the
//! commit, all or nothing ([`hold_comms`], C1.2). The needs of each COMM are the needs of a host
//! COMM. Replay holds the share of each recorded COMM when its result charges, as for a host COMM.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::search_charge::SearchCharger;
use rspace_plus_plus::rspace::space_store_handle::{
    SpaceOpCharges, SpaceOpReceipt, SpaceOpView, SpaceTxnError, StagedComm,
};

use crate::rust::interpreter::accounting::costs::{event_storage_cost, search_cost, Cost};
use crate::rust::interpreter::accounting::membrane::MembraneMeter;
use crate::rust::interpreter::accounting::rev_stack::{seal, RevAmount};
use crate::rust::interpreter::accounting::{_cost, membrane};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::nesting::check_nesting;
use crate::rust::interpreter::storage::charging_rspace::{
    consume_id_bytes, consume_issue, handle_result, left_in_space_match, produce_issue, refund,
    with_rule, Trigger, TriggeredBy,
};

/// The view of one staged operation of a space transaction, as the charges read it.
pub type ParOpView<'a> = SpaceOpView<'a, Par, BindPattern, ListParWithRandom, TaggedContinuation>;

/// The receipt of one committed operation of a space transaction.
pub type ParOpReceipt = SpaceOpReceipt<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

/// A staged COMM of a space transaction, as the meter hold reads it.
pub type ParStagedComm<'a> = StagedComm<'a, ListParWithRandom, TaggedContinuation>;

/// The class of a row: which form of a host operation it charges as (C1.1). The plan of a
/// transaction gives the class of each row that it stages (decision D17).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowClass {
    /// A host produce or consume: the anchor, a counter take or put, a lift, a retirement, an
    /// envelope, a row that the plan issues and that is not the job's own, and the first own
    /// row of a program operation or of a settle job.
    #[default]
    Host,
    /// A persistent record issued again. These rows are the first own row of a re-issued
    /// persistent produce, of a re-issued consume and of a re-issued join, a re-offer of a
    /// stored persistent record, and each own row of a persistent element after its first fire
    /// in the transaction. It charges as `reissue_produce` and `reissue_consume` of the reducer
    /// charge, under `membrane::settling`.
    Reissue,
    /// A removed record issued again, as the store held it. These rows are a restore of Rule E,
    /// a second send, a re-offer of a lifted record, a land, the first own row of a re-issued
    /// non-persistent produce, and each own row of a non-persistent element after its first
    /// fire in the transaction. It charges as `produce_peeks` restores a datum, under
    /// `membrane::settling`.
    Restore,
}

/// What the issue of a row decided, for the result of the same row.
#[derive(Clone, Debug)]
struct IssueState {
    /// True when the deploy charges under the `LeftInSpace` rule.
    left: bool,
    /// The identity of the trigger: the random state of the datum of a produce, and
    /// `consume_id_bytes` of the continuation of a consume.
    id: Vec<u8>,
    /// True when the `LeftInSpace` rule restores the datum of a produce.
    restored: bool,
    /// The storage cost of the issue.
    storage: Cost,
}

/// The issue that the first row of a job charged before CHECK-READY (step 1 of R.4).
#[derive(Clone, Debug)]
struct FirstCharge {
    /// The hash of the source of the first row.
    source: Blake2b256Hash,
    /// What the issue decided.
    state: IssueState,
}

/// The charges of one space job, shared by each transaction of the job. A job that parks in
/// rigged replay keeps the charge of its first row, so step 1 charges nothing when the job runs
/// again. The value is set once, so a clone reads it without a lock.
#[derive(Clone, Debug, Default)]
pub struct JobCharges {
    first: Arc<OnceLock<FirstCharge>>,
    /// True when a commit skipped the issue of the first row of the job, because the charge of
    /// step 1 paid it.
    used: Arc<AtomicBool>,
}

impl JobCharges {
    /// The charges of a new job.
    pub fn new() -> Self { Self::default() }

    /// Step 1 of R.4: the nesting checks and the issue of the first row `first` of the job, the
    /// anchor or the declared own operation, with the class `class`. A job that charged its
    /// first row charges nothing more here. Under a firing, the deferral charged the first row
    /// through `SpaceAgent::charge_first_row` or `SpaceAgent::charge_first_allocation_row`
    /// (decision D28), so the job charges nothing more for it.
    pub fn charge_first(
        &self,
        cost: &_cost,
        first: ParOpView<'_>,
        class: RowClass,
    ) -> Result<(), InterpreterError> {
        match self.first.get() {
            Some(_) => Ok(()),
            None => {
                let source = source_hash(&first).clone();
                let state = settle_if(class, || issue_charges(cost, &first, class))?;
                // A job is one task, so no other charge can set the value first.
                let _ = self.first.set(FirstCharge { source, state });
                Ok(())
            }
        }
    }

    /// The charges of the host operations of one transaction of the job, for
    /// `SpaceTxn::set_charges`. Row `i` takes the class `classes[i]`, and a row past the end of
    /// `classes` is a host row.
    pub fn host(&self, cost: &_cost, classes: Vec<RowClass>) -> HostCharges {
        HostCharges {
            cost: cost.clone(),
            first: Arc::clone(&self.first),
            used: Arc::clone(&self.used),
            classes,
            pending: BTreeMap::new(),
        }
    }

    /// Decision D13: true when the job charged the issue of its first row and no commit used
    /// that charge. A job that ends without staging its declared own operation re-issues it, and
    /// the re-issue then runs under `membrane::precharged`, as a deferred host operation does.
    /// The finish of a commit reads it after the commit.
    pub fn first_unused(&self) -> bool {
        self.first.get().is_some() && !self.used.load(Ordering::Acquire)
    }
}

/// The charges of the host operations of one transaction ([`SpaceOpCharges`]).
pub struct HostCharges {
    cost: _cost,
    first: Arc<OnceLock<FirstCharge>>,
    /// True when a commit of the job skipped the issue of the first row of the job. The job
    /// shares it with each transaction ([`JobCharges::first_unused`]).
    used: Arc<AtomicBool>,
    classes: Vec<RowClass>,
    /// The issue state of each row whose issue the commit charged and whose result is open.
    pending: BTreeMap<usize, IssueState>,
}

impl HostCharges {
    fn class(&self, index: usize) -> RowClass {
        self.classes.get(index).copied().unwrap_or_default()
    }

    /// The issue state of the row with the source `source`: the state of step 1 when the row is
    /// the first row of the job and no commit has used it, and otherwise `None`. The first such
    /// row uses the state.
    fn first_row(&mut self, source: &Blake2b256Hash) -> Option<IssueState> {
        match self.first.get() {
            Some(first) if first.source == *source => {
                match self.used.swap(true, Ordering::AcqRel) {
                    false => Some(first.state.clone()),
                    true => None,
                }
            }
            Some(_) | None => None,
        }
    }
}

impl SpaceOpCharges<Par, BindPattern, ListParWithRandom, TaggedContinuation> for HostCharges {
    fn issue(&mut self, index: usize, op: ParOpView<'_>) -> Result<(), SpaceTxnError> {
        let class = self.class(index);
        let state = match self.first_row(source_hash(&op)) {
            Some(state) => state,
            None => {
                settle_if(class, || issue_charges(&self.cost, &op, class)).map_err(host_error)?
            }
        };
        if let (SpaceOpView::Produce { .. }, true) = (&op, state.left) {
            let id = state.id.as_slice();
            settle_if(class, || {
                with_rule(&self.cost, |rule| rule.announce_datum(id, seal::current()))
            });
        }
        self.pending.insert(index, state);
        Ok(())
    }

    fn result(
        &mut self,
        index: usize,
        op: ParOpView<'_>,
        receipt: &ParOpReceipt,
    ) -> Result<(), SpaceTxnError> {
        let state = self
            .pending
            .remove(&index)
            .ok_or(SpaceTxnError::Inconsistent(
                "the result of a row has no issue",
            ))?;
        let class = self.class(index);
        settle_if(class, || result_charges(&self.cost, &op, receipt, &state)).map_err(host_error)
    }

    /// True when searches are not free. Legacy replay prices the searches of play from its log
    /// only then, and the charger of [`search_charger`] charges nothing otherwise (decision D29).
    fn prices_searches(&self) -> bool { !self.cost.searches_are_free() }
}

/// The charger of the searches of a space job (C1.5): the two calls of the charger of
/// `ChargingRSpace`, `searches_are_free` and `charge(search_cost(work))`. The job runs its
/// transactions in the scope of `search_charge::charged` with it.
pub fn search_charger(cost: &_cost) -> SearchCharger {
    let cost = cost.clone();
    Arc::new(move |work| cost.searches_are_free() || cost.charge(search_cost(work)).is_ok())
}

/// The meter of play under the v6 membrane, or `None` (C1.2). A replay meter gives `None`,
/// because replay never refuses a COMM. There, `handle_result` holds the share of each recorded
/// COMM with `hold_replayed_comm`, as for a host COMM.
pub fn play_meter() -> Option<Arc<MembraneMeter>> {
    seal::meter().filter(|meter| !meter.is_replay())
}

/// Holds the needs of the COMMs `comms` of one transaction under `meter`, all or nothing (C1.2).
/// The needs of each COMM are the needs that `seal::holds_comm` computes for a host COMM. One
/// call of `MembraneMeter::hold` then holds their sum. A COMM whose seal records do not decode
/// refuses the hold, as in `holds_comm`. A sum that overflows refuses the hold too, because a
/// host hold of each COMM in turn would overflow. A transaction without a COMM holds nothing.
pub fn hold_comms(meter: &MembraneMeter, comms: &[ParStagedComm<'_>]) -> bool {
    let mut total = BTreeMap::<Vec<u8>, RevAmount>::new();
    for comm in comms {
        let Some((receive, sends)) = seal::comm_records(
            comm.continuation,
            comm.removed.iter().map(|datum| datum.seal.clone()),
        ) else {
            return false;
        };
        let named = receive
            .as_ref()
            .map(|record| seal::firing_owners(comm.continuation, record))
            .unwrap_or_default();
        let needs = meter.comm_needs(
            receive.as_ref().map(|record| (record, named.as_slice())),
            &sends,
            comm.channels,
        );
        for (wallet, need) in needs {
            let held = total.entry(wallet).or_insert(0);
            match held.checked_add(need) {
                Some(sum) => *held = sum,
                None => return false,
            }
        }
    }
    meter.hold(&total)
}

/// The hash of the source of the operation `op`.
fn source_hash<'v>(op: &'v ParOpView<'_>) -> &'v Blake2b256Hash {
    match op {
        SpaceOpView::Produce { source, .. } => &source.hash,
        SpaceOpView::Consume { source, .. } => &source.hash,
    }
}

/// Runs `f` under `membrane::settling` for a row that issues a stored record again, and as it
/// is for a host row.
fn settle_if<R>(class: RowClass, f: impl FnOnce() -> R) -> R {
    match class {
        RowClass::Host => f(),
        RowClass::Reissue | RowClass::Restore => membrane::settling(f),
    }
}

/// The checks and the issue of the host operation of `op`, as the produce and consume methods
/// of `ChargingRSpace` charge them before the operation runs.
fn issue_charges(
    cost: &_cost,
    op: &ParOpView<'_>,
    class: RowClass,
) -> Result<IssueState, InterpreterError> {
    match op {
        SpaceOpView::Produce {
            channel,
            data,
            persist,
            ..
        } => {
            check_nesting(*channel)?;
            check_nesting(*data)?;
            let precharged = membrane::take_precharged();
            let left = cost.storage_left_in_space().is_some();
            let id = data.random_state.clone();
            let restored = left && with_rule(cost, |rule| rule.restores(&id));
            let (storage, reserve) = produce_issue(channel, data, *persist);
            let skip = precharged
                || match left {
                    true => restored,
                    false => class == RowClass::Reissue,
                };
            if !skip {
                cost.charge_reserving(storage.clone(), reserve)?;
            }
            Ok(IssueState {
                left,
                id,
                restored,
                storage,
            })
        }
        SpaceOpView::Consume {
            channels,
            patterns,
            continuation,
            persist,
            ..
        } => {
            check_nesting(*channels)?;
            check_nesting(*patterns)?;
            check_nesting(*continuation)?;
            let precharged = membrane::take_precharged();
            let (storage, reserve) = consume_issue(channels, patterns, continuation, *persist);
            let left = cost.storage_left_in_space().is_some();
            let reissue = class == RowClass::Reissue && !left;
            if !precharged && !reissue {
                cost.charge_reserving(storage.clone(), reserve)?;
            }
            let id = consume_id_bytes(continuation)?;
            Ok(IssueState {
                left,
                id,
                restored: false,
                storage,
            })
        }
    }
}

/// The result charges of the host operation of `op` with the receipt `receipt`, as the produce
/// and consume methods of `ChargingRSpace` charge them after the operation ran.
fn result_charges(
    cost: &_cost,
    op: &ParOpView<'_>,
    receipt: &ParOpReceipt,
    state: &IssueState,
) -> Result<(), InterpreterError> {
    let fired = match receipt {
        SpaceOpReceipt::Fired {
            continuation,
            results,
            ..
        } => Some((continuation, results.as_slice())),
        SpaceOpReceipt::Stored { .. } | SpaceOpReceipt::Parked { .. } => None,
    };
    match (op, state.left) {
        (SpaceOpView::Produce { persist, .. }, false) => handle_result(
            fired,
            TriggeredBy::Produce {
                id: state.id.clone(),
                persistent: *persist,
                channels_count: 1,
            },
            cost.clone(),
        ),
        (
            SpaceOpView::Consume {
                channels, persist, ..
            },
            false,
        ) => handle_result(
            fired,
            TriggeredBy::Consume {
                id: state.id.clone(),
                persistent: *persist,
                channels_count: channels.len() as i64,
            },
            cost.clone(),
        ),
        (SpaceOpView::Produce { .. }, true) => {
            match fired {
                Some((continuation, data)) => left_in_space_match(
                    continuation,
                    data,
                    &Trigger::Produce {
                        id: state.id.clone(),
                        restored: state.restored,
                    },
                    cost,
                )?,
                None if !state.restored => {
                    match with_rule(cost, |rule| rule.left_datum(&state.id, seal::current())) {
                        true => membrane::settling(|| cost.charge(event_storage_cost(1)))?,
                        false => refund(cost, state.storage.value, "produces storage refund")?,
                    }
                }
                None => {}
            }
            with_rule(cost, |rule| rule.withdraw_announcement(&state.id));
            Ok(())
        }
        (SpaceOpView::Consume { channels, .. }, true) => match fired {
            Some((continuation, data)) => {
                left_in_space_match(continuation, data, &Trigger::Consume, cost)
            }
            None => match with_rule(cost, |rule| {
                rule.left_continuation(&state.id, seal::current())
            }) {
                true => {
                    membrane::settling(|| cost.charge(event_storage_cost(channels.len() as i64)))
                }
                false => refund(cost, state.storage.value, "consume storage refund"),
            },
        },
    }
}

/// A charge error as the substrate carries it: the host error of `ChargingRSpace`.
fn host_error(error: InterpreterError) -> SpaceTxnError {
    SpaceTxnError::Host(RSpaceError::from(error))
}
