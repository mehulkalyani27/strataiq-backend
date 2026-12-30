use chrono::{DateTime, Utc};
use sqlx::{types::Json, FromRow, PgPool};
use uuid::Uuid;

use crate::{
    db::tenant_tx::TenantTx,
    domain::tower::{
        assign_unit_codes, slugify, DerivedBuilding, FloorSlotRecord, FloorTemplateRecord,
        TemplateCompletion, Tower, UnitShellSummary, DEFAULT_FLOOR_HEIGHT_M, DEFAULT_UNIT_PREFIX,
        MAX_NAME_CHARS,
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
}

#[derive(FromRow)]
struct TemplateRow {
    id: Uuid,
    label: String,
    status: String,
    bake_status: String,
    error: Option<String>,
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
            error: row.error,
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

#[derive(Debug)]
pub struct NewBuilding<'a> {
    pub tower_id: Uuid,
    pub name: &'a str,
    pub template_id: Uuid,
    pub template_label: &'a str,
    pub source_filename: &'a str,
}

/// One upload is one building: a project, its tower, floor 1 and the template that will fill it, in one transaction.
/// Storeys, heights and the real name are applied later from the studio's completion.
pub async fn create_building(
    pool: &PgPool,
    tenant_id: Uuid,
    new: &NewBuilding<'_>,
) -> AppResult<Tower> {
    let project_id = new.tower_id;
    let slug = format!(
        "{}-{}",
        slugify(new.name),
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
         VALUES ($1, $2, $3, 1, $4, $5)",
    )
    .bind(project_id)
    .bind(tenant_id)
    .bind(new.name)
    .bind(DEFAULT_FLOOR_HEIGHT_M)
    .bind(DEFAULT_UNIT_PREFIX)
    .execute(&mut **tx.conn())
    .await?;
    sqlx::query(
        "INSERT INTO floor_templates (id, tenant_id, tower_id, label, source_filename)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(new.template_id)
    .bind(tenant_id)
    .bind(project_id)
    .bind(new.template_label)
    .bind(new.source_filename)
    .execute(&mut **tx.conn())
    .await?;
    sqlx::query(
        "INSERT INTO floor_slots (id, tenant_id, tower_id, floor_number, label, template_id)
         VALUES (gen_random_uuid(), $1, $2, 1, 'Floor 1', $3)",
    )
    .bind(tenant_id)
    .bind(project_id)
    .bind(new.template_id)
    .execute(&mut **tx.conn())
    .await?;
    tx.commit().await?;
    Ok(Tower {
        id: project_id,
        name: new.name.to_owned(),
        total_floors: 1,
        default_floor_height_m: DEFAULT_FLOOR_HEIGHT_M,
        unit_prefix: DEFAULT_UNIT_PREFIX.to_owned(),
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
        "SELECT id, floor_number, label, floor_height_m, template_id
         FROM floor_slots WHERE tower_id = $1 ORDER BY floor_number",
    )
    .bind(tower_id)
    .fetch_all(&mut **tx.conn())
    .await?;
    let templates: Vec<TemplateRow> = sqlx::query_as(
        "SELECT id, label, status, bake_status, error, manifest_path, unit_shells, created_at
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

pub async fn latest_ready_template(
    pool: &PgPool,
    tenant_id: Uuid,
    slug: &str,
) -> AppResult<(Uuid, Uuid)> {
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let project: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM projects WHERE slug = $1 OR id::text = $1")
            .bind(slug)
            .fetch_optional(&mut **tx.conn())
            .await?;
    let (project_id,) = project.ok_or(AppError::NotFound)?;
    let template: Option<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM floor_templates WHERE tower_id = $1 AND status = 'READY'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(&mut **tx.conn())
    .await?;
    tx.commit().await?;
    let (template_id,) =
        template.ok_or_else(|| AppError::Missing("project has no READY bundle yet".to_owned()))?;
    Ok((project_id, template_id))
}

pub async fn complete_template(
    pool: &PgPool,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
    completion: &TemplateCompletion,
) -> AppResult<()> {
    completion.validate()?;
    let mut tx = TenantTx::begin(pool, tenant_id).await?;
    let updated = sqlx::query(
        "UPDATE floor_templates SET status = $3, error = $4, manifest_path = COALESCE($5, manifest_path),
            bake_input_sha256 = COALESCE($6, bake_input_sha256), scale = $7, unit_shells = $8,
            bake_status = COALESCE($9, bake_status), updated_at = now()
         WHERE id = $2 AND tower_id = $1",
    )
    .bind(tower_id)
    .bind(template_id)
    .bind(&completion.status)
    .bind(&completion.error)
    .bind(&completion.manifest_path)
    .bind(&completion.bake_input_sha256)
    .bind(completion.scale.clone().map(Json))
    .bind(Json(&completion.unit_shells))
    .bind(&completion.bake_status)
    .execute(&mut **tx.conn())
    .await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    if let (true, Some(building)) = (completion.is_ready(), &completion.building) {
        apply_building(&mut tx, tenant_id, tower_id, template_id, building).await?;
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

/// Reshapes the tower to the storeys read from the file: name, floor count, labels and heights.
async fn apply_building(
    tx: &mut TenantTx<'_>,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
    building: &DerivedBuilding,
) -> AppResult<()> {
    let floors = i32::try_from(building.storeys.len())
        .map_err(|_| AppError::BadRequest("too many storeys".to_owned()))?;
    let name = building
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(MAX_NAME_CHARS).collect::<String>());
    sqlx::query(
        "UPDATE towers SET total_floors = $2, name = COALESCE($3, name) WHERE project_id = $1",
    )
    .bind(tower_id)
    .bind(floors)
    .bind(name)
    .execute(&mut **tx.conn())
    .await?;
    for storey in &building.storeys {
        sqlx::query(
            "INSERT INTO floor_slots (id, tenant_id, tower_id, floor_number, label, floor_height_m, template_id)
             VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, $6)
             ON CONFLICT (tower_id, floor_number)
             DO UPDATE SET label = EXCLUDED.label, floor_height_m = EXCLUDED.floor_height_m,
                template_id = EXCLUDED.template_id",
        )
        .bind(tenant_id)
        .bind(tower_id)
        .bind(storey.floor_number)
        .bind(&storey.label)
        .bind(storey.height_m)
        .bind(template_id)
        .execute(&mut **tx.conn())
        .await?;
    }
    sqlx::query(
        "UPDATE floor_slots SET template_id = NULL WHERE tower_id = $1 AND floor_number > $2",
    )
    .bind(tower_id)
    .bind(floors)
    .execute(&mut **tx.conn())
    .await?;
    Ok(())
}

async fn sync_units(
    tx: &mut TenantTx<'_>,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
    shells: &[UnitShellSummary],
) -> AppResult<()> {
    let (prefix,): (String,) =
        sqlx::query_as("SELECT unit_prefix FROM towers WHERE project_id = $1")
            .bind(tower_id)
            .fetch_one(&mut **tx.conn())
            .await?;
    let slots: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT id, floor_number FROM floor_slots WHERE tower_id = $1 AND template_id = $2",
    )
    .bind(tower_id)
    .bind(template_id)
    .fetch_all(&mut **tx.conn())
    .await?;
    for (slot_id, floor) in slots {
        let codes = assign_unit_codes(&prefix, floor, shells);
        let local_ids: Vec<String> = codes.iter().map(|(_, local)| local.clone()).collect();
        for (code, local_id) in codes {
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
            .bind(slot_id)
            .execute(&mut **tx.conn())
            .await?;
        }
        sqlx::query("UPDATE units SET status = 'SUPERSEDED' WHERE floor_slot_id = $1 AND NOT (local_unit_id = ANY($2))")
            .bind(slot_id)
            .bind(&local_ids)
            .execute(&mut **tx.conn())
            .await?;
    }
    Ok(())
}
