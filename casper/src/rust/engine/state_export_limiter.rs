use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use comm::rust::peer_node::PeerNode;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{timeout_at, Instant};

pub const MAX_CONCURRENT_EXPORTS: usize = 2;
pub const MAX_PENDING_REQUESTS_PER_PEER: usize = 256;
pub const QUEUED_STREAM_BYTES_BUDGET: usize = 256 * 1024 * 1024;
pub const QUEUED_STREAM_BYTES_PER_PEER: usize = QUEUED_STREAM_BYTES_BUDGET / 4;
pub const QUEUED_STREAM_BYTES_WAIT: Duration = Duration::from_secs(30);
const QUEUED_STREAM_BYTES_POLL: Duration = Duration::from_millis(50);

struct PeerState {
    requests: usize,
    exporting: usize,
    turn: Arc<Semaphore>,
}

type PeerStates = Arc<Mutex<HashMap<PeerNode, PeerState>>>;

fn release(peers: &PeerStates, peer: &PeerNode, update: impl FnOnce(&mut PeerState)) {
    let mut peers = peers.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(state) = peers.get_mut(peer) {
        update(state);
        if state.requests == 0 && state.exporting == 0 {
            peers.remove(peer);
        }
    }
}

pub struct StateExportLimiter {
    exports: Arc<Semaphore>,
    peers: PeerStates,
    total_bytes: Mutex<Option<(Instant, usize)>>,
    max_concurrent_exports: usize,
    max_pending_per_peer: usize,
    queued_bytes_budget: usize,
    queued_bytes_per_peer: usize,
    queued_bytes_wait: Duration,
}

pub struct PeerSlot<'a> {
    limiter: &'a StateExportLimiter,
    peer: PeerNode,
    turn: Arc<Semaphore>,
}

impl Drop for PeerSlot<'_> {
    fn drop(&mut self) {
        release(&self.limiter.peers, &self.peer, |state| {
            state.requests = state.requests.saturating_sub(1)
        });
    }
}

pub struct ExportPermit {
    _export: OwnedSemaphorePermit,
    _turn: OwnedSemaphorePermit,
    peers: PeerStates,
    peer: PeerNode,
}

impl Drop for ExportPermit {
    fn drop(&mut self) {
        release(&self.peers, &self.peer, |state| {
            state.exporting = state.exporting.saturating_sub(1)
        });
    }
}

impl Default for StateExportLimiter {
    fn default() -> Self {
        Self::new(
            MAX_CONCURRENT_EXPORTS,
            MAX_PENDING_REQUESTS_PER_PEER,
            QUEUED_STREAM_BYTES_BUDGET,
            QUEUED_STREAM_BYTES_PER_PEER,
            QUEUED_STREAM_BYTES_WAIT,
        )
    }
}

impl StateExportLimiter {
    pub fn new(
        max_concurrent_exports: usize,
        max_pending_per_peer: usize,
        queued_bytes_budget: usize,
        queued_bytes_per_peer: usize,
        queued_bytes_wait: Duration,
    ) -> Self {
        Self {
            exports: Arc::new(Semaphore::new(max_concurrent_exports)),
            peers: Arc::new(Mutex::new(HashMap::new())),
            total_bytes: Mutex::new(None),
            max_concurrent_exports,
            max_pending_per_peer,
            queued_bytes_budget,
            queued_bytes_per_peer,
            queued_bytes_wait,
        }
    }

    pub fn reserve(&self, peer: &PeerNode) -> Option<PeerSlot<'_>> {
        let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        let state = peers.entry(peer.clone()).or_insert_with(|| PeerState {
            requests: 0,
            exporting: 0,
            turn: Arc::new(Semaphore::new(self.max_concurrent_exports)),
        });
        if state.requests >= self.max_pending_per_peer {
            return None;
        }
        state.requests += 1;
        Some(PeerSlot {
            limiter: self,
            peer: peer.clone(),
            turn: Arc::clone(&state.turn),
        })
    }

    pub(crate) fn try_acquire(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.exports).try_acquire_owned().ok()
    }

    pub async fn acquire<R, E, F>(
        &self,
        slot: &PeerSlot<'_>,
        total_bytes: impl Fn() -> usize,
        peer_bytes: impl Fn() -> usize,
        reserve_queue_slot: impl Fn() -> F,
        queue_slot_is_active: impl Fn(&R) -> bool,
    ) -> Result<Option<(ExportPermit, R)>, E>
    where
        F: Future<Output = Result<Option<R>, E>>,
    {
        let deadline = Instant::now() + self.queued_bytes_wait;
        let Ok(Ok(turn)) = timeout_at(deadline, Arc::clone(&slot.turn).acquire_owned()).await
        else {
            return Ok(None);
        };
        let (export, queue_slot) = loop {
            if self.measured_total_bytes(&total_bytes) < self.queued_bytes_budget
                && peer_bytes() < self.queued_bytes_per_peer
            {
                let Ok(reserved) = timeout_at(deadline, reserve_queue_slot()).await else {
                    return Ok(None);
                };
                if let Some(queue_slot) = reserved? {
                    let Ok(Ok(export)) =
                        timeout_at(deadline, Arc::clone(&self.exports).acquire_owned()).await
                    else {
                        return Ok(None);
                    };
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    if queue_slot_is_active(&queue_slot)
                        && self.fresh_total_bytes(&total_bytes) < self.queued_bytes_budget
                        && peer_bytes() < self.queued_bytes_per_peer
                    {
                        break (export, queue_slot);
                    }
                }
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            tokio::time::sleep(QUEUED_STREAM_BYTES_POLL).await;
        };
        {
            let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(state) = peers.get_mut(&slot.peer) {
                state.exporting += 1;
            }
        }
        Ok(Some((
            ExportPermit {
                _export: export,
                _turn: turn,
                peers: Arc::clone(&self.peers),
                peer: slot.peer.clone(),
            },
            queue_slot,
        )))
    }

    fn measured_total_bytes(&self, measure: &impl Fn() -> usize) -> usize {
        let mut measured = self
            .total_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match *measured {
            Some((at, bytes)) if at.elapsed() < QUEUED_STREAM_BYTES_POLL => bytes,
            _ => {
                let bytes = measure();
                *measured = Some((Instant::now(), bytes));
                bytes
            }
        }
    }

    fn fresh_total_bytes(&self, measure: &impl Fn() -> usize) -> usize {
        let bytes = measure();
        *self
            .total_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), bytes));
        bytes
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use comm::rust::peer_node::{Endpoint, NodeIdentifier};
    use comm::rust::transport::stream_observable::StreamObservable;
    use comm::rust::transport::transport_layer::Blob;
    use dashmap::DashMap;
    use futures::StreamExt;
    use models::routing::Packet;
    use prost::bytes::Bytes;

    use super::*;

    fn peer(name: &'static str) -> PeerNode {
        PeerNode {
            id: NodeIdentifier {
                key: Bytes::from_static(name.as_bytes()),
            },
            endpoint: Endpoint::new(format!("{name}.invalid"), 40400, 40404),
        }
    }

    fn unbounded(max_concurrent_exports: usize) -> StateExportLimiter {
        StateExportLimiter::new(
            max_concurrent_exports,
            usize::MAX,
            usize::MAX,
            usize::MAX,
            QUEUED_STREAM_BYTES_WAIT,
        )
    }

    fn no_bytes() -> usize { 0 }

    async fn any_queue_slot() -> Result<Option<()>, ()> { Ok(Some(())) }

    async fn no_queue_slot() -> Result<Option<()>, ()> { Ok(None) }

    fn always_active<R>(_slot: &R) -> bool { true }

    async fn admit(limiter: &StateExportLimiter, slot: &PeerSlot<'_>) -> Option<ExportPermit> {
        limiter
            .acquire(slot, no_bytes, no_bytes, any_queue_slot, always_active)
            .await
            .unwrap()
            .map(|(permit, ())| permit)
    }

    fn peer_state(limiter: &StateExportLimiter, peer: &PeerNode) -> Option<(usize, usize)> {
        limiter
            .peers
            .lock()
            .unwrap()
            .get(peer)
            .map(|state| (state.requests, state.exporting))
    }

    fn blob(type_id: &str) -> Blob {
        Blob {
            sender: peer("server"),
            packet: Packet {
                type_id: type_id.to_string(),
                content: Bytes::from_static(b"page"),
            },
        }
    }

    #[test]
    fn reserve_caps_pending_requests_per_peer_and_releases_on_drop() {
        let limiter = StateExportLimiter::new(1, 2, usize::MAX, usize::MAX, Duration::ZERO);
        let a = peer("a");

        let first = limiter.reserve(&a).expect("first slot");
        let second = limiter.reserve(&a).expect("second slot");
        assert!(limiter.reserve(&a).is_none(), "third slot exceeds the cap");
        assert!(
            limiter.reserve(&peer("b")).is_some(),
            "the cap applies per peer"
        );

        drop(first);
        let third = limiter.reserve(&a).expect("a released slot is reusable");
        drop((second, third));
        assert!(limiter.peers.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn acquire_limits_concurrent_exports() {
        let limiter = unbounded(2);
        let (a, b, c) = (peer("a"), peer("b"), peer("c"));
        let (slot_a, slot_b, slot_c) = (
            limiter.reserve(&a).unwrap(),
            limiter.reserve(&b).unwrap(),
            limiter.reserve(&c).unwrap(),
        );
        let first = admit(&limiter, &slot_a).await.expect("first permit");
        let _second = admit(&limiter, &slot_b).await.expect("second permit");

        let third = admit(&limiter, &slot_c);
        tokio::pin!(third);
        assert!(
            futures::poll!(third.as_mut()).is_pending(),
            "a third export waits for a permit"
        );

        drop(first);
        assert!(third.await.is_some());
    }

    #[tokio::test]
    async fn cancelling_request_keeps_permit_until_blocking_export_exits() {
        let limiter = Arc::new(unbounded(1));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let permit = limiter.try_acquire().unwrap();
        let request = tokio::spawn(async move {
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            })
            .await
            .unwrap();
        });

        started_rx.await.unwrap();
        request.abort();
        let cancelled = request.await.unwrap_err().is_cancelled();
        let still_busy = limiter.try_acquire().is_none();
        release_tx.send(()).unwrap();
        assert!(cancelled);
        assert!(still_busy);
        let a = peer("a");
        let slot = limiter.reserve(&a).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(5), admit(&limiter, &slot))
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_cancelled_request_keeps_the_peer_entry_until_its_export_finishes() {
        let limiter = unbounded(2);
        let a = peer("a");
        let old_slot = limiter.reserve(&a).unwrap();
        let old_export = admit(&limiter, &old_slot).await.unwrap();
        drop(old_slot);
        assert_eq!(peer_state(&limiter, &a), Some((0, 1)));

        let new_slot = limiter.reserve(&a).unwrap();
        let new_export = admit(&limiter, &new_slot).await.unwrap();
        assert_eq!(peer_state(&limiter, &a), Some((1, 2)));

        drop(old_export);
        assert_eq!(
            peer_state(&limiter, &a),
            Some((1, 1)),
            "the old export releases only its own count"
        );

        drop((new_export, new_slot));
        assert!(limiter.peers.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn acquire_waits_while_queued_bytes_exceed_the_budget() {
        let limiter =
            StateExportLimiter::new(1, usize::MAX, 100, usize::MAX, Duration::from_secs(30));
        let queued = Arc::new(AtomicUsize::new(100));
        let total = || queued.load(Ordering::SeqCst);
        let a = peer("a");
        let slot = limiter.reserve(&a).unwrap();

        let drained = queued.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drained.store(99, Ordering::SeqCst);
        });
        let started = Instant::now();
        let permit = limiter
            .acquire(&slot, total, no_bytes, any_queue_slot, always_active)
            .await
            .unwrap();
        assert!(permit.is_some());
        assert!(started.elapsed() >= Duration::from_secs(5));
        drop(permit);

        queued.store(100, Ordering::SeqCst);
        tokio::time::sleep(QUEUED_STREAM_BYTES_POLL).await;
        assert!(
            limiter
                .acquire(&slot, total, no_bytes, any_queue_slot, always_active)
                .await
                .unwrap()
                .is_none(),
            "the request is dropped when the queue does not drain in time"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_requests_share_one_total_bytes_measurement_per_poll_interval() {
        let wait = Duration::from_secs(1);
        let limiter = StateExportLimiter::new(1, usize::MAX, 100, usize::MAX, wait);
        let measured = AtomicUsize::new(0);
        let total = || {
            measured.fetch_add(1, Ordering::SeqCst);
            100
        };
        let slots: Vec<_> = ["a", "b", "c", "d", "e", "f", "g", "h"]
            .into_iter()
            .map(|name| limiter.reserve(&peer(name)).unwrap())
            .collect();

        let results =
            futures::future::join_all(slots.iter().map(|slot| {
                limiter.acquire(slot, &total, no_bytes, any_queue_slot, always_active)
            }))
            .await;

        assert!(results.into_iter().all(|result| result.unwrap().is_none()));
        let polls = (wait.as_millis() / QUEUED_STREAM_BYTES_POLL.as_millis()) as usize + 1;
        assert!(
            measured.load(Ordering::SeqCst) <= polls,
            "{} measurements for {polls} poll intervals",
            measured.load(Ordering::SeqCst)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_exports_recheck_the_budget_when_they_get_a_permit() {
        let limiter =
            StateExportLimiter::new(1, usize::MAX, 100, usize::MAX, Duration::from_secs(30));
        let queued = AtomicUsize::new(0);
        let total = || queued.load(Ordering::SeqCst);
        let slots: Vec<_> = ["a", "b", "c", "d"]
            .into_iter()
            .map(|name| limiter.reserve(&peer(name)).unwrap())
            .collect();
        let (running, ()) = limiter
            .acquire(&slots[0], total, no_bytes, any_queue_slot, always_active)
            .await
            .unwrap()
            .unwrap();
        let started = Instant::now();

        let waiters = futures::future::join_all(slots[1..].iter().map(|slot| async {
            let admitted = limiter
                .acquire(slot, total, no_bytes, any_queue_slot, always_active)
                .await
                .unwrap();
            admitted.map(|_| started.elapsed())
        }));
        let control = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            queued.store(100, Ordering::SeqCst);
            drop(running);
            tokio::time::sleep(Duration::from_secs(5)).await;
            queued.store(0, Ordering::SeqCst);
        };
        let (admitted, ()) = tokio::join!(waiters, control);

        for at in admitted {
            let at = at.expect("the waiter starts once the queues drain");
            assert!(
                at >= Duration::from_secs(6),
                "an export started at {at:?} while the queues were over the budget"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_reservation_that_ends_after_the_wait_limit_is_rejected() {
        let limiter = StateExportLimiter::new(
            1,
            usize::MAX,
            usize::MAX,
            usize::MAX,
            Duration::from_secs(30),
        );
        let a = peer("a");
        let slot = limiter.reserve(&a).unwrap();
        let slow_reservation = || async {
            tokio::time::sleep(Duration::from_secs(40)).await;
            Ok::<_, ()>(Some(()))
        };

        let started = Instant::now();
        let admitted = limiter
            .acquire(&slot, no_bytes, no_bytes, slow_reservation, always_active)
            .await
            .unwrap();

        assert!(admitted.is_none());
        assert_eq!(started.elapsed(), Duration::from_secs(30));
        assert!(limiter.try_acquire().is_some(), "the export permit is free");
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_with_many_requests_does_not_delay_another_peer() {
        let limiter = unbounded(1);
        let (a, b) = (peer("a"), peer("b"));
        let slots_a: Vec<_> = (0..16).map(|_| limiter.reserve(&a).unwrap()).collect();
        let slot_b = limiter.reserve(&b).unwrap();
        let order = Mutex::new(Vec::new());

        let requests = slots_a
            .iter()
            .map(|slot| (slot, "a"))
            .chain(std::iter::once((&slot_b, "b")))
            .map(|(slot, name)| {
                let limiter = &limiter;
                let order = &order;
                async move {
                    let _permit = admit(limiter, slot).await.unwrap();
                    order.lock().unwrap().push(name);
                    tokio::task::yield_now().await;
                }
            });
        futures::future::join_all(requests).await;

        let order = order.into_inner().unwrap();
        let position = order.iter().position(|name| *name == "b").unwrap();
        assert!(
            position <= limiter.max_concurrent_exports,
            "peer b waited behind {position} exports of peer a: {order:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_that_does_not_read_its_stream_holds_no_export_permit() {
        let limiter = StateExportLimiter::new(1, usize::MAX, 1000, 100, Duration::from_secs(30));
        let (slow, fast) = (peer("slow"), peer("fast"));
        let slow_slot = limiter.reserve(&slow).unwrap();
        let fast_slot = limiter.reserve(&fast).unwrap();
        let total = || 100;

        let slow_request =
            limiter.acquire(&slow_slot, total, || 100, any_queue_slot, always_active);
        tokio::pin!(slow_request);
        assert!(futures::poll!(slow_request.as_mut()).is_pending());

        let started = Instant::now();
        let fast_permit = limiter
            .acquire(&fast_slot, total, no_bytes, any_queue_slot, always_active)
            .await
            .unwrap();
        assert!(fast_permit.is_some());
        assert_eq!(started.elapsed(), Duration::ZERO);
        drop(fast_permit);

        assert!(
            slow_request.await.unwrap().is_none(),
            "the stalled peer's request is dropped after the wait"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_wait_limit_starts_when_the_request_is_admitted() {
        let limiter = StateExportLimiter::new(
            1,
            usize::MAX,
            usize::MAX,
            usize::MAX,
            Duration::from_secs(30),
        );
        let a = peer("a");
        let (first, second) = (limiter.reserve(&a).unwrap(), limiter.reserve(&a).unwrap());

        let started = Instant::now();
        let (first, second) = tokio::join!(
            limiter.acquire(&first, no_bytes, no_bytes, no_queue_slot, always_active),
            limiter.acquire(&second, no_bytes, no_bytes, no_queue_slot, always_active),
        );

        assert!(first.unwrap().is_none());
        assert!(second.unwrap().is_none());
        assert!(
            started.elapsed() <= Duration::from_secs(30) + QUEUED_STREAM_BYTES_POLL,
            "the request waiting for the peer turn waited {:?}",
            started.elapsed()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_export_starts_while_the_peer_stream_queue_is_full() {
        let limiter = StateExportLimiter::new(
            2,
            usize::MAX,
            usize::MAX,
            usize::MAX,
            Duration::from_secs(30),
        );
        let a = peer("a");
        let mut queue = StreamObservable::new(a.clone(), 1, Arc::new(DashMap::new()));
        let mut sent = queue.subscribe().unwrap();
        let queue = Arc::new(queue);
        let reserve = || {
            let queue = Arc::clone(&queue);
            async move { Ok::<_, ()>(queue.try_reserve().then_some(())) }
        };
        queue.enque(&blob("BlockMessage")).await.unwrap();
        let slot = limiter.reserve(&a).unwrap();

        let request = limiter.acquire(&slot, no_bytes, no_bytes, reserve, always_active);
        tokio::pin!(request);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(futures::poll!(request.as_mut()).is_pending());

        assert_eq!(sent.next().await.unwrap().size, 4);
        assert!(request.await.unwrap().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn no_export_starts_with_a_place_in_a_queue_replaced_while_waiting_for_a_permit() {
        let limiter = unbounded(1);
        let (a, b) = (peer("a"), peer("b"));
        let queue = || StreamObservable::new(b.clone(), 1, Arc::new(DashMap::new()));
        let original = Arc::new(queue());
        let active = Mutex::new(Arc::clone(&original));
        let reserve = || {
            let queue = Arc::clone(&active.lock().unwrap());
            async move { Ok::<_, ()>(queue.try_reserve().then_some(queue)) }
        };
        let is_active =
            |reserved: &Arc<StreamObservable>| Arc::ptr_eq(reserved, &active.lock().unwrap());
        let (slot_a, slot_b) = (limiter.reserve(&a).unwrap(), limiter.reserve(&b).unwrap());
        let running = admit(&limiter, &slot_a).await.unwrap();

        let started = Instant::now();
        let request = async {
            let admitted = limiter
                .acquire(&slot_b, no_bytes, no_bytes, reserve, is_active)
                .await
                .unwrap();
            (admitted, started.elapsed())
        };
        let control = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(original.queued().packets, 1, "the request holds a place");
            let mut full = queue();
            let mut sent = full.subscribe().unwrap();
            full.enque(&blob("BlockMessage")).await.unwrap();
            let full = Arc::new(full);
            *active.lock().unwrap() = Arc::clone(&full);
            original.close_and_discard();
            drop(running);

            tokio::time::sleep(Duration::from_secs(5)).await;
            assert!(
                limiter.try_acquire().is_some(),
                "the waiting request holds no export permit"
            );
            let packet = sent.next().await.unwrap();
            full.sent(&packet);
            full
        };
        let ((admitted, at), replacement) = tokio::join!(request, control);

        let (_permit, reserved) = admitted.expect("the replacement queue has room");
        assert!(Arc::ptr_eq(&reserved, &replacement));
        assert!(
            at >= Duration::from_secs(6),
            "the export started at {at:?} without a place in the active queue"
        );
    }

    #[tokio::test]
    async fn a_page_keeps_its_reserved_place_when_another_message_fills_the_queue() {
        let limiter = unbounded(2);
        let a = peer("a");
        let cache = Arc::new(DashMap::new());
        let mut queue = StreamObservable::new(a.clone(), 2, Arc::clone(&cache));
        let mut sent = queue.subscribe().unwrap();
        let queue = Arc::new(queue);
        let reserve = || {
            let queue = Arc::clone(&queue);
            async move { Ok::<_, ()>(queue.try_reserve().then_some(())) }
        };
        let slot = limiter.reserve(&a).unwrap();
        let (_permit, ()) = limiter
            .acquire(&slot, no_bytes, no_bytes, reserve, always_active)
            .await
            .unwrap()
            .expect("the queue has room");

        queue.enque(&blob("FloorCacheResponse")).await.unwrap();
        queue.enque(&blob("BlockMessage")).await.unwrap();
        queue
            .enque_reserved(&blob("StoreItemsMessage"))
            .await
            .unwrap();

        let mut delivered = Vec::new();
        for _ in 0..2 {
            let packet = sent.next().await.unwrap();
            delivered.push(cache.get(&packet.key).unwrap().type_id.clone());
            queue.sent(&packet);
        }
        assert_eq!(delivered, ["FloorCacheResponse", "StoreItemsMessage"]);
        assert_eq!(queue.queued().packets, 0);
    }
}
