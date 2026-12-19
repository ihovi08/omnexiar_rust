//! Board automations (src/lib/automations.ts + automation-rules.ts). Rules are data from a fixed whitelist;
//! every referenced column / user / channel is re-checked at run time; automation changes never trigger
//! other automations. A project's rules apply to its boards too (columns matched by name).
use crate::shared::{log_activity, notify, Notify};
use crate::util;
use chrono::{Duration, Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use std::collections::HashMap;

#[derive(Clone)]
pub enum Event {
    Moved(String),
    Created,
    Assigned,
    Priority(String),
    ChecklistCompleted,
    BlockerAdded,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(tag = "type")]
pub enum Trigger {
    #[serde(rename = "TASK_MOVED")]
    Moved {
        #[serde(rename = "columnId")]
        column_id: Option<String>,
    },
    #[serde(rename = "TASK_CREATED")]
    Created,
    #[serde(rename = "TASK_ASSIGNED")]
    Assigned,
    #[serde(rename = "PRIORITY_CHANGED")]
    Priority { priority: Option<String> },
    #[serde(rename = "CHECKLIST_COMPLETED")]
    ChecklistCompleted,
    #[serde(rename = "BLOCKER_ADDED")]
    BlockerAdded,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(tag = "type")]
pub enum Condition {
    #[serde(rename = "PRIORITY_IS")]
    PriorityIs { priority: String },
    #[serde(rename = "LABEL_HAS")]
    LabelHas { label: String },
    #[serde(rename = "ASSIGNEE_IS")]
    AssigneeIs {
        #[serde(rename = "userId")]
        user_id: Option<String>,
    },
    #[serde(rename = "IN_COLUMN")]
    InColumn {
        #[serde(rename = "columnId")]
        column_id: String,
    },
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(tag = "type")]
pub enum Action {
    #[serde(rename = "ASSIGN")]
    Assign {
        #[serde(rename = "userId")]
        user_id: String,
    },
    #[serde(rename = "SET_PRIORITY")]
    SetPriority { priority: String },
    #[serde(rename = "MOVE_TO")]
    MoveTo {
        #[serde(rename = "columnId")]
        column_id: String,
    },
    #[serde(rename = "NOTIFY")]
    Notify {
        to: String,
        #[serde(rename = "userId", default)]
        user_id: Option<String>,
    },
    #[serde(rename = "ADD_LABEL")]
    AddLabel { label: String },
    #[serde(rename = "SET_DUE_IN")]
    SetDueIn { days: i64 },
    #[serde(rename = "CLEAR_BLOCKER")]
    ClearBlocker,
    #[serde(rename = "POST_IN")]
    PostIn {
        #[serde(rename = "channelId")]
        channel_id: String,
    },
}

const PRIORITIES: [&str; 4] = ["LOW", "MEDIUM", "HIGH", "URGENT"];

/// Same limits as RuleSchema: valid ids, priorities and labels, ≤3 conditions, 1–5 actions.
pub fn valid(t: &Trigger, c: &[Condition], a: &[Action]) -> bool {
    let id_ok = |s: &str| !s.is_empty() && s.len() <= 40;
    let label_ok = |s: &str| !s.trim().is_empty() && s.trim().chars().count() <= 40;
    let t_ok = match t {
        Trigger::Moved { column_id } => column_id.as_deref().map(id_ok).unwrap_or(true),
        Trigger::Priority { priority } => priority.as_deref().map(|p| PRIORITIES.contains(&p)).unwrap_or(true),
        _ => true,
    };
    let c_ok = c.len() <= 3
        && c.iter().all(|c| match c {
            Condition::PriorityIs { priority } => PRIORITIES.contains(&priority.as_str()),
            Condition::LabelHas { label } => label_ok(label),
            Condition::AssigneeIs { user_id } => user_id.as_deref().map(id_ok).unwrap_or(true),
            Condition::InColumn { column_id } => id_ok(column_id),
        });
    let a_ok = !a.is_empty()
        && a.len() <= 5
        && a.iter().all(|a| match a {
            Action::Assign { user_id } => id_ok(user_id),
            Action::SetPriority { priority } => PRIORITIES.contains(&priority.as_str()),
            Action::MoveTo { column_id } => id_ok(column_id),
            Action::Notify { to, .. } => ["ASSIGNEE", "CREATOR", "OWNER", "USER"].contains(&to.as_str()),
            Action::AddLabel { label } => label_ok(label) && !label.contains(','),
            Action::SetDueIn { days } => (0..=365).contains(days),
            Action::ClearBlocker => true,
            Action::PostIn { channel_id } => id_ok(channel_id),
        });
    t_ok && c_ok && a_ok
}

fn matches(t: &Trigger, e: &Event) -> bool {
    match (t, e) {
        (Trigger::Moved { column_id }, Event::Moved(c)) => column_id.as_ref().map(|x| x == c).unwrap_or(true),
        (Trigger::Created, Event::Created) | (Trigger::Assigned, Event::Assigned) => true,
        (Trigger::Priority { priority }, Event::Priority(p)) => priority.as_ref().map(|x| x == p).unwrap_or(true),
        (Trigger::ChecklistCompleted, Event::ChecklistCompleted) | (Trigger::BlockerAdded, Event::BlockerAdded) => true,
        _ => false,
    }
}

#[derive(sqlx::FromRow, Clone)]
pub struct TaskState {
    pub id: String,
    pub board_id: String,
    pub column_id: String,
    pub title: String,
    pub priority: String,
    pub labels: Option<String>,
    pub assignee_id: Option<String>,
    pub created_by_id: String,
}

async fn task_state(db: &PgPool, id: &str) -> Option<TaskState> {
    sqlx::query_as(
        r#"select id, "boardId" as board_id, "columnId" as column_id, title, priority, labels, "assigneeId" as assignee_id,
           "createdById" as created_by_id from "Task" where id = $1"#,
    )
    .bind(id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

pub fn holds(c: &[Condition], t: &TaskState) -> bool {
    c.iter().all(|c| match c {
        Condition::PriorityIs { priority } => &t.priority == priority,
        Condition::LabelHas { label } => t.labels.as_deref().unwrap_or("").split(',').any(|l| l.trim().to_lowercase() == label.to_lowercase()),
        Condition::AssigneeIs { user_id } => &t.assignee_id == user_id,
        Condition::InColumn { column_id } => &t.column_id == column_id,
    })
}

fn cap(p: &str) -> String {
    let lower = p.to_lowercase();
    let mut c = lower.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

struct Names {
    columns: HashMap<String, String>,
    users: HashMap<String, String>,
    channels: HashMap<String, String>,
}

fn describe(a: &Action, n: &Names) -> String {
    match a {
        Action::Assign { user_id } => format!("Assign {}", n.users.get(user_id).cloned().unwrap_or("someone".into())),
        Action::SetPriority { priority } => format!("Set priority to {}", cap(priority)),
        Action::MoveTo { column_id } => format!("Move to {}", n.columns.get(column_id).cloned().unwrap_or("a deleted column".into())),
        Action::Notify { to, user_id } => format!(
            "Notify {}",
            match to.as_str() {
                "USER" => user_id.as_ref().and_then(|u| n.users.get(u).cloned()).unwrap_or("someone".into()),
                "ASSIGNEE" => "the assignee".into(),
                "CREATOR" => "the task creator".into(),
                _ => "the board owner".into(),
            }
        ),
        Action::AddLabel { label } => format!("Add label #{label}"),
        Action::SetDueIn { days } => {
            if *days == 0 { "Set due today".into() } else { format!("Set due in {days} day{}", if *days == 1 { "" } else { "s" }) }
        }
        Action::ClearBlocker => "Clear the blocker".into(),
        Action::PostIn { channel_id } => format!("Post in #{}", n.channels.get(channel_id).cloned().unwrap_or("deleted-channel".into())),
    }
}

fn describe_all(a: &[Action], n: &Names) -> String {
    a.iter()
        .enumerate()
        .map(|(i, x)| {
            let s = describe(x, n);
            if i == 0 { s } else { s[..1].to_lowercase() + &s[1..] }
        })
        .collect::<Vec<_>>()
        .join(", then ")
}

/// Column on `own` board matching a parent column: same name, else same position.
async fn match_column(db: &PgPool, parent_col: &str, own_board: &str) -> Option<String> {
    let r: Option<(String,)> = sqlx::query_as(
        r#"select o.id from "Column" o, "Column" p where p.id = $1 and o."boardId" = $2
           order by (o.name = p.name) desc, (o.position = p.position) desc limit 1"#,
    )
    .bind(parent_col)
    .bind(own_board)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    r.map(|x| x.0)
}

async fn apply(db: &PgPool, a: &Action, t: &TaskState, rule_creator: &str, rule: &str, owner: &str, actor: (&str, &str)) -> Option<String> {
    let href = format!("/boards/{}?task={}", t.board_id, t.id);
    match a {
        Action::Assign { user_id } => {
            let u: Option<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = $1 and active"#).bind(user_id).fetch_optional(db).await.ok()?;
            let (uid, name) = u?;
            if t.assignee_id.as_deref() == Some(&uid) {
                return None;
            }
            sqlx::query(r#"update "Task" set "assigneeId" = $2, "updatedAt" = $3 where id = $1"#).bind(&t.id).bind(&uid).bind(util::now()).execute(db).await.ok()?;
            let n = Notify { kind: "ASSIGNED", title: format!("Automation “{rule}” assigned you a task"), body: Some(t.title.clone()), href, actor_name: Some(actor.1.into()) };
            notify(db, &[Some(uid)], n, Some(actor.0)).await.ok()?;
            Some(format!("assigned {name}"))
        }
        Action::SetPriority { priority } => {
            if &t.priority == priority {
                return None;
            }
            sqlx::query(r#"update "Task" set priority = $2, "updatedAt" = $3 where id = $1"#).bind(&t.id).bind(priority).bind(util::now()).execute(db).await.ok()?;
            Some(format!("priority → {}", priority.to_lowercase()))
        }
        Action::MoveTo { column_id } => {
            let col: (String, String) = sqlx::query_as(r#"select "boardId", name from "Column" where id = $1"#).bind(column_id).fetch_optional(db).await.ok()??;
            if col.0 != t.board_id || &t.column_id == column_id {
                return None;
            }
            let (max,): (Option<f64>,) = sqlx::query_as(r#"select max(position) from "Task" where "columnId" = $1"#).bind(column_id).fetch_one(db).await.ok()?;
            sqlx::query(r#"update "Task" set "columnId" = $2, position = $3, "updatedAt" = $4 where id = $1"#)
                .bind(&t.id)
                .bind(column_id)
                .bind(max.unwrap_or(0.0) + 1000.0)
                .bind(util::now())
                .execute(db)
                .await
                .ok()?;
            Some(format!("moved to {}", col.1))
        }
        Action::Notify { to, user_id } => {
            let target = match to.as_str() {
                "ASSIGNEE" => t.assignee_id.clone(),
                "CREATOR" => Some(t.created_by_id.clone()),
                "OWNER" => Some(owner.to_string()),
                _ => user_id.clone(),
            }?;
            let n = Notify { kind: "AUTOMATION", title: format!("{rule}: “{}”", t.title), body: Some(format!("Triggered by {}", actor.1)), href, actor_name: Some(actor.1.into()) };
            let sent = notify(db, &[Some(target)], n, None).await.ok()?;
            (!sent.is_empty()).then(|| "notified 1 person".to_string())
        }
        Action::AddLabel { label } => {
            let mut labels: Vec<String> = t.labels.as_deref().unwrap_or("").split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            if labels.iter().any(|l| l.to_lowercase() == label.to_lowercase()) {
                return None;
            }
            labels.push(label.trim().to_string());
            let next: String = labels.join(", ").chars().take(200).collect();
            sqlx::query(r#"update "Task" set labels = $2, "updatedAt" = $3 where id = $1"#).bind(&t.id).bind(next).bind(util::now()).execute(db).await.ok()?;
            Some(format!("label #{label}"))
        }
        Action::SetDueIn { days } => {
            let day = Local::now().date_naive() + Duration::days(*days);
            let due = Local.from_local_datetime(&day.and_hms_opt(17, 0, 0)?).earliest()?.naive_utc();
            sqlx::query(r#"update "Task" set "dueDate" = $2, "updatedAt" = $3 where id = $1"#).bind(&t.id).bind(due).bind(util::now()).execute(db).await.ok()?;
            Some(format!("due {}", day.format("%b %d")))
        }
        Action::ClearBlocker => {
            let r = sqlx::query(r#"update "Task" set "statusNote" = null where id = $1 and "statusNote" is not null"#).bind(&t.id).execute(db).await.ok()?;
            (r.rows_affected() > 0).then(|| "blocker cleared".to_string())
        }
        Action::PostIn { channel_id } => {
            // Posted as the rule's creator, only where they could post themselves.
            let ch: (String, bool, bool, String) = sqlx::query_as(r#"select id, "isDirect", "isPrivate", name from "Channel" where id = $1"#)
                .bind(channel_id)
                .fetch_optional(db)
                .await
                .ok()??;
            let member: Option<(String,)> = sqlx::query_as(r#"select "userId" from "ChannelMember" where "channelId" = $1 and "userId" = $2"#)
                .bind(channel_id)
                .bind(rule_creator)
                .fetch_optional(db)
                .await
                .ok()?;
            if ch.1 || (ch.2 && member.is_none()) {
                return None;
            }
            let active: Option<(String,)> = sqlx::query_as(r#"select id from "User" where id = $1 and active"#).bind(rule_creator).fetch_optional(db).await.ok()?;
            active?;
            sqlx::query(r#"insert into "Message" (id, "channelId", "authorId", body, "createdAt") values ($1, $2, $3, $4, $5)"#)
                .bind(util::new_id())
                .bind(channel_id)
                .bind(rule_creator)
                .bind(format!("⚡ {rule}: “{}” ({})", t.title, actor.1))
                .bind(util::now())
                .execute(db)
                .await
                .ok()?;
            Some(format!("posted in #{}", ch.3))
        }
    }
}

/// Run the enabled rules of the task's board (and its project) that match any of `events`. Never fails the caller.
pub async fn run(db: &PgPool, task_id: &str, events: &[Event], actor_id: &str, actor_name: &str) {
    if events.is_empty() {
        return;
    }
    let Some(t0) = task_state(db, task_id).await else { return };
    let board: Option<(String, Option<String>)> =
        sqlx::query_as(r#"select "createdById", "parentBoardId" from "Board" where id = $1"#).bind(&t0.board_id).fetch_optional(db).await.ok().flatten();
    let Some((owner, parent)) = board else { return };
    let mut boards = vec![t0.board_id.clone()];
    if let Some(p) = &parent {
        boards.push(p.clone());
    }
    type RuleRow = (String, String, String, String, String, String, String);
    let rules: Vec<RuleRow> = match sqlx::query_as(
        r#"select id, "boardId", name, trigger, conditions, actions, "createdById" from "BoardAutomation"
           where "boardId" = any($1) and enabled order by "createdAt" limit 50"#,
    )
    .bind(&boards)
    .fetch_all(db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[automations] {e}");
            return;
        }
    };
    let parent_owner: Option<String> = match &parent {
        Some(p) => sqlx::query_as::<_, (String,)>(r#"select "createdById" from "Board" where id = $1"#).bind(p).fetch_optional(db).await.ok().flatten().map(|x| x.0),
        None => None,
    };
    for (rule_id, rule_board, name, trigger, conditions, actions, creator) in rules {
        let (Ok(mut trig), Ok(mut conds), Ok(mut acts)) = (
            serde_json::from_str::<Trigger>(&trigger),
            serde_json::from_str::<Vec<Condition>>(&conditions),
            serde_json::from_str::<Vec<Action>>(&actions),
        ) else { continue };
        let name = name.trim().to_string();
        if name.is_empty() || name.chars().count() > 80 || !valid(&trig, &conds, &acts) {
            continue;
        }
        let from_parent = rule_board != t0.board_id;
        if from_parent {
            // The project's columns map to this board's columns.
            if let Trigger::Moved { column_id: Some(c) } = &trig {
                trig = Trigger::Moved { column_id: Some(match_column(db, c, &t0.board_id).await.unwrap_or(c.clone())) };
            }
            for c in conds.iter_mut() {
                if let Condition::InColumn { column_id } = c {
                    *column_id = match_column(db, column_id, &t0.board_id).await.unwrap_or(column_id.clone());
                }
            }
            for a in acts.iter_mut() {
                if let Action::MoveTo { column_id } = a {
                    *column_id = match_column(db, column_id, &t0.board_id).await.unwrap_or(column_id.clone());
                }
            }
        }
        let rule_owner = if from_parent { parent_owner.clone().unwrap_or(owner.clone()) } else { owner.clone() };
        if !events.iter().any(|e| matches(&trig, e)) {
            continue;
        }
        let Some(task) = task_state(db, task_id).await else { continue };
        if !holds(&conds, &task) {
            continue;
        }
        let mut done = vec![];
        for a in &acts {
            let cur = task_state(db, task_id).await.unwrap_or(task.clone());
            if let Some(note) = apply(db, a, &cur, &creator, &name, &rule_owner, (actor_id, actor_name)).await {
                done.push(note);
            }
        }
        let names = Names {
            columns: sqlx::query_as::<_, (String, String)>(r#"select id, name from "Column" where "boardId" = $1"#).bind(&t0.board_id).fetch_all(db).await.unwrap_or_default().into_iter().collect(),
            users: sqlx::query_as::<_, (String, String)>(r#"select id, name from "User" where role <> 'CLIENT'"#).fetch_all(db).await.unwrap_or_default().into_iter().collect(),
            channels: sqlx::query_as::<_, (String, String)>(r#"select id, name from "Channel" where not "isDirect""#).fetch_all(db).await.unwrap_or_default().into_iter().collect(),
        };
        let summary = if done.is_empty() { "nothing to change".to_string() } else { done.join(" · ") };
        let note: String = format!("“{}” · {summary}", task.title).chars().take(300).collect();
        let _ = sqlx::query(r#"update "BoardAutomation" set runs = runs + 1, "lastRunAt" = $2, "lastRunNote" = $3 where id = $1"#)
            .bind(&rule_id)
            .bind(util::now())
            .bind(note)
            .execute(db)
            .await;
        let _ = log_activity(db, task_id, &t0.board_id, None, "AUTOMATION", Some(json!({ "rule": name, "did": summary, "plan": describe_all(&acts, &names) }))).await;
    }
}
