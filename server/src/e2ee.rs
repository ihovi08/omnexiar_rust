//! End-to-end encryption, the key server (Matrix-style, for the vodozemac Olm/Megolm code in the browser).
//! Stores only public keys: each person's identity key (Ed25519), each browser's device keys (Curve25519 + Ed25519,
//! signed by the identity key), one-time and fallback keys (signed by the device); queues Olm-encrypted to-device
//! messages (room keys) until the device fetches them; and keeps the passphrase-encrypted key backup, which the
//! server can't open. Clients verify every signature themselves, so this server never has to be trusted with keys.
use crate::auth::Me;
use crate::chat::ChatMe;
use crate::e2ee_chat::{b64ok, timer_options, valid_device};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};

fn too_fast() -> ApiError { ApiError(StatusCode::TOO_MANY_REQUESTS, "Slow down a little.".into()) }

/// The device must be this person's own, and still active.
async fn own_device(db: &sqlx::PgPool, me: &Me, device: &str) -> Result<(), ApiError> {
    let ok: bool = sqlx::query_scalar(r#"select exists(select 1 from "E2eeDevice" where id = $1 and "userId" = $2 and "deletedAt" is null)"#)
        .bind(device).bind(&me.id).fetch_one(db).await?;
    if ok { Ok(()) } else { Err(ApiError(StatusCode::GONE, "This browser's encryption keys were replaced. Restore them with your passphrase.".into())) }
}

type DevRow = (String, String, String, String, String, NaiveDateTime, NaiveDateTime);

/// GET /e2ee/me: my identity key, my devices, whether a key backup exists, and the timer choices.
pub async fn me(State(state): State<Shared>, ChatMe(me): ChatMe) -> ApiResult<Value> {
    let db = &state.db;
    let identity: Option<(String,)> = sqlx::query_as(r#"select "ed25519" from "E2eeIdentity" where "userId" = $1"#).bind(&me.id).fetch_optional(db).await?;
    let devices: Vec<DevRow> = sqlx::query_as(
        r#"select id, "curve25519", "ed25519", signature, name, "createdAt", "lastSeenAt" from "E2eeDevice" where "userId" = $1 and "deletedAt" is null order by "createdAt""#,
    )
    .bind(&me.id).fetch_all(db).await?;
    let backup: Option<(i32, NaiveDateTime)> = sqlx::query_as(r#"select version, "updatedAt" from "E2eeBackup" where "userId" = $1"#).bind(&me.id).fetch_optional(db).await?;
    Ok(Json(json!({
        "userId": me.id,
        "identity": identity.map(|i| i.0),
        "devices": devices.iter().map(|d| json!({ "id": d.0, "curve25519": d.1, "ed25519": d.2, "name": d.4, "createdAt": crate::chat::iso(d.5), "lastSeenAt": crate::chat::iso(d.6) })).collect::<Vec<_>>(),
        "backup": backup.map(|b| json!({ "version": b.0, "updatedAt": crate::chat::iso(b.1) })),
        "timerOptions": timer_options(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityIn {
    ed25519: String,
    /// Start over with a new identity (the passphrase was lost): old devices and the old backup are dropped.
    #[serde(default)]
    reset: bool,
}

/// POST /e2ee/identity: set my identity key once; replacing it needs `reset` (shows "keys changed" in my chats).
pub async fn identity(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<IdentityIn>) -> ApiResult<Value> {
    let db = &state.db;
    if !b64ok(&b.ed25519, 64) { return Err(ApiError::bad("That key isn't valid.")); }
    let have: Option<(String,)> = sqlx::query_as(r#"select "ed25519" from "E2eeIdentity" where "userId" = $1"#).bind(&me.id).fetch_optional(db).await?;
    match have {
        None => {
            sqlx::query(r#"insert into "E2eeIdentity" ("userId", "ed25519") values ($1, $2) on conflict do nothing"#).bind(&me.id).bind(&b.ed25519).execute(db).await?;
        }
        Some((k,)) if k == b.ed25519 => {}
        Some(_) if !b.reset => return Err(ApiError(StatusCode::CONFLICT, "You already have encryption keys. Restore them with your passphrase.".into())),
        Some(_) => {
            let now = util::now();
            let mut tx = db.begin().await?;
            sqlx::query(r#"update "E2eeIdentity" set "ed25519" = $2, "updatedAt" = $3 where "userId" = $1"#).bind(&me.id).bind(&b.ed25519).bind(now).execute(&mut *tx).await?;
            sqlx::query(r#"delete from "E2eeOneTimeKey" where "deviceId" in (select id from "E2eeDevice" where "userId" = $1)"#).bind(&me.id).execute(&mut *tx).await?;
            sqlx::query(r#"update "E2eeDevice" set "deletedAt" = $2 where "userId" = $1 and "deletedAt" is null"#).bind(&me.id).bind(now).execute(&mut *tx).await?;
            sqlx::query(r#"delete from "E2eeBackup" where "userId" = $1"#).bind(&me.id).execute(&mut *tx).await?;
            tx.commit().await?;
            crate::e2ee_chat::key_change_notices(db, &me.id).await?;
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DeviceIn {
    id: String,
    curve25519: String,
    ed25519: String,
    signature: String,
    #[serde(default)]
    name: String,
}

/// POST /e2ee/devices: this browser as a new device. Anyone else in my chats sees "keys changed" unless it's my first.
pub async fn add_device(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<DeviceIn>) -> ApiResult<Value> {
    let db = &state.db;
    if util::hit(&format!("e2ee:dev:{}", me.id), 20, 3600).is_err() { return Err(too_fast()); }
    if !valid_device(&b.id) || !b64ok(&b.curve25519, 64) || !b64ok(&b.ed25519, 64) || !b64ok(&b.signature, 128) { return Err(ApiError::bad("Those keys aren't valid.")); }
    let has_identity: bool = sqlx::query_scalar(r#"select exists(select 1 from "E2eeIdentity" where "userId" = $1)"#).bind(&me.id).fetch_one(db).await?;
    if !has_identity { return Err(ApiError::bad("Set up your encryption keys first.")); }
    let taken: Option<(String,)> = sqlx::query_as(r#"select "userId" from "E2eeDevice" where id = $1"#).bind(&b.id).fetch_optional(db).await?;
    if taken.is_some() { return Err(ApiError(StatusCode::CONFLICT, "That device id is taken. Try again.".into())); }
    // Active devices only: after "start over" the reset already told everyone, so the new device doesn't again.
    let (before,): (i64,) = sqlx::query_as(r#"select count(*) from "E2eeDevice" where "userId" = $1 and "deletedAt" is null"#).bind(&me.id).fetch_one(db).await?;
    let name: String = b.name.chars().take(80).collect();
    sqlx::query(r#"insert into "E2eeDevice" (id, "userId", "curve25519", "ed25519", signature, name, "createdAt", "lastSeenAt") values ($1, $2, $3, $4, $5, $6, $7, $7)"#)
        .bind(&b.id).bind(&me.id).bind(&b.curve25519).bind(&b.ed25519).bind(&b.signature).bind(&name).bind(util::now())
        .execute(db).await?;
    if before > 0 { crate::e2ee_chat::key_change_notices(db, &me.id).await?; }
    Ok(Json(json!({ "ok": true, "id": b.id })))
}

/// POST /e2ee/devices/{id}/delete: forget one of my devices (signing out of encryption there).
pub async fn delete_device(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    sqlx::query(r#"delete from "E2eeOneTimeKey" where "deviceId" = $1 and "deviceId" in (select id from "E2eeDevice" where "userId" = $2)"#).bind(&id).bind(&me.id).execute(db).await?;
    let r = sqlx::query(r#"update "E2eeDevice" set "deletedAt" = $3 where id = $1 and "userId" = $2 and "deletedAt" is null"#).bind(&id).bind(&me.id).bind(util::now()).execute(db).await?;
    if r.rows_affected() == 0 { return Err(ApiError::not_found("Device not found")); }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyIn { key_id: String, key: String, signature: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeysIn {
    #[serde(default)]
    one_time_keys: Vec<KeyIn>,
    fallback: Option<KeyIn>,
}

fn key_ok(k: &KeyIn) -> bool { b64ok(&k.key_id, 32) && b64ok(&k.key, 64) && b64ok(&k.signature, 128) }

async fn otk_count(db: &sqlx::PgPool, device: &str) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(r#"select count(*) from "E2eeOneTimeKey" where "deviceId" = $1 and not fallback"#).bind(device).fetch_one(db).await?)
}

/// POST /e2ee/devices/{id}/keys: publish one-time keys and (replace) the fallback key. Answers how many are left.
pub async fn upload_keys(State(state): State<Shared>, ChatMe(me): ChatMe, Path(id): Path<String>, Json(b): Json<KeysIn>) -> ApiResult<Value> {
    let db = &state.db;
    own_device(db, &me, &id).await?;
    if b.one_time_keys.len() > 100 || !b.one_time_keys.iter().all(key_ok) || b.fallback.as_ref().is_some_and(|f| !key_ok(f)) { return Err(ApiError::bad("Those keys aren't valid.")); }
    let mut tx = db.begin().await?;
    for k in &b.one_time_keys {
        sqlx::query(r#"insert into "E2eeOneTimeKey" ("deviceId", "keyId", key, signature, fallback) values ($1, $2, $3, $4, false) on conflict do nothing"#)
            .bind(&id).bind(&k.key_id).bind(&k.key).bind(&k.signature).execute(&mut *tx).await?;
    }
    if let Some(f) = &b.fallback {
        sqlx::query(r#"delete from "E2eeOneTimeKey" where "deviceId" = $1 and fallback"#).bind(&id).execute(&mut *tx).await?;
        sqlx::query(r#"insert into "E2eeOneTimeKey" ("deviceId", "keyId", key, signature, fallback) values ($1, $2, $3, $4, true) on conflict ("deviceId", "keyId") do update set key = $3, signature = $4, fallback = true"#)
            .bind(&id).bind(&f.key_id).bind(&f.key).bind(&f.signature).execute(&mut *tx).await?;
    }
    sqlx::query(r#"update "E2eeDevice" set "lastSeenAt" = $2 where id = $1"#).bind(&id).bind(util::now()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "count": otk_count(db, &id).await? })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryIn { user_ids: Vec<String> }

/// May `me` see this person's keys? Staff: any active person. Clients: people they share a chat with.
async fn may_see(db: &sqlx::PgPool, me: &Me, ids: &[String]) -> Result<Vec<String>, ApiError> {
    let rows: Vec<(String,)> = if me.role == "CLIENT" {
        sqlx::query_as(
            r#"select distinct m2."userId" from "ChannelMember" m1 join "ChannelMember" m2 on m2."channelId" = m1."channelId"
               where m1."userId" = $1 and m2."userId" = any($2)"#,
        )
        .bind(&me.id).bind(ids).fetch_all(db).await?
    } else {
        sqlx::query_as(r#"select id from "User" where id = any($1) and active"#).bind(ids).fetch_all(db).await?
    };
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// POST /e2ee/query: identity keys and active devices of these people (to encrypt room keys for them).
pub async fn query(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<QueryIn>) -> ApiResult<Value> {
    let db = &state.db;
    let ids: Vec<String> = b.user_ids.into_iter().filter(|i| crate::chat::valid_id(i)).take(500).collect();
    let ok = may_see(db, &me, &ids).await?;
    let idents: Vec<(String, String)> = sqlx::query_as(r#"select "userId", "ed25519" from "E2eeIdentity" where "userId" = any($1)"#).bind(&ok).fetch_all(db).await?;
    let devs: Vec<(String, String, String, String, String)> = sqlx::query_as(
        r#"select "userId", id, "curve25519", "ed25519", signature from "E2eeDevice" where "userId" = any($1) and "deletedAt" is null order by "createdAt""#,
    )
    .bind(&ok).fetch_all(db).await?;
    let mut users = serde_json::Map::new();
    for uid in &ok {
        let identity = idents.iter().find(|i| &i.0 == uid).map(|i| i.1.clone());
        let devices: Vec<Value> = devs.iter().filter(|d| &d.0 == uid).map(|d| json!({ "id": d.1, "curve25519": d.2, "ed25519": d.3, "signature": d.4 })).collect();
        users.insert(uid.clone(), json!({ "identity": identity, "devices": devices }));
    }
    Ok(Json(json!({ "users": users })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimIn { device_ids: Vec<String> }

/// POST /e2ee/claim: one one-time key per device (used up), or its fallback key when none are left.
pub async fn claim(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<ClaimIn>) -> ApiResult<Value> {
    let db = &state.db;
    if util::hit(&format!("e2ee:claim:{}", me.id), 120, 60).is_err() { return Err(too_fast()); }
    let mut out = serde_json::Map::new();
    for d in b.device_ids.iter().filter(|d| valid_device(d)).take(200) {
        let owner: Option<(String,)> = sqlx::query_as(r#"select "userId" from "E2eeDevice" where id = $1 and "deletedAt" is null"#).bind(d).fetch_optional(db).await?;
        let Some((owner,)) = owner else { continue };
        if may_see(db, &me, std::slice::from_ref(&owner)).await?.is_empty() { continue; }
        let otk: Option<(String, String, String)> = sqlx::query_as(
            r#"delete from "E2eeOneTimeKey" where ("deviceId", "keyId") = (select "deviceId", "keyId" from "E2eeOneTimeKey" where "deviceId" = $1 and not fallback
               order by "createdAt", "keyId" limit 1 for update skip locked) returning "keyId", key, signature"#,
        )
        .bind(d).fetch_optional(db).await?;
        let (k, fallback) = match otk {
            Some(k) => (Some(k), false),
            None => (sqlx::query_as(r#"select "keyId", key, signature from "E2eeOneTimeKey" where "deviceId" = $1 and fallback limit 1"#).bind(d).fetch_optional(db).await?, true),
        };
        if let Some((key_id, key, signature)) = k {
            out.insert(d.clone(), json!({ "keyId": key_id, "key": key, "signature": signature, "fallback": fallback }));
        }
    }
    Ok(Json(Value::Object(out)))
}

#[derive(Deserialize)]
pub struct ToDeviceMsg { device: String, content: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToDeviceIn { from_device: String, messages: Vec<ToDeviceMsg> }

/// POST /e2ee/to-device: queue Olm-encrypted messages for devices and wake their tabs ("e2ee:todevice").
pub async fn send_to_device(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<ToDeviceIn>) -> ApiResult<Value> {
    let db = &state.db;
    if util::hit(&format!("e2ee:send:{}", me.id), 300, 60).is_err() { return Err(too_fast()); }
    own_device(db, &me, &b.from_device).await?;
    if b.messages.len() > 500 || b.messages.iter().any(|m| !valid_device(&m.device) || m.content.len() > 65_536) { return Err(ApiError::bad("Those messages aren't valid.")); }
    let targets: Vec<String> = b.messages.iter().map(|m| m.device.clone()).collect();
    let owners: Vec<(String, String)> = sqlx::query_as(r#"select id, "userId" from "E2eeDevice" where id = any($1) and "deletedAt" is null"#).bind(&targets).fetch_all(db).await?;
    let owner_ids: Vec<String> = owners.iter().map(|o| o.1.clone()).collect();
    let allowed = may_see(db, &me, &owner_ids).await?;
    let mut tx = db.begin().await?;
    let mut wake: Vec<String> = vec![];
    for m in &b.messages {
        let Some((_, uid)) = owners.iter().find(|o| o.0 == m.device) else { continue };
        if !allowed.contains(uid) && uid != &me.id { continue; }
        sqlx::query(r#"insert into "E2eeToDevice" ("deviceId", "senderId", "senderDevice", content, "createdAt") values ($1, $2, $3, $4, $5)"#)
            .bind(&m.device).bind(&me.id).bind(&b.from_device).bind(&m.content).bind(util::now()).execute(&mut *tx).await?;
        if !wake.contains(uid) { wake.push(uid.clone()); }
    }
    tx.commit().await?;
    for uid in &wake { crate::live_hub::to_user(uid, "e2ee:todevice", json!({})); }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct InboxQ { device: String }

/// GET /e2ee/to-device?device=…: what is queued for my device (oldest first), and how many one-time keys are left.
pub async fn inbox(State(state): State<Shared>, ChatMe(me): ChatMe, Query(q): Query<InboxQ>) -> ApiResult<Value> {
    let db = &state.db;
    own_device(db, &me, &q.device).await?;
    let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
        r#"select id, "senderId", "senderDevice", content from "E2eeToDevice" where "deviceId" = $1 order by id limit 200"#,
    )
    .bind(&q.device).fetch_all(db).await?;
    sqlx::query(r#"update "E2eeDevice" set "lastSeenAt" = $2 where id = $1"#).bind(&q.device).bind(util::now()).execute(db).await?;
    Ok(Json(json!({
        "messages": rows.iter().map(|r| json!({ "id": r.0, "sender": r.1, "senderDevice": r.2, "content": r.3 })).collect::<Vec<_>>(),
        "otkCount": otk_count(db, &q.device).await?,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AckIn { device: String, up_to: i64 }

/// POST /e2ee/to-device/ack: the device has these (they are deleted).
pub async fn ack(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<AckIn>) -> ApiResult<Value> {
    own_device(&state.db, &me, &b.device).await?;
    sqlx::query(r#"delete from "E2eeToDevice" where "deviceId" = $1 and id <= $2"#).bind(&b.device).bind(b.up_to).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

/// GET /e2ee/backup: my encrypted key backup (only the browser can open it, with the passphrase).
pub async fn get_backup(State(state): State<Shared>, ChatMe(me): ChatMe) -> ApiResult<Value> {
    let row: Option<(i32, String, NaiveDateTime)> = sqlx::query_as(r#"select version, data, "updatedAt" from "E2eeBackup" where "userId" = $1"#).bind(&me.id).fetch_optional(&state.db).await?;
    let (version, data, at) = row.ok_or_else(|| ApiError::not_found("No key backup yet"))?;
    Ok(Json(json!({ "version": version, "data": data, "updatedAt": crate::chat::iso(at) })))
}

#[derive(Deserialize)]
pub struct BackupIn { data: String }

/// POST /e2ee/backup: replace my encrypted key backup (JSON with base64 fields; the server only checks its size).
pub async fn put_backup(State(state): State<Shared>, ChatMe(me): ChatMe, Json(b): Json<BackupIn>) -> ApiResult<Value> {
    if util::hit(&format!("e2ee:backup:{}", me.id), 120, 600).is_err() { return Err(too_fast()); }
    if b.data.is_empty() || b.data.len() > 15 * 1024 * 1024 { return Err(ApiError::bad("That backup is too large.")); }
    let parsed: Value = serde_json::from_str(&b.data).map_err(|_| ApiError::bad("That backup isn't valid."))?;
    if parsed["ct"].as_str().is_none() || parsed["salt"].as_str().is_none() { return Err(ApiError::bad("That backup isn't valid.")); }
    let has_identity: bool = sqlx::query_scalar(r#"select exists(select 1 from "E2eeIdentity" where "userId" = $1)"#).bind(&me.id).fetch_one(&state.db).await?;
    if !has_identity { return Err(ApiError::bad("Set up your encryption keys first.")); }
    let (version,): (i32,) = sqlx::query_as(
        r#"insert into "E2eeBackup" ("userId", version, data, "updatedAt") values ($1, 1, $2, $3)
           on conflict ("userId") do update set version = "E2eeBackup".version + 1, data = $2, "updatedAt" = $3 returning version"#,
    )
    .bind(&me.id).bind(&b.data).bind(util::now()).fetch_one(&state.db).await?;
    Ok(Json(json!({ "version": version })))
}
