//! A charged host for the host differentials of the space suites (cost mapping C5). A host
//! program makes the host calls of a space operation on an in-memory RSpace. `ChargingRSpace`
//! charges each call to the cost manager of the host, as the reducer charges a host operation.
//! Each call returns a [`HostRun`]: its row of the event log, its charges, and its fire. It also
//! gives the records that the reducer sends again after a peek fire (`produce_peeks`).
//!
//! The host matcher matches the payload of a datum record without its envelope, as a space agent
//! matches it. It matches every other record whole, for example a counter record. A whole pin
//! makes it match every record whole, as `K_lift` binds a record. It measures records, patterns
//! and guards as the Rholang matcher measures them. So the search charges of the host and of the
//! agent are equal.
//!
//! Host play picks at random among the candidates of a call (DR-129). So a host program reads
//! each pick from the row of the agent and pins the call to it. A pin names a record by its
//! bytes. A persistent record and a non-persistent record can have equal bytes. So
//! [`drawn_consume`] makes a consume again until it binds the persist flags of the agent.
//!
//! [`ChargedHost::mirror`] copies records and waiters of an agent space into the host. A host
//! program can then start from the store of the agent. [`HostIssue`] gives the scope in which the
//! reducer issues a call. A call is a first issue, a re-issue after a persistent fire, or a
//! restore after a peek fire. The module replaces the host side of the differentials over the
//! calls of an accounting observer.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, Mutex};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, SealRecordProto, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::{membrane, CostManager};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::spaces::counter::{counter_continuation, counter_pattern};
use rholang::rust::interpreter::spaces::namespace::{self, NativeSpace, RandomPurpose};
use rholang::rust::interpreter::spaces::record;
use rholang::rust::interpreter::storage::charging_rspace::{self, ChargingRSpace};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace_interface::{ContResult, ISpace, RSpaceResult};
use rspace_plus_plus::rspace::search_charge::GuardSize;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::space_store_handle::canonical_continuation_order;
use rspace_plus_plus::rspace::trace::event::Event;

use super::agent::ParRSpace;
use super::row_charges::{comm_of, logged_events, rows, Evidence, CHARGE_LOG_CAP};

/// The continuation result of a host fire.
pub type ParCont = ContResult<Par, BindPattern, TaggedContinuation>;

/// One bound record of a host fire.
pub type ParResult = RSpaceResult<Par, ListParWithRandom>;

/// The phlo of the cost manager of a charged host.
const HOST_PHLO: i64 = 1_000_000_000_000;

/// The maximum number of draws of one host consume in [`drawn_consume`]. A host consume picks
/// uniformly at random among the stored records that its matcher admits. For `n` admitted
/// records, a draw binds a record with the persist flag of the agent with a chance of at least
/// `1/n`. A generated program stores at most twelve records. So all draws miss with a chance
/// below `(11/12)^1024`, which is less than `1e-38`.
pub const HOST_DRAWS: usize = 1024;

/// The number of runs of a host program in a test of the draws of [`drawn_consume`]. One run of
/// an oracle without the draws binds the persist flag of the pick of the agent with a chance of
/// one half. So all runs of such an oracle pass with a chance of `2^-16`.
pub const TWIN_RUNS: usize = 16;

/// The waiting continuation that a host produce may fire under a pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaiterPin {
    /// Every waiter. A consume has this pin, because it fires only its own continuation.
    Any,
    /// Only this waiting continuation, boxed because a continuation is large.
    Only(Box<TaggedContinuation>),
    /// No waiter. The produce stores its record.
    Nothing,
}

impl WaiterPin {
    /// True when the pin lets a fire of `continuation` commit. Host play skips a waiter that the
    /// pin refuses, as it skips a waiter whose guard refuses.
    pub fn admits(&self, continuation: &TaggedContinuation) -> bool {
        match self {
            WaiterPin::Any => true,
            WaiterPin::Only(chosen) => chosen.as_ref() == continuation,
            WaiterPin::Nothing => false,
        }
    }
}

/// How the reducer issues a host call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostIssue {
    /// The first issue of an operation. The call charges its issue.
    First,
    /// A persistent send or receive, issued again after its fire. The call charges no issue,
    /// because the first issue paid for the storage (`charging_rspace::reissued`).
    Reissue,
    /// A record that a peek fire removed, sent again (`produce_peeks`). The call charges its
    /// issue.
    Restore,
}

/// Runs `call` in the scope of `issue`, as the reducer runs it. The reducer settles a re-issue
/// and a restore (`membrane::settled`).
async fn issued<F: Future>(issue: HostIssue, call: F) -> F::Output {
    match issue {
        HostIssue::First => call.await,
        HostIssue::Reissue => membrane::settled(charging_rspace::reissued(call)).await,
        HostIssue::Restore => membrane::settled(call).await,
    }
}

/// The pins of a charged host, shared with its matcher.
struct Pins {
    /// The records that a call may bind, or `None` for every record.
    records: Option<Vec<ListParWithRandom>>,
    /// The waiter that a produce may fire.
    waiter: WaiterPin,
    /// True when the matcher binds whole records.
    whole: bool,
}

impl Pins {
    /// The pins of a call without a choice: every record by its payload, and every waiter.
    fn open() -> Pins {
        Pins {
            records: None,
            waiter: WaiterPin::Any,
            whole: false,
        }
    }
}

/// The matcher of a charged host. It matches the payload of a datum record without its
/// envelope, as a space agent matches it (`spaces/matching.rs`). It matches every other record
/// whole. Under a whole pin, it matches every record whole. It binds only the pinned records,
/// and it commits only the pinned waiter. It measures as the Rholang matcher measures.
#[derive(Clone)]
struct PinnedPayloadMatcher {
    pins: Arc<Mutex<Pins>>,
}

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for PinnedPayloadMatcher {
    fn get(&self, pattern: &BindPattern, data: &ListParWithRandom) -> Option<ListParWithRandom> {
        let (allowed, whole) = {
            let pins = self.pins.lock().expect("the pin lock");
            let allowed = match &pins.records {
                Some(pinned) => pinned.contains(data),
                None => true,
            };
            (allowed, pins.whole)
        };
        match (allowed, whole) {
            (false, _) => None,
            (true, true) => Matcher.get(pattern, data),
            (true, false) => match record::unwrap_pq_datum(data) {
                Ok(decoded) => Matcher.get(pattern, &decoded.datum),
                Err(_) => Matcher.get(pattern, data),
            },
        }
    }

    fn pattern_size(&self, pattern: &BindPattern) -> usize { Matcher.pattern_size(pattern) }

    fn data_size(&self, data: &ListParWithRandom) -> usize { Matcher.data_size(data) }

    fn guard_size(&self, continuation: &TaggedContinuation) -> Option<GuardSize> {
        Matcher.guard_size(continuation)
    }

    fn check_commit(
        &self,
        continuation: &TaggedContinuation,
        matched: &[ListParWithRandom],
    ) -> bool {
        let allowed = self
            .pins
            .lock()
            .expect("the pin lock")
            .waiter
            .admits(continuation);
        allowed && Matcher.check_commit(continuation, matched)
    }
}

/// An in-memory RSpace under `ChargingRSpace`, with the cost manager that it charges and the
/// pins of its matcher.
pub struct ChargedHost<S> {
    /// The charging space.
    pub space: S,
    /// The cost manager of the space.
    pub cost: CostManager,
    /// The pins of the matcher of the space.
    pins: Arc<Mutex<Pins>>,
}

/// A fresh charged host with open pins.
pub async fn charged_host(
) -> ChargedHost<impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation> + Clone> {
    let pins = Arc::new(Mutex::new(Pins::open()));
    let mut stores = InMemoryStoreManager::new();
    let space = ParRSpace::create(
        stores.r_space_stores().await.expect("in-memory stores"),
        Arc::new(Box::new(PinnedPayloadMatcher { pins: pins.clone() })),
    )
    .expect("an in-memory space");
    let cost = CostManager::new(Cost::create(HOST_PHLO, "rrs charged host"));
    ChargedHost {
        space: ChargingRSpace::charging_rspace(space, cost.clone()),
        cost,
        pins,
    }
}

impl<S> ChargedHost<S>
where S: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>
{
    /// Pins the matcher to the records `records` by their payloads, and to the waiter `waiter`.
    /// `None` admits every record.
    pub fn pin(&self, records: Option<Vec<ListParWithRandom>>, waiter: WaiterPin) {
        *self.pins.lock().expect("the pin lock") = Pins {
            records,
            waiter,
            whole: false,
        };
    }

    /// Pins the matcher to the whole records `records` and to every waiter, as `K_lift` binds a
    /// record.
    pub fn pin_whole(&self, records: Vec<ListParWithRandom>) {
        *self.pins.lock().expect("the pin lock") = Pins {
            records: Some(records),
            waiter: WaiterPin::Any,
            whole: true,
        };
    }

    /// Opens the pins: every record by its payload, and every waiter.
    pub fn open(&self) { *self.pins.lock().expect("the pin lock") = Pins::open(); }

    /// Runs one produce of `data` on `channel` with the issue `issue`.
    pub async fn produce(
        &self,
        channel: Par,
        data: ListParWithRandom,
        persist: bool,
        issue: HostIssue,
    ) -> HostRun {
        let logged = logged_events(&self.space).await.len();
        self.cost.clear_log();
        let fired = issued(issue, self.space.produce(channel, data, persist))
            .await
            .expect("the host produce runs")
            .map(|(cont, results, _)| (cont, results));
        self.run_of(logged, fired).await
    }

    /// Runs one consume of `continuation` on `channels` with the issue `issue`. A peek consume
    /// peeks every bind.
    pub async fn consume(
        &self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persist: bool,
        peek: bool,
        issue: HostIssue,
    ) -> HostRun {
        let peeks: BTreeSet<i32> = match peek {
            true => (0..i32::try_from(channels.len()).expect("few binds")).collect(),
            false => BTreeSet::new(),
        };
        let logged = logged_events(&self.space).await.len();
        self.cost.clear_log();
        let fired = issued(
            issue,
            self.space
                .consume(channels, patterns, continuation, persist, peeks),
        )
        .await
        .expect("the host consume runs");
        self.run_of(logged, fired).await
    }

    /// The run of a call that started with `logged` events in the log of the space and that
    /// fired `fired`. A host call makes one row.
    async fn run_of(&self, logged: usize, fired: Option<(ParCont, Vec<ParResult>)>) -> HostRun {
        let charges = self.cost.get_log();
        assert!(
            charges.len() < CHARGE_LOG_CAP,
            "the charge log of a host call holds every charge"
        );
        let mut events = logged_events(&self.space).await;
        assert!(events.len() >= logged, "the host call keeps the event log");
        let events = events.split_off(logged);
        assert_eq!(
            rows(&events).len(),
            1,
            "a host call makes one row: {events:?}"
        );
        let reproduced = match &fired {
            Some((cont, results)) if cont.peek => results
                .iter()
                .filter(|result| !result.persistent)
                .map(|result| (result.channel.clone(), (*result.removed_datum).clone()))
                .collect(),
            _ => Vec::new(),
        };
        HostRun {
            evidence: Evidence { events, charges },
            fired,
            reproduced,
        }
    }

    /// Runs the anchor of a job on `space`: one consume of the config record of `space` with
    /// `K_anchor`. `random_state` and `seal` are the random state and the stored seal of the job.
    pub async fn anchor(
        &self,
        space: NativeSpace,
        random_state: &[u8],
        seal: Option<SealRecordProto>,
    ) -> HostRun {
        let random = RandomPurpose::Anchor
            .derive(&Blake2b512Random::from_bytes(random_state))
            .split_byte(0);
        self.consume(
            vec![namespace::gprivate(namespace::config_channel(space))],
            vec![counter_pattern()],
            counter_continuation(0, &random, seal),
            false,
            false,
            HostIssue::First,
        )
        .await
    }

    /// Copies the records and the waiters of the config channel of `space` and of `channels` from
    /// the agent space `agent` into the host. A record keeps its persist flag. The waiters of a
    /// join group are copied once. The pins stay closed during the copy, so nothing fires. Then
    /// the host takes its event log, which also resets its produce counters, and it opens its pins.
    pub async fn mirror(
        &self,
        agent: &impl ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
        space: NativeSpace,
        channels: &[Par],
    ) {
        self.pin(Some(Vec::new()), WaiterPin::Nothing);
        let mut copied = Vec::with_capacity(channels.len() + 1);
        copied.push(namespace::gprivate(namespace::config_channel(space)));
        copied.extend(channels.iter().cloned());
        let mut groups: Vec<Vec<Par>> = Vec::new();
        for channel in &copied {
            for datum in agent.get_data(channel).await {
                let fired = self
                    .space
                    .produce(channel.clone(), datum.a, datum.persist)
                    .await
                    .expect("the host stores a mirrored record");
                assert!(fired.is_none(), "a closed pin fires nothing");
            }
            for group in agent.get_joins(channel.clone()).await {
                if !groups.contains(&group) {
                    groups.push(group);
                }
            }
        }
        for group in groups {
            for waiter in agent.get_waiting_continuations(group.clone()).await {
                let fired = self
                    .space
                    .consume(
                        group.clone(),
                        waiter.patterns,
                        waiter.continuation,
                        waiter.persist,
                        waiter.peeks,
                    )
                    .await
                    .expect("the host parks a mirrored waiter");
                assert!(fired.is_none(), "a closed pin parks the waiter");
            }
        }
        self.space.take_event_log().await;
        self.open();
    }

    /// The waiter that the COMM of the agent row `row` fires, among the waiters of the host on
    /// `channels`, as a waiter pin. A row without a COMM gives `WaiterPin::Nothing`, because its
    /// produce stores its record. The function fails when the host holds no waiter of the COMM.
    pub async fn waiter_of_row(
        &self,
        channels: Vec<Par>,
        row: &[Event],
    ) -> Result<WaiterPin, String> {
        let Some(comm) = comm_of(row) else {
            return Ok(WaiterPin::Nothing);
        };
        self.space
            .get_waiting_continuations(channels)
            .await
            .into_iter()
            .find(|waiter| waiter.source.hash == comm.consume.hash)
            .map(|waiter| WaiterPin::Only(Box::new(waiter.continuation)))
            .ok_or_else(|| format!("the host holds no waiter of the COMM of the agent: {comm:?}"))
    }

    /// The stored record on `channel` that the COMM of the agent row `row` binds, with its
    /// persist flag. A row without a COMM gives `None`. The COMM must bind one record, and the
    /// host must hold it.
    pub async fn record_of_row(
        &self,
        channel: &Par,
        row: &[Event],
    ) -> Result<Option<(ListParWithRandom, bool)>, String> {
        let Some(comm) = comm_of(row) else {
            return Ok(None);
        };
        let [produce] = comm.produces.as_slice() else {
            return Err(format!("the COMM of the agent binds one record: {comm:?}"));
        };
        self.space
            .get_data(channel)
            .await
            .into_iter()
            .find(|stored| stored.source.hash == produce.hash)
            .map(|stored| Some((stored.a, stored.persist)))
            .ok_or_else(|| format!("the host holds no record of the COMM of the agent: {comm:?}"))
    }

    /// The first waiting continuation of the host on `channel`, in the DR-75 order, whose pattern
    /// binds the payload of the datum record `record` and whose guard admits the match. `Nothing`
    /// means that no waiter binds and admits the record. Host play picks at random, so a host
    /// program uses this pin only to check that the agent may store a record.
    pub async fn waiter_choice(&self, channel: &Par, record: &ListParWithRandom) -> WaiterPin {
        let payload = record::unwrap_datum(record).expect("a datum record").datum;
        let waiters = self
            .space
            .get_waiting_continuations(vec![channel.clone()])
            .await;
        canonical_continuation_order(&waiters)
            .into_iter()
            .map(|index| &waiters[index])
            .find(|waiter| {
                waiter
                    .patterns
                    .first()
                    .and_then(|pattern| Matcher.get(pattern, &payload))
                    .is_some_and(|matched| {
                        Matcher.check_commit(&waiter.continuation, std::slice::from_ref(&matched))
                    })
            })
            .map_or(WaiterPin::Nothing, |waiter| {
                WaiterPin::Only(Box::new(waiter.continuation.clone()))
            })
    }
}

/// Makes the host consume `consume` on `host` until it binds records with the persist flags
/// `expected`, in bind order, and returns that run. A pin names a record by its bytes. A
/// persistent record and a non-persistent record can have equal bytes, and host play picks among
/// them at random. So a draw that binds other persist flags goes back to a soft checkpoint, and
/// the consume runs again, at most [`HOST_DRAWS`] times. A run that parks returns at once. The
/// checkpoint holds the event log and the produce counters, so a kept draw has the rows and the
/// `times_repeated` of the agent.
pub async fn drawn_consume<S, F, Fut>(
    host: &ChargedHost<S>,
    expected: &[bool],
    mut consume: F,
) -> Result<HostRun, String>
where
    S: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    F: FnMut() -> Fut,
    Fut: Future<Output = HostRun>,
{
    for _ in 0..HOST_DRAWS {
        let checkpoint = host.space.create_soft_checkpoint().await;
        host.space
            .revert_to_soft_checkpoint(checkpoint.clone())
            .await
            .expect("the host restores the state of its checkpoint");
        let run = consume().await;
        let bound: Option<Vec<bool>> = run
            .fired
            .as_ref()
            .map(|(_, results)| results.iter().map(|result| result.persistent).collect());
        match bound {
            Some(flags) if flags.as_slice() != expected => host
                .space
                .revert_to_soft_checkpoint(checkpoint)
                .await
                .expect("the host reverts a draw"),
            _ => return Ok(run),
        }
    }
    Err(format!(
        "no host consume of {HOST_DRAWS} draws binds records with the persist flags {expected:?}"
    ))
}

/// One host call: its evidence, its fire, and the records that the reducer sends again.
pub struct HostRun {
    /// The row of the call and its charges.
    pub evidence: Evidence,
    /// The fire of the call, or `None` when it stored its record or parked its continuation.
    pub fired: Option<(ParCont, Vec<ParResult>)>,
    /// The records that the reducer sends again after a peek fire, as `(channel, record)`. These
    /// are the results that are not persistent, in result order (`produce_peeks`).
    pub reproduced: Vec<(Par, ListParWithRandom)>,
}
