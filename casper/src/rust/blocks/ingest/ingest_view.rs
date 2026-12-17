use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use comm::rust::peer_node::PeerNode;
use dashmap::{DashMap, DashSet};
use models::rust::block_hash::BlockHash;
use models::rust::validator::Validator;
use tokio::time::Instant;

#[derive(Debug)]
struct Sets {
    started: Instant,
    held: DashSet<BlockHash>,
    solicited_held: DashSet<BlockHash>,
    cited: DashSet<BlockHash>,
    needed: DashSet<BlockHash>,
    solicited_needs: DashSet<BlockHash>,
    ignored_until: DashMap<PeerNode, u64>,
    /// Peer-observed prune floor from a `BlockPrunedResponse`. `i64::MIN`
    /// means "no peer has reported our needed block is below the horizon
    /// yet". The highest reported floor is retained because a later report
    /// at a higher floor dominates an earlier one. See #1059.
    below_horizon_floor: AtomicI64,
    /// When the bootstrap was last asked to judge the recorded floor, on this
    /// view's clock; `u64::MAX` while no question is open.
    horizon_probe_sent_ms: AtomicU64,
    below_horizon_confirmed: AtomicBool,
    signed_heights: DashMap<Validator, i64>,
}

/// Read-only answers about block ingest for the tasks around its owner: the
/// network handler and intake. Each set has one writer, the record it mirrors:
/// the dependency tracker writes the held and cited sets, the fetch
/// scheduler the needed sets, peer reputation the ignore list. An answer can
/// lag the owner by the input it is processing, never more.
#[derive(Debug, Clone)]
pub struct IngestView(Arc<Sets>);

impl Default for IngestView {
    fn default() -> Self { Self::new() }
}

impl IngestView {
    pub fn new() -> Self {
        Self(Arc::new(Sets {
            started: Instant::now(),
            held: DashSet::new(),
            solicited_held: DashSet::new(),
            cited: DashSet::new(),
            needed: DashSet::new(),
            solicited_needs: DashSet::new(),
            ignored_until: DashMap::new(),
            below_horizon_floor: AtomicI64::new(i64::MIN),
            horizon_probe_sent_ms: AtomicU64::new(u64::MAX),
            below_horizon_confirmed: AtomicBool::new(false),
            signed_heights: DashMap::new(),
        }))
    }

    /// Block ingest's clock: milliseconds since this view was created.
    pub fn now_ms(&self) -> u64 { self.0.started.elapsed().as_millis() as u64 }

    /// Pending, ready or being validated.
    pub fn is_held(&self, hash: &BlockHash) -> bool { self.0.held.contains(hash) }

    /// The node needs the hash, whatever created the need, including a peer's
    /// announcement.
    pub fn is_awaited(&self, hash: &BlockHash) -> bool { self.0.needed.contains(hash) }

    /// Needed because a held block cites it, the proposer asked for it, or a
    /// validation named it, not merely announced; or held after arriving so.
    pub fn is_solicited(&self, hash: &BlockHash) -> bool {
        self.0.solicited_needs.contains(hash) || self.0.solicited_held.contains(hash)
    }

    /// Some held block lists the hash as a parent or a justification, whether
    /// or not it waits on it yet.
    pub fn is_cited(&self, hash: &BlockHash) -> bool { self.0.cited.contains(hash) }

    /// Block traffic from `peer` is ignored now.
    pub fn is_ignored(&self, peer: &PeerNode) -> bool { self.is_ignored_at(peer, self.now_ms()) }

    pub fn is_ignored_at(&self, peer: &PeerNode, now_ms: u64) -> bool {
        self.0
            .ignored_until
            .get(peer)
            .is_some_and(|until| now_ms < *until)
    }

    pub(super) fn set_held(&self, hash: &BlockHash, held: bool, solicited: bool) {
        set(&self.0.held, hash, held);
        set(&self.0.solicited_held, hash, held && solicited);
    }

    pub(super) fn set_cited(&self, hash: &BlockHash, cited: bool) {
        set(&self.0.cited, hash, cited);
    }

    pub(super) fn set_needed(&self, hash: &BlockHash, needed: bool, solicited: bool) {
        set(&self.0.needed, hash, needed);
        set(&self.0.solicited_needs, hash, needed && solicited);
    }

    /// The highest prune floor reported for a block this node needed. `None`
    /// until one is reported. A report is a claim: the node syncs the
    /// finalized state again only once the bootstrap confirms it.
    pub fn below_horizon_floor(&self) -> Option<i64> {
        let v = self.0.below_horizon_floor.load(Ordering::Acquire);
        if v == i64::MIN {
            None
        } else {
            Some(v)
        }
    }

    /// Record a peer-observed prune floor. The highest value wins because a
    /// later report at a higher floor dominates an earlier one (floors only
    /// move upward). Called when a peer answers `BlockRequest` with a
    /// `BlockPrunedResponse`, when validation names a body this node pruned,
    /// and when the bootstrap answers a state request with a
    /// `StoreItemsPrunedResponse`.
    pub fn record_below_horizon(&self, prune_floor: i64) {
        self.0
            .below_horizon_floor
            .fetch_max(prune_floor, Ordering::Release);
    }

    pub(super) fn clear_below_horizon(&self) {
        self.0
            .below_horizon_floor
            .store(i64::MIN, Ordering::Release);
        self.0
            .horizon_probe_sent_ms
            .store(u64::MAX, Ordering::Release);
        self.0
            .below_horizon_confirmed
            .store(false, Ordering::Release);
    }

    /// The bootstrap has judged this node below its horizon.
    pub fn below_horizon_confirmed(&self) -> bool {
        self.0.below_horizon_confirmed.load(Ordering::Acquire)
    }

    pub fn confirm_below_horizon(&self) {
        self.0
            .below_horizon_confirmed
            .store(true, Ordering::Release);
        self.0
            .horizon_probe_sent_ms
            .store(u64::MAX, Ordering::Release);
    }

    /// The bootstrap has been asked and has not answered yet.
    pub fn horizon_probe_outstanding(&self) -> bool {
        self.0.horizon_probe_sent_ms.load(Ordering::Acquire) != u64::MAX
    }

    /// No question is open, or the last one has gone unanswered for `resend_ms`.
    pub fn horizon_probe_due(&self, now_ms: u64, resend_ms: u64) -> bool {
        let sent = self.0.horizon_probe_sent_ms.load(Ordering::Acquire);
        sent == u64::MAX || now_ms.saturating_sub(sent) >= resend_ms
    }

    pub fn horizon_probe_sent(&self, now_ms: u64) {
        self.0
            .horizon_probe_sent_ms
            .store(now_ms, Ordering::Release);
    }

    /// The highest height each validator has declared on a block whose
    /// signature checked and whose sender was bonded when it arrived. A
    /// declared height is not validated, so one sender's entry proves
    /// nothing on its own.
    pub fn signed_heights(&self) -> Vec<(Validator, i64)> {
        self.0
            .signed_heights
            .iter()
            .map(|entry| (entry.key().clone(), *entry.value()))
            .collect()
    }

    pub(super) fn record_signed_height(&self, sender: &Validator, height: i64) {
        self.0
            .signed_heights
            .entry(sender.clone())
            .and_modify(|highest| *highest = (*highest).max(height))
            .or_insert(height);
    }

    pub(super) fn set_ignored_until(&self, peer: &PeerNode, until_ms: Option<u64>) {
        match until_ms {
            Some(until_ms) => {
                self.0.ignored_until.insert(peer.clone(), until_ms);
            }
            None => {
                self.0.ignored_until.remove(peer);
            }
        }
    }
}

fn set(members: &DashSet<BlockHash>, hash: &BlockHash, present: bool) {
    if present {
        members.insert(hash.clone());
    } else {
        members.remove(hash);
    }
}
