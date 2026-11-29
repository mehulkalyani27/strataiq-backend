#![allow(clippy::unwrap_used)]

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use http_body_util::BodyExt;
use strataiq_backend::{
    build_router,
    config::Config,
    domain::hitl::{HitlFeedbackMessage, HitlFeedbackRequest},
    services::queue::feedback_queue_payload,
    state::AppState,
};
use tower::ServiceExt;
use uuid::Uuid;

const STUDIO_PATCH: &str = include_str!("fixtures/studio_hitl_override_patch.json");

fn post(body: String) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/v1/projects/aurelia/hitl-feedback")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap()
}

fn app() -> axum::Router {
    build_router(AppState::new(Config::for_testing()))
}

#[tokio::test]
async fn well_formed_feedback_reaches_the_handler_and_returns_501() {
    let body = format!(
        r#"{{"ai_generated_patch":{STUDIO_PATCH},"human_approved_patch":{STUDIO_PATCH},"operator_id":"op-1"}}"#
    );
    let response = app().oneshot(post(body)).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["code"], "NOT_IMPLEMENTED");
}

#[tokio::test]
async fn malformed_feedback_is_rejected_before_the_handler() {
    let response = app()
        .oneshot(post(r#"{"ai_generated_patch":{}}"#.to_owned()))
        .await
        .unwrap();
    assert!(response.status().is_client_error());
    assert_ne!(response.status(), StatusCode::NOT_IMPLEMENTED);
}

#[test]
fn queue_payload_matches_the_studio_message_contract() {
    let patch = serde_json::from_str(STUDIO_PATCH).unwrap();
    let request = HitlFeedbackRequest {
        ai_generated_patch: patch,
        human_approved_patch: serde_json::from_str(STUDIO_PATCH).unwrap(),
        operator_id: Some("op-1".into()),
    };
    let message = HitlFeedbackMessage::new(Uuid::nil(), request);
    let payload: serde_json::Value =
        serde_json::from_str(&feedback_queue_payload(&message).unwrap()).unwrap();
    let mut keys: Vec<_> = payload.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "ai_generated_patch",
            "human_approved_patch",
            "operator_id",
            "tenant_id"
        ]
    );
    assert_eq!(payload["tenant_id"], Uuid::nil().to_string());
}
