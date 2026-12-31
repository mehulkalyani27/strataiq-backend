mod sequence;

use axum::{Json, Router, extract::DefaultBodyLimit, routing::post};
use serde::Deserialize;

#[derive(Deserialize)]
struct SequenceRequest {
    elements: Vec<sequence::Element>,
}

async fn create_sequence(Json(request): Json<SequenceRequest>) -> Json<sequence::Sequence> {
    Json(sequence::sequence(request.elements))
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let address = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:4000".into());
    let app = Router::new()
        .route("/api/sequence", post(create_sequence))
        // A model at the viewer's element limit is larger than Axum's 2 MB default.
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024));
    let listener = tokio::net::TcpListener::bind(&address).await?;
    println!("strataiq-backend listening on http://{address}");
    axum::serve(listener, app).await
}
