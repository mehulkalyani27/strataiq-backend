use uuid::Uuid;

use crate::error::{AppError, AppResult};

pub async fn enqueue_pipeline_job(_redis_url: &str, _job_id: Uuid) -> AppResult<()> {
    Err(AppError::NotImplemented)
}
