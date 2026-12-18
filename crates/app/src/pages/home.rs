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
        main { class: "nv-page-container flex flex-col gap-10",
            // Hero Split: Editorial Thesis + Live Interactive Force Graph
            section { class: "grid grid-cols-1 lg:grid-cols-12 gap-6 items-stretch pt-2",
                div { class: "lg:col-span-5 nv-glass p-7 sm:p-9 flex flex-col justify-between gap-7",
                    div { class: "flex flex-col gap-5",
                        div { class: "flex items-center gap-3.5",
                            div { class: "nv-logo-crest nv-logo-crest-lg",
                                img { src: LOGO_ASSET, alt: "Kon crest" }
                            }
                            div {
                                div { class: "nv-mono text-[0.72rem] uppercase tracking-[0.16em] opacity-65",
                                    "Knowledge Collector · Fact Engine"
                                }
                                div { class: "text-sm font-medium mt-0.5",
                                    "Rust · Dioxus · Obsidian-Compatible"
                                }
                            }
                        }

                        h1 { class: "nv-serif text-[2.6rem] sm:text-[3.15rem] leading-[1.06] m-0",
                            "Turn what you read into a "
                            span { class: "italic", style: "color: var(--nv-accent);", "verified" }
                            " living graph."
                        }

                        p { class: "text-[0.96rem] leading-[1.68] m-0", style: "color: var(--nv-text-secondary);",
                            "Capture Markdown notes, clipped papers, and documents in one local-first vault. Map concepts and [[wikilinks]] on a Rust-powered force canvas, then audit atomic claims against live primary sources with timestamped citations."
                        }
                    }

                    div { class: "flex flex-col gap-4",
                        div { class: "flex flex-wrap items-center gap-3",
                            Link { to: Route::Auth {}, class: "nv-btn nv-btn-primary px-5 py-2.5",
                                "Create Vault"
                            }
                            Link { to: Route::Collection { edit: None }, class: "nv-btn px-5 py-2.5",
                                "Explore Collection"
                            }
                            Link { to: Route::Assistant {}, class: "nv-btn px-4 py-2.5",
                                "Kon Assistant"
                            }
                            Link { to: Route::Graph { node: None, q: None }, class: "nv-btn nv-btn-ghost px-4 py-2.5",
                                "Full Graph →"
                            }
                        }

                        // Quiet live telemetry strip
                        div { class: "grid grid-cols-3 gap-3 pt-4 border-t", style: "border-color: var(--nv-border);",
                            div {
                                div { class: "nv-mono text-xl font-semibold nv-tabular", "{stats.total_items}" }
                                div { class: "text-xs mt-0.5", style: "color: var(--nv-text-muted);", "Notes & Sources" }
                            }
                            div {
                                div { class: "nv-mono text-xl font-semibold nv-tabular", "{stats.total_nodes}/{stats.total_edges}" }
                                div { class: "text-xs mt-0.5", style: "color: var(--nv-text-muted);", "Nodes / Links" }
                            }
                            div {
                                div { class: "nv-mono text-xl font-semibold nv-tabular", style: "color: var(--nv-verified);", "{stats.verified_claims}" }
                                div { class: "text-xs mt-0.5", style: "color: var(--nv-text-muted);", "Verified Claims" }
                            }
                        }
                    }
                }

                // Live Interactive Knowledge Graph Preview
                div { class: "lg:col-span-7 nv-glass p-4 sm:p-5 flex flex-col gap-3",
                    div { class: "flex flex-wrap items-center justify-between gap-2 px-1",
                        div { class: "flex items-center gap-2.5",
                            span { class: "nv-dot", style: "background: var(--nv-verified);" }
                            span { class: "text-sm font-medium", "Live Vault Graph" }
                            span { class: "text-xs nv-mono opacity-60",
                                "Drag nodes · Scroll to zoom · Click to inspect"
                            }
                        }
                        div { class: "flex items-center gap-2",
                            div { class: "nv-seg",
                                button {
                                    r#type: "button",
                                    class: if color_mode() == ColorMode::Status { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                    onclick: move |_| color_mode.set(ColorMode::Status),
                                    "By Status"
                                }
                                button {
                                    r#type: "button",
                                    class: if color_mode() == ColorMode::Type { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                    onclick: move |_| color_mode.set(ColorMode::Type),
                                    "By Type"
                                }
                            }
                            button {
                                r#type: "button",
                                class: "nv-btn nv-btn-sm",
                                onclick: move |_| fit_tick.set(fit_tick() + 1),
                                "Fit"
                            }
                        }
                    }

                    div { class: "relative rounded-[18px] border overflow-hidden", style: "border-color: var(--nv-border); background: var(--nv-glass-subtle);",
                        if snapshot.nodes.is_empty() {
                            div { class: "h-[430px] flex items-center justify-center text-sm opacity-70",
                                "Loading knowledge graph…"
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
                                height_class: "h-[430px]".to_string(),
                                fit_trigger: fit_tick(),
                                reheat_trigger: 0,
                                on_select: move |node| preview_selected.set(node),
                            }
                        }

                        // Legend strip bottom-left
                        div { class: "absolute bottom-3 left-3 nv-glass-strong px-3 py-1.5 rounded-xl flex items-center gap-3 text-[0.72rem] nv-mono",
                            span { class: "flex items-center gap-1.5",
                                span { class: "nv-dot", style: "background: #10B981;" }
                                "Verified"
                            }
                            span { class: "flex items-center gap-1.5",
                                span { class: "nv-dot", style: "background: #F59E0B;" }
                                "Disputed"
                            }
                            span { class: "flex items-center gap-1.5",
                                span { class: "nv-dot", style: "background: #94A3B8;" }
                                "Unchecked"
                            }
                        }

                        // Compact floating inspector pill when user clicks a node in preview
                        if let Some(node) = preview_selected.read().clone() {
                            div { class: "absolute top-3 right-3 max-w-[270px] nv-glass-strong p-3.5 rounded-2xl flex flex-col gap-2",
                                div { class: "flex items-start justify-between gap-2",
                                    span { class: "text-sm font-semibold leading-snug", "{node.label}" }
                                    button {
                                        r#type: "button",
                                        class: "nv-btn nv-btn-sm nv-btn-ghost px-1.5 py-0.5",
                                        onclick: move |_| preview_selected.set(None),
                                        "×"
                                    }
                                }
                                div { class: "flex items-center gap-2",
                                    StatusBadge { status: node.verification_status }
                                    span { class: "text-xs nv-mono opacity-65", "{node.degree} links" }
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
                                    "Inspect in full graph →"
                                }
                            }
                        }
                    }
                }
            }

            // Four Grounded Architectural Capabilities (concise, substantive, zero fluff)
            section { class: "grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4",
                FeatureCard {
                    eyebrow: "01 · Capture",
                    title: "Notes, Links & Vaults",
                    body: "Write Markdown with live preview and [[wikilinks]], clip web pages via Firecrawl, or import Obsidian .zip vaults, PDF, DOCX, HTML, CSV, and JSON.",
                    route: Route::Collection { edit: None },
                    cta: "Open Collection",
                }
                FeatureCard {
                    eyebrow: "02 · Topology",
                    title: "Rust Force-Directed Graph",
                    body: "Barnes-Hut O(N log N) physics and spatial-grid hit-testing compiled to WebAssembly. Inspect local neighborhoods, backlinks, and verification clusters.",
                    route: Route::Graph { node: None, q: None },
                    cta: "Open Graph",
                }
                FeatureCard {
                    eyebrow: "03 · Provenance",
                    title: "Claim-Level Fact Checking",
                    body: "Decompose notes into atomic claims, gather primary web evidence with Firecrawl, compare via your chosen model, and keep timestamped audit logs.",
                    route: Route::Verify { item: None },
                    cta: "Open Verifier",
                }
                FeatureCard {
                    eyebrow: "04 · Sovereignty",
                    title: "Pluggable Local or Cloud AI",
                    body: "Bring Google Gemini, local Ollama, or any OpenAI-compatible server (LM Studio, llama.cpp, vLLM, OpenRouter). Keys are ChaCha20-Poly1305 encrypted.",
                    route: Route::Settings {},
                    cta: "Configure Models",
                }
            }
        }
    }
}

#[component]
fn FeatureCard(
    eyebrow: &'static str,
    title: &'static str,
    body: &'static str,
    route: Route,
    cta: &'static str,
) -> Element {
    rsx! {
        div { class: "nv-glass nv-glass-interactive p-6 flex flex-col justify-between gap-4",
            div { class: "flex flex-col gap-2.5",
                span { class: "nv-mono text-[0.7rem] uppercase tracking-[0.14em]", style: "color: var(--nv-text-muted);",
                    "{eyebrow}"
                }
                h2 { class: "text-[1.06rem] font-semibold tracking-[-0.015em] m-0",
                    "{title}"
                }
                p { class: "text-[0.86rem] leading-[1.6] m-0", style: "color: var(--nv-text-secondary);",
                    "{body}"
                }
            }
            Link { to: route, class: "text-xs font-medium no-underline", style: "color: var(--nv-accent);",
                "{cta} →"
            }
        }
    }
}
