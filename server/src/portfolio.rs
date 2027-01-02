//! Projects → Portfolio (lib/insights.ts getPortfolio + app/(app)/boards/portfolio + /api/portfolio/export).
//! Every project (top-level board): schedule, health, progress, budget burn and next milestone. The forecast margin
//! column comes from Board → Finances (getBoardFinances) and is shown to owners, Finance and managers only; the CSV
//! export adds labour cost for admins. The server lays out the schedule (month axis, bar positions) so the page only draws.
use crate::finance::can_see_pay;
use crate::shared::{local_date, local_midnight, week_start};
use crate::{auth::Me, ApiError, Shared};
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const H: f64 = 3600.0;

#[derive(Deserialize)]
pub struct PQuery { f: Option<String> }

fn to_local(utc: NaiveDateTime) -> NaiveDateTime { Local.from_utc_datetime(&utc).naive_local() }
fn iso(d: NaiveDateTime) -> String { d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
fn dmmm(d: NaiveDateTime) -> String { to_local(d).format("%-d %b").to_string() }

struct Row {
    id: String, name: String, color: String, client: Option<String>, owner: String, owner_color: String,
    total: i64, done: i64, progress: f64, used_h: f64, budget: Option<i32>, budget_pct: Option<f64>, forecast_h: Option<f64>,
    health: &'static str, start: NaiveDateTime, end: Option<NaiveDateTime>, next: Option<(String, NaiveDateTime)>,
    cost: Option<i64>, currency: Option<String>,
}

/// getPortfolio(): one row per top-level, unarchived board (sub-boards are part of their parent).
async fn rows(state: &Shared, admin: bool, now: NaiveDateTime) -> Result<(Vec<Row>, NaiveDateTime), ApiError> {
    let db = &state.db;
    let today = local_midnight(local_date(now));
    type B = (String, String, String, Option<String>, Option<i32>, NaiveDateTime, String, String);
    let boards: Vec<B> = sqlx::query_as(
        r#"select b.id, b.name, b.color, b.client, b."budgetHours", b."createdAt", u.name, u."avatarColor"
           from "Board" b join "User" u on u.id = b."createdById"
           where b."archivedAt" is null and b."parentBoardId" is null order by b."createdAt" asc"#,
    ).fetch_all(db).await?;
    let ids: Vec<String> = boards.iter().map(|b| b.0.clone()).collect();
    // A project's tasks live on its live sub-boards too: every board maps to its top-level project.
    let subs: Vec<(String, String)> = sqlx::query_as(
        r#"select id, "parentBoardId" from "Board" where "archivedAt" is null and "parentBoardId" = any($1)"#,
    ).bind(&ids).fetch_all(db).await?;
    let mut root_of: HashMap<String, String> = ids.iter().map(|i| (i.clone(), i.clone())).collect();
    for (sub, parent) in subs { root_of.insert(sub, parent); }
    let all_ids: Vec<String> = root_of.keys().cloned().collect();
    let lastcol: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
        r#"select distinct on ("boardId") "boardId", id from "Column" where "boardId" = any($1) order by "boardId", position desc"#,
    ).bind(&all_ids).fetch_all(db).await?.into_iter().collect();
    type T = (String, String, Option<String>, Option<NaiveDateTime>, Option<NaiveDateTime>, NaiveDateTime, String);
    let tasks: Vec<T> = sqlx::query_as(
        r#"select id, "boardId", "columnId", "dueDate", "startDate", "createdAt", title from "Task" where "boardId" = any($1) and "archivedAt" is null"#,
    ).bind(&all_ids).fetch_all(db).await?;
    let miles: Vec<(String, String, NaiveDateTime)> = sqlx::query_as(
        r#"select "boardId", title, date from "Milestone" where "boardId" = any($1) order by date asc"#,
    ).bind(&all_ids).fetch_all(db).await?;
    let task_ids: Vec<String> = tasks.iter().map(|t| t.0.clone()).collect();
    let entries: Vec<(String, String, NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(
        r#"select "taskId", "userId", "startedAt", "endedAt", "durationSec" from "TimeEntry" where "taskId" = any($1)"#,
    ).bind(&task_ids).fetch_all(db).await?;
    let board_of: HashMap<&str, &str> = tasks.iter().filter_map(|t| root_of.get(&t.1).map(|r| (t.0.as_str(), r.as_str()))).collect();
    let mut sec_b: HashMap<String, f64> = HashMap::new();
    let mut sec_bu: HashMap<String, HashMap<String, f64>> = HashMap::new();
    for (tid, uid, st, en, dur) in &entries {
        let Some(b) = board_of.get(tid.as_str()) else { continue };
        let s = if en.is_some() { *dur as f64 } else { ((now - *st).num_seconds()).max(0) as f64 };
        *sec_b.entry(b.to_string()).or_default() += s;
        *sec_bu.entry(b.to_string()).or_default().entry(uid.clone()).or_default() += s;
    }
    let rates: HashMap<String, (i32, String)> = if admin {
        let users: Vec<String> = entries.iter().map(|e| e.1.clone()).collect::<HashSet<_>>().into_iter().collect();
        sqlx::query_as::<_, (String, i32, String)>(
            r#"select distinct on ("userId") "userId", "rateCents", currency from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2
               order by "userId", "effectiveFrom" desc, "createdAt" desc"#,
        ).bind(&users).bind(now).fetch_all(db).await?.into_iter().map(|(u, r, c)| (u, (r, c))).collect()
    } else { HashMap::new() };

    let mut out = vec![];
    for (id, name, color, client, budget, created, owner, owner_color) in boards {
        let bt: Vec<&T> = tasks.iter().filter(|t| root_of.get(&t.1) == Some(&id)).collect();
        let total = bt.len() as i64;
        // Done = in the last column of the board the task is on.
        let is_done = |t: &&T| lastcol.get(&t.1).is_some_and(|c| t.2.as_ref() == Some(c));
        let done = bt.iter().filter(|t| is_done(t)).count() as i64;
        let progress = if total > 0 { done as f64 / total as f64 } else { 0.0 };
        let used_h = sec_b.get(&id).copied().unwrap_or(0.0) / H;
        let overdue = bt.iter().filter(|t| !is_done(t) && t.3.is_some_and(|d| d < today)).count();
        let start = bt.iter().map(|t| t.4.unwrap_or(t.5)).fold(created, |a, b| a.min(b));
        let bm: Vec<&(String, String, NaiveDateTime)> = miles.iter().filter(|m| root_of.get(&m.0) == Some(&id)).collect();
        // Never an end before the start (a due date set before the first task's start).
        let end = bt.iter().filter_map(|t| t.3).chain(bm.iter().map(|m| m.2)).max().map(|e| e.max(start));
        let elapsed = match end {
            Some(e) if e > start => (((now - start).num_milliseconds() as f64) / ((e - start).num_milliseconds() as f64)).clamp(0.0, 1.0),
            _ => 0.0,
        };
        let budget = budget.filter(|b| *b != 0);
        let budget_pct = budget.map(|b| used_h / b as f64);
        let forecast_h = budget.and_then(|_| (progress > 0.05).then(|| used_h / progress));
        let health = if overdue >= 2 || elapsed - progress > 0.4 { "behind" }
            else if overdue >= 1 || budget_pct.is_some_and(|p| p - progress > 0.25) || forecast_h.is_some_and(|f| f > budget.unwrap_or(0) as f64 * 1.1) { "at-risk" }
            else { "on-track" };
        let next_ms = bm.iter().find(|m| m.2 >= today).map(|m| (m.1.clone(), m.2));
        let next = next_ms.or_else(|| {
            bt.iter().filter(|t| !is_done(t) && t.3.is_some_and(|d| d >= today)).min_by_key(|t| t.3).map(|t| (t.6.clone(), t.3.unwrap()))
        });
        let (mut cost, mut currency) = (None, None);
        if admin {
            let mut c = 0i64;
            for (uid, s) in sec_bu.get(&id).into_iter().flatten() {
                if let Some((r, cur)) = rates.get(uid) { c += ((s / H) * *r as f64).round() as i64; currency = Some(cur.clone()); }
            }
            cost = Some(c);
        }
        out.push(Row { id, name, color, client, owner, owner_color, total, done, progress, used_h, budget, budget_pct, forecast_h, health, start, end, next, cost, currency });
    }
    Ok((out, today))
}

/// getBoardFinances(board).forecastMargin ?? plannedMargin for a top-level board (sub-board time rolls up).
async fn margin(state: &Shared, me: &Me, board: &str, budget_hours: Option<i32>, created: NaiveDateTime, now: NaiveDateTime) -> Result<Option<f64>, ApiError> {
    let db = &state.db;
    let fin: Option<(Option<String>, String, Option<i32>, Option<NaiveDateTime>)> = sqlx::query_as(
        r#"select "clientId", billing, "valueCents", "goLiveAt" from "BoardFinance" where "boardId" = $1"#,
    ).bind(board).fetch_optional(db).await?;
    let managers_see: Option<bool> = sqlx::query_scalar(r#"select "managersSeeHours" from "ProjectBudget" where "boardId" = $1"#).bind(board).fetch_optional(db).await?;
    let last_ms: Option<NaiveDateTime> = sqlx::query_scalar(r#"select max(date) from "Milestone" where "boardId" = $1"#).bind(board).fetch_one(db).await?;
    let entries: Vec<(String, NaiveDateTime, i32, bool)> = sqlx::query_as(
        r#"select e."userId", e."startedAt", e."durationSec", e.billable from "TimeEntry" e join "Task" t on t.id = e."taskId"
           where (t."boardId" = $1 or t."boardId" in (select id from "Board" where "parentBoardId" = $1)) and e."endedAt" is not null"#,
    ).bind(board).fetch_all(db).await?;
    let users: Vec<String> = entries.iter().map(|e| e.0.clone()).collect::<HashSet<_>>().into_iter().collect();
    let approved: HashSet<(String, NaiveDate)> = sqlx::query_as::<_, (String, NaiveDateTime)>(
        r#"select "userId", "weekStart" from "Timesheet" where "userId" = any($1) and status = 'APPROVED'"#,
    ).bind(&users).fetch_all(db).await?.into_iter().map(|(u, w)| (u, local_date(w))).collect();
    let wk = |d: NaiveDateTime| week_start(local_date(d));
    let ok = |u: &str, d: NaiveDateTime| approved.contains(&(u.to_string(), wk(d)));
    let used: f64 = entries.iter().map(|e| e.2 as f64).sum();
    let mut per: HashMap<&str, f64> = HashMap::new();
    for e in &entries { if ok(&e.0, e.1) { *per.entry(e.0.as_str()).or_default() += e.2 as f64; } }
    let pay: HashMap<String, i32> = sqlx::query_as::<_, (String, i32)>(
        r#"select distinct on ("userId") "userId", "rateCents" from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2
           order by "userId", "effectiveFrom" desc, "createdAt" desc"#,
    ).bind(&users).bind(now).fetch_all(db).await?.into_iter().collect();
    let (mut cost, mut appr) = (0i64, 0f64);
    for (u, s) in &per {
        if *s <= 0.0 { continue; }
        cost += ((s / H) * pay.get(*u).copied().unwrap_or(0) as f64).round() as i64;
        appr += s;
    }
    let avg = if appr > 0.0 { cost as f64 / (appr / H) } else { 0.0 };

    // Weekly burn → forecast to go-live.
    let this_week = week_start(local_date(now));
    let first = entries.iter().map(|e| e.1).min().map(wk).unwrap_or_else(|| wk(created));
    let go_live = fin.as_ref().and_then(|f| f.3).or(last_ms).map(|d| local_date(d)).unwrap_or(this_week + Duration::days(21));
    let last_week = week_start(go_live.max(this_week));
    let mut weeks = vec![];
    let mut w = first;
    while w <= last_week && weeks.len() < 26 { weeks.push(w); w += Duration::days(7); }
    let mut by_week: HashMap<NaiveDate, f64> = HashMap::new();
    for e in &entries { *by_week.entry(wk(e.1)).or_default() += e.2 as f64; }
    let past: Vec<&NaiveDate> = weeks.iter().filter(|w| **w <= this_week).collect();
    let recent: Vec<f64> = past.iter().rev().take(4).map(|w| by_week.get(*w).copied().unwrap_or(0.0)).collect();
    let rate = if recent.is_empty() { 0.0 } else { recent.iter().sum::<f64>() / recent.len() as f64 };
    let future = weeks.iter().filter(|w| **w > this_week).count() as f64;
    let forecast_sec = used + rate * future;

    let client = fin.as_ref().and_then(|f| f.0.clone());
    let hourly = client.is_some() && fin.as_ref().is_some_and(|f| f.1 == "TIME");
    let value = fin.as_ref().and_then(|f| f.2).filter(|v| *v != 0).map(|v| v as f64);
    let budget_hours = if !can_see_pay(me) && managers_see == Some(false) { None } else { budget_hours };
    let budget_sec = budget_hours.unwrap_or(0) as f64 * H;
    let planned; let forecast;
    if hourly {
        let hist: Vec<(String, Option<i32>, NaiveDateTime)> = sqlx::query_as(
            r#"select mode, "hourlyRateCents", "appliesFrom" from "ClientBillingRate" where "clientId" = $1 order by "appliesFrom" asc, "createdAt" asc"#,
        ).bind(client.as_deref().unwrap_or("")).fetch_all(db).await?;
        let at = |d: NaiveDateTime| hist.iter().filter(|r| r.2 <= d).last();
        let mut rev = 0i64;
        for e in entries.iter().filter(|e| e.3 && ok(&e.0, e.1)) {
            if let Some((m, Some(c), _)) = at(e.1) { if m == "HOURLY" { rev += ((e.2 as f64 / H) * *c as f64).round() as i64; } }
        }
        let hr = at(now).filter(|r| r.0 == "HOURLY").and_then(|r| r.1).filter(|c| *c != 0).map(|c| c as f64);
        planned = match hr { Some(h) if avg != 0.0 => Some((h - avg) / h), _ => None };
        forecast = (rev > 0).then(|| (rev - cost) as f64 / rev as f64);
    } else {
        planned = match value { Some(v) if budget_sec != 0.0 && avg != 0.0 => Some((v - budget_sec / H * avg) / v), _ => None };
        forecast = match value { Some(v) if avg != 0.0 => Some((v - forecast_sec / H * avg) / v), _ => None };
    }
    Ok(forecast.or(planned))
}

fn filter_rows(rows: Vec<Row>, f: &str) -> Vec<Row> {
    rows.into_iter().filter(|r| match f { "client" => r.client.is_some(), "internal" => r.client.is_none(), _ => true }).collect()
}
fn months_between(a: NaiveDate, b: NaiveDate) -> i32 { (b.year() - a.year()) * 12 + b.month() as i32 - a.month() as i32 }
fn add_month(d: NaiveDate) -> NaiveDate { if d.month() == 12 { NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap() } else { NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1).unwrap() } }

/// GET /api/portfolio?f=all|client|internal
pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<PQuery>) -> Result<Json<Value>, ApiError> {
    let now = chrono::Utc::now().naive_utc();
    let filter = match q.f.as_deref() { Some("client") => "client", Some("internal") => "internal", _ => "all" };
    let (all, today) = rows(&state, false, now).await?;
    let count = all.len();
    // The one callout under the table: the board whose budget is in the most trouble.
    let worst = all.iter().filter(|r| r.budget.is_some() && r.forecast_h.is_some_and(|f| f > r.budget.unwrap() as f64))
        .max_by(|a, b| (a.forecast_h.unwrap() / a.budget.unwrap() as f64).total_cmp(&(b.forecast_h.unwrap() / b.budget.unwrap() as f64)))
        .map(|w| {
            let b = w.budget.unwrap() as f64; let f = w.forecast_h.unwrap();
            json!({ "name": w.name, "text": format!("{} has used {}% of its {} h budget with {} of {} tasks done. Forecast: {} h (+{} h) — {}",
                w.name, (w.budget_pct.unwrap_or(0.0) * 100.0).round(), b, w.done, w.total, f.round(), (f - b).round(),
                match &w.client { Some(c) => format!("raise a change request with {c}."), None => "review the scope.".into() }) })
        });
    let show_margin = can_see_pay(&me) || me.privileged();
    let mut margins: HashMap<String, Option<f64>> = HashMap::new();
    if show_margin {
        let created: HashMap<String, NaiveDateTime> = sqlx::query_as::<_, (String, NaiveDateTime)>(r#"select id, "createdAt" from "Board" where "parentBoardId" is null and "archivedAt" is null"#)
            .fetch_all(&state.db).await?.into_iter().collect();
        for r in &all { margins.insert(r.id.clone(), margin(&state, &me, &r.id, r.budget, created.get(&r.id).copied().unwrap_or(now), now).await?); }
    }
    let rows = filter_rows(all, filter);

    // Schedule axis: whole months covering every project, at least three months (local time).
    let today_l = to_local(today);
    let min = rows.iter().map(|r| to_local(r.start)).fold(today_l, |a, b| a.min(b));
    let max = rows.iter().map(|r| to_local(r.end.unwrap_or(r.start))).fold(today_l, |a, b| a.max(b));
    let from = NaiveDate::from_ymd_opt(min.year(), min.month(), 1).unwrap();
    let mut to = add_month(NaiveDate::from_ymd_opt(max.year(), max.month(), 1).unwrap());
    if months_between(from, to) < 3 { to = add_month(add_month(add_month(from))); }
    let (fa, ta) = (from.and_hms_opt(0, 0, 0).unwrap(), to.and_hms_opt(0, 0, 0).unwrap());
    let span = (ta - fa).num_milliseconds() as f64;
    let pos = |d: NaiveDateTime| (((d - fa).num_milliseconds() as f64) / span * 100.0).clamp(0.0, 100.0);
    let mut months = vec![];
    let mut m = from;
    while m < to { months.push(json!({ "label": m.format("%b").to_string(), "pos": pos(m.and_hms_opt(0, 0, 0).unwrap()) })); m = add_month(m); }

    let items: Vec<Value> = rows.iter().map(|r| {
        let (s, e) = (to_local(r.start), to_local(r.end.unwrap_or(r.start)));
        let l = pos(s); let w = (pos(e) - l).max(1.5);
        let range = format!("{} – {}", dmmm(r.start), if r.end.is_some() { dmmm(r.end.unwrap()) } else { "no due dates".into() });
        let pct = (r.progress * 100.0).round() as i64;
        let bp = r.budget_pct.map(|p| (p * 100.0).round() as i64);
        let warn = bp.is_some_and(|b| b > 100 || (r.health != "on-track" && b > 70));
        let (cls, label) = match r.health { "behind" => ("tag-delayed", "Behind"), "at-risk" => ("tag-warning", "At risk"), _ => ("tag-done", "On track") };
        json!({
            "id": r.id, "name": r.name, "color": r.color, "client": r.client, "owner": r.owner, "ownerFirst": r.owner.split(' ').next().unwrap_or(""),
            "ownerColor": r.owner_color, "healthClass": cls, "healthLabel": label, "pct": pct, "done": r.done, "total": r.total,
            "budgetHours": r.budget, "usedH": r.used_h.round() as i64, "bp": bp, "warn": warn,
            "margin": margins.get(&r.id).copied().flatten().map(|m| (m * 100.0).round() as i64),
            "next": r.next.as_ref().map(|(t, d)| format!("{t} · {}", dmmm(*d))),
            "range": range, "left": l, "width": w.min(100.0 - l), "clipped": l + w > 100.0,
        })
    }).collect();
    Ok(Json(json!({
        "filter": filter, "count": count, "rows": items, "worst": worst, "showMargin": show_margin, "months": months,
        "axis": format!("{} – {}", from.format("%b %Y"), (to - Duration::days(1)).format("%b %Y")),
        "today": today_l.format("%-d %b").to_string(), "todayPos": pos(today_l),
    })))
}

fn cell(v: &str) -> String {
    let safe = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{v}") } else { v.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

/// GET /api/portfolio/export?f= — CSV; labour cost only for admins.
pub async fn export(State(state): State<Shared>, me: Me, Query(q): Query<PQuery>) -> Result<Response, ApiError> {
    let now = chrono::Utc::now().naive_utc();
    let admin = me.role == "ADMIN";
    let (all, _) = rows(&state, admin, now).await?;
    let rows = filter_rows(all, q.f.as_deref().unwrap_or("all"));
    let mut head: Vec<String> = ["Board", "Client", "Owner", "Health", "Tasks done", "Tasks", "Progress %", "Hours used", "Budget hours", "Forecast hours"].map(String::from).to_vec();
    if admin { head.extend(["Labour cost".into(), "Currency".into()]); }
    head.extend(["Start".into(), "End".into(), "Next milestone".into()]);
    let mut out = vec![head];
    for r in &rows {
        let mut l = vec![r.name.clone(), r.client.clone().unwrap_or("Internal".into()), r.owner.clone(), r.health.into(), r.done.to_string(), r.total.to_string(),
            ((r.progress * 100.0).round() as i64).to_string(), format!("{:.1}", r.used_h), r.budget.map(|b| b.to_string()).unwrap_or_default(),
            r.forecast_h.map(|f| format!("{:.0}", f)).unwrap_or_default()];
        if admin { l.extend([r.cost.map(|c| format!("{:.2}", c as f64 / 100.0)).unwrap_or_default(), r.currency.clone().unwrap_or_default()]); }
        l.extend([iso(r.start)[..10].to_string(), r.end.map(|e| iso(e)[..10].to_string()).unwrap_or_default(),
            r.next.as_ref().map(|(t, d)| format!("{t} {}", &iso(*d)[..10])).unwrap_or_default()]);
        out.push(l);
    }
    let body = out.iter().map(|l| l.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("\r\n");
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"portfolio-{}.csv\"", now.format("%Y-%m-%d"))),
        ],
        body,
    ).into_response())
}
