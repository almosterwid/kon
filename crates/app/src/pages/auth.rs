use dioxus::prelude::*;

use crate::{
    router::Route,
    server::api::{is_google_oauth_enabled, login_user, register_user},
    state::UiState,
    LOGO_ASSET,
};

#[component]
pub fn AuthPage() -> Element {
    let mut ui = use_context::<UiState>();
    let nav = use_navigator();

    let mut is_signup = use_signal(|| false);
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut display_name = use_signal(String::new);
    let mut submitting = use_signal(|| false);
    let mut error_msg = use_signal(|| Option::<String>::None);

    let google_enabled_res =
        use_resource(move || async move { is_google_oauth_enabled().await.unwrap_or(false) });
    let google_enabled = google_enabled_res.read().as_ref().copied().unwrap_or(false);

    let on_submit = move |evt: FormEvent| {
        evt.prevent_default();
        if submitting() {
            return;
        }
        error_msg.set(None);
        submitting.set(true);

        let mail = email();
        let pass = password();
        let name = display_name();
        let signup_mode = is_signup();

        spawn(async move {
            let res = if signup_mode {
                register_user(mail, pass, name).await
            } else {
                login_user(mail, pass).await
            };

            submitting.set(false);
            match res {
                Ok(profile) => {
                    ui.theme.set(profile.theme);
                    ui.reduced_motion.set(profile.reduced_motion);
                    ui.current_user.set(Some(profile));
                    ui.notify(if signup_mode {
                        "Vault created and signed in"
                    } else {
                        "Signed in to your vault"
                    });
                    nav.push(Route::Collection { edit: None });
                }
                Err(e) => {
                    error_msg.set(Some(e.to_string()));
                }
            }
        });
    };

    let sign_in_demo = move |_| {
        if submitting() {
            return;
        }
        error_msg.set(None);
        submitting.set(true);
        spawn(async move {
            let res = login_user(
                "researcher@neurovault.app".to_string(),
                "neurovault-demo".to_string(),
            )
            .await;
            submitting.set(false);
            match res {
                Ok(profile) => {
                    ui.theme.set(profile.theme);
                    ui.reduced_motion.set(profile.reduced_motion);
                    ui.current_user.set(Some(profile));
                    ui.notify("Signed in to Demo Researcher Vault");
                    nav.push(Route::Collection { edit: None });
                }
                Err(e) => error_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        main { class: "nv-page-container flex-1 flex items-center justify-center py-10",
            div { class: "w-full max-w-[440px] nv-glass-strong p-7 sm:p-9 flex flex-col gap-6",
                div { class: "flex flex-col items-center text-center gap-3",
                    div { class: "nv-logo-crest nv-logo-crest-lg",
                        img { src: LOGO_ASSET, alt: "Kon crest" }
                    }
                    div {
                        h1 { class: "nv-serif text-3xl m-0",
                            if is_signup() { "Create your Kon vault" } else { "Sign in to Kon" }
                        }
                        p { class: "text-xs mt-1.5 m-0", style: "color: var(--nv-text-muted);",
                            "Argon2id credential hashing · HttpOnly cookie sessions"
                        }
                    }
                }

                // Segmented mode toggle
                div { class: "nv-seg grid grid-cols-2 w-full",
                    button {
                        r#type: "button",
                        class: if !is_signup() { "nv-seg-btn nv-seg-btn-active py-2" } else { "nv-seg-btn py-2" },
                        onclick: move |_| { is_signup.set(false); error_msg.set(None); },
                        "Log in"
                    }
                    button {
                        r#type: "button",
                        class: if is_signup() { "nv-seg-btn nv-seg-btn-active py-2" } else { "nv-seg-btn py-2" },
                        onclick: move |_| { is_signup.set(true); error_msg.set(None); },
                        "Sign up"
                    }
                }

                if let Some(err) = error_msg() {
                    div {
                        class: "rounded-xl px-3.5 py-2.5 text-xs border",
                        style: "background: var(--nv-disputed-soft); border-color: rgba(245, 158, 11, 0.35); color: var(--nv-text);",
                        role: "alert",
                        "{err}"
                    }
                }

                form { class: "flex flex-col gap-4", onsubmit: on_submit,
                    if is_signup() {
                        label { class: "flex flex-col gap-1.5 text-xs font-medium",
                            span { style: "color: var(--nv-text-secondary);", "Display Name" }
                            input {
                                class: "nv-input",
                                r#type: "text",
                                placeholder: "Ada Lovelace",
                                value: "{display_name}",
                                oninput: move |e| display_name.set(e.value()),
                            }
                        }
                    }

                    label { class: "flex flex-col gap-1.5 text-xs font-medium",
                        span { style: "color: var(--nv-text-secondary);", "Email Address" }
                        input {
                            class: "nv-input",
                            r#type: "email",
                            required: true,
                            autocomplete: "email",
                            placeholder: "you@university.edu",
                            value: "{email}",
                            oninput: move |e| email.set(e.value()),
                        }
                    }

                    label { class: "flex flex-col gap-1.5 text-xs font-medium",
                        span { style: "color: var(--nv-text-secondary);", "Password" }
                        input {
                            class: "nv-input",
                            r#type: "password",
                            required: true,
                            minlength: "8",
                            autocomplete: if is_signup() { "new-password" } else { "current-password" },
                            placeholder: "Minimum 8 characters",
                            value: "{password}",
                            oninput: move |e| password.set(e.value()),
                        }
                    }

                    button {
                        r#type: "submit",
                        class: "nv-btn nv-btn-primary py-2.5 mt-1",
                        disabled: submitting(),
                        if submitting() {
                            "Authenticating…"
                        } else if is_signup() {
                            "Create account"
                        } else {
                            "Sign in"
                        }
                    }
                }

                div { class: "flex items-center gap-3 text-xs", style: "color: var(--nv-text-muted);",
                    div { class: "flex-1 h-px", style: "background: var(--nv-border);" }
                    span { "or" }
                    div { class: "flex-1 h-px", style: "background: var(--nv-border);" }
                }

                div { class: "flex flex-col gap-2.5",
                    if google_enabled {
                        a {
                            href: "/api/auth/google",
                            class: "nv-btn py-2.5",
                            "Continue with Google"
                        }
                    } else {
                        button {
                            r#type: "button",
                            class: "nv-btn py-2.5 opacity-60",
                            disabled: true,
                            title: "Set GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET, and GOOGLE_REDIRECT_URI in .env to enable Google Sign-In",
                            "Google Sign-In (configure OAuth in .env)"
                        }
                    }

                    button {
                        r#type: "button",
                        class: "nv-btn nv-btn-ghost py-2 text-xs",
                        onclick: sign_in_demo,
                        disabled: submitting(),
                        "Sign in as Demo Researcher (researcher@neurovault.app)"
                    }
                }
            }
        }
    }
}
