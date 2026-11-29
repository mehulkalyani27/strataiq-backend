#![allow(clippy::unwrap_used)]

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use bytes::Bytes;
use http_body_util::BodyExt;
use strataiq_backend::{
    build_router,
    config::Config,
    services::storage::{
        validate_relative_path, validate_segment, LocalFsStorage, StorageProvider,
    },
    state::AppState,
};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const BOUNDARY: &str = "X-STRATAIQ-BOUNDARY";

fn setup() -> (TempDir, Router) {
    let dir = TempDir::new().unwrap();
    let config = Config {
        local_storage_root: dir.path().to_path_buf(),
        ..Config::for_testing()
    };
    (dir, build_router(AppState::new(config)))
}

fn multipart(filename: &str, content: &str, project: Option<Uuid>) -> String {
    let mut body = String::new();
    if let Some(project) = project {
        body += &format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"project_id\"\r\n\r\n{project}\r\n");
    }
    body += &format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n{content}\r\n--{BOUNDARY}--\r\n"
    );
    body
}

fn upload_request(tenant: Uuid, body: String) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/v1/projects/upload")
        .header("x-tenant-id", tenant.to_string())
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(body))
        .unwrap()
}

async fn json_body(response: axum::response::Response) -> serde_json::Value {
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

#[test]
fn segments_reject_traversal_and_oddities() {
    for bad in [
        "",
        ".",
        "..",
        "../x",
        "a/b",
        "a\\b",
        "a\0b",
        ".hidden",
        "sp ace",
        "é",
        &"x".repeat(129),
    ] {
        assert!(validate_segment(bad).is_err(), "{bad:?} should be rejected");
    }
    for good in ["plan.dxf", "v1", "scene.opt.glb", "a-b_c.1"] {
        assert!(
            validate_segment(good).is_ok(),
            "{good:?} should be accepted"
        );
    }
    assert!(validate_relative_path("lod/scene.glb").is_ok());
    for bad in ["/abs", "a//b", "a/../b", "a/", ""] {
        assert!(
            validate_relative_path(bad).is_err(),
            "{bad:?} should be rejected"
        );
    }
}

#[tokio::test]
async fn upload_is_stored_under_the_tenant_project_layout() {
    let dir = TempDir::new().unwrap();
    let storage = LocalFsStorage::new(dir.path().to_path_buf(), "http://localhost:8080/".into());
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    let stored = storage
        .store_upload(
            tenant,
            project,
            "Plan.DXF",
            Bytes::from_static(b"0\nSECTION"),
        )
        .await
        .unwrap();
    assert_eq!(
        stored.relative_path,
        format!("tenants/{tenant}/projects/{project}/uploads/Plan.DXF")
    );
    assert_eq!(stored.size_bytes, 9);
    assert_eq!(stored.sha256.len(), 64);
    let on_disk = dir.path().join(&stored.relative_path);
    assert_eq!(std::fs::read(&on_disk).unwrap(), b"0\nSECTION");
    let leftovers: Vec<_> = std::fs::read_dir(on_disk.parent().unwrap())
        .unwrap()
        .collect();
    assert_eq!(leftovers.len(), 1, "no temp files left behind");
}

#[tokio::test]
async fn upload_rejects_bad_names_and_extensions() {
    let dir = TempDir::new().unwrap();
    let storage = LocalFsStorage::new(dir.path().to_path_buf(), String::new());
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    for name in ["../evil.dxf", "a/b.dxf", "a\0.dxf", ".hidden.dxf"] {
        assert!(
            storage
                .store_upload(tenant, project, name, Bytes::new())
                .await
                .is_err(),
            "{name:?}"
        );
    }
    let wrong_ext = storage
        .store_upload(tenant, project, "script.sh", Bytes::new())
        .await
        .unwrap_err();
    assert!(wrong_ext.to_string().contains("unsupported media type"));
    assert!(
        !dir.path().join("tenants").exists()
            || std::fs::read_dir(dir.path().join("tenants"))
                .unwrap()
                .count()
                == 0
    );
}

#[tokio::test]
async fn resolve_rejects_traversal_and_symlink_escapes() {
    let dir = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "secret").unwrap();
    let storage = LocalFsStorage::new(dir.path().to_path_buf(), String::new());
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());

    assert!(storage
        .resolve_artifact_path(tenant, project, "v1", "../../uploads/x")
        .is_err());
    assert!(storage
        .resolve_artifact_path(tenant, project, "..", "x")
        .is_err());

    let bundle = dir
        .path()
        .join(format!("tenants/{tenant}/projects/{project}/bundles/v1"));
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(bundle.join("manifest.json"), "{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path().join("secret.txt"), bundle.join("leak.json"))
        .unwrap();

    assert!(storage
        .resolve_artifact_path(tenant, project, "v1", "manifest.json")
        .is_ok());
    #[cfg(unix)]
    assert!(storage
        .resolve_artifact_path(tenant, project, "v1", "leak.json")
        .is_err());
}

#[test]
fn public_urls_point_at_the_storage_route() {
    let storage = LocalFsStorage::new("/tmp/x".into(), "http://localhost:8080/".into());
    let (tenant, project) = (Uuid::nil(), Uuid::nil());
    assert_eq!(
        storage.public_artifact_url(tenant, project, "v1", "scene.opt.glb").unwrap(),
        format!("http://localhost:8080/storage/tenants/{tenant}/projects/{project}/bundles/v1/scene.opt.glb")
    );
    assert!(storage
        .public_artifact_url(tenant, project, "v1", "../x")
        .is_err());
}

#[tokio::test]
async fn upload_route_stores_the_file_and_returns_metadata() {
    let (dir, app) = setup();
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    let response = app
        .oneshot(upload_request(
            tenant,
            multipart("tower.ifc", "ISO-10303-21;", Some(project)),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let json = json_body(response).await;
    assert_eq!(json["project_id"], project.to_string());
    assert_eq!(json["size_bytes"], 13);
    let path = dir.path().join(json["storage_path"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "ISO-10303-21;");
}

#[tokio::test]
async fn upload_route_rejects_bad_requests() {
    let (_dir, app) = setup();
    let tenant = Uuid::new_v4();
    let no_tenant = Request::builder()
        .method("POST")
        .uri("/api/v1/projects/upload")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(multipart("a.dxf", "x", None)))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(no_tenant).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let wrong_ext = app
        .clone()
        .oneshot(upload_request(tenant, multipart("run.exe", "x", None)))
        .await
        .unwrap();
    assert_eq!(wrong_ext.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let traversal = app
        .clone()
        .oneshot(upload_request(
            tenant,
            multipart("../../etc/passwd.dxf", "x", None),
        ))
        .await
        .unwrap();
    assert_eq!(traversal.status(), StatusCode::BAD_REQUEST);
    let nameless = app
        .clone()
        .oneshot(upload_request(tenant, multipart("", "x", None)))
        .await
        .unwrap();
    assert_eq!(nameless.status(), StatusCode::BAD_REQUEST);
    let body = json_body(nameless).await;
    assert_eq!(body["code"], "BAD_REQUEST");
}

fn bundle_url(tenant: Uuid, project: Uuid, rest: &str) -> String {
    format!("/storage/tenants/{tenant}/projects/{project}/bundles/{rest}")
}

#[tokio::test]
async fn bundle_assets_are_served_with_the_right_content_types() {
    let (dir, app) = setup();
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    let bundle = dir
        .path()
        .join(format!("tenants/{tenant}/projects/{project}/bundles/v1"));
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(bundle.join("scene.opt.glb"), b"glTF").unwrap();
    std::fs::write(bundle.join("lightmap.ktx2"), b"KTX 20").unwrap();
    std::fs::write(bundle.join("manifest.json"), "{\"version\":\"1\"}").unwrap();

    for (file, mime) in [
        ("scene.opt.glb", "model/gltf-binary"),
        ("lightmap.ktx2", "image/ktx2"),
        ("manifest.json", "application/json"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(bundle_url(tenant, project, &format!("v1/{file}")))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{file}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], mime);
    }
    let missing = app
        .oneshot(
            Request::get(bundle_url(tenant, project, "v1/nope.glb"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn storage_route_never_serves_uploads_or_escapes() {
    let (dir, app) = setup();
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    let project_dir = dir
        .path()
        .join(format!("tenants/{tenant}/projects/{project}"));
    std::fs::create_dir_all(project_dir.join("uploads")).unwrap();
    std::fs::create_dir_all(project_dir.join("bundles/v1")).unwrap();
    std::fs::write(project_dir.join("uploads/secret.dxf"), "private drawing").unwrap();

    let attempts = [
        bundle_url(tenant, project, "v1/..%2F..%2Fuploads%2Fsecret.dxf"),
        bundle_url(tenant, project, "v1/%2e%2e/%2e%2e/uploads/secret.dxf"),
        format!("/storage/tenants/{tenant}/projects/{project}/uploads/secret.dxf"),
        "/storage/memory/tenant/episodic.jsonl".to_owned(),
        bundle_url(tenant, project, "..%5C..%5Csecret"),
    ];
    for uri in attempts {
        let response = app
            .clone()
            .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(
            matches!(
                response.status(),
                StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND
            ),
            "{uri} -> {}",
            response.status()
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert!(!String::from_utf8_lossy(&bytes).contains("private drawing"));
    }
}

#[tokio::test]
async fn showcase_html_is_sandboxed_and_markdown_is_text() {
    let (dir, app) = setup();
    let (tenant, project) = (Uuid::new_v4(), Uuid::new_v4());
    let bundle = dir
        .path()
        .join(format!("tenants/{tenant}/projects/{project}/bundles/tpl_a"));
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(
        bundle.join("walkable_showcase.html"),
        "<!doctype html><p>hi",
    )
    .unwrap();
    std::fs::write(bundle.join("drawing_spec.md"), "# Drawing specification").unwrap();
    std::fs::write(bundle.join("scene.glb"), b"glTF").unwrap();

    let get = |file: &'static str| {
        let app = app.clone();
        async move {
            app.oneshot(
                Request::get(bundle_url(tenant, project, &format!("tpl_a/{file}")))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
        }
    };
    let html = get("walkable_showcase.html").await;
    assert_eq!(html.status(), StatusCode::OK);
    assert!(html.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    assert_eq!(
        html.headers()[header::CONTENT_SECURITY_POLICY],
        "sandbox allow-scripts"
    );
    assert_eq!(html.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

    let spec = get("drawing_spec.md").await;
    assert_eq!(
        spec.headers()[header::CONTENT_TYPE],
        "text/markdown; charset=utf-8"
    );
    assert!(spec
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .is_none());
    let glb = get("scene.glb").await;
    assert_eq!(glb.headers()[header::CONTENT_TYPE], "model/gltf-binary");
}
