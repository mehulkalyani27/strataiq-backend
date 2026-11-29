use uuid::Uuid;

use crate::{db::tenant_tx::TenantTx, domain::project::ProjectLifecycle, error::AppResult};

#[allow(async_fn_in_trait)]
pub trait ProjectRepository {
    async fn update_lifecycle(
        tx: &mut TenantTx<'_>,
        project_id: Uuid,
        lifecycle: ProjectLifecycle,
    ) -> AppResult<()>;
}
