use axum::{
    extract::Path,
    routing::{get, post},
    Router,
};

use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

async fn get_job(Path(_job_id): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn worker_callback(Path(_job_id): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/:job_id", get(get_job))
        .route("/:job_id/callback", post(worker_callback))
}
