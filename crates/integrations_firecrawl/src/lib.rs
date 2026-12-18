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
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(45))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::with_client(base_url, api_key, http)
    }

    pub fn with_client(base_url: String, api_key: Option<String>, http: reqwest::Client) -> Self {
        let cleaned = if base_url.trim().is_empty() {
            "https://api.firecrawl.dev".to_string()
        } else {
            base_url.trim().trim_end_matches('/').to_string()
        };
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

/// Multi-source Smart Web Search client.
/// Uses Firecrawl when configured, and seamlessly augments or falls back to open,
/// zero-key public knowledge APIs (Wikipedia Search, DuckDuckGo Instant Answer,
/// and Crossref scholarly works) so fact-checking works both WITH and WITHOUT AI
/// or paid web-search keys.
#[derive(Clone)]
pub struct SmartWebSearchClient {
    firecrawl: FirecrawlClient,
    http: reqwest::Client,
}

impl SmartWebSearchClient {
    pub fn new(firecrawl: FirecrawlClient) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(14))
            .user_agent("KonKnowledgeGraph/2.0 (https://konsumi.loc.cc)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::with_client(firecrawl, http)
    }

    pub fn with_client(firecrawl: FirecrawlClient, http: reqwest::Client) -> Self {
        Self { firecrawl, http }
    }

    async fn search_wikipedia(&self, query: &str, limit: usize) -> Vec<SearchEvidence> {
        let resp = self
            .http
            .get("https://en.wikipedia.org/w/api.php")
            .query(&[
                ("action", "query"),
                ("list", "search"),
                ("srsearch", query),
                ("format", "json"),
                ("utf8", "1"),
                ("srlimit", &limit.clamp(1, 5).to_string()),
            ])
            .send()
            .await;

        let Ok(resp) = resp else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(body) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let items = body
            .pointer("/query/search")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        items
            .into_iter()
            .filter_map(|item| {
                let title = item.get("title")?.as_str()?.trim().to_string();
                let raw_snip = item
                    .get("snippet")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let snippet = strip_html_tags(raw_snip);
                let slug = title.replace(' ', "_");
                let url = format!("https://en.wikipedia.org/wiki/{slug}");
                Some(SearchEvidence {
                    title: format!("{title} — Wikipedia"),
                    url,
                    snippet: snippet.clone(),
                    markdown: Some(snippet),
                })
            })
            .collect()
    }

    async fn search_duckduckgo(&self, query: &str) -> Vec<SearchEvidence> {
        let resp = self
            .http
            .get("https://api.duckduckgo.com/")
            .query(&[
                ("q", query),
                ("format", "json"),
                ("no_html", "1"),
                ("skip_disambig", "1"),
            ])
            .send()
            .await;

        let Ok(resp) = resp else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(body) = resp.json::<Value>().await else {
            return Vec::new();
        };

        let mut out = Vec::new();
        let abstract_txt = body
            .get("AbstractText")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let abstract_url = body
            .get("AbstractURL")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let heading = body
            .get("Heading")
            .and_then(|v| v.as_str())
            .unwrap_or(query)
            .trim();

        if !abstract_txt.is_empty() && !abstract_url.is_empty() {
            out.push(SearchEvidence {
                title: format!("{heading} — Reference Abstract"),
                url: abstract_url.to_string(),
                snippet: abstract_txt.to_string(),
                markdown: Some(abstract_txt.to_string()),
            });
        }

        if let Some(topics) = body.get("RelatedTopics").and_then(|v| v.as_array()) {
            for t in topics.iter().take(2) {
                let txt = t.get("Text").and_then(|v| v.as_str()).unwrap_or("").trim();
                let url = t
                    .get("FirstURL")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !txt.is_empty() && !url.is_empty() {
                    out.push(SearchEvidence {
                        title: txt.chars().take(72).collect(),
                        url: url.to_string(),
                        snippet: txt.to_string(),
                        markdown: Some(txt.to_string()),
                    });
                }
            }
        }
        out
    }

    async fn search_crossref(&self, query: &str, limit: usize) -> Vec<SearchEvidence> {
        let resp = self
            .http
            .get("https://api.crossref.org/works")
            .query(&[
                ("query", query),
                ("rows", &limit.clamp(1, 3).to_string()),
                ("select", "DOI,title,URL,publisher,published-print,abstract"),
            ])
            .send()
            .await;

        let Ok(resp) = resp else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(body) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let items = body
            .pointer("/message/items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        items
            .into_iter()
            .filter_map(|item| {
                let title = item
                    .get("title")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str())?
                    .trim()
                    .to_string();
                let url = item
                    .get("URL")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
                    .or_else(|| {
                        item.get("DOI")
                            .and_then(|v| v.as_str())
                            .map(|d| format!("https://doi.org/{d}"))
                    })?;
                let publisher = item
                    .get("publisher")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Academic Publication");
                let raw_abs = item
                    .get("abstract")
                    .and_then(|v| v.as_str())
                    .map(strip_html_tags)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Published by {publisher}. Primary scholarly work matching \"{title}\"."));
                let snippet: String = raw_abs.chars().take(340).collect();
                Some(SearchEvidence {
                    title,
                    url,
                    snippet: snippet.clone(),
                    markdown: Some(raw_abs.chars().take(1200).collect()),
                })
            })
            .collect()
    }
}

#[async_trait]
impl WebEvidenceClient for SmartWebSearchClient {
    async fn search(&self, query: &str, limit: usize) -> AppResult<Vec<SearchEvidence>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let mut combined = Vec::new();
        if self.firecrawl.has_credentials() {
            if let Ok(mut fc_hits) = self.firecrawl.search(trimmed, limit).await {
                combined.append(&mut fc_hits);
            }
        }

        // If Firecrawl is not configured or returned fewer results than requested,
        // run concurrent open web & scholarly API searches with zero API keys needed.
        if combined.len() < limit {
            let (wiki, ddg, xrefs) = tokio::join!(
                self.search_wikipedia(trimmed, limit.min(3)),
                self.search_duckduckgo(trimmed),
                self.search_crossref(trimmed, 2),
            );
            combined.extend(wiki);
            combined.extend(ddg);
            combined.extend(xrefs);
        }

        // Deduplicate by URL while preserving priority order
        let mut seen = std::collections::HashSet::new();
        combined.retain(|ev| seen.insert(ev.url.to_ascii_lowercase()));
        combined.truncate(limit.clamp(1, 8));
        Ok(combined)
    }

    async fn scrape(&self, url: &str) -> AppResult<ScrapedDocument> {
        self.firecrawl.scrape(url).await
    }

    async fn crawl(&self, url: &str, limit: usize) -> AppResult<Vec<ScrapedDocument>> {
        self.firecrawl.crawl(url, limit).await
    }
}

pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_snippets_cleanly() {
        let raw = "The <span class=\"searchmatch\">Argon2id</span> &amp; RFC 9106 &quot;default&quot; mode.";
        assert_eq!(
            strip_html_tags(raw),
            "The Argon2id & RFC 9106 \"default\" mode."
        );
    }
}
