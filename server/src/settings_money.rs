//! Settings → Invoicing & VAT, Trading names and Wise payments (src/app/(app)/settings/{invoicing,trading-names,wise};
//! lib/actions/finance.ts saveInvoicingSettings / saveWiseSettings, lib/actions/trading-names.ts). Owners only.
//! Wise is never called (balances, matching and payouts are "not connected in this version") and sending-domain DNS
//! checks aren't run.
use crate::contracts::branding::{parse_ref, store_bytes as store_bytes_pub, validate_logo};
use crate::finance_math as fm;
use crate::settings_account::{audit, iso, iso_opt, ok, owner, read_setting, throttle, write_setting};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{Datelike, NaiveDateTime};
use serde_json::{json, Map, Value};

// ───────────── Invoicing & VAT ─────────────

const FIELD_TYPES: [&str; 8] = ["text", "number", "date", "dropdown", "person", "email", "currency", "daterange"];

fn s_trim<'a>(o: &'a Map<String, Value>, k: &str) -> Result<Option<String>, String> {
    match o.get(k) { None => Ok(None), Some(Value::String(s)) => Ok(Some(s.trim().to_string())), _ => Err("Invalid input".into()) }
}
fn len_ok(s: &str, lo: usize, hi: usize) -> Result<(), String> {
    let n = s.chars().count();
    if n < lo { return Err(format!("Too small: expected string to have >={lo} characters")); }
    if n > hi { return Err(format!("Too big: expected string to have <={hi} characters")); }
    Ok(())
}
fn bool_or(o: &Map<String, Value>, k: &str, d: bool) -> Result<bool, String> {
    match o.get(k) { None => Ok(d), Some(Value::Bool(b)) => Ok(*b), _ => Err("Invalid input".into()) }
}

/// InvoicingSchema.parse (not strict: unknown keys are dropped), then the save checks of saveInvoicingSettings.
pub(crate) fn parse_invoicing(v: &Value) -> Result<Value, String> {
    let o = v.as_object().ok_or("Invalid input")?;
    let rates = o.get("vatRates").and_then(|r| r.as_array()).ok_or("Invalid input")?;
    if rates.is_empty() { return Err("Too small: expected array to have >=1 items".into()); }
    if rates.len() > 30 { return Err("Too big: expected array to have <=30 items".into()); }
    let mut out_rates = vec![];
    for r in rates {
        let r = r.as_object().ok_or("Invalid input")?;
        let id = match r.get("id") { Some(Value::String(s)) => s.clone(), _ => return Err("Invalid input".into()) };
        len_ok(&id, 1, 32)?;
        let name = s_trim(r, "name")?.ok_or("Invalid input")?;
        len_ok(&name, 1, 60)?;
        let pct = match r.get("pct") { Some(Value::Null) => Value::Null, Some(n @ Value::Number(_)) => { let f = n.as_f64().unwrap_or(-1.0); if !(0.0..=100.0).contains(&f) { return Err("Invalid input".into()); } n.clone() }, _ => return Err("Invalid input".into()) };
        let applies = s_trim(r, "appliesTo")?.unwrap_or_default();
        len_ok(&applies, 0, 80)?;
        let desc = s_trim(r, "desc")?.unwrap_or_default();
        len_ok(&desc, 0, 80)?;
        out_rates.push(json!({ "id": id, "name": name, "pct": pct, "appliesTo": applies, "desc": desc, "isDefault": bool_or(r, "isDefault", false)?, "on": bool_or(r, "on", true)? }));
    }
    let fields = o.get("customFields").and_then(|r| r.as_array()).ok_or("Invalid input")?;
    if fields.len() > 30 { return Err("Too big: expected array to have <=30 items".into()); }
    let mut out_fields = vec![];
    for f in fields {
        let f = f.as_object().ok_or("Invalid input")?;
        let id = match f.get("id") { Some(Value::String(s)) => s.clone(), _ => return Err("Invalid input".into()) };
        len_ok(&id, 1, 32)?;
        let name = s_trim(f, "name")?.ok_or("Invalid input")?;
        if name.is_empty() { return Err("Give the field a name".into()); }
        len_ok(&name, 1, 60)?;
        let kind = match f.get("type") { Some(Value::String(s)) if FIELD_TYPES.contains(&s.as_str()) => s.clone(), _ => return Err("Invalid option".into()) };
        let options: Vec<String> = match f.get("options") {
            None => vec![],
            Some(Value::Array(a)) => {
                if a.len() > 30 { return Err("Too big: expected array to have <=30 items".into()); }
                let mut v = vec![];
                for x in a { let s = x.as_str().ok_or("Invalid input")?.trim().to_string(); len_ok(&s, 1, 60)?; v.push(s); }
                v
            }
            _ => return Err("Invalid input".into()),
        };
        let clients = match f.get("clients") {
            None => json!("all"),
            Some(Value::String(s)) if s == "all" => json!("all"),
            Some(Value::Array(a)) => {
                if a.len() > 200 || a.iter().any(|x| x.as_str().is_none_or(|s| s.chars().count() > 64)) { return Err("Invalid input".into()); }
                Value::Array(a.clone())
            }
            _ => return Err("Invalid input".into()),
        };
        out_fields.push(json!({ "id": id, "name": name, "type": kind, "options": options, "clients": clients,
            "required": bool_or(f, "required", false)?, "onPdf": bool_or(f, "onPdf", true)?, "clientCanFill": bool_or(f, "clientCanFill", false)? }));
    }
    let format = s_trim(o, "numberFormat")?.ok_or("Invalid input")?;
    len_ok(&format, 3, 40)?;
    let has_counter = format.match_indices('{').any(|(i, _)| { let rest = &format[i + 1..]; let n = rest.bytes().take_while(|b| *b == b'#').count(); n > 0 && rest.as_bytes().get(n) == Some(&b'}') });
    if !has_counter { return Err("The format needs a {###} counter".into()); }
    let terms = o.get("paymentTermsDays").and_then(|t| t.as_f64()).ok_or("Invalid input")?;
    if terms.fract() != 0.0 { return Err("Invalid input: expected int, received number".into()); }
    if terms < 0.0 { return Err("Too small: expected number to be >=0".into()); }
    if terms > 120.0 { return Err("Too big: expected number to be <=120".into()); }
    let vat = s_trim(o, "companyVat")?.unwrap_or_default();
    len_ok(&vat, 0, 32)?;
    let footer = s_trim(o, "footer")?.unwrap_or_default();
    len_ok(&footer, 0, 300)?;
    let late = s_trim(o, "lateFee")?.unwrap_or_else(|| "8% p.a. (UK statutory)".into());
    len_ok(&late, 0, 60)?;
    let defaults: Vec<&Value> = out_rates.iter().filter(|r| r["isDefault"] == true).collect();
    if defaults.len() != 1 { return Err("Pick exactly one default VAT rate".into()); }
    if defaults[0]["on"] != true { return Err("The default VAT rate must be switched on".into()); }
    let uniq = |ids: Vec<&Value>| { let n = ids.len(); let mut s: Vec<String> = ids.iter().map(|v| v.to_string()).collect(); s.sort(); s.dedup(); s.len() == n };
    if !uniq(out_rates.iter().map(|r| &r["id"]).collect()) || !uniq(out_fields.iter().map(|f| &f["id"]).collect()) { return Err("Duplicate ids".into()); }
    Ok(json!({ "vatRates": out_rates, "customFields": out_fields, "numberFormat": format, "paymentTermsDays": terms as i64, "companyVat": vat, "footer": footer, "lateFee": late }))
}

async fn invoicing(db: &sqlx::PgPool) -> Result<Value, ApiError> {
    let default = || serde_json::from_str::<Value>(fm::DEFAULT_INVOICING).unwrap_or(Value::Null);
    // getInvoicing(): the stored row when it parses (without the save-only checks), else the defaults.
    Ok(read_setting(db, "invoicing").await?.filter(|v| serde_json::from_value::<fm::Invoicing>(v.clone()).is_ok()).unwrap_or_else(default))
}

pub async fn invoicing_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let settings = invoicing(&state.db).await?;
    let clients: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "Client" order by name asc"#).fetch_all(&state.db).await?;
    let year = chrono::Local::now().year();
    let format = settings["numberFormat"].as_str().unwrap_or("INV-{YYYY}-{###}").to_string();
    let prefix = fm::number_prefix(&format, year);
    let rows: Vec<String> = sqlx::query_scalar(r#"select number from "Invoice" where left(number, $2) = $1"#).bind(&prefix).bind(prefix.chars().count() as i32).fetch_all(&state.db).await?;
    let next = rows.iter().filter_map(|n| fm::number_counter(&format, year, n)).max().unwrap_or(0) + 1;
    Ok(Json(json!({
        "settings": settings, "clients": clients.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "nextCounter": next, "year": year,
    })))
}

pub async fn save_invoicing(State(state): State<Shared>, me: Me, Json(b): Json<Value>) -> ApiResult<Value> {
    owner(&me)?;
    crate::finance::limit(&me, "settings", 30, 60)?;
    let p = parse_invoicing(&b).map_err(ApiError::bad)?;
    write_setting(&state.db, "invoicing", &p, &me.id).await?;
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Invoicing & VAT")), None).await;
    ok("Invoicing settings saved.")
}

// ───────────── Wise payments ─────────────

fn default_wise() -> Value {
    json!({
        "accounts": {
            "GBP": { "on": true, "sortCode": "23-14-70", "account": "73912208", "usedFor": "UK clients (Client A, Client B)" },
            "EUR": { "on": true, "iban": "BE71 9671 2204 7713", "bic": "TRWIBEB1", "usedFor": "EU clients (VONT AB)" },
            "USD": { "on": true, "routing": "026073150", "account": "8310299921", "usedFor": "US clients" },
        },
        "accountName": "ROMBI PIXEL LTD.", "quickPay": "",
        "paymentLink": true, "autoMatch": true, "partial": true, "notify": true, "convert": false,
    })
}
fn quick_pay_ok(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://wise.com/pay/business/") else { return false };
    let name = rest.strip_suffix('/').unwrap_or(rest);
    (2..=60).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// WiseSchema.parse: every field required (quickPay defaults to ""), strings trimmed, unknown keys dropped.
pub(crate) fn parse_wise(v: &Value) -> Result<Value, String> {
    let o = v.as_object().ok_or("Invalid input")?;
    let acc = o.get("accounts").and_then(|a| a.as_object()).ok_or("Invalid input")?;
    let mut accounts = Map::new();
    for (cur, fields) in [("GBP", [("sortCode", 12), ("account", 12), ("usedFor", 80)]), ("EUR", [("iban", 40), ("bic", 14), ("usedFor", 80)]), ("USD", [("routing", 12), ("account", 20), ("usedFor", 80)])] {
        let a = acc.get(cur).and_then(|a| a.as_object()).ok_or("Invalid input")?;
        let mut m = Map::new();
        m.insert("on".into(), json!(a.get("on").and_then(|x| x.as_bool()).ok_or("Invalid input")?));
        for (k, max) in fields {
            let s = s_trim(a, k)?.ok_or("Invalid input")?;
            len_ok(&s, 0, max)?;
            m.insert(k.into(), json!(s));
        }
        accounts.insert(cur.into(), Value::Object(m));
    }
    let name = s_trim(o, "accountName")?.ok_or("Invalid input")?;
    len_ok(&name, 0, 80)?;
    let quick = s_trim(o, "quickPay")?.unwrap_or_default();
    len_ok(&quick, 0, 120)?;
    if !quick.is_empty() && !quick_pay_ok(&quick) { return Err("Use your Wise Quick Pay link, like https://wise.com/pay/business/yourname".into()); }
    let mut out = json!({ "accounts": accounts, "accountName": name, "quickPay": quick });
    for k in ["paymentLink", "autoMatch", "partial", "notify", "convert"] {
        out[k] = json!(o.get(k).and_then(|x| x.as_bool()).ok_or("Invalid input")?);
    }
    Ok(out)
}

pub async fn wise_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let db = &state.db;
    let wise = read_setting(db, "wise").await?.and_then(|v| parse_wise(&v).ok()).unwrap_or_else(default_wise);
    let saved: Option<String> = sqlx::query_scalar(r#"select name from "IntegrationSecret" where name = 'WISE_API_TOKEN'"#).fetch_optional(db).await?;
    let token = saved.is_some() || std::env::var("WISE_API_TOKEN").map(|v| !v.trim().is_empty()).unwrap_or(false);
    type Paid = (String, String, i32, String, Option<NaiveDateTime>, Option<String>, String);
    let paid: Vec<Paid> = sqlx::query_as(
        r#"select i.id, i.number, i."totalCents", i.currency, i."paidAt", i."paidVia", c.name from "Invoice" i join "Client" c on c.id = i."clientId"
           where i.status = 'PAID' order by i."paidAt" desc nulls last limit 5"#,
    )
    .fetch_all(db).await?;
    let since = util::now() - chrono::Duration::days(30);
    let matched30: i64 = sqlx::query_scalar(r#"select count(*) from "WisePayment" where status in ('MATCHED', 'ASSIGNED') and "receivedAt" > $1"#).bind(since).fetch_one(db).await.unwrap_or(0);
    let to_check: i64 = sqlx::query_scalar(r#"select count(*) from "WisePayment" where status = 'UNMATCHED'"#).fetch_one(db).await.unwrap_or(0);
    // === wise === live connection, matching status, payments to check and the transfer webhook row.
    let extra = crate::wise_matching::settings_extra(db).await?;
    let mut matching = extra["matching"].clone();
    matching["autoMatch"] = wise["autoMatch"].clone();
    matching["matched30"] = json!(matched30);
    matching["toCheck"] = json!(to_check);
    Ok(Json(json!({
        "settings": wise,
        "status": if token { extra["status"].clone() } else { json!({ "state": "off" }) },
        "token": token,
        "matching": matching,
        "toCheckRows": extra["toCheck"],
        "transferHook": extra["transferHook"],
        "payments": paid.into_iter().map(|p| json!({ "id": p.0, "number": p.1, "totalCents": p.2, "currency": p.3, "paidAt": iso_opt(p.4), "via": p.5, "client": p.6 })).collect::<Vec<_>>(),
    })))
}

pub async fn save_wise(State(state): State<Shared>, me: Me, Json(b): Json<Value>) -> ApiResult<Value> {
    owner(&me)?;
    crate::finance::limit(&me, "settings", 30, 60)?;
    let p = parse_wise(&b).map_err(ApiError::bad)?;
    write_setting(&state.db, "wise", &p, &me.id).await?;
    audit(&state.db, "SETTINGS_CHANGED", &me, Some(("", "Wise payments")), None).await;
    ok("Wise settings saved.")
}

// ───────────── Trading names ─────────────

const LEGAL: (&str, &str, &str) = ("ROMBI PIXEL LTD", "15947340", "Suite A, 82 James Carter Road, Bury St. Edmunds, IP28 7DE");

fn email_ok(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    !local.is_empty() && local.len() <= 64 && !domain.contains('@') && domain_ok_loose(domain)
        && local.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+/=?^_`{|}~.-".contains(&b)) && !local.starts_with('.') && !local.ends_with('.') && !local.contains("..")
}
fn domain_ok_loose(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    labels.len() >= 2 && labels.iter().all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && labels.last().is_some_and(|t| t.len() >= 2 && t.bytes().all(|b| b.is_ascii_alphabetic()))
}
/// /^(?=.{3,120}$)([a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,}$/
fn sending_domain_ok(d: &str) -> bool {
    (3..=120).contains(&d.len()) && {
        let labels: Vec<&str> = d.split('.').collect();
        labels.len() >= 2
            && labels[..labels.len() - 1].iter().all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
            && labels.last().is_some_and(|t| t.len() >= 2 && t.bytes().all(|b| b.is_ascii_lowercase()))
    }
}

struct TradingIn {
    id: Option<String>, name: String, kind: String, logo_ref: Option<String>, brand_color: String, sender_name: String, from_address: String,
    reply_to: String, legal_footer: String, website: Option<String>, sending_domain: String, powered_by: bool, is_default: bool,
}
/// TradingSchema (strict), with its messages.
fn parse_trading(v: &Value) -> Result<TradingIn, String> {
    let o = v.as_object().ok_or("Check the form")?;
    const KEYS: [&str; 13] = ["id", "name", "kind", "logoRef", "brandColor", "senderName", "fromAddress", "replyTo", "legalFooter", "website", "sendingDomain", "poweredBy", "isDefault"];
    if o.keys().any(|k| !KEYS.contains(&k.as_str())) { return Err("Check the form".into()); }
    let id = match o.get("id") { None | Some(Value::Null) => None, Some(Value::String(s)) if !s.is_empty() && s.len() <= 40 => Some(s.clone()), _ => return Err("Check the form".into()) };
    let name = s_trim(o, "name")?.ok_or("Add a display name")?;
    if name.chars().count() < 2 { return Err("Add a display name".into()); }
    len_ok(&name, 2, 60)?;
    let kind = match o.get("kind") { Some(Value::String(s)) if s == "TRADING" || s == "LEGAL" => s.clone(), _ => return Err("Invalid option: expected one of \"TRADING\"|\"LEGAL\"".into()) };
    let logo_ref = match o.get("logoRef") { None | Some(Value::Null) => None, Some(Value::String(s)) if s.len() <= 1000 => Some(s.clone()), _ => return Err("Check the form".into()) };
    let brand = s_trim(o, "brandColor")?.unwrap_or_default();
    if !util::is_hex_color(&brand) { return Err("Use a colour like #1530A7".into()); }
    let sender = s_trim(o, "senderName")?.unwrap_or_default();
    if sender.chars().count() < 2 { return Err("Add a sender name".into()); }
    len_ok(&sender, 2, 60)?;
    if sender.contains(['<', '>', '"', '\r', '\n']) { return Err("The sender name can't contain < > or quotes".into()); }
    let from = s_trim(o, "fromAddress")?.unwrap_or_default().to_lowercase();
    if from.chars().count() > 160 || !email_ok(&from) { return Err("Enter a valid email address".into()); }
    let reply = s_trim(o, "replyTo")?.unwrap_or_default().to_lowercase();
    if !reply.is_empty() && (reply.chars().count() > 160 || !email_ok(&reply)) { return Err("Enter a valid email address".into()); }
    let footer = s_trim(o, "legalFooter")?.unwrap_or_default();
    if footer.chars().count() < 10 { return Err("Add the legal footer".into()); }
    len_ok(&footer, 10, 400)?;
    let website = s_trim(o, "website")?;
    if let Some(w) = &website { len_ok(w, 0, 120)?; }
    let domain = s_trim(o, "sendingDomain")?.unwrap_or_default().to_lowercase();
    if !domain.is_empty() && (domain.chars().count() > 120 || !sending_domain_ok(&domain)) { return Err("Enter a domain like fintechden.com".into()); }
    let powered = o.get("poweredBy").and_then(|x| x.as_bool()).ok_or("Check the form")?;
    let is_default = o.get("isDefault").and_then(|x| x.as_bool()).ok_or("Check the form")?;
    Ok(TradingIn { id, name, kind, logo_ref, brand_color: brand.to_uppercase(), sender_name: sender, from_address: from, reply_to: reply, legal_footer: footer, website, sending_domain: domain, powered_by: powered, is_default })
}

#[derive(sqlx::FromRow)]
struct TradingRow {
    id: String, name: String, kind: String, logo_key: Option<String>, logo_name: Option<String>, brand_color: String, navy_color: String,
    body_color: String, soft_color: String, line_color: String, sender_name: String, from_address: String, reply_to: Option<String>,
    legal_footer: String, website: Option<String>, sending_domain: Option<String>, dns_status: Option<String>, dns_checked_at: Option<NaiveDateTime>,
    powered_by: bool, is_default: bool,
}
const TRADING_SQL: &str = r#"select id, name, kind, "logoKey" as logo_key, "logoName" as logo_name, "brandColor" as brand_color, "navyColor" as navy_color,
    "bodyColor" as body_color, "softColor" as soft_color, "lineColor" as line_color, "senderName" as sender_name, "fromAddress" as from_address,
    "replyTo" as reply_to, "legalFooter" as legal_footer, website, "sendingDomain" as sending_domain, "dnsStatus" as dns_status,
    "dnsCheckedAt" as dns_checked_at, "poweredBy" as powered_by, "isDefault" as is_default from "TradingName""#;

fn dns_view(raw: Option<&str>) -> Value {
    let Some(v) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()) else { return Value::Null };
    let ok = |s: &Value| if s == "VERIFIED" || s == "WAITING" { s.clone() } else { json!("MISSING") };
    let mut out = json!({ "spf": ok(&v["spf"]), "dkim": ok(&v["dkim"]), "dmarc": ok(&v["dmarc"]) });
    if let Some(s) = v["dkimSelector"].as_str() { out["dkimSelector"] = json!(s); }
    out
}

pub async fn trading_page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    owner(&me)?;
    let db = &state.db;
    let rows: Vec<TradingRow> = sqlx::query_as(&format!(r#"{TRADING_SQL} where "archivedAt" is null order by position asc, "createdAt" asc"#)).fetch_all(db).await?;
    let clients: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, name, "tradingNameId" from "Client" order by name asc"#).fetch_all(db).await?;
    // MAIL_FROM is not secret: its saved hint is the value.
    let mail_from: Option<Option<String>> = sqlx::query_scalar(r#"select hint from "IntegrationSecret" where name = 'MAIL_FROM'"#).fetch_optional(db).await?;
    let mail_from = mail_from.flatten().or_else(|| std::env::var("MAIL_FROM").ok()).unwrap_or_default();
    let fallback = mail_from.split_once('<').and_then(|(_, r)| r.split_once('>')).map(|(a, _)| a.to_string()).filter(|a| !a.is_empty()).unwrap_or_else(|| "no-reply@omnexiar.com".into());
    let saved_keys: Vec<String> = sqlx::query_scalar(r#"select name from "IntegrationSecret" where name like 'SMTP\_URL\_%'"#).fetch_all(db).await?;
    let live: Vec<&String> = rows.iter().map(|r| &r.id).collect();
    let names: Vec<Value> = rows.iter().map(|r| {
        let domain = r.from_address.split('@').nth(1).unwrap_or("").trim().to_lowercase();
        let key = format!("SMTP_URL_{}", domain.to_uppercase().chars().map(|c| if c.is_ascii_uppercase() || c.is_ascii_digit() { c } else { '_' }).collect::<String>());
        let own = saved_keys.contains(&key) || std::env::var(&key).map(|v| !v.trim().is_empty()).unwrap_or(false);
        let mailbox = if own { "OWN" } else if r.from_address.trim().to_lowercase() == fallback.to_lowercase() { "MAIN" } else { "NONE" };
        json!({
            "id": r.id, "name": r.name, "kind": if r.kind == "LEGAL" { "LEGAL" } else { "TRADING" }, "logoName": r.logo_name, "logoVersion": r.logo_key.as_ref().map(|k| k.chars().take(8).collect::<String>()),
            "brandColor": r.brand_color, "navyColor": r.navy_color, "bodyColor": r.body_color, "softColor": r.soft_color, "lineColor": r.line_color,
            "senderName": r.sender_name, "fromAddress": r.from_address, "replyTo": r.reply_to.clone().unwrap_or_default(), "legalFooter": r.legal_footer, "website": r.website.clone().unwrap_or_default(),
            "sendingDomain": r.sending_domain.clone().unwrap_or_default(), "dns": dns_view(r.dns_status.as_deref()), "dnsCheckedAt": iso_opt(r.dns_checked_at),
            "poweredBy": r.powered_by, "isDefault": r.is_default, "mailbox": mailbox,
            "clients": clients.iter().filter(|c| c.2.as_deref() == Some(&r.id)).map(|c| c.1.clone()).collect::<Vec<_>>(),
        })
    }).collect();
    let omnexiar: Vec<String> = clients.iter().filter(|c| c.2.as_ref().is_none_or(|t| !live.contains(&t))).map(|c| c.1.clone()).collect();
    Ok(Json(json!({
        "names": names, "omnexiarClients": omnexiar, "fallbackFrom": fallback,
        "spfInclude": std::env::var("MAIL_SPF_INCLUDE").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "_spf.mail.hostinger.com".into()),
        "presets": presets_left(db).await?,
    })))
}

/// The one-click presets that aren't set up yet.
async fn presets_left(db: &sqlx::PgPool) -> Result<Vec<&'static str>, ApiError> {
    let mut out = vec![];
    for (key, name) in [("fintechden", "Fintech Den™"), ("rombipixel", "Rombi Pixel")] {
        let n: i64 = sqlx::query_scalar(r#"select count(*) from "TradingName" where name = $1 and "archivedAt" is null"#).bind(name).fetch_one(db).await?;
        if n == 0 { out.push(key); }
    }
    Ok(out)
}

/// saveTradingName(): create or edit. Owners only; `isDefault` clears the others; a new sending domain is unchecked.
pub async fn save_trading(State(state): State<Shared>, me: Me, Json(b): Json<Value>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("trading:{}", me.id), 60, 600)?;
    let p = parse_trading(&b).map_err(ApiError::bad)?;
    let db = &state.db;
    let existing: Option<TradingRow> = match &p.id {
        Some(id) => sqlx::query_as(&format!(r#"{TRADING_SQL} where id = $1 and "archivedAt" is null"#)).bind(id).fetch_optional(db).await?,
        None => None,
    };
    if p.id.is_some() && existing.is_none() { return Err(ApiError::bad("That trading name no longer exists.")); }
    let logo: Option<(Option<String>, Option<String>)> = match p.logo_ref.as_deref() {
        None => None,
        Some("") => Some((None, None)),
        Some(r) => match parse_ref(&state.secret, "logo", r) { Some((k, n)) => Some((Some(k), Some(n))), None => return Err(ApiError::bad("The logo upload expired. Upload it again.")) },
    };
    let reply = (!p.reply_to.is_empty()).then(|| p.reply_to.clone());
    let website = p.website.clone().filter(|w| !w.is_empty());
    let domain = (!p.sending_domain.is_empty()).then(|| p.sending_domain.clone());
    let now = util::now();
    let mut tx = db.begin().await?;
    if p.is_default {
        sqlx::query(r#"update "TradingName" set "isDefault" = false, "updatedAt" = $2 where "isDefault" and id <> coalesce($1, '')"#).bind(&p.id).bind(now).execute(&mut *tx).await?;
    }
    let id = match &existing {
        Some(e) => {
            let reset_dns = e.sending_domain != domain;
            sqlx::query(
                r#"update "TradingName" set name = $2, kind = $3, "brandColor" = $4, "senderName" = $5, "fromAddress" = $6, "replyTo" = $7, "legalFooter" = $8,
                   website = $9, "sendingDomain" = $10, "poweredBy" = $11, "isDefault" = $12, "updatedAt" = $13,
                   "logoKey" = case when $14 then $15 else "logoKey" end, "logoName" = case when $14 then $16 else "logoName" end,
                   "dnsStatus" = case when $17 then null else "dnsStatus" end, "dnsCheckedAt" = case when $17 then null else "dnsCheckedAt" end
                   where id = $1"#,
            )
            .bind(&e.id).bind(&p.name).bind(&p.kind).bind(&p.brand_color).bind(&p.sender_name).bind(&p.from_address).bind(&reply).bind(&p.legal_footer)
            .bind(&website).bind(&domain).bind(p.powered_by).bind(p.is_default).bind(now)
            .bind(logo.is_some()).bind(logo.as_ref().and_then(|l| l.0.clone())).bind(logo.as_ref().and_then(|l| l.1.clone())).bind(reset_dns)
            .execute(&mut *tx).await?;
            e.id.clone()
        }
        None => {
            let position: i64 = sqlx::query_scalar(r#"select count(*) from "TradingName""#).fetch_one(&mut *tx).await?;
            let id = util::new_id();
            sqlx::query(
                r#"insert into "TradingName" (id, name, kind, "logoKey", "logoName", "brandColor", "senderName", "fromAddress", "replyTo", "legalFooter", website, "sendingDomain",
                   "poweredBy", "isDefault", position, "createdById", "createdAt", "updatedAt") values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $17)"#,
            )
            .bind(&id).bind(&p.name).bind(&p.kind).bind(logo.as_ref().and_then(|l| l.0.clone())).bind(logo.as_ref().and_then(|l| l.1.clone())).bind(&p.brand_color)
            .bind(&p.sender_name).bind(&p.from_address).bind(&reply).bind(&p.legal_footer).bind(&website).bind(&domain)
            .bind(p.powered_by).bind(p.is_default).bind(position as i32).bind(&me.id).bind(now)
            .execute(&mut *tx).await?;
            id
        }
    };
    tx.commit().await?;
    let detail = match &existing {
        None => "created".to_string(),
        Some(e) => {
            let s = |o: &Option<String>| o.clone().unwrap_or_default();
            let mut changed: Vec<&str> = vec![];
            let pairs: [(&str, String, String); 12] = [
                ("name", e.name.clone(), p.name.clone()), ("kind", e.kind.clone(), p.kind.clone()), ("brandColor", e.brand_color.clone(), p.brand_color.clone()),
                ("senderName", e.sender_name.clone(), p.sender_name.clone()), ("fromAddress", e.from_address.clone(), p.from_address.clone()), ("replyTo", s(&e.reply_to), s(&reply)),
                ("legalFooter", e.legal_footer.clone(), p.legal_footer.clone()), ("website", s(&e.website), s(&website)), ("sendingDomain", s(&e.sending_domain), s(&domain)),
                ("poweredBy", e.powered_by.to_string(), p.powered_by.to_string()), ("isDefault", e.is_default.to_string(), p.is_default.to_string()), ("", String::new(), String::new()),
            ];
            for (k, a, b) in pairs.iter() { if !k.is_empty() && a != b { changed.push(k); } }
            if let Some(l) = &logo {
                if s(&e.logo_key) != s(&l.0) { changed.push("logoKey"); }
                if s(&e.logo_name) != s(&l.1) { changed.push("logoName"); }
            }
            if changed.is_empty() { "no changes".into() } else { changed.join(", ") }
        }
    };
    audit(db, if existing.is_some() { "TRADING_NAME_CHANGED" } else { "TRADING_NAME_CREATED" }, &me, Some((&id, &p.name)), Some(&detail)).await;
    Ok(Json(json!({ "ok": format!("{} saved.", p.name), "id": id })))
}

#[derive(serde::Deserialize)]
pub struct PresetIn { preset: String }

/// createPresetTradingName(): Fintech Den™ / Rombi Pixel with the bundled logo, palette, sender and legal footer.
pub async fn create_preset(State(state): State<Shared>, me: Me, Json(b): Json<PresetIn>) -> ApiResult<Value> {
    owner(&me)?;
    throttle(&format!("trading:{}", me.id), 60, 600)?;
    let (name, kind, file, sender, from, footer, site) = match b.preset.as_str() {
        "fintechden" => ("Fintech Den™", "TRADING", "fintechden.png", "Fintech Den", "contact@fintechden.com",
            format!("Fintech Den™ is a trading name of {}, Co. No. {}. {} · fintechden.com", LEGAL.0, LEGAL.1, LEGAL.2), "fintechden.com"),
        "rombipixel" => ("Rombi Pixel", "LEGAL", "rombipixel.png", "Rombi Pixel", "contact@rombipixel.com",
            format!("{} · Co. No. {} · {}", LEGAL.0, LEGAL.1, LEGAL.2), "rombipixel.com"),
        _ => return Err(ApiError::bad("Unknown preset")),
    };
    let db = &state.db;
    let n: i64 = sqlx::query_scalar(r#"select count(*) from "TradingName" where name = $1 and "archivedAt" is null"#).bind(name).fetch_one(db).await?;
    if n > 0 { return Err(ApiError::bad(format!("{name} is already set up."))); }
    let dist = std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".into());
    let logo = std::fs::read(std::path::Path::new(&dist).join("brand").join("trading").join(file)).ok()
        .and_then(|raw| validate_logo(&raw, file).ok())
        .and_then(|(bytes, lname)| store_bytes_pub(&bytes).ok().map(|k| (k, lname)));
    let position: i64 = sqlx::query_scalar(r#"select count(*) from "TradingName""#).fetch_one(db).await?;
    let id = util::new_id();
    let now = util::now();
    sqlx::query(
        r#"insert into "TradingName" (id, name, kind, "logoKey", "logoName", "brandColor", "navyColor", "bodyColor", "softColor", "lineColor", font, "senderName", "fromAddress",
           "replyTo", "legalFooter", website, "sendingDomain", position, "createdById", "createdAt", "updatedAt")
           values ($1, $2, $3, $4, $5, '#1530A7', '#0A1F44', '#424B5A', '#F5F7FA', '#E4E7EC', 'Outfit', $6, $7, $7, $8, $9, $9, $10, $11, $12, $12)"#,
    )
    .bind(&id).bind(name).bind(kind).bind(logo.as_ref().map(|l| l.0.clone())).bind(logo.as_ref().map(|l| l.1.clone()))
    .bind(sender).bind(from).bind(&footer).bind(site).bind(position as i32).bind(&me.id).bind(now)
    .execute(db).await?;
    audit(db, "TRADING_NAME_CREATED", &me, Some((&id, name)), Some("from preset")).await;
    Ok(Json(json!({ "ok": format!("{name} added."), "id": id })))
}

/// removeTradingName(): archived; its clients fall back to Omnexiar.
pub async fn remove_trading(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    if id.len() > 40 { return Err(ApiError::bad("Not found")); }
    let db = &state.db;
    let t: Option<String> = sqlx::query_scalar(r#"select name from "TradingName" where id = $1 and "archivedAt" is null"#).bind(&id).fetch_optional(db).await?;
    let Some(name) = t else { return Err(ApiError::bad("Not found")) };
    let mut tx = db.begin().await?;
    let now = util::now();
    sqlx::query(r#"update "TradingName" set "archivedAt" = $2, "isDefault" = false, "updatedAt" = $2 where id = $1"#).bind(&id).bind(now).execute(&mut *tx).await?;
    let cleared = sqlx::query(r#"update "Client" set "tradingNameId" = null where "tradingNameId" = $1"#).bind(&id).execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    audit(db, "TRADING_NAME_REMOVED", &me, Some((&id, &name)), Some(&format!("{cleared} client(s) moved to Omnexiar"))).await;
    ok(&format!("{name} removed. Its clients now use Omnexiar."))
}

/// checkTradingDomain() looks the records up in DNS — not done in this version.
pub async fn check_domain(me: Me) -> ApiResult<Value> {
    owner(&me)?;
    Err(ApiError::bad("Checking DNS isn’t connected in this version."))
}

#[allow(dead_code)]
fn _iso(d: NaiveDateTime) -> String { iso(d) }

#[cfg(test)]
mod tests {
    use super::*;
    fn good() -> Value { serde_json::from_str(fm::DEFAULT_INVOICING).unwrap() }
    #[test]
    fn invoicing_rules() {
        assert!(parse_invoicing(&good()).is_ok());
        let mut v = good();
        v["numberFormat"] = json!("INV-{YYYY}");
        assert_eq!(parse_invoicing(&v).unwrap_err(), "The format needs a {###} counter");
        let mut v = good();
        v["vatRates"][1]["isDefault"] = json!(true);
        assert_eq!(parse_invoicing(&v).unwrap_err(), "Pick exactly one default VAT rate");
        let mut v = good();
        v["vatRates"][0]["on"] = json!(false);
        assert_eq!(parse_invoicing(&v).unwrap_err(), "The default VAT rate must be switched on");
        let mut v = good();
        v["customFields"][1]["id"] = json!("po");
        assert_eq!(parse_invoicing(&v).unwrap_err(), "Duplicate ids");
    }
    #[test]
    fn wise_rules() {
        let mut v = default_wise();
        assert!(parse_wise(&v).is_ok());
        v["quickPay"] = json!("https://example.com/x");
        assert!(parse_wise(&v).unwrap_err().starts_with("Use your Wise Quick Pay link"));
        v["quickPay"] = json!("https://wise.com/pay/business/rombipixel");
        assert!(parse_wise(&v).is_ok());
    }
    #[test]
    fn trading_rules() {
        let base = json!({ "name": "Acme", "kind": "TRADING", "brandColor": "#1530a7", "senderName": "Acme", "fromAddress": "hi@acme.com", "replyTo": "", "legalFooter": "Acme Ltd, 1 Street, Town", "sendingDomain": "", "poweredBy": true, "isDefault": false });
        assert!(parse_trading(&base).is_ok());
        let mut v = base.clone(); v["brandColor"] = json!("blue");
        assert_eq!(parse_trading(&v).err().unwrap(), "Use a colour like #1530A7");
        let mut v = base.clone(); v["sendingDomain"] = json!("not a domain");
        assert_eq!(parse_trading(&v).err().unwrap(), "Enter a domain like fintechden.com");
        let mut v = base.clone(); v["senderName"] = json!("A <b>");
        assert_eq!(parse_trading(&v).err().unwrap(), "The sender name can't contain < > or quotes");
        let mut v = base.clone(); v["legalFooter"] = json!("short");
        assert_eq!(parse_trading(&v).err().unwrap(), "Add the legal footer");
        let mut v = base; v["fromAddress"] = json!("nope");
        assert_eq!(parse_trading(&v).err().unwrap(), "Enter a valid email address");
    }
}
