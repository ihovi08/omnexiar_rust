//! Finance → Budgets (src/lib/budgets.ts, budgets-shared.ts, actions/budgets.ts, contract-billing.ts
//! ensureBudgetsFromContracts; components/finance/BudgetsTab.tsx, BudgetEditor.tsx). Figma 05 · Finance — Budgets
//! (2353:14473 / 2353:14988). Owners and Finance only (everyone else gets a 404), and only with the invoicing module on.
//! How "used" is measured, inside the budget's dates (Monthly: the current calendar month):
//! - Hours: all hours logged on the project.
//! - Client amount (Fixed / Monthly): approved billable hours × the client's hourly rate when the client is billed by the
//!   hour; otherwise what has been invoiced (sent or paid, inc VAT) for the project.
//! - Internal cost: approved hours × each person's pay rate today.
//! Owners are warned (in the app; email isn't in the Rust build) when a budget crosses 80% and 100%.
use crate::auth::Me;
use crate::finance::{home_currency, invoicing_on, limit, pay_only, rate_at, rate_history};
use crate::finance_math::{self as fm, money};
use crate::shared::{audit, local_date, local_midnight, notify, week_start, Notify};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{extract::{Query, State}, Json};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const WARN: f64 = 0.8;
pub fn types_for(kind: &str) -> &'static [&'static str] { if kind == "INTERNAL" { &["HOURS", "COST"] } else { &["FIXED", "HOURS", "MONTHLY"] } }
pub fn type_label(t: &str) -> &'static str { match t { "HOURS" => "Hours", "MONTHLY" => "Monthly", "COST" => "Cost", _ => "Fixed amount" } }
pub fn as_kind(v: &str) -> &'static str { if v == "INTERNAL" { "INTERNAL" } else { "CLIENT" } }
pub fn as_type(v: &str) -> &'static str { match v { "HOURS" => "HOURS", "MONTHLY" => "MONTHLY", "COST" => "COST", _ => "FIXED" } }
pub fn is_money(t: &str) -> bool { t != "HOURS" }

#[derive(sqlx::FromRow, Clone)]
struct BudgetDb {
    #[sqlx(rename = "boardId")] board_id: String,
    kind: String,
    #[sqlx(rename = "type")] kind_type: String,
    #[sqlx(rename = "amountCents")] amount: Option<i32>,
    hours: Option<i32>,
    #[sqlx(rename = "hoursCap")] cap: Option<i32>,
    currency: String,
    #[sqlx(rename = "startsAt")] starts_at: Option<NaiveDateTime>,
    #[sqlx(rename = "endsAt")] ends_at: Option<NaiveDateTime>,
    #[sqlx(rename = "warnOwners")] warn_owners: bool,
    #[sqlx(rename = "managersSeeHours")] managers_see_hours: bool,
    #[sqlx(rename = "alertedPct")] alerted_pct: i32,
    #[sqlx(rename = "alertedKey")] alerted_key: Option<String>,
}
const BUDGET_SQL: &str = r#"select "boardId", kind, type, "amountCents", hours, "hoursCap", currency, "startsAt", "endsAt", "warnOwners", "managersSeeHours", "alertedPct", "alertedKey" from "ProjectBudget""#;

#[derive(Clone, Debug)]
pub struct Used {
    pub kind_type: String, pub type_label: String, pub budget_label: String, pub used_label: String,
    pub amount: Option<i64>, pub hours: Option<i64>, pub cap: Option<i64>, pub used_cents: Option<i64>, pub pct: f64,
    pub starts_at: Option<NaiveDate>, pub ends_at: Option<NaiveDate>, pub warn_owners: bool, pub managers_see_hours: bool,
    pub alerted_pct: i32, pub alerted_key: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Row { pub board_id: String, pub name: String, pub client_name: Option<String>, pub kind: String, pub invited_no_budget: bool, pub currency: String, pub budget: Option<Used> }

/// The window a budget measures: its dates (the end day inclusive), narrowed to this month for Monthly budgets.
fn window(t: &str, starts: Option<NaiveDateTime>, ends: Option<NaiveDateTime>, today: NaiveDate) -> (Option<NaiveDateTime>, Option<NaiveDateTime>) {
    let end_of = |d: NaiveDate| local_midnight(d + Duration::days(1)) - Duration::milliseconds(1);
    let mut from = starts;
    let mut to = ends.map(|e| end_of(local_date(e)));
    if t == "MONTHLY" {
        let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
        let next = if today.month() == 12 { NaiveDate::from_ymd_opt(today.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1) }.unwrap();
        let (m0, m1) = (local_midnight(first), local_midnight(next) - Duration::milliseconds(1));
        from = Some(match from { Some(f) if f > m0 => f, _ => m0 });
        to = Some(match to { Some(t) if t < m1 => t, _ => m1 });
    }
    (from, to)
}
fn in_window(d: NaiveDateTime, w: &(Option<NaiveDateTime>, Option<NaiveDateTime>)) -> bool { w.0.is_none_or(|f| d >= f) && w.1.is_none_or(|t| d <= t) }

// ───────────── Budgets from signed contracts (contract-billing.ts) ─────────────

struct FromTerms { kind_type: &'static str, amount: Option<i64>, hours: Option<i64>, cap: Option<i64>, currency: String, starts: Option<NaiveDateTime>, ends: Option<NaiveDateTime> }
fn budget_from_terms(kind: Option<&str>, terms: Option<&str>) -> Option<FromTerms> {
    let k = crate::contract_text::as_kind(kind);
    let t = crate::contract_text::parse_terms(terms)?;
    let currency = t.common.currency.clone();
    let day = |s: &str| fm::parse_iso(s).map(local_midnight);
    match k {
        Some("MILESTONES") if t.milestones.as_ref().is_some_and(|m| !m.is_empty()) => {
            let ms = t.milestones.unwrap();
            let mut dues: Vec<String> = ms.iter().map(|m| m.due.clone()).filter(|d| !d.is_empty()).collect();
            dues.sort();
            Some(FromTerms { kind_type: "FIXED", amount: Some(ms.iter().map(|m| m.fee_cents).sum()), hours: None, cap: None, currency, starts: None, ends: dues.last().and_then(|d| day(d)) })
        }
        Some("FIXED") if t.fixed.is_some() => { let f = t.fixed.unwrap(); Some(FromTerms { kind_type: "FIXED", amount: Some(f.price_cents), hours: None, cap: None, currency, starts: None, ends: day(&f.deadline) }) }
        Some("HOURLY") if t.hourly.as_ref().and_then(|h| h.estimate_hours).is_some_and(|h| h != 0.0) => {
            Some(FromTerms { kind_type: "HOURS", amount: None, hours: Some(fm::js_round(t.hourly.unwrap().estimate_hours.unwrap())), cap: None, currency, starts: None, ends: None })
        }
        Some("RETAINER") if t.retainer.is_some() => {
            let r = t.retainer.unwrap();
            Some(FromTerms { kind_type: "MONTHLY", amount: Some(r.fee_cents), hours: None, cap: r.hours_included.map(fm::js_round), currency, starts: day(&r.start), ends: None })
        }
        _ => None,
    }
}
/// Projects linked to a signed contract but with no budget yet take it from the contract. Best effort.
async fn ensure_from_contracts(db: &sqlx::PgPool) -> Result<(), ApiError> {
    let raw: Vec<(String, String, Option<String>)> = sqlx::query_as(
        r#"select f."boardId", f."contractId", b."parentBoardId" from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."contractId" is not null and b."archivedAt" is null"#,
    ).fetch_all(db).await?;
    if raw.is_empty() { return Ok(()); }
    let mains: Vec<String> = raw.iter().map(|r| r.2.clone().unwrap_or_else(|| r.0.clone())).collect();
    let open: HashSet<String> = sqlx::query_scalar::<_, String>(
        r#"select id from "Board" b where id = any($1) and "archivedAt" is null and "parentBoardId" is null and not exists (select 1 from "ProjectBudget" p where p."boardId" = b.id)"#,
    ).bind(&mains).fetch_all(db).await?.into_iter().collect();
    let rows: Vec<(String, String)> = raw.into_iter().map(|r| (r.2.unwrap_or(r.0), r.1)).filter(|r| open.contains(&r.0)).collect();
    if rows.is_empty() { return Ok(()); }
    let ids: Vec<String> = rows.iter().map(|r| r.1.clone()).collect();
    let contracts: HashMap<String, (Option<String>, Option<String>, String)> = sqlx::query_as::<_, (String, Option<String>, Option<String>, String)>(
        r#"select id, kind, terms, "createdById" from "Contract" where id = any($1) and status = 'COMPLETED'"#,
    ).bind(&ids).fetch_all(db).await?.into_iter().map(|c| (c.0, (c.1, c.2, c.3))).collect();
    for (board, cid) in rows {
        let Some(c) = contracts.get(&cid) else { continue };
        let Some(b) = budget_from_terms(c.0.as_deref(), c.1.as_deref()) else { continue };
        let done = sqlx::query(r#"insert into "ProjectBudget" ("boardId", kind, type, "amountCents", hours, "hoursCap", currency, "startsAt", "endsAt", "updatedById", "alertedPct", "alertedKey", "updatedAt")
            values ($1, 'CLIENT', $2, $3, $4, $5, $6, $7, $8, $9, 0, null, $10) on conflict ("boardId") do nothing"#)
            .bind(&board).bind(b.kind_type).bind(b.amount.map(|x| x as i32)).bind(b.hours.map(|x| x as i32)).bind(b.cap.map(|x| x as i32)).bind(&b.currency)
            .bind(b.starts).bind(b.ends).bind(&c.2).bind(util::now()).execute(db).await?;
        if done.rows_affected() == 1 {
            if let Some(h) = b.hours.or(b.cap) { sqlx::query(r#"update "Board" set "budgetHours" = $2 where id = $1"#).bind(&board).bind(h as i32).execute(db).await?; }
        }
    }
    Ok(())
}

// ───────────── The read model (getBudgetRows) ─────────────

/// Every open project with its budget (if any) and how much of it is used.
pub async fn rows(db: &sqlx::PgPool, now: NaiveDateTime) -> Result<(Vec<Row>, String), ApiError> {
    if let Err(e) = ensure_from_contracts(db).await { eprintln!("[budgets] from contracts failed: {}", e.1); }
    let today = local_date(now);
    let company = home_currency(db).await?;
    type B = (String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let boards: Vec<B> = sqlx::query_as(
        r#"select b.id, b.name, b.client, b."clientOrgId", f.billing, f."clientId", c.name, c.currency from "Board" b
           left join "BoardFinance" f on f."boardId" = b.id left join "Client" c on c.id = f."clientId"
           where b."archivedAt" is null and b."parentBoardId" is null order by b.name"#,
    ).fetch_all(db).await?;
    let budgets: HashMap<String, BudgetDb> = sqlx::query_as::<_, BudgetDb>(BUDGET_SQL).fetch_all(db).await?.into_iter().map(|b| (b.board_id.clone(), b)).collect();
    let orgs: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "ClientOrg""#).fetch_all(db).await?.into_iter().collect();

    let ids: Vec<String> = boards.iter().filter(|b| budgets.contains_key(&b.0)).map(|b| b.0.clone()).collect();
    // Sub-boards roll up into their main board.
    let mut main_of: HashMap<String, String> = ids.iter().map(|i| (i.clone(), i.clone())).collect();
    if !ids.is_empty() {
        let subs: Vec<(String, String)> = sqlx::query_as(r#"select id, "parentBoardId" from "Board" where "parentBoardId" = any($1)"#).bind(&ids).fetch_all(db).await?;
        for (id, p) in subs { main_of.insert(id, p); }
    }
    let scope: Vec<String> = main_of.keys().cloned().collect();
    let entries: Vec<(String, NaiveDateTime, i32, bool, String)> = if ids.is_empty() { vec![] } else {
        sqlx::query_as(r#"select e."userId", e."startedAt", e."durationSec", e.billable, t."boardId" from "TimeEntry" e join "Task" t on t.id = e."taskId" where t."boardId" = any($1) and e."endedAt" is not null"#)
            .bind(&scope).fetch_all(db).await?
    };
    let users: Vec<String> = entries.iter().map(|e| e.0.clone()).collect::<HashSet<_>>().into_iter().collect();
    let approved: HashSet<(String, NaiveDate)> = if users.is_empty() { HashSet::new() } else {
        sqlx::query_as::<_, (String, NaiveDateTime)>(r#"select "userId", "weekStart" from "Timesheet" where "userId" = any($1) and status = 'APPROVED'"#).bind(&users).fetch_all(db).await?
            .into_iter().map(|(u, w)| (u, local_date(w))).collect()
    };
    // ratesAt(now): each person's pay rate in force today.
    let mut pay: HashMap<String, i64> = HashMap::new();
    if !users.is_empty() {
        let r: Vec<(String, i32)> = sqlx::query_as(r#"select "userId", "rateCents" from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2 order by "effectiveFrom" desc, "createdAt" desc"#)
            .bind(&users).bind(now).fetch_all(db).await?;
        for (u, c) in r { pay.entry(u).or_insert(c as i64); }
    }
    let invoices: Vec<(Option<String>, NaiveDateTime, i32)> = if ids.is_empty() { vec![] } else {
        sqlx::query_as(r#"select "boardId", "issueDate", "totalCents" from "Invoice" where "boardId" = any($1) and status in ('SENT', 'PAID')"#).bind(&scope).fetch_all(db).await?
    };
    let cids: Vec<String> = boards.iter().filter(|b| budgets.contains_key(&b.0)).filter_map(|b| b.5.clone()).collect();
    let hist = rate_history(db, &cids).await?;
    let is_approved = |u: &str, at: NaiveDateTime| approved.contains(&(u.to_string(), week_start(local_date(at))));
    let mut by_board: HashMap<String, Vec<&(String, NaiveDateTime, i32, bool, String)>> = HashMap::new();
    for e in &entries { if let Some(k) = main_of.get(&e.4) { by_board.entry(k.clone()).or_default().push(e); } }

    let out = boards.iter().map(|b| {
        let client_name = b.6.clone().or_else(|| b.2.clone()).or_else(|| b.3.as_ref().and_then(|o| orgs.get(o).cloned()));
        let bg = budgets.get(&b.0);
        let kind = match bg { Some(x) => as_kind(&x.kind), None => if client_name.is_some() { "CLIENT" } else { "INTERNAL" } }.to_string();
        let currency = bg.map(|x| x.currency.clone()).or_else(|| b.7.clone()).unwrap_or_else(|| company.clone());
        let mut row = Row { board_id: b.0.clone(), name: b.1.clone(), client_name, kind, invited_no_budget: bg.is_none() && b.3.is_some(), currency: currency.clone(), budget: None };
        let Some(bg) = bg else { return row };
        let t = as_type(&bg.kind_type);
        let w = window(t, bg.starts_at, bg.ends_at, today);
        let list: Vec<&&(String, NaiveDateTime, i32, bool, String)> = by_board.get(&b.0).map(|l| l.iter().filter(|e| in_window(e.1, &w)).collect()).unwrap_or_default();
        let used_sec: i64 = list.iter().map(|e| e.2 as i64).sum();
        let mut used_cents: Option<i64> = None;
        if t == "COST" {
            used_cents = Some(list.iter().filter(|e| is_approved(&e.0, e.1)).map(|e| fm::js_round(e.2 as f64 / 3600.0 * *pay.get(&e.0).unwrap_or(&0) as f64)).sum());
        } else if t == "FIXED" || t == "MONTHLY" {
            let h = b.5.as_ref().and_then(|c| hist.get(c));
            let hourly = b.4.as_deref().unwrap_or("TIME") == "TIME" && h.is_some_and(|h| h.iter().any(|r| r.mode == "HOURLY"));
            used_cents = Some(if hourly {
                list.iter().filter(|e| e.3 && is_approved(&e.0, e.1)).map(|e| match rate_at(h, e.1).and_then(|r| r.hourly_cents()) { Some(c) => fm::js_round(e.2 as f64 / 3600.0 * c as f64), None => 0 }).sum()
            } else {
                invoices.iter().filter(|i| i.0.as_ref().and_then(|x| main_of.get(x)) == Some(&b.0) && in_window(i.1, &w)).map(|i| i.2 as i64).sum()
            });
        }
        let used_h = used_sec as f64 / 3600.0;
        let main = if t == "HOURS" { bg.hours.filter(|h| *h != 0).map(|h| used_h / h as f64).unwrap_or(0.0) } else { bg.amount.filter(|a| *a != 0).map(|a| used_cents.unwrap_or(0) as f64 / a as f64).unwrap_or(0.0) };
        let cap = if is_money(t) { bg.cap.filter(|c| *c != 0).map(|c| used_h / c as f64).unwrap_or(0.0) } else { 0.0 };
        let amount = bg.amount.map(|a| money(a as i64, &currency, false)).unwrap_or_else(|| "—".into());
        let used_money = money(used_cents.unwrap_or(0), &currency, false);
        row.budget = Some(Used {
            kind_type: t.into(),
            type_label: if t == "FIXED" && b.4.as_deref() == Some("MILESTONE") { "Milestones".into() } else { type_label(t).into() },
            budget_label: match t { "HOURS" => format!("{} h", bg.hours.unwrap_or(0)), "MONTHLY" => format!("{amount} / month"), _ => amount },
            used_label: match t { "HOURS" => format!("{} h used", fm::js_round(used_h)), "MONTHLY" => format!("{used_money} this month"), "COST" => format!("{used_money} cost so far"), _ => format!("{used_money} used") },
            amount: bg.amount.map(i64::from), hours: bg.hours.map(i64::from), cap: bg.cap.map(i64::from), used_cents, pct: main.max(cap),
            starts_at: bg.starts_at.map(local_date), ends_at: bg.ends_at.map(local_date), warn_owners: bg.warn_owners, managers_see_hours: bg.managers_see_hours,
            alerted_pct: bg.alerted_pct, alerted_key: bg.alerted_key.clone(),
        });
        row
    }).collect();
    Ok((out, company))
}

// ───────────── Warnings (runBudgetAlerts) ─────────────

/// Warn owners when a budget crosses 80% or 100% (once per threshold; Monthly budgets once per month). Lower usage
/// re-arms it silently. Never fails the caller.
pub async fn run_alerts(db: &sqlx::PgPool, rows: &[Row], only: Option<&str>, now: NaiveDateTime) {
    let r: Result<(), ApiError> = async {
        let owners: Vec<String> = sqlx::query_scalar(r#"select id from "User" where role = 'ADMIN' and active"#).fetch_all(db).await?;
        let owners: Vec<Option<String>> = owners.into_iter().map(Some).collect();
        for r in rows {
            let Some(b) = &r.budget else { continue };
            if only.is_some_and(|o| o != r.board_id) { continue; }
            let key = (b.kind_type == "MONTHLY").then(|| local_date(now).format("%Y-%m").to_string());
            let prev = if b.alerted_key == key { b.alerted_pct } else { 0 };
            let level = if !b.warn_owners { 0 } else if b.pct >= 1.0 { 100 } else if b.pct >= WARN { 80 } else { 0 };
            if level == prev && b.alerted_key == key { continue; }
            // Claim the change atomically so two requests never send the same warning twice.
            let claimed = sqlx::query(r#"update "ProjectBudget" set "alertedPct" = $2, "alertedKey" = $3 where "boardId" = $1 and "alertedPct" = $4 and "alertedKey" is not distinct from $5"#)
                .bind(&r.board_id).bind(level).bind(&key).bind(b.alerted_pct).bind(&b.alerted_key).execute(db).await?;
            if claimed.rows_affected() != 1 || level <= prev { continue; }
            let pct = fm::js_round(b.pct * 100.0);
            notify(db, &owners, Notify {
                kind: "BUDGET_ALERT",
                title: if level == 100 { format!("{} is over budget", r.name) } else { format!("{} has used {pct}% of its budget", r.name) },
                body: Some(format!("{} of {}{}", b.used_label, b.budget_label, b.cap.map(|c| format!(" · hours cap {c} h")).unwrap_or_default())),
                href: format!("/finance?tab=budgets&board={}", r.board_id), actor_name: None,
            }, None).await?;
        }
        Ok(())
    }.await;
    if let Err(e) = r { eprintln!("[budgets] alert check failed: {}", e.1); }
}

// ───────────── The tab (GET /api/finance/budgets) ─────────────

fn href(show: &str, board: Option<&str>) -> String {
    let mut q = vec!["tab=budgets".to_string()];
    if show != "all" { q.push(format!("show={show}")); }
    if let Some(b) = board { q.push(format!("board={}", crate::finance_profit::enc(b))); }
    format!("/finance?{}", q.join("&"))
}
fn pick<'a>(rows: &[&'a Row], selected: Option<&str>) -> Option<&'a Row> {
    rows.iter().find(|r| Some(r.board_id.as_str()) == selected).or_else(|| rows.iter().find(|r| r.budget.is_none() && r.invited_no_budget))
        .or_else(|| rows.iter().find(|r| r.budget.is_none())).or_else(|| rows.first()).copied()
}
fn list_names(n: &[String]) -> String { if n.len() > 3 { format!("{} +{}", n[..3].join(", "), n.len() - 3) } else { n.join(", ") } }
fn plural(n: usize, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }

/// budgetSummary(): the four cards. Budgets in different currencies are never added together.
pub fn summary(rows: &[Row], currency: &str) -> Value {
    let set: Vec<&Row> = rows.iter().filter(|r| r.budget.is_some()).collect();
    let mut totals: Vec<(String, i64, i64)> = vec![];
    for r in set.iter().filter(|r| r.budget.as_ref().unwrap().kind_type != "HOURS") {
        let b = r.budget.as_ref().unwrap();
        match totals.iter_mut().find(|t| t.0 == r.currency) { Some(t) => { t.1 += b.amount.unwrap_or(0); t.2 += b.used_cents.unwrap_or(0); } None => totals.push((r.currency.clone(), b.amount.unwrap_or(0), b.used_cents.unwrap_or(0))) }
    }
    totals.retain(|t| t.1 > 0 || t.2 > 0);
    totals.sort_by(|a, b| ((b.0 == currency) as u8).cmp(&((a.0 == currency) as u8)).then(b.1.cmp(&a.1)));
    let lead = totals.first().cloned().unwrap_or((currency.to_string(), 0, 0));
    let used_pct = (lead.1 != 0).then(|| fm::js_round(lead.2 as f64 / lead.1 as f64 * 100.0));
    let over: Vec<String> = set.iter().filter(|r| r.budget.as_ref().unwrap().pct >= WARN).map(|r| r.name.clone()).collect();
    let none: Vec<String> = rows.iter().filter(|r| r.budget.is_none()).map(|r| match &r.client_name {
        Some(c) if r.kind == "CLIENT" && !r.name.contains(c.as_str()) => format!("{} ({c})", r.name),
        _ => r.name.clone(),
    }).collect();
    let rest_total: Vec<String> = totals.iter().skip(1).map(|t| format!("+ {} in {}", money(t.1, &t.0, false), t.0)).collect();
    let rest_used: Vec<String> = totals.iter().skip(1).map(|t| format!("+ {} in {}", money(t.2, &t.0, false), t.0)).collect();
    let mut c1 = vec![format!("{} with a budget", plural(set.len(), "project", "projects"))];
    c1.extend(rest_total);
    let mut c2 = vec![match used_pct { Some(p) => format!("{p}% of {}budgets", if totals.len() > 1 { format!("{} ", lead.0) } else { "all ".into() }), None => "No amount budgets yet".into() }];
    c2.extend(rest_used);
    json!([
        { "label": "Total budget", "value": money(lead.1, &lead.0, false), "caption": c1.join(" · ") },
        { "label": "Used so far", "value": money(lead.2, &lead.0, false), "caption": c2.join(" · ") },
        { "label": "Over 80%", "value": over.len().to_string(), "valueClass": if over.is_empty() { "" } else { "text-warning" }, "caption": if over.is_empty() { "Every budget is under 80%".into() } else { list_names(&over) } },
        { "label": "No budget yet", "value": none.len().to_string(), "caption": if none.is_empty() { "Every project has a budget".into() } else { list_names(&none) } },
    ])
}

fn row_json(r: &Row, active: bool, show: &str) -> Value {
    let sub = if r.kind == "INTERNAL" { "Internal".to_string() } else {
        [Some(r.client_name.clone().unwrap_or_else(|| "No client".into())), r.invited_no_budget.then(|| "invited without a budget".to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    };
    let b = r.budget.as_ref();
    let pct = b.map(|b| fm::js_round(b.pct * 100.0)).unwrap_or(0);
    let tone = match b { Some(b) if b.pct >= 0.9 => "delayed", Some(b) if b.pct >= WARN => "warning", _ => "brand" };
    json!({
        "boardId": r.board_id, "name": r.name, "sub": sub, "active": active, "href": href(show, Some(&r.board_id)),
        "budget": b.map(|b| json!({
            "type": b.type_label, "label": b.budget_label, "used": b.used_label, "pct": pct, "meter": pct.min(100),
            "width": (if pct > 0 { 2 } else { 0 }).max(pct.min(100)),
            "bar": match tone { "delayed" => "bg-delayed", "warning" => "bg-warning", _ => "bg-brand" },
            "pctClass": match tone { "delayed" => "text-delayed", "warning" => "text-warning", _ => "text-muted" },
        })),
    })
}

/// What the editor needs for one project (editorProject()).
fn editor_json(r: &Row) -> Value {
    json!({
        "boardId": r.board_id, "name": r.name, "clientName": r.client_name, "kind": r.kind, "invitedNoBudget": r.invited_no_budget,
        "currency": r.currency, "symbol": fm::currency_symbol(&r.currency),
        "budget": r.budget.as_ref().map(|b| json!({
            "kind": r.kind, "type": b.kind_type, "amountCents": b.amount, "hours": b.hours, "hoursCap": b.cap,
            "startsAt": b.starts_at.map(fm::iso), "endsAt": b.ends_at.map(fm::iso), "warnOwners": b.warn_owners, "managersSeeHours": b.managers_see_hours,
        })),
    })
}

const FILTERS: [&str; 3] = ["all", "client", "internal"];

pub async fn tab(State(state): State<Shared>, me: Me, Query(q): Query<HashMap<String, String>>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    if !invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    let show = match q.get("show").map(String::as_str) { Some("client") => "client", Some("internal") => "internal", _ => "all" };
    let selected = q.get("board").map(String::as_str);
    let now = util::now();
    let (all, currency) = rows(db, now).await?;
    // Usage moves as hours are logged and approved: re-check the 80% / 100% warnings whenever the tab is opened.
    run_alerts(db, &all, None, now).await;
    let visible: Vec<&Row> = all.iter().filter(|r| show == "all" || (if show == "client" { r.kind == "CLIENT" } else { r.kind == "INTERNAL" })).collect();
    let every: Vec<&Row> = all.iter().collect();
    let chosen = all.iter().find(|r| Some(r.board_id.as_str()) == selected).or_else(|| pick(&visible, None)).or_else(|| pick(&every, None));
    let no_budget = all.iter().filter(|r| r.budget.is_none()).count();
    let groups: Vec<Value> = [("CLIENT", "Client projects"), ("INTERNAL", "Internal projects")].iter().filter_map(|(kind, title)| {
        let rs: Vec<Value> = visible.iter().filter(|r| r.kind == *kind).map(|r| row_json(r, Some(&r.board_id) == chosen.map(|c| &c.board_id), show)).collect();
        (!rs.is_empty()).then(|| json!({ "kind": kind, "title": title, "rows": rs }))
    }).collect();
    Ok(Json(json!({
        "show": show, "kpis": summary(&all, &currency),
        "count": format!("{}{}", plural(all.len(), "project", "projects"), if no_budget > 0 { format!(" · {no_budget} with no budget") } else { String::new() }),
        "filters": FILTERS.iter().map(|f| json!({ "key": f, "label": format!("{}{}", f[..1].to_uppercase(), &f[1..]), "on": *f == show, "href": href(f, chosen.map(|c| c.board_id.as_str())) })).collect::<Vec<_>>(),
        "empty": format!("No {}projects yet.", if show == "all" { String::new() } else { format!("{show} ") }),
        "groups": groups,
        "editor": chosen.map(editor_json),
        "projects": all.iter().map(|r| json!({ "boardId": r.board_id, "name": r.name })).collect::<Vec<_>>(),
        "baseHref": href(show, None),
    })))
}

/// GET /api/finance/budgets/first: the page header's "Set a budget" opens the editor on the first open project without
/// a budget (invited clients first).
pub async fn first(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    if !invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    let base = r#"select id from "Board" b where "archivedAt" is null and "parentBoardId" is null and not exists (select 1 from "ProjectBudget" p where p."boardId" = b.id)"#;
    let mut id: Option<String> = sqlx::query_scalar(&format!(r#"{base} and "clientOrgId" is not null order by name limit 1"#)).fetch_optional(db).await?;
    if id.is_none() { id = sqlx::query_scalar(&format!("{base} order by name limit 1")).fetch_optional(db).await?; }
    Ok(Json(json!({ "board": id })))
}

// ───────────── Save (saveBudget) ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveIn {
    board_id: String, kind: String, #[serde(rename = "type")] kind_type: String,
    amount_cents: Option<f64>, hours: Option<f64>, hours_cap: Option<f64>,
    starts_at: Option<String>, ends_at: Option<String>, warn_owners: bool, managers_see_hours: bool,
}
fn int_in(v: Option<f64>, max: f64, low: &str, high: &str) -> Result<Option<i64>, ApiError> {
    match v {
        None => Ok(None),
        Some(n) if n.fract() != 0.0 => Err(ApiError::bad("Expected integer, received float")),
        Some(n) if n < 1.0 => Err(ApiError::bad(low)),
        Some(n) if n > max => Err(ApiError::bad(high)),
        Some(n) => Ok(Some(n as i64)),
    }
}
fn iso_in(v: &Option<String>) -> Result<Option<NaiveDate>, ApiError> {
    match v {
        None => Ok(None),
        Some(s) => {
            let shape = s.len() == 10 && s.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() });
            if !shape { return Err(ApiError::bad("Enter a valid date")); }
            fm::parse_iso(s).map(Some).ok_or_else(|| ApiError::bad("Enter a valid date"))
        }
    }
}

/// POST /api/finance/budgets: set or change a project's budget. Hours budgets (and an hours cap) are mirrored to
/// Board.budgetHours so the portfolio, board finances and burn charts keep using one number.
pub async fn save(State(state): State<Shared>, me: Me, Json(p): Json<SaveIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "budget", 60, 60)?;
    let db = &state.db;
    if p.board_id.is_empty() || p.board_id.len() > 64 { return Err(ApiError::bad("Invalid input")); }
    if !["CLIENT", "INTERNAL"].contains(&p.kind.as_str()) || !["FIXED", "HOURS", "MONTHLY", "COST"].contains(&p.kind_type.as_str()) { return Err(ApiError::bad("Invalid input")); }
    let amount = int_in(p.amount_cents, 100_000_000_000.0, "Enter an amount above zero", "That amount is too large")?;
    let hours = int_in(p.hours, 100_000.0, "Enter hours above zero", "That’s too many hours")?;
    let cap_in = int_in(p.hours_cap, 100_000.0, "Hours cap must be above zero", "That’s too many hours")?;
    let starts = iso_in(&p.starts_at)?;
    let ends = iso_in(&p.ends_at)?;
    let t = p.kind_type.as_str();
    if !types_for(&p.kind).contains(&t) { return Err(ApiError::bad("Pick a budget type for this project type")); }
    if if is_money(t) { amount.is_none() } else { hours.is_none() } { return Err(ApiError::bad("Enter the budget amount")); }
    if let (Some(a), Some(b)) = (&p.starts_at, &p.ends_at) { if b < a { return Err(ApiError::bad("The end date must be on or after the start date")); } }

    type Bd = (String, String, Option<NaiveDateTime>, Option<String>, Option<i32>, Option<String>);
    let board: Option<Bd> = sqlx::query_as(r#"select b.id, b.name, b."archivedAt", b."parentBoardId", b."budgetHours", c.currency from "Board" b
        left join "BoardFinance" f on f."boardId" = b.id left join "Client" c on c.id = f."clientId" where b.id = $1"#).bind(&p.board_id).fetch_optional(db).await?;
    let Some(board) = board.filter(|b| b.2.is_none()) else { return Err(ApiError::bad("Unknown project")) };
    if board.3.is_some() { return Err(ApiError::bad("Budgets are set on the project")); }
    let existing: Option<BudgetDb> = sqlx::query_as(&format!(r#"{BUDGET_SQL} where "boardId" = $1"#)).bind(&board.0).fetch_optional(db).await?;
    let money_b = is_money(t);
    let currency = match &existing { Some(e) => e.currency.clone(), None => match &board.5 { Some(c) => c.clone(), None => home_currency(db).await? } };
    let amount = if money_b { amount } else { None };
    let hours = if money_b { None } else { hours };
    // Internal cost budgets have no hours cap in the design; client amounts may have one.
    let cap = if money_b && t != "COST" { cap_in } else { None };
    let hours_now = hours.or(cap);
    let changed = match &existing {
        None => true,
        Some(e) => e.kind_type != t || e.amount.map(i64::from) != amount || e.hours.map(i64::from) != hours || e.cap.map(i64::from) != cap,
    };
    let now = util::now();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "ProjectBudget" ("boardId", kind, type, "amountCents", hours, "hoursCap", currency, "startsAt", "endsAt", "warnOwners", "managersSeeHours", "updatedById", "updatedAt")
        values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
        on conflict ("boardId") do update set kind = $2, type = $3, "amountCents" = $4, hours = $5, "hoursCap" = $6, currency = $7, "startsAt" = $8, "endsAt" = $9,
          "warnOwners" = $10, "managersSeeHours" = $11, "updatedById" = $12, "updatedAt" = $13,
          "alertedPct" = case when $14 then 0 else "ProjectBudget"."alertedPct" end, "alertedKey" = case when $14 then null else "ProjectBudget"."alertedKey" end"#)
        .bind(&board.0).bind(&p.kind).bind(t).bind(amount.map(|x| x as i32)).bind(hours.map(|x| x as i32)).bind(cap.map(|x| x as i32)).bind(&currency)
        .bind(starts.map(local_midnight)).bind(ends.map(local_midnight)).bind(p.warn_owners).bind(p.managers_see_hours).bind(&me.id).bind(now).bind(changed)
        .execute(&mut *tx).await?;
    if let Some(h) = hours_now { if Some(h) != board.4.map(i64::from) {
        sqlx::query(r#"update "Board" set "budgetHours" = $2 where id = $1"#).bind(&board.0).bind(h as i32).execute(&mut *tx).await?;
    } }
    tx.commit().await?;
    let amount_s = if money_b { format!("{}{}", money(amount.unwrap_or(0), &currency, false), if t == "MONTHLY" { " / month" } else { "" }) } else { format!("{} h", hours.unwrap_or(0)) };
    let dates = if p.starts_at.is_some() || p.ends_at.is_some() { format!(" · {} to {}", p.starts_at.as_deref().unwrap_or("…"), p.ends_at.as_deref().unwrap_or("…")) } else { String::new() };
    let detail = format!("{} · {} {amount_s}{}{dates} · warn owners {} · managers see hours {}",
        if p.kind == "CLIENT" { "Client" } else { "Internal" }, type_label(t), cap.map(|c| format!(" · cap {c} h")).unwrap_or_default(),
        if p.warn_owners { "on" } else { "off" }, if p.managers_see_hours { "on" } else { "off" });
    audit(db, if existing.is_some() { "BUDGET_CHANGED" } else { "BUDGET_SET" }, "MONEY", Some((&me.id, &me.name)), Some((&board.0, &board.1)), Some(&detail)).await;
    match rows(db, now).await {
        Ok((all, _)) => run_alerts(db, &all, Some(&board.0), now).await,
        Err(e) => eprintln!("[budgets] alert check failed: {}", e.1),
    }
    Ok(Json(json!({ "ok": if existing.is_some() { "Budget saved.".to_string() } else { format!("Budget set for {}.", board.1) } })))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(name: &str, kind: &str, client: Option<&str>, b: Option<(&str, i64, i64, f64)>) -> Row {
        Row { board_id: name.into(), name: name.into(), client_name: client.map(String::from), kind: kind.into(), invited_no_budget: false, currency: "GBP".into(),
            budget: b.map(|(t, a, u, p)| Used { kind_type: t.into(), type_label: String::new(), budget_label: String::new(), used_label: String::new(), amount: Some(a), hours: None, cap: None,
                used_cents: Some(u), pct: p, starts_at: None, ends_at: None, warn_owners: true, managers_see_hours: false, alerted_pct: 0, alerted_key: None }) }
    }
    #[test]
    fn summary_cards() {
        let rows = vec![row("A", "CLIENT", Some("X"), Some(("FIXED", 1_000_000, 850_000, 0.85))), row("B", "INTERNAL", None, None), row("C", "CLIENT", Some("Y"), None)];
        let s = summary(&rows, "GBP");
        assert_eq!(s[0]["value"], "£10,000");
        assert_eq!(s[0]["caption"], "1 project with a budget");
        assert_eq!(s[1]["caption"], "85% of all budgets");
        assert_eq!(s[2]["caption"], "A");
        assert_eq!(s[3]["caption"], "B, C (Y)");
    }
    #[test]
    fn types_and_dates() {
        assert!(types_for("INTERNAL").contains(&"COST"));
        assert!(!types_for("CLIENT").contains(&"COST"));
        assert!(iso_in(&Some("2026-13-01".into())).is_err());
        assert!(iso_in(&Some("2026/01/01".into())).is_err());
        assert_eq!(list_names(&["a".into(), "b".into(), "c".into(), "d".into()]), "a, b, c +1");
        assert!(int_in(Some(0.0), 10.0, "low", "high").is_err());
    }
}
