pub mod api;
pub mod config;
pub mod constants;
pub mod db;
pub mod domain;
pub mod error;
pub mod services;
pub mod state;

use axum::{routing::get, Router};
use tower_http::{
    cors::{AllowOrigin, Any, CorsLayer},
    trace::TraceLayer,
};

use crate::{constants::API_V1_PREFIX, state::AppState};

async fn health() -> &'static str {
    "ok"
}

pub fn build_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::exact(state.config.cors_allowed_origin.clone()))
        .allow_methods(Any)
        .allow_headers(Any);
    Router::new()
        .route("/health", get(health))
        .nest(API_V1_PREFIX, api::v1::router())
        .nest("/storage", api::v1::storage_files::router())
        .with_state(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http())
}
