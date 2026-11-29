use axum::Router;

use crate::state::AppState;

pub mod broker_links;
pub mod inventory;
pub mod jobs;
pub mod projects;

pub fn router() -> Router<AppState> {
    Router::new()
        .nest("/projects", projects::router())
        .nest("/jobs", jobs::router())
        .nest("/inventory", inventory::router())
        .nest("/broker-links", broker_links::router())
}
