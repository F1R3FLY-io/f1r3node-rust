use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use comm::rust::peer_node::PeerNode;
use comm::rust::transport::transport_layer::PeerStreamQueue;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

pub const MAX_CONCURRENT_EXPORTS: usize = 2;
pub const MAX_PENDING_REQUESTS_PER_PEER: usize = 256;
pub const QUEUED_STREAM_BYTES_BUDGET: usize = 256 * 1024 * 1024;
pub const QUEUED_STREAM_BYTES_PER_PEER: usize = QUEUED_STREAM_BYTES_BUDGET / 4;
pub const QUEUED_STREAM_BYTES_WAIT: Duration = Duration::from_secs(30);
const QUEUED_STREAM_BYTES_POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, Default)]
pub struct StreamLoad {
    pub total_bytes: usize,
    pub peer: PeerStreamQueue,
}

struct PeerState {
    requests: usize,
    exporting: usize,
    turn: Arc<Semaphore>,
}

type PeerStates = Arc<Mutex<HashMap<PeerNode, PeerState>>>;

pub struct StateExportLimiter {
    exports: Arc<Semaphore>,
    peers: PeerStates,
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
        let mut peers = self
            .limiter
            .peers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = peers.get_mut(&self.peer) {
            state.requests -= 1;
            if state.requests == 0 {
                peers.remove(&self.peer);
            }
        }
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
        let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(state) = peers.get_mut(&self.peer) {
            state.exporting -= 1;
        }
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

    pub async fn acquire(
        &self,
        slot: &PeerSlot<'_>,
        load: impl Fn() -> StreamLoad,
    ) -> Option<ExportPermit> {
        let turn = Arc::clone(&slot.turn).acquire_owned().await.ok()?;
        let deadline = Instant::now() + self.queued_bytes_wait;
        loop {
            while !self.has_room(&slot.peer, &load()) {
                if Instant::now() >= deadline {
                    return None;
                }
                tokio::time::sleep(QUEUED_STREAM_BYTES_POLL).await;
            }
            let export = Arc::clone(&self.exports).acquire_owned().await.ok()?;
            if self.start_export(&slot.peer, &load()) {
                return Some(ExportPermit {
                    _export: export,
                    _turn: turn,
                    peers: Arc::clone(&self.peers),
                    peer: slot.peer.clone(),
                });
            }
        }
    }

    fn fits(&self, exporting: usize, load: &StreamLoad) -> bool {
        load.total_bytes < self.queued_bytes_budget
            && load.peer.bytes < self.queued_bytes_per_peer
            && load.peer.packets.saturating_add(exporting) < load.peer.capacity
    }

    fn has_room(&self, peer: &PeerNode, load: &StreamLoad) -> bool {
        let peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        let exporting = peers.get(peer).map_or(0, |state| state.exporting);
        self.fits(exporting, load)
    }

    fn start_export(&self, peer: &PeerNode, load: &StreamLoad) -> bool {
        let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(state) = peers.get_mut(peer) else {
            return false;
        };
        if !self.fits(state.exporting, load) {
            return false;
        }
        state.exporting += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use comm::rust::peer_node::{Endpoint, NodeIdentifier};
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
            Duration::ZERO,
        )
    }

    fn idle() -> StreamLoad { StreamLoad::default() }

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
        let first = limiter.acquire(&slot_a, idle).await.expect("first permit");
        let _second = limiter.acquire(&slot_b, idle).await.expect("second permit");

        let third = limiter.acquire(&slot_c, idle);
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
            tokio::time::timeout(Duration::from_secs(5), limiter.acquire(&slot, idle))
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn acquire_waits_while_queued_bytes_exceed_the_budget() {
        let limiter =
            StateExportLimiter::new(1, usize::MAX, 100, usize::MAX, Duration::from_secs(30));
        let queued = Arc::new(AtomicUsize::new(100));
        let load = || StreamLoad {
            total_bytes: queued.load(Ordering::SeqCst),
            ..StreamLoad::default()
        };
        let a = peer("a");
        let slot = limiter.reserve(&a).unwrap();

        let drained = queued.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drained.store(99, Ordering::SeqCst);
        });
        let started = Instant::now();
        let permit = limiter.acquire(&slot, load).await;
        assert!(permit.is_some());
        assert!(started.elapsed() >= Duration::from_secs(5));
        drop(permit);

        queued.store(100, Ordering::SeqCst);
        assert!(
            limiter.acquire(&slot, load).await.is_none(),
            "the request is dropped when the queue does not drain in time"
        );
    }

    #[tokio::test]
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
                    let _permit = limiter.acquire(slot, idle).await.unwrap();
                    order.lock().unwrap().push(name);
                    tokio::task::yield_now().await;
                }
            });
        futures::future::join_all(requests).await;

        let order = order.into_inner().unwrap();
        let position = order.iter().position(|name| *name == "b").unwrap();
        assert!(
            position <= MAX_CONCURRENT_EXPORTS,
            "peer b waited behind {position} exports of peer a: {order:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_peer_that_does_not_read_its_stream_holds_no_export_permit() {
        let limiter = StateExportLimiter::new(1, usize::MAX, 1000, 100, Duration::from_secs(30));
        let (slow, fast) = (peer("slow"), peer("fast"));
        let slow_slot = limiter.reserve(&slow).unwrap();
        let fast_slot = limiter.reserve(&fast).unwrap();
        let stalled = || StreamLoad {
            total_bytes: 100,
            peer: PeerStreamQueue {
                bytes: 100,
                ..PeerStreamQueue::default()
            },
        };
        let draining = || StreamLoad {
            total_bytes: 100,
            ..StreamLoad::default()
        };

        let slow_request = limiter.acquire(&slow_slot, stalled);
        tokio::pin!(slow_request);
        assert!(futures::poll!(slow_request.as_mut()).is_pending());

        let started = Instant::now();
        let fast_permit = limiter.acquire(&fast_slot, draining).await;
        assert!(fast_permit.is_some());
        assert_eq!(started.elapsed(), Duration::ZERO);
        drop(fast_permit);

        assert!(
            slow_request.await.is_none(),
            "the stalled peer's request is dropped after the wait"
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
        let queued = Arc::new(AtomicUsize::new(1));
        let load = || StreamLoad {
            total_bytes: 0,
            peer: PeerStreamQueue {
                packets: queued.load(Ordering::SeqCst),
                bytes: 0,
                capacity: 2,
            },
        };
        let first_slot = limiter.reserve(&a).unwrap();
        let second_slot = limiter.reserve(&a).unwrap();

        let first = limiter.acquire(&first_slot, load).await;
        assert!(
            first.is_some(),
            "one queued packet leaves room for one more"
        );

        let second = limiter.acquire(&second_slot, load);
        tokio::pin!(second);
        assert!(
            futures::poll!(second.as_mut()).is_pending(),
            "the export in progress takes the last place in the queue"
        );

        queued.store(2, Ordering::SeqCst);
        drop(first);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(futures::poll!(second.as_mut()).is_pending());

        queued.store(1, Ordering::SeqCst);
        assert!(second.await.is_some());
    }
}
