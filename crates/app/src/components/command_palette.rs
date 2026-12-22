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
    ToggleLanguage,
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
    let lang = ui.lang();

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

    let q = query().trim().to_lowercase();
    let mut entries: Vec<PaletteEntry> = Vec::new();
    let grp_actions = lang.t("Actions", "လုပ်ဆောင်ချက်");
    let grp_notes = lang.t("Notes", "မှတ်စု");

    // Quick actions
    let quick_actions = [
        PaletteEntry {
            group: grp_actions,
            title: lang.t("New Markdown Note", "မှတ်စုအသစ် ရေးရန်").into(),
            subtitle: lang
                .t("Open the note editor", "မှတ်စု တည်းဖြတ်စာမျက်နှာ ဖွင့်ရန်")
                .into(),
            action: PaletteAction::Navigate(Route::Collection {
                edit: Some("new".into()),
            }),
        },
        PaletteEntry {
            group: grp_actions,
            title: lang.t("Open Knowledge Graph", "ဗဟုသုတ ဂရပ် ဖွင့်ရန်").into(),
            subtitle: lang
                .t(
                    "Explore and connect nodes visually",
                    "အချက်အလက်များကို ဂရပ်ဖြင့် ချိတ်ဆက်ကြည့်ရှုရန်",
                )
                .into(),
            action: PaletteAction::Navigate(Route::Graph {
                node: None,
                q: None,
            }),
        },
        PaletteEntry {
            group: grp_actions,
            title: lang.t("Verify Facts & Claims", "အချက်အလက် စစ်ဆေးရန်").into(),
            subtitle: lang
                .t(
                    "Smart web search with or without AI",
                    "AI ပါဝင်/မပါဝင်ဘဲ အင်တာနက်ရင်းမြစ်များဖြင့် စစ်ဆေးရန်",
                )
                .into(),
            action: PaletteAction::Navigate(Route::Verify { item: None }),
        },
        PaletteEntry {
            group: grp_actions,
            title: lang.t("Open Kon Assistant", "Kon AI အကူ ဖွင့်ရန်").into(),
            subtitle: lang
                .t(
                    "Ask your notes, audit claims, or use Copilot",
                    "မှတ်စုများမေးမြန်းရန်၊ စစ်ဆေးရန်နှင့် Copilot သုံးရန်",
                )
                .into(),
            action: PaletteAction::Navigate(Route::Assistant {}),
        },
        PaletteEntry {
            group: grp_actions,
            title: if lang.is_my() {
                "Switch Language to English".into()
            } else {
                "ဘာသာစကားကို မြန်မာသို့ ပြောင်းရန် (Burmese)".into()
            },
            subtitle: lang
                .t(
                    "Toggle English and Burmese UI",
                    "အင်္ဂလိပ်နှင့် မြန်မာ ဘာသာပြောင်းရန်",
                )
                .into(),
            action: PaletteAction::ToggleLanguage,
        },
        PaletteEntry {
            group: grp_actions,
            title: match ui.theme_attr() {
                "midnight" => lang
                    .t("Switch to Yellow Cyberpunk Theme", "ဆိုက်ဘာ အဝါရောင်သို့ ပြောင်းရန်")
                    .into(),
                "cyberpunk" => lang
                    .t("Switch to Light Theme", "အလင်းအရောင်သို့ ပြောင်းရန်")
                    .into(),
                _ => lang
                    .t("Switch to Midnight Theme", "ညအမှောင်အရောင်သို့ ပြောင်းရန်")
                    .into(),
            },
            subtitle: lang
                .t(
                    "Cycle Midnight → Cyberpunk → Light",
                    "ညအမှောင် → ဆိုက်ဘာ → အလင်း အရောင်ပြောင်းရန်",
                )
                .into(),
            action: PaletteAction::ToggleTheme,
        },
        PaletteEntry {
            group: grp_actions,
            title: if *ui.reduced_motion.read() {
                lang.t("Enable Background Motion", "နောက်ခံလှုပ်ရှားမှု ပြန်ဖွင့်ရန်")
                    .into()
            } else {
                lang.t("Pause Background Motion", "နောက်ခံလှုပ်ရှားမှု ရပ်ထားရန်")
                    .into()
            },
            subtitle: lang
                .t("Toggle background animation", "နောက်ခံ အန်နီမေးရှင်း အဖွင့်/အပိတ်")
                .into(),
            action: PaletteAction::ToggleMotion,
        },
        PaletteEntry {
            group: grp_actions,
            title: lang.t("Open Settings", "ဆက်တင်များ ဖွင့်ရန်").into(),
            subtitle: lang
                .t(
                    "Configure AI models, Firecrawl, theme, and language",
                    "AI မော်ဒယ်၊ Firecrawl၊ အရောင်နှင့် ဘာသာစကား ပြင်ဆင်ရန်",
                )
                .into(),
            action: PaletteAction::Navigate(Route::Settings {}),
        },
    ];

    for act in quick_actions {
        if q.is_empty()
            || act.title.to_lowercase().contains(&q)
            || act.subtitle.to_lowercase().contains(&q)
        {
            entries.push(act);
        }
    }

    // Vault notes matching search
    for item in items {
        let hit_title = item.title.to_lowercase().contains(&q);
        let hit_tag = item.tags.iter().any(|t| t.to_lowercase().contains(&q));
        let hit_src = item
            .source_label
            .as_deref()
            .map(|s| s.to_lowercase().contains(&q))
            .unwrap_or(false);
        if q.is_empty() || hit_title || hit_tag || hit_src {
            let status_txt = lang.status_label(item.verification_status);
            let tag_str = if item.tags.is_empty() {
                status_txt.to_string()
            } else {
                format!("{status_txt} · #{}", item.tags.join(" #"))
            };
            entries.push(PaletteEntry {
                group: grp_notes,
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
            PaletteAction::ToggleLanguage => {
                let next = ui.lang().toggle();
                ui.set_lang(next);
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
                "aria-label": lang.t("Quick Search & Commands", "အမြန်ရှာဖွေမှုနှင့် လုပ်ဆောင်ချက်များ"),
                onclick: move |evt| evt.stop_propagation(),

                div { class: "flex items-center gap-2 px-1",
                    input {
                        class: "nv-input text-sm border-none shadow-none bg-transparent py-2",
                        r#type: "search",
                        autofocus: true,
                        placeholder: lang.t("Search notes, tags, or commands…", "မှတ်စု၊ တဂ် သို့မဟုတ် လုပ်ဆောင်ချက် ရှာရန်…"),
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
                            {lang.t("No matching notes or commands", "ကိုက်ညီသော မှတ်စု သို့မဟုတ် လုပ်ဆောင်ချက် မတွေ့ပါ")}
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
                    span { {lang.t("↑↓ navigate · ↵ open · esc close", "↑↓ ရွေးရန် · ↵ ဖွင့်ရန် · esc ပိတ်ရန်")} }
                    span { "⌘K / Ctrl+K" }
                }
            }
        }
    }
}
