//! The scan driver of the unordered disciplines (P5 design v3, A.7): the bag, and the set.
//!
//! A scan discipline has no head. Every record and every waiting continuation of a collection
//! can meet an incoming element. Changed by decision 102 (rules CR-1, CR-3 and CR-4): the driver
//! visits the candidates of each search in the pick order of the operation
//! ([`Cx::pick_data_order`] and [`Cx::pick_waiter_order`]). Play shuffles the canonical order of
//! DR-75 once for each search. Replay puts first the candidates that the recorded row of the
//! operation names, and then the other candidates in DR-75 order. The members of a class and
//! every retire list keep the DR-75 order: by the hash of the source produce of each entry, then
//! by the digest of the entry inside a run of equal hashes, then by its index.
//!
//! The driver has four plans. Each plan stages only through [`Cx`].
//!
//! ```text
//! OFFER-SCAN(x)                     ▷ x: the datum of a produce, or a record that a peek removed
//!   loop
//!     W, m ← the first waiter in the pick order of x whose pattern binds x and whose guard
//!            admits m                                                       ▷ decision 102
//!            ▷ a guard refusal moves to the next waiter (decision 37)
//!     if there is no W: store x, stop
//!     if the fire may not be staged (rules R5 and R7): store x, stop                ▷ D18
//!     stage Fire(x, W)                                             ▷ the fire never stores x
//!     if W does not peek and x has the class κ: RETIRE-CLASS(κ)              ▷ the set only
//!     after_fire(x spent, W stays):
//!       Done: stop
//!       Continue: offer x to the next waiter                                 ▷ decision 30
//!       Reissue(cause): re-issue x                                           ▷ A10, I-21
//!
//! RECEIVE-SCAN(K)                                  ▷ changed by decision 102 (119 G1) and 101
//!   loop
//!     r ← the first record in the pick order of K whose payload the pattern of K binds
//!     if there is no r: park K, stop
//!     C ← [r] for a peek or for a record without a class, else every stored member of the
//!         class of r in DR-75 order, r included                                      ▷ G1
//!     m ← the values that the pattern of K binds in c₁, the first member of C
//!     if the guard of K refuses m: park K, stop                        ▷ one guard check (37)
//!     if the fire may not be staged (rules R5 and R7): park K, stop                 ▷ D18
//!     after_fire(K spent, C stays)                                  ▷ the fire counts first
//!     stage Fire(K, c₁) over [D]                                     ▷ one bind (decision 101)
//!     if K does not peek and C has a class κ: RETIRE-CLASS(κ)                ▷ the set only
//!     if K peeks and r is not persistent: RESTORE-SCAN(r)              ▷ decision 45, Rule E
//!     Done: stop. Continue: the next record. Reissue(cause): re-issue K.
//!
//! RESTORE-SCAN(r)
//!   OFFER-SCAN of the record bytes of r: not persistent, issued as a removed record (D17)
//!
//! RETIRE-CLASS(κ)
//!   for each stored member m of κ that is not persistent, in canonical order:
//!     stage the consume of K_retire(m) over [D] with the record m        ▷ never dispatched
//! ```
//!
//! **Fire rounds.** [`FireRounds`](crate::rust::interpreter::reified::costs::FireRounds)
//! decides the end of each plan (A10, I-21). The datum `x` is spent when it is not persistent
//! and `W` does not peek. `W` stays when it is persistent. The continuation `K` is spent when it
//! is not persistent. The class `C` stays when `K` peeks or a member of `C` is persistent. A
//! restore shares the rounds of its receive, so one operation makes at most `FIRE_ROUND_CAP`
//! fires. A retire is not a fire round.
//!
//! **Identity (decision 43).** A scan discipline has no counter, so every `ord` is 0. A
//! re-issued element therefore has the record and the identity of its first round, and its
//! re-issue carries no order (`reissued_ord: None`). A discipline that uses a counter fails to
//! compile with this driver.
//!
//! **Rule E (decision 45).** A consume-side peek fire removes a non-persistent record, as the
//! host COMM does. RESTORE-SCAN then sends the same record bytes again, as the host reducer's
//! `produce_peeks` does. The second send has the identity of the record, and it charges as a
//! restore (`Issuer::Removed`, decision D17). It is offered to the waiters first, so a guarded
//! waiter that admits the record can fire. At the round cap, the restore re-issues the produce
//! of the payload of the record, which has the same identity because its `ord` is 0.
//!
//! **Copies.** A plan decodes the payload of each record that it tests and copies the pattern of
//! each waiter that it tests. It also copies the entries that it selects and the operations that
//! it stages. A fire that ends a plan moves its values.
//!
//! **The pick order.** Changed by decision 102 (decision 119 S4): each search of a plan takes a
//! new pick order and scans it from its head. A fire that continues a plan removes its partner
//! (A10), so a later search cannot meet that partner again. A candidate that failed to match
//! the incoming element fails again, because the element does not change. There is no resume
//! position, because the random order of play is new for each search.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, ListParWithRandom, Par, ParWithRandom, SealRecordProto, TaggedContinuation,
};
use models::rust::utils::{new_freevar_var, new_gbytearray_par};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{ConsumeCandidate, Datum};
// Added by decision 102 (plan v4 C5.1 and C5.6): a pick and a check of rule R5 read the recorded
// row of their operation.
use rspace_plus_plus::rspace::space_store_handle::RSpaceOperationSource;
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};

use crate::rust::interpreter::reified::costs::{FireStep, ReissueCause, FIRE_ROUND_CAP};
use crate::rust::interpreter::spaces::agent::{ConsumeOp, ProduceOp, SpaceOp, SpaceReissue};
use crate::rust::interpreter::spaces::anchor::FirstRow;
use crate::rust::interpreter::spaces::errors::SpaceError;
use crate::rust::interpreter::spaces::generic::{
    open_plan, peek_set, Cx, Discipline, Issuer, OfferFire, Offered, OpView, ParCandidate,
    ParDatum, ParWaiter, ReceiveFire, Side, StoredMatch,
};
use crate::rust::interpreter::spaces::namespace::RandomPurpose;
use crate::rust::interpreter::spaces::record::{self, bincode_digest};
// Added by decision 124 (plan v4 C7.11): RESTORE-SCAN re-issues its record with the send of
// SETTLE, and the plans of a scan re-issue an operation with no order by one text.
use crate::rust::interpreter::spaces::settle::{reissued_without_order, restored_send};

/// A discipline whose plans are the scan driver of this module: the bag and the set (P5a).
///
/// The interface is frozen for the set (P5 design v3, A.3.3). A scan discipline keeps
/// `USES_COUNTER = false`. Its `offer`, `receive` and `restore` call [`offer`], [`receive`] and
/// [`restore`].
pub trait ScanDiscipline: Discipline {
    /// The class key of the payload `payload` of a record or of a datum, or `None` when every
    /// record is a class of its own (the bag).
    ///
    /// Two records with equal keys are members of one class. A non-peek receive binds every
    /// member of the class of the record that it takes, and a non-peek produce-side fire
    /// retires the stored members of the class of its datum (F3, decision 37). The driver
    /// compares two keys by their hashes, and it compares the full keys only when the hashes
    /// are equal (DR-90).
    ///
    /// The key depends on the payload only, never on the random state or the seal of the record
    /// (F5). A payload without a key fails with a typed error before any staging, never with
    /// empty bytes. The default gives `None`.
    fn class_key(&self, _payload: &[Par]) -> Result<Option<Vec<u8>>, SpaceError> { Ok(None) }
}

/// The pattern of a retire consume: one remainder that binds the whole payload, as the handle
/// pattern does (`reified::factory::handle_pattern`).
pub fn retire_pattern() -> BindPattern {
    BindPattern {
        patterns: Vec::new(),
        remainder: Some(new_freevar_var(0)),
        free_count: 1,
    }
}

/// The continuation `K_retire(m)` that retires the stored record `m` of a set class (P5a, F3,
/// decision 37). Its body is the source hash `source` of `m`, so its identity differs for each
/// member, also when two retires share the random state `random`. It has no guard. It carries
/// `seal`, the stored seal of the job whose fire retires the class (cost mapping C1.3).
pub fn retire_continuation(
    source: &Blake2b256Hash,
    random: &Blake2b512Random,
    seal: Option<SealRecordProto>,
) -> TaggedContinuation {
    continuation_with(source.bytes(), random.to_bytes(), seal)
}

/// The retire continuation with the body bytes `body`, the random state bytes `random_state`
/// and the seal `seal`.
fn continuation_with(
    body: Vec<u8>,
    random_state: Vec<u8>,
    seal: Option<SealRecordProto>,
) -> TaggedContinuation {
    TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
            body: Some(new_gbytearray_par(body, Vec::new(), false)),
            random_state,
        })),
        guard: None,
        seal,
    }
}

/// The template of the retire pattern.
pub(crate) static RETIRE_PATTERN: LazyLock<BindPattern> = LazyLock::new(retire_pattern);

/// Added by decision D9 (rule R0): the own first operation of a scan plan for `op` on the data
/// channel `data`. A send stores or fires the record of its datum with the `ord` 0. A receive
/// parks or fires its consume over `[data]`. A staging without fires of the program stores the
/// datum or parks the continuation, so it stages no COMM. A settle and a join declare nothing.
/// A continuation that does not build declares nothing, so the plan fails after its anchor.
pub fn declared(data: &Par, op: &SpaceOp) -> Option<FirstRow> {
    match op {
        SpaceOp::Produce(op) => Some(FirstRow::produce(
            data.clone(),
            record::wrap_datum(0, &op.data),
            op.persistent,
        )),
        SpaceOp::Consume(op) => {
            let continuation =
                record::wrap_continuation_from_parts(0, &op.body, &op.guard, op.seal.as_ref())
                    .ok()?;
            let mut channels = Vec::<Par>::with_capacity(1);
            channels.push(data.clone());
            let mut patterns = Vec::<BindPattern>::with_capacity(1);
            patterns.push(op.pattern.clone());
            Some(FirstRow::consume(
                channels,
                patterns,
                continuation,
                op.persistent,
                peek_set(op.peek),
            ))
        }
        SpaceOp::Settle(_) | SpaceOp::Join(_) => None,
    }
}

/// The produce plan of a scan discipline: OFFER-SCAN of the datum of `op` with the order `ord`,
/// which is 0. A re-issue moves `op` and carries no order (decision 43). The settle hooks of `D`
/// run before and after the plan, as in the head driver.
pub fn offer<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: ProduceOp,
    ord: i64,
) -> Result<Option<SpaceReissue>, SpaceError> {
    // The driver gives every element the `ord` 0 and re-issues it with no carried order, which
    // keeps the identity only without a counter (decision 43).
    // A scan discipline has no counter. The check fails closed, because the P5 completeness
    // rule allows no assertion in code that is not a test.
    if D::USES_COUNTER {
        return Err(SpaceError::Inconsistent(
            "a scan discipline uses no counter",
        ));
    }
    if let Some(reissue) = open_plan(discipline, cx, OpView::Produce(&op))? {
        return Ok(Some(reissue));
    }
    let record = record::wrap_datum(ord, &op.data);
    let source = Produce::create(cx.data_channel(), &record, op.persistent);
    let element = InFlight {
        record,
        source,
        persist: op.persistent,
        issuer: Issuer::Plan,
        seal: op.data.seal.clone(),
    };
    match offer_scan(discipline, cx, element, &op.data)? {
        OfferEnd::Settled => discipline.settle_after(cx, OpView::Produce(&op)),
        OfferEnd::Reissue(cause) => Ok(Some(offer_reissue(op, cause))),
    }
}

/// Added by decision 124 (plan v4 C7.11, rule CR-31, rulings RADD2 1.1, RADD2v2 7.2 and 7.3):
/// the re-issue of the send `op` for `cause`, at the round cap or at a divergent pair. The send
/// runs again as the program issued it. A scan discipline has no counter, so the re-issue
/// carries no order (decision 43, `reissued_without_order`).
fn offer_reissue(op: ProduceOp, cause: ReissueCause) -> SpaceReissue {
    SpaceReissue {
        op: reissued_without_order(SpaceOp::Produce(op)),
        cause,
        precharged: false,
    }
}

/// The consume plan of a scan discipline: RECEIVE-SCAN of the continuation of `op` with the
/// order `ord`, which is 0. A re-issue moves `op` and carries no order (decision 43). After a
/// peek fire of a non-persistent record, RESTORE-SCAN sends the record again with the rounds of
/// the receive (decision 45, Rule E). The settle hooks of `D` run before and after the plan. A
/// fire that the plan may not stage ([`Cx::excludes`], rules R5 and R7) parks the continuation
/// after the checks of the fire. Then the plan ends (decision D18).
///
/// The restore of a receive that is persistent and peeks can re-issue while the receive itself
/// re-issues. The plan then returns the re-issue of the restore, as the head driver does
/// (`generic::receive_head`). No Rholang receive is persistent and peeks: the normalizer gives
/// each receive one arrow.
pub fn receive<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: ConsumeOp,
    ord: i64,
) -> Result<Option<SpaceReissue>, SpaceError> {
    // The driver gives every element the `ord` 0 and re-issues it with no carried order, which
    // keeps the identity only without a counter (decision 43).
    // A scan discipline has no counter. The check fails closed, because the P5 completeness
    // rule allows no assertion in code that is not a test.
    if D::USES_COUNTER {
        return Err(SpaceError::Inconsistent(
            "a scan discipline uses no counter",
        ));
    }
    if let Some(reissue) = open_plan(discipline, cx, OpView::Consume(&op))? {
        return Ok(Some(reissue));
    }
    let continuation =
        record::wrap_continuation_from_parts(ord, &op.body, &op.guard, op.seal.as_ref())?;
    let peeks = peek_set(op.peek);
    // Added by decision 102 (plan v4 C5.1 and C5.6): the consume that the receive stages, its
    // park and its one-bind fire alike. Its recorded row orders the picks of replay (CR-4) and
    // decides its fires (rule R5).
    let source = cx.receive_source(&op, &continuation);
    loop {
        let Some(found) = first_bound_record(cx, &op.pattern, &source)? else {
            cx.check_capacity::<D>(Side::Waiters)?;
            cx.park(&op, continuation, peeks)?;
            return discipline.settle_after(cx, OpView::Consume(&op));
        };
        let class = class_of(discipline, cx, &op, found)?;
        // The theory of the space checks the stored record after the guard (P7, TH-6). A set
        // class is one value (F5), so the check of its first member decides the class.
        let stored = StoredMatch {
            payload: &class.payload,
            captures: &class.first.matched,
        };
        if !cx.admits(&continuation, &class.first.matched, &[stored])? {
            cx.check_capacity::<D>(Side::Waiters)?;
            cx.park(&op, continuation, peeks)?;
            return discipline.settle_after(cx, OpView::Consume(&op));
        }
        match cx.excludes(RSpaceOperationSource::Consume(&source), &source, &[&class
            .first
            .record
            .source])
        {
            false => {}
            true => {
                cx.check_capacity::<D>(Side::Waiters)?;
                cx.park(&op, continuation, peeks)?;
                return discipline.settle_after(cx, OpView::Consume(&op));
            }
        }
        // Added by decision 124 (L6, CR30 D-b): the fire takes the lease of the stored datum
        // that the check proved.
        cx.lease_stored(1);
        let spent = !op.persistent;
        let stays = op.peek || class.persistent;
        // Rule E (decision 45): the peek fire removes a non-persistent record, as the host COMM
        // does, and RESTORE-SCAN sends the record again right after the fire.
        let restored = match (op.peek, class.first.record.persist) {
            (true, false) => Some(class.first.record.a.clone()),
            (true, true) | (false, _) => None,
        };
        let step = cx.rounds().after_fire(spent, stays);
        match step {
            FireStep::Continue => {
                let fired = continuation.clone();
                fire_class(discipline, cx, &op, fired, peeks.clone(), class)?;
                if let Some(reissue) = restore_in(discipline, cx, restored, &op)? {
                    return Ok(Some(reissue));
                }
            }
            FireStep::Done => {
                fire_class(discipline, cx, &op, continuation, peeks, class)?;
                if let Some(reissue) = restore_in(discipline, cx, restored, &op)? {
                    return Ok(Some(reissue));
                }
                return discipline.settle_after(cx, OpView::Consume(&op));
            }
            FireStep::Reissue(cause) => {
                fire_class(discipline, cx, &op, continuation, peeks, class)?;
                if let Some(reissue) = restore_in(discipline, cx, restored, &op)? {
                    return Ok(Some(reissue));
                }
                return Ok(Some(receive_reissue(op, cause)));
            }
        }
    }
}

/// Added by decision 124 (plan v4 C7.11, rule CR-31, rulings RADD2 1.1, RADD2v2 7.1 and 7.3):
/// the re-issue of the receive `op` for `cause`, at the round cap or at a divergent pair. The
/// receive runs again as the program issued it. A scan discipline has no counter, so the
/// re-issue carries no order (decision 43, `reissued_without_order`).
fn receive_reissue(op: ConsumeOp, cause: ReissueCause) -> SpaceReissue {
    SpaceReissue {
        op: reissued_without_order(SpaceOp::Consume(op)),
        cause,
        precharged: false,
    }
}

/// The restore plan of a scan discipline outside a receive of this driver: RESTORE-SCAN of
/// `record` with the fire count of its transaction (decision 45, Rule E, I-21).
///
/// The engine calls `Discipline::restore` only from the head driver, which a scan discipline
/// does not use. The plan has no operation, so it cannot build the re-issue of the record. It
/// fails with `Inconsistent` at the round cap or at a divergent pair. Rule R6 (ruling B9)
/// commits the operations that the plan staged before the error.
pub fn restore<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    record: ListParWithRandom,
) -> Result<Option<SpaceReissue>, SpaceError> {
    // The driver gives every element the `ord` 0 and re-issues it with no carried order, which
    // keeps the identity only without a counter (decision 43).
    // A scan discipline has no counter. The check fails closed, because the P5 completeness
    // rule allows no assertion in code that is not a test.
    if D::USES_COUNTER {
        return Err(SpaceError::Inconsistent(
            "a scan discipline uses no counter",
        ));
    }
    restore_scan(discipline, cx, record, None)
}

/// The element in flight of OFFER-SCAN: the datum of a produce, or a record that a consume-side
/// peek removed. Every fire of the offer stages its record and its identity, issued by `issuer`
/// (decision D17).
struct InFlight {
    /// The record: the envelope with the order, then the payload.
    record: ListParWithRandom,
    /// The identity of the produce of the record.
    source: Produce,
    /// True for a persistent datum.
    persist: bool,
    /// Who issues the record: the plan for the datum of a send, and a removal for a restore.
    issuer: Issuer,
    /// The stored seal of the job, which the retires after a fire carry (cost mapping C1.3).
    seal: Option<SealRecordProto>,
}

/// The end of OFFER-SCAN.
enum OfferEnd {
    /// The element is stored, or a fire spent it.
    Settled,
    /// The element is still in flight, and its operation re-issues with this cause.
    Reissue(ReissueCause),
}

/// A waiter that an offer fires: its copy, and the values that it binds. Changed by decision 102
/// (decision 119 S4).
struct FoundWaiter {
    waiter: ParWaiter,
    matched: ListParWithRandom,
}

/// A record that the pattern of a receive binds: its index in the staged view, its payload, and
/// the values that it binds. Changed by decision 102 (decision 119 S4).
struct FoundRecord {
    index: usize,
    payload: ListParWithRandom,
    matched: ListParWithRandom,
}

/// Added by decision 102 (decision 119 G1, decision 101): the class of a receive fire.
struct ReceiveClass {
    /// The member that the fire binds: the first member of the class in DR-75 order, or the
    /// found record for a peek or for a record without a class.
    first: Member,
    /// The payload of `first`, which the theory of the space checks (P7, TH-6).
    payload: ListParWithRandom,
    /// True when a member of the class is persistent, so the class stays (CR-9).
    persistent: bool,
    /// The retire of the other members of the class: `Some` for a receive that does not peek a
    /// record with a class (RETIRE-CLASS), and `None` otherwise.
    retiring: Option<Retiring>,
}

/// A member of the class that a receive fire binds: the copy of the record, the values that it
/// binds, and its index in the staged view. The VectorDB discipline fires the members of a list
/// with it (P6).
pub(crate) struct Member {
    pub(crate) record: ParDatum,
    pub(crate) matched: ListParWithRandom,
    pub(crate) view_index: i32,
}

/// The class that an offer or a receive retires, and what its retire continuations need: the
/// key, the hash of the key, the random state of the retires, and the stored seal of the job
/// (cost mapping C1.3). Changed by decision 102 (decision 119 G1, decision 101): a receive that
/// does not peek retires the other members of its class too.
struct Retiring {
    key: Vec<u8>,
    key_hash: Blake2b256Hash,
    random: Blake2b512Random,
    seal: Option<SealRecordProto>,
}

/// OFFER-SCAN of `element`, whose payload is `payload`, on the fire count of its transaction
/// (`Cx::rounds`, I-21). It returns whether the element settled or must re-issue. A fire that
/// the plan may not stage ([`Cx::excludes`], rules R5 and R7) stores the element after the
/// checks of the fire. Then the offer ends (decision D18).
fn offer_scan<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    element: InFlight,
    payload: &ListParWithRandom,
) -> Result<OfferEnd, SpaceError> {
    let data = cx.data_channel();
    let mut class: Option<Option<Retiring>> = None;
    loop {
        let Some(found) = first_admitting_waiter(cx, payload, &element.source)? else {
            cx.check_capacity::<D>(Side::Data)?;
            cx.store_on(data, element.record, element.persist, element.issuer)?;
            return Ok(OfferEnd::Settled);
        };
        let FoundWaiter { waiter, matched } = found;
        let peeks = !waiter.peeks.is_empty();
        let spent = !element.persist && !peeks;
        let stays = waiter.persist;
        // A peek waiter takes no datum, so its fire retires nothing (decision 37).
        let retiring = match peeks {
            true => None,
            false => {
                let cached = match class.take() {
                    Some(cached) => cached,
                    None => retiring_of(discipline, payload, &element)?,
                };
                class.insert(cached).as_ref()
            }
        };
        match cx.excludes(
            RSpaceOperationSource::Produce(&element.source),
            &waiter.source,
            &[&element.source],
        ) {
            false => {}
            true => {
                cx.check_capacity::<D>(Side::Data)?;
                cx.store_on(data, element.record, element.persist, element.issuer)?;
                return Ok(OfferEnd::Settled);
            }
        }
        let fire = OfferFire {
            persistent: element.persist,
            waiter,
            matched,
            // Added by decision 102 (plan v4 C7.22): OFFER-SCAN offers an element in flight: the
            // element of a send or a restored record.
            offered: Offered::InFlight,
        };
        let step = cx.rounds().after_fire(spent, stays);
        match step {
            FireStep::Continue => {
                let staged = element.record.clone();
                let removed = element.record.clone();
                let source = element.source.clone();
                cx.fire_offer_on(data, fire, staged, removed, source, element.issuer)?;
                if let Some(retiring) = retiring {
                    retire_class(discipline, cx, retiring)?;
                }
            }
            FireStep::Done => {
                let removed = element.record.clone();
                cx.fire_offer_on(
                    data,
                    fire,
                    element.record,
                    removed,
                    element.source,
                    element.issuer,
                )?;
                if let Some(retiring) = retiring {
                    retire_class(discipline, cx, retiring)?;
                }
                return Ok(OfferEnd::Settled);
            }
            FireStep::Reissue(cause) => {
                let removed = element.record.clone();
                cx.fire_offer_on(
                    data,
                    fire,
                    element.record,
                    removed,
                    element.source,
                    element.issuer,
                )?;
                if let Some(retiring) = retiring {
                    retire_class(discipline, cx, retiring)?;
                }
                return Ok(OfferEnd::Reissue(cause));
            }
        }
    }
}

/// The class of the payload `payload` of the offered `element`, with the random state and the
/// seal of its retires, or `None` without a class. The retires of an offer derive their random
/// state from the record of the element (`RandomPurpose::Retire`). They carry the stored seal of
/// the job (cost mapping C1.3).
fn retiring_of<D: ScanDiscipline>(
    discipline: &D,
    payload: &ListParWithRandom,
    element: &InFlight,
) -> Result<Option<Retiring>, SpaceError> {
    let Some(key) = discipline.class_key(&payload.pars)? else {
        return Ok(None);
    };
    let key_hash = bincode_digest(&key)?;
    let random =
        RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&element.record.random_state));
    Ok(Some(Retiring {
        key,
        key_hash,
        random,
        seal: element.seal.clone(),
    }))
}

/// The first waiter of the collection whose pattern binds `payload` and whose guard admits the
/// bound values. The waiters come in the pick order of the element whose produce is `source`.
/// A waiter whose guard refuses is skipped (decision 37). So replay, which tries the recorded
/// waiter first, never fires a waiter whose guard refused in play (CR-14). The pattern of each
/// tested waiter is copied and matched once, and only a waiter that binds is copied whole.
/// Changed by decision 102 (plan v4 C5.1, rules CR-1 and CR-4).
fn first_admitting_waiter(
    cx: &mut Cx<'_, '_>,
    payload: &ListParWithRandom,
    source: &Produce,
) -> Result<Option<FoundWaiter>, SpaceError> {
    let data = cx.data_channel();
    let order = cx.pick_waiter_order(data, RSpaceOperationSource::Produce(source))?;
    for &index in &order {
        let pattern = {
            let waiter = waiter_at(cx, index)?;
            let [pattern] = waiter.patterns.as_slice() else {
                return Err(SpaceError::Inconsistent(
                    "a waiting continuation of a collection has several binds",
                ));
            };
            pattern.clone()
        };
        let Some(matched) = cx.bind(&pattern, payload) else {
            continue;
        };
        let waiter = waiter_at(cx, index)?.clone();
        // The element is in flight, so the theory checks no stored data here (P7, TH-6).
        if cx.admits(&waiter.continuation, &matched, &[])? {
            return Ok(Some(FoundWaiter { waiter, matched }));
        }
    }
    Ok(None)
}

/// The first record of the collection whose payload `pattern` binds, in the pick order of the
/// receive whose consume is `source`. The payload of each tested record is decoded and matched
/// once. Nothing is copied whole. Changed by decision 102 (plan v4 C5.1, rules CR-1 and CR-4).
fn first_bound_record(
    cx: &mut Cx<'_, '_>,
    pattern: &BindPattern,
    source: &Consume,
) -> Result<Option<FoundRecord>, SpaceError> {
    let data = cx.data_channel();
    let order = cx.pick_data_order(data, RSpaceOperationSource::Consume(source))?;
    for &index in &order {
        let payload = record::unwrap_datum(&record_at(cx, index)?.a)?.datum;
        if let Some(matched) = cx.bind(pattern, &payload) {
            return Ok(Some(FoundRecord {
                index,
                payload,
                matched,
            }));
        }
    }
    Ok(None)
}

/// The class that the receive `op` binds with the record `found`. For a peek or for a record
/// without a class it is `found` alone. Otherwise it is every stored member of the class of
/// `found`, `found` included, in DR-75 order. The fire binds the first member with its own
/// values, and RETIRE-CLASS retires the other members that are not persistent (CR-13).
///
/// Only the first member is bound and copied. The retires derive their random state from the
/// random state of the receive (`RandomPurpose::Retire`). They carry the stored seal of its job
/// (cost mapping C1.3). Changed by decision 102 (decision 119 G1, rule CR-12, decision 101).
fn class_of<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: &ConsumeOp,
    found: FoundRecord,
) -> Result<ReceiveClass, SpaceError> {
    let FoundRecord {
        index,
        payload,
        matched,
    } = found;
    let key = match op.peek {
        true => None,
        false => discipline.class_key(&payload.pars)?,
    };
    let Some(key) = key else {
        let first = member_at(cx, index, matched)?;
        let persistent = first.record.persist;
        return Ok(ReceiveClass {
            first,
            payload,
            persistent,
            retiring: None,
        });
    };
    let key_hash = bincode_digest(&key)?;
    let data = cx.data_channel();
    // Added by decision 102 (plan v4 C5.7): kept DR-75, because G1 fires the DR-75-first member.
    let order = cx.canonical_data_order(data)?;
    let mut first_index: Option<usize> = None;
    let mut persistent = false;
    for &other in &order {
        let (member_persist, member_key) = {
            let stored = record_at(cx, other)?;
            let member_payload = record::unwrap_datum(&stored.a)?.datum;
            (stored.persist, discipline.class_key(&member_payload.pars)?)
        };
        let Some(member_key) = member_key else {
            continue;
        };
        if !same_class(&key, &key_hash, &member_key)? {
            continue;
        }
        persistent = persistent || member_persist;
        first_index = first_index.or(Some(other));
    }
    let (first, payload) = match first_index {
        Some(first) if first == index => (member_at(cx, index, matched)?, payload),
        Some(first) => {
            let member_payload = record::unwrap_datum(&record_at(cx, first)?.a)?.datum;
            let member_matched =
                cx.bind(&op.pattern, &member_payload)
                    .ok_or(SpaceError::Inconsistent(
                        "a member of a class does not bind the pattern of its representative",
                    ))?;
            (member_at(cx, first, member_matched)?, member_payload)
        }
        None => {
            return Err(SpaceError::Inconsistent(
                "a found record is not a member of its own class",
            ));
        }
    };
    let random = RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&op.body.random_state));
    let retiring = Retiring {
        key,
        key_hash,
        random,
        seal: op.stored.clone(),
    };
    Ok(ReceiveClass {
        first,
        payload,
        persistent,
        retiring: Some(retiring),
    })
}

/// Added by decision 102 (decision 119 G1): the member at `index` of the staged view, which
/// binds the values `matched`.
fn member_at(
    cx: &mut Cx<'_, '_>,
    index: usize,
    matched: ListParWithRandom,
) -> Result<Member, SpaceError> {
    Ok(Member {
        record: record_at(cx, index)?.clone(),
        matched,
        view_index: view_index(index)?,
    })
}

/// Stages the consume fire of the receive `op` with the continuation `continuation` and the
/// peek set `peeks` over `[D]`, with the first member of `class` as its one bind. Then a
/// receive that does not peek a record with a class retires the other members of the class
/// that are not persistent, in DR-75 order (RETIRE-CLASS), as the offer side does. A retire is
/// not a fire round.
///
/// Changed by decision 102 (decision 119 G1, decision 101, rule CR-13).
fn fire_class<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    op: &ConsumeOp,
    continuation: TaggedContinuation,
    peeks: BTreeSet<i32>,
    class: ReceiveClass,
) -> Result<(), SpaceError> {
    let ReceiveClass {
        first, retiring, ..
    } = class;
    let Member {
        record,
        matched,
        view_index,
    } = first;
    let fire = ReceiveFire {
        head: record,
        matched,
        view_index,
    };
    cx.fire_receive(op, fire, continuation, peeks)?;
    match retiring {
        Some(retiring) => retire_class(discipline, cx, &retiring),
        None => Ok(()),
    }
}

/// The candidate of a stored member on `channel`: the record moves into the candidate, with the
/// values that it binds, its size and its index in the staged view.
pub(crate) fn stored_candidate(channel: Par, member: Member) -> ParCandidate {
    let Member {
        record:
            Datum {
                a,
                persist,
                source,
                size,
            },
        matched,
        view_index,
    } = member;
    ConsumeCandidate {
        channel,
        datum: Datum {
            a: matched,
            persist,
            source,
            size,
        },
        removed_datum: a.into(),
        datum_index: view_index,
    }
}

/// RESTORE-SCAN of `restored`, the record that a peek fire of the receive `op` removed, on the
/// fire count of the transaction of the receive (I-21). No restore is a no-op.
fn restore_in<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    restored: Option<ListParWithRandom>,
    op: &ConsumeOp,
) -> Result<Option<SpaceReissue>, SpaceError> {
    match restored {
        Some(record) => restore_scan(discipline, cx, record, Some(op)),
        None => Ok(None),
    }
}

/// RESTORE-SCAN: OFFER-SCAN of `record`, which a consume-side peek removed, as the host sends a
/// peeked datum again (decision 45, Rule E). The second send is not persistent. Its identity is
/// `Produce::create(D, record, false)`, which equals the identity of the stored record. It is
/// issued as a removed record (`Issuer::Removed`, decision D17). Its retires carry the stored seal
/// of the receive `origin`, or the seal of the record without a receive (cost mapping C1.3).
///
/// At the round cap or a divergent pair, it re-issues the produce of the payload with the channel
/// of the receive `origin`. Without a receive it fails with `Inconsistent`. A plan opens below the
/// round cap and continues only below it. So only the second send can meet a full transaction,
/// because the fire of the receive can be the last one (I-21). Then the second send re-issues
/// before it fires.
fn restore_scan<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    record: ListParWithRandom,
    origin: Option<&ConsumeOp>,
) -> Result<Option<SpaceReissue>, SpaceError> {
    let payload = record::unwrap_datum(&record)?.datum;
    let source = Produce::create(cx.data_channel(), &record, false);
    let seal = match origin {
        Some(op) => op.stored.clone(),
        None => record.seal.clone(),
    };
    let element = InFlight {
        record,
        source,
        persist: false,
        issuer: Issuer::Removed,
        seal,
    };
    let end = match cx.rounds().fired() < FIRE_ROUND_CAP {
        true => offer_scan(discipline, cx, element, &payload)?,
        false => OfferEnd::Reissue(ReissueCause::RoundCap),
    };
    match end {
        OfferEnd::Settled => Ok(None),
        OfferEnd::Reissue(cause) => match origin {
            Some(op) => {
                let send = restored_send(op, payload)?;
                Ok(Some(cx.reissue(SpaceOp::Produce(send), cause)))
            }
            None => Err(SpaceError::Inconsistent(
                "a restore outside a receive cannot re-issue its record",
            )),
        },
    }
}

/// RETIRE-CLASS: stages the retire of each stored member of the class of `retiring` that is not
/// persistent, in canonical order (decision 37, decision 41), on the collection of the operation
/// ([`retire_class_on`]).
fn retire_class<D: ScanDiscipline>(
    discipline: &D,
    cx: &mut Cx<'_, '_>,
    retiring: &Retiring,
) -> Result<(), SpaceError> {
    let data = cx.data_channel();
    retire_class_on(
        cx,
        data,
        &retiring.key,
        &retiring.key_hash,
        &retiring.random,
        retiring.seal.as_ref(),
        |payload| discipline.class_key(payload),
    )
}

/// RETIRE-CLASS on the collection whose data channel is `channel`. It stages the retire of each
/// stored member of the class `key` that is not persistent, in canonical order. `key_hash` is
/// the hash of `key`, and `class_key` gives the class of a stored payload. Each retire is the
/// consume of `K_retire(m)` over `[channel]` with the record `m`. It carries the random state
/// `random` and the seal `seal`. It is never dispatched, and it is not a fire round.
///
/// A persistent member stays, because a COMM never removes a persistent record. A retire
/// locates its member again before it stages, because each retire removes a record. The join
/// engine retires the classes of the binds of a join fire with it (P5c).
pub(crate) fn retire_class_on(
    cx: &mut Cx<'_, '_>,
    channel: &Par,
    key: &[u8],
    key_hash: &Blake2b256Hash,
    random: &Blake2b512Random,
    seal: Option<&SealRecordProto>,
    class_key: impl Fn(&[Par]) -> Result<Option<Vec<u8>>, SpaceError>,
) -> Result<(), SpaceError> {
    // Added by decision 102 (plan v4 C5.7): kept DR-75, because RETIRE-CLASS reads the store
    // after the fire.
    let order = cx.canonical_data_order(channel)?;
    let mut members: Vec<(ParDatum, ListParWithRandom)> = Vec::new();
    for &index in &order {
        // A COMM never removes a persistent record, so a persistent member is not decoded.
        let payload = {
            let stored = record_on(cx, channel, index)?;
            match stored.persist {
                true => None,
                false => Some(record::unwrap_datum(&stored.a)?.datum),
            }
        };
        let Some(payload) = payload else {
            continue;
        };
        let Some(member_key) = class_key(&payload.pars)? else {
            continue;
        };
        if !same_class(key, key_hash, &member_key)? {
            continue;
        }
        let member = record_on(cx, channel, index)?.clone();
        members.push((member, payload));
    }
    for (member, payload) in members {
        let index = located(cx, channel, &member.source.hash)?;
        let matched = cx
            .bind(&RETIRE_PATTERN, &payload)
            .ok_or(SpaceError::Inconsistent(
                "a retired member does not bind the retire pattern",
            ))?;
        let continuation = retire_continuation(&member.source.hash, random, seal.cloned());
        let mut channels = Vec::<Par>::with_capacity(1);
        channels.push(channel.clone());
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push((*RETIRE_PATTERN).clone());
        let mut candidates = Vec::<ParCandidate>::with_capacity(1);
        candidates.push(stored_candidate(channel.clone(), Member {
            record: member,
            matched,
            view_index: view_index(index)?,
        }));
        cx.retire(channels, patterns, continuation, candidates)?;
    }
    Ok(())
}

/// True when the key `other` equals `key`, whose hash is `key_hash` (DR-90): the hashes are
/// compared first, and the full keys only when the hashes are equal.
pub(crate) fn same_class(
    key: &[u8],
    key_hash: &Blake2b256Hash,
    other: &[u8],
) -> Result<bool, SpaceError> {
    let other_hash = bincode_digest(other)?;
    match *key_hash == other_hash {
        false => Ok(false),
        true => Ok(key == other),
    }
}

/// The index in the staged view of `channel` of the first record whose source hash is `hash`.
/// Two records with one source hash are byte-identical, so either one is the member.
pub(crate) fn located(
    cx: &mut Cx<'_, '_>,
    channel: &Par,
    hash: &Blake2b256Hash,
) -> Result<usize, SpaceError> {
    let records = cx.data_on(channel)?;
    for (index, stored) in records.iter().enumerate() {
        if stored.source.hash == *hash {
            return Ok(index);
        }
    }
    Err(SpaceError::Inconsistent(
        "a member of a class is absent from the staged view",
    ))
}

/// The record at `index` of the staged view of the collection.
fn record_at<'v>(cx: &'v mut Cx<'_, '_>, index: usize) -> Result<&'v ParDatum, SpaceError> {
    cx.data()?
        .get(index)
        .map(|record| &**record)
        .ok_or(SpaceError::Inconsistent(
            "a canonical index is outside the staged view",
        ))
}

/// The record at `index` of the staged view of `channel`.
fn record_on<'v>(
    cx: &'v mut Cx<'_, '_>,
    channel: &Par,
    index: usize,
) -> Result<&'v ParDatum, SpaceError> {
    cx.data_on(channel)?
        .get(index)
        .map(|record| &**record)
        .ok_or(SpaceError::Inconsistent(
            "a canonical index is outside the staged view",
        ))
}

/// The waiting continuation at `index` of the staged view of the collection.
fn waiter_at<'v>(cx: &'v mut Cx<'_, '_>, index: usize) -> Result<&'v ParWaiter, SpaceError> {
    cx.waiters()?
        .get(index)
        .map(|waiter| &**waiter)
        .ok_or(SpaceError::Inconsistent(
            "a canonical index is outside the staged view",
        ))
}

/// The index `index` of the staged view as the index of a candidate.
pub(crate) fn view_index(index: usize) -> Result<i32, SpaceError> {
    i32::try_from(index).map_err(|_| SpaceError::Inconsistent("a record index exceeds i32"))
}

#[cfg(test)]
mod tests {
    // Added by decision 124 (plan v4 C7.11, ruling RADD2 1.3): the plans no longer import the
    // map and the collection key (`restored_send` moved to SETTLE), and the tests use both.
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::var::VarInstance;
    use models::rhoapi::{EEq, EVar, Expr, Var};
    use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
    use models::rust::utils::{new_freevar_par, new_gint_par, new_gstring_par};
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::ISpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::SpaceStoreHandle;
    use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, COMM};
    use serde::Serialize;

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::charges::JobCharges;
    use crate::rust::interpreter::reified::costs::FIRE_ROUND_CAP;
    use crate::rust::interpreter::spaces::agent::{
        run_op, SpaceAgent, SpaceCreation, SpaceEnv, SpaceOutcome,
    };
    // Added by decision 138: the window of a discipline without the query window.
    use crate::rust::interpreter::spaces::disciplines::query::NoQueryWindow;
    use crate::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
    use crate::rust::interpreter::spaces::generic::{
        begin_collection, prepare_collection_op, CollectionTxn, GenericSpace, Ordered, OuterStore,
    };
    // Added by decision 124 (plan v4 C7.11, ruling RADD2 1.3): see the map above.
    use crate::rust::interpreter::spaces::namespace::CollectionKey;
    use crate::rust::interpreter::spaces::namespace::{self, Durability, NativeSpace, SID_LEN};
    use crate::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
    use crate::rust::interpreter::spaces::record::bincode_bytes;
    // Added by decision 102 (plan v4 C5): the scripted replay of the pick tests.
    use crate::rust::interpreter::spaces::test_support::{
        recorded, replaying, replaying_rows, ScriptedRow, ScriptedSource,
    };
    use crate::rust::interpreter::spaces::types::config::SpaceConfig;
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    /// The head of a test discipline: the least `(ord, bytes)`, which the scan driver never uses.
    fn least_head<T: Serialize>(
        side: Side,
        entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        QueueDiscipline.head(side, entries)
    }

    /// A scan discipline whose class key is the bincode of the payload, so two records
    /// with equal payloads are one class. It exercises RETIRE-CLASS and the class fire of the
    /// driver, which the set discipline reuses (P5a). The SET batch owns the real set key.
    /// Changed by decision 102 (decision 119 G1, decision 101): the class fire is one bind of the
    /// first member, and RETIRE-CLASS follows. It declares its first operation as the bag and the
    /// set do (rule R0).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Classed;

    impl Discipline for Classed {
        const NAME: &'static str = "classed";
        const USES_COUNTER: bool = false;
        const SEND_PARAMS: &'static [&'static str] = &[];
        /// Added by decision 138: the test discipline has no query window.
        type Window = NoQueryWindow;

        fn head<T: Serialize>(
            &self,
            side: Side,
            entries: &[Ordered<'_, T>],
        ) -> Result<Option<usize>, SpaceError> {
            least_head(side, entries)
        }

        fn reaches_head(&self, _side: Side, _queued: usize) -> bool { true }

        fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
            QueueDiscipline.precedes(side, ord, head)
        }

        fn offer(
            &self,
            cx: &mut Cx<'_, '_>,
            op: ProduceOp,
            ord: i64,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            offer(self, cx, op, ord)
        }

        fn receive(
            &self,
            cx: &mut Cx<'_, '_>,
            op: ConsumeOp,
            ord: i64,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            receive(self, cx, op, ord)
        }

        fn restore(
            &self,
            cx: &mut Cx<'_, '_>,
            record: ListParWithRandom,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            restore(self, cx, record)
        }

        fn declared(
            &self,
            _config: &SpaceConfig,
            data: &Par,
            op: &SpaceOp,
        ) -> Result<Option<FirstRow>, SpaceError> {
            Ok(super::declared(data, op))
        }
    }

    impl ScanDiscipline for Classed {
        fn class_key(&self, payload: &[Par]) -> Result<Option<Vec<u8>>, SpaceError> {
            Ok(Some(bincode_bytes(payload)?))
        }
    }

    /// A scan discipline that calls the standalone [`restore`] from its receive plan. A receive
    /// whose body is the integer `v` restores the record of `v`, with the random state of the
    /// body, instead of a receive. Every other receive is RECEIVE-SCAN. The engine never calls
    /// the standalone restore of a scan discipline, so only this harness reaches it.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Restorer;

    impl Discipline for Restorer {
        const NAME: &'static str = "restorer";
        const USES_COUNTER: bool = false;
        const SEND_PARAMS: &'static [&'static str] = &[];
        /// Added by decision 138: the test discipline has no query window.
        type Window = NoQueryWindow;

        fn head<T: Serialize>(
            &self,
            side: Side,
            entries: &[Ordered<'_, T>],
        ) -> Result<Option<usize>, SpaceError> {
            least_head(side, entries)
        }

        fn reaches_head(&self, _side: Side, _queued: usize) -> bool { true }

        fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
            QueueDiscipline.precedes(side, ord, head)
        }

        fn offer(
            &self,
            cx: &mut Cx<'_, '_>,
            op: ProduceOp,
            ord: i64,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            offer(self, cx, op, ord)
        }

        fn receive(
            &self,
            cx: &mut Cx<'_, '_>,
            op: ConsumeOp,
            ord: i64,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            let restored = match op.body.body.as_ref().map(|body| body.exprs.as_slice()) {
                Some(
                    [Expr {
                        expr_instance: Some(ExprInstance::GInt(value)),
                    }],
                ) => Some(*value),
                _ => None,
            };
            match restored {
                Some(value) => {
                    let datum = ListParWithRandom {
                        pars: vec![int(value)],
                        random_state: op.body.random_state.clone(),
                        seal: None,
                    };
                    self.restore(cx, record::wrap_datum(0, &datum))
                }
                None => receive(self, cx, op, ord),
            }
        }

        fn restore(
            &self,
            cx: &mut Cx<'_, '_>,
            record: ListParWithRandom,
        ) -> Result<Option<SpaceReissue>, SpaceError> {
            restore(self, cx, record)
        }
    }

    impl ScanDiscipline for Restorer {}

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    const SPACE: NativeSpace = NativeSpace {
        sid: [13; SID_LEN],
        durability: Durability::Durable,
    };

    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    fn channel() -> Par { new_gstring_par("scan".to_string(), Vec::new(), false) }

    fn key() -> CollectionKey { CollectionKey::of_channel(&channel()).expect("a key") }

    fn data() -> Par { namespace::gprivate(namespace::data_channel(SPACE, &key())) }

    /// A fresh space of the family `hashmap:D` over an in-memory play space.
    async fn fixture<D: Discipline>() -> (ParRSpace, SpaceEnv) {
        let mut stores = InMemoryStoreManager::new();
        let space = ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        let env = SpaceEnv {
            store: SpaceStoreHandle::new(space.clone()),
            cost: CostManager::new(Cost::create(10_000_000, "scan driver test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        };
        let config = SpaceConfig::new(
            SPACE.sid,
            HashMapOuter::NAME,
            D::NAME,
            SpaceQualifier::Default,
        )
        .to_par();
        let creation = SpaceCreation {
            space: SPACE,
            config,
            handle_pattern: retire_pattern(),
            handle_continuation:
                crate::rust::interpreter::spaces::test_support::handle_continuation(),
            random: Blake2b512Random::create_from_bytes(b"scan factory call"),
            stored: None,
            family: SpaceFactoryUrn {
                outer: SpaceOuter::HashMap,
                inner: SpaceInner::Bag,
            },
        };
        GenericSpace::<HashMapOuter, D>::default()
            .prepare_create(&env, creation)
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        space.take_event_log().await;
        (space, env)
    }

    async fn run<D: Discipline>(env: &SpaceEnv, op: SpaceOp) -> Result<SpaceOutcome, SpaceError> {
        run_op(&GenericSpace::<HashMapOuter, D>::default(), env, op).await
    }

    /// A send of `value` whose random state comes from `salt`.
    fn send(value: i64, salt: u64, persistent: bool) -> ProduceOp {
        ProduceOp {
            space: SPACE,
            key: key(),
            channel: channel(),
            data: ListParWithRandom {
                pars: vec![int(value)],
                random_state: Blake2b512Random::create_from_bytes(
                    format!("scan send {value} {salt}").as_bytes(),
                )
                .to_bytes(),
                seal: None,
            },
            persistent,
            params: BTreeMap::new(),
            reissued_ord: None,
        }
    }

    /// The source hash of the record of `op`, the key of the canonical order of the records.
    fn record_hash(op: &ProduceOp) -> Blake2b256Hash {
        Produce::create(&data(), &record::wrap_datum(0, &op.data), op.persistent).hash
    }

    /// Sends of `(value, persistent)` whose records follow each other in canonical order. The
    /// salts are searched in a fixed order, so the sends are the same in every run.
    fn ordered_sends(entries: &[(i64, bool)]) -> Vec<ProduceOp> {
        let mut sends: Vec<ProduceOp> = Vec::with_capacity(entries.len());
        let mut salt = 0;
        for (value, persistent) in entries {
            loop {
                salt += 1;
                let candidate = send(*value, salt, *persistent);
                let follows = sends
                    .last()
                    .is_none_or(|last| record_hash(last) < record_hash(&candidate));
                if follows {
                    sends.push(candidate);
                    break;
                }
            }
        }
        sends
    }

    fn any() -> BindPattern {
        BindPattern {
            patterns: vec![new_freevar_par(0, Vec::new())],
            remainder: None,
            free_count: 1,
        }
    }

    fn exactly(value: i64) -> BindPattern {
        BindPattern {
            patterns: vec![int(value)],
            remainder: None,
            free_count: 0,
        }
    }

    /// The guard `x == value` over the one bound value `x`.
    fn equals(value: i64) -> Par {
        let bound = Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::EVarBody(EVar {
                    v: Some(Var {
                        var_instance: Some(VarInstance::BoundVar(0)),
                    }),
                })),
            }],
            ..Par::default()
        };
        Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::EEqBody(EEq {
                    p1: Some(bound),
                    p2: Some(int(value)),
                })),
            }],
            ..Par::default()
        }
    }

    /// A receive whose body is the string `name`.
    fn receive_op(name: &str, pattern: BindPattern, guard: Option<Par>, peek: bool) -> ConsumeOp {
        ConsumeOp {
            space: SPACE,
            key: key(),
            channel: channel(),
            pattern,
            body: ParWithRandom {
                body: Some(new_gstring_par(name.to_string(), Vec::new(), false)),
                random_state: Blake2b512Random::create_from_bytes(name.as_bytes()).to_bytes(),
            },
            persistent: false,
            peek,
            guard,
            query: None,
            seal: None,
            stored: None,
            reissued_ord: None,
        }
    }

    /// The receive of [`Restorer`] that restores the record of `value`.
    fn restore_op(value: i64) -> ConsumeOp {
        ConsumeOp {
            body: ParWithRandom {
                body: Some(int(value)),
                random_state: Blake2b512Random::create_from_bytes(b"restored").to_bytes(),
            },
            ..receive_op("unused", any(), None, false)
        }
    }

    /// The values of the records of the collection with their persist flags, sorted.
    async fn values(space: &ParRSpace) -> Vec<(i64, bool)> {
        let mut values: Vec<(i64, bool)> = space
            .get_data(&data())
            .await
            .iter()
            .map(|datum| {
                let record = record::unwrap_datum(&datum.a).expect("a datum record");
                let value = match record.datum.pars.as_slice() {
                    [Par { exprs, .. }] => match exprs.as_slice() {
                        [Expr {
                            expr_instance: Some(ExprInstance::GInt(value)),
                        }] => *value,
                        _ => panic!("a record of one number"),
                    },
                    _ => panic!("a record of one number"),
                };
                (value, datum.persist)
            })
            .collect();
        values.sort();
        values
    }

    /// The number of waiting continuations of the collection.
    async fn waiting(space: &ParRSpace) -> usize {
        space.get_waiting_continuations(vec![data()]).await.len()
    }

    /// The events of a log as `kind width` labels, with `peek` for a COMM with peeks.
    fn labels(log: &[Event]) -> Vec<String> {
        log.iter()
            .map(|event| match event {
                Event::IoEvent(IOEvent::Produce(_)) => "produce".to_string(),
                Event::IoEvent(IOEvent::Consume(consume)) => {
                    format!("consume {}", consume.channel_hashes.len())
                }
                Event::Comm(comm) => match comm.peeks.is_empty() {
                    true => format!("comm {}", comm.consume.channel_hashes.len()),
                    false => format!("comm {} peek", comm.consume.channel_hashes.len()),
                },
            })
            .collect()
    }

    /// Runs each send of `sends` with the discipline `D`.
    async fn store_all<D: Discipline>(env: &SpaceEnv, sends: &[ProduceOp]) {
        for op in sends {
            run::<D>(env, SpaceOp::Produce(op.clone()))
                .await
                .expect("the send commits");
        }
    }

    /// Added by decision 102 (rule CR-1): the runs of a play test of a random pick, each on a
    /// fresh space. A pick of two candidates keeps one order in all runs with probability
    /// 2^-63.
    const PICK_RUNS: usize = 64;

    /// Added by decision 102 (rule CR-1, decision 37): the fresh spaces that
    /// [`parked_by_a_refused_pick`] tries. Each try parks with probability 1/3 or more, so no
    /// try parks with probability (2/3)^64, about 10^-11, or less.
    const PARK_TRIES: usize = 64;

    /// Added by decision 102 (rule CR-1, decision 37): a fresh space of the family `hashmap:D`
    /// that stores `stored` and holds the guarded receive `op` as a waiter. Play picks the
    /// record of a receive at random and checks the guard once, on the class of the pick. So
    /// the receive parks when its pick meets a record that the guard refuses, and it fires
    /// otherwise. A fire is the other allowed outcome, and the next try starts on a new space.
    async fn parked_by_a_refused_pick<D: Discipline>(
        stored: &[ProduceOp],
        op: &ConsumeOp,
    ) -> (ParRSpace, SpaceEnv) {
        for _ in 0..PARK_TRIES {
            let (space, env) = fixture::<D>().await;
            store_all::<D>(&env, stored).await;
            let outcome = run::<D>(&env, SpaceOp::Consume(op.clone()))
                .await
                .expect("the receive commits");
            match outcome.fires.as_slice() {
                [] => {
                    assert_eq!(waiting(&space).await, 1, "the receive parks");
                    space.take_event_log().await;
                    return (space, env);
                }
                [_] => continue,
                fires => panic!("a receive fires once or parks: {fires:?}"),
            }
        }
        panic!("no try of {PARK_TRIES} picks a record that the guard refuses");
    }

    /// Added by decision 102 (plan v4 C5): the open collection of the test space in a scripted
    /// replay ([`replaying`]) whose recorded row is `comms` for every source.
    async fn replay_collection(env: &SpaceEnv, comms: Option<Vec<COMM>>) -> CollectionTxn {
        let mut opened = begin_collection(&HashMapOuter, env, SPACE, &key(), &channel())
            .await
            .expect("phase A");
        opened.txn = replaying(opened.txn, comms);
        opened
    }

    /// Added by decision 102 (plan v4 C5): runs `op` with the discipline `D` in a scripted
    /// replay whose recorded row is `comms`, and commits it in the play store.
    async fn run_replaying<D: Discipline>(
        env: &SpaceEnv,
        comms: Option<Vec<COMM>>,
        op: SpaceOp,
    ) -> Result<SpaceOutcome, SpaceError> {
        let opened = replay_collection(env, comms).await;
        prepare_collection_op(&GenericSpace::<HashMapOuter, D>::default(), env, opened, op)
            .await?
            .commit()
            .await
    }

    /// Rule R0 of the replay design: runs `op` with the discipline `D` in a scripted replay that
    /// answers from the per-source rows `rows` ([`replaying_rows`]), and commits it in the play
    /// store. A source without a row has no recorded row, as the anchor of a declared plan has in
    /// an honest log.
    async fn run_replaying_rows<D: Discipline>(
        env: &SpaceEnv,
        rows: Vec<ScriptedRow>,
        op: SpaceOp,
    ) -> Result<SpaceOutcome, SpaceError> {
        let mut opened = begin_collection(&HashMapOuter, env, SPACE, &key(), &channel())
            .await
            .expect("phase A");
        opened.txn = replaying_rows(opened.txn, rows);
        prepare_collection_op(&GenericSpace::<HashMapOuter, D>::default(), env, opened, op)
            .await?
            .commit()
            .await
    }

    /// Added by decision 102 (plan v4 C5): the string body of `continuation`, which is the name
    /// of its receive in [`receive_op`].
    fn body_name(continuation: &TaggedContinuation) -> String {
        match &continuation.tagged_cont {
            Some(TaggedCont::ParBody(body)) => match body.body.as_ref() {
                Some(Par { exprs, .. }) => match exprs.as_slice() {
                    [Expr {
                        expr_instance: Some(ExprInstance::GString(name)),
                    }] => name.clone(),
                    _ => panic!("a body of one string: {continuation:?}"),
                },
                None => panic!("a body of one string: {continuation:?}"),
            },
            other => panic!("a body continuation: {other:?}"),
        }
    }

    #[test]
    fn scan_retire_continuation_has_the_member_body_and_the_retire_shape() {
        let source = Blake2b256Hash::new(b"member");
        let random = RandomPurpose::Retire.derive(&Blake2b512Random::create_from_bytes(b"op"));
        let seal = SealRecordProto {
            owner: vec![1; 32],
            kind: 1,
            origin: None,
        };
        let continuation = retire_continuation(&source, &random, Some(seal.clone()));
        assert_eq!(continuation.guard, None);
        assert_eq!(continuation.seal, Some(seal));
        match &continuation.tagged_cont {
            Some(TaggedCont::ParBody(body)) => {
                assert_eq!(
                    body.body,
                    Some(new_gbytearray_par(source.bytes(), Vec::new(), false))
                );
                assert_eq!(body.random_state, random.to_bytes());
            }
            other => panic!("a body continuation: {other:?}"),
        }
        let pattern = retire_pattern();
        assert!(pattern.patterns.is_empty());
        assert_eq!(pattern.free_count, 1);
        let other = retire_continuation(&Blake2b256Hash::new(b"other"), &random, None);
        assert_ne!(
            Consume::create(&vec![data()], &vec![pattern.clone()], &continuation, false).hash,
            Consume::create(&vec![data()], &vec![pattern], &other, false).hash,
            "two members give two retire identities under one random state"
        );
    }

    #[test]
    fn scan_same_class_is_the_equality_of_the_full_keys() {
        let key = vec![1, 2, 3];
        let key_hash = bincode_digest(&key).expect("the hash of the key");
        assert_eq!(same_class(&key, &key_hash, &[1, 2, 3]), Ok(true));
        assert_eq!(same_class(&key, &key_hash, &[1, 2, 4]), Ok(false));
        assert_eq!(same_class(&key, &key_hash, &[9, 9, 9]), Ok(false));
    }

    /// Added by decision 102 (decision 119 G1, decision 101, rules CR-12 and CR-13): a receive
    /// that does not peek binds the first member of the class in DR-75 order under every pick.
    /// The fire is one bind over `[D]`. The retire rows of the other members follow in DR-75
    /// order, with the retire random state of the receive and the stored seal of its job. A
    /// retire is not dispatched. Each run picks at random, on a fresh space.
    #[tokio::test]
    async fn scan_class_fire_binds_the_first_member_and_retires_the_others() {
        let members = ordered_sends(&[(1, false), (1, false), (1, false)]);
        let op = receive_op("k", exactly(1), None, false);
        let random =
            RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&op.body.random_state));
        let retire = |member: &ProduceOp| {
            Event::IoEvent(IOEvent::Consume(Consume::create(
                &vec![data()],
                &vec![retire_pattern()],
                &retire_continuation(&record_hash(member), &random, None),
                false,
            )))
        };
        for _ in 0..PICK_RUNS {
            let (space, env) = fixture::<Classed>().await;
            store_all::<Classed>(&env, &members).await;
            store_all::<Classed>(&env, &[send(2, 99, false)]).await;
            space.take_event_log().await;
            let outcome = run::<Classed>(&env, SpaceOp::Consume(op.clone()))
                .await
                .expect("the receive commits");
            let [fire] = outcome.fires.as_slice() else {
                panic!("one fire, and no retire is dispatched: {outcome:?}");
            };
            let [result] = fire.results.as_slice() else {
                panic!("the fire binds one member: {fire:?}");
            };
            assert_eq!(
                result.removed_datum,
                record::wrap_datum(0, &members[0].data),
                "the first member in DR-75 order is dispatched"
            );
            let log = space.take_event_log().await;
            assert_eq!(labels(&log), vec![
                "consume 1",
                "comm 1",
                "consume 1",
                "comm 1",
                "consume 1",
                "comm 1"
            ]);
            assert_eq!(log[2], retire(&members[1]));
            assert_eq!(log[4], retire(&members[2]));
            assert_eq!(values(&space).await, vec![(2, false)]);
        }
    }

    /// Added by decision 102 (decision 119 G1, rules CR-9 and CR-13): the fire binds the first
    /// member in DR-75 order also when it is persistent, and it stays. A persistent member has
    /// no retire row. Only the other members that are not persistent are retired.
    #[tokio::test]
    async fn scan_class_fire_retires_only_the_members_that_are_not_persistent() {
        let cases = [
            (ordered_sends(&[(1, false), (1, true), (1, false)]), 2),
            (ordered_sends(&[(1, true), (1, false)]), 1),
        ];
        let op = receive_op("k", exactly(1), None, false);
        let random =
            RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&op.body.random_state));
        for (members, retired) in &cases {
            for _ in 0..PICK_RUNS {
                let (space, env) = fixture::<Classed>().await;
                store_all::<Classed>(&env, members).await;
                space.take_event_log().await;
                let outcome = run::<Classed>(&env, SpaceOp::Consume(op.clone()))
                    .await
                    .expect("the receive commits");
                let [fire] = outcome.fires.as_slice() else {
                    panic!("one fire: {outcome:?}");
                };
                let [result] = fire.results.as_slice() else {
                    panic!("the fire binds one member: {fire:?}");
                };
                assert_eq!(
                    result.removed_datum,
                    record::wrap_datum(0, &members[0].data),
                    "the first member in DR-75 order is dispatched"
                );
                let log = space.take_event_log().await;
                assert_eq!(labels(&log), vec![
                    "consume 1",
                    "comm 1",
                    "consume 1",
                    "comm 1"
                ]);
                let retire = Consume::create(
                    &vec![data()],
                    &vec![retire_pattern()],
                    &retire_continuation(&record_hash(&members[*retired]), &random, None),
                    false,
                );
                assert_eq!(log[2], Event::IoEvent(IOEvent::Consume(retire)));
                assert_eq!(
                    values(&space).await,
                    vec![(1, true)],
                    "the persistent member stays"
                );
            }
        }
    }

    /// Added by decision 102 (rules CR-1 and CR-13, decision 45 Rule E): a peek binds its pick
    /// alone and retires nothing, and RESTORE-SCAN sends that record again. Play picks at
    /// random, so over the runs the peek binds and sends again each member of the class.
    #[tokio::test]
    async fn scan_class_peek_binds_and_restores_the_pick_only() {
        let members = ordered_sends(&[(1, false), (1, false)]);
        let mut restored = BTreeSet::<Blake2b256Hash>::new();
        for _ in 0..PICK_RUNS {
            let (space, env) = fixture::<Classed>().await;
            store_all::<Classed>(&env, &members).await;
            space.take_event_log().await;
            let outcome = run::<Classed>(
                &env,
                SpaceOp::Consume(receive_op("p", exactly(1), None, true)),
            )
            .await
            .expect("the peek commits");
            let [fire] = outcome.fires.as_slice() else {
                panic!("one fire: {outcome:?}");
            };
            let [result] = fire.results.as_slice() else {
                panic!("the peek binds one member: {fire:?}");
            };
            let log = space.take_event_log().await;
            assert_eq!(labels(&log), vec!["consume 1", "comm 1 peek", "produce"]);
            let sent = log
                .iter()
                .find_map(|event| match event {
                    Event::IoEvent(IOEvent::Produce(produce)) => Some(produce.hash.clone()),
                    _ => None,
                })
                .expect("the restore sends the record again");
            assert_eq!(
                sent,
                Produce::create(&data(), &result.removed_datum, false).hash,
                "the restore sends the bound record again"
            );
            assert_eq!(values(&space).await, vec![(1, false), (1, false)]);
            restored.insert(sent);
        }
        let every_member: BTreeSet<Blake2b256Hash> = members.iter().map(record_hash).collect();
        assert_eq!(restored, every_member, "the peek binds a random member");
    }

    /// Added by decision 102 (plan v4 C5.1, rule CR-4): in replay a receive binds first the
    /// record that the recorded COMM names, and then the other records in DR-75 order. Each
    /// record is named once, so one case binds a record that is not first in DR-75 order. The
    /// COMM names the consume of the receive, so rule R5 stages the fire.
    #[tokio::test]
    async fn scan_receive_binds_the_named_record_first_in_replay() {
        let stored = ordered_sends(&[(1, false), (2, false)]);
        let op = receive_op("k", any(), None, false);
        let continuation =
            record::wrap_continuation_from_parts(0, &op.body, &op.guard, op.seal.as_ref())
                .expect("a continuation record");
        let consume = Consume::create(
            &vec![data()],
            &vec![op.pattern.clone()],
            &continuation,
            false,
        );
        for (named, left) in [(0, 2), (1, 1)] {
            let (space, env) = fixture::<Restorer>().await;
            store_all::<Restorer>(&env, &stored).await;
            space.take_event_log().await;
            let produce =
                Produce::create(&data(), &record::wrap_datum(0, &stored[named].data), false);
            let comms = vec![recorded(consume.clone(), vec![produce])];
            let outcome =
                run_replaying::<Restorer>(&env, Some(comms), SpaceOp::Consume(op.clone()))
                    .await
                    .expect("the receive commits");
            let [fire] = outcome.fires.as_slice() else {
                panic!("one fire: {outcome:?}");
            };
            let [result] = fire.results.as_slice() else {
                panic!("the fire binds one record: {fire:?}");
            };
            assert_eq!(
                result.removed_datum,
                record::wrap_datum(0, &stored[named].data),
                "the receive binds the named record"
            );
            assert_eq!(
                values(&space).await,
                vec![(left, false)],
                "the other record stays"
            );
        }
    }

    /// Added by decision 102 (plan v4 C5.1, rule CR-4): in replay an offer fires first the
    /// waiter whose source is the consume of the recorded COMM. Each waiter is named once, so
    /// one case fires a waiter that is not first in DR-75 order. The COMM names the record of
    /// the send, so rule R5 stages the fire.
    #[tokio::test]
    async fn scan_offer_fires_the_named_waiter_first_in_replay() {
        for named in ["a", "b"] {
            let (space, env) = fixture::<Restorer>().await;
            for name in ["a", "b"] {
                let parked =
                    run::<Restorer>(&env, SpaceOp::Consume(receive_op(name, any(), None, false)))
                        .await
                        .expect("the receive parks");
                assert!(parked.fires.is_empty());
            }
            space.take_event_log().await;
            let waiters = space.get_waiting_continuations(vec![data()]).await;
            let source = waiters
                .iter()
                .find(|waiter| {
                    let unwrapped =
                        record::unwrap_continuation(&waiter.continuation).expect("a waiter record");
                    body_name(&unwrapped.continuation) == named
                })
                .expect("the named waiter")
                .source
                .clone();
            let produce = Produce::create(
                &data(),
                &record::wrap_datum(0, &send(5, 1, false).data),
                false,
            );
            let comms = vec![recorded(source, vec![produce])];
            let outcome =
                run_replaying::<Restorer>(&env, Some(comms), SpaceOp::Produce(send(5, 1, false)))
                    .await
                    .expect("the send commits");
            let [fire] = outcome.fires.as_slice() else {
                panic!("one fire: {outcome:?}");
            };
            assert_eq!(
                body_name(&fire.continuation),
                named,
                "the offer fires the named waiter"
            );
            assert_eq!(waiting(&space).await, 1, "the other waiter stays");
            assert!(values(&space).await.is_empty());
        }
    }

    /// Added by decision D18 (rule R5): in replay a receive fires only when the recorded row of its
    /// consume holds the COMM of the fire. With an empty row it parks after the checks of the
    /// fire, with or without a guard. Play fires. The receive of a scan plan is the declared first
    /// row of its job (rule R0). So the script holds the row of the receive alone, and no row of
    /// the anchor, as an honest log does.
    #[tokio::test]
    async fn scan_receive_fires_in_replay_only_with_its_recorded_comm() {
        let sent = send(1, 1, false);
        let produce = Produce::create(&data(), &record::wrap_datum(0, &sent.data), false);
        for guard in [None, Some(equals(1))] {
            let op = receive_op("k", any(), guard.clone(), false);
            let continuation =
                record::wrap_continuation_from_parts(0, &op.body, &op.guard, op.seal.as_ref())
                    .expect("a continuation record");
            let consume = Consume::create(
                &vec![data()],
                &vec![op.pattern.clone()],
                &continuation,
                false,
            );
            let cases: [(Option<Option<Vec<COMM>>>, bool); 3] = [
                (Some(Some(Vec::new())), false),
                (None, true),
                (
                    Some(Some(vec![recorded(consume.clone(), vec![produce.clone()])])),
                    true,
                ),
            ];
            for (replay, fires) in cases {
                let (space, env) = fixture::<Restorer>().await;
                store_all::<Restorer>(&env, std::slice::from_ref(&sent)).await;
                space.take_event_log().await;
                let case = format!("row {replay:?}, guard {}", guard.is_some());
                let outcome = match replay {
                    Some(comms) => {
                        let rows = vec![ScriptedRow {
                            source: ScriptedSource::Consume(consume.clone()),
                            comms,
                        }];
                        run_replaying_rows::<Restorer>(&env, rows, SpaceOp::Consume(op.clone()))
                            .await
                    }
                    None => run::<Restorer>(&env, SpaceOp::Consume(op.clone())).await,
                }
                .expect("the receive commits");
                match fires {
                    true => {
                        assert_eq!(outcome.fires.len(), 1, "{case}");
                        assert_eq!(waiting(&space).await, 0, "{case}");
                        assert!(values(&space).await.is_empty(), "{case}");
                    }
                    false => {
                        assert!(outcome.fires.is_empty(), "{case}");
                        assert_eq!(waiting(&space).await, 1, "{case}");
                        assert_eq!(values(&space).await, vec![(1, false)], "{case}");
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn scan_produce_fire_retires_the_stored_members_of_its_class() {
        let stored = ordered_sends(&[(1, false), (2, false)]);
        let (space, env) = parked_by_a_refused_pick::<Classed>(
            &stored,
            &receive_op("w", any(), Some(equals(2)), false),
        )
        .await;
        // An equal send fires the waiter with the incoming 2, and the retire takes the stored 2.
        let incoming = send(2, 1_000, false);
        let outcome = run::<Classed>(&env, SpaceOp::Produce(incoming.clone()))
            .await
            .expect("the send commits");
        assert_eq!(outcome.fires.len(), 1, "the retire is not dispatched");
        let log = space.take_event_log().await;
        assert_eq!(labels(&log), vec![
            "produce",
            "comm 1",
            "consume 1",
            "comm 1"
        ]);
        let retire = Consume::create(
            &vec![data()],
            &vec![retire_pattern()],
            &retire_continuation(
                &record_hash(&stored[1]),
                &RandomPurpose::Retire
                    .derive(&Blake2b512Random::from_bytes(&incoming.data.random_state)),
                None,
            ),
            false,
        );
        assert_eq!(log[2], Event::IoEvent(IOEvent::Consume(retire)));
        assert_eq!(values(&space).await, vec![(1, false)]);
        assert_eq!(waiting(&space).await, 0);
    }

    #[tokio::test]
    async fn scan_retire_keeps_persistent_members_and_other_classes() {
        let stored = ordered_sends(&[(1, false), (2, false), (2, true)]);
        let (space, env) = parked_by_a_refused_pick::<Classed>(
            &stored,
            &receive_op("w", any(), Some(equals(2)), false),
        )
        .await;
        let outcome = run::<Classed>(&env, SpaceOp::Produce(send(2, 1_000, false)))
            .await
            .expect("the send commits");
        assert_eq!(outcome.fires.len(), 1);
        assert_eq!(labels(&space.take_event_log().await), vec![
            "produce",
            "comm 1",
            "consume 1",
            "comm 1"
        ]);
        assert_eq!(
            values(&space).await,
            vec![(1, false), (2, true)],
            "the persistent member and the other class stay"
        );
    }

    #[tokio::test]
    async fn scan_peek_waiter_fire_retires_nothing() {
        let stored = ordered_sends(&[(1, false), (2, false)]);
        let (space, env) = parked_by_a_refused_pick::<Classed>(
            &stored,
            &receive_op("p", any(), Some(equals(2)), true),
        )
        .await;
        let outcome = run::<Classed>(&env, SpaceOp::Produce(send(2, 1_000, false)))
            .await
            .expect("the send commits");
        assert_eq!(outcome.fires.len(), 1);
        assert_eq!(
            labels(&space.take_event_log().await),
            vec!["produce", "comm 1 peek", "produce"],
            "the datum stays in flight and is stored, and no retire runs"
        );
        assert_eq!(values(&space).await, vec![
            (1, false),
            (2, false),
            (2, false)
        ]);
    }

    #[tokio::test]
    async fn scan_restore_outside_a_receive_offers_then_stores() {
        let (space, env) = fixture::<Restorer>().await;
        store_all::<Restorer>(&env, &[send(2, 1, false)]).await;
        // The guarded waiter meets the 2 and parks.
        run::<Restorer>(
            &env,
            SpaceOp::Consume(receive_op("w", any(), Some(equals(1)), false)),
        )
        .await
        .expect("the waiter parks");
        space.take_event_log().await;
        let outcome = run::<Restorer>(&env, SpaceOp::Consume(restore_op(1)))
            .await
            .expect("the restore commits");
        assert_eq!(
            outcome.fires.len(),
            1,
            "the restored 1 fires the guarded waiter"
        );
        assert_eq!(labels(&space.take_event_log().await), vec![
            "consume 1",
            "comm 1",
            "produce",
            "comm 1"
        ]);
        assert_eq!(values(&space).await, vec![(2, false)]);
        let outcome = run::<Restorer>(&env, SpaceOp::Consume(restore_op(3)))
            .await
            .expect("the restore commits");
        assert!(outcome.fires.is_empty());
        assert_eq!(labels(&space.take_event_log().await), vec![
            "consume 1",
            "comm 1",
            "produce"
        ]);
        assert_eq!(values(&space).await, vec![(2, false), (3, false)]);
    }

    /// Changed by ruling B9 (rule R6): a restore outside a receive fails with `Inconsistent` at
    /// the round cap, because it cannot re-issue its record. Rule R6 commits the anchor and the
    /// fires that the plan staged before the error.
    #[tokio::test]
    async fn scan_restore_outside_a_receive_fails_at_the_cap() {
        let (space, env) = fixture::<Restorer>().await;
        store_all::<Restorer>(&env, &[send(2, 1, false)]).await;
        for index in 0..FIRE_ROUND_CAP {
            run::<Restorer>(
                &env,
                SpaceOp::Consume(receive_op(
                    &format!("p{index}"),
                    any(),
                    Some(equals(1)),
                    true,
                )),
            )
            .await
            .expect("the guarded peek waiter parks");
        }
        space.take_event_log().await;
        assert_eq!(
            run::<Restorer>(&env, SpaceOp::Consume(restore_op(1))).await,
            Err(SpaceError::Inconsistent(
                "a restore outside a receive cannot re-issue its record"
            ))
        );
        let mut expected = Vec::<&str>::with_capacity(2 + 2 * FIRE_ROUND_CAP);
        expected.push("consume 1");
        expected.push("comm 1");
        for _ in 0..FIRE_ROUND_CAP {
            expected.push("produce");
            expected.push("comm 1 peek");
        }
        assert_eq!(
            labels(&space.take_event_log().await),
            expected,
            "rule R6 commits the anchor and the fires before the error"
        );
        assert_eq!(values(&space).await, vec![(2, false)]);
        assert_eq!(waiting(&space).await, 0);
    }

    // ── Decision 124: the seal of a retire ──────────────────────────────────────────────────

    /// Added by decision 124 (plan v2 C7.6, decision 99): the retire rows of a class fire take
    /// the stored seal of the receive (cost mapping C1.3). Three members of one class are stored,
    /// and the receive k binds the first member and retires the other two. Each retire row
    /// carries the seal.
    #[tokio::test]
    async fn scan_retire_rows_take_the_seal() {
        let (space, env) = fixture::<Classed>().await;
        let members = ordered_sends(&[(1, false), (1, false), (1, false)]);
        store_all::<Classed>(&env, &members).await;
        let seal = SealRecordProto {
            owner: vec![2; 32],
            kind: 1,
            origin: None,
        };
        let op = ConsumeOp {
            stored: Some(seal.clone()),
            ..receive_op("k", exactly(1), None, false)
        };
        let random =
            RandomPurpose::Retire.derive(&Blake2b512Random::from_bytes(&op.body.random_state));
        space.take_event_log().await;
        run::<Classed>(&env, SpaceOp::Consume(op))
            .await
            .expect("the receive commits");
        let log = space.take_event_log().await;
        for member in &members[1..] {
            let retire = Consume::create(
                &vec![data()],
                &vec![retire_pattern()],
                &retire_continuation(&record_hash(member), &random, Some(seal.clone())),
                false,
            );
            assert!(
                log.contains(&Event::IoEvent(IOEvent::Consume(retire))),
                "the retire row of a member carries the seal"
            );
        }
    }
}
