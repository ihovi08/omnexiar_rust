//! Times → Planning (src/components/timesheet/PlanningTab.tsx, getPlanning in src/lib/planning.ts, bookTime in
//! src/lib/actions/board-extras.ts). Booked hours vs capacity per person, six weeks or six months ahead.
//! Booked = remaining task estimates spread over working days to the due date + resource bookings.
//! Capacity = 40 h a week (months: 8 h per working day), lowered by approved leave.
//! Projects › Boards: hours on a board count toward its project ("Next week by project").
use crate::boards::VISIBLE;
use crate::leave::{approved_between, is_working_day};
use crate::shared::{local_date, local_midnight, week_start};
use crate::team::scope_user_ids;
use crate::times::require_module;
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::{Query, State}, Json};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const PLAN: usize = 6;
const WEEK_H: f64 = 40.0;
const DAY_H: f64 = WEEK_H / 5.0;

fn leave_word(kind: &str) -> &'static str {
    match kind { "SICK" => "sick", "UNPAID" => "unpaid", _ => "holiday" }
}
fn iso_week(d: NaiveDate) -> u32 { d.iso_week().week() }
fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let m0 = d.year() * 12 + d.month0() as i32 + n;
    NaiveDate::from_ymd_opt(m0.div_euclid(12), m0.rem_euclid(12) as u32 + 1, 1).unwrap()
}
fn first(name: &str) -> &str { name.split(' ').next().unwrap_or(name) }

#[derive(Deserialize)]
pub struct PlanQuery {
    team: Option<String>,
    view: Option<String>,
}

pub async fn planning(State(state): State<Shared>, me: Me, Query(q): Query<PlanQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    let months = q.view.as_deref() == Some("months");
    let admin = me.role == "ADMIN";
    let manager = me.privileged();
    let mine = admin && q.team.as_deref() == Some("mine");
    let today = local_date(util::now());
    let this_week = week_start(today);
    let starts: Vec<NaiveDate> = (0..=PLAN).map(|i| if months { add_months(today, i as i32) } else { this_week + Duration::days(7 * i as i64) }).collect();
    let from = starts[0];
    let horizon = starts[PLAN]; // exclusive
    let bucket_of = |d: NaiveDate| (0..PLAN).find(|&i| d >= starts[i] && d < starts[i + 1]);
    // Working days (no weekends or bank holidays) x daily hours, for weeks and months alike.
    let base_cap: Vec<f64> = (0..PLAN).map(|i| {
        let mut n = 0.0;
        let mut d = starts[i];
        while d < starts[i + 1] { if is_working_day(d) { n += 1.0; } d += Duration::days(1); }
        n * DAY_H
    }).collect();

    // admin → everyone (or themselves + reports with "My team"); manager → self + reports; member → self.
    let ids: Vec<String> = if mine {
        let mut v = vec![me.id.clone()];
        v.extend(sqlx::query_as::<_, (String,)>(r#"select id from "User" where "managerId" = $1 and active"#).bind(&me.id).fetch_all(&state.db).await?.into_iter().map(|r| r.0));
        v
    } else {
        scope_user_ids(&state, &me).await?
    };

    let people: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, name, title from "User" where id = any($1) order by name"#)
        .bind(&ids).fetch_all(&state.db).await?;
    // Open tasks with an estimate and a due date on boards I can see (not in the board's last column).
    type T = (String, String, String, i32, Option<NaiveDateTime>, NaiveDateTime);
    let tasks: Vec<T> = sqlx::query_as(&format!(
        r#"select t.id, t."boardId", t."assigneeId", t."estimateMinutes", t."startDate", t."dueDate"
           from "Task" t join "Board" b on b.id = t."boardId"
           where t."archivedAt" is null and t."assigneeId" = any($3) and t."estimateMinutes" > 0 and t."dueDate" is not null
             and b."archivedAt" is null and {VISIBLE}
             and t."columnId" <> coalesce((select c.id from "Column" c where c."boardId" = t."boardId" order by c.position desc limit 1), '')"#
    )).bind(&me.id).bind(manager).bind(&ids).fetch_all(&state.db).await?;
    let task_ids: Vec<String> = tasks.iter().map(|t| t.0.clone()).collect();
    let logged: HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
        r#"select "taskId", coalesce(sum("durationSec"), 0)::bigint from "TimeEntry" where "taskId" = any($1) and "endedAt" is not null group by "taskId""#,
    ).bind(&task_ids).fetch_all(&state.db).await?.into_iter().collect();
    let bookings: Vec<(String, Option<String>, NaiveDateTime, i32)> = sqlx::query_as(
        r#"select "userId", "boardId", "weekStart", hours from "ResourceBooking" where "userId" = any($1) and "weekStart" >= $2 and "weekStart" < $3"#,
    ).bind(&ids).bind(local_midnight(week_start(from))).bind(local_midnight(horizon)).fetch_all(&state.db).await?;
    // Every visible, live board with its project (a project's own id when it is the project).
    type B = (String, String, String, Option<String>);
    let boards: Vec<B> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b.color, b."parentBoardId" from "Board" b where b."archivedAt" is null and {VISIBLE} order by b."createdAt""#
    )).bind(&me.id).bind(manager).fetch_all(&state.db).await?;
    let project_of: HashMap<&str, &str> = boards.iter().map(|b| (b.0.as_str(), b.3.as_deref().unwrap_or(&b.0))).collect();

    let mut booked: HashMap<String, [f64; PLAN]> = ids.iter().map(|i| (i.clone(), [0.0; PLAN])).collect();
    let mut by_project: HashMap<String, [f64; PLAN]> = HashMap::new();
    let mut add = |uid: &str, board: Option<&str>, bi: Option<usize>, h: f64| {
        let Some(bi) = bi else { return };
        if h <= 0.0 { return; }
        if let Some(row) = booked.get_mut(uid) { row[bi] += h; }
        if let Some(p) = board.and_then(|b| project_of.get(b)) { by_project.entry(p.to_string()).or_insert([0.0; PLAN])[bi] += h; }
    };
    for (id, board, uid, est, start, due) in &tasks {
        // Remaining estimate, spread evenly over the weekdays left between start and due.
        let remaining = (*est as f64 / 60.0 - *logged.get(id).unwrap_or(&0) as f64 / 3600.0).max(0.0);
        if remaining == 0.0 { continue; }
        let due = local_date(*due);
        let mut d = start.map(local_date).unwrap_or(today).max(today);
        let mut days = vec![];
        while d <= due && days.len() < 400 { if is_working_day(d) { days.push(d); } d += Duration::days(1); }
        if days.is_empty() { add(uid, Some(board), Some(0), remaining); continue; } // overdue or weekend-only → current bucket
        let n = days.len() as f64;
        for d in days { add(uid, Some(board), bucket_of(d), remaining / n); }
    }
    // Weekly bookings: spread over the week's five weekdays so a week that straddles two months splits correctly.
    for (uid, board, ws, h) in &bookings {
        let ws = local_date(*ws);
        for i in 0..5 { add(uid, board.as_deref(), bucket_of(ws + Duration::days(i)), *h as f64 / 5.0); }
    }

    // Approved leave lowers capacity (8 h per leave day); the leave type labels a fully-off bucket.
    let mut leave_h: HashMap<String, [f64; PLAN]> = ids.iter().map(|i| (i.clone(), [0.0; PLAN])).collect();
    let mut leave_kind: HashMap<String, [Option<String>; PLAN]> = ids.iter().map(|i| (i.clone(), Default::default())).collect();
    for l in approved_between(&state, &ids, from, horizon - Duration::days(1)).await? {
        let mut d = l.start().max(from);
        while d <= l.end() && d < horizon {
            let f = l.fraction(d);
            if let (true, Some(bi)) = (f > 0.0, bucket_of(d)) {
                if let Some(r) = leave_h.get_mut(&l.user_id) { r[bi] += f * DAY_H; }
                if let Some(r) = leave_kind.get_mut(&l.user_id) { r[bi] = Some(l.kind.clone()); }
            }
            d += Duration::days(1);
        }
    }

    struct Cell { h: i64, cap: i64, leave: Option<&'static str> }
    let rows: Vec<(&(String, String, Option<String>), Vec<Cell>)> = people.iter().map(|p| {
        let cells = (0..PLAN).map(|bi| {
            let cap = (base_cap[bi] - leave_h[&p.0][bi]).round().max(0.0) as i64;
            let leave = if cap == 0 { leave_kind[&p.0][bi].as_deref().map(leave_word) } else { None };
            Cell { h: booked[&p.0][bi].round() as i64, cap, leave }
        }).collect();
        (p, cells)
    }).collect();

    let unit = if months { "month" } else { "week" };
    let next = 1;
    let next_start = starts[next];
    let next_week = this_week + Duration::days(7);
    let next_label = format!("W{}", iso_week(next_week));
    let booked_next: i64 = rows.iter().map(|r| r.1[next].h).sum();
    let cap_next: i64 = rows.iter().map(|r| r.1[next].cap).sum();
    let mut free: Vec<(&(String, String, Option<String>), i64)> = rows.iter().map(|r| (r.0, (r.1[next].cap - r.1[next].h).max(0))).filter(|f| f.1 > 0).collect();
    free.sort_by(|a, b| b.1.cmp(&a.1));
    let over: Vec<(&str, usize, i64)> = rows.iter().flat_map(|r| r.1.iter().enumerate().map(move |(i, c)| (r.0 .1.as_str(), i, c.h - c.cap))).filter(|o| o.2 > 0).collect();
    let mut seen = HashSet::new();
    let over_people: Vec<&str> = over.iter().map(|o| o.0).filter(|n| seen.insert(*n)).collect();
    let free_total: i64 = free.iter().map(|f| f.1).sum();
    let pct = |a: i64, b: i64| if b > 0 { a as f64 / b as f64 } else { 0.0 };
    let over_line = match over.first() {
        Some((name, wi, h)) => format!("{name} +{h} h in {}{}",
            if months { starts[*wi].format("%b").to_string() } else { format!("week {}", iso_week(starts[*wi])) },
            if over.len() > 1 { format!(" · +{} more", over.len() - 1) } else { String::new() }),
        None => format!("Nobody is over capacity in the next 6 {unit}s"),
    };
    let cards = json!([
        { "title": if months { format!("Next month · {}", next_start.format("%B")) } else { format!("Next week · {}", next_start.format("%-d %b")) },
          "value": format!("{booked_next} h"), "pct": pct(booked_next, cap_next), "bar": "bg-brand", "caption": format!("booked of {cap_next} h capacity") },
        { "title": format!("Free next {unit}"), "value": format!("{free_total} h"), "pct": pct(free_total, cap_next), "bar": "bg-delivered",
          "caption": if free.is_empty() { "Everyone is fully booked".to_string() } else { free.iter().take(2).map(|f| format!("{} {} h", first(&f.0 .1), f.1)).collect::<Vec<_>>().join(" · ") } },
        { "title": "Over-booked", "value": format!("{} {}", over_people.len(), if over_people.len() == 1 { "person" } else { "people" }),
          "pct": if over_people.is_empty() { 0.0 } else { 1.0 }, "bar": "bg-delayed", "caption": over_line },
    ]);

    let mut projects: Vec<Value> = boards.iter().filter(|b| b.3.is_none()).filter_map(|b| {
        let h = by_project.get(&b.0).map(|a| a[next].round() as i64).unwrap_or(0);
        (h > 0).then(|| json!({ "id": b.0, "name": b.1, "color": b.2, "hours": h }))
    }).collect();
    projects.sort_by_key(|p| -p["hours"].as_i64().unwrap_or(0));

    // "Book time": boards grouped under their project (a project with no boards can be booked itself).
    let book_boards: Vec<Value> = boards.iter().filter(|p| p.3.is_none()).map(|p| {
        let subs: Vec<Value> = boards.iter().filter(|b| b.3.as_deref() == Some(p.0.as_str())).map(|b| json!({ "id": b.0, "name": b.1 })).collect();
        let subs = if subs.is_empty() { vec![json!({ "id": p.0, "name": p.1 })] } else { subs };
        json!({ "project": p.1, "boards": subs })
    }).collect();
    let book_weeks: Vec<Value> = (0..PLAN).map(|i| {
        let w = this_week + Duration::days(7 * i as i64);
        json!({ "value": w.to_string(), "label": format!("Week of {}", w.format("%-d %b")) })
    }).collect();
    let preset = free.first().filter(|_| manager).map(|f| json!({
        "userId": f.0 .0, "week": next_week.to_string(), "hours": f.1.min(40), "label": format!("Book {} for {next_label}", first(&f.0 .1)),
    }));

    Ok(Json(json!({
        "months": months, "mine": mine, "admin": admin, "manager": manager, "unit": unit,
        "capacityLine": if months { "Booked hours vs working hours a month".to_string() } else { "Booked hours vs working hours a week (bank holidays off)".to_string() },
        "buckets": (0..PLAN).map(|i| json!({
            "name": if months { starts[i].format("%b").to_string() } else { format!("W{}", iso_week(starts[i])) },
            "sub": if months { starts[i].format("%Y").to_string() } else { starts[i].format("%-d %b").to_string() },
        })).collect::<Vec<_>>(),
        "rows": rows.iter().map(|(p, cells)| json!({
            "id": p.0, "name": p.1,
            "cells": cells.iter().map(|c| json!({ "h": c.h, "cap": c.cap, "leave": c.leave })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "cards": cards,
        "bookedNext": booked_next,
        "projects": projects,
        "free": free.iter().take(3).map(|f| json!({ "id": f.0 .0, "name": f.0 .1, "title": f.0 .2.clone().unwrap_or_else(|| "Team member".into()), "free": f.1 })).collect::<Vec<_>>(),
        "freeSub": format!("Book them before {} fills up", if months { next_start.format("%B").to_string() } else { next_label.clone() }),
        "people": people.iter().map(|p| json!({ "id": p.0, "name": p.1 })).collect::<Vec<_>>(),
        "bookBoards": book_boards,
        "bookWeeks": book_weeks,
        "preset": preset,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookBody {
    user_id: String,
    board_id: Option<String>,
    week: String,
    hours: f64,
    note: Option<String>,
}

/// bookTime: reserve hours for a person on a board in a week (managers and owners, for people in their scope).
pub async fn book(State(state): State<Shared>, me: Me, Json(b): Json<BookBody>) -> ApiResult<Value> {
    require_module(&state).await?;
    if !me.privileged() { return Err(ApiError::forbidden("Only managers and owners can book people's time")); }
    let hours = b.hours.round() as i64;
    if !(1..=60).contains(&hours) { return Err(ApiError::bad(if hours < 1 { "Book at least 1 hour" } else { "Book at most 60 hours" })); }
    let note = b.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 200) { return Err(ApiError::bad("Keep the note under 200 characters")); }
    let Ok(day) = NaiveDate::parse_from_str(&b.week, "%Y-%m-%d") else { return Err(ApiError::bad("Pick a week")) };
    let active: Option<(String,)> = sqlx::query_as(r#"select id from "User" where id = $1 and active"#).bind(&b.user_id).fetch_optional(&state.db).await?;
    if active.is_none() { return Err(ApiError::bad("Pick an active person")); }
    if !scope_user_ids(&state, &me).await?.contains(&b.user_id) { return Err(ApiError::bad("You can only book yourself and the people who report to you")); }
    let board = b.board_id.filter(|s| !s.is_empty());
    if let Some(id) = &board {
        let found: Option<(String,)> = sqlx::query_as(r#"select id from "Board" where id = $1"#).bind(id).fetch_optional(&state.db).await?;
        if found.is_none() { return Err(ApiError::bad("Pick a board")); }
    }
    sqlx::query(r#"insert into "ResourceBooking" (id, "userId", "boardId", "weekStart", hours, note, "createdById") values ($1, $2, $3, $4, $5, $6, $7)"#)
        .bind(util::new_id()).bind(&b.user_id).bind(&board).bind(local_midnight(week_start(day))).bind(hours as i32).bind(&note).bind(&me.id)
        .execute(&state.db).await?;
    Ok(Json(json!({ "ok": "Time booked" })))
}
