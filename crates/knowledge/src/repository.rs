use chrono::{DateTime, Utc};
use neurovault_core::{
    AppError, AppResult, KnowledgeItem, SourceKind, VaultStats, VerificationStatus,
};
use neurovault_storage::{
    db_query_execute, db_query_fetch_all, db_query_fetch_optional, db_query_scalar, DbPool,
};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(FromRow)]
struct KnowledgeRow {
    id: String,
    user_id: String,
    title: String,
    content: String,
    summary: Option<String>,
    source_kind: String,
    source_url: Option<String>,
    source_label: Option<String>,
    tags_json: String,
    verification_status: String,
    linked_count: i64,
    created_at: String,
    updated_at: String,
}

impl KnowledgeRow {
    fn into_model(self) -> AppResult<KnowledgeItem> {
        let tags: Vec<String> = serde_json::from_str(&self.tags_json).unwrap_or_default();
        Ok(KnowledgeItem {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            user_id: Uuid::parse_str(&self.user_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            title: self.title,
            content: self.content,
            summary: self.summary,
            source_kind: SourceKind::from_str_lossy(&self.source_kind),
            source_url: self.source_url,
            source_label: self.source_label,
            tags,
            verification_status: VerificationStatus::from_str_lossy(&self.verification_status),
            linked_count: self.linked_count,
            created_at: DateTime::parse_from_rfc3339(&self.created_at)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
            updated_at: DateTime::parse_from_rfc3339(&self.updated_at)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        })
    }
}

#[derive(Clone)]
pub struct KnowledgeRepository {
    pool: DbPool,
}

impl KnowledgeRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn list_for_user(&self, user_id: Uuid) -> AppResult<Vec<KnowledgeItem>> {
        let rows: Vec<KnowledgeRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT k.id, k.user_id, k.title, k.content, k.summary, k.source_kind, k.source_url, k.source_label, k.tags_json, k.verification_status, \
             COALESCE((SELECT COUNT(*) FROM graph_edges e JOIN graph_nodes n ON (e.source_id = n.id OR e.target_id = n.id) WHERE n.knowledge_item_id = k.id), 0) AS linked_count, \
             k.created_at, k.updated_at \
             FROM knowledge_items k WHERE k.user_id = $1 ORDER BY k.updated_at DESC",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        rows.into_iter().map(KnowledgeRow::into_model).collect()
    }

    pub async fn find_by_id(
        &self,
        user_id: Uuid,
        item_id: Uuid,
    ) -> AppResult<Option<KnowledgeItem>> {
        let row: Option<KnowledgeRow> = db_query_fetch_optional!(
            &self.pool,
            "SELECT k.id, k.user_id, k.title, k.content, k.summary, k.source_kind, k.source_url, k.source_label, k.tags_json, k.verification_status, \
             COALESCE((SELECT COUNT(*) FROM graph_edges e JOIN graph_nodes n ON (e.source_id = n.id OR e.target_id = n.id) WHERE n.knowledge_item_id = k.id), 0) AS linked_count, \
             k.created_at, k.updated_at \
             FROM knowledge_items k WHERE k.user_id = $1 AND k.id = $2",
            user_id.to_string(),
            item_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        row.map(KnowledgeRow::into_model).transpose()
    }

    pub async fn insert(&self, item: &KnowledgeItem) -> AppResult<()> {
        let tags_json = serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".into());
        db_query_execute!(
            &self.pool,
            "INSERT INTO knowledge_items (id, user_id, title, content, summary, source_kind, source_url, source_label, tags_json, verification_status, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            item.id.to_string(),
            item.user_id.to_string(),
            &item.title,
            &item.content,
            &item.summary,
            item.source_kind.as_str(),
            &item.source_url,
            &item.source_label,
            tags_json,
            item.verification_status.as_str(),
            item.created_at.to_rfc3339(),
            item.updated_at.to_rfc3339(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn update(&self, item: &KnowledgeItem) -> AppResult<()> {
        let tags_json = serde_json::to_string(&item.tags).unwrap_or_else(|_| "[]".into());
        db_query_execute!(
            &self.pool,
            "UPDATE knowledge_items SET title = $1, content = $2, summary = $3, source_url = $4, source_label = $5, tags_json = $6, updated_at = $7 WHERE id = $8 AND user_id = $9",
            &item.title,
            &item.content,
            &item.summary,
            &item.source_url,
            &item.source_label,
            tags_json,
            item.updated_at.to_rfc3339(),
            item.id.to_string(),
            item.user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn update_verification_status(
        &self,
        user_id: Uuid,
        item_id: Uuid,
        status: VerificationStatus,
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        db_query_execute!(
            &self.pool,
            "UPDATE knowledge_items SET verification_status = $1, updated_at = $2 WHERE id = $3 AND user_id = $4",
            status.as_str(),
            &now,
            item_id.to_string(),
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        db_query_execute!(
            &self.pool,
            "UPDATE graph_nodes SET verification_status = $1, updated_at = $2 WHERE knowledge_item_id = $3 AND user_id = $4",
            status.as_str(),
            &now,
            item_id.to_string(),
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn delete(&self, user_id: Uuid, item_id: Uuid) -> AppResult<()> {
        db_query_execute!(
            &self.pool,
            "DELETE FROM graph_nodes WHERE user_id = $1 AND knowledge_item_id = $2",
            user_id.to_string(),
            item_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        db_query_execute!(
            &self.pool,
            "DELETE FROM knowledge_items WHERE user_id = $1 AND id = $2",
            user_id.to_string(),
            item_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        // Clean up any auto-created source/concept nodes left completely disconnected
        db_query_execute!(
            &self.pool,
            "DELETE FROM graph_nodes WHERE user_id = $1 AND knowledge_item_id IS NULL AND NOT EXISTS (SELECT 1 FROM graph_edges e WHERE e.source_id = graph_nodes.id OR e.target_id = graph_nodes.id)",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn stats(&self, user_id: Uuid) -> AppResult<VaultStats> {
        let uid = user_id.to_string();
        let total_items: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM knowledge_items WHERE user_id = $1",
            &uid,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let total_nodes: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM graph_nodes WHERE user_id = $1",
            &uid,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let total_edges: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM graph_edges WHERE user_id = $1",
            &uid,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let verified_claims: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM verification_claims c JOIN verification_runs r ON c.run_id = r.id WHERE r.user_id = $1 AND c.verdict = 'supported'",
            &uid,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let disputed_claims: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM verification_claims c JOIN verification_runs r ON c.run_id = r.id WHERE r.user_id = $1 AND c.verdict = 'disputed'",
            &uid,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let unchecked_items: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM knowledge_items WHERE user_id = $1 AND verification_status = 'unchecked'",
            &uid,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        Ok(VaultStats {
            total_items,
            total_nodes,
            total_edges,
            verified_claims,
            disputed_claims,
            unchecked_items,
        })
    }
}
