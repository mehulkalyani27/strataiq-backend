//! Database-backed tower tests. They run only when TEST_DATABASE_URL (a superuser) and TEST_REDIS_URL are set,
//! e.g. against the Podman stack: TEST_DATABASE_URL=postgres://strataiq:strataiq@localhost:5432/strataiq
#![allow(clippy::unwrap_used)]

use std::str::FromStr;

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use redis::AsyncCommands;
use sqlx::{postgres::PgConnectOptions, PgPool};
use strataiq_backend::{build_router, config::Config, state::AppState};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const SCHEMA: &str = include_str!("../db/schema.sql");
const BOUNDARY: &str = "X-TOWER-BOUNDARY";

struct Env {
    app: Router,
    admin: PgPool,
    superuser: PgPool,
    database: String,
    role: String,
    storage: TempDir,
    redis_url: String,
    queue: String,
    tenant_a: Uuid,
    tenant_b: Uuid,
}

async fn setup() -> Option<Env> {
    let (Ok(db_url), Ok(redis_url)) = (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) else {
        eprintln!("skipping tower_db tests: TEST_DATABASE_URL / TEST_REDIS_URL not set");
        return None;
    };
    let admin = PgPool::connect(&db_url).await.unwrap();
    let id = Uuid::new_v4().simple().to_string();
    let database = format!("tower_test_{id}");
    let role = format!("tower_app_{id}");
    sqlx::query(&format!("CREATE DATABASE {database}"))
        .execute(&admin)
        .await
        .unwrap();
    let base = PgConnectOptions::from_str(&db_url).unwrap();
    let superuser = PgPool::connect_with(base.clone().database(&database))
        .await
        .unwrap();
    sqlx::raw_sql(SCHEMA).execute(&superuser).await.unwrap();
    sqlx::query(&format!(
        "CREATE ROLE {role} LOGIN PASSWORD 'pw' NOSUPERUSER NOBYPASSRLS"
    ))
    .execute(&admin)
    .await
    .unwrap();
    sqlx::query(&format!(
        "GRANT ALL ON ALL TABLES IN SCHEMA public TO {role}"
    ))
    .execute(&superuser)
    .await
    .unwrap();
    let (tenant_a, tenant_b) = (Uuid::new_v4(), Uuid::new_v4());
    for tenant in [tenant_a, tenant_b] {
        sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, 'tenant')")
            .bind(tenant)
            .execute(&superuser)
            .await
            .unwrap();
    }
    let app_pool = PgPool::connect_with(base.database(&database).username(&role).password("pw"))
        .await
        .unwrap();
    let storage = TempDir::new().unwrap();
    let queue = format!("test:studio:{id}");
    let config = Config {
        local_storage_root: storage.path().to_path_buf(),
        redis_url: redis_url.clone(),
        studio_jobs_queue: queue.clone(),
        hmac_secret: "test-secret".to_owned(),
        ..Config::for_testing()
    };
    let app = build_router(AppState::new(config).with_pool(app_pool));
    Some(Env {
        app,
        admin,
        superuser,
        database,
        role,
        storage,
        redis_url,
        queue,
        tenant_a,
        tenant_b,
    })
}

impl Env {
    async fn teardown(self) {
        self.superuser.close().await;
        sqlx::query(&format!("DROP DATABASE {} WITH (FORCE)", self.database))
            .execute(&self.admin)
            .await
            .unwrap();
        sqlx::query(&format!("DROP ROLE {}", self.role))
            .execute(&self.admin)
            .await
            .unwrap();
        let mut conn = redis::Client::open(self.redis_url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        let _: () = conn.del(&self.queue).await.unwrap();
    }

    async fn request(
        &self,
        method: &str,
        uri: &str,
        tenant: Uuid,
        body: Option<&str>,
    ) -> (StatusCode, serde_json::Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("x-tenant-id", tenant.to_string())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.unwrap_or("").to_owned()))
            .unwrap();
        self.send(request).await
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, serde_json::Value) {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    async fn upload(
        &self,
        tower: &str,
        tenant: Uuid,
        fields: &[(&str, &str)],
    ) -> (StatusCode, serde_json::Value) {
        let mut body = String::new();
        for (name, value) in fields {
            body += &format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n");
        }
        body += &format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"plan.dxf\"\r\nContent-Type: application/octet-stream\r\n\r\n0\nSECTION\r\n--{BOUNDARY}--\r\n"
        );
        let request = Request::builder()
            .method("POST")
            .uri(format!("/api/v1/towers/{tower}/floor-uploads"))
            .header("x-tenant-id", tenant.to_string())
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(Body::from(body))
            .unwrap();
        self.send(request).await
    }

    async fn complete(
        &self,
        tower: &str,
        template: &str,
        tenant: Uuid,
        token: Option<&str>,
        body: &str,
    ) -> StatusCode {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!(
                "/api/v1/towers/{tower}/templates/{template}/complete"
            ))
            .header("x-tenant-id", tenant.to_string())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap();
        if let Some(token) = token {
            request
                .headers_mut()
                .insert("x-internal-token", token.parse().unwrap());
        }
        self.send(request).await.0
    }

    async fn popped_job(&self) -> serde_json::Value {
        let mut conn = redis::Client::open(self.redis_url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        let raw: String = conn.lpop(&self.queue, None).await.unwrap();
        serde_json::from_str(&raw).unwrap()
    }
}

fn completion(shell_count: usize, offset: [f64; 2], method: &str) -> String {
    let shells: Vec<_> = (1..=shell_count)
        .map(|i| serde_json::json!({"local_id": format!("U{i:02}"), "name": format!("Flat {i}"), "centroid": [i, 0.0], "area_sqm": 72.0, "synthetic": false}))
        .collect();
    serde_json::json!({
        "status": "READY", "manifest_path": "tenants/x/projects/y/bundles/tpl_z/template_manifest.json",
        "alignment": {"offset_xy": offset, "method": method, "confidence": 0.9},
        "unit_shells": shells, "playable_fallbacks": ["AUTO_TOUR"], "bake_input_sha256": "a".repeat(64)
    })
    .to_string()
}

#[tokio::test]
async fn tower_stack_from_creation_to_inventory_and_manifest() {
    let Some(env) = setup().await else { return };
    let tenant = env.tenant_a;

    let (status, tower) = env
        .request(
            "POST",
            "/api/v1/towers",
            tenant,
            Some(r#"{"name":"Aurelia","total_floors":17,"unit_prefix":"A"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{tower}");
    let id = tower["id"].as_str().unwrap().to_owned();

    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{id}"), tenant, None)
        .await;
    assert_eq!(
        manifest["slots"].as_array().unwrap().len(),
        17,
        "every floor exists from creation"
    );
    assert!(manifest["slots"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["status"] == "EMPTY"));
    assert_eq!(manifest["slots"][16]["z_elevation_m"], 48.0);

    let (status, patched) = env
        .request(
            "PATCH",
            &format!("/api/v1/towers/{id}/floors/1"),
            tenant,
            Some(r#"{"floor_height_m":4.5,"label":"Ground Lobby"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(patched["slots"][1]["z_elevation_m"], 4.5);
    assert_eq!(patched["slots"][16]["z_elevation_m"], 49.5);
    assert_eq!(patched["slots"][0]["label"], "Ground Lobby");

    let (status, accepted) = env
        .upload(
            &id,
            tenant,
            &[
                ("scope", "TYPICAL_FLOOR_RANGE"),
                ("floor_start", "2"),
                ("floor_end", "16"),
                ("label", "Typical"),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    let typical = accepted["template_id"].as_str().unwrap().to_owned();
    let job = env.popped_job().await;
    assert_eq!(job["job_type"], "FLOOR_TEMPLATE_INGEST");
    assert_eq!(
        (job["floor_start"].clone(), job["floor_end"].clone()),
        (2.into(), 16.into())
    );
    assert_eq!(
        job["reference_template_id"],
        serde_json::Value::Null,
        "the first template becomes the reference"
    );
    assert!(job["upload_filename"]
        .as_str()
        .unwrap()
        .ends_with("-plan.dxf"));
    assert!(env
        .storage
        .path()
        .join(format!(
            "tenants/{tenant}/projects/{id}/uploads/{}",
            job["upload_filename"].as_str().unwrap()
        ))
        .is_file());

    let url = |t: &str| format!("/api/v1/towers/{id}/templates/{t}/complete");
    let body = completion(4, [0.0, 0.0], "REFERENCE");
    assert_eq!(
        env.complete(&id, &typical, tenant, None, &body).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        env.complete(&id, &typical, tenant, Some("wrong"), &body)
            .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        env.complete(&id, &typical, tenant, Some("test-secret"), &body)
            .await,
        StatusCode::NO_CONTENT,
        "{}",
        url(&typical)
    );

    let units: Vec<(String,)> = sqlx::query_as(
        "SELECT external_ref FROM units WHERE project_id = $1 ORDER BY external_ref",
    )
    .bind(Uuid::parse_str(&id).unwrap())
    .fetch_all(&env.superuser)
    .await
    .unwrap();
    assert_eq!(
        units.len(),
        60,
        "15 floors x 4 units, one inventory row each, no geometry copies"
    );
    for code in ["A-201", "A-1601", "A-1604"] {
        assert!(units.iter().any(|u| u.0 == code), "missing {code}");
    }

    let (_, manifest) = env
        .request(
            "GET",
            &format!("/api/v1/towers/{id}/building-manifest"),
            tenant,
            None,
        )
        .await;
    assert_eq!(manifest["slots"][1]["status"], "READY");
    assert_eq!(manifest["slots"][1]["units"][0]["unit_code"], "A-201");
    assert_eq!(manifest["slots"][0]["status"], "EMPTY");
    assert_eq!(manifest["slots"][16]["status"], "EMPTY");
    assert_eq!(manifest["templates"].as_array().unwrap().len(), 1);
    let on_disk = std::fs::read_to_string(env.storage.path().join(format!(
        "tenants/{tenant}/projects/{id}/bundles/building/building_manifest.json"
    )))
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&on_disk).unwrap()["slots"][1]["status"],
        "READY"
    );

    let (status, penthouse) = env
        .upload(
            &id,
            tenant,
            &[
                ("scope", "SINGLE_FLOOR"),
                ("floor_start", "17"),
                ("label", "Penthouse"),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let penthouse_id = penthouse["template_id"].as_str().unwrap().to_owned();
    let (_, labelled) = env
        .request("GET", &format!("/api/v1/towers/{id}"), tenant, None)
        .await;
    assert_eq!(
        labelled["slots"][16]["label"], "Penthouse",
        "a single-floor label names the slot"
    );
    assert_eq!(
        labelled["slots"][1]["label"], "Floor 2",
        "a range label stays on the template, not the slots"
    );
    let job = env.popped_job().await;
    assert_eq!(
        job["reference_template_id"],
        typical.as_str(),
        "later floors align to the reference template"
    );
    let ph = completion(2, [1.5, -2.0], "CORE_CENTROID");
    assert_eq!(
        env.complete(&id, &penthouse_id, tenant, Some("test-secret"), &ph)
            .await,
        StatusCode::NO_CONTENT
    );

    let (status, patched) = env
        .request(
            "PATCH",
            &format!("/api/v1/towers/{id}/floors/17"),
            tenant,
            Some(r#"{"alignment_offset_xy":[2.0,-2.5]}"#),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            patched["slots"][16]["alignment_offset_xy"].clone(),
            patched["slots"][16]["alignment_source"].clone()
        ),
        (serde_json::json!([2.0, -2.5]), "MANUAL".into())
    );
    assert_eq!(
        env.complete(&id, &penthouse_id, tenant, Some("test-secret"), &ph)
            .await,
        StatusCode::NO_CONTENT
    );
    let (_, after) = env
        .request("GET", &format!("/api/v1/towers/{id}"), tenant, None)
        .await;
    assert_eq!(
        after["slots"][16]["alignment_offset_xy"],
        serde_json::json!([2.0, -2.5]),
        "a re-bake must not overwrite a manual nudge"
    );
    let (_, reset) = env
        .request(
            "PATCH",
            &format!("/api/v1/towers/{id}/floors/17"),
            tenant,
            Some(r#"{"reset_alignment":true}"#),
        )
        .await;
    assert_eq!(
        reset["slots"][16]["alignment_offset_xy"],
        serde_json::json!([1.5, -2.0])
    );
    assert_eq!(reset["slots"][16]["alignment_source"], "AUTO");

    let (status, single) = env
        .upload(
            &id,
            tenant,
            &[
                ("scope", "SINGLE_FLOOR"),
                ("floor_start", "5"),
                ("label", "Floor 5 refit"),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let floor5 = single["template_id"].as_str().unwrap().to_owned();
    let _ = env.popped_job().await;
    assert_eq!(
        env.complete(
            &id,
            &floor5,
            tenant,
            Some("test-secret"),
            &completion(2, [0.0, 0.0], "CORE_CENTROID")
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let (_, final_manifest) = env
        .request("GET", &format!("/api/v1/towers/{id}"), tenant, None)
        .await;
    let template_of = |floor: usize| {
        final_manifest["slots"][floor - 1]["template_id"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    };
    assert_eq!(
        (template_of(4), template_of(5), template_of(6)),
        (typical.clone(), floor5.clone(), typical.clone()),
        "only floor 5 was rebound"
    );
    assert_eq!(
        final_manifest["slots"][4]["units"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let superseded: Vec<(String,)> = sqlx::query_as(
        "SELECT external_ref FROM units WHERE status = 'SUPERSEDED' ORDER BY external_ref",
    )
    .fetch_all(&env.superuser)
    .await
    .unwrap();
    assert_eq!(
        superseded,
        vec![("A-503".to_owned(),), ("A-504".to_owned(),)],
        "units that no longer exist are superseded, not deleted"
    );

    env.teardown().await;
}

#[tokio::test]
async fn upload_validation_failed_queue_and_rebake() {
    let Some(env) = setup().await else { return };
    let tenant = env.tenant_a;
    let (_, tower) = env
        .request(
            "POST",
            "/api/v1/towers",
            tenant,
            Some(r#"{"name":"Small","total_floors":5}"#),
        )
        .await;
    let id = tower["id"].as_str().unwrap().to_owned();

    for fields in [
        vec![("scope", "SINGLE_FLOOR"), ("floor_start", "9")],
        vec![("scope", "TYPICAL_FLOOR_RANGE"), ("floor_start", "2")],
        vec![
            ("scope", "TYPICAL_FLOOR_RANGE"),
            ("floor_start", "4"),
            ("floor_end", "2"),
        ],
        vec![("scope", "SIDEWAYS"), ("floor_start", "2")],
        vec![("floor_start", "2")],
    ] {
        let (status, _) = env.upload(&id, tenant, &fields).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{fields:?}");
    }
    let (status, _) = env
        .request(
            "POST",
            &format!("/api/v1/towers/{id}/floors/3/rebake"),
            tenant,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "an empty floor has nothing to re-bake"
    );

    let (_, accepted) = env
        .upload(
            &id,
            tenant,
            &[("scope", "SINGLE_FLOOR"), ("floor_start", "3")],
        )
        .await;
    let template = accepted["template_id"].as_str().unwrap().to_owned();
    let _ = env.popped_job().await;
    let failed =
        serde_json::json!({"status": "FAILED", "error": "the drawing has no walls"}).to_string();
    assert_eq!(
        env.complete(&id, &template, tenant, Some("test-secret"), &failed)
            .await,
        StatusCode::NO_CONTENT
    );
    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{id}"), tenant, None)
        .await;
    assert_eq!(manifest["slots"][2]["status"], "FAILED");
    assert_eq!(manifest["slots"][3]["status"], "EMPTY");

    let (status, _) = env
        .request(
            "POST",
            &format!("/api/v1/towers/{id}/floors/3/rebake"),
            tenant,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let job = env.popped_job().await;
    assert_eq!(job["template_id"], template.as_str());
    assert_eq!(
        (job["floor_start"].clone(), job["floor_end"].clone()),
        (3.into(), 3.into())
    );
    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{id}"), tenant, None)
        .await;
    assert_eq!(manifest["slots"][2]["status"], "PROCESSING");
    env.teardown().await;
}

#[tokio::test]
async fn towers_are_isolated_between_tenants_by_row_level_security() {
    let Some(env) = setup().await else { return };
    let (_, tower) = env
        .request(
            "POST",
            "/api/v1/towers",
            env.tenant_a,
            Some(r#"{"name":"Private","total_floors":3}"#),
        )
        .await;
    let id = tower["id"].as_str().unwrap();

    assert_eq!(
        env.request("GET", &format!("/api/v1/towers/{id}"), env.tenant_a, None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        env.request("GET", &format!("/api/v1/towers/{id}"), env.tenant_b, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        env.request(
            "PATCH",
            &format!("/api/v1/towers/{id}/floors/1"),
            env.tenant_b,
            Some(r#"{"label":"hijack"}"#)
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (status, _) = env
        .upload(
            id,
            env.tenant_b,
            &[("scope", "SINGLE_FLOOR"), ("floor_start", "1")],
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, still) = env
        .request("GET", &format!("/api/v1/towers/{id}"), env.tenant_a, None)
        .await;
    assert_eq!(
        still["slots"][0]["label"], "Ground",
        "the other tenant changed nothing"
    );
    env.teardown().await;
}
