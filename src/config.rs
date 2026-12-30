use std::{net::SocketAddr, path::PathBuf};

use crate::constants::STUDIO_JOBS_QUEUE_NAME;

use axum::http::HeaderValue;

const DEFAULT_STORAGE_ROOT: &str = "/tmp/strataiq-storage";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required environment variable {0}")]
    Missing(&'static str),
    #[error("invalid value for environment variable {name}: {reason}")]
    Invalid { name: &'static str, reason: String },
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bind_addr: SocketAddr,
    pub database_url: String,
    pub db_disable_statement_cache: bool,
    pub redis_url: String,
    pub local_storage_root: PathBuf,
    pub public_base_url: String,
    pub studio_jobs_queue: String,
    pub conformance_command: Option<PathBuf>,
    pub hmac_secret: String,
    pub tenant_policy_path: String,
    pub cors_allowed_origin: HeaderValue,
}

fn required(name: &'static str) -> Result<String, ConfigError> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ConfigError::Missing(name)),
    }
}

fn optional(name: &'static str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

fn parse<T: std::str::FromStr>(name: &'static str, raw: &str) -> Result<T, ConfigError>
where
    T::Err: std::fmt::Display,
{
    raw.parse().map_err(|e: T::Err| ConfigError::Invalid {
        name,
        reason: e.to_string(),
    })
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            bind_addr: parse("BIND_ADDR", &optional("BIND_ADDR", "0.0.0.0:8080"))?,
            database_url: required("DATABASE_URL")?,
            db_disable_statement_cache: parse(
                "DB_DISABLE_STATEMENT_CACHE",
                &optional("DB_DISABLE_STATEMENT_CACHE", "false"),
            )?,
            redis_url: optional("REDIS_URL", "redis://localhost:6379"),
            local_storage_root: PathBuf::from(optional("LOCAL_STORAGE_ROOT", DEFAULT_STORAGE_ROOT)),
            public_base_url: optional("PUBLIC_BASE_URL", "http://localhost:8080"),
            studio_jobs_queue: optional("STUDIO_JOBS_QUEUE", STUDIO_JOBS_QUEUE_NAME),
            conformance_command: std::env::var("STUDIO_CONFORMANCE_CMD")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .map(PathBuf::from),
            hmac_secret: required("HMAC_SECRET")?,
            tenant_policy_path: optional("TENANT_POLICY_PATH", "config/tenant_policy.example.yaml"),
            cors_allowed_origin: parse(
                "CORS_ALLOWED_ORIGIN",
                &optional("CORS_ALLOWED_ORIGIN", "http://localhost:5173"),
            )?,
        })
    }

    pub fn for_testing() -> Self {
        Self {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            database_url: String::new(),
            db_disable_statement_cache: false,
            redis_url: "redis://127.0.0.1:1".to_owned(),
            local_storage_root: std::env::temp_dir().join("strataiq-test-storage"),
            public_base_url: "http://localhost:8080".to_owned(),
            studio_jobs_queue: STUDIO_JOBS_QUEUE_NAME.to_owned(),
            conformance_command: None,
            hmac_secret: "test-secret".to_owned(),
            tenant_policy_path: String::new(),
            cors_allowed_origin: HeaderValue::from_static("http://localhost:5173"),
        }
    }
}
