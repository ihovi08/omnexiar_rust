//! "Mark as paid when the payment arrives" (src/lib/wise-matching.ts, lib/actions/wise.ts, app/api/wise/webhook,
//! lib/wise-transfer-webhook.ts). Money received in Wise is matched to sent invoices by the invoice number in the
//! payment reference (rules in wise_match.rs). How money reaches us:
//!  1. Wise webhook balances#update (signature-checked, stored in WiseWebhookDelivery, then processed here).
//!  2. Every 15 minutes, the recent balance statement when this token may read it, else the activity list (who paid).
//! Anything that isn't a clean match waits under "Wise payments to check" for an owner or Finance. Nothing is guessed.
//! The same webhook carries transfers#state-change for our payouts (wise_payouts::handle_transfer_event).
use crate::auth::Me;
use crate::finance::{can_see_pay, limit, pay_only};
use crate::finance_math::{invoice_balance, money};
use crate::shared::audit;
use crate::wise_api::{self as api, iso_z, WiseError};
use crate::wise_match::{self as rules, Candidate, Credit, MatchResult};
use crate::{util, ApiError, ApiResult, Shared};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

// ───────────── Small helpers ─────────────

fn parse_iso(v: &Value) -> Option<NaiveDateTime> { v.as_str().and_then(rules::parse_time) }
fn now() -> NaiveDateTime { util::now() }
fn ok(m: impl Into<String>) -> ApiResult<Value> { Ok(Json(json!({ "ok": m.into() }))) }
fn bad(m: impl Into<String>) -> ApiError { ApiError::bad(m) }
fn id_ok(s: &str) -> Result<String, ApiError> { crate::finance_staff::id_ok(s) }

async fn read_json(db: &sqlx::PgPool, key: &str) -> Map<String, Value> {
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = $1"#).bind(key).fetch_optional(db).await.ok().flatten();
    raw.and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}
async fn write_json(db: &sqlx::PgPool, key: &str, value: &Map<String, Value>, by: Option<&str>) -> Result<(), sqlx::Error> {
    sqlx::query(r#"insert into "WorkspaceSetting" (key, value, "updatedAt", "updatedById") values ($1, $2, $3, $4)
        on conflict (key) do update set value = excluded.value, "updatedAt" = excluded."updatedAt", "updatedById" = excluded."updatedById""#)
        .bind(key).bind(Value::Object(value.clone()).to_string()).bind(now()).bind(by).execute(db).await?;
    Ok(())
}

/// wiseSettings(): autoMatch and notify (both on unless switched off in Settings → Wise payments).
pub async fn wise_flags(db: &sqlx::PgPool) -> (bool, bool) {
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'wise'"#).fetch_optional(db).await.ok().flatten();
    match raw.and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|v| crate::settings_money::parse_wise(&v).ok()) {
        Some(w) => (w["autoMatch"].as_bool().unwrap_or(true), w["notify"].as_bool().unwrap_or(true)),
        None => (true, true),
    }
}

/// Owners and Finance (in-app; email isn't in this build).
async fn tell_finance(db: &sqlx::PgPool, title: String, body: String, href: &str) {
    let ids = crate::finance_staff::payers(db, None).await.unwrap_or_default();
    crate::finance_staff::tell(db, &ids, "WISE_PAYMENT", title, body, href.into(), None, None).await;
}

/// The webhook address: APP_URL must be the live https address (Wise only delivers to https on port 443).
pub fn webhook_url() -> Option<String> {
    let app = std::env::var("APP_URL").unwrap_or_default();
    let app = app.trim_end_matches('/');
    let host = app.strip_prefix("https://")?;
    (!host.is_empty() && !host.contains(['/', ':'])).then(|| format!("{app}/api/wise/webhook"))
}

// ───────────── Status (Settings → Wise payments) ─────────────

const KEY: &str = "wise-matching";
const FIELDS: [&str; 10] = ["since", "subscriptionId", "subscribedAt", "lastEventAt", "lastSyncAt", "lastSync", "lastSyncMessage", "lastActivityAt", "lastActivity", "lastActivityMessage"];

pub async fn read_status(db: &sqlx::PgPool) -> Map<String, Value> {
    let mut m = read_json(db, KEY).await;
    for f in FIELDS { m.entry(f).or_insert(Value::Null); }
    m
}
pub async fn write_status(db: &sqlx::PgPool, patch: Value, by: Option<&str>) {
    let mut m = read_status(db).await;
    if let Some(p) = patch.as_object() { for (k, v) in p { m.insert(k.clone(), v.clone()); } }
    if let Err(e) = write_json(db, KEY, &m, by).await { eprintln!("[wise-matching] couldn't save status: {e}"); }
}
fn s(m: &Map<String, Value>, k: &str) -> Option<String> { m.get(k).and_then(|v| v.as_str()).map(String::from) }

/// matchingReady(): something can tell Omnexiar about incoming Wise payments.
#[allow(dead_code)]
pub async fn matching_ready(db: &sqlx::PgPool) -> bool {
    let st = read_status(db).await;
    wise_flags(db).await.0 && (s(&st, "subscriptionId").is_some() || s(&st, "lastEventAt").is_some() || s(&st, "lastSync").as_deref() == Some("ok") || s(&st, "lastActivity").as_deref() == Some("ok"))
}

// ───────────── Invoices and balances ─────────────

struct OpenInv { id: String, number: String, status: String, currency: String, total: i64, client: String, contact: Option<String>, client_id: String }
async fn invoices_where(db: &sqlx::PgPool, sql_where: &str, bind: Vec<String>) -> Result<Vec<OpenInv>, sqlx::Error> {
    type R = (String, String, String, String, i32, bool, String, Option<String>, String);
    let rows: Vec<R> = sqlx::query_as(&format!(r#"select i.id, i.number, i.status, i.currency, i."totalCents", i."autoMarkPaid", c.name, c."billingContact", c.id
        from "Invoice" i join "Client" c on c.id = i."clientId" where {sql_where} order by i."dueDate" asc"#)).bind(bind).fetch_all(db).await?;
    Ok(rows.into_iter().map(|r| OpenInv { id: r.0, number: r.1, status: r.2, currency: r.3, total: r.4 as i64, client: r.6, contact: r.7, client_id: r.8 }).collect())
}
async fn balances<'e, E: sqlx::PgExecutor<'e> + Copy>(ex: E, invs: &[(String, String, i64)]) -> Result<HashMap<String, i64>, sqlx::Error> {
    let ids: Vec<String> = invs.iter().map(|i| i.0.clone()).collect();
    let pays: Vec<(String, i64)> = sqlx::query_as(r#"select "invoiceId", "amountCents"::bigint from "InvoicePayment" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(ex).await?;
    let credits: Vec<(String, i64)> = sqlx::query_as(r#"select "invoiceId", "amountCents"::bigint from "CreditNote" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(ex).await?;
    Ok(invs.iter().map(|(id, status, total)| {
        let p: Vec<i64> = pays.iter().filter(|x| &x.0 == id).map(|x| x.1).collect();
        let c: Vec<i64> = credits.iter().filter(|x| &x.0 == id).map(|x| x.1).collect();
        (id.clone(), invoice_balance(status, *total, &p, &c).2)
    }).collect())
}

#[derive(sqlx::FromRow, Clone)]
struct Wp {
    id: String,
    #[sqlx(rename = "wiseId")] wise_id: String,
    #[sqlx(rename = "amountCents")] amount: i32,
    currency: String,
    reference: Option<String>,
    #[sqlx(rename = "senderName")] sender: Option<String>,
    #[sqlx(rename = "receivedAt")] received_at: NaiveDateTime,
    status: String,
    reason: Option<String>,
    #[sqlx(rename = "invoiceId")] invoice_id: Option<String>,
}
const WP: &str = r#"select id, "wiseId", "amountCents", currency, reference, "senderName", "receivedAt", status, reason, "invoiceId" from "WisePayment""#;

/// wiseToCheck(): "Wise payments to check" with the sent invoices each one could be assigned to.
pub async fn to_check(db: &sqlx::PgPool) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<Wp> = sqlx::query_as(&format!(r#"{WP} where status = 'UNMATCHED' order by "receivedAt" desc limit 50"#)).fetch_all(db).await?;
    if rows.is_empty() { return Ok(vec![]); }
    let curs: Vec<String> = rows.iter().map(|r| r.currency.clone()).collect::<HashSet<_>>().into_iter().collect();
    let open = invoices_where(db, "i.status = 'SENT' and i.currency = any($1)", curs).await?;
    let bal = balances(db, &open.iter().map(|i| (i.id.clone(), i.status.clone(), i.total)).collect::<Vec<_>>()).await?;
    let client_ids: Vec<String> = open.iter().map(|i| i.client_id.clone()).collect();
    let contacts: Vec<(String, String)> = sqlx::query_as(r#"select "clientId", name from "ClientContact" where "clientId" = any($1)"#).bind(&client_ids).fetch_all(db).await?;
    Ok(rows.iter().map(|r| {
        let mut opts: Vec<(i64, Value)> = open.iter().filter(|i| i.currency == r.currency && bal[&i.id] >= r.amount as i64).map(|i| {
            let mut names: Vec<Option<&str>> = vec![Some(i.client.as_str()), i.contact.as_deref()];
            names.extend(contacts.iter().filter(|c| c.0 == i.client_id).map(|c| Some(c.1.as_str())));
            let payer = rules::payer_matches(r.sender.as_deref(), &names);
            let exact = bal[&i.id] == r.amount as i64;
            let score = if payer { 2 } else { 0 } + if exact { 1 } else { 0 } + if r.invoice_id.as_deref() == Some(i.id.as_str()) { 1 } else { 0 };
            let why = if payer && exact { Some("same payer and amount") } else if payer { Some("same payer") } else if exact { Some("same amount") } else { None };
            (score, json!({ "id": i.id, "number": i.number, "client": i.client, "balanceCents": bal[&i.id], "suggested": score > 0, "why": why,
                "label": format!("{} · {} · {} due{}", i.number, i.client, money(bal[&i.id], &r.currency, true), why.map(|w| format!(" · {w}")).unwrap_or_default()) }))
        }).collect();
        opts.sort_by(|a, b| b.0.cmp(&a.0));
        let amount = money(r.amount as i64, &r.currency, true);
        json!({
            "id": r.id, "wiseId": r.wise_id, "amountCents": r.amount, "currency": r.currency, "reference": r.reference, "senderName": r.sender,
            "receivedAt": iso_z(r.received_at), "reason": r.reason,
            "title": format!("{amount}{}", r.sender.as_ref().map(|n| format!(" from {n}")).unwrap_or_default()),
            "meta": format!("{} · {} · Wise {}", crate::finance_staff::dm(r.received_at) + &r.received_at.format(", %H:%M").to_string(),
                r.reference.as_ref().map(|x| format!("Reference “{x}”")).unwrap_or_else(|| "No reference from Wise".into()), r.wise_id),
            "none": format!("No sent {} invoice has {amount} or more still due. Record it by hand on the invoice if it’s a payment.", r.currency),
            "options": opts.into_iter().map(|o| o.1).collect::<Vec<_>>(),
        })
    }).collect())
}

// ───────────── Recording ─────────────

const SYSTEM: (&str, &str) = ("system", "Wise matching (automatic)");
fn is_unique(e: &sqlx::Error) -> bool { matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505")) }

/// ingestCredit(): store one credit (once per Wise transaction) and match it.
pub async fn ingest(db: &sqlx::PgPool, c: &Credit) -> Result<&'static str, sqlx::Error> {
    let id = util::new_id();
    let r = sqlx::query(r#"insert into "WisePayment" (id, "wiseId", source, "amountCents", currency, reference, "senderName", "receivedAt", status, "createdAt")
        values ($1, $2, $3, $4, $5, $6, $7, $8, 'NEW', $9)"#)
        .bind(&id).bind(&c.wise_id).bind(c.source).bind(c.amount_cents as i32).bind(&c.currency).bind(&c.reference).bind(&c.sender_name).bind(c.received_at).bind(now())
        .execute(db).await;
    match r {
        Ok(_) => { settle(db, &id).await; return Ok("new"); }
        Err(e) if is_unique(&e) => {}
        Err(e) => return Err(e),
    }
    let prev: Option<Wp> = sqlx::query_as(&format!(r#"{WP} where "wiseId" = $1"#)).bind(&c.wise_id).fetch_optional(db).await?;
    if let Some(p) = &prev {
        if p.reference.is_none() && c.reference.is_some() && p.status == "UNMATCHED" {
            let n = sqlx::query(r#"update "WisePayment" set reference = $2, "senderName" = coalesce("senderName", $3), status = 'NEW', reason = null, "invoiceId" = null
                where id = $1 and status = 'UNMATCHED' and reference is null"#).bind(&p.id).bind(&c.reference).bind(&c.sender_name).execute(db).await?.rows_affected();
            if n == 1 { settle(db, &p.id).await; return Ok("updated"); }
        }
        if p.status == "NEW" { settle(db, &p.id).await; }
    }
    Ok("duplicate")
}

/// settle(): match a NEW credit and record it — an InvoicePayment for a clean match, otherwise "to check". Safe to run twice.
pub async fn settle(db: &sqlx::PgPool, id: &str) {
    if let Err(e) = settle_inner(db, id).await { eprintln!("[wise-matching] settle failed: {e}"); }
}
async fn settle_inner(db: &sqlx::PgPool, id: &str) -> Result<(), sqlx::Error> {
    let Some(wp) = sqlx::query_as::<_, Wp>(&format!("{WP} where id = $1")).bind(id).fetch_optional(db).await? else { return Ok(()) };
    if wp.status != "NEW" { return Ok(()); }
    let numbers: Vec<String> = if wp.reference.is_some() { sqlx::query_scalar(r#"select number from "Invoice""#).fetch_all(db).await? } else { vec![] };
    let hits = rules::invoice_numbers_in(wp.reference.as_deref(), &numbers);
    let mut tx = db.begin().await?;
    let invs: Vec<(String, String, String, String, bool, i32)> = if hits.is_empty() { vec![] } else {
        sqlx::query_as(r#"select id, number, status, currency, "autoMarkPaid", "totalCents" from "Invoice" where number = any($1)"#).bind(&hits).fetch_all(&mut *tx).await?
    };
    let ids: Vec<String> = invs.iter().map(|i| i.0.clone()).collect();
    let pays: Vec<(String, i64)> = sqlx::query_as(r#"select "invoiceId", "amountCents"::bigint from "InvoicePayment" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(&mut *tx).await?;
    let credits: Vec<(String, i64)> = sqlx::query_as(r#"select "invoiceId", "amountCents"::bigint from "CreditNote" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(&mut *tx).await?;
    let found: Vec<Candidate> = invs.iter().map(|i| {
        let p: Vec<i64> = pays.iter().filter(|x| x.0 == i.0).map(|x| x.1).collect();
        let c: Vec<i64> = credits.iter().filter(|x| x.0 == i.0).map(|x| x.1).collect();
        Candidate { id: i.0.clone(), number: i.1.clone(), status: i.2.clone(), currency: i.3.clone(), auto_mark_paid: i.4, balance_cents: invoice_balance(&i.2, i.5 as i64, &p, &c).2 }
    }).collect();
    let r = rules::match_credit(wp.amount as i64, &wp.currency, wp.reference.as_deref(), &found);
    let t = now();
    // Claim the row: only one runner records it, even if a webhook and the job overlap.
    let claim = match &r {
        MatchResult::Ok { invoice_id, .. } => sqlx::query(r#"update "WisePayment" set status = 'MATCHED', "invoiceId" = $2, reason = null, "resolvedAt" = $3 where id = $1 and status = 'NEW'"#)
            .bind(&wp.id).bind(invoice_id).bind(t).execute(&mut *tx).await?,
        MatchResult::No { reason, invoice_id } => sqlx::query(r#"update "WisePayment" set status = 'UNMATCHED', reason = $2, "invoiceId" = $3 where id = $1 and status = 'NEW'"#)
            .bind(&wp.id).bind(reason).bind(invoice_id).execute(&mut *tx).await?,
    };
    if claim.rows_affected() != 1 { tx.rollback().await?; return Ok(()); }
    let mut left = 0;
    if let MatchResult::Ok { invoice_id, amount_cents, full, .. } = &r {
        let pay_id = util::new_id();
        sqlx::query(r#"insert into "InvoicePayment" (id, "invoiceId", "amountCents", "paidOn", method, note, kind, "createdById") values ($1, $2, $3, $4, 'WISE', $5, $6, null)"#)
            .bind(&pay_id).bind(invoice_id).bind(*amount_cents as i32).bind(wp.received_at).bind(format!("Wise {}", wp.wise_id).chars().take(200).collect::<String>())
            .bind(if *full { "FULL" } else { "PART" }).execute(&mut *tx).await?;
        sqlx::query(r#"update "WisePayment" set "paymentId" = $2 where id = $1"#).bind(&wp.id).bind(&pay_id).execute(&mut *tx).await?;
        if *full {
            sqlx::query(r#"update "Invoice" set status = 'PAID', "paidAt" = $2, "paidVia" = 'WISE', "updatedAt" = $3 where id = $1"#).bind(invoice_id).bind(wp.received_at).bind(t).execute(&mut *tx).await?;
        }
        left = found.iter().find(|f| &f.id == invoice_id).map(|f| f.balance_cents).unwrap_or(0) - amount_cents;
    }
    tx.commit().await?;
    let amount = money(wp.amount as i64, &wp.currency, true);
    match r {
        MatchResult::Ok { invoice_id, number, full, .. } => {
            let target = (invoice_id.as_str(), number.as_str());
            audit(db, "WISE_PAYMENT_MATCHED", "MONEY", Some(SYSTEM), Some(target), Some(&format!("{amount} · Wise {}{}", wp.wise_id, wp.sender.as_ref().map(|n| format!(" · from {n}")).unwrap_or_default()))).await;
            audit(db, "INVOICE_PAYMENT_RECORDED", "MONEY", Some(SYSTEM), Some(target), Some(&format!("{amount} · Wise · matched automatically{}", if full { " · paid in full".to_string() } else { format!(" · {} left", money(left, &wp.currency, true)) }))).await;
            if full { audit(db, "INVOICE_PAID", "MONEY", Some(SYSTEM), Some(target), Some(&format!("{amount} · Wise · matched automatically"))).await; }
            if wise_flags(db).await.1 {
                let (title, body) = if full { (format!("{number} paid via Wise"), format!("{amount} arrived in Wise and the invoice is marked paid.")) }
                    else { (format!("{amount} received for {number}"), format!("{} is still due.", money(left, &wp.currency, true))) };
                tell_finance(db, title, body, &format!("/finance?inv={invoice_id}")).await;
            }
        }
        MatchResult::No { reason, .. } => {
            audit(db, "WISE_PAYMENT_UNMATCHED", "MONEY", Some(SYSTEM), Some((&wp.id, &format!("Wise {}", wp.wise_id))), Some(&format!("{amount} · {reason}"))).await;
            tell_finance(db, format!("Wise payment to check · {amount}"), format!("{reason}. Assign it to an invoice or dismiss it."), "/finance#wise-check").await;
        }
    }
    Ok(())
}

// ───────────── Webhook deliveries ─────────────

/// The payer's reference for a webhook credit on the balance statement, when this token may read statements.
async fn lookup_reference(db: &sqlx::PgPool, ev: &rules::BalanceEvent) -> Option<(Option<String>, Option<String>)> {
    let (balance, r) = (ev.balance_id?, ev.transfer_reference.as_ref()?);
    if !api::ready(db).await { return None; }
    let st = read_status(db).await;
    if s(&st, "lastSync").as_deref() == Some("sca") && parse_iso(&st["lastSyncAt"]).is_some_and(|t| now() - t < Duration::hours(6)) { return None; }
    let res = async {
        let profile = api::business_profile_id(db).await?;
        api::statement(db, profile, balance, &ev.currency, ev.received_at - Duration::days(1), now()).await
    }.await;
    match res {
        Ok(lines) => rules::credits_from_statement(&lines).into_iter().find(|l| &l.wise_id == r).map(|l| (l.reference, l.sender_name)),
        Err(e) => {
            if e.sca { write_status(db, json!({ "lastSync": "sca", "lastSyncAt": iso_z(now()), "lastSyncMessage": e.message }), None).await; }
            None
        }
    }
}

/// processDelivery(): failures leave it unprocessed (with the error) for the job to retry.
pub async fn process_delivery(db: &sqlx::PgPool, id: &str) {
    let d: Option<(String, String, bool, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "eventType", body, test, "processedAt" from "WiseWebhookDelivery" where id = $1"#)
        .bind(id).fetch_optional(db).await.ok().flatten();
    let Some((event_type, body, test, processed)) = d else { return };
    if processed.is_some() { return; }
    let done = |error: Option<String>| async move {
        let _ = sqlx::query(r#"update "WiseWebhookDelivery" set "processedAt" = $2, error = $3 where id = $1"#).bind(id).bind(now()).bind(error).execute(db).await;
    };
    if test { return done(None).await; }
    let payload: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let r: Result<Option<String>, String> = async {
        if event_type == "transfers#state-change" {
            let ours = crate::wise_payouts::handle_transfer_event(db, &payload).await.map_err(|e| e.to_string())?;
            return Ok(if ours { None } else { Some("Transfer not sent from Omnexiar".into()) });
        }
        let Some(ev) = rules::parse_balance_event(&payload) else { return Ok(None) };
        if !wise_flags(db).await.0 { return Ok(Some("Matching is off in Settings → Wise payments".into())); }
        if let (Some(pid), true) = (ev.profile_id, api::ready(db).await) {
            if let Ok(mine) = api::business_profile_id(db).await { if mine != pid { return Ok(Some("Event for another Wise profile".into())); } }
        }
        let found = lookup_reference(db, &ev).await;
        let c = Credit { wise_id: ev.wise_id.clone(), source: "WEBHOOK", amount_cents: ev.amount_cents, currency: ev.currency.clone(),
            reference: found.as_ref().and_then(|f| f.0.clone()), sender_name: found.and_then(|f| f.1), received_at: ev.received_at };
        ingest(db, &c).await.map_err(|e| e.to_string())?;
        Ok(None)
    }.await;
    match r {
        Ok(err) => done(err).await,
        Err(msg) => {
            let msg: String = msg.chars().take(200).collect();
            eprintln!("[wise-matching] delivery {id} failed: {msg}");
            let _ = sqlx::query(r#"update "WiseWebhookDelivery" set error = $2 where id = $1"#).bind(id).bind(msg).execute(db).await;
        }
    }
}

/// POST /api/wise/webhook (public). Every request must carry Wise's RSA-SHA256 signature of the exact body in
/// X-Signature-SHA256; anything unsigned or wrongly signed is refused. Verified deliveries are stored first (idempotent
/// by X-Delivery-Id) and answered at once, then processed in the background; the 15-minute job retries leftovers.
pub async fn webhook(State(state): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    const MAX_BODY: usize = 64 * 1024;
    let reply = |code: StatusCode| (code, [("Cache-Control", "no-store")], Json(json!({ "status": if code.is_success() { "ok" } else { "refused" } }))).into_response();
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).map(str::trim);
    let ip = h("x-forwarded-for").and_then(|v| v.split(',').next()).map(str::trim).or(h("x-real-ip")).unwrap_or("local").to_string();
    if util::hit(&format!("wise-webhook:{ip}"), 120, 60).is_err() { return reply(StatusCode::TOO_MANY_REQUESTS); }
    if h("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) > MAX_BODY || body.len() > MAX_BODY { return reply(StatusCode::PAYLOAD_TOO_LARGE); }
    if body.is_empty() { return reply(StatusCode::BAD_REQUEST); }
    let db = &state.db;
    let key = rules::webhook_key(api::is_sandbox(db).await);
    if !rules::verify_signature(&body, h("x-signature-sha256"), &key) {
        eprintln!("[wise-webhook] refused a request with a missing or invalid signature");
        return reply(StatusCode::UNAUTHORIZED);
    }
    let Ok(text) = std::str::from_utf8(&body) else { return reply(StatusCode::BAD_REQUEST) };
    let Ok(payload) = serde_json::from_str::<Value>(text) else { return reply(StatusCode::BAD_REQUEST) };
    let event_type: String = payload["event_type"].as_str().map(|s| s.chars().take(64).collect()).unwrap_or_else(|| "unknown".into());
    let id = match h("x-delivery-id") {
        Some(d) if (8..=64).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => d.to_string(),
        _ => {
            use sha2::{Digest, Sha256};
            let hx: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
            format!("sha256-{}", &hx[..48])
        }
    };
    let test = h("x-test-notification") == Some("true");
    let r = sqlx::query(r#"insert into "WiseWebhookDelivery" (id, "eventType", body, test, "receivedAt") values ($1, $2, $3, $4, $5)"#)
        .bind(&id).bind(&event_type).bind(text).bind(test).bind(now()).execute(db).await;
    match r {
        Ok(_) => {}
        // Already stored: a retry of a delivery we have. Acknowledge so Wise stops retrying; the job handles leftovers.
        Err(e) if is_unique(&e) => return reply(StatusCode::OK),
        Err(e) => { eprintln!("[wise-webhook] couldn't store delivery: {e}"); return reply(StatusCode::INTERNAL_SERVER_ERROR); }
    }
    let db = db.clone();
    tokio::spawn(async move {
        write_status(&db, json!({ "lastEventAt": iso_z(now()) }), None).await;
        process_delivery(&db, &id).await;
    });
    reply(StatusCode::OK)
}

// ───────────── Statement sync, activities and the job ─────────────

/// Read the last 3 days of each balance statement and match new incoming payments. ("ok" | "sca" | "error" | "off", added, message)
pub async fn sync_statements(db: &sqlx::PgPool, t: NaiveDateTime) -> (&'static str, i64, String) {
    if !api::ready(db).await { return ("off", 0, "No Wise API token set".into()); }
    let st = read_status(db).await;
    let since = parse_iso(&st["since"]);
    if since.is_none() { write_status(db, json!({ "since": iso_z(t) }), None).await; }
    let since = since.unwrap_or(t);
    let from = since.max(t - Duration::days(3));
    let mut added = 0;
    let r: Result<(), WiseError> = async {
        let profile = api::business_profile_id(db).await?;
        for (bid, cur) in api::list_balances(db, profile).await? {
            let lines = api::statement(db, profile, bid, &cur, from, t).await?;
            for c in rules::credits_from_statement(&lines).into_iter().filter(|c| c.received_at >= since) {
                match ingest(db, &c).await { Ok("duplicate") => {}, Ok(_) => added += 1, Err(e) => eprintln!("[wise-matching] couldn't store a payment: {e}") }
            }
        }
        Ok(())
    }.await;
    match r {
        Ok(()) => {
            let message = if added > 0 { format!("{added} new {}", if added == 1 { "payment" } else { "payments" }) } else { "No new payments".into() };
            write_status(db, json!({ "lastSync": "ok", "lastSyncAt": iso_z(t), "lastSyncMessage": message }), None).await;
            ("ok", added, message)
        }
        Err(e) => {
            let state = if e.sca { "sca" } else { "error" };
            let message = if e.net { "Couldn’t reach Wise".to_string() } else { e.message };
            write_status(db, json!({ "lastSync": state, "lastSyncAt": iso_z(t), "lastSyncMessage": message }), None).await;
            (state, added, message)
        }
    }
}

/// syncActivities(): add the payer's name to waiting payments, only when exactly one received activity fits.
pub async fn sync_activities(db: &sqlx::PgPool, t: NaiveDateTime) -> (bool, String) {
    let mut named = 0u64;
    let r: Result<(), WiseError> = async {
        let profile = api::business_profile_id(db).await?;
        let credits = rules::credits_from_activities(&api::recent_activities(db, profile).await?);
        let waiting: Vec<Wp> = sqlx::query_as(&format!(r#"{WP} where status = 'UNMATCHED' and "senderName" is null and "receivedAt" > $1"#)).bind(t - Duration::days(30))
            .fetch_all(db).await.map_err(|_| WiseError { message: "Couldn’t read waiting payments".into(), status: 0, sca: false, details: vec![], net: false })?;
        let near = |a: NaiveDateTime, b: NaiveDateTime| (a - b).num_milliseconds().abs() <= 3_600_000;
        for w in &waiting {
            let fits: Vec<_> = credits.iter().filter(|c| c.amount_cents == w.amount as i64 && c.currency == w.currency && near(c.at, w.received_at)).collect();
            if fits.len() != 1 { continue; }
            let c = fits[0];
            let Some(name) = &c.sender_name else { continue };
            if waiting.iter().any(|o| o.id != w.id && o.amount as i64 == c.amount_cents && o.currency == c.currency && near(c.at, o.received_at)) { continue; }
            named += sqlx::query(r#"update "WisePayment" set "senderName" = $2 where id = $1 and status = 'UNMATCHED' and "senderName" is null"#).bind(&w.id).bind(name)
                .execute(db).await.map(|r| r.rows_affected()).unwrap_or(0);
        }
        Ok(())
    }.await;
    match r {
        Ok(()) => {
            let message = if named > 0 { format!("Payer found for {named} {}", if named == 1 { "payment" } else { "payments" }) } else { "Nothing new".into() };
            write_status(db, json!({ "lastActivity": "ok", "lastActivityAt": iso_z(t), "lastActivityMessage": message }), None).await;
            (true, message)
        }
        Err(e) => {
            let message = if e.net { "Couldn’t reach Wise".to_string() } else { e.message };
            write_status(db, json!({ "lastActivity": "error", "lastActivityAt": iso_z(t), "lastActivityMessage": message }), None).await;
            (false, message)
        }
    }
}

/// runWiseMatching(): retry unprocessed deliveries, settle anything left NEW, and read statements or activities.
/// ("ok" | "activities" | "off" | "error" | "sca", message)
pub async fn run(db: &sqlx::PgPool, force: bool) -> (&'static str, String) {
    let t = now();
    let pending: Vec<String> = sqlx::query_scalar(r#"select id from "WiseWebhookDelivery" where "processedAt" is null and "receivedAt" > $1 and "receivedAt" < $2 limit 200"#)
        .bind(t - Duration::days(14)).bind(t - Duration::seconds(30)).fetch_all(db).await.unwrap_or_default();
    for id in pending { process_delivery(db, &id).await; }
    let stuck: Vec<String> = sqlx::query_scalar(r#"select id from "WisePayment" where status = 'NEW' and "createdAt" < $1"#).bind(t - Duration::seconds(60)).fetch_all(db).await.unwrap_or_default();
    for id in stuck { settle(db, &id).await; }
    if !wise_flags(db).await.0 { return ("off", "Matching is off in Settings → Wise payments".into()); }
    if !api::ready(db).await { return ("off", "No Wise API token set".into()); }
    // Statements carry the payer's reference but are refused to personal tokens for UK and EEA accounts: try them at most
    // every 6 hours once refused; the activity list (who paid) is read every time.
    let st = read_status(db).await;
    let sca_recently = s(&st, "lastSync").as_deref() == Some("sca") && parse_iso(&st["lastSyncAt"]).is_some_and(|x| t - x < Duration::hours(6));
    if !sca_recently || force {
        let (state, added, message) = sync_statements(db, t).await;
        if state == "ok" { if added > 0 { println!("[wise-matching] {message}"); } return ("ok", message); }
        if state == "error" { return ("error", message); }
    }
    let (ok, message) = sync_activities(db, t).await;
    (if ok { "activities" } else { "error" }, message)
}

/// The matching job (every 15 minutes, first run after 90 s) and the transfer webhook check (after 60 s), once per
/// process. WISE_MATCHING=off disables both.
pub fn start(db: sqlx::PgPool) {
    if std::env::var("WISE_MATCHING").map(|v| v == "off").unwrap_or(false) { return; }
    let d2 = db.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        ensure_transfer_webhook(&d2, false).await;
    });
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(90)).await;
        loop {
            run(&db, false).await;
            tokio::time::sleep(std::time::Duration::from_secs(15 * 60)).await;
        }
    });
}

// ───────────── Transfer updates webhook (lib/wise-transfer-webhook.ts) ─────────────

const HOOK_KEY: &str = "wise.transferWebhook";
pub async fn read_hook(db: &sqlx::PgPool) -> Map<String, Value> {
    let mut m = read_json(db, HOOK_KEY).await;
    for f in ["id", "url", "profileId", "at", "error"] { m.entry(f).or_insert(Value::Null); }
    m
}

/// Make sure the transfers#state-change subscription exists. `force` re-checks with Wise. Never fails.
pub async fn ensure_transfer_webhook(db: &sqlx::PgPool, force: bool) -> Map<String, Value> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _g = LOCK.lock().await;
    let mut prev = read_hook(db).await;
    if !api::ready(db).await { return prev; }
    let Some(url) = webhook_url() else {
        prev.insert("error".into(), json!("APP_URL isn’t a public https address, so Wise can’t send transfer updates. Use “Check status” on payments."));
        let _ = write_json(db, HOOK_KEY, &prev, None).await;
        return prev;
    };
    let r: Result<Map<String, Value>, WiseError> = async {
        let profile = api::business_profile_id(db).await?;
        if !force && prev["id"].is_string() && prev["url"].as_str() == Some(&url) && prev["profileId"].as_i64() == Some(profile) && prev["error"].is_null() { return Ok(prev.clone()); }
        let subs = api::list_subscriptions(db, profile).await?;
        let sub = match subs.into_iter().find(|x| x["trigger_on"] == "transfers#state-change" && x["delivery"]["url"].as_str() == Some(&url)) {
            Some(s) => s,
            None => api::create_subscription(db, profile, "transfers#state-change", &url).await?,
        };
        let m = json!({ "id": sub["id"].as_str().map(String::from).unwrap_or_else(|| sub["id"].to_string()), "url": url, "profileId": profile, "at": iso_z(now()), "error": null });
        Ok(m.as_object().cloned().unwrap_or_default())
    }.await;
    match r {
        Ok(m) => {
            if prev["id"] != m["id"] { println!("[wise] transfer updates webhook is set up"); }
            let _ = write_json(db, HOOK_KEY, &m, None).await;
            m
        }
        Err(e) => {
            let error = if e.denied() { "Wise didn’t let this API token create the webhook. Add it in Wise (Settings → Developer tools → Webhooks: event transfers#state-change, address this site’s /api/wise/webhook), or use “Check status” on payments.".to_string() }
                else { format!("Couldn’t set up the Wise webhook: {}", e.message.chars().take(160).collect::<String>()) };
            eprintln!("[wise] transfer updates webhook: {error}");
            prev.insert("error".into(), json!(error));
            let _ = write_json(db, HOOK_KEY, &prev, None).await;
            prev
        }
    }
}

// ───────────── Endpoints ─────────────

/// Extra data for Settings → Wise payments (settings_money::wise_page): live status, matching, payments to check and
/// the transfer webhook row.
pub async fn settings_extra(db: &sqlx::PgPool) -> Result<Value, ApiError> {
    let token = api::ready(db).await;
    let st = read_status(db).await;
    let hook = read_hook(db).await;
    Ok(json!({
        "status": api::status(db, false).await,
        "matching": {
            "token": token, "webhookUrl": webhook_url(), "subscribed": st["subscriptionId"].is_string(), "subscribedAt": st["subscribedAt"],
            "lastEventAt": st["lastEventAt"], "lastSyncAt": st["lastSyncAt"], "lastSync": st["lastSync"], "lastSyncMessage": st["lastSyncMessage"],
            "lastActivityAt": st["lastActivityAt"], "lastActivity": st["lastActivity"], "lastActivityMessage": st["lastActivityMessage"],
        },
        "toCheck": to_check(db).await?,
        "transferHook": { "token": token, "connected": hook["id"].is_string(), "at": hook["at"], "error": hook["error"] },
    }))
}

/// GET /api/wise/to-check: Finance → Invoices "Wise payments to check" (owners and Finance).
pub async fn to_check_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    if !can_see_pay(&me) { return Ok(Json(json!({ "rows": [] }))); }
    Ok(Json(json!({ "rows": to_check(&state.db).await? })))
}

/// refreshWise(): re-check the connection now (skips the one-minute cache). Admin and Finance.
pub async fn refresh_connection(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "wise-refresh", 10, 60)?;
    let st = api::status(&state.db, true).await;
    match st["state"].as_str() {
        Some("connected") => ok("Wise connected"),
        Some("off") => Err(bad("No Wise API token on the server")),
        _ => Err(bad(st["reason"].as_str().unwrap_or("Couldn’t reach Wise"))),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignIn { invoice_id: String }

/// assignWisePayment(): record an unmatched Wise payment on a sent invoice (same currency, no more than the balance).
pub async fn assign(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<AssignIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let wp: Option<Wp> = sqlx::query_as(&format!("{WP} where id = $1")).bind(id_ok(&id)?).fetch_optional(db).await?;
    let Some(wp) = wp.filter(|w| w.status == "UNMATCHED") else { return Err(bad("That payment was already handled")) };
    let inv: Option<(String, String)> = sqlx::query_as(r#"select id, number from "Invoice" where id = $1"#).bind(id_ok(&b.invoice_id)?).fetch_optional(db).await?;
    let Some((inv_id, number)) = inv else { return Err(bad("Unknown invoice")) };
    let mut tx = db.begin().await?;
    let cur: (String, i32, String) = sqlx::query_as(r#"select status, "totalCents", currency from "Invoice" where id = $1 for update"#).bind(&inv_id).fetch_one(&mut *tx).await?;
    if cur.0 != "SENT" { return Err(bad(if cur.0 == "PAID" { format!("{number} is already paid") } else { "Only sent invoices take payments".into() })); }
    if cur.2 != wp.currency { return Err(bad(format!("This payment is in {} and {number} is in {}", wp.currency, cur.2))); }
    let bal = {
        let p: Vec<i64> = sqlx::query_scalar(r#"select "amountCents"::bigint from "InvoicePayment" where "invoiceId" = $1"#).bind(&inv_id).fetch_all(&mut *tx).await?;
        let c: Vec<i64> = sqlx::query_scalar(r#"select "amountCents"::bigint from "CreditNote" where "invoiceId" = $1"#).bind(&inv_id).fetch_all(&mut *tx).await?;
        invoice_balance(&cur.0, cur.1 as i64, &p, &c).2
    };
    let amount_c = wp.amount as i64;
    if amount_c > bal { return Err(bad(format!("That's more than the {} still due — record it by hand instead", money(bal, &cur.2, true)))); }
    let t = now();
    let n = sqlx::query(r#"update "WisePayment" set status = 'ASSIGNED', "invoiceId" = $2, "resolvedById" = $3, "resolvedAt" = $4 where id = $1 and status = 'UNMATCHED'"#)
        .bind(&wp.id).bind(&inv_id).bind(&me.id).bind(t).execute(&mut *tx).await?.rows_affected();
    if n != 1 { return Err(bad("That payment was already handled")); }
    let full = amount_c == bal;
    let pay_id = util::new_id();
    sqlx::query(r#"insert into "InvoicePayment" (id, "invoiceId", "amountCents", "paidOn", method, note, kind, "createdById") values ($1, $2, $3, $4, 'WISE', $5, $6, $7)"#)
        .bind(&pay_id).bind(&inv_id).bind(wp.amount).bind(wp.received_at).bind(format!("Wise {}", wp.wise_id).chars().take(200).collect::<String>())
        .bind(if full { "FULL" } else { "PART" }).bind(&me.id).execute(&mut *tx).await?;
    sqlx::query(r#"update "WisePayment" set "paymentId" = $2 where id = $1"#).bind(&wp.id).bind(&pay_id).execute(&mut *tx).await?;
    if full { sqlx::query(r#"update "Invoice" set status = 'PAID', "paidAt" = $2, "paidVia" = 'WISE', "updatedAt" = $3 where id = $1"#).bind(&inv_id).bind(wp.received_at).bind(t).execute(&mut *tx).await?; }
    tx.commit().await?;
    let amount = money(amount_c, &wp.currency, true);
    let left = money(bal - amount_c, &wp.currency, true);
    let actor = Some((me.id.as_str(), me.name.as_str()));
    let target = Some((inv_id.as_str(), number.as_str()));
    audit(db, "WISE_PAYMENT_ASSIGNED", "MONEY", actor, target, Some(&format!("{amount} · Wise {}", wp.wise_id))).await;
    audit(db, "INVOICE_PAYMENT_RECORDED", "MONEY", actor, target, Some(&format!("{amount} · Wise · assigned from Wise payments to check{}", if full { " · paid in full".to_string() } else { format!(" · {left} left") }))).await;
    if full { audit(db, "INVOICE_PAID", "MONEY", actor, target, Some(&format!("{amount} · Wise"))).await; }
    ok(if full { format!("{number} is paid in full.") } else { format!("{amount} recorded on {number} · {left} still due.") })
}

/// dismissWisePayment(): not an invoice payment (a refund, a transfer between own accounts…).
pub async fn dismiss(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let wp: Option<Wp> = sqlx::query_as(&format!("{WP} where id = $1")).bind(id_ok(&id)?).fetch_optional(db).await?;
    let Some(wp) = wp else { return Err(bad("Unknown payment")) };
    let n = sqlx::query(r#"update "WisePayment" set status = 'DISMISSED', "resolvedById" = $2, "resolvedAt" = $3 where id = $1 and status = 'UNMATCHED'"#)
        .bind(&wp.id).bind(&me.id).bind(now()).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("That payment was already handled")); }
    audit(db, "WISE_PAYMENT_DISMISSED", "MONEY", Some((&me.id, &me.name)), Some((&wp.id, &format!("Wise {}", wp.wise_id))),
        Some(&format!("{}{}", money(wp.amount as i64, &wp.currency, true), wp.reference.as_ref().map(|r| format!(" · reference “{r}”")).unwrap_or_default()))).await;
    ok("Payment dismissed.")
}

fn owner(me: &Me) -> Result<(), ApiError> { if me.role == "ADMIN" { Ok(()) } else { Err(ApiError::forbidden("Only owners can do this")) } }

/// turnOnWiseMatching(): owner only — subscribe to balances#update and switch matching on.
pub async fn turn_on(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    limit(&me, "wise-subscribe", 5, 300)?;
    let db = &state.db;
    if !api::ready(db).await { return Err(bad("Add the Wise API token in Settings → Integrations & API keys first.")); }
    let Some(url) = webhook_url() else { return Err(bad("Wise only sends webhooks to an https address on port 443 — set APP_URL to the live https address")) };
    let r: Result<Value, String> = async {
        let profile = api::business_profile_id(db).await.map_err(|e| e.message)?;
        let existing = api::list_subscriptions(db, profile).await.unwrap_or_default().into_iter().find(|s| s["trigger_on"] == "balances#update" && s["delivery"]["url"].as_str() == Some(&url));
        match existing {
            Some(s) => Ok(s),
            None => api::create_subscription(db, profile, "balances#update", &url).await.map_err(|e| if e.denied() {
                "Wise didn’t let this API token create the webhook. Create it in Wise instead (steps below), then come back.".to_string()
            } else { e.message }),
        }
    }.await;
    let sub = r.map_err(bad)?;
    let t = iso_z(now());
    let st = read_status(db).await;
    let sub_id = sub["id"].as_str().map(String::from).unwrap_or_else(|| sub["id"].to_string());
    write_status(db, json!({ "subscriptionId": sub_id, "subscribedAt": t, "since": st.get("since").filter(|v| v.is_string()).cloned().unwrap_or(json!(t)) }), Some(&me.id)).await;
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'wise'"#).fetch_optional(db).await?;
    let mut w = raw.and_then(|r| serde_json::from_str::<Value>(&r).ok()).and_then(|v| crate::settings_money::parse_wise(&v).ok());
    if let Some(w) = w.as_mut().filter(|w| w["autoMatch"] == json!(false)) {
        w["autoMatch"] = json!(true);
        crate::settings_account::write_setting(db, "wise", w, &me.id).await?;
    }
    audit(db, "WISE_MATCHING_ON", "SETTINGS", Some((&me.id, &me.name)), Some(("", "Wise payments")), Some(&format!("Webhook balances#update → {url}"))).await;
    ok("Payment matching is on. Wise sends a test event to check the address.")
}

/// setUpWiseTransferWebhook(): owner only — create (or re-check) the transfers#state-change webhook.
pub async fn set_up_transfer_webhook(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    limit(&me, "wise-subscribe", 5, 300)?;
    let db = &state.db;
    if !api::ready(db).await { return Err(bad("Add the Wise API token in Settings → Integrations & API keys first.")); }
    let s = ensure_transfer_webhook(db, true).await;
    if let Some(e) = s["error"].as_str() { return Err(bad(e)); }
    audit(db, "WISE_TRANSFER_WEBHOOK_ON", "SETTINGS", Some((&me.id, &me.name)), Some(("", "Wise payouts")), Some(&format!("Webhook transfers#state-change → {}", s["url"].as_str().unwrap_or("")))).await;
    ok("Wise transfer updates are on.")
}

/// checkWisePaymentsNow(): retry stored webhooks and read recent Wise payments (when Wise allows it).
pub async fn check_now(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    pay_only(&me)?;
    crate::settings_account::throttle(&format!("wise-refresh:{}", me.id), 6, 60)?;
    let (st, message) = run(&state.db, true).await;
    match st {
        "ok" => ok(message),
        "activities" => ok(format!("Checked Wise · {message}")),
        _ => Err(bad(message)),
    }
}
