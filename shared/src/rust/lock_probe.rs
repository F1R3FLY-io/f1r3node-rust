#[cfg(not(feature = "scaling-probes"))]
use std::sync::{LockResult, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Site {
    CostState = 0,
    CostLog = 1,
    CommLedger = 2,
    EventLog = 3,
    ReplayData = 4,
    StorageRule = 5,
}

pub const SITES: [(Site, &str); 6] = [
    (Site::CostState, "cost_state"),
    (Site::CostLog, "cost_log"),
    (Site::CommLedger, "comm_ledger"),
    (Site::EventLog, "event_log"),
    (Site::ReplayData, "replay_data"),
    (Site::StorageRule, "storage_rule"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SiteCounts {
    pub acquisitions: u64,
    pub contended: u64,
    pub wait_ns: u64,
}

#[cfg(not(feature = "scaling-probes"))]
#[inline(always)]
pub fn timed_lock<T>(_site: Site, mutex: &Mutex<T>) -> LockResult<MutexGuard<'_, T>> {
    mutex.lock()
}

#[cfg(not(feature = "scaling-probes"))]
pub fn enabled() -> bool { false }

#[cfg(not(feature = "scaling-probes"))]
pub fn snapshot() -> Vec<(&'static str, SiteCounts)> { Vec::new() }

#[cfg(feature = "scaling-probes")]
pub use probes::{enabled, snapshot, timed_lock};

#[cfg(feature = "scaling-probes")]
mod probes {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, LockResult, Mutex, MutexGuard, TryLockError};
    use std::time::Instant;

    use super::{Site, SiteCounts, SITES};

    #[repr(align(128))]
    #[derive(Default)]
    struct Cell {
        acquisitions: AtomicU64,
        contended: AtomicU64,
        wait_ns: AtomicU64,
    }

    #[derive(Default)]
    struct ThreadCells {
        cells: [Cell; SITES.len()],
    }

    static REGISTRY: Mutex<Vec<Arc<ThreadCells>>> = Mutex::new(Vec::new());

    thread_local! {
        static LOCAL: Arc<ThreadCells> = {
            let cells = Arc::new(ThreadCells::default());
            REGISTRY
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(cells.clone());
            cells
        };
    }

    fn bump(site: Site, waited: Option<u64>) {
        let _ = LOCAL.try_with(|local| {
            let cell = &local.cells[site as usize];
            cell.acquisitions.fetch_add(1, Ordering::Relaxed);
            if let Some(ns) = waited {
                cell.contended.fetch_add(1, Ordering::Relaxed);
                cell.wait_ns.fetch_add(ns, Ordering::Relaxed);
            }
        });
    }

    #[inline]
    pub fn timed_lock<T>(site: Site, mutex: &Mutex<T>) -> LockResult<MutexGuard<'_, T>> {
        match mutex.try_lock() {
            Ok(guard) => {
                bump(site, None);
                Ok(guard)
            }
            Err(TryLockError::Poisoned(poisoned)) => {
                bump(site, None);
                Err(poisoned)
            }
            Err(TryLockError::WouldBlock) => {
                let started = Instant::now();
                let result = mutex.lock();
                bump(site, Some(started.elapsed().as_nanos() as u64));
                result
            }
        }
    }

    pub fn enabled() -> bool { true }

    pub fn snapshot() -> Vec<(&'static str, SiteCounts)> {
        let registry = REGISTRY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        SITES
            .iter()
            .map(|(site, name)| {
                let mut total = SiteCounts::default();
                for thread in registry.iter() {
                    let cell = &thread.cells[*site as usize];
                    total.acquisitions += cell.acquisitions.load(Ordering::Relaxed);
                    total.contended += cell.contended.load(Ordering::Relaxed);
                    total.wait_ns += cell.wait_ns.load(Ordering::Relaxed);
                }
                (*name, total)
            })
            .collect()
    }
}
