//! Expense claims. The person's own claims at /expenses (app/(app)/expenses/page.tsx, ExpensesClient.tsx) and
//! Finance → Expenses for owners and Finance (components/finance/ExpensesTab.tsx, StaffPayActions.tsx);
//! lib/actions/expenses.ts, lib/staff-pay*.ts and /api/expenses/[id]/receipt.
//! Draft → Submitted → Approved / Sent back (reason) → Paid. A person only ever reaches their own claims; payers reach
//! submitted ones. Paying with Wise isn't in the Rust build: payments are recorded by hand.
use crate::auth::Me;
use crate::boards::VISIBLE;
use crate::finance::{can_see_pay, home_currency, limit, pay_only};
use crate::finance_math::money;
use crate::finance_staff::*;
use crate::{util, ApiError, ApiResult, Shared};
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use chrono::{Duration, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(sqlx::FromRow, Clone)]
struct Claim {
    id: String,
    #[sqlx(rename = "userId")] user_id: String,
    title: String,
    #[sqlx(rename = "spentOn")] spent_on: NaiveDateTime,
    #[sqlx(rename = "amountCents")] amount: i32,
    currency: String,
    category: String,
    #[sqlx(rename = "boardId")] board_id: Option<String>,
    notes: Option<String>,
    #[sqlx(rename = "fileKey")] file_key: Option<String>,
    #[sqlx(rename = "fileName")] file_name: Option<String>,
    #[sqlx(rename = "fileType")] file_type: Option<String>,
    status: String,
    #[sqlx(rename = "rejectReason")] reject_reason: Option<String>,
    #[sqlx(rename = "submittedAt")] submitted_at: Option<NaiveDateTime>,
    #[sqlx(rename = "approvedAt")] approved_at: Option<NaiveDateTime>,
    #[sqlx(rename = "approvedById")] approved_by: Option<String>,
    #[sqlx(rename = "rejectedAt")] rejected_at: Option<NaiveDateTime>,
    #[sqlx(rename = "rejectedById")] rejected_by: Option<String>,
    #[sqlx(rename = "paidAt")] paid_at: Option<NaiveDateTime>,
}
const CLAIM: &str = r#"select id, "userId", title, "spentOn", "amountCents", currency, category, "boardId", notes, "fileKey", "fileName", "fileType", status, "rejectReason",
    "submittedAt", "approvedAt", "approvedById", "rejectedAt", "rejectedById", "paidAt" from "ExpenseClaim""#;
const RECEIPT_MIMES: [&str; 5] = ["image/png", "image/jpeg", "image/gif", "image/webp", "application/pdf"];

fn label(c: &Claim) -> String { format!("Expense: {}", c.title.chars().take(60).collect::<String>()) }
fn claim_href(id: &str) -> String { format!("/expenses?claim={id}") }
fn payer_href(id: &str) -> String { format!("/finance?tab=expenses&claim={id}") }

async fn board_names(db: &sqlx::PgPool, ids: Vec<String>) -> Result<HashMap<String, String>, ApiError> {
    Ok(sqlx::query_as::<_, (String, String)>(r#"select id, name from "Board" where id = any($1)"#).bind(&ids).fetch_all(db).await?.into_iter().collect())
}
fn by_currency(xs: &[(String, i64)], home: &str) -> String {
    let mut m: Vec<(String, i64)> = vec![];
    for (c, n) in xs { match m.iter_mut().find(|x| &x.0 == c) { Some(x) => x.1 += n, None => m.push((c.clone(), *n)) } }
    if m.is_empty() { money(0, home, false) } else { m.iter().map(|(c, n)| money(*n, c, false)).collect::<Vec<_>>().join(" + ") }
}
fn owed_total(xs: &[(String, i64)]) -> String {
    let mut m: Vec<(String, i64)> = vec![];
    for (c, n) in xs { match m.iter_mut().find(|x| &x.0 == c) { Some(x) => x.1 += n, None => m.push((c.clone(), *n)) } }
    m.iter().map(|(c, n)| money(*n, c, true)).collect::<Vec<_>>().join(" + ")
}
/// The staff bank details, or a contractor's when they have none (payeeRecipient()).
async fn banks(db: &sqlx::PgPool, users: &[String]) -> Result<HashMap<String, String>, ApiError> {
    let mut m: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select "userId", "bankSummary" from "Subcontractor" where "userId" = any($1) and "bankSummary" is not null and "wiseRecipientId" is not null"#)
        .bind(users).fetch_all(db).await?.into_iter().collect();
    for (u, b) in sqlx::query_as::<_, (String, String)>(r#"select "userId", "bankSummary" from "PayeeAccount" where "userId" = any($1) and "wiseRecipientId" <> ''"#).bind(users).fetch_all(db).await? { m.insert(u, b); }
    Ok(m)
}
fn payout_json(p: &PayoutRow, who: &HashMap<String, String>) -> Value {
    json!({ "id": p.id, "amount": money(p.amount_cents as i64, &p.currency, true),
        "text": format!("{} · {}{}{}", if p.method == "WISE" { "Wise" } else { "Recorded" }, dmy(p.paid_at), p.reference.as_ref().map(|r| format!(" · {r}")).unwrap_or_default(),
            who.get(&p.recorded_by_id).map(|n| format!(" · {n}")).unwrap_or_default()),
        "paidOn": dmy(p.paid_at), "statusClass": payment_status_class(&p.status), "status": payment_status_label(&p.status), "completed": p.status == "COMPLETED",
        "error": p.error.clone().filter(|_| p.status != "COMPLETED") })
}

// ───────────── Finance → Expenses ─────────────

const FILTERS: [(&str, &str, Option<&str>); 5] = [("all", "All", None), ("submitted", "To approve", Some("SUBMITTED")), ("approved", "To pay", Some("APPROVED")), ("rejected", "Sent back", Some("REJECTED")), ("paid", "Paid", Some("PAID"))];
fn href(f: &str, claim: Option<&str>) -> String {
    let mut q = "/finance?tab=expenses".to_string();
    if f != "all" { q.push_str(&format!("&status={f}")); }
    if let Some(c) = claim { q.push_str(&format!("&claim={c}")); }
    q
}

#[derive(Deserialize)]
pub struct TabQ { status: Option<String>, claim: Option<String> }

/// GET /api/finance/expenses?status=&claim=: every submitted claim (drafts stay with the person).
pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<TabQ>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    let all: Vec<Claim> = sqlx::query_as(&format!(r#"{CLAIM} where status <> 'DRAFT' order by "submittedAt" desc nulls last limit 500"#)).fetch_all(db).await?;
    if all.is_empty() { return Ok(Json(json!({ "empty": true }))); }
    let home = home_currency(db).await?;
    let filter = FILTERS.iter().find(|f| Some(f.0) == q.status.as_deref()).unwrap_or(&FILTERS[0]);
    let ids: Vec<String> = all.iter().map(|c| c.id.clone()).collect();
    let payouts = payouts_of(db, "EXPENSE", &ids).await?;
    let pays = |c: &Claim| -> Vec<&PayoutRow> { payouts.iter().filter(|p| p.ref_id == c.id).collect() };
    let st: HashMap<String, PayState> = all.iter().map(|c| (c.id.clone(), pay_state(c.amount as i64, &pays(c)))).collect();
    let pending_wise = |c: &Claim| pays(c).iter().any(|p| p.method == "WISE" && (p.status == "PENDING_FUNDING" || p.status == "PROCESSING"));
    let mut people: Vec<String> = all.iter().flat_map(|c| [Some(c.user_id.clone()), c.approved_by.clone(), c.rejected_by.clone()]).flatten().collect();
    people.extend(payouts.iter().map(|p| p.recorded_by_id.clone()));
    let who = names(db, people).await?;
    let rows: Vec<&Claim> = all.iter().filter(|c| filter.2.is_none_or(|s| c.status == s)).collect();
    let pick = q.claim.as_deref().and_then(|x| all.iter().find(|c| c.id == x)).or_else(|| rows.iter().find(|c| c.status == "SUBMITTED").copied()).or_else(|| rows.first().copied());
    let count = |s: &str| all.iter().filter(|c| c.status == s).count();
    let to_pay: Vec<&Claim> = all.iter().filter(|c| c.status == "APPROVED").collect();
    let tiles = json!([
        { "label": "To approve", "value": count("SUBMITTED").to_string(), "caption": "Waiting for an owner or Finance" },
        { "label": "To pay", "value": by_currency(&to_pay.iter().map(|c| (c.currency.clone(), st[&c.id].due)).collect::<Vec<_>>(), &home),
          "caption": format!("{} approved {}", to_pay.len(), if to_pay.len() == 1 { "claim" } else { "claims" }) },
        { "label": "Sent back", "value": count("REJECTED").to_string(), "caption": "With the person to fix" },
        { "label": "Paid", "value": by_currency(&all.iter().filter(|c| c.status == "PAID").map(|c| (c.currency.clone(), c.amount as i64)).collect::<Vec<_>>(), &home), "caption": "All time" },
    ]);
    let filters: Vec<Value> = FILTERS.iter().map(|(k, l, s)| json!({ "key": k, "label": l, "href": href(k, None), "active": *k == filter.0, "count": s.map(count).unwrap_or(all.len()) })).collect();
    let nm = |id: &str| who.get(id).cloned().unwrap_or_else(|| "—".into());
    let list: Vec<Value> = rows.iter().map(|c| json!({
        "id": c.id, "href": href(filter.0, Some(&c.id)), "name": nm(&c.user_id),
        "sub": format!("{}{}", c.title, c.submitted_at.map(|t| format!(" · sent {}", dm(t))).unwrap_or_default()),
        "amount": money(c.amount as i64, &c.currency, true), "tagClass": status_tag(&c.status),
        "tag": if pending_wise(c) && c.status == "APPROVED" { "Paying" } else { status_label(&c.status) }, "active": pick.is_some_and(|p| p.id == c.id),
    })).collect();
    let panel = match pick {
        None => Value::Null,
        Some(c) => {
            let p = &st[&c.id];
            let board = match &c.board_id { Some(b) => board_names(db, vec![b.clone()]).await?.get(b).cloned().unwrap_or_else(|| "—".into()), None => "Not for a project".into() };
            let bank = banks(db, std::slice::from_ref(&c.user_id)).await?.remove(&c.user_id);
            let others = if c.user_id == me.id { payers(db, Some(&me.id)).await?.len() } else { 0 };
            let opt = |id: &Option<String>| id.as_deref().map(nm).unwrap_or_else(|| "—".into());
            let mut history: Vec<[String; 2]> = vec![];
            if let Some(t) = c.submitted_at { history.push([format!("Sent by {}", nm(&c.user_id)), dmy(t)]); }
            if let (Some(t), "REJECTED") = (c.rejected_at, c.status.as_str()) { history.push([format!("Sent back by {}", opt(&c.rejected_by)), dmy(t)]); }
            if let Some(t) = c.approved_at { history.push([format!("Approved by {}", opt(&c.approved_by)), dmy(t)]); }
            if let Some(t) = c.paid_at { history.push(["Paid".into(), dmy(t)]); }
            json!({
                "id": c.id, "title": c.title, "status": c.status, "tagClass": status_tag(&c.status), "tag": status_label(&c.status),
                "sub": format!("{} · {} · {}", nm(&c.user_id), category_label(&c.category), board),
                "rejectReason": c.reject_reason.clone().filter(|_| c.status == "REJECTED"),
                "amount": money(c.amount as i64, &c.currency, true), "spentOn": dmy(c.spent_on),
                "paidBack": (p.paid > 0).then(|| money(p.paid, &c.currency, true)),
                "due": (c.status == "APPROVED").then(|| money(p.due, &c.currency, true)),
                "payTo": bank.unwrap_or_else(|| "No bank details".into()), "notes": c.notes,
                "receipt": c.file_key.as_ref().map(|_| json!({ "href": format!("/api/expenses/{}/receipt", c.id), "name": c.file_name.clone().unwrap_or_else(|| "Receipt".into()),
                    "image": c.file_type.as_deref().is_some_and(|t| t.starts_with("image/")) })),
                "own": c.user_id == me.id && others > 0, "pendingWise": pending_wise(c),
                "dueText": money(p.due, &c.currency, true), "dueAmount": format!("{:.2}", p.due as f64 / 100.0), "currency": c.currency, "today": iso(today()),
                "wiseNote": (c.status == "SUBMITTED" || c.status == "APPROVED").then_some("Paying with Wise isn’t set up in this version. Pay them another way, then record the payment here."),
                "payouts": pays(c).iter().map(|x| payout_json(x, &who)).collect::<Vec<_>>(),
                "history": history,
            })
        }
    };
    let panel = crate::wise_payouts::with_claim(db, panel).await?; // === wise ===
    Ok(Json(json!({ "empty": false, "filter": filter.0, "tiles": tiles, "filters": filters, "rows": list, "panel": panel })))
}

async fn claim_for_payer(db: &sqlx::PgPool, id: &str) -> Result<Claim, ApiError> {
    let c: Option<Claim> = sqlx::query_as(&format!("{CLAIM} where id = $1")).bind(id_ok(id)?).fetch_optional(db).await?;
    c.filter(|c| c.status != "DRAFT").ok_or_else(|| bad("Claim not found"))
}
/// Nobody approves their own claim, unless there's no other owner or Finance person to do it.
async fn not_own(db: &sqlx::PgPool, me: &Me, c: &Claim) -> Result<(), ApiError> {
    if c.user_id == me.id && !payers(db, Some(&me.id)).await?.is_empty() { return Err(bad("Someone else approves and pays your own claims")); }
    Ok(())
}

/// approveExpense()
pub async fn approve(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let c = claim_for_payer(db, &id).await?;
    not_own(db, &me, &c).await?;
    let n = sqlx::query(r#"update "ExpenseClaim" set status = 'APPROVED', "approvedAt" = $2, "approvedById" = $3, "updatedAt" = $2 where id = $1 and status = 'SUBMITTED'"#)
        .bind(&c.id).bind(util::now()).bind(&me.id).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad(if c.status == "APPROVED" { "Already approved" } else { "Only claims waiting for approval can be approved" })); }
    let amt = fmt2(c.amount as i64, &c.currency);
    money_audit(db, "EXPENSE_APPROVED", &me, (&c.id, &label(&c)), &amt).await;
    let (title, body) = (format!("Your expense “{}” is approved", c.title), format!("{amt} will be paid to you."));
    crate::mail_alerts::person(db, &c.user_id, &title, std::slice::from_ref(&body), &claim_href(&c.id)).await;
    tell(db, std::slice::from_ref(&c.user_id), "EXPENSE_APPROVED", title, body, claim_href(&c.id), Some(&me.name), None).await;
    Ok(Json(json!({ "ok": "Claim approved." })))
}

#[derive(Deserialize)]
pub struct ReasonIn { reason: String }

/// rejectExpense()
pub async fn reject(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ReasonIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let why = b.reason.trim().to_string();
    if why.chars().count() < 3 { return Err(bad("Say what needs fixing")); }
    if why.chars().count() > 500 { return Err(bad("Use at most 500 characters")); }
    let c = claim_for_payer(db, &id).await?;
    if payouts_of(db, "EXPENSE", std::slice::from_ref(&c.id)).await?.iter().any(|p| p.status != "FAILED") { return Err(bad("This claim has payments, so it can’t be sent back")); }
    let n = sqlx::query(r#"update "ExpenseClaim" set status = 'REJECTED', "rejectReason" = $2, "rejectedAt" = $3, "rejectedById" = $4, "approvedAt" = null, "approvedById" = null, "updatedAt" = $3
        where id = $1 and status in ('SUBMITTED', 'APPROVED')"#).bind(&c.id).bind(&why).bind(util::now()).bind(&me.id).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("Only claims waiting for approval or approved can be sent back")); }
    money_audit(db, "EXPENSE_REJECTED", &me, (&c.id, &label(&c)), &why.chars().take(200).collect::<String>()).await;
    let title = format!("Your expense “{}” was sent back", c.title);
    crate::mail_alerts::person(db, &c.user_id, &title, std::slice::from_ref(&why), &claim_href(&c.id)).await;
    tell(db, std::slice::from_ref(&c.user_id), "EXPENSE_REJECTED", title, why, claim_href(&c.id), Some(&me.name), None).await;
    Ok(Json(json!({ "ok": "Claim sent back." })))
}

/// recordExpensePayment(): paid outside Omnexiar; the claim is paid once completed payments cover it (settlePayout()).
pub async fn record_payment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<PaymentIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let (amount, paid_at, reference) = check_payment(&b)?;
    let c = claim_for_payer(db, &id).await?;
    not_own(db, &me, &c).await?;
    if c.status != "APPROVED" { return Err(bad(if c.status == "PAID" { "Already paid" } else { "Approve the claim before paying it" })); }
    let before = payouts_of(db, "EXPENSE", std::slice::from_ref(&c.id)).await?;
    let p = pay_state(c.amount as i64, &before.iter().collect::<Vec<_>>());
    if amount > p.due { return Err(bad(format!("That’s more than the {} still due", fmt2(p.due, &c.currency)))); }
    if p.pending > 0 && amount > p.due - p.pending { return Err(bad("A Wise payment for this claim is still waiting. Check its status first.")); }
    record_payout(db, "EXPENSE", &c.id, &c.user_id, amount, &c.currency, paid_at, &reference, &me, &label(&c)).await?;
    let mut paid = false;
    if p.due - amount <= 0 {
        let n = sqlx::query(r#"update "ExpenseClaim" set status = 'PAID', "paidAt" = $2, "updatedAt" = $3 where id = $1 and status = 'APPROVED'"#)
            .bind(&c.id).bind(paid_at).bind(util::now()).execute(db).await?.rows_affected();
        if n == 1 {
            paid = true;
            let amt = fmt2(c.amount as i64, &c.currency);
            money_audit(db, "EXPENSE_PAID", &me, (&c.id, &label(&c)), &format!("{amt} paid in full")).await;
            let title = format!("Your expense “{}” is paid", c.title);
            crate::mail_alerts::person(db, &c.user_id, &title, &[format!("{amt} has been paid to you.")], &claim_href(&c.id)).await;
            tell(db, std::slice::from_ref(&c.user_id), "EXPENSE_PAID", title, amt, claim_href(&c.id), None, None).await;
        }
    }
    Ok(Json(json!({ "ok": if paid { "The claim is paid in full.".to_string() } else { format!("{} recorded · {} still due.", fmt2(amount, &c.currency), fmt2(p.due - amount, &c.currency)) } })))
}

// ───────────── The person's own claims (/expenses) ─────────────

#[derive(Deserialize)]
pub struct MineQ { claim: Option<String> }

/// GET /api/expenses?claim=: the caller's claims, the projects they can pick and their bank details summary.
pub async fn mine(State(state): State<Shared>, me: Me, Query(q): Query<MineQ>) -> ApiResult<Value> {
    if me.role == "CLIENT" { return Err(ApiError::not_found("Not found")); }
    let db = &state.db;
    let claims: Vec<Claim> = sqlx::query_as(&format!(r#"{CLAIM} where "userId" = $1 order by "createdAt" desc limit 200"#)).bind(&me.id).fetch_all(db).await?;
    let boards: Vec<(String, String)> = sqlx::query_as(&format!(r#"select b.id, b.name from "Board" b where b."parentBoardId" is null and b."archivedAt" is null and {VISIBLE} order by b.name"#))
        .bind(&me.id).bind(me.privileged()).fetch_all(db).await?;
    let names_b = board_names(db, claims.iter().filter_map(|c| c.board_id.clone()).collect()).await?;
    let home = home_currency(db).await?;
    let bank: Option<String> = sqlx::query_scalar(r#"select "bankSummary" from "PayeeAccount" where "userId" = $1"#).bind(&me.id).fetch_optional(db).await?;
    let contractor = sqlx::query_scalar::<_, String>(r#"select id from "Subcontractor" where "userId" = $1"#).bind(&me.id).fetch_optional(db).await?.is_some();
    let wise = crate::wise_api::ready(db).await; // === wise ===
    let ids: Vec<String> = claims.iter().map(|c| c.id.clone()).collect();
    let payouts = payouts_of(db, "EXPENSE", &ids).await?;
    let pays = |c: &Claim| -> Vec<&PayoutRow> { payouts.iter().filter(|p| p.ref_id == c.id).collect() };
    let pending_wise = |c: &Claim| pays(c).iter().any(|p| p.method == "WISE" && (p.status == "PENDING_FUNDING" || p.status == "PROCESSING"));
    let owed: Vec<(String, i64)> = claims.iter().filter(|c| c.status == "APPROVED" || c.status == "SUBMITTED").map(|c| (c.currency.clone(), pay_state(c.amount as i64, &pays(c)).due)).collect();
    let pick = q.claim.as_deref().and_then(|x| claims.iter().find(|c| c.id == x)).or(claims.first());
    let list: Vec<Value> = claims.iter().map(|c| json!({
        "id": c.id, "href": claim_href(&c.id), "title": c.title, "sub": format!("{} · {}", dm(c.spent_on), category_label(&c.category)),
        "amount": money(c.amount as i64, &c.currency, true), "tagClass": status_tag(&c.status),
        "tag": if c.status == "APPROVED" && pending_wise(c) { "Paying" } else { status_label(&c.status) }, "active": pick.is_some_and(|p| p.id == c.id),
    })).collect();
    let panel = pick.map(|c| {
        let p = pay_state(c.amount as i64, &pays(c));
        let mut facts: Vec<[String; 2]> = vec![["Paid on".into(), dmy(c.spent_on)], ["Category".into(), category_label(&c.category).into()],
            ["Project".into(), c.board_id.as_ref().map(|b| names_b.get(b).cloned().unwrap_or_else(|| "—".into())).unwrap_or_else(|| "Not for a project".into())]];
        for (k, t) in [("Sent", c.submitted_at), ("Approved", c.approved_at), ("Paid", c.paid_at)] { if let Some(t) = t { facts.push([k.into(), dmy(t)]); } }
        json!({
            "id": c.id, "title": c.title, "status": c.status, "tagClass": status_tag(&c.status), "tag": status_label(&c.status),
            "rejectReason": c.reject_reason.clone().filter(|_| c.status == "REJECTED"), "amount": money(c.amount as i64, &c.currency, true), "facts": facts,
            "stillDue": (c.status == "APPROVED" && p.paid > 0).then(|| money(p.due, &c.currency, true)), "notes": c.notes,
            "receipt": c.file_key.as_ref().map(|_| json!({ "href": format!("/api/expenses/{}/receipt", c.id), "name": c.file_name.clone().unwrap_or_else(|| "Receipt".into()) })),
            "pendingWise": pending_wise(c),
            "payments": pays(c).iter().filter(|x| x.status == "COMPLETED").map(|x| json!({ "amount": money(x.amount_cents as i64, &x.currency, true), "text": format!("· {} · {}", dmy(x.paid_at), payment_status_label(&x.status)) })).collect::<Vec<_>>(),
            "edit": { "spentOn": c.spent_on.format("%Y-%m-%d").to_string(), "amount": format!("{:.2}", c.amount as f64 / 100.0), "currency": c.currency, "category": c.category,
                "boardId": c.board_id, "notes": c.notes.clone().unwrap_or_default(), "fileName": c.file_name },
        })
    });
    Ok(Json(json!({
        "contractor": contractor, "currency": home, "today": iso(today()),
        "hasBank": bank.is_some(), "wise": wise, // === wise ===
        "bank": bank.unwrap_or_else(|| if wise { "No bank details yet. Add them in Settings → Account → Pay so claims can be paid with Wise.".into() } else { "Wise isn’t connected, so approved claims are paid outside Omnexiar and recorded here.".into() }),
        "owed": (!owed.is_empty()).then(|| owed_total(&owed)),
        "boards": boards.iter().map(|b| json!({ "id": b.0, "name": b.1 })).collect::<Vec<_>>(),
        "claims": list, "panel": panel,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClaimIn { title: String, spent_on: String, amount_cents: i64, currency: String, category: String, board_id: Option<String>, #[serde(default)] notes: String }
struct Clean { title: String, spent_on: NaiveDateTime, amount: i32, currency: String, category: String, board_id: Option<String>, notes: Option<String> }

async fn clean_claim(db: &sqlx::PgPool, me: &Me, p: ClaimIn) -> Result<Clean, ApiError> {
    let title = p.title.trim().to_string();
    if title.chars().count() < 2 { return Err(bad("Say what it was for")); }
    if title.chars().count() > 120 { return Err(bad("Use at most 120 characters")); }
    let day = iso_day(&p.spent_on)?;
    if p.amount_cents < 1 { return Err(bad("Enter the amount")); }
    if p.amount_cents > 100_000_000_00 { return Err(bad("Invalid input")); }
    let currency = p.currency.trim().to_uppercase();
    if !CATEGORIES.iter().any(|c| c.0 == p.category) { return Err(bad("Pick a category")); }
    let notes = p.notes.trim().to_string();
    if notes.chars().count() > 1000 { return Err(bad("Use at most 1000 characters")); }
    if !crate::finance_payroll::valid_currency(&currency) { return Err(bad("Unknown currency code")); }
    if day > today() + Duration::days(1) { return Err(bad("The date can’t be in the future")); }
    let board_id = match p.board_id.filter(|b| !b.is_empty()) {
        None => None,
        Some(b) => {
            let b = id_ok(&b)?;
            let r: Option<(String, Option<String>)> = sqlx::query_as(&format!(r#"select b.id, b."parentBoardId" from "Board" b where b.id = $3 and {VISIBLE}"#))
                .bind(&me.id).bind(me.privileged()).bind(&b).fetch_optional(db).await?;
            let Some((id, parent)) = r else { return Err(bad("That project isn’t available")) };
            Some(parent.unwrap_or(id))
        }
    };
    // Stored as UTC midnight of the chosen day, so it reads the same everywhere.
    Ok(Clean { title, spent_on: day.and_hms_opt(0, 0, 0).unwrap(), amount: p.amount_cents as i32, currency, category: p.category, board_id, notes: Some(notes).filter(|s| !s.is_empty()) })
}
fn claimer(me: &Me) -> Result<(), ApiError> { if me.role == "CLIENT" { Err(bad("Only team accounts can claim expenses")) } else { Ok(()) } }
async fn my_claim(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<Claim, ApiError> {
    let c: Option<Claim> = sqlx::query_as(&format!("{CLAIM} where id = $1")).bind(id_ok(id)?).fetch_optional(db).await?;
    c.filter(|c| c.user_id == me.id).ok_or_else(|| bad("Claim not found"))
}

/// createExpense(): a draft.
pub async fn create(State(state): State<Shared>, me: Me, Json(p): Json<ClaimIn>) -> ApiResult<Value> {
    claimer(&me)?;
    limit(&me, "expense", 60, 600)?;
    let db = &state.db;
    let d = clean_claim(db, &me, p).await?;
    let id = util::new_id();
    let now = util::now();
    sqlx::query(r#"insert into "ExpenseClaim" (id, "userId", title, "spentOn", "amountCents", currency, category, "boardId", notes, status, "createdAt", "updatedAt")
        values ($1,$2,$3,$4,$5,$6,$7,$8,$9,'DRAFT',$10,$10)"#)
        .bind(&id).bind(&me.id).bind(&d.title).bind(d.spent_on).bind(d.amount).bind(&d.currency).bind(&d.category).bind(&d.board_id).bind(&d.notes).bind(now).execute(db).await?;
    Ok(Json(json!({ "ok": "Draft saved.", "id": id })))
}

/// updateExpense(): drafts and claims sent back.
pub async fn update(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<ClaimIn>) -> ApiResult<Value> {
    claimer(&me)?;
    limit(&me, "expense", 60, 600)?;
    let db = &state.db;
    let c = my_claim(db, &me, &id).await?;
    if c.status != "DRAFT" && c.status != "REJECTED" { return Err(bad("Only drafts and claims sent back to you can be changed")); }
    let d = clean_claim(db, &me, p).await?;
    let n = sqlx::query(r#"update "ExpenseClaim" set title = $2, "spentOn" = $3, "amountCents" = $4, currency = $5, category = $6, "boardId" = $7, notes = $8, "updatedAt" = $9
        where id = $1 and status in ('DRAFT', 'REJECTED')"#)
        .bind(&c.id).bind(&d.title).bind(d.spent_on).bind(d.amount).bind(&d.currency).bind(&d.category).bind(&d.board_id).bind(&d.notes).bind(util::now()).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("This claim was already submitted")); }
    Ok(Json(json!({ "ok": "Saved." })))
}

/// deleteExpense()
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let c = my_claim(db, &me, &id).await?;
    if c.status != "DRAFT" && c.status != "REJECTED" { return Err(bad("Only drafts and claims sent back to you can be deleted")); }
    let n = sqlx::query(r#"delete from "ExpenseClaim" where id = $1 and status in ('DRAFT', 'REJECTED')"#).bind(&c.id).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("This claim was already submitted")); }
    if let Some(k) = &c.file_key { remove(k); }
    Ok(Json(json!({ "ok": "Claim deleted." })))
}

/// submitExpense(): needs the receipt; owners and Finance (but not the person) are told.
pub async fn submit(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    claimer(&me)?;
    limit(&me, "expense", 30, 600)?;
    let db = &state.db;
    let c = my_claim(db, &me, &id).await?;
    if c.status != "DRAFT" && c.status != "REJECTED" { return Err(bad("This claim was already submitted")); }
    if c.file_key.is_none() { return Err(bad("Attach the receipt first")); }
    let n = sqlx::query(r#"update "ExpenseClaim" set status = 'SUBMITTED', "submittedAt" = $2, "rejectReason" = null, "updatedAt" = $2 where id = $1 and status in ('DRAFT', 'REJECTED')"#)
        .bind(&c.id).bind(util::now()).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("This claim was already submitted")); }
    let amt = fmt2(c.amount as i64, &c.currency);
    money_audit(db, "EXPENSE_SUBMITTED", &me, (&c.id, &label(&c)), &format!("{amt} · {}{}", category_label(&c.category), if c.status == "REJECTED" { " · resubmitted" } else { "" })).await;
    let to = payers(db, Some(&me.id)).await?;
    tell(db, &to, "EXPENSE_SUBMITTED", format!("{} claimed {amt}", me.name), format!("{} · waiting for approval", c.title), payer_href(&c.id), Some(&me.name), Some(&me.id)).await;
    for u in &to {
        crate::mail_alerts::person(db, u, &format!("Expense claim from {} needs approval", me.name),
            &[format!("{} claimed {amt} for “{}”. It’s waiting for your approval in Finance → Expenses.", me.name, c.title)], &payer_href(&c.id)).await;
    }
    Ok(Json(json!({ "ok": "Sent for approval." })))
}

// ───────────── The receipt (/api/expenses/[id]/receipt) ─────────────

async fn load(db: &sqlx::PgPool, id: &str) -> Result<Option<Claim>, ApiError> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') { return Ok(None); }
    Ok(sqlx::query_as(&format!("{CLAIM} where id = $1")).bind(id).fetch_optional(db).await?)
}

/// GET: the person, and owners and Finance once it's submitted.
pub async fn receipt(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> Result<Response, ApiError> {
    let nf = || ApiError::not_found("Not found");
    let c = load(&state.db, &id).await?.ok_or_else(nf)?;
    let Some(key) = &c.file_key else { return Err(nf()) };
    if c.user_id != me.id && !(can_see_pay(&me) && c.status != "DRAFT") { return Err(nf()); }
    let bytes = read(key).ok_or_else(nf)?;
    let ctype = c.file_type.as_deref().filter(|t| RECEIPT_MIMES.contains(t)).unwrap_or("application/octet-stream");
    Ok(inline_file(bytes, ctype, &c.file_name.clone().unwrap_or_else(|| "receipt".into()), "default-src 'none'; img-src 'self'; sandbox"))
}

async fn editable(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<Claim, ApiError> {
    match load(db, id).await? {
        Some(c) if c.user_id == me.id => {
            if c.status != "DRAFT" && c.status != "REJECTED" { return Err(upload_err(StatusCode::CONFLICT, "Only drafts and claims sent back to you can be changed")); }
            Ok(c)
        }
        _ => Err(ApiError::not_found("Claim not found")),
    }
}

/// POST (raw body): images (PNG, JPG, GIF, WebP) and PDFs, checked by their first bytes, 10 MB at most.
pub async fn upload(State(state): State<Shared>, me: Me, Path(id): Path<String>, headers: HeaderMap, body: Bytes) -> ApiResult<Value> {
    let db = &state.db;
    let c = editable(db, &me, &id).await?;
    if util::hit(&format!("expense-file:{}", me.id), 30, 600).is_err() { return Err(upload_err(StatusCode::TOO_MANY_REQUESTS, "You’re uploading too fast. Try again in a few minutes.")); }
    if body.len() > FILE_MAX { return Err(upload_err(StatusCode::PAYLOAD_TOO_LARGE, "The receipt can be up to 10 MB.")); }
    if body.is_empty() { return Err(bad("That file is empty.")); }
    let Some((mime, ext)) = detect(&body) else { return Err(upload_err(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Attach the receipt as a photo (JPG, PNG, WebP, GIF) or a PDF.")) };
    let key = store(&body)?;
    let name = clean_name(&file_name(&headers, "receipt"), ext);
    let n = sqlx::query(r#"update "ExpenseClaim" set "fileKey" = $2, "fileName" = $3, "fileType" = $4, "updatedAt" = $5 where id = $1 and status in ('DRAFT', 'REJECTED')"#)
        .bind(&c.id).bind(&key).bind(&name).bind(mime).bind(util::now()).execute(db).await?.rows_affected();
    if n != 1 { remove(&key); return Err(upload_err(StatusCode::CONFLICT, "This claim was already submitted")); }
    if let Some(k) = &c.file_key { remove(k); }
    Ok(Json(json!({ "ok": true, "name": name })))
}

/// POST …/receipt/remove
pub async fn remove_receipt(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let c = editable(db, &me, &id).await?;
    if let Some(k) = &c.file_key {
        sqlx::query(r#"update "ExpenseClaim" set "fileKey" = null, "fileName" = null, "fileType" = null, "updatedAt" = $2 where id = $1"#).bind(&c.id).bind(util::now()).execute(db).await?;
        remove(k);
    }
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn totals() {
        assert_eq!(by_currency(&[], "GBP"), money(0, "GBP", false));
        assert_eq!(by_currency(&[("GBP".into(), 1500), ("GBP".into(), 500)], "GBP"), money(2000, "GBP", false));
        assert_eq!(href("all", Some("x")), "/finance?tab=expenses&claim=x");
        assert_eq!(href("paid", None), "/finance?tab=expenses&status=paid");
    }
}
