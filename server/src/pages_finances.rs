//! Board → Finances (src/app/(app)/boards/[id]/finances/page.tsx, getBoardFinances in lib/finance.ts,
//! components/finance/BoardFinanceClient.tsx and BurnChart.tsx, saveBoardFinance in lib/actions/finance.ts,
//! ensureProjectFromContract in lib/contract-billing.ts and lib/contracts/project-fill.ts).
//! Owners (ADMIN) and Finance see costs (approved hours × pay rate) and change the project's finance settings. Managers
//! see hours and margin, never pay or amounts. Everyone else gets a 404. Finances belong to the project (the main
//! board): a sub-board answers with its parent's id so the page moves there, and sub-board time rolls up.
use crate::auth::Me;
use crate::boards::VISIBLE;
use crate::contract_text::{as_kind, parse_terms};
use crate::finance::{can_see_pay, rate_history};
use crate::finance_math::{self as fm, billing_label, js_round, money};
use crate::shared::{audit, local_date, local_midnight, week_start};
use crate::{util, ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const H: f64 = 3600.0;
const BILLINGS: [&str; 3] = ["TIME", "FIXED", "MILESTONE"];

fn is_manager(me: &Me) -> bool { me.role == "ADMIN" || me.role == "MANAGER" }
fn as_billing(b: Option<&str>) -> &'static str { b.and_then(|b| BILLINGS.iter().find(|x| **x == b).copied()).unwrap_or("TIME") }
fn hrs(sec: f64) -> i64 { js_round(sec / H) }
fn d_mmm(d: NaiveDateTime) -> String { local_date(d).format("%-d %b").to_string() }
fn d_mmm_y(d: NaiveDateTime) -> String { local_date(d).format("%-d %b %Y").to_string() }
fn ymd(d: NaiveDateTime) -> String { local_date(d).format("%Y-%m-%d").to_string() }
fn iso_week(d: NaiveDate) -> String { format!("W{}", d.iso_week().week()) }
fn not_found() -> ApiError { ApiError::not_found("Not found") }

// ───────────── What a contract says about its project (project-fill.ts) ─────────────

/// projectFillFromTerms(): how the client pays, the price or milestones, the go-live and the hours budget.
pub(crate) fn project_fill(kind: Option<&str>, terms: Option<&str>) -> Option<Value> {
    let t = parse_terms(terms)?;
    let cur = t.common.currency.clone();
    match as_kind(kind) {
        Some("MILESTONES") if t.milestones.as_ref().is_some_and(|m| !m.is_empty()) => {
            let ms = t.milestones.unwrap_or_default();
            let mut dues: Vec<&str> = ms.iter().map(|m| m.due.as_str()).filter(|d| !d.is_empty()).collect();
            dues.sort();
            let total: i64 = ms.iter().map(|m| m.fee_cents).sum();
            Some(json!({
                "billing": "MILESTONE", "valueCents": if total > 0 { Some(total) } else { None }, "currency": cur,
                "milestones": ms.iter().map(|m| json!({ "title": m.title, "date": m.due, "amountCents": m.fee_cents })).collect::<Vec<_>>(),
                "goLive": dues.last(), "budgetHours": null,
            }))
        }
        Some("FIXED") if t.fixed.is_some() => {
            let f = t.fixed.unwrap();
            Some(json!({ "billing": "FIXED", "valueCents": if f.price_cents > 0 { Some(f.price_cents) } else { None }, "milestones": [],
                "goLive": if f.deadline.is_empty() { None } else { Some(f.deadline) }, "budgetHours": null, "currency": cur }))
        }
        Some("HOURLY") if t.hourly.is_some() => {
            let h = t.hourly.unwrap();
            Some(json!({ "billing": "TIME", "valueCents": null, "milestones": [], "goLive": null,
                "budgetHours": h.estimate_hours.filter(|x| *x != 0.0).map(|x| js_round(x)), "currency": cur }))
        }
        Some("RETAINER") if t.retainer.is_some() => {
            let r = t.retainer.unwrap();
            Some(json!({ "billing": null, "valueCents": null, "milestones": [], "goLive": null,
                "budgetHours": r.hours_included.filter(|x| *x != 0.0).map(|x| js_round(x)), "currency": cur }))
        }
        _ => None,
    }
}

/// ensureProjectFromContract(): a project linked to a contract takes how the client pays, the price or milestones and
/// the go-live from it while it has none of those yet (it never overwrites what an owner entered).
async fn ensure_from_contract(db: &sqlx::PgPool, board: &str) -> Result<bool, ApiError> {
    let f: Option<(Option<String>, Option<i32>, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "contractId", "valueCents", "goLiveAt" from "BoardFinance" where "boardId" = $1"#)
        .bind(board).fetch_optional(db).await?;
    let Some((Some(cid), None, None)) = f else { return Ok(false) };
    let priced: i64 = sqlx::query_scalar(r#"select count(*) from "Milestone" where "boardId" = $1 and "amountCents" is not null"#).bind(board).fetch_one(db).await?;
    if priced > 0 { return Ok(false); }
    let k: Option<(Option<String>, Option<String>)> = sqlx::query_as(r#"select kind, terms from "Contract" where id = $1"#).bind(&cid).fetch_optional(db).await?;
    let Some(fill) = k.and_then(|(kind, terms)| project_fill(kind.as_deref(), terms.as_deref())) else { return Ok(false) };
    let day = |s: Option<&str>| s.and_then(fm::parse_iso).map(local_midnight);
    let go_live = fill["goLive"].as_str();
    // "On delivery" milestones have no date in the contract: they take the go-live (else the last dated one).
    let mut dated: Vec<&str> = fill["milestones"].as_array().map(|a| a.iter().filter_map(|m| m["date"].as_str()).filter(|d| !d.is_empty()).collect()).unwrap_or_default();
    dated.sort();
    let fallback = go_live.or(dated.last().copied());
    let budget: Option<Option<i32>> = sqlx::query_scalar(r#"select "budgetHours" from "Board" where id = $1"#).bind(board).fetch_optional(db).await?;
    let mut tx = db.begin().await?;
    sqlx::query(r#"update "BoardFinance" set billing = coalesce($2, billing), "valueCents" = $3, "goLiveAt" = $4 where "boardId" = $1"#)
        .bind(board).bind(fill["billing"].as_str()).bind(fill["valueCents"].as_i64().map(|v| v as i32)).bind(day(go_live)).execute(&mut *tx).await?;
    for m in fill["milestones"].as_array().into_iter().flatten() {
        let date = m["date"].as_str().filter(|d| !d.is_empty()).or(fallback);
        let Some(date) = day(date) else { continue };
        sqlx::query(r#"insert into "Milestone" (id, "boardId", title, date, "amountCents") values ($1, $2, $3, $4, $5)"#)
            .bind(util::new_id()).bind(board).bind(m["title"].as_str().unwrap_or("")).bind(date).bind(m["amountCents"].as_i64().map(|v| v as i32)).execute(&mut *tx).await?;
    }
    if let (Some(h), None) = (fill["budgetHours"].as_i64(), budget.flatten()) {
        sqlx::query(r#"update "Board" set "budgetHours" = $2 where id = $1"#).bind(board).bind(h as i32).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(true)
}

// ───────────── The page ─────────────

#[derive(sqlx::FromRow)]
struct Fin {
    #[sqlx(rename = "clientId")] client_id: Option<String>, billing: String, #[sqlx(rename = "valueCents")] value_cents: Option<i32>, currency: String,
    #[sqlx(rename = "contractId")] contract_id: Option<String>, #[sqlx(rename = "goLiveAt")] go_live_at: Option<NaiveDateTime>, deliverables: Option<i32>,
}

fn card(label: &str, value: String, caption: String, extra: Option<Value>, bar: Option<(f64, &str)>) -> Value {
    json!({ "label": label, "value": value, "caption": caption, "extra": extra, "bar": bar.map(|(p, c)| json!({ "pct": p.clamp(0.0, 100.0), "color": c })) })
}

/// GET /api/boards/{id}/finances — getBoardFinances() and the page around it.
pub async fn page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let pay = can_see_pay(&me);
    if !pay && !is_manager(&me) { return Err(not_found()); }
    let id: String = id.chars().take(40).collect();
    let board: Option<(String, String, Option<String>, Option<String>, Option<i32>, NaiveDateTime)> = sqlx::query_as(&format!(
        r#"select b.id, b.name, b.description, b."parentBoardId", b."budgetHours", b."createdAt" from "Board" b where b.id = $3 and {VISIBLE}"#))
        .bind(&me.id).bind(me.privileged()).bind(&id).fetch_optional(db).await?;
    let (_, name, description, parent, _, _) = board.ok_or_else(not_found)?;
    // Finances belong to the project (the main board): a sub-board sends you to its parent.
    if let Some(p) = parent { return Ok(Json(json!({ "redirect": format!("/boards/{p}/finances") }))); }
    ensure_from_contract(db, &id).await?;
    let (budget_hours, created): (Option<i32>, NaiveDateTime) = sqlx::query_as(r#"select "budgetHours", "createdAt" from "Board" where id = $1"#).bind(&id).fetch_one(db).await?;
    let fin: Option<Fin> = sqlx::query_as(r#"select "clientId", billing, "valueCents", currency, "contractId", "goLiveAt", deliverables from "BoardFinance" where "boardId" = $1"#)
        .bind(&id).fetch_optional(db).await?;
    let managers_see: Option<bool> = sqlx::query_scalar(r#"select "managersSeeHours" from "ProjectBudget" where "boardId" = $1"#).bind(&id).fetch_optional(db).await?;
    type Ms = (String, String, NaiveDateTime, Option<i32>, Option<String>);
    let milestones: Vec<Ms> = sqlx::query_as(r#"select id, title, date, "amountCents", "invoiceId" from "Milestone" where "boardId" = $1 order by date asc"#).bind(&id).fetch_all(db).await?;

    // Time on the project and its sub-boards.
    type E = (String, String, NaiveDateTime, i32, bool, Option<String>);
    let entries: Vec<E> = sqlx::query_as(
        r#"select e.id, e."userId", e."startedAt", e."durationSec", e.billable, t.labels from "TimeEntry" e join "Task" t on t.id = e."taskId"
           where (t."boardId" = $1 or t."boardId" in (select id from "Board" where "parentBoardId" = $1)) and e."endedAt" is not null"#,
    ).bind(&id).fetch_all(db).await?;
    let users: Vec<String> = entries.iter().map(|e| e.1.clone()).collect::<HashSet<_>>().into_iter().collect();
    let people: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "User" where id = any($1)"#).bind(&users).fetch_all(db).await?.into_iter().collect();
    let approved: HashSet<(String, NaiveDate)> = sqlx::query_as::<_, (String, NaiveDateTime)>(r#"select "userId", "weekStart" from "Timesheet" where "userId" = any($1) and status = 'APPROVED'"#)
        .bind(&users).fetch_all(db).await?.into_iter().map(|(u, w)| (u, local_date(w))).collect();
    let wk = |d: NaiveDateTime| week_start(local_date(d));
    let ok = |u: &str, d: NaiveDateTime| approved.contains(&(u.to_string(), wk(d)));
    let used: f64 = entries.iter().map(|e| e.3 as f64).sum();
    let out_of_scope: f64 = entries.iter().filter(|e| crate::contracts::out_of_scope(e.5.as_deref().unwrap_or(""))).map(|e| e.3 as f64).sum();

    // Team: approved hours per person × the pay rate in force now.
    let mut per: HashMap<&str, f64> = HashMap::new();
    for e in &entries { if ok(&e.1, e.2) { *per.entry(e.1.as_str()).or_default() += e.3 as f64; } }
    let now = util::now();
    let rates: HashMap<String, i32> = sqlx::query_as::<_, (String, i32)>(
        r#"select distinct on ("userId") "userId", "rateCents" from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2 order by "userId", "effectiveFrom" desc, "createdAt" desc"#,
    ).bind(&users).bind(now).fetch_all(db).await?.into_iter().collect();
    let mut team: Vec<(String, String, f64, i64, i64)> = per.iter().filter(|(_, s)| **s > 0.0).map(|(u, s)| {
        let rate = rates.get(*u).copied().unwrap_or(0) as i64;
        (u.to_string(), people.get(*u).cloned().unwrap_or_else(|| "Unknown".into()), *s, rate, js_round((s / H) * rate as f64))
    }).collect();
    team.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    let cost: i64 = team.iter().map(|t| t.4).sum();
    let appr: f64 = team.iter().map(|t| t.2).sum();
    let avg = if appr > 0.0 { cost as f64 / (appr / H) } else { 0.0 };

    // Weekly burn: cumulative hours by ISO week from the first logged week to go-live (26 weeks at most).
    let this_week = week_start(local_date(now));
    let first = entries.iter().map(|e| e.2).min().map(wk).unwrap_or_else(|| wk(created));
    let go_live = fin.as_ref().and_then(|f| f.go_live_at).or(milestones.last().map(|m| m.2)).map(local_date).unwrap_or(this_week + Duration::days(21));
    let last_week = week_start(go_live.max(this_week));
    let mut weeks = vec![];
    let mut w = first;
    while w <= last_week && weeks.len() < 26 { weeks.push(w); w += Duration::days(7); }
    let mut by_week: HashMap<NaiveDate, f64> = HashMap::new();
    for e in &entries { *by_week.entry(wk(e.2)).or_default() += e.3 as f64; }
    let past: Vec<NaiveDate> = weeks.iter().copied().filter(|w| *w <= this_week).collect();
    let mut cum = 0.0;
    let actual: Vec<Value> = past.iter().map(|w| { cum += by_week.get(w).copied().unwrap_or(0.0); json!({ "week": iso_week(*w), "hours": cum / H }) }).collect();
    let recent: Vec<f64> = past.iter().rev().take(4).map(|w| by_week.get(w).copied().unwrap_or(0.0)).collect();
    let rate = if recent.is_empty() { 0.0 } else { recent.iter().sum::<f64>() / recent.len() as f64 };
    let future: Vec<NaiveDate> = weeks.iter().copied().filter(|w| *w > this_week).collect();
    let mut forecast = vec![json!({ "week": iso_week(this_week), "hours": used / H })];
    forecast.extend(future.iter().enumerate().map(|(i, w)| json!({ "week": iso_week(*w), "hours": (used + rate * (i as f64 + 1.0)) / H })));
    let forecast_sec = used + rate * future.len() as f64;

    // Milestones with the invoice that billed each one.
    let inv_ids: Vec<String> = milestones.iter().filter_map(|m| m.4.clone()).collect();
    let invoices: HashMap<String, (String, String)> = sqlx::query_as::<_, (String, String, String)>(r#"select id, number, status from "Invoice" where id = any($1)"#)
        .bind(&inv_ids).fetch_all(db).await?.into_iter().map(|(i, n, s)| (i, (n, s))).collect();

    // Margin. Hourly: (client rate × approved billable hours) − payroll cost. Fixed / milestones: against the value.
    let billing = as_billing(fin.as_ref().map(|f| f.billing.as_str()));
    let client = fin.as_ref().and_then(|f| f.client_id.clone());
    let hourly = client.is_some() && billing == "TIME";
    let value = fin.as_ref().and_then(|f| f.value_cents).map(|v| v as i64);
    let budget_hours = if !pay && managers_see == Some(false) { None } else { budget_hours };
    let budget_sec = budget_hours.unwrap_or(0) as f64 * H;
    let (planned, forecast_margin) = if hourly {
        let hist = rate_history(db, &[client.clone().unwrap_or_default()]).await?;
        let h = hist.get(client.as_deref().unwrap_or(""));
        let mut rev = 0i64;
        for e in entries.iter().filter(|e| e.4 && ok(&e.1, e.2)) {
            if let Some(c) = crate::finance::rate_at(h, e.2).and_then(|r| r.hourly_cents()) { rev += js_round((e.3 as f64 / H) * c as f64); }
        }
        let hr = crate::finance::rate_at(h, now).and_then(|r| r.hourly_cents()).filter(|c| *c != 0).map(|c| c as f64);
        (match hr { Some(h) if avg != 0.0 => Some((h - avg) / h), _ => None }, (rev > 0).then(|| (rev - cost) as f64 / rev as f64))
    } else {
        let v = value.filter(|v| *v != 0).map(|v| v as f64);
        (match v { Some(v) if budget_sec != 0.0 && avg != 0.0 => Some((v - budget_sec / H * avg) / v), _ => None },
         match v { Some(v) if avg != 0.0 => Some((v - forecast_sec / H * avg) / v), _ => None })
    };

    let contract: Option<(String, String, String, Option<NaiveDateTime>, Option<NaiveDateTime>)> = match fin.as_ref().and_then(|f| f.contract_id.clone()) {
        Some(c) => sqlx::query_as(r#"select id, title, status, "completedAt", "sentAt" from "Contract" where id = $1"#).bind(c).fetch_optional(db).await?,
        None => None,
    };
    let cur = fin.as_ref().map(|f| f.currency.clone()).unwrap_or_else(|| "GBP".into());
    let fixed = fin.is_some() && billing != "TIME";

    // ── Cards ──
    let ms_total: i64 = milestones.iter().map(|m| m.3.unwrap_or(0) as i64).sum();
    let ms_billed = milestones.iter().filter(|m| m.4.is_some()).count();
    let c1 = if billing == "MILESTONE" && fin.is_some() {
        card("Milestones", if pay { if ms_total != 0 { money(ms_total, &cur, false) } else { "—".into() } } else { milestones.len().to_string() },
            if milestones.is_empty() { "Add milestones in Finance settings".into() } else { format!("{ms_billed} of {} invoiced", milestones.len()) }, None, None)
    } else {
        card(if fixed { "Contract value" } else { "Billing" },
            match (fixed, value) { (true, Some(v)) if v != 0 => money(v, &cur, false), (true, _) => "—".into(), _ => "Hourly".into() },
            if fixed { format!("Fixed price{}", contract.as_ref().and_then(|c| c.3).map(|d| format!(" · signed {}", d_mmm(d))).unwrap_or_default()) } else { "Approved hours × the client’s rate card".into() },
            None, None)
    };
    let used_pct = (budget_sec > 0.0).then(|| js_round(used / budget_sec * 100.0));
    let c2 = card("Hours used", format!("{} h", hrs(used)),
        if budget_sec > 0.0 { format!("of {} h budget · {}%", hrs(budget_sec), used_pct.unwrap_or(0)) } else { "No hours budget set".into() },
        used_pct.map(|p| json!({ "text": format!("{p}%"), "class": if p > 90 { "text-delayed" } else { "text-warning" } })),
        used_pct.map(|p| (p as f64, if p > 90 { "bg-delayed" } else { "bg-warning" })));
    let cost_pct = match value { Some(v) if v != 0 => (js_round(cost as f64 / v as f64 * 100.0)).min(100) as f64, _ => 0.0 };
    let c3 = if pay { card("Cost to date", money(cost, &cur, false), "team pay rates × approved hours".into(), None, Some((cost_pct, "bg-brand"))) }
        else { card("Cost to date", "Hidden".into(), "Owner and Finance only".into(), None, None) };
    let drop = match (forecast_margin, planned) { (Some(f), Some(p)) => Some(js_round((p - f) * 100.0)), _ => None };
    let c4 = card("Forecast margin", forecast_margin.map(|f| format!("{}%", js_round(f * 100.0))).unwrap_or_else(|| "—".into()),
        match planned {
            Some(p) => format!("planned {}% · forecast {} h total", js_round(p * 100.0), hrs(forecast_sec)),
            None if fixed => "Set a price, budget and pay rates to forecast".into(),
            None => "Margin is tracked on fixed-price and milestone projects".into(),
        },
        drop.filter(|d| *d != 0).map(|d| json!({ "text": format!("{} {}", if d > 0 { "▼" } else { "▲" }, d.abs()) + " pts", "class": if d > 0 { "text-delayed" } else { "text-delivered" },
            "label": format!("{} points {} plan", d.abs(), if d > 0 { "below" } else { "above" }) })),
        forecast_margin.map(|f| ((f * 100.0).max(0.0), if f < planned.unwrap_or(0.0) { "bg-delayed" } else { "bg-delivered" })));

    // ── Side cards ──
    let ms_rows: Vec<Value> = milestones.iter().map(|m| {
        let inv = m.4.as_ref().and_then(|i| invoices.get(i).map(|v| (i.clone(), v.clone())));
        json!({
            "title": m.1, "date": d_mmm_y(m.2), "amount": if pay { m.3.map(|a| money(a as i64, &cur, false)) } else { None },
            "invoice": inv.map(|(iid, (_, st))| json!({ "id": iid, "label": if st == "PAID" { "Paid" } else { "Invoiced" } })),
        })
    }).collect();
    let contract_v = contract.as_ref().map(|c| {
        let mut kv = vec![json!([c.1, match (c.3, c.4) { (Some(d), _) => d_mmm(d), (None, Some(s)) => format!("sent {}", d_mmm(s)), _ => "draft".into() }]), json!(["Billing", billing_label(billing)])];
        if let Some(d) = fin.as_ref().and_then(|f| f.deliverables) { kv.push(json!(["Scope", format!("{d} deliverables")])); }
        kv.push(json!(["Out of scope logged", format!("{} h", hrs(out_of_scope))]));
        json!({ "id": c.0, "signed": c.2 == "COMPLETED", "kv": kv })
    });
    let team_rows: Vec<Value> = team.iter().map(|t| json!({
        "name": t.1, "hours": format!("{} h", hrs(t.2)),
        "rate": if pay { Some(if t.3 > 0 { format!("× {}", money(t.3, &cur, false)) } else { String::new() }) } else { None },
        "noRate": pay && t.3 <= 0, "cost": if pay { Some(money(t.4, &cur, false)) } else { None },
    })).collect();

    let mut out = json!({
        "id": id, "name": name, "description": description.filter(|d| !d.trim().is_empty()), "money": pay, "isAdmin": me.role == "ADMIN",
        "billing": billing, "fixed": fixed, "cards": [c1, c2, c3, c4],
        "burn": { "weeks": weeks.iter().map(|w| iso_week(*w)).collect::<Vec<_>>(), "current": iso_week(this_week), "actual": actual, "forecast": forecast, "budget": budget_sec / H },
        "milestones": ms_rows, "contract": contract_v,
        "team": team_rows, "total": if pay { money(cost, &cur, false) } else { format!("{} h", hrs(appr)) },
    });
    if pay { out["editor"] = editor(db, &id, fin.as_ref(), billing, &milestones, &invoices, budget_hours).await?; }
    Ok(Json(out))
}

/// "Finance settings": the clients, this client's contracts (signed first, then sent; a stored link stays listed),
/// and the form's starting values.
async fn editor(db: &sqlx::PgPool, board: &str, fin: Option<&Fin>, billing: &str, ms: &[(String, String, NaiveDateTime, Option<i32>, Option<String>)],
    invoices: &HashMap<String, (String, String)>, budget_hours: Option<i32>) -> Result<Value, ApiError> {
    let clients: Vec<(String, String, String, String)> = sqlx::query_as(r#"select id, name, currency, "defaultBilling" from "Client" order by name"#).fetch_all(db).await?;
    let client_id = fin.and_then(|f| f.client_id.clone());
    let mut contracts: Vec<Value> = vec![];
    if let Some(cid) = &client_id {
        let ob = crate::clients::onboarding(db, std::slice::from_ref(cid)).await?;
        let mut wanted: Vec<String> = ob.get(cid).map(|o| o.contracts.iter().filter(|k| k.status == "COMPLETED" || k.status == "SENT").map(|k| k.id.clone()).collect()).unwrap_or_default();
        if let Some(c) = fin.and_then(|f| f.contract_id.clone()) { if !wanted.contains(&c) { wanted.push(c); } }
        if !wanted.is_empty() {
            let mut list: Vec<(String, String, Option<String>, Option<String>, String, Option<NaiveDateTime>, NaiveDateTime)> =
                sqlx::query_as(r#"select id, title, kind, terms, status, "completedAt", "createdAt" from "Contract" where id = any($1)"#).bind(&wanted).fetch_all(db).await?;
            list.sort_by(|a, b| (b.4 == "COMPLETED").cmp(&(a.4 == "COMPLETED")).then(b.5.unwrap_or(b.6).cmp(&a.5.unwrap_or(a.6))));
            let cname = clients.iter().find(|c| &c.0 == cid).map(|c| c.1.clone());
            contracts = list.into_iter().map(|c| json!({
                "id": c.0, "title": c.1, "fill": project_fill(c.2.as_deref(), c.3.as_deref()), "client": cname, "signed": c.5.map(d_mmm_y),
            })).collect();
        }
    }
    Ok(json!({
        "clients": clients.iter().map(|c| json!({ "id": c.0, "name": c.1, "currency": c.2, "defaultBilling": as_billing(Some(&c.3)) })).collect::<Vec<_>>(),
        "contracts": contracts,
        "initial": {
            "boardId": board, "clientId": client_id, "billing": billing, "linked": fin.is_some(), "valueCents": fin.and_then(|f| f.value_cents),
            "budgetHours": budget_hours, "goLive": fin.and_then(|f| f.go_live_at).map(ymd), "contractId": fin.and_then(|f| f.contract_id.clone()),
            "deliverables": fin.and_then(|f| f.deliverables),
            "milestones": ms.iter().map(|m| json!({ "id": m.0, "title": m.1, "date": ymd(m.2), "amountCents": m.3,
                "invoice": m.4.as_ref().and_then(|i| invoices.get(i)).map(|v| v.0.clone()) })).collect::<Vec<_>>(),
        },
    }))
}

// ───────────── Save (saveBoardFinance) ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MsIn { id: Option<String>, title: String, date: String, amount_cents: i64 }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveIn {
    client_id: Option<String>, billing: String, value_cents: Option<i64>, milestones: Option<Vec<MsIn>>, budget_hours: Option<i64>,
    go_live: Option<String>, contract_id: Option<String>, deliverables: Option<i64>,
}

fn id_ok(s: &str) -> bool { !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }
const MAX_CENTS: i64 = 1_000_000_000_00;

/// POST /api/boards/{id}/finances — owners and Finance only.
pub async fn save(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<SaveIn>) -> ApiResult<Value> {
    let db = &state.db;
    if !can_see_pay(&me) { return Err(not_found()); }
    util::hit(&format!("board-finance:{}", me.id), 60, 60).map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many changes — wait a moment and try again".into()))?;
    let bad = |m: &str| Err(ApiError::bad(m));
    if !id_ok(&id) || p.client_id.as_deref().is_some_and(|c| !id_ok(c)) || p.contract_id.as_deref().is_some_and(|c| !id_ok(c)) { return bad("Invalid request"); }
    if !BILLINGS.contains(&p.billing.as_str()) { return bad("Invalid request"); }
    if p.value_cents.is_some_and(|v| !(0..=MAX_CENTS).contains(&v)) { return bad("Invalid amount"); }
    if p.budget_hours.is_some_and(|v| !(0..=100_000).contains(&v)) || p.deliverables.is_some_and(|v| !(0..=10_000).contains(&v)) { return bad("Invalid number"); }
    let go_live = match p.go_live.as_deref() { Some(s) => Some(fm::parse_iso(s).filter(|_| s.len() == 10).ok_or_else(|| ApiError::bad("Invalid date"))?), None => None };
    let board: Option<String> = sqlx::query_scalar(r#"select name from "Board" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some(board_name) = board else { return bad("Unknown board") };
    let client: Option<(String, String, String)> = match &p.client_id {
        Some(c) => Some(sqlx::query_as(r#"select id, name, currency from "Client" where id = $1"#).bind(c).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown client"))?),
        None => None,
    };
    if let Some(c) = &p.contract_id {
        let ok: bool = sqlx::query_scalar(r#"select exists(select 1 from "Contract" where id = $1)"#).bind(c).fetch_one(db).await?;
        if !ok { return bad("Unknown contract"); }
    }
    let ms = if p.billing == "MILESTONE" { Some(p.milestones.unwrap_or_default()) } else { None };
    let mut parsed: Vec<(Option<String>, String, NaiveDate, i64)> = vec![];
    if let Some(ms) = &ms {
        if ms.len() > 30 { return bad("Up to 30 milestones"); }
        let existing: Vec<(String, String, Option<i32>, Option<String>)> = sqlx::query_as(r#"select id, title, "amountCents", "invoiceId" from "Milestone" where "boardId" = $1"#).bind(&id).fetch_all(db).await?;
        for m in ms {
            let title = m.title.trim();
            if title.is_empty() { return bad("Give each milestone a name"); }
            if title.chars().count() > 80 { return bad("Milestone names can be up to 80 characters"); }
            if !(0..=MAX_CENTS).contains(&m.amount_cents) { return bad("Invalid amount"); }
            let Some(date) = fm::parse_iso(&m.date).filter(|_| m.date.len() == 10) else { return bad("Give each milestone a date") };
            if let Some(mid) = &m.id { if !existing.iter().any(|e| &e.0 == mid) { return bad("Unknown milestone"); } }
            parsed.push((m.id.clone(), title.to_string(), date, m.amount_cents));
        }
        for e in existing.iter().filter(|e| e.3.is_some()) {
            let Some(m) = parsed.iter().find(|m| m.0.as_deref() == Some(e.0.as_str())) else { return Err(ApiError::bad(format!("{} has been invoiced, so it can't be removed", e.1))) };
            if Some(m.3) != e.2.map(|a| a as i64) { return Err(ApiError::bad(format!("{} has been invoiced, so its amount can't change", e.1))); }
        }
    }
    let value = if p.billing == "FIXED" { p.value_cents } else if ms.is_some() { Some(parsed.iter().map(|m| m.3).sum::<i64>()).filter(|v| *v != 0) } else { None };
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "BoardFinance" ("boardId", "clientId", billing, "valueCents", currency, "goLiveAt", "contractId", deliverables) values ($1, $2, $3, $4, $5, $6, $7, $8)
        on conflict ("boardId") do update set "clientId" = $2, billing = $3, "valueCents" = $4, currency = $5, "goLiveAt" = $6, "contractId" = $7, deliverables = $8"#)
        .bind(&id).bind(client.as_ref().map(|c| &c.0)).bind(&p.billing).bind(value.map(|v| v as i32)).bind(client.as_ref().map(|c| c.2.as_str()).unwrap_or("GBP"))
        .bind(go_live.map(local_midnight)).bind(&p.contract_id).bind(p.deliverables.map(|d| d as i32)).execute(&mut *tx).await?;
    sqlx::query(r#"update "Board" set "budgetHours" = $2, client = coalesce($3, client) where id = $1"#)
        .bind(&id).bind(p.budget_hours.map(|h| h as i32)).bind(client.as_ref().map(|c| &c.1)).execute(&mut *tx).await?;
    // An hours budget set in Finance → Budgets follows the project's hours budget.
    if let Some(h) = p.budget_hours.filter(|h| *h != 0) {
        sqlx::query(r#"update "ProjectBudget" set hours = $2 where "boardId" = $1 and type = 'HOURS'"#).bind(&id).bind(h as i32).execute(&mut *tx).await?;
    }
    if ms.is_some() {
        let keep: Vec<String> = parsed.iter().filter_map(|m| m.0.clone()).collect();
        sqlx::query(r#"delete from "Milestone" where "boardId" = $1 and "invoiceId" is null and not (id = any($2))"#).bind(&id).bind(&keep).execute(&mut *tx).await?;
        for (mid, title, date, amount) in &parsed {
            match mid {
                Some(mid) => { sqlx::query(r#"update "Milestone" set title = $2, date = $3, "amountCents" = $4 where id = $1"#).bind(mid).bind(title).bind(local_midnight(*date)).bind(*amount as i32).execute(&mut *tx).await?; }
                None => { sqlx::query(r#"insert into "Milestone" (id, "boardId", title, date, "amountCents") values ($1, $2, $3, $4, $5)"#).bind(util::new_id()).bind(&id).bind(title).bind(local_midnight(*date)).bind(*amount as i32).execute(&mut *tx).await?; }
            }
        }
    }
    tx.commit().await?;
    let detail = format!("project finances{}", client.as_ref().map(|c| format!(" · {}", c.1)).unwrap_or_default());
    audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&id, &board_name)), Some(&detail)).await;
    Ok(Json(json!({ "ok": "Project finances saved." })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fill_from_terms() {
        let ms = r#"{"milestones":[{"title":"Discovery","due":"2026-03-01","feeCents":500000},{"title":"Launch","due":"","feeCents":700000}],"common":{"paymentTermsDays":30,"currency":"GBP"}}"#;
        let f = project_fill(Some("MILESTONES"), Some(ms)).unwrap();
        assert_eq!(f["billing"], "MILESTONE");
        assert_eq!(f["valueCents"], 1_200_000);
        assert_eq!(f["goLive"], "2026-03-01");
        assert_eq!(f["milestones"][1]["date"], "");
        let hourly = r#"{"hourly":{"rateCents":9000,"estimateHours":120.4,"cap":""},"common":{"paymentTermsDays":30,"currency":"EUR"}}"#;
        let f = project_fill(Some("HOURLY"), Some(hourly)).unwrap();
        assert_eq!((f["billing"].as_str(), f["budgetHours"].as_i64(), f["currency"].as_str()), (Some("TIME"), Some(120), Some("EUR")));
        assert!(project_fill(Some("LEGAL"), Some(hourly)).is_none());
        assert!(project_fill(Some("FIXED"), None).is_none());
    }
    #[test]
    fn weeks() { assert_eq!(iso_week(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()), "W50"); assert_eq!(hrs(5400.0), 2); }
}
