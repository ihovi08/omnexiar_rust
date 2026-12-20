//! Paying people with Wise (src/lib/wise-payouts.ts, staff-pay.ts, bank-change.ts, pay-password.ts and the Wise parts
//! of lib/actions/subcontractors.ts, staff-pay.ts and expenses.ts): contractor invoices (Finance → Bills), a closed pay
//! period's lines (Finance → Payroll) and approved expense claims. Bank details are sent to Wise once (a recipient
//! account) and only the recipient id and a masked summary are kept. Every payment asks for the payer's password.
//!
//! Flow: quote (POST /v3/profiles/{p}/quotes) → transfer (POST /v1/transfers, customerTransactionId = our payment id,
//! a UUID, so a retry never pays twice) → fund from the balance (POST /v3/profiles/{p}/transfers/{id}/payments).
//! Wise may refuse funding to API tokens (SCA): the payment then waits as PENDING_FUNDING for an owner to approve it
//! in Wise, and "Check status" or the transfers#state-change webhook moves it on.
use crate::auth::Me;
use crate::finance::{can_see_pay, home_currency, limit, pay_only};
use crate::finance_math::money;
use crate::finance_staff::{dm, dmy, id_ok, pay_state, payers, payouts_of, tell, PayoutRow};
use crate::shared::audit;
use crate::wise_api::{self as api, WiseError};
use crate::{util, ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Duration, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

fn bad(m: impl Into<String>) -> ApiError { ApiError::bad(m) }
fn now() -> NaiveDateTime { util::now() }
fn fmt(cents: i64, cur: &str) -> String { money(cents, cur, true) }
fn fixed(cents: i64, cur: &str) -> String { format!("{:.2} {cur}", cents as f64 / 100.0) }
fn clip(s: &str, n: usize) -> String { s.chars().take(n).collect() }
type Actor<'a> = Option<(&'a str, &'a str)>;

/// A random UUID (v4): the payment row id, sent to Wise as customerTransactionId.
fn uuid() -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

// ───────────── Pure helpers (subcontractors-shared.ts) ─────────────

/// maskTail(): "••1234"; never more than the last 4 characters.
pub fn mask_tail(s: &str) -> String {
    let c: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    if c.len() <= 4 { "••".into() } else { format!("••{}", c[c.len() - 4..].iter().collect::<String>()) }
}
/// nestDetails(): { "address.city": "Pune" } → { address: { city: "Pune" } }. Empty values are left out.
pub fn nest_details(flat: &BTreeMap<String, String>) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in flat {
        if v.is_empty() { continue; }
        let parts: Vec<&str> = k.split('.').collect();
        let mut o = &mut out;
        for p in &parts[..parts.len() - 1] {
            let e = o.entry(p.to_string()).or_insert_with(|| Value::Object(Map::new()));
            if !e.is_object() { *e = Value::Object(Map::new()); }
            o = e.as_object_mut().expect("object");
        }
        o.insert(parts[parts.len() - 1].to_string(), json!(v));
    }
    out
}
/// bankSummary(): the masked text we keep, e.g. "INR · Local bank account · account ••4321".
pub fn bank_summary(currency: &str, details: &BTreeMap<String, String>, title: Option<&str>) -> String {
    const KEYS: [&str; 7] = ["iban", "accountnumber", "clabe", "cardnumber", "bankaccount", "accountno", "account"];
    let entry = details.iter().find(|(k, _)| {
        let last: String = k.rsplit('.').next().unwrap_or("").chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
        KEYS.contains(&last.as_str())
    });
    let val: String = entry.map(|e| e.1.chars().filter(|c| !c.is_whitespace()).collect()).unwrap_or_default();
    let label = match entry { Some((k, _)) if k.to_lowercase().contains("iban") => format!("IBAN {} ", val.chars().take(2).collect::<String>().to_uppercase()), _ => "account ".into() };
    format!("{currency}{}{}", title.map(|t| format!(" · {t}")).unwrap_or_default(), if val.is_empty() { String::new() } else { format!(" · {label}{}", mask_tail(&val)) })
}
/// transferReference(): letters, digits and spaces, at most 10 characters.
pub fn transfer_reference(s: &str) -> String {
    let c: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').collect();
    let t: String = c.trim().chars().take(10).collect();
    if t.is_empty() { "Invoice".into() } else { t }
}
/// paymentStatusFromTransfer(): Wise transfer statuses → our payment status.
pub fn status_from_transfer(s: Option<&str>) -> &'static str {
    match s {
        Some("outgoing_payment_sent") => "COMPLETED",
        Some("processing" | "funds_converted") => "PROCESSING",
        Some("cancelled" | "funds_refunded" | "bounced_back" | "charged_back") => "FAILED",
        _ => "PENDING_FUNDING",
    }
}

/// WISE_PAYOUT_CURRENCIES
pub const PAYOUT_CURRENCIES: [(&str, &str); 55] = [
    ("AED", "UAE dirham"), ("ARS", "Argentine peso"), ("AUD", "Australian dollar"), ("BDT", "Bangladeshi taka"), ("BGN", "Bulgarian lev"),
    ("BRL", "Brazilian real"), ("BWP", "Botswana pula"), ("CAD", "Canadian dollar"), ("CHF", "Swiss franc"), ("CLP", "Chilean peso"),
    ("CNY", "Chinese yuan"), ("COP", "Colombian peso"), ("CRC", "Costa Rican colón"), ("CZK", "Czech koruna"), ("DKK", "Danish krone"),
    ("EGP", "Egyptian pound"), ("EUR", "Euro"), ("FJD", "Fijian dollar"), ("GBP", "British pound"), ("GEL", "Georgian lari"),
    ("GHS", "Ghanaian cedi"), ("HKD", "Hong Kong dollar"), ("HUF", "Hungarian forint"), ("IDR", "Indonesian rupiah"), ("ILS", "Israeli shekel"),
    ("INR", "Indian rupee"), ("JPY", "Japanese yen"), ("KES", "Kenyan shilling"), ("KRW", "South Korean won"), ("LKR", "Sri Lankan rupee"),
    ("MAD", "Moroccan dirham"), ("MXN", "Mexican peso"), ("MYR", "Malaysian ringgit"), ("NGN", "Nigerian naira"), ("NOK", "Norwegian krone"),
    ("NPR", "Nepalese rupee"), ("NZD", "New Zealand dollar"), ("PEN", "Peruvian sol"), ("PHP", "Philippine peso"), ("PKR", "Pakistani rupee"),
    ("PLN", "Polish złoty"), ("RON", "Romanian leu"), ("SEK", "Swedish krona"), ("SGD", "Singapore dollar"), ("THB", "Thai baht"),
    ("TRY", "Turkish lira"), ("TZS", "Tanzanian shilling"), ("UAH", "Ukrainian hryvnia"), ("UGX", "Ugandan shilling"), ("USD", "US dollar"),
    ("UYU", "Uruguayan peso"), ("VND", "Vietnamese dong"), ("XOF", "West African CFA franc"), ("ZAR", "South African rand"), ("ZMW", "Zambian kwacha"),
];

// ───────────── Pay password (lib/pay-password.ts) ─────────────

fn pw_hits() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<i64>>> {
    static H: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<i64>>>> = std::sync::OnceLock::new();
    H.get_or_init(Default::default)
}
/// checkPayPassword(): "Pay with Wise" asks for the payer's password. Five wrong passwords per 15 minutes.
async fn check_pay_password(db: &sqlx::PgPool, uid: &str, password: &str) -> Result<(), ApiError> {
    if password.is_empty() { return Err(bad("Enter your password.")); }
    if password.chars().count() > 200 { return Err(bad("Too big: expected string to have <=200 characters")); }
    let key = format!("bill-pay-pw:{uid}");
    let t = chrono::Utc::now().timestamp();
    {
        let mut m = pw_hits().lock().unwrap_or_else(|e| e.into_inner());
        let v = m.entry(key.clone()).or_default();
        v.retain(|x| t - x < 900);
        if v.len() >= 5 {
            let wait = (v.last().copied().unwrap_or(t) + 900 - t).max(1);
            return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, format!("Too many attempts. Try again in {}.", if wait < 90 { format!("{wait} seconds") } else { format!("{} minutes", (wait + 59) / 60) })));
        }
    }
    let hash: Option<String> = sqlx::query_scalar(r#"select "passwordHash" from "User" where id = $1"#).bind(uid).fetch_optional(db).await?;
    let pw = password.to_string();
    let good = match hash { Some(h) => tokio::task::spawn_blocking(move || bcrypt::verify(pw, &h).unwrap_or(false)).await.unwrap_or(false), None => false };
    let mut m = pw_hits().lock().unwrap_or_else(|e| e.into_inner());
    if !good { m.entry(key).or_default().push(t); return Err(bad("That password isn't right.")); }
    m.remove(&key);
    Ok(())
}

// ───────────── Bank details changes (lib/bank-change.ts) ─────────────

pub const BANK_HOLD_HOURS: i64 = 48;

/// announceBankChange(): notify owners and Finance and the payee; returns the hold to store (a change by the payee
/// themselves holds Wise payments for 48 hours; a change by a payer clears it).
async fn announce_bank_change(db: &sqlx::PgPool, payee_user: Option<&str>, payee_name: &str, me: &Me, summary: &str, payer_href: &str) -> Option<NaiveDateTime> {
    let by_self = payee_user == Some(me.id.as_str());
    let hold = by_self.then(|| now() + Duration::hours(BANK_HOLD_HOURS));
    let to = payers(db, None).await.unwrap_or_default();
    let title = if by_self { format!("{payee_name} changed their bank details") } else { format!("{} changed {payee_name}’s bank details", me.name) };
    let body = if by_self { format!("Now {summary}. Wise payments to them are on hold for {BANK_HOLD_HOURS} hours. Check the change with them by phone; to pay sooner, re-enter the details yourself.") }
        else { format!("Now {summary}.") };
    tell(db, &to, "BANK_DETAILS_CHANGED", title.clone(), body.clone(), payer_href.into(), Some(&me.name), Some(&me.id)).await;
    if by_self {
        let ids: Vec<String> = to.iter().filter(|id| id.as_str() != me.id.as_str()).cloned().collect();
        let warn = "If you weren’t expecting this, don’t pay them until you’ve spoken to them: changed bank details are a common way to steal a payment.".to_string();
        crate::mail_alerts::payers(db, &ids, &title, &title, &[body.clone(), warn], payer_href).await;
    }
    if let Some(uid) = payee_user {
        let who = if by_self { "You".to_string() } else { me.name.clone() };
        crate::mail_alerts::person(db, uid, "Your bank details in Omnexiar were changed", &[
            format!("{who} changed the bank account your payments go to. It is now {summary}."),
            "If this wasn’t you, tell your contact at the company straight away and change your password.".to_string(),
        ], "/settings?view=account").await;
    }
    hold
}
/// bankHoldError(): the error to show when a payment is held, or None.
pub fn bank_hold_error(name: &str, hold: Option<NaiveDateTime>) -> Option<String> {
    let h = hold.filter(|h| *h > now())?;
    let hours = ((h - now()).num_seconds() as f64 / 3600.0).ceil().max(1.0) as i64;
    Some(format!("{name} changed their own bank details recently, so Wise payments to them are on hold for another {hours} hour{}. Check the new account with them by phone; to pay now, re-enter the details yourself.", if hours == 1 { "" } else { "s" }))
}

// ───────────── Bank details → Wise recipient ─────────────

/// bankRequirements(): Wise's bank-details forms for paying into `currency` (re-asked with what's filled in so far).
async fn bank_requirements(db: &sqlx::PgPool, currency: &str, source: &str, filled: Option<(&str, &BTreeMap<String, String>, &str)>) -> Result<Vec<Value>, WiseError> {
    let q = format!("/v1/account-requirements?source={source}&target={currency}&sourceAmount=1000");
    let raw = match filled {
        Some((t, details, legal)) => {
            let mut d = nest_details(details);
            d.insert("legalType".into(), json!(legal));
            api::fetch(db, "POST", &q, Some(json!({ "type": t, "details": d })), &[("Accept-Minor-Version", "1")]).await?
        }
        None => api::fetch(db, "GET", &q, None, &[("Accept-Minor-Version", "1")]).await?,
    };
    let st = |v: &Value| v.as_str().map(String::from);
    Ok(raw.as_array().into_iter().flatten().filter_map(|f| {
        let ty = st(&f["type"])?;
        let fields: Vec<Value> = f["fields"].as_array().into_iter().flatten().flat_map(|x| {
            x["group"].as_array().cloned().unwrap_or_default().into_iter().filter_map(move |g| {
                let key = st(&g["key"])?;
                if key == "accountHolderName" || key == "legalType" { return None; }
                let t = g["type"].as_str().unwrap_or("");
                Some(json!({
                    "key": key, "name": st(&x["name"]).or_else(|| st(&g["name"])).unwrap_or_else(|| key.clone()),
                    "type": if ["select", "radio", "date"].contains(&t) { t } else { "text" },
                    "required": g["required"] == json!(true), "refresh": g["refreshRequirementsOnChange"] == json!(true),
                    "example": g["example"].as_str(), "minLength": g["minLength"].as_i64(), "maxLength": g["maxLength"].as_i64(), "regex": g["validationRegexp"].as_str(),
                    "options": g["valuesAllowed"].as_array().into_iter().flatten().filter_map(|o| { let k = st(&o["key"])?; Some(json!({ "key": k, "name": st(&o["name"]).unwrap_or_else(|| k.clone()) })) }).collect::<Vec<_>>(),
                }))
            })
        }).collect();
        Some(json!({ "type": ty, "title": st(&f["title"]).unwrap_or_else(|| ty.clone()), "fields": fields }))
    }).collect())
}

#[derive(Deserialize)]
pub struct BankIn {
    #[serde(default)] currency: String,
    #[serde(default, rename = "type")] kind: String,
    #[serde(default)] holder: String,
    #[serde(default)] details: BTreeMap<String, String>,
}
/// BankSchema.
fn check_bank(b: &BankIn) -> Result<BTreeMap<String, String>, ApiError> {
    if b.currency.len() != 3 || !b.currency.bytes().all(|c| c.is_ascii_uppercase()) { return Err(bad("Pick a currency")); }
    if !(2..=40).contains(&b.kind.len()) || !b.kind.bytes().all(|c| c.is_ascii_alphabetic() || c == b'_') { return Err(bad("Pick how they’re paid")); }
    let h = b.holder.trim().chars().count();
    if h < 2 { return Err(bad("Enter the account holder’s name")); }
    if h > 140 { return Err(bad("Check the bank details")); }
    check_details(&b.details)
}
fn check_details(d: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, ApiError> {
    if d.len() > 40 { return Err(bad("Too many fields")); }
    let mut out = BTreeMap::new();
    for (k, v) in d {
        let kb = k.as_bytes();
        if kb.is_empty() || kb.len() > 61 || !kb[0].is_ascii_alphabetic() || !kb.iter().all(|c| c.is_ascii_alphanumeric() || b"_.".contains(c)) { return Err(bad("Check the bank details")); }
        let v = v.trim();
        if v.chars().count() > 200 { return Err(bad("Check the bank details")); }
        out.insert(k.clone(), v.to_string());
    }
    Ok(out)
}

/// createWiseRecipient(): returns (recipient id, masked summary).
async fn create_recipient(db: &sqlx::PgPool, b: &BankIn, details: &BTreeMap<String, String>, legal: &str, title: Option<&str>) -> Result<(String, String), ApiError> {
    let profile = api::business_profile_id(db).await.map_err(wise_err)?;
    let mut d = nest_details(details);
    d.insert("legalType".into(), json!(legal));
    let body = json!({ "profile": profile, "accountHolderName": b.holder.trim(), "currency": b.currency, "type": b.kind, "ownedByCustomer": false, "details": d });
    match api::fetch(db, "POST", "/v1/accounts", Some(body), &[("Accept-Minor-Version", "1")]).await {
        Ok(r) => {
            let id = r["id"].as_i64().ok_or_else(|| bad("Wise didn’t return a recipient"))?;
            Ok((id.to_string(), bank_summary(&b.currency, details, title)))
        }
        Err(e) if e.status == 422 || e.status == 400 => Err(bad(format!("Wise didn’t accept these bank details{}", if e.details.is_empty() { ". Check them and try again.".into() } else { format!(": {}", e.details.join("; ")) }))),
        Err(e) => Err(wise_err(e)),
    }
}
fn wise_err(e: WiseError) -> ApiError { bad(if e.net { "Couldn’t reach Wise. Try again.".into() } else { e.message }) }
const NOT_CONNECTED_BANK: &str = "Wise isn’t connected yet, so bank details can’t be saved. Ask an owner to connect Wise.";

/// Who the bank details are for: (payee kind, row id, legal type, user id, name).
struct BankTarget { table: &'static str, id: String, legal: &'static str, user: Option<String>, name: String }

async fn bank_target(db: &sqlx::PgPool, me: &Me, payee: &str, target: &str) -> Result<BankTarget, ApiError> {
    if payee == "subcontractor" {
        let row: Option<(String, String, Option<String>, String)> = if target == "me" {
            sqlx::query_as(r#"select id, kind, "userId", "legalName" from "Subcontractor" where "userId" = $1"#).bind(&me.id).fetch_optional(db).await?
        } else if can_see_pay(me) {
            sqlx::query_as(r#"select id, kind, "userId", "legalName" from "Subcontractor" where id = $1"#).bind(id_ok(target)?).fetch_optional(db).await?
        } else { None };
        let Some((id, kind, user, name)) = row else { return Err(bad(if target == "me" { "You aren’t set up as a contractor" } else { "Only owners and finance can do this" })) };
        return Ok(BankTarget { table: "Subcontractor", id, legal: if kind == "COMPANY" { "BUSINESS" } else { "PRIVATE" }, user, name });
    }
    let uid = if target == "me" { me.id.clone() } else { id_ok(target)? };
    if uid != me.id && !can_see_pay(me) { return Err(bad("Only owners and finance can do this")); }
    let u: Option<(String, String, String)> = sqlx::query_as(r#"select id, name, role from "User" where id = $1"#).bind(&uid).fetch_optional(db).await?;
    let Some((id, name, role)) = u else { return Err(bad("Unknown person")) };
    let sub: Option<String> = sqlx::query_scalar(r#"select id from "Subcontractor" where "userId" = $1"#).bind(&id).fetch_optional(db).await?;
    if role == "CLIENT" || sub.is_some() {
        return Err(bad(if role == "CLIENT" { "Clients aren’t paid through Omnexiar" } else { "Contractors keep their bank details on their invoices page (People → Contractors)" }));
    }
    Ok(BankTarget { table: "PayeeAccount", id: id.clone(), legal: "PRIVATE", user: Some(id), name })
}

#[derive(Deserialize)]
pub struct BankFormIn {
    #[serde(default)] payee: String,
    #[serde(default)] target: String,
    #[serde(default)] currency: String,
    #[serde(default)] filled: Option<FilledIn>,
}
#[derive(Deserialize)]
pub struct FilledIn { #[serde(rename = "type")] kind: String, #[serde(default)] details: BTreeMap<String, String> }

/// POST /api/wise/bank/form: bankFormFor() / staffBankFormFor().
pub async fn bank_form(State(state): State<Shared>, me: Me, Json(b): Json<BankFormIn>) -> ApiResult<Value> {
    let db = &state.db;
    limit(&me, if b.payee == "subcontractor" { "subk-bankform" } else { "staff-bankform" }, 60, 60)?;
    let t = bank_target(db, &me, &b.payee, &b.target).await?;
    if !api::ready(db).await { return Err(bad(NOT_CONNECTED_BANK)); }
    let cur = b.currency.as_str();
    if cur.len() != 3 || !cur.bytes().all(|c| c.is_ascii_uppercase()) { return Err(bad("Invalid input")); }
    let filled = match &b.filled {
        Some(f) => {
            if !(2..=40).contains(&f.kind.len()) || !f.kind.bytes().all(|c| c.is_ascii_alphabetic() || c == b'_') { return Err(bad("Pick how they’re paid")); }
            Some((f.kind.as_str(), check_details(&f.details)?))
        }
        None => None,
    };
    let home = home_currency(db).await?;
    match bank_requirements(db, cur, &home, filled.as_ref().map(|(k, d)| (*k, d, t.legal))).await {
        Ok(forms) if forms.is_empty() => Err(bad(format!("Wise can’t pay into {cur} accounts from this workspace"))),
        Ok(forms) => Ok(Json(json!({ "ok": "", "forms": forms, "currencies": PAYOUT_CURRENCIES.iter().map(|c| [c.0, c.1]).collect::<Vec<_>>() }))),
        Err(e) if [400, 422, 404].contains(&e.status) => Err(bad(format!("Wise can’t pay into {cur} accounts{}", e.details.first().map(|d| format!(": {d}")).unwrap_or_default()))),
        Err(e) => Err(wise_err(e)),
    }
}

#[derive(Deserialize)]
pub struct BankSaveIn {
    #[serde(default)] payee: String,
    #[serde(default)] target: String,
    #[serde(default)] title: Option<String>,
    bank: BankIn,
}

/// POST /api/wise/bank/save: saveBankDetails() / saveStaffBankDetails().
pub async fn bank_save(State(state): State<Shared>, me: Me, Json(b): Json<BankSaveIn>) -> ApiResult<Value> {
    let db = &state.db;
    let sub = b.payee == "subcontractor";
    limit(&me, if sub { "subk-bank" } else { "staff-bank" }, 10, 600)?;
    let t = bank_target(db, &me, &b.payee, &b.target).await?;
    // Self-service changes need 2FA on the account, so a stolen password alone can't redirect payments.
    if t.user.as_deref() == Some(me.id.as_str()) && (b.target == "me" || !sub) {
        let mfa: Option<NaiveDateTime> = sqlx::query_scalar(r#"select "totpEnabledAt" from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
        if mfa.is_none() { return Err(bad("Turn on two-step sign-in (Settings → Sign-in & security) before changing your bank details. It stops someone who learns your password from redirecting your payments.")); }
    }
    if !api::ready(db).await { return Err(bad(NOT_CONNECTED_BANK)); }
    let details = check_bank(&b.bank)?;
    let title = b.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| clip(s, 60));
    let (rid, summary) = create_recipient(db, &b.bank, &details, t.legal, title.as_deref()).await?;
    let (payer_href, action) = if sub { ("/finance?tab=bills", "SUBCONTRACTOR_BANK_SET") } else { ("/finance?tab=pay", "STAFF_BANK_SET") };
    let hold = announce_bank_change(db, t.user.as_deref(), &t.name, &me, &summary, payer_href).await;
    let n = now();
    if sub {
        sqlx::query(r#"update "Subcontractor" set "wiseRecipientId" = $2, "bankSummary" = $3, "bankCurrency" = $4, "bankHoldUntil" = $5, "updatedAt" = $6 where id = $1"#)
            .bind(&t.id).bind(&rid).bind(&summary).bind(&b.bank.currency).bind(hold).bind(n).execute(db).await?;
    } else {
        sqlx::query(r#"insert into "PayeeAccount" (id, "userId", "wiseRecipientId", "bankSummary", "bankCurrency", "bankHoldUntil", "updatedById", "createdAt", "updatedAt")
            values ($1, $2, $3, $4, $5, $6, $7, $8, $8)
            on conflict ("userId") do update set "wiseRecipientId" = excluded."wiseRecipientId", "bankSummary" = excluded."bankSummary", "bankCurrency" = excluded."bankCurrency",
              "bankHoldUntil" = excluded."bankHoldUntil", "updatedById" = excluded."updatedById", "updatedAt" = excluded."updatedAt""#)
            .bind(util::new_id()).bind(&t.id).bind(&rid).bind(&summary).bind(&b.bank.currency).bind(hold).bind(&me.id).bind(n).execute(db).await?;
    }
    let who = if t.user.as_deref() == Some(me.id.as_str()) { if sub { " · by the contractor" } else { " · by themselves" } } else { "" };
    let held = if sub && hold.is_some() { " · Wise payments held 48h" } else { "" };
    audit(db, action, "MONEY", Some((&me.id, &me.name)), Some((&t.id, &t.name)), Some(&format!("{summary} · Wise recipient {rid}{who}{held}"))).await;
    let _ = t.table;
    Ok(Json(json!({ "ok": "Bank details saved in Wise." })))
}

// ───────────── Sending a payout ─────────────

/// Which payment row a send updates, and how it is recorded.
#[derive(Clone)]
enum Pay {
    Bill { invoice_id: String, number: String },
    Payout { kind: String, ref_id: String, label: String },
}
impl Pay {
    fn table(&self) -> &'static str { match self { Pay::Bill { .. } => "SubcontractorPayment", Pay::Payout { .. } => "Payout" } }
    fn target(&self) -> (String, String) {
        match self { Pay::Bill { invoice_id, number } => (invoice_id.clone(), format!("Bill {number}")), Pay::Payout { ref_id, label, .. } => (ref_id.clone(), label.clone()) }
    }
    /// (transfer, recorded, failed) audit actions.
    fn actions(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            Pay::Bill { .. } => ("BILL_WISE_TRANSFER", "BILL_PAYMENT_RECORDED", "BILL_WISE_FAILED"),
            Pay::Payout { kind, .. } if kind == "PAYROLL" => ("PAYROLL_WISE_TRANSFER", "PAYROLL_PAYMENT_RECORDED", "PAYROLL_WISE_FAILED"),
            Pay::Payout { .. } => ("EXPENSE_WISE_TRANSFER", "EXPENSE_PAYMENT_RECORDED", "EXPENSE_WISE_FAILED"),
        }
    }
    fn amount_text(&self, cents: i64, cur: &str) -> String { match self { Pay::Bill { .. } => fixed(cents, cur), _ => fmt(cents, cur) } }
}

pub enum PayResult { Paid, Approve(String), Failed(String) }

struct Send<'a> { id: &'a str, amount: i64, currency: &'a str, recipient: i64, bank_currency: Option<&'a str>, reference: &'a str, home: &'a str }

async fn save(db: &sqlx::PgPool, pay: &Pay, id: &str, sets: &str, binds: Vec<Option<String>>) {
    let sql = format!(r#"update "{}" set {sets}, "updatedAt" = now() where id = $1"#, pay.table());
    let mut q = sqlx::query(&sql).bind(id);
    for b in binds { q = q.bind(b); }
    if let Err(e) = q.execute(db).await { eprintln!("[wise-payouts] couldn't save a payment: {e}"); }
}
async fn transfer_id_of(db: &sqlx::PgPool, pay: &Pay, id: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>(&format!(r#"select "wiseTransferId" from "{}" where id = $1"#, pay.table())).bind(id).fetch_optional(db).await.ok().flatten().flatten()
}
async fn waiting(db: &sqlx::PgPool, pay: &Pay, id: &str, error: Option<String>) {
    match error {
        Some(e) => save(db, pay, id, "status = 'PENDING_FUNDING', error = $2", vec![Some(clip(&e, 300))]).await,
        None => save(db, pay, id, "status = 'PENDING_FUNDING'", vec![]).await,
    }
}

/// sendWithWise(): quote → transfer → fund from our balance. Never fails: a failure is returned (and stored).
async fn send_with_wise(db: &sqlx::PgPool, pay: &Pay, t: Send<'_>, actor: Actor<'_>) -> PayResult {
    // Make sure Wise will tell us when this payout moves on (no-op once it's set up; never blocks the payment).
    crate::wise_matching::ensure_transfer_webhook(db, false).await;
    let (transfer_a, recorded_a, failed_a) = pay.actions();
    let (tid, tlabel) = pay.target();
    let (tid_r, tlabel_r) = (&tid, &tlabel);
    let fail = |message: String| async move {
        save(db, pay, t.id, "status = 'FAILED', error = $2", vec![Some(clip(&message, 300))]).await;
        audit(db, failed_a, "MONEY", actor, Some((tid_r.as_str(), tlabel_r.as_str())), Some(&clip(&message, 200))).await;
        PayResult::Failed(message)
    };
    let sandbox = api::is_sandbox(db).await;
    let r: Result<PayResult, WiseError> = async {
        let profile = api::business_profile_id(db).await?;
        let mut transfer = transfer_id_of(db, pay, t.id).await;
        if transfer.is_none() {
            let target = t.bank_currency.unwrap_or(t.currency).to_string();
            let balances = api::list_balances(db, profile).await.unwrap_or_default();
            let source = if balances.iter().any(|b| b.1 == t.currency) { t.currency.to_string() } else if balances.iter().any(|b| b.1 == t.home) { t.home.to_string() }
                else { balances.first().map(|b| b.1.clone()).unwrap_or_else(|| t.home.to_string()) };
            let amount = if target == t.currency { json!({ "targetAmount": t.amount as f64 / 100.0 }) }
                else if source == t.currency { json!({ "sourceAmount": t.amount as f64 / 100.0 }) }
                else {
                    let rates = api::get(db, &format!("/v1/rates?source={}&target={target}", t.currency)).await?;
                    match rates[0]["rate"].as_f64().filter(|r| *r > 0.0) {
                        Some(rate) => json!({ "targetAmount": ((t.amount as f64 * rate) + 0.5).floor() / 100.0 }),
                        None => return Ok(PayResult::Failed(format!("Wise has no exchange rate from {} to {target}", t.currency))),
                    }
                };
            let mut body = json!({ "sourceCurrency": source, "targetCurrency": target, "targetAccount": t.recipient, "payOut": "BANK_TRANSFER", "preferredPayIn": "BALANCE" });
            for (k, v) in amount.as_object().into_iter().flatten() { body[k] = v.clone(); }
            let quote = api::post(db, &format!("/v3/profiles/{profile}/quotes"), body).await?;
            let Some(qid) = quote["id"].as_str().map(String::from) else { return Ok(PayResult::Failed("Wise didn’t return a quote".into())) };
            save(db, pay, t.id, r#""wiseQuoteId" = $2"#, vec![Some(qid.clone())]).await;
            let tr = api::post(db, "/v1/transfers", json!({ "targetAccount": t.recipient, "quoteUuid": qid, "customerTransactionId": t.id, "details": { "reference": transfer_reference(t.reference) } })).await?;
            let Some(new_id) = tr["id"].as_i64().map(|i| i.to_string()) else { return Ok(PayResult::Failed("Wise didn’t create the transfer".into())) };
            save(db, pay, t.id, r#""wiseTransferId" = $2, "wiseStatus" = $3"#, vec![Some(new_id.clone()), tr["status"].as_str().map(String::from)]).await;
            let conv = if target != t.currency { format!(" to their {target} account") } else { String::new() };
            audit(db, transfer_a, "MONEY", actor, Some((&tid, &tlabel)), Some(&format!("Wise transfer {new_id} · {:.2} {} from {source}{conv}", t.amount as f64 / 100.0, t.currency))).await;
            transfer = Some(new_id);
        }
        let transfer = transfer.unwrap_or_default();
        // Fund it from our balance. Wise may ask for strong customer authentication: then an owner approves it in Wise.
        match api::post(db, &format!("/v3/profiles/{profile}/transfers/{transfer}/payments"), json!({ "type": "BALANCE" })).await {
            Ok(r) if r["status"] == "COMPLETED" => {
                save(db, pay, t.id, r#"status = 'COMPLETED', "paidAt" = now(), "wiseStatus" = 'funded', error = null"#, vec![]).await;
                audit(db, recorded_a, "MONEY", actor, Some((&tid, &tlabel)), Some(&format!("{} · Wise transfer {transfer} funded from balance", pay.amount_text(t.amount, t.currency)))).await;
                settle(db, pay, actor).await;
                return Ok(PayResult::Paid);
            }
            Ok(r) if r["status"] == "REJECTED" => {
                let code = r["errorCode"].as_str();
                let why = if matches!(code, Some("transfer.insufficient_funds" | "balance.payment-option-unavailable")) { "There isn’t enough money in the Wise balance".to_string() }
                    else { format!("Wise refused to fund it{}", code.map(|c| format!(" ({c})")).unwrap_or_default()) };
                waiting(db, pay, t.id, Some(why)).await;
                return Ok(PayResult::Approve(api::transfer_url(sandbox, &transfer)));
            }
            Ok(_) => {}
            Err(e) if e.denied() => {} // SCA or not allowed for this token: the transfer exists; approve it in Wise.
            Err(e) => return Err(e),
        }
        waiting(db, pay, t.id, None).await;
        Ok(PayResult::Approve(api::transfer_url(sandbox, &transfer)))
    }.await;
    match r {
        Ok(PayResult::Failed(m)) => fail(m).await,
        Ok(x) => x,
        Err(e) => {
            let msg = if e.net { "Couldn’t reach Wise. Nothing was paid.".to_string() } else { format!("{}. Nothing was paid.", e.message) };
            // A transfer that exists stays as it is (the owner can approve or cancel it in Wise).
            if let Some(existing) = transfer_id_of(db, pay, t.id).await {
                waiting(db, pay, t.id, Some(msg)).await;
                return PayResult::Approve(api::transfer_url(sandbox, &existing));
            }
            fail(msg).await
        }
    }
}

/// After a payment completed: settleBill() or settlePayout().
async fn settle(db: &sqlx::PgPool, pay: &Pay, actor: Actor<'_>) {
    match pay {
        Pay::Bill { invoice_id, .. } => settle_bill(db, invoice_id, actor).await,
        Pay::Payout { kind, ref_id, .. } => settle_payout(db, kind, ref_id, actor).await,
    }
}

/// settleBill(): the invoice is PAID once completed payments cover it; tells the contractor.
async fn settle_bill(db: &sqlx::PgPool, invoice_id: &str, actor: Actor<'_>) {
    let r: Result<(), sqlx::Error> = async {
        let inv: Option<(String, String, i32, String, Option<String>)> = sqlx::query_as(r#"select i.number, i.status, i."totalCents", i.currency, s."userId" from "SubcontractorInvoice" i
            join "Subcontractor" s on s.id = i."subcontractorId" where i.id = $1"#).bind(invoice_id).fetch_optional(db).await?;
        let Some((number, status, total, cur, user)) = inv else { return Ok(()) };
        if status != "APPROVED" { return Ok(()); }
        let (paid, last): (Option<i64>, Option<NaiveDateTime>) = sqlx::query_as(r#"select sum("amountCents")::bigint, max("paidAt") from "SubcontractorPayment" where "invoiceId" = $1 and status = 'COMPLETED'"#)
            .bind(invoice_id).fetch_one(db).await?;
        if total as i64 - paid.unwrap_or(0) > 0 { return Ok(()); }
        let n = sqlx::query(r#"update "SubcontractorInvoice" set status = 'PAID', "paidAt" = $2, "updatedAt" = $3 where id = $1 and status = 'APPROVED'"#)
            .bind(invoice_id).bind(last.unwrap_or_else(now)).bind(now()).execute(db).await?.rows_affected();
        if n != 1 { return Ok(()); }
        let t = fixed(total as i64, &cur);
        audit(db, "BILL_PAID", "MONEY", actor, Some((invoice_id, &format!("Bill {number}"))), Some(&format!("{t} paid in full"))).await;
        if let Some(u) = user { tell(db, &[u], "SUBK_INVOICE_PAID", format!("Invoice {number} is paid"), t, format!("/my-invoices?inv={invoice_id}"), None, None).await; }
        Ok(())
    }.await;
    if let Err(e) = r { eprintln!("[wise-payouts] settle bill failed: {e}"); }
}

/// payoutTarget(): (user, name, amount, currency, label, reference, period text) of a payroll line or a claim.
struct Target { user: String, name: String, amount: i64, currency: Option<String>, label: String, reference: String, period: Option<String> }
async fn payout_target(db: &sqlx::PgPool, kind: &str, ref_id: &str) -> Result<Option<Target>, sqlx::Error> {
    if kind == "PAYROLL" {
        let l: Option<(String, String, i32, Option<String>, NaiveDateTime, Option<NaiveDateTime>)> = sqlx::query_as(r#"select l."userId", l.name, l."amountCents", l.currency, p.start, p."closedAt"
            from "PayPeriodLine" l join "PayPeriod" p on p.id = l."periodId" where l.id = $1"#).bind(ref_id).fetch_optional(db).await?;
        let Some((user, name, amount, currency, start, _closed)) = l else { return Ok(None) };
        let p = crate::finance_payroll::period_of(chrono::Local.from_utc_datetime(&start).date_naive());
        let day = |d: chrono::NaiveDate| d.and_hms_opt(0, 0, 0).expect("midnight");
        let range = format!("{} – {}", dm(day(p.start)), dmy(day(p.last())));
        return Ok(Some(Target { label: format!("Pay {range} · {name}"), reference: format!("Pay {}", p.start.format("%y%m%d")), period: Some(range), user, name, amount: amount as i64, currency }));
    }
    let c: Option<(String, String, i32, String)> = sqlx::query_as(r#"select "userId", title, "amountCents", currency from "ExpenseClaim" where id = $1"#).bind(ref_id).fetch_optional(db).await?;
    Ok(c.map(|(user, title, amount, currency)| {
        let tail: String = ref_id.chars().rev().take(2).collect::<Vec<_>>().into_iter().rev().collect();
        Target { label: format!("Expense: {}", clip(&title, 60)), reference: clip(&format!("Expense {tail}"), 10), period: None, user, name: title, amount: amount as i64, currency: Some(currency) }
    }))
}

/// settlePayout(): when completed payouts cover the amount, the claim becomes PAID (or the line is paid in full) and the
/// person is told. Only the transition notifies.
async fn settle_payout(db: &sqlx::PgPool, kind: &str, ref_id: &str, actor: Actor<'_>) {
    let r: Result<(), ApiError> = async {
        let Some(t) = payout_target(db, kind, ref_id).await? else { return Ok(()) };
        let all = payouts_of(db, kind, &[ref_id.to_string()]).await?;
        let st = pay_state(t.amount, &all.iter().collect::<Vec<_>>());
        if st.due > 0 { return Ok(()); }
        let last = all.iter().filter(|p| p.status == "COMPLETED").max_by_key(|p| p.paid_at);
        let cur = t.currency.clone().or_else(|| last.map(|p| p.currency.clone())).unwrap_or_else(|| "GBP".into());
        if kind == "EXPENSE" {
            let n = sqlx::query(r#"update "ExpenseClaim" set status = 'PAID', "paidAt" = $2, "updatedAt" = $3 where id = $1 and status = 'APPROVED'"#)
                .bind(ref_id).bind(last.map(|p| p.paid_at).unwrap_or_else(now)).bind(now()).execute(db).await?.rows_affected();
            if n != 1 { return Ok(()); }
        } else if st.paid - last.map(|p| p.amount_cents as i64).unwrap_or(0) >= t.amount {
            return Ok(()); // was already paid in full before this payout
        }
        let action = if kind == "EXPENSE" { "EXPENSE_PAID" } else { "PAYROLL_PAID" };
        audit(db, action, "MONEY", actor, Some((ref_id, &t.label)), Some(&format!("{} paid in full", fmt(t.amount, &cur)))).await;
        let (title, href, ty) = if kind == "EXPENSE" { (format!("Your expense “{}” is paid", t.name), format!("/expenses?claim={ref_id}"), "EXPENSE_PAID") }
            else { (format!("Your pay for {} is paid", t.period.clone().unwrap_or_else(|| "the pay period".into())), "/settings?view=account#pay".to_string(), "PAY_PAID") };
        tell(db, &[t.user.clone()], ty, title.clone(), fmt(t.amount, &cur), href.clone(), None, None).await;
        crate::mail_alerts::person(db, &t.user, &title, &[format!("{} has been paid to you.", fmt(t.amount, &cur))], &href).await;
        Ok(())
    }.await;
    if let Err(e) = r { eprintln!("[wise-payouts] settle payout failed: {}", e.1); }
}

/// applyTransferStatus() / applyPayoutTransferStatus(): a Wise transfer status moves the payment (and the bill, claim
/// or line) on. Returns the payment's status.
async fn apply_status(db: &sqlx::PgPool, pay: &Pay, id: &str, status: Option<&str>, actor: Actor<'_>) -> Result<String, sqlx::Error> {
    let row: Option<(String, String, i32, String, Option<String>)> = sqlx::query_as(&format!(r#"select method, status, "amountCents", currency, "wiseTransferId" from "{}" where id = $1"#, pay.table()))
        .bind(id).fetch_optional(db).await?;
    let Some((method, current, amount, cur, transfer)) = row else { return Ok(String::new()) };
    if method != "WISE" || current == "COMPLETED" || current == "FAILED" { return Ok(current); }
    let next = status_from_transfer(status);
    let extra = if next == "COMPLETED" { r#", "paidAt" = now(), error = null"# } else { "" };
    sqlx::query(&format!(r#"update "{}" set "wiseStatus" = $2, status = $3, "updatedAt" = now(){extra} where id = $1"#, pay.table())).bind(id).bind(status).bind(next).execute(db).await?;
    let (_, recorded_a, failed_a) = pay.actions();
    let (tid, tlabel) = pay.target();
    let tr = transfer.unwrap_or_default();
    if next == "COMPLETED" {
        audit(db, recorded_a, "MONEY", actor, Some((&tid, &tlabel)), Some(&format!("{} · Wise transfer {tr} sent", pay.amount_text(amount as i64, &cur)))).await;
        settle(db, pay, actor).await;
    }
    if next == "FAILED" { audit(db, failed_a, "MONEY", actor, Some((&tid, &tlabel)), Some(&format!("Wise transfer {tr} {}", status.unwrap_or("null")))).await; }
    Ok(next.to_string())
}

/// The Pay for a stored bill payment or payout.
async fn pay_of(db: &sqlx::PgPool, table: &str, id: &str) -> Result<Option<Pay>, sqlx::Error> {
    if table == "SubcontractorPayment" {
        let r: Option<(String, String)> = sqlx::query_as(r#"select i.id, i.number from "SubcontractorPayment" p join "SubcontractorInvoice" i on i.id = p."invoiceId" where p.id = $1"#)
            .bind(id).fetch_optional(db).await?;
        return Ok(r.map(|(invoice_id, number)| Pay::Bill { invoice_id, number }));
    }
    let r: Option<(String, String)> = sqlx::query_as(r#"select kind, "refId" from "Payout" where id = $1"#).bind(id).fetch_optional(db).await?;
    let Some((kind, ref_id)) = r else { return Ok(None) };
    let label = payout_target(db, &kind, &ref_id).await?.map(|t| t.label).unwrap_or_else(|| kind.clone());
    Ok(Some(Pay::Payout { kind, ref_id, label }))
}

/// transfers#state-change webhook (v2 payload: data.resource.id, data.current_state). True when it was ours.
pub async fn handle_transfer_event(db: &sqlx::PgPool, body: &Value) -> Result<bool, sqlx::Error> {
    let d = &body["data"];
    let id = match &d["resource"]["id"] { Value::Number(n) => n.to_string(), Value::String(s) => s.clone(), _ => return Ok(false) };
    let Some(state) = d["current_state"].as_str() else { return Ok(false) };
    for table in ["SubcontractorPayment", "Payout"] {
        let p: Option<String> = sqlx::query_scalar(&format!(r#"select id from "{table}" where "wiseTransferId" = $1 and method = 'WISE' order by "createdAt" desc limit 1"#)).bind(&id).fetch_optional(db).await?;
        if let Some(pid) = p {
            if let Some(pay) = pay_of(db, table, &pid).await? { apply_status(db, &pay, &pid, Some(state), None).await?; }
            return Ok(true);
        }
    }
    Ok(false)
}

// ───────────── Endpoints ─────────────

#[derive(Deserialize)]
pub struct PasswordIn { #[serde(default)] password: String }
#[derive(Deserialize)]
pub struct PeriodPayIn { #[serde(default)] period: String, #[serde(default)] password: String }

fn result_json(r: PayResult, paid: String) -> ApiResult<Value> {
    match r {
        PayResult::Paid => Ok(Json(json!({ "ok": paid }))),
        PayResult::Approve(url) => Ok(Json(json!({ "ok": "The transfer is created. Approve it in Wise to send the money, then check its status here.", "approveUrl": url }))),
        PayResult::Failed(m) => Err(bad(m)),
    }
}
async fn ready_or(db: &sqlx::PgPool) -> Result<(), ApiError> { if api::ready(db).await { Ok(()) } else { Err(bad("Wise isn’t connected")) } }

/// POST /api/bills/{id}/wise: payBillWithWiseAction().
pub async fn pay_bill(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<PasswordIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "bill-wise", 10, 600)?;
    let db = &state.db;
    check_pay_password(db, &me.id, &b.password).await?;
    ready_or(db).await?;
    type R = (String, String, String, i32, String, Option<String>, Option<String>, Option<NaiveDateTime>, String);
    let inv: Option<R> = sqlx::query_as(r#"select i.id, i.number, i.status, i."totalCents", i.currency, s."wiseRecipientId", s."bankCurrency", s."bankHoldUntil", s."legalName"
        from "SubcontractorInvoice" i join "Subcontractor" s on s.id = i."subcontractorId" where i.id = $1 and i.status <> 'DRAFT'"#).bind(id_ok(&id)?).fetch_optional(db).await?;
    let Some((inv_id, number, status, total, cur, recipient, bank_cur, hold, legal)) = inv else { return Err(bad("Invoice not found")) };
    if status != "APPROVED" { return Err(bad(if status == "PAID" { "Already paid" } else { "Approve the invoice before paying it" })); }
    let Some(recipient) = recipient else { return Err(bad("Add the contractor’s bank details first")) };
    if let Some(h) = bank_hold_error(&legal, hold) { return Err(bad(h)); }
    let pays: Vec<(i32, String, String)> = sqlx::query_as(r#"select "amountCents", status, method from "SubcontractorPayment" where "invoiceId" = $1"#).bind(&inv_id).fetch_all(db).await?;
    if pays.iter().any(|p| p.2 == "WISE" && (p.1 == "PENDING_FUNDING" || p.1 == "PROCESSING")) { return Err(bad("A Wise payment for this invoice is already on its way. Check its status.")); }
    let paid: i64 = pays.iter().filter(|p| p.1 == "COMPLETED").map(|p| p.0 as i64).sum();
    let due = (total as i64 - paid).max(0);
    if due <= 0 { return Err(bad("Nothing is due on this invoice")); }
    let pid = uuid();
    sqlx::query(r#"insert into "SubcontractorPayment" (id, "invoiceId", "amountCents", currency, "paidAt", method, status, "recordedById", "createdAt", "updatedAt")
        values ($1, $2, $3, $4, $5, 'WISE', 'PROCESSING', $6, $5, $5)"#).bind(&pid).bind(&inv_id).bind(due as i32).bind(&cur).bind(now()).bind(&me.id).execute(db).await?;
    let home = home_currency(db).await?;
    let pay = Pay::Bill { invoice_id: inv_id, number: number.clone() };
    let Ok(rid) = recipient.parse::<i64>() else { return Err(bad("Add the contractor’s bank details first")) };
    let r = send_with_wise(db, &pay, Send { id: &pid, amount: due, currency: &cur, recipient: rid, bank_currency: bank_cur.as_deref(), reference: &number, home: &home }, Some((&me.id, &me.name))).await;
    result_json(r, format!("{number} is paid with Wise."))
}

fn check_text(st: &str, staff: bool, bill: bool) -> String {
    match st {
        "COMPLETED" => if bill { "Wise sent the money. The invoice is updated." } else { "Wise sent the money." },
        "FAILED" => "Wise cancelled or returned this transfer.",
        "PROCESSING" => "Wise is sending the money.",
        _ => { let _ = staff; "Still waiting for approval in Wise." }
    }.to_string()
}

async fn refresh(db: &sqlx::PgPool, me: &Me, table: &str, id: &str) -> ApiResult<Value> {
    pay_only(me)?;
    limit(me, "bill-wise-refresh", 20, 60)?;
    let row: Option<(String, Option<String>)> = sqlx::query_as(&format!(r#"select method, "wiseTransferId" from "{table}" where id = $1"#)).bind(id_ok(id)?).fetch_optional(db).await?;
    let Some((method, transfer)) = row.filter(|r| r.0 == "WISE") else { return Err(bad("Unknown payment")) };
    let _ = method;
    let st = match transfer {
        Some(tr) => {
            let t = api::get(db, &format!("/v1/transfers/{}", tr.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>())).await.map_err(wise_err)?;
            let Some(pay) = pay_of(db, table, id).await? else { return Err(bad("Unknown payment")) };
            apply_status(db, &pay, id, t["status"].as_str(), Some((&me.id, &me.name))).await?
        }
        None => String::new(),
    };
    Ok(Json(json!({ "ok": check_text(&st, table == "Payout", table == "SubcontractorPayment") })))
}
/// POST /api/bill-payments/{id}/refresh: refreshBillPayment().
pub async fn refresh_bill_payment(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> { refresh(&state.db, &me, "SubcontractorPayment", &id).await }
/// POST /api/payouts/{id}/refresh: refreshStaffPayout().
pub async fn refresh_payout(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> { refresh(&state.db, &me, "Payout", &id).await }

/// payeeRecipient(): staff bank details, or a contractor's. (recipient id, bank currency, hold)
async fn payee_recipient(db: &sqlx::PgPool, user: &str) -> Result<Option<(String, Option<String>, Option<NaiveDateTime>)>, sqlx::Error> {
    let a: Option<(String, Option<String>, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "wiseRecipientId", "bankCurrency", "bankHoldUntil" from "PayeeAccount" where "userId" = $1"#).bind(user).fetch_optional(db).await?;
    if a.as_ref().is_some_and(|a| !a.0.is_empty()) { return Ok(a); }
    let s: Option<(Option<String>, Option<String>, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "wiseRecipientId", "bankCurrency", "bankHoldUntil" from "Subcontractor" where "userId" = $1"#).bind(user).fetch_optional(db).await?;
    Ok(s.and_then(|s| s.0.map(|r| (r, s.1, s.2))))
}

/// payPayoutWithWise(): the payout row exists (WISE, PROCESSING, a UUID id).
async fn pay_payout(db: &sqlx::PgPool, pid: &str, kind: &str, ref_id: &str, user: &str, amount: i64, cur: &str, me: &Me) -> Result<PayResult, ApiError> {
    let t = payout_target(db, kind, ref_id).await?.ok_or_else(|| bad("Unknown payment"))?;
    let pay = Pay::Payout { kind: kind.into(), ref_id: ref_id.into(), label: t.label.clone() };
    let fail_row = |e: &'static str| sqlx::query(r#"update "Payout" set status = 'FAILED', error = $2, "updatedAt" = now() where id = $1"#).bind(pid).bind(e);
    let Some((rid, bank_cur, hold)) = payee_recipient(db, user).await? else {
        fail_row("No bank details").execute(db).await?;
        return Ok(PayResult::Failed("Add their bank details first".into()));
    };
    if let Some(h) = bank_hold_error("This person", hold) {
        fail_row("Bank details on hold").execute(db).await?;
        return Ok(PayResult::Failed(h));
    }
    let Ok(rid) = rid.parse::<i64>() else { return Ok(PayResult::Failed("Add their bank details first".into())) };
    let home = home_currency(db).await?;
    Ok(send_with_wise(db, &pay, Send { id: pid, amount, currency: cur, recipient: rid, bank_currency: bank_cur.as_deref(), reference: &t.reference, home: &home }, Some((&me.id, &me.name))).await)
}
async fn new_payout(db: &sqlx::PgPool, kind: &str, ref_id: &str, user: &str, amount: i64, cur: &str, me: &Me) -> Result<String, sqlx::Error> {
    let id = uuid();
    sqlx::query(r#"insert into "Payout" (id, kind, "refId", "userId", "amountCents", currency, method, status, "paidAt", "recordedById", "createdAt", "updatedAt")
        values ($1, $2, $3, $4, $5, $6, 'WISE', 'PROCESSING', $7, $8, $7, $7)"#).bind(&id).bind(kind).bind(ref_id).bind(user).bind(amount as i32).bind(cur).bind(now()).bind(&me.id).execute(db).await?;
    Ok(id)
}

/// POST /api/expenses/{id}/wise: payExpenseWithWise().
pub async fn pay_expense(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<PasswordIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "bill-wise", 10, 600)?;
    let db = &state.db;
    check_pay_password(db, &me.id, &b.password).await?;
    ready_or(db).await?;
    let c: Option<(String, String, i32, String, String)> = sqlx::query_as(r#"select id, "userId", "amountCents", currency, status from "ExpenseClaim" where id = $1 and status <> 'DRAFT'"#)
        .bind(id_ok(&id)?).fetch_optional(db).await?;
    let Some((cid, user, amount, cur, status)) = c else { return Err(bad("Claim not found")) };
    if user == me.id && !payers(db, Some(&me.id)).await?.is_empty() { return Err(bad("Someone else approves and pays your own claims")); }
    if status != "APPROVED" { return Err(bad(if status == "PAID" { "Already paid" } else { "Approve the claim before paying it" })); }
    let pos = payouts_of(db, "EXPENSE", std::slice::from_ref(&cid)).await?;
    if payee_recipient(db, &user).await?.is_none() { return Err(bad("Add their bank details first")); }
    if pos.iter().any(|p| p.method == "WISE" && (p.status == "PENDING_FUNDING" || p.status == "PROCESSING")) { return Err(bad("A Wise payment for this claim is already on its way. Check its status.")); }
    let st = pay_state(amount as i64, &pos.iter().collect::<Vec<_>>());
    if st.due <= 0 { return Err(bad("Nothing is due on this claim")); }
    let pid = new_payout(db, "EXPENSE", &cid, &user, st.due, &cur, &me).await?;
    let r = pay_payout(db, &pid, "EXPENSE", &cid, &user, st.due, &cur, &me).await?;
    result_json(r, "The claim is paid with Wise.".into())
}

/// payPayrollLine(): one line, or skipped. (name, state, message, url)
async fn pay_line(db: &sqlx::PgPool, line_id: &str, me: &Me) -> Result<(String, &'static str, String, Option<String>), ApiError> {
    let l: Option<(String, String, String, i32, Option<String>, Option<NaiveDateTime>)> = sqlx::query_as(r#"select l.id, l."userId", l.name, l."amountCents", l.currency, p."closedAt"
        from "PayPeriodLine" l join "PayPeriod" p on p.id = l."periodId" where l.id = $1"#).bind(line_id).fetch_optional(db).await?;
    let Some((lid, user, name, amount, cur, closed)) = l else { return Err(bad("Pay line not found")) };
    if closed.is_none() { return Err(bad("Close the pay period before paying it")); }
    let cur = match cur { Some(c) => c, None => home_currency(db).await? };
    let pos: Vec<PayoutRow> = payouts_of(db, "PAYROLL", std::slice::from_ref(&lid)).await?;
    let st = pay_state(amount as i64, &pos.iter().collect::<Vec<_>>());
    if st.state == "PAID" || st.state == "NOTHING" { return Ok((name, "skipped", "Nothing due".into(), None)); }
    if pos.iter().any(|p| p.method == "WISE" && (p.status == "PENDING_FUNDING" || p.status == "PROCESSING")) { return Ok((name, "skipped", "A Wise payment is already on its way. Check its status.".into(), None)); }
    let acct: Option<String> = sqlx::query_scalar(r#"select id from "PayeeAccount" where "userId" = $1"#).bind(&user).fetch_optional(db).await?;
    if acct.is_none() { return Ok((name, "skipped", "No bank details".into(), None)); }
    let pid = new_payout(db, "PAYROLL", &lid, &user, st.due, &cur, me).await?;
    Ok(match pay_payout(db, &pid, "PAYROLL", &lid, &user, st.due, &cur, me).await? {
        PayResult::Failed(m) => (name, "failed", m, None),
        PayResult::Paid => (name, "paid", format!("{} paid with Wise", fmt(st.due, &cur)), None),
        PayResult::Approve(u) => (name, "approve", "Approve the transfer in Wise".into(), Some(u)),
    })
}

/// POST /api/payroll/lines/{id}/wise: payPayrollLineWithWise().
pub async fn pay_payroll_line(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<PasswordIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "bill-wise", 10, 600)?;
    let db = &state.db;
    check_pay_password(db, &me.id, &b.password).await?;
    ready_or(db).await?;
    let (name, st, message, url) = pay_line(db, &id_ok(&id)?, &me).await?;
    match st {
        "failed" | "skipped" => Err(bad(if message == "No bank details" { format!("Add {name}’s bank details first") } else { message })),
        "paid" => Ok(Json(json!({ "ok": format!("{name} is paid with Wise.") }))),
        _ => Ok(Json(json!({ "ok": "The transfer is created. Approve it in Wise to send the money, then check its status here.", "approveUrl": url }))),
    }
}

/// POST /api/payroll/wise: payPeriodWithWise() — one password, one transfer per unpaid line with bank details.
pub async fn pay_period(State(state): State<Shared>, me: Me, Json(b): Json<PeriodPayIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "bill-wise", 10, 600)?;
    let db = &state.db;
    check_pay_password(db, &me.id, &b.password).await?;
    ready_or(db).await?;
    let day = crate::finance_staff::iso_day(&b.period)?;
    let p = crate::finance_payroll::period_of(day);
    let period: Option<(String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select id, "closedAt" from "PayPeriod" where start = $1"#).bind(crate::shared::local_midnight(p.start)).fetch_optional(db).await?;
    let Some((pid, Some(_))) = period else { return Err(bad("Close the pay period before paying it")) };
    let lines: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "PayPeriodLine" where "periodId" = $1 and "amountCents" > 0 order by name asc"#).bind(&pid).fetch_all(db).await?;
    let mut results = vec![];
    for (lid, lname) in lines {
        results.push(match pay_line(db, &lid, &me).await { Ok(r) => r, Err(e) => (lname, "failed", if e.1.chars().count() < 200 { e.1 } else { "Something went wrong".into() }, None) });
    }
    let n = |s: &str| results.iter().filter(|r| r.1 == s).count();
    if !results.iter().any(|r| r.1 != "skipped" || r.2 == "No bank details") { return Err(bad("Everyone in this pay period is paid or on their way.")); }
    let parts: Vec<String> = [(n("paid"), "paid"), (n("approve"), "waiting for approval in Wise"), (n("failed"), "failed"), (n("skipped"), "skipped")]
        .into_iter().filter(|x| x.0 > 0).map(|(c, w)| format!("{c} {w}")).collect();
    let approve = results.iter().find_map(|r| r.3.clone());
    Ok(Json(json!({
        "ok": if parts.is_empty() { "Nothing to pay.".to_string() } else { parts.join(" · ") },
        "results": results.iter().map(|r| json!({ "name": r.0, "state": r.1, "message": r.2, "url": r.3 })).collect::<Vec<_>>(),
        "approveUrl": approve,
    })))
}

// ───────────── Page data for the payment buttons ─────────────

/// { id, url } of the Wise payment still on its way in `table` (SubcontractorPayment by invoice, Payout by kind + ref).
async fn pending_of(db: &sqlx::PgPool, sql: &str, binds: &[&str]) -> Result<Value, sqlx::Error> {
    let mut q = sqlx::query_as::<_, (String, Option<String>)>(sql);
    for b in binds { q = q.bind(*b); }
    let Some((id, transfer)) = q.fetch_optional(db).await? else { return Ok(Value::Null) };
    let url = match transfer { Some(t) => Some(api::transfer_url(api::is_sandbox(db).await, &t)), None => None };
    Ok(json!({ "id": id, "url": url }))
}
const PENDING: &str = "method = 'WISE' and status in ('PENDING_FUNDING', 'PROCESSING') order by \"createdAt\" desc limit 1";
async fn payout_pending(db: &sqlx::PgPool, kind: &str, ref_id: &str) -> Result<Value, sqlx::Error> {
    pending_of(db, &format!(r#"select id, "wiseTransferId" from "Payout" where kind = $1 and "refId" = $2 and {PENDING}"#), &[kind, ref_id]).await
}
fn convert_note(bank_cur: Option<&str>, cur: &str) -> Option<String> {
    bank_cur.filter(|b| *b != cur).map(|b| format!("Their account is in {b}: Wise converts the {cur} amount when you pay."))
}

/// Finance → Bills panel: `wise` = { canWise, wiseHint, pending } (BillsTab Panel). Drops the "not set up" note once Wise is on.
pub async fn with_bill(db: &sqlx::PgPool, mut panel: Value) -> Result<Value, sqlx::Error> {
    let Some(id) = panel["id"].as_str().map(String::from) else { return Ok(panel) };
    let ready = api::ready(db).await;
    let sub: Option<(String, Option<String>, Option<String>, String)> = sqlx::query_as(r#"select s.name, s."wiseRecipientId", s."bankCurrency", i.currency from "SubcontractorInvoice" i
        join "Subcontractor" s on s.id = i."subcontractorId" where i.id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((name, rid, bank_cur, cur)) = sub else { return Ok(panel) };
    let can = ready && rid.is_some();
    let hint = if !ready { None } else if rid.is_none() { Some(format!("Add {name}’s bank details in People → Contractors to pay with Wise.")) }
        else { convert_note(bank_cur.as_deref(), &cur) };
    let pending = pending_of(db, &format!(r#"select id, "wiseTransferId" from "SubcontractorPayment" where "invoiceId" = $1 and {PENDING}"#), &[&id]).await?;
    if ready { panel["wiseNote"] = Value::Null; }
    panel["wise"] = json!({ "canWise": can, "wiseHint": hint, "pending": pending });
    Ok(panel)
}

/// Finance → Expenses panel: `wise` = { canWise, wiseHint, pending } (ExpensesTab).
pub async fn with_claim(db: &sqlx::PgPool, mut panel: Value) -> Result<Value, sqlx::Error> {
    let Some(id) = panel["id"].as_str().map(String::from) else { return Ok(panel) };
    let ready = api::ready(db).await;
    let c: Option<(String, String, String)> = sqlx::query_as(r#"select c."userId", c.currency, u.name from "ExpenseClaim" c join "User" u on u.id = c."userId" where c.id = $1"#)
        .bind(&id).fetch_optional(db).await?;
    let Some((user, cur, who)) = c else { return Ok(panel) };
    let bank = payee_recipient(db, &user).await?;
    let can = ready && bank.is_some();
    let first = who.split(' ').next().unwrap_or(&who).to_string();
    let hint = if !ready { None } else { match &bank {
        None => Some(format!("{first} hasn’t added bank details yet. They add them in Settings → Account → Pay, or you can in People.")),
        Some(b) => convert_note(b.1.as_deref(), &cur),
    } };
    if ready { panel["wiseNote"] = Value::Null; }
    panel["wise"] = json!({ "canWise": can, "wiseHint": hint, "pending": payout_pending(db, "EXPENSE", &id).await? });
    Ok(panel)
}

/// Finance → Payroll → Payments rows: `wise` = { canWise, hasBank, pending } (PayrollPayments), plus `wiseReady` on the block.
pub async fn with_lines(db: &sqlx::PgPool, mut v: Value) -> Result<Value, sqlx::Error> {
    if v.is_null() { return Ok(v); }
    let ready = api::ready(db).await;
    v["wiseReady"] = json!(ready);
    if let Some(rows) = v["rows"].as_array_mut() {
        for r in rows.iter_mut() {
            let (Some(line), Some(user)) = (r["lineId"].as_str().map(String::from), r["userId"].as_str().map(String::from)) else { continue };
            let has: Option<String> = sqlx::query_scalar(r#"select id from "PayeeAccount" where "userId" = $1"#).bind(&user).fetch_optional(db).await?;
            let pending = payout_pending(db, "PAYROLL", &line).await?;
            r["wise"] = json!({ "canWise": ready, "hasBank": has.is_some(), "pending": pending });
        }
    }
    // "Pay everyone with Wise": lines with bank details, something due and nothing on its way.
    let mut by_cur: Vec<(String, i64)> = vec![];
    let mut count = 0;
    for r in v["rows"].as_array().cloned().unwrap_or_default() {
        let due = r["dueAmount"].as_str().and_then(|x| x.parse::<f64>().ok()).map(|x| (x * 100.0).round() as i64).unwrap_or(0);
        if !(r["wise"]["hasBank"] == json!(true) && due > 0 && r["wise"]["pending"].is_null()) { continue; }
        count += 1;
        let cur = r["currency"].as_str().unwrap_or("GBP").to_string();
        match by_cur.iter_mut().find(|x| x.0 == cur) { Some(x) => x.1 += due, None => by_cur.push((cur, due)) }
    }
    let total = if by_cur.is_empty() { crate::finance_math::money(0, &crate::finance::home_currency(db).await.unwrap_or_else(|_| "GBP".into()), false) }
        else { by_cur.iter().map(|(c, n)| crate::finance_math::money(*n, c, true)).collect::<Vec<_>>().join(" + ") };
    v["payEveryone"] = json!({ "count": count, "totalText": total });
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers() {
        let mut d = BTreeMap::new();
        d.insert("address.city".to_string(), "Pune".to_string());
        d.insert("address.country".to_string(), "IN".to_string());
        d.insert("accountNumber".to_string(), "1234 5678 4321".to_string());
        d.insert("empty".to_string(), String::new());
        let n = nest_details(&d);
        assert_eq!(n["address"]["city"], "Pune");
        assert!(n.get("empty").is_none());
        assert_eq!(bank_summary("INR", &d, Some("Local bank account")), "INR · Local bank account · account ••4321");
        let mut iban = BTreeMap::new();
        iban.insert("iban".to_string(), "de89 3704 0044 0532 0130 00".to_string());
        assert_eq!(bank_summary("EUR", &iban, None), "EUR · IBAN DE ••3000");
        assert_eq!(bank_summary("USD", &BTreeMap::new(), None), "USD");
        assert_eq!(mask_tail("123"), "••");
        assert_eq!(transfer_reference("INV-2026-014"), "INV2026014");
        assert_eq!(transfer_reference("Pay 261117"), "Pay 261117");
        assert_eq!(transfer_reference("--"), "Invoice");
        assert_eq!(status_from_transfer(Some("outgoing_payment_sent")), "COMPLETED");
        assert_eq!(status_from_transfer(Some("funds_converted")), "PROCESSING");
        assert_eq!(status_from_transfer(Some("bounced_back")), "FAILED");
        assert_eq!(status_from_transfer(Some("incoming_payment_waiting")), "PENDING_FUNDING");
        assert_eq!(status_from_transfer(None), "PENDING_FUNDING");
        let u = uuid();
        assert_eq!((u.len(), &u[14..15]), (36, "4"));
        assert!(bank_hold_error("Sam", None).is_none());
        assert!(bank_hold_error("Sam", Some(now() + Duration::minutes(30))).unwrap().contains("another 1 hour."));
        assert!(bank_hold_error("Sam", Some(now() + Duration::hours(47))).unwrap().contains("another 47 hours."));
    }
}
