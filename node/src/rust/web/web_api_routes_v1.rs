use axum::routing::{get, post};
use axum::Router;

use crate::rust::web::admin_web_api_routes::AdminWebApiRoutes;
use crate::rust::web::shared_handlers;
use crate::rust::web::shared_handlers::AppState;

pub struct WebApiRoutesV1;

impl WebApiRoutesV1 {
    pub fn create_router() -> Router<AppState> {
        Router::new()
            .route("/status", get(shared_handlers::status_handler))
            // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling
            // of 2026-11-29): the body-only deploy route, whose handler could only refuse
            // (web_api_routes.rs). Restore:
            // git show 14b867d52:node/src/rust/web/web_api_routes_v1.rs | sed -n '14,14p'
            .route(
                "/deploy/offered",
                post(shared_handlers::deploy_offered_handler),
            )
            .route(
                "/deploy/offered/{deploy_id}/receipt",
                // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section
                // 10): ca's receipt route returns with the receipt of the record entry, and the
                // branch settlement receipt retires. It was:
                // sed -n '21,25p' ~/.claude/plans/ca-merge-d123-pre-apply/node__src__rust__web__web_api_routes_v1.rs
                get(shared_handlers::offered_receipt_handler),
            )
            .route(
                "/explore-deploy",
                post(shared_handlers::explore_deploy_handler),
            )
            .route("/blocks", get(shared_handlers::get_blocks_handler))
            .route("/block", get(shared_handlers::get_block_handler))
    }

    pub fn create_admin_router() -> Router<AppState> {
        Self::create_router().merge(AdminWebApiRoutes::create_router())
    }
}
