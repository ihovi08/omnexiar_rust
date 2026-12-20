//! The public signing page (src/app/sign/[token]/page.tsx) and the signer's actions (lib/actions/contracts.ts:
//! recordView, requestOtp, verifyOtp, previewSignature, signDocument, declineDocument; api/sign/[token]/preview).
//! Everything here is reached with the signer's personal link (token), not a workspace session.
//! The one-time code is emailed (mail_contracts.rs); in local demos without SMTP (DEV_INVITE_LINKS=1) it is also shown
//! on the page. A signer who is a signed-in workspace user with a verified email is identified by their session
//! instead, as in the current app.
use super::pdf::{brand_struct, pdf_response, render, PreviewOf, SealInfo};
use super::*;
use crate::signature_clean::{clean_signature, Rgba};
use axum::response::Response;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;

const OTP_TTL_SEC: i64 = 10 * 60;
const AUTH_TTL_SEC: i64 = 60 * 60;
const OTP_MAX_ATTEMPTS: i32 = 5;
const OTP_MAX_SENDS_PER_HOUR: i32 = 5;
const PNG_PREFIX: &str = "data:image/png;base64,";

#[derive(sqlx::FromRow)]
struct Sg {
    id: String, #[sqlx(rename = "contractId")] contract_id: String, name: String, email: String, #[sqlx(rename = "userId")] user_id: Option<String>,
    status: String, #[sqlx(rename = "authAt")] auth_at: Option<NaiveDateTime>, #[sqlx(rename = "otpExpiresAt")] otp_expires_at: Option<NaiveDateTime>,
    #[sqlx(rename = "otpSends")] otp_sends: i32, #[sqlx(rename = "otpWindowAt")] otp_window_at: Option<NaiveDateTime>,
    #[sqlx(rename = "pendingSignatureData")] pending_signature_data: Option<String>, #[sqlx(rename = "pendingSignatureType")] pending_signature_type: Option<String>,
    #[sqlx(rename = "pendingAt")] pending_at: Option<NaiveDateTime>, #[sqlx(rename = "signedAt")] signed_at: Option<NaiveDateTime>,
}
const SG_SQL: &str = r#"select id, "contractId", name, email, "userId", status, "authAt", "otpExpiresAt", "otpSends", "otpWindowAt", "pendingSignatureData", "pendingSignatureType", "pendingAt", "signedAt" from "Signer""#;

async fn find(db: &sqlx::PgPool, token: &str) -> Result<Option<Sg>, ApiError> {
    if token.len() > 100 { return Ok(None); }
    Ok(sqlx::query_as(&format!("{SG_SQL} where token = $1")).bind(token).fetch_optional(db).await?)
}

/// loadSigner(): the signer and their contract, or an error for the person signing.
async fn load_signer(db: &sqlx::PgPool, token: &str) -> Result<(Sg, C, Vec<S>), ApiError> {
    if token.len() < 20 { return Err(ApiError::bad("Invalid link")); }
    let s = find(db, token).await?.ok_or_else(|| ApiError::bad("Invalid or expired signing link"))?;
    let c = load(db, &s.contract_id).await?;
    let signers = signers_of(db, &s.contract_id).await?;
    Ok((s, c, signers))
}

fn assert_turn(s: &Sg, c: &C, signers: &[S]) -> Result<(), ApiError> {
    if c.status != "SENT" { return Err(ApiError::bad(format!("This contract is {}.", c.status.to_lowercase()))); }
    if s.status == "SIGNED" || s.status == "DECLINED" { return Err(ApiError::bad(format!("You have already {} this contract.", s.status.to_lowercase()))); }
    if c.sequential && active_ids(true, signers).first() != Some(&s.id) { return Err(ApiError::bad("It's not your turn to sign yet.")); }
    Ok(())
}

fn authed(s: &Sg) -> bool { s.auth_at.is_some_and(|t| (util::now() - t).num_seconds() < AUTH_TTL_SEC) }
fn actor_of(s: &Sg) -> String { format!("{} <{}>", s.name, s.email) }

fn throttle(key: &str, max: usize, win: i64) -> Result<(), ApiError> {
    util::hit(key, max, win).map_err(|wait| {
        let when = if wait < 90 { format!("{wait} seconds") } else { format!("{} minutes", (wait + 59) / 60) };
        ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, format!("Too many attempts. Try again in {when}."))
    })
}

fn ip_of(m: &Meta) -> String { m.ip.clone().unwrap_or_else(|| "unknown".into()) }

/// The document as signers see it, with the contract type's terms applied (what the document hash covers).
fn full_text(c: &C) -> String { contract_document(c.kind.as_deref(), c.terms.as_deref(), &c.body) }

// ───────────── the page ─────────────

fn brand_json(b: &Brand) -> Value {
    json!({ "id": b.id, "kind": b.kind, "name": b.name, "hasLogo": b.has_logo, "navy": b.colors.navy, "poweredBy": b.powered_by })
}

/// Everything the signing page shows for this link: a dead end, "done" / "not your turn", or the document to sign.
pub async fn page(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let Some(s) = find(db, &token).await? else { return Ok(Json(json!({ "state": "invalid" }))) };
    let c = load(db, &s.contract_id).await?;
    let signers = signers_of(db, &c.id).await?;
    let my_turn = !c.sequential || active_ids(true, &signers).first() == Some(&s.id);
    let state_ = if s.status == "SIGNED" { "done" } else if c.status != "SENT" || s.status == "DECLINED" { "closed" } else if !my_turn { "wait" } else { "sign" };
    let brand = brand_struct(db, &c).await?;
    let day = |d: NaiveDateTime| fmt(d, "%-d %b %Y");

    if state_ == "closed" {
        let last: Vec<(String, NaiveDateTime)> = sqlx::query_as(r#"select action, "createdAt" from "AuditEvent" where "contractId" = $1 and action in ('VOIDED', 'DECLINED') order by seq desc"#)
            .bind(&c.id).fetch_all(db).await?;
        let ev = |a: &str| last.iter().find(|e| e.0 == a).map(|e| e.1);
        let when = |d: Option<NaiveDateTime>| d.map(|d| format!(" on {}", day(d))).unwrap_or_default();
        let what = if c.status == "VOIDED" { format!("voided by {}{}", brand.name, when(ev("VOIDED"))) }
            else if s.status == "DECLINED" { format!("you declined it{}", when(ev("DECLINED"))) }
            else if c.status == "DECLINED" {
                let by = signers.iter().find(|x| x.status == "DECLINED").map(|x| x.name.clone()).unwrap_or_else(|| "another signer".into());
                format!("declined by {by}{}", when(ev("DECLINED")))
            }
            else if c.status == "COMPLETED" { "already signed by everyone".into() } else { "no longer open for signing".into() };
        let creator_email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&c.created_by_id).fetch_one(db).await?;
        let portal: bool = match &s.user_id {
            Some(u) => sqlx::query_scalar(r#"select "clientOrgId" is not null from "User" where id = $1"#).bind(u).fetch_optional(db).await?.unwrap_or(false),
            None => false,
        };
        return Ok(Json(json!({
            "state": "closed", "brand": brand_json(&brand), "line": format!("{} · {what}", c.title),
            "why": "Links stop working when the sender voids the contract or sends a new version, or once someone declines it. Nothing was signed with this link.",
            "ask": format!("Need a new link? Ask {}{} to send it again.", c.creator_name, if brand.kind == "OMNEXIAR" { String::new() } else { format!(" at {}", brand.name) }),
            "email": brand.reply_to.clone().unwrap_or(creator_email), "subject": c.title, "portal": portal,
        })));
    }
    if state_ != "sign" {
        return Ok(Json(json!({
            "state": state_, "brand": brand_json(&brand), "title": c.title, "completed": c.status == "COMPLETED",
            "signedAt": s.signed_at.map(|d| fmt(d, "%-d %b %Y %H:%M")), "signedIn": crate::auth::optional_me(&headers, &state).await.is_some(),
        })));
    }
    let full = full_text(&c);
    Ok(Json(json!({
        "state": "sign", "brand": brand_json(&brand), "title": c.title,
        "sentLine": format!("Sent by {}{}", c.creator_name, c.sent_at.map(|d| format!(" on {}", day(d))).unwrap_or_default()),
        "documentHash": c.document_hash, "blocks": doc::blocks_json(&full),
        "signerName": s.name, "signerEmail": s.email, "authenticated": authed(&s),
    })))
}

/// recordView(): called from the page in the browser (not on GET), so email link scanners don't log views. Also picks
/// up a signed-in workspace session: only for a signer linked to that account, and only with a verified email.
pub async fn view(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let (s, c, _) = load_signer(db, &token).await?;
    let m = meta(&headers);
    if s.status == "PENDING" && c.status == "SENT" {
        sqlx::query(r#"update "Signer" set status = 'VIEWED' where id = $1"#).bind(&s.id).execute(db).await?;
        append_event(db, &c.id, "VIEWED", &actor_of(&s), None, &m).await?;
    }
    if s.auth_at.is_none() {
        if let (Some(uid), Some(me)) = (&s.user_id, crate::auth::optional_me(&headers, &state).await) {
            let verified: Option<NaiveDateTime> = sqlx::query_scalar(r#"select "emailVerifiedAt" from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
            if &me.id == uid && verified.is_some() {
                sqlx::query(r#"update "Signer" set "authMethod" = 'SESSION', "authAt" = $2 where id = $1"#).bind(&s.id).bind(util::now()).execute(db).await?;
                append_event(db, &c.id, "AUTHENTICATED", &actor_of(&s), Some("signed-in workspace session"), &m).await?;
                return Ok(Json(json!({ "authenticated": true })));
            }
        }
    }
    Ok(Json(json!({ "authenticated": authed(&s) })))
}

// ───────────── email code ─────────────

/// A key of its own, derived from the session secret, so the session-signing key is never used directly for codes.
fn otp_digest(secret: &[u8], code: &str, signer_id: &str) -> String {
    let mut k = Hmac::<Sha256>::new_from_slice(secret).unwrap();
    k.update(b"fd-otp-key-v1");
    let key = k.finalize().into_bytes();
    let mut m = Hmac::<Sha256>::new_from_slice(&key).unwrap();
    m.update(format!("{signer_id}:{code}").as_bytes());
    m.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}


pub async fn request_otp(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let (s, c, signers) = load_signer(db, &token).await?;
    assert_turn(&s, &c, &signers)?;
    let m = meta(&headers);
    throttle(&format!("otp-send:ip:{}", ip_of(&m)), 10, 3600)?;
    let now = util::now();
    if s.otp_expires_at.is_some_and(|t| (t - now).num_seconds() > OTP_TTL_SEC - 30) { return Err(ApiError::bad("Please wait 30 seconds before requesting another code.")); }
    let window_fresh = s.otp_window_at.is_some_and(|t| (now - t).num_seconds() < 3600);
    if window_fresh && s.otp_sends >= OTP_MAX_SENDS_PER_HOUR { return Err(ApiError::bad("Too many codes requested. Try again in an hour or contact the sender.")); }
    use rand::Rng;
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    sqlx::query(r#"update "Signer" set "otpHash" = $2, "otpExpiresAt" = $3, "otpAttempts" = 0,
        "otpSends" = case when $4 then "otpSends" + 1 else 1 end, "otpWindowAt" = case when $4 then "otpWindowAt" else $5 end where id = $1"#)
        .bind(&s.id).bind(otp_digest(&state.secret, &code, &s.id)).bind(now + Duration::seconds(OTP_TTL_SEC)).bind(window_fresh).bind(now)
        .execute(db).await?;
    if let Err(e) = crate::mail_contracts::signing_code(db, &c.id, &s.email, &c.title, &code).await {
        // No email went out: free the 30-second wait so they can try again straight away.
        sqlx::query(r#"update "Signer" set "otpHash" = null, "otpExpiresAt" = null where id = $1"#).bind(&s.id).execute(db).await.ok();
        eprintln!("[sign] code email failed: {e}");
        return Err(ApiError::bad("We couldn’t send the code. Try again in a minute."));
    }
    append_event(db, &c.id, "OTP_SENT", &actor_of(&s), Some(&format!("one-time code emailed to {}", s.email)), &m).await?;
    // Local demos without SMTP: show the code so the flow can be tested.
    let dev_code = if crate::mail::dev() && !crate::mail::ready(db).await { Some(code) } else { None };
    Ok(Json(json!({ "ok": true, "devCode": dev_code })))
}

#[derive(Deserialize)]
pub struct CodeBody { code: String }

pub async fn verify_otp(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>, Json(body): Json<CodeBody>) -> ApiResult<Value> {
    let db = &state.db;
    let (s, c, signers) = load_signer(db, &token).await?;
    assert_turn(&s, &c, &signers)?;
    let m = meta(&headers);
    throttle(&format!("otp-verify:ip:{}", ip_of(&m)), 30, 900)?;
    let code = body.code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) { return Err(ApiError::bad("Enter the 6-digit code.")); }
    // Consume one attempt BEFORE comparing, so parallel guesses can't exceed the limit.
    let slot = sqlx::query(r#"update "Signer" set "otpAttempts" = "otpAttempts" + 1 where id = $1 and "otpHash" is not null and "otpExpiresAt" > $2 and "otpAttempts" < $3"#)
        .bind(&s.id).bind(util::now()).bind(OTP_MAX_ATTEMPTS).execute(db).await?;
    if slot.rows_affected() != 1 { return Ok(Json(json!({ "expired": true, "error": "Code expired or too many attempts — request a new one." }))); }
    let stored: Option<String> = sqlx::query_scalar(r#"select "otpHash" from "Signer" where id = $1"#).bind(&s.id).fetch_one(db).await?;
    let Some(stored) = stored else { return Err(ApiError::bad("Incorrect code.")) };
    let given = otp_digest(&state.secret, code, &s.id);
    let same = given.len() == stored.len() && given.bytes().zip(stored.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    if !same { return Err(ApiError::bad("Incorrect code.")); }
    // Single use: only the request that clears the hash wins.
    let won = sqlx::query(r#"update "Signer" set "otpHash" = null, "authMethod" = 'EMAIL_OTP', "authAt" = $3 where id = $1 and "otpHash" = $2"#)
        .bind(&s.id).bind(&stored).bind(util::now()).execute(db).await?;
    if won.rows_affected() != 1 { return Err(ApiError::bad("Code already used — request a new one.")); }
    append_event(db, &c.id, "AUTHENTICATED", &actor_of(&s), Some("email one-time passcode verified"), &m).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── signature image ─────────────

const MAX_SIGNATURE_BYTES: usize = 600 * 1024;
const MAX_W: u32 = 4000;
const MAX_H: u32 = 2000;

fn method_word(t: &str) -> &'static str { match t { "DRAWN" => "draw", "TYPED" => "type", _ => "upload" } }

/// sanitizeSignature(): never trusts the browser's PNG. Magic bytes and IHDR are checked, the size is capped BEFORE
/// decoding, the whole file is decoded, and a fresh PNG is written from the pixels (no text, EXIF or ICC chunks
/// survive). Uploads get the paper removed and are cropped; drawn / typed ones must have some ink.
pub(crate) fn sanitize_signature(data_url: &str, method: &str) -> Result<String, String> {
    let invalid = || "Invalid signature image.".to_string();
    let b64 = data_url.strip_prefix(PNG_PREFIX).ok_or_else(invalid)?;
    if b64.len() > MAX_SIGNATURE_BYTES.div_ceil(3) * 4 { return Err("Signature image is too large.".into()); }
    let buf = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| invalid())?;
    if buf.len() < 33 || buf[..8] != [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a] || &buf[12..16] != b"IHDR" { return Err(invalid()); }
    let (w, h) = (u32::from_be_bytes(buf[16..20].try_into().unwrap()), u32::from_be_bytes(buf[20..24].try_into().unwrap()));
    if w == 0 || h == 0 || w > MAX_W || h > MAX_H { return Err("Signature image is too large.".into()); }
    let img = decode_rgba(&buf).ok_or_else(invalid)?;
    let img = if method == "UPLOADED" { clean_signature(&img)? } else {
        let ink = img.data.chunks_exact(4).filter(|p| p[3] > 40).count();
        if ink < 20 { return Err("Please add your signature.".into()); }
        img
    };
    let mut out = vec![];
    {
        let mut enc = png::Encoder::new(&mut out, img.width as u32, img.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(|_| invalid())?;
        wr.write_image_data(&img.data).map_err(|_| invalid())?;
    }
    Ok(format!("{PNG_PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

/// Any PNG (palette, grey, 16-bit, with or without alpha) as 8-bit RGBA.
pub(crate) fn decode_rgba(buf: &[u8]) -> Option<Rgba> {
    let mut dec = png::Decoder::new(buf);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut px = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut px).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px = &px[..info.buffer_size()];
    let data: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (data.len() == w * h * 4).then_some(Rgba { data, width: w, height: h })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewBody { signature_type: String, signature_data: String, document_hash: String }

/// previewSignature(): adopt a drawn / typed / uploaded signature and see the final page(s) with it, drawn by the
/// sealed-PDF renderer. Nothing is signed here: the cleaned image is kept on the signer as pending, and sign()
/// later signs with exactly that image (matched by its hash).
pub async fn preview(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>, Json(p): Json<PreviewBody>) -> ApiResult<Value> {
    let db = &state.db;
    let (s, c, signers) = load_signer(db, &token).await?;
    assert_turn(&s, &c, &signers)?;
    if !authed(&s) { return Err(ApiError::bad("Please verify your identity again.")); }
    throttle(&format!("sign-preview:{}", s.id), 30, 600)?;
    if !["DRAWN", "TYPED", "UPLOADED"].contains(&p.signature_type.as_str()) || !p.signature_data.starts_with(PNG_PREFIX) || p.signature_data.len() > 850_000 || p.document_hash.len() != 64 {
        return Err(ApiError::bad("Invalid signature image."));
    }
    let current = document_hash(&c.title, &full_text(&c));
    if c.document_hash.as_deref() != Some(current.as_str()) || p.document_hash != current { return Err(ApiError::bad("The document changed since you opened it. Reload and review again.")); }
    let (data, kind) = (p.signature_data, p.signature_type.clone());
    let clean = tokio::task::spawn_blocking(move || sanitize_signature(&data, &kind)).await.map_err(|_| ApiError::bad("Invalid signature image."))?.map_err(ApiError::bad)?;
    let now = util::now();
    let kept = sqlx::query(r#"update "Signer" set "pendingSignatureData" = $2, "pendingSignatureType" = $3, "pendingAt" = $4
        where id = $1 and status in ('PENDING', 'VIEWED') and exists (select 1 from "Contract" where id = "Signer"."contractId" and status = 'SENT')"#)
        .bind(&s.id).bind(&clean).bind(&p.signature_type).bind(now).execute(db).await?;
    if kept.rows_affected() != 1 { return Err(ApiError::bad("This contract can no longer be signed.")); }
    let image_hash = doc::sha256_hex(clean.as_bytes());
    let m = meta(&headers);
    append_event(db, &c.id, "SIGNATURE_ADOPTED", &actor_of(&s), Some(&format!("method: {}; signature image sha256 {image_hash}", method_word(&p.signature_type))), &m).await?;
    let r = render(db, &c.id, None, SealInfo::default(), Some(PreviewOf { signer_email: s.email.clone(), signature_data: clean.clone(), at: now })).await?;
    let layout = r.layout.unwrap_or(Value::Null);
    let n = layout["pageCount"].as_u64().unwrap_or(1);
    append_event(db, &c.id, "PREVIEWED", &actor_of(&s), Some(&format!("previewed the final document ({n} page{}) with signature image sha256 {image_hash}; not signed yet", if n == 1 { "" } else { "s" })), &m).await?;
    Ok(Json(json!({ "previewHash": image_hash, "signatureData": clean, "layout": layout })))
}

/// The Preview step as a real PDF: the same renderer as the sealed document with the adopted signature highlighted
/// as "Signing now". Unsealed and not signed. Same gate as signing.
pub async fn preview_pdf(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>) -> Result<Response, ApiError> {
    let db = &state.db;
    if token.len() < 20 || token.len() > 100 { return Err(ApiError::not_found("Not found")); }
    if util::hit(&format!("sign-preview-pdf:{}", ip_of(&meta(&headers))), 30, 600).is_err() {
        return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many requests".into()));
    }
    let Some(s) = find(db, &token).await? else { return Err(ApiError::not_found("Not found")) };
    let c = load(db, &s.contract_id).await?;
    let signers = signers_of(db, &c.id).await?;
    if assert_turn(&s, &c, &signers).is_err() { return Err(ApiError::not_found("Not found")); }
    if !authed(&s) { return Err(ApiError::forbidden("Verify your identity again")); }
    let (Some(sig), Some(at)) = (s.pending_signature_data.clone(), s.pending_at) else { return Err(ApiError(axum::http::StatusCode::CONFLICT, "Add your signature first".into())) };
    let r = render(db, &c.id, None, SealInfo::default(), Some(PreviewOf { signer_email: s.email.clone(), signature_data: sig, at })).await?;
    let mut doc = r.doc;
    // "PREVIEW - not signed - " in front of the document title.
    if let Ok(info) = doc.trailer.get(b"Info").and_then(|o| o.as_reference()) {
        if let Ok(lopdf::Object::Dictionary(d)) = doc.get_object_mut(info) {
            let old = match d.get(b"Title") { Ok(lopdf::Object::String(b, _)) if b.starts_with(&[0xfe, 0xff]) => String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|x| u16::from_be_bytes([x[0], x[1]])).collect::<Vec<_>>()), _ => "contract".into() };
            d.set("Title", crate::pdf_writer::text_string(&format!("PREVIEW - not signed - {old}")));
        }
    }
    let mut out = vec![];
    doc.save_to(&mut out).map_err(|e| { eprintln!("[sign-preview] {}: {e}", c.id); ApiError::bad("We couldn’t prepare the preview. Try again in a minute.") })?;
    Ok(pdf_response(out, &c.title, &c.id, "preview", true))
}

// ───────────── sign / decline ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignBody { #[serde(default)] consent: bool, #[serde(default)] intent: bool, document_hash: String, preview_hash: Option<String> }

/// signDocument(): signs with exactly the image checked on the Preview step, bound to the document version shown.
pub async fn sign(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>, Json(p): Json<SignBody>) -> ApiResult<Value> {
    let db = &state.db;
    let (s, c, signers) = load_signer(db, &token).await?;
    assert_turn(&s, &c, &signers)?;
    if !p.consent { return Err(ApiError::bad("You must agree to use electronic records and signatures")); }
    if !p.intent { return Err(ApiError::bad("Please confirm you intend to sign")); }
    if !authed(&s) { return Err(ApiError::bad("Please verify your identity again.")); }
    let Some(preview_hash) = p.preview_hash.filter(|h| h.len() == 64) else { return Err(ApiError::bad("Please add your signature.")) };
    let (Some(image), Some(method)) = (s.pending_signature_data.clone(), s.pending_signature_type.clone()) else {
        return Err(ApiError::bad("Your signature changed since you previewed it. Preview it again before signing."));
    };
    if doc::sha256_hex(image.as_bytes()) != preview_hash { return Err(ApiError::bad("Your signature changed since you previewed it. Preview it again before signing.")); }
    let current = document_hash(&c.title, &full_text(&c));
    if c.document_hash.as_deref() != Some(current.as_str()) || p.document_hash != current { return Err(ApiError::bad("The document changed since you opened it. Reload and review again.")); }

    let m = meta(&headers);
    let now = util::now();
    // Only if this signer is still unsigned, the contract still out for signature and the pending image still the
    // one previewed (no void / sign race, no swap between two tabs).
    let signed = sqlx::query(r#"update "Signer" set status = 'SIGNED', "consentAt" = $2, "signatureType" = $3, "signatureData" = $4, "signedAt" = $2, ip = $5, "userAgent" = $6,
            "pendingSignatureData" = null, "pendingSignatureType" = null, "pendingAt" = null
        where id = $1 and status in ('PENDING', 'VIEWED') and "pendingSignatureData" = $4
          and exists (select 1 from "Contract" where id = "Signer"."contractId" and status = 'SENT')"#)
        .bind(&s.id).bind(now).bind(&method).bind(&image).bind(&m.ip).bind(&m.ua).execute(db).await?;
    if signed.rows_affected() != 1 { return Err(ApiError::bad("This contract can no longer be signed.")); }
    // The signature is stored. From here nothing may turn this into an error for the signer: the audit events are
    // written first, and the follow-ups (notice, next signer, sealing) only log.
    let actor = actor_of(&s);
    append_event(db, &c.id, "CONSENTED", &actor, Some("agreed to ESIGN/eIDAS electronic records & signature disclosure"), &m).await?;
    append_event(db, &c.id, "SIGNED", &actor, Some(&format!("{} signature (method: {}, previewed); document sha256 {current}; signature image sha256 {preview_hash}", method.to_lowercase(), method_word(&method))), &m).await?;
    if let Err(e) = after_signed(db, &c, &s, &m).await { eprintln!("[sign] follow-up failed: {}", e.1); }
    Ok(Json(json!({ "ok": true })))
}

async fn after_signed(db: &sqlx::PgPool, c: &C, s: &Sg, m: &Meta) -> Result<(), ApiError> {
    notify(db, &[Some(c.created_by_id.clone())], Notify { kind: "SIGNED", title: format!("{} signed “{}”", s.name, c.title), body: None, href: format!("/contracts/{}", c.id), actor_name: Some(s.name.clone()) }, None).await?;
    let fresh = signers_of(db, &c.id).await?;
    if fresh.iter().all(|x| x.status == "SIGNED") {
        if let Err(e) = super::sealing::complete(db, &c.id, m).await { eprintln!("[sign] sealing failed; an owner can retry from the contract page: {}", e.1); }
    } else if c.sequential {
        let next = active_ids(true, &fresh);
        for n in fresh.iter().filter(|x| next.contains(&x.id)) { invite(db, &c.title, n, &c.creator_name, false).await?; }
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct DeclineBody { #[serde(default)] reason: String }

pub async fn decline(State(state): State<Shared>, headers: HeaderMap, Path(token): Path<String>, Json(p): Json<DeclineBody>) -> ApiResult<Value> {
    let db = &state.db;
    let (s, c, signers) = load_signer(db, &token).await?;
    assert_turn(&s, &c, &signers)?;
    if !authed(&s) { return Err(ApiError::bad("Please verify your identity first.")); }
    let r: String = p.reason.trim().chars().take(500).collect();
    if r.is_empty() { return Err(ApiError::bad("Please give a reason.")); }
    let done = sqlx::query(r#"update "Signer" set status = 'DECLINED', "declineReason" = $2
        where id = $1 and status in ('PENDING', 'VIEWED') and exists (select 1 from "Contract" where id = "Signer"."contractId" and status = 'SENT')"#)
        .bind(&s.id).bind(&r).execute(db).await?;
    if done.rows_affected() != 1 { return Err(ApiError::bad("This contract can no longer be declined.")); }
    sqlx::query(r#"update "Contract" set status = 'DECLINED' where id = $1"#).bind(&c.id).execute(db).await?;
    append_event(db, &c.id, "DECLINED", &actor_of(&s), Some(&r), &meta(&headers)).await?;
    notify(db, &[Some(c.created_by_id.clone())], Notify { kind: "DECLINED", title: format!("{} declined “{}”", s.name, c.title), body: Some(r.clone()), href: format!("/contracts/{}", c.id), actor_name: Some(s.name.clone()) }, None).await?;
    crate::mail_contracts::declined(db, &c.id, &c.created_by_id, &s.name, &c.title, &r).await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn png(w: u32, h: u32, px: &[u8]) -> String {
        let mut out = vec![];
        { let mut e = png::Encoder::new(&mut out, w, h); e.set_color(png::ColorType::Rgba); e.set_depth(png::BitDepth::Eight); e.write_header().unwrap().write_image_data(px).unwrap(); }
        format!("{PNG_PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(out))
    }
    #[test]
    fn signature_checks() {
        let blank = png(50, 20, &[0u8; 50 * 20 * 4]);
        assert_eq!(sanitize_signature(&blank, "DRAWN").unwrap_err(), "Please add your signature.");
        let mut px = vec![0u8; 50 * 20 * 4];
        for i in 0..100 { px[i * 4 + 3] = 255; }
        assert!(sanitize_signature(&png(50, 20, &px), "TYPED").unwrap().starts_with(PNG_PREFIX));
        assert_eq!(sanitize_signature("data:image/png;base64,AAAA", "DRAWN").unwrap_err(), "Invalid signature image.");
        assert_eq!(sanitize_signature(&png(4001, 1, &vec![0u8; 4001 * 4]), "DRAWN").unwrap_err(), "Signature image is too large.");
    }
    #[test]
    fn otp_digest_is_keyed() {
        let a = otp_digest(b"secret-one-0123456789abcdefghijkl", "123456", "s1");
        assert_eq!(a.len(), 64);
        assert_ne!(a, otp_digest(b"secret-one-0123456789abcdefghijkl", "123456", "s2"));
        assert_ne!(a, otp_digest(b"secret-two-0123456789abcdefghijkl", "123456", "s1"));
    }
}
