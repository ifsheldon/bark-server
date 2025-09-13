use std::sync::Arc;

// Corresponds to Go: database/database.go (Database interface)
use async_trait::async_trait;

#[async_trait]
pub trait Database: Send + Sync + 'static {
    async fn count_all(&self) -> anyhow::Result<i64>;
    #[allow(dead_code)]
    async fn device_token_by_key(&self, key: &str) -> anyhow::Result<String>;
    async fn save_device_token_by_key(
        &self,
        key: Option<&str>,
        token: &str,
    ) -> anyhow::Result<String>;
}

pub type DynDb = Arc<dyn Database>;

#[cfg(not(feature = "sqlite"))]
pub mod sleddb;

#[cfg(feature = "sqlite")]
pub mod sqlitedb;
