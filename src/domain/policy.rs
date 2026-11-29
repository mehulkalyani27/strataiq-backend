use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::constants::{
    AI_CONFIDENCE_THRESHOLD, API_INFERENCE_TIMEOUT_SECS, LOCAL_VLLM_COLD_START_TTL_SECS,
};

use super::inventory::SingleAuthorityMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RetentionMode {
    RetentionEnabled,
    EphemeralAutoPurge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentProvider {
    Disabled,
    GeminiCli,
    ApiGemini,
    ApiLitellm,
    LocalVllm,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiDesignPolicy {
    pub provider: AgentProvider,
    #[serde(default = "default_true")]
    pub code_mode_enabled: bool,
    #[serde(default = "default_true")]
    pub self_learning_enabled: bool,
    pub max_turns: u32,
    pub max_tokens: u32,
    pub inference_timeout_sec: Option<u32>,
}

impl AiDesignPolicy {
    pub fn effective_timeout_sec(&self) -> u32 {
        self.inference_timeout_sec.unwrap_or(match self.provider {
            AgentProvider::LocalVllm => LOCAL_VLLM_COLD_START_TTL_SECS,
            _ => API_INFERENCE_TIMEOUT_SECS,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantPolicy {
    pub tenant_id: Uuid,
    pub ai_tier: u8,
    pub zdr_endpoint_allowlist: Vec<String>,
    pub source_retention_mode: RetentionMode,
    pub inventory_authority_mode: SingleAuthorityMode,
    pub ai_confidence_threshold: f64,
    pub ai_design: AiDesignPolicy,
}

impl TenantPolicy {
    pub fn from_yaml(raw: &str) -> Result<Self, serde_yaml::Error> {
        serde_yaml::from_str(raw)
    }

    pub fn meets_confidence_gate(&self, confidence: f64) -> bool {
        confidence >= self.ai_confidence_threshold.max(AI_CONFIDENCE_THRESHOLD)
    }

    /// Fail-closed: AI is allowed only for tier > 0 and an allowlisted endpoint.
    pub fn allows_ai_endpoint(&self, endpoint: &str) -> bool {
        self.ai_tier > 0 && self.zdr_endpoint_allowlist.iter().any(|e| e == endpoint)
    }

    pub fn ai_design_enabled(&self) -> bool {
        self.ai_tier > 0 && self.ai_design.provider != AgentProvider::Disabled
    }
}
