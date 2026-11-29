use axum::{
    extract::Path,
    routing::{get, post},
    Router,
};

use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

async fn list_units(Path(_project_id): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn receive_webhook(Path(_project_id): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn get_sync_status(Path(_project_id): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/:project_id/units", get(list_units))
        .route("/:project_id/webhooks", post(receive_webhook))
        .route("/:project_id/sync-status", get(get_sync_status))
}
