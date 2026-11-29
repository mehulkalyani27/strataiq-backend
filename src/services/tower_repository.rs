use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{types::Json, FromRow, PgPool};
use uuid::Uuid;

use crate::{
    db::tenant_tx::TenantTx,
    domain::tower::{
        assign_unit_codes, slugify, FloorScope, FloorSlotRecord, FloorTemplateRecord,
        TemplateCompletion, Tower, UnitShellSummary,
    },
    error::{AppError, AppResult},
};

#[derive(FromRow)]
struct TowerRow {
    project_id: Uuid,
    name: String,
    total_floors: i32,
    default_floor_height_m: f64,
    unit_prefix: String,
}

#[derive(FromRow)]
struct SlotRow {
    id: Uuid,
    floor_number: i32,
    label: String,
    floor_height_m: Option<f64>,
    template_id: Option<Uuid>,
    unit_prefix: Option<String>,
    unit_code_overrides: Json<HashMap<String, String>>,
    alignment_offset_x: f64,
    alignment_offset_y: f64,
    alignment_source: String,
}

#[derive(FromRow)]
struct TemplateRow {
    id: Uuid,
    label: String,
    status: String,
    bake_status: String,
    manifest_path: Option<String>,
    unit_shells: Json<Vec<UnitShellSummary>>,
    created_at: DateTime<Utc>,
}

impl From<TowerRow> for Tower {
    fn from(row: TowerRow) -> Self {
        Self {
            id: row.project_id,
            name: row.name,
            total_floors: row.total_floors,
            default_floor_height_m: row.default_floor_height_m,
            unit_prefix: row.unit_prefix,
        }
    }
}

impl From<SlotRow> for FloorSlotRecord {
    fn from(row: SlotRow) -> Self {
        Self {
            id: row.id,
            floor_number: row.floor_number,
            label: row.label,
            floor_height_m: row.floor_height_m,
            template_id: row.template_id,
            unit_prefix: row.unit_prefix,
            unit_code_overrides: row.unit_code_overrides.0,
            alignment_offset: [row.alignment_offset_x, row.alignment_offset_y],
            alignment_source: row.alignment_source,
        }
    }
}

impl From<TemplateRow> for FloorTemplateRecord {
    fn from(row: TemplateRow) -> Self {
        Self {
            id: row.id,
            label: row.label,
            status: row.status,
            bake_status: row.bake_status,
            manifest_path: row.manifest_path,
            unit_shells: row.unit_shells.0,
            created_at: row.created_at,
        }
    }
}

#[derive(Debug)]
pub struct TowerData {
    pub tower: Tower,
    pub slots: Vec<FloorSlotRecord>,
    pub templates: Vec<FloorTemplateRecord>,
}

#[derive(Debug, Default)]
pub struct SlotUpdate {
    pub label: Option<String>,
    pub floor_height_m: Option<f64>,
    pub reset_floor_height: bool,
    pub unit_prefix: Option<String>,
    pub unit_code_overrides: Option<HashMap<String, String>>,
    pub alignment_offset_xy: Option<[f64; 2]>,
    pub reset_alignment: bool,
}

#[derive(Debug)]
pub struct NewTemplate {
    pub id: Uuid,
    pub label: String,
    pub scope: FloorScope,
    pub source_filename: String,
    pub design_vibe: Option<String>,
    pub overall_length_m: Option<f64>,
    pub floors: (i32, i32),
    /// Names the slot itself when a single floor was uploaded with an explicit label.
    pub slot_label: Option<String>,
}

pub async fn create_tower(
    pool: &PgPool,
    tenant_id: Uuid,
    name: &str,
    total_floors: i32,
    default_floor_height_m: f64,
    unit_prefix: &str,
) -> AppResult<Tower> {
    let project_id = Uuid::new_v4();
    let slug = format!(
        "{}-{}",
        slugify(name),
        &project_id.simple().to_string()[..8]
    );
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    sqlx::query("INSERT INTO projects (id, tenant_id, slug) VALUES ($1, $2, $3)")
        .bind(project_id)
        .bind(tenant_id)
        .bind(&slug)
        .execute(&mut **tx.conn())
        .await?;
    sqlx::query(
        "INSERT INTO towers (project_id, tenant_id, name, total_floors, default_floor_height_m, unit_prefix)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(project_id)
    .bind(tenant_id)
    .bind(name)
    .bind(total_floors)
    .bind(default_floor_height_m)
    .bind(unit_prefix)
    .execute(&mut **tx.conn())
    .await?;
    sqlx::query(
        "INSERT INTO floor_slots (id, tenant_id, tower_id, floor_number, label)
         SELECT gen_random_uuid(), $1, $2, n, CASE WHEN n = 1 THEN 'Ground' ELSE 'Floor ' || n END
         FROM generate_series(1, $3) AS n",
    )
    .bind(tenant_id)
    .bind(project_id)
    .bind(total_floors)
    .execute(&mut **tx.conn())
    .await?;
    tx.commit().await?;
    Ok(Tower {
        id: project_id,
        name: name.to_owned(),
        total_floors,
        default_floor_height_m,
        unit_prefix: unit_prefix.to_owned(),
    })
}

pub async fn load_tower(pool: &PgPool, tenant_id: Uuid, tower_id: Uuid) -> AppResult<TowerData> {
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let tower: TowerRow = sqlx::query_as(
        "SELECT project_id, name, total_floors, default_floor_height_m, unit_prefix FROM towers WHERE project_id = $1",
    )
    .bind(tower_id)
    .fetch_one(&mut **tx.conn())
    .await?;
    let slots: Vec<SlotRow> = sqlx::query_as(
        "SELECT id, floor_number, label, floor_height_m, template_id, unit_prefix, unit_code_overrides,
                alignment_offset_x, alignment_offset_y, alignment_source
         FROM floor_slots WHERE tower_id = $1 ORDER BY floor_number",
    )
    .bind(tower_id)
    .fetch_all(&mut **tx.conn())
    .await?;
    let templates: Vec<TemplateRow> = sqlx::query_as(
        "SELECT id, label, status, bake_status, manifest_path, unit_shells, created_at
         FROM floor_templates WHERE tower_id = $1 ORDER BY created_at",
    )
    .bind(tower_id)
    .fetch_all(&mut **tx.conn())
    .await?;
    tx.commit().await?;
    Ok(TowerData {
        tower: tower.into(),
        slots: slots.into_iter().map(Into::into).collect(),
        templates: templates.into_iter().map(Into::into).collect(),
    })
}

pub async fn update_slot(
    pool: &PgPool,
    tenant_id: Uuid,
    tower_id: Uuid,
    floor: i32,
    update: SlotUpdate,
) -> AppResult<()> {
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let exists: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM floor_slots WHERE tower_id = $1 AND floor_number = $2")
            .bind(tower_id)
            .bind(floor)
            .fetch_optional(&mut **tx.conn())
            .await?;
    if exists.is_none() {
        return Err(AppError::NotFound);
    }
    sqlx::query(
        "UPDATE floor_slots SET
            label = COALESCE($3, label),
            floor_height_m = CASE WHEN $5 THEN NULL ELSE COALESCE($4, floor_height_m) END,
            unit_prefix = COALESCE($6, unit_prefix),
            unit_code_overrides = COALESCE($7, unit_code_overrides)
         WHERE tower_id = $1 AND floor_number = $2",
    )
    .bind(tower_id)
    .bind(floor)
    .bind(update.label)
    .bind(update.floor_height_m)
    .bind(update.reset_floor_height)
    .bind(update.unit_prefix)
    .bind(update.unit_code_overrides.map(Json))
    .execute(&mut **tx.conn())
    .await?;
    if let Some([x, y]) = update.alignment_offset_xy {
        sqlx::query(
            "UPDATE floor_slots SET alignment_offset_x = $3, alignment_offset_y = $4, alignment_source = 'MANUAL'
             WHERE tower_id = $1 AND floor_number = $2",
        )
        .bind(tower_id)
        .bind(floor)
        .bind(x)
        .bind(y)
        .execute(&mut **tx.conn())
        .await?;
    } else if update.reset_alignment {
        sqlx::query(
            "UPDATE floor_slots s SET alignment_source = 'AUTO',
                alignment_offset_x = COALESCE(t.alignment_x, 0), alignment_offset_y = COALESCE(t.alignment_y, 0)
             FROM floor_slots own LEFT JOIN floor_templates t ON t.id = own.template_id
             WHERE s.id = own.id AND s.tower_id = $1 AND s.floor_number = $2",
        )
        .bind(tower_id)
        .bind(floor)
        .execute(&mut **tx.conn())
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Creates a template and rebinds only the slots in its floor range; every other slot keeps its template untouched.
/// Returns the tower's reference template (the alignment anchor), if one is already READY.
pub async fn create_and_bind_template(
    pool: &PgPool,
    tenant_id: Uuid,
    tower_id: Uuid,
    new: &NewTemplate,
) -> AppResult<Option<Uuid>> {
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    sqlx::query(
        "INSERT INTO floor_templates (id, tenant_id, tower_id, label, scope, source_filename, design_vibe, overall_length_m)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(new.id)
    .bind(tenant_id)
    .bind(tower_id)
    .bind(&new.label)
    .bind(new.scope.as_str())
    .bind(&new.source_filename)
    .bind(&new.design_vibe)
    .bind(new.overall_length_m)
    .execute(&mut **tx.conn())
    .await?;
    sqlx::query(
        "UPDATE floor_slots SET template_id = $3, label = COALESCE($5, label),
            alignment_offset_x = CASE WHEN alignment_source = 'AUTO' THEN 0 ELSE alignment_offset_x END,
            alignment_offset_y = CASE WHEN alignment_source = 'AUTO' THEN 0 ELSE alignment_offset_y END
         WHERE tower_id = $1 AND floor_number BETWEEN $2 AND $4",
    )
    .bind(tower_id)
    .bind(new.floors.0)
    .bind(new.id)
    .bind(new.floors.1)
    .bind(&new.slot_label)
    .execute(&mut **tx.conn())
    .await?;
    let reference: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM floor_templates WHERE tower_id = $1 AND status = 'READY' AND id <> $2
         ORDER BY (alignment_method = 'REFERENCE') DESC, created_at LIMIT 1",
    )
    .bind(tower_id)
    .bind(new.id)
    .fetch_optional(&mut **tx.conn())
    .await?;
    tx.commit().await?;
    Ok(reference.map(|r| r.0))
}

pub async fn slot_template(
    pool: &PgPool,
    tenant_id: Uuid,
    tower_id: Uuid,
    floor: i32,
) -> AppResult<Option<Uuid>> {
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let row: Option<(Option<Uuid>,)> = sqlx::query_as(
        "SELECT template_id FROM floor_slots WHERE tower_id = $1 AND floor_number = $2",
    )
    .bind(tower_id)
    .bind(floor)
    .fetch_optional(&mut **tx.conn())
    .await?;
    tx.commit().await?;
    row.map(|r| r.0).ok_or(AppError::NotFound)
}

pub async fn complete_template(
    pool: &PgPool,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
    completion: &TemplateCompletion,
) -> AppResult<()> {
    let ready = completion.status == "READY";
    if !ready && completion.status != "FAILED" && completion.status != "PROCESSING" {
        return Err(AppError::BadRequest(format!(
            "unsupported status: {}",
            completion.status
        )));
    }
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let (ax, ay, method, confidence) =
        completion
            .alignment
            .as_ref()
            .map_or((0.0, 0.0, None, None), |a| {
                (
                    a.offset_xy[0],
                    a.offset_xy[1],
                    Some(a.method.clone()),
                    Some(a.confidence),
                )
            });
    let updated = sqlx::query(
        "UPDATE floor_templates SET status = $3, error = $4, manifest_path = COALESCE($5, manifest_path),
            bake_input_sha256 = COALESCE($6, bake_input_sha256), alignment_x = $7, alignment_y = $8,
            alignment_method = $9, alignment_confidence = $10, scale = $11, playable_fallbacks = $12,
            unit_shells = $13, bake_status = COALESCE($14, bake_status), updated_at = now()
         WHERE id = $2 AND tower_id = $1",
    )
    .bind(tower_id)
    .bind(template_id)
    .bind(&completion.status)
    .bind(&completion.error)
    .bind(&completion.manifest_path)
    .bind(&completion.bake_input_sha256)
    .bind(ax)
    .bind(ay)
    .bind(method)
    .bind(confidence)
    .bind(completion.scale.clone().map(Json))
    .bind(Json(&completion.playable_fallbacks))
    .bind(Json(&completion.unit_shells))
    .bind(&completion.bake_status)
    .execute(&mut **tx.conn())
    .await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    if ready {
        sqlx::query(
            "UPDATE floor_slots SET alignment_offset_x = $3, alignment_offset_y = $4
             WHERE tower_id = $1 AND template_id = $2 AND alignment_source = 'AUTO'",
        )
        .bind(tower_id)
        .bind(template_id)
        .bind(ax)
        .bind(ay)
        .execute(&mut **tx.conn())
        .await?;
        sync_units(
            &mut tx,
            tenant_id,
            tower_id,
            template_id,
            &completion.unit_shells,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn sync_units(
    tx: &mut TenantTx<'_>,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
    shells: &[UnitShellSummary],
) -> AppResult<()> {
    let (default_prefix,): (String,) =
        sqlx::query_as("SELECT unit_prefix FROM towers WHERE project_id = $1")
            .bind(tower_id)
            .fetch_one(&mut **tx.conn())
            .await?;
    let slots: Vec<SlotRow> = sqlx::query_as(
        "SELECT id, floor_number, label, floor_height_m, template_id, unit_prefix, unit_code_overrides,
                alignment_offset_x, alignment_offset_y, alignment_source
         FROM floor_slots WHERE tower_id = $1 AND template_id = $2",
    )
    .bind(tower_id)
    .bind(template_id)
    .fetch_all(&mut **tx.conn())
    .await?;
    let shell_ids: Vec<String> = shells.iter().map(|s| s.local_id.clone()).collect();
    for slot in slots {
        let prefix = slot
            .unit_prefix
            .clone()
            .unwrap_or_else(|| default_prefix.clone());
        for (code, local_id) in assign_unit_codes(
            &prefix,
            slot.floor_number,
            shells,
            &slot.unit_code_overrides.0,
        ) {
            sqlx::query(
                "INSERT INTO units (id, tenant_id, project_id, external_ref, pick_shell_id, floor_slot_id, local_unit_id)
                 VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, $4)
                 ON CONFLICT (floor_slot_id, local_unit_id) WHERE floor_slot_id IS NOT NULL
                 DO UPDATE SET external_ref = EXCLUDED.external_ref, pick_shell_id = EXCLUDED.pick_shell_id,
                    status = CASE WHEN units.status = 'SUPERSEDED' THEN 'AVAILABLE' ELSE units.status END",
            )
            .bind(tenant_id)
            .bind(tower_id)
            .bind(code)
            .bind(local_id)
            .bind(slot.id)
            .execute(&mut **tx.conn())
            .await?;
        }
        sqlx::query("UPDATE units SET status = 'SUPERSEDED' WHERE floor_slot_id = $1 AND NOT (local_unit_id = ANY($2))")
            .bind(slot.id)
            .bind(&shell_ids)
            .execute(&mut **tx.conn())
            .await?;
    }
    Ok(())
}

pub async fn template_source(
    pool: &PgPool,
    tenant_id: Uuid,
    template_id: Uuid,
) -> AppResult<String> {
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let row: (String,) =
        sqlx::query_as("SELECT source_filename FROM floor_templates WHERE id = $1")
            .bind(template_id)
            .fetch_one(&mut **tx.conn())
            .await?;
    tx.commit().await?;
    Ok(row.0)
}
