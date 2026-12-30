// Play mode of the Reified RSpaces substrate: `SpaceTxnHost` for `RSpace`.
//
// `apply_op` makes the steps of a host operation of ops_produce.rs and
// ops_consume.rs in their order (section 3.2 of the substrate design):
// 1. The read-only commit checks (`ready_produce`, `ready_consume`: unchanged
//    join groups, counter room, and a fire located in the live store with its
//    COMM recomputed from the live counters). A failed check has no effect.
// 2. The issue charge of the operation.
// 3. The log of its event (`log_produce`, `log_consume`). The log of a
//    non-persistent produce steps its counter.
// 4. The search charges of the operation (`search_charge::charge`). The works
//    are the works that the walk of legacy replay finds for the same events
//    (`search_works`, C1.5). The commit computes them only when the transaction
//    prices its searches (decision D29). A charge that fails leaves the event
//    in the log, as in the host.
// 5. The store or the fire, with `log_comm`. The store steps are private to
//    ops_produce.rs and ops_consume.rs, so `space_store_handle.rs` re-states
//    them over the public `HotStore` API.
// 6. The result charge.

use std::fmt::Debug;
use std::hash::Hash;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;

use super::RSpace;
use crate::rspace::errors::RSpaceError;
use crate::rspace::hot_store::HotStore;
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::r#match::Match;
use crate::rspace::metrics_constants::{CONSUME_COMM_LABEL, PRODUCE_COMM_LABEL};
use crate::rspace::search_charge::{self, SearchWork};
use crate::rspace::space_store_handle::{
    BoxedSpaceTxn, HostTxn, OpCtx, ReadyConsumeFire, ReadyFire, RecordedRow, SharedStore,
    SpaceMode, SpaceOpReceipt, SpaceTxnError, SpaceTxnHost, StagedConsume, StagedConsumeFire,
    StagedFire, StagedOperation, StagedProduce, SweepReport, TxnBackend, TxnRegistration,
    fired_receipt, installed_channels, ready_consume, ready_produce, remove_matched_datum_and_join,
    root_leaf_records, store_data, store_persistent_data, store_waiting_continuation,
    sweep_channels, sweep_volatile_channels, walk_inputs,
};
use crate::rspace::striped_locks::{self, ChannelLockGuard};
use crate::rspace::trace::event::{Event, IOEvent, Produce};

struct PlayBackend<C, P, A, K> {
    space: RSpace<C, P, A, K>,
}

impl<C, P, A, K> TxnBackend<C, P, A, K> for PlayBackend<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    type Store = Box<dyn HotStore<C, P, A, K>>;

    fn store(&self) -> SharedStore<C, P, A, K> { self.space.get_store() }

    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>> { Arc::clone(&self.space.matcher) }

    fn host_counter(&self, produce: &Produce) -> i32 {
        self.space
            .produce_counters(std::slice::from_ref(produce))
            .get(produce)
            .copied()
            .unwrap_or(0)
    }

    // Play has no recorded rows, so no operation has a slot.
    fn apply_op(
        &self,
        store: &Self::Store,
        operation: StagedOperation<C, P, A, K>,
        _slot: Option<&RecordedRow>,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let store: &dyn HotStore<C, P, A, K> = &**store;
        match operation {
            StagedOperation::Produce(produce) => self.apply_produce(store, produce, ctx, events),
            StagedOperation::Consume(consume) => self.apply_consume(store, consume, ctx, events),
        }
    }

    // One walk of legacy replay for each prefix of the events of the
    // transaction, over the store before the transaction (section 3.4 of the
    // substrate design). The walk appends the works of each event in log
    // order, so the works of an operation are the works that its prefix adds.
    fn search_works(
        &self,
        store: &Self::Store,
        operations: &[&StagedOperation<C, P, A, K>],
    ) -> Result<Vec<Vec<SearchWork>>, SpaceTxnError> {
        let store: &dyn HotStore<C, P, A, K> = &**store;
        let (term, events, ends) = walk_inputs(operations);
        let mut works = Vec::with_capacity(ends.len());
        let mut before = 0;
        for end in ends {
            let walked = search_charge::walk_work(store, &term, &events[..end])?;
            works.push(
                walked
                    .get(before..)
                    .map(<[SearchWork]>::to_vec)
                    .unwrap_or_default(),
            );
            before = walked.len();
        }
        Ok(works)
    }

    // The random order of a host pick (`RSpace::shuffle_with_index`).
    fn play_order(&self, order: Vec<usize>) -> Result<Vec<usize>, SpaceTxnError> {
        Ok(self
            .space
            .shuffle_with_index(order)
            .into_iter()
            .map(|(index, _)| index)
            .collect())
    }

    // Added by decision 94: phase B as the host produce and consume take it.
    async fn lock_phase_b(&self, hashes: &[u64]) -> Result<ChannelLockGuard, SpaceTxnError> {
        Ok(striped_locks::acquire_locks(&self.space.phase_b_locks, hashes).await)
    }
}

impl<C, P, A, K> PlayBackend<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    // The search charges of the operation, after the log of its event and
    // before its store or fire, as `locked_produce` and `locked_consume`
    // charge their searches. The space passes `search_charging_required`, so
    // a search outside the charging scope fails as in the host.
    fn charge_searches(&self, ctx: &mut OpCtx<'_, C, P, A, K>) -> Result<(), SpaceTxnError> {
        let required = self.space.search_charging_required();
        for work in std::mem::take(&mut ctx.works) {
            search_charge::charge(work, required)?;
        }
        Ok(())
    }

    // ops_produce.rs `locked_produce`: the checks, the issue charge, the log
    // of the produce, the search charges, then the store of the datum or the
    // fire, and the result charge.
    fn apply_produce(
        &self,
        store: &dyn HotStore<C, P, A, K>,
        produce: StagedProduce<C, P, A, K>,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let host_counter = self.host_counter(&produce.source);
        let ready = ready_produce(store, produce, host_counter, |produces| {
            self.space.produce_counters(produces)
        })?;
        ctx.issue(ready.view())?;
        self.space.log_produce(&ready.source, ready.persist);
        events.push(Event::IoEvent(IOEvent::Produce(ready.source.clone())));
        self.charge_searches(ctx)?;
        let receipt = match &ready.fire {
            None => {
                store_data(store, &ready.channel, Datum {
                    a: ready.data.clone(),
                    persist: ready.persist,
                    source: ready.source.clone(),
                    size: ready.size,
                });
                SpaceOpReceipt::Stored {
                    produce: ready.source.clone(),
                }
            }
            Some(fire) => self.produce_fire(store, &ready.source, fire, events)?,
        };
        ctx.result(ready.view(), &receipt)?;
        Ok(receipt)
    }

    // ops_produce.rs `process_match_found`: log the COMM, remove the
    // continuation unless it persists, remove the matched records and their
    // joins, and wrap the result. The incoming datum is never stored. The
    // agent offers a non-persistent incoming datum of a peek fire again as
    // the next produce (FR-10, decision 30).
    fn produce_fire(
        &self,
        store: &dyn HotStore<C, P, A, K>,
        source: &Produce,
        fire: &ReadyFire<C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let ReadyFire {
            fire:
                StagedFire {
                    channels,
                    continuation,
                    candidates,
                    ..
                },
            comm,
            continuation_index,
            committed,
        } = fire;
        self.space.log_comm(comm.clone(), PRODUCE_COMM_LABEL);
        events.push(Event::Comm(comm.clone()));
        if let Some(index) = continuation_index {
            store.remove_continuation(channels, *index);
        }
        remove_matched_datum_and_join(store, channels, committed);
        let wrapped = self.space.wrap_result(
            channels.to_vec(),
            Arc::new(continuation.clone()),
            candidates.to_vec(),
        );
        fired_receipt(comm.clone(), wrapped, candidates.len(), Some(source.clone()))
    }

    // ops_consume.rs `locked_consume`: the checks, the issue charge, the log
    // of the consume, the search charges, then the park of the continuation
    // or the fire, and the result charge. A fire logs the COMM, removes the
    // stored non-persistent records, and wraps the result.
    fn apply_consume(
        &self,
        store: &dyn HotStore<C, P, A, K>,
        consume: StagedConsume<C, P, A, K>,
        ctx: &mut OpCtx<'_, C, P, A, K>,
        events: &mut Vec<Event>,
    ) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
        let ready =
            ready_consume(store, consume, |produces| self.space.produce_counters(produces))?;
        ctx.issue(ready.view())?;
        self.space.log_consume(&ready.source);
        events.push(Event::IoEvent(IOEvent::Consume(ready.source.clone())));
        self.charge_searches(ctx)?;
        let wk = WaitingContinuation {
            patterns: ready.patterns.clone(),
            continuation: ready.continuation.clone(),
            persist: ready.persist,
            peeks: ready.peeks.clone(),
            source: ready.source.clone(),
            pattern_sizes: ready.pattern_sizes.clone(),
            guard_size: ready.guard_size,
        };
        let receipt = match &ready.fire {
            None => {
                store_waiting_continuation(store, ready.channels.clone(), wk);
                SpaceOpReceipt::Parked {
                    consume: ready.source.clone(),
                }
            }
            Some(ReadyConsumeFire {
                fire: StagedConsumeFire { candidates, .. },
                comm,
                committed,
            }) => {
                self.space.log_comm(comm.clone(), CONSUME_COMM_LABEL);
                events.push(Event::Comm(comm.clone()));
                store_persistent_data(store, committed);
                let wrapped = self.space.wrap_result(
                    ready.channels.clone(),
                    Arc::new(wk),
                    candidates.to_vec(),
                );
                fired_receipt(comm.clone(), wrapped, candidates.len(), None)?
            }
        };
        ctx.result(ready.view(), &receipt)?;
        Ok(receipt)
    }
}

#[async_trait]
impl<C, P, A, K> SpaceTxnHost<C, P, A, K> for RSpace<C, P, A, K>
where
    C: Clone + Debug + Default + Serialize + Hash + Ord + Eq + 'static + Sync + Send,
    P: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
    K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
{
    fn mode(&self) -> SpaceMode { SpaceMode::Play }

    fn matcher(&self) -> Arc<Box<dyn Match<P, A, K>>> { Arc::clone(&self.matcher) }

    async fn begin_phase_a(
        &self,
        lock_keys: &[C],
        registration: TxnRegistration,
    ) -> Result<BoxedSpaceTxn<C, P, A, K>, SpaceTxnError> {
        if lock_keys.is_empty() {
            return Err(SpaceTxnError::InvalidOperation("lock keys must not be empty"));
        }
        let hashes: Vec<u64> = lock_keys.iter().map(striped_locks::channel_hash).collect();
        let phase_a = striped_locks::acquire_locks(&self.phase_a_locks, &hashes).await;
        let store = self.get_store();
        let installed = installed_channels(&self.installs)?;
        let backend = PlayBackend {
            space: self.clone(),
        };
        Ok(Box::new(HostTxn::new(
            SpaceMode::Play,
            backend,
            store,
            installed,
            lock_keys.to_vec(),
            phase_a,
            registration,
        )))
    }

    fn root_leaf_record_count(&self, channel: &C) -> Result<u64, SpaceTxnError> {
        let repository = self.get_history_repository();
        let reader = repository
            .get_history_reader(&repository.root())
            .map_err(RSpaceError::from)?;
        root_leaf_records(reader.as_ref(), channel)
    }

    async fn sweep_volatile(
        &self,
        channels: &[C],
        _registration: &TxnRegistration,
    ) -> Result<SweepReport, SpaceTxnError> {
        let channels = sweep_channels(channels)?;
        let hashes: Vec<u64> = channels.values().map(striped_locks::channel_hash).collect();
        let _guards = self.consume_lock(&hashes).await;
        let repository = self.get_history_repository();
        let reader = repository
            .get_history_reader(&repository.root())
            .map_err(RSpaceError::from)?;
        let installed = installed_channels(&self.installs)?;
        let store = self.get_store();
        sweep_volatile_channels(&**store, reader.as_ref(), &installed, &channels)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    // Added by decision 92.
    use std::task::Poll;

    use super::*;
    // Added by decision 92.
    use crate::rspace::internal::Datum;
    use crate::rspace::rspace_interface::ISpace;
    use crate::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use crate::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use crate::rspace::space_store_handle::{
        ConsumeOutcome, OpSource, ProduceOutcome, SpaceConsume, SpaceProduce, SpaceStoreHandle,
        TxnView, bind_candidate, incoming_candidate,
    };

    struct AnyMatch;

    impl Match<String, String, String> for AnyMatch {
        fn get(&self, _pattern: &String, datum: &String) -> Option<String> { Some(datum.clone()) }

        fn pattern_size(&self, _pattern: &String) -> usize { 1 }

        fn data_size(&self, datum: &String) -> usize { datum.len() }
    }

    async fn space() -> RSpace<String, String, String, String> {
        let mut stores = InMemoryStoreManager::new();
        let store = stores
            .r_space_stores()
            .await
            .expect("create the in-memory RSpace stores");
        RSpace::create(store, Arc::new(Box::new(AnyMatch))).expect("create the RSpace")
    }

    fn s(value: &str) -> String { value.to_string() }

    fn store_op(channel: &str, data: &str) -> SpaceProduce<String, String, String, String> {
        SpaceProduce {
            channel: s(channel),
            data: s(data),
            persist: false,
            outcome: ProduceOutcome::Store,
            own: false,
        }
    }

    fn park_op(channel: &str, continuation: &str) -> SpaceConsume<String, String, String, String> {
        SpaceConsume {
            channels: vec![s(channel)],
            patterns: vec![s("_")],
            continuation: s(continuation),
            persist: false,
            peeks: BTreeSet::new(),
            outcome: ConsumeOutcome::Park,
            own: false,
        }
    }

    fn fire_op(
        channel: &str,
        data: &str,
        waiting: &WaitingContinuation<String, String>,
    ) -> SpaceProduce<String, String, String, String> {
        SpaceProduce {
            channel: s(channel),
            data: s(data),
            persist: false,
            outcome: ProduceOutcome::Fire {
                channels: vec![s(channel)],
                continuation: waiting.clone(),
                data: vec![incoming_candidate(
                    s(channel),
                    Produce::create(&s(channel), &s(data), false),
                    s(data),
                    false,
                    s(data),
                )],
            },
            own: false,
        }
    }

    // Produce counters near i32::MAX, set with the host's own counter
    // helpers: staging refuses the increment that would overflow, the views
    // use checked arithmetic, and commit refuses an overflowing operation
    // before any of its effects.
    #[tokio::test]
    async fn space_store_handle_counter_overflow_fails_closed() {
        let space = space().await;
        let keys = vec![s("a"), s("b")];
        let x = Produce::create(&s("a"), &s("x"), false);
        let y = Produce::create(&s("b"), &s("y"), false);
        space.restore_produce_counter(BTreeMap::from([(x.clone(), i32::MAX - 1)]));
        let handle = SpaceStoreHandle::new(space.clone());

        // Staging: the last increment fits, the next one overflows.
        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.produce(store_op("a", "x"))
            .expect("the last increment fits");
        assert_eq!(
            txn.produce_counters(std::slice::from_ref(&x)),
            Ok(BTreeMap::from([(x.clone(), i32::MAX)]))
        );
        assert_eq!(txn.produce(store_op("a", "x")).err(), Some(SpaceTxnError::CounterOverflow));
        assert_eq!(txn.data(&s("a")).expect("read a").len(), 1);
        txn.commit().await.expect("commit the increment that fits");
        assert_eq!(
            space.produce_counters(std::slice::from_ref(&x)),
            BTreeMap::from([(x.clone(), i32::MAX)])
        );

        // At i32::MAX a store and a produce fire of x overflow at staging;
        // a consume fire of the stored x does not increment and stages.
        let waiting = WaitingContinuation::create(
            &vec![s("a")],
            &vec![s("_")],
            &s("k"),
            false,
            BTreeSet::new(),
            vec![1],
            None,
        );
        let mut txn = handle.begin(&keys).await.expect("begin");
        assert_eq!(txn.produce(store_op("a", "x")).err(), Some(SpaceTxnError::CounterOverflow));
        let stored = txn.data(&s("a")).expect("read a")[0].clone();
        let consumed = txn
            .consume(SpaceConsume {
                channels: vec![s("a")],
                patterns: vec![s("_")],
                continuation: s("k2"),
                persist: false,
                peeks: BTreeSet::new(),
                outcome: ConsumeOutcome::Fire {
                    data: vec![bind_candidate(s("a"), &stored, s("x"), 0)],
                },
                own: false,
            })
            .expect("a consume fire does not increment the counter");
        assert_eq!(
            consumed
                .comm
                .and_then(|comm| comm.times_repeated.get(&x).copied()),
            Some(i32::MAX)
        );
        txn.consume(park_op("a", "k"))
            .expect("park k on the emptied channel");
        txn.commit()
            .await
            .expect("commit the consume fire and the park");
        let mut txn = handle.begin(&keys).await.expect("begin");
        assert_eq!(
            txn.produce(fire_op("a", "x", &waiting)).err(),
            Some(SpaceTxnError::CounterOverflow)
        );
        assert_eq!(txn.continuations(&[s("a")]).expect("read [a]").len(), 1);
        drop(txn);

        // The view adds the staged delta to the host counter with a check.
        let mut view: TxnView<String, String, String, String> = TxnView::default();
        view.count_delta.insert(y.clone(), 1);
        assert_eq!(view.staged_count(i32::MAX - 1, &y), Ok(i32::MAX));
        assert_eq!(view.staged_count(i32::MAX, &y), Err(SpaceTxnError::CounterOverflow));

        // Commit: a counter that reaches i32::MAX after staging refuses the
        // operation before any effect; the operation before it stays applied.
        // `take_event_log` also resets the host counters.
        assert!(!space.take_event_log().await.is_empty());
        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.produce(store_op("a", "w")).expect("stage w");
        txn.produce(store_op("b", "y")).expect("stage y");
        space.restore_produce_counter(BTreeMap::from([(y.clone(), i32::MAX)]));
        assert_eq!(txn.commit().await.err(), Some(SpaceTxnError::CounterOverflow));
        assert_eq!(space.get_data(&s("a")).await.len(), 1);
        assert!(space.get_data(&s("b")).await.is_empty());
        assert_eq!(
            space.produce_counters(std::slice::from_ref(&y)),
            BTreeMap::from([(y.clone(), i32::MAX)])
        );
        assert_eq!(space.take_event_log().await, vec![Event::IoEvent(IOEvent::Produce(
            Produce::create(&s("a"), &s("w"), false)
        ))]);
    }

    // Added by decision 92.
    const NOT_OWN_FIRST: &str = "the first operation of a space transaction is not its job's own";

    // Added by decision 92.
    fn own(
        op: SpaceProduce<String, String, String, String>,
    ) -> SpaceProduce<String, String, String, String> {
        SpaceProduce { own: true, ..op }
    }

    // Added by decision 92.
    fn data_of(data: Vec<Datum<String>>) -> Vec<String> {
        data.into_iter().map(|datum| datum.a).collect()
    }

    // Added by decision 92: with a footprint key, the commit requires that the
    // first staged operation is its job's own. Rule R0 of the replay design
    // adds that the own first operation is the marked leading anchor or the
    // declared operation, which rule R1 locates in the rigged log. A shared
    // first operation, an own first operation that is neither, and an empty
    // commit fail with `InvalidOperation` and change nothing. A declared or
    // marked own first operation commits, and a later operation can be
    // shared.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_store_handle_footprint_key_requires_an_own_first_operation() {
        let space = space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let keys = vec![s("a"), s("s")];

        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        txn.produce(store_op("a", "x"))
            .expect("stage a shared store");
        assert_eq!(txn.commit().await.err(), Some(SpaceTxnError::InvalidOperation(NOT_OWN_FIRST)));
        drop(txn);
        assert!(space.get_data(&s("a")).await.is_empty());

        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        txn.produce(own(store_op("a", "x")))
            .expect("stage an own store that is neither declared nor marked");
        assert_eq!(txn.commit().await.err(), Some(SpaceTxnError::InvalidOperation(NOT_OWN_FIRST)));
        drop(txn);
        assert!(space.get_data(&s("a")).await.is_empty());

        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        assert_eq!(txn.commit().await.err(), Some(SpaceTxnError::InvalidOperation(NOT_OWN_FIRST)));
        drop(txn);
        assert!(space.take_event_log().await.is_empty());

        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        txn.declare_own(OpSource::Produce(Produce::create(&s("a"), &s("y"), false)), &s("s"))
            .expect("declare before any read");
        txn.produce(own(store_op("a", "y")))
            .expect("stage the declared own store");
        txn.produce(store_op("a", "z"))
            .expect("stage a shared store");
        txn.commit()
            .await
            .expect("a declared own first operation commits");
        assert_eq!(data_of(space.get_data(&s("a")).await).len(), 2);

        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        txn.produce(own(store_op("a", "v")))
            .expect("stage an own store");
        txn.mark_leading_anchor();
        txn.commit()
            .await
            .expect("a marked own first operation commits");
        assert_eq!(data_of(space.get_data(&s("a")).await).len(), 3);

        // Without a footprint key, the guard does not apply.
        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.produce(store_op("s", "w"))
            .expect("stage a shared store");
        txn.commit()
            .await
            .expect("a transaction without a footprint key commits");
        assert_eq!(data_of(space.get_data(&s("s")).await), vec![s("w")]);
    }

    // Added by decision 92: the footprint key is one of the own lock keys, and
    // it is set once. A scope key of phase B is not an own lock key.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_store_handle_footprint_key_is_one_own_lock_key() {
        let space = space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let mut txn = handle
            .begin_phase_a(&[s("a"), s("s")])
            .await
            .expect("begin phase A");
        txn.lock_phase_b(&[s("b")]).await.expect("phase B");
        for key in [s("b"), s("c")] {
            assert_eq!(
                txn.set_footprint_key(key.clone()),
                Err(SpaceTxnError::InvalidOperation("the footprint key is not an own lock key")),
                "key {key}"
            );
        }
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        assert_eq!(
            txn.set_footprint_key(s("s")),
            Err(SpaceTxnError::InvalidOperation("the footprint key is already set"))
        );
    }

    // Added by decision 92: a discard removes the staged operations and their
    // effects. The transaction keeps its stripes of both phases, its coverage
    // and its footprint key, so it can stage an anchor, mark it, and commit
    // it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_store_handle_discard_keeps_the_locks_and_the_key() {
        let space = space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let keys = vec![s("a"), s("s")];
        let hashes: Vec<u64> = keys.iter().map(striped_locks::channel_hash).collect();
        let mut txn = handle.begin(&keys).await.expect("begin");
        txn.set_footprint_key(s("s")).expect("s is an own lock key");
        txn.produce(store_op("a", "x"))
            .expect("stage a shared store");
        assert_eq!(txn.data(&s("a")).expect("read a").len(), 1);

        txn.discard_staged().expect("discard");
        assert!(txn.data(&s("a")).expect("read a").is_empty());
        for stripes in [&space.phase_a_locks, &space.phase_b_locks] {
            let mut acquire = Box::pin(striped_locks::acquire_locks(stripes, &hashes));
            assert!(
                matches!(futures::poll!(&mut acquire), Poll::Pending),
                "the transaction keeps its stripes"
            );
        }
        assert_eq!(
            txn.set_footprint_key(s("s")),
            Err(SpaceTxnError::InvalidOperation("the footprint key is already set"))
        );
        txn.produce(own(store_op("a", "y")))
            .expect("the coverage stays");
        txn.mark_leading_anchor();
        txn.commit().await.expect("commit the own operation");
        assert_eq!(data_of(space.get_data(&s("a")).await), vec![s("y")]);
        assert_eq!(space.take_event_log().await, vec![Event::IoEvent(IOEvent::Produce(
            Produce::create(&s("a"), &s("y"), false)
        ))]);
    }

    // Added by decision 94: phase A covers no channel, so staging fails with
    // `UnlockedChannel` until phase B, and reads succeed (the classification of
    // the scope). Phase B covers the own keys and the scope keys exactly, and a
    // second phase B fails with `InvalidOperation`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn space_store_handle_phase_b_covers_the_own_and_scope_keys_once() {
        let space = space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let mut txn = handle
            .begin_phase_a(&[s("a")])
            .await
            .expect("begin phase A");
        assert!(txn.data(&s("b")).expect("a read under phase A").is_empty());
        assert!(txn.joins(&s("a")).expect("a read under phase A").is_empty());
        assert_eq!(txn.produce(store_op("a", "x")).err(), Some(SpaceTxnError::UnlockedChannel));
        txn.lock_phase_b(&[s("b")]).await.expect("phase B");
        assert_eq!(
            txn.lock_phase_b(&[]).await,
            Err(SpaceTxnError::InvalidOperation("the transaction already holds phase B"))
        );
        txn.produce(store_op("a", "x"))
            .expect("phase B covers the own key");
        txn.produce(store_op("b", "y"))
            .expect("phase B covers the scope key");
        assert_eq!(txn.produce(store_op("c", "z")).err(), Some(SpaceTxnError::UnlockedChannel));
        txn.commit().await.expect("commit");
        assert_eq!(data_of(space.get_data(&s("a")).await), vec![s("x")]);
        assert_eq!(data_of(space.get_data(&s("b")).await), vec![s("y")]);
        assert!(space.get_data(&s("c")).await.is_empty());
    }
}
