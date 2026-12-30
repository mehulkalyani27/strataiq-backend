use axum::{
    extract::{DefaultBodyLimit, Multipart, State},
    http::StatusCode,
    routing::post,
    Json, Router,
};
use bytes::Bytes;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    api::v1::extractors::{read_file_field, TenantId},
    constants::MAX_UPLOAD_BYTES,
    domain::{
        source_format::{validate_source, SourceSignature},
        tower::{
            name_from_filename, BuildingIngestJob, TemplateCompletion, BUILDING_INGEST_JOB_TYPE,
            MAX_NAME_CHARS,
        },
    },
    error::{AppError, AppResult},
    services::{
        conformance,
        manifest::refresh_building_manifest,
        queue::enqueue_building_ingest,
        tower_repository::{self, NewBuilding},
    },
    state::AppState,
};

const MAX_STORED_NAME_CHARS: usize = 80;

#[derive(Debug, Serialize)]
struct ShowcaseAccepted {
    tower_id: Uuid,
    template_id: Uuid,
    status: &'static str,
    source: SourceSignature,
}

async fn read_single_file(mut multipart: Multipart) -> AppResult<(String, Bytes)> {
    let mut file = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::BadRequest(format!("invalid multipart body: {e}")))?
    {
        match field.name() {
            Some("file") if file.is_none() => file = Some(read_file_field(field).await?),
            Some("file") => return Err(AppError::BadRequest("upload exactly one file".into())),
            other => {
                return Err(AppError::BadRequest(format!(
                    "unexpected field {:?}: a showcase upload takes only the file, everything else is read from it",
                    other.unwrap_or_default()
                )))
            }
        }
    }
    file.ok_or_else(|| AppError::BadRequest("missing file".into()))
}

fn stored_name(template_id: Uuid, original: &str) -> String {
    let cleaned: String = original
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let tail: String = cleaned
        .trim_start_matches('.')
        .chars()
        .rev()
        .take(MAX_STORED_NAME_CHARS)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{}-{tail}", &template_id.simple().to_string()[..8])
}

async fn fail_template(
    state: &AppState,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
    reason: &str,
) {
    let failed = TemplateCompletion::failed(reason);
    let recorded = async {
        tower_repository::complete_template(
            state.pool()?,
            tenant_id,
            tower_id,
            template_id,
            &failed,
        )
        .await?;
        refresh_building_manifest(state, tenant_id, tower_id)
            .await
            .map(|_| ())
    };
    if let Err(error) = recorded.await {
        tracing::error!(%tower_id, %error, "could not record the failed upload");
    }
}

/// The one-step flow: multipart `file` (.ifc, .dwg or .dxf) and nothing else. Building, storeys and units are
/// derived from the file by the studio; a non-compliant file is rejected with 422 before anything is stored.
async fn create_showcase(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    multipart: Multipart,
) -> AppResult<(StatusCode, Json<ShowcaseAccepted>)> {
    let (filename, data) = read_single_file(multipart).await?;
    if data.len() > MAX_UPLOAD_BYTES {
        return Err(AppError::PayloadTooLarge);
    }
    let source = validate_source(&filename, &data)?;
    if let Some(command) = &state.config.conformance_command {
        conformance::check(command, &filename, &data).await?;
    }
    let pool = state.pool()?;
    let (tower_id, template_id) = (Uuid::new_v4(), Uuid::new_v4());
    let stored = stored_name(template_id, &filename);
    let label: String = filename.chars().take(MAX_NAME_CHARS).collect();
    tower_repository::create_building(
        pool,
        tenant_id,
        &NewBuilding {
            tower_id,
            name: &name_from_filename(&filename),
            template_id,
            template_label: &label,
            source_filename: &stored,
        },
    )
    .await?;
    if let Err(error) = state
        .storage
        .store_upload(tenant_id, tower_id, &stored, data)
        .await
    {
        fail_template(
            &state,
            tenant_id,
            tower_id,
            template_id,
            "the upload could not be stored",
        )
        .await;
        return Err(error);
    }
    let job = BuildingIngestJob {
        job_type: BUILDING_INGEST_JOB_TYPE.to_owned(),
        job_id: format!("job-{template_id}"),
        tenant_id: tenant_id.to_string(),
        tower_id: tower_id.to_string(),
        template_id: template_id.to_string(),
        upload_filename: stored,
    };
    if let Err(error) = enqueue_building_ingest(
        &state.config.redis_url,
        &state.config.studio_jobs_queue,
        &job,
    )
    .await
    {
        fail_template(
            &state,
            tenant_id,
            tower_id,
            template_id,
            "could not reach the studio queue",
        )
        .await;
        return Err(error);
    }
    refresh_building_manifest(&state, tenant_id, tower_id).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(ShowcaseAccepted {
            tower_id,
            template_id,
            status: "QUEUED",
            source,
        }),
    ))
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/",
        post(create_showcase).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 1024 * 1024)),
    )
}
