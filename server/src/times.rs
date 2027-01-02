//! Times (src/app/(app)/timesheet, src/lib/times-tabs.ts, src/lib/times-track.ts, src/lib/actions/time.ts).
//! Always the viewer's own time on Track. Dates are server-local days; instants are stored as UTC.
use crate::boards::VISIBLE;
use crate::shared::{assert_week_editable, local_date, local_midnight, period_start, time_rules, week_start};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    body::Bytes,
    extract::{Query, State},
    Json,
};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const GAP_MIN_SEC: i64 = 5 * 60;
const GAP_MAX_SEC: i64 = 3 * 3600; // longer breaks are time off the clock, not forgotten work

pub(crate) fn iso(d: NaiveDateTime) -> String { d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
pub(crate) fn ymd(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }
pub(crate) fn parse_day(s: Option<&str>) -> Option<NaiveDate> { s.and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()) }
fn parse_instant(s: &str) -> Option<NaiveDateTime> { DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc).naive_utc()) }
fn body(b: &Bytes) -> Value { serde_json::from_slice(b).unwrap_or(Value::Null) }
pub(crate) fn label(name: &str, parent: &Option<String>) -> String {
    match parent { Some(p) => format!("{p} ‣ {name}"), None => name.to_string() }
}

/// The Times module switch (Settings → Modules): off → 404 for everyone.
pub(crate) async fn require_module(state: &Shared) -> Result<(), ApiError> {
    let row: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(&state.db).await?;
    let on = row.and_then(|(v,)| serde_json::from_str::<HashMap<String, bool>>(&v).ok()).and_then(|m| m.get("time").copied()).unwrap_or(true);
    if on { Ok(()) } else { Err(ApiError::not_found("Not found")) }
}

// ───────────── Tabs (times-tabs.ts) ─────────────

pub(crate) async fn reviewable_ids(state: &Shared, me: &Me) -> Result<Vec<String>, ApiError> {
    if me.role == "ADMIN" {
        let (others,): (i64,) = sqlx::query_as(r#"select count(*) from "User" where role = 'ADMIN' and active and id <> $1"#).bind(&me.id).fetch_one(&state.db).await?;
        let rows: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where role <> 'CLIENT' and ($2 or id <> $1)"#)
            .bind(&me.id).bind(others == 0).fetch_all(&state.db).await?;
        return Ok(rows.into_iter().map(|r| r.0).collect());
    }
    if me.role != "MANAGER" {
        return Ok(vec![]);
    }
    let rules: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'approvalRules'"#).fetch_optional(&state.db).await?;
    let admins_only = rules.and_then(|(v,)| serde_json::from_str::<Value>(&v).ok()).map(|v| v["approver"] == "ADMIN").unwrap_or(false);
    if admins_only {
        return Ok(vec![]);
    }
    let rows: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where id <> $1 and "managerId" = $1 and role <> 'CLIENT'"#).bind(&me.id).fetch_all(&state.db).await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// The tab row for this person: own time first, then (after a divider) the team's. Approvals carries a waiting count.
pub async fn tabs(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    require_module(&state).await?;
    let manager = me.privileged();
    let (subk,): (bool,) = sqlx::query_as(r#"select exists(select 1 from "Subcontractor" where "userId" = $1)"#).bind(&me.id).fetch_one(&state.db).await?;
    let mut waiting = 0i64;
    if manager {
        let ids = reviewable_ids(&state, &me).await?;
        let p = period_start(local_date(util::now()));
        let weeks: Vec<NaiveDateTime> = [p - Duration::days(14), p - Duration::days(7), p, p + Duration::days(7)].into_iter().map(local_midnight).collect();
        let (n,): (i64,) = sqlx::query_as(r#"select count(distinct "userId") from "Timesheet" where "userId" = any($1) and status = 'SUBMITTED' and "weekStart" = any($2)"#)
            .bind(&ids).bind(&weeks).fetch_one(&state.db).await?;
        waiting = n;
    }
    let mut team = vec![];
    if manager { team.extend(["approvals", "team"]); }
    team.extend(["planning", "reports"]);
    Ok(Json(json!({ "mine": ["track", "calendar", "sheet", "timeoff"], "team": team, "expenses": !subk, "waiting": waiting, "manager": manager })))
}

// ───────────── Shared read models ─────────────

#[derive(sqlx::FromRow)]
pub(crate) struct EntryRow {
    pub(crate) id: String,
    pub(crate) started_at: NaiveDateTime,
    pub(crate) ended_at: Option<NaiveDateTime>,
    pub(crate) duration_sec: i32,
    pub(crate) note: Option<String>,
    pub(crate) billable: bool,
    pub(crate) source: String,
    pub(crate) task_id: Option<String>,
    pub(crate) task_title: Option<String>,
    pub(crate) board_id: Option<String>,
    pub(crate) board_name: Option<String>,
    pub(crate) parent_name: Option<String>,
    pub(crate) color: Option<String>,
}
const ENTRY_SELECT: &str = r#"select e.id, e."startedAt" as started_at, e."endedAt" as ended_at, e."durationSec" as duration_sec, e.note, e.billable, e.source,
    t.id as task_id, t.title as task_title, b.id as board_id, b.name as board_name, p.name as parent_name, b.color
    from "TimeEntry" e left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId""#;

impl EntryRow {
    pub(crate) fn sec(&self, now: NaiveDateTime) -> i64 {
        match self.ended_at { Some(_) => self.duration_sec as i64, None => (now - self.started_at).num_seconds().max(0) }
    }
    fn end_or(&self, now: NaiveDateTime) -> NaiveDateTime { self.ended_at.unwrap_or(now) }
    fn board_label(&self) -> Option<String> { self.board_name.as_ref().map(|n| label(n, &self.parent_name)) }
    pub(crate) fn json(&self, now: NaiveDateTime) -> Value {
        json!({
            "id": self.id, "start": iso(self.started_at), "end": self.ended_at.map(iso), "sec": self.sec(now), "note": self.note,
            "billable": self.billable, "source": self.source,
            "task": self.task_id.as_ref().map(|id| json!({ "id": id, "title": self.task_title, "boardId": self.board_id, "board": self.board_label(), "color": self.color })),
        })
    }
}

pub(crate) async fn entries_between(state: &Shared, user: &str, from: NaiveDateTime, to: NaiveDateTime) -> Result<Vec<EntryRow>, ApiError> {
    Ok(sqlx::query_as(&format!(r#"{ENTRY_SELECT} where e."userId" = $1 and e."startedAt" >= $2 and e."startedAt" < $3 order by e."startedAt""#))
        .bind(user).bind(from).bind(to).fetch_all(&state.db).await?)
}

/// Untracked spans of 5 min – 3 h between consecutive entries (sorted by start), and how many overlap.
pub(crate) fn find_gaps(entries: &[&EntryRow], now: NaiveDateTime) -> (Vec<Value>, i64) {
    let mut s: Vec<&&EntryRow> = entries.iter().collect();
    s.sort_by_key(|e| e.started_at);
    let (mut gaps, mut overlaps) = (vec![], 0);
    for w in s.windows(2) {
        let prev_end = w[0].end_or(now);
        let start = w[1].started_at;
        let d = (start - prev_end).num_seconds();
        if (GAP_MIN_SEC..=GAP_MAX_SEC).contains(&d) {
            gaps.push(json!({ "from": iso(prev_end), "to": iso(start), "sec": d }));
        } else if (prev_end - start).num_seconds() > 60
            // Time off and typed durations have no real clock times, so they never "overlap".
            && w[0].source != "LEAVE" && w[1].source != "LEAVE" && !(w[0].source == "MANUAL" && w[1].source == "MANUAL") {
            overlaps += 1;
        }
    }
    (gaps, overlaps)
}

#[derive(sqlx::FromRow)]
struct TaskOpt {
    id: String,
    title: String,
    board_id: String,
    board_name: String,
    parent_name: Option<String>,
    color: String,
}
const OPT_SELECT: &str = r#"select t.id, t.title, b.id as board_id, b.name as board_name, p.name as parent_name, b.color
    from "Task" t join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId""#;
/// Not in its board's last ("done") column.
const OPEN: &str = r#"t."columnId" <> coalesce((select c.id from "Column" c where c."boardId" = t."boardId" order by c.position desc limit 1), '')"#;

/// Tasks to track against: my open tasks first, then ones I tracked recently, then the rest (open boards I can see).
async fn task_options(state: &Shared, me: &Me) -> Result<Vec<Value>, ApiError> {
    let mine: Vec<TaskOpt> = sqlx::query_as(&format!(
        r#"{OPT_SELECT} where t."archivedAt" is null and t."assigneeId" = $1 and {OPEN} and b."archivedAt" is null and {VISIBLE}
           order by t."dueDate" asc nulls last, t."updatedAt" desc limit 80"#
    )).bind(&me.id).bind(me.privileged()).fetch_all(&state.db).await?;
    let recent: Vec<TaskOpt> = sqlx::query_as(&format!(
        r#"{OPT_SELECT} join (select "taskId", max("startedAt") as last from "TimeEntry" where "userId" = $1 and "taskId" is not null group by "taskId") r on r."taskId" = t.id
           where t."archivedAt" is null and (t."assigneeId" = $1 or t."assigneeId" is null) and b."archivedAt" is null and {VISIBLE} order by r.last desc limit 80"#
    )).bind(&me.id).bind(me.privileged()).fetch_all(&state.db).await?;
    let rest: Vec<TaskOpt> = sqlx::query_as(&format!(
        r#"{OPT_SELECT} where t."archivedAt" is null and t."assigneeId" is null and {OPEN} and b."archivedAt" is null and {VISIBLE} order by t."updatedAt" desc limit 250"#
    )).bind(&me.id).bind(me.privileged()).fetch_all(&state.db).await?;
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for (list, m) in [(mine, true), (recent, false), (rest, false)] {
        for t in list {
            if seen.insert(t.id.clone()) {
                out.push(json!({ "id": t.id, "title": t.title, "board": label(&t.board_name, &t.parent_name), "boardId": t.board_id, "color": t.color, "mine": m }));
            }
        }
    }
    Ok(out)
}

/// Combined status of the two weekly Timesheet rows of a period (periods.ts combineStatus).
pub(crate) fn combine_status(s: &[String]) -> &'static str {
    if s.iter().any(|x| x == "REJECTED") { return "REJECTED"; }
    if !s.is_empty() && s.iter().all(|x| x == "APPROVED") { return "APPROVED"; }
    let has = |k: &str| s.iter().any(|x| x == k);
    if has("SUBMITTED") || has("APPROVED") {
        return if has("DRAFT") && !has("SUBMITTED") { "DRAFT" } else { "SUBMITTED" };
    }
    "DRAFT"
}
pub(crate) fn period_json(start: NaiveDate) -> Value {
    json!({ "start": ymd(start), "end": ymd(start + Duration::days(13)), "payDate": ymd(start + Duration::days(18)) })
}

// ───────────── Track (getTrack) ─────────────

#[derive(Deserialize)]
pub struct DayQuery {
    day: Option<String>,
}

pub async fn track(State(state): State<Shared>, me: Me, Query(q): Query<DayQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    let now = util::now();
    let today = local_date(now);
    let day = parse_day(q.day.as_deref()).unwrap_or(today);
    let wk = week_start(day);
    let period = period_start(day);
    let cur = period_start(today);
    let rules = time_rules(&state.db).await;

    let week = entries_between(&state, &me.id, local_midnight(wk), local_midnight(wk + Duration::days(7))).await?;
    let todays = entries_between(&state, &me.id, local_midnight(today), local_midnight(today + Duration::days(1))).await?;
    let period_entries = entries_between(&state, &me.id, local_midnight(cur), local_midnight(cur + Duration::days(14))).await?;

    let days: Vec<Value> = (0..7).map(|i| {
        let d = wk + Duration::days(i);
        let sec: i64 = week.iter().filter(|e| local_date(e.started_at) == d).map(|e| e.sec(now)).sum();
        json!({ "iso": ymd(d), "sec": sec, "holiday": crate::leave::bank_holiday(d) })
    }).collect();
    let day_rows: Vec<&EntryRow> = week.iter().filter(|e| local_date(e.started_at) == day).collect();
    let (gaps, overlaps) = find_gaps(&day_rows.iter().copied().filter(|e| e.source != "LEAVE").collect::<Vec<_>>(), now);
    let mut day_entries: Vec<Value> = day_rows.iter().map(|e| e.json(now)).collect();
    day_entries.reverse();

    // Today by board.
    let mut by_board: Vec<(String, String, String, i64)> = vec![];
    for e in &todays {
        let key = e.board_id.clone().unwrap_or_else(|| if e.source == "LEAVE" { "leave".into() } else { "none".into() });
        let sec = e.sec(now);
        if let Some(row) = by_board.iter_mut().find(|r| r.0 == key) {
            row.3 += sec;
        } else {
            let name = e.board_label().unwrap_or_else(|| if e.source == "LEAVE" { "Time off".into() } else { "No task".into() });
            by_board.push((key, name, e.color.clone().unwrap_or_else(|| "#6AA8F8".into()), sec));
        }
    }
    by_board.sort_by(|a, b| b.3.cmp(&a.3));
    let today_sec: i64 = by_board.iter().map(|b| b.3).sum();
    let (today_gaps, _) = find_gaps(&todays.iter().filter(|e| e.source != "LEAVE").collect::<Vec<_>>(), now);
    let (_, today_overlaps) = find_gaps(&todays.iter().collect::<Vec<_>>(), now);
    let period_sec: i64 = period_entries.iter().filter(|e| e.source != "LEAVE").map(|e| e.sec(now)).sum();
    let period_leave: i64 = period_entries.iter().filter(|e| e.source == "LEAVE").map(|e| e.sec(now)).sum();

    // Before you submit: past workdays of this pay period with no time, long entries, missing notes.
    let mut empty_days = vec![];
    let mut d = cur;
    while d < today {
        if crate::leave::is_working_day(d) && !period_entries.iter().any(|e| local_date(e.started_at) == d) {
            empty_days.push(ymd(d));
        }
        d += Duration::days(1);
    }
    let long_count = period_entries.iter().filter(|e| e.source != "LEAVE" && e.sec(now) > rules.flag_after_h * 3600).count();
    let missing_notes = if rules.require_note { period_entries.iter().filter(|e| e.source != "LEAVE" && e.note.as_deref().unwrap_or("").is_empty()).count() } else { 0 };

    // The running timer, with its task's status, client and checklist.
    type Run = (String, NaiveDateTime, bool, Option<String>, Option<String>);
    let run: Option<Run> = sqlx::query_as(r#"select id, "startedAt", billable, note, "taskId" from "TimeEntry" where "userId" = $1 and "endedAt" is null limit 1"#)
        .bind(&me.id).fetch_optional(&state.db).await?;
    let running = match run {
        None => Value::Null,
        Some((id, start, billable, note, task_id)) => {
            let task = match task_id {
                None => Value::Null,
                Some(tid) => {
                    type T = (String, String, String, Option<NaiveDateTime>, String, String, Option<String>, String, Option<String>, Option<String>);
                    let t: Option<T> = sqlx::query_as(
                        r#"select t.id, t.title, t."boardId", t."dueDate", c.name, b.name, p.name, b.color, b.client, cl.name
                           from "Task" t join "Column" c on c.id = t."columnId" join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
                           left join "BoardFinance" f on f."boardId" = b.id left join "Client" cl on cl.id = f."clientId" where t.id = $1"#,
                    ).bind(&tid).fetch_optional(&state.db).await?;
                    match t {
                        None => Value::Null,
                        Some((tid, title, board_id, due, status, bname, pname, color, client, fin_client)) => {
                            let items: Vec<(String, String, bool)> = sqlx::query_as(r#"select id, text, done from "ChecklistItem" where "taskId" = $1 order by position"#)
                                .bind(&tid).fetch_all(&state.db).await?;
                            let done = items.iter().filter(|i| i.2).count();
                            json!({
                                "id": tid, "title": title, "boardId": board_id, "board": label(&bname, &pname), "color": color,
                                "client": fin_client.or(client), "status": status, "due": due.map(iso),
                                "checklist": { "done": done, "total": items.len(), "next": items.iter().find(|i| !i.2).map(|i| i.1.clone()),
                                    "items": items.iter().map(|i| json!({ "id": i.0, "text": i.1, "done": i.2 })).collect::<Vec<_>>() },
                            })
                        }
                    }
                }
            };
            json!({ "id": id, "start": iso(start), "billable": billable, "note": note, "task": task })
        }
    };

    // Pick up next: my three most urgent open tasks.
    type Next = (String, String, String, String, Option<String>, String, Option<NaiveDateTime>);
    let next: Vec<Next> = sqlx::query_as(&format!(
        r#"select t.id, t.title, t."boardId", b.name, p.name, b.color, t."dueDate" from "Task" t join "Board" b on b.id = t."boardId"
           left join "Board" p on p.id = b."parentBoardId"
           where t."archivedAt" is null and t."assigneeId" = $1 and {OPEN} and b."archivedAt" is null
           order by t."dueDate" asc nulls last, t."updatedAt" desc limit 3"#
    )).bind(&me.id).fetch_all(&state.db).await?;

    let weeks = [local_midnight(period), local_midnight(period + Duration::days(7))];
    let sheets: Vec<(String,)> = sqlx::query_as(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = any($2)"#)
        .bind(&me.id).bind(&weeks[..]).fetch_all(&state.db).await?;
    let mut statuses: Vec<String> = sheets.into_iter().map(|s| s.0).collect();
    while statuses.len() < 2 { statuses.push("DRAFT".into()); }

    let mut pj = period_json(period);
    pj["status"] = json!(combine_status(&statuses));
    let mut cur_pj = period_json(cur);
    cur_pj["sec"] = json!(period_sec);
    let cap = crate::shared::period_capacity(cur, rules.weekly_goal_h, period_leave);
    cur_pj["goalSec"] = json!(cap);
    cur_pj["leaveSec"] = json!(period_leave);
    cur_pj["line"] = json!(crate::shared::period_line(period_sec, cap, period_leave, rules.weekly_goal_h));

    Ok(Json(json!({
        "day": ymd(day), "today": ymd(today), "weekStart": ymd(wk), "days": days,
        "entries": day_entries, "gaps": gaps, "overlaps": overlaps,
        "running": running,
        "todayStats": {
            "sec": today_sec, "goalSec": if crate::leave::is_working_day(today) { (rules.weekly_goal_h / 5.0 * 3600.0) as i64 } else { 0 },
            "boards": by_board.iter().map(|b| json!({ "name": b.1, "color": b.2, "sec": b.3 })).collect::<Vec<_>>(),
            "gaps": today_gaps,
        },
        "periodStats": cur_pj,
        "checks": { "emptyDays": empty_days, "longCount": long_count, "flagAfterH": rules.flag_after_h, "overlaps": today_overlaps, "missingNotes": missing_notes },
        "next": next.into_iter().map(|(id, title, bid, bn, pn, color, due)| json!({ "id": id, "title": title, "boardId": bid, "board": label(&bn, &pn), "color": color, "due": due.map(iso) })).collect::<Vec<_>>(),
        "tasks": task_options(&state, &me).await?,
        "deepWork": { "on": rules.deep_work, "blockMin": rules.deep_block_min, "breakMin": rules.deep_break_min, "longBreakMin": rules.deep_long_break_min },
        "period": pj,
    })))
}

// ───────────── Calendar (getCalendar) ─────────────

#[derive(Deserialize)]
pub struct WeekQuery {
    week: Option<String>,
    day: Option<String>,
}

/// "Not logged yet": my board activity this week on tasks with no time from me that day. Each is a span from the first
/// to the last action (at least 30 min), on 5-minute steps. Newest first, at most 6.
async fn not_logged_yet(state: &Shared, me: &Me, from: NaiveDateTime, to: NaiveDateTime, now: NaiveDateTime, entries: &[EntryRow]) -> Result<Vec<Value>, ApiError> {
    type Act = (String, Option<String>, NaiveDateTime, String, String, String, String, Option<String>, String, Option<NaiveDateTime>);
    let acts: Vec<Act> = sqlx::query_as(
        r#"select a.type, a.data, a."createdAt", t.id, t.title, t."boardId", b.name, p.name, b.color, b."archivedAt"
           from "TaskActivity" a join "Task" t on t.id = a."taskId" join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
           where a."actorId" = $1 and a."createdAt" >= $2 and a."createdAt" < $3 and a."createdAt" <= $4 and a.type <> 'CREATED'
           order by a."createdAt" asc limit 300"#,
    ).bind(&me.id).bind(from).bind(to).bind(now).fetch_all(&state.db).await?;
    let logged: std::collections::HashSet<String> = entries.iter().filter_map(|e| e.task_id.as_ref().map(|t| format!("{t}|{}", local_date(e.started_at)))).collect();
    let mut groups: Vec<(String, Vec<Act>)> = vec![];
    for a in acts {
        if a.9.is_some() { continue; }
        let k = format!("{}|{}", a.3, local_date(a.2));
        if logged.contains(&k) { continue; }
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(a),
            None => groups.push((k, vec![a])),
        }
    }
    let step = 300i64;
    let mut out: Vec<(NaiveDateTime, Value)> = vec![];
    for (key, list) in groups {
        let (first, last) = (&list[0], &list[list.len() - 1]);
        let f = first.2.and_utc().timestamp();
        let from = f - f.rem_euclid(step);
        let end = last.2.and_utc().timestamp().max(from + 1800);
        // Never a span that runs past now (rounded down to 5 minutes), and nothing under 5 minutes.
        let n = now.and_utc().timestamp();
        let to = ((end + step - 1) / step * step).min(n - n.rem_euclid(step));
        if to - from < step { continue; }
        let from_dt = DateTime::from_timestamp(from, 0).unwrap_or_default().naive_utc();
        let mut to_dt = DateTime::from_timestamp(to, 0).unwrap_or_default().naive_utc();
        if local_date(to_dt) != local_date(from_dt) {
            to_dt = local_midnight(local_date(from_dt)) + Duration::minutes(23 * 60 + 55);
        }
        let title = &first.4;
        let short = if title.chars().count() > 28 { format!("{}…", title.chars().take(26).collect::<String>()) } else { title.clone() };
        let mut text = format!("Worked on “{short}”");
        if let Some(m) = list.iter().rev().find(|a| a.0 == "MOVED") {
            let to_col = m.1.as_deref().and_then(|d| serde_json::from_str::<Value>(d).ok()).and_then(|v| v["to"].as_str().map(str::to_string));
            text = match to_col { Some(c) => format!("Moved “{short}” to {c}"), None => format!("Moved “{short}”") };
        } else if list.iter().any(|a| a.0 == "COMMENTED") {
            text = format!("Commented on “{short}”");
        } else if list.iter().any(|a| a.0 == "CHECKED") {
            text = format!("Ticked steps on “{short}”");
        }
        out.push((from_dt, json!({
            "key": key, "day": ymd(local_date(from_dt)), "start": iso(from_dt), "end": iso(to_dt), "text": text,
            "task": { "id": first.3, "title": first.4, "boardId": first.5, "board": label(&first.6, &first.7), "color": first.8 },
        })));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().take(6).map(|o| o.1).collect())
}

pub async fn calendar(State(state): State<Shared>, me: Me, Query(q): Query<WeekQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    let now = util::now();
    let wk = week_start(parse_day(q.week.as_deref().or(q.day.as_deref())).unwrap_or(local_date(now)));
    let (from, to) = (local_midnight(wk), local_midnight(wk + Duration::days(7)));
    let entries = entries_between(&state, &me.id, from, to).await?;
    let mut tasks = task_options(&state, &me).await?;
    let sheet: Option<(String,)> = sqlx::query_as(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = $2"#)
        .bind(&me.id).bind(from).fetch_optional(&state.db).await?;
    let status = sheet.map(|s| s.0).unwrap_or_else(|| "DRAFT".into());
    let suggestions = not_logged_yet(&state, &me, from, to, now, &entries).await?;
    // Each suggested task must be pickable (it may be done, or outside the usual list).
    let mut extra = vec![];
    for s in &suggestions {
        let id = s["task"]["id"].clone();
        if !tasks.iter().chain(extra.iter()).any(|t: &Value| t["id"] == id) {
            let mut t = s["task"].clone();
            t["mine"] = json!(true);
            extra.push(t);
        }
    }
    extra.append(&mut tasks);
    Ok(Json(json!({
        "weekStart": ymd(wk),
        "entries": entries.iter().map(|e| e.json(now)).collect::<Vec<_>>(),
        "tasks": extra,
        "locked": status == "SUBMITTED" || status == "APPROVED",
        "period": period_json(period_start(wk)),
        "suggestions": suggestions,
    })))
}

// ───────────── Entry actions (actions/time.ts) ─────────────

async fn task_board(state: &Shared, task_id: &str) -> Result<crate::boards::BoardRow, ApiError> {
    let row: Option<(String,)> = sqlx::query_as(r#"select "boardId" from "Task" where id = $1"#).bind(task_id).fetch_optional(&state.db).await?;
    let (bid,) = row.ok_or_else(|| ApiError::bad("Task not found"))?;
    crate::boards::load_board(state, &bid).await?.ok_or_else(|| ApiError::bad("Task not found"))
}
pub(crate) async fn assert_task_view(state: &Shared, me: &Me, task_id: &str) -> Result<(), ApiError> {
    let b = task_board(state, task_id).await?;
    if crate::boards::access(state, me, &b).await? == crate::boards::Access::None {
        return Err(ApiError::bad("Task not found"));
    }
    Ok(())
}
fn note_of(v: &Value) -> Result<Option<String>, ApiError> {
    match v.as_str() {
        None => Ok(None),
        Some(s) => {
            let s = s.trim();
            if s.chars().count() > 500 { return Err(ApiError::bad("Keep the note under 500 characters")); }
            Ok(Some(s.to_string()).filter(|s| !s.is_empty()))
        }
    }
}

/// logEntry: time for an exact span on a task (Add time, Fill gap).
pub async fn log_entry(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    let v = body(&b);
    let task_id = v["taskId"].as_str().filter(|s| !s.is_empty() && s.len() <= 64).ok_or_else(|| ApiError::bad("Choose a task"))?;
    let (Some(start), Some(end)) = (v["start"].as_str().and_then(parse_instant), v["end"].as_str().and_then(parse_instant)) else {
        return Err(ApiError::bad("Invalid input"));
    };
    let note = note_of(&v["note"])?;
    let sec = (end - start).num_seconds();
    if sec < 60 { return Err(ApiError::bad("Pick at least one minute")); }
    if sec > 24 * 3600 { return Err(ApiError::bad("An entry can be at most 24 hours")); }
    if start > util::now() + Duration::days(7) { return Err(ApiError::bad("You can't log time that far ahead")); }
    assert_task_view(&state, &me, task_id).await?;
    assert_week_editable(&state.db, &me.id, start, Some(&me.role)).await?;
    let billable = time_rules(&state.db).await.billable_default;
    sqlx::query(r#"insert into "TimeEntry" (id, "userId", "taskId", "startedAt", "endedAt", "durationSec", note, source, billable) values ($1, $2, $3, $4, $5, $6, $7, 'MANUAL', $8)"#)
        .bind(util::new_id()).bind(&me.id).bind(task_id).bind(start).bind(end).bind(sec as i32).bind(note).bind(billable)
        .execute(&state.db).await?;
    Ok(Json(json!({ "ok": "Time logged" })))
}

type Own = (String, NaiveDateTime, Option<NaiveDateTime>, i32, Option<String>, Option<String>, bool, String);
async fn own_entries(state: &Shared, me: &Me, ids: &[String]) -> Result<Vec<Own>, ApiError> {
    Ok(sqlx::query_as(r#"select id, "startedAt", "endedAt", "durationSec", "taskId", note, billable, source from "TimeEntry" where id = any($1) and "userId" = $2"#)
        .bind(ids).bind(&me.id).fetch_all(&state.db).await?)
}

/// updateEntry: task, note, start/end, billable on one of my entries. A running timer can't change its times.
pub async fn update_entry(State(state): State<Shared>, me: Me, axum::extract::Path(id): axum::extract::Path<String>, b: Bytes) -> ApiResult<Value> {
    let v = body(&b);
    let e = own_entries(&state, &me, &[id.clone()]).await?.pop().ok_or_else(|| ApiError::bad("Entry not found"))?;
    let (_, started, ended, _, task, _, _, source) = e;
    if source == "LEAVE" { return Err(ApiError::bad("This entry comes from approved time off — change it in Times → Time off")); }
    assert_week_editable(&state.db, &me.id, started, Some(&me.role)).await?;
    let mut tx = state.db.begin().await?;
    if let Some(t) = v["taskId"].as_str().filter(|t| Some(*t) != task.as_deref()) {
        assert_task_view(&state, &me, t).await?;
        sqlx::query(r#"update "TimeEntry" set "taskId" = $2 where id = $1"#).bind(&id).bind(t).execute(&mut *tx).await?;
    }
    if v.get("note").is_some() {
        sqlx::query(r#"update "TimeEntry" set note = $2 where id = $1"#).bind(&id).bind(note_of(&v["note"])?).execute(&mut *tx).await?;
    }
    if let Some(bill) = v["billable"].as_bool() {
        sqlx::query(r#"update "TimeEntry" set billable = $2 where id = $1"#).bind(&id).bind(bill).execute(&mut *tx).await?;
    }
    let (s, en) = (v["start"].as_str().and_then(parse_instant), v["end"].as_str().and_then(parse_instant));
    if s.is_some() || en.is_some() {
        let Some(old_end) = ended else { return Err(ApiError::bad("Stop the timer before changing its times")) };
        let (start, end) = (s.unwrap_or(started), en.unwrap_or(old_end));
        let sec = (end - start).num_seconds();
        if sec < 60 { return Err(ApiError::bad("The end must be after the start")); }
        if sec > 24 * 3600 { return Err(ApiError::bad("An entry can be at most 24 hours")); }
        assert_week_editable(&state.db, &me.id, start, Some(&me.role)).await?;
        sqlx::query(r#"update "TimeEntry" set "startedAt" = $2, "endedAt" = $3, "durationSec" = $4 where id = $1"#)
            .bind(&id).bind(start).bind(end).bind(sec as i32).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": "Entry updated" })))
}

/// bulkEntries: delete / move to task / change date / duplicate / billable / note on several of my entries.
pub async fn bulk(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    let v = body(&b);
    let ids: Vec<String> = v["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if ids.is_empty() || ids.len() > 200 { return Err(ApiError::bad("Invalid input")); }
    let op = v["op"].as_str().unwrap_or("");
    if !["delete", "move", "date", "duplicate", "billable", "note"].contains(&op) { return Err(ApiError::bad("Invalid input")); }
    let entries = own_entries(&state, &me, &ids).await?;
    let unique: std::collections::HashSet<&String> = ids.iter().collect();
    if entries.len() != unique.len() { return Err(ApiError::bad("Some entries were not found")); }
    if entries.iter().any(|e| e.7 == "LEAVE") { return Err(ApiError::bad("Time off entries can only be changed in Times → Time off")); }
    if matches!(op, "delete" | "date" | "duplicate") && entries.iter().any(|e| e.2.is_none()) { return Err(ApiError::bad("Stop the running timer first")); }
    for e in &entries { assert_week_editable(&state.db, &me.id, e.1, Some(&me.role)).await?; }
    let ids: Vec<String> = entries.iter().map(|e| e.0.clone()).collect();
    let n = if ids.len() == 1 { "Entry".to_string() } else { format!("{} entries", ids.len()) };
    let msg = match op {
        "delete" => {
            sqlx::query(r#"delete from "TimeEntry" where id = any($1) and "userId" = $2"#).bind(&ids).bind(&me.id).execute(&state.db).await?;
            format!("{n} deleted")
        }
        "move" => {
            let t = v["taskId"].as_str().unwrap_or("");
            if t.is_empty() { return Err(ApiError::bad("Choose a task")); }
            assert_task_view(&state, &me, t).await?;
            sqlx::query(r#"update "TimeEntry" set "taskId" = $3 where id = any($1) and "userId" = $2"#).bind(&ids).bind(&me.id).bind(t).execute(&state.db).await?;
            "Moved to task".into()
        }
        "billable" => {
            let bill = v["billable"].as_bool().ok_or_else(|| ApiError::bad("Choose billable or not"))?;
            sqlx::query(r#"update "TimeEntry" set billable = $3 where id = any($1) and "userId" = $2"#).bind(&ids).bind(&me.id).bind(bill).execute(&state.db).await?;
            if bill { "Marked billable".into() } else { "Marked non-billable".into() }
        }
        "note" => {
            sqlx::query(r#"update "TimeEntry" set note = $3 where id = any($1) and "userId" = $2"#).bind(&ids).bind(&me.id).bind(note_of(&v["note"])?).execute(&state.db).await?;
            "Note updated".into()
        }
        _ => {
            // date / duplicate: same local time of day on the chosen date.
            let day = parse_day(v["date"].as_str()).ok_or_else(|| ApiError::bad("Choose a date"))?;
            assert_week_editable(&state.db, &me.id, local_midnight(day), Some(&me.role)).await?;
            let mut tx = state.db.begin().await?;
            for (id, started, _, dur, task, note, billable, _) in &entries {
                let offset = *started - local_midnight(local_date(*started));
                let start = local_midnight(day) + offset;
                let end = start + Duration::seconds(*dur as i64);
                if op == "date" {
                    sqlx::query(r#"update "TimeEntry" set "startedAt" = $2, "endedAt" = $3 where id = $1"#).bind(id).bind(start).bind(end).execute(&mut *tx).await?;
                } else {
                    sqlx::query(r#"insert into "TimeEntry" (id, "userId", "taskId", "startedAt", "endedAt", "durationSec", note, billable, source) values ($1, $2, $3, $4, $5, $6, $7, $8, 'MANUAL')"#)
                        .bind(util::new_id()).bind(&me.id).bind(task).bind(start).bind(end).bind(dur).bind(note).bind(billable).execute(&mut *tx).await?;
                }
            }
            tx.commit().await?;
            if op == "date" { "Date changed".into() } else { format!("{n} duplicated") }
        }
    };
    Ok(Json(json!({ "ok": msg })))
}
