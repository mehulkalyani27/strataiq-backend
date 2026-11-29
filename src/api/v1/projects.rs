use axum::{
    extract::Path,
    routing::{get, patch, post},
    Router,
};

use crate::{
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

async fn publish(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/upload", post(upload))
        .route("/:slug", get(get_project))
        .route("/:slug/overrides", patch(patch_overrides))
        .route("/:slug/publish", post(publish))
}
