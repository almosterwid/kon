use dioxus::prelude::*;
use neurovault_core::{
    ProviderConfigPublic, ProviderKind, ProviderTestResult, SaveProviderConfigInput,
    ThemePreference,
};

use crate::{
    server::api::{
        list_provider_configs, save_provider_config, test_provider_connection,
        update_user_preferences,
    },
    state::UiState,
};

#[component]
pub fn SettingsPage() -> Element {
    let mut ui = use_context::<UiState>();

    let mut configs_res = use_resource(move || async move { list_provider_configs().await });
    let configs: Vec<ProviderConfigPublic> = configs_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();

    // Form state per provider card
    let mut gemini_model = use_signal(|| "gemini-2.5-flash".to_string());
    let mut gemini_key = use_signal(String::new);
    let mut gemini_default = use_signal(|| true);

    let mut ollama_url = use_signal(|| "http://localhost:11434".to_string());
    let mut ollama_model = use_signal(|| "llama3.2".to_string());
    let mut ollama_default = use_signal(|| false);

    let mut oai_name =
        use_signal(|| "OpenAI-Compatible (LM Studio / OpenRouter / vLLM)".to_string());
    let mut oai_url = use_signal(|| "http://localhost:1234/v1".to_string());
    let mut oai_model = use_signal(|| "local-model".to_string());
    let mut oai_key = use_signal(String::new);
    let mut oai_default = use_signal(|| false);

    let mut fc_url = use_signal(|| "https://api.firecrawl.dev".to_string());
    let mut fc_key = use_signal(String::new);

    let mut hydrated = use_signal(|| false);
    use_effect(move || {
        if hydrated() {
            return;
        }
        if let Some(Ok(list)) = configs_res.read().as_ref() {
            for cfg in list {
                match cfg.kind {
                    ProviderKind::Gemini => {
                        gemini_model.set(cfg.model_name.clone());
                        gemini_default.set(cfg.is_default);
                    }
                    ProviderKind::Ollama => {
                        ollama_url.set(cfg.base_url.clone());
                        ollama_model.set(cfg.model_name.clone());
                        ollama_default.set(cfg.is_default);
                    }
                    ProviderKind::OpenAiCompatible => {
                        oai_name.set(cfg.display_name.clone());
                        oai_url.set(cfg.base_url.clone());
                        oai_model.set(cfg.model_name.clone());
                        oai_default.set(cfg.is_default);
                    }
                    ProviderKind::Firecrawl => {
                        fc_url.set(cfg.base_url.clone());
                    }
                }
            }
            hydrated.set(true);
        }
    });

    let mut test_results = use_signal(Vec::<(ProviderKind, ProviderTestResult)>::new);
    let mut busy_kind = use_signal(|| Option::<ProviderKind>::None);

    let find_saved = |kind: ProviderKind| -> Option<ProviderConfigPublic> {
        configs.iter().find(|c| c.kind == kind).cloned()
    };

    let find_test = |kind: ProviderKind| -> Option<ProviderTestResult> {
        test_results
            .read()
            .iter()
            .rev()
            .find(|(k, _)| *k == kind)
            .map(|(_, r)| r.clone())
    };

    let mut run_test = move |kind: ProviderKind| {
        busy_kind.set(Some(kind));
        spawn(async move {
            match test_provider_connection(kind).await {
                Ok(res) => {
                    let mut list = test_results.read().clone();
                    list.push((kind, res.clone()));
                    test_results.set(list);
                    if res.ok {
                        ui.notify(format!("Connection succeeded ({} ms)", res.latency_ms));
                    } else {
                        ui.notify_error(res.message);
                    }
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
            busy_kind.set(None);
        });
    };

    rsx! {
        main { class: "nv-page-container flex flex-col gap-6",
            header { class: "nv-glass p-6 sm:p-7 flex flex-col sm:flex-row sm:items-end justify-between gap-4",
                div {
                    div { class: "nv-mono text-[0.72rem] uppercase tracking-[0.14em]", style: "color: var(--nv-text-muted);",
                        "Pluggable AI & Evidence Layer"
                    }
                    h1 { class: "nv-serif text-3xl sm:text-4xl m-0 mt-1",
                        "Model & Firecrawl Settings"
                    }
                    p { class: "text-sm mt-2 m-0 max-w-2xl", style: "color: var(--nv-text-secondary);",
                        "Configure Google Gemini, local Ollama, any OpenAI-compatible server, and Firecrawl (hosted or self-hosted). Saved API keys are encrypted at rest with ChaCha20-Poly1305 and never returned to your browser."
                    }
                }
                div { class: "nv-glass-subtle px-3.5 py-2 text-xs nv-mono flex items-center gap-2 shrink-0",
                    span { class: "nv-dot", style: "background: var(--nv-verified);" }
                    "Keys encrypted at rest"
                }
            }

            // Appearance & Theme Selector (Midnight / Yellow Neon Cyberpunk / Light / System)
            section { class: "nv-glass p-5 flex flex-col sm:flex-row sm:items-center justify-between gap-4",
                div {
                    h2 { class: "text-sm font-semibold m-0", "Interface Theme" }
                    p { class: "text-xs mt-1 m-0", style: "color: var(--nv-text-muted);",
                        "All surfaces, the neural canvas, and Kon Assistant adapt automatically to your chosen theme."
                    }
                }
                div { class: "nv-seg shrink-0",
                    for (pref, label) in [
                        (ThemePreference::Midnight, "Midnight"),
                        (ThemePreference::Cyberpunk, "Yellow Cyberpunk"),
                        (ThemePreference::Light, "Light"),
                        (ThemePreference::System, "System"),
                    ] {
                        {
                            let is_active = *ui.theme.read() == pref;
                            rsx! {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if is_active { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                    onclick: move |_| {
                                        ui.theme.set(pref);
                                        let rm = *ui.reduced_motion.read();
                                        #[cfg(target_arch = "wasm32")]
                                        {
                                            if let Some(win) = web_sys::window() {
                                                if let Ok(Some(storage)) = win.local_storage() {
                                                    let _ = storage.set_item("nv_theme", pref.as_str());
                                                }
                                            }
                                        }
                                        spawn(async move {
                                            let _ = update_user_preferences(pref, rm).await;
                                        });
                                        ui.notify(format!("Theme set to {label}"));
                                    },
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }

            div { class: "grid grid-cols-1 lg:grid-cols-2 gap-5",
                // 1. Google Gemini
                {
                    let saved = find_saved(ProviderKind::Gemini);
                    let tested = find_test(ProviderKind::Gemini);
                    rsx! {
                        section { class: "nv-glass p-6 flex flex-col gap-4",
                            div { class: "flex items-start justify-between gap-3",
                                div {
                                    h2 { class: "text-lg font-semibold m-0", "Google Gemini" }
                                    p { class: "text-xs mt-1 m-0", style: "color: var(--nv-text-muted);",
                                        "Bring your own Google AI Studio API key for claim & graph extraction."
                                    }
                                }
                                if let Some(ref s) = saved {
                                    if s.is_default {
                                        span { class: "nv-badge nv-badge-verified", "Default" }
                                    }
                                }
                            }

                            div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);", "Model" }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        value: "{gemini_model}",
                                        placeholder: "gemini-2.5-flash",
                                        oninput: move |e| gemini_model.set(e.value()),
                                    }
                                    div { class: "flex flex-wrap gap-1 pt-0.5",
                                        for preset in ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"] {
                                            button {
                                                r#type: "button",
                                                class: if gemini_model() == preset { "nv-chip nv-chip-active nv-mono text-[0.68rem]" } else { "nv-chip nv-mono text-[0.68rem]" },
                                                onclick: move |_| gemini_model.set(preset.to_string()),
                                                "{preset}"
                                            }
                                        }
                                    }
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);",
                                        "API Key "
                                        if let Some(ref s) = saved {
                                            if let Some(ref hint) = s.key_hint {
                                                span { class: "nv-mono opacity-75", "(saved {hint})" }
                                            }
                                        }
                                    }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        r#type: "password",
                                        placeholder: "Leave blank to keep stored key",
                                        value: "{gemini_key}",
                                        oninput: move |e| gemini_key.set(e.value()),
                                    }
                                }
                            }

                            label { class: "flex items-center gap-2 text-xs cursor-pointer",
                                input {
                                    r#type: "checkbox",
                                    checked: gemini_default(),
                                    onchange: move |e| gemini_default.set(e.checked()),
                                }
                                span { "Use Google Gemini as default model" }
                            }

                            if let Some(res) = tested {
                                TestResultBanner { result: res }
                            }

                            div { class: "flex items-center gap-2.5 pt-1",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-primary nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::Gemini),
                                    onclick: move |_| {
                                        let key_in = gemini_key();
                                        let model_in = gemini_model();
                                        let def = gemini_default();
                                        busy_kind.set(Some(ProviderKind::Gemini));
                                        spawn(async move {
                                            match save_provider_config(SaveProviderConfigInput {
                                                kind: ProviderKind::Gemini,
                                                display_name: "Google Gemini".into(),
                                                base_url: "https://generativelanguage.googleapis.com".into(),
                                                model_name: model_in,
                                                api_key: if key_in.trim().is_empty() { None } else { Some(key_in) },
                                                is_default: def,
                                            }).await {
                                                Ok(_) => {
                                                    gemini_key.set(String::new());
                                                    configs_res.restart();
                                                    ui.notify("Gemini configuration saved (key encrypted)");
                                                }
                                                Err(e) => ui.notify_error(e.to_string()),
                                            }
                                            busy_kind.set(None);
                                        });
                                    },
                                    "Save Gemini"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::Gemini),
                                    onclick: move |_| run_test(ProviderKind::Gemini),
                                    "Test Connection"
                                }
                            }
                        }
                    }
                }

                // 2. Ollama (Local)
                {
                    let saved = find_saved(ProviderKind::Ollama);
                    let tested = find_test(ProviderKind::Ollama);
                    rsx! {
                        section { class: "nv-glass p-6 flex flex-col gap-4",
                            div { class: "flex items-start justify-between gap-3",
                                div {
                                    h2 { class: "text-lg font-semibold m-0", "Ollama (Local)" }
                                    p { class: "text-xs mt-1 m-0", style: "color: var(--nv-text-muted);",
                                        "Private local inference via Ollama — zero cloud API keys required."
                                    }
                                }
                                if let Some(ref s) = saved {
                                    if s.is_default {
                                        span { class: "nv-badge nv-badge-verified", "Default" }
                                    }
                                }
                            }

                            div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);", "Base URL" }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        value: "{ollama_url}",
                                        placeholder: "http://localhost:11434",
                                        oninput: move |e| ollama_url.set(e.value()),
                                    }
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);", "Model Tag" }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        value: "{ollama_model}",
                                        placeholder: "llama3.2",
                                        oninput: move |e| ollama_model.set(e.value()),
                                    }
                                    div { class: "flex flex-wrap gap-1 pt-0.5",
                                        for preset in ["llama3.2", "qwen2.5:14b", "mistral", "gemma3"] {
                                            button {
                                                r#type: "button",
                                                class: if ollama_model() == preset { "nv-chip nv-chip-active nv-mono text-[0.68rem]" } else { "nv-chip nv-mono text-[0.68rem]" },
                                                onclick: move |_| ollama_model.set(preset.to_string()),
                                                "{preset}"
                                            }
                                        }
                                    }
                                }
                            }

                            label { class: "flex items-center gap-2 text-xs cursor-pointer",
                                input {
                                    r#type: "checkbox",
                                    checked: ollama_default(),
                                    onchange: move |e| ollama_default.set(e.checked()),
                                }
                                span { "Use Ollama as default model" }
                            }

                            if let Some(res) = tested {
                                TestResultBanner { result: res }
                            }

                            div { class: "flex items-center gap-2.5 pt-1",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-primary nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::Ollama),
                                    onclick: move |_| {
                                        let url_in = ollama_url();
                                        let model_in = ollama_model();
                                        let def = ollama_default();
                                        busy_kind.set(Some(ProviderKind::Ollama));
                                        spawn(async move {
                                            match save_provider_config(SaveProviderConfigInput {
                                                kind: ProviderKind::Ollama,
                                                display_name: "Ollama Local".into(),
                                                base_url: url_in,
                                                model_name: model_in,
                                                api_key: None,
                                                is_default: def,
                                            }).await {
                                                Ok(_) => {
                                                    configs_res.restart();
                                                    ui.notify("Ollama configuration saved");
                                                }
                                                Err(e) => ui.notify_error(e.to_string()),
                                            }
                                            busy_kind.set(None);
                                        });
                                    },
                                    "Save Ollama"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::Ollama),
                                    onclick: move |_| run_test(ProviderKind::Ollama),
                                    "Test Connection"
                                }
                            }
                        }
                    }
                }

                // 3. OpenAI-Compatible Endpoint
                {
                    let saved = find_saved(ProviderKind::OpenAiCompatible);
                    let tested = find_test(ProviderKind::OpenAiCompatible);
                    rsx! {
                        section { class: "nv-glass p-6 flex flex-col gap-4",
                            div { class: "flex items-start justify-between gap-3",
                                div {
                                    h2 { class: "text-lg font-semibold m-0", "OpenAI-Compatible Endpoint" }
                                    p { class: "text-xs mt-1 m-0", style: "color: var(--nv-text-muted);",
                                        "Works with LM Studio, llama.cpp server, vLLM, OpenRouter, or Groq."
                                    }
                                }
                                if let Some(ref s) = saved {
                                    if s.is_default {
                                        span { class: "nv-badge nv-badge-verified", "Default" }
                                    }
                                }
                            }

                            div { class: "flex flex-wrap items-center gap-1.5",
                                span { class: "nv-mono text-[0.68rem] uppercase opacity-60 mr-1", "Presets:" }
                                button {
                                    r#type: "button",
                                    class: "nv-chip text-[0.72rem]",
                                    onclick: move |_| {
                                        oai_name.set("LM Studio".into());
                                        oai_url.set("http://localhost:1234/v1".into());
                                        oai_model.set("local-model".into());
                                    },
                                    "LM Studio"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-chip text-[0.72rem]",
                                    onclick: move |_| {
                                        oai_name.set("llama.cpp server".into());
                                        oai_url.set("http://localhost:8081/v1".into());
                                        oai_model.set("default".into());
                                    },
                                    "llama.cpp"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-chip text-[0.72rem]",
                                    onclick: move |_| {
                                        oai_name.set("vLLM".into());
                                        oai_url.set("http://localhost:8000/v1".into());
                                        oai_model.set("Qwen/Qwen2.5-7B-Instruct".into());
                                    },
                                    "vLLM"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-chip text-[0.72rem]",
                                    onclick: move |_| {
                                        oai_name.set("OpenRouter".into());
                                        oai_url.set("https://openrouter.ai/api/v1".into());
                                        oai_model.set("anthropic/claude-3.5-sonnet".into());
                                    },
                                    "OpenRouter"
                                }
                            }

                            div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                                label { class: "flex flex-col gap-1.5 text-xs sm:col-span-2",
                                    span { style: "color: var(--nv-text-secondary);", "Endpoint Base URL (including /v1)" }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        value: "{oai_url}",
                                        placeholder: "http://localhost:1234/v1",
                                        oninput: move |e| oai_url.set(e.value()),
                                    }
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);", "Model ID" }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        value: "{oai_model}",
                                        placeholder: "qwen2.5-14b-instruct",
                                        oninput: move |e| oai_model.set(e.value()),
                                    }
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);",
                                        "API Key (optional for local) "
                                        if let Some(ref s) = saved {
                                            if let Some(ref hint) = s.key_hint {
                                                span { class: "nv-mono opacity-75", "({hint})" }
                                            }
                                        }
                                    }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        r#type: "password",
                                        placeholder: "sk-…",
                                        value: "{oai_key}",
                                        oninput: move |e| oai_key.set(e.value()),
                                    }
                                }
                            }

                            label { class: "flex items-center gap-2 text-xs cursor-pointer",
                                input {
                                    r#type: "checkbox",
                                    checked: oai_default(),
                                    onchange: move |e| oai_default.set(e.checked()),
                                }
                                span { "Use this endpoint as default model" }
                            }

                            if let Some(res) = tested {
                                TestResultBanner { result: res }
                            }

                            div { class: "flex items-center gap-2.5 pt-1",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-primary nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::OpenAiCompatible),
                                    onclick: move |_| {
                                        let name_in = oai_name();
                                        let url_in = oai_url();
                                        let model_in = oai_model();
                                        let key_in = oai_key();
                                        let def = oai_default();
                                        busy_kind.set(Some(ProviderKind::OpenAiCompatible));
                                        spawn(async move {
                                            match save_provider_config(SaveProviderConfigInput {
                                                kind: ProviderKind::OpenAiCompatible,
                                                display_name: name_in,
                                                base_url: url_in,
                                                model_name: model_in,
                                                api_key: if key_in.trim().is_empty() { None } else { Some(key_in) },
                                                is_default: def,
                                            }).await {
                                                Ok(_) => {
                                                    oai_key.set(String::new());
                                                    configs_res.restart();
                                                    ui.notify("OpenAI-compatible endpoint saved");
                                                }
                                                Err(e) => ui.notify_error(e.to_string()),
                                            }
                                            busy_kind.set(None);
                                        });
                                    },
                                    "Save Endpoint"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::OpenAiCompatible),
                                    onclick: move |_| run_test(ProviderKind::OpenAiCompatible),
                                    "Test Connection"
                                }
                            }
                        }
                    }
                }

                // 4. Firecrawl Web Evidence Engine
                {
                    let saved = find_saved(ProviderKind::Firecrawl);
                    let tested = find_test(ProviderKind::Firecrawl);
                    rsx! {
                        section { class: "nv-glass p-6 flex flex-col gap-4",
                            div { class: "flex items-start justify-between gap-3",
                                div {
                                    h2 { class: "text-lg font-semibold m-0", "Firecrawl Web Engine" }
                                    p { class: "text-xs mt-1 m-0", style: "color: var(--nv-text-muted);",
                                        "Powers URL scraping to clean Markdown and live web evidence retrieval during fact-checking. Supports hosted api.firecrawl.dev or self-hosted instances."
                                    }
                                }
                                span { class: "nv-tag nv-mono shrink-0 whitespace-nowrap", "REST v1" }
                            }

                            div { class: "flex flex-wrap items-center gap-1.5",
                                span { class: "nv-mono text-[0.68rem] uppercase opacity-60 mr-1", "Mode:" }
                                button {
                                    r#type: "button",
                                    class: if fc_url().contains("api.firecrawl.dev") { "nv-chip nv-chip-active text-[0.72rem]" } else { "nv-chip text-[0.72rem]" },
                                    onclick: move |_| fc_url.set("https://api.firecrawl.dev".into()),
                                    "Hosted API"
                                }
                                button {
                                    r#type: "button",
                                    class: if fc_url().contains("localhost:3002") || fc_url().contains("127.0.0.1:3002") { "nv-chip nv-chip-active text-[0.72rem]" } else { "nv-chip text-[0.72rem]" },
                                    onclick: move |_| fc_url.set("http://localhost:3002".into()),
                                    "Self-Hosted (localhost:3002)"
                                }
                            }

                            div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);", "Base URL" }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        value: "{fc_url}",
                                        placeholder: "https://api.firecrawl.dev",
                                        oninput: move |e| fc_url.set(e.value()),
                                    }
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);",
                                        "Firecrawl API Key "
                                        if let Some(ref s) = saved {
                                            if let Some(ref hint) = s.key_hint {
                                                span { class: "nv-mono opacity-75", "({hint})" }
                                            }
                                        }
                                    }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        r#type: "password",
                                        placeholder: "fc-… (optional for self-hosted)",
                                        value: "{fc_key}",
                                        oninput: move |e| fc_key.set(e.value()),
                                    }
                                }
                            }

                            if let Some(res) = tested {
                                TestResultBanner { result: res }
                            }

                            div { class: "flex items-center gap-2.5 pt-1",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-ember nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::Firecrawl),
                                    onclick: move |_| {
                                        let url_in = fc_url();
                                        let key_in = fc_key();
                                        busy_kind.set(Some(ProviderKind::Firecrawl));
                                        spawn(async move {
                                            match save_provider_config(SaveProviderConfigInput {
                                                kind: ProviderKind::Firecrawl,
                                                display_name: "Firecrawl".into(),
                                                base_url: url_in,
                                                model_name: "v1".into(),
                                                api_key: if key_in.trim().is_empty() { None } else { Some(key_in) },
                                                is_default: false,
                                            }).await {
                                                Ok(_) => {
                                                    fc_key.set(String::new());
                                                    configs_res.restart();
                                                    ui.notify("Firecrawl settings saved");
                                                }
                                                Err(e) => ui.notify_error(e.to_string()),
                                            }
                                            busy_kind.set(None);
                                        });
                                    },
                                    "Save Firecrawl"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm",
                                    disabled: busy_kind() == Some(ProviderKind::Firecrawl),
                                    onclick: move |_| run_test(ProviderKind::Firecrawl),
                                    "Test Reachability"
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
fn TestResultBanner(result: ProviderTestResult) -> Element {
    let style = if result.ok {
        "background: var(--nv-verified-soft); border-color: rgba(16,185,129,0.32);"
    } else {
        "background: var(--nv-disputed-soft); border-color: rgba(245,158,11,0.32);"
    };
    rsx! {
        div { class: "rounded-xl px-3.5 py-2 text-xs border nv-mono flex items-center justify-between gap-2", style: "{style}",
            span { class: "truncate", "{result.message}" }
            span { class: "opacity-75 shrink-0", "{result.latency_ms}ms" }
        }
    }
}
