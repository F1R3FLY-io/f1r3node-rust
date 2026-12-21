use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use costs::Cost;
use shared::rust::lock_probe::{timed_lock, Site};
use shared::rust::perf_counters as perf;

use super::errors::InterpreterError;

pub mod comm_ledger;
pub mod cost_accounting;
pub mod costs;
pub mod delta_sigma;
pub mod has_cost;
pub mod membrane;
pub mod noop;
pub mod rev_stack;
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
    state: Arc<Mutex<Cost>>,
    credits: Arc<Mutex<i64>>,
    log: Arc<Mutex<VecDeque<Cost>>>,
    max_log_entries: usize,
    comms: comm_ledger::CommLedger,
    storage: Arc<Mutex<Option<storage_rule::LeftInSpace>>>,
    free_searches: Arc<std::sync::atomic::AtomicUsize>,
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
        let max_log_entries = Self::resolve_max_log_entries();
        let initial_capacity = if max_log_entries == 0 {
            0
        } else if max_log_entries == usize::MAX {
            1024
        } else {
            max_log_entries.min(1024)
        };

        Self {
            state: Arc::new(Mutex::new(initial_value)),
            credits: Arc::new(Mutex::new(0)),
            log: Arc::new(Mutex::new(VecDeque::with_capacity(initial_capacity))),
            max_log_entries,
            comms: comm_ledger::CommLedger::default(),
            storage: Arc::new(Mutex::new(None)),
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
        perf::count(perf::Counter::ChargeMade);
        let record = rev_stack::seal::current();
        let gated = match &record {
            Some(record) => rev_stack::seal::meter().is_some_and(|meter| meter.gates(record)),
            None => false,
        };
        let exhausted = {
            perf::count(perf::Counter::LockAcquire);
            let mut current_cost = timed_lock(Site::CostState, &self.state).map_err(|_| {
                InterpreterError::SetupError("Failed to lock cost state".to_string())
            })?;

            if current_cost.value < 0 {
                return Err(InterpreterError::OutOfPhlogistonsError);
            }

            if gated {
                None
            } else {
                if amount.value < 0 {
                    perf::count(perf::Counter::LockAcquire);
                    let mut credits = self.credits.lock().map_err(|_| {
                        InterpreterError::SetupError("Failed to lock cost credits".to_string())
                    })?;
                    *credits = credits.saturating_sub(amount.value);
                } else {
                    current_cost.value = current_cost.value.saturating_sub(amount.value);
                }
                Some(current_cost.value < 0)
            }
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
            perf::count(perf::Counter::LockAcquire);
            let mut log = timed_lock(Site::CostLog, &self.log).unwrap();
            if log.len() >= self.max_log_entries {
                let _ = log.pop_front();
            }
            log.push_back(amount);
        }
    }

    pub fn get(&self) -> Cost {
        perf::count(perf::Counter::LockAcquire);
        let current_cost = self.state.lock().expect("cost state lock");
        current_cost.clone()
    }

    pub fn set(&self, new_value: Cost) {
        perf::add(perf::Counter::LockAcquire, 2);
        let mut current_cost = self.state.lock().expect("cost state lock");
        *current_cost = new_value;
        *self.credits.lock().expect("cost credits lock") = 0;
    }

    /// The refunds held since the last `set`, settled after the evaluation.
    pub fn credits(&self) -> i64 { *self.credits.lock().expect("cost credits lock") }

    pub fn get_log(&self) -> Vec<Cost> { self.log.lock().unwrap().iter().cloned().collect() }

    pub fn clear_log(&self) { self.log.lock().unwrap().clear(); }

    pub fn comm_ledger(&self) -> &comm_ledger::CommLedger { &self.comms }

    pub fn charge_storage_left_in_space(&self) {
        *self.storage.lock().expect("storage rule lock") =
            Some(storage_rule::LeftInSpace::default());
    }

    pub fn storage_left_in_space(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<storage_rule::LeftInSpace>> {
        self.storage.lock().expect("storage rule lock")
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
