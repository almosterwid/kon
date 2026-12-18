use dioxus::prelude::*;
use neurovault_core::{
    AssistantAttachmentInput, AssistantReply, AssistantTurnInput, BackgroundJobStatus,
    BacklinkInfo, ClaimVerdict, CreateKnowledgeInput, EngineStatus, FileAttachmentInfo,
    GraphConversionResult, GraphNode, KnowledgeGraphSnapshot, KnowledgeItem, NodeKind,
    ProviderConfigPublic, ProviderKind, ProviderTestResult, ReviewDecision,
    SaveProviderConfigInput, SmartSearchMode, SmartWebCheckResult, ThemePreference,
    UpdateKnowledgeInput, UserProfile, UserStorageQuota, VaultStats, VerificationClaim,
    VerificationRun,
};
use uuid::Uuid;

#[cfg(feature = "server")]
mod helpers {
    use std::sync::Arc;

    use dioxus::fullstack::FullstackContext;
    use dioxus::prelude::ServerFnError;
    use http::{header, HeaderMap, HeaderValue};
    use neurovault_core::UserProfile;
    use neurovault_storage::DEMO_USER_ID;
    use uuid::Uuid;

    use crate::server::{routes::extract_cookie_value, state::AppState};

    pub fn app_state() -> Result<Arc<AppState>, ServerFnError> {
        AppState::global().map_err(|e| ServerFnError::new(e.to_string()))
    }

    pub async fn current_user_opt() -> Result<Option<UserProfile>, ServerFnError> {
        let state = app_state()?;
        let headers: HeaderMap = FullstackContext::extract().await.unwrap_or_default();
        if let Some(token) = extract_cookie_value(&headers, state.auth.cookie_name()) {
            return state
                .auth
                .verify_session_token(&token)
                .await
                .map_err(|e| ServerFnError::new(e.to_string()));
        }
        Ok(None)
    }

    /// Returns signed-in user ID, or falls back to the seeded demo research vault
    /// so visitors can explore NeuroVault smoothly before creating an account.
    pub async fn active_vault_user_id() -> Result<Uuid, ServerFnError> {
        Ok(current_user_opt()
            .await?
            .map(|u| u.id)
            .unwrap_or(DEMO_USER_ID))
    }

    pub fn attach_set_cookie(cookie_header: &str) {
        if let Some(ctx) = FullstackContext::current() {
            if let Ok(val) = HeaderValue::from_str(cookie_header) {
                ctx.add_response_header(header::SET_COOKIE, val);
            }
        }
    }

    pub async fn raw_session_token() -> Option<String> {
        let state = app_state().ok()?;
        let headers: HeaderMap = FullstackContext::extract().await.ok()?;
        extract_cookie_value(&headers, state.auth.cookie_name())
    }
}

// ---------------------------------------------------------------------------
// Auth & User Preferences
// ---------------------------------------------------------------------------

#[server]
pub async fn get_current_user() -> Result<Option<UserProfile>, ServerFnError> {
    helpers::current_user_opt().await
}

#[server]
pub async fn is_google_oauth_enabled() -> Result<bool, ServerFnError> {
    let state = helpers::app_state()?;
    Ok(state.config.google_oauth_configured())
}

#[server]
pub async fn is_password_reset_enabled() -> Result<bool, ServerFnError> {
    let state = helpers::app_state()?;
    Ok(state.auth.email_reset_configured())
}

#[server]
pub async fn request_password_reset_code(email: String) -> Result<String, ServerFnError> {
    let state = helpers::app_state()?;
    state
        .auth
        .request_password_reset(&email)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn confirm_password_reset_code(
    email: String,
    code: String,
    new_password: String,
) -> Result<UserProfile, ServerFnError> {
    let state = helpers::app_state()?;
    let res = state
        .auth
        .confirm_password_reset(&email, &code, &new_password)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    helpers::attach_set_cookie(&res.cookie_header);
    Ok(res.user)
}

#[server]
pub async fn register_user(
    email: String,
    password: String,
    display_name: String,
) -> Result<UserProfile, ServerFnError> {
    let state = helpers::app_state()?;
    let res = state
        .auth
        .register(&email, &password, &display_name)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    helpers::attach_set_cookie(&res.cookie_header);
    Ok(res.user)
}

#[server]
pub async fn login_user(email: String, password: String) -> Result<UserProfile, ServerFnError> {
    let state = helpers::app_state()?;
    let res = state
        .auth
        .login(&email, &password)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    helpers::attach_set_cookie(&res.cookie_header);
    Ok(res.user)
}

#[server]
pub async fn logout_user() -> Result<(), ServerFnError> {
    let state = helpers::app_state()?;
    let token = helpers::raw_session_token().await.unwrap_or_default();
    let clear = state
        .auth
        .logout(&token)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    helpers::attach_set_cookie(&clear);
    Ok(())
}

#[server]
pub async fn update_user_preferences(
    theme: ThemePreference,
    reduced_motion: bool,
) -> Result<Option<UserProfile>, ServerFnError> {
    let state = helpers::app_state()?;
    let Some(user) = helpers::current_user_opt().await? else {
        return Ok(None);
    };
    let updated = state
        .users
        .update_preferences(user.id, theme, reduced_motion)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    Ok(Some(updated))
}

// ---------------------------------------------------------------------------
// Knowledge Collection & Import
// ---------------------------------------------------------------------------

#[server]
pub async fn get_vault_stats() -> Result<VaultStats, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .knowledge
        .stats(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn list_knowledge_items() -> Result<Vec<KnowledgeItem>, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .knowledge
        .list(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn get_knowledge_item(item_id: Uuid) -> Result<KnowledgeItem, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .knowledge
        .get(uid, item_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn create_knowledge_item(
    input: CreateKnowledgeInput,
) -> Result<KnowledgeItem, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    let item = state
        .knowledge
        .create(uid, input)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let _ = state.graph.sync_item_links(&item).await;
    state
        .knowledge
        .get(uid, item.id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn update_knowledge_item(
    input: UpdateKnowledgeInput,
) -> Result<KnowledgeItem, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    let item = state
        .knowledge
        .update(uid, input)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let _ = state.graph.sync_item_links(&item).await;
    state
        .knowledge
        .get(uid, item.id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn delete_knowledge_item(item_id: Uuid) -> Result<(), ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    // Delete attachment metadata + reference-counted S3 blobs BEFORE deleting the note
    // (otherwise ON DELETE CASCADE removes rows before we can read object keys).
    state
        .attachments
        .delete_for_item(uid, item_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    state
        .knowledge
        .delete(uid, item_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn get_user_storage_quota() -> Result<UserStorageQuota, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .attachments
        .quota_for_user(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn list_user_attachments() -> Result<Vec<FileAttachmentInfo>, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .attachments
        .list_for_user(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn capture_url_item(
    url: String,
    tags: Vec<String>,
) -> Result<KnowledgeItem, ServerFnError> {
    use neurovault_firecrawl::FirecrawlClient;
    use neurovault_import_export::import_url;

    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    let (base_url, api_key) = state
        .providers
        .resolve_firecrawl_credentials(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let client = FirecrawlClient::with_client(base_url, api_key, state.http.clone());
    let imported = import_url(&url, &client)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let mut merged_tags = imported.tags;
    merged_tags.extend(tags);

    let item = state
        .knowledge
        .create(
            uid,
            CreateKnowledgeInput {
                title: imported.title,
                content: imported.content,
                source_kind: imported.source_kind,
                source_url: imported.source_url,
                source_label: imported.source_label,
                tags: merged_tags,
            },
        )
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let _ = state.graph.sync_item_links(&item).await;
    state
        .knowledge
        .get(uid, item.id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn import_file_payload(
    filename: String,
    base64_data: String,
) -> Result<usize, ServerFnError> {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
    use neurovault_import_export::import_bytes;

    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;

    // Limit concurrent in-memory base64 decodes & PDF/DOCX parses to protect 512 MB RAM
    let _upload_permit = state
        .upload_semaphore
        .acquire()
        .await
        .map_err(|_| ServerFnError::new("Upload processor temporarily unavailable"))?;

    let bytes = BASE64
        .decode(base64_data.trim())
        .map_err(|e| ServerFnError::new(format!("Invalid file encoding: {e}")))?;

    state
        .attachments
        .check_upload_quota(uid, &filename, bytes.len() as i64)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let mut job = state
        .jobs
        .create(
            uid,
            "import",
            &format!("Import: {filename}"),
            "Parsing uploaded document",
        )
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let payload = match import_bytes(&filename, &bytes) {
        Ok(p) => p,
        Err(e) => {
            let _ = state
                .jobs
                .update(&mut job, "failed", 100, e.to_string())
                .await;
            return Err(ServerFnError::new(e.to_string()));
        }
    };

    let total = payload.notes.len().max(1);
    let mut created_count = 0usize;
    let mut first_item_id: Option<Uuid> = None;
    for (idx, note) in payload.notes.into_iter().enumerate() {
        let pct = (20 + ((idx * 70) / total)).min(90) as u8;
        let _ = state
            .jobs
            .update(
                &mut job,
                "running",
                pct,
                format!("Importing note {}/{}", idx + 1, total),
            )
            .await;

        let item = state
            .knowledge
            .create(
                uid,
                CreateKnowledgeInput {
                    title: note.title,
                    content: note.content,
                    source_kind: note.source_kind,
                    source_url: note.source_url,
                    source_label: note.source_label,
                    tags: note.tags,
                },
            )
            .await
            .map_err(|e| ServerFnError::new(e.to_string()))?;
        if first_item_id.is_none() {
            first_item_id = Some(item.id);
        }
        let _ = state.graph.sync_item_links(&item).await;
        created_count += 1;
    }

    let mut archived_original = false;
    if let Some(item_id) = first_item_id {
        if state.attachments.is_object_storage_enabled()
            && neurovault_storage::AttachmentService::is_binary_archive_candidate(&filename)
        {
            let _ = state
                .jobs
                .update(
                    &mut job,
                    "running",
                    94,
                    format!(
                        "Archiving original file to {}",
                        state.attachments.provider_label()
                    ),
                )
                .await;
            match state
                .attachments
                .store_attachment(uid, item_id, &filename, &bytes)
                .await
            {
                Ok(Some(_)) => archived_original = true,
                Ok(None) => {}
                Err(e) => {
                    let _ = state
                        .jobs
                        .update(&mut job, "failed", 100, e.to_string())
                        .await;
                    return Err(ServerFnError::new(e.to_string()));
                }
            }
        }
    }

    let finish_msg = if archived_original {
        format!(
            "Imported {created_count} item(s) from {filename} (original archived in {})",
            state.attachments.provider_label()
        )
    } else {
        format!("Imported {created_count} item(s) from {filename}")
    };

    let _ = state
        .jobs
        .update(&mut job, "completed", 100, finish_msg)
        .await;

    Ok(created_count)
}

#[server]
pub async fn convert_item_to_graph(item_id: Uuid) -> Result<GraphConversionResult, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .providers
        .check_rate_limit(uid)
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let item = state
        .knowledge
        .get(uid, item_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let llm = state
        .providers
        .resolve_default_llm(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    state
        .graph
        .convert_item_to_graph(&item, llm)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

// ---------------------------------------------------------------------------
// Knowledge Graph
// ---------------------------------------------------------------------------

#[server]
pub async fn get_graph_snapshot() -> Result<KnowledgeGraphSnapshot, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .graph
        .get_snapshot(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn get_node_backlinks(node_id: Uuid) -> Result<Vec<BacklinkInfo>, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .graph
        .get_backlinks(uid, node_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn create_graph_edge(
    source_id: Uuid,
    target_id: Uuid,
    relation: String,
) -> Result<bool, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .graph
        .create_manual_edge(uid, source_id, target_id, &relation)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn delete_graph_edge(edge_id: Uuid) -> Result<(), ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .graph
        .delete_edge(uid, edge_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn create_graph_node(
    label: String,
    kind: NodeKind,
    tags: Vec<String>,
    summary: Option<String>,
) -> Result<GraphNode, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .graph
        .create_standalone_node(uid, &label, kind, &tags, summary.as_deref())
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn delete_graph_node(
    node_id: Uuid,
    delete_backing_note: bool,
) -> Result<bool, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    let deleted = state
        .graph
        .delete_node(uid, node_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    if let Some(node) = deleted {
        if delete_backing_note {
            if let Some(item_id) = node.knowledge_item_id {
                let _ = state.attachments.delete_for_item(uid, item_id).await;
                let _ = state.knowledge.delete(uid, item_id).await;
            }
        }
        return Ok(true);
    }
    Ok(false)
}

#[server]
pub async fn get_engine_status() -> Result<EngineStatus, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    let llm = state
        .providers
        .resolve_default_llm(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let saved_configs = state
        .providers
        .list_public_configs(uid)
        .await
        .unwrap_or_default();
    let (fc_url, fc_key) = state
        .providers
        .resolve_firecrawl_credentials(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let is_hosted = fc_url.contains("api.firecrawl.dev");
    let firecrawl_configured = !is_hosted || fc_key.is_some();

    Ok(match llm {
        Some(provider) => {
            let pname = provider.provider_name().to_string();
            let is_local = pname.eq_ignore_ascii_case("ollama")
                || saved_configs.iter().any(|c| {
                    c.is_default
                        && (c.kind == ProviderKind::Ollama
                            || c.base_url.contains("localhost")
                            || c.base_url.contains("127.0.0.1")
                            || c.base_url.contains("host.docker.internal"))
                });
            EngineStatus {
                llm_configured: true,
                llm_provider: pname,
                llm_model: provider.model_name().to_string(),
                llm_is_local: is_local,
                firecrawl_configured,
                firecrawl_base_url: fc_url,
            }
        }
        None => EngineStatus {
            llm_configured: false,
            llm_provider: "direct-web".to_string(),
            llm_model: "no-ai-smart-search".to_string(),
            llm_is_local: true,
            firecrawl_configured,
            firecrawl_base_url: fc_url,
        },
    })
}

// ---------------------------------------------------------------------------
// Knowledge Verification
// ---------------------------------------------------------------------------

#[server]
pub async fn list_verification_runs() -> Result<Vec<VerificationRun>, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .verification
        .list_runs(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn run_item_verification(item_id: Uuid) -> Result<VerificationRun, ServerFnError> {
    run_item_verification_with_mode(item_id, true).await
}

#[server]
pub async fn run_item_verification_with_mode(
    item_id: Uuid,
    use_ai: bool,
) -> Result<VerificationRun, ServerFnError> {
    use neurovault_firecrawl::{FirecrawlClient, SmartWebSearchClient};
    use std::sync::Arc;

    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    if use_ai {
        state
            .providers
            .check_rate_limit(uid)
            .map_err(|e| ServerFnError::new(e.to_string()))?;
    }

    let item = state
        .knowledge
        .get(uid, item_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let llm = if use_ai {
        state
            .providers
            .resolve_default_llm(uid)
            .await
            .map_err(|e| ServerFnError::new(e.to_string()))?
    } else {
        None
    };
    let (fc_url, fc_key) = state
        .providers
        .resolve_firecrawl_credentials(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let web = Arc::new(SmartWebSearchClient::with_client(
        FirecrawlClient::with_client(fc_url, fc_key, state.http.clone()),
        state.http.clone(),
    ));

    state
        .verification
        .verify_item(&item, llm, web)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn smart_web_check(
    query: String,
    mode: SmartSearchMode,
) -> Result<SmartWebCheckResult, ServerFnError> {
    use neurovault_firecrawl::{FirecrawlClient, SmartWebSearchClient};
    use std::sync::Arc;

    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    if mode == SmartSearchMode::AiSynthesized {
        state
            .providers
            .check_rate_limit(uid)
            .map_err(|e| ServerFnError::new(e.to_string()))?;
    }

    let llm = if mode == SmartSearchMode::AiSynthesized {
        state
            .providers
            .resolve_default_llm(uid)
            .await
            .map_err(|e| ServerFnError::new(e.to_string()))?
    } else {
        None
    };
    let (fc_url, fc_key) = state
        .providers
        .resolve_firecrawl_credentials(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let web = Arc::new(SmartWebSearchClient::with_client(
        FirecrawlClient::with_client(fc_url, fc_key, state.http.clone()),
        state.http.clone(),
    ));

    state
        .verification
        .smart_web_check(&query, mode, llm, web)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn run_topic_verification(topic: String) -> Result<BackgroundJobStatus, ServerFnError> {
    use neurovault_firecrawl::{FirecrawlClient, SmartWebSearchClient};
    use std::sync::Arc;

    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .providers
        .check_rate_limit(uid)
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let items = state
        .knowledge
        .list_by_topic(uid, &topic)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    if items.is_empty() {
        return Err(ServerFnError::new(format!(
            "No knowledge items match topic \"{topic}\""
        )));
    }

    let mut job = state
        .jobs
        .create(
            uid,
            "bulk_verification",
            &format!("Topic check: #{topic}"),
            &format!("Queued {} item(s)", items.len()),
        )
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let returned_job = job.clone();
    let state_bg = state.clone();
    tokio::spawn(async move {
        let llm = state_bg
            .providers
            .resolve_default_llm(uid)
            .await
            .ok()
            .flatten();
        let (fc_url, fc_key) = state_bg
            .providers
            .resolve_firecrawl_credentials(uid)
            .await
            .unwrap_or_else(|_| (state_bg.config.firecrawl_base_url.clone(), None));
        let web = Arc::new(SmartWebSearchClient::with_client(
            FirecrawlClient::with_client(fc_url, fc_key, state_bg.http.clone()),
            state_bg.http.clone(),
        ));

        let total = items.len();
        for (i, item) in items.into_iter().enumerate() {
            let pct = (((i + 1) * 95) / total.max(1)).min(95) as u8;
            let _ = state_bg
                .jobs
                .update(
                    &mut job,
                    "running",
                    pct,
                    format!("Verifying {}/{}: {}", i + 1, total, item.title),
                )
                .await;
            let _ = state_bg
                .verification
                .verify_item(&item, llm.clone(), web.clone())
                .await;
        }
        let _ = state_bg
            .jobs
            .update(
                &mut job,
                "completed",
                100,
                format!("Completed bulk verification of {total} item(s)"),
            )
            .await;
    });

    Ok(returned_job)
}

#[server]
pub async fn review_verification_claim(
    claim_id: Uuid,
    decision: ReviewDecision,
    verdict: Option<ClaimVerdict>,
    edited_claim_text: Option<String>,
    user_note: Option<String>,
) -> Result<VerificationClaim, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .verification
        .review_claim(
            uid,
            claim_id,
            decision,
            verdict,
            edited_claim_text.as_deref(),
            user_note.as_deref(),
        )
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

// ---------------------------------------------------------------------------
// AI Providers & Background Jobs
// ---------------------------------------------------------------------------

#[server]
pub async fn list_provider_configs() -> Result<Vec<ProviderConfigPublic>, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .providers
        .list_public_configs(uid)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn save_provider_config(
    input: SaveProviderConfigInput,
) -> Result<ProviderConfigPublic, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .providers
        .save_config(uid, input)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn delete_provider_config(config_id: Uuid) -> Result<(), ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .providers
        .delete_config(uid, config_id)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn test_provider_connection(
    kind: ProviderKind,
) -> Result<ProviderTestResult, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .providers
        .test_provider(uid, kind)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[server]
pub async fn list_background_jobs() -> Result<Vec<BackgroundJobStatus>, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    state
        .jobs
        .list_recent(uid, 10)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

// ---------------------------------------------------------------------------
// Kon Assistant & Copilot Auto-Control
// ---------------------------------------------------------------------------

#[server]
pub async fn assistant_chat(
    prompt: String,
    history: Vec<AssistantTurnInput>,
    attachments: Vec<AssistantAttachmentInput>,
    copilot_mode: bool,
    force_verify: bool,
) -> Result<AssistantReply, ServerFnError> {
    let state = helpers::app_state()?;
    let uid = helpers::active_vault_user_id().await?;
    crate::server::assistant::run_assistant_chat(
        &state,
        uid,
        &prompt,
        history,
        attachments,
        copilot_mode,
        force_verify,
    )
    .await
    .map_err(|e| ServerFnError::new(e.to_string()))
}
