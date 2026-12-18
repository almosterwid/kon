use std::collections::HashSet;
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Utc;
use neurovault_ai_providers::{ChatMessage, CompletionRequest, LlmProvider};
use neurovault_core::{
    AppError, AppResult, AssistantActionRecord, AssistantAttachmentInput, AssistantMiniEdge,
    AssistantMiniNode, AssistantReply, AssistantTurnInput, CreateKnowledgeInput, GraphNode,
    KnowledgeGraphSnapshot, KnowledgeItem, NodeKind, ProviderKind, ReviewDecision, SmartSearchMode,
    SourceKind, ThemePreference, VerificationClaim,
};
use neurovault_firecrawl::{FirecrawlClient, SmartWebSearchClient};
use neurovault_import_export::import_bytes;
use serde::Deserialize;
use uuid::Uuid;

use crate::server::state::AppState;

/// Strict 3 MB upload limit for local files attached directly inside Kon Assistant chat.
pub const MAX_CHAT_LOCAL_ATTACHMENT_BYTES: usize = 3 * 1024 * 1024;

const KON_SITE_GUIDE: &str = "\
Kon v2 Website Capabilities:
- Collection (/collection): Create/edit Markdown notes with [[wikilinks]], clip URLs via Firecrawl, drag-and-drop or import .md/.zip/.txt/.pdf/.docx/.html/.csv/.json, export Obsidian ZIP/JSON/CSV/PDF/SVG/PNG, archive binary originals to IDrive e2/S3 with Download Original.
- Knowledge Graph (/graph): Interactive Rust/WASM force-directed graph. Toggle 'Connect Nodes' or hold Shift+Drag to visually connect any two nodes without restriction; click '+ Node' to add standalone Concept/Note/Source nodes; select any node and click 'Delete Node' or press Delete/Backspace to remove it interactively. Filter by tag/source/status/orphans, toggle Local vs Global graph.
- Knowledge Checking (/verify): Smart Web Search works WITHOUT AI (0 tokens via Wikipedia, Crossref, DuckDuckGo & Firecrawl) or WITH AI synthesis. Also verifies single notes or bulk topics with timestamped Supported/Disputed/Unverified verdicts and Accept/Edit/Reject review.
- Kon Assistant (/assistant): Theme-adaptive AI chat that answers questions about your vault and Kon, verifies claims with primary-source citations and mini neighborhood graphs, accepts local attachments (<=3 MB) or any vault note, and supports Copilot Auto-Control to create notes/nodes, connect/delete nodes, verify claims, switch themes (Midnight, Yellow Cyberpunk, Light), or navigate pages.
- Settings (/settings): Configure Google Gemini, local Ollama, any OpenAI-compatible endpoint, Firecrawl, and interface theme (Midnight / Yellow Cyberpunk / Light / System). All API keys are encrypted at rest with ChaCha20-Poly1305.";

#[derive(Deserialize)]
struct CopilotEnvelope {
    answer: String,
    #[serde(default)]
    actions: Vec<CopilotActionSpec>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum CopilotActionSpec {
    CreateNote {
        title: String,
        #[serde(default)]
        content: String,
        #[serde(default)]
        tags: Vec<String>,
    },
    CreateNode {
        label: String,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default)]
        tags: Vec<String>,
    },
    ConnectNodes {
        source: String,
        target: String,
        #[serde(default)]
        relation: Option<String>,
    },
    DeleteNode {
        label: String,
    },
    VerifyClaim {
        claim: String,
    },
    SwitchTheme {
        theme: String,
    },
    Navigate {
        route: String,
    },
}

struct ResolvedAttachment {
    label: String,
    excerpt: String,
    vault_item_id: Option<Uuid>,
}

pub async fn run_assistant_chat(
    state: &AppState,
    user_id: Uuid,
    prompt: &str,
    history: Vec<AssistantTurnInput>,
    attachments: Vec<AssistantAttachmentInput>,
    copilot_mode: bool,
    force_verify: bool,
) -> AppResult<AssistantReply> {
    let clean_prompt = prompt.trim();
    if clean_prompt.is_empty() {
        return Err(AppError::validation(
            "Enter a question, claim, or instruction for Kon Assistant.",
        ));
    }

    // 1. Resolve & strictly validate attachments (3 MB max for local files; unlimited DB ref for vault notes)
    let mut resolved_attachments = Vec::new();
    for att in attachments.into_iter().take(4) {
        if att.kind == "vault_note" {
            if let Some(item_id) = att.vault_item_id {
                if let Ok(item) = state.knowledge.get(user_id, item_id).await {
                    resolved_attachments.push(ResolvedAttachment {
                        label: format!("Vault Note [[{}]]", item.title),
                        excerpt: item.content.chars().take(2400).collect(),
                        vault_item_id: Some(item.id),
                    });
                }
            }
        } else if let Some(b64) = att.base64_data {
            let _upload_permit = state
                .upload_semaphore
                .acquire()
                .await
                .map_err(|_| AppError::internal("Upload semaphore closed"))?;
            let bytes = BASE64
                .decode(b64.trim())
                .map_err(|e| AppError::validation(format!("Invalid attachment encoding: {e}")))?;
            if bytes.len() > MAX_CHAT_LOCAL_ATTACHMENT_BYTES {
                return Err(AppError::validation(format!(
                    "Local chat attachment \"{}\" exceeds the 3 MB limit ({:.1} MB). To reference larger files, import them in Collection and attach the vault note instead.",
                    att.name,
                    bytes.len() as f64 / (1024.0 * 1024.0)
                )));
            }
            let text_content = match import_bytes(&att.name, &bytes) {
                Ok(parsed) => parsed
                    .notes
                    .into_iter()
                    .map(|n| format!("# {}\n{}", n.title, n.content))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
                Err(_) => String::from_utf8_lossy(&bytes).to_string(),
            };
            resolved_attachments.push(ResolvedAttachment {
                label: format!("Local File ({})", att.name),
                excerpt: text_content.chars().take(2400).collect(),
                vault_item_id: None,
            });
        }
    }

    // 2. Resolve active LLM & local status
    let llm = state.providers.resolve_default_llm(user_id).await?;
    let saved_configs = state
        .providers
        .list_public_configs(user_id)
        .await
        .unwrap_or_default();
    let is_local_model = match llm.as_ref() {
        None => true,
        Some(p) => {
            p.provider_name().eq_ignore_ascii_case("ollama")
                || saved_configs.iter().any(|c| {
                    c.is_default
                        && (c.kind == ProviderKind::Ollama
                            || c.base_url.contains("localhost")
                            || c.base_url.contains("127.0.0.1")
                            || c.base_url.contains("host.docker.internal"))
                })
        }
    };
    let (used_provider, used_model) = match llm.as_ref() {
        Some(p) => (p.provider_name().to_string(), p.model_name().to_string()),
        None => ("kon-local".to_string(), "smart-vault-v2".to_string()),
    };

    if llm.is_some() {
        state.providers.check_rate_limit(user_id)?;
    }

    let items = state.knowledge.list(user_id).await?;
    let snapshot = state.graph.get_snapshot(user_id).await?;
    let (fc_url, fc_key) = state
        .providers
        .resolve_firecrawl_credentials(user_id)
        .await?;
    let web_client = Arc::new(SmartWebSearchClient::with_client(
        FirecrawlClient::with_client(fc_url, fc_key, state.http.clone()),
        state.http.clone(),
    ));

    // 3. Explicit Claim / Note Verification Flow (produces Claim Cards + Local Neighborhood Graph)
    let lower_prompt = clean_prompt.to_ascii_lowercase();
    let wants_verify = force_verify
        || lower_prompt.starts_with("verify ")
        || lower_prompt.starts_with("fact-check ")
        || lower_prompt.starts_with("fact check ")
        || lower_prompt.contains("still supported")
        || lower_prompt.contains("verify my latest note");

    if force_verify || (wants_verify && !copilot_mode) {
        return handle_verify_turn(
            state,
            clean_prompt,
            &items,
            &snapshot,
            &resolved_attachments,
            llm,
            web_client,
            used_provider,
            used_model,
            is_local_model,
        )
        .await;
    }

    // 4. Rank relevant vault notes for RAG context
    let relevant_notes = rank_relevant_notes(clean_prompt, &items, &resolved_attachments);

    // 5. Copilot Auto-Control Mode OR Standard Knowledge + Website Chat
    let mut actions_executed: Vec<AssistantActionRecord> = Vec::new();
    let mut claims_out: Vec<VerificationClaim> = Vec::new();
    let answer_text: String;
    let mut kicker = if copilot_mode {
        "COPILOT AUTO-CONTROL".to_string()
    } else {
        "KON ASSISTANT".to_string()
    };

    if let Some(provider) = llm.as_ref() {
        let context_block = build_context_block(
            &relevant_notes,
            &resolved_attachments,
            &snapshot,
            items.len(),
        );
        let mut messages = Vec::new();

        if copilot_mode {
            messages.push(ChatMessage::system(format!(
                "You are Kon Assistant operating in COPILOT AUTO-CONTROL mode. \
                 You can answer questions about the user's knowledge vault, general topics, and the Kon web app, AND execute website actions when requested.\n\n\
                 {KON_SITE_GUIDE}\n\n\
                 Return STRICT JSON matching:\n\
                 {{\"answer\":\"markdown response using [[Note Title]] references where helpful\",\"actions\":[...]}}\n\
                 Allowed action objects in `actions` (use empty [] if no action is requested):\n\
                 - {{\"type\":\"create_note\",\"title\":\"...\",\"content\":\"...\",\"tags\":[\"...\"]}}\n\
                 - {{\"type\":\"create_node\",\"label\":\"...\",\"kind\":\"concept|note|source\",\"summary\":\"...\",\"tags\":[\"...\"]}}\n\
                 - {{\"type\":\"connect_nodes\",\"source\":\"existing or new node label\",\"target\":\"existing or new node label\",\"relation\":\"relates to\"}}\n\
                 - {{\"type\":\"delete_node\",\"label\":\"exact node label\"}}\n\
                 - {{\"type\":\"verify_claim\",\"claim\":\"factual claim to check via Smart Web Search\"}}\n\
                 - {{\"type\":\"switch_theme\",\"theme\":\"midnight|cyberpunk|light\"}}\n\
                 - {{\"type\":\"navigate\",\"route\":\"/collection|/graph|/verify|/settings|/assistant\"}}\n\
                 Keep answers concise, direct, and grounded in the vault context."
            )));
        } else {
            messages.push(ChatMessage::system(format!(
                "You are Kon Assistant, a precision research & knowledge-graph copilot inside the Kon web app. \
                 Answer questions clearly using the user's vault notes, attached files, general knowledge, and Kon's website features. \
                 Reference vault notes using [[Note Title]] syntax so the UI renders interactive links. Avoid filler.\n\n\
                 {KON_SITE_GUIDE}"
            )));
        }

        for turn in history.iter().rev().take(6).rev() {
            if turn.role == "assistant" {
                messages.push(ChatMessage::assistant(turn.text.clone()));
            } else {
                messages.push(ChatMessage::user(turn.text.clone()));
            }
        }

        messages.push(ChatMessage::user(format!(
            "VAULT & CONTEXT:\n{context_block}\n\nUSER REQUEST:\n{clean_prompt}"
        )));

        let req = CompletionRequest {
            messages,
            temperature: if copilot_mode { 0.15 } else { 0.3 },
            max_tokens: 1100,
            json_mode: copilot_mode,
        };

        match provider.complete(req).await {
            Ok(resp) => {
                if copilot_mode {
                    if let Ok(env) =
                        serde_json::from_str::<CopilotEnvelope>(strip_fences(&resp.content))
                    {
                        answer_text = env.answer;
                        for act in env.actions.into_iter().take(5) {
                            execute_copilot_action(
                                state,
                                user_id,
                                act,
                                llm.clone(),
                                web_client.clone(),
                                &mut actions_executed,
                                &mut claims_out,
                            )
                            .await;
                        }
                    } else {
                        answer_text = resp.content;
                    }
                } else {
                    answer_text = resp.content;
                }
            }
            Err(err) => {
                answer_text = format!(
                    "The configured AI model returned an error (`{err}`). Falling back to local vault retrieval:\n\n{}",
                    build_local_fallback_answer(
                        clean_prompt,
                        &relevant_notes,
                        &resolved_attachments,
                        &items,
                        &snapshot
                    )
                );
            }
        }
    } else {
        // Zero-LLM Local Smart Mode (still handles Copilot commands + Vault Q&A + Website Help!)
        if copilot_mode {
            let parsed_actions = parse_heuristic_copilot_actions(clean_prompt);
            for act in parsed_actions {
                execute_copilot_action(
                    state,
                    user_id,
                    act,
                    None,
                    web_client.clone(),
                    &mut actions_executed,
                    &mut claims_out,
                )
                .await;
            }
        }

        if !actions_executed.is_empty() {
            let bullets = actions_executed
                .iter()
                .map(|a| format!("- **{}**: {}", a.action, a.summary))
                .collect::<Vec<_>>()
                .join("\n");
            answer_text = format!(
                "Executed {} Copilot action(s) directly in your workspace:\n\n{bullets}",
                actions_executed.len()
            );
        } else {
            answer_text = build_local_fallback_answer(
                clean_prompt,
                &relevant_notes,
                &resolved_attachments,
                &items,
                &snapshot,
            );
        }
    }

    if !actions_executed.is_empty() {
        kicker = format!(
            "COPILOT AUTO-CONTROL · {} ACTION{}",
            actions_executed.len(),
            if actions_executed.len() == 1 { "" } else { "S" }
        );
    } else if !claims_out.is_empty() {
        kicker = format!("CLAIM-LEVEL AUDIT · {} CLAIMS", claims_out.len());
    }

    // Reload snapshot if Copilot modified the graph so the mini-graph reflects the latest nodes/edges
    let latest_snap = if !actions_executed.is_empty() {
        state.graph.get_snapshot(user_id).await.unwrap_or(snapshot)
    } else {
        snapshot
    };
    let focus_label = relevant_notes
        .first()
        .map(|n| n.title.as_str())
        .or_else(|| {
            actions_executed
                .first()
                .and_then(|a| a.target_id)
                .and_then(|tid| {
                    latest_snap
                        .nodes
                        .iter()
                        .find(|n| n.id == tid)
                        .map(|n| n.label.as_str())
                })
        });
    let (mini_nodes, mini_edges) =
        build_local_neighborhood(&latest_snap, focus_label, clean_prompt);

    Ok(AssistantReply {
        kicker,
        answer: answer_text,
        claims: claims_out,
        actions: actions_executed,
        mini_nodes,
        mini_edges,
        used_provider,
        used_model,
        is_local_model,
        copilot_used: copilot_mode,
        created_at: Utc::now(),
    })
}

#[allow(clippy::too_many_arguments)]
async fn handle_verify_turn(
    state: &AppState,
    prompt: &str,
    items: &[KnowledgeItem],
    snapshot: &KnowledgeGraphSnapshot,
    resolved_attachments: &[ResolvedAttachment],
    llm: Option<Arc<dyn LlmProvider>>,
    web_client: Arc<SmartWebSearchClient>,
    used_provider: String,
    used_model: String,
    is_local_model: bool,
) -> AppResult<AssistantReply> {
    let lower = prompt.to_ascii_lowercase();

    // Check if the user referenced an attached vault note, "latest note", or a note by title
    let target_item = resolved_attachments
        .iter()
        .find_map(|a| a.vault_item_id)
        .and_then(|id| items.iter().find(|it| it.id == id))
        .or_else(|| {
            if lower.contains("latest note") || lower.contains("recent note") {
                items.first()
            } else {
                items.iter().find(|it| {
                    let t = it.title.to_ascii_lowercase();
                    lower.contains(&t)
                        || t.split_whitespace()
                            .filter(|w| w.len() > 4)
                            .any(|w| lower.contains(w))
                })
            }
        });

    if let Some(item) = target_item {
        let run = state
            .verification
            .verify_item(item, llm, web_client)
            .await?;
        let supported = run
            .claims
            .iter()
            .filter(|c| c.verdict == neurovault_core::ClaimVerdict::Supported)
            .count();
        let disputed = run
            .claims
            .iter()
            .filter(|c| c.verdict == neurovault_core::ClaimVerdict::Disputed)
            .count();
        let answer = format!(
            "I decomposed [[{}]] into {} atomic claim(s) and checked each against live web sources. {} supported, {} disputed.",
            item.title,
            run.claims.len(),
            supported,
            disputed
        );
        let (mini_nodes, mini_edges) =
            build_local_neighborhood(snapshot, Some(&item.title), prompt);

        return Ok(AssistantReply {
            kicker: format!("CLAIM-LEVEL AUDIT · {} CLAIMS", run.claims.len()),
            answer,
            claims: run.claims,
            actions: Vec::new(),
            mini_nodes,
            mini_edges,
            used_provider: run.provider_name,
            used_model: run.model_name,
            is_local_model,
            copilot_used: false,
            created_at: Utc::now(),
        });
    }

    // Otherwise run Smart Web Search directly on the user's claim text
    let mode = if llm.is_some() {
        SmartSearchMode::AiSynthesized
    } else {
        SmartSearchMode::DirectWeb
    };
    let clean_claim = prompt
        .trim_start_matches("verify ")
        .trim_start_matches("Verify ")
        .trim_start_matches("fact-check ")
        .trim_start_matches("fact check ")
        .trim();
    let res = state
        .verification
        .smart_web_check(clean_claim, mode, llm, web_client)
        .await?;

    let claim = VerificationClaim {
        id: Uuid::new_v4(),
        run_id: Uuid::new_v4(),
        knowledge_item_id: Uuid::nil(),
        claim_text: res.query.clone(),
        search_queries: vec![res.query.clone()],
        verdict: res.verdict,
        confidence: res.confidence,
        rationale: res.rationale.clone(),
        citations: res.citations.clone(),
        user_decision: ReviewDecision::Pending,
        user_note: None,
        checked_at: res.checked_at,
    };
    let (mini_nodes, mini_edges) = build_local_neighborhood(snapshot, None, clean_claim);

    Ok(AssistantReply {
        kicker: "CLAIM-LEVEL AUDIT · 1 CLAIM".to_string(),
        answer: format!(
            "Checked your claim via Smart Web Search ({}/{}): {}",
            res.provider_name, res.model_name, res.rationale
        ),
        claims: vec![claim],
        actions: Vec::new(),
        mini_nodes,
        mini_edges,
        used_provider,
        used_model,
        is_local_model,
        copilot_used: false,
        created_at: Utc::now(),
    })
}

async fn execute_copilot_action(
    state: &AppState,
    user_id: Uuid,
    action: CopilotActionSpec,
    llm: Option<Arc<dyn LlmProvider>>,
    web_client: Arc<SmartWebSearchClient>,
    records: &mut Vec<AssistantActionRecord>,
    claims_out: &mut Vec<VerificationClaim>,
) {
    match action {
        CopilotActionSpec::CreateNote {
            title,
            content,
            tags,
        } => {
            let body = if content.trim().is_empty() {
                format!("# {title}\n\nCreated via Kon Copilot.")
            } else {
                content
            };
            if let Ok(item) = state
                .knowledge
                .create(
                    user_id,
                    CreateKnowledgeInput {
                        title: title.clone(),
                        content: body,
                        source_kind: SourceKind::Note,
                        source_url: None,
                        source_label: Some("Kon Copilot".into()),
                        tags,
                    },
                )
                .await
            {
                let _ = state.graph.sync_item_links(&item).await;
                records.push(AssistantActionRecord {
                    action: "create_note".into(),
                    summary: format!("Created note \"{}\"", item.title),
                    target_id: Some(item.id),
                    navigate_to: None,
                    switch_theme: None,
                });
            }
        }
        CopilotActionSpec::CreateNode {
            label,
            kind,
            summary,
            tags,
        } => {
            let nk = kind
                .as_deref()
                .map(NodeKind::from_str_lossy)
                .unwrap_or(NodeKind::Concept);
            if let Ok(node) = state
                .graph
                .create_standalone_node(user_id, &label, nk, &tags, summary.as_deref())
                .await
            {
                records.push(AssistantActionRecord {
                    action: "create_node".into(),
                    summary: format!("Created {} node \"{}\"", node.kind.as_str(), node.label),
                    target_id: Some(node.id),
                    navigate_to: None,
                    switch_theme: None,
                });
            }
        }
        CopilotActionSpec::ConnectNodes {
            source,
            target,
            relation,
        } => {
            let src_node = match state.graph.find_node_by_label(user_id, &source).await {
                Ok(Some(n)) => Ok(n),
                _ => {
                    state
                        .graph
                        .create_standalone_node(user_id, &source, NodeKind::Concept, &[], None)
                        .await
                }
            };
            let tgt_node = match state.graph.find_node_by_label(user_id, &target).await {
                Ok(Some(n)) => Ok(n),
                _ => {
                    state
                        .graph
                        .create_standalone_node(user_id, &target, NodeKind::Concept, &[], None)
                        .await
                }
            };
            if let (Ok(s), Ok(t)) = (src_node, tgt_node) {
                let rel = relation.as_deref().unwrap_or("relates to");
                if state
                    .graph
                    .create_manual_edge(user_id, s.id, t.id, rel)
                    .await
                    .is_ok()
                {
                    records.push(AssistantActionRecord {
                        action: "connect_nodes".into(),
                        summary: format!("Connected \"{}\" → \"{}\" ({rel})", s.label, t.label),
                        target_id: Some(s.id),
                        navigate_to: None,
                        switch_theme: None,
                    });
                }
            }
        }
        CopilotActionSpec::DeleteNode { label } => {
            if let Ok(Some(found)) = state.graph.find_node_by_label(user_id, &label).await {
                if state.graph.delete_node(user_id, found.id).await.is_ok() {
                    records.push(AssistantActionRecord {
                        action: "delete_node".into(),
                        summary: format!("Deleted graph node \"{}\"", found.label),
                        target_id: None,
                        navigate_to: None,
                        switch_theme: None,
                    });
                }
            }
        }
        CopilotActionSpec::VerifyClaim { claim } => {
            let mode = if llm.is_some() {
                SmartSearchMode::AiSynthesized
            } else {
                SmartSearchMode::DirectWeb
            };
            if let Ok(res) = state
                .verification
                .smart_web_check(&claim, mode, llm, web_client)
                .await
            {
                claims_out.push(VerificationClaim {
                    id: Uuid::new_v4(),
                    run_id: Uuid::new_v4(),
                    knowledge_item_id: Uuid::nil(),
                    claim_text: res.query.clone(),
                    search_queries: vec![res.query],
                    verdict: res.verdict,
                    confidence: res.confidence,
                    rationale: res.rationale,
                    citations: res.citations,
                    user_decision: ReviewDecision::Pending,
                    user_note: None,
                    checked_at: res.checked_at,
                });
                records.push(AssistantActionRecord {
                    action: "verify_claim".into(),
                    summary: format!("Checked claim ({})", res.verdict.as_str()),
                    target_id: None,
                    navigate_to: None,
                    switch_theme: None,
                });
            }
        }
        CopilotActionSpec::SwitchTheme { theme } => {
            let pref = ThemePreference::from_str_lossy(&theme);
            records.push(AssistantActionRecord {
                action: "switch_theme".into(),
                summary: format!("Switched interface theme to {}", pref.as_str()),
                target_id: None,
                navigate_to: None,
                switch_theme: Some(pref),
            });
        }
        CopilotActionSpec::Navigate { route } => {
            let clean = match route.trim() {
                "/collection" | "/graph" | "/verify" | "/settings" | "/assistant" | "/" => {
                    route.trim().to_string()
                }
                _ => "/collection".to_string(),
            };
            records.push(AssistantActionRecord {
                action: "navigate".into(),
                summary: format!("Opened {clean}"),
                target_id: None,
                navigate_to: Some(clean),
                switch_theme: None,
            });
        }
    }
}

fn parse_heuristic_copilot_actions(prompt: &str) -> Vec<CopilotActionSpec> {
    let trimmed = prompt.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut out = Vec::new();

    if lower.contains("cyberpunk")
        && (lower.contains("theme") || lower.contains("switch") || lower.contains("mode"))
    {
        out.push(CopilotActionSpec::SwitchTheme {
            theme: "cyberpunk".into(),
        });
    } else if lower.contains("light theme") || lower.contains("switch to light") {
        out.push(CopilotActionSpec::SwitchTheme {
            theme: "light".into(),
        });
    } else if lower.contains("midnight theme") || lower.contains("switch to midnight") {
        out.push(CopilotActionSpec::SwitchTheme {
            theme: "midnight".into(),
        });
    }

    if let Some(rest) =
        strip_prefix_ci(trimmed, "create node ").or_else(|| strip_prefix_ci(trimmed, "add node "))
    {
        let label = rest.trim().trim_matches('"').trim_matches('\'').to_string();
        if !label.is_empty() {
            out.push(CopilotActionSpec::CreateNode {
                label,
                kind: Some("concept".into()),
                summary: Some("Created via Kon Copilot".into()),
                tags: vec!["copilot".into()],
            });
        }
    } else if let Some(rest) =
        strip_prefix_ci(trimmed, "create note ").or_else(|| strip_prefix_ci(trimmed, "add note "))
    {
        let (title, body) = rest
            .split_once(':')
            .map(|(t, b)| (t.trim(), b.trim()))
            .unwrap_or((rest.trim(), ""));
        let clean_title = title.trim_matches('"').to_string();
        if !clean_title.is_empty() {
            out.push(CopilotActionSpec::CreateNote {
                title: clean_title,
                content: body.to_string(),
                tags: vec!["copilot".into()],
            });
        }
    } else if let Some(rest) =
        strip_prefix_ci(trimmed, "connect ").or_else(|| strip_prefix_ci(trimmed, "link "))
    {
        let parts: Vec<&str> = if rest.contains(" to ") {
            rest.splitn(2, " to ").collect()
        } else if rest.contains(" with ") {
            rest.splitn(2, " with ").collect()
        } else {
            Vec::new()
        };
        if parts.len() == 2 {
            let src = parts[0].trim().trim_matches('"').trim_matches('\'');
            let dst = parts[1].trim().trim_matches('"').trim_matches('\'');
            if !src.is_empty() && !dst.is_empty() {
                out.push(CopilotActionSpec::ConnectNodes {
                    source: src.to_string(),
                    target: dst.to_string(),
                    relation: Some("relates to".into()),
                });
            }
        }
    } else if let Some(rest) = strip_prefix_ci(trimmed, "delete node ")
        .or_else(|| strip_prefix_ci(trimmed, "remove node "))
    {
        let label = rest.trim().trim_matches('"').trim_matches('\'').to_string();
        if !label.is_empty() {
            out.push(CopilotActionSpec::DeleteNode { label });
        }
    } else if let Some(rest) = strip_prefix_ci(trimmed, "verify ") {
        if rest.trim().len() >= 6 {
            out.push(CopilotActionSpec::VerifyClaim {
                claim: rest.trim().to_string(),
            });
        }
    } else if lower == "open graph" || lower == "go to graph" {
        out.push(CopilotActionSpec::Navigate {
            route: "/graph".into(),
        });
    } else if lower == "open collection" || lower == "go to collection" {
        out.push(CopilotActionSpec::Navigate {
            route: "/collection".into(),
        });
    } else if lower == "open verify" || lower == "go to verify" {
        out.push(CopilotActionSpec::Navigate {
            route: "/verify".into(),
        });
    }

    out
}

fn strip_prefix_ci<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    if input.len() >= prefix.len() && input[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&input[prefix.len()..])
    } else {
        None
    }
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

fn rank_relevant_notes<'a>(
    prompt: &str,
    items: &'a [KnowledgeItem],
    resolved_attachments: &[ResolvedAttachment],
) -> Vec<&'a KnowledgeItem> {
    let attached_ids: HashSet<Uuid> = resolved_attachments
        .iter()
        .filter_map(|a| a.vault_item_id)
        .collect();
    let terms: Vec<String> = prompt
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(ToString::to_string)
        .collect();

    let mut scored: Vec<(usize, &KnowledgeItem)> = items
        .iter()
        .map(|it| {
            let mut score = if attached_ids.contains(&it.id) {
                100
            } else {
                0
            };
            let title_l = it.title.to_ascii_lowercase();
            let body_l = it.content.to_ascii_lowercase();
            for t in &terms {
                if title_l.contains(t) {
                    score += 8;
                }
                if it
                    .tags
                    .iter()
                    .any(|tag| tag.to_ascii_lowercase().contains(t))
                {
                    score += 5;
                }
                if body_l.contains(t) {
                    score += 2;
                }
            }
            (score, it)
        })
        .collect();

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    scored
        .into_iter()
        .take(5)
        .filter(|(s, _)| *s > 0)
        .map(|(_, it)| it)
        .collect()
}

fn build_context_block(
    relevant: &[&KnowledgeItem],
    attachments: &[ResolvedAttachment],
    snapshot: &KnowledgeGraphSnapshot,
    total_notes: usize,
) -> String {
    let mut out = format!(
        "Vault Summary: {total_notes} notes, {} graph nodes, {} edges.\n",
        snapshot.nodes.len(),
        snapshot.edges.len()
    );
    if !relevant.is_empty() {
        out.push_str("\nMatching Vault Notes:\n");
        for note in relevant {
            out.push_str(&format!(
                "- [[{}]] [status: {}, tags: {:?}]\n  {}\n",
                note.title,
                note.verification_status.as_str(),
                note.tags,
                note.content.chars().take(650).collect::<String>()
            ));
        }
    }
    if !attachments.is_empty() {
        out.push_str("\nExplicitly Attached Context:\n");
        for att in attachments {
            out.push_str(&format!("--- {} ---\n{}\n", att.label, att.excerpt));
        }
    }
    if !snapshot.nodes.is_empty() {
        let node_names: Vec<&str> = snapshot
            .nodes
            .iter()
            .take(24)
            .map(|n| n.label.as_str())
            .collect();
        out.push_str(&format!(
            "\nGraph Nodes Sample: {}\n",
            node_names.join(", ")
        ));
    }
    out
}

fn build_local_fallback_answer(
    prompt: &str,
    relevant: &[&KnowledgeItem],
    attachments: &[ResolvedAttachment],
    all_items: &[KnowledgeItem],
    snapshot: &KnowledgeGraphSnapshot,
) -> String {
    let lower = prompt.to_ascii_lowercase();
    if lower.contains("summarize") && lower.contains("vault") {
        let verified = all_items
            .iter()
            .filter(|i| i.verification_status == neurovault_core::VerificationStatus::Verified)
            .count();
        let disputed = all_items
            .iter()
            .filter(|i| i.verification_status == neurovault_core::VerificationStatus::Disputed)
            .count();
        let titles = all_items
            .iter()
            .take(6)
            .map(|i| format!("- [[{}]] ({})", i.title, i.verification_status.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        return format!(
            "Your Kon vault currently holds **{} notes**, **{} graph nodes**, and **{} connections** ({verified} verified, {disputed} disputed).\n\nRecent notes:\n{titles}",
            all_items.len(),
            snapshot.nodes.len(),
            snapshot.edges.len()
        );
    }

    if lower.contains("kon")
        || lower.contains("how to")
        || lower.contains("what can i do")
        || lower.contains("website")
        || lower.contains("help")
    {
        return "Here is what you can do in **Kon v2**:\n\n\
             - **Collection (`/collection`)**: Write Markdown with `[[wikilinks]]`, clip URLs, drop Obsidian vaults/PDFs/DOCX, and archive originals to IDrive e2/S3.\n\
             - **Knowledge Graph (`/graph`)**: Click **Connect Nodes** (or hold **Shift + Drag**) to visually wire any two nodes together, click **+ Node** to add new nodes, or select any node and click **Delete Node** / press **Del**.\n\
             - **Verify (`/verify`)**: Run **Smart Web Search** either **Without AI** (0 tokens, live Wikipedia/Crossref/DuckDuckGo/Firecrawl) or **With AI Synthesis**.\n\
             - **Themes**: Cycle **Midnight**, **Yellow Cyberpunk**, and **Light** from the navbar or Settings — Kon Assistant adapts automatically.\n\
             - **Copilot Auto-Control**: Toggle it on in the top bar above and ask me to `create node ...`, `connect A to B`, `delete node ...`, or `switch theme to cyberpunk`.".to_string();
    }

    if !attachments.is_empty() {
        let names = attachments
            .iter()
            .map(|a| format!("- **{}** ({} chars loaded)", a.label, a.excerpt.len()))
            .collect::<Vec<_>>()
            .join("\n");
        let snippet: String = attachments[0].excerpt.chars().take(420).collect();
        return format!(
            "Loaded your attached context:\n{names}\n\nExcerpt:\n> {snippet}\n\nConfigure **Gemini**, **Ollama**, or an **OpenAI-compatible** model in **Settings** for full conversational synthesis, or click **Verify** to run a zero-token Smart Web Search claim audit."
        );
    }

    if !relevant.is_empty() {
        let matches = relevant
            .iter()
            .take(4)
            .map(|n| {
                let preview: String = n.content.chars().take(150).collect();
                format!(
                    "- [[{}]] (`{}`): {}…",
                    n.title,
                    n.verification_status.as_str(),
                    preview.replace('\n', " ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        return format!(
            "Found **{}** matching note(s) in your vault:\n\n{matches}\n\n*Tip: Configure an AI model in Settings (Gemini or local Ollama) for deeper synthesis, or click **Verify** to check factual claims against live web sources without AI.*",
            relevant.len()
        );
    }

    format!(
        "No local AI model is configured yet, and no vault note directly matched \"{prompt}\".\n\n\
         - Click **Verify** below to run a live **Smart Web Search** (0 tokens, no AI required).\n\
         - Turn on **Copilot Auto-Control** above to run commands like `create node Neural Scaling` or `connect A to B`.\n\
         - Or connect **Gemini / local Ollama** in **Settings** for open-ended Q&A."
    )
}

fn build_local_neighborhood(
    snapshot: &KnowledgeGraphSnapshot,
    focus_label: Option<&str>,
    prompt: &str,
) -> (Vec<AssistantMiniNode>, Vec<AssistantMiniEdge>) {
    if snapshot.nodes.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let prompt_l = prompt.to_ascii_lowercase();
    let center: &GraphNode = focus_label
        .and_then(|lbl| {
            snapshot
                .nodes
                .iter()
                .find(|n| n.label.eq_ignore_ascii_case(lbl))
        })
        .or_else(|| {
            snapshot
                .nodes
                .iter()
                .find(|n| prompt_l.contains(&n.label.to_ascii_lowercase()))
        })
        .or_else(|| snapshot.nodes.iter().max_by_key(|n| n.degree))
        .unwrap_or(&snapshot.nodes[0]);

    let mut chosen_ids = HashSet::new();
    chosen_ids.insert(center.id);

    let mut mini_edges = Vec::new();
    for e in &snapshot.edges {
        if e.source_id == center.id && chosen_ids.len() < 6 {
            chosen_ids.insert(e.target_id);
            mini_edges.push(AssistantMiniEdge {
                source_id: e.source_id,
                target_id: e.target_id,
                relation: e.relation.clone(),
            });
        } else if e.target_id == center.id && chosen_ids.len() < 6 {
            chosen_ids.insert(e.source_id);
            mini_edges.push(AssistantMiniEdge {
                source_id: e.source_id,
                target_id: e.target_id,
                relation: e.relation.clone(),
            });
        }
    }

    let mini_nodes = snapshot
        .nodes
        .iter()
        .filter(|n| chosen_ids.contains(&n.id))
        .map(|n| AssistantMiniNode {
            id: n.id,
            label: n.label.clone(),
            kind: n.kind,
            verification_status: n.verification_status,
            is_center: n.id == center.id,
        })
        .collect();

    (mini_nodes, mini_edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heuristic_copilot_parses_node_connect_delete_and_theme_commands() {
        let a = parse_heuristic_copilot_actions("create node Quantum Memory");
        assert_eq!(a.len(), 1);
        assert!(
            matches!(a[0], CopilotActionSpec::CreateNode { ref label, .. } if label == "Quantum Memory")
        );

        let b = parse_heuristic_copilot_actions("connect Kaplan to Scaling Laws");
        assert_eq!(b.len(), 1);
        assert!(matches!(
            b[0],
            CopilotActionSpec::ConnectNodes { ref source, ref target, .. }
            if source == "Kaplan" && target == "Scaling Laws"
        ));

        let c = parse_heuristic_copilot_actions("delete node Old Concept");
        assert_eq!(c.len(), 1);
        assert!(
            matches!(c[0], CopilotActionSpec::DeleteNode { ref label } if label == "Old Concept")
        );

        let d = parse_heuristic_copilot_actions("switch to cyberpunk theme");
        assert_eq!(d.len(), 1);
        assert!(
            matches!(d[0], CopilotActionSpec::SwitchTheme { ref theme } if theme == "cyberpunk")
        );
    }
}
