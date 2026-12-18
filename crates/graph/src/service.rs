use std::sync::{Arc, OnceLock};

use neurovault_ai_providers::{ChatMessage, CompletionRequest, LlmProvider};
use neurovault_core::{
    events::{DomainEvent, EventBus},
    AppResult, BacklinkInfo, EdgeKind, GraphConversionResult, KnowledgeGraphSnapshot,
    KnowledgeItem, NodeKind, VerificationStatus,
};
use regex::Regex;
use serde::Deserialize;
use tracing::warn;
use uuid::Uuid;

use crate::GraphRepository;

fn wikilink_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[\[([^\]\|#]+)(?:#[^\]\|]+)?(?:\|[^\]]+)?\]\]")
            .unwrap_or_else(|_| unreachable!("static regex valid"))
    })
}

#[derive(Deserialize)]
struct ExtractedGraphPayload {
    #[serde(default)]
    concepts: Vec<ExtractedConcept>,
    #[serde(default)]
    relations: Vec<ExtractedRelation>,
}

#[derive(Deserialize)]
struct ExtractedConcept {
    label: String,
    #[serde(default)]
    summary: Option<String>,
}

#[derive(Deserialize)]
struct ExtractedRelation {
    target: String,
    relation: String,
}

#[derive(Clone)]
pub struct GraphService {
    repo: GraphRepository,
    bus: EventBus,
}

impl GraphService {
    pub fn new(repo: GraphRepository, bus: EventBus) -> Self {
        Self { repo, bus }
    }

    pub async fn get_snapshot(&self, user_id: Uuid) -> AppResult<KnowledgeGraphSnapshot> {
        self.repo.load_snapshot(user_id).await
    }

    pub async fn get_backlinks(
        &self,
        user_id: Uuid,
        node_id: Uuid,
    ) -> AppResult<Vec<BacklinkInfo>> {
        self.repo.backlinks(user_id, node_id).await
    }

    pub async fn create_manual_edge(
        &self,
        user_id: Uuid,
        source_id: Uuid,
        target_id: Uuid,
        relation: &str,
    ) -> AppResult<bool> {
        let clean = relation.trim();
        let rel = if clean.is_empty() {
            "relates to"
        } else {
            clean
        };
        let created = self
            .repo
            .connect_nodes_unrestricted(user_id, source_id, target_id, rel)
            .await?;
        if created {
            self.bus.publish(DomainEvent::GraphUpdated {
                user_id,
                nodes_added: 0,
                edges_added: 1,
            });
        }
        Ok(created)
    }

    pub async fn create_standalone_node(
        &self,
        user_id: Uuid,
        label: &str,
        kind: NodeKind,
        tags: &[String],
        summary: Option<&str>,
    ) -> AppResult<neurovault_core::GraphNode> {
        let clean_label = label.trim();
        if clean_label.is_empty() {
            return Err(neurovault_core::AppError::validation(
                "Node label cannot be empty",
            ));
        }
        let id = self
            .repo
            .upsert_node(
                user_id,
                Uuid::new_v4(),
                None,
                clean_label,
                kind,
                tags,
                None,
                VerificationStatus::Unchecked,
                summary.map(str::trim).filter(|s| !s.is_empty()),
            )
            .await?;
        self.bus.publish(DomainEvent::GraphUpdated {
            user_id,
            nodes_added: 1,
            edges_added: 0,
        });
        self.repo
            .find_node_by_id(user_id, id)
            .await?
            .ok_or_else(|| neurovault_core::AppError::internal("Created node could not be loaded"))
    }

    pub async fn delete_node(
        &self,
        user_id: Uuid,
        node_id: Uuid,
    ) -> AppResult<Option<neurovault_core::GraphNode>> {
        let deleted = self.repo.delete_node(user_id, node_id).await?;
        if deleted.is_some() {
            self.bus.publish(DomainEvent::GraphUpdated {
                user_id,
                nodes_added: 0,
                edges_added: 0,
            });
        }
        Ok(deleted)
    }

    pub async fn find_node_by_label(
        &self,
        user_id: Uuid,
        label: &str,
    ) -> AppResult<Option<neurovault_core::GraphNode>> {
        self.repo.find_node_by_label(user_id, label).await
    }

    pub async fn delete_edge(&self, user_id: Uuid, edge_id: Uuid) -> AppResult<()> {
        self.repo.delete_edge(user_id, edge_id).await
    }

    /// Ensures a knowledge item has its primary node and explicit [[wikilink]] + source edges.
    pub async fn sync_item_links(&self, item: &KnowledgeItem) -> AppResult<(usize, usize)> {
        let mut nodes_created = 0usize;
        let mut edges_created = 0usize;

        let existed = self
            .repo
            .find_node_by_item(item.user_id, item.id)
            .await?
            .is_some();

        let source_node_id = self
            .repo
            .upsert_node(
                item.user_id,
                item.id,
                Some(item.id),
                &item.title,
                NodeKind::Note,
                &item.tags,
                item.source_label.as_deref(),
                item.verification_status,
                item.summary.as_deref(),
            )
            .await?;

        if !existed {
            nodes_created += 1;
        }

        // Extract [[wikilinks]]
        for cap in wikilink_re().captures_iter(&item.content) {
            if let Some(target_label) = cap.get(1).map(|m| m.as_str().trim()) {
                if target_label.is_empty() || target_label.eq_ignore_ascii_case(&item.title) {
                    continue;
                }
                let already = self
                    .repo
                    .find_node_by_label(item.user_id, target_label)
                    .await?;
                let target_id = match already {
                    Some(n) => n.id,
                    None => {
                        nodes_created += 1;
                        self.repo
                            .upsert_node(
                                item.user_id,
                                Uuid::new_v4(),
                                None,
                                target_label,
                                NodeKind::Concept,
                                &item.tags,
                                None,
                                VerificationStatus::Unchecked,
                                Some("Referenced via [[wikilink]]"),
                            )
                            .await?
                    }
                };
                if self
                    .repo
                    .ensure_edge(
                        item.user_id,
                        source_node_id,
                        target_id,
                        "links to",
                        EdgeKind::Wikilink,
                        1.0,
                    )
                    .await?
                {
                    edges_created += 1;
                }
            }
        }

        // Source citation node if source_label is provided
        if let Some(src_label) = item
            .source_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let existing = self
                .repo
                .find_node_by_label(item.user_id, src_label)
                .await?;
            let src_node_id = match existing {
                Some(n) => n.id,
                None => {
                    nodes_created += 1;
                    self.repo
                        .upsert_node(
                            item.user_id,
                            Uuid::new_v4(),
                            None,
                            src_label,
                            NodeKind::Source,
                            &item.tags,
                            item.source_url.as_deref(),
                            item.verification_status,
                            item.source_url.as_deref(),
                        )
                        .await?
                }
            };
            if self
                .repo
                .ensure_edge(
                    item.user_id,
                    source_node_id,
                    src_node_id,
                    "cites",
                    EdgeKind::Citation,
                    0.9,
                )
                .await?
            {
                edges_created += 1;
            }
        }

        Ok((nodes_created, edges_created))
    }

    /// Converts a knowledge item into graph concepts & relationships using the active LLM,
    /// falling back to deterministic structural extraction if no LLM is configured.
    pub async fn convert_item_to_graph(
        &self,
        item: &KnowledgeItem,
        llm: Option<Arc<dyn LlmProvider>>,
    ) -> AppResult<GraphConversionResult> {
        let (mut nodes_created, mut edges_created) = self.sync_item_links(item).await?;
        let source_node_id = self
            .repo
            .find_node_by_item(item.user_id, item.id)
            .await?
            .map(|n| n.id)
            .unwrap_or(item.id);

        let mut extracted_concepts = Vec::new();

        let payload = if let Some(provider) = llm {
            match self.extract_with_llm(provider.as_ref(), item).await {
                Ok(p) => p,
                Err(err) => {
                    warn!(error = %err, "LLM concept extraction failed; falling back to local extractor");
                    extract_heuristic(item)
                }
            }
        } else {
            extract_heuristic(item)
        };

        for concept in payload.concepts.into_iter().take(6) {
            let label = concept.label.trim();
            if label.len() < 2 || label.eq_ignore_ascii_case(&item.title) {
                continue;
            }
            let exists = self.repo.find_node_by_label(item.user_id, label).await?;
            let cid = match exists {
                Some(n) => n.id,
                None => {
                    nodes_created += 1;
                    self.repo
                        .upsert_node(
                            item.user_id,
                            Uuid::new_v4(),
                            None,
                            label,
                            NodeKind::Concept,
                            &item.tags,
                            item.source_label.as_deref(),
                            item.verification_status,
                            concept.summary.as_deref(),
                        )
                        .await?
                }
            };
            extracted_concepts.push(label.to_string());

            let rel_label = payload
                .relations
                .iter()
                .find(|r| r.target.eq_ignore_ascii_case(label))
                .map(|r| r.relation.as_str())
                .unwrap_or("explores");

            if self
                .repo
                .ensure_edge(
                    item.user_id,
                    source_node_id,
                    cid,
                    rel_label,
                    EdgeKind::AiRelation,
                    0.85,
                )
                .await?
            {
                edges_created += 1;
            }
        }

        // Cross-link to existing vault nodes sharing tags or mentioned in text
        let snapshot = self.repo.load_snapshot(item.user_id).await?;
        let body_lower = item.content.to_ascii_lowercase();
        for existing in &snapshot.nodes {
            if existing.id == source_node_id || existing.label.len() < 4 {
                continue;
            }
            let label_lower = existing.label.to_ascii_lowercase();
            if body_lower.contains(&label_lower)
                && self
                    .repo
                    .ensure_edge(
                        item.user_id,
                        source_node_id,
                        existing.id,
                        "mentions",
                        EdgeKind::AiRelation,
                        0.75,
                    )
                    .await?
            {
                edges_created += 1;
            }
        }

        self.bus.publish(DomainEvent::GraphUpdated {
            user_id: item.user_id,
            nodes_added: nodes_created,
            edges_added: edges_created,
        });

        Ok(GraphConversionResult {
            knowledge_item_id: item.id,
            nodes_created,
            edges_created,
            extracted_concepts,
        })
    }

    async fn extract_with_llm(
        &self,
        provider: &dyn LlmProvider,
        item: &KnowledgeItem,
    ) -> AppResult<ExtractedGraphPayload> {
        let prompt = format!(
            "Extract up to 5 concise key concepts and their relationship verbs from this research note.\n\
             Return strict JSON matching: {{\"concepts\":[{{\"label\":\"...\",\"summary\":\"...\"}}],\"relations\":[{{\"target\":\"...\",\"relation\":\"...\"}}]}}.\n\n\
             Title: {}\nTags: {:?}\nContent:\n{}",
            item.title,
            item.tags,
            item.content.chars().take(4000).collect::<String>()
        );
        let req = CompletionRequest {
            messages: vec![
                ChatMessage::system(
                    "You are a precision knowledge-graph extractor. Output valid JSON only.",
                ),
                ChatMessage::user(prompt),
            ],
            temperature: 0.15,
            max_tokens: 800,
            json_mode: true,
        };
        let resp = provider.complete(req).await?;
        let cleaned = strip_code_fences(&resp.content);
        let parsed: ExtractedGraphPayload =
            serde_json::from_str(cleaned).map_err(|e| neurovault_core::AppError::Provider {
                provider: provider.provider_name().into(),
                message: format!("Could not parse concept JSON: {e}"),
            })?;
        Ok(parsed)
    }
}

fn strip_code_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim().trim_end_matches("```").trim()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim().trim_end_matches("```").trim()
    } else {
        trimmed
    }
}

fn extract_heuristic(item: &KnowledgeItem) -> ExtractedGraphPayload {
    let mut concepts = Vec::new();
    let mut relations = Vec::new();

    // Extract headings (## Heading) and capitalized multi-word noun phrases
    for line in item.content.lines() {
        let trimmed = line.trim();
        if let Some(h) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("### "))
        {
            let clean = h.trim().trim_matches('*');
            if clean.len() >= 3 && clean.len() <= 48 {
                concepts.push(ExtractedConcept {
                    label: clean.to_string(),
                    summary: Some(format!("Key section from {}", item.title)),
                });
                relations.push(ExtractedRelation {
                    target: clean.to_string(),
                    relation: "covers".to_string(),
                });
            }
        }
    }

    // Also promote tags into domain concept anchors when fewer than 3 headings exist
    for tag in &item.tags {
        if concepts.len() >= 4 {
            break;
        }
        let label = tag
            .split('-')
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if !label.is_empty()
            && !concepts
                .iter()
                .any(|c| c.label.eq_ignore_ascii_case(&label))
        {
            concepts.push(ExtractedConcept {
                label: label.clone(),
                summary: Some(format!("Concept cluster tagged #{tag}")),
            });
            relations.push(ExtractedRelation {
                target: label,
                relation: "belongs to".to_string(),
            });
        }
    }

    ExtractedGraphPayload {
        concepts,
        relations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use neurovault_storage::DbPool;

    #[tokio::test]
    async fn standalone_node_create_unrestricted_connect_and_delete() {
        let pool = DbPool::connect("sqlite::memory:").await.expect("memory db");
        pool.migrate().await.expect("migrations");

        let user_id = Uuid::new_v4();
        let now = Utc::now().to_rfc3339();
        neurovault_storage::db_query_execute!(
            &pool,
            "INSERT INTO users (id, email, display_name, theme, reduced_motion, created_at, updated_at) VALUES ($1, $2, $3, 'cyberpunk', 0, $4, $5)",
            user_id.to_string(),
            "graph@test.local",
            "Graph Tester",
            &now,
            &now,
        )
        .expect("insert user");

        let svc = GraphService::new(GraphRepository::new(pool), EventBus::default());
        let a = svc
            .create_standalone_node(user_id, "Kaplan", NodeKind::Source, &["ai".into()], None)
            .await
            .expect("create a");
        let b = svc
            .create_standalone_node(
                user_id,
                "Scaling Laws",
                NodeKind::Concept,
                &["ai".into()],
                Some("Power-law scaling"),
            )
            .await
            .expect("create b");

        // Unrestricted visual connect works between any two nodes
        assert!(svc
            .create_manual_edge(user_id, a.id, b.id, "supports")
            .await
            .expect("connect"));
        // Updating relation label on existing edge succeeds
        assert!(svc
            .create_manual_edge(user_id, a.id, b.id, "extends")
            .await
            .expect("update relation"));

        let snap = svc.get_snapshot(user_id).await.expect("snapshot");
        assert_eq!(snap.nodes.len(), 2);
        assert_eq!(snap.edges.len(), 1);
        assert_eq!(snap.edges[0].relation, "extends");

        // Deleting node removes the node and its incident edges cleanly
        let deleted = svc.delete_node(user_id, a.id).await.expect("delete node");
        assert!(deleted.is_some());
        let after = svc.get_snapshot(user_id).await.expect("after snapshot");
        assert_eq!(after.nodes.len(), 1);
        assert_eq!(after.edges.len(), 0);
    }
}
