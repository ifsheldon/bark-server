use async_trait::async_trait;
use sqlx::{sqlite::SqliteConnectOptions, SqlitePool};
use std::path::Path;
use std::str::FromStr;

// Corresponds to Go: database/mysql.go (SQL RDBMS implementation; ported to SQLite)
use super::Database;

pub struct SqliteDb {
    pool: SqlitePool,
}

impl SqliteDb {
    pub async fn open<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let db_url = format!("sqlite://{}", path.as_ref().to_string_lossy());
        let opts = SqliteConnectOptions::from_str(&db_url)?.create_if_missing(true);
        let pool = SqlitePool::connect_with(opts).await?;
        // init schema
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS devices (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                key TEXT NOT NULL UNIQUE,
                token TEXT NOT NULL
            );
            "#,
        )
        .execute(&pool)
        .await?;
        Ok(Self { pool })
    }
}

#[async_trait]
impl Database for SqliteDb {
    async fn count_all(&self) -> anyhow::Result<i64> {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(1) FROM devices")
            .fetch_one(&self.pool)
            .await?;
        Ok(count)
    }

    async fn device_token_by_key(&self, key: &str) -> anyhow::Result<String> {
        let row = sqlx::query_as::<_, (String,)>("SELECT token FROM devices WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        if let Some((token,)) = row {
            if token.is_empty() {
                anyhow::bail!("device token invalid");
            }
            Ok(token)
        } else {
            anyhow::bail!("failed to get [{}] device token from database", key)
        }
    }

    async fn save_device_token_by_key(
        &self,
        key: Option<&str>,
        token: &str,
    ) -> anyhow::Result<String> {
        let mut k = key
            .map(|s| s.to_string())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        if key.is_none() {
            // insert new
            sqlx::query("INSERT INTO devices(key, token) VALUES(?, ?)")
                .bind(&k)
                .bind(token)
                .execute(&self.pool)
                .await?;
        } else {
            // upsert: try update, if no rows affected then insert
            let res = sqlx::query("UPDATE devices SET token = ? WHERE key = ?")
                .bind(token)
                .bind(&k)
                .execute(&self.pool)
                .await?;
            if res.rows_affected() == 0 {
                // key not found, treat as new
                k = uuid::Uuid::new_v4().simple().to_string();
                sqlx::query("INSERT INTO devices(key, token) VALUES(?, ?)")
                    .bind(&k)
                    .bind(token)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(k)
    }
}

#[cfg(all(test, feature = "sqlite"))]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_sqlite_crud() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bark_test.sqlite");
        let db = SqliteDb::open(&path).await.unwrap();

        let key = db.save_device_token_by_key(None, "tok1").await.unwrap();
        assert!(!key.is_empty());

        let tok = db.device_token_by_key(&key).await.unwrap();
        assert_eq!(tok, "tok1");

        let key2 = db
            .save_device_token_by_key(Some(&key), "tok2")
            .await
            .unwrap();
        assert_eq!(key2, key);
        let tok = db.device_token_by_key(&key).await.unwrap();
        assert_eq!(tok, "tok2");

        let cnt = db.count_all().await.unwrap();
        assert_eq!(cnt, 1);

        let _ = db
            .save_device_token_by_key(Some(&key), "")
            .await
            .unwrap();
        let err = db.device_token_by_key(&key).await.err().unwrap();
        assert!(err.to_string().contains("invalid"));
    }
}
