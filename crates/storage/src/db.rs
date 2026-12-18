use std::str::FromStr;

use neurovault_core::{AppError, AppResult};
use sqlx::{
    postgres::PgPoolOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
    PgPool, SqlitePool,
};
use tracing::info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbBackend {
    Sqlite,
    Postgres,
}

#[derive(Clone)]
pub enum DbPool {
    Sqlite(SqlitePool),
    Postgres(PgPool),
}

impl DbPool {
    pub async fn connect(database_url: &str) -> AppResult<Self> {
        Self::connect_with_pool_size(database_url, 8).await
    }

    pub async fn connect_with_pool_size(
        database_url: &str,
        pg_max_connections: u32,
    ) -> AppResult<Self> {
        if database_url.starts_with("postgres://") || database_url.starts_with("postgresql://") {
            info!(
                max_connections = pg_max_connections,
                "Connecting to PostgreSQL database"
            );
            let mut last_err = String::new();
            for attempt in 1..=8 {
                match PgPoolOptions::new()
                    .max_connections(pg_max_connections)
                    .min_connections(0)
                    .idle_timeout(std::time::Duration::from_secs(60))
                    .connect(database_url)
                    .await
                {
                    Ok(pool) => return Ok(Self::Postgres(pool)),
                    Err(e) => {
                        last_err = e.to_string();
                        if attempt < 8 {
                            tracing::warn!(
                                attempt,
                                error = %last_err,
                                "PostgreSQL not ready yet, retrying in 1.5s"
                            );
                            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                        }
                    }
                }
            }
            Err(AppError::storage(format!(
                "Failed to connect to PostgreSQL after retries: {last_err}"
            )))
        } else {
            info!(url = %database_url, "Connecting to SQLite database");
            let opts = SqliteConnectOptions::from_str(database_url)
                .map_err(|e| AppError::storage(format!("Invalid SQLite URL: {e}")))?
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .foreign_keys(true);
            let pool = SqlitePoolOptions::new()
                .max_connections(8)
                .connect_with(opts)
                .await
                .map_err(|e| AppError::storage(format!("Failed to connect to SQLite: {e}")))?;
            Ok(Self::Sqlite(pool))
        }
    }

    pub fn backend(&self) -> DbBackend {
        match self {
            Self::Sqlite(_) => DbBackend::Sqlite,
            Self::Postgres(_) => DbBackend::Postgres,
        }
    }

    pub async fn migrate(&self) -> AppResult<()> {
        match self {
            Self::Sqlite(pool) => {
                sqlx::migrate!("./migrations/sqlite")
                    .run(pool)
                    .await
                    .map_err(|e| AppError::storage(format!("SQLite migration failed: {e}")))?;
                info!("SQLite migrations applied");
            }
            Self::Postgres(pool) => {
                sqlx::migrate!("./migrations/postgres")
                    .run(pool)
                    .await
                    .map_err(|e| AppError::storage(format!("PostgreSQL migration failed: {e}")))?;
                info!("PostgreSQL migrations applied");
            }
        }
        Ok(())
    }
}

/// Dispatch helper macro for running identical SQLx queries cleanly against either SQLite or PostgreSQL.
#[macro_export]
macro_rules! db_query_fetch_all {
    ($pool:expr, $sql:expr $(, $arg:expr)* $(,)?) => {{
        match $pool {
            $crate::DbPool::Sqlite(p) => {
                sqlx::query_as($sql)$(.bind($arg))*.fetch_all(p).await
            }
            $crate::DbPool::Postgres(p) => {
                sqlx::query_as($sql)$(.bind($arg))*.fetch_all(p).await
            }
        }
    }};
}

#[macro_export]
macro_rules! db_query_fetch_optional {
    ($pool:expr, $sql:expr $(, $arg:expr)* $(,)?) => {{
        match $pool {
            $crate::DbPool::Sqlite(p) => {
                sqlx::query_as($sql)$(.bind($arg))*.fetch_optional(p).await
            }
            $crate::DbPool::Postgres(p) => {
                sqlx::query_as($sql)$(.bind($arg))*.fetch_optional(p).await
            }
        }
    }};
}

#[macro_export]
macro_rules! db_query_execute {
    ($pool:expr, $sql:expr $(, $arg:expr)* $(,)?) => {{
        match $pool {
            $crate::DbPool::Sqlite(p) => {
                sqlx::query($sql)$(.bind($arg))*.execute(p).await.map(|r| r.rows_affected())
            }
            $crate::DbPool::Postgres(p) => {
                sqlx::query($sql)$(.bind($arg))*.execute(p).await.map(|r| r.rows_affected())
            }
        }
    }};
}

#[macro_export]
macro_rules! db_query_scalar {
    ($pool:expr, $sql:expr $(, $arg:expr)* $(,)?) => {{
        match $pool {
            $crate::DbPool::Sqlite(p) => {
                sqlx::query_scalar($sql)$(.bind($arg))*.fetch_one(p).await
            }
            $crate::DbPool::Postgres(p) => {
                sqlx::query_scalar($sql)$(.bind($arg))*.fetch_one(p).await
            }
        }
    }};
}
