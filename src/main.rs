use strataiq_backend::{build_router, config::Config, state::AppState};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();
    let config = Config::from_env()?;
    let mut state = AppState::new(config.clone());
    if !config.database_url.is_empty() {
        state = state.with_pool(strataiq_backend::db::pool::create_lazy_pool(&config)?);
    }
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    tracing::info!(addr = %config.bind_addr, "strataiq-backend listening");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}
