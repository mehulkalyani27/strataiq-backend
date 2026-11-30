use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post},
    Json, Router,
};
use serde::Serialize;

use crate::{
    api::v1::extractors::TenantId,
    domain::hitl::{HitlFeedbackMessage, HitlFeedbackRequest},
    error::{AppError, AppResult},
    services::queue,
    state::AppState,
};

#[derive(Debug, Serialize)]
struct FeedbackAccepted {
    queued: bool,
}

async fn get_project(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn patch_overrides(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn submit_hitl_feedback(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path(_slug): Path<String>,
    Json(body): Json<HitlFeedbackRequest>,
) -> AppResult<(StatusCode, Json<FeedbackAccepted>)> {
    let message = HitlFeedbackMessage::new(tenant_id, body);
    queue::enqueue_hitl_feedback(&state.config.redis_url, &message).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(FeedbackAccepted { queued: true }),
    ))
}

async fn publish(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/:slug", get(get_project))
        .route("/:slug/overrides", patch(patch_overrides))
        .route("/:slug/hitl-feedback", post(submit_hitl_feedback))
        .route("/:slug/publish", post(publish))
}
