//! Chat files (src/app/api/chat/upload, src/app/api/chat/files/[id], src/lib/upload-store.ts and channelFiles()).
//! Files are untrusted: the type comes from magic bytes against an allow-list (never the browser's Content-Type or
//! the extension alone), sizes are capped, and bytes live outside the web root under random keys (.data/uploads,
//! shared with the Next app and contract branding). Unsent uploads are visible to their uploader only.
use crate::chat::{can_access, guard, iso, valid_id, ChatMe};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};

fn max_upload() -> usize { std::env::var("CHAT_UPLOAD_MAX_MB").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(25).max(1) * 1024 * 1024 }
fn quota() -> i64 { std::env::var("CHAT_STORAGE_QUOTA_GB").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or(10).max(1) * 1024 * 1024 * 1024 }
pub const MAX_VOICE_SECONDS: i64 = 300;
fn upload_dir() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into())) }
fn key_ok(k: &str) -> bool { k.len() == 48 && k.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) }

fn store_bytes(bytes: &[u8]) -> std::io::Result<String> {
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
fn read_bytes(key: &str) -> Option<Vec<u8>> { if key_ok(key) { std::fs::read(upload_dir().join(key)).ok() } else { None } }
pub fn remove_bytes(keys: impl IntoIterator<Item = String>) {
    for k in keys.into_iter().filter(|k| key_ok(k)) { let _ = std::fs::remove_file(upload_dir().join(k)); }
}

/// detectType(): (mime, kind, ext) for an allowed file, from its first bytes and (for some types) its extension.
pub fn detect_type(buf: &[u8], filename: &str) -> Option<(&'static str, &'static str, String)> {
    let ext = filename.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default();
    let at = |sig: &[u8], i: usize| buf.len() >= i + sig.len() && &buf[i..i + sig.len()] == sig;
    let has = |needle: &[u8], within: usize| buf[..buf.len().min(within)].windows(needle.len()).any(|w| w == needle);
    if at(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0) { return Some(("image/png", "IMAGE", "png".into())); }
    if at(&[0xff, 0xd8, 0xff], 0) { return Some(("image/jpeg", "IMAGE", "jpg".into())); }
    if at(b"GIF87a", 0) || at(b"GIF89a", 0) { return Some(("image/gif", "IMAGE", "gif".into())); }
    if at(b"RIFF", 0) && at(b"WEBP", 8) { return Some(("image/webp", "IMAGE", "webp".into())); }
    if at(b"%PDF-", 0) { return Some(("application/pdf", "FILE", "pdf".into())); }
    // Voice messages from the recorder: only under its own extensions, so a .webm/.mp4 video is never relabelled audio.
    if ext == "webm" && at(&[0x1a, 0x45, 0xdf, 0xa3], 0) && has(b"webm", 64) { return Some(("audio/webm", "AUDIO", "webm".into())); }
    if ext == "m4a" && at(b"ftyp", 4) { return Some(("audio/mp4", "AUDIO", "m4a".into())); }
    if at(&[0x50, 0x4b, 0x03, 0x04], 0) {
        let ooxml = match ext.as_str() {
            "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            _ => None,
        };
        if let Some(m) = ooxml.filter(|_| has(b"[Content_Types].xml", buf.len())) { return Some((m, "FILE", ext)); }
        if ext == "zip" { return Some(("application/zip", "FILE", "zip".into())); }
        return None;
    }
    let text = match ext.as_str() { "txt" => Some("text/plain"), "csv" => Some("text/csv"), "md" => Some("text/markdown"), _ => None };
    if let Some(m) = text {
        if !buf.contains(&0) && std::str::from_utf8(buf).is_ok() { return Some((m, "FILE", ext)); }
    }
    None // SVG, HTML, executables, scripts… are refused
}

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

fn err(status: StatusCode, m: &str) -> ApiError { ApiError(status, m.into()) }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadQ {
    channel_id: Option<String>,
    /// An end-to-end encrypted file: the browser encrypted it (AES-GCM, key inside the message), so its type can't be
    /// checked here. It is stored as opaque bytes and only ever served as a download (never inline).
    e2ee: Option<String>,
}

/// POST /chat/upload?channelId=…: the raw file as the body. Members of the channel only, same-origin only.
pub async fn upload(State(state): State<Shared>, ChatMe(me): ChatMe, headers: HeaderMap, Query(q): Query<UploadQ>, body: Bytes) -> Result<Response, ApiError> {
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    let cross_origin = match (h("origin"), h("host")) { (Some(o), Some(host)) => o.split_once("://").map(|x| x.1) != Some(host), _ => false };
    if h("sec-fetch-site").is_some_and(|s| s != "same-origin") || cross_origin { return Err(err(StatusCode::FORBIDDEN, "Cross-site upload refused")); }
    if !crate::chat::chat_on(&state.db).await? { return Err(err(StatusCode::FORBIDDEN, "Chat is turned off for this workspace")); }
    if util::hit(&format!("upload:{}", me.id), 40, 600).is_err() { return Err(err(StatusCode::TOO_MANY_REQUESTS, "You’re uploading too fast. Try again in a few minutes.")); }
    let channel = q.channel_id.unwrap_or_default();
    let raw_name: String = h("x-file-name").and_then(percent_decode).unwrap_or_else(|| "file".into()).chars().take(300).collect();
    if !valid_id(&channel) { return Err(ApiError::not_found("Channel not found")); }
    let ch = can_access(&state.db, &me, &channel).await?;
    if !ch.is_some_and(|c| c.member) { return Err(ApiError::not_found("Channel not found")); }
    let max = max_upload();
    if body.len() > max { return Err(err(StatusCode::PAYLOAD_TOO_LARGE, &format!("Files can be up to {} MB.", max / 1048576))); }
    if body.is_empty() { return Err(ApiError::bad("That file is empty.")); }
    let encrypted = q.e2ee.as_deref() == Some("1");
    let typed = if encrypted { Some(("application/octet-stream", "FILE", "bin".to_string())) } else { detect_type(&body, &raw_name) };
    let Some((mime, kind, ext)) = typed else {
        return Err(err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "That file type isn’t allowed. Send images (PNG, JPG, GIF, WebP), PDF, Word, Excel, PowerPoint, ZIP, CSV or text files."));
    };
    let mut duration: Option<i32> = None;
    if kind == "AUDIO" {
        if let Some(d) = h("x-duration").and_then(|d| d.parse::<f64>().ok()).filter(|d| d.is_finite()).map(|d| d.round() as i64) {
            if d > MAX_VOICE_SECONDS + 5 { return Err(err(StatusCode::PAYLOAD_TOO_LARGE, &format!("Voice messages can be up to {} minutes.", MAX_VOICE_SECONDS / 60))); }
            duration = Some(d.max(1) as i32);
        }
    }
    let (used,): (Option<i64>,) = sqlx::query_as(r#"select sum(size)::bigint from "Attachment""#).fetch_one(&state.db).await?;
    if used.unwrap_or(0) + body.len() as i64 > quota() { return Err(err(StatusCode::INSUFFICIENT_STORAGE, "Workspace storage is full. Ask an owner to free up space.")); }
    // Housekeeping: drop uploads that were never sent (older than a day).
    let stale: Vec<(String,)> = sqlx::query_as(
        r#"delete from "Attachment" where id in (select id from "Attachment" where "messageId" is null and "createdAt" < $1 limit 50) returning "storageKey""#,
    )
    .bind(util::now() - chrono::Duration::days(1)).fetch_all(&state.db).await?;
    remove_bytes(stale.into_iter().map(|s| s.0));
    let key = store_bytes(&body).map_err(|e| {
        eprintln!("[chat-upload] storing failed: {e}");
        err(StatusCode::INTERNAL_SERVER_ERROR, "Upload failed. Try again.")
    })?;
    use sha2::{Digest, Sha256};
    let sha: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
    let name = if encrypted { "encrypted.bin".to_string() } else { crate::contracts::branding::clean_filename(&raw_name, &ext) };
    let id = util::new_id();
    sqlx::query(
        r#"insert into "Attachment" (id, "channelId", "messageId", "uploaderId", name, mime, kind, "durationSec", size, sha256, "storageKey", "createdAt")
           values ($1, $2, null, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
    )
    .bind(&id).bind(&channel).bind(&me.id).bind(&name).bind(mime).bind(kind).bind(duration).bind(body.len() as i32).bind(&sha).bind(&key).bind(util::now())
    .execute(&state.db).await?;
    let v = json!({ "id": id, "name": name, "mime": mime, "kind": kind, "size": body.len(), "durationSec": duration });
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(v)).into_response())
}

fn content_disposition(kind: &str, name: &str) -> String {
    let fallback: String = name.chars().map(|c| if !(' '..='~').contains(&c) || c == '"' || c == '\\' { '_' } else { c }).collect();
    let enc: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("{kind}; filename=\"{fallback}\"; filename*=UTF-8''{enc}")
}

#[derive(Deserialize)]
pub struct FileQ { download: Option<String> }

/// GET /chat/files/{id}: members of the channel only. Images and voice messages inline, everything else downloads.
pub async fn file(State(state): State<Shared>, ChatMe(me): ChatMe, headers: HeaderMap, Path(id): Path<String>, Query(q): Query<FileQ>) -> Result<Response, ApiError> {
    let nf = || ApiError::not_found("Not found");
    if !valid_id(&id) || !crate::chat::chat_on(&state.db).await? { return Err(nf()); }
    type Row = (String, Option<String>, String, String, String, String, String, Option<NaiveDateTime>);
    let row: Option<Row> = sqlx::query_as(
        r#"select a."channelId", a."messageId", a."uploaderId", a.name, a.mime, a.kind, a."storageKey", m."deletedAt"
           from "Attachment" a left join "Message" m on m.id = a."messageId" where a.id = $1"#,
    )
    .bind(&id).fetch_optional(&state.db).await?;
    let (channel, message, uploader, name, mime, kind, key, deleted) = row.ok_or_else(nf)?;
    if if message.is_none() { uploader != me.id } else { deleted.is_some() } { return Err(nf()); }
    if !can_access(&state.db, &me, &channel).await?.is_some_and(|c| c.member) { return Err(nf()); }
    let bytes = read_bytes(&key).ok_or_else(nf)?;
    let inline = (kind == "IMAGE" || kind == "AUDIO") && q.download.as_deref() != Some("1");
    let mut hs = vec![
        (header::CONTENT_TYPE, mime),
        (header::CONTENT_DISPOSITION, content_disposition(if inline { "inline" } else { "attachment" }, &name)),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox".into()),
        (header::CACHE_CONTROL, "private, max-age=3600".into()),
        (header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin".into()),
    ];
    // Media elements ask for byte ranges to play and seek audio.
    if kind == "AUDIO" {
        hs.push((header::ACCEPT_RANGES, "bytes".into()));
        let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-'));
        if let Some((a, b)) = range.filter(|(a, b)| !a.is_empty() || !b.is_empty()) {
            let size = bytes.len();
            let start = if a.is_empty() { size.saturating_sub(b.parse().unwrap_or(0)) } else { a.parse().unwrap_or(usize::MAX) };
            let end = if !a.is_empty() && !b.is_empty() { b.parse::<usize>().unwrap_or(size - 1).min(size - 1) } else { size - 1 };
            if start >= size || start > end {
                hs.push((header::CONTENT_RANGE, format!("bytes */{size}")));
                return Ok((StatusCode::RANGE_NOT_SATISFIABLE, map(hs)).into_response());
            }
            hs.push((header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}")));
            return Ok((StatusCode::PARTIAL_CONTENT, map(hs), bytes[start..=end].to_vec()).into_response());
        }
    }
    Ok((map(hs), bytes).into_response())
}

fn map(hs: Vec<(header::HeaderName, String)>) -> HeaderMap {
    let mut m = HeaderMap::new();
    for (k, v) in hs { if let Ok(v) = v.parse() { m.insert(k, v); } }
    m
}

/// GET /chat/channels/{id}/files (channelFiles): photos, files and links shared in the chat.
pub async fn files(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    can_access(db, &me, &id).await?.ok_or_else(|| ApiError::not_found("Channel not found"))?;
    // Encrypted files are listed in the chat only: their names and types are inside the encrypted message.
    const LIVE: &str = r#"from "Attachment" a join "Message" m on m.id = a."messageId" join "User" u on u.id = m."authorId" where a."channelId" = $1 and m."deletedAt" is null
        and not exists(select 1 from "E2eeMessage" e where e."messageId" = m.id)"#;
    let media: Vec<(String, String, i32, NaiveDateTime)> =
        sqlx::query_as(&format!(r#"select a.id, a.name, a.size, a."createdAt" {LIVE} and a.kind = 'IMAGE' order by a."createdAt" desc limit 60"#)).bind(&id).fetch_all(db).await?;
    let files: Vec<(String, String, String, i32, NaiveDateTime, String)> =
        sqlx::query_as(&format!(r#"select a.id, a.name, a.mime, a.size, a."createdAt", u.name {LIVE} and a.kind = 'FILE' order by a."createdAt" desc limit 100"#)).bind(&id).fetch_all(db).await?;
    let counts: (i64, i64) = sqlx::query_as(&format!(r#"select count(*) filter (where a.kind = 'IMAGE'), count(*) filter (where a.kind = 'FILE') {LIVE}"#)).bind(&id).fetch_one(db).await?;
    let link_msgs: Vec<(String, String, NaiveDateTime, String)> = sqlx::query_as(
        r#"select m.id, m.body, m."createdAt", u.name from "Message" m join "User" u on u.id = m."authorId"
           where m."channelId" = $1 and m."deletedAt" is null and m.body like '%http%' order by m."createdAt" desc limit 300"#,
    )
    .bind(&id).fetch_all(db).await?;
    let (used,): (Option<i64>,) = sqlx::query_as(r#"select sum(size)::bigint from "Attachment""#).fetch_one(db).await?;
    let mut links = vec![];
    for (mid, body, at, author) in &link_msgs {
        for url in find_urls(body) { links.push(json!({ "url": url, "at": iso(*at), "author": author, "messageId": mid })); }
    }
    links.truncate(100);
    Ok(Json(json!({
        "media": media.iter().map(|m| json!({ "id": m.0, "name": m.1, "size": m.2, "at": iso(m.3) })).collect::<Vec<_>>(),
        "files": files.iter().map(|f| json!({ "id": f.0, "name": f.1, "mime": f.2, "size": f.3, "at": iso(f.4), "author": f.5 })).collect::<Vec<_>>(),
        "counts": { "media": counts.0, "files": counts.1, "links": links.len() },
        "links": links,
        "storage": { "used": used.unwrap_or(0), "quota": quota() },
    })))
}

/// URLs in a message (/https?:\/\/[^\s<>"']+/g), trailing punctuation trimmed.
pub fn find_urls(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        let s = &rest[i..];
        let scheme = if s.starts_with("https://") { 8 } else if s.starts_with("http://") { 7 } else { rest = &rest[i + 4..]; continue };
        let len = s[scheme..].find(|c: char| c.is_whitespace() || "<>\"'".contains(c)).map(|n| n + scheme).unwrap_or(s.len());
        if len > scheme {
            out.push(s[..len].trim_end_matches(|c: char| ").,;:!?".contains(c)).to_string());
        }
        rest = &s[len.max(scheme)..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_types() {
        assert_eq!(detect_type(b"\x89PNG\r\n\x1a\nrest", "x.png").map(|t| t.1), Some("IMAGE"));
        assert_eq!(detect_type(b"%PDF-1.7", "a.pdf").map(|t| t.0), Some("application/pdf"));
        assert_eq!(detect_type(b"hello,world\n", "a.csv").map(|t| t.0), Some("text/csv"));
        assert!(detect_type(b"<svg></svg>", "a.svg").is_none());
        assert!(detect_type(b"hello", "a.html").is_none());
        assert!(detect_type(b"PK\x03\x04junk", "a.docx").is_none());
        assert_eq!(detect_type(b"PK\x03\x04junk", "a.zip").map(|t| t.0), Some("application/zip"));
    }

    #[test]
    fn urls() {
        assert_eq!(find_urls("see https://a.test/x, and http://b.test."), vec!["https://a.test/x", "http://b.test"]);
        assert!(find_urls("no links, just http talk").is_empty());
        assert!(content_disposition("attachment", "Ré port.pdf").contains("filename*=UTF-8''R%C3%A9%20port.pdf"));
    }
}
