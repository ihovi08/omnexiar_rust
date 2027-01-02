//! A client's own account page (src/app/(app)/account/page.tsx, lib/actions/client-account.ts): password, signing out
//! everywhere and the one email switch. Every action is for the signed-in portal user's own row only (ClientMe).
//! Also the small sign-in endpoints around it: /api/auth/expired (clears a session that no longer belongs to a usable
//! account, then opens sign-in) and the code-step ticket check and cancel behind /login/2fa.
use crate::auth::{self, ClientMe};
use crate::settings_account::{iso_opt, password_problem, throttle};
use crate::{shared, ApiError, ApiResult, Shared};
use axum::{
    extract::State,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::CookieJar;
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};

/// GET /api/account — the client account page. Staff get `{ "redirect": "/settings" }` (they use Settings).
pub async fn page(State(state): State<Shared>, client: Result<ClientMe, ApiError>, headers: axum::http::HeaderMap) -> Result<Json<Value>, ApiError> {
    let me = match client {
        Ok(c) => c,
        Err(e) => {
            if auth::optional_me(&headers, &state).await.is_some() { return Ok(Json(json!({ "redirect": "/settings" }))); }
            return Err(e);
        }
    };
    let pw: Option<NaiveDateTime> = sqlx::query_scalar(
        r#"select "createdAt" from "SecurityEvent" where "actorId" = $1 and action in ('PASSWORD_CHANGED', 'PASSWORD_RESET') order by "createdAt" desc limit 1"#,
    ).bind(&me.id).fetch_optional(&state.db).await?;
    let email_on: Option<bool> = sqlx::query_scalar(r#"select "emailOn" from "NotificationSettings" where "userId" = $1"#).bind(&me.id).fetch_optional(&state.db).await?;
    Ok(Json(json!({ "email": me.email, "orgName": me.org_name, "passwordChangedAt": iso_opt(pw), "emailOn": email_on.unwrap_or(true) })))
}

#[derive(Deserialize)]
pub struct PasswordIn { current: String, next: String }

/// changeClientPassword(): the current password, then every other device is signed out and this session re-issued.
pub async fn change_password(State(state): State<Shared>, me: ClientMe, jar: CookieJar, Json(b): Json<PasswordIn>) -> Result<Response, ApiError> {
    throttle(&format!("pwchange:{}", me.id), 5, 900)?;
    if let Some(p) = password_problem(&b.next) { return Err(ApiError::bad(p)); }
    let hash: String = sqlx::query_scalar(r#"select "passwordHash" from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    let current: String = b.current.chars().take(200).collect();
    let good = tokio::task::spawn_blocking(move || bcrypt::verify(current, &hash).unwrap_or(false)).await.unwrap_or(false);
    if !good { return Err(ApiError::bad("Current password is incorrect.")); }
    let next = b.next.clone();
    let new_hash = tokio::task::spawn_blocking(move || bcrypt::hash(next, 12)).await
        .map_err(|_| ApiError::bad("Something went wrong"))?.map_err(|_| ApiError::bad("Something went wrong"))?;
    let version: i32 = sqlx::query_scalar(r#"update "User" set "passwordHash" = $2, "sessionVersion" = "sessionVersion" + 1 where id = $1 returning "sessionVersion""#)
        .bind(&me.id).bind(&new_hash).fetch_one(&state.db).await?;
    let jar = auth::start_session(&state, jar, &me.id, version, false);
    shared::audit(&state.db, "PASSWORD_CHANGED", "SECURITY", Some((&me.id, &me.name)), Some((&me.id, &me.name)), None).await;
    // Security alert, best effort (client wording).
    if let Some(to) = crate::mail_alerts::email_of(&state.db, &me.id).await { crate::mail_alerts::password_changed(&state.db, to, true); }
    Ok((jar, Json(json!({ "ok": "Password changed. Other devices have been signed out." }))).into_response())
}

/// clientSignOutEverywhere(): every session of this person ends, this one included.
pub async fn sign_out_everywhere(State(state): State<Shared>, me: ClientMe, jar: CookieJar) -> Result<Response, ApiError> {
    sqlx::query(r#"update "User" set "sessionVersion" = "sessionVersion" + 1 where id = $1"#).bind(&me.id).execute(&state.db).await?;
    shared::audit(&state.db, "SIGN_OUT_EVERYWHERE", "SECURITY", Some((&me.id, &me.name)), Some((&me.id, &me.name)), None).await;
    Ok((auth::clear_session(&state, jar), Json(json!({ "ok": true }))).into_response())
}

#[derive(Deserialize)]
pub struct EmailIn { on: bool }

/// setClientEmailNotifications(): the one email switch a client has (updates, invoices and messages).
pub async fn set_email(State(state): State<Shared>, me: ClientMe, Json(b): Json<EmailIn>) -> ApiResult<Value> {
    sqlx::query(r#"insert into "NotificationSettings" ("userId", "emailOn") values ($1, $2) on conflict ("userId") do update set "emailOn" = excluded."emailOn""#)
        .bind(&me.id).bind(b.on).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── sign-in plumbing ─────────────

/// GET /api/auth/expired — clears the session and code-step cookies, then opens sign-in. The redirect is relative.
/// The web app comes here on any 401, and staff APIs also answer 401 to a signed-in client user (and portal APIs to
/// staff), e.g. while a client's staff-only page redirects to their Overview. A session that still belongs to a usable
/// account is kept and opens the Overview instead of signing the person out.
/// `?next=` (a path in this app) is kept, so sign-in returns to the page that was being opened.
pub async fn expired(State(state): State<Shared>, headers: axum::http::HeaderMap, jar: CookieJar,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> Response {
    if auth::me_from(&headers, &state).await.is_ok() || auth::client_from(&headers, &state).await.is_ok() {
        return (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, "/dashboard"), (header::CACHE_CONTROL, "no-store")]).into_response();
    }
    let jar = auth::clear_mfa_ticket(auth::clear_session(&state, jar));
    let login = match q.get("next").filter(|n| safe_next(n)) {
        Some(n) => format!("/login?next={}", percent_encode(n)),
        None => "/login".to_string(),
    };
    (StatusCode::TEMPORARY_REDIRECT, jar, [(header::LOCATION, login), (header::CACHE_CONTROL, "no-store".to_string())]).into_response()
}

/// A same-app path: starts with one "/", no scheme or host, not sign-in or the API itself.
pub(crate) fn safe_next(n: &str) -> bool {
    n.starts_with('/') && !n.starts_with("//") && !n.contains('\\') && !n.contains("://") && n.len() <= 512
        && !n.starts_with("/login") && !n.starts_with("/api/") && !n.chars().any(|c| c.is_control())
}

fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// GET /api/auth/login/mfa — is a code-step ticket waiting (the /login/2fa page sends people back to /login if not).
pub async fn mfa_ticket(State(state): State<Shared>, jar: CookieJar) -> Json<Value> {
    Json(json!({ "ok": auth::mfa_ticket_valid(&state, &jar) }))
}

/// POST /api/auth/login/mfa/cancel — cancelLoginMfa(): forget the ticket.
pub async fn mfa_cancel(jar: CookieJar) -> Response {
    (auth::clear_mfa_ticket(jar), Json(json!({ "ok": true }))).into_response()
}
