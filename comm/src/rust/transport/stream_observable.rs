// See comm/src/main/scala/coop/rchain/comm/transport/StreamObservable.scala

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use chrono::{NaiveDateTime, Utc};

use crate::rust::errors::CommError;
use crate::rust::metrics_constants::{
    STREAM_CACHE_BYTES_METRIC, STREAM_CACHE_ENTRIES_METRIC, TRANSPORT_METRICS_SOURCE,
};
use crate::rust::peer_node::PeerNode;
use crate::rust::transport::limited_buffer::{
    FlumeLimitedBuffer, LimitedBuffer, LimitedBufferObservable,
};
use crate::rust::transport::packet_ops::{OutgoingPacketCache, PacketExt};
use crate::rust::transport::transport_layer::{Blob, PeerStreamQueue};

const STREAM_CACHE_STALE_TTL_SECS: i64 = 120;
const STREAM_CACHE_CLEANUP_EVERY_ENQUEUES: usize = 256;
const STREAM_CACHE_HARD_MAX_ENTRIES: usize = 4096;
static STREAM_CACHE_ENQUEUES: AtomicUsize = AtomicUsize::new(0);

/// Stream message containing a cache key and sender peer
#[derive(Debug, Clone)]
pub struct Stream {
    pub key: String,
    pub sender: PeerNode,
    pub size: usize,
}

#[derive(Debug, Default)]
struct Outstanding {
    reserved: usize,
    packets: usize,
    bytes: usize,
}

impl Outstanding {
    fn remove(&mut self, size: usize) {
        self.packets = self.packets.saturating_sub(1);
        self.bytes = self.bytes.saturating_sub(size);
    }
}

/// StreamObservable provides bounded buffering for streaming messages with overflow handling
#[derive(Debug)]
pub struct StreamObservable {
    peer: PeerNode,
    cache: OutgoingPacketCache,
    subject: FlumeLimitedBuffer<Stream>,
    outstanding: Mutex<Outstanding>,
}

impl StreamObservable {
    fn update_stream_cache_metrics(&self) {
        let entries = self.cache.len();
        let total_bytes: usize = self
            .cache
            .iter()
            .map(|entry| entry.value().content.len())
            .sum();
        metrics::gauge!(STREAM_CACHE_ENTRIES_METRIC, "source" => TRANSPORT_METRICS_SOURCE)
            .set(entries as f64);
        metrics::gauge!(STREAM_CACHE_BYTES_METRIC, "source" => TRANSPORT_METRICS_SOURCE)
            .set(total_bytes as f64);
    }

    fn maybe_cleanup_stale_cache_entries(&self) {
        let count = STREAM_CACHE_ENQUEUES.fetch_add(1, Ordering::Relaxed) + 1;
        let len = self.cache.len();
        let should_run = len >= STREAM_CACHE_HARD_MAX_ENTRIES
            || count.is_multiple_of(STREAM_CACHE_CLEANUP_EVERY_ENQUEUES);
        if !should_run {
            return;
        }

        let now_ts = Utc::now().timestamp();
        let mut removed = 0usize;
        let stale_keys: Vec<String> = self
            .cache
            .iter()
            .filter_map(|entry| {
                let key = entry.key();
                Self::cache_key_timestamp(key).and_then(|ts| {
                    if now_ts.saturating_sub(ts) > STREAM_CACHE_STALE_TTL_SECS {
                        Some(key.clone())
                    } else {
                        None
                    }
                })
            })
            .collect();

        removed += stale_keys
            .iter()
            .filter(|k| self.cache.remove(k.as_str()).is_some())
            .count();

        if self.cache.len() > STREAM_CACHE_HARD_MAX_ENTRIES {
            let overflow = self.cache.len() - STREAM_CACHE_HARD_MAX_ENTRIES;
            let mut candidates: Vec<(i64, String)> = self
                .cache
                .iter()
                .filter_map(|entry| {
                    Self::cache_key_timestamp(entry.key()).map(|ts| (ts, entry.key().clone()))
                })
                .collect();

            if candidates.is_empty() {
                candidates = self
                    .cache
                    .iter()
                    .map(|entry| (i64::MAX, entry.key().clone()))
                    .collect();
            }

            candidates.sort_by_key(|(ts, _)| *ts);
            removed += candidates
                .into_iter()
                .take(overflow)
                .filter(|(_, key)| self.cache.remove(key).is_some())
                .count();
        }

        if removed > 0 {
            tracing::debug!(
                "Stream cache GC removed {} entries (cache_len_now={}).",
                removed,
                self.cache.len()
            );
        }

        self.update_stream_cache_metrics();
    }

    fn cache_key_timestamp(key: &str) -> Option<i64> {
        // Keys look like: "packet_receive/YYYYmmddHHMMSS_ab12cd34"
        let suffix = key.split('/').nth(1)?;
        let ts_part = suffix.split('_').next()?;
        let parsed = NaiveDateTime::parse_from_str(ts_part, "%Y%m%d%H%M%S").ok()?;
        Some(parsed.and_utc().timestamp())
    }

    /// Create a new StreamObservable with the given peer, buffer size, and cache
    pub fn new(peer: PeerNode, buffer_size: usize, cache: OutgoingPacketCache) -> Self {
        let subject = FlumeLimitedBuffer::drop_new_observable(buffer_size);

        Self {
            peer,
            cache,
            subject,
            outstanding: Mutex::new(Outstanding::default()),
        }
    }

    fn outstanding(&self) -> std::sync::MutexGuard<'_, Outstanding> {
        self.outstanding
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn queued(&self) -> PeerStreamQueue {
        let outstanding = self.outstanding();
        PeerStreamQueue {
            packets: outstanding.packets + outstanding.reserved,
            bytes: outstanding.bytes,
            capacity: self.subject.buffer_size(),
        }
    }

    pub fn try_reserve(&self) -> bool {
        let mut outstanding = self.outstanding();
        if self.subject.is_complete()
            || self.subject.len() + outstanding.reserved >= self.subject.buffer_size()
        {
            return false;
        }
        outstanding.reserved += 1;
        true
    }

    pub fn release_reservation(&self) {
        let mut outstanding = self.outstanding();
        outstanding.reserved = outstanding.reserved.saturating_sub(1);
    }

    fn push(&self, stream_msg: Stream, reserved: bool) -> bool {
        let mut outstanding = self.outstanding();
        if reserved {
            outstanding.reserved = outstanding.reserved.saturating_sub(1);
        } else if self.subject.len() + outstanding.reserved >= self.subject.buffer_size() {
            return false;
        }
        let size = stream_msg.size;
        let pushed = self.subject.push_next(stream_msg);
        if pushed {
            outstanding.packets += 1;
            outstanding.bytes += size;
        }
        pushed
    }

    /// Enqueue a blob for streaming
    pub async fn enque(&self, blob: &Blob) -> Result<(), CommError> { self.enque_into(blob, false) }

    pub async fn enque_reserved(&self, blob: &Blob) -> Result<(), CommError> {
        self.enque_into(blob, true)
    }

    fn enque_into(&self, blob: &Blob, reserved: bool) -> Result<(), CommError> {
        if self.subject.is_complete() {
            if reserved {
                self.release_reservation();
            }
            return Err(CommError::PeerUnavailable(self.peer.to_address()));
        }
        // Log stream information
        tracing::debug!(
            "Pushing message to {} stream message queue.",
            self.peer.endpoint.host
        );

        // Prevent unbounded cache growth if stream workers or channels churn.
        self.maybe_cleanup_stale_cache_entries();

        // Store blob packet in cache
        let store_result = blob.packet.store(&self.cache);

        match store_result {
            Ok(key) => {
                // Successfully stored

                // Create stream message
                let stream_msg = Stream {
                    key: key.clone(),
                    sender: blob.sender.clone(),
                    size: blob.packet.content.len(),
                };

                // Try to push to buffer
                let push_succeed = self.push(stream_msg, reserved);

                if !push_succeed && self.subject.is_complete() {
                    self.cache.remove(&key);
                    self.update_stream_cache_metrics();
                    return Err(CommError::PeerUnavailable(self.peer.to_address()));
                }

                if !push_succeed {
                    // Buffer is full
                    tracing::warn!(
                        "Client stream message queue for {} is full ({} items). Dropping message.",
                        self.peer.endpoint.host,
                        self.subject.buffer_size()
                    );
                    // Clean up cache
                    self.cache.remove(&key);
                }
                self.update_stream_cache_metrics();
            }
            Err(e) => {
                if reserved {
                    self.release_reservation();
                }
                tracing::error!(error = %e, "blob packet cache store failed");
                self.update_stream_cache_metrics();
            }
        }

        // Keep cache strictly bounded even under bursty concurrent enqueue.
        if self.cache.len() > STREAM_CACHE_HARD_MAX_ENTRIES {
            self.maybe_cleanup_stale_cache_entries();
        }

        Ok(())
    }

    /// Close the queue and remove the cache entries of every packet not yet
    /// taken by the subscriber. Returns the number of packets discarded.
    pub fn close_and_discard(&self) -> usize {
        let discarded = {
            let mut outstanding = self.outstanding();
            let discarded = self.subject.close_and_drain();
            for stream_msg in &discarded {
                outstanding.remove(stream_msg.size);
            }
            discarded
        };
        for stream_msg in &discarded {
            self.cache.remove(&stream_msg.key);
        }
        self.update_stream_cache_metrics();
        discarded.len()
    }

    pub fn close_if_idle(&self) -> bool {
        let outstanding = self.outstanding();
        if self.subject.is_complete() {
            return true;
        }
        if outstanding.packets + outstanding.reserved > 0 {
            return false;
        }
        self.subject.complete();
        true
    }

    /// Check if the stream is complete
    pub fn is_complete(&self) -> bool { self.subject.is_complete() }

    /// Get a stream subscription
    pub fn subscribe(&mut self) -> Option<impl tokio_stream::Stream<Item = Stream> + Unpin> {
        self.subject.subscribe()
    }

    pub fn sent(&self, stream_msg: &Stream) { self.outstanding().remove(stream_msg.size); }

    /// Get the peer this observable is associated with
    pub fn peer(&self) -> &PeerNode { &self.peer }

    /// Get the buffer size
    pub fn buffer_size(&self) -> usize { self.subject.buffer_size() }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dashmap::DashMap;
    use models::routing::Packet;
    use prost::bytes::Bytes;
    use tokio_stream::StreamExt;

    use super::*;
    use crate::rust::peer_node::{Endpoint, NodeIdentifier};

    fn create_test_peer() -> PeerNode {
        PeerNode {
            id: NodeIdentifier {
                key: Bytes::from("test_peer"),
            },
            endpoint: Endpoint::new("127.0.0.1".to_string(), 8080, 8080),
        }
    }

    fn create_test_cache() -> OutgoingPacketCache { Arc::new(DashMap::new()) }

    fn create_test_blob(sender: PeerNode, content: Vec<u8>) -> Blob {
        Blob {
            sender,
            packet: Packet {
                type_id: "TestPacket".to_string(),
                content: Bytes::from(content),
            },
        }
    }

    #[tokio::test]
    async fn test_stream_observable_creation() {
        let peer = create_test_peer();
        let cache = create_test_cache();
        let buffer_size = 10;

        let observable = StreamObservable::new(peer.clone(), buffer_size, cache);

        assert_eq!(observable.peer().id.key, peer.id.key);
        assert_eq!(observable.buffer_size(), buffer_size);
        assert!(!observable.is_complete());
    }

    #[tokio::test]
    async fn test_enque_and_subscribe() {
        let peer = create_test_peer();
        let cache = create_test_cache();
        let mut observable = StreamObservable::new(peer.clone(), 10, cache.clone());

        // Get the stream first
        let mut subscription = observable.subscribe().expect("Should get subscription");

        // Create and enqueue a blob
        let sender = create_test_peer();
        let blob = create_test_blob(sender.clone(), vec![1, 2, 3, 4, 5]);

        let result = observable.enque(&blob).await;
        assert!(result.is_ok());

        // Read from stream
        if let Some(stream_msg) = subscription.next().await {
            assert!(stream_msg.key.starts_with("packet_receive/"));
            assert_eq!(stream_msg.sender.id.key, sender.id.key);

            // Verify packet was stored in cache
            assert!(cache.contains_key(&stream_msg.key));
        } else {
            panic!("Should receive a stream message");
        }
    }

    #[tokio::test]
    async fn test_completion_states() {
        let peer = create_test_peer();
        let cache = create_test_cache();
        let observable = StreamObservable::new(peer.clone(), 10, cache);

        // Initially not complete
        assert!(!observable.is_complete());

        assert_eq!(observable.close_and_discard(), 0);
        assert!(observable.is_complete());

        let sender = create_test_peer();
        let blob = create_test_blob(sender, vec![1, 2, 3]);
        let result = observable.enque(&blob).await;
        assert!(matches!(result, Err(CommError::PeerUnavailable(_))));
    }

    #[tokio::test]
    async fn close_and_discard_removes_only_undelivered_packets() {
        let cache = create_test_cache();
        let mut observable = StreamObservable::new(create_test_peer(), 4, cache.clone());
        let mut subscription = observable.subscribe().expect("Should get subscription");
        let sender = create_test_peer();

        for i in 0..3u8 {
            observable
                .enque(&create_test_blob(sender.clone(), vec![i; 8]))
                .await
                .unwrap();
        }
        let delivered = subscription.next().await.expect("first packet");

        assert_eq!(observable.close_and_discard(), 2);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains_key(&delivered.key));
        assert!(subscription.next().await.is_none());

        let refused = observable
            .enque(&create_test_blob(sender, vec![9; 8]))
            .await;
        assert!(matches!(refused, Err(CommError::PeerUnavailable(_))));
        assert_eq!(cache.len(), 1);
    }

    #[tokio::test]
    async fn queued_counts_only_the_unsent_packets_of_this_peer() {
        let cache = create_test_cache();
        let mut observable = StreamObservable::new(create_test_peer(), 4, cache.clone());
        let other = StreamObservable::new(create_test_peer(), 4, cache.clone());
        let mut subscription = observable.subscribe().expect("Should get subscription");
        let sender = create_test_peer();

        for len in [10, 20, 30] {
            observable
                .enque(&create_test_blob(sender.clone(), vec![0; len]))
                .await
                .unwrap();
        }
        other
            .enque(&create_test_blob(sender.clone(), vec![0; 7]))
            .await
            .unwrap();
        assert_eq!(observable.queued(), PeerStreamQueue {
            packets: 3,
            bytes: 60,
            capacity: 4,
        });

        let sending = subscription.next().await.expect("first packet");
        assert_eq!(
            observable.queued(),
            PeerStreamQueue {
                packets: 3,
                bytes: 60,
                capacity: 4,
            },
            "a packet taken by the subscriber is counted until it is sent"
        );

        observable.sent(&sending);
        assert_eq!(observable.queued(), PeerStreamQueue {
            packets: 2,
            bytes: 50,
            capacity: 4,
        });

        observable.close_and_discard();
        assert_eq!(observable.queued(), PeerStreamQueue {
            packets: 0,
            bytes: 0,
            capacity: 4,
        });
        assert_eq!(other.queued().bytes, 7);
    }

    #[tokio::test]
    async fn queued_counts_buffered_packets_whose_cache_entry_was_evicted() {
        let cache = create_test_cache();
        let observable = StreamObservable::new(create_test_peer(), 2, cache.clone());
        let sender = create_test_peer();
        for _ in 0..2 {
            observable
                .enque(&create_test_blob(sender.clone(), vec![0; 5]))
                .await
                .unwrap();
        }

        cache.clear();

        assert_eq!(observable.queued().packets, 2);
        assert!(!observable.try_reserve(), "the buffer is still full");
    }

    #[tokio::test]
    async fn a_reserved_place_is_kept_from_other_messages() {
        let cache = create_test_cache();
        let mut observable = StreamObservable::new(create_test_peer(), 2, cache.clone());
        let mut subscription = observable.subscribe().expect("Should get subscription");
        let sender = create_test_peer();
        let blob = |type_id: &str| Blob {
            sender: sender.clone(),
            packet: Packet {
                type_id: type_id.to_string(),
                content: Bytes::from_static(b"x"),
            },
        };

        assert!(observable.try_reserve());
        assert!(observable.try_reserve());
        assert!(!observable.try_reserve(), "both places are reserved");
        observable.enque(&blob("other")).await.unwrap();
        assert_eq!(cache.len(), 0, "an unreserved message finds the queue full");
        assert_eq!(observable.queued().packets, 2);

        observable.enque_reserved(&blob("page-1")).await.unwrap();
        observable.release_reservation();
        observable.enque(&blob("other")).await.unwrap();

        let mut delivered = Vec::new();
        for _ in 0..2 {
            let key = subscription.next().await.unwrap().key;
            delivered.push(cache.get(&key).unwrap().type_id.clone());
        }
        assert_eq!(delivered, ["page-1", "other"]);
    }

    #[tokio::test]
    async fn a_packet_leaving_the_buffer_keeps_the_queue_busy_until_it_is_sent() {
        let mut observable = StreamObservable::new(create_test_peer(), 1, create_test_cache());
        let mut receiver = observable.subject.subscribe().unwrap();
        observable
            .enque(&create_test_blob(create_test_peer(), vec![0; 5]))
            .await
            .unwrap();

        let last = receiver.next().await.unwrap();
        assert!(observable.subject.is_empty());
        assert_eq!(observable.queued().packets, 1);
        assert_eq!(observable.queued().bytes, 5);
        assert!(!observable.close_if_idle());

        observable.sent(&last);
        assert!(observable.close_if_idle());
        assert!(!observable.try_reserve());
    }

    #[test]
    fn close_if_idle_never_closes_a_queue_that_accepted_a_packet_or_a_reservation() {
        for round in 0..2000 {
            let observable = StreamObservable::new(create_test_peer(), 4, create_test_cache());
            let start = std::sync::Barrier::new(2);
            let (closed, accepted) = std::thread::scope(|scope| {
                let cleanup = scope.spawn(|| {
                    start.wait();
                    observable.close_if_idle()
                });
                start.wait();
                let accepted = if round % 2 == 0 {
                    observable.try_reserve()
                } else {
                    let blob = create_test_blob(create_test_peer(), vec![0; 5]);
                    observable.enque_into(&blob, false).is_ok()
                };
                (cleanup.join().unwrap(), accepted)
            });
            assert_ne!(closed, accepted, "round {round}");
        }
    }

    #[tokio::test]
    async fn dropping_an_unused_stream_slot_releases_its_place() {
        let observable = Arc::new(StreamObservable::new(
            create_test_peer(),
            1,
            create_test_cache(),
        ));
        assert!(observable.try_reserve());
        let slot =
            crate::rust::transport::transport_layer::StreamSlot::reserved(Arc::clone(&observable));
        assert!(!observable.try_reserve());

        drop(slot);

        assert!(observable.try_reserve());
    }

    #[tokio::test]
    async fn test_buffer_overflow_drop_new_behavior() {
        let peer = create_test_peer();
        let cache = create_test_cache();
        let buffer_size = 2; // Small buffer to test overflow
        let observable = StreamObservable::new(peer.clone(), buffer_size, cache.clone());

        // Don't subscribe yet - this will cause buffer to fill up
        let sender = create_test_peer();

        // Fill the buffer
        for i in 0..buffer_size {
            let blob = create_test_blob(sender.clone(), vec![i as u8; 10]);
            let result = observable.enque(&blob).await;
            assert!(result.is_ok(), "Enque should always return Ok");
        }

        // This should still return Ok(()) but drop the message
        let overflow_blob = create_test_blob(sender.clone(), vec![99; 10]);
        let result = observable.enque(&overflow_blob).await;
        assert!(result.is_ok(), "Always returns success even when dropping");

        // Only the successfully stored items should be in cache
        assert_eq!(cache.len(), buffer_size);
    }

    #[tokio::test]
    async fn test_multiple_enque_operations() {
        let peer = create_test_peer();
        let cache = create_test_cache();
        let mut observable = StreamObservable::new(peer.clone(), 10, cache.clone());

        let mut subscription = observable.subscribe().expect("Should get subscription");

        // Enqueue multiple blobs
        let sender = create_test_peer();
        for i in 0..3 {
            let blob = create_test_blob(sender.clone(), vec![i; 10]);
            let result = observable.enque(&blob).await;
            assert!(result.is_ok());
        }

        // Read all messages
        let mut received_count = 0;
        while let Some(_stream_msg) = subscription.next().await {
            received_count += 1;
            if received_count == 3 {
                break;
            }
        }

        assert_eq!(received_count, 3);
        assert_eq!(cache.len(), 3); // All packets should be in cache
    }

    #[tokio::test]
    async fn test_cache_hard_max_is_enforced() {
        let peer = create_test_peer();
        let cache = create_test_cache();
        let buffer_size = STREAM_CACHE_HARD_MAX_ENTRIES + 16;
        let observable = StreamObservable::new(peer.clone(), buffer_size, cache.clone());

        let sender = create_test_peer();

        for i in 0..STREAM_CACHE_HARD_MAX_ENTRIES + 32 {
            let blob = create_test_blob(sender.clone(), vec![i as u8; 16]);
            let result = observable.enque(&blob).await;
            assert!(result.is_ok(), "enque should succeed");
            assert!(
                cache.len() <= STREAM_CACHE_HARD_MAX_ENTRIES,
                "cache length {} exceeds hard max {} at iteration {}",
                cache.len(),
                STREAM_CACHE_HARD_MAX_ENTRIES,
                i
            );
        }
    }

    #[tokio::test]
    async fn test_stream_message_properties() {
        let sender = create_test_peer();

        let stream_msg = Stream {
            key: "test_key".to_string(),
            sender: sender.clone(),
            size: 0,
        };

        assert_eq!(stream_msg.key, "test_key");
        assert_eq!(stream_msg.sender.id.key, sender.id.key);
    }
}
