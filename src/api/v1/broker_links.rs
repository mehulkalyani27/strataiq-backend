use axum::{
    extract::Path,
    routing::{get, post},
    Router,
};

use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

async fn create_link() -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn resolve_link(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", post(create_link))
        .route("/:slug", get(resolve_link))
}
