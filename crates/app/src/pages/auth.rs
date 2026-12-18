use dioxus::prelude::*;

use crate::{
    router::Route,
    server::api::{
        confirm_password_reset_code, is_google_oauth_enabled, is_password_reset_enabled,
        login_user, register_user, request_password_reset_code,
    },
    state::UiState,
    LOGO_ASSET,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthView {
    Login,
    Signup,
    ResetRequest,
    ResetConfirm,
}

#[component]
pub fn AuthPage() -> Element {
    let mut ui = use_context::<UiState>();
    let nav = use_navigator();

    let mut view = use_signal(|| AuthView::Login);
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut display_name = use_signal(String::new);
    let mut reset_code = use_signal(String::new);
    let mut new_password = use_signal(String::new);
    let mut submitting = use_signal(|| false);
    let mut error_msg = use_signal(|| Option::<String>::None);
    let mut info_msg = use_signal(|| Option::<String>::None);

    let google_enabled_res =
        use_resource(move || async move { is_google_oauth_enabled().await.unwrap_or(false) });
    let google_enabled = google_enabled_res.read().as_ref().copied().unwrap_or(false);

    let reset_enabled_res =
        use_resource(move || async move { is_password_reset_enabled().await.unwrap_or(false) });
    let reset_enabled = reset_enabled_res.read().as_ref().copied().unwrap_or(false);

    let on_submit = move |evt: FormEvent| {
        evt.prevent_default();
        if submitting() {
            return;
        }
        error_msg.set(None);
        info_msg.set(None);
        submitting.set(true);

        let mail = email();
        let pass = password();
        let name = display_name();
        let signup_mode = view() == AuthView::Signup;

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

    let on_request_reset = move |evt: FormEvent| {
        evt.prevent_default();
        if submitting() {
            return;
        }
        error_msg.set(None);
        info_msg.set(None);
        submitting.set(true);
        let mail = email();
        spawn(async move {
            match request_password_reset_code(mail).await {
                Ok(msg) => {
                    info_msg.set(Some(msg));
                    view.set(AuthView::ResetConfirm);
                }
                Err(e) => error_msg.set(Some(e.to_string())),
            }
            submitting.set(false);
        });
    };

    let on_confirm_reset = move |evt: FormEvent| {
        evt.prevent_default();
        if submitting() {
            return;
        }
        error_msg.set(None);
        info_msg.set(None);
        submitting.set(true);
        let mail = email();
        let code = reset_code();
        let next_pass = new_password();
        spawn(async move {
            match confirm_password_reset_code(mail, code, next_pass).await {
                Ok(profile) => {
                    ui.theme.set(profile.theme);
                    ui.reduced_motion.set(profile.reduced_motion);
                    ui.current_user.set(Some(profile));
                    reset_code.set(String::new());
                    new_password.set(String::new());
                    ui.notify("Password updated and signed in");
                    nav.push(Route::Collection { edit: None });
                }
                Err(e) => error_msg.set(Some(e.to_string())),
            }
            submitting.set(false);
        });
    };

    let sign_in_demo = move |_| {
        if submitting() {
            return;
        }
        error_msg.set(None);
        info_msg.set(None);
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

    let cur_view = view();
    let is_signup = cur_view == AuthView::Signup;
    let is_reset = matches!(cur_view, AuthView::ResetRequest | AuthView::ResetConfirm);

    rsx! {
        main { class: "nv-page-container flex-1 flex items-center justify-center py-10",
            div { class: "w-full max-w-[440px] nv-glass-strong p-7 sm:p-9 flex flex-col gap-6",
                div { class: "flex flex-col items-center text-center gap-3",
                    div { class: "nv-logo-crest nv-logo-crest-lg",
                        img { src: LOGO_ASSET, alt: "Kon crest" }
                    }
                    div {
                        h1 { class: "nv-serif text-3xl m-0",
                            match cur_view {
                                AuthView::Login => "Sign in to Kon",
                                AuthView::Signup => "Create your Kon vault",
                                AuthView::ResetRequest => "Reset your password",
                                AuthView::ResetConfirm => "Enter 6-digit code",
                            }
                        }
                        p { class: "text-xs mt-1.5 m-0", style: "color: var(--nv-text-muted);",
                            if is_reset {
                                "6-digit verification code via Email · Expires in 15 minutes"
                            } else {
                                "Argon2id credential hashing · HttpOnly cookie sessions"
                            }
                        }
                    }
                }

                // Segmented mode toggle (Log in / Sign up)
                if !is_reset {
                    div { class: "nv-seg grid grid-cols-2 w-full",
                        button {
                            r#type: "button",
                            class: if cur_view == AuthView::Login { "nv-seg-btn nv-seg-btn-active py-2" } else { "nv-seg-btn py-2" },
                            onclick: move |_| {
                                view.set(AuthView::Login);
                                error_msg.set(None);
                                info_msg.set(None);
                            },
                            "Log in"
                        }
                        button {
                            r#type: "button",
                            class: if is_signup { "nv-seg-btn nv-seg-btn-active py-2" } else { "nv-seg-btn py-2" },
                            onclick: move |_| {
                                view.set(AuthView::Signup);
                                error_msg.set(None);
                                info_msg.set(None);
                            },
                            "Sign up"
                        }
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

                if let Some(info) = info_msg() {
                    div {
                        class: "rounded-xl px-3.5 py-2.5 text-xs border",
                        style: "background: var(--nv-verified-soft); border-color: rgba(16, 185, 129, 0.35); color: var(--nv-text);",
                        role: "status",
                        "{info}"
                    }
                }

                match cur_view {
                    AuthView::Login | AuthView::Signup => rsx! {
                        form { class: "flex flex-col gap-4", onsubmit: on_submit,
                            if is_signup {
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
                                div { class: "flex items-center justify-between",
                                    span { style: "color: var(--nv-text-secondary);", "Password" }
                                    if !is_signup {
                                        button {
                                            r#type: "button",
                                            class: "bg-transparent border-none p-0 text-xs cursor-pointer hover:underline",
                                            style: "color: var(--nv-accent);",
                                            onclick: move |_| {
                                                view.set(AuthView::ResetRequest);
                                                error_msg.set(None);
                                                info_msg.set(None);
                                            },
                                            "Forgot password?"
                                        }
                                    }
                                }
                                input {
                                    class: "nv-input",
                                    r#type: "password",
                                    required: true,
                                    minlength: "8",
                                    autocomplete: if is_signup { "new-password" } else { "current-password" },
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
                                } else if is_signup {
                                    "Create account"
                                } else {
                                    "Sign in"
                                }
                            }
                        }
                    },
                    AuthView::ResetRequest => rsx! {
                        form { class: "flex flex-col gap-4", onsubmit: on_request_reset,
                            if !reset_enabled {
                                div {
                                    class: "rounded-xl px-3.5 py-2.5 text-xs border",
                                    style: "background: var(--nv-glass-subtle); border-color: var(--nv-border); color: var(--nv-text-secondary);",
                                    "Email password reset is ready — add BREVO_API_KEY (or RESEND_API_KEY) and EMAIL_FROM to your server environment variables to activate sending."
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);", "Account Email" }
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

                            button {
                                r#type: "submit",
                                class: "nv-btn nv-btn-primary py-2.5",
                                disabled: submitting() || !reset_enabled,
                                if submitting() { "Sending code…" } else { "Send 6-Digit Reset Code" }
                            }

                            div { class: "flex items-center justify-between text-xs",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::Login);
                                        error_msg.set(None);
                                        info_msg.set(None);
                                    },
                                    "← Back to sign in"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::ResetConfirm);
                                        error_msg.set(None);
                                    },
                                    "Already have a code?"
                                }
                            }
                        }
                    },
                    AuthView::ResetConfirm => rsx! {
                        form { class: "flex flex-col gap-4", onsubmit: on_confirm_reset,
                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);", "Account Email" }
                                input {
                                    class: "nv-input",
                                    r#type: "email",
                                    required: true,
                                    value: "{email}",
                                    oninput: move |e| email.set(e.value()),
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);", "6-Digit Code" }
                                input {
                                    class: "nv-input nv-mono tracking-[0.25em] text-center text-base",
                                    r#type: "text",
                                    inputmode: "numeric",
                                    maxlength: "6",
                                    required: true,
                                    placeholder: "123456",
                                    value: "{reset_code}",
                                    oninput: move |e| reset_code.set(e.value()),
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);", "New Password" }
                                input {
                                    class: "nv-input",
                                    r#type: "password",
                                    required: true,
                                    minlength: "8",
                                    autocomplete: "new-password",
                                    placeholder: "Minimum 8 characters",
                                    value: "{new_password}",
                                    oninput: move |e| new_password.set(e.value()),
                                }
                            }

                            button {
                                r#type: "submit",
                                class: "nv-btn nv-btn-primary py-2.5",
                                disabled: submitting(),
                                if submitting() { "Updating password…" } else { "Reset Password & Sign In" }
                            }

                            div { class: "flex items-center justify-between text-xs",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::ResetRequest);
                                        error_msg.set(None);
                                    },
                                    "Resend code"
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::Login);
                                        error_msg.set(None);
                                        info_msg.set(None);
                                    },
                                    "Back to sign in"
                                }
                            }
                        }
                    },
                }

                if !is_reset {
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
}
