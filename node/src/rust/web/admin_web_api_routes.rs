use axum::extract::State;
use axum::routing::post;
use axum::Router;

use crate::rust::web::shared_handlers::{
    ApiErrorResponse, AppError, AppState, NotReadyErrorResponse,
};

pub struct AdminWebApiRoutes;

impl AdminWebApiRoutes {
    /// Creates the admin Web API router
    pub fn create_router() -> Router<AppState> {
        Router::new().route("/propose", post(propose_handler))
    }
}

#[utoipa::path(
        post,
        path = "/api/propose",
        responses(
            (status = 200, description = "Propose result message (success block hash)", body = String),
            (status = 400, description = "Read-only node (`readonly_node_required`)", body = ApiErrorResponse),
            (status = 409, description = "Propose refused in the current state (`no_new_deploys`, `validator_not_bonded`, `not_enough_new_blocks`, `too_far_ahead_of_finalized`, `self_validation_skipped`)", body = ApiErrorResponse),
            (status = 409, description = "Propose refused: this key has a block its signing record does not hold (`not_ready`, reason `foreign_signer`)", body = NotReadyErrorResponse),
            (status = 500, description = "Node-side propose failure (`unknown_error`, `replay_failure`)", body = ApiErrorResponse),
            (status = 503, description = "Propose refused until the node catches up (`missing_block`, `floor_distance_hold`)", body = ApiErrorResponse),
            (status = 503, description = "The node may not sign a block yet (`not_ready`, reason `history_incomplete`, `behind_network`, `own_block_pending` or `recovering`)", body = NotReadyErrorResponse),
        ),
        tag = "AdminAPI"
    )]
pub async fn propose_handler(State(app_state): State<AppState>) -> Result<String, AppError> {
    let result = app_state.admin_web_api.propose().await?;
    Ok(result)
}
