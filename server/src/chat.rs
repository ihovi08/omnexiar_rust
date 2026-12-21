//! Chat (src/app/(app)/chat, src/components/chat, src/lib/actions/chat.ts, src/lib/chat-access.ts, src/lib/chat-nav.ts
//! and the chat events of the Socket.IO server in server.ts). Figma 07 · Chat.
//! The Rust build has no live connection yet: the web app polls. Every change to a channel bumps an in-memory version,
//! so a poll that finds nothing new is one cheap access check; typing and "online" are kept in memory the same way.
//! Client-portal accounts can't sign in to the Rust build yet; the client rules that staff actions depend on (External
//! chats, owners always in a chat with a client, who may be added) are ported, the client's own screens are not.
use crate::{auth::Me, shared, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const ANNOUNCEMENTS: &str = "announcements";
/// The company-wide channel (#announcements, called #general before) is always pinned and can't be deleted.
pub fn is_general(name: &str, direct: bool) -> bool { !direct && (name == ANNOUNCEMENTS || name == "general") }
pub fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }
pub fn iso(t: NaiveDateTime) -> String { t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
fn parse_iso(s: &str) -> Option<NaiveDateTime> { chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.naive_utc()) }
fn too_fast(m: &str) -> ApiError { ApiError(StatusCode::TOO_MANY_REQUESTS, m.into()) }
fn gone() -> ApiError { ApiError::not_found("Channel not found") }
pub fn is_contact(role: &str) -> bool { role == "ADMIN" || role == "MANAGER" }
/// Chat-list / notification text for a card message with no typed text. Never includes the item's title.
pub fn ref_fallback(kind: &str) -> &'static str {
    match kind { "TASK" => "Shared a task", "INVOICE" => "Shared an invoice", _ => "Shared a contract" }
}

// ───────────── Live state (instead of Socket.IO rooms) ─────────────

#[derive(Default)]
struct Live {
    versions: HashMap<String, u64>,
    /// (channel, user) → (name, when in ms)
    typing: HashMap<(String, String), (String, i64)>,
    /// user → last request from an open chat (ms): "online".
    seen: HashMap<String, i64>,
}
fn live() -> &'static Mutex<Live> {
    static L: OnceLock<Mutex<Live>> = OnceLock::new();
    L.get_or_init(Default::default)
}
fn now_ms() -> i64 { chrono::Utc::now().timestamp_millis() }
/// Versions start at the boot time, so a restarted server never repeats a version a browser already holds.
fn base() -> u64 {
    static B: OnceLock<u64> = OnceLock::new();
    *B.get_or_init(|| now_ms() as u64 * 1000)
}
/// Something in the channel changed (message, edit, delete, reaction, members): open chats reload.
pub fn bump(channel: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    let v = base() + N.fetch_add(1, Ordering::Relaxed);
    live().lock().unwrap_or_else(|e| e.into_inner()).versions.insert(channel.to_string(), v);
    // Open chats reload at once (live_hub.rs; the 3-second poll stays as the fallback).
    crate::live_hub::to_room(&format!("channel:{channel}"), "channel:changed", json!({ "channelId": channel }), None);
}
fn version(channel: &str) -> u64 { live().lock().unwrap_or_else(|e| e.into_inner()).versions.get(channel).copied().unwrap_or(base()) }
fn touch(uid: &str) {
    let mut l = live().lock().unwrap_or_else(|e| e.into_inner());
    let t = now_ms();
    if l.seen.len() > 5000 { l.seen.retain(|_, v| t - *v < 60_000); }
    l.seen.insert(uid.to_string(), t);
}
/// Presence is internal (staff only): people with a chat open in the last 20 seconds.
fn online_ids() -> Vec<String> {
    let l = live().lock().unwrap_or_else(|e| e.into_inner());
    let t = now_ms();
    let mut ids: Vec<String> = l.seen.iter().filter(|(_, v)| t - **v < 20_000).map(|(k, _)| k.clone()).collect();
    drop(l);
    // Anyone with Omnexiar open (a live connection), as Socket.IO presence counts them.
    for id in crate::live_hub::online_ids() { if !ids.contains(&id) { ids.push(id); } }
    ids
}
fn typing_now(channel: &str, me: &str) -> Vec<Value> {
    let mut l = live().lock().unwrap_or_else(|e| e.into_inner());
    let t = now_ms();
    l.typing.retain(|_, (_, at)| t - *at < 3500);
    l.typing.iter().filter(|((c, u), _)| c == channel && u != me).map(|((_, u), (n, _))| json!({ "userId": u, "name": n })).collect()
}

// ───────────── Who is chatting: staff, or a client-portal account ─────────────

/// The person using chat: a staff user, or a client-portal account (role "CLIENT") whose organisation still has
/// access. Clients get the same handlers with the client rules of chat-access.ts (can_access, visible_sql, direct).
pub struct ChatMe(pub Me);
impl axum::extract::FromRequestParts<Shared> for ChatMe {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut axum::http::request::Parts, state: &Shared) -> Result<Self, ApiError> {
        match Me::from_request_parts(parts, state).await {
            Ok(m) => Ok(ChatMe(m)),
            Err(e) => match crate::auth::client_from(&parts.headers, state).await {
                Ok(c) => Ok(ChatMe(Me { id: c.id, name: c.name, role: "CLIENT".into(), title: c.title })),
                Err(_) => Err(e),
            },
        }
    }
}

/// A client account's organisation.
pub async fn client_org(db: &sqlx::PgPool, uid: &str) -> Result<Option<String>, ApiError> {
    let row: Option<(Option<String>,)> = sqlx::query_as(r#"select "clientOrgId" from "User" where id = $1 and role = 'CLIENT'"#).bind(uid).fetch_optional(db).await?;
    Ok(row.and_then(|r| r.0))
}

/// Client rule: their own chats and their organisation's shared (non-DM) channels, never another organisation's.
fn client_may(ch: &Ch, org: Option<&str>) -> bool {
    let Some(org) = org else { return false };
    if ch.client_org_id.as_deref().is_some_and(|o| o != org) { return false; }
    ch.member || (!ch.is_direct && ch.client_org_id.as_deref() == Some(org))
}

// ───────────── Access (chat-access.ts) ─────────────

#[derive(sqlx::FromRow, Clone)]
pub struct Ch {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    pub is_private: bool,
    pub is_direct: bool,
    pub client_org_id: Option<String>,
    pub created_by_id: String,
    /// Whether the asking user is a member.
    pub member: bool,
}

async fn load_ch(db: &sqlx::PgPool, id: &str, uid: &str) -> Result<Option<Ch>, ApiError> {
    Ok(sqlx::query_as(
        r#"select c.id, c.name, c.topic, c."isPrivate" as is_private, c."isDirect" as is_direct, c."clientOrgId" as client_org_id,
           c."createdById" as created_by_id, exists(select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = $2) as member
           from "Channel" c where c.id = $1"#,
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(db)
    .await?)
}

/// A group chat (not a DM) "has a client in it": shared with an organisation, or has a client member.
pub async fn has_client(db: &sqlx::PgPool, channel: &str) -> Result<bool, ApiError> {
    let (b,): (bool,) = sqlx::query_as(
        r#"select exists(select 1 from "Channel" c where c.id = $1 and not c."isDirect" and (c."clientOrgId" is not null
           or exists(select 1 from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = c.id and u.role = 'CLIENT')))"#,
    )
    .bind(channel)
    .fetch_one(db)
    .await?;
    Ok(b)
}

/// canAccessChannel() for a staff user: public channels, chats they're in, and (owners) every group chat with a client.
pub async fn can_access(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<Option<Ch>, ApiError> {
    if !valid_id(id) { return Ok(None); }
    let Some(ch) = load_ch(db, id, &me.id).await? else { return Ok(None) };
    if me.role == "CLIENT" {
        let org = client_org(db, &me.id).await?;
        return Ok(client_may(&ch, org.as_deref()).then_some(ch));
    }
    if !(ch.is_private || ch.is_direct) || ch.member { return Ok(Some(ch)); }
    if me.role == "ADMIN" && !ch.is_direct && has_client(db, &ch.id).await? { return Ok(Some(ch)); }
    Ok(None)
}

/// The same rule for any account (message recipients may be clients): stale memberships never leak activity.
async fn actor_access(db: &sqlx::PgPool, uid: &str, role: &str, org: Option<&str>, channel: &str) -> Result<bool, ApiError> {
    let Some(ch) = load_ch(db, channel, uid).await? else { return Ok(false) };
    if role == "CLIENT" {
        let Some(org) = org else { return Ok(false) };
        if ch.client_org_id.as_deref().is_some_and(|o| o != org) { return Ok(false); }
        let shared_with_org = !ch.is_direct && ch.client_org_id.as_deref() == Some(org);
        if !ch.member && !shared_with_org { return Ok(false); }
        let row: Option<(Option<NaiveDateTime>,)> = sqlx::query_as(r#"select "accessEndsAt" from "ClientOrg" where id = $1"#).bind(org).fetch_optional(db).await?;
        return Ok(matches!(row, Some((end,)) if end.map_or(true, |e| e >= util::now())));
    }
    if !(ch.is_private || ch.is_direct) || ch.member { return Ok(true); }
    Ok(role == "ADMIN" && !ch.is_direct && has_client(db, &ch.id).await?)
}

/// Admins join every group chat that has a client in it. Idempotent.
pub async fn ensure_admins_in_client_chat(db: &sqlx::PgPool, channel: &str) -> Result<(), ApiError> {
    if !has_client(db, channel).await? { return Ok(()); }
    sqlx::query(
        r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned)
           select $1, u.id, $2, false from "User" u where u.role = 'ADMIN' and u.active on conflict do nothing"#,
    )
    .bind(channel)
    .bind(util::now())
    .execute(db)
    .await?;
    Ok(())
}

/// The channels a staff user may list or search (visibleChannelsWhere): $1 = the user, $2 = is an owner.
const VISIBLE: &str = r#"((not c."isPrivate" and not c."isDirect")
    or exists(select 1 from "ChannelMember" vm where vm."channelId" = c.id and vm."userId" = $1)
    or ($2 and not c."isDirect" and (c."clientOrgId" is not null
        or exists(select 1 from "ChannelMember" cm join "User" cu on cu.id = cm."userId" where cm."channelId" = c.id and cu.role = 'CLIENT'))))"#;
/// The same for a client account (visibleChannelsWhere for clients): $1 = the user, $2 = their organisation.
const CLIENT_VISIBLE: &str = r#"((c."clientOrgId" = $2 and not c."isDirect")
    or (exists(select 1 from "ChannelMember" vm where vm."channelId" = c.id and vm."userId" = $1) and (c."clientOrgId" is null or c."clientOrgId" = $2)))"#;
fn visible_sql(me: &Me) -> &'static str { if me.role == "CLIENT" { CLIENT_VISIBLE } else { VISIBLE } }
/// The value for $2 in visible_sql: whether the staff user is an owner, or the client's organisation.
enum Second { Owner(bool), Org(String) }
async fn second(db: &sqlx::PgPool, me: &Me) -> Result<Second, ApiError> {
    Ok(if me.role == "CLIENT" { Second::Org(client_org(db, &me.id).await?.unwrap_or_default()) } else { Second::Owner(me.role == "ADMIN") })
}

/// Company.chatEnabled: switched off, /chat is not found and every chat action refuses.
pub async fn chat_on(db: &sqlx::PgPool) -> Result<bool, ApiError> {
    let row: Option<(bool,)> = sqlx::query_as(r#"select "chatEnabled" from "Company" where id = 'company'"#).fetch_optional(db).await?;
    Ok(row.map(|r| r.0).unwrap_or(true))
}
pub async fn guard(state: &Shared) -> Result<(), ApiError> {
    if !chat_on(&state.db).await? { return Err(ApiError::not_found("Chat is turned off for this workspace.")); }
    Ok(())
}

/// One-time rename of the old #general channel to #announcements (once per server process).
async fn rename_general(db: &sqlx::PgPool) -> Result<(), ApiError> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::SeqCst) { return Ok(()); }
    let have: Option<(String,)> = sqlx::query_as(r#"select id from "Channel" where not "isDirect" and name = $1 limit 1"#).bind(ANNOUNCEMENTS).fetch_optional(db).await?;
    if have.is_some() { return Ok(()); }
    sqlx::query(r#"update "Channel" set name = $1, topic = 'Company-wide announcements' where not "isDirect" and name = 'general'"#).bind(ANNOUNCEMENTS).execute(db).await?;
    Ok(())
}

// ───────────── Messages ─────────────

type MsgRow = (String, String, String, NaiveDateTime, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<String>, Option<String>, Option<String>, String, String, String, i64);

/// Messages as the web shows them (messageInclude): author, reactions, reply count and files, oldest first.
pub async fn messages_by_ids(db: &sqlx::PgPool, ids: &[String]) -> Result<Vec<Value>, ApiError> {
    if ids.is_empty() { return Ok(vec![]); }
    let rows: Vec<MsgRow> = sqlx::query_as(
        r#"select m.id, m."channelId", m.body, m."createdAt", m."editedAt", m."deletedAt", m."parentId", m."refKind", m."refId",
           u.id, u.name, u."avatarColor", (select count(*) from "Message" r where r."parentId" = m.id)
           from "Message" m join "User" u on u.id = m."authorId" where m.id = any($1) order by m."createdAt", m.id"#,
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    let reactions: Vec<(String, String, String)> = sqlx::query_as(r#"select "messageId", emoji, "userId" from "Reaction" where "messageId" = any($1)"#).bind(ids).fetch_all(db).await?;
    let files: Vec<(String, String, String, String, String, i32, Option<i32>)> = sqlx::query_as(
        r#"select "messageId", id, name, mime, kind, size, "durationSec" from "Attachment" where "messageId" = any($1) order by "createdAt""#,
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    // Encrypted messages: ciphertext, sender device, Megolm session, expiry and delivery receipts (e2ee_chat.rs).
    let mut ciphers = crate::e2ee_chat::ciphers(db, ids).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let id = r.0;
            let cipher = ciphers.remove(&id);
            let rx: Vec<Value> = reactions.iter().filter(|x| x.0 == id).map(|x| json!({ "emoji": x.1, "userId": x.2 })).collect();
            let att: Vec<Value> = files.iter().filter(|x| x.0 == id).map(|x| json!({ "id": x.1, "name": x.2, "mime": x.3, "kind": x.4, "size": x.5, "durationSec": x.6 })).collect();
            json!({
                "id": id, "channelId": r.1, "body": r.2, "createdAt": iso(r.3), "editedAt": r.4.map(iso), "deletedAt": r.5.map(iso),
                "parentId": r.6, "refKind": r.7, "refId": r.8,
                "author": { "id": r.9, "name": r.10, "avatarColor": r.11 },
                "reactions": rx, "replies": r.12, "attachments": att,
                "encrypted": cipher.is_some(),
                "e2ee": cipher,
            })
        })
        .map(crate::e2ee_chat::lift)
        .collect())
}

async fn ids(db: &sqlx::PgPool, sql: &str, a: &str, b: Option<NaiveDateTime>) -> Result<Vec<String>, ApiError> {
    let q = sqlx::query_as::<_, (String,)>(sql).bind(a);
    let rows = match b { Some(t) => q.bind(t).fetch_all(db).await?, None => q.fetch_all(db).await? };
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// Latest 60 top-level messages (the page) or everything from `from` on (a poll after changes, capped).
async fn window(db: &sqlx::PgPool, channel: &str, from: Option<NaiveDateTime>) -> Result<Vec<Value>, ApiError> {
    let list = match from {
        Some(t) => ids(db, r#"select id from "Message" where "channelId" = $1 and "parentId" is null and "createdAt" >= $2 order by "createdAt" desc limit 500"#, channel, Some(t)).await?,
        None => ids(db, r#"select id from "Message" where "channelId" = $1 and "parentId" is null order by "createdAt" desc limit 60"#, channel, None).await?,
    };
    messages_by_ids(db, &list).await
}

async fn thread_of(db: &sqlx::PgPool, parent: &str) -> Result<Value, ApiError> {
    let mut all = vec![parent.to_string()];
    all.extend(ids(db, r#"select id from "Message" where "parentId" = $1"#, parent, None).await?);
    let mut msgs = messages_by_ids(db, &all).await?;
    let pos = msgs.iter().position(|m| m["id"] == parent);
    let Some(pos) = pos else { return Ok(Value::Null) };
    let p = msgs.remove(pos);
    Ok(json!({ "parent": p, "replies": msgs }))
}

// ───────────── Chat list ─────────────

type NavRow = (String, String, bool, bool, Option<String>, String, Option<bool>, i64, Option<String>, Option<String>, Option<String>);

/// The chat list: name, unread count, last message, pins (chat-nav.ts lastMessages + the page's nav).
async fn nav(db: &sqlx::PgPool, me: &Me, open: Option<&str>) -> Result<Vec<Value>, ApiError> {
    let sql = format!(
        r#"select c.id, c.name, c."isDirect", c."isPrivate", c."clientOrgId", c."createdById", m.pinned,
           (select count(*) from "Message" x where x."channelId" = c.id and x."parentId" is null and x."authorId" <> $1 and x."deletedAt" is null
              and (m."lastReadAt" is null or x."createdAt" > m."lastReadAt")),
           o.id, o.name, o."avatarColor"
           from "Channel" c
           left join "ChannelMember" m on m."channelId" = c.id and m."userId" = $1
           left join lateral (select u.id, u.name, u."avatarColor" from "ChannelMember" om join "User" u on u.id = om."userId"
              where c."isDirect" and om."channelId" = c.id order by (om."userId" = $1), u.name limit 1) o on true
           where {} order by c."createdAt""#,
        visible_sql(me)
    );
    let q = sqlx::query_as(&sql).bind(&me.id);
    let rows: Vec<NavRow> = match second(db, me).await? { Second::Owner(b) => q.bind(b).fetch_all(db).await?, Second::Org(o) => q.bind(o).fetch_all(db).await? };
    let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    type Last = (String, String, String, Option<String>, NaiveDateTime, String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let last: Vec<Last> = sqlx::query_as(
        r#"select distinct on (x."channelId") x."channelId", x.id, x.body, x."refKind", x."createdAt", u.id, u.name,
           (select a.kind from "Attachment" a where a."messageId" = x.id order by a."createdAt" limit 1),
           (select a.name from "Attachment" a where a."messageId" = x.id order by a."createdAt" limit 1),
           e.ciphertext, e."senderKey", e."sessionId", e."deviceId"
           from "Message" x join "User" u on u.id = x."authorId" left join "E2eeMessage" e on e."messageId" = x.id
           where x."channelId" = any($1) and x."parentId" is null and x."deletedAt" is null
           order by x."channelId", x."createdAt" desc"#,
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let always = is_general(&r.1, r.2);
            let preview = last.iter().find(|l| l.0 == r.0).map(|l| {
                let body = if l.2.is_empty() { l.3.as_deref().map(ref_fallback).unwrap_or("").to_string() } else { l.2.clone() };
                // An encrypted message's preview is decrypted in the browser (`e2ee`); the server has no text for it.
                let e2ee = l.9.as_ref().map(|c| json!({ "ciphertext": c, "senderKey": l.10, "sessionId": l.11, "deviceId": l.12 }));
                json!({ "id": l.1, "author": l.6, "authorId": l.5, "body": body, "at": iso(l.4),
                        "attachment": if e2ee.is_some() { None } else { l.7.as_ref().map(|k| json!({ "kind": k, "name": l.8 })) }, "e2ee": e2ee })
            });
            json!({
                "id": r.0, "name": if r.2 { r.9.clone().unwrap_or_else(|| "Direct message".into()) } else { r.1.clone() },
                "isDirect": r.2, "isPrivate": r.3, "otherUserId": r.8, "avatarColor": r.10,
                "unread": if Some(r.0.as_str()) == open { 0 } else { r.7 },
                "external": r.4.is_some(), "pinned": always || r.6.unwrap_or(false), "alwaysPinned": always, "last": preview,
                "canDelete": !r.2 && !always && (r.5 == me.id || me.role == "ADMIN"),
            })
        })
        .collect())
}

/// The chat list as the nav hover menu needs it (live_api.rs nav_menu).
pub async fn nav_items(db: &sqlx::PgPool, me: &Me) -> Result<Vec<Value>, ApiError> { nav(db, me, None).await }

#[derive(Deserialize)]
pub struct NavQ { open: Option<String> }

/// GET /chat/nav: the chat list and who is online (polled while a chat is open).
pub async fn nav_list(State(state): State<Shared>, ChatMe(me): ChatMe, Query(q): Query<NavQ>) -> ApiResult<Value> {
    guard(&state).await?;
    touch(&me.id);
    Ok(Json(json!({ "nav": nav(&state.db, &me, q.open.as_deref()).await?, "online": online_ids() })))
}

/// GET /chat: the chat to open first (the first channel; #announcements is created when there is none).
pub async fn index(State(state): State<Shared>, ChatMe(me): ChatMe) -> ApiResult<Value> {
    guard(&state).await?;
    rename_general(&state.db).await?;
    // A client opens their first chat (pinned first, then the latest); they never create #announcements.
    if me.role == "CLIENT" {
        let list = nav(&state.db, &me, None).await?;
        let pick = list.iter().find(|n| n["pinned"] == true).or(list.first()).and_then(|n| n["id"].as_str().map(String::from));
        return match pick { Some(id) => Ok(Json(json!({ "id": id }))), None => Err(ApiError::not_found("No chats yet")) };
    }
    let first: Option<(String,)> = sqlx::query_as(
        r#"select c.id from "Channel" c where not c."isDirect" and (not c."isPrivate" or exists(select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = $1))
           order by c."createdAt" limit 1"#,
    )
    .bind(&me.id)
    .fetch_optional(&state.db)
    .await?;
    if let Some((id,)) = first { return Ok(Json(json!({ "id": id }))); }
    let id = util::new_id();
    let mut tx = state.db.begin().await?;
    sqlx::query(r#"insert into "Channel" (id, name, topic, "isPrivate", "isDirect", "clientOrgId", "createdById", "createdAt") values ($1, $2, 'Company-wide announcements', false, false, null, $3, $4)"#)
        .bind(&id).bind(ANNOUNCEMENTS).bind(&me.id).bind(util::now()).execute(&mut *tx).await?;
    sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) select $1, id, $2, false from "User" where role <> 'CLIENT'"#)
        .bind(&id).bind(util::now()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

// ───────────── The open chat ─────────────

async fn others_read_at(db: &sqlx::PgPool, channel: &str, me: &str) -> Result<Option<String>, ApiError> {
    let (t,): (Option<NaiveDateTime>,) = sqlx::query_as(r#"select max("lastReadAt") from "ChannelMember" where "channelId" = $1 and "userId" <> $2"#)
        .bind(channel).bind(me).fetch_one(db).await?;
    Ok(t.map(iso))
}

async fn file_count(db: &sqlx::PgPool, channel: &str) -> Result<i64, ApiError> {
    let (n,): (i64,) = sqlx::query_as(
        r#"select count(*) from "Attachment" a join "Message" m on m.id = a."messageId" where a."channelId" = $1 and m."deletedAt" is null"#,
    )
    .bind(channel).fetch_one(db).await?;
    Ok(n)
}

async fn member_list(db: &sqlx::PgPool, channel: &str) -> Result<Vec<(String, String, String, String, Option<String>)>, ApiError> {
    Ok(sqlx::query_as(
        r#"select u.id, u.name, u."avatarColor", u.role, u."clientOrgId" from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = $1 order by u.name"#,
    )
    .bind(channel).fetch_all(db).await?)
}

async fn mark_read(db: &sqlx::PgPool, channel: &str, uid: &str) -> Result<(), ApiError> {
    let at = util::now();
    let r = sqlx::query(r#"update "ChannelMember" set "lastReadAt" = $3 where "channelId" = $1 and "userId" = $2"#).bind(channel).bind(uid).bind(at).execute(db).await?;
    // "Seen" for the others in the chat (Socket.IO channel:read).
    if r.rows_affected() > 0 {
        crate::live_hub::to_room(&format!("channel:{channel}"), "channel:read", json!({ "channelId": channel, "userId": uid, "at": iso(at) }), Some(uid));
    }
    Ok(())
}

/// GET /chat/channels/{id}: everything the messenger needs. Opening a public channel joins it; opening reads it.
pub async fn page(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    rename_general(&state.db).await?;
    let db = &state.db;
    let ch = can_access(db, &me, &id).await?.ok_or_else(gone)?;
    touch(&me.id);
    let last_read: Option<(NaiveDateTime,)> = sqlx::query_as(r#"select "lastReadAt" from "ChannelMember" where "channelId" = $1 and "userId" = $2"#)
        .bind(&id).bind(&me.id).fetch_optional(db).await?;
    if last_read.is_none() {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) values ($1, $2, $3, false) on conflict do nothing"#)
            .bind(&id).bind(&me.id).bind(util::now()).execute(db).await?;
        bump(&id);
    }
    let members = member_list(db, &id).await?;
    let messages = window(db, &id, None).await?;
    // A client sees (and can mention or message) only the people in their chats and the owners and managers.
    let staff: Vec<(String, String, String)> = if me.role == "CLIENT" {
        sqlx::query_as(r#"select id, name, "avatarColor" from "User" where active and role in ('ADMIN', 'MANAGER')
            or id in (select m."userId" from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = $1 and u.role <> 'CLIENT' and u.active) order by name"#)
            .bind(&id).fetch_all(db).await?
    } else {
        sqlx::query_as(r#"select id, name, "avatarColor" from "User" where role <> 'CLIENT' and active order by name"#).fetch_all(db).await?
    };
    let files = file_count(db, &id).await?;
    mark_read(db, &id, &me.id).await?;
    let contact = is_contact(&me.role);
    let client_members: Vec<_> = members.iter().filter(|m| m.3 == "CLIENT").collect();
    let mut users: Vec<Value> = staff.iter().map(|u| json!({ "id": u.0, "name": u.1, "avatarColor": u.2 })).collect();
    users.extend(client_members.iter().map(|u| json!({ "id": u.0, "name": u.1, "avatarColor": u.2, "isClient": true, "canDm": contact })));
    let org: Option<(String,)> = match &ch.client_org_id {
        Some(o) => sqlx::query_as(r#"select name from "ClientOrg" where id = $1"#).bind(o).fetch_optional(db).await?,
        None => None,
    };
    let other = if ch.is_direct { members.iter().find(|m| m.0 != me.id).or(members.first()) } else { None };
    Ok(Json(json!({
        "me": { "id": me.id, "name": me.name },
        "manageMembers": contact,
        "channel": {
            "id": ch.id, "name": other.map(|o| o.1.clone()).unwrap_or(ch.name.clone()), "topic": ch.topic, "isDirect": ch.is_direct,
            "isPrivate": ch.is_private, "otherUserId": other.map(|o| o.0.clone()),
            "shared": org.map(|(n,)| json!({ "orgName": n, "clientNames": client_members.iter().map(|m| m.1.clone()).collect::<Vec<_>>() })),
        },
        "members": members.iter().map(|m| json!({ "id": m.0, "name": m.1, "avatarColor": m.2 })).collect::<Vec<_>>(),
        "nav": nav(db, &me, Some(&id)).await?,
        "online": online_ids(),
        "users": users,
        "messages": messages,
        "hasMore": messages.len() >= 60,
        "lastReadAt": last_read.map(|r| iso(r.0)),
        "othersReadAt": others_read_at(db, &id, &me.id).await?,
        "fileCount": files,
        "v": version(&id),
        "canCreateChannel": me.role != "CLIENT",
        "notices": crate::e2ee_chat::notices(db, &id).await?,
        "timerSec": crate::e2ee_chat::timer(db, &id).await?,
    })))
}

#[derive(Deserialize)]
pub struct PollQ {
    v: Option<u64>,
    from: Option<String>,
    thread: Option<String>,
}

/// GET /chat/channels/{id}/poll?v=…&from=…&thread=…: what changed since version `v`. Unchanged: only typing and "Seen".
/// Changed: the messages from `from` (the oldest one on screen) on, the open thread, members and file count; it also
/// marks the chat read, as the open chat does when a message arrives.
pub async fn poll(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Query(q): Query<PollQ>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    can_access(db, &me, &id).await?.ok_or_else(gone)?;
    touch(&me.id);
    let v = version(&id);
    let mut out = json!({ "v": v, "typing": typing_now(&id, &me.id), "othersReadAt": others_read_at(db, &id, &me.id).await? });
    if q.v == Some(v) { return Ok(Json(out)); }
    mark_read(db, &id, &me.id).await?;
    let from = q.from.as_deref().and_then(parse_iso);
    out["messages"] = json!(window(db, &id, from).await?);
    out["fileCount"] = json!(file_count(db, &id).await?);
    out["members"] = json!(member_list(db, &id).await?.iter().map(|m| json!({ "id": m.0, "name": m.1, "avatarColor": m.2 })).collect::<Vec<_>>());
    out["notices"] = json!(crate::e2ee_chat::notices(db, &id).await?);
    out["timerSec"] = json!(crate::e2ee_chat::timer(db, &id).await?);
    if let Some(t) = q.thread.filter(|t| valid_id(t)) {
        let in_channel: Option<(String,)> = sqlx::query_as(r#"select id from "Message" where id = $1 and "channelId" = $2"#).bind(&t).bind(&id).fetch_optional(db).await?;
        if in_channel.is_some() { out["thread"] = thread_of(db, &t).await?; }
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct OlderQ { before: String }

/// GET /chat/channels/{id}/older?before=…: 50 more top-level messages (loadOlder).
pub async fn older(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Query(q): Query<OlderQ>) -> ApiResult<Value> {
    guard(&state).await?;
    can_access(&state.db, &me, &id).await?.ok_or_else(gone)?;
    let before = parse_iso(&q.before).ok_or_else(|| ApiError::bad("Bad date"))?;
    let list = ids(&state.db, r#"select id from "Message" where "channelId" = $1 and "parentId" is null and "createdAt" < $2 order by "createdAt" desc limit 50"#, &id, Some(before)).await?;
    Ok(Json(json!(messages_by_ids(&state.db, &list).await?)))
}

/// GET /chat/threads/{id}: a message and its replies (loadThread).
pub async fn thread(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    if !valid_id(&id) { return Err(ApiError::not_found("Message not found")); }
    let row: Option<(String,)> = sqlx::query_as(r#"select "channelId" from "Message" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let (channel,) = row.ok_or_else(|| ApiError::not_found("Message not found"))?;
    can_access(&state.db, &me, &channel).await?.ok_or_else(gone)?;
    Ok(Json(thread_of(&state.db, &id).await?))
}

// ───────────── Sending, editing, reactions (server.ts socket events) ─────────────

#[derive(Deserialize)]
pub struct RefIn { kind: Option<String>, id: Option<String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendIn {
    body: Option<String>,
    parent_id: Option<String>,
    #[serde(default)]
    attachment_ids: Vec<String>,
    #[serde(rename = "ref")]
    card: Option<RefIn>,
    /// An end-to-end encrypted message: the Megolm ciphertext (the body stays empty on the server).
    #[serde(default)]
    e2ee: Option<crate::e2ee_chat::CipherIn>,
    /// Who an encrypted message mentions (the server can't read the text to find them).
    #[serde(default)]
    mentions: Vec<String>,
}

pub const MAX_ATTACHMENTS: usize = 10;

/// POST /chat/channels/{id}/messages (message:send).
pub async fn send(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Json(b): Json<SendIn>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    if util::hit(&format!("sock:msg:{}", me.id), 15, 10).is_err() { return Err(too_fast("You're sending messages too fast. Slow down a little.")); }
    let cipher = match b.e2ee { Some(c) => Some(c.checked()?), None => None };
    let body: String = if cipher.is_some() { String::new() } else { b.body.unwrap_or_default().trim().chars().take(4000).collect() };
    let mentions = b.mentions;
    let mut att: Vec<String> = vec![];
    for a in b.attachment_ids.into_iter().filter(|x| x.len() <= 40) { if !att.contains(&a) { att.push(a); } }
    if att.len() > MAX_ATTACHMENTS { return Err(ApiError::bad(format!("Attach up to {MAX_ATTACHMENTS} files per message."))); }
    let card = b.card.and_then(|r| match (r.kind, r.id) {
        (Some(k), Some(i)) if crate::chat_refs::is_ref_kind(&k) => Some((k, i)),
        _ => None,
    });
    if body.is_empty() && att.is_empty() && card.is_none() && cipher.is_none() { return Err(ApiError::bad("Write a message first.")); }
    let ch = can_access(db, &me, &id).await?.ok_or_else(gone)?;
    if let Some((k, i)) = &card {
        if crate::chat_refs::resolve(db, &me, k, i).await?.is_none() { return Err(ApiError::bad("You can’t share that item, or it no longer exists.")); }
    }
    if !att.is_empty() {
        let (own,): (i64,) = sqlx::query_as(r#"select count(*) from "Attachment" where id = any($1) and "uploaderId" = $2 and "channelId" = $3 and "messageId" is null"#)
            .bind(&att).bind(&me.id).bind(&id).fetch_one(db).await?;
        if own as usize != att.len() { return Err(ApiError::bad("Some files are no longer available. Attach them again.")); }
    }
    let mut parent = None;
    if let Some(p) = b.parent_id {
        let row: Option<(String, Option<String>)> = sqlx::query_as(r#"select "channelId", "parentId" from "Message" where id = $1"#).bind(&p).fetch_optional(db).await?;
        match row { Some((c, None)) if c == id => parent = Some(p), _ => return Err(ApiError::not_found("Message not found")) }
    }
    let now = util::now();
    // Public channels: joining by posting.
    sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) values ($1, $2, $3, false) on conflict ("channelId", "userId") do update set "lastReadAt" = $3"#)
        .bind(&id).bind(&me.id).bind(now).execute(db).await?;
    let mid = util::new_id();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Message" (id, "channelId", "authorId", body, "createdAt", "parentId", "refKind", "refId") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
        .bind(&mid).bind(&id).bind(&me.id).bind(&body).bind(now).bind(&parent)
        .bind(card.as_ref().map(|c| c.0.clone())).bind(card.as_ref().map(|c| c.1.clone()))
        .execute(&mut *tx).await?;
    if !att.is_empty() {
        sqlx::query(r#"update "Attachment" set "messageId" = $1 where id = any($2) and "uploaderId" = $3 and "channelId" = $4 and "messageId" is null"#)
            .bind(&mid).bind(&att).bind(&me.id).bind(&id).execute(&mut *tx).await?;
    }
    if let Some(c) = &cipher { crate::e2ee_chat::store_cipher(&mut tx, &mid, &id, c, now).await?; }
    tx.commit().await?;
    bump(&id);
    live().lock().unwrap_or_else(|e| e.into_inner()).typing.remove(&(id.clone(), me.id.clone()));
    let msg = messages_by_ids(db, std::slice::from_ref(&mid)).await?.pop().unwrap_or(Value::Null);

    // Mentioned members get a mention; in a direct message the other person gets a DM notification.
    let members: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        r#"select m."userId", u.name, u.role, u."clientOrgId" from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = $1"#,
    )
    .bind(&id).fetch_all(db).await?;
    let place = if ch.is_direct { "a direct message".to_string() } else { format!("#{}", ch.name) };
    let first_kind = msg["attachments"].get(0).and_then(|a| a["kind"].as_str()).map(String::from);
    // Chat list previews and nav badges in every member's tabs (Socket.IO channel:activity); never for thread replies.
    let encrypted = cipher.is_some();
    let activity = (parent.is_none()).then(|| json!({ "channelId": id, "fromId": me.id, "preview": {
        "id": mid, "author": me.name, "authorId": me.id, "at": msg["createdAt"],
        "body": if !body.is_empty() { body.clone() } else if let Some((k, _)) = &card { ref_fallback(k).into() } else { String::new() },
        "attachment": if encrypted { Value::Null } else { msg["attachments"].get(0).map(|a| json!({ "kind": a["kind"], "name": a["name"] })).unwrap_or(Value::Null) },
        "e2ee": msg["e2ee"],
    } }));
    if let Some(a) = &activity { crate::live_hub::to_user(&me.id, "channel:activity", a.clone()); }
    for (uid, name, role, org) in members {
        if uid == me.id || !actor_access(db, &uid, &role, org.as_deref(), &id).await? { continue; }
        if let Some(a) = &activity { crate::live_hub::to_user(&uid, "channel:activity", a.clone()); }
        let href = format!("/chat/{id}");
        // Encrypted: the server has no text, so notifications never carry it; mentions come from the sender's list.
        if encrypted {
            if mentions.contains(&uid) {
                shared::notify(db, &[Some(uid)], shared::Notify { kind: "MENTION", title: format!("{} mentioned you in {place}", me.name), body: None, href, actor_name: Some(me.name.clone()) }, None).await?;
            } else if ch.is_direct {
                shared::notify(db, &[Some(uid)], shared::Notify { kind: "DM", title: format!("New message from {}", me.name), body: None, href, actor_name: Some(me.name.clone()) }, None).await?;
            }
            continue;
        }
        if !body.is_empty() && body.contains(&format!("@{name}")) {
            shared::notify(db, &[Some(uid)], shared::Notify { kind: "MENTION", title: format!("{} mentioned you in {place}", me.name), body: Some(body.clone()), href, actor_name: Some(me.name.clone()) }, None).await?;
        } else if ch.is_direct {
            let text = if !body.is_empty() { body.clone() } else if let Some((k, _)) = &card { ref_fallback(k).into() } else if first_kind.as_deref() == Some("AUDIO") { "Sent a voice message".into() } else {
                format!("Sent {} file{}", att.len(), if att.len() == 1 { "" } else { "s" })
            };
            shared::notify(db, &[Some(uid)], shared::Notify { kind: "DM", title: format!("New message from {}", me.name), body: Some(text), href, actor_name: Some(me.name.clone()) }, None).await?;
        }
    }
    Ok(Json(msg))
}

#[derive(Deserialize)]
pub struct EditIn {
    #[serde(default)]
    body: String,
    /// The edited text, encrypted (end-to-end encrypted messages are edited with new ciphertext).
    #[serde(default)]
    e2ee: Option<crate::e2ee_chat::CipherIn>,
}

async fn own_message(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<(String, Option<NaiveDateTime>), ApiError> {
    let row: Option<(String, String, Option<NaiveDateTime>)> = if valid_id(id) {
        sqlx::query_as(r#"select "channelId", "authorId", "deletedAt" from "Message" where id = $1"#).bind(id).fetch_optional(db).await?
    } else { None };
    let (channel, author, deleted) = row.ok_or_else(|| ApiError::not_found("Message not found"))?;
    if author != me.id || can_access(db, me, &channel).await?.is_none() { return Err(ApiError::not_found("Message not found")); }
    Ok((channel, deleted))
}

/// POST /chat/messages/{id}/edit (message:edit): your own message, not deleted.
pub async fn edit(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Json(b): Json<EditIn>) -> ApiResult<Value> {
    guard(&state).await?;
    if util::hit(&format!("sock:edit:{}", me.id), 20, 10).is_err() { return Err(too_fast("Slow down a little.")); }
    let body: String = b.body.trim().chars().take(4000).collect();
    let (channel, deleted) = own_message(&state.db, &me, &id).await?;
    if deleted.is_some() { return Err(ApiError::bad("Write a message first.")); }
    if let Some(c) = b.e2ee {
        crate::e2ee_chat::edit_cipher(&state.db, &id, &c.checked()?).await?;
    } else {
        if body.is_empty() { return Err(ApiError::bad("Write a message first.")); }
        if crate::e2ee_chat::is_encrypted(&state.db, &id).await? { return Err(ApiError::bad("This message is end-to-end encrypted. Edit it again from a browser with your keys.")); }
        sqlx::query(r#"update "Message" set body = $2, "editedAt" = $3 where id = $1"#).bind(&id).bind(&body).bind(util::now()).execute(&state.db).await?;
    }
    bump(&channel);
    Ok(Json(messages_by_ids(&state.db, &[id]).await?.pop().unwrap_or(Value::Null)))
}

/// POST /chat/messages/{id}/delete (message:delete): deleting a message deletes its files too.
pub async fn delete_message(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    if util::hit(&format!("sock:edit:{}", me.id), 20, 10).is_err() { return Err(too_fast("Slow down a little.")); }
    let (channel, _) = own_message(&state.db, &me, &id).await?;
    let keys: Vec<(String,)> = sqlx::query_as(r#"delete from "Attachment" where "messageId" = $1 returning "storageKey""#).bind(&id).fetch_all(&state.db).await?;
    crate::chat_files::remove_bytes(keys.into_iter().map(|k| k.0));
    sqlx::query(r#"update "Message" set body = '', "deletedAt" = $2 where id = $1"#).bind(&id).bind(util::now()).execute(&state.db).await?;
    sqlx::query(r#"delete from "E2eeMessage" where "messageId" = $1"#).bind(&id).execute(&state.db).await?;
    bump(&channel);
    Ok(Json(messages_by_ids(&state.db, &[id]).await?.pop().unwrap_or(Value::Null)))
}

#[derive(Deserialize)]
pub struct ReactIn { emoji: String }

/// POST /chat/messages/{id}/react (reaction:toggle).
pub async fn react(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Json(b): Json<ReactIn>) -> ApiResult<Value> {
    guard(&state).await?;
    if util::hit(&format!("sock:react:{}", me.id), 30, 10).is_err() { return Err(too_fast("Slow down a little.")); }
    if b.emoji.is_empty() || b.emoji.chars().count() > 4 { return Err(ApiError::bad("Pick an emoji")); }
    let row: Option<(String,)> = if valid_id(&id) { sqlx::query_as(r#"select "channelId" from "Message" where id = $1"#).bind(&id).fetch_optional(&state.db).await? } else { None };
    let (channel,) = row.ok_or_else(|| ApiError::not_found("Message not found"))?;
    can_access(&state.db, &me, &channel).await?.ok_or_else(|| ApiError::not_found("Message not found"))?;
    let gone = sqlx::query(r#"delete from "Reaction" where "messageId" = $1 and "userId" = $2 and emoji = $3"#).bind(&id).bind(&me.id).bind(&b.emoji).execute(&state.db).await?;
    if gone.rows_affected() == 0 {
        sqlx::query(r#"insert into "Reaction" ("messageId", "userId", emoji) values ($1, $2, $3) on conflict do nothing"#).bind(&id).bind(&me.id).bind(&b.emoji).execute(&state.db).await?;
    }
    bump(&channel);
    Ok(Json(messages_by_ids(&state.db, &[id]).await?.pop().unwrap_or(Value::Null)))
}

/// POST /chat/channels/{id}/typing: "… is typing" for the others in the chat (3.5 seconds).
pub async fn typing(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    if util::hit(&format!("sock:typing:{}", me.id), 10, 10).is_err() { return Ok(Json(json!({ "ok": false }))); }
    can_access(&state.db, &me, &id).await?.ok_or_else(gone)?;
    live().lock().unwrap_or_else(|e| e.into_inner()).typing.insert((id.clone(), me.id.clone()), (me.name.clone(), now_ms()));
    crate::live_hub::to_room(&format!("channel:{id}"), "typing", json!({ "channelId": id, "userId": me.id, "name": me.name }), Some(&me.id));
    Ok(Json(json!({ "ok": true })))
}

/// POST /chat/channels/{id}/read (markRead).
pub async fn read(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    mark_read(&state.db, &id, &me.id).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PinIn { pinned: bool }

/// POST /chat/channels/{id}/pin (setPinned): your own list; #announcements is always pinned; never joins a channel.
pub async fn pin(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Json(b): Json<PinIn>) -> ApiResult<Value> {
    guard(&state).await?;
    let ch = can_access(&state.db, &me, &id).await?.ok_or_else(gone)?;
    if is_general(&ch.name, ch.is_direct) { return Ok(Json(json!({ "pinned": true }))); }
    let r = sqlx::query(r#"update "ChannelMember" set pinned = $3 where "channelId" = $1 and "userId" = $2"#).bind(&id).bind(&me.id).bind(b.pinned).execute(&state.db).await?;
    if r.rows_affected() == 0 { return Err(ApiError::bad("Open this chat first to pin it.")); }
    Ok(Json(json!({ "pinned": b.pinned })))
}

// ───────────── Channels and direct messages ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewChannel {
    name: String,
    topic: Option<String>,
    #[serde(default)]
    is_private: bool,
    client_org_id: Option<String>,
}

pub fn channel_name_problem(name: &str) -> Option<&'static str> {
    if name.chars().count() < 2 { return Some("Name too short"); }
    if name.chars().count() > 40 { return Some("String must contain at most 40 character(s)"); }
    let mut cs = name.chars();
    let first_ok = cs.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !first_ok || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
        return Some("Use lowercase letters, numbers and dashes");
    }
    None
}

/// POST /chat/channels (createChannel): staff only. Public channels include every staff member.
pub async fn create_channel(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<NewChannel>) -> ApiResult<Value> {
    guard(&state).await?;
    if me.role == "CLIENT" { return Err(ApiError::forbidden("Only your team can create channels.")); }
    let db = &state.db;
    let name = b.name.trim().to_lowercase();
    if let Some(p) = channel_name_problem(&name) { return Err(ApiError::bad(p)); }
    let topic: String = b.topic.unwrap_or_default().trim().to_string();
    if topic.chars().count() > 200 { return Err(ApiError::bad("String must contain at most 200 character(s)")); }
    let taken: Option<(String,)> = sqlx::query_as(r#"select id from "Channel" where name = $1 and not "isDirect" limit 1"#).bind(&name).fetch_optional(db).await?;
    if taken.is_some() { return Err(ApiError::bad("A channel with this name already exists")); }
    let org_in = b.client_org_id.filter(|o| !o.is_empty());
    // A channel shared with a client always starts owners-only (plus the creator and the client's people).
    let is_private = b.is_private || org_in.is_some();
    let mut org = None;
    if let Some(o) = org_in {
        if !is_contact(&me.role) { return Err(ApiError::bad("Only owners and managers can share a channel with a client.")); }
        let row: Option<(String,)> = sqlx::query_as(r#"select id from "ClientOrg" where id = $1"#).bind(&o).fetch_optional(db).await?;
        org = Some(row.ok_or_else(|| ApiError::bad("Client not found"))?.0);
    }
    let id = util::new_id();
    let now = util::now();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Channel" (id, name, topic, "isPrivate", "isDirect", "clientOrgId", "createdById", "createdAt") values ($1, $2, $3, $4, false, $5, $6, $7)"#)
        .bind(&id).bind(&name).bind(if topic.is_empty() { None } else { Some(&topic) }).bind(is_private).bind(&org).bind(&me.id).bind(now)
        .execute(&mut *tx).await?;
    if is_private {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) values ($1, $2, $3, false)"#).bind(&id).bind(&me.id).bind(now).execute(&mut *tx).await?;
    } else {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) select $1, id, $2, false from "User" where role <> 'CLIENT' and active"#)
            .bind(&id).bind(now).execute(&mut *tx).await?;
    }
    if let Some(o) = &org {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) select $1, id, $2, false from "User" where role = 'CLIENT' and "clientOrgId" = $3 and active on conflict do nothing"#)
            .bind(&id).bind(now).bind(o).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    ensure_admins_in_client_chat(db, &id).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectIn { user_id: String }

/// POST /chat/direct (openDirect): open or create the DM. Only owners and managers may DM a client.
pub async fn direct(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<DirectIn>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    let other: Option<(String, bool, Option<String>)> = if valid_id(&b.user_id) {
        sqlx::query_as(r#"select role, active, "clientOrgId" from "User" where id = $1"#).bind(&b.user_id).fetch_optional(db).await?
    } else { None };
    let not_found = || ApiError::bad("Person not found");
    let (role, active, org) = other.ok_or_else(not_found)?;
    if !active || b.user_id == me.id { return Err(not_found()); }
    if role == "CLIENT" && (!is_contact(&me.role) || org.is_none()) { return Err(not_found()); }
    // Clients start direct messages only with owners and managers.
    if me.role == "CLIENT" && !is_contact(&role) { return Err(not_found()); }
    let mut pair = [me.id.clone(), b.user_id.clone()];
    pair.sort();
    let name = format!("dm:{}", pair.join(":"));
    let have: Option<(String,)> = sqlx::query_as(r#"select id from "Channel" where "isDirect" and name = $1 limit 1"#).bind(&name).fetch_optional(db).await?;
    if let Some((id,)) = have { return Ok(Json(json!({ "id": id }))); }
    let id = util::new_id();
    let now = util::now();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Channel" (id, name, topic, "isPrivate", "isDirect", "clientOrgId", "createdById", "createdAt") values ($1, $2, null, true, true, null, $3, $4)"#)
        .bind(&id).bind(&name).bind(&me.id).bind(now).execute(&mut *tx).await?;
    for u in &pair {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) values ($1, $2, $3, false)"#).bind(&id).bind(u).bind(now).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

/// POST /chat/channels/{id}/delete (deleteChannel): its creator or an owner; never #announcements or a DM.
pub async fn delete_channel(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    let ch = can_access(db, &me, &id).await?.ok_or_else(gone)?;
    if ch.is_direct { return Err(ApiError::bad("Direct messages can't be deleted.")); }
    if is_general(&ch.name, false) { return Err(ApiError::bad("#announcements can't be deleted.")); }
    if ch.created_by_id != me.id && me.role != "ADMIN" { return Err(ApiError::forbidden("Only the person who created this channel can delete it.")); }
    let keys: Vec<(String,)> = sqlx::query_as(r#"select "storageKey" from "Attachment" where "channelId" = $1"#).bind(&id).fetch_all(db).await?;
    // Messages, members and files cascade.
    let mut tx = db.begin().await?;
    sqlx::query(r#"delete from "Attachment" where "channelId" = $1"#).bind(&id).execute(&mut *tx).await?;
    sqlx::query(r#"delete from "Channel" where id = $1"#).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    crate::chat_files::remove_bytes(keys.into_iter().map(|k| k.0));
    bump(&id);
    Ok(Json(json!({ "ok": format!("#{} deleted.", ch.name) })))
}

// ───────────── Members (ChannelMembers.tsx) ─────────────

type PersonRow = (String, String, String, String, Option<String>, Option<String>);
fn person(u: &PersonRow) -> Value { json!({ "id": u.0, "name": u.1, "role": u.2, "avatarColor": u.3, "org": u.5 }) }

/// GET /chat/channels/{id}/members (channelMembers): owners and managers only.
pub async fn members(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    if !is_contact(&me.role) { return Err(ApiError::forbidden("Only owners and managers can manage chat members.")); }
    let ch = can_access(db, &me, &id).await?.filter(|c| !c.is_direct).ok_or_else(gone)?;
    let rows: Vec<PersonRow> = sqlx::query_as(
        r#"select u.id, u.name, u.role, u."avatarColor", u."clientOrgId", o.name from "ChannelMember" m join "User" u on u.id = m."userId"
           left join "ClientOrg" o on o.id = u."clientOrgId" where m."channelId" = $1 and u.active order by u.name"#,
    )
    .bind(&id).fetch_all(db).await?;
    let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let org = ch.client_org_id.clone().or_else(|| rows.iter().find(|r| r.2 == "CLIENT").and_then(|r| r.4.clone()));
    let allow_clients = org.is_some() || ch.is_private;
    let candidates: Vec<PersonRow> = sqlx::query_as(
        r#"select u.id, u.name, u.role, u."avatarColor", u."clientOrgId", o.name from "User" u left join "ClientOrg" o on o.id = u."clientOrgId"
           where u.active and not (u.id = any($1)) and (u.role <> 'CLIENT' or ($2 and u."clientOrgId" is not null and ($3::text is null or u."clientOrgId" = $3)))
           order by u.name limit 200"#,
    )
    .bind(&ids).bind(allow_clients).bind(&org).fetch_all(db).await?;
    Ok(Json(json!({ "members": rows.iter().map(person).collect::<Vec<_>>(), "candidates": candidates.iter().map(person).collect::<Vec<_>>(), "hasClient": org.is_some() })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberIn { user_id: String }

/// canAddToChannel(): clients only by owners/managers, into private group chats or their own shared channel, one organisation per chat.
async fn add_refusal(db: &sqlx::PgPool, me: &Me, ch: &Ch, role: &str, org: Option<&str>, active: bool) -> Result<Option<&'static str>, ApiError> {
    if !active { return Ok(Some("Person not found")); }
    if ch.is_direct { return Ok(Some("Can't add people to a direct message")); }
    if role != "CLIENT" { return Ok(None); }
    if !is_contact(&me.role) { return Ok(Some("Only owners and managers can add client people to a chat.")); }
    let Some(org) = org else { return Ok(Some("Person not found")) };
    if ch.client_org_id.as_deref().is_some_and(|o| o != org) { return Ok(Some("This chat is shared with a different client.")); }
    if ch.client_org_id.is_none() && !ch.is_private { return Ok(Some("Client people can only join private group chats or their own shared channel.")); }
    let (other,): (i64,) = sqlx::query_as(
        r#"select count(*) from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = $1 and u.role = 'CLIENT' and u."clientOrgId" is distinct from $2"#,
    )
    .bind(&ch.id).bind(org).fetch_one(db).await?;
    if other > 0 { return Ok(Some("This chat already has people from a different client.")); }
    Ok(None)
}

/// POST /chat/channels/{id}/members (addMember).
pub async fn add_member(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<MemberIn>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    let ch = can_access(db, &me, &id).await?.ok_or_else(gone)?;
    let target: Option<(String, String, Option<String>, bool)> = if valid_id(&b.user_id) {
        sqlx::query_as(r#"select name, role, "clientOrgId", active from "User" where id = $1"#).bind(&b.user_id).fetch_optional(db).await?
    } else { None };
    let (name, role, org, active) = target.ok_or_else(|| ApiError::bad("Person not found"))?;
    if let Some(r) = add_refusal(db, &me, &ch, &role, org.as_deref(), active).await? { return Err(ApiError::bad(r)); }
    sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) values ($1, $2, $3, false) on conflict do nothing"#)
        .bind(&id).bind(&b.user_id).bind(util::now()).execute(db).await?;
    if role == "CLIENT" { ensure_admins_in_client_chat(db, &id).await?; }
    bump(&id);
    Ok(Json(json!({ "ok": format!("{name} added.") })))
}

/// POST /chat/channels/{id}/members/{user}/delete (removeMember): owners stay in chats with a client.
pub async fn remove_member(State(state): State<Shared>, me: Me, Path((id, user)): Path<(String, String)>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    if !is_contact(&me.role) { return Err(ApiError::forbidden("Only owners and managers can remove people from a chat.")); }
    let ch = can_access(db, &me, &id).await?.ok_or_else(gone)?;
    if ch.is_direct { return Err(ApiError::bad("Can't remove people from a direct message")); }
    if user == me.id { return Err(ApiError::bad("Use Leave to leave a chat yourself.")); }
    let target: Option<(String, String)> = sqlx::query_as(r#"select role, name from "User" where id = $1"#).bind(&user).fetch_optional(db).await?;
    let (role, name) = target.ok_or_else(|| ApiError::bad("Person not found"))?;
    if role == "ADMIN" && has_client(db, &id).await? { return Err(ApiError::bad("Owners are always included in chats with a client.")); }
    sqlx::query(r#"delete from "ChannelMember" where "channelId" = $1 and "userId" = $2"#).bind(&id).bind(&user).execute(db).await?;
    bump(&id);
    Ok(Json(json!({ "ok": format!("{name} removed.") })))
}

// ───────────── Search ─────────────

#[derive(Deserialize)]
pub struct SearchQ { q: String, channel: Option<String> }

/// Postgres ILIKE pattern for "contains", with the wildcards in the text escaped (Prisma's `contains`).
pub fn like_pattern(term: &str) -> String {
    let esc: String = term.chars().flat_map(|c| if matches!(c, '%' | '_' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
    format!("%{esc}%")
}

/// GET /chat/search?q=…&channel=… (searchMessages): across your chats, or inside one chat.
pub async fn search(State(state): State<Shared>, ChatMe(me): ChatMe, Query(q): Query<SearchQ>) -> ApiResult<Value> {
    guard(&state).await?;
    let db = &state.db;
    let term: String = q.q.trim().chars().take(100).collect();
    if term.chars().count() < 2 { return Ok(Json(json!([]))); }
    if let Some(c) = &q.channel { can_access(db, &me, c).await?.ok_or_else(gone)?; }
    let sql = format!(
        r#"select x.id, x.body, x."createdAt", u.name, c.id, c.name, c."isDirect" from "Message" x join "User" u on u.id = x."authorId" join "Channel" c on c.id = x."channelId"
           where x.body ilike $3 and x."deletedAt" is null and {} and ($4::text is null or x."channelId" = $4) order by x."createdAt" desc limit 30"#,
        visible_sql(&me)
    );
    // Encrypted messages keep an empty body on the server, so search never matches (or shows) their text.
    let qq = sqlx::query_as(&sql).bind(&me.id);
    let qq = match second(db, &me).await? { Second::Owner(b) => qq.bind(b), Second::Org(o) => qq.bind(o) };
    let rows: Vec<(String, String, NaiveDateTime, String, String, String, bool)> = qq.bind(like_pattern(&term)).bind(&q.channel).fetch_all(db).await?;
    Ok(Json(json!(rows.iter().map(|r| json!({
        "id": r.0, "body": r.1, "createdAt": iso(r.2), "author": { "name": r.3 },
        "channel": { "id": r.4, "name": r.5, "isDirect": r.6 }, "href": format!("/chat/{}", r.4),
    })).collect::<Vec<_>>())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_rules() {
        assert!(is_general("announcements", false) && is_general("general", false) && !is_general("general", true));
        assert_eq!(channel_name_problem("a"), Some("Name too short"));
        assert_eq!(channel_name_problem("-abc"), Some("Use lowercase letters, numbers and dashes"));
        assert_eq!(channel_name_problem("Payments"), Some("Use lowercase letters, numbers and dashes"));
        assert_eq!(channel_name_problem("payments-team_2"), None);
        assert!(valid_id("cmxt12x4n001hs3nyw6mfeqpm") && !valid_id("a b") && !valid_id(""));
        assert_eq!(like_pattern("50%_off"), "%50\\%\\_off%");
        assert_eq!(ref_fallback("TASK"), "Shared a task");
    }

    #[test]
    fn versions_move_forward() {
        let before = version("test-channel");
        bump("test-channel");
        let after = version("test-channel");
        assert!(after > before || before == base());
        bump("test-channel");
        assert!(version("test-channel") > after);
    }
}
