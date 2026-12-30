use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    domain::qto::QtoSummary,
    error::{AppError, AppResult},
};

pub const SLAB_THICKNESS_M: f64 = 0.3;
pub const MAX_FLOORS: i32 = 300;
pub const MIN_STOREY_HEIGHT_M: f64 = 2.0;
pub const MAX_STOREY_HEIGHT_M: f64 = 50.0;
pub const DEFAULT_FLOOR_HEIGHT_M: f64 = 3.0;
pub const DEFAULT_UNIT_PREFIX: &str = "A";
pub const MAX_NAME_CHARS: usize = 120;
pub const BUILDING_BUNDLE_VERSION: &str = "building";
pub const BUILDING_MANIFEST_FILENAME: &str = "building_manifest.json";
pub const BUILDING_INGEST_JOB_TYPE: &str = "BUILDING_INGEST";
const MANIFEST_VERSION: &str = "2";
const COMPLETION_STATUSES: [&str; 3] = ["READY", "FAILED", "PROCESSING"];

/// `(z_elevation_m, floor_height_m)` for floors 1..=N. Every floor counts, so a taller floor k only lifts the
/// floors above it.
pub fn compute_elevations(
    total_floors: i32,
    default_height_m: f64,
    overrides: &HashMap<i32, f64>,
) -> Vec<(f64, f64)> {
    let mut z = 0.0;
    (1..=total_floors)
        .map(|floor| {
            let height = overrides.get(&floor).copied().unwrap_or(default_height_m);
            let entry = ((z * 1e6_f64).round() / 1e6, height);
            z += height;
            entry
        })
        .collect()
}

pub fn ceiling_height(floor_height_m: f64) -> f64 {
    ((floor_height_m - SLAB_THICKNESS_M) * 1e6).round() / 1e6
}

pub fn unit_code(prefix: &str, floor_number: i32, unit_index: usize) -> String {
    format!("{prefix}-{floor_number}{unit_index:02}")
}

/// The building's name before the studio has read the file: the uploaded file's stem.
pub fn name_from_filename(original: &str) -> String {
    let stem = original.rsplit_once('.').map_or(original, |(stem, _)| stem);
    let cleaned: String = stem
        .chars()
        .map(|c| if c == '_' || c == '-' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let name: String = cleaned.chars().take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        "Building".to_owned()
    } else {
        name
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnitShellSummary {
    pub local_id: String,
    pub name: String,
    pub centroid: [f64; 2],
    pub area_sqm: f64,
    pub floor_number: i32,
}

/// Unit codes for one floor: only the shells on that floor, numbered in order (`A-101`, `A-102`, ...).
pub fn assign_unit_codes(
    prefix: &str,
    floor_number: i32,
    shells: &[UnitShellSummary],
) -> Vec<(String, String)> {
    shells
        .iter()
        .filter(|shell| shell.floor_number == floor_number)
        .enumerate()
        .map(|(index, shell)| {
            (
                unit_code(prefix, floor_number, index + 1),
                shell.local_id.clone(),
            )
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tower {
    pub id: Uuid,
    pub name: String,
    pub total_floors: i32,
    pub default_floor_height_m: f64,
    pub unit_prefix: String,
}

#[derive(Debug, Clone)]
pub struct FloorSlotRecord {
    pub id: Uuid,
    pub floor_number: i32,
    pub label: String,
    pub floor_height_m: Option<f64>,
    pub template_id: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct FloorTemplateRecord {
    pub id: Uuid,
    pub label: String,
    pub status: String,
    pub bake_status: String,
    pub error: Option<String>,
    pub manifest_path: Option<String>,
    pub unit_shells: Vec<UnitShellSummary>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestUnit {
    pub unit_code: String,
    pub local_unit_id: String,
    pub pick_shell_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestSlot {
    pub floor_number: i32,
    pub label: String,
    pub status: String,
    pub template_id: Option<String>,
    pub z_elevation_m: f64,
    pub floor_height_m: f64,
    pub ceiling_height_m: f64,
    pub units: Vec<ManifestUnit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestTemplate {
    pub id: String,
    pub version: String,
    pub label: String,
    pub status: String,
    pub bake_status: String,
    #[serde(default)]
    pub error: Option<String>,
    pub manifest_path: Option<String>,
    pub floors: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qto: Option<QtoSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildingManifest {
    pub version: String,
    pub coordinate_system: String,
    pub generated_at_utc: String,
    pub tower: Tower,
    pub total_height_m: f64,
    pub templates: Vec<ManifestTemplate>,
    pub slots: Vec<ManifestSlot>,
}

pub fn template_version(template_id: Uuid) -> String {
    format!("tpl_{template_id}")
}

fn slot_status(template: Option<&FloorTemplateRecord>) -> &'static str {
    match template.map(|t| t.status.as_str()) {
        None => "EMPTY",
        Some("READY") => "READY",
        Some("FAILED") => "FAILED",
        Some(_) => "PROCESSING",
    }
}

/// Pure assembly of the building manifest; elevations are derived here and never stored.
pub fn build_building_manifest(
    tower: &Tower,
    slots: &[FloorSlotRecord],
    templates: &[FloorTemplateRecord],
    generated_at: DateTime<Utc>,
) -> BuildingManifest {
    let overrides: HashMap<i32, f64> = slots
        .iter()
        .filter_map(|s| s.floor_height_m.map(|h| (s.floor_number, h)))
        .collect();
    let levels = compute_elevations(tower.total_floors, tower.default_floor_height_m, &overrides);
    let by_id: HashMap<Uuid, &FloorTemplateRecord> = templates.iter().map(|t| (t.id, t)).collect();
    let by_floor: BTreeMap<i32, &FloorSlotRecord> =
        slots.iter().map(|s| (s.floor_number, s)).collect();

    let manifest_slots: Vec<ManifestSlot> = levels
        .iter()
        .zip(1..)
        .map(|(&(z, height), floor)| {
            let slot = by_floor.get(&floor).copied();
            let template = slot
                .and_then(|s| s.template_id)
                .and_then(|id| by_id.get(&id).copied());
            let units = template
                .map(|t| {
                    assign_unit_codes(&tower.unit_prefix, floor, &t.unit_shells)
                        .into_iter()
                        .map(|(code, local)| ManifestUnit {
                            unit_code: code,
                            pick_shell_id: local.clone(),
                            local_unit_id: local,
                        })
                        .collect()
                })
                .unwrap_or_default();
            ManifestSlot {
                floor_number: floor,
                label: slot.map_or_else(|| format!("Floor {floor}"), |s| s.label.clone()),
                status: slot_status(template).to_owned(),
                template_id: template.map(|t| t.id.to_string()),
                z_elevation_m: z,
                floor_height_m: height,
                ceiling_height_m: ceiling_height(height),
                units,
            }
        })
        .collect();

    let mut manifest_templates: Vec<ManifestTemplate> = templates
        .iter()
        .map(|t| ManifestTemplate {
            id: t.id.to_string(),
            version: template_version(t.id),
            label: t.label.clone(),
            status: t.status.clone(),
            bake_status: t.bake_status.clone(),
            error: t.error.clone(),
            manifest_path: t.manifest_path.clone(),
            floors: slots
                .iter()
                .filter(|s| s.template_id == Some(t.id))
                .map(|s| s.floor_number)
                .collect(),
            qto: None,
        })
        .filter(|t| !t.floors.is_empty())
        .collect();
    manifest_templates.sort_by(|a, b| a.floors.first().cmp(&b.floors.first()));

    let total_height = levels
        .last()
        .map_or(0.0, |(z, h)| ((z + h) * 1e6).round() / 1e6);
    BuildingManifest {
        version: MANIFEST_VERSION.to_owned(),
        coordinate_system: "Y_UP_METERS".to_owned(),
        generated_at_utc: generated_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        tower: tower.clone(),
        total_height_m: total_height,
        templates: manifest_templates,
        slots: manifest_slots,
    }
}

/// Message pushed to the studio queue; field names match `strataiq-studio`'s `BuildingIngestJob`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildingIngestJob {
    pub job_type: String,
    pub job_id: String,
    pub tenant_id: String,
    pub tower_id: String,
    pub template_id: String,
    pub upload_filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DerivedStorey {
    pub floor_number: i32,
    pub label: String,
    pub elevation_m: f64,
    pub height_m: f64,
}

/// Building, storey and unit metadata the studio read from the uploaded file itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DerivedBuilding {
    #[serde(default)]
    pub name: Option<String>,
    pub source_format: String,
    pub schema_version: String,
    pub storeys: Vec<DerivedStorey>,
}

/// Studio -> backend completion payload; field names match `strataiq-studio`'s `TemplateCompletion`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateCompletion {
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub manifest_path: Option<String>,
    #[serde(default)]
    pub scale: Option<serde_json::Value>,
    #[serde(default)]
    pub unit_shells: Vec<UnitShellSummary>,
    #[serde(default)]
    pub bake_input_sha256: Option<String>,
    #[serde(default)]
    pub bake_status: Option<String>,
    #[serde(default)]
    pub building: Option<DerivedBuilding>,
}

impl TemplateCompletion {
    pub fn failed(error: impl Into<String>) -> Self {
        Self {
            status: "FAILED".to_owned(),
            error: Some(error.into()),
            manifest_path: None,
            scale: None,
            unit_shells: vec![],
            bake_input_sha256: None,
            bake_status: None,
            building: None,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.status == "READY"
    }

    /// A READY completion must describe floors 1..=N with sane heights and units on those floors.
    pub fn validate(&self) -> AppResult<()> {
        if !COMPLETION_STATUSES.contains(&self.status.as_str()) {
            return Err(AppError::BadRequest(format!(
                "unsupported status: {}",
                self.status
            )));
        }
        if !self.is_ready() {
            return Ok(());
        }
        let bad = |message: String| Err(AppError::BadRequest(message));
        let Some(building) = &self.building else {
            return bad("a READY completion must carry the derived building".to_owned());
        };
        if self.manifest_path.is_none() {
            return bad("a READY completion must carry manifest_path".to_owned());
        }
        let floors = building.storeys.len();
        if floors == 0 || floors > MAX_FLOORS as usize {
            return bad(format!("a building needs 1 to {MAX_FLOORS} storeys"));
        }
        for (expected, storey) in (1..).zip(&building.storeys) {
            if storey.floor_number != expected {
                return bad(format!(
                    "storeys must be numbered 1..{floors} in order; got floor {} at position {expected}",
                    storey.floor_number
                ));
            }
            if !(MIN_STOREY_HEIGHT_M..=MAX_STOREY_HEIGHT_M).contains(&storey.height_m) {
                return bad(format!(
                    "storey '{}' is {} m tall; storeys must be {MIN_STOREY_HEIGHT_M}-{MAX_STOREY_HEIGHT_M} m",
                    storey.label, storey.height_m
                ));
            }
        }
        if let Some(shell) = self
            .unit_shells
            .iter()
            .find(|s| !(1..=floors as i32).contains(&s.floor_number))
        {
            return bad(format!(
                "unit {} is on floor {}, which the building does not have",
                shell.local_id, shell.floor_number
            ));
        }
        Ok(())
    }
}

pub fn slugify(name: &str) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        "tower".to_owned()
    } else {
        slug
    }
}
