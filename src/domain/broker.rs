use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrokerLink {
    pub id: Uuid,
    pub project_id: Uuid,
    pub slug: String,
    pub broker_ref: String,
}

/// Lead attribution only; never carries `spatial_batch_id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttributionReceipt {
    pub link_id: Uuid,
    pub hashed_lead_id: String,
}

/// Anonymous 3D telemetry; never carries `hashed_lead_id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialTelemetryBatch {
    pub spatial_batch_id: Uuid,
    pub project_id: Uuid,
    pub events: Vec<serde_json::Value>,
}

pub fn hash_lead_id(secret: &[u8], lead_id: &str) -> AppResult<String> {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    mac.update(lead_id.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}
