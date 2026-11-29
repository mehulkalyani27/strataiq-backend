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
const FEEDBACK_URI: &str = "/api/v1/projects/aurelia/hitl-feedback";

fn post(body: String, tenant: Option<Uuid>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(FEEDBACK_URI)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(tenant) = tenant {
        builder = builder.header("x-tenant-id", tenant.to_string());
    }
    builder.body(Body::from(body)).unwrap()
}

fn app() -> axum::Router {
    build_router(AppState::new(Config::for_testing()))
}

fn valid_body() -> String {
    format!(
        r#"{{"ai_generated_patch":{STUDIO_PATCH},"human_approved_patch":{STUDIO_PATCH},"operator_id":"op-1"}}"#
    )
}

#[tokio::test]
async fn feedback_without_a_tenant_header_is_a_bad_request() {
    let response = app().oneshot(post(valid_body(), None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn feedback_reports_503_when_the_queue_is_unreachable() {
    let response = app()
        .oneshot(post(valid_body(), Some(Uuid::nil())))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["code"], "UNAVAILABLE");
}

#[tokio::test]
async fn malformed_feedback_is_rejected_before_the_queue() {
    let response = app()
        .oneshot(post(
            r#"{"ai_generated_patch":{}}"#.to_owned(),
            Some(Uuid::nil()),
        ))
        .await
        .unwrap();
    assert!(response.status().is_client_error());
}

#[test]
fn queue_payload_matches_the_studio_message_contract() {
    let request: HitlFeedbackRequest = serde_json::from_str(&valid_body()).unwrap();
    assert!(request.approved, "approval defaults to true");
    let message = HitlFeedbackMessage::new(Uuid::nil(), request);
    let payload: serde_json::Value =
        serde_json::from_str(&feedback_queue_payload(&message).unwrap()).unwrap();
    let mut keys: Vec<_> = payload.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "ai_generated_patch",
            "approved",
            "bundle_version",
            "human_approved_patch",
            "job_id",
            "operator_id",
            "project_id",
            "tenant_id"
        ]
    );
    assert_eq!(payload["tenant_id"], Uuid::nil().to_string());
}
