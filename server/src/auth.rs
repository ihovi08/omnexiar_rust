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

pub(crate) const COOKIE: &str = "omx_session";
const SESSION_DAYS: i64 = 7;
pub(crate) const MAX_FAILED: u32 = 5;
pub(crate) const LOCK_MINUTES: i64 = 15;
const LOGIN_FLOOR_MS: u64 = 700;

// ---------- session cookie: base64(uid.version.expiry.2fa) + "." + base64(hmac) ----------
// `2fa` is 1 when the session passed the code step. Accounts with two-factor sign-in only accept sessions that did.

fn sign(secret: &[u8], payload: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    mac.update(payload.as_bytes());
    B64.encode(mac.finalize().into_bytes())
}

pub(crate) fn make_token(secret: &[u8], uid: &str, version: i32, two_factor: bool) -> String {
    let exp = Utc::now().timestamp() + SESSION_DAYS * 86_400;
    let payload = B64.encode(format!("{uid}.{version}.{exp}.{}", u8::from(two_factor)));
    let sig = sign(secret, &payload);
    format!("{payload}.{sig}")
}

fn read_token(secret: &[u8], token: &str) -> Option<(String, i32, bool)> {
    let (payload, sig) = token.split_once('.')?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
    mac.update(payload.as_bytes());
    mac.verify_slice(&B64.decode(sig).ok()?).ok()?;
    let raw = String::from_utf8(B64.decode(payload).ok()?).ok()?;
    let mut it = raw.rsplitn(4, '.');
    let two_factor = match it.next()? { "1" => true, "0" => false, _ => return None };
    let exp: i64 = it.next()?.parse().ok()?;
    let version: i32 = it.next()?.parse().ok()?;
    let uid = it.next()?.to_string();
    (exp > Utc::now().timestamp()).then_some((uid, version, two_factor))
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

/// requireUser(): someone whose role requires two-factor and who hasn't set it up yet can only reach the setup itself
/// (see `MeSetup`); everything else answers 403 and the web app opens /settings?enforce=2fa (lib/auth.ts).
pub const MFA_SETUP_FIRST: &str = "Set up two-factor authentication first";

impl FromRequestParts<Shared> for Me {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        let (me, setup_required) = me_from(&parts.headers, state).await?;
        if setup_required { return Err(ApiError(StatusCode::FORBIDDEN, MFA_SETUP_FIRST.into())); }
        Ok(me)
    }
}

/// requireUser({ allowMfaSetup: true }): the signed-in staff user even while their required two-factor setup is
/// pending (`.1` is true then). Only for Account & security, the two-factor setup and signing out.
pub struct MeSetup(pub Me, pub bool);
impl FromRequestParts<Shared> for MeSetup {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &Shared) -> Result<Self, ApiError> {
        let (me, setup_required) = me_from(&parts.headers, state).await?;
        Ok(MeSetup(me, setup_required))
    }
}

/// The signed-in workspace user on a page anyone can open (the signing page), or None.
pub async fn optional_me(headers: &axum::http::HeaderMap, state: &Shared) -> Option<Me> {
    me_from(headers, state).await.ok().map(|(m, _)| m)
}

/// The staff user and whether their role still needs its two-factor setup (mfaSetupRequired in lib/auth.ts).
pub(crate) async fn me_from(headers: &axum::http::HeaderMap, state: &Shared) -> Result<(Me, bool), ApiError> {
    {
        let jar = CookieJar::from_headers(headers);
        let token = jar.get(COOKIE).ok_or_else(signed_out)?;
        let (uid, version, two_factor) = read_token(&state.secret, token.value()).ok_or_else(signed_out)?;
        let row: Option<(String, String, String, Option<String>, bool, i32, Option<NaiveDateTime>)> = sqlx::query_as(
            r#"select id, name, role, title, active, "sessionVersion", "totpEnabledAt" from "User" where id = $1"#,
        )
        .bind(&uid)
        .fetch_optional(&state.db)
        .await?;
        match row {
            // A changed sessionVersion (password reset, "sign out everywhere") ends this session too.
            // Two-factor accounts only with a session that passed the code step.
            Some((id, name, role, title, true, v, totp)) if v == version && role != "CLIENT" && (totp.is_none() || two_factor) => {
                let setup_required = totp.is_none() && crate::settings_account::mfa_required(&role);
                Ok((Me { id, name, role, title }, setup_required))
            }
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

pub(crate) async fn client_from(headers: &axum::http::HeaderMap, state: &Shared) -> Result<ClientMe, ApiError> {
    let jar = CookieJar::from_headers(headers);
    let token = jar.get(COOKIE).ok_or_else(signed_out)?;
    let (uid, version, two_factor) = read_token(&state.secret, token.value()).ok_or_else(signed_out)?;
    let row: Option<(String, String, String, Option<String>, String, String)> = sqlx::query_as(
        r#"select u.id, u.name, u.email, u.title, o.id, o.name from "User" u join "ClientOrg" o on o.id = u."clientOrgId"
           where u.id = $1 and u.role = 'CLIENT' and u.active and u."sessionVersion" = $2 and (u."totpEnabledAt" is null or $3) and (o."accessEndsAt" is null or o."accessEndsAt" > now() at time zone 'utc')"#,
    )
    .bind(&uid)
    .bind(version)
    .bind(two_factor)
    .fetch_optional(&state.db)
    .await?;
    let (id, name, email, title, org_id, org_name) = row.ok_or_else(signed_out)?;
    Ok(ClientMe { id, name, email, title, org_id, org_name })
}

/// GET /api/me — staff, or a client user (role CLIENT, with their organisation).
pub async fn me(State(state): State<Shared>, headers: axum::http::HeaderMap) -> Result<Json<serde_json::Value>, ApiError> {
    if let Ok((m, setup_required)) = me_from(&headers, &state).await {
        // The menu needs these (lib/nav.ts navOrder): a contractor's Finance is their own invoices; Finance is for pay viewers.
        let subk: bool = sqlx::query_scalar(r#"select exists(select 1 from "Subcontractor" where "userId" = $1 and "endedAt" is null)"#)
            .bind(&m.id).fetch_one(&state.db).await.unwrap_or(false);
        let see_pay = m.role == "ADMIN" || m.role == "FINANCE";
        let mut v = serde_json::to_value(m).unwrap_or_default();
        v["subcontractor"] = json!(subk);
        v["seePay"] = json!(see_pay);
        v["mfaSetupRequired"] = json!(setup_required);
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
    pub(crate) fn locked_until(&self, email: &str) -> Option<i64> {
        let m = self.0.lock().unwrap();
        m.get(email).and_then(|(_, _, until)| *until).filter(|u| *u > Utc::now().timestamp())
    }
    /// Counts a failure; returns (failures in the window, lock end if this one locked it).
    pub(crate) fn fail(&self, email: &str) -> (u32, Option<i64>) {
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
    pub(crate) fn clear(&self, email: &str) { self.0.lock().unwrap().remove(email); }
}

pub(crate) fn dummy_hash() -> &'static str {
    static H: OnceLock<String> = OnceLock::new();
    H.get_or_init(|| bcrypt::hash(format!("timing-equaliser-{}", rand::random::<u64>()), 12).unwrap())
}

#[derive(Deserialize)]
pub struct LoginBody {
    email: String,
    password: String,
}

pub(crate) async fn workspace_clock(state: &Shared, unix: i64) -> String {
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
    // Client accounts sign in to the portal (the same shell) while their organisation still has access.
    if role == "CLIENT" {
        let ok: Option<(bool,)> = sqlx::query_as(r#"select (o."accessEndsAt" is null or o."accessEndsAt" > now() at time zone 'utc') from "User" u join "ClientOrg" o on o.id = u."clientOrgId" where u.id = $1"#)
            .bind(&uid).fetch_optional(&state.db).await.ok().flatten();
        if !ok.map(|r| r.0).unwrap_or(false) { return slow(wrong_error(MAX_FAILED)).await; }
    }
    state.logins.clear(&email);
    // Two-factor accounts get a 10-minute ticket for the code step instead of a session (login-core.ts).
    if totp.is_some() {
        let _ = sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = null where id = $1"#).bind(&uid).execute(&state.db).await;
        let ticket = make_ticket(&state.secret, &uid, version);
        let cookie = Cookie::build((MFA_COOKIE, ticket)).path("/").http_only(true).same_site(SameSite::Lax).secure(state.secure_cookie)
            .max_age(time::Duration::seconds(MFA_TICKET_SECS)).build();
        return slow((jar.add(cookie), Json(json!({ "mfa": true }))).into_response()).await;
    }
    let _ = sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = null, "lastLoginAt" = $2 where id = $1"#)
        .bind(&uid)
        .bind(crate::util::now())
        .execute(&state.db)
        .await;
    let jar = jar.add(session_cookie(&state, make_token(&state.secret, &uid, version, false), SESSION_DAYS));
    (jar, Json(json!({ "ok": true, "home": if role == "CLIENT" { "/dashboard" } else { "/projects" } }))).into_response()
}

// ---------- second step: the code from the authenticator app, or a recovery code ----------

pub(crate) const MFA_COOKIE: &str = "omx_mfa";
const MFA_TICKET_SECS: i64 = 600;

/// Ticket for the code step: base64("mfa.uid.version.expiry.jti") + "." + hmac, so it can't pass as a session token.
fn make_ticket(secret: &[u8], uid: &str, version: i32) -> String {
    let exp = Utc::now().timestamp() + MFA_TICKET_SECS;
    let jti: String = (0..16).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
    let payload = B64.encode(format!("mfa.{uid}.{version}.{exp}.{jti}"));
    let sig = sign(secret, &format!("mfa:{payload}"));
    format!("{payload}.{sig}")
}

/// (uid, version, jti) of a ticket that is genuine and not expired.
fn read_ticket(secret: &[u8], ticket: &str) -> Option<(String, i32, String)> {
    let (payload, sig) = ticket.split_once('.')?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
    mac.update(format!("mfa:{payload}").as_bytes());
    mac.verify_slice(&B64.decode(sig).ok()?).ok()?;
    let raw = String::from_utf8(B64.decode(payload).ok()?).ok()?;
    let rest = raw.strip_prefix("mfa.")?;
    let mut it = rest.rsplitn(4, '.');
    let jti = it.next()?.to_string();
    let exp: i64 = it.next()?.parse().ok()?;
    let version: i32 = it.next()?.parse().ok()?;
    let uid = it.next()?.to_string();
    (exp > Utc::now().timestamp()).then_some((uid, version, jti))
}

/// Attempt counts for the code step (rate-limit.ts count()/hit(): timestamps per key in a sliding window).
#[derive(Default)]
pub struct MfaGuard(Mutex<HashMap<String, Vec<i64>>>);

impl MfaGuard {
    pub(crate) fn count(&self, key: &str, window: i64) -> usize {
        let now = Utc::now().timestamp();
        self.0.lock().unwrap().get(key).map(|v| v.iter().filter(|t| now - **t < window).count()).unwrap_or(0)
    }
    /// Records an attempt; Err(seconds to wait) when `max` were already made in the window.
    pub(crate) fn hit(&self, key: &str, max: usize, window: i64) -> Result<(), i64> {
        let now = Utc::now().timestamp();
        let mut m = self.0.lock().unwrap();
        m.retain(|_, v| v.last().is_some_and(|t| now - *t < 3600));
        let v = m.entry(key.to_string()).or_default();
        v.retain(|t| now - *t < window);
        if v.len() >= max { return Err((v[0] + window - now).max(1)); }
        v.push(now);
        Ok(())
    }
}

pub(crate) fn mfa_keys() -> &'static crate::mfa::Keys {
    static K: OnceLock<crate::mfa::Keys> = OnceLock::new();
    K.get_or_init(crate::mfa::Keys::from_env)
}

pub(crate) fn too_many(wait: i64) -> String {
    if wait < 90 { format!("Too many attempts. Try again in {wait} seconds.") } else { format!("Too many attempts. Try again in {} minutes.", (wait + 59) / 60) }
}

#[derive(Deserialize)]
pub struct MfaBody { code: String }

fn mfa_error(status: StatusCode, msg: &str, restart: bool) -> Response {
    (status, Json(json!({ "error": msg, "restart": restart }))).into_response()
}

/// mfaStep(): at most 5 wrong codes per ticket, 10 attempts per account and 30 per address in 15 minutes.
pub async fn login_mfa(State(state): State<Shared>, jar: CookieJar, headers: axum::http::HeaderMap, Json(body): Json<MfaBody>) -> Response {
    let expired = |jar: CookieJar| {
        let gone = Cookie::build((MFA_COOKIE, "")).path("/").max_age(time::Duration::seconds(0)).build();
        (jar.add(gone), mfa_error(StatusCode::UNAUTHORIZED, "Your sign-in expired. Please enter your password again.", true)).into_response()
    };
    let Some((uid, version, jti)) = jar.get(MFA_COOKIE).and_then(|c| read_ticket(&state.secret, c.value())) else { return expired(jar) };
    let ip = headers.get("x-real-ip").and_then(|v| v.to_str().ok()).unwrap_or("unknown").to_string();
    let ticket_key = format!("mfa-ticket:{jti}");
    if state.mfa.count(&ticket_key, 600) >= 5 {
        return mfa_error(StatusCode::TOO_MANY_REQUESTS, "Too many incorrect codes. Please sign in again.", true);
    }
    for (k, max) in [(format!("mfa-login:acct:{uid}"), 10), (format!("mfa-login:ip:{ip}"), 30)] {
        if let Err(wait) = state.mfa.hit(&k, max, 900) { return mfa_error(StatusCode::TOO_MANY_REQUESTS, &too_many(wait), false); }
    }
    type U = (String, String, String, bool, i32, Option<NaiveDateTime>, Option<String>, Option<i32>);
    let user: Option<U> = sqlx::query_as(r#"select id, name, role, active, "sessionVersion", "totpEnabledAt", "totpSecretEnc", "totpLastStep" from "User" where id = $1"#)
        .bind(&uid).fetch_optional(&state.db).await.ok().flatten();
    let Some((uid, name, role, active, ver, enabled, secret_enc, last_step)) = user else { return expired(jar) };
    if !active || ver != version || enabled.is_none() { return expired(jar); }
    let keys = mfa_keys();
    if keys.is_empty() {
        return mfa_error(StatusCode::SERVICE_UNAVAILABLE, "Two-factor sign-in isn't set up on this server yet. Ask your owner.", false);
    }
    let code: String = body.code.trim().chars().take(20).collect();

    // The authenticator code: each 30 s step works once, even if two requests race.
    let mut ok = false;
    if let Some(base32) = secret_enc.as_deref().and_then(|b| keys.decrypt(b)) {
        if let Some(step) = crate::mfa::verify_totp(&base32, &code, last_step.map(i64::from), Utc::now().timestamp()) {
            let r = sqlx::query(r#"update "User" set "totpLastStep" = $2 where id = $1 and ("totpLastStep" is null or "totpLastStep" < $2)"#)
                .bind(&uid).bind(step as i32).execute(&state.db).await;
            ok = r.map(|r| r.rows_affected() == 1).unwrap_or(false);
        }
    }
    // Otherwise a recovery code, which works once.
    let mut used_recovery = false;
    if !ok && crate::mfa::looks_like_recovery_code(&code) {
        let r = sqlx::query(r#"update "RecoveryCode" set "usedAt" = $3 where "userId" = $1 and "codeHash" = any($2) and "usedAt" is null"#)
            .bind(&uid).bind(keys.recovery_hashes(&code)).bind(crate::util::now()).execute(&state.db).await;
        ok = r.map(|r| r.rows_affected() == 1).unwrap_or(false);
        used_recovery = ok;
    }
    if !ok {
        let _ = state.mfa.hit(&ticket_key, 100, 600);
        crate::shared::audit(&state.db, "SIGN_IN_FAILED", "SECURITY", None, Some((&uid, &name)), Some("wrong two-factor code")).await;
        return mfa_error(StatusCode::UNAUTHORIZED, "That code didn't match. Try the newest code from your app.", false);
    }
    let _ = sqlx::query(r#"update "User" set "failedLogins" = 0, "lockedUntil" = null, "lastLoginAt" = $2 where id = $1"#)
        .bind(&uid).bind(crate::util::now()).execute(&state.db).await;
    let how = if used_recovery { "password + recovery code" } else { "password + two-factor" };
    crate::shared::audit(&state.db, "SIGN_IN", "SECURITY", Some((&uid, &name)), Some((&uid, &name)), Some(how)).await;
    if used_recovery {
        let left: i64 = sqlx::query_scalar(r#"select count(*) from "RecoveryCode" where "userId" = $1 and "usedAt" is null"#).bind(&uid).fetch_one(&state.db).await.unwrap_or(0);
        if let Some(to) = crate::mail_alerts::email_of(&state.db, &uid).await { crate::mail_alerts::recovery_code_used(&state.db, to, left); }
    }
    let gone = Cookie::build((MFA_COOKIE, "")).path("/").max_age(time::Duration::seconds(0)).build();
    let jar = jar.add(gone).add(session_cookie(&state, make_token(&state.secret, &uid, ver, true), SESSION_DAYS));
    (jar, Json(json!({ "ok": true, "home": if role == "CLIENT" { "/dashboard" } else { "/projects" } }))).into_response()
}

pub async fn logout(State(state): State<Shared>, jar: CookieJar) -> impl IntoResponse {
    // On the iPhone app, signing out also forgets this phone's push token (device-push.ts forgetThisDevice).
    let jar = crate::live_api::forget_this_device(&state, jar).await;
    (jar.add(session_cookie(&state, String::new(), 0)), Json(json!({ "ok": true })))
}

/// Settings → change password re-issues this device's session at the new version; sign out everywhere clears it.
/// Keeps whether the current session passed the code step.
pub(crate) fn issue_session(state: &Shared, jar: CookieJar, uid: &str, version: i32) -> CookieJar {
    let two_factor = jar.get(COOKIE).and_then(|c| read_token(&state.secret, c.value())).is_some_and(|(_, _, f)| f);
    jar.add(session_cookie(state, make_token(&state.secret, uid, version, two_factor), SESSION_DAYS))
}
/// Turning two-factor on in Settings: the code the person just entered counts as this session's code step.
pub(crate) fn issue_two_factor_session(state: &Shared, jar: CookieJar, uid: &str, version: i32) -> CookieJar {
    jar.add(session_cookie(state, make_token(&state.secret, uid, version, true), SESSION_DAYS))
}
pub(crate) fn clear_session(state: &Shared, jar: CookieJar) -> CookieJar {
    jar.add(session_cookie(state, String::new(), 0))
}

// ---------- helpers for the other sign-in flows (register, single sign-on, client account: access_*.rs) ----------

/// startSession(): a fresh session cookie; `two_factor` when this sign-in passed a code step.
pub(crate) fn start_session(state: &Shared, jar: CookieJar, uid: &str, version: i32, two_factor: bool) -> CookieJar {
    jar.add(session_cookie(state, make_token(&state.secret, uid, version, two_factor), SESSION_DAYS))
}
/// The 10-minute ticket for the code step (the same one the password step hands out).
pub(crate) fn start_mfa_ticket(state: &Shared, jar: CookieJar, uid: &str, version: i32) -> CookieJar {
    let ticket = make_ticket(&state.secret, uid, version);
    jar.add(Cookie::build((MFA_COOKIE, ticket)).path("/").http_only(true).same_site(SameSite::Lax).secure(state.secure_cookie)
        .max_age(time::Duration::seconds(MFA_TICKET_SECS)).build())
}
/// verifyMfaTicket(): a genuine, unexpired code-step ticket is waiting in this browser.
pub(crate) fn mfa_ticket_valid(state: &Shared, jar: &CookieJar) -> bool {
    jar.get(MFA_COOKIE).and_then(|c| read_ticket(&state.secret, c.value())).is_some()
}
pub(crate) fn clear_mfa_ticket(jar: CookieJar) -> CookieJar {
    jar.add(Cookie::build((MFA_COOKIE, "")).path("/").max_age(time::Duration::seconds(0)).build())
}
/// Password reset on a two-factor account: the code step still applies, so a ticket instead of a session.
pub(crate) fn issue_mfa_ticket(state: &Shared, jar: CookieJar, uid: &str, version: i32) -> CookieJar {
    let cookie = Cookie::build((MFA_COOKIE, make_ticket(&state.secret, uid, version))).path("/").http_only(true).same_site(SameSite::Lax)
        .secure(state.secure_cookie).max_age(time::Duration::seconds(MFA_TICKET_SECS)).build();
    jar.add(cookie)
}
/// Password reset on an account without two-factor: a new session that hasn't passed a code step.
pub(crate) fn issue_fresh_session(state: &Shared, jar: CookieJar, uid: &str, version: i32) -> CookieJar {
    jar.add(session_cookie(state, make_token(&state.secret, uid, version, false), SESSION_DAYS))
}
