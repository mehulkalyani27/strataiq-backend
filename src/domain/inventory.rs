use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum UnitStatus {
    Available,
    Reserved,
    Sold,
    Unavailable,
    Superseded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SingleAuthorityMode {
    ExternalAuthoritative,
    StrataiqLeaseMaster,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unit {
    pub id: Uuid,
    pub project_id: Uuid,
    pub external_ref: String,
    pub status: UnitStatus,
    pub logical_version: i64,
    pub fencing_token: i64,
    pub pick_shell_id: Option<String>,
}

impl Unit {
    /// Rejects stale writes: logical_version must strictly increase and the fencing token must not regress.
    pub fn accepts_update(&self, new_logical_version: i64, fencing_token: i64) -> bool {
        new_logical_version > self.logical_version && fencing_token >= self.fencing_token
    }
}
