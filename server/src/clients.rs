//! People → Clients (src/app/(app)/team/clients/page.tsx, components/finance/ClientsTab.tsx, ClientsClient.tsx,
//! ClientList.tsx, ClientMenu.tsx and components/portal/ClientsAdmin.tsx; data from lib/finance.ts listClients /
//! getClientDetail, lib/client-status.ts, lib/client-invites.ts, lib/client-detail.ts and lib/profit.ts).
//! Owners and Finance (with Invoicing on) get the full client record; managers get the portal view only (never rates,
//! terms or VAT). The page's text is put together here, so the web side only lays it out.
use crate::contract_text::{as_kind, parse_terms};
use crate::finance::{self as fin, can_see_pay, ld, period_of, rate_at, rate_history, today};
use crate::finance_math::{self as fm, d_mmm, d_mmm_y, iso, money};
use crate::shared::{local_midnight, period_start};
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::extract::{Query, State};
use axum::Json;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[path = "clients_actions.rs"]
pub mod actions;

pub(crate) const STATUS: [(&str, &str, &str); 4] = [("DRAFT", "Draft", "tag-neutral"), ("CONTRACT_SENT", "Contract sent", "tag-warning"), ("ACTIVE", "Active", "tag-done"), ("OVERDUE", "Overdue", "tag-delayed")];
fn status_label(s: &str) -> (&'static str, &'static str) { STATUS.iter().find(|x| x.0 == s).map(|x| (x.1, x.2)).unwrap_or(("Draft", "tag-neutral")) }
pub(crate) fn plural(n: usize, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }
fn mmm_yyyy(d: NaiveDate) -> String { format!("{} {}", d.format("%b"), d.year()) }
const BASE: &str = "/team/clients";
fn href(client: &str, view: &str) -> String { if view == "overview" { format!("{BASE}?client={client}") } else { format!("{BASE}?client={client}&view={view}") } }

// ───────────── Onboarding status (lib/client-status.ts) ─────────────

#[derive(Clone)]
pub(crate) struct KContract { pub id: String, pub title: String, pub status: String, pub sent_at: Option<NaiveDateTime>, pub completed_at: Option<NaiveDateTime>, pub waiting_for: Vec<String> }
pub(crate) struct Ob { pub status: String, pub contracts: Vec<KContract> }

/// Emails of each client's people: its contacts and the active users of its linked portal organisations.
async fn client_emails(db: &sqlx::PgPool, ids: &[String]) -> Result<HashMap<String, HashSet<String>>, ApiError> {
    let mut map: HashMap<String, HashSet<String>> = ids.iter().map(|i| (i.clone(), HashSet::new())).collect();
    let contacts: Vec<(String, String)> = sqlx::query_as(r#"select "clientId", lower(email) from "ClientContact" where "clientId" = any($1)"#).bind(ids).fetch_all(db).await?;
    for (c, e) in contacts { map.entry(c).or_default().insert(e); }
    let users: Vec<(String, String)> = sqlx::query_as(r#"select o."financeClientId", lower(u.email) from "ClientOrg" o join "User" u on u."clientOrgId" = o.id
        where o."financeClientId" = any($1) and u.active"#).bind(ids).fetch_all(db).await?;
    for (c, e) in users { map.entry(c).or_default().insert(e); }
    Ok(map)
}

pub(crate) async fn onboarding(db: &sqlx::PgPool, ids: &[String]) -> Result<HashMap<String, Ob>, ApiError> {
    let mut out = HashMap::new();
    if ids.is_empty() { return Ok(out); }
    let emails = client_emails(db, ids).await?;
    let linked: Vec<(String, String)> = sqlx::query_as(r#"select "clientId", "contractId" from "BoardFinance" where "clientId" = any($1) and "contractId" is not null"#).bind(ids).fetch_all(db).await?;
    let invoices: Vec<(String, String, NaiveDateTime)> = sqlx::query_as(r#"select "clientId", status, "dueDate" from "Invoice" where "clientId" = any($1) and status in ('SENT', 'PAID')"#).bind(ids).fetch_all(db).await?;
    let all_emails: Vec<String> = emails.values().flatten().cloned().collect::<HashSet<_>>().into_iter().collect();
    let linked_ids: Vec<String> = linked.iter().map(|l| l.1.clone()).collect();
    type K = (String, String, String, Option<NaiveDateTime>, Option<NaiveDateTime>);
    let contracts: Vec<K> = sqlx::query_as(r#"select c.id, c.title, c.status, c."sentAt", c."completedAt" from "Contract" c where c.status <> 'VOIDED'
        and (c.id = any($1) or exists (select 1 from "Signer" s where s."contractId" = c.id and lower(s.email) = any($2))) order by c."createdAt" desc"#)
        .bind(&linked_ids).bind(&all_emails).fetch_all(db).await?;
    let cids: Vec<String> = contracts.iter().map(|c| c.0.clone()).collect();
    let signers: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(r#"select s."contractId", s.name, lower(s.email), s.status, u.role from "Signer" s left join "User" u on u.id = s."userId"
        where s."contractId" = any($1) order by s."order""#).bind(&cids).fetch_all(db).await?;
    let today0 = local_midnight(today());
    for id in ids {
        let mine = emails.get(id).cloned().unwrap_or_default();
        let link: HashSet<&String> = linked.iter().filter(|l| &l.0 == id).map(|l| &l.1).collect();
        let list: Vec<KContract> = contracts.iter().filter(|k| link.contains(&k.0) || signers.iter().any(|s| s.0 == k.0 && mine.contains(&s.2)))
            .map(|k| KContract {
                id: k.0.clone(), title: k.1.clone(), status: k.2.clone(), sent_at: k.3, completed_at: k.4,
                waiting_for: signers.iter().filter(|s| s.0 == k.0 && s.3 != "SIGNED" && s.4.as_deref().is_none_or(|r| r == "CLIENT")).map(|s| s.1.clone()).collect(),
            }).collect();
        let inv: Vec<&(String, String, NaiveDateTime)> = invoices.iter().filter(|i| &i.0 == id).collect();
        let status = if inv.iter().any(|i| i.1 == "SENT" && i.2 < today0) { "OVERDUE" }
            else if list.iter().any(|k| k.status == "COMPLETED") || !inv.is_empty() { "ACTIVE" }
            else if list.iter().any(|k| k.status == "SENT") { "CONTRACT_SENT" } else { "DRAFT" };
        out.insert(id.clone(), Ob { status: status.into(), contracts: list });
    }
    Ok(out)
}

// ───────────── A client's people (lib/client-invites.ts clientPeople) ─────────────

#[derive(Clone)]
pub(crate) struct Person { pub key: String, pub name: String, pub email: String, pub role: Option<String>, pub state: &'static str, pub invited_at: Option<NaiveDateTime>, pub contact: bool }

/// FREE_CLIENT_ACCOUNT: a client account left behind (inactive or without an organisation) doesn't hold its email.
pub(crate) const NOT_FREE: &str = r#"not (role = 'CLIENT' and (not active or "clientOrgId" is null))"#;

pub(crate) async fn client_people(db: &sqlx::PgPool, client_id: &str) -> Result<Vec<Person>, ApiError> {
    let contacts: Vec<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, email, role from "ClientContact" where "clientId" = $1 order by name"#).bind(client_id).fetch_all(db).await?;
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(client_id).fetch_all(db).await?;
    let invites: Vec<(String, String, NaiveDateTime)> = sqlx::query_as(r#"select id, email, "createdAt" from "Invite" where role = 'CLIENT' and "usedAt" is null and "expiresAt" > $2 and "clientOrgId" = any($1) order by "createdAt" desc"#)
        .bind(&orgs).bind(util::now()).fetch_all(db).await?;
    let users: Vec<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, email, title from "User" where active and "clientOrgId" = any($1)"#).bind(&orgs).fetch_all(db).await?;
    let key = |e: &str| e.trim().to_lowercase();
    let mut order: Vec<String> = vec![];
    let mut by: HashMap<String, Person> = HashMap::new();
    for c in contacts {
        let k = key(&c.2);
        if !by.contains_key(&k) { order.push(k.clone()); }
        by.insert(k, Person { key: format!("c:{}", c.0), name: c.1, email: c.2, role: c.3, state: "NOT_INVITED", invited_at: None, contact: true });
    }
    let mut has_invite: HashSet<String> = HashSet::new();
    for i in invites {
        let k = key(&i.1);
        if let Some(p) = by.get_mut(&k) {
            if has_invite.insert(k) { p.state = "PENDING"; p.invited_at = Some(i.2); }
        } else {
            has_invite.insert(k.clone());
            order.push(k.clone());
            by.insert(k, Person { key: format!("i:{}", i.0), name: i.1.clone(), email: i.1, role: None, state: "PENDING", invited_at: Some(i.2), contact: false });
        }
    }
    for u in users {
        let k = key(&u.2);
        if let Some(p) = by.get_mut(&k) {
            p.state = "JOINED";
            if !p.contact { p.name = u.1.clone(); }
        } else {
            order.push(k.clone());
            by.insert(k, Person { key: format!("u:{}", u.0), name: u.1, email: u.2, role: u.3, state: "JOINED", invited_at: None, contact: false });
        }
    }
    let waiting: Vec<String> = by.values().filter(|p| p.state == "NOT_INVITED").map(|p| key(&p.email)).collect();
    if !waiting.is_empty() {
        let used: HashSet<String> = sqlx::query_scalar::<_, String>(&format!(r#"select lower(email) from "User" where lower(email) = any($1) and {NOT_FREE}"#)).bind(&waiting).fetch_all(db).await?.into_iter().collect();
        for p in by.values_mut() { if p.state == "NOT_INVITED" && used.contains(&key(&p.email)) { p.state = "IN_USE"; } }
    }
    let rank = |s: &str| match s { "JOINED" => 0, "PENDING" => 1, "NOT_INVITED" => 2, _ => 3 };
    let mut list: Vec<Person> = order.into_iter().filter_map(|k| by.remove(&k)).collect();
    list.sort_by(|a, b| rank(a.state).cmp(&rank(b.state)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(list)
}

// ───────────── Portal organisations (ClientsAdmin data) ─────────────

fn waiting_text(since: Option<NaiveDateTime>) -> String {
    let Some(s) = since else { return "waiting".into() };
    let d = (util::now() - s).num_days();
    if d < 1 { "waiting since today".into() } else { format!("waiting {d} day{}", if d == 1 { "" } else { "s" }) }
}

pub(crate) async fn portal_data(db: &sqlx::PgPool) -> Result<(Vec<Value>, Vec<Value>), ApiError> {
    let now = util::now();
    let orgs: Vec<(String, String, Option<NaiveDateTime>, Option<String>)> = sqlx::query_as(r#"select id, name, "accessEndsAt", "financeClientId" from "ClientOrg" order by name"#).fetch_all(db).await?;
    let users: Vec<(String, String, String, String, bool, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "clientOrgId", id, name, email, active, "lastLoginAt" from "User" where "clientOrgId" is not null order by name"#).fetch_all(db).await?;
    let invites: Vec<(String, String, String, NaiveDateTime)> = sqlx::query_as(r#"select "clientOrgId", id, email, "expiresAt" from "Invite" where role = 'CLIENT' and "usedAt" is null and "expiresAt" > $1 and "clientOrgId" is not null"#).bind(now).fetch_all(db).await?;
    let channels: Vec<(String, String, String, bool, i64)> = sqlx::query_as(r#"select c."clientOrgId", c.id, c.name, c."isPrivate", (select count(*) from "ChannelMember" m where m."channelId" = c.id) from "Channel" c where c."clientOrgId" is not null and not c."isDirect" order by c.name"#).fetch_all(db).await?;
    let updates: Vec<(String, String, String, NaiveDateTime)> = sqlx::query_as(r#"select "clientOrgId", id, body, "createdAt" from (select *, row_number() over (partition by "clientOrgId" order by "createdAt" desc) n from "ClientUpdate") x where n <= 3 order by "createdAt" desc"#).fetch_all(db).await?;
    let orgs = orgs.into_iter().map(|o| json!({
        "id": o.0, "name": o.1, "financeClientId": o.3, "accessEnded": o.2.is_some_and(|t| t < now),
        "users": users.iter().filter(|u| u.0 == o.0).map(|u| json!({ "id": u.1, "name": u.2, "email": u.3, "active": u.4 })).collect::<Vec<_>>(),
        "invites": invites.iter().filter(|i| i.0 == o.0).map(|i| json!({ "id": i.1, "email": i.2, "expires": d_mmm(ld(i.3)) })).collect::<Vec<_>>(),
        "channels": channels.iter().filter(|c| c.0 == o.0).map(|c| json!({ "id": c.1, "name": c.2, "meta": format!("{} · {} member{}", if c.3 { "Private" } else { "Public" }, c.4, if c.4 == 1 { "" } else { "s" }) })).collect::<Vec<_>>(),
        "updates": updates.iter().filter(|u| u.0 == o.0).map(|u| json!({ "id": u.1, "body": u.2, "at": d_mmm(ld(u.3)) })).collect::<Vec<_>>(),
    })).collect();
    let boards: Vec<(String, String, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(r#"select b.id, b.name, b."clientOrgId", b."parentBoardId", p.name from "Board" b left join "Board" p on p.id = b."parentBoardId" where b."archivedAt" is null order by b.name"#).fetch_all(db).await?;
    let ids: Vec<String> = boards.iter().map(|b| b.0.clone()).collect();
    let tasks: Vec<(String, String, String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select t."boardId", t.id, t.title, t."clientReviewSince" from "Task" t where t."boardId" = any($1) and not t."clientHidden" and t."archivedAt" is null
        and t."columnId" <> coalesce((select c.id from "Column" c where c."boardId" = t."boardId" order by c.position desc limit 1), '') order by t.position"#).bind(&ids).fetch_all(db).await?;
    let boards = boards.into_iter().map(|b| json!({
        "id": b.0, "name": b.1, "clientOrgId": b.2, "parentId": b.3, "parentName": b.4,
        "tasks": tasks.iter().filter(|t| t.0 == b.0).map(|t| json!({ "id": t.1, "title": t.2, "waiting": t.3.is_some(), "waitingText": waiting_text(t.3) })).collect::<Vec<_>>(),
    })).collect();
    Ok((orgs, boards))
}

// ───────────── The page (GET /api/clients) ─────────────

pub(crate) async fn modules_invoicing(db: &sqlx::PgPool) -> Result<bool, ApiError> { fin::invoicing_on(db).await }

#[derive(serde::Deserialize)]
pub struct PageQ { client: Option<String>, view: Option<String>, org: Option<String> }

pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<PageQ>) -> ApiResult<Value> {
    let db = &state.db;
    let invoicing = modules_invoicing(db).await?;
    if !me.privileged() && !(can_see_pay(&me) && invoicing) {
        return Err(ApiError::forbidden("Clients is for owners, managers and Finance."));
    }
    let full = can_see_pay(&me) && invoicing;
    let admin = me.role == "ADMIN";
    let (orgs, boards) = portal_data(db).await?;
    let base = json!({ "full": full, "admin": admin, "canPay": can_see_pay(&me), "boards": boards });
    let mut out = base.as_object().cloned().unwrap_or_default();
    if !full {
        out.insert("orgs".into(), json!(orgs));
        return Ok(Json(Value::Object(out)));
    }
    let clients: Vec<(String, String, String, NaiveDateTime, Option<String>)> = sqlx::query_as(r#"select id, name, currency, "createdAt", "tradingNameId" from "Client" order by name"#).fetch_all(db).await?;
    let ids: Vec<String> = clients.iter().map(|c| c.0.clone()).collect();
    let fin_clients: Vec<Value> = clients.iter().map(|c| json!({ "id": c.0, "name": c.1 })).collect();
    out.insert("financeClients".into(), json!(fin_clients));
    let unlinked: Vec<Value> = orgs.iter().filter(|o| o["financeClientId"].as_str().is_none_or(|f| !ids.iter().any(|i| i == f))).cloned().collect();
    if clients.is_empty() && unlinked.is_empty() {
        out.insert("kind".into(), json!("empty"));
        return Ok(Json(Value::Object(out)));
    }
    let view = q.view.as_deref().unwrap_or("overview");
    let picked_org = unlinked.iter().find(|o| o["id"].as_str() == q.org.as_deref()).cloned()
        .or_else(|| if view == "unlinked" || clients.is_empty() { unlinked.first().cloned() } else { None });
    let current = if picked_org.is_some() { None } else { clients.iter().find(|c| Some(&c.0) == q.client.as_ref()).or(clients.first()).cloned() };
    let ob = onboarding(db, &ids).await?;
    // Projects, outstanding and overdue per client (listClients).
    let projects: Vec<(String, String)> = sqlx::query_as(r#"select f."clientId", b.name from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."clientId" is not null and b."archivedAt" is null and b."parentBoardId" is null"#).fetch_all(db).await?;
    let open: Vec<(String, i32, NaiveDateTime, i64, i64)> = sqlx::query_as(r#"select i."clientId", i."totalCents", i."dueDate",
        coalesce((select sum(p."amountCents") from "InvoicePayment" p where p."invoiceId" = i.id), 0)::bigint,
        coalesce((select sum(n."amountCents") from "CreditNote" n where n."invoiceId" = i.id), 0)::bigint
        from "Invoice" i where i.status = 'SENT'"#).fetch_all(db).await?;
    let counts: Vec<(String, i64)> = sqlx::query_as(r#"select "clientId", count(*) from "Invoice" group by "clientId""#).fetch_all(db).await?;
    let today0 = local_midnight(today());
    let mut items = vec![];
    for c in &clients {
        let o = ob.get(&c.0);
        let st = o.map(|o| o.status.clone()).unwrap_or("DRAFT".into());
        let np = projects.iter().filter(|p| p.0 == c.0).count();
        let projects_txt = plural(np, "project", "projects");
        let owed: Vec<(i64, bool)> = open.iter().filter(|i| i.0 == c.0).map(|i| (fm::invoice_balance("SENT", i.1 as i64, &[i.3], &[i.4]).2, i.2 < today0)).collect();
        let outstanding: i64 = owed.iter().map(|x| x.0).sum();
        let overdue: i64 = owed.iter().filter(|x| x.1).map(|x| x.0).sum();
        let inv_count = counts.iter().find(|x| x.0 == c.0).map(|x| x.1).unwrap_or(0);
        let line = match st.as_str() {
            "OVERDUE" => format!("{projects_txt} · {} overdue", money(overdue, &c.2, false)),
            "CONTRACT_SENT" => {
                let to_invite = client_people(db, &c.0).await?.iter().filter(|p| p.state == "NOT_INVITED" || p.state == "PENDING").count();
                let sent = o.and_then(|o| o.contracts.iter().find(|k| k.status == "SENT"));
                format!("Waiting for signature{}", if to_invite > 0 { format!(" · {to_invite} to invite") } else { sent.filter(|k| !k.waiting_for.is_empty()).map(|k| format!(" · {}", k.waiting_for.join(", "))).unwrap_or_default() })
            }
            "DRAFT" => "New client · contract not sent".into(),
            _ => format!("{projects_txt} · {}", if outstanding > 0 { format!("{} outstanding", money(outstanding, &c.2, false)) } else if inv_count > 0 { "paid up".into() } else { "no invoices yet".into() }),
        };
        let (label, tag) = status_label(&st);
        items.push(json!({ "id": c.0, "href": href(&c.0, "overview"), "name": c.1, "status": label, "tag": tag, "line": line,
            "delayed": st == "OVERDUE", "active": current.as_ref().is_some_and(|x| x.0 == c.0) }));
    }
    for o in &unlinked {
        let name = o["name"].as_str().unwrap_or_default();
        let ended = if o["accessEnded"].as_bool().unwrap_or(false) { " · access ended" } else { "" };
        let same = clients.iter().any(|c| c.1.trim().to_lowercase() == name.trim().to_lowercase());
        items.push(json!({ "id": format!("org-{}", o["id"].as_str().unwrap_or_default()), "href": format!("{BASE}?org={}", o["id"].as_str().unwrap_or_default()), "name": name,
            "status": "Portal only", "tag": "tag-neutral", "delayed": false,
            "line": if same { format!("Portal not linked to the client {name} · link it in Portal settings{ended}") } else { format!("Not set up as a client{ended}") },
            "active": picked_org.as_ref().is_some_and(|p| p["id"] == o["id"]) }));
    }
    out.insert("items".into(), json!(items));
    let Some(c) = current else {
        let o = picked_org.unwrap_or(Value::Null);
        out.insert("kind".into(), json!("org"));
        out.insert("view".into(), json!(if view == "portal" { "portal" } else { "overview" }));
        out.insert("org".into(), o);
        return Ok(Json(Value::Object(out)));
    };
    out.insert("kind".into(), json!("client"));
    let v = if ["billing", "portal"].contains(&view) { view } else { "overview" };
    out.insert("view".into(), json!(v));
    let o = ob.remove_or(&c.0);
    out.insert("client".into(), client_detail(db, &me, &c.0, o, v, &orgs).await?);
    if v == "overview" {
        // The new-invoice dialog opens on its first client: put this one first.
        let mut opts = fin::new_invoice_options(db).await?;
        if let Some(list) = opts["clients"].as_array_mut() { list.sort_by_key(|x| x["id"].as_str() != Some(c.0.as_str())); }
        out.insert("invoiceOptions".into(), opts);
    }
    Ok(Json(Value::Object(out)))
}

trait RemoveOr { fn remove_or(&self, k: &str) -> Ob; }
impl RemoveOr for HashMap<String, Ob> {
    fn remove_or(&self, k: &str) -> Ob {
        self.get(k).map(|o| Ob { status: o.status.clone(), contracts: o.contracts.clone() }).unwrap_or(Ob { status: "DRAFT".into(), contracts: vec![] })
    }
}

// ───────────── Billing rate from a signed contract (lib/contract-billing.ts ensureRateFromContracts) ─────────────

async fn ensure_rate_from_contracts(db: &sqlx::PgPool, client_id: &str, completed: &[String]) -> Result<(), ApiError> {
    if completed.is_empty() { return Ok(()); }
    let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "ClientBillingRate" where "clientId" = $1"#).bind(client_id).fetch_one(db).await?;
    if n > 0 { return Ok(()); }
    let rows: Vec<(String, Option<String>, Option<String>, Option<NaiveDateTime>, Option<String>)> = sqlx::query_as(r#"select id, kind, terms, "completedAt", "createdById" from "Contract" where id = any($1) and status = 'COMPLETED' order by "completedAt" desc nulls last"#)
        .bind(completed).fetch_all(db).await?;
    for (id, kind, terms, done, by) in rows {
        let Some(kind) = as_kind(kind.as_deref()).filter(|k| *k != "LEGAL") else { continue };
        let Some(t) = parse_terms(terms.as_deref()) else { continue };
        let (mode, hourly, fixed, per, ms, retainer): (&str, Option<i32>, Option<i32>, Option<&str>, Option<String>, Option<i32>) = match kind {
            "HOURLY" => match &t.hourly { Some(h) => ("HOURLY", Some(h.rate_cents as i32), None, None, None, None), None => continue },
            "FIXED" => match &t.fixed { Some(f) => ("FIXED", None, Some(f.price_cents as i32), Some("PROJECT"), None, None), None => continue },
            "MILESTONES" => match &t.milestones {
                Some(m) if !m.is_empty() => ("MILESTONES", None, None, None, Some(json!(m.iter().map(|x| json!({ "title": x.title, "feeCents": x.fee_cents, "due": x.due })).collect::<Vec<_>>()).to_string()), None),
                _ => continue,
            },
            "RETAINER" => match &t.retainer { Some(r) => ("RETAINER", None, None, None, None, Some(r.fee_cents as i32)), None => continue },
            _ => continue,
        };
        let from = local_midnight(period_start(done.map(ld).unwrap_or_else(today)));
        let Some(by) = by else { continue };
        sqlx::query(r#"insert into "ClientBillingRate" (id, "clientId", mode, "hourlyRateCents", "fixedPriceCents", "fixedPer", milestones, "retainerCents", "sourceContractId", "appliesFrom", "createdById", "createdAt")
            values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#)
            .bind(util::new_id()).bind(client_id).bind(mode).bind(hourly).bind(fixed).bind(per).bind(ms).bind(retainer).bind(&id).bind(from).bind(by).bind(util::now())
            .execute(db).await?;
        let billing = match mode { "HOURLY" => "TIME", "MILESTONES" => "MILESTONE", _ => "FIXED" };
        sqlx::query(r#"update "Client" set "defaultBilling" = $2 where id = $1"#).bind(client_id).bind(billing).execute(db).await?;
        break;
    }
    Ok(())
}

// ───────────── Billing terms (lib/client-detail.ts) ─────────────

fn terms_line(kind: Option<&str>, raw: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(kind) = kind else { return (None, None) };
    if kind == "LEGAL" { return (Some("Legal only · no fees".into()), None); }
    let Some(t) = parse_terms(raw) else { return (None, None) };
    let cur = t.common.currency.clone();
    let m = |c: i64| crate::contract_text::money(c, &cur);
    let days = t.common.payment_terms_days;
    let pay = if days == 0 { "due on receipt".to_string() } else { format!("{days} days") };
    let line = match kind {
        "HOURLY" => t.hourly.as_ref().map(|h| format!("Hourly {} / h · {pay}", m(h.rate_cents))),
        "MILESTONES" => t.milestones.as_ref().map(|ms| {
            let n = ms.len();
            if n > 1 && ms.iter().all(|x| x.fee_cents == ms[0].fee_cents) && ms[0].fee_cents > 0 { format!("Milestones · {n} × {}", m(ms[0].fee_cents)) }
            else { format!("Milestones · {n} · {}", m(ms.iter().map(|x| x.fee_cents).sum())) }
        }),
        "FIXED" => t.fixed.as_ref().map(|f| format!("Fixed price {} · {pay}", m(f.price_cents))),
        _ => None,
    };
    let payment = match kind {
        "MILESTONES" => Some("None — due when each milestone is delivered".to_string()),
        "FIXED" => Some("None — due on delivery".to_string()),
        _ => Some(if days == 0 { "On receipt of invoice".to_string() } else { format!("Within {days} days of invoice") }),
    };
    (line, payment)
}

// ───────────── One client ─────────────

async fn client_detail(db: &sqlx::PgPool, me: &Me, id: &str, ob: Ob, view: &str, orgs: &[Value]) -> Result<Value, ApiError> {
    let completed: Vec<String> = ob.contracts.iter().filter(|k| k.status == "COMPLETED").map(|k| k.id.clone()).collect();
    ensure_rate_from_contracts(db, id, &completed).await?;
    type C = (String, String, Option<String>, Option<String>, String, i32, Option<String>, bool, bool, String, Option<String>, Option<String>, NaiveDateTime);
    let c: C = sqlx::query_as(r#"select id, name, "billingContact", "billingEmail", currency, "paymentTermsDays", "vatNumber", "vatValid", "reverseCharge", "requiredFields", "tradingNameId", country, "createdAt" from "Client" where id = $1"#)
        .bind(id).fetch_one(db).await?;
    let (cid, name, contact, email, cur) = (c.0.clone(), c.1.clone(), c.2.clone(), c.3.clone(), c.4.clone());
    let admin = me.role == "ADMIN";
    let settings = fin::get_invoicing(db).await?;
    let brand = crate::contracts::brand_by_id(db, c.10.as_deref()).await?;
    let people = client_people(db, &cid).await?;
    let st = ob.status.clone();
    let before = st == "DRAFT" || st == "CONTRACT_SENT";
    let (label, tag) = status_label(&st);
    let created = ld(c.12);
    let sub = [Some(format!("Trading as {}", brand.name)), Some(if before { format!("added {}", d_mmm(created)) } else { format!("client since {}", mmm_yyyy(created)) }), email.clone()]
        .into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let required_ids: Vec<String> = fin::json_list(&c.9);
    let fields: Vec<Value> = settings.custom_fields.iter().map(|f| json!({ "id": f.id, "name": f.name })).collect();
    let edit = json!({ "id": cid, "name": name, "billingContact": contact.clone().unwrap_or_default(), "billingEmail": email.clone().unwrap_or_default(), "currency": cur,
        "paymentTermsDays": c.5, "vatNumber": c.6.clone().unwrap_or_default(), "vatValid": c.7, "reverseCharge": c.8, "requiredFields": required_ids, "country": c.11.clone().unwrap_or_default() });
    // Rate now and next (currentClientRates).
    let hist = rate_history(db, std::slice::from_ref(&cid)).await?;
    let h = hist.get(&cid);
    let now = util::now();
    let rate = rate_at(h, now);
    let next = h.and_then(|h| h.iter().find(|r| r.applies_from > now).cloned());
    let src_title = |r: &fin::RateRow| r.source_contract_id.clone();
    let mut base = json!({
        "id": cid, "name": name, "status": label, "tag": tag, "beforeSigning": before, "sub": sub, "edit": edit, "fields": fields,
        "billingHref": href(&cid, "billing"), "portalHref": href(&cid, "portal"), "overviewHref": href(&cid, "overview"),
        "deletable": admin,
    });
    let obj = base.as_object_mut().unwrap();
    match view {
        "billing" => {
            let cur_p = period_of(today()).0;
            let mut periods: Vec<NaiveDate> = (-6..=6).map(|n| cur_p + Duration::days(14 * n)).collect();
            for r in [rate.as_ref(), next.as_ref()].into_iter().flatten() { let s = period_start(ld(r.applies_from)); if !periods.contains(&s) { periods.push(s); } }
            periods.sort();
            let fmt_rate = |r: &fin::RateRow| -> Value {
                let mut v = serde_json::to_value(r.view()).unwrap_or(Value::Null);
                v["appliesFrom"] = json!(iso(ld(r.applies_from)));
                v["summary"] = json!(fm::rate_summary(Some(&r.view()), &cur));
                v["sourceContractId"] = json!(src_title(r));
                v
            };
            let mut src = Value::Null;
            if let Some(sid) = next.as_ref().or(rate.as_ref()).and_then(|r| r.source_contract_id.clone()) {
                if let Some((t, d)) = sqlx::query_as::<_, (String, Option<NaiveDateTime>)>(r#"select title, "completedAt" from "Contract" where id = $1"#).bind(&sid).fetch_optional(db).await? {
                    src = json!({ "title": t, "signed": d.map(|d| d_mmm_y(ld(d))) });
                }
            }
            let hourly_boards: Vec<String> = sqlx::query_scalar(r#"select f."boardId" from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."clientId" = $1 and f.billing = 'TIME' and b."archivedAt" is null and b."parentBoardId" is null"#).bind(&cid).fetch_all(db).await?;
            let (ps, pl) = period_of(today());
            let sec: i64 = fin::billable_time(db, &hourly_boards, Some(ps), Some(pl)).await?.iter().map(|t| t.sec).sum();
            let legacy: Vec<i32> = sqlx::query_scalar(r#"select "billRateCents" from "ClientRate" where "clientId" = $1"#).bind(&cid).fetch_all(db).await?;
            let legacy = (rate.is_none() && !legacy.is_empty()).then(|| {
                let (lo, hi) = (*legacy.iter().min().unwrap() as i64, *legacy.iter().max().unwrap() as i64);
                if lo == hi { format!("{}/h", money(lo, &cur, false)) } else { format!("{}–{}/h", money(lo, &cur, false), money(hi, &cur, false)) }
            });
            let default_vat = settings.vat_rates.iter().find(|r| r.is_default);
            let required: Vec<String> = settings.custom_fields.iter().filter(|f| required_ids.contains(&f.id) || (f.required && (f.clients.as_str() == Some("all") || f.clients.as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(cid.as_str()))))))
                .map(|f| f.name.clone()).collect();
            obj.insert("billing".into(), json!({
                "currency": cur, "symbol": fm::currency_symbol(&cur), "rate": rate.as_ref().map(fmt_rate), "next": next.as_ref().map(fmt_rate), "fromContract": src,
                "periods": periods.iter().map(|p| json!({ "start": iso(*p), "label": format!("Pay period {} – {}{}", d_mmm(*p), d_mmm(*p + Duration::days(13)), if *p == cur_p { " (this period)" } else { "" }) })).collect::<Vec<_>>(),
                "currentPeriod": iso(cur_p), "periodHours": ((sec as f64 / 3600.0) * 100.0).round() / 100.0, "legacy": legacy,
                "details": [
                    ["Billing contact", contact.clone().unwrap_or("—".into())],
                    ["Email", email.clone().unwrap_or("—".into())],
                    ["Currency", format!("{cur} · {}", fm::currency_symbol(&cur))],
                    ["Payment terms", format!("{} days", c.5)],
                    ["Billing", rate.as_ref().map(|r| fm::rate_mode_label(&r.mode).to_string()).unwrap_or("—".into())],
                    ["Default VAT", if c.8 { "Reverse charge (EU B2B)".to_string() } else { default_vat.map(fm::vat_short).unwrap_or("—".into()) }],
                ],
                "vatLabel": c.6.as_ref().map(|v| format!("VAT {v}")).unwrap_or("VAT number".into()),
                "vat": c.6.as_ref().map(|_| if c.7 { json!(["tag-done", "Valid · HMRC"]) } else { json!(["tag-warning", "Not checked"]) }),
                "required": required,
            }));
        }
        "portal" => {
            let rows: Vec<(String, String, String, String)> = sqlx::query_as(r#"select id, name, kind, "fromAddress" from "TradingName" where "archivedAt" is null order by position, "createdAt""#).fetch_all(db).await?;
            let mut options = vec![json!({ "id": null, "name": "Default branding", "kind": "OMNEXIAR", "sub": "Omnexiar’s name and logo" })];
            options.extend(rows.iter().map(|r| json!({ "id": r.0, "name": r.1, "kind": r.2, "sub": format!("{} · {}", if r.2 == "LEGAL" { "Legal name" } else { "Trading name" }, r.3) })));
            let value = c.10.clone().filter(|t| rows.iter().any(|r| &r.0 == t));
            let linked: Vec<Value> = orgs.iter().filter(|o| o["financeClientId"].as_str() == Some(cid.as_str())).cloned().collect();
            obj.insert("portal".into(), json!({ "options": options, "value": value, "orgs": linked }));
        }
        _ => {
            let overview = overview(db, me, &cid, &name, &cur, &ob, &people, &brand.name, rate.as_ref(), before).await?;
            obj.insert("overview".into(), overview);
        }
    }
    Ok(base)
}

#[allow(clippy::too_many_arguments)]
async fn overview(db: &sqlx::PgPool, me: &Me, cid: &str, name: &str, cur: &str, ob: &Ob, people: &[Person], brand: &str, rate: Option<&fin::RateRow>, before: bool) -> Result<Value, ApiError> {
    let admin = me.role == "ADMIN";
    let can_open = me.privileged();
    let text_btn = |label: &str, href: String| json!({ "label": label, "href": href });
    let contracts = &ob.contracts;
    let joined = people.iter().filter(|p| p.state == "JOINED").count();
    let pending = people.iter().filter(|p| p.state == "PENDING").count();
    let not_inv = people.iter().filter(|p| p.state == "NOT_INVITED").count();
    let in_use = people.iter().filter(|p| p.state == "IN_USE").count();
    let projects: Vec<(String, String, String)> = sqlx::query_as(r#"select b.id, b.name, f.billing from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."clientId" = $1 and b."archivedAt" is null and b."parentBoardId" is null order by b.name"#).bind(cid).fetch_all(db).await?;
    // ── Onboarding ──
    let onboarding = if before {
        let contract = contracts.iter().find(|k| k.status == "SENT").or(contracts.iter().find(|k| k.status == "DRAFT"));
        let sent = ob.status == "CONTRACT_SENT" && contract.is_some_and(|k| k.status == "SENT");
        let body = match contract {
            Some(k) if sent => format!("{} sent{}{}", k.title, k.sent_at.map(|d| format!(" {}", d_mmm(ld(d)))).unwrap_or_default(),
                if k.waiting_for.is_empty() { String::new() } else { format!(" · waiting for {} to sign", k.waiting_for.join(", ")) }),
            Some(k) => format!("{} is a draft. Send it to {name} to sign.", k.title),
            None => format!("No contract yet. Send {name} a contract to start."),
        };
        let action = match contract {
            Some(k) if sent => if admin { Some(text_btn("Send reminder", format!("/contracts/{}", k.id))) } else if can_open { Some(text_btn("Open contract", format!("/contracts/{}", k.id))) } else { None },
            Some(k) => can_open.then(|| text_btn("Open contract", format!("/contracts/{}", k.id))),
            None => admin.then(|| text_btn("New contract", format!("/contracts/new?client={cid}"))),
        };
        json!({ "kind": "steps", "sub": format!("Step 1 of 3 — {}", if sent { "waiting for the client to sign" } else { "send the contract" }), "steps": [
            { "title": "Contract", "body": body, "action": action, "state": "on" },
            { "title": "Portal access", "body": format!("Starts when the contract is signed{}", if people.is_empty() { " · add the people who should sign in".to_string() } else { format!(" · {} will be invited", plural(people.len(), "person", "people")) }), "state": "todo" },
            { "title": "Invoicing", "body": "Unlocks after signing · no invoices yet", "state": "todo" },
        ] })
    } else {
        let contract = contracts.iter().find(|k| k.status == "COMPLETED");
        let portal_open = joined + pending == 0;
        let portal = format!("{} · {joined} joined{}{}{}", plural(people.len(), "person", "people"),
            if pending > 0 { format!(", {} pending", plural(pending, "invite", "invites")) } else { String::new() },
            if not_inv > 0 { format!(", {not_inv} not invited") } else { String::new() }, if in_use > 0 { format!(", {in_use} email in use") } else { String::new() });
        let portal_action = if pending > 0 { Some(json!({ "label": if pending > 1 { "Resend invites" } else { "Resend invite" }, "invite": true, "resend": true })) }
            else if not_inv > 0 { Some(json!({ "label": if portal_open { "Invite people" } else if not_inv > 1 { "Send invites" } else { "Send invite" }, "invite": true, "resend": false })) }
            else if portal_open { Some(text_btn("Invite people", href(cid, "portal"))) } else { None };
        let hourly = projects.iter().any(|p| p.2 == "TIME");
        let last: Option<String> = sqlx::query_scalar(r#"select number from "Invoice" where "clientId" = $1 and status in ('SENT', 'PAID') order by "issueDate" desc limit 1"#).bind(cid).fetch_optional(db).await?;
        let invoicing = format!("Ready · {}", if hourly { format!("next invoice {} (hours)", d_mmm(period_of(today()).0 + Duration::days(14))) } else if let Some(n) = last { format!("last invoice {n}") } else { "no invoices yet".into() });
        json!({ "kind": "done",
            "sub": if contract.is_none() { format!("{name} can be invoiced, but has no signed contract yet") } else if portal_open { format!("{name} can be invoiced · invite their people to open the portal") } else { format!("All steps done — {name} can be invoiced") },
            "steps": [
                { "title": "Contract", "body": contract.map(|k| format!("{} · signed{}", k.title, k.completed_at.map(|d| format!(" {}", d_mmm(ld(d)))).unwrap_or_default())).unwrap_or("No signed contract yet · invoiced without one".into()),
                  "action": if contract.is_none() { Some(text_btn("New contract", "/contracts/new".into())) } else { None }, "state": if contract.is_none() { "warn" } else { "done" } },
                { "title": "Portal access", "body": portal, "action": portal_action, "state": if portal_open { "open" } else { "done" } },
                { "title": "Invoicing", "body": invoicing, "action": text_btn("Create invoice", format!("/finance?tab=invoices&new=1&client={cid}")), "state": "on" },
            ] })
    };
    // ── Billing terms ──
    let listed: Vec<&KContract> = contracts.iter().filter(|k| k.status == "COMPLETED" || k.status == "SENT").collect();
    let ids: Vec<String> = listed.iter().map(|k| k.id.clone()).collect();
    let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(r#"select id, kind, terms from "Contract" where id = any($1)"#).bind(&ids).fetch_all(db).await?;
    let fins: Vec<(String, String)> = sqlx::query_as(r#"select f."contractId", b.name from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."contractId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    struct Term { id: String, title: String, sub: String, terms: Option<String>, payment: Option<String>, signed: bool, sent_at: Option<NaiveDateTime>, waiting: Vec<String> }
    let terms: Vec<Term> = listed.iter().map(|k| {
        let r = rows.iter().find(|r| r.0 == k.id);
        let (line, payment) = terms_line(as_kind(r.and_then(|r| r.1.as_deref())), r.and_then(|r| r.2.as_deref()));
        let projects = fins.iter().filter(|f| f.0 == k.id).map(|f| fin::project_name(&f.1)).collect::<Vec<_>>().join(", ");
        let signed = k.status == "COMPLETED";
        let when = if signed { k.completed_at.map(|d| format!("signed {}", d_mmm_y(ld(d)))).unwrap_or("signed".into()) } else { k.sent_at.map(|d| format!("sent {}", d_mmm_y(ld(d)))).unwrap_or("sent".into()) };
        Term { id: k.id.clone(), title: k.title.clone(), sub: [projects, when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "), terms: line, payment, signed, sent_at: k.sent_at, waiting: k.waiting_for.clone() }
    }).collect();
    let mut term_rows = vec![];
    let mut term_note: Option<Value> = None;
    if before {
        match terms.iter().find(|t| !t.signed) {
            None => term_note = Some(json!(format!("No contract sent yet. {name}’s terms come from the contract you send."))),
            Some(t) => {
                term_rows.push(json!({ "label": "Contract", "sub": ([t.sent_at.map(|d| format!("Sent {}", d_mmm_y(ld(d)))), Some(brand.to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ")),
                    "value": t.title, "href": can_open.then(|| format!("/contracts/{}", t.id)) }));
                if let Some(x) = &t.terms { term_rows.push(json!({ "label": "Billing", "value": x })); }
                if let Some(x) = &t.payment { term_rows.push(json!({ "label": "Payment terms", "value": x })); }
            }
        }
    } else {
        let signed: Vec<&Term> = terms.iter().filter(|t| t.signed).collect();
        if signed.is_empty() {
            match fm::rate_summary(rate.map(|r| r.view()).as_ref(), cur) {
                Some(r) => term_rows.push(json!({ "label": "Client rate", "sub": "Set in Billing settings · no typed contract yet", "value": r })),
                None => term_note = Some(json!({ "text": "The signed contracts don’t set billing terms. ", "link": "Set a rate in Billing settings", "href": href(cid, "billing") })),
            }
        }
        for t in signed { term_rows.push(json!({ "label": t.title, "sub": t.sub, "value": t.terms.clone().unwrap_or("Free text · see contract".into()), "brand": true })); }
    }
    term_rows.push(json!({ "label": "Currency", "value": format!("{cur} · {}", fm::currency_symbol(cur)) }));
    let unsigned_notes: Vec<String> = if before { vec![] } else { terms.iter().filter(|t| !t.signed).map(|t| format!("{}{} was sent{} and applies once {} {}.", t.title,
        t.terms.as_ref().map(|x| format!(" ({x})")).unwrap_or_default(), t.sent_at.map(|d| format!(" on {}", d_mmm(ld(d)))).unwrap_or_default(),
        if t.waiting.is_empty() { "everyone".to_string() } else { t.waiting.join(" and ") }, if t.waiting.len() > 1 { "sign" } else { "signs" })).collect() };
    // ── People ──
    let signer_emails: HashSet<String> = if before {
        let open: Vec<String> = contracts.iter().filter(|k| k.status == "SENT" || k.status == "DRAFT").map(|k| k.id.clone()).collect();
        sqlx::query_scalar::<_, String>(r#"select lower(email) from "Signer" where "contractId" = any($1)"#).bind(&open).fetch_all(db).await?.into_iter().collect()
    } else { HashSet::new() };
    let mut ordered: Vec<&Person> = people.iter().collect();
    if before { ordered.sort_by_key(|p| !signer_emails.contains(&p.email.to_lowercase())); }
    let people_json: Vec<Value> = ordered.iter().map(|p| {
        let (cls, lbl) = if p.state == "IN_USE" { ("tag-delayed", "Email in use") }
            else if before { if signer_emails.contains(&p.email.to_lowercase()) { ("tag-brand", "Signer") } else { ("tag-neutral", "After signing") } }
            else { match p.state { "JOINED" => ("tag-done", "Joined"), "PENDING" => ("tag-warning", "Pending"), _ => ("tag-neutral", "Not invited") } };
        let detail = if p.state == "IN_USE" { "Already has an Omnexiar account · use another email".to_string() } else {
            let d = [p.role.clone().filter(|r| !r.is_empty()), (p.state == "PENDING").then_some(p.invited_at).flatten().map(|d| format!("invited {}", d_mmm(ld(d))))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            if d.is_empty() { p.email.clone() } else { d }
        };
        json!({ "key": p.key, "name": p.name, "email": p.email, "detail": detail, "tag": cls, "label": lbl, "joined": p.state == "JOINED" })
    }).collect();
    // ── Projects & profit (this year) ──
    let profit = if before || projects.is_empty() { Value::Null } else { profit_rows(db, cid, &projects).await? };
    // ── Invoices ──
    type I = (String, String, String, NaiveDateTime, NaiveDateTime, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<String>, i32, String, Option<String>, i64, i64);
    let inv: Vec<I> = sqlx::query_as(r#"select i.id, i.number, i.status, i."issueDate", i."dueDate", i."paidAt", i."sentAt", i."periodLabel", i."totalCents", i.currency, b.name,
        coalesce((select sum(p."amountCents") from "InvoicePayment" p where p."invoiceId" = i.id), 0)::bigint, coalesce((select sum(n."amountCents") from "CreditNote" n where n."invoiceId" = i.id), 0)::bigint
        from "Invoice" i left join "Board" b on b.id = i."boardId" where i."clientId" = $1 and i.status <> 'VOID' order by i."issueDate" desc, i.number desc limit 3"#).bind(cid).fetch_all(db).await?;
    let paid: Vec<(NaiveDateTime, Option<NaiveDateTime>, NaiveDateTime)> = sqlx::query_as(r#"select "issueDate", "sentAt", "paidAt" from "Invoice" where "clientId" = $1 and status = 'PAID' and "paidAt" is not null order by "paidAt" desc limit 12"#).bind(cid).fetch_all(db).await?;
    let days: Vec<i64> = paid.iter().map(|p| (((p.2 - p.1.unwrap_or(p.0)).num_seconds() as f64) / 86400.0).round().max(0.0) as i64).collect();
    let avg = (!days.is_empty()).then(|| ((days.iter().sum::<i64>() as f64) / days.len() as f64).round() as usize);
    let outstanding: i64 = sqlx::query_as::<_, (i32, i64, i64)>(r#"select i."totalCents", coalesce((select sum(p."amountCents") from "InvoicePayment" p where p."invoiceId" = i.id), 0)::bigint,
        coalesce((select sum(n."amountCents") from "CreditNote" n where n."invoiceId" = i.id), 0)::bigint from "Invoice" i where i."clientId" = $1 and i.status = 'SENT'"#).bind(cid).fetch_all(db).await?
        .iter().map(|r| fm::invoice_balance("SENT", r.0 as i64, &[r.1], &[r.2]).2).sum();
    let inv_rows: Vec<Value> = inv.iter().map(|i| {
        let display = fin::display_status(&i.2, i.4);
        let when = match display.as_str() {
            "PAID" => format!("Paid {}", d_mmm(ld(i.5.unwrap_or(i.3)))),
            "DRAFT" => format!("Draft · issue date {}", d_mmm(ld(i.3))),
            "OVERDUE" => format!("Sent {} · overdue since {}", d_mmm(ld(i.6.unwrap_or(i.3))), d_mmm(ld(i.4))),
            _ => format!("Sent {} · due {}", d_mmm(ld(i.6.unwrap_or(i.3))), if (i.4 - i.3).num_seconds() < 86400 { "on receipt".into() } else { d_mmm(ld(i.4)) }),
        };
        let amount = if display == "PAID" || display == "DRAFT" { i.8 as i64 } else { fm::invoice_balance(&i.2, i.8 as i64, &[i.11], &[i.12]).2 };
        let (cls, label) = fm::status_tag(&display);
        json!({ "id": i.0, "title": ([Some(i.1.clone()), i.10.as_ref().map(|b| fin::project_name(b)), i.7.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ")),
            "sub": when, "amount": money(amount, &i.9, false), "tag": cls, "label": label })
    }).collect();
    let inv_sub = if inv_rows.is_empty() { "Nothing to invoice yet".to_string() } else {
        [Some(format!("{} outstanding (inc. VAT)", money(outstanding, cur, false))), avg.map(|d| format!("paid on average in {}", plural(d, "day", "days")))].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    };
    let approvals = if before { Value::Null } else { approvals(db, cid).await? };
    let sent_contract = before.then(|| contracts.iter().find(|k| k.status == "SENT")).flatten();
    Ok(json!({
        "onboarding": onboarding,
        "terms": { "sub": if before { "Take effect when the contract is signed" } else { "Each signed contract sets its own terms" },
            "tag": if before { "tag-warning" } else { "tag-progress" }, "tagLabel": if before { "Not signed yet" } else { "From contracts" },
            "rows": term_rows, "note": term_note, "notes": unsigned_notes },
        "people": { "title": if before { "People to invite" } else { "People & portal access" },
            "sub": if before { "Invited automatically when the contract is signed".to_string() } else { format!("{} · {joined} joined", plural(people.len(), "person", "people")) },
            "add": if before { "Add people" } else { "Invite people" }, "inviteNow": !before,
            "empty": if before { format!("Add the people at {name} who should sign in. They’re invited once the contract is signed.") } else { format!("No one from {name} can sign in yet. Invite people so they can see their boards, invoices and contracts.") },
            "rows": people_json },
        "profit": profit,
        "invoices": { "sub": inv_sub, "rows": inv_rows, "empty": if before { format!("You can invoice {name} once the contract is signed. Need to bill something before that? Use “One-off invoice” above.") } else { format!("No invoices for {name} yet.") } },
        "approvals": approvals,
        "newContract": (!before && admin).then(|| format!("/contracts/new?client={cid}")),
        "invoiceLabel": if before { "One-off invoice" } else { "New invoice" },
        "invoiceHref": format!("/finance?tab=invoices&new=1&client={cid}"),
        "reminder": sent_contract.filter(|_| admin).map(|k| format!("/contracts/{}", k.id)),
    }))
}

/// lib/profit.ts getProfit({ range: "year", clientId }).spanRows for this client's projects: revenue invoiced (ex VAT,
/// company currency, net of credit notes) minus the cost of time (HourlyRate in force that day), approved
/// subcontractor items and approved project expense claims, this calendar year.
async fn profit_rows(db: &sqlx::PgPool, cid: &str, projects: &[(String, String, String)]) -> Result<Value, ApiError> {
    let currency = fin::home_currency(db).await?;
    let t = today();
    let start = local_midnight(NaiveDate::from_ymd_opt(t.year(), 1, 1).unwrap());
    let end = local_midnight(NaiveDate::from_ymd_opt(t.year(), t.month(), 1).unwrap().checked_add_months(chrono::Months::new(1)).unwrap());
    let boards: Vec<(String, Option<String>)> = sqlx::query_as(r#"select id, "parentBoardId" from "Board""#).fetch_all(db).await?;
    let main_of: HashMap<String, String> = boards.into_iter().map(|(id, p)| (id.clone(), p.unwrap_or(id))).collect();
    let main = |b: &str| main_of.get(b).cloned().unwrap_or(b.to_string());
    let mine: HashSet<String> = projects.iter().map(|p| p.0.clone()).collect();
    let mut rev: HashMap<String, i64> = HashMap::new();
    let mut cost: HashMap<String, i64> = HashMap::new();
    let invs: Vec<(String, Option<String>, bool, bool, i64)> = sqlx::query_as(r#"select id, "boardId", "pricesIncludeVat", "reverseCharge", coalesce((select sum(n."amountCents") from "CreditNote" n where n."invoiceId" = i.id), 0)::bigint
        from "Invoice" i where "clientId" = $1 and status in ('SENT', 'PAID') and currency = $2 and "issueDate" >= $3 and "issueDate" < $4"#).bind(cid).bind(&currency).bind(start).bind(end).fetch_all(db).await?;
    for (id, board, incl, rc, credited) in invs {
        let Some(b) = board else { continue };
        let lines: Vec<(f64, i32, f64)> = sqlx::query_as(r#"select qty, "unitCents", "vatPct" from "InvoiceLine" where "invoiceId" = $1"#).bind(&id).fetch_all(db).await?;
        let li: Vec<fm::LineIn> = lines.iter().map(|l| (l.0, l.1 as i64, l.2)).collect();
        let tt = fm::compute_totals(&li, incl, rc);
        let net = if tt.total_cents > 0 { ((credited as f64) * (tt.subtotal_cents as f64) / (tt.total_cents as f64)).round() as i64 } else { 0 };
        *rev.entry(main(&b)).or_default() += tt.subtotal_cents - net;
    }
    let entries: Vec<(String, NaiveDateTime, i32, String)> = sqlx::query_as(r#"select e."userId", e."startedAt", e."durationSec", t."boardId" from "TimeEntry" e join "Task" t on t.id = e."taskId"
        where e."endedAt" is not null and e."startedAt" >= $1 and e."startedAt" < $2"#).bind(start).bind(end).fetch_all(db).await?;
    let entries: Vec<_> = entries.into_iter().filter(|e| mine.contains(&main(&e.3))).collect();
    let users: Vec<String> = entries.iter().map(|e| e.0.clone()).collect::<HashSet<_>>().into_iter().collect();
    let rates: Vec<(String, NaiveDateTime, i32)> = sqlx::query_as(r#"select "userId", "effectiveFrom", "rateCents" from "HourlyRate" where "userId" = any($1) order by "effectiveFrom" desc, "createdAt" desc"#).bind(&users).fetch_all(db).await?;
    for e in &entries {
        let r = rates.iter().find(|r| r.0 == e.0 && r.1 <= e.1).map(|r| r.2).unwrap_or(0);
        *cost.entry(main(&e.3)).or_default() += ((e.2 as f64 / 3600.0) * r as f64).round() as i64;
    }
    let bills: Vec<(i32, Option<String>, Option<String>)> = sqlx::query_as(r#"select l."amountCents", l."boardId", it."boardId" from "SubcontractorInvoiceLine" l join "SubcontractorInvoice" i on i.id = l."invoiceId"
        left join "SubcontractorItem" it on it.id = l."itemId" where l.kind = 'ITEM' and i.status in ('APPROVED', 'PAID') and i.currency = $1 and i."approvedAt" >= $2 and i."approvedAt" < $3"#)
        .bind(&currency).bind(start).bind(end).fetch_all(db).await.unwrap_or_default();
    for (cents, b1, b2) in bills { if let Some(b) = b2.or(b1) { let m = main(&b); if mine.contains(&m) { *cost.entry(m).or_default() += cents as i64; } } }
    let claims: Vec<(i32, String)> = sqlx::query_as(r#"select "amountCents", "boardId" from "ExpenseClaim" where status in ('APPROVED', 'PAID') and currency = $1 and "boardId" is not null and "approvedAt" >= $2 and "approvedAt" < $3"#)
        .bind(&currency).bind(start).bind(end).fetch_all(db).await.unwrap_or_default();
    for (cents, b) in claims { let m = main(&b); if mine.contains(&m) { *cost.entry(m).or_default() += cents as i64; } }
    let rows: Vec<Value> = projects.iter().map(|p| {
        let (r, c) = (rev.get(&p.0).copied().unwrap_or(0), cost.get(&p.0).copied().unwrap_or(0));
        let profit = r - c;
        let margin = (r > 0).then(|| profit as f64 / r as f64);
        json!({ "id": p.0, "name": fin::project_name(&p.1), "type": fm::billing_label(match p.2.as_str() { "FIXED" => "FIXED", "MILESTONE" => "MILESTONE", _ => "TIME" }),
            "rev": money(r, &currency, false), "cost": money(c, &currency, false), "profit": money(profit, &currency, false), "up": profit >= 0,
            "margin": margin.map(|m| format!("{}%", (m * 100.0).round() as i64)).unwrap_or("—".into()),
            "marginTone": match margin { None => "text-muted", Some(m) if m >= 0.3 => "text-delivered", Some(m) if m >= 0.0 => "text-warning", _ => "text-delayed" } })
    }).collect();
    Ok(json!(rows))
}

/// lib/client-detail.ts clientApprovals: deliverables waiting in the portal and what the client did with earlier ones.
async fn approvals(db: &sqlx::PgPool, cid: &str) -> Result<Value, ApiError> {
    let orgs: Vec<String> = sqlx::query_scalar(r#"select id from "ClientOrg" where "financeClientId" = $1"#).bind(cid).fetch_all(db).await?;
    if orgs.is_empty() { return Ok(Value::Null); }
    let boards: Vec<(String, String)> = sqlx::query_as(r#"select b.id, b.name from "Board" b left join "Board" p on p.id = b."parentBoardId" where b."clientOrgId" = any($1) or p."clientOrgId" = any($1)"#).bind(&orgs).fetch_all(db).await?;
    if boards.is_empty() { return Ok(Value::Null); }
    let ids: Vec<String> = boards.iter().map(|b| b.0.clone()).collect();
    let bname = |id: &str| boards.iter().find(|b| b.0 == id).map(|b| fin::project_name(&b.1)).unwrap_or_default();
    let people: Vec<String> = sqlx::query_scalar(r#"select name from "User" where active and "clientOrgId" = any($1)"#).bind(&orgs).fetch_all(db).await?;
    let waiting: Vec<(String, String, String, NaiveDateTime, Option<String>)> = sqlx::query_as(r#"select id, title, "boardId", "clientReviewSince", "clientNote" from "Task" where "boardId" = any($1) and "clientReviewSince" is not null and "archivedAt" is null order by "clientReviewSince" desc"#).bind(&ids).fetch_all(db).await?;
    let acts: Vec<(String, String, String, Option<String>, NaiveDateTime, Option<String>, Option<String>, String, String)> = sqlx::query_as(r#"select a."taskId", a."boardId", a.type, a.data, a."createdAt", a."actorId", u.name, t.title, c.name
        from "TaskActivity" a join "User" u on u.id = a."actorId" join "Task" t on t.id = a."taskId" join "Column" c on c.id = t."columnId"
        where a."boardId" = any($1) and a.type in ('MOVED', 'COMMENTED') and u.role = 'CLIENT' order by a."createdAt" desc limit 60"#).bind(&ids).fetch_all(db).await?;
    let mut items: Vec<Value> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    let (mut n_wait, mut n_changes) = (0, 0);
    for t in &waiting {
        seen.insert(t.0.clone());
        n_wait += 1;
        let sub = [Some(bname(&t.2)), t.4.clone(), Some(format!("sent for approval {}", d_mmm(ld(t.3)))), (!people.is_empty()).then(|| format!("waiting for {}", people.iter().take(2).cloned().collect::<Vec<_>>().join(" or ")))]
            .into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        items.push(json!({ "id": t.0, "title": t.1, "boardId": t.2, "tag": "tag-progress", "label": "Waiting", "sub": sub }));
    }
    for a in &acts {
        let d: Value = a.3.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null);
        let state = if a.2 == "MOVED" && d["by"] == "client approval" { "APPROVED" } else if a.2 == "COMMENTED" && d["kind"] == "changes requested" { "CHANGES" } else { continue };
        if !seen.insert(a.0.clone()) { continue; }
        let who = a.6.clone().unwrap_or("The client".into());
        if state == "APPROVED" {
            items.push(json!({ "id": a.0, "title": a.7, "boardId": a.1, "tag": "tag-done", "label": "Approved", "sub": format!("{} · approved by {who} {}", bname(&a.1), d_mmm(ld(a.4))) }));
        } else {
            n_changes += 1;
            let words: Option<String> = sqlx::query_scalar::<_, String>(r#"select body from "Comment" where "taskId" = $1 and "authorId" = $2 and body like 'Changes requested by%' and abs(extract(epoch from ("createdAt" - $3))) < 60 order by "createdAt" desc limit 1"#)
                .bind(&a.0).bind(&a.5).bind(a.4).fetch_optional(db).await?
                .map(|b| b.split_once(':').map(|x| x.1.trim().to_string()).unwrap_or_default()).filter(|t| !t.is_empty())
                .map(|t| if t.chars().count() > 60 { format!("“{}…”", t.chars().take(57).collect::<String>()) } else { format!("“{t}”") });
            let sub = [Some(bname(&a.1)), Some(format!("{who} requested changes {}{}", d_mmm(ld(a.4)), words.map(|w| format!(": {w}")).unwrap_or_default())), Some(format!("back in {}", a.8))]
                .into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            items.push(json!({ "id": a.0, "title": a.7, "boardId": a.1, "tag": "tag-warning", "label": "Changes requested", "sub": sub }));
        }
    }
    if items.is_empty() { return Ok(Value::Null); }
    items.truncate(6);
    let sub = [Some("Deliverables the client approves in the portal".to_string()), (n_wait > 0).then(|| format!("{n_wait} waiting")), (n_changes > 0).then(|| format!("{n_changes} sent back"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Ok(json!({ "sub": sub, "items": items }))
}
