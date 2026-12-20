//! Settings → Account & security and Notifications (src/app/(app)/settings/page.tsx, notifications/page.tsx;
//! lib/actions/profile.ts, settings.ts, auth.ts changePassword / logoutEverywhere), plus the helpers the other settings
//! modules share: the owner check, rate limits, WorkspaceSetting reads and writes, and the audit log categories.
//! Every handler re-checks the signed-in person; nobody can change anyone else's account here.
use crate::{auth::Me, shared, util, ApiError, ApiResult, Shared};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::CookieJar;
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};

// ───────────── Shared helpers ─────────────

pub(crate) fn iso(d: NaiveDateTime) -> String { d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
pub(crate) fn iso_opt(d: Option<NaiveDateTime>) -> Value { d.map(|d| json!(iso(d))).unwrap_or(Value::Null) }
pub(crate) fn ok(msg: &str) -> ApiResult<Value> { Ok(Json(json!({ "ok": msg }))) }

/// requireAdmin(): owners only.
pub(crate) fn owner(me: &Me) -> Result<(), ApiError> {
    if me.role == "ADMIN" { Ok(()) } else { Err(ApiError::forbidden("Only owners can do this")) }
}

/// RateLimitError's wording ("Too many attempts. Try again in 40 seconds.").
pub(crate) fn throttle(key: &str, max: usize, window_sec: i64) -> Result<(), ApiError> {
    util::hit(key, max, window_sec).map_err(|s| {
        let wait = if s < 90 { format!("{s} seconds") } else { format!("{} minutes", (s + 59) / 60) };
        ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many attempts. Try again in {wait}."))
    })
}

pub(crate) async fn read_setting(db: &sqlx::PgPool, key: &str) -> Result<Option<Value>, ApiError> {
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = $1"#).bind(key).fetch_optional(db).await?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
}
/// writeSetting(): the JSON value under `key`, with who changed it.
pub(crate) async fn write_setting(db: &sqlx::PgPool, key: &str, value: &Value, by: &str) -> Result<(), ApiError> {
    sqlx::query(
        r#"insert into "WorkspaceSetting" (key, value, "updatedAt", "updatedById") values ($1, $2, $3, $4)
           on conflict (key) do update set value = excluded.value, "updatedAt" = excluded."updatedAt", "updatedById" = excluded."updatedById""#,
    )
    .bind(key).bind(value.to_string()).bind(util::now()).bind(by)
    .execute(db).await?;
    Ok(())
}

/// AUDIT_ACTIONS categories for the events the settings pages write.
pub(crate) fn category(action: &str) -> &'static str {
    match action {
        "SIGN_OUT_EVERYWHERE" | "PASSWORD_CHANGED" | "AUDIT_EXPORTED" | "MFA_ENABLED" | "MFA_DISABLED" => "SECURITY",
        a if a.starts_with("MCP_") => "AI",
        _ => "SETTINGS",
    }
}
pub(crate) async fn audit(db: &sqlx::PgPool, action: &str, me: &Me, target: Option<(&str, &str)>, detail: Option<&str>) {
    shared::audit(db, action, category(action), Some((&me.id, &me.name)), target, detail).await;
}

/// The company row (getCompany()).
pub(crate) async fn company(db: &sqlx::PgPool) -> Result<(String, String, String), ApiError> {
    let row: Option<(String, String, String)> = sqlx::query_as(r#"select name, timezone, currency from "Company" where id = 'company'"#).fetch_optional(db).await?;
    Ok(row.unwrap_or_else(|| ("ROMBI PIXEL LTD.".into(), "Europe/London".into(), "GBP".into())))
}

/// canonicalZone(): a real IANA zone name, else None.
pub(crate) fn canonical_zone(z: &str) -> Option<String> {
    if z.is_empty() || z.len() > 64 { return None; }
    z.parse::<chrono_tz::Tz>().ok().map(|t| t.name().to_string())
}

/// Password check for actions that need it again (keys, tokens): five wrong tries per 15 minutes per person and kind;
/// a right one clears the count.
pub(crate) async fn check_password(db: &sqlx::PgPool, kind: &str, me: &Me, password: &str) -> Result<(), ApiError> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static FAILS: OnceLock<Mutex<HashMap<String, Vec<i64>>>> = OnceLock::new();
    let key = format!("{kind}:{}", me.id);
    let now = chrono::Utc::now().timestamp();
    {
        let mut m = FAILS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        let v = m.entry(key.clone()).or_default();
        v.retain(|t| now - t < 900);
        if v.len() >= 5 {
            let s = (v[v.len() - 1] + 900 - now).max(1);
            let wait = if s < 90 { format!("{s} seconds") } else { format!("{} minutes", (s + 59) / 60) };
            return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many attempts. Try again in {wait}.")));
        }
    }
    if password.is_empty() { return Err(ApiError::bad("Enter your password.")); }
    let hash: String = sqlx::query_scalar(r#"select "passwordHash" from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
    let pw = password.chars().take(200).collect::<String>();
    let good = tokio::task::spawn_blocking(move || bcrypt::verify(pw, &hash).unwrap_or(false)).await.unwrap_or(false);
    let mut m = FAILS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if good {
        m.remove(&key);
        Ok(())
    } else {
        m.entry(key).or_default().push(now);
        Err(ApiError::bad("That password isn't right."))
    }
}

// ───────────── Settings sidebar ─────────────

/// The sidebar: owners see the Workspace group and the Setup guide; everyone else sees who manages the workspace.
pub async fn nav(State(state): State<Shared>, crate::auth::MeSetup(me, setup_required): crate::auth::MeSetup) -> ApiResult<Value> {
    // While a required two-factor setup is pending, owners see only their own account (settings/layout.tsx).
    let admin = me.role == "ADMIN" && !setup_required;
    let setup = if admin { let (_, done, total) = crate::settings_workspace::setup_steps(&state.db, &me.id).await?; json!({ "done": done, "total": total }) } else { Value::Null };
    let first: Option<String> = if admin { None } else {
        sqlx::query_scalar(r#"select name from "User" where role = 'ADMIN' and active order by "createdAt" asc limit 1"#).fetch_optional(&state.db).await?
    };
    Ok(Json(json!({ "admin": admin, "setup": setup, "adminName": first, "role": me.role })))
}

// ───────────── Account & security ─────────────

/// mfaRequiredFor(): ADMIN, MANAGER and FINANCE unless REQUIRE_2FA_ROLES says otherwise.
pub(crate) fn mfa_required(role: &str) -> bool {
    let raw = std::env::var("REQUIRE_2FA_ROLES").unwrap_or_else(|_| "ADMIN,MANAGER,FINANCE".into());
    raw.split(',').map(|r| r.trim().to_uppercase()).any(|r| !r.is_empty() && r == role)
}

pub async fn account(State(state): State<Shared>, crate::auth::MeSetup(me, setup_required): crate::auth::MeSetup) -> ApiResult<Value> {
    type Row = (String, String, Option<String>, String, Option<String>, Option<String>, Option<NaiveDateTime>, Option<NaiveDateTime>, NaiveDateTime, Option<NaiveDateTime>);
    let (email, name, title, color, avatar, clocks, last, verified, created, totp): Row = sqlx::query_as(
        r#"select email, name, title, "avatarColor", "avatarData", clocks, "lastLoginAt", "emailVerifiedAt", "createdAt", "totpEnabledAt" from "User" where id = $1"#,
    )
    .bind(&me.id).fetch_one(&state.db).await?;
    let recovery: i64 = sqlx::query_scalar(r#"select count(*) from "RecoveryCode" where "userId" = $1 and "usedAt" is null"#).bind(&me.id).fetch_one(&state.db).await?;
    let pw: Option<NaiveDateTime> = sqlx::query_scalar(
        r#"select "createdAt" from "SecurityEvent" where "actorId" = $1 and action in ('PASSWORD_CHANGED', 'PASSWORD_RESET') order by "createdAt" desc limit 1"#,
    )
    .bind(&me.id).fetch_optional(&state.db).await?;
    let (cname, tz, cur) = company(&state.db).await?;
    let clocks: Vec<String> = clocks.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default();
    Ok(Json(json!({
        "email": email, "role": me.role, "name": name, "title": title, "avatarColor": color, "avatarData": avatar, "clocks": clocks,
        "lastLoginAt": iso_opt(last), "emailVerifiedAt": iso_opt(verified), "createdAt": iso(created),
        "totpEnabled": totp.is_some(), "recoveryLeft": recovery, "mfaRequired": mfa_required(&me.role), "mfaSetupRequired": setup_required,
        "passwordChangedAt": iso_opt(pw),
        "company": { "name": cname, "timezone": tz, "currency": cur },
    })))
}

const AVATAR_MAX: usize = 700 * 1024;

/// checkAvatar(): a PNG/JPEG data URL up to 700 KB whose bytes really are a PNG/JPEG.
fn check_avatar(data: &str) -> Result<(), ApiError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if data.len() > AVATAR_MAX { return Err(ApiError::bad("Photo is too large (max 700 KB)")); }
    let bad = || ApiError::bad("Photo must be a PNG or JPEG image");
    let (kind, b64) = if let Some(r) = data.strip_prefix("data:image/png;base64,") { ("png", r) } else if let Some(r) = data.strip_prefix("data:image/jpeg;base64,") { ("jpeg", r) } else { return Err(bad()) };
    let body = b64.trim_end_matches('=');
    if b64.len() - body.len() > 2 || body.is_empty() || !body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/') { return Err(bad()); }
    let head = STANDARD.decode(&b64[..16.min(b64.len()) / 4 * 4]).map_err(|_| bad())?;
    let png = head.starts_with(&[0x89, 0x50, 0x4e, 0x47]);
    let jpg = head.starts_with(&[0xff, 0xd8, 0xff]);
    if (kind == "png" && !png) || (kind == "jpeg" && !jpg) { return Err(bad()); }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileIn {
    name: Option<String>,
    #[serde(default, with = "double")]
    title: Option<Option<String>>,
    #[serde(default, with = "double", rename = "avatarData")]
    avatar_data: Option<Option<String>>,
}
/// Tells "missing" (keep) from null (clear).
mod double {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> { Ok(Some(Option::deserialize(d)?)) }
}

/// updateProfile(): everyone edits their own name, designation and photo. `avatarData: null` removes the photo.
pub async fn profile(State(state): State<Shared>, me: Me, Json(p): Json<ProfileIn>) -> ApiResult<Value> {
    throttle(&format!("profile:{}", me.id), 20, 3600)?;
    let name = p.name.map(|n| n.trim().to_string());
    if let Some(n) = &name {
        if n.chars().count() < 2 { return Err(ApiError::bad("Please enter your full name")); }
        if n.chars().count() > 80 { return Err(ApiError::bad("Too big: expected string to have <=80 characters")); }
    }
    let title = p.title.map(|t| t.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()));
    if title.as_ref().and_then(|t| t.as_ref()).is_some_and(|t| t.chars().count() > 80) { return Err(ApiError::bad("Designation is too long")); }
    if let Some(Some(a)) = &p.avatar_data {
        if a.len() > AVATAR_MAX + 64 { return Err(ApiError::bad("Photo is too large (max 700 KB)")); }
        if !a.is_empty() { check_avatar(a)?; }
    }
    let mut tx = state.db.begin().await?;
    if let Some(n) = &name { sqlx::query(r#"update "User" set name = $2 where id = $1"#).bind(&me.id).bind(n).execute(&mut *tx).await?; }
    if let Some(t) = &title { sqlx::query(r#"update "User" set title = $2 where id = $1"#).bind(&me.id).bind(t).execute(&mut *tx).await?; }
    if let Some(a) = &p.avatar_data {
        let a = a.clone().filter(|a| !a.is_empty());
        let version = a.as_ref().map(|_| radix36(chrono::Utc::now().timestamp_millis() as u64));
        sqlx::query(r#"update "User" set "avatarData" = $2, "avatarVersion" = $3 where id = $1"#).bind(&me.id).bind(&a).bind(version).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if p.avatar_data.is_some() { crate::avatars::forget_photos(); }
    ok("Profile saved.")
}
fn radix36(mut n: u64) -> String {
    const A: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut s = vec![];
    while n > 0 { s.push(A[(n % 36) as usize]); n /= 36; }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

#[derive(Deserialize)]
pub struct ClocksIn { zones: Vec<String> }

/// setClocks(): up to 3 extra header clocks, only for this person; the company zone is always first.
pub async fn clocks(State(state): State<Shared>, me: Me, Json(b): Json<ClocksIn>) -> ApiResult<Value> {
    if b.zones.len() > 3 { return Err(ApiError::bad("You can add up to 3 clocks")); }
    let (_, tz, _) = company(&state.db).await?;
    let mut out: Vec<String> = vec![];
    for raw in &b.zones {
        let Some(z) = canonical_zone(raw) else { return Err(ApiError::bad(format!("Unknown time zone: {}", raw.chars().take(64).collect::<String>()))) };
        if z == tz { return Err(ApiError::bad("The company time zone is already shown")); }
        if out.contains(&z) { return Err(ApiError::bad("Each clock must be a different time zone")); }
        out.push(z);
    }
    let v = (!out.is_empty()).then(|| json!(out).to_string());
    sqlx::query(r#"update "User" set clocks = $2 where id = $1"#).bind(&me.id).bind(v).execute(&state.db).await?;
    ok("Clocks saved.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanyIn { name: String, timezone: String, currency: String }

/// saveCompany(): owners only — company name, timezone (the header's first clock) and payroll currency.
pub async fn save_company(State(state): State<Shared>, me: Me, Json(b): Json<CompanyIn>) -> ApiResult<Value> {
    owner(&me)?;
    let name = b.name.trim().to_string();
    if name.is_empty() { return Err(ApiError::bad("Company name is required")); }
    if name.chars().count() > 120 { return Err(ApiError::bad("Too big: expected string to have <=120 characters")); }
    let tz = canonical_zone(&b.timezone).ok_or_else(|| ApiError::bad("Unknown time zone"))?;
    let cur = b.currency.trim().to_uppercase();
    if cur.len() != 3 || !cur.bytes().all(|c| c.is_ascii_uppercase()) { return Err(ApiError::bad("Unknown currency code")); }
    let (bn, btz, bcur) = company(&state.db).await?;
    sqlx::query(
        r#"insert into "Company" (id, name, timezone, currency) values ('company', $1, $2, $3)
           on conflict (id) do update set name = excluded.name, timezone = excluded.timezone, currency = excluded.currency"#,
    )
    .bind(&name).bind(&tz).bind(&cur).execute(&state.db).await?;
    let mut changes = vec![];
    if bn != name { changes.push(format!("name “{name}”")); }
    if btz != tz { changes.push(format!("timezone {btz} → {tz}")); }
    if bcur != cur { changes.push(format!("currency {bcur} → {cur}")); }
    if !changes.is_empty() { audit(&state.db, "COMPANY_CHANGED", &me, Some(("", "Company")), Some(&changes.join(" · "))).await; }
    ok("Company settings saved.")
}

#[derive(Deserialize)]
pub struct PasswordIn { current: String, next: String }

/// PasswordSchema: 10+ characters, at most 72 bytes, letters plus a number or symbol.
pub(crate) fn password_problem(p: &str) -> Option<&'static str> {
    if p.chars().count() < 10 { return Some("Password must be at least 10 characters"); }
    if p.len() > 72 { return Some("Password is too long (bcrypt uses the first 72 bytes)"); }
    if !(p.chars().any(|c| c.is_ascii_alphabetic()) && p.chars().any(|c| !c.is_ascii_alphabetic())) { return Some("Use letters plus at least one number or symbol"); }
    None
}

/// changePassword(): checks the current password, signs every other device out and re-issues this session.
/// Emails a security alert (mail_alerts.rs).
pub async fn change_password(State(state): State<Shared>, crate::auth::MeSetup(me, _): crate::auth::MeSetup, jar: CookieJar, Json(b): Json<PasswordIn>) -> Result<Response, ApiError> {
    throttle(&format!("pwchange:{}", me.id), 5, 900)?;
    if let Some(p) = password_problem(&b.next) { return Err(ApiError::bad(p)); }
    let hash: String = sqlx::query_scalar(r#"select "passwordHash" from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    let current = b.current.chars().take(200).collect::<String>();
    let good = tokio::task::spawn_blocking(move || bcrypt::verify(current, &hash).unwrap_or(false)).await.unwrap_or(false);
    if !good { return Err(ApiError::bad("Current password is incorrect.")); }
    let next = b.next.clone();
    let new_hash = tokio::task::spawn_blocking(move || bcrypt::hash(next, 12)).await.map_err(|_| ApiError::bad("Something went wrong"))?.map_err(|_| ApiError::bad("Something went wrong"))?;
    let version: i32 = sqlx::query_scalar(r#"update "User" set "passwordHash" = $2, "sessionVersion" = "sessionVersion" + 1 where id = $1 returning "sessionVersion""#)
        .bind(&me.id).bind(&new_hash).fetch_one(&state.db).await?;
    let jar = crate::auth::issue_session(&state, jar, &me.id, version);
    audit(&state.db, "PASSWORD_CHANGED", &me, Some((&me.id, &me.name)), None).await;
    // The alert email is best effort: a mail outage must not turn a finished change into an error.
    let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    crate::mail_alerts::password_changed(&state.db, email, me.role == "CLIENT");
    Ok((jar, Json(json!({ "ok": "Password changed. Other devices have been signed out." }))).into_response())
}

/// logoutEverywhere(): every session ends, this one included.
pub async fn sign_out_everywhere(State(state): State<Shared>, crate::auth::MeSetup(me, _): crate::auth::MeSetup, jar: CookieJar) -> Result<Response, ApiError> {
    sqlx::query(r#"update "User" set "sessionVersion" = "sessionVersion" + 1 where id = $1"#).bind(&me.id).execute(&state.db).await?;
    sqlx::query(r#"delete from "DevicePushToken" where "userId" = $1"#).bind(&me.id).execute(&state.db).await.ok();
    audit(&state.db, "SIGN_OUT_EVERYWHERE", &me, Some((&me.id, &me.name)), None).await;
    let jar = crate::auth::clear_session(&state, jar);
    Ok((jar, Json(json!({ "ok": true }))).into_response())
}

// ───────────── Notifications (lib/notify-prefs.ts) ─────────────

/// key, group, label, in-app default, email default, managers only, email locked.
pub(crate) const PREFS: [(&str, &str, &str, bool, bool, bool, bool); 13] = [
    ("ASSIGNED", "WORK", "Assigned to me", true, true, false, false),
    ("MENTION", "WORK", "Mentions (@you)", true, false, false, false),
    ("COMMENT", "WORK", "Comments on my tasks", true, false, false, false),
    ("DUE", "WORK", "Due tomorrow or overdue", true, true, false, false),
    ("TIMESHEET_DUE", "TIME", "Timesheet due in 2 days", true, true, false, false),
    ("TIMER_LONG", "TIME", "Timer running over 8 hours", true, false, false, false),
    ("TIMESHEET_RESULT", "TIME", "My timesheet approved or sent back", true, true, false, false),
    ("TIMESHEET_SUBMITTED", "APPROVALS", "A timesheet is waiting for me", true, false, true, false),
    ("LEAVE_REQUEST", "APPROVALS", "A leave request is waiting for me", true, true, true, false),
    ("SIGN_REQUEST", "CONTRACTS", "Waiting for my signature", true, true, false, true),
    ("SIGN_RESULT", "CONTRACTS", "Signed or declined by the other side", true, true, false, true),
    ("DM", "CHAT", "Direct messages", true, false, false, false),
    ("CHANNEL_MENTION", "CHAT", "Channel messages: mentions only", true, false, false, false),
];

/// getModules(): saved switches (default on) plus the chat flag on the company row.
pub(crate) async fn modules(db: &sqlx::PgPool) -> Result<serde_json::Map<String, Value>, ApiError> {
    let saved = read_setting(db, "modules").await?.unwrap_or(json!({}));
    let chat: Option<bool> = sqlx::query_scalar(r#"select "chatEnabled" from "Company" where id = 'company'"#).fetch_optional(db).await?;
    let mut out = serde_json::Map::new();
    for k in ["boards", "time", "contracts", "invoicing", "notes"] { out.insert(k.into(), json!(saved[k].as_bool().unwrap_or(true))); }
    out.insert("chat".into(), json!(chat.unwrap_or(true)));
    Ok(out)
}

type SettingsRow = (bool, bool, bool, bool, bool, Option<NaiveDateTime>);

pub async fn notifications(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    let rows: Vec<(String, bool, bool)> = sqlx::query_as(r#"select type, "inApp", email from "NotificationPref" where "userId" = $1"#).bind(&me.id).fetch_all(&state.db).await?;
    let s: Option<SettingsRow> = sqlx::query_as(r#"select "emailOn", "desktopOn", "dailyDigest", "quietHours", "muteWeekends", "pausedUntil" from "NotificationSettings" where "userId" = $1"#)
        .bind(&me.id).fetch_optional(&state.db).await?;
    let mods = modules(&state.db).await?;
    let manager = me.role == "ADMIN" || me.role == "MANAGER";
    let module_of = |g: &str| match g { "WORK" => "boards", "TIME" | "APPROVALS" => "time", "CONTRACTS" => "contracts", _ => "chat" };
    let prefs: Vec<Value> = PREFS.iter()
        .filter(|p| (!p.5 || manager) && mods.get(module_of(p.1)).and_then(|v| v.as_bool()) != Some(false))
        .map(|p| {
            let saved = rows.iter().find(|r| r.0 == p.0);
            json!({ "key": p.0, "group": p.1, "label": p.2, "emailLocked": p.6, "inApp": saved.map(|r| r.1).unwrap_or(p.3), "email": saved.map(|r| r.2).unwrap_or(p.4) })
        })
        .collect();
    let (_, tz, _) = company(&state.db).await?;
    let city = tz.rsplit('/').next().unwrap_or(&tz).replace('_', " ");
    let now = util::now();
    let (e, d, dd, q, w, paused) = s.unwrap_or((true, true, false, false, false, None));
    Ok(Json(json!({
        "email": email, "city": city, "prefs": prefs,
        "settings": { "emailOn": e, "desktopOn": d, "dailyDigest": dd, "quietHours": q, "muteWeekends": w },
        "pausedUntil": paused.filter(|p| *p > now).map(iso),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotifySettingsIn {
    #[serde(rename = "emailOn")] email_on: bool,
    #[serde(rename = "desktopOn")] desktop_on: bool,
    #[serde(rename = "dailyDigest")] daily_digest: bool,
    #[serde(rename = "quietHours")] quiet_hours: bool,
    #[serde(rename = "muteWeekends")] mute_weekends: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefIn { #[serde(rename = "inApp")] in_app: bool, email: bool }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotifyIn { prefs: std::collections::HashMap<String, PrefIn>, settings: NotifySettingsIn }

/// saveNotificationPrefs(): the person's own rows only. Signing emails can't be switched off.
pub async fn save_notifications(State(state): State<Shared>, me: Me, Json(b): Json<NotifyIn>) -> ApiResult<Value> {
    throttle(&format!("notify-prefs:{}", me.id), 30, 60)?;
    for k in b.prefs.keys() {
        if !PREFS.iter().any(|p| p.0 == k) { return Err(ApiError::bad("Invalid input")); }
    }
    let mut tx = state.db.begin().await?;
    for (k, v) in &b.prefs {
        let locked = PREFS.iter().find(|p| p.0 == k).is_some_and(|p| p.6);
        sqlx::query(
            r#"insert into "NotificationPref" ("userId", type, "inApp", email) values ($1, $2, $3, $4)
               on conflict ("userId", type) do update set "inApp" = excluded."inApp", email = excluded.email"#,
        )
        .bind(&me.id).bind(k).bind(v.in_app).bind(locked || v.email).execute(&mut *tx).await?;
    }
    let s = &b.settings;
    sqlx::query(
        r#"insert into "NotificationSettings" ("userId", "emailOn", "desktopOn", "dailyDigest", "quietHours", "muteWeekends") values ($1, $2, $3, $4, $5, $6)
           on conflict ("userId") do update set "emailOn" = excluded."emailOn", "desktopOn" = excluded."desktopOn", "dailyDigest" = excluded."dailyDigest",
           "quietHours" = excluded."quietHours", "muteWeekends" = excluded."muteWeekends""#,
    )
    .bind(&me.id).bind(s.email_on).bind(s.desktop_on).bind(s.daily_digest).bind(s.quiet_hours).bind(s.mute_weekends)
    .execute(&mut *tx).await?;
    tx.commit().await?;
    ok("Notification settings saved.")
}

#[derive(Deserialize)]
pub struct PauseIn { minutes: i64 }

/// pauseNotifications(): pause for an hour, or resume (0). Urgent items still get through.
pub async fn pause(State(state): State<Shared>, me: Me, Json(b): Json<PauseIn>) -> ApiResult<Value> {
    throttle(&format!("notify-prefs:{}", me.id), 30, 60)?;
    if b.minutes != 0 && b.minutes != 60 { return Err(ApiError::bad("Invalid input")); }
    let until = (b.minutes > 0).then(|| util::now() + chrono::Duration::minutes(b.minutes));
    sqlx::query(
        r#"insert into "NotificationSettings" ("userId", "pausedUntil") values ($1, $2)
           on conflict ("userId") do update set "pausedUntil" = excluded."pausedUntil""#,
    )
    .bind(&me.id).bind(until).execute(&state.db).await?;
    Ok(Json(json!({ "ok": if until.is_some() { "Notifications paused for 1 hour." } else { "Notifications resumed." }, "pausedUntil": iso_opt(until) })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passwords() {
        assert!(password_problem("short1").is_some());
        assert!(password_problem("onlyletterslong").is_some());
        assert!(password_problem("letters-and-1").is_none());
    }
    #[test]
    fn avatars() {
        assert!(check_avatar("data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==").is_ok());
        assert!(check_avatar("data:image/jpeg;base64,iVBORw0KGgoAAAANSUhEUg==").is_err());
        assert!(check_avatar("data:image/gif;base64,R0lGOD").is_err());
    }
    #[test]
    fn zones() {
        assert_eq!(canonical_zone("Europe/London").as_deref(), Some("Europe/London"));
        assert!(canonical_zone("Mars/Base").is_none());
    }
}
