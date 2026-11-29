#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use chrono::{TimeZone, Utc};
use strataiq_backend::{
    build_router,
    config::Config,
    domain::tower::{
        assign_unit_codes, build_building_manifest, ceiling_height, compute_elevations, unit_code,
        validate_floor_range, BuildingManifest, FloorScope, FloorSlotRecord, FloorTemplateRecord,
        TemplateCompletion, Tower, UnitShellSummary,
    },
    state::AppState,
};
use tower::ServiceExt;
use uuid::Uuid;

const COMPLETION_FIXTURE: &str = include_str!("fixtures/template_completion.json");
const MANIFEST_FIXTURE_PATH: &str = "tests/fixtures/building_manifest.json";

fn shells(count: usize) -> Vec<UnitShellSummary> {
    (1..=count)
        .map(|i| UnitShellSummary {
            local_id: format!("U{i:02}"),
            name: format!("Flat {i}"),
            centroid: [i as f64, 0.0],
            area_sqm: 72.0,
            synthetic: false,
        })
        .collect()
}

fn template(id: u128, label: &str, unit_count: usize) -> FloorTemplateRecord {
    FloorTemplateRecord {
        id: Uuid::from_u128(id),
        label: label.to_owned(),
        status: "READY".to_owned(),
        bake_status: "PENDING".to_owned(),
        manifest_path: Some(format!(
            "tenants/t/projects/p/bundles/tpl_{}/template_manifest.json",
            Uuid::from_u128(id)
        )),
        unit_shells: shells(unit_count),
        created_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    }
}

fn slot(floor: i32, template_id: Option<u128>, height: Option<f64>) -> FloorSlotRecord {
    FloorSlotRecord {
        id: Uuid::from_u128(1000 + floor as u128),
        floor_number: floor,
        label: if floor == 1 {
            "Ground".to_owned()
        } else {
            format!("Floor {floor}")
        },
        floor_height_m: height,
        template_id: template_id.map(Uuid::from_u128),
        unit_prefix: None,
        unit_code_overrides: HashMap::new(),
        alignment_offset: [0.0, 0.0],
        alignment_source: "AUTO".to_owned(),
    }
}

fn tower(total: i32) -> Tower {
    Tower {
        id: Uuid::from_u128(7),
        name: "Aurelia".to_owned(),
        total_floors: total,
        default_floor_height_m: 3.0,
        unit_prefix: "A".to_owned(),
    }
}

fn at() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 29, 12, 0, 0).unwrap()
}

#[test]
fn elevations_are_cumulative_and_match_the_studio_reference() {
    let overrides = HashMap::from([(1, 4.5), (5, 3.8)]);
    assert_eq!(
        compute_elevations(5, 3.0, &overrides),
        vec![(0.0, 4.5), (4.5, 3.0), (7.5, 3.0), (10.5, 3.0), (13.5, 3.8)]
    );
    let shifted = HashMap::from([(1, 4.5), (3, 3.4), (5, 3.8)]);
    let zs: Vec<f64> = compute_elevations(5, 3.0, &shifted)
        .into_iter()
        .map(|(z, _)| z)
        .collect();
    assert_eq!(zs, vec![0.0, 4.5, 7.5, 10.9, 13.9]);
    assert!((ceiling_height(3.0) - 2.7).abs() < 1e-9);
}

#[test]
fn unit_codes_follow_the_floor_pattern_with_overrides() {
    assert_eq!(unit_code("A", 2, 1), "A-201");
    assert_eq!(unit_code("A", 16, 4), "A-1604");
    assert_eq!(unit_code("B", 17, 12), "B-1712");
    let overrides = HashMap::from([("U02".to_owned(), "PH-NORTH".to_owned())]);
    let codes = assign_unit_codes("A", 17, &shells(2), &overrides);
    assert_eq!(
        codes,
        vec![
            ("A-1701".to_owned(), "U01".to_owned()),
            ("PH-NORTH".to_owned(), "U02".to_owned())
        ]
    );
}

#[test]
fn floor_ranges_are_validated_per_scope() {
    assert_eq!(
        validate_floor_range(FloorScope::SingleFloor, 17, None, 20).unwrap(),
        (17, 17)
    );
    assert_eq!(
        validate_floor_range(FloorScope::TypicalFloorRange, 2, Some(16), 20).unwrap(),
        (2, 16)
    );
    assert_eq!(
        validate_floor_range(FloorScope::FullBuilding3d, 1, None, 20).unwrap(),
        (1, 20)
    );
    for (scope, start, end) in [
        (FloorScope::SingleFloor, 0, None),
        (FloorScope::SingleFloor, 21, None),
        (FloorScope::SingleFloor, 3, Some(5)),
        (FloorScope::TypicalFloorRange, 2, None),
        (FloorScope::TypicalFloorRange, 9, Some(4)),
        (FloorScope::TypicalFloorRange, 2, Some(21)),
    ] {
        assert!(
            validate_floor_range(scope, start, end, 20).is_err(),
            "{scope:?} {start} {end:?}"
        );
    }
    assert!(FloorScope::parse("SIDEWAYS").is_err());
}

#[test]
fn typical_template_is_instanced_across_floors_without_duplicating_shells() {
    let slots: Vec<_> = (1..=17)
        .map(|f| match f {
            1 => slot(1, None, Some(4.5)),
            2..=16 => slot(f, Some(1), None),
            _ => slot(17, Some(2), Some(3.8)),
        })
        .collect();
    let manifest = build_building_manifest(
        &tower(17),
        &slots,
        &[template(1, "Typical", 4), template(2, "Penthouse", 2)],
        at(),
    );

    assert_eq!(manifest.slots.len(), 17);
    assert_eq!(manifest.slots[0].status, "EMPTY");
    assert_eq!(manifest.slots[0].z_elevation_m, 0.0);
    assert_eq!(manifest.slots[1].z_elevation_m, 4.5);
    assert_eq!(manifest.slots[16].z_elevation_m, 49.5);
    assert!((manifest.total_height_m - 53.3).abs() < 1e-9);
    assert_eq!(
        manifest.templates.len(),
        2,
        "one geometry per template, not per floor"
    );
    assert_eq!(manifest.templates[0].floors, (2..=16).collect::<Vec<_>>());

    let codes = |floor: usize| {
        manifest.slots[floor - 1]
            .units
            .iter()
            .map(|u| u.unit_code.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(2), ["A-201", "A-202", "A-203", "A-204"]);
    assert_eq!(codes(16), ["A-1601", "A-1602", "A-1603", "A-1604"]);
    assert_eq!(codes(17), ["A-1701", "A-1702"]);
    assert!(manifest.slots[1]
        .units
        .iter()
        .all(|u| u.pick_shell_id == u.local_unit_id));
}

#[test]
fn uploading_out_of_order_does_not_move_anything() {
    let only_17 = vec![slot(17, Some(2), None)];
    let manifest =
        build_building_manifest(&tower(17), &only_17, &[template(2, "Penthouse", 2)], at());
    assert_eq!(
        manifest
            .slots
            .iter()
            .filter(|s| s.status == "READY")
            .count(),
        1
    );
    assert_eq!(manifest.slots[16].z_elevation_m, 48.0);
    assert!(manifest.slots[..16]
        .iter()
        .all(|s| s.status == "EMPTY" && s.units.is_empty()));

    let later: Vec<_> = (1..=17)
        .map(|f| {
            if f == 1 {
                slot(1, Some(1), None)
            } else if f == 17 {
                slot(17, Some(2), None)
            } else {
                slot(f, None, None)
            }
        })
        .collect();
    let after = build_building_manifest(
        &tower(17),
        &later,
        &[template(1, "Lobby", 1), template(2, "Penthouse", 2)],
        at(),
    );
    assert_eq!(
        after.slots[16].z_elevation_m, manifest.slots[16].z_elevation_m,
        "adding floor 1 later must not shift floor 17"
    );
}

#[test]
fn editing_one_floor_height_shifts_only_the_floors_above() {
    let base: Vec<_> = (1..=6).map(|f| slot(f, None, None)).collect();
    let mut edited = base.clone();
    edited[2].floor_height_m = Some(4.2);
    let before = build_building_manifest(&tower(6), &base, &[], at());
    let after = build_building_manifest(&tower(6), &edited, &[], at());
    for floor in 0..6 {
        let moved =
            (after.slots[floor].z_elevation_m - before.slots[floor].z_elevation_m).abs() > 1e-9;
        assert_eq!(moved, floor >= 3, "floor {} moved={moved}", floor + 1);
    }
}

#[test]
fn processing_and_failed_templates_are_reflected_per_slot() {
    let mut processing = template(1, "T", 2);
    processing.status = "PROCESSING".to_owned();
    let mut failed = template(2, "F", 2);
    failed.status = "FAILED".to_owned();
    let slots = vec![
        slot(1, Some(1), None),
        slot(2, Some(2), None),
        slot(3, None, None),
    ];
    let manifest = build_building_manifest(&tower(3), &slots, &[processing, failed], at());
    let statuses: Vec<_> = manifest.slots.iter().map(|s| s.status.as_str()).collect();
    assert_eq!(statuses, ["PROCESSING", "FAILED", "EMPTY"]);
}

#[test]
fn building_manifest_fixture_matches_the_builder() {
    let slots: Vec<_> = (1..=3)
        .map(|f| {
            if f == 1 {
                slot(1, None, Some(4.5))
            } else {
                slot(f, Some(1), None)
            }
        })
        .collect();
    let mut manifest =
        build_building_manifest(&tower(3), &slots, &[template(1, "Typical", 2)], at());
    manifest.slots[1].alignment_offset_xy = [0.5, -0.25];
    manifest.slots[1].alignment_source = "MANUAL".to_owned();
    let rendered = serde_json::to_string_pretty(&manifest).unwrap() + "\n";
    if std::env::var("WRITE_FIXTURES").is_ok() {
        std::fs::write(MANIFEST_FIXTURE_PATH, &rendered).unwrap();
    }
    assert_eq!(
        rendered,
        std::fs::read_to_string(MANIFEST_FIXTURE_PATH).unwrap()
    );
    let parsed: BuildingManifest = serde_json::from_str(&rendered).unwrap();
    assert_eq!(parsed.slots[2].units[1].unit_code, "A-302");
}

#[test]
fn rust_parses_the_completion_payload_emitted_by_the_studio() {
    let completion: TemplateCompletion = serde_json::from_str(COMPLETION_FIXTURE).unwrap();
    assert_eq!(completion.status, "READY");
    assert_eq!(completion.alignment.as_ref().unwrap().method, "REFERENCE");
    assert_eq!(completion.unit_shells.len(), 4);
    assert_eq!(completion.unit_shells[0].local_id, "U01");
    assert!(completion
        .manifest_path
        .as_deref()
        .unwrap()
        .ends_with("template_manifest.json"));
    assert_eq!(completion.bake_input_sha256.as_deref().unwrap().len(), 64);
    assert_eq!(completion.bake_status.as_deref(), Some("VERTEX_LIT"));
}

fn app() -> axum::Router {
    build_router(AppState::new(Config::for_testing()))
}

fn json_post(uri: &str, tenant: Option<Uuid>, body: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(tenant) = tenant {
        builder = builder.header("x-tenant-id", tenant.to_string());
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

#[tokio::test]
async fn tower_creation_validates_before_touching_the_database() {
    let tenant = Some(Uuid::nil());
    for body in [
        r#"{"name":"","total_floors":10}"#,
        r#"{"name":"T","total_floors":0}"#,
        r#"{"name":"T","total_floors":301}"#,
        r#"{"name":"T","total_floors":10,"default_floor_height_m":0.5}"#,
        r#"{"name":"T","total_floors":10,"unit_prefix":"A-B"}"#,
    ] {
        let response = app()
            .oneshot(json_post("/api/v1/towers", tenant, body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
    }
    let no_tenant = app()
        .oneshot(json_post(
            "/api/v1/towers",
            None,
            r#"{"name":"T","total_floors":10}"#,
        ))
        .await
        .unwrap();
    assert_eq!(no_tenant.status(), StatusCode::BAD_REQUEST);
    let no_database = app()
        .oneshot(json_post(
            "/api/v1/towers",
            tenant,
            r#"{"name":"T","total_floors":10}"#,
        ))
        .await
        .unwrap();
    assert_eq!(no_database.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn the_completion_callback_requires_the_internal_token() {
    let uri = format!("/api/v1/towers/{0}/templates/{0}/complete", Uuid::nil());
    let body = r#"{"status":"READY"}"#;
    let anonymous = app()
        .oneshot(json_post(&uri, Some(Uuid::nil()), body))
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    let mut wrong = json_post(&uri, Some(Uuid::nil()), body);
    wrong
        .headers_mut()
        .insert("x-internal-token", "nope".parse().unwrap());
    assert_eq!(
        app().oneshot(wrong).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let mut right = json_post(&uri, Some(Uuid::nil()), body);
    right
        .headers_mut()
        .insert("x-internal-token", "test-secret".parse().unwrap());
    assert_eq!(
        app().oneshot(right).await.unwrap().status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "authorised, then no database"
    );
}

#[tokio::test]
async fn floor_patches_reject_bad_values() {
    let uri = format!("/api/v1/towers/{}/floors/3", Uuid::nil());
    for body in [
        r#"{"floor_height_m":20}"#,
        r#"{"unit_prefix":"A-1"}"#,
        r#"{"alignment_offset_xy":[5000,0]}"#,
        r#"{"unit_code_overrides":{"U01":"bad code!"}}"#,
        r#"{"label":""}"#,
    ] {
        let request = Request::builder()
            .method("PATCH")
            .uri(&uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-tenant-id", Uuid::nil().to_string())
            .body(Body::from(body))
            .unwrap();
        assert_eq!(
            app().oneshot(request).await.unwrap().status(),
            StatusCode::BAD_REQUEST,
            "{body}"
        );
    }
}
