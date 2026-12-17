use std::time::Duration;

use async_trait::async_trait;
use neurovault_core::{validation::validate_http_url, AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::debug;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrapedDocument {
    pub url: String,
    pub title: String,
    pub markdown: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchEvidence {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub markdown: Option<String>,
}

#[async_trait]
pub trait WebEvidenceClient: Send + Sync {
    async fn search(&self, query: &str, limit: usize) -> AppResult<Vec<SearchEvidence>>;
    async fn scrape(&self, url: &str) -> AppResult<ScrapedDocument>;
    async fn crawl(&self, url: &str, limit: usize) -> AppResult<Vec<ScrapedDocument>>;
}

#[derive(Clone)]
pub struct FirecrawlClient {
    base_url: String,
    api_key: Option<String>,
    http: reqwest::Client,
}

impl FirecrawlClient {
    pub fn new(base_url: String, api_key: Option<String>) -> Self {
        let cleaned = if base_url.trim().is_empty() {
            "https://api.firecrawl.dev".to_string()
        } else {
            base_url.trim().trim_end_matches('/').to_string()
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(45))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            base_url: cleaned,
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            http,
        }
    }

    pub fn is_hosted(&self) -> bool {
        self.base_url.contains("api.firecrawl.dev")
    }

    pub fn has_credentials(&self) -> bool {
        !self.is_hosted() || self.api_key.is_some()
    }

    fn auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(key) = self.api_key.as_deref() {
            req.bearer_auth(key)
        } else {
            req
        }
    }

    pub async fn extract_structured(&self, urls: &[String], prompt: &str) -> AppResult<Value> {
        if self.is_hosted() && self.api_key.is_none() {
            return Err(AppError::validation(
                "Firecrawl API key is required for hosted api.firecrawl.dev (configure in Settings or use self-hosted Firecrawl)",
            ));
        }
        let endpoint = format!("{}/v1/extract", self.base_url);
        let resp = self
            .auth(self.http.post(&endpoint))
            .json(&json!({
                "urls": urls,
                "prompt": prompt
            }))
            .send()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl extract request failed: {e}")))?;

        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| AppError::external(format!("Invalid Firecrawl JSON: {e}")))?;

        if !status.is_success() {
            let msg = body
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Firecrawl extract error");
            return Err(AppError::external(format!(
                "Firecrawl HTTP {status}: {msg}"
            )));
        }

        Ok(body)
    }
}

#[async_trait]
impl WebEvidenceClient for FirecrawlClient {
    async fn search(&self, query: &str, limit: usize) -> AppResult<Vec<SearchEvidence>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        if self.is_hosted() && self.api_key.is_none() {
            return Err(AppError::validation(
                "Firecrawl API key not configured. Add your key or self-hosted Firecrawl URL in Settings.",
            ));
        }

        let endpoint = format!("{}/v1/search", self.base_url);
        debug!(endpoint = %endpoint, query = %trimmed, "Firecrawl search");
        let resp = self
            .auth(self.http.post(&endpoint))
            .json(&json!({
                "query": trimmed,
                "limit": limit.clamp(1, 10),
                "scrapeOptions": { "formats": ["markdown"] }
            }))
            .send()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl search network error: {e}")))?;

        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl search invalid JSON: {e}")))?;

        if !status.is_success() {
            let msg = body
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Firecrawl search failed");
            return Err(AppError::external(format!(
                "Firecrawl HTTP {status}: {msg}"
            )));
        }

        let items = body
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut results = Vec::new();
        for item in items {
            let url = item
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if url.is_empty() {
                continue;
            }
            let title = item
                .get("title")
                .and_then(|v| v.as_str())
                .or_else(|| item.pointer("/metadata/title").and_then(|v| v.as_str()))
                .unwrap_or(&url)
                .to_string();
            let markdown = item
                .get("markdown")
                .and_then(|v| v.as_str())
                .map(|s| s.chars().take(2400).collect::<String>());
            let snippet = item
                .get("description")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .or_else(|| {
                    markdown
                        .as_deref()
                        .map(|m| m.chars().take(320).collect::<String>())
                })
                .unwrap_or_default();

            results.push(SearchEvidence {
                title,
                url,
                snippet,
                markdown,
            });
        }
        Ok(results)
    }

    async fn scrape(&self, url: &str) -> AppResult<ScrapedDocument> {
        let valid_url = validate_http_url(url)?;
        if self.is_hosted() && self.api_key.is_none() {
            return Err(AppError::validation(
                "Firecrawl API key not configured. Add your key or self-hosted Firecrawl URL in Settings.",
            ));
        }

        let endpoint = format!("{}/v1/scrape", self.base_url);
        let resp = self
            .auth(self.http.post(&endpoint))
            .json(&json!({
                "url": valid_url,
                "formats": ["markdown"],
                "onlyMainContent": true
            }))
            .send()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl scrape network error: {e}")))?;

        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl scrape invalid JSON: {e}")))?;

        if !status.is_success() {
            let msg = body
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Firecrawl scrape failed");
            return Err(AppError::external(format!(
                "Firecrawl HTTP {status}: {msg}"
            )));
        }

        let data = body.get("data").unwrap_or(&body);
        let title = data
            .pointer("/metadata/title")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&valid_url)
            .to_string();
        let markdown = data
            .get("markdown")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let description = data
            .pointer("/metadata/description")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);

        Ok(ScrapedDocument {
            url: valid_url,
            title,
            markdown,
            description,
        })
    }

    async fn crawl(&self, url: &str, limit: usize) -> AppResult<Vec<ScrapedDocument>> {
        let valid_url = validate_http_url(url)?;
        if self.is_hosted() && self.api_key.is_none() {
            return Err(AppError::validation(
                "Firecrawl API key not configured for crawling.",
            ));
        }

        let endpoint = format!("{}/v1/crawl", self.base_url);
        let resp = self
            .auth(self.http.post(&endpoint))
            .json(&json!({
                "url": valid_url,
                "limit": limit.clamp(1, 20),
                "scrapeOptions": { "formats": ["markdown"] }
            }))
            .send()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl crawl failed: {e}")))?;

        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| AppError::external(format!("Firecrawl crawl invalid JSON: {e}")))?;

        if !status.is_success() {
            let msg = body
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Firecrawl crawl error");
            return Err(AppError::external(format!(
                "Firecrawl HTTP {status}: {msg}"
            )));
        }

        // If Firecrawl returns immediate data, parse it; otherwise fallback to single scrape of root URL.
        if let Some(arr) = body.get("data").and_then(|v| v.as_array()) {
            let docs = arr
                .iter()
                .filter_map(|item| {
                    let md = item.get("markdown").and_then(|v| v.as_str())?;
                    let doc_url = item
                        .pointer("/metadata/sourceURL")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&valid_url)
                        .to_string();
                    let title = item
                        .pointer("/metadata/title")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&doc_url)
                        .to_string();
                    Some(ScrapedDocument {
                        url: doc_url,
                        title,
                        markdown: md.to_string(),
                        description: None,
                    })
                })
                .collect();
            return Ok(docs);
        }

        let single = self.scrape(&valid_url).await?;
        Ok(vec![single])
    }
}
