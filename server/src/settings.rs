//! Project settings (src/lib/actions/project-settings.ts, board-settings.ts, board-extras.ts, boards.ts):
//! details and milestones, members & access, custom fields, the project's Trash, archived boards,
//! archive / delete, duplicate as a template, CSV export and the older per-board automation rules.
//! Every handler re-checks the board in the database; changes are for the board owner or a manager/admin.
use crate::automations as auto;
use crate::boards::{access, load_board, Access, BoardRow};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{json, Value};

const TRASH_DAYS: i64 = 30;
const ROLES: [&str; 2] = ["VIEWER", "EDITOR"];
const FIELD_TYPES: [&str; 4] = ["TEXT", "NUMBER", "DATE", "SELECT"];

fn iso(d: NaiveDateTime) -> String { d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
fn ok() -> ApiResult<Value> { Ok(Json(json!({ "ok": true }))) }
fn body(b: &Bytes) -> Value { serde_json::from_slice(b).unwrap_or(Value::Null) }

async fn board(state: &Shared, id: &str) -> Result<BoardRow, ApiError> {
    load_board(state, id).await?.ok_or_else(|| ApiError::not_found("Board not found"))
}
async fn viewable(state: &Shared, me: &Me, id: &str) -> Result<BoardRow, ApiError> {
    let b = board(state, id).await?;
    if access(state, me, &b).await? == Access::None {
        return Err(ApiError::not_found("Board not found"));
    }
    Ok(b)
}
/// The board owner or a manager/admin (assertBoardAdmin).
async fn admin(state: &Shared, me: &Me, id: &str) -> Result<BoardRow, ApiError> {
    let b = board(state, id).await?;
    if b.created_by_id != me.id && !me.privileged() {
        return Err(ApiError::forbidden("Only the board owner or a manager can do this"));
    }
    Ok(b)
}
/// Any board id → its project (the top-level board), checked for access.
async fn root_of(state: &Shared, me: &Me, id: &str) -> Result<BoardRow, ApiError> {
    if me.role == "CLIENT" {
        return Err(ApiError::not_found("Board not found"));
    }
    let b = board(state, id).await?;
    let root = match &b.parent_board_id { Some(p) => board(state, p).await?, None => b };
    if access(state, me, &root).await? == Access::None {
        return Err(ApiError::not_found("Board not found"));
    }
    Ok(root)
}

// ───────────── Overview (getProjectSettings) ─────────────

pub async fn overview(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let root = root_of(&state, &me, &id).await?;
    let r: (String, Option<String>, String, Option<String>, Option<i32>, Option<NaiveDateTime>, String, i64) = sqlx::query_as(
        r#"select name, description, color, client, "budgetHours", "archivedAt", "createdById",
           (select count(*) from "BoardMember" m where m."boardId" = b.id) from "Board" b where id = $1"#,
    )
    .bind(&root.id)
    .fetch_one(&state.db)
    .await?;
    let fields: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as(r#"select id, name, type, options from "BoardField" where "boardId" = $1 order by position, "createdAt""#)
            .bind(&root.id)
            .fetch_all(&state.db)
            .await?;
    let fields: Vec<Value> = fields
        .into_iter()
        .map(|(id, name, kind, opts)| {
            let options: Vec<String> = opts.and_then(|o| serde_json::from_str(&o).ok()).unwrap_or_default();
            json!({ "id": id, "name": name, "type": kind, "options": options })
        })
        .collect();
    let milestones: Vec<(String, String, NaiveDateTime)> = sqlx::query_as(r#"select id, title, date from "Milestone" where "boardId" = $1 order by date"#)
        .bind(&root.id)
        .fetch_all(&state.db)
        .await?;
    let automations: Vec<(String, String, bool, i32)> =
        sqlx::query_as(r#"select id, name, enabled, runs from "BoardAutomation" where "boardId" = $1 order by "createdAt""#)
            .bind(&root.id)
            .fetch_all(&state.db)
            .await?;
    let subs: Vec<(String, String, String, Option<NaiveDateTime>)> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b.color, b."archivedAt" from "Board" b where b."parentBoardId" = $3 and {}
           order by b.position, b."createdAt""#,
        crate::boards::VISIBLE
    ))
    .bind(&me.id)
    .bind(me.privileged())
    .bind(&root.id)
    .fetch_all(&state.db)
    .await?;
    let sub_ids: Vec<String> = subs.iter().map(|s| s.0.clone()).collect();
    let legacy: Vec<(String, String, String, String, bool)> = sqlx::query_as(
        r#"select a.id, a."boardId", b.name, a.name, a.enabled from "BoardAutomation" a join "Board" b on b.id = a."boardId"
           where a."boardId" = any($1) order by b.position, a."createdAt""#,
    )
    .bind(&sub_ids)
    .fetch_all(&state.db)
    .await?;
    let mut all_ids = sub_ids.clone();
    all_ids.push(root.id.clone());
    let (trash,): (i64,) = sqlx::query_as(r#"select count(*) from "TrashedTask" where "boardId" = any($1)"#).bind(&all_ids).fetch_one(&state.db).await?;
    Ok(Json(json!({
        "root": {
            "id": root.id, "name": r.0, "description": r.1, "color": r.2, "client": r.3, "budgetHours": r.4,
            "archived": r.5.is_some(), "memberCount": r.7, "fields": fields,
            "milestones": milestones.into_iter().map(|(id, title, d)| json!({ "id": id, "title": title, "date": iso(d) })).collect::<Vec<_>>(),
        },
        "canManage": r.6 == me.id || me.privileged(),
        "automations": automations.into_iter().map(|(id, name, enabled, runs)| json!({ "id": id, "name": name, "enabled": enabled, "runs": runs })).collect::<Vec<_>>(),
        "legacyAutomations": legacy.into_iter().map(|(id, bid, bname, name, enabled)| json!({ "id": id, "boardId": bid, "boardName": bname, "name": name, "enabled": enabled })).collect::<Vec<_>>(),
        "activeSubBoards": subs.iter().filter(|s| s.3.is_none()).map(|s| json!({ "id": s.0, "name": s.1, "color": s.2 })).collect::<Vec<_>>(),
        "archivedSubBoards": subs.iter().filter_map(|s| s.3.map(|a| json!({ "id": s.0, "name": s.1, "color": s.2, "archivedAt": iso(a) }))).collect::<Vec<_>>(),
        "trashCount": trash,
    })))
}

// ───────────── Details & milestones ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    name: String,
    description: Option<String>,
    color: String,
    client: Option<String>,
    budget_hours: Option<i64>,
}

pub async fn update_details(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(d): Json<Details>) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    let name = d.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad("Board name is required"));
    }
    let clean = |s: Option<String>, max: usize| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(|s| s.chars().take(max).collect::<String>());
    if name.chars().count() > 80 || d.description.as_deref().map(|s| s.trim().chars().count() > 300).unwrap_or(false) || d.client.as_deref().map(|s| s.trim().chars().count() > 80).unwrap_or(false) {
        return Err(ApiError::bad("Check the fields and try again"));
    }
    if !util::is_hex_color(&d.color) {
        return Err(ApiError::bad("Pick a colour"));
    }
    if d.budget_hours.map(|h| !(0..=100000).contains(&h)).unwrap_or(false) {
        return Err(ApiError::bad("Enter 0 or more hours"));
    }
    let budget_hours = d.budget_hours.filter(|h| *h > 0).map(|h| h as i32);
    // Once Finance has set a budget, only owners and finance change its hours (Finance → Budgets).
    let budget: Option<(String,)> = sqlx::query_as(r#"select type from "ProjectBudget" where "boardId" = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let can_see_pay = me.role == "ADMIN" || me.role == "FINANCE";
    let lock_hours = budget.is_some() && !can_see_pay;
    sqlx::query(r#"update "Board" set name = $2, description = $3, color = $4, client = $5, "budgetHours" = case when $7 then "budgetHours" else $6 end where id = $1"#)
        .bind(&id)
        .bind(name)
        .bind(clean(d.description, 300))
        .bind(&d.color)
        .bind(clean(d.client, 80))
        .bind(budget_hours)
        .bind(lock_hours)
        .execute(&state.db)
        .await?;
    if let (Some((kind,)), false, Some(h)) = (budget, lock_hours, budget_hours) {
        if kind == "HOURS" {
            sqlx::query(r#"update "ProjectBudget" set hours = $2, "updatedAt" = $3 where "boardId" = $1"#).bind(&id).bind(h).bind(util::now()).execute(&state.db).await?;
        }
    }
    ok()
}

pub async fn add_milestone(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    let v = body(&b);
    let title = v["title"].as_str().unwrap_or_default().trim().to_string();
    if title.is_empty() || title.chars().count() > 80 {
        return Err(ApiError::bad("Name the milestone"));
    }
    let date = v["date"].as_str().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).ok_or_else(|| ApiError::bad("Pick a date"))?;
    let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "Milestone" where "boardId" = $1"#).bind(&id).fetch_one(&state.db).await?;
    if n >= 30 {
        return Err(ApiError::bad("A board can have up to 30 milestones"));
    }
    // parseIsoDate: a plain date is stored at UTC midnight.
    sqlx::query(r#"insert into "Milestone" (id, "boardId", title, date) values ($1, $2, $3, $4)"#)
        .bind(util::new_id())
        .bind(&id)
        .bind(&title)
        .bind(date.and_hms_opt(0, 0, 0).unwrap())
        .execute(&state.db)
        .await?;
    ok()
}

pub async fn delete_milestone(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let m: Option<(String,)> = sqlx::query_as(r#"select "boardId" from "Milestone" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((board_id,)) = m else { return ok() };
    admin(&state, &me, &board_id).await?;
    sqlx::query(r#"delete from "Milestone" where id = $1"#).bind(&id).execute(&state.db).await?;
    ok()
}

// ───────────── Members & access ─────────────

pub async fn members(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let b = viewable(&state, &me, &id).await?;
    let owner: Option<(String, String, String)> = sqlx::query_as(r#"select id, name, "avatarColor" from "User" where id = $1"#).bind(&b.created_by_id).fetch_optional(&state.db).await?;
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        r#"select m."userId", u.name, u.email, u."avatarColor", m.role from "BoardMember" m join "User" u on u.id = m."userId"
           where m."boardId" = $1 and u.active and u.role <> 'CLIENT' order by m."createdAt""#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let people: Vec<(String, String, String, String, String)> =
        sqlx::query_as(r#"select id, name, email, "avatarColor", role from "User" where active and role <> 'CLIENT' order by name"#).fetch_all(&state.db).await?;
    Ok(Json(json!({
        "canManage": b.created_by_id == me.id || me.privileged(),
        "owner": owner.map(|(id, name, c)| json!({ "id": id, "name": name, "avatarColor": c })),
        "members": rows.into_iter().map(|(u, n, e, c, r)| json!({ "userId": u, "name": n, "email": e, "avatarColor": c, "role": if r == "VIEWER" { "VIEWER" } else { "EDITOR" } })).collect::<Vec<_>>(),
        "people": people.into_iter().map(|(id, n, e, c, r)| json!({ "id": id, "name": n, "email": e, "avatarColor": c, "role": r })).collect::<Vec<_>>(),
    })))
}

fn role(v: &Value) -> Result<String, ApiError> {
    v["role"].as_str().filter(|r| ROLES.contains(r)).map(str::to_string).ok_or_else(|| ApiError::bad("Invalid input"))
}

pub async fn add_member(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    let v = body(&b);
    let r = role(&v)?;
    let target: Option<(String,)> = sqlx::query_as(r#"select id from "User" where id = $1 and active and role <> 'CLIENT'"#)
        .bind(v["userId"].as_str().unwrap_or_default())
        .fetch_optional(&state.db)
        .await?;
    let (target,) = target.ok_or_else(|| ApiError::bad("Pick someone from the workspace"))?;
    // Adding the first member restricts the board, so the person doing it keeps access too.
    let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "BoardMember" where "boardId" = $1"#).bind(&id).fetch_one(&state.db).await?;
    if n == 0 && target != me.id {
        sqlx::query(r#"insert into "BoardMember" ("boardId", "userId", role) values ($1, $2, 'EDITOR') on conflict do nothing"#).bind(&id).bind(&me.id).execute(&state.db).await?;
    }
    sqlx::query(r#"insert into "BoardMember" ("boardId", "userId", role) values ($1, $2, $3) on conflict ("boardId", "userId") do update set role = excluded.role"#)
        .bind(&id)
        .bind(&target)
        .bind(&r)
        .execute(&state.db)
        .await?;
    ok()
}

pub async fn set_member_role(State(state): State<Shared>, me: Me, Path((id, user)): Path<(String, String)>, b: Bytes) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    let r = role(&body(&b))?;
    let done = sqlx::query(r#"update "BoardMember" set role = $3 where "boardId" = $1 and "userId" = $2"#).bind(&id).bind(&user).bind(&r).execute(&state.db).await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::bad("That person isn't a member"));
    }
    ok()
}

pub async fn remove_member(State(state): State<Shared>, me: Me, Path((id, user)): Path<(String, String)>) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    sqlx::query(r#"delete from "BoardMember" where "boardId" = $1 and "userId" = $2"#).bind(&id).bind(&user).execute(&state.db).await?;
    ok()
}

/// Remove every member: the board is open to the whole workspace again.
pub async fn open_to_everyone(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    sqlx::query(r#"delete from "BoardMember" where "boardId" = $1"#).bind(&id).execute(&state.db).await?;
    ok()
}

// ───────────── Custom fields ─────────────

pub async fn save_field(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    let v = body(&b);
    let name = v["name"].as_str().unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad("Name the field"));
    }
    if name.chars().count() > 40 {
        return Err(ApiError::bad("Use up to 40 characters"));
    }
    let kind = v["type"].as_str().filter(|t| FIELD_TYPES.contains(t)).ok_or_else(|| ApiError::bad("Invalid input"))?.to_string();
    let mut options: Vec<String> = vec![];
    for o in v["options"].as_array().cloned().unwrap_or_default() {
        let o = o.as_str().unwrap_or_default().trim().to_string();
        if o.is_empty() || o.chars().count() > 40 {
            return Err(ApiError::bad("Options can be up to 40 characters"));
        }
        if !options.contains(&o) {
            options.push(o);
        }
    }
    if options.len() > 20 {
        return Err(ApiError::bad("Up to 20 options"));
    }
    if kind == "SELECT" && options.is_empty() {
        return Err(ApiError::bad("Add at least one option"));
    }
    let opts = (kind == "SELECT").then(|| serde_json::to_string(&options).unwrap_or_default());
    let field_id = v["id"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let siblings: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "BoardField" where "boardId" = $1"#).bind(&id).fetch_all(&state.db).await?;
    if siblings.iter().any(|(sid, n)| Some(sid) != field_id.as_ref() && n.trim().to_lowercase() == name.to_lowercase()) {
        return Err(ApiError::bad(format!("This board already has a field called “{name}”.")));
    }
    match field_id {
        Some(fid) => {
            let existing: Option<(String,)> = sqlx::query_as(r#"select type from "BoardField" where id = $1 and "boardId" = $2"#).bind(&fid).bind(&id).fetch_optional(&state.db).await?;
            let (old_kind,) = existing.ok_or_else(|| ApiError::bad("That field no longer exists"))?;
            sqlx::query(r#"update "BoardField" set name = $2, type = $3, options = $4 where id = $1"#).bind(&fid).bind(&name).bind(&kind).bind(&opts).execute(&state.db).await?;
            // A changed type (or removed option) would leave values that no longer fit — clear them.
            if old_kind != kind {
                sqlx::query(r#"delete from "TaskFieldValue" where "fieldId" = $1"#).bind(&fid).execute(&state.db).await?;
            } else if kind == "SELECT" {
                sqlx::query(r#"delete from "TaskFieldValue" where "fieldId" = $1 and not (value = any($2))"#).bind(&fid).bind(&options).execute(&state.db).await?;
            }
        }
        None => {
            if siblings.len() >= 20 {
                return Err(ApiError::bad("A board can have up to 20 custom fields"));
            }
            let (max,): (Option<i32>,) = sqlx::query_as(r#"select max(position) from "BoardField" where "boardId" = $1"#).bind(&id).fetch_one(&state.db).await?;
            sqlx::query(r#"insert into "BoardField" (id, "boardId", name, type, options, position) values ($1, $2, $3, $4, $5, $6)"#)
                .bind(util::new_id())
                .bind(&id)
                .bind(&name)
                .bind(&kind)
                .bind(&opts)
                .bind(max.unwrap_or(-1) + 1)
                .execute(&state.db)
                .await?;
        }
    }
    ok()
}

pub async fn delete_field(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let f: Option<(String,)> = sqlx::query_as(r#"select "boardId" from "BoardField" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((board_id,)) = f else { return ok() };
    admin(&state, &me, &board_id).await?;
    sqlx::query(r#"delete from "BoardField" where id = $1"#).bind(&id).execute(&state.db).await?;
    ok()
}

// ───────────── Trash (whole project) ─────────────

pub async fn project_trash(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let root = root_of(&state, &me, &id).await?;
    sqlx::query(r#"delete from "TrashedTask" where "deletedAt" < $1"#).bind(util::now() - chrono::Duration::days(TRASH_DAYS)).execute(&state.db).await?;
    let rows: Vec<(String, String, NaiveDateTime, Option<String>, String)> = sqlx::query_as(
        r#"select t.id, t.title, t."deletedAt", u.name, b.name from "TrashedTask" t join "Board" b on b.id = t."boardId"
           left join "User" u on u.id = t."deletedById"
           where b.id = $1 or b."parentBoardId" = $1 order by t."deletedAt" desc limit 200"#,
    )
    .bind(&root.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, title, at, by, board)| json!({ "id": id, "title": title, "deletedAt": iso(at),
            "purgeAt": iso(at + chrono::Duration::days(TRASH_DAYS)), "deletedBy": by.unwrap_or("Someone".into()), "boardName": board }))
        .collect::<Vec<_>>())))
}

// ───────────── Archive, delete, template ─────────────

pub async fn set_archived(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    admin(&state, &me, &id).await?;
    let archived = body(&b)["archived"].as_bool().ok_or_else(|| ApiError::bad("Invalid input"))?;
    sqlx::query(r#"update "Board" set "archivedAt" = $2 where id = $1"#).bind(&id).bind(archived.then(util::now)).execute(&state.db).await?;
    ok()
}

/// Deletes the board, or the project with all its boards (cascades); logged time stays on timesheets.
/// Returns where to go next: the project for a board, the projects list for a project.
pub async fn delete_board(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let Some(b) = load_board(&state, &id).await? else { return Ok(Json(json!({ "redirect": "/projects" }))) };
    if b.created_by_id != me.id && !me.privileged() {
        return Err(ApiError::forbidden("Not allowed"));
    }
    sqlx::query(r#"delete from "Board" where id = $1"#).bind(&id).execute(&state.db).await?;
    Ok(Json(json!({ "redirect": match b.parent_board_id { Some(p) => format!("/boards/{p}"), None => "/projects".to_string() } })))
}

/// "Duplicate as a template": a new board with the same columns and automations (column ids remapped), no tasks.
pub async fn save_as_template(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let src = viewable(&state, &me, &id).await?;
    let d: (Option<String>,) = sqlx::query_as(r#"select description from "Board" where id = $1"#).bind(&id).fetch_one(&state.db).await?;
    let cols: Vec<(String, String, String, i32)> = sqlx::query_as(r#"select id, name, color, position from "Column" where "boardId" = $1 order by position"#).bind(&id).fetch_all(&state.db).await?;
    let autos: Vec<(String, String, String, String, bool)> =
        sqlx::query_as(r#"select name, trigger, conditions, actions, enabled from "BoardAutomation" where "boardId" = $1"#).bind(&id).fetch_all(&state.db).await?;
    let new_id = util::new_id();
    let name: String = format!("{} — template", src.name).chars().take(80).collect();
    let mut tx = state.db.begin().await?;
    sqlx::query(r#"insert into "Board" (id, name, description, color, client, "createdById") values ($1, $2, $3, $4, $5, $6)"#)
        .bind(&new_id)
        .bind(&name)
        .bind(&d.0)
        .bind(&src.color)
        .bind(&src.client)
        .bind(&me.id)
        .execute(&mut *tx)
        .await?;
    let mut map: Vec<(String, String)> = vec![];
    for (cid, cname, color, pos) in cols {
        let nid = util::new_id();
        sqlx::query(r#"insert into "Column" (id, "boardId", name, color, position) values ($1, $2, $3, $4, $5)"#)
            .bind(&nid)
            .bind(&new_id)
            .bind(&cname)
            .bind(&color)
            .bind(pos)
            .execute(&mut *tx)
            .await?;
        map.push((cid, nid));
    }
    let remap = |s: &str| map.iter().fold(s.to_string(), |acc, (from, to)| acc.replace(&format!("\"{from}\""), &format!("\"{to}\"")));
    for (n, t, c, a, enabled) in autos {
        sqlx::query(r#"insert into "BoardAutomation" (id, "boardId", name, trigger, conditions, actions, enabled, "createdById") values ($1, $2, $3, $4, $5, $6, $7, $8)"#)
            .bind(util::new_id())
            .bind(&new_id)
            .bind(&n)
            .bind(remap(&t))
            .bind(remap(&c))
            .bind(remap(&a))
            .bind(enabled)
            .bind(&me.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": new_id })))
}

// ───────────── Older per-board automation rules ─────────────

async fn automation_board(state: &Shared, me: &Me, id: &str) -> Result<(), ApiError> {
    let a: Option<(String,)> = sqlx::query_as(r#"select "boardId" from "BoardAutomation" where id = $1"#).bind(id).fetch_optional(&state.db).await?;
    let (board_id,) = a.ok_or_else(|| ApiError::bad("Automation not found"))?;
    admin(state, me, &board_id).await?;
    Ok(())
}

pub async fn set_automation_enabled(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    automation_board(&state, &me, &id).await?;
    let enabled = body(&b)["enabled"].as_bool().ok_or_else(|| ApiError::bad("Invalid input"))?;
    sqlx::query(r#"update "BoardAutomation" set enabled = $2 where id = $1"#).bind(&id).bind(enabled).execute(&state.db).await?;
    ok()
}

pub async fn delete_automation(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    automation_board(&state, &me, &id).await?;
    sqlx::query(r#"delete from "BoardAutomation" where id = $1"#).bind(&id).execute(&state.db).await?;
    ok()
}

// ───────────── Automations page (boards/[id]/automations) ─────────────

#[derive(Deserialize, serde::Serialize)]
struct RuleIn {
    name: String,
    trigger: auto::Trigger,
    #[serde(default)]
    conditions: Vec<auto::Condition>,
    actions: Vec<auto::Action>,
}

/// Parse and check a rule the way RuleSchema does.
fn parse_rule(v: &Value) -> Result<RuleIn, ApiError> {
    let mut r: RuleIn = serde_json::from_value(v.clone()).map_err(|_| ApiError::bad("Invalid input"))?;
    r.name = r.name.trim().to_string();
    if r.name.is_empty() {
        return Err(ApiError::bad("Give the rule a name"));
    }
    if r.actions.is_empty() {
        return Err(ApiError::bad("Add at least one action"));
    }
    for a in r.actions.iter_mut() {
        if let auto::Action::AddLabel { label } = a { *label = label.trim().to_string(); if label.contains(',') { return Err(ApiError::bad("Labels can't contain commas")); } }
    }
    for c in r.conditions.iter_mut() {
        if let auto::Condition::LabelHas { label } = c { *label = label.trim().to_string(); }
    }
    if r.name.chars().count() > 80 || !auto::valid(&r.trigger, &r.conditions, &r.actions) {
        return Err(ApiError::bad("Check the rule and try again"));
    }
    Ok(r)
}

/// assertRuleRefs: columns from this board, active non-client people, channels the user can post in.
async fn check_refs(state: &Shared, me: &Me, r: &RuleIn, board_id: &str) -> Result<(), ApiError> {
    let cols: Vec<(String,)> = sqlx::query_as(r#"select id from "Column" where "boardId" = $1"#).bind(board_id).fetch_all(&state.db).await?;
    let has = |c: &String| cols.iter().any(|x| &x.0 == c);
    let mut col_ids: Vec<&String> = vec![];
    if let auto::Trigger::Moved { column_id: Some(c) } = &r.trigger { col_ids.push(c); }
    for c in &r.conditions { if let auto::Condition::InColumn { column_id } = c { col_ids.push(column_id); } }
    for a in &r.actions { if let auto::Action::MoveTo { column_id } = a { col_ids.push(column_id); } }
    if col_ids.iter().any(|c| !has(c)) {
        return Err(ApiError::bad("A rule can only use columns from this board"));
    }
    let mut users: Vec<String> = vec![];
    for c in &r.conditions { if let auto::Condition::AssigneeIs { user_id: Some(u) } = c { users.push(u.clone()); } }
    for a in &r.actions {
        match a {
            auto::Action::Assign { user_id } => users.push(user_id.clone()),
            auto::Action::Notify { to, user_id } if to == "USER" => users.push(user_id.clone().unwrap_or_default()),
            _ => {}
        }
    }
    users.sort();
    users.dedup();
    if !users.is_empty() {
        let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "User" where id = any($1) and active and role <> 'CLIENT'"#).bind(&users).fetch_one(&state.db).await?;
        if n as usize != users.len() {
            return Err(ApiError::bad("Pick an active person"));
        }
    }
    for a in &r.actions {
        if let auto::Action::PostIn { channel_id } = a {
            let ch: Option<(bool, bool, bool)> = sqlx::query_as(
                r#"select "isDirect", "isPrivate", exists(select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = $2) from "Channel" c where id = $1"#,
            ).bind(channel_id).bind(&me.id).fetch_optional(&state.db).await?;
            if !matches!(ch, Some((false, private, member)) if !private || member) {
                return Err(ApiError::bad("Pick a channel you can post in"));
            }
        }
    }
    Ok(())
}

pub async fn automations_page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let root = root_of(&state, &me, &id).await?;
    let can_manage = root.created_by_id == me.id || me.privileged();
    let columns: Vec<(String, String, String)> =
        sqlx::query_as(r#"select id, name, color from "Column" where "boardId" = $1 order by position"#).bind(&root.id).fetch_all(&state.db).await?;
    let users: Vec<(String, String)> =
        sqlx::query_as(r#"select id, name from "User" where active and role <> 'CLIENT' order by name"#).fetch_all(&state.db).await?;
    let channels: Vec<(String, String)> = sqlx::query_as(
        r#"select id, name from "Channel" c where not "isDirect" and (not "isPrivate" or exists(select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = $1)) order by name"#,
    ).bind(&me.id).fetch_all(&state.db).await?;
    type Row = (String, String, String, String, String, bool, i32, Option<NaiveDateTime>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        r#"select id, name, trigger, conditions, actions, enabled, runs, "lastRunAt", "lastRunNote" from "BoardAutomation" where "boardId" = $1 order by "createdAt""#,
    ).bind(&root.id).fetch_all(&state.db).await?;
    let rules: Vec<Value> = rows.into_iter().filter_map(|(rid, name, t, c, a, enabled, runs, last, note)| {
        let rule = parse_rule(&json!({
            "name": name,
            "trigger": serde_json::from_str::<Value>(&t).ok()?,
            "conditions": serde_json::from_str::<Value>(&c).ok()?,
            "actions": serde_json::from_str::<Value>(&a).ok()?,
        })).ok()?;
        Some(json!({ "id": rid, "enabled": enabled, "runs": runs, "lastRunAt": last.map(iso), "lastRunNote": note, "rule": rule }))
    }).collect();
    let legacy: Vec<(String, String, String, bool)> = sqlx::query_as(
        r#"select a.id, b.name, a.name, a.enabled from "BoardAutomation" a join "Board" b on b.id = a."boardId"
           where b."parentBoardId" = $1 order by a."createdAt""#,
    ).bind(&root.id).fetch_all(&state.db).await?;
    let mut legacy_out = vec![];
    for (lid, bname, name, enabled) in legacy {
        // only boards this person can see
        let (bid,): (String,) = sqlx::query_as(r#"select "boardId" from "BoardAutomation" where id = $1"#).bind(&lid).fetch_one(&state.db).await?;
        if let Ok(b) = board(&state, &bid).await {
            if access(&state, &me, &b).await? != Access::None {
                legacy_out.push(json!({ "id": lid, "boardName": bname, "name": name, "enabled": enabled }));
            }
        }
    }
    Ok(Json(json!({
        "board": { "id": root.id, "name": root.name, "color": root.color },
        "canManage": can_manage,
        "columns": columns.into_iter().map(|(i, n, c)| json!({ "id": i, "name": n, "color": c })).collect::<Vec<_>>(),
        "users": users.into_iter().map(|(i, n)| json!({ "id": i, "name": n })).collect::<Vec<_>>(),
        "channels": channels.into_iter().map(|(i, n)| json!({ "id": i, "name": n })).collect::<Vec<_>>(),
        "rules": rules,
        "legacy": legacy_out,
    })))
}

/// saveAutomation: body {id?: string, rule}. Returns {id}.
pub async fn save_automation(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    let root = root_of(&state, &me, &id).await?;
    admin(&state, &me, &root.id).await?;
    let v = body(&b);
    let r = parse_rule(&v["rule"])?;
    check_refs(&state, &me, &r, &root.id).await?;
    let (t, c, a) = (serde_json::to_string(&r.trigger).unwrap_or_default(), serde_json::to_string(&r.conditions).unwrap_or_default(), serde_json::to_string(&r.actions).unwrap_or_default());
    let saved = if let Some(aid) = v["id"].as_str() {
        let existing: Option<(String,)> = sqlx::query_as(r#"select "boardId" from "BoardAutomation" where id = $1"#).bind(aid).fetch_optional(&state.db).await?;
        if existing.map(|e| e.0) != Some(root.id.clone()) {
            return Err(ApiError::bad("Automation not found"));
        }
        sqlx::query(r#"update "BoardAutomation" set name = $2, trigger = $3, conditions = $4, actions = $5 where id = $1"#)
            .bind(aid).bind(&r.name).bind(&t).bind(&c).bind(&a).execute(&state.db).await?;
        aid.to_string()
    } else {
        let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "BoardAutomation" where "boardId" = $1"#).bind(&root.id).fetch_one(&state.db).await?;
        if n >= 25 {
            return Err(ApiError::bad("A board can have up to 25 automations"));
        }
        let nid = util::new_id();
        sqlx::query(r#"insert into "BoardAutomation" (id, "boardId", name, trigger, conditions, actions, "createdById") values ($1, $2, $3, $4, $5, $6, $7)"#)
            .bind(&nid).bind(&root.id).bind(&r.name).bind(&t).bind(&c).bind(&a).bind(&me.id).execute(&state.db).await?;
        nid
    };
    Ok(Json(json!({ "id": saved })))
}

/// testAutomation: which open tasks would this rule act on right now? Changes nothing.
pub async fn test_automation(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    let root = root_of(&state, &me, &id).await?;
    let r = parse_rule(&body(&b)["rule"])?;
    let col = match &r.trigger { auto::Trigger::Moved { column_id } => column_id.clone(), _ => None };
    let pri = match &r.trigger { auto::Trigger::Priority { priority } => priority.clone(), _ => None };
    let tasks: Vec<auto::TaskState> = sqlx::query_as(
        r#"select id, "boardId" as board_id, "columnId" as column_id, title, priority, labels, "assigneeId" as assignee_id, "createdById" as created_by_id
           from "Task" where "boardId" = $1 and "archivedAt" is null and ($2::text is null or "columnId" = $2) and ($3::text is null or priority = $3)
           order by "createdAt" limit 500"#,
    ).bind(&root.id).bind(col).bind(pri).fetch_all(&state.db).await?;
    let hits: Vec<&auto::TaskState> = tasks.iter().filter(|t| auto::holds(&r.conditions, t)).collect();
    Ok(Json(json!({ "count": hits.len(), "examples": hits.iter().take(3).map(|t| t.title.clone()).collect::<Vec<_>>() })))
}

// ───────────── CSV export ─────────────

/// CSV cell: quote, escape quotes and neutralise spreadsheet formula injection (src/lib/csv.ts).
fn cell(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}
fn file_safe(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || "._-".contains(c) {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(60).collect();
    if out.is_empty() { "export".into() } else { out }
}

type ExportRow = (String, String, Option<String>, String, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<i32>, i64, i64, i64, Option<String>, Option<String>, NaiveDateTime);

pub async fn export_csv(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> Result<Response, ApiError> {
    let b = viewable(&state, &me, &id).await?;
    let rows: Vec<ExportRow> = sqlx::query_as(
        r#"select t.title, c.name, u.name, t.priority, t."startDate", t."dueDate", t."estimateMinutes",
             coalesce((select sum(e."durationSec") from "TimeEntry" e where e."taskId" = t.id and e."endedAt" is not null), 0)::bigint,
             (select count(*) from "ChecklistItem" i where i."taskId" = t.id and i.done),
             (select count(*) from "ChecklistItem" i where i."taskId" = t.id),
             t.labels, t."statusNote", t."createdAt"
           from "Task" t join "Column" c on c.id = t."columnId" left join "User" u on u.id = t."assigneeId"
           where t."boardId" = $1 order by c.position, t.position"#,
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let d = |x: Option<NaiveDateTime>| x.map(|x| x.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let mut lines = vec![["Task", "Status", "Assignee", "Priority", "Start", "Due", "Estimate (h)", "Logged (h)", "Checklist", "Labels", "Blocker", "Created"].map(cell).join(",")];
    for r in rows {
        let est = r.6.filter(|m| *m > 0).map(|m| format!("{:.2}", m as f64 / 60.0)).unwrap_or_default();
        let check = if r.9 > 0 { format!("{}/{}", r.8, r.9) } else { String::new() };
        let cells = [r.0, r.1, r.2.unwrap_or_default(), r.3.to_lowercase(), d(r.4), d(r.5), est, format!("{:.2}", r.7 as f64 / 3600.0), check, r.10.unwrap_or_default(), r.11.unwrap_or_default(), d(Some(r.12))];
        lines.push(cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
    }
    let name = format!("{}-{}.csv", file_safe(&b.name), util::now().format("%Y-%m-%d"));
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        lines.join("\r\n"),
    )
        .into_response())
}
