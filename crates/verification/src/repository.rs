use chrono::{DateTime, Utc};
use neurovault_core::{
    AppError, AppResult, ClaimVerdict, EvidenceCitation, ReviewDecision, VerificationClaim,
    VerificationRun,
};
use neurovault_storage::{db_query_execute, db_query_fetch_all, db_query_fetch_optional, DbPool};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(FromRow)]
struct RunRow {
    id: String,
    user_id: String,
    knowledge_item_id: Option<String>,
    knowledge_title: String,
    topic: Option<String>,
    provider_name: String,
    model_name: String,
    status: String,
    created_at: String,
    completed_at: Option<String>,
}

#[derive(FromRow)]
struct ClaimRow {
    id: String,
    run_id: String,
    knowledge_item_id: String,
    claim_text: String,
    search_queries_json: String,
    verdict: String,
    confidence: f64,
    rationale: String,
    citations_json: String,
    user_decision: String,
    user_note: Option<String>,
    checked_at: String,
}

impl ClaimRow {
    fn into_model(self) -> AppResult<VerificationClaim> {
        let search_queries: Vec<String> =
            serde_json::from_str(&self.search_queries_json).unwrap_or_default();
        let citations: Vec<EvidenceCitation> =
            serde_json::from_str(&self.citations_json).unwrap_or_default();
        Ok(VerificationClaim {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            run_id: Uuid::parse_str(&self.run_id).map_err(|e| AppError::storage(e.to_string()))?,
            knowledge_item_id: Uuid::parse_str(&self.knowledge_item_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            claim_text: self.claim_text,
            search_queries,
            verdict: ClaimVerdict::from_str_lossy(&self.verdict),
            confidence: self.confidence as f32,
            rationale: self.rationale,
            citations,
            user_decision: ReviewDecision::from_str_lossy(&self.user_decision),
            user_note: self.user_note,
            checked_at: DateTime::parse_from_rfc3339(&self.checked_at)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        })
    }
}

#[derive(Clone)]
pub struct VerificationRepository {
    pool: DbPool,
}

impl VerificationRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn insert_run(&self, run: &VerificationRun) -> AppResult<()> {
        db_query_execute!(
            &self.pool,
            "INSERT INTO verification_runs (id, user_id, knowledge_item_id, knowledge_title, topic, provider_name, model_name, status, created_at, completed_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            run.id.to_string(),
            run.user_id.to_string(),
            run.knowledge_item_id.map(|u| u.to_string()),
            &run.knowledge_title,
            &run.topic,
            &run.provider_name,
            &run.model_name,
            &run.status,
            run.created_at.to_rfc3339(),
            run.completed_at.map(|d| d.to_rfc3339()),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        for claim in &run.claims {
            self.insert_claim(claim).await?;
        }
        Ok(())
    }

    pub async fn insert_claim(&self, claim: &VerificationClaim) -> AppResult<()> {
        let queries_json =
            serde_json::to_string(&claim.search_queries).unwrap_or_else(|_| "[]".into());
        let cites_json = serde_json::to_string(&claim.citations).unwrap_or_else(|_| "[]".into());
        db_query_execute!(
            &self.pool,
            "INSERT INTO verification_claims (id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            claim.id.to_string(),
            claim.run_id.to_string(),
            claim.knowledge_item_id.to_string(),
            &claim.claim_text,
            queries_json,
            claim.verdict.as_str(),
            f64::from(claim.confidence),
            &claim.rationale,
            cites_json,
            claim.user_decision.as_str(),
            &claim.user_note,
            claim.checked_at.to_rfc3339(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn list_runs(&self, user_id: Uuid) -> AppResult<Vec<VerificationRun>> {
        let run_rows: Vec<RunRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, user_id, knowledge_item_id, knowledge_title, topic, provider_name, model_name, status, created_at, completed_at FROM verification_runs WHERE user_id = $1 ORDER BY created_at DESC LIMIT 40",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let mut runs = Vec::with_capacity(run_rows.len());
        for row in run_rows {
            let claims = self.list_claims_for_run(&row.id).await?;
            runs.push(VerificationRun {
                id: Uuid::parse_str(&row.id).map_err(|e| AppError::storage(e.to_string()))?,
                user_id: Uuid::parse_str(&row.user_id)
                    .map_err(|e| AppError::storage(e.to_string()))?,
                knowledge_item_id: row
                    .knowledge_item_id
                    .as_deref()
                    .map(Uuid::parse_str)
                    .transpose()
                    .map_err(|e| AppError::storage(e.to_string()))?,
                knowledge_title: row.knowledge_title,
                topic: row.topic,
                provider_name: row.provider_name,
                model_name: row.model_name,
                status: row.status,
                claims,
                created_at: DateTime::parse_from_rfc3339(&row.created_at)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                completed_at: row
                    .completed_at
                    .as_deref()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc)),
            });
        }
        Ok(runs)
    }

    pub async fn list_claims_for_run(&self, run_id: &str) -> AppResult<Vec<VerificationClaim>> {
        let rows: Vec<ClaimRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at FROM verification_claims WHERE run_id = $1 ORDER BY checked_at DESC",
            run_id,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        rows.into_iter().map(ClaimRow::into_model).collect()
    }

    pub async fn list_claims_for_item(&self, item_id: Uuid) -> AppResult<Vec<VerificationClaim>> {
        let rows: Vec<ClaimRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at FROM verification_claims WHERE knowledge_item_id = $1 ORDER BY checked_at DESC",
            item_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        rows.into_iter().map(ClaimRow::into_model).collect()
    }

    pub async fn update_claim_review(
        &self,
        claim_id: Uuid,
        decision: ReviewDecision,
        verdict: Option<ClaimVerdict>,
        edited_claim_text: Option<&str>,
        user_note: Option<&str>,
    ) -> AppResult<VerificationClaim> {
        let existing: ClaimRow = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at FROM verification_claims WHERE id = $1",
            claim_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?
        .ok_or_else(|| AppError::not_found("Verification claim not found"))?;

        let new_verdict = verdict
            .map(|v| v.as_str().to_string())
            .unwrap_or(existing.verdict);
        let new_text = edited_claim_text
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or(existing.claim_text);
        let new_note = user_note.map(ToString::to_string).or(existing.user_note);

        db_query_execute!(
            &self.pool,
            "UPDATE verification_claims SET user_decision = $1, verdict = $2, claim_text = $3, user_note = $4 WHERE id = $5",
            decision.as_str(),
            &new_verdict,
            &new_text,
            &new_note,
            claim_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let reloaded: ClaimRow = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, run_id, knowledge_item_id, claim_text, search_queries_json, verdict, confidence, rationale, citations_json, user_decision, user_note, checked_at FROM verification_claims WHERE id = $1",
            claim_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?
        .ok_or_else(|| AppError::not_found("Verification claim not found after update"))?;

        reloaded.into_model()
    }
}
