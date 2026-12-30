//! The anchor of a space transaction (rule R0 of the replay design, decision 92).
//!
//! Rigged replay finds the rows of a space job in the log by the first row of the job (rule R1).
//! So the first row must be unique to the job, and the job must know its identity before it
//! reads the state. The anchor is such a row. Its identity depends only on the random state and
//! the stored seal of the job ([`source`]).
//!
//! A transaction stages its anchor first, unless its plan declared its own first operation and
//! its first staged operation is that operation (`SpaceTxn::declare_own`). The first operation of
//! a declared plan is the job's own: its identity carries the random state of the job
//! ([`SpaceJob::owns`]). Added by decision 102 (plan v4 C7.22): a re-offer of a stored
//! persistent record is never the job's own ([`SpaceJob::owns_first_reoffer`]), because every
//! re-offer of that record shares its source. A transaction that stages nothing commits an
//! anchor only.
//!
//! The first row of a job ([`FirstRow`]) is its anchor ([`first_row`]) or its declared own
//! operation. The job charges the issue of that row before CHECK-READY (step 1 of R.4 of the
//! replay design). Both rows are known before the job reads the state, so play and rigged replay
//! make this charge at the same point of the term.
//!
//! The anchor is a non-peek consume of the persistent config record on `C(sid)`, the form of dev
//! and base. Its COMM leaves the record in place, so the anchor changes no state of the space.
//!
//! | # | Operation | Outcome | Events |
//! |---|-----------|---------|--------|
//! | 0 | consume `C(sid)` with the counter pattern and `K_anchor` | fire with the config record | `Consume`, `COMM` |
//!
//! A job stores its anchor instead in two cases ([`stage_stored`]). The first case is a staging
//! error after CHECK-READY when the job staged nothing and declared no own operation (rule R6,
//! ruling B9). The second case is a refused hold that leaves no fire of the program (rule R7).
//! The anchor then parks, and the record of the job ends after it.
//!
//! | # | Operation | Outcome | Events |
//! |---|-----------|---------|--------|
//! | 0 | consume `C(sid)` with the counter pattern and `K_anchor` | park | `Consume` |
//!
//! In rigged replay, [`stage`] follows the recorded row of the anchor (rule R5). A stored row
//! parks the anchor, and a matched row fires it.
//!
//! The continuation `K_anchor` has the body `GInt(0)` and the random state
//! `RandomPurpose::Anchor.derive(r).split_byte(0)` of the random state `r` of the job (D3). It
//! carries the stored seal of the operation, as each continuation that the job stores itself
//! (cost mapping C1.3). The anchor charges as the host consume and COMM that it is (C1.1, R.8 of
//! the replay design). The body of a parked anchor has no effect when it fires.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, SealRecordProto, TaggedContinuation};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::internal::{ConsumeCandidate, Datum};
use rspace_plus_plus::rspace::space_store_handle::{
    ConsumeOutcome, OpSource, RSpaceOperationSource, SpaceConsume, SpaceOpView,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};

use super::agent::{ParSpaceTxn, SpaceOp};
use super::counter::{counter_continuation, counter_pattern};
use super::errors::SpaceError;
use super::generic::Offered;
use super::matching::SpaceMatcher;
use super::namespace::{self, NativeSpace, RandomPurpose};
use super::record;
use crate::rust::interpreter::reified::charges::ParOpView;

/// The template of the anchor pattern: the counter pattern, whose two free variables bind the
/// config record `[envelope, config]`.
static ANCHOR_PATTERN: LazyLock<BindPattern> = LazyLock::new(counter_pattern);

/// The job of a space transaction: what the `own` flag of each staged operation and the anchor
/// of the transaction take from the operation of the job.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpaceJob {
    /// The space of the operation.
    pub(crate) space: NativeSpace,
    /// The random state of the operation: the random state of the datum of a produce, of the
    /// body of a consume or a join, or of a settle job.
    pub(crate) random_state: Vec<u8>,
    /// The stored seal of the operation (cost mapping C1.3): the seal of the datum of a produce,
    /// and the stored seal of a consume, a join or a settle job. The anchor and the counter
    /// continuations of the operation carry it.
    pub(crate) seal: Option<SealRecordProto>,
}

impl SpaceJob {
    /// The job of the operation `op`.
    pub(crate) fn of(op: &SpaceOp) -> Self {
        let (space, random_state, seal) = match op {
            SpaceOp::Produce(op) => (op.space, &op.data.random_state, &op.data.seal),
            SpaceOp::Consume(op) => (op.space, &op.body.random_state, &op.stored),
            SpaceOp::Settle(op) => (op.space, &op.random_state, &op.stored),
            SpaceOp::Join(op) => (op.space, &op.body.random_state, &op.stored),
        };
        Self {
            space,
            random_state: random_state.clone(),
            seal: seal.clone(),
        }
    }

    /// True when the random state `random_state` of the record of a produce or of the
    /// continuation of a consume is the random state of the job. Such an operation is the job's
    /// own. Only the jobs of one re-issue chain share a random state: a transaction issues at
    /// most one re-issue or settle job with its random state, and that job starts after the
    /// commit. So when a job locates its first row, every row of the earlier jobs of its chain is
    /// used, and no live job has the same source (lemma L3 of the replay design).
    ///
    /// Added by decision 102 (plan v4 C7.22, F22): this holds for a datum in flight. A re-offer of
    /// a stored persistent record keeps the source of that record, and a job of another chain can
    /// re-offer the same record. So [`SpaceJob::owns_first_reoffer`] decides the own flag of a
    /// produce-side fire.
    pub(crate) fn owns(&self, random_state: &[u8]) -> bool { random_state == self.random_state }

    /// Added by decision 102 (plan v4 C7.22, rule CR-19 case 3, F22): true when the produce-side
    /// fire of a datum with the random state `random_state`, which offers `offered`, is the job's
    /// own. A datum in flight is the job's own when it carries the random state of the job
    /// ([`SpaceJob::owns`]). A re-offer of a stored persistent record is never the job's own. It
    /// keeps the source of the record, and every re-offer of that record has that source. So a
    /// transaction whose first operation re-offers such a record stages its anchor first
    /// (rule R0). Without the anchor, the lookup of a later job by that source could take the
    /// first row of a job of another chain that re-offers the same record. The flag is read only
    /// for the first operation (the commit check of decision 92), so the answer for a later
    /// re-offer changes nothing.
    pub(crate) fn owns_first_reoffer(&self, random_state: &[u8], offered: Offered) -> bool {
        match offered {
            Offered::InFlight => self.owns(random_state),
            Offered::StoredPersistent => false,
        }
    }

    /// True when the continuation `continuation` of a consume carries the random state of the
    /// job ([`SpaceJob::owns`]). A continuation without a `ParBody` is not the job's own.
    pub(crate) fn owns_continuation(&self, continuation: &TaggedContinuation) -> bool {
        match record::continuation_random_state(continuation) {
            Some(random_state) => self.owns(random_state),
            None => false,
        }
    }

    /// True when the continuation `continuation` of a lift carries the lift random state of the
    /// job, `RandomPurpose::Lift.derive(r)` of the random state `r` of the job. A settle and a
    /// plan of the job derive it from the job (`settle::SettleOrigin`), and a restore derives it
    /// from its record.
    pub(crate) fn owns_lift(&self, continuation: &TaggedContinuation) -> bool {
        match record::continuation_random_state(continuation) {
            Some(random_state) => {
                let lift =
                    RandomPurpose::Lift.derive(&Blake2b512Random::from_bytes(&self.random_state));
                random_state == lift.to_bytes().as_slice()
            }
            None => false,
        }
    }
}

/// Rule R0 of the replay design: the first row of a job, its anchor ([`first_row`]) or the own
/// operation that its plan declared (`Discipline::declared`). The job charges the issue of this
/// row before CHECK-READY (step 1 of R.4, `JobCharges::charge_first`). The transaction of a
/// declared plan declares the source of the row (`SpaceTxn::declare_own`). A declared plan whose
/// staging fails with nothing staged stores the row (rule R6).
#[derive(Clone, Debug, PartialEq)]
pub enum FirstRow {
    /// A produce of `data` on `channel`, whose identity is `source`.
    Produce {
        source: Produce,
        channel: Par,
        data: ListParWithRandom,
        persist: bool,
    },
    /// A consume of `continuation` on the channel group `channels` with `patterns`, whose
    /// identity is `source`.
    Consume {
        source: Consume,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persist: bool,
        peeks: BTreeSet<i32>,
    },
}

impl FirstRow {
    /// The produce of `data` on `channel`, with the identity that the substrate computes for the
    /// staged produce.
    pub fn produce(channel: Par, data: ListParWithRandom, persist: bool) -> Self {
        let source = Produce::create(&channel, &data, persist);
        FirstRow::Produce {
            source,
            channel,
            data,
            persist,
        }
    }

    /// The consume of `continuation` on `channels` with `patterns`, with the identity that the
    /// substrate computes for the staged consume.
    pub fn consume(
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Self {
        let source = Consume::create(&channels, &patterns, &continuation, persist);
        FirstRow::Consume {
            source,
            channels,
            patterns,
            continuation,
            persist,
            peeks,
        }
    }

    /// The identity of the row, as `SpaceTxn::declare_own` takes it.
    pub fn source(&self) -> OpSource {
        match self {
            FirstRow::Produce { source, .. } => OpSource::Produce(source.clone()),
            FirstRow::Consume { source, .. } => OpSource::Consume(source.clone()),
        }
    }

    /// The hash of the identity of the row.
    pub fn hash(&self) -> &Blake2b256Hash {
        match self {
            FirstRow::Produce { source, .. } => &source.hash,
            FirstRow::Consume { source, .. } => &source.hash,
        }
    }

    /// The terms of the row, as the charges of its host operation read them.
    pub fn view(&self) -> ParOpView<'_> {
        match self {
            FirstRow::Produce {
                source,
                channel,
                data,
                persist,
            } => SpaceOpView::Produce {
                source,
                channel,
                data,
                persist: *persist,
            },
            FirstRow::Consume {
                source,
                channels,
                patterns,
                continuation,
                persist,
                peeks,
            } => SpaceOpView::Consume {
                source,
                channels,
                patterns,
                continuation,
                persist: *persist,
                peeks,
            },
        }
    }
}

/// The parts of the anchor consume of a job: its one channel `C(sid)`, its one pattern and the
/// continuation `K_anchor`.
struct AnchorParts {
    channels: Vec<Par>,
    patterns: Vec<BindPattern>,
    continuation: TaggedContinuation,
}

impl AnchorParts {
    /// The parts of the anchor of the job `job`.
    fn of(job: &SpaceJob) -> Self {
        let mut channels = Vec::<Par>::with_capacity(1);
        channels.push(namespace::gprivate(namespace::config_channel(job.space)));
        let mut patterns = Vec::<BindPattern>::with_capacity(1);
        patterns.push((*ANCHOR_PATTERN).clone());
        let random = RandomPurpose::Anchor
            .derive(&Blake2b512Random::from_bytes(&job.random_state))
            .split_byte(0);
        Self {
            channels,
            patterns,
            continuation: counter_continuation(0, &random, job.seal.clone()),
        }
    }

    /// The source of the anchor consume, as the substrate computes it for the staged consume.
    fn source(&self) -> Consume {
        Consume::create(&self.channels, &self.patterns, &self.continuation, false)
    }

    /// Stages the anchor consume with the outcome `outcome`, and marks it as the leading anchor
    /// of the transaction (rule CR-5).
    fn stage(
        self,
        txn: &mut ParSpaceTxn,
        outcome: ConsumeOutcome<Par, ListParWithRandom>,
    ) -> Result<(), SpaceError> {
        let AnchorParts {
            channels,
            patterns,
            continuation,
        } = self;
        txn.consume(SpaceConsume {
            channels,
            patterns,
            continuation,
            persist: false,
            peeks: BTreeSet::new(),
            outcome,
            own: true,
        })?;
        txn.mark_leading_anchor();
        Ok(())
    }
}

/// The source of the anchor of the job `job`: the identity of its consume. It depends only on
/// the random state and the stored seal of the job, so a job knows it before it reads the state.
/// CHECK-READY of rigged replay locates the first row of an anchored job by it (rule R1).
pub(crate) fn source(job: &SpaceJob) -> Consume { AnchorParts::of(job).source() }

/// The anchor of the job `job` as its first row (rule R0). A job whose plan declares no own
/// operation charges the issue of this row before CHECK-READY (step 1 of R.4). Its identity is
/// [`source`] of the job.
pub(crate) fn first_row(job: &SpaceJob) -> FirstRow {
    let AnchorParts {
        channels,
        patterns,
        continuation,
    } = AnchorParts::of(job);
    FirstRow::consume(channels, patterns, continuation, false, BTreeSet::new())
}

/// Stages the anchor of a transaction of the job `job` in `txn`, with the matcher `matcher`.
/// The lock keys of `txn` hold `C(sid)`, and its phase B is taken.
///
/// In play the anchor fires with the persistent config record on `C(sid)`, and the COMM leaves
/// the record in place. In rigged replay the anchor follows its recorded row (rule R5): a stored
/// row parks it as [`stage_stored`] does, and any other row fires it. A space without exactly one
/// persistent config record is `Inconsistent`. The check of the config record runs before the
/// recorded row decides, so rigged replay raises the error of play at the same place (rule R6).
pub(crate) fn stage(
    txn: &mut ParSpaceTxn,
    job: &SpaceJob,
    matcher: &SpaceMatcher,
) -> Result<(), SpaceError> {
    let parts = AnchorParts::of(job);
    let config = parts.channels[0].clone();
    let stored = match txn.data(&config)? {
        [stored] => (**stored).clone(),
        [] => return Err(SpaceError::Inconsistent("an anchor finds no config record")),
        _ => return Err(SpaceError::Inconsistent("a space has two config records")),
    };
    if !stored.persist {
        return Err(SpaceError::Inconsistent(
            "a config record is not persistent",
        ));
    }
    let matched = matcher
        .bind(&ANCHOR_PATTERN, &stored.a)
        .ok_or(SpaceError::Inconsistent(
            "a config record does not match the anchor pattern",
        ))?;
    let source = parts.source();
    match txn
        .recorded_comms(RSpaceOperationSource::Consume(&source))
        .as_deref()
    {
        Some([_, ..]) | None => {}
        Some([]) => return parts.stage(txn, ConsumeOutcome::Park),
    }
    let mut data = Vec::<ConsumeCandidate<Par, ListParWithRandom>>::with_capacity(1);
    let Datum {
        a,
        persist,
        source,
        size,
    } = stored;
    data.push(ConsumeCandidate {
        channel: config,
        datum: Datum {
            a: matched,
            persist,
            source,
            size,
        },
        removed_datum: a.into(),
        datum_index: 0,
    });
    parts.stage(txn, ConsumeOutcome::Fire { data })
}

/// Stores the anchor of a transaction of the job `job` in `txn`: the consume of [`stage`], which
/// parks (rules R6 and R7, ruling B9). The job stages nothing after it in play, and its record
/// ends after the anchor. The lock keys of `txn` hold `C(sid)`, and its phase B is taken.
pub(crate) fn stage_stored(txn: &mut ParSpaceTxn, job: &SpaceJob) -> Result<(), SpaceError> {
    AnchorParts::of(job).stage(txn, ConsumeOutcome::Park)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::ISpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::{
        ProduceOutcome, SpaceOpReceipt, SpaceProduce, SpaceStoreHandle,
    };
    use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::charges::JobCharges;
    use crate::rust::interpreter::spaces::agent::SpaceEnv;
    use crate::rust::interpreter::spaces::namespace::{Durability, SID_LEN};
    use crate::rust::interpreter::spaces::test_support::{
        recorded, replaying_rows, ScriptedRow, ScriptedSource,
    };

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    const SPACE: NativeSpace = NativeSpace {
        sid: [7; SID_LEN],
        durability: Durability::Durable,
    };

    /// A seal with the owner bytes `byte` (cost mapping C1.3).
    fn seal(byte: u8) -> SealRecordProto {
        SealRecordProto {
            owner: vec![byte; 32],
            kind: 1,
            origin: None,
        }
    }

    fn job() -> SpaceJob {
        SpaceJob {
            space: SPACE,
            random_state: Blake2b512Random::create_from_bytes(b"anchored job").to_bytes(),
            seal: Some(seal(4)),
        }
    }

    fn config() -> Par { namespace::gprivate(namespace::config_channel(SPACE)) }

    /// A host that holds the config record of `SPACE`, with an empty event log, and the
    /// environment of a job over it.
    async fn configured() -> (ParRSpace, SpaceEnv) {
        let mut stores = InMemoryStoreManager::new();
        let host = ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        let env = SpaceEnv {
            store: SpaceStoreHandle::new(host.clone()),
            cost: CostManager::new(Cost::create(1_000_000, "anchor test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        };
        let mut txn = env
            .store
            .begin(std::slice::from_ref(&config()))
            .await
            .expect("a transaction");
        txn.produce(SpaceProduce {
            channel: config(),
            data: record::config_record(
                Par::default(),
                &Blake2b512Random::create_from_bytes(b"config"),
                Some(seal(2)),
            ),
            persist: true,
            outcome: ProduceOutcome::Store,
            own: false,
        })
        .expect("the config record stages");
        txn.commit().await.expect("the config record commits");
        host.take_event_log().await;
        (host, env)
    }

    /// The anchor fires with the config record in play. The identity of its logged consume is
    /// `source` of its job, and the stored seal of the job is part of that identity (rules R0 and
    /// R1, cost mapping C1.3).
    #[tokio::test]
    async fn anchor_fires_with_the_identity_of_its_source() {
        let (host, env) = configured().await;
        let job = job();
        let mut txn = env
            .store
            .begin(std::slice::from_ref(&config()))
            .await
            .expect("a transaction");
        stage(&mut txn, &job, &SpaceMatcher::new(&env)).expect("the anchor stages");
        let receipt = txn.commit().await.expect("the anchor commits");
        assert!(matches!(receipt.ops.as_slice(), [
            SpaceOpReceipt::Fired { .. }
        ]));
        let log = host.take_event_log().await;
        let [Event::IoEvent(IOEvent::Consume(anchor)), Event::Comm(comm)] = log.as_slice() else {
            panic!("the anchor fires: {log:?}");
        };
        assert_eq!(*anchor, source(&job));
        assert_eq!(comm.consume, source(&job));
        assert_eq!(
            host.get_data(&config()).await.len(),
            1,
            "the COMM leaves the config record in place"
        );
        let resealed = SpaceJob {
            seal: Some(seal(5)),
            ..job.clone()
        };
        assert_ne!(source(&resealed), source(&job));
    }

    /// A stored anchor parks with no COMM, so the record of its job is its consume alone (rules
    /// R6 and R7). The config record stays in place.
    #[tokio::test]
    async fn stored_anchor_parks_with_no_comm() {
        let (host, env) = configured().await;
        let job = job();
        let mut txn = env
            .store
            .begin(std::slice::from_ref(&config()))
            .await
            .expect("a transaction");
        stage_stored(&mut txn, &job).expect("the anchor stages");
        let receipt = txn.commit().await.expect("the anchor commits");
        assert!(matches!(receipt.ops.as_slice(), [
            SpaceOpReceipt::Parked { .. }
        ]));
        assert_eq!(host.take_event_log().await, vec![Event::IoEvent(
            IOEvent::Consume(source(&job))
        )]);
        assert_eq!(
            host.get_waiting_continuations(vec![config()]).await.len(),
            1
        );
        assert_eq!(host.get_data(&config()).await.len(), 1);
    }

    /// In rigged replay the anchor follows its recorded row (rule R5). A stored row parks it. A
    /// matched row fires it, and so does a lookup that finds no row, which the substrate then
    /// checks against the log.
    #[tokio::test]
    async fn anchor_follows_its_recorded_row() {
        let job = job();
        for (comms, parks) in [
            (Some(Vec::new()), true),
            (Some(vec![recorded(source(&job), Vec::new())]), false),
            (None, false),
        ] {
            let (host, env) = configured().await;
            let inner = env
                .store
                .begin(std::slice::from_ref(&config()))
                .await
                .expect("a transaction");
            let mut txn = replaying_rows(inner, vec![ScriptedRow {
                source: ScriptedSource::Consume(source(&job)),
                comms: comms.clone(),
            }]);
            stage(&mut txn, &job, &SpaceMatcher::new(&env)).expect("the anchor stages");
            let receipt = txn.commit().await.expect("the anchor commits");
            match (parks, receipt.ops.as_slice()) {
                (true, [SpaceOpReceipt::Parked { .. }])
                | (false, [SpaceOpReceipt::Fired { .. }]) => {}
                (_, ops) => panic!("{comms:?}: the anchor follows its row: {ops:?}"),
            }
            assert_eq!(
                host.take_event_log().await.len(),
                match parks {
                    true => 1,
                    false => 2,
                },
                "{comms:?}"
            );
        }
    }

    /// Rule R0: the anchor as a first row has the identity of the anchor consume, and its terms
    /// are those of the consume that [`stage_stored`] stages.
    #[test]
    fn the_first_row_of_an_anchored_job_is_its_anchor() {
        let job = job();
        let row = first_row(&job);
        assert_eq!(row.hash(), &source(&job).hash);
        assert!(matches!(row.source(), OpSource::Consume(consume) if consume == source(&job)));
        let SpaceOpView::Consume {
            channels,
            persist,
            peeks,
            ..
        } = row.view()
        else {
            panic!("the anchor is a consume: {row:?}");
        };
        assert_eq!(channels, std::slice::from_ref(&config()));
        assert!(!persist);
        assert!(peeks.is_empty());
    }

    /// Added by decision 102 (plan v4 C7.22, rule CR-19 case 3, F22): the fire of a datum in
    /// flight is the job's own exactly when the datum carries the random state of the job. The
    /// re-offer of a stored persistent record is never the job's own.
    #[test]
    fn space_job_owns_only_a_first_reoffer_of_a_datum_in_flight() {
        let job = SpaceJob {
            space: SPACE,
            random_state: Blake2b512Random::create_from_bytes(b"re-offer job").to_bytes(),
            seal: None,
        };
        let other = Blake2b512Random::create_from_bytes(b"other job").to_bytes();
        assert!(job.owns_first_reoffer(&job.random_state, Offered::InFlight));
        assert!(!job.owns_first_reoffer(&other, Offered::InFlight));
        assert!(!job.owns_first_reoffer(&job.random_state, Offered::StoredPersistent));
        assert!(!job.owns_first_reoffer(&other, Offered::StoredPersistent));
    }
}
