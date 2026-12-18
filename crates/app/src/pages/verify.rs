use chrono::Utc;
use dioxus::prelude::*;
use neurovault_core::{
    ClaimVerdict, CreateKnowledgeInput, EngineStatus, KnowledgeItem, ReviewDecision,
    SmartSearchMode, SmartWebCheckResult, SourceKind, VerificationClaim, VerificationRun,
};
use uuid::Uuid;

use crate::{
    components::VerdictBadge,
    router::Route,
    server::api::{
        create_knowledge_item, get_engine_status, list_background_jobs, list_knowledge_items,
        list_verification_runs, review_verification_claim, run_item_verification_with_mode,
        run_topic_verification, smart_web_check,
    },
    state::{PendingClaimFix, UiState},
};

fn compute_drift_note(
    runs: &[VerificationRun],
    current_run_idx: usize,
    claim: &VerificationClaim,
) -> Option<String> {
    let needle = claim.claim_text.trim().to_ascii_lowercase();
    for older_run in runs.iter().skip(current_run_idx + 1) {
        if older_run.knowledge_item_id != Some(claim.knowledge_item_id) {
            continue;
        }
        for prev in &older_run.claims {
            let prev_txt = prev.claim_text.trim().to_ascii_lowercase();
            if prev_txt == needle {
                if prev.verdict != claim.verdict {
                    return Some(format!(
                        "Drift: {} → {}",
                        prev.verdict.as_str(),
                        claim.verdict.as_str()
                    ));
                }
                let delta = ((claim.confidence - prev.confidence) * 100.0).round() as i32;
                if delta.abs() >= 5 {
                    let sign = if delta > 0 { "+" } else { "" };
                    return Some(format!("Confidence {sign}{delta}% vs prior run"));
                }
                return Some("Unchanged since prior run".to_string());
            }
        }
    }
    None
}

#[component]
pub fn VerifyPage(item: Option<String>) -> Element {
    let mut ui = use_context::<UiState>();
    let nav = use_navigator();

    let mut items_res = use_resource(move || async move { list_knowledge_items().await });
    let mut runs_res = use_resource(move || async move { list_verification_runs().await });
    let mut jobs_res = use_resource(move || async move { list_background_jobs().await });
    let status_res = use_resource(move || async move { get_engine_status().await });

    let items: Vec<KnowledgeItem> = items_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    let runs: Vec<VerificationRun> = runs_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    let jobs = jobs_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    let engine_status = status_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();

    let mut selected_item_id = use_signal(String::new);
    let mut item_use_ai = use_signal(|| true);
    let mut topic_input = use_signal(String::new);
    let mut running_check = use_signal(|| false);
    let mut active_stage = use_signal(|| 0u8);
    let mut running_topic = use_signal(|| false);

    // Smart Web Search state (Without AI vs With AI)
    let mut smart_query = use_signal(String::new);
    let mut smart_mode = use_signal(|| SmartSearchMode::DirectWeb);
    let mut smart_busy = use_signal(|| false);
    let mut smart_result = use_signal(|| Option::<SmartWebCheckResult>::None);

    // Inline claim edit state
    let mut editing_claim_id = use_signal(|| Option::<Uuid>::None);
    let mut edit_claim_text = use_signal(String::new);
    let mut edit_claim_verdict = use_signal(|| ClaimVerdict::Supported);
    let mut edit_claim_note = use_signal(String::new);

    // Sync recent jobs into navbar indicator
    use_effect(move || {
        if let Some(Ok(list)) = jobs_res.read().as_ref() {
            ui.recent_jobs.set(list.clone());
        }
    });

    // Respect ?item=<uuid> deep link or default to first item once items load
    let item_param = item.clone();
    let mut applied_item_param = use_signal(|| Option::<String>::None);
    use_effect(move || {
        if let Some(ref wanted) = item_param {
            if applied_item_param().as_deref() != Some(wanted.as_str()) {
                selected_item_id.set(wanted.clone());
                applied_item_param.set(Some(wanted.clone()));
                return;
            }
        }
        if selected_item_id().is_empty() {
            if let Some(Ok(list)) = items_res.read().as_ref() {
                if let Some(first) = list.first() {
                    selected_item_id.set(first.id.to_string());
                }
            }
        }
    });

    let mut trigger_item_check = move |id_str: String| {
        let Ok(uid) = Uuid::parse_str(&id_str) else {
            ui.notify_error("Please select a knowledge item to verify");
            return;
        };
        running_check.set(true);
        active_stage.set(1);
        spawn(async move {
            // Advance visual pipeline stage while verification executes
            let stage_sig = active_stage;
            let running_sig = running_check;
            #[cfg(target_arch = "wasm32")]
            spawn(async move {
                for step in 2u8..=4 {
                    let promise = js_sys::Promise::new(&mut |resolve, _| {
                        if let Some(win) = web_sys::window() {
                            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                                &resolve, 900,
                            );
                        }
                    });
                    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                    if !*running_sig.peek() {
                        break;
                    }
                    let mut s = stage_sig;
                    s.set(step);
                }
            });
            #[cfg(not(target_arch = "wasm32"))]
            let _ = (stage_sig, running_sig);

            let use_ai_now = item_use_ai();
            match run_item_verification_with_mode(uid, use_ai_now).await {
                Ok(run) => {
                    runs_res.restart();
                    items_res.restart();
                    jobs_res.restart();
                    ui.notify(format!(
                        "Verification finished: {} claim(s) evaluated via {}",
                        run.claims.len(),
                        run.provider_name
                    ));
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
            running_check.set(false);
            active_stage.set(0);
        });
    };

    let trigger_topic_check = move |evt: FormEvent| {
        evt.prevent_default();
        let topic = topic_input().trim().to_string();
        if topic.is_empty() {
            ui.notify_error("Enter a tag or topic keyword (e.g., neuroscience, energy)");
            return;
        }
        running_topic.set(true);
        spawn(async move {
            match run_topic_verification(topic.clone()).await {
                Ok(job) => {
                    jobs_res.restart();
                    ui.notify(format!("Background job started: {}", job.label));
                    runs_res.restart();
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
            running_topic.set(false);
        });
    };

    let apply_review = move |claim_id: Uuid,
                             decision: ReviewDecision,
                             verdict: Option<ClaimVerdict>,
                             edited_text: Option<String>,
                             note: Option<String>| {
        spawn(async move {
            match review_verification_claim(claim_id, decision, verdict, edited_text, note).await {
                Ok(_) => {
                    editing_claim_id.set(None);
                    runs_res.restart();
                    items_res.restart();
                    ui.notify(format!("Claim marked {}", decision.as_str()));
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
        });
    };

    let now = Utc::now();

    rsx! {
        main { class: "nv-page-container flex flex-col gap-6",
            // Header, Quiet Engine Status Strip & Pipeline Stages
            header { class: "nv-glass p-6 sm:p-7 flex flex-col gap-5",
                div { class: "flex flex-col lg:flex-row lg:items-end justify-between gap-4",
                    div {
                        div { class: "nv-mono text-[0.72rem] uppercase tracking-[0.14em]", style: "color: var(--nv-text-muted);",
                            "Firecrawl Evidence + Model Verification"
                        }
                        h1 { class: "nv-serif text-3xl sm:text-4xl m-0 mt-1",
                            "Knowledge Checking Workbench"
                        }
                        p { class: "text-sm mt-2 m-0 max-w-2xl", style: "color: var(--nv-text-secondary);",
                            "Audit any note or an entire topic against live primary web sources. Every run is timestamped to track claim staleness and drift over time."
                        }
                    }

                    EngineStatusBar { status: engine_status }
                }

                // 4-step pipeline strip (highlights active step during live run)
                div { class: "grid grid-cols-2 lg:grid-cols-4 gap-2.5",
                    PipelineStep { step: "01", title: "Extract Claims", detail: "Atomic falsifiable assertions", active: active_stage() == 1 }
                    PipelineStep { step: "02", title: "Generate Queries", detail: "Neutral primary-source search", active: active_stage() == 2 }
                    PipelineStep { step: "03", title: "Firecrawl Gather", detail: "Clean Markdown web evidence", active: active_stage() == 3 }
                    PipelineStep { step: "04", title: "Verdict & Audit", detail: "Confidence, citations & review", active: active_stage() == 4 }
                }
            }

            // Smart Web Search & Instant Fact-Check (Without AI OR With AI)
            section { class: "nv-glass p-5 sm:p-6 flex flex-col gap-4",
                div { class: "flex flex-col sm:flex-row sm:items-center justify-between gap-3",
                    div {
                        span { class: "nv-mono text-[0.7rem] uppercase tracking-[0.14em]", style: "color: var(--nv-text-muted);",
                            "Smart Web Search · Open Primary Sources + Firecrawl"
                        }
                        h2 { class: "text-base font-semibold m-0 mt-0.5",
                            "Instant Claim Check (With or Without AI)"
                        }
                    }
                    div { class: "nv-seg shrink-0",
                        button {
                            r#type: "button",
                            class: if smart_mode() == SmartSearchMode::DirectWeb { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                            onclick: move |_| smart_mode.set(SmartSearchMode::DirectWeb),
                            "Without AI (0 tokens)"
                        }
                        button {
                            r#type: "button",
                            class: if smart_mode() == SmartSearchMode::AiSynthesized { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                            onclick: move |_| smart_mode.set(SmartSearchMode::AiSynthesized),
                            "With AI Synthesis"
                        }
                    }
                }

                form {
                    class: "flex flex-col sm:flex-row gap-2.5",
                    onsubmit: move |evt| {
                        evt.prevent_default();
                        let q = smart_query().trim().to_string();
                        if q.is_empty() || smart_busy() {
                            return;
                        }
                        let mode = smart_mode();
                        smart_busy.set(true);
                        spawn(async move {
                            match smart_web_check(q, mode).await {
                                Ok(res) => {
                                    smart_result.set(Some(res));
                                }
                                Err(e) => ui.notify_error(e.to_string()),
                            }
                            smart_busy.set(false);
                        });
                    },
                    input {
                        class: "nv-input flex-1 text-xs",
                        placeholder: "Enter any factual claim or topic to verify live against Wikipedia, Crossref, DuckDuckGo & Firecrawl…",
                        value: "{smart_query}",
                        oninput: move |e| smart_query.set(e.value()),
                    }
                    button {
                        r#type: "submit",
                        class: "nv-btn nv-btn-primary shrink-0",
                        disabled: smart_busy() || smart_query().trim().is_empty(),
                        if smart_busy() {
                            "Searching Web…"
                        } else if smart_mode() == SmartSearchMode::DirectWeb {
                            "Search Without AI"
                        } else {
                            "Search With AI"
                        }
                    }
                }

                if let Some(res) = smart_result.read().clone() {
                    {
                        let conf_pct = (res.confidence * 100.0).round() as i32;
                        let mode_lbl = if res.mode == SmartSearchMode::DirectWeb {
                            "Direct Web (No AI)"
                        } else {
                            "AI + Web Synthesis"
                        };
                        let res_save = res.clone();
                        rsx! {
                            div { class: "nv-glass-subtle p-4 flex flex-col gap-3",
                                div { class: "flex flex-wrap items-center justify-between gap-2",
                                    div { class: "flex flex-wrap items-center gap-2",
                                        VerdictBadge { verdict: res.verdict }
                                        span { class: "nv-mono text-xs", style: "color: var(--nv-text-muted);",
                                            "{conf_pct}% confidence · {mode_lbl} · {res.provider_name}/{res.model_name}"
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "nv-btn nv-btn-sm",
                                        onclick: move |_| {
                                            let r = res_save.clone();
                                            spawn(async move {
                                                let cites_md = r
                                                    .citations
                                                    .iter()
                                                    .map(|c| format!("- [{}]({}) — {}", c.title, c.url, c.snippet))
                                                    .collect::<Vec<_>>()
                                                    .join("\n");
                                                let content = format!(
                                                    "# {}\n\n**Verdict:** {} ({:.0}% confidence via {})\n\n{}\n\n## Sources\n{}",
                                                    r.query,
                                                    r.verdict.as_str(),
                                                    r.confidence * 100.0,
                                                    r.provider_name,
                                                    r.rationale,
                                                    cites_md
                                                );
                                                match create_knowledge_item(CreateKnowledgeInput {
                                                    title: r.query.chars().take(90).collect(),
                                                    content,
                                                    source_kind: SourceKind::Note,
                                                    source_url: r.citations.first().map(|c| c.url.clone()),
                                                    source_label: Some("Smart Web Check".into()),
                                                    tags: vec!["web-check".into()],
                                                }).await {
                                                    Ok(_) => {
                                                        items_res.restart();
                                                        ui.bump_vault();
                                                        ui.notify("Saved Smart Web Check as a note in your vault");
                                                    }
                                                    Err(e) => ui.notify_error(e.to_string()),
                                                }
                                            });
                                        },
                                        "+ Save as Note"
                                    }
                                }
                                p { class: "text-sm m-0 leading-relaxed", "{res.rationale}" }
                                if !res.citations.is_empty() {
                                    div { class: "grid grid-cols-1 md:grid-cols-2 gap-2",
                                        for c in &res.citations {
                                            a {
                                                key: "{c.url}",
                                                href: "{c.url}",
                                                target: "_blank",
                                                rel: "noopener noreferrer",
                                                class: "rounded-xl border px-3 py-2.5 flex flex-col gap-1 no-underline text-inherit",
                                                style: "border-color: var(--nv-border); background: var(--nv-glass);",
                                                span { class: "text-xs font-semibold truncate", style: "color: var(--nv-accent);",
                                                    "{c.title} ↗"
                                                }
                                                span { class: "text-[0.72rem] line-clamp-2", style: "color: var(--nv-text-secondary);",
                                                    "{c.snippet}"
                                                }
                                                span { class: "text-[0.68rem] nv-mono truncate opacity-60", "{c.url}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Launch Controls: Single Item OR Whole Topic
            section { class: "grid grid-cols-1 lg:grid-cols-2 gap-4",
                div { class: "nv-glass p-5 flex flex-col gap-3",
                    div { class: "flex flex-wrap items-center justify-between gap-2",
                        h2 { class: "text-sm font-semibold m-0", "Verify a Knowledge Item" }
                        div { class: "nv-seg",
                            button {
                                r#type: "button",
                                class: if !item_use_ai() { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                onclick: move |_| item_use_ai.set(false),
                                "Without AI"
                            }
                            button {
                                r#type: "button",
                                class: if item_use_ai() { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                onclick: move |_| item_use_ai.set(true),
                                "With AI"
                            }
                        }
                    }
                    div { class: "flex flex-col sm:flex-row gap-2.5",
                        select {
                            class: "nv-select flex-1 text-xs",
                            value: "{selected_item_id}",
                            onchange: move |e| selected_item_id.set(e.value()),
                            for it in &items {
                                option { value: "{it.id}", "{it.title} ({it.verification_status.as_str()})" }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-primary shrink-0",
                            disabled: running_check() || items.is_empty(),
                            onclick: move |_| trigger_item_check(selected_item_id()),
                            if running_check() { "Verifying…" } else { "Run Check" }
                        }
                    }
                }

                form { class: "nv-glass p-5 flex flex-col gap-3", onsubmit: trigger_topic_check,
                    h2 { class: "text-sm font-semibold m-0", "Bulk-Check a Whole Topic (Background Job)" }
                    div { class: "flex flex-col sm:flex-row gap-2.5",
                        input {
                            class: "nv-input flex-1 text-xs",
                            placeholder: "Topic or tag (e.g., neuroscience, distributed-systems, energy)…",
                            value: "{topic_input}",
                            oninput: move |e| topic_input.set(e.value()),
                        }
                        button {
                            r#type: "submit",
                            class: "nv-btn nv-btn-ember shrink-0",
                            disabled: running_topic(),
                            if running_topic() { "Queueing…" } else { "Check Topic" }
                        }
                    }
                }
            }

            // Active / Recent Background Jobs Strip
            if !jobs.is_empty() {
                section { class: "nv-glass p-4 flex flex-col gap-2.5",
                    div { class: "flex items-center justify-between",
                        span { class: "nv-mono text-xs uppercase tracking-[0.12em]", style: "color: var(--nv-text-muted);",
                            "Background Task Queue"
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm nv-btn-ghost",
                            onclick: move |_| { jobs_res.restart(); runs_res.restart(); },
                            "Refresh"
                        }
                    }
                    div { class: "grid grid-cols-1 md:grid-cols-3 gap-2.5",
                        for job in jobs.iter().take(3) {
                            div { key: "{job.id}", class: "nv-glass-subtle p-3 flex flex-col gap-1.5",
                                div { class: "flex items-center justify-between text-xs gap-2",
                                    span { class: "font-medium truncate", "{job.label}" }
                                    span { class: "nv-mono opacity-75 shrink-0", "{job.progress}%" }
                                }
                                div { class: "h-1.5 rounded-full overflow-hidden", style: "background: var(--nv-border);",
                                    div {
                                        class: "h-full rounded-full transition-all",
                                        style: "width: {job.progress}%; background: var(--nv-accent);",
                                    }
                                }
                                span { class: "text-[0.72rem] truncate", style: "color: var(--nv-text-muted);", "{job.detail}" }
                            }
                        }
                    }
                }
            }

            // Verification Runs & Claim Cards
            if runs_res.read().is_none() {
                div { class: "nv-glass p-12 text-center text-sm opacity-70",
                    "Loading verification history…"
                }
            } else if runs.is_empty() {
                div { class: "nv-glass p-12 text-center flex flex-col items-center gap-3",
                    h2 { class: "text-lg font-semibold m-0", "No verification runs yet" }
                    p { class: "text-sm m-0 max-w-md", style: "color: var(--nv-text-secondary);",
                        "Select a note above to extract atomic claims and check them against web evidence."
                    }
                }
            } else {
                div { class: "flex flex-col gap-5",
                    for (run_idx, run) in runs.iter().enumerate() {
                        {
                            let run_item_id = run.knowledge_item_id;
                            let ts = run.created_at.format("%b %d, %Y · %H:%M UTC").to_string();
                            let age_days = (now - run.created_at).num_days().max(0);
                            rsx! {
                                section { key: "{run.id}", class: "nv-glass p-5 sm:p-6 flex flex-col gap-4",
                                    div { class: "flex flex-wrap items-start justify-between gap-3 pb-3 border-b", style: "border-color: var(--nv-border);",
                                        div {
                                            div { class: "flex flex-wrap items-center gap-2",
                                                h2 { class: "text-lg font-semibold m-0", "{run.knowledge_title}" }
                                                if age_days >= 30 {
                                                    span { class: "nv-badge nv-badge-disputed",
                                                        "Aging · {age_days}d old"
                                                    }
                                                }
                                            }
                                            div { class: "flex flex-wrap items-center gap-3 mt-1 text-xs nv-mono", style: "color: var(--nv-text-muted);",
                                                span { "Checked {ts}" }
                                                span { "Engine: {run.provider_name} / {run.model_name}" }
                                                span { "{run.claims.len()} claim(s)" }
                                            }
                                        }
                                        if let Some(item_id) = run_item_id {
                                            div { class: "flex items-center gap-2",
                                                Link {
                                                    to: Route::Collection {
                                                        edit: Some(item_id.to_string()),
                                                    },
                                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                    "Open Note"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "nv-btn nv-btn-sm",
                                                    disabled: running_check(),
                                                    onclick: move |_| trigger_item_check(item_id.to_string()),
                                                    "Re-check Now"
                                                }
                                            }
                                        }
                                    }

                                    div { class: "flex flex-col gap-3.5",
                                        for claim in &run.claims {
                                            {
                                                let c_id = claim.id;
                                                let c_item_id = claim.knowledge_item_id;
                                                let pct = (claim.confidence * 100.0).round() as u32;
                                                let checked_str = claim.checked_at.format("%Y-%m-%d %H:%M UTC").to_string();
                                                let drift_note = compute_drift_note(&runs, run_idx, claim);
                                                let is_editing = editing_claim_id() == Some(c_id);
                                                let claim_for_edit = claim.clone();
                                                let claim_text_fix = claim.claim_text.clone();
                                                let claim_rationale_fix = claim.rationale.clone();
                                                let bar_color = match claim.verdict {
                                                    ClaimVerdict::Supported => "#10B981",
                                                    ClaimVerdict::Disputed => "#F59E0B",
                                                    ClaimVerdict::Unverified => "#94A3B8",
                                                };
                                                rsx! {
                                                    article { key: "{c_id}", class: "nv-glass-subtle p-4 sm:p-5 flex flex-col gap-3",
                                                        div { class: "flex flex-wrap items-center justify-between gap-2",
                                                            div { class: "flex flex-wrap items-center gap-2",
                                                                VerdictBadge { verdict: claim.verdict }
                                                                span { class: "nv-mono text-xs font-semibold nv-tabular",
                                                                    "{pct}% confidence"
                                                                }
                                                                span { class: "nv-tag nv-mono text-[0.7rem]",
                                                                    "Review: {claim.user_decision.as_str()}"
                                                                }
                                                                if let Some(drift) = drift_note {
                                                                    span { class: "nv-tag nv-mono text-[0.7rem]",
                                                                        style: "border-color: rgba(91, 147, 255, 0.35); color: var(--nv-accent);",
                                                                        "{drift}"
                                                                    }
                                                                }
                                                            }
                                                            span { class: "nv-mono text-[0.72rem]", style: "color: var(--nv-text-muted);",
                                                                "{checked_str}"
                                                            }
                                                        }

                                                        div { class: "h-1 rounded-full overflow-hidden", style: "background: var(--nv-border);",
                                                            div {
                                                                class: "h-full rounded-full",
                                                                style: "width: {pct}%; background: {bar_color};",
                                                            }
                                                        }

                                                        p { class: "text-[0.95rem] font-medium leading-snug m-0",
                                                            "“{claim.claim_text}”"
                                                        }

                                                        p { class: "text-xs leading-relaxed m-0", style: "color: var(--nv-text-secondary);",
                                                            "{claim.rationale}"
                                                        }

                                                        if let Some(ref unote) = claim.user_note {
                                                            div { class: "text-xs nv-mono px-3 py-1.5 rounded-lg", style: "background: var(--nv-accent-soft); color: var(--nv-text);",
                                                                "Reviewer note: {unote}"
                                                            }
                                                        }

                                                        if !claim.citations.is_empty() {
                                                            div { class: "flex flex-col gap-1.5 pt-1",
                                                                span { class: "nv-mono text-[0.68rem] uppercase tracking-[0.12em]", style: "color: var(--nv-text-muted);",
                                                                    "Cited Sources"
                                                                }
                                                                for cite in &claim.citations {
                                                                    a {
                                                                        href: "{cite.url}",
                                                                        target: "_blank",
                                                                        rel: "noopener noreferrer",
                                                                        class: "rounded-xl border px-3 py-2 no-underline text-inherit flex flex-col gap-0.5 hover:opacity-100",
                                                                        style: "border-color: var(--nv-border); background: var(--nv-input-bg);",
                                                                        span { class: "text-xs font-medium", style: "color: var(--nv-accent);", "{cite.title} ↗" }
                                                                        span { class: "text-[0.74rem] line-clamp-2", style: "color: var(--nv-text-secondary);", "{cite.snippet}" }
                                                                    }
                                                                }
                                                            }
                                                        }

                                                        if is_editing {
                                                            div { class: "rounded-xl border p-3.5 flex flex-col gap-3 mt-1", style: "border-color: var(--nv-border-strong); background: var(--nv-input-bg);",
                                                                label { class: "flex flex-col gap-1 text-xs",
                                                                    span { style: "color: var(--nv-text-secondary);", "Edit Claim Statement" }
                                                                    input {
                                                                        class: "nv-input text-xs",
                                                                        value: "{edit_claim_text}",
                                                                        oninput: move |e| edit_claim_text.set(e.value()),
                                                                    }
                                                                }
                                                                div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                                                                    label { class: "flex flex-col gap-1 text-xs",
                                                                        span { style: "color: var(--nv-text-secondary);", "Override Verdict" }
                                                                        select {
                                                                            class: "nv-select text-xs",
                                                                            value: "{edit_claim_verdict().as_str()}",
                                                                            onchange: move |e| edit_claim_verdict.set(ClaimVerdict::from_str_lossy(&e.value())),
                                                                            option { value: "supported", "Supported" }
                                                                            option { value: "disputed", "Disputed" }
                                                                            option { value: "unverified", "Unverified" }
                                                                        }
                                                                    }
                                                                    label { class: "flex flex-col gap-1 text-xs",
                                                                        span { style: "color: var(--nv-text-secondary);", "Reviewer Note" }
                                                                        input {
                                                                            class: "nv-input text-xs",
                                                                            placeholder: "Why was this adjusted?",
                                                                            value: "{edit_claim_note}",
                                                                            oninput: move |e| edit_claim_note.set(e.value()),
                                                                        }
                                                                    }
                                                                }
                                                                div { class: "flex items-center gap-2",
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "nv-btn nv-btn-sm nv-btn-primary",
                                                                        onclick: move |_| apply_review(
                                                                            c_id,
                                                                            ReviewDecision::Edited,
                                                                            Some(edit_claim_verdict()),
                                                                            Some(edit_claim_text()),
                                                                            Some(edit_claim_note()),
                                                                        ),
                                                                        "Save Edit"
                                                                    }
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                                        onclick: move |_| editing_claim_id.set(None),
                                                                        "Cancel"
                                                                    }
                                                                }
                                                            }
                                                        } else {
                                                            div { class: "flex flex-wrap items-center justify-between gap-2 pt-1",
                                                                div { class: "flex flex-wrap items-center gap-2",
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "nv-btn nv-btn-sm",
                                                                        onclick: move |_| apply_review(c_id, ReviewDecision::Accepted, None, None, None),
                                                                        "Accept"
                                                                    }
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "nv-btn nv-btn-sm",
                                                                        onclick: move |_| {
                                                                            editing_claim_id.set(Some(c_id));
                                                                            edit_claim_text.set(claim_for_edit.claim_text.clone());
                                                                            edit_claim_verdict.set(claim_for_edit.verdict);
                                                                            edit_claim_note.set(claim_for_edit.user_note.clone().unwrap_or_default());
                                                                        },
                                                                        "Edit"
                                                                    }
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                                        onclick: move |_| apply_review(c_id, ReviewDecision::Rejected, None, None, None),
                                                                        "Reject"
                                                                    }
                                                                }
                                                                if claim.verdict == ClaimVerdict::Disputed {
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "nv-btn nv-btn-sm nv-btn-ember",
                                                                        onclick: move |_| {
                                                                            ui.pending_claim_fix.set(Some(PendingClaimFix {
                                                                                item_id: c_item_id,
                                                                                claim_text: claim_text_fix.clone(),
                                                                                rationale: claim_rationale_fix.clone(),
                                                                            }));
                                                                            nav.push(Route::Collection {
                                                                                edit: Some(c_item_id.to_string()),
                                                                            });
                                                                        },
                                                                        "Fix in Note →"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn EngineStatusBar(status: EngineStatus) -> Element {
    rsx! {
        div { class: "flex flex-wrap items-center gap-2 shrink-0",
            div { class: "nv-glass-subtle px-3 py-1.5 text-xs nv-mono flex items-center gap-2",
                span {
                    class: "nv-dot",
                    style: if status.llm_configured { "background: #10B981;" } else { "background: #94A3B8;" },
                }
                if status.llm_configured {
                    span { "{status.llm_provider} · {status.llm_model}" }
                } else {
                    span { "Local Heuristic" }
                }
            }
            div { class: "nv-glass-subtle px-3 py-1.5 text-xs nv-mono flex items-center gap-2",
                span {
                    class: "nv-dot",
                    style: if status.firecrawl_configured { "background: #10B981;" } else { "background: #F59E0B;" },
                }
                if status.firecrawl_configured {
                    span { "Firecrawl Ready" }
                } else {
                    span { "Firecrawl Unconfigured" }
                }
            }
            Link { to: Route::Settings {}, class: "nv-btn nv-btn-sm",
                "Configure →"
            }
        }
    }
}

#[component]
fn PipelineStep(
    step: &'static str,
    title: &'static str,
    detail: &'static str,
    active: bool,
) -> Element {
    rsx! {
        div {
            class: "nv-glass-subtle px-3.5 py-2.5 flex items-center gap-3 transition-colors",
            style: if active {
                "border-color: var(--nv-accent); background: var(--nv-accent-soft);"
            } else {
                ""
            },
            span { class: "nv-mono text-xs font-semibold px-2 py-0.5 rounded-md", style: "background: var(--nv-accent-soft); color: var(--nv-accent);",
                "{step}"
            }
            div { class: "min-w-0",
                div { class: "text-xs font-semibold truncate", "{title}" }
                div { class: "text-[0.7rem] truncate", style: "color: var(--nv-text-muted);", "{detail}" }
            }
        }
    }
}
