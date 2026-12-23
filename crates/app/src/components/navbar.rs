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

    let lang = ui.lang();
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

    let toggle_lang = move |_| {
        let next = ui.lang().toggle();
        ui.set_lang(next);
    };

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
        let cur_lang = ui.lang();
        spawn(async move {
            match logout_user().await {
                Ok(()) => {
                    ui.current_user.set(None);
                    ui.notify(cur_lang.t("Signed out", "အကောင့်မှ ထွက်ပြီးပါပြီ"));
                    nav.push(Route::Home {});
                }
                Err(e) => ui.notify_error(format!(
                    "{}: {e}",
                    cur_lang.t("Could not sign out", "အကောင့်မှ ထွက်မရပါ")
                )),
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
            nav { class: "nv-navbar", "aria-label": lang.t("Primary Navigation", "ပင်မ လမ်းညွှန်"),
                // Brand crest + wordmark
                Link {
                    to: Route::Home {},
                    class: "flex items-center gap-3 no-underline text-inherit shrink-0",
                    div { class: "nv-logo-crest",
                        img {
                            src: LOGO_ASSET,
                            alt: "Kon",
                        }
                    }
                    div { class: "flex flex-col leading-tight",
                        span { class: "text-[1.02rem] font-semibold tracking-[-0.025em]",
                            "Kon"
                        }
                        span { class: "hidden sm:block text-[0.66rem] uppercase tracking-[0.12em] opacity-60 nv-mono",
                            {lang.t("Knowledge Graph", "ဗဟုသုတ ဂရပ်")}
                        }
                    }
                }

                // Desktop Navigation
                div { class: "nv-nav-links nv-desktop-only",
                    Link { to: Route::Home {}, class: link_cls(matches!(route, Route::Home {})), {lang.t("Home", "ပင်မ")} }
                    Link { to: Route::Collection { edit: None }, class: link_cls(matches!(route, Route::Collection { .. })), {lang.t("Notes", "မှတ်စုများ")} }
                    Link { to: Route::Graph { node: None, q: None }, class: link_cls(matches!(route, Route::Graph { .. })), {lang.t("Graph", "ဂရပ်")} }
                    Link { to: Route::Verify { item: None }, class: link_cls(matches!(route, Route::Verify { .. })), {lang.t("Verify", "စစ်ဆေးရန်")} }
                    Link { to: Route::Assistant {}, class: link_cls(matches!(route, Route::Assistant {})), {lang.t("Assistant", "AI အကူ")} }
                    Link { to: Route::Settings {}, class: link_cls(matches!(route, Route::Settings {})), {lang.t("Settings", "ဆက်တင်")} }
                }

                // Right Controls
                div { class: "flex items-center gap-1.5 sm:gap-2",
                    // Quick Command Palette Trigger (desktop/tablet)
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm nv-mono hidden sm:inline-flex",
                        title: lang.t("Search notes and commands (Ctrl+K / Cmd+K)", "မှတ်စုနှင့် လုပ်ဆောင်ချက်များ ရှာရန် (Ctrl+K)"),
                        "aria-label": lang.t("Open quick search", "အမြန်ရှာဖွေမှု ဖွင့်ရန်"),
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

                    // Instant Language Toggle (EN <-> မြန်မာ)
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm",
                        title: lang.t("Switch to Burmese (မြန်မာ)", "Switch to English"),
                        "aria-label": lang.t("Switch language to Burmese", "Switch language to English"),
                        onclick: toggle_lang,
                        span { class: "text-xs font-medium",
                            if lang.is_my() { "EN" } else { "မြန်မာ" }
                        }
                    }

                    // Reduced Motion Toggle (desktop)
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm hidden md:inline-flex",
                        title: if reduced {
                            lang.t("Background motion paused — click to enable", "နောက်ခံလှုပ်ရှားမှု ရပ်ထားသည် — ပြန်ဖွင့်ရန် နှိပ်ပါ")
                        } else {
                            lang.t("Pause background motion", "နောက်ခံလှုပ်ရှားမှု ရပ်ထားရန်")
                        },
                        "aria-pressed": "{reduced}",
                        onclick: toggle_motion,
                        span { class: "text-xs",
                            if reduced {
                                {lang.t("Still", "ငြိမ်")}
                            } else {
                                {lang.t("Motion", "လှုပ်ရှား")}
                            }
                        }
                    }

                    // Theme Cycle (Midnight → Cyberpunk → Light)
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-sm",
                        title: lang.t("Switch theme: Midnight → Cyberpunk → Light", "အရောင်ပြောင်းရန်: ညအမှောင် → ဆိုက်ဘာ → အလင်း"),
                        "aria-label": lang.t("Cycle color theme", "အရောင်ပြောင်းရန်"),
                        onclick: toggle_theme,
                        span {
                            class: "nv-dot",
                            style: match theme_attr {
                                "cyberpunk" => "background: #fcee0a;",
                                "light" => "background: #2563eb;",
                                _ => "background: #5b93ff;",
                            },
                        }
                        span { class: "text-xs hidden sm:inline", "{theme_label}" }
                    }

                    if let Some(ref user) = user_opt {
                        div { class: "hidden sm:flex items-center gap-2 pl-1",
                            span { class: "text-xs opacity-80 max-w-[110px] truncate", "{user.display_name}" }
                            button {
                                r#type: "button",
                                class: "nv-btn nv-btn-sm nv-btn-ghost",
                                onclick: do_logout,
                                {lang.t("Sign out", "ထွက်ရန်")}
                            }
                        }
                    } else {
                        Link {
                            to: Route::Auth {},
                            class: "nv-btn nv-btn-sm nv-btn-primary",
                            {lang.t("Sign in", "ဝင်ရန်")}
                        }
                    }

                    // Mobile menu toggle
                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-icon nv-mobile-only",
                        "aria-label": lang.t("Toggle navigation menu", "မီနူး ဖွင့်/ပိတ်ရန်"),
                        "aria-expanded": "{mobile_open()}",
                        onclick: move |_| mobile_open.set(!mobile_open()),
                        if mobile_open() { "×" } else { "≡" }
                    }
                }
            }

            // Mobile / Tablet Drawer
            if mobile_open() {
                div { class: "nv-glass-strong mt-2 p-3 flex-col gap-1 nv-mobile-drawer",
                    Link { to: Route::Home {}, class: link_cls(matches!(route, Route::Home {})), onclick: move |_| mobile_open.set(false), {lang.t("Home", "ပင်မ")} }
                    Link { to: Route::Collection { edit: None }, class: link_cls(matches!(route, Route::Collection { .. })), onclick: move |_| mobile_open.set(false), {lang.t("Notes & Files", "မှတ်စုနှင့် ဖိုင်များ")} }
                    Link { to: Route::Graph { node: None, q: None }, class: link_cls(matches!(route, Route::Graph { .. })), onclick: move |_| mobile_open.set(false), {lang.t("Knowledge Graph", "ဗဟုသုတ ဂရပ်")} }
                    Link { to: Route::Verify { item: None }, class: link_cls(matches!(route, Route::Verify { .. })), onclick: move |_| mobile_open.set(false), {lang.t("Fact Verification", "အချက်အလက် စစ်ဆေးရန်")} }
                    Link { to: Route::Assistant {}, class: link_cls(matches!(route, Route::Assistant {})), onclick: move |_| mobile_open.set(false), {lang.t("Kon Assistant", "Kon AI အကူ")} }
                    Link { to: Route::Settings {}, class: link_cls(matches!(route, Route::Settings {})), onclick: move |_| mobile_open.set(false), {lang.t("Settings", "ဆက်တင်များ")} }

                    div { class: "h-px my-1.5", style: "background: var(--nv-border);" }

                    div { class: "flex flex-wrap items-center justify-between gap-2 px-1 py-1",
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm",
                            onclick: move |_| {
                                mobile_open.set(false);
                                ui.command_palette_open.set(true);
                            },
                            {lang.t("Quick Search", "အမြန်ရှာရန်")}
                        }
                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-sm",
                            onclick: toggle_motion,
                            if reduced {
                                {lang.t("Motion: Off", "လှုပ်ရှားမှု: ပိတ်")}
                            } else {
                                {lang.t("Motion: On", "လှုပ်ရှားမှု: ဖွင့်")}
                            }
                        }
                        if let Some(ref user) = user_opt {
                            button {
                                r#type: "button",
                                class: "nv-btn nv-btn-sm nv-btn-ghost",
                                onclick: move |evt| {
                                    mobile_open.set(false);
                                    do_logout(evt);
                                },
                                if lang.is_my() {
                                    "ထွက်ရန် ({user.display_name})"
                                } else {
                                    "Sign out ({user.display_name})"
                                }
                            }
                        } else {
                            Link {
                                to: Route::Auth {},
                                class: "nv-btn nv-btn-sm nv-btn-primary",
                                onclick: move |_| mobile_open.set(false),
                                {lang.t("Sign in", "ဝင်ရန်")}
                            }
                        }
                    }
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
