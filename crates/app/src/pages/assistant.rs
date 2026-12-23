use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use dioxus::prelude::*;
use neurovault_core::{
    AssistantAttachmentInput, AssistantMiniEdge, AssistantMiniNode, AssistantReply,
    AssistantTurnInput, ClaimVerdict, EngineStatus, KnowledgeItem, ThemePreference,
    VerificationStatus,
};
use uuid::Uuid;

use crate::{
    components::MarkdownPreview,
    i18n::Lang,
    router::Route,
    server::api::{
        assistant_chat, get_engine_status, list_knowledge_items, update_user_preferences,
    },
    state::UiState,
    LOGO_ASSET,
};

const MAX_LOCAL_CHAT_BYTES: usize = 3 * 1024 * 1024;

#[derive(Clone, PartialEq)]
struct ChatMessageItem {
    id: Uuid,
    is_user: bool,
    user_text: String,
    attachment_labels: Vec<String>,
    reply: Option<AssistantReply>,
}

#[derive(Clone, PartialEq)]
struct PendingAttachment {
    id: Uuid,
    input: AssistantAttachmentInput,
    display_size: String,
}

fn format_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[component]
pub fn AssistantPage() -> Element {
    let mut ui = use_context::<UiState>();
    let nav = use_navigator();
    let lang = ui.lang();

    let items_res = use_resource(move || async move {
        let _rev = *ui.vault_revision.read();
        list_knowledge_items().await
    });
    let engine_res = use_resource(move || async move { get_engine_status().await });

    let items: Vec<KnowledgeItem> = items_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    let engine: EngineStatus = engine_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();

    let mut messages = use_signal(Vec::<ChatMessageItem>::new);
    let mut input_text = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut copilot_mode = use_signal(|| false);
    let mut pending_attachments = use_signal(Vec::<PendingAttachment>::new);
    let mut show_vault_picker = use_signal(|| false);

    let theme_label = ui.theme_label();
    let theme_attr = ui.theme_attr();
    let model_badge = if engine.llm_configured {
        engine.llm_provider.clone()
    } else {
        lang.t("Local Smart", "စနစ်တွင်း စမတ်").to_string()
    };

    let cycle_theme = move |_| {
        let next = match ui.theme_attr() {
            "midnight" => ThemePreference::Cyberpunk,
            "cyberpunk" => ThemePreference::Light,
            _ => ThemePreference::Midnight,
        };
        ui.theme.set(next);
        let rm = *ui.reduced_motion.read();
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(win) = web_sys::window() {
                if let Ok(Some(storage)) = win.local_storage() {
                    let _ = storage.set_item("nv_theme", next.as_str());
                }
            }
        }
        spawn(async move {
            let _ = update_user_preferences(next, rm).await;
        });
    };

    let mut dispatch_prompt = move |raw_prompt: String, force_verify: bool| {
        let prompt = raw_prompt.trim().to_string();
        if prompt.is_empty() || busy() {
            return;
        }

        let attached_now = pending_attachments.read().clone();
        let attachment_labels: Vec<String> = attached_now
            .iter()
            .map(|a| {
                if a.input.kind == "vault_note" {
                    format!("[[{}]]", a.input.name)
                } else {
                    format!("{} ({})", a.input.name, a.display_size)
                }
            })
            .collect();
        let attachment_inputs: Vec<AssistantAttachmentInput> =
            attached_now.into_iter().map(|a| a.input).collect();

        let history: Vec<AssistantTurnInput> = messages
            .read()
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|m| {
                if m.is_user {
                    AssistantTurnInput {
                        role: "user".into(),
                        text: m.user_text.clone(),
                    }
                } else {
                    AssistantTurnInput {
                        role: "assistant".into(),
                        text: m
                            .reply
                            .as_ref()
                            .map(|r| r.answer.clone())
                            .unwrap_or_default(),
                    }
                }
            })
            .collect();

        let mut list = messages.read().clone();
        list.push(ChatMessageItem {
            id: Uuid::new_v4(),
            is_user: true,
            user_text: prompt.clone(),
            attachment_labels,
            reply: None,
        });
        messages.set(list);
        input_text.set(String::new());
        pending_attachments.set(Vec::new());
        show_vault_picker.set(false);
        busy.set(true);

        let use_copilot = copilot_mode();
        spawn(async move {
            match assistant_chat(
                prompt,
                history,
                attachment_inputs,
                use_copilot,
                force_verify,
            )
            .await
            {
                Ok(reply) => {
                    // Apply live client-side Copilot actions (theme switch, navigation, vault refresh)
                    let mut mutated_vault = false;
                    let mut nav_target: Option<String> = None;
                    for act in &reply.actions {
                        if matches!(
                            act.action.as_str(),
                            "create_note" | "create_node" | "connect_nodes" | "delete_node"
                        ) {
                            mutated_vault = true;
                        }
                        if let Some(next_theme) = act.switch_theme {
                            ui.theme.set(next_theme);
                            let rm = *ui.reduced_motion.read();
                            #[cfg(target_arch = "wasm32")]
                            {
                                if let Some(win) = web_sys::window() {
                                    if let Ok(Some(storage)) = win.local_storage() {
                                        let _ = storage.set_item("nv_theme", next_theme.as_str());
                                    }
                                }
                            }
                            let _ = update_user_preferences(next_theme, rm).await;
                        }
                        if let Some(ref route_str) = act.navigate_to {
                            nav_target = Some(route_str.clone());
                        }
                    }
                    if mutated_vault {
                        ui.bump_vault();
                    }

                    let mut cur = messages.read().clone();
                    cur.push(ChatMessageItem {
                        id: Uuid::new_v4(),
                        is_user: false,
                        user_text: String::new(),
                        attachment_labels: Vec::new(),
                        reply: Some(reply),
                    });
                    messages.set(cur);

                    if let Some(route_str) = nav_target {
                        match route_str.as_str() {
                            "/graph" => {
                                nav.push(Route::Graph {
                                    node: None,
                                    q: None,
                                });
                            }
                            "/collection" => {
                                nav.push(Route::Collection { edit: None });
                            }
                            "/verify" => {
                                nav.push(Route::Verify { item: None });
                            }
                            "/settings" => {
                                nav.push(Route::Settings {});
                            }
                            _ => {}
                        }
                    }
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
            busy.set(false);
        });
    };

    let handle_local_attach = move |evt: FormEvent| {
        let files = evt.files();
        if files.is_empty() {
            return;
        }
        let cur_lang = ui.lang();
        spawn(async move {
            for file in files {
                let name = file.name();
                match file.read_bytes().await {
                    Ok(bytes) => {
                        let len = bytes.len();
                        if len > MAX_LOCAL_CHAT_BYTES {
                            let msg = if cur_lang.is_my() {
                                format!(
                                    "{name} ({}) သည် ချတ်တွင်း 3 MB ကန့်သတ်ချက်ထက် ကျော်လွန်နေပါသည်။ မှတ်စုများထဲတွင် အရင်သွင်းပြီး '+ မှတ်စုတွဲရန်' ကို သုံးပါ။",
                                    format_size(len)
                                )
                            } else {
                                format!(
                                    "{name} is {} — local chat attachments are limited to 3 MB. Import larger files in Notes and use '+ Vault Note' instead.",
                                    format_size(len)
                                )
                            };
                            ui.notify_error(msg);
                            continue;
                        }
                        let encoded = BASE64.encode(bytes.as_ref());
                        let mut cur = pending_attachments.read().clone();
                        cur.push(PendingAttachment {
                            id: Uuid::new_v4(),
                            input: AssistantAttachmentInput {
                                kind: "local_file".into(),
                                name,
                                vault_item_id: None,
                                base64_data: Some(encoded),
                            },
                            display_size: format_size(len),
                        });
                        pending_attachments.set(cur);
                    }
                    Err(e) => {
                        let msg = if cur_lang.is_my() {
                            format!("{name} ကို ဖတ်မရပါ: {e}")
                        } else {
                            format!("Could not read {name}: {e}")
                        };
                        ui.notify_error(msg);
                    }
                }
            }
        });
    };

    let first_note_title = items
        .first()
        .map(|it| it.title.clone())
        .unwrap_or_else(|| lang.t("latest note", "နောက်ဆုံးမှတ်စု").to_string());

    let show_cloud_token_warning = copilot_mode() && engine.llm_configured && !engine.llm_is_local;

    rsx! {
        main { class: "nv-page-container flex flex-col gap-4 max-w-[1060px]",
            section { class: "nv-chat-shell min-h-[calc(100dvh-104px)] sm:min-h-[78vh]",
                // Top Telemetry Header (adapts cleanly to Midnight, Cyberpunk, and Light)
                header { class: "nv-chat-header",
                    div { class: "flex items-center gap-2.5",
                        div { class: "nv-logo-crest", style: "width: 28px; height: 28px;",
                            img { src: LOGO_ASSET, alt: "Kon Assistant" }
                        }
                        div { class: "flex items-baseline gap-2",
                            span { class: "font-semibold text-sm tracking-[-0.015em]", "Kon" }
                            span { class: "nv-mono text-[0.72rem] uppercase tracking-[0.14em]", style: "color: var(--nv-text-muted);",
                                {lang.t("Assistant", "AI အကူ")}
                            }
                        }
                    }

                    div { class: "flex flex-wrap items-center gap-2",
                        span { class: "nv-chat-pill",
                            span { class: "nv-dot", style: "background: var(--nv-verified);" }
                            if lang.is_my() {
                                "မှတ်စု "
                                strong { class: "nv-mono", style: "color: var(--nv-text);", "{items.len()} ခု" }
                            } else {
                                "Vault "
                                strong { class: "nv-mono", style: "color: var(--nv-text);", "{items.len()} notes" }
                            }
                        }
                        Link {
                            to: Route::Settings {},
                            class: "nv-chat-pill no-underline",
                            {lang.t("Model ", "မော်ဒယ် ")}
                            strong { class: "nv-mono", style: "color: var(--nv-text);", "{model_badge}" }
                        }
                        button {
                            r#type: "button",
                            class: "nv-chat-pill cursor-pointer",
                            title: lang.t("Switch theme: Midnight → Cyberpunk → Light", "အရောင်ပြောင်းရန်: ညအမှောင် → ဆိုက်ဘာ → အလင်း"),
                            onclick: cycle_theme,
                            span {
                                class: "nv-dot",
                                style: match theme_attr {
                                    "cyberpunk" => "background: #fcee0a;",
                                    "light" => "background: #2563eb;",
                                    _ => "background: #5b93ff;",
                                },
                            }
                            {lang.t("Theme ", "အရောင် ")}
                            strong { style: "color: var(--nv-text);", "{theme_label}" }
                        }
                        button {
                            r#type: "button",
                            class: if copilot_mode() {
                                "nv-btn nv-btn-sm nv-btn-primary"
                            } else {
                                "nv-btn nv-btn-sm"
                            },
                            "aria-pressed": "{copilot_mode()}",
                            title: lang.t(
                                "Allow Kon Assistant to create notes, add/connect/delete graph nodes, verify claims, and switch themes",
                                "Kon AI အကူမှ မှတ်စုဖန်တီးခြင်း၊ ဂရပ်အမှတ်ချိတ်ဆက်/ဖျက်ခြင်းနှင့် အရောင်ပြောင်းခြင်းတို့ကို အလိုအလျောက်လုပ်ပေးရန်",
                            ),
                            onclick: move |_| copilot_mode.set(!copilot_mode()),
                            if copilot_mode() {
                                {lang.t("Copilot: ON", "Copilot: ဖွင့်ထား")}
                            } else {
                                {lang.t("Copilot: OFF", "Copilot: ပိတ်ထား")}
                            }
                        }
                    }
                }

                // Token Usage Warning when Copilot Auto-Control is ON with a Cloud (non-local) model
                if show_cloud_token_warning {
                    div {
                        class: "px-5 py-2.5 border-b flex flex-wrap items-center justify-between gap-2 text-xs",
                        style: "background: var(--nv-disputed-soft); border-color: var(--nv-border);",
                        div { class: "flex items-center gap-2",
                            span { class: "nv-dot shrink-0", style: "background: var(--nv-disputed);" }
                            span {
                                if lang.is_my() {
                                    strong { "Cloud Token သတိပေးချက်: " }
                                    "Copilot ဖွင့်ထားပါက မေးခွန်းတိုင်းတွင် မှတ်စုနှင့် လုပ်ဆောင်ချက်အချက်အလက်များ ပူးတွဲပို့ရသောကြောင့် {engine.llm_provider} ({engine.llm_model}) တွင် Token ပိုသုံးနိုင်ပါသည်။ Token မကုန်စေရန် စက်တွင်း Ollama သို့ ပြောင်းသုံးနိုင်ပါသည်။"
                                } else {
                                    strong { "Cloud Token Warning: " }
                                    "Copilot sends vault context and action schemas on each turn, which uses more tokens on {engine.llm_provider} ({engine.llm_model}). Switch to local Ollama for zero token cost."
                                }
                            }
                        }
                        Link {
                            to: Route::Settings {},
                            class: "text-xs font-medium no-underline shrink-0",
                            style: "color: var(--nv-accent);",
                            {lang.t("Switch to Ollama →", "Ollama သို့ ပြောင်းရန် →")}
                        }
                    }
                } else if copilot_mode() {
                    div {
                        class: "px-5 py-2 border-b flex flex-wrap items-center justify-between gap-2 text-xs",
                        style: "background: var(--nv-accent-soft); border-color: var(--nv-border);",
                        span {
                            if lang.is_my() {
                                strong { "Copilot အလိုအလျောက်ထိန်းချုပ်မှု ဖွင့်ထားသည်: " }
                                "မှတ်စုနှင့် ဂရပ်အမှတ်ဖန်တီးရန်၊ အမှတ်ချိတ်ဆက်/ဖျက်ရန်၊ အချက်အလက်စစ်ရန် သို့မဟုတ် အရောင်ပြောင်းရန် တိုက်ရိုက်ခိုင်းစေနိုင်ပါသည်။ (Cloud AI မော်ဒယ်သုံးပါက Token ပိုကုန်နိုင်ပါသည်။)"
                            } else {
                                strong { "Copilot Auto-Control Active: " }
                                "Ask me to create notes or graph nodes, connect or remove nodes, verify claims, or switch themes. (Cloud models consume extra tokens when Copilot is on.)"
                            }
                        }
                    }
                }

                // Conversation Stream
                div { class: "flex-1 p-3.5 sm:p-6 flex flex-col gap-4 sm:gap-5 overflow-y-auto max-h-[54dvh] sm:max-h-[60vh]",
                    if messages.read().is_empty() {
                        div { class: "my-auto py-8 flex flex-col gap-4 max-w-2xl mx-auto text-center items-center",
                            div { class: "nv-logo-crest nv-logo-crest-lg",
                                img { src: LOGO_ASSET, alt: "Kon Assistant" }
                            }
                            h1 { class: "nv-serif text-3xl sm:text-4xl m-0 leading-tight",
                                {lang.t(
                                    "Ask your vault, verify claims, or control Kon",
                                    "သင့်မှတ်စုများ မေးမြန်းပါ၊ အချက်အလက်စစ်ပါ သို့မဟုတ် Kon ကို ခိုင်းစေပါ",
                                )}
                            }
                            p { class: "text-sm m-0 leading-relaxed", style: "color: var(--nv-text-secondary);",
                                if lang.is_my() {
                                    "သိမ်းထားသော မှတ်စု {items.len()} ခုကို မေးမြန်းနိုင်ပြီး အင်တာနက်ရင်းမြစ်များဖြင့် စစ်ဆေးနိုင်ပါသည်။ 3 MB အထိ ဖိုင်တွဲတင်နိုင်သလို မှတ်စုအားလုံးကိုလည်း အကန့်အသတ်မရှိ ပူးတွဲမေးနိုင်ပါသည်။"
                                } else {
                                    "Query your {items.len()} saved notes, verify claims against primary web sources, attach local files (up to 3 MB) or any vault note, or turn on Copilot to edit your graph directly."
                                }
                            }
                        }
                    } else {
                        for msg in messages.read().clone() {
                            if msg.is_user {
                                div { key: "{msg.id}", class: "flex flex-col items-end gap-1.5",
                                    if !msg.attachment_labels.is_empty() {
                                        div { class: "flex flex-wrap justify-end gap-1.5",
                                            for lbl in &msg.attachment_labels {
                                                span { class: "nv-tag nv-mono text-[0.7rem]", "{lbl}" }
                                            }
                                        }
                                    }
                                    div { class: "nv-chat-user-bubble", "{msg.user_text}" }
                                }
                            } else if let Some(reply) = msg.reply {
                                {
                                    let reply_time = reply.created_at.format("%H:%M").to_string();
                                    rsx! {
                                        div { key: "{msg.id}", class: "flex items-start gap-3.5",
                                            div {
                                                class: "w-8 h-8 rounded-lg border flex items-center justify-center shrink-0 mt-0.5 overflow-hidden",
                                                style: "border-color: var(--nv-border-strong); background: var(--nv-glass-subtle);",
                                                img { src: LOGO_ASSET, alt: "Kon", class: "w-full h-full object-cover" }
                                            }
                                            div { class: "flex-1 min-w-0 flex flex-col gap-3",
                                                div { class: "flex flex-wrap items-center justify-between gap-2",
                                                    span {
                                                        class: "nv-mono text-[0.72rem] font-semibold uppercase tracking-[0.12em]",
                                                        style: "color: var(--nv-ember-gold);",
                                                        "{reply.kicker}"
                                                    }
                                                    span { class: "nv-mono text-[0.68rem]", style: "color: var(--nv-text-muted);",
                                                        "{reply.used_provider}/{reply.used_model} · {reply_time}"
                                                    }
                                                }

                                                div { class: "text-sm leading-relaxed",
                                                    MarkdownPreview { content: reply.answer.clone() }
                                                }

                                                // Copilot Executed Actions Strip
                                                if !reply.actions.is_empty() {
                                                    div {
                                                        class: "rounded-xl border px-3.5 py-2.5 flex flex-col gap-1.5",
                                                        style: "border-color: var(--nv-border-strong); background: var(--nv-accent-soft);",
                                                        span { class: "text-xs font-semibold", style: "color: var(--nv-accent);",
                                                            {lang.t("Executed Copilot Actions", "Copilot လုပ်ဆောင်ပြီးသော အချက်များ")}
                                                        }
                                                        for act in &reply.actions {
                                                            div { class: "flex items-center justify-between gap-2 text-xs",
                                                                span { "✓ {act.summary}" }
                                                                if let Some(tid) = act.target_id {
                                                                    Link {
                                                                        to: Route::Graph { node: Some(tid.to_string()), q: None },
                                                                        class: "text-xs font-medium no-underline shrink-0",
                                                                        style: "color: var(--nv-accent);",
                                                                        {lang.t("View in Graph →", "ဂရပ်တွင် ကြည့်ရန် →")}
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }

                                                // Claim-Level Audit Cards (full border + soft tint per Impeccable)
                                                if !reply.claims.is_empty() {
                                                    div { class: "flex flex-col gap-2.5",
                                                        for claim in &reply.claims {
                                                            {
                                                                let (card_cls, dot_color, lbl) = match claim.verdict {
                                                                    ClaimVerdict::Supported => (
                                                                        "nv-chat-claim-card nv-chat-claim-verified",
                                                                        "var(--nv-verified)",
                                                                        lang.t("VERIFIED", "အတည်ပြုပြီး"),
                                                                    ),
                                                                    ClaimVerdict::Disputed => (
                                                                        "nv-chat-claim-card nv-chat-claim-disputed",
                                                                        "var(--nv-disputed)",
                                                                        lang.t("DISPUTED", "ကွဲလွဲချက်ရှိ"),
                                                                    ),
                                                                    ClaimVerdict::Unverified => (
                                                                        "nv-chat-claim-card nv-chat-claim-unverified",
                                                                        "var(--nv-unchecked)",
                                                                        lang.t("UNVERIFIED", "အတည်မပြုနိုင်သေး"),
                                                                    ),
                                                                };
                                                                let checked_ts = claim.checked_at.format("%Y-%m-%d %H:%M").to_string();
                                                                let primary_cite = claim.citations.first();
                                                                rsx! {
                                                                    div { key: "{claim.id}", class: "{card_cls}",
                                                                        div { class: "flex items-center gap-2 nv-mono text-[0.7rem] font-semibold tracking-[0.08em]", style: "color: {dot_color};",
                                                                            span { class: "nv-dot", style: "background: {dot_color};" }
                                                                            "{lbl}"
                                                                        }
                                                                        p { class: "text-[0.88rem] m-0 leading-snug", style: "color: var(--nv-text);",
                                                                            "{claim.claim_text}"
                                                                        }
                                                                        if let Some(cite) = primary_cite {
                                                                            div { class: "flex flex-wrap items-center gap-2 text-[0.74rem] nv-mono pt-0.5",
                                                                                a {
                                                                                    href: "{cite.url}",
                                                                                    target: "_blank",
                                                                                    rel: "noopener noreferrer",
                                                                                    class: "no-underline hover:underline truncate max-w-[340px]",
                                                                                    style: "color: var(--nv-accent);",
                                                                                    "{cite.url}"
                                                                                }
                                                                                span { style: "color: var(--nv-text-muted);",
                                                                                    "{cite.title.chars().take(36).collect::<String>()} · {checked_ts}"
                                                                                }
                                                                            }
                                                                        } else {
                                                                            span { class: "text-[0.72rem]", style: "color: var(--nv-text-muted);",
                                                                                "{claim.rationale} · {checked_ts}"
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }

                                                // Interactive Local Neighborhood Mini-Graph (clickable SVG)
                                                if !reply.mini_nodes.is_empty() {
                                                    LocalNeighborhoodMiniGraph {
                                                        nodes: reply.mini_nodes.clone(),
                                                        edges: reply.mini_edges.clone(),
                                                        lang,
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if busy() {
                        div { class: "flex items-center gap-2.5 text-xs pl-11", style: "color: var(--nv-text-muted);",
                            span { class: "nv-dot", style: "background: var(--nv-accent);" }
                            {lang.t("Searching vault & generating reply…", "မှတ်စုများရှာဖွေပြီး အဖြေပြင်ဆင်နေပါသည်…")}
                        }
                    }
                }

                // Bottom Suggestion Chips + Composer
                footer { class: "p-3 sm:p-5 border-t flex flex-col gap-2.5 sm:gap-3", style: "border-color: var(--nv-border);",
                    // Quick Prompt Chips
                    div { class: "flex flex-wrap items-center gap-2",
                        button {
                            r#type: "button",
                            class: "nv-chip text-xs",
                            disabled: busy(),
                            onclick: move |_| dispatch_prompt("Verify my latest note".into(), true),
                            {lang.t("Verify my latest note", "နောက်ဆုံးမှတ်စုကို စစ်ဆေးပါ")}
                        }
                        {
                            let linked_prompt = format!("Find notes linked to [[{first_note_title}]]");
                            let short_t: String = if first_note_title.chars().count() > 22 {
                                format!("{}…", first_note_title.chars().take(21).collect::<String>())
                            } else {
                                first_note_title.clone()
                            };
                            let linked_lbl = if lang.is_my() {
                                format!("[[{short_t}]] နှင့် ချိတ်ထားသော မှတ်စုများ")
                            } else {
                                format!("Notes linked to [[{short_t}]]")
                            };
                            rsx! {
                                button {
                                    r#type: "button",
                                    class: "nv-chip text-xs",
                                    disabled: busy(),
                                    onclick: move |_| dispatch_prompt(linked_prompt.clone(), false),
                                    "{linked_lbl}"
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "nv-chip text-xs",
                            disabled: busy(),
                            onclick: move |_| dispatch_prompt("Summarize this vault".into(), false),
                            {lang.t("Summarize my vault", "မှတ်စုအားလုံး အကျဉ်းချုပ်")}
                        }
                        if copilot_mode() {
                            button {
                                r#type: "button",
                                class: "nv-chip text-xs",
                                disabled: busy(),
                                onclick: move |_| dispatch_prompt("Create node Study Hub".into(), false),
                                {lang.t("Copilot: Create node", "Copilot: အမှတ်အသစ် ဖန်တီး")}
                            }
                        } else {
                            button {
                                r#type: "button",
                                class: "nv-chip text-xs",
                                disabled: busy(),
                                onclick: move |_| dispatch_prompt("What can I do in Kon?".into(), false),
                                {lang.t("What can I do in Kon?", "Kon မှာ ဘာတွေလုပ်လို့ရလဲ?")}
                            }
                        }
                    }

                    // Vault Note Picker Popover
                    if show_vault_picker() {
                        div {
                            class: "rounded-xl border p-3 flex flex-col gap-2 max-h-48 overflow-y-auto",
                            style: "border-color: var(--nv-border-strong); background: var(--nv-glass-strong);",
                            div { class: "flex items-center justify-between text-xs",
                                span { class: "font-medium", style: "color: var(--nv-text-muted);",
                                    {lang.t("Attach Note from Your Vault", "သိမ်းထားသော မှတ်စုမှ ရွေးတွဲရန်")}
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost px-1.5 py-0.5",
                                    "aria-label": lang.t("Close note picker", "မှတ်စုရွေးချယ်မှု ပိတ်ရန်"),
                                    onclick: move |_| show_vault_picker.set(false),
                                    "×"
                                }
                            }
                            if items.is_empty() {
                                span { class: "text-xs opacity-65",
                                    {lang.t("No notes in your vault yet.", "မှတ်စု မရှိသေးပါ။")}
                                }
                            } else {
                                div { class: "flex flex-wrap gap-1.5",
                                    for it in items.iter().take(20) {
                                        {
                                            let it_id = it.id;
                                            let it_title = it.title.clone();
                                            let already = pending_attachments
                                                .read()
                                                .iter()
                                                .any(|a| a.input.vault_item_id == Some(it_id));
                                            rsx! {
                                                button {
                                                    key: "{it_id}",
                                                    r#type: "button",
                                                    class: if already { "nv-chip nv-chip-active text-xs" } else { "nv-chip text-xs" },
                                                    onclick: move |_| {
                                                        if !already {
                                                            let mut cur = pending_attachments.read().clone();
                                                            cur.push(PendingAttachment {
                                                                id: Uuid::new_v4(),
                                                                input: AssistantAttachmentInput {
                                                                    kind: "vault_note".into(),
                                                                    name: it_title.clone(),
                                                                    vault_item_id: Some(it_id),
                                                                    base64_data: None,
                                                                },
                                                                display_size: "vault".into(),
                                                            });
                                                            pending_attachments.set(cur);
                                                        }
                                                        show_vault_picker.set(false);
                                                    },
                                                    "[[{it.title}]]"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Composer Box
                    form {
                        class: "nv-chat-composer",
                        onsubmit: move |evt| {
                            evt.prevent_default();
                            dispatch_prompt(input_text(), false);
                        },
                        if !pending_attachments.read().is_empty() {
                            div { class: "flex flex-wrap items-center gap-1.5",
                                for att in pending_attachments.read().clone() {
                                    {
                                        let aid = att.id;
                                        rsx! {
                                            span { key: "{aid}", class: "nv-tag nv-mono text-[0.7rem] flex items-center gap-1.5",
                                                if att.input.kind == "vault_note" {
                                                    "[[{att.input.name}]]"
                                                } else {
                                                    "{att.input.name} ({att.display_size})"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "bg-transparent border-none text-inherit cursor-pointer p-0 opacity-75 hover:opacity-100",
                                                    "aria-label": lang.t("Remove attachment", "တွဲထားသောဖိုင် ဖြုတ်ရန်"),
                                                    onclick: move |_| {
                                                        let next: Vec<PendingAttachment> = pending_attachments
                                                            .read()
                                                            .iter()
                                                            .filter(|x| x.id != aid)
                                                            .cloned()
                                                            .collect();
                                                        pending_attachments.set(next);
                                                    },
                                                    "×"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        textarea {
                            class: "w-full bg-transparent border-none outline-none resize-none text-sm leading-relaxed min-h-[54px] max-h-[160px]",
                            style: "color: var(--nv-text); font-family: inherit;",
                            placeholder: lang.t(
                                "Ask about your notes, ask how Kon works, or paste a claim to verify…",
                                "မှတ်စုများအကြောင်း မေးပါ၊ စစ်ဆေးလိုသောအချက် ရေးပါ သို့မဟုတ် Copilot ကို ခိုင်းစေပါ…",
                            ),
                            value: "{input_text}",
                            oninput: move |e| input_text.set(e.value()),
                            onkeydown: move |evt| {
                                if evt.key() == Key::Enter && !evt.modifiers().shift() {
                                    evt.prevent_default();
                                    dispatch_prompt(input_text(), false);
                                }
                            },
                        }

                        div { class: "flex flex-wrap items-center justify-between gap-2 pt-1",
                            div { class: "flex flex-wrap items-center gap-1.5",
                                label {
                                    class: "nv-btn nv-btn-sm cursor-pointer",
                                    title: lang.t("Attach local file for chat context (max 3 MB)", "ချတ်တွင် ဖိုင်တွဲတင်ရန် (အများဆုံး 3 MB)"),
                                    {lang.t("+ Attach (≤3 MB)", "+ ဖိုင်တွဲ (≤3 MB)")}
                                    input {
                                        r#type: "file",
                                        class: "hidden",
                                        accept: ".md,.markdown,.txt,.pdf,.docx,.html,.csv,.json",
                                        onchange: handle_local_attach,
                                    }
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm",
                                    title: lang.t("Attach any note already saved in your vault", "သိမ်းထားသော မှတ်စုများမှ ပူးတွဲရန်"),
                                    onclick: move |_| show_vault_picker.set(!show_vault_picker()),
                                    {lang.t("+ Vault Note", "+ မှတ်စုတွဲရန်")}
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm",
                                    disabled: busy(),
                                    title: lang.t("Verify your message (or latest note if blank) with live sources", "ရိုက်ထားသောအချက်ကို အင်တာနက်ရင်းမြစ်များဖြင့် ချက်ချင်းစစ်ဆေးရန်"),
                                    onclick: move |_| {
                                        let q = input_text().trim().to_string();
                                        let prompt = if q.is_empty() {
                                            "Verify my latest note".to_string()
                                        } else {
                                            q
                                        };
                                        dispatch_prompt(prompt, true);
                                    },
                                    {lang.t("Verify", "စစ်ဆေးရန်")}
                                }
                            }

                            div { class: "flex items-center gap-2",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-mono hidden sm:inline-flex",
                                    title: lang.t("Open quick search (Ctrl+K / Cmd+K)", "အမြန်ရှာဖွေမှု (Ctrl+K)"),
                                    onclick: move |_| ui.command_palette_open.set(true),
                                    "⌘K"
                                }
                                button {
                                    r#type: "submit",
                                    class: "nv-chat-send-btn",
                                    disabled: busy() || input_text().trim().is_empty(),
                                    "aria-label": lang.t("Send message", "မက်ဆေ့ချ် ပို့ရန်"),
                                    "↑"
                                }
                            }
                        }
                    }

                    p { class: "text-[0.7rem] text-center m-0", style: "color: var(--nv-text-muted);",
                        {lang.t(
                            "Local chat uploads up to 3 MB · Attach unlimited vault notes · Answers cite live primary sources",
                            "ချတ်တွင်း ဖိုင်အရွယ်အစား အများဆုံး 3 MB · သိမ်းထားသောမှတ်စုများကို အကန့်အသတ်မရှိ တွဲမေးနိုင်သည်",
                        )}
                    }
                }
            }
        }
    }
}

#[component]
fn LocalNeighborhoodMiniGraph(
    nodes: Vec<AssistantMiniNode>,
    edges: Vec<AssistantMiniEdge>,
    lang: Lang,
) -> Element {
    let nav = use_navigator();
    let count = nodes.len();

    // Deterministic clean radial layout around center node inside 560x168 viewBox
    let cx = 280.0_f64;
    let cy = 84.0_f64;
    let mut positions: Vec<(AssistantMiniNode, f64, f64)> = Vec::with_capacity(count);
    let mut outer_idx = 0usize;
    let outer_total = nodes.iter().filter(|n| !n.is_center).count().max(1);

    for node in nodes {
        if node.is_center {
            positions.push((node, cx, cy));
        } else {
            let angle = (outer_idx as f64 / outer_total as f64) * std::f64::consts::TAU
                - std::f64::consts::FRAC_PI_4;
            let rx = 165.0;
            let ry = 50.0;
            positions.push((node, cx + angle.cos() * rx, cy + angle.sin() * ry));
            outer_idx += 1;
        }
    }

    rsx! {
        div { class: "nv-chat-mini-graph flex flex-col gap-2",
            div { class: "flex items-center justify-between text-[0.7rem]", style: "color: var(--nv-text-muted);",
                span {
                    if lang.is_my() {
                        "အနီးနား ချိတ်ဆက်မှု · အမှတ် {count} ခု"
                    } else {
                        "LOCAL NEIGHBORHOOD · {count} NODES"
                    }
                }
                Link {
                    to: Route::Graph { node: None, q: None },
                    class: "no-underline font-medium",
                    style: "color: var(--nv-accent);",
                    {lang.t("Open full graph →", "ဂရပ်အပြည့် ဖွင့်ရန် →")}
                }
            }
            svg {
                view_box: "0 0 560 168",
                class: "w-full h-[150px] block",
                "aria-label": lang.t("Local knowledge graph neighborhood", "အနီးနား ဗဟုသုတဂရပ်"),

                // Edges
                for e in &edges {
                    {
                        let p1 = positions.iter().find(|(n, _, _)| n.id == e.source_id);
                        let p2 = positions.iter().find(|(n, _, _)| n.id == e.target_id);
                        if let (Some((_, x1, y1)), Some((_, x2, y2))) = (p1, p2) {
                            rsx! {
                                line {
                                    x1: "{x1}",
                                    y1: "{y1}",
                                    x2: "{x2}",
                                    y2: "{y2}",
                                    stroke: "var(--nv-border-strong)",
                                    stroke_width: "1.4",
                                }
                            }
                        } else {
                            rsx! {}
                        }
                    }
                }

                // Nodes
                for (node, x, y) in positions {
                    {
                        let nid = node.id;
                        let r = if node.is_center { "13" } else { "8.5" };
                        let fill = if node.is_center {
                            "var(--nv-ember)"
                        } else {
                            match node.verification_status {
                                VerificationStatus::Verified => "var(--nv-verified)",
                                VerificationStatus::Disputed => "var(--nv-disputed)",
                                VerificationStatus::Unchecked => "var(--nv-accent)",
                            }
                        };
                        let label_y = y + if node.is_center { 28.0 } else { 22.0 };
                        let short_label: String = if node.label.chars().count() > 20 {
                            format!("{}…", node.label.chars().take(18).collect::<String>())
                        } else {
                            node.label.clone()
                        };
                        rsx! {
                            g {
                                key: "{nid}",
                                class: "cursor-pointer",
                                onclick: move |_| {
                                    nav.push(Route::Graph {
                                        node: Some(nid.to_string()),
                                        q: None,
                                    });
                                },
                                circle {
                                    cx: "{x}",
                                    cy: "{y}",
                                    r: "{r}",
                                    fill: "{fill}",
                                    stroke: "var(--nv-bg)",
                                    stroke_width: "1.5",
                                }
                                text {
                                    x: "{x}",
                                    y: "{label_y}",
                                    text_anchor: "middle",
                                    fill: "var(--nv-text-secondary)",
                                    font_size: "11",
                                    font_family: "'JetBrains Mono', 'Noto Sans Myanmar', monospace",
                                    "{short_label}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
