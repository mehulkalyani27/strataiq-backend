mod estimate;
mod labour;
mod schedule;
mod sequence;

use std::{path::PathBuf, time::Instant};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequest, Request, State, rejection::JsonRejection},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use tower_http::services::ServeDir;

/// Every failure is `{ "error": "..." }`, written for the person using the viewer.
struct Failure(StatusCode, String);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct Body {
            error: String,
        }
        (self.0, Json(Body { error: self.1 })).into_response()
    }
}

impl From<JsonRejection> for Failure {
    fn from(rejection: JsonRejection) -> Self {
        Failure(rejection.status(), rejection.body_text())
    }
}

#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(Failure))]
struct Body<T>(T);

fn invalid(message: String) -> Failure {
    Failure(StatusCode::UNPROCESSABLE_ENTITY, message)
}

#[derive(Deserialize)]
struct SequenceRequest {
    elements: Vec<sequence::Element>,
}

#[derive(Deserialize)]
struct EstimateRequest {
    elements: Vec<estimate::Measured>,
    #[serde(default)]
    settings: estimate::Settings,
}

async fn create_sequence(
    Body(request): Body<SequenceRequest>,
) -> Result<Json<sequence::Sequence>, Failure> {
    sequence::validate(&request.elements).map_err(invalid)?;
    Ok(Json(sequence::sequence(request.elements.iter().collect())))
}

/// Reads the labour file each time, so an edited figure counts without a restart.
async fn create_estimate(
    State(labour_file): State<PathBuf>,
    Body(request): Body<EstimateRequest>,
) -> Result<Json<estimate::Estimate>, Failure> {
    let labour = labour::Labour::load(&labour_file)
        .map_err(|message| Failure(StatusCode::SERVICE_UNAVAILABLE, message))?;
    estimate::estimate(request.elements, request.settings, &labour)
        .map(Json)
        .map_err(invalid)
}

/// Model content is never logged.
async fn log(request: Request, next: Next) -> Response {
    let line = format!("{} {}", request.method(), request.uri().path());
    let started = Instant::now();
    let response = next.run(request).await;
    if line.contains(" /api/") {
        let took = started.elapsed().as_millis();
        println!("{line} {} {took} ms", response.status().as_u16());
    }
    response
}

/// A file or folder that ships beside the program, unless a variable says otherwise.
fn beside(variable: &str, name: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable) {
        return path.into();
    }
    let program = std::env::current_exe().unwrap_or_default();
    let shipped = program.with_file_name(name);
    let here = PathBuf::from(name);
    if !shipped.exists() && here.exists() {
        return here;
    }
    shipped
}

fn app(labour_file: PathBuf, web: PathBuf) -> Router {
    Router::new()
        .route("/api/health", get(|| async { env!("CARGO_PKG_VERSION") }))
        .route("/api/sequence", post(create_sequence))
        .route("/api/estimate", post(create_estimate))
        .with_state(labour_file)
        // A model at the viewer's element limit is larger than Axum's 2 MB default.
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .fallback_service(ServeDir::new(web))
        .layer(middleware::from_fn(log))
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let address = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:4000".into());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    println!("StrataIQ is running at http://{address}");
    let app = app(
        beside("LABOUR_FILE", "labour.csv"),
        beside("WEB_DIR", "web"),
    );
    axum::serve(listener, app).await
}

#[cfg(test)]
mod tests {
    use axum::body::{Body as Payload, to_bytes};
    use tower::ServiceExt;

    use super::*;

    async fn send(method: &str, path: &str, body: &str) -> (u16, String) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .body(Payload::from(body.to_owned()))
            .unwrap();
        let app = app("missing.csv".into(), "src".into());
        let response = app.oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(bytes.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn answers_health_checks_and_serves_the_viewer() {
        assert_eq!(send("GET", "/api/health", "").await.0, 200);
        assert_eq!(send("GET", "/main.rs", "").await.0, 200);
        assert_eq!(send("GET", "/../Cargo.toml", "").await.0, 404);
    }

    #[tokio::test]
    async fn explains_bad_requests() {
        let (status, body) = send("POST", "/api/sequence", "{").await;
        assert_eq!(status, 400);
        assert!(body.starts_with("{\"error\":"));
        let (status, body) = send("POST", "/api/sequence", r#"{"elements":[]}"#).await;
        assert_eq!(status, 422);
        assert!(body.contains("no elements"));
        let (status, body) = send("POST", "/api/estimate", r#"{"elements":[]}"#).await;
        assert_eq!(status, 503);
        assert!(body.contains("labour.example.csv"));
    }
}
