use chrono::{DateTime, Utc};
use neurovault_core::{AppError, AppResult, ProviderConfigPublic, ProviderKind};
use neurovault_storage::{db_query_execute, db_query_fetch_all, db_query_fetch_optional, DbPool};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, FromRow)]
pub struct ProviderConfigRecord {
    pub id: String,
    pub user_id: String,
    pub kind: String,
    pub display_name: String,
    pub base_url: String,
    pub model_name: String,
    pub encrypted_api_key: Option<String>,
    pub key_hint: Option<String>,
    pub is_default: i64,
    pub updated_at: String,
}

impl ProviderConfigRecord {
    pub fn into_public(self) -> AppResult<ProviderConfigPublic> {
        Ok(ProviderConfigPublic {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            kind: ProviderKind::from_str_lossy(&self.kind),
            display_name: self.display_name,
            base_url: self.base_url,
            model_name: self.model_name,
            is_default: self.is_default != 0,
            has_api_key: self.encrypted_api_key.is_some(),
            key_hint: self.key_hint,
            updated_at: DateTime::parse_from_rfc3339(&self.updated_at)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        })
    }
}

#[derive(Clone)]
pub struct ProviderRepository {
    pool: DbPool,
}

impl ProviderRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn list_for_user(&self, user_id: Uuid) -> AppResult<Vec<ProviderConfigRecord>> {
        db_query_fetch_all!(
            &self.pool,
            "SELECT id, user_id, kind, display_name, base_url, model_name, encrypted_api_key, key_hint, is_default, updated_at FROM provider_configs WHERE user_id = $1 ORDER BY is_default DESC, updated_at DESC",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn find_by_kind(
        &self,
        user_id: Uuid,
        kind: ProviderKind,
    ) -> AppResult<Option<ProviderConfigRecord>> {
        db_query_fetch_optional!(
            &self.pool,
            "SELECT id, user_id, kind, display_name, base_url, model_name, encrypted_api_key, key_hint, is_default, updated_at FROM provider_configs WHERE user_id = $1 AND kind = $2 LIMIT 1",
            user_id.to_string(),
            kind.as_str(),
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn find_by_id(
        &self,
        user_id: Uuid,
        config_id: Uuid,
    ) -> AppResult<Option<ProviderConfigRecord>> {
        db_query_fetch_optional!(
            &self.pool,
            "SELECT id, user_id, kind, display_name, base_url, model_name, encrypted_api_key, key_hint, is_default, updated_at FROM provider_configs WHERE user_id = $1 AND id = $2",
            user_id.to_string(),
            config_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))
    }

    pub async fn clear_default_llm(&self, user_id: Uuid) -> AppResult<()> {
        db_query_execute!(
            &self.pool,
            "UPDATE provider_configs SET is_default = 0 WHERE user_id = $1 AND kind != 'firecrawl'",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert(
        &self,
        user_id: Uuid,
        kind: ProviderKind,
        display_name: &str,
        base_url: &str,
        model_name: &str,
        encrypted_api_key: Option<String>,
        key_hint: Option<String>,
        is_default: bool,
    ) -> AppResult<ProviderConfigRecord> {
        let now = Utc::now().to_rfc3339();
        if let Some(existing) = self.find_by_kind(user_id, kind).await? {
            let final_enc = encrypted_api_key.or(existing.encrypted_api_key);
            let final_hint = key_hint.or(existing.key_hint);
            db_query_execute!(
                &self.pool,
                "UPDATE provider_configs SET display_name = $1, base_url = $2, model_name = $3, encrypted_api_key = $4, key_hint = $5, is_default = $6, updated_at = $7 WHERE id = $8",
                display_name,
                base_url,
                model_name,
                final_enc,
                final_hint,
                if is_default { 1_i64 } else { 0_i64 },
                &now,
                &existing.id,
            )
            .map_err(|e| AppError::storage(e.to_string()))?;

            let uid =
                Uuid::parse_str(&existing.id).map_err(|e| AppError::storage(e.to_string()))?;
            self.find_by_id(user_id, uid)
                .await?
                .ok_or_else(|| AppError::storage("Updated provider config missing"))
        } else {
            let id = Uuid::new_v4();
            db_query_execute!(
                &self.pool,
                "INSERT INTO provider_configs (id, user_id, kind, display_name, base_url, model_name, encrypted_api_key, key_hint, is_default, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
                id.to_string(),
                user_id.to_string(),
                kind.as_str(),
                display_name,
                base_url,
                model_name,
                encrypted_api_key,
                key_hint,
                if is_default { 1_i64 } else { 0_i64 },
                &now,
                &now,
            )
            .map_err(|e| AppError::storage(e.to_string()))?;

            self.find_by_id(user_id, id)
                .await?
                .ok_or_else(|| AppError::storage("Inserted provider config missing"))
        }
    }

    pub async fn delete(&self, user_id: Uuid, config_id: Uuid) -> AppResult<()> {
        db_query_execute!(
            &self.pool,
            "DELETE FROM provider_configs WHERE user_id = $1 AND id = $2",
            user_id.to_string(),
            config_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }
}
