//! Client portal (lib/portal.ts, lib/actions/portal.ts, lib/portal-invoices.ts and the portal components' reads).
//! Every query is scoped to the signed-in client's organisation from the database row (ClientMe), never from the
//! request, and returns client-safe fields only: no costs, rates, estimates, internal comments or other clients' data.
//! Not here: chat, notes and the Shared page for clients, the invoice page with payment details, and live updates.
use crate::auth::ClientMe;
use crate::finance_math::{self as fm};
use crate::shared::{audit, log_activity, notify, Notify};
use crate::{util, ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const COMPANY: &str = "Omnexiar"; // portalTeamName(): what clients see everywhere in the portal
const NUDGE_AFTER_HOURS: i64 = 48;
const GONE: &str = "This deliverable isn’t waiting for your approval any more.";

fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }
fn limited(key: String, n: usize, secs: i64) -> Result<(), ApiError> {
    util::hit(&key, n, secs).map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many requests. Please wait a moment and try again.".into()))
}
fn day(d: NaiveDateTime) -> String { format!("{} {}", d.day(), d.format("%b")) }

/// "Payments Orchestration — Client A" → "Payments Orchestration" (the client already knows who they are).
pub(crate) fn project_name(board: &str, org: &str) -> String {
    let b = board.trim_end();
    for sep in ["—", "–", "-"] {
        if let Some(i) = b.rfind(sep) {
            let (head, tail) = (&b[..i], b[i + sep.len()..].trim());
            if tail.eq_ignore_ascii_case(org.trim()) && !head.trim().is_empty() { return head.trim_end().to_string(); }
        }
    }
    board.to_string()
}

/// Boards shared with the organisation (not archived): its own, or a sub-board of one.
const SHARED: &str = r#"b."archivedAt" is null and (b."clientOrgId" = $1 or exists(select 1 from "Board" p where p.id = b."parentBoardId" and p."clientOrgId" = $1 and p."archivedAt" is null))"#;

#[derive(sqlx::FromRow)]
struct Proj { id: String, name: String }

async fn projects(db: &sqlx::PgPool, me: &ClientMe) -> Result<Vec<Value>, ApiError> {
    let boards: Vec<Proj> = sqlx::query_as(&format!(r#"select b.id, b.name from "Board" b where {SHARED} and b."parentBoardId" is null order by b.name"#)).bind(&me.org_id).fetch_all(db).await?;
    let now = util::now();
    let today = now.date().and_hms_opt(0, 0, 0).unwrap();
    let mut out = vec![];
    for b in boards {
        // The main board plus its sub-boards; a task is done in its own board's last column.
        let (total, done, overdue): (i64, i64, i64) = sqlx::query_as(
            r#"with g as (select id from "Board" where id = $1 or ("parentBoardId" = $1 and "archivedAt" is null)),
                    last as (select distinct on ("boardId") "boardId", id from "Column" where "boardId" in (select id from g) order by "boardId", position desc)
               select count(*), count(*) filter (where t."columnId" in (select id from last)),
                      count(*) filter (where t."dueDate" < $2 and t."columnId" not in (select id from last))
               from "Task" t where t."boardId" in (select id from g) and not t."clientHidden" and t."archivedAt" is null"#,
        ).bind(&b.id).bind(now).fetch_one(db).await?;
        let (nudge,): (bool,) = sqlx::query_as(
            r#"select exists(select 1 from "Task" t join "Board" x on x.id = t."boardId" where (x.id = $1 or x."parentBoardId" = $1) and not t."clientHidden" and t."archivedAt" is null
               and t."clientReviewSince" is not null and t."clientReviewSince" < $2)"#,
        ).bind(&b.id).bind(now - chrono::Duration::hours(NUDGE_AFTER_HOURS)).fetch_one(db).await?;
        let m: Option<(String, NaiveDateTime)> = sqlx::query_as(r#"select title, date from "Milestone" where "boardId" = $1 and date >= $2 order by date limit 1"#).bind(&b.id).bind(today).fetch_optional(db).await?;
        let status = if nudge { "NEEDS_INPUT" } else if overdue > 2 { "AT_RISK" } else { "ON_TRACK" };
        out.push(json!({
            "id": b.id, "name": project_name(&b.name, &me.org_name), "total": total, "done": done,
            "pct": if total > 0 { ((done as f64 / total as f64) * 100.0).round() as i64 } else { 0 },
            "milestone": m.map(|(t, d)| format!("{t} · {}", day(d))), "status": status,
        }));
    }
    Ok(out)
}

async fn waiting(db: &sqlx::PgPool, me: &ClientMe) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String, Option<String>, NaiveDateTime, String, Option<String>)> = sqlx::query_as(&format!(
        r#"select t.id, t.title, t."clientNote", t."clientReviewSince", b.name, p.name from "Task" t join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
           where t."clientReviewSince" is not null and not t."clientHidden" and t."archivedAt" is null and {SHARED} order by t."clientReviewSince" desc"#,
    )).bind(&me.org_id).fetch_all(db).await?;
    Ok(rows.into_iter().map(|(id, title, note, since, board, parent)| {
        let project = match &parent { Some(p) => format!("{} ‣ {board}", project_name(p, &me.org_name)), None => project_name(&board, &me.org_name) };
        let sub = [Some(project), note.filter(|n| !n.is_empty()), Some(format!("ready for your approval since {}", day(since)))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        json!({ "id": id, "title": title, "sub": sub })
    }).collect())
}

async fn to_sign(db: &sqlx::PgPool, me: &ClientMe) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String, String, Option<NaiveDateTime>, String)> = sqlx::query_as(
        r#"select s.id, s.token, c.title, c."sentAt", u.name from "Signer" s join "Contract" c on c.id = s."contractId" join "User" u on u.id = c."createdById"
           where s.status in ('PENDING', 'VIEWED') and c.status = 'SENT' and (s."userId" = $1 or lower(s.email) = lower($2)) order by c."sentAt" desc nulls last"#,
    ).bind(&me.id).bind(&me.email).fetch_all(db).await?;
    Ok(rows.into_iter().map(|(id, token, title, sent, by)| json!({
        "id": id, "title": title, "href": format!("/sign/{token}"),
        "sub": match sent { Some(d) => format!("Contract · sent {} by {by}", day(d)), None => format!("Contract · from {by}") },
    })).collect())
}

#[derive(sqlx::FromRow)]
struct InvRow { id: String, number: String, status: String, #[sqlx(rename = "dueDate")] due_date: NaiveDateTime, #[sqlx(rename = "paidAt")] paid_at: Option<NaiveDateTime>,
    #[sqlx(rename = "totalCents")] total_cents: i32, currency: String, #[sqlx(rename = "periodLabel")] period_label: Option<String>, #[sqlx(rename = "boardId")] board_id: Option<String> }

/// The organisation's finance client's SENT and PAID invoices (never drafts or voids).
async fn invoice_rows(db: &sqlx::PgPool, me: &ClientMe) -> Result<Vec<InvRow>, ApiError> {
    let (client,): (Option<String>,) = sqlx::query_as(r#"select "financeClientId" from "ClientOrg" where id = $1"#).bind(&me.org_id).fetch_one(db).await?;
    let Some(client) = client else { return Ok(vec![]) };
    Ok(sqlx::query_as(r#"select id, number, status, "dueDate", "paidAt", "totalCents", currency, "periodLabel", "boardId" from "Invoice" where "clientId" = $1 and status in ('SENT', 'PAID') order by "issueDate" desc limit 100"#)
        .bind(client).fetch_all(db).await?)
}
fn overdue(r: &InvRow) -> bool { r.status == "SENT" && r.due_date.date() < util::now().date() }
fn open_summary(rows: &[InvRow]) -> (Vec<&InvRow>, String, i64) {
    let open: Vec<&InvRow> = rows.iter().filter(|r| r.status == "SENT").collect();
    let cur = open.first().map(|r| r.currency.clone()).or_else(|| rows.first().map(|r| r.currency.clone())).unwrap_or_else(|| "GBP".into());
    let due: i64 = open.iter().filter(|r| r.currency == cur).map(|r| r.total_cents as i64).sum();
    (open, cur, due)
}

/// GET /api/portal/overview — the client's Overview.
pub async fn overview(State(state): State<Shared>, me: ClientMe) -> ApiResult<Value> {
    let db = &state.db;
    let invoicing = crate::finance::invoicing_on(db).await?;
    let (projects, waiting, to_sign) = (projects(db, &me).await?, waiting(db, &me).await?, to_sign(db, &me).await?);
    let rows = if invoicing { invoice_rows(db, &me).await? } else { vec![] };
    let (open, cur, due) = open_summary(&rows);
    let updates: Vec<Value> = sqlx::query_as::<_, (String, String, NaiveDateTime)>(r#"select id, body, "createdAt" from "ClientUpdate" where "clientOrgId" = $1 order by "createdAt" desc limit 5"#)
        .bind(&me.org_id).fetch_all(db).await?.into_iter().map(|(id, body, at)| json!({ "id": id, "body": body, "at": day(at) })).collect();
    Ok(Json(json!({
        "name": me.name, "orgName": me.org_name, "company": COMPANY, "invoicing": invoicing,
        "waiting": waiting, "toSign": to_sign, "projects": projects, "updates": updates,
        "invoices": { "count": open.len(), "due": fm::money(due, &cur, false),
            "open": open.iter().take(4).map(|r| json!({ "id": r.id, "label": format!("{} · {}", r.number, fm::money(r.total_cents as i64, &r.currency, false)),
                "tag": if overdue(r) { "tag-delayed" } else { "tag-warning" }, "status": if overdue(r) { "Overdue".to_string() } else { format!("Due {}", day(r.due_date)) } })).collect::<Vec<_>>() },
    })))
}

/// GET /api/portal/boards — project cards with the next open deliverable and the team working on it.
pub async fn boards(State(state): State<Shared>, me: ClientMe) -> ApiResult<Value> {
    let db = &state.db;
    let mut cards = projects(db, &me).await?;
    for c in cards.iter_mut() {
        let id = c["id"].as_str().unwrap_or_default().to_string();
        let next: Option<(String, NaiveDateTime)> = sqlx::query_as(
            r#"with g as (select id from "Board" where id = $1 or ("parentBoardId" = $1 and "archivedAt" is null)),
                    last as (select distinct on ("boardId") "boardId", id from "Column" where "boardId" in (select id from g) order by "boardId", position desc)
               select t.title, t."dueDate" from "Task" t where t."boardId" in (select id from g) and not t."clientHidden" and t."archivedAt" is null and t."dueDate" is not null
               and t."columnId" not in (select id from last) order by t."dueDate" limit 1"#,
        ).bind(&id).fetch_optional(db).await?;
        let team: Vec<(String, String, Option<String>)> = sqlx::query_as(
            r#"select u.id, u.name, u."avatarVersion" from "User" u where u.active and u.role <> 'CLIENT' and exists(select 1 from "Task" t join "Board" x on x.id = t."boardId"
               where t."assigneeId" = u.id and (x.id = $1 or x."parentBoardId" = $1) and not t."clientHidden" and t."archivedAt" is null) order by u.name limit 4"#,
        ).bind(&id).fetch_all(db).await?;
        c["next"] = json!(next.map(|(t, d)| format!("{t} · {}", day(d))));
        c["team"] = json!(team.iter().map(|u| &u.1).collect::<Vec<_>>());
        c["teamPhotos"] = json!(team.iter().map(|u| crate::avatars::photo_url(&u.0, u.2.as_deref())).collect::<Vec<_>>());
    }
    Ok(Json(json!({ "company": COMPANY, "cards": cards })))
}

#[derive(sqlx::FromRow)]
struct TaskCard {
    id: String, title: String, priority: String, labels: Option<String>, #[sqlx(rename = "dueDate")] due_date: Option<NaiveDateTime>,
    waiting: bool, assignee: Option<String>, assignee_id: Option<String>, comments: i64, #[sqlx(rename = "checkDone")] check_done: i64, #[sqlx(rename = "checkTotal")] check_total: i64,
    #[sqlx(rename = "columnId")] column_id: String,
}

/// GET /api/portal/boards/{id} — one board shared with the organisation (404 otherwise), view and comment only.
pub async fn board(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    if !valid_id(&id) { return Err(ApiError::not_found("Not found")); }
    let b: Option<(String, String, String, Option<String>, Option<String>)> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b.color, p.id, p.name from "Board" b left join "Board" p on p.id = b."parentBoardId" where b.id = $2 and {SHARED}"#,
    )).bind(&me.org_id).bind(&id).fetch_optional(db).await?;
    let Some((bid, name, color, parent_id, parent_name)) = b else { return Err(ApiError::not_found("Not found")) };
    let subs: Vec<(String, String, String)> = sqlx::query_as(r#"select id, name, color from "Board" where "parentBoardId" = $1 and "archivedAt" is null order by position, "createdAt""#)
        .bind(parent_id.as_deref().unwrap_or(&bid)).fetch_all(db).await?;
    let cols: Vec<(String, String, String)> = sqlx::query_as(r#"select id, name, color from "Column" where "boardId" = $1 order by position"#).bind(&bid).fetch_all(db).await?;
    let task_sql = r#"select t.id, t.title, t.priority, t.labels, t."dueDate", t."clientReviewSince" is not null as waiting,
            case when a.role <> 'CLIENT' then a.name end as assignee, case when a.role <> 'CLIENT' then a.id end as assignee_id,
            (select count(*) from "Comment" c join "User" w on w.id = c."authorId" where c."taskId" = t.id and not c.internal and (w.role <> 'CLIENT' or w."clientOrgId" = $2)) as comments,
            (select count(*) from "ChecklistItem" k where k."taskId" = t.id and k.done) as "checkDone", (select count(*) from "ChecklistItem" k where k."taskId" = t.id) as "checkTotal", t."columnId"
        from "Task" t left join "User" a on a.id = t."assigneeId" where t."boardId" = $1 and not t."clientHidden" and t."archivedAt" is null order by t.position"#;
    let card = |t: &TaskCard, done: bool, sub: Option<Value>| json!({
        "id": t.id, "title": t.title, "priority": t.priority, "labels": t.labels, "due": t.due_date.map(|d| d.date().to_string()), "waiting": t.waiting,
        "assignee": t.assignee, "assigneeId": t.assignee_id, "comments": t.comments, "checkDone": t.check_done, "checkTotal": t.check_total, "done": done, "sub": sub,
    });
    let tasks: Vec<TaskCard> = sqlx::query_as(task_sql).bind(&bid).bind(&me.org_id).fetch_all(db).await?;
    let last = cols.len().saturating_sub(1);
    let mut columns: Vec<Value> = cols.iter().enumerate().map(|(i, (cid, cname, ccolor))| json!({
        "id": cid, "name": cname, "color": ccolor,
        "tasks": tasks.iter().filter(|t| &t.column_id == cid).map(|t| card(t, i == last && !cols.is_empty(), None)).collect::<Vec<_>>(),
    })).collect();
    // A main board merges its sub-boards' tasks into the matching column (same name, else by position).
    if parent_id.is_none() {
        for (sid, sname, scolor) in &subs {
            let scols: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "Column" where "boardId" = $1 order by position"#).bind(sid).fetch_all(db).await?;
            let stasks: Vec<TaskCard> = sqlx::query_as(task_sql).bind(sid).bind(&me.org_id).fetch_all(db).await?;
            let pill = json!({ "id": sid, "name": sname, "color": scolor });
            for (si, (scid, scname)) in scols.iter().enumerate() {
                let target = cols.iter().position(|c| c.1.eq_ignore_ascii_case(scname)).or(if columns.is_empty() { None } else { Some(si.min(columns.len() - 1)) });
                let Some(ti) = target else { continue };
                let done = si + 1 == scols.len();
                let add: Vec<Value> = stasks.iter().filter(|t| &t.column_id == scid).map(|t| card(t, done, Some(pill.clone()))).collect();
                if let Some(arr) = columns[ti]["tasks"].as_array_mut() { arr.extend(add); }
            }
        }
    }
    Ok(Json(json!({
        "id": bid, "name": parent_name.clone().unwrap_or(name), "color": color,
        "subBoards": subs.into_iter().map(|(i, n, c)| json!({ "id": i, "name": n, "color": c })).collect::<Vec<_>>(), "columns": columns,
    })))
}

/// A task a client may see: on a board shared with their organisation and not hidden from the client.
async fn shared_task(db: &sqlx::PgPool, me: &ClientMe, id: &str) -> Result<Option<(String, String, String, Option<String>, String, bool)>, ApiError> {
    if !valid_id(id) { return Ok(None); }
    Ok(sqlx::query_as(&format!(
        r#"select t.id, t.title, t."boardId", t."assigneeId", t."createdById", t."clientReviewSince" is not null from "Task" t join "Board" b on b.id = t."boardId"
           where t.id = $2 and not t."clientHidden" and t."archivedAt" is null and {SHARED}"#,
    )).bind(&me.org_id).bind(id).fetch_optional(db).await?)
}

async fn comments(db: &sqlx::PgPool, me: &ClientMe, task: &str) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String, NaiveDateTime, String, String, bool)> = sqlx::query_as(
        r#"select c.id, c.body, c."createdAt", u.id, u.name, u.role = 'CLIENT' from "Comment" c join "User" u on u.id = c."authorId"
           where c."taskId" = $1 and not c.internal and (u.role <> 'CLIENT' or u."clientOrgId" = $2) order by c."createdAt" limit 200"#,
    ).bind(task).bind(&me.org_id).fetch_all(db).await?;
    let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let mut files: HashMap<String, Vec<Value>> = HashMap::new();
    for (cid, fid, name, kind, size) in sqlx::query_as::<_, (String, String, String, String, i32)>(r#"select "commentId", id, name, kind, size from "CommentAttachment" where "commentId" = any($1) order by "createdAt""#)
        .bind(&ids).fetch_all(db).await? {
        files.entry(cid).or_default().push(json!({ "id": fid, "name": name, "kind": kind, "size": size, "href": format!("/api/boards/comment-files/{fid}") }));
    }
    Ok(rows.into_iter().map(|(id, body, at, uid, name, client)| json!({
        "id": id, "body": body, "at": at.and_utc().to_rfc3339(), "author": { "id": uid, "name": name, "isClient": client, "you": uid == me.id },
        "files": files.remove(&id).unwrap_or_default(),
    })).collect())
}

/// GET /api/portal/tasks/{id} — the read-only task drawer (client-safe fields; only comments shared with the client).
pub async fn task(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    limited(format!("portal:read:{}", me.id), 120, 60)?;
    let Some((tid, ..)) = shared_task(db, &me, &id).await? else { return Err(ApiError::not_found("This task isn’t available. It may have been moved or isn’t shared with you.")) };
    let t: (String, String, Option<String>, String, Option<NaiveDateTime>, Option<String>, bool, Option<String>, String, String, Option<String>, Option<String>) = sqlx::query_as(
        r#"select t."boardId", t.title, t.description, t.priority, t."dueDate", t.labels, t."clientReviewSince" is not null, t."clientNote", col.name, cb.name,
                  case when a.role <> 'CLIENT' then a.name end, case when a.role <> 'CLIENT' then a.id end
           from "Task" t join "Column" col on col.id = t."columnId" join "User" cb on cb.id = t."createdById" left join "User" a on a.id = t."assigneeId" where t.id = $1"#,
    ).bind(&tid).fetch_one(db).await?;
    let checklist: Vec<Value> = sqlx::query_as::<_, (String, String, bool)>(r#"select id, text, done from "ChecklistItem" where "taskId" = $1 order by position"#)
        .bind(&tid).fetch_all(db).await?.into_iter().map(|(i, x, d)| json!({ "id": i, "text": x, "done": d })).collect();
    Ok(Json(json!({
        "id": tid, "boardId": t.0, "title": t.1, "description": t.2, "priority": t.3, "due": t.4.map(|d| d.date().to_string()), "labels": t.5,
        "waiting": t.6, "clientNote": t.7, "status": t.8, "createdBy": t.9, "assignee": t.10, "assigneeId": t.11, "checklist": checklist, "comments": comments(db, &me, &tid).await?,
    })))
}

#[derive(Deserialize)]
pub struct CommentBody { body: String }

/// POST /api/portal/tasks/{id}/comments — clients may comment on any task shared with them (always visible to them).
pub async fn add_comment(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>, Json(b): Json<CommentBody>) -> ApiResult<Value> {
    let db = &state.db;
    limited(format!("portal:comment:{}", me.id), 20, 60)?;
    let text: String = b.body.trim().chars().take(5000).collect();
    if text.is_empty() { return Err(ApiError::bad("Write a comment first.")); }
    let Some((tid, title, board, assignee, creator, _)) = shared_task(db, &me, &id).await? else { return Err(ApiError::bad("This task isn’t shared with you.")) };
    let cid = util::new_id();
    sqlx::query(r#"insert into "Comment" (id, "taskId", "authorId", body, internal, "createdAt") values ($1, $2, $3, $4, false, $5)"#)
        .bind(&cid).bind(&tid).bind(&me.id).bind(&text).bind(util::now()).execute(db).await?;
    log_activity(db, &tid, &board, Some(&me.id), "COMMENTED", Some(json!({ "text": text.chars().take(80).collect::<String>(), "by": "client" }))).await?;
    notify(db, &[assignee, Some(creator)], Notify { kind: "COMMENT", title: format!("{} ({}) commented on “{title}”", me.name, me.org_name), body: Some(text.clone()),
        href: format!("/boards/{board}?task={tid}"), actor_name: Some(me.name.clone()) }, Some(&me.id)).await?;
    Ok(Json(json!({ "ok": "Comment added.", "comments": comments(db, &me, &tid).await? })))
}

async fn deliverable(db: &sqlx::PgPool, me: &ClientMe, id: &str) -> Result<Option<(String, String, String, Option<String>, String)>, ApiError> {
    limited(format!("portal:act:{}", me.id), 30, 600)?;
    Ok(shared_task(db, me, id).await?.filter(|t| t.5).map(|t| (t.0, t.1, t.2, t.3, t.4)))
}

/// POST /api/portal/tasks/{id}/approve — moves a waiting deliverable to its board's last column.
pub async fn approve(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let Some((tid, title, board, assignee, creator)) = deliverable(db, &me, &id).await? else { return Err(ApiError::bad(GONE)) };
    let done: Option<(String, String)> = sqlx::query_as(r#"select id, name from "Column" where "boardId" = $1 order by position desc limit 1"#).bind(&board).fetch_optional(db).await?;
    let Some((done_id, done_name)) = done else { return Err(ApiError::bad("This project can’t take approvals right now.")) };
    let (from,): (String,) = sqlx::query_as(r#"select c.name from "Task" t join "Column" c on c.id = t."columnId" where t.id = $1"#).bind(&tid).fetch_one(db).await?;
    let (last,): (Option<f64>,) = sqlx::query_as(r#"select max(position) from "Task" where "columnId" = $1"#).bind(&done_id).fetch_one(db).await?;
    // Atomic: only the first approval of a still-waiting task wins.
    let moved = sqlx::query(r#"update "Task" set "clientReviewSince" = null, "columnId" = $2, position = $3, "updatedAt" = $4 where id = $1 and "clientReviewSince" is not null"#)
        .bind(&tid).bind(&done_id).bind(last.unwrap_or(0.0) + 1000.0).bind(util::now()).execute(db).await?;
    if moved.rows_affected() != 1 { return Err(ApiError::bad(GONE)); }
    log_activity(db, &tid, &board, Some(&me.id), "MOVED", Some(json!({ "from": from, "to": done_name, "by": "client approval" }))).await?;
    sqlx::query(r#"insert into "ClientUpdate" (id, "clientOrgId", body, "createdById", "createdAt") values ($1, $2, $3, $4, $5)"#)
        .bind(util::new_id()).bind(&me.org_id).bind(format!("{} approved “{title}”", me.name)).bind(&me.id).bind(util::now()).execute(db).await?;
    notify(db, &[assignee, Some(creator)], Notify { kind: "COMPLETED", title: format!("{} ({}) approved “{title}”", me.name, me.org_name), body: Some(format!("Moved to {done_name}.")),
        href: format!("/boards/{board}?task={tid}"), actor_name: Some(me.name.clone()) }, None).await?;
    let (bname,): (String,) = sqlx::query_as(r#"select name from "Board" where id = $1"#).bind(&board).fetch_one(db).await?;
    audit(db, "DELIVERABLE_APPROVED", "APPROVALS", Some((&me.id, &me.name)), Some((&tid, &title)), Some(&format!("{} · {}", me.org_name, project_name(&bname, &me.org_name)))).await;
    Ok(Json(json!({ "ok": format!("Approved. “{title}” moved to {done_name}.") })))
}

#[derive(Deserialize)]
pub struct ChangesBody { note: String }

/// POST /api/portal/tasks/{id}/changes — the client's notes land on the task as a comment.
pub async fn request_changes(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>, Json(b): Json<ChangesBody>) -> ApiResult<Value> {
    let db = &state.db;
    let text: String = b.note.trim().chars().take(1000).collect();
    if text.chars().count() < 3 { return Err(ApiError::bad("Tell the team what to change.")); }
    let Some((tid, title, board, assignee, creator)) = deliverable(db, &me, &id).await? else { return Err(ApiError::bad(GONE)) };
    let cleared = sqlx::query(r#"update "Task" set "clientReviewSince" = null where id = $1 and "clientReviewSince" is not null"#).bind(&tid).execute(db).await?;
    if cleared.rows_affected() != 1 { return Err(ApiError::bad(GONE)); }
    sqlx::query(r#"insert into "Comment" (id, "taskId", "authorId", body, internal, "createdAt") values ($1, $2, $3, $4, false, $5)"#)
        .bind(util::new_id()).bind(&tid).bind(&me.id).bind(format!("Changes requested by {} ({}): {text}", me.name, me.org_name)).bind(util::now()).execute(db).await?;
    log_activity(db, &tid, &board, Some(&me.id), "COMMENTED", Some(json!({ "by": "client", "kind": "changes requested" }))).await?;
    sqlx::query(r#"insert into "ClientUpdate" (id, "clientOrgId", body, "createdById", "createdAt") values ($1, $2, $3, $4, $5)"#)
        .bind(util::new_id()).bind(&me.org_id).bind(format!("{} requested changes to “{title}”", me.name)).bind(&me.id).bind(util::now()).execute(db).await?;
    notify(db, &[assignee, Some(creator)], Notify { kind: "COMMENT", title: format!("{} ({}) requested changes to “{title}”", me.name, me.org_name), body: Some(text),
        href: format!("/boards/{board}?task={tid}"), actor_name: Some(me.name.clone()) }, None).await?;
    audit(db, "DELIVERABLE_CHANGES_REQUESTED", "APPROVALS", Some((&me.id, &me.name)), Some((&tid, &title)), Some(&me.org_name)).await;
    Ok(Json(json!({ "ok": "Thanks — the team has your notes." })))
}

/// GET /api/portal/invoices — the organisation's sent and paid invoices.
pub async fn invoices(State(state): State<Shared>, me: ClientMe) -> ApiResult<Value> {
    let db = &state.db;
    if !crate::finance::invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    let rows = invoice_rows(db, &me).await?;
    let (open, cur, due) = open_summary(&rows);
    let issuer: Option<(String,)> = sqlx::query_as(r#"select t.name from "ClientOrg" o join "Client" c on c.id = o."financeClientId" join "TradingName" t on t.id = c."tradingNameId" where o.id = $1"#)
        .bind(&me.org_id).fetch_optional(db).await?;
    let names: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "Board" where "clientOrgId" = $1"#).bind(&me.org_id).fetch_all(db).await?
        .into_iter().map(|(i, n)| (i, project_name(&n, &me.org_name))).collect();
    let next = open.iter().min_by_key(|r| r.due_date).map(|r| day(r.due_date));
    let intro = format!("Invoices from {COMPANY} to {}.{}", me.org_name, issuer.filter(|i| i.0 != COMPANY).map(|i| format!(" The documents are issued as {}.", i.0)).unwrap_or_default());
    Ok(Json(json!({
        "intro": intro, "due": fm::money(due, &cur, false),
        "dueSub": if open.is_empty() { "Nothing due".to_string() } else { format!("{} invoice{} · due {}", open.len(), if open.len() == 1 { "" } else { "s" }, next.unwrap_or_default()) },
        "rows": rows.iter().map(|r| {
            let what = [r.board_id.as_ref().and_then(|b| names.get(b).cloned()), r.period_label.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let (tag, label) = if r.status == "PAID" { ("tag-done", format!("Paid{}", r.paid_at.map(|d| format!(" {}", day(d))).unwrap_or_default())) }
                else if overdue(r) { ("tag-delayed", format!("Overdue · {}", day(r.due_date))) } else { ("tag-warning", format!("Due {}", day(r.due_date))) };
            json!({ "id": r.id, "number": r.number, "amount": fm::money(r.total_cents as i64, &r.currency, false), "what": what, "tag": tag, "label": label, "paid": r.status == "PAID" })
        }).collect::<Vec<_>>(),
    })))
}

/// GET /api/portal/contracts — contracts addressed to this person (by account or email).
pub async fn contracts(State(state): State<Shared>, me: ClientMe) -> ApiResult<Value> {
    let db = &state.db;
    let rows: Vec<(String, String, String, Option<NaiveDateTime>, String, String, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<String>, String)> = sqlx::query_as(
        r#"select s.id, s.token, s.status, s."signedAt", c.id, c.title, c."sentAt", c."completedAt", c."finalPdfHash", c.status || '|' || u.name
           from "Signer" s join "Contract" c on c.id = s."contractId" join "User" u on u.id = c."createdById"
           where (s."userId" = $1 or lower(s.email) = lower($2)) and c.status in ('SENT', 'COMPLETED', 'DECLINED') order by c."sentAt" desc nulls last limit 200"#,
    ).bind(&me.id).bind(&me.email).fetch_all(db).await?;
    let mut seen = std::collections::HashSet::new();
    let (mut to_sign, mut rest) = (vec![], vec![]);
    for (id, token, sstatus, signed, cid, title, sent, completed, pdf, cs) in rows {
        if !seen.insert(cid) { continue; }
        let (cstatus, by) = cs.split_once('|').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
        let status = if cstatus == "COMPLETED" { "SIGNED" } else if cstatus == "DECLINED" || sstatus == "DECLINED" { "DECLINED" } else if sstatus == "SIGNED" { "WAITING" } else { "TO_SIGN" };
        let at = match status { "SIGNED" => completed, "WAITING" => signed, _ => sent }.map(day).unwrap_or_default();
        let v = json!({ "id": id, "title": title, "status": status,
            "sub": match status { "TO_SIGN" => format!("Sent {at} by {by} · sign with an email code"), "SIGNED" => format!("Signed {at} · sealed PDF"), "WAITING" => format!("You signed {at} · waiting for the other signers"), _ => "Declined".into() },
            "signHref": (status == "TO_SIGN").then(|| format!("/sign/{token}")), "pdfHref": (status == "SIGNED" && pdf.is_some()).then(|| format!("/api/sign/{token}/pdf")) });
        if status == "TO_SIGN" { to_sign.push(v) } else { rest.push(v) }
    }
    Ok(Json(json!({ "intro": format!("Agreements between {} and {COMPANY}.", me.org_name.trim_end_matches('.')), "toSign": to_sign, "rest": rest })))
}

/// GET /api/portal/invoices/{id}/pdf — only the organisation's own SENT or PAID invoices (inline; ?download=1 saves it).
pub async fn invoice_pdf(State(state): State<Shared>, me: ClientMe, Path(id): Path<String>, axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let db = &state.db;
    if !crate::finance::invoicing_on(db).await? || !valid_id(&id) { return Err(ApiError::not_found("Not found")); }
    limited(format!("invoice-pdf:{}:{id}", me.id), 30, 60)?;
    let (ok,): (bool,) = sqlx::query_as(r#"select exists(select 1 from "Invoice" i join "ClientOrg" o on o."financeClientId" = i."clientId" where i.id = $1 and o.id = $2 and i.status in ('SENT', 'PAID'))"#)
        .bind(&id).bind(&me.org_id).fetch_one(db).await?;
    if !ok { return Err(ApiError::not_found("Not found")); }
    let inv = crate::finance::load_invoice(db, &id).await?.ok_or_else(|| ApiError::not_found("Not found"))?;
    let bytes = crate::finance::pdf::invoice_pdf(db, &inv, &inv.inv.status.clone()).await?;
    let name: String = format!("{}.pdf", inv.inv.number).chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
    let download = q.get("download").map(String::as_str) == Some("1");
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/pdf".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("{}; filename=\"{name}\"", if download { "attachment" } else { "inline" })),
            (axum::http::header::CACHE_CONTROL, "private, no-store".to_string()),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    ).into_response())
}
