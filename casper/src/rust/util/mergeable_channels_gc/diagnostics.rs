use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use models::rust::validator::Validator;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Source {
    ActiveLatest,
    Justification,
    SenderHistory,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::ActiveLatest => "active_latest",
            Self::Justification => "justification",
            Self::SenderHistory => "sender_history",
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Witness {
    pub source: Source,
    pub sender: Validator,
    pub height: i64,
}

pub(super) enum Retention {
    LatestMessage,
    Unfinalized,
    Window,
    NoChildren,
    Ancestry,
}

#[derive(Default)]
pub(super) struct Counts {
    latest: u64,
    unfinalized: u64,
    window: u64,
    stale: u64,
    no_children: u64,
    ancestry: u64,
}

#[derive(Default)]
pub(super) struct Report {
    local: i64,
    witness: Option<Witness>,
    depth: i64,
    pub retained: Counts,
    pub deleted: usize,
    entries: u64,
    oldest: Option<i64>,
}

impl Report {
    pub fn new(local: i64, witness: Option<Witness>, depth: i64) -> Self {
        Self {
            local,
            witness,
            depth,
            ..Self::default()
        }
    }

    pub fn observe(&mut self, height: i64) {
        self.entries += 1;
        self.oldest = Some(self.oldest.map_or(height, |old| old.min(height)));
    }

    pub fn retain(&mut self, reason: Retention, height: i64) {
        let counts = &mut self.retained;
        match reason {
            Retention::LatestMessage => counts.latest += 1,
            Retention::Unfinalized => counts.unfinalized += 1,
            Retention::Window if self.local.saturating_sub(height) > self.depth => {
                counts.stale += 1
            }
            Retention::Window => counts.window += 1,
            Retention::NoChildren => counts.no_children += 1,
            Retention::Ancestry => counts.ancestry += 1,
        }
    }

    pub fn publish(&self, effective: i64, last_warning: &mut Option<(i64, Instant)>) {
        let lag = self.local.saturating_sub(effective);
        let oldest = self.oldest.unwrap_or(-1);
        metrics::gauge!("block_store_gc_local_floor").set(self.local as f64);
        metrics::gauge!("block_store_gc_effective_floor").set(effective as f64);
        metrics::gauge!("block_store_gc_floor_lag").set(lag as f64);
        metrics::gauge!("block_store_gc_retention_depth").set(self.depth as f64);
        metrics::gauge!("block_store_gc_oldest_retry_height").set(oldest as f64);
        metrics::gauge!("block_store_gc_retry_entries").set(self.entries as f64);
        let counts = &self.retained;
        for (reason, count) in [
            ("latest_message", counts.latest),
            ("unfinalized", counts.unfinalized),
            ("retention_window", counts.window),
            ("stale_view", counts.stale),
            ("no_children", counts.no_children),
            ("ancestry", counts.ancestry),
        ] {
            metrics::counter!("block_store_gc_retained_total", "reason" => reason).increment(count);
        }
        metrics::counter!("block_store_gc_passes_total").increment(1);
        if let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) {
            metrics::gauge!("block_store_gc_last_completed_timestamp_seconds")
                .set(now.as_secs_f64());
        }

        let Some(witness) = self
            .witness
            .as_ref()
            .filter(|_| self.deleted == 0 && lag >= self.depth)
        else {
            if last_warning.take().is_some() {
                tracing::info!(
                    effective_floor = effective,
                    deleted = self.deleted,
                    "Block-store GC left the stale-view warning state"
                );
            }
            return;
        };
        if last_warning.is_some_and(|(floor, at)| {
            floor == effective && at.elapsed() < Duration::from_secs(3600)
        }) {
            return;
        }
        *last_warning = Some((effective, Instant::now()));
        tracing::warn!(
            local_floor = self.local,
            effective_floor = effective,
            retention_depth = self.depth,
            highest_depth_eligible_height = effective.saturating_sub(self.depth).saturating_sub(1),
            oldest_retry_height = oldest,
            retry_entries = self.entries,
            held_by_stale_view = counts.stale,
            limiting_source = witness.source.name(),
            limiting_sender = %hex::encode(&witness.sender[..witness.sender.len().min(8)]),
            limiting_block_height = witness.height,
            "Block-store GC constrained by an old view"
        );
    }
}
