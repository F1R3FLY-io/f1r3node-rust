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
use crate::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use crate::rust::interpreter::accounting::rev_stack::{region, seal, RevAmount, WalletOwner};
use crate::rust::interpreter::accounting::{_cost, membrane};
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::nesting::check_nesting;
use crate::rust::interpreter::reduce::own_seal_owner;
use crate::rust::interpreter::spaces::record;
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
    let _span = membrane::AttributionSpan::start();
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
            .filter(|record| meter.gates(record))
            .map(|record| firing_owners(comm.continuation, record))
            .unwrap_or_default();
        let needs = meter.comm_needs(
            receive.as_ref().map(|record| (record, named.as_slice())),
            &sends,
            comm.channels,
        );
        for (wallet, need) in needs {
            let held = total.entry(wallet).or_insert(RevAmount::ZERO);
            match held.checked_add(need) {
                Some(sum) => *held = sum,
                None => return false,
            }
        }
    }
    meter.hold(&total)
}

/// The owners that a firing of `continuation` holds under `record`, as `seal::firing_owners`
/// gives them for a host continuation. A parked waiter holds the body of the program inside an
/// envelope, and an envelope has no seal of its own, so the owners come from the body.
///
/// The owners of a body do not go through the seal table. Its key is the random state, which
/// the envelope shares with the body.
fn firing_owners(continuation: &TaggedContinuation, record: &SealRecord) -> Vec<WalletOwner> {
    match record::program_body(continuation) {
        Some(body) => {
            let mut owners = region::resolved_owners(body);
            owners.extend(own_seal_owner(Some(body), record));
            owners
        }
        None => seal::firing_owners(continuation, record),
    }
}

/// Replay holds a recorded COMM in `hold_replayed_comm` of `ca-canary`, which reads the owners of
/// the stored envelope. This function holds the rest of the needs that [`hold_comms`] held in
/// play: the needs under the owners of the body, without the needs under the owners of the
/// envelope. It does nothing in play, for a host continuation and for a receive without a gate.
fn hold_replayed_body(
    continuation: &TaggedContinuation,
    channels: usize,
) -> Result<(), InterpreterError> {
    let Some(meter) = seal::meter().filter(|meter| meter.is_replay()) else {
        return Ok(());
    };
    if record::program_body(continuation).is_none() {
        return Ok(());
    }
    // A seal that does not decode fails in `hold_replayed_comm`.
    let Some(record) = seal::of_continuation(continuation)
        .ok()
        .flatten()
        .filter(|record| meter.gates(record))
    else {
        return Ok(());
    };
    let needs = |named: &[WalletOwner]| meter.comm_needs(Some((&record, named)), &[], channels);
    let held = needs(&seal::firing_owners(continuation, &record));
    let mut rest = needs(&firing_owners(continuation, &record));
    rest.retain(|wallet, need| {
        let part = held.get(wallet).copied().unwrap_or(RevAmount::ZERO);
        *need = need.checked_sub(part).unwrap_or(RevAmount::ZERO);
        *need > RevAmount::ZERO
    });
    match meter.hold(&rest) {
        true => Ok(()),
        false => Err(InterpreterError::ReduceError(
            "a replayed COMM is not covered by the share of its wallets".to_string(),
        )),
    }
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
    if let Some((continuation, _)) = fired {
        hold_replayed_body(&continuation.continuation, continuation.channels.len())?;
    }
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

#[cfg(test)]
mod tests {
    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{
        CostSignature, CostSignedTerm, ElaboratedSeal, GDeployerId, GUnforgeable, ParWithRandom,
    };
    use models::rust::utils::new_gint_par;
    use rspace_plus_plus::rspace::trace::event::{Consume, COMM};

    use super::*;
    use crate::rust::interpreter::accounting::membrane::{Funding, Metered};
    use crate::rust::interpreter::accounting::rev_stack::seal::Origin;
    use crate::rust::interpreter::spaces::record::{JoinSlot, WaiterPolicy};

    const SIGNER_KEY: [u8; 65] = [9; 65];

    /// Funds without a limit, in which every seal gates its COMMs, except for one empty wallet.
    struct Funds {
        empty: Option<WalletOwner>,
    }

    impl Funding for Funds {
        fn gates(&self, _record: &SealRecord) -> bool { true }

        fn limit(&self, wallet: &WalletOwner) -> RevAmount {
            match &self.empty {
                Some(empty) if empty == wallet => RevAmount::ZERO,
                Some(_) | None => RevAmount::MAX,
            }
        }
    }

    fn signer() -> WalletOwner {
        WalletOwner::from_public_key(&crypto::rust::public_key::PublicKey::from_bytes(
            &SIGNER_KEY,
        ))
        .expect("a key of 65 bytes names a wallet")
    }

    /// The receive of a region whose payer is not the signer, with a body that is one term under
    /// `signature`.
    fn receive(signature: Value) -> TaggedContinuation {
        let payer = WalletOwner::Unforgeable(vec![7; 32]);
        let seal = SealRecord::deployment(payer.clone(), Origin {
            envelope: vec![1],
            signers: vec![payer, signer()],
            phlo_price: 3,
            phlo_limit: 100,
        });
        TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(Par {
                    cost_signed_terms: vec![CostSignedTerm {
                        body: Some(new_gint_par(1, Vec::new(), false)),
                        signature: Some(CostSignature {
                            value: Some(signature),
                        }),
                        seal: Some(ElaboratedSeal {
                            kind: 2,
                            origin: seal.origin_digest().to_vec(),
                            phlo_limit: 100,
                        }),
                    }],
                    ..Par::default()
                }),
                random_state: vec![7],
            })),
            guard: None,
            seal: Some(seal.to_proto()),
        }
    }

    /// The signer by its index, as elaboration writes it, and by its name.
    fn signatures() -> [Value; 2] {
        [
            Value::Signer(1),
            Value::Name(Par::default().with_unforgeables(vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                    public_key: SIGNER_KEY.to_vec(),
                })),
            }])),
        ]
    }

    /// `host` in each envelope of a parked waiter.
    fn records(host: &TaggedContinuation) -> Vec<TaggedContinuation> {
        let slot = |bind| JoinSlot {
            ord: 4,
            bind,
            policy: WaiterPolicy::default(),
        };
        vec![
            record::wrap_continuation(4, host).expect("a record"),
            record::wrap_pq_continuation(4, Some(2), host).expect("a record of a priority queue"),
            record::wrap_join_continuation(&[slot(1), slot(0)], host).expect("a join record"),
        ]
    }

    /// What `hold` holds under a meter, and whether the funds admit it.
    async fn metered(
        meter: Arc<MembraneMeter>,
        hold: impl FnOnce(&MembraneMeter) -> bool,
    ) -> (bool, Metered) {
        let admitted = seal::funded_by(Some(Arc::clone(&meter)), async { hold(&meter) }).await;
        (admitted, meter.take())
    }

    fn holds_staged(meter: &MembraneMeter, continuation: &TaggedContinuation) -> bool {
        let comm = COMM {
            consume: Consume {
                channel_hashes: Vec::new(),
                hash: Blake2b256Hash::new(b"waiter"),
                persistent: false,
            },
            produces: Vec::new(),
            peeks: Default::default(),
            times_repeated: BTreeMap::new(),
        };
        hold_comms(meter, &[StagedComm {
            index: 0,
            continuation,
            removed: Vec::new(),
            channels: 2,
            comm: &comm,
        }])
    }

    /// The hold of the COMM of a parked waiter is the hold of `ca-canary` for the same receive on
    /// a host channel, in play and in replay. An empty wallet of the signer refuses both.
    #[tokio::test]
    async fn a_parked_waiter_holds_what_the_same_host_receive_holds() {
        for signature in signatures() {
            let host = receive(signature);
            for empty in [None, Some(signer())] {
                let funds = || {
                    Arc::new(Funds {
                        empty: empty.clone(),
                    })
                };
                let (admitted, expected) = metered(MembraneMeter::play(funds()), |meter| {
                    seal::holds_comm(meter, &host, [], 2)
                })
                .await;
                assert_eq!(admitted, empty.is_none());
                assert_eq!(
                    expected.held.contains_key(&signer().canonical_bytes()),
                    admitted
                );
                for parked in records(&host) {
                    let play = metered(MembraneMeter::play(funds()), |meter| {
                        holds_staged(meter, &parked)
                    })
                    .await;
                    assert_eq!(play, (admitted, expected.clone()));
                    let (covered, replay) = metered(MembraneMeter::replay(funds()), |meter| {
                        hold_replayed_body(&parked, 2).is_ok()
                            && seal::holds_comm(meter, &parked, [], 2)
                    })
                    .await;
                    assert_eq!(covered, admitted);
                    if admitted {
                        assert_eq!(replay, expected);
                    }
                }
            }
        }
    }

    /// A continuation without a record tag holds as `ca-canary` holds it, and replay adds nothing.
    #[tokio::test]
    async fn a_continuation_without_a_record_adds_no_hold() {
        let [indexed, _] = signatures();
        let host = receive(indexed);
        assert!(record::program_body(&host).is_none());
        let (covered, added) = metered(
            MembraneMeter::replay(Arc::new(Funds { empty: None })),
            |_| hold_replayed_body(&host, 1).is_ok(),
        )
        .await;
        assert!(covered);
        assert_eq!(added, Metered::default());
    }
}
