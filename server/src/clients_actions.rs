//! People → Clients actions: saveClient / saveClientBillingRate / addClientContacts / setUpOrgAsClient / deleteClient /
//! deleteClientOrg (src/lib/actions/finance.ts), setClientTradingName (actions/trading-names.ts) and the portal actions
//! in src/lib/actions/clients.ts (createClientOrg, inviteClientUser, setBoardShared, createSharedChannel,
//! sendForApproval, withdrawApproval, postClientUpdate, setClientAccess, removeClientUser, revokeClientInvite,
//! linkFinanceClient, inviteClientPeopleAction, removeClientPerson). Invitations are emailed in the client's trading
//! name (client-invites.ts); with DEV_INVITE_LINKS=1 and no SMTP (local demos) the link is also shown.
use super::{client_people, plural, NOT_FREE};
use crate::finance::{self as fin, can_see_pay, ld, limit, pay_only, rate_at, rate_history};
use crate::finance_math::{self as fm, d_mmm, d_mmm_y};
use crate::shared::{audit, local_midnight, period_start};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{Duration, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Never hand the link out when email works — otherwise staff could register as the client.
async fn show_links(db: &sqlx::PgPool) -> bool { crate::mail::dev() && !crate::mail::ready(db).await }
fn id40(s: &str) -> Result<String, ApiError> { if s.is_empty() || s.len() > 40 { Err(ApiError::bad("Invalid input")) } else { Ok(s.to_string()) } }
fn valid_email(e: &str) -> bool {
    let Some((l, d)) = e.split_once('@') else { return false };
    !l.is_empty() && !d.contains('@') && e.len() <= 254 && !e.chars().any(char::is_whitespace) && d.split('.').count() >= 2 && d.split('.').all(|p| !p.is_empty())
}
fn too_many() -> ApiError { ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many changes — wait a moment and try again".into()) }
/// requireClientAdmin: owners and managers, 60 changes / 10 min.
fn client_admin(me: &Me) -> Result<(), ApiError> {
    if !me.privileged() { return Err(ApiError::forbidden("Only owners and managers can manage clients.")); }
    util::hit(&format!("clients:{}", me.id), 60, 600).map_err(|_| too_many())
}
/// requireClientPeopleAdmin: owners, managers and Finance.
fn people_admin(me: &Me) -> Result<(), ApiError> {
    if !me.privileged() && !can_see_pay(me) { return Err(ApiError::forbidden("Only owners, managers and finance can manage a client's people.")); }
    util::hit(&format!("clients:{}", me.id), 60, 600).map_err(|_| too_many())
}
fn guard(me: &Me) -> Result<(), ApiError> { pay_only(me)?; limit(me, "client", 60, 60) }
fn owner(me: &Me) -> Result<(), ApiError> { if me.role == "ADMIN" { Ok(()) } else { Err(ApiError::forbidden("Only owners can do that.")) } }
async fn org(db: &sqlx::PgPool, id: &str) -> Result<(String, String), ApiError> {
    sqlx::query_as(r#"select id, name from "ClientOrg" where id = $1"#).bind(id.chars().take(40).collect::<String>()).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Client not found"))
}
fn ok(msg: impl Into<String>) -> ApiResult<Value> { Ok(Json(json!({ "ok": msg.into() }))) }

// ───────────── Client record ─────────────

const CURRENCIES: [&str; 7] = ["GBP", "EUR", "USD", "PLN", "AED", "SEK", "CZK"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClientBody {
    id: Option<String>, name: String, billing_contact: String, billing_email: String, currency: String, payment_terms_days: i64,
    vat_number: String, vat_valid: bool, reverse_charge: bool, required_fields: Vec<String>, country: Option<String>,
}

pub async fn save(State(state): State<Shared>, me: Me, Json(b): Json<ClientBody>) -> ApiResult<Value> {
    let db = &state.db;
    guard(&me)?;
    let name = b.name.trim().to_string();
    if name.is_empty() { return Err(ApiError::bad("Give the client a name")); }
    if name.chars().count() > 80 || b.billing_contact.trim().chars().count() > 80 || b.vat_number.trim().chars().count() > 32 || b.required_fields.len() > 30 { return Err(ApiError::bad("Invalid input")); }
    let email = b.billing_email.trim().to_lowercase();
    if !email.is_empty() && (!valid_email(&email) || email.len() > 160) { return Err(ApiError::bad("Enter a valid billing email")); }
    let currency = b.currency.trim().to_uppercase();
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) { return Err(ApiError::bad("Unknown currency code")); }
    if !(0..=120).contains(&b.payment_terms_days) { return Err(ApiError::bad("Invalid input")); }
    let country = b.country.as_deref().map(|c| c.trim().to_uppercase());
    if let Some(c) = country.as_deref().filter(|c| !c.is_empty()) { if c.len() != 2 || !c.chars().all(|x| x.is_ascii_uppercase()) { return Err(ApiError::bad("Pick a country")); } }
    let known: HashSet<String> = fin::get_invoicing(db).await?.custom_fields.into_iter().map(|f| f.id).collect();
    let required = json!(b.required_fields.iter().filter(|f| known.contains(*f)).collect::<Vec<_>>()).to_string();
    let id = match &b.id { Some(i) => Some(id40(i)?), None => None };
    let dupe: Option<String> = sqlx::query_scalar(r#"select id from "Client" where name = $1 and ($2::text is null or id <> $2)"#).bind(&name).bind(&id).fetch_optional(db).await?;
    if dupe.is_some() { return Err(ApiError::bad("A client with that name already exists")); }
    let vat = b.vat_number.trim().to_string();
    let (vat_opt, vat_valid) = if vat.is_empty() { (None, false) } else { (Some(vat), b.vat_valid) };
    let contact = Some(b.billing_contact.trim().to_string()).filter(|s| !s.is_empty());
    let email = Some(email).filter(|s| !s.is_empty());
    let cid = match &id {
        Some(i) => {
            let r = sqlx::query(r#"update "Client" set name = $2, "billingContact" = $3, "billingEmail" = $4, currency = $5, "paymentTermsDays" = $6, "vatNumber" = $7, "vatValid" = $8, "reverseCharge" = $9, "requiredFields" = $10,
                country = case when $11 then $12 else country end where id = $1"#)
                .bind(i).bind(&name).bind(&contact).bind(&email).bind(&currency).bind(b.payment_terms_days as i32).bind(&vat_opt).bind(vat_valid).bind(b.reverse_charge).bind(&required)
                .bind(country.is_some()).bind(country.clone().filter(|c| !c.is_empty())).execute(db).await?;
            if r.rows_affected() == 0 { return Err(ApiError::bad("Unknown client")); }
            i.clone()
        }
        None => {
            let nid = util::new_id();
            sqlx::query(r#"insert into "Client" (id, name, "billingContact", "billingEmail", currency, "paymentTermsDays", "vatNumber", "vatValid", "reverseCharge", "requiredFields", country, "tradingNameId", "createdAt")
                values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, null, $12)"#)
                .bind(&nid).bind(&name).bind(&contact).bind(&email).bind(&currency).bind(b.payment_terms_days as i32).bind(&vat_opt).bind(vat_valid).bind(b.reverse_charge).bind(&required)
                .bind(country.clone().filter(|c| !c.is_empty())).bind(util::now()).execute(db).await?;
            nid
        }
    };
    audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&cid, &name)), Some(if id.is_some() { "updated" } else { "created" })).await;
    let _ = CURRENCIES;
    Ok(Json(json!({ "ok": format!("{name} saved."), "id": cid })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateBody {
    mode: String, applies_from: String, hourly_rate_cents: Option<i64>, fixed_price_cents: Option<i64>, fixed_per: Option<String>,
    milestones: Option<Vec<fm::RateMilestone>>, retainer_cents: Option<i64>,
}

pub async fn save_rate(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<RateBody>) -> ApiResult<Value> {
    let db = &state.db;
    guard(&me)?;
    if !["MILESTONES", "FIXED", "HOURLY", "RETAINER"].contains(&p.mode.as_str()) { return Err(ApiError::bad("Invalid input")); }
    let big = 1_000_000_000_00i64;
    if let Some(h) = p.hourly_rate_cents { if h < 1 { return Err(ApiError::bad("Enter the hourly rate")); } if h > 10_000_00 { return Err(ApiError::bad("Rate is too high")); } }
    if let Some(f) = p.fixed_price_cents { if f < 1 { return Err(ApiError::bad("Enter the fixed price")); } if f > big { return Err(ApiError::bad("Price is too high")); } }
    if let Some(r) = p.retainer_cents { if r < 1 { return Err(ApiError::bad("Enter the monthly fee")); } if r > big { return Err(ApiError::bad("Fee is too high")); } }
    if let Some(ms) = &p.milestones {
        if ms.len() > 30 { return Err(ApiError::bad("Invalid input")); }
        for m in ms { if m.title.trim().is_empty() { return Err(ApiError::bad("Name each milestone")); } if !(0..=big).contains(&m.fee_cents) || m.title.chars().count() > 120 || m.due.len() > 10 { return Err(ApiError::bad("Invalid input")); } }
    }
    match p.mode.as_str() {
        "HOURLY" if p.hourly_rate_cents.is_none() => return Err(ApiError::bad("Enter the hourly rate")),
        "FIXED" if p.fixed_price_cents.is_none() || !matches!(p.fixed_per.as_deref(), Some("PROJECT") | Some("PERIOD")) => return Err(ApiError::bad("Enter the fixed price and what it covers")),
        "MILESTONES" if p.milestones.as_ref().is_none_or(|m| m.is_empty()) => return Err(ApiError::bad("Add at least one milestone")),
        "RETAINER" if p.retainer_cents.is_none() => return Err(ApiError::bad("Enter the monthly fee")),
        _ => {}
    }
    let client: (String, String, String) = sqlx::query_as(r#"select id, name, currency from "Client" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown client"))?;
    let day = fm::parse_iso(&p.applies_from).ok_or_else(|| ApiError::bad("Invalid input"))?;
    let from_d = period_start(day);
    let from = local_midnight(from_d);
    let mode = p.mode.as_str();
    let hourly = (mode == "HOURLY").then_some(p.hourly_rate_cents).flatten().map(|x| x as i32);
    let fixed = (mode == "FIXED").then_some(p.fixed_price_cents).flatten().map(|x| x as i32);
    let per = (mode == "FIXED").then(|| p.fixed_per.clone()).flatten();
    let ms = (mode == "MILESTONES").then(|| p.milestones.clone()).flatten();
    let ms_json = ms.as_ref().map(|m| json!(m.iter().map(|x| json!({ "title": x.title.trim(), "feeCents": x.fee_cents, "due": x.due })).collect::<Vec<_>>()).to_string());
    let retainer = (mode == "RETAINER").then_some(p.retainer_cents).flatten().map(|x| x as i32);
    let hist = rate_history(db, std::slice::from_ref(&client.0)).await?;
    let before = rate_at(hist.get(&client.0), from);
    let same: Vec<String> = hist.get(&client.0).map(|h| h.iter().filter(|r| r.applies_from == from).map(|r| r.id.clone()).collect()).unwrap_or_default();
    let mut tx = db.begin().await?;
    if let Some(last) = same.last() {
        sqlx::query(r#"update "ClientBillingRate" set mode = $2, "hourlyRateCents" = $3, "fixedPriceCents" = $4, "fixedPer" = $5, milestones = $6, "retainerCents" = $7, "sourceContractId" = null, "createdById" = $8 where id = $1"#)
            .bind(last).bind(mode).bind(hourly).bind(fixed).bind(&per).bind(&ms_json).bind(retainer).bind(&me.id).execute(&mut *tx).await?;
        if same.len() > 1 { sqlx::query(r#"delete from "ClientBillingRate" where id = any($1)"#).bind(&same[..same.len() - 1]).execute(&mut *tx).await?; }
    } else {
        sqlx::query(r#"insert into "ClientBillingRate" (id, "clientId", mode, "hourlyRateCents", "fixedPriceCents", "fixedPer", milestones, "retainerCents", "sourceContractId", "appliesFrom", "createdById", "createdAt")
            values ($1, $2, $3, $4, $5, $6, $7, $8, null, $9, $10, $11)"#)
            .bind(util::new_id()).bind(&client.0).bind(mode).bind(hourly).bind(fixed).bind(&per).bind(&ms_json).bind(retainer).bind(from).bind(&me.id).bind(util::now()).execute(&mut *tx).await?;
    }
    let billing = match mode { "HOURLY" => "TIME", "MILESTONES" => "MILESTONE", _ => "FIXED" };
    sqlx::query(r#"update "Client" set "defaultBilling" = $2 where id = $1"#).bind(&client.0).bind(billing).execute(&mut *tx).await?;
    tx.commit().await?;
    let view = fm::RateView { mode: mode.into(), hourly_rate_cents: hourly.map(i64::from), fixed_price_cents: fixed.map(i64::from), fixed_per: per.clone(),
        milestones: ms.clone(), retainer_cents: retainer.map(i64::from) };
    let after = fm::rate_summary(Some(&view), &client.2).unwrap_or_default();
    let before_s = fm::rate_summary(before.map(|r| r.view()).as_ref(), &client.2).unwrap_or("no rate".into());
    audit(db, "CLIENT_RATE_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&client.0, &client.1)), Some(&format!("{before_s} → {after} · from {}", d_mmm_y(from_d)))).await;
    ok(format!("{}: {after} from {}.", client.1, d_mmm(from_d)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradingBody { trading_name_id: Option<String> }

pub async fn set_trading(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<TradingBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    limit(&me, "trading", 60, 600)?;
    if id.len() > 40 { return Err(ApiError::bad("Client not found")); }
    let c: (String, String, Option<String>) = sqlx::query_as(r#"select id, name, "tradingNameId" from "Client" where id = $1"#).bind(&id).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Client not found"))?;
    let t: Option<(String, String)> = match &b.trading_name_id {
        Some(t) => Some(sqlx::query_as(r#"select id, name from "TradingName" where id = $1 and "archivedAt" is null"#).bind(t.chars().take(40).collect::<String>()).fetch_optional(db).await?
            .ok_or_else(|| ApiError::bad("That trading name no longer exists."))?),
        None => None,
    };
    if c.2 == t.as_ref().map(|t| t.0.clone()) { return ok("No change."); }
    let before = match &c.2 { Some(x) => sqlx::query_scalar::<_, String>(r#"select name from "TradingName" where id = $1"#).bind(x).fetch_optional(db).await?.unwrap_or("removed name".into()), None => "Omnexiar".into() };
    sqlx::query(r#"update "Client" set "tradingNameId" = $2 where id = $1"#).bind(&c.0).bind(t.as_ref().map(|t| &t.0)).execute(db).await?;
    let after = t.map(|t| t.1).unwrap_or("Omnexiar".into());
    audit(db, "CLIENT_TRADING_NAME_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some((&c.0, &c.1)), Some(&format!("{before} → {after}"))).await;
    ok(format!("{} now sees {after}.", c.1))
}

#[derive(Deserialize)]
pub struct ContactIn { name: String, email: String, #[serde(default)] role: String }
#[derive(Deserialize)]
pub struct ContactsBody { people: Vec<ContactIn> }

/// emailsInUse(): emails held by an account that isn't one of this client's own portal users.
async fn emails_in_use(db: &sqlx::PgPool, client_id: &str, emails: &[String]) -> Result<Vec<String>, ApiError> {
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(client_id).fetch_all(db).await?;
    let users: Vec<(String, Option<String>)> = sqlx::query_as(&format!(r#"select lower(email), "clientOrgId" from "User" where lower(email) = any($1) and {NOT_FREE}"#)).bind(emails).fetch_all(db).await?;
    Ok(users.into_iter().filter(|u| u.1.as_ref().is_none_or(|o| !orgs.contains(o))).map(|u| u.0).collect())
}

pub async fn add_contacts(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ContactsBody>) -> ApiResult<Value> {
    let db = &state.db;
    guard(&me)?;
    if b.people.is_empty() { return Err(ApiError::bad("Add at least one person")); }
    if b.people.len() > 20 { return Err(ApiError::bad("Add up to 20 people at a time")); }
    for p in &b.people {
        if p.name.trim().is_empty() { return Err(ApiError::bad("Add a name")); }
        if !valid_email(&p.email.trim().to_lowercase()) || p.email.len() > 160 { return Err(ApiError::bad("Enter a valid email")); }
        if p.name.trim().chars().count() > 80 || p.role.trim().chars().count() > 80 { return Err(ApiError::bad("Invalid input")); }
    }
    let client: (String, String) = sqlx::query_as(r#"select id, name from "Client" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown client"))?;
    let mut have: HashSet<String> = sqlx::query_scalar::<_, String>(r#"select lower(email) from "ClientContact" where "clientId" = $1"#).bind(&client.0).fetch_all(db).await?.into_iter().collect();
    let mut fresh = vec![];
    for p in &b.people {
        let e = p.email.trim().to_lowercase();
        if !have.insert(e.clone()) { continue; }
        fresh.push((p.name.trim().to_string(), e, p.role.trim().to_string()));
    }
    if fresh.is_empty() { return Err(ApiError::bad(if b.people.len() == 1 { "That person already has access" } else { "Everyone listed already has access" })); }
    let emails: Vec<String> = fresh.iter().map(|x| x.1.clone()).collect();
    let taken = emails_in_use(db, &client.0, &emails).await?;
    if !taken.is_empty() {
        return Err(ApiError::bad(format!("{} already {} an Omnexiar account (e.g. a team member). Use a different email for the client portal.", taken.join(", "), if taken.len() == 1 { "has" } else { "have" })));
    }
    for (n, e, r) in &fresh {
        sqlx::query(r#"insert into "ClientContact" (id, "clientId", name, email, role) values ($1, $2, $3, $4, $5)"#)
            .bind(util::new_id()).bind(&client.0).bind(n).bind(e).bind(Some(r).filter(|r| !r.is_empty())).execute(db).await?;
    }
    audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&client.0, &client.1)), Some(&format!("portal access for {}", emails.join(", ")))).await;
    let skipped = b.people.len() - fresh.len();
    ok(format!("{} added to {}{}.", plural(fresh.len(), "person", "people"), client.1, if skipped > 0 { format!(" · {skipped} already had access") } else { String::new() }))
}

// ───────────── Portal invitations for a client (lib/client-invites.ts) ─────────────

pub(crate) fn token_hash() -> (String, String) {
    use base64::Engine;
    use rand::RngCore;
    use sha2::{Digest, Sha256};
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    let hash = Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    (token, hash)
}

/// sendClientInvite: supersedes older open invites for the address; single-use, 7 days.
async fn send_client_invite(db: &sqlx::PgPool, me: &Me, org: &(String, String), email: &str) -> Result<String, ApiError> {
    let (token, hash) = token_hash();
    let now = util::now();
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where email = $1 and "usedAt" is null"#).bind(email).bind(now).execute(db).await?;
    sqlx::query(r#"insert into "Invite" (id, email, role, "clientOrgId", "tokenHash", "invitedById", "expiresAt", "createdAt") values ($1, $2, 'CLIENT', $3, $4, $5, $6, $7)"#)
        .bind(util::new_id()).bind(email).bind(&org.0).bind(&hash).bind(&me.id).bind(now + Duration::days(7)).bind(now).execute(db).await?;
    audit(db, "INVITE_SENT", "PEOPLE", Some((&me.id, &me.name)), Some(("", email)), Some(&format!("as client of {}", org.1))).await;
    let link = format!("{}/register?invite={token}", util::app_url());
    let finance_client: Option<String> = sqlx::query_scalar::<_, Option<String>>(r#"select "financeClientId" from "ClientOrg" where id = $1"#).bind(&org.0).fetch_optional(db).await?.flatten();
    let body = crate::mail::Email::new(format!("Join the {} client portal", org.1)).kicker("Client portal invite").greeting("Hi,")
        .p(format!("{} at {{{{brand}}}} invited you to follow your projects in the client portal.", me.name))
        .p(format!("You'll see only what's shared with {}: project progress, deliverables to approve, contracts to sign, invoices and your shared conversation.", org.1))
        .button("Create your account", link.clone()).after("The link works once and is valid for 7 days.");
    crate::mail::send(db, email, &format!("{} invited you to the {} client portal", me.name, org.1), body, crate::mail::Opts::client(finance_client)).await
        .map_err(|e| ApiError::bad(format!("Couldn't email {email}: {e}")))?;
    Ok(link)
}

async fn ensure_client_org(db: &sqlx::PgPool, client_id: &str, by: &str) -> Result<(String, String), ApiError> {
    if let Some(o) = sqlx::query_as(r#"select id, name from "ClientOrg" where "financeClientId" = $1 limit 1"#).bind(client_id).fetch_optional(db).await? { return Ok(o); }
    let name: String = sqlx::query_scalar(r#"select name from "Client" where id = $1"#).bind(client_id).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown client"))?;
    if let Some((id,)) = sqlx::query_as::<_, (String,)>(r#"select id from "ClientOrg" where name = $1 and "financeClientId" is null limit 1"#).bind(&name).fetch_optional(db).await? {
        sqlx::query(r#"update "ClientOrg" set "financeClientId" = $2 where id = $1"#).bind(&id).bind(client_id).execute(db).await?;
        return Ok((id, name));
    }
    let id = util::new_id();
    sqlx::query(r#"insert into "ClientOrg" (id, name, "createdById", "financeClientId", "createdAt") values ($1, $2, $3, $4, $5)"#).bind(&id).bind(&name).bind(by).bind(client_id).bind(util::now()).execute(db).await?;
    Ok((id, name))
}

const CLIENT_BOARD_COLUMNS: [(&str, &str); 4] = [("To do", "#CCCCCC"), ("In progress", "#6AA8F8"), ("Review", "#FFB547"), ("Done", "#52E08A")];

async fn ensure_client_board(db: &sqlx::PgPool, client_id: &str, org: &(String, String), by: &str) -> Result<Option<String>, ApiError> {
    if let Some(id) = sqlx::query_scalar::<_, String>(r#"select id from "Board" where "clientOrgId" = $1 and "parentBoardId" is null limit 1"#).bind(&org.0).fetch_optional(db).await? { return Ok(Some(id)); }
    let Some((name, billing)) = sqlx::query_as::<_, (String, String)>(r#"select name, "defaultBilling" from "Client" where id = $1"#).bind(client_id).fetch_optional(db).await? else { return Ok(None) };
    let id = util::new_id();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Board" (id, name, client, "clientOrgId", "createdById", color, "createdAt") values ($1, $2, $2, $3, $4, '#6AA8F8', $5)"#).bind(&id).bind(&name).bind(&org.0).bind(by).bind(util::now()).execute(&mut *tx).await?;
    for (i, (n, c)) in CLIENT_BOARD_COLUMNS.iter().enumerate() {
        sqlx::query(r#"insert into "Column" (id, "boardId", name, color, position) values ($1, $2, $3, $4, $5)"#).bind(util::new_id()).bind(&id).bind(n).bind(c).bind(i as i32).execute(&mut *tx).await?;
    }
    sqlx::query(r#"insert into "BoardFinance" ("boardId", "clientId", billing) values ($1, $2, $3)"#).bind(&id).bind(client_id).bind(&billing).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(id))
}

async fn ensure_notes_space(db: &sqlx::PgPool, org: &(String, String), owner: &str, board: Option<&str>) -> Result<(), ApiError> {
    let have: Option<String> = sqlx::query_scalar(r#"select id from "NoteSpace" where "clientOrgId" = $1 and "deletedAt" is null limit 1"#).bind(&org.0).fetch_optional(db).await?;
    if have.is_some() { return Ok(()); }
    let row: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(db).await?;
    let on = row.and_then(|v| serde_json::from_str::<Value>(&v).ok()).map(|m| m["notes"] != json!(false)).unwrap_or(true);
    if !on { return Ok(()); }
    let (sid, now) = (util::new_id(), util::now());
    sqlx::query(r#"insert into "NoteSpace" (id, name, icon, description, "ownerId", access, "isPrivate", "clientShared", "clientOrgId", "clientAccess", "boardId", "createdAt", "updatedAt")
        values ($1, $2, '🤝', $3, $4, 'RESTRICTED', false, true, $5, 'EDIT', $6, $7, $7)"#)
        .bind(&sid).bind(&org.1).bind(format!("Shared with {} — they can read and add notes here.", org.1)).bind(owner).bind(&org.0).bind(board).bind(now).execute(db).await?;
    sqlx::query(r#"insert into "NotePage" (id, "spaceId", title, icon, content, "plainText", "ownerId", "createdById", "updatedById", "boardId", "createdAt", "updatedAt")
        values ($1, $2, 'Welcome', '👋', '[]', '', $3, $3, $3, $4, $5, $5)"#).bind(util::new_id()).bind(&sid).bind(owner).bind(board).bind(now).execute(db).await?;
    Ok(())
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    for ch in name.to_lowercase().chars() { if ch.is_ascii_alphanumeric() { s.push(ch) } else if !s.ends_with('-') { s.push('-') } }
    s.trim_matches('-').chars().take(40).collect::<String>().trim_end_matches('-').to_string()
}

async fn new_channel(db: &sqlx::PgPool, org: &(String, String), name: &str, by: &str) -> Result<String, ApiError> {
    let mut ids: Vec<String> = vec![by.to_string()];
    ids.extend(sqlx::query_scalar::<_, String>(r#"select id from "User" where active and (role = 'ADMIN' or (role = 'CLIENT' and "clientOrgId" = $1))"#).bind(&org.0).fetch_all(db).await?);
    let mut seen = HashSet::new();
    ids.retain(|i| seen.insert(i.clone()));
    let id = util::new_id();
    sqlx::query(r#"insert into "Channel" (id, name, topic, "isPrivate", "isDirect", "clientOrgId", "createdById", "createdAt") values ($1, $2, $3, true, false, $4, $5, $6)"#)
        .bind(&id).bind(name).bind(format!("Shared with {}", org.1)).bind(&org.0).bind(by).bind(util::now()).execute(db).await?;
    for u in ids { sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId") values ($1, $2) on conflict do nothing"#).bind(&id).bind(u).execute(db).await?; }
    Ok(id)
}

async fn ensure_client_channel(db: &sqlx::PgPool, org: &(String, String), by: &str) -> Result<(), ApiError> {
    let have: Option<String> = sqlx::query_scalar(r#"select id from "Channel" where "clientOrgId" = $1 and not "isDirect" limit 1"#).bind(&org.0).fetch_optional(db).await?;
    if have.is_some() { return Ok(()); }
    let base = { let s = slug(&org.1); if s.is_empty() { "client".to_string() } else { s } };
    let mut name = base.clone();
    let mut n = 2;
    while sqlx::query_scalar::<_, String>(r#"select id from "Channel" where name = $1 and not "isDirect" limit 1"#).bind(&name).fetch_optional(db).await?.is_some() {
        let suffix = format!("-{n}");
        name = format!("{}{suffix}", base.chars().take(40 - suffix.len()).collect::<String>());
        n += 1;
    }
    new_channel(db, org, &name, by).await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct InviteBody { emails: Option<Vec<String>>, resend: Option<bool> }

pub async fn invite_people(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<InviteBody>) -> ApiResult<Value> {
    let db = &state.db;
    people_admin(&me)?;
    let id = id40(&id)?;
    if b.emails.as_ref().is_some_and(|e| e.len() > 50 || e.iter().any(|x| !valid_email(&x.trim().to_lowercase()))) { return Err(ApiError::bad("Invalid input")); }
    let want: Option<HashSet<String>> = b.emails.map(|e| e.iter().map(|x| x.trim().to_lowercase()).collect());
    let all: Vec<_> = client_people(db, &id).await?.into_iter().filter(|p| want.as_ref().is_none_or(|w| w.contains(&p.email.to_lowercase()))).collect();
    let in_use: Vec<String> = all.iter().filter(|p| p.state == "IN_USE").map(|p| p.email.clone()).collect();
    let people: Vec<_> = all.iter().filter(|p| p.state == "NOT_INVITED" || (b.resend == Some(true) && p.state == "PENDING")).collect();
    let in_use_txt = if in_use.is_empty() { String::new() } else {
        let one = in_use.len() == 1;
        format!("{} already {} an Omnexiar account (e.g. a team member), so {} can't get a client portal invite. Add {} with a different email.", in_use.join(", "), if one { "has" } else { "have" }, if one { "it" } else { "they" }, if one { "this person" } else { "them" })
    };
    if people.is_empty() { return Err(ApiError::bad(if in_use_txt.is_empty() { "Everyone already has an account or an open invite.".to_string() } else { in_use_txt })); }
    let o = ensure_client_org(db, &id, &me.id).await?;
    let board = ensure_client_board(db, &id, &o, &me.id).await?;
    if let Err(e) = ensure_notes_space(db, &o, &me.id, board.as_deref()).await { eprintln!("[client-invites] notes space failed: {}", e.1); }
    if let Err(e) = ensure_client_channel(db, &o, &me.id).await { eprintln!("[client-invites] client channel failed: {}", e.1); }
    let emails: Vec<String> = people.iter().map(|p| p.email.to_lowercase()).collect();
    let taken: HashSet<String> = sqlx::query_scalar::<_, String>(&format!(r#"select lower(email) from "User" where lower(email) = any($1) and {NOT_FREE}"#)).bind(&emails).fetch_all(db).await?.into_iter().collect();
    let (mut sent, mut links) = (vec![], vec![]);
    for e in emails { if taken.contains(&e) { continue; } links.push(send_client_invite(db, &me, &o, &e).await?); sent.push(e); }
    if sent.is_empty() { return Err(ApiError::bad(if in_use_txt.is_empty() { "Everyone already has an account or an open invite.".to_string() } else { in_use_txt })); }
    let head = if sent.len() == 1 { format!("Invitation sent to {}.", sent[0]) } else { format!("{} invitations sent.", sent.len()) };
    let link = if show_links(db).await { links.first().cloned() } else { None };
    Ok(Json(json!({ "ok": if in_use_txt.is_empty() { head } else { format!("{head} {in_use_txt}") }, "link": link })))
}

#[derive(Deserialize)]
pub struct EmailBody { email: String }

pub async fn remove_person(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<EmailBody>) -> ApiResult<Value> {
    let db = &state.db;
    people_admin(&me)?;
    let e = b.email.trim().to_lowercase();
    if !valid_email(&e) { return Err(ApiError::bad("Invalid input")); }
    let client: (String, String) = sqlx::query_as(r#"select id, name from "Client" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown client"))?;
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(&client.0).fetch_all(db).await?;
    let removed = sqlx::query(r#"delete from "ClientContact" where "clientId" = $1 and lower(email) = $2"#).bind(&client.0).bind(&e).execute(db).await?.rows_affected();
    let users: Vec<(String, String)> = sqlx::query_as(r#"update "User" set active = false, "sessionVersion" = "sessionVersion" + 1 where role = 'CLIENT' and "clientOrgId" = any($1) and lower(email) = $2 and active returning id, name"#)
        .bind(&orgs).bind(&e).fetch_all(db).await?;
    for u in &users { audit(db, "USER_DEACTIVATED", "PEOPLE", Some((&me.id, &me.name)), Some((&u.0, &u.1)), Some("client portal user")).await; }
    let revoked = sqlx::query(r#"update "Invite" set "expiresAt" = $3 where lower(email) = $2 and role = 'CLIENT' and "usedAt" is null and "clientOrgId" = any($1) and "expiresAt" > $3"#)
        .bind(&orgs).bind(&e).bind(util::now()).execute(db).await?.rows_affected();
    if revoked > 0 { audit(db, "INVITE_REVOKED", "PEOPLE", Some((&me.id, &me.name)), Some(("", &e)), None).await; }
    if removed > 0 { audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&client.0, &client.1)), Some(&format!("removed {e}"))).await; }
    ok(format!("{e} removed from {}.", client.1))
}

// ───────────── Set up / delete ─────────────

pub async fn setup_org(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    guard(&me)?;
    let o: (String, String, Option<String>) = sqlx::query_as(r#"select id, name, "financeClientId" from "ClientOrg" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown organisation"))?;
    if let Some(f) = &o.2 {
        if sqlx::query_scalar::<_, String>(r#"select id from "Client" where id = $1"#).bind(f).fetch_optional(db).await?.is_some() { return Ok(Json(json!({ "ok": format!("{} is already a client.", o.1), "id": f }))); }
    }
    let name = { let n: String = o.1.trim().chars().take(80).collect(); if n.is_empty() { "New client".to_string() } else { n } };
    let existing: Option<String> = sqlx::query_scalar(r#"select id from "Client" where name = $1"#).bind(&name).fetch_optional(db).await?;
    if let Some(ex) = &existing {
        let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "ClientOrg" where "financeClientId" = $1 and id <> $2"#).bind(ex).bind(&o.0).fetch_one(db).await?;
        if n > 0 { return Err(ApiError::bad(format!("A client called {name} is already linked to another portal. Rename one of them first."))); }
    }
    let cid = match existing { Some(x) => x, None => {
        let nid = util::new_id();
        sqlx::query(r#"insert into "Client" (id, name, "tradingNameId", "createdAt") values ($1, $2, null, $3)"#).bind(&nid).bind(&name).bind(util::now()).execute(db).await?;
        nid
    } };
    sqlx::query(r#"update "ClientOrg" set "financeClientId" = $2 where id = $1"#).bind(&o.0).bind(&cid).execute(db).await?;
    audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&cid, &name)), Some(&format!("set up from the {} portal", o.1))).await;
    Ok(Json(json!({ "ok": format!("{name} is now a client."), "id": cid })))
}

async fn org_emails(db: &sqlx::PgPool, orgs: &[String]) -> Result<Vec<String>, ApiError> {
    Ok(sqlx::query_scalar(r#"select lower(email) from "User" where "clientOrgId" = any($1)"#).bind(orgs).fetch_all(db).await?)
}
async fn org_counts(db: &sqlx::PgPool, orgs: &[String]) -> Result<(i64, i64), ApiError> {
    if orgs.is_empty() { return Ok((0, 0)); }
    let users: Vec<String> = sqlx::query_scalar(r#"select id from "User" where "clientOrgId" = any($1)"#).bind(orgs).fetch_all(db).await?;
    let (chats,): (i64,) = sqlx::query_as(r#"select count(*) from "Channel" c where c."clientOrgId" = any($1) or (c."isDirect" and exists (select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = any($2)))"#)
        .bind(orgs).bind(&users).fetch_one(db).await?;
    Ok((chats, users.len() as i64))
}
async fn client_contract_ids(db: &sqlx::PgPool, cid: &str) -> Result<Vec<String>, ApiError> {
    let mut emails: Vec<String> = sqlx::query_scalar(r#"select lower(email) from "ClientContact" where "clientId" = $1"#).bind(cid).fetch_all(db).await?;
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(cid).fetch_all(db).await?;
    emails.extend(org_emails(db, &orgs).await?);
    Ok(sqlx::query_scalar(r#"select c.id from "Contract" c where c.id in (select "contractId" from "BoardFinance" where "clientId" = $1 and "contractId" is not null)
        or exists (select 1 from "Signer" s where s."contractId" = c.id and lower(s.email) = any($2))"#).bind(cid).bind(&emails).fetch_all(db).await?)
}
async fn org_contract_ids(db: &sqlx::PgPool, org: &str) -> Result<Vec<String>, ApiError> {
    let emails = org_emails(db, &[org.to_string()]).await?;
    if emails.is_empty() { return Ok(vec![]); }
    Ok(sqlx::query_scalar(r#"select c.id from "Contract" c where exists (select 1 from "Signer" s where s."contractId" = c.id and lower(s.email) = any($1))"#).bind(&emails).fetch_all(db).await?)
}

pub async fn delete_preview(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    let id = id40(&id)?;
    let inv: Vec<(String, i64)> = sqlx::query_as(r#"select status, count(*) from "Invoice" where "clientId" = $1 group by status"#).bind(&id).fetch_all(db).await?;
    let n = |st: &[&str]| inv.iter().filter(|i| st.contains(&i.0.as_str())).map(|i| i.1).sum::<i64>();
    let contracts = client_contract_ids(db, &id).await?.len();
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(&id).fetch_all(db).await?;
    let (chats, people) = org_counts(db, &orgs).await?;
    Ok(Json(json!({ "drafts": n(&["DRAFT"]), "issued": n(&["SENT", "PAID", "VOID"]), "contracts": contracts, "chats": chats, "people": people })))
}
pub async fn org_delete_preview(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    let id = id40(&id)?;
    let (chats, people) = org_counts(db, std::slice::from_ref(&id)).await?;
    let contracts = org_contract_ids(db, &id).await?.len();
    Ok(Json(json!({ "drafts": 0, "issued": 0, "contracts": contracts, "chats": chats, "people": people })))
}

/// deleteOrgsTx: the organisations' chats, invites, board sharing and saved-report sharing go; their people are signed out for good.
async fn delete_orgs_tx(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, orgs: &[String]) -> Result<i64, ApiError> {
    if orgs.is_empty() { return Ok(0); }
    let users: Vec<String> = sqlx::query_scalar(r#"select id from "User" where "clientOrgId" = any($1)"#).bind(orgs).fetch_all(&mut **tx).await?;
    let channels: Vec<String> = sqlx::query_scalar(r#"select c.id from "Channel" c where c."clientOrgId" = any($1) or (c."isDirect" and exists (select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = any($2)))"#)
        .bind(orgs).bind(&users).fetch_all(&mut **tx).await?;
    if !channels.is_empty() { sqlx::query(r#"delete from "Channel" where id = any($1)"#).bind(&channels).execute(&mut **tx).await?; }
    sqlx::query(r#"update "Board" set "clientOrgId" = null where "clientOrgId" = any($1)"#).bind(orgs).execute(&mut **tx).await?;
    sqlx::query(r#"delete from "Invite" where "clientOrgId" = any($1)"#).bind(orgs).execute(&mut **tx).await?;
    sqlx::query(r#"update "SavedReport" set "clientOrgId" = null, "sharedAt" = null where "clientOrgId" = any($1)"#).bind(orgs).execute(&mut **tx).await?;
    if !users.is_empty() { sqlx::query(r#"update "User" set active = false, "clientOrgId" = null, "sessionVersion" = "sessionVersion" + 1 where id = any($1)"#).bind(&users).execute(&mut **tx).await?; }
    sqlx::query(r#"delete from "ClientOrg" where id = any($1)"#).bind(orgs).execute(&mut **tx).await?;
    Ok(channels.len() as i64)
}
async fn delete_contracts(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, ids: &[String]) -> Result<(), ApiError> {
    if ids.is_empty() { return Ok(()); }
    sqlx::query(r#"update "BoardFinance" set "contractId" = null where "contractId" = any($1)"#).bind(ids).execute(&mut **tx).await?;
    sqlx::query(r#"delete from "Contract" where id = any($1)"#).bind(ids).execute(&mut **tx).await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct NameBody { name: String }
fn s_(n: i64, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }

pub async fn delete_client(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<NameBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    limit(&me, "client", 20, 60)?;
    let c: (String, String) = sqlx::query_as(r#"select id, name from "Client" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown client"))?;
    if b.name.trim() != c.1 { return Err(ApiError::bad(format!("Type the client's name exactly ({}) to delete it.", c.1))); }
    let contracts = client_contract_ids(db, &c.0).await?;
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(&c.0).fetch_all(db).await?;
    let mut tx = db.begin().await?;
    let invoices: Vec<String> = sqlx::query_scalar(r#"select id from "Invoice" where "clientId" = $1"#).bind(&c.0).fetch_all(&mut *tx).await?;
    if !invoices.is_empty() {
        sqlx::query(r#"update "Milestone" set "invoiceId" = null where "invoiceId" = any($1)"#).bind(&invoices).execute(&mut *tx).await?;
        sqlx::query(r#"update "WisePayment" set "invoiceId" = null where "invoiceId" = any($1)"#).bind(&invoices).execute(&mut *tx).await?;
        sqlx::query(r#"delete from "Invoice" where id = any($1)"#).bind(&invoices).execute(&mut *tx).await?;
    }
    delete_contracts(&mut tx, &contracts).await?;
    let chats = delete_orgs_tx(&mut tx, &orgs).await?;
    sqlx::query(r#"delete from "Client" where id = $1"#).bind(&c.0).execute(&mut *tx).await?;
    tx.commit().await?;
    let (ni, nc) = (invoices.len() as i64, contracts.len() as i64);
    audit(db, "CLIENT_DELETED", "MONEY", Some((&me.id, &me.name)), Some((&c.0, &c.1)), Some(&format!("with {ni} invoices, {nc} contracts and {chats} chats"))).await;
    ok(format!("{} deleted, with {}, {} and {}.", c.1, s_(ni, "invoice", "invoices"), s_(nc, "contract", "contracts"), s_(chats, "chat", "chats")))
}

pub async fn delete_org(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<NameBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    limit(&me, "client", 20, 60)?;
    let o: (String, String) = sqlx::query_as(r#"select id, name from "ClientOrg" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Unknown organisation"))?;
    if b.name.trim() != o.1 { return Err(ApiError::bad(format!("Type the name exactly ({}) to delete it.", o.1))); }
    let contracts = org_contract_ids(db, &o.0).await?;
    let mut tx = db.begin().await?;
    delete_contracts(&mut tx, &contracts).await?;
    let chats = delete_orgs_tx(&mut tx, std::slice::from_ref(&o.0)).await?;
    tx.commit().await?;
    let nc = contracts.len() as i64;
    audit(db, "CLIENT_DELETED", "MONEY", Some((&me.id, &me.name)), Some((&o.0, &o.1)), Some(&format!("portal organisation, with {nc} contracts and {chats} chats"))).await;
    ok(format!("{} deleted, with {} and {}.", o.1, s_(nc, "contract", "contracts"), s_(chats, "chat", "chats")))
}

// ───────────── Portal settings (ClientsAdmin) ─────────────

pub async fn create_org(State(state): State<Shared>, me: Me, Json(b): Json<NameBody>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let name = b.name.trim().to_string();
    if name.chars().count() < 2 { return Err(ApiError::bad("Name too short")); }
    if name.chars().count() > 80 { return Err(ApiError::bad("Invalid input")); }
    if sqlx::query_scalar::<_, String>(r#"select id from "ClientOrg" where name = $1"#).bind(&name).fetch_optional(db).await?.is_some() { return Err(ApiError::bad("A client with this name already exists.")); }
    let id = util::new_id();
    sqlx::query(r#"insert into "ClientOrg" (id, name, "createdById", "createdAt") values ($1, $2, $3, $4)"#).bind(&id).bind(&name).bind(&me.id).bind(util::now()).execute(db).await?;
    audit(db, "CLIENT_ORG_CREATED", "PEOPLE", Some((&me.id, &me.name)), Some((&id, &name)), None).await;
    ok(format!("{name} added. Share a board and invite their people next."))
}

pub async fn org_invite(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<EmailBody>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let o = org(db, &id).await?;
    let email = b.email.trim().to_lowercase();
    if !valid_email(&email) { return Err(ApiError::bad("Enter a valid email")); }
    if sqlx::query_scalar::<_, String>(&format!(r#"select id from "User" where lower(email) = $1 and {NOT_FREE}"#)).bind(&email).fetch_optional(db).await?.is_some() {
        return Err(ApiError::bad("That person already has an account."));
    }
    let link = send_client_invite(db, &me, &o, &email).await?;
    let link = if show_links(db).await { Some(link) } else { None };
    Ok(Json(json!({ "ok": format!("Invitation sent to {email}."), "link": link })))
}

#[derive(Deserialize)]
pub struct ShareBody { #[serde(rename = "clientOrgId")] client_org_id: Option<String> }

pub async fn share_board(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ShareBody>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let board: (String, String, Option<String>, Option<String>) = sqlx::query_as(r#"select id, name, "clientOrgId", "parentBoardId" from "Board" where id = $1"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Board not found"))?;
    let o = match &b.client_org_id { Some(x) => Some(org(db, x).await?), None => None };
    if board.3.is_some() && o.is_some() { return Err(ApiError::bad("Boards are shared with their project.")); }
    if let (Some(o), Some(cur)) = (&o, &board.2) { if cur != &o.0 { return Err(ApiError::bad("This board is already shared with another client. Unshare it first.")); } }
    sqlx::query(r#"update "Board" set "clientOrgId" = $2 where id = $1"#).bind(&board.0).bind(o.as_ref().map(|o| &o.0)).execute(db).await?;
    if o.is_none() { sqlx::query(r#"update "Task" set "clientReviewSince" = null where "boardId" = $1 and "clientReviewSince" is not null"#).bind(&board.0).execute(db).await?; }
    let detail = match &o { Some(o) => format!("board shared with {}", o.1), None => "board unshared".into() };
    audit(db, "CLIENT_SHARING_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&board.0, &board.1)), Some(&detail)).await;
    ok(if o.is_some() { "Board shared".to_string() } else { format!("{} is no longer shared", board.1) })
}

pub async fn create_channel(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<NameBody>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let o = org(db, &id).await?;
    let name = b.name.trim().to_lowercase();
    if name.chars().count() < 2 { return Err(ApiError::bad("Name too short")); }
    let first_ok = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if name.len() > 40 || !first_ok || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') { return Err(ApiError::bad("Use lowercase letters, numbers and dashes")); }
    if sqlx::query_scalar::<_, String>(r#"select id from "Channel" where name = $1 and not "isDirect" limit 1"#).bind(&name).fetch_optional(db).await?.is_some() { return Err(ApiError::bad("A channel with this name already exists.")); }
    new_channel(db, &o, &name, &me.id).await?;
    audit(db, "CLIENT_SHARING_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some(("", &format!("#{name}"))), Some(&format!("channel shared with {}", o.1))).await;
    ok(format!("#{name} is shared with {}.", o.1))
}

#[derive(Deserialize)]
pub struct ApprovalBody { #[serde(rename = "taskId")] task_id: String, note: Option<String> }

pub async fn send_for_approval(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ApprovalBody>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let o = org(db, &id).await?;
    let note = b.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 120) { return Err(ApiError::bad("Invalid input")); }
    let r = sqlx::query(r#"update "Task" t set "clientReviewSince" = $3, "clientNote" = $4 from "Board" b left join "Board" p on p.id = b."parentBoardId"
        where t.id = $1 and b.id = t."boardId" and not t."clientHidden" and t."archivedAt" is null and (b."clientOrgId" = $2 or p."clientOrgId" = $2)"#)
        .bind(id40(&b.task_id)?).bind(&o.0).bind(util::now()).bind(&note).execute(db).await?;
    if r.rows_affected() != 1 { return Err(ApiError::bad("Pick a task from a board shared with this client.")); }
    ok(format!("Sent to {} for approval.", o.1))
}

pub async fn withdraw_approval(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    client_admin(&me)?;
    sqlx::query(r#"update "Task" set "clientReviewSince" = null where id = $1"#).bind(id40(&id)?).execute(&state.db).await?;
    ok("Withdrawn")
}

#[derive(Deserialize)]
pub struct BodyText { body: String }

pub async fn post_update(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<BodyText>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let o = org(db, &id).await?;
    let body = b.body.trim().to_string();
    if body.chars().count() < 3 { return Err(ApiError::bad("Write a short update")); }
    if body.chars().count() > 200 { return Err(ApiError::bad("Invalid input")); }
    sqlx::query(r#"insert into "ClientUpdate" (id, "clientOrgId", body, "createdById", "createdAt") values ($1, $2, $3, $4, $5)"#).bind(util::new_id()).bind(&o.0).bind(&body).bind(&me.id).bind(util::now()).execute(db).await?;
    ok(format!("Update posted to {}.", o.1))
}

#[derive(Deserialize)]
pub struct ActiveBody { active: bool }

pub async fn set_access(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ActiveBody>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let o = org(db, &id).await?;
    sqlx::query(r#"update "ClientOrg" set "accessEndsAt" = $2 where id = $1"#).bind(&o.0).bind(if b.active { None } else { Some(util::now()) }).execute(db).await?;
    if !b.active { sqlx::query(r#"update "User" set "sessionVersion" = "sessionVersion" + 1 where "clientOrgId" = $1"#).bind(&o.0).execute(db).await?; }
    audit(db, "CLIENT_ACCESS_CHANGED", "SECURITY", Some((&me.id, &me.name)), Some((&o.0, &o.1)), Some(if b.active { "portal access restored" } else { "portal access ended" })).await;
    ok(if b.active { "Access restored" } else { "Access ended — everyone was signed out" })
}

pub async fn remove_user(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let u: (String, String) = sqlx::query_as(r#"update "User" set active = false, "sessionVersion" = "sessionVersion" + 1 where id = $1 and role = 'CLIENT' returning id, name"#)
        .bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Person not found"))?;
    audit(db, "USER_DEACTIVATED", "PEOPLE", Some((&me.id, &me.name)), Some((&u.0, &u.1)), Some("client portal user")).await;
    ok(format!("{} removed", u.1))
}

pub async fn revoke_invite(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    client_admin(&me)?;
    let inv: (String, String, Option<NaiveDateTime>) = sqlx::query_as(r#"select id, email, "usedAt" from "Invite" where id = $1 and role = 'CLIENT'"#).bind(id40(&id)?).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Invitation not found"))?;
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where id = $1 and "usedAt" is null"#).bind(&inv.0).bind(util::now()).execute(db).await?;
    if inv.2.is_none() { audit(db, "INVITE_REVOKED", "PEOPLE", Some((&me.id, &me.name)), Some(("", &inv.1)), None).await; }
    ok("Invitation revoked")
}

#[derive(Deserialize)]
pub struct LinkBody { #[serde(rename = "financeClientId")] finance_client_id: Option<String> }

pub async fn link_finance(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<LinkBody>) -> ApiResult<Value> {
    let db = &state.db;
    pay_only(&me)?;
    let o = org(db, &id).await?;
    let fid = match b.finance_client_id.filter(|f| !f.is_empty()) { Some(f) => Some(id40(&f)?), None => None };
    if let Some(f) = &fid {
        if sqlx::query_scalar::<_, String>(r#"select id from "Client" where id = $1"#).bind(f).fetch_optional(db).await?.is_none() { return Err(ApiError::bad("Finance client not found")); }
        if sqlx::query_scalar::<_, String>(r#"select id from "ClientOrg" where "financeClientId" = $1 and id <> $2"#).bind(f).bind(&o.0).fetch_optional(db).await?.is_some() {
            return Err(ApiError::bad("That finance client is already linked to another organisation"));
        }
    }
    sqlx::query(r#"update "ClientOrg" set "financeClientId" = $2 where id = $1"#).bind(&o.0).bind(&fid).execute(db).await?;
    let detail = fid.as_ref().map(|f| format!("invoices of finance client {f}")).unwrap_or("unlinked".into());
    audit(db, "CLIENT_FINANCE_LINKED", "SECURITY", Some((&me.id, &me.name)), Some((&o.0, &o.1)), Some(&detail)).await;
    let _ = ld;
    ok(if fid.is_some() { "Invoices linked" } else { "Invoices unlinked" })
}
