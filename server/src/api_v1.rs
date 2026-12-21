//! The native app API (/api/v1/*: src/app/api/v1, lib/api.ts, lib/session.ts native tokens, lib/login-core.ts).
//! Every authenticated route takes `Authorization: Bearer <token>` and ignores cookies, so it can't be driven
//! cross-site from a browser. Tokens are the same HS256 JWTs the Next app signs (AUTH_SECRET, audience
//! "omnexiar:native"), so apps signed in against the Next server keep working. Writes go through the same Rust
//! handlers the web uses, as the token's user, so every permission check and rule is shared.
use crate::auth::Me;
use crate::{util, ApiError, Shared};
use axum::{
    body::Bytes,
    extract::{FromRequestParts, Path, Query, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chrono::{NaiveDateTime, Utc};
use hmac::{Hmac, Mac};
use serde_json::{json, Map, Value};
use sha2::Sha256;
use std::collections::HashMap;

#[path = "api_v1_reads.rs"]
mod reads;

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/2fa", post(two_factor))
        .route("/me", get(me))
        .route("/users", get(users))
        .route("/dashboard", get(reads::dashboard))
        .route("/boards", get(reads::boards))
        .route("/boards/{id}", get(reads::board).patch(board_archive))
        .route("/tasks", post(task_create))
        .route("/tasks/{id}", get(reads::task).patch(task_update).delete(task_delete))
        .route("/tasks/{id}/move", post(task_move))
        .route("/tasks/{id}/comments", post(task_comment))
        .route("/tasks/{id}/checklist", post(task_check_add))
        .route("/checklist/{id}", axum::routing::patch(check_toggle).delete(check_delete))
        .route("/timer", get(timer_get).post(timer_start).delete(timer_stop))
        .route("/timesheet", get(reads::timesheet))
        .route("/timesheet/approvals", get(reads::approvals))
        .route("/timesheet/cell", post(sheet_cell))
        .route("/timesheet/entries", post(sheet_entry_add))
        .route("/timesheet/entries/{id}", axum::routing::patch(sheet_entry_billable).delete(sheet_entry_delete))
        .route("/timesheet/submit", post(sheet_submit))
        .route("/timesheet/sheets/{id}", post(sheet_review))
        .route("/chat/channels", get(reads::channels).post(chat_create))
        .route("/chat/channels/{id}", get(reads::channel))
        .route("/chat/channels/{id}/messages", post(chat_send))
        .route("/chat/channels/{id}/read", post(chat_read))
        .route("/chat/direct", post(chat_direct))
        .route("/chat/search", get(chat_search))
        .route("/chat/threads/{id}", get(chat_thread))
        .route("/contracts", get(reads::contracts).post(contract_create))
        .route("/contracts/{id}", get(reads::contract).put(contract_update).delete(contract_delete))
        .route("/contracts/{id}/pdf", get(contract_pdf))
        .route("/contracts/{id}/send", post(contract_send))
        .route("/contracts/{id}/finalize", post(contract_finalize))
        .route("/contracts/{id}/void", post(contract_void))
        .route("/contracts/{id}/signing/start", post(signing_start))
        .route("/contracts/{id}/signing/otp", post(signing_otp))
        .route("/contracts/{id}/signing/verify", post(signing_verify))
        .route("/contracts/{id}/signing/sign", post(signing_sign).layer(axum::extract::DefaultBodyLimit::max(800 * 1024)))
        .route("/contracts/{id}/signing/decline", post(signing_decline))
        .route("/signers/{id}/remind", post(signer_remind))
        .route("/calendar/{token}", get(calendar))
        .fallback(|| async { V1Err::not_found() })
}

// ───────────── Errors and responses (lib/api.ts) ─────────────

/// `{ error, code? }` with Cache-Control: no-store, exactly as apiError().
pub struct V1Err(pub StatusCode, pub String, pub Option<&'static str>);
impl V1Err {
    pub fn bad(msg: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, msg.into(), None) }
    pub fn not_found() -> Self { Self(StatusCode::NOT_FOUND, "Not found".into(), None) }
    fn unauthorized(msg: &str) -> Self { Self(StatusCode::UNAUTHORIZED, msg.into(), Some("UNAUTHORIZED")) }
}
impl IntoResponse for V1Err {
    fn into_response(self) -> Response {
        let mut body = json!({ "error": self.1 });
        if let Some(c) = self.2 { body["code"] = json!(c); }
        no_store((self.0, Json(body)).into_response())
    }
}
/// toResponse(): an action's message becomes a 400; only unexpected failures are a 500.
impl From<ApiError> for V1Err {
    fn from(e: ApiError) -> Self {
        if e.0 == StatusCode::INTERNAL_SERVER_ERROR { Self(e.0, "Something went wrong".into(), None) } else { Self::bad(e.1) }
    }
}
impl From<sqlx::Error> for V1Err {
    fn from(e: sqlx::Error) -> Self { ApiError::from(e).into() }
}
pub type R = Result<Response, V1Err>;

fn no_store(mut r: Response) -> Response {
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}
pub fn out(v: Value) -> R { Ok(no_store(Json(v).into_response())) }
fn done() -> R { out(json!({ "ok": true })) }

/// body(): a JSON object, 64 KB unless a route allows more.
fn body(b: &Bytes, max: usize) -> Result<Map<String, Value>, V1Err> {
    if b.len() > max { return Err(V1Err::bad("Request body is too large")); }
    if b.is_empty() { return Ok(Map::new()); }
    match serde_json::from_slice::<Value>(b) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(V1Err::bad("Expected a JSON object")),
        Err(_) => Err(V1Err::bad("Invalid JSON body")),
    }
}
/// str(): a non-empty string field, else "<name> is required".
fn need(b: &Map<String, Value>, key: &str) -> Result<String, V1Err> {
    match b.get(key) { Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()), _ => Err(V1Err::bad(format!("{key} is required"))) }
}
/// Number(x) in JS: numbers, numeric strings and booleans; anything else is NaN (None).
fn js_number(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => if s.trim().is_empty() { Some(0.0) } else { s.trim().parse().ok() },
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::Null) => Some(0.0),
        _ => None,
    }
}
fn client_ip(h: &HeaderMap) -> String { h.get("x-real-ip").and_then(|v| v.to_str().ok()).unwrap_or("unknown").to_string() }
fn rate_message(wait: i64) -> String { crate::auth::too_many(wait) }

/// Runs a web handler's result: its JSON is dropped and `{ ok: true }` returned, like an action that returns nothing.
fn ok_of<T>(r: Result<T, ApiError>) -> R { r.map_err(V1Err::from)?; done() }
fn de<T: serde::de::DeserializeOwned>(v: Value) -> Result<Json<T>, V1Err> { serde_json::from_value(v).map(Json).map_err(|_| V1Err::bad("Invalid input")) }

// ───────────── Tokens (lib/session.ts): HS256 JWTs, the Next app's own format ─────────────

pub const NATIVE_AUD: &str = "omnexiar:native";
const MFA_AUD: &str = "omnexiar:mfa";
pub const NATIVE_TOKEN_SECONDS: i64 = 60 * 60 * 24 * 30;
const MFA_TICKET_SECONDS: i64 = 5 * 60;

/// AUTH_SECRET (as in Next), else the Rust session secret, so tokens keep working across the switch.
fn jwt_key(state: &Shared) -> Vec<u8> {
    match std::env::var("AUTH_SECRET") {
        Ok(s) if s.len() >= 32 && s != "change-me" => s.into_bytes(),
        _ => state.secret.clone(),
    }
}

pub fn jwt_sign(key: &[u8], claims: &Value) -> String {
    let head = B64.encode(br#"{"alg":"HS256"}"#);
    let payload = B64.encode(claims.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("hmac key");
    mac.update(format!("{head}.{payload}").as_bytes());
    format!("{head}.{payload}.{}", B64.encode(mac.finalize().into_bytes()))
}

/// jwtVerify(): HS256 only, issuer "omnexiar", the given audience, not expired.
pub fn jwt_verify(key: &[u8], token: &str, aud: &str) -> Option<Map<String, Value>> {
    if token.is_empty() || token.len() > 2048 { return None; }
    let mut parts = token.split('.');
    let (h, p, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() { return None; }
    let head: Value = serde_json::from_slice(&B64.decode(h).ok()?).ok()?;
    if head["alg"] != "HS256" || head.get("crit").is_some() { return None; }
    let mut mac = Hmac::<Sha256>::new_from_slice(key).ok()?;
    mac.update(format!("{h}.{p}").as_bytes());
    mac.verify_slice(&B64.decode(s).ok()?).ok()?;
    let claims: Map<String, Value> = serde_json::from_slice(&B64.decode(p).ok()?).ok()?;
    let now = Utc::now().timestamp() as f64;
    if claims.get("iss").and_then(Value::as_str) != Some("omnexiar") { return None; }
    let aud_ok = match claims.get("aud") { Some(Value::String(a)) => a == aud, Some(Value::Array(a)) => a.iter().any(|x| x == aud), _ => false };
    if !aud_ok { return None; }
    if !claims.get("exp").and_then(Value::as_f64).is_some_and(|e| e > now) { return None; }
    if claims.get("nbf").and_then(Value::as_f64).is_some_and(|n| n > now) { return None; }
    claims.get("sub").and_then(Value::as_str)?;
    Some(claims)
}

fn native_token(state: &Shared, uid: &str, role: &str, name: &str, ver: i32) -> String {
    let now = Utc::now().timestamp();
    jwt_sign(&jwt_key(state), &json!({ "role": role, "name": name, "ver": ver, "sub": uid, "iss": "omnexiar", "aud": NATIVE_AUD, "iat": now, "exp": now + NATIVE_TOKEN_SECONDS }))
}
fn mfa_ticket(state: &Shared, uid: &str, ver: i32) -> String {
    let now = Utc::now().timestamp();
    let jti: String = (0..16).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
    jwt_sign(&jwt_key(state), &json!({ "ver": ver, "sub": uid, "iss": "omnexiar", "aud": MFA_AUD, "jti": jti, "iat": now, "exp": now + MFA_TICKET_SECONDS }))
}

// ───────────── The signed-in user (lib/auth.ts loadSessionUser, for a bearer token) ─────────────

/// getCurrentUser() for a bearer token: staff only, active, same session version. Authority comes from the database.
#[derive(Clone)]
pub struct V1 {
    pub me: Me,
    pub email: String,
    pub avatar_color: String,
    pub mfa_enabled: bool,
    pub version: i32,
}
impl V1 {
    pub fn json(&self) -> Value {
        json!({
            "id": self.me.id, "name": self.me.name, "email": self.email, "role": self.me.role, "title": self.me.title,
            "avatarColor": self.avatar_color, "mfaEnabled": self.mfa_enabled, "mfaSetupRequired": false,
        })
    }
}

impl FromRequestParts<Shared> for V1 {
    type Rejection = V1Err;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, V1Err> {
        let raw = parts.headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
        let token = raw.strip_prefix("Bearer ").filter(|t| !t.is_empty() && !t.chars().any(char::is_whitespace));
        let Some(token) = token else { return Err(V1Err::unauthorized("Sign in required")) };
        let ended = || V1Err::unauthorized("Your session has ended. Please sign in again.");
        let claims = jwt_verify(&jwt_key(state), token, NATIVE_AUD).ok_or_else(ended)?;
        let uid = claims["sub"].as_str().unwrap_or_default().to_string();
        let ver = claims.get("ver").and_then(Value::as_f64).map(|v| v as i64).unwrap_or(-1);
        type U = (String, String, String, String, Option<String>, String, bool, i32, Option<NaiveDateTime>);
        let row: Option<U> = sqlx::query_as(r#"select id, name, email, role, title, "avatarColor", active, "sessionVersion", "totpEnabledAt" from "User" where id = $1"#)
            .bind(&uid).fetch_optional(&state.db).await?;
        let Some((id, name, email, role, title, avatar_color, active, version, totp)) = row else { return Err(ended()) };
        if !active || version as i64 != ver || role == "CLIENT" { return Err(ended()); }
        if totp.is_none() && crate::settings_account::mfa_required(&role) {
            return Err(V1Err(StatusCode::FORBIDDEN, "Your role requires two-factor authentication. Set it up in Settings on the web, then sign in again.".into(), Some("MFA_SETUP_REQUIRED")));
        }
        Ok(V1 { me: Me { id, name, role, title }, email, avatar_color, mfa_enabled: totp.is_some(), version })
    }
}

/// The request's headers with a web session for this user instead of the bearer token: the signing handlers
/// recognise a signed-in workspace signer by their session, exactly as mySignerToken + recordView do in Next.
fn as_session(state: &Shared, u: &V1, h: &HeaderMap) -> HeaderMap {
    let mut h = h.clone();
    h.remove(header::AUTHORIZATION);
    let cookie = format!("omx_session={}", crate::auth::make_token(&state.secret, &u.me.id, u.version, u.mfa_enabled));
    if let Ok(v) = HeaderValue::from_str(&cookie) { h.insert(header::COOKIE, v); }
    h
}

// ───────────── Sign in (lib/login-core.ts passwordStep / mfaStep) ─────────────

async fn audit(state: &Shared, action: &str, actor: Option<(&str, &str)>, target: (&str, &str), detail: &str) {
    crate::shared::audit(&state.db, action, "SECURITY", actor, Some(target), Some(detail)).await;
}

async fn locked_message(state: &Shared, until: i64) -> String {
    format!(
        "Sign-in is locked until {}. Too many wrong passwords for this email. Wait {} minutes or reset your password now.",
        crate::auth::workspace_clock(state, until).await, crate::auth::LOCK_MINUTES
    )
}
fn wrong_message(left: u32) -> String {
    let tries = format!("{left} more wrong {}", if left == 1 { "try" } else { "tries" });
    format!("Invalid email or password. After {tries}, sign-in locks for {} minutes.", crate::auth::LOCK_MINUTES)
}
fn js_string(v: Option<&Value>) -> String {
    match v { None | Some(Value::Null) => String::new(), Some(Value::String(s)) => s.clone(), Some(other) => other.to_string() }
}

struct LoginUser { id: String, role: String, name: String, version: i32, needs_mfa: bool }

/// passwordStep(): throttles, lockout and timing exactly as the web sign-in. Err is the flat message.
async fn password_step(state: &Shared, raw_email: Option<&Value>, raw_password: Option<&Value>, ip: &str) -> Result<Result<LoginUser, String>, ApiError> {
    let started = std::time::Instant::now();
    let email: String = js_string(raw_email).trim().to_lowercase().chars().take(254).collect();
    let password: String = js_string(raw_password).chars().take(200).collect();
    let fail = |msg: String| async move {
        let floor = std::time::Duration::from_millis(700 + rand::random::<u64>() % 120);
        if let Some(wait) = floor.checked_sub(started.elapsed()) { tokio::time::sleep(wait).await; }
        Ok(Err(msg))
    };
    for (key, max) in [(format!("login:ip:{ip}"), 20), (format!("login:acct:{email}"), 10)] {
        if let Err(wait) = util::hit(&key, max, 900) { return fail(rate_message(wait)).await; }
    }
    if let Some(until) = state.logins.locked_until(&email) { return fail(locked_message(state, until).await).await; }
    type Row = (String, String, String, String, i32, bool, Option<NaiveDateTime>, Option<NaiveDateTime>);
    let user: Option<Row> = sqlx::query_as(r#"select id, "passwordHash", role, name, "sessionVersion", active, "lockedUntil", "totpEnabledAt" from "User" where email = $1"#)
        .bind(&email).fetch_optional(&state.db).await?;
    let hash = user.as_ref().map(|u| u.1.clone()).unwrap_or_else(|| crate::auth::dummy_hash().to_string());
    let valid = tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false)).await.unwrap_or(false);
    let now = util::now();
    if let Some(until) = user.as_ref().and_then(|u| u.6).filter(|u| *u > now) {
        return fail(locked_message(state, until.and_utc().timestamp()).await).await;
    }
    let detail = match &user { None => Some("unknown email"), Some(_) if !valid => Some("wrong password"), Some(u) if !u.5 => Some("account deactivated"), _ => None };
    if let Some(detail) = detail {
        let (failed, lock) = state.logins.fail(&email);
        let label = if email.is_empty() { "(blank)".to_string() } else { email.clone() };
        if let Some(u) = &user {
            let q = match lock {
                Some(until) => sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = $2 where id = $1"#)
                    .bind(&u.0).bind(chrono::DateTime::from_timestamp(until, 0).map(|d| d.naive_utc())),
                None => sqlx::query(r#"update "User" set "failedLogins" = $2 where id = $1"#).bind(&u.0).bind(failed as i32),
            };
            q.execute(&state.db).await?;
            if lock.is_some() {
                audit(state, "SIGN_IN_LOCKED", None, (&u.0, &u.3), &format!("{} wrong passwords · paused {} min", crate::auth::MAX_FAILED, crate::auth::LOCK_MINUTES)).await;
            }
        }
        let target = user.as_ref().map(|u| (u.0.clone(), u.3.clone())).unwrap_or((String::new(), label));
        audit(state, "SIGN_IN_FAILED", None, (&target.0, &target.1), detail).await;
        let msg = match lock { Some(until) => locked_message(state, until).await, None => wrong_message(crate::auth::MAX_FAILED - failed) };
        return fail(msg).await;
    }
    let (id, _, role, name, version, _, _, totp) = user.expect("checked above");
    state.logins.clear(&email);
    if totp.is_some() {
        sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = null where id = $1"#).bind(&id).execute(&state.db).await?;
    } else {
        sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = null, "lastLoginAt" = $2 where id = $1"#).bind(&id).bind(now).execute(&state.db).await?;
        audit(state, "SIGN_IN", Some((&id, &name)), (&id, &name), "password").await;
    }
    Ok(Ok(LoginUser { id, role, name, version, needs_mfa: totp.is_some() }))
}

/// POST /api/v1/auth/login — step 1: email + password → a bearer token, or a short-lived ticket for the 2FA step.
async fn login(State(state): State<Shared>, headers: HeaderMap, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let u = match password_step(&state, b.get("email"), b.get("password"), &client_ip(&headers)).await? {
        Err(msg) => return Err(V1Err(StatusCode::UNAUTHORIZED, msg, None)),
        Ok(u) => u,
    };
    if u.needs_mfa { return out(json!({ "mfaTicket": mfa_ticket(&state, &u.id, u.version) })); }
    if crate::settings_account::mfa_required(&u.role) {
        return Err(V1Err(StatusCode::FORBIDDEN, "Your role requires two-factor authentication. Set it up in Settings on the web, then sign in here.".into(), Some("MFA_SETUP_REQUIRED")));
    }
    out(json!({ "token": native_token(&state, &u.id, &u.role, &u.name, u.version), "expiresIn": NATIVE_TOKEN_SECONDS }))
}

/// POST /api/v1/auth/2fa — step 2: the ticket + an authenticator or recovery code → a bearer token.
async fn two_factor(State(state): State<Shared>, headers: HeaderMap, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let restart = |m: &str| V1Err(StatusCode::UNAUTHORIZED, m.into(), Some("RESTART"));
    const EXPIRED: &str = "Your sign-in expired. Please enter your password again.";
    let ticket = b.get("ticket").and_then(Value::as_str).and_then(|t| jwt_verify(&jwt_key(&state), t, MFA_AUD));
    let Some(ticket) = ticket else { return Err(restart(EXPIRED)) };
    let Some(jti) = ticket.get("jti").and_then(Value::as_str).map(str::to_string) else { return Err(restart(EXPIRED)) };
    let uid = ticket["sub"].as_str().unwrap_or_default().to_string();
    let ver = ticket.get("ver").and_then(Value::as_f64).map(|v| v as i64).unwrap_or(-1);

    // mfaStep(): 5 guesses per ticket, 10 per account and 30 per address in 15 minutes.
    let ticket_key = format!("mfa-ticket:{jti}");
    if state.mfa.count(&ticket_key, 600) >= 5 { return Err(restart("Too many incorrect codes. Please sign in again.")); }
    for (k, max) in [(format!("mfa-login:acct:{uid}"), 10), (format!("mfa-login:ip:{}", client_ip(&headers)), 30)] {
        if let Err(wait) = state.mfa.hit(&k, max, 900) { return Err(V1Err(StatusCode::UNAUTHORIZED, rate_message(wait), None)); }
    }
    type U = (String, String, String, bool, i32, Option<NaiveDateTime>, Option<String>, Option<i32>, String);
    let user: Option<U> = sqlx::query_as(r#"select id, name, role, active, "sessionVersion", "totpEnabledAt", "totpSecretEnc", "totpLastStep", email from "User" where id = $1"#)
        .bind(&uid).fetch_optional(&state.db).await?;
    let Some((uid, name, role, active, version, enabled, secret_enc, last_step, email)) = user else { return Err(restart(EXPIRED)) };
    if !active || version as i64 != ver || enabled.is_none() { return Err(restart(EXPIRED)); }
    let keys = crate::auth::mfa_keys();
    if keys.is_empty() { return Err(V1Err(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong".into(), None)); }
    let code: String = js_string(b.get("code")).trim().chars().take(20).collect();

    // The reused code checks of server/src/mfa.rs: each 30 s step works once; a recovery code works once.
    let mut ok = false;
    if let Some(base32) = secret_enc.as_deref().and_then(|s| keys.decrypt(s)) {
        if let Some(step) = crate::mfa::verify_totp(&base32, &code, last_step.map(i64::from), Utc::now().timestamp()) {
            let r = sqlx::query(r#"update "User" set "totpLastStep" = $2 where id = $1 and ("totpLastStep" is null or "totpLastStep" < $2)"#)
                .bind(&uid).bind(step as i32).execute(&state.db).await?;
            ok = r.rows_affected() == 1;
        }
    }
    let mut used_recovery = false;
    if !ok && crate::mfa::looks_like_recovery_code(&code) {
        let r = sqlx::query(r#"update "RecoveryCode" set "usedAt" = $3 where "userId" = $1 and "codeHash" = any($2) and "usedAt" is null"#)
            .bind(&uid).bind(keys.recovery_hashes(&code)).bind(util::now()).execute(&state.db).await?;
        ok = r.rows_affected() == 1;
        used_recovery = ok;
    }
    if !ok {
        let _ = state.mfa.hit(&ticket_key, 100, 600);
        audit(&state, "SIGN_IN_FAILED", None, (&uid, &name), "wrong two-factor code").await;
        return Err(V1Err(StatusCode::UNAUTHORIZED, "That code didn't match. Try the newest code from your app.".into(), None));
    }
    sqlx::query(r#"update "User" set "lastLoginAt" = $2, "failedLogins" = 0, "lockedUntil" = null where id = $1"#).bind(&uid).bind(util::now()).execute(&state.db).await?;
    audit(&state, "SIGN_IN", Some((&uid, &name)), (&uid, &name), if used_recovery { "password + recovery code" } else { "password + two-factor" }).await;
    if used_recovery {
        let left: i64 = sqlx::query_scalar(r#"select count(*) from "RecoveryCode" where "userId" = $1 and "usedAt" is null"#).bind(&uid).fetch_one(&state.db).await.unwrap_or(0);
        crate::mail_alerts::recovery_code_used(&state.db, email.clone(), left);
    }
    out(json!({ "token": native_token(&state, &uid, &role, &name, version), "expiresIn": NATIVE_TOKEN_SECONDS }))
}

// ───────────── Me, people, timer ─────────────

pub(crate) async fn running_timer(db: &sqlx::PgPool, uid: &str) -> Result<Value, ApiError> {
    let r: Option<(NaiveDateTime, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        r#"select e."startedAt", t.id, t.title, t."boardId" from "TimeEntry" e left join "Task" t on t.id = e."taskId" where e."userId" = $1 and e."endedAt" is null limit 1"#,
    ).bind(uid).fetch_optional(db).await?;
    Ok(match r {
        Some((at, Some(id), title, board)) => json!({ "startedAt": crate::chat::iso(at), "task": { "id": id, "title": title, "boardId": board } }),
        Some((at, None, _, _)) => json!({ "startedAt": crate::chat::iso(at), "task": null }),
        None => Value::Null,
    })
}

async fn me(State(state): State<Shared>, u: V1) -> R {
    out(json!({ "user": u.json(), "timer": running_timer(&state.db, &u.me.id).await? }))
}

async fn users(State(state): State<Shared>, _u: V1) -> R {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(r#"select id, name, email, "avatarColor" from "User" where active and role <> 'CLIENT' order by name"#)
        .fetch_all(&state.db).await?;
    out(json!({ "users": rows.iter().map(|r| json!({ "id": r.0, "name": r.1, "email": r.2, "avatarColor": r.3 })).collect::<Vec<_>>() }))
}

async fn timer_get(State(state): State<Shared>, u: V1) -> R { out(json!({ "timer": running_timer(&state.db, &u.me.id).await? })) }

async fn timer_start(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let task = need(&body(&b, 65_536)?, "taskId")?;
    let t: Option<(String,)> = sqlx::query_as(r#"select id from "Task" where id = $1"#).bind(&task).fetch_optional(&state.db).await?;
    if t.is_none() { return Err(V1Err::bad("Task not found")); }
    let _ = crate::tasks::start_timer(State(state.clone()), u.me.clone(), Path(task)).await?;
    out(json!({ "timer": running_timer(&state.db, &u.me.id).await? }))
}

async fn timer_stop(State(state): State<Shared>, u: V1) -> R {
    let _ = crate::tasks::stop_timer(State(state), u.me, Bytes::new()).await?;
    out(json!({ "timer": null }))
}

// ───────────── Boards and tasks ─────────────

async fn board_archive(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let Some(archived) = b.get("archived").and_then(Value::as_bool) else { return Err(V1Err::bad("archived must be true or false")) };
    ok_of(crate::settings::set_archived(State(state), u.me, Path(id), Bytes::from(json!({ "archived": archived }).to_string())).await)
}

/// POST /tasks: create from quick-add text, e.g. "Fix login @tom !high ^fri #backend".
async fn task_create(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let (column, text) = (need(&b, "columnId")?, need(&b, "text")?);
    ok_of(crate::boards::create_task(State(state), u.me, Path(column), de(json!({ "title": text }))?).await)
}

async fn task_update(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    ok_of(crate::tasks::update(State(state), u.me, Path(id), Json(b)).await)
}

async fn task_delete(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R { ok_of(crate::tasks::delete(State(state), u.me, Path(id)).await) }

async fn task_move(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let column = need(&b, "columnId")?;
    let position = js_number(b.get("position")).filter(|p| p.is_finite()).ok_or_else(|| V1Err::bad("Invalid position"))?;
    ok_of(crate::boards::move_task(State(state), u.me, Path(id), de(json!({ "columnId": column, "position": position }))?).await)
}

async fn task_comment(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let text = need(&body(&b, 65_536)?, "body")?;
    ok_of(crate::tasks::add_comment(State(state), u.me, Path(id), de(json!({ "body": text }))?).await)
}

async fn task_check_add(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let text = need(&body(&b, 65_536)?, "text")?;
    ok_of(crate::tasks::add_check(State(state), u.me, Path(id), de(json!({ "text": text }))?).await)
}

async fn check_toggle(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let Some(done) = body(&b, 65_536)?.get("done").and_then(Value::as_bool) else { return Err(V1Err::bad("done must be true or false")) };
    ok_of(crate::tasks::toggle_check(State(state), u.me, Path(id), de(json!({ "done": done }))?).await)
}

async fn check_delete(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R { ok_of(crate::tasks::delete_check(State(state), u.me, Path(id)).await) }

// ───────────── Timesheet ─────────────

async fn sheet_cell(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let (task, date) = (need(&b, "taskId")?, need(&b, "date")?);
    let seconds = js_number(b.get("seconds")).filter(|s| s.is_finite() && s.fract() == 0.0).map(|s| s as i64).unwrap_or(-1);
    ok_of(crate::sheet::day_total(State(state), u.me, Bytes::from(json!({ "taskId": task, "date": date, "seconds": seconds }).to_string())).await)
}

async fn sheet_entry_add(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let (task, date) = (need(&b, "taskId")?, need(&b, "date")?);
    let hours = js_number(b.get("hours")).unwrap_or(f64::NAN);
    if !hours.is_finite() { return Err(V1Err::bad("Expected number, received nan")); }
    let mut v = json!({ "taskId": task, "date": date, "hours": hours });
    if let Some(n) = b.get("note").and_then(Value::as_str).filter(|n| !n.is_empty()) { v["note"] = json!(n); }
    ok_of(crate::sheet::add_manual(State(state), u.me, Bytes::from(v.to_string())).await)
}

async fn sheet_entry_billable(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let Some(billable) = body(&b, 65_536)?.get("billable").and_then(Value::as_bool) else { return Err(V1Err::bad("billable must be true or false")) };
    ok_of(crate::sheet::set_billable(State(state), u.me, Path(id), Bytes::from(json!({ "billable": billable }).to_string())).await)
}

async fn sheet_entry_delete(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R { ok_of(crate::sheet::delete_entry(State(state), u.me, Path(id)).await) }

fn parse_ymd(s: &str) -> Option<chrono::NaiveDate> {
    (s.len() == 10).then(|| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).flatten()
}

/// assertPeriodOpen(): weeks in a pay period closed for payroll can't change.
async fn period_open(state: &Shared, week: chrono::NaiveDate) -> Result<(), V1Err> {
    if crate::sheet::closed_at(state, crate::shared::period_start(week)).await?.is_some() { return Err(V1Err::bad("This pay period is closed for payroll")); }
    Ok(())
}

/// submitTimesheet(week): one week (the native app's own flow; the web submits whole pay periods).
async fn sheet_submit(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let week = need(&body(&b, 65_536)?, "week")?;
    let day = parse_ymd(&week).ok_or_else(|| V1Err::bad("Invalid week"))?;
    let ws = crate::shared::week_start(day);
    period_open(&state, ws).await?;
    let start = crate::shared::local_midnight(ws);
    let current: Option<String> = sqlx::query_scalar(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = $2"#).bind(&u.me.id).bind(start).fetch_optional(&state.db).await?;
    if matches!(current.as_deref(), Some("APPROVED") | Some("SUBMITTED")) { return done(); }
    if ws > crate::shared::local_date(util::now()) + chrono::Duration::days(7) { return Err(V1Err::bad("You can't submit a future week")); }
    let now = util::now();
    let iso = ws.format("%Y-%m-%d").to_string();
    // selfApproves(): owners' own time needs no approval (as the web's pay-period submit).
    if u.me.role == "ADMIN" {
        sqlx::query(r#"insert into "Timesheet" (id, "userId", "weekStart", status, "submittedAt", "reviewedAt", "reviewedById") values ($1, $2, $3, 'APPROVED', $4, $4, $2)
            on conflict ("userId", "weekStart") do update set status = 'APPROVED', "submittedAt" = $4, "reviewNote" = null, "reviewedAt" = $4, "reviewedById" = $2"#)
            .bind(util::new_id()).bind(&u.me.id).bind(start).bind(now).execute(&state.db).await?;
        crate::shared::audit(&state.db, "TIMESHEET_SELF_APPROVED", "APPROVALS", Some((&u.me.id, &u.me.name)), Some((&u.me.id, &u.me.name)), Some(&format!("week of {iso}"))).await;
        return done();
    }
    sqlx::query(r#"insert into "Timesheet" (id, "userId", "weekStart", status, "submittedAt") values ($1, $2, $3, 'SUBMITTED', $4)
        on conflict ("userId", "weekStart") do update set status = 'SUBMITTED', "submittedAt" = $4, "reviewNote" = null, "reviewedAt" = null, "reviewedById" = null"#)
        .bind(util::new_id()).bind(&u.me.id).bind(start).bind(now).execute(&state.db).await?;
    let to = crate::sheet::reviewers_for(&state, &u.me.id).await?;
    crate::shared::notify(&state.db, &to, crate::shared::Notify {
        kind: "TIMESHEET_SUBMITTED", title: format!("{} submitted a timesheet", u.me.name), body: Some(format!("Week of {iso}")),
        href: "/timesheet?tab=approvals".into(), actor_name: Some(u.me.name.clone()),
    }, Some(&u.me.id)).await?;
    done()
}

/// Manager decision on a submitted week: { action: "approve" | "reject" | "reopen", note? }.
async fn sheet_review(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let note = b.get("note").and_then(Value::as_str).map(str::to_string);
    let decision = match b.get("action").and_then(Value::as_str) {
        Some("approve") => "APPROVED",
        Some("reject") => "REJECTED",
        Some("reopen") => return ok_of(crate::sheet::reopen(State(state), u.me, Path(id)).await),
        _ => return Err(V1Err::bad("Unknown action")),
    };
    if !u.me.privileged() { return Err(V1Err::bad("Only managers can review timesheets")); }
    let sheet: Option<(String, NaiveDateTime, String)> = sqlx::query_as(r#"select "userId", "weekStart", status from "Timesheet" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((owner, week, status)) = sheet.filter(|s| s.2 == "SUBMITTED") else { return Err(V1Err::bad("Timesheet is not awaiting review")) };
    let _ = status;
    if !crate::sheet::can_review(&state, &u.me, &owner).await? { return Err(V1Err::bad("Only this person's manager or an owner can review their timesheet")); }
    let week_day = crate::shared::local_date(week);
    period_open(&state, week_day).await?;
    let note: Option<String> = note.map(|n| n.chars().take(500).collect()).filter(|n: &String| !n.is_empty());
    let r = sqlx::query(r#"update "Timesheet" set status = $2, "reviewedById" = $3, "reviewedAt" = $4, "reviewNote" = $5 where id = $1 and status = 'SUBMITTED'"#)
        .bind(&id).bind(decision).bind(&u.me.id).bind(util::now()).bind(&note).execute(&state.db).await?;
    if r.rows_affected() != 1 { return Err(V1Err::bad("Timesheet is not awaiting review")); }
    let iso = week_day.format("%Y-%m-%d").to_string();
    crate::shared::notify(&state.db, &[Some(owner)], crate::shared::Notify {
        kind: if decision == "APPROVED" { "TIMESHEET_APPROVED" } else { "TIMESHEET_REJECTED" },
        title: format!("{} {} your timesheet", u.me.name, if decision == "APPROVED" { "approved" } else { "sent back" }),
        body: Some(note.unwrap_or_else(|| format!("Week of {iso}"))), href: format!("/timesheet?week={iso}"), actor_name: Some(u.me.name.clone()),
    }, None).await?;
    done()
}

// ───────────── Chat ─────────────

async fn chat_on(state: &Shared) -> Result<(), V1Err> {
    if !crate::chat::chat_on(&state.db).await? { return Err(V1Err::bad("Chat is turned off for this workspace.")); }
    Ok(())
}

async fn chat_create(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let mut v = json!({ "name": b.get("name").and_then(Value::as_str).unwrap_or(""), "isPrivate": b.get("isPrivate") == Some(&Value::Bool(true)) });
    if let Some(t) = b.get("topic").and_then(Value::as_str).filter(|t| !t.is_empty()) { v["topic"] = json!(t); }
    let r = crate::chat::create_channel(State(state), crate::chat::ChatMe(u.me), de(v)?).await?;
    out(json!({ "channelId": r.0.get("id").cloned().unwrap_or(Value::Null) }))
}

async fn chat_direct(State(state): State<Shared>, u: V1, b: Bytes) -> R {
    let user = need(&body(&b, 65_536)?, "userId")?;
    let known: Option<(String,)> = sqlx::query_as(r#"select id from "User" where id = $1 and active"#).bind(&user).fetch_optional(&state.db).await?;
    if known.is_none() { return Err(V1Err::bad("Unknown user")); }
    let r = crate::chat::direct(State(state), crate::chat::ChatMe(u.me), de(json!({ "userId": user }))?).await?;
    out(json!({ "channelId": r.0.get("id").cloned().unwrap_or(Value::Null) }))
}

/// Send a text message: chat on, the sender can open the channel, 15 per 10 s, posting joins, mentions / DMs notify.
async fn chat_send(State(state): State<Shared>, u: V1, Path(id): Path<String>, b: Bytes) -> R {
    chat_on(&state).await?;
    let b = body(&b, 65_536)?;
    let text: String = b.get("body").and_then(Value::as_str).unwrap_or("").trim().chars().take(4000).collect();
    if text.is_empty() { return Err(V1Err::bad("Write a message first.")); }
    if crate::chat::can_access(&state.db, &u.me, &id).await?.is_none() { return Err(V1Err::bad("You can't post in this channel.")); }
    let mut v = json!({ "body": text });
    if let Some(p) = b.get("parentId").and_then(Value::as_str) {
        let row: Option<(String, Option<String>)> = sqlx::query_as(r#"select "channelId", "parentId" from "Message" where id = $1"#).bind(p).fetch_optional(&state.db).await?;
        if !matches!(&row, Some((c, None)) if *c == id) { return Err(V1Err::bad("That thread no longer exists.")); }
        v["parentId"] = json!(p);
    }
    let msg = crate::chat::send(State(state), crate::chat::ChatMe(u.me), Path(id), de(v)?).await?.0;
    out(json!({ "message": reads::next_message(msg) }))
}

async fn chat_read(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R { ok_of(crate::chat::read(State(state), crate::chat::ChatMe(u.me), Path(id)).await) }

async fn chat_search(State(state): State<Shared>, u: V1, Query(q): Query<HashMap<String, String>>) -> R {
    let term = q.get("q").cloned().unwrap_or_default();
    let r = crate::chat::search(State(state), crate::chat::ChatMe(u.me), Query(serde_json::from_value(json!({ "q": term })).map_err(|_| V1Err::bad("Invalid input"))?)).await?;
    out(json!({ "results": r.0 }))
}

async fn chat_thread(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R {
    match crate::chat::thread(State(state), crate::chat::ChatMe(u.me), Path(id)).await {
        Ok(Json(Value::Null)) => Err(V1Err::not_found()),
        Ok(Json(mut v)) => {
            if let Some(p) = v.get_mut("parent") { *p = reads::next_message(p.take()); }
            if let Some(Value::Array(list)) = v.get_mut("replies") { for m in list.iter_mut() { *m = reads::next_message(m.take()); } }
            out(v)
        }
        Err(e) if e.0 == StatusCode::NOT_FOUND => Err(V1Err::not_found()),
        Err(e) => Err(e.into()),
    }
}

// ───────────── Contracts ─────────────

fn contract_input(b: &Map<String, Value>, id: Option<String>) -> Value {
    let signers: Vec<Value> = b.get("signers").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter().map(|s| json!({ "name": s["name"].as_str().unwrap_or(""), "email": s["email"].as_str().unwrap_or("") })).collect();
    json!({
        "id": id, "title": b.get("title").and_then(Value::as_str).unwrap_or(""), "body": b.get("body").and_then(Value::as_str).unwrap_or(""),
        "sequential": b.get("sequential") == Some(&Value::Bool(true)), "signers": signers,
    })
}

/// Create a draft: { title, body, sequential, signers: [{ name, email }] }.
async fn contract_create(State(state): State<Shared>, u: V1, headers: HeaderMap, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let r = crate::contracts::editor::save(State(state), u.me, headers, de(contract_input(&b, None))?).await?;
    out(json!({ "id": r.0.get("id").cloned().unwrap_or(Value::Null) }))
}

/// Replace a draft's content (drafts only, owner only — enforced by the editor's save).
async fn contract_update(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>, b: Bytes) -> R {
    let b = body(&b, 65_536)?;
    let r = crate::contracts::editor::save(State(state), u.me, headers, de(contract_input(&b, Some(id)))?).await?;
    out(json!({ "id": r.0.get("id").cloned().unwrap_or(Value::Null) }))
}

/// deleteDraft(): only your own drafts.
async fn contract_delete(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R {
    let c: Option<(String, String)> = sqlx::query_as(r#"select "createdById", status from "Contract" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    if !matches!(&c, Some((by, st)) if *by == u.me.id && st == "DRAFT") { return Err(V1Err::bad("Only your own drafts can be deleted")); }
    ok_of(crate::contracts::delete(State(state), u.me, Path(id)).await)
}

/// The sealed PDF, for the owner, managers and the contract's signers.
async fn contract_pdf(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R {
    let c: Option<(String, String, Option<Vec<u8>>, bool)> = sqlx::query_as(
        r#"select c.title, c."createdById", c."finalPdf", exists(select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $2) from "Contract" c where c.id = $1"#,
    ).bind(&id).bind(&u.me.id).fetch_optional(&state.db).await?;
    match c {
        Some((title, by, Some(pdf), signer)) if by == u.me.id || u.me.privileged() || signer => Ok(crate::contracts::pdf::pdf_response(pdf, &title, &id, "signed", false)),
        _ => Err(V1Err::not_found()),
    }
}

async fn contract_send(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>) -> R {
    ok_of(crate::contracts::send(State(state), u.me, headers, Path(id)).await)
}
async fn contract_finalize(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>) -> R {
    ok_of(crate::contracts::sealing::finalize(State(state), u.me, headers, Path(id)).await)
}
async fn contract_void(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>, b: Bytes) -> R {
    let reason = body(&b, 65_536)?.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
    ok_of(crate::contracts::void(State(state), u.me, headers, Path(id), de(json!({ "reason": reason }))?).await)
}

/// mySignerToken(): the native app signs by contract, never by token.
async fn my_token(state: &Shared, u: &V1, contract: &str) -> Result<String, V1Err> {
    let t: Option<String> = sqlx::query_scalar(r#"select token from "Signer" where "contractId" = $1 and "userId" = $2 limit 1"#).bind(contract).bind(&u.me.id).fetch_optional(&state.db).await?;
    t.ok_or_else(|| V1Err::bad("You're not a signer on this contract"))
}

/// Records the view and, for a verified workspace account, authenticates the signer by session.
async fn signing_start(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>) -> R {
    let token = my_token(&state, &u, &id).await?;
    let h = as_session(&state, &u, &headers);
    let r = crate::contracts::signing::view(State(state), h, Path(token)).await?;
    out(r.0)
}

async fn signing_otp(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>) -> R {
    let token = my_token(&state, &u, &id).await?;
    let r = crate::contracts::signing::request_otp(State(state), headers, Path(token)).await?;
    out(json!({ "ok": true, "devCode": r.0.get("devCode").cloned().unwrap_or(Value::Null) }))
}

async fn signing_verify(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>, b: Bytes) -> R {
    let code = body(&b, 65_536)?.get("code").and_then(Value::as_str).unwrap_or("").to_string();
    let token = my_token(&state, &u, &id).await?;
    let r = crate::contracts::signing::verify_otp(State(state), headers, Path(token), de(json!({ "code": code }))?).await?;
    if let Some(e) = r.0.get("error").and_then(Value::as_str) { return Err(V1Err::bad(e)); }
    done()
}

/// { consent, intent, signatureType: "DRAWN" | "TYPED", signatureData: "data:image/png;base64,…", documentHash }.
/// The web adopts the signature on a Preview step first; here both steps run in one call, with the same checks.
async fn signing_sign(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>, b: Bytes) -> R {
    let b = body(&b, 700_000)?;
    let token = my_token(&state, &u, &id).await?;
    let s = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (consent, intent) = (b.get("consent") == Some(&Value::Bool(true)), b.get("intent") == Some(&Value::Bool(true)));
    if !consent { return Err(V1Err::bad("You must agree to use electronic records and signatures")); }
    if !intent { return Err(V1Err::bad("Please confirm you intend to sign")); }
    let preview = crate::contracts::signing::preview(
        State(state.clone()), headers.clone(), Path(token.clone()),
        de(json!({ "signatureType": s("signatureType"), "signatureData": s("signatureData"), "documentHash": s("documentHash") }))?,
    ).await?;
    let hash = preview.0.get("previewHash").cloned().unwrap_or(Value::Null);
    let r = crate::contracts::signing::sign(State(state), headers, Path(token),
        de(json!({ "consent": true, "intent": true, "documentHash": s("documentHash"), "previewHash": hash }))?).await;
    ok_of(r)
}

async fn signing_decline(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>, b: Bytes) -> R {
    let reason = body(&b, 65_536)?.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
    let token = my_token(&state, &u, &id).await?;
    ok_of(crate::contracts::signing::decline(State(state), headers, Path(token), de(json!({ "reason": reason }))?).await)
}

/// remindSigner(signerId): owners only, 6 hours apart, only while it's out for signature.
async fn signer_remind(State(state): State<Shared>, u: V1, headers: HeaderMap, Path(id): Path<String>) -> R {
    let db = &state.db;
    type S = (String, String, String, Option<String>, String, String, Option<NaiveDateTime>, String, String);
    let s: Option<S> = sqlx::query_as(
        r#"select s.id, s."contractId", s.email, s."userId", s.token, s.status, s."lastRemindedAt", c.status, c.title from "Signer" s join "Contract" c on c.id = s."contractId" where s.id = $1"#,
    ).bind(&id).fetch_optional(db).await?;
    if u.me.role != "ADMIN" { return Err(V1Err::bad("Only owners can send reminders.")); }
    let Some((sid, contract, email, user_id, token, status, last, c_status, title)) = s else { return Err(V1Err::bad("Not found")) };
    if c_status != "SENT" || status == "SIGNED" { return done(); }
    if last.is_some_and(|t| util::now() - t < chrono::Duration::hours(6)) {
        return Err(V1Err::bad("A reminder was sent recently. You can remind again 6 hours after the last one."));
    }
    sqlx::query(r#"update "Signer" set "lastRemindedAt" = $2 where id = $1"#).bind(&sid).bind(util::now()).execute(db).await?;
    // inviteSigner(…, reminder): the email with the signing link, then the in-app notice.
    let signer_name: String = sqlx::query_scalar(r#"select name from "Signer" where id = $1"#).bind(&sid).fetch_one(db).await?;
    if let Err(e) = crate::mail_contracts::signer_invite(db, &sid, &signer_name, &email, &token, &title, &u.me.name, true).await {
        eprintln!("[v1] signer reminder email failed: {e}");
    }
    crate::shared::notify(db, &[user_id], crate::shared::Notify {
        kind: "SIGN_REQUEST", title: format!("{} reminds you to sign “{title}”", u.me.name), body: None, href: format!("/sign/{token}"), actor_name: Some(u.me.name.clone()),
    }, None).await?;
    crate::contracts::append_event(db, &contract, "REMINDED", &format!("{} <{}>", u.me.name, u.email), Some(&format!("reminder to {email}")), &crate::contracts::meta(&headers)).await?;
    done()
}

// ───────────── Calendar feed (.ics) ─────────────

fn ics_esc(s: &str) -> String { s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace('\n', "\\n") }
fn ics_day(d: NaiveDateTime) -> String { d.format("%Y%m%d").to_string() }
fn ics_stamp(d: NaiveDateTime) -> String { d.format("%Y%m%dT%H%M%SZ").to_string() }
/// RFC 5545 line folding at 75 octets (approximated by characters).
fn ics_fold(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= 74 { return line.to_string(); }
    chars.chunks(73).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("\r\n ")
}

fn plain(status: StatusCode, text: &'static str) -> Response { (status, text).into_response() }

/// Personal calendar feed for calendar apps: the unguessable token in the URL is the credential (only its SHA-256
/// is stored). Read-only: the owner's own tasks with a due date and their approved time off.
async fn calendar(State(state): State<Shared>, headers: HeaderMap, Path(raw): Path<String>) -> Response {
    match calendar_feed(&state, &headers, &raw).await {
        Ok(r) => r,
        Err(e) => { eprintln!("[calendar] {}", e.1); plain(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong") }
    }
}

async fn calendar_feed(state: &Shared, headers: &HeaderMap, raw: &str) -> Result<Response, ApiError> {
    use sha2::Digest;
    let token = raw.strip_suffix(".ics").unwrap_or(raw);
    if util::hit(&format!("calfeed-ip:{}", client_ip(headers)), 60, 600).is_err() { return Ok(plain(StatusCode::TOO_MANY_REQUESTS, "Too many requests")); }
    let shape = (20..=64).contains(&token.len()) && token.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    let gone = || plain(StatusCode::NOT_FOUND, "Not found");
    if !shape { return Ok(gone()); }
    let on = crate::settings_account::read_setting(&state.db, "integrations.calendar").await?.and_then(|v| v["on"].as_bool()).unwrap_or(false);
    if !on { return Ok(gone()); }
    let hash: String = sha2::Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let row: Option<(String, String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select id, "userId", "lastUsedAt" from "CalendarFeedToken" where "tokenHash" = $1 and "revokedAt" is null limit 1"#)
        .bind(&hash).fetch_optional(&state.db).await?;
    let Some((tid, uid, last)) = row else { return Ok(gone()) };
    let user: Option<(bool, String)> = sqlx::query_as(r#"select active, role from "User" where id = $1"#).bind(&uid).fetch_optional(&state.db).await?;
    if !matches!(&user, Some((true, role)) if role != "CLIENT") { return Ok(gone()); }
    let now = util::now();
    if last.is_none_or(|t| now - t > chrono::Duration::hours(1)) {
        sqlx::query(r#"update "CalendarFeedToken" set "lastUsedAt" = $2 where id = $1"#).bind(&tid).bind(now).execute(&state.db).await?;
    }
    let modules = crate::settings_account::modules(&state.db).await?;
    let since = now - chrono::Duration::days(60);
    let tasks: Vec<(String, String, NaiveDateTime, NaiveDateTime, String, String, String)> = if modules["boards"] == true {
        sqlx::query_as(r#"select t.id, t.title, t."dueDate", t."updatedAt", t."boardId", b.name, c.name from "Task" t join "Board" b on b.id = t."boardId" join "Column" c on c.id = t."columnId"
            where t."archivedAt" is null and t."assigneeId" = $1 and t."dueDate" >= $2 and b."archivedAt" is null order by t."dueDate" limit 500"#)
            .bind(&uid).bind(since).fetch_all(&state.db).await?
    } else { vec![] };
    let leave: Vec<(String, String, NaiveDateTime, NaiveDateTime, Option<NaiveDateTime>, NaiveDateTime)> = if modules["time"] == true {
        sqlx::query_as(r#"select id, type, "startDate", "endDate", "reviewedAt", "createdAt" from "TimeOff" where "userId" = $1 and status = 'APPROVED' and "endDate" >= $2 limit 200"#)
            .bind(&uid).bind(since).fetch_all(&state.db).await?
    } else { vec![] };
    let base = util::app_url();
    let stamp = ics_stamp(now);
    let mut lines: Vec<String> = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Omnexiar//Calendar feed//EN", "CALSCALE:GREGORIAN", "METHOD:PUBLISH", "X-WR-CALNAME:Omnexiar", "X-PUBLISHED-TTL:PT1H"]
        .iter().map(|s| s.to_string()).collect();
    for (id, title, due, updated, board_id, board, column) in &tasks {
        lines.extend([
            "BEGIN:VEVENT".into(), format!("UID:task-{id}@omnexiar"), format!("DTSTAMP:{stamp}"), format!("LAST-MODIFIED:{}", ics_stamp(*updated)),
            format!("DTSTART;VALUE=DATE:{}", ics_day(*due)), format!("DTEND;VALUE=DATE:{}", ics_day(*due + chrono::Duration::days(1))),
            format!("SUMMARY:{}", ics_esc(&format!("Due: {title}"))), format!("DESCRIPTION:{}", ics_esc(&format!("{board} · {column}"))),
            format!("URL:{base}/boards/{board_id}?task={id}"), "TRANSP:TRANSPARENT".into(), "END:VEVENT".into(),
        ]);
    }
    for (id, kind, start, end, reviewed, created) in &leave {
        let summary = match kind.as_str() { "ANNUAL" => "Annual leave", "SICK" => "Sick leave", "UNPAID" => "Unpaid leave", _ => "Time off" };
        lines.extend([
            "BEGIN:VEVENT".into(), format!("UID:timeoff-{id}@omnexiar"), format!("DTSTAMP:{stamp}"), format!("LAST-MODIFIED:{}", ics_stamp(reviewed.unwrap_or(*created))),
            format!("DTSTART;VALUE=DATE:{}", ics_day(*start)), format!("DTEND;VALUE=DATE:{}", ics_day(*end + chrono::Duration::days(1))),
            format!("SUMMARY:{}", ics_esc(summary)), format!("URL:{base}/timesheet"), "TRANSP:OPAQUE".into(), "END:VEVENT".into(),
        ]);
    }
    lines.push("END:VCALENDAR".into());
    let text = lines.iter().map(|l| ics_fold(l)).collect::<Vec<_>>().join("\r\n") + "\r\n";
    Ok((
        [(header::CONTENT_TYPE, "text/calendar; charset=utf-8"), (header::CACHE_CONTROL, "private, no-store"), (header::HeaderName::from_static("x-robots-tag"), "noindex")],
        text,
    ).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_round_trip_and_audience() {
        let key = b"local-auth-secret-for-mfa-tests-0123456789";
        let now = Utc::now().timestamp();
        let t = jwt_sign(key, &json!({ "sub": "u1", "ver": 3, "iss": "omnexiar", "aud": NATIVE_AUD, "iat": now, "exp": now + 60 }));
        let c = jwt_verify(key, &t, NATIVE_AUD).unwrap();
        assert_eq!(c["sub"], "u1");
        assert!(jwt_verify(key, &t, "omnexiar").is_none(), "a native token is not a web session");
        assert!(jwt_verify(b"another-secret-another-secret-another", &t, NATIVE_AUD).is_none());
        let old = jwt_sign(key, &json!({ "sub": "u1", "iss": "omnexiar", "aud": NATIVE_AUD, "exp": now - 1 }));
        assert!(jwt_verify(key, &old, NATIVE_AUD).is_none());
        // Same bytes as jose's SignJWT(...).setProtectedHeader({ alg: "HS256" }).
        assert!(t.starts_with("eyJhbGciOiJIUzI1NiJ9."));
    }

    #[test]
    fn ics_helpers() {
        assert_eq!(ics_esc("a;b,c\\d\ne"), "a\\;b\\,c\\\\d\\ne");
        let long = "x".repeat(150);
        let folded = ics_fold(&long);
        assert_eq!(folded.split("\r\n ").map(|p| p.len()).collect::<Vec<_>>(), vec![73, 73, 4]);
        assert_eq!(ics_fold("short"), "short");
    }

    #[test]
    fn numbers_like_js() {
        assert_eq!(js_number(Some(&json!("2.5"))), Some(2.5));
        assert_eq!(js_number(Some(&json!("abc"))), None);
        assert_eq!(js_number(None), None);
        assert_eq!(js_number(Some(&json!(true))), Some(1.0));
    }
}
