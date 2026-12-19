//! Times → Approvals (src/components/timesheet/ApprovalsTab.tsx, getPeriodApprovals in src/lib/queries.ts,
//! reviewPeriod in src/lib/actions/time.ts and the subtitle from src/app/(app)/timesheet/page.tsx).
//! One submission per person per two-week pay period; approve or send back, one person or everyone.
use crate::sheet::{approver_is_admin, can_review, closed_at};
use crate::shared::{local_date, local_midnight, notify, period_start, Notify};
use crate::times::{combine_status, entries_between, parse_day, require_module, reviewable_ids, ymd};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{body::Bytes, extract::{Query, State}, Json};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const DAY_TARGET_SEC: i64 = 8 * 3600;

fn lf(d: NaiveDateTime, f: &str) -> String { Local.from_utc_datetime(&d).format(f).to_string() }
/// "9 – 22 Nov 2026", month on the start only when the period spans two.
fn period_label(start: NaiveDate) -> String {
    let end = start + Duration::days(13);
    format!("{} – {}", start.format(if start.month() == end.month() { "%-d" } else { "%-d %b" }), end.format("%-d %b %Y"))
}
/// Column headers: "9–15", month only when the week spans two.
fn week_cols(a: NaiveDate) -> String {
    let b = a + Duration::days(6);
    if a.month() == b.month() { format!("{}–{}", a.format("%-d"), b.format("%-d")) } else { format!("{}–{}", a.format("%-d %b"), b.format("%-d %b")) }
}
fn and_list(xs: &[String]) -> String {
    match xs.len() {
        0 => String::new(),
        1 => xs[0].clone(),
        n => format!("{} and {}", xs[..n - 1].join(", "), xs[n - 1]),
    }
}
fn first(name: &str) -> String { name.split(' ').next().unwrap_or(name).to_string() }

#[derive(Clone)]
struct Sum {
    user_id: String,
    week1: i64,
    week2: i64,
    billable: i64,
    submitted_at: Option<NaiveDateTime>,
    status: String,
    reviewed_by: Option<String>,
    reviewed_at: Option<NaiveDateTime>,
}

/// periodSummary: per person with time or a sheet in the period — hours per week, billable, combined status.
async fn summary(state: &Shared, p: NaiveDate, ids: &[String]) -> Result<Vec<Sum>, ApiError> {
    let (from, mid, to) = (local_midnight(p), local_midnight(p + Duration::days(7)), local_midnight(p + Duration::days(14)));
    let entries: Vec<(String, NaiveDateTime, i32, bool)> = sqlx::query_as(
        r#"select "userId", "startedAt", "durationSec", billable from "TimeEntry" where "userId" = any($1) and "startedAt" >= $2 and "startedAt" < $3 and "endedAt" is not null"#,
    ).bind(ids).bind(from).bind(to).fetch_all(&state.db).await?;
    type S = (String, NaiveDateTime, String, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<String>);
    let sheets: Vec<S> = sqlx::query_as(
        r#"select t."userId", t."weekStart", t.status, t."submittedAt", t."reviewedAt", r.name from "Timesheet" t left join "User" r on r.id = t."reviewedById" where t."userId" = any($1) and t."weekStart" = any($2)"#,
    ).bind(ids).bind(vec![from, mid]).fetch_all(&state.db).await?;
    let mut order: Vec<String> = vec![];
    let mut by: HashMap<String, (i64, i64, i64, Vec<S>)> = HashMap::new();
    let mut get = |id: &str, by: &mut HashMap<String, (i64, i64, i64, Vec<S>)>| {
        if !by.contains_key(id) { order.push(id.to_string()); by.insert(id.to_string(), (0, 0, 0, vec![])); }
    };
    for (u, at, sec, bill) in entries {
        get(&u, &mut by);
        let v = by.get_mut(&u).unwrap();
        if at >= mid { v.1 += sec as i64 } else { v.0 += sec as i64 }
        if bill { v.2 += sec as i64 }
    }
    for s in sheets {
        get(&s.0, &mut by);
        by.get_mut(&s.0).unwrap().3.push(s);
    }
    Ok(order.into_iter().map(|id| {
        let (w1s, w2s, bill, sh) = by.remove(&id).unwrap();
        // A week with no sheet and no time doesn't hold the period back (e.g. someone who started in week 2).
        let w1 = sh.iter().find(|x| x.1 < mid).map(|x| x.2.clone());
        let w2 = sh.iter().find(|x| x.1 >= mid).map(|x| x.2.clone());
        let mut st = vec![];
        if w1.is_some() || w1s > 0 { st.push(w1.unwrap_or_else(|| "DRAFT".into())); }
        if w2.is_some() || w2s > 0 { st.push(w2.unwrap_or_else(|| "DRAFT".into())); }
        let reviewed = sh.iter().filter(|x| x.4.is_some()).max_by_key(|x| x.4);
        Sum {
            user_id: id,
            week1: w1s,
            week2: w2s,
            billable: bill,
            submitted_at: sh.iter().filter_map(|x| x.3).max(),
            status: combine_status(&st).to_string(),
            reviewed_by: reviewed.and_then(|r| r.5.clone()),
            reviewed_at: reviewed.and_then(|r| r.4),
        }
    }).collect())
}

/// The page subtitle: who approves whom (approvalsSubtitle).
async fn subtitle(state: &Shared, me: &Me) -> Result<String, ApiError> {
    const DEFAULT: &str = "Timesheets are submitted once per two-week pay period. Approve or send back time for the people assigned to you.";
    if approver_is_admin(state).await? {
        return Ok(if me.role == "ADMIN" { "Owners approve every timesheet. Approve or send back time once per two-week pay period.".into() } else { DEFAULT.into() });
    }
    let people: Vec<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, role, "managerId" from "User" where active and role <> 'CLIENT' order by name"#).fetch_all(&state.db).await?;
    let approver_of = |u: &(String, String, String, Option<String>)| -> Option<String> {
        let m = people.iter().find(|p| Some(&p.0) == u.3.as_ref())?;
        (m.2 == "MANAGER" || m.2 == "ADMIN").then(|| m.0.clone())
    };
    let reports_of = |id: &str| -> Vec<String> { people.iter().filter(|u| u.0 != id && approver_of(u).as_deref() == Some(id)).map(|u| first(&u.1)).collect() };
    if me.role == "ADMIN" {
        let mine: Vec<String> = people.iter().filter(|u| u.0 != me.id && approver_of(u).as_deref() == Some(me.id.as_str())).map(|u| format!("{}’s", first(&u.1))).collect();
        let orphans: Vec<String> = people.iter().filter(|u| u.0 != me.id && u.2 != "ADMIN" && approver_of(u).is_none()).map(|u| first(&u.1)).collect();
        let managers: Vec<String> = people.iter().filter(|u| u.2 == "MANAGER" && !reports_of(&u.0).is_empty()).map(|u| format!("{} approves {}.", first(&u.1), and_list(&reports_of(&u.0)))).collect();
        let without = if orphans.is_empty() { String::new() } else { format!("people without a manager ({})", and_list(&orphans)) };
        let own = if !mine.is_empty() {
            format!("As owner you approve {} timesheets{}.", and_list(&mine), if without.is_empty() { String::new() } else { format!(" and those of {without}") })
        } else if !without.is_empty() {
            format!("As owner you approve the timesheets of {without}.")
        } else {
            String::new()
        };
        if own.is_empty() && managers.is_empty() { return Ok(DEFAULT.into()); }
        let mut parts = vec![];
        if !own.is_empty() { parts.push(own); }
        parts.extend(managers);
        return Ok(parts.join(" "));
    }
    let mine: Vec<String> = people.iter().filter(|u| u.0 != me.id && u.3.as_deref() == Some(me.id.as_str())).map(|u| format!("{}’s", first(&u.1))).collect();
    Ok(if mine.is_empty() {
        "Nobody is assigned to you yet, so you have no timesheets to approve. Owners assign managers in People; people without a manager are approved by owners.".into()
    } else {
        format!("You approve {} timesheets, once per two-week pay period. Owners approve people without a manager.", and_list(&mine))
    })
}

#[derive(Deserialize)]
pub struct ApprovalsQuery {
    period: Option<String>,
    review: Option<String>,
}

pub async fn approvals(State(state): State<Shared>, me: Me, Query(q): Query<ApprovalsQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    if !me.privileged() { return Err(ApiError::forbidden("Only managers can review timesheets")); }
    let now = util::now();
    let today = local_date(now);
    let ids = reviewable_ids(&state, &me).await?;
    let others: Vec<String> = ids.iter().filter(|i| **i != me.id).cloned().collect();
    // Default: the oldest pay period with a submission waiting for me, else the last finished one.
    let p = match parse_day(q.period.as_deref()) {
        Some(d) => period_start(d),
        None => {
            let w: Option<(NaiveDateTime,)> = sqlx::query_as(r#"select "weekStart" from "Timesheet" where status = 'SUBMITTED' and "userId" = any($1) order by "weekStart" limit 1"#)
                .bind(&others).fetch_optional(&state.db).await?;
            match w {
                Some((ws,)) => period_start(local_date(ws)),
                None => period_start(today) - Duration::days(14),
            }
        }
    };
    let pay_date = p + Duration::days(18);
    let people: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, name, title from "User" where id = any($1)"#).bind(&ids).fetch_all(&state.db).await?;
    let info = |id: &str| people.iter().find(|u| u.0 == id).cloned().unwrap_or((id.to_string(), "Unknown".into(), None));
    let rank = |s: &str| match s { "SUBMITTED" => 0, "REJECTED" => 1, "DRAFT" => 2, _ => 3 };
    let mut rows = summary(&state, p, &ids).await?;
    rows.sort_by(|a, b| rank(&a.status).cmp(&rank(&b.status)).then_with(|| info(&a.user_id).1.cmp(&info(&b.user_id).1)));
    let pending: Vec<&Sum> = rows.iter().filter(|r| r.status == "SUBMITTED").collect();
    let last_submitted = pending.iter().filter_map(|r| r.submitted_at).max();
    let pending_sec: i64 = pending.iter().map(|r| r.week1 + r.week2).sum();

    let (leave,): (i64,) = sqlx::query_as(
        r#"select count(*) from "TimeOff" where status = 'PENDING' and "userId" = any($1) and ($2 or "managerApprovedAt" is null)"#,
    ).bind(&others).bind(me.role == "ADMIN").fetch_one(&state.db).await?;

    // Review panel: the person picked with Review, else the first pending submission.
    let review_row = match q.review.as_deref() {
        Some(r) => pending.iter().find(|x| x.user_id == r && x.user_id != me.id).copied(),
        None => pending.iter().find(|x| x.user_id != me.id).copied(),
    };
    let review = match review_row {
        Some(r) => {
            let entries = entries_between(&state, &r.user_id, local_midnight(p), local_midnight(p + Duration::days(14))).await?;
            let mut per_day = [0i64; 14];
            for e in &entries { per_day[(local_date(e.started_at) - p).num_days().clamp(0, 13) as usize] += e.sec(now); }
            let days: Vec<NaiveDate> = (0..14).map(|i| p + Duration::days(i)).collect();
            let over: Vec<usize> = (0..14).filter(|i| per_day[*i] > DAY_TARGET_SEC).collect();
            let overtime: i64 = over.iter().map(|i| per_day[*i] - DAY_TARGET_SEC).sum();
            let total = r.week1 + r.week2;
            let name = info(&r.user_id).1;
            Some(json!({
                "userId": r.user_id, "name": name, "firstName": first(&name),
                "title": format!("Reviewing {name} · {}", period_label(p).rsplit_once(' ').map(|x| x.0.to_string()).unwrap_or_default()),
                "totalSec": total, "billableSec": r.billable, "overtimeSec": overtime,
                "overDays": over.iter().map(|i| days[*i].format("%a %-d").to_string()).collect::<Vec<_>>(),
                "days": days.iter().enumerate().map(|(i, d)| json!({
                    "label": format!("{} {}", &d.format("%a").to_string()[..1], d.format("%-d")),
                    "sec": per_day[i], "weekend": d.weekday().num_days_from_monday() >= 5, "over": per_day[i] > DAY_TARGET_SEC,
                })).collect::<Vec<_>>(),
            }))
        }
        None => None,
    };

    // Previous 4 pay periods.
    let mut previous = vec![];
    for n in 1..=4 {
        let pp = p - Duration::days(14 * n);
        let rs = summary(&state, pp, &ids).await?;
        let approved: Vec<&Sum> = rs.iter().filter(|r| r.status == "APPROVED").collect();
        let last = approved.iter().filter(|r| r.reviewed_at.is_some()).max_by_key(|r| r.reviewed_at);
        let closed = closed_at(&state, pp).await?.is_some();
        let status = if closed { "closed" } else if !rs.is_empty() && approved.len() == rs.len() { "approved" } else if !approved.is_empty() { "partial" } else { "open" };
        previous.push(json!({
            "start": ymd(pp), "label": period_label(pp), "people": approved.len(), "peopleTotal": rs.len(),
            "totalSec": rs.iter().map(|r| r.week1 + r.week2).sum::<i64>(),
            "approvedBy": last.and_then(|l| l.reviewed_by.clone()).map(|b| format!("{b}{}", last.and_then(|l| l.reviewed_at).map(|t| format!(" · {}", lf(t, "%-d %b"))).unwrap_or_default())),
            "status": status,
        }));
    }

    Ok(Json(json!({
        "subtitle": subtitle(&state, &me).await?,
        "period": { "start": ymd(p), "label": format!("Pay period · {}", period_label(p)) },
        "prev": ymd(p - Duration::days(14)), "next": ymd(p + Duration::days(14)),
        "pill": format!("{}pays {}", last_submitted.map(|t| format!("Submitted {} · ", lf(t, "%-d %b"))).unwrap_or_default(), pay_date.format("%-d %b")),
        "week1": format!("Week 1 · {}", week_cols(p)), "week2": format!("Week 2 · {}", week_cols(p + Duration::days(7))),
        "pendingCount": pending.len(), "pendingSec": pending_sec,
        "leaveWaiting": leave,
        "rows": rows.iter().map(|r| {
            let (_, name, title) = info(&r.user_id);
            json!({
                "userId": r.user_id, "name": name, "title": title.unwrap_or_default(),
                "week1Sec": r.week1, "week2Sec": r.week2, "totalSec": r.week1 + r.week2, "billableSec": r.billable,
                "submitted": r.submitted_at.map(|t| lf(t, "%-d %b, %H:%M")), "status": r.status,
                "canReview": r.status == "SUBMITTED" && r.user_id != me.id,
            })
        }).collect::<Vec<_>>(),
        "review": review,
        "previous": previous,
    })))
}

/// reviewPeriod: approve or send back one person's pay period, or everyone's waiting submissions.
pub async fn review(State(state): State<Shared>, me: Me, b: Bytes) -> ApiResult<Value> {
    if !me.privileged() { return Err(ApiError::bad("Only managers can review timesheets")); }
    let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    let p = period_start(parse_day(v["period"].as_str()).ok_or_else(|| ApiError::bad("Invalid period"))?);
    let decision = match v["action"].as_str() { Some("approve") => "APPROVED", Some("reject") => "REJECTED", _ => return Err(ApiError::bad("Invalid input")) };
    let note = v["note"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    if note.as_ref().is_some_and(|n| n.chars().count() > 500) { return Err(ApiError::bad("Invalid input")); }
    let user_id = v["userId"].as_str().filter(|s| !s.is_empty() && s.len() <= 64).map(str::to_string);
    if closed_at(&state, p).await?.is_some() { return Err(ApiError::bad("This pay period is closed for payroll")); }
    let owners = match &user_id {
        Some(u) => {
            if !can_review(&state, &me, u).await? { return Err(ApiError::bad("Only this person's manager or an owner can review their timesheet")); }
            vec![u.clone()]
        }
        None => reviewable_ids(&state, &me).await?,
    };
    let weeks = vec![local_midnight(p), local_midnight(p + Duration::days(7))];
    let now = util::now();
    let mut tx = state.db.begin().await?;
    let closed: Option<(Option<NaiveDateTime>,)> = sqlx::query_as(r#"select "closedAt" from "PayPeriod" where start = $1 for update"#).bind(local_midnight(p)).fetch_optional(&mut *tx).await?;
    if closed.and_then(|c| c.0).is_some() { return Err(ApiError::bad("This pay period is closed for payroll")); }
    // Only rows still SUBMITTED change (no lost updates).
    let changed: Vec<(String,)> = sqlx::query_as(
        r#"update "Timesheet" set status = $4, "reviewedById" = $5, "reviewedAt" = $6, "reviewNote" = $7
           where "userId" = any($1) and "weekStart" = any($2) and status = $3 returning "userId""#,
    ).bind(&owners).bind(&weeks).bind("SUBMITTED").bind(decision).bind(&me.id).bind(now).bind(&note).fetch_all(&mut *tx).await?;
    if changed.is_empty() {
        return Err(ApiError::bad(if user_id.is_some() { "This timesheet is not awaiting review" } else { "Nothing is awaiting review in this period" }));
    }
    tx.commit().await?;
    let mut people: Vec<String> = changed.into_iter().map(|c| c.0).collect();
    people.sort();
    people.dedup();
    let (start, end) = (ymd(p), ymd(p + Duration::days(13)));
    for owner in &people {
        notify(&state.db, &[Some(owner.clone())], Notify {
            kind: if decision == "APPROVED" { "TIMESHEET_APPROVED" } else { "TIMESHEET_REJECTED" },
            title: format!("{} {} your timesheet", me.name, if decision == "APPROVED" { "approved" } else { "sent back" }),
            body: Some(note.clone().unwrap_or_else(|| format!("Pay period {start} – {end}"))),
            href: format!("/timesheet?week={start}"),
            actor_name: Some(me.name.clone()),
        }, Some(&me.id)).await?;
    }
    let n = people.len();
    Ok(Json(json!({ "ok": format!("{} {}.", if decision == "APPROVED" { "Approved" } else { "Sent back" }, if n == 1 { "1 timesheet".to_string() } else { format!("{n} timesheets") }), "count": n })))
}
