#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use http_body_util::BodyExt;
use strataiq_backend::{
    build_router,
    config::Config,
    domain::source_format::{validate_source, SourceFormat},
    error::AppError,
    state::AppState,
};
use tower::ServiceExt;
use uuid::Uuid;

const IFC: &[u8] = include_bytes!("fixtures/sample_building.ifc");
const DXF: &[u8] = include_bytes!("fixtures/sample_plan.dxf");
const BOUNDARY: &str = "SHOWCASE-BOUNDARY";

fn step(schema: &str) -> String {
    format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViewDefinition'),'2;1');\nFILE_NAME('m.ifc','',(''),(''),'','','');\n\
         FILE_SCHEMA(('{schema}'));\nENDSEC;\nDATA;\n#1=IFCPROJECT('0',$,'P',$,$,$,$,$,$);\nENDSEC;\nEND-ISO-10303-21;\n"
    )
}

fn rejection(filename: &str, data: &[u8]) -> String {
    match validate_source(filename, data) {
        Err(AppError::UnprocessableSource(message)) => message,
        other => panic!("{filename} should be rejected with 422, got {other:?}"),
    }
}

#[test]
fn approved_standard_files_are_accepted_by_their_bytes() {
    let ifc = validate_source("tower.ifc", IFC).unwrap();
    assert_eq!(
        (ifc.format, ifc.schema_version.as_str()),
        (SourceFormat::Ifc, "IFC4")
    );
    for (declared, family) in [("IFC2X3", "IFC2X3"), ("IFC4X3_ADD2", "IFC4X3")] {
        let signature = validate_source("m.IFC", step(declared).as_bytes()).unwrap();
        assert_eq!(signature.schema_version, family);
    }
    let dxf = validate_source("plan.dxf", DXF).unwrap();
    assert_eq!(
        (dxf.format, dxf.schema_version.as_str()),
        (SourceFormat::Dxf, "AC1032")
    );
    for version in ["AC1015", "AC1018", "AC1021", "AC1024", "AC1027", "AC1032"] {
        let mut bytes = version.as_bytes().to_vec();
        bytes.extend([0u8; 120]);
        assert_eq!(
            validate_source("plan.dwg", &bytes).unwrap().schema_version,
            version
        );
    }
}

#[test]
fn malformed_ifc_is_rejected_with_the_exact_violation() {
    let truncated = step("IFC4").replace("END-ISO-10303-21;\n", "");
    let cases = [
        (
            "HEADER;\nENDSEC;\n".to_owned(),
            "must start with 'ISO-10303-21;'",
        ),
        (step("IFC4X1"), "FILE_SCHEMA(('IFC4X1'))"),
        (truncated, "terminator is missing"),
        (step("IFC4").replace("DATA;", "DATUM;"), "no DATA; section"),
        (
            step("IFC4").replace("FILE_NAME", "FILE_NOM"),
            "missing FILE_NAME",
        ),
    ];
    for (content, reason) in cases {
        let message = rejection("m.ifc", content.as_bytes());
        assert!(
            message.contains(reason),
            "{message} should mention {reason}"
        );
    }
}

#[test]
fn old_or_foreign_dwg_headers_are_rejected() {
    for (head, reason) in [
        (&b"AC1014"[..], "AC1014"),
        (&b"AC9999"[..], "AC9999"),
        (&b"PK\x03\x04zz"[..], "[80, 75"),
    ] {
        let mut bytes = head.to_vec();
        bytes.extend([0u8; 120]);
        let message = rejection("plan.dwg", &bytes);
        assert!(message.contains(reason), "{message}");
    }
}

#[test]
fn malformed_dxf_is_rejected_with_the_exact_violation() {
    for (content, reason) in [
        (
            "0\nSECTION\n2\nHEADER\n0\nENDSEC\n0\nEOF\n",
            "no ENTITIES section",
        ),
        ("0\nSECTION\n2\nENTITIES\n0\nENDSEC\n", "0/EOF"),
        (
            "0\nSECTION\n2\nENTITIES\nX\nLINE\n0\nEOF\n",
            "not an integer",
        ),
        ("999\ncomment\n0\nSECTION\n", "0/SECTION"),
    ] {
        let message = rejection("f.dxf", content.as_bytes());
        assert!(
            message.contains(reason),
            "{message} should mention {reason}"
        );
    }
}

#[test]
fn unapproved_formats_and_spoofed_extensions_are_rejected() {
    for name in ["mesh.obj", "mesh.fbx", "part.stl", "scene.blend", "noext"] {
        assert!(rejection(name, b"solid x\n").contains("only ISO 16739-1 IFC"));
    }
    assert!(rejection("model.ifc", DXF).contains("content is a DXF file"));
    assert!(rejection("plan.dxf", IFC).contains("content is a IFC file"));
    assert!(rejection("plan.dwg", IFC).contains("content is a IFC file"));
    assert!(rejection("m.ifc", b"").contains("is empty"));
}

fn upload(filename: &str, content: &[u8], extra: Option<(&str, &str)>) -> Request<Body> {
    let mut body = Vec::new();
    if let Some((name, value)) = extra {
        body.extend(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                .as_bytes(),
        );
    }
    body.extend(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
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

async fn send(request: Request<Body>) -> (StatusCode, serde_json::Value) {
    let response = build_router(AppState::new(Config::for_testing()))
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn the_upload_boundary_answers_422_before_touching_storage_or_the_database() {
    for (name, content) in [
        ("mesh.obj", b"v 0 0 0\n".to_vec()),
        ("spoof.ifc", DXF.to_vec()),
        ("broken.dxf", b"not a dxf".to_vec()),
        ("old.dwg", [b"AC1014".as_slice(), &[0u8; 64]].concat()),
    ] {
        let (status, body) = send(upload(name, &content, None)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert_eq!(body["code"], "SOURCE_VALIDATION_FAILED", "{name}");
        assert!(body["message"].as_str().unwrap().contains(name), "{body}");
    }
}

#[tokio::test]
async fn the_upload_takes_only_a_file() {
    let (status, body) = send(upload("tower.ifc", IFC, Some(("total_floors", "12")))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["message"].as_str().unwrap().contains("only the file"));
    let (status, body) = send(upload("", IFC, None)).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("BAD_REQUEST"))
    );
    let (status, _) = send(upload("tower.ifc", IFC, None)).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "a valid file passes validation and then needs the database"
    );
}
