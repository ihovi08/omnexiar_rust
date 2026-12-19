//! Contract branding (lib/contracts/branding.ts, lib/actions/contract-branding.ts, /api/contracts/branding,
//! /api/contracts/branding/file, /api/contracts/branding/preview, /api/brand/[id]/logo). Figma: New contract →
//! Branding, Contract templates → Branding, Settings → Invoicing & VAT → Contract branding.
//! A logo (PNG) and a page template / letterhead (PDF) per contract, per template (locked for contracts made from
//! it) and a workspace default. Files are untrusted: type by magic bytes, size and dimension caps, and both are
//! rebuilt from scratch before storing (the PNG re-encoded from its pixels; PDF pages re-drawn into a new
//! document), so metadata, scripts, annotations and form fields in an upload never reach a sealed contract.
//! The browser only ever holds signed references, never storage keys.
use super::editor::Files;
use super::*;
use crate::pdf_writer::{Info, Pdf};
use axum::body::Bytes;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;

pub const LOGO_MAX: usize = 1024 * 1024;
pub const LETTER_MAX: usize = 5 * 1024 * 1024;
const A4: (f64, f64) = (595.28, 841.89);
const REF_TTL_MS: i64 = 7 * 86_400_000;
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

fn err(status: StatusCode, m: &str) -> ApiError { ApiError(status, m.into()) }

// ───────────── Storage (upload-store.ts) ─────────────

fn upload_dir() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into())) }

/// storeBytes(): a random 48-hex key that never contains user input, outside the web root, owner-only.
pub(crate) fn store_bytes(bytes: &[u8]) -> std::io::Result<String> {
    use rand::RngCore;
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = upload_dir();
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    let key: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join(&key))?;
    f.write_all(bytes)?;
    Ok(key)
}

pub(crate) fn read_bytes(key: &str) -> Option<Vec<u8>> {
    if !key_ok(key) { return None; }
    std::fs::read(upload_dir().join(key)).ok()
}

/// cleanFilename(): the base name without control, bidi or reserved characters, a 100-character stem, our extension.
pub(crate) fn clean_filename(raw: &str, ext: &str) -> String {
    let raw = raw.replace('\\', "/");
    let base = raw.rsplit('/').next().unwrap_or("");
    let bad = |c: char| (c as u32) < 0x20 || c == '\u{7f}' || ('\u{202a}'..='\u{202e}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c) || "\"<>|:*?".contains(c);
    let base: String = base.chars().filter(|c| !bad(*c)).collect();
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem = match base.rfind('.') { Some(i) => &base[..i], None => &base[..] };
    let stem: String = stem.chars().take(100).collect();
    format!("{}.{ext}", if stem.is_empty() { "file" } else { &stem })
}

// ───────────── Validation ─────────────

/// validateLogo(): PNG only, ≤ 1 MB, ≤ 2000 × 2000 px; re-encoded from its pixels as 8-bit RGBA.
pub(crate) fn validate_logo(buf: &[u8], raw_name: &str) -> Result<(Vec<u8>, String), String> {
    if buf.len() > LOGO_MAX { return Err("Logos can be up to 1 MB.".into()); }
    let head: String = buf[..buf.len().min(2048)].iter().map(|&b| b as char).collect::<String>().to_lowercase();
    let svg = head.match_indices("<svg").any(|(i, _)| head[i + 4..].chars().next().is_some_and(|c| c == '>' || c.is_whitespace()));
    if buf.starts_with(&[0xff, 0xd8, 0xff]) || svg { return Err("Logos must be PNG files. Export your SVG or JPG logo as a PNG.".into()); }
    if buf.len() < 33 || !buf.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) || &buf[12..16] != b"IHDR" { return Err("That isn’t a PNG image.".into()); }
    let w = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]);
    let h = u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]);
    if w == 0 || h == 0 || w > 2000 || h > 2000 { return Err("Logos can be up to 2000 × 2000 pixels.".into()); }
    let damaged = || "That PNG file is damaged.".to_string();
    let img = indexed_safe_decode(buf).ok_or_else(damaged)?;
    let mut out = vec![];
    {
        let mut enc = png::Encoder::new(&mut out, img.width as u32, img.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().map_err(|_| damaged())?.write_image_data(&img.data).map_err(|_| damaged())?;
    }
    Ok((out, clean_filename(raw_name, "png")))
}

/// PNG → RGBA pixels, palette images included (EXPAND turns them into RGB or RGBA).
fn indexed_safe_decode(buf: &[u8]) -> Option<crate::signature_clean::Rgba> { super::signing::decode_rgba(buf) }

/// validateLetterhead(): PDF only, ≤ 5 MB, not encrypted. Pages 1–2 are re-drawn onto clean A4 pages
/// (page 1 = first page, page 2 = following pages).
pub(crate) fn validate_letterhead(buf: &[u8], raw_name: &str) -> Result<(Vec<u8>, String, usize), String> {
    if buf.len() > LETTER_MAX { return Err("Page templates can be up to 5 MB.".into()); }
    if buf.starts_with(&[0x50, 0x4b, 0x03, 0x04]) { return Err("Page templates must be PDF. Save your Word letterhead as PDF and upload that.".into()); }
    if !buf.starts_with(b"%PDF-") { return Err("That isn’t a PDF file.".into()); }
    let locked = || "That PDF is password-protected. Upload one without a password.".to_string();
    let unreadable = || "That PDF couldn’t be read. Export it again and retry.".to_string();
    match lopdf::Document::load_mem(buf) {
        Ok(d) if d.is_encrypted() => return Err(locked()),
        Ok(d) if d.get_pages().is_empty() => return Err("That PDF has no pages.".into()),
        Ok(_) => {}
        Err(e) => return Err(if e.to_string().to_lowercase().contains("encrypt") { locked() } else { unreadable() }),
    }
    let mut p = Pdf::new(false);
    let forms = p.embed_pdf_pages(buf).map_err(|e| if e.contains("encrypt") { locked() } else { unreadable() })?;
    for f in &forms {
        let page = p.add_page(false);
        let (fw, fh) = f.size();
        let s = (A4.0 / fw).min(A4.1 / fh);
        let (w, h) = (fw * s, fh * s);
        p.form(page, f, (A4.0 - w) / 2.0, (A4.1 - h) / 2.0, w, h);
    }
    let stem = clean_filename(raw_name, "pdf");
    let (mut doc, _) = p.finish(Info { title: stem.trim_end_matches(".pdf").to_string(), author: String::new(), subject: "Page template".into(), created: util::now() });
    let mut out = vec![];
    doc.save_to(&mut out).map_err(|_| unreadable())?;
    Ok((out, stem, forms.len()))
}

// ───────────── Signed references ─────────────

type Mac256 = Hmac<Sha256>;
fn ref_key(secret: &[u8]) -> Vec<u8> {
    let mut m = Mac256::new_from_slice(secret).unwrap();
    m.update(b"fd-brand-ref-v1");
    m.finalize().into_bytes().to_vec()
}
fn mac_of(secret: &[u8], payload: &str) -> Vec<u8> {
    let mut m = Mac256::new_from_slice(&ref_key(secret)).unwrap();
    m.update(payload.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// signRef(): what the browser sees instead of the storage key, valid for 7 days.
pub(crate) fn sign_ref(secret: &[u8], kind: &str, key: &str, name: &str) -> Value {
    let e = util::now().and_utc().timestamp_millis() + REF_TTL_MS;
    let payload = B64.encode(json!({ "t": kind, "k": key, "n": name, "e": e }).to_string());
    let mac = B64.encode(mac_of(secret, &payload));
    json!({ "ref": format!("{payload}.{mac}"), "name": name })
}

/// parseRef(): the file behind a reference made by sign_ref for this kind; None when forged, expired or the wrong kind.
pub(crate) fn parse_ref(secret: &[u8], kind: &str, r: &str) -> Option<(String, String)> {
    use subtle::ConstantTimeEq;
    if r.len() > 1000 { return None; }
    let (payload, mac) = r.split_once('.')?;
    if payload.is_empty() || mac.is_empty() || mac.contains('.') { return None; }
    let got = B64.decode(mac).ok()?;
    let want = mac_of(secret, payload);
    if got.len() != want.len() || !bool::from(got.ct_eq(&want)) { return None; }
    let v: Value = serde_json::from_slice(&B64.decode(payload).ok()?).ok()?;
    let key = v["k"].as_str().filter(|k| key_ok(k))?;
    let name = v["n"].as_str()?;
    if v["t"].as_str() != Some(kind) || v["e"].as_i64().is_none_or(|e| e <= util::now().and_utc().timestamp_millis()) { return None; }
    Some((key.to_string(), name.chars().take(120).collect()))
}

/// toView(): stored files → { logo: { ref, name } | null, letterhead: … }.
pub(crate) fn files_view(secret: &[u8], f: &Files) -> Value {
    json!({
        "logo": f.0.as_ref().map(|k| sign_ref(secret, "logo", k, f.1.as_deref().unwrap_or("logo.png"))),
        "letterhead": f.2.as_ref().map(|k| sign_ref(secret, "letterhead", k, f.3.as_deref().unwrap_or("letterhead.pdf"))),
    })
}

/// Client input: a reference for each file, or null to have none.
#[derive(Deserialize, Default, Clone)]
pub struct BrandIn { logo: Option<String>, letterhead: Option<String> }

/// brandingFromInput().
pub(crate) fn files_from_input(secret: &[u8], b: &BrandIn) -> Result<Files, ApiError> {
    let pick = |kind: &str, r: &Option<String>| -> Result<(Option<String>, Option<String>), ApiError> {
        match r.as_deref().filter(|r| !r.is_empty()) {
            None => Ok((None, None)),
            Some(r) => parse_ref(secret, kind, r).map(|(k, n)| (Some(k), Some(n)))
                .ok_or_else(|| ApiError::bad("The branding upload expired. Upload the file again.")),
        }
    };
    let ((a, b2), (c, d)) = (pick("logo", &b.logo)?, pick("letterhead", &b.letterhead)?);
    Ok((a, b2, c, d))
}

fn describe(f: &Files) -> String { format!("logo {}, page template {}", f.1.as_deref().unwrap_or("none"), f.3.as_deref().unwrap_or("none")) }

// ───────────── Routes ─────────────

#[derive(Deserialize)]
pub struct KindQ { kind: Option<String> }

/// /api/contracts/branding?kind=logo|letterhead: the raw file as the body (not multipart). Owners only, same-origin only.
pub async fn upload(State(state): State<Shared>, me: Me, headers: HeaderMap, Query(q): Query<KindQ>, body: Bytes) -> Result<Response, ApiError> {
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    let cross_origin = match (h("origin"), h("host")) {
        (Some(o), Some(host)) => o.split_once("://").map(|x| x.1) != Some(host),
        _ => false,
    };
    if h("sec-fetch-site").is_some_and(|s| s != "same-origin") || cross_origin { return Err(err(StatusCode::FORBIDDEN, "Cross-site upload refused")); }
    if me.role != "ADMIN" { return Err(err(StatusCode::FORBIDDEN, "Only owners can change contract branding.")); }
    if util::hit(&format!("brand-upload:{}", me.id), 30, 600).is_err() {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "You’re uploading too fast. Try again in a few minutes."));
    }
    let kind = match q.kind.as_deref() { Some(k @ ("logo" | "letterhead")) => k, _ => return Err(ApiError::bad("Unknown upload")) };
    let fallback = if kind == "logo" { "logo.png" } else { "letterhead.pdf" };
    let raw_name: String = h("x-file-name").and_then(percent_decode).unwrap_or_else(|| fallback.into()).chars().take(300).collect();
    let (max, too_big) = if kind == "logo" { (LOGO_MAX, "Logos can be up to 1 MB.") } else { (LETTER_MAX, "Page templates can be up to 5 MB.") };
    if body.len() > max { return Err(err(StatusCode::PAYLOAD_TOO_LARGE, too_big)); }
    if body.is_empty() { return Err(ApiError::bad("That file is empty.")); }
    let r = if kind == "logo" { validate_logo(&body, &raw_name) } else { validate_letterhead(&body, &raw_name).map(|(b, n, _)| (b, n)) };
    let (bytes, name) = r.map_err(|e| err(StatusCode::UNSUPPORTED_MEDIA_TYPE, &e))?;
    let key = store_bytes(&bytes).map_err(|e| {
        eprintln!("[brand-upload] storing failed: {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Upload failed. Try again.")
    })?;
    let mut v = sign_ref(&state.secret, kind, &key, &name);
    v["size"] = json!(bytes.len());
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(v)).into_response())
}

/// decodeURIComponent(); None when malformed.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8(out).ok()
}

fn png_response(bytes: Vec<u8>, cache: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, cache), (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        ],
        bytes,
    ).into_response()
}

#[derive(Deserialize)]
pub struct RefQ { #[serde(rename = "ref")] r: Option<String>, logo: Option<String>, letterhead: Option<String> }

/// /api/contracts/branding/file?ref=: thumbnail of an uploaded contract logo. Owners only.
pub async fn file(State(state): State<Shared>, me: Me, Query(q): Query<RefQ>) -> Result<Response, ApiError> {
    if me.role != "ADMIN" { return Err(ApiError::not_found("Not found")); }
    let (key, _) = q.r.as_deref().and_then(|r| parse_ref(&state.secret, "logo", r)).ok_or_else(|| ApiError::not_found("Not found"))?;
    let bytes = read_bytes(&key).ok_or_else(|| ApiError::not_found("Not found"))?;
    Ok(png_response(bytes, "private, max-age=3600"))
}

/// /api/brand/{id}/logo: a trading name's logo (Settings → Trading names). Public: email clients and the signing page
/// fetch it without a session, and a logo is not private. Only PNGs re-encoded by the server are ever stored.
pub async fn trading_logo(State(state): State<Shared>, Path(id): Path<String>) -> Result<Response, ApiError> {
    if id.len() > 40 { return Err(ApiError::not_found("Not found")); }
    let key: Option<Option<String>> = sqlx::query_scalar(r#"select "logoKey" from "TradingName" where id = $1 and "archivedAt" is null"#).bind(&id).fetch_optional(&state.db).await?;
    let bytes = key.flatten().and_then(|k| read_bytes(&k)).ok_or_else(|| ApiError::not_found("Not found"))?;
    Ok(png_response(bytes, "public, max-age=86400"))
}

/// /api/contracts/branding/preview?logo=&letterhead=: a sample contract drawn by the sealed-PDF renderer with the
/// chosen logo and page template, so creators see where the text sits inside the template's margins. Owners only.
pub async fn preview(State(state): State<Shared>, me: Me, Query(q): Query<RefQ>) -> Result<Response, ApiError> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::not_found("Not found")); }
    if util::hit(&format!("brand-preview:{}", me.id), 30, 600).is_err() { return Err(err(StatusCode::TOO_MANY_REQUESTS, "Too many requests")); }
    let read = |kind: &str, r: &Option<String>| r.as_deref().and_then(|r| parse_ref(&state.secret, kind, r)).and_then(|(k, _)| read_bytes(&k));
    let (logo, letterhead) = (read("logo", &q.logo), read("letterhead", &q.letterhead));
    let company = editor::company_name(db).await?;
    let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
    let bytes = super::pdf::branding_sample(&company, &me.name, &email, logo, letterhead).map_err(|e| {
        eprintln!("[brand-preview] {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't build the preview. Check the page template, then try again.")
    })?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf"), (header::CONTENT_DISPOSITION, "inline; filename=\"branding-preview.pdf\""),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    ).into_response())
}

/// Settings → Invoicing & VAT → Contract branding (the workspace default). Owners only.
pub async fn workspace(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can change workspace settings.")); }
    let f = editor::workspace_files(&state.db).await?;
    Ok(Json(json!({ "branding": files_view(&state.secret, &f) })))
}

/// setWorkspaceBranding(): new contracts start with it unless the sender changes it or the template has its own.
pub async fn set_workspace(State(state): State<Shared>, me: Me, Json(b): Json<BrandIn>) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can change workspace settings.")); }
    util::hit(&format!("brand-settings:{}", me.id), 30, 600).map_err(|_| err(StatusCode::TOO_MANY_REQUESTS, "Too many changes. Try again in a few minutes."))?;
    let f = files_from_input(&state.secret, &b)?;
    let file = |k: &Option<String>, n: &Option<String>| k.as_ref().map(|k| json!({ "key": k, "name": n }));
    let value = json!({ "logo": file(&f.0, &f.1), "letterhead": file(&f.2, &f.3) }).to_string();
    sqlx::query(r#"insert into "WorkspaceSetting" (key, value, "updatedAt", "updatedById") values ('contractBranding', $1, $2, $3)
                   on conflict (key) do update set value = excluded.value, "updatedAt" = excluded."updatedAt", "updatedById" = excluded."updatedById""#)
        .bind(&value).bind(util::now()).bind(&me.id).execute(db).await?;
    audit(db, "SETTINGS_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some(("", "Contract branding (workspace default)")), Some(&describe(&f))).await;
    Ok(Json(json!({ "ok": true, "branding": files_view(&state.secret, &f) })))
}

/// setTemplateBranding(): every contract made from the template uses this branding; senders can't change it.
pub async fn set_template(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<BrandIn>) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can manage templates.")); }
    util::hit(&format!("templates:{}", me.id), 120, 3600).map_err(|_| err(StatusCode::TOO_MANY_REQUESTS, "Too many changes. Try again later."))?;
    if id.len() > 40 { return Err(ApiError::bad("Template not found")); }
    let t: Option<(String, Option<String>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        r#"select name, "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName" from "ContractTemplate" where id = $1 and "deletedAt" is null"#,
    ).bind(&id).fetch_optional(db).await?;
    let Some((name, lk, ln, pk, pn)) = t else { return Err(ApiError::bad("Template not found")) };
    let f = files_from_input(&state.secret, &b)?;
    let current = editor::files_of(&lk, &ln, &pk, &pn);
    if f.0 != current.0 || f.2 != current.2 {
        sqlx::query(r#"update "ContractTemplate" set "brandLogoKey" = $2, "brandLogoName" = $3, "brandLetterheadKey" = $4, "brandLetterheadName" = $5,
                       "updatedById" = $6, "updatedAt" = $7 where id = $1"#)
            .bind(&id).bind(&f.0).bind(&f.1).bind(&f.2).bind(&f.3).bind(&me.id).bind(util::now()).execute(db).await?;
        audit(db, "SETTINGS_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some((&id, &format!("Template branding: {name}"))), Some(&describe(&f))).await;
    }
    Ok(Json(json!({ "ok": true, "branding": files_view(&state.secret, &f) })))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = vec![];
        { let mut e = png::Encoder::new(&mut out, w, h); e.set_color(png::ColorType::Rgb); e.set_depth(png::BitDepth::Eight); e.write_header().unwrap().write_image_data(&vec![200u8; (w * h * 3) as usize]).unwrap(); }
        out
    }
    #[test]
    fn refs_and_files() {
        let s = b"secret-one-0123456789abcdefghijkl";
        let key = "a".repeat(48);
        let r = sign_ref(s, "logo", &key, "acme.png");
        let rf = r["ref"].as_str().unwrap();
        assert_eq!(parse_ref(s, "logo", rf), Some((key.clone(), "acme.png".into())));
        assert_eq!(parse_ref(s, "letterhead", rf), None);
        assert_eq!(parse_ref(b"secret-two-0123456789abcdefghijkl", "logo", rf), None);
        let mut forged = rf.to_string();
        forged.insert(3, 'x');
        assert_eq!(parse_ref(s, "logo", &forged), None);
        assert_eq!(clean_filename("C:\\docs\\My \u{202e}logo .final.PNG", "png"), "My logo .final.png");
        assert_eq!(clean_filename(".png", "png"), "file.png");
        assert_eq!(percent_decode("caf%C3%A9.png").as_deref(), Some("café.png"));
        assert_eq!(percent_decode("bad%zz"), None);
    }
    #[test]
    fn logo_checks() {
        let (out, name) = validate_logo(&png(40, 20), "logo.png").unwrap();
        assert_eq!(name, "logo.png");
        assert_eq!(&out[..8], &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(validate_logo(b"<?xml version=\"1.0\"?><svg xmlns=\"x\"></svg>", "a.svg").unwrap_err(), "Logos must be PNG files. Export your SVG or JPG logo as a PNG.");
        assert_eq!(validate_logo(&[0xff, 0xd8, 0xff, 0xe0, 0, 0], "a.jpg").unwrap_err(), "Logos must be PNG files. Export your SVG or JPG logo as a PNG.");
        assert_eq!(validate_logo(b"hello there, not an image at all.....", "a.png").unwrap_err(), "That isn’t a PNG image.");
        assert_eq!(validate_logo(&png(2001, 2), "big.png").unwrap_err(), "Logos can be up to 2000 × 2000 pixels.");
        let mut broken = png(40, 20);
        let n = broken.len();
        broken.truncate(n - 20);
        assert_eq!(validate_logo(&broken, "x.png").unwrap_err(), "That PNG file is damaged.");
        assert_eq!(validate_letterhead(b"PK\x03\x04rest", "a.docx").unwrap_err(), "Page templates must be PDF. Save your Word letterhead as PDF and upload that.");
        assert_eq!(validate_letterhead(b"hello", "a.pdf").unwrap_err(), "That isn’t a PDF file.");
    }
}
