use axum::{
    extract::Path,
    routing::{get, patch, post},
    Json, Router,
};

use crate::{
    domain::hitl::HitlFeedbackRequest,
    error::{AppError, AppResult},
    state::AppState,
};

async fn upload() -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn get_project(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn patch_overrides(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn submit_hitl_feedback(
    Path(_slug): Path<String>,
    Json(_body): Json<HitlFeedbackRequest>,
) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn publish(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/upload", post(upload))
        .route("/:slug", get(get_project))
        .route("/:slug/overrides", patch(patch_overrides))
        .route("/:slug/hitl-feedback", post(submit_hitl_feedback))
        .route("/:slug/publish", post(publish))
}
