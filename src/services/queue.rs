use uuid::Uuid;

use crate::domain::hitl::HitlFeedbackMessage;

use crate::error::{AppError, AppResult};

pub async fn enqueue_pipeline_job(_redis_url: &str, _job_id: Uuid) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn feedback_queue_payload(message: &HitlFeedbackMessage) -> AppResult<String> {
    serde_json::to_string(message).map_err(|e| AppError::Internal(e.to_string()))
}

pub async fn enqueue_hitl_feedback(
    _redis_url: &str,
    message: &HitlFeedbackMessage,
) -> AppResult<()> {
    feedback_queue_payload(message)?;
    Err(AppError::NotImplemented)
}
