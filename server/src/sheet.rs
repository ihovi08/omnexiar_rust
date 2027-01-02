//! Times → Timesheet (src/components/timesheet/MySheetTab.tsx, TimesheetGrid.tsx, TimesheetClient.tsx, getTimesheet in
//! src/lib/queries.ts, the timesheet actions in src/lib/actions/time.ts and /api/timesheet/export).
//! Week grid, pay-period view, submit / reopen, manual entries and the CSV export.
use crate::boards::{access, load_board, Access, VISIBLE};
use crate::shared::{assert_week_editable, audit, local_date, local_midnight, notify, period_start, round_seconds, time_rules, week_start, Notify, TimeRules};
use crate::times::{assert_task_view, combine_status, entries_between, label, parse_day, require_module, reviewable_ids, ymd, EntryRow};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};

const WEEK_TARGET_SEC: i64 = 40 * 3600;

fn body(b: &Bytes) -> Value { serde_json::from_slice(b).unwrap_or(Value::Null) }
/// An instant in the server's local time, date-fns style ("EEE d MMM" → "%a %-d %b").
fn lf(d: NaiveDateTime, f: &str) -> String { Local.from_utc_datetime(&d).format(f).to_string() }
/// formatHM: "1:30", minutes rounded.
fn hm(sec: i64) -> String {
    let m = (sec.abs() as f64 / 60.0).round() as i64;
    format!("{}{}:{:02}", if sec < 0 { "-" } else { "" }, m / 60, m % 60)
}
/// Weekends and bank holidays: no time is expected.
fn weekend(d: NaiveDate) -> bool { !crate::leave::is_working_day(d) }
/// "23–29 Nov" (short) or "23 – 29 Nov".
fn week_range(a: NaiveDate, short: bool) -> String {
    let b = a + Duration::days(6);
    let sep = if short { "–" } else { " – " };
    if a.month() == b.month() { format!("{}{sep}{}", a.format("%-d"), b.format("%-d %b")) } else { format!("{}{sep}{}", a.format("%-d %b"), b.format("%-d %b")) }
}
/// Gaps of 5 min – 3 h between consecutive spans (times-track findGaps).
fn gaps(spans: &[(NaiveDateTime, NaiveDateTime)]) -> Vec<(NaiveDateTime, NaiveDateTime, i64)> {
    let mut s = spans.to_vec();
    s.sort_by_key(|x| x.0);
    s.windows(2)
        .filter_map(|w| {
            let d = (w[1].0 - w[0].1).num_seconds();
            (300..=3 * 3600).contains(&d).then_some((w[0].1, w[1].0, d))
        })
        .collect()
}

pub(crate) async fn approver_is_admin(state: &Shared) -> Result<bool, ApiError> {
    let row: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'approvalRules'"#).fetch_optional(&state.db).await?;
    Ok(row.and_then(|(v,)| serde_json::from_str::<Value>(&v).ok()).is_some_and(|v| v["approver"] == "ADMIN"))
}

/// live.canReview: an owner reviews anyone (and their own time); a manager only the people assigned to them.
pub(crate) async fn can_review(state: &Shared, me: &Me, owner: &str) -> Result<bool, ApiError> {
    if owner == me.id { return Ok(me.role == "ADMIN"); }
    if me.role == "ADMIN" { return Ok(true); }
    if me.role != "MANAGER" || approver_is_admin(state).await? { return Ok(false); }
    let m: Option<(Option<String>,)> = sqlx::query_as(r#"select "managerId" from "User" where id = $1"#).bind(owner).fetch_optional(&state.db).await?;
    Ok(m.and_then(|m| m.0).as_deref() == Some(me.id.as_str()))
}

/// live.reviewersFor: the person's active manager, else every active owner but them.
pub(crate) async fn reviewers_for(state: &Shared, user_id: &str) -> Result<Vec<Option<String>>, ApiError> {
    let admins = || async {
        let rows: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where role = 'ADMIN' and active and id <> $1"#).bind(user_id).fetch_all(&state.db).await?;
        Ok::<_, ApiError>(rows.into_iter().map(|r| Some(r.0)).collect::<Vec<_>>())
    };
    if approver_is_admin(state).await? { return admins().await; }
    let m: Option<(Option<String>, Option<bool>, Option<String>)> = sqlx::query_as(
        r#"select u."managerId", m.active, m.role from "User" u left join "User" m on m.id = u."managerId" where u.id = $1"#,
    ).bind(user_id).fetch_optional(&state.db).await?;
    match m {
        Some((Some(mid), Some(true), Some(role))) if role == "MANAGER" || role == "ADMIN" => Ok(vec![Some(mid)]),
        _ => admins().await,
    }
}

pub(crate) async fn closed_at(state: &Shared, p: NaiveDate) -> Result<Option<NaiveDateTime>, ApiError> {
    let row: Option<(Option<NaiveDateTime>,)> = sqlx::query_as(r#"select "closedAt" from "PayPeriod" where start = $1"#).bind(local_midnight(p)).fetch_optional(&state.db).await?;
    Ok(row.and_then(|r| r.0))
}

// ───────────── Read: one week of the grid ─────────────

struct Week {
    json: Value,
    status: String,
    period_status: String,
    sheet_id: Option<String>,
    review_note: Option<String>,
    reviewed_by: Option<String>,
    entries: Vec<EntryRow>,
}

async fn load_week(state: &Shared, view_id: &str, wk: NaiveDate, today: NaiveDate) -> Result<Week, ApiError> {
    let now = util::now();
    let entries = entries_between(state, view_id, local_midnight(wk), local_midnight(wk + Duration::days(7))).await?;
    struct Row {
        id: String,
        label: String,
        board: String,
        color: String,
        per_day: [i64; 7],
        read_only: bool,
    }
    let mut rows: Vec<Row> = vec![];
    let mut billable = 0i64;
    for e in &entries {
        let i = (local_date(e.started_at) - wk).num_days().clamp(0, 6) as usize;
        if e.source == "LEAVE" {
            // Approved time off is pre-filled and only changes from Times → Time off.
            let r = match rows.iter_mut().position(|r| r.id == "__leave") {
                Some(p) => &mut rows[p],
                None => {
                    rows.push(Row { id: "__leave".into(), label: "Time off".into(), board: String::new(), color: "#6AA8F8".into(), per_day: [0; 7], read_only: true });
                    rows.last_mut().unwrap()
                }
            };
            r.per_day[i] += e.duration_sec as i64;
            if let Some(n) = e.note.as_ref().filter(|n| !r.board.contains(n.as_str())) {
                r.board = if r.board.is_empty() { n.clone() } else { format!("{}, {n}", r.board) };
            }
            continue;
        }
        let Some(tid) = &e.task_id else { continue };
        let sec = e.sec(now);
        let r = match rows.iter_mut().position(|r| &r.id == tid) {
            Some(p) => &mut rows[p],
            None => {
                rows.push(Row {
                    id: tid.clone(),
                    label: e.task_title.clone().unwrap_or_default(),
                    board: e.board_name.as_ref().map(|n| label(n, &e.parent_name)).unwrap_or_default(),
                    color: e.color.clone().unwrap_or_default(),
                    per_day: [0; 7],
                    read_only: false,
                });
                rows.last_mut().unwrap()
            }
        };
        r.per_day[i] += sec;
        if e.billable { billable += sec; }
    }
    type Sheet = (String, String, Option<String>, Option<String>);
    let sheet: Option<Sheet> = sqlx::query_as(
        r#"select t.id, t.status, t."reviewNote", r.name from "Timesheet" t left join "User" r on r.id = t."reviewedById" where t."userId" = $1 and t."weekStart" = $2"#,
    ).bind(view_id).bind(local_midnight(wk)).fetch_optional(&state.db).await?;
    let p = period_start(wk);
    let ps: Vec<(String,)> = sqlx::query_as(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = any($2)"#)
        .bind(view_id).bind(vec![local_midnight(p), local_midnight(p + Duration::days(7))]).fetch_all(&state.db).await?;
    let mut statuses: Vec<String> = ps.into_iter().map(|r| r.0).collect();
    while statuses.len() < 2 { statuses.push("DRAFT".into()); }
    let period_status = combine_status(&statuses).to_string();
    let (last_rows,): (i64,) = sqlx::query_as(
        r#"select count(distinct "taskId") from "TimeEntry" where "userId" = $1 and "taskId" is not null and "startedAt" >= $2 and "startedAt" < $3"#,
    ).bind(view_id).bind(local_midnight(wk - Duration::days(7))).bind(local_midnight(wk)).fetch_one(&state.db).await?;
    let days: Vec<NaiveDate> = (0..7).map(|i| wk + Duration::days(i)).collect();
    let status = sheet.as_ref().map(|s| s.1.clone()).unwrap_or_else(|| "DRAFT".into());
    let w_locked = matches!(period_status.as_str(), "SUBMITTED" | "APPROVED") || matches!(status.as_str(), "SUBMITTED" | "APPROVED");
    let json = json!({
        "weekStart": ymd(wk),
        "label": week_range(wk, false),
        "days": days.iter().map(|d| ymd(*d)).collect::<Vec<_>>(),
        "dayLabels": days.iter().map(|d| d.format("%a %-d").to_string()).collect::<Vec<_>>(),
        "todayIdx": days.iter().position(|d| *d == today).map(|i| i as i64).unwrap_or(-1),
        "rows": rows.iter().map(|r| json!({ "taskId": r.id, "label": r.label, "board": r.board, "color": r.color, "perDay": r.per_day, "readOnly": r.read_only })).collect::<Vec<_>>(),
        "billableSec": billable,
        "lastWeekRows": last_rows,
        "locked": w_locked,
    });
    Ok(Week {
        json,
        status,
        period_status,
        sheet_id: sheet.as_ref().map(|s| s.0.clone()),
        review_note: sheet.as_ref().and_then(|s| s.2.clone()),
        reviewed_by: sheet.and_then(|s| s.3),
        entries,
    })
}

#[derive(Deserialize)]
pub struct SheetQuery {
    week: Option<String>,
    user: Option<String>,
    view: Option<String>,
}

pub async fn sheet(State(state): State<Shared>, me: Me, Query(q): Query<SheetQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    let now = util::now();
    let today = local_date(now);
    let manager = me.privileged();
    // A manager may only open the timesheets of people they review.
    let reviewable = if manager { reviewable_ids(&state, &me).await? } else { vec![] };
    let view_id = q.user.filter(|u| manager && reviewable.contains(u)).unwrap_or_else(|| me.id.clone());
    let is_mine = view_id == me.id;
    let (view_name,): (String,) = sqlx::query_as(r#"select name from "User" where id = $1"#).bind(&view_id).fetch_one(&state.db).await?;
    let wk = week_start(parse_day(q.week.as_deref()).unwrap_or(today));
    let p = period_start(wk);
    let p_end = p + Duration::days(13);
    let pay_date = p + Duration::days(18);
    let week_index = if wk >= p + Duration::days(7) { 2 } else { 1 };
    let period_view = q.view.as_deref() == Some("period");
    let rules: TimeRules = time_rules(&state.db).await;

    let ts = load_week(&state, &view_id, wk, today).await?;
    let other = if period_view {
        Some(load_week(&state, &view_id, if week_index == 1 { wk + Duration::days(7) } else { wk - Duration::days(7) }, today).await?)
    } else {
        None
    };
    let team: Vec<(String, String)> = if manager {
        let mut ids = reviewable.clone();
        ids.push(me.id.clone());
        sqlx::query_as(r#"select id, name from "User" where id = any($1) order by name"#).bind(&ids).fetch_all(&state.db).await?
    } else {
        vec![]
    };
    let tasks: Vec<(String, String, String, Option<String>, String)> = sqlx::query_as(&format!(
        r#"select t.id, t.title, b.name, p.name, b.color from "Task" t join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
           where t."archivedAt" is null and b."archivedAt" is null and {VISIBLE} order by t."updatedAt" desc limit 300"#
    )).bind(&me.id).bind(manager).fetch_all(&state.db).await?;

    // Pay period summary: both weeks, overtime over 40 h a week, billable.
    let period_entries = entries_between(&state, &view_id, local_midnight(p), local_midnight(p + Duration::days(14))).await?;
    type PSheet = (String, Option<NaiveDateTime>, Option<String>, Option<String>, Option<String>);
    let period_sheets: Vec<PSheet> = sqlx::query_as(
        r#"select t.status, t."reviewedAt", t."reviewedById", r.name, t."reviewNote" from "Timesheet" t left join "User" r on r.id = t."reviewedById"
           where t."userId" = $1 and t."weekStart" = any($2)"#,
    ).bind(&view_id).bind(vec![local_midnight(p), local_midnight(p + Duration::days(7))]).fetch_all(&state.db).await?;
    let closed = closed_at(&state, p).await?;
    let period_status = ts.period_status.clone();
    let period_locked = period_status == "APPROVED" || closed.is_some();
    let locked = period_locked || period_status == "SUBMITTED" || matches!(ts.status.as_str(), "SUBMITTED" | "APPROVED");
    let shown_status = if period_locked { "LOCKED".to_string() } else { period_status.clone() };
    let latest = |st: &str| period_sheets.iter().filter(|s| s.0 == st).max_by_key(|s| s.1).cloned();
    let sent_back = if period_status == "REJECTED" { latest("REJECTED") } else { None };
    let approved = latest("APPROVED");
    let p_end_at = local_midnight(p_end);
    let closed_on = closed.unwrap_or(if p_end_at < now { p_end_at } else { approved.as_ref().and_then(|a| a.1).unwrap_or(p_end_at) });
    let locked_title = match closed {
        Some(c) => format!("Locked · period closed {}", lf(c, "%-d %b")),
        None => format!("Locked · approved {}", lf(approved.as_ref().and_then(|a| a.1).unwrap_or(closed_on), "%-d %b")),
    };
    let owner_sheet = is_mine && me.role == "ADMIN";
    let paid = if local_midnight(pay_date) < now { "paid" } else { "pays" };
    let locked_line = format!(
        "{} · {paid} {} · read-only",
        if owner_sheet || approved.as_ref().is_some_and(|a| a.2.as_deref() == Some(view_id.as_str())) {
            "Recorded for payroll (owner)".to_string()
        } else {
            format!("Approved{}", approved.as_ref().and_then(|a| a.3.clone()).map(|n| format!(" by {n}")).unwrap_or_default())
        },
        pay_date.format("%-d %b")
    );
    let mut week_sec = [0i64; 2];
    let mut period_billable = 0i64;
    // Worked time only; time off is shown beside it and lowers capacity.
    let period_leave: i64 = period_entries.iter().filter(|e| e.source == "LEAVE").map(|e| e.sec(now)).sum();
    let capacity = crate::shared::period_capacity(p, rules.weekly_goal_h, period_leave);
    for e in period_entries.iter().filter(|e| e.source != "LEAVE") {
        let sec = e.sec(now);
        week_sec[if local_date(e.started_at) >= p + Duration::days(7) { 1 } else { 0 }] += sec;
        if e.billable { period_billable += sec; }
    }
    let period_sec = week_sec[0] + week_sec[1];
    let overtime: i64 = week_sec.iter().map(|w| (w - WEEK_TARGET_SEC).max(0)).sum();
    let submitted_line = if period_locked {
        format!("Locked {} · {paid} {}", lf(closed_on, "%-d %b"), pay_date.format("%-d %b"))
    } else if period_status == "DRAFT" {
        format!("Submitted together on {}", p_end.format("%a %-d %b"))
    } else if period_status == "REJECTED" {
        format!("Sent back{} · resubmit before payroll on {}", sent_back.as_ref().and_then(|s| s.1).map(|t| format!(" {}", lf(t, "%-d %b"))).unwrap_or_default(), pay_date.format("%-d %b"))
    } else {
        "Both weeks submitted for approval".to_string()
    };

    // Submit dialog: gaps and days under the daily target across the period, and days still to come.
    let day_target = (rules.weekly_goal_h / 5.0 * 3600.0) as i64;
    let (mut s_gaps, mut s_under, mut s_future, mut s_empty) = (vec![], vec![], None::<String>, 0i64);
    for i in 0..14 {
        let day = p + Duration::days(i);
        if day > today {
            s_future = Some(format!("{}{}", day.format("%a %-d %b"), if i < 13 { format!(" – {}", p_end.format("%a %-d %b")) } else { String::new() }));
            break;
        }
        let on_day: Vec<&EntryRow> = period_entries.iter().filter(|e| local_date(e.started_at) == day).collect();
        let spans: Vec<(NaiveDateTime, NaiveDateTime)> = on_day.iter().filter(|e| e.source != "LEAVE").map(|e| (e.started_at, e.ended_at.unwrap_or(now))).collect();
        for (f, t, sec) in gaps(&spans) {
            s_gaps.push(format!("{} – {} ({} min)", lf(f, "%a %-d %b %H:%M"), lf(t, "%H:%M"), (sec as f64 / 60.0).round()));
        }
        let sec: i64 = on_day.iter().map(|e| e.sec(now)).sum();
        if day < today && !weekend(day) && on_day.is_empty() { s_empty += 1; }
        if day < today && !weekend(day) && sec < day_target {
            s_under.push(format!("{} {}", day.format("%a %-d"), hm(sec)));
        }
    }

    // "Before you submit" on this week: gaps, empty workdays so far, long entries.
    let mut checks: Vec<Value> = vec![];
    if is_mine && !locked {
        for i in 0..7 {
            let d = wk + Duration::days(i);
            let spans: Vec<(NaiveDateTime, NaiveDateTime)> = ts.entries.iter().filter(|e| e.source != "LEAVE" && local_date(e.started_at) == d).map(|e| (e.started_at, e.ended_at.unwrap_or(now))).collect();
            for (f, t, _) in gaps(&spans) {
                checks.push(json!({ "icon": "clock", "text": format!("Gap · {} – {}", lf(f, "%a %H:%M"), lf(t, "%H:%M")), "href": format!("/timesheet?tab=track&day={}", ymd(d)) }));
            }
        }
        let empty: Vec<NaiveDate> = (0..7).map(|i| wk + Duration::days(i)).filter(|d| *d < today && !weekend(*d) && !ts.entries.iter().any(|e| local_date(e.started_at) == *d)).collect();
        if !empty.is_empty() {
            let names: Vec<String> = empty.iter().map(|d| d.format("%a %-d").to_string()).collect();
            // First in the list, so "Review" opens the first day with nothing logged.
            checks.insert(0, json!({ "icon": "calendar", "text": format!("{} {} no time", names.join(", "), if empty.len() == 1 { "has" } else { "have" }),
                "href": format!("/timesheet?tab=track&day={}", ymd(empty[0])), "label": format!("Open {}", empty[0].format("%a %-d")) }));
        }
        let long = ts.entries.iter().filter(|e| e.source != "LEAVE" && e.duration_sec as i64 > rules.flag_after_h * 3600).count();
        if long > 0 {
            checks.push(json!({ "icon": "zap", "text": format!("{long} {} over {} h", if long == 1 { "entry is" } else { "entries are" }, rules.flag_after_h) }));
        }
    }
    let in_this_week = today >= wk && today < wk + Duration::days(7);
    let review_link = checks.iter().find_map(|c| c["href"].as_str().map(str::to_string)).unwrap_or_else(|| format!("/timesheet?tab=track&day={}", ymd(if in_this_week { today } else { wk })));
    let review_label = checks.iter().find(|c| c["href"].is_string()).and_then(|c| c["label"].as_str().map(str::to_string));
    let mut list: Vec<&EntryRow> = ts.entries.iter().collect();
    list.reverse();
    let (week1, week2) = match &other {
        Some(o) if week_index == 1 => (ts.json.clone(), Some(o.json.clone())),
        Some(o) => (o.json.clone(), Some(ts.json.clone())),
        None => (ts.json.clone(), None),
    };

    Ok(Json(json!({
        "today": ymd(today),
        "weekStart": ymd(wk),
        "periodView": period_view,
        "weekLabel": format!("{} – {} · week {week_index} of 2", if wk.month() == (wk + Duration::days(6)).month() { wk.format("%-d").to_string() } else { wk.format("%-d %b").to_string() }, (wk + Duration::days(6)).format("%-d %b %Y")),
        "periodLabel": format!("{} – {} · pay period", p.format("%-d %b"), p_end.format("%-d %b %Y")),
        "prevWeek": ymd(wk - Duration::days(7)), "nextWeek": ymd(wk + Duration::days(7)),
        "prevPeriod": ymd(p - Duration::days(14)), "nextPeriod": ymd(p + Duration::days(14)),
        "thisWeek": ymd(week_start(today)),
        "viewUser": { "id": view_id, "name": view_name },
        "isMine": is_mine,
        "manager": manager,
        "team": team.iter().map(|t| json!({ "id": t.0, "name": t.1 })).collect::<Vec<_>>(),
        "period": { "start": ymd(p), "end": ymd(p_end), "weekIndex": week_index },
        "periodStatus": period_status,
        "shownStatus": shown_status,
        "sheet": { "id": ts.sheet_id, "status": ts.status, "reviewNote": ts.review_note, "reviewedBy": ts.reviewed_by },
        "week": ts.json,
        "weeks": if period_view { json!([week1, week2]) } else { json!([]) },
        "weekTitles": [format!("Week 1 · {}", week_range(p, false)), format!("Week 2 · {}", week_range(p + Duration::days(7), false))],
        "locked": locked,
        "periodLocked": period_locked,
        "lockedTitle": locked_title,
        "lockedLine": locked_line,
        "sentBack": sent_back.map(|s| json!({
            "title": format!("Sent back{}{}", s.3.map(|n| format!(" by {n}")).unwrap_or_default(), s.1.map(|t| format!(" · {}", lf(t, "%-d %b, %H:%M"))).unwrap_or_default()),
            "note": s.4,
            "line": format!("{} before payroll on {}", if is_mine { "Fix it and resubmit" } else { "Waiting for a resubmit" }, pay_date.format("%-d %b")),
        })),
        "summary": {
            "title": format!("Pay period {} – {}", p.format("%-d %b"), p_end.format("%-d %b")),
            "line": submitted_line,
            "cells": [
                [format!("Week 1 · {}", week_range(p, true)), hm(week_sec[0])],
                [format!("Week 2 · {}", week_range(p + Duration::days(7), true)), hm(week_sec[1])],
                ["Total".to_string(), crate::shared::period_line(period_sec, capacity, period_leave, rules.weekly_goal_h)],
                ["Overtime".to_string(), hm(overtime)],
                ["Billable".to_string(), format!("{} · non-billable {}", hm(period_billable), hm(period_sec - period_billable))],
            ],
        },
        "submit": {
            "label": format!("{} – {}", p.format("%-d %b"), p_end.format("%-d %b")), "closes": p_end.format("%a %-d %b").to_string(),
            "week1Sec": week_sec[0], "week2Sec": week_sec[1], "capacitySec": capacity, "leaveSec": period_leave, "billableSec": period_billable,
            "gaps": s_gaps, "under": s_under, "future": s_future, "emptyDays": s_empty,
            "disabled": period_sec == 0 && period_status == "DRAFT",
            "selfApprove": me.role == "ADMIN",
        },
        "checks": checks,
        "reviewLink": review_link, "reviewLabel": review_label,
        "canReopen": manager && (!is_mine || me.role == "ADMIN") && ts.sheet_id.is_some() && ts.status != "DRAFT",
        "csv": format!("/api/timesheet/export?period={}{}", ymd(p), if is_mine { String::new() } else { format!("&user={view_id}") }),
        "entries": list.iter().map(|e| json!({
            "id": e.id, "when": lf(e.started_at, "%a %-d, %H:%M"), "title": e.task_title, "note": e.note, "source": e.source,
            "billable": e.billable, "running": e.ended_at.is_none(), "sec": e.duration_sec,
            "editable": is_mine && !locked && e.ended_at.is_some() && e.source != "LEAVE",
        })).collect::<Vec<_>>(),
        "tasks": tasks.iter().map(|t| json!({ "id": t.0, "title": t.1, "board": label(&t.2, &t.3), "color": t.4 })).collect::<Vec<_>>(),
        "defaultDate": ymd(if in_this_week { today } else { wk }),
        "requireNote": rules.require_note,
    })))
}

// ───────────── Actions (src/lib/actions/time.ts) ─────────────

async fn assert_required(state: &Shared, rules: &TimeRules, task_id: &str, note: Option<&str>) -> Result<(), ApiError> {
    if rules.require_note && note.map(str::trim).unwrap_or("").is_empty() {
        return Err(ApiError::bad("Add a description — your workspace requires one on every entry."));
    }
    if rules.require_tags {
        let l: Option<(Option<String>,)> = sqlx::query_as(r#"select labels from "Task" where id = $1"#).bind(task_id).fetch_optional(&state.db).await?;
        if l.and_then(|l| l.0).map(|s| s.trim().is_empty()).unwrap_or(true) {
            return Err(ApiError::bad("This task has no tags — your workspace requires tagged tasks. Add a label on the board first."));
        }
    }
    Ok(())
}

/// Where a typed duration goes on a day: after that day's last entry, or 09:00 on an empty day, so typed
/// entries sit one after another instead of all on top of each other. Kept inside the day.
async fn typed_start(state: &Shared, user: &str, day: NaiveDate, sec: i64, skip: &[String]) -> Result<NaiveDateTime, ApiError> {
    let (from, to) = (local_midnight(day), local_midnight(day + Duration::days(1)));
    let last: Option<NaiveDateTime> = sqlx::query_scalar(
        r#"select max(coalesce("endedAt", "startedAt")) from "TimeEntry" where "userId" = $1 and "startedAt" >= $2 and "startedAt" < $3 and source <> 'LEAVE' and not (id = any($4))"#,
    ).bind(user).bind(from).bind(to).bind(skip).fetch_one(&state.db).await?;
    let start = last.unwrap_or(from + Duration::hours(9)).max(from);
    Ok(if start + Duration::seconds(sec) > to { (to - Duration::seconds(sec)).max(from) } else { start })
}

/// addManualEntry: a typed duration on a day (after the day's last entry), rounded per Settings → Time tracking.
pub async fn add_manual(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    let v = body(&b);
    let task_id = v["taskId"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| ApiError::bad("Choose a task"))?;
    let hours = v["hours"].as_f64().unwrap_or(0.0);
    if hours < 0.05 { return Err(ApiError::bad("Enter hours")); }
    if hours > 24.0 { return Err(ApiError::bad("Invalid input")); }
    let note = v["note"].as_str().map(str::trim).filter(|s| !s.is_empty());
    if note.is_some_and(|n| n.chars().count() > 500) { return Err(ApiError::bad("Invalid input")); }
    let day = parse_day(v["date"].as_str()).ok_or_else(|| ApiError::bad("Invalid date"))?;
    assert_week_editable(&state.db, &me.id, local_midnight(day), Some(&me.role)).await?;
    assert_task_view(&state, &me, task_id).await?;
    let rules = time_rules(&state.db).await;
    assert_required(&state, &rules, task_id, note).await?;
    let sec = round_seconds((hours * 3600.0).round() as i64, &rules);
    let started = typed_start(&state, &me.id, day, sec, &[]).await?;
    sqlx::query(r#"insert into "TimeEntry" (id, "userId", "taskId", "startedAt", "endedAt", "durationSec", note, source, billable) values ($1, $2, $3, $4, $5, $6, $7, 'MANUAL', $8)"#)
        .bind(util::new_id()).bind(&me.id).bind(task_id).bind(started).bind(started + Duration::seconds(sec)).bind(sec as i32).bind(note).bind(rules.billable_default)
        .execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn own_entry(state: &Shared, me: &Me, id: &str) -> Result<(NaiveDateTime, String), ApiError> {
    let e: Option<(String, NaiveDateTime, String)> = sqlx::query_as(r#"select "userId", "startedAt", source from "TimeEntry" where id = $1"#).bind(id).fetch_optional(&state.db).await?;
    match e {
        Some((u, at, src)) if u == me.id => Ok((at, src)),
        _ => Err(ApiError::bad("Not found")),
    }
}

/// deleteEntry
pub async fn delete_entry(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let (at, src) = own_entry(&state, &me, &id).await?;
    if src == "LEAVE" { return Err(ApiError::bad("This entry comes from approved time off — cancel it in Timesheet → Time off")); }
    assert_week_editable(&state.db, &me.id, at, Some(&me.role)).await?;
    sqlx::query(r#"delete from "TimeEntry" where id = $1"#).bind(&id).execute(&state.db).await?;
    Ok(Json(json!({ "ok": "Entry deleted" })))
}

/// toggleBillable
pub async fn set_billable(State(state): State<Shared>, me: Me, Path(id): Path<String>, b: Bytes) -> ApiResult<Value> {
    let billable = body(&b)["billable"].as_bool().ok_or_else(|| ApiError::bad("Invalid input"))?;
    let (at, src) = own_entry(&state, &me, &id).await?;
    if src == "LEAVE" { return Err(ApiError::bad("Time off is never billable")); }
    assert_week_editable(&state.db, &me.id, at, Some(&me.role)).await?;
    sqlx::query(r#"update "TimeEntry" set billable = $2 where id = $1"#).bind(&id).bind(billable).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

/// setDayTotal: a grid cell. Timer entries stay; one MANUAL entry absorbs the difference.
pub async fn day_total(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    let v = body(&b);
    let task_id = v["taskId"].as_str().unwrap_or("");
    let seconds = v["seconds"].as_i64().unwrap_or(-1);
    let day = parse_day(v["date"].as_str());
    let Some(day) = day.filter(|_| (0..=24 * 3600).contains(&seconds)) else { return Err(ApiError::bad("Enter between 0 and 24 hours")) };
    let t: Option<(String,)> = sqlx::query_as(r#"select "boardId" from "Task" where id = $1"#).bind(task_id).fetch_optional(&state.db).await?;
    let (board_id,) = t.ok_or_else(|| ApiError::bad("Task not found"))?;
    let board = load_board(&state, &board_id).await?.ok_or_else(|| ApiError::bad("Board not found"))?;
    if access(&state, &me, &board).await? == Access::None { return Err(ApiError::bad("Board not found")); }
    assert_week_editable(&state.db, &me.id, local_midnight(day), Some(&me.role)).await?;
    type E = (String, Option<NaiveDateTime>, i32, String, Option<String>, bool);
    let entries: Vec<E> = sqlx::query_as(
        r#"select id, "endedAt", "durationSec", source, note, billable from "TimeEntry" where "userId" = $1 and "taskId" = $2 and "startedAt" >= $3 and "startedAt" < $4 order by "startedAt""#,
    ).bind(&me.id).bind(task_id).bind(local_midnight(day)).bind(local_midnight(day + Duration::days(1))).fetch_all(&state.db).await?;
    if entries.iter().any(|e| e.1.is_none()) { return Err(ApiError::bad("Stop the running timer on this task first")); }
    let timer: i64 = entries.iter().filter(|e| e.3 == "TIMER").map(|e| e.2 as i64).sum();
    if seconds < timer {
        return Err(ApiError::bad(format!("Timer entries already add up to {}h {}m that day. Delete them in the list below to go lower.", timer / 3600, ((timer % 3600) as f64 / 60.0).round())));
    }
    let manual: Vec<&E> = entries.iter().filter(|e| e.3 == "MANUAL").collect();
    let manual_ids: Vec<String> = manual.iter().map(|e| e.0.clone()).collect();
    let extra = seconds - timer;
    let started = typed_start(&state, &me.id, day, extra.max(0), &manual_ids).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query(r#"delete from "TimeEntry" where id = any($1)"#).bind(&manual_ids).execute(&mut *tx).await?;
    if extra > 0 {
        sqlx::query(r#"insert into "TimeEntry" (id, "userId", "taskId", "startedAt", "endedAt", "durationSec", note, source, billable) values ($1, $2, $3, $4, $5, $6, $7, 'MANUAL', $8)"#)
            .bind(util::new_id()).bind(&me.id).bind(task_id).bind(started).bind(started + Duration::seconds(extra)).bind(extra as i32)
            .bind(manual.first().and_then(|e| e.4.clone())).bind(manual.first().map(|e| e.5).unwrap_or(true))
            .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// copyLastWeek: tasks I logged time on the week before, as empty rows.
pub async fn copy_last_week(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    let day = parse_day(body(&b)["week"].as_str()).ok_or_else(|| ApiError::bad("Invalid week"))?;
    let wk = week_start(day);
    let rows: Vec<(String,)> = sqlx::query_as(
        r#"select distinct "taskId" from "TimeEntry" where "userId" = $1 and "taskId" is not null and "startedAt" >= $2 and "startedAt" < $3"#,
    ).bind(&me.id).bind(local_midnight(wk - Duration::days(7))).bind(local_midnight(wk)).fetch_all(&state.db).await?;
    Ok(Json(json!({ "taskIds": rows.into_iter().map(|r| r.0).collect::<Vec<_>>() })))
}

/// submitPeriod: both weeks of the pay period (approved weeks stay approved). Owners' time is approved straight away.
pub async fn submit(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    let day = parse_day(body(&b)["period"].as_str()).ok_or_else(|| ApiError::bad("Invalid period"))?;
    let p = period_start(day);
    let today = local_date(util::now());
    if p > period_start(today) { return Err(ApiError::bad("You can't submit a future pay period")); }
    if closed_at(&state, p).await?.is_some() { return Err(ApiError::bad("This pay period is closed for payroll")); }
    let (from, to) = (local_midnight(p), local_midnight(p + Duration::days(14)));
    let rules = time_rules(&state.db).await;
    if rules.require_note {
        let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "TimeEntry" where "userId" = $1 and "startedAt" >= $2 and "startedAt" < $3 and source <> 'LEAVE' and coalesce(note, '') = ''"#)
            .bind(&me.id).bind(from).bind(to).fetch_one(&state.db).await?;
        if n > 0 {
            return Err(ApiError::bad(format!("{} a description before you submit (Settings → Time tracking).", if n == 1 { "1 entry needs".to_string() } else { format!("{n} entries need") })));
        }
    }
    if rules.require_tags {
        let (n,): (i64,) = sqlx::query_as(
            r#"select count(*) from "TimeEntry" e join "Task" t on t.id = e."taskId" where e."userId" = $1 and e."startedAt" >= $2 and e."startedAt" < $3 and e.source <> 'LEAVE' and coalesce(t.labels, '') = ''"#,
        ).bind(&me.id).bind(from).bind(to).fetch_one(&state.db).await?;
        if n > 0 {
            return Err(ApiError::bad(format!("{} on a task without tags (Settings → Time tracking).", if n == 1 { "1 entry is".to_string() } else { format!("{n} entries are") })));
        }
    }
    let now = util::now();
    let self_approve = me.role == "ADMIN";
    let mut changed = 0;
    for w in [p, p + Duration::days(7)] {
        let ws = local_midnight(w);
        let existing: Option<(String,)> = sqlx::query_as(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = $2"#).bind(&me.id).bind(ws).fetch_optional(&state.db).await?;
        match existing.as_ref().map(|e| e.0.as_str()) {
            Some("APPROVED") => continue,
            Some("SUBMITTED") if !self_approve => continue,
            _ => {}
        }
        changed += 1;
        let status = if self_approve { "APPROVED" } else { "SUBMITTED" };
        let (rev_at, rev_by) = if self_approve { (Some(now), Some(me.id.clone())) } else { (None, None) };
        sqlx::query(
            r#"insert into "Timesheet" (id, "userId", "weekStart", status, "submittedAt", "reviewedAt", "reviewedById") values ($1, $2, $3, $4, $5, $6, $7)
               on conflict ("userId", "weekStart") do update set status = $4, "submittedAt" = $5, "reviewedAt" = $6, "reviewedById" = $7, "reviewNote" = null"#,
        ).bind(util::new_id()).bind(&me.id).bind(ws).bind(status).bind(now).bind(rev_at).bind(&rev_by).execute(&state.db).await?;
    }
    let (start, end) = (ymd(p), ymd(p + Duration::days(13)));
    if changed == 0 {
        return Ok(Json(json!({ "ok": if self_approve { "Already approved." } else { "Already submitted." } })));
    }
    if self_approve {
        audit(&state.db, "TIMESHEET_SELF_APPROVED", "APPROVALS", Some((&me.id, &me.name)), Some((&me.id, &me.name)), Some(&format!("pay period {start} – {end}"))).await;
        return Ok(Json(json!({ "ok": "Pay period approved — owners don’t need approval." })));
    }
    let to_ids = reviewers_for(&state, &me.id).await?;
    notify(&state.db, &to_ids, Notify {
        kind: "TIMESHEET_SUBMITTED",
        title: format!("{} submitted a timesheet", me.name),
        body: Some(format!("Pay period {start} – {end}")),
        href: format!("/timesheet?tab=approvals&period={start}"),
        actor_name: Some(me.name.clone()),
    }, Some(&me.id)).await?;
    Ok(Json(json!({ "ok": "Timesheet submitted for approval." })))
}

/// reopenTimesheet: a manager (or an owner, for their own week) sets a week back to draft.
pub async fn reopen(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    if !me.privileged() { return Err(ApiError::bad("Only managers can reopen timesheets")); }
    let s: Option<(String, NaiveDateTime)> = sqlx::query_as(r#"select "userId", "weekStart" from "Timesheet" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let (owner, ws) = s.ok_or_else(|| ApiError::bad("Not found"))?;
    if !can_review(&state, &me, &owner).await? { return Err(ApiError::bad("Only this person's manager or an owner can reopen their timesheet")); }
    if closed_at(&state, period_start(local_date(ws))).await?.is_some() { return Err(ApiError::bad("This pay period is closed for payroll")); }
    sqlx::query(r#"update "Timesheet" set status = 'DRAFT', "reviewNote" = 'Reopened for edits', "reviewedById" = $2, "reviewedAt" = $3 where id = $1"#)
        .bind(&id).bind(&me.id).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": "Week reopened for edits" })))
}

// ───────────── CSV export (/api/timesheet/export) ─────────────

#[derive(Deserialize)]
pub struct ExportQuery {
    period: Option<String>,
    from: Option<String>,
    to: Option<String>,
    user: Option<String>,
    scope: Option<String>,
}

fn cell(v: &str) -> String {
    // Escape quotes and neutralise spreadsheet formula injection.
    let safe = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{v}") } else { v.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

pub async fn export(State(state): State<Shared>, me: Me, Query(q): Query<ExportQuery>) -> Result<Response, ApiError> {
    let now = util::now();
    let (from, to) = match parse_day(q.period.as_deref()) {
        Some(d) => { let p = period_start(d); (local_midnight(p), local_midnight(p + Duration::days(14))) }
        None => (
            parse_day(q.from.as_deref()).map(local_midnight).unwrap_or(now - Duration::days(30)),
            parse_day(q.to.as_deref()).map(local_midnight).unwrap_or(now) + Duration::days(1),
        ),
    };
    if (to - from).num_days() > 400 { return Err(ApiError::bad("Export at most one year at a time")); }
    // "All" = everyone for owners; a manager's own team only (never other teams).
    let ids: Vec<String> = if q.scope.as_deref() == Some("all") && me.privileged() {
        if me.role == "ADMIN" {
            sqlx::query_as::<_, (String,)>(r#"select id from "User""#).fetch_all(&state.db).await?.into_iter().map(|r| r.0).collect()
        } else {
            crate::team::scope_user_ids(&state, &me).await?
        }
    } else {
        vec![match q.user.filter(|u| *u != me.id) {
            Some(u) if me.privileged() && can_review(&state, &me, &u).await? => u,
            _ => me.id.clone(),
        }]
    };
    type R = (NaiveDateTime, Option<NaiveDateTime>, i32, bool, String, Option<String>, String, String, Option<String>, Option<String>);
    let rows: Vec<R> = sqlx::query_as(
        r#"select e."startedAt", e."endedAt", e."durationSec", e.billable, e.source, e.note, u.name, u.email, t.title, b.name
           from "TimeEntry" e join "User" u on u.id = e."userId" left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId"
           where e."userId" = any($1) and e."startedAt" >= $2 and e."startedAt" < $3 and e."endedAt" is not null order by e."userId", e."startedAt""#,
    ).bind(&ids).bind(from).bind(to).fetch_all(&state.db).await?;
    // Dates and times in the workspace's local time, the same days every screen shows.
    let mut lines = vec![["Date", "Employee", "Email", "Board", "Task", "Start", "End", "Duration", "Hours", "Billable", "Source", "Note"].map(cell).join(",")];
    for r in rows {
        let cells = [
            local_date(r.0).format("%Y-%m-%d").to_string(), r.6, r.7, r.9.unwrap_or_default(), r.8.unwrap_or_default(),
            lf(r.0, "%H:%M"), r.1.map(|e| lf(e, "%H:%M")).unwrap_or_default(), format!("{}:{:02}", r.2 / 3600, (r.2 % 3600) / 60), format!("{:.2}", r.2 as f64 / 3600.0),
            if r.3 { "yes".into() } else { "no".into() }, r.4, r.5.unwrap_or_default(),
        ];
        lines.push(cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
    }
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"timesheet-{}.csv\"", local_date(from).format("%Y-%m-%d"))),
        ],
        lines.join("\r\n"),
    )
        .into_response())
}
