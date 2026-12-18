use dioxus::prelude::*;
use neurovault_core::{KnowledgeItem, ThemePreference};

use crate::{
    router::Route,
    server::api::{list_knowledge_items, update_user_preferences},
    state::UiState,
};

#[derive(Clone)]
enum PaletteAction {
    Navigate(Route),
    ToggleTheme,
    ToggleMotion,
}

#[derive(Clone)]
struct PaletteEntry {
    group: &'static str,
    title: String,
    subtitle: String,
    action: PaletteAction,
}

#[component]
pub fn CommandPalette() -> Element {
    let mut ui = use_context::<UiState>();
    let nav = use_navigator();
    let is_open = *ui.command_palette_open.read();

    let mut query = use_signal(String::new);
    let mut active_idx = use_signal(|| 0usize);
    let mut items_res = use_resource(move || async move { list_knowledge_items().await });

    // Refresh vault items whenever palette opens
    use_effect(move || {
        if *ui.command_palette_open.read() {
            query.set(String::new());
            active_idx.set(0);
            items_res.restart();
        }
    });

    if !is_open {
        return rsx! {};
    }

    let items: Vec<KnowledgeItem> = items_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();

    let q = query().trim().to_ascii_lowercase();
    let mut entries: Vec<PaletteEntry> = Vec::new();

    // Quick actions
    let quick_actions = [
        PaletteEntry {
            group: "Actions",
            title: "New Markdown Note".into(),
            subtitle: "Open Collection editor".into(),
            action: PaletteAction::Navigate(Route::Collection {
                edit: Some("new".into()),
            }),
        },
        PaletteEntry {
            group: "Actions",
            title: "Open Knowledge Graph".into(),
            subtitle: "Full-screen Obsidian-style canvas".into(),
            action: PaletteAction::Navigate(Route::Graph {
                node: None,
                q: None,
            }),
        },
        PaletteEntry {
            group: "Actions",
            title: "Run Fact Verification".into(),
            subtitle: "Smart Web Search (with or without AI)".into(),
            action: PaletteAction::Navigate(Route::Verify { item: None }),
        },
        PaletteEntry {
            group: "Actions",
            title: "Open Kon Assistant & Copilot".into(),
            subtitle: "Vault Q&A, Claim Audit & Copilot Auto-Control".into(),
            action: PaletteAction::Navigate(Route::Assistant {}),
        },
        PaletteEntry {
            group: "Actions",
            title: match ui.theme_attr() {
                "midnight" => "Switch to Yellow Cyberpunk Theme".into(),
                "cyberpunk" => "Switch to Light Theme".into(),
                _ => "Switch to Midnight Theme".into(),
            },
            subtitle: "Cycle Midnight → Yellow Cyberpunk → Light".into(),
            action: PaletteAction::ToggleTheme,
        },
        PaletteEntry {
            group: "Actions",
            title: if *ui.reduced_motion.read() {
                "Enable Neural Background Motion".into()
            } else {
                "Calm Background Animation (Reduced Motion)".into()
            },
            subtitle: "Toggle neural canvas physics".into(),
            action: PaletteAction::ToggleMotion,
        },
        PaletteEntry {
            group: "Actions",
            title: "AI Providers & Firecrawl Settings".into(),
            subtitle: "Configure Gemini, Ollama, OpenAI-compatible, Firecrawl".into(),
            action: PaletteAction::Navigate(Route::Settings {}),
        },
    ];

    for act in quick_actions {
        if q.is_empty()
            || act.title.to_ascii_lowercase().contains(&q)
            || act.subtitle.to_ascii_lowercase().contains(&q)
        {
            entries.push(act);
        }
    }

    // Vault notes matching search
    for item in items {
        let hit_title = item.title.to_ascii_lowercase().contains(&q);
        let hit_tag = item
            .tags
            .iter()
            .any(|t| t.to_ascii_lowercase().contains(&q));
        let hit_src = item
            .source_label
            .as_deref()
            .map(|s| s.to_ascii_lowercase().contains(&q))
            .unwrap_or(false);
        if q.is_empty() || hit_title || hit_tag || hit_src {
            let tag_str = if item.tags.is_empty() {
                item.verification_status.as_str().to_string()
            } else {
                format!(
                    "{} · #{}",
                    item.verification_status.as_str(),
                    item.tags.join(" #")
                )
            };
            entries.push(PaletteEntry {
                group: "Notes",
                title: item.title.clone(),
                subtitle: tag_str,
                action: PaletteAction::Navigate(Route::Collection {
                    edit: Some(item.id.to_string()),
                }),
            });
        }
        if entries.len() >= 18 {
            break;
        }
    }

    let count = entries.len();
    let clamped_idx = if count == 0 {
        0
    } else {
        active_idx().min(count - 1)
    };

    let mut run_action = move |action: PaletteAction| {
        ui.command_palette_open.set(false);
        match action {
            PaletteAction::Navigate(route) => {
                nav.push(route);
            }
            PaletteAction::ToggleTheme => {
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
            }
            PaletteAction::ToggleMotion => {
                let next_rm = !*ui.reduced_motion.read();
                ui.reduced_motion.set(next_rm);
                let th = *ui.theme.read();
                spawn(async move {
                    let _ = update_user_preferences(th, next_rm).await;
                });
            }
        }
    };

    let entries_for_key = entries.clone();

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-start justify-center pt-[12vh] px-4",
            style: "background: rgba(3, 6, 14, 0.56); backdrop-filter: blur(6px);",
            onclick: move |_| ui.command_palette_open.set(false),
            div {
                class: "w-full max-w-[580px] nv-glass-strong p-3 flex flex-col gap-2.5",
                role: "dialog",
                "aria-label": "Command Palette",
                onclick: move |evt| evt.stop_propagation(),

                div { class: "flex items-center gap-2 px-1",
                    input {
                        class: "nv-input text-sm border-none shadow-none bg-transparent py-2",
                        r#type: "search",
                        autofocus: true,
                        placeholder: "Jump to a note, tag, or command…",
                        value: "{query}",
                        oninput: move |e| {
                            query.set(e.value());
                            active_idx.set(0);
                        },
                        onkeydown: move |evt: KeyboardEvent| {
                            match evt.key() {
                                Key::Escape => {
                                    evt.prevent_default();
                                    ui.command_palette_open.set(false);
                                }
                                Key::ArrowDown => {
                                    evt.prevent_default();
                                    if !entries_for_key.is_empty() {
                                        active_idx.set((active_idx() + 1) % entries_for_key.len());
                                    }
                                }
                                Key::ArrowUp => {
                                    evt.prevent_default();
                                    if !entries_for_key.is_empty() {
                                        let len = entries_for_key.len();
                                        active_idx.set((active_idx() + len - 1) % len);
                                    }
                                }
                                Key::Enter => {
                                    evt.prevent_default();
                                    if let Some(entry) = entries_for_key.get(clamped_idx) {
                                        run_action(entry.action.clone());
                                    }
                                }
                                _ => {}
                            }
                        },
                    }
                    span { class: "nv-tag nv-mono text-[0.68rem] shrink-0", "ESC" }
                }

                div { class: "h-px w-full", style: "background: var(--nv-border);" }

                div { class: "max-h-[360px] overflow-y-auto flex flex-col gap-1 pr-0.5",
                    if entries.is_empty() {
                        div { class: "py-8 text-center text-xs", style: "color: var(--nv-text-muted);",
                            "No matching notes or commands"
                        }
                    } else {
                        for (idx, entry) in entries.into_iter().enumerate() {
                            {
                                let is_sel = idx == clamped_idx;
                                let action = entry.action.clone();
                                rsx! {
                                    button {
                                        key: "{idx}-{entry.title}",
                                        r#type: "button",
                                        class: "w-full text-left px-3 py-2.5 rounded-xl flex items-center justify-between gap-3 cursor-pointer border transition-colors",
                                        style: if is_sel {
                                            "background: var(--nv-seg-active-bg); border-color: var(--nv-seg-active-border);"
                                        } else {
                                            "background: transparent; border-color: transparent;"
                                        },
                                        onmouseenter: move |_| active_idx.set(idx),
                                        onclick: move |_| run_action(action.clone()),
                                        div { class: "min-w-0 flex flex-col",
                                            span { class: "text-sm font-medium truncate", "{entry.title}" }
                                            span { class: "text-xs truncate", style: "color: var(--nv-text-muted);", "{entry.subtitle}" }
                                        }
                                        span { class: "nv-mono text-[0.68rem] uppercase tracking-wider shrink-0", style: "color: var(--nv-text-muted);",
                                            "{entry.group}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "flex items-center justify-between px-2 pt-1 text-[0.7rem] nv-mono", style: "color: var(--nv-text-muted);",
                    span { "↑↓ navigate · ↵ open · esc close" }
                    span { "⌘K / Ctrl+K" }
                }
            }
        }
    }
}
