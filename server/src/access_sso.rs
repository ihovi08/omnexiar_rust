//! Single sign-on: OpenID Connect, authorization code + PKCE (src/lib/sso.ts, app/api/auth/sso/start and callback,
//! app/(auth)/login/sso). Off unless Settings → Integrations & API keys (or the environment variables of the same
//! names) has SSO_ISSUER (https), SSO_CLIENT_ID and SSO_CLIENT_SECRET; SSO_PROVIDER_NAME labels the button and
//! SSO_DOMAINS (optional) limits which email domains may use it. Sign-in stays invite-only: SSO only signs in existing,
//! active staff accounts with the same email, and only an email the provider says it verified.
//!
//! The saved settings are read the way lib/secrets.ts stores them (AES-256-GCM, the secret's name as associated data,
//! "v2" under SECRETS_ENCRYPTION_KEY, "v1" under a key derived from AUTH_SECRET). ID tokens are checked against the
//! provider's published RSA keys (RS256/RS384/RS512).
use crate::{auth, shared, util, ApiError, ApiResult, Shared};
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes256;
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64}, Engine};
use chrono::{NaiveDateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

// ───────────── saved integration settings (lib/secrets.ts getSecret) ─────────────

fn hmac256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    m.update(msg);
    m.finalize().into_bytes().into()
}

/// HKDF-SHA256 for one 32-byte block (RFC 5869).
fn hkdf32(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let prk = hmac256(salt, ikm);
    let mut t = info.to_vec();
    t.push(1);
    hmac256(&prk, &t)
}

fn secrets_key(version: &str) -> Option<[u8; 32]> {
    if version == "v2" {
        let raw = STANDARD.decode(std::env::var("SECRETS_ENCRYPTION_KEY").ok()?.trim()).ok()?;
        return raw.try_into().ok();
    }
    let s = std::env::var("AUTH_SECRET").ok()?;
    if s.len() < 32 || s == "change-me" { return None; }
    Some(hkdf32(s.as_bytes(), b"omnexiar/integration-secrets", b"aes-256-gcm/v1"))
}

fn gf_mul(x: u128, y: u128) -> u128 {
    const R: u128 = 0xE1 << 120;
    let (mut z, mut v) = (0u128, y);
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 { z ^= v; }
        v = if v & 1 == 1 { (v >> 1) ^ R } else { v >> 1 };
    }
    z
}
fn aes_block(c: &Aes256, block: [u8; 16]) -> [u8; 16] {
    let mut b = aes::Block::from(block);
    c.encrypt_block(&mut b);
    b.into()
}

/// AES-256-GCM open with associated data (96-bit IV). mfa.rs has the same cipher without associated data.
fn gcm_open_aad(key: &[u8; 32], iv: &[u8], aad: &[u8], ct: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    if iv.len() != 12 || tag.len() != 16 { return None; }
    let c = Aes256::new(key.into());
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(iv);
    j0[15] = 1;
    let h = u128::from_be_bytes(aes_block(&c, [0; 16]));
    let mut y = 0u128;
    for data in [aad, ct] {
        for chunk in data.chunks(16) {
            let mut b = [0u8; 16];
            b[..chunk.len()].copy_from_slice(chunk);
            y = gf_mul(y ^ u128::from_be_bytes(b), h);
        }
    }
    y = gf_mul(y ^ (((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8)), h);
    let want = (y ^ u128::from_be_bytes(aes_block(&c, j0))).to_be_bytes();
    if !bool::from(want.ct_eq(tag)) { return None; }
    let mut out = Vec::with_capacity(ct.len());
    let mut counter = 1u32;
    for chunk in ct.chunks(16) {
        counter = counter.wrapping_add(1);
        let mut cb = j0;
        cb[12..].copy_from_slice(&counter.to_be_bytes());
        let ks = aes_block(&c, cb);
        out.extend(chunk.iter().zip(ks.iter()).map(|(a, b)| a ^ b));
    }
    Some(out)
}

/// open(): "v1|v2.<iv>.<tag>.<ciphertext>" (base64), the secret's name bound in as associated data.
fn open_secret(name: &str, blob: &str) -> Option<String> {
    let p: Vec<&str> = blob.split('.').collect();
    if p.len() != 4 || (p[0] != "v1" && p[0] != "v2") { return None; }
    let key = secrets_key(p[0])?;
    let (iv, tag, ct) = (STANDARD.decode(p[1]).ok()?, STANDARD.decode(p[2]).ok()?, STANDARD.decode(p[3]).ok()?);
    String::from_utf8(gcm_open_aad(&key, &iv, name.as_bytes(), &ct, &tag)?).ok()
}

/// getSecret(): the value saved in the app, else the environment variable of the same name.
async fn get_secret(db: &sqlx::PgPool, name: &str) -> Option<String> {
    let saved: Option<String> = sqlx::query_scalar(r#"select "valueEnc" from "IntegrationSecret" where name = $1"#).bind(name).fetch_optional(db).await.ok().flatten();
    if let Some(v) = saved.as_deref().and_then(|b| open_secret(name, b)) { return Some(v); }
    if saved.is_some() { eprintln!("[secrets] {name} can't be read (was AUTH_SECRET or SECRETS_ENCRYPTION_KEY changed?)"); }
    std::env::var(name).ok().map(|v| v.trim().to_string())
}

// ───────────── configuration ─────────────

pub(crate) struct SsoConfig { issuer: String, client_id: String, client_secret: String, pub(crate) name: String, pub(crate) domains: Vec<String> }

/// loadSsoConfig(): None unless the issuer (https), client ID and secret are all set.
pub(crate) async fn load_config(db: &sqlx::PgPool) -> Option<SsoConfig> {
    let issuer = get_secret(db, "SSO_ISSUER").await.unwrap_or_default().trim().trim_end_matches('/').to_string();
    let client_id = get_secret(db, "SSO_CLIENT_ID").await.unwrap_or_default().trim().to_string();
    let client_secret = get_secret(db, "SSO_CLIENT_SECRET").await.unwrap_or_default().trim().to_string();
    if issuer.is_empty() || client_id.is_empty() || client_secret.is_empty() || !issuer.starts_with("https://") { return None; }
    let name: String = get_secret(db, "SSO_PROVIDER_NAME").await.unwrap_or_default().trim().chars().take(40).collect();
    let domains = get_secret(db, "SSO_DOMAINS").await.unwrap_or_default().split(',').map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty()).collect();
    Some(SsoConfig { issuer, client_id, client_secret, name: if name.is_empty() { "your identity provider".into() } else { name }, domains })
}

/// GET /api/auth/sso — the public (non-secret) view for the sign-in screens: `null` when SSO is off.
pub async fn public(State(state): State<Shared>) -> ApiResult<Value> {
    Ok(Json(load_config(&state.db).await.map(|c| json!({ "name": c.name, "domains": c.domains })).unwrap_or(Value::Null)))
}

// ───────────── the provider's discovery document and keys ─────────────

#[derive(Clone, Deserialize)]
struct Discovery { authorization_endpoint: String, token_endpoint: String, jwks_uri: String, issuer: String }

#[derive(Clone, Deserialize)]
pub(crate) struct Jwk {
    kty: String,
    #[serde(default)] kid: Option<String>,
    #[serde(default)] alg: Option<String>,
    #[serde(default, rename = "use")] use_: Option<String>,
    #[serde(default)] n: Option<String>,
    #[serde(default)] e: Option<String>,
}

struct Cached { at: Instant, issuer: String, doc: Discovery, keys: Vec<Jwk>, keys_at: Instant }
static DISCO: Mutex<Option<Cached>> = Mutex::new(None);

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(8)).redirect(reqwest::redirect::Policy::none()).build().expect("http client")
}

async fn fetch_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    let res = http().get(url).header(header::CACHE_CONTROL, "no-store").send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() { return Err(format!("status {}", res.status())); }
    res.json::<T>().await.map_err(|e| e.to_string())
}

async fn fetch_keys(uri: &str) -> Result<Vec<Jwk>, String> {
    #[derive(Deserialize)]
    struct Set { keys: Vec<Jwk> }
    Ok(fetch_json::<Set>(uri).await?.keys)
}

/// discovery(): cached for an hour per issuer; the endpoints must all be https.
async fn discovery(issuer: &str, fresh: bool) -> Result<(Discovery, Vec<Jwk>), String> {
    if !fresh {
        if let Some(c) = DISCO.lock().unwrap().as_ref().filter(|c| c.issuer == issuer && c.at.elapsed() < Duration::from_secs(3600)) {
            return Ok((c.doc.clone(), c.keys.clone()));
        }
    }
    let doc: Discovery = fetch_json(&format!("{issuer}/.well-known/openid-configuration")).await.map_err(|e| format!("SSO provider discovery failed: {e}"))?;
    for u in [&doc.authorization_endpoint, &doc.token_endpoint, &doc.jwks_uri] {
        if !u.starts_with("https://") { return Err("SSO provider discovery is invalid".into()); }
    }
    let keys = fetch_keys(&doc.jwks_uri).await.unwrap_or_default();
    *DISCO.lock().unwrap() = Some(Cached { at: Instant::now(), issuer: issuer.into(), doc: doc.clone(), keys: keys.clone(), keys_at: Instant::now() });
    Ok((doc, keys))
}

/// Settings → Integrations → Test connection: the saved issuer's discovery document and signing keys.
pub(crate) async fn check_issuer(db: &sqlx::PgPool) -> Result<String, String> {
    let Some(issuer) = get_secret(db, "SSO_ISSUER").await else { return Err("Add the identity provider address first.".into()) };
    let issuer = issuer.trim_end_matches('/').to_string();
    if !issuer.starts_with("https://") { return Err("The identity provider address must start with https://.".into()); }
    let (_, keys) = discovery(&issuer, true).await.map_err(|_| format!("Couldn't read the sign-in settings at {issuer}. Check the address."))?;
    if keys.is_empty() { return Err("Found your provider, but couldn't read its signing keys.".into()); }
    let mut missing = vec![];
    for (n, label) in [("SSO_CLIENT_ID", "client ID"), ("SSO_CLIENT_SECRET", "client secret")] {
        if get_secret(db, n).await.filter(|v| !v.is_empty()).is_none() { missing.push(label); }
    }
    if !missing.is_empty() { return Err(format!("Found your provider. Add the {} to finish.", missing.join(" and "))); }
    Ok("Connected to your identity provider.".into())
}

/// A key the cache doesn't know yet: the provider rotated its keys (at most once every 30 seconds, like jose).
async fn refresh_keys(doc: &Discovery) -> Option<Vec<Jwk>> {
    {
        let g = DISCO.lock().unwrap();
        if g.as_ref().is_some_and(|c| c.keys_at.elapsed() < Duration::from_secs(30)) { return None; }
    }
    let keys = fetch_keys(&doc.jwks_uri).await.ok()?;
    if let Some(c) = DISCO.lock().unwrap().as_mut() { c.keys = keys.clone(); c.keys_at = Instant::now(); }
    Some(keys)
}

// ───────────── ID token (jwtVerify with the provider's key set) ─────────────

#[derive(Debug, PartialEq)]
pub(crate) enum TokenErr { Malformed, NoKey, Signature, Claim(&'static str) }

fn verify_rsa(alg: &str, k: &Jwk, msg: &[u8], sig: &[u8]) -> bool {
    use rsa::{pkcs1v15::{Signature, VerifyingKey}, signature::Verifier, BigUint, RsaPublicKey};
    let (Some(n), Some(e)) = (k.n.as_deref().and_then(|n| B64.decode(n).ok()), k.e.as_deref().and_then(|e| B64.decode(e).ok())) else { return false };
    let Ok(pk) = RsaPublicKey::new(BigUint::from_bytes_be(&n), BigUint::from_bytes_be(&e)) else { return false };
    let Ok(sig) = Signature::try_from(sig) else { return false };
    match alg {
        "RS256" => VerifyingKey::<Sha256>::new(pk).verify(msg, &sig).is_ok(),
        "RS384" => VerifyingKey::<Sha384>::new(pk).verify(msg, &sig).is_ok(),
        "RS512" => VerifyingKey::<Sha512>::new(pk).verify(msg, &sig).is_ok(),
        _ => false,
    }
}

/// The token's key id, for choosing (or refreshing) keys.
fn token_kid(token: &str) -> Option<String> {
    let h: Value = serde_json::from_slice(&B64.decode(token.split('.').next()?).ok()?).ok()?;
    h["kid"].as_str().map(String::from)
}

/// jwtVerify(idToken, jwks, { issuer, audience, maxTokenAge: "10m" }): a genuine signature from one of the provider's
/// RSA keys, the right issuer and audience, not expired, not before its time, issued within the last 10 minutes.
pub(crate) fn verify_id_token(token: &str, keys: &[Jwk], issuer: &str, audience: &str, now: i64) -> Result<Value, TokenErr> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 { return Err(TokenErr::Malformed); }
    let header: Value = B64.decode(parts[0]).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or(TokenErr::Malformed)?;
    let claims: Value = B64.decode(parts[1]).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or(TokenErr::Malformed)?;
    let sig = B64.decode(parts[2]).map_err(|_| TokenErr::Malformed)?;
    if !claims.is_object() || header.get("crit").is_some() { return Err(TokenErr::Malformed); }
    let alg = header["alg"].as_str().unwrap_or("");
    if !matches!(alg, "RS256" | "RS384" | "RS512") { return Err(TokenErr::NoKey); }
    let kid = header["kid"].as_str();
    let candidates: Vec<&Jwk> = keys.iter()
        .filter(|k| k.kty == "RSA" && k.use_.as_deref().is_none_or(|u| u == "sig") && k.alg.as_deref().is_none_or(|a| a == alg))
        .filter(|k| kid.is_none() || k.kid.as_deref() == kid)
        .collect();
    if candidates.is_empty() { return Err(TokenErr::NoKey); }
    let signed = format!("{}.{}", parts[0], parts[1]);
    if !candidates.iter().any(|k| verify_rsa(alg, k, signed.as_bytes(), &sig)) { return Err(TokenErr::Signature); }
    if claims["iss"].as_str() != Some(issuer) { return Err(TokenErr::Claim("iss")); }
    let aud_ok = match &claims["aud"] {
        Value::String(a) => a == audience,
        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(audience)),
        _ => false,
    };
    if !aud_ok { return Err(TokenErr::Claim("aud")); }
    if let Some(exp) = claims.get("exp") {
        let exp = exp.as_f64().ok_or(TokenErr::Claim("exp"))?;
        if exp <= now as f64 { return Err(TokenErr::Claim("exp")); }
    }
    if let Some(nbf) = claims.get("nbf") {
        let nbf = nbf.as_f64().ok_or(TokenErr::Claim("nbf"))?;
        if nbf > now as f64 { return Err(TokenErr::Claim("nbf")); }
    }
    let iat = claims["iat"].as_f64().ok_or(TokenErr::Claim("iat"))?;
    let age = now as f64 - iat;
    if age > 600.0 || age < 0.0 { return Err(TokenErr::Claim("iat")); }
    Ok(claims)
}

/// What the callback takes from a verified token: the verified email, whether the provider did 2FA ("amr").
pub(crate) fn identity(claims: &Value, nonce: &str, domains: &[String]) -> Result<(String, bool), &'static str> {
    if claims["nonce"].as_str() != Some(nonce) { return Err("Your sign-in expired. Please try again."); }
    let email = claims["email"].as_str().map(|e| e.trim().to_lowercase()).unwrap_or_default();
    // Only an email the provider says it verified: a missing claim is not proof (some providers let people type any address).
    if email.is_empty() || claims["email_verified"] != Value::Bool(true) { return Err("Your identity provider didn't share a verified email."); }
    // SSO_DOMAINS, when set, is enforced here and not only shown on the sign-in screen.
    if !domains.is_empty() && !domains.iter().any(|d| Some(d.as_str()) == email.split('@').nth(1)) { return Err("This email's domain doesn't use single sign-on."); }
    let amr: Vec<String> = claims["amr"].as_array().map(|a| a.iter().map(|m| m.as_str().map(String::from).unwrap_or_else(|| m.to_string())).collect()).unwrap_or_default();
    let mfa = amr.iter().any(|m| ["mfa", "otp", "hwk", "swk", "sms", "fido"].contains(&m.as_str()));
    Ok((email, mfa))
}

// ───────────── the short-lived browser cookie (state, nonce, PKCE verifier, where to go next) ─────────────

const SSO_COOKIE: &str = "omx_sso";
const SSO_SECS: i64 = 600;

fn seal_state(secret: &[u8], v: &Value) -> String {
    let payload = B64.encode(v.to_string());
    let sig = B64.encode(hmac256(secret, format!("sso:{payload}").as_bytes()));
    format!("{payload}.{sig}")
}

/// The cookie's contents when it's genuine and under 10 minutes old.
pub(crate) fn open_state(secret: &[u8], cookie: &str, now: i64) -> Option<Value> {
    let (payload, sig) = cookie.split_once('.')?;
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret).ok()?;
    mac.update(format!("sso:{payload}").as_bytes());
    mac.verify_slice(&B64.decode(sig).ok()?).ok()?;
    let v: Value = serde_json::from_slice(&B64.decode(payload).ok()?).ok()?;
    (v["exp"].as_i64()? > now).then_some(v)
}

fn sso_cookie(state: &Shared, value: String, secs: i64) -> Cookie<'static> {
    Cookie::build((SSO_COOKIE, value)).path("/").http_only(true).same_site(SameSite::Lax).secure(state.secure_cookie)
        .max_age(time::Duration::seconds(secs)).build()
}

fn random_b64(n: usize) -> String { B64.encode((0..n).map(|_| rand::random::<u8>()).collect::<Vec<u8>>()) }

/// URLSearchParams encoding (application/x-www-form-urlencoded).
fn form_encode(pairs: &[(&str, &str)]) -> String {
    let enc = |s: &str| s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => (b as char).to_string(),
        b' ' => "+".into(),
        _ => format!("%{b:02X}"),
    }).collect::<String>();
    pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}
/// encodeURIComponent().
fn uri_component(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

/// safeRedirect(): a local path only (no "//", no backslashes or control characters), else /dashboard.
pub(crate) fn safe_redirect(target: Option<&str>) -> String {
    let fallback = "/dashboard".to_string();
    let Some(t) = target else { return fallback };
    if t.len() > 512 || !t.starts_with('/') || t.starts_with("//") || t.starts_with("/\\") || t.chars().any(|c| (c as u32) < 0x20 || c == '\\') { return fallback; }
    t.to_string()
}

fn redirect_uri() -> String { format!("{}/api/auth/sso/callback", util::app_url()) }

fn see_other(location: &str) -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, location.to_string()), (header::CACHE_CONTROL, "no-store".to_string())]).into_response()
}

fn client_ip(h: &HeaderMap) -> String { h.get("x-real-ip").and_then(|v| v.to_str().ok()).unwrap_or("unknown").to_string() }

// ───────────── /api/auth/sso/start ─────────────

#[derive(Deserialize)]
pub struct StartQ { email: Option<String>, next: Option<String> }

/// GET /api/auth/sso/start?email=&next= → the identity provider (a navigation, so CSP form-action isn't involved).
pub async fn start(State(state): State<Shared>, headers: HeaderMap, jar: CookieJar, Query(q): Query<StartQ>) -> Response {
    let back = |e: &str| see_other(&format!("/login/sso?error={e}"));
    let Some(c) = load_config(&state.db).await else { return back("off") };
    if util::hit(&format!("sso-start:ip:{}", client_ip(&headers)), 20, 900).is_err() { return back("busy"); }
    let email = q.email.map(|e| e.trim().to_lowercase()).filter(|e| e.chars().count() <= 254 && crate::access_register::valid_email(e));
    let next = safe_redirect(q.next.as_deref());
    let doc = match discovery(&c.issuer, false).await {
        Ok((d, _)) => d,
        Err(e) => { eprintln!("[sso] start failed: {e}"); return back("provider"); }
    };
    let (st, nonce, verifier) = (random_b64(24), random_b64(24), random_b64(48));
    let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
    let cookie = seal_state(&state.secret, &json!({ "state": st, "nonce": nonce, "verifier": verifier, "next": next, "exp": Utc::now().timestamp() + SSO_SECS }));
    let redirect = redirect_uri();
    let mut params = vec![
        ("response_type", "code"), ("client_id", c.client_id.as_str()), ("redirect_uri", redirect.as_str()), ("scope", "openid email profile"),
        ("state", st.as_str()), ("nonce", nonce.as_str()), ("code_challenge", challenge.as_str()), ("code_challenge_method", "S256"),
    ];
    if let Some(e) = email.as_deref() { params.push(("login_hint", e)); }
    // url.search = …: the endpoint's own query (and fragment) are replaced.
    let base = doc.authorization_endpoint.split(['?', '#']).next().unwrap_or_default();
    let url = format!("{base}?{}", form_encode(&params));
    (jar.add(sso_cookie(&state, cookie, SSO_SECS)), see_other(&url)).into_response()
}

// ───────────── /api/auth/sso/callback ─────────────

/// finishSso(): validate state, exchange the code (PKCE + client secret), verify the ID token. Errors are only logged.
async fn finish(state: &Shared, c: &SsoConfig, params: &HashMap<String, String>, cookie: Option<&str>) -> Result<(String, bool, String), String> {
    let cookie = cookie.ok_or("no sign-in cookie")?;
    let st = open_state(&state.secret, cookie, Utc::now().timestamp()).ok_or("sign-in cookie invalid or expired")?;
    if params.contains_key("error") { return Err("cancelled at the identity provider".into()); }
    // The state ties this callback to the browser that started it (login CSRF protection).
    let (Some(s), Some(code)) = (params.get("state"), params.get("code")) else { return Err("missing state or code".into()) };
    if st["state"].as_str() != Some(s.as_str()) { return Err("state mismatch".into()); }
    let (doc, mut keys) = discovery(&c.issuer, false).await?;
    let basic = STANDARD.encode(format!("{}:{}", uri_component(&c.client_id), uri_component(&c.client_secret)));
    let body = form_encode(&[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &redirect_uri()), ("code_verifier", st["verifier"].as_str().unwrap_or(""))]);
    let res = http().post(&doc.token_endpoint).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::AUTHORIZATION, format!("Basic {basic}")).header(header::CACHE_CONTROL, "no-store").body(body).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() { return Err(format!("token endpoint answered {}", res.status())); }
    let tok: Value = res.json().await.map_err(|e| e.to_string())?;
    let id_token = tok["id_token"].as_str().ok_or("no id_token")?;
    let kid = token_kid(id_token);
    if kid.is_some() && !keys.iter().any(|k| k.kid == kid) {
        if let Some(k) = refresh_keys(&doc).await { keys = k; }
    }
    let claims = verify_id_token(id_token, &keys, &doc.issuer, &c.client_id, Utc::now().timestamp()).map_err(|e| format!("id token rejected: {e:?}"))?;
    let (email, mfa) = identity(&claims, st["nonce"].as_str().unwrap_or(""), &c.domains)?;
    Ok((email, mfa, st["next"].as_str().unwrap_or("/dashboard").to_string()))
}

/// GET /api/auth/sso/callback — the OIDC redirect target: signs in an existing, active staff account.
pub async fn callback(State(state): State<Shared>, headers: HeaderMap, jar: CookieJar, Query(params): Query<HashMap<String, String>>) -> Response {
    let clear = |jar: CookieJar| jar.add(sso_cookie(&state, String::new(), 0));
    let fail = |jar: CookieJar, e: &str| (clear(jar), see_other(&format!("/login/sso?error={e}"))).into_response();
    let Some(c) = load_config(&state.db).await else { return fail(jar, "off") };
    if util::hit(&format!("sso-callback:ip:{}", client_ip(&headers)), 30, 900).is_err() { return fail(jar, "busy"); }
    let cookie = jar.get(SSO_COOKIE).map(|c| c.value().to_string());
    let (email, mfa, next) = match finish(&state, &c, &params, cookie.as_deref()).await {
        Ok(v) => v,
        Err(e) => { eprintln!("[sso] callback rejected: {e}"); return fail(jar, "expired"); }
    };
    type U = (String, String, String, bool, i32, Option<NaiveDateTime>);
    let user: Option<U> = match sqlx::query_as(r#"select id, name, role, active, "sessionVersion", "totpEnabledAt" from "User" where email = $1"#)
        .bind(&email).fetch_optional(&state.db).await {
        Ok(u) => u,
        Err(e) => return ApiError::from(e).into_response(),
    };
    // Staff only: client-portal accounts sign in with their password (and their own 2FA), never through the company's IdP.
    let usable = user.as_ref().is_some_and(|u| u.3 && u.2 != "CLIENT");
    let Some((uid, name, role, _, version, totp)) = user.clone().filter(|_| usable) else {
        let why = match &user { None => "no Omnexiar account", Some(u) if u.2 == "CLIENT" => "client accounts can't use SSO", Some(_) => "account deactivated" };
        let target = user.as_ref().map(|u| (u.0.as_str(), u.1.as_str())).unwrap_or(("", email.as_str()));
        shared::audit(&state.db, "SIGN_IN_FAILED", "SECURITY", None, Some(target), Some(&format!("SSO ({}) · {why}", c.name))).await;
        return fail(jar, "noaccount"); // invite-only: SSO never creates accounts
    };
    let next = safe_redirect(Some(&next));
    // The provider handled 2FA when its token says so; otherwise people with app 2FA still enter their code.
    // Owners always enter their Omnexiar code too: the provider's "amr" claim is only a hint.
    if totp.is_some() && (!mfa || role == "ADMIN") {
        let jar = auth::start_mfa_ticket(&state, clear(jar), &uid, version);
        return (jar, see_other(&format!("/login/2fa?next={}", uri_component(&next)))).into_response();
    }
    let _ = sqlx::query(r#"update "User" set "lastLoginAt" = $2, "failedLogins" = 0, "lockedUntil" = null where id = $1"#).bind(&uid).bind(util::now()).execute(&state.db).await;
    let detail = format!("SSO ({}){}", c.name, if mfa { " · 2FA by provider" } else { "" });
    shared::audit(&state.db, "SIGN_IN", "SECURITY", Some((&uid, &name)), Some((&uid, &name)), Some(&detail)).await;
    // A two-factor account reaches here only when the provider did the second factor, so the session counts as passed.
    let jar = auth::start_session(&state, clear(jar), &uid, version, totp.is_some());
    (jar, see_other(&next)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::{pkcs1v15::SigningKey, signature::{SignatureEncoding, Signer}, traits::PublicKeyParts, RsaPrivateKey};

    fn key() -> (RsaPrivateKey, Jwk) {
        let k = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
        let jwk = Jwk { kty: "RSA".into(), kid: Some("k1".into()), alg: Some("RS256".into()), use_: Some("sig".into()),
            n: Some(B64.encode(k.n().to_bytes_be())), e: Some(B64.encode(k.e().to_bytes_be())) };
        (k, jwk)
    }
    fn token(k: &RsaPrivateKey, header: Value, claims: Value) -> String {
        let signed = format!("{}.{}", B64.encode(header.to_string()), B64.encode(claims.to_string()));
        let sig = SigningKey::<Sha256>::new(k.clone()).sign(signed.as_bytes()).to_bytes();
        format!("{signed}.{}", B64.encode(sig))
    }
    const ISS: &str = "https://idp.example.com";

    #[test]
    fn id_tokens_are_checked() {
        let (k, jwk) = key();
        let keys = vec![jwk];
        let now = 1_800_000_000;
        let h = json!({ "alg": "RS256", "kid": "k1" });
        let good = json!({ "iss": ISS, "aud": "client", "exp": now + 300, "iat": now - 5, "nonce": "n1", "email": " Ann@X.io ", "email_verified": true, "amr": ["pwd", "mfa"] });
        let claims = verify_id_token(&token(&k, h.clone(), good.clone()), &keys, ISS, "client", now).unwrap();
        assert_eq!(identity(&claims, "n1", &[]).unwrap(), ("ann@x.io".to_string(), true));
        // audience as an array
        let mut c = good.clone(); c["aud"] = json!(["other", "client"]);
        assert!(verify_id_token(&token(&k, h.clone(), c), &keys, ISS, "client", now).is_ok());

        let bad = |c: Value| verify_id_token(&token(&k, h.clone(), c), &keys, ISS, "client", now).unwrap_err();
        let with = |f: &str, v: Value| { let mut c = good.clone(); c[f] = v; c };
        assert_eq!(bad(with("iss", json!("https://evil.example.com"))), TokenErr::Claim("iss"));
        assert_eq!(bad(with("aud", json!("someone-else"))), TokenErr::Claim("aud"));
        assert_eq!(bad(with("exp", json!(now))), TokenErr::Claim("exp"));
        assert_eq!(bad(with("nbf", json!(now + 60))), TokenErr::Claim("nbf"));
        assert_eq!(bad(with("iat", json!(now - 601))), TokenErr::Claim("iat"));
        assert_eq!(bad(with("iat", json!(now + 60))), TokenErr::Claim("iat"));
        let mut no_iat = good.clone(); no_iat.as_object_mut().unwrap().remove("iat");
        assert_eq!(bad(no_iat), TokenErr::Claim("iat"));

        // tampered payload, another key, alg none / HS256, unknown kid, garbage
        let t = token(&k, h.clone(), good.clone());
        let p: Vec<&str> = t.split('.').collect();
        let forged = format!("{}.{}.{}", p[0], B64.encode(with("email", json!("boss@x.io")).to_string()), p[2]);
        assert_eq!(verify_id_token(&forged, &keys, ISS, "client", now).unwrap_err(), TokenErr::Signature);
        let (other, _) = key();
        assert_eq!(verify_id_token(&token(&other, h.clone(), good.clone()), &keys, ISS, "client", now).unwrap_err(), TokenErr::Signature);
        assert_eq!(verify_id_token(&format!("{}.{}.", B64.encode(json!({"alg":"none"}).to_string()), p[1]), &keys, ISS, "client", now).unwrap_err(), TokenErr::NoKey);
        assert_eq!(verify_id_token(&token(&k, json!({"alg":"HS256","kid":"k1"}), good.clone()), &keys, ISS, "client", now).unwrap_err(), TokenErr::NoKey);
        assert_eq!(verify_id_token(&token(&k, json!({"alg":"RS256","kid":"k2"}), good.clone()), &keys, ISS, "client", now).unwrap_err(), TokenErr::NoKey);
        assert_eq!(verify_id_token(&token(&k, json!({"alg":"RS256","kid":"k1","crit":["x"]}), good.clone()), &keys, ISS, "client", now).unwrap_err(), TokenErr::Malformed);
        assert_eq!(verify_id_token("a.b", &keys, ISS, "client", now).unwrap_err(), TokenErr::Malformed);
    }

    #[test]
    fn identity_rules() {
        let c = json!({ "nonce": "n1", "email": "ann@x.io", "email_verified": true });
        assert!(identity(&c, "n2", &[]).is_err()); // wrong nonce
        assert!(identity(&json!({ "nonce": "n1", "email": "ann@x.io" }), "n1", &[]).is_err()); // unverified
        assert!(identity(&json!({ "nonce": "n1", "email": "ann@x.io", "email_verified": "true" }), "n1", &[]).is_err());
        assert!(identity(&c, "n1", &["acme.com".into()]).is_err()); // domain not allowed
        assert_eq!(identity(&c, "n1", &["x.io".into()]).unwrap(), ("ann@x.io".into(), false));
    }

    #[test]
    fn state_cookie_is_signed_and_expires() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let c = seal_state(secret, &json!({ "state": "s", "exp": 1000 }));
        assert_eq!(open_state(secret, &c, 999).unwrap()["state"], "s");
        assert!(open_state(secret, &c, 1000).is_none());
        assert!(open_state(b"another-secret-0123456789abcdefgh", &c, 999).is_none());
        let (p, s) = c.split_once('.').unwrap();
        let forged = format!("{}.{s}", B64.encode(json!({ "state": "s", "exp": 99999 }).to_string()));
        assert!(open_state(secret, &forged, 999).is_none());
        assert!(open_state(secret, p, 999).is_none());
    }

    #[test]
    fn redirects_stay_local() {
        assert_eq!(safe_redirect(Some("/boards/1?x=2")), "/boards/1?x=2");
        for bad in ["//evil.com", "/\\evil.com", "https://evil.com", "evil", "/a\\b", "/a\nb"] { assert_eq!(safe_redirect(Some(bad)), "/dashboard", "{bad}"); }
        assert_eq!(safe_redirect(None), "/dashboard");
    }

    #[test]
    fn saved_settings_open() {
        // A value sealed by lib/secrets.ts (v1, AUTH_SECRET-derived key) — here sealed by the same cipher in reverse.
        std::env::set_var("AUTH_SECRET", "local-auth-secret-for-sso-tests-0123456789");
        let key = secrets_key("v1").unwrap();
        let iv = [7u8; 12];
        let plain = b"https://acme.okta.com";
        // encrypt = CTR from inc32(J0), the tag over aad + ct; reuse open on a value built with the same math
        let c = Aes256::new((&key).into());
        let mut j0 = [0u8; 16]; j0[..12].copy_from_slice(&iv); j0[15] = 1;
        let mut ct = vec![];
        for (i, chunk) in plain.chunks(16).enumerate() {
            let mut cb = j0; cb[12..].copy_from_slice(&(2 + i as u32).to_be_bytes());
            ct.extend(chunk.iter().zip(aes_block(&c, cb).iter()).map(|(a, b)| a ^ b));
        }
        let h = u128::from_be_bytes(aes_block(&c, [0; 16]));
        let aad = b"SSO_ISSUER";
        let mut y = 0u128;
        for data in [&aad[..], &ct[..]] { for ch in data.chunks(16) { let mut b = [0u8; 16]; b[..ch.len()].copy_from_slice(ch); y = gf_mul(y ^ u128::from_be_bytes(b), h); } }
        y = gf_mul(y ^ (((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8)), h);
        let tag = (y ^ u128::from_be_bytes(aes_block(&c, j0))).to_be_bytes();
        let blob = format!("v1.{}.{}.{}", STANDARD.encode(iv), STANDARD.encode(tag), STANDARD.encode(&ct));
        assert_eq!(open_secret("SSO_ISSUER", &blob).as_deref(), Some("https://acme.okta.com"));
        assert!(open_secret("SSO_CLIENT_ID", &blob).is_none()); // the name is bound in
        assert!(open_secret("SSO_ISSUER", &blob.replacen("v1", "v3", 1)).is_none());
    }

    #[test]
    fn gcm_matches_the_nist_vector() {
        // NIST GCM test case 16 (AES-256, 96-bit IV, with associated data).
        let hx = |s: &str| (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let key: [u8; 32] = hx("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308").try_into().unwrap();
        let iv = hx("cafebabefacedbaddecaf888");
        let aad = hx("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let ct = hx("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662");
        let tag = hx("76fc6ece0f4e1768cddf8853bb2d551b");
        let pt = hx("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
        assert_eq!(gcm_open_aad(&key, &iv, &aad, &ct, &tag), Some(pt));
        let mut bad = tag.clone(); bad[0] ^= 1;
        assert_eq!(gcm_open_aad(&key, &iv, &aad, &ct, &bad), None);
    }

    #[test]
    fn hkdf_matches_rfc5869() {
        // RFC 5869 test case 1, first 32 bytes of OKM.
        let ikm = [0x0bu8; 22];
        let salt: Vec<u8> = (0x00u8..=0x0c).collect();
        let info: Vec<u8> = (0xf0u8..=0xf9).collect();
        let okm = hkdf32(&ikm, &salt, &info);
        assert_eq!(okm.iter().map(|b| format!("{b:02x}")).collect::<String>(), "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf");
    }

    #[test]
    fn encodings() {
        assert_eq!(form_encode(&[("a b", "x/y?z=1&*")]), "a+b=x%2Fy%3Fz%3D1%26*");
        assert_eq!(uri_component("a b:c!'()~"), "a%20b%3Ac!'()~");
    }
}
