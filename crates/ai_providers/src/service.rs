use std::{sync::Arc, time::Instant};

use neurovault_core::{
    config::AppConfig,
    crypto::{mask_api_key, SecretCipher},
    validation::validate_http_url,
    AppError, AppResult, ProviderConfigPublic, ProviderKind, ProviderTestResult,
    SaveProviderConfigInput,
};
use uuid::Uuid;

use crate::{
    adapters::{GeminiProvider, OllamaProvider, OpenAiCompatibleProvider},
    provider::{ChatMessage, CompletionRequest, LlmProvider},
    rate_limit::UserRateLimiter,
    repository::{ProviderConfigRecord, ProviderRepository},
};

#[derive(Clone)]
pub struct AiProviderService {
    repo: ProviderRepository,
    cipher: SecretCipher,
    limiter: Arc<UserRateLimiter>,
    config: AppConfig,
}

impl AiProviderService {
    pub fn new(repo: ProviderRepository, config: AppConfig) -> Self {
        let cipher = SecretCipher::from_passphrase(&config.encryption_key);
        let limiter = Arc::new(UserRateLimiter::new(config.llm_requests_per_minute));
        Self {
            repo,
            cipher,
            limiter,
            config,
        }
    }

    pub fn check_rate_limit(&self, user_id: Uuid) -> AppResult<()> {
        self.limiter.check_and_record(user_id)
    }

    pub async fn list_public_configs(&self, user_id: Uuid) -> AppResult<Vec<ProviderConfigPublic>> {
        let records = self.repo.list_for_user(user_id).await?;
        records.into_iter().map(|r| r.into_public()).collect()
    }

    pub async fn save_config(
        &self,
        user_id: Uuid,
        input: SaveProviderConfigInput,
    ) -> AppResult<ProviderConfigPublic> {
        let base_url = if input.base_url.trim().is_empty() {
            match input.kind {
                ProviderKind::Gemini => "https://generativelanguage.googleapis.com".to_string(),
                ProviderKind::Ollama => self.config.ollama_base_url.clone(),
                ProviderKind::OpenAiCompatible => "http://localhost:1234/v1".to_string(),
                ProviderKind::Firecrawl => self.config.firecrawl_base_url.clone(),
            }
        } else {
            validate_http_url(&input.base_url)?
        };

        let display_name = if input.display_name.trim().is_empty() {
            match input.kind {
                ProviderKind::Gemini => "Google Gemini".to_string(),
                ProviderKind::Ollama => "Ollama Local".to_string(),
                ProviderKind::OpenAiCompatible => "OpenAI-Compatible Endpoint".to_string(),
                ProviderKind::Firecrawl => "Firecrawl Web Engine".to_string(),
            }
        } else {
            input.display_name.trim().to_string()
        };

        let model_name = if input.model_name.trim().is_empty() {
            match input.kind {
                ProviderKind::Gemini => "gemini-2.5-flash".to_string(),
                ProviderKind::Ollama => "llama3.2".to_string(),
                ProviderKind::OpenAiCompatible => "gpt-4o-mini".to_string(),
                ProviderKind::Firecrawl => "v1".to_string(),
            }
        } else {
            input.model_name.trim().to_string()
        };

        let (encrypted_key, key_hint) = match input.api_key.as_deref().map(str::trim) {
            Some(raw) if !raw.is_empty() => {
                let enc = self.cipher.encrypt(raw)?;
                let hint = mask_api_key(raw);
                (Some(enc), Some(hint))
            }
            _ => (None, None),
        };

        if input.is_default && input.kind != ProviderKind::Firecrawl {
            self.repo.clear_default_llm(user_id).await?;
        }

        let saved = self
            .repo
            .upsert(
                user_id,
                input.kind,
                &display_name,
                &base_url,
                &model_name,
                encrypted_key,
                key_hint,
                input.is_default && input.kind != ProviderKind::Firecrawl,
            )
            .await?;

        saved.into_public()
    }

    pub async fn delete_config(&self, user_id: Uuid, config_id: Uuid) -> AppResult<()> {
        self.repo.delete(user_id, config_id).await
    }

    pub async fn resolve_firecrawl_credentials(
        &self,
        user_id: Uuid,
    ) -> AppResult<(String, Option<String>)> {
        if let Some(rec) = self
            .repo
            .find_by_kind(user_id, ProviderKind::Firecrawl)
            .await?
        {
            let key = rec
                .encrypted_api_key
                .as_deref()
                .map(|enc| self.cipher.decrypt(enc))
                .transpose()?;
            return Ok((rec.base_url, key));
        }
        Ok((
            self.config.firecrawl_base_url.clone(),
            self.config.firecrawl_api_key.clone(),
        ))
    }

    pub async fn resolve_default_llm(
        &self,
        user_id: Uuid,
    ) -> AppResult<Option<Arc<dyn LlmProvider>>> {
        let configs = self.repo.list_for_user(user_id).await?;
        let candidate = configs
            .iter()
            .find(|c| c.kind != "firecrawl" && c.is_default != 0)
            .or_else(|| configs.iter().find(|c| c.kind != "firecrawl"));

        let Some(rec) = candidate else {
            return Ok(None);
        };
        Ok(Some(self.instantiate_provider(rec)?))
    }

    pub async fn test_provider(
        &self,
        user_id: Uuid,
        kind: ProviderKind,
    ) -> AppResult<ProviderTestResult> {
        self.check_rate_limit(user_id)?;
        let started = Instant::now();

        if kind == ProviderKind::Firecrawl {
            let (base_url, api_key) = self.resolve_firecrawl_credentials(user_id).await?;
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new());
            let mut req = client.get(base_url.trim_end_matches('/'));
            if let Some(key) = api_key.as_deref() {
                req = req.bearer_auth(key);
            }
            return match req.send().await {
                Ok(resp) => Ok(ProviderTestResult {
                    ok: resp.status().is_success() || resp.status().as_u16() == 404,
                    latency_ms: started.elapsed().as_millis() as u64,
                    message: format!(
                        "Reachable at {} (HTTP {})",
                        base_url,
                        resp.status().as_u16()
                    ),
                }),
                Err(e) => Ok(ProviderTestResult {
                    ok: false,
                    latency_ms: started.elapsed().as_millis() as u64,
                    message: format!("Connection failed: {e}"),
                }),
            };
        }

        let Some(rec) = self.repo.find_by_kind(user_id, kind).await? else {
            return Ok(ProviderTestResult {
                ok: false,
                latency_ms: 0,
                message: "Save this provider's configuration before testing.".into(),
            });
        };

        let provider = self.instantiate_provider(&rec)?;
        let ping = CompletionRequest {
            messages: vec![
                ChatMessage::system("Reply with OK."),
                ChatMessage::user("Health check ping."),
            ],
            temperature: 0.0,
            max_tokens: 16,
            json_mode: false,
        };

        match provider.complete(ping).await {
            Ok(resp) => Ok(ProviderTestResult {
                ok: true,
                latency_ms: started.elapsed().as_millis() as u64,
                message: format!(
                    "Connected to {} ({}) — reply: \"{}\"",
                    resp.provider,
                    resp.model,
                    resp.content.trim().chars().take(48).collect::<String>()
                ),
            }),
            Err(e) => Ok(ProviderTestResult {
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                message: e.to_string(),
            }),
        }
    }

    fn instantiate_provider(&self, rec: &ProviderConfigRecord) -> AppResult<Arc<dyn LlmProvider>> {
        let decrypted_key = rec
            .encrypted_api_key
            .as_deref()
            .map(|enc| self.cipher.decrypt(enc))
            .transpose()?;

        match ProviderKind::from_str_lossy(&rec.kind) {
            ProviderKind::Gemini => {
                let key = decrypted_key.ok_or_else(|| {
                    AppError::validation("Gemini requires an API key in Settings")
                })?;
                Ok(Arc::new(GeminiProvider::new(
                    key,
                    Some(rec.base_url.clone()),
                    rec.model_name.clone(),
                )))
            }
            ProviderKind::Ollama => Ok(Arc::new(OllamaProvider::new(
                rec.base_url.clone(),
                rec.model_name.clone(),
            ))),
            ProviderKind::OpenAiCompatible => Ok(Arc::new(OpenAiCompatibleProvider::new(
                rec.base_url.clone(),
                decrypted_key,
                rec.model_name.clone(),
            ))),
            ProviderKind::Firecrawl => Err(AppError::validation(
                "Firecrawl is a web search/scrape engine, not an LLM provider",
            )),
        }
    }
}
