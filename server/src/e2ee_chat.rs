//! End-to-end encrypted chat, the chat side: encrypted message rows, delivery receipts, the disappearing-messages
//! timer, chat notices (security keys changed, timer changed) and the job that deletes expired messages.
//! The server never sees message text: "Message".body stays empty and "E2eeMessage" holds the Megolm ciphertext,
//! the sending device and the session id. Keys, devices and the backup are in e2ee.rs.
use crate::chat::{bump, can_access, iso, valid_id, ChatMe};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Disappearing-message timers people can pick (seconds; 0 = off). Debug builds add a 10-second one for tests.
pub fn timer_options() -> Vec<i32> {
    let mut v = vec![0, 300, 3600, 86_400, 604_800, 2_419_200];
    if cfg!(debug_assertions) { v.insert(1, 10); }
    v
}

/// Base64 (standard or URL-safe, padded or not) of a sane length.
pub fn b64ok(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'))
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CipherIn {
    ciphertext: String,
    sender_key: String,
    device_id: String,
    session_id: String,
}
impl CipherIn {
    /// Shape checks only: the server can't (and doesn't need to) verify the ciphertext; recipients do.
    pub fn checked(self) -> Result<Self, ApiError> {
        let ok = b64ok(&self.ciphertext, 120_000) && b64ok(&self.sender_key, 64) && b64ok(&self.session_id, 64) && valid_device(&self.device_id);
        if ok { Ok(self) } else { Err(ApiError::bad("That encrypted message isn't valid.")) }
    }
}
pub fn valid_device(id: &str) -> bool { (6..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric()) }

pub async fn timer(db: &sqlx::PgPool, channel: &str) -> Result<i32, ApiError> {
    let row: Option<(i32,)> = sqlx::query_as(r#"select "timerSec" from "ChannelE2ee" where "channelId" = $1"#).bind(channel).fetch_optional(db).await?;
    Ok(row.map(|r| r.0).unwrap_or(0))
}

/// Stores a new encrypted message's ciphertext, with its expiry when the chat has a timer.
pub async fn store_cipher(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, mid: &str, channel: &str, c: &CipherIn, now: NaiveDateTime) -> Result<(), ApiError> {
    let row: Option<(i32,)> = sqlx::query_as(r#"select "timerSec" from "ChannelE2ee" where "channelId" = $1"#).bind(channel).fetch_optional(&mut **tx).await?;
    let expires = row.map(|r| r.0).filter(|s| *s > 0).map(|s| now + chrono::Duration::seconds(s as i64));
    sqlx::query(r#"insert into "E2eeMessage" ("messageId", ciphertext, "senderKey", "deviceId", "sessionId", "expiresAt") values ($1, $2, $3, $4, $5, $6)"#)
        .bind(mid).bind(&c.ciphertext).bind(&c.sender_key).bind(&c.device_id).bind(&c.session_id).bind(expires)
        .execute(&mut **tx).await?;
    Ok(())
}

/// An edit: new ciphertext for the message (a plaintext message edited this way loses its plaintext).
pub async fn edit_cipher(db: &sqlx::PgPool, mid: &str, c: &CipherIn) -> Result<(), ApiError> {
    let mut tx = db.begin().await?;
    sqlx::query(
        r#"insert into "E2eeMessage" ("messageId", ciphertext, "senderKey", "deviceId", "sessionId") values ($1, $2, $3, $4, $5)
           on conflict ("messageId") do update set ciphertext = $2, "senderKey" = $3, "deviceId" = $4, "sessionId" = $5"#,
    )
    .bind(mid).bind(&c.ciphertext).bind(&c.sender_key).bind(&c.device_id).bind(&c.session_id)
    .execute(&mut *tx).await?;
    sqlx::query(r#"update "Message" set body = '', "editedAt" = $2 where id = $1"#).bind(mid).bind(util::now()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn is_encrypted(db: &sqlx::PgPool, mid: &str) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(r#"select exists(select 1 from "E2eeMessage" where "messageId" = $1)"#).bind(mid).fetch_one(db).await?)
}

/// "sent" / "delivered" / "read": every other member of the chat delivered (or read) it.
fn status(others: i64, delivered: i64, read: i64) -> &'static str {
    if others > 0 && read >= others { "read" } else if others > 0 && delivered >= others { "delivered" } else { "sent" }
}

type CipherRow = (String, String, String, String, String, Option<NaiveDateTime>, i64, i64, i64);
const CIPHER_SQL: &str = r#"select e."messageId", e.ciphertext, e."senderKey", e."deviceId", e."sessionId", e."expiresAt",
    (select count(*) from "ChannelMember" cm where cm."channelId" = m."channelId" and cm."userId" <> m."authorId"),
    (select count(*) from "MessageReceipt" r join "ChannelMember" cm on cm."channelId" = m."channelId" and cm."userId" = r."userId"
        where r."messageId" = m.id and r."userId" <> m."authorId" and r."deliveredAt" is not null),
    (select count(*) from "MessageReceipt" r join "ChannelMember" cm on cm."channelId" = m."channelId" and cm."userId" = r."userId"
        where r."messageId" = m.id and r."userId" <> m."authorId" and r."readAt" is not null)
    from "E2eeMessage" e join "Message" m on m.id = e."messageId" where e."messageId" = any($1)"#;

/// The encrypted part of messages (messages_by_ids): message id → { ciphertext, senderKey, deviceId, sessionId,
/// expiresAt, receipt }.
pub async fn ciphers(db: &sqlx::PgPool, ids: &[String]) -> Result<HashMap<String, Value>, ApiError> {
    let rows: Vec<CipherRow> = sqlx::query_as(CIPHER_SQL).bind(ids).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let v = json!({ "ciphertext": r.1, "senderKey": r.2, "deviceId": r.3, "sessionId": r.4, "expiresAt": r.5.map(iso), "receipt": status(r.6, r.7, r.8) });
            (r.0, v)
        })
        .collect())
}

/// Moves expiresAt and the receipt to the message's top level (the web reads them there).
pub fn lift(mut m: Value) -> Value {
    let (exp, rec) = (m["e2ee"]["expiresAt"].clone(), m["e2ee"]["receipt"].clone());
    if let Some(o) = m.as_object_mut() {
        o.insert("expiresAt".into(), exp);
        o.insert("receipt".into(), rec);
    }
    m
}

/// The chat's notices, oldest first (the last 200).
pub async fn notices(db: &sqlx::PgPool, channel: &str) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String, Option<String>, String, Option<i32>, NaiveDateTime)> = sqlx::query_as(
        r#"select id, kind, "userId", "userName", "timerSec", "createdAt" from (select * from "ChatNotice" where "channelId" = $1 order by "createdAt" desc limit 200) n order by "createdAt""#,
    )
    .bind(channel).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| json!({ "id": r.0, "kind": r.1, "userId": r.2, "userName": r.3, "timerSec": r.4, "createdAt": iso(r.5) })).collect())
}

/// "<Name>'s security keys changed" in every chat the person is in (they added or replaced a device).
pub async fn key_change_notices(db: &sqlx::PgPool, uid: &str) -> Result<(), ApiError> {
    let name: Option<(String,)> = sqlx::query_as(r#"select name from "User" where id = $1"#).bind(uid).fetch_optional(db).await?;
    let name = name.map(|n| n.0).unwrap_or_default();
    let chans: Vec<(String,)> = sqlx::query_as(r#"select "channelId" from "ChannelMember" where "userId" = $1"#).bind(uid).fetch_all(db).await?;
    let now = util::now();
    for (c,) in &chans {
        sqlx::query(r#"insert into "ChatNotice" (id, "channelId", kind, "userId", "userName", "createdAt") values ($1, $2, 'KEYS', $3, $4, $5)"#)
            .bind(util::new_id()).bind(c).bind(uid).bind(&name).bind(now).execute(db).await?;
        bump(c);
    }
    Ok(())
}

// ───────────── Endpoints ─────────────

/// GET /e2ee/channels/{id}: who gets the room keys (the members), the timer and its choices.
pub async fn channel_info(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    crate::chat::guard(&state).await?;
    can_access(&state.db, &me, &id).await?.ok_or_else(|| ApiError::not_found("Channel not found"))?;
    let members: Vec<(String,)> = sqlx::query_as(r#"select m."userId" from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = $1 and u.active order by m."userId""#)
        .bind(&id).fetch_all(&state.db).await?;
    Ok(Json(json!({
        "members": members.into_iter().map(|m| m.0).collect::<Vec<_>>(),
        "timerSec": timer(&state.db, &id).await?,
        "timerOptions": timer_options(),
    })))
}

#[derive(Deserialize)]
pub struct TimerIn { sec: i32 }

/// POST /e2ee/channels/{id}/timer: any member sets the disappearing-messages timer; the chat shows a notice.
pub async fn set_timer(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Json(b): Json<TimerIn>) -> ApiResult<Value> {
    crate::chat::guard(&state).await?;
    let db = &state.db;
    let ch = can_access(db, &me, &id).await?.ok_or_else(|| ApiError::not_found("Channel not found"))?;
    if !ch.member { return Err(ApiError::bad("Open this chat first.")); }
    if !timer_options().contains(&b.sec) { return Err(ApiError::bad("Pick one of the timer options.")); }
    if timer(db, &id).await? == b.sec { return Ok(Json(json!({ "timerSec": b.sec }))); }
    let now = util::now();
    sqlx::query(r#"insert into "ChannelE2ee" ("channelId", "timerSec", "updatedAt", "updatedById") values ($1, $2, $3, $4)
        on conflict ("channelId") do update set "timerSec" = $2, "updatedAt" = $3, "updatedById" = $4"#)
        .bind(&id).bind(b.sec).bind(now).bind(&me.id).execute(db).await?;
    sqlx::query(r#"insert into "ChatNotice" (id, "channelId", kind, "userId", "userName", "timerSec", "createdAt") values ($1, $2, 'TIMER', $3, $4, $5, $6)"#)
        .bind(util::new_id()).bind(&id).bind(&me.id).bind(&me.name).bind(b.sec).bind(now).execute(db).await?;
    bump(&id);
    Ok(Json(json!({ "timerSec": b.sec })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptsIn {
    channel_id: String,
    #[serde(default)]
    delivered: Vec<String>,
    #[serde(default)]
    read: Vec<String>,
}

/// POST /e2ee/receipts: this person's browser got (delivered) or showed (read) these messages. The senders' tabs
/// get the new tick state at once (live event "e2ee:receipt").
pub async fn receipts(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<ReceiptsIn>) -> ApiResult<Value> {
    let db = &state.db;
    if util::hit(&format!("e2ee:rcpt:{}", me.id), 240, 60).is_err() { return Ok(Json(json!({ "ok": false }))); }
    can_access(db, &me, &b.channel_id).await?.filter(|c| c.member).ok_or_else(|| ApiError::not_found("Channel not found"))?;
    let clean = |v: Vec<String>| -> Vec<String> { v.into_iter().filter(|x| valid_id(x)).take(500).collect() };
    let (delivered, read) = (clean(b.delivered), clean(b.read));
    let now = util::now();
    let mut all: Vec<String> = delivered.clone();
    all.extend(read.iter().cloned());
    all.sort();
    all.dedup();
    // Only other people's messages in this chat.
    let ok: Vec<(String,)> = sqlx::query_as(r#"select id from "Message" where id = any($1) and "channelId" = $2 and "authorId" <> $3"#)
        .bind(&all).bind(&b.channel_id).bind(&me.id).fetch_all(db).await?;
    let ok: Vec<String> = ok.into_iter().map(|r| r.0).collect();
    if ok.is_empty() { return Ok(Json(json!({ "ok": true }))); }
    let read_ok: Vec<String> = ok.iter().filter(|x| read.contains(x)).cloned().collect();
    let before: HashMap<String, &'static str> = statuses(db, &ok).await?.into_iter().map(|(id, _, _, s)| (id, s)).collect();
    sqlx::query(r#"insert into "MessageReceipt" ("messageId", "userId", "deliveredAt") select x, $2, $3 from unnest($1::text[]) x
        on conflict ("messageId", "userId") do update set "deliveredAt" = coalesce("MessageReceipt"."deliveredAt", $3)"#)
        .bind(&ok).bind(&me.id).bind(now).execute(db).await?;
    if !read_ok.is_empty() {
        sqlx::query(r#"update "MessageReceipt" set "readAt" = coalesce("readAt", $3) where "messageId" = any($1) and "userId" = $2"#)
            .bind(&read_ok).bind(&me.id).bind(now).execute(db).await?;
    }
    for (id, author, channel, st) in statuses(db, &ok).await? {
        if before.get(&id) != Some(&st) {
            crate::live_hub::to_user(&author, "e2ee:receipt", json!({ "channelId": channel, "messageId": id, "receipt": st }));
        }
    }
    Ok(Json(json!({ "ok": true })))
}

/// (message, author, channel, receipt) for encrypted messages.
async fn statuses(db: &sqlx::PgPool, ids: &[String]) -> Result<Vec<(String, String, String, &'static str)>, ApiError> {
    let rows: Vec<CipherRow> = sqlx::query_as(CIPHER_SQL).bind(ids).fetch_all(db).await?;
    let meta: Vec<(String, String, String)> = sqlx::query_as(r#"select id, "authorId", "channelId" from "Message" where id = any($1)"#).bind(ids).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| meta.iter().find(|m| m.0 == r.0).map(|m| (r.0.clone(), m.1.clone(), m.2.clone(), status(r.6, r.7, r.8))))
        .collect())
}

// ───────────── Disappearing messages ─────────────

/// Deletes expired encrypted messages (and their files and replies) and reloads the chats they were in.
pub async fn sweep(db: &sqlx::PgPool) -> Result<usize, ApiError> {
    let gone: Vec<(String, String)> = sqlx::query_as(
        r#"select m.id, m."channelId" from "E2eeMessage" e join "Message" m on m.id = e."messageId" where e."expiresAt" <= $1 limit 500"#,
    )
    .bind(util::now()).fetch_all(db).await?;
    if gone.is_empty() { return Ok(0); }
    let ids: Vec<String> = gone.iter().map(|g| g.0.clone()).collect();
    let keys: Vec<(String,)> = sqlx::query_as(
        r#"delete from "Attachment" where "messageId" in (select id from "Message" where id = any($1) or "parentId" = any($1)) returning "storageKey""#,
    )
    .bind(&ids).fetch_all(db).await?;
    crate::chat_files::remove_bytes(keys.into_iter().map(|k| k.0));
    sqlx::query(r#"delete from "Message" where id = any($1)"#).bind(&ids).execute(db).await?;
    let mut chans: Vec<String> = gone.into_iter().map(|g| g.1).collect();
    chans.sort();
    chans.dedup();
    for c in &chans { bump(c); }
    Ok(ids.len())
}

/// The background job: every 5 seconds (one indexed query when nothing expired).
pub fn start(db: sqlx::PgPool) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if let Err(e) = sweep(&db).await { eprintln!("[e2ee] expiry sweep failed: {}", e.1); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_need_everyone() {
        assert_eq!(status(0, 0, 0), "sent");
        assert_eq!(status(2, 1, 0), "sent");
        assert_eq!(status(2, 2, 1), "delivered");
        assert_eq!(status(2, 2, 2), "read");
    }

    #[test]
    fn shapes() {
        assert!(b64ok("AbC+/=_-9", 20) && !b64ok("", 5) && !b64ok("a b", 5) && !b64ok("abcdef", 3));
        assert!(valid_device("ABCDEFGHIJ") && !valid_device("abc") && !valid_device("ABCDEF-GHI"));
        assert!(timer_options().contains(&300) && timer_options().contains(&0));
        let m = lift(json!({ "id": "m1", "e2ee": { "expiresAt": "2026-01-01T00:00:00.000Z", "receipt": "read" } }));
        assert_eq!(m["receipt"], "read");
        assert_eq!(m["expiresAt"], "2026-01-01T00:00:00.000Z");
        assert_eq!(lift(json!({ "id": "m2", "e2ee": null }))["receipt"], Value::Null);
    }
}
