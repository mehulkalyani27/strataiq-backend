use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post},
    Json, Router,
};
use serde::Serialize;

use crate::{
    api::v1::extractors::TenantId,
    domain::{
        hitl::{HitlFeedbackMessage, HitlFeedbackRequest},
        qto::QtoSchedule,
    },
    error::{AppError, AppResult},
    services::{qto, queue, tower_repository},
    state::AppState,
};

const NO_QTO_MESSAGE: &str =
    "no qto.json in the latest bundle: it was built before quantity take-off existed";

#[derive(Debug, Serialize)]
struct FeedbackAccepted {
    queued: bool,
}

async fn get_project(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn get_qto(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path(slug): Path<String>,
) -> AppResult<Json<QtoSchedule>> {
    let (project_id, template_id) =
        tower_repository::latest_ready_template(state.pool()?, tenant_id, &slug).await?;
    let storage = state.storage.as_ref();
    let found = qto::load_template_qto(storage, tenant_id, project_id, template_id).await?;
    let schedule = found.ok_or_else(|| AppError::Missing(NO_QTO_MESSAGE.to_owned()))?;
    Ok(Json(schedule))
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
        .route("/:slug/qto", get(get_qto))
        .route("/:slug/overrides", patch(patch_overrides))
        .route("/:slug/hitl-feedback", post(submit_hitl_feedback))
        .route("/:slug/publish", post(publish))
}
