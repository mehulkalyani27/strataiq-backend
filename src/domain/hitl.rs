use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::policy::AgentProvider;

/// Binding tiers tried in order: IFC GlobalId, semantic path, then 3D centroid within 5cm.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiAnchorKey {
    pub global_id: Option<String>,
    pub semantic_path: Option<String>,
    pub centroid: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialBinding {
    pub anchor: MultiAnchorKey,
    pub surface_class: String,
    pub preset_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightingRig {
    pub hdri_preset: String,
    pub sun_elevation_deg: f64,
    pub sun_azimuth_deg: f64,
    pub room_light_kelvin: u32,
    pub exposure: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagingAsset {
    pub room_id: String,
    pub asset_id: String,
    pub position_xz: [f64; 2],
    pub rotation_deg: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraWaypoint {
    pub id: String,
    pub label: String,
    pub position_xyz: [f64; 3],
    pub look_at_xyz: [f64; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiDesignAudit {
    pub provider: AgentProvider,
    pub model_id: String,
    pub generated_at_utc: DateTime<Utc>,
    pub guardrail_rejections_count: u32,
    pub human_approved: bool,
}

/// Declarative design layer; never contains geometry or scripts. Mirrors `hitl_override_patch.schema.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HitlOverridePatch {
    pub material_bindings: Vec<MaterialBinding>,
    pub lighting_rig: Option<LightingRig>,
    pub staging_assets: Vec<StagingAsset>,
    pub camera_waypoints: Vec<CameraWaypoint>,
    pub ai_design_audit: Option<AiDesignAudit>,
}

/// Persisted row in `hitl_override_patches`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitlOverridePatchRecord {
    pub id: Uuid,
    pub project_id: Uuid,
    pub base_revision: String,
    pub patch: HitlOverridePatch,
}
