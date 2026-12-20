//! Settings → Account & security → Two-factor authentication (src/lib/actions/mfa.ts): set up with a QR code or key,
//! confirm with a code (10 recovery codes, shown once), new recovery codes and turning it off (password plus an
//! authenticator or recovery code; roles that require two-factor can't turn it off). The secrets use the same
//! encryption as the current app (mfa.rs), so either app can check them.
use crate::auth::Me;
use crate::settings_account::{audit, check_password, mfa_required};
use crate::{mfa, ApiError, ApiResult, Shared};
use axum::{extract::State, http::StatusCode, response::{IntoResponse, Response}, Json};
use axum_extra::extract::cookie::CookieJar;
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::{Mutex, OnceLock}};

fn keys() -> Result<&'static mfa::Keys, ApiError> {
    static K: OnceLock<mfa::Keys> = OnceLock::new();
    let k = K.get_or_init(mfa::Keys::from_env);
    if k.is_empty() { return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, "Two-factor setup isn't available on this server yet. Ask your owner.".into())); }
    Ok(k)
}

/// rate-limit.ts hit(): `max` attempts per `window` seconds per key; every attempt counts.
fn throttle(key: String, max: usize, window: i64) -> Result<(), ApiError> {
    static HITS: OnceLock<Mutex<HashMap<String, Vec<i64>>>> = OnceLock::new();
    let now = chrono::Utc::now().timestamp();
    let mut m = HITS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let v = m.entry(key).or_default();
    v.retain(|t| now - t < window);
    if v.len() >= max {
        let s = (v[0] + window - now).max(1);
        let wait = if s < 90 { format!("{s} seconds") } else { format!("{} minutes", (s + 59) / 60) };
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many attempts. Try again in {wait}.")));
    }
    v.push(now);
    Ok(())
}

/// startMfaSetup(): a new secret kept as pending until a code confirms it.
pub async fn start(State(state): State<Shared>, crate::auth::MeSetup(me, _): crate::auth::MeSetup) -> ApiResult<Value> {
    throttle(format!("mfa-setup:{}", me.id), 10, 3600)?;
    let keys = keys()?;
    let (email, enabled): (String, Option<NaiveDateTime>) = sqlx::query_as(r#"select email, "totpEnabledAt" from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    if enabled.is_some() { return Err(ApiError::bad("Two-factor authentication is already on.")); }
    let (base32, uri) = mfa::new_secret(&email);
    let enc = keys.encrypt(&base32).ok_or_else(|| ApiError::bad("Two-factor setup isn't available on this server yet."))?;
    sqlx::query(r#"update "User" set "totpPendingEnc" = $2 where id = $1"#).bind(&me.id).bind(enc).execute(&state.db).await?;
    let qr = mfa::qr_svg(&uri).ok_or_else(|| ApiError::bad("Couldn't make the QR code. Enter the key instead."))?;
    let grouped = base32.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(" ");
    Ok(Json(json!({ "qr": qr, "secret": grouped })))
}

#[derive(Deserialize)]
pub struct CodeIn { code: String }

async fn store_codes(keys: &mfa::Keys, uid: &str, tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> Result<Vec<String>, ApiError> {
    let codes = mfa::new_recovery_codes();
    sqlx::query(r#"delete from "RecoveryCode" where "userId" = $1"#).bind(uid).execute(&mut **tx).await?;
    for c in &codes {
        let hash = keys.recovery_hash(c).ok_or_else(|| ApiError::bad("Two-factor setup isn't available on this server yet."))?;
        sqlx::query(r#"insert into "RecoveryCode" (id, "userId", "codeHash") values ($1, $2, $3)"#)
            .bind(crate::util::new_id()).bind(uid).bind(hash).execute(&mut **tx).await?;
    }
    Ok(codes)
}

/// confirmMfaSetup(): the first code from the app turns two-factor on and returns the recovery codes (shown once).
/// This device stays signed in: its session is renewed as one that passed the code step.
pub async fn confirm(State(state): State<Shared>, crate::auth::MeSetup(me, _): crate::auth::MeSetup, jar: CookieJar, Json(b): Json<CodeIn>) -> Result<Response, ApiError> {
    throttle(format!("mfa-confirm:{}", me.id), 10, 900)?;
    let keys = keys()?;
    let (enabled, pending): (Option<NaiveDateTime>, Option<String>) = sqlx::query_as(r#"select "totpEnabledAt", "totpPendingEnc" from "User" where id = $1"#)
        .bind(&me.id).fetch_one(&state.db).await?;
    if enabled.is_some() { return Err(ApiError::bad("Two-factor authentication is already on.")); }
    let Some(pending) = pending else { return Err(ApiError::bad("Start the setup again.")) };
    let base32 = keys.decrypt(&pending).ok_or_else(|| ApiError::bad("Start the setup again."))?;
    let Some(step) = mfa::verify_totp(&base32, &b.code, None, chrono::Utc::now().timestamp()) else {
        return Err(ApiError::bad("That code didn't match. Check your phone's clock and try the newest code."));
    };
    let mut tx = state.db.begin().await?;
    let codes = store_codes(keys, &me.id, &mut tx).await?;
    let version: i32 = sqlx::query_scalar(r#"update "User" set "totpSecretEnc" = "totpPendingEnc", "totpPendingEnc" = null, "totpEnabledAt" = $2, "totpLastStep" = $3 where id = $1 returning "sessionVersion""#)
        .bind(&me.id).bind(crate::util::now()).bind(step as i32).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    audit(&state.db, "MFA_ENABLED", &me, Some((&me.id, &me.name)), None).await;
    if let Some(to) = crate::mail_alerts::email_of(&state.db, &me.id).await { crate::mail_alerts::mfa_on(&state.db, to); }
    let jar = crate::auth::issue_two_factor_session(&state, jar, &me.id, version);
    Ok((jar, Json(json!({ "recoveryCodes": codes }))).into_response())
}

#[derive(Deserialize)]
pub struct StepUpIn { password: String, code: String }

/// stepUp(): password plus an authenticator or recovery code, 5 tries per 15 minutes.
async fn step_up(state: &Shared, me: &Me, b: &StepUpIn) -> Result<&'static mfa::Keys, ApiError> {
    throttle(format!("mfa-stepup:{}", me.id), 5, 900)?;
    let keys = keys()?;
    check_password(&state.db, "mfa-stepup", me, &b.password).await?;
    match mfa::consume_code(&state.db, keys, &me.id, &b.code).await? {
        Some(_) => Ok(keys),
        None => Err(ApiError::bad("That code didn't match.")),
    }
}

/// regenerateRecoveryCodes(): a new set of 10; the old ones stop working.
pub async fn new_codes(State(state): State<Shared>, me: Me, Json(b): Json<StepUpIn>) -> ApiResult<Value> {
    let keys = step_up(&state, &me, &b).await?;
    let enabled: Option<NaiveDateTime> = sqlx::query_scalar(r#"select "totpEnabledAt" from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    if enabled.is_none() { return Err(ApiError::bad("Turn on two-factor authentication first.")); }
    let mut tx = state.db.begin().await?;
    let codes = store_codes(keys, &me.id, &mut tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "recoveryCodes": codes })))
}

/// disableMfa(): not for roles that require two-factor. Other devices are signed out; this one stays signed in.
pub async fn disable(State(state): State<Shared>, me: Me, jar: CookieJar, Json(b): Json<StepUpIn>) -> Result<Response, ApiError> {
    if mfa_required(&me.role) {
        return Err(ApiError::bad(format!("Two-factor authentication is required for {}s and can't be turned off.", me.role.to_lowercase())));
    }
    step_up(&state, &me, &b).await?;
    let version: i32 = sqlx::query_scalar(
        r#"update "User" set "totpSecretEnc" = null, "totpPendingEnc" = null, "totpEnabledAt" = null, "totpLastStep" = null,
           "sessionVersion" = "sessionVersion" + 1 where id = $1 returning "sessionVersion""#,
    ).bind(&me.id).fetch_one(&state.db).await?;
    sqlx::query(r#"delete from "RecoveryCode" where "userId" = $1"#).bind(&me.id).execute(&state.db).await?;
    audit(&state.db, "MFA_DISABLED", &me, Some((&me.id, &me.name)), None).await;
    if let Some(to) = crate::mail_alerts::email_of(&state.db, &me.id).await { crate::mail_alerts::mfa_off(&state.db, to); }
    let jar = crate::auth::issue_session(&state, jar, &me.id, version);
    Ok((jar, Json(json!({ "ok": "Two-factor authentication is off. Other devices were signed out." }))).into_response())
}
