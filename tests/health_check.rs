#![allow(clippy::unwrap_used)]
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use strataiq_backend::{build_router, config::Config, state::AppState};
use tower::ServiceExt;

#[tokio::test]
async fn health_returns_ok() {
    let app = build_router(AppState::new(Config::for_testing()));
    let res = app
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}
