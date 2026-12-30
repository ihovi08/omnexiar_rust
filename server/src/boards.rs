//! Projects › Boards › Tasks. A project is a top-level Board row (parentBoardId is null); its boards are Board rows
//! whose parentBoardId is the project; tasks always live on a board, never on the project itself.
//! Access rules follow src/lib/board-access.ts; counts follow getBoardsList in src/lib/queries.ts.
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Boards a person may see ($1 = their id, $2 = ADMIN/MANAGER): no members, they're a member, or they made it.
pub const VISIBLE: &str =r#"($2 or not exists (select 1 from "BoardMember" m where m."boardId" = b.id)
    or exists (select 1 from "BoardMember" m where m."boardId" = b.id and m."userId" = $1) or b."createdById" = $1)"#;

const DEFAULT_COLUMNS: [(&str, &str); 4] = [("To do", "#CCCCCC"), ("In progress", "#6AA8F8"), ("Review", "#FFB547"), ("Done", "#52E08A")];
const PROJECT_TASK_ERROR: &str = "Add tasks to one of the project's boards.";

#[derive(sqlx::FromRow, Clone)]
pub struct BoardRow {
    pub id: String,
    pub name: String,
    pub color: String,
    pub client: Option<String>,
    pub created_by_id: String,
    pub parent_board_id: Option<String>,
    pub archived_at: Option<NaiveDateTime>,
}

pub async fn load_board(state: &Shared, id: &str) -> Result<Option<BoardRow>, ApiError> {
    Ok(sqlx::query_as(
        r#"select id, name, color, client, "createdById" as created_by_id, "parentBoardId" as parent_board_id,
           "archivedAt" as archived_at from "Board" where id = $1"#,
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?)
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub enum Access {
    None,
    View,
    Edit,
}

pub async fn access(state: &Shared, me: &Me, b: &BoardRow) -> Result<Access, ApiError> {
    if me.privileged() || b.created_by_id == me.id {
        return Ok(Access::Edit);
    }
    let members: Vec<(String, String)> = sqlx::query_as(r#"select "userId", role from "BoardMember" where "boardId" = $1"#)
        .bind(&b.id)
        .fetch_all(&state.db)
        .await?;
    if members.is_empty() {
        return Ok(Access::Edit);
    }
    Ok(match members.iter().find(|(u, _)| *u == me.id) {
        Some((_, role)) if role == "VIEWER" => Access::View,
        Some(_) => Access::Edit,
        None => Access::None,
    })
}

/// Edit rights on a live board: archived boards, and boards in an archived project, are read-only.
pub async fn assert_edit(state: &Shared, me: &Me, b: &BoardRow) -> Result<(), ApiError> {
    match access(state, me, b).await? {
        Access::None => return Err(ApiError::not_found("Board not found")),
        Access::View => return Err(ApiError::forbidden("You can view this board but not change it.")),
        Access::Edit => {}
    }
    let parent_archived = match &b.parent_board_id {
        Some(p) => load_board(state, p).await?.map(|p| p.archived_at.is_some()).unwrap_or(false),
        None => false,
    };
    if b.archived_at.is_some() || parent_archived {
        return Err(ApiError::bad("This board is archived. Restore it to make changes."));
    }
    Ok(())
}

// ---------- Projects list ----------

#[derive(sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCard {
    id: String,
    name: String,
    description: Option<String>,
    color: String,
    client: Option<String>,
    created_by: String,
    total: i64,
    done: i64,
    updated_at: NaiveDateTime,
}

/// Top-level boards only. Their task counts include the tasks of their live boards; "done" = in a board's last column.
pub async fn list_projects(State(state): State<Shared>, me: Me) -> ApiResult<Vec<ProjectCard>> {
    let sql = format!(
        r#"with vis as (select b.* from "Board" b where {VISIBLE}),
        proj as (select * from vis where "parentBoardId" is null and "archivedAt" is null),
        scope as (
          select p.id as pid, p.id as bid from proj p
          union all
          select s."parentBoardId", s.id from vis s where s."archivedAt" is null and s."parentBoardId" in (select id from proj)
        ),
        lastcol as (select distinct on ("boardId") "boardId", id from "Column" order by "boardId", position desc),
        counts as (
          select sc.pid, count(*) as total, count(*) filter (where t."columnId" = lc.id) as done, max(t."updatedAt") as upd
          from scope sc join "Task" t on t."boardId" = sc.bid and t."archivedAt" is null
          left join lastcol lc on lc."boardId" = t."boardId"
          group by sc.pid
        )
        select p.id, p.name, p.description, p.color, p.client, u.name as created_by,
               coalesce(c.total, 0) as total, coalesce(c.done, 0) as done,
               greatest(p."createdAt", c.upd) as updated_at
        from proj p join "User" u on u.id = p."createdById" left join counts c on c.pid = p.id
        order by p."createdAt""#
    );
    let rows = sqlx::query_as(&sql).bind(&me.id).bind(me.privileged()).fetch_all(&state.db).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct NewProject {
    name: String,
    description: Option<String>,
    color: Option<String>,
}

pub async fn create_project(State(state): State<Shared>, me: Me, Json(body): Json<NewProject>) -> ApiResult<Value> {
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad("Give the project a name"));
    }
    if name.chars().count() > 80 {
        return Err(ApiError::bad("Keep the name to 80 characters or fewer"));
    }
    let description = body.description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    if description.as_ref().map(|d| d.chars().count() > 300).unwrap_or(false) {
        return Err(ApiError::bad("Keep the description to 300 characters or fewer"));
    }
    let color = body.color.filter(|c| util::is_hex_color(c)).unwrap_or_else(|| "#6AA8F8".into());
    let id = util::new_id();
    let mut tx = state.db.begin().await?;
    sqlx::query(r#"insert into "Board" (id, name, description, color, "createdById", "createdAt", position) values ($1, $2, $3, $4, $5, $6, 0)"#)
        .bind(&id)
        .bind(&name)
        .bind(&description)
        .bind(&color)
        .bind(&me.id)
        .bind(util::now())
        .execute(&mut *tx)
        .await?;
    for (i, (col, c)) in DEFAULT_COLUMNS.iter().enumerate() {
        sqlx::query(r#"insert into "Column" (id, "boardId", name, position, color) values ($1, $2, $3, $4, $5)"#)
            .bind(util::new_id())
            .bind(&id)
            .bind(col)
            .bind(i as i32)
            .bind(c)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

// ---------- Project page: the project, its boards (pills) and the open board's columns ----------

#[derive(sqlx::FromRow, Serialize)]
pub struct BoardPill {
    id: String,
    name: String,
    color: String,
    total: i64,
    done: i64,
}

#[derive(sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCard {
    id: String,
    column_id: String,
    title: String,
    priority: String,
    position: f64,
    assignee: Option<String>,
    comments: i64,
    logged_sec: i64,
    assignee_id: Option<String>,
    due_date: Option<NaiveDateTime>,
    start_date: Option<NaiveDateTime>,
    labels: Option<String>,
    status_note: Option<String>,
    estimate_minutes: Option<i32>,
    created_at: NaiveDateTime,
    checklist_total: i64,
    checklist_done: i64,
    has_description: bool,
}

const TASK_SELECT: &str = r#"select t.id, t."columnId" as column_id, t.title, t.priority, t.position, u.name as assignee, t."assigneeId" as assignee_id, t."dueDate" as due_date,
    t."startDate" as start_date, t.labels, t."statusNote" as status_note, t."estimateMinutes" as estimate_minutes, t."createdAt" as created_at,
    (select count(*) from "Comment" c where c."taskId" = t.id) as comments,
    (select count(*) from "ChecklistItem" k where k."taskId" = t.id) as checklist_total,
    (select count(*) from "ChecklistItem" k where k."taskId" = t.id and k.done) as checklist_done,
    coalesce(trim(t.description), '') <> '' as has_description,
    coalesce((select sum(e."durationSec") from "TimeEntry" e where e."taskId" = t.id), 0)::bigint as logged_sec
    from "Task" t left join "User" u on u.id = t."assigneeId""#;

pub async fn board_page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let asked = load_board(&state, &id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    if access(&state, &me, &asked).await? == Access::None {
        return Err(ApiError::not_found("Board not found"));
    }
    let project = match &asked.parent_board_id {
        Some(p) => load_board(&state, p).await?.ok_or_else(|| ApiError::not_found("Board not found"))?,
        None => asked.clone(),
    };
    let pills: Vec<BoardPill> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b.color,
           (select count(*) from "Task" t where t."boardId" = b.id and t."archivedAt" is null) as total,
           (select count(*) from "Task" t where t."boardId" = b.id and t."archivedAt" is null and t."columnId" =
              (select c.id from "Column" c where c."boardId" = b.id order by c.position desc limit 1)) as done
           from "Board" b where b."parentBoardId" = $3 and b."archivedAt" is null and {VISIBLE}
           order by b.position, b."createdAt""#
    ))
    .bind(&me.id)
    .bind(me.privileged())
    .bind(&project.id)
    .fetch_all(&state.db)
    .await?;

    // Opening a project opens its first board.
    let selected = if asked.parent_board_id.is_some() {
        Some(asked.clone())
    } else if let Some(first) = pills.first() {
        load_board(&state, &first.id).await?
    } else {
        None
    };
    let board = match &selected {
        None => Value::Null,
        Some(b) => {
            let columns: Vec<(String, String, String)> =
                sqlx::query_as(r#"select id, name, color from "Column" where "boardId" = $1 order by position"#)
                    .bind(&b.id)
                    .fetch_all(&state.db)
                    .await?;
            let tasks: Vec<TaskCard> = sqlx::query_as(&format!(
                r#"{TASK_SELECT} where t."boardId" = $1 and t."archivedAt" is null order by t.position"#
            ))
            .bind(&b.id)
            .fetch_all(&state.db)
            .await?;
            // Archived tasks with who archived them and where they were (Table view's Archived group).
            let archived: Vec<(Value,)> = sqlx::query_as(
                r#"select json_build_object('id', t.id, 'title', t.title, 'columnId', t."columnId", 'assignee', u.name,
                     'archivedAt', to_char(t."archivedAt", 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"'), 'archivedBy', a.name)
                   from "Task" t left join "User" u on u.id = t."assigneeId" left join "User" a on a.id = t."archivedById"
                   where t."boardId" = $1 and t."archivedAt" is not null order by t."archivedAt" desc limit 100"#,
            )
            .bind(&b.id)
            .fetch_all(&state.db)
            .await?;
            // The board's custom fields and each live task's values (Table view columns).
            let fields: Vec<(Value,)> = sqlx::query_as(
                r#"select json_build_object('id', id, 'name', name, 'type', type) from "BoardField" where "boardId" = $1 order by position, "createdAt""#,
            )
            .bind(&b.id)
            .fetch_all(&state.db)
            .await?;
            let values: Vec<(String, String, String)> = sqlx::query_as(
                r#"select v."taskId", v."fieldId", v.value from "TaskFieldValue" v join "Task" t on t.id = v."taskId"
                   where t."boardId" = $1 and t."archivedAt" is null"#,
            )
            .bind(&b.id)
            .fetch_all(&state.db)
            .await?;
            // Milestones (Timeline view).
            let milestones: Vec<(Value,)> = sqlx::query_as(
                r#"select json_build_object('id', id, 'title', title, 'date', to_char(date, 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"'))
                   from "Milestone" where "boardId" = $1 order by date"#,
            )
            .bind(&b.id)
            .fetch_all(&state.db)
            .await?;
            let milestones: Vec<Value> = milestones.into_iter().map(|(v,)| v).collect();
            let mut field_values = serde_json::Map::new();
            for (task, field, value) in values {
                let e = field_values.entry(task).or_insert_with(|| json!({}));
                e[field] = Value::String(value);
            }
            let columns: Vec<Value> = columns
                .into_iter()
                .map(|(cid, name, color)| {
                    let mine: Vec<&TaskCard> = tasks.iter().filter(|t| t.column_id == cid).collect();
                    let logged: i64 = mine.iter().map(|t| t.logged_sec).sum();
                    json!({ "id": cid, "name": name, "color": color, "loggedSec": logged, "tasks": mine })
                })
                .collect();
            let archived: Vec<Value> = archived.into_iter().map(|(v,)| v).collect();
            let fields: Vec<Value> = fields.into_iter().map(|(v,)| v).collect();
            json!({ "id": b.id, "name": b.name, "columns": columns, "archived": archived, "fields": fields, "fieldValues": field_values, "milestones": milestones })
        }
    };
    let can_edit = match &selected {
        Some(b) => access(&state, &me, b).await? == Access::Edit && b.archived_at.is_none() && project.archived_at.is_none(),
        None => access(&state, &me, &project).await? == Access::Edit && project.archived_at.is_none(),
    };
    let running: Option<(Option<String>,)> = sqlx::query_as(r#"select "taskId" from "TimeEntry" where "userId" = $1 and "endedAt" is null limit 1"#)
        .bind(&me.id)
        .fetch_optional(&state.db)
        .await?;
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where active and role <> 'CLIENT' order by name"#)
        .fetch_all(&state.db)
        .await?;
    let users: Vec<Value> = users.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
    Ok(Json(json!({
        "running": running.and_then(|r| r.0),
        "users": users,
        "project": { "id": project.id, "name": project.name, "color": project.color, "client": project.client },
        "boards": pills,
        "board": board,
        "canEdit": can_edit,
        // ArchivedBanner: the open board archived, or its project; who may restore (the owner of what's archived, or a manager).
        "archive": {
            "board": selected.as_ref().map(|b| b.archived_at.is_some() && b.id != project.id).unwrap_or(false),
            "project": project.archived_at.is_some(),
            "canManage": me.privileged() || match (&selected, project.archived_at.is_some()) {
                (_, true) | (None, _) => project.created_by_id == me.id,
                (Some(b), false) => b.created_by_id == me.id,
            },
        },
    })))
}

// ---------- Changes ----------

#[derive(Deserialize)]
pub struct NewBoard {
    name: String,
    description: Option<String>,
    color: Option<String>,
}

/// A board inside a project (src/lib/actions/sub-boards.ts): copies the project's columns and members, and the
/// project's first board takes over any tasks still sitting on the project itself.
pub async fn create_board(State(state): State<Shared>, me: Me, Path(project_id): Path<String>, Json(body): Json<NewBoard>) -> ApiResult<Value> {
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad("Give the board a name"));
    }
    if name.chars().count() > 80 {
        return Err(ApiError::bad("Keep the name to 80 characters or fewer"));
    }
    let parent = load_board(&state, &project_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    if parent.parent_board_id.is_some() {
        return Err(ApiError::bad("A board can't have boards inside it"));
    }
    if parent.archived_at.is_some() {
        return Err(ApiError::bad("Restore the project first"));
    }
    assert_edit(&state, &me, &parent).await?;
    let color = body.color.filter(|c| util::is_hex_color(c)).unwrap_or_else(|| "#6AA8F8".into());
    let description = body.description.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());

    let mut tx = state.db.begin().await?;
    let (existing, last): (i64, Option<i32>) =
        sqlx::query_as(r#"select count(*), max(position) from "Board" where "parentBoardId" = $1"#)
            .bind(&parent.id)
            .fetch_one(&mut *tx)
            .await?;
    let id = util::new_id();
    sqlx::query(
        r#"insert into "Board" (id, name, description, color, "createdById", "createdAt", "parentBoardId", client, position)
           values ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
    )
    .bind(&id)
    .bind(&name)
    .bind(&description)
    .bind(&color)
    .bind(&me.id)
    .bind(util::now())
    .bind(&parent.id)
    .bind(&parent.client)
    .bind(last.map(|p| p + 1).unwrap_or(0))
    .execute(&mut *tx)
    .await?;
    let cols: Vec<(String, String, i32)> = sqlx::query_as(r#"select name, color, position from "Column" where "boardId" = $1 order by position"#)
        .bind(&parent.id)
        .fetch_all(&mut *tx)
        .await?;
    for (n, c, p) in &cols {
        sqlx::query(r#"insert into "Column" (id, "boardId", name, position, color) values ($1, $2, $3, $4, $5)"#)
            .bind(util::new_id())
            .bind(&id)
            .bind(n)
            .bind(p)
            .bind(c)
            .execute(&mut *tx)
            .await?;
    }
    let mut members: Vec<(String, String)> = sqlx::query_as(r#"select "userId", role from "BoardMember" where "boardId" = $1"#)
        .bind(&parent.id)
        .fetch_all(&mut *tx)
        .await?;
    if !members.is_empty() && !members.iter().any(|(u, _)| *u == me.id) {
        members.push((me.id.clone(), "EDITOR".into()));
    }
    for (u, r) in &members {
        sqlx::query(r#"insert into "BoardMember" ("boardId", "userId", role, "createdAt") values ($1, $2, $3, $4)"#)
            .bind(&id)
            .bind(u)
            .bind(r)
            .bind(util::now())
            .execute(&mut *tx)
            .await?;
    }
    if existing == 0 {
        sqlx::query(r#"update "TaskActivity" set "boardId" = $2 where "taskId" in (select id from "Task" where "boardId" = $1)"#)
            .bind(&parent.id)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            r#"update "Task" t set "boardId" = $2, "columnId" = coalesce(
                 (select sc.id from "Column" sc join "Column" pc on pc.name = sc.name and pc.position = sc.position
                  where pc.id = t."columnId" and sc."boardId" = $2 limit 1),
                 (select sc.id from "Column" sc join "Column" pc on pc.name = sc.name where pc.id = t."columnId" and sc."boardId" = $2 limit 1),
                 (select id from "Column" where "boardId" = $2 order by position limit 1))
               where t."boardId" = $1"#,
        )
        .bind(&parent.id)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct NewTask {
    title: String,
}

pub async fn create_task(State(state): State<Shared>, me: Me, Path(column_id): Path<String>, Json(body): Json<NewTask>) -> ApiResult<TaskCard> {
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where active and role <> 'CLIENT'"#).fetch_all(&state.db).await?;
    let raw: String = body.title.chars().take(400).collect();
    let q = crate::quickadd::parse(&raw, &users);
    let title: String = q.title.chars().take(200).collect();
    if title.is_empty() {
        return Err(ApiError::bad("Give the task a title"));
    }
    let (board_id, column_name): (String, String) = sqlx::query_as(r#"select "boardId", name from "Column" where id = $1"#)
        .bind(&column_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Column not found"))?;
    let board = load_board(&state, &board_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    assert_edit(&state, &me, &board).await?;
    if board.parent_board_id.is_none() {
        return Err(ApiError::bad(PROJECT_TASK_ERROR));
    }
    let mut tx = state.db.begin().await?;
    let (max,): (Option<f64>,) = sqlx::query_as(r#"select max(position) from "Task" where "columnId" = $1"#)
        .bind(&column_id)
        .fetch_one(&mut *tx)
        .await?;
    let id = util::new_id();
    let now = util::now();
    sqlx::query(
        r#"insert into "Task" (id, "boardId", "columnId", title, position, priority, "clientHidden", "createdById", "createdAt", "updatedAt",
             "assigneeId", "dueDate", labels)
           values ($1, $2, $3, $4, $5, $6, false, $7, $8, $8, $9, $10, $11)"#,
    )
    .bind(&id)
    .bind(&board_id)
    .bind(&column_id)
    .bind(&title)
    .bind(max.unwrap_or(0.0) + 1000.0)
    .bind(q.priority.unwrap_or("LOW"))
    .bind(&me.id)
    .bind(now)
    .bind(q.assignee.as_ref().map(|a| a.0.clone()))
    .bind(q.due)
    .bind((!q.labels.is_empty()).then(|| q.labels.join(", ")))
    .execute(&mut *tx)
    .await?;
    log_activity(&mut tx, &id, &board_id, &me.id, "CREATED", json!({ "column": column_name })).await?;
    if let Some((_, name)) = &q.assignee {
        log_activity(&mut tx, &id, &board_id, &me.id, "ASSIGNED", json!({ "to": name })).await?;
    }
    tx.commit().await?;
    let mut events = vec![crate::automations::Event::Created];
    if let Some((uid, _)) = &q.assignee {
        let n = crate::shared::Notify {
            kind: "ASSIGNED",
            title: format!("{} assigned you a task", me.name),
            body: Some(title.clone()),
            href: format!("/boards/{board_id}?task={id}"),
            actor_name: Some(me.name.clone()),
        };
        crate::shared::notify(&state.db, &[Some(uid.clone())], n, Some(&me.id)).await?;
        events.push(crate::automations::Event::Assigned);
    }
    crate::automations::run(&state.db, &id, &events, &me.id, &me.name).await;
    let task = sqlx::query_as(&format!(r#"{TASK_SELECT} where t.id = $1"#)).bind(&id).fetch_one(&state.db).await?;
    Ok(Json(task))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveTask {
    column_id: String,
    position: f64,
}

pub async fn move_task(State(state): State<Shared>, me: Me, Path(task_id): Path<String>, Json(body): Json<MoveTask>) -> ApiResult<Value> {
    if !body.position.is_finite() {
        return Err(ApiError::bad("Invalid position"));
    }
    let (board_id, from_col, archived): (String, String, Option<NaiveDateTime>) =
        sqlx::query_as(r#"select "boardId", "columnId", "archivedAt" from "Task" where id = $1"#)
            .bind(&task_id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| ApiError::not_found("Task not found"))?;
    if archived.is_some() {
        return Err(ApiError::bad("This task is archived. Restore it first."));
    }
    let board = load_board(&state, &board_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    assert_edit(&state, &me, &board).await?;
    let names: Vec<(String, String, String)> = sqlx::query_as(r#"select id, "boardId", name from "Column" where id = $1 or id = $2"#)
        .bind(&body.column_id)
        .bind(&from_col)
        .fetch_all(&state.db)
        .await?;
    let to = names.iter().find(|(id, _, _)| *id == body.column_id).filter(|(_, b, _)| *b == board_id);
    let Some((_, _, to_name)) = to else {
        return Err(ApiError::bad("That column isn't on this board."));
    };
    let from_name = names.iter().find(|(id, _, _)| *id == from_col).map(|(_, _, n)| n.clone()).unwrap_or_default();
    let mut tx = state.db.begin().await?;
    sqlx::query(r#"update "Task" set "columnId" = $2, position = $3, "updatedAt" = $4 where id = $1"#)
        .bind(&task_id)
        .bind(&body.column_id)
        .bind(body.position)
        .bind(util::now())
        .execute(&mut *tx)
        .await?;
    if body.column_id != from_col {
        log_activity(&mut tx, &task_id, &board_id, &me.id, "MOVED", json!({ "from": from_name, "to": to_name })).await?;
    }
    tx.commit().await?;
    if body.column_id != from_col {
        crate::automations::run(&state.db, &task_id, &[crate::automations::Event::Moved(body.column_id.clone())], &me.id, &me.name).await;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn log_activity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    task_id: &str,
    board_id: &str,
    actor: &str,
    kind: &str,
    data: Value,
) -> Result<(), ApiError> {
    let data: String = data.to_string().chars().take(2000).collect();
    sqlx::query(r#"insert into "TaskActivity" (id, "taskId", "boardId", "actorId", type, data, "createdAt") values ($1, $2, $3, $4, $5, $6, $7)"#)
        .bind(util::new_id())
        .bind(task_id)
        .bind(board_id)
        .bind(actor)
        .bind(kind)
        .bind(data)
        .bind(util::now())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct NewColumn {
    name: String,
}

/// addColumn in src/lib/actions/boards.ts: name trimmed to 40 characters, added after the last column.
pub async fn create_column(State(state): State<Shared>, me: Me, Path(board_id): Path<String>, Json(body): Json<NewColumn>) -> ApiResult<Value> {
    let board = load_board(&state, &board_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?;
    assert_edit(&state, &me, &board).await?;
    let name: String = body.name.trim().chars().take(40).collect();
    if name.is_empty() {
        return Err(ApiError::bad("Give the column a name"));
    }
    // The last column is Done: a new column goes just before it, so Done stays last (approvals, progress and
    // overdue all read "last column = done"). A board with 0 or 1 columns appends.
    let mut tx = state.db.begin().await?;
    let cols: Vec<(String, String, i32)> = sqlx::query_as(r#"select id, name, position from "Column" where "boardId" = $1 order by position"#)
        .bind(&board_id)
        .fetch_all(&mut *tx)
        .await?;
    let id = util::new_id();
    let (position, before) = match cols.last() {
        Some((last_id, last_name, last_pos)) if cols.len() >= 2 => {
            sqlx::query(r#"update "Column" set position = position + 1 where id = $1"#).bind(last_id).execute(&mut *tx).await?;
            (*last_pos, Some(last_name.clone()))
        }
        Some((_, _, last_pos)) => (last_pos + 1, None),
        None => (0, None),
    };
    sqlx::query(r#"insert into "Column" (id, "boardId", name, position) values ($1, $2, $3, $4)"#)
        .bind(&id)
        .bind(&board_id)
        .bind(&name)
        .bind(position)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "before": before })))
}

// ---------- Column menu ----------

#[derive(Deserialize)]
pub struct Rename {
    name: String,
}

async fn column_board(state: &Shared, column_id: &str) -> Result<(BoardRow, String), ApiError> {
    let (board_id, name): (String, String) = sqlx::query_as(r#"select "boardId", name from "Column" where id = $1"#)
        .bind(column_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("Column not found"))?;
    Ok((load_board(state, &board_id).await?.ok_or_else(|| ApiError::not_found("Board not found"))?, name))
}

pub async fn rename_column(State(state): State<Shared>, me: Me, Path(column_id): Path<String>, Json(body): Json<Rename>) -> ApiResult<Value> {
    let (b, _) = column_board(&state, &column_id).await?;
    assert_edit(&state, &me, &b).await?;
    let name: String = body.name.trim().chars().take(40).collect();
    let name = if name.is_empty() { "Untitled".to_string() } else { name };
    sqlx::query(r#"update "Column" set name = $2 where id = $1"#).bind(&column_id).bind(&name).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Only empty columns go; archived tasks hold their column too (Restore puts them back there).
pub async fn delete_column(State(state): State<Shared>, me: Me, Path(column_id): Path<String>) -> ApiResult<Value> {
    let Ok((b, name)) = column_board(&state, &column_id).await else { return Ok(Json(json!({ "ok": true }))) };
    if b.created_by_id != me.id && !me.privileged() {
        return Err(ApiError::forbidden("Only the board owner or a manager can do this"));
    }
    let (all, live): (i64, i64) = sqlx::query_as(r#"select count(*), count(*) filter (where "archivedAt" is null) from "Task" where "columnId" = $1"#)
        .bind(&column_id)
        .fetch_one(&state.db)
        .await?;
    if all > 0 {
        return Err(ApiError::bad(if live > 0 {
            "Move or delete the tasks in this column first".to_string()
        } else {
            format!("“{name}” still has archived tasks. Restore or delete them first.")
        }));
    }
    sqlx::query(r#"delete from "Column" where id = $1"#).bind(&column_id).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}
