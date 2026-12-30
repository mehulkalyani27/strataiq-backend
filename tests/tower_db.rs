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
const IFC: &[u8] = include_bytes!("fixtures/sample_building.ifc");
const DXF: &[u8] = include_bytes!("fixtures/sample_plan.dxf");
const COMPLETION: &str = include_str!("fixtures/template_completion.json");
const QTO: &str = include_str!("fixtures/qto.json");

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
        tenant: Uuid,
        filename: &str,
        content: &[u8],
    ) -> (StatusCode, serde_json::Value) {
        let mut body = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend(content);
        body.extend(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/showcases")
            .header("x-tenant-id", tenant.to_string())
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(Body::from(body))
            .unwrap();
        self.send(request).await
    }

    async fn queue_length(&self) -> usize {
        let mut conn = redis::Client::open(self.redis_url.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .unwrap();
        conn.llen(&self.queue).await.unwrap()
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

async fn count(pool: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn one_upload_becomes_a_building_reshaped_by_the_studio() {
    let Some(env) = setup().await else { return };
    let tenant = env.tenant_a;

    let (status, accepted) = env.upload(tenant, "Sample Building.ifc", IFC).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{accepted}");
    assert_eq!(accepted["status"], "QUEUED");
    assert_eq!(accepted["source"]["schema_version"], "IFC4");
    let tower = accepted["tower_id"].as_str().unwrap().to_owned();
    let template = accepted["template_id"].as_str().unwrap().to_owned();

    let job = env.popped_job().await;
    let mut keys: Vec<_> = job.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "job_id",
            "job_type",
            "template_id",
            "tenant_id",
            "tower_id",
            "upload_filename"
        ]
    );
    assert_eq!(job["job_type"], "BUILDING_INGEST");
    let stored = env
        .storage
        .path()
        .join(format!("tenants/{tenant}/projects/{tower}/uploads"))
        .join(job["upload_filename"].as_str().unwrap());
    assert_eq!(std::fs::read(stored).unwrap(), IFC);

    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{tower}"), tenant, None)
        .await;
    assert_eq!(manifest["tower"]["name"], "Sample Building");
    assert_eq!(manifest["tower"]["total_floors"], 1);
    assert_eq!(manifest["slots"][0]["status"], "PROCESSING");

    assert_eq!(
        env.complete(&tower, &template, tenant, Some("wrong"), COMPLETION)
            .await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        env.complete(&tower, &template, tenant, Some("test-secret"), COMPLETION)
            .await,
        StatusCode::NO_CONTENT
    );
    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{tower}"), tenant, None)
        .await;
    assert_eq!(
        manifest["tower"]["name"], "Aurelia Residences",
        "the name inside the IFC wins"
    );
    assert_eq!(manifest["tower"]["total_floors"], 2);
    let slots = manifest["slots"].as_array().unwrap();
    let summary: Vec<_> = slots
        .iter()
        .map(|s| {
            (
                s["label"].clone(),
                s["status"].clone(),
                s["z_elevation_m"].clone(),
                s["units"][0]["unit_code"].clone(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                "Ground Floor".into(),
                "READY".into(),
                0.0.into(),
                "A-101".into()
            ),
            ("Floor 1".into(), "READY".into(), 3.2.into(), "A-201".into()),
        ]
    );
    assert_eq!(
        manifest["templates"][0]["floors"],
        serde_json::json!([1, 2])
    );
    assert_eq!(count(&env.superuser, "units").await, 2);
    let written = env.storage.path().join(format!(
        "tenants/{tenant}/projects/{tower}/bundles/building/building_manifest.json"
    ));
    let on_disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(written).unwrap()).unwrap();
    assert_eq!(on_disk["tower"]["total_floors"], 2);
    env.teardown().await;
}

#[tokio::test]
async fn failures_are_loud_and_bad_files_never_reach_the_database_or_queue() {
    let Some(env) = setup().await else { return };
    let tenant = env.tenant_a;

    for (name, content) in [
        ("spoof.ifc", DXF.to_vec()),
        ("mesh.obj", b"v 0 0 0".to_vec()),
    ] {
        let (status, body) = env.upload(tenant, name, &content).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["code"], "SOURCE_VALIDATION_FAILED");
    }
    assert_eq!(count(&env.superuser, "towers").await, 0);
    assert_eq!(env.queue_length().await, 0);

    let (_, accepted) = env.upload(tenant, "plan.dxf", DXF).await;
    let tower = accepted["tower_id"].as_str().unwrap().to_owned();
    let template = accepted["template_id"].as_str().unwrap().to_owned();
    let failed = serde_json::json!({"status": "FAILED", "error": "PreflightFailedError: no walls"})
        .to_string();
    assert_eq!(
        env.complete(&tower, &template, tenant, Some("test-secret"), &failed)
            .await,
        StatusCode::NO_CONTENT
    );
    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{tower}"), tenant, None)
        .await;
    assert_eq!(manifest["slots"][0]["status"], "FAILED");
    assert_eq!(
        manifest["templates"][0]["error"],
        "PreflightFailedError: no walls"
    );

    let tall: serde_json::Value = serde_json::from_str(COMPLETION).unwrap();
    let mut invalid = tall.clone();
    invalid["building"]["storeys"][0]["height_m"] = 0.4.into();
    assert_eq!(
        env.complete(
            &tower,
            &template,
            tenant,
            Some("test-secret"),
            &invalid.to_string()
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{tower}"), tenant, None)
        .await;
    assert!(manifest["templates"][0]["error"]
        .as_str()
        .unwrap()
        .contains("the studio reported an invalid result"));
    env.teardown().await;
}

#[tokio::test]
async fn buildings_are_isolated_between_tenants_by_row_level_security() {
    let Some(env) = setup().await else { return };
    let (_, accepted) = env.upload(env.tenant_a, "private.ifc", IFC).await;
    let tower = accepted["tower_id"].as_str().unwrap().to_owned();
    let template = accepted["template_id"].as_str().unwrap().to_owned();
    let uri = format!("/api/v1/towers/{tower}");
    assert_eq!(
        env.request("GET", &uri, env.tenant_a, None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        env.request("GET", &uri, env.tenant_b, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        env.complete(
            &tower,
            &template,
            env.tenant_b,
            Some("test-secret"),
            COMPLETION
        )
        .await,
        StatusCode::NOT_FOUND,
        "another tenant cannot complete this building"
    );
    let (_, still) = env.request("GET", &uri, env.tenant_a, None).await;
    assert_eq!(
        still["tower"]["total_floors"], 1,
        "the other tenant changed nothing"
    );
    env.teardown().await;
}

impl Env {
    async fn slug_of(&self, tower: &str) -> String {
        sqlx::query_scalar("SELECT slug FROM projects WHERE id = $1::uuid")
            .bind(tower)
            .fetch_one(&self.superuser)
            .await
            .unwrap()
    }

    fn write_qto(&self, tenant: Uuid, tower: &str, template: &str, body: &str) {
        let dir = self.storage.path().join(format!(
            "tenants/{tenant}/projects/{tower}/bundles/tpl_{template}"
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("qto.json"), body).unwrap();
    }
}

#[tokio::test]
async fn qto_is_served_per_tenant_and_failures_are_loud() {
    let Some(env) = setup().await else { return };
    let tenant = env.tenant_a;
    let (_, accepted) = env.upload(tenant, "Sample Building.ifc", IFC).await;
    let tower = accepted["tower_id"].as_str().unwrap().to_owned();
    let template = accepted["template_id"].as_str().unwrap().to_owned();
    let slug = env.slug_of(&tower).await;
    let uri = format!("/api/v1/projects/{slug}/qto");

    let (status, body) = env.request("GET", &uri, tenant, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no READY bundle yet");
    assert!(body["message"].as_str().unwrap().contains("READY"));

    env.complete(&tower, &template, tenant, Some("test-secret"), COMPLETION)
        .await;
    let (status, body) = env.request("GET", &uri, tenant, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "bundle without qto.json");
    assert!(body["message"].as_str().unwrap().contains("qto.json"));

    env.write_qto(tenant, &tower, &template, QTO);
    let (status, body) = env.request("GET", &uri, tenant, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        serde_json::from_str::<serde_json::Value>(QTO).unwrap()
    );
    assert_eq!(
        env.request("GET", &uri, env.tenant_b, None).await.0,
        StatusCode::NOT_FOUND,
        "another tenant cannot see this project's quantities"
    );

    let (_, manifest) = env
        .request("GET", &format!("/api/v1/towers/{tower}"), tenant, None)
        .await;
    let summary = &manifest["templates"][0]["qto"];
    assert_eq!(summary["rule_table"]["id"], "qto-in-v1");
    assert!(summary["wall_count"].as_u64().unwrap() > 0);

    let mut negative: serde_json::Value = serde_json::from_str(QTO).unwrap();
    negative["elements"][0]["volume_m3"] = serde_json::json!(-1.0);
    env.write_qto(tenant, &tower, &template, &negative.to_string());
    let (status, body) = env.request("GET", &uri, tenant, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["message"].as_str().unwrap().contains("volume_m3"));
    env.write_qto(tenant, &tower, &template, "{ truncated");
    assert_eq!(
        env.request("GET", &uri, tenant, None).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, manifest) = env
        .request("GET", &format!("/api/v1/towers/{tower}"), tenant, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        manifest["templates"][0].get("qto").is_none(),
        "a broken qto.json is logged and omitted, never invented"
    );
    env.teardown().await;
}
