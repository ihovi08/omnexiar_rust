//! Task comment files (app/api/boards/comment-files + discardCommentUpload, lib/upload-store.ts). Raw body with a size
//! cap, type from magic bytes against an allow-list, bytes outside the web root under random keys. Staff upload on tasks
//! whose board they may open (40 uploads per 10 minutes); the file waits unposted until a comment carries it.
//! Downloads: staff who may open the board (unposted: the uploader only); client users only files on comments visible
//! to their organisation, on tasks shared with them.
use crate::auth::{ClientMe, Me};
use crate::boards::{access, load_board, Access};
use crate::contracts::branding::{clean_filename, read_bytes};
use crate::{util, ApiError, Shared};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const MAX_UPLOAD_BYTES: usize = 25 * 1024 * 1024;
const QUOTA_BYTES: i64 = 10 * 1024 * 1024 * 1024;

fn err(status: StatusCode, m: &str) -> ApiError { ApiError(status, m.into()) }
fn valid_id(s: &str) -> bool { !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }
fn upload_dir() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into())) }
fn key_ok(k: &str) -> bool { k.len() == 48 && k.chars().all(|c| matches!(c, 'a'..='f' | '0'..='9')) }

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
fn remove_bytes(keys: &[String]) {
    for k in keys.iter().filter(|k| key_ok(k)) { let _ = std::fs::remove_file(upload_dir().join(k)); }
}

/// detectType(): (mime, kind, ext) from magic bytes + extension, or None when the file isn't allowed.
fn detect_type(buf: &[u8], name: &str) -> Option<(&'static str, &'static str, String)> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let at = |sig: &[u8], i: usize| buf.len() >= i + sig.len() && &buf[i..i + sig.len()] == sig;
    let has = |needle: &[u8]| buf.windows(needle.len()).any(|w| w == needle);
    if at(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0) { return Some(("image/png", "IMAGE", "png".into())); }
    if at(&[0xff, 0xd8, 0xff], 0) { return Some(("image/jpeg", "IMAGE", "jpg".into())); }
    if at(b"GIF87a", 0) || at(b"GIF89a", 0) { return Some(("image/gif", "IMAGE", "gif".into())); }
    if at(b"RIFF", 0) && at(b"WEBP", 8) { return Some(("image/webp", "IMAGE", "webp".into())); }
    if at(b"%PDF-", 0) { return Some(("application/pdf", "FILE", "pdf".into())); }
    if ext == "webm" && at(&[0x1a, 0x45, 0xdf, 0xa3], 0) && buf[..buf.len().min(64)].windows(4).any(|w| w == b"webm") { return Some(("audio/webm", "AUDIO", "webm".into())); }
    if ext == "m4a" && at(b"ftyp", 4) { return Some(("audio/mp4", "AUDIO", "m4a".into())); }
    if at(&[0x50, 0x4b, 0x03, 0x04], 0) {
        let ooxml = match ext.as_str() {
            "docx" => Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "pptx" => Some("application/vnd.openxmlformats-officedocument.presentationml.presentation"),
            _ => None,
        };
        if let Some(m) = ooxml { if has(b"[Content_Types].xml") { return Some((m, "FILE", ext)); } }
        if ext == "zip" { return Some(("application/zip", "FILE", "zip".into())); }
        return None;
    }
    let text = match ext.as_str() { "txt" => Some("text/plain"), "csv" => Some("text/csv"), "md" => Some("text/markdown"), _ => None };
    if let Some(m) = text { if !buf.contains(&0) && std::str::from_utf8(buf).is_ok() { return Some((m, "FILE", ext)); } }
    None
}

fn content_disposition(kind: &str, name: &str) -> String {
    let fallback: String = name.chars().map(|c| if (' '..='~').contains(&c) && c != '"' && c != '\\' { c } else { '_' }).collect();
    let enc: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("{kind}; filename=\"{fallback}\"; filename*=UTF-8''{enc}")
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8(out).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpQuery { task_id: Option<String> }

/// POST /api/boards/comment-files?taskId= — raw body, X-File-Name header. 201 with {id, name, mime, kind, size}.
pub async fn upload(State(state): State<Shared>, me: Me, Query(q): Query<UpQuery>, headers: HeaderMap, body: Body) -> Result<Response, ApiError> {
    if let Some(site) = headers.get("sec-fetch-site").and_then(|h| h.to_str().ok()) {
        if site != "same-origin" { return Err(err(StatusCode::FORBIDDEN, "Cross-site upload refused")); }
    }
    if util::hit(&format!("upload:{}", me.id), 40, 600).is_err() {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "You’re uploading too fast. Try again in a few minutes."));
    }
    let task_id = q.task_id.unwrap_or_default();
    if !valid_id(&task_id) { return Err(ApiError::not_found("Task not found")); }
    let board: Option<String> = sqlx::query_scalar(r#"select "boardId" from "Task" where id = $1"#).bind(&task_id).fetch_optional(&state.db).await?;
    let b = match board { Some(id) => load_board(&state, &id).await?, None => None }.ok_or_else(|| ApiError::not_found("Task not found"))?;
    if access(&state, &me, &b).await? == Access::None { return Err(ApiError::not_found("Task not found")); }
    let raw_name: String = headers.get("x-file-name").and_then(|h| h.to_str().ok()).map(|s| percent_decode(s).unwrap_or_else(|| "file".into())).unwrap_or_else(|| "file".into()).chars().take(300).collect();

    let too_big = format!("Files can be up to {} MB.", MAX_UPLOAD_BYTES / 1048576);
    let declared = headers.get(header::CONTENT_LENGTH).and_then(|h| h.to_str().ok()).and_then(|s| s.parse::<usize>().ok());
    if declared.is_some_and(|d| d > MAX_UPLOAD_BYTES) { return Err(err(StatusCode::PAYLOAD_TOO_LARGE, &too_big)); }
    let buf = axum::body::to_bytes(body, MAX_UPLOAD_BYTES).await.map_err(|_| err(StatusCode::PAYLOAD_TOO_LARGE, &too_big))?;
    if buf.is_empty() { return Err(ApiError::bad("That file is empty.")); }
    let Some((mime, kind, ext)) = detect_type(&buf, &raw_name) else {
        return Err(err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "That file type isn’t allowed. Attach images (PNG, JPG, GIF, WebP), PDF, Word, Excel, PowerPoint, ZIP, CSV or text files."));
    };
    // One workspace quota shared with chat files.
    let used: i64 = sqlx::query_scalar(r#"select coalesce((select sum(size) from "Attachment"), 0)::bigint + coalesce((select sum(size) from "CommentAttachment"), 0)::bigint"#)
        .fetch_one(&state.db).await?;
    if used + buf.len() as i64 > QUOTA_BYTES { return Err(err(StatusCode::INSUFFICIENT_STORAGE, "Workspace storage is full. Ask an owner to free up space.")); }

    // Housekeeping: uploads never posted (older than a day), except files of tasks waiting in a board Trash.
    let stale: Vec<(String, String)> = sqlx::query_as(
        r#"select id, "storageKey" from "CommentAttachment" where "commentId" is null and "createdAt" < $1
           and "taskId" not in (select "taskId" from "TrashedTask") limit 50"#,
    ).bind(util::now() - chrono::Duration::days(1)).fetch_all(&state.db).await?;
    if !stale.is_empty() {
        let ids: Vec<String> = stale.iter().map(|s| s.0.clone()).collect();
        sqlx::query(r#"delete from "CommentAttachment" where id = any($1)"#).bind(&ids).execute(&state.db).await?;
        remove_bytes(&stale.into_iter().map(|s| s.1).collect::<Vec<_>>());
    }

    let key = store_bytes(&buf).map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't save the file. Try again."))?;
    let sha: String = Sha256::digest(&buf).iter().map(|b| format!("{b:02x}")).collect();
    let id = util::new_id();
    let name = clean_filename(&raw_name, &ext);
    sqlx::query(
        r#"insert into "CommentAttachment" (id, "taskId", "uploaderId", name, mime, kind, size, sha256, "storageKey", "createdAt") values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
    ).bind(&id).bind(&task_id).bind(&me.id).bind(&name).bind(mime).bind(kind).bind(buf.len() as i32).bind(&sha).bind(&key).bind(util::now())
        .execute(&state.db).await?;
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(json!({ "id": id, "name": name, "mime": mime, "kind": kind, "size": buf.len() })))
        .into_response())
}

/// POST /api/boards/comment-files/{id}/discard — removes the caller's own unposted upload (discardCommentUpload).
pub async fn discard(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    let a: Option<(String, String)> = sqlx::query_as(r#"select id, "storageKey" from "CommentAttachment" where id = $1 and "uploaderId" = $2 and "commentId" is null"#)
        .bind(id.chars().take(40).collect::<String>()).bind(&me.id).fetch_optional(&state.db).await?;
    if let Some((id, key)) = a {
        sqlx::query(r#"delete from "CommentAttachment" where id = $1"#).bind(&id).execute(&state.db).await?;
        remove_bytes(&[key]);
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DlQuery { download: Option<String> }

/// GET /api/boards/comment-files/{id} — images inline (unless ?download=1), everything else downloads.
pub async fn serve(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>, Path(id): Path<String>, Query(q): Query<DlQuery>) -> Result<Response, ApiError> {
    let nf = || ApiError::not_found("Not found");
    if !valid_id(&id) { return Err(nf()); }
    type A = (String, Option<String>, String, String, String, String, String);
    let a: A = sqlx::query_as(r#"select "taskId", "commentId", "uploaderId", name, mime, kind, "storageKey" from "CommentAttachment" where id = $1"#)
        .bind(&id).fetch_optional(&state.db).await?.ok_or_else(nf)?;
    let (task_id, comment_id, uploader, name, mime, kind, key) = a;
    if let Ok(me) = staff {
        if comment_id.is_none() && uploader != me.id { return Err(nf()); }
        let board: Option<String> = sqlx::query_scalar(r#"select "boardId" from "Task" where id = $1"#).bind(&task_id).fetch_optional(&state.db).await?;
        let b = match board { Some(id) => load_board(&state, &id).await?, None => None }.ok_or_else(nf)?;
        if access(&state, &me, &b).await? == Access::None { return Err(nf()); }
    } else if let Ok(c) = client {
        let Some(cid) = comment_id else { return Err(nf()) };
        let visible: bool = sqlx::query_scalar(
            r#"select exists(select 1 from "Comment" cm join "Task" t on t.id = cm."taskId" join "Board" b on b.id = t."boardId" join "User" u on u.id = cm."authorId"
               where cm.id = $2 and cm."taskId" = $3 and not cm.internal and (u.role <> 'CLIENT' or u."clientOrgId" = $1)
               and not t."clientHidden" and t."archivedAt" is null and b."archivedAt" is null
               and (b."clientOrgId" = $1 or exists(select 1 from "Board" p where p.id = b."parentBoardId" and p."clientOrgId" = $1 and p."archivedAt" is null)))"#,
        ).bind(&c.org_id).bind(&cid).bind(&task_id).fetch_one(&state.db).await?;
        if !visible { return Err(nf()); }
    } else {
        return Err(err(StatusCode::UNAUTHORIZED, "Unauthorized"));
    }
    let bytes = read_bytes(&key).ok_or_else(nf)?;
    let inline = kind == "IMAGE" && q.download.as_deref() != Some("1");
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CONTENT_DISPOSITION, content_disposition(if inline { "inline" } else { "attachment" }, &name)),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox".into()),
            (header::CACHE_CONTROL, "private, max-age=3600".into()),
            (header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin".into()),
        ],
        bytes,
    ).into_response())
}
