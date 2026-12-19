//! Sign-in, the session cookie and the signed-in person (`Me`).
//! Same rules as src/lib/login-core.ts: 5 wrong passwords lock the email for 15 minutes (for known and unknown
//! addresses alike), every failure takes at least 700 ms, and the copy matches the current sign-in screen.
use crate::{ApiError, Shared};
use axum::{
    extract::{FromRequestParts, State},
    http::{request::Parts, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chrono::{NaiveDateTime, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use std::{collections::HashMap, sync::Mutex, sync::OnceLock, time::Instant};

const COOKIE: &str = "omx_session";
const SESSION_DAYS: i64 = 7;
const MAX_FAILED: u32 = 5;
const LOCK_MINUTES: i64 = 15;
const LOGIN_FLOOR_MS: u64 = 700;

// ---------- session cookie: base64(uid.version.expiry) + "." + base64(hmac) ----------

fn sign(secret: &[u8], payload: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    mac.update(payload.as_bytes());
    B64.encode(mac.finalize().into_bytes())
}

fn make_token(secret: &[u8], uid: &str, version: i32) -> String {
    let exp = Utc::now().timestamp() + SESSION_DAYS * 86_400;
    let payload = B64.encode(format!("{uid}.{version}.{exp}"));
    let sig = sign(secret, &payload);
    format!("{payload}.{sig}")
}

fn read_token(secret: &[u8], token: &str) -> Option<(String, i32)> {
    let (payload, sig) = token.split_once('.')?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
    mac.update(payload.as_bytes());
    mac.verify_slice(&B64.decode(sig).ok()?).ok()?;
    let raw = String::from_utf8(B64.decode(payload).ok()?).ok()?;
    let mut it = raw.rsplitn(3, '.');
    let exp: i64 = it.next()?.parse().ok()?;
    let version: i32 = it.next()?.parse().ok()?;
    let uid = it.next()?.to_string();
    (exp > Utc::now().timestamp()).then_some((uid, version))
}

fn session_cookie(state: &Shared, value: String, max_age_days: i64) -> Cookie<'static> {
    Cookie::build((COOKIE, value))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(state.secure_cookie)
        .max_age(time_duration(max_age_days))
        .build()
}

fn time_duration(days: i64) -> time::Duration {
    time::Duration::days(days)
}

// ---------- the signed-in person ----------

#[derive(Serialize, Clone)]
pub struct Me {
    pub id: String,
    pub name: String,
    pub role: String,
    pub title: Option<String>,
}
impl Me {
    /// ADMIN and MANAGER see and edit every board (src/lib/board-access.ts).
    pub fn privileged(&self) -> bool { self.role == "ADMIN" || self.role == "MANAGER" }
}

fn signed_out() -> ApiError { ApiError(StatusCode::UNAUTHORIZED, "Sign in to continue.".into()) }

impl FromRequestParts<Shared> for Me {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        me_from(&parts.headers, state).await
    }
}

/// The signed-in workspace user on a page anyone can open (the signing page), or None.
pub async fn optional_me(headers: &axum::http::HeaderMap, state: &Shared) -> Option<Me> {
    me_from(headers, state).await.ok()
}

async fn me_from(headers: &axum::http::HeaderMap, state: &Shared) -> Result<Me, ApiError> {
    {
        let jar = CookieJar::from_headers(headers);
        let token = jar.get(COOKIE).ok_or_else(signed_out)?;
        let (uid, version) = read_token(&state.secret, token.value()).ok_or_else(signed_out)?;
        let row: Option<(String, String, String, Option<String>, bool, i32, Option<NaiveDateTime>)> = sqlx::query_as(
            r#"select id, name, role, title, active, "sessionVersion", "totpEnabledAt" from "User" where id = $1"#,
        )
        .bind(&uid)
        .fetch_optional(&state.db)
        .await?;
        match row {
            // A changed sessionVersion (password reset, "sign out everywhere") ends this session too.
            Some((id, name, role, title, true, v, None)) if v == version && role != "CLIENT" => Ok(Me { id, name, role, title }),
            _ => Err(signed_out()),
        }
    }
}

/// A signed-in client-portal user (role CLIENT) whose organisation still has access (getPortalUser). Staff routes keep
/// using `Me`, which treats client accounts as signed out.
#[derive(Serialize, Clone)]
pub struct ClientMe {
    pub id: String,
    pub name: String,
    pub email: String,
    pub title: Option<String>,
    #[serde(rename = "orgId")]
    pub org_id: String,
    #[serde(rename = "orgName")]
    pub org_name: String,
}
impl FromRequestParts<Shared> for ClientMe {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        client_from(&parts.headers, state).await
    }
}

async fn client_from(headers: &axum::http::HeaderMap, state: &Shared) -> Result<ClientMe, ApiError> {
    let jar = CookieJar::from_headers(headers);
    let token = jar.get(COOKIE).ok_or_else(signed_out)?;
    let (uid, version) = read_token(&state.secret, token.value()).ok_or_else(signed_out)?;
    let row: Option<(String, String, String, Option<String>, String, String)> = sqlx::query_as(
        r#"select u.id, u.name, u.email, u.title, o.id, o.name from "User" u join "ClientOrg" o on o.id = u."clientOrgId"
           where u.id = $1 and u.role = 'CLIENT' and u.active and u."sessionVersion" = $2 and (o."accessEndsAt" is null or o."accessEndsAt" > now() at time zone 'utc')"#,
    )
    .bind(&uid)
    .bind(version)
    .fetch_optional(&state.db)
    .await?;
    let (id, name, email, title, org_id, org_name) = row.ok_or_else(signed_out)?;
    Ok(ClientMe { id, name, email, title, org_id, org_name })
}

/// GET /api/me — staff, or a client user (role CLIENT, with their organisation).
pub async fn me(State(state): State<Shared>, headers: axum::http::HeaderMap) -> Result<Json<serde_json::Value>, ApiError> {
    if let Ok(m) = me_from(&headers, &state).await {
        // The menu needs these (lib/nav.ts navOrder): a contractor's Finance is their own invoices; Finance is for pay viewers.
        let subk: bool = sqlx::query_scalar(r#"select exists(select 1 from "Subcontractor" where "userId" = $1 and "endedAt" is null)"#)
            .bind(&m.id).fetch_one(&state.db).await.unwrap_or(false);
        let see_pay = m.role == "ADMIN" || m.role == "FINANCE";
        let mut v = serde_json::to_value(m).unwrap_or_default();
        v["subcontractor"] = json!(subk);
        v["seePay"] = json!(see_pay);
        return Ok(Json(v));
    }
    let c = client_from(&headers, &state).await?;
    Ok(Json(json!({ "id": c.id, "name": c.name, "role": "CLIENT", "title": c.title, "orgName": c.org_name })))
}

// ---------- sign in / out ----------

/// Wrong-password counts per submitted email (known or not), so a lock can't reveal which accounts exist.
#[derive(Default)]
pub struct LoginGuard(Mutex<HashMap<String, (u32, i64, Option<i64>)>>);

impl LoginGuard {
    fn locked_until(&self, email: &str) -> Option<i64> {
        let m = self.0.lock().unwrap();
        m.get(email).and_then(|(_, _, until)| *until).filter(|u| *u > Utc::now().timestamp())
    }
    /// Counts a failure; returns (failures in the window, lock end if this one locked it).
    fn fail(&self, email: &str) -> (u32, Option<i64>) {
        let now = Utc::now().timestamp();
        let mut m = self.0.lock().unwrap();
        let e = m.entry(email.to_string()).or_insert((0, now, None));
        if now - e.1 > LOCK_MINUTES * 60 {
            *e = (0, now, None);
        }
        e.0 += 1;
        if e.0 >= MAX_FAILED {
            let until = now + LOCK_MINUTES * 60;
            *e = (0, now, Some(until));
            return (MAX_FAILED, Some(until));
        }
        (e.0, None)
    }
    fn clear(&self, email: &str) { self.0.lock().unwrap().remove(email); }
}

fn dummy_hash() -> &'static str {
    static H: OnceLock<String> = OnceLock::new();
    H.get_or_init(|| bcrypt::hash(format!("timing-equaliser-{}", rand::random::<u64>()), 12).unwrap())
}

#[derive(Deserialize)]
pub struct LoginBody {
    email: String,
    password: String,
}

async fn workspace_clock(state: &Shared, unix: i64) -> String {
    let tz: Option<(String,)> = sqlx::query_as(r#"select timezone from "Company" where id = 'company'"#)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let tz: chrono_tz::Tz = tz.and_then(|(t,)| t.parse().ok()).unwrap_or(chrono_tz::Europe::London);
    let at = chrono::DateTime::from_timestamp(unix, 0).unwrap().with_timezone(&tz);
    at.format("%-I:%M %p").to_string()
}

fn alert(status: StatusCode, title: String, detail: String, locked: bool) -> Response {
    let error = format!("{title}. {detail}");
    (status, Json(json!({ "error": error, "title": title, "detail": detail, "locked": locked }))).into_response()
}

async fn locked_error(state: &Shared, until: i64) -> Response {
    let title = format!("Sign-in is locked until {}", workspace_clock(state, until).await);
    let detail = format!("Too many wrong passwords for this email. Wait {LOCK_MINUTES} minutes or reset your password now.");
    alert(StatusCode::TOO_MANY_REQUESTS, title, detail, true)
}

fn wrong_error(left: u32) -> Response {
    let tries = format!("{left} more wrong {}", if left == 1 { "try" } else { "tries" });
    alert(
        StatusCode::UNAUTHORIZED,
        "That email or password isn’t right".into(),
        format!("Check it and try again. After {tries}, sign-in locks for {LOCK_MINUTES} minutes."),
        false,
    )
}

pub async fn login(State(state): State<Shared>, jar: CookieJar, Json(body): Json<LoginBody>) -> Response {
    let started = Instant::now();
    let email: String = body.email.trim().to_lowercase().chars().take(254).collect();
    let password: String = body.password.chars().take(200).collect();
    let slow = |r: Response| async move {
        let floor = std::time::Duration::from_millis(LOGIN_FLOOR_MS + rand::random::<u64>() % 120);
        if let Some(wait) = floor.checked_sub(started.elapsed()) {
            tokio::time::sleep(wait).await;
        }
        r
    };

    if let Some(until) = state.logins.locked_until(&email) {
        return slow(locked_error(&state, until).await).await;
    }
    type Row = (String, String, String, i32, bool, Option<NaiveDateTime>, Option<NaiveDateTime>);
    let user: Option<Row> = match sqlx::query_as(
        r#"select id, "passwordHash", role, "sessionVersion", active, "lockedUntil", "totpEnabledAt" from "User" where email = $1"#,
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await
    {
        Ok(u) => u,
        Err(e) => return ApiError::from(e).into_response(),
    };
    let hash = user.as_ref().map(|u| u.1.clone()).unwrap_or_else(|| dummy_hash().to_string());
    let valid = tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false)).await.unwrap_or(false);

    let now = Utc::now().naive_utc();
    if let Some(until) = user.as_ref().and_then(|u| u.5).filter(|u| *u > now) {
        return slow(locked_error(&state, until.and_utc().timestamp()).await).await;
    }
    let ok = valid && user.as_ref().map(|u| u.4).unwrap_or(false); // deactivated = same answer as a wrong password
    let Some((uid, _, role, version, _, _, totp)) = user.filter(|_| ok) else {
        let (failed, lock) = state.logins.fail(&email);
        let uid: Option<(String,)> = sqlx::query_as(r#"select id from "User" where email = $1"#).bind(&email).fetch_optional(&state.db).await.ok().flatten();
        if let Some((uid,)) = uid {
            let q = match lock {
                Some(until) => sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = $2 where id = $1"#)
                    .bind(uid)
                    .bind(chrono::DateTime::from_timestamp(until, 0).map(|d| d.naive_utc())),
                None => sqlx::query(r#"update "User" set "failedLogins" = $2 where id = $1"#).bind(uid).bind(failed as i32),
            };
            let _ = q.execute(&state.db).await;
        }
        let r = match lock {
            Some(until) => locked_error(&state, until).await,
            None => wrong_error(MAX_FAILED - failed),
        };
        return slow(r).await;
    };
    // Not ported yet, so refused rather than skipped: two-factor sign-in.
    if totp.is_some() {
        return ApiError::forbidden("This account uses two-factor sign-in, which the Rust preview doesn't support yet.").into_response();
    }
    // Client accounts sign in to the portal (the same shell) while their organisation still has access.
    if role == "CLIENT" {
        let ok: Option<(bool,)> = sqlx::query_as(r#"select (o."accessEndsAt" is null or o."accessEndsAt" > now() at time zone 'utc') from "User" u join "ClientOrg" o on o.id = u."clientOrgId" where u.id = $1"#)
            .bind(&uid).fetch_optional(&state.db).await.ok().flatten();
        if !ok.map(|r| r.0).unwrap_or(false) { return slow(wrong_error(MAX_FAILED)).await; }
    }
    state.logins.clear(&email);
    let _ = sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = null, "lastLoginAt" = $2 where id = $1"#)
        .bind(&uid)
        .bind(crate::util::now())
        .execute(&state.db)
        .await;
    let jar = jar.add(session_cookie(&state, make_token(&state.secret, &uid, version), SESSION_DAYS));
    (jar, Json(json!({ "ok": true, "home": if role == "CLIENT" { "/dashboard" } else { "/projects" } }))).into_response()
}

pub async fn logout(State(state): State<Shared>, jar: CookieJar) -> impl IntoResponse {
    (jar.add(session_cookie(&state, String::new(), 0)), Json(json!({ "ok": true })))
}

/// Settings → change password re-issues this device's session at the new version; sign out everywhere clears it.
pub(crate) fn issue_session(state: &Shared, jar: CookieJar, uid: &str, version: i32) -> CookieJar {
    jar.add(session_cookie(state, make_token(&state.secret, uid, version), SESSION_DAYS))
}
pub(crate) fn clear_session(state: &Shared, jar: CookieJar) -> CookieJar {
    jar.add(session_cookie(state, String::new(), 0))
}
