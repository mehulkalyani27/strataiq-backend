use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProjectLifecycle {
    Draft,
    Staging,
    Published,
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PipelineStage {
    Queued,
    Parsing,
    Reconstructing,
    Baking,
    Compressing,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CoordinateSystem {
    YUpMeters,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spawn {
    pub position: Vec3,
    pub yaw_degrees: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub polygon: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallCollider {
    pub start: [f64; 2],
    pub end: [f64; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PickShell {
    pub id: String,
    pub unit_id: Option<Uuid>,
    pub mesh_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleAssets {
    pub lod0_glb: String,
    pub lod1_glb: String,
    pub lightmap_ktx2: String,
    pub lightmap_png: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleManifest {
    pub version: String,
    pub coordinate_system: CoordinateSystem,
    pub spawn: Spawn,
    pub bounds: Bounds,
    pub rooms: Vec<Room>,
    pub wall_colliders: Vec<WallCollider>,
    pub pick_shells: Vec<PickShell>,
    pub assets: BundleAssets,
}
