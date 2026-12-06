use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use costs::Cost;

use super::errors::InterpreterError;

pub mod cost_accounting;
pub mod costs;
pub mod has_cost;
pub mod noop;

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
        }
    }

    pub fn charge(&self, amount: Cost) -> Result<(), InterpreterError> {
        let mut current_cost = self
            .state
            .lock()
            .map_err(|_| InterpreterError::SetupError("Failed to lock cost state".to_string()))?;

        if current_cost.value < 0 {
            return Err(InterpreterError::OutOfPhlogistonsError);
        }

        if amount.value < 0 {
            let mut credits = self.credits.lock().map_err(|_| {
                InterpreterError::SetupError("Failed to lock cost credits".to_string())
            })?;
            *credits = credits.saturating_sub(amount.value);
        } else {
            current_cost.value = current_cost.value.saturating_sub(amount.value);
        }
        if self.max_log_entries > 0 {
            let mut log = self.log.lock().unwrap();
            if log.len() >= self.max_log_entries {
                let _ = log.pop_front();
            }
            log.push_back(amount);
        }

        if current_cost.value < 0 {
            return Err(InterpreterError::OutOfPhlogistonsError);
        }

        Ok(())
    }

    pub fn get(&self) -> Cost {
        let current_cost = self.state.lock().expect("cost state lock");
        current_cost.clone()
    }

    pub fn set(&self, new_value: Cost) {
        let mut current_cost = self.state.lock().expect("cost state lock");
        *current_cost = new_value;
        *self.credits.lock().expect("cost credits lock") = 0;
    }

    /// The refunds held since the last `set`, settled after the evaluation.
    pub fn credits(&self) -> i64 { *self.credits.lock().expect("cost credits lock") }

    pub fn get_log(&self) -> Vec<Cost> { self.log.lock().unwrap().iter().cloned().collect() }

    pub fn clear_log(&self) { self.log.lock().unwrap().clear(); }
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
