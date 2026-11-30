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
        assign_unit_codes, build_building_manifest, ceiling_height, compute_elevations,
        name_from_filename, unit_code, BuildingManifest, DerivedBuilding, DerivedStorey,
        FloorSlotRecord, FloorTemplateRecord, TemplateCompletion, Tower, UnitShellSummary,
    },
    state::AppState,
};
use tower::ServiceExt;
use uuid::Uuid;

const COMPLETION_FIXTURE: &str = include_str!("fixtures/template_completion.json");
const MANIFEST_FIXTURE_PATH: &str = "tests/fixtures/building_manifest.json";

fn shell(id: &str, floor: i32) -> UnitShellSummary {
    UnitShellSummary {
        local_id: id.to_owned(),
        name: format!("Unit {id}"),
        centroid: [0.0, 0.0],
        area_sqm: 76.44,
        floor_number: floor,
    }
}

fn template(status: &str) -> FloorTemplateRecord {
    let id = Uuid::from_u128(1);
    FloorTemplateRecord {
        id,
        label: "aurelia.ifc".to_owned(),
        status: status.to_owned(),
        bake_status: "REALTIME".to_owned(),
        error: None,
        manifest_path: Some(format!(
            "tenants/t/projects/p/bundles/tpl_{id}/template_manifest.json"
        )),
        unit_shells: vec![shell("unit_01", 1), shell("unit_02", 2)],
        created_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    }
}

fn slot(floor: i32, label: &str, height: f64) -> FloorSlotRecord {
    FloorSlotRecord {
        id: Uuid::from_u128(1000 + floor as u128),
        floor_number: floor,
        label: label.to_owned(),
        floor_height_m: Some(height),
        template_id: Some(Uuid::from_u128(1)),
    }
}

fn tower(total: i32) -> Tower {
    Tower {
        id: Uuid::from_u128(7),
        name: "Aurelia Residences".to_owned(),
        total_floors: total,
        default_floor_height_m: 3.0,
        unit_prefix: "A".to_owned(),
    }
}

fn ready(storeys: Vec<DerivedStorey>, shells: Vec<UnitShellSummary>) -> TemplateCompletion {
    TemplateCompletion {
        status: "READY".to_owned(),
        manifest_path: Some("tenants/t/projects/p/bundles/tpl_x/template_manifest.json".to_owned()),
        unit_shells: shells,
        building: Some(DerivedBuilding {
            name: Some("Aurelia".to_owned()),
            source_format: "IFC".to_owned(),
            schema_version: "IFC4".to_owned(),
            storeys,
        }),
        ..TemplateCompletion::failed("")
    }
}

fn storey(floor: i32, height: f64) -> DerivedStorey {
    DerivedStorey {
        floor_number: floor,
        label: format!("Level {floor}"),
        elevation_m: f64::from(floor - 1) * height,
        height_m: height,
    }
}

#[test]
fn elevations_are_cumulative_and_match_the_studio_reference() {
    let overrides = HashMap::from([(1, 4.5), (5, 3.8)]);
    assert_eq!(
        compute_elevations(5, 3.0, &overrides),
        vec![(0.0, 4.5), (4.5, 3.0), (7.5, 3.0), (10.5, 3.0), (13.5, 3.8)]
    );
    assert!((ceiling_height(3.0) - 2.7).abs() < 1e-9);
}

#[test]
fn unit_codes_are_numbered_per_floor_from_the_shells_on_that_floor() {
    let shells = [
        shell("unit_01", 1),
        shell("unit_02", 2),
        shell("unit_03", 2),
    ];
    assert_eq!(
        assign_unit_codes("A", 2, &shells),
        vec![
            ("A-201".to_owned(), "unit_02".to_owned()),
            ("A-202".to_owned(), "unit_03".to_owned())
        ]
    );
    assert!(assign_unit_codes("A", 3, &shells).is_empty());
    assert_eq!(
        (unit_code("A", 2, 1), unit_code("B", 17, 12)),
        ("A-201".to_owned(), "B-1712".to_owned())
    );
}

#[test]
fn the_building_name_comes_from_the_uploaded_file_until_the_studio_reads_it() {
    assert_eq!(
        name_from_filename("Aurelia_Tower-v2.ifc"),
        "Aurelia Tower v2"
    );
    assert_eq!(name_from_filename(".dxf"), "Building");
    assert_eq!(name_from_filename(&"x".repeat(500)).chars().count(), 120);
}

#[test]
fn completions_are_validated_before_they_reshape_the_building() {
    assert!(
        ready(vec![storey(1, 3.2), storey(2, 3.2)], vec![shell("u", 2)])
            .validate()
            .is_ok()
    );
    assert!(TemplateCompletion::failed("boom").validate().is_ok());
    let cases = [
        (ready(vec![], vec![]), "1 to 300 storeys"),
        (ready(vec![storey(2, 3.0)], vec![]), "numbered 1..1"),
        (ready(vec![storey(1, 0.4)], vec![]), "2-50 m"),
        (
            ready(vec![storey(1, 3.0)], vec![shell("u", 3)]),
            "does not have",
        ),
        (
            TemplateCompletion {
                building: None,
                ..ready(vec![storey(1, 3.0)], vec![])
            },
            "derived building",
        ),
        (
            TemplateCompletion {
                status: "DONE".to_owned(),
                ..TemplateCompletion::failed("")
            },
            "unsupported status",
        ),
    ];
    for (completion, reason) in cases {
        let error = completion.validate().unwrap_err().to_string();
        assert!(error.contains(reason), "{error} should mention {reason}");
    }
}

#[test]
fn each_floor_shows_its_own_storey_and_units() {
    let slots = [slot(1, "Ground Floor", 3.2), slot(2, "Floor 1", 3.2)];
    let manifest = build_building_manifest(&tower(2), &slots, &[template("READY")], at());
    assert_eq!(manifest.total_height_m, 6.4);
    let codes: Vec<Vec<&str>> = manifest
        .slots
        .iter()
        .map(|s| s.units.iter().map(|u| u.unit_code.as_str()).collect())
        .collect();
    assert_eq!(codes, vec![vec!["A-101"], vec!["A-201"]]);
    assert_eq!(manifest.templates[0].floors, vec![1, 2]);
    let processing = build_building_manifest(&tower(2), &slots, &[template("QUEUED")], at());
    assert!(processing.slots.iter().all(|s| s.status == "PROCESSING"));
}

#[test]
fn building_manifest_fixture_matches_the_builder() {
    let slots = [slot(1, "Ground Floor", 3.2), slot(2, "Floor 1", 3.2)];
    let manifest = build_building_manifest(&tower(2), &slots, &[template("READY")], at());
    let rendered = serde_json::to_string_pretty(&manifest).unwrap() + "\n";
    if std::env::var("WRITE_FIXTURES").is_ok() {
        std::fs::write(MANIFEST_FIXTURE_PATH, &rendered).unwrap();
    }
    assert_eq!(
        rendered,
        std::fs::read_to_string(MANIFEST_FIXTURE_PATH).unwrap()
    );
    let parsed: BuildingManifest = serde_json::from_str(&rendered).unwrap();
    assert_eq!(parsed.version, "2");
}

#[test]
fn rust_parses_and_accepts_the_completion_payload_emitted_by_the_studio() {
    let completion: TemplateCompletion = serde_json::from_str(COMPLETION_FIXTURE).unwrap();
    completion.validate().unwrap();
    let building = completion.building.as_ref().unwrap();
    assert_eq!(building.name.as_deref(), Some("Aurelia Residences"));
    assert_eq!(
        (
            building.source_format.as_str(),
            building.schema_version.as_str()
        ),
        ("IFC", "IFC4")
    );
    assert_eq!(building.storeys.len(), 2);
    let floors: Vec<i32> = completion
        .unit_shells
        .iter()
        .map(|s| s.floor_number)
        .collect();
    assert_eq!(floors, vec![1, 2]);
    assert_eq!(completion.bake_status.as_deref(), Some("REALTIME"));
}

fn at() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 30, 12, 0, 0).unwrap()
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
async fn the_completion_callback_requires_the_internal_token() {
    let uri = format!("/api/v1/towers/{0}/templates/{0}/complete", Uuid::nil());
    let body = r#"{"status":"READY"}"#;
    let anonymous = app()
        .oneshot(json_post(&uri, Some(Uuid::nil()), body))
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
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
async fn configuration_routes_are_gone() {
    let tower = Uuid::nil();
    for (method, uri) in [
        ("POST", "/api/v1/towers".to_owned()),
        ("PATCH", format!("/api/v1/towers/{tower}/floors/1")),
        ("POST", format!("/api/v1/towers/{tower}/floor-uploads")),
        ("POST", format!("/api/v1/towers/{tower}/floors/1/rebake")),
        ("POST", "/api/v1/projects/upload".to_owned()),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(&uri)
            .header("x-tenant-id", tower.to_string())
            .body(Body::empty())
            .unwrap();
        let status = app().oneshot(request).await.unwrap().status();
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
            "{method} {uri} answered {status}"
        );
    }
}
