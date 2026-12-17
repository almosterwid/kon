use std::time::Duration;

use async_trait::async_trait;
use futures::{stream, StreamExt};
use neurovault_core::{AppError, AppResult};
use serde_json::{json, Value};

use crate::provider::{
    ChatRole, CompletionRequest, CompletionResponse, CompletionStream, LlmProvider,
};

fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

// ---------------------------------------------------------------------------
// Google Gemini Provider
// ---------------------------------------------------------------------------

pub struct GeminiProvider {
    api_key: String,
    base_url: String,
    model: String,
    http: reqwest::Client,
}

impl GeminiProvider {
    pub fn new(api_key: String, base_url: Option<String>, model: String) -> Self {
        let base = base_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://generativelanguage.googleapis.com".to_string());
        Self {
            api_key,
            base_url: base.trim_end_matches('/').to_string(),
            model,
            http: build_http_client(),
        }
    }

    fn build_payload(&self, request: &CompletionRequest) -> Value {
        let system_text: String = request
            .messages
            .iter()
            .filter(|m| m.role == ChatRole::System)
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");

        let contents: Vec<Value> = request
            .messages
            .iter()
            .filter(|m| m.role != ChatRole::System)
            .map(|m| {
                let role = match m.role {
                    ChatRole::Assistant => "model",
                    _ => "user",
                };
                json!({
                    "role": role,
                    "parts": [{ "text": m.content }]
                })
            })
            .collect();

        let mut gen_cfg = json!({
            "temperature": request.temperature,
            "maxOutputTokens": request.max_tokens
        });
        if request.json_mode {
            gen_cfg["responseMimeType"] = Value::String("application/json".to_string());
        }

        let mut payload = json!({
            "contents": contents,
            "generationConfig": gen_cfg
        });
        if !system_text.is_empty() {
            payload["systemInstruction"] = json!({
                "parts": [{ "text": system_text }]
            });
        }
        payload
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    fn provider_name(&self) -> &str {
        "gemini"
    }

    fn model_name(&self) -> &str {
        &self.model
    }

    async fn complete(&self, request: CompletionRequest) -> AppResult<CompletionResponse> {
        request.validate()?;
        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.base_url, self.model
        );
        let resp = self
            .http
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&self.build_payload(&request))
            .send()
            .await
            .map_err(|e| AppError::Provider {
                provider: "gemini".into(),
                message: format!("Network error: {e}"),
            })?;

        let status = resp.status();
        let body: Value = resp.json().await.map_err(|e| AppError::Provider {
            provider: "gemini".into(),
            message: format!("Failed parsing response JSON: {e}"),
        })?;

        if !status.is_success() {
            let err_msg = body
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("Gemini API returned an error");
            return Err(AppError::Provider {
                provider: "gemini".into(),
                message: format!("HTTP {status}: {err_msg}"),
            });
        }

        let text = body
            .pointer("/candidates/0/content/parts/0/text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let usage = body
            .pointer("/usageMetadata/totalTokenCount")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);

        Ok(CompletionResponse {
            content: text,
            model: self.model.clone(),
            provider: "gemini".to_string(),
            usage_tokens: usage,
        })
    }

    async fn stream(&self, request: CompletionRequest) -> AppResult<CompletionStream> {
        let resp = self.complete(request).await?;
        let chunks: Vec<AppResult<String>> = resp
            .content
            .split_inclusive(' ')
            .map(|s| Ok(s.to_string()))
            .collect();
        Ok(Box::pin(stream::iter(chunks)))
    }

    async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
        let mut results = Vec::with_capacity(texts.len());
        let url = format!(
            "{}/v1beta/models/text-embedding-004:embedContent",
            self.base_url
        );
        for text in texts {
            let resp = self
                .http
                .post(&url)
                .header("x-goog-api-key", &self.api_key)
                .json(&json!({
                    "content": { "parts": [{ "text": text }] }
                }))
                .send()
                .await
                .map_err(|e| AppError::Provider {
                    provider: "gemini".into(),
                    message: format!("Embedding request failed: {e}"),
                })?;

            let body: Value = resp.json().await.map_err(|e| AppError::Provider {
                provider: "gemini".into(),
                message: format!("Invalid embedding payload: {e}"),
            })?;

            let values = body
                .pointer("/embedding/values")
                .and_then(|v| v.as_array())
                .ok_or_else(|| AppError::Provider {
                    provider: "gemini".into(),
                    message: "Missing embedding values in Gemini response".into(),
                })?;
            let vec: Vec<f32> = values
                .iter()
                .filter_map(|v| v.as_f64().map(|n| n as f32))
                .collect();
            results.push(vec);
        }
        Ok(results)
    }
}

// ---------------------------------------------------------------------------
// Ollama Local Provider
// ---------------------------------------------------------------------------

pub struct OllamaProvider {
    base_url: String,
    model: String,
    http: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(base_url: String, model: String) -> Self {
        let base = if base_url.trim().is_empty() {
            "http://localhost:11434".to_string()
        } else {
            base_url
        };
        Self {
            base_url: base.trim_end_matches('/').to_string(),
            model,
            http: build_http_client(),
        }
    }
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    fn provider_name(&self) -> &str {
        "ollama"
    }

    fn model_name(&self) -> &str {
        &self.model
    }

    async fn complete(&self, request: CompletionRequest) -> AppResult<CompletionResponse> {
        request.validate()?;
        let url = format!("{}/api/chat", self.base_url);
        let mut payload = json!({
            "model": self.model,
            "messages": request.messages,
            "stream": false,
            "options": {
                "temperature": request.temperature,
                "num_predict": request.max_tokens
            }
        });
        if request.json_mode {
            payload["format"] = Value::String("json".to_string());
        }

        let resp = self
            .http
            .post(&url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| AppError::Provider {
                provider: "ollama".into(),
                message: format!("Cannot reach Ollama at {}: {e}", self.base_url),
            })?;

        let status = resp.status();
        let body: Value = resp.json().await.map_err(|e| AppError::Provider {
            provider: "ollama".into(),
            message: format!("Invalid JSON from Ollama: {e}"),
        })?;

        if !status.is_success() {
            let err = body
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Ollama request failed");
            return Err(AppError::Provider {
                provider: "ollama".into(),
                message: format!("HTTP {status}: {err}"),
            });
        }

        let content = body
            .pointer("/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let usage = body
            .get("eval_count")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);

        Ok(CompletionResponse {
            content,
            model: self.model.clone(),
            provider: "ollama".to_string(),
            usage_tokens: usage,
        })
    }

    async fn stream(&self, request: CompletionRequest) -> AppResult<CompletionStream> {
        request.validate()?;
        let url = format!("{}/api/chat", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(&json!({
                "model": self.model,
                "messages": request.messages,
                "stream": true,
                "options": { "temperature": request.temperature }
            }))
            .send()
            .await
            .map_err(|e| AppError::Provider {
                provider: "ollama".into(),
                message: format!("Ollama stream failed: {e}"),
            })?;

        let byte_stream = resp.bytes_stream().map(|item| {
            let bytes = item.map_err(|e| AppError::Provider {
                provider: "ollama".into(),
                message: e.to_string(),
            })?;
            let text = String::from_utf8_lossy(&bytes);
            let mut out = String::new();
            for line in text.lines() {
                if let Ok(val) = serde_json::from_str::<Value>(line) {
                    if let Some(chunk) = val.pointer("/message/content").and_then(|v| v.as_str()) {
                        out.push_str(chunk);
                    }
                }
            }
            Ok(out)
        });
        Ok(Box::pin(byte_stream))
    }

    async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
        let url = format!("{}/api/embed", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(&json!({
                "model": self.model,
                "input": texts
            }))
            .send()
            .await
            .map_err(|e| AppError::Provider {
                provider: "ollama".into(),
                message: format!("Ollama embed failed: {e}"),
            })?;

        let body: Value = resp.json().await.map_err(|e| AppError::Provider {
            provider: "ollama".into(),
            message: format!("Invalid Ollama embed JSON: {e}"),
        })?;

        let embeddings = body
            .get("embeddings")
            .and_then(|v| v.as_array())
            .ok_or_else(|| AppError::Provider {
                provider: "ollama".into(),
                message: "Missing embeddings array in Ollama response".into(),
            })?;

        Ok(embeddings
            .iter()
            .map(|row| {
                row.as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_f64().map(|n| n as f32))
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// OpenAI-Compatible Provider (LM Studio, llama.cpp, vLLM, OpenRouter, etc.)
// ---------------------------------------------------------------------------

pub struct OpenAiCompatibleProvider {
    base_url: String,
    api_key: Option<String>,
    model: String,
    http: reqwest::Client,
}

impl OpenAiCompatibleProvider {
    pub fn new(base_url: String, api_key: Option<String>, model: String) -> Self {
        let base = if base_url.trim().is_empty() {
            "https://openrouter.ai/api/v1".to_string()
        } else {
            base_url
        };
        Self {
            base_url: base.trim_end_matches('/').to_string(),
            api_key,
            model,
            http: build_http_client(),
        }
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatibleProvider {
    fn provider_name(&self) -> &str {
        "openai_compatible"
    }

    fn model_name(&self) -> &str {
        &self.model
    }

    async fn complete(&self, request: CompletionRequest) -> AppResult<CompletionResponse> {
        request.validate()?;
        let url = format!("{}/chat/completions", self.base_url);
        let mut payload = json!({
            "model": self.model,
            "messages": request.messages,
            "temperature": request.temperature,
            "max_tokens": request.max_tokens
        });
        if request.json_mode {
            payload["response_format"] = json!({ "type": "json_object" });
        }

        let mut req = self.http.post(&url).json(&payload);
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.bearer_auth(key);
        }

        let resp = req.send().await.map_err(|e| AppError::Provider {
            provider: "openai_compatible".into(),
            message: format!("Network error reaching {}: {e}", self.base_url),
        })?;

        let status = resp.status();
        let body: Value = resp.json().await.map_err(|e| AppError::Provider {
            provider: "openai_compatible".into(),
            message: format!("Invalid JSON response: {e}"),
        })?;

        if !status.is_success() {
            let msg = body
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("OpenAI-compatible endpoint returned an error");
            return Err(AppError::Provider {
                provider: "openai_compatible".into(),
                message: format!("HTTP {status}: {msg}"),
            });
        }

        let content = body
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let usage = body
            .pointer("/usage/total_tokens")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);

        Ok(CompletionResponse {
            content,
            model: self.model.clone(),
            provider: "openai_compatible".to_string(),
            usage_tokens: usage,
        })
    }

    async fn stream(&self, request: CompletionRequest) -> AppResult<CompletionStream> {
        let resp = self.complete(request).await?;
        let chunks: Vec<AppResult<String>> = resp
            .content
            .split_inclusive(' ')
            .map(|s| Ok(s.to_string()))
            .collect();
        Ok(Box::pin(stream::iter(chunks)))
    }

    async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
        let url = format!("{}/embeddings", self.base_url);
        let mut req = self.http.post(&url).json(&json!({
            "model": self.model,
            "input": texts
        }));
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await.map_err(|e| AppError::Provider {
            provider: "openai_compatible".into(),
            message: format!("Embeddings error: {e}"),
        })?;
        let body: Value = resp.json().await.map_err(|e| AppError::Provider {
            provider: "openai_compatible".into(),
            message: format!("Invalid embeddings JSON: {e}"),
        })?;
        let data =
            body.get("data")
                .and_then(|v| v.as_array())
                .ok_or_else(|| AppError::Provider {
                    provider: "openai_compatible".into(),
                    message: "Missing data array in embeddings response".into(),
                })?;
        Ok(data
            .iter()
            .map(|entry| {
                entry
                    .get("embedding")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|n| n.as_f64().map(|x| x as f32))
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect())
    }
}
