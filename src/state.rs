use std::sync::Arc;

use crate::{
    config::Config,
    services::storage::{LocalFsStorage, StorageProvider},
};

#[derive(Debug, Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub storage: Arc<dyn StorageProvider>,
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
        }
    }
}
