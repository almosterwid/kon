use chrono::Utc;
use neurovault_core::{
    events::{DomainEvent, EventBus},
    validation::{sanitize_tags, validate_content, validate_http_url, validate_title},
    AppError, AppResult, CreateKnowledgeInput, KnowledgeItem, UpdateKnowledgeInput, VaultStats,
    VerificationStatus,
};
use uuid::Uuid;

use crate::{
    parser::{extract_inline_tags, summarize_markdown},
    KnowledgeRepository,
};

#[derive(Clone)]
pub struct KnowledgeService {
    repo: KnowledgeRepository,
    bus: EventBus,
}

impl KnowledgeService {
    pub fn new(repo: KnowledgeRepository, bus: EventBus) -> Self {
        Self { repo, bus }
    }

    pub async fn list(&self, user_id: Uuid) -> AppResult<Vec<KnowledgeItem>> {
        self.repo.list_for_user(user_id).await
    }

    pub async fn list_by_topic(&self, user_id: Uuid, topic: &str) -> AppResult<Vec<KnowledgeItem>> {
        let needle = topic.trim().to_ascii_lowercase();
        let all = self.repo.list_for_user(user_id).await?;
        if needle.is_empty() {
            return Ok(all);
        }
        Ok(all
            .into_iter()
            .filter(|item| {
                item.tags
                    .iter()
                    .any(|t| t.to_ascii_lowercase().contains(&needle))
                    || item.title.to_ascii_lowercase().contains(&needle)
            })
            .collect())
    }

    pub async fn get(&self, user_id: Uuid, item_id: Uuid) -> AppResult<KnowledgeItem> {
        self.repo
            .find_by_id(user_id, item_id)
            .await?
            .ok_or_else(|| AppError::not_found("Knowledge item not found"))
    }

    pub async fn create(
        &self,
        user_id: Uuid,
        input: CreateKnowledgeInput,
    ) -> AppResult<KnowledgeItem> {
        let title = validate_title(&input.title)?;
        let content = validate_content(&input.content)?;
        let source_url = match input.source_url.as_deref().map(str::trim) {
            Some(u) if !u.is_empty() => Some(validate_http_url(u)?),
            _ => None,
        };

        let mut merged_tags = input.tags;
        merged_tags.extend(extract_inline_tags(&content));
        let tags = sanitize_tags(&merged_tags);
        let summary = Some(summarize_markdown(&content, 200));

        let now = Utc::now();
        let item = KnowledgeItem {
            id: Uuid::new_v4(),
            user_id,
            title,
            content,
            summary,
            source_kind: input.source_kind,
            source_url,
            source_label: input.source_label.filter(|s| !s.trim().is_empty()),
            tags,
            verification_status: VerificationStatus::Unchecked,
            linked_count: 0,
            created_at: now,
            updated_at: now,
        };

        self.repo.insert(&item).await?;
        self.bus.publish(DomainEvent::KnowledgeCreated {
            user_id,
            item_id: item.id,
            title: item.title.clone(),
        });
        Ok(item)
    }

    pub async fn update(
        &self,
        user_id: Uuid,
        input: UpdateKnowledgeInput,
    ) -> AppResult<KnowledgeItem> {
        let mut item = self.get(user_id, input.id).await?;
        item.title = validate_title(&input.title)?;
        item.content = validate_content(&input.content)?;
        item.source_url = match input.source_url.as_deref().map(str::trim) {
            Some(u) if !u.is_empty() => Some(validate_http_url(u)?),
            _ => None,
        };
        item.source_label = input.source_label.filter(|s| !s.trim().is_empty());

        let mut merged_tags = input.tags;
        merged_tags.extend(extract_inline_tags(&item.content));
        item.tags = sanitize_tags(&merged_tags);
        item.summary = Some(summarize_markdown(&item.content, 200));
        item.updated_at = Utc::now();

        self.repo.update(&item).await?;
        self.bus.publish(DomainEvent::KnowledgeUpdated {
            user_id,
            item_id: item.id,
        });
        Ok(item)
    }

    pub async fn set_verification_status(
        &self,
        user_id: Uuid,
        item_id: Uuid,
        status: VerificationStatus,
    ) -> AppResult<()> {
        self.repo
            .update_verification_status(user_id, item_id, status)
            .await
    }

    pub async fn delete(&self, user_id: Uuid, item_id: Uuid) -> AppResult<()> {
        self.repo.delete(user_id, item_id).await?;
        self.bus
            .publish(DomainEvent::KnowledgeDeleted { user_id, item_id });
        Ok(())
    }

    pub async fn stats(&self, user_id: Uuid) -> AppResult<VaultStats> {
        self.repo.stats(user_id).await
    }
}
