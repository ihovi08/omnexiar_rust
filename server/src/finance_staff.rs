//! Staff pay helpers shared by Finance → Payroll, Bills and Expense claims, /expenses and /my-invoices
//! (lib/staff-pay.ts, staff-pay-shared.ts, subcontractors-shared.ts, upload-store.ts).
//! Payments are recorded by hand: the Wise connection isn't in the Rust build, so "Pay with Wise", "Pay everyone with
//! Wise" and "Check status" aren't offered (the pages say so). Bank details are never stored here, only shown masked.
use crate::auth::Me;
use crate::finance_math::money;
use crate::shared::{audit, notify, Notify};
use crate::ApiError;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime};
use serde::Deserialize;

pub(crate) const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// dayMonth() / dayMonthYear() (lib/utc-date.ts): a stored date read in UTC, "8 Dec" / "8 Dec 2026".
pub(crate) fn dm(t: NaiveDateTime) -> String { format!("{} {}", t.day(), MON[t.month0() as usize]) }
pub(crate) fn dmy(t: NaiveDateTime) -> String { format!("{} {} {}", t.day(), MON[t.month0() as usize], t.year()) }
pub(crate) fn today() -> NaiveDate { Local::now().date_naive() }
pub(crate) fn iso(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }

pub(crate) fn bad(m: impl Into<String>) -> ApiError { ApiError::bad(m) }
pub(crate) fn id_ok(s: &str) -> Result<String, ApiError> {
    let s = s.trim();
    if s.is_empty() || s.len() > 64 { Err(bad("Invalid input")) } else { Ok(s.to_string()) }
}
/// A `YYYY-MM-DD` day ("Use a valid date").
pub(crate) fn iso_day(s: &str) -> Result<NaiveDate, ApiError> {
    let b = s.as_bytes();
    if s.len() != 10 || b[4] != b'-' || b[7] != b'-' { return Err(bad("Use a valid date")); }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| bad("Use a valid date"))
}
/// JS number text: 20 → "20", 12.5 → "12.5".
pub(crate) fn num(x: f64) -> String { format!("{x}") }
pub(crate) fn js_round(x: f64) -> i64 { (x + 0.5).floor() as i64 }

pub(crate) async fn money_audit(db: &sqlx::PgPool, action: &str, me: &Me, target: (&str, &str), detail: &str) {
    audit(db, action, "MONEY", Some((&me.id, &me.name)), Some(target), Some(detail).filter(|d| !d.is_empty())).await;
}

// ───────────── Labels (subcontractors-shared.ts, staff-pay-shared.ts) ─────────────

/// Bills and expense claims use the same words and colours.
pub(crate) fn status_label(s: &str) -> &'static str {
    match s { "SUBMITTED" => "Waiting for approval", "APPROVED" => "Approved", "REJECTED" => "Sent back", "PAID" => "Paid", _ => "Draft" }
}
pub(crate) fn status_tag(s: &str) -> &'static str {
    match s { "SUBMITTED" => "tag-progress", "APPROVED" => "tag-warning", "REJECTED" => "tag-delayed", "PAID" => "tag-done", _ => "tag-neutral" }
}
pub(crate) fn payment_status_label(s: &str) -> String {
    match s { "COMPLETED" => "Paid", "PENDING_FUNDING" => "Approve in Wise", "PROCESSING" => "Sending", "FAILED" => "Failed", o => o }.to_string()
}
pub(crate) fn payment_status_class(s: &str) -> &'static str {
    match s { "COMPLETED" => "text-delivered", "FAILED" => "text-delayed", _ => "text-warning" }
}
pub(crate) const CATEGORIES: [(&str, &str); 8] = [
    ("TRAVEL", "Travel"), ("MEALS", "Meals"), ("ACCOMMODATION", "Accommodation"), ("SOFTWARE", "Software and subscriptions"),
    ("EQUIPMENT", "Equipment"), ("OFFICE", "Office supplies"), ("TRAINING", "Training"), ("OTHER", "Other"),
];
pub(crate) fn category_label(k: &str) -> &'static str { CATEGORIES.iter().find(|c| c.0 == k).map(|c| c.1).unwrap_or("Other") }

/// What has been paid (completed payments), what is on its way (Wise) and what is still owed (billBalance).
pub(crate) fn bill_balance(total: i64, payments: &[(i64, String)]) -> (i64, i64, i64) {
    let paid: i64 = payments.iter().filter(|p| p.1 == "COMPLETED").map(|p| p.0).sum();
    let pending: i64 = payments.iter().filter(|p| p.1 == "PENDING_FUNDING" || p.1 == "PROCESSING").map(|p| p.0).sum();
    (paid, pending, (total - paid).max(0))
}

#[derive(sqlx::FromRow, Clone)]
pub(crate) struct PayoutRow {
    pub id: String,
    #[sqlx(rename = "refId")] pub ref_id: String,
    #[sqlx(rename = "amountCents")] pub amount_cents: i32,
    pub currency: String,
    pub method: String,
    pub status: String,
    #[sqlx(rename = "paidAt")] pub paid_at: NaiveDateTime,
    pub reference: Option<String>,
    pub error: Option<String>,
    #[sqlx(rename = "recordedById")] pub recorded_by_id: String,
    #[sqlx(rename = "createdAt")] pub created_at: NaiveDateTime,
}
pub(crate) const PAYOUT_COLS: &str = r#"id, "refId", "amountCents", currency, method, status, "paidAt", reference, error, "recordedById", "createdAt""#;

pub(crate) struct PayState { pub paid: i64, pub pending: i64, pub due: i64, pub state: &'static str, pub error: Option<String> }
/// payState(): paid, on its way and still due, plus a one-word state. The newest attempt decides "Failed".
pub(crate) fn pay_state(amount: i64, payouts: &[&PayoutRow]) -> PayState {
    let paid: i64 = payouts.iter().filter(|p| p.status == "COMPLETED").map(|p| p.amount_cents as i64).sum();
    let waiting = payouts.iter().any(|p| p.status == "PENDING_FUNDING");
    let sending = payouts.iter().any(|p| p.status == "PROCESSING");
    let pending: i64 = payouts.iter().filter(|p| p.status == "PENDING_FUNDING" || p.status == "PROCESSING").map(|p| p.amount_cents as i64).sum();
    let due = (amount - paid).max(0);
    let last = payouts.iter().max_by_key(|p| p.created_at);
    let state = if amount <= 0 { "NOTHING" } else if due == 0 { "PAID" } else if waiting { "WAITING" } else if sending { "SENDING" }
        else if last.is_some_and(|l| l.status == "FAILED") { "FAILED" } else if paid > 0 { "PART" } else { "UNPAID" };
    let error = last.filter(|l| l.status == "FAILED" || l.status == "PENDING_FUNDING").and_then(|l| l.error.clone());
    PayState { paid, pending, due, state, error }
}
pub(crate) fn pay_state_label(s: &str) -> &'static str {
    match s { "NOTHING" => "Nothing to pay", "PART" => "Part paid", "WAITING" => "Waiting for Wise approval", "SENDING" => "Sending with Wise", "PAID" => "Paid", "FAILED" => "Failed", _ => "Unpaid" }
}
pub(crate) fn pay_state_tag(s: &str) -> &'static str {
    match s { "NOTHING" => "tag-neutral", "PART" => "tag-warning", "WAITING" | "SENDING" => "tag-progress", "PAID" => "tag-done", "FAILED" => "tag-delayed", _ => "tag-new" }
}

// ───────────── People ─────────────

/// Active owners and Finance (who approve and pay), optionally without one person.
pub(crate) async fn payers(db: &sqlx::PgPool, except: Option<&str>) -> Result<Vec<String>, ApiError> {
    Ok(sqlx::query_scalar(r#"select id from "User" where active and role in ('ADMIN', 'FINANCE') and ($1::text is null or id <> $1)"#).bind(except).fetch_all(db).await?)
}
/// In-app notification; the callers email through mail_alerts.rs. Never fails the action.
pub(crate) async fn tell(db: &sqlx::PgPool, to: &[String], kind: &str, title: String, body: String, href: String, actor: Option<&str>, except: Option<&str>) {
    let ids: Vec<Option<String>> = to.iter().map(|s| Some(s.clone())).collect();
    let _ = notify(db, &ids, Notify { kind, title, body: Some(body), href, actor_name: actor.map(String::from) }, except).await;
}
pub(crate) async fn names(db: &sqlx::PgPool, ids: Vec<String>) -> Result<std::collections::HashMap<String, String>, ApiError> {
    Ok(sqlx::query_as::<_, (String, String)>(r#"select id, name from "User" where id = any($1)"#).bind(&ids).fetch_all(db).await?.into_iter().collect())
}

// ───────────── Recording a payment by hand ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PaymentIn {
    pub amount_cents: i64,
    pub paid_on: String,
    #[serde(default)]
    pub reference: String,
}
/// PaymentInput: amount ≥ 1 cent, a date that isn't in the future, a reference of at most 120 characters.
pub(crate) fn check_payment(p: &PaymentIn) -> Result<(i64, NaiveDateTime, Option<String>), ApiError> {
    if p.amount_cents < 1 { return Err(bad("Enter the amount")); }
    if p.amount_cents > 100_000_000_00 { return Err(bad("Invalid input")); }
    let day = iso_day(&p.paid_on)?;
    if day > today() + Duration::days(1) { return Err(bad("The payment date can’t be in the future")); }
    let r = p.reference.trim();
    if r.chars().count() > 120 { return Err(bad("Use at most 120 characters")); }
    Ok((p.amount_cents, crate::shared::local_midnight(day), Some(r.to_string()).filter(|s| !s.is_empty())))
}
pub(crate) fn fmt2(cents: i64, cur: &str) -> String { money(cents, cur, true) }

/// A MANUAL, COMPLETED payout (a payroll line or an expense claim) and its audit line.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn record_payout(db: &sqlx::PgPool, kind: &str, ref_id: &str, user_id: &str, amount: i64, currency: &str, paid_at: NaiveDateTime, reference: &Option<String>, me: &Me, label: &str) -> Result<(), ApiError> {
    let now = crate::util::now();
    sqlx::query(r#"insert into "Payout" (id, kind, "refId", "userId", "amountCents", currency, method, status, "paidAt", reference, "recordedById", "createdAt", "updatedAt")
        values ($1, $2, $3, $4, $5, $6, 'MANUAL', 'COMPLETED', $7, $8, $9, $10, $10)"#)
        .bind(crate::util::new_id()).bind(kind).bind(ref_id).bind(user_id).bind(amount as i32).bind(currency).bind(paid_at).bind(reference).bind(&me.id).bind(now)
        .execute(db).await?;
    let action = if kind == "PAYROLL" { "PAYROLL_PAYMENT_RECORDED" } else { "EXPENSE_PAYMENT_RECORDED" };
    let detail = format!("{} · recorded by hand{}", fmt2(amount, currency), reference.as_ref().map(|r| format!(" · {}", r.chars().take(60).collect::<String>())).unwrap_or_default());
    money_audit(db, action, me, (ref_id, label), &detail).await;
    Ok(())
}
pub(crate) async fn payouts_of(db: &sqlx::PgPool, kind: &str, refs: &[String]) -> Result<Vec<PayoutRow>, ApiError> {
    Ok(sqlx::query_as(&format!(r#"select {PAYOUT_COLS} from "Payout" where kind = $1 and "refId" = any($2) order by "createdAt""#)).bind(kind).bind(refs).fetch_all(db).await?)
}

// ───────────── Files (upload-store.ts) ─────────────

pub(crate) const FILE_MAX: usize = 10 * 1024 * 1024;

fn upload_dir() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into())) }
fn key_ok(k: &str) -> bool { k.len() == 48 && k.bytes().all(|b| b.is_ascii_hexdigit()) }

/// detectType(): the type from the first bytes, never from the name. Images (PNG, JPG, GIF, WebP) and PDFs.
pub(crate) fn detect(buf: &[u8]) -> Option<(&'static str, &'static str)> {
    if buf.starts_with(b"%PDF-") { return Some(("application/pdf", "pdf")); }
    if buf.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) { return Some(("image/png", "png")); }
    if buf.starts_with(&[0xFF, 0xD8, 0xFF]) { return Some(("image/jpeg", "jpg")); }
    if buf.starts_with(b"GIF87a") || buf.starts_with(b"GIF89a") { return Some(("image/gif", "gif")); }
    if buf.len() >= 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WEBP" { return Some(("image/webp", "webp")); }
    None
}
/// storeBytes(): a random 48-hex key, outside the web root, owner-only (the same store the current app uses).
pub(crate) fn store(bytes: &[u8]) -> Result<String, ApiError> {
    use rand::RngCore;
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let r: std::io::Result<String> = (|| {
        let dir = upload_dir();
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let mut raw = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut raw);
        let key: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join(&key))?;
        f.write_all(bytes)?;
        Ok(key)
    })();
    r.map_err(|e| {
        eprintln!("[upload] storing failed: {e}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Upload failed. Try again.".into())
    })
}
pub(crate) fn read(key: &str) -> Option<Vec<u8>> { if key_ok(key) { std::fs::read(upload_dir().join(key)).ok() } else { None } }
pub(crate) fn remove(key: &str) { if key_ok(key) { let _ = std::fs::remove_file(upload_dir().join(key)); } }

/// The x-file-name header (decodeURIComponent'd, at most 300 characters).
pub(crate) fn file_name(headers: &HeaderMap, fallback: &str) -> String {
    let raw = headers.get("x-file-name").and_then(|v| v.to_str().ok()).unwrap_or(fallback);
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            match b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(x) => { out.push(x); i += 3; }
                None => return fallback.to_string(),
            }
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8(out).unwrap_or_else(|_| fallback.to_string()).chars().take(300).collect()
}
pub(crate) fn clean_name(raw: &str, ext: &str) -> String { crate::contracts::branding::clean_filename(raw, ext) }
pub(crate) fn upload_err(status: StatusCode, m: &str) -> ApiError { ApiError(status, m.into()) }

/// contentDisposition("inline"): an ASCII fallback name and the UTF-8 one.
pub(crate) fn inline_file(bytes: Vec<u8>, ctype: &str, name: &str, csp: &str) -> Response {
    let ascii: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).collect();
    let utf: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    (
        [
            (header::CONTENT_TYPE, ctype.to_string()),
            (header::CONTENT_DISPOSITION, format!("inline; filename=\"{ascii}\"; filename*=UTF-8''{utf}")),
            (header::CACHE_CONTROL, "private, no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_SECURITY_POLICY, csp.to_string()),
        ],
        bytes,
    ).into_response()
}


#[cfg(test)]
mod tests {
    use super::*;
    fn po(amount: i32, status: &str, min: i64) -> PayoutRow {
        PayoutRow { id: "x".into(), ref_id: "r".into(), amount_cents: amount, currency: "GBP".into(), method: "MANUAL".into(), status: status.into(),
            paid_at: NaiveDateTime::default(), reference: None, error: Some("boom".into()), recorded_by_id: "u".into(), created_at: NaiveDateTime::default() + Duration::minutes(min) }
    }
    #[test]
    fn pay_states() {
        assert_eq!(pay_state(0, &[]).state, "NOTHING");
        assert_eq!(pay_state(1000, &[]).state, "UNPAID");
        let a = po(400, "COMPLETED", 1);
        let s = pay_state(1000, &[&a]);
        assert_eq!((s.state, s.paid, s.due), ("PART", 400, 600));
        let b = po(600, "COMPLETED", 2);
        assert_eq!(pay_state(1000, &[&a, &b]).state, "PAID");
        let f = po(600, "FAILED", 3);
        let s = pay_state(1000, &[&a, &f]);
        assert_eq!((s.state, s.error.as_deref()), ("FAILED", Some("boom")));
        let w = po(600, "PENDING_FUNDING", 4);
        assert_eq!(pay_state(1000, &[&a, &w]).state, "WAITING");
        assert_eq!(bill_balance(1000, &[(300, "COMPLETED".into()), (200, "PROCESSING".into()), (500, "FAILED".into())]), (300, 200, 700));
    }
    #[test]
    fn files() {
        assert_eq!(detect(b"%PDF-1.7 ...").map(|t| t.0), Some("application/pdf"));
        assert_eq!(detect(&[0xFF, 0xD8, 0xFF, 0xE0]).map(|t| t.1), Some("jpg"));
        assert_eq!(detect(b"RIFF\0\0\0\0WEBPVP8 ").map(|t| t.0), Some("image/webp"));
        assert!(detect(b"<svg xmlns=").is_none());
        assert!(!key_ok("../etc/passwd"));
        let mut h = HeaderMap::new();
        h.insert("x-file-name", "Re%C3%A7u%20.pdf".parse().unwrap());
        assert_eq!(file_name(&h, "x"), "Reçu .pdf");
        assert_eq!(iso_day("2026-12-01").ok().unwrap(), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert!(iso_day("2026-1-01").is_err());
    }
}
