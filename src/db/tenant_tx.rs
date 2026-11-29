use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::error::AppResult;

/// Only way to obtain a tenant-scoped connection; `set_config(..., true)` is transaction-local, so RLS stays PgBouncer-safe.
#[derive(Debug)]
pub struct TenantTx<'a> {
    tx: Transaction<'a, Postgres>,
}

impl<'a> TenantTx<'a> {
    pub async fn begin(pool: &PgPool, tenant_id: Uuid) -> AppResult<TenantTx<'a>> {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT set_config('app.current_tenant_id', $1, true)")
            .bind(tenant_id.to_string())
            .execute(&mut *tx)
            .await?;
        Ok(Self { tx })
    }

    pub fn conn(&mut self) -> &mut Transaction<'a, Postgres> {
        &mut self.tx
    }

    pub async fn commit(self) -> AppResult<()> {
        self.tx.commit().await?;
        Ok(())
    }
}
