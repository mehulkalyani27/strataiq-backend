use uuid::Uuid;

use crate::{
    domain::{
        qto::{QtoSchedule, QTO_FILENAME},
        tower::template_version,
    },
    error::{AppError, AppResult},
    services::storage::StorageProvider,
};

/// Reads and validates a template bundle's `qto.json`; `None` only when the file does not exist.
pub async fn load_template_qto(
    storage: &dyn StorageProvider,
    tenant_id: Uuid,
    tower_id: Uuid,
    template_id: Uuid,
) -> AppResult<Option<QtoSchedule>> {
    let path = storage.resolve_artifact_path(
        tenant_id,
        tower_id,
        &template_version(template_id),
        QTO_FILENAME,
    )?;
    match tokio::fs::read(&path).await {
        Ok(bytes) => QtoSchedule::from_json(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AppError::Internal(format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}
