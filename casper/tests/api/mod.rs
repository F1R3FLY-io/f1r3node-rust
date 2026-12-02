pub mod block_query_response_api_test;
pub mod block_report_api_test;
pub mod blocks_response_api_test;
pub mod bonded_status_api_test;
pub mod deploy_finalization_status_test;
pub mod exploratory_deploy_api_test;
pub mod graph_generator_tests;
pub mod last_finalized_api_test;
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv rows R14-R16): the module of
// `listening_name_api_test`, whose three tests expect the listening-name endpoints to find a block by its deploy logs; protocol-6 body entries carry no log, so the endpoints return an empty list, as on ca-canary (pgmcp follow-up entry 25) (the file is deleted). Restore:
// git restore --source=14b867d52 -- casper/tests/api/listening_name_api_test.rs
// and git show 14b867d52:casper/tests/api/mod.rs | sed -n '9,9p'
pub mod machine_verifiable_dag_tests;
pub mod offered_funded_api_test;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the suite
// of one test of the fee and the multi-source allocation of the branch vault settlement, which
// retires with its file. Restore:
// git restore --source=14b867d52 -- casper/tests/api/offered_source_cap_api_test.rs and
// git show 14b867d52:casper/tests/api/mod.rs | sed -n '12,12p'
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 3.2;
// review F5): the gateway slot suite, whose two tests check the slots and private purses of the
// branch vault settlement and retire with their file (the F5 list names each test). Restore:
// git restore --source=14b867d52 -- casper/tests/api/offered_gateway_slot_api_test.rs and
// git show 14b867d52:casper/tests/api/mod.rs | sed -n '13,13p'
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3): the suite
// of two prepaid-receipt tests, which retires with its file. Restore:
// git restore --source=14b867d52 -- casper/tests/api/offered_prepaid_api_test.rs and
// git show 14b867d52:casper/tests/api/mod.rs | sed -n '14,14p'
pub mod pending_deploys_test;
pub mod preview_private_name_test;
