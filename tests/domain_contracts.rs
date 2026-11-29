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
