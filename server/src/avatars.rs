//! Profile photos (src/app/api/avatar/[id]/route.ts and photoUrl() in src/lib/utils.ts). Photos are served as images,
//! not inlined into page payloads: payloads carry `photo`, a URL versioned by the light "avatarVersion" column.
use crate::{
    auth::{ClientMe, Me},
    ApiError, Shared,
};
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{engine::general_purpose::STANDARD, Engine};

/// Every JSON response from /api gets the people in it a `photo` URL (see `attach`), so each endpoint that returns
/// people for display (Me, People, boards, tasks, chat, notes, times, portal…) carries it like Next's payloads do.
pub async fn with_photos(State(state): State<Shared>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let api = req.uri().path().starts_with("/api/") && !req.uri().path().starts_with("/api/avatar/");
    let res = next.run(req).await;
    let json = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
    if !api || !json || !res.status().is_success() { return res; }
    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 32 * 1024 * 1024).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Response::from_parts(parts, axum::body::Body::from(bytes)) };
    if attach(&state.db, &mut v).await.is_err() { return Response::from_parts(parts, axum::body::Body::from(bytes)); }
    let out = serde_json::to_vec(&v).unwrap_or_else(|_| bytes.to_vec());
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, axum::body::Body::from(out))
}

/// photoUrl(): the photo URL for a user, or None when they have no photo.
pub fn photo_url(user_id: &str, version: Option<&str>) -> Option<String> {
    version.filter(|v| !v.is_empty()).map(|v| format!("/api/avatar/{user_id}?v={}", encode(v)))
}

/// Adds `photo` to every person object in a payload: an object with a string "id" or "userId" and a "name". An object
/// that names a person by `<key>` with `<key>Id` (e.g. "assignee" + "assigneeId") gets `<key>Photo`. Only ids of
/// users with a photo get one, so other objects (boards, tasks…) are left alone.
pub async fn attach(db: &sqlx::PgPool, v: &mut serde_json::Value) -> Result<(), ApiError> {
    let mut ids = std::collections::HashSet::new();
    walk(v, &mut |o| {
        for (_, id) in person_ids(o) { ids.insert(id); }
    });
    if ids.is_empty() { return Ok(()); }
    let all = photo_versions(db).await?;
    let map: std::collections::HashMap<String, String> =
        ids.into_iter().filter_map(|id| all.get(&id).map(|v| (id, v.clone()))).collect();
    walk(v, &mut |o| {
        for (key, id) in person_ids(o) {
            if let Some(url) = map.get(&id).and_then(|ver| photo_url(&id, Some(ver))) {
                o.insert(key, serde_json::Value::String(url));
            }
        }
    });
    Ok(())
}

type Versions = std::sync::Arc<std::collections::HashMap<String, String>>;
static PHOTOS: std::sync::Mutex<Option<(std::time::Instant, Versions)>> = std::sync::Mutex::new(None);

/// Every user's photo version, cached in memory for 60 seconds so API responses don't each need a database query.
/// `forget_photos` clears it as soon as someone changes their photo.
async fn photo_versions(db: &sqlx::PgPool) -> Result<Versions, ApiError> {
    if let Some((at, v)) = PHOTOS.lock().unwrap().as_ref() {
        if at.elapsed() < std::time::Duration::from_secs(60) { return Ok(v.clone()); }
    }
    let rows: Vec<(String, String)> =
        sqlx::query_as(r#"select id, "avatarVersion" from "User" where "avatarVersion" is not null"#).fetch_all(db).await?;
    let v: Versions = std::sync::Arc::new(rows.into_iter().collect());
    *PHOTOS.lock().unwrap() = Some((std::time::Instant::now(), v.clone()));
    Ok(v)
}

pub fn forget_photos() { *PHOTOS.lock().unwrap() = None; }

/// (field to set, user id) pairs for one JSON object.
fn person_ids(o: &serde_json::Map<String, serde_json::Value>) -> Vec<(String, String)> {
    let mut out = vec![];
    if o.contains_key("name") {
        // A direct-message channel shows the other person's photo.
        if let Some(id) = o.get("otherUserId").or_else(|| o.get("userId")).or_else(|| o.get("id")).and_then(|x| x.as_str()) { out.push(("photo".to_string(), id.to_string())); }
    }
    for (k, val) in o {
        let Some(base) = k.strip_suffix("Id").filter(|b| !b.is_empty() && *b != "user" && *b != "otherUser") else { continue };
        if let (Some(id), true) = (val.as_str(), o.get(base).is_some_and(|b| b.is_string())) { out.push((format!("{base}Photo"), id.to_string())); }
    }
    out
}

fn walk(v: &mut serde_json::Value, f: &mut impl FnMut(&mut serde_json::Map<String, serde_json::Value>)) {
    match v {
        serde_json::Value::Object(o) => {
            f(o);
            for (_, x) in o.iter_mut() { walk(x, f); }
        }
        serde_json::Value::Array(a) => { for x in a { walk(x, f); } }
        _ => {}
    }
}

fn encode(v: &str) -> String {
    v.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// A stored photo: a PNG/JPEG data URL, split into its content type and bytes.
fn decode(data: &str) -> Option<(&'static str, Vec<u8>)> {
    let (mime, rest) = if let Some(r) = data.strip_prefix("data:image/png;base64,") {
        ("image/png", r)
    } else if let Some(r) = data.strip_prefix("data:image/jpeg;base64,") {
        ("image/jpeg", r)
    } else {
        return None;
    };
    STANDARD.decode(rest).ok().map(|b| (mime, b))
}

/// GET /api/avatar/{id} — signed-in users only. Client-portal users see photos of staff and of people in their own
/// organisation only; anything else (or no photo) is a 404.
pub async fn avatar(
    State(state): State<Shared>,
    me: Result<Me, ApiError>,
    client: Result<ClientMe, ApiError>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let portal = match (me, client) {
        (Ok(_), _) => None,
        (Err(_), Ok(c)) => Some(c),
        (Err(e), Err(_)) => return Err(e),
    };
    let nf = || ApiError::not_found("Not found");
    if id.is_empty() || id.len() > 64 { return Err(nf()); }
    let row: Option<(Option<String>, String, Option<String>)> =
        sqlx::query_as(r#"select "avatarData", role, "clientOrgId" from "User" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let (data, role, org) = row.ok_or_else(nf)?;
    if let Some(p) = &portal {
        if role == "CLIENT" && org.as_deref() != Some(p.org_id.as_str()) { return Err(nf()); }
    }
    let (mime, bytes) = data.as_deref().and_then(decode).ok_or_else(nf)?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            // The URL carries a content version.
            (header::CACHE_CONTROL, "private, max-age=86400, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        assert_eq!(photo_url("u1", None), None);
        assert_eq!(photo_url("u1", Some("")), None);
        assert_eq!(photo_url("u1", Some("lz3k a")).as_deref(), Some("/api/avatar/u1?v=lz3k%20a"));
    }
    #[test]
    fn finds_people() {
        let v = serde_json::json!({ "id": "u1", "name": "A", "assignee": "B", "assigneeId": "u2", "boardId": "b1" });
        let mut got = person_ids(v.as_object().unwrap());
        got.sort();
        assert_eq!(got, vec![("assigneePhoto".to_string(), "u2".to_string()), ("photo".to_string(), "u1".to_string())]);
    }
    #[test]
    fn decodes() {
        assert_eq!(decode("data:image/png;base64,iVBO").map(|d| d.0), Some("image/png"));
        assert!(decode("data:image/gif;base64,R0lG").is_none());
        assert!(decode("data:image/jpeg;base64,!!").is_none());
    }
}
