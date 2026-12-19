//! Times → Time off (src/components/timesheet/TimeOffTab.tsx, TimeOffClient.tsx, getTimeOffView and the approval
//! rules in src/lib/timeoff.ts, requestTimeOff / reviewTimeOff / cancelTimeOff in src/lib/actions/timeoff.ts).
//! Who approves: a member → their own manager or any owner; a manager → any owner; an owner → any other owner
//! (a sole owner's leave is booked straight away). One approval decides. Approved paid leave pre-fills the timesheet.
//! Not ported: the per-person rate limits on these actions.
use crate::leave::{bank_holiday, is_weekend, is_working_day, leave_label, LeaveRow, BANK_HOLIDAYS, LEAVE_DAY_SEC, LEAVE_SELECT};
use crate::shared::{audit, local_date, local_midnight, notify, period_start, Notify};
use crate::team::scope_user_ids;
use crate::times::require_module;
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::{Path, Query, State}, Json};
use chrono::{Datelike, Duration, NaiveDate};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const ALLOWANCE: f64 = 25.0;
const HREF: &str = "/timesheet?tab=timeoff";
const HOLIDAY_CALENDAR: &str = "UK (England) calendar";

fn leave_short(kind: &str) -> &'static str { match kind { "SICK" => "Sick", "UNPAID" => "Unpaid", _ => "Annual" } }
fn first(n: &str) -> &str { n.split_whitespace().next().unwrap_or(n) }
/// fmtDays: "1 day", "3 days", "2.5 days".
pub(crate) fn fmt_days(n: f64) -> String {
    let v = if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n:.1}") };
    format!("{v} {}", if n == 1.0 { "day" } else { "days" })
}
/// rangeLabel: "3 Dec", "29 – 31 Dec", "28 Dec – 4 Jan".
pub(crate) fn range_label(s: NaiveDate, e: NaiveDate) -> String {
    if s == e { return s.format("%-d %b").to_string(); }
    if s.month() == e.month() && s.year() == e.year() { format!("{} – {}", s.day(), e.format("%-d %b")) } else { format!("{} – {}", s.format("%-d %b"), e.format("%-d %b")) }
}
fn join_names(n: &[String]) -> String {
    match n.len() {
        0 | 1 => n.join(""),
        2 | 3 => format!("{} and {}", n[..n.len() - 1].join(", "), n[n.len() - 1]),
        _ => format!("{} and {} others", n[..2].join(", "), n.len() - 2),
    }
}

/// A leave span in local calendar days (leaveFraction / leaveDays / leaveDaysList).
#[derive(Clone, Copy)]
pub(crate) struct Span { pub start: NaiveDate, pub end: NaiveDate, pub start_half: bool, pub end_half: bool }
impl Span {
    pub fn of(r: &LeaveRow) -> Self { Span { start: r.start(), end: r.end(), start_half: r.start_half, end_half: r.end_half } }
    pub fn fraction(&self, d: NaiveDate) -> f64 {
        if d < self.start || d > self.end || !is_working_day(d) { return 0.0; }
        if self.start == self.end { return if self.start_half || self.end_half { 0.5 } else { 1.0 }; }
        if (d == self.start && self.start_half) || (d == self.end && self.end_half) { return 0.5; }
        1.0
    }
    pub fn days_in(&self, from: Option<NaiveDate>, to: Option<NaiveDate>) -> f64 {
        let (mut d, end) = (from.map_or(self.start, |f| f.max(self.start)), to.map_or(self.end, |t| t.min(self.end)));
        let mut n = 0.0;
        while d <= end { n += self.fraction(d); d += Duration::days(1); }
        n
    }
    pub fn day_list(&self) -> Vec<(NaiveDate, f64)> {
        let mut out = vec![];
        let mut d = self.start;
        while d <= self.end { let f = self.fraction(d); if f > 0.0 { out.push((d, f)); } d += Duration::days(1); }
        out
    }
}
fn year_bounds(y: i32) -> (NaiveDate, NaiveDate) { (NaiveDate::from_ymd_opt(y, 1, 1).unwrap(), NaiveDate::from_ymd_opt(y, 12, 31).unwrap()) }

async fn rows_where(state: &Shared, cond: &str, ids: &[String]) -> Result<Vec<LeaveRow>, ApiError> {
    Ok(sqlx::query_as::<_, LeaveRow>(&format!(r#"{LEAVE_SELECT} where "userId" = any($1) and {cond} order by "startDate""#)).bind(ids).fetch_all(&state.db).await?)
}
/// Approved annual leave days per person inside a calendar year.
async fn annual_used(state: &Shared, ids: &[String], year: i32) -> Result<HashMap<String, f64>, ApiError> {
    let (ys, ye) = year_bounds(year);
    let rows = sqlx::query_as::<_, LeaveRow>(&format!(r#"{LEAVE_SELECT} where "userId" = any($1) and type = 'ANNUAL' and status = 'APPROVED' and "startDate" <= $2 and "endDate" >= $3"#))
        .bind(ids).bind(local_midnight(ye)).bind(local_midnight(ys)).fetch_all(&state.db).await?;
    let mut out = HashMap::new();
    for r in rows { *out.entry(r.user_id.clone()).or_insert(0.0) += Span::of(&r).days_in(Some(ys), Some(ye)); }
    Ok(out)
}
async fn annual_left(state: &Shared, user: &str, year: i32) -> Result<f64, ApiError> {
    Ok(ALLOWANCE - annual_used(state, &[user.to_string()], year).await?.get(user).copied().unwrap_or(0.0))
}
async fn sole_admin(state: &Shared, id: &str) -> Result<bool, ApiError> {
    let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "User" where role = 'ADMIN' and active and id <> $1"#).bind(id).fetch_one(&state.db).await?;
    Ok(n == 0)
}

/// calendarUserIds: owner → everyone; manager → self + reports; member → self, teammates and their manager.
async fn calendar_ids(state: &Shared, me: &Me) -> Result<Vec<String>, ApiError> {
    if me.role != "MEMBER" { return scope_user_ids(state, me).await; }
    let mgr: Option<(Option<String>,)> = sqlx::query_as(r#"select "managerId" from "User" where id = $1"#).bind(&me.id).fetch_optional(&state.db).await?;
    let Some(m) = mgr.and_then(|r| r.0) else { return Ok(vec![me.id.clone()]) };
    let peers: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where active and ("managerId" = $1 or id = $1) order by name"#).bind(&m).fetch_all(&state.db).await?;
    let mut out = vec![me.id.clone()];
    for (p,) in peers { if !out.contains(&p) { out.push(p); } }
    Ok(out)
}
/// timeOffReviewableIds: whose requests I may approve.
async fn reviewable_ids(state: &Shared, me: &Me) -> Result<Vec<String>, ApiError> {
    if me.role == "ADMIN" {
        let sole = sole_admin(state, &me.id).await?;
        let rows: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where role <> 'CLIENT' and ($2 or id <> $1)"#).bind(&me.id).bind(sole).fetch_all(&state.db).await?;
        return Ok(rows.into_iter().map(|r| r.0).collect());
    }
    if me.role != "MANAGER" { return Ok(vec![]); }
    let rows: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where "managerId" = $1 and id <> $1 and role not in ('ADMIN', 'MANAGER', 'CLIENT')"#).bind(&me.id).fetch_all(&state.db).await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}
async fn can_review(state: &Shared, me: &Me, owner: &str) -> Result<bool, ApiError> {
    if me.role == "ADMIN" { return Ok(owner != me.id || sole_admin(state, &me.id).await?); }
    if me.role != "MANAGER" || owner == me.id { return Ok(false); }
    let o: Option<(Option<String>, String)> = sqlx::query_as(r#"select "managerId", role from "User" where id = $1"#).bind(owner).fetch_optional(&state.db).await?;
    Ok(o.is_some_and(|(m, role)| m.as_deref() == Some(me.id.as_str()) && !["ADMIN", "MANAGER", "CLIENT"].contains(&role.as_str())))
}
/// timeOffReviewersFor: everyone asked to approve this person's time off.
async fn reviewers_for(state: &Shared, user: &str) -> Result<Vec<String>, ApiError> {
    let admins: Vec<String> = sqlx::query_as::<_, (String,)>(r#"select id from "User" where role = 'ADMIN' and active and id <> $1"#).bind(user).fetch_all(&state.db).await?.into_iter().map(|r| r.0).collect();
    let u: Option<(String, Option<String>, Option<bool>, Option<String>)> = sqlx::query_as(
        r#"select u.role, u."managerId", m.active, m.role from "User" u left join "User" m on m.id = u."managerId" where u.id = $1"#,
    ).bind(user).fetch_optional(&state.db).await?;
    let Some((role, mgr, mgr_active, mgr_role)) = u else { return Ok(admins) };
    if role == "ADMIN" && admins.is_empty() { return Ok(vec![user.to_string()]); }
    let mut out = vec![];
    if role != "ADMIN" && role != "MANAGER" && mgr_active == Some(true) && mgr_role.as_deref() == Some("MANAGER") { if let Some(m) = mgr { out.push(m); } }
    for a in admins { if !out.contains(&a) { out.push(a); } }
    Ok(out)
}
fn opt(ids: Vec<String>) -> Vec<Option<String>> { ids.into_iter().map(Some).collect() }

#[derive(Deserialize)]
pub struct ViewQuery { month: Option<String> }

pub async fn view(State(state): State<Shared>, me: Me, Query(q): Query<ViewQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    let today = local_date(util::now());
    let month = q.month.as_deref().filter(|s| s.len() == 7).and_then(|s| NaiveDate::parse_from_str(&format!("{s}-01"), "%Y-%m-%d").ok())
        .filter(|d| (2000..=2100).contains(&d.year())).unwrap_or_else(|| today.with_day(1).unwrap());
    let next_month = if month.month() == 12 { NaiveDate::from_ymd_opt(month.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(month.year(), month.month() + 1, 1) }.unwrap();
    let prev_month = if month.month() == 1 { NaiveDate::from_ymd_opt(month.year() - 1, 12, 1) } else { NaiveDate::from_ymd_opt(month.year(), month.month() - 1, 1) }.unwrap();
    let month_end = next_month - Duration::days(1);
    let n_days = month_end.day();
    let year = today.year();
    let admin = me.role == "ADMIN";
    let manager = me.privileged();

    let cal_ids = calendar_ids(&state, &me).await?;
    let reviewable = if manager { reviewable_ids(&state, &me).await? } else { vec![] };
    let can_see: HashSet<&str> = std::iter::once(me.id.as_str()).chain(reviewable.iter().map(String::as_str)).collect();
    let mut to_review = if manager { rows_where(&state, "status = 'PENDING'", &reviewable).await? } else { vec![] };
    to_review.truncate(50);
    let from = to_review.iter().map(|r| r.start()).fold(month, NaiveDate::min);
    let to = to_review.iter().map(|r| r.end()).fold(month_end, NaiveDate::max);
    let mut people_ids = cal_ids.clone();
    for r in &to_review { if !people_ids.contains(&r.user_id) { people_ids.push(r.user_id.clone()); } }
    let names: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "User" where id = any($1)"#).bind(&people_ids).fetch_all(&state.db).await?.into_iter().collect();
    let leave = sqlx::query_as::<_, LeaveRow>(&format!(r#"{LEAVE_SELECT} where "userId" = any($1) and status in ('PENDING', 'APPROVED') and "startDate" <= $2 and "endDate" >= $3 order by "startDate""#))
        .bind(&people_ids).bind(local_midnight(to)).bind(local_midnight(from)).fetch_all(&state.db).await?;
    let (ys, ye) = year_bounds(year);
    let me_ids = [me.id.clone()];
    let mine_year = sqlx::query_as::<_, LeaveRow>(&format!(r#"{LEAVE_SELECT} where "userId" = any($1) and status = 'APPROVED' and "startDate" <= $2 and "endDate" >= $3"#))
        .bind(&me_ids[..]).bind(local_midnight(ye)).bind(local_midnight(ys)).fetch_all(&state.db).await?;
    type Open = (String, String, chrono::NaiveDateTime, chrono::NaiveDateTime, f64, String, Option<String>);
    let mine_open: Vec<Open> = sqlx::query_as(
        r#"select id, type, "startDate", "endDate", days, status, "reviewNote" from "TimeOff" where "userId" = $1
           and (status = 'PENDING' or (status = 'APPROVED' and "endDate" >= $2) or (status = 'DECLINED' and "reviewedAt" >= $3)) order by "startDate" limit 20"#,
    ).bind(&me.id).bind(local_midnight(today)).bind(local_midnight(today - Duration::days(14))).fetch_all(&state.db).await?;

    // ── Team calendar ──
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| "Unknown".into());
    let mut cal_people: Vec<&String> = cal_ids.iter().filter(|id| names.contains_key(*id)).collect();
    cal_people.sort_by(|a, b| match (**a == me.id, **b == me.id) { (true, false) => std::cmp::Ordering::Greater, (false, true) => std::cmp::Ordering::Less, _ => name(a).cmp(&name(b)) });
    let clip_from = |d: NaiveDate| if d < month { 1 } else { d.day() };
    let clip_to = |d: NaiveDate| if d > month_end { n_days } else { d.day() };
    let mut has_unpaid = false;
    let mut has_off = false;
    let rows: Vec<Value> = cal_people.iter().map(|p| {
        let detailed = can_see.contains(p.as_str());
        let pname = name(p);
        let bars: Vec<Value> = leave.iter().filter(|l| &&l.user_id == p && l.start() <= month_end && l.end() >= month && (detailed || l.status == "APPROVED")).map(|l| {
            let kind = if !detailed { "OFF".to_string() } else if l.status == "PENDING" { "PENDING".into() } else { l.kind.clone() };
            if kind == "UNPAID" { has_unpaid = true; }
            if kind == "OFF" { has_off = true; }
            let label = match kind.as_str() { "OFF" => "Off", "PENDING" => "Pending", k => leave_short(k) };
            let span = format!("{}{}", range_label(l.start(), l.end()), if l.start_half || l.end_half { " (half day)" } else { "" });
            json!({ "id": l.id, "from": clip_from(l.start()), "to": clip_to(l.end()), "kind": kind, "label": label,
                    "title": format!("{pname} · {}{} · {span}", if detailed { leave_label(&l.kind) } else { "Away" }, if l.status == "PENDING" { " (pending)" } else { "" }) })
        }).collect();
        json!({ "userId": p, "name": pname, "bars": bars })
    }).collect();
    let days: Vec<Value> = (1..=n_days).map(|i| {
        let d = month.with_day(i).unwrap();
        json!({ "day": i, "weekend": is_weekend(d), "holiday": bank_holiday(d), "today": d == today })
    }).collect();
    let holidays: Vec<u32> = (1..=n_days).filter(|i| bank_holiday(month.with_day(*i).unwrap()).is_some()).collect();
    let holiday_note = if holidays.is_empty() { String::new() } else {
        let list = if holidays.len() > 1 { format!("{} & {}", holidays[..holidays.len() - 1].iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", "), holidays[holidays.len() - 1]) } else { holidays[0].to_string() };
        format!("{list} {} · bank {}", month.format("%b"), if holidays.len() > 1 { "holidays" } else { "holiday" })
    };

    // Lowest weekly capacity this month (approved leave only).
    let approved_cal: Vec<Span> = leave.iter().filter(|l| l.status == "APPROVED" && cal_ids.contains(&l.user_id)).map(Span::of).collect();
    let mut low: Option<(i64, NaiveDate)> = None;
    let mut w = month - Duration::days(month.weekday().num_days_from_monday() as i64);
    while w <= month_end {
        let (mut slots, mut off) = (0.0, 0.0);
        for i in 0..5 {
            let d = w + Duration::days(i);
            if d < month || d > month_end || !is_working_day(d) { continue; }
            slots += cal_people.len() as f64;
            for l in &approved_cal { off += l.fraction(d); }
        }
        if slots > 0.0 {
            let pct = (((slots - off) / slots) * 100.0).round() as i64;
            if pct < 100 && low.is_none_or(|(p, _)| pct < p) { low = Some((pct, w.max(month))); }
        }
        w += Duration::days(7);
    }

    // ── Requests to approve ──
    let mut used_by_year: HashMap<i32, HashMap<String, f64>> = HashMap::new();
    let review_owners: Vec<String> = to_review.iter().map(|r| r.user_id.clone()).collect();
    for y in to_review.iter().map(|r| r.start().year()).collect::<HashSet<_>>() { used_by_year.insert(y, annual_used(&state, &review_owners, y).await?); }
    let review_ids: Vec<String> = to_review.iter().map(|r| r.id.clone()).collect();
    let extra: HashMap<String, (Option<String>, f64)> = sqlx::query_as::<_, (String, Option<String>, f64)>(r#"select id, note, days from "TimeOff" where id = any($1)"#)
        .bind(&review_ids).fetch_all(&state.db).await?.into_iter().map(|(i, n, d)| (i, (n, d))).collect();
    let requests: Vec<Value> = to_review.iter().map(|r| {
        let mut team: Vec<&String> = cal_ids.iter().collect();
        if !team.contains(&&r.user_id) { team.push(&r.user_id); }
        let mut overlapping: Vec<&String> = vec![];
        let mut min_pct = 100i64;
        for (date, _) in Span::of(r).day_list() {
            let mut off = 0.0;
            for id in &team {
                let f = if **id == r.user_id { 1.0 } else { leave.iter().filter(|l| &&l.user_id == id && l.id != r.id).map(|l| Span::of(l).fraction(date)).fold(0.0, f64::max) };
                if f > 0.0 && **id != r.user_id && !overlapping.contains(id) { overlapping.push(id); }
                if f > 0.0 { off += 1.0; }
            }
            min_pct = min_pct.min((((team.len() as f64 - off) / team.len() as f64) * 100.0).round() as i64);
        }
        let used = used_by_year.get(&r.start().year()).and_then(|m| m.get(&r.user_id)).copied().unwrap_or(0.0);
        let (note, days) = extra.get(&r.id).cloned().unwrap_or((None, 0.0));
        let n = name(&r.user_id);
        let info = if !overlapping.is_empty() {
            json!({ "kind": "overlap", "text": format!("Overlaps with {} — team at {min_pct}% capacity", join_names(&overlapping.iter().map(|i| first(&name(i)).to_string()).collect::<Vec<_>>())) })
        } else if r.kind == "ANNUAL" {
            json!({ "kind": "balance", "text": format!("Balance after: {}", fmt_days(ALLOWANCE - used - days)) })
        } else {
            json!({ "kind": "clear", "text": "No overlaps with your team" })
        };
        json!({ "id": r.id, "userId": r.user_id, "name": n,
                "line": format!("{}{} · {}", if r.kind != "ANNUAL" { format!("{} · ", leave_label(&r.kind)) } else { String::new() }, range_label(r.start(), r.end()), fmt_days(days)),
                "note": note, "info": info })
    }).collect();

    // ── Balances (my own) ──
    let annual: f64 = mine_year.iter().filter(|m| m.kind == "ANNUAL").map(|m| Span::of(m).days_in(Some(ys), Some(ye))).sum();
    let sick: f64 = mine_year.iter().filter(|m| m.kind == "SICK").map(|m| Span::of(m).days_in(Some(ys), Some(ye))).sum();
    let my_pending = mine_open.iter().filter(|m| m.5 == "PENDING").count();
    let pending = if manager { requests.len() } else { my_pending };
    let bank_in_year = BANK_HOLIDAYS.iter().filter(|h| h.0.starts_with(&format!("{year}-"))).count();
    let left_next = annual_left(&state, &me.id, year + 1).await?;

    Ok(Json(json!({
        "month": month.format("%Y-%m").to_string(), "monthLabel": month.format("%B %Y").to_string(),
        "prevMonth": prev_month.format("%Y-%m").to_string(), "nextMonth": next_month.format("%Y-%m").to_string(),
        "days": days, "rows": rows,
        "capacityNote": match low { Some((p, w)) => format!("capacity drops to {p}% in the week of {}", w.format("%-d %b")), None => "everyone is in all month".into() },
        "holidayNote": holiday_note, "hasUnpaid": has_unpaid, "hasOff": has_off,
        "reviewer": manager, "admin": admin, "requests": requests,
        "mine": mine_open.iter().map(|m| {
            let (s, e) = (local_date(m.2), local_date(m.3));
            json!({ "id": m.0, "typeLabel": leave_label(&m.1), "line": format!("{} · {}{}", range_label(s, e), fmt_days(m.4),
                        match (&m.6, m.5.as_str()) { (Some(n), "DECLINED") if !n.is_empty() => format!(" · “{n}”"), _ => String::new() }),
                    "status": m.5, "cancellable": m.5 == "PENDING" || (m.5 == "APPROVED" && s > today) })
        }).collect::<Vec<_>>(),
        "balances": [
            { "label": "Annual leave", "value": fmt_days(ALLOWANCE - annual), "used": annual / ALLOWANCE * 100.0, "caption": format!("left of {} · resets 1 Jan", ALLOWANCE as i64) },
            { "label": "Sick days", "value": fmt_days(sick), "caption": "used this year" },
            { "label": "Public holidays", "value": bank_in_year.to_string(), "caption": HOLIDAY_CALENDAR },
            { "label": "Pending requests", "value": pending.to_string(), "caption": if manager { "waiting for your approval" } else { "waiting for your manager" } },
        ],
        // For the request dialog's live day count and "left after".
        "today": today.to_string(),
        "bankHolidays": BANK_HOLIDAYS.iter().map(|h| h.0).collect::<Vec<_>>(),
        "annualLeft": { year.to_string(): ALLOWANCE - annual, (year + 1).to_string(): left_next },
    })))
}

// ───────────── Side effects of approved leave ─────────────

/// applyLeaveEntries: one LEAVE entry per working day (8 h, or 4 h for a half day), skipping closed pay periods.
async fn apply_leave_entries(tx: &mut sqlx::PgConnection, id: &str, user: &str, kind: &str, s: Span) -> Result<(), ApiError> {
    if kind != "ANNUAL" && kind != "SICK" { return Ok(()); }
    let single = s.start == s.end;
    for (date, f) in s.day_list() {
        let closed: Option<(i64,)> = sqlx::query_as(r#"select 1::bigint from "PayPeriod" where start = $1 and "closedAt" is not null"#)
            .bind(local_midnight(period_start(date))).fetch_optional(&mut *tx).await?;
        if closed.is_some() { continue; }
        let afternoon = f < 1.0 && if single { s.start_half } else { date == s.start };
        let started = local_midnight(date) + Duration::hours(if afternoon { 13 } else { 9 });
        let dur = (LEAVE_DAY_SEC as f64 * f).round() as i64;
        sqlx::query(r#"insert into "TimeEntry" (id, "userId", "taskId", "timeOffId", source, billable, note, "startedAt", "endedAt", "durationSec") values ($1, $2, null, $3, 'LEAVE', false, $4, $5, $6, $7)"#)
            .bind(util::new_id()).bind(user).bind(id).bind(leave_label(kind)).bind(started).bind(started + Duration::seconds(dur)).bind(dur as i32)
            .execute(&mut *tx).await?;
    }
    Ok(())
}

// ───────────── Actions ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestBody {
    #[serde(rename = "type")]
    kind: String,
    start: String,
    end: String,
    #[serde(default)]
    start_half: bool,
    #[serde(default)]
    end_half: bool,
    note: Option<String>,
}

pub async fn request(State(state): State<Shared>, me: Me, Json(b): Json<RequestBody>) -> ApiResult<Value> {
    require_module(&state).await?;
    if !["ANNUAL", "SICK", "UNPAID"].contains(&b.kind.as_str()) { return Err(ApiError::bad("Choose a type of leave")); }
    let parse = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let (Some(start), Some(end)) = (parse(&b.start), parse(&b.end)) else { return Err(ApiError::bad("Choose valid dates")) };
    if end < start { return Err(ApiError::bad("The last day can't be before the first day")); }
    if (end - start).num_days() > 92 { return Err(ApiError::bad("Requests can cover at most three months — split longer leave")); }
    let today = local_date(util::now());
    if b.kind != "SICK" && start < today { return Err(ApiError::bad("Only sick leave can start in the past")); }
    if start < today - Duration::days(60) { return Err(ApiError::bad("Sick leave can be logged up to 60 days back")); }
    if end > today + Duration::days(550) { return Err(ApiError::bad("Requests can be made up to 18 months ahead")); }
    let note = b.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 500) { return Err(ApiError::bad("Keep the note under 500 characters")); }
    let span = Span { start, end, start_half: b.start_half, end_half: if start == end { false } else { b.end_half } };
    let days = span.days_in(None, None);
    if days <= 0.0 { return Err(ApiError::bad("There are no working days in this range — weekends and bank holidays don't need leave")); }
    let clash: Option<(String,)> = sqlx::query_as(r#"select id from "TimeOff" where "userId" = $1 and status in ('PENDING', 'APPROVED') and "startDate" <= $2 and "endDate" >= $3 limit 1"#)
        .bind(&me.id).bind(local_midnight(end)).bind(local_midnight(start)).fetch_optional(&state.db).await?;
    if clash.is_some() { return Err(ApiError::bad("You already have time off booked or requested on some of these days")); }
    if b.kind == "ANNUAL" {
        // A request may span New Year: check each year's allowance separately.
        let mut years = vec![start.year()];
        if end.year() != start.year() { years.push(end.year()); }
        for y in years {
            let (ys, ye) = year_bounds(y);
            let need = span.days_in(Some(ys), Some(ye));
            let left = annual_left(&state, &me.id, y).await?;
            if need > left { return Err(ApiError::bad(format!("Not enough annual leave left in {y}: you have {}, this needs {}", fmt_days(left), fmt_days(need)))); }
        }
    }
    let id = util::new_id();
    let label = leave_label(&b.kind);
    let insert = r#"insert into "TimeOff" (id, "userId", type, "startDate", "endDate", "startHalf", "endHalf", days, note, status, "reviewedById", "reviewedAt") values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#;
    // The only owner needs no approval: their time off is approved straight away and logged.
    if me.role == "ADMIN" && sole_admin(&state, &me.id).await? {
        let mut tx = state.db.begin().await?;
        sqlx::query(insert).bind(&id).bind(&me.id).bind(&b.kind).bind(local_midnight(start)).bind(local_midnight(end)).bind(span.start_half).bind(span.end_half)
            .bind(days).bind(&note).bind("APPROVED").bind(Some(&me.id)).bind(Some(util::now())).execute(&mut *tx).await?;
        apply_leave_entries(&mut tx, &id, &me.id, &b.kind, span).await?;
        tx.commit().await?;
        audit(&state.db, "TIMEOFF_SELF_APPROVED", "APPROVALS", Some((&me.id, &me.name)), Some((&me.id, &me.name)), Some(&format!("{label} · {}", range_label(start, end)))).await;
        return Ok(Json(json!({ "ok": format!("{} of {} booked — as the only owner, no approval is needed.", fmt_days(days), label.to_lowercase()) })));
    }
    sqlx::query(insert).bind(&id).bind(&me.id).bind(&b.kind).bind(local_midnight(start)).bind(local_midnight(end)).bind(span.start_half).bind(span.end_half)
        .bind(days).bind(&note).bind("PENDING").bind(None::<String>).bind(None::<chrono::NaiveDateTime>).execute(&state.db).await?;
    notify(&state.db, &opt(reviewers_for(&state, &me.id).await?), Notify {
        kind: "TIMEOFF_REQUESTED", title: format!("{} requested time off", me.name),
        body: Some(format!("{label} · {} · {}", range_label(start, end), fmt_days(days))), href: HREF.into(), actor_name: Some(me.name.clone()),
    }, Some(&me.id)).await?;
    let who = match me.role.as_str() { "ADMIN" => "Another owner", "MANAGER" => "An owner", _ => "Your manager or an owner" };
    Ok(Json(json!({ "ok": format!("Requested {} of {}. {who} will review it — one approval is enough.", fmt_days(days), label.to_lowercase()) })))
}

async fn load(state: &Shared, id: &str) -> Result<Option<(LeaveRow, Option<String>)>, ApiError> {
    let row = sqlx::query_as::<_, LeaveRow>(&format!(r#"{LEAVE_SELECT} where id = $1"#)).bind(id).fetch_optional(&state.db).await?;
    let Some(r) = row else { return Ok(None) };
    let (note,): (Option<String>,) = sqlx::query_as(r#"select note from "TimeOff" where id = $1"#).bind(id).fetch_one(&state.db).await?;
    Ok(Some((r, note)))
}

#[derive(Deserialize)]
pub struct ReviewBody { action: String, note: Option<String> }

pub async fn review(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ReviewBody>) -> ApiResult<Value> {
    require_module(&state).await?;
    if b.action != "approve" && b.action != "decline" { return Err(ApiError::bad("Choose approve or decline")); }
    let note = b.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 500) { return Err(ApiError::bad("Keep the note under 500 characters")); }
    let Some((t, _)) = load(&state, &id).await?.filter(|(t, _)| t.status == "PENDING") else { return Err(ApiError::bad("This request is not waiting for review")) };
    if !can_review(&state, &me, &t.user_id).await? {
        return Err(ApiError::bad(if me.role == "MANAGER" { "Managers approve time off for their own team members only — an owner approves this one" } else { "You can't review this request" }));
    }
    let owner: String = sqlx::query_as::<_, (String,)>(r#"select name from "User" where id = $1"#).bind(&t.user_id).fetch_optional(&state.db).await?.map(|r| r.0).unwrap_or_else(|| "Someone".into());
    let span = Span::of(&t);
    let label = format!("{} · {}", leave_label(&t.kind), range_label(t.start(), t.end()));
    let stale = || ApiError::bad("Someone already reviewed this request — refresh to see the outcome");
    let tell_others = |verb: &'static str| {
        let (state, me, t, owner, label) = (state.clone(), &me, &t, owner.clone(), label.clone());
        async move {
            let others: Vec<String> = reviewers_for(&state, &t.user_id).await?.into_iter().filter(|x| *x != me.id && *x != t.user_id).collect();
            notify(&state.db, &opt(others), Notify { kind: "TIMEOFF_APPROVED", title: format!("{} {verb} {owner}'s time off", me.name), body: Some(format!("{label} · no action needed")), href: HREF.into(), actor_name: Some(me.name.clone()) }, Some(&me.id)).await?;
            Ok::<(), ApiError>(())
        }
    };
    let set = r#"update "TimeOff" set status = $2, "reviewedById" = $3, "reviewedAt" = $4, "reviewNote" = $5 where id = $1 and status = 'PENDING'"#;

    if b.action == "decline" {
        let r = sqlx::query(set).bind(&id).bind("DECLINED").bind(&me.id).bind(util::now()).bind(&note).execute(&state.db).await?;
        if r.rows_affected() == 0 { return Err(stale()); }
        notify(&state.db, &[Some(t.user_id.clone())], Notify { kind: "TIMEOFF_DECLINED", title: format!("{} declined your time off", me.name), body: Some(note.clone().unwrap_or_else(|| label.clone())), href: HREF.into(), actor_name: Some(me.name.clone()) }, Some(&me.id)).await?;
        tell_others("declined").await?;
        audit(&state.db, "TIMEOFF_DECLINED", "APPROVALS", Some((&me.id, &me.name)), Some((&t.user_id, &owner)), Some(&label)).await;
        return Ok(Json(json!({ "ok": "Request declined." })));
    }

    // Final approval: re-check the annual allowance, then approve and pre-fill the timesheet atomically.
    if t.kind == "ANNUAL" {
        let mut years = vec![t.start().year()];
        if t.end().year() != t.start().year() { years.push(t.end().year()); }
        for y in years {
            let (ys, ye) = year_bounds(y);
            if span.days_in(Some(ys), Some(ye)) > annual_left(&state, &t.user_id, y).await? { return Err(ApiError::bad(format!("Not enough annual leave left in {y} for this request"))); }
        }
    }
    let mut tx = state.db.begin().await?;
    let r = sqlx::query(set).bind(&id).bind("APPROVED").bind(&me.id).bind(util::now()).bind(&note).execute(&mut *tx).await?;
    if r.rows_affected() == 0 { return Err(stale()); }
    apply_leave_entries(&mut tx, &id, &t.user_id, &t.kind, span).await?;
    tx.commit().await?;
    if t.user_id != me.id {
        notify(&state.db, &[Some(t.user_id.clone())], Notify { kind: "TIMEOFF_APPROVED", title: format!("{} approved your time off", me.name), body: Some(label.clone()), href: HREF.into(), actor_name: Some(me.name.clone()) }, Some(&me.id)).await?;
    }
    tell_others("approved").await?;
    audit(&state.db, "TIMEOFF_APPROVED", "APPROVALS", Some((&me.id, &me.name)), Some((&t.user_id, &owner)), Some(&label)).await;
    Ok(Json(json!({ "ok": "Time off approved." })))
}

/// The requester withdraws a pending request, or cancels approved leave that hasn't started yet.
pub async fn cancel(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    require_module(&state).await?;
    let Some((t, _)) = load(&state, &id).await?.filter(|(t, _)| t.user_id == me.id) else { return Err(ApiError::bad("Request not found")) };
    let today = local_date(util::now());
    if !(t.status == "PENDING" || (t.status == "APPROVED" && t.start() > today)) { return Err(ApiError::bad("Only pending requests or leave that hasn't started can be cancelled")); }
    let mut tx = state.db.begin().await?;
    let r = sqlx::query(r#"update "TimeOff" set status = 'CANCELLED' where id = $1 and "userId" = $2 and status = $3"#).bind(&id).bind(&me.id).bind(&t.status).execute(&mut *tx).await?;
    if r.rows_affected() == 0 { return Err(ApiError::bad("This request changed — refresh and try again")); }
    if t.status == "APPROVED" { sqlx::query(r#"delete from "TimeEntry" where "timeOffId" = $1 and source = 'LEAVE'"#).bind(&id).execute(&mut *tx).await?; }
    tx.commit().await?;
    if t.status == "APPROVED" {
        notify(&state.db, &opt(reviewers_for(&state, &me.id).await?), Notify {
            kind: "TIMEOFF_CANCELLED", title: format!("{} cancelled time off", me.name),
            body: Some(format!("{} · {}", leave_label(&t.kind), range_label(t.start(), t.end()))), href: HREF.into(), actor_name: Some(me.name.clone()),
        }, Some(&me.id)).await?;
        return Ok(Json(json!({ "ok": "Leave cancelled and removed from your timesheet." })));
    }
    Ok(Json(json!({ "ok": "Request withdrawn." })))
}
