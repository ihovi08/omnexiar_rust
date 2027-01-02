//! Times → Reports (src/components/timesheet/ReportsTab.tsx, insights/ReportControls.tsx, timesheet/ShareReport.tsx,
//! getTimesReport in src/lib/times-report.ts, settings in src/lib/times-report-config.ts, saveTimesReport /
//! deleteTimesReport in src/lib/actions/time-reports.ts, shareReportToPortal in src/lib/actions/report-sharing.ts and
//! the CSV in src/app/api/reports/export/route.ts).
//! Scope: admins see everyone, managers themselves + their reports, everyone else themselves.
//! Money (billable value at client rates, labour cost at pay rates, margin) only for Admin and Finance.
//! Projects › Boards: time on a board counts toward its project. The projects table has one row per project, measured
//! against the project's budget, and a board without its own billing uses its project's. Picking a project in the
//! Board filter includes all of its boards.
//! Not ported: the save rate limit (30 an hour).
use crate::boards::VISIBLE;
use crate::shared::{audit, local_date, local_midnight, period_start, time_rules, week_start};
use crate::team::scope_user_ids;
use crate::times::{iso, require_module};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

const H: f64 = 3600.0;
const PAGE: usize = 50;
const RANGES: [(&str, &str); 4] = [("this-period", "This pay period"), ("last-period", "Last pay period"), ("this-month", "This month"), ("last-30", "Last 30 days")];
const APPROVALS: [(&str, &str); 5] = [("all", "Any approval"), ("approved-submitted", "Approved + submitted"), ("approved", "Approved"), ("submitted", "Submitted"), ("draft", "Not submitted")];
const INVOICE: [(&str, &str); 3] = [("all", "Any invoice"), ("not", "Not invoiced"), ("invoiced", "Invoiced")];
const BILLABLE: [(&str, &str); 3] = [("all", "Billable + non-billable"), ("billable", "Billable only"), ("non", "Non-billable only")];

fn label_of(list: &[(&str, &str)], k: &str) -> String { list.iter().find(|x| x.0 == k).map(|x| x.1.to_string()).unwrap_or_else(|| k.to_string()) }
fn pick(list: &[(&str, &str)], v: Option<&str>, def: &str) -> String { v.filter(|v| list.iter().any(|x| x.0 == *v)).unwrap_or(def).to_string() }
fn id_opt(v: Option<String>) -> Option<String> { v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.len() <= 40) }
fn can_see_pay(me: &Me) -> bool { me.role == "ADMIN" || me.role == "FINANCE" }

/// formatHM
fn hm(sec: i64) -> String {
    let m = (sec.max(0) + 30) / 60;
    format!("{}:{:02}", m / 60, m % 60)
}
fn group3(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}
/// Intl.NumberFormat("en-GB", { style: "currency", maximumFractionDigits: 0 }).
fn fmt_money(cents: i64, cur: &str) -> String {
    let v = (cents as f64 / 100.0).round() as i64;
    let n = group3(v.abs());
    let body = match cur { "GBP" => format!("£{n}"), "EUR" => format!("€{n}"), "USD" => format!("US${n}"), c => format!("{c}\u{a0}{n}") };
    if v < 0 { format!("-{body}") } else { body }
}
fn pct_of(a: f64, b: f64) -> i64 { if b != 0.0 { (a / b * 100.0).round() as i64 } else { 0 } }
fn d_range(a: NaiveDate, b: NaiveDate) -> String {
    let left = if a.month() == b.month() { a.format("%-d").to_string() } else { a.format("%-d %b").to_string() };
    format!("{left} – {}", b.format("%-d %b"))
}
fn add_month(d: NaiveDate) -> NaiveDate {
    let m0 = d.year() * 12 + d.month0() as i32 + 1;
    NaiveDate::from_ymd_opt(m0.div_euclid(12), m0.rem_euclid(12) as u32 + 1, 1).unwrap()
}
/// reportRange: [from, to) in local days.
fn range_of(range: &str, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let p = period_start(today);
    match range {
        "this-period" => (p, p + Duration::days(14)),
        "last-30" => { let to = today + Duration::days(1); (to - Duration::days(30), to) }
        "this-month" => { let f = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap(); (f, add_month(f)) }
        _ => (p - Duration::days(14), p),
    }
}

// ───────────── Report settings (times-report-config.ts) ─────────────

/// Saved as JSON in SavedReport.config ({ v: 2, … }), the same shape the Next app reads.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Cfg {
    v: u8,
    view: String,
    range: String,
    user_id: Option<String>,
    client_id: Option<String>,
    board_id: Option<String>,
    approval: String,
    invoice: String,
    billable: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RawCfg {
    view: Option<String>,
    range: Option<String>,
    user_id: Option<String>,
    client_id: Option<String>,
    board_id: Option<String>,
    approval: Option<String>,
    invoice: Option<String>,
    billable: Option<String>,
}

impl Cfg {
    fn from_raw(r: RawCfg) -> Self {
        Cfg {
            v: 2,
            view: if r.view.as_deref() == Some("detailed") { "detailed" } else { "summary" }.into(),
            range: pick(&RANGES, r.range.as_deref(), "this-period"),
            user_id: id_opt(r.user_id),
            client_id: id_opt(r.client_id),
            board_id: id_opt(r.board_id),
            approval: pick(&APPROVALS, r.approval.as_deref(), "all"),
            invoice: pick(&INVOICE, r.invoice.as_deref(), "all"),
            billable: pick(&BILLABLE, r.billable.as_deref(), "all"),
        }
    }
    /// reportToQuery: defaults are left out so URLs stay short.
    fn query(&self, view: &str) -> String {
        let mut q: Vec<String> = vec![];
        if view != "summary" { q.push(format!("view={view}")); }
        if self.range != "this-period" { q.push(format!("range={}", self.range)); }
        if let Some(v) = &self.user_id { q.push(format!("person={v}")); }
        if let Some(v) = &self.client_id { q.push(format!("client={v}")); }
        if let Some(v) = &self.board_id { q.push(format!("board={v}")); }
        if self.approval != "all" { q.push(format!("approval={}", self.approval)); }
        if self.invoice != "all" { q.push(format!("invoice={}", self.invoice)); }
        if self.billable != "all" { q.push(format!("billable={}", self.billable)); }
        q.join("&")
    }
}

/// parseSaved: v2 settings, or the old Reports builder format ({ measure, groupBy, range, boardId }).
fn parse_saved(json: &str) -> Option<Cfg> {
    let raw: Value = serde_json::from_str(json).ok()?;
    if raw.get("v").and_then(|v| v.as_i64()) == Some(2) {
        return serde_json::from_value::<RawCfg>(raw).ok().map(Cfg::from_raw);
    }
    let range = raw.get("range").and_then(|v| v.as_str()).filter(|r| RANGES.iter().any(|x| x.0 == *r)).unwrap_or("last-period");
    Some(Cfg::from_raw(RawCfg { range: Some(range.into()), board_id: raw.get("boardId").and_then(|v| v.as_str()).map(String::from), ..Default::default() }))
}

#[derive(Deserialize, Default)]
pub struct RepQuery {
    view: Option<String>,
    range: Option<String>,
    person: Option<String>,
    client: Option<String>,
    board: Option<String>,
    approval: Option<String>,
    invoice: Option<String>,
    billable: Option<String>,
    page: Option<String>,
    sort: Option<String>,
    wk: Option<String>,
    format: Option<String>,
}
impl RepQuery {
    fn cfg(&self) -> Cfg {
        Cfg::from_raw(RawCfg {
            view: self.view.clone(), range: self.range.clone(), user_id: self.person.clone(), client_id: self.client.clone(), board_id: self.board.clone(),
            approval: self.approval.clone(), invoice: self.invoice.clone(), billable: self.billable.clone(),
        })
    }
}

// ───────────── Read model (times-report.ts load) ─────────────

#[derive(sqlx::FromRow)]
struct ERow {
    id: String,
    user_id: String,
    started_at: NaiveDateTime,
    ended_at: Option<NaiveDateTime>,
    duration_sec: i32,
    billable: bool,
    note: Option<String>,
    source: String,
    task_id: Option<String>,
    task_title: Option<String>,
    board_name: Option<String>,
    board_color: Option<String>,
    board_parent: Option<String>,
    project_id: Option<String>,
    project_name: Option<String>,
    project_color: Option<String>,
    client_id: Option<String>,
    billing: Option<String>,
    client_currency: Option<String>,
    client_label: Option<String>,
}
impl ERow {
    /// "Project › Board" for a board inside a project.
    fn board_label(&self) -> Option<String> {
        let b = self.board_name.clone()?;
        Some(match (&self.board_parent, &self.project_name) { (Some(_), Some(p)) => format!("{p} › {b}"), _ => b })
    }
}

struct Row {
    e: ERow,
    sec: i64,
    approval: String,
    invoice: Option<(String, String)>,
    value: Option<i64>,
    cost: Option<i64>,
}

struct Loaded {
    rows: Vec<Row>,
    users: Vec<(String, String)>,
    money: bool,
    currency: String,
}

const ENTRY_SQL: &str = r#"
select e.id, e."userId" as user_id, e."startedAt" as started_at, e."endedAt" as ended_at, e."durationSec" as duration_sec, e.billable, e.note, e.source,
  t.id as task_id, t.title as task_title, b.id as board_id, b.name as board_name, b.color as board_color, b."parentBoardId" as board_parent,
  p.id as project_id, p.name as project_name, p.color as project_color,
  f."clientId" as client_id, f.billing, c.currency as client_currency, coalesce(c.name, b.client, p.client) as client_label
from "TimeEntry" e
left join "Task" t on t.id = e."taskId"
left join "Board" b on b.id = t."boardId"
left join "Board" p on p.id = coalesce(b."parentBoardId", b.id)
left join lateral (select x."clientId", x.billing from "BoardFinance" x where x."boardId" = b.id or x."boardId" = p.id order by (x."boardId" = b.id) desc limit 1) f on true
left join "Client" c on c.id = f."clientId"
where e."userId" = any($1) and e."startedAt" >= $2 and e."startedAt" < $3
  and ($4::text is null or b.id = $4 or p.id = $4)
  and ($5::text is null or f."clientId" = $5)
  and ($6 = 'all' or e.billable = ($6 = 'billable'))
order by e."startedAt" desc"#;

async fn load(state: &Shared, me: &Me, cfg: &Cfg, from: NaiveDate, to: NaiveDate) -> Result<Loaded, ApiError> {
    let now = util::now();
    let scope = scope_user_ids(state, me).await?;
    let ids: Vec<String> = match &cfg.user_id { Some(u) => scope.into_iter().filter(|x| x == u).collect(), None => scope };
    let money = can_see_pay(me);
    let entries: Vec<ERow> = sqlx::query_as(ENTRY_SQL)
        .bind(&ids).bind(local_midnight(from)).bind(local_midnight(to)).bind(&cfg.board_id).bind(&cfg.client_id).bind(&cfg.billable)
        .fetch_all(&state.db).await?;
    // Approval status of each entry = its week's timesheet row.
    let wk = |d: NaiveDateTime| local_midnight(week_start(local_date(d)));
    let sheets: Vec<(String, NaiveDateTime, String)> = sqlx::query_as(
        r#"select "userId", "weekStart", status from "Timesheet" where "userId" = any($1) and "weekStart" >= $2 and "weekStart" < $3"#,
    ).bind(&ids).bind(local_midnight(week_start(from))).bind(local_midnight(to)).fetch_all(&state.db).await?;
    let status: HashMap<(String, NaiveDateTime), String> = sheets.into_iter().map(|(u, w, s)| ((u, w), s)).collect();
    let mut invoiced: HashMap<String, (String, String)> = HashMap::new();
    if money && !entries.is_empty() {
        let eids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            r#"select ie."timeEntryId", i.id, i.number from "InvoicedEntry" ie join "Invoice" i on i.id = ie."invoiceId" where ie."timeEntryId" = any($1)"#,
        ).bind(&eids).fetch_all(&state.db).await?;
        invoiced = rows.into_iter().map(|(e, i, n)| (e, (i, n))).collect();
    }
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1) order by name"#).bind(&ids).fetch_all(&state.db).await?;
    let mut rates: HashMap<String, (i32, String)> = HashMap::new();
    let mut bill: HashMap<(String, String), i32> = HashMap::new();
    if money {
        let r: Vec<(String, i32, String)> = sqlx::query_as(
            r#"select distinct on ("userId") "userId", "rateCents", currency from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2
               order by "userId", "effectiveFrom" desc, "createdAt" desc"#,
        ).bind(&ids).bind(local_midnight(to - Duration::days(1))).fetch_all(&state.db).await?;
        rates = r.into_iter().map(|(u, c, cur)| (u, (c, cur))).collect();
        let b: Vec<(String, Option<String>, i32)> = sqlx::query_as(r#"select "clientId", "userId", "billRateCents" from "ClientRate" where "userId" = any($1)"#)
            .bind(&ids).fetch_all(&state.db).await?;
        bill = b.into_iter().filter_map(|(c, u, r)| u.map(|u| ((c, u), r))).collect();
    }
    let mut currency = "GBP".to_string();
    let mut rows = vec![];
    for e in entries {
        let approval = status.get(&(e.user_id.clone(), wk(e.started_at))).cloned().unwrap_or_else(|| "DRAFT".into());
        let inv = invoiced.get(&e.id).cloned();
        let keep = match cfg.approval.as_str() {
            "approved-submitted" => approval == "APPROVED" || approval == "SUBMITTED",
            "approved" => approval == "APPROVED",
            "submitted" => approval == "SUBMITTED",
            "draft" => approval != "APPROVED" && approval != "SUBMITTED",
            _ => true,
        } && !(money && cfg.invoice == "not" && inv.is_some())
            && !(money && cfg.invoice == "invoiced" && inv.is_none());
        if !keep { continue; }
        let sec = if e.ended_at.is_some() { e.duration_sec as i64 } else { (now - e.started_at).num_seconds().max(0) };
        let br = e.client_id.as_ref().and_then(|c| bill.get(&(c.clone(), e.user_id.clone()))).copied();
        let hourly = !matches!(e.billing.as_deref(), Some("FIXED") | Some("MILESTONE"));
        let value = money.then(|| match br { Some(br) if e.billable && hourly => (sec as f64 / H * br as f64).round() as i64, _ => 0 });
        let rate = rates.get(&e.user_id);
        if let Some(r) = rate { currency = r.1.clone(); }
        if let Some(c) = &e.client_currency { currency = c.clone(); }
        let cost = money.then(|| rate.map(|r| (sec as f64 / H * r.0 as f64).round() as i64).unwrap_or(0));
        rows.push(Row { e, sec, approval, invoice: inv, value, cost });
    }
    Ok(Loaded { rows, users, money, currency })
}

fn subtitle(view: &str, money: bool) -> &'static str {
    match view {
        "detailed" => if money { "Every entry with its approval and invoice status." } else { "Every entry with its approval status." },
        "saved" => "Reports you saved — open them any time with the same filters.",
        _ => if money { "Time, value, cost and margin for the pay period." } else { "Time and billable hours for the pay period." },
    }
}

fn approval_chip(s: &str) -> (&'static str, &'static str) {
    match s { "APPROVED" => ("Approved", "green"), "SUBMITTED" => ("Submitted", "amber"), "REJECTED" => ("Sent back", "red"), _ => ("Draft", "muted") }
}

/// shareOrgsFor: client organisations whose portal access hasn't ended (owners, managers and finance only).
async fn share_orgs(state: &Shared, me: &Me) -> Result<Vec<Value>, ApiError> {
    if !["ADMIN", "MANAGER", "FINANCE"].contains(&me.role.as_str()) { return Ok(vec![]); }
    let rows: Vec<(String, String, Vec<String>)> = sqlx::query_as(
        r#"select o.id, o.name, coalesce(array_agg(u.name order by u.name) filter (where u.id is not null), '{}')
           from "ClientOrg" o left join "User" u on u."clientOrgId" = o.id and u.active
           where o."accessEndsAt" is null or o."accessEndsAt" > $1 group by o.id, o.name order by o.name"#,
    ).bind(util::now()).fetch_all(&state.db).await?;
    Ok(rows.into_iter().map(|(id, name, people)| json!({ "id": id, "name": name, "people": people })).collect())
}

// ───────────── GET /api/times/reports ─────────────

pub async fn report(State(state): State<Shared>, me: Me, Query(q): Query<RepQuery>) -> ApiResult<Value> {
    require_module(&state).await?;
    let view = match q.view.as_deref() { Some("detailed") => "detailed", Some("saved") => "saved", _ => "summary" };
    let cfg = q.cfg();
    let money = can_see_pay(&me);
    let now = util::now();
    let today = local_date(now);
    let scope = scope_user_ids(&state, &me).await?;
    let people: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1) order by name"#).bind(&scope).fetch_all(&state.db).await?;
    let clients: Vec<(String, String)> = sqlx::query_as(
        r#"select c.id, c.name from "Client" c where exists (select 1 from "BoardFinance" f where f."clientId" = c.id) order by c.name"#,
    ).fetch_all(&state.db).await?;
    // Boards I can see, grouped under their project.
    let all_boards: Vec<(String, String, Option<String>)> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b."parentBoardId" from "Board" b where b."archivedAt" is null and {VISIBLE} order by b.position, b.name"#
    )).bind(&me.id).bind(me.privileged()).fetch_all(&state.db).await?;
    let mut groups: Vec<Value> = vec![];
    let mut board_name: HashMap<String, String> = HashMap::new();
    let tops: Vec<&(String, String, Option<String>)> = all_boards.iter()
        .filter(|b| b.2.as_ref().is_none_or(|p| !all_boards.iter().any(|x| &x.0 == p))).collect();
    for (id, name, _) in tops {
        let kids: Vec<Value> = all_boards.iter().filter(|b| b.2.as_deref() == Some(id.as_str())).map(|b| {
            board_name.insert(b.0.clone(), format!("{name} › {}", b.1));
            json!({ "id": b.0, "name": b.1 })
        }).collect();
        board_name.insert(id.clone(), name.clone());
        groups.push(json!({ "id": id, "name": name, "boards": kids }));
    }

    if view == "saved" {
        let saved: Vec<(String, String, String, NaiveDateTime, Option<String>)> = sqlx::query_as(
            r#"select id, name, config, "createdAt", "clientOrgId" from "SavedReport" where "userId" = $1 order by "createdAt" desc"#,
        ).bind(&me.id).fetch_all(&state.db).await?;
        let orgs = share_orgs(&state, &me).await?;
        let name_in = |list: &[(String, String)], id: &Option<String>| id.as_ref().and_then(|id| list.iter().find(|x| &x.0 == id).map(|x| x.1.clone()));
        let items: Vec<Value> = saved.into_iter().filter_map(|(id, name, config, created, org)| {
            let c = parse_saved(&config)?;
            let bits: Vec<String> = [
                Some(if c.view == "detailed" { "Detailed".to_string() } else { "Summary".to_string() }),
                Some(label_of(&RANGES, &c.range)),
                name_in(&clients, &c.client_id),
                c.board_id.as_ref().and_then(|b| board_name.get(b).cloned()),
                name_in(&people, &c.user_id),
                (c.approval != "all").then(|| label_of(&APPROVALS, &c.approval).to_lowercase()),
                match c.billable.as_str() { "billable" => Some("billable".into()), "non" => Some("non-billable".into()), _ => None },
            ].into_iter().flatten().collect();
            // reportBits(c).slice(0, 3) for the share dialog.
            let share = [
                if c.view == "detailed" { "Detailed".to_string() } else { "Summary".to_string() },
                label_of(&RANGES, &c.range).to_lowercase(),
                if c.approval == "all" { "all logged time".into() } else { format!("{} time only", label_of(&APPROVALS, &c.approval).to_lowercase()) },
            ].join(" · ");
            let org_name = org.as_ref().map(|o| orgs.iter().find(|x| x["id"] == o.as_str()).and_then(|x| x["name"].as_str()).unwrap_or("client").to_string());
            Some(json!({
                "id": id, "name": name, "bits": bits.join(" · "), "share": share, "createdAt": iso(created),
                "sharedWith": org, "sharedName": org_name, "href": format!("/timesheet?tab=reports&{}", c.query(&c.view)),
            }))
        }).collect();
        return Ok(Json(json!({ "view": view, "money": money, "subtitle": subtitle(view, money), "saved": items, "orgs": orgs, "me": me.name })));
    }

    let (from, to) = range_of(&cfg.range, today);
    let rules = time_rules(&state.db).await;
    let base = load(&state, &me, &cfg, from, to).await?;
    let cur = base.currency.clone();
    let m = |c: i64| fmt_money(c, &cur);
    let rows = &base.rows;
    let days = (to - from).num_days();
    let weeks = (days as f64 / 7.0).max(1.0);
    // Time off is shown beside worked time, never counted as worked.
    let leave_sec: i64 = rows.iter().filter(|r| r.e.source == "LEAVE").map(|r| r.sec).sum();
    let total_sec: i64 = rows.iter().filter(|r| r.e.source != "LEAVE").map(|r| r.sec).sum();
    let billable_sec: i64 = rows.iter().filter(|r| r.e.billable && r.e.source != "LEAVE").map(|r| r.sec).sum();
    let value: i64 = rows.iter().map(|r| r.value.unwrap_or(0)).sum();
    let cost: i64 = rows.iter().map(|r| r.cost.unwrap_or(0)).sum();
    // Working days in the range (no weekends or bank holidays) x daily hours x people, less their time off.
    let work_days = (0..days).filter(|i| crate::leave::is_working_day(from + Duration::days(*i))).count() as f64;
    let capacity = (base.users.len() as f64 * rules.weekly_goal_h / 5.0 * H * work_days - leave_sec as f64).max(0.0);
    let _ = weeks;
    let margin_pct = (money && value != 0).then(|| ((value - cost) as f64 / value as f64 * 100.0).round() as i64);
    let is_period = cfg.range == "this-period" || cfg.range == "last-period";

    let ranges: Vec<Value> = RANGES.iter().map(|(k, l)| {
        let (a, b) = range_of(k, today);
        json!({ "value": k, "label": format!("{l} · {}", d_range(a, b - Duration::days(1))) })
    }).collect();
    let mut out = json!({
        "view": view, "money": money, "subtitle": subtitle(view, money), "cfg": cfg, "query": cfg.query(view),
        "suggested": format!("{} · {}", if view == "detailed" { "Detailed" } else { "Summary" }, label_of(&RANGES, &cfg.range).to_lowercase()),
        "dirty": !cfg.query("summary").is_empty(),
        "filters": {
            "ranges": ranges,
            "people": people.iter().map(|(id, n)| json!({ "id": id, "name": n })).collect::<Vec<_>>(),
            "clients": clients.iter().map(|(id, n)| json!({ "id": id, "name": n })).collect::<Vec<_>>(),
            "boards": groups,
        },
    });

    if view == "summary" {
        // Margin trend vs the previous pay period (pay-period ranges only).
        let mut prev_margin: Option<i64> = None;
        if money && is_period {
            let p = load(&state, &me, &cfg, from - Duration::days(14), from).await?;
            let v: i64 = p.rows.iter().map(|r| r.value.unwrap_or(0)).sum();
            let c: i64 = p.rows.iter().map(|r| r.cost.unwrap_or(0)).sum();
            prev_margin = (v != 0).then(|| ((v - c) as f64 / v as f64 * 100.0).round() as i64);
        }
        let mut kpis = vec![json!({
            "title": "Logged", "value": hm(total_sec),
            "caption": format!("{}% of {} h capacity{}", pct_of(total_sec as f64, capacity), (capacity / H).round() as i64,
                if leave_sec > 0 { format!(" · Leave {}", hm(leave_sec)) } else { String::new() }),
        })];
        if money {
            let delta = margin_pct.zip(prev_margin).map(|(a, b)| a - b);
            kpis.push(json!({ "title": "Billable value", "value": m(value), "caption": format!("{} at client rates", hm(billable_sec)) }));
            kpis.push(json!({ "title": "Labour cost", "lock": true, "value": m(cost), "caption": "From pay rates" }));
            kpis.push(json!({
                "title": "Margin", "lock": true, "value": m(value - cost),
                "caption": match margin_pct {
                    None => "No billable value yet".to_string(),
                    Some(p) => format!("{p}%{}", delta.map(|d| format!(" · {} {} pts on last period", if d >= 0 { "up" } else { "down" }, d.abs())).unwrap_or_default()),
                },
                "tone": delta.map(|d| if d >= 0 { "text-brand-text" } else { "text-warning" }),
            }));
        } else {
            kpis.push(json!({ "title": "Billable", "value": hm(billable_sec), "caption": format!("{}% of logged time", pct_of(billable_sec as f64, total_sec as f64)) }));
            kpis.push(json!({ "title": "Non-billable", "value": hm(total_sec - billable_sec), "caption": "Internal and admin work" }));
            kpis.push(json!({ "title": "People", "value": base.users.len().to_string(), "caption": "In this report" }));
        }

        // Who worked when: people × days, in 7-day chunks from the range start.
        let chunks = ((days + 6) / 7).max(1);
        let wk: Option<i64> = if q.wk.as_deref() == Some("all") { None } else { Some(q.wk.as_deref().and_then(|w| w.parse::<i64>().ok()).unwrap_or(1).clamp(1, chunks)) };
        let day_list: Vec<NaiveDate> = (0..days).map(|i| from + Duration::days(i)).collect();
        let shown: Vec<NaiveDate> = match wk { None => day_list.clone(), Some(w) => day_list.iter().skip(((w - 1) * 7) as usize).take(7).copied().collect() };
        let mut cell: HashMap<(String, NaiveDate), i64> = HashMap::new();
        let mut off: HashMap<(String, NaiveDate), i64> = HashMap::new();
        for r in rows {
            let m = if r.e.source == "LEAVE" { &mut off } else { &mut cell };
            *m.entry((r.e.user_id.clone(), local_date(r.e.started_at))).or_insert(0) += r.sec;
        }
        let daily_goal = rules.weekly_goal_h / 5.0 * H;
        let heat_people: Vec<Value> = base.users.iter().map(|(id, name)| {
            // Under a minute (a timer stopped straight away) counts as no work.
            let cells: Vec<i64> = shown.iter().map(|d| cell.get(&(id.clone(), *d)).copied().unwrap_or(0)).map(|x| if x < 60 { 0 } else { x }).collect();
            let leave: Vec<i64> = shown.iter().map(|d| off.get(&(id.clone(), *d)).copied().unwrap_or(0)).collect();
            let total: i64 = cells.iter().sum();
            // Target: working days shown that this person wasn't on leave.
            let target = shown.iter().zip(&leave).filter(|(d, l)| crate::leave::is_working_day(**d) && **l == 0).count() as f64 * daily_goal;
            let diff = total as f64 - target;
            let (status, cls) = if target == 0.0 && total == 0 && leave.iter().any(|l| *l > 0) { ("On leave".to_string(), "text-muted") }
                else if diff.abs() < 1800.0 { ("On target".to_string(), "text-brand-text") }
                else if diff > 0.0 { (format!("Over by {}", hm(diff.round() as i64)), "text-warning") }
                else { (format!("Under by {}", hm((-diff).round() as i64)), "text-muted") };
            json!({
                "id": id, "name": name, "total": hm(total), "status": status, "statusCls": cls,
                "cells": cells.iter().zip(&leave).map(|(&s, &l)| json!({
                    "text": if s > 0 { hm(s) } else if l > 0 { "Leave".into() } else { "—".into() },
                    "cls": if s == 0 && l > 0 { "bg-violet-500/30 text-fg" } else if s == 0 { "bg-surface-2 text-faint" } else if s > 9 * 3600 { "bg-warning text-ink" } else if (s as f64) < daily_goal * 0.75 { "bg-brand/55 text-white" } else { "bg-brand text-white" },
                })).collect::<Vec<_>>(),
            })
        }).collect();
        let narrow = shown.len() > 7;
        let day_labels: Vec<String> = shown.iter().map(|d| {
            let wd = d.format("%a").to_string();
            if narrow { format!("{} {}", &wd[..1], d.day()) } else { format!("{wd} {}", d.day()) }
        }).collect();
        let mut links: Vec<Value> = vec![];
        if chunks > 1 {
            for i in 1..=chunks {
                links.push(json!({ "wk": i.to_string(), "label": if is_period || chunks <= 5 { format!("Week {i}") } else { format!("W{i}") }, "active": wk == Some(i) }));
            }
            links.push(json!({ "wk": "all", "label": if is_period { "Both" } else { "All" }, "active": wk.is_none() }));
        }

        // Projects (Figma 2239:11909 "Logged · budget used"): logged in range, logged to date against the project's hours
        // budget (Finance → Budgets hours or hours cap, else budgetHours); task estimates only when no budget is set.
        struct P { id: String, name: String, color: String, client: Option<String>, billing: String, sec: i64, value: i64, cost: i64 }
        let mut order: Vec<String> = vec![];
        let mut by: HashMap<String, P> = HashMap::new();
        for r in rows {
            let Some(pid) = r.e.project_id.clone() else { continue };
            let p = by.entry(pid.clone()).or_insert_with(|| {
                order.push(pid.clone());
                P {
                    id: pid.clone(), name: r.e.project_name.clone().unwrap_or_default(), color: r.e.project_color.clone().unwrap_or_default(),
                    client: r.e.client_label.clone(), billing: r.e.billing.clone().unwrap_or_else(|| "TIME".into()), sec: 0, value: 0, cost: 0,
                }
            });
            p.sec += r.sec;
            p.value += r.value.unwrap_or(0);
            p.cost += r.cost.unwrap_or(0);
        }
        let pids: Vec<String> = order.clone();
        let est: HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
            r#"select coalesce(b."parentBoardId", b.id), coalesce(sum(t."estimateMinutes"), 0)::bigint from "Task" t join "Board" b on b.id = t."boardId"
               where t."archivedAt" is null and coalesce(b."parentBoardId", b.id) = any($1) group by 1"#,
        ).bind(&pids).fetch_all(&state.db).await?.into_iter().collect();
        let budgets: Vec<(String, Option<i32>, Option<String>, Option<i32>, Option<i32>)> = sqlx::query_as(
            r#"select p.id, p."budgetHours", pb.type, pb.hours, pb."hoursCap" from "Board" p left join "ProjectBudget" pb on pb."boardId" = p.id where p.id = any($1)"#,
        ).bind(&pids).fetch_all(&state.db).await?;
        let to_date: HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
            r#"select coalesce(b."parentBoardId", b.id),
                      coalesce(sum(case when e."endedAt" is null then greatest(0, extract(epoch from ($2 - e."startedAt")))::bigint else e."durationSec" end), 0)::bigint
               from "TimeEntry" e join "Task" t on t.id = e."taskId" join "Board" b on b.id = t."boardId"
               where coalesce(b."parentBoardId", b.id) = any($1) group by 1"#,
        ).bind(&pids).bind(now).fetch_all(&state.db).await?.into_iter().collect();
        let nz = |v: Option<i32>| v.filter(|h| *h > 0).map(|h| h as f64);
        let mut budget: HashMap<String, f64> = HashMap::new();
        let mut money_only: Vec<String> = vec![];
        for (id, bh, kind, hours, cap) in &budgets {
            let b = if kind.as_deref() == Some("HOURS") { nz(*hours) } else { nz(*cap) }.or(nz(*bh));
            if let Some(b) = b { budget.insert(id.clone(), b); }
            if kind.is_some() && kind.as_deref() != Some("HOURS") && nz(*cap).is_none() && nz(*bh).is_none() { money_only.push(id.clone()); }
        }
        let mut list: Vec<&P> = by.values().collect();
        list.sort_by(|a, b| b.sec.cmp(&a.sec));
        let proj_rows: Vec<Value> = list.into_iter().map(|p| {
            let est_h = est.get(&p.id).map(|m| *m as f64 / 60.0).filter(|h| *h > 0.0);
            let (estimate, kind) = match (budget.get(&p.id), est_h) {
                (Some(b), _) => (Some(*b), "budget"),
                (None, Some(e)) => (Some(e), "estimate"),
                _ => (None, if money_only.contains(&p.id) { "cost" } else { "" }),
            };
            let logged_h = to_date.get(&p.id).copied().unwrap_or(0) as f64 / H;
            let over = estimate.is_some_and(|e| logged_h > e * 0.95);
            let margin = (money && p.billing == "TIME" && p.value != 0).then(|| ((p.value - p.cost) as f64 / p.value as f64 * 100.0).round() as i64);
            json!({
                "id": p.id, "name": p.name, "color": p.color, "client": p.client,
                "pct": estimate.map(|e| (logged_h / e * 100.0).min(100.0)).unwrap_or(0.0), "over": over, "logged": hm(p.sec),
                "budget": match estimate {
                    Some(e) => format!("{} / {} h{}", logged_h.round() as i64, e.round() as i64, if kind == "estimate" { " est." } else { "" }),
                    None => if kind == "cost" { "cost only".into() } else { "no budget".into() },
                },
                "budgetTitle": (kind == "estimate").then_some("No project budget — measured against task estimates"),
                "value": money.then(|| if p.billing == "TIME" { m(p.value) } else { "—".into() }),
                "cost": money.then(|| m(p.cost)),
                "margin": money.then(|| if p.billing != "TIME" { "fixed fee".to_string() } else { margin.map(|x| format!("{x}%")).unwrap_or_else(|| "—".into()) }),
            })
        }).collect();
        out["kpis"] = json!(kpis);
        out["heat"] = json!({ "days": day_labels, "links": links, "people": heat_people });
        out["projects"] = json!({
            "title": format!("Projects · {}", if cfg.range == "this-period" { "this period".to_string() } else { label_of(&RANGES, &cfg.range).to_lowercase() }),
            "sub": format!("Hours logged {} and each project’s budget", d_range(from, to - Duration::days(1))),
            "rows": proj_rows,
        });
    } else {
        // Detailed log: sorted, paginated, grouped by week on the page.
        let sort = match q.sort.as_deref() { Some("duration") => "duration", Some("value") if money => "value", _ => "when" };
        let mut sorted: Vec<&Row> = rows.iter().collect();
        match sort {
            "duration" => sorted.sort_by(|a, b| b.sec.cmp(&a.sec)),
            "value" => sorted.sort_by(|a, b| b.value.unwrap_or(0).cmp(&a.value.unwrap_or(0))),
            _ => sorted.sort_by(|a, b| b.e.started_at.cmp(&a.e.started_at)),
        }
        let count = sorted.len();
        let pages = count.div_ceil(PAGE).max(1);
        let page = q.page.as_deref().and_then(|p| p.parse::<usize>().ok()).unwrap_or(1).clamp(1, pages);
        let names: HashMap<&String, &String> = base.users.iter().map(|(i, n)| (i, n)).collect();
        let mut week_totals: HashMap<NaiveDate, (i64, i64)> = HashMap::new();
        for r in rows {
            let w = week_totals.entry(week_start(local_date(r.e.started_at))).or_insert((0, 0));
            w.0 += r.sec;
            w.1 += r.value.unwrap_or(0);
        }
        let mut groups: Vec<(String, String, Vec<Value>)> = vec![];
        let mut last_week: Option<NaiveDate> = None;
        for r in sorted.iter().skip((page - 1) * PAGE).take(PAGE) {
            let ws = week_start(local_date(r.e.started_at));
            if groups.is_empty() || (sort == "when" && last_week != Some(ws)) {
                let (label, total) = if sort == "when" {
                    let wi = ((ws - from).num_days().div_euclid(7) + 1).max(1);
                    let t = week_totals.get(&ws).copied().unwrap_or((0, 0));
                    (format!("Week {wi} · {}", d_range(ws, ws + Duration::days(6))), format!("{}{}", hm(t.0), if money { format!(" · {}", m(t.1)) } else { String::new() }))
                } else {
                    (format!("Sorted by {sort}"), String::new())
                };
                groups.push((label, total, vec![]));
            }
            last_week = Some(ws);
            let (atext, atone) = approval_chip(&r.approval);
            let local = |d: NaiveDateTime| Local.from_utc_datetime(&d);
            let when = format!("{} – {}", local(r.e.started_at).format("%a %H:%M"), r.e.ended_at.map(|e| local(e).format("%H:%M").to_string()).unwrap_or_else(|| "now".into()));
            groups.last_mut().unwrap().2.push(json!({
                "id": r.e.id,
                "title": if r.e.source == "LEAVE" { "Time off".to_string() } else { r.e.task_title.clone().unwrap_or_else(|| "(deleted task)".into()) },
                "taskId": r.e.task_id, "board": r.e.board_label(), "color": r.e.board_color, "note": r.e.note,
                "person": names.get(&r.e.user_id).map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                "when": when, "dur": hm(r.sec), "approval": atext, "tone": atone,
                "invoice": r.invoice.as_ref().map(|(id, n)| json!({ "id": id, "number": n })),
                "value": r.value.filter(|v| *v != 0).map(m),
            }));
        }
        out["log"] = json!({
            "groups": groups.into_iter().map(|(l, t, r)| json!({ "label": l, "total": t, "rows": r })).collect::<Vec<_>>(),
            "count": count, "page": page, "pages": pages, "sort": sort,
            "range": if count > 0 { format!("{} – {} of {count}", (page - 1) * PAGE + 1, count.min(page * PAGE)) } else { "0 entries".into() },
            "total": format!("{}{}", hm(total_sec), if money { format!(" · {}", m(value)) } else { String::new() }),
        });
    }
    Ok(Json(out))
}

// ───────────── Saved reports ─────────────

#[derive(Deserialize)]
pub struct SaveBody {
    name: String,
    config: Value,
}

pub async fn save(State(state): State<Shared>, me: Me, Json(b): Json<SaveBody>) -> ApiResult<Value> {
    require_module(&state).await?;
    let name = b.name.trim().to_string();
    if name.is_empty() { return Err(ApiError::bad("Name the report")); }
    if name.chars().count() > 60 { return Err(ApiError::bad("Keep the name under 60 characters")); }
    let raw: RawCfg = serde_json::from_value(b.config).map_err(|_| ApiError::bad("Invalid report"))?;
    let cfg = Cfg::from_raw(raw);
    let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "SavedReport" where "userId" = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    if n >= 20 { return Err(ApiError::bad("You can save up to 20 reports")); }
    let id = util::new_id();
    sqlx::query(r#"insert into "SavedReport" (id, "userId", name, config, "createdAt") values ($1, $2, $3, $4, $5)"#)
        .bind(&id).bind(&me.id).bind(&name).bind(serde_json::to_string(&cfg).unwrap_or_default()).bind(util::now())
        .execute(&state.db).await?;
    Ok(Json(json!({ "ok": "Report saved", "id": id })))
}

/// Your own saved reports only. Only the saved filters go — no time entries change.
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let id: String = id.chars().take(40).collect();
    let r = sqlx::query(r#"delete from "SavedReport" where id = $1 and "userId" = $2"#).bind(&id).bind(&me.id).execute(&state.db).await?;
    if r.rows_affected() == 0 { return Err(ApiError::not_found("Report not found")); }
    Ok(Json(json!({ "ok": "Report deleted" })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareBody {
    org_id: Option<String>,
}

/// "Share to portal": show a saved report read-only in one client organisation's portal (Shared tab). Only the
/// report's owner shares it, and only owners, managers and finance.
pub async fn share(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ShareBody>) -> ApiResult<Value> {
    if !me.privileged() && me.role != "FINANCE" { return Err(ApiError::forbidden("Only owners, managers and finance can share reports with clients.")); }
    let r: Option<(String, String)> = sqlx::query_as(r#"select id, name from "SavedReport" where id = $1 and "userId" = $2"#)
        .bind(&id).bind(&me.id).fetch_optional(&state.db).await?;
    let (rid, rname) = r.ok_or_else(|| ApiError::not_found("Report not found"))?;
    let org: Option<(String, String)> = match id_opt(b.org_id) {
        Some(o) => Some(sqlx::query_as(r#"select id, name from "ClientOrg" where id = $1"#).bind(&o).fetch_optional(&state.db).await?
            .ok_or_else(|| ApiError::not_found("Client not found"))?),
        None => None,
    };
    sqlx::query(r#"update "SavedReport" set "clientOrgId" = $1, "sharedAt" = $2 where id = $3"#)
        .bind(org.as_ref().map(|o| o.0.clone())).bind(org.as_ref().map(|_| util::now())).bind(&rid)
        .execute(&state.db).await?;
    let detail = match &org { Some(o) => format!("report shared with {}", o.1), None => "report no longer shared".into() };
    audit(&state.db, "CLIENT_SHARING_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&rid, &rname)), Some(&detail)).await;
    Ok(Json(json!({ "ok": match &org { Some(o) => format!("“{rname}” is in {}’s portal.", o.1), None => format!("“{rname}” is no longer shared.") } })))
}

// ───────────── CSV export (/api/reports/export) ─────────────

fn cell(v: &str) -> String {
    // Escape quotes and neutralise spreadsheet formula injection.
    let safe = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{v}") } else { v.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

/// Same scope and filters as the page. ?format=entries | people | boards. Money columns only for Admin and Finance.
pub async fn export(State(state): State<Shared>, me: Me, Query(q): Query<RepQuery>) -> Result<Response, ApiError> {
    require_module(&state).await?;
    let format = match q.format.as_deref() { Some("people") => "people", Some("boards") => "boards", _ => "entries" };
    let cfg = q.cfg();
    let (from, to) = range_of(&cfg.range, local_date(util::now()));
    let r = load(&state, &me, &cfg, from, to).await?;
    let names: HashMap<&String, &String> = r.users.iter().map(|(i, n)| (i, n)).collect();
    let person = |row: &Row| names.get(&row.e.user_id).map(|n| n.to_string()).unwrap_or_default();
    let h = |sec: i64| format!("{:.2}", sec as f64 / H);
    let mo = |c: Option<i64>| format!("{:.2}", c.unwrap_or(0) as f64 / 100.0);
    let cur = &r.currency;
    let mut lines: Vec<Vec<String>> = vec![];
    if format == "entries" {
        let mut head: Vec<String> = ["Date", "Start", "End", "Person", "Board", "Task", "Note", "Hours", "Billable", "Approval"].map(String::from).to_vec();
        if r.money { head.extend(["Invoice".into(), format!("Value ({cur})"), format!("Cost ({cur})")]); }
        lines.push(head);
        for row in &r.rows {
            let mut l = vec![
                row.e.started_at.format("%Y-%m-%d").to_string(), iso(row.e.started_at), row.e.ended_at.map(iso).unwrap_or_default(), person(row),
                row.e.board_label().unwrap_or_else(|| if row.e.source == "LEAVE" { "Time off".into() } else { String::new() }),
                row.e.task_title.clone().unwrap_or_default(), row.e.note.clone().unwrap_or_default(), h(row.sec),
                if row.e.billable { "yes".into() } else { "no".into() }, approval_chip(&row.approval).0.to_string(),
            ];
            if r.money { l.extend([row.invoice.as_ref().map(|i| i.1.clone()).unwrap_or_default(), mo(row.value), mo(row.cost)]); }
            lines.push(l);
        }
    } else {
        let key = |row: &Row| if format == "people" { person(row) } else { row.e.board_label().unwrap_or_else(|| if row.e.source == "LEAVE" { "Time off".into() } else { "No board".into() }) };
        let mut agg: Vec<(String, i64, i64, i64, i64)> = vec![];
        for row in &r.rows {
            let k = key(row);
            let i = match agg.iter().position(|a| a.0 == k) { Some(i) => i, None => { agg.push((k, 0, 0, 0, 0)); agg.len() - 1 } };
            agg[i].1 += row.sec;
            if row.e.billable { agg[i].2 += row.sec; }
            agg[i].3 += row.value.unwrap_or(0);
            agg[i].4 += row.cost.unwrap_or(0);
        }
        agg.sort_by(|a, b| b.1.cmp(&a.1));
        let mut head: Vec<String> = vec![if format == "people" { "Person".into() } else { "Board".into() }, "Hours".into(), "Billable hours".into(), "Non-billable hours".into()];
        if r.money { head.extend([format!("Value ({cur})"), format!("Cost ({cur})")]); }
        lines.push(head);
        for a in agg {
            let mut l = vec![a.0, h(a.1), h(a.2), h(a.1 - a.2)];
            if r.money { l.extend([mo(Some(a.3)), mo(Some(a.4))]); }
            lines.push(l);
        }
    }
    let body = lines.iter().map(|l| l.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("\r\n");
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"times-{format}-{}-to-{}.csv\"", from.format("%Y-%m-%d"), (to - Duration::days(1)).format("%Y-%m-%d"))),
        ],
        body,
    )
        .into_response())
}
