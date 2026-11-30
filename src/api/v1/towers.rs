use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use uuid::Uuid;

use crate::{
    api::v1::extractors::TenantId,
    domain::tower::{template_version, BuildingManifest, TemplateCompletion},
    error::{AppError, AppResult},
    services::{manifest::refresh_building_manifest, tower_repository},
    state::AppState,
};

const INTERNAL_TOKEN_HEADER: &str = "x-internal-token";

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

async fn get_manifest(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    Path(tower_id): Path<Uuid>,
) -> AppResult<Json<BuildingManifest>> {
    Ok(Json(
        refresh_building_manifest(&state, tenant_id, tower_id).await?,
    ))
}

/// Internal callback from the studio; guarded by a shared secret until service-to-service auth exists.
/// An invalid READY payload is recorded as FAILED with the reason, so the portal never waits forever.
async fn complete_template(
    State(state): State<AppState>,
    TenantId(tenant_id): TenantId,
    headers: HeaderMap,
    Path((tower_id, template_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<TemplateCompletion>,
) -> AppResult<StatusCode> {
    require_internal_token(&state, &headers)?;
    let pool = state.pool()?;
    if let Err(invalid) = body.validate() {
        let failed =
            TemplateCompletion::failed(format!("the studio reported an invalid result: {invalid}"));
        tower_repository::complete_template(pool, tenant_id, tower_id, template_id, &failed)
            .await?;
        refresh_building_manifest(&state, tenant_id, tower_id).await?;
        return Err(invalid);
    }
    tower_repository::complete_template(pool, tenant_id, tower_id, template_id, &body).await?;
    refresh_building_manifest(&state, tenant_id, tower_id).await?;
    tracing::info!(%tower_id, version = %template_version(template_id), status = %body.status, "template completed");
    Ok(StatusCode::NO_CONTENT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/:tower_id", get(get_manifest))
        .route("/:tower_id/building-manifest", get(get_manifest))
        .route(
            "/:tower_id/templates/:template_id/complete",
            post(complete_template),
        )
}
