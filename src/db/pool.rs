use std::str::FromStr;

use sqlx::{
    postgres::{PgConnectOptions, PgPoolOptions},
    PgPool,
};

use crate::{
    config::Config,
    error::{AppError, AppResult},
};

const MAX_POOL_CONNECTIONS: u32 = 10;

/// Transaction poolers (PgBouncer, Supabase Supavisor :6543) reject server-side prepared statements, so the cache must be off.
pub fn build_connect_options(config: &Config) -> AppResult<PgConnectOptions> {
    let options = PgConnectOptions::from_str(&config.database_url)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(if config.db_disable_statement_cache {
        options.statement_cache_capacity(0)
    } else {
        options
    })
}

pub async fn create_pool(config: &Config) -> AppResult<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(MAX_POOL_CONNECTIONS)
        .connect_with(build_connect_options(config)?)
        .await?;
    Ok(pool)
}
