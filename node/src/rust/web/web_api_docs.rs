//! OpenAPI documentation generation for F1r3fly Web API

use utoipa::OpenApi;

use crate::rust::web::{
    admin_web_api_routes, reporting_routes, shared_handlers, status_info, web_api_routes,
};

/// Public API OpenAPI documentation
#[derive(OpenApi)]
#[openapi(
    paths(
        status_info::status_info_handler,
        web_api_routes::ready_handler,
        // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
        // 2026-11-29): the retired body-only deploy route. Restore:
        // git show 14b867d52:node/src/rust/web/web_api_docs.rs | sed -n '15,15p'
        shared_handlers::deploy_offered_handler,
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10): ca's
        // receipt route returns, and the branch settlement receipt retires. It was:
        // sed -n '17,21p' ~/.claude/plans/ca-merge-d123-pre-apply/node__src__rust__web__web_api_docs.rs
        shared_handlers::offered_receipt_handler,
        shared_handlers::explore_deploy_handler,
        shared_handlers::explore_deploy_by_block_hash_handler,
        shared_handlers::get_blocks_handler,
        shared_handlers::get_block_handler,
        web_api_routes::prepare_deploy_get_handler,
        web_api_routes::prepare_deploy_post_handler,
        web_api_routes::data_at_name_by_block_hash_handler,
        web_api_routes::last_finalized_block_handler,
        web_api_routes::get_blocks_by_heights_handler,
        web_api_routes::get_blocks_by_depth_handler,
        web_api_routes::find_deploy_handler,
        web_api_routes::is_finalized_handler,
        web_api_routes::deploy_finalization_status_handler,
        web_api_routes::pending_deploys_handler,
        web_api_routes::balance_handler,
        web_api_routes::registry_handler,
        web_api_routes::validators_handler,
        web_api_routes::delegations_handler,
        web_api_routes::delegator_handler,
        web_api_routes::validator_handler,
        web_api_routes::bond_status_handler,
        web_api_routes::epoch_handler,
        web_api_routes::epoch_rewards_handler,
        web_api_routes::estimate_cost_handler,
        reporting_routes::trace_handler,
    ),
    info(
        title = "F1r3fly Node API",
        version = "1.0",
        description = "Public API for F1r3fly Node - a Casper blockchain node"
    )
)]
pub struct PublicApi;

/// Admin API OpenAPI documentation
#[derive(OpenApi)]
#[openapi(
    paths(
        status_info::status_info_handler,
        // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
        // 2026-11-29): the retired body-only deploy route. Restore:
        // git show 14b867d52:node/src/rust/web/web_api_docs.rs | sed -n '55,55p'
        shared_handlers::deploy_offered_handler,
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10): ca's
        // receipt route returns, and the branch settlement receipt retires. It was:
        // sed -n '63,67p' ~/.claude/plans/ca-merge-d123-pre-apply/node__src__rust__web__web_api_docs.rs
        shared_handlers::offered_receipt_handler,
        shared_handlers::explore_deploy_handler,
        shared_handlers::explore_deploy_by_block_hash_handler,
        shared_handlers::get_blocks_handler,
        shared_handlers::get_block_handler,
        web_api_routes::prepare_deploy_get_handler,
        web_api_routes::prepare_deploy_post_handler,
        web_api_routes::data_at_name_by_block_hash_handler,
        web_api_routes::last_finalized_block_handler,
        web_api_routes::get_blocks_by_heights_handler,
        web_api_routes::get_blocks_by_depth_handler,
        web_api_routes::find_deploy_handler,
        web_api_routes::is_finalized_handler,
        web_api_routes::deploy_finalization_status_handler,
        web_api_routes::pending_deploys_handler,
        web_api_routes::balance_handler,
        web_api_routes::registry_handler,
        web_api_routes::validators_handler,
        web_api_routes::delegations_handler,
        web_api_routes::delegator_handler,
        web_api_routes::validator_handler,
        web_api_routes::bond_status_handler,
        web_api_routes::epoch_handler,
        web_api_routes::epoch_rewards_handler,
        web_api_routes::estimate_cost_handler,
        reporting_routes::trace_handler,
        admin_web_api_routes::propose_handler,
    ),
    info(
        title = "F1r3fly Node API (admin)",
        version = "1.0",
        description = "Admin API for F1r3fly Node - includes all public endpoints plus administrative functions"
    )
)]
pub struct AdminApi;
