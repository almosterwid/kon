mod canvas;
mod components;
mod i18n;
mod pages;
mod router;
mod server;
mod state;

use dioxus::prelude::*;
use neurovault_core::{BackgroundJobStatus, ThemePreference, UserProfile};

use crate::{
    canvas::NeuralBackground, i18n::Lang, router::Route, server::api::get_current_user,
    state::UiState,
};

pub const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
pub const NEUROVAULT_CSS: Asset = asset!("/assets/neurovault.css");
pub const LOGO_ASSET: Asset = asset!("/assets/logo.jpg");

/// Tiny inline critical CSS emitted in SSR `<head>` so first paint is never a blinding white flash
/// while external stylesheets or WASM download on slower mobile connections.
const CRITICAL_BOOT_CSS: &str = r#"
html,body{margin:0;padding:0;min-height:100%;background:#060a14;color:#f1f5f9;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,'Noto Sans Myanmar',sans-serif;-webkit-text-size-adjust:100%;}
html[data-theme="light"],html[data-theme="light"] body{background:#f3f6fb;color:#0b1220;}
html[data-theme="cyberpunk"],html[data-theme="cyberpunk"] body{background:#07080a;color:#f5f5ef;}
"#;

/// Runs synchronously in `<head>` before first paint to apply saved theme/language immediately
/// and load Google Fonts asynchronously (never render-blocking).
const EARLY_BOOT_SCRIPT: &str = r#"
(function(){try{
var d=document.documentElement;
var t=localStorage.getItem('nv_theme');
var resolved=(t==='light'||t==='midnight'||t==='cyberpunk')?t:(window.matchMedia&&window.matchMedia('(prefers-color-scheme: light)').matches?'light':'midnight');
d.setAttribute('data-theme',resolved);
var l=localStorage.getItem('nv_lang');
if(l==='my'||l==='en'){d.setAttribute('lang',l);}
var href='https://fonts.googleapis.com/css2?family=Instrument+Serif:ital@0;1&family=JetBrains+Mono:wght@400;500;600&family=Noto+Sans+Myanmar:wght@400;500;600;700&family=Plus+Jakarta+Sans:wght@400;500;600;700&family=Space+Grotesk:wght@500;600;700&display=swap';
if(!document.getElementById('nv-gfonts')){
var lk=document.createElement('link');
lk.id='nv-gfonts';lk.rel='stylesheet';lk.href=href;lk.media='print';
lk.onload=function(){this.media='all';};
document.head.appendChild(lk);
}
}catch(e){}})();
"#;

#[cfg(feature = "server")]
async fn static_cache_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = req.uri().path().to_string();
    let mut resp = next.run(req).await;
    if resp.status().is_success() {
        let cache_val = if path.starts_with("/assets/") {
            Some("public, max-age=31536000, immutable")
        } else if path.starts_with("/wasm/") {
            Some("public, max-age=3600, stale-while-revalidate=86400")
        } else {
            None
        };
        if let Some(val) = cache_val {
            if let Ok(hv) = axum::http::HeaderValue::from_str(val) {
                resp.headers_mut()
                    .insert(axum::http::header::CACHE_CONTROL, hv);
            }
        }
    }
    resp
}

fn main() {
    #[cfg(feature = "server")]
    {
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "neurovault=info,tower_http=info".into()),
            )
            .init();

        dioxus::serve(|| async move {
            let state = server::state::AppState::init()
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            let api = server::routes::api_router(state);
            let router = dioxus::server::router(App)
                .merge(api)
                .layer(axum::middleware::from_fn(static_cache_middleware))
                .layer(tower_http::compression::CompressionLayer::new())
                .layer(tower_http::limit::RequestBodyLimitLayer::new(
                    10 * 1024 * 1024,
                ))
                .layer(tower_http::trace::TraceLayer::new_for_http());
            Ok(router)
        });
    }

    #[cfg(not(feature = "server"))]
    {
        dioxus::launch(App);
    }
}

#[component]
fn App() -> Element {
    let theme = use_signal(|| ThemePreference::System);
    let lang = use_signal(|| Lang::En);
    let system_dark = use_signal(|| true);
    let reduced_motion = use_signal(|| false);
    let current_user = use_signal(|| Option::<UserProfile>::None);
    let recent_jobs = use_signal(Vec::<BackgroundJobStatus>::new);
    let toast = use_signal(|| Option::<(String, bool)>::None);
    let undo_deleted_item = use_signal(|| Option::<neurovault_core::KnowledgeItem>::None);
    let command_palette_open = use_signal(|| false);
    let pending_claim_fix = use_signal(|| Option::<state::PendingClaimFix>::None);
    let vault_revision = use_signal(|| 0u64);

    let ui = UiState {
        theme,
        lang,
        system_dark,
        reduced_motion,
        current_user,
        recent_jobs,
        toast,
        undo_deleted_item,
        command_palette_open,
        pending_claim_fix,
        vault_revision,
    };
    use_context_provider(|| ui);

    // Hydrate system preference, localStorage overrides, and active user session on mount
    let mut theme_sig = theme;
    let mut lang_sig = lang;
    let mut sys_dark_sig = system_dark;
    let mut rm_sig = reduced_motion;
    let mut user_sig = current_user;
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(win) = web_sys::window() {
                if let Ok(Some(mql)) = win.match_media("(prefers-color-scheme: dark)") {
                    sys_dark_sig.set(mql.matches());
                }
                if let Ok(Some(mql)) = win.match_media("(prefers-reduced-motion: reduce)") {
                    if mql.matches() {
                        rm_sig.set(true);
                    }
                }
                if let Ok(Some(storage)) = win.local_storage() {
                    if let Ok(Some(saved_theme)) = storage.get_item("nv_theme") {
                        theme_sig.set(ThemePreference::from_str_lossy(&saved_theme));
                    }
                    if let Ok(Some(saved_rm)) = storage.get_item("nv_reduced_motion") {
                        rm_sig.set(saved_rm == "1");
                    }
                    if let Ok(Some(saved_lang)) = storage.get_item("nv_lang") {
                        let parsed = Lang::from_str_lossy(&saved_lang);
                        lang_sig.set(parsed);
                        i18n::sync_document_lang(parsed);
                    } else {
                        i18n::sync_document_lang(Lang::En);
                    }
                }
            }
        }
        let _ = (&mut sys_dark_sig, &mut lang_sig);
        spawn(async move {
            if let Ok(Some(profile)) = get_current_user().await {
                theme_sig.set(profile.theme);
                rm_sig.set(profile.reduced_motion);
                user_sig.set(Some(profile));
            }
        });
    });

    // Keep <html data-theme="..."> in sync whenever theme changes so overscroll & body match
    let theme_attr = ui.theme_attr();
    use_effect(move || {
        let cur = ui.theme_attr();
        #[cfg(target_arch = "wasm32")]
        {
            if let Some(win) = web_sys::window() {
                if let Some(doc) = win.document() {
                    if let Some(root) = doc.document_element() {
                        let _ = root.set_attribute("data-theme", cur);
                    }
                }
            }
        }
        let _ = cur;
    });

    let cur_lang = ui.lang();
    let lang_attr = cur_lang.as_str();
    let rm_val = *ui.reduced_motion.read();
    let page_title = cur_lang.t(
        "Kon — Living Knowledge Graph & Fact Verification",
        "Kon — ဗဟုသုတ ဂရပ်နှင့် အချက်အလက် စစ်ဆေးရေးစနစ်",
    );
    let theme_color = match theme_attr {
        "light" => "#f3f6fb",
        "cyberpunk" => "#07080a",
        _ => "#060a14",
    };

    rsx! {
        document::Title { "{page_title}" }
        document::Meta { name: "viewport", content: "width=device-width, initial-scale=1, viewport-fit=cover" }
        document::Meta { name: "theme-color", content: "{theme_color}" }
        document::Link { rel: "icon", href: LOGO_ASSET }
        document::Link { rel: "preconnect", href: "https://fonts.googleapis.com" }
        document::Link { rel: "preconnect", href: "https://fonts.gstatic.com", crossorigin: "anonymous" }
        document::Style { "{CRITICAL_BOOT_CSS}" }
        document::Script { "{EARLY_BOOT_SCRIPT}" }
        document::Stylesheet { href: TAILWIND_CSS }
        document::Stylesheet { href: NEUROVAULT_CSS }

        div {
            class: "nv-root",
            "data-theme": "{theme_attr}",
            "data-lang": "{lang_attr}",
            lang: "{lang_attr}",
            NeuralBackground { theme: theme_attr.to_string(), reduced_motion: rm_val }
            Router::<Route> {}
        }
    }
}
