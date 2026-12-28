use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

use shared::rust::lock_probe::{timed_lock, Site};

use super::rev_stack::seal::SealRecord;
use super::shards;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommTally {
    pub comms: u64,
    pub batches: Vec<u64>,
}

#[derive(Debug, Default)]
struct LedgerState {
    boxcar: Option<NonZeroU64>,
    pending: u64,
    tally: CommTally,
    surfaces: BTreeMap<Option<Surface>, u64>,
    work: BTreeMap<Option<Surface>, i64>,
}

// Work counted against a record, keyed by the address of the record's
// shared surface. Each entry holds that surface, so an address is never
// reused while it is a key. Folded into `work` when the tally is taken.
#[derive(Debug, Default)]
struct WorkOf {
    by_record: HashMap<usize, (Arc<Surface>, i64)>,
    unsealed: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Surface {
    pub owner: Vec<u8>,
    pub envelope: Vec<u8>,
    pub phlo_price: u64,
}

impl Surface {
    pub fn of(record: &SealRecord) -> Self { record.surface().as_ref().clone() }
}

pub fn comm_cells<'a>(
    receive: Option<&'a SealRecord>,
    sends: impl IntoIterator<Item = Option<&'a SealRecord>>,
) -> BTreeSet<Option<Surface>> {
    std::iter::once(receive)
        .chain(sends)
        .map(|record| record.map(Surface::of))
        .collect()
}

#[derive(Clone, Debug)]
pub struct CommLedger {
    state: Arc<Mutex<LedgerState>>,
    work_of: Arc<[shards::Padded<Mutex<WorkOf>>]>,
}

impl Default for CommLedger {
    fn default() -> Self {
        Self {
            state: Arc::default(),
            work_of: Arc::from(shards::each()),
        }
    }
}

fn sum(left: i64, right: i64) -> i64 {
    let checked = left.checked_add(right);
    debug_assert!(
        checked.is_some(),
        "a sum of the ledger passed the range of i64: {left} and {right}"
    );
    checked.unwrap_or_else(|| left.saturating_add(right))
}

fn counted(s: &mut LedgerState) {
    s.tally.comms = s.tally.comms.saturating_add(1);
    s.pending += 1;
    if s.boxcar.is_some_and(|b| s.pending >= b.get()) {
        let full = s.pending;
        s.tally.batches.push(full);
        s.pending = 0;
    }
}

impl CommLedger {
    pub fn set_boxcar(&self, boxcar: Option<NonZeroU64>) {
        let mut s = self.lock();
        s.boxcar = boxcar;
    }

    pub fn on_comm(&self) { counted(&mut self.lock()); }

    pub fn on_comm_between(&self, surfaces: BTreeSet<Option<Surface>>) {
        let mut s = self.lock();
        counted(&mut s);
        for surface in surfaces {
            *s.surfaces.entry(surface).or_insert(0) += 1;
        }
    }

    pub fn take_surfaces(&self) -> BTreeMap<Option<Surface>, u64> {
        std::mem::take(&mut self.lock().surfaces)
    }

    pub fn on_work(&self, surface: Option<Surface>, phlo: i64) {
        let mut s = self.lock();
        let w = s.work.entry(surface).or_insert(0);
        *w = w.saturating_add(phlo);
    }

    /// Counts work against a record's surface, or against no surface. The
    /// surface is not copied or compared: the tally is keyed by its address
    /// until it is taken.
    pub fn on_work_of(&self, record: Option<&SealRecord>, phlo: i64) {
        let mut s = timed_lock(Site::CommLedger, &self.work_of[shards::slot()].0)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match record {
            Some(record) => {
                let surface = record.surface();
                let w = s
                    .by_record
                    .entry(Arc::as_ptr(surface) as usize)
                    .or_insert_with(|| (surface.clone(), 0));
                w.1 = sum(w.1, phlo);
            }
            None => s.unsealed = sum(s.unsealed, phlo),
        }
    }

    fn lock_work_of(&self) -> Vec<std::sync::MutexGuard<'_, WorkOf>> {
        self.work_of
            .iter()
            .map(|shard| {
                shard
                    .0
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
            })
            .collect()
    }

    pub fn take_work(&self) -> BTreeMap<Option<Surface>, u64> {
        let mut s = self.lock();
        let mut held = self.lock_work_of();
        let mut work = std::mem::take(&mut s.work);
        let mut unsealed = 0i64;
        for shard in held.iter_mut() {
            for (_, (surface, phlo)) in std::mem::take(&mut shard.by_record) {
                let w = work.entry(Some(surface.as_ref().clone())).or_insert(0);
                *w = sum(*w, phlo);
            }
            unsealed = sum(unsealed, std::mem::take(&mut shard.unsealed));
        }
        if unsealed != 0 {
            let w = work.entry(None).or_insert(0);
            *w = sum(*w, unsealed);
        }
        drop(held);
        drop(s);
        work.into_iter()
            .filter_map(|(surface, phlo)| {
                u64::try_from(phlo)
                    .ok()
                    .filter(|p| *p > 0)
                    .map(|p| (surface, p))
            })
            .collect()
    }

    pub fn take(&self) -> CommTally {
        let mut s = self.lock();
        if s.pending > 0 {
            let rest = s.pending;
            s.tally.batches.push(rest);
            s.pending = 0;
        }
        std::mem::take(&mut s.tally)
    }

    pub fn reset(&self) {
        let mut s = self.lock();
        s.pending = 0;
        s.tally = CommTally::default();
        s.surfaces.clear();
        s.work.clear();
        for shard in self.lock_work_of().iter_mut() {
            shard.by_record.clear();
            shard.unsealed = 0;
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, LedgerState> {
        timed_lock(Site::CommLedger, &self.state).unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledger_counts_comms_and_batches_them_by_box_car() {
        let ledger = CommLedger::default();
        for _ in 0..7 {
            ledger.on_comm();
        }
        assert_eq!(ledger.take(), CommTally {
            comms: 7,
            batches: vec![7]
        });
        assert_eq!(ledger.take(), CommTally::default());

        ledger.set_boxcar(NonZeroU64::new(3));
        for _ in 0..7 {
            ledger.on_comm();
        }
        assert_eq!(ledger.take(), CommTally {
            comms: 7,
            batches: vec![3, 3, 1]
        });

        ledger.on_comm();
        ledger.reset();
        assert_eq!(ledger.take(), CommTally::default());
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    fn surface(owner: u8) -> Option<Surface> {
        Some(Surface {
            owner: vec![owner],
            envelope: vec![9],
            phlo_price: 2,
        })
    }

    fn record(owner: u8, envelope: u8, price: u64) -> SealRecord {
        use super::super::rev_stack::seal::{Origin, SealKind};
        use super::super::rev_stack::WalletOwner;
        SealRecord::new(
            WalletOwner::Unforgeable(vec![owner; 32]),
            SealKind::Deployment,
            Origin {
                envelope: vec![envelope; 64],
                signers: vec![WalletOwner::Unforgeable(vec![envelope; 32])],
                phlo_price: price,
                phlo_limit: 0,
            },
        )
    }

    #[test]
    fn work_counted_against_records_tallies_as_work_counted_against_their_surfaces() {
        let (alice, bob) = (record(1, 1, 2), record(2, 2, 2));
        // an equal record that is not the same shared record lands on the same surface
        let alice_again = record(1, 1, 2);
        let steps: Vec<(Option<&SealRecord>, i64)> = vec![
            (Some(&alice), 40),
            (None, 7),
            (Some(&bob), 5),
            (Some(&alice_again), 3),
            (Some(&alice), -13),
            (None, -7),
            (Some(&bob), -5),
            (Some(&bob), 0),
        ];
        let by_surface = CommLedger::default();
        let by_record = CommLedger::default();
        let mixed = CommLedger::default();
        for (n, (record, phlo)) in steps.iter().enumerate() {
            by_surface.on_work(record.map(Surface::of), *phlo);
            by_record.on_work_of(*record, *phlo);
            if n % 2 == 0 {
                mixed.on_work(record.map(Surface::of), *phlo);
            } else {
                mixed.on_work_of(*record, *phlo);
            }
        }
        let expected = by_surface.take_work();
        assert_eq!(expected, BTreeMap::from([(Some(Surface::of(&alice)), 30)]));
        assert_eq!(by_record.take_work(), expected);
        assert_eq!(mixed.take_work(), expected);
        assert_eq!(by_record.take_work(), BTreeMap::new());
        by_record.on_work_of(Some(&alice), 9);
        by_record.on_work_of(None, 9);
        by_record.reset();
        assert_eq!(by_record.take_work(), BTreeMap::new());
    }

    #[test]
    fn a_comm_is_one_cell_only_when_its_surfaces_share_a_membrane() {
        let alice = record(1, 1, 2);
        let signed = SealRecord::new(
            alice.owner.clone(),
            super::super::rev_stack::seal::SealKind::Signed,
            alice.origin.clone(),
        );
        let bob = record(2, 2, 2);
        let alice_elsewhere = record(1, 3, 2);
        let alice_dearer = record(1, 1, 5);
        let cells = |r: Option<&SealRecord>, s: Option<&SealRecord>| comm_cells(r, [s]).len();
        assert_eq!(cells(Some(&alice), Some(&alice)), 1);
        assert_eq!(cells(Some(&alice), Some(&signed)), 1);
        assert_eq!(cells(Some(&alice), Some(&bob)), 2);
        assert_eq!(cells(Some(&alice), Some(&alice_elsewhere)), 2);
        assert_eq!(cells(Some(&alice), Some(&alice_dearer)), 2);
        assert_eq!(cells(None, None), 1);
        assert_eq!(cells(None, Some(&alice)), 2);
        assert_eq!(cells(Some(&bob), None), 2);
        assert_eq!(
            comm_cells(Some(&alice), [Some(&alice), None, Some(&bob), None]),
            BTreeSet::from([None, Some(Surface::of(&alice)), Some(Surface::of(&bob))])
        );
        assert_eq!(
            comm_cells(Some(&bob), [Some(&alice)]),
            comm_cells(Some(&alice), [Some(&bob)])
        );
    }

    #[test]
    fn each_distinct_surface_of_a_comm_is_counted_once() {
        let ledger = CommLedger::default();
        ledger.on_comm_between(BTreeSet::from([surface(1), surface(2)]));
        ledger.on_comm_between(BTreeSet::from([surface(1)]));
        ledger.on_comm_between(BTreeSet::from([None, surface(2)]));
        assert_eq!(ledger.take().comms, 3);
        assert_eq!(
            ledger.take_surfaces(),
            BTreeMap::from([(None, 1), (surface(1), 2), (surface(2), 2)])
        );
        ledger.on_comm_between(BTreeSet::from([surface(1)]));
        ledger.reset();
        assert!(ledger.take_surfaces().is_empty());
    }
}
