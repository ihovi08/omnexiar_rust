//! Task write tools: `create_tasks` (one or more tasks on a board, with every card field) and `update_task`.
//! Like the other write tools, `prepare` only checks and describes; `execute` runs the app's own handlers as the person.
use super::write::Proposal;
use super::*;
use crate::boards::{assert_edit, load_board};
use axum::{extract::{Path, State}, Json};
use chrono::NaiveDate;

const PRIORITIES: [&str; 4] = ["LOW", "MEDIUM", "HIGH", "URGENT"];
pub const MAX_TASKS: usize = 20;

// ───────────── Parsing ─────────────

fn ymd(o: &Map<String, Value>, k: &str, p: &str, nullable: bool) -> VR<Option<Value>> {
    match o.get(k) {
        None => Ok(None),
        Some(Value::Null) if nullable => Ok(Some(Value::Null)),
        Some(Value::String(s)) if NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").is_ok() && s.trim().len() == 10 => Ok(Some(json!(s.trim()))),
        _ => Err((join(p, k), "Invalid input: expected a date as YYYY-MM-DD".into())),
    }
}
fn nullable_str(o: &Map<String, Value>, k: &str, p: &str, min: usize, max: usize) -> VR<Option<Value>> {
    if o.get(k) == Some(&Value::Null) { return Ok(Some(Value::Null)); }
    Ok(opt_str(o, k, p, true, min, max)?.map(Value::from))
}
fn strings(o: &Map<String, Value>, k: &str, p: &str, max_items: usize, max_len: usize, no_comma: bool) -> VR<Option<Value>> {
    let Some(a) = array(o, k, p, 0, max_items)? else { return Ok(None) };
    let mut out = vec![];
    for (i, v) in a.iter().enumerate() {
        let path = format!("{}.{i}", join(p, k));
        let Value::String(s) = v else { return Err(expected(&path, "string", Some(v))) };
        let s = s.trim();
        if s.is_empty() || s.chars().count() > max_len { return Err((path, format!("Use 1 to {max_len} characters"))); }
        if no_comma && s.contains(',') { return Err((path, "Labels can't contain commas".into())); }
        if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(s)) { out.push(s.to_string()); }
    }
    Ok(Some(json!(out)))
}

/// The card fields shared by both tools. `nullable`: on update, null clears a field.
fn card_fields(o: &Map<String, Value>, p: &str, out: &mut Map<String, Value>, nullable: bool) -> VR<()> {
    let mut put = |k: &str, v: Option<Value>| { if let Some(v) = v { out.insert(k.into(), v); } };
    put("column_id", opt_str(o, "column_id", p, true, 1, 40)?.map(Value::from));
    put("priority", opt_enum(o, "priority", p, &PRIORITIES)?.map(Value::from));
    if nullable {
        put("description", nullable_str(o, "description", p, 0, 10_000)?);
        put("assignee_id", nullable_str(o, "assignee_id", p, 1, 40)?);
        put("blocked_reason", nullable_str(o, "blocked_reason", p, 1, 500)?);
        put("estimate_minutes", if o.get("estimate_minutes") == Some(&Value::Null) { Some(Value::Null) } else { opt_int(o, "estimate_minutes", p, 0, 100_000)?.map(Value::from) });
    } else {
        put("description", opt_str(o, "description", p, true, 0, 10_000)?.filter(|d| !d.is_empty()).map(Value::from));
        put("assignee_id", opt_str(o, "assignee_id", p, true, 1, 40)?.map(Value::from));
        put("blocked_reason", opt_str(o, "blocked_reason", p, true, 1, 500)?.map(Value::from));
        put("estimate_minutes", opt_int(o, "estimate_minutes", p, 0, 100_000)?.map(Value::from));
    }
    put("start_date", ymd(o, "start_date", p, nullable)?);
    put("due_date", ymd(o, "due_date", p, nullable)?);
    put("labels", strings(o, "labels", p, 8, 40, true)?);
    put(if nullable { "add_checklist" } else { "checklist" }, strings(o, if nullable { "add_checklist" } else { "checklist" }, p, 30, 300, false)?);
    Ok(())
}

pub fn parse(name: &str, o: &Map<String, Value>) -> VR<Value> {
    let mut out = Map::new();
    match name {
        "create_tasks" => {
            out.insert("board_id".into(), json!(req_str(o, "board_id", "", true, 1, 40)?));
            let list = array(o, "tasks", "", 1, MAX_TASKS)?.ok_or_else(|| expected("tasks", "array", None))?;
            let mut tasks = vec![];
            for (i, t) in list.iter().enumerate() {
                let p = format!("tasks.{i}");
                let to = object(t, &p)?;
                let mut x = Map::new();
                x.insert("title".into(), json!(req_str(to, "title", &p, true, 1, 200)?));
                card_fields(to, &p, &mut x, false)?;
                tasks.push(Value::Object(x));
            }
            out.insert("tasks".into(), Value::Array(tasks));
        }
        "update_task" => {
            out.insert("task_id".into(), json!(req_str(o, "task_id", "", true, 1, 40)?));
            if let Some(t) = opt_str(o, "title", "", true, 1, 200)? { out.insert("title".into(), json!(t)); }
            card_fields(o, "", &mut out, true)?;
            if out.len() == 1 { return Err(("".into(), "Change at least one field".into())); }
        }
        _ => return Err(("".into(), "Unknown tool".into())),
    }
    Ok(Value::Object(out))
}

pub fn schema(name: &str) -> Value {
    let id = json!({ "type": "string", "minLength": 1, "maxLength": 40 });
    let date = json!({ "type": "string", "description": "YYYY-MM-DD" });
    let nul = |v: Value| json!({ "anyOf": [v, { "type": "null" }] });
    let labels = json!({ "type": "array", "maxItems": 8, "items": { "type": "string", "minLength": 1, "maxLength": 40, "pattern": "^[^,]+$" } });
    let check = json!({ "type": "array", "maxItems": 30, "items": { "type": "string", "minLength": 1, "maxLength": 300 } });
    let priority = json!({ "type": "string", "enum": PRIORITIES });
    match name {
        "create_tasks" => json!({ "type": "object", "additionalProperties": false, "required": ["board_id", "tasks"], "properties": {
            "board_id": id,
            "tasks": { "type": "array", "minItems": 1, "maxItems": MAX_TASKS, "items": { "type": "object", "additionalProperties": false, "required": ["title"], "properties": {
                "title": { "type": "string", "minLength": 1, "maxLength": 200 },
                "column_id": { "type": "string", "description": "Column id from list_boards; the board's first column when left out" },
                "description": { "type": "string", "maxLength": 10000 },
                "priority": priority,
                "assignee_id": { "type": "string", "description": "Person id from list_people" },
                "start_date": date, "due_date": date,
                "estimate_minutes": { "type": "integer", "minimum": 0, "maximum": 100000 },
                "labels": labels, "checklist": check,
                "blocked_reason": { "type": "string", "maxLength": 500, "description": "Marks the task Blocked with this reason" },
            } } },
        } }),
        _ => json!({ "type": "object", "additionalProperties": false, "required": ["task_id"], "properties": {
            "task_id": id,
            "title": { "type": "string", "minLength": 1, "maxLength": 200 },
            "column_id": { "type": "string", "description": "Move to this column (ids from list_boards)" },
            "description": nul(json!({ "type": "string", "maxLength": 10000 })),
            "priority": priority,
            "assignee_id": nul(json!({ "type": "string" })),
            "start_date": nul(date.clone()), "due_date": nul(date),
            "estimate_minutes": nul(json!({ "type": "integer", "minimum": 0, "maximum": 100000 })),
            "labels": labels, "add_checklist": check,
            "blocked_reason": nul(json!({ "type": "string", "maxLength": 500, "description": "A reason marks it Blocked; null clears Blocked" })),
        } }),
    }
}

// ───────────── Shared lookups ─────────────

struct BoardInfo { id: String, name: String, columns: Vec<(String, String)>, people: Vec<(String, String)> }

async fn board_info(state: &Shared, c: &Ctx, board_id: &str) -> TR<BoardInfo> {
    let b = load_board(state, board_id).await?.filter(|b| b.archived_at.is_none()).ok_or_else(|| terr("Board not found. Use a board id from list_boards."))?;
    assert_edit(state, &c.me, &b).await?;
    if b.parent_board_id.is_none() { return Err(terr("That is a project. Tasks go on one of its boards: pick a board from list_boards where holds_tasks is true.")); }
    let columns: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "Column" where "boardId" = $1 order by position asc"#).bind(&b.id).fetch_all(&state.db).await?;
    if columns.is_empty() { return Err(terr("That board has no columns yet.")); }
    let people: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where active and role <> 'CLIENT'"#).fetch_all(&state.db).await?;
    Ok(BoardInfo { id: b.id, name: b.name, columns, people })
}
fn name_in<'a>(list: &'a [(String, String)], id: &str) -> Option<&'a str> { list.iter().find(|x| x.0 == id).map(|x| x.1.as_str()) }
fn pretty_day(s: &str) -> String { NaiveDate::parse_from_str(s, "%Y-%m-%d").map(|d| d.format("%-d %b %Y").to_string()).unwrap_or_else(|_| s.to_string()) }
fn cap(p: &str) -> String { let l = p.to_lowercase(); l[..1].to_uppercase() + &l[1..] }

/// Checks ids against the board and returns a one-line summary of the card fields.
fn check_and_describe(t: &Value, info: &BoardInfo) -> TR<Vec<String>> {
    let mut bits = vec![];
    if let Some(col) = t["column_id"].as_str() {
        bits.push(format!("in {}", name_in(&info.columns, col).ok_or_else(|| terr("Use column ids from list_boards for this board."))?));
    }
    if let Some(p) = t["priority"].as_str() { bits.push(cap(p)); }
    match &t["assignee_id"] {
        Value::String(a) => bits.push(format!("assigned to {}", name_in(&info.people, a).ok_or_else(|| terr("Use person ids from list_people."))?)),
        Value::Null if t.get("assignee_id").is_some() => bits.push("unassigned".into()),
        _ => {}
    }
    for (k, l) in [("start_date", "starts"), ("due_date", "due")] {
        match &t[k] { Value::String(d) => bits.push(format!("{l} {}", pretty_day(d))), Value::Null if t.get(k).is_some() => bits.push(format!("no {} date", if k == "due_date" { "due" } else { "start" })), _ => {} }
    }
    match &t["estimate_minutes"] { Value::Number(n) => bits.push(format!("estimate {}", fmt_minutes(n.as_i64().unwrap_or(0)))), Value::Null if t.get("estimate_minutes").is_some() => bits.push("no estimate".into()), _ => {} }
    if let Some(l) = t["labels"].as_array() { bits.push(if l.is_empty() { "no labels".into() } else { format!("labels {}", l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")) }); }
    for k in ["checklist", "add_checklist"] { if let Some(c) = t[k].as_array() { if !c.is_empty() { bits.push(format!("{}{} checklist item{}", if k == "add_checklist" { "+" } else { "" }, c.len(), if c.len() == 1 { "" } else { "s" })); } } }
    match &t["description"] { Value::String(d) if !d.is_empty() => bits.push("with a description".into()), Value::Null if t.get("description").is_some() => bits.push("description cleared".into()), _ => {} }
    match &t["blocked_reason"] { Value::String(r) => bits.push(format!("Blocked: {r}")), Value::Null if t.get("blocked_reason").is_some() => bits.push("no longer blocked".into()), _ => {} }
    Ok(bits)
}
fn fmt_minutes(m: i64) -> String { match (m / 60, m % 60) { (0, m) => format!("{m}m"), (h, 0) => format!("{h}h"), (h, m) => format!("{h}h {m}m") } }

pub async fn prepare(state: &Shared, name: &str, i: &Value, c: &Ctx) -> TR<Proposal> {
    match name {
        "create_tasks" => {
            let info = board_info(state, c, i["board_id"].as_str().unwrap_or("")).await?;
            let tasks = i["tasks"].as_array().cloned().unwrap_or_default();
            let mut lines = vec![];
            for t in &tasks {
                let mut bits = check_and_describe(t, &info)?;
                if t.get("column_id").is_none() { bits.insert(0, format!("in {}", info.columns[0].1)); }
                if t.get("priority").is_none() { bits.insert(1, "Low".into()); }
                lines.push((t["title"].as_str().unwrap_or("").to_string(), bits.join(" · ")));
            }
            let n = tasks.len();
            Ok(Proposal { title: if n == 1 { format!("Create a task on {}", info.name) } else { format!("Create {n} tasks on {}", info.name) }, lines, warnings: vec![] })
        }
        _ => {
            let task_id = i["task_id"].as_str().unwrap_or("");
            let row: Option<(String, String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "boardId", title, "archivedAt" from "Task" where id = $1"#).bind(task_id).fetch_optional(&state.db).await?;
            let (board, title, archived) = row.ok_or_else(|| terr("Task not found. Use the id from search_tasks or list_my_tasks."))?;
            if archived.is_some() { return Err(terr("That task is archived. Restore it on the board first.")); }
            let info = board_info(state, c, &board).await?;
            let mut lines = vec![];
            if let Some(t) = i["title"].as_str() { lines.push(("Title".to_string(), format!("{title} → {t}"))); }
            let bits = check_and_describe(i, &info)?;
            if !bits.is_empty() { lines.push(("Changes".to_string(), bits.join(" · "))); }
            Ok(Proposal { title: format!("Update “{title}” on {}", info.name), lines, warnings: vec![] })
        }
    }
}

// ───────────── Execute ─────────────

fn due_iso(d: &str) -> Value {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|d| json!((crate::shared::local_midnight(d + Duration::days(1)) - Duration::minutes(1)).format("%Y-%m-%dT%H:%M:%SZ").to_string())).unwrap_or(Value::Null)
}
fn start_iso(d: &str) -> Value {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").map(|d| json!(crate::shared::local_midnight(d).format("%Y-%m-%dT%H:%M:%SZ").to_string())).unwrap_or(Value::Null)
}

/// The app's task update body for these fields (only the ones given).
fn patch_of(t: &Value) -> Map<String, Value> {
    let mut p = Map::new();
    let map = [("title", "title"), ("description", "description"), ("priority", "priority"), ("assignee_id", "assigneeId"), ("column_id", "columnId"), ("estimate_minutes", "estimateMinutes"), ("blocked_reason", "statusNote")];
    for (k, api) in map { if let Some(v) = t.get(k) { p.insert(api.into(), v.clone()); } }
    if let Some(v) = t.get("due_date") { p.insert("dueDate".into(), v.as_str().map(due_iso).unwrap_or(Value::Null)); }
    if let Some(v) = t.get("start_date") { p.insert("startDate".into(), v.as_str().map(start_iso).unwrap_or(Value::Null)); }
    if let Some(l) = t["labels"].as_array() { p.insert("labels".into(), if l.is_empty() { Value::Null } else { json!(l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")) }); }
    p
}

async fn add_checklist(state: &Shared, c: &Ctx, task: &str, items: Option<&Vec<Value>>) -> TR<()> {
    for it in items.into_iter().flatten().filter_map(Value::as_str) {
        let body: crate::tasks::Text = serde_json::from_value(json!({ "text": it })).map_err(|_| terr("Invalid input"))?;
        let _ = crate::tasks::add_check(State(state.clone()), c.me.clone(), Path(task.to_string()), Json(body)).await?;
    }
    Ok(())
}

pub async fn execute(state: &Shared, name: &str, i: &Value, c: &Ctx) -> TR<(String, Option<String>)> {
    match name {
        "create_tasks" => {
            let info = board_info(state, c, i["board_id"].as_str().unwrap_or("")).await?;
            let users: Vec<(String, String)> = info.people.clone();
            let mut made: Vec<String> = vec![];
            for t in i["tasks"].as_array().into_iter().flatten() {
                let title = t["title"].as_str().unwrap_or("").to_string();
                let column = t["column_id"].as_str().map(str::to_string).unwrap_or_else(|| info.columns[0].0.clone());
                // Quick add reads shortcuts (@name, !high, dates) from a title; pass the title only when it has none.
                let q = crate::quickadd::parse(&title, &users);
                let plain = q.title == title && q.assignee.is_none() && q.priority.is_none() && q.due.is_none() && q.labels.is_empty();
                let body: crate::boards::NewTask = serde_json::from_value(json!({ "title": if plain { title.as_str() } else { "New task" } })).map_err(|_| terr("Invalid input"))?;
                let card = crate::boards::create_task(State(state.clone()), c.me.clone(), Path(column.clone()), Json(body)).await?.0;
                let id = serde_json::to_value(&card).ok().and_then(|v| v["id"].as_str().map(str::to_string)).unwrap_or_default();
                let mut patch = patch_of(t);
                patch.remove("columnId");
                if plain { patch.remove("title"); }
                if !patch.contains_key("priority") { patch.insert("priority".into(), json!("LOW")); }
                if !patch.is_empty() {
                    let _ = crate::tasks::update(State(state.clone()), c.me.clone(), Path(id.clone()), Json(patch)).await?;
                }
                add_checklist(state, c, &id, t["checklist"].as_array()).await?;
                made.push(id);
            }
            let href = if made.len() == 1 { format!("/boards/{}?task={}", info.id, made[0]) } else { format!("/boards/{}", info.id) };
            Ok((if made.len() == 1 { format!("Task created on {}.", info.name) } else { format!("{} tasks created on {}.", made.len(), info.name) }, Some(href)))
        }
        _ => {
            let id = i["task_id"].as_str().unwrap_or("").to_string();
            let board: Option<String> = sqlx::query_scalar(r#"select "boardId" from "Task" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
            let board = board.ok_or_else(|| terr("Task not found"))?;
            let patch = patch_of(i);
            if !patch.is_empty() {
                let _ = crate::tasks::update(State(state.clone()), c.me.clone(), Path(id.clone()), Json(patch)).await?;
            }
            add_checklist(state, c, &id, i["add_checklist"].as_array()).await?;
            Ok(("Task updated.".into(), Some(format!("/boards/{board}?task={id}"))))
        }
    }
}
