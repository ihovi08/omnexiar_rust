//! Overview (src/app/(app)/dashboard/page.tsx, getOverview in src/lib/overview.ts, src/components/dashboard/Overview.tsx).
//! One role-aware payload: an owner sees everyone, a manager their team, a member themselves. Dates are server-local days.
//! Projects › Boards: tasks live on boards, so a project's boards add up under it (Project health) and the header counts projects.
use crate::boards::VISIBLE;
use crate::shared::{local_date, local_midnight, period_start, week_start};
use crate::team::scope_user_ids;
use crate::times::{combine_status, iso, label, reviewable_ids};
use crate::leave::leave_seconds_by_user;
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::State, Json};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const DAY_CAPACITY_SEC: i64 = 8 * 3600;
const PERIOD_CAPACITY_SEC: i64 = 80 * 3600;
const BREAK_WINDOW_SEC: i64 = 3600;

/// One decimal, without a trailing ".0" (JS `Math.round(x * 10) / 10` printed as a number).
pub(crate) fn h1(sec: i64) -> String {
    let v = (sec as f64 / 360.0).round() / 10.0;
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
}
fn hrs(sec: i64) -> i64 { (sec as f64 / 3600.0).round() as i64 }
fn pct(a: i64, b: i64) -> f64 { if b > 0 { a as f64 / b as f64 * 100.0 } else { 0.0 } }
fn d_mmm(d: NaiveDate) -> String { d.format("%-d %b").to_string() }
/// "9 – 22 Nov", "23 Nov – 6 Dec".
fn range(a: NaiveDate, b: NaiveDate) -> String {
    if a.month() == b.month() { format!("{} – {}", a.day(), d_mmm(b)) } else { format!("{} – {}", d_mmm(a), d_mmm(b)) }
}
fn plural(n: i64, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }
/// "1 person", "8 people", "no boards yet".
fn n_of(n: i64, one: &str, many: &str) -> String { if n == 0 { format!("no {many} yet") } else { plural(n, one, many) } }
fn all_of(n: i64, one: &str, many: &str) -> String { if n > 1 { format!("all {n} {many}") } else { n_of(n, one, many) } }
fn hhmm(t: NaiveDateTime) -> String { Local.from_utc_datetime(&t).format("%H:%M").to_string() }
/// "Last active 20:44" today, "Last active yesterday", "Last active 30 Dec" before that.
fn seen_line(t: NaiveDateTime, today: NaiveDate) -> String {
    let d = local_date(t);
    if d >= today { format!("Last active {}", hhmm(t)) } else if d + Duration::days(1) == today { "Last active yesterday".into() } else { format!("Last active {}", d_mmm(d)) }
}
fn ceil_to(x: f64, step: f64) -> f64 { (x / step).ceil().max(1.0) * step }
/// formatDistanceToNowStrict with "minutes" shortened to "min".
fn distance(sec: i64) -> String {
    let s = sec.max(0);
    if s < 60 { return plural(s, "second", "seconds"); }
    let m = (s as f64 / 60.0).round() as i64;
    if m < 60 { return format!("{m} min"); }
    let h = (s as f64 / 3600.0).round() as i64;
    plural(h, "hour", "hours")
}

#[derive(Clone)]
struct Item { kind: &'static str, icon: &'static str, tone: &'static str, title: String, subtitle: String, href: Option<String>, action: Option<&'static str>, primary: bool }
impl Item {
    fn json(&self) -> Value {
        // Tile tone + Omnexiar fill icon (AttentionIcon).
        let src = match (self.icon, self.tone) {
            ("clock", "warning") => "/brand/icons/clock-fill-warning.svg",
            ("clock", _) => "/brand/icons/clock-fill-brand.svg",
            ("signature", _) => "/brand/icons/signature-fill-brand.svg",
            ("x", "delayed") => "/brand/icons/x-circle-fill-delayed.svg",
            ("lock", _) => "/brand/icons/lock-fill-brand.svg",
            _ => "/brand/icons/calendar-days-fill-brand.svg",
        };
        let tile = match self.tone { "warning" => "bg-warning-bg", "delayed" => "bg-delayed-bg", _ => "bg-brand-subtle" };
        json!({ "kind": self.kind, "icon": src, "tile": tile, "title": self.title, "subtitle": self.subtitle,
                "href": self.href, "action": self.action, "primary": self.primary })
    }
}

#[derive(sqlx::FromRow)]
struct BoardR { id: String, name: String, color: String, created_at: NaiveDateTime, parent_id: Option<String>, parent: Option<String> }
#[derive(sqlx::FromRow)]
struct TaskR { id: String, title: String, board_id: String, column_id: String, assignee_id: Option<String>, due_date: Option<NaiveDateTime>, priority: String }

/// Bar chart data for the web Bars component.
fn bars(values: Vec<i64>, labels: Vec<(String, String)>, highlight: Option<usize>, max: f64, ticks: Vec<String>) -> Value {
    json!({ "values": values, "labels": labels.into_iter().map(|(a, b)| vec![a, b]).collect::<Vec<_>>(), "highlight": highlight, "max": max, "ticks": ticks })
}
/// Hour-scale ticks: "1 h · 0 h" for a 1 h scale, otherwise top / half / zero on an even number of hours.
fn hour_scale(max_sec: i64) -> (f64, Vec<String>) {
    let top = if max_sec <= 3600 { 3600.0 } else { ceil_to(max_sec as f64, 7200.0) };
    let h = (top / 3600.0) as i64;
    (top, if h == 1 { vec!["1 h".into(), "0 h".into()] } else { vec![format!("{h} h"), format!("{} h", h / 2), "0 h".into()] })
}

pub async fn overview(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let db = &state.db;
    let now = util::now();
    let today = local_date(now);
    let (midnight, tomorrow) = (local_midnight(today), local_midnight(today + Duration::days(1)));
    let week_end = local_midnight(week_start(today) + Duration::days(7));
    let cur = period_start(today);
    let last = cur - Duration::days(14);
    let last_end = last + Duration::days(13);
    let pay_date = last + Duration::days(18);
    let admin = me.role == "ADMIN";
    let manager = me.privileged();
    let scope = if admin { "all" } else if me.role == "MANAGER" { "team" } else { "me" };
    let ids = scope_user_ids(&state, &me).await?;
    // People stats: a manager sees the people assigned to them, not themselves.
    let team_ids: Vec<String> = if scope == "team" { ids.iter().filter(|i| **i != me.id).cloned().collect() } else { ids.clone() };
    let last_range = range(last, last_end);

    // ── Boards and tasks ──
    let boards: Vec<BoardR> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b.color, b."createdAt" as created_at, b."parentBoardId" as parent_id, p.name as parent
           from "Board" b left join "Board" p on p.id = b."parentBoardId" where b."archivedAt" is null and {VISIBLE} order by b."createdAt""#
    )).bind(&me.id).bind(manager).fetch_all(db).await?;
    let board_ids: Vec<String> = boards.iter().map(|b| b.id.clone()).collect();
    let cols: Vec<(String, String, String)> = sqlx::query_as(r#"select "boardId", id, name from "Column" where "boardId" = any($1) order by "boardId", position"#)
        .bind(&board_ids).fetch_all(db).await?;
    let tasks: Vec<TaskR> = sqlx::query_as(
        r#"select id, title, "boardId" as board_id, "columnId" as column_id, "assigneeId" as assignee_id, "dueDate" as due_date, priority
           from "Task" where "boardId" = any($1) and "archivedAt" is null order by "createdAt""#,
    ).bind(&board_ids).fetch_all(db).await?;
    let logged: Vec<(String, Option<i64>)> = sqlx::query_as(
        r#"select t."boardId", sum(e."durationSec")::bigint from "TimeEntry" e join "Task" t on t.id = e."taskId" where t."boardId" = any($1) and t."archivedAt" is null group by t."boardId""#,
    ).bind(&board_ids).fetch_all(db).await?;
    let logged: HashMap<String, i64> = logged.into_iter().map(|(b, s)| (b, s.unwrap_or(0))).collect();
    let my_running: Option<(Option<String>,)> = sqlx::query_as(r#"select "taskId" from "TimeEntry" where "userId" = $1 and "endedAt" is null limit 1"#).bind(&me.id).fetch_optional(db).await?;
    let my_running = my_running.and_then(|r| r.0);

    let in_scope = |a: &Option<String>| scope == "all" || a.as_ref().is_some_and(|a| ids.contains(a));
    let (mut todo, mut in_progress, mut done_n, mut overdue_n, mut total) = (0i64, 0i64, 0i64, 0i64, 0i64);
    let mut my_work: [Vec<Value>; 3] = [vec![], vec![], vec![]];
    let mut my_due: [Vec<NaiveDateTime>; 3] = [vec![], vec![], vec![]];
    // My open tasks not due this week (later, or no due date): fill Up next after the dated ones.
    let mut my_later: Vec<(u8, Option<NaiveDateTime>, Value)> = vec![];
    let mut overdue_in_scope: Vec<(NaiveDateTime, Item)> = vec![];
    let mut due_soon: Vec<(NaiveDateTime, String, String, String, String)> = vec![]; // due, task id, title, board id, assignee
    let soon_end = local_midnight(today + Duration::days(4));
    // Project health: a project's boards add up under the project (a board whose project isn't visible stands alone).
    let visible: HashSet<&str> = boards.iter().map(|b| b.id.as_str()).collect();
    let root_of = |b: &BoardR| -> String { b.parent_id.clone().filter(|p| visible.contains(p.as_str())).unwrap_or_else(|| b.id.clone()) };
    #[derive(Default)]
    struct Agg { done: i64, total: i64, overdue: i64, logged: i64, due: Option<NaiveDateTime>, involved: bool }
    let mut agg: HashMap<String, Agg> = HashMap::new();
    for b in &boards {
        let bcols: Vec<&(String, String, String)> = cols.iter().filter(|c| c.0 == b.id).collect();
        let (first, lastc) = (bcols.first().map(|c| c.1.as_str()), bcols.last().map(|c| c.1.as_str()));
        let name = label(&b.name, &b.parent);
        let (mut done, mut overdue, mut involved) = (0i64, 0i64, false);
        let mut due: Option<NaiveDateTime> = None;
        let bt: Vec<&TaskR> = tasks.iter().filter(|t| t.board_id == b.id).collect();
        for t in &bt {
            let is_done = Some(t.column_id.as_str()) == lastc;
            let is_overdue = !is_done && t.due_date.is_some_and(|d| d < midnight);
            if is_done { done += 1; }
            if is_overdue { overdue += 1; }
            if !is_done { if let Some(d) = t.due_date { if due.is_none_or(|x| d > x) { due = Some(d); } } }
            if in_scope(&t.assignee_id) {
                involved = true;
                total += 1;
                if is_done { done_n += 1; } else if Some(t.column_id.as_str()) == first { todo += 1; } else { in_progress += 1; }
                if is_overdue {
                    overdue_n += 1;
                    let d = t.due_date.unwrap();
                    let days = (today - local_date(d)).num_days().max(1);
                    overdue_in_scope.push((d, Item { kind: "overdue", icon: "x", tone: "delayed", title: t.title.clone(),
                        subtitle: format!("Overdue by {} · {}", plural(days, "day", "days"), name),
                        href: Some(format!("/boards/{}?task={}", b.id, t.id)), action: Some("Open"), primary: false }));
                }
            }
            if let (false, Some(d), Some(a)) = (is_done, t.due_date, &t.assignee_id) {
                if d >= midnight && d < soon_end && (if scope == "me" { *a == me.id } else { scope == "team" && team_ids.contains(a) }) {
                    due_soon.push((d, t.id.clone(), t.title.clone(), b.id.clone(), a.clone()));
                }
            }
            if t.assignee_id.as_deref() == Some(me.id.as_str()) && !is_done {
                let col = bcols.iter().find(|c| c.1 == t.column_id).map(|c| c.2.clone()).unwrap_or_default();
                let item = |due: String, soon: bool| json!({
                    "id": t.id, "title": t.title, "boardId": b.id, "boardName": name, "boardColor": b.color, "columnName": col,
                    "priority": t.priority, "due": due, "soon": soon, "running": my_running.as_deref() == Some(t.id.as_str()),
                });
                match t.due_date {
                    Some(d) if d < week_end => {
                        let g = if d < midnight { 0 } else if d < tomorrow { 1 } else { 2 };
                        my_due[g].push(d);
                        my_work[g].push(item(d_mmm(local_date(d)), (d - now).num_seconds() < 3 * 86400));
                    }
                    Some(d) => my_later.push((0, Some(d), item(d_mmm(local_date(d)), false))),
                    None => my_later.push((if Some(t.column_id.as_str()) == first { 2 } else { 1 }, None, item("No due date".into(), false))),
                }
            }
        }
        let a = agg.entry(root_of(b)).or_default();
        a.done += done;
        a.total += bt.len() as i64;
        a.overdue += overdue;
        a.logged += logged.get(&b.id).copied().unwrap_or(0);
        if let Some(d) = due { if a.due.is_none_or(|x| d > x) { a.due = Some(d); } }
        a.involved |= involved;
    }
    let mut health_rows = vec![];
    for p in boards.iter().filter(|b| root_of(b) == b.id) {
        let Some(a) = agg.get(&p.id) else { continue };
        if !(scope == "all" || a.involved) { continue; }
        let n = a.total;
        let health = if a.overdue > 0 { "behind" } else {
            match a.due {
                Some(d) if n > 0 => {
                    let span = (d - p.created_at).num_milliseconds() as f64;
                    let elapsed = if span > 0.0 { ((now - p.created_at).num_milliseconds() as f64 / span * 100.0).clamp(0.0, 100.0) } else { 100.0 };
                    if (a.done as f64 / n as f64) * 100.0 < elapsed - 15.0 { "atRisk" } else { "onTrack" }
                }
                _ => "onTrack",
            }
        };
        let (cls, lbl) = match health { "behind" => ("tag-delayed", "Behind"), "atRisk" => ("tag-warning", "At risk"), _ => ("tag-done", "On track") };
        let tail = if a.overdue > 0 { format!("{} overdue", plural(a.overdue, "task", "tasks")) } else if let Some(d) = a.due { format!("due {}", d_mmm(local_date(d))) } else { "ongoing".into() };
        health_rows.push(json!({
            "id": p.id, "name": label(&p.name, &p.parent), "color": p.color,
            "line": format!("{} of {n} tasks done · {} h logged · {tail}", a.done, hrs(a.logged)),
            "pct": if n > 0 { (a.done as f64 / n as f64 * 100.0).round() as i64 } else { 0 }, "cls": cls, "label": lbl,
        }));
    }
    let open_total = total - done_n;
    // My work, each group by due date.
    for g in 0..3 {
        let mut z: Vec<(NaiveDateTime, Value)> = my_due[g].drain(..).zip(my_work[g].drain(..)).collect();
        z.sort_by_key(|x| x.0);
        my_work[g] = z.into_iter().map(|x| x.1).collect();
    }

    // ── People and time ──
    let people: Vec<(String, String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select id, name, "lastLoginAt" from "User" where id = any($1) order by name"#)
        .bind(&team_ids).fetch_all(db).await?;
    let today_entries: Vec<(NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(
        r#"select "startedAt", "endedAt", "durationSec" from "TimeEntry" where "userId" = any($1) and "startedAt" >= $2 and "startedAt" < $3 and source <> 'LEAVE'"#,
    ).bind(&team_ids).bind(midnight).bind(tomorrow).fetch_all(db).await?;
    let sec_of = |s: NaiveDateTime, e: Option<NaiveDateTime>, d: i32| if e.is_some() { d as i64 } else { (now - s).num_seconds().max(0) };
    let mut by_hour = [0i64; 10];
    let mut today_total = 0;
    for (s, e, d) in &today_entries {
        let sec = sec_of(*s, *e, *d);
        today_total += sec;
        let end = *s + Duration::seconds(sec);
        for (i, h) in by_hour.iter_mut().enumerate() {
            let hs = midnight + Duration::hours(8 + i as i64);
            let he = hs + Duration::hours(1);
            *h += ((end.min(he) - (*s).max(hs)).num_seconds()).max(0);
        }
    }
    let leave_today: i64 = leave_seconds_by_user(&state, &team_ids, today, today + Duration::days(1)).await?.values().sum();
    let leave_period = leave_seconds_by_user(&state, &team_ids, last, last + Duration::days(14)).await?;
    let day_cap = (DAY_CAPACITY_SEC * team_ids.len() as i64 - leave_today).max(0);

    let last_entries: Vec<(String, NaiveDateTime, i32, bool, String)> = sqlx::query_as(
        r#"select "userId", "startedAt", "durationSec", billable, source from "TimeEntry" where "userId" = any($1) and "startedAt" >= $2 and "startedAt" < $3 and "endedAt" is not null"#,
    ).bind(&team_ids).bind(local_midnight(last)).bind(local_midnight(cur)).fetch_all(db).await?;
    let mut per_day = [0i64; 14];
    let (mut lp_logged, mut lp_bill) = (0i64, 0i64);
    let mut by_user: HashMap<String, i64> = HashMap::new();
    for (u, s, d, bill, src) in &last_entries {
        let d = *d as i64;
        if src != "LEAVE" { *by_user.entry(u.clone()).or_insert(0) += d; }
        let idx = (local_date(*s) - last).num_days();
        if (0..14).contains(&idx) { per_day[idx as usize] += d; }
        lp_logged += d;
        if *bill { lp_bill += d; }
    }
    let sheets: Vec<(String, NaiveDateTime, String, Option<NaiveDateTime>)> = sqlx::query_as(
        r#"select "userId", "weekStart", status, "submittedAt" from "Timesheet" where "userId" = any($1) and "weekStart" >= $2 and "weekStart" < $3"#,
    ).bind(&team_ids).bind(local_midnight(last)).bind(local_midnight(cur)).fetch_all(db).await?;
    let sheet_status = |uid: &str| -> &'static str {
        let wk = |second: bool| sheets.iter().find(|s| s.0 == uid && ((local_date(s.1) >= last + Duration::days(7)) == second)).map(|s| s.2.clone()).unwrap_or_else(|| "DRAFT".into());
        combine_status(&[wk(false), wk(true)])
    };
    let statuses: Vec<&str> = team_ids.iter().map(|u| sheet_status(u)).collect();
    let approved = statuses.iter().filter(|s| **s == "APPROVED").count() as i64;
    let waiting = statuses.iter().filter(|s| **s == "SUBMITTED").count() as i64;
    let sheets_total = statuses.len() as i64;
    let lp_cap = PERIOD_CAPACITY_SEC * team_ids.len() as i64;

    // ── Live team (liveStatus) ──
    let running: Vec<(String, NaiveDateTime, Option<String>)> = sqlx::query_as(
        r#"select e."userId", e."startedAt", t.title from "TimeEntry" e left join "Task" t on t.id = e."taskId" where e."userId" = any($1) and e."endedAt" is null"#,
    ).bind(&team_ids).fetch_all(db).await?;
    let ended: Vec<(String, Option<NaiveDateTime>)> = sqlx::query_as(
        r#"select "userId", max("endedAt") from "TimeEntry" where "userId" = any($1) and "endedAt" is not null and "endedAt" <= $2 and source <> 'LEAVE' group by "userId""#,
    ).bind(&team_ids).bind(now).fetch_all(db).await?;
    let ended: HashMap<String, NaiveDateTime> = ended.into_iter().filter_map(|(u, t)| t.map(|t| (u, t))).collect();
    let mut team_now: Vec<(u8, Value)> = people.iter().map(|(id, name, login)| {
        let e = ended.get(id).copied();
        let last_active = match (e, *login) { (Some(e), Some(l)) => Some(e.max(l)), (e, l) => l.or(e) };
        if let Some(r) = running.iter().find(|r| &r.0 == id) {
            (0, json!({ "name": name, "status": "working", "since": iso(r.1), "line": r.2.clone().unwrap_or_else(|| format!("Last active {}", hhmm(now))) }))
        } else if let Some(e) = e.filter(|e| *e >= midnight && (now - *e).num_seconds() <= BREAK_WINDOW_SEC) {
            (1, json!({ "name": name, "status": "break", "since": iso(e), "ago": distance((now - e).num_seconds()), "line": format!("Last active {}", hhmm(e)) }))
        } else {
            (2, json!({ "name": name, "status": "offline", "line": last_active.map(|t| seen_line(t, today)).unwrap_or_else(|| "Not active yet".into()) }))
        }
    }).collect();
    team_now.sort_by_key(|x| x.0);
    let count = |k: u8| team_now.iter().filter(|x| x.0 == k).count() as i64;
    let (working, on_break, offline) = (count(0), count(1), count(2));

    // ── Needs your attention ──
    let mut attention: Vec<Item> = vec![];
    let signers: Vec<(String, String, String, String, bool, i32)> = sqlx::query_as(
        r#"select s.id, s.token, c.id, c.title, c.sequential, s."order" from "Signer" s join "Contract" c on c.id = s."contractId"
           where s."userId" = $1 and s.status in ('PENDING', 'VIEWED') and c.status = 'SENT'"#,
    ).bind(&me.id).fetch_all(db).await?;
    let mut sign_items = vec![];
    for (sid, token, _cid, title, sequential, _) in &signers {
        if *sequential {
            // Sequential signing: only the first unsigned signer's turn counts.
            let turn: Option<(String,)> = sqlx::query_as(r#"select id from "Signer" where "contractId" = (select "contractId" from "Signer" where id = $1) and status <> 'SIGNED' order by "order" limit 1"#)
                .bind(sid).fetch_optional(db).await?;
            if turn.map(|t| t.0) != Some(sid.clone()) { continue; }
        }
        sign_items.push(Item { kind: "sign", icon: "signature", tone: "brand", title: title.clone(), subtitle: "Waiting for your signature".into(),
            href: Some(format!("/sign/{token}")), action: Some("Sign"), primary: false });
    }
    overdue_in_scope.sort_by_key(|x| x.0);
    let overdue_items: Vec<Item> = overdue_in_scope.into_iter().take(5).map(|x| x.1).collect();
    due_soon.sort_by_key(|x| x.0);
    let name_of: HashMap<&str, &str> = people.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
    let soon_items: Vec<Item> = due_soon.iter().take(2).map(|(d, tid, title, bid, a)| {
        let days = (local_date(*d) - today).num_days();
        let left = if days == 0 { "due today".to_string() } else { format!("{} left", plural(days, "day", "days")) };
        Item { kind: "due", icon: "calendar", tone: "brand", title: title.clone(), href: Some(format!("/boards/{bid}?task={tid}")), action: Some("Open"), primary: false,
            subtitle: if scope == "me" { format!("Due {} · {left}", d_mmm(local_date(*d))) } else { format!("{} · due {}", name_of.get(a.as_str()).unwrap_or(&""), d_mmm(local_date(*d))) } }
    }).collect();
    let manager_name: Option<(Option<String>,)> = sqlx::query_as(r#"select m.name from "User" u left join "User" m on m.id = u."managerId" where u.id = $1"#).bind(&me.id).fetch_optional(db).await?;
    let manager_name = manager_name.and_then(|r| r.0);
    if manager {
        if admin {
            if let Some(it) = forecast_item(&state, now).await? { attention.push(it); }
            attention.extend(sign_items.iter().cloned());
        }
        let reviewable = reviewable_ids(&state, &me).await?;
        let names: Vec<(String,)> = sqlx::query_as(
            r#"select u.name from "User" u where u.id = any($1) and exists (select 1 from "Timesheet" s where s."userId" = u.id and s.status = 'SUBMITTED') order by u.name"#,
        ).bind(&reviewable).fetch_all(db).await?;
        if !names.is_empty() {
            let n = names.len();
            let shown: Vec<String> = names.iter().take(3).map(|x| x.0.clone()).collect();
            attention.push(Item { kind: "timesheets", icon: "clock", tone: "brand", href: Some("/timesheet?tab=approvals".into()), action: Some("Review"), primary: false,
                title: format!("{} {}", plural(n as i64, "timesheet", "timesheets"), if admin { "waiting" } else { "to approve" }),
                subtitle: format!("{}{} · payroll runs {}", shown.join(", "), if n > 3 { format!(" +{}", n - 3) } else { String::new() }, d_mmm(pay_date)) });
        }
        let (leave_waiting,): (i64,) = sqlx::query_as(r#"select count(*) from "TimeOff" where status = 'PENDING' and "userId" = any($1) and ($2 or "managerApprovedAt" is null)"#)
            .bind(&reviewable).bind(admin).fetch_one(db).await?;
        if leave_waiting > 0 {
            attention.push(Item { kind: "timeoff", icon: "clock", tone: "brand", title: format!("{} to approve", plural(leave_waiting, "time off request", "time off requests")),
                subtitle: "Review in Times → Approvals".into(), href: Some("/timesheet?tab=approvals".into()), action: Some("Review"), primary: false });
        }
        if scope == "team" { attention.extend(sign_items.iter().cloned()); }
        attention.extend(overdue_items.iter().cloned());
        if scope == "team" { attention.extend(soon_items.iter().cloned()); }
        // Owners: until the Setup guide is done, its next step leads the list.
        if admin {
            let (done, total, next) = setup_guide(&state, &me, now).await?;
            if done < total {
                attention.insert(0, Item { kind: "setup", icon: "calendar", tone: "brand", href: Some("/settings/setup".into()), action: Some("Continue setup"), primary: false,
                    title: format!("Set up your workspace · {done} of {total} done"), subtitle: next.map(|n| format!("Next: {n}")).unwrap_or_else(|| "A few steps left".into()) });
            }
        }
        for (i, a) in attention.iter_mut().enumerate() {
            a.primary = if admin { matches!(a.kind, "setup" | "forecast" | "sign") } else { i == 0 };
        }
    } else {
        attention.extend(overdue_items.iter().cloned());
        attention.extend(soon_items.iter().take(1).cloned());
        let mgr = manager_name.clone().unwrap_or_else(|| "an owner".into());
        match sheet_status(&me.id) {
            "SUBMITTED" => attention.push(Item { kind: "sheet", icon: "clock", tone: "brand", title: format!("Timesheet {last_range}"),
                subtitle: format!("{} h submitted · waiting for {mgr}", h1(lp_logged)), href: None, action: None, primary: false }),
            "REJECTED" => attention.push(Item { kind: "sheet", icon: "clock", tone: "delayed", title: format!("Timesheet {last_range} was sent back"),
                subtitle: format!("Fix it and submit again before payroll on {}", d_mmm(pay_date)), href: Some("/timesheet".into()), action: Some("Open"), primary: false }),
            "DRAFT" if lp_logged > 0 => attention.push(Item { kind: "sheet", icon: "clock", tone: if pay_date < today { "delayed" } else { "brand" },
                title: format!("Timesheet {last_range} is not submitted"),
                subtitle: if pay_date < today { format!("{} h logged · pay day was {}", h1(lp_logged), d_mmm(pay_date)) } else { format!("{} h logged · submit it before payroll on {}", h1(lp_logged), d_mmm(pay_date)) },
                href: Some(format!("/timesheet?tab=sheet&week={last}&view=period")), action: Some("Submit"), primary: true }),
            _ => {}
        }
        // Something to sign comes first.
        for (i, s) in sign_items.iter().enumerate() { attention.insert(i, s.clone()); }
    }

    // ── Header and sections ──
    let local_now = Local.from_utc_datetime(&now);
    let hour = local_now.hour();
    let greeting = if hour < 12 { "Good morning" } else if hour < 18 { "Good afternoon" } else { "Good evening" };
    let first = me.name.split_whitespace().next().unwrap_or(&me.name).to_string();
    let date_line = local_now.format("%A, %-d %B %Y").to_string();
    let (projects_count,): (i64,) = sqlx::query_as(&format!(r#"select count(*) from "Board" b where b."archivedAt" is null and b."parentBoardId" is null and {VISIBLE}"#))
        .bind(&me.id).bind(manager).fetch_one(db).await?;
    let people_count = team_ids.len() as i64;
    let paid = if pay_date < today { "paid" } else { "pays" };

    let (hmax, hticks) = hour_scale(*by_hour.iter().max().unwrap_or(&0));
    let now_hour = hour as i64;
    let hours_today = |cap_label: String| json!({
        "total": h1(today_total),
        "caption": format!("{}% of {cap_label}", if day_cap > 0 { (today_total as f64 / day_cap as f64 * 100.0).round() as i64 } else { 0 }),
        "bars": bars(by_hour.to_vec(), (8..18).map(|h| (h.to_string(), String::new())).collect(), (8..18).position(|h| h == now_hour), hmax, hticks.clone()),
    });
    let task_counts = json!({ "todo": todo, "inProgress": in_progress, "done": done_n, "overdue": overdue_n, "total": total, "openTotal": open_total });
    let health_n = health_rows.len() as i64;
    let attention: Vec<Value> = attention.iter().map(Item::json).collect();
    let summary = json!({
        "sub": format!("{last_range} · {paid} {}", d_mmm(pay_date)),
        "logged": format!("{} h", hrs(lp_logged)), "loggedPct": pct(lp_logged, lp_cap),
        "loggedCaption": format!("{}% of {} h capacity", pct(lp_logged, lp_cap).round(), hrs(lp_cap)),
        "billable": format!("{} h", hrs(lp_bill)), "billablePct": pct(lp_bill, lp_logged),
        "billableCaption": format!("{}% of hours logged", pct(lp_bill, lp_logged).round()),
        "approved": approved, "waiting": waiting, "total": sheets_total,
        "approvedPct": pct(approved, sheets_total), "waitingPct": pct(waiting, sheets_total),
    });

    if scope == "me" {
        return member(&state, &me, now, json!({
            "title": format!("{greeting}, {first}"), "sub": format!("{date_line} · your time, tasks and timesheet"),
            "attention": attention, "taskCounts": task_counts, "boardHealth": health_rows,
            "upNext": my_work.iter().flatten().cloned().chain({ my_later.sort_by_key(|x| (x.0, x.1)); my_later.iter().map(|x| x.2.clone()) }).take(5).collect::<Vec<_>>(),
            "hoursToday": hours_today("8 h day".into()),
        }), (last, lp_logged, lp_bill, sheet_status(&me.id), manager_name, sheets.iter().filter_map(|s| s.3).max())).await;
    }

    // Hours per day of the last period, against one person-day of capacity per person.
    let people_n = (lp_cap as f64 / PERIOD_CAPACITY_SEC as f64).round().max(1.0) as i64;
    let cap_day = people_n * 8 * 3600;
    let max = ceil_to((cap_day.max(*per_day.iter().max().unwrap_or(&0))) as f64 * 1.1, 3.0 * 3600.0);
    let max_h = (max / 3600.0).round() as i64;
    let mut per_day_bars = bars(per_day.to_vec(),
        (0..14).map(|i| { let d = last + Duration::days(i); (d.format("%a").to_string(), d.day().to_string()) }).collect(), None, max,
        vec![format!("{max_h} h"), format!("{} h", (max_h as f64 * 2.0 / 3.0).round()), format!("{} h", (max_h as f64 / 3.0).round()), "0 h".into()]);
    per_day_bars["cap"] = json!(cap_day);
    per_day_bars["capLabel"] = json!(format!("capacity {} h", hrs(cap_day)));
    per_day_bars["peak"] = json!(true);

    let workload: Vec<Value> = people.iter().map(|(id, name, _)| {
        let sec = by_user.get(id).copied().unwrap_or(0);
        let cap = (PERIOD_CAPACITY_SEC - leave_period.get(id).copied().unwrap_or(0)).max(0);
        json!({ "name": name, "pct": pct(sec, cap), "line": format!("{} / {} h", h1(sec), hrs(cap)), "pctLabel": format!("{}%", pct(sec, cap).round()) })
    }).collect();
    let team_label = if admin { n_of(people_count, "person", "people") } else { format!("Your team of {people_count}") };
    Ok(Json(json!({
        "scope": scope,
        "title": format!("{greeting}, {first}"),
        "sub": format!("{date_line} · {}", if admin {
            format!("{} and {}", all_of(projects_count, "project", "projects"), all_of(people_count, "person", "people"))
        } else {
            format!("your team of {people_count} and {} you manage", n_of(health_n, "project", "projects"))
        }),
        "exportHref": format!("/api/timesheet/export?period={}&scope=all", last.format("%Y-%m-%d")),
        "attention": attention,
        "todaySub": if admin { "Live · updates every 30 seconds" } else { "Your team · live" },
        "teamStatus": { "working": working, "onBreak": on_break, "offline": offline, "total": people_count, "sub": format!("{team_label} · live") },
        "hoursToday": hours_today(format!("{} h day", hrs(day_cap))),
        "tasksSub": format!("{} · {} tasks", if admin { format!("All {projects_count} projects") } else { format!("Your {health_n} projects") }, total),
        "taskCounts": task_counts,
        "lastSub": format!("{last_range} · {}", if admin { format!("{paid} {}", d_mmm(pay_date)) } else { "your team".into() }),
        "perDay": { "sub": format!("{} · {last_range}", if admin { "Team total" } else { "Your team" }), "bars": per_day_bars },
        "summary": summary,
        "boardHealth": health_rows,
        "healthSub": format!("{} · hours from {last_range}", if admin { "Tasks done per project" } else { "Projects you manage" }),
        "workload": workload,
        "workloadSub": if admin { format!("Hours logged {last_range} vs 80 h capacity") } else { format!("Your team · {last_range} vs 80 h capacity") },
        "myWork": { "overdue": my_work[0], "today": my_work[1], "thisWeek": my_work[2] },
        "teamNow": team_now.into_iter().map(|x| x.1).collect::<Vec<_>>(),
        "teamNowSub": if admin { format!("{working} working · {on_break} on break · {offline} offline") } else { "Only people assigned to you".into() },
    })))
}

/// MemberDashboard: this pay period's weekdays, today, last period with its timesheet status.
async fn member(state: &Shared, me: &Me, now: NaiveDateTime, mut out: Value,
    (last, logged, bill, status, mgr, submitted): (NaiveDate, i64, i64, &str, Option<String>, Option<NaiveDateTime>)) -> ApiResult<Value> {
    let today = local_date(now);
    let p = period_start(today);
    let rows: Vec<(NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(
        r#"select "startedAt", "endedAt", "durationSec" from "TimeEntry" where "userId" = $1 and "startedAt" >= $2 and "startedAt" < $3"#,
    ).bind(&me.id).bind(local_midnight(p)).bind(local_midnight(p + Duration::days(14))).fetch_all(&state.db).await?;
    let mut per_day = [0i64; 14];
    for (s, e, d) in rows {
        let i = (local_date(s) - p).num_days();
        if (0..14).contains(&i) { per_day[i as usize] += if e.is_some() { d as i64 } else { (now - s).num_seconds().max(0) }; }
    }
    let weekdays = [0i64, 1, 2, 3, 4, 7, 8, 9, 10, 11];
    let period_sec: i64 = per_day.iter().sum();
    let today_idx = (today - p).num_days();
    let due = d_mmm(p + Duration::days(13));
    let period_range = format!("{} – {due}", d_mmm(p));
    let pay = last + Duration::days(18);
    let (subk,): (bool,) = sqlx::query_as(r#"select exists(select 1 from "Subcontractor" where "userId" = $1 and "endedAt" is null)"#).bind(&me.id).fetch_one(&state.db).await?;
    let mgr = mgr.unwrap_or_else(|| "your manager".into());
    let (cls, lbl) = match status { "APPROVED" => ("tag-done", "Approved"), "SUBMITTED" => ("tag-warning", "Waiting"), _ => ("tag-new", "Not submitted") };
    let paid = if pay < today { "paid" } else { "pays" };
    let note = if subk {
        match status {
            "APPROVED" => "Approved · invoice it from Invoices".to_string(),
            "SUBMITTED" => format!("Submitted · {mgr} approves it, then you invoice it"),
            _ => "Not submitted yet · submit it, then invoice the approved time".to_string(),
        }
    } else {
        match status {
            "APPROVED" => format!("Approved · {paid} {}", d_mmm(pay)),
            "SUBMITTED" => format!("Submitted{} · {mgr} approves before payroll on {}", submitted.map(|s| format!(" {}", d_mmm(local_date(s)))).unwrap_or_default(), d_mmm(pay)),
            _ if pay < today => format!("Not submitted yet · pay day was {}", d_mmm(pay)),
            _ => format!("Not submitted yet · pays {}", d_mmm(pay)),
        }
    };
    let non = logged - bill;
    let share = |n: i64| if logged > 0 { (n as f64 / logged as f64 * 100.0).round() as i64 } else { 0 };
    let cap = PERIOD_CAPACITY_SEC as f64;
    out["scope"] = json!("me");
    out["timeSub"] = json!(format!("Pay period {period_range} · timesheet due {due}"));
    out["thisPeriod"] = json!({
        "sub": format!("{period_range} · due {due}"), "week": format!("Week {} of 2", if today_idx >= 7 { 2 } else { 1 }),
        "value": h1(period_sec), "fill": (period_sec as f64 / cap * 100.0).min(100.0),
        "bars": bars(weekdays.iter().map(|i| per_day[*i as usize]).collect(),
            weekdays.iter().map(|i| { let d = p + Duration::days(*i); (d.format("%a").to_string()[..1].to_string(), d.day().to_string()) }).collect(),
            weekdays.iter().position(|i| *i == today_idx), 8.0 * 3600.0, vec!["8 h".into(), "4 h".into(), "0 h".into()]),
    });
    out["lastPeriod"] = json!({
        "sub": range(last, last + Duration::days(13)), "cls": cls, "label": lbl, "value": h1(logged),
        "caption": format!("{}% of 80 h", (logged as f64 / cap * 100.0).round()), "hours": hrs(logged),
        "billFill": (bill as f64 / cap * 100.0).min(100.0), "nonFill": (non as f64 / cap * 100.0).min(100.0),
        "billLine": format!("{} h · {}%", h1(bill), share(bill)), "nonLine": format!("{} h · {}%", h1(non), share(non)), "note": note,
        "href": (!matches!(status, "APPROVED" | "SUBMITTED")).then(|| format!("/timesheet?tab=sheet&week={last}&view=period")),
    });
    out["tasksSub"] = json!(format!("Assigned to you · {} tasks", out["taskCounts"]["total"]));
    Ok(Json(out))
}

/// The project whose budget is in the most trouble (getPortfolio().worst), with a project's boards added up under it.
async fn forecast_item(state: &Shared, now: NaiveDateTime) -> Result<Option<Item>, ApiError> {
    type R = (String, String, i32, i64, i64, i64);
    let rows: Vec<R> = sqlx::query_as(
        r#"with proj as (select id, name, "budgetHours" from "Board" where "parentBoardId" is null and "archivedAt" is null and "budgetHours" is not null and "budgetHours" > 0),
           scope as (select p.id as pid, p.id as bid from proj p union all select b."parentBoardId", b.id from "Board" b where b."archivedAt" is null and b."parentBoardId" in (select id from proj)),
           lastcol as (select distinct on ("boardId") "boardId", id from "Column" order by "boardId", position desc),
           t as (select sc.pid, t.id, (t."columnId" = lc.id) as done from scope sc join "Task" t on t."boardId" = sc.bid and t."archivedAt" is null left join lastcol lc on lc."boardId" = t."boardId")
           select p.id, p.name, p."budgetHours",
             (select count(*) from t where t.pid = p.id), (select count(*) from t where t.pid = p.id and t.done),
             coalesce((select sum(case when e."endedAt" is null then greatest(0, extract(epoch from ($1 - e."startedAt"))::bigint) else e."durationSec" end)
                       from "TimeEntry" e where e."taskId" in (select id from t where t.pid = p.id)), 0)::bigint
           from proj p"#,
    ).bind(now).fetch_all(&state.db).await?;
    let worst = rows.into_iter().filter_map(|(_, name, budget, total, done, sec)| {
        let progress = if total > 0 { done as f64 / total as f64 } else { 0.0 };
        if progress <= 0.05 { return None; }
        let f = sec as f64 / 3600.0 / progress;
        (f > budget as f64).then_some((name, budget, f))
    }).max_by(|a, b| (a.2 / a.1 as f64).total_cmp(&(b.2 / b.1 as f64)));
    Ok(worst.map(|(name, budget, f)| Item {
        kind: "forecast", icon: "clock", tone: "warning", title: format!("✦ {} may overrun", name.split(" — ").next().unwrap_or(&name)),
        subtitle: format!("Forecast {} h vs {budget} h budget · {}% over", f.round(), ((f / budget as f64 - 1.0) * 100.0).round()),
        href: Some("/boards/portfolio".into()), action: Some("Review"), primary: false,
    }))
}

/// getSetupGuide: eight counted steps (single sign-on is optional), done count and the next step's title.
async fn setup_guide(state: &Shared, me: &Me, now: NaiveDateTime) -> Result<(i64, i64, Option<&'static str>), ApiError> {
    let db = &state.db;
    let people: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, role, "managerId" from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?;
    let ids: Vec<String> = people.iter().map(|p| p.0.clone()).collect();
    let (with_rate,): (i64,) = sqlx::query_as(r#"select count(distinct "userId") from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2"#).bind(&ids).bind(now).fetch_one(db).await?;
    let setting = |k: &'static str| async move {
        sqlx::query_as::<_, (i64,)>(r#"select count(*) from "WorkspaceSetting" where key = $1"#).bind(k).fetch_one(db).await.map(|r| r.0 > 0)
    };
    let rules = setting("approvalRules").await?;
    let invoicing = setting("invoicing").await?;
    let (notify,): (i64,) = sqlx::query_as(r#"select count(*) from "NotificationSettings" where "userId" = $1"#).bind(&me.id).fetch_one(db).await?;
    let (clients,): (i64,) = sqlx::query_as(r#"select count(*) from "Client""#).fetch_one(db).await?;
    let managers = people.iter().filter(|p| p.1 == "MANAGER").count();
    let members: Vec<_> = people.iter().filter(|p| p.1 == "MEMBER").collect();
    let with_mgr = members.iter().filter(|m| m.2.is_some()).count();
    let steps = [
        ("Company & timezone", true),
        ("Invite your team", people.len() > 1),
        ("Roles & permissions", managers > 0),
        ("Hourly rates & pay periods", !people.is_empty() && with_rate as usize == people.len()),
        ("Approval rules", rules || (!members.is_empty() && with_mgr == members.len())),
        ("Invoicing & VAT", invoicing),
        ("Notifications", notify > 0),
        ("Add your first client", clients > 0),
    ];
    Ok((steps.iter().filter(|s| s.1).count() as i64, steps.len() as i64, steps.iter().find(|s| !s.1).map(|s| s.0)))
}
