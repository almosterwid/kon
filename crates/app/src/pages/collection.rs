use std::collections::HashMap;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use dioxus::html::HasFileData;
use dioxus::prelude::*;
use neurovault_core::{
    CreateKnowledgeInput, FileAttachmentInfo, KnowledgeItem, SourceKind, UpdateKnowledgeInput,
    UserStorageQuota,
};
use uuid::Uuid;

use crate::{
    components::{MarkdownPreview, StatusBadge},
    router::Route,
    server::api::{
        capture_url_item, convert_item_to_graph, create_knowledge_item, delete_knowledge_item,
        get_user_storage_quota, import_file_payload, list_knowledge_items, list_user_attachments,
        update_knowledge_item,
    },
    state::UiState,
};

fn format_bytes(bytes: i64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Cards,
    List,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureTab {
    Note,
    Link,
    File,
}

fn active_wikilink_query(text: &str) -> Option<&str> {
    let open_idx = text.rfind("[[")?;
    let after = &text[open_idx + 2..];
    if after.contains("]]") || after.contains('\n') || after.len() > 64 {
        return None;
    }
    Some(after)
}

fn apply_wikilink_completion(text: &str, target_title: &str) -> String {
    if let Some(open_idx) = text.rfind("[[") {
        let prefix = &text[..open_idx];
        format!("{prefix}[[{target_title}]] ")
    } else {
        format!("{text} [[{target_title}]] ")
    }
}

#[cfg(target_arch = "wasm32")]
fn save_draft_local(title: &str, content: &str, tags: &str) {
    if let Some(win) = web_sys::window() {
        if let Ok(Some(storage)) = win.local_storage() {
            let _ = storage.set_item("kon_draft_title", title);
            let _ = storage.set_item("kon_draft_content", content);
            let _ = storage.set_item("kon_draft_tags", tags);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn save_draft_local(_title: &str, _content: &str, _tags: &str) {}

#[cfg(target_arch = "wasm32")]
fn load_draft_local() -> Option<(String, String, String)> {
    let win = web_sys::window()?;
    let storage = win.local_storage().ok()??;
    let title = storage
        .get_item("kon_draft_title")
        .ok()?
        .unwrap_or_default();
    let content = storage
        .get_item("kon_draft_content")
        .ok()?
        .unwrap_or_default();
    let tags = storage.get_item("kon_draft_tags").ok()?.unwrap_or_default();
    if title.trim().is_empty() && content.trim().is_empty() {
        None
    } else {
        Some((title, content, tags))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn load_draft_local() -> Option<(String, String, String)> {
    None
}

#[cfg(target_arch = "wasm32")]
fn clear_draft_local() {
    if let Some(win) = web_sys::window() {
        if let Ok(Some(storage)) = win.local_storage() {
            let _ = storage.remove_item("kon_draft_title");
            let _ = storage.remove_item("kon_draft_content");
            let _ = storage.remove_item("kon_draft_tags");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn clear_draft_local() {}

#[cfg(target_arch = "wasm32")]
fn scroll_to_top() {
    if let Some(win) = web_sys::window() {
        win.scroll_to_with_x_and_y(0.0, 0.0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn scroll_to_top() {}

#[component]
pub fn CollectionPage(edit: Option<String>) -> Element {
    let mut ui = use_context::<UiState>();
    let lang = ui.lang();

    let mut items_res = use_resource(move || async move {
        let _rev = *ui.vault_revision.read();
        list_knowledge_items().await
    });
    let mut quota_res = use_resource(move || async move {
        let _rev = *ui.vault_revision.read();
        get_user_storage_quota().await
    });
    let mut attachments_res = use_resource(move || async move {
        let _rev = *ui.vault_revision.read();
        list_user_attachments().await
    });

    let items: Vec<KnowledgeItem> = items_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();
    let quota: Option<UserStorageQuota> = quota_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned();
    let attachments_by_item: HashMap<Uuid, FileAttachmentInfo> = attachments_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|list| {
            let mut map = HashMap::with_capacity(list.len());
            for att in list {
                map.entry(att.knowledge_item_id)
                    .or_insert_with(|| att.clone());
            }
            map
        })
        .unwrap_or_default();

    let mut search_q = use_signal(String::new);
    let mut active_tag = use_signal(|| Option::<String>::None);
    let mut view_mode = use_signal(|| ViewMode::Cards);
    let mut show_capture = use_signal(|| false);
    let mut capture_tab = use_signal(|| CaptureTab::Note);
    let mut show_export_menu = use_signal(|| false);
    let mut drag_active = use_signal(|| false);

    // Quick-capture bar state
    let mut quick_input = use_signal(String::new);
    let mut quick_busy = use_signal(|| false);

    // Reader drawer state
    let mut reading_item = use_signal(|| Option::<KnowledgeItem>::None);

    // Editor state
    let mut editing_id = use_signal(|| Option::<Uuid>::None);
    let mut note_title = use_signal(String::new);
    let mut note_content = use_signal(String::new);
    let mut note_tags = use_signal(String::new);
    let mut note_source_label = use_signal(String::new);
    let mut note_source_url = use_signal(String::new);
    let mut saving_note = use_signal(|| false);
    let mut draft_restored = use_signal(|| false);

    // URL capture state
    let mut link_url = use_signal(String::new);
    let mut link_tags = use_signal(String::new);
    let mut capturing_link = use_signal(|| false);

    // File import state
    let mut importing_file = use_signal(|| false);

    // Converting-to-graph item ID
    let mut converting_id = use_signal(|| Option::<Uuid>::None);

    // Deep-link handling (?edit=new or ?edit=<uuid>)
    let mut applied_edit_param = use_signal(|| Option::<String>::None);
    let edit_param_clone = edit.clone();
    use_effect(move || {
        let Some(ref target) = edit_param_clone else {
            return;
        };
        if applied_edit_param().as_deref() == Some(target.as_str()) {
            return;
        }
        if target == "new" {
            applied_edit_param.set(Some(target.clone()));
            editing_id.set(None);
            if let Some((dt, dc, dg)) = load_draft_local() {
                note_title.set(dt);
                note_content.set(dc);
                note_tags.set(dg);
                draft_restored.set(true);
            } else {
                note_title.set(String::new());
                note_content.set(String::new());
                note_tags.set(String::new());
                draft_restored.set(false);
            }
            note_source_label.set(String::new());
            note_source_url.set(String::new());
            capture_tab.set(CaptureTab::Note);
            show_capture.set(true);
            return;
        }
        if let Ok(target_uuid) = Uuid::parse_str(target) {
            if let Some(Ok(list)) = items_res.read().as_ref() {
                if let Some(found) = list.iter().find(|it| it.id == target_uuid).cloned() {
                    applied_edit_param.set(Some(target.clone()));
                    editing_id.set(Some(found.id));
                    note_title.set(found.title);
                    note_content.set(found.content);
                    note_tags.set(found.tags.join(", "));
                    note_source_label.set(found.source_label.unwrap_or_default());
                    note_source_url.set(found.source_url.unwrap_or_default());
                    draft_restored.set(false);
                    capture_tab.set(CaptureTab::Note);
                    show_capture.set(true);
                }
            }
        }
    });

    // Auto-save new note draft to localStorage
    use_effect(move || {
        if show_capture() && capture_tab() == CaptureTab::Note && editing_id().is_none() {
            let t = note_title();
            let c = note_content();
            let g = note_tags();
            if !t.is_empty() || !c.is_empty() {
                save_draft_local(&t, &c, &g);
            }
        }
    });

    // Collect distinct tags across vault
    let mut all_tags: Vec<String> = Vec::new();
    for item in &items {
        for t in &item.tags {
            if !all_tags.contains(t) {
                all_tags.push(t.clone());
            }
        }
    }
    all_tags.sort();

    // Wikilink autocomplete suggestions for active [[... fragment (Unicode-safe)
    let content_snapshot = note_content();
    let wikilink_suggestions: Vec<String> =
        if let Some(prefix) = active_wikilink_query(&content_snapshot) {
            let needle = prefix.trim().to_lowercase();
            items
                .iter()
                .map(|it| it.title.clone())
                .filter(|t| needle.is_empty() || t.to_lowercase().contains(&needle))
                .take(6)
                .collect()
        } else {
            Vec::new()
        };

    // Filter items (Unicode-safe for Burmese & English)
    let needle = search_q().trim().to_lowercase();
    let tag_filter = active_tag();
    let filtered: Vec<KnowledgeItem> = items
        .iter()
        .filter(|it| {
            if let Some(ref tf) = tag_filter {
                if !it.tags.iter().any(|t| t == tf) {
                    return false;
                }
            }
            if !needle.is_empty() {
                let hit_title = it.title.to_lowercase().contains(&needle);
                let hit_content = it.content.to_lowercase().contains(&needle);
                let hit_tag = it.tags.iter().any(|t| t.to_lowercase().contains(&needle));
                let hit_src = it
                    .source_label
                    .as_deref()
                    .map(|s| s.to_lowercase().contains(&needle))
                    .unwrap_or(false);
                return hit_title || hit_content || hit_tag || hit_src;
            }
            true
        })
        .cloned()
        .collect();

    let mut open_new_note = move |tab: CaptureTab| {
        editing_id.set(None);
        ui.pending_claim_fix.set(None);
        if tab == CaptureTab::Note {
            if let Some((dt, dc, dg)) = load_draft_local() {
                note_title.set(dt);
                note_content.set(dc);
                note_tags.set(dg);
                draft_restored.set(true);
            } else {
                note_title.set(String::new());
                note_content.set(String::new());
                note_tags.set(String::new());
                draft_restored.set(false);
            }
        }
        note_source_label.set(String::new());
        note_source_url.set(String::new());
        capture_tab.set(tab);
        show_capture.set(true);
        scroll_to_top();
    };

    let mut open_edit_note = move |item: KnowledgeItem| {
        reading_item.set(None);
        editing_id.set(Some(item.id));
        note_title.set(item.title);
        note_content.set(item.content);
        note_tags.set(item.tags.join(", "));
        note_source_label.set(item.source_label.unwrap_or_default());
        note_source_url.set(item.source_url.unwrap_or_default());
        draft_restored.set(false);
        capture_tab.set(CaptureTab::Note);
        show_capture.set(true);
        scroll_to_top();
    };

    let save_note = move |evt: FormEvent| {
        evt.prevent_default();
        if saving_note() {
            return;
        }
        saving_note.set(true);
        let edit_id = editing_id();
        let title = note_title();
        let content = note_content();
        let tags: Vec<String> = note_tags()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let source_label = Some(note_source_label()).filter(|s| !s.trim().is_empty());
        let source_url = Some(note_source_url()).filter(|s| !s.trim().is_empty());
        let cur_lang = ui.lang();

        spawn(async move {
            let res = if let Some(id) = edit_id {
                update_knowledge_item(UpdateKnowledgeInput {
                    id,
                    title,
                    content,
                    source_url,
                    source_label,
                    tags,
                })
                .await
            } else {
                create_knowledge_item(CreateKnowledgeInput {
                    title,
                    content,
                    source_kind: SourceKind::Note,
                    source_url,
                    source_label,
                    tags,
                })
                .await
            };

            saving_note.set(false);
            match res {
                Ok(_) => {
                    if edit_id.is_none() {
                        clear_draft_local();
                        draft_restored.set(false);
                    }
                    ui.pending_claim_fix.set(None);
                    show_capture.set(false);
                    items_res.restart();
                    ui.notify(if edit_id.is_some() {
                        cur_lang.t(
                            "Note updated and links synced",
                            "မှတ်စုကို ပြင်ဆင်ပြီး အချိတ်အဆက်များ ချိတ်ဆက်ပြီးပါပြီ",
                        )
                    } else {
                        cur_lang.t("Note saved to your vault", "မှတ်စုအသစ် သိမ်းဆည်းပြီးပါပြီ")
                    });
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
        });
    };

    let submit_quick_capture = move |evt: FormEvent| {
        evt.prevent_default();
        let raw = quick_input().trim().to_string();
        if raw.is_empty() || quick_busy() {
            return;
        }
        let is_url = raw.starts_with("http://") || raw.starts_with("https://");
        let cur_lang = ui.lang();
        quick_busy.set(true);
        spawn(async move {
            if is_url {
                match capture_url_item(raw, vec![]).await {
                    Ok(created) => {
                        quick_input.set(String::new());
                        items_res.restart();
                        let msg = if cur_lang.is_my() {
                            format!("“{}” ကို ဝဘ်မှ ကူးယူသိမ်းဆည်းပြီးပါပြီ", created.title)
                        } else {
                            format!("Clipped \"{}\"", created.title)
                        };
                        ui.notify(msg);
                    }
                    Err(e) => ui.notify_error(e.to_string()),
                }
            } else {
                let title: String = raw
                    .lines()
                    .next()
                    .unwrap_or(&raw)
                    .chars()
                    .take(90)
                    .collect();
                match create_knowledge_item(CreateKnowledgeInput {
                    title: title.clone(),
                    content: raw,
                    source_kind: SourceKind::Note,
                    source_url: None,
                    source_label: Some("Quick Capture".into()),
                    tags: vec![],
                })
                .await
                {
                    Ok(_) => {
                        quick_input.set(String::new());
                        items_res.restart();
                        let msg = if cur_lang.is_my() {
                            format!("“{title}” ကို သိမ်းဆည်းပြီးပါပြီ")
                        } else {
                            format!("Saved \"{title}\"")
                        };
                        ui.notify(msg);
                    }
                    Err(e) => ui.notify_error(e.to_string()),
                }
            }
            quick_busy.set(false);
        });
    };

    let submit_link = move |evt: FormEvent| {
        evt.prevent_default();
        if capturing_link() {
            return;
        }
        capturing_link.set(true);
        let url = link_url();
        let tags: Vec<String> = link_tags()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let cur_lang = ui.lang();
        spawn(async move {
            match capture_url_item(url, tags).await {
                Ok(created) => {
                    link_url.set(String::new());
                    link_tags.set(String::new());
                    show_capture.set(false);
                    items_res.restart();
                    let msg = if cur_lang.is_my() {
                        format!("“{}” ကို ကူးယူသိမ်းဆည်းပြီးပါပြီ", created.title)
                    } else {
                        format!("Clipped \"{}\"", created.title)
                    };
                    ui.notify(msg);
                }
                Err(e) => ui.notify_error(e.to_string()),
            }
            capturing_link.set(false);
        });
    };

    let mut import_files_batch = move |files: Vec<dioxus::html::FileData>| {
        if files.is_empty() {
            return;
        }
        let max_file_bytes = quota_res
            .read()
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|q| q.max_file_bytes)
            .unwrap_or(5 * 1024 * 1024);
        let cur_lang = ui.lang();
        importing_file.set(true);
        spawn(async move {
            let mut total_imported = 0usize;
            for file in files {
                let name = file.name();
                match file.read_bytes().await {
                    Ok(bytes) => {
                        if bytes.len() as i64 > max_file_bytes {
                            let msg = if cur_lang.is_my() {
                                format!(
                                    "{name} သည် ဖိုင်တစ်ဖိုင်လျှင် {} ကန့်သတ်ချက်ထက် ကျော်လွန်နေပါသည်။",
                                    format_bytes(max_file_bytes)
                                )
                            } else {
                                format!(
                                    "{name}: exceeds the {} per-file upload limit.",
                                    format_bytes(max_file_bytes)
                                )
                            };
                            ui.notify_error(msg);
                            continue;
                        }
                        let encoded = BASE64.encode(bytes.as_ref());
                        match import_file_payload(name.clone(), encoded).await {
                            Ok(count) => total_imported += count,
                            Err(e) => ui.notify_error(format!("{name}: {e}")),
                        }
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
            importing_file.set(false);
            if total_imported > 0 {
                show_capture.set(false);
                items_res.restart();
                quota_res.restart();
                attachments_res.restart();
                let msg = if cur_lang.is_my() {
                    format!("ဖိုင် {total_imported} ခုကို မှတ်စုထဲသို့ သွင်းပြီးပါပြီ")
                } else {
                    format!("Imported {total_imported} item(s) into your vault")
                };
                ui.notify(msg);
            }
        });
    };

    let handle_file_upload = move |evt: FormEvent| {
        import_files_batch(evt.files());
    };

    let handle_drop = move |evt: DragEvent| {
        evt.prevent_default();
        drag_active.set(false);
        import_files_batch(evt.files());
    };

    let quick_is_url = {
        let q = quick_input();
        let t = q.trim();
        t.starts_with("http://") || t.starts_with("https://")
    };

    let active_fix_banner = ui
        .pending_claim_fix
        .read()
        .clone()
        .filter(|fix| editing_id() == Some(fix.item_id));

    rsx! {
        main {
            class: "nv-page-container flex flex-col gap-5",
            ondragover: move |evt| {
                evt.prevent_default();
                drag_active.set(true);
            },
            ondragleave: move |_| drag_active.set(false),
            ondrop: handle_drop,

            // Drag-and-drop overlay indicator
            if drag_active() {
                div {
                    class: "fixed inset-4 z-40 rounded-3xl border-2 border-dashed flex items-center justify-center pointer-events-none",
                    style: "border-color: var(--nv-accent); background: var(--nv-glass-strong);",
                    div { class: "text-center flex flex-col gap-1.5",
                        span { class: "text-lg font-semibold",
                            {lang.t("Drop files to import into Kon", "ဖိုင်များကို ဤနေရာသို့ ဆွဲချပြီး သွင်းပါ")}
                        }
                        span { class: "text-xs nv-mono", style: "color: var(--nv-text-muted);",
                            ".md · Obsidian .zip · .txt · .pdf · .docx · .html · .csv · .json"
                        }
                    }
                }
            }

            // Header & Primary Capture Actions
            header { class: "nv-glass p-4 sm:p-7 flex flex-col gap-4 sm:gap-5",
                div { class: "flex flex-col lg:flex-row lg:items-end justify-between gap-4",
                    div {
                        h1 { class: "nv-serif text-3xl sm:text-4xl m-0",
                            {lang.t("Notes & Documents", "မှတ်စုနှင့် ဖိုင်များ")}
                        }
                        p { class: "text-sm mt-2 m-0 max-w-2xl", style: "color: var(--nv-text-secondary);",
                            {lang.t(
                                "Write Markdown with [[wikilinks]], clip web pages, or drop Obsidian vaults and documents anywhere on this page.",
                                "Markdown နှင့် [[wikilinks]] များဖြင့် မှတ်စုရေးပါ။ ဝဘ်လင့်ခ်များ ကူးယူနိုင်ပြီး Obsidian ဖိုင်နှင့် စာရွက်စာတမ်းများကို ဤစာမျက်နှာပေါ်သို့ ဆွဲချသွင်းနိုင်ပါသည်။",
                            )}
                        }
                        div { class: "flex flex-wrap items-center gap-2 mt-3",
                            span { class: "nv-tag nv-mono text-[0.7rem]",
                                if lang.is_my() {
                                    "စုစုပေါင်း {items.len()} ခု"
                                } else {
                                    "{items.len()} items"
                                }
                            }
                            if let Some(ref q) = quota {
                                if q.object_storage_enabled {
                                    span { class: "nv-tag nv-mono text-[0.7rem]",
                                        if lang.is_my() {
                                            "{q.provider_label} · {format_bytes(q.used_bytes)} / {format_bytes(q.max_bytes)} · ဖိုင် {q.attachment_count}/{q.max_attachments}"
                                        } else {
                                            "{q.provider_label} · {format_bytes(q.used_bytes)} / {format_bytes(q.max_bytes)} · {q.attachment_count}/{q.max_attachments} files"
                                        }
                                    }
                                } else {
                                    span { class: "nv-tag nv-mono text-[0.7rem]",
                                        if lang.is_my() {
                                            "တစ်ဖိုင်လျှင် အများဆုံး {format_bytes(q.max_file_bytes)}"
                                        } else {
                                            "Max {format_bytes(q.max_file_bytes)} per file"
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "flex flex-wrap items-center gap-2 relative",
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-primary",
                            onclick: move |_| open_new_note(CaptureTab::Note),
                            {lang.t("+ New Note", "+ မှတ်စုအသစ်")}
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn",
                            onclick: move |_| open_new_note(CaptureTab::Link),
                            {lang.t("Clip URL", "လင့်ခ်သိမ်းရန်")}
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn",
                            onclick: move |_| open_new_note(CaptureTab::File),
                            {lang.t("Import File", "ဖိုင်သွင်းရန်")}
                        }
                        div { class: "relative",
                            button {
                                r#type: "button",
                                class: "nv-btn",
                                onclick: move |_| show_export_menu.set(!show_export_menu()),
                                {lang.t("Export ▾", "ထုတ်ယူရန် ▾")}
                            }
                            if show_export_menu() {
                                div { class: "absolute left-0 sm:left-auto sm:right-0 mt-2 w-60 nv-glass-strong p-2 flex flex-col gap-1 z-30",
                                    a {
                                        href: "/api/export/obsidian",
                                        class: "nv-nav-link text-xs",
                                        onclick: move |_| show_export_menu.set(false),
                                        {lang.t("Obsidian Vault (.zip)", "Obsidian ဖိုင်တွဲ (.zip)")}
                                    }
                                    a {
                                        href: "/api/export/json",
                                        class: "nv-nav-link text-xs",
                                        onclick: move |_| show_export_menu.set(false),
                                        {lang.t("Full Graph Bundle (.json)", "ဂရပ်ဒေတာအပြည့် (.json)")}
                                    }
                                    a {
                                        href: "/api/export/csv",
                                        class: "nv-nav-link text-xs",
                                        onclick: move |_| show_export_menu.set(false),
                                        {lang.t("Structured Table (.csv)", "ဇယားဖိုင် (.csv)")}
                                    }
                                    a {
                                        href: "/api/export/pdf",
                                        class: "nv-nav-link text-xs",
                                        onclick: move |_| show_export_menu.set(false),
                                        {lang.t("Research Report (.pdf)", "အစီရင်ခံစာ (.pdf)")}
                                    }
                                    a {
                                        href: "/api/export/graph.svg",
                                        class: "nv-nav-link text-xs",
                                        onclick: move |_| show_export_menu.set(false),
                                        {lang.t("Graph Vector (.svg)", "ဂရပ်ပုံ (.svg)")}
                                    }
                                    a {
                                        href: "/api/export/graph.png",
                                        class: "nv-nav-link text-xs",
                                        onclick: move |_| show_export_menu.set(false),
                                        {lang.t("Graph Image (.png)", "ဂရပ်ပုံ (.png)")}
                                    }
                                }
                            }
                        }
                    }
                }

                // Smart Unified Quick-Capture Bar
                form {
                    class: "flex flex-col sm:flex-row items-stretch sm:items-center gap-2 pt-4 border-t",
                    style: "border-color: var(--nv-border);",
                    onsubmit: submit_quick_capture,
                    input {
                        class: "nv-input flex-1 text-xs",
                        placeholder: lang.t(
                            "Quick capture: paste a URL to clip, or type a note and press Enter…",
                            "အမြန်သိမ်းရန်: ဝဘ်လင့်ခ် ထည့်ပါ သို့မဟုတ် မှတ်စုအတိုရေးပြီး Enter နှိပ်ပါ…",
                        ),
                        value: "{quick_input}",
                        oninput: move |e| quick_input.set(e.value()),
                    }
                    button {
                        r#type: "submit",
                        class: if quick_is_url { "nv-btn nv-btn-ember nv-btn-sm shrink-0" } else { "nv-btn nv-btn-sm shrink-0" },
                        disabled: quick_busy() || quick_input().trim().is_empty(),
                        if quick_busy() {
                            {lang.t("Saving…", "သိမ်းနေပါသည်…")}
                        } else if quick_is_url {
                            {lang.t("Clip URL", "လင့်ခ်ကူးယူရန်")}
                        } else {
                            {lang.t("Quick Save", "အမြန်သိမ်းရန်")}
                        }
                    }
                }
            }

            // Capture / Editor Glass Panel
            if show_capture() {
                section { class: "nv-glass-strong p-6 flex flex-col gap-5",
                    div { class: "flex flex-wrap items-center justify-between gap-3",
                        div { class: "nv-seg",
                            button {
                                r#type: "button",
                                class: if capture_tab() == CaptureTab::Note { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                onclick: move |_| capture_tab.set(CaptureTab::Note),
                                {lang.t("Markdown Note", "Markdown မှတ်စု")}
                            }
                            button {
                                r#type: "button",
                                class: if capture_tab() == CaptureTab::Link { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                onclick: move |_| capture_tab.set(CaptureTab::Link),
                                {lang.t("Clip Web Link", "ဝဘ်လင့်ခ် ကူးယူရန်")}
                            }
                            button {
                                r#type: "button",
                                class: if capture_tab() == CaptureTab::File { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                                onclick: move |_| capture_tab.set(CaptureTab::File),
                                {lang.t("Import Files", "ဖိုင်သွင်းရန်")}
                            }
                        }
                        div { class: "flex items-center gap-2",
                            if draft_restored() && editing_id().is_none() {
                                span { class: "nv-tag text-[0.7rem]",
                                    {lang.t("Draft restored", "မူကြမ်း ပြန်ဖော်ထားသည်")}
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        clear_draft_local();
                                        note_title.set(String::new());
                                        note_content.set(String::new());
                                        note_tags.set(String::new());
                                        draft_restored.set(false);
                                    },
                                    {lang.t("Discard draft", "မူကြမ်းဖျက်ရန်")}
                                }
                            }
                            button {
                                r#type: "button",
                                class: "nv-btn nv-btn-sm nv-btn-ghost",
                                onclick: move |_| {
                                    show_capture.set(false);
                                    ui.pending_claim_fix.set(None);
                                },
                                {lang.t("Close ×", "ပိတ်ရန် ×")}
                            }
                        }
                    }

                    // Disputed Claim Reference Strip when opened via "Fix in Note"
                    if let Some(fix) = active_fix_banner {
                        div {
                            class: "rounded-xl border px-4 py-3 flex flex-col gap-1 text-xs",
                            style: "background: var(--nv-disputed-soft); border-color: rgba(245, 158, 11, 0.35);",
                            div { class: "flex items-center justify-between gap-2",
                                span { class: "font-semibold", style: "color: var(--nv-disputed);",
                                    {lang.t("Revising Disputed Claim", "ကွဲလွဲချက်ရှိသော အချက်ကို ပြင်ဆင်နေသည်")}
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost px-1.5 py-0.5",
                                    onclick: move |_| ui.pending_claim_fix.set(None),
                                    {lang.t("Dismiss", "ပိတ်ရန်")}
                                }
                            }
                            p { class: "m-0 font-medium", "“{fix.claim_text}”" }
                            p { class: "m-0 opacity-85", "{fix.rationale}" }
                        }
                    }

                    match capture_tab() {
                        CaptureTab::Note => rsx! {
                            form { class: "flex flex-col gap-4", onsubmit: save_note,
                                div { class: "grid grid-cols-1 md:grid-cols-3 gap-3",
                                    label { class: "flex flex-col gap-1 text-xs md:col-span-2",
                                        span { style: "color: var(--nv-text-secondary);",
                                            {lang.t("Title", "ခေါင်းစဉ်")}
                                        }
                                        input {
                                            class: "nv-input",
                                            required: true,
                                            placeholder: lang.t("e.g., Memory Consolidation & Sleep", "ဥပမာ - မှတ်ဉာဏ်နှင့် အိပ်စက်ခြင်း"),
                                            value: "{note_title}",
                                            oninput: move |e| note_title.set(e.value()),
                                        }
                                    }
                                    label { class: "flex flex-col gap-1 text-xs",
                                        span { style: "color: var(--nv-text-secondary);",
                                            {lang.t("Tags (comma-separated)", "တဂ်များ (ကော်မာဖြင့်ခွဲရေးပါ)")}
                                        }
                                        input {
                                            class: "nv-input nv-mono text-xs",
                                            placeholder: lang.t("study, science, notes", "လေ့လာမှု, သိပ္ပံ, မှတ်စု"),
                                            value: "{note_tags}",
                                            oninput: move |e| note_tags.set(e.value()),
                                        }
                                    }
                                }

                                div { class: "grid grid-cols-1 md:grid-cols-2 gap-3",
                                    label { class: "flex flex-col gap-1 text-xs",
                                        span { style: "color: var(--nv-text-secondary);",
                                            {lang.t("Source Label (optional)", "ရင်းမြစ်အမည် (ရွေးချယ်ခွင့်)")}
                                        }
                                        input {
                                            class: "nv-input text-xs",
                                            placeholder: lang.t("Lecture Notes, Book, Article…", "စာအုပ်၊ သင်ခန်းစာ၊ ဆောင်းပါး…"),
                                            value: "{note_source_label}",
                                            oninput: move |e| note_source_label.set(e.value()),
                                        }
                                    }
                                    label { class: "flex flex-col gap-1 text-xs",
                                        span { style: "color: var(--nv-text-secondary);",
                                            {lang.t("Source URL (optional)", "ရင်းမြစ်လင့်ခ် (ရွေးချယ်ခွင့်)")}
                                        }
                                        input {
                                            class: "nv-input nv-mono text-xs",
                                            placeholder: "https://…",
                                            value: "{note_source_url}",
                                            oninput: move |e| note_source_url.set(e.value()),
                                        }
                                    }
                                }

                                // Split Markdown Editor + Live Preview
                                div { class: "grid grid-cols-1 md:grid-cols-2 gap-4",
                                    div { class: "flex flex-col gap-1.5 text-xs",
                                        span { style: "color: var(--nv-text-secondary);",
                                            {lang.t(
                                                "Markdown Editor (type [[ to link another note)",
                                                "Markdown ရေးရန် (အခြားမှတ်စုနှင့် ချိတ်ရန် [[ ရိုက်ပါ)",
                                            )}
                                        }
                                        textarea {
                                            class: "nv-textarea nv-mono text-xs min-h-[240px]",
                                            required: true,
                                            placeholder: lang.t(
                                                "# Heading\n\nWrite your notes and connect topics with [[Another Note]]…",
                                                "# ခေါင်းစဉ်\n\nသင့်မှတ်စုများကို ရေးသားပြီး [[အခြားမှတ်စု]] ဖြင့် ချိတ်ဆက်နိုင်ပါသည်…",
                                            ),
                                            value: "{note_content}",
                                            oninput: move |e| note_content.set(e.value()),
                                        }

                                        // Live [[wikilink]] autocomplete suggestions
                                        if !wikilink_suggestions.is_empty() {
                                            div { class: "nv-glass-subtle p-2 flex flex-wrap items-center gap-1.5",
                                                span { class: "text-[0.7rem] opacity-70 px-1",
                                                    {lang.t("Link to:", "ချိတ်ဆက်ရန်:")}
                                                }
                                                for title_opt in wikilink_suggestions {
                                                    {
                                                        let t_insert = title_opt.clone();
                                                        rsx! {
                                                            button {
                                                                key: "{t_insert}",
                                                                r#type: "button",
                                                                class: "nv-chip text-[0.74rem]",
                                                                onclick: move |_| {
                                                                    let updated = apply_wikilink_completion(&note_content(), &t_insert);
                                                                    note_content.set(updated);
                                                                },
                                                                "[[{title_opt}]]"
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    div { class: "flex flex-col gap-1.5 text-xs",
                                        span { style: "color: var(--nv-text-secondary);",
                                            {lang.t("Live Preview", "အကြိုကြည့်ရှုရန်")}
                                        }
                                        div {
                                            class: "rounded-[12px] border p-4 min-h-[240px] max-h-[340px] overflow-y-auto",
                                            style: "border-color: var(--nv-border); background: var(--nv-glass-subtle);",
                                            if note_content().trim().is_empty() {
                                                span { class: "opacity-55",
                                                    {lang.t(
                                                        "Start typing Markdown to preview formatting and [[wikilinks]]…",
                                                        "စာရိုက်လိုက်သည်နှင့် ဤနေရာတွင် ပုံစံနှင့် [[wikilinks]] များကို ကြိုတင်မြင်ရပါမည်…",
                                                    )}
                                                }
                                            } else {
                                                MarkdownPreview { content: note_content() }
                                            }
                                        }
                                    }
                                }

                                div { class: "flex items-center justify-end gap-2.5",
                                    button {
                                        r#type: "button",
                                        class: "nv-btn",
                                        onclick: move |_| {
                                            show_capture.set(false);
                                            ui.pending_claim_fix.set(None);
                                        },
                                        {lang.t("Cancel", "မလုပ်တော့ပါ")}
                                    }
                                    button {
                                        r#type: "submit",
                                        class: "nv-btn nv-btn-primary",
                                        disabled: saving_note(),
                                        if saving_note() {
                                            {lang.t("Saving…", "သိမ်းနေပါသည်…")}
                                        } else if editing_id().is_some() {
                                            {lang.t("Update Note", "ပြင်ဆင်မှု သိမ်းရန်")}
                                        } else {
                                            {lang.t("Save Note", "မှတ်စု သိမ်းရန်")}
                                        }
                                    }
                                }
                            }
                        },
                        CaptureTab::Link => rsx! {
                            form { class: "flex flex-col gap-4 max-w-2xl", onsubmit: submit_link,
                                p { class: "text-xs m-0", style: "color: var(--nv-text-secondary);",
                                    {lang.t(
                                        "Paste an article, paper, or documentation URL. Kon converts the main content into a clean Markdown note.",
                                        "ဆောင်းပါး၊ စာတမ်း သို့မဟုတ် ဝဘ်စာမျက်နှာ လင့်ခ်ကို ထည့်ပါ။ အဓိကစာသားများကို Markdown မှတ်စုအဖြစ် ကူးယူသိမ်းဆည်းပေးပါမည်။",
                                    )}
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);",
                                        {lang.t("Page URL", "ဝဘ်စာမျက်နှာ လင့်ခ်")}
                                    }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        r#type: "url",
                                        required: true,
                                        placeholder: "https://…",
                                        value: "{link_url}",
                                        oninput: move |e| link_url.set(e.value()),
                                    }
                                }
                                label { class: "flex flex-col gap-1.5 text-xs",
                                    span { style: "color: var(--nv-text-secondary);",
                                        {lang.t("Tags (optional)", "တဂ်များ (ရွေးချယ်ခွင့်)")}
                                    }
                                    input {
                                        class: "nv-input nv-mono text-xs",
                                        placeholder: lang.t("article, research", "ဆောင်းပါး, သုတေသန"),
                                        value: "{link_tags}",
                                        oninput: move |e| link_tags.set(e.value()),
                                    }
                                }
                                div { class: "flex flex-wrap items-center gap-2.5",
                                    button {
                                        r#type: "submit",
                                        class: "nv-btn nv-btn-ember",
                                        disabled: capturing_link(),
                                        if capturing_link() {
                                            {lang.t("Clipping page…", "ဝဘ်စာမျက်နှာ ကူးယူနေပါသည်…")}
                                        } else {
                                            {lang.t("Clip & Save", "ကူးယူသိမ်းဆည်းရန်")}
                                        }
                                    }
                                    Link { to: Route::Settings {}, class: "text-xs no-underline", style: "color: var(--nv-accent);",
                                        {lang.t("Firecrawl settings →", "Firecrawl ဆက်တင် →")}
                                    }
                                }
                            }
                        },
                        CaptureTab::File => rsx! {
                            div { class: "flex flex-col gap-4 max-w-2xl",
                                p { class: "text-xs m-0", style: "color: var(--nv-text-secondary);",
                                    {lang.t(
                                        "Import Markdown (.md), Obsidian .zip vaults, text (.txt), PDF (.pdf), Word (.docx), HTML (.html), CSV (.csv), or JSON (.json). You can also drag and drop files anywhere on this page.",
                                        "Markdown (.md)၊ Obsidian .zip၊ စာသား (.txt)၊ PDF (.pdf)၊ Word (.docx)၊ HTML (.html)၊ CSV (.csv) နှင့် JSON (.json) ဖိုင်များကို သွင်းနိုင်ပါသည်။ စာမျက်နှာပေါ်သို့ ဆွဲချ၍လည်း ထည့်နိုင်ပါသည်။",
                                    )}
                                }
                                if let Some(ref q) = quota {
                                    div { class: "text-[0.74rem] flex flex-wrap items-center gap-2", style: "color: var(--nv-text-muted);",
                                        if lang.is_my() {
                                            span { "တစ်ဖိုင်လျှင် အများဆုံး {format_bytes(q.max_file_bytes)}" }
                                            if q.object_storage_enabled {
                                                span { "· မူရင်းဖိုင်များကို {q.provider_label} တွင် သိမ်းဆည်းပေးသည် ({format_bytes(q.used_bytes)} / {format_bytes(q.max_bytes)})" }
                                            } else {
                                                span { "· ဖိုင်ထဲမှ စာသားများကို ထုတ်ယူသိမ်းဆည်းပေးပါမည်" }
                                            }
                                        } else {
                                            span { "Limit: {format_bytes(q.max_file_bytes)} per file" }
                                            if q.object_storage_enabled {
                                                span { "· Originals archived in {q.provider_label} ({format_bytes(q.used_bytes)} / {format_bytes(q.max_bytes)})" }
                                            } else {
                                                span { "· Text is extracted and saved to your vault" }
                                            }
                                        }
                                    }
                                }
                                label {
                                    class: "rounded-2xl border border-dashed p-8 text-center cursor-pointer flex flex-col items-center gap-2 transition-colors",
                                    style: "border-color: var(--nv-border-strong); background: var(--nv-glass-subtle);",
                                    span { class: "text-sm font-medium",
                                        if importing_file() {
                                            {lang.t("Importing files…", "ဖိုင်များ သွင်းနေပါသည်…")}
                                        } else {
                                            {lang.t("Choose file(s) or drop anywhere", "ဖိုင်ရွေးချယ်ပါ သို့မဟုတ် ဆွဲချပါ")}
                                        }
                                    }
                                    span { class: "text-xs nv-mono opacity-65",
                                        ".md · .zip · .txt · .pdf · .docx · .html · .csv · .json"
                                    }
                                    input {
                                        r#type: "file",
                                        multiple: true,
                                        accept: ".md,.markdown,.zip,.txt,.pdf,.docx,.html,.htm,.csv,.json",
                                        class: "hidden",
                                        onchange: handle_file_upload,
                                    }
                                }
                            }
                        },
                    }
                }
            }

            // Filter & View Controls
            div { class: "nv-glass p-3.5 sm:p-4 flex flex-col md:flex-row md:items-center justify-between gap-3",
                div { class: "flex flex-wrap items-center gap-2 flex-1",
                    input {
                        class: "nv-input w-full sm:max-w-xs text-xs",
                        r#type: "search",
                        placeholder: lang.t(
                            "Search title, content, source, or tag…",
                            "ခေါင်းစဉ်၊ စာသား၊ ရင်းမြစ် သို့မဟုတ် တဂ် ရှာရန်…",
                        ),
                        value: "{search_q}",
                        oninput: move |e| search_q.set(e.value()),
                    }
                    button {
                        r#type: "button",
                        class: if active_tag().is_none() { "nv-chip nv-chip-active" } else { "nv-chip" },
                        onclick: move |_| active_tag.set(None),
                        {lang.t("All", "အားလုံး")}
                    }
                    for tag in all_tags.iter().take(10) {
                        {
                            let t_val = tag.clone();
                            let is_sel = active_tag().as_deref() == Some(t_val.as_str());
                            rsx! {
                                button {
                                    key: "{t_val}",
                                    r#type: "button",
                                    class: if is_sel { "nv-chip nv-chip-active nv-mono" } else { "nv-chip nv-mono" },
                                    onclick: move |_| {
                                        if is_sel {
                                            active_tag.set(None);
                                        } else {
                                            active_tag.set(Some(t_val.clone()));
                                        }
                                    },
                                    "#{tag}"
                                }
                            }
                        }
                    }
                }

                div { class: "nv-seg shrink-0",
                    button {
                        r#type: "button",
                        class: if view_mode() == ViewMode::Cards { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                        onclick: move |_| view_mode.set(ViewMode::Cards),
                        {lang.t("Cards", "ကတ်ပုံစံ")}
                    }
                    button {
                        r#type: "button",
                        class: if view_mode() == ViewMode::List { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                        onclick: move |_| view_mode.set(ViewMode::List),
                        {lang.t("List", "စာရင်းပုံစံ")}
                    }
                }
            }

            // Items Grid / List / Loading / Empty State
            if items_res.read().is_none() {
                div { class: "nv-glass p-12 text-center text-sm opacity-70",
                    {lang.t("Loading notes…", "မှတ်စုများ ဖွင့်နေပါသည်…")}
                }
            } else if filtered.is_empty() {
                div { class: "nv-glass p-12 text-center flex flex-col items-center gap-3",
                    h2 { class: "text-lg font-semibold m-0",
                        if items.is_empty() {
                            {lang.t("Your vault is empty", "မှတ်စု မရှိသေးပါ")}
                        } else {
                            {lang.t("No matching notes found", "ကိုက်ညီသော မှတ်စု မတွေ့ပါ")}
                        }
                    }
                    p { class: "text-sm m-0 max-w-md", style: "color: var(--nv-text-secondary);",
                        if items.is_empty() {
                            {lang.t(
                                "Create your first Markdown note, clip a web page, or drop a document to start building your graph.",
                                "သင့်ပထမဆုံး Markdown မှတ်စုကို ရေးပါ၊ ဝဘ်လင့်ခ်သိမ်းပါ သို့မဟုတ် ဖိုင်တစ်ခုသွင်းပြီး စတင်လိုက်ပါ။",
                            )}
                        } else {
                            {lang.t(
                                "Try clearing your search or tag filter, or create a new note.",
                                "ရှာဖွေမှု သို့မဟုတ် တဂ်စစ်ထုတ်မှုကို ရှင်းလင်းကြည့်ပါ သို့မဟုတ် မှတ်စုအသစ် ရေးပါ။",
                            )}
                        }
                    }
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-primary mt-2",
                        onclick: move |_| open_new_note(CaptureTab::Note),
                        {lang.t("+ New Note", "+ မှတ်စုအသစ်")}
                    }
                }
            } else if view_mode() == ViewMode::Cards {
                div { class: "grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4",
                    for item in filtered {
                        {
                            let item_read = item.clone();
                            let item_edit = item.clone();
                            let item_delete = item.clone();
                            let item_id = item.id;
                            let item_attachment = attachments_by_item.get(&item_id).cloned();
                            let is_converting = converting_id() == Some(item_id);
                            let date_str = item.updated_at.format("%b %d, %Y").to_string();
                            let source_txt = item
                                .source_label
                                .clone()
                                .unwrap_or_else(|| item.source_kind.as_str().to_string());
                            let cur_lang = lang;
                            rsx! {
                                article { key: "{item_id}", class: "nv-glass nv-glass-interactive p-5 flex flex-col justify-between gap-4",
                                    div {
                                        class: "flex flex-col gap-3 cursor-pointer",
                                        onclick: move |_| reading_item.set(Some(item_read.clone())),
                                        div { class: "flex items-start justify-between gap-2",
                                            StatusBadge { status: item.verification_status }
                                            span { class: "nv-mono text-[0.72rem]", style: "color: var(--nv-text-muted);",
                                                "{date_str}"
                                            }
                                        }

                                        h2 { class: "text-[1.04rem] font-semibold leading-snug m-0",
                                            "{item.title}"
                                        }

                                        p { class: "text-xs leading-relaxed m-0 line-clamp-3", style: "color: var(--nv-text-secondary);",
                                            "{item.summary.clone().unwrap_or_else(|| item.content.chars().take(160).collect())}"
                                        }

                                        div { class: "flex flex-wrap items-center gap-1.5",
                                            for t in &item.tags {
                                                span { class: "nv-tag nv-mono", "#{t}" }
                                            }
                                        }
                                    }

                                    div { class: "flex flex-col gap-3 pt-3 border-t", style: "border-color: var(--nv-border);",
                                        div { class: "flex items-center justify-between text-xs gap-2", style: "color: var(--nv-text-muted);",
                                            span { class: "truncate max-w-[180px]",
                                                if cur_lang.is_my() {
                                                    "ရင်းမြစ်: {source_txt}"
                                                } else {
                                                    "Source: {source_txt}"
                                                }
                                            }
                                            Link {
                                                to: Route::Graph {
                                                    node: Some(item_id.to_string()),
                                                    q: None,
                                                },
                                                class: "nv-mono nv-tabular no-underline hover:underline shrink-0",
                                                style: "color: var(--nv-text-muted);",
                                                if cur_lang.is_my() {
                                                    "အချိတ် {item.linked_count} ခု"
                                                } else {
                                                    "{item.linked_count} links"
                                                }
                                            }
                                        }

                                        div { class: "flex flex-wrap items-center gap-1.5",
                                            button {
                                                r#type: "button",
                                                class: "nv-btn nv-btn-sm",
                                                disabled: is_converting,
                                                onclick: move |_| {
                                                    converting_id.set(Some(item_id));
                                                    spawn(async move {
                                                        match convert_item_to_graph(item_id).await {
                                                            Ok(res) => {
                                                                items_res.restart();
                                                                let msg = if cur_lang.is_my() {
                                                                    format!(
                                                                        "ဂရပ်သို့ ထည့်ပြီး: အမှတ် +{}၊ အချိတ် +{} (အယူအဆ {} ခု)",
                                                                        res.nodes_created,
                                                                        res.edges_created,
                                                                        res.extracted_concepts.len()
                                                                    )
                                                                } else {
                                                                    format!(
                                                                        "Graph updated: +{} nodes, +{} links ({} concepts)",
                                                                        res.nodes_created,
                                                                        res.edges_created,
                                                                        res.extracted_concepts.len()
                                                                    )
                                                                };
                                                                ui.notify(msg);
                                                            }
                                                            Err(e) => ui.notify_error(e.to_string()),
                                                        }
                                                        converting_id.set(None);
                                                    });
                                                },
                                                if is_converting {
                                                    {cur_lang.t("Mapping…", "ဂရပ်ထည့်နေသည်…")}
                                                } else {
                                                    {cur_lang.t("Add to Graph", "ဂရပ်သို့ထည့်ရန်")}
                                                }
                                            }
                                            Link {
                                                to: Route::Verify {
                                                    item: Some(item_id.to_string()),
                                                },
                                                class: "nv-btn nv-btn-sm",
                                                {cur_lang.t("Verify", "စစ်ဆေးရန်")}
                                            }
                                            if let Some(ref att) = item_attachment {
                                                a {
                                                    href: "/api/attachments/{att.id}/download",
                                                    target: "_blank",
                                                    rel: "noopener noreferrer",
                                                    class: "nv-btn nv-btn-sm nv-btn-ghost no-underline",
                                                    title: "{att.original_filename}",
                                                    {cur_lang.t("Original ↓", "မူရင်းဖိုင် ↓")}
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                onclick: move |_| open_edit_note(item_edit.clone()),
                                                {cur_lang.t("Edit", "ပြင်ရန်")}
                                            }
                                            button {
                                                r#type: "button",
                                                class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                onclick: move |_| {
                                                    let backup = item_delete.clone();
                                                    spawn(async move {
                                                        match delete_knowledge_item(item_id).await {
                                                            Ok(()) => {
                                                                items_res.restart();
                                                                quota_res.restart();
                                                                attachments_res.restart();
                                                                let msg = if cur_lang.is_my() {
                                                                    format!("“{}” ကို ဖျက်ပြီးပါပြီ", backup.title)
                                                                } else {
                                                                    format!("Deleted \"{}\"", backup.title)
                                                                };
                                                                ui.notify_with_undo(msg, backup);
                                                            }
                                                            Err(e) => ui.notify_error(e.to_string()),
                                                        }
                                                    });
                                                },
                                                {cur_lang.t("Delete", "ဖျက်ရန်")}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                // List View
                div { class: "nv-glass overflow-x-auto",
                    table { class: "w-full text-left border-collapse text-sm",
                        thead {
                            tr { class: "border-b text-xs", style: "border-color: var(--nv-border); color: var(--nv-text-muted);",
                                th { class: "py-3.5 px-4 font-medium", {lang.t("Title", "ခေါင်းစဉ်")} }
                                th { class: "py-3.5 px-4 font-medium", {lang.t("Tags", "တဂ်များ")} }
                                th { class: "py-3.5 px-4 font-medium", {lang.t("Source", "ရင်းမြစ်")} }
                                th { class: "py-3.5 px-4 font-medium", {lang.t("Links", "အချိတ်")} }
                                th { class: "py-3.5 px-4 font-medium", {lang.t("Status", "အခြေအနေ")} }
                                th { class: "py-3.5 px-4 font-medium", {lang.t("Updated", "ရက်စွဲ")} }
                                th { class: "py-3.5 px-4 font-medium text-right", {lang.t("Actions", "လုပ်ဆောင်ချက်")} }
                            }
                        }
                        tbody {
                            for item in filtered {
                                {
                                    let item_read = item.clone();
                                    let item_edit = item.clone();
                                    let item_id = item.id;
                                    let is_converting = converting_id() == Some(item_id);
                                    let date_str = item.updated_at.format("%Y-%m-%d").to_string();
                                    let source_txt = item
                                        .source_label
                                        .clone()
                                        .unwrap_or_else(|| item.source_kind.as_str().to_string());
                                    let cur_lang = lang;
                                    rsx! {
                                        tr { key: "{item_id}", class: "border-b last:border-b-0", style: "border-color: var(--nv-border);",
                                            td { class: "py-3.5 px-4 font-medium max-w-[280px]",
                                                button {
                                                    r#type: "button",
                                                    class: "text-left bg-transparent border-none p-0 text-inherit font-medium cursor-pointer hover:underline",
                                                    onclick: move |_| reading_item.set(Some(item_read.clone())),
                                                    "{item.title}"
                                                }
                                            }
                                            td { class: "py-3.5 px-4",
                                                div { class: "flex flex-wrap gap-1",
                                                    for t in item.tags.iter().take(3) {
                                                        span { class: "nv-tag nv-mono", "#{t}" }
                                                    }
                                                }
                                            }
                                            td { class: "py-3.5 px-4 text-xs", style: "color: var(--nv-text-secondary);", "{source_txt}" }
                                            td { class: "py-3.5 px-4 nv-mono text-xs nv-tabular", "{item.linked_count}" }
                                            td { class: "py-3.5 px-4", StatusBadge { status: item.verification_status } }
                                            td { class: "py-3.5 px-4 nv-mono text-xs whitespace-nowrap", style: "color: var(--nv-text-muted);", "{date_str}" }
                                            td { class: "py-3.5 px-4 text-right",
                                                div { class: "inline-flex items-center gap-1.5",
                                                    button {
                                                        r#type: "button",
                                                        class: "nv-btn nv-btn-sm",
                                                        disabled: is_converting,
                                                        onclick: move |_| {
                                                            converting_id.set(Some(item_id));
                                                            spawn(async move {
                                                                match convert_item_to_graph(item_id).await {
                                                                    Ok(res) => {
                                                                        items_res.restart();
                                                                        let msg = if cur_lang.is_my() {
                                                                            format!("အမှတ် +{}၊ အချိတ် +{}", res.nodes_created, res.edges_created)
                                                                        } else {
                                                                            format!("+{} nodes, +{} links", res.nodes_created, res.edges_created)
                                                                        };
                                                                        ui.notify(msg);
                                                                    }
                                                                    Err(e) => ui.notify_error(e.to_string()),
                                                                }
                                                                converting_id.set(None);
                                                            });
                                                        },
                                                        {cur_lang.t("→ Graph", "→ ဂရပ်")}
                                                    }
                                                    Link {
                                                        to: Route::Verify {
                                                            item: Some(item_id.to_string()),
                                                        },
                                                        class: "nv-btn nv-btn-sm",
                                                        {cur_lang.t("Verify", "စစ်ဆေးရန်")}
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                        onclick: move |_| open_edit_note(item_edit.clone()),
                                                        {cur_lang.t("Edit", "ပြင်ရန်")}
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

            // Slide-Over Note Reader Drawer
            if let Some(read_item) = reading_item.read().clone() {
                {
                    let read_id = read_item.id;
                    let read_attachment = attachments_by_item.get(&read_id).cloned();
                    let edit_clone = read_item.clone();
                    let date_str = read_item.updated_at.format("%b %d, %Y · %H:%M UTC").to_string();
                    rsx! {
                        div {
                            class: "fixed inset-0 z-40 flex justify-end",
                            style: "background: rgba(3, 6, 14, 0.48); backdrop-filter: blur(4px);",
                            onclick: move |_| reading_item.set(None),
                            aside {
                                class: "w-full max-w-[600px] h-full nv-glass-strong rounded-none sm:rounded-l-[24px] p-6 sm:p-7 flex flex-col gap-4 overflow-y-auto",
                                onclick: move |evt| evt.stop_propagation(),

                                div { class: "flex items-start justify-between gap-3",
                                    div { class: "flex flex-col gap-1.5",
                                        div { class: "flex items-center gap-2",
                                            StatusBadge { status: read_item.verification_status }
                                            span { class: "nv-mono text-[0.72rem]", style: "color: var(--nv-text-muted);", "{date_str}" }
                                        }
                                        h2 { class: "nv-serif text-2xl sm:text-3xl m-0 leading-tight", "{read_item.title}" }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "nv-btn nv-btn-sm nv-btn-ghost",
                                        "aria-label": lang.t("Close reader", "စာဖတ်စာမျက်နှာ ပိတ်ရန်"),
                                        onclick: move |_| reading_item.set(None),
                                        "×"
                                    }
                                }

                                if !read_item.tags.is_empty() {
                                    div { class: "flex flex-wrap gap-1.5",
                                        for t in &read_item.tags {
                                            span { class: "nv-tag nv-mono", "#{t}" }
                                        }
                                    }
                                }

                                if let Some(ref url) = read_item.source_url {
                                    a {
                                        href: "{url}",
                                        target: "_blank",
                                        rel: "noopener noreferrer",
                                        class: "text-xs nv-mono truncate no-underline",
                                        style: "color: var(--nv-accent);",
                                        if lang.is_my() {
                                            "ရင်းမြစ် ↗ {url}"
                                        } else {
                                            "Source ↗ {url}"
                                        }
                                    }
                                }

                                div { class: "flex flex-wrap items-center gap-2 pb-3 border-b", style: "border-color: var(--nv-border);",
                                    button {
                                        r#type: "button",
                                        class: "nv-btn nv-btn-sm nv-btn-primary",
                                        onclick: move |_| open_edit_note(edit_clone.clone()),
                                        {lang.t("Edit Note", "မှတ်စု ပြင်ရန်")}
                                    }
                                    Link {
                                        to: Route::Graph {
                                            node: Some(read_id.to_string()),
                                            q: None,
                                        },
                                        class: "nv-btn nv-btn-sm",
                                        onclick: move |_| reading_item.set(None),
                                        {lang.t("Open in Graph", "ဂရပ်တွင် ကြည့်ရန်")}
                                    }
                                    Link {
                                        to: Route::Verify {
                                            item: Some(read_id.to_string()),
                                        },
                                        class: "nv-btn nv-btn-sm",
                                        onclick: move |_| reading_item.set(None),
                                        {lang.t("Verify Facts", "အချက်အလက် စစ်ရန်")}
                                    }
                                    if let Some(ref att) = read_attachment {
                                        a {
                                            href: "/api/attachments/{att.id}/download",
                                            target: "_blank",
                                            rel: "noopener noreferrer",
                                            class: "nv-btn nv-btn-sm no-underline",
                                            if lang.is_my() {
                                                "မူရင်းဖိုင် ဒေါင်းလုဒ် ({format_bytes(att.size_bytes)})"
                                            } else {
                                                "Download Original ({format_bytes(att.size_bytes)})"
                                            }
                                        }
                                    }
                                }

                                div { class: "flex-1",
                                    MarkdownPreview { content: read_item.content }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
