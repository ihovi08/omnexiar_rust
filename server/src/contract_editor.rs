//! Contracts, part 2a: the contract editor (src/app/(app)/contracts/new/page.tsx, [id]/edit/page.tsx,
//! components/contracts/ContractEditor.tsx), saveContract, the client picker data (ContractClientCard, with "New client"
//! from lib/actions/finance.ts saveClient + addClientContacts), suggestContractTradingName and raiseChangeRequest
//! (lib/contracts/scope.ts). A child of `contracts`, so it shares its private helpers.
//! Not here yet: uploading a logo or page template (they are checked and rebuilt as PNG / PDF: part 3); new contracts
//! take the template's or the workspace's files as before, and edits keep the draft's.
use super::*;
use crate::contract_text::{compose_template, email_ok, fill_variables, fmt_due, input_variables, money, normalize_terms, payment_terms_label, Terms, CURRENCIES};

// ───────────── Templates the editor starts from (lib/contracts/simple-template.ts) ─────────────

pub const SIMPLE_TEMPLATE_NAME: &str = "Simple agreement";
pub const SIMPLE_BODY: &str = "# Services Agreement

## Services
The Provider will provide the services in Schedule 1 (\"the Services\") with reasonable skill and care, and keep the Client updated on progress.

## Fees and payment
The Client will pay the fees in Schedule 1, plus VAT, on the payment terms set out there.

## Changes
Any change to the Services is agreed in writing, including its cost and timing, before the work starts.

## Ownership
Once paid in full, the Client owns the work made for it under this agreement. The Provider keeps its own tools and know-how.

## Confidentiality
Each party keeps the other's confidential information secret and uses it only to perform this agreement.

## Liability
Each party's total liability is capped at the fees paid in the 12 months before the claim. Nothing limits liability that the law does not allow to be limited.

## Ending the agreement
Either party may end this agreement with 30 days' written notice. The Client pays for work done up to the end date.

## Law
This agreement is governed by the law of England and Wales.";

const LEGACY_SIMPLE_BODY: &str = "# Services Agreement

## Services
The Provider will provide the services in Schedule 1 (\"the Services\") with reasonable skill and care, and keep the Client updated on progress.

## Fees and payment
The Client will pay the fees in Schedule 1, plus VAT, as each milestone is delivered. Invoices are due within 30 days.

## Changes
Any change to the Services is agreed in writing, including its cost and timing, before the work starts.

## Ownership
Once paid in full, the Client owns the work made for it under this agreement. The Provider keeps its own tools and know-how.

## Confidentiality
Each party keeps the other's confidential information secret and uses it only to perform this agreement.

## Liability
Each party's total liability is capped at the fees paid in the 12 months before the claim. Nothing limits liability that the law does not allow to be limited.

## Ending the agreement
Either party may end this agreement with 30 days' written notice. The Client pays for work done up to the end date.

## Law
This agreement is governed by the law of England and Wales.

## Schedule 1 · Services and milestones
- Discovery and design | {{milestone1.date}} | {{milestone1.fee}}
- Build and integrations | {{milestone2.date}} | {{milestone2.fee}}
- Launch and handover | {{milestone3.date}} | {{milestone3.fee}}
Scope: {{scope}}";

/// Used when there is no template at all (new/page.tsx TEMPLATE).
const FALLBACK_BODY: &str = "# Services Agreement

This Services Agreement (\"Agreement\") is made between ROMBI PIXEL LTD (\"Provider\"), and the Client named below.

## 1. Services
The Provider will deliver the services described in the attached statement of work.

## 2. Fees and payment
Fees are fixed as agreed in the statement of work and are payable within 30 days of invoice.

## 3. Confidentiality
Each party will keep the other party's confidential information secret and use it only to perform this Agreement.

## 4. Data protection
Each party will comply with the UK GDPR and the Data Protection Act 2018.

## 5. Governing law
This Agreement is governed by the laws of England and Wales.";

/// ensureSimpleTemplate: the built-in template exists once (a deleted one isn't brought back).
pub(crate) async fn ensure_simple_template(db: &sqlx::PgPool, user_id: &str) -> Result<String, ApiError> {
    let existing: Option<(String, String, Option<String>)> = sqlx::query_as(r#"select id, body, kind from "ContractTemplate" where "builtIn" = 'SIMPLE' limit 1"#).fetch_optional(db).await?;
    if let Some((id, body, kind)) = existing {
        let upgrade = body == LEGACY_SIMPLE_BODY;
        if upgrade || kind.is_none() {
            sqlx::query(r#"update "ContractTemplate" set body = case when $2 then $3 else body end, kind = coalesce(kind, 'MILESTONES') where id = $1"#)
                .bind(&id).bind(upgrade).bind(SIMPLE_BODY).execute(db).await?;
        }
        return Ok(id);
    }
    let has_default: i64 = sqlx::query_scalar(r#"select count(*) from "ContractTemplate" where "isDefault" and "deletedAt" is null"#).fetch_one(db).await?;
    let id = util::new_id();
    let now = util::now();
    sqlx::query(r#"insert into "ContractTemplate" (id, name, body, status, "publishedAt", "publishedById", "createdById", layout, "builtIn", "isDefault", kind, "createdAt", "updatedAt")
                   values ($1, $2, $3, 'PUBLISHED', $4, $5, $5, 'SIMPLE', 'SIMPLE', $6, 'MILESTONES', $4, $4)"#)
        .bind(&id).bind(SIMPLE_TEMPLATE_NAME).bind(SIMPLE_BODY).bind(now).bind(user_id).bind(has_default == 0).execute(db).await?;
    Ok(id)
}

#[derive(sqlx::FromRow)]
pub(crate) struct Tpl {
    pub id: String, pub name: String, pub body: String, pub version: i32, pub layout: Option<String>, pub kind: Option<String>,
    #[sqlx(rename = "brandLogoKey")] pub logo_key: Option<String>, #[sqlx(rename = "brandLogoName")] pub logo_name: Option<String>,
    #[sqlx(rename = "brandLetterheadKey")] pub letter_key: Option<String>, #[sqlx(rename = "brandLetterheadName")] pub letter_name: Option<String>,
}
const TPL_SQL: &str = r#"select id, name, body, version, layout, kind, "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName" from "ContractTemplate""#;

/// The template's live (not archived) library clauses, in order: (title, body).
pub(crate) async fn template_clauses(db: &sqlx::PgPool, template_id: &str) -> Result<Vec<(String, String)>, ApiError> {
    Ok(sqlx::query_as(r#"select c.title, c.body from "TemplateClause" tc join "ContractClause" c on c.id = tc."clauseId" where tc."templateId" = $1 and c."archivedAt" is null order by tc."order""#)
        .bind(template_id).fetch_all(db).await?)
}

/// Branding files as stored: (logo key, logo name, letterhead key, letterhead name), checked keys only.
pub(crate) type Files = (Option<String>, Option<String>, Option<String>, Option<String>);
pub(crate) fn files_of(logo: &Option<String>, logo_name: &Option<String>, letter: &Option<String>, letter_name: &Option<String>) -> Files {
    let l = logo.clone().filter(|k| key_ok(k));
    let p = letter.clone().filter(|k| key_ok(k));
    let ln = l.as_ref().map(|_| logo_name.clone().unwrap_or("logo.png".into()));
    let pn = p.as_ref().map(|_| letter_name.clone().unwrap_or("letterhead.pdf".into()));
    (l, ln, p, pn)
}
pub(crate) fn has_files(f: &Files) -> bool { f.0.is_some() || f.2.is_some() }
/// toView(): signed references the browser can send back (branding.rs).
pub(crate) fn files_view(secret: &[u8], f: &Files) -> Value { super::branding::files_view(secret, f) }

/// getWorkspaceBranding(): Settings → contract branding (WorkspaceSetting "contractBranding").
pub(crate) async fn workspace_files(db: &sqlx::PgPool) -> Result<Files, ApiError> {
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'contractBranding'"#).fetch_optional(db).await?;
    let v: Value = raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or(Value::Null);
    let f = |k: &str| -> (Option<String>, Option<String>) {
        let key = v[k]["key"].as_str().filter(|x| key_ok(x)).map(String::from);
        let name = key.as_ref().and_then(|_| v[k]["name"].as_str().map(|n| n.chars().take(120).collect()));
        (key, name)
    };
    let ((a, b), (c, d)) = (f("logo"), f("letterhead"));
    Ok((a, b, c, d))
}

pub(crate) async fn company_name(db: &sqlx::PgPool) -> Result<String, ApiError> {
    Ok(sqlx::query_scalar::<_, String>(r#"select name from "Company" where id = 'company'"#).fetch_optional(db).await?.unwrap_or_default())
}

/// fmtDate(new Date()) in en-GB: "19 Dec 2026".
pub(crate) fn today_label() -> String { fmt_due(&Local::now().date_naive().format("%Y-%m-%d").to_string()) }

async fn folder_paths(db: &sqlx::PgPool) -> Result<Vec<Value>, ApiError> {
    let (flat, by) = build_tree(folder_rows(db).await?);
    Ok(flat.iter().map(|id| json!({ "id": id, "path": by[id].path })).collect())
}

// ───────────── Clients (client-status.ts, finance-rates.ts) ─────────────

/// The billing rate in force now: (mode, hourly, fixed, fixedPer, milestones json, retainer).
type Rate = (String, Option<i32>, Option<i32>, Option<String>, Option<String>, Option<i32>);
async fn current_rate(db: &sqlx::PgPool, client_id: &str) -> Result<Option<Rate>, ApiError> {
    Ok(sqlx::query_as(r#"select mode, "hourlyRateCents", "fixedPriceCents", "fixedPer", milestones, "retainerCents" from "ClientBillingRate"
                         where "clientId" = $1 and "appliesFrom" <= $2 order by "appliesFrom" desc, "createdAt" desc limit 1"#)
        .bind(client_id).bind(util::now()).fetch_optional(db).await?)
}
/// rateShort(): "£95/h", "3 milestones · £12,000", "£3,000/month", "£3,000 per project".
fn rate_short(r: &Rate, currency: &str) -> Option<String> {
    let m = |c: i32| money(c as i64, currency);
    match r.0.as_str() {
        "HOURLY" => r.1.map(|c| format!("{}/h", m(c))),
        "MILESTONES" => {
            let ms: Vec<Value> = r.4.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
            if ms.is_empty() { return None; }
            let total: i64 = ms.iter().map(|x| x["feeCents"].as_i64().unwrap_or(0)).sum();
            Some(format!("{} {} · {}", ms.len(), if ms.len() == 1 { "milestone" } else { "milestones" }, money(total, currency)))
        }
        "RETAINER" => r.5.map(|c| format!("{}/month", m(c))),
        _ => r.2.map(|c| format!("{} per {}", m(c), if r.3.as_deref() == Some("PERIOD") { "pay period" } else { "project" })),
    }
}

/// clientOnboarding() status: Overdue, Active, Contract sent or Draft.
async fn client_status(db: &sqlx::PgPool, client_id: &str, emails: &[String]) -> Result<&'static str, ApiError> {
    let (overdue, invoices): (bool, i64) = sqlx::query_as(r#"select coalesce(bool_or(status = 'SENT' and "dueDate" < $2), false), count(*) from "Invoice" where "clientId" = $1 and status in ('SENT', 'PAID')"#)
        .bind(client_id).bind(Local::now().date_naive().and_hms_opt(0, 0, 0).unwrap()).fetch_one(db).await?;
    if overdue { return Ok("Overdue"); }
    let statuses: Vec<String> = sqlx::query_scalar(
        r#"select c.status from "Contract" c where c.status <> 'VOIDED' and (c.id in (select "contractId" from "BoardFinance" where "clientId" = $1 and "contractId" is not null)
           or exists (select 1 from "Signer" s where s."contractId" = c.id and lower(s.email) = any($2)))"#,
    ).bind(client_id).bind(emails).fetch_all(db).await?;
    Ok(if statuses.iter().any(|s| s == "COMPLETED") || invoices > 0 { "Active" } else if statuses.iter().any(|s| s == "SENT") { "Contract sent" } else { "Draft" })
}

/// Every client with its people (contacts, then portal users), onboarding status and how it's billed.
async fn client_options(db: &sqlx::PgPool) -> Result<Vec<Value>, ApiError> {
    let clients: Vec<(String, String, String, i32)> = sqlx::query_as(r#"select id, name, currency, "paymentTermsDays" from "Client" order by name"#).fetch_all(db).await?;
    let mut out = vec![];
    for (id, name, currency, days) in clients {
        let mut people: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select name, lower(email), role from "ClientContact" where "clientId" = $1 order by name"#).bind(&id).fetch_all(db).await?;
        let portal: Vec<(String, String, Option<String>)> = sqlx::query_as(
            r#"select u.name, lower(u.email), u.title from "User" u join "ClientOrg" o on o.id = u."clientOrgId" where o."financeClientId" = $1 and u.active order by u.name"#,
        ).bind(&id).fetch_all(db).await?;
        for p in portal { if !people.iter().any(|x| x.1 == p.1) { people.push(p); } }
        let emails: Vec<String> = people.iter().map(|p| p.1.clone()).collect();
        let status = client_status(db, &id, &emails).await?;
        let rate = current_rate(db, &id).await?.and_then(|r| rate_short(&r, &currency));
        let n = people.len();
        let detail = [rate, Some(if days > 0 { format!("{days} days") } else { "due on receipt".into() }), Some(format!("{n} {}", if n == 1 { "person" } else { "people" }))]
            .into_iter().flatten().collect::<Vec<_>>().join(" · ");
        out.push(json!({ "id": id, "name": name, "status": status, "detail": detail,
            "people": people.iter().map(|p| json!({ "name": p.0, "email": p.1, "role": p.2 })).collect::<Vec<_>>() }));
    }
    Ok(out)
}

/// tradingEditorData(): Omnexiar first, then the live trading names, with their logo file names.
async fn trading_data(db: &sqlx::PgPool) -> Result<Value, ApiError> {
    let rows: Vec<(String, String, String, String, Option<String>, Option<String>, bool)> = sqlx::query_as(
        r#"select id, name, kind, "fromAddress", "logoKey", "logoName", "isDefault" from "TradingName" where "archivedAt" is null order by position, "createdAt""#,
    ).fetch_all(db).await?;
    let mut options = vec![json!({ "id": null, "name": "Omnexiar", "kind": "OMNEXIAR", "fromAddress": "no-reply@omnexiar.com", "logoName": null })];
    options.extend(rows.iter().map(|r| json!({ "id": r.0, "name": r.1, "kind": if r.2 == "LEGAL" { "LEGAL" } else { "TRADING" }, "fromAddress": r.3,
        "logoName": r.4.as_ref().map(|_| r.5.clone().unwrap_or("logo.png".into())) })));
    Ok(json!({ "options": options, "defaultId": rows.iter().find(|r| r.6).map(|r| r.0.clone()) }))
}

// ───────────── Editor data ─────────────

#[derive(Deserialize)]
pub struct NewQ { template: Option<String>, folder: Option<String>, client: Option<String> }

/// New contract: the chosen template (or the workspace default), the client picker and everything the editor needs.
pub async fn new_data(State(state): State<Shared>, me: Me, Query(q): Query<NewQ>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "create contracts")?;
    ensure_simple_template(db, &me.id).await?;
    let picked: Option<Tpl> = match q.template.as_deref().filter(|t| t.len() <= 40) {
        Some(t) => sqlx::query_as(&format!(r#"{TPL_SQL} where id = $1 and "deletedAt" is null and status = 'PUBLISHED'"#)).bind(t).fetch_optional(db).await?,
        None => None,
    };
    let fallback: Option<Tpl> = if picked.is_some() { None } else {
        sqlx::query_as(&format!(r#"{TPL_SQL} where "isDefault" and "deletedAt" is null and status = 'PUBLISHED' limit 1"#)).fetch_optional(db).await?
    };
    let chosen = picked.as_ref().or(fallback.as_ref());
    let mut templates: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "ContractTemplate" where "deletedAt" is null and status = 'PUBLISHED' order by "isDefault" desc, name"#).fetch_all(db).await?;
    if let Some(c) = chosen { if !templates.iter().any(|t| t.0 == c.id) { templates.insert(0, (c.id.clone(), c.name.clone())); } }
    let simple = chosen.is_some_and(|c| c.layout.as_deref() == Some("SIMPLE"));
    let tpl_files = chosen.map(|c| files_of(&c.logo_key, &c.logo_name, &c.letter_key, &c.letter_name));
    let locked = tpl_files.as_ref().is_some_and(has_files);
    let files = if locked { tpl_files.unwrap() } else if simple { (None, None, None, None) } else { workspace_files(db).await? };
    let body = match chosen {
        Some(c) => fill_variables(&compose_template(&c.name, &c.body, &template_clauses(db, &c.id).await?),
            &[("today".into(), today_label()), ("company.name".into(), company_name(db).await?)]),
        None => FALLBACK_BODY.to_string(),
    };
    let body_title = body.lines().find_map(|l| l.strip_prefix("# ")).map(|t| t.trim().to_string());
    let title = match (&picked, &fallback) { (Some(p), _) => p.name.clone(), (None, Some(_)) => body_title.unwrap_or_default(), _ => String::new() };
    let variables = chosen.map(|c| input_variables(&format!("{}\n{}", c.name, body))).unwrap_or_default();
    let folders = folder_paths(db).await?;
    let folder = q.folder.filter(|f| folders.iter().any(|x| x["id"] == *f));
    let clients = client_options(db).await?;
    let client = q.client.as_deref();
    let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
    let kind = as_kind(chosen.and_then(|c| c.kind.as_deref()));
    Ok(Json(json!({
        "templateId": chosen.map(|c| c.id.clone()), "picked": picked.as_ref().map(|p| json!({ "name": p.name, "version": p.version })),
        "templates": templates.iter().map(|t| json!({ "id": t.0, "name": t.1 })).collect::<Vec<_>>(),
        "variables": variables, "folders": folders, "clients": clients, "me": { "name": me.name, "email": email },
        "initialClientId": client.filter(|c| clients.iter().any(|x| x["id"] == *c)), "newClient": client == Some("new"), "noClient": client == Some("none"),
        "trading": trading_data(db).await?, "branding": files_view(&state.secret, &files), "brandingLocked": locked,
        "initial": {
            "id": null, "title": title, "body": body, "sequential": true, "folderId": folder,
            "signers": [{ "name": me.name, "email": email }, { "name": "", "email": "" }], "tradingNameId": null,
            "layout": if simple { Some("SIMPLE") } else { None }, "kind": kind.unwrap_or("FIXED"), "terms": null,
        },
    })))
}

/// Edit draft: only the person who drafted it, only while it's a draft.
pub async fn edit_data(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let c = load(db, &id).await.map_err(|_| ApiError::not_found("Contract not found"))?;
    if c.created_by_id != me.id { return Err(ApiError::not_found("Contract not found")); }
    if c.status != "DRAFT" { return Ok(Json(json!({ "redirect": format!("/contracts/{id}") }))); }
    let tpl: Option<Tpl> = match &c.template_id { Some(t) => sqlx::query_as(&format!("{TPL_SQL} where id = $1")).bind(t).fetch_optional(db).await?, None => None };
    let locked = tpl.as_ref().is_some_and(|t| has_files(&files_of(&t.logo_key, &t.logo_name, &t.letter_key, &t.letter_name)));
    let files = files_of(&c.brand_logo_key, &c.brand_logo_name, &c.brand_letterhead_key, &c.brand_letterhead_name);
    let signers = signers_of(db, &id).await?;
    Ok(Json(json!({
        "templateId": null, "picked": null, "templates": null, "variables": [], "folders": folder_paths(db).await?, "clients": null, "me": null,
        "trading": trading_data(db).await?, "branding": files_view(&state.secret, &files), "brandingLocked": locked,
        "initial": {
            "id": c.id, "title": c.title, "body": c.body, "sequential": c.sequential, "folderId": c.folder_id,
            "signers": signers.iter().map(|s| json!({ "name": s.name, "email": s.email })).collect::<Vec<_>>(),
            "tradingNameId": c.trading_name_id, "layout": c.layout.filter(|l| l == "SIMPLE"), "kind": as_kind(c.kind.as_deref()),
            "terms": parse_terms(c.terms.as_deref()).map(|t| serde_json::to_value(t).unwrap()),
        },
    })))
}

// ───────────── Client hint and New client ─────────────

/// clientIdForEmail(): a portal user's client, else a client contact's, else the client billed at that address.
pub(crate) async fn client_for_email(db: &sqlx::PgPool, email: &str) -> Result<Option<String>, ApiError> {
    let e = email.trim().to_lowercase();
    let user: Option<(String, Option<String>)> = sqlx::query_as(r#"select u.role, o."financeClientId" from "User" u left join "ClientOrg" o on o.id = u."clientOrgId" where lower(u.email) = $1"#)
        .bind(&e).fetch_optional(db).await?;
    if let Some((role, client)) = user { return Ok(if role == "CLIENT" { client } else { None }); }
    if let Some(c) = sqlx::query_scalar::<_, String>(r#"select "clientId" from "ClientContact" where lower(email) = $1 limit 1"#).bind(&e).fetch_optional(db).await? { return Ok(Some(c)); }
    Ok(sqlx::query_scalar(r#"select id from "Client" where lower("billingEmail") = $1 limit 1"#).bind(&e).fetch_optional(db).await?)
}

#[derive(Deserialize)]
pub struct HintBody { emails: Vec<String> }

/// suggestContractTradingName(): the signers' client, its trading name and how it's billed (pre-fills the terms).
pub async fn client_hint(State(state): State<Shared>, me: Me, Json(b): Json<HintBody>) -> ApiResult<Value> {
    let db = &state.db;
    let none = json!({ "tradingNameId": null, "clientName": null, "rateMode": null, "hourlyRateCents": null, "paymentTermsDays": null, "currency": null });
    if me.role != "ADMIN" { return Ok(Json(none)); }
    for raw in b.emails.iter().take(20) {
        if !raw.contains('@') || raw.len() > 160 { continue; }
        let Some(cid) = client_for_email(db, raw).await? else { continue };
        let Some((name, days, currency, trading)): Option<(String, i32, String, Option<String>)> =
            sqlx::query_as(r#"select name, "paymentTermsDays", currency, "tradingNameId" from "Client" where id = $1"#).bind(&cid).fetch_optional(db).await? else { continue };
        let rate = current_rate(db, &cid).await?;
        return Ok(Json(json!({
            "tradingNameId": trading, "clientName": name, "rateMode": rate.as_ref().map(|r| r.0.clone()),
            "hourlyRateCents": rate.as_ref().filter(|r| r.0 == "HOURLY").and_then(|r| r.1), "paymentTermsDays": days, "currency": currency,
        })));
    }
    Ok(Json(none))
}

#[derive(Deserialize)]
pub struct Person { name: String, email: String, #[serde(default)] role: String }
#[derive(Deserialize)]
pub struct NewClient { name: String, #[serde(default)] country: String, currency: String, #[serde(rename = "paymentTermsDays")] payment_terms_days: i32, people: Vec<Person> }

/// New client (ContractClientCard → New client): saveClient + addClientContacts, as the Next editor calls them.
pub async fn create_client(State(state): State<Shared>, me: Me, Json(b): Json<NewClient>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "add clients")?;
    let name = b.name.trim().to_string();
    if name.is_empty() { return Err(ApiError::bad("Give the client a name")); }
    if name.chars().count() > 80 { return Err(ApiError::bad("Client names can be up to 80 characters")); }
    let currency = b.currency.trim().to_uppercase();
    if !CURRENCIES.contains(&currency.as_str()) { return Err(ApiError::bad("Unknown currency code")); }
    if !(0..=120).contains(&b.payment_terms_days) { return Err(ApiError::bad("Payment terms are 0 to 120 days")); }
    let country = b.country.trim().to_uppercase();
    if !country.is_empty() && !(country.len() == 2 && country.bytes().all(|c| c.is_ascii_uppercase())) { return Err(ApiError::bad("Pick a country")); }
    let exists: bool = sqlx::query_scalar(r#"select exists(select 1 from "Client" where name = $1)"#).bind(&name).fetch_one(db).await?;
    if exists { return Err(ApiError::bad("A client with that name already exists")); }
    let mut people: Vec<(String, String, Option<String>)> = vec![];
    for p in b.people.iter().filter(|p| !p.name.trim().is_empty() && !p.email.trim().is_empty()).take(20) {
        let email = p.email.trim().to_lowercase();
        if !email_ok(&email) { return Err(ApiError::bad("Check the people at the client: each needs a name and a valid email.")); }
        if people.iter().any(|x| x.1 == email) { continue; }
        people.push((p.name.trim().chars().take(80).collect(), email, Some(p.role.trim().chars().take(80).collect::<String>()).filter(|r| !r.is_empty())));
    }
    let emails: Vec<String> = people.iter().map(|p| p.1.clone()).collect();
    let taken: Vec<String> = sqlx::query_scalar(r#"select lower(email) from "User" where lower(email) = any($1)"#).bind(&emails).fetch_all(db).await?;
    if !taken.is_empty() {
        return Err(ApiError::bad(format!("{} already {} an Omnexiar account (e.g. a team member). Use a different email for the client portal.", taken.join(", "), if taken.len() == 1 { "has" } else { "have" })));
    }
    let id = util::new_id();
    let contact = people.first().map(|p| p.0.clone());
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Client" (id, name, "billingContact", currency, "paymentTermsDays", "requiredFields", country, "createdAt") values ($1, $2, $3, $4, $5, '[]', $6, $7)"#)
        .bind(&id).bind(&name).bind(&contact).bind(&currency).bind(b.payment_terms_days).bind(Some(country).filter(|c| !c.is_empty())).bind(util::now())
        .execute(&mut *tx).await?;
    for p in &people {
        sqlx::query(r#"insert into "ClientContact" (id, "clientId", name, email, role) values ($1, $2, $3, $4, $5)"#)
            .bind(util::new_id()).bind(&id).bind(&p.0).bind(&p.1).bind(&p.2).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&id, &name)), Some("created")).await;
    if !people.is_empty() {
        audit(db, "CLIENT_CHANGED", "MONEY", Some((&me.id, &me.name)), Some((&id, &name)), Some(&format!("portal access for {}", emails.join(", ")))).await;
    }
    Ok(Json(json!({ "id": id })))
}

// ───────────── Save (saveContract) ─────────────

#[derive(Deserialize)]
pub struct SignerIn { name: String, email: String }
#[derive(Deserialize)]
pub struct SaveBody {
    id: Option<String>, #[serde(rename = "templateId")] template_id: Option<String>, title: String, body: String, sequential: bool,
    signers: Vec<SignerIn>, #[serde(rename = "folderId")] folder_id: Option<String>, #[serde(rename = "tradingNameId")] trading_name_id: Option<String>,
    layout: Option<String>, kind: Option<String>, terms: Option<Value>,
    /// Signed references from the upload route; absent = keep (edit) / workspace default (new). Ignored when the template locks branding.
    branding: Option<super::branding::BrandIn>,
}

/// resolveTerms(): kind + terms → the stored columns (terms only for kinds that have them).
fn resolve_terms(kind: Option<&str>, terms: Option<Value>) -> Result<(Option<&'static str>, Option<String>), ApiError> {
    let Some(kind) = as_kind(kind) else { return Ok((None, None)) };
    let Some(raw) = terms.filter(|t| !t.is_null()) else {
        return if kind == "LEGAL" { Ok((Some(kind), None)) } else { Err(ApiError::bad("Fill in the contract type’s terms")) };
    };
    let t: Terms = parse_terms(Some(&raw.to_string())).ok_or_else(|| ApiError::bad("Check the contract type’s terms"))?;
    let n = normalize_terms(kind, t).map_err(ApiError::bad)?;
    Ok((Some(kind), n.map(|t| serde_json::to_string(&t).unwrap())))
}

/// resolveTrading(): the picked trading name and its frozen copy. Unknown or removed names are refused.
async fn resolve_trading(db: &sqlx::PgPool, id: Option<&str>) -> Result<(Option<String>, String), ApiError> {
    let b = brand_by_id(db, id).await?;
    if id.is_some() && b.id.as_deref() != id { return Err(ApiError::bad("That trading name no longer exists. Pick another under Branding.")); }
    Ok((b.id.clone(), serde_json::to_string(&b).unwrap()))
}

pub async fn save(State(state): State<Shared>, me: Me, headers: HeaderMap, Json(b): Json<SaveBody>) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can create contracts.")); }
    let title = b.title.trim().to_string();
    let body = b.body.trim().to_string();
    let n = |s: &str| s.chars().count();
    if n(&title) < 3 { return Err(ApiError::bad("Title is required")); }
    if n(&title) > 200 { return Err(ApiError::bad("Titles can be up to 200 characters")); }
    if n(&body) < 20 { return Err(ApiError::bad("Contract text is too short")); }
    if n(&body) > 100_000 { return Err(ApiError::bad("Contract text is too long")); }
    if b.signers.is_empty() { return Err(ApiError::bad("Add at least one signer")); }
    if b.signers.len() > 20 { return Err(ApiError::bad("Use at most 20 signers")); }
    let mut signers: Vec<(String, String)> = vec![];
    for s in &b.signers {
        let (name, email) = (s.name.trim().to_string(), s.email.trim().to_lowercase());
        if n(&name) < 2 || n(&name) > 100 { return Err(ApiError::bad("Signer name is required")); }
        if !email_ok(&email) { return Err(ApiError::bad("Invalid signer email")); }
        signers.push((name, email));
    }
    let emails: Vec<String> = signers.iter().map(|s| s.1.clone()).collect();
    if emails.iter().collect::<HashSet<_>>().len() != emails.len() { return Err(ApiError::bad("Each signer needs a unique email")); }
    let folder = b.folder_id.filter(|f| !f.is_empty());
    if let Some(f) = &folder {
        let ok: bool = sqlx::query_scalar(r#"select exists(select 1 from "ContractFolder" where id = $1)"#).bind(f).fetch_one(db).await?;
        if !ok { return Err(ApiError::bad("That folder no longer exists")); }
    }
    // Signers are linked to accounts only when that account's email is verified.
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, lower(email) from "User" where lower(email) = any($1) and "emailVerifiedAt" is not null and active"#)
        .bind(&emails).fetch_all(db).await?;
    let user_of = |e: &str| users.iter().find(|u| u.1 == e).map(|u| u.0.clone());
    let layout = b.layout.filter(|l| l == "SIMPLE");
    let (kind, terms) = resolve_terms(b.kind.as_deref(), b.terms)?;
    let (trading_id, snapshot) = resolve_trading(db, b.trading_name_id.as_deref()).await?;
    let insert_signers = |id: String| {
        let rows: Vec<(String, String, Option<String>, i32)> = signers.iter().enumerate().map(|(i, s)| (s.0.clone(), s.1.clone(), user_of(&s.1), i as i32)).collect();
        (id, rows)
    };

    if let Some(id) = b.id {
        let c = load(db, &id).await?;
        if c.created_by_id != me.id { return Err(ApiError::not_found("Not found")); }
        if c.status != "DRAFT" { return Err(ApiError::bad("Sent contracts can't be edited. Void it and create a new one.")); }
        // A template's branding stays locked; otherwise the draft keeps its own files.
        let tpl: Option<Tpl> = match &c.template_id { Some(t) => sqlx::query_as(&format!("{TPL_SQL} where id = $1")).bind(t).fetch_optional(db).await?, None => None };
        let locked = tpl.map(|t| files_of(&t.logo_key, &t.logo_name, &t.letter_key, &t.letter_name)).filter(has_files);
        let f = match (locked, &b.branding) {
            (Some(f), _) => f,
            (None, Some(input)) => super::branding::files_from_input(&state.secret, input)?,
            (None, None) => files_of(&c.brand_logo_key, &c.brand_logo_name, &c.brand_letterhead_key, &c.brand_letterhead_name),
        };
        let (cid, rows) = insert_signers(id.clone());
        let mut tx = db.begin().await?;
        sqlx::query(r#"delete from "Signer" where "contractId" = $1"#).bind(&cid).execute(&mut *tx).await?;
        sqlx::query(r#"update "Contract" set title = $2, body = $3, sequential = $4, "folderId" = $5, "brandLogoKey" = $6, "brandLogoName" = $7, "brandLetterheadKey" = $8,
                       "brandLetterheadName" = $9, "tradingNameId" = $10, "brandSnapshot" = $11, layout = $12, kind = $13, terms = $14 where id = $1 and status = 'DRAFT'"#)
            .bind(&cid).bind(&title).bind(&body).bind(b.sequential).bind(&folder).bind(&f.0).bind(&f.1).bind(&f.2).bind(&f.3)
            .bind(&trading_id).bind(&snapshot).bind(&layout).bind(kind).bind(&terms).execute(&mut *tx).await?;
        for r in rows {
            sqlx::query(r#"insert into "Signer" (id, "contractId", name, email, "userId", "order", token, status) values ($1,$2,$3,$4,$5,$6,$7,'PENDING')"#)
                .bind(util::new_id()).bind(&cid).bind(&r.0).bind(&r.1).bind(&r.2).bind(r.3).bind(new_token()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        return Ok(Json(json!({ "id": cid })));
    }

    // Only trust a template id that exists (provenance and a usage counter).
    let tpl: Option<Tpl> = match b.template_id.as_deref().filter(|t| t.len() <= 40) {
        Some(t) => sqlx::query_as(&format!(r#"{TPL_SQL} where id = $1 and "deletedAt" is null"#)).bind(t).fetch_optional(db).await?,
        None => None,
    };
    let locked = tpl.as_ref().map(|t| files_of(&t.logo_key, &t.logo_name, &t.letter_key, &t.letter_name)).filter(has_files);
    let f = match (locked, &b.branding) {
        (Some(f), _) => f,
        (None, Some(input)) => super::branding::files_from_input(&state.secret, input)?,
        (None, None) if layout.is_some() => (None, None, None, None),
        (None, None) => workspace_files(db).await?,
    };
    let (cid, rows) = insert_signers(util::new_id());
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Contract" (id, title, body, status, sequential, "createdById", "createdAt", "templateId", "folderId", "brandLogoKey", "brandLogoName",
                   "brandLetterheadKey", "brandLetterheadName", "tradingNameId", "brandSnapshot", layout, kind, terms) values ($1,$2,$3,'DRAFT',$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)"#)
        .bind(&cid).bind(&title).bind(&body).bind(b.sequential).bind(&me.id).bind(util::now()).bind(tpl.as_ref().map(|t| t.id.clone())).bind(&folder)
        .bind(&f.0).bind(&f.1).bind(&f.2).bind(&f.3).bind(&trading_id).bind(&snapshot).bind(&layout).bind(kind).bind(&terms)
        .execute(&mut *tx).await?;
    for r in rows {
        sqlx::query(r#"insert into "Signer" (id, "contractId", name, email, "userId", "order", token, status) values ($1,$2,$3,$4,$5,$6,$7,'PENDING')"#)
            .bind(util::new_id()).bind(&cid).bind(&r.0).bind(&r.1).bind(&r.2).bind(r.3).bind(new_token()).execute(&mut *tx).await?;
    }
    if let Some(t) = &tpl { sqlx::query(r#"update "ContractTemplate" set "usedCount" = "usedCount" + 1 where id = $1"#).bind(&t.id).execute(&mut *tx).await?; }
    tx.commit().await?;
    let who = actor(&state, &me).await?;
    let detail = tpl.as_ref().map(|t| format!("from template “{}” v{}", t.name, t.version));
    append_event(db, &cid, "CREATED", &who, detail.as_deref(), &meta(&headers)).await?;
    Ok(Json(json!({ "id": cid })))
}

// ───────────── Change request (raiseChangeRequest, lib/contracts/scope.ts) ─────────────

pub(crate) struct Work { boards: Vec<(String, String, Option<String>, Option<String>)>, tasks: Vec<(String, String, String, i64, Option<i32>)>, total: i64 }

/// outOfScopeWork(): linked boards (id, name, client id, client name) and their flagged tasks with time logged.
async fn out_of_scope_work(db: &sqlx::PgPool, contract_id: &str) -> Result<Option<Work>, ApiError> {
    let boards: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        r#"select b.id, b.name, f."clientId", c.name from "BoardFinance" f join "Board" b on b.id = f."boardId" left join "Client" c on c.id = f."clientId"
           where f."contractId" = $1 and b."archivedAt" is null"#,
    ).bind(contract_id).fetch_all(db).await?;
    if boards.is_empty() { return Ok(None); }
    let ids: Vec<String> = boards.iter().map(|b| b.0.clone()).collect();
    let rows: Vec<(String, String, String, String, Option<i32>, i64)> = sqlx::query_as(
        r#"select t.id, t.title, t."boardId", t.labels, t."estimateMinutes", coalesce((select sum(e."durationSec") from "TimeEntry" e where e."taskId" = t.id and e."endedAt" is not null), 0)::bigint
           from "Task" t where t."boardId" = any($1) and t.labels is not null and t."archivedAt" is null"#,
    ).bind(&ids).fetch_all(db).await?;
    let mut tasks: Vec<(String, String, String, i64, Option<i32>)> = rows.into_iter().filter(|t| out_of_scope(&t.3) && t.5 > 0).map(|t| (t.0, t.1, t.2, t.5, t.4)).collect();
    if tasks.is_empty() { return Ok(None); }
    tasks.sort_by_key(|t| std::cmp::Reverse(t.3));
    let total = tasks.iter().map(|t| t.3).sum();
    Ok(Some(Work { boards, tasks, total }))
}

/// changeRequestPricing(): hourly at the contract's own rate, else the client's current hourly rate; else priced in the draft.
async fn pricing(db: &sqlx::PgPool, kind: Option<&str>, terms: Option<&str>, w: &Work) -> Result<(Option<Terms>, String), ApiError> {
    let t = parse_terms(terms);
    let logged = w.total as f64 / 3600.0;
    let est = w.tasks.iter().map(|x| x.4.unwrap_or(0) as f64).sum::<f64>() / 60.0;
    let estimate = logged.max(est).ceil();
    let mut rate = if as_kind(kind) == Some("HOURLY") { t.as_ref().and_then(|t| t.hourly.as_ref().map(|h| h.rate_cents)) } else { None };
    let mut currency = t.as_ref().map(|t| t.common.currency.clone()).unwrap_or("GBP".into());
    let mut days = t.as_ref().map(|t| t.common.payment_terms_days);
    if let Some(cid) = w.boards.iter().find_map(|b| b.2.clone()) {
        if rate.is_none() || days.is_none() {
            let client: Option<(String, i32)> = sqlx::query_as(r#"select currency, "paymentTermsDays" from "Client" where id = $1"#).bind(&cid).fetch_optional(db).await?;
            if rate.is_none() {
                if let Some(r) = current_rate(db, &cid).await?.filter(|r| r.0 == "HOURLY" && r.1.is_some()) {
                    rate = r.1.map(|x| x as i64);
                    if t.is_none() { if let Some((cur, _)) = &client { if CURRENCIES.contains(&cur.as_str()) { currency = cur.clone(); } } }
                }
            }
            if days.is_none() { days = client.map(|c| c.1 as i64); }
        }
    }
    let days = days.unwrap_or(14);
    let Some(rate) = rate else {
        return Ok((None, format!("No hourly rate on the contract or the client yet · price it in the draft · {}", payment_terms_label(days).to_lowercase())));
    };
    let terms = Terms {
        milestones: None, fixed: None, retainer: None,
        hourly: Some(crate::contract_text::Hourly { rate_cents: rate, estimate_hours: Some(estimate), cap: String::new() }),
        common: crate::contract_text::Common { payment_terms_days: days, currency: currency.clone() },
    };
    let label = format!("Hourly {} / h · estimate {} h · {}", money(rate, &currency), estimate as i64, if days == 0 { "payable on receipt".to_string() } else { format!("payable within {days} days") });
    Ok((Some(terms), label))
}

/// What the scope banner's "Raise change request" dialog shows (contracts/[id]/page.tsx scopeView).
pub(crate) async fn scope_view(db: &sqlx::PgPool, c: &C, me_id: &str, mut scope: Value) -> Result<Value, ApiError> {
    let Some(w) = out_of_scope_work(db, &c.id).await? else { return Ok(scope) };
    let (_, label) = pricing(db, c.kind.as_deref(), c.terms.as_deref(), &w).await?;
    let main = w.boards.iter().find(|b| w.tasks.iter().any(|t| t.2 == b.0)).unwrap_or(&w.boards[0]);
    let crs: i64 = sqlx::query_scalar(r#"select count(*) from "Contract" where title like 'Change request #%'"#).fetch_one(db).await?;
    let client = w.boards.iter().find_map(|b| b.3.clone());
    let client_folder = match &client { Some(n) => sqlx::query_scalar::<_, String>(r#"select id from "ContractFolder" where name = $1 limit 1"#).bind(n).fetch_optional(db).await?, None => None };
    let folder_label = match (&client_folder, &client) { (Some(_), Some(n)) => Some(format!("{n} › Change requests")), _ if c.folder_id.is_some() => Some("Change requests".to_string()), _ => None };
    let signers = signers_of(db, &c.id).await?;
    let external = signers.iter().find(|s| s.user_id.as_deref() != Some(me_id)).map(|s| s.name.clone());
    scope["pricing"] = json!(label);
    scope["folderLabel"] = json!(folder_label);
    scope["signerName"] = json!(external);
    scope["defaultTitle"] = json!(format!("Change request #{} — {} extra scope", crs + 1, main.1.split(" — ").next().unwrap_or(&main.1)));
    Ok(scope)
}

/// Contracts → <client> → Change requests: found or made when the client has a folder; else next to the contract.
async fn change_request_folder(db: &sqlx::PgPool, client: Option<&str>, fallback: Option<&str>, user_id: &str) -> Result<Option<String>, ApiError> {
    let client_folder: Option<String> = match client {
        Some(n) => sqlx::query_scalar(r#"select id from "ContractFolder" where name = $1 order by ("parentId" is not null), "createdAt" limit 1"#).bind(n).fetch_optional(db).await?,
        None => None,
    };
    let Some(parent) = client_folder.or(fallback.map(String::from)) else { return Ok(None) };
    let find = || sqlx::query_scalar::<_, String>(r#"select id from "ContractFolder" where "parentId" = $1 and name = 'Change requests' limit 1"#).bind(&parent);
    if let Some(id) = find().fetch_optional(db).await? { return Ok(Some(id)); }
    let id = util::new_id();
    match sqlx::query(r#"insert into "ContractFolder" (id, name, "parentId", "createdById", "createdAt") values ($1, 'Change requests', $2, $3, $4)"#)
        .bind(&id).bind(&parent).bind(user_id).bind(util::now()).execute(db).await {
        Ok(_) => Ok(Some(id)),
        Err(_) => Ok(Some(find().fetch_optional(db).await?.unwrap_or(parent))),
    }
}

#[derive(Deserialize)]
pub struct CrBody { title: String }

/// Raise change request: a draft for the out-of-scope work on the linked boards, priced from the contract (or the
/// client's hourly rate), with those tasks as its schedule, going to the same signers.
pub async fn change_request(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>, Json(b): Json<CrBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "create contracts")?;
    let title = b.title.trim().to_string();
    if title.chars().count() < 3 { return Err(ApiError::bad("Add a title")); }
    if title.chars().count() > 200 { return Err(ApiError::bad("Titles can be up to 200 characters")); }
    let who = actor(&state, &me).await?;
    let recent: i64 = sqlx::query_scalar(r#"select count(*) from "AuditEvent" where action = 'CREATED' and actor = $1 and detail like 'change request for %' and "createdAt" > $2"#)
        .bind(&who).bind(util::now() - Duration::hours(1)).fetch_one(db).await?;
    if recent >= 20 { return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many change requests this hour. Try again later.".into())); }
    let src = load(db, &id).await?;
    let w = out_of_scope_work(db, &src.id).await?.ok_or_else(|| ApiError::bad("No time is logged on out-of-scope work for this contract."))?;
    let (terms, _) = pricing(db, src.kind.as_deref(), src.terms.as_deref(), &w).await?;
    let client = w.boards.iter().find_map(|b| b.3.clone());
    let board_name: HashMap<String, String> = w.boards.iter().map(|b| (b.0.clone(), b.1.clone())).collect();
    let folder = change_request_folder(db, client.as_deref(), src.folder_id.as_deref(), &me.id).await?;
    let cell = |s: &str| s.replace('|', "/").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut parts = vec![
        format!("# {title}"),
        format!("This change request is made under “{}”{}. It covers the extra work listed in Schedule 1, which is outside the scope of that agreement. All other terms of “{}” stay the same.",
            src.title, client.as_ref().map(|c| format!(" with {c}")).unwrap_or_default(), src.title),
        "## 1. Extra work".to_string(),
        format!("The work listed in Schedule 1{}, including the time already logged on it.", if w.boards.len() == 1 { format!(" on the {} project", w.boards[0].1) } else { String::new() }),
        "## 2. Fees and payment".to_string(),
        if terms.is_some() { "The extra work is billed at {{rate}} + VAT from approved timesheets, estimated at {{estimate}}. Invoices are payable within {{payment.days}} days.".to_string() }
        else { "The extra work is billed as agreed below.".to_string() },
        "## Schedule 1 · Change request work".to_string(),
    ];
    parts.extend(w.tasks.iter().map(|t| format!("- {} | {} | {} logged", cell(&t.1), cell(board_name.get(&t.2).map(|s| s.as_str()).unwrap_or("")), fmt_hours(t.3))));
    parts.push(format!("{} logged so far on {} {}.", fmt_hours(w.total), w.tasks.len(), if w.tasks.len() == 1 { "task" } else { "tasks" }));
    let body = parts.join("\n\n");
    let signers = signers_of(db, &src.id).await?;
    let files = files_of(&src.brand_logo_key, &src.brand_logo_name, &src.brand_letterhead_key, &src.brand_letterhead_name);
    let new_id = util::new_id();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Contract" (id, title, body, status, sequential, "createdById", "createdAt", "templateId", "folderId", "brandLogoKey", "brandLogoName",
                   "brandLetterheadKey", "brandLetterheadName", "tradingNameId", "brandSnapshot", layout, kind, terms) values ($1,$2,$3,'DRAFT',$4,$5,$6,null,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)"#)
        .bind(&new_id).bind(&title).bind(&body).bind(src.sequential).bind(&me.id).bind(util::now()).bind(&folder)
        .bind(&files.0).bind(&files.1).bind(&files.2).bind(&files.3).bind(&src.trading_name_id).bind(&src.brand_snapshot).bind(&src.layout)
        .bind(terms.as_ref().map(|_| "HOURLY")).bind(terms.as_ref().map(|t| serde_json::to_string(t).unwrap()))
        .execute(&mut *tx).await?;
    for s in &signers {
        sqlx::query(r#"insert into "Signer" (id, "contractId", name, email, "userId", "order", token, status) values ($1,$2,$3,$4,$5,$6,$7,'PENDING')"#)
            .bind(util::new_id()).bind(&new_id).bind(&s.name).bind(&s.email).bind(&s.user_id).bind(s.order).bind(new_token()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let detail = format!("change request for “{}”: {} out-of-scope task(s), {} logged", src.title, w.tasks.len(), fmt_hours(w.total));
    append_event(db, &new_id, "CREATED", &who, Some(&detail), &meta(&headers)).await?;
    Ok(Json(json!({ "id": new_id })))
}
