use chrono::Utc;
use neurovault_ai_providers::{ChatMessage, CompletionRequest, LlmProvider};
use neurovault_core::{AppResult, ClaimVerdict, EvidenceCitation};
use neurovault_firecrawl::SearchEvidence;
use serde::Deserialize;
use tracing::warn;

#[derive(Debug, Clone)]
pub struct ClaimEvaluation {
    pub verdict: ClaimVerdict,
    pub confidence: f32,
    pub rationale: String,
    pub citations: Vec<EvidenceCitation>,
}

#[derive(Deserialize)]
struct ClaimsJson {
    #[serde(default)]
    claims: Vec<String>,
}

#[derive(Deserialize)]
struct QueriesJson {
    #[serde(default)]
    queries: Vec<String>,
}

#[derive(Deserialize)]
struct EvaluationJson {
    verdict: String,
    confidence: f32,
    rationale: String,
}

fn strip_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim().trim_end_matches("```").trim()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim().trim_end_matches("```").trim()
    } else {
        trimmed
    }
}

/// Stage 1: Extract atomic, falsifiable claims from a note.
pub async fn extract_atomic_claims(
    title: &str,
    content: &str,
    llm: Option<&dyn LlmProvider>,
) -> AppResult<Vec<String>> {
    if let Some(provider) = llm {
        let prompt = format!(
            "Extract up to 5 atomic, verifiable factual claims from the note below. Ignore subjective opinions or headings.\n\
             Return strict JSON: {{\"claims\": [\"claim 1\", \"claim 2\"]}}.\n\n\
             Title: {title}\nContent:\n{}",
            content.chars().take(4500).collect::<String>()
        );
        let req = CompletionRequest {
            messages: vec![
                ChatMessage::system("You extract concise atomic factual claims as strict JSON."),
                ChatMessage::user(prompt),
            ],
            temperature: 0.1,
            max_tokens: 700,
            json_mode: true,
        };
        match provider.complete(req).await {
            Ok(resp) => {
                if let Ok(parsed) = serde_json::from_str::<ClaimsJson>(strip_fences(&resp.content))
                {
                    let filtered: Vec<String> = parsed
                        .claims
                        .into_iter()
                        .map(|c| c.trim().to_string())
                        .filter(|c| c.len() >= 14)
                        .take(5)
                        .collect();
                    if !filtered.is_empty() {
                        return Ok(filtered);
                    }
                }
            }
            Err(err) => {
                warn!(error = %err, "LLM claim extraction failed; using heuristic claim splitter");
            }
        }
    }

    Ok(heuristic_extract_claims(content))
}

fn heuristic_extract_claims(content: &str) -> Vec<String> {
    let mut claims = Vec::new();
    for line in content.lines() {
        let trimmed = line
            .trim()
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("```") {
            continue;
        }
        let cleaned = trimmed.replace("[[", "").replace("]]", "");
        for sentence in cleaned.split(". ") {
            let s = sentence.trim().trim_end_matches('.');
            if s.len() >= 28 && s.len() <= 240 && !s.ends_with('?') {
                let candidate = format!("{s}.");
                if !claims.contains(&candidate) {
                    claims.push(candidate);
                }
            }
            if claims.len() >= 4 {
                return claims;
            }
        }
    }
    claims
}

/// Stage 2: Generate targeted web search queries for an atomic claim.
pub async fn generate_search_queries(
    claim: &str,
    llm: Option<&dyn LlmProvider>,
) -> AppResult<Vec<String>> {
    if let Some(provider) = llm {
        let prompt = format!(
            "Generate 2 concise web search queries to fact-check the following claim using primary sources.\n\
             Return strict JSON: {{\"queries\": [\"query 1\", \"query 2\"]}}.\n\nClaim: {claim}"
        );
        let req = CompletionRequest {
            messages: vec![
                ChatMessage::system(
                    "You craft neutral, primary-source search queries. Output JSON only.",
                ),
                ChatMessage::user(prompt),
            ],
            temperature: 0.1,
            max_tokens: 240,
            json_mode: true,
        };
        if let Ok(resp) = provider.complete(req).await {
            if let Ok(parsed) = serde_json::from_str::<QueriesJson>(strip_fences(&resp.content)) {
                let queries: Vec<String> = parsed
                    .queries
                    .into_iter()
                    .map(|q| q.trim().to_string())
                    .filter(|q| !q.is_empty())
                    .take(2)
                    .collect();
                if !queries.is_empty() {
                    return Ok(queries);
                }
            }
        }
    }

    // Heuristic concise query fallback
    let compact: String = claim
        .split_whitespace()
        .filter(|w| w.len() > 2)
        .take(12)
        .collect::<Vec<_>>()
        .join(" ");
    Ok(vec![compact])
}

/// Stage 4: Compare an atomic claim against gathered Firecrawl evidence using the active LLM.
pub async fn evaluate_claim_with_evidence(
    claim: &str,
    evidence: &[SearchEvidence],
    llm: Option<&dyn LlmProvider>,
) -> AppResult<ClaimEvaluation> {
    let now = Utc::now();
    let citations: Vec<EvidenceCitation> = evidence
        .iter()
        .take(4)
        .map(|ev| EvidenceCitation {
            title: ev.title.clone(),
            url: ev.url.clone(),
            snippet: ev.snippet.clone(),
            retrieved_at: now,
        })
        .collect();

    if evidence.is_empty() {
        return Ok(ClaimEvaluation {
            verdict: ClaimVerdict::Unverified,
            confidence: 0.25,
            rationale: "No live web evidence retrieved (configure Firecrawl in Settings to enable web evidence retrieval).".to_string(),
            citations,
        });
    }

    if let Some(provider) = llm {
        let evidence_block = evidence
            .iter()
            .take(4)
            .enumerate()
            .map(|(i, ev)| {
                let body = ev
                    .markdown
                    .as_deref()
                    .unwrap_or(&ev.snippet)
                    .chars()
                    .take(1200)
                    .collect::<String>();
                format!("[Source {}] {} ({})\n{}\n", i + 1, ev.title, ev.url, body)
            })
            .collect::<Vec<_>>()
            .join("\n");

        let prompt = format!(
            "Compare the claim strictly against the retrieved evidence.\n\
             Classify verdict as one of: \"supported\", \"disputed\", or \"unverified\".\n\
             Provide confidence between 0.0 and 1.0 and a concise 1-2 sentence rationale citing the evidence.\n\
             Return strict JSON: {{\"verdict\":\"supported|disputed|unverified\",\"confidence\":0.85,\"rationale\":\"...\"}}\n\n\
             Claim: {claim}\n\nEvidence:\n{evidence_block}"
        );

        let req = CompletionRequest {
            messages: vec![
                ChatMessage::system(
                    "You are a rigorous fact-checking evaluator. Never fabricate citations; base verdict strictly on the provided evidence. Output JSON only.",
                ),
                ChatMessage::user(prompt),
            ],
            temperature: 0.05,
            max_tokens: 450,
            json_mode: true,
        };

        if let Ok(resp) = provider.complete(req).await {
            if let Ok(parsed) = serde_json::from_str::<EvaluationJson>(strip_fences(&resp.content))
            {
                return Ok(ClaimEvaluation {
                    verdict: ClaimVerdict::from_str_lossy(&parsed.verdict),
                    confidence: parsed.confidence.clamp(0.0, 1.0),
                    rationale: parsed.rationale.trim().to_string(),
                    citations,
                });
            }
        }
    }

    // Deterministic lexical overlap evaluation fallback when no LLM is configured
    let claim_terms: Vec<String> = claim
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 4)
        .map(ToString::to_string)
        .collect();
    let corpus = evidence
        .iter()
        .map(|e| format!("{} {}", e.snippet, e.markdown.as_deref().unwrap_or("")))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();

    let hits = claim_terms
        .iter()
        .filter(|t| corpus.contains(t.as_str()))
        .count();
    let overlap = if claim_terms.is_empty() {
        0.0
    } else {
        hits as f32 / claim_terms.len() as f32
    };

    let has_contradiction = corpus.contains("false")
        || corpus.contains("refuted")
        || corpus.contains("incorrect")
        || corpus.contains("well below")
        || corpus.contains("contradict");

    let (verdict, confidence, rationale) = if has_contradiction && overlap > 0.25 {
        (
            ClaimVerdict::Disputed,
            (0.55 + overlap * 0.35).min(0.92),
            "Retrieved web sources contain counter-evidence conflicting with this claim; configure an LLM in Settings for deeper synthesis.".to_string(),
        )
    } else if overlap >= 0.45 {
        (
            ClaimVerdict::Supported,
            (0.55 + overlap * 0.35).min(0.90),
            "Retrieved web sources corroborate key terms and assertions in this claim.".to_string(),
        )
    } else {
        (
            ClaimVerdict::Unverified,
            0.35,
            "Retrieved sources do not decisively confirm or refute this claim.".to_string(),
        )
    };

    Ok(ClaimEvaluation {
        verdict,
        confidence,
        rationale,
        citations,
    })
}
