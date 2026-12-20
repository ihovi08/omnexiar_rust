//! Contractor invoices. Finance → Bills (components/subcontractors/BillsTab.tsx, BillActions.tsx): owners and Finance
//! approve them, send them back with a reason and record payments. Invoices (top menu) at /my-invoices
//! (app/(app)/my-invoices/page.tsx, MyInvoicesClient.tsx): a contractor makes an invoice from approved time (hourly
//! contracts) or from the contract's open payments, adds their number, VAT and PDF, and sends it for approval.
//! lib/subcontractors.ts, lib/actions/subcontractors.ts, /api/subcontractor-invoices/[id]/file.
//! A contractor only ever reaches their own rows; drafts never show in Finance. Paying with Wise isn't in the Rust build.
use crate::auth::Me;
use crate::finance::{can_see_pay, limit, pay_only, project_name};
use crate::finance_math::money;
use crate::finance_staff::*;
use crate::shared::{local_date, local_midnight, week_start};
use crate::{util, ApiError, ApiResult, Shared};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const WISE_NOTE: &str = "Paying with Wise isn’t set up in this version. Pay them another way, then record the payment here.";

#[derive(sqlx::FromRow, Clone)]
struct Inv {
    id: String,
    #[sqlx(rename = "subcontractorId")] sub_id: String,
    number: String,
    kind: String,
    status: String,
    currency: String,
    #[sqlx(rename = "subtotalCents")] subtotal: i32,
    #[sqlx(rename = "taxPct")] tax_pct: f64,
    #[sqlx(rename = "taxCents")] tax: i32,
    #[sqlx(rename = "totalCents")] total: i32,
    #[sqlx(rename = "periodStart")] period_start: Option<NaiveDateTime>,
    #[sqlx(rename = "periodEnd")] period_end: Option<NaiveDateTime>,
    notes: Option<String>,
    #[sqlx(rename = "fileKey")] file_key: Option<String>,
    #[sqlx(rename = "fileName")] file_name: Option<String>,
    #[sqlx(rename = "rejectReason")] reject_reason: Option<String>,
    #[sqlx(rename = "submittedAt")] submitted_at: Option<NaiveDateTime>,
    #[sqlx(rename = "approvedAt")] approved_at: Option<NaiveDateTime>,
    #[sqlx(rename = "approvedById")] approved_by: Option<String>,
    #[sqlx(rename = "rejectedAt")] rejected_at: Option<NaiveDateTime>,
    #[sqlx(rename = "rejectedById")] rejected_by: Option<String>,
    #[sqlx(rename = "paidAt")] paid_at: Option<NaiveDateTime>,
}
const INV: &str = r#"select id, "subcontractorId", number, kind, status, currency, "subtotalCents", "taxPct", "taxCents", "totalCents", "periodStart", "periodEnd", notes,
    "fileKey", "fileName", "rejectReason", "submittedAt", "approvedAt", "approvedById", "rejectedAt", "rejectedById", "paidAt", "createdAt" from "SubcontractorInvoice""#;

#[derive(sqlx::FromRow, Clone)]
struct Sub {
    id: String,
    #[sqlx(rename = "userId")] user_id: Option<String>,
    name: String,
    #[sqlx(rename = "legalName")] legal_name: String,
    currency: String,
    #[sqlx(rename = "contractId")] contract_id: Option<String>,
    #[sqlx(rename = "hourlyRateCents")] hourly: Option<i32>,
    #[sqlx(rename = "estimateHours")] estimate: Option<f64>,
    #[sqlx(rename = "setupAt")] setup_at: Option<NaiveDateTime>,
    #[sqlx(rename = "bankSummary")] bank: Option<String>,
    #[sqlx(rename = "endedAt")] ended_at: Option<NaiveDateTime>,
    #[sqlx(rename = "createdAt")] created_at: NaiveDateTime,
}
const SUB: &str = r#"select id, "userId", name, "legalName", currency, "contractId", "hourlyRateCents", "estimateHours", "setupAt", "bankSummary", "endedAt", status, "createdAt" from "Subcontractor""#;

#[derive(sqlx::FromRow, Clone)]
struct Line {
    #[sqlx(rename = "invoiceId")] invoice_id: String,
    kind: String,
    description: String,
    quantity: f64,
    #[sqlx(rename = "unitCents")] unit: i32,
    #[sqlx(rename = "amountCents")] amount: i32,
}
#[derive(sqlx::FromRow, Clone)]
struct Payment {
    #[sqlx(rename = "invoiceId")] invoice_id: String,
    #[sqlx(rename = "amountCents")] amount: i32,
    currency: String,
    #[sqlx(rename = "paidAt")] paid_at: NaiveDateTime,
    method: String,
    reference: Option<String>,
    status: String,
    error: Option<String>,
    #[sqlx(rename = "recordedById")] recorded_by: String,
}

async fn lines_of(db: &sqlx::PgPool, ids: &[String]) -> Result<Vec<Line>, ApiError> {
    Ok(sqlx::query_as(r#"select id, "invoiceId", kind, description, quantity, "unitCents", "amountCents" from "SubcontractorInvoiceLine" where "invoiceId" = any($1) order by position"#).bind(ids).fetch_all(db).await?)
}
async fn payments_of(db: &sqlx::PgPool, ids: &[String]) -> Result<Vec<Payment>, ApiError> {
    Ok(sqlx::query_as(r#"select id, "invoiceId", "amountCents", currency, "paidAt", method, reference, status, error, "recordedById" from "SubcontractorPayment" where "invoiceId" = any($1) order by "createdAt""#)
        .bind(ids).fetch_all(db).await?)
}
fn balance_of(inv: &Inv, pays: &[Payment]) -> (i64, i64, i64) {
    bill_balance(inv.total as i64, &pays.iter().filter(|p| p.invoice_id == inv.id).map(|p| (p.amount as i64, p.status.clone())).collect::<Vec<_>>())
}
/// billTotals(): tax and total from the subtotal.
fn totals(subtotal: i64, tax_pct: f64) -> (i64, i64) { let t = js_round(subtotal as f64 * tax_pct / 100.0); (t, subtotal + t) }
fn line_qty(l: &Line, cur: &str, bills: bool) -> String {
    if l.kind == "HOURS" { format!("{} h × {}", num(l.quantity), money(l.unit as i64, cur, true)) } else if bills { "1 item".into() } else { String::new() }
}
fn by_currency(xs: &[(String, i64)]) -> String {
    let mut m: Vec<(String, i64)> = vec![];
    for (c, n) in xs { match m.iter_mut().find(|x| &x.0 == c) { Some(x) => x.1 += n, None => m.push((c.clone(), *n)) } }
    if m.is_empty() { money(0, "GBP", false) } else { m.iter().map(|(c, n)| money(*n, c, false)).collect::<Vec<_>>().join(" + ") }
}

// ───────────── Finance → Bills ─────────────

const FILTERS: [(&str, &str, Option<&str>); 5] = [("all", "All", None), ("submitted", "To approve", Some("SUBMITTED")), ("approved", "To pay", Some("APPROVED")), ("rejected", "Sent back", Some("REJECTED")), ("paid", "Paid", Some("PAID"))];
fn href(tab: &str, f: &str, sel_key: &str, sel: Option<&str>) -> String {
    let mut q = format!("/finance?tab={tab}");
    if f != "all" { q.push_str(&format!("&status={f}")); }
    if let Some(s) = sel { q.push_str(&format!("&{sel_key}={s}")); }
    q
}

#[derive(Deserialize)]
pub struct BillsQ { status: Option<String>, bill: Option<String> }

/// GET /api/finance/bills?status=&bill=: every invoice that has left draft.
pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<BillsQ>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    let all: Vec<Inv> = sqlx::query_as(&format!(r#"{INV} where status <> 'DRAFT' order by "submittedAt" desc, "createdAt" desc"#)).fetch_all(db).await?;
    if all.is_empty() { return Ok(Json(json!({ "empty": true }))); }
    let filter = FILTERS.iter().find(|f| Some(f.0) == q.status.as_deref()).unwrap_or(&FILTERS[0]);
    let subs: HashMap<String, Sub> = sqlx::query_as::<_, Sub>(&format!(r#"{SUB} where id = any($1)"#)).bind(all.iter().map(|i| i.sub_id.clone()).collect::<Vec<_>>())
        .fetch_all(db).await?.into_iter().map(|s| (s.id.clone(), s)).collect();
    let ids: Vec<String> = all.iter().map(|i| i.id.clone()).collect();
    let pays = payments_of(db, &ids).await?;
    let bal: HashMap<String, (i64, i64, i64)> = all.iter().map(|i| (i.id.clone(), balance_of(i, &pays))).collect();
    let rows: Vec<&Inv> = all.iter().filter(|i| filter.2.is_none_or(|s| i.status == s)).collect();
    let pick = q.bill.as_deref().and_then(|b| all.iter().find(|i| i.id == b)).or_else(|| rows.iter().find(|i| i.status == "SUBMITTED").copied()).or_else(|| rows.first().copied());
    let count = |s: &str| all.iter().filter(|i| i.status == s).count();
    let to_pay: Vec<&Inv> = all.iter().filter(|i| i.status == "APPROVED").collect();
    let tiles = json!([
        { "label": "To approve", "value": count("SUBMITTED").to_string(), "caption": "Waiting for an owner or Finance" },
        { "label": "To pay", "value": by_currency(&to_pay.iter().map(|i| (i.currency.clone(), bal[&i.id].2)).collect::<Vec<_>>()),
          "caption": format!("{} approved {}", to_pay.len(), if to_pay.len() == 1 { "invoice" } else { "invoices" }) },
        { "label": "Sent back", "value": count("REJECTED").to_string(), "caption": "With the contractor to fix" },
        { "label": "Paid", "value": by_currency(&all.iter().filter(|i| i.status == "PAID").map(|i| (i.currency.clone(), i.total as i64)).collect::<Vec<_>>()), "caption": "All time" },
    ]);
    let filters: Vec<Value> = FILTERS.iter().map(|(k, l, st)| json!({ "key": k, "label": l, "href": href("bills", k, "bill", None), "active": *k == filter.0,
        "count": st.map(count).unwrap_or(all.len()) })).collect();
    let list: Vec<Value> = rows.iter().map(|i| {
        let s = &subs[&i.sub_id];
        json!({ "id": i.id, "href": href("bills", filter.0, "bill", Some(&i.id)), "name": s.legal_name,
            "sub": format!("{}{}", i.number, i.submitted_at.map(|t| format!(" · sent {}", dm(t))).unwrap_or_default()),
            "amount": money(i.total as i64, &i.currency, true), "tagClass": status_tag(&i.status),
            "tag": if bal[&i.id].1 > 0 && i.status == "APPROVED" { "Paying" } else { status_label(&i.status) }, "active": pick.is_some_and(|p| p.id == i.id) })
    }).collect();
    let panel = match pick { Some(p) => bill_panel(db, p, &subs[&p.sub_id], &pays).await?, None => Value::Null };
    let panel = crate::wise_payouts::with_bill(db, panel).await?; // === wise ===
    Ok(Json(json!({ "empty": false, "filter": filter.0, "tiles": tiles, "filters": filters, "rows": list, "panel": panel })))
}

async fn bill_panel(db: &sqlx::PgPool, inv: &Inv, sub: &Sub, all_pays: &[Payment]) -> Result<Value, ApiError> {
    let lines = lines_of(db, std::slice::from_ref(&inv.id)).await?;
    let pays: Vec<&Payment> = all_pays.iter().filter(|p| p.invoice_id == inv.id).collect();
    let contract: Option<String> = match &sub.contract_id { Some(c) => sqlx::query_scalar(r#"select title from "Contract" where id = $1"#).bind(c).fetch_optional(db).await?, None => None };
    let who = names(db, [inv.approved_by.clone(), inv.rejected_by.clone()].into_iter().flatten().chain(pays.iter().map(|p| p.recorded_by.clone())).collect()).await?;
    let nm = |id: &Option<String>| id.as_ref().and_then(|i| who.get(i).cloned()).unwrap_or_else(|| "—".into());
    let (paid, _pending, due) = balance_of(inv, all_pays);
    let cur = &inv.currency;
    let sub_line = [Some(if inv.kind == "HOURLY" { "Hourly · approved time".to_string() } else { "Fixed price / milestones".into() }),
        inv.period_start.zip(inv.period_end).map(|(a, b)| format!("{} – {}", dm(a), dmy(b))), contract].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let pending_wise = pays.iter().any(|p| p.method == "WISE" && (p.status == "PENDING_FUNDING" || p.status == "PROCESSING"));
    let mut history: Vec<[String; 2]> = vec![];
    if let Some(t) = inv.submitted_at { history.push([format!("Sent by {}", sub.name), dmy(t)]); }
    if let (Some(t), "REJECTED") = (inv.rejected_at, inv.status.as_str()) { history.push([format!("Sent back by {}", nm(&inv.rejected_by)), dmy(t)]); }
    if let Some(t) = inv.approved_at { history.push([format!("Approved by {}", nm(&inv.approved_by)), dmy(t)]); }
    if let Some(t) = inv.paid_at { history.push(["Paid".into(), dmy(t)]); }
    Ok(json!({
        "id": inv.id, "number": inv.number, "status": inv.status, "currency": cur, "title": format!("{} · {}", inv.number, sub.legal_name), "sub": sub_line,
        "tagClass": status_tag(&inv.status), "tag": status_label(&inv.status),
        "rejectReason": inv.reject_reason.clone().filter(|_| inv.status == "REJECTED"),
        "lines": lines.iter().map(|l| json!({ "description": l.description, "qty": line_qty(l, cur, true), "amount": money(l.amount as i64, cur, true) })).collect::<Vec<_>>(),
        "subtotal": money(inv.subtotal as i64, cur, true),
        "tax": (inv.tax_pct > 0.0).then(|| json!({ "label": format!("Tax {}%", num(inv.tax_pct)), "value": money(inv.tax as i64, cur, true) })),
        "total": money(inv.total as i64, cur, true),
        "paid": (paid > 0).then(|| money(paid, cur, true)),
        "due": (inv.status == "APPROVED").then(|| money(due, cur, true)),
        "notes": inv.notes, "file": inv.file_key.as_ref().map(|_| json!({ "href": format!("/api/subcontractor-invoices/{}/file", inv.id), "name": inv.file_name.clone().unwrap_or_else(|| "Their PDF".into()) })),
        "dueText": money(due, cur, true), "dueAmount": format!("{:.2}", due as f64 / 100.0), "today": iso(today()),
        "pendingWise": pending_wise, "wiseNote": (inv.status == "SUBMITTED" || inv.status == "APPROVED").then_some(WISE_NOTE),
        "payments": pays.iter().map(|p| json!({
            "amount": money(p.amount as i64, &p.currency, true),
            "text": format!("{} · {}{}{}", if p.method == "WISE" { "Wise" } else { "Recorded" }, dmy(p.paid_at), p.reference.as_ref().map(|r| format!(" · {r}")).unwrap_or_default(),
                who.get(&p.recorded_by).map(|n| format!(" · {n}")).unwrap_or_default()),
            "statusClass": payment_status_class(&p.status), "status": payment_status_label(&p.status),
            "error": p.error.clone().filter(|_| p.status != "COMPLETED"),
        })).collect::<Vec<_>>(),
        "history": history,
    }))
}

async fn bill_for_payer(db: &sqlx::PgPool, id: &str) -> Result<(Inv, Sub, Vec<Payment>), ApiError> {
    let id = id_ok(id)?;
    let inv: Option<Inv> = sqlx::query_as(&format!("{INV} where id = $1")).bind(&id).fetch_optional(db).await?;
    let Some(inv) = inv.filter(|i| i.status != "DRAFT") else { return Err(bad("Invoice not found")) };
    let sub: Sub = sqlx::query_as(&format!("{SUB} where id = $1")).bind(&inv.sub_id).fetch_one(db).await?;
    let pays = payments_of(db, std::slice::from_ref(&inv.id)).await?;
    Ok((inv, sub, pays))
}
fn tag(inv: &Inv) -> String { format!("Bill {}", inv.number) }

/// approveBill()
pub async fn approve(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let (inv, sub, _) = bill_for_payer(db, &id).await?;
    let n = sqlx::query(r#"update "SubcontractorInvoice" set status = 'APPROVED', "approvedAt" = $2, "approvedById" = $3, "updatedAt" = $2 where id = $1 and status = 'SUBMITTED'"#)
        .bind(&inv.id).bind(util::now()).bind(&me.id).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad(if inv.status == "APPROVED" { "Already approved" } else { "Only invoices waiting for approval can be approved" })); }
    money_audit(db, "BILL_APPROVED", &me, (&inv.id, &tag(&inv)), &format!("{} · {}", sub.legal_name, fmt2(inv.total as i64, &inv.currency))).await;
    if let Some(u) = &sub.user_id {
        let (title, body, href) = (format!("Invoice {} is approved", inv.number), format!("{} will be paid.", fmt2(inv.total as i64, &inv.currency)), format!("/my-invoices?inv={}", inv.id));
        tell(db, std::slice::from_ref(u), "SUBK_INVOICE_APPROVED", title.clone(), body.clone(), href.clone(), Some(&me.name), None).await;
        crate::mail_alerts::subcontractor(db, &sub.id, &title, &body, &href).await;
    }
    Ok(Json(json!({ "ok": format!("{} approved.", inv.number) })))
}

#[derive(Deserialize)]
pub struct ReasonIn { reason: String }

/// rejectBill(): sent back with a reason (not once it has payments).
pub async fn reject(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ReasonIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let why = b.reason.trim().to_string();
    if why.chars().count() < 3 { return Err(bad("Say what needs fixing")); }
    if why.chars().count() > 500 { return Err(bad("Use at most 500 characters")); }
    let (inv, sub, pays) = bill_for_payer(db, &id).await?;
    if pays.iter().any(|p| p.status != "FAILED") { return Err(bad("This invoice has payments, so it can’t be sent back")); }
    let n = sqlx::query(r#"update "SubcontractorInvoice" set status = 'REJECTED', "rejectReason" = $2, "rejectedAt" = $3, "rejectedById" = $4, "approvedAt" = null, "approvedById" = null, "updatedAt" = $3
        where id = $1 and status in ('SUBMITTED', 'APPROVED')"#).bind(&inv.id).bind(&why).bind(util::now()).bind(&me.id).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("Only invoices waiting for approval or approved can be sent back")); }
    money_audit(db, "BILL_REJECTED", &me, (&inv.id, &tag(&inv)), &why.chars().take(200).collect::<String>()).await;
    if let Some(u) = &sub.user_id {
        let (title, href) = (format!("Invoice {} was sent back", inv.number), format!("/my-invoices?inv={}", inv.id));
        tell(db, std::slice::from_ref(u), "SUBK_INVOICE_REJECTED", title.clone(), why.clone(), href.clone(), Some(&me.name), None).await;
        crate::mail_alerts::subcontractor(db, &sub.id, &title, &why, &href).await;
    }
    Ok(Json(json!({ "ok": format!("{} sent back to {}.", inv.number, sub.name) })))
}

/// recordBillPayment(): paid outside Omnexiar; the bill is paid once completed payments cover it (settleBill()).
pub async fn record_payment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<PaymentIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let (amount, paid_at, reference) = check_payment(&b)?;
    let (inv, sub, pays) = bill_for_payer(db, &id).await?;
    if inv.status != "APPROVED" { return Err(bad(if inv.status == "PAID" { "Already paid" } else { "Approve the invoice before paying it" })); }
    let (_, pending, due) = balance_of(&inv, &pays);
    let cur = &inv.currency;
    if amount > due { return Err(bad(format!("That’s more than the {} still due", fmt2(due, cur)))); }
    if pending > 0 && amount > due - pending { return Err(bad("A Wise payment for this invoice is still waiting. Check its status first.")); }
    let now = util::now();
    sqlx::query(r#"insert into "SubcontractorPayment" (id, "invoiceId", "amountCents", currency, "paidAt", method, reference, status, "recordedById", "createdAt", "updatedAt")
        values ($1, $2, $3, $4, $5, 'MANUAL', $6, 'COMPLETED', $7, $8, $8)"#)
        .bind(util::new_id()).bind(&inv.id).bind(amount as i32).bind(cur).bind(paid_at).bind(&reference).bind(&me.id).bind(now).execute(db).await?;
    money_audit(db, "BILL_PAYMENT_RECORDED", &me, (&inv.id, &tag(&inv)),
        &format!("{} · recorded by hand{}", fmt2(amount, cur), reference.as_ref().map(|r| format!(" · {}", r.chars().take(60).collect::<String>())).unwrap_or_default())).await;
    // settleBill()
    let mut paid = false;
    if due - amount <= 0 {
        let last: Option<NaiveDateTime> = sqlx::query_scalar(r#"select max("paidAt") from "SubcontractorPayment" where "invoiceId" = $1 and status = 'COMPLETED'"#).bind(&inv.id).fetch_one(db).await?;
        let n = sqlx::query(r#"update "SubcontractorInvoice" set status = 'PAID', "paidAt" = $2, "updatedAt" = $3 where id = $1 and status = 'APPROVED'"#)
            .bind(&inv.id).bind(last.unwrap_or(now)).bind(now).execute(db).await?.rows_affected();
        if n == 1 {
            paid = true;
            let t = format!("{:.2} {cur}", inv.total as f64 / 100.0);
            money_audit(db, "BILL_PAID", &me, (&inv.id, &tag(&inv)), &format!("{t} paid in full")).await;
            if let Some(u) = &sub.user_id {
                tell(db, std::slice::from_ref(u), "SUBK_INVOICE_PAID", format!("Invoice {} is paid", inv.number), t, format!("/my-invoices?inv={}", inv.id), None, None).await;
            }
        }
    }
    Ok(Json(json!({ "ok": if paid { format!("{} is paid in full.", inv.number) } else { format!("{} recorded · {} still due.", fmt2(amount, cur), fmt2(due - amount, cur)) } })))
}

// ───────────── The contractor's own invoices (/my-invoices) ─────────────

async fn my_sub(db: &sqlx::PgPool, me: &Me) -> Result<Option<Sub>, ApiError> {
    Ok(sqlx::query_as(&format!(r#"{SUB} where "userId" = $1"#)).bind(&me.id).fetch_optional(db).await?)
}
async fn need_sub(db: &sqlx::PgPool, me: &Me) -> Result<Sub, ApiError> {
    my_sub(db, me).await?.ok_or_else(|| bad("You aren’t set up as a contractor"))
}
async fn my_bill(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<(Sub, Inv), ApiError> {
    let sub = need_sub(db, me).await?;
    let inv: Option<Inv> = sqlx::query_as(&format!("{INV} where id = $1")).bind(id_ok(id)?).fetch_optional(db).await?;
    match inv { Some(i) if i.sub_id == sub.id => Ok((sub, i)), _ => Err(ApiError::not_found("Invoice not found")) }
}

struct Time { entries: Vec<String>, groups: Vec<(Option<String>, String, i64)>, first: Option<NaiveDate>, last: Option<NaiveDate>, pending: i64 }

/// approvedUninvoicedTime(): approved, finished, not leave and not on any contractor invoice yet, between two
/// instants (`to` exclusive), grouped per project (main board).
async fn approved_uninvoiced(db: &sqlx::PgPool, user: &str, from: NaiveDateTime, to: NaiveDateTime, except: Option<&str>) -> Result<Time, ApiError> {
    type E = (String, NaiveDateTime, i64, Option<String>, Option<String>, Option<String>, Option<String>);
    let es: Vec<E> = sqlx::query_as(r#"select e.id, e."startedAt", e."durationSec"::bigint, b.id, b.name, p.id, p.name from "TimeEntry" e
        left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId"
        where e."userId" = $1 and e."endedAt" is not null and e.source <> 'LEAVE' and e."startedAt" >= $2 and e."startedAt" < $3"#)
        .bind(user).bind(from).bind(to).fetch_all(db).await?;
    if es.is_empty() { return Ok(Time { entries: vec![], groups: vec![], first: None, last: None, pending: 0 }); }
    let ids: Vec<String> = es.iter().map(|e| e.0.clone()).collect();
    let done: HashSet<String> = sqlx::query_scalar::<_, String>(r#"select "timeEntryId" from "SubcontractorInvoicedEntry" where "timeEntryId" = any($1) and ($2::text is null or "invoiceId" <> $2)"#)
        .bind(&ids).bind(except).fetch_all(db).await?.into_iter().collect();
    let lo = local_midnight(week_start(local_date(from)) - Duration::days(1));
    let approved: HashSet<NaiveDate> = sqlx::query_scalar::<_, NaiveDateTime>(r#"select "weekStart" from "Timesheet" where "userId" = $1 and status = 'APPROVED' and "weekStart" >= $2 and "weekStart" <= $3"#)
        .bind(user).bind(lo).bind(to).fetch_all(db).await?.into_iter().map(local_date).collect();
    let ok_week = |t: NaiveDateTime| approved.contains(&week_start(local_date(t)));
    let mut groups: Vec<(Option<String>, String, i64)> = vec![];
    let mut days: Vec<NaiveDate> = vec![];
    let mut entries = vec![];
    let mut pending = 0;
    for e in &es {
        if e.2 <= 0 || done.contains(&e.0) { continue; }
        if !ok_week(e.1) { pending += e.2; continue; }
        entries.push(e.0.clone());
        days.push(local_date(e.1));
        let main = match (&e.5, &e.3) { (Some(pid), _) => Some((pid.clone(), e.6.clone().unwrap_or_default())), (None, Some(bid)) => Some((bid.clone(), e.4.clone().unwrap_or_default())), _ => None };
        let key = main.as_ref().map(|m| m.0.clone());
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.2 += e.2,
            None => groups.push((key, main.map(|m| project_name(&m.1)).unwrap_or_else(|| "Time not on a project".into()), e.2)),
        }
    }
    groups.sort_by(|a, b| b.2.cmp(&a.2));
    days.sort();
    Ok(Time { entries, groups, first: days.first().copied(), last: days.last().copied(), pending })
}
fn qty_of(sec: i64) -> f64 { js_round(sec as f64 / 3600.0 * 100.0) as f64 / 100.0 }
/// formatHM(): "4:54", "80:00".
fn hm(sec: i64) -> String { let m = js_round(sec.abs() as f64 / 60.0); format!("{}{}:{:02}", if sec < 0 { "-" } else { "" }, m / 60, m % 60) }
/// nextInvoiceNumber(): "INV-007" → "INV-008".
fn next_number(last: &str) -> Option<String> {
    let digits: String = last.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    if digits.is_empty() { return None; }
    let n: u64 = digits.parse().ok()?;
    Some(format!("{}{:0w$}", &last[..last.len() - digits.len()], n + 1, w = digits.len()))
}

#[derive(Deserialize)]
pub struct MyQ { inv: Option<String> }

/// GET /api/my-invoices?inv=: the caller's own invoices, open items and contract summary.
pub async fn mine(State(state): State<Shared>, me: Me, Query(q): Query<MyQ>) -> ApiResult<Value> {
    let db = &state.db;
    let Some(s) = my_sub(db, &me).await? else {
        return if can_see_pay(&me) { Ok(Json(json!({ "redirect": "/finance?tab=bills" }))) } else { Err(ApiError::not_found("Not found")) };
    };
    let invs: Vec<Inv> = sqlx::query_as(&format!(r#"{INV} where "subcontractorId" = $1 order by "createdAt" desc"#)).bind(&s.id).fetch_all(db).await?;
    let ids: Vec<String> = invs.iter().map(|i| i.id.clone()).collect();
    let lines = lines_of(db, &ids).await?;
    let pays = payments_of(db, &ids).await?;
    type It = (String, String, i32, String, Option<NaiveDateTime>, bool);
    let items: Vec<It> = sqlx::query_as(r#"select i.id, i.title, i."amountCents", i.currency, i."dueDate", exists(select 1 from "SubcontractorInvoiceLine" l where l."itemId" = i.id)
        from "SubcontractorItem" i where i."subcontractorId" = $1 order by i.position"#).bind(&s.id).fetch_all(db).await?;
    let contract: Option<(String, String, String, Option<String>)> = match &s.contract_id {
        Some(c) => sqlx::query_as(r#"select id, title, status, kind from "Contract" where id = $1"#).bind(c).fetch_optional(db).await?, None => None };
    let cur = s.currency.clone();
    let hourly = s.hourly.unwrap_or(0) > 0;
    let open: Vec<&It> = items.iter().filter(|i| !i.5).collect();
    let now = util::now();
    let t0 = today();
    // invoiceReady(): defaults for the next invoice and what can be invoiced now.
    let latest = invs.first();
    let number = latest.and_then(|l| next_number(&l.number)).unwrap_or_else(|| if latest.is_some() { String::new() } else { "INV-001".into() });
    let tax = latest.filter(|l| l.tax_pct > 0.0).map(|l| num(l.tax_pct)).unwrap_or_default();
    let last_p = crate::finance_payroll::period_of(crate::finance_payroll::period_of(t0).start - Duration::days(1));
    let (mut from, mut to) = (iso(last_p.start), iso(last_p.last()));
    let mut ready: Option<String> = None;
    let mut waiting: Option<String> = None;
    let mut due_ids: Vec<String> = vec![];
    if hourly {
        let t = approved_uninvoiced(db, &me.id, now - Duration::days(365), now + Duration::days(1), None).await?;
        let sec: i64 = t.groups.iter().map(|g| g.2).sum();
        let amount = js_round(qty_of(sec) * s.hourly.unwrap_or(0) as f64);
        if let (Some(a), Some(b)) = (t.first, t.last) { from = iso(a); to = iso(b); }
        if sec > 0 { ready = Some(format!("{} of approved time isn’t invoiced yet · {}", hm(sec), money(amount, &cur, true))); }
        if t.pending > 0 { waiting = Some(format!("{} more can be invoiced once its timesheet is approved. Submit your timesheets in Times.", hm(t.pending))); }
    } else {
        due_ids = open.iter().filter(|i| i.4.is_none_or(|d| d <= now)).map(|i| i.0.clone()).collect();
        if !due_ids.is_empty() {
            let sum: i64 = open.iter().filter(|i| due_ids.contains(&i.0)).map(|i| i.2 as i64).sum();
            ready = Some(format!("{} due to invoice · {}", if due_ids.len() == 1 { "1 payment is".to_string() } else { format!("{} payments are", due_ids.len()) }, money(sum, &cur, true)));
        }
    }
    let disabled = if s.ended_at.is_some() { Some("Your contract has ended, so you can’t start new invoices.") } else if s.setup_at.is_none() { Some("You can invoice once your contract is signed.") }
        else if !hourly && open.is_empty() { Some("Every payment in your contract is on an invoice.") } else { None };
    if disabled.is_some() { ready = None; }
    let used = match (hourly, s.estimate) {
        (true, Some(est)) => {
            let since = local_midnight(crate::finance_payroll::period_of(local_date(s.created_at)).start);
            let (u,): (Option<i64>,) = sqlx::query_as(r#"select sum("durationSec")::bigint from "TimeEntry" where "userId" = $1 and "endedAt" is not null and source <> 'LEAVE' and "startedAt" >= $2"#)
                .bind(&me.id).bind(since).fetch_one(db).await?;
            let u = u.unwrap_or(0);
            Some(format!("Budget: {} tracked of the {} h estimate{}", hm(u), num(est), if u as f64 > est * 3600.0 { " · over the estimate, check with the owner" } else { "" }))
        }
        _ => None,
    };
    let contract_line = match &contract {
        None => "No contract yet — the owner will send you one to sign.".to_string(),
        Some(c) if s.setup_at.is_none() => format!("{} · {}", c.1, if c.2 == "SENT" { "waiting for signatures".to_string() } else { c.2.to_lowercase() }),
        Some(_) if hourly => format!("Hourly · {} / h from approved time", money(s.hourly.unwrap_or(0) as i64, &cur, true)),
        Some(c) => format!("{} · {} {}, {} not invoiced yet", match c.3.as_deref() { Some("MILESTONES") => "Milestones", _ => "Fixed price" }, items.len(), if items.len() == 1 { "payment" } else { "payments" }, open.len()),
    };
    let pick = q.inv.as_deref().and_then(|i| invs.iter().find(|x| x.id == i)).or(invs.first());
    let list: Vec<Value> = invs.iter().map(|i| {
        let mine: Vec<&Line> = lines.iter().filter(|l| l.invoice_id == i.id).collect();
        json!({ "id": i.id, "href": format!("/my-invoices?inv={}", i.id), "number": i.number,
            "sub": match (i.period_start, i.period_end) { (Some(a), Some(b)) => format!("{} – {}", dm(a), dm(b)), _ => mine.iter().map(|l| l.description.clone()).collect::<Vec<_>>().join(", ").chars().take(60).collect() },
            "amount": money(i.total as i64, &i.currency, true), "tagClass": status_tag(&i.status), "tag": status_label(&i.status), "active": pick.is_some_and(|p| p.id == i.id) })
    }).collect();
    let panel = pick.map(|p| {
        let (paid, _, _) = balance_of(p, &pays);
        let c = &p.currency;
        json!({
            "id": p.id, "number": p.number, "status": p.status, "tagClass": status_tag(&p.status), "tag": status_label(&p.status),
            "rejectReason": p.reject_reason.clone().filter(|_| p.status == "REJECTED"), "draft": p.status == "DRAFT",
            "lines": lines.iter().filter(|l| l.invoice_id == p.id).map(|l| json!({ "description": l.description, "qty": line_qty(l, &cur, false), "amount": money(l.amount as i64, c, true) })).collect::<Vec<_>>(),
            "subtotal": money(p.subtotal as i64, c, true),
            "tax": (p.tax_pct > 0.0).then(|| json!({ "label": format!("VAT / tax {}%", num(p.tax_pct)), "value": money(p.tax as i64, c, true) })),
            "total": money(p.total as i64, c, true), "paidSoFar": (paid > 0 && p.status != "PAID").then(|| money(paid, c, true)),
            "notes": p.notes, "taxPct": if p.tax_pct > 0.0 { num(p.tax_pct) } else { String::new() }, "notesRaw": p.notes.clone().unwrap_or_default(),
            "file": p.file_name.as_ref().map(|n| json!({ "href": format!("/api/subcontractor-invoices/{}/file", p.id), "name": n })),
            "editable": p.status == "DRAFT" || p.status == "REJECTED",
            "payments": pays.iter().filter(|x| x.invoice_id == p.id).map(|x| json!({ "amount": money(x.amount as i64, &x.currency, true),
                "text": format!("· {} · {} · {}", if x.method == "WISE" { "Wise" } else { "Bank" }, dmy(x.paid_at), match payment_status_label(&x.status).as_str() { "Approve in Wise" => "On its way".to_string(), o => o.to_string() }) })).collect::<Vec<_>>(),
            "dates": ([("Sent", p.submitted_at), ("Approved", p.approved_at), ("Paid", p.paid_at)].iter().filter_map(|(k, t)| t.map(|t| [k.to_string(), dmy(t)])).collect::<Vec<_>>()),
        })
    });
    let wise = crate::wise_api::ready(db).await; // === wise ===
    Ok(Json(json!({
        "hourly": hourly, "currency": cur, "contractLine": contract_line, "budget": used,
        "contractHref": contract.as_ref().map(|c| format!("/contracts/{}", c.0)),
        "bank": s.bank.clone().unwrap_or_else(|| if wise { "No bank details yet".into() } else { "Paid by bank transfer".into() }),
        "wise": wise, "hasBank": s.bank.is_some(), // === wise ===
        "disabled": disabled, "ready": ready, "waiting": waiting,
        "suggest": { "number": number, "tax": tax, "from": from, "to": to, "itemIds": due_ids },
        "items": open.iter().map(|i| json!({ "id": i.0, "title": i.1, "amount": money(i.2 as i64, &i.3, true), "cents": i.2, "due": i.4.map(|d| format!("Due {}", dmy(d))).unwrap_or_else(|| "On delivery".into()) })).collect::<Vec<_>>(),
        "invoices": list, "panel": panel,
    })))
}

fn check_number(n: &str) -> Result<String, ApiError> {
    let n = n.trim();
    if n.is_empty() { return Err(bad("Enter your invoice number")); }
    if n.chars().count() > 40 { return Err(bad("Use at most 40 characters")); }
    Ok(n.to_string())
}
fn check_tax(t: f64) -> Result<f64, ApiError> { if (0.0..=30.0).contains(&t) { Ok(t) } else { Err(bad("Enter VAT / tax between 0 and 30%")) } }
fn check_notes(n: &str) -> Result<Option<String>, ApiError> {
    let n = n.trim();
    if n.chars().count() > 1000 { return Err(bad("Use at most 1000 characters")); }
    Ok(Some(n.to_string()).filter(|s| !s.is_empty()))
}
fn dup(e: &sqlx::Error) -> bool { matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505")) }
const DUP: &str = "You’ve already used that invoice number, or one of those items or hours was just invoiced. Check and try again.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateIn { kind: String, from: Option<String>, to: Option<String>, item_ids: Option<Vec<String>>, number: String, tax_pct: f64, #[serde(default)] notes: String }

/// createMyInvoice(): a draft from approved time (hourly) or from the contract's open payments.
pub async fn create(State(state): State<Shared>, me: Me, Json(p): Json<CreateIn>) -> ApiResult<Value> {
    limit(&me, "subk-bill", 30, 600)?;
    let db = &state.db;
    let sub = need_sub(db, &me).await?;
    if sub.ended_at.is_some() { return Err(bad("Your contract has ended, so you can’t start new invoices")); }
    if sub.setup_at.is_none() { return Err(bad("Your contract isn’t signed yet")); }
    let number = check_number(&p.number)?;
    let tax_pct = check_tax(p.tax_pct)?;
    let notes = check_notes(&p.notes)?;
    let id = util::new_id();
    let now = util::now();
    type L = (String, String, f64, i64, i64, Option<String>, Option<String>);
    let (kind, lines, entries, ps, pe): (&str, Vec<L>, Vec<String>, Option<NaiveDateTime>, Option<NaiveDateTime>) = match p.kind.as_str() {
        "HOURLY" => {
            let Some(rate) = sub.hourly.filter(|r| *r > 0) else { return Err(bad("Your contract isn’t hourly")) };
            let from = iso_day(p.from.as_deref().unwrap_or(""))?;
            let to = iso_day(p.to.as_deref().unwrap_or(""))?;
            if to < from { return Err(bad("The period ends before it starts")); }
            if (to - from).num_days() > 92 { return Err(bad("Invoice at most 3 months at a time")); }
            let t = approved_uninvoiced(db, &me.id, local_midnight(from), local_midnight(to + Duration::days(1)), None).await?;
            if t.entries.is_empty() { return Err(bad("No approved time to invoice in that period. Time shows up here once your timesheet is approved.")); }
            let lines = t.groups.iter().map(|g| { let q = qty_of(g.2); ("HOURS".to_string(), format!("Approved time · {}", g.1), q, rate as i64, js_round(q * rate as f64), g.0.clone(), None) }).collect();
            ("HOURLY", lines, t.entries, Some(local_midnight(from)), Some(local_midnight(to)))
        }
        "ITEMS" => {
            let want: Vec<String> = p.item_ids.clone().unwrap_or_default().iter().map(|s| id_ok(s)).collect::<Result<_, _>>()?;
            if want.is_empty() { return Err(bad("Pick at least one payment")); }
            if want.len() > 30 { return Err(bad("Invalid input")); }
            let uniq: HashSet<&String> = want.iter().collect();
            type I = (String, String, i32, String, Option<String>, bool);
            let items: Vec<I> = sqlx::query_as(r#"select i.id, i.title, i."amountCents", i.currency, i."boardId", exists(select 1 from "SubcontractorInvoiceLine" l where l."itemId" = i.id)
                from "SubcontractorItem" i where i.id = any($1) and i."subcontractorId" = $2 order by i.position"#).bind(&want).bind(&sub.id).fetch_all(db).await?;
            if items.len() != uniq.len() { return Err(bad("One of those payments isn’t yours")); }
            if items.iter().any(|i| i.5) { return Err(bad("One of those payments is already on an invoice")); }
            if items.iter().any(|i| i.3 != sub.currency) { return Err(bad("Those payments are in another currency")); }
            ("ITEMS", items.into_iter().map(|i| ("ITEM".to_string(), i.1, 1.0, i.2 as i64, i.2 as i64, i.4, Some(i.0))).collect(), vec![], None, None)
        }
        _ => return Err(bad("Invalid input")),
    };
    let subtotal: i64 = lines.iter().map(|l| l.4).sum();
    let (tax, total) = totals(subtotal, tax_pct);
    let r: Result<(), sqlx::Error> = async {
        let mut tx = db.begin().await?;
        sqlx::query(r#"insert into "SubcontractorInvoice" (id, "subcontractorId", number, kind, status, currency, "subtotalCents", "taxPct", "taxCents", "totalCents", "periodStart", "periodEnd", notes, "createdAt", "updatedAt")
            values ($1,$2,$3,$4,'DRAFT',$5,$6,$7,$8,$9,$10,$11,$12,$13,$13)"#)
            .bind(&id).bind(&sub.id).bind(&number).bind(kind).bind(&sub.currency).bind(subtotal as i32).bind(tax_pct).bind(tax as i32).bind(total as i32).bind(ps).bind(pe).bind(&notes).bind(now)
            .execute(&mut *tx).await?;
        for (i, l) in lines.iter().enumerate() {
            sqlx::query(r#"insert into "SubcontractorInvoiceLine" (id, "invoiceId", position, kind, description, quantity, "unitCents", "amountCents", "boardId", "itemId") values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#)
                .bind(util::new_id()).bind(&id).bind(i as i32).bind(&l.0).bind(&l.1).bind(l.2).bind(l.3 as i32).bind(l.4 as i32).bind(&l.5).bind(&l.6).execute(&mut *tx).await?;
        }
        // Each time entry can be on one invoice only (primary key): a race with another draft fails here.
        for e in &entries {
            sqlx::query(r#"insert into "SubcontractorInvoicedEntry" ("timeEntryId", "invoiceId") values ($1, $2)"#).bind(e).bind(&id).execute(&mut *tx).await?;
        }
        tx.commit().await
    }.await;
    if let Err(e) = r { return Err(if dup(&e) { bad(DUP) } else { e.into() }); }
    let ok = if kind == "HOURLY" { format!("Draft {number} created from {} approved hours.", num(lines.iter().map(|l| l.2).sum::<f64>())) } else { format!("Draft {number} created.") };
    Ok(Json(json!({ "ok": ok, "id": id })))
}

#[derive(Deserialize)]
pub struct PreviewIn { from: String, to: String }

/// previewMyHourlyInvoice(): what the chosen dates would invoice, before anything is created.
pub async fn preview(State(state): State<Shared>, me: Me, Json(p): Json<PreviewIn>) -> ApiResult<Value> {
    limit(&me, "subk-preview", 120, 60)?;
    let db = &state.db;
    let sub = need_sub(db, &me).await?;
    let Some(rate) = sub.hourly.filter(|r| *r > 0) else { return Err(bad("Your contract isn’t hourly")) };
    let (f, t) = (iso_day(&p.from)?, iso_day(&p.to)?);
    if t < f { return Ok(Json(json!({ "sec": 0, "amount": money(0, &sub.currency, true), "pending": null, "projects": [] }))); }
    let time = approved_uninvoiced(db, &me.id, local_midnight(f), local_midnight(t + Duration::days(1)), None).await?;
    let sec: i64 = time.groups.iter().map(|g| g.2).sum();
    let amount: i64 = time.groups.iter().map(|g| js_round(qty_of(g.2) * rate as f64)).sum();
    Ok(Json(json!({
        "sec": sec, "hours": format!("{} approved", hm(sec)), "amountCents": amount, "amount": money(amount, &sub.currency, true),
        "pending": (time.pending > 0).then(|| format!("{} in these dates is waiting for timesheet approval and isn’t included yet.", hm(time.pending))),
        "projects": if time.groups.len() > 1 { time.groups.iter().map(|g| json!({ "name": g.1, "time": hm(g.2) })).collect::<Vec<_>>() } else { vec![] },
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditIn { number: String, tax_pct: f64, #[serde(default)] notes: String }

/// updateMyInvoice(): number, VAT and notes of a draft or a sent-back invoice.
pub async fn update(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<EditIn>) -> ApiResult<Value> {
    limit(&me, "subk-bill", 60, 600)?;
    let db = &state.db;
    let (_, inv) = my_bill(db, &me, &id).await?;
    if inv.status != "DRAFT" && inv.status != "REJECTED" { return Err(bad("Only drafts and invoices sent back to you can be changed")); }
    let number = check_number(&p.number)?;
    let tax_pct = check_tax(p.tax_pct)?;
    let notes = check_notes(&p.notes)?;
    let (tax, total) = totals(inv.subtotal as i64, tax_pct);
    let r = sqlx::query(r#"update "SubcontractorInvoice" set number = $2, "taxPct" = $3, notes = $4, "taxCents" = $5, "totalCents" = $6, "updatedAt" = $7 where id = $1"#)
        .bind(&inv.id).bind(&number).bind(tax_pct).bind(&notes).bind(tax as i32).bind(total as i32).bind(util::now()).execute(db).await;
    if let Err(e) = r { return Err(if dup(&e) { bad("You’ve already used that invoice number") } else { e.into() }); }
    Ok(Json(json!({ "ok": "Saved." })))
}

/// deleteMyInvoice(): drafts and sent-back invoices; their hours and payments are free to invoice again.
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let (_, inv) = my_bill(db, &me, &id).await?;
    if inv.status != "DRAFT" && inv.status != "REJECTED" { return Err(bad("Only drafts and invoices sent back to you can be deleted")); }
    sqlx::query(r#"delete from "SubcontractorInvoice" where id = $1"#).bind(&inv.id).execute(db).await?;
    if let Some(k) = &inv.file_key { remove(k); }
    Ok(Json(json!({ "ok": format!("{} deleted.", inv.number) })))
}

/// submitMyInvoice(): hours must still be approved; owners and Finance are told.
pub async fn submit(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    limit(&me, "subk-bill", 30, 600)?;
    let db = &state.db;
    let (sub, inv) = my_bill(db, &me, &id).await?;
    if inv.status != "DRAFT" && inv.status != "REJECTED" { return Err(bad("This invoice was already submitted")); }
    if inv.total <= 0 { return Err(bad("This invoice has nothing to pay")); }
    if inv.kind == "HOURLY" {
        if let (Some(a), Some(b)) = (inv.period_start, inv.period_end) {
            let mine: Vec<String> = sqlx::query_scalar(r#"select "timeEntryId" from "SubcontractorInvoicedEntry" where "invoiceId" = $1"#).bind(&inv.id).fetch_all(db).await?;
            let still = approved_uninvoiced(db, &me.id, a, local_midnight(local_date(b) + Duration::days(1)), Some(&inv.id)).await?;
            let ok: HashSet<&String> = still.entries.iter().collect();
            if mine.iter().any(|e| !ok.contains(e)) { return Err(bad("Some of these hours are no longer approved. Delete this invoice and make a new one.")); }
        }
    }
    let now = util::now();
    let n = sqlx::query(r#"update "SubcontractorInvoice" set status = 'SUBMITTED', "submittedAt" = $2, "rejectReason" = null, "updatedAt" = $2 where id = $1 and status in ('DRAFT', 'REJECTED')"#)
        .bind(&inv.id).bind(now).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("This invoice was already submitted")); }
    let amount = fmt2(inv.total as i64, &inv.currency);
    money_audit(db, "BILL_SUBMITTED", &me, (&inv.id, &tag(&inv)), &format!("{} · {amount}{}", sub.legal_name, if inv.status == "REJECTED" { " · resubmitted" } else { "" })).await;
    let to = payers(db, None).await?;
    tell(db, &to, "SUBK_INVOICE_SUBMITTED", format!("{} sent invoice {}", sub.legal_name, inv.number), format!("{amount} · waiting for approval"),
        format!("/finance?tab=bills&bill={}", inv.id), Some(&me.name), Some(&me.id)).await;
    let others: Vec<String> = to.into_iter().filter(|u| *u != me.id).collect();
    crate::mail_alerts::payers(db, &others, &format!("Invoice {} from {} needs approval", inv.number, sub.legal_name), &format!("{} sent invoice {}", sub.legal_name, inv.number),
        &[format!("{amount} is waiting for your approval in Finance → Bills.")], &format!("/finance?tab=bills&bill={}", inv.id)).await;
    Ok(Json(json!({ "ok": format!("{} sent for approval.", inv.number) })))
}

// ───────────── Their PDF (/api/subcontractor-invoices/[id]/file) ─────────────

async fn file_row(db: &sqlx::PgPool, id: &str) -> Result<Option<(Inv, Option<String>)>, ApiError> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') { return Ok(None); }
    let inv: Option<Inv> = sqlx::query_as(&format!("{INV} where id = $1")).bind(id).fetch_optional(db).await?;
    let Some(inv) = inv else { return Ok(None) };
    let owner: Option<String> = sqlx::query_scalar(r#"select "userId" from "Subcontractor" where id = $1"#).bind(&inv.sub_id).fetch_one(db).await?;
    Ok(Some((inv, owner)))
}

/// GET: the contractor, and owners and Finance once it has left draft.
pub async fn file(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> Result<Response, ApiError> {
    let nf = || ApiError::not_found("Not found");
    let Some((inv, owner)) = file_row(&state.db, &id).await? else { return Err(nf()) };
    let mine = owner.as_deref() == Some(me.id.as_str());
    if !mine && !(can_see_pay(&me) && inv.status != "DRAFT") { return Err(nf()); }
    let bytes = inv.file_key.as_deref().and_then(read).ok_or_else(nf)?;
    Ok(inline_file(bytes, "application/pdf", &inv.file_name.clone().unwrap_or_else(|| format!("{}.pdf", inv.number)), "default-src 'none'; sandbox"))
}

async fn editable_file(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<Inv, ApiError> {
    let r = file_row(db, id).await?;
    match r {
        Some((inv, Some(owner))) if owner == me.id => {
            if inv.status != "DRAFT" && inv.status != "REJECTED" { return Err(upload_err(StatusCode::CONFLICT, "Only drafts and invoices sent back to you can be changed")); }
            Ok(inv)
        }
        _ => Err(ApiError::not_found("Invoice not found")),
    }
}

/// POST (raw body): PDFs only, checked by their first bytes, 10 MB at most.
pub async fn upload(State(state): State<Shared>, me: Me, Path(id): Path<String>, headers: HeaderMap, body: Bytes) -> ApiResult<Value> {
    let db = &state.db;
    let inv = editable_file(db, &me, &id).await?;
    if util::hit(&format!("subk-file:{}", me.id), 20, 600).is_err() { return Err(upload_err(StatusCode::TOO_MANY_REQUESTS, "You’re uploading too fast. Try again in a few minutes.")); }
    if body.len() > FILE_MAX { return Err(upload_err(StatusCode::PAYLOAD_TOO_LARGE, "The PDF can be up to 10 MB.")); }
    if body.is_empty() { return Err(bad("That file is empty.")); }
    if detect(&body).map(|t| t.0) != Some("application/pdf") { return Err(upload_err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Attach your invoice as a PDF.")); }
    let key = store(&body)?;
    let name = clean_name(&file_name(&headers, "invoice.pdf"), "pdf");
    sqlx::query(r#"update "SubcontractorInvoice" set "fileKey" = $2, "fileName" = $3, "updatedAt" = $4 where id = $1"#).bind(&inv.id).bind(&key).bind(&name).bind(util::now()).execute(db).await?;
    if let Some(k) = &inv.file_key { remove(k); }
    Ok(Json(json!({ "ok": true, "name": name })))
}

/// POST …/file/remove
pub async fn remove_file(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let inv = editable_file(db, &me, &id).await?;
    if let Some(k) = &inv.file_key {
        sqlx::query(r#"update "SubcontractorInvoice" set "fileKey" = null, "fileName" = null, "updatedAt" = $2 where id = $1"#).bind(&inv.id).bind(util::now()).execute(db).await?;
        remove(k);
    }
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_and_totals() {
        assert_eq!(next_number("INV-007").as_deref(), Some("INV-008"));
        assert_eq!(next_number("2026-99").as_deref(), Some("2026-100"));
        assert_eq!(next_number("AR-001").as_deref(), Some("AR-002"));
        assert_eq!(next_number("ABC"), None);
        assert_eq!(totals(119_250, 20.0), (23_850, 143_100));
        assert_eq!(hm(17_640), "4:54");
        assert_eq!(qty_of(95_400), 26.5);
        assert_eq!(by_currency(&[("GBP".into(), 1000), ("EUR".into(), 500), ("GBP".into(), 500)]), "£15 + €5");
        let _ = (Duration::days(1), NaiveDate::MIN);
    }
}
