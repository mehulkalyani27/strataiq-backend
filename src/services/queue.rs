use std::time::Duration;

use redis::AsyncCommands;
use uuid::Uuid;

use crate::{
    constants::{HITL_FEEDBACK_QUEUE_NAME, REDIS_CONNECT_TIMEOUT_SECS},
    domain::{hitl::HitlFeedbackMessage, tower::FloorIngestJob},
    error::{AppError, AppResult},
};

pub async fn enqueue_pipeline_job(_redis_url: &str, _job_id: Uuid) -> AppResult<()> {
    Err(AppError::NotImplemented)
}

pub fn feedback_queue_payload(message: &HitlFeedbackMessage) -> AppResult<String> {
    serde_json::to_string(message).map_err(|e| AppError::Internal(e.to_string()))
}

/// Pushes the human-vs-AI patch diff to the studio, which updates episodic and procedural memory.
pub async fn enqueue_hitl_feedback(
    redis_url: &str,
    message: &HitlFeedbackMessage,
) -> AppResult<()> {
    let payload = feedback_queue_payload(message)?;
    let unavailable = |e: String| AppError::Unavailable(format!("feedback queue: {e}"));
    let push = async {
        let client = redis::Client::open(redis_url).map_err(|e| unavailable(e.to_string()))?;
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .map_err(|e| unavailable(e.to_string()))?;
        connection
            .rpush::<_, _, ()>(HITL_FEEDBACK_QUEUE_NAME, payload)
            .await
            .map_err(|e| unavailable(e.to_string()))
    };
    tokio::time::timeout(Duration::from_secs(REDIS_CONNECT_TIMEOUT_SECS), push)
        .await
        .map_err(|_| unavailable("timed out".to_owned()))?
}

async fn push_json(redis_url: &str, queue: &str, payload: String) -> AppResult<()> {
    let unavailable = |e: String| AppError::Unavailable(format!("queue: {e}"));
    let push = async {
        let client = redis::Client::open(redis_url).map_err(|e| unavailable(e.to_string()))?;
        let mut connection = client
            .get_multiplexed_async_connection()
            .await
            .map_err(|e| unavailable(e.to_string()))?;
        connection
            .rpush::<_, _, ()>(queue, payload)
            .await
            .map_err(|e| unavailable(e.to_string()))
    };
    tokio::time::timeout(Duration::from_secs(REDIS_CONNECT_TIMEOUT_SECS), push)
        .await
        .map_err(|_| unavailable("timed out".to_owned()))?
}

pub async fn enqueue_floor_ingest(
    redis_url: &str,
    queue: &str,
    job: &FloorIngestJob,
) -> AppResult<()> {
    let payload = serde_json::to_string(job).map_err(|e| AppError::Internal(e.to_string()))?;
    push_json(redis_url, queue, payload).await
}
