use chrono::{DateTime, Utc};
use neurovault_core::{
    events::{DomainEvent, EventBus},
    AppError, AppResult, BackgroundJobStatus,
};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{db_query_execute, db_query_fetch_all, DbPool};

#[derive(FromRow)]
struct JobRow {
    id: String,
    user_id: String,
    kind: String,
    label: String,
    state: String,
    progress: i64,
    detail: String,
    created_at: String,
    updated_at: String,
}

impl JobRow {
    fn into_model(self) -> AppResult<BackgroundJobStatus> {
        Ok(BackgroundJobStatus {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            user_id: Uuid::parse_str(&self.user_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            kind: self.kind,
            label: self.label,
            state: self.state,
            progress: self.progress.clamp(0, 100) as u8,
            detail: self.detail,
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
pub struct JobStore {
    pool: DbPool,
    bus: EventBus,
}

impl JobStore {
    pub fn new(pool: DbPool, bus: EventBus) -> Self {
        Self { pool, bus }
    }

    pub async fn create(
        &self,
        user_id: Uuid,
        kind: &str,
        label: &str,
        detail: &str,
    ) -> AppResult<BackgroundJobStatus> {
        let now = Utc::now();
        let job = BackgroundJobStatus {
            id: Uuid::new_v4(),
            user_id,
            kind: kind.to_string(),
            label: label.to_string(),
            state: "running".to_string(),
            progress: 5,
            detail: detail.to_string(),
            created_at: now,
            updated_at: now,
        };
        db_query_execute!(
            &self.pool,
            "INSERT INTO background_jobs (id, user_id, kind, label, state, progress, detail, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            job.id.to_string(),
            job.user_id.to_string(),
            &job.kind,
            &job.label,
            &job.state,
            i64::from(job.progress),
            &job.detail,
            job.created_at.to_rfc3339(),
            job.updated_at.to_rfc3339(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        self.bus.publish(DomainEvent::JobUpdated(job.clone()));
        Ok(job)
    }

    pub async fn update(
        &self,
        job: &mut BackgroundJobStatus,
        state: &str,
        progress: u8,
        detail: impl Into<String>,
    ) -> AppResult<()> {
        job.state = state.to_string();
        job.progress = progress.min(100);
        job.detail = detail.into();
        job.updated_at = Utc::now();

        db_query_execute!(
            &self.pool,
            "UPDATE background_jobs SET state = $1, progress = $2, detail = $3, updated_at = $4 WHERE id = $5",
            &job.state,
            i64::from(job.progress),
            &job.detail,
            job.updated_at.to_rfc3339(),
            job.id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        self.bus.publish(DomainEvent::JobUpdated(job.clone()));
        Ok(())
    }

    pub async fn list_recent(
        &self,
        user_id: Uuid,
        limit: i64,
    ) -> AppResult<Vec<BackgroundJobStatus>> {
        let rows: Vec<JobRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, user_id, kind, label, state, progress, detail, created_at, updated_at FROM background_jobs WHERE user_id = $1 ORDER BY updated_at DESC LIMIT $2",
            user_id.to_string(),
            limit,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        rows.into_iter().map(JobRow::into_model).collect()
    }
}
