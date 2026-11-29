use axum::body::Bytes;
use chrono::Utc;
use uuid::Uuid;

use crate::{
    domain::tower::{
        build_building_manifest, BuildingManifest, BUILDING_BUNDLE_VERSION,
        BUILDING_MANIFEST_FILENAME,
    },
    error::{AppError, AppResult},
    services::tower_repository,
    state::AppState,
};

/// Rebuilds `building_manifest.json` from the database and writes it atomically under the tower's bundle directory.
pub async fn refresh_building_manifest(
    state: &AppState,
    tenant_id: Uuid,
    tower_id: Uuid,
) -> AppResult<BuildingManifest> {
    let data = tower_repository::load_tower(state.pool()?, tenant_id, tower_id).await?;
    let manifest = build_building_manifest(&data.tower, &data.slots, &data.templates, Utc::now());
    let body =
        serde_json::to_vec_pretty(&manifest).map_err(|e| AppError::Internal(e.to_string()))?;
    state
        .storage
        .write_bundle_file(
            tenant_id,
            tower_id,
            BUILDING_BUNDLE_VERSION,
            BUILDING_MANIFEST_FILENAME,
            Bytes::from(body),
        )
        .await?;
    Ok(manifest)
}
