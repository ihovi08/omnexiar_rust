//! Read models of the native app API, in the shapes of src/lib/queries.ts (getDashboard, getBoardData,
//! getTaskDetail, getTimesheet, getApprovals, getChannels, openChannel, listContracts, getContractDetail).
//! Access rules come from the Rust modules the web uses (boards::access, boards::VISIBLE, times::reviewable_ids,
//! chat::can_access), so the app and the web always agree on who sees what.
use super::{out, V1Err, R, V1};
use crate::boards::{access, load_board, Access, VISIBLE};
use crate::{util, ApiError, Shared};
use axum::extract::{Path, Query, State};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// A timestamp column as JSON: Prisma's `toISOString()` form.
fn iso(col: &str) -> String { format!(r#"to_char({col}, 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#) }
fn iso_t(t: NaiveDateTime) -> String { crate::chat::iso(t) }

/// The JSON of a query that returns one `(…)::text` value (or no row: null).
fn parse_json(raw: Option<Option<String>>) -> Value { raw.flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null) }

/// row_to_json() writes timestamps without a zone: give the named keys the `…Z` form Prisma sends.
fn fix_dates(v: &mut Value, keys: &[&str]) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if let (true, Value::String(s)) = (keys.contains(&k.as_str()), &*x) {
                    if let Ok(t) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") { *x = json!(iso_t(t)); }
                } else {
                    fix_dates(x, keys);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| fix_dates(x, keys)),
        _ => {}
    }
}
const DATE_KEYS: &[&str] = &["createdAt", "updatedAt", "dueDate", "startDate", "archivedAt", "clientReviewSince", "resolvedAt", "startedAt", "endedAt", "editedAt", "deletedAt"];

fn parse_iso(s: &Value) -> Option<NaiveDateTime> {
    s.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.naive_utc())
}

// ───────────── Dashboard ─────────────

/// deriveStatus(): one status per task.
fn derive_status(t: &Value, last_col: Option<&str>, now: NaiveDateTime) -> &'static str {
    if last_col.is_some() && t["columnId"].as_str() == last_col { return "DELIVERED"; }
    let note = t["statusNote"].as_str().is_some_and(|n| !n.trim().is_empty());
    if note || parse_iso(&t["dueDate"]).is_some_and(|d| d < now) { return "DELAYED"; }
    if t["assigneeId"].is_string() { "ASSIGNED" } else { "NEW" }
}

pub async fn dashboard(State(state): State<Shared>, u: V1) -> R {
    let sql = format!(
        r#"select coalesce(json_agg(x order by created), '[]')::text from (
            select b."createdAt" as created, json_build_object('id', b.id, 'name', b.name, 'color', b.color, 'createdById', b."createdById", 'parentBoardId', b."parentBoardId",
              'columns', (select coalesce(json_agg(c.id order by c.position), '[]') from "Column" c where c."boardId" = b.id),
              'tasks', (select coalesce(json_agg(json_build_object('id', t.id, 'title', t.title, 'columnId', t."columnId", 'assigneeId', t."assigneeId", 'statusNote', t."statusNote",
                   'dueDate', {due}, 'createdAt', {created}, 'updatedAt', {updated}, 'assignee', a.name,
                   'lastComment', (select cm.body from "Comment" cm where cm."taskId" = t.id order by cm."createdAt" desc limit 1)) order by t."createdAt"), '[]')
                 from "Task" t left join "User" a on a.id = t."assigneeId" where t."boardId" = b.id and t."archivedAt" is null)) as x
            from "Board" b where b."archivedAt" is null and {VISIBLE}) s"#,
        due = iso(r#"t."dueDate""#), created = iso(r#"t."createdAt""#), updated = iso(r#"t."updatedAt""#),
    );
    let boards = parse_json(sqlx::query_scalar::<_, Option<String>>(&sql).bind(&u.me.id).bind(u.me.privileged()).fetch_optional(&state.db).await?);
    let now = util::now();
    let mut counts: Map<String, Value> = ["NEW", "ASSIGNED", "DELIVERED", "DELAYED"].iter().map(|k| (k.to_string(), json!(0))).collect();
    let mut groups = vec![];
    for b in boards.as_array().cloned().unwrap_or_default() {
        let cols: Vec<String> = b["columns"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default();
        let last = cols.last().map(String::as_str);
        let tasks: Vec<Value> = b["tasks"].as_array().cloned().unwrap_or_default().into_iter().map(|t| {
            let status = derive_status(&t, last, now);
            counts[status] = json!(counts[status].as_i64().unwrap_or(0) + 1);
            let (created, updated) = (parse_iso(&t["createdAt"]), parse_iso(&t["updatedAt"]));
            let changed = matches!((created, updated), (Some(c), Some(u)) if (u - c).num_milliseconds() > 1000);
            let note = t["statusNote"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(String::from);
            let comment = note.map(Value::from).or_else(|| t["lastComment"].as_str().filter(|c| !c.is_empty()).map(Value::from)).unwrap_or(Value::Null);
            json!({
                "id": t["id"], "title": t["title"], "status": status, "entryDate": t["createdAt"],
                "lastUpdated": if changed { t["updatedAt"].clone() } else { Value::Null },
                "assignee": t["assignee"], "assignedToMe": t["assigneeId"].as_str() == Some(u.me.id.as_str()), "eta": t["dueDate"], "comment": comment,
            })
        }).collect();
        let sub = b["parentBoardId"].is_string();
        groups.push(json!({
            "id": b["id"], "name": b["name"], "color": b["color"], "firstColumnId": if sub { cols.first().map(|c| json!(c)).unwrap_or(Value::Null) } else { Value::Null },
            "tasks": tasks, "project": !sub, "canArchive": b["createdById"].as_str() == Some(u.me.id.as_str()) || u.me.privileged(),
        }));
    }
    let total: i64 = counts.values().filter_map(Value::as_i64).sum();
    out(json!({ "counts": counts, "total": total, "groups": groups }))
}

// ───────────── Boards ─────────────

pub async fn boards(State(state): State<Shared>, u: V1) -> R {
    let sql = format!(
        r#"select coalesce(json_agg(json_build_object('id', b.id, 'name', b.name, 'color', b.color, 'description', b.description, 'archived', b."archivedAt" is not null,
             'taskCount', (select count(*) from "Task" t where t."boardId" = b.id and t."archivedAt" is null)) order by b."createdAt"), '[]')::text
           from "Board" b where {VISIBLE}"#
    );
    let list = parse_json(sqlx::query_scalar::<_, Option<String>>(&sql).bind(&u.me.id).bind(u.me.privileged()).fetch_optional(&state.db).await?);
    out(json!({ "boards": list }))
}

fn card_sql() -> String {
    format!(
        r#"json_build_object('id', t.id, 'title', t.title, 'priority', t.priority, 'columnId', t."columnId", 'boardId', t."boardId", 'position', t.position,
          'dueDate', {due}, 'labels', t.labels,
          'assignee', case when a.id is null then null else json_build_object('id', a.id, 'name', a.name, 'avatarColor', a."avatarColor") end,
          'comments', (select count(*) from "Comment" c where c."taskId" = t.id),
          'checklistDone', (select count(*) from "ChecklistItem" i where i."taskId" = t.id and i.done),
          'checklistTotal', (select count(*) from "ChecklistItem" i where i."taskId" = t.id),
          'estimateMinutes', t."estimateMinutes", 'startDate', {start}, 'createdAt', {created}, 'blocked', coalesce(t."statusNote", '') <> '',
          'clientHidden', t."clientHidden", 'fields', coalesce((select json_object_agg(v."fieldId", v.value) from "TaskFieldValue" v where v."taskId" = t.id), '{{}}'::json),
          'archivedAt', {archived}, 'archivedById', t."archivedById")"#,
        due = iso(r#"t."dueDate""#), start = iso(r#"t."startDate""#), created = iso(r#"t."createdAt""#), archived = iso(r#"t."archivedAt""#),
    )
}

async fn cards(db: &sqlx::PgPool, filter: &str, bind: &[String], order: &str) -> Result<Vec<Value>, ApiError> {
    let sql = format!(r#"select coalesce(json_agg({} order by {order}), '[]')::text from "Task" t left join "User" a on a.id = t."assigneeId" where {filter}"#, card_sql());
    let v = parse_json(sqlx::query_scalar::<_, Option<String>>(&sql).bind(bind).fetch_optional(db).await?);
    Ok(v.as_array().cloned().unwrap_or_default())
}

/// matchColumn(): a sub-board task shows in the parent's column of the same name, else the one at the same position.
fn match_column(from: &[(String, String)], to: &[(String, String)], from_id: &str) -> Option<String> {
    if to.is_empty() { return None; }
    let src = from.iter().find(|c| c.0 == from_id);
    if let Some(m) = src.and_then(|s| to.iter().find(|c| c.1.trim().to_lowercase() == s.1.trim().to_lowercase())) { return Some(m.0.clone()); }
    let idx = from.iter().position(|c| c.0 == from_id).unwrap_or(0);
    Some(to[idx.min(to.len() - 1)].0.clone())
}

/// getBoardData(): a board with its columns and cards, sub-boards, milestones, fields and Archived column.
pub async fn board(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R {
    let db = &state.db;
    sqlx::query(r#"delete from "TrashedTask" where "deletedAt" < $1"#).bind(util::now() - Duration::days(30)).execute(db).await?;
    let Some(row) = load_board(&state, &id).await? else { return Err(V1Err::not_found()) };
    let acc = access(&state, &u.me, &row).await?;
    if acc == Access::None { return Err(V1Err::not_found()); }
    type B = (String, String, Option<String>, String, Option<String>, Option<i32>, Option<String>, Option<String>, Option<NaiveDateTime>, String);
    let (bid, name, description, color, client, budget, org, parent_id, archived_at, created_by): B = sqlx::query_as(
        r#"select id, name, description, color, client, "budgetHours", "clientOrgId", "parentBoardId", "archivedAt", "createdById" from "Board" where id = $1"#,
    ).bind(&id).fetch_one(db).await?;
    let columns: Vec<(String, String, String)> = sqlx::query_as(r#"select id, name, color from "Column" where "boardId" = $1 order by position"#).bind(&id).fetch_all(db).await?;
    let (automations, trash, members): (i64, i64, i64) = sqlx::query_as(
        r#"select (select count(*) from "BoardAutomation" where "boardId" = $1 and enabled), (select count(*) from "TrashedTask" where "boardId" = $1), (select count(*) from "BoardMember" where "boardId" = $1)"#,
    ).bind(&id).fetch_one(db).await?;
    let milestones: Vec<(String, String, NaiveDateTime)> = sqlx::query_as(r#"select id, title, date from "Milestone" where "boardId" = $1 order by date"#).bind(&id).fetch_all(db).await?;
    let fields: Vec<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, type, options from "BoardField" where "boardId" = $1 order by position, "createdAt""#).bind(&id).fetch_all(db).await?;

    let root = parent_id.clone().unwrap_or_else(|| bid.clone());
    type P = (String, String, Option<String>, String, Option<NaiveDateTime>, Option<String>);
    let parent: Option<P> = match &parent_id {
        Some(p) => sqlx::query_as(r#"select id, name, description, color, "archivedAt", "clientOrgId" from "Board" where id = $1"#).bind(p).fetch_optional(db).await?,
        None => None,
    };
    let subs_sql = format!(r#"select b.id, b.name, b.color from "Board" b where b."parentBoardId" = $3 and b."archivedAt" is null and {VISIBLE} order by b.position, b."createdAt""#);
    let subs: Vec<(String, String, String)> = sqlx::query_as(&subs_sql).bind(&u.me.id).bind(u.me.privileged()).bind(&root).fetch_all(db).await?;
    let sub_ids: Vec<String> = subs.iter().map(|s| s.0.clone()).collect();
    let sub_cols: Vec<(String, String, String)> = sqlx::query_as(r#"select "boardId", id, name from "Column" where "boardId" = any($1) order by position"#).bind(&sub_ids).fetch_all(db).await?;
    let fin: Option<(String, String)> = sqlx::query_as(
        r#"select c.id, c.name from "BoardFinance" f join "Client" c on c.id = f."clientId" where f."boardId" = any($1) limit 1"#,
    ).bind(vec![bid.clone(), root.clone()]).fetch_optional(db).await?;
    let org_id = org.clone().or_else(|| parent.as_ref().and_then(|p| p.5.clone()));
    let org_name: Option<String> = match &org_id { Some(o) => sqlx::query_scalar(r#"select name from "ClientOrg" where id = $1"#).bind(o).fetch_optional(db).await?, None => None };
    let client_crumb = match (&fin, &client) {
        (Some((cid, cname)), _) => json!({ "name": cname, "href": format!("/team/clients?client={cid}") }),
        (None, Some(c)) => json!({ "name": c, "href": "/boards/portfolio" }),
        _ => Value::Null,
    };
    let sub_counts: Vec<(String, String, i64)> = sqlx::query_as(r#"select "boardId", "columnId", count(*) from "Task" where "boardId" = any($1) and "archivedAt" is null group by 1, 2"#)
        .bind(&sub_ids).fetch_all(db).await?;
    let cols_of = |b: &str| sub_cols.iter().filter(|c| c.0 == b).map(|c| (c.1.clone(), c.2.clone())).collect::<Vec<_>>();
    let sub_pills: Vec<Value> = subs.iter().map(|(sid, sname, scolor)| {
        let last = cols_of(sid).last().map(|c| c.0.clone());
        let mine: Vec<&(String, String, i64)> = sub_counts.iter().filter(|c| c.0 == *sid).collect();
        json!({ "id": sid, "name": sname, "color": scolor, "total": mine.iter().map(|c| c.2).sum::<i64>(),
                "done": mine.iter().filter(|c| Some(&c.1) == last.as_ref()).map(|c| c.2).sum::<i64>() })
    }).collect();

    // Cards per column, with a parent's sub-board tasks merged in.
    let mut merged: HashMap<String, Vec<Value>> = columns.iter().map(|c| (c.0.clone(), vec![])).collect();
    for mut t in cards(db, r#"t."boardId" = any($1) and t."archivedAt" is null"#, &[bid.clone()], "t.position").await? {
        t["subBoard"] = Value::Null;
        if let Some(l) = t["columnId"].as_str().and_then(|c| merged.get_mut(c)) { l.push(t); }
    }
    if parent_id.is_none() && !subs.is_empty() {
        let parent_cols: Vec<(String, String)> = columns.iter().map(|c| (c.0.clone(), c.1.clone())).collect();
        for mut t in cards(db, r#"t."boardId" = any($1) and t."archivedAt" is null"#, &sub_ids, "t.position").await? {
            let sb = t["boardId"].as_str().unwrap_or_default().to_string();
            let Some(s) = subs.iter().find(|s| s.0 == sb) else { continue };
            if let Some(col) = match_column(&cols_of(&sb), &parent_cols, t["columnId"].as_str().unwrap_or_default()) {
                t["subBoard"] = json!({ "id": s.0, "name": s.1, "color": s.2 });
                if let Some(l) = merged.get_mut(&col) { l.push(t); }
            }
        }
        for l in merged.values_mut() { l.sort_by(|a, b| a["position"].as_f64().unwrap_or(0.0).total_cmp(&b["position"].as_f64().unwrap_or(0.0))); }
    }
    let archived = cards(db, r#"t."boardId" = any($1) and t."archivedAt" is not null"#, &[bid.clone()], r#"t."archivedAt" desc"#).await?;
    let archived: Vec<Value> = archived.into_iter().take(300).collect();
    let task_ids: Vec<String> = merged.values().flatten().chain(archived.iter()).filter_map(|t| t["id"].as_str().map(String::from)).collect();
    let sums: Vec<(String, i64)> = sqlx::query_as(r#"select "taskId", coalesce(sum("durationSec"), 0)::bigint from "TimeEntry" where "taskId" = any($1) and "endedAt" is not null group by 1"#)
        .bind(&task_ids).fetch_all(db).await?;
    let running: Vec<(String, NaiveDateTime, String)> = sqlx::query_as(r#"select "taskId", "startedAt", "userId" from "TimeEntry" where "taskId" = any($1) and "endedAt" is null"#)
        .bind(&task_ids).fetch_all(db).await?;
    let mut logged: HashMap<String, i64> = sums.into_iter().collect();
    let now = util::now();
    for r in &running { *logged.entry(r.0.clone()).or_default() += (now - r.1).num_seconds(); }
    let my_running = running.iter().find(|r| r.2 == u.me.id).map(|r| r.0.clone());
    let archiver_ids: Vec<String> = archived.iter().filter_map(|t| t["archivedById"].as_str().map(String::from)).collect();
    let archivers: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1)"#).bind(&archiver_ids).fetch_all(db).await?;

    let card = |t: &Value| -> Value {
        let mut c = t.clone();
        let tid = t["id"].as_str().unwrap_or_default();
        c["ownerName"] = t["assignee"].get("name").cloned().unwrap_or(Value::Null);
        c["loggedSec"] = json!(logged.get(tid).copied().unwrap_or(0));
        if let Some(m) = c.as_object_mut() { m.remove("boardId"); m.remove("archivedAt"); m.remove("archivedById"); }
        c
    };
    let columns_json: Vec<Value> = columns.iter().map(|(cid, cname, ccolor)| {
        let list = merged.get(cid).cloned().unwrap_or_default();
        json!({ "id": cid, "name": cname, "color": ccolor,
                "loggedSec": list.iter().map(|t| logged.get(t["id"].as_str().unwrap_or_default()).copied().unwrap_or(0)).sum::<i64>(),
                "tasks": list.iter().map(card).collect::<Vec<_>>() })
    }).collect();
    let archived_json: Vec<Value> = archived.iter().map(|t| {
        let mut x = t.clone();
        x["subBoard"] = Value::Null;
        let mut c = card(&x);
        c["archivedAt"] = t["archivedAt"].clone();
        c["archivedBy"] = t["archivedById"].as_str().and_then(|a| archivers.iter().find(|x| x.0 == a)).map(|x| json!(x.1)).unwrap_or(Value::Null);
        c
    }).collect();
    let board = json!({
        "id": bid, "name": name, "description": description, "color": color, "client": client, "budgetHours": budget,
        "activeAutomations": automations, "trashCount": trash, "sharedWith": org_name, "memberCount": members, "canEdit": acc == Access::Edit,
        "fields": fields.iter().map(|f| json!({ "id": f.0, "name": f.1, "type": f.2,
            "options": f.3.as_deref().and_then(|o| serde_json::from_str::<Value>(o).ok()).unwrap_or(json!([])) })).collect::<Vec<_>>(),
        "milestones": milestones.iter().map(|m| json!({ "id": m.0, "title": m.1, "date": iso_t(m.2) })).collect::<Vec<_>>(),
        "archivedAt": archived_at.map(iso_t), "parentArchived": parent.as_ref().is_some_and(|p| p.4.is_some()),
        "parent": parent.as_ref().map(|p| json!({ "id": p.0, "name": p.1, "description": p.2, "color": p.3 })),
        "subBoards": sub_pills, "subBoardIds": sub_ids, "clientCrumb": client_crumb,
        "columns": columns_json, "archivedTasks": archived_json,
    });
    out(json!({ "board": board, "myRunningTaskId": my_running, "canArchive": created_by == u.me.id || u.me.privileged(), "archived": archived_at.is_some() }))
}

// ───────────── Task detail (getTaskDetail + the route's extras) ─────────────

pub async fn task(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R {
    let db = &state.db;
    let id: String = id.chars().take(40).collect();
    let sql = format!(
        r#"select json_build_object(
            'task', row_to_json(t), 'column', json_build_object('name', col.name), 'createdBy', json_build_object('name', cb.name),
            'board', json_build_object('clientOrgId', b."clientOrgId", 'parent', case when p.id is null then null else json_build_object('clientOrgId', p."clientOrgId") end),
            'checklist', (select coalesce(json_agg(row_to_json(i) order by i.position), '[]') from "ChecklistItem" i where i."taskId" = t.id),
            'comments', (select coalesce(json_agg(to_jsonb(c) || jsonb_build_object(
                  'author', json_build_object('id', au.id, 'name', au.name, 'avatarColor', au."avatarColor", 'role', au.role),
                  'reactions', (select coalesce(json_agg(json_build_object('userId', r."userId", 'emoji', r.emoji)), '[]') from "CommentReaction" r where r."commentId" = c.id),
                  'attachments', (select coalesce(json_agg(json_build_object('id', f.id, 'name', f.name, 'mime', f.mime, 'kind', f.kind, 'size', f.size, 'createdAt', f."createdAt") order by f."createdAt"), '[]')
                                  from "CommentAttachment" f where f."commentId" = c.id)) order by c."createdAt"), '[]')
                from "Comment" c join "User" au on au.id = c."authorId" where c."taskId" = t.id),
            'fieldValues', (select coalesce(json_agg(json_build_object('fieldId', v."fieldId", 'value', v.value)), '[]') from "TaskFieldValue" v where v."taskId" = t.id),
            'timeEntries', (select coalesce(json_agg(e2.j order by e2."startedAt" desc), '[]') from (
                select e."startedAt", to_jsonb(e) || jsonb_build_object('user', json_build_object('id', eu.id, 'name', eu.name, 'avatarColor', eu."avatarColor")) as j
                from "TimeEntry" e join "User" eu on eu.id = e."userId" where e."taskId" = t.id order by e."startedAt" desc limit 50) e2)
          )::text
          from "Task" t join "Column" col on col.id = t."columnId" join "User" cb on cb.id = t."createdById" join "Board" b on b.id = t."boardId"
          left join "Board" p on p.id = b."parentBoardId" where t.id = $1"#
    );
    let mut d = parse_json(sqlx::query_scalar::<_, Option<String>>(&sql).bind(&id).fetch_optional(db).await?);
    if d.is_null() { return Err(V1Err::not_found()); }
    fix_dates(&mut d, DATE_KEYS);
    let board_id = d["task"]["boardId"].as_str().unwrap_or_default().to_string();
    let Some(b) = load_board(&state, &board_id).await? else { return Err(V1Err::not_found()) };
    let acc = access(&state, &u.me, &b).await?;
    if acc == Access::None { return Err(V1Err::not_found()); }
    let org = d["board"]["clientOrgId"].as_str().or_else(|| d["board"]["parent"]["clientOrgId"].as_str()).map(String::from);
    let shared: Option<String> = match &org { Some(o) => sqlx::query_scalar(r#"select name from "ClientOrg" where id = $1"#).bind(o).fetch_optional(db).await?, None => None };
    let fields: Vec<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, type, options from "BoardField" where "boardId" = $1 order by position, "createdAt""#).bind(&board_id).fetch_all(db).await?;
    let columns: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "Column" where "boardId" = $1 order by position"#).bind(&board_id).fetch_all(db).await?;
    let mut task = d["task"].as_object().cloned().unwrap_or_default();
    for k in ["column", "createdBy", "board", "checklist", "comments", "fieldValues", "timeEntries"] { task.insert(k.into(), d[k].clone()); }
    task.insert("sharedWith".into(), json!(shared));
    task.insert("canEdit".into(), json!(acc == Access::Edit));
    task.insert("fields".into(), json!(fields.iter().map(|f| json!({ "id": f.0, "name": f.1, "type": f.2,
        "options": f.3.as_deref().and_then(|o| serde_json::from_str::<Value>(o).ok()).unwrap_or(json!([])) })).collect::<Vec<_>>()));
    let now = util::now();
    let entries = d["timeEntries"].as_array().cloned().unwrap_or_default();
    let logged: i64 = entries.iter().map(|e| if e["endedAt"].is_null() { parse_iso(&e["startedAt"]).map(|s| (now - s).num_seconds()).unwrap_or(0) } else { e["durationSec"].as_i64().unwrap_or(0) }).sum();
    let running = entries.iter().any(|e| e["endedAt"].is_null() && e["user"]["id"].as_str() == Some(u.me.id.as_str()));
    out(json!({
        "task": task, "columns": columns.iter().map(|c| json!({ "id": c.0, "name": c.1 })).collect::<Vec<_>>(), "loggedSec": logged, "running": running,
    }))
}

// ───────────── Timesheet ─────────────

fn ymd(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }

/// getTimesheet(): one week of the person's (or, for a manager, a report's) time as grid rows and entries.
pub async fn timesheet(State(state): State<Shared>, u: V1, Query(q): Query<HashMap<String, String>>) -> R {
    use crate::shared::{local_date, local_midnight, period_start, week_start};
    let db = &state.db;
    let manager = u.me.privileged();
    let today = local_date(util::now());
    let day = q.get("week").and_then(|w| super::parse_ymd(w)).unwrap_or(today);
    let ws = week_start(day);
    let (from, to) = (local_midnight(ws), local_midnight(ws + Duration::days(7)));
    let reviewable = if manager { crate::times::reviewable_ids(&state, &u.me).await? } else { vec![] };
    let view_id = q.get("user").filter(|r| manager && reviewable.contains(r)).cloned().unwrap_or_else(|| u.me.id.clone());
    let view_name: String = sqlx::query_scalar(r#"select name from "User" where id = $1"#).bind(&view_id).fetch_one(db).await?;
    type E = (String, NaiveDateTime, Option<NaiveDateTime>, i32, String, bool, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let entries: Vec<E> = sqlx::query_as(
        r#"select e.id, e."startedAt", e."endedAt", e."durationSec", e.source, e.billable, e.note, t.id, t.title, b.name, b.color, p.name
           from "TimeEntry" e left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
           where e."userId" = $1 and e."startedAt" >= $2 and e."startedAt" < $3 order by e."startedAt""#,
    ).bind(&view_id).bind(from).bind(to).fetch_all(db).await?;
    let sheet: Option<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        r#"select s.id, s.status, s."reviewNote", r.name from "Timesheet" s left join "User" r on r.id = s."reviewedById" where s."userId" = $1 and s."weekStart" = $2"#,
    ).bind(&view_id).bind(from).fetch_optional(db).await?;
    let task_sql = format!(
        r#"select t.id, t.title, b.name, b.color, p.name from "Task" t join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
           where t."archivedAt" is null and {VISIBLE} order by t."updatedAt" desc limit 300"#
    );
    let tasks: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(&task_sql).bind(&u.me.id).bind(manager).fetch_all(db).await?;
    let team: Vec<(String, String)> = if manager {
        let mut ids = reviewable.clone();
        ids.push(u.me.id.clone());
        sqlx::query_as(r#"select id, name from "User" where id = any($1) order by name"#).bind(&ids).fetch_all(db).await?
    } else { vec![] };
    let pending: i64 = if manager { sqlx::query_scalar(r#"select count(*) from "Timesheet" where status = 'SUBMITTED' and "userId" = any($1)"#).bind(&reviewable).fetch_one(db).await? } else { 0 };
    let p = period_start(ws);
    let weeks = vec![local_midnight(p), local_midnight(p + Duration::days(7))];
    let mut period_status: Vec<String> = sqlx::query_scalar(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = any($2)"#).bind(&view_id).bind(&weeks).fetch_all(db).await?;
    while period_status.len() < 2 { period_status.push("DRAFT".into()); }
    let last_week: i64 = sqlx::query_scalar(r#"select count(distinct "taskId") from "TimeEntry" where "userId" = $1 and "taskId" is not null and "startedAt" >= $2 and "startedAt" < $3"#)
        .bind(&view_id).bind(local_midnight(ws - Duration::days(7))).bind(from).fetch_one(db).await?;

    let label = |b: &Option<String>, p: &Option<String>| match (b, p) { (Some(b), Some(p)) => format!("{p} ‣ {b}"), (Some(b), None) => b.clone(), _ => String::new() };
    let now = util::now();
    let secs = |e: &E| if e.2.is_some() { e.3 as i64 } else { (now - e.1).num_seconds() };
    let dow = |t: NaiveDateTime| Local.from_utc_datetime(&t).weekday().num_days_from_monday() as usize;
    let mut order: Vec<String> = vec![];
    let mut rows: HashMap<String, Value> = HashMap::new();
    let mut billable = 0i64;
    for e in &entries {
        if e.4 == "LEAVE" {
            let row = rows.entry("__leave".into()).or_insert_with(|| { order.push("__leave".into()); json!({ "taskId": "__leave", "label": "Time off", "board": "", "color": "#6AA8F8", "perDay": [0,0,0,0,0,0,0], "readOnly": true }) });
            let d = dow(e.1);
            row["perDay"][d] = json!(row["perDay"][d].as_i64().unwrap_or(0) + e.3 as i64);
            if let Some(n) = &e.6 {
                let cur = row["board"].as_str().unwrap_or("").to_string();
                if !cur.contains(n.as_str()) { row["board"] = json!(if cur.is_empty() { n.clone() } else { format!("{cur}, {n}") }); }
            }
            continue;
        }
        let Some(tid) = &e.7 else { continue };
        let row = rows.entry(tid.clone()).or_insert_with(|| {
            order.push(tid.clone());
            json!({ "taskId": tid, "label": e.8, "board": label(&e.9, &e.11), "color": e.10, "perDay": [0,0,0,0,0,0,0] })
        });
        let (d, s) = (dow(e.1), secs(e));
        row["perDay"][d] = json!(row["perDay"][d].as_i64().unwrap_or(0) + s);
        if e.5 { billable += s; }
    }
    let status = sheet.as_ref().map(|s| s.1.clone()).unwrap_or_else(|| "DRAFT".into());
    let locked = status == "SUBMITTED" || status == "APPROVED";
    let is_mine = view_id == u.me.id;
    let mut period = crate::times::period_json(p);
    period["weekIndex"] = json!(if ws >= p + Duration::days(7) { 2 } else { 1 });
    out(json!({
        "weekStart": ymd(ws), "days": (0..7).map(|i| ymd(ws + Duration::days(i))).collect::<Vec<_>>(),
        "viewUser": { "id": view_id, "name": view_name }, "isMine": is_mine, "manager": manager, "editable": is_mine && !locked,
        "sheet": { "id": sheet.as_ref().map(|s| s.0.clone()), "status": status, "reviewNote": sheet.as_ref().and_then(|s| s.2.clone()), "reviewedBy": sheet.as_ref().and_then(|s| s.3.clone()) },
        "rows": order.iter().filter_map(|k| rows.get(k)).collect::<Vec<_>>(),
        "billableSec": billable,
        "entries": entries.iter().map(|e| json!({
            "id": e.0, "startedAt": iso_t(e.1), "endedAt": e.2.map(iso_t), "durationSec": secs(e), "source": e.4, "billable": e.5, "note": e.6,
            "task": e.7.as_ref().map(|t| json!({ "id": t, "title": e.8, "board": label(&e.9, &e.11) })),
        })).collect::<Vec<_>>(),
        "tasks": tasks.iter().map(|t| json!({ "id": t.0, "title": t.1, "board": label(&Some(t.2.clone()), &t.4), "color": t.3 })).collect::<Vec<_>>(),
        "team": team.iter().map(|t| json!({ "id": t.0, "name": t.1 })).collect::<Vec<_>>(), "pendingCount": pending,
        "period": period, "periodStatus": crate::times::combine_status(&period_status), "lastWeekRows": last_week,
    }))
}

/// getApprovals(): submitted weeks waiting for this manager.
pub async fn approvals(State(state): State<Shared>, u: V1) -> R {
    if !u.me.privileged() { return Err(V1Err::bad("Only managers can review timesheets")); }
    let reviewable = crate::times::reviewable_ids(&state, &u.me).await?;
    type S = (String, String, String, String, NaiveDateTime, Option<NaiveDateTime>, i64);
    let rows: Vec<S> = sqlx::query_as(
        r#"select s.id, u.id, u.name, u."avatarColor", s."weekStart", s."submittedAt",
             (select coalesce(sum(e."durationSec"), 0)::bigint from "TimeEntry" e where e."userId" = s."userId" and e."startedAt" >= s."weekStart" and e."startedAt" < s."weekStart" + interval '7 days')
           from "Timesheet" s join "User" u on u.id = s."userId" where s.status = 'SUBMITTED' and s."userId" = any($1) order by s."submittedAt" asc nulls first"#,
    ).bind(&reviewable).fetch_all(&state.db).await?;
    out(json!({ "sheets": rows.iter().map(|r| json!({
        "id": r.0, "user": { "id": r.1, "name": r.2, "avatarColor": r.3 }, "weekStart": ymd(crate::shared::local_date(r.4)),
        "submittedAt": r.5.map(iso_t), "totalSec": r.6,
    })).collect::<Vec<_>>() }))
}

// ───────────── Chat ─────────────

/// A message as the web's messageInclude shapes it (author, reactions, _count.replies, attachments).
pub fn next_message(mut m: Value) -> Value {
    if let Some(o) = m.as_object_mut() {
        let replies = o.remove("replies").unwrap_or(json!(0));
        o.insert("_count".into(), json!({ "replies": replies }));
        let author = o.get("author").and_then(|a| a.get("id")).cloned().unwrap_or(Value::Null);
        o.insert("authorId".into(), author);
    }
    m
}

pub async fn channels(State(state): State<Shared>, u: V1) -> R {
    super::chat_on(&state).await?;
    type C = (String, String, Option<String>, bool, bool, Option<String>, Option<String>, i64);
    let rows: Vec<C> = sqlx::query_as(
        r#"select c.id, c.name, c.topic, c."isDirect", c."isPrivate", o.id, o."avatarColor",
             (select count(*) from "Message" x where x."channelId" = c.id and x."parentId" is null and x."authorId" <> $1 and x."deletedAt" is null
                and (m."lastReadAt" is null or x."createdAt" > m."lastReadAt"))
           from "Channel" c left join "ChannelMember" m on m."channelId" = c.id and m."userId" = $1
           left join lateral (select u.id, u.name, u."avatarColor" from "ChannelMember" om join "User" u on u.id = om."userId"
              where c."isDirect" and om."channelId" = c.id order by (om."userId" = $1), u.name limit 1) o on true
           where (not c."isPrivate" and not c."isDirect") or m."userId" is not null order by c.name"#,
    ).bind(&u.me.id).fetch_all(&state.db).await?;
    let names: Vec<(String, String)> = sqlx::query_as(
        r#"select c.id, u.name from "Channel" c join "ChannelMember" om on om."channelId" = c.id join "User" u on u.id = om."userId" where c."isDirect" and om."userId" <> $1"#,
    ).bind(&u.me.id).fetch_all(&state.db).await?;
    out(json!({ "channels": rows.iter().map(|r| {
        let other = if r.3 { names.iter().find(|n| n.0 == r.0).map(|n| n.1.clone()).unwrap_or_else(|| "Direct message".into()) } else { r.1.clone() };
        json!({ "id": r.0, "name": other, "topic": r.2, "isDirect": r.3, "isPrivate": r.4, "otherUserId": if r.3 { json!(r.5) } else { Value::Null },
                "avatarColor": if r.3 { json!(r.6) } else { Value::Null }, "unread": r.7 })
    }).collect::<Vec<_>>() }))
}

/// openChannel(): checks access, joins public channels, returns recent messages and marks them read.
pub async fn channel(State(state): State<Shared>, u: V1, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    super::chat_on(&state).await?;
    let db = &state.db;
    let ch: Option<(String, String, Option<String>, bool, bool)> = sqlx::query_as(r#"select id, name, topic, "isDirect", "isPrivate" from "Channel" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((cid, cname, topic, direct, private)) = ch else { return Err(V1Err::not_found()) };
    let members: Vec<(String, String, String, Option<String>, NaiveDateTime)> = sqlx::query_as(
        r#"select u.id, u.name, u."avatarColor", u.title, m."lastReadAt" from "ChannelMember" m join "User" u on u.id = m."userId" where m."channelId" = $1"#,
    ).bind(&id).fetch_all(db).await?;
    let member = members.iter().any(|m| m.0 == u.me.id);
    if (private || direct) && !member { return Err(V1Err::not_found()); }
    let before = match q.get("before").filter(|b| !b.is_empty()) {
        Some(b) => Some(chrono::DateTime::parse_from_rfc3339(b).map(|d| d.naive_utc()).map_err(|_| V1Err::bad("Invalid cursor"))?),
        None => None,
    };
    let now = util::now();
    let mut members = members;
    if !member {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId", "lastReadAt", pinned) values ($1, $2, $3, false) on conflict do nothing"#).bind(&id).bind(&u.me.id).bind(now).execute(db).await?;
        members.push((u.me.id.clone(), u.me.name.clone(), u.avatar_color.clone(), u.me.title.clone(), now));
    }
    let last_read = members.iter().find(|m| m.0 == u.me.id).filter(|_| member).map(|m| m.4);
    let ids: Vec<String> = match before {
        Some(b) => sqlx::query_scalar(r#"select id from "Message" where "channelId" = $1 and "parentId" is null and "createdAt" < $2 order by "createdAt" desc limit 60"#).bind(&id).bind(b).fetch_all(db).await?,
        None => sqlx::query_scalar(r#"select id from "Message" where "channelId" = $1 and "parentId" is null order by "createdAt" desc limit 60"#).bind(&id).fetch_all(db).await?,
    };
    let messages: Vec<Value> = crate::chat::messages_by_ids(db, &ids).await?.into_iter().map(next_message).collect();
    if before.is_none() {
        sqlx::query(r#"update "ChannelMember" set "lastReadAt" = $3 where "channelId" = $1 and "userId" = $2"#).bind(&id).bind(&u.me.id).bind(now).execute(db).await?;
    }
    let other = if direct { members.iter().find(|m| m.0 != u.me.id).or(members.first()) } else { None };
    out(json!({
        "channel": { "id": cid, "name": other.map(|o| o.1.clone()).unwrap_or(cname), "topic": topic, "isDirect": direct, "isPrivate": private, "otherUserId": other.map(|o| o.0.clone()) },
        "members": members.iter().map(|m| json!({ "id": m.0, "name": m.1, "avatarColor": m.2, "title": m.3 })).collect::<Vec<_>>(),
        "hasMore": ids.len() == 60, "messages": messages, "lastReadAt": last_read.map(iso_t),
    }))
}

// ───────────── Contracts ─────────────

/// The signer whose turn it is in a sequential contract.
fn turn_of(sequential: bool, signers: &[(String, i32, String)]) -> Option<String> {
    if !sequential { return None; }
    let mut open: Vec<&(String, i32, String)> = signers.iter().filter(|s| s.2 != "SIGNED").collect();
    open.sort_by_key(|s| s.1);
    open.first().map(|s| s.0.clone())
}

pub async fn contracts(State(state): State<Shared>, u: V1) -> R {
    let db = &state.db;
    type C = (String, String, String, NaiveDateTime, Option<NaiveDateTime>, String, i64, i64);
    let rows: Vec<C> = sqlx::query_as(
        r#"select c.id, c.title, c.status, c."createdAt", c."completedAt", u.name,
             (select count(*) from "Signer" s where s."contractId" = c.id and s.status = 'SIGNED'), (select count(*) from "Signer" s where s."contractId" = c.id)
           from "Contract" c join "User" u on u.id = c."createdById"
           where $2 or c."createdById" = $1 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $1) order by c."createdAt" desc"#,
    ).bind(&u.me.id).bind(u.me.privileged()).fetch_all(db).await?;
    let to_sign: Vec<(String, String, String, String, bool, String)> = sqlx::query_as(
        r#"select s.id, s."contractId", s.token, c.title, c.sequential, u.name from "Signer" s join "Contract" c on c.id = s."contractId" join "User" u on u.id = c."createdById"
           where s."userId" = $1 and s.status in ('PENDING', 'VIEWED') and c.status = 'SENT'"#,
    ).bind(&u.me.id).fetch_all(db).await?;
    let mut waiting = vec![];
    for s in &to_sign {
        if s.4 {
            let all: Vec<(String, i32, String)> = sqlx::query_as(r#"select id, "order", status from "Signer" where "contractId" = $1"#).bind(&s.1).fetch_all(db).await?;
            if turn_of(true, &all).as_deref() != Some(s.0.as_str()) { continue; }
        }
        waiting.push(json!({ "contractId": s.1, "title": s.3, "from": s.5, "signHref": format!("/sign/{}", s.2) }));
    }
    out(json!({
        "contracts": rows.iter().map(|c| json!({ "id": c.0, "title": c.1, "status": c.2, "createdAt": iso_t(c.3), "completedAt": c.4.map(iso_t),
            "owner": c.5, "signed": c.6, "signerCount": c.7 })).collect::<Vec<_>>(),
        "toSign": waiting,
    }))
}

/// getContractDetail(): signing tokens only for the owner (to share by hand), the audit chain checked, the seal checked.
pub async fn contract(State(state): State<Shared>, u: V1, Path(id): Path<String>) -> R {
    let db = &state.db;
    type C = (String, String, String, String, bool, Option<String>, Option<String>, Option<String>, NaiveDateTime, Option<NaiveDateTime>, Option<NaiveDateTime>,
              Option<String>, Option<String>, Option<String>, String, String);
    let c: Option<C> = sqlx::query_as(
        r#"select c.id, c.title, c.body, c.status, c.sequential, c."documentHash", c.kind, c.terms, c."createdAt", c."sentAt", c."completedAt", c."voidReason", c."finalPdfHash",
             c."sealCertFingerprint", c."createdById", u.name from "Contract" c join "User" u on u.id = c."createdById" where c.id = $1"#,
    ).bind(&id).fetch_optional(db).await?;
    let Some((cid, title, cbody, status, sequential, doc_hash, kind, terms, created, sent, completed, void_reason, pdf_hash, fingerprint, owner_id, owner)) = c else {
        return Err(V1Err::not_found());
    };
    let pdf: Option<Vec<u8>> = sqlx::query_scalar(r#"select "finalPdf" from "Contract" where id = $1"#).bind(&cid).fetch_one(db).await?;
    type S = (String, String, String, i32, String, Option<String>, Option<String>, Option<NaiveDateTime>, Option<String>, Option<String>, Option<String>, Option<String>, String);
    let signers: Vec<S> = sqlx::query_as(
        r#"select id, name, email, "order", status, "signatureData", "signatureType", "signedAt", "authMethod", ip, "declineReason", "userId", token from "Signer" where "contractId" = $1 order by "order""#,
    ).bind(&cid).fetch_all(db).await?;
    let mine = signers.iter().find(|s| s.11.as_deref() == Some(u.me.id.as_str()));
    let is_owner = owner_id == u.me.id;
    if !is_owner && mine.is_none() && !u.me.privileged() { return Err(V1Err::not_found()); }
    type E = (String, i32, String, String, Option<String>, Option<String>, Option<String>, NaiveDateTime, String, String);
    let events: Vec<E> = sqlx::query_as(r#"select id, seq, action, actor, detail, ip, "userAgent", "createdAt", "prevHash", hash from "AuditEvent" where "contractId" = $1 order by seq"#)
        .bind(&cid).fetch_all(db).await?;
    // verifyChain()
    let mut prev = crate::contract_doc::GENESIS.to_string();
    let mut broken: Option<i32> = None;
    for e in &events {
        let h = crate::contract_doc::event_hash(&e.8, &cid, e.1, &e.2, &e.3, e.4.as_deref(), e.5.as_deref(), e.6.as_deref(), e.7);
        if e.8 != prev || h != e.9 { broken = Some(e.1); break; }
        prev = e.9.clone();
    }
    let seal = match pdf.clone() {
        Some(p) => {
            let v = tokio::task::spawn_blocking(move || crate::seal::verify(&p)).await.unwrap_or_default();
            let ok = v.integrity && v.signature_valid && v.covers_whole_file && v.cert_fingerprint.is_some() && v.cert_fingerprint == fingerprint;
            json!({ "ok": ok, "signer": v.signer, "signingTime": v.signing_time })
        }
        None => Value::Null,
    };
    let order: Vec<(String, i32, String)> = signers.iter().map(|s| (s.0.clone(), s.3, s.4.clone())).collect();
    let turn = turn_of(sequential, &order);
    let parsed_terms = crate::contract_doc::parse_terms(terms.as_deref());
    out(json!({
        "contract": {
            "id": cid, "title": title, "body": cbody, "status": status, "sequential": sequential, "documentHash": doc_hash,
            "kind": kind, "terms": parsed_terms, "document": crate::contract_doc::contract_document(kind.as_deref(), terms.as_deref(), &cbody),
            "createdAt": iso_t(created), "sentAt": sent.map(iso_t), "completedAt": completed.map(iso_t),
            "voidReason": void_reason, "finalPdfHash": pdf_hash, "hasPdf": pdf.is_some(), "owner": owner,
        },
        "signers": signers.iter().map(|s| json!({
            "id": s.0, "name": s.1, "email": s.2, "order": s.3, "status": s.4, "signatureData": s.5, "signatureType": s.6, "signedAt": s.7.map(iso_t),
            "authMethod": s.8, "ip": s.9, "declineReason": s.10,
            "signingLink": if is_owner && status == "SENT" && s.4 != "SIGNED" { json!(format!("/sign/{}", s.12)) } else { Value::Null },
        })).collect::<Vec<_>>(),
        "events": events.iter().map(|e| json!({ "id": e.0, "seq": e.1, "action": e.2, "actor": e.3, "detail": e.4, "createdAt": iso_t(e.7), "hash": e.9 })).collect::<Vec<_>>(),
        "chainValid": broken.is_none(), "chainBrokenAt": broken, "seal": seal,
        "me": {
            "isOwner": is_owner, "canManage": u.me.role == "ADMIN",
            "needsSeal": pdf.is_none() && !signers.is_empty() && signers.iter().all(|s| s.4 == "SIGNED"),
            "signer": mine.map(|m| json!({
                "status": m.4,
                "canSign": status == "SENT" && (m.4 == "PENDING" || m.4 == "VIEWED") && (!sequential || turn.as_deref() == Some(m.0.as_str())),
                "waitingForTurn": status == "SENT" && m.4 != "SIGNED" && sequential && turn.as_deref() != Some(m.0.as_str()),
            })),
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses() {
        let now = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap().and_hms_opt(12, 0, 0).unwrap();
        let t = |col: &str, who: Option<&str>, note: Option<&str>, due: Option<&str>| json!({ "columnId": col, "assigneeId": who, "statusNote": note, "dueDate": due });
        assert_eq!(derive_status(&t("done", None, None, None), Some("done"), now), "DELIVERED");
        assert_eq!(derive_status(&t("a", Some("u"), Some(" waiting "), None), Some("done"), now), "DELAYED");
        assert_eq!(derive_status(&t("a", None, None, Some("2026-05-01T00:00:00.000Z")), Some("done"), now), "DELAYED");
        assert_eq!(derive_status(&t("a", Some("u"), Some("  "), None), Some("done"), now), "ASSIGNED");
        assert_eq!(derive_status(&t("a", None, None, None), None, now), "NEW");
    }

    #[test]
    fn columns_match_by_name_then_position() {
        let from = vec![("s1".to_string(), "To do".to_string()), ("s2".to_string(), "Doing".to_string()), ("s3".to_string(), "QA".to_string())];
        let to = vec![("p1".to_string(), "to do ".to_string()), ("p2".to_string(), "In progress".to_string())];
        assert_eq!(match_column(&from, &to, "s1").as_deref(), Some("p1"));
        assert_eq!(match_column(&from, &to, "s2").as_deref(), Some("p2"));
        assert_eq!(match_column(&from, &to, "s3").as_deref(), Some("p2"));
        assert_eq!(match_column(&from, &[], "s1"), None);
    }

    #[test]
    fn dates_fixed() {
        let mut v = json!({ "createdAt": "2026-01-02T03:04:05.6", "title": "2026-01-02T03:04:05", "x": [{ "dueDate": "2026-01-02T03:04:05" }] });
        fix_dates(&mut v, DATE_KEYS);
        assert_eq!(v["createdAt"], "2026-01-02T03:04:05.600Z");
        assert_eq!(v["title"], "2026-01-02T03:04:05");
        assert_eq!(v["x"][0]["dueDate"], "2026-01-02T03:04:05.000Z");
    }
}
