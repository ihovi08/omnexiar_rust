//! Phone-only Times data (src/components/mobile/times/*): the little the phone layouts show that the desktop
//! endpoints don't. Everything else comes from the desktop endpoints (/api/times/track, calendar, sheet, approvals).
use crate::shared::{local_date, local_midnight, period_start};
use crate::times::{entries_between, parse_day, require_module, reviewable_ids, ymd};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::{Query, State}, Json};
use chrono::Duration;
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// MobileApprovalsTab DAY_TARGET_SEC: a day over 8 hours "needs a look".
const DAY_TARGET_SEC: i64 = 8 * 3600;

#[derive(Deserialize)]
pub struct PeriodQuery {
    period: Option<String>,
}

/// GET /api/times/mobile/approvals?period=YYYY-MM-DD — for each person in my review scope with a submitted week in
/// the pay period, the days over the 8:00 target ("Needs a look: overtime · Thu 10 Dec 9:30"), plus the pay date and
/// whether the period has ended ("2 waiting · closed 22 Nov · payroll runs 27 Nov").
pub async fn approvals(State(state): State<Shared>, me: Me, Query(q): Query<PeriodQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    if !me.privileged() { return Err(ApiError::forbidden("Only managers can review timesheets")); }
    let p = period_start(parse_day(q.period.as_deref()).ok_or_else(|| ApiError::bad("Invalid period"))?);
    let now = util::now();
    let ids: Vec<String> = reviewable_ids(&state, &me).await?.into_iter().filter(|i| *i != me.id).collect();
    let waiting: Vec<(String,)> = sqlx::query_as(
        r#"select distinct "userId" from "Timesheet" where status = 'SUBMITTED' and "userId" = any($1) and "weekStart" = any($2)"#,
    ).bind(&ids).bind(vec![local_midnight(p), local_midnight(p + Duration::days(7))]).fetch_all(&state.db).await?;
    let mut over = Map::new();
    for (user,) in waiting {
        let entries = entries_between(&state, &user, local_midnight(p), local_midnight(p + Duration::days(14))).await?;
        let mut per_day = [0i64; 14];
        for e in &entries { per_day[(local_date(e.started_at) - p).num_days().clamp(0, 13) as usize] += e.sec(now); }
        let days: Vec<Value> = (0..14usize)
            .filter(|i| per_day[*i] > DAY_TARGET_SEC)
            .map(|i| json!({ "label": (p + Duration::days(i as i64)).format("%a %-d %b").to_string(), "sec": per_day[i] }))
            .collect();
        over.insert(user, Value::Array(days));
    }
    let end = p + Duration::days(13);
    Ok(Json(json!({
        "start": ymd(p),
        "end": ymd(end),
        "endLabel": end.format("%-d %b").to_string(),
        // `new Date(end) < new Date()`: the period's last day has started.
        "closed": end <= local_date(now),
        "payDate": (p + Duration::days(18)).format("%-d %b").to_string(),
        "over": over,
    })))
}

/// GET /api/times/mobile/people — Sheet – Whose timesheet: the people a manager may open (and themselves), with
/// "Title · Role" captions. Empty for everyone else.
pub async fn people(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    require_module(&state).await?;
    if !me.privileged() { return Ok(Json(json!([]))); }
    let mut ids = reviewable_ids(&state, &me).await?;
    ids.push(me.id.clone());
    let rows: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        r#"select id, name, title, role::text from "User" where id = any($1) order by name"#,
    ).bind(&ids).fetch_all(&state.db).await?;
    let role = |r: &str| match r { "ADMIN" => "Owner", "MANAGER" => "Manager", "FINANCE" => "Finance", "CLIENT" => "Client", _ => "Member" };
    Ok(Json(Value::Array(rows.into_iter().map(|(id, name, title, r)| {
        let caption = [title.unwrap_or_default(), role(&r).to_string()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        json!({ "me": id == me.id, "id": id, "name": name, "caption": caption })
    }).collect())))
}
