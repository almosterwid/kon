use chrono::{DateTime, Utc};
use neurovault_core::{AppError, AppResult, ThemePreference, UserProfile};
use neurovault_storage::{db_query_execute, db_query_fetch_optional, DbPool};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(FromRow)]
pub struct AuthUserRecord {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub password_hash: Option<String>,
    pub google_sub: Option<String>,
    pub theme: String,
    pub reduced_motion: i64,
    pub created_at: String,
}

impl AuthUserRecord {
    pub fn into_profile(self) -> AppResult<UserProfile> {
        Ok(UserProfile {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            email: self.email,
            display_name: self.display_name,
            theme: ThemePreference::from_str_lossy(&self.theme),
            reduced_motion: self.reduced_motion != 0,
            google_connected: self.google_sub.is_some(),
            created_at: DateTime::parse_from_rfc3339(&self.created_at)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        })
    }
}

#[derive(FromRow)]
pub struct SessionRecord {
    pub user_id: String,
    pub expires_at: String,
}

#[derive(Clone)]
pub struct AuthRepository {
    pool: DbPool,
}

impl AuthRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn find_user_by_email(&self, email: &str) -> AppResult<Option<AuthUserRecord>> {
        db_query_fetch_optional!(
            &self.pool,
            "SELECT id, email, display_name, password_hash, google_sub, theme, reduced_motion, created_at FROM users WHERE email = $1",
            email,
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn find_user_by_id(&self, user_id: Uuid) -> AppResult<Option<AuthUserRecord>> {
        db_query_fetch_optional!(
            &self.pool,
            "SELECT id, email, display_name, password_hash, google_sub, theme, reduced_motion, created_at FROM users WHERE id = $1",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn find_user_by_google_sub(
        &self,
        google_sub: &str,
    ) -> AppResult<Option<AuthUserRecord>> {
        db_query_fetch_optional!(
            &self.pool,
            "SELECT id, email, display_name, password_hash, google_sub, theme, reduced_motion, created_at FROM users WHERE google_sub = $1",
            google_sub,
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn create_user(
        &self,
        email: &str,
        display_name: &str,
        password_hash: Option<&str>,
        google_sub: Option<&str>,
    ) -> AppResult<AuthUserRecord> {
        let id = Uuid::new_v4();
        let now = Utc::now().to_rfc3339();
        db_query_execute!(
            &self.pool,
            "INSERT INTO users (id, email, display_name, password_hash, google_sub, theme, reduced_motion, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            id.to_string(),
            email,
            display_name,
            password_hash,
            google_sub,
            "midnight",
            0_i64,
            &now,
            &now,
        )
        .map_err(|e| {
            let msg = e.to_string();
            if msg.contains("UNIQUE") || msg.contains("unique") {
                AppError::conflict("An account with this email already exists")
            } else {
                AppError::storage(msg)
            }
        })?;

        self.find_user_by_id(id)
            .await?
            .ok_or_else(|| AppError::storage("Created user could not be reloaded"))
    }

    pub async fn link_google_sub(&self, user_id: Uuid, google_sub: &str) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        db_query_execute!(
            &self.pool,
            "UPDATE users SET google_sub = $1, updated_at = $2 WHERE id = $3",
            google_sub,
            &now,
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn create_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> AppResult<()> {
        let id = Uuid::new_v4();
        let now = Utc::now().to_rfc3339();
        db_query_execute!(
            &self.pool,
            "INSERT INTO sessions (id, user_id, token_hash, expires_at, created_at) VALUES ($1, $2, $3, $4, $5)",
            id.to_string(),
            user_id.to_string(),
            token_hash,
            expires_at.to_rfc3339(),
            &now,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn find_session(&self, token_hash: &str) -> AppResult<Option<SessionRecord>> {
        db_query_fetch_optional!(
            &self.pool,
            "SELECT user_id, expires_at FROM sessions WHERE token_hash = $1",
            token_hash,
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn delete_session(&self, token_hash: &str) -> AppResult<()> {
        db_query_execute!(
            &self.pool,
            "DELETE FROM sessions WHERE token_hash = $1",
            token_hash,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }
}
