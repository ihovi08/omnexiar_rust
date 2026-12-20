//! Settings → Setup guide → "Bring your data" (app/api/import/route.ts, lib/importers.ts): an owner uploads a Trello
//! board (JSON export) or an Asana project (CSV export) and it becomes a NEW project with one board. Nothing existing
//! changes. Files are parsed defensively (size and row caps, every field clipped, unknown shapes rejected); people are
//! matched to existing accounts only (by email for Asana, by full name for Trello, whose export has no emails) —
//! unmatched assignees are left unassigned, never invited.
//! The file comes as the raw request body (the Rust upload convention: x-file-name header), not multipart.
use crate::auth::Me;
use crate::shared::{audit, log_activity};
use crate::{util, ApiError, Shared};
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{Datelike, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const MAX_IMPORT_BYTES: usize = 4 * 1024 * 1024;
const MAX_TASKS: usize = 2000;
const MAX_COLUMNS: usize = 30;
const MAX_CHECK: usize = 100;
const PALETTE: [&str; 6] = ["#E0E0E0", "#6AA8F8", "#F5B83D", "#B79BFF", "#5FD0D8", "#FFA58C"];

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    title: String, description: Option<String>, column: String, due: Option<NaiveDateTime>, labels: Option<String>,
    assignee_name: Option<String>, assignee_email: Option<String>, checklist: Vec<(String, bool)>,
}
#[derive(Debug)]
pub struct Parsed { name: String, columns: Vec<String>, tasks: Vec<Item>, skipped: usize }

/// Control characters out (tabs and newlines stay), trimmed, at most n characters.
fn clip(s: &str, n: usize) -> String {
    s.chars().filter(|c| !matches!(*c as u32, 0..=8 | 0x0b | 0x0c | 0x0e..=0x1f)).collect::<String>().trim().chars().take(n).collect()
}
fn clipv(v: &Value, n: usize) -> String { v.as_str().map(|s| clip(s, n)).unwrap_or_default() }
fn non_empty(s: String) -> Option<String> { (!s.is_empty()).then_some(s) }

/// new Date(s) for the shapes exports use: an ISO timestamp, or a plain date (taken as local midnight).
fn date(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    if s.is_empty() { return None; }
    let d = chrono::DateTime::parse_from_rfc3339(s).map(|d| d.naive_utc()).ok()
        .or_else(|| chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok().filter(|_| s.len() == 10).map(crate::shared::local_midnight))?;
    (1990..=2100).contains(&d.year()).then_some(d)
}

// ───────────── Trello (Board menu → Print, export and share → Export as JSON) ─────────────

fn trello_shape_ok(b: &Value) -> bool {
    let arr = |v: &Value, max: usize| v.as_array().is_some_and(|a| a.len() <= max);
    let opt_arr = |v: &Value, max: usize| v.is_null() || arr(v, max);
    let s = |v: &Value| v.is_string();
    let opt_s = |v: &Value| v.is_null() || v.is_string();
    let opt_n = |v: &Value| v.is_null() || v.is_number();
    let opt_b = |v: &Value| v.is_null() || v.is_boolean();
    s(&b["name"]) && arr(&b["lists"], 500) && arr(&b["cards"], 20000) && opt_arr(&b["checklists"], 20000) && opt_arr(&b["members"], 2000)
        && b["lists"].as_array().unwrap().iter().all(|l| s(&l["id"]) && s(&l["name"]) && opt_b(&l["closed"]) && opt_n(&l["pos"]))
        && b["cards"].as_array().unwrap().iter().all(|c| s(&c["id"]) && s(&c["name"]) && opt_s(&c["desc"]) && s(&c["idList"]) && opt_b(&c["closed"]) && opt_s(&c["due"]) && opt_n(&c["pos"])
            && (c["idMembers"].is_null() || c["idMembers"].as_array().is_some_and(|a| a.iter().all(|x| x.is_string())))
            && (c["labels"].is_null() || c["labels"].as_array().is_some_and(|a| a.iter().all(|l| l.is_object() && opt_s(&l["name"]) && opt_s(&l["color"])))))
        && b["checklists"].as_array().is_none_or(|a| a.iter().all(|c| s(&c["idCard"]) && arr(&c["checkItems"], 500)
            && c["checkItems"].as_array().unwrap().iter().all(|i| s(&i["name"]) && opt_s(&i["state"]) && opt_n(&i["pos"]))))
        && b["members"].as_array().is_none_or(|a| a.iter().all(|m| s(&m["id"]) && opt_s(&m["fullName"])))
}

fn by_pos(a: &Value, b: &Value) -> std::cmp::Ordering { a["pos"].as_f64().unwrap_or(0.0).partial_cmp(&b["pos"].as_f64().unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal) }

pub fn parse_trello(text: &str) -> Result<Parsed, String> {
    let b: Value = serde_json::from_str(text).map_err(|_| "That file isn’t valid JSON. In Trello, use Menu → Print, export and share → Export as JSON.".to_string())?;
    if !b.is_object() || !trello_shape_ok(&b) { return Err("That doesn’t look like a Trello board export.".into()); }
    let mut lists: Vec<&Value> = b["lists"].as_array().unwrap().iter().filter(|l| l["closed"].as_bool() != Some(true)).collect();
    lists.sort_by(|x, y| by_pos(x, y));
    lists.truncate(MAX_COLUMNS);
    let list_name: HashMap<&str, String> = lists.iter().map(|l| (l["id"].as_str().unwrap(), non_empty(clipv(&l["name"], 60)).unwrap_or_else(|| "Untitled".into()))).collect();
    let members: HashMap<&str, Option<String>> = b["members"].as_array().map(|a| a.iter().map(|m| (m["id"].as_str().unwrap(), non_empty(clipv(&m["fullName"], 120)))).collect()).unwrap_or_default();
    let mut checks: HashMap<&str, Vec<(String, bool)>> = HashMap::new();
    for c in b["checklists"].as_array().into_iter().flatten() {
        let mut items: Vec<&Value> = c["checkItems"].as_array().unwrap().iter().collect();
        items.sort_by(|x, y| by_pos(x, y));
        let arr = checks.entry(c["idCard"].as_str().unwrap()).or_default();
        for i in items { arr.push((clipv(&i["name"], 300), i["state"].as_str() == Some("complete"))); }
    }
    let cards = b["cards"].as_array().unwrap();
    let mut open: Vec<&Value> = cards.iter().filter(|c| c["closed"].as_bool() != Some(true) && list_name.contains_key(c["idList"].as_str().unwrap())).collect();
    open.sort_by(|x, y| by_pos(x, y));
    let tasks: Vec<Item> = open.iter().take(MAX_TASKS).map(|c| {
        let labels: Vec<String> = c["labels"].as_array().map(|a| a.iter().map(|l| {
            let n = l["name"].as_str().filter(|s| !s.is_empty()).or(l["color"].as_str()).unwrap_or("");
            clip(n, 30)
        }).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
        Item {
            title: non_empty(clipv(&c["name"], 200)).unwrap_or_else(|| "Untitled card".into()),
            description: non_empty(clipv(&c["desc"], 10000)),
            column: list_name[c["idList"].as_str().unwrap()].clone(),
            due: c["due"].as_str().and_then(date),
            labels: non_empty(labels.join(",").chars().take(200).collect()),
            assignee_name: c["idMembers"].as_array().and_then(|a| a.first()).and_then(|m| members.get(m.as_str().unwrap_or("")).cloned().flatten()),
            assignee_email: None,
            checklist: checks.get(c["id"].as_str().unwrap()).map(|v| v.iter().filter(|x| !x.0.is_empty()).take(MAX_CHECK).cloned().collect()).unwrap_or_default(),
        }
    }).collect();
    let mut columns: Vec<String> = vec![];
    for l in &lists { let n = list_name[l["id"].as_str().unwrap()].clone(); if !columns.contains(&n) { columns.push(n); } }
    Ok(Parsed { name: non_empty(clipv(&b["name"], 80)).unwrap_or_else(|| "Trello import".into()), columns, skipped: cards.len() - tasks.len(), tasks })
}

// ───────────── Asana (Project → Export/Print → CSV) ─────────────

/// RFC 4180 CSV (quoted fields, escaped quotes, CRLF/LF). Blank rows are dropped.
pub fn parse_csv(text: &str, max_rows: usize) -> Result<Vec<Vec<String>>, String> {
    let s = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = vec![];
    let (mut row, mut field, mut q) = (vec![], String::new(), false);
    let mut it = s.chars().peekable();
    while let Some(ch) = it.next() {
        if q {
            if ch == '"' { if it.peek() == Some(&'"') { field.push('"'); it.next(); } else { q = false; } } else { field.push(ch); }
        } else if ch == '"' { q = true; }
        else if ch == ',' { row.push(std::mem::take(&mut field)); }
        else if ch == '\n' || ch == '\r' {
            if ch == '\r' && it.peek() == Some(&'\n') { it.next(); }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            if rows.len() > max_rows { return Err(format!("That file has more than {max_rows} rows. Split it and import in parts.")); }
        } else { field.push(ch); }
    }
    if !field.is_empty() || !row.is_empty() { row.push(field); rows.push(row); }
    Ok(rows.into_iter().filter(|r| r.iter().any(|c| !c.trim().is_empty())).collect())
}

pub fn parse_asana(text: &str, file_name: &str) -> Result<Parsed, String> {
    let mut rows = parse_csv(text, MAX_TASKS * 3)?;
    let head: Vec<String> = if rows.is_empty() { vec![] } else { rows.remove(0).into_iter().map(|h| h.trim().to_lowercase()).collect() };
    let col = |n: &str| head.iter().position(|h| h == n);
    let (i_name, i_section, i_done, i_email, i_assignee, i_due, i_tags, i_notes, i_parent, i_project) =
        (col("name"), col("section/column"), col("completed at"), col("assignee email"), col("assignee"), col("due date"), col("tags"), col("notes"), col("parent task"), col("projects"));
    let Some(i_name) = i_name else { return Err("That doesn’t look like an Asana CSV export (no “Name” column). In Asana, use the project menu → Export/Print → CSV.".into()) };
    let get = |r: &Vec<String>, i: Option<usize>| i.and_then(|i| r.get(i)).cloned().unwrap_or_default();
    let mut tasks: Vec<Item> = vec![];
    let mut parents: HashMap<String, usize> = HashMap::new();
    let mut subtasks: Vec<(String, (String, bool))> = vec![];
    let mut skipped = 0;
    for r in &rows {
        let title = clip(&get(r, Some(i_name)), 200);
        if title.is_empty() { skipped += 1; continue; }
        let parent = clip(&get(r, i_parent), 200);
        let done = !get(r, i_done).trim().is_empty();
        if !parent.is_empty() { subtasks.push((parent, (title.chars().take(300).collect(), done))); continue; }
        if tasks.len() >= MAX_TASKS { skipped += 1; continue; }
        let section = non_empty(clip(&get(r, i_section), 60)).unwrap_or_else(|| "To do".into());
        tasks.push(Item {
            title: title.clone(), description: non_empty(clip(&get(r, i_notes), 10000)),
            column: if done { "Done".into() } else { section }, due: date(&get(r, i_due)),
            labels: non_empty(clip(&get(r, i_tags), 200)), assignee_name: non_empty(clip(&get(r, i_assignee), 120)),
            assignee_email: non_empty(clip(&get(r, i_email), 200).to_lowercase()), checklist: vec![],
        });
        parents.entry(title).or_insert(tasks.len() - 1);
    }
    for (p, item) in subtasks {
        match parents.get(&p) { Some(&i) if tasks[i].checklist.len() < MAX_CHECK => tasks[i].checklist.push(item), _ => skipped += 1 }
    }
    let mut columns: Vec<String> = vec![];
    for t in &tasks { if t.column != "Done" && !columns.contains(&t.column) { columns.push(t.column.clone()); } }
    columns.truncate(MAX_COLUMNS - 1);
    if tasks.iter().any(|t| t.column == "Done") { columns.push("Done".into()); }
    let first = columns.first().cloned().unwrap_or_else(|| "To do".into());
    for t in tasks.iter_mut() { if !columns.contains(&t.column) { t.column = first.clone(); } }
    let project = rows.first().map(|r| clip(get(r, i_project).split(',').next().unwrap_or(""), 80)).unwrap_or_default();
    let base = file_name.strip_suffix(".csv").or_else(|| file_name.strip_suffix(".CSV")).unwrap_or(file_name);
    let name = non_empty(project).or_else(|| non_empty(clip(base, 80))).unwrap_or_else(|| "Asana import".into());
    Ok(Parsed { name, columns: if columns.is_empty() { vec!["To do".into()] } else { columns }, tasks, skipped })
}

// ───────────── Write ─────────────

/// A new project (with the imported columns) and one board inside it holding the tasks, as a board made inside a
/// project copies the project's columns. Returns (board id, tasks, columns, assigned).
async fn create_board(db: &sqlx::PgPool, parsed: &Parsed, source: &str, actor: &str) -> Result<(String, usize, usize, usize), ApiError> {
    let users: Vec<(String, String, String)> = sqlx::query_as(r#"select id, name, email from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?;
    let by_email: HashMap<String, String> = users.iter().map(|u| (u.2.to_lowercase(), u.0.clone())).collect();
    let mut by_name: HashMap<String, Option<String>> = HashMap::new();
    for u in &users {
        let k = u.1.trim().to_lowercase();
        let v = if by_name.contains_key(&k) { None } else { Some(u.0.clone()) }; // ambiguous names → nobody
        by_name.insert(k, v);
    }
    let assignee = |t: &Item| t.assignee_email.as_ref().and_then(|e| by_email.get(e).cloned())
        .or_else(|| t.assignee_name.as_ref().and_then(|n| by_name.get(&n.to_lowercase()).cloned().flatten()));
    let cols: Vec<(String, i32, &str)> = parsed.columns.iter().enumerate().map(|(i, n)| (n.clone(), i as i32, if n == "Done" { "#5EDDB0" } else { PALETTE[i % PALETTE.len()] })).collect();
    let now = util::now();
    let (project, board) = (util::new_id(), util::new_id());
    let label = if source == "trello" { "Trello" } else { "Asana" };
    let mut col_id: HashMap<String, String> = HashMap::new();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Board" (id, name, description, color, "createdById", "createdAt", position) values ($1, $2, $3, '#6AA8F8', $4, $5, 0)"#)
        .bind(&project).bind(&parsed.name).bind(format!("Imported from {label}")).bind(actor).bind(now).execute(&mut *tx).await?;
    sqlx::query(r#"insert into "Board" (id, name, color, "createdById", "createdAt", "parentBoardId", position) values ($1, 'Tasks', '#6AA8F8', $2, $3, $4, 0)"#)
        .bind(&board).bind(actor).bind(now).bind(&project).execute(&mut *tx).await?;
    for (target, keep) in [(&project, false), (&board, true)] {
        for (name, pos, color) in &cols {
            let cid = util::new_id();
            sqlx::query(r#"insert into "Column" (id, "boardId", name, position, color) values ($1, $2, $3, $4, $5)"#).bind(&cid).bind(target).bind(name).bind(pos).bind(color).execute(&mut *tx).await?;
            if keep { col_id.entry(name.clone()).or_insert(cid); }
        }
    }
    tx.commit().await?;
    let first_col = col_id.get(&parsed.columns[0]).cloned().unwrap_or_default();
    let (mut assigned, mut created) = (0usize, vec![]);
    let mut pos: HashMap<String, f64> = HashMap::new();
    // Chunked so one huge file doesn't hold a long write lock.
    for chunk in parsed.tasks.chunks(100) {
        let mut tx = db.begin().await?;
        for t in chunk {
            let column = col_id.get(&t.column).cloned().unwrap_or_else(|| first_col.clone());
            let p = pos.get(&column).copied().unwrap_or(0.0) + 1000.0;
            pos.insert(column.clone(), p);
            let who = assignee(t);
            if who.is_some() { assigned += 1; }
            let tid = util::new_id();
            sqlx::query(r#"insert into "Task" (id, "boardId", "columnId", title, description, position, priority, "clientHidden", "createdById", "createdAt", "updatedAt", "assigneeId", "dueDate", labels)
                values ($1, $2, $3, $4, $5, $6, 'MEDIUM', false, $7, $8, $8, $9, $10, $11)"#)
                .bind(&tid).bind(&board).bind(&column).bind(&t.title).bind(&t.description).bind(p).bind(actor).bind(now).bind(&who).bind(t.due).bind(&t.labels)
                .execute(&mut *tx).await?;
            for (j, (text, done)) in t.checklist.iter().enumerate() {
                sqlx::query(r#"insert into "ChecklistItem" (id, "taskId", text, done, position) values ($1, $2, $3, $4, $5)"#).bind(util::new_id()).bind(&tid).bind(text).bind(done).bind(j as i32).execute(&mut *tx).await?;
            }
            created.push(tid);
        }
        tx.commit().await?;
    }
    for tid in &created { log_activity(db, tid, &board, Some(actor), "CREATED", Some(json!({ "via": format!("{source} import") }))).await?; }
    Ok((board, created.len(), cols.len(), assigned))
}

#[derive(Deserialize)]
pub struct ImportQ { source: Option<String> }

fn err(s: StatusCode, m: &str) -> ApiError { ApiError(s, m.into()) }

/// POST /api/import?source=trello|asana — owners only, Boards & tasks switched on, 10 imports an hour, 4 MB.
pub async fn import(State(state): State<Shared>, me: Me, Query(q): Query<ImportQ>, headers: HeaderMap, body: Bytes) -> Result<Json<Value>, ApiError> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(err(StatusCode::FORBIDDEN, "Only owners can import data")); }
    let modules: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(db).await?;
    if modules.and_then(|m| serde_json::from_str::<Value>(&m).ok()).is_some_and(|m| m["boards"] == json!(false)) { return Err(ApiError::bad("Switch on Boards & tasks first")); }
    if util::hit(&format!("import:{}", me.id), 10, 3600).is_err() { return Err(err(StatusCode::TOO_MANY_REQUESTS, "Too many imports. Try again in an hour.")); }
    let source = q.source.unwrap_or_default();
    if source != "trello" && source != "asana" { return Err(ApiError::bad("Unknown source")); }
    if body.is_empty() { return Err(ApiError::bad("Choose a file to import.")); }
    if body.len() > MAX_IMPORT_BYTES { return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "That file is larger than 4 MB.")); }
    let raw_name = headers.get("x-file-name").and_then(|h| h.to_str().ok()).unwrap_or("");
    let file_name: String = percent_decode(raw_name).chars().take(200).collect();
    let text = String::from_utf8_lossy(&body).to_string();
    let parsed = if source == "trello" { parse_trello(&text) } else { parse_asana(&text, &file_name) }.map_err(ApiError::bad)?;
    if parsed.tasks.is_empty() { return Err(ApiError::bad("No open cards or tasks found in that file.")); }
    let (board, tasks, columns, assigned) = create_board(db, &parsed, &source, &me.id).await.map_err(|_| ApiError::bad("Import failed"))?;
    let label = if source == "trello" { "Trello" } else { "Asana" };
    audit(db, "SETTINGS_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some((&board, &parsed.name)),
        Some(&format!("Imported from {label}: {tasks} tasks, {columns} columns, {assigned} assigned"))).await;
    Ok(Json(json!({ "boardId": board, "name": parsed.name, "tasks": tasks, "assigned": assigned, "skipped": parsed.skipped })))
}

/// The browser sends the file name percent-encoded (encodeURIComponent).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(v); i += 3; continue; }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trello() {
        let j = r#"{"name":"Website","lists":[{"id":"l2","name":"Doing","pos":2},{"id":"l1","name":"To do","pos":1},{"id":"l3","name":"Old","closed":true}],
            "cards":[{"id":"c1","name":"Hero","idList":"l1","pos":1,"idMembers":["m1"],"labels":[{"name":"","color":"red"},{"name":"UX"}],"due":"2026-03-01T12:00:00.000Z"},
                     {"id":"c2","name":"Gone","idList":"l3"},{"id":"c3","name":"Closed","idList":"l1","closed":true}],
            "checklists":[{"idCard":"c1","checkItems":[{"name":"b","pos":2,"state":"complete"},{"name":"a","pos":1}]}],
            "members":[{"id":"m1","fullName":"Priya Shah"}]}"#;
        let p = parse_trello(j).unwrap();
        assert_eq!(p.name, "Website");
        assert_eq!(p.columns, vec!["To do", "Doing"]);
        assert_eq!(p.tasks.len(), 1);
        assert_eq!(p.skipped, 2);
        let t = &p.tasks[0];
        assert_eq!(t.labels.as_deref(), Some("red,UX"));
        assert_eq!(t.assignee_name.as_deref(), Some("Priya Shah"));
        assert_eq!(t.checklist, vec![("a".to_string(), false), ("b".to_string(), true)]);
        assert!(t.due.is_some());
        assert!(parse_trello("{").unwrap_err().contains("valid JSON"));
        assert!(parse_trello(r#"{"name":"x","lists":"no"}"#).unwrap_err().contains("Trello board export"));
    }
    #[test]
    fn asana() {
        let csv = "\u{feff}Task ID,Name,Section/Column,Completed At,Assignee,Assignee Email,Due Date,Tags,Notes,Parent task,Projects\r\n\
            1,Plan,Backlog,,Sarah,SARAH@x.test,2026-02-01,a,\"Line \"\"one\"\"\nline two\",,Launch\r\n\
            2,Ship,Backlog,2026-01-01,,,,,,,Launch\r\n\
            3,Sub,,,,,,,,Plan,Launch\r\n\
            4,,,,,,,,,,\r\n";
        let p = parse_asana(csv, "launch.csv").unwrap();
        assert_eq!(p.name, "Launch");
        assert_eq!(p.columns, vec!["Backlog", "Done"]);
        assert_eq!(p.tasks.len(), 2);
        assert_eq!(p.tasks[0].description.as_deref(), Some("Line \"one\"\nline two"));
        assert_eq!(p.tasks[0].assignee_email.as_deref(), Some("sarah@x.test"));
        assert_eq!(p.tasks[0].checklist, vec![("Sub".to_string(), false)]);
        assert_eq!(p.tasks[1].column, "Done");
        assert!(parse_asana("a,b\n1,2", "x.csv").is_err());
        assert_eq!(percent_decode("Launch%20plan.csv"), "Launch plan.csv");
    }
}
