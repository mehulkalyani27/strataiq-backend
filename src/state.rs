use std::sync::Arc;

use sqlx::PgPool;

use crate::{
    config::Config,
    error::{AppError, AppResult},
    services::storage::{LocalFsStorage, StorageProvider},
};

#[derive(Debug, Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub storage: Arc<dyn StorageProvider>,
    pool: Option<PgPool>,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        let storage = LocalFsStorage::new(
            config.local_storage_root.clone(),
            config.public_base_url.clone(),
        );
        Self {
            config: Arc::new(config),
            storage: Arc::new(storage),
            pool: None,
        }
    }

    pub fn with_pool(mut self, pool: PgPool) -> Self {
        self.pool = Some(pool);
        self
    }

    pub fn pool(&self) -> AppResult<&PgPool> {
        self.pool
            .as_ref()
            .ok_or_else(|| AppError::Unavailable("database is not configured".to_owned()))
    }
}
