use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderValue, Request},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

fn content_type_override(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()? {
        "glb" => Some("model/gltf-binary"),
        "ktx2" => Some("image/ktx2"),
        "md" => Some("text/markdown; charset=utf-8"),
        _ => None,
    }
}

/// Serves only published bundle files; uploads, workspaces, memory and MLflow data are never reachable here.
async fn serve_bundle_file(
    State(state): State<AppState>,
    Path((tenant_id, project_id, version, rest)): Path<(Uuid, Uuid, String, String)>,
    request: Request<Body>,
) -> AppResult<Response> {
    let relative = rest.strip_prefix('/').unwrap_or(&rest);
    let path = state
        .storage
        .resolve_artifact_path(tenant_id, project_id, &version, relative)?;
    match tokio::fs::metadata(&path).await {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(AppError::NotFound),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(AppError::NotFound),
        Err(e) => {
            return Err(AppError::Internal(format!(
                "cannot read {}: {e}",
                path.display()
            )))
        }
    }
    let Ok(served) = ServeFile::new(&path).oneshot(request).await;
    let mut response = served.into_response();
    if let Some(mime) = content_type_override(&path) {
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    }
    harden_headers(&path, response.headers_mut());
    Ok(response)
}

/// Generated HTML is untrusted content: it may only run scripts inside an opaque origin, never reach cookies or the API.
fn harden_headers(path: &std::path::Path, headers: &mut axum::http::HeaderMap) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if path.extension().and_then(|e| e.to_str()) == Some("html") {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox allow-scripts"),
        );
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/tenants/:tenant_id/projects/:project_id/bundles/:version/*rest",
        get(serve_bundle_file),
    )
}
