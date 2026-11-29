use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::StatusCode,
    routing::{get, patch, post},
    Json, Router,
};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    api::v1::extractors::TenantId,
    constants::MAX_UPLOAD_BYTES,
    domain::hitl::{HitlFeedbackMessage, HitlFeedbackRequest},
    error::{AppError, AppResult},
    services::queue,
    state::AppState,
};

#[derive(Debug, Serialize)]
struct UploadResponse {
    tenant_id: Uuid,
    project_id: Uuid,
    filename: String,
    size_bytes: u64,
    sha256: String,
    storage_path: String,
}

#[derive(Debug, Serialize)]
struct FeedbackAccepted {
    queued: bool,
}

fn bad_multipart(error: impl std::fmt::Display) -> AppError {
    AppError::BadRequest(format!("invalid multipart body: {error}"))
}

/// Fields: `file` (required; .dxf/.dwg/.ifc/.fbx) and `project_id` (optional UUID; generated when absent).
async fn upload(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    mut multipart: Multipart,
) -> AppResult<(StatusCode, Json<UploadResponse>)> {
    let mut project_id: Option<Uuid> = None;
    let mut file: Option<(String, axum::body::Bytes)> = None;
    while let Some(field) = multipart.next_field().await.map_err(bad_multipart)? {
        match field.name() {
            Some("project_id") => {
                let text = field.text().await.map_err(bad_multipart)?;
                project_id = Some(
                    Uuid::parse_str(text.trim())
                        .map_err(|_| AppError::BadRequest("invalid project_id".into()))?,
                );
            }
            Some("file") => {
                let filename = field.file_name().map(str::to_owned).unwrap_or_default();
                file = Some((filename, field.bytes().await.map_err(bad_multipart)?));
            }
            _ => {}
        }
    }
    let (filename, data) = file.ok_or_else(|| AppError::BadRequest("missing file field".into()))?;
    let project_id = project_id.unwrap_or_else(Uuid::new_v4);
    let stored = state
        .storage
        .store_upload(tenant_id, project_id, &filename, data)
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(UploadResponse {
            tenant_id,
            project_id,
            filename,
            size_bytes: stored.size_bytes,
            sha256: stored.sha256,
            storage_path: stored.relative_path,
        }),
    ))
}

async fn get_project(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn patch_overrides(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

async fn submit_hitl_feedback(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path(_slug): Path<String>,
    Json(body): Json<HitlFeedbackRequest>,
) -> AppResult<(StatusCode, Json<FeedbackAccepted>)> {
    let message = HitlFeedbackMessage::new(tenant_id, body);
    queue::enqueue_hitl_feedback(&state.config.redis_url, &message).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(FeedbackAccepted { queued: true }),
    ))
}

async fn publish(Path(_slug): Path<String>) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/upload",
            post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 1024 * 1024)),
        )
        .route("/:slug", get(get_project))
        .route("/:slug/overrides", patch(patch_overrides))
        .route("/:slug/hitl-feedback", post(submit_hitl_feedback))
        .route("/:slug/publish", post(publish))
}
