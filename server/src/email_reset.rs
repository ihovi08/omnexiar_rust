//! Forgot password → emailed single-use link → set a new password (src/lib/actions/password-reset.ts,
//! src/lib/reset-token.ts, src/lib/password-policy.ts; Figma 01 · Auth — Forgot password, Set new password).
//! OWASP Forgot Password cheat sheet: the same answer and timing whether or not the account exists, random 256-bit
//! tokens stored only as SHA-256, 30-minute expiry, single use, rate limited, every session revoked on reset.
use crate::mail::{self, Email, Opts};
use crate::shared::audit;
use crate::{util, ApiError, ApiResult, Shared};
use axum::{extract::{Query, State}, http::{HeaderMap, StatusCode}, response::{IntoResponse, Response}, Json};
use axum_extra::extract::cookie::CookieJar;
use chrono::{Duration, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;

pub const RESET_TOKEN_MINUTES: i64 = 30;
const FLOOR_MS: u64 = 900; // every request takes about as long, so timing doesn't reveal whether the email exists
const EXPIRED: &str = "This reset link has expired or was already used. Ask for a new one.";

fn sha256_hex(s: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}
fn client_ip(h: &HeaderMap) -> String { h.get("x-real-ip").and_then(|v| v.to_str().ok()).unwrap_or("unknown").to_string() }
fn rate_error(sec: i64) -> String {
    format!("Too many attempts. Try again in {}.", if sec < 90 { format!("{sec} seconds") } else { format!("{} minutes", (sec + 59) / 60) })
}
async fn floor(started: Instant) {
    let wait = std::time::Duration::from_millis(FLOOR_MS + rand::random::<u64>() % 150);
    if let Some(w) = wait.checked_sub(started.elapsed()) { tokio::time::sleep(w).await; }
}

/// PasswordSchema (lib/password-policy.ts) is the one Settings → Account uses.
use crate::settings_account::password_problem;
/// containsEmailName(): the local part of the email must not appear in the password.
pub fn contains_email_name(password: &str, email: &str) -> bool {
    let name = email.split('@').next().unwrap_or("").to_lowercase();
    name.chars().count() >= 3 && password.to_lowercase().contains(&name)
}
fn valid_email(e: &str) -> bool {
    let Some((l, d)) = e.split_once('@') else { return false };
    !l.is_empty() && !d.contains('@') && e.len() <= 254 && !e.chars().any(char::is_whitespace) && d.split('.').count() >= 2 && d.split('.').all(|p| !p.is_empty())
}

#[derive(Deserialize)]
pub struct RequestIn { email: String }

/// POST /api/auth/forgot — requestPasswordReset(). Always "ok" for a valid address (the account may not exist).
pub async fn request(State(state): State<Shared>, headers: HeaderMap, Json(b): Json<RequestIn>) -> Response {
    let started = Instant::now();
    let ip = client_ip(&headers);
    let email = b.email.trim().to_lowercase();
    if !valid_email(&email) { return ApiError::bad("Enter the email you sign in with").into_response(); }
    for (key, max, win) in [(format!("pwreset:ip:{ip}"), 10, 900), (format!("pwreset:email:{email}"), 3, 3600)] {
        if let Err(sec) = util::hit(&key, max, win) {
            floor(started).await;
            return ApiError(StatusCode::TOO_MANY_REQUESTS, rate_error(sec)).into_response();
        }
    }
    let mut dev_link: Option<String> = None;
    let user: Option<(String, String, String, bool)> = sqlx::query_as(r#"select id, name, email, active from "User" where lower(email) = $1"#)
        .bind(&email).fetch_optional(&state.db).await.ok().flatten();
    if let Some((uid, name, to, true)) = user {
        use base64::Engine;
        let raw: [u8; 32] = rand::random();
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
        let now = util::now();
        let r: Result<(), sqlx::Error> = async {
            let mut tx = state.db.begin().await?;
            // Only the newest link works.
            sqlx::query(r#"update "PasswordResetToken" set "usedAt" = $2 where "userId" = $1 and "usedAt" is null"#).bind(&uid).bind(now).execute(&mut *tx).await?;
            sqlx::query(r#"insert into "PasswordResetToken" (id, "userId", "tokenHash", "expiresAt", "createdAt", ip) values ($1, $2, $3, $4, $5, $6)"#)
                .bind(util::new_id()).bind(&uid).bind(sha256_hex(&token)).bind(now + Duration::minutes(RESET_TOKEN_MINUTES)).bind(now).bind(&ip)
                .execute(&mut *tx).await?;
            tx.commit().await
        }.await;
        if let Err(e) = r { return ApiError::from(e).into_response(); }
        let link = format!("{}/reset-password?token={token}", util::app_url());
        // Not awaited: SMTP latency would otherwise reveal that the account exists (timing side channel).
        let first = name.split_whitespace().next().unwrap_or("").to_string();
        mail::spawn(&state.db, to, "Reset your {{brand}} password".into(), Email::new("Reset your password").kicker("Password reset")
            .greeting(format!("Hi {first},"))
            .p("Someone (hopefully you) asked to reset the password for your {{brand}} account.")
            .button("Set a new password", link.clone())
            .after(format!("The link works once and is valid for {RESET_TOKEN_MINUTES} minutes. If you didn't ask for this, you can ignore this email — your password won't change.")),
            Opts::default());
        audit(&state.db, "PASSWORD_RESET_REQUESTED", "SECURITY", None, Some((&uid, &name)), None).await;
        // Local demos without SMTP: show the link on screen, the same way invites do. Never in production.
        if mail::dev() && !mail::ready(&state.db).await { dev_link = Some(link); }
    }
    floor(started).await;
    Json(json!({ "ok": true, "email": email, "devLink": dev_link })).into_response()
}

/// A usable token: (token row id, user id, email, name).
async fn find_token(db: &sqlx::PgPool, token: &str) -> Result<Option<(String, String, String, String)>, ApiError> {
    if token.len() < 20 || token.len() > 100 { return Ok(None); }
    let row: Option<(String, String, Option<NaiveDateTime>, NaiveDateTime)> = sqlx::query_as(r#"select id, "userId", "usedAt", "expiresAt" from "PasswordResetToken" where "tokenHash" = $1"#)
        .bind(sha256_hex(token)).fetch_optional(db).await?;
    let Some((id, uid, None, exp)) = row else { return Ok(None) };
    if exp <= util::now() { return Ok(None); }
    let user: Option<(String, String, bool)> = sqlx::query_as(r#"select email, name, active from "User" where id = $1"#).bind(&uid).fetch_optional(db).await?;
    Ok(user.filter(|u| u.2).map(|u| (id, uid, u.0, u.1)))
}

#[derive(Deserialize)]
pub struct TokenQ { token: Option<String> }

/// GET /api/auth/reset?token= — resetTokenStatus(): the account a link is for, or { valid: false }.
pub async fn status(State(state): State<Shared>, Query(q): Query<TokenQ>) -> ApiResult<Value> {
    let found = find_token(&state.db, q.token.as_deref().unwrap_or("")).await?;
    Ok(Json(match found { Some((_, _, email, _)) => json!({ "valid": true, "email": email }), None => json!({ "valid": false }) }))
}

#[derive(Deserialize)]
pub struct ResetIn { token: String, password: String, confirm: String }

/// POST /api/auth/reset — resetPassword(): new password, every session revoked, then a fresh session on this device
/// (or the two-factor step when the account has it).
pub async fn reset(State(state): State<Shared>, headers: HeaderMap, jar: CookieJar, Json(b): Json<ResetIn>) -> Result<Response, ApiError> {
    if let Err(sec) = util::hit(&format!("pwreset-submit:ip:{}", client_ip(&headers)), 20, 900) { return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, rate_error(sec))); }
    let Some((row_id, uid, email, name)) = find_token(&state.db, &b.token).await? else { return Err(ApiError::bad(EXPIRED)) };
    if let Some(p) = password_problem(&b.password) { return Err(ApiError::bad(p)); }
    if b.password != b.confirm { return Err(ApiError::bad("The two passwords don't match.")); }
    if contains_email_name(&b.password, &email) { return Err(ApiError::bad("Password must not contain your email name")); }
    let pw = b.password.clone();
    let hash = tokio::task::spawn_blocking(move || bcrypt::hash(pw, 12)).await.ok().and_then(|r| r.ok()).ok_or_else(|| ApiError::bad("Something went wrong. Please try again."))?;
    let now = util::now();
    // Claim the token atomically so a link can't be used twice, even by concurrent requests.
    let claimed = sqlx::query(r#"update "PasswordResetToken" set "usedAt" = $2 where id = $1 and "usedAt" is null and "expiresAt" > $2"#)
        .bind(&row_id).bind(now).execute(&state.db).await?.rows_affected();
    if claimed != 1 { return Err(ApiError::bad(EXPIRED)); }
    let mut tx = state.db.begin().await?;
    // Revoke every session; clear the lockout so the person can sign in straight away.
    let (version, totp): (i32, Option<NaiveDateTime>) = sqlx::query_as(
        r#"update "User" set "passwordHash" = $2, "sessionVersion" = "sessionVersion" + 1, "failedLogins" = 0, "lockedUntil" = null where id = $1
           returning "sessionVersion", "totpEnabledAt""#,
    ).bind(&uid).bind(&hash).fetch_one(&mut *tx).await?;
    sqlx::query(r#"update "PasswordResetToken" set "usedAt" = $2 where "userId" = $1 and "usedAt" is null"#).bind(&uid).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(&state.db, "PASSWORD_RESET", "SECURITY", Some((&uid, &name)), Some((&uid, &name)), Some("via emailed link · all sessions signed out")).await;
    crate::mail_alerts::password_reset(&state.db, email);
    // "Update password and sign in": a fresh session on this device only. Two-factor still applies.
    if totp.is_some() {
        let jar = crate::auth::issue_mfa_ticket(&state, jar, &uid, version);
        return Ok((jar, Json(json!({ "ok": true, "mfa": true }))).into_response());
    }
    sqlx::query(r#"update "User" set "lastLoginAt" = $2 where id = $1"#).bind(&uid).bind(util::now()).execute(&state.db).await?;
    let jar = crate::auth::issue_fresh_session(&state, jar, &uid, version);
    Ok((jar, Json(json!({ "ok": true, "home": "/dashboard" }))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_rules() {
        assert_eq!(password_problem("short1"), Some("Password must be at least 10 characters"));
        assert_eq!(password_problem("abcdefghijk"), Some("Use letters plus at least one number or symbol"));
        assert_eq!(password_problem("abcdefghij1"), None);
        assert!(contains_email_name("Sarah-2026-pass", "sarah@x.test"));
        assert!(!contains_email_name("ab-2026-pass!", "ab@x.test"));
    }
}
