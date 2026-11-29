#![allow(clippy::unwrap_used)]

use strataiq_backend::domain::{
    hitl::HitlOverridePatch,
    inventory::{Unit, UnitStatus},
    policy::{AgentProvider, TenantPolicy},
};
use uuid::Uuid;

#[test]
fn example_tenant_policy_parses_and_fails_closed() {
    let policy =
        TenantPolicy::from_yaml(include_str!("../config/tenant_policy.example.yaml")).unwrap();
    assert_eq!(policy.ai_design.provider, AgentProvider::Disabled);
    assert!(!policy.ai_design_enabled());
    assert!(!policy.allows_ai_endpoint("https://api.anthropic.com"));
    assert_eq!(policy.ai_design.effective_timeout_sec(), 10);
    assert!(policy.meets_confidence_gate(0.85));
    assert!(!policy.meets_confidence_gate(0.84));
}

#[test]
fn local_vllm_defaults_to_cold_start_ttl() {
    let raw = include_str!("../config/tenant_policy.example.yaml")
        .replace("provider: DISABLED", "provider: LOCAL_VLLM");
    let policy = TenantPolicy::from_yaml(&raw).unwrap();
    assert_eq!(policy.ai_design.effective_timeout_sec(), 600);
}

#[test]
fn hitl_patch_serializes_contract_fields() {
    let value = serde_json::to_value(HitlOverridePatch::default()).unwrap();
    let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "ai_design_audit",
            "camera_waypoints",
            "lighting_rig",
            "material_bindings",
            "staging_assets"
        ]
    );
}

#[test]
fn unit_rejects_stale_versions_and_fencing_tokens() {
    let unit = Unit {
        id: Uuid::nil(),
        project_id: Uuid::nil(),
        external_ref: "A-101".into(),
        status: UnitStatus::Available,
        logical_version: 5,
        fencing_token: 3,
        pick_shell_id: None,
    };
    assert!(unit.accepts_update(6, 3));
    assert!(!unit.accepts_update(5, 3));
    assert!(!unit.accepts_update(6, 2));
}

const STUDIO_PATCH: &str = include_str!("fixtures/studio_hitl_override_patch.json");

#[test]
fn rust_parses_the_patch_emitted_by_the_studio() {
    let patch: HitlOverridePatch = serde_json::from_str(STUDIO_PATCH).unwrap();
    assert_eq!(patch.material_bindings.len(), 3);
    assert_eq!(
        patch.material_bindings[0].persona_id.as_deref(),
        Some("material_specifier")
    );
    assert_eq!(patch.camera_waypoints[0].id, "spawn");
    let audit = patch.ai_design_audit.as_ref().unwrap();
    assert!(audit.code_mode_enabled);
    assert!(audit.lineage_id.as_deref().unwrap().starts_with("lin_"));
    assert_eq!(audit.lineage_sha256.as_deref().unwrap().len(), 64);
    assert_eq!(audit.persona_summaries.len(), 5);
    assert_eq!(audit.critic_score, Some(1.0));
    assert!(!audit.human_approved);
}

#[test]
fn studio_patch_roundtrips_without_losing_fields() {
    let original: serde_json::Value = serde_json::from_str(STUDIO_PATCH).unwrap();
    let patch: HitlOverridePatch = serde_json::from_value(original.clone()).unwrap();
    let again = serde_json::to_value(&patch).unwrap();
    assert_eq!(
        again["ai_design_audit"]["persona_summaries"],
        original["ai_design_audit"]["persona_summaries"]
    );
    assert_eq!(again["material_bindings"], original["material_bindings"]);
    assert_eq!(again["staging_assets"], original["staging_assets"]);
    assert_eq!(again["camera_waypoints"], original["camera_waypoints"]);
}

#[test]
fn patch_without_new_fields_still_parses() {
    let legacy = r#"{"material_bindings":[],"lighting_rig":null,"staging_assets":[],"camera_waypoints":[],
        "ai_design_audit":{"provider":"CLAUDE_CLI","model_id":"m","generated_at_utc":"2026-11-29T09:12:00Z",
        "guardrail_rejections_count":0,"human_approved":false}}"#;
    let patch: HitlOverridePatch = serde_json::from_str(legacy).unwrap();
    let audit = patch.ai_design_audit.unwrap();
    assert!(audit.code_mode_enabled);
    assert!(audit.persona_summaries.is_empty());
}

#[test]
fn tenant_policy_defaults_code_mode_and_self_learning_on() {
    let policy =
        TenantPolicy::from_yaml(include_str!("../config/tenant_policy.example.yaml")).unwrap();
    assert!(policy.ai_design.code_mode_enabled);
    assert!(policy.ai_design.self_learning_enabled);
}
