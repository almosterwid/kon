mod canvas;
mod components;
mod pages;
mod router;
mod server;
mod state;

use dioxus::prelude::*;
use neurovault_core::{BackgroundJobStatus, ThemePreference, UserProfile};

use crate::{
    canvas::NeuralBackground, router::Route, server::api::get_current_user, state::UiState,
};

pub const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
pub const NEUROVAULT_CSS: Asset = asset!("/assets/neurovault.css");
pub const LOGO_ASSET: Asset = asset!("/assets/logo.jpg");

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
                .layer(tower_http::compression::CompressionLayer::new())
                .layer(tower_http::limit::RequestBodyLimitLayer::new(
                    16 * 1024 * 1024,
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
                }
            }
        }
        let _ = &mut sys_dark_sig;
        spawn(async move {
            if let Ok(Some(profile)) = get_current_user().await {
                theme_sig.set(profile.theme);
                rm_sig.set(profile.reduced_motion);
                user_sig.set(Some(profile));
            }
        });
    });

    let is_dark = ui.is_dark();
    let theme_attr = ui.theme_attr();
    let rm_val = *ui.reduced_motion.read();

    rsx! {
        document::Title { "Kon — Living Knowledge Graph & Fact Verification" }
        document::Link { rel: "icon", href: LOGO_ASSET }
        document::Stylesheet { href: TAILWIND_CSS }
        document::Stylesheet { href: NEUROVAULT_CSS }

        div {
            class: "nv-root",
            "data-theme": "{theme_attr}",
            NeuralBackground { is_dark, reduced_motion: rm_val }
            Router::<Route> {}
        }
    }
}
