use std::pin::Pin;

use async_trait::async_trait;
use futures::Stream;
use neurovault_core::{AppError, AppResult};
use serde::{Deserialize, Serialize};

pub type CompletionStream = Pin<Box<dyn Stream<Item = AppResult<String>> + Send>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionRequest {
    pub messages: Vec<ChatMessage>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub json_mode: bool,
}

impl CompletionRequest {
    pub fn validate(&self) -> AppResult<()> {
        if self.messages.is_empty() {
            return Err(AppError::validation(
                "Completion request must contain at least one message",
            ));
        }
        let total_chars: usize = self.messages.iter().map(|m| m.content.len()).sum();
        if total_chars == 0 {
            return Err(AppError::validation("Prompt content cannot be empty"));
        }
        if total_chars > 250_000 {
            return Err(AppError::validation(
                "Prompt exceeds maximum allowed length (250k chars)",
            ));
        }
        if !(0.0..=2.0).contains(&self.temperature) {
            return Err(AppError::validation(
                "Temperature must be between 0.0 and 2.0",
            ));
        }
        if self.max_tokens == 0 || self.max_tokens > 32_768 {
            return Err(AppError::validation(
                "max_tokens must be between 1 and 32768",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub content: String,
    pub model: String,
    pub provider: String,
    pub usage_tokens: Option<u32>,
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn provider_name(&self) -> &str;
    fn model_name(&self) -> &str;

    async fn complete(&self, request: CompletionRequest) -> AppResult<CompletionResponse>;

    async fn stream(&self, request: CompletionRequest) -> AppResult<CompletionStream>;

    async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>>;
}
