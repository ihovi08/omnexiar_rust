//! Read models for the phone layouts (Next: lib/mobile-shell.ts, lib/mobile.ts getMobileToday, lib/mobile-today.ts
//! myTime, lib/nav-counts.ts). The phone shell (top bar, tab bar, timer mini bar, More sheet) and the phone Today
//! screen read these; desktop never needs them.
use crate::auth::{client_from, me_from, Me};
use crate::boards::VISIBLE;
use crate::shared::{local_date, local_midnight, period_start};
use crate::{util, ApiResult, Shared};
use axum::{extract::State, http::HeaderMap, Json};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};

const PERIOD_CAPACITY_SEC: i64 = 80 * 3600;

/// Seconds of a time entry, counting a running one up to `now` (entrySeconds).
const ENTRY_SEC: &str = r#"(case when "endedAt" is null then extract(epoch from ($2 - "startedAt"))
    else coalesce("durationSec", extract(epoch from ("endedAt" - "startedAt"))) end)::bigint"#;

fn iso(t: NaiveDateTime) -> String { format!("{}Z", t.format("%Y-%m-%dT%H:%M:%S%.3f")) }
fn ymd(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }

async fn running(state: &Shared, user: &str) -> Result<Value, crate::ApiError> {
    let r: Option<(NaiveDateTime, Option<String>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        r#"select e."startedAt", t.id, t.title, t."boardId", b.name from "TimeEntry" e
           left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId"
           where e."userId" = $1 and e."endedAt" is null order by e."startedAt" desc limit 1"#,
    ).bind(user).fetch_optional(&state.db).await?;
    Ok(match r {
        None => Value::Null,
        Some((at, id, title, board_id, board)) => json!({
            "startedAt": iso(at),
            "task": id.map(|id| json!({ "id": id, "title": title, "boardId": board_id, "board": board })),
        }),
    })
}

/// approvalsWaiting (lib/mobile-shell.ts): people in my review scope with a submitted sheet in the current or
/// previous pay period, plus pending time-off requests. 0 for non-managers.
async fn approvals_waiting(state: &Shared, me: &Me) -> Result<i64, crate::ApiError> {
    if !me.privileged() { return Ok(0); }
    let ids = crate::times::reviewable_ids(state, me).await?;
    if ids.is_empty() { return Ok(0); }
    let p = period_start(local_date(util::now()));
    let weeks: Vec<NaiveDateTime> = (0..4).map(|i| local_midnight(p - Duration::days(14) + Duration::days(7 * i))).collect();
    let (sheets,): (i64,) = sqlx::query_as(r#"select count(distinct "userId") from "Timesheet" where "userId" = any($1) and status = 'SUBMITTED' and "weekStart" = any($2)"#)
        .bind(&ids).bind(&weeks).fetch_one(&state.db).await?;
    let (leave,): (i64,) = sqlx::query_as(r#"select count(*) from "TimeOff" where "userId" = any($1) and status = 'PENDING'"#)
        .bind(&ids).fetch_one(&state.db).await?;
    Ok(sheets + leave)
}

/// GET /api/mobile/shell — what the phone bars show: the running timer, badge counts and unread notifications.
pub async fn shell(State(state): State<Shared>, headers: HeaderMap) -> ApiResult<Value> {
    let Ok((me, _)) = me_from(&headers, &state).await else {
        // Client users: same bars, no timer, search or approvals.
        let c = client_from(&headers, &state).await?;
        let (unread,): (i64,) = sqlx::query_as(r#"select count(*) from "Notification" where "userId" = $1 and not read"#).bind(&c.id).fetch_one(&state.db).await?;
        return Ok(Json(json!({ "running": null, "approvals": 0, "unread": unread, "counts": { "/contracts": 0, "/chat": 0 } })));
    };
    let (unread,): (i64,) = sqlx::query_as(r#"select count(*) from "Notification" where "userId" = $1 and not read"#).bind(&me.id).fetch_one(&state.db).await?;
    // getNavCounts: contracts waiting for my signature, unread chat messages (when Chat is on).
    let (to_sign,): (i64,) = sqlx::query_as(
        r#"select count(*) from "Signer" s join "Contract" c on c.id = s."contractId" where s."userId" = $1 and s.status in ('PENDING', 'VIEWED') and c.status = 'SENT'"#,
    ).bind(&me.id).fetch_one(&state.db).await?;
    let chat_on: Option<bool> = sqlx::query_scalar(r#"select "chatEnabled" from "Company" where id = 'company'"#).fetch_optional(&state.db).await?;
    let chat = if chat_on.unwrap_or(true) {
        let (n,): (i64,) = sqlx::query_as(
            r#"select count(*) from "Message" x join "ChannelMember" m on m."channelId" = x."channelId" and m."userId" = $1
               where x."authorId" <> $1 and x."parentId" is null and x."deletedAt" is null and (m."lastReadAt" is null or x."createdAt" > m."lastReadAt")"#,
        ).bind(&me.id).fetch_one(&state.db).await?;
        n
    } else { 0 };
    // The header's "Resume" button (app layout lastTask): the task of my most recently stopped timer.
    let last: Option<(String, String)> = sqlx::query_as(
        r#"select t.id, t.title from "TimeEntry" e join "Task" t on t.id = e."taskId"
           where e."userId" = $1 and e."endedAt" is not null order by e."endedAt" desc limit 1"#,
    ).bind(&me.id).fetch_optional(&state.db).await?;
    Ok(Json(json!({
        "running": running(&state, &me.id).await?,
        "lastTask": last.map(|(id, title)| json!({ "id": id, "title": title })),
        "approvals": approvals_waiting(&state, &me).await?,
        "unread": unread,
        "counts": { "/contracts": to_sign, "/chat": chat },
    })))
}

/// combineStatus (lib/periods.ts).
fn combine(s: &[String]) -> &'static str {
    if s.iter().any(|x| x == "REJECTED") { return "REJECTED"; }
    if !s.is_empty() && s.iter().all(|x| x == "APPROVED") { return "APPROVED"; }
    if s.iter().any(|x| x == "SUBMITTED" || x == "APPROVED") {
        return if s.iter().any(|x| x == "DRAFT") && !s.iter().any(|x| x == "SUBMITTED") { "DRAFT" } else { "SUBMITTED" };
    }
    "DRAFT"
}

/// GET /api/mobile/today — getMobileToday + getPhoneToday().myTime: the timer card, hours today, Up next and My time.
pub async fn today(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let now = util::now();
    let day = local_date(now);
    let (d0, d1) = (local_midnight(day), local_midnight(day + Duration::days(1)));
    let today_sec: Option<i64> = sqlx::query_scalar(&format!(
        r#"select sum({ENTRY_SEC})::bigint from "TimeEntry" where "userId" = $1 and "startedAt" >= $3 and "startedAt" < $4 and source::text <> 'LEAVE'"#,
    )).bind(&me.id).bind(now).bind(d0).bind(d1).fetch_one(&state.db).await?;
    let run = running(&state, &me.id).await?;
    let last: Option<(String, String, String)> = sqlx::query_as(
        r#"select t.id, t.title, b.name from "TimeEntry" e join "Task" t on t.id = e."taskId" join "Board" b on b.id = t."boardId"
           where e."userId" = $1 and e."endedAt" is not null order by e."endedAt" desc limit 1"#,
    ).bind(&me.id).fetch_optional(&state.db).await?;
    let away = crate::leave::on_leave(&state, std::slice::from_ref(&me.id), day).await?;
    let leave = away.get(&me.id).map(|a| json!({ "label": a.label, "backOn": ymd(a.back_on) }));
    // Up next: my open tasks (not in their board's last column), soonest due first, the running one left out.
    let running_task = run["task"]["id"].as_str().map(str::to_string).unwrap_or_default();
    let next: Vec<(String, String, String, String, Option<NaiveDateTime>)> = sqlx::query_as(&format!(
        r#"select t.id, t.title, b.id, b.name, t."dueDate" from "Task" t join "Board" b on b.id = t."boardId"
           where t."archivedAt" is null and b."archivedAt" is null and t."assigneeId" = $1 and t.id <> $3
             and t."columnId" <> (select c.id from "Column" c where c."boardId" = b.id order by c.position desc limit 1)
             and {VISIBLE}
           order by t."dueDate" asc nulls last, t."createdAt" limit 3"#,
    )).bind(&me.id).bind(me.privileged()).bind(&running_task).fetch_all(&state.db).await?;

    // My time: this pay period per day, billable split, timesheet status.
    let p = period_start(day);
    let entries: Vec<(NaiveDateTime, i64, bool)> = sqlx::query_as(&format!(
        r#"select "startedAt", {ENTRY_SEC}, billable from "TimeEntry" where "userId" = $1 and "startedAt" >= $3 and "startedAt" < $4"#,
    )).bind(&me.id).bind(now).bind(local_midnight(p)).bind(local_midnight(p + Duration::days(14))).fetch_all(&state.db).await?;
    let mut per_day = [0i64; 14];
    let (mut period_sec, mut billable_sec) = (0i64, 0i64);
    for (at, sec, bill) in &entries {
        let i = (local_date(*at) - p).num_days();
        if (0..14).contains(&i) { per_day[i as usize] += sec; }
        period_sec += sec;
        if *bill { billable_sec += sec; }
    }
    let today_idx = (day - p).num_days();
    let week = if today_idx >= 7 { 2 } else { 1 };
    let (this0, other0) = if week == 1 { (0usize, 7usize) } else { (7, 0) };
    let weeks = [local_midnight(p), local_midnight(p + Duration::days(7))];
    let mut sheets: Vec<String> = sqlx::query_scalar(r#"select status::text from "Timesheet" where "userId" = $1 and "weekStart" = any($2)"#)
        .bind(&me.id).bind(&weeks[..]).fetch_all(&state.db).await?;
    while sheets.len() < 2 { sheets.push("DRAFT".into()); }

    Ok(Json(json!({
        "now": iso(now),
        "running": run,
        "lastTask": last.map(|(id, title, board)| json!({ "id": id, "title": title, "board": board })),
        "todaySec": today_sec.unwrap_or(0),
        "leave": leave,
        "next": next.into_iter().map(|(id, title, board_id, board, due)| json!({
            "id": id, "title": title, "boardId": board_id, "board": board,
            "due": due.map(|d| ymd(local_date(d))), "overdue": due.map(|d| local_date(d) < day).unwrap_or(false),
        })).collect::<Vec<_>>(),
        "myTime": {
            "period": { "start": ymd(p), "end": ymd(p + Duration::days(13)), "payDate": ymd(p + Duration::days(18)) },
            "week": week,
            "otherWeekStart": ymd(p + Duration::days(other0 as i64)),
            "days": (0..7).map(|i| json!({ "date": ymd(p + Duration::days((this0 + i) as i64)), "sec": per_day[this0 + i] })).collect::<Vec<_>>(),
            "todayIdx": today_idx - this0 as i64,
            "otherWeekSec": per_day[other0..other0 + 7].iter().sum::<i64>(),
            "periodSec": period_sec, "billableSec": billable_sec, "capacitySec": PERIOD_CAPACITY_SEC,
            "status": combine(&sheets),
        },
    })))
}

#[cfg(test)]
mod tests {
    use super::combine;
    fn v(s: &[&str]) -> Vec<String> { s.iter().map(|x| x.to_string()).collect() }
    #[test]
    fn combine_status() {
        assert_eq!(combine(&v(&["DRAFT", "DRAFT"])), "DRAFT");
        assert_eq!(combine(&v(&["APPROVED", "APPROVED"])), "APPROVED");
        assert_eq!(combine(&v(&["APPROVED", "DRAFT"])), "DRAFT");
        assert_eq!(combine(&v(&["SUBMITTED", "DRAFT"])), "SUBMITTED");
        assert_eq!(combine(&v(&["REJECTED", "APPROVED"])), "REJECTED");
    }
}
