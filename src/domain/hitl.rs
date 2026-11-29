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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_step_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightingRig {
    pub hdri_preset: String,
    pub sun_elevation_deg: f64,
    pub sun_azimuth_deg: f64,
    pub room_light_kelvin: u32,
    pub exposure: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_step_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagingAsset {
    pub room_id: String,
    pub asset_id: String,
    pub position_xz: [f64; 2],
    pub rotation_deg: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_step_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraWaypoint {
    pub id: String,
    pub label: String,
    pub position_xyz: [f64; 3],
    pub look_at_xyz: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_step_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersonaAuditSummary {
    pub persona_id: String,
    pub sdk_calls_count: u32,
    pub guardrail_rejections_count: u32,
    pub duration_ms: u64,
    pub score: Option<f64>,
    pub summary: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiDesignAudit {
    pub provider: AgentProvider,
    pub model_id: String,
    pub generated_at_utc: DateTime<Utc>,
    pub guardrail_rejections_count: u32,
    pub human_approved: bool,
    #[serde(default = "default_true")]
    pub code_mode_enabled: bool,
    #[serde(default)]
    pub lineage_id: Option<String>,
    #[serde(default)]
    pub lineage_sha256: Option<String>,
    #[serde(default)]
    pub mlflow_run_id: Option<String>,
    #[serde(default)]
    pub mlflow_experiment_id: Option<String>,
    #[serde(default)]
    pub critic_score: Option<f64>,
    #[serde(default)]
    pub persona_summaries: Vec<PersonaAuditSummary>,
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

fn default_approved() -> bool {
    true
}

/// Body of `POST /api/v1/projects/{slug}/hitl-feedback`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitlFeedbackRequest {
    pub ai_generated_patch: HitlOverridePatch,
    pub human_approved_patch: HitlOverridePatch,
    pub operator_id: Option<String>,
    #[serde(default = "default_approved")]
    pub approved: bool,
    #[serde(default)]
    pub project_id: Option<Uuid>,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub bundle_version: Option<String>,
}

/// Message pushed to the studio's feedback queue; field names match `strataiq-studio`'s `HitlFeedbackMessage`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitlFeedbackMessage {
    pub tenant_id: String,
    pub project_id: Option<String>,
    pub job_id: Option<String>,
    pub bundle_version: Option<String>,
    pub approved: bool,
    pub operator_id: Option<String>,
    pub ai_generated_patch: HitlOverridePatch,
    pub human_approved_patch: HitlOverridePatch,
}

impl HitlFeedbackMessage {
    pub fn new(tenant_id: Uuid, request: HitlFeedbackRequest) -> Self {
        Self {
            tenant_id: tenant_id.to_string(),
            project_id: request.project_id.map(|id| id.to_string()),
            job_id: request.job_id,
            bundle_version: request.bundle_version,
            approved: request.approved,
            operator_id: request.operator_id,
            ai_generated_patch: request.ai_generated_patch,
            human_approved_patch: request.human_approved_patch,
        }
    }
}
