use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use arc_swap::ArcSwapOption;
use costs::Cost;
use shared::rust::lock_probe::{timed_lock, Site};

use super::errors::InterpreterError;

pub mod comm_ledger;
pub mod cost_accounting;
pub mod costs;
pub mod delta_sigma;
pub mod has_cost;
pub mod membrane;
pub mod noop;
pub mod rev_stack;
pub mod shards;
pub mod storage_rule;

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/accounting/package.scala
#[allow(non_camel_case_types)]
pub type _cost = CostManager;

/// Phlo left counts only charges. Refunds are held as credits and settled
/// after the evaluation, so whether a deploy runs out of phlo depends on the
/// sum of its charges and not on the order in which concurrent charges and
/// refunds arrive.
#[derive(Clone)]
pub struct CostManager {
    meter: Arc<Meter>,
    log: Arc<Log>,
    running: Arc<std::sync::atomic::AtomicUsize>,
    max_log_entries: usize,
    comms: comm_ledger::CommLedger,
    storage: Arc<ArcSwapOption<storage_rule::Shared>>,
    free_searches: Arc<std::sync::atomic::AtomicUsize>,
}

pub struct Running(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for Running {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::SeqCst); }
}

struct Meter {
    left: AtomicI64,
    credits: AtomicI64,
    named: Mutex<Cow<'static, str>>,
}

struct Log {
    next: AtomicU64,
    shards: Box<[shards::Padded<Mutex<VecDeque<(u64, Cost)>>>]>,
}

pub struct FreeSearches {
    count: Arc<std::sync::atomic::AtomicUsize>,
}

impl Drop for FreeSearches {
    fn drop(&mut self) { self.count.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); }
}

fn gated_record() -> Option<rev_stack::seal::SealRecord> {
    let record = rev_stack::seal::current()?;
    let meter = rev_stack::seal::meter()?;
    meter.gates(&record).then_some(record)
}

impl CostManager {
    fn resolve_max_log_entries() -> usize { 1024 }

    pub fn new(initial_value: Cost) -> Self {
        Self {
            meter: Arc::new(Meter {
                left: AtomicI64::new(initial_value.value),
                credits: AtomicI64::new(0),
                named: Mutex::new(initial_value.operation),
            }),
            log: Arc::new(Log {
                next: AtomicU64::new(0),
                shards: shards::each(),
            }),
            running: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            max_log_entries: Self::resolve_max_log_entries(),
            comms: comm_ledger::CommLedger::default(),
            storage: Arc::new(ArcSwapOption::empty()),
            free_searches: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    pub fn free_searches(&self) -> FreeSearches {
        self.free_searches
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        FreeSearches {
            count: self.free_searches.clone(),
        }
    }

    pub fn searches_are_free(&self) -> bool {
        self.free_searches.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    pub fn charge(&self, amount: Cost) -> Result<(), InterpreterError> {
        let record = rev_stack::seal::current();
        let gated = match &record {
            Some(record) => rev_stack::seal::meter().is_some_and(|meter| meter.gates(record)),
            None => false,
        };
        let left = &self.meter.left;
        let exhausted = if gated || amount.value <= 0 {
            if left.load(Ordering::SeqCst) < 0 {
                return Err(InterpreterError::OutOfPhlogistonsError);
            }
            if gated {
                None
            } else {
                if amount.value < 0 {
                    let _ = self.meter.credits.fetch_update(
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                        |credits| Some(credits.saturating_sub(amount.value)),
                    );
                }
                Some(false)
            }
        } else {
            let before = left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    (left >= 0).then(|| left.saturating_sub(amount.value))
                })
                .map_err(|_| InterpreterError::OutOfPhlogistonsError)?;
            Some(before.saturating_sub(amount.value) < 0)
        };

        let Some(exhausted) = exhausted else {
            let record = record.expect("a gated charge has a seal record");
            return self.charge_gated(&record, amount, 0);
        };

        self.comms.on_work_of(record.as_ref(), amount.value);
        self.push_log(amount);

        if exhausted {
            return Err(InterpreterError::OutOfPhlogistonsError);
        }

        Ok(())
    }

    pub fn charge_reserving(&self, amount: Cost, reserve: i64) -> Result<(), InterpreterError> {
        match gated_record() {
            Some(record) => self.charge_gated(&record, amount, reserve),
            None => self.charge(amount),
        }
    }

    fn charge_gated(
        &self,
        record: &rev_stack::seal::SealRecord,
        amount: Cost,
        reserve: i64,
    ) -> Result<(), InterpreterError> {
        match membrane::firing() {
            Some(firing) => firing.charge(record, amount.value, reserve)?,
            None => {
                if amount.value > 0 && !membrane::is_settling() {
                    membrane::count_unbounded();
                }
                self.comms.on_work_of(Some(record), amount.value);
            }
        }
        self.push_log(amount);
        Ok(())
    }

    fn push_log(&self, amount: Cost) {
        if self.max_log_entries > 0 {
            let mut shard = timed_lock(Site::CostLog, &self.log.shards[shards::slot()].0).unwrap();
            let at = self.log.next.fetch_add(1, Ordering::SeqCst);
            if shard.len() >= self.max_log_entries {
                let _ = shard.pop_front();
            }
            shard.push_back((at, amount));
        }
    }

    pub fn get(&self) -> Cost {
        let named = self.meter.named.lock().expect("cost state lock");
        Cost {
            value: self.meter.left.load(Ordering::SeqCst),
            operation: named.clone(),
        }
    }

    pub fn left(&self) -> i64 { self.meter.left.load(Ordering::SeqCst) }

    pub fn running(&self) -> Running {
        self.running.fetch_add(1, Ordering::SeqCst);
        Running(self.running.clone())
    }

    pub fn set(&self, new_value: Cost) {
        debug_assert_eq!(
            self.running.load(Ordering::SeqCst),
            0,
            "the meter was set while an evaluation was running"
        );
        let mut named = self.meter.named.lock().expect("cost state lock");
        *named = new_value.operation;
        self.meter.left.store(new_value.value, Ordering::SeqCst);
        self.meter.credits.store(0, Ordering::SeqCst);
    }

    /// The refunds held since the last `set`, settled after the evaluation.
    pub fn credits(&self) -> i64 { self.meter.credits.load(Ordering::SeqCst) }

    pub fn get_log(&self) -> Vec<Cost> {
        let held: Vec<_> = self
            .log
            .shards
            .iter()
            .map(|shard| shard.0.lock().unwrap())
            .collect();
        let mut entries: Vec<(u64, Cost)> = held
            .iter()
            .flat_map(|shard| shard.iter().cloned())
            .collect();
        entries.sort_by_key(|(at, _)| *at);
        let skipped = entries.len().saturating_sub(self.max_log_entries);
        entries
            .into_iter()
            .skip(skipped)
            .map(|(_, cost)| cost)
            .collect()
    }

    pub fn clear_log(&self) {
        let mut held: Vec<_> = self
            .log
            .shards
            .iter()
            .map(|shard| shard.0.lock().unwrap())
            .collect();
        for shard in held.iter_mut() {
            shard.clear();
        }
    }

    pub fn comm_ledger(&self) -> &comm_ledger::CommLedger { &self.comms }

    pub fn charge_storage_left_in_space(&self) {
        self.storage
            .store(Some(Arc::new(storage_rule::Shared::default())));
    }

    pub fn charges_storage_left_in_space(&self) -> bool { self.storage.load().is_some() }

    pub fn with_storage_left_in_space<T: Default>(
        &self,
        id: &[u8],
        f: impl FnOnce(&mut storage_rule::LeftInSpace) -> T,
    ) -> T {
        match self.storage.load().as_ref() {
            Some(rule) => rule.with(id, f),
            None => T::default(),
        }
    }
}

#[cfg(test)]
mod own_limit_tests {
    use super::costs::Cost;
    use super::rev_stack::seal::{within_now, Origin, SealRecord};
    use super::rev_stack::WalletOwner;
    use super::CostManager;
    use crate::rust::interpreter::errors::InterpreterError;

    fn record(envelope: u8) -> SealRecord {
        SealRecord::deployment(WalletOwner::Unforgeable(vec![envelope; 32]), Origin {
            envelope: vec![envelope],
            signers: Vec::new(),
            phlo_price: 1,
            phlo_limit: 0,
        })
    }

    fn charge(
        cost: &CostManager,
        under: Option<SealRecord>,
        phlo: i64,
    ) -> Result<(), InterpreterError> {
        within_now(under, || {
            cost.charge(Cost::create(phlo, "test".to_string()))
        })
    }

    #[test]
    fn ungated_work_uses_up_the_clients_limit_whatever_its_origin() {
        let cost = CostManager::new(Cost::create(0, "init".to_string()));
        cost.set(Cost::create(100, "limit".to_string()));
        charge(&cost, Some(record(1)), 60).unwrap();
        charge(&cost, Some(record(2)), 30).unwrap();
        assert_eq!(cost.get().value, 10);
        assert!(matches!(
            charge(&cost, Some(record(2)), 20),
            Err(InterpreterError::OutOfPhlogistonsError)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(limit: i64, amounts: &[i64]) -> (bool, i64) {
        let manager = CostManager::new(Cost::create(limit, "limit"));
        let out_of_phlo = amounts
            .iter()
            .any(|amount| manager.charge(Cost::create(*amount, "op")).is_err());
        (out_of_phlo, manager.credits())
    }

    #[test]
    fn whether_a_run_is_out_of_phlo_does_not_depend_on_when_refunds_arrive() {
        let refund_first = run(100, &[70, -40, 60]);
        let refund_last = run(100, &[70, 60, -40]);
        assert_eq!(refund_first.0, refund_last.0);
        assert!(refund_first.0, "charges of 130 exceed a limit of 100");
    }

    #[test]
    fn refunds_are_held_as_credits_and_do_not_extend_the_limit() {
        assert_eq!(run(130, &[70, -40, 60]), (false, 40));
        assert!(run(129, &[70, -40, 60]).0);
    }
}

#[cfg(test)]
mod order_tests {
    use std::collections::VecDeque;
    use std::sync::mpsc;

    use super::rev_stack::seal::{within_now, Origin, SealRecord};
    use super::rev_stack::WalletOwner;
    use super::*;

    struct OneLock {
        left: i64,
        credits: i64,
        log: VecDeque<i64>,
        unsealed: i64,
    }

    impl OneLock {
        fn charge(&mut self, amount: i64) -> bool {
            if self.left < 0 {
                return false;
            }
            if amount < 0 {
                self.credits = self.credits.saturating_sub(amount);
            } else {
                self.left = self.left.saturating_sub(amount);
            }
            let exhausted = self.left < 0;
            self.unsealed = self.unsealed.saturating_add(amount);
            if self.log.len() >= 1024 {
                self.log.pop_front();
            }
            self.log.push_back(amount);
            !exhausted
        }
    }

    fn amounts(length: usize, mut state: u64) -> Vec<i64> {
        (0..length)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                ((state >> 33) % 23) as i64 - 6
            })
            .collect()
    }

    fn logged(manager: &CostManager) -> Vec<i64> {
        manager.get_log().iter().map(|cost| cost.value).collect()
    }

    #[test]
    fn the_meter_is_set_before_and_after_an_evaluation() {
        let manager = CostManager::new(Cost::create(10, "limit"));
        manager.set(Cost::create(20, "before"));
        drop(manager.running());
        manager.set(Cost::create(30, "after"));
        assert_eq!(manager.get().value, 30);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "the meter was set while an evaluation was running")]
    fn a_debug_build_refuses_to_set_the_meter_while_an_evaluation_is_running() {
        let manager = CostManager::new(Cost::create(10, "limit"));
        let _running = manager.clone().running();
        manager.set(Cost::create(20, "during"));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "a sum of the ledger passed the range of i64")]
    fn a_debug_build_refuses_a_ledger_sum_that_passes_the_range() {
        let manager = CostManager::new(Cost::create(i64::MAX, "limit"));
        manager.comm_ledger().on_work_of(None, i64::MAX);
        manager.comm_ledger().on_work_of(None, 1);
    }

    #[test]
    fn one_task_gets_what_the_meter_under_one_lock_gave() {
        for (seed, limit) in [(1, 1_000_000), (2, 9_000), (3, 0), (4, 40), (5, i64::MAX)] {
            let manager = CostManager::new(Cost::create(limit, "limit"));
            let mut model = OneLock {
                left: limit,
                credits: 0,
                log: VecDeque::new(),
                unsealed: 0,
            };
            for amount in amounts(5_000, seed) {
                let charged = manager.charge(Cost::create(amount, "op")).is_ok();
                assert_eq!(charged, model.charge(amount), "seed {seed}");
                assert_eq!(manager.get().value, model.left, "seed {seed}");
                assert_eq!(manager.credits(), model.credits, "seed {seed}");
            }
            assert_eq!(logged(&manager), Vec::from(model.log), "seed {seed}");
            let work = manager.comm_ledger().take_work();
            let expected = u64::try_from(model.unsealed).ok().filter(|phlo| *phlo > 0);
            assert_eq!(work.get(&None).copied(), expected, "seed {seed}");
            assert_eq!(manager.get().operation, "limit");
        }
    }

    #[test]
    fn the_log_holds_the_last_entries_in_the_order_of_the_charges_of_many_threads() {
        let manager = CostManager::new(Cost::create(i64::MAX, "limit"));
        let threads = 6usize;
        let total = 4_000i64;
        let (done, finished) = mpsc::channel::<()>();
        let turns: Vec<_> = (0..threads)
            .map(|_| {
                let (turn, wait) = mpsc::channel::<i64>();
                let manager = manager.clone();
                let done = done.clone();
                std::thread::spawn(move || {
                    for amount in wait {
                        manager.charge(Cost::create(amount, "op")).unwrap();
                        done.send(()).unwrap();
                    }
                });
                turn
            })
            .collect();
        for amount in 1..=total {
            turns[(amount as usize * 7 + amount as usize / 5) % threads]
                .send(amount)
                .unwrap();
            finished.recv().unwrap();
        }
        assert_eq!(logged(&manager), (total - 1023..=total).collect::<Vec<_>>());
        manager.clear_log();
        assert!(manager.get_log().is_empty());
    }

    fn record(owner: u8) -> SealRecord {
        SealRecord::deployment(WalletOwner::Unforgeable(vec![owner; 32]), Origin {
            envelope: vec![owner],
            signers: Vec::new(),
            phlo_price: 1,
            phlo_limit: 0,
        })
    }

    #[test]
    fn charges_of_many_threads_add_up_to_the_charges_of_one() {
        let limit = 50_000_000;
        let manager = CostManager::new(Cost::create(limit, "limit"));
        let records: Vec<_> = (1..=3).map(record).collect();
        let workers: Vec<_> = (0..8u64)
            .map(|worker| {
                let manager = manager.clone();
                let records = records.clone();
                std::thread::spawn(move || {
                    let mut own = Vec::new();
                    for (index, amount) in amounts(20_000, worker).into_iter().enumerate() {
                        let under = match index % 4 {
                            0 => None,
                            n => Some(records[n - 1].clone()),
                        };
                        within_now(under, || manager.charge(Cost::create(amount, "op"))).unwrap();
                        own.push((index % 4, amount));
                    }
                    own
                })
            })
            .collect();
        let charged: Vec<(usize, i64)> = workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a worker"))
            .collect();
        let spent: i64 = charged.iter().map(|(_, a)| (*a).max(0)).sum();
        let refunded: i64 = charged.iter().map(|(_, a)| (-*a).max(0)).sum();
        assert_eq!(manager.get().value, limit - spent);
        assert_eq!(manager.credits(), refunded);
        assert_eq!(manager.get_log().len(), 1024);
        let work = manager.comm_ledger().take_work();
        for under in 0..4 {
            let net: i64 = charged
                .iter()
                .filter(|(of, _)| *of == under)
                .map(|(_, a)| *a)
                .sum();
            let surface = match under {
                0 => None,
                n => Some(comm_ledger::Surface::of(&records[n - 1])),
            };
            assert_eq!(work.get(&surface).copied(), u64::try_from(net).ok());
        }
        assert!(manager.comm_ledger().take_work().is_empty());
    }

    #[test]
    fn the_charge_that_passes_the_limit_is_counted_and_the_charges_after_it_are_not() {
        let manager = CostManager::new(Cost::create(1_000, "limit"));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let manager = manager.clone();
                std::thread::spawn(move || {
                    (0..1_000)
                        .filter(|_| manager.charge(Cost::create(7, "op")).is_ok())
                        .count()
                })
            })
            .collect();
        let within: usize = workers
            .into_iter()
            .map(|worker| worker.join().expect("a worker"))
            .sum();
        assert_eq!(within, 142);
        assert_eq!(manager.get().value, 1_000 - 143 * 7);
        assert_eq!(manager.get_log().len(), 143);
        assert_eq!(
            manager.comm_ledger().take_work().get(&None),
            Some(&(143 * 7))
        );
    }
}
