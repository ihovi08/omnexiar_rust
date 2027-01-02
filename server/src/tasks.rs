//! The task panel: details, edits with history, checklist, comments, archive, trash and the task timer.
//! Ported from src/lib/actions/boards.ts, board-settings.ts (custom field values) and time.ts (start/stop timer).
use crate::automations::{self, Event};
use crate::boards::{access, assert_edit, load_board, Access, BoardRow};
use crate::shared::{self, log_activity, notify, Notify};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Map, Value};

const PRIORITIES: [&str; 4] = ["LOW", "MEDIUM", "HIGH", "URGENT"];
const REACTIONS: [&str; 6] = ["👍", "👀", "🎉", "✅", "❤️", "😄"];
const TRASH_DAYS: i64 = 30;

fn iso(d: Option<NaiveDateTime>) -> Value {
    d.map(|d| Value::String(d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())).unwrap_or(Value::Null)
}

async fn task_board(state: &Shared, task_id: &str) -> Result<BoardRow, ApiError> {
    let b: (String,) = sqlx::query_as(r#"select "boardId" from "Task" where id = $1"#)
        .bind(task_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Task not found"))?;
    load_board(state, &b.0).await?.ok_or_else(|| ApiError::not_found("Board not found"))
}

async fn assert_view(state: &Shared, me: &Me, b: &BoardRow) -> Result<(), ApiError> {
    if access(state, me, b).await? == Access::None {
        return Err(ApiError::not_found("Task not found"));
    }
    Ok(())
}

/// Name of the client organisation a board (or its project) is shared with.
async fn shared_with(state: &Shared, b: &BoardRow) -> Result<Option<(String, String)>, ApiError> {
    Ok(sqlx::query_as(
        r#"select o.id, o.name from "Board" b left join "Board" p on p.id = b."parentBoardId"
           join "ClientOrg" o on o.id = coalesce(b."clientOrgId", p."clientOrgId") where b.id = $1"#,
    )
    .bind(&b.id)
    .fetch_optional(&state.db)
    .await?)
}

// ---------- detail ----------

pub async fn detail(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    let acc = access(&state, &me, &b).await?;
    if acc == Access::None {
        return Err(ApiError::not_found("Task not found"));
    }
    type Row = (String, String, Option<String>, String, String, String, String, Option<String>, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<i32>, Option<String>, Option<String>, bool, Option<NaiveDateTime>);
    let t: Row = sqlx::query_as(
        r#"select t.id, t.title, t.description, t."columnId", c.name, u.name, t.priority, t."assigneeId", t."dueDate", t."startDate",
           t."estimateMinutes", t.labels, t."statusNote", t."clientHidden", t."archivedAt"
           from "Task" t join "Column" c on c.id = t."columnId" join "User" u on u.id = t."createdById" where t.id = $1"#,
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    let checklist: Vec<(String, String, bool)> = sqlx::query_as(r#"select id, text, done from "ChecklistItem" where "taskId" = $1 order by position"#)
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    type C = (String, String, String, String, String, NaiveDateTime, bool, Option<String>, Option<NaiveDateTime>, Option<NaiveDateTime>);
    let comments: Vec<C> = sqlx::query_as(
        r#"select c.id, c."authorId", a.name, a.role, c.body, c."createdAt", c.internal, c."parentId", c."resolvedAt", c."editedAt"
           from "Comment" c join "User" a on a.id = c."authorId" where c."taskId" = $1 order by c."createdAt""#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let reactions: Vec<(String, String, String)> = sqlx::query_as(
        r#"select r."commentId", r."userId", r.emoji from "CommentReaction" r join "Comment" c on c.id = r."commentId" where c."taskId" = $1"#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let files: Vec<(String, Option<String>, String, String, String, i32)> = sqlx::query_as(
        r#"select id, "commentId", name, mime, kind, size from "CommentAttachment" where "taskId" = $1 and "commentId" is not null order by "createdAt""#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let comments: Vec<Value> = comments
        .into_iter()
        .map(|(cid, author_id, author, role, body, at, internal, parent, resolved, edited)| {
            let rs: Vec<Value> = reactions.iter().filter(|r| r.0 == cid).map(|r| json!({ "userId": r.1, "emoji": r.2 })).collect();
            let fs: Vec<Value> = files
                .iter()
                .filter(|f| f.1.as_deref() == Some(cid.as_str()))
                .map(|f| json!({ "id": f.0, "name": f.2, "mime": f.3, "kind": f.4, "size": f.5 }))
                .collect();
            json!({ "id": cid, "authorId": author_id, "author": author, "authorRole": role, "body": body, "createdAt": iso(Some(at)), "internal": internal,
                    "parentId": parent, "resolvedAt": iso(resolved), "editedAt": iso(edited), "reactions": rs, "attachments": fs })
        })
        .collect();
    type E = (String, String, NaiveDateTime, Option<NaiveDateTime>, i32, String);
    let entries: Vec<E> = sqlx::query_as(
        r#"select e.id, u.name, e."startedAt", e."endedAt", e."durationSec", e.source from "TimeEntry" e join "User" u on u.id = e."userId"
           where e."taskId" = $1 order by e."startedAt" desc limit 100"#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let rows: Vec<(String, Option<String>, String, Option<String>, NaiveDateTime)> = sqlx::query_as(
        r#"select a.id, u.name, a.type, a.data, a."createdAt" from "TaskActivity" a left join "User" u on u.id = a."actorId"
           where a."taskId" = $1 order by a."createdAt" desc limit 200"#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    // Same feed as getTaskActivity: history rows plus timer starts and logged time, newest first.
    let mut activity: Vec<(NaiveDateTime, Value)> = rows
        .into_iter()
        .map(|(aid, actor, kind, data, at)| {
            let actor = if kind == "AUTOMATION" { "Automation".to_string() } else { actor.unwrap_or("Someone".into()) };
            let feed = if kind == "COMMENTED" { "comment" } else { "change" };
            (at, json!({ "id": aid, "actor": actor, "kind": feed, "type": kind, "data": data.and_then(|d| serde_json::from_str::<Value>(&d).ok()), "at": iso(Some(at)) }))
        })
        .collect();
    for (eid, user, s, e, d, src) in &entries {
        if src == "MANUAL" {
            let at = e.unwrap_or(*s);
            activity.push((at, json!({ "id": format!("{eid}:m"), "actor": user, "kind": "time", "type": "LOGGED", "data": { "sec": d, "how": "manual entry" }, "at": iso(Some(at)) })));
            continue;
        }
        activity.push((*s, json!({ "id": format!("{eid}:s"), "actor": user, "kind": "time", "type": "TIMER_STARTED", "data": null, "at": iso(Some(*s)) })));
        if let Some(end) = e {
            activity.push((*end, json!({ "id": format!("{eid}:e"), "actor": user, "kind": "time", "type": "LOGGED", "data": { "sec": d, "how": "timer" }, "at": iso(Some(*end)) })));
        }
    }
    activity.sort_by(|a, b| b.0.cmp(&a.0));
    let activity: Vec<Value> = activity.into_iter().map(|a| a.1).collect();
    let entries: Vec<Value> = entries
        .into_iter()
        .map(|(eid, user, s, e, d, src)| json!({ "id": eid, "user": user, "startedAt": iso(Some(s)), "endedAt": iso(e), "durationSec": d, "source": src }))
        .collect();
    let fields: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as(r#"select id, name, type, options from "BoardField" where "boardId" = $1 order by position, "createdAt""#)
            .bind(&b.id)
            .fetch_all(&state.db)
            .await?;
    let values: Vec<(String, String)> = sqlx::query_as(r#"select "fieldId", value from "TaskFieldValue" where "taskId" = $1"#)
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let fields: Vec<Value> = fields
        .into_iter()
        .map(|(fid, name, kind, opts)| {
            let options: Vec<String> = opts.and_then(|o| serde_json::from_str(&o).ok()).unwrap_or_default();
            let value = values.iter().find(|v| v.0 == fid).map(|v| v.1.clone()).unwrap_or_default();
            json!({ "id": fid, "name": name, "type": kind, "options": options, "value": value })
        })
        .collect();
    let columns: Vec<(String, String, String)> = sqlx::query_as(r#"select id, name, color from "Column" where "boardId" = $1 order by position"#)
        .bind(&b.id)
        .fetch_all(&state.db)
        .await?;
    let running: Option<(String, NaiveDateTime)> =
        sqlx::query_as(r#"select id, "startedAt" from "TimeEntry" where "userId" = $1 and "taskId" = $2 and "endedAt" is null limit 1"#)
            .bind(&me.id)
            .bind(&id)
            .fetch_optional(&state.db)
            .await?;
    let shared = shared_with(&state, &b).await?;
    // Who blocked it and when: the first "blocker set" since it was last cleared (editing the reason keeps the start).
    let blocked: Option<(Option<String>, NaiveDateTime)> = if t.12.as_deref().is_some_and(|n| !n.trim().is_empty()) {
        sqlx::query_as(
            r#"select u.name, a."createdAt" from "TaskActivity" a left join "User" u on u.id = a."actorId"
               where a."taskId" = $1 and a.type = 'BLOCKER' and (a.data::json->>'to') is not null
                 and a."createdAt" > coalesce((select max(c."createdAt") from "TaskActivity" c where c."taskId" = $1 and c.type = 'BLOCKER' and (c.data::json->>'to') is null), 'epoch'::timestamp)
               order by a."createdAt" asc limit 1"#,
        )
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
    } else {
        None
    };
    let parent_archived = match &b.parent_board_id {
        Some(p) => load_board(&state, p).await?.map(|p| p.archived_at.is_some()).unwrap_or(false),
        None => false,
    };
    Ok(Json(json!({
        "id": t.0, "title": t.1, "description": t.2, "columnId": t.3, "columnName": t.4, "createdBy": t.5, "priority": t.6,
        "assigneeId": t.7, "dueDate": iso(t.8), "startDate": iso(t.9), "estimateMinutes": t.10, "labels": t.11, "statusNote": t.12,
        "clientHidden": t.13, "archivedAt": iso(t.14), "boardId": b.id,
        "sharedWith": shared.map(|s| s.1),
        "canEdit": acc == Access::Edit && b.archived_at.is_none() && !parent_archived,
        "checklist": checklist.into_iter().map(|(i, text, done)| json!({ "id": i, "text": text, "done": done })).collect::<Vec<_>>(),
        "comments": comments, "timeEntries": entries, "activity": activity, "fields": fields,
        "columns": columns.into_iter().map(|(i, n, c)| json!({ "id": i, "name": n, "color": c })).collect::<Vec<_>>(),
        "runningSince": running.map(|r| iso(Some(r.1))),
        "blockedBy": blocked.as_ref().and_then(|b| b.0.clone()),
        "blockedAt": blocked.map(|b| iso(Some(b.1))),
        "me": me.id,
    })))
}

// ---------- edit ----------

/// Each key present = a change ("null" clears). Same limits as UpdateSchema.
pub async fn update(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(patch): Json<Map<String, Value>>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    type Before = (String, String, String, Option<String>, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<i32>, Option<String>, Option<String>, Option<String>, bool, String);
    let before: Before = sqlx::query_as(
        r#"select t."columnId", t.title, t.priority, t."assigneeId", t."dueDate", t."startDate", t."estimateMinutes", t.labels, t.description,
           t."statusNote", t."clientHidden", c.name from "Task" t join "Column" c on c.id = t."columnId" where t.id = $1"#,
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    let opt_str = |k: &str, max: usize| -> Result<Option<Option<String>>, ApiError> {
        match patch.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(s)) if s.chars().count() <= max => Ok(Some(Some(s.clone()))),
            Some(Value::String(_)) => Err(ApiError::bad(format!("{k} is too long"))),
            _ => Err(ApiError::bad("Invalid input")),
        }
    };
    let date = |k: &str| -> Result<Option<Option<NaiveDateTime>>, ApiError> {
        match opt_str(k, 40)? {
            None => Ok(None),
            Some(None) => Ok(Some(None)),
            Some(Some(s)) if s.is_empty() => Ok(Some(None)),
            Some(Some(s)) => chrono::DateTime::parse_from_rfc3339(&s)
                .map(|d| Some(Some(d.naive_utc())))
                .map_err(|_| ApiError::bad("Invalid date")),
        }
    };
    let title = match opt_str("title", 400)? {
        Some(Some(t)) => {
            let t = t.trim().to_string();
            if t.is_empty() || t.chars().count() > 200 {
                return Err(ApiError::bad("Give the task a title (up to 200 characters)"));
            }
            Some(t)
        }
        Some(None) => return Err(ApiError::bad("Give the task a title")),
        None => None,
    };
    let description = opt_str("description", 10000)?;
    let priority = match patch.get("priority") {
        None => None,
        Some(Value::String(p)) if PRIORITIES.contains(&p.as_str()) => Some(p.clone()),
        _ => return Err(ApiError::bad("Invalid priority")),
    };
    let assignee_id = opt_str("assigneeId", 40)?;
    let due = date("dueDate")?;
    let start = date("startDate")?;
    let estimate = match patch.get("estimateMinutes") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_i64() {
            Some(n) if (0..=100000).contains(&n) => Some(Some(n as i32)),
            _ => return Err(ApiError::bad("Enter 0 or more")),
        },
    };
    let labels = opt_str("labels", 200)?;
    let status_note = opt_str("statusNote", 500)?;
    let client_hidden = match patch.get("clientHidden") {
        None => None,
        Some(Value::Bool(v)) => Some(*v),
        _ => return Err(ApiError::bad("Invalid input")),
    };
    let column = match opt_str("columnId", 40)? {
        Some(Some(c)) if c != before.0 => {
            let col: Option<(String, String)> = sqlx::query_as(r#"select "boardId", name from "Column" where id = $1"#).bind(&c).fetch_optional(&state.db).await?;
            match col {
                Some((bid, name)) if bid == b.id => Some((c, name)),
                _ => return Err(ApiError::bad("That column isn't on this board.")),
            }
        }
        _ => None,
    };
    let assignee = match &assignee_id {
        Some(Some(a)) => {
            let u: Option<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = $1 and active and role <> 'CLIENT'"#)
                .bind(a)
                .fetch_optional(&state.db)
                .await?;
            Some(u.ok_or_else(|| ApiError::bad("Unknown assignee"))?)
        }
        _ => None,
    };
    let next_start = start.clone().unwrap_or(before.5);
    let next_due = due.clone().unwrap_or(before.4);
    if let (Some(s), Some(d)) = (next_start, next_due) {
        if s > d {
            return Err(ApiError::bad("The start date must be on or before the due date"));
        }
    }

    let mut tx = state.db.begin().await?;
    macro_rules! upd {
        ($col:expr, $val:expr) => {
            sqlx::query(&format!(r#"update "Task" set {} = $2, "updatedAt" = $3 where id = $1"#, $col)).bind(&id).bind($val).bind(util::now()).execute(&mut *tx).await?;
        };
    }
    if let Some(t) = &title { upd!("title", t); }
    if let Some(d) = &description { upd!("description", d); }
    if let Some(p) = &priority { upd!("priority", p); }
    if let Some(a) = &assignee_id { upd!(r#""assigneeId""#, a); }
    if let Some(d) = &due { upd!(r#""dueDate""#, d); }
    if let Some(s) = &start { upd!(r#""startDate""#, s); }
    if let Some(e) = &estimate { upd!(r#""estimateMinutes""#, e); }
    if let Some(l) = &labels { upd!("labels", l); }
    if let Some(n) = &status_note { upd!(r#""statusNote""#, n); }
    if let Some((c, _)) = &column { upd!(r#""columnId""#, c); }
    if let Some(h) = client_hidden {
        upd!(r#""clientHidden""#, h);
        // Hiding a task from the client also withdraws it from their approvals list.
        if h { upd!(r#""clientReviewSince""#, None::<NaiveDateTime>); }
    }

    // History + automation events for what actually changed.
    let mut events = vec![];
    let day = |d: &Option<NaiveDateTime>| d.map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string());
    let a = |kind: &str, data: Option<Value>| (kind.to_string(), data);
    let mut log = vec![];
    if let Some((c, name)) = &column {
        log.push(a("MOVED", Some(json!({ "from": before.11, "to": name }))));
        events.push(Event::Moved(c.clone()));
    }
    if let Some(a_id) = &assignee_id {
        if *a_id != before.3 {
            match &assignee {
                Some((_, name)) => {
                    log.push(a("ASSIGNED", Some(json!({ "to": name }))));
                    events.push(Event::Assigned);
                }
                None => log.push(a("UNASSIGNED", None)),
            }
        }
    }
    if let Some(p) = &priority {
        if *p != before.2 {
            log.push(a("PRIORITY", Some(json!({ "from": before.2, "to": p }))));
            events.push(Event::Priority(p.clone()));
        }
    }
    if let Some(d) = &due {
        if day(d) != day(&before.4) { log.push(a("DUE", Some(json!({ "to": day(d) })))); }
    }
    if let Some(s) = &start {
        if day(s) != day(&before.5) { log.push(a("START", Some(json!({ "to": day(s) })))); }
    }
    if let Some(e) = &estimate {
        if *e != before.6 { log.push(a("ESTIMATE", Some(json!({ "to": e })))); }
    }
    if let Some(t) = &title {
        if *t != before.1 { log.push(a("TITLE", Some(json!({ "from": before.1, "to": t })))); }
    }
    if let Some(l) = &labels {
        if *l != before.7 { log.push(a("LABELS", Some(json!({ "to": l })))); }
    }
    if let Some(d) = &description {
        if *d != before.8 { log.push(a("DESCRIPTION", None)); }
    }
    if let Some(h) = client_hidden {
        if h != before.10 { log.push(a("CLIENT_VISIBILITY", Some(json!({ "hidden": h })))); }
    }
    if let Some(n) = &status_note {
        if *n != before.9 {
            log.push(a("BLOCKER", Some(json!({ "to": n }))));
            if n.is_some() { events.push(Event::BlockerAdded); }
        }
    }
    for (kind, data) in log {
        log_activity(&mut *tx, &id, &b.id, Some(&me.id), &kind, data).await?;
    }
    tx.commit().await?;

    if let Some((uid, _)) = &assignee {
        if before.3.as_deref() != Some(uid) {
            let current: (String,) = sqlx::query_as(r#"select title from "Task" where id = $1"#).bind(&id).fetch_one(&state.db).await?;
            let n = Notify { kind: "ASSIGNED", title: format!("{} assigned you a task", me.name), body: Some(current.0), href: format!("/boards/{}?task={id}", b.id), actor_name: Some(me.name.clone()) };
            notify(&state.db, &[Some(uid.clone())], n, Some(&me.id)).await?;
        }
    }
    automations::run(&state.db, &id, &events, &me.id, &me.name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct FieldValue {
    value: Option<String>,
}

/// A board custom field's value on a task (setTaskFieldValue).
pub async fn set_field(State(state): State<Shared>, me: Me, Path((id, field_id)): Path<(String, String)>, Json(body): Json<FieldValue>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    let field: (String, String, Option<String>) = sqlx::query_as(r#"select id, type, options from "BoardField" where id = $1 and "boardId" = $2"#)
        .bind(&field_id)
        .bind(&b.id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::bad("That field no longer exists"))?;
    let v: String = body.value.unwrap_or_default().trim().chars().take(200).collect();
    if v.is_empty() {
        sqlx::query(r#"delete from "TaskFieldValue" where "taskId" = $1 and "fieldId" = $2"#).bind(&id).bind(&field.0).execute(&state.db).await?;
        return Ok(Json(json!({ "ok": true })));
    }
    match field.1.as_str() {
        "NUMBER" if v.parse::<f64>().map(|n| !n.is_finite()).unwrap_or(true) => return Err(ApiError::bad("Enter a number")),
        "DATE" if chrono::NaiveDate::parse_from_str(&v, "%Y-%m-%d").is_err() => return Err(ApiError::bad("Pick a date")),
        "SELECT" => {
            let opts: Vec<String> = field.2.and_then(|o| serde_json::from_str(&o).ok()).unwrap_or_default();
            if !opts.contains(&v) {
                return Err(ApiError::bad("Pick one of the options"));
            }
        }
        _ => {}
    }
    sqlx::query(
        r#"insert into "TaskFieldValue" ("taskId", "fieldId", value) values ($1, $2, $3)
           on conflict ("taskId", "fieldId") do update set value = excluded.value"#,
    )
    .bind(&id)
    .bind(&field.0)
    .bind(&v)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- checklist ----------

#[derive(Deserialize)]
pub struct Text {
    text: String,
}

pub async fn add_check(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(body): Json<Text>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    let t: String = body.text.trim().chars().take(300).collect();
    if t.is_empty() {
        return Ok(Json(json!({ "ok": true })));
    }
    let (max,): (Option<i32>,) = sqlx::query_as(r#"select max(position) from "ChecklistItem" where "taskId" = $1"#).bind(&id).fetch_one(&state.db).await?;
    sqlx::query(r#"insert into "ChecklistItem" (id, "taskId", text, done, position) values ($1, $2, $3, false, $4)"#)
        .bind(util::new_id())
        .bind(&id)
        .bind(&t)
        .bind(max.unwrap_or(-1) + 1)
        .execute(&state.db)
        .await?;
    let short: String = t.chars().take(120).collect();
    log_activity(&state.db, &id, &b.id, Some(&me.id), "CHECKLIST_ADDED", Some(json!({ "text": short }))).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Done {
    done: bool,
}

pub async fn toggle_check(State(state): State<Shared>, me: Me, Path(item): Path<String>, Json(body): Json<Done>) -> ApiResult<Value> {
    let (task_id, was, text): (String, bool, String) = sqlx::query_as(r#"select "taskId", done, text from "ChecklistItem" where id = $1"#)
        .bind(&item)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Checklist item not found"))?;
    let b = task_board(&state, &task_id).await?;
    assert_edit(&state, &me, &b).await?;
    sqlx::query(r#"update "ChecklistItem" set done = $2 where id = $1"#).bind(&item).bind(body.done).execute(&state.db).await?;
    if was != body.done {
        let short: String = text.chars().take(120).collect();
        log_activity(&state.db, &task_id, &b.id, Some(&me.id), if body.done { "CHECKED" } else { "UNCHECKED" }, Some(json!({ "text": short }))).await?;
        let (open,): (i64,) = sqlx::query_as(r#"select count(*) from "ChecklistItem" where "taskId" = $1 and not done"#).bind(&task_id).fetch_one(&state.db).await?;
        if body.done && open == 0 {
            automations::run(&state.db, &task_id, &[Event::ChecklistCompleted], &me.id, &me.name).await;
        }
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_check(State(state): State<Shared>, me: Me, Path(item): Path<String>) -> ApiResult<Value> {
    let Some((task_id, text)): Option<(String, String)> = sqlx::query_as(r#"select "taskId", text from "ChecklistItem" where id = $1"#)
        .bind(&item)
        .fetch_optional(&state.db)
        .await?
    else {
        return Ok(Json(json!({ "ok": true })));
    };
    let b = task_board(&state, &task_id).await?;
    assert_edit(&state, &me, &b).await?;
    sqlx::query(r#"delete from "ChecklistItem" where id = $1"#).bind(&item).execute(&state.db).await?;
    let short: String = text.chars().take(120).collect();
    log_activity(&state.db, &task_id, &b.id, Some(&me.id), "CHECKLIST_REMOVED", Some(json!({ "text": short }))).await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- archive / trash ----------

pub async fn archive(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    let (archived, column): (Option<NaiveDateTime>, String) =
        sqlx::query_as(r#"select t."archivedAt", c.name from "Task" t join "Column" c on c.id = t."columnId" where t.id = $1"#).bind(&id).fetch_one(&state.db).await?;
    if archived.is_none() {
        sqlx::query(r#"update "Task" set "archivedAt" = $2, "archivedById" = $3, "clientReviewSince" = null, "updatedAt" = $2 where id = $1"#)
            .bind(&id)
            .bind(util::now())
            .bind(&me.id)
            .execute(&state.db)
            .await?;
        log_activity(&state.db, &id, &b.id, Some(&me.id), "ARCHIVED", Some(json!({ "column": column }))).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn unarchive(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    let (archived, col_id, column): (Option<NaiveDateTime>, String, String) =
        sqlx::query_as(r#"select t."archivedAt", t."columnId", c.name from "Task" t join "Column" c on c.id = t."columnId" where t.id = $1"#)
            .bind(&id)
            .fetch_one(&state.db)
            .await?;
    if archived.is_some() {
        let (max,): (Option<f64>,) = sqlx::query_as(r#"select max(position) from "Task" where "columnId" = $1 and "archivedAt" is null"#).bind(&col_id).fetch_one(&state.db).await?;
        sqlx::query(r#"update "Task" set "archivedAt" = null, "archivedById" = null, position = $2, "updatedAt" = $3 where id = $1"#)
            .bind(&id)
            .bind(max.unwrap_or(0.0) + 1000.0)
            .bind(util::now())
            .execute(&state.db)
            .await?;
        log_activity(&state.db, &id, &b.id, Some(&me.id), "UNARCHIVED", Some(json!({ "column": column }))).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// The same row as Prisma would serialise it: dates as ISO strings with Z, so either app can restore the snapshot.
async fn rows_json(state: &Shared, sql: &str, id: &str, dates: &[&str]) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(Value,)> = sqlx::query_as(sql).bind(id).fetch_all(&state.db).await?;
    Ok(rows
        .into_iter()
        .map(|(mut v,)| {
            if let Value::Object(m) = &mut v {
                for k in dates {
                    if let Some(Value::String(s)) = m.get(*k) {
                        let fixed = if s.ends_with('Z') { s.clone() } else { format!("{s}Z") };
                        m.insert(k.to_string(), Value::String(fixed));
                    }
                }
            }
            v
        })
        .collect())
}

/// Delete = move to the board's Trash for 30 days (restorable). Returns the trash id for Undo.
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    let (created_by, assignee, title): (String, Option<String>, String) =
        sqlx::query_as(r#"select "createdById", "assigneeId", title from "Task" where id = $1"#).bind(&id).fetch_one(&state.db).await?;
    let allowed = me.id == created_by || assignee.as_deref() == Some(me.id.as_str()) || b.created_by_id == me.id || me.privileged();
    if !allowed {
        return Err(ApiError::forbidden("Only the task's creator or assignee, the board owner, or a manager can delete it"));
    }
    let task = rows_json(&state, r#"select row_to_json(t) from "Task" t where id = $1"#, &id, &["dueDate", "startDate", "clientReviewSince", "archivedAt", "createdAt", "updatedAt"]).await?;
    let checklist = rows_json(&state, r#"select row_to_json(c) from "ChecklistItem" c where "taskId" = $1 order by position"#, &id, &[]).await?;
    let mut comments = rows_json(&state, r#"select row_to_json(c) from "Comment" c where "taskId" = $1 order by "createdAt""#, &id, &["createdAt", "resolvedAt"]).await?;
    for c in comments.iter_mut() {
        let cid = c["id"].as_str().unwrap_or_default().to_string();
        let reactions: Vec<(String, String)> = sqlx::query_as(r#"select "userId", emoji from "CommentReaction" where "commentId" = $1"#).bind(&cid).fetch_all(&state.db).await?;
        let files: Vec<(String,)> = sqlx::query_as(r#"select id from "CommentAttachment" where "commentId" = $1"#).bind(&cid).fetch_all(&state.db).await?;
        c["reactions"] = json!(reactions.into_iter().map(|(u, e)| json!({ "userId": u, "emoji": e })).collect::<Vec<_>>());
        c["attachmentIds"] = json!(files.into_iter().map(|f| f.0).collect::<Vec<_>>());
    }
    let activity = rows_json(&state, r#"select row_to_json(a) from "TaskActivity" a where "taskId" = $1 order by "createdAt""#, &id, &["createdAt"]).await?;
    let field_values = rows_json(&state, r#"select json_build_object('fieldId', "fieldId", 'value', value) from "TaskFieldValue" where "taskId" = $1"#, &id, &[]).await?;
    let entries: Vec<(String,)> = sqlx::query_as(r#"select id from "TimeEntry" where "taskId" = $1"#).bind(&id).fetch_all(&state.db).await?;
    let snapshot = json!({ "task": task.first(), "checklist": checklist, "comments": comments, "activity": activity, "fieldValues": field_values });
    let trash_id = util::new_id();
    let mut tx = state.db.begin().await?;
    sqlx::query(r#"insert into "TrashedTask" (id, "taskId", "boardId", title, snapshot, "timeEntryIds", "deletedById", "deletedAt") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
        .bind(&trash_id)
        .bind(&id)
        .bind(&b.id)
        .bind(&title)
        .bind(snapshot.to_string())
        .bind(json!(entries.into_iter().map(|e| e.0).collect::<Vec<_>>()).to_string())
        .bind(&me.id)
        .bind(util::now())
        .execute(&mut *tx)
        .await?;
    sqlx::query(r#"delete from "Task" where id = $1"#).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "trashId": trash_id })))
}

pub async fn trash_list(State(state): State<Shared>, me: Me, Path(board_id): Path<String>) -> ApiResult<Value> {
    let b = load_board(&state, &board_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    assert_view(&state, &me, &b).await?;
    sqlx::query(r#"delete from "TrashedTask" where "deletedAt" < $1"#).bind(util::now() - chrono::Duration::days(TRASH_DAYS)).execute(&state.db).await?;
    let rows: Vec<(String, String, NaiveDateTime, Option<String>)> = sqlx::query_as(
        r#"select t.id, t.title, t."deletedAt", u.name from "TrashedTask" t left join "User" u on u.id = t."deletedById"
           where t."boardId" = $1 order by t."deletedAt" desc limit 200"#,
    )
    .bind(&board_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, title, at, by)| json!({ "id": id, "title": title, "deletedAt": iso(Some(at)),
            "purgeAt": iso(Some(at + chrono::Duration::days(TRASH_DAYS))), "deletedBy": by.unwrap_or("Someone".into()) }))
        .collect::<Vec<_>>())))
}

fn parse_iso(v: &Value) -> Option<NaiveDateTime> {
    let s = v.as_str()?;
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.naive_utc())
        .ok()
        .or_else(|| NaiveDateTime::parse_from_str(s.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S%.f").ok())
}

pub async fn restore(State(state): State<Shared>, me: Me, Path(trash_id): Path<String>) -> ApiResult<Value> {
    type T = (String, String, String, String, String, String, NaiveDateTime);
    let t: T = sqlx::query_as(r#"select id, "taskId", "boardId", snapshot, "timeEntryIds", "deletedById", "deletedAt" from "TrashedTask" where id = $1"#)
        .bind(&trash_id)
        .fetch_optional(&state.db)
        .await?
        .filter(|t: &T| t.6 >= util::now() - chrono::Duration::days(TRASH_DAYS))
        .ok_or_else(|| ApiError::bad("This task is no longer in the Trash"))?;
    let home = load_board(&state, &t.2).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    assert_edit(&state, &me, &home).await?;
    let snap: Value = serde_json::from_str(&t.3).map_err(|_| ApiError::bad("This task can't be restored"))?;
    let task = &snap["task"];
    let s = |v: &Value| v.as_str().map(|x| x.to_string());
    let allowed = [Some(t.5.clone()), s(&task["createdById"]), s(&task["assigneeId"]), Some(home.created_by_id.clone())].contains(&Some(me.id.clone())) || me.privileged();
    if !allowed {
        return Err(ApiError::forbidden("Only the person who deleted it, its creator or assignee, the board owner, or a manager can restore it"));
    }
    let exists: Option<(String,)> = sqlx::query_as(r#"select id from "Task" where id = $1"#).bind(&t.1).fetch_optional(&state.db).await?;
    if exists.is_some() {
        return Err(ApiError::bad("This task already exists"));
    }
    // A task deleted from a project (before boards) comes back on the project's first board.
    let mut board_id = t.2.clone();
    if home.parent_board_id.is_none() {
        let first: Option<(String,)> = sqlx::query_as(r#"select id from "Board" where "parentBoardId" = $1 and "archivedAt" is null order by position, "createdAt" limit 1"#)
            .bind(&t.2)
            .fetch_optional(&state.db)
            .await?;
        board_id = first.ok_or_else(|| ApiError::bad("Create a board in this project first, then restore the task there."))?.0;
    }
    let cols: Vec<(String,)> = sqlx::query_as(r#"select id from "Column" where "boardId" = $1 order by position"#).bind(&board_id).fetch_all(&state.db).await?;
    if cols.is_empty() {
        return Err(ApiError::bad("This board has no columns to restore into"));
    }
    let orig_col = s(&task["columnId"]).unwrap_or_default();
    let column_id = if cols.iter().any(|c| c.0 == orig_col) {
        orig_col
    } else {
        let m: Option<(String,)> = sqlx::query_as(r#"select o.id from "Column" o join "Column" p on p.name = o.name where p.id = $1 and o."boardId" = $2 limit 1"#)
            .bind(&orig_col)
            .bind(&board_id)
            .fetch_optional(&state.db)
            .await?;
        m.map(|m| m.0).unwrap_or(cols[0].0.clone())
    };
    let users: Vec<(String,)> = sqlx::query_as(r#"select id from "User""#).fetch_all(&state.db).await?;
    let known = |id: Option<String>| id.filter(|i| users.iter().any(|u| &u.0 == i));
    let mut tx = state.db.begin().await?;
    sqlx::query(
        r#"insert into "Task" (id, "boardId", "columnId", title, description, position, priority, "dueDate", "startDate", "estimateMinutes",
           labels, "statusNote", "assigneeId", "clientHidden", "createdById", "createdAt", "updatedAt")
           values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)"#,
    )
    .bind(&t.1)
    .bind(&board_id)
    .bind(&column_id)
    .bind(s(&task["title"]).unwrap_or_default())
    .bind(s(&task["description"]))
    .bind(task["position"].as_f64().unwrap_or(0.0))
    .bind(s(&task["priority"]).unwrap_or("MEDIUM".into()))
    .bind(parse_iso(&task["dueDate"]))
    .bind(parse_iso(&task["startDate"]))
    .bind(task["estimateMinutes"].as_i64().map(|n| n as i32))
    .bind(s(&task["labels"]))
    .bind(s(&task["statusNote"]))
    .bind(known(s(&task["assigneeId"])))
    .bind(task["clientHidden"].as_bool().unwrap_or(false))
    .bind(known(s(&task["createdById"])).unwrap_or(me.id.clone()))
    .bind(parse_iso(&task["createdAt"]).unwrap_or(util::now()))
    .bind(util::now())
    .execute(&mut *tx)
    .await?;
    for c in snap["checklist"].as_array().into_iter().flatten() {
        sqlx::query(r#"insert into "ChecklistItem" (id, "taskId", text, done, position) values ($1, $2, $3, $4, $5)"#)
            .bind(util::new_id())
            .bind(&t.1)
            .bind(s(&c["text"]).unwrap_or_default())
            .bind(c["done"].as_bool().unwrap_or(false))
            .bind(c["position"].as_i64().unwrap_or(0) as i32)
            .execute(&mut *tx)
            .await?;
    }
    let comments: Vec<&Value> = snap["comments"].as_array().into_iter().flatten().filter(|c| known(s(&c["authorId"])).is_some()).collect();
    let kept: Vec<String> = comments.iter().filter_map(|c| s(&c["id"])).collect();
    // Parents first, so replies can point at them.
    let mut ordered = comments.clone();
    ordered.sort_by_key(|c| c["parentId"].is_string());
    for c in &ordered {
        let parent = s(&c["parentId"]).filter(|p| kept.contains(p));
        sqlx::query(r#"insert into "Comment" (id, "taskId", "authorId", body, "createdAt", internal, "parentId", "resolvedAt", "resolvedById") values ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#)
            .bind(s(&c["id"]))
            .bind(&t.1)
            .bind(s(&c["authorId"]))
            .bind(s(&c["body"]).unwrap_or_default())
            .bind(parse_iso(&c["createdAt"]).unwrap_or(util::now()))
            .bind(c["internal"].as_bool().unwrap_or(true))
            .bind(parent)
            .bind(parse_iso(&c["resolvedAt"]))
            .bind(s(&c["resolvedById"]))
            .execute(&mut *tx)
            .await?;
        for r in c["reactions"].as_array().into_iter().flatten() {
            if known(s(&r["userId"])).is_some() {
                sqlx::query(r#"insert into "CommentReaction" ("commentId", "userId", emoji) values ($1, $2, $3) on conflict do nothing"#)
                    .bind(s(&c["id"]))
                    .bind(s(&r["userId"]))
                    .bind(s(&r["emoji"]))
                    .execute(&mut *tx)
                    .await?;
            }
        }
        let files: Vec<String> = c["attachmentIds"].as_array().into_iter().flatten().filter_map(|v| s(v)).collect();
        if !files.is_empty() {
            sqlx::query(r#"update "CommentAttachment" set "commentId" = $3 where id = any($1) and "taskId" = $2 and "commentId" is null"#)
                .bind(&files)
                .bind(&t.1)
                .bind(s(&c["id"]))
                .execute(&mut *tx)
                .await?;
        }
    }
    let fields: Vec<(String,)> = sqlx::query_as(r#"select id from "BoardField" where "boardId" = $1"#).bind(&board_id).fetch_all(&mut *tx).await?;
    for v in snap["fieldValues"].as_array().into_iter().flatten() {
        let fid = s(&v["fieldId"]).unwrap_or_default();
        if fields.iter().any(|f| f.0 == fid) {
            sqlx::query(r#"insert into "TaskFieldValue" ("taskId", "fieldId", value) values ($1, $2, $3)"#)
                .bind(&t.1)
                .bind(&fid)
                .bind(s(&v["value"]).unwrap_or_default())
                .execute(&mut *tx)
                .await?;
        }
    }
    for a in snap["activity"].as_array().into_iter().flatten() {
        sqlx::query(r#"insert into "TaskActivity" (id, "taskId", "boardId", "actorId", type, data, "createdAt") values ($1, $2, $3, $4, $5, $6, $7)"#)
            .bind(s(&a["id"]).unwrap_or_else(util::new_id))
            .bind(&t.1)
            .bind(&board_id)
            .bind(known(s(&a["actorId"])))
            .bind(s(&a["type"]).unwrap_or_default())
            .bind(s(&a["data"]))
            .bind(parse_iso(&a["createdAt"]).unwrap_or(util::now()))
            .execute(&mut *tx)
            .await?;
    }
    log_activity(&mut *tx, &t.1, &board_id, Some(&me.id), "RESTORED", None).await?;
    let entry_ids: Vec<String> = serde_json::from_str(&t.4).unwrap_or_default();
    if !entry_ids.is_empty() {
        sqlx::query(r#"update "TimeEntry" set "taskId" = $2 where id = any($1) and "taskId" is null"#).bind(&entry_ids).bind(&t.1).execute(&mut *tx).await?;
    }
    sqlx::query(r#"delete from "TrashedTask" where id = $1"#).bind(&t.0).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "taskId": t.1, "boardId": board_id })))
}

// ---------- comments ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewComment {
    body: String,
    internal: Option<bool>,
    parent_id: Option<String>,
    /// Uploads from POST /api/boards/comment-files (up to 10), attached when the comment is posted.
    #[serde(default)]
    attachment_ids: Vec<String>,
}

/// Staff, or a client user when the comment is visible to their organisation.
async fn audience(state: &Shared, ids: Vec<Option<String>>, visible_org: Option<&str>) -> Result<Vec<String>, ApiError> {
    let want: Vec<String> = ids.into_iter().flatten().collect();
    if want.is_empty() {
        return Ok(vec![]);
    }
    let users: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, role, "clientOrgId" from "User" where id = any($1)"#).bind(&want).fetch_all(&state.db).await?;
    Ok(users.into_iter().filter(|(_, role, org)| role != "CLIENT" || (visible_org.is_some() && org.as_deref() == visible_org)).map(|u| u.0).collect())
}

pub async fn add_comment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(body): Json<NewComment>) -> ApiResult<Value> {
    if body.body.chars().count() > 5000 {
        return Err(ApiError::bad("Keep the comment to 5,000 characters or fewer"));
    }
    if body.attachment_ids.len() > 10 || body.attachment_ids.iter().any(|a| a.len() > 40) {
        return Err(ApiError::bad("Invalid input"));
    }
    let files = body.attachment_ids.clone();
    let text = body.body.trim().to_string();
    if text.is_empty() && files.is_empty() {
        return Ok(Json(json!({ "ok": true })));
    }
    let b = task_board(&state, &id).await?;
    assert_view(&state, &me, &b).await?;
    let (title, assignee, creator, hidden): (String, Option<String>, String, bool) =
        sqlx::query_as(r#"select title, "assigneeId", "createdById", "clientHidden" from "Task" where id = $1"#).bind(&id).fetch_one(&state.db).await?;
    let parent: Option<(String, Option<String>, String)> = match &body.parent_id {
        Some(p) => Some(
            sqlx::query_as(r#"select id, "parentId", "authorId" from "Comment" where id = $1 and "taskId" = $2"#)
                .bind(p)
                .bind(&id)
                .fetch_optional(&state.db)
                .await?
                .ok_or_else(|| ApiError::bad("That comment no longer exists"))?,
        ),
        None => None,
    };
    let org = shared_with(&state, &b).await?;
    let internal = !(org.is_some() && body.internal == Some(false));
    let comment_id = util::new_id();
    sqlx::query(r#"insert into "Comment" (id, "taskId", "authorId", body, "createdAt", internal, "parentId") values ($1, $2, $3, $4, $5, $6, $7)"#)
        .bind(&comment_id)
        .bind(&id)
        .bind(&me.id)
        .bind(&text)
        .bind(util::now())
        .bind(internal)
        .bind(parent.as_ref().map(|p| p.1.clone().unwrap_or(p.0.clone())))
        .execute(&state.db)
        .await?;
    if !files.is_empty() {
        sqlx::query(r#"update "CommentAttachment" set "commentId" = $4 where id = any($1) and "taskId" = $2 and "uploaderId" = $3 and "commentId" is null"#)
            .bind(&files).bind(&id).bind(&me.id).bind(&comment_id).execute(&state.db).await?;
    }
    let text = if text.is_empty() { format!("{} file{} attached", files.len(), if files.len() == 1 { "" } else { "s" }) } else { text };
    let href = format!("/boards/{}?task={id}", b.id);
    let visible_org = if !internal && !hidden && b.archived_at.is_none() { org.as_ref().map(|o| o.0.as_str()) } else { None };
    let mentioned = audience(&state, shared::mentioned_user_ids(&state.db, &text).await?.into_iter().map(Some).collect(), visible_org).await?;
    let m: Vec<Option<String>> = mentioned.iter().cloned().map(Some).collect();
    notify(&state.db, &m, Notify { kind: "MENTION", title: format!("{} mentioned you on “{title}”", me.name), body: Some(text.clone()), href: href.clone(), actor_name: Some(me.name.clone()) }, Some(&me.id)).await?;
    let others = audience(&state, vec![assignee, Some(creator), parent.as_ref().map(|p| p.2.clone())], visible_org).await?;
    let others: Vec<Option<String>> = others.into_iter().filter(|o| !mentioned.contains(o)).map(Some).collect();
    let verb = if parent.is_some() { "replied on" } else { "commented on" };
    notify(&state.db, &others, Notify { kind: "COMMENT", title: format!("{} {verb} “{title}”", me.name), body: Some(text.clone()), href, actor_name: Some(me.name.clone()) }, Some(&me.id)).await?;
    let short: String = text.chars().take(80).collect();
    let data = if internal { json!({ "text": short }) } else { json!({ "text": short, "visible": true }) };
    log_activity(&state.db, &id, &b.id, Some(&me.id), "COMMENTED", Some(data)).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn comment_task(state: &Shared, me: &Me, comment: &str) -> Result<(String, Option<String>), ApiError> {
    let (cid, parent, task): (String, Option<String>, String) = sqlx::query_as(r#"select id, "parentId", "taskId" from "Comment" where id = $1"#)
        .bind(comment)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::bad("That comment no longer exists"))?;
    let b = task_board(state, &task).await?;
    assert_view(state, me, &b).await?;
    Ok((cid, parent))
}

#[derive(Deserialize)]
pub struct Resolved {
    resolved: bool,
}

pub async fn resolve_comment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(body): Json<Resolved>) -> ApiResult<Value> {
    let (cid, parent) = comment_task(&state, &me, &id).await?;
    let top = parent.unwrap_or(cid);
    if body.resolved {
        sqlx::query(r#"update "Comment" set "resolvedAt" = $2, "resolvedById" = $3 where id = $1"#).bind(&top).bind(util::now()).bind(&me.id).execute(&state.db).await?;
    } else {
        sqlx::query(r#"update "Comment" set "resolvedAt" = null, "resolvedById" = null where id = $1"#).bind(&top).execute(&state.db).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Emoji {
    emoji: String,
}

pub async fn react(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(body): Json<Emoji>) -> ApiResult<Value> {
    if !REACTIONS.contains(&body.emoji.as_str()) {
        return Err(ApiError::bad("Invalid reaction"));
    }
    let (cid, _) = comment_task(&state, &me, &id).await?;
    let r = sqlx::query(r#"delete from "CommentReaction" where "commentId" = $1 and "userId" = $2 and emoji = $3"#)
        .bind(&cid)
        .bind(&me.id)
        .bind(&body.emoji)
        .execute(&state.db)
        .await?;
    if r.rows_affected() == 0 {
        sqlx::query(r#"insert into "CommentReaction" ("commentId", "userId", emoji) values ($1, $2, $3)"#).bind(&cid).bind(&me.id).bind(&body.emoji).execute(&state.db).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------- timer ----------

pub async fn start_timer(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_view(&state, &me, &b).await?;
    // Only the person the task is assigned to tracks time on it.
    let (assignee,): (Option<String>,) = sqlx::query_as(r#"select "assigneeId" from "Task" where id = $1"#)
        .bind(&id)
        .fetch_one(&state.db)
        .await?;
    match assignee {
        Some(a) if a == me.id => {}
        Some(_) => return Err(ApiError::forbidden("Only the person this task is assigned to can track time on it")),
        // Unassigned: starting its timer makes it yours, if you can edit the board.
        None => {
            if assert_edit(&state, &me, &b).await.is_err() {
                return Err(ApiError::forbidden("Assign this task to yourself to track time on it"));
            }
            sqlx::query(r#"update "Task" set "assigneeId" = $1, "updatedAt" = $2 where id = $3 and "assigneeId" is null"#)
                .bind(&me.id)
                .bind(util::now())
                .bind(&id)
                .execute(&state.db)
                .await?;
        }
    }
    shared::assert_week_editable(&state.db, &me.id, util::now(), None).await?;
    shared::stop_running(&state.db, &me.id, None).await?;
    let rules = shared::time_rules(&state.db).await;
    sqlx::query(r#"insert into "TimeEntry" (id, "userId", "taskId", "startedAt", source, billable, "createdAt") values ($1, $2, $3, $4, 'TIMER', $5, $4)"#)
        .bind(util::new_id())
        .bind(&me.id)
        .bind(&id)
        .bind(util::now())
        .bind(rules.billable_default)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stop {
    stopped_at: Option<String>,
}

/// The body is optional: `{ stoppedAt }` when the browser stopped it earlier (e.g. idle detection).
pub async fn stop_timer(State(state): State<Shared>, me: Me, body: axum::body::Bytes) -> ApiResult<Value> {
    let body: Stop = serde_json::from_slice(&body).unwrap_or_default();
    let at = body.stopped_at.and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok()).map(|d| d.naive_utc());
    let saved = shared::stop_running(&state.db, &me.id, at).await?;
    Ok(Json(json!({ "ok": if saved { "Timer stopped" } else { "Timer under a minute was not saved" }, "saved": saved })))
}


// ───────────── comment edit / delete ─────────────

#[derive(Deserialize)]
pub struct EditComment {
    body: String,
}

/// The author's own comment: the text changes and it shows "edited".
pub async fn edit_comment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(body): Json<EditComment>) -> ApiResult<Value> {
    let text = body.body.trim().to_string();
    if text.is_empty() { return Err(ApiError::bad("Write something, or delete the comment")); }
    if text.chars().count() > 5000 { return Err(ApiError::bad("Keep the comment to 5,000 characters or fewer")); }
    let author: Option<(String,)> = sqlx::query_as(r#"select "authorId" from "Comment" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((author,)) = author else { return Err(ApiError::bad("That comment no longer exists")) };
    if author != me.id { return Err(ApiError::forbidden("You can only edit your own comments")); }
    comment_task(&state, &me, &id).await?;
    sqlx::query(r#"update "Comment" set body = $2, "editedAt" = $3 where id = $1"#).bind(&id).bind(&text).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

/// The author's own comment, when nobody has replied to it (a delete would take the replies with it).
pub async fn delete_comment(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let author: Option<(String,)> = sqlx::query_as(r#"select "authorId" from "Comment" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((author,)) = author else { return Ok(Json(json!({ "ok": true }))) };
    if author != me.id { return Err(ApiError::forbidden("You can only delete your own comments")); }
    comment_task(&state, &me, &id).await?;
    let (replies,): (i64,) = sqlx::query_as(r#"select count(*) from "Comment" where "parentId" = $1"#).bind(&id).fetch_one(&state.db).await?;
    if replies > 0 { return Err(ApiError::bad("This comment has replies, so it can't be deleted. Edit it instead.")); }
    sqlx::query(r#"delete from "Comment" where id = $1"#).bind(&id).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── duplicate / move to another board ─────────────

/// A copy in the same column, at the bottom: fields, checklist (not ticked) and custom fields; no comments or time.
pub async fn duplicate(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    type T = (String, String, Option<String>, String, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<i32>, Option<String>, bool, Option<String>, Option<NaiveDateTime>);
    let (column_id, title, description, priority, due, start, estimate, labels, hidden, assignee, archived): T = sqlx::query_as(
        r#"select "columnId", title, description, priority, "dueDate", "startDate", "estimateMinutes", labels, "clientHidden", "assigneeId", "archivedAt" from "Task" where id = $1"#,
    ).bind(&id).fetch_one(&state.db).await?;
    if archived.is_some() { return Err(ApiError::bad("This task is archived. Restore it first.")); }
    let copy_title: String = format!("{title} (copy)").chars().take(200).collect();
    let new_id = util::new_id();
    let now = util::now();
    let mut tx = state.db.begin().await?;
    let (max,): (Option<f64>,) = sqlx::query_as(r#"select max(position) from "Task" where "columnId" = $1"#).bind(&column_id).fetch_one(&mut *tx).await?;
    sqlx::query(
        r#"insert into "Task" (id, "boardId", "columnId", title, description, position, priority, "dueDate", "startDate", "estimateMinutes", labels,
             "clientHidden", "assigneeId", "createdById", "createdAt", "updatedAt")
           values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $15)"#,
    )
    .bind(&new_id).bind(&b.id).bind(&column_id).bind(&copy_title).bind(&description).bind(max.unwrap_or(0.0) + 1000.0).bind(&priority)
    .bind(due).bind(start).bind(estimate).bind(&labels).bind(hidden).bind(&assignee).bind(&me.id).bind(now)
    .execute(&mut *tx).await?;
    let items: Vec<(String, i32)> = sqlx::query_as(r#"select text, position from "ChecklistItem" where "taskId" = $1 order by position"#).bind(&id).fetch_all(&mut *tx).await?;
    for (text, pos) in items {
        sqlx::query(r#"insert into "ChecklistItem" (id, "taskId", text, done, position) values ($1, $2, $3, false, $4)"#)
            .bind(util::new_id()).bind(&new_id).bind(text).bind(pos).execute(&mut *tx).await?;
    }
    sqlx::query(r#"insert into "TaskFieldValue" ("taskId", "fieldId", value) select $2, "fieldId", value from "TaskFieldValue" where "taskId" = $1"#)
        .bind(&id).bind(&new_id).execute(&mut *tx).await?;
    let (column_name,): (String,) = sqlx::query_as(r#"select name from "Column" where id = $1"#).bind(&column_id).fetch_one(&mut *tx).await?;
    log_activity(&mut *tx, &new_id, &b.id, Some(&me.id), "CREATED", Some(json!({ "column": column_name }))).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "id": new_id, "boardId": b.id })))
}

/// Boards this task can move to: every open board (not a project) the person can edit, other than its own.
pub async fn move_targets(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = task_board(&state, &id).await?;
    assert_edit(&state, &me, &b).await?;
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        r#"select b.id, b.name, p.name from "Board" b left join "Board" p on p.id = b."parentBoardId"
           where b."parentBoardId" is not null and b."archivedAt" is null and b.id <> $1 order by p.name nulls last, b.name limit 300"#,
    ).bind(&b.id).fetch_all(&state.db).await?;
    let mut out = vec![];
    for (bid, name, project) in rows {
        let Some(board) = load_board(&state, &bid).await? else { continue };
        if assert_edit(&state, &me, &board).await.is_err() { continue; }
        out.push(json!({ "id": bid, "name": name, "project": project }));
    }
    Ok(Json(json!({ "boards": out })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveBoard {
    board_id: String,
}

/// Into the first column of another board, at the bottom. Custom field values belong to the old board and go.
pub async fn move_board(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(body): Json<MoveBoard>) -> ApiResult<Value> {
    let from = task_board(&state, &id).await?;
    assert_edit(&state, &me, &from).await?;
    if body.board_id == from.id { return Err(ApiError::bad("The task is already on that board")); }
    let to = load_board(&state, &body.board_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    if to.parent_board_id.is_none() { return Err(ApiError::bad("Choose a board, not a project")); }
    if to.archived_at.is_some() { return Err(ApiError::bad("That board is archived")); }
    assert_edit(&state, &me, &to).await?;
    let archived: (Option<NaiveDateTime>,) = sqlx::query_as(r#"select "archivedAt" from "Task" where id = $1"#).bind(&id).fetch_one(&state.db).await?;
    if archived.0.is_some() { return Err(ApiError::bad("This task is archived. Restore it first.")); }
    let first: Option<(String,)> = sqlx::query_as(r#"select id from "Column" where "boardId" = $1 order by position limit 1"#).bind(&to.id).fetch_optional(&state.db).await?;
    let Some((column_id,)) = first else { return Err(ApiError::bad("That board has no columns yet")) };
    let mut tx = state.db.begin().await?;
    let (max,): (Option<f64>,) = sqlx::query_as(r#"select max(position) from "Task" where "columnId" = $1"#).bind(&column_id).fetch_one(&mut *tx).await?;
    sqlx::query(r#"update "Task" set "boardId" = $2, "columnId" = $3, position = $4, "updatedAt" = $5 where id = $1"#)
        .bind(&id).bind(&to.id).bind(&column_id).bind(max.unwrap_or(0.0) + 1000.0).bind(util::now()).execute(&mut *tx).await?;
    sqlx::query(r#"delete from "TaskFieldValue" where "taskId" = $1"#).bind(&id).execute(&mut *tx).await?;
    log_activity(&mut *tx, &id, &to.id, Some(&me.id), "MOVED", Some(json!({ "from": from.name, "to": to.name }))).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "boardId": to.id })))
}
