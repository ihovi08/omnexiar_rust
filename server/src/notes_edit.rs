//! Notes, part 2: editing a page (src/lib/actions/notes.ts savePage, setPageProps, linkTask, comments, sharing,
//! history, pickerSearch, resolveEmbeds). A child of notes.rs so it shares the access model.
//! Not ported: live presence, "is typing" and instant updates from other people (the Rust build has no socket
//! server yet). Saving still compares versions, so two people editing at once get the conflict bar, never a
//! silent overwrite.
use super::*;
use crate::shared::{notify, Notify};

const VERSION_GAP_SECS: i64 = 10 * 60;

/// "@[Name](u:id)" and "#[Title](t:id)" ids in text (mentionedIds, taskIds).
fn token_ids(s: &str, mark: char, kind: char) -> Vec<String> {
    let mut out = vec![];
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == mark && chars[i + 1] == '[' {
            if let Some(close) = chars[i + 2..].iter().position(|c| *c == ']').map(|p| p + i + 2) {
                if close - i - 2 >= 1 && close - i - 2 <= 120 && chars.get(close + 1) == Some(&'(') && chars.get(close + 2) == Some(&kind) && chars.get(close + 3) == Some(&':') {
                    let rest: String = chars[close + 4..].iter().take_while(|c| **c != ')').collect();
                    let end = close + 4 + rest.chars().count();
                    if chars.get(end) == Some(&')') && valid_id(&rest) { out.push(rest); i = end + 1; continue; }
                }
            }
        }
        i += 1;
    }
    out
}
fn ids_in(blocks: &[Value], mark: char, kind: char) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for b in blocks {
        if mark == '#' && b["type"] == "task" { if let Some(r) = b["ref"].as_str() { out.push(r.into()); } }
        for k in ["text", "body"] { if let Some(s) = b[k].as_str() { out.extend(token_ids(s, mark, kind)); } }
    }
    let mut seen = HashSet::new();
    out.retain(|x| seen.insert(x.clone()));
    out
}

/// Every field of a block checked like BlockSchema; anything else is refused rather than stored.
fn check_blocks(v: &Value) -> Result<Vec<Value>, ApiError> {
    let Some(list) = v.as_array() else { return Err(ApiError::bad("The page content isn’t valid")) };
    if list.len() > MAX_BLOCKS { return Err(ApiError::bad("This page is too long")); }
    let bad = || ApiError::bad("The page content isn’t valid");
    let str_max = |b: &Value, k: &str, n: usize| b[k].is_null() || b[k].as_str().is_some_and(|s| s.chars().count() <= n);
    let mut out = vec![];
    for b in list {
        let Some(o) = b.as_object() else { return Err(bad()) };
        let id_ok = b["id"].as_str().is_some_and(|id| (4..=40).contains(&id.len()) && valid_id(id));
        let t_ok = b["type"].as_str().is_some_and(|t| BLOCK_TYPES.contains(&t));
        let rows_ok = b["rows"].is_null() || b["rows"].as_array().is_some_and(|r| r.len() <= 60 && r.iter().all(|row| row.as_array().is_some_and(|c| c.len() <= 12 && c.iter().all(|x| x.as_str().is_some_and(|s| s.chars().count() <= 500)))));
        let bool_ok = ["checked", "open"].iter().all(|k| b[*k].is_null() || b[*k].is_boolean());
        if !(id_ok && t_ok && rows_ok && bool_ok && str_max(b, "text", MAX_TEXT) && str_max(b, "body", MAX_TEXT) && str_max(b, "emoji", 16) && str_max(b, "lang", 24) && str_max(b, "ref", 40)) {
            return Err(bad());
        }
        // Keep only the known keys.
        let mut keep = serde_json::Map::new();
        for k in ["id", "type", "text", "checked", "emoji", "lang", "body", "open", "rows", "ref"] { if let Some(x) = o.get(k) { if !x.is_null() { keep.insert(k.into(), x.clone()); } } }
        out.push(Value::Object(keep));
    }
    Ok(out)
}

// ───────────── Page data for the editor ─────────────

/// Comment threads on a page (commentThreads): roots with their replies, oldest first.
pub(super) async fn threads(db: &sqlx::PgPool, page_id: &str) -> Result<Vec<Value>, ApiError> {
    type Row = (String, String, Option<String>, String, String, Option<String>, Option<NaiveDateTime>, NaiveDateTime);
    let rows: Vec<Row> = sqlx::query_as(
        r#"select id, "blockId", quote, body, "authorId", "parentId", "resolvedAt", "createdAt" from "NoteComment" where "pageId" = $1 order by "createdAt" asc, id asc"#)
        .bind(page_id).fetch_all(db).await?;
    let ids: Vec<String> = rows.iter().map(|r| r.4.clone()).collect();
    let people: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1)"#).bind(&ids).fetch_all(db).await?;
    let person = |id: &str| json!({ "id": id, "name": people.iter().find(|p| p.0 == id).map(|p| p.1.clone()).unwrap_or_else(|| "Former teammate".into()) });
    let msg = |r: &Row| json!({ "id": r.0, "body": r.3, "at": iso(r.7), "author": person(&r.4) });
    Ok(rows.iter().filter(|r| r.5.is_none()).map(|t| {
        let mut messages = vec![msg(t)];
        messages.extend(rows.iter().filter(|x| x.5.as_deref() == Some(t.0.as_str())).map(msg));
        json!({ "id": t.0, "blockId": t.1, "quote": t.2, "resolved": t.6.is_some(), "messages": messages })
    }).collect())
}

/// The Share popover's data (loadPage → share).
pub(super) async fn share_info(db: &sqlx::PgPool, v: &V, r: &Resolved, client_shared: bool, client: Option<String>) -> Result<Value, ApiError> {
    let members: Vec<(String, String, String, Option<String>, String)> = sqlx::query_as(
        r#"select u.id, u.name, u.email, u.title, m.level from "NotePageMember" m join "User" u on u.id = m."userId" where m."pageId" = $1 order by m."addedAt" asc"#)
        .bind(&r.page.id).fetch_all(db).await?;
    let me: (String, String) = sqlx::query_as(r#"select name, email from "User" where id = $1"#).bind(&v.id).fetch_one(db).await?;
    let (space_members,): (i64,) = sqlx::query_as(r#"select count(*) from "NoteSpaceMember" where "spaceId" = $1"#).bind(&r.space.id).fetch_one(db).await?;
    let general = match r.space.access.as_str() { "EDIT" => "EDIT", "VIEW" => "VIEW", _ => "NONE" };
    Ok(json!({
        "isPrivate": r.space.is_private, "access": r.page.access, "clientShared": client_shared, "client": client,
        "space": { "id": r.space.id, "name": r.space.name, "icon": r.space.icon, "members": space_members, "general": general },
        "ownerId": r.page.owner_id,
        "me": { "id": v.id, "name": me.0, "email": me.1, "level": lv_name(r.level) },
        "members": members.into_iter().filter(|m| m.0 != v.id).map(|(id, name, email, title, level)| json!({ "id": id, "name": name, "email": email, "title": title, "level": level })).collect::<Vec<_>>(),
    }))
}

pub async fn content(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let r = require_page(&state.db, &v, &id, VIEW, false).await?;
    let (title, icon, content, version, updated_at, by): (String, String, String, i32, NaiveDateTime, String) = sqlx::query_as(
        r#"select p.title, p.icon, p.content, p.version, p."updatedAt", coalesce(u.name, 'Someone') from "NotePage" p left join "User" u on u.id = p."updatedById" where p.id = $1"#)
        .bind(&r.page.id).fetch_one(&state.db).await?;
    Ok(Json(json!({ "title": title, "icon": icon, "blocks": parse_blocks(&content), "version": version, "updatedAt": iso(updated_at), "byName": by })))
}

// ───────────── Save ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBody { base_version: i32, title: String, icon: String, blocks: Value, #[serde(default)] force: bool }

/// Autosave (savePage): last write wins only when the client saw the latest version; otherwise a conflict.
pub async fn save(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<SaveBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    if b.title.chars().count() > 200 { return Err(ApiError::bad("Titles can be up to 200 characters")); }
    let icon = b.icon.trim().to_string();
    if icon.is_empty() || icon.chars().count() > 16 { return Err(ApiError::bad("Pick an icon")); }
    let blocks = check_blocks(&b.blocks)?;
    let r = require_page(db, &v, &id, EDIT, false).await?;
    let (cur_version, cur_content, cur_title, cur_icon, by): (i32, String, String, String, String) = sqlx::query_as(
        r#"select p.version, p.content, p.title, p.icon, coalesce(u.name, 'Someone') from "NotePage" p left join "User" u on u.id = p."updatedById" where p.id = $1"#)
        .bind(&r.page.id).fetch_one(db).await?;
    if cur_version != b.base_version && !b.force {
        return Ok(Json(json!({ "conflict": { "version": cur_version, "title": cur_title, "icon": cur_icon, "blocks": parse_blocks(&cur_content), "byName": by } })));
    }
    let content = serde_json::to_string(&blocks).unwrap_or_else(|_| "[]".into());
    let next = cur_version + 1;
    let now = util::now();
    // Compare-and-set on the version: only bump when nobody saved in between.
    let upd = sqlx::query(r#"update "NotePage" set title = $2, icon = $3, content = $4, "plainText" = $5, version = $6, "updatedById" = $7, "updatedAt" = $8 where id = $1 and version = $9"#)
        .bind(&r.page.id).bind(&b.title).bind(&icon).bind(&content).bind(blocks_to_plain(&blocks)).bind(next).bind(&v.id).bind(now).bind(cur_version)
        .execute(db).await?;
    if upd.rows_affected() == 0 { return Ok(Json(json!({ "conflict": null, "retry": true }))); }

    // History: a new snapshot when someone else edited last or the last one is over 10 minutes old.
    let last: Option<(String, String, NaiveDateTime)> = sqlx::query_as(r#"select id, "editedById", "createdAt" from "NotePageVersion" where "pageId" = $1 order by version desc limit 1"#)
        .bind(&r.page.id).fetch_optional(db).await?;
    match last {
        Some((sid, by, at)) if by == v.id && (now - at).num_seconds() <= VERSION_GAP_SECS => {
            sqlx::query(r#"update "NotePageVersion" set version = $2, title = $3, icon = $4, content = $5, "createdAt" = $6 where id = $1"#)
                .bind(&sid).bind(next).bind(&b.title).bind(&icon).bind(&content).bind(now).execute(db).await?;
        }
        _ => {
            sqlx::query(r#"insert into "NotePageVersion" (id, "pageId", version, title, icon, content, "editedById", "createdAt") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
                .bind(util::new_id()).bind(&r.page.id).bind(next).bind(&b.title).bind(&icon).bind(&content).bind(&v.id).bind(now).execute(db).await?;
        }
    }

    // Linked tasks follow #mentions and task blocks; manual links that were never in the content stay.
    let old_blocks = parse_blocks(&cur_content);
    let ids: Vec<String> = ids_in(&blocks, '#', 't').into_iter().take(100).collect();
    let real: Vec<(String,)> = sqlx::query_as(r#"select id from "Task" where id = any($1)"#).bind(&ids).fetch_all(db).await?;
    let before: Vec<(String,)> = sqlx::query_as(r#"select "taskId" from "NotePageTask" where "pageId" = $1"#).bind(&r.page.id).fetch_all(db).await?;
    let embedded = ids_in(&old_blocks, '#', 't');
    for (t,) in &real {
        if !before.iter().any(|x| &x.0 == t) {
            sqlx::query(r#"insert into "NotePageTask" ("pageId", "taskId") values ($1, $2) on conflict do nothing"#).bind(&r.page.id).bind(t).execute(db).await?;
        }
    }
    let remove: Vec<String> = before.into_iter().map(|x| x.0).filter(|t| embedded.contains(t) && !ids.contains(t)).collect();
    if !remove.is_empty() { sqlx::query(r#"delete from "NotePageTask" where "pageId" = $1 and "taskId" = any($2)"#).bind(&r.page.id).bind(&remove).execute(db).await?; }

    // New @mentions → inbox, only for people who can read the page.
    let prev = ids_in(&old_blocks, '@', 'u');
    let fresh: Vec<String> = ids_in(&blocks, '@', 'u').into_iter().filter(|id| !prev.contains(id) && *id != v.id).take(20).collect();
    if !fresh.is_empty() {
        let people: Vec<(String, String)> = sqlx::query_as(r#"select id, role from "User" where id = any($1) and active"#).bind(&fresh).fetch_all(db).await?;
        let mut allowed = vec![];
        for (id, role) in people { if page_level(&V { id: id.clone(), role }, &r.space, &r.chain) > NONE { allowed.push(Some(id)); } }
        let title = if b.title.is_empty() { "Untitled" } else { &b.title };
        notify(db, &allowed, Notify { kind: "mention", title: format!("{} mentioned you in “{title}”", me.name), body: None, href: format!("/notes/p/{}", r.page.id), actor_name: Some(me.name.clone()) }, None).await?;
    }
    Ok(Json(json!({ "version": next, "savedAt": iso(now) })))
}

// ───────────── Properties ─────────────

/// Status, tags, project, owner and cover (setPageProps). Only the keys sent are changed; null clears.
pub async fn props(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, EDIT, false).await?;
    let has = |k: &str| b.get(k).is_some();
    let s = |k: &str| b[k].as_str().map(str::to_string);
    if has("status") && !(b["status"].is_null() || matches!(s("status").as_deref(), Some("DRAFT" | "IN_REVIEW" | "APPROVED"))) { return Err(ApiError::bad("Pick a status")); }
    if has("cover") && !(b["cover"].is_null() || matches!(s("cover").as_deref(), Some("blue" | "teal" | "amber"))) { return Err(ApiError::bad("Pick a cover")); }
    if let Some(bid) = s("boardId") {
        let ok: Option<(String,)> = sqlx::query_as(r#"select id from "Board" where id = $1"#).bind(&bid).fetch_optional(db).await?;
        if ok.is_none() { return Err(ApiError::bad("That project no longer exists")); }
    }
    if let Some(oid) = s("ownerId") {
        if r.level < FULL { return Err(ApiError::forbidden("Only people with full access can change the owner")); }
        let o: Option<(String, String)> = sqlx::query_as(r#"select id, role from "User" where id = $1 and active"#).bind(&oid).fetch_optional(db).await?;
        let Some((oid, role)) = o else { return Err(ApiError::bad("That person isn’t in the workspace")) };
        if page_level(&V { id: oid, role }, &r.space, &r.chain) < EDIT { return Err(ApiError::bad("The owner needs edit access to this page first")); }
    }
    let tags = s("tags").map(|t| t.split(',').map(|x| {
        let x: String = x.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-')).collect();
        x.chars().take(24).collect::<String>()
    }).filter(|x| !x.is_empty()).take(8).collect::<Vec<_>>().join(", "));
    if s("tags").is_some_and(|t| t.chars().count() > 200) { return Err(ApiError::bad("Tags are too long")); }
    let now = util::now();
    let set = |col: &str, val: Option<String>| {
        let q = format!(r#"update "NotePage" set "{col}" = $2, "updatedById" = $3, "updatedAt" = $4 where id = $1"#);
        let (id, uid) = (r.page.id.clone(), v.id.clone());
        async move { sqlx::query(&q).bind(id).bind(val).bind(uid).bind(now).execute(db).await }
    };
    if has("status") { set("status", s("status")).await?; }
    if has("tags") { set("tags", tags).await?; }
    if has("boardId") { set("boardId", s("boardId")).await?; }
    if has("ownerId") && s("ownerId").is_some() { set("ownerId", s("ownerId")).await?; }
    if has("cover") { set("cover", s("cover")).await?; }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkBody { task_id: String, on: bool }

pub async fn link_task(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<LinkBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, EDIT, false).await?;
    let t: Option<(String,)> = sqlx::query_as(r#"select id from "Task" where id = $1"#).bind(&b.task_id).fetch_optional(db).await?;
    let Some((tid,)) = t else { return Err(ApiError::bad("That task no longer exists")) };
    if b.on { sqlx::query(r#"insert into "NotePageTask" ("pageId", "taskId") values ($1, $2) on conflict do nothing"#).bind(&r.page.id).bind(&tid).execute(db).await?; }
    else { sqlx::query(r#"delete from "NotePageTask" where "pageId" = $1 and "taskId" = $2"#).bind(&r.page.id).bind(&tid).execute(db).await?; }
    Ok(Json(json!({ "ok": true })))
}

// ───────────── History ─────────────

pub async fn versions(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let r = require_page(&state.db, &v, &id, VIEW, false).await?;
    let rows: Vec<(String, i32, String, NaiveDateTime, Option<String>, String)> = sqlx::query_as(
        r#"select x.id, x.version, x.title, x."createdAt", u.name, x.content from "NotePageVersion" x left join "User" u on u.id = x."editedById"
           where x."pageId" = $1 order by x.version desc limit 100"#).bind(&r.page.id).fetch_all(&state.db).await?;
    Ok(Json(json!({ "rows": rows.into_iter().map(|(id, version, title, at, by, content)| json!({
        "id": id, "version": version, "title": title, "at": iso(at), "by": by.unwrap_or_else(|| "Former teammate".into()), "blocks": parse_blocks(&content).len(),
    })).collect::<Vec<_>>() })))
}

pub async fn restore_version(State(state): State<Shared>, me: Me, Path((id, vid)): Path<(String, String)>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, EDIT, false).await?;
    let row: Option<(String, String, String)> = sqlx::query_as(r#"select title, icon, content from "NotePageVersion" where id = $1 and "pageId" = $2"#)
        .bind(&vid).bind(&r.page.id).fetch_optional(db).await?;
    let Some((title, icon, content)) = row else { return Err(ApiError::bad("That version no longer exists")) };
    let (cur,): (i32,) = sqlx::query_as(r#"select version from "NotePage" where id = $1"#).bind(&r.page.id).fetch_one(db).await?;
    let next = cur + 1;
    let now = util::now();
    sqlx::query(r#"update "NotePage" set title = $2, icon = $3, content = $4, "plainText" = $5, version = $6, "updatedById" = $7, "updatedAt" = $8 where id = $1"#)
        .bind(&r.page.id).bind(&title).bind(&icon).bind(&content).bind(blocks_to_plain(&parse_blocks(&content))).bind(next).bind(&v.id).bind(now).execute(db).await?;
    sqlx::query(r#"insert into "NotePageVersion" (id, "pageId", version, title, icon, content, "editedById", "createdAt") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
        .bind(util::new_id()).bind(&r.page.id).bind(next).bind(&title).bind(&icon).bind(&content).bind(&v.id).bind(now).execute(db).await?;
    Ok(Json(json!({ "version": next })))
}

// ───────────── Comments ─────────────

pub async fn comments(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let r = require_page(&state.db, &v, &id, VIEW, false).await?;
    Ok(Json(json!({ "threads": threads(&state.db, &r.page.id).await? })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentBody { block_id: String, quote: Option<String>, body: String, parent_id: Option<String> }

pub async fn add_comment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<CommentBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let body = b.body.trim().to_string();
    if body.is_empty() { return Err(ApiError::bad("Write a comment first")); }
    if body.chars().count() > 4000 { return Err(ApiError::bad("Comments can be up to 4,000 characters")); }
    if !(4..=40).contains(&b.block_id.len()) { return Err(ApiError::bad("Pick a block to comment on")); }
    let r = require_page(db, &v, &id, COMMENT, false).await?;
    let mut root: Option<(String, String)> = None;
    if let Some(pid) = &b.parent_id {
        root = sqlx::query_as(r#"select id, "blockId" from "NoteComment" where id = $1 and "pageId" = $2 and "parentId" is null"#).bind(pid).bind(&r.page.id).fetch_optional(db).await?;
        if root.is_none() { return Err(ApiError::bad("That thread was deleted")); }
    }
    let cid = util::new_id();
    let block_id = root.as_ref().map(|x| x.1.clone()).unwrap_or(b.block_id.clone());
    let quote = if root.is_some() { None } else { b.quote.map(|q| clip(&q, 300)).filter(|q| !q.is_empty()) };
    sqlx::query(r#"insert into "NoteComment" (id, "pageId", "blockId", quote, body, "authorId", "parentId", "createdAt") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
        .bind(&cid).bind(&r.page.id).bind(&block_id).bind(&quote).bind(&body).bind(&v.id).bind(root.as_ref().map(|x| &x.0)).bind(util::now()).execute(db).await?;
    let mut targets: Vec<String> = vec![r.page.owner_id.clone()];
    if let Some((rid, _)) = &root {
        sqlx::query(r#"update "NoteComment" set "resolvedAt" = null where id = $1"#).bind(rid).execute(db).await?;
        let authors: Vec<(String,)> = sqlx::query_as(r#"select "authorId" from "NoteComment" where id = $1 or "parentId" = $1"#).bind(rid).fetch_all(db).await?;
        targets.extend(authors.into_iter().map(|a| a.0));
    }
    targets.extend(token_ids(&body, '@', 'u'));
    targets.retain(|t| *t != v.id);
    targets.sort();
    targets.dedup();
    let people: Vec<(String, String)> = sqlx::query_as(r#"select id, role from "User" where id = any($1) and active"#).bind(&targets).fetch_all(db).await?;
    let mut allowed = vec![];
    for (id, role) in people { if page_level(&V { id: id.clone(), role }, &r.space, &r.chain) >= VIEW { allowed.push(Some(id)); } }
    let plain = super::mention_plain(&body);
    notify(db, &allowed, Notify { kind: "comment", title: format!("{} commented on “{}”", me.name, r.page.title_or()), body: Some(plain), href: format!("/notes/p/{}", r.page.id), actor_name: Some(me.name.clone()) }, None).await?;
    Ok(Json(json!({ "id": cid })))
}

#[derive(Deserialize)]
pub struct ResolveBody { resolved: bool }

pub async fn resolve_comment(State(state): State<Shared>, me: Me, Path(cid): Path<String>, Json(b): Json<ResolveBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let c: Option<(String, Option<String>)> = sqlx::query_as(r#"select "pageId", "parentId" from "NoteComment" where id = $1"#).bind(&cid).fetch_optional(db).await?;
    let Some((pid, None)) = c else { return Err(ApiError::bad("That thread was deleted")) };
    require_page(db, &v, &pid, COMMENT, false).await?;
    sqlx::query(r#"update "NoteComment" set "resolvedAt" = $2 where id = $1"#).bind(&cid).bind(if b.resolved { Some(util::now()) } else { None }).execute(db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── Sharing ─────────────

const PRIVATE_SHARE: &str = "Private pages are only visible to you. Move the page to a space to share it.";

pub async fn page_access(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<AccessBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, FULL, false).await?;
    if r.space.is_private { return Err(ApiError::bad(PRIVATE_SHARE)); }
    if !matches!(b.access.as_str(), "INHERIT" | "RESTRICTED") { return Err(ApiError::bad("Pick who can open the page")); }
    sqlx::query(r#"update "NotePage" set access = $2, "updatedAt" = $3 where id = $1"#).bind(&r.page.id).bind(&b.access).bind(util::now()).execute(db).await?;
    // Keep the person who restricted it in.
    if b.access == "RESTRICTED" {
        sqlx::query(r#"insert into "NotePageMember" ("pageId", "userId", level, "addedAt") values ($1, $2, 'FULL', $3) on conflict ("pageId", "userId") do update set level = 'FULL'"#)
            .bind(&r.page.id).bind(&v.id).bind(util::now()).execute(db).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn page_member(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<MemberBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, FULL, false).await?;
    if r.space.is_private { return Err(ApiError::bad(PRIVATE_SHARE)); }
    let target: Option<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = $1 and active"#).bind(&b.user_id).fetch_optional(db).await?;
    let Some((tid, _)) = target else { return Err(ApiError::bad("That person isn’t in the workspace")) };
    if tid == v.id && b.level.as_deref() != Some("FULL") { return Err(ApiError::bad("You can’t lower your own access — ask someone else with full access")); }
    if tid == r.page.owner_id && b.level.as_deref() != Some("FULL") { return Err(ApiError::bad("The page owner always has full access. Change the owner first.")); }
    match b.level {
        None => { sqlx::query(r#"delete from "NotePageMember" where "pageId" = $1 and "userId" = $2"#).bind(&r.page.id).bind(&tid).execute(db).await?; }
        Some(l) => {
            if !matches!(l.as_str(), "FULL" | "EDIT" | "COMMENT" | "VIEW") { return Err(ApiError::bad("Pick an access level.")); }
            let had: Option<(String,)> = sqlx::query_as(r#"select level from "NotePageMember" where "pageId" = $1 and "userId" = $2"#).bind(&r.page.id).bind(&tid).fetch_optional(db).await?;
            sqlx::query(r#"insert into "NotePageMember" ("pageId", "userId", level, "addedAt") values ($1, $2, $3, $4) on conflict ("pageId", "userId") do update set level = excluded.level"#)
                .bind(&r.page.id).bind(&tid).bind(&l).bind(util::now()).execute(db).await?;
            if had.is_none() {
                notify(db, &[Some(tid.clone())], Notify { kind: "share", title: format!("{} shared “{}” with you", me.name, r.page.title_or()), body: None, href: format!("/notes/p/{}", r.page.id), actor_name: Some(me.name.clone()) }, Some(&v.id)).await?;
            }
        }
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn page_client_shared(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<OnBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let r = require_page(&state.db, &v, &id, FULL, false).await?;
    if r.space.is_private { return Err(ApiError::bad("Private pages can’t be shared with a client")); }
    sqlx::query(r#"update "NotePage" set "clientShared" = $2, "updatedAt" = $3 where id = $1"#).bind(&r.page.id).bind(b.on).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── Pickers and embeds ─────────────

#[derive(Deserialize)]
pub struct PickQ { kind: String, #[serde(default)] q: String }

/// @ people, # tasks, contracts, boards and pages for the editor (pickerSearch). Matching is case-sensitive "contains",
/// like the current app on Postgres.
pub async fn picker(State(state): State<Shared>, me: Me, Query(p): Query<PickQ>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let term: String = p.q.trim().chars().take(60).collect();
    let items: Vec<Value> = match p.kind.as_str() {
        "person" => {
            let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
                r#"select id, name, title from "User" where active and role <> 'CLIENT' and ($1 = '' or strpos(lower(name), lower($1)) > 0) order by name asc limit 8"#).bind(&term).fetch_all(db).await?;
            rows.into_iter().map(|(id, name, title)| json!({ "id": id, "label": name, "sub": title.unwrap_or_else(|| "Teammate".into()) })).collect()
        }
        "task" => {
            // Only tasks on boards this person can open (the same rule as the board list).
            let sql = format!(r#"select t.id, t.title, b.name from "Task" t join "Board" b on b.id = t."boardId"
                where t."archivedAt" is null and {} and ($3 = '' or strpos(lower(t.title), lower($3)) > 0) order by t."updatedAt" desc limit 8"#, crate::boards::VISIBLE);
            let rows: Vec<(String, String, String)> = sqlx::query_as(&sql)
                .bind(&v.id).bind(v.role == "ADMIN" || v.role == "MANAGER").bind(&term).fetch_all(db).await?;
            rows.into_iter().map(|(id, title, board)| json!({ "id": id, "label": title, "sub": board })).collect()
        }
        "contract" => {
            let rows: Vec<(String, String, String)> = sqlx::query_as(
                r#"select c.id, c.title, c.status from "Contract" c where ($1 or c."createdById" = $2 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $2))
                   and ($3 = '' or strpos(lower(c.title), lower($3)) > 0) order by c."createdAt" desc limit 8"#)
                .bind(v.role == "ADMIN" || v.role == "MANAGER").bind(&v.id).bind(&term).fetch_all(db).await?;
            rows.into_iter().map(|(id, title, status)| json!({ "id": id, "label": title, "sub": status.to_lowercase() })).collect()
        }
        "board" => {
            let sql = format!(r#"select b.id, b.name, b.client from "Board" b where b."archivedAt" is null and {}
                and ($3 = '' or strpos(lower(b.name), lower($3)) > 0) order by b.name asc limit 8"#, crate::boards::VISIBLE);
            let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(&sql)
                .bind(&v.id).bind(v.role == "ADMIN" || v.role == "MANAGER").bind(&term).fetch_all(db).await?;
            rows.into_iter().map(|(id, name, client)| json!({ "id": id, "label": name, "sub": client.unwrap_or_else(|| "Internal".into()) })).collect()
        }
        "page" => {
            let q = if term.is_empty() { " ".to_string() } else { term };
            super::search_hits(db, &v, &q).await?.into_iter().take(8).map(|h| json!({ "id": h["id"], "label": h["title"], "sub": h["path"], "icon": h["icon"] })).collect()
        }
        _ => return Err(ApiError::bad("Unknown picker")),
    };
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct EmbedsBody { #[serde(default)] tasks: Vec<String>, #[serde(default)] contracts: Vec<String>, #[serde(default)] boards: Vec<String> }

pub async fn embeds(State(state): State<Shared>, me: Me, Json(b): Json<EmbedsBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    if b.tasks.len() > 50 || b.contracts.len() > 20 || b.boards.len() > 20 || b.tasks.iter().chain(&b.contracts).chain(&b.boards).any(|x| !valid_id(x)) {
        return Err(ApiError::bad("Too many embeds"));
    }
    Ok(Json(super::load_embeds(&state.db, &v, &b.tasks, &b.contracts, &b.boards).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_token_ids() {
        assert_eq!(token_ids("hi @[Tom B](u:abc123) and @[x](u:bad id)", '@', 'u'), vec!["abc123"]);
        assert_eq!(token_ids("#[Fix it](t:t1) #[Other](u:u1)", '#', 't'), vec!["t1"]);
    }
    #[test]
    fn checks_blocks() {
        assert!(check_blocks(&json!([{ "id": "abcd1234", "type": "p", "text": "hi", "junk": 1 }])).ok().unwrap()[0].get("junk").is_none());
        assert!(check_blocks(&json!([{ "id": "ab", "type": "p" }])).is_err());
        assert!(check_blocks(&json!([{ "id": "abcd1234", "type": "script" }])).is_err());
    }
}
