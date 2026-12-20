//! Forgot / reset password ((auth)/forgot-password and (auth)/reset-password in the Next app).
//! POST /api/auth/forgot emails a 30-minute link; /reset-password?token= sets a new password and signs in
//! (through the two-factor step when the account has it on).
use crate::api;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::{json, Value};

/// The (auth) layout: the dark hero on wide screens, the form on the right.
#[component]
fn AuthFrame(children: Children) -> impl IntoView {
    view! {
        <div class="group/auth min-h-dvh flex bg-ink">
            <div class="hidden lg:flex flex-1 min-w-0 flex-col justify-between p-12 relative overflow-hidden bg-surface">
                <div class="relative z-10">
                    <img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="21.26" width="132" class="block w-auto select-none" style="height:21.26px" />
                </div>
                <div aria-hidden="true" class="absolute h-[898px] w-[596px] left-[320px] top-[-209px] mix-blend-luminosity opacity-[0.12] pointer-events-none select-none">
                    <div class="absolute inset-[-1.34%_-27.35%_-1.36%_-27.32%]" style="mask-image:url(/brand/auth-hero-mask.svg);-webkit-mask-image:url(/brand/auth-hero-mask.svg);mask-size:596px 898px;-webkit-mask-size:596px 898px;mask-position:162.846px 12.015px;-webkit-mask-position:162.846px 12.015px;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat">
                        <img src="/brand/auth-hero-art.svg" alt="" class="absolute block inset-0 max-w-none size-full" />
                    </div>
                </div>
                <div class="relative z-10 flex flex-col gap-4 w-[480px] max-w-full">
                    <h1 class="text-5xl font-semibold leading-[1.1] tracking-[-0.72px]">"Let’s build."</h1>
                    <p class="text-base leading-[1.5] text-muted">"Plan work on boards, track every minute with task timers, approve timesheets, sign contracts and talk to your team — all in one place."</p>
                </div>
                <p class="relative z-10 text-xs leading-[1.5] text-faint">"Built by ROMBI PIXEL LTD."</p>
            </div>
            <div class="flex-1 min-w-0 flex items-center justify-center p-6">
                <div class="w-full max-w-[384px] max-md:[&_.input]:h-12 max-md:[&_.input]:text-[15px] max-md:[&_.btn-primary]:min-h-12 max-md:[&_.btn-secondary]:min-h-12">
                    <div class="lg:hidden mb-10">
                        <img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="24" width="149" class="block w-auto select-none" style="height:24px" />
                    </div>
                    {children()}
                </div>
            </div>
        </div>
    }
}

fn heading(title: &'static str, sub: String) -> impl IntoView {
    view! {
        <div class="flex flex-col gap-1 mb-4">
            <h2 class="h1 tracking-[-0.32px]">{title}</h2>
            {(!sub.is_empty()).then(|| view! { <p class="text-sm leading-[1.5] text-muted">{sub}</p> })}
        </div>
    }
}

/// /forgot-password (ForgotForm.tsx).
#[component]
pub fn ForgotPassword() -> impl IntoView {
    let email = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Some((email, dev link)) once sent.
    let sent = RwSignal::new(None::<(String, Option<String>)>);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api::post::<Value, _>("/api/auth/forgot", &json!({ "email": email.get_untracked().trim() })).await {
                Ok(v) => sent.set(Some((
                    v["email"].as_str().unwrap_or_default().to_string(),
                    v["devLink"].as_str().map(String::from),
                ))),
                Err(e) => error.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    view! {
        <AuthFrame>
            {move || match sent.get() {
                Some((to, dev)) => view! {
                    {heading("Check your email", String::new())}
                    <p class="text-sm leading-[1.5] text-muted mb-4" data-testid="reset-sent">
                        "If " <span class="text-fg font-medium">{to}</span> " has an Omnexiar account, a reset link is on its way. It works once, for 30 minutes."
                    </p>
                    <p class="text-sm leading-[1.5] text-muted">"Didn’t get it? Check spam, or ask again in a few minutes."</p>
                    {dev.map(|link| view! {
                        <div class="mt-4 rounded-xl bg-surface p-3 text-xs leading-[1.5] text-muted">
                            "Development only (no email server): "
                            <a class="text-brand-text font-medium hover:underline break-all" href=link data-testid="dev-reset-link">"open the reset link"</a>
                        </div>
                    })}
                    <p class="text-sm leading-[1.5] mt-6"><a class="text-brand-text font-medium hover:underline" href="/login">"← Back to sign in"</a></p>
                }.into_any(),
                None => view! {
                    {heading("Reset your password", "Enter your work email and we’ll send you a reset link.".into())}
                    <form class="space-y-4" on:submit=submit>
                        <div>
                            <label class="label" for="email">"Work email"</label>
                            <input class="input" id="email" type="email" required autofocus autocomplete="email" name="email"
                                prop:value=email on:input=move |e| email.set(event_target_value(&e)) />
                        </div>
                        {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                        <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Sending…" } else { "Send reset link" }}</button>
                    </form>
                    <div class="mt-4 flex gap-2 rounded-xl bg-surface p-3">
                        <img src="/brand/icons/shield-check-fill.svg" alt="" class="size-4 shrink-0 mt-0.5" />
                        <p class="text-xs leading-[1.5] text-muted">"If this email has an account, the link arrives in a minute and works for 30 minutes. If your company uses SSO, reset your password with your identity provider instead."</p>
                    </div>
                    <p class="text-sm leading-[1.5] mt-6"><a class="text-brand-text font-medium hover:underline" href="/login">"← Back to sign in"</a></p>
                }.into_any(),
            }}
        </AuthFrame>
    }
}

fn rule(ok: bool, text: &'static str) -> impl IntoView {
    view! {
        <li class=if ok { "flex items-center gap-2 text-fg" } else { "flex items-center gap-2 text-muted" }>
            <img src=if ok { "/brand/icons/check-circle-fill.svg" } else { "/brand/icons/x-circle-fill.svg" } alt="" class="size-4 shrink-0" />
            {text}
        </li>
    }
}

/// /reset-password?token= (ResetForm.tsx and the expired-link view of reset-password/page.tsx).
#[component]
pub fn ResetPassword() -> impl IntoView {
    let token = use_query_map().with_untracked(|q| q.get("token")).unwrap_or_default();
    // None while loading; Some(None) = expired; Some(Some(email)) = valid.
    let state = RwSignal::new(None::<Option<String>>);
    {
        let token = token.clone();
        spawn_local(async move {
            let v = if token.is_empty() { Value::Null } else {
                api::get::<Value>(&format!("/api/auth/reset?token={}", String::from(js_sys::encode_uri_component(&token)))).await.unwrap_or(Value::Null)
            };
            state.set(Some(if v["valid"].as_bool() == Some(true) { v["email"].as_str().map(String::from) } else { None }));
        });
    }
    let password = RwSignal::new(String::new());
    let confirm = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let mfa = RwSignal::new(false);
    let code = RwSignal::new(String::new());
    let nav = StoredValue::new_local(use_navigate());
    let token = StoredValue::new(token);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        error.set(None);
        let navigate = nav.get_value();
        spawn_local(async move {
            let body = json!({ "token": token.get_value(), "password": password.get_untracked(), "confirm": confirm.get_untracked() });
            match api::post::<Value, _>("/api/auth/reset", &body).await {
                Ok(v) if v["mfa"].as_bool() == Some(true) => mfa.set(true),
                Ok(v) => navigate(v["home"].as_str().unwrap_or("/dashboard"), Default::default()),
                Err(e) => error.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    let verify = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let navigate = nav.get_value();
        spawn_local(async move {
            match api::post::<Value, _>("/api/auth/login/mfa", &json!({ "code": code.get_untracked() })).await {
                Ok(v) => navigate(v["home"].as_str().unwrap_or("/dashboard"), Default::default()),
                // The password is already changed; a restart means signing in with it.
                Err(e) if e.restart => navigate("/login", Default::default()),
                Err(e) => { code.set(String::new()); error.set(Some(e.error)); }
            }
            busy.set(false);
        });
    };
    view! {
        <AuthFrame>
            {move || match state.get() {
                None => view! { <p class="text-sm text-muted">"Checking your link…"</p> }.into_any(),
                Some(None) => view! {
                    {heading("This link has expired", "Reset links work once, for 30 minutes. Ask for a new one and use the newest email.".into())}
                    <a class="btn-primary w-full" href="/forgot-password">"Send a new link"</a>
                    <p class="text-sm leading-[1.5] mt-6"><a class="text-brand-text font-medium hover:underline" href="/login">"← Back to sign in"</a></p>
                }.into_any(),
                Some(Some(_)) if mfa.get() => view! {
                    {heading("Two-factor check", "Your password is updated. Enter the 6-digit code from your authenticator app, or a recovery code.".into())}
                    <form class="space-y-4" on:submit=verify>
                        <div>
                            <label class="label" for="code">"Authentication code"</label>
                            <input class="input font-mono tracking-[0.2em]" id="code" name="code" autofocus required autocomplete="one-time-code" maxlength="11" placeholder="482 917"
                                prop:value=code on:input=move |e| code.set(event_target_value(&e)) />
                        </div>
                        {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                        <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Verifying…" } else { "Verify and sign in" }}</button>
                    </form>
                }.into_any(),
                Some(Some(email)) => {
                    let name = email.split('@').next().unwrap_or("").to_lowercase();
                    let long = move || password.with(|p| p.chars().count() >= 10);
                    let mixed = move || password.with(|p| p.chars().any(|c| c.is_ascii_alphabetic()) && p.chars().any(|c| !c.is_ascii_alphabetic()));
                    let no_name = move || password.with(|p| !p.is_empty() && !(name.chars().count() >= 3 && p.to_lowercase().contains(&name)));
                    let matches = move || !confirm.with(String::is_empty) && password.get() == confirm.get();
                    view! {
                        {heading("Choose a new password", format!("For {email}. Every other device will be signed out."))}
                        <form class="space-y-4" on:submit=submit>
                            <div>
                                <label class="label" for="password">"New password"</label>
                                <input class="input" id="password" type="password" required autofocus autocomplete="new-password" name="password"
                                    prop:value=password on:input=move |e| password.set(event_target_value(&e)) />
                            </div>
                            <div>
                                <label class="label" for="confirm">"Confirm new password"</label>
                                <input class="input" id="confirm" type="password" required autocomplete="new-password" name="confirm"
                                    prop:value=confirm on:input=move |e| confirm.set(event_target_value(&e)) />
                            </div>
                            <ul class="space-y-1.5 text-xs leading-[1.5]">
                                {move || rule(long(), "At least 10 characters")}
                                {move || rule(mixed(), "Letters plus a number or symbol")}
                                {move || rule(no_name(), "Doesn’t contain your email name")}
                                {move || rule(matches(), "Passwords match")}
                            </ul>
                            {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                            <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Updating…" } else { "Update password and sign in" }}</button>
                        </form>
                    }.into_any()
                }
            }}
        </AuthFrame>
    }
}
