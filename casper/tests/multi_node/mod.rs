// Multi-node tests reproducing integration-suite failure modes at unit level.
//
// These tests use `TestNode::create_network` to simulate the multi-validator
// topology of the integration test suite. They run deterministically and
// without docker rebuild cycles, so we can exercise concurrency-sensitive
// merge behavior at the unit-test layer.

mod bridge_contract_concurrent_merge;
mod integer_channel_resend_merge;
mod mempool_eviction;
mod registry_key_merge;
mod search_charge_merge;
mod foreign_genesis_rejection;
mod store_items_flood_resilience;
mod v6_order_then_execute;
mod v6_engine_state;
mod v6_inclusion_checks;
mod v6_lag_gate;
mod twin_arrival_order_spec;
mod restore_kit;
mod restored_validator_sequence_spec;
mod restored_validator_catch_up_spec;
mod committee_handoff_spec;
mod validation_reads_below_block_store_gc_spec;
mod parents_bound_to_justifications_spec;
