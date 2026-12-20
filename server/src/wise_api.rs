//! The Wise API (src/lib/wise-api.ts and src/lib/wise.ts). The token comes from Settings → Integrations & API keys
//! (or the server environment) through wise_secret::get_secret() and is never logged, stored elsewhere or sent to the
//! browser:
//!   WISE_API_TOKEN    personal API token (Wise → Settings → Developer tools → API tokens)
//!   WISE_PRIVATE_KEY  optional PEM private key for Strong Customer Authentication (SCA) signing
//!   WISE_API_BASE     https://api.wise.com (default) or https://api.wise-sandbox.com
//! Tests only: WISE_TEST_BASE (an http://127.0.0.1:<port> or http://localhost:<port> address, set in the server's
//! environment, never from the app) points every call at a local fake Wise; see wise_match::webhook_key().
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const WISE_BASES: [&str; 2] = ["https://api.wise.com", "https://api.wise-sandbox.com"];

/// The local fake Wise address for tests (only loopback http addresses are honoured).
/// Debug builds only: a release (production) build never honours it.
pub fn test_base() -> Option<String> {
    if !cfg!(debug_assertions) { return None; }
    let v = std::env::var("WISE_TEST_BASE").ok()?.trim().trim_end_matches('/').to_string();
    let rest = v.strip_prefix("http://127.0.0.1:").or_else(|| v.strip_prefix("http://localhost:"))?;
    (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())).then_some(v)
}

/// loadWiseBase(): only the two Wise hosts (the token is sent there); anything else falls back to the live one.
pub async fn base(db: &sqlx::PgPool) -> String {
    if let Some(t) = test_base() { return t; }
    let v = crate::wise_secret::get_secret(db, "WISE_API_BASE").await.unwrap_or_default();
    let v = v.trim_end_matches('/');
    if WISE_BASES.contains(&v) { v.to_string() } else { WISE_BASES[0].to_string() }
}
pub async fn token(db: &sqlx::PgPool) -> Option<String> { crate::wise_secret::get_secret(db, "WISE_API_TOKEN").await }
/// wiseReady(): a token is set.
pub async fn ready(db: &sqlx::PgPool) -> bool { token(db).await.is_some() }
pub async fn is_sandbox(db: &sqlx::PgPool) -> bool { base(db).await.to_lowercase().contains("sandbox") }

/// Where an owner approves (funds) a transfer by hand in Wise (wiseTransferUrl).
pub fn transfer_url(sandbox: bool, transfer_id: &str) -> String {
    let id: String = transfer_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    format!("{}/transactions/activities/by-resource/TRANSFER/{id}", if sandbox { "https://sandbox.transferwise.tech" } else { "https://wise.com" })
}

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(10)).build().expect("http client"))
}

/// WiseApiError: what Wise answered (never a key or token). `net`: Wise couldn't be reached at all.
#[derive(Debug, Clone)]
pub struct WiseError { pub message: String, pub status: u16, pub sca: bool, pub details: Vec<String>, pub net: bool }
impl WiseError {
    fn new(message: impl Into<String>, status: u16) -> Self { WiseError { message: message.into(), status, sca: false, details: vec![], net: false } }
    fn net() -> Self { WiseError { message: "Couldn’t reach Wise".into(), status: 0, sca: false, details: vec![], net: true } }
    pub fn denied(&self) -> bool { self.status == 401 || self.status == 403 }
}
impl std::fmt::Display for WiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}

/// The SCA private key (PEM; "\n" escapes allowed), or None.
async fn private_key(db: &sqlx::PgPool) -> Option<rsa::RsaPrivateKey> {
    use rsa::pkcs1::DecodeRsaPrivateKey;
    use rsa::pkcs8::DecodePrivateKey;
    let raw = crate::wise_secret::get_secret(db, "WISE_PRIVATE_KEY").await?;
    let pem = raw.replace("\\n", "\n");
    let k = rsa::RsaPrivateKey::from_pkcs8_pem(pem.trim()).ok().or_else(|| rsa::RsaPrivateKey::from_pkcs1_pem(pem.trim()).ok());
    if k.is_none() { eprintln!("[wise] WISE_PRIVATE_KEY is set but isn't a readable PEM private key"); }
    k
}

/// signOtt(): SHA256 with RSA (PKCS#1 v1.5) of the one-time token, base64.
pub fn sign_ott(ott: &str, key: &rsa::RsaPrivateKey) -> String {
    use rsa::signature::{SignatureEncoding, Signer};
    let sk = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(key.clone());
    STANDARD.encode(sk.sign(ott.as_bytes()).to_bytes())
}

async fn send(db: &sqlx::PgPool, method: &str, path: &str, body: Option<&Value>, headers: &[(&str, &str)], extra: &[(&str, String)]) -> Result<reqwest::Response, WiseError> {
    let token = token(db).await.ok_or_else(|| WiseError::new("No Wise API token yet", 0))?;
    let url = format!("{}{path}", base(db).await);
    let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET);
    let mut rq = client().request(m, url).bearer_auth(token).header("Accept", "application/json");
    for (k, v) in headers { rq = rq.header(*k, *v); }
    for (k, v) in extra { rq = rq.header(*k, v.as_str()); }
    if let Some(b) = body { rq = rq.json(b); }
    rq.send().await.map_err(|e| {
        eprintln!("[wise] request failed: {}", if e.is_timeout() { "timeout" } else if e.is_connect() { "connect" } else { "other" });
        WiseError::net()
    })
}

fn texts(j: &Value, keys: &[&str]) -> Vec<String> {
    keys.iter().filter_map(|k| j[*k].as_str().filter(|s| !s.is_empty()).map(|s| s.chars().take(120).collect())).collect()
}

/// wiseFetch(): one call with the personal token; handles the SCA one-time-token round trip when a key is set.
pub async fn fetch(db: &sqlx::PgPool, method: &str, path: &str, body: Option<Value>, headers: &[(&str, &str)]) -> Result<Value, WiseError> {
    let mut res = send(db, method, path, body.as_ref(), headers, &[]).await?;
    if res.status().as_u16() == 403 && res.headers().get("x-2fa-approval-result").and_then(|v| v.to_str().ok()) == Some("REJECTED") {
        let ott = res.headers().get("x-2fa-approval").and_then(|v| v.to_str().ok()).map(String::from);
        let key = private_key(db).await;
        let (Some(ott), Some(key)) = (ott, key) else {
            return Err(WiseError { sca: true, ..WiseError::new("Wise asks for strong customer authentication (SCA) for this", 403) });
        };
        let sig = sign_ott(&ott, &key);
        res = send(db, method, path, body.as_ref(), headers, &[("x-2fa-approval", ott), ("X-Signature", sig)]).await?;
        if res.status().as_u16() == 403 {
            let result = res.headers().get("x-2fa-approval-result").and_then(|v| v.to_str().ok()).map(|r| format!("approval {r}"));
            let j: Value = res.json().await.unwrap_or(Value::Null);
            let mut said: Vec<String> = result.into_iter().collect();
            said.extend(texts(&j, &["error", "error_description", "message"]));
            for e in j["errors"].as_array().into_iter().flatten() { said.extend(texts(e, &["code", "message"])); }
            said.truncate(4);
            let said = if said.is_empty() { String::new() } else { format!(" ({})", said.join(" · ")) };
            return Err(WiseError { sca: true, ..WiseError::new(format!("Wise refused the SCA signature{said} — check the public key uploaded in Wise matches the signing key in Settings → Integrations & API keys"), 403) });
        }
    }
    let st = res.status().as_u16();
    if st == 401 { return Err(WiseError::new("Wise rejected the API token", 401)); }
    if st == 403 { return Err(WiseError::new("This Wise token isn’t allowed to do that", 403)); }
    if !res.status().is_success() {
        let j: Value = res.json().await.unwrap_or(Value::Null);
        let details: Vec<String> = j["errors"].as_array().into_iter().flatten().filter_map(|e| e["message"].as_str()).filter(|s| !s.is_empty())
            .map(|s| s.chars().take(160).collect()).take(5).collect();
        return Err(WiseError { details, ..WiseError::new(format!("Wise answered {st}"), st) });
    }
    let text = res.text().await.map_err(|_| WiseError::net())?;
    Ok(if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::Null) })
}
pub async fn get(db: &sqlx::PgPool, path: &str) -> Result<Value, WiseError> { fetch(db, "GET", path, None, &[]).await }
pub async fn post(db: &sqlx::PgPool, path: &str, body: Value) -> Result<Value, WiseError> { fetch(db, "POST", path, Some(body), &[]).await }

fn key_of(token: &Option<String>, base: &str) -> String {
    let t = token.as_deref().unwrap_or("");
    format!("{}|{base}", &t[t.len().saturating_sub(6)..])
}

/// The Business profile id (cached for an hour).
pub async fn business_profile_id(db: &sqlx::PgPool) -> Result<i64, WiseError> {
    static C: OnceLock<Mutex<Option<(Instant, i64, String)>>> = OnceLock::new();
    let c = C.get_or_init(|| Mutex::new(None));
    let k = key_of(&token(db).await, &base(db).await);
    if let Some((at, id, kk)) = c.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if kk == k && at.elapsed() < Duration::from_secs(3600) { return Ok(id); }
    }
    let profiles = get(db, "/v2/profiles").await?;
    let list = profiles.as_array().cloned().unwrap_or_default();
    let p = list.iter().find(|x| x["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("BUSINESS"))).or(list.first());
    let id = p.and_then(|p| p["id"].as_i64()).ok_or_else(|| WiseError::new("This Wise token has no profiles", 0))?;
    *c.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), id, k));
    Ok(id)
}

pub async fn list_balances(db: &sqlx::PgPool, profile: i64) -> Result<Vec<(i64, String)>, WiseError> {
    let rows = get(db, &format!("/v4/profiles/{profile}/balances?types=STANDARD")).await?;
    Ok(rows.as_array().into_iter().flatten().filter_map(|b| Some((b["id"].as_i64()?, b["currency"].as_str()?.to_string()))).collect())
}

/// Recent activity (not SCA protected): for money received, the payer's name, amount and time.
pub async fn recent_activities(db: &sqlx::PgPool, profile: i64) -> Result<Vec<Value>, WiseError> {
    let r = get(db, &format!("/v1/profiles/{profile}/activities?size=100")).await?;
    Ok(r["activities"].as_array().cloned().unwrap_or_default())
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub(crate) fn iso_z(t: chrono::NaiveDateTime) -> String { t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }

/// Balance statement lines (SCA protected for UK/EEA profiles).
pub async fn statement(db: &sqlx::PgPool, profile: i64, balance: i64, currency: &str, from: chrono::NaiveDateTime, to: chrono::NaiveDateTime) -> Result<Vec<Value>, WiseError> {
    let q = format!("currency={}&intervalStart={}&intervalEnd={}&type=COMPACT", enc(currency), enc(&iso_z(from)), enc(&iso_z(to)));
    let r = get(db, &format!("/v1/profiles/{profile}/balance-statements/{balance}/statement.json?{q}")).await?;
    Ok(r["transactions"].as_array().cloned().unwrap_or_default())
}

pub async fn list_subscriptions(db: &sqlx::PgPool, profile: i64) -> Result<Vec<Value>, WiseError> {
    Ok(get(db, &format!("/v3/profiles/{profile}/subscriptions")).await?.as_array().cloned().unwrap_or_default())
}
/// transfers#state-change (our payouts moving along) or balances#update (money in), delivered to `url`.
pub async fn create_subscription(db: &sqlx::PgPool, profile: i64, trigger: &str, url: &str) -> Result<Value, WiseError> {
    let (name, version) = if trigger == "transfers#state-change" { ("Omnexiar contractor payouts", "2.0.0") } else { ("Omnexiar payment matching", "4.0.0") };
    post(db, &format!("/v3/profiles/{profile}/subscriptions"), json!({ "name": name, "trigger_on": trigger, "delivery": { "version": version, "url": url } })).await
}

// ───────────── Connection status (src/lib/wise.ts getWiseStatus) ─────────────

/// { state: "off" } | { state: "error", reason } | { state: "connected", profileName, balances: [{currency, value}], checkedAt },
/// cached for a minute so settings pages don't hammer the Wise API.
pub async fn status(db: &sqlx::PgPool, fresh: bool) -> Value {
    static C: OnceLock<Mutex<Option<(Instant, Value, String)>>> = OnceLock::new();
    let c = C.get_or_init(|| Mutex::new(None));
    let tok = token(db).await;
    if tok.is_none() { return json!({ "state": "off" }); }
    let k = key_of(&tok, &base(db).await);
    if !fresh {
        if let Some((at, v, kk)) = c.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            if kk == k && at.elapsed() < Duration::from_secs(60) { return v; }
        }
    }
    let read = |e: WiseError| if e.net { "Couldn’t reach Wise. Try again in a minute.".to_string() }
        else if e.denied() { "Wise rejected the API token. Check it is a live Business token with read access.".into() }
        else if e.status == 0 { e.message } else { format!("Wise answered {}. Try again in a minute.", e.status) };
    let v = async {
        let profiles = plain_get(db, "/v2/profiles").await.map_err(read)?;
        let list = profiles.as_array().cloned().unwrap_or_default();
        let p = list.iter().find(|x| x["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("BUSINESS"))).or(list.first()).cloned()
            .ok_or_else(|| "This Wise token has no profiles.".to_string())?;
        let id = p["id"].as_i64().unwrap_or(0);
        let bal = plain_get(db, &format!("/v4/profiles/{id}/balances?types=STANDARD")).await.map_err(read)?;
        let d = &p["details"];
        let full = [d["firstName"].as_str(), d["lastName"].as_str()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        let name = [p["businessName"].as_str(), d["name"].as_str(), p["fullName"].as_str(), Some(full.as_str())].into_iter().flatten().find(|s| !s.is_empty()).unwrap_or("Wise").to_string();
        let balances: Vec<Value> = bal.as_array().into_iter().flatten().filter(|b| b["amount"].is_object())
            .map(|b| json!({ "currency": b["currency"], "value": b["amount"]["value"] })).collect();
        Ok::<Value, String>(json!({ "state": "connected", "profileName": name, "balances": balances, "checkedAt": iso_z(crate::util::now()) }))
    }.await.unwrap_or_else(|reason| json!({ "state": "error", "reason": reason }));
    *c.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), v.clone(), k));
    v
}
/// A read without the SCA round trip (status page).
async fn plain_get(db: &sqlx::PgPool, path: &str) -> Result<Value, WiseError> {
    let res = send(db, "GET", path, None, &[], &[]).await?;
    let st = res.status().as_u16();
    if !res.status().is_success() { return Err(WiseError::new(format!("Wise answered {st}"), st)); }
    res.json().await.map_err(|_| WiseError::net())
}
