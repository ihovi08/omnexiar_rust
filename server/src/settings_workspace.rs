//! Settings → the owner-only workspace pages: Modules & integrations, Integrations & API keys, API & MCP,
//! Roles & permissions, Approval rules, Time tracking, Setup guide and the Audit log
//! (src/app/(app)/settings/*; lib/actions/settings.ts, integrations.ts, integration-keys.ts, mcp.ts, time-settings.ts;
//! lib/setup-guide.ts, audit-query.ts). Every handler checks the owner role on the server.
//! Nothing here calls an outside service: Slack, Wise, Anthropic, mail servers and identity providers are
//! "not connected in this version", and keys are saved encrypted (mail_secrets::seal).
use crate::settings_account::{audit, check_password, company, iso, iso_opt, modules, ok, owner, read_setting, throttle, write_setting};
use crate::{auth::Me, shared, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Duration, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

// ───────────── Modules & integrations ─────────────

/// key, label, desc (lib/modules.ts).
pub(crate) const MODULES: [(&str, &str, &str); 6] = [
    ("boards", "Boards & tasks", "Kanban, table, timeline, automations"),
    ("time", "Time & timesheets", "Timers, approvals, time off, payroll"),
    ("contracts", "Contracts & e-sign", "Templates, bulk send, sealed PDFs"),
    ("invoicing", "Invoicing", "Bill clients from approved hours"),
    ("notes", "Notes", "Docs, specs and runbooks linked to boards"),
    ("chat", "Chat", "Channels, DMs, files and voice notes. Turn off if your team lives in Slack or Teams."),
];
const SLACK_EVENTS: [(&str, &str); 2] = [
    ("approvals", "Timesheets and time off waiting for approval"),
    ("contracts", "Contracts signed, declined or completed"),
];
pub(crate) const ASSISTANT_MODELS: [&str; 2] = ["claude-opus-5-5", "claude-sonnet-5-5"];

/// Whether a key is saved here (IntegrationSecret metadata only — the encrypted value is never read) or in the
/// server's environment.
pub(crate) async fn key_present(db: &sqlx::PgPool, name: &str) -> Result<bool, ApiError> {
    let saved: Option<String> = sqlx::query_scalar(r#"select name from "IntegrationSecret" where name = $1"#).bind(name).fetch_optional(db).await?;
    Ok(saved.is_some() || std::env::var(name).map(|v| !v.trim().is_empty()).unwrap_or(false))
}
/// A non-secret setting's value: the saved hint (non-secret values keep their first 200 characters there), else the env.
async fn plain_value(db: &sqlx::PgPool, name: &str) -> Result<Option<String>, ApiError> {
    let hint: Option<Option<String>> = sqlx::query_scalar(r#"select hint from "IntegrationSecret" where name = $1"#).bind(name).fetch_optional(db).await?;
    Ok(match hint {
        Some(h) => h,
        None => std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
    })
}
/// loadSsoPublic(): issuer, client ID and secret all set.
async fn sso(db: &sqlx::PgPool) -> Result<Option<(String, Vec<String>)>, ApiError> {
    for n in ["SSO_ISSUER", "SSO_CLIENT_ID", "SSO_CLIENT_SECRET"] {
        if !key_present(db, n).await? { return Ok(None); }
    }
    let issuer = plain_value(db, "SSO_ISSUER").await?.unwrap_or_default();
    if !issuer.starts_with("https://") { return Ok(None); }
    let name = plain_value(db, "SSO_PROVIDER_NAME").await?.map(|n| n.trim().chars().take(40).collect::<String>()).filter(|n| !n.is_empty()).unwrap_or_else(|| "your identity provider".into());
    let domains = plain_value(db, "SSO_DOMAINS").await?.unwrap_or_default().split(',').map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty()).collect();
    Ok(Some((name, domains)))
}
pub(crate) async fn assistant_switch(db: &sqlx::PgPool) -> Result<(bool, String), ApiError> {
    let v = read_setting(db, "assistant").await?;
    let on = v.as_ref().and_then(|v| v["on"].as_bool());
    let model = v.as_ref().and_then(|v| v["model"].as_str()).filter(|m| ASSISTANT_MODELS.contains(m)).unwrap_or("claude-opus-5-5");
    // A stored row without "on" fails the schema in Next and falls back to the default.
    Ok(match on { Some(on) => (on, model.into()), None => (true, "claude-opus-5-5".into()) })
}
async fn assistant_ready(db: &sqlx::PgPool) -> Result<bool, ApiError> { key_present(db, "ANTHROPIC_API_KEY").await }
async fn calendar_on(db: &sqlx::PgPool) -> Result<bool, ApiError> {
    Ok(read_setting(db, "integrations.calendar").await?.and_then(|v| v["on"].as_bool()).unwrap_or(false))
}

pub async fn modules_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let db = &state.db;
    let on = modules(db).await?;
    let feeds: i64 = sqlx::query_scalar(r#"select count(*) from "CalendarFeedToken" where "revokedAt" is null"#).fetch_one(db).await?;
    let slack = read_setting(db, "integrations.slack").await?;
    let (a_on, _) = assistant_switch(db).await?;
    let sso = sso(db).await?;
    let wise = key_present(db, "WISE_API_TOKEN").await?;
    Ok(Json(json!({
        "modules": MODULES.iter().map(|m| json!({ "key": m.0, "label": m.1, "desc": m.2, "available": true, "on": on.get(m.0).and_then(|v| v.as_bool()).unwrap_or(true) })).collect::<Vec<_>>(),
        "emailConnected": key_present(db, "SMTP_URL").await?,
        "sso": sso.map(|(name, domains)| json!({ "name": name, "domains": domains })),
        "wise": if wise { crate::wise_api::status(db, false).await } else { json!({ "state": "off" }) }, // === wise ===
        "slack": slack.filter(|s| s["hint"].is_string()).map(|s| json!({ "hint": s["hint"], "events": s["events"], "connectedAt": s["connectedAt"], "connectedBy": s["connectedBy"] })),
        "slackEvents": SLACK_EVENTS.iter().map(|e| json!({ "key": e.0, "label": e.1 })).collect::<Vec<_>>(),
        "calendar": { "on": calendar_on(db).await?, "feeds": feeds },
        "assistant": { "on": a_on, "ready": assistant_ready(db).await? },
    })))
}

#[derive(Deserialize)]
pub struct ModuleIn { key: String, on: bool }

/// setModule(): chat lives on the company row, the rest in WorkspaceSetting "modules".
pub async fn set_module(State(state): State<Shared>, me: Me, Json(b): Json<ModuleIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("settings:{}", me.id), 30, 60)?;
    let Some(m) = MODULES.iter().find(|m| m.0 == b.key) else { return Err(ApiError::bad("Invalid input")) };
    let current = modules(&state.db).await?;
    if current.get(m.0).and_then(|v| v.as_bool()) == Some(b.on) { return ok("No change."); }
    if m.0 == "chat" {
        sqlx::query(r#"insert into "Company" (id, "chatEnabled") values ('company', $1) on conflict (id) do update set "chatEnabled" = excluded."chatEnabled""#)
            .bind(b.on).execute(&state.db).await?;
    } else {
        let mut saved = Map::new();
        for x in MODULES.iter().filter(|x| x.0 != "chat") { saved.insert(x.0.into(), current.get(x.0).cloned().unwrap_or(json!(true))); }
        saved.insert(m.0.into(), json!(b.on));
        write_setting(&state.db, "modules", &Value::Object(saved), &me.id).await?;
    }
    audit(&state.db, "MODULE_TOGGLED", &me, Some(("", m.1)), Some(if b.on { "switched on for everyone" } else { "switched off for everyone" })).await;
    ok(&format!("{} {} for everyone.", m.1, if b.on { "on" } else { "off" }))
}

#[derive(Deserialize)]
pub struct OnIn { on: bool }

/// setCalendarFeeds(): switching off revokes every feed link.
pub async fn set_calendar_feeds(State(state): State<Shared>, me: Me, Json(b): Json<OnIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("integrations:{}", me.id), 20, 60)?;
    if calendar_on(&state.db).await? == b.on { return ok("No change."); }
    write_setting(&state.db, "integrations.calendar", &json!({ "on": b.on }), &me.id).await?;
    let mut revoked = 0;
    if !b.on {
        revoked = sqlx::query(r#"update "CalendarFeedToken" set "revokedAt" = $1 where "revokedAt" is null"#).bind(util::now()).execute(&state.db).await?.rows_affected();
    }
    let detail = if b.on { "Calendar subscriptions allowed".to_string() } else { format!("Calendar subscriptions switched off · {revoked} feed links revoked") };
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Calendar feed")), Some(&detail)).await;
    ok(if b.on { "Calendar feeds are on — everyone can subscribe from Account & security." } else { "Calendar feeds are off and every feed link stopped working." })
}

/// setAssistant(): needs an Anthropic key first.
pub async fn set_assistant(State(state): State<Shared>, me: Me, Json(b): Json<OnIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("integrations:{}", me.id), 20, 60)?;
    if !assistant_ready(&state.db).await? { return Err(ApiError::bad("Add an Anthropic API key in Settings → Integrations & API keys first.")); }
    let (on, model) = assistant_switch(&state.db).await?;
    if on == b.on { return ok("No change."); }
    write_setting(&state.db, "assistant", &json!({ "on": b.on, "model": model }), &me.id).await?;
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Ask Omnexiar")), Some(if b.on { "AI assistant switched on for everyone" } else { "AI assistant switched off for everyone" })).await;
    ok(if b.on { "Ask Omnexiar is on for everyone." } else { "Ask Omnexiar is off for everyone." })
}

/// disconnectSlack(): forgets the stored webhook (connecting and testing need Slack itself).
pub async fn disconnect_slack(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("integrations:{}", me.id), 20, 60)?;
    let Some(s) = read_setting(&state.db, "integrations.slack").await? else { return ok("Slack wasn’t connected.") };
    sqlx::query(r#"delete from "WorkspaceSetting" where key = 'integrations.slack'"#).execute(&state.db).await?;
    let detail = format!("Disconnected {}", s["hint"].as_str().unwrap_or(""));
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Slack")), Some(&detail)).await;
    ok("Slack disconnected. Remove the webhook in Slack too if you no longer need it.")
}

// ───────────── Integrations & API keys ─────────────

/// name, group, label, help, secret, multiline, options (lib/secrets.ts SECRET_DEFS).
type Def = (&'static str, &'static str, &'static str, &'static str, bool, bool, &'static [&'static str]);
pub(crate) const SECRET_DEFS: [Def; 19] = [
    ("ANTHROPIC_API_KEY", "assistant", "Anthropic API key", "Lets Ask Omnexiar answer questions. Create one at console.anthropic.com.", true, false, &[]),
    ("SMTP_URL", "email", "Mail server login", "The address and login of your mail server, like smtps://user:password@smtp.example.com:465.", true, false, &[]),
    ("MAIL_FROM", "email", "Default sender", "Who emails come from, like Omnexiar <no-reply@example.com>.", false, false, &[]),
    ("WISE_API_TOKEN", "wise", "Wise API token", "A personal token from Wise, Settings, Developer tools, API tokens.", true, false, &[]),
    ("WISE_PRIVATE_KEY", "wise", "Wise signing key (optional)", "Only if Wise still accepts signed requests for your account: the private key that goes with the public key you uploaded to Wise. Wise has retired this for personal tokens in the UK and EEA.", true, true, &[]),
    ("WISE_API_BASE", "wise", "Wise environment", "Live, or Wise's sandbox for testing. Your token is sent to this address.", false, false, &["https://api.wise.com", "https://api.wise-sandbox.com"]),
    ("VAPID_PUBLIC_KEY", "push", "Browser push public key", "Only needed if you bring your own keys.", false, false, &[]),
    ("VAPID_PRIVATE_KEY", "push", "Browser push private key", "Goes with the public key above.", true, false, &[]),
    ("VAPID_SUBJECT", "push", "Browser push contact", "An email link (mailto:you@example.com) or a website (https://example.com).", false, false, &[]),
    ("APNS_KEY_ID", "push", "iPhone push key ID", "The 10-character key ID from Apple.", false, false, &[]),
    ("APNS_TEAM_ID", "push", "iPhone push team ID", "Your 10-character Apple developer team ID.", false, false, &[]),
    ("APNS_KEY_P8", "push", "iPhone push key file", "Paste the whole .p8 file, including the BEGIN and END lines.", true, true, &[]),
    ("APNS_BUNDLE_ID", "push", "iPhone app ID", "The app's bundle ID, like com.omnexiar.app.", false, false, &[]),
    ("APNS_ENV", "push", "iPhone push environment", "Production for TestFlight and App Store builds, sandbox for builds run from Xcode.", false, false, &["production", "sandbox"]),
    ("SSO_ISSUER", "sso", "Identity provider address", "The https:// address of your provider, like https://acme.okta.com.", false, false, &[]),
    ("SSO_CLIENT_ID", "sso", "Client ID", "From the app you created at your identity provider.", false, false, &[]),
    ("SSO_CLIENT_SECRET", "sso", "Client secret", "From the same app.", true, false, &[]),
    ("SSO_PROVIDER_NAME", "sso", "Button name", "Shown on the sign-in button, like Okta.", false, false, &[]),
    ("SSO_DOMAINS", "sso", "Email domains", "Optional. Domains that sign in this way, separated by commas.", false, false, &[]),
];

fn smtp_env_key(domain: &str) -> String {
    format!("SMTP_URL_{}", domain.trim().to_uppercase().chars().map(|c| if c.is_ascii_uppercase() || c.is_ascii_digit() { c } else { '_' }).collect::<String>())
}
fn domain_of(address: &str) -> String { address.split('@').nth(1).unwrap_or("").trim().to_lowercase() }
fn brand_smtp(name: &str) -> bool {
    name.strip_prefix("SMTP_URL_").is_some_and(|r| (3..=80).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
}

/// One mailbox row per trading-name sending domain.
async fn mailboxes(db: &sqlx::PgPool) -> Result<Vec<(String, String)>, ApiError> {
    let rows: Vec<String> = sqlx::query_scalar(r#"select "fromAddress" from "TradingName" where "archivedAt" is null order by position asc, "createdAt" asc"#).fetch_all(db).await?;
    let mut out: Vec<(String, String)> = vec![];
    for a in rows {
        let d = domain_of(&a);
        if d.is_empty() { continue; }
        let n = smtp_env_key(&d);
        if !out.iter().any(|x| x.0 == n) { out.push((n, a)); }
    }
    Ok(out)
}

/// secretStatuses(): where each setting comes from and a safe thing to show — "••••last4 hint" for a secret, the
/// value for a non-secret one. Never the secret itself.
async fn statuses(db: &sqlx::PgPool, names: &[(String, bool)]) -> Result<Vec<Value>, ApiError> {
    let list: Vec<String> = names.iter().map(|n| n.0.clone()).collect();
    let rows: Vec<(String, String, Option<String>, Option<String>, NaiveDateTime)> = sqlx::query_as(
        r#"select name, last4, hint, "updatedById", "updatedAt" from "IntegrationSecret" where name = any($1)"#,
    )
    .bind(&list).fetch_all(db).await?;
    let ids: Vec<String> = rows.iter().filter_map(|r| r.3.clone()).collect();
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1)"#).bind(&ids).fetch_all(db).await?;
    Ok(names.iter().map(|(name, secret)| {
        let env = std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        match rows.iter().find(|r| &r.0 == name) {
            None => match env {
                Some(v) => json!({ "name": name, "source": "env", "display": if *secret { Value::Null } else { json!(v) }, "updatedAt": null, "updatedBy": null }),
                None => json!({ "name": name, "source": "none", "display": null, "updatedAt": null, "updatedBy": null }),
            },
            Some(r) => {
                let display = if *secret {
                    format!("••••{}{}", r.1, r.2.as_deref().map(|h| format!(" {h}")).unwrap_or_default())
                } else {
                    r.2.clone().unwrap_or_default()
                };
                let by = r.3.as_ref().and_then(|id| users.iter().find(|u| &u.0 == id)).map(|u| u.1.clone());
                json!({ "name": name, "source": "app", "display": display, "updatedAt": iso(r.4), "updatedBy": by, "envSet": env.is_some() })
            }
        }
    }).collect())
}

pub async fn integrations_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let db = &state.db;
    let fields: Vec<Value> = SECRET_DEFS.iter().map(|d| json!({
        "name": d.0, "group": d.1, "label": d.2, "help": d.3, "secret": d.4,
        "multiline": d.5, "options": if d.6.is_empty() { Value::Null } else { json!(d.6) },
    })).collect();
    let boxes: Vec<Value> = mailboxes(db).await?.into_iter().map(|(n, a)| json!({ "name": n, "group": "email", "label": a, "help": "Lets this trading name send from its own address", "secret": true })).collect();
    let mut names: Vec<(String, bool)> = SECRET_DEFS.iter().map(|d| (d.0.to_string(), d.4)).collect();
    names.extend(boxes.iter().map(|b| (b["name"].as_str().unwrap_or("").to_string(), true)));
    let (on, model) = assistant_switch(db).await?;
    Ok(Json(json!({
        "fields": fields, "mailboxes": boxes, "statuses": statuses(db, &names).await?, "models": ASSISTANT_MODELS,
        "assistant": { "on": on, "model": model, "ready": assistant_ready(db).await? },
        "wisePublicKey": null,
    })))
}

#[derive(Deserialize)]
pub struct RemoveKeyIn { name: String, password: String }

/// removeIntegrationKey(): password-checked; the server's own (environment) value is used again afterwards.
pub async fn remove_key(State(state): State<Shared>, me: Me, Json(b): Json<RemoveKeyIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("intkeys:{}", me.id), 20, 60)?;
    if b.name.len() < 3 || b.name.len() > 100 { return Err(ApiError::bad("Invalid input")); }
    let label = match SECRET_DEFS.iter().find(|d| d.0 == b.name) { Some(d) => d.2, None if brand_smtp(&b.name) => "Mailbox login", None => return Err(ApiError::bad("Unknown setting.")) };
    if b.password.chars().count() > 200 { return Err(ApiError::bad("Invalid input")); }
    check_password(&state.db, "intkeys-pw", &me, &b.password).await?;
    let n = sqlx::query(r#"delete from "IntegrationSecret" where name = $1"#).bind(&b.name).execute(&state.db).await?.rows_affected();
    crate::mail_secrets::invalidate();
    crate::wise_secret::invalidate();
    if n == 0 { return ok(&format!("{label} wasn't saved here.")); }
    audit(&state.db, "INTEGRATION_KEY_REMOVED", &me, Some(("", label)), Some("removed")).await;
    let env = std::env::var(&b.name).map(|v| !v.trim().is_empty()).unwrap_or(false);
    ok(&format!("{label} removed.{}", if env { " The server's own value is used again." } else { "" }))
}

#[derive(Deserialize)]
pub struct SetKeyIn { name: String, value: String, password: String }

/// setIntegrationKey(): password-checked; the value is encrypted (AES-256-GCM, bound to its name) and used instead
/// of the server's own (environment) value. Only the last 4 characters of a secret are kept readable, for display.
pub async fn set_key(State(state): State<Shared>, me: Me, Json(b): Json<SetKeyIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("intkeys:{}", me.id), 20, 60)?;
    if b.name.len() < 3 || b.name.len() > 100 { return Err(ApiError::bad("Invalid input")); }
    let def = SECRET_DEFS.iter().find(|d| d.0 == b.name);
    let (label, secret, multiline, options): (&str, bool, bool, &[&str]) = match def {
        Some(d) => (d.2, d.4, d.5, d.6),
        None if brand_smtp(&b.name) => ("Mailbox login", true, false, &[]),
        None => return Err(ApiError::bad("Unknown setting.")),
    };
    if b.password.chars().count() > 200 { return Err(ApiError::bad("Invalid input")); }
    let value = if multiline { b.value.trim().replace("\r\n", "\n") } else { b.value.trim().to_string() };
    if value.is_empty() { return Err(ApiError::bad(format!("Enter the {}.", label.to_lowercase()))); }
    if value.chars().count() > 10_000 { return Err(ApiError::bad("That's too long.")); }
    if !multiline && value.contains('\n') { return Err(ApiError::bad("Enter it on one line.")); }
    if !options.is_empty() && !options.contains(&value.as_str()) { return Err(ApiError::bad("Choose one of the options.")); }
    if b.name.starts_with("SMTP_URL") && !(value.starts_with("smtp://") || value.starts_with("smtps://")) {
        return Err(ApiError::bad("Start it with smtps:// (or smtp://), like smtps://user:password@smtp.example.com:465."));
    }
    if b.name == "SSO_ISSUER" && !value.starts_with("https://") { return Err(ApiError::bad("Use the https:// address of your provider.")); }
    check_password(&state.db, "intkeys-pw", &me, &b.password).await?;
    let Some(enc) = crate::mail_secrets::seal(&b.name, &value) else {
        return Err(ApiError::bad("The server has no encryption key (AUTH_SECRET or SECRETS_ENCRYPTION_KEY), so keys can't be saved here."));
    };
    let last4: String = if secret { value.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect() } else { String::new() };
    let hint: Option<String> = (!secret).then(|| value.chars().take(200).collect());
    sqlx::query(
        r#"insert into "IntegrationSecret" (name, "valueEnc", last4, hint, "updatedById", "updatedAt") values ($1, $2, $3, $4, $5, now())
           on conflict (name) do update set "valueEnc" = excluded."valueEnc", last4 = excluded.last4, hint = excluded.hint,
           "updatedById" = excluded."updatedById", "updatedAt" = now()"#,
    )
    .bind(&b.name).bind(&enc).bind(&last4).bind(&hint).bind(&me.id).execute(&state.db).await?;
    crate::mail_secrets::invalidate();
    crate::wise_secret::invalidate();
    audit(&state.db, "INTEGRATION_KEY_SET", &me, Some(("", label)), Some("saved")).await;
    ok(&format!("{label} saved."))
}

#[derive(Deserialize)]
pub struct TestIntegrationIn { group: String }

/// testIntegration(): checks that a saved connection works, for the AI assistant, Wise and single sign-on.
/// (Email has its own check at /api/mail/test, which can also send a test email.)
pub async fn test_integration(State(state): State<Shared>, me: Me, Json(b): Json<TestIntegrationIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("inttest:{}", me.id), 10, 60)?;
    let db = &state.db;
    let r: Result<String, String> = match b.group.as_str() {
        "assistant" => crate::api_ai::check_key(db).await,
        "email" => crate::mail::verify_smtp(db).await.map(|_| "Connected to the mail server.".to_string()),
        "wise" => {
            if crate::wise_api::token(db).await.is_none() {
                Err("Add the Wise API token first.".to_string())
            } else {
                match crate::wise_api::get(db, "/v2/profiles").await {
                    Ok(v) => {
                        let n = v.as_array().map(|a| a.len()).unwrap_or(0);
                        let env = if crate::wise_api::is_sandbox(db).await { " (sandbox)" } else { "" };
                        Ok(format!("Connected to Wise{env}: {n} profile{} found.", if n == 1 { "" } else { "s" }))
                    }
                    Err(e) => Err(format!("{}.", e.message.trim_end_matches('.'))),
                }
            }
        }
        "sso" => crate::access_sso::check_issuer(db).await,
        _ => Err("This integration can't be tested.".to_string()),
    };
    match r { Ok(m) => ok(&m), Err(e) => Err(ApiError::bad(e)) }
}

#[derive(Deserialize)]
pub struct ModelIn { model: String }

pub async fn set_model(State(state): State<Shared>, me: Me, Json(b): Json<ModelIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("intkeys:{}", me.id), 20, 60)?;
    if !ASSISTANT_MODELS.contains(&b.model.as_str()) { return Err(ApiError::bad("Invalid input")); }
    let (on, model) = assistant_switch(&state.db).await?;
    if model == b.model { return ok("No change."); }
    write_setting(&state.db, "assistant", &json!({ "on": on, "model": b.model }), &me.id).await?;
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Ask Omnexiar")), Some(&format!("model → {}", b.model))).await;
    ok("Model changed.")
}

// ───────────── API & MCP ─────────────

pub(crate) const MCP_SCOPES: [&str; 8] = ["read", "read:contracts", "read:finance", "write:tasks", "write:automations", "write:templates", "write:onboarding", "write:settings"];

pub async fn mcp_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let on = read_setting(&state.db, "mcp").await?.and_then(|v| v["on"].as_bool()).unwrap_or(false);
    type Row = (String, String, String, String, NaiveDateTime, Option<NaiveDateTime>, Option<String>, Option<NaiveDateTime>, NaiveDateTime, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        r#"select t.id, t.name, t.prefix, t.scopes, t."expiresAt", t."lastUsedAt", t."lastUsedIp", t."revokedAt", t."createdAt", u.name
           from "McpToken" t left join "User" u on u.id = t."userId" order by t."createdAt" desc limit 200"#,
    )
    .fetch_all(&state.db).await?;
    let now = util::now();
    let tokens: Vec<Value> = rows.into_iter().map(|r| {
        let scopes: Vec<String> = serde_json::from_str::<Vec<String>>(&r.3).unwrap_or_default().into_iter().filter(|s| MCP_SCOPES.contains(&s.as_str())).collect();
        let scopes = if scopes.iter().any(|s| s == "read") { scopes } else { [vec!["read".to_string()], scopes].concat() };
        json!({
            "status": if r.7.is_some() { "revoked" } else if r.4 <= now { "expired" } else { "active" },
            "id": r.0, "name": r.1, "prefix": r.2, "scopes": scopes, "owner": r.9.unwrap_or_else(|| "Someone".into()),
            "createdAt": iso(r.8), "expiresAt": iso(r.4), "lastUsedAt": iso_opt(r.5), "lastUsedIp": r.6, "revokedAt": iso_opt(r.7),
        })
    }).collect();
    Ok(Json(json!({ "on": on, "url": format!("{}/api/mcp", util::app_url()), "tokens": tokens })))
}

pub async fn set_mcp(State(state): State<Shared>, me: Me, Json(b): Json<OnIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("mcp-admin:{}", me.id), 30, 60)?;
    write_setting(&state.db, "mcp", &json!({ "on": b.on }), &me.id).await?;
    audit(&state.db, "MCP_SWITCHED", &me, Some(("", "MCP server")), Some(if b.on { "switched on" } else { "switched off" })).await;
    ok(if b.on { "MCP server switched on." } else { "MCP server switched off." })
}

#[derive(Deserialize)]
pub struct TokenIn {
    name: String,
    #[serde(rename = "expiresInDays")]
    expires_in_days: i64,
    scopes: Vec<String>,
    password: String,
}

/// createMcpToken(): the token leaves the server only here, once. Only its SHA-256 and first 12 characters are stored.
pub async fn create_token(State(state): State<Shared>, me: Me, Json(b): Json<TokenIn>) -> ApiResult<Value> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rand::RngCore;
    use sha2::{Digest, Sha256};
    owner(&me)?;
    throttle(&format!("mcp-create:{}", me.id), 10, 3600)?;
    let name = b.name.trim().to_string();
    if name.chars().count() < 3 { return Err(ApiError::bad("Give the token a name of at least 3 characters.")); }
    if name.chars().count() > 60 { return Err(ApiError::bad("Keep the name under 60 characters.")); }
    if ![30, 90, 365].contains(&b.expires_in_days) { return Err(ApiError::bad("Choose how long the token lasts.")); }
    if b.scopes.len() > 20 || b.scopes.iter().any(|s| !MCP_SCOPES.contains(&s.as_str())) { return Err(ApiError::bad("Invalid input")); }
    if b.password.is_empty() { return Err(ApiError::bad("Enter your password.")); }
    if b.password.chars().count() > 200 { return Err(ApiError::bad("Invalid input")); }
    check_password(&state.db, "mcp-pw", &me, &b.password).await?;
    let now = util::now();
    let active: i64 = sqlx::query_scalar(r#"select count(*) from "McpToken" where "userId" = $1 and "revokedAt" is null and "expiresAt" > $2"#).bind(&me.id).bind(now).fetch_one(&state.db).await?;
    if active >= 10 { return Err(ApiError::bad("You have 10 active tokens. Revoke one first.")); }
    let mut scopes: Vec<String> = vec!["read".into()];
    for s in &b.scopes { if !scopes.contains(s) { scopes.push(s.clone()); } }
    let expires = now + Duration::days(b.expires_in_days);
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let token = format!("omx_mcp_{}", URL_SAFE_NO_PAD.encode(raw));
    let hash: String = Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    sqlx::query(r#"insert into "McpToken" (id, "userId", name, "tokenHash", prefix, scopes, "expiresAt", "createdAt") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
        .bind(util::new_id()).bind(&me.id).bind(&name).bind(&hash).bind(&token[..12]).bind(json!(scopes).to_string()).bind(expires).bind(now)
        .execute(&state.db).await?;
    let detail = format!("scopes: {} · expires {}", scopes.join(", "), expires.format("%Y-%m-%d"));
    audit(&state.db, "MCP_TOKEN_CREATED", &me, Some(("", &name)), Some(&detail)).await;
    Ok(Json(json!({ "ok": "Token created.", "token": token })))
}

pub async fn revoke_token(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("mcp-admin:{}", me.id), 30, 60)?;
    if id.is_empty() || id.len() > 40 { return Err(ApiError::bad("Invalid input")); }
    let t: Option<(String, String, String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select id, name, "userId", "revokedAt" from "McpToken" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((tid, name, uid, revoked)) = t else { return Err(ApiError::bad("Token not found.")) };
    if revoked.is_some() { return ok("Already revoked."); }
    sqlx::query(r#"update "McpToken" set "revokedAt" = $2 where id = $1"#).bind(&tid).bind(util::now()).execute(&state.db).await?;
    let by: Option<String> = if uid == me.id { None } else { sqlx::query_scalar(r#"select name from "User" where id = $1"#).bind(&uid).fetch_optional(&state.db).await? };
    let detail = by.map(|n| format!("created by {n}"));
    audit(&state.db, "MCP_TOKEN_REVOKED", &me, Some((&tid, &name)), detail.as_deref()).await;
    ok("Token revoked.")
}

// ───────────── Roles & permissions ─────────────

pub async fn roles_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let counts: Vec<(String, i64)> = sqlx::query_as(r#"select role, count(*) from "User" where active group by role"#).fetch_all(&state.db).await?;
    let rules = approval_rules(&state.db).await?;
    let mfa: Vec<Value> = ["ADMIN", "MANAGER", "FINANCE", "MEMBER"].iter().map(|r| json!(crate::settings_account::mfa_required(r))).collect();
    Ok(Json(json!({
        "counts": counts.into_iter().map(|(r, n)| (r, json!(n))).collect::<Map<_, _>>(),
        "approver": rules["approver"], "modules": modules(&state.db).await?, "mfa": mfa,
        "sso": sso(&state.db).await?.map(|(n, _)| json!({ "name": n })),
    })))
}

// ───────────── Approval rules ─────────────

fn default_rules() -> Value {
    json!({ "approver": "MANAGER", "noManagerFallback": "ADMINS",
        "overtime": { "daily": true, "weekly": true, "weekend": true, "flagLongTimers": true, "fixedPrice": false },
        "multipliers": { "daily": 1.5, "weekly": 1.5, "weekend": 2 } })
}
const OVERTIME_KEYS: [&str; 5] = ["daily", "weekly", "weekend", "flagLongTimers", "fixedPrice"];
const MULT_KEYS: [&str; 3] = ["daily", "weekly", "weekend"];

/// ApprovalRulesSchema: missing parts take their defaults; `strict` rejects unknown keys at every level.
fn parse_rules(v: &Value, strict: bool) -> Result<Value, String> {
    let d = default_rules();
    let o = v.as_object().ok_or("Invalid input")?;
    if strict && o.keys().any(|k| !["approver", "noManagerFallback", "overtime", "multipliers"].contains(&k.as_str())) { return Err("Invalid input".into()); }
    let approver = match o.get("approver") { None => "MANAGER", Some(Value::String(s)) if s == "MANAGER" || s == "ADMIN" => s.as_str(), _ => return Err("Invalid input".into()) };
    match o.get("noManagerFallback") { None => {}, Some(Value::String(s)) if s == "ANY_MANAGER" || s == "ADMINS" => {}, _ => return Err("Invalid input".into()) }
    let mut overtime = d["overtime"].clone();
    if let Some(ov) = o.get("overtime") {
        let ov = ov.as_object().ok_or("Invalid input")?;
        for (k, x) in ov {
            if !OVERTIME_KEYS.contains(&k.as_str()) { if strict { return Err("Invalid input".into()) } else { continue } }
            overtime[k] = json!(x.as_bool().ok_or("Invalid input")?);
        }
    }
    let mut mult = d["multipliers"].clone();
    if let Some(m) = o.get("multipliers") {
        let m = m.as_object().ok_or("Invalid input")?;
        for (k, x) in m {
            if !MULT_KEYS.contains(&k.as_str()) { if strict { return Err("Invalid input".into()) } else { continue } }
            let n = x.as_f64().ok_or("Invalid input")?;
            if n < 1.0 { return Err("Too small: expected number to be >=1".into()); }
            if n > 5.0 { return Err("Too big: expected number to be <=5".into()); }
            if ((n * 100.0).round() - n * 100.0).abs() > 1e-6 { return Err("Invalid number: must be a multiple of 0.01".into()); }
            mult[k] = x.clone();
        }
    }
    Ok(json!({ "approver": approver, "noManagerFallback": "ADMINS", "overtime": overtime, "multipliers": mult }))
}
pub(crate) async fn approval_rules(db: &sqlx::PgPool) -> Result<Value, ApiError> {
    Ok(read_setting(db, "approvalRules").await?.and_then(|v| parse_rules(&v, false).ok()).unwrap_or_else(default_rules))
}
/// JavaScript's String(n) for the numbers these pages show (1.5, 2, 37.5).
pub(crate) fn js_num(v: &Value) -> String {
    match v.as_f64() {
        Some(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", n as i64),
        Some(n) => format!("{n}"),
        None => match v { Value::String(s) => s.clone(), other => other.to_string() },
    }
}

pub async fn approvals_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let people: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        r#"select id, name, role, "managerId" from "User" where active and role <> 'CLIENT' order by name asc"#,
    )
    .fetch_all(&state.db).await?;
    let first = |n: &str| n.split(' ').next().unwrap_or(n).to_string();
    let mut teams: Vec<(String, Vec<String>)> = vec![];
    for p in &people {
        if let Some(m) = &p.3 {
            if people.iter().any(|x| &x.0 == m) {
                match teams.iter_mut().find(|t| &t.0 == m) { Some(t) => t.1.push(first(&p.1)), None => teams.push((m.clone(), vec![first(&p.1)])) }
            }
        }
    }
    let lines: Vec<String> = teams.iter().map(|(m, names)| format!("{} for {}", people.iter().find(|x| &x.0 == m).map(|x| x.1.as_str()).unwrap_or(""), names.join(", "))).collect();
    let unassigned: Vec<String> = people.iter().filter(|p| p.3.is_none() && p.2 != "ADMIN").map(|p| first(&p.1)).collect();
    let owners: Vec<String> = people.iter().filter(|p| p.2 == "ADMIN").map(|p| first(&p.1)).collect();
    let start = shared::period_start(chrono::Local::now().date_naive());
    let (end, pay) = (start + Duration::days(13), start + Duration::days(18));
    let f = |d: NaiveDate| d.format("%-d %b").to_string();
    Ok(Json(json!({
        "rules": approval_rules(&state.db).await?, "managerLines": lines, "unassigned": unassigned,
        "period": format!("{} – {}", f(start), f(end)), "payDate": f(pay), "owners": owners, "payDays": (pay - end).num_days(),
    })))
}

pub async fn save_approvals(State(state): State<Shared>, me: Me, Json(b): Json<Value>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("settings:{}", me.id), 30, 60)?;
    let next = parse_rules(&b, true).map_err(ApiError::bad)?;
    let before = approval_rules(&state.db).await?;
    let label = |a: &Value| if a == "ADMIN" { "owners only" } else { "line manager" };
    let mut changes = vec![];
    if before["approver"] != next["approver"] { changes.push(format!("approver {} → {}", label(&before["approver"]), label(&next["approver"]))); }
    for k in OVERTIME_KEYS {
        if before["overtime"][k] != next["overtime"][k] { changes.push(format!("{k} overtime {}", if next["overtime"][k] == true { "on" } else { "off" })); }
    }
    for k in MULT_KEYS {
        if before["multipliers"][k].as_f64() != next["multipliers"][k].as_f64() {
            changes.push(format!("{k} overtime pay {}× → {}×", js_num(&before["multipliers"][k]), js_num(&next["multipliers"][k])));
        }
    }
    if changes.is_empty() { return ok("No changes to save."); }
    write_setting(&state.db, "approvalRules", &next, &me.id).await?;
    audit(&state.db, "APPROVAL_RULES_CHANGED", &me, Some(("", "Timesheet approval")), Some(&changes.join(" · "))).await;
    ok("Approval rules saved.")
}

// ───────────── Time tracking (lib/time-rules.ts) ─────────────

enum Kind { Bool(bool), Int(i64, i64, i64), Num(f64, f64, f64), Enum(&'static str, &'static [&'static str]), Time(&'static str) }
/// key, kind (with default and limits), audit label.
const TIME_RULES: [(&str, Kind, &str); 24] = [
    ("requireNote", Kind::Bool(false), "description required"),
    ("billableDefault", Kind::Bool(true), "billable by default"),
    ("flagAfterH", Kind::Int(10, 1, 24), "flag entries after (h)"),
    ("idleCheck", Kind::Bool(true), "idle check"),
    ("idleAfterMin", Kind::Int(10, 1, 120), "idle after (min)"),
    ("weeklyGoalH", Kind::Num(40.0, 1.0, 80.0), "weekly goal (h)"),
    ("lockOlder", Kind::Bool(false), "lock older entries"),
    ("lockOlderDays", Kind::Int(14, 1, 90), "lock after (days)"),
    ("requireTags", Kind::Bool(false), "tags required"),
    ("splitAtMidnight", Kind::Bool(true), "split timers at midnight"),
    ("roundMode", Kind::Enum("off", &["off", "up", "down", "nearest"]), "rounding"),
    ("roundMin", Kind::Int(5, 1, 60), "round to (min)"),
    ("roundEach", Kind::Bool(true), "round each entry"),
    ("deepWork", Kind::Bool(true), "deep work blocks"),
    ("deepBlockMin", Kind::Int(25, 5, 180), "deep work block (min)"),
    ("deepBreakMin", Kind::Int(5, 1, 30), "deep work break (min)"),
    ("deepLongBreakMin", Kind::Int(15, 5, 60), "deep work long break (min)"),
    ("billableGoalPct", Kind::Int(80, 0, 100), "billable share goal (%)"),
    ("remind", Kind::Bool(true), "daily goal reminder"),
    ("remindAt", Kind::Time("16:00"), "reminder time"),
    ("remindInApp", Kind::Bool(true), "reminder in-app"),
    ("remindEmail", Kind::Bool(false), "reminder email"),
    ("remindPush", Kind::Bool(true), "reminder push"),
    ("tellManagers", Kind::Bool(true), "tell managers about missing timesheets"),
];

/// TimeRulesSchema.parse: every field optional with its default; anything out of range fails the whole object.
pub(crate) fn parse_time_rules(v: &Value, strict: bool) -> Option<Map<String, Value>> {
    let o = v.as_object()?;
    if strict && o.keys().any(|k| !TIME_RULES.iter().any(|r| r.0 == k)) { return None; }
    let mut out = Map::new();
    for (k, kind, _) in TIME_RULES.iter() {
        let x = o.get(*k);
        let val = match (kind, x) {
            (Kind::Bool(d), None) => json!(d),
            (Kind::Bool(_), Some(Value::Bool(b))) => json!(b),
            (Kind::Int(d, _, _), None) => json!(d),
            (Kind::Int(_, lo, hi), Some(n)) => { let f = n.as_f64()?; if f.fract() != 0.0 || f < *lo as f64 || f > *hi as f64 { return None; } json!(f as i64) }
            (Kind::Num(d, _, _), None) => num(*d),
            (Kind::Num(_, lo, hi), Some(n)) => { let f = n.as_f64()?; if f < *lo || f > *hi { return None; } num(f) }
            (Kind::Enum(d, _), None) => json!(d),
            (Kind::Enum(_, opts), Some(Value::String(s))) if opts.contains(&s.as_str()) => json!(s),
            (Kind::Time(d), None) => json!(d),
            (Kind::Time(_), Some(Value::String(s))) if s.len() == 5 && s.as_bytes()[2] == b':' && s.bytes().enumerate().all(|(i, c)| i == 2 || c.is_ascii_digit()) => json!(s),
            _ => return None,
        };
        out.insert(k.to_string(), val);
    }
    Some(out)
}
fn same(a: &Value, b: &Value) -> bool { match (a.as_f64(), b.as_f64()) { (Some(x), Some(y)) => x == y, _ => a == b } }
fn num(f: f64) -> Value { if f.fract() == 0.0 { json!(f as i64) } else { json!(f) } }
pub(crate) async fn time_rules(db: &sqlx::PgPool) -> Result<Map<String, Value>, ApiError> {
    let d = parse_time_rules(&json!({}), false).unwrap_or_default();
    Ok(read_setting(db, "timeRules").await?.and_then(|v| parse_time_rules(&v, false)).unwrap_or(d))
}

pub async fn time_rules_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    Ok(Json(json!({ "rules": time_rules(&state.db).await? })))
}

pub async fn save_time_rules(State(state): State<Shared>, me: Me, Json(b): Json<Value>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("time-rules:{}", me.id), 30, 3600)?;
    let next = parse_time_rules(&b, true).ok_or_else(|| ApiError::bad("Invalid settings"))?;
    let before = time_rules(&state.db).await?;
    let changes: Vec<String> = TIME_RULES.iter()
        .filter(|r| !same(&before[r.0], &next[r.0]))
        .map(|r| format!("{} {} → {}", r.2, js_num(&before[r.0]), js_num(&next[r.0])))
        .collect();
    if changes.is_empty() { return ok("No changes to save."); }
    write_setting(&state.db, "timeRules", &Value::Object(next), &me.id).await?;
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Time tracking rules")), Some(&changes.join(" · "))).await;
    ok("Time tracking rules saved")
}

// ───────────── Setup guide (lib/setup-guide.ts) ─────────────

pub(crate) async fn setup_steps(db: &sqlx::PgPool, admin_id: &str) -> Result<(Vec<Value>, usize, usize), ApiError> {
    let (cname, tz, _) = company(db).await?;
    let people: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, role, "managerId" from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?;
    let now = util::now();
    let invites: i64 = sqlx::query_scalar(r#"select count(*) from "Invite" where "usedAt" is null and "expiresAt" > $1"#).bind(now).fetch_one(db).await?;
    let managers = people.iter().filter(|p| p.1 == "MANAGER").count();
    let rules: Option<String> = sqlx::query_scalar(r#"select key from "WorkspaceSetting" where key = 'approvalRules'"#).fetch_optional(db).await?;
    let notify: Option<String> = sqlx::query_scalar(r#"select "userId" from "NotificationSettings" where "userId" = $1"#).bind(admin_id).fetch_optional(db).await?;
    let invoicing: Option<String> = sqlx::query_scalar(r#"select key from "WorkspaceSetting" where key = 'invoicing'"#).fetch_optional(db).await?;
    let clients: i64 = sqlx::query_scalar(r#"select count(*) from "Client""#).fetch_one(db).await?;
    let ids: Vec<String> = people.iter().map(|p| p.0.clone()).collect();
    let with_rate: i64 = sqlx::query_scalar(r#"select count(distinct "userId") from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2"#).bind(&ids).bind(now).fetch_one(db).await?;
    let sso = sso(db).await?;
    let members: Vec<_> = people.iter().filter(|p| p.1 == "MEMBER").collect();
    let with_manager = members.iter().filter(|m| m.2.is_some()).count();
    let start = shared::period_start(chrono::Local::now().date_naive());
    let pl = |n: usize, one: &str, many: &str| if n == 1 { one.to_string() } else { many.to_string() };
    let n = people.len();
    let step = |key: &str, title: &str, detail: String, done: bool, href: &str, cta: &str, optional: bool| json!({ "key": key, "title": title, "detail": detail, "done": done, "href": href, "cta": cta, "optional": optional });
    let steps = vec![
        step("company", "Company & timezone", format!("{cname} · {tz}"), true, "/settings", "Edit", false),
        step("team", "Invite your team", format!("{n} {} joined · {invites} invite{} pending", pl(n, "person", "people"), if invites == 1 { "" } else { "s" }), n > 1, "/team", "Invite people", false),
        step("sso", "Single sign-on", sso.as_ref().map(|s| format!("{} connected", s.0)).unwrap_or_else(|| "Optional · connect your identity provider".into()), sso.is_some(), "/settings/integrations#sso", "Set up SSO", true),
        step("roles", "Roles & permissions", format!("5 roles · {managers} manager{}", if managers == 1 { "" } else { "s" }), managers > 0, "/settings/roles", "Review roles", false),
        step("rates", "Hourly rates & pay periods", format!("{with_rate} of {n} rates set · 2-week periods from {}", start.format("%-d %b")), n > 0 && with_rate as usize == n, "/timesheet?tab=payroll", "Set rates", false),
        step("approvals", "Approval rules", format!("Line manager → payroll lock · {with_manager} of {} members have a manager", members.len()), rules.is_some() || (!members.is_empty() && with_manager == members.len()), "/settings/approvals", "Set rules", false),
        step("invoicing", "Invoicing & VAT", if invoicing.is_some() { "VAT rates, numbering and invoice footer saved".into() } else { "Add your company VAT number and invoice footer".into() }, invoicing.is_some(), "/settings/invoicing", "Finish invoicing", false),
        step("notifications", "Notifications", "Choose your channels and quiet hours".into(), notify.is_some(), "/settings/notifications", "Choose my notifications", false),
        step("client", "Add your first client", if clients > 0 { format!("{clients} client{} added", if clients == 1 { "" } else { "s" }) } else { "Add the companies you work for, then send them a contract or invoice".into() }, clients > 0, "/team/clients", "New client", false),
    ];
    let countable: Vec<&Value> = steps.iter().filter(|s| s["optional"] != true).collect();
    let done = countable.iter().filter(|s| s["done"] == true).count();
    let total = countable.len();
    Ok((steps, done, total))
}

pub async fn setup_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let (steps, done, total) = setup_steps(&state.db, &me.id).await?;
    Ok(Json(json!({ "steps": steps, "done": done, "total": total })))
}

// ───────────── Audit log (lib/audit-query.ts) ─────────────

const TABS: [(&str, Option<&str>); 8] = [
    ("all", None), ("security", Some("SECURITY")), ("money", Some("MONEY")), ("contracts", Some("CONTRACTS")),
    ("people", Some("PEOPLE")), ("approvals", Some("APPROVALS")), ("settings", Some("SETTINGS")), ("ai", Some("AI")),
];
const ALERTS: [&str; 4] = ["SIGN_IN_FAILED", "SIGN_IN_LOCKED", "MFA_DISABLED", "MCP_TOOL_DENIED"];
const LIMIT: i64 = 200;

struct Filters { q: String, tab: &'static str, range: &'static str, from: Option<NaiveDate>, to: Option<NaiveDate> }
fn parse_filters(sp: &HashMap<String, String>) -> Filters {
    let one = |k: &str| sp.get(k).cloned().unwrap_or_default();
    let tab = TABS.iter().find(|t| t.0 == one("cat")).map(|t| t.0).unwrap_or("all");
    let range = ["7", "30", "custom"].into_iter().find(|r| *r == one("range")).unwrap_or("7");
    let date = |k: &str| { let s = one(k); (s.len() == 10).then(|| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok()).flatten() };
    Filters { q: one("q").trim().chars().take(80).collect(), tab, range, from: date("from"), to: date("to") }
}
/// Local midnight (the server's zone, as `new Date("YYYY-MM-DDT00:00:00")` does) as a UTC timestamp.
fn local_midnight(d: NaiveDate) -> NaiveDateTime {
    chrono::Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map(|t| t.naive_utc()).unwrap_or_else(|| d.and_hms_opt(0, 0, 0).unwrap_or_default())
}

type EventRow = (String, NaiveDateTime, String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, String, String);

async fn query_audit(db: &sqlx::PgPool, f: &Filters, take: i64) -> Result<Vec<EventRow>, ApiError> {
    let cat = TABS.iter().find(|t| t.0 == f.tab).and_then(|t| t.1);
    let (from, to) = if f.range == "custom" {
        (f.from.map(local_midnight), f.to.map(|d| local_midnight(d) + Duration::days(1)))
    } else {
        (Some(util::now() - Duration::days(f.range.parse::<i64>().unwrap_or(7))), None)
    };
    let q = (!f.q.is_empty()).then(|| f.q.clone());
    let qa = q.as_ref().map(|q| q.to_uppercase().split_whitespace().collect::<Vec<_>>().join("_"));
    Ok(sqlx::query_as(
        r#"select id, "createdAt", action, category, "actorId", "actorName", "targetId", "targetLabel", detail, ip, "userAgent", hash, "prevHash"
           from "SecurityEvent"
           where ($1::text is null or category = $1)
             and ($2::timestamp is null or "createdAt" >= $2)
             and ($3::timestamp is null or "createdAt" < $3)
             and ($4::text is null or strpos("actorName", $4) > 0 or strpos("targetLabel", $4) > 0 or strpos(detail, $4) > 0 or strpos(action, $5) > 0)
           order by "createdAt" desc, id desc limit $6"#,
    )
    .bind(cat).bind(from).bind(to).bind(&q).bind(&qa).bind(take)
    .fetch_all(db).await?)
}

/// verifyAuditChain(): the id of the first row whose hash doesn't match, or None.
async fn verify_chain(db: &sqlx::PgPool) -> Result<Option<String>, ApiError> {
    use sha2::{Digest, Sha256};
    let rows: Vec<(String, NaiveDateTime, String, Option<String>, Option<String>, Option<String>, Option<String>, String, String)> = sqlx::query_as(
        r#"select id, "createdAt", action, "actorId", "targetId", detail, ip, "prevHash", hash from "SecurityEvent" order by "createdAt" asc, id asc"#,
    )
    .fetch_all(db).await?;
    let mut prev = "0".repeat(64);
    for r in rows {
        let line = [prev.as_str(), &r.2, r.3.as_deref().unwrap_or(""), r.4.as_deref().unwrap_or(""), r.5.as_deref().unwrap_or(""), r.6.as_deref().unwrap_or(""), &iso(r.1)].join("|");
        let h: String = Sha256::digest(line.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        if r.7 != prev || r.8 != h { return Ok(Some(r.0)); }
        prev = r.8;
    }
    Ok(None)
}

fn device_of(ua: Option<&str>) -> Option<&'static str> {
    let ua = ua?;
    let has = |s: &str| ua.contains(s);
    let lower = ua.to_lowercase();
    if ["omnexiar", "electron", "cfnetwork", "darwin"].iter().any(|s| lower.contains(s)) && !lower.contains("mozilla") { return Some("Mac app"); }
    if has("Edg/") { return Some("Edge"); }
    if has("Firefox/") { return Some("Firefox"); }
    if has("Chrome/") { return Some("Chrome"); }
    if has("Safari/") { return Some("Safari"); }
    if ["curl", "node", "undici"].iter().any(|s| lower.contains(s)) { return Some("Script"); }
    Some("Browser")
}
fn label_of(action: &str) -> &str { AUDIT_LABELS.iter().find(|a| a.0 == action).map(|a| a.2).unwrap_or(action) }

/// describe(): one sentence for the WHAT column.
fn describe(action: &str, target: Option<&str>, detail: Option<&str>) -> String {
    let t = target.unwrap_or("");
    let tu = target.unwrap_or("unknown");
    let d = |pre: &str| detail.map(|d| format!("{pre}{d}")).unwrap_or_default();
    match action {
        "SIGN_IN" => format!("Signed in{}", d(" · ")),
        "SIGN_IN_FAILED" => format!("Failed sign-in for {tu}{}", d(" · ")),
        "SIGN_IN_LOCKED" => format!("Sign-in locked for {tu}{}", d(" · ")),
        "ROLE_CHANGED" => format!("Changed {t}’s role{}", d(": ")),
        "RATE_CHANGED" => format!("Changed {t}’s hourly rate{}", d(" to ")),
        "USER_DEACTIVATED" => format!("Deactivated {t}"),
        "USER_REACTIVATED" => format!("Reactivated {t}"),
        "INVITE_SENT" => format!("Invited {t}{}", d(" ")),
        "INVITE_REVOKED" => format!("Revoked the invitation for {t}"),
        "MANAGER_CHANGED" => format!("{t} {}", detail.unwrap_or("manager changed")),
        "PERIOD_CLOSED" => format!("Closed pay period {t}"),
        "PAYROLL_EXPORTED" => format!("Exported {t}{}", detail.map(|d| format!(" ({d})")).unwrap_or_default()),
        "MODULE_TOGGLED" => format!("{t} {}", detail.unwrap_or("switched")),
        "PASSWORD_RESET" => format!("Reset their password{}", d(" · ")),
        "PASSWORD_RESET_REQUESTED" => format!("Password reset requested for {t}"),
        "MFA_RESET" => format!("Reset two-factor for {t}"),
        _ => {
            let mut parts = vec![label_of(action).to_string()];
            if let Some(t) = target.filter(|t| !t.is_empty() && *t != "Company" && *t != "Timesheet approval") { parts.push(t.into()); }
            if let Some(d) = detail.filter(|d| !d.is_empty()) { parts.push(d.into()); }
            parts.join(" · ")
        }
    }
}

pub async fn audit_page(State(state): State<Shared>, me: Me, Query(sp): Query<HashMap<String, String>>) -> ApiResult<Value> {
    owner(&me)?;
    let f = parse_filters(&sp);
    let rows = query_audit(&state.db, &f, LIMIT + 1).await?;
    let broken = verify_chain(&state.db).await?;
    let (_, tz, _) = company(&state.db).await?;
    let zone: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::Europe::London);
    let ids: Vec<String> = rows.iter().filter_map(|r| r.4.clone()).collect();
    let colors: Vec<(String, String)> = sqlx::query_as(r#"select id, "avatarColor" from "User" where id = any($1)"#).bind(&ids).fetch_all(&state.db).await?;
    let day = |t: NaiveDateTime| zone.from_utc_datetime(&t).date_naive();
    let now = util::now();
    let (today, yesterday) = (day(now), day(now - Duration::days(1)));
    let when = |t: NaiveDateTime| {
        let l = zone.from_utc_datetime(&t);
        let hm = l.format("%H:%M").to_string();
        let k = l.date_naive();
        if k == today { format!("Today {hm}") } else if k == yesterday { format!("Yesterday {hm}") } else { format!("{} {hm}", l.format("%-d %b")) }
    };
    let events: Vec<Value> = rows.iter().take(LIMIT as usize).map(|r| {
        let alert = ALERTS.contains(&r.2.as_str());
        let dev = if alert && r.2 == "SIGN_IN_LOCKED" { Some("blocked") } else { device_of(r.10.as_deref()) };
        let ipdev = [Some(r.9.clone().unwrap_or_else(|| "—".into())), dev.map(String::from)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        json!({
            "id": r.0, "at": iso(r.1), "when": when(r.1), "actorName": r.5, "color": r.4.as_ref().and_then(|id| colors.iter().find(|c| &c.0 == id)).map(|c| c.1.clone()).unwrap_or_else(|| "#6AA8F8".into()),
            "what": describe(&r.2, r.7.as_deref(), r.8.as_deref()), "category": r.3, "alert": alert, "ipDevice": ipdev,
        })
    }).collect();
    Ok(Json(json!({
        "events": events, "more": rows.len() as i64 > LIMIT, "broken": broken.is_some(),
        "filters": { "q": f.q, "cat": f.tab, "range": f.range, "from": f.from.map(|d| d.to_string()).unwrap_or_default(), "to": f.to.map(|d| d.to_string()).unwrap_or_default() },
    })))
}

/// GET /api/audit/export: the filtered log as CSV (max 50,000 rows), formula-injection safe. The export itself is audited.
pub async fn audit_export(State(state): State<Shared>, me: Me, Query(sp): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can export the audit log")); }
    let f = parse_filters(&sp);
    let rows = query_audit(&state.db, &f, 50_000).await?;
    let csv = |s: &str| {
        let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
        format!("\"{}\"", safe.replace('"', "\"\""))
    };
    let header = ["Time (UTC)", "Action", "Category", "Who", "Target", "Detail", "IP", "User agent", "Hash", "Previous hash"];
    let mut lines = vec![header.iter().map(|h| csv(h)).collect::<Vec<_>>().join(",")];
    for r in &rows {
        let cells = [iso(r.1), label_of(&r.2).to_string(), r.3.clone(), r.5.clone().unwrap_or_else(|| "Unknown".into()), r.7.clone().unwrap_or_default(),
            r.8.clone().unwrap_or_default(), r.9.clone().unwrap_or_default(), r.10.clone().unwrap_or_default(), r.11.clone(), r.12.clone()];
        lines.push(cells.iter().map(|c| csv(c)).collect::<Vec<_>>().join(","));
    }
    audit(&state.db, "AUDIT_EXPORTED", &me, Some(("", "Audit log")), Some(&format!("CSV, {} events", rows.len()))).await;
    let name = format!("attachment; filename=\"audit-log-{}.csv\"", util::now().format("%Y-%m-%d"));
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, name), (header::CACHE_CONTROL, "no-store".to_string())], lines.join("\r\n")).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_parse() {
        assert!(parse_rules(&json!({ "approver": "ADMIN" }), true).is_ok());
        assert!(parse_rules(&json!({ "approver": "X" }), true).is_err());
        assert!(parse_rules(&json!({ "multipliers": { "daily": 1.555 } }), true).is_err());
        assert!(parse_rules(&json!({ "multipliers": { "daily": 6 } }), true).is_err());
        assert!(parse_rules(&json!({ "extra": 1 }), true).is_err());
        assert_eq!(parse_rules(&json!({ "noManagerFallback": "ANY_MANAGER" }), true).unwrap()["noManagerFallback"], "ADMINS");
    }
    #[test]
    fn time_rules_parse() {
        let d = parse_time_rules(&json!({}), true).unwrap();
        assert_eq!(d.len(), 24);
        assert_eq!(d["weeklyGoalH"], json!(40));
        assert!(parse_time_rules(&json!({ "flagAfterH": 30 }), true).is_none());
        assert!(parse_time_rules(&json!({ "nope": true }), true).is_none());
        assert_eq!(parse_time_rules(&json!({ "weeklyGoalH": 37.5 }), true).unwrap()["weeklyGoalH"], json!(37.5));
        assert_eq!(js_num(&json!(37.5)), "37.5");
        assert_eq!(js_num(&json!(2.0)), "2");
    }
    #[test]
    fn describing() {
        assert_eq!(describe("MODULE_TOGGLED", Some("Notes"), Some("switched off for everyone")), "Notes switched off for everyone");
        assert_eq!(describe("APPROVAL_RULES_CHANGED", Some("Timesheet approval"), Some("x")), "Approval rules changed · x");
        assert_eq!(smtp_env_key("fintechden.com"), "SMTP_URL_FINTECHDEN_COM");
        assert_eq!(device_of(Some("Mozilla/5.0 Chrome/120 Safari/537")), Some("Chrome"));
    }
}

pub(crate) const AUDIT_LABELS: [(&str, &str, &str); 101] = [
    ("SIGN_IN", "SECURITY", "Signed in"),
    ("SIGN_IN_FAILED", "SECURITY", "Failed sign-in"),
    ("SIGN_IN_LOCKED", "SECURITY", "Sign-in locked"),
    ("SIGN_OUT_EVERYWHERE", "SECURITY", "Signed out everywhere"),
    ("PASSWORD_CHANGED", "SECURITY", "Password changed"),
    ("PASSWORD_RESET_REQUESTED", "SECURITY", "Password reset requested"),
    ("PASSWORD_RESET", "SECURITY", "Password reset"),
    ("MFA_ENABLED", "SECURITY", "Two-factor turned on"),
    ("MFA_DISABLED", "SECURITY", "Two-factor turned off"),
    ("MFA_RESET", "SECURITY", "Two-factor reset by owner"),
    ("ROLE_CHANGED", "PEOPLE", "Role changed"),
    ("WORKSPACE_DATA_WIPED", "SECURITY", "Workspace data deleted"),
    ("USER_DEACTIVATED", "PEOPLE", "Deactivated"),
    ("USER_REACTIVATED", "PEOPLE", "Reactivated"),
    ("INVITE_SENT", "PEOPLE", "Invited"),
    ("INVITE_REVOKED", "PEOPLE", "Invite revoked"),
    ("MANAGER_CHANGED", "PEOPLE", "Manager changed"),
    ("TITLE_CHANGED", "PEOPLE", "Job title changed"),
    ("RATE_CHANGED", "MONEY", "Hourly rate changed"),
    ("PERIOD_CLOSED", "MONEY", "Pay period closed"),
    ("SETTINGS_CHANGED", "SETTINGS", "Settings changed"),
    ("INTEGRATION_KEY_SET", "SETTINGS", "Integration key set"),
    ("INTEGRATION_KEY_REMOVED", "SETTINGS", "Integration key removed"),
    ("MODULE_TOGGLED", "SETTINGS", "Module switched"),
    ("APPROVAL_RULES_CHANGED", "SETTINGS", "Approval rules changed"),
    ("COMPANY_CHANGED", "SETTINGS", "Company settings changed"),
    ("NOTIFICATIONS_DEFAULTS", "SETTINGS", "Notification settings changed"),
    ("TRADING_NAME_CREATED", "SETTINGS", "Trading name added"),
    ("TRADING_NAME_CHANGED", "SETTINGS", "Trading name changed"),
    ("TRADING_NAME_REMOVED", "SETTINGS", "Trading name removed"),
    ("CLIENT_TRADING_NAME_CHANGED", "SETTINGS", "Client trading name changed"),
    ("PAYROLL_EXPORTED", "MONEY", "Payroll exported"),
    ("INVOICE_CREATED", "MONEY", "Invoice created"),
    ("INVOICE_UPDATED", "MONEY", "Invoice updated"),
    ("INVOICE_SENT", "MONEY", "Invoice marked sent"),
    ("INVOICE_PAID", "MONEY", "Invoice marked paid"),
    ("INVOICE_UNPAID", "MONEY", "Invoice payment undone"),
    ("INVOICE_DISCARDED", "MONEY", "Draft invoice discarded"),
    ("INVOICE_EMAILED", "MONEY", "Invoice emailed to client"),
    ("INVOICE_SEND_FAILED", "MONEY", "Invoice email failed"),
    ("INVOICE_REMINDER_SENT", "MONEY", "Invoice reminder sent"),
    ("INVOICE_PAYMENT_RECORDED", "MONEY", "Invoice payment recorded"),
    ("INVOICE_PAYMENT_REMOVED", "MONEY", "Invoice payment removed"),
    ("INVOICE_VOIDED", "MONEY", "Invoice voided"),
    ("CREDIT_NOTE_ISSUED", "MONEY", "Credit note issued"),
    ("INVOICES_EXPORTED", "MONEY", "Invoices exported"),
    ("CLIENT_CHANGED", "MONEY", "Client changed"),
    ("CLIENT_DELETED", "MONEY", "Client deleted"),
    ("CONTRACT_DELETED", "CONTRACTS", "Contract deleted"),
    ("CLIENT_RATE_CHANGED", "MONEY", "Client rate changed"),
    ("BUDGET_SET", "MONEY", "Budget set"),
    ("BUDGET_CHANGED", "MONEY", "Budget changed"),
    ("AUDIT_EXPORTED", "SECURITY", "Audit log exported"),
    ("CLIENT_ORG_CREATED", "PEOPLE", "Client added"),
    ("CLIENT_SHARING_CHANGED", "PEOPLE", "Client sharing changed"),
    ("CLIENT_ACCESS_CHANGED", "SECURITY", "Client portal access changed"),
    ("CLIENT_FINANCE_LINKED", "SECURITY", "Client invoices linked"),
    ("DELIVERABLE_APPROVED", "APPROVALS", "Deliverable approved by client"),
    ("TIMESHEET_SELF_APPROVED", "APPROVALS", "Owner timesheet approved (no approval needed)"),
    ("TIMEOFF_APPROVED", "APPROVALS", "Time off approved"),
    ("TIMEOFF_SELF_APPROVED", "APPROVALS", "Owner time off booked (only owner, no approval needed)"),
    ("TIMEOFF_DECLINED", "APPROVALS", "Time off declined"),
    ("DELIVERABLE_CHANGES_REQUESTED", "APPROVALS", "Client requested changes"),
    ("WISE_PAYMENT_MATCHED", "MONEY", "Wise payment matched to invoice"),
    ("WISE_PAYMENT_UNMATCHED", "MONEY", "Wise payment needs checking"),
    ("WISE_PAYMENT_ASSIGNED", "MONEY", "Wise payment assigned to invoice"),
    ("WISE_PAYMENT_DISMISSED", "MONEY", "Wise payment dismissed"),
    ("WISE_MATCHING_ON", "SETTINGS", "Wise payment matching turned on"),
    ("WISE_TRANSFER_WEBHOOK_ON", "SETTINGS", "Wise payout updates turned on"),
    ("SUBCONTRACTOR_ADDED", "PEOPLE", "Contractor added"),
    ("SUBCONTRACTOR_CHANGED", "PEOPLE", "Contractor changed"),
    ("SUBCONTRACTOR_ENDED", "PEOPLE", "Contractor ended"),
    ("SUBCONTRACTOR_DELETED", "PEOPLE", "Contractor deleted"),
    ("SUBCONTRACTOR_SETUP", "MONEY", "Contractor set up from contract"),
    ("SUBCONTRACTOR_BANK_SET", "MONEY", "Contractor bank details saved in Wise"),
    ("BILL_SUBMITTED", "MONEY", "Contractor invoice submitted"),
    ("BILL_APPROVED", "MONEY", "Contractor invoice approved"),
    ("BILL_REJECTED", "MONEY", "Contractor invoice sent back"),
    ("BILL_PAYMENT_RECORDED", "MONEY", "Contractor payment recorded"),
    ("BILL_PAID", "MONEY", "Contractor invoice paid"),
    ("BILL_WISE_TRANSFER", "MONEY", "Wise transfer created for contractor"),
    ("BILL_WISE_FAILED", "MONEY", "Wise payment to contractor failed"),
    ("STAFF_BANK_SET", "MONEY", "Bank details for pay saved in Wise"),
    ("PAYROLL_PAYMENT_RECORDED", "MONEY", "Pay payment recorded"),
    ("PAYROLL_PAID", "MONEY", "Pay paid in full"),
    ("PAYROLL_WISE_TRANSFER", "MONEY", "Wise transfer created for pay"),
    ("PAYROLL_WISE_FAILED", "MONEY", "Wise payment of pay failed"),
    ("EXPENSE_SUBMITTED", "MONEY", "Expense claim submitted"),
    ("EXPENSE_APPROVED", "MONEY", "Expense claim approved"),
    ("EXPENSE_REJECTED", "MONEY", "Expense claim sent back"),
    ("EXPENSE_PAYMENT_RECORDED", "MONEY", "Expense payment recorded"),
    ("EXPENSE_PAID", "MONEY", "Expense claim paid"),
    ("EXPENSE_WISE_TRANSFER", "MONEY", "Wise transfer created for expense claim"),
    ("EXPENSE_WISE_FAILED", "MONEY", "Wise payment of expense claim failed"),
    ("ASSISTANT_ACTION", "AI", "Assistant change confirmed"),
    ("ASSISTANT_ACTION_FAILED", "AI", "Assistant change failed"),
    ("MCP_SWITCHED", "AI", "MCP server switched"),
    ("MCP_TOKEN_CREATED", "AI", "MCP token created"),
    ("MCP_TOKEN_REVOKED", "AI", "MCP token revoked"),
    ("MCP_TOOL_CALLED", "AI", "MCP tool called"),
    ("MCP_TOOL_DENIED", "AI", "MCP tool refused"),
];
