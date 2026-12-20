//! Client portal → Notes and Shared (lib/shared-portal.ts, components/portal/ClientNotes.tsx, app/(app)/shared/*,
//! lib/actions/client-notes.ts). Reports the team shared with the client's organisation (Times → Reports → Saved →
//! Share to portal), notes shared with it, and the organisation's own notes space, where its people may add and edit
//! notes when the team allows it.
//! Least privilege: the organisation always comes from the signed-in client (ClientMe), never from the request; every
//! read is scoped to its shared boards; reports show hours per task only (never rates, values, costs, people's notes
//! or other clients' time); notes come back as plain text, and what a client saves is cleaned of team-only blocks.
use crate::auth::ClientMe;
use crate::notes::{blocks_to_plain, inline_plain, new_block_id, parse_blocks};
use crate::portal::project_name;
use crate::shared::{local_date, local_midnight, period_start, week_start};
use crate::{util, ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// portalTeamName(): what clients see as the team's name.
pub(crate) const TEAM: &str = "Omnexiar";
const VERSION_GAP_SECS: i64 = 10 * 60;
const STRIP: [&str; 3] = ["task", "contract", "timesheet"];

const RANGES: [(&str, &str); 4] = [("this-period", "This pay period"), ("last-period", "Last pay period"), ("this-month", "This month"), ("last-30", "Last 30 days")];
const APPROVALS: [(&str, &str); 5] = [("all", "Any approval"), ("approved-submitted", "Approved + submitted"), ("approved", "Approved"), ("submitted", "Submitted"), ("draft", "Not submitted")];

fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }
fn limited(key: String, n: usize, secs: i64) -> Result<(), ApiError> {
    util::hit(&key, n, secs).map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many requests. Please wait a moment and try again.".into()))
}
fn d_mmm(d: NaiveDateTime) -> String { local_date(d).format("%-d %b").to_string() }
fn d_mmm_y(d: NaiveDateTime) -> String { local_date(d).format("%-d %b %Y").to_string() }

// ───────────── Saved report settings (times-report-config.ts parseSaved) ─────────────

pub(crate) struct Saved { view: String, range: String, user_id: Option<String>, board_id: Option<String>, approval: String, billable: String }

fn pick(list: &[(&str, &str)], v: Option<&str>, def: &str) -> String { v.filter(|v| list.iter().any(|x| x.0 == *v)).unwrap_or(def).to_string() }
fn label(list: &[(&str, &str)], k: &str) -> String { list.iter().find(|x| x.0 == k).map(|x| x.1.to_string()).unwrap_or_else(|| k.to_string()) }
fn id_opt(v: &Value) -> Option<String> { v.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.len() <= 40) }

pub(crate) fn parse_saved(raw: &str) -> Option<Saved> {
    let v: Value = serde_json::from_str(raw).ok()?;
    if !v.is_object() { return None; }
    if v["v"].as_i64() == Some(2) {
        return Some(Saved {
            view: if v["view"].as_str() == Some("detailed") { "detailed".into() } else { "summary".into() },
            range: pick(&RANGES, v["range"].as_str(), "this-period"),
            user_id: id_opt(&v["userId"]), board_id: id_opt(&v["boardId"]),
            approval: pick(&APPROVALS, v["approval"].as_str(), "all"),
            billable: pick(&[("all", ""), ("billable", ""), ("non", "")], v["billable"].as_str(), "all"),
        });
    }
    // The old Reports builder format ({ measure, groupBy, range, boardId }).
    Some(Saved { view: "summary".into(), range: pick(&RANGES, v["range"].as_str(), "last-period"), user_id: None, board_id: id_opt(&v["boardId"]), approval: "all".into(), billable: "all".into() })
}

/// reportBits()
fn report_bits(c: &Saved) -> Vec<String> {
    vec![
        if c.view == "detailed" { "Detailed".into() } else { "Summary".into() },
        label(&RANGES, &c.range).to_lowercase(),
        if c.approval == "all" { "all logged time".into() } else { format!("{} time only", label(&APPROVALS, &c.approval).to_lowercase()) },
        "hours per task".into(),
    ]
}

/// reportRange(): [from, to) in local days.
fn report_range(range: &str, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let p = period_start(today);
    match range {
        "this-period" => (p, p + Duration::days(14)),
        "last-30" => { let to = today + Duration::days(1); (to - Duration::days(30), to) }
        "this-month" => {
            let f = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
            let n = if today.month() == 12 { NaiveDate::from_ymd_opt(today.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1) }.unwrap();
            (f, n)
        }
        _ => (p - Duration::days(14), p),
    }
}

// ───────────── Reads ─────────────

/// Boards shared with the organisation (sharedBoardsWhere): its own, or a sub-board of one, not archived.
async fn shared_boards(db: &sqlx::PgPool, org: &str) -> Result<Vec<(String, String)>, ApiError> {
    Ok(sqlx::query_as(r#"select b.id, b.name from "Board" b where b."archivedAt" is null and (b."clientOrgId" = $1
        or exists(select 1 from "Board" p where p.id = b."parentBoardId" and p."clientOrgId" = $1 and p."archivedAt" is null))"#)
        .bind(org).fetch_all(db).await?)
}

#[derive(sqlx::FromRow)]
struct NoteRow {
    id: String, title: String, icon: String, version: i32, #[sqlx(rename = "updatedAt")] updated_at: NaiveDateTime, #[sqlx(rename = "boardId")] board_id: Option<String>,
    #[sqlx(rename = "ownerId")] owner_id: String, #[sqlx(rename = "updatedById")] updated_by_id: String, content: String,
    #[sqlx(rename = "spaceBoardId")] space_board_id: Option<String>, #[sqlx(rename = "spaceOrgId")] space_org_id: Option<String>, #[sqlx(rename = "clientAccess")] client_access: String,
}

/// Notes shared with the organisation: its own notes space (every non-restricted page), pages shared to the portal on
/// one of its boards, and the non-restricted pages of a space shared with it.
async fn shared_note_pages(db: &sqlx::PgPool, org: &str, boards: &[String], page: Option<&str>) -> Result<Vec<NoteRow>, ApiError> {
    Ok(sqlx::query_as(r#"select p.id, p.title, p.icon, p.version, p."updatedAt", p."boardId", p."ownerId", p."updatedById", p.content,
            s."boardId" as "spaceBoardId", s."clientOrgId" as "spaceOrgId", s."clientAccess"
        from "NotePage" p join "NoteSpace" s on s.id = p."spaceId"
        where ($3::text is null or p.id = $3) and p."deletedAt" is null and s."deletedAt" is null and not s."isPrivate" and (
            (p.access = 'INHERIT' and s."clientOrgId" = $1)
            or (p."clientShared" and (p."boardId" = any($2) or s."boardId" = any($2)))
            or (p.access = 'INHERIT' and s."clientShared" and s."boardId" = any($2)))
        order by p."updatedAt" desc"#)
        .bind(org).bind(boards).bind(page).fetch_all(db).await?)
}

async fn names(db: &sqlx::PgPool, ids: Vec<String>) -> Result<HashMap<String, String>, ApiError> {
    let ids: Vec<String> = ids.into_iter().collect::<HashSet<_>>().into_iter().collect();
    Ok(sqlx::query_as::<_, (String, String)>(r#"select id, name from "User" where id = any($1)"#).bind(&ids).fetch_all(db).await?.into_iter().collect())
}

async fn notes_on(db: &sqlx::PgPool) -> Result<bool, ApiError> {
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(db).await?;
    Ok(raw.and_then(|v| serde_json::from_str::<Value>(&v).ok()).map(|m| m["notes"] != json!(false)).unwrap_or(true))
}

/// ensureClientNotesSpace(): one Notes space per client organisation, made the first time its people open Notes or
/// Shared (existing clients). Idempotent; None when Notes is switched off.
async fn ensure_client_space(db: &sqlx::PgPool, org: &str, org_name: &str, owner: &str, board: &str) -> Result<(), ApiError> {
    if !notes_on(db).await? { return Ok(()); }
    let now = util::now();
    let mut tx = db.begin().await?;
    let have: Option<String> = sqlx::query_scalar(r#"select id from "NoteSpace" where "clientOrgId" = $1 and "deletedAt" is null limit 1"#).bind(org).fetch_optional(&mut *tx).await?;
    if have.is_some() { return Ok(()); }
    let sid = util::new_id();
    sqlx::query(r#"insert into "NoteSpace" (id, name, icon, description, "boardId", "ownerId", "isPrivate", access, "clientShared", "clientOrgId", "clientAccess", position, "createdAt", "updatedAt")
        values ($1, $2, '🤝', $3, $4, $5, false, 'RESTRICTED', true, $6, 'EDIT', 0, $7, $7)"#)
        .bind(&sid).bind(org_name).bind(format!("Shared with {org_name} — they can read and add notes here.")).bind(board).bind(owner).bind(org).bind(now)
        .execute(&mut *tx).await?;
    sqlx::query(r#"insert into "NotePage" (id, "spaceId", title, icon, content, "plainText", version, "boardId", access, "clientShared", "ownerId", "createdById", "updatedById", position, "createdAt", "updatedAt")
        values ($1, $2, 'Welcome', '👋', '[]', '', 1, $3, 'INHERIT', false, $4, $4, $4, 0, $5, $5)"#)
        .bind(util::new_id()).bind(&sid).bind(board).bind(owner).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// GET /api/shared — getSharedForOrg(): the Notes page and the Shared page for client users.
pub async fn overview(State(state): State<Shared>, me: ClientMe) -> ApiResult<Value> {
    let db = &state.db;
    let boards = shared_boards(db, &me.org_id).await?;
    let ids: Vec<String> = boards.iter().map(|b| b.0.clone()).collect();
    let bname: HashMap<&str, String> = boards.iter().map(|b| (b.0.as_str(), project_name(&b.1, &me.org_name))).collect();
    let reports: Vec<(String, String, String)> = sqlx::query_as(r#"select id, name, config from "SavedReport" where "clientOrgId" = $1 order by "sharedAt" desc nulls last"#)
        .bind(&me.org_id).fetch_all(db).await?;
    let mut space: Option<(String, String, String)> = sqlx::query_as(r#"select id, name, "clientAccess" from "NoteSpace" where "clientOrgId" = $1 and "deletedAt" is null limit 1"#)
        .bind(&me.org_id).fetch_optional(db).await?;
    if space.is_none() && !ids.is_empty() {
        let creator: Option<String> = sqlx::query_scalar(r#"select "createdById" from "ClientOrg" where id = $1"#).bind(&me.org_id).fetch_optional(db).await?;
        if let Some(creator) = creator {
            match ensure_client_space(db, &me.org_id, &me.org_name, &creator, &ids[0]).await {
                Ok(()) => {
                    space = sqlx::query_as(r#"select id, name, "clientAccess" from "NoteSpace" where "clientOrgId" = $1 and "deletedAt" is null limit 1"#)
                        .bind(&me.org_id).fetch_optional(db).await?;
                }
                Err(_) => eprintln!("[shared-portal] client notes space failed"),
            }
        }
    }
    let pages = shared_note_pages(db, &me.org_id, &ids, None).await?;
    let who = names(db, pages.iter().flat_map(|p| [p.owner_id.clone(), p.updated_by_id.clone()]).collect()).await?;
    let client_space = space.map(|(id, name, access)| json!({
        "id": id, "name": name, "canEdit": access == "EDIT",
        "pages": pages.iter().filter(|p| p.space_org_id.as_deref() == Some(me.org_id.as_str())).map(|p| json!({
            "id": p.id, "title": if p.title.is_empty() { "Untitled" } else { &p.title }, "icon": p.icon,
            "sub": format!("updated {} · by {}", d_mmm(p.updated_at), who.get(&p.updated_by_id).map(String::as_str).unwrap_or("the team")),
        })).collect::<Vec<_>>(),
    }));
    let notes: Vec<Value> = pages.iter().filter(|p| p.space_org_id.as_deref() != Some(me.org_id.as_str())).map(|p| {
        let b = p.board_id.as_deref().or(p.space_board_id.as_deref());
        let sub = [b.and_then(|b| bname.get(b).cloned()), Some(format!("shared by {}", who.get(&p.owner_id).map(String::as_str).unwrap_or("the team"))),
            Some(format!("version {}", p.version)), Some(format!("updated {}", d_mmm(p.updated_at)))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        json!({ "id": p.id, "title": if p.title.is_empty() { "Untitled" } else { &p.title }, "icon": p.icon, "sub": sub })
    }).collect();
    let reports: Vec<Value> = reports.iter().filter_map(|(id, name, cfg)| parse_saved(cfg).map(|c| {
        let mut bits = report_bits(&c);
        bits.push("updates as time is approved".into());
        json!({ "id": id, "name": name, "sub": bits.join(" · ") })
    })).collect();
    Ok(Json(json!({ "orgName": me.org_name, "team": TEAM, "clientSpace": client_space, "notes": notes, "reports": reports })))
}

/// GET /api/shared/reports/{id} — getSharedReport(): computed now, hours per task on the organisation's shared boards.
pub async fn report(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let id: String = id.chars().take(40).collect();
    let r: Option<(String, String)> = sqlx::query_as(r#"select name, config from "SavedReport" where id = $1 and "clientOrgId" = $2"#).bind(&id).bind(&me.org_id).fetch_optional(db).await?;
    let Some((name, c)) = r.and_then(|(n, c)| parse_saved(&c).map(|c| (n, c))) else { return Err(ApiError::not_found("Not found")) };
    let boards = shared_boards(db, &me.org_id).await?;
    let ids: Vec<String> = boards.iter().map(|b| b.0.clone()).filter(|b| c.board_id.as_ref().is_none_or(|x| x == b)).collect();
    let now = util::now();
    let (from, to) = report_range(&c.range, local_date(now));
    let (from_t, to_t) = (local_midnight(from), local_midnight(to));
    type E = (String, NaiveDateTime, Option<NaiveDateTime>, i32, String, String, String);
    let entries: Vec<E> = if ids.is_empty() { vec![] } else {
        sqlx::query_as(r#"select e."userId", e."startedAt", e."endedAt", e."durationSec", t.id, t.title, t."boardId" from "TimeEntry" e join "Task" t on t.id = e."taskId"
            where t."boardId" = any($1) and not t."clientHidden" and e."startedAt" >= $2 and e."startedAt" < $3
              and ($4::text is null or e."userId" = $4) and ($5 = 'all' or e.billable = ($5 = 'billable'))"#)
            .bind(&ids).bind(from_t).bind(to_t).bind(&c.user_id).bind(&c.billable).fetch_all(db).await?
    };
    let keep: Vec<&E> = if c.approval == "all" { entries.iter().collect() } else {
        let users: Vec<String> = entries.iter().map(|e| e.0.clone()).collect::<HashSet<_>>().into_iter().collect();
        let st: HashMap<(String, NaiveDate), String> = sqlx::query_as::<_, (String, NaiveDateTime, String)>(r#"select "userId", "weekStart", status from "Timesheet" where "userId" = any($1)"#)
            .bind(&users).fetch_all(db).await?.into_iter().map(|(u, w, s)| ((u, local_date(w)), s)).collect();
        let ok = |a: &str| match c.approval.as_str() {
            "approved" => a == "APPROVED", "submitted" => a == "SUBMITTED", "approved-submitted" => a == "APPROVED" || a == "SUBMITTED",
            _ => a != "APPROVED" && a != "SUBMITTED",
        };
        entries.iter().filter(|e| ok(st.get(&(e.0.clone(), week_start(local_date(e.1)))).map(String::as_str).unwrap_or("DRAFT"))).collect()
    };
    let bname: HashMap<&str, String> = boards.iter().map(|b| (b.0.as_str(), project_name(&b.1, &me.org_name))).collect();
    let mut rows: Vec<(String, String, String, i64)> = vec![];
    for e in keep {
        let sec = if e.2.is_some() { e.3 as i64 } else { (now - e.1).num_seconds() };
        match rows.iter_mut().find(|r| r.0 == e.4) {
            Some(r) => r.3 += sec,
            None => rows.push((e.4.clone(), e.5.clone(), bname.get(e.6.as_str()).cloned().unwrap_or_default(), sec)),
        }
    }
    rows.sort_by(|a, b| b.3.cmp(&a.3));
    let total: i64 = rows.iter().map(|r| r.3).sum();
    Ok(Json(json!({
        "name": name, "sub": report_bits(&c).join(" · "),
        "range": format!("{} – {}", from.format("%-d %b"), (to - Duration::days(1)).format("%-d %b %Y")),
        "rows": rows.iter().map(|r| json!({ "task": r.1, "project": r.2, "sec": r.3 })).collect::<Vec<_>>(), "totalSec": total,
    })))
}

/// Plain-text copy of a block (inlinePlain on its text, body and table cells), as the read-only view shows it.
fn plain_block(b: &Value) -> Value {
    let mut b = b.clone();
    if let Some(t) = b["text"].as_str() { b["text"] = json!(inline_plain(t)); }
    if let Some(t) = b["body"].as_str() { b["body"] = json!(inline_plain(t)); }
    if let Some(rows) = b["rows"].as_array() {
        b["rows"] = json!(rows.iter().map(|r| r.as_array().map(|c| c.iter().map(|x| json!(inline_plain(x.as_str().unwrap_or("")))).collect::<Vec<_>>()).unwrap_or_default()).collect::<Vec<_>>());
    }
    if let Some(o) = b.as_object_mut() { o.remove("ref"); }
    b
}

/// GET /api/shared/notes/{id} — getSharedNote(): view only, or EDIT for the organisation's own space when it allows it.
pub async fn note(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let id: String = id.chars().take(40).collect();
    if !valid_id(&id) { return Err(ApiError::not_found("Not found")); }
    let ids: Vec<String> = shared_boards(db, &me.org_id).await?.into_iter().map(|b| b.0).collect();
    let p = shared_note_pages(db, &me.org_id, &ids, Some(&id)).await?.into_iter().next().ok_or_else(|| ApiError::not_found("Not found"))?;
    let owner: Option<String> = sqlx::query_scalar(r#"select name from "User" where id = $1"#).bind(&p.owner_id).fetch_optional(db).await?;
    let level = if p.space_org_id.as_deref() == Some(me.org_id.as_str()) && p.client_access == "EDIT" { "EDIT" } else { "VIEW" };
    // Team-only blocks (tasks, contracts, timesheets) are never sent to a client.
    let blocks: Vec<Value> = parse_blocks(&p.content).iter().filter(|b| !STRIP.contains(&b["type"].as_str().unwrap_or(""))).map(plain_block).collect();
    Ok(Json(json!({
        "id": p.id, "level": level, "version": p.version, "title": if p.title.is_empty() { "Untitled" } else { &p.title }, "icon": p.icon, "blocks": blocks,
        "sub": format!("shared by {} · version {} · updated {}", owner.as_deref().unwrap_or("the team"), p.version, d_mmm_y(p.updated_at)),
    })))
}

// ───────────── Client notes (lib/actions/client-notes.ts) ─────────────

/// The organisation's notes space when its people may edit there (clientSpaceLevel = EDIT).
async fn editable_space(db: &sqlx::PgPool, org: &str) -> Result<Option<String>, ApiError> {
    Ok(sqlx::query_scalar(r#"select id from "NoteSpace" where "clientOrgId" = $1 and "deletedAt" is null and "clientAccess" = 'EDIT' limit 1"#).bind(org).fetch_optional(db).await?)
}

/// POST /api/shared/notes — createClientNote(): a new note in the organisation's own space.
pub async fn create(State(state): State<Shared>, me: ClientMe) -> ApiResult<Value> {
    let db = &state.db;
    limited(format!("client-notes:create:{}", me.id), 30, 600)?;
    let space = editable_space(db, &me.org_id).await?.ok_or_else(|| ApiError::bad("You can’t add notes here"))?;
    let last: Option<i32> = sqlx::query_scalar(r#"select max(position) from "NotePage" where "spaceId" = $1 and "parentId" is null"#).bind(&space).fetch_one(db).await?;
    let blocks = json!([{ "id": new_block_id(), "type": "p", "text": "" }]).to_string();
    let (id, now) = (util::new_id(), util::now());
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "NotePage" (id, "spaceId", title, icon, content, "plainText", version, access, "clientShared", "ownerId", "createdById", "updatedById", position, "createdAt", "updatedAt")
        values ($1, $2, 'Untitled', '📄', $3, '', 1, 'INHERIT', false, $4, $4, $4, $5, $6, $6)"#)
        .bind(&id).bind(&space).bind(&blocks).bind(&me.id).bind(last.unwrap_or(0) + 1000).bind(now).execute(&mut *tx).await?;
    sqlx::query(r#"insert into "NotePageVersion" (id, "pageId", version, title, icon, content, "editedById", "createdAt") values ($1, $2, 1, 'Untitled', '📄', $3, $4, $5)"#)
        .bind(util::new_id()).bind(&id).bind(&blocks).bind(&me.id).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct SaveIn { title: String, blocks: Vec<Value>, version: i32 }

/// POST /api/shared/notes/{id} — saveClientNote(): autosave with a version check (a newer save by someone else is a
/// conflict, never overwritten). Team-only blocks and mention/link syntax are stripped.
pub async fn save(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>, Json(p): Json<SaveIn>) -> ApiResult<Value> {
    let db = &state.db;
    limited(format!("client-notes:save:{}", me.id), 240, 60)?;
    if !valid_id(&id) { return Err(ApiError::bad("You can’t edit this note")); }
    if p.title.chars().count() > 200 { return Err(ApiError::bad("Titles can be up to 200 characters")); }
    if p.version < 0 { return Err(ApiError::bad("Invalid request")); }
    let raw = Value::Array(p.blocks.clone()).to_string();
    if !p.blocks.is_empty() && parse_blocks(&raw).is_empty() { return Err(ApiError::bad("Invalid note")); }
    let page: Option<(i32, String)> = sqlx::query_as(r#"select p.version, p.icon from "NotePage" p join "NoteSpace" s on s.id = p."spaceId"
        where p.id = $1 and p."deletedAt" is null and p.access = 'INHERIT' and s."deletedAt" is null and s."clientOrgId" = $2 and s."clientAccess" = 'EDIT'"#)
        .bind(&id).bind(&me.org_id).fetch_optional(db).await?;
    let Some((version, icon)) = page else { return Err(ApiError::bad("You can’t edit this note")) };
    if version != p.version { return Ok(Json(json!({ "conflict": true, "version": version }))); }
    let blocks: Vec<Value> = p.blocks.iter().filter(|b| !STRIP.contains(&b["type"].as_str().unwrap_or(""))).map(plain_block).collect();
    let content = Value::Array(blocks.clone()).to_string();
    let next = version + 1;
    let now = util::now();
    let n = sqlx::query(r#"update "NotePage" set title = $3, content = $4, "plainText" = $5, version = $6, "updatedById" = $7, "updatedAt" = $8 where id = $1 and version = $2"#)
        .bind(&id).bind(version).bind(&p.title).bind(&content).bind(blocks_to_plain(&blocks)).bind(next).bind(&me.id).bind(now).execute(db).await?.rows_affected();
    if n == 0 { return Ok(Json(json!({ "conflict": true, "version": version }))); }
    let last: Option<(String, String, NaiveDateTime)> = sqlx::query_as(r#"select id, "editedById", "createdAt" from "NotePageVersion" where "pageId" = $1 order by version desc limit 1"#)
        .bind(&id).fetch_optional(db).await?;
    match last {
        Some((vid, by, at)) if by == me.id && (now - at).num_seconds() <= VERSION_GAP_SECS => {
            sqlx::query(r#"update "NotePageVersion" set version = $2, title = $3, content = $4, "createdAt" = $5 where id = $1"#)
                .bind(&vid).bind(next).bind(&p.title).bind(&content).bind(now).execute(db).await?;
        }
        _ => {
            sqlx::query(r#"insert into "NotePageVersion" (id, "pageId", version, title, icon, content, "editedById", "createdAt") values ($1, $2, $3, $4, $8, $5, $6, $7)"#)
                .bind(util::new_id()).bind(&id).bind(next).bind(&p.title).bind(&content).bind(&me.id).bind(now).bind(&icon).execute(db).await?;
        }
    }
    Ok(Json(json!({ "conflict": false, "version": next })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_settings() {
        let c = parse_saved(r#"{"v":2,"view":"detailed","range":"this-month","approval":"approved","billable":"billable","boardId":"b1"}"#).unwrap();
        assert_eq!(report_bits(&c).join(" · "), "Detailed · this month · approved time only · hours per task");
        assert_eq!(c.board_id.as_deref(), Some("b1"));
        let old = parse_saved(r#"{"measure":"hours","groupBy":"task","range":"bogus"}"#).unwrap();
        assert_eq!(report_bits(&old).join(" · "), "Summary · last pay period · all logged time · hours per task");
        assert!(parse_saved("nope").is_none());
    }
    #[test]
    fn ranges() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        assert_eq!(report_range("this-month", d), (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()));
        let (a, b) = report_range("last-30", d);
        assert_eq!((b - a).num_days(), 30);
    }
}
