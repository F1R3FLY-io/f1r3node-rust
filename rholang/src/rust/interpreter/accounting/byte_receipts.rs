use std::sync::Arc;

use models::rhoapi::CostAuthority;
use thiserror::Error;

use super::authority::{AuthorityByteEvent, AuthorityByteEventKind};
use super::byte_accounting::ByteCharge;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteObservation {
    pub event_id: [u8; 32],
    pub kind: AuthorityByteEventKind,
    pub authority: CostAuthority,
    pub measurement: Option<ByteCharge>,
    pub legacy_amount: Option<u64>,
    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the data-only
    /// mask of a COMM row, a bitmask over the positions of `authority.regions`, least significant
    /// bit first. A set bit marks a data-seal region outside the continuation's seal that pays
    /// only its cell (F:264, F:265). It is empty when the guard fails, when no such region exists
    /// and in every row that is not a COMM.
    pub data_only: Vec<u8>,
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): whether `mask` sets
/// the bit of the region at `position`, least significant bit first.
pub(crate) fn data_only_bit(mask: &[u8], position: usize) -> bool {
    mask.get(position / 8)
        .is_some_and(|byte| byte & (1 << (position % 8)) != 0)
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the data-only mask
/// over `regions` regions with the bits of `positions` set.
pub(crate) fn data_only_mask(
    regions: usize,
    positions: impl IntoIterator<Item = usize>,
) -> Vec<u8> {
    let mut mask = vec![0_u8; regions.div_ceil(8)];
    for position in positions {
        if let Some(byte) = mask.get_mut(position / 8) {
            *byte |= 1 << (position % 8);
        }
    }
    mask
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): whether `mask` is a
/// canonical data-only mask over `regions` regions: empty, or `ceil(regions / 8)` bytes whose
/// padding bits are zero, with at least one bit set and at least one bit clear.
pub(crate) fn canonical_data_only(mask: &[u8], regions: usize) -> bool {
    match mask.len() {
        0 => true,
        length if length == regions.div_ceil(8) => {
            let set = mask
                .iter()
                .map(|byte| byte.count_ones() as usize)
                .sum::<usize>();
            let padding = (regions..length * 8).any(|position| data_only_bit(mask, position));
            !padding && set > 0 && set < regions
        }
        _ => false,
    }
}

impl ByteObservation {
    pub fn legacy_event(&self) -> Option<AuthorityByteEvent> {
        self.legacy_amount.map(|amount| AuthorityByteEvent {
            event_id: self.event_id,
            kind: self.kind,
            authority: self.authority.clone(),
            amount,
        })
    }

    pub(super) fn accepts_retry(&self, requested: &Self) -> bool {
        requested.measurement.is_none() || self == requested
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByteObservationSnapshot {
    pub rows: Vec<Arc<ByteObservation>>,
    pub metered_context: bool,
    pub history_lost: bool,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ByteMeasurementError {
    #[error("byte measurement history is incomplete")]
    Incomplete,
    #[error("byte measurement entry limit exceeded")]
    EntryLimit,
    #[error("byte measurement total overflow")]
    Overflow,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CheckedByteMeasurements<'a> {
    rows: &'a [Arc<ByteObservation>],
    totals: ByteCharge,
}

impl CheckedByteMeasurements<'_> {
    pub fn rows(&self) -> &[Arc<ByteObservation>] { self.rows }

    pub fn totals(&self) -> ByteCharge { self.totals }
}

impl ByteObservationSnapshot {
    pub fn checked_measurements(
        &self,
        maximum_entries: usize,
    ) -> Result<CheckedByteMeasurements<'_>, ByteMeasurementError> {
        if self.rows.len() > maximum_entries {
            return Err(ByteMeasurementError::EntryLimit);
        }
        if !self.metered_context || self.history_lost {
            return Err(ByteMeasurementError::Incomplete);
        }
        let mut totals = ByteCharge::default();
        for row in &self.rows {
            let raw = row.measurement.ok_or(ByteMeasurementError::Incomplete)?;
            totals.introduction_bytes = totals
                .introduction_bytes
                .checked_add(raw.introduction_bytes)
                .ok_or(ByteMeasurementError::Overflow)?;
            totals.transfer_bytes = totals
                .transfer_bytes
                .checked_add(raw.transfer_bytes)
                .ok_or(ByteMeasurementError::Overflow)?;
            totals.trace_bytes = totals
                .trace_bytes
                .checked_add(raw.trace_bytes)
                .ok_or(ByteMeasurementError::Overflow)?;
        }
        Ok(CheckedByteMeasurements {
            rows: &self.rows,
            totals,
        })
    }

    pub fn has_complete_measurements(&self) -> bool {
        self.metered_context
            && !self.history_lost
            && self.rows.iter().all(|row| row.measurement.is_some())
    }

    pub fn legacy_events(&self) -> Vec<AuthorityByteEvent> {
        let mut events: Vec<_> = self
            .rows
            .iter()
            .filter_map(|row| row.legacy_event())
            .collect();
        events.sort_by_key(AuthorityByteEvent::canonical_key);
        events
    }
}

#[derive(Debug, Default)]
pub(super) struct ByteObservationLog {
    rows: Vec<Arc<ByteObservation>>,
    history_lost: bool,
}

impl Clone for ByteObservationLog {
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            history_lost: self.history_lost,
        }
    }
}

impl PartialEq for ByteObservationLog {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows && self.history_lost == other.history_lost
    }
}

impl Eq for ByteObservationLog {}

impl ByteObservationLog {
    pub(super) fn has_complete_history(&self) -> bool { !self.history_lost }

    pub(super) fn reserve(&mut self, additional: usize) { self.rows.reserve(additional); }

    pub(super) fn push(&mut self, row: Arc<ByteObservation>) { self.rows.push(row); }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the number of rows,
    /// where a close observation window starts (S7).
    pub(super) fn row_count(&self) -> usize { self.rows.len() }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the rows from
    /// `start` on, or `None` when the log holds fewer than `start` rows (S7).
    pub(super) fn rows_from(&self, start: usize) -> Option<&[Arc<ByteObservation>]> {
        self.rows.get(start..)
    }

    pub(super) fn snapshot(&self, metered_context: bool) -> ByteObservationSnapshot {
        ByteObservationSnapshot {
            rows: self.rows.clone(),
            metered_context,
            history_lost: self.history_lost,
        }
    }

    pub(super) fn clear_partial_history(&mut self, retained_identities: bool) {
        self.history_lost |= retained_identities || !self.rows.is_empty();
        self.rows.clear();
    }

    pub(super) fn mark_incomplete(&mut self) { self.history_lost = true; }

    pub(super) fn reset(&mut self) {
        self.rows.clear();
        self.history_lost = false;
    }
}

#[cfg(test)]
mod tests;
