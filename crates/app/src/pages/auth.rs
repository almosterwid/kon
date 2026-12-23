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
    let lang = ui.lang();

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
        let cur_lang = ui.lang();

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
                        cur_lang.t(
                            "Account created and signed in",
                            "အကောင့်အသစ် ဖွင့်ပြီး ဝင်ရောက်ပြီးပါပြီ",
                        )
                    } else {
                        cur_lang.t("Signed in to your vault", "သင့်အကောင့်သို့ ဝင်ရောက်ပြီးပါပြီ")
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
        let cur_lang = ui.lang();
        spawn(async move {
            match request_password_reset_code(mail).await {
                Ok(msg) => {
                    let display = if cur_lang.is_my() {
                        "အကောင့်ရှိပါက ဂဏန်း ၆ လုံးပါ စကားဝှက်ပြန်သတ်မှတ်ကုဒ်ကို အီးမေးလ်ပို့ထားပါပြီ။ (၁၅ မိနစ်အတွင်း သုံးနိုင်ပါသည်။)".to_string()
                    } else {
                        msg
                    };
                    info_msg.set(Some(display));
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
        let cur_lang = ui.lang();
        spawn(async move {
            match confirm_password_reset_code(mail, code, next_pass).await {
                Ok(profile) => {
                    ui.theme.set(profile.theme);
                    ui.reduced_motion.set(profile.reduced_motion);
                    ui.current_user.set(Some(profile));
                    reset_code.set(String::new());
                    new_password.set(String::new());
                    ui.notify(cur_lang.t(
                        "Password updated and signed in",
                        "စကားဝှက်အသစ် ပြောင်းလဲပြီး ဝင်ရောက်ပြီးပါပြီ",
                    ));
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
        let cur_lang = ui.lang();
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
                    ui.notify(cur_lang.t("Signed in to Demo Vault", "စမ်းသပ်အကောင့်သို့ ဝင်ရောက်ပြီးပါပြီ"));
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
        main { class: "nv-page-container flex-1 flex items-center justify-center py-6 sm:py-10",
            div { class: "w-full max-w-[440px] nv-glass-strong p-5 sm:p-8 flex flex-col gap-5 sm:gap-6",
                div { class: "flex flex-col items-center text-center gap-3",
                    div { class: "nv-logo-crest nv-logo-crest-lg",
                        img { src: LOGO_ASSET, alt: "Kon" }
                    }
                    div {
                        h1 { class: "nv-serif text-3xl m-0",
                            match cur_view {
                                AuthView::Login => lang.t("Sign in to Kon", "Kon သို့ ဝင်ရောက်ရန်"),
                                AuthView::Signup => lang.t("Create your Kon vault", "Kon အကောင့်အသစ် ဖွင့်ရန်"),
                                AuthView::ResetRequest => lang.t("Reset your password", "စကားဝှက် ပြန်လည်သတ်မှတ်ရန်"),
                                AuthView::ResetConfirm => lang.t("Enter verification code", "ဂဏန်း ၆ လုံးကုဒ် ရိုက်ထည့်ပါ"),
                            }
                        }
                        p { class: "text-xs mt-1.5 m-0", style: "color: var(--nv-text-muted);",
                            if is_reset {
                                {lang.t(
                                    "We'll email a 6-digit code valid for 15 minutes.",
                                    "၁၅ မိနစ်အတွင်း သုံးနိုင်သော ဂဏန်း ၆ လုံးကုဒ်ကို အီးမေးလ်ပို့ပေးပါမည်။",
                                )}
                            } else {
                                {lang.t(
                                    "Private workspace for your notes, graph, and fact checks.",
                                    "သင့်မှတ်စု၊ ဂရပ်နှင့် စစ်ဆေးမှုများအတွက် သီးသန့်လုံခြုံသောနေရာ။",
                                )}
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
                            {lang.t("Sign in", "ဝင်ရန်")}
                        }
                        button {
                            r#type: "button",
                            class: if is_signup { "nv-seg-btn nv-seg-btn-active py-2" } else { "nv-seg-btn py-2" },
                            onclick: move |_| {
                                view.set(AuthView::Signup);
                                error_msg.set(None);
                                info_msg.set(None);
                            },
                            {lang.t("Create account", "အကောင့်ဖွင့်ရန်")}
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
                                    span { style: "color: var(--nv-text-secondary);",
                                        {lang.t("Display Name", "အမည်")}
                                    }
                                    input {
                                        class: "nv-input",
                                        r#type: "text",
                                        placeholder: lang.t("e.g., May Thu", "ဥပမာ - မေသူ"),
                                        value: "{display_name}",
                                        oninput: move |e| display_name.set(e.value()),
                                    }
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);",
                                    {lang.t("Email Address", "အီးမေးလ်လိပ်စာ")}
                                }
                                input {
                                    class: "nv-input",
                                    r#type: "email",
                                    required: true,
                                    autocomplete: "email",
                                    placeholder: "you@example.com",
                                    value: "{email}",
                                    oninput: move |e| email.set(e.value()),
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                div { class: "flex items-center justify-between gap-2",
                                    span { style: "color: var(--nv-text-secondary);",
                                        {lang.t("Password", "စကားဝှက်")}
                                    }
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
                                            {lang.t("Forgot password?", "စကားဝှက် မေ့နေပါသလား?")}
                                        }
                                    }
                                }
                                input {
                                    class: "nv-input",
                                    r#type: "password",
                                    required: true,
                                    minlength: "8",
                                    autocomplete: if is_signup { "new-password" } else { "current-password" },
                                    placeholder: lang.t("At least 8 characters", "အနည်းဆုံး စာလုံး ၈ လုံး"),
                                    value: "{password}",
                                    oninput: move |e| password.set(e.value()),
                                }
                            }

                            button {
                                r#type: "submit",
                                class: "nv-btn nv-btn-primary py-2.5 mt-1",
                                disabled: submitting(),
                                if submitting() {
                                    {lang.t("Signing in…", "ဝင်ရောက်နေပါသည်…")}
                                } else if is_signup {
                                    {lang.t("Create account", "အကောင့်ဖွင့်ရန်")}
                                } else {
                                    {lang.t("Sign in", "ဝင်ရန်")}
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
                                    {lang.t(
                                        "Email password reset is currently unavailable on this server. Try signing in with Google or contact the site administrator.",
                                        "ဤဆာဗာတွင် အီးမေးလ်ဖြင့် စကားဝှက်ပြန်သတ်မှတ်မှု မဖွင့်ထားသေးပါ။ Google ဖြင့် ဝင်ရောက်ကြည့်ပါ။",
                                    )}
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);",
                                    {lang.t("Account Email", "အကောင့် အီးမေးလ်")}
                                }
                                input {
                                    class: "nv-input",
                                    r#type: "email",
                                    required: true,
                                    autocomplete: "email",
                                    placeholder: "you@example.com",
                                    value: "{email}",
                                    oninput: move |e| email.set(e.value()),
                                }
                            }

                            button {
                                r#type: "submit",
                                class: "nv-btn nv-btn-primary py-2.5",
                                disabled: submitting() || !reset_enabled,
                                if submitting() {
                                    {lang.t("Sending code…", "ကုဒ်ပို့နေပါသည်…")}
                                } else {
                                    {lang.t("Send 6-Digit Reset Code", "ဂဏန်း ၆ လုံးကုဒ် ပို့ရန်")}
                                }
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
                                    {lang.t("← Back to sign in", "← ဝင်ရောက်ရန် ပြန်သွားမည်")}
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::ResetConfirm);
                                        error_msg.set(None);
                                    },
                                    {lang.t("I have a code", "ကုဒ်ရရှိပြီးပါပြီ")}
                                }
                            }
                        }
                    },
                    AuthView::ResetConfirm => rsx! {
                        form { class: "flex flex-col gap-4", onsubmit: on_confirm_reset,
                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);",
                                    {lang.t("Account Email", "အကောင့် အီးမေးလ်")}
                                }
                                input {
                                    class: "nv-input",
                                    r#type: "email",
                                    required: true,
                                    value: "{email}",
                                    oninput: move |e| email.set(e.value()),
                                }
                            }

                            label { class: "flex flex-col gap-1.5 text-xs font-medium",
                                span { style: "color: var(--nv-text-secondary);",
                                    {lang.t("6-Digit Code", "ဂဏန်း ၆ လုံးကုဒ်")}
                                }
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
                                span { style: "color: var(--nv-text-secondary);",
                                    {lang.t("New Password", "စကားဝှက်အသစ်")}
                                }
                                input {
                                    class: "nv-input",
                                    r#type: "password",
                                    required: true,
                                    minlength: "8",
                                    autocomplete: "new-password",
                                    placeholder: lang.t("At least 8 characters", "အနည်းဆုံး စာလုံး ၈ လုံး"),
                                    value: "{new_password}",
                                    oninput: move |e| new_password.set(e.value()),
                                }
                            }

                            button {
                                r#type: "submit",
                                class: "nv-btn nv-btn-primary py-2.5",
                                disabled: submitting(),
                                if submitting() {
                                    {lang.t("Updating password…", "စကားဝှက် ပြောင်းနေပါသည်…")}
                                } else {
                                    {lang.t("Update Password & Sign In", "စကားဝှက်ပြောင်းပြီး ဝင်ရန်")}
                                }
                            }

                            div { class: "flex items-center justify-between text-xs",
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::ResetRequest);
                                        error_msg.set(None);
                                    },
                                    {lang.t("Resend code", "ကုဒ်ပြန်ပို့ရန်")}
                                }
                                button {
                                    r#type: "button",
                                    class: "nv-btn nv-btn-sm nv-btn-ghost",
                                    onclick: move |_| {
                                        view.set(AuthView::Login);
                                        error_msg.set(None);
                                        info_msg.set(None);
                                    },
                                    {lang.t("Back to sign in", "ပြန်သွားရန်")}
                                }
                            }
                        }
                    },
                }

                if !is_reset {
                    div { class: "flex items-center gap-3 text-xs", style: "color: var(--nv-text-muted);",
                        div { class: "flex-1 h-px", style: "background: var(--nv-border);" }
                        span { {lang.t("or", "သို့မဟုတ်")} }
                        div { class: "flex-1 h-px", style: "background: var(--nv-border);" }
                    }

                    div { class: "flex flex-col gap-2.5",
                        if google_enabled {
                            a {
                                href: "/api/auth/google",
                                class: "nv-btn py-2.5",
                                {lang.t("Continue with Google", "Google ဖြင့် ဆက်လက်ဝင်ရန်")}
                            }
                        } else {
                            button {
                                r#type: "button",
                                class: "nv-btn py-2.5 opacity-60",
                                disabled: true,
                                {lang.t("Google Sign-In unavailable", "Google ဖြင့် ဝင်ရောက်မှု မဖွင့်ထားသေးပါ")}
                            }
                        }

                        button {
                            r#type: "button",
                            class: "nv-btn nv-btn-ghost py-2 text-xs",
                            onclick: sign_in_demo,
                            disabled: submitting(),
                            {lang.t("Try the Demo Vault", "စမ်းသပ်အကောင့်ဖြင့် ကြည့်ရှုရန်")}
                        }
                    }
                }
            }
        }
    }
}
