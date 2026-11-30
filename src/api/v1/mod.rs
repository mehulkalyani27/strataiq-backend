use axum::Router;

use crate::state::AppState;

pub mod broker_links;
pub mod extractors;
pub mod inventory;
pub mod projects;
pub mod showcases;
pub mod storage_files;
pub mod towers;

pub fn router() -> Router<AppState> {
    Router::new()
        .nest("/projects", projects::router())
        .nest("/inventory", inventory::router())
        .nest("/broker-links", broker_links::router())
        .nest("/towers", towers::router())
        .nest("/showcases", showcases::router())
}
