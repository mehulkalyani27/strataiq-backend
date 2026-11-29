use uuid::Uuid;

use crate::{
    db::tenant_tx::TenantTx,
    domain::inventory::{Unit, UnitStatus},
    error::AppResult,
};

#[allow(async_fn_in_trait)]
pub trait UnitRepository {
    async fn list_by_project(tx: &mut TenantTx<'_>, project_id: Uuid) -> AppResult<Vec<Unit>>;

    async fn apply_status_update(
        tx: &mut TenantTx<'_>,
        unit_id: Uuid,
        status: UnitStatus,
        logical_version: i64,
        fencing_token: i64,
    ) -> AppResult<()>;
}
