use std::collections::HashMap;

use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    api::v1::extractors::TenantId,
    constants::MAX_UPLOAD_BYTES,
    domain::tower::{
        template_version, validate_floor_height, validate_floor_range, BuildingManifest,
        FloorIngestJob, FloorScope, TemplateCompletion, Tower, FLOOR_INGEST_JOB_TYPE, MAX_FLOORS,
    },
    error::{AppError, AppResult},
    services::{
        manifest::refresh_building_manifest,
        queue::enqueue_floor_ingest,
        tower_repository::{self, NewTemplate, SlotUpdate},
    },
    state::AppState,
};

const INTERNAL_TOKEN_HEADER: &str = "x-internal-token";
const DEFAULT_FLOOR_HEIGHT_M: f64 = 3.0;
const MAX_ALIGNMENT_OFFSET_M: f64 = 1000.0;

#[derive(Debug, Deserialize)]
struct CreateTowerRequest {
    name: String,
    total_floors: i32,
    #[serde(default)]
    default_floor_height_m: Option<f64>,
    #[serde(default)]
    unit_prefix: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PatchFloorRequest {
    label: Option<String>,
    floor_height_m: Option<f64>,
    #[serde(default)]
    reset_floor_height: bool,
    unit_prefix: Option<String>,
    unit_code_overrides: Option<HashMap<String, String>>,
    alignment_offset_xy: Option<[f64; 2]>,
    #[serde(default)]
    reset_alignment: bool,
}

#[derive(Debug, Serialize)]
struct UploadAccepted {
    template_id: Uuid,
    status: &'static str,
    floor_start: i32,
    floor_end: i32,
}

fn valid_code_chars(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn require_internal_token(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    let provided = headers
        .get(INTERNAL_TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if state.config.hmac_secret.is_empty() || !constant_time_eq(provided, &state.config.hmac_secret)
    {
        return Err(AppError::Unauthorized);
    }
    Ok(())
}

async fn create_tower(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Json(body): Json<CreateTowerRequest>,
) -> AppResult<(StatusCode, Json<Tower>)> {
    let name = body.name.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(AppError::BadRequest("name must be 1-120 characters".into()));
    }
    if !(1..=MAX_FLOORS).contains(&body.total_floors) {
        return Err(AppError::BadRequest(format!(
            "total_floors must be between 1 and {MAX_FLOORS}"
        )));
    }
    let height = validate_floor_height(
        body.default_floor_height_m
            .unwrap_or(DEFAULT_FLOOR_HEIGHT_M),
    )?;
    let prefix = body.unit_prefix.unwrap_or_else(|| "A".to_owned());
    if !valid_code_chars(&prefix, 8) || prefix.contains('-') {
        return Err(AppError::BadRequest(
            "unit_prefix must be 1-8 letters or digits".into(),
        ));
    }
    let tower = tower_repository::create_tower(
        state.pool()?,
        tenant_id,
        name,
        body.total_floors,
        height,
        &prefix,
    )
    .await?;
    refresh_building_manifest(&state, tenant_id, tower.id).await?;
    Ok((StatusCode::CREATED, Json(tower)))
}

async fn get_manifest(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path(tower_id): Path<Uuid>,
) -> AppResult<Json<BuildingManifest>> {
    Ok(Json(
        refresh_building_manifest(&state, tenant_id, tower_id).await?,
    ))
}

async fn patch_floor(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path((tower_id, floor)): Path<(Uuid, i32)>,
    Json(body): Json<PatchFloorRequest>,
) -> AppResult<Json<BuildingManifest>> {
    if let Some(height) = body.floor_height_m {
        validate_floor_height(height)?;
    }
    if let Some(prefix) = &body.unit_prefix {
        if !valid_code_chars(prefix, 8) || prefix.contains('-') {
            return Err(AppError::BadRequest(
                "unit_prefix must be 1-8 letters or digits".into(),
            ));
        }
    }
    if let Some(overrides) = &body.unit_code_overrides {
        if overrides.len() > 64
            || overrides
                .iter()
                .any(|(k, v)| !valid_code_chars(k, 16) || !valid_code_chars(v, 32))
        {
            return Err(AppError::BadRequest("invalid unit_code_overrides".into()));
        }
    }
    if let Some([x, y]) = body.alignment_offset_xy {
        if !(x.is_finite()
            && y.is_finite()
            && x.abs() <= MAX_ALIGNMENT_OFFSET_M
            && y.abs() <= MAX_ALIGNMENT_OFFSET_M)
        {
            return Err(AppError::BadRequest(
                "alignment_offset_xy must be finite and within 1000 m".into(),
            ));
        }
    }
    if body
        .label
        .as_deref()
        .is_some_and(|l| l.trim().is_empty() || l.len() > 80)
    {
        return Err(AppError::BadRequest("label must be 1-80 characters".into()));
    }
    let update = SlotUpdate {
        label: body.label,
        floor_height_m: body.floor_height_m,
        reset_floor_height: body.reset_floor_height,
        unit_prefix: body.unit_prefix,
        unit_code_overrides: body.unit_code_overrides,
        alignment_offset_xy: body.alignment_offset_xy,
        reset_alignment: body.reset_alignment,
    };
    tower_repository::update_slot(state.pool()?, tenant_id, tower_id, floor, update).await?;
    Ok(Json(
        refresh_building_manifest(&state, tenant_id, tower_id).await?,
    ))
}

fn parse_field<T: std::str::FromStr>(raw: &str, name: &str) -> AppResult<T> {
    raw.trim()
        .parse()
        .map_err(|_| AppError::BadRequest(format!("invalid {name}")))
}

#[derive(Default)]
struct UploadForm {
    scope: Option<FloorScope>,
    floor_start: Option<i32>,
    floor_end: Option<i32>,
    label: Option<String>,
    design_vibe: Option<String>,
    overall_length_m: Option<f64>,
    file: Option<(String, axum::body::Bytes)>,
}

async fn read_upload_form(mut multipart: Multipart) -> AppResult<UploadForm> {
    let bad = |e: axum::extract::multipart::MultipartError| {
        AppError::BadRequest(format!("invalid multipart body: {e}"))
    };
    let mut form = UploadForm::default();
    while let Some(field) = multipart.next_field().await.map_err(bad)? {
        match field.name().map(str::to_owned).as_deref() {
            Some("file") => {
                let filename = field.file_name().map(str::to_owned).unwrap_or_default();
                form.file = Some((filename, field.bytes().await.map_err(bad)?));
            }
            Some(name) => {
                let text = field.text().await.map_err(bad)?;
                match name {
                    "scope" => form.scope = Some(FloorScope::parse(text.trim())?),
                    "floor_start" => form.floor_start = Some(parse_field(&text, "floor_start")?),
                    "floor_end" if !text.trim().is_empty() => {
                        form.floor_end = Some(parse_field(&text, "floor_end")?)
                    }
                    "label" if !text.trim().is_empty() => {
                        form.label = Some(text.trim().chars().take(80).collect())
                    }
                    "design_vibe" if !text.trim().is_empty() => {
                        form.design_vibe = Some(text.trim().chars().take(200).collect())
                    }
                    "overall_length_m" if !text.trim().is_empty() => {
                        form.overall_length_m = Some(parse_field(&text, "overall_length_m")?)
                    }
                    _ => {}
                }
            }
            None => {}
        }
    }
    Ok(form)
}

fn safe_filename_suffix(original: &str) -> String {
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
    cleaned.trim_start_matches('.').chars().take(80).collect()
}

/// Fields: `file`, `scope`, `floor_start`, optional `floor_end`, `label`, `design_vibe`, `overall_length_m`.
async fn upload_floor(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path(tower_id): Path<Uuid>,
    multipart: Multipart,
) -> AppResult<(StatusCode, Json<UploadAccepted>)> {
    let form = read_upload_form(multipart).await?;
    let scope = form
        .scope
        .ok_or_else(|| AppError::BadRequest("missing scope".into()))?;
    let start = form
        .floor_start
        .ok_or_else(|| AppError::BadRequest("missing floor_start".into()))?;
    if form
        .overall_length_m
        .is_some_and(|v| !(v.is_finite() && v > 0.0 && v < 1000.0))
    {
        return Err(AppError::BadRequest(
            "overall_length_m must be between 0 and 1000".into(),
        ));
    }
    let (filename, data) = form
        .file
        .ok_or_else(|| AppError::BadRequest("missing file".into()))?;
    let pool = state.pool()?;
    let tower = tower_repository::load_tower(pool, tenant_id, tower_id)
        .await?
        .tower;
    let (floor_start, floor_end) =
        validate_floor_range(scope, start, form.floor_end, tower.total_floors)?;

    let template_id = Uuid::new_v4();
    let stored_name = format!(
        "{}-{}",
        &template_id.simple().to_string()[..8],
        safe_filename_suffix(&filename)
    );
    state
        .storage
        .store_upload(tenant_id, tower_id, &stored_name, data)
        .await?;
    let slot_label = form.label.clone().filter(|_| floor_start == floor_end);
    let label = form.label.unwrap_or_else(|| {
        if floor_start == floor_end {
            format!("Floor {floor_start}")
        } else {
            format!("Floors {floor_start}-{floor_end}")
        }
    });
    let new = NewTemplate {
        id: template_id,
        label: label.clone(),
        scope,
        source_filename: stored_name.clone(),
        design_vibe: form.design_vibe.clone(),
        overall_length_m: form.overall_length_m,
        floors: (floor_start, floor_end),
        slot_label,
    };
    let reference =
        tower_repository::create_and_bind_template(pool, tenant_id, tower_id, &new).await?;
    let job = FloorIngestJob {
        job_type: FLOOR_INGEST_JOB_TYPE.to_owned(),
        job_id: format!("job-{template_id}"),
        tenant_id: tenant_id.to_string(),
        tower_id: tower_id.to_string(),
        template_id: template_id.to_string(),
        upload_filename: stored_name,
        scope,
        floor_start,
        floor_end,
        label: Some(label),
        design_vibe: form.design_vibe,
        overall_length_m: form.overall_length_m,
        default_floor_height_m: tower.default_floor_height_m,
        unit_prefix: tower.unit_prefix.clone(),
        reference_template_id: reference.map(|id| id.to_string()),
    };
    if let Err(error) = enqueue_floor_ingest(
        &state.config.redis_url,
        &state.config.studio_jobs_queue,
        &job,
    )
    .await
    {
        let failed = TemplateCompletion {
            status: "FAILED".into(),
            error: Some("could not reach the studio queue".into()),
            manifest_path: None,
            alignment: None,
            scale: None,
            unit_shells: vec![],
            playable_fallbacks: vec![],
            bake_input_sha256: None,
            bake_status: None,
        };
        tower_repository::complete_template(pool, tenant_id, tower_id, template_id, &failed)
            .await?;
        refresh_building_manifest(&state, tenant_id, tower_id).await?;
        return Err(error);
    }
    refresh_building_manifest(&state, tenant_id, tower_id).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(UploadAccepted {
            template_id,
            status: "QUEUED",
            floor_start,
            floor_end,
        }),
    ))
}

/// Re-ingests only the template bound to this floor; every other template (and its bake) is untouched.
async fn rebake_floor(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path((tower_id, floor)): Path<(Uuid, i32)>,
) -> AppResult<(StatusCode, Json<UploadAccepted>)> {
    let pool = state.pool()?;
    let template_id = tower_repository::slot_template(pool, tenant_id, tower_id, floor)
        .await?
        .ok_or_else(|| AppError::BadRequest("this floor has no template yet".into()))?;
    let data = tower_repository::load_tower(pool, tenant_id, tower_id).await?;
    let template = data
        .templates
        .iter()
        .find(|t| t.id == template_id)
        .ok_or(AppError::NotFound)?;
    let floors: Vec<i32> = data
        .slots
        .iter()
        .filter(|s| s.template_id == Some(template_id))
        .map(|s| s.floor_number)
        .collect();
    let (floor_start, floor_end) = (
        floors.iter().copied().min().unwrap_or(floor),
        floors.iter().copied().max().unwrap_or(floor),
    );
    let reference = data
        .templates
        .iter()
        .find(|t| t.status == "READY" && t.id != template_id)
        .map(|t| t.id.to_string());
    let processing = TemplateCompletion {
        status: "PROCESSING".into(),
        error: None,
        manifest_path: None,
        alignment: None,
        scale: None,
        unit_shells: template.unit_shells.clone(),
        playable_fallbacks: vec![],
        bake_input_sha256: None,
        bake_status: None,
    }; // fmt: skip
    tower_repository::complete_template(pool, tenant_id, tower_id, template_id, &processing)
        .await?;
    let filename = tower_repository::template_source(pool, tenant_id, template_id).await?;
    let job = FloorIngestJob {
        job_type: FLOOR_INGEST_JOB_TYPE.to_owned(),
        job_id: format!("job-{template_id}-{}", Uuid::new_v4().simple()),
        tenant_id: tenant_id.to_string(),
        tower_id: tower_id.to_string(),
        template_id: template_id.to_string(),
        upload_filename: filename,
        scope: if floor_start == floor_end {
            FloorScope::SingleFloor
        } else {
            FloorScope::TypicalFloorRange
        },
        floor_start,
        floor_end,
        label: Some(template.label.clone()),
        design_vibe: None,
        overall_length_m: None,
        default_floor_height_m: data.tower.default_floor_height_m,
        unit_prefix: data.tower.unit_prefix.clone(),
        reference_template_id: reference,
    };
    enqueue_floor_ingest(
        &state.config.redis_url,
        &state.config.studio_jobs_queue,
        &job,
    )
    .await?;
    refresh_building_manifest(&state, tenant_id, tower_id).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(UploadAccepted {
            template_id,
            status: "QUEUED",
            floor_start,
            floor_end,
        }),
    ))
}

/// Internal callback from the studio; guarded by a shared secret until service-to-service auth exists.
async fn complete_template(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    headers: HeaderMap,
    Path((tower_id, template_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<TemplateCompletion>,
) -> AppResult<StatusCode> {
    require_internal_token(&state, &headers)?;
    tower_repository::complete_template(state.pool()?, tenant_id, tower_id, template_id, &body)
        .await?;
    refresh_building_manifest(&state, tenant_id, tower_id).await?;
    tracing::info!(%tower_id, version = %template_version(template_id), status = %body.status, "template completed");
    Ok(StatusCode::NO_CONTENT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", post(create_tower))
        .route("/:tower_id", get(get_manifest))
        .route("/:tower_id/building-manifest", get(get_manifest))
        .route("/:tower_id/floors/:floor", patch(patch_floor))
        .route("/:tower_id/floors/:floor/rebake", post(rebake_floor))
        .route(
            "/:tower_id/floor-uploads",
            post(upload_floor).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 1024 * 1024)),
        )
        .route(
            "/:tower_id/templates/:template_id/complete",
            post(complete_template),
        )
}
