use dioxus::prelude::*;
use neurovault_core::{GraphNode, VaultStats};
use neurovault_graph::{ColorMode, GraphFilter};

use crate::{
    canvas::GraphCanvas,
    components::StatusBadge,
    router::Route,
    server::api::{get_graph_snapshot, get_vault_stats},
    state::UiState,
    LOGO_ASSET,
};

#[component]
pub fn HomePage() -> Element {
    let ui = use_context::<UiState>();
    let lang = ui.lang();
    let is_dark = ui.is_dark();
    let reduced = *ui.reduced_motion.read();

    let graph_res = use_resource(move || async move { get_graph_snapshot().await });
    let stats_res = use_resource(move || async move { get_vault_stats().await });
    let mut preview_selected = use_signal(|| Option::<GraphNode>::None);
    let mut color_mode = use_signal(|| ColorMode::Status);
    let mut fit_tick = use_signal(|| 0u64);

    let snapshot = graph_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    let stats = stats_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or(VaultStats {
            total_items: 0,
            total_nodes: 0,
            total_edges: 0,
            verified_claims: 0,
            disputed_claims: 0,
            unchecked_items: 0,
        });

    rsx! {
        main { class: "nv-page-container flex flex-col gap-9",
            // Hero Split: Clear Product Thesis + Live Interactive Force Graph
            section { class: "grid grid-cols-1 lg:grid-cols-12 gap-5 sm:gap-6 items-stretch pt-1 sm:pt-2",
                div { class: "lg:col-span-5 nv-glass p-5 sm:p-8 flex flex-col justify-between gap-6 sm:gap-7",
                    div { class: "flex flex-col gap-5",
                        div { class: "flex items-center gap-3.5",
                            div { class: "nv-logo-crest nv-logo-crest-lg",
                                img { src: LOGO_ASSET, alt: "Kon" }
                            }
                            div { class: "flex flex-col gap-0.5",
                                span { class: "text-base font-semibold tracking-[-0.02em]",
                                    "Kon"
                                }
                                span { class: "text-xs", style: "color: var(--nv-text-muted);",
                                    {lang.t(
                                        "Knowledge Vault · Graph · Fact Checker",
                                        "မှတ်စုသိုလှောင်ရုံ · ဂရပ် · အချက်အလက် စစ်ဆေးစနစ်",
                                    )}
                                }
                            }
                        }

                        if lang.is_my() {
                            h1 { class: "nv-serif m-0",
                                "သင်ဖတ်ရှုလေ့လာသမျှကို "
                                span { class: "whitespace-nowrap", style: "color: var(--nv-accent);", "အတည်ပြုပြီးသား" }
                                " ဗဟုသုတဂရပ်အဖြစ် တည်ဆောက်ပါ။"
                            }
                        } else {
                            h1 { class: "nv-serif text-[2.5rem] sm:text-[3.05rem] leading-[1.08] m-0",
                                "Turn what you read into a "
                                span { class: "italic", style: "color: var(--nv-accent);", "verified" }
                                " living graph."
                            }
                        }

                        p { class: "text-[0.95rem] leading-[1.7] m-0", style: "color: var(--nv-text-secondary);",
                            {lang.t(
                                "Save Markdown notes, web articles, and documents in one private vault. Connect ideas visually on an interactive graph, then verify claims against live primary sources with citations.",
                                "Markdown မှတ်စုများ၊ ဝဘ်ဆောင်းပါးများနှင့် ဖိုင်များကို တစ်နေရာတည်းတွင် စုစည်းသိမ်းဆည်းပါ။ အတွေးအခေါ်များကို ဂရပ်ဖြင့် ချိတ်ဆက်ကြည့်ရှုပြီး အင်တာနက်မူရင်းရင်းမြစ်များဖြင့် တိုက်ရိုက်စစ်ဆေးနိုင်ပါသည်။",
                            )}
                        }
                    }

                    div { class: "flex flex-col gap-5",
                        div { class: "flex flex-wrap items-center gap-2.5",
                            Link { to: Route::Auth {}, class: "nv-btn nv-btn-primary px-5 py-2.5",
                                {lang.t("Start Your Vault", "အကောင့်ဖွင့်ရန်")}
                            }
                            Link { to: Route::Collection { edit: None }, class: "nv-btn px-4 py-2.5",
                                {lang.t("Open Notes", "မှတ်စုများကြည့်ရန်")}
                            }
                            Link { to: Route::Assistant {}, class: "nv-btn px-4 py-2.5",
                                {lang.t("Ask Assistant", "AI အကူသုံးရန်")}
                            }
                            Link { to: Route::Graph { node: None, q: None }, class: "nv-btn nv-btn-ghost px-3.5 py-2.5",
                                {lang.t("Full Graph →", "ဂရပ်အပြည့်ကြည့်ရန် →")}
                            }
                        }

                        // Quiet live telemetry strip
                        div { class: "grid grid-cols-3 gap-3 pt-4 border-t", style: "border-color: var(--nv-border);",
                            div {
                                div { class: "nv-mono text-xl font-semibold nv-tabular", "{stats.total_items}" }
                                div { class: "text-xs mt-0.5", style: "color: var(--nv-text-muted);",
                                    {lang.t("Notes & Sources", "မှတ်စုနှင့် ရင်းမြစ်")}
                                }
                            }
                            div {
                                div { class: "nv-mono text-xl font-semibold nv-tabular", "{stats.total_nodes}/{stats.total_edges}" }
                                div { class: "text-xs mt-0.5", style: "color: var(--nv-text-muted);",
                                    {lang.t("Nodes / Links", "အမှတ် / အချိတ်")}
                                }
                            }
                            div {
                                div { class: "nv-mono text-xl font-semibold nv-tabular", style: "color: var(--nv-verified);", "{stats.verified_claims}" }
                                div { class: "text-xs mt-0.5", style: "color: var(--nv-text-muted);",
                                    {lang.t("Verified Claims", "အတည်ပြုပြီး")}
                                }
                            }
                        }
                    }
                }

                // Live Interactive Knowledge Graph Preview
                div { class: "lg:col-span-7 nv-glass p-4 sm:p-5 flex flex-col gap-3",
                    div { class: "flex flex-wrap items-center justify-between gap-2 px-1",
                        div { class: "flex flex-wrap items-center gap-2.5",
                            span { class: "nv-dot", style: "background: var(--nv-verified);" }
                            span { class: "text-sm font-medium",
                                {lang.t("Live Vault Graph", "တိုက်ရိုက် ဗဟုသုတဂရပ်")}
                            }
                            span { class: "text-xs opacity-65",
                                {lang.t(
                                    "Drag nodes · Scroll to zoom · Click to inspect",
                                    "ဆွဲရွှေ့နိုင် · ချဲ့/ချုံ့နိုင် · နှိပ်၍ကြည့်နိုင်",
                                )}
                            }
                        }
                        div { class: "flex items-center gap-2",
                            div { class: "nv-seg",
                                button {
                                    r#type: "button",
                                    class: if color_mode() == ColorMode::Status { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                    onclick: move |_| color_mode.set(ColorMode::Status),
                                    {lang.t("By Status", "အခြေအနေအလိုက်")}
                                }
                                button {
                                    r#type: "button",
                                    class: if color_mode() == ColorMode::Type { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                    onclick: move |_| color_mode.set(ColorMode::Type),
                                    {lang.t("By Type", "အမျိုးအစားအလိုက်")}
                                }
                            }
                            button {
                                r#type: "button",
                                class: "nv-btn nv-btn-sm",
                                onclick: move |_| fit_tick.set(fit_tick() + 1),
                                {lang.t("Fit", "ချိန်ညှိ")}
                            }
                        }
                    }

                    div { class: "relative rounded-[18px] border overflow-hidden", style: "border-color: var(--nv-border); background: var(--nv-glass-subtle);",
                        if snapshot.nodes.is_empty() {
                            div { class: "h-[300px] sm:h-[380px] lg:h-[430px] flex items-center justify-center text-sm opacity-70",
                                {lang.t("Loading knowledge graph…", "ဗဟုသုတဂရပ်ကို ဖွင့်နေပါသည်…")}
                            }
                        } else {
                            GraphCanvas {
                                canvas_id: "nv-home-preview-graph".to_string(),
                                snapshot: snapshot.clone(),
                                filter: GraphFilter::default(),
                                color_mode: color_mode(),
                                is_dark,
                                is_cyberpunk: ui.is_cyberpunk(),
                                reduced_motion: reduced,
                                height_class: "h-[300px] sm:h-[380px] lg:h-[430px]".to_string(),
                                fit_trigger: fit_tick(),
                                reheat_trigger: 0,
                                on_select: move |node| preview_selected.set(node),
                            }
                        }

                        // Legend strip bottom-left
                        div { class: "absolute bottom-3 left-3 nv-glass-strong px-3 py-1.5 rounded-xl flex flex-wrap items-center gap-3 text-[0.72rem]",
                            span { class: "flex items-center gap-1.5",
                                span { class: "nv-dot", style: "background: #10B981;" }
                                {lang.t("Verified", "အတည်ပြုပြီး")}
                            }
                            span { class: "flex items-center gap-1.5",
                                span { class: "nv-dot", style: "background: #F59E0B;" }
                                {lang.t("Disputed", "ကွဲလွဲချက်ရှိ")}
                            }
                            span { class: "flex items-center gap-1.5",
                                span { class: "nv-dot", style: "background: #94A3B8;" }
                                {lang.t("Unchecked", "မစစ်ဆေးရသေး")}
                            }
                        }

                        // Compact floating inspector when user clicks a node in preview
                        if let Some(node) = preview_selected.read().clone() {
                            div { class: "absolute inset-x-3 top-3 sm:inset-auto sm:top-3 sm:right-3 sm:max-w-[270px] nv-glass-strong p-3.5 rounded-2xl flex flex-col gap-2",
                                div { class: "flex items-start justify-between gap-2",
                                    span { class: "text-sm font-semibold leading-snug", "{node.label}" }
                                    button {
                                        r#type: "button",
                                        class: "nv-btn nv-btn-sm nv-btn-ghost px-1.5 py-0.5",
                                        "aria-label": lang.t("Close preview", "အကြိုကြည့်ရှုမှု ပိတ်ရန်"),
                                        onclick: move |_| preview_selected.set(None),
                                        "×"
                                    }
                                }
                                div { class: "flex items-center gap-2",
                                    StatusBadge { status: node.verification_status }
                                    span { class: "text-xs nv-mono opacity-65",
                                        if lang.is_my() {
                                            "အချိတ် {node.degree} ခု"
                                        } else {
                                            "{node.degree} links"
                                        }
                                    }
                                }
                                if let Some(summary) = node.summary {
                                    p { class: "text-xs leading-relaxed m-0", style: "color: var(--nv-text-secondary);",
                                        "{summary}"
                                    }
                                }
                                Link {
                                    to: Route::Graph {
                                        node: Some(node.id.to_string()),
                                        q: None,
                                    },
                                    class: "text-xs font-medium no-underline",
                                    style: "color: var(--nv-accent);",
                                    {lang.t("Inspect in full graph →", "ဂရပ်အပြည့်တွင် ကြည့်ရန် →")}
                                }
                            }
                        }
                    }
                }
            }

            // Four Core Capabilities (clean headings, zero decorative kickers or numbers)
            section { class: "grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4",
                FeatureCard {
                    title: lang.t("Notes, Links & Files", "မှတ်စု၊ လင့်ခ်နှင့် ဖိုင်များ"),
                    body: lang.t(
                        "Write Markdown with live preview and [[wikilinks]], clip web pages, or import Obsidian .zip vaults, PDF, Word, HTML, CSV, and JSON files.",
                        "Markdown နှင့် [[wikilinks]] များဖြင့် မှတ်စုရေးပါ။ ဝဘ်စာမျက်နှာများ၊ Obsidian .zip ဖိုင်များနှင့် PDF, Word, CSV ဖိုင်များကို တိုက်ရိုက်သွင်းနိုင်ပါသည်။",
                    ),
                    route: Route::Collection { edit: None },
                    cta: lang.t("Open Notes", "မှတ်စုများ ဖွင့်ရန်"),
                }
                FeatureCard {
                    title: lang.t("Interactive Knowledge Graph", "ချိတ်ဆက်နိုင်သော ဗဟုသုတဂရပ်"),
                    body: lang.t(
                        "Create standalone concepts, connect any two nodes visually with Shift + Drag, filter by tag or verification status, and explore local neighborhoods.",
                        "အယူအဆအသစ်များ ထည့်သွင်းပြီး Shift + Drag ဖြင့် မည်သည့်အမှတ်နှစ်ခုကိုမဆို ချိတ်ဆက်ပါ။ တဂ်နှင့် စစ်ဆေးမှုအခြေအနေအလိုက် စစ်ထုတ်ကြည့်ရှုနိုင်ပါသည်။",
                    ),
                    route: Route::Graph { node: None, q: None },
                    cta: lang.t("Open Graph", "ဂရပ် ဖွင့်ရန်"),
                }
                FeatureCard {
                    title: lang.t("Smart Fact Verification", "အချက်အလက် စစ်ဆေးရေး"),
                    body: lang.t(
                        "Check claims against Wikipedia, Crossref, and live web sources with zero AI tokens, or turn on AI synthesis for deep claim-by-claim audits.",
                        "AI Key မလိုဘဲ (0 Token ဖြင့်) Wikipedia, Crossref နှင့် ဝဘ်ရင်းမြစ်များမှ တိုက်ရိုက်စစ်ဆေးနိုင်ပြီး AI ဖြင့်လည်း အသေးစိတ်ခွဲခြမ်းစိတ်ဖြာနိုင်ပါသည်။",
                    ),
                    route: Route::Verify { item: None },
                    cta: lang.t("Verify a Claim", "အချက်အလက် စစ်ဆေးရန်"),
                }
                FeatureCard {
                    title: lang.t("Your Own AI & Copilot", "ကိုယ်ပိုင် AI နှင့် Copilot"),
                    body: lang.t(
                        "Connect Google Gemini, local Ollama, or any OpenAI-compatible server. Your API keys stay encrypted and never leave the server.",
                        "Google Gemini၊ ကိုယ်ပိုင် Ollama သို့မဟုတ် OpenAI-compatible မော်ဒယ်များကို ချိတ်ဆက်သုံးနိုင်ပြီး သင့် API Key များကို လုံခြုံစွာ ကုဒ်ဝှက်သိမ်းဆည်းထားပါသည်။",
                    ),
                    route: Route::Settings {},
                    cta: lang.t("Configure AI", "AI ဆက်တင် ပြင်ဆင်ရန်"),
                }
            }
        }
    }
}

#[component]
fn FeatureCard(
    title: &'static str,
    body: &'static str,
    route: Route,
    cta: &'static str,
) -> Element {
    rsx! {
        div { class: "nv-glass nv-glass-interactive p-6 flex flex-col justify-between gap-4",
            div { class: "flex flex-col gap-2.5",
                h2 { class: "text-[1.05rem] font-semibold tracking-[-0.015em] m-0",
                    "{title}"
                }
                p { class: "text-[0.86rem] leading-[1.68] m-0", style: "color: var(--nv-text-secondary);",
                    "{body}"
                }
            }
            Link { to: route, class: "text-xs font-medium no-underline", style: "color: var(--nv-accent);",
                "{cta} →"
            }
        }
    }
}
