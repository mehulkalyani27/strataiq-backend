use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

pub const SLAB_THICKNESS_M: f64 = 0.3;
pub const MAX_FLOORS: i32 = 300;
pub const MIN_FLOOR_HEIGHT_M: f64 = 2.0;
pub const MAX_FLOOR_HEIGHT_M: f64 = 12.0;
pub const BUILDING_BUNDLE_VERSION: &str = "building";
pub const BUILDING_MANIFEST_FILENAME: &str = "building_manifest.json";
pub const FLOOR_INGEST_JOB_TYPE: &str = "FLOOR_TEMPLATE_INGEST";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FloorScope {
    #[serde(rename = "SINGLE_FLOOR")]
    SingleFloor,
    #[serde(rename = "TYPICAL_FLOOR_RANGE")]
    TypicalFloorRange,
    #[serde(rename = "FULL_BUILDING_3D")]
    FullBuilding3d,
}

impl FloorScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SingleFloor => "SINGLE_FLOOR",
            Self::TypicalFloorRange => "TYPICAL_FLOOR_RANGE",
            Self::FullBuilding3d => "FULL_BUILDING_3D",
        }
    }

    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw {
            "SINGLE_FLOOR" => Ok(Self::SingleFloor),
            "TYPICAL_FLOOR_RANGE" => Ok(Self::TypicalFloorRange),
            "FULL_BUILDING_3D" => Ok(Self::FullBuilding3d),
            other => Err(AppError::BadRequest(format!("unknown scope: {other}"))),
        }
    }
}

/// Inclusive floor range for a scope; floors are 1-based with floor 1 at ground level.
pub fn validate_floor_range(
    scope: FloorScope,
    start: i32,
    end: Option<i32>,
    total_floors: i32,
) -> AppResult<(i32, i32)> {
    let end = match scope {
        FloorScope::SingleFloor => end.unwrap_or(start),
        FloorScope::TypicalFloorRange => end.ok_or_else(|| {
            AppError::BadRequest("floor_end is required for a floor range".into())
        })?,
        FloorScope::FullBuilding3d => end.unwrap_or(total_floors),
    };
    let in_range = |floor: i32| (1..=total_floors).contains(&floor);
    if !in_range(start) || !in_range(end) || end < start {
        return Err(AppError::BadRequest(format!(
            "floors must satisfy 1 <= start <= end <= {total_floors}"
        )));
    }
    if scope == FloorScope::SingleFloor && end != start {
        return Err(AppError::BadRequest(
            "a single-floor upload targets exactly one floor".into(),
        ));
    }
    Ok((start, end))
}

pub fn validate_floor_height(height_m: f64) -> AppResult<f64> {
    if (MIN_FLOOR_HEIGHT_M..=MAX_FLOOR_HEIGHT_M).contains(&height_m) {
        Ok(height_m)
    } else {
        Err(AppError::BadRequest(format!(
            "floor height must be between {MIN_FLOOR_HEIGHT_M} and {MAX_FLOOR_HEIGHT_M} m"
        )))
    }
}

/// `(z_elevation_m, floor_height_m)` for floors 1..=N. Every floor counts whether or not it has been uploaded,
/// so uploading out of order never moves anything and editing floor k only shifts the floors above it.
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnitShellSummary {
    pub local_id: String,
    pub name: String,
    pub centroid: [f64; 2],
    pub area_sqm: f64,
}

/// Unit codes for one floor instance of a template; geometry is shared, only the codes differ per floor.
pub fn assign_unit_codes(
    prefix: &str,
    floor_number: i32,
    shells: &[UnitShellSummary],
    overrides: &HashMap<String, String>,
) -> Vec<(String, String)> {
    shells
        .iter()
        .enumerate()
        .map(|(index, shell)| {
            let code = overrides
                .get(&shell.local_id)
                .cloned()
                .unwrap_or_else(|| unit_code(prefix, floor_number, index + 1));
            (code, shell.local_id.clone())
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
    pub unit_prefix: Option<String>,
    pub unit_code_overrides: HashMap<String, String>,
    pub alignment_offset: [f64; 2],
    pub alignment_source: String,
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
    pub alignment_offset_xy: [f64; 2],
    pub alignment_source: String,
    pub unit_prefix: String,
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

/// Pure assembly of the tower manifest; elevations are derived here and never stored.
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

    let manifest_slots: Vec<ManifestSlot> = (1..=tower.total_floors)
        .map(|floor| {
            let (z, height) = levels[(floor - 1) as usize];
            let slot = by_floor.get(&floor).copied();
            let template = slot
                .and_then(|s| s.template_id)
                .and_then(|id| by_id.get(&id).copied());
            let prefix = slot
                .and_then(|s| s.unit_prefix.clone())
                .unwrap_or_else(|| tower.unit_prefix.clone());
            let units = template
                .map(|t| {
                    let no_overrides = HashMap::new();
                    let overrides = slot.map_or(&no_overrides, |s| &s.unit_code_overrides);
                    assign_unit_codes(&prefix, floor, &t.unit_shells, overrides)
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
                alignment_offset_xy: slot.map_or([0.0, 0.0], |s| s.alignment_offset),
                alignment_source: slot
                    .map_or_else(|| "AUTO".to_owned(), |s| s.alignment_source.clone()),
                unit_prefix: prefix,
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
        })
        .filter(|t| !t.floors.is_empty())
        .collect();
    manifest_templates.sort_by(|a, b| a.floors.first().cmp(&b.floors.first()));

    let total_height = levels
        .last()
        .map_or(0.0, |(z, h)| ((z + h) * 1e6).round() / 1e6);
    BuildingManifest {
        version: "1".to_owned(),
        coordinate_system: "Y_UP_METERS".to_owned(),
        generated_at_utc: generated_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        tower: tower.clone(),
        total_height_m: total_height,
        templates: manifest_templates,
        slots: manifest_slots,
    }
}

/// Message pushed to the studio queue; field names match `strataiq-studio`'s `FloorIngestJob`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloorIngestJob {
    pub job_type: String,
    pub job_id: String,
    pub tenant_id: String,
    pub tower_id: String,
    pub template_id: String,
    pub upload_filename: String,
    pub scope: FloorScope,
    pub floor_start: i32,
    pub floor_end: i32,
    pub label: Option<String>,
    pub design_vibe: Option<String>,
    pub overall_length_m: Option<f64>,
    pub default_floor_height_m: f64,
    pub unit_prefix: String,
    pub reference_template_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlignmentResult {
    pub offset_xy: [f64; 2],
    pub method: String,
    pub confidence: f64,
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
    pub alignment: Option<AlignmentResult>,
    #[serde(default)]
    pub scale: Option<serde_json::Value>,
    #[serde(default)]
    pub unit_shells: Vec<UnitShellSummary>,
    #[serde(default)]
    pub bake_input_sha256: Option<String>,
    #[serde(default)]
    pub bake_status: Option<String>,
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
