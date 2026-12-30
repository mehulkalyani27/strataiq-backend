#![allow(clippy::unwrap_used)]

use serde_json::{json, Value};
use strataiq_backend::{
    domain::qto::{QtoSchedule, Unit},
    error::AppError,
};

const FIXTURE: &str = include_str!("fixtures/qto.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

fn parse(value: &Value) -> Result<QtoSchedule, AppError> {
    QtoSchedule::from_json(value.to_string().as_bytes())
}

fn message(value: &Value) -> String {
    match parse(value) {
        Err(AppError::UnprocessableSource(m)) => m,
        other => panic!("expected a validation error, got {other:?}"),
    }
}

#[test]
fn the_studio_fixture_parses_and_round_trips() {
    let schedule = QtoSchedule::from_json(FIXTURE.as_bytes()).unwrap();
    assert_eq!(schedule.schema_version, "1");
    assert!(!schedule.elements.is_empty());
    assert!(schedule.aggregated.iter().any(|i| i.unit == Unit::Nos));
    let rendered = serde_json::to_value(&schedule).unwrap();
    assert_eq!(rendered, fixture());
}

#[test]
fn the_summary_matches_the_schedule() {
    let schedule = QtoSchedule::from_json(FIXTURE.as_bytes()).unwrap();
    let summary = schedule.summary();
    assert_eq!(
        (summary.wall_count + summary.slab_count + summary.roof_count) as usize,
        schedule.elements.len()
    );
    assert_eq!(summary.item_count as usize, schedule.aggregated.len());
    assert_eq!(summary.totals, schedule.totals);
    assert_eq!(summary.class_counts, schedule.class_counts);
    assert_eq!(summary.warning_count as usize, schedule.warnings.len());
}

#[test]
fn negative_quantities_and_areas_are_rejected() {
    let mut v = fixture();
    v["elements"][0]["net_area_sqm"] = json!(-1.0);
    assert!(message(&v).contains("net_area_sqm"));

    let mut v = fixture();
    v["elements"][0]["items"][0]["quantity"] = json!(-0.5);
    assert!(message(&v).contains("quantity"));

    let mut v = fixture();
    v["totals"]["wall_volume_m3"] = json!(-2.0);
    assert!(message(&v).contains("totals.wall_volume_m3"));

    let mut v = fixture();
    v["aggregated"][0]["quantity"] = json!(-3.0);
    assert!(message(&v).contains("aggregated item"));
}

#[test]
fn missing_fields_unknown_enums_and_bad_versions_are_rejected() {
    let mut v = fixture();
    v.as_object_mut().unwrap().remove("totals");
    assert!(message(&v).contains("totals"));

    let mut v = fixture();
    v["elements"][0]["kind"] = json!("column");
    assert!(message(&v).contains("column"));

    let mut v = fixture();
    v["aggregated"][0]["unit"] = json!("ft");
    assert!(message(&v).contains("ft"));

    let mut v = fixture();
    v["schema_version"] = json!("2");
    assert!(message(&v).contains("schema_version"));

    let mut v = fixture();
    v["rule_table"]["sha256"] = json!("abc");
    assert!(message(&v).contains("sha256"));

    assert!(matches!(
        QtoSchedule::from_json(b"not json"),
        Err(AppError::UnprocessableSource(_))
    ));
}
