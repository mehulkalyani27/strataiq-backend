#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]

use std::{os::unix::fs::PermissionsExt, path::PathBuf};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use http_body_util::BodyExt;
use strataiq_backend::{build_router, config::Config, state::AppState};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const IFC: &[u8] = include_bytes!("fixtures/sample_building.ifc");
const DXF: &[u8] = include_bytes!("fixtures/sample_plan.dxf");
const BOUNDARY: &str = "GATE-BOUNDARY";

fn script(dir: &TempDir, body: &str) -> PathBuf {
    let path = dir.path().join("studio.sh");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn upload(filename: &str, content: &[u8]) -> Request<Body> {
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    body.extend(content);
    body.extend(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    Request::builder()
        .method("POST")
        .uri("/api/v1/showcases")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .header("x-tenant-id", Uuid::nil().to_string())
        .body(Body::from(body))
        .unwrap()
}

async fn send(
    command: Option<PathBuf>,
    filename: &str,
    content: &[u8],
) -> (StatusCode, serde_json::Value) {
    let config = Config {
        conformance_command: command,
        ..Config::for_testing()
    };
    let response = build_router(AppState::new(config))
        .oneshot(upload(filename, content))
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

const REPORT: &str = r#"{"profile": "ncs-v1", "violations": [{"rule": "DXF-LAYER-NAME", "message": "layer 'L1' is not standard", "location": ""}, {"rule": "IFC-IDS", "message": "Walls belong to a storey", "location": "IfcWall 'W' 0abc"}]}"#;

#[tokio::test]
async fn a_non_conforming_file_is_answered_with_422_and_every_violation() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("report.json"), REPORT).unwrap();
    let command = script(
        &dir,
        &format!(
            "echo '{{\"level\": \"INFO\"}}'\ncat {}\necho\nexit 3",
            dir.path().join("report.json").display()
        ),
    );
    let (status, body) = send(Some(command), "plan.dxf", DXF).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "SOURCE_VALIDATION_FAILED");
    let message = body["message"].as_str().unwrap();
    assert!(
        message.contains(
            "'plan.dxf' does not meet the StrataIQ conformance profile 'ncs-v1' (2 violation(s))"
        ),
        "{message}"
    );
    assert!(
        message.contains("- [DXF-LAYER-NAME] layer 'L1' is not standard\n"),
        "{message}"
    );
    assert!(
        message.contains("- [IFC-IDS] Walls belong to a storey (IfcWall 'W' 0abc)"),
        "{message}"
    );
}

#[tokio::test]
async fn a_long_violation_list_is_capped() {
    let dir = TempDir::new().unwrap();
    let many = (0..25)
        .map(|i| format!("{{\"rule\": \"R{i}\", \"message\": \"m{i}\"}}"))
        .collect::<Vec<_>>()
        .join(",");
    let report = format!("{{\"profile\": \"p\", \"violations\": [{many}]}}");
    let (status, body) = send(
        Some(script(&dir, &format!("echo '{report}'\nexit 3"))),
        "plan.dxf",
        DXF,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = body["message"].as_str().unwrap();
    assert!(
        message.contains("(25 violation(s))") && message.contains("- ... and 5 more"),
        "{message}"
    );
    assert!(!message.contains("m24"), "{message}");
}

#[tokio::test]
async fn a_conforming_file_continues_to_the_database_step() {
    let dir = TempDir::new().unwrap();
    let (status, _) = send(Some(script(&dir, "exit 0")), "tower.ifc", IFC).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "conforming uploads then need the database"
    );
}

#[tokio::test]
async fn the_gate_fails_closed_when_the_check_cannot_run() {
    let dir = TempDir::new().unwrap();
    let crashed = script(&dir, "echo 'no converter' >&2\nexit 1");
    let (status, body) = send(Some(crashed), "plan.dxf", DXF).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("UNAVAILABLE"))
    );
    assert!(
        body["message"].as_str().unwrap().contains("no converter"),
        "{body}"
    );
    let garbled = script(&dir, "echo 'not json'\nexit 3");
    let (status, body) = send(Some(garbled), "plan.dxf", DXF).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .contains("unreadable report"),
        "{body}"
    );
    let (status, body) = send(Some(dir.path().join("missing")), "plan.dxf", DXF).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body["message"].as_str().unwrap().contains("could not run"),
        "{body}"
    );
}

#[tokio::test]
async fn the_check_receives_the_upload_with_its_extension() {
    let dir = TempDir::new().unwrap();
    let seen = dir.path().join("seen.txt");
    let command = script(&dir, &format!("case \"$2\" in *.dxf) cmp -s \"$2\" /dev/null; echo \"$1 $2\" > {}; exit 0;; esac\nexit 1", seen.display()));
    let (status, _) = send(Some(command), "plan.dxf", DXF).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{status}");
    let recorded = std::fs::read_to_string(seen).unwrap();
    assert!(
        recorded.starts_with("check-conformance ") && recorded.trim_end().ends_with("/upload.dxf"),
        "{recorded}"
    );
    let leftovers = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| recorded.contains(e.file_name().to_string_lossy().as_ref()))
        .count();
    assert_eq!(
        leftovers, 0,
        "the scratch directory is removed after the check"
    );
}

#[tokio::test]
async fn without_a_configured_command_only_the_format_gate_runs() {
    let (status, _) = send(None, "plan.dxf", DXF).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn the_real_studio_accepts_the_ifc_fixture_and_rejects_the_stub_dxf() {
    let Ok(command) = std::env::var("STUDIO_CONFORMANCE_CMD") else {
        return;
    };
    let (status, _) = send(Some(PathBuf::from(&command)), "tower.ifc", IFC).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "conforming IFC reaches the database step"
    );
    let (status, body) = send(Some(PathBuf::from(command)), "plan.dxf", DXF).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .contains("[DXF-REQUIRED-LAYER]"),
        "{body}"
    );
}
