use std::path::Path;

use async_trait::async_trait;
use sled::{Config, Db, IVec, Tree};

// Corresponds to Go: database/bbolt.go (BboltDB implementation)
use super::Database;

pub struct SledDb {
    _db: Db,
    devices: Tree,
}

impl SledDb {
    pub fn open<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let db = Config::default().path(path).open()?;
        let devices = db.open_tree("devices")?;
        Ok(Self { _db: db, devices })
    }
}

#[async_trait]
impl Database for SledDb {
    async fn count_all(&self) -> anyhow::Result<i64> {
        // Sled iterators are sync; small datasets expected here.
        Ok(self.devices.len() as i64)
    }

    async fn device_token_by_key(&self, key: &str) -> anyhow::Result<String> {
        match self.devices.get(key.as_bytes())? {
            Some(v) => {
                let s = String::from_utf8(v.to_vec())?;
                if s.is_empty() {
                    anyhow::bail!("device token invalid");
                }
                Ok(s)
            }
            None => anyhow::bail!("failed to get [{}] device token from database", key),
        }
    }

    async fn save_device_token_by_key(
        &self,
        key: Option<&str>,
        token: &str,
    ) -> anyhow::Result<String> {
        // Generate new key when key missing or not found
        let mut k = key
            .map(|s| s.to_string())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        if let Some(exists) = key {
            if self.devices.get(exists.as_bytes())?.is_none() {
                k = uuid::Uuid::new_v4().simple().to_string();
            }
        }
        self.devices
            .insert(k.as_bytes(), IVec::from(token.as_bytes()))?;
        self.devices.flush()?;
        Ok(k)
    }
}
