//! Times → Team (src/components/timesheet/TeamTab.tsx, TeamClient.tsx, getTeamLive in src/lib/team.ts and
//! liveStatus / scopeUserIds / secondsByUser in src/lib/live.ts). Live status for the people in my scope.
use crate::leave::{leave_seconds_by_user, on_leave};
use crate::shared::{local_date, local_midnight, period_start};
use crate::times::{iso, parse_day, require_module};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::{Query, State}, Json};
use chrono::{Duration, Local, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const BREAK_WINDOW_SEC: i64 = 3600;

fn hhmm(d: NaiveDateTime) -> String { Local.from_utc_datetime(&d).format("%H:%M").to_string() }
/// formatDistanceToNowStrict with "minutes" shortened to "min" (as the Next app shows it).
fn distance(sec: i64) -> String {
    let s = sec.max(0);
    if s < 60 { return format!("{s} second{}", if s == 1 { "" } else { "s" }); }
    let m = (s as f64 / 60.0).round() as i64;
    if m < 60 { return format!("{m} min"); }
    let h = (s as f64 / 3600.0).round() as i64;
    format!("{h} hour{}", if h == 1 { "" } else { "s" })
}
/// formatHM
fn hm(sec: i64) -> String {
    let m = (sec.max(0) + 30) / 60;
    format!("{}:{:02}", m / 60, m % 60)
}
/// nameList: "Priya, Tom +2".
fn name_list(names: &[String], max: usize) -> String {
    if names.len() <= max { names.join(", ") } else { format!("{} +{}", names[..max].join(", "), names.len() - max) }
}

/// scopeUserIds: admin → every active staff member; manager → self and their active reports.
pub(crate) async fn scope_user_ids(state: &Shared, me: &Me) -> Result<Vec<String>, ApiError> {
    let rows: Vec<(String,)> = if me.role == "ADMIN" {
        sqlx::query_as(r#"select id from "User" where active and role <> 'CLIENT' order by name"#).fetch_all(&state.db).await?
    } else if me.role == "MANAGER" {
        let mut r: Vec<(String,)> = vec![(me.id.clone(),)];
        r.extend(sqlx::query_as::<_, (String,)>(r#"select id from "User" where "managerId" = $1 and active order by name"#).bind(&me.id).fetch_all(&state.db).await?);
        r
    } else {
        vec![(me.id.clone(),)]
    };
    Ok(rows.into_iter().map(|r| r.0).collect())
}

/// secondsByUser (work only: approved leave lowers capacity instead of counting as hours).
pub(crate) async fn work_seconds(state: &Shared, ids: &[String], from: NaiveDateTime, to: NaiveDateTime, now: NaiveDateTime) -> Result<HashMap<String, i64>, ApiError> {
    let rows: Vec<(String, NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(
        r#"select "userId", "startedAt", "endedAt", "durationSec" from "TimeEntry" where "userId" = any($1) and "startedAt" >= $2 and "startedAt" < $3 and source <> 'LEAVE'"#,
    ).bind(ids).bind(from).bind(to).fetch_all(&state.db).await?;
    let mut out = HashMap::new();
    for (u, s, e, d) in rows {
        *out.entry(u).or_insert(0) += if e.is_some() { d as i64 } else { (now - s).num_seconds().max(0) };
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct TeamQuery {
    period: Option<String>,
}

pub async fn team(State(state): State<Shared>, me: Me, Query(q): Query<TeamQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    if !me.privileged() { return Err(ApiError::forbidden("Only managers can see live team status")); }
    let now = util::now();
    let today = local_date(now);
    let p = period_start(parse_day(q.period.as_deref()).unwrap_or(today));
    let admin = me.role == "ADMIN";
    let scope = scope_user_ids(&state, &me).await?;
    let ids: Vec<String> = if admin { scope } else { scope.into_iter().filter(|i| *i != me.id).collect() };

    type P = (String, String, Option<String>, String, Option<String>, Option<NaiveDateTime>);
    let people: Vec<P> = sqlx::query_as(
        r#"select u.id, u.name, u.title, u.role, m.name, u."lastLoginAt" from "User" u left join "User" m on m.id = u."managerId" where u.id = any($1) order by u.name"#,
    ).bind(&ids).fetch_all(&state.db).await?;
    // Live status: a running timer → working; stopped within the hour today → on break; else offline.
    type R = (String, NaiveDateTime, Option<String>, Option<String>, Option<String>, Option<String>);
    let running: Vec<R> = sqlx::query_as(
        r#"select e."userId", e."startedAt", t.id, t.title, t."boardId", b.name from "TimeEntry" e left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId"
           where e."userId" = any($1) and e."endedAt" is null"#,
    ).bind(&ids).fetch_all(&state.db).await?;
    let last_ended: Vec<(String, Option<NaiveDateTime>)> = sqlx::query_as(
        r#"select "userId", max("endedAt") from "TimeEntry" where "userId" = any($1) and "endedAt" is not null and "endedAt" <= $2 and source <> 'LEAVE' group by "userId""#,
    ).bind(&ids).bind(now).fetch_all(&state.db).await?;
    let last_ended: HashMap<String, NaiveDateTime> = last_ended.into_iter().filter_map(|(u, t)| t.map(|t| (u, t))).collect();
    let midnight = local_midnight(today);
    let today_sec = work_seconds(&state, &ids, midnight, local_midnight(today + Duration::days(1)), now).await?;
    let period_sec = work_seconds(&state, &ids, local_midnight(p), local_midnight(p + Duration::days(14)), now).await?;
    let goal_h = crate::shared::time_rules(&state.db).await.weekly_goal_h;
    let leave_sec = leave_seconds_by_user(&state, &ids, p, p + Duration::days(14)).await?;
    let away = on_leave(&state, &ids, today).await?;

    let mut rows = vec![];
    let (mut on_break, mut offline) = (vec![], vec![]);
    for (id, name, title, role, manager, login) in &people {
        let run = running.iter().find(|r| &r.0 == id);
        let ended = last_ended.get(id).copied();
        let last_active = match (ended, *login) {
            (Some(e), Some(l)) => Some(if e > l { e } else { l }),
            (e, l) => l.or(e),
        };
        let (status, since, paused_at) = match (run, ended) {
            (Some(r), _) => ("working", Some(r.1), None),
            (None, Some(e)) if e >= midnight && (now - e).num_seconds() <= BREAK_WINDOW_SEC => ("break", Some(e), Some(e)),
            _ => ("offline", last_active, None),
        };
        let leave = if status == "working" { None } else { away.get(id) };
        let leave_s = leave_sec.get(id).copied().unwrap_or(0);
        let (status_label, status_sub) = match status {
            "working" => ("Working".to_string(), format!("since {}", hhmm(since.unwrap()))),
            "break" => ("On break".to_string(), format!("paused {} ago", distance((now - paused_at.unwrap()).num_seconds()))),
            _ => match leave {
                Some(l) => ((if l.kind == "SICK" { "Off sick" } else { "On leave" }).to_string(), format!("back {}", l.back_on.format("%a %-d %b"))),
                None => ("Offline".to_string(), last_active.map(|t| format!("last active {}", hhmm(t))).unwrap_or_else(|| "not active yet".into())),
            },
        };
        if status == "break" {
            on_break.push(format!("{name} · {}", distance((now - paused_at.unwrap()).num_seconds())));
        }
        if status == "offline" {
            offline.push(if leave.is_some() { format!("{name} (on leave)") } else { name.clone() });
        }
        let sub: Vec<String> = [title.clone().filter(|t| !t.is_empty()), (role == "ADMIN").then(|| "Owner".to_string())].into_iter().flatten().collect();
        let today_s = today_sec.get(id).copied().unwrap_or(0);
        let period_s = period_sec.get(id).copied().unwrap_or(0);
        rows.push(json!({
            "userId": id, "name": name,
            "sub": if sub.is_empty() { role.to_lowercase() } else { sub.join(" · ") },
            "status": status, "statusLabel": status_label, "statusSub": status_sub, "onLeave": leave.is_some(),
            "since": if status == "working" { since.map(iso) } else { None },
            "task": run.and_then(|r| r.2.clone().map(|tid| json!({ "id": tid, "title": r.3, "boardId": r.4, "boardName": r.5 }))),
            "todaySec": today_s, "periodSec": period_s,
            "periodLine": format!("{} of {}", hm(period_s), hm(crate::shared::period_capacity(p, goal_h, leave_s))),
            "leaveLine": (leave_s > 0).then(|| format!("{} d leave", (leave_s as f64 / (goal_h / 5.0 * 3600.0).max(1.0) * 10.0).round() / 10.0)),
            "leaveTitle": (leave_s > 0).then(|| format!("Capacity lowered by {} h of approved time off", (leave_s as f64 / 3600.0).round())),
            "manager": manager,
        }));
    }
    let total = rows.len();
    let count = |s: &str| rows.iter().filter(|r| r["status"] == s).count();
    let (working, breaks, off) = (count("working"), count("break"), count("offline"));
    let team_today: i64 = today_sec.values().sum();
    let cap: i64 = people.iter().filter(|u| rows.iter().any(|r| r["userId"] == u.0.as_str() && !r["onLeave"].as_bool().unwrap_or(false))).count() as i64 * 8 * 3600;
    let pct = |n: usize| if total > 0 { n as f64 / total as f64 * 100.0 } else { 0.0 };
    let range = format!("{} – {}", p.format("%-d %b"), (p + Duration::days(13)).format("%-d %b"));
    let people_word = if total == 1 { "person" } else { "people" };
    Ok(Json(json!({
        "scope": if admin { "admin" } else { "manager" },
        "cards": [
            { "title": "Working now", "value": working.to_string(), "pct": pct(working), "color": "#52E08A", "caption": format!("of {total} {people_word}") },
            { "title": "On break", "value": breaks.to_string(), "pct": pct(breaks), "color": "#FF7A8A", "caption": if on_break.is_empty() { "nobody right now".to_string() } else { name_list(&on_break, 1) } },
            { "title": "Offline", "value": off.to_string(), "pct": pct(off), "color": "#1268DC", "caption": if offline.is_empty() { "everyone checked in".to_string() } else { name_list(&offline, 2) } },
            { "title": if admin { "Hours today" } else { "Team hours today" }, "value": hm(team_today), "pct": if cap > 0 { team_today as f64 / cap as f64 * 100.0 } else { 0.0 }, "color": "#1268DC",
              "caption": if admin { format!("Team · {range}") } else { format!("pay period {range}") } },
        ],
        "note": (!admin).then(|| format!("You see the {total} {people_word} assigned to you. Owners see everyone in the workspace.")),
        "people": rows,
    })))
}
