use std::collections::HashSet;

use dioxus::prelude::*;
use neurovault_core::{BacklinkInfo, GraphNode, KnowledgeItem, NodeKind, VerificationStatus};
use neurovault_graph::{ColorMode, GraphFilter};
use uuid::Uuid;

use crate::{
    canvas::GraphCanvas,
    components::{MarkdownPreview, StatusBadge},
    router::Route,
    server::api::{
        create_graph_edge, create_graph_node, delete_graph_edge, delete_graph_node,
        get_graph_snapshot, get_knowledge_item, get_node_backlinks,
    },
    state::UiState,
};

#[component]
pub fn GraphPage(node: Option<String>, q: Option<String>) -> Element {
    let mut ui = use_context::<UiState>();
    let nav = use_navigator();
    let lang = ui.lang();
    let is_dark = ui.is_dark();
    let is_cyberpunk = ui.is_cyberpunk();
    let reduced = *ui.reduced_motion.read();

    let mut graph_res = use_resource(move || async move {
        let _rev = *ui.vault_revision.read();
        get_graph_snapshot().await
    });
    let snapshot = graph_res
        .read()
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .cloned()
        .unwrap_or_default();

    let mut search = use_signal(String::new);
    let mut selected_tag = use_signal(|| Option::<String>::None);
    let mut selected_source = use_signal(|| Option::<String>::None);
    let mut selected_status = use_signal(|| Option::<VerificationStatus>::None);
    let mut orphans_only = use_signal(|| false);
    let mut color_mode = use_signal(|| ColorMode::Status);
    let mut local_mode = use_signal(|| false);
    let mut local_depth = use_signal(|| 1usize);

    let mut fit_trigger = use_signal(|| 0u64);
    let mut reheat_trigger = use_signal(|| 0u64);
    let mut zoom_req = use_signal(|| (0u64, 1.0f64));
    let mut zoom_pct = use_signal(|| 100u32);
    let mut focus_req = use_signal(|| (0u64, Option::<Uuid>::None));
    let mut pin_req = use_signal(|| (0u64, Option::<(Uuid, bool)>::None));
    let mut pinned_nodes = use_signal(HashSet::<Uuid>::new);

    let mut hovered_node = use_signal(|| Option::<GraphNode>::None);
    let mut selected_node = use_signal(|| Option::<GraphNode>::None);
    let mut selected_item = use_signal(|| Option::<KnowledgeItem>::None);
    let mut backlinks = use_signal(Vec::<BacklinkInfo>::new);

    // Manual edge editor & visual connect + interactive node create/delete state
    let mut new_edge_target = use_signal(String::new);
    let mut new_edge_relation = use_signal(|| "relates to".to_string());
    let mut edge_busy = use_signal(|| false);

    let mut connect_mode = use_signal(|| false);
    let mut connect_relation = use_signal(|| "relates to".to_string());
    let mut show_new_node = use_signal(|| false);
    let mut new_node_label = use_signal(String::new);
    let mut new_node_kind = use_signal(|| NodeKind::Concept);
    let mut new_node_tags = use_signal(String::new);
    let mut new_node_summary = use_signal(String::new);
    let mut node_busy = use_signal(|| false);
    let mut delete_confirm_id = use_signal(|| Option::<Uuid>::None);

    // Handle deep-link ?node=<uuid> or ?q=<label> once snapshot loads
    let mut applied_deeplink = use_signal(|| Option::<String>::None);
    let node_param = node.clone();
    let q_param = q.clone();
    use_effect(move || {
        let key = format!("{:?}|{:?}", node_param, q_param);
        if applied_deeplink().as_deref() == Some(key.as_str()) {
            return;
        }
        if node_param.is_none() && q_param.is_none() {
            return;
        }
        if let Some(Ok(snap)) = graph_res.read().as_ref() {
            let matched = if let Some(ref raw_id) = node_param {
                Uuid::parse_str(raw_id).ok().and_then(|uid| {
                    snap.nodes
                        .iter()
                        .find(|n| n.id == uid || n.knowledge_item_id == Some(uid))
                        .cloned()
                })
            } else if let Some(ref label_q) = q_param {
                let needle = label_q.trim().to_lowercase();
                snap.nodes
                    .iter()
                    .find(|n| n.label.to_lowercase() == needle)
                    .or_else(|| {
                        snap.nodes
                            .iter()
                            .find(|n| n.label.to_lowercase().contains(&needle))
                    })
                    .cloned()
            } else {
                None
            };

            if let Some(found) = matched {
                applied_deeplink.set(Some(key));
                let nid = found.id;
                selected_node.set(Some(found));
                let next_tick = focus_req().0 + 1;
                focus_req.set((next_tick, Some(nid)));
            }
        }
    });

    // Load full note & backlinks whenever a node is selected
    use_effect(move || {
        let node_opt = selected_node.read().clone();
        if let Some(node) = node_opt {
            let nid = node.id;
            let kid = node.knowledge_item_id;
            spawn(async move {
                if let Ok(bl) = get_node_backlinks(nid).await {
                    backlinks.set(bl);
                }
                if let Some(item_id) = kid {
                    if let Ok(it) = get_knowledge_item(item_id).await {
                        selected_item.set(Some(it));
                    }
                } else {
                    selected_item.set(None);
                }
            });
        } else {
            selected_item.set(None);
            backlinks.set(Vec::new());
            local_mode.set(false);
        }
    });

    // Collect distinct tags & sources for filters
    let mut tags: Vec<String> = Vec::new();
    let mut sources: Vec<String> = Vec::new();
    let mut orphan_count = 0usize;
    for n in &snapshot.nodes {
        if n.degree == 0 {
            orphan_count += 1;
        }
        for t in &n.tags {
            if !tags.contains(t) {
                tags.push(t.clone());
            }
        }
        if let Some(ref s) = n.source_label {
            if !sources.contains(s) {
                sources.push(s.clone());
            }
        }
    }
    tags.sort();
    sources.sort();

    let filter = GraphFilter {
        search: search(),
        tag: selected_tag(),
        source: selected_source(),
        status: selected_status(),
        local_focus: if local_mode() {
            selected_node.read().as_ref().map(|n| n.id)
        } else {
            None
        },
        local_depth: local_depth(),
        orphans_only: orphans_only(),
    };

    let focus_node_by_id = {
        let nodes = snapshot.nodes.clone();
        move |target_id: Uuid| {
            if let Some(found) = nodes.iter().find(|n| n.id == target_id).cloned() {
                selected_node.set(Some(found));
                let next_tick = focus_req().0 + 1;
                focus_req.set((next_tick, Some(target_id)));
            }
        }
    };

    let graph_loading = graph_res.read().is_none();
    let visible_node_count = {
        let s_q = search().trim().to_lowercase();
        snapshot
            .nodes
            .iter()
            .filter(|n| {
                if orphans_only() && n.degree > 0 {
                    return false;
                }
                if let Some(ref t) = selected_tag() {
                    if !n.tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                        return false;
                    }
                }
                if let Some(ref src) = selected_source() {
                    let hit = n
                        .source_label
                        .as_deref()
                        .map(|s| s.to_lowercase().contains(&src.to_lowercase()))
                        .unwrap_or(false);
                    if !hit {
                        return false;
                    }
                }
                if let Some(st) = selected_status() {
                    if n.verification_status != st {
                        return false;
                    }
                }
                if !s_q.is_empty() {
                    let hit_l = n.label.to_lowercase().contains(&s_q);
                    let hit_t = n.tags.iter().any(|t| t.to_lowercase().contains(&s_q));
                    if !(hit_l || hit_t) {
                        return false;
                    }
                }
                true
            })
            .count()
    };

    let theme_q = if is_dark { "midnight" } else { "light" };
    let hover_peek = hovered_node.read().clone().filter(|h| {
        selected_node
            .read()
            .as_ref()
            .map(|s| s.id != h.id)
            .unwrap_or(true)
    });

    rsx! {
        main { class: "flex-1 flex flex-col px-3 sm:px-5 pt-4 pb-5 max-w-[1600px] w-full mx-auto gap-3",
            // Floating Glass Control Bar
            section { class: "nv-glass px-4 py-3 flex flex-col gap-2.5",
                div { class: "flex flex-wrap items-center gap-2",
                    input {
                        class: "nv-input w-auto min-w-[180px] flex-1 max-w-[260px] text-xs py-2",
                        r#type: "search",
                        placeholder: lang.t("Search nodes or tags…", "အမှတ် သို့မဟုတ် တဂ် ရှာရန်…"),
                        value: "{search}",
                        oninput: move |e| search.set(e.value()),
                    }

                    select {
                        class: "nv-select w-auto min-w-[120px] max-w-[170px] text-xs py-2",
                        "aria-label": lang.t("Filter by tag", "တဂ်အလိုက် စစ်ထုတ်ရန်"),
                        onchange: move |e| {
                            let v = e.value();
                            selected_tag.set(if v.is_empty() { None } else { Some(v) });
                        },
                        option { value: "", {lang.t("All tags", "တဂ်အားလုံး")} }
                        for t in &tags {
                            option { value: "{t}", "#{t}" }
                        }
                    }

                    select {
                        class: "nv-select w-auto min-w-[130px] max-w-[185px] text-xs py-2",
                        "aria-label": lang.t("Filter by source", "ရင်းမြစ်အလိုက် စစ်ထုတ်ရန်"),
                        onchange: move |e| {
                            let v = e.value();
                            selected_source.set(if v.is_empty() { None } else { Some(v) });
                        },
                        option { value: "", {lang.t("All sources", "ရင်းမြစ်အားလုံး")} }
                        for s in &sources {
                            option { value: "{s}", "{s}" }
                        }
                    }

                    select {
                        class: "nv-select w-auto min-w-[140px] max-w-[190px] text-xs py-2",
                        "aria-label": lang.t("Filter by verification status", "စစ်ဆေးမှုအခြေအနေအလိုက် စစ်ထုတ်ရန်"),
                        onchange: move |e| {
                            selected_status.set(match e.value().as_str() {
                                "verified" => Some(VerificationStatus::Verified),
                                "disputed" => Some(VerificationStatus::Disputed),
                                "unchecked" => Some(VerificationStatus::Unchecked),
                                _ => None,
                            });
                        },
                        option { value: "", {lang.t("All statuses", "အခြေအနေအားလုံး")} }
                        option { value: "verified", {lang.t("Verified", "အတည်ပြုပြီး")} }
                        option { value: "disputed", {lang.t("Disputed", "ကွဲလွဲချက်ရှိ")} }
                        option { value: "unchecked", {lang.t("Unchecked", "မစစ်ဆေးရသေး")} }
                    }

                    button {
                        r#type: "button",
                        class: if orphans_only() { "nv-chip nv-chip-active" } else { "nv-chip" },
                        title: lang.t("Show unlinked nodes with 0 connections", "ချိတ်ဆက်မှုမရှိသေးသော အမှတ်များသာ ပြရန်"),
                        onclick: move |_| orphans_only.set(!orphans_only()),
                        if lang.is_my() {
                            "မချိတ်ရသေး ({orphan_count})"
                        } else {
                            "Unlinked ({orphan_count})"
                        }
                    }

                    button {
                        r#type: "button",
                        class: if show_new_node() { "nv-btn nv-btn-sm nv-btn-primary" } else { "nv-btn nv-btn-sm" },
                        onclick: move |_| show_new_node.set(!show_new_node()),
                        {lang.t("+ Node", "+ အမှတ်အသစ်")}
                    }

                    button {
                        r#type: "button",
                        class: if connect_mode() { "nv-btn nv-btn-sm nv-btn-primary" } else { "nv-btn nv-btn-sm" },
                        title: lang.t(
                            "Connect any two nodes visually (or hold Shift and drag anytime)",
                            "မည်သည့်အမှတ်နှစ်ခုကိုမဆို ချိတ်ဆက်ရန် (သို့မဟုတ် Shift + ဆွဲချပါ)",
                        ),
                        onclick: move |_| connect_mode.set(!connect_mode()),
                        if connect_mode() {
                            {lang.t("Connecting ●", "ချိတ်ဆက်နေသည် ●")}
                        } else {
                            {lang.t("Connect Nodes", "အမှတ်ချိတ်ဆက်ရန်")}
                        }
                    }
                }

                // Bottom Toolbar Row: Color Mode + Global/Local + Zoom + Fit/Export
                div { class: "flex flex-wrap items-center justify-between gap-2 pt-2 border-t", style: "border-color: var(--nv-border);",
                    div { class: "nv-seg",
                        button {
                            r#type: "button",
                            class: if color_mode() == ColorMode::Status { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                            onclick: move |_| color_mode.set(ColorMode::Status),
                            {lang.t("Status", "အခြေအနေ")}
                        }
                        button {
                            r#type: "button",
                            class: if color_mode() == ColorMode::Type { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                            onclick: move |_| color_mode.set(ColorMode::Type),
                            {lang.t("Type", "အမျိုးအစား")}
                        }
                        button {
                            r#type: "button",
                            class: if color_mode() == ColorMode::Tag { "nv-seg-btn nv-seg-btn-active" } else { "nv-seg-btn" },
                            onclick: move |_| color_mode.set(ColorMode::Tag),
                            {lang.t("Tag", "တဂ်")}
                        }
                    }

                    button {
                        r#type: "button",
                        class: if local_mode() { "nv-btn nv-btn-sm nv-btn-ember" } else { "nv-btn nv-btn-sm" },
                        disabled: selected_node.read().is_none(),
                        title: lang.t("Select a node first to isolate its neighborhood", "အနီးနားချိတ်ဆက်မှုသာ ကြည့်ရန် အမှတ်တစ်ခု အရင်ရွေးပါ"),
                        onclick: move |_| local_mode.set(!local_mode()),
                        if local_mode() {
                            {lang.t("Local View", "အနီးနားသာ")}
                        } else {
                            {lang.t("Full Graph", "ဂရပ်အပြည့်")}
                        }
                    }

                    if local_mode() {
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm nv-mono",
                            onclick: move |_| local_depth.set(if local_depth() == 1 { 2 } else { 1 }),
                            if lang.is_my() {
                                "အဆင့် {local_depth()}"
                            } else {
                                "{local_depth()}-hop"
                            }
                        }
                    }

                    // Zoom control group
                    div { class: "nv-seg",
                        button {
                            r#type: "button",
                            class: "nv-seg-btn nv-mono px-2",
                            "aria-label": lang.t("Zoom out", "ချုံ့ရန်"),
                            onclick: move |_| zoom_req.set((zoom_req().0 + 1, 0.84)),
                            "−"
                        }
                        span { class: "px-2 text-[0.72rem] nv-mono nv-tabular opacity-75 select-none",
                            "{zoom_pct()}%"
                        }
                        button {
                            r#type: "button",
                            class: "nv-seg-btn nv-mono px-2",
                            "aria-label": lang.t("Zoom in", "ချဲ့ရန်"),
                            onclick: move |_| zoom_req.set((zoom_req().0 + 1, 1.18)),
                            "+"
                        }
                    }

                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm",
                        onclick: move |_| fit_trigger.set(fit_trigger() + 1),
                        {lang.t("Fit", "ချိန်ညှိ")}
                    }
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm",
                        onclick: move |_| reheat_trigger.set(reheat_trigger() + 1),
                        {lang.t("Re-layout", "ပြန်စီရန်")}
                    }
                    a {
                        href: "/api/export/graph.svg?theme={theme_q}",
                        class: "nv-btn nv-btn-sm",
                        "SVG"
                    }
                    a {
                        href: "/api/export/graph.png?theme={theme_q}",
                        class: "nv-btn nv-btn-sm",
                        "PNG"
                    }
                }
            }

            // Interactive Connect Mode Strip
            if connect_mode() {
                section { class: "nv-glass-strong px-4 py-2.5 flex flex-wrap items-center justify-between gap-3",
                    div { class: "flex flex-wrap items-center gap-2 text-xs",
                        span { class: "nv-dot", style: "background: var(--nv-accent);" }
                        span { class: "font-medium",
                            {lang.t("Visual Connect Mode:", "ချိတ်ဆက်မှု မုဒ်:")}
                        }
                        span { style: "color: var(--nv-text-secondary);",
                            {lang.t(
                                "Click or drag from any node to another to link them. Press Esc to cancel.",
                                "အမှတ်တစ်ခုမှ အခြားအမှတ်တစ်ခုသို့ နှိပ်၍ သို့မဟုတ် ဆွဲချပြီး ချိတ်ဆက်ပါ။ ပိတ်ရန် Esc နှိပ်ပါ။",
                            )}
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-1.5",
                        for (rel_val, rel_lbl) in [
                            ("relates to", lang.t("relates to", "ဆက်စပ်သည်")),
                            ("supports", lang.t("supports", "ထောက်ခံသည်")),
                            ("contradicts", lang.t("contradicts", "ဆန့်ကျင်သည်")),
                            ("extends", lang.t("extends", "တိုးချဲ့သည်")),
                            ("cites", lang.t("cites", "ကိုးကားသည်")),
                        ] {
                            {
                                let active_rel = connect_relation().eq_ignore_ascii_case(rel_val)
                                    || connect_relation() == rel_lbl;
                                rsx! {
                                    button {
                                        key: "{rel_val}",
                                        r#type: "button",
                                        class: if active_rel { "nv-chip nv-chip-active text-[0.72rem]" } else { "nv-chip text-[0.72rem]" },
                                        onclick: move |_| connect_relation.set(rel_lbl.to_string()),
                                        "{rel_lbl}"
                                    }
                                }
                            }
                        }
                        input {
                            class: "nv-input text-xs py-1 max-w-[150px]",
                            placeholder: lang.t("Custom label…", "ကိုယ်ပိုင်အမည်…"),
                            value: "{connect_relation}",
                            oninput: move |e| connect_relation.set(e.value()),
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm nv-btn-ghost",
                            onclick: move |_| connect_mode.set(false),
                            {lang.t("Done", "ပြီးပါပြီ")}
                        }
                    }
                }
            }

            // Quick Standalone Node Creator Strip
            if show_new_node() {
                form {
                    class: "nv-glass-strong px-4 py-3 flex flex-wrap items-end gap-2.5",
                    onsubmit: move |evt| {
                        evt.prevent_default();
                        let label = new_node_label().trim().to_string();
                        if label.is_empty() || node_busy() {
                            return;
                        }
                        let kind = new_node_kind();
                        let tags: Vec<String> = new_node_tags()
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        let summary = Some(new_node_summary().trim().to_string())
                            .filter(|s| !s.is_empty());
                        let cur_lang = ui.lang();
                        node_busy.set(true);
                        spawn(async move {
                            match create_graph_node(label.clone(), kind, tags, summary).await {
                                Ok(created) => {
                                    let cid = created.id;
                                    new_node_label.set(String::new());
                                    new_node_tags.set(String::new());
                                    new_node_summary.set(String::new());
                                    show_new_node.set(false);
                                    selected_node.set(Some(created));
                                    graph_res.restart();
                                    let next_tick = focus_req().0 + 1;
                                    focus_req.set((next_tick, Some(cid)));
                                    let msg = if cur_lang.is_my() {
                                        format!("“{label}” အမှတ်အသစ် ထည့်သွင်းပြီးပါပြီ")
                                    } else {
                                        format!("Created node \"{label}\"")
                                    };
                                    ui.notify(msg);
                                }
                                Err(e) => ui.notify_error(e.to_string()),
                            }
                            node_busy.set(false);
                        });
                    },
                    label { class: "flex flex-col gap-1 text-xs flex-1 min-w-[180px]",
                        span { style: "color: var(--nv-text-muted);",
                            {lang.t("Node Label", "အမှတ်အမည်")}
                        }
                        input {
                            class: "nv-input text-xs py-1.5",
                            required: true,
                            placeholder: lang.t("e.g., Transformer Scaling Laws", "ဥပမာ - ပုဂံခေတ် ဗိသုကာ"),
                            value: "{new_node_label}",
                            oninput: move |e| new_node_label.set(e.value()),
                        }
                    }
                    label { class: "flex flex-col gap-1 text-xs w-full sm:w-[135px]",
                        span { style: "color: var(--nv-text-muted);",
                            {lang.t("Kind", "အမျိုးအစား")}
                        }
                        select {
                            class: "nv-select text-xs py-1.5",
                            onchange: move |e| new_node_kind.set(NodeKind::from_str_lossy(&e.value())),
                            option { value: "concept", selected: new_node_kind() == NodeKind::Concept, {lang.t("Concept ◆", "အယူအဆ ◆")} }
                            option { value: "note", selected: new_node_kind() == NodeKind::Note, {lang.t("Note ●", "မှတ်စု ●")} }
                            option { value: "source", selected: new_node_kind() == NodeKind::Source, {lang.t("Source ■", "ရင်းမြစ် ■")} }
                        }
                    }
                    label { class: "flex flex-col gap-1 text-xs w-full sm:w-[170px]",
                        span { style: "color: var(--nv-text-muted);",
                            {lang.t("Tags (optional)", "တဂ်များ (ရွေးချယ်ခွင့်)")}
                        }
                        input {
                            class: "nv-input nv-mono text-xs py-1.5",
                            placeholder: lang.t("ai, study", "သမိုင်း, လေ့လာမှု"),
                            value: "{new_node_tags}",
                            oninput: move |e| new_node_tags.set(e.value()),
                        }
                    }
                    label { class: "flex flex-col gap-1 text-xs flex-1 min-w-[180px]",
                        span { style: "color: var(--nv-text-muted);",
                            {lang.t("Summary (optional)", "အကျဉ်းချုပ် (ရွေးချယ်ခွင့်)")}
                        }
                        input {
                            class: "nv-input text-xs py-1.5",
                            placeholder: lang.t("Short description…", "အကျဉ်းချုပ် ရေးရန်…"),
                            value: "{new_node_summary}",
                            oninput: move |e| new_node_summary.set(e.value()),
                        }
                    }
                    div { class: "flex items-center gap-1.5",
                        button {
                            r#type: "submit",
                            class: "nv-btn nv-btn-sm nv-btn-primary",
                            disabled: node_busy(),
                            if node_busy() {
                                {lang.t("Creating…", "ထည့်နေပါသည်…")}
                            } else {
                                {lang.t("Create Node", "အမှတ်ထည့်ရန်")}
                            }
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm nv-btn-ghost",
                            onclick: move |_| show_new_node.set(false),
                            {lang.t("Cancel", "မလုပ်တော့ပါ")}
                        }
                    }
                }
            }

            // Full-Screen Graph Canvas + Docked Note & Backlinks Inspector
            div { class: "relative flex-1 grid grid-cols-1 md:grid-cols-12 gap-3 min-h-[58dvh] md:min-h-[74vh]",
                div {
                    class: if selected_node.read().is_some() {
                        "md:col-span-8 nv-glass p-2 relative overflow-hidden"
                    } else {
                        "md:col-span-12 nv-glass p-2 relative overflow-hidden"
                    },
                    if graph_loading {
                        div { class: "h-[56dvh] min-h-[340px] sm:h-[66vh] md:h-[74vh] flex items-center justify-center text-sm opacity-70",
                            {lang.t("Loading knowledge graph…", "ဗဟုသုတဂရပ်ကို ဖွင့်နေပါသည်…")}
                        }
                    } else if snapshot.nodes.is_empty() {
                        div { class: "h-[54dvh] min-h-[320px] md:h-[72vh] flex flex-col items-center justify-center gap-3 text-sm opacity-75 px-4 text-center",
                            span { {lang.t("Your knowledge graph has no nodes yet.", "ဂရပ်တွင် အမှတ်များ မရှိသေးပါ။")} }
                            div { class: "flex items-center gap-2",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-primary nv-btn-sm",
                                    onclick: move |_| show_new_node.set(true),
                                    {lang.t("+ Create First Node", "+ ပထမဆုံး အမှတ်ထည့်ရန်")}
                                }
                                Link {
                                    to: Route::Collection { edit: Some("new".into()) },
                                    class: "nv-btn nv-btn-sm",
                                    {lang.t("Write a Note", "မှတ်စုရေးရန်")}
                                }
                            }
                        }
                    } else {
                        GraphCanvas {
                            canvas_id: "nv-fullscreen-graph".to_string(),
                            snapshot: snapshot.clone(),
                            filter,
                            color_mode: color_mode(),
                            is_dark,
                            is_cyberpunk,
                            reduced_motion: reduced,
                            height_class: "h-[56dvh] min-h-[340px] sm:h-[66vh] md:h-[74vh]".to_string(),
                            fit_trigger: fit_trigger(),
                            reheat_trigger: reheat_trigger(),
                            connect_mode: connect_mode(),
                            zoom_req: zoom_req(),
                            focus_req: focus_req(),
                            pin_req: pin_req(),
                            on_select: move |n| {
                                delete_confirm_id.set(None);
                                selected_node.set(n);
                            },
                            on_hover: Some(EventHandler::new(move |n| hovered_node.set(n))),
                            on_double_click: Some(EventHandler::new(move |n: GraphNode| {
                                if let Some(item_id) = n.knowledge_item_id {
                                    nav.push(Route::Collection {
                                        edit: Some(item_id.to_string()),
                                    });
                                }
                            })),
                            on_zoom_change: Some(EventHandler::new(move |pct| zoom_pct.set(pct))),
                            on_connect: Some(EventHandler::new(move |(src, dst): (GraphNode, GraphNode)| {
                                let rel = connect_relation();
                                let src_label = src.label.clone();
                                let dst_label = dst.label.clone();
                                let cur_lang = ui.lang();
                                spawn(async move {
                                    match create_graph_edge(src.id, dst.id, rel.clone()).await {
                                        Ok(created) => {
                                            graph_res.restart();
                                            if let Some(cur) = selected_node.read().as_ref() {
                                                if cur.id == src.id || cur.id == dst.id {
                                                    if let Ok(bl) = get_node_backlinks(cur.id).await {
                                                        backlinks.set(bl);
                                                    }
                                                }
                                            }
                                            let msg = if created {
                                                if cur_lang.is_my() {
                                                    format!("“{src_label}” → “{dst_label}” ချိတ်ဆက်ပြီးပါပြီ ({rel})")
                                                } else {
                                                    format!("Connected \"{src_label}\" → \"{dst_label}\" ({rel})")
                                                }
                                            } else if cur_lang.is_my() {
                                                format!("“{src_label}” နှင့် “{dst_label}” ကို ချိတ်ဆက်ထားပြီးသားဖြစ်ပါသည်")
                                            } else {
                                                format!("\"{src_label}\" and \"{dst_label}\" are already connected")
                                            };
                                            ui.notify(msg);
                                        }
                                        Err(e) => ui.notify_error(e.to_string()),
                                    }
                                });
                            })),
                            on_delete_key: Some(EventHandler::new(move |target: GraphNode| {
                                let nid = target.id;
                                let label = target.label.clone();
                                let cur_lang = ui.lang();
                                spawn(async move {
                                    match delete_graph_node(nid, false).await {
                                        Ok(true) => {
                                            selected_node.set(None);
                                            delete_confirm_id.set(None);
                                            graph_res.restart();
                                            let msg = if cur_lang.is_my() {
                                                format!("“{label}” ကို ဂရပ်မှ ဖယ်ရှားပြီးပါပြီ")
                                            } else {
                                                format!("Removed \"{label}\" from graph")
                                            };
                                            ui.notify(msg);
                                        }
                                        Ok(false) => {}
                                        Err(e) => ui.notify_error(e.to_string()),
                                    }
                                });
                            })),
                        }
                    }

                    // Bottom-left Telemetry & Shape Legend
                    div { class: "absolute bottom-3 left-3 right-3 sm:right-auto nv-glass-strong px-3 py-1.5 sm:px-3.5 sm:py-2 rounded-xl flex flex-wrap items-center gap-2 sm:gap-3 text-[0.72rem]",
                        span { class: "nv-mono nv-tabular",
                            if lang.is_my() {
                                if visible_node_count != snapshot.nodes.len() {
                                    "အမှတ် {visible_node_count}/{snapshot.nodes.len()} · အချိတ် {snapshot.edges.len()}"
                                } else {
                                    "အမှတ် {snapshot.nodes.len()} · အချိတ် {snapshot.edges.len()}"
                                }
                            } else if visible_node_count != snapshot.nodes.len() {
                                "{visible_node_count} / {snapshot.nodes.len()} nodes · {snapshot.edges.len()} links"
                            } else {
                                "{snapshot.nodes.len()} nodes · {snapshot.edges.len()} links"
                            }
                        }
                        span { class: "hidden sm:inline opacity-65",
                            {lang.t(
                                "● Note  ◆ Concept  ■ Source · Shift+Drag to connect · Del to remove",
                                "● မှတ်စု  ◆ အယူအဆ  ■ ရင်းမြစ် · Shift+Drag ဖြင့်ချိတ် · Del ဖြင့်ဖျက်",
                            )}
                        }
                    }

                    // Hover Peek Card (bottom-right)
                    if let Some(peek) = hover_peek {
                        div { class: "absolute bottom-4 right-4 max-w-[290px] nv-glass-strong p-3.5 rounded-2xl flex flex-col gap-1.5 pointer-events-none",
                            div { class: "flex items-center justify-between gap-2",
                                span { class: "text-xs font-semibold truncate", "{peek.label}" }
                                StatusBadge { status: peek.verification_status }
                            }
                            if let Some(summary) = peek.summary {
                                p { class: "text-[0.74rem] m-0 line-clamp-2 leading-snug", style: "color: var(--nv-text-secondary);",
                                    "{summary}"
                                }
                            }
                            span { class: "text-[0.68rem] opacity-65",
                                if lang.is_my() {
                                    "{lang.node_kind_label(peek.kind)} · အချိတ် {peek.degree} ခု"
                                } else {
                                    "{lang.node_kind_label(peek.kind)} · {peek.degree} links"
                                }
                            }
                        }
                    }
                }

                // Side Inspector, Manual Edge Editor & Backlinks Panel
                if let Some(node) = selected_node.read().clone() {
                    {
                        let node_id = node.id;
                        let is_pinned = pinned_nodes.read().contains(&node_id);
                        let other_nodes: Vec<GraphNode> = snapshot
                            .nodes
                            .iter()
                            .filter(|n| n.id != node_id)
                            .cloned()
                            .collect();
                        let cur_lang = lang;
                        rsx! {
                            aside { class: "md:col-span-4 nv-glass-strong p-4 sm:p-5 flex flex-col gap-4 md:max-h-[76vh] md:overflow-y-auto",
                                div { class: "flex items-start justify-between gap-2",
                                    div { class: "flex flex-col gap-1",
                                        span { class: "text-xs", style: "color: var(--nv-text-muted);",
                                            if cur_lang.is_my() {
                                                "{cur_lang.node_kind_label(node.kind)} · အချိတ် {node.degree} ခု"
                                            } else {
                                                "{cur_lang.node_kind_label(node.kind)} · {node.degree} links"
                                            }
                                        }
                                        h2 { class: "text-lg font-semibold leading-snug m-0", "{node.label}" }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "nv-btn nv-btn-sm nv-btn-ghost",
                                        "aria-label": cur_lang.t("Close inspector", "အသေးစိတ် ပိတ်ရန်"),
                                        onclick: move |_| selected_node.set(None),
                                        "×"
                                    }
                                }

                                div { class: "flex flex-wrap items-center gap-2",
                                    StatusBadge { status: node.verification_status }
                                    for t in &node.tags {
                                        span { class: "nv-tag nv-mono", "#{t}" }
                                    }
                                }

                                div { class: "flex flex-wrap items-center gap-1.5",
                                    button {
                                        r#type: "button",
                                        class: if local_mode() { "nv-btn nv-btn-sm nv-btn-ember" } else { "nv-btn nv-btn-sm" },
                                        onclick: move |_| local_mode.set(!local_mode()),
                                        if local_mode() {
                                            {cur_lang.t("Show Full Graph", "ဂရပ်အပြည့်ပြရန်")}
                                        } else {
                                            {cur_lang.t("Local View", "အနီးနားသာပြရန်")}
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: if is_pinned { "nv-btn nv-btn-sm nv-btn-ember" } else { "nv-btn nv-btn-sm" },
                                        onclick: move |_| {
                                            let next_pin = !pinned_nodes.read().contains(&node_id);
                                            let mut set = pinned_nodes.read().clone();
                                            if next_pin {
                                                set.insert(node_id);
                                            } else {
                                                set.remove(&node_id);
                                            }
                                            pinned_nodes.set(set);
                                            pin_req.set((pin_req().0 + 1, Some((node_id, next_pin))));
                                        },
                                        if is_pinned {
                                            {cur_lang.t("Unpin", "ပင်ဖြုတ်ရန်")}
                                        } else {
                                            {cur_lang.t("Pin", "ပင်ထိုးရန်")}
                                        }
                                    }
                                    if let Some(item_id) = node.knowledge_item_id {
                                        Link {
                                            to: Route::Collection {
                                                edit: Some(item_id.to_string()),
                                            },
                                            class: "nv-btn nv-btn-sm",
                                            {cur_lang.t("Edit Note", "မှတ်စုပြင်ရန်")}
                                        }
                                        Link {
                                            to: Route::Verify {
                                                item: Some(item_id.to_string()),
                                            },
                                            class: "nv-btn nv-btn-sm nv-btn-primary",
                                            {cur_lang.t("Verify", "စစ်ဆေးရန်")}
                                        }
                                    }
                                    if delete_confirm_id() == Some(node_id) {
                                        {
                                            let label_del = node.label.clone();
                                            let has_backing = node.knowledge_item_id.is_some();
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    class: "nv-btn nv-btn-sm nv-btn-ember",
                                                    onclick: move |_| {
                                                        let lbl = label_del.clone();
                                                        spawn(async move {
                                                            match delete_graph_node(node_id, false).await {
                                                                Ok(_) => {
                                                                    selected_node.set(None);
                                                                    delete_confirm_id.set(None);
                                                                    graph_res.restart();
                                                                    let msg = if cur_lang.is_my() {
                                                                        format!("“{lbl}” ကို ဂရပ်မှ ဖယ်ရှားပြီးပါပြီ")
                                                                    } else {
                                                                        format!("Removed \"{lbl}\" from graph")
                                                                    };
                                                                    ui.notify(msg);
                                                                }
                                                                Err(e) => ui.notify_error(e.to_string()),
                                                            }
                                                        });
                                                    },
                                                    if has_backing {
                                                        {cur_lang.t("Remove Node Only", "အမှတ်သာ ဖျက်ရန်")}
                                                    } else {
                                                        {cur_lang.t("Delete Node", "အမှတ် ဖျက်ရန်")}
                                                    }
                                                }
                                                if has_backing {
                                                    {
                                                        let label_both = node.label.clone();
                                                        rsx! {
                                                            button {
                                                                r#type: "button",
                                                                class: "nv-btn nv-btn-sm nv-btn-ember",
                                                                onclick: move |_| {
                                                                    let lbl = label_both.clone();
                                                                    spawn(async move {
                                                                        match delete_graph_node(node_id, true).await {
                                                                            Ok(_) => {
                                                                                selected_node.set(None);
                                                                                delete_confirm_id.set(None);
                                                                                ui.bump_vault();
                                                                                graph_res.restart();
                                                                                let msg = if cur_lang.is_my() {
                                                                                    format!("“{lbl}” နှင့် မှတ်စုကိုပါ ဖျက်ပြီးပါပြီ")
                                                                                } else {
                                                                                    format!("Deleted \"{lbl}\" and its note")
                                                                                };
                                                                                ui.notify(msg);
                                                                            }
                                                                            Err(e) => ui.notify_error(e.to_string()),
                                                                        }
                                                                    });
                                                                },
                                                                {cur_lang.t("Delete Node + Note", "အမှတ် + မှတ်စု ဖျက်ရန်")}
                                                            }
                                                        }
                                                    }
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                                    onclick: move |_| delete_confirm_id.set(None),
                                                    {cur_lang.t("Cancel", "မလုပ်တော့ပါ")}
                                                }
                                            }
                                        }
                                    } else {
                                        button {
                                            r#type: "button",
                                            class: "nv-btn nv-btn-sm nv-btn-ghost",
                                            style: "color: var(--nv-disputed);",
                                            onclick: move |_| delete_confirm_id.set(Some(node_id)),
                                            {cur_lang.t("Delete Node", "အမှတ်ဖျက်ရန်")}
                                        }
                                    }
                                }

                                // Full Note Content if backed by a KnowledgeItem
                                div { class: "rounded-2xl border p-4", style: "border-color: var(--nv-border); background: var(--nv-glass-subtle);",
                                    if let Some(item) = selected_item.read().clone() {
                                        if let Some(ref url) = item.source_url {
                                            a {
                                                href: "{url}",
                                                target: "_blank",
                                                rel: "noopener noreferrer",
                                                class: "block text-xs nv-mono mb-3 truncate no-underline",
                                                style: "color: var(--nv-accent);",
                                                if cur_lang.is_my() {
                                                    "ရင်းမြစ် ↗ {url}"
                                                } else {
                                                    "Source ↗ {url}"
                                                }
                                            }
                                        }
                                        MarkdownPreview { content: item.content }
                                    } else if let Some(summary) = node.summary {
                                        p { class: "text-sm m-0 leading-relaxed", style: "color: var(--nv-text-secondary);",
                                            "{summary}"
                                        }
                                    } else {
                                        p { class: "text-xs m-0 opacity-65",
                                            {cur_lang.t(
                                                "Concept node linked to your notes.",
                                                "မှတ်စုများနှင့် ချိတ်ဆက်ထားသော အယူအဆအမှတ်။",
                                            )}
                                        }
                                    }
                                }

                                // Manual Edge Creator
                                div { class: "rounded-2xl border p-3.5 flex flex-col gap-2.5", style: "border-color: var(--nv-border); background: var(--nv-glass-subtle);",
                                    span { class: "text-xs font-medium", style: "color: var(--nv-text-secondary);",
                                        {cur_lang.t("Connect to Another Node", "အခြားအမှတ်နှင့် ချိတ်ဆက်ရန်")}
                                    }
                                    select {
                                        class: "nv-select text-xs py-1.5",
                                        value: "{new_edge_target}",
                                        onchange: move |e| new_edge_target.set(e.value()),
                                        option { value: "", {cur_lang.t("Choose target node…", "ချိတ်ဆက်မည့်အမှတ် ရွေးပါ…")} }
                                        for cand in other_nodes {
                                            option { value: "{cand.id}", "{cand.label}" }
                                        }
                                    }
                                    div { class: "flex items-center gap-2",
                                        input {
                                            class: "nv-input text-xs py-1.5 flex-1",
                                            placeholder: cur_lang.t("Relation (e.g., supports, relates to)", "ဆက်စပ်မှု (ဥပမာ - ထောက်ခံသည်)"),
                                            value: "{new_edge_relation}",
                                            oninput: move |e| new_edge_relation.set(e.value()),
                                        }
                                        button {
                                            r#type: "button",
                                            class: "nv-btn nv-btn-sm shrink-0",
                                            disabled: edge_busy() || new_edge_target().is_empty(),
                                            onclick: move |_| {
                                                let Ok(tid) = Uuid::parse_str(&new_edge_target()) else {
                                                    return;
                                                };
                                                let rel = new_edge_relation();
                                                edge_busy.set(true);
                                                spawn(async move {
                                                    match create_graph_edge(node_id, tid, rel).await {
                                                        Ok(created) => {
                                                            new_edge_target.set(String::new());
                                                            graph_res.restart();
                                                            if let Ok(bl) = get_node_backlinks(node_id).await {
                                                                backlinks.set(bl);
                                                            }
                                                            ui.notify(if created {
                                                                cur_lang.t("Link added to graph", "ချိတ်ဆက်မှု ထည့်သွင်းပြီးပါပြီ")
                                                            } else {
                                                                cur_lang.t("Connection already exists", "ဤချိတ်ဆက်မှု ရှိပြီးသားဖြစ်ပါသည်")
                                                            });
                                                        }
                                                        Err(e) => ui.notify_error(e.to_string()),
                                                    }
                                                    edge_busy.set(false);
                                                });
                                            },
                                            {cur_lang.t("Add Link", "ချိတ်ဆက်ရန်")}
                                        }
                                    }
                                }

                                // Backlinks & Outgoing Connections Panel
                                div { class: "flex flex-col gap-2",
                                    h3 { class: "text-xs font-medium m-0", style: "color: var(--nv-text-muted);",
                                        if cur_lang.is_my() {
                                            "ချိတ်ဆက်ထားသော အမှတ်များ ({backlinks.read().len()})"
                                        } else {
                                            "Connected Nodes ({backlinks.read().len()})"
                                        }
                                    }
                                    if backlinks.read().is_empty() {
                                        p { class: "text-xs m-0 opacity-65",
                                            {cur_lang.t("No connected nodes yet.", "ချိတ်ဆက်ထားသော အမှတ် မရှိသေးပါ။")}
                                        }
                                    } else {
                                        div { class: "flex flex-col gap-1.5",
                                            for bl in backlinks.read().clone() {
                                                {
                                                    let mut focus_fn = focus_node_by_id.clone();
                                                    let tid = bl.node_id;
                                                    let eid = bl.edge_id;
                                                    let arrow = if bl.direction == "incoming" { "←" } else { "→" };
                                                    rsx! {
                                                        div {
                                                            key: "{eid}",
                                                            class: "nv-glass-subtle px-3 py-2 flex items-center justify-between gap-2",
                                                            button {
                                                                r#type: "button",
                                                                class: "flex-1 min-w-0 text-left bg-transparent border-none p-0 text-inherit cursor-pointer flex flex-col",
                                                                onclick: move |_| focus_fn(tid),
                                                                span { class: "text-xs font-medium truncate hover:underline", "{bl.label}" }
                                                                span { class: "text-[0.7rem] opacity-65", "{arrow} {bl.relation}" }
                                                            }
                                                            div { class: "flex items-center gap-1.5 shrink-0",
                                                                StatusBadge { status: bl.verification_status }
                                                                button {
                                                                    r#type: "button",
                                                                    class: "nv-btn nv-btn-sm nv-btn-ghost px-1.5 py-0.5",
                                                                    title: cur_lang.t("Remove link", "ချိတ်ဆက်မှု ဖျက်ရန်"),
                                                                    "aria-label": cur_lang.t("Remove link", "ချိတ်ဆက်မှု ဖျက်ရန်"),
                                                                    onclick: move |_| {
                                                                        spawn(async move {
                                                                            match delete_graph_edge(eid).await {
                                                                                Ok(()) => {
                                                                                    graph_res.restart();
                                                                                    if let Ok(next_bl) = get_node_backlinks(node_id).await {
                                                                                        backlinks.set(next_bl);
                                                                                    }
                                                                                    ui.notify(cur_lang.t("Link removed", "ချိတ်ဆက်မှု ဖျက်ပြီးပါပြီ"));
                                                                                }
                                                                                Err(e) => ui.notify_error(e.to_string()),
                                                                            }
                                                                        });
                                                                    },
                                                                    "×"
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
