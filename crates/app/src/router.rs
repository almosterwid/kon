use dioxus::prelude::*;
use neurovault_core::CreateKnowledgeInput;

use crate::{
    components::{CommandPalette, Navbar},
    pages::{
        assistant::AssistantPage, auth::AuthPage, collection::CollectionPage, graph::GraphPage,
        home::HomePage, settings::SettingsPage, verify::VerifyPage,
    },
    server::api::create_knowledge_item,
    state::UiState,
};

#[derive(Debug, Clone, Routable, PartialEq)]
#[rustfmt::skip]
pub enum Route {
    #[layout(AppLayout)]
        #[route("/")]
        Home {},
        #[route("/collection?:edit")]
        Collection { edit: Option<String> },
        #[route("/graph?:node&:q")]
        Graph { node: Option<String>, q: Option<String> },
        #[route("/verify?:item")]
        Verify { item: Option<String> },
        #[route("/assistant")]
        Assistant {},
        #[route("/settings")]
        Settings {},
        #[route("/auth")]
        Auth {},
}

#[component]
fn Home() -> Element {
    rsx! { HomePage {} }
}

#[component]
fn Collection(edit: Option<String>) -> Element {
    rsx! { CollectionPage { edit } }
}

#[component]
fn Graph(node: Option<String>, q: Option<String>) -> Element {
    rsx! { GraphPage { node, q } }
}

#[component]
fn Verify(item: Option<String>) -> Element {
    rsx! { VerifyPage { item } }
}

#[component]
fn Assistant() -> Element {
    rsx! { AssistantPage {} }
}

#[component]
fn Settings() -> Element {
    rsx! { SettingsPage {} }
}

#[component]
fn Auth() -> Element {
    rsx! { AuthPage {} }
}

#[component]
fn AppLayout() -> Element {
    let mut ui = use_context::<UiState>();
    let route = use_route::<Route>();
    let lang = ui.lang();
    let toast_opt = ui.toast.read().clone();
    let undo_item_opt = ui.undo_deleted_item.read().clone();

    // Auto-dismiss toasts after a short window (longer when Undo is available)
    #[cfg(target_arch = "wasm32")]
    {
        let mut toast_gen = use_signal(|| 0u64);
        use_effect(move || {
            let current = ui.toast.read().clone();
            if current.is_none() {
                return;
            }
            let has_undo = ui.undo_deleted_item.peek().is_some();
            let next_gen = *toast_gen.peek() + 1;
            toast_gen.set(next_gen);
            let delay_ms = if has_undo { 6500 } else { 4200 };
            spawn(async move {
                let promise = js_sys::Promise::new(&mut |resolve, _| {
                    if let Some(win) = web_sys::window() {
                        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                            &resolve, delay_ms,
                        );
                    }
                });
                let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                if *toast_gen.peek() == next_gen {
                    ui.undo_deleted_item.set(None);
                    ui.toast.set(None);
                }
            });
        });
    }

    // Clear stale toasts on route navigation
    let mut last_route = use_signal(|| route.clone());
    if *last_route.peek() != route {
        last_route.set(route.clone());
        if ui.toast.peek().is_some() {
            ui.undo_deleted_item.set(None);
            ui.toast.set(None);
        }
    }

    // Global Ctrl+K / Cmd+K shortcut listener for Command Palette
    #[cfg(target_arch = "wasm32")]
    {
        let mut palette_sig = ui.command_palette_open;
        let mut mounted = use_signal(|| false);
        use_effect(move || {
            if mounted() {
                return;
            }
            mounted.set(true);
            use wasm_bindgen::{closure::Closure, JsCast};
            use web_sys::KeyboardEvent;

            if let Some(win) = web_sys::window() {
                let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |evt: KeyboardEvent| {
                    let key = evt.key();
                    if (evt.meta_key() || evt.ctrl_key()) && key.eq_ignore_ascii_case("k") {
                        evt.prevent_default();
                        let cur = *palette_sig.peek();
                        palette_sig.set(!cur);
                    } else if key == "Escape" && *palette_sig.peek() {
                        evt.prevent_default();
                        palette_sig.set(false);
                    }
                });
                let _ =
                    win.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
                cb.forget();
            }
        });
    }

    rsx! {
        div { class: "nv-shell",
            Navbar {}
            div { class: "flex-1 flex flex-col",
                Outlet::<Route> {}
            }
            CommandPalette {}

            if let Some((msg, is_err)) = toast_opt {
                div {
                    class: "fixed bottom-4 left-3 right-3 sm:left-auto sm:right-5 sm:bottom-5 z-50 nv-toast px-4 py-3 rounded-2xl sm:max-w-md flex items-center gap-3 text-xs",
                    style: if is_err {
                        "border-color: rgba(245, 158, 11, 0.45);"
                    } else {
                        "border-color: rgba(16, 185, 129, 0.40);"
                    },
                    role: "status",
                    span {
                        class: "nv-dot shrink-0",
                        style: if is_err { "background: #F59E0B;" } else { "background: #10B981;" },
                    }
                    span { class: "leading-snug", "{msg}" }

                    if let Some(deleted_item) = undo_item_opt {
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm nv-btn-primary ml-1",
                            onclick: move |_| {
                                let restore = deleted_item.clone();
                                ui.undo_deleted_item.set(None);
                                ui.toast.set(None);
                                spawn(async move {
                                    match create_knowledge_item(CreateKnowledgeInput {
                                        title: restore.title.clone(),
                                        content: restore.content,
                                        source_kind: restore.source_kind,
                                        source_url: restore.source_url,
                                        source_label: restore.source_label,
                                        tags: restore.tags,
                                    }).await {
                                        Ok(_) => {
                                            ui.bump_vault();
                                            let msg = if ui.lang().is_my() {
                                                format!("“{}” ကို ပြန်လည်သိမ်းဆည်းပြီးပါပြီ", restore.title)
                                            } else {
                                                format!("Restored \"{}\"", restore.title)
                                            };
                                            ui.notify(msg);
                                        }
                                        Err(e) => {
                                            let msg = if ui.lang().is_my() {
                                                format!("ပြန်ယူမရပါ: {e}")
                                            } else {
                                                format!("Undo failed: {e}")
                                            };
                                            ui.notify_error(msg);
                                        }
                                    }
                                });
                            },
                            {lang.t("Undo", "ပြန်ယူရန်")}
                        }
                    }

                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm nv-btn-ghost px-1.5 py-0.5 ml-0.5",
                        "aria-label": lang.t("Dismiss notification", "အသိပေးချက် ပိတ်ရန်"),
                        onclick: move |_| {
                            ui.undo_deleted_item.set(None);
                            ui.toast.set(None);
                        },
                        "×"
                    }
                }
            }
        }
    }
}
