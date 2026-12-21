//! The live endpoints and the small shell APIs around them:
//! GET /live (long-poll for live events, live_hub.rs), /nav-counts (src/lib/nav-counts.ts), /nav-menu
//! (src/lib/nav-menu.ts), the notifications inbox (src/lib/actions/notifications.ts), /realtime/report and
//! /client-error (browser problems in the server logs), /push/device (iPhone app tokens, src/lib/device-push.ts),
//! and the middleware that tells open boards something changed (the board:changed emits in src/lib/actions).
use crate::auth::{ClientMe, Me};
use crate::live_hub::{self, To};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Duration;

/// The signed-in person on a shell page: staff, or a client-portal user (getShellUser).
pub enum Viewer {
    Staff(Me),
    Client(ClientMe),
}
impl Viewer {
    pub fn id(&self) -> &str {
        match self { Viewer::Staff(m) => &m.id, Viewer::Client(c) => &c.id }
    }
    fn pick(staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>) -> Result<Self, ApiError> {
        match (staff, client) {
            (Ok(m), _) => Ok(Viewer::Staff(m)),
            (_, Ok(c)) => Ok(Viewer::Client(c)),
            (Err(e), _) => Err(e),
        }
    }
}

// ───────────── GET /live ─────────────

#[derive(Deserialize)]
pub struct LiveQ {
    /// The last sequence number this tab saw (0 or missing: just opened).
    c: Option<u64>,
    /// The rooms this tab has open, comma separated: "channel:<id>", "board:<id>".
    rooms: Option<String>,
}

/// Rooms this viewer may listen to, with the same checks as joining them in server.ts.
async fn allowed_rooms(state: &Shared, v: &Viewer, rooms: &str) -> Result<HashSet<String>, ApiError> {
    let mut ok = HashSet::new();
    for room in rooms.split(',').filter(|r| !r.is_empty()).take(20) {
        let Some((kind, id)) = room.split_once(':') else { continue };
        if !crate::chat::valid_id(id) { continue; }
        let pass = match (kind, v) {
            ("channel", Viewer::Staff(me)) => crate::chat::chat_on(&state.db).await? && crate::chat::can_access(&state.db, me, id).await?.is_some(),
            // === e2ee === clients chat too now (their own chats and their organisation's shared channels).
            ("channel", Viewer::Client(c)) => {
                let me = crate::auth::Me { id: c.id.clone(), name: c.name.clone(), role: "CLIENT".into(), title: c.title.clone() };
                crate::chat::chat_on(&state.db).await? && crate::chat::can_access(&state.db, &me, id).await?.is_some()
            }
            ("board", Viewer::Staff(me)) => match crate::boards::load_board(state, id).await? {
                Some(b) => crate::boards::access(state, me, &b).await? != crate::boards::Access::None,
                None => false,
            },
            // A client only a non-archived board shared with their organisation (directly or through its project).
            ("board", Viewer::Client(c)) => {
                let (n,): (i64,) = sqlx::query_as(
                    r#"select count(*) from "Board" b left join "Board" p on p.id = b."parentBoardId"
                       where b.id = $1 and b."archivedAt" is null and (b."clientOrgId" = $2 or (p."clientOrgId" = $2 and p."archivedAt" is null))"#,
                )
                .bind(id).bind(&c.org_id).fetch_one(&state.db).await?;
                n > 0
            }
            _ => false,
        };
        if pass { ok.insert(room.to_string()); }
    }
    Ok(ok)
}

const WAIT: Duration = Duration::from_secs(25);

/// GET /live?c=…&rooms=…: every event for this tab since `c`, waiting up to 25 s for one. `reset` means start over
/// (first call, fell behind, or the server restarted): the tab refetches what it shows. `build` is the web build.
pub async fn poll(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>, Query(q): Query<LiveQ>) -> Result<Response, ApiError> {
    let v = Viewer::pick(staff, client)?;
    let uid = v.id().to_string();
    let is_staff = matches!(v, Viewer::Staff(_));
    // Many quick polls (a busy chat) are held back a little instead of refused, so events arrive in batches.
    if util::hit(&format!("live:{uid}"), 120, 60).is_err() { tokio::time::sleep(Duration::from_secs(3)).await; }
    let rooms = allowed_rooms(&state, &v, q.rooms.as_deref().unwrap_or("")).await?;
    let build = live_hub::build_id();
    let answer = |c: u64, reset: bool, events: Vec<Value>| {
        ([(header::CACHE_CONTROL, "no-store")], Json(json!({ "c": c, "reset": reset, "build": build, "events": events }))).into_response()
    };
    let mut rx = live_hub::subscribe();
    let _online = live_hub::Online::start(&uid, is_staff);
    let mut cursor = q.c.unwrap_or(0);
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        match live_hub::since(cursor) {
            Err(last) => return Ok(answer(last, true, vec![])),
            Ok((last, evs)) => {
                let mine: Vec<Value> = evs
                    .into_iter()
                    .filter(|e| e.skip.as_deref() != Some(uid.as_str()))
                    .filter(|e| match &e.to {
                        To::User(u) => *u == uid,
                        To::Room(r) => rooms.contains(r),
                        To::Staff => is_staff,
                    })
                    .map(|e| json!({ "e": e.name, "d": e.data }))
                    .collect();
                if !mine.is_empty() { return Ok(answer(last, false, mine)); }
                cursor = last;
            }
        }
        match tokio::time::timeout_at(deadline, rx.changed()).await {
            Ok(Ok(())) => continue,
            _ => return Ok(answer(cursor, false, vec![])),
        }
    }
}

// ───────────── Nav badges and hover menus ─────────────

/// getNavCounts(): contracts waiting for my signature, unread chat messages (top-level, from others, since I read).
pub async fn nav_counts(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>) -> Result<Response, ApiError> {
    let v = Viewer::pick(staff, client)?;
    let uid = v.id();
    if util::hit(&format!("nav-counts:{uid}"), 60, 60).is_err() { return Ok(StatusCode::TOO_MANY_REQUESTS.into_response()); }
    let (sign,): (i64,) = sqlx::query_as(
        r#"select count(*) from "Signer" s join "Contract" c on c.id = s."contractId" where s."userId" = $1 and s.status in ('PENDING', 'VIEWED') and c.status = 'SENT'"#,
    )
    .bind(uid).fetch_one(&state.db).await?;
    let chat = if crate::chat::chat_on(&state.db).await? {
        let (n,): (i64,) = sqlx::query_as(
            r#"select count(*) from "Message" m join "ChannelMember" cm on cm."channelId" = m."channelId" and cm."userId" = $1
               where m."authorId" <> $1 and m."parentId" is null and m."deletedAt" is null and m."createdAt" > cm."lastReadAt""#,
        )
        .bind(uid).fetch_one(&state.db).await?;
        n
    } else { 0 };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({ "/contracts": sign, "/chat": chat })))
        .into_response())
}

/// getNavMenuData(): staff only. The three most recently active projects, a few channels and DMs (most unread
/// first), and whether Times → Expenses applies (not for subcontractors). 204 when there is nothing to show.
pub async fn nav_menu(State(state): State<Shared>, me: Result<Me, ApiError>) -> Result<Response, ApiError> {
    let Ok(me) = me else { return Ok(StatusCode::NO_CONTENT.into_response()) };
    if util::hit(&format!("nav-menu:{}", me.id), 30, 60).is_err() { return Ok(StatusCode::NO_CONTENT.into_response()); }
    let sql = format!(
        r#"select b.id, b.name, b.color from "Board" b
           where b."parentBoardId" is null and b."archivedAt" is null and {}
           order by greatest(b."createdAt", coalesce((select max(t."updatedAt") from "Task" t join "Board" tb on tb.id = t."boardId"
              where tb.id = b.id or tb."parentBoardId" = b.id), b."createdAt")) desc
           limit 3"#,
        crate::boards::VISIBLE
    );
    let boards: Vec<(String, String, String)> = sqlx::query_as(&sql).bind(&me.id).bind(me.privileged()).fetch_all(&state.db).await?;
    let chans = if crate::chat::chat_on(&state.db).await? { crate::chat::nav_items(&state.db, &me).await? } else { vec![] };
    let pick = |direct: bool| {
        let mut list: Vec<&Value> = chans.iter().filter(|c| c["isDirect"].as_bool() == Some(direct)).collect();
        list.sort_by(|a, b| {
            b["unread"].as_i64().cmp(&a["unread"].as_i64())
                .then_with(|| a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")))
        });
        list.into_iter().take(3).map(|c| json!({ "id": c["id"], "name": c["name"], "unread": c["unread"] })).collect::<Vec<_>>()
    };
    let subk: bool = sqlx::query_scalar(r#"select exists(select 1 from "Subcontractor" where "userId" = $1)"#).bind(&me.id).fetch_one(&state.db).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({
        "boards": boards.into_iter().map(|b| json!({ "id": b.0, "name": b.1, "color": b.2 })).collect::<Vec<_>>(),
        "channels": pick(false), "dms": pick(true), "expenses": !subk,
    })))
    .into_response())
}

// ───────────── Notifications inbox (NotificationBell) ─────────────

#[derive(Deserialize)]
pub struct InboxQ { limit: Option<i64> }

/// GET /inbox: my latest 40 notifications and how many are unread (listNotifications). ?limit=0: the count only.
pub async fn inbox(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>, Query(q): Query<InboxQ>) -> ApiResult<Value> {
    let v = Viewer::pick(staff, client)?;
    let take = q.limit.unwrap_or(40).clamp(0, 40);
    let rows: Vec<(String, String, String, Option<String>, String, Option<String>, bool, chrono::NaiveDateTime)> = sqlx::query_as(
        r#"select id, type, title, body, href, "actorName", read, "createdAt" from "Notification" where "userId" = $1 order by "createdAt" desc limit $2"#,
    )
    .bind(v.id()).bind(take).fetch_all(&state.db).await?;
    let (unread,): (i64,) = sqlx::query_as(r#"select count(*) from "Notification" where "userId" = $1 and not read"#).bind(v.id()).fetch_one(&state.db).await?;
    Ok(Json(json!({
        "items": rows.into_iter().map(|r| json!({ "id": r.0, "type": r.1, "title": r.2, "body": r.3, "href": r.4, "actorName": r.5, "read": r.6, "createdAt": crate::chat::iso(r.7) })).collect::<Vec<_>>(),
        "unread": unread,
    })))
}

#[derive(Deserialize, Default)]
pub struct ReadIn { read: Option<bool> }

/// POST /inbox/{id}/read (markNotificationRead): my own rows only.
pub async fn inbox_read(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>, Path(id): Path<String>, body: Option<Json<ReadIn>>) -> ApiResult<Value> {
    let v = Viewer::pick(staff, client)?;
    let read = body.and_then(|b| b.0.read).unwrap_or(true);
    sqlx::query(r#"update "Notification" set read = $3 where id = $1 and "userId" = $2"#).bind(&id).bind(v.id()).bind(read).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

/// POST /inbox/read-all (markAllNotificationsRead).
pub async fn inbox_read_all(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>) -> ApiResult<Value> {
    let v = Viewer::pick(staff, client)?;
    sqlx::query(r#"update "Notification" set read = true where "userId" = $1 and not read"#).bind(v.id()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── Browser problems in the server logs ─────────────

/// Quoted values in log lines: one line, clipped.
fn clip(v: &Value, n: usize) -> String {
    let s = match v { Value::String(s) => s.clone(), Value::Null => String::new(), other => other.to_string() };
    s.replace(['\r', '\n'], " ").chars().take(n).collect()
}
fn ua(h: &HeaderMap, n: usize) -> String { clip(&json!(h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("")), n) }

/// POST /realtime/report: a tab whose live connection keeps failing says so (signed-in users, 10 per 5 minutes).
pub async fn realtime_report(staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>, headers: HeaderMap, body: String) -> Response {
    let Ok(v) = Viewer::pick(staff, client) else { return StatusCode::UNAUTHORIZED.into_response() };
    if util::hit(&format!("rt-report:{}", v.id()), 10, 300).is_err() { return StatusCode::TOO_MANY_REQUESTS.into_response(); }
    let b: Value = serde_json::from_str(&body.chars().take(8000).collect::<String>()).unwrap_or(Value::Null);
    eprintln!(
        "[realtime-client] user={} error=\"{}\" desc=\"{}\" ctx=\"{}\" transport={} attempt={} ua=\"{}\"",
        v.id(), clip(&b["message"], 160), clip(&b["description"], 160), clip(&b["context"], 160), clip(&b["transport"], 20), clip(&b["attempt"], 5), ua(&headers, 120)
    );
    StatusCode::NO_CONTENT.into_response()
}

/// The caller's address: the socket peer, or the first X-Forwarded-For hop behind a known proxy (TRUST_PROXY=1).
fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    let trust = std::env::var("TRUST_PROXY").map(|v| v == "1").unwrap_or(false);
    let fwd = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.split(',').next()).map(|s| s.trim().to_string());
    match (trust, fwd) {
        (true, Some(ip)) if !ip.is_empty() => ip,
        _ => peer.map(|p| p.ip().to_string()).unwrap_or_else(|| "unknown".into()),
    }
}

/// POST /client-error: a crash in the browser (public: it can happen before sign-in; 20 per 10 minutes per address).
/// Paths only (no query strings: they can hold tokens); nothing is stored.
pub async fn client_error(peer: Result<ConnectInfo<SocketAddr>, axum::extract::rejection::ExtensionRejection>, headers: HeaderMap, body: String) -> Response {
    let ip = client_ip(&headers, peer.ok().map(|p| p.0));
    if util::hit(&format!("client-error:{ip}"), 20, 600).is_err() { return StatusCode::TOO_MANY_REQUESTS.into_response(); }
    let b: Value = serde_json::from_str(&body.chars().take(8000).collect::<String>()).unwrap_or(Value::Null);
    let before_q = |v: &Value| json!(v.as_str().unwrap_or("").split('?').next().unwrap_or(""));
    eprintln!(
        "[client-error] kind={} path={} msg=\"{}\" src={}:{}:{} digest={} stack=\"{}\" ua=\"{}\"",
        clip(&b["kind"], 20), clip(&before_q(&b["path"]), 120), clip(&b["message"], 300), clip(&before_q(&b["source"]), 160),
        clip(&b["line"], 8), clip(&b["col"], 8), clip(&b["digest"], 40), clip(&b["stack"], 1500).replace("  ", " "), ua(&headers, 160)
    );
    StatusCode::NO_CONTENT.into_response()
}

// ───────────── iPhone app push tokens (POST / DELETE /push/device) ─────────────

pub fn device_cookie(secure: bool) -> &'static str { if secure { "__Host-omx_device" } else { "omx_device" } }

/// APNs device tokens are 32 bytes (64 hex characters) today; Apple says they may grow, so up to 200.
pub fn apns_token_ok(t: &str) -> bool { (64..=200).contains(&t.len()) && t.chars().all(|c| c.is_ascii_hexdigit()) }

#[derive(Deserialize)]
pub struct DeviceIn { token: String, platform: Option<String> }

/// CSRF: a JSON body (forces a CORS preflight cross-site); the Origin check is the global same_origin middleware.
fn json_body(h: &HeaderMap) -> bool { h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").starts_with("application/json") }

fn device_set_cookie(state: &Shared, value: &str, max_age: i64) -> String {
    let secure = if state.secure_cookie { "; Secure" } else { "" };
    format!("{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}", device_cookie(state.secure_cookie))
}

/// The iPhone app registers this device's APNs token for the signed-in person. A token belongs to one phone, so it
/// moves to whoever is signed in there now; at most 10 devices per person. Sending to APNs is not ported yet.
pub async fn device_register(State(state): State<Shared>, me: Result<Me, ApiError>, headers: HeaderMap, body: String) -> Response {
    let Ok(me) = me else { return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "Unauthorized" }))).into_response() };
    if !json_body(&headers) { return (StatusCode::FORBIDDEN, Json(json!({ "error": "Forbidden" }))).into_response(); }
    if util::hit(&format!("apns-reg:{}", me.id), 20, 3600).is_err() { return (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": "Too many requests" }))).into_response(); }
    let Some(b) = serde_json::from_str::<DeviceIn>(&body).ok().filter(|b| apns_token_ok(&b.token) && b.platform.as_deref().unwrap_or("ios") == "ios") else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Invalid token" }))).into_response();
    };
    let token = b.token.to_lowercase();
    let user_agent: Option<String> = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(200).collect()).filter(|s: &String| !s.is_empty());
    let r: Result<(), ApiError> = async {
        let (version,): (i32,) = sqlx::query_as(r#"select "sessionVersion" from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
        let mut tx = state.db.begin().await?;
        let rows: Vec<(String,)> = sqlx::query_as(r#"select id from "DevicePushToken" where token = $1 order by "updatedAt" desc"#).bind(&token).fetch_all(&mut *tx).await?;
        let now = util::now();
        if rows.len() > 1 {
            let extra: Vec<String> = rows[1..].iter().map(|r| r.0.clone()).collect();
            sqlx::query(r#"delete from "DevicePushToken" where id = any($1)"#).bind(&extra).execute(&mut *tx).await?;
        }
        if let Some((id,)) = rows.first() {
            sqlx::query(r#"update "DevicePushToken" set "userId" = $2, platform = 'ios', "sessionVersion" = $3, "userAgent" = $4, "updatedAt" = $5 where id = $1"#)
                .bind(id).bind(&me.id).bind(version).bind(&user_agent).bind(now).execute(&mut *tx).await?;
        } else {
            sqlx::query(r#"insert into "DevicePushToken" (id, "userId", platform, token, "sessionVersion", "userAgent", "createdAt", "updatedAt") values ($1, $2, 'ios', $3, $4, $5, $6, $6)"#)
                .bind(util::new_id()).bind(&me.id).bind(&token).bind(version).bind(&user_agent).bind(now).execute(&mut *tx).await?;
        }
        sqlx::query(r#"delete from "DevicePushToken" where id in (select id from "DevicePushToken" where "userId" = $1 order by "updatedAt" desc offset 10)"#)
            .bind(&me.id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    .await;
    if let Err(e) = r { return e.into_response(); }
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, device_set_cookie(&state, &token, 60 * 60 * 24 * 400))]).into_response()
}

/// DELETE /push/device: stop notifications on this phone.
pub async fn device_remove(State(state): State<Shared>, me: Result<Me, ApiError>, headers: HeaderMap, body: String) -> Response {
    let Ok(me) = me else { return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "Unauthorized" }))).into_response() };
    if !json_body(&headers) { return (StatusCode::FORBIDDEN, Json(json!({ "error": "Forbidden" }))).into_response(); }
    let Some(b) = serde_json::from_str::<DeviceIn>(&body).ok().filter(|b| apns_token_ok(&b.token)) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Invalid token" }))).into_response();
    };
    if let Err(e) = sqlx::query(r#"delete from "DevicePushToken" where "userId" = $1 and token = $2"#).bind(&me.id).bind(b.token.to_lowercase()).execute(&state.db).await {
        return ApiError::from(e).into_response();
    }
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, device_set_cookie(&state, "", 0))]).into_response()
}

/// forgetThisDevice() for sign-out: drop this phone's push token (if it registered one) and its cookie.
pub async fn forget_this_device(state: &Shared, jar: axum_extra::extract::cookie::CookieJar) -> axum_extra::extract::cookie::CookieJar {
    use axum_extra::extract::cookie::{Cookie, SameSite};
    let name = device_cookie(state.secure_cookie);
    let Some(token) = jar.get(name).map(|c| c.value().to_string()) else { return jar };
    if apns_token_ok(&token) {
        let _ = sqlx::query(r#"delete from "DevicePushToken" where token = $1"#).bind(&token).execute(&state.db).await;
    }
    jar.add(Cookie::build((name, "")).path("/").http_only(true).same_site(SameSite::Lax).secure(state.secure_cookie).max_age(time::Duration::seconds(0)).build())
}

// ───────────── board:changed ─────────────

/// The boards a write touches, read before it runs (a deleted column or task is gone afterwards).
async fn boards_for(db: &sqlx::PgPool, path: &str) -> Vec<String> {
    let seg: Vec<&str> = path.trim_start_matches("/api").trim_start_matches('/').split('/').collect();
    let one = |sql: &'static str, id: String| async move {
        if !crate::chat::valid_id(&id) { return vec![]; }
        sqlx::query_scalar::<_, String>(sql).bind(id).fetch_all(db).await.unwrap_or_default()
    };
    match seg.as_slice() {
        ["boards", "comment-files", ..] => vec![],
        ["boards", id, _, ..] if crate::chat::valid_id(id) => vec![id.to_string()],
        ["columns", id, ..] => one(r#"select "boardId" from "Column" where id = $1"#, id.to_string()).await,
        ["tasks", id, _, ..] | ["tasks", id] | ["portal", "tasks", id, _, ..] => one(r#"select "boardId" from "Task" where id = $1"#, id.to_string()).await,
        ["checklist", id, ..] => one(r#"select t."boardId" from "ChecklistItem" c join "Task" t on t.id = c."taskId" where c.id = $1"#, id.to_string()).await,
        ["comments", id, ..] => one(r#"select t."boardId" from "Comment" c join "Task" t on t.id = c."taskId" where c.id = $1"#, id.to_string()).await,
        ["trash", id, "restore"] => one(r#"select "boardId" from "TrashedTask" where id = $1"#, id.to_string()).await,
        ["milestones", id, "delete"] => one(r#"select "boardId" from "Milestone" where id = $1"#, id.to_string()).await,
        _ => vec![],
    }
}

/// After a successful write to a board, its task, column, checklist or comment: "board:changed" to everyone with that
/// board open, and to its project (a project page shows its boards' tasks). Pages refetch through their own checks.
pub async fn track_boards(State(state): State<Shared>, req: Request, next: Next) -> Response {
    if req.method() != Method::POST { return next.run(req).await; }
    let path = req.uri().path().to_string();
    let mut ids = boards_for(&state.db, &path).await;
    let res = next.run(req).await;
    if !res.status().is_success() { return res; }
    // A task moved to another board: that board changed too.
    if path.ends_with("/move") && path.contains("tasks/") { ids.extend(boards_for(&state.db, &path).await); }
    if ids.is_empty() { return res; }
    let parents: Vec<Option<String>> = sqlx::query_scalar(r#"select "parentBoardId" from "Board" where id = any($1)"#).bind(&ids).fetch_all(&state.db).await.unwrap_or_default();
    ids.extend(parents.into_iter().flatten());
    ids.sort();
    ids.dedup();
    for id in ids { live_hub::to_room(&format!("board:{id}"), "board:changed", json!({ "boardId": id }), None); }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apns_tokens() {
        assert!(apns_token_ok(&"a1".repeat(32)));
        assert!(apns_token_ok(&"AB".repeat(40)));
        assert!(!apns_token_ok("abc"));
        assert!(!apns_token_ok(&"zz".repeat(32)));
        assert!(!apns_token_ok(&"a".repeat(201)));
    }

    #[test]
    fn log_values_are_one_clipped_line() {
        assert_eq!(clip(&json!("a\nb\r\nc"), 10), "a b  c");
        assert_eq!(clip(&json!("abcdef"), 3), "abc");
        assert_eq!(clip(&Value::Null, 3), "");
        assert_eq!(clip(&json!(12), 5), "12");
    }

    #[test]
    fn forwarded_address_only_behind_a_trusted_proxy() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", "1.2.3.4, 5.6.7.8".parse().unwrap());
        let peer: SocketAddr = "10.0.0.1:5000".parse().unwrap();
        if std::env::var("TRUST_PROXY").is_err() { assert_eq!(client_ip(&h, Some(peer)), "10.0.0.1"); }
    }
}
