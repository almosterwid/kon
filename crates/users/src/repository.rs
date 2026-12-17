use chrono::{DateTime, Utc};
use neurovault_core::{AppError, AppResult, ThemePreference, UserProfile};
use neurovault_storage::{db_query_execute, db_query_fetch_optional, DbPool};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(FromRow)]
struct UserRow {
    id: String,
    email: String,
    display_name: String,
    google_sub: Option<String>,
    theme: String,
    reduced_motion: i64,
    created_at: String,
}

impl UserRow {
    fn into_profile(self) -> AppResult<UserProfile> {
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

#[derive(Clone)]
pub struct UserRepository {
    pool: DbPool,
}

impl UserRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn find_by_id(&self, user_id: Uuid) -> AppResult<Option<UserProfile>> {
        let row: Option<UserRow> = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, email, display_name, google_sub, theme, reduced_motion, created_at FROM users WHERE id = $1",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        row.map(UserRow::into_profile).transpose()
    }

    pub async fn update_preferences(
        &self,
        user_id: Uuid,
        theme: ThemePreference,
        reduced_motion: bool,
    ) -> AppResult<UserProfile> {
        let now = Utc::now().to_rfc3339();
        db_query_execute!(
            &self.pool,
            "UPDATE users SET theme = $1, reduced_motion = $2, updated_at = $3 WHERE id = $4",
            theme.as_str(),
            if reduced_motion { 1_i64 } else { 0_i64 },
            &now,
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        self.find_by_id(user_id)
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))
    }

    pub async fn update_display_name(
        &self,
        user_id: Uuid,
        display_name: &str,
    ) -> AppResult<UserProfile> {
        let now = Utc::now().to_rfc3339();
        db_query_execute!(
            &self.pool,
            "UPDATE users SET display_name = $1, updated_at = $2 WHERE id = $3",
            display_name,
            &now,
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        self.find_by_id(user_id)
            .await?
            .ok_or_else(|| AppError::not_found("User not found"))
    }
}
