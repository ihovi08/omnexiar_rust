//! The other sign-in screens: /register (team and client-portal invitations, src/app/(auth)/register), /login/sso
//! (single sign-on, login/sso/SsoForm.tsx), /login/2fa (the code step after single sign-on, login/2fa) and a client's
//! own /account page (src/app/(app)/account/page.tsx). Same markup and classes as the Next app (auth layout.tsx).
use crate::api;
use crate::settings::{self, header, password_row_at, sessions_row_at, Sec, Toggle, LIST_ROW};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_query_map;
use serde_json::{json, Value};

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn query(k: &str) -> Option<String> { use_query_map().with_untracked(|m| m.get(k)) }

/// safeRedirect(): a local path only, else /dashboard.
fn safe_next(t: Option<String>) -> String {
    match t {
        Some(t) if t.len() <= 512 && t.starts_with('/') && !t.starts_with("//") && !t.starts_with("/\\") && !t.chars().any(|c| (c as u32) < 0x20 || c == '\\') => t,
        _ => "/dashboard".into(),
    }
}
fn uri(s: &str) -> String { String::from(js_sys::encode_uri_component(s)) }

/// (auth)/layout.tsx: the Graphite hero (50%) and the form area. Client invitations get the "Welcome." hero.
#[component]
fn AuthLayout(#[prop(optional, into)] client: Signal<bool>, children: Children) -> impl IntoView {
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
                {move || if client.get() {
                    view! {
                        <div class="relative z-10 flex flex-col gap-4 w-[480px] max-w-full">
                            <h1 class="text-5xl font-semibold leading-[1.1] tracking-[-0.72px]">"Welcome."</h1>
                            <p class="text-base leading-[1.5] text-muted">"Follow your projects, review and sign contracts, see your invoices and message the team — all in one place."</p>
                        </div>
                    }.into_any()
                } else {
                    view! {
                        <div class="relative z-10 flex flex-col gap-4 w-[480px] max-w-full">
                            <h1 class="text-5xl font-semibold leading-[1.1] tracking-[-0.72px]">"Let’s build."</h1>
                            <p class="text-base leading-[1.5] text-muted">"Plan work on boards, track every minute with task timers, approve timesheets, sign contracts and talk to your team — all in one place."</p>
                        </div>
                    }.into_any()
                }}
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

// ───────────── /register ─────────────

/// register/page.tsx: invitation required, an invitation that can't be used, or the form (the invited email
/// read-only, the copy naming the invited role, or the client portal and the trading name they know).
#[component]
pub fn RegisterPage() -> impl IntoView {
    let invite = query("invite").unwrap_or_default();
    let path = format!("/api/auth/register?invite={}", uri(&invite));
    let data = LocalResource::new(move || { let p = path.clone(); async move { api::get::<Value>(&p).await } });
    let client = Signal::derive(move || data.get().and_then(|r| r.ok()).map(|d| d["client"] == Value::Bool(true)).unwrap_or(false));
    view! {
        <AuthLayout client=client>
            // While loading: a placeholder in the shape of what comes.
            {move || data.get().is_none().then(|| view! { <crate::ui::SkelText lines=4 /> })}
            {move || data.get().map(|r| match r {
                Ok(d) => match d["state"].as_str() {
                    Some("form") => register_form(d).into_any(),
                    Some("invalid") => notice("This invitation can’t be used", "It has expired or was already used. Ask your workspace owner for a new one."),
                    _ => notice("Invitation required", "This workspace is invite-only. Ask your workspace owner to send you an invitation, then open the link in that email."),
                },
                Err(e) => view! { <p role="alert" class="text-sm text-delayed">{e.error}</p> }.into_any(),
            })}
        </AuthLayout>
    }
}

fn notice(title: &'static str, body: &'static str) -> AnyView {
    view! {
        <h2 class="h1 tracking-[-0.32px]">{title}</h2>
        <p class="text-sm leading-[1.5] text-muted mt-2">{body}</p>
        <A href="/login" attr:class="btn-primary mt-6 w-full">"Back to sign in"</A>
    }.into_any()
}

fn register_form(d: Value) -> impl IntoView {
    let bootstrap = d["bootstrap"] == Value::Bool(true);
    let client = d["client"] == Value::Bool(true);
    let invited_email = d["email"].as_str().map(String::from);
    let (title, sub) = if bootstrap {
        ("Set up your workspace", "This first account becomes the workspace owner.".to_string())
    } else if client {
        ("Set up your client portal account", format!("{} invited you to its client portal. Set up your account to get started.", s(&d, "brandName")))
    } else {
        ("Join your team", format!("You were invited as {}. Set up your account to get started.", s(&d, "invitedAs")))
    };
    let invite = s(&d, "invite");
    let (name, job, email, password) = (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()));
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let fixed = invited_email.clone();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        pending.set(true);
        error.set(None);
        let body = json!({
            "name": name.get_untracked(), "title": job.get_untracked(), "password": password.get_untracked(), "invite": invite.clone(),
            "email": fixed.clone().unwrap_or_else(|| email.get_untracked()),
        });
        spawn_local(async move {
            match api::post::<Value, _>("/api/auth/register", &body).await {
                // A full load, so the app shell starts with the new session.
                Ok(v) => { let _ = window().location().set_href(v["home"].as_str().unwrap_or("/dashboard")); }
                Err(e) => { error.set(Some(e.error)); pending.set(false); }
            }
        });
    };
    view! {
        <div class="flex flex-col gap-1 mb-4">
            <h2 class="h1 tracking-[-0.32px]">{title}</h2>
            <p class="text-sm leading-[1.5] text-muted">{sub}</p>
        </div>
        <form class="space-y-4" on:submit=submit>
            <div><label class="label" for="name">"Full name"</label>
                <input class="input" id="name" name="name" required autocomplete="name" prop:value=name on:input=move |e| name.set(event_target_value(&e)) /></div>
            <div><label class="label" for="title">"Job title (optional)"</label>
                <input class="input" id="title" name="title" autocomplete="organization-title" prop:value=job on:input=move |e| job.set(event_target_value(&e)) /></div>
            <div><label class="label" for="email">{if client { "Email" } else { "Work email" }}</label>
                {match invited_email {
                    Some(addr) => view! { <input class="input bg-surface text-faint cursor-not-allowed focus:border focus:border-line focus:shadow-none" id="email" name="email" type="email" value=addr readonly aria-readonly="true" autocomplete="email" /> }.into_any(),
                    None => view! { <input class="input" id="email" name="email" type="email" required autocomplete="email" prop:value=email on:input=move |e| email.set(event_target_value(&e)) /> }.into_any(),
                }}
            </div>
            <div>
                <label class="label" for="password">"Password"</label>
                <input class="input" id="password" name="password" type="password" minlength="10" required autocomplete="new-password" aria-describedby="pw-hint"
                    prop:value=password on:input=move |e| password.set(event_target_value(&e)) />
                <p id="pw-hint" class="text-xs leading-[1.5] text-faint mt-1">"At least 10 characters, with a number or symbol. A passphrase works well."</p>
            </div>
            {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
            <button class="btn-primary w-full" disabled=move || pending.get()>{move || if pending.get() { "Creating…" } else { "Create account" }}</button>
        </form>
    }
}

// ───────────── single sign-on ─────────────

/// LoginForm.tsx: "or" and "Continue with <provider>" under the password form, only when SSO is set up.
#[component]
pub fn SsoButton() -> impl IntoView {
    let sso = LocalResource::new(|| api::get::<Value>("/api/auth/sso"));
    let next = safe_next(query("next"));
    view! {
        {move || sso.get().and_then(|r| r.ok()).filter(|v| v.is_object()).map(|v| view! {
            <div class="flex flex-col gap-4">
                <div class="flex items-center gap-3 text-xs leading-[1.5] text-faint" aria-hidden="true"><span class="h-px flex-1 bg-line"></span>"or"<span class="h-px flex-1 bg-line"></span></div>
                <a href=format!("/login/sso?next={}", uri(&next)) class="btn-secondary w-full">{format!("Continue with {}", s(&v, "name"))}</a>
            </div>
        })}
    }
}

/// login/sso/page.tsx: an unknown error code reads as "expired".
fn sso_error(code: &str) -> &'static str {
    match code {
        "noaccount" => "There’s no Omnexiar account for that identity. Ask your workspace owner for an invitation.",
        "provider" => "We couldn’t reach your identity provider. Try again in a minute.",
        "busy" => "Too many attempts. Try again in a few minutes.",
        _ => "Your sign-in expired or was cancelled. Please try again.",
    }
}

/// SsoForm.tsx: a top-level navigation to /api/auth/sso/start (not a form POST), so CSP form-action isn't involved.
#[component]
pub fn SsoPage() -> impl IntoView {
    let sso = LocalResource::new(|| api::get::<Value>("/api/auth/sso"));
    let next = safe_next(query("next"));
    let error = query("error").map(|e| sso_error(&e));
    let email = RwSignal::new(String::new());
    let going = RwSignal::new(false);
    let provider = move || sso.get().and_then(|r| r.ok()).filter(|v| v.is_object());
    let go = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        going.set(true);
        let _ = window().location().assign(&format!("/api/auth/sso/start?email={}&next={}", uri(email.get_untracked().trim()), uri(&next)));
    };
    view! {
        <AuthLayout>
            <form on:submit=go class="flex flex-col gap-4">
                <div class="flex flex-col gap-1">
                    <h2 class="h1 tracking-[-0.32px]">"Single sign-on"</h2>
                    <p class="text-sm leading-[1.5] text-muted">"Use the account your company gave you."</p>
                </div>
                <div class="flex flex-col gap-1.5">
                    <label class="text-xs leading-[1.3] font-medium text-muted" for="email">"Work email"</label>
                    <input class="input" id="email" name="email" type="email" required autocomplete="email" autofocus maxlength="254"
                        prop:value=email on:input=move |e| email.set(event_target_value(&e)) />
                </div>
                {move || match provider() {
                    Some(p) => {
                        let name = s(&p, "name");
                        let scope = if p["domains"].as_array().is_some_and(|d| !d.is_empty()) { "this domain" } else { "this workspace" };
                        view! {
                            <p class="flex gap-2 rounded-lg bg-delivered-bg px-3 py-2.5 text-xs leading-[1.5] text-muted">
                                <img src="/brand/icons/shield-check-fill-green.svg" alt="" aria-hidden="true" width="14" height="14" class="size-3.5 shrink-0 mt-0.5" />
                                <span>{format!("Omnexiar uses {name} for {scope}. You’ll sign in there and come straight back — 2FA is handled by {name}.")}</span>
                            </p>
                        }.into_any()
                    }
                    None if sso.get().is_some() => view! {
                        <p role="status" class="flex gap-2 rounded-lg bg-warning-bg px-3 py-2.5 text-xs leading-[1.5] text-muted">
                            "Single sign-on isn’t set up for this workspace yet. Sign in with your password, or ask your workspace owner to connect your identity provider."
                        </p>
                    }.into_any(),
                    None => ().into_any(),
                }}
                {error.map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                <button class="btn-primary w-full" disabled=move || going.get() || provider().is_none()>
                    {move || if going.get() { "Redirecting…".to_string() } else { format!("Continue with {}", provider().map(|p| s(&p, "name")).unwrap_or_else(|| "SSO".into())) }}
                </button>
                <A href="/login" attr:class="self-start text-xs leading-[1.3] font-medium text-brand-text hover:underline py-3 -my-3">"← Sign in with a password instead"</A>
            </form>
        </AuthLayout>
    }
}

// ───────────── /login/2fa ─────────────

/// login/2fa: the code step when sign-in arrived here with a ticket (single sign-on for a two-factor account).
/// Without a valid ticket it goes back to /login.
#[component]
pub fn TwoFactorPage() -> impl IntoView {
    let next = query("next").map(|n| safe_next(Some(n)));
    spawn_local(async {
        if let Ok(v) = api::get::<Value>("/api/auth/login/mfa/ticket").await {
            if v["ok"] != Value::Bool(true) { let _ = window().location().replace("/login"); }
        }
    });
    let recovery = RwSignal::new(false);
    let code = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let verify = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        pending.set(true);
        let next = next.clone();
        spawn_local(async move {
            match api::post::<Value, _>("/api/auth/login/mfa", &json!({ "code": code.get_untracked() })).await {
                Ok(v) => {
                    // Client accounts land on their Overview; everyone else where they were going.
                    let home = v["home"].as_str().unwrap_or("/dashboard");
                    let to = if home == "/dashboard" { home.to_string() } else { next.unwrap_or_else(|| home.to_string()) };
                    let _ = window().location().set_href(&to);
                }
                Err(e) if e.restart => { let _ = window().location().replace("/login"); }
                Err(e) => { code.set(String::new()); error.set(Some(e.error)); pending.set(false); }
            }
        });
    };
    let cancel = move |_| {
        spawn_local(async {
            let _ = api::post::<Value, _>("/api/auth/login/mfa/cancel", &json!({})).await;
            let _ = window().location().set_href("/login");
        });
    };
    view! {
        <AuthLayout>
            <div class="flex flex-col gap-1 mb-4">
                <h2 class="h1 tracking-[-0.32px]">"Two-factor check"</h2>
                <p class="text-sm leading-[1.5] text-muted">"Enter the 6-digit code from your authenticator app."</p>
            </div>
            <div class="space-y-4">
                <form class="space-y-4" on:submit=verify>
                    {move || if recovery.get() {
                        view! {
                            <div>
                                <label class="label" for="code">"Recovery code"</label>
                                <input class="input font-mono" id="code" name="code" autofocus required autocomplete="off" placeholder="xxxxx-xxxxx" maxlength="11"
                                    prop:value=code on:input=move |e| code.set(event_target_value(&e)) />
                                <p class="text-xs leading-[1.5] text-muted mt-1">"Each recovery code works once."</p>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div>
                                <label class="label" for="code">"Authentication code"</label>
                                <input class="input font-mono tracking-[0.2em] border-focus ring-2 ring-focus/25" id="code" name="code" autofocus required
                                    inputmode="numeric" autocomplete="one-time-code" pattern="[0-9 ]{6,7}" maxlength="7" placeholder="482 917"
                                    prop:value=code on:input=move |e| code.set(event_target_value(&e)) />
                            </div>
                        }.into_any()
                    }}
                    {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                    <button class="btn-primary w-full" disabled=move || pending.get()>{move || if pending.get() { "Verifying…" } else { "Verify and sign in" }}</button>
                </form>
                <div class="flex justify-between text-sm leading-[1.5]">
                    <button type="button" class="text-brand-text font-medium hover:underline"
                        on:click=move |_| { recovery.update(|r| *r = !*r); code.set(String::new()); error.set(None); }>
                        {move || if recovery.get() { "Use authenticator app" } else { "Lost your phone? Use a recovery code" }}
                    </button>
                    <button type="button" class="text-muted hover:text-fg" on:click=cancel>"Cancel"</button>
                </div>
            </div>
        </AuthLayout>
    }
}

// ───────────── a client's own account ─────────────

/// account/page.tsx: password, sessions and the one email switch. Staff are sent to Settings.
#[component]
pub fn ClientAccountPage() -> impl IntoView {
    settings::remember_toasts();
    let data = LocalResource::new(|| api::get::<Value>("/api/account"));
    view! {
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <div class="card p-6 flex flex-col gap-6"><crate::ui::SkelText lines=3 /><crate::ui::SkelText lines=4 /></div> })}
        {move || data.get().map(|r| match r {
            Ok(d) if d["redirect"].is_string() => { let _ = window().location().replace("/settings"); ().into_any() }
            Ok(d) => account(d).into_any(),
            Err(e) => settings::load_error(e),
        })}
    }
}

fn account(d: Value) -> impl IntoView {
    let pw = d["passwordChangedAt"].as_str().map(|t| format!("Last changed {} ago", settings::distance_strict(t))).unwrap_or_else(|| "Never changed".into());
    let on = RwSignal::new(d["emailOn"].as_bool().unwrap_or(true));
    let pending = RwSignal::new(false);
    let toasts = settings::tt();
    let flip = Callback::new(move |v: bool| {
        on.set(v);
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>("/api/account/email", &json!({ "on": v })).await {
                Ok(_) => toasts.success(if v { "Email notifications on" } else { "Email notifications off" }),
                Err(e) if e.signed_out() => {}
                Err(e) => { on.set(!v); toasts.error(e.error); }
            }
            pending.set(false);
        });
    });
    let sub = format!("{} · {}", s(&d, "email"), d["orgName"].as_str().unwrap_or("Client"));
    view! {
        <div class="mx-auto w-full max-w-[800px] px-4 md:px-6 xl:px-0 pt-4 md:pt-12 pb-20 max-md:pb-6 flex flex-col gap-10 max-md:gap-4 max-md:[&_.input]:h-12 max-md:[&_.input]:text-[15px] max-md:[&_.label]:text-[13px]">
            {header("Account", sub.into_any(), None)}
            {Sec::new("Password").list().render(password_row_at(pw, "/api/account/password"))}
            {Sec::new("Sessions").list().render(sessions_row_at("/api/account/sign-out-everywhere"))}
            {Sec::new("Email notifications").list().render(view! {
                <div class=LIST_ROW>
                    <div class="flex-1 min-w-0">
                        <p id="client-email-label" class="text-sm font-semibold leading-[1.4]">"Email me about updates, invoices and messages"</p>
                        <p class="text-xs leading-[1.4] text-muted">"Turn this off and nothing is emailed to you. Everything stays in the portal."</p>
                    </div>
                    <Toggle on=on disabled=pending label="Email me about updates, invoices and messages" on_change=flip />
                </div>
            })}
        </div>
    }
}
