use std::sync::Arc;

use chrono::Utc;
use neurovault_ai_providers::LlmProvider;
use neurovault_core::{
    events::{DomainEvent, EventBus},
    AppResult, ClaimVerdict, KnowledgeItem, ReviewDecision, SmartSearchMode, SmartWebCheckResult,
    VerificationClaim, VerificationRun, VerificationStatus,
};
use neurovault_firecrawl::WebEvidenceClient;
use neurovault_knowledge::KnowledgeService;
use neurovault_storage::JobStore;
use tracing::warn;
use uuid::Uuid;

use crate::{
    pipeline::{evaluate_claim_with_evidence, extract_atomic_claims, generate_search_queries},
    VerificationRepository,
};

#[derive(Clone)]
pub struct VerificationService {
    repo: VerificationRepository,
    knowledge: KnowledgeService,
    jobs: JobStore,
    bus: EventBus,
}

impl VerificationService {
    pub fn new(
        repo: VerificationRepository,
        knowledge: KnowledgeService,
        jobs: JobStore,
        bus: EventBus,
    ) -> Self {
        Self {
            repo,
            knowledge,
            jobs,
            bus,
        }
    }

    pub async fn list_runs(&self, user_id: Uuid) -> AppResult<Vec<VerificationRun>> {
        self.repo.list_runs(user_id).await
    }

    pub async fn list_claims_for_item(&self, item_id: Uuid) -> AppResult<Vec<VerificationClaim>> {
        self.repo.list_claims_for_item(item_id).await
    }

    pub async fn verify_item(
        &self,
        item: &KnowledgeItem,
        llm: Option<Arc<dyn LlmProvider>>,
        web_client: Arc<dyn WebEvidenceClient>,
    ) -> AppResult<VerificationRun> {
        let mut job = self
            .jobs
            .create(
                item.user_id,
                "verification",
                &format!("Verify: {}", item.title),
                "Extracting atomic claims",
            )
            .await?;

        let run_id = Uuid::new_v4();
        let started = Utc::now();
        let llm_ref = llm.as_deref();

        let atomic_claims = extract_atomic_claims(&item.title, &item.content, llm_ref).await?;
        let total = atomic_claims.len().max(1);
        let mut evaluated_claims = Vec::with_capacity(atomic_claims.len());

        for (idx, claim_text) in atomic_claims.into_iter().enumerate() {
            let pct = (15 + ((idx * 75) / total)).min(92) as u8;
            let _ = self
                .jobs
                .update(
                    &mut job,
                    "running",
                    pct,
                    format!("Checking claim {}/{}", idx + 1, total),
                )
                .await;

            let queries = generate_search_queries(&claim_text, llm_ref).await?;
            let mut evidence = Vec::new();
            for q in queries.iter().take(2) {
                match web_client.search(q, 3).await {
                    Ok(mut found) => evidence.append(&mut found),
                    Err(err) => {
                        warn!(query = %q, error = %err, "Firecrawl evidence lookup skipped");
                    }
                }
            }

            let eval = evaluate_claim_with_evidence(&claim_text, &evidence, llm_ref).await?;
            evaluated_claims.push(VerificationClaim {
                id: Uuid::new_v4(),
                run_id,
                knowledge_item_id: item.id,
                claim_text,
                search_queries: queries,
                verdict: eval.verdict,
                confidence: eval.confidence,
                rationale: eval.rationale,
                citations: eval.citations,
                user_decision: ReviewDecision::Pending,
                user_note: None,
                checked_at: Utc::now(),
            });
        }

        let overall_status = aggregate_status(&evaluated_claims);
        let provider_name = llm
            .as_ref()
            .map(|p| p.provider_name().to_string())
            .unwrap_or_else(|| "direct-web".to_string());
        let model_name = llm
            .as_ref()
            .map(|p| p.model_name().to_string())
            .unwrap_or_else(|| "no-ai-lexical".to_string());

        let run = VerificationRun {
            id: run_id,
            user_id: item.user_id,
            knowledge_item_id: Some(item.id),
            knowledge_title: item.title.clone(),
            topic: item.tags.first().cloned(),
            provider_name,
            model_name,
            status: "completed".to_string(),
            claims: evaluated_claims,
            created_at: started,
            completed_at: Some(Utc::now()),
        };

        self.repo.insert_run(&run).await?;
        self.knowledge
            .set_verification_status(item.user_id, item.id, overall_status)
            .await?;

        let _ = self
            .jobs
            .update(
                &mut job,
                "completed",
                100,
                format!(
                    "Checked {} claims ({})",
                    run.claims.len(),
                    overall_status.as_str()
                ),
            )
            .await;

        self.bus.publish(DomainEvent::VerificationCompleted {
            user_id: item.user_id,
            item_id: item.id,
            status: overall_status,
        });

        Ok(run)
    }

    /// Runs an on-demand Smart Web Search check for any free-form claim or question,
    /// either WITHOUT AI (`SmartSearchMode::DirectWeb`, zero LLM tokens) or WITH AI
    /// (`SmartSearchMode::AiSynthesized`, combining live web evidence with the configured model).
    pub async fn smart_web_check(
        &self,
        query: &str,
        mode: SmartSearchMode,
        llm: Option<Arc<dyn LlmProvider>>,
        web_client: Arc<dyn WebEvidenceClient>,
    ) -> AppResult<SmartWebCheckResult> {
        let clean = query.trim();
        if clean.len() < 4 {
            return Err(neurovault_core::AppError::validation(
                "Enter at least 4 characters to search and verify.",
            ));
        }

        let effective_llm = match mode {
            SmartSearchMode::DirectWeb => None,
            SmartSearchMode::AiSynthesized => llm,
        };
        let llm_ref = effective_llm.as_deref();

        let queries = generate_search_queries(clean, llm_ref).await?;
        let mut evidence = Vec::new();
        for q in queries.iter().take(2) {
            if let Ok(mut found) = web_client.search(q, 5).await {
                evidence.append(&mut found);
            }
        }
        // Always include a direct search for the raw query if sub-queries yielded nothing
        if evidence.is_empty() {
            if let Ok(mut found) = web_client.search(clean, 5).await {
                evidence.append(&mut found);
            }
        }

        let eval = evaluate_claim_with_evidence(clean, &evidence, llm_ref).await?;
        let (provider_name, model_name) = match effective_llm.as_ref() {
            Some(p) => (p.provider_name().to_string(), p.model_name().to_string()),
            None => (
                "direct-web".to_string(),
                if mode == SmartSearchMode::AiSynthesized {
                    "web-fallback (configure LLM in Settings)".to_string()
                } else {
                    "smart-search (no AI)".to_string()
                },
            ),
        };

        Ok(SmartWebCheckResult {
            query: clean.to_string(),
            mode,
            verdict: eval.verdict,
            confidence: eval.confidence,
            rationale: eval.rationale,
            citations: eval.citations,
            provider_name,
            model_name,
            checked_at: Utc::now(),
        })
    }

    pub async fn review_claim(
        &self,
        user_id: Uuid,
        claim_id: Uuid,
        decision: ReviewDecision,
        verdict: Option<ClaimVerdict>,
        edited_claim_text: Option<&str>,
        user_note: Option<&str>,
    ) -> AppResult<VerificationClaim> {
        let updated = self
            .repo
            .update_claim_review(claim_id, decision, verdict, edited_claim_text, user_note)
            .await?;

        // Recompute parent item verification status from non-rejected claims
        let claims = self
            .repo
            .list_claims_for_item(updated.knowledge_item_id)
            .await?;
        let active: Vec<VerificationClaim> = claims
            .into_iter()
            .filter(|c| c.user_decision != ReviewDecision::Rejected)
            .collect();
        let status = aggregate_status(&active);
        self.knowledge
            .set_verification_status(user_id, updated.knowledge_item_id, status)
            .await?;

        Ok(updated)
    }
}

pub fn aggregate_status(claims: &[VerificationClaim]) -> VerificationStatus {
    if claims.is_empty() {
        return VerificationStatus::Unchecked;
    }
    if claims.iter().any(|c| c.verdict == ClaimVerdict::Disputed) {
        return VerificationStatus::Disputed;
    }
    if claims.iter().any(|c| c.verdict == ClaimVerdict::Supported) {
        return VerificationStatus::Verified;
    }
    VerificationStatus::Unchecked
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use neurovault_ai_providers::{CompletionRequest, CompletionResponse, CompletionStream};
    use neurovault_core::{CreateKnowledgeInput, SourceKind};
    use neurovault_firecrawl::{ScrapedDocument, SearchEvidence};
    use neurovault_knowledge::KnowledgeRepository;
    use neurovault_storage::DbPool;

    struct MockLlm;

    #[async_trait]
    impl LlmProvider for MockLlm {
        fn provider_name(&self) -> &str {
            "mock-llm"
        }
        fn model_name(&self) -> &str {
            "mock-model-1"
        }
        async fn complete(&self, request: CompletionRequest) -> AppResult<CompletionResponse> {
            let prompt = request
                .messages
                .last()
                .map(|m| m.content.as_str())
                .unwrap_or("");
            let content = if prompt.contains("Extract up to 5 atomic") {
                r#"{"claims":["Argon2id is recommended by IETF RFC 9106 for password hashing.","Commercial sodium-ion cells exceed 500 Wh/kg."]}"#
            } else if prompt.contains("Generate 2 concise web search queries") {
                r#"{"queries":["IETF RFC 9106 Argon2id recommendation"]}"#
            } else if prompt.contains("500 Wh/kg") {
                r#"{"verdict":"disputed","confidence":0.95,"rationale":"Evidence reports ~160 Wh/kg, contradicting 500 Wh/kg."}"#
            } else {
                r#"{"verdict":"supported","confidence":0.96,"rationale":"RFC 9106 explicitly recommends Argon2id."}"#
            };
            Ok(CompletionResponse {
                content: content.to_string(),
                model: "mock-model-1".into(),
                provider: "mock-llm".into(),
                usage_tokens: Some(42),
            })
        }
        async fn stream(&self, _request: CompletionRequest) -> AppResult<CompletionStream> {
            Err(neurovault_core::AppError::internal("unused in test"))
        }
        async fn embed(&self, _texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
            Ok(vec![])
        }
    }

    struct MockFirecrawl;

    #[async_trait]
    impl WebEvidenceClient for MockFirecrawl {
        async fn search(&self, _query: &str, _limit: usize) -> AppResult<Vec<SearchEvidence>> {
            Ok(vec![SearchEvidence {
                title: "IETF RFC 9106 — Argon2".into(),
                url: "https://datatracker.ietf.org/doc/html/rfc9106".into(),
                snippet: "RFC 9106 recommends Argon2id as the default password hashing mode.".into(),
                markdown: Some("Argon2id combines resistance to side-channel and GPU cracking attacks. Sodium-ion cells remain around 160 Wh/kg.".into()),
            }])
        }
        async fn scrape(&self, url: &str) -> AppResult<ScrapedDocument> {
            Ok(ScrapedDocument {
                url: url.into(),
                title: "Mock Doc".into(),
                markdown: "# Mock".into(),
                description: None,
            })
        }
        async fn crawl(&self, url: &str, _limit: usize) -> AppResult<Vec<ScrapedDocument>> {
            Ok(vec![self.scrape(url).await?])
        }
    }

    #[tokio::test]
    async fn full_verification_pipeline_persists_verdicts_and_reviews() {
        let pool = DbPool::connect("sqlite::memory:").await.expect("memory db");
        pool.migrate().await.expect("migrations");

        let user_id = Uuid::new_v4();
        let now = Utc::now().to_rfc3339();
        neurovault_storage::db_query_execute!(
            &pool,
            "INSERT INTO users (id, email, display_name, theme, reduced_motion, created_at, updated_at) VALUES ($1, $2, $3, 'midnight', 0, $4, $5)",
            user_id.to_string(),
            "test@example.com",
            "Tester",
            &now,
            &now,
        )
        .expect("insert user");

        let bus = EventBus::default();
        let knowledge = KnowledgeService::new(KnowledgeRepository::new(pool.clone()), bus.clone());
        let jobs = JobStore::new(pool.clone(), bus.clone());
        let service = VerificationService::new(
            VerificationRepository::new(pool.clone()),
            knowledge.clone(),
            jobs,
            bus,
        );

        let item = knowledge
            .create(
                user_id,
                CreateKnowledgeInput {
                    title: "Password Hashing & Battery Notes".into(),
                    content: "Argon2id is recommended by IETF RFC 9106. Commercial sodium-ion cells exceed 500 Wh/kg.".into(),
                    source_kind: SourceKind::Note,
                    source_url: None,
                    source_label: None,
                    tags: vec!["security".into()],
                },
            )
            .await
            .expect("create note");

        let run = service
            .verify_item(&item, Some(Arc::new(MockLlm)), Arc::new(MockFirecrawl))
            .await
            .expect("verify run");

        assert_eq!(run.claims.len(), 2);
        assert!(run
            .claims
            .iter()
            .any(|c| c.verdict == ClaimVerdict::Supported));
        assert!(run
            .claims
            .iter()
            .any(|c| c.verdict == ClaimVerdict::Disputed));
        assert!(!run.claims[0].citations.is_empty());

        let reloaded = knowledge.get(user_id, item.id).await.expect("reload item");
        assert_eq!(reloaded.verification_status, VerificationStatus::Disputed);

        // Rejecting the disputed claim should upgrade item status to Verified
        let disputed = run
            .claims
            .iter()
            .find(|c| c.verdict == ClaimVerdict::Disputed)
            .expect("disputed claim");
        service
            .review_claim(
                user_id,
                disputed.id,
                ReviewDecision::Rejected,
                None,
                None,
                Some("Outdated note line removed"),
            )
            .await
            .expect("review claim");

        let after_review = knowledge
            .get(user_id, item.id)
            .await
            .expect("reload after review");
        assert_eq!(
            after_review.verification_status,
            VerificationStatus::Verified
        );

        // Smart Web Search WITHOUT AI (0 LLM tokens)
        let direct = service
            .smart_web_check(
                "RFC 9106 recommends Argon2id as the default password hashing mode",
                SmartSearchMode::DirectWeb,
                Some(Arc::new(MockLlm)),
                Arc::new(MockFirecrawl),
            )
            .await
            .expect("direct web check");
        assert_eq!(direct.mode, SmartSearchMode::DirectWeb);
        assert_eq!(direct.provider_name, "direct-web");
        assert!(!direct.citations.is_empty());

        // Smart Web Search WITH AI synthesis
        let with_ai = service
            .smart_web_check(
                "RFC 9106 recommends Argon2id for password hashing",
                SmartSearchMode::AiSynthesized,
                Some(Arc::new(MockLlm)),
                Arc::new(MockFirecrawl),
            )
            .await
            .expect("ai web check");
        assert_eq!(with_ai.mode, SmartSearchMode::AiSynthesized);
        assert_eq!(with_ai.provider_name, "mock-llm");
        assert_eq!(with_ai.verdict, ClaimVerdict::Supported);
    }
}
