pub mod casper_util_test;
pub mod clique_test;
pub mod comm;
pub mod dag_operations_test;
pub mod floor_cursor_check;
pub mod genesis_builder;
pub mod in_memory_key_value_store_spec;
pub mod proto_util_test;
pub mod rholang;
pub mod rspace_history_horizon_test;
pub mod test_mocks;

pub fn small(amount: ::rholang::rust::interpreter::accounting::rev_stack::RevAmount) -> u64 {
    amount.to_u64().expect("an amount that fits in u64")
}
