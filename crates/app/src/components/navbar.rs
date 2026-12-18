use dioxus::prelude::*;
use neurovault_core::ThemePreference;

use crate::{
    router::Route,
    server::api::{logout_user, update_user_preferences},
    state::UiState,
    LOGO_ASSET,
};

#[component]
pub fn Navbar() -> Element {
    let mut ui = use_context::<UiState>();
    let route = use_route::<Route>();
    let nav = use_navigator();
    let mut mobile_open = use_signal(|| false);

    let theme_label = ui.theme_label();
    let theme_attr = ui.theme_attr();
    let reduced = *ui.reduced_motion.read();
    let user_opt = ui.current_user.read().clone();
    let active_job = ui
        .recent_jobs
        .read()
        .iter()
        .find(|j| j.state == "running" || j.state == "queued")
        .cloned();

    let toggle_theme = move |_| {
        let next = match ui.theme_attr() {
            "midnight" => ThemePreference::Cyberpunk,
            "cyberpunk" => ThemePreference::Light,
            _ => ThemePreference::Midnight,
        };
        ui.theme.set(next);
        let rm = *ui.reduced_motion.read();
        #[cfg(target_arch = "wasm32")]
        persist_local_prefs(next, rm);
        spawn(async move {
            let _ = update_user_preferences(next, rm).await;
        });
    };

    let toggle_motion = move |_| {
        let next_rm = !*ui.reduced_motion.read();
        ui.reduced_motion.set(next_rm);
        let th = *ui.theme.read();
        #[cfg(target_arch = "wasm32")]
        persist_local_prefs(th, next_rm);
        spawn(async move {
            let _ = update_user_preferences(th, next_rm).await;
        });
    };

    let do_logout = move |_| {
        spawn(async move {
            match logout_user().await {
                Ok(()) => {
                    ui.current_user.set(None);
                    ui.notify("Signed out");
                    nav.push(Route::Home {});
                }
                Err(e) => ui.notify_error(format!("Sign out failed: {e}")),
            }
        });
    };

    let link_cls = |active: bool| {
        if active {
            "nv-nav-link nv-nav-link-active"
        } else {
            "nv-nav-link"
        }
    };

    rsx! {
        header { class: "nv-navbar-wrap",
            nav { class: "nv-navbar", "aria-label": "Primary Navigation",
                // Brand crest + wordmark
                Link {
                    to: Route::Home {},
                    class: "flex items-center gap-3 no-underline text-inherit shrink-0",
                    div { class: "nv-logo-crest",
                        img {
                            src: LOGO_ASSET,
                            alt: "Kon phoenix crest logo",
                        }
                    }
                    div { class: "flex flex-col leading-tight",
                        span { class: "text-[1.02rem] font-semibold tracking-[-0.025em]",
                            "Kon"
                        }
                        span { class: "text-[0.66rem] uppercase tracking-[0.14em] opacity-60 nv-mono",
                            "Epistemic Graph"
                        }
                    }
                }

                // Desktop Navigation
                div { class: "nv-nav-links nv-desktop-only",
                    Link { to: Route::Home {}, class: link_cls(matches!(route, Route::Home {})), "Home" }
                    Link { to: Route::Collection { edit: None }, class: link_cls(matches!(route, Route::Collection { .. })), "Collection" }
                    Link { to: Route::Graph { node: None, q: None }, class: link_cls(matches!(route, Route::Graph { .. })), "Graph" }
                    Link { to: Route::Verify { item: None }, class: link_cls(matches!(route, Route::Verify { .. })), "Verify" }
                    Link { to: Route::Assistant {}, class: link_cls(matches!(route, Route::Assistant {})), "Assistant" }
                    Link { to: Route::Settings {}, class: link_cls(matches!(route, Route::Settings {})), "Settings" }
                }

                // Right Controls
                div { class: "flex items-center gap-2",
                    // Command Palette Trigger
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm nv-mono",
                        title: "Open Command Palette (Ctrl+K / Cmd+K)",
                        onclick: move |_| ui.command_palette_open.set(true),
                        span { class: "text-xs", "⌘K" }
                    }
                    if let Some(job) = active_job {
                        div {
                            class: "nv-glass-subtle px-3 py-1.5 text-xs flex items-center gap-2 nv-mono",
                            title: "{job.detail}",
                            span { class: "nv-dot", style: "background: #4F8BFF;" }
                            span { "{job.progress}%" }
                        }
                    }

                    // Reduced Motion Toggle
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm",
                        title: if reduced { "Motion calmed — click to restore neural animation" } else { "Calm background animation (Reduced Motion)" },
                        "aria-pressed": "{reduced}",
                        onclick: toggle_motion,
                        span { class: "text-xs",
                            if reduced { "Still" } else { "Motion" }
                        }
                    }

                    // Theme Cycle (Midnight → Cyberpunk → Light)
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm",
                        title: "Cycle theme: Midnight → Yellow Cyberpunk → Light",
                        "aria-label": "Cycle color theme",
                        onclick: toggle_theme,
                        span {
                            class: "nv-dot",
                            style: match theme_attr {
                                "cyberpunk" => "background: #fcee0a;",
                                "light" => "background: #2563eb;",
                                _ => "background: #5b93ff;",
                            },
                        }
                        span { class: "text-xs", "{theme_label}" }
                    }

                    if let Some(user) = user_opt {
                        div { class: "hidden sm:flex items-center gap-2 pl-1",
                            span { class: "text-xs opacity-80 max-w-[120px] truncate", "{user.display_name}" }
                            button {
                                r#type: "button",
                                class: "nv-btn nv-btn-sm nv-btn-ghost",
                                onclick: do_logout,
                                "Sign out"
                            }
                        }
                    } else {
                        Link {
                            to: Route::Auth {},
                            class: "nv-btn nv-btn-sm nv-btn-primary",
                            "Sign in"
                        }
                    }

                    // Mobile menu toggle
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-icon nv-mobile-only",
                        "aria-label": "Toggle navigation menu",
                        onclick: move |_| mobile_open.set(!mobile_open()),
                        "≡"
                    }
                }
            }

            // Mobile Drawer
            if mobile_open() {
                div { class: "nv-glass-strong mt-2 p-3 flex flex-col gap-1 sm:hidden",
                    Link { to: Route::Home {}, class: link_cls(matches!(route, Route::Home {})), onclick: move |_| mobile_open.set(false), "Home" }
                    Link { to: Route::Collection { edit: None }, class: link_cls(matches!(route, Route::Collection { .. })), onclick: move |_| mobile_open.set(false), "Collection" }
                    Link { to: Route::Graph { node: None, q: None }, class: link_cls(matches!(route, Route::Graph { .. })), onclick: move |_| mobile_open.set(false), "Knowledge Graph" }
                    Link { to: Route::Verify { item: None }, class: link_cls(matches!(route, Route::Verify { .. })), onclick: move |_| mobile_open.set(false), "Fact Verification" }
                    Link { to: Route::Assistant {}, class: link_cls(matches!(route, Route::Assistant {})), onclick: move |_| mobile_open.set(false), "Kon Assistant" }
                    Link { to: Route::Settings {}, class: link_cls(matches!(route, Route::Settings {})), onclick: move |_| mobile_open.set(false), "AI & Firecrawl Settings" }
                    Link { to: Route::Auth {}, class: link_cls(matches!(route, Route::Auth {})), onclick: move |_| mobile_open.set(false), "Account" }
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn persist_local_prefs(theme: ThemePreference, reduced_motion: bool) {
    if let Some(win) = web_sys::window() {
        if let Ok(Some(storage)) = win.local_storage() {
            let _ = storage.set_item("nv_theme", theme.as_str());
            let _ = storage.set_item("nv_reduced_motion", if reduced_motion { "1" } else { "0" });
        }
    }
}
