use crate::error::{AppError, AppResult};

/// Must publish rows ordered by `unit_seq` per unit.
pub async fn publish_pending() -> AppResult<usize> {
    Err(AppError::NotImplemented)
}
