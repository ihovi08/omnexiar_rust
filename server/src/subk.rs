//! People → Contractors (lib/subcontractors.ts + lib/actions/subcontractors.ts onboarding part). A contractor is a staff
//! account (role MEMBER) plus a Subcontractor row. Owners and Finance see the list and each one's onboarding, payments
//! and invoices; members are sent to /dashboard and managers get a 404. Only owners change anything.
//! Not here: starting a brand-new contract from a template (owners make it in Contracts and link it), bank details for
//! Wise, the contractor's own invoices (Invoices) and Finance → Bills.
use crate::contract_text::{as_kind, parse_terms, terms_summary, Terms};
use crate::finance::{can_see_pay, ld, limit, period_of};
use crate::finance_math::{self as fm, d_mmm, d_mmm_y};
use crate::shared::{audit, local_midnight};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{Duration, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const BASE: &str = "/team/subcontractors";

fn status_label(s: &str) -> (&'static str, &'static str) {
    match s { "ACTIVE" => ("Active", "tag-done"), "CONTRACT_SENT" => ("Contract sent", "tag-progress"), "ENDED" => ("Ended", "tag-new"), _ => ("Onboarding", "tag-neutral") }
}
fn kind_label(k: &str) -> &str { match k { "INDIVIDUAL" => "Individual", "COMPANY" => "Company", x => x } }
fn contract_label(k: &str) -> Option<&'static str> { match k { "HOURLY" => Some("Hourly"), "FIXED" => Some("Fixed price"), "MILESTONES" => Some("Milestones"), _ => None } }
fn bill_label(s: &str) -> (&'static str, &'static str) {
    match s { "SUBMITTED" => ("Waiting for approval", "tag-progress"), "APPROVED" => ("Approved", "tag-warning"), "REJECTED" => ("Sent back", "tag-delayed"), "PAID" => ("Paid", "tag-done"), _ => ("Draft", "tag-neutral") }
}
/// displayStatus(): worked out from the contract so changes made on the Contracts pages show at once.
fn display_status(status: &str, ended: bool, setup: bool, contract: Option<&str>) -> &'static str {
    if ended || status == "ENDED" { "ENDED" } else if setup { "ACTIVE" } else if matches!(contract, Some("SENT") | Some("COMPLETED")) { "CONTRACT_SENT" } else { "INVITED" }
}
fn hm(sec: i64) -> String { let m = (sec as f64 / 60.0).round() as i64; format!("{}:{:02}", m / 60, m % 60) }
fn hours(h: f64) -> String { if h.fract() == 0.0 { format!("{}", h as i64) } else { format!("{h}") } }
fn id40(s: &str) -> Result<String, ApiError> { if s.is_empty() || s.len() > 64 { Err(ApiError::bad("Invalid input")) } else { Ok(s.to_string()) } }
fn owner(me: &Me) -> Result<(), ApiError> { if me.role == "ADMIN" { Ok(()) } else { Err(ApiError::forbidden("Only owners can do that.")) } }
fn dev_links() -> bool { std::env::var("DEV_INVITE_LINKS").map(|v| v == "1").unwrap_or(false) }
const NO_MAIL: &str = "Sending invitations needs email, which isn't in the Rust build yet.";

/// People pages: owners, managers and Finance. Members → /dashboard; anyone without pay access → 404.
fn gate(me: &Me) -> Result<(), ApiError> {
    if !matches!(me.role.as_str(), "ADMIN" | "MANAGER" | "FINANCE") { return Err(ApiError::forbidden("People is for owners, managers and Finance.")); }
    if !can_see_pay(me) { return Err(ApiError::not_found("Not found")); }
    Ok(())
}

#[derive(sqlx::FromRow, Clone)]
struct Sub {
    id: String, #[sqlx(rename = "userId")] user_id: Option<String>, email: String, name: String, kind: String,
    #[sqlx(rename = "legalName")] legal_name: String, #[sqlx(rename = "companyNumber")] company_number: Option<String>,
    #[sqlx(rename = "taxId")] tax_id: Option<String>, address: Option<String>, currency: String,
    #[sqlx(rename = "contractId")] contract_id: Option<String>, status: String,
    #[sqlx(rename = "hourlyRateCents")] hourly_rate_cents: Option<i32>, #[sqlx(rename = "estimateHours")] estimate_hours: Option<f64>,
    #[sqlx(rename = "setupAt")] setup_at: Option<NaiveDateTime>, #[sqlx(rename = "bankSummary")] bank_summary: Option<String>,
    #[sqlx(rename = "createdAt")] created_at: NaiveDateTime, #[sqlx(rename = "endedAt")] ended_at: Option<NaiveDateTime>,
}
const SUB_SQL: &str = r#"select id, "userId", email, name, kind, "legalName", "companyNumber", "taxId", address, currency, "contractId", status,
    "hourlyRateCents", "estimateHours", "setupAt", "bankSummary", "createdAt", "endedAt" from "Subcontractor""#;

async fn load(db: &sqlx::PgPool, id: &str) -> Result<Sub, ApiError> {
    sqlx::query_as::<_, Sub>(&format!("{SUB_SQL} where id = $1")).bind(id).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown contractor"))
}

#[derive(Deserialize)]
pub struct PageQuery { id: Option<String> }

/// GET /api/subcontractors?id= — the list, the selected contractor and (owners) what the dialogs offer.
pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<PageQuery>) -> ApiResult<Value> {
    gate(&me)?;
    let db = &state.db;
    let is_owner = me.role == "ADMIN";
    let invoicing = crate::finance::invoicing_on(db).await?;
    let rows: Vec<Sub> = sqlx::query_as(&format!(r#"{SUB_SQL} order by "endedAt" asc, name asc"#)).fetch_all(db).await?;
    let cids: Vec<String> = rows.iter().filter_map(|r| r.contract_id.clone()).collect();
    let contracts: HashMap<String, (String, Option<String>)> = sqlx::query_as::<_, (String, String, Option<String>)>(r#"select id, status, kind from "Contract" where id = any($1)"#)
        .bind(&cids).fetch_all(db).await?.into_iter().map(|(i, s, k)| (i, (s, k))).collect();
    let counts: HashMap<String, (i64, i64)> = sqlx::query_as::<_, (String, i64, i64)>(
        r#"select "subcontractorId", count(*) filter (where status = 'SUBMITTED'), count(*) filter (where status = 'APPROVED') from "SubcontractorInvoice" group by 1"#,
    ).fetch_all(db).await?.into_iter().map(|(i, a, b)| (i, (a, b))).collect();
    let current = q.id.as_deref().and_then(|id| rows.iter().find(|r| r.id == id)).or(rows.first()).cloned();
    let items: Vec<Value> = rows.iter().map(|r| {
        let c = r.contract_id.as_ref().and_then(|i| contracts.get(i));
        let st = display_status(&r.status, r.ended_at.is_some(), r.setup_at.is_some(), c.map(|c| c.0.as_str()));
        let (label, tag) = status_label(st);
        let (waiting, to_pay) = counts.get(&r.id).copied().unwrap_or((0, 0));
        let ck = c.and_then(|c| c.1.clone());
        let mut line = vec![kind_label(&r.kind).to_string()];
        match &ck { Some(k) => if let Some(l) = contract_label(k) { line.push(l.into()) }, None => line.push("no contract".into()) }
        if waiting > 0 { line.push(format!("{waiting} to approve")); }
        if to_pay > 0 { line.push(format!("{to_pay} to pay")); }
        json!({ "id": r.id, "href": format!("{BASE}?id={}", r.id), "name": r.legal_name, "status": label, "tag": tag,
                "active": current.as_ref().map(|c| c.id == r.id).unwrap_or(false), "line": line.join(" · ") })
    }).collect();

    let detail = match &current { Some(s) => Some(detail(db, s, is_owner, invoicing).await?), None => None };
    let (boards, managers, link_contracts) = if is_owner {
        let boards: Vec<Value> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "Board" where "archivedAt" is null and "parentBoardId" is null order by name"#)
            .fetch_all(db).await?.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
        let uid = current.as_ref().and_then(|c| c.user_id.clone());
        let managers: Vec<Value> = match &uid {
            Some(u) => sqlx::query_as::<_, (String, String)>(r#"select id, name from "User" where active and role in ('MANAGER', 'ADMIN') and id <> $1 order by name"#)
                .bind(u).fetch_all(db).await?.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect(),
            None => vec![],
        };
        let cs: Vec<Value> = sqlx::query_as::<_, (String, String, Option<String>, String)>(
            r#"select id, title, kind, status from "Contract" where kind in ('HOURLY', 'FIXED', 'MILESTONES') and status in ('DRAFT', 'SENT', 'COMPLETED')
               and id not in (select "contractId" from "Subcontractor" where "contractId" is not null)
               and id not in (select "contractId" from "BoardFinance" where "contractId" is not null)
               order by "createdAt" desc limit 100"#,
        ).fetch_all(db).await?.into_iter().map(|(id, title, kind, status)| {
            let k = kind.unwrap_or_default();
            json!({ "id": id, "label": format!("{title} · {} · {}", contract_label(&k).unwrap_or(&k), status.to_lowercase()) })
        }).collect();
        (boards, managers, cs)
    } else { (vec![], vec![], vec![]) };
    Ok(Json(json!({ "owner": is_owner, "clientsTab": is_owner || invoicing, "items": items, "detail": detail, "boards": boards, "managers": managers, "contracts": link_contracts })))
}

async fn detail(db: &sqlx::PgPool, s: &Sub, is_owner: bool, bills: bool) -> Result<Value, ApiError> {
    #[derive(sqlx::FromRow)]
    struct C { id: String, title: String, status: String, kind: Option<String>, terms: Option<String>, #[sqlx(rename = "completedAt")] completed_at: Option<NaiveDateTime> }
    let contract: Option<C> = match &s.contract_id {
        Some(cid) => sqlx::query_as(r#"select id, title, status, kind, terms, "completedAt" from "Contract" where id = $1"#).bind(cid).fetch_optional(db).await?,
        None => None,
    };
    let signers: Vec<(String, String)> = match &contract {
        Some(c) => sqlx::query_as(r#"select name, status from "Signer" where "contractId" = $1 order by "order""#).bind(&c.id).fetch_all(db).await?,
        None => vec![],
    };
    let user: Option<(String, String, Option<NaiveDateTime>, Option<String>, Option<String>)> = match &s.user_id {
        Some(u) => sqlx::query_as(r#"select u.id, u.name, u."lastLoginAt", u."managerId", m.name from "User" u left join "User" m on m.id = u."managerId" where u.id = $1"#)
            .bind(u).fetch_optional(db).await?,
        None => None,
    };
    let invite: Option<(String, NaiveDateTime)> = sqlx::query_as(r#"select id, "expiresAt" from "Invite" where email = $1 and "usedAt" is null and role <> 'CLIENT' order by "createdAt" desc limit 1"#)
        .bind(&s.email).fetch_optional(db).await?;
    let boards: Vec<(String, String)> = sqlx::query_as(r#"select b.id, b.name from "SubcontractorProject" p join "Board" b on b.id = p."boardId" where p."subcontractorId" = $1 order by b.name"#)
        .bind(&s.id).fetch_all(db).await?;
    let st = display_status(&s.status, s.ended_at.is_some(), s.setup_at.is_some(), contract.as_ref().map(|c| c.status.as_str()));
    let (label, tag) = status_label(st);
    let cur = s.currency.as_str();
    let kind = contract.as_ref().and_then(|c| as_kind(c.kind.as_deref()));
    let terms: Option<Terms> = contract.as_ref().and_then(|c| parse_terms(c.terms.as_deref()));
    let signed = contract.as_ref().map(|c| c.status == "COMPLETED").unwrap_or(false);

    // Payment schedule (fixed price / milestones).
    let items: Vec<(String, i32, String, Option<NaiveDateTime>, Option<String>, Option<String>)> = sqlx::query_as(
        r#"select i.title, i."amountCents", i.currency, i."dueDate", v.number, v.status from "SubcontractorItem" i
           left join "SubcontractorInvoiceLine" l on l."itemId" = i.id left join "SubcontractorInvoice" v on v.id = l."invoiceId"
           where i."subcontractorId" = $1 order by i."contractId", i.position"#,
    ).bind(&s.id).fetch_all(db).await?;

    // Account · Contract · Payments.
    let now = util::now();
    let account_body = match &user {
        Some(u) => format!("{} joined{}", u.1, u.2.map(|d| format!(" · last signed in {}", d_mmm(ld(d)))).unwrap_or_default()),
        None if invite.as_ref().map(|i| i.1 >= now).unwrap_or(false) => format!("Invited {} · waiting for them to join", s.email),
        None => format!("{} hasn’t joined yet", s.email),
    };
    let waiting: Vec<String> = signers.iter().filter(|x| x.1 != "SIGNED").map(|x| x.0.clone()).collect();
    let contract_body = match &contract {
        None => "No contract yet. Their pay is set by the signed contract.".to_string(),
        Some(c) if c.status == "COMPLETED" => format!("{} · signed{}", c.title, c.completed_at.map(|d| format!(" {}", d_mmm(ld(d)))).unwrap_or_default()),
        Some(c) if c.status == "SENT" => format!("{} sent{}", c.title, if waiting.is_empty() { String::new() } else { format!(" · waiting for {}", waiting.join(", ")) }),
        Some(c) if c.status == "DRAFT" => format!("{} is a draft", c.title),
        Some(c) => format!("{} · {}", c.title, c.status.to_lowercase()),
    };
    let contract_action = match &contract {
        None => if is_owner && s.ended_at.is_none() { json!({ "type": "start" }) } else { Value::Null },
        Some(c) if c.status == "VOIDED" || c.status == "DECLINED" => if is_owner && s.ended_at.is_none() { json!({ "type": "start" }) } else { Value::Null },
        Some(c) if c.status == "DRAFT" => if is_owner { json!({ "type": "send", "href": format!("/contracts/{}", c.id) }) } else { Value::Null },
        Some(c) => if is_owner { json!({ "type": "open", "href": format!("/contracts/{}", c.id) }) } else { Value::Null },
    };
    let pay_body = if s.setup_at.is_none() { "Set up automatically when the contract is signed".to_string() }
        else if let Some(r) = s.hourly_rate_cents { format!("{} / h from approved time{}", fm::money(r as i64, cur, true), s.estimate_hours.map(|e| format!(" · estimate {} h", hours(e))).unwrap_or_default()) }
        else { format!("{} {} to invoice · {}", items.len(), if items.len() == 1 { "payment" } else { "payments" }, fm::money(items.iter().map(|i| i.1 as i64).sum(), cur, false)) };
    let steps = vec![
        json!({ "title": "Account", "done": user.is_some(), "body": account_body, "action": if is_owner && user.is_none() { json!({ "type": "invite" }) } else { Value::Null } }),
        json!({ "title": "Contract", "done": signed, "body": contract_body, "action": contract_action }),
        json!({ "title": "Payments", "done": s.setup_at.is_some(), "body": pay_body, "action": Value::Null }),
    ];

    let pay = match (signed, kind, &terms) {
        (true, Some(k), Some(t)) => {
            let mut rows: Vec<Value> = terms_summary(Some(k), Some(t)).into_iter().map(|(a, b)| json!([a, b])).collect();
            if let (Some(est), Some(uid)) = (s.estimate_hours, &s.user_id) {
                let since = local_midnight(period_of(ld(s.created_at)).0);
                let (sec,): (Option<i64>,) = sqlx::query_as(r#"select sum("durationSec")::bigint from "TimeEntry" where "userId" = $1 and "endedAt" is not null and source <> 'LEAVE' and "startedAt" >= $2"#)
                    .bind(uid).bind(since).fetch_one(db).await?;
                rows.push(json!(["Tracked against the estimate", format!("{} of {} h", hm(sec.unwrap_or(0)), hours(est))]));
            }
            let list: Vec<Value> = items.iter().map(|(title, amount, c, due, num, status)| {
                let (l, tg) = match (num, status) { (Some(n), Some(st)) => { let (l, tg) = bill_label(st); (format!("{n} · {l}"), tg) } _ => ("Not invoiced".to_string(), "tag-neutral") };
                json!({ "title": title, "due": due.map(|d| format!("Due {}", d_mmm_y(d.date()))).unwrap_or_else(|| "On delivery".into()), "amount": fm::money(*amount as i64, c, true), "label": l, "tag": tg })
            }).collect();
            json!({ "rows": rows, "items": list })
        }
        _ => Value::Null,
    };

    let invoices: Vec<Value> = sqlx::query_as::<_, (String, String, String, i32, String, Option<NaiveDateTime>)>(
        r#"select id, number, status, "totalCents", currency, "submittedAt" from "SubcontractorInvoice" where "subcontractorId" = $1 and status <> 'DRAFT' order by "createdAt" desc"#,
    ).bind(&s.id).fetch_all(db).await?.into_iter().map(|(id, number, status, total, c, sent)| {
        let (l, tg) = bill_label(&status);
        json!({ "id": id, "number": number, "sent": sent.map(|d| format!("Sent {}", d_mmm(ld(d)))).unwrap_or_default(), "amount": fm::money(total as i64, &c, true), "label": l, "tag": tg,
                "href": if bills { json!(format!("/finance?tab=bills&bill={id}")) } else { Value::Null } })
    }).collect();

    let mut details: Vec<Value> = vec![json!([if s.kind == "COMPANY" { "Registered name" } else { "Legal name" }, s.legal_name])];
    if let Some(n) = &s.company_number { details.push(json!(["Company number", n])); }
    details.push(json!(["VAT / tax number", s.tax_id.clone().unwrap_or_else(|| "—".into())]));
    details.push(json!(["Address", s.address.clone().unwrap_or_else(|| "—".into())]));
    details.push(json!(["Invoices in", s.currency]));
    details.push(json!(["Projects", if boards.is_empty() { "—".to_string() } else { boards.iter().map(|b| b.1.clone()).collect::<Vec<_>>().join(", ") }]));

    let mut sub = vec![kind_label(&s.kind).to_string()];
    if s.legal_name != s.name { sub.push(s.name.clone()); }
    sub.push(s.email.clone());
    if let Some(l) = kind.and_then(contract_label) { sub.push(l.into()); }
    let current = steps.iter().position(|x| !x["done"].as_bool().unwrap_or(false));
    Ok(json!({
        "id": s.id, "legalName": s.legal_name, "status": label, "tag": tag, "sub": sub.join(" · "), "ended": s.ended_at.is_some(),
        "progress": match current { None => format!("All steps done — {} can invoice", s.legal_name), Some(i) => format!("Step {} of 3", i + 1) },
        "current": current, "steps": steps, "pay": pay, "invoices": invoices, "details": details,
        "user": user.map(|u| json!({ "id": u.0, "name": u.1, "managerId": u.3, "managerName": u.4 })),
        "bank": s.bank_summary.clone().unwrap_or_else(|| "Connect Wise in Settings → Integrations & API keys to pay with Wise".into()),
        "edit": { "kind": s.kind, "name": s.name, "email": s.email, "legalName": if s.legal_name == s.name { String::new() } else { s.legal_name.clone() },
                  "companyNumber": s.company_number.clone().unwrap_or_default(), "taxId": s.tax_id.clone().unwrap_or_default(), "address": s.address.clone().unwrap_or_default(),
                  "boardIds": boards.iter().map(|b| b.0.clone()).collect::<Vec<_>>() },
    }))
}

// ───────────── Actions (owners) ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetailsBody { kind: String, name: String, legal_name: String, company_number: String, tax_id: String, address: String, board_ids: Vec<String> }

fn clip(s: &str, n: usize, what: &str) -> Result<String, ApiError> {
    let t = s.trim().to_string();
    if t.chars().count() > n { return Err(ApiError::bad(format!("{what} is too long"))); }
    Ok(t)
}

/// Main boards only (a sub-board belongs to its project).
async fn check_boards(db: &sqlx::PgPool, ids: &[String]) -> Result<Vec<String>, ApiError> {
    let uniq: Vec<String> = ids.iter().cloned().collect::<HashSet<_>>().into_iter().collect();
    if uniq.is_empty() { return Ok(vec![]); }
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(r#"select id, "parentBoardId" from "Board" where id = any($1) and "archivedAt" is null"#).bind(&uniq).fetch_all(db).await?;
    if rows.len() != uniq.len() { return Err(ApiError::bad("One of the projects no longer exists")); }
    let mut out: Vec<String> = vec![];
    for (id, parent) in rows { let m = parent.unwrap_or(id); if !out.contains(&m) { out.push(m); } }
    Ok(out)
}

/// Restricted boards (they have a members list) need the contractor on it; open boards are open to them already.
async fn join_restricted(db: &sqlx::PgPool, user: &str, boards: &[String]) -> Result<(), ApiError> {
    if boards.is_empty() { return Ok(()); }
    sqlx::query(r#"insert into "BoardMember" ("boardId", "userId", role) select b.id, $2, 'EDITOR' from "Board" b
                   where b.id = any($1) and exists(select 1 from "BoardMember" m where m."boardId" = b.id) on conflict do nothing"#)
        .bind(boards).bind(user).execute(db).await?;
    Ok(())
}

/// POST /api/subcontractors/{id} — updateSubcontractor (the email can't change).
pub async fn update(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<DetailsBody>) -> ApiResult<Value> {
    owner(&me)?;
    limit(&me, "subk-edit", 60, 60)?;
    let db = &state.db;
    if b.kind != "INDIVIDUAL" && b.kind != "COMPANY" { return Err(ApiError::bad("Invalid input")); }
    let name = clip(&b.name, 100, "Name")?;
    if name.chars().count() < 2 { return Err(ApiError::bad("Enter their name")); }
    let legal = clip(&b.legal_name, 160, "Legal name")?;
    let cno = clip(&b.company_number, 40, "Company number")?;
    let tax = clip(&b.tax_id, 40, "Tax number")?;
    let addr = clip(&b.address, 300, "Address")?;
    if b.board_ids.len() > 20 { return Err(ApiError::bad("Pick up to 20 projects")); }
    for x in &b.board_ids { id40(x)?; }
    let s = load(db, &id40(&id)?).await?;
    let boards = check_boards(db, &b.board_ids).await?;
    let opt = |v: &str| if v.is_empty() { None } else { Some(v.to_string()) };
    let mut tx = db.begin().await?;
    sqlx::query(r#"update "Subcontractor" set kind = $2, name = $3, "legalName" = $4, "companyNumber" = $5, "taxId" = $6, address = $7, "updatedAt" = $8 where id = $1"#)
        .bind(&s.id).bind(&b.kind).bind(&name).bind(if legal.is_empty() { &name } else { &legal }).bind(opt(&cno)).bind(opt(&tax)).bind(opt(&addr)).bind(util::now())
        .execute(&mut *tx).await?;
    sqlx::query(r#"delete from "SubcontractorProject" where "subcontractorId" = $1 and not ("boardId" = any($2))"#).bind(&s.id).bind(&boards).execute(&mut *tx).await?;
    for bid in &boards {
        sqlx::query(r#"insert into "SubcontractorProject" ("subcontractorId", "boardId") values ($1, $2) on conflict do nothing"#).bind(&s.id).bind(bid).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if let Some(u) = &s.user_id { join_restricted(db, u, &boards).await?; }
    audit(db, "SUBCONTRACTOR_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&s.id, &s.legal_name)), Some(&format!("details · {} project(s)", boards.len()))).await;
    Ok(Json(json!({ "ok": "Saved." })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractBody { mode: String, contract_id: Option<String> }

/// POST /api/subcontractors/{id}/contract — link an existing Hourly, Fixed price or Milestones contract.
/// Starting a new contract from a template isn't in the Rust build: owners make it in Contracts → New contract.
pub async fn set_contract(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ContractBody>) -> ApiResult<Value> {
    owner(&me)?;
    limit(&me, "subk-edit", 60, 60)?;
    let db = &state.db;
    let s = load(db, &id40(&id)?).await?;
    if s.ended_at.is_some() { return Err(ApiError::bad("This contractor has ended")); }
    if b.mode != "existing" { return Err(ApiError::bad("Starting a new contract from here isn’t in the Rust build yet. Create it in Contracts, then link it here.")); }
    let Some(cid) = b.contract_id.filter(|c| !c.is_empty()) else { return Err(ApiError::bad("Pick the contract")) };
    if let Some(cur) = &s.contract_id {
        let st: Option<(String,)> = sqlx::query_as(r#"select status from "Contract" where id = $1"#).bind(cur).fetch_optional(db).await?;
        if st.map(|x| x.0 == "SENT").unwrap_or(false) { return Err(ApiError::bad("Their contract is out for signature. Void it on the contract page first.")); }
    }
    let c: Option<(String, Option<String>)> = sqlx::query_as(r#"select status, kind from "Contract" where id = $1"#).bind(id40(&cid)?).fetch_optional(db).await?;
    let Some((status, kind)) = c else { return Err(ApiError::bad("That contract no longer exists")) };
    if contract_label(kind.as_deref().unwrap_or("")).is_none() { return Err(ApiError::bad("Pick an Hourly, Fixed price or Milestones contract")); }
    if status == "VOIDED" || status == "DECLINED" { return Err(ApiError::bad("That contract was voided or declined")); }
    let (other,): (bool,) = sqlx::query_as(r#"select exists(select 1 from "Subcontractor" where "contractId" = $1 and id <> $2)"#).bind(&cid).bind(&s.id).fetch_one(db).await?;
    if other { return Err(ApiError::bad("That contract already belongs to another contractor")); }
    let (client,): (bool,) = sqlx::query_as(r#"select exists(select 1 from "BoardFinance" where "contractId" = $1)"#).bind(&cid).fetch_one(db).await?;
    if client { return Err(ApiError::bad("That contract is linked to a client project, so it can’t pay a contractor")); }
    sqlx::query(r#"update "Subcontractor" set "contractId" = $2, "updatedAt" = $3 where id = $1"#).bind(&s.id).bind(&cid).bind(util::now()).execute(db).await?;
    if status == "SENT" { sqlx::query(r#"update "Subcontractor" set status = 'CONTRACT_SENT' where id = $1"#).bind(&s.id).execute(db).await?; }
    if status == "COMPLETED" { setup_from_signed(db, &cid).await?; }
    audit(db, "SUBCONTRACTOR_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&s.id, &s.legal_name)), Some("linked an existing contract")).await;
    Ok(Json(json!({ "ok": "Contract updated." })))
}

/// setupFromSignedContract(): a signed contract sets its contractor up (cost rate or payment schedule). Safe to run again.
pub(crate) async fn setup_from_signed(db: &sqlx::PgPool, contract_id: &str) -> Result<bool, ApiError> {
    let s: Option<Sub> = sqlx::query_as(&format!(r#"{SUB_SQL} where "contractId" = $1 limit 1"#)).bind(contract_id).fetch_optional(db).await?;
    let Some(s) = s else { return Ok(false) };
    let c: Option<(String, Option<String>, Option<String>, Option<NaiveDateTime>, String, String)> =
        sqlx::query_as(r#"select status, kind, terms, "completedAt", "createdById", title from "Contract" where id = $1"#).bind(contract_id).fetch_optional(db).await?;
    let Some((status, kind, terms, completed, created_by, title)) = c else { return Ok(true) };
    if status != "COMPLETED" || s.ended_at.is_some() { return Ok(true); }
    let kind = kind.unwrap_or_default();
    let Some(t) = parse_terms(terms.as_deref()) else { return Ok(true) };
    if contract_label(&kind).is_none() { return Ok(true); }
    let currency = t.common.currency.clone();
    let projects: Vec<(String,)> = sqlx::query_as(r#"select "boardId" from "SubcontractorProject" where "subcontractorId" = $1"#).bind(&s.id).fetch_all(db).await?;
    let board = projects.first().map(|p| p.0.clone());
    let signed = completed.unwrap_or_else(util::now);
    let now = util::now();
    let mut rate: Option<i64> = None;
    let mut est: Option<f64> = None;
    if kind == "HOURLY" { if let Some(h) = &t.hourly {
        rate = Some(h.rate_cents); est = h.estimate_hours;
        if let Some(uid) = &s.user_id {
            let from = local_midnight(period_of(ld(signed)).0);
            let existing: Option<(String,)> = sqlx::query_as(r#"select id from "HourlyRate" where "userId" = $1 and "effectiveFrom" = $2"#).bind(uid).bind(from).fetch_optional(db).await?;
            match existing {
                None => { sqlx::query(r#"insert into "HourlyRate" (id, "userId", "rateCents", currency, "effectiveFrom", "setById") values ($1, $2, $3, $4, $5, $6)"#)
                    .bind(util::new_id()).bind(uid).bind(h.rate_cents as i32).bind(&currency).bind(from).bind(&created_by).execute(db).await?; }
                Some((rid,)) if s.setup_at.is_none() => { sqlx::query(r#"update "HourlyRate" set "rateCents" = $2, currency = $3 where id = $1"#).bind(rid).bind(h.rate_cents as i32).bind(&currency).execute(db).await?; }
                _ => {}
            }
        }
    } }
    let (have,): (i64,) = sqlx::query_as(r#"select count(*) from "SubcontractorItem" where "subcontractorId" = $1 and "contractId" = $2"#).bind(&s.id).bind(contract_id).fetch_one(db).await?;
    if (kind == "FIXED" || kind == "MILESTONES") && have == 0 {
        let day = |iso: &str| chrono::NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok().map(|d| d.and_hms_opt(0, 0, 0).unwrap());
        let on_sign = signed.date().and_hms_opt(0, 0, 0);
        let mut items: Vec<(&str, String, i64, Option<NaiveDateTime>)> = vec![];
        if let (true, Some(f)) = (kind == "FIXED", &t.fixed) {
            let first = ((f.price_cents * f.split) as f64 / 100.0).round() as i64;
            if f.split > 0 && f.split < 100 {
                items.push(("FIXED", "Payment 1 · on signing".into(), first, on_sign));
                let t2 = format!("Payment 2 · on delivery{}", if f.deliverables.is_empty() { String::new() } else { format!(" · {}", f.deliverables) });
                items.push(("FIXED", t2.chars().take(200).collect(), f.price_cents - first, day(&f.deadline)));
            } else {
                let t1 = if f.deliverables.is_empty() { "Fixed price".to_string() } else { format!("Fixed price · {}", f.deliverables) };
                items.push(("FIXED", t1.chars().take(200).collect(), f.price_cents, if f.split == 100 { on_sign } else { day(&f.deadline) }));
            }
        }
        if kind == "MILESTONES" { for m in t.milestones.iter().flatten() { items.push(("MILESTONE", m.title.clone(), m.fee_cents, day(&m.due))); } }
        for (i, (k, title, amount, due)) in items.into_iter().enumerate() {
            sqlx::query(r#"insert into "SubcontractorItem" (id, "subcontractorId", "contractId", kind, title, "amountCents", currency, "dueDate", position, "boardId") values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#)
                .bind(util::new_id()).bind(&s.id).bind(contract_id).bind(k).bind(title).bind(amount as i32).bind(&currency).bind(due).bind(i as i32).bind(&board)
                .execute(db).await?;
        }
    }
    sqlx::query(r#"update "Subcontractor" set status = 'ACTIVE', currency = $2, "setupAt" = coalesce("setupAt", $3),
                   "hourlyRateCents" = case when $4 then $5 else "hourlyRateCents" end, "estimateHours" = case when $4 then $6 else "estimateHours" end, "updatedAt" = $3 where id = $1"#)
        .bind(&s.id).bind(&currency).bind(now).bind(kind == "HOURLY").bind(rate.map(|r| r as i32)).bind(est).execute(db).await?;
    if s.setup_at.is_none() {
        let detail = format!("from signed contract “{title}” · {}", match rate { Some(r) if kind == "HOURLY" => format!("{:.2} {currency}/h", r as f64 / 100.0), _ => kind.to_lowercase() });
        audit(db, "SUBCONTRACTOR_SETUP", "MONEY", None, Some((&s.id, &s.legal_name)), Some(&detail)).await;
    }
    if let Some(u) = &s.user_id { join_restricted(db, u, &projects.into_iter().map(|p| p.0).collect::<Vec<_>>()).await?; }
    Ok(true)
}

/// POST /api/subcontractors/{id}/send — sends their draft contract for signature (same checks as Contracts → Send).
pub async fn send(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    let s = load(&state.db, &id40(&id)?).await?;
    let Some(cid) = s.contract_id.clone() else { return Err(ApiError::bad("There is no contract to send")) };
    let r = crate::contracts::send(State(state.clone()), me, headers, Path(cid)).await?;
    sqlx::query(r#"update "Subcontractor" set status = 'CONTRACT_SENT', "updatedAt" = $2 where id = $1"#).bind(&s.id).bind(util::now()).execute(&state.db).await?;
    let warning = r.0.get("warning").and_then(|w| w.as_str()).map(|w| format!(" {w}")).unwrap_or_default();
    Ok(Json(json!({ "ok": format!("Contract sent for signature.{warning}") })))
}

/// POST /api/subcontractors/{id}/invite — resendSubcontractorInvite (single-use, 7 days; the link only with DEV_INVITE_LINKS=1).
pub async fn invite(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    if util::hit(&format!("subk-invite:{}", me.id), 10, 600).is_err() { return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many invitations — wait a few minutes and try again".into())); }
    let db = &state.db;
    let s = load(db, &id40(&id)?).await?;
    let (taken,): (bool,) = sqlx::query_as(r#"select exists(select 1 from "User" where lower(email) = lower($1))"#).bind(&s.email).fetch_one(db).await?;
    if s.user_id.is_some() || taken { return Err(ApiError::bad("They already have an account")); }
    if !dev_links() { return Err(ApiError::bad(NO_MAIL)); }
    use base64::Engine;
    use rand::RngCore;
    use sha2::{Digest, Sha256};
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    let hash = Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let now = util::now();
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where email = $1 and "usedAt" is null"#).bind(&s.email).bind(now).execute(db).await?;
    sqlx::query(r#"insert into "Invite" (id, email, role, "tokenHash", "invitedById", "expiresAt", "createdAt") values ($1, $2, 'MEMBER', $3, $4, $5, $6)"#)
        .bind(util::new_id()).bind(&s.email).bind(&hash).bind(&me.id).bind(now + Duration::days(7)).bind(now).execute(db).await?;
    audit(db, "INVITE_SENT", "PEOPLE", Some((&me.id, &me.name)), Some(("", &s.email)), Some("as contractor (member)")).await;
    let base = std::env::var("APP_URL").unwrap_or_else(|_| "http://localhost:3000".into());
    Ok(Json(json!({ "ok": format!("Invitation sent to {}.", s.email), "link": format!("{base}/register?invite={token}") })))
}

/// Signs the account out everywhere and releases its reports and MCP tokens (end and delete).
async fn deactivate(db: &sqlx::PgPool, user: &str) -> Result<String, ApiError> {
    let (name,): (String,) = sqlx::query_as(r#"update "User" set active = false, "sessionVersion" = "sessionVersion" + 1 where id = $1 returning name"#).bind(user).fetch_one(db).await?;
    sqlx::query(r#"update "User" set "managerId" = null where "managerId" = $1"#).bind(user).execute(db).await?;
    sqlx::query(r#"update "McpToken" set "revokedAt" = $2 where "userId" = $1 and "revokedAt" is null"#).bind(user).bind(util::now()).execute(db).await?;
    Ok(name)
}

/// POST /api/subcontractors/{id}/end — no new invoices; their account is deactivated.
pub async fn end(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    let db = &state.db;
    let s = load(db, &id40(&id)?).await?;
    if s.ended_at.is_some() { return Ok(Json(json!({ "ok": "Already ended." }))); }
    if s.user_id.as_deref() == Some(me.id.as_str()) { return Err(ApiError::bad("You can't end your own contract")); }
    let now = util::now();
    sqlx::query(r#"update "Subcontractor" set status = 'ENDED', "endedAt" = $2, "updatedAt" = $2 where id = $1"#).bind(&s.id).bind(now).execute(db).await?;
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where email = $1 and "usedAt" is null and "expiresAt" > $2"#).bind(&s.email).bind(now).execute(db).await?;
    if let Some(u) = &s.user_id {
        let name = deactivate(db, u).await?;
        audit(db, "USER_DEACTIVATED", "PEOPLE", Some((&me.id, &me.name)), Some((u, &name)), None).await;
    }
    audit(db, "SUBCONTRACTOR_ENDED", "PEOPLE", Some((&me.id, &me.name)), Some((&s.id, &s.legal_name)), None).await;
    Ok(Json(json!({ "ok": format!("{} has ended and their account is deactivated. Invoices already sent can still be approved and paid.", s.legal_name) })))
}

/// POST /api/subcontractors/{id}/delete — only while nothing was approved or paid (end them instead).
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    let db = &state.db;
    let s = load(db, &id40(&id)?).await?;
    if s.user_id.as_deref() == Some(me.id.as_str()) { return Err(ApiError::bad("You can't delete your own contractor record")); }
    let (kept,): (i64,) = sqlx::query_as(
        r#"select count(*) from "SubcontractorInvoice" v where v."subcontractorId" = $1 and (v.status in ('APPROVED', 'PAID') or v."approvedAt" is not null
           or exists(select 1 from "SubcontractorPayment" p where p."invoiceId" = v.id))"#,
    ).bind(&s.id).fetch_one(db).await?;
    if kept > 0 { return Err(ApiError::bad(format!("{} has approved or paid invoices, which are kept for your records. End their contract instead.", s.legal_name))); }
    let now = util::now();
    sqlx::query(r#"delete from "Subcontractor" where id = $1"#).bind(&s.id).execute(db).await?;
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where email = $1 and "usedAt" is null and "expiresAt" > $2"#).bind(&s.email).bind(now).execute(db).await?;
    if let Some(u) = &s.user_id { deactivate(db, u).await?; }
    audit(db, "SUBCONTRACTOR_DELETED", "PEOPLE", Some((&me.id, &me.name)), Some((&s.id, &s.legal_name)), None).await;
    Ok(Json(json!({ "ok": format!("{} was deleted.", s.legal_name) })))
}
