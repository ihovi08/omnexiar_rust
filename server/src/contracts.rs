//! Contracts, part 1: the list with folders (src/app/(app)/contracts/page.tsx, components/contracts/Folders.tsx),
//! the contract page (contracts/[id]/page.tsx, ContractBanners.tsx, DocumentBody.tsx, lib/contract-ui.ts) and its
//! actions (lib/actions/contracts.ts: send, remind, void, delete, duplicate; lib/actions/contract-folders.ts).
//! Rules: owners (ADMIN) create, send, void, delete and organise; managers see every contract; members see the ones
//! they created or sign. Signers are emailed their signature request (mail_contracts.rs); signers who are workspace
//! users also get an inbox notification, and owners can copy the personal signing links from the contract page.
use crate::auth::Me;
use crate::contract_doc::{self as doc, as_kind, contract_document, document_hash, event_hash, kind_label, parse_terms, terms_summary, GENESIS};
use crate::shared::{audit, notify, Notify};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{extract::{Path, Query, State}, http::HeaderMap, Json};
use chrono::{Duration, Local, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const MAX_FOLDER_DEPTH: usize = 5;

#[path = "contract_editor.rs"]
pub mod editor;
#[path = "contract_templates.rs"]
pub mod templates;
#[path = "contract_bulk.rs"]
pub mod bulk;
#[path = "contract_pdf.rs"]
pub mod pdf;
#[path = "contract_sealing.rs"]
pub mod sealing;
#[path = "contract_signing.rs"]
pub mod signing;
#[path = "contract_branding.rs"]
pub mod branding;

fn fmt(d: NaiveDateTime, f: &str) -> String { Local.from_utc_datetime(&d).format(f).to_string() }
pub(crate) fn first_name(n: &str) -> String { n.split_whitespace().next().unwrap_or(n).to_string() }
pub(crate) fn and_list(xs: &[String]) -> String {
    match xs.len() { 0 => String::new(), 1 => xs[0].clone(), n => format!("{} and {}", xs[..n - 1].join(", "), xs[n - 1]) }
}
/// "Ikram Hossain <ikram@…>" → "Ikram Hossain"
fn display_actor(a: &str) -> String {
    match (a.rfind('<'), a.ends_with('>')) { (Some(i), true) if i > 0 => a[..i].trim_end().to_string(), _ => a.to_string() }
}
fn status_label(s: &str) -> String {
    match s { "DRAFT" => "Draft", "SENT" => "Sent", "COMPLETED" => "Completed", "DECLINED" => "Declined", "VOIDED" => "Voided", _ => s }.to_string()
}
pub(crate) fn owner_only(me: &Me, what: &str) -> Result<(), ApiError> {
    if me.role == "ADMIN" { Ok(()) } else { Err(ApiError::forbidden(format!("Only owners can {what}."))) }
}
pub(crate) async fn actor(state: &Shared, me: &Me) -> Result<String, ApiError> {
    let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_one(&state.db).await?;
    Ok(format!("{} <{}>", me.name, email))
}

/// requestMeta(): the client's address (x-real-ip, set by the proxy) and user agent, for the audit trail.
pub struct Meta { ip: Option<String>, ua: Option<String> }
pub fn meta(h: &HeaderMap) -> Meta {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(|s| s.to_string()).filter(|s| !s.is_empty());
    Meta { ip: get("x-real-ip"), ua: get("user-agent").map(|u| u.chars().take(300).collect()) }
}

/// appendEvent(): one more link in the contract's hash chain. Retries on a (contractId, seq) collision.
pub async fn append_event(db: &sqlx::PgPool, contract_id: &str, action: &str, actor: &str, detail: Option<&str>, m: &Meta) -> Result<(), ApiError> {
    for attempt in 0..5 {
        let r: Result<(), sqlx::Error> = async {
            let mut tx = db.begin().await?;
            let last: Option<(i32, String)> = sqlx::query_as(r#"select seq, hash from "AuditEvent" where "contractId" = $1 order by seq desc limit 1"#)
                .bind(contract_id).fetch_optional(&mut *tx).await?;
            let seq = last.as_ref().map(|l| l.0).unwrap_or(0) + 1;
            let prev = last.map(|l| l.1).unwrap_or_else(|| GENESIS.to_string());
            let now = util::now();
            let created = now - Duration::nanoseconds((now.and_utc().timestamp_subsec_nanos() % 1_000_000) as i64);
            let hash = event_hash(&prev, contract_id, seq, action, actor, detail, m.ip.as_deref(), m.ua.as_deref(), created);
            sqlx::query(r#"insert into "AuditEvent" (id, "contractId", seq, action, actor, detail, ip, "userAgent", "createdAt", "prevHash", hash) values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)"#)
                .bind(util::new_id()).bind(contract_id).bind(seq).bind(action).bind(actor).bind(detail).bind(&m.ip).bind(&m.ua).bind(created).bind(&prev).bind(&hash)
                .execute(&mut *tx).await?;
            tx.commit().await
        }.await;
        match r {
            Ok(()) => return Ok(()),
            Err(e) if attempt == 4 => return Err(e.into()),
            Err(_) => continue,
        }
    }
    Ok(())
}

// ───────────── Folders (lib/contract-folders.ts) ─────────────

pub(crate) struct Folder { id: String, name: String, parent: Option<String>, depth: usize, path: String, children: Vec<String> }

/// Flat rows → tree in name order with "Parent / Child" paths (orphans are top level). Returns folders in tree order.
pub(crate) fn build_tree(rows: Vec<(String, String, Option<String>)>) -> (Vec<String>, HashMap<String, Folder>) {
    let mut by: HashMap<String, Folder> = rows.into_iter().map(|(id, name, parent)| (id.clone(), Folder { id, name, parent, depth: 0, path: String::new(), children: vec![] })).collect();
    let ids: Vec<String> = by.keys().cloned().collect();
    let mut roots = vec![];
    for id in &ids {
        let p = by[id].parent.clone().filter(|p| by.contains_key(p));
        match p { Some(p) => by.get_mut(&p).unwrap().children.push(id.clone()), None => roots.push(id.clone()) }
    }
    fn walk(list: &mut Vec<String>, by: &mut HashMap<String, Folder>, depth: usize, prefix: &str, flat: &mut Vec<String>) {
        list.sort_by(|a, b| by[a].name.to_lowercase().cmp(&by[b].name.to_lowercase()).then(by[a].name.cmp(&by[b].name)));
        for id in list.iter() {
            let f = by.get_mut(id).unwrap();
            f.depth = depth;
            f.path = if prefix.is_empty() { f.name.clone() } else { format!("{prefix} / {}", f.name) };
            let path = f.path.clone();
            let mut kids = std::mem::take(&mut f.children);
            flat.push(id.clone());
            walk(&mut kids, by, depth + 1, &path, flat);
            by.get_mut(id).unwrap().children = kids;
        }
    }
    let mut flat = vec![];
    walk(&mut roots, &mut by, 0, "", &mut flat);
    (flat, by)
}
pub(crate) fn descendants(by: &HashMap<String, Folder>, id: &str) -> Vec<String> {
    let mut out = vec![id.to_string()];
    for c in &by[id].children { out.extend(descendants(by, c)); }
    out
}
pub(crate) async fn folder_rows(db: &sqlx::PgPool) -> Result<Vec<(String, String, Option<String>)>, ApiError> {
    Ok(sqlx::query_as(r#"select id, name, "parentId" from "ContractFolder""#).fetch_all(db).await?)
}

// ───────────── List ─────────────

#[derive(Deserialize)]
pub struct ListQ { folder: Option<String> }

type Row = (String, String, String, NaiveDateTime, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<String>, String, String, String, Option<NaiveDateTime>);

pub async fn list(State(state): State<Shared>, me: Me, Query(q): Query<ListQ>) -> ApiResult<Value> {
    let db = &state.db;
    let rows: Vec<Row> = sqlx::query_as(
        r#"select c.id, c.title, c.status, c."createdAt", c."sentAt", c."completedAt", c."folderId", c."createdById", u.name, u.role,
                  (select max(e."createdAt") from "AuditEvent" e where e."contractId" = c.id)
           from "Contract" c join "User" u on u.id = c."createdById"
           where $2 or c."createdById" = $1 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $1)
           order by c."createdAt" desc"#,
    ).bind(&me.id).bind(me.privileged()).fetch_all(db).await?;
    let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let signers: Vec<(String, String, String)> = sqlx::query_as(r#"select "contractId", status, lower(email) from "Signer" where "contractId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    let mut sig: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for (c, st, e) in signers { sig.entry(c).or_default().push((st, e)); }

    // Waiting for your signature: your turn on a sent contract.
    let mine: Vec<(String, String, String, bool, String, String)> = sqlx::query_as(
        r#"select s.id, s.token, c.title, c.sequential, c.id, u.name from "Signer" s join "Contract" c on c.id = s."contractId" join "User" u on u.id = c."createdById"
           where s."userId" = $1 and s.status in ('PENDING','VIEWED') and c.status = 'SENT'"#,
    ).bind(&me.id).fetch_all(db).await?;
    let mut to_sign = vec![];
    for (sid, token, title, seq, cid, from) in mine {
        let turn = if !seq { true } else {
            let first: Option<String> = sqlx::query_scalar(r#"select id from "Signer" where "contractId" = $1 and status <> 'SIGNED' order by "order" limit 1"#).bind(&cid).fetch_optional(db).await?;
            first.as_deref() == Some(sid.as_str())
        };
        if turn { to_sign.push(json!({ "id": sid, "title": title, "from": from, "token": token })); }
    }

    // Client column: a signer's client (contact or portal user), else a linked project's or billing rate's client, else the title's tail.
    let emails: Vec<String> = sig.values().flatten().map(|x| x.1.clone()).collect::<HashSet<_>>().into_iter().collect();
    let mut client_by_email: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
        r#"select lower(cc.email), c.name from "ClientContact" cc join "Client" c on c.id = cc."clientId" where lower(cc.email) = any($1)"#,
    ).bind(&emails).fetch_all(db).await?.into_iter().collect();
    for (e, n) in sqlx::query_as::<_, (String, String)>(
        r#"select lower(u.email), c.name from "User" u join "ClientOrg" o on o.id = u."clientOrgId" join "Client" c on c.id = o."financeClientId" where lower(u.email) = any($1)"#,
    ).bind(&emails).fetch_all(db).await? { client_by_email.entry(e).or_insert(n); }
    let mut client_by_contract: HashMap<String, String> = HashMap::new();
    for (cid, n) in sqlx::query_as::<_, (String, String)>(r#"select r."sourceContractId", c.name from "ClientBillingRate" r join "Client" c on c.id = r."clientId" where r."sourceContractId" = any($1)"#).bind(&ids).fetch_all(db).await? { client_by_contract.insert(cid, n); }
    for (cid, n) in sqlx::query_as::<_, (String, String)>(r#"select f."contractId", c.name from "BoardFinance" f join "Client" c on c.id = f."clientId" where f."contractId" = any($1)"#).bind(&ids).fetch_all(db).await? { client_by_contract.insert(cid, n); }
    let client_by_name: HashMap<String, String> = sqlx::query_scalar::<_, String>(r#"select name from "Client""#).fetch_all(db).await?.into_iter().map(|n| (n.to_lowercase(), n)).collect();
    let from_title = |t: &str| -> Option<String> {
        let tail = [" — ", " – ", " - "].iter().filter_map(|sep| t.rfind(sep).map(|i| (i, sep.len()))).max_by_key(|x| x.0).map(|(i, l)| &t[i + l..]).unwrap_or(t);
        client_by_name.get(&tail.trim().to_lowercase()).cloned()
    };

    let can_create = me.role == "ADMIN";
    let last_activity = |r: &Row| [Some(r.3), r.4, r.5, r.10].into_iter().flatten().max().unwrap();
    let mut rows = rows;
    rows.sort_by_key(|r| std::cmp::Reverse(last_activity(r)));

    let to_send: Vec<Value> = if can_create {
        rows.iter().filter(|r| r.2 == "DRAFT" && r.7 != me.id && r.9 != "ADMIN")
            .map(|r| json!({ "id": r.0, "title": r.1, "note": format!("Drafted by {} · waiting for {} to send", r.8, first_name(&me.name)) })).collect()
    } else { vec![] };

    // Folders: counts include subfolders; members only see folders that hold contracts they can see.
    let (flat, by) = build_tree(folder_rows(db).await?);
    let mut direct: HashMap<String, usize> = HashMap::new();
    for r in &rows { if let Some(f) = &r.6 { *direct.entry(f.clone()).or_default() += 1; } }
    let total = |id: &str| descendants(&by, id).iter().map(|d| direct.get(d).copied().unwrap_or(0)).sum::<usize>();
    let shown: Vec<&String> = flat.iter().filter(|id| can_create || total(id) > 0).collect();
    let shown_set: HashSet<&str> = shown.iter().map(|s| s.as_str()).collect();
    let items: Vec<Value> = shown.iter().map(|id| {
        let f = &by[*id];
        json!({ "id": f.id, "name": f.name, "depth": f.depth, "parentId": f.parent, "count": total(id), "hasChildren": f.children.iter().any(|c| shown_set.contains(c.as_str())) })
    }).collect();
    let current = match q.folder.as_deref() {
        Some("none") => "none".to_string(),
        Some(f) if shown_set.contains(f) => f.to_string(),
        _ => "all".to_string(),
    };
    let folder = by.get(&current);
    let mut crumbs = vec![];
    let mut cur = folder;
    while let Some(f) = cur { crumbs.insert(0, json!({ "id": f.id, "name": f.name })); cur = f.parent.as_ref().and_then(|p| by.get(p)); }
    let subfolders: Vec<Value> = folder.map(|f| f.children.iter().filter(|c| shown_set.contains(c.as_str())).map(|c| json!({ "id": c, "name": by[c].name, "count": total(c) })).collect()).unwrap_or_default();
    let unfiled = rows.iter().filter(|r| r.6.is_none()).count();
    let contracts: Vec<Value> = rows.iter()
        .filter(|r| match current.as_str() { "all" => true, "none" => r.6.is_none(), f => r.6.as_deref() == Some(f) })
        .map(|r| {
            let s = sig.get(&r.0).cloned().unwrap_or_default();
            let client = s.iter().find_map(|x| client_by_email.get(&x.1).cloned()).or_else(|| client_by_contract.get(&r.0).cloned()).or_else(|| from_title(&r.1));
            json!({
                "id": r.0, "title": r.1, "status": r.2, "statusLabel": status_label(&r.2), "folderId": r.6,
                "folderPath": r.6.as_ref().and_then(|f| by.get(f)).map(|f| f.path.clone()),
                "client": client, "owner": r.8, "signed": s.iter().filter(|x| x.0 == "SIGNED").count(), "signers": s.len(),
                "lastActivity": fmt(last_activity(r), "%-d %b %Y"),
            })
        }).collect();
    Ok(Json(json!({
        "canCreate": can_create, "toSend": to_send, "toSign": to_sign,
        "folders": items, "current": current, "allCount": rows.len(), "unfiledCount": unfiled,
        "folder": folder.map(|f| json!({ "id": f.id, "name": f.name, "depth": f.depth })), "crumbs": crumbs, "subfolders": subfolders,
        "paths": flat.iter().map(|id| json!({ "id": id, "path": by[id].path })).collect::<Vec<_>>(),
        "contracts": contracts,
    })))
}

// ───────────── Contract page ─────────────

#[derive(sqlx::FromRow)]
pub(crate) struct C {
    id: String, title: String, body: String, status: String, sequential: bool, #[sqlx(rename = "documentHash")] document_hash: Option<String>,
    #[sqlx(rename = "hasPdf")] has_pdf: bool, #[sqlx(rename = "finalPdfHash")] final_pdf_hash: Option<String>, #[sqlx(rename = "createdById")] created_by_id: String,
    #[sqlx(rename = "createdAt")] created_at: NaiveDateTime, #[sqlx(rename = "sentAt")] sent_at: Option<NaiveDateTime>, #[sqlx(rename = "completedAt")] completed_at: Option<NaiveDateTime>,
    #[sqlx(rename = "voidReason")] void_reason: Option<String>, #[sqlx(rename = "folderId")] folder_id: Option<String>, #[sqlx(rename = "tradingNameId")] trading_name_id: Option<String>,
    #[sqlx(rename = "brandSnapshot")] brand_snapshot: Option<String>, kind: Option<String>, terms: Option<String>, layout: Option<String>,
    #[sqlx(rename = "templateId")] template_id: Option<String>, #[sqlx(rename = "brandLogoKey")] brand_logo_key: Option<String>, #[sqlx(rename = "brandLogoName")] brand_logo_name: Option<String>,
    #[sqlx(rename = "brandLetterheadKey")] brand_letterhead_key: Option<String>, #[sqlx(rename = "brandLetterheadName")] brand_letterhead_name: Option<String>,
    #[sqlx(rename = "creatorName")] creator_name: String, #[sqlx(rename = "creatorRole")] creator_role: String,
}
pub(crate) const C_SQL: &str = r#"select c.id, c.title, c.body, c.status, c.sequential, c."documentHash", c."finalPdf" is not null as "hasPdf", c."finalPdfHash", c."createdById",
    c."createdAt", c."sentAt", c."completedAt", c."voidReason", c."folderId", c."tradingNameId", c."brandSnapshot", c.kind, c.terms, c.layout, c."templateId",
    c."brandLogoKey", c."brandLogoName", c."brandLetterheadKey", c."brandLetterheadName", u.name as "creatorName", u.role as "creatorRole"
    from "Contract" c join "User" u on u.id = c."createdById" where c.id = $1"#;

#[derive(sqlx::FromRow, Clone)]
pub(crate) struct S {
    id: String, name: String, email: String, #[sqlx(rename = "userId")] user_id: Option<String>, order: i32, token: String, status: String,
    #[sqlx(rename = "lastRemindedAt")] last_reminded_at: Option<NaiveDateTime>, #[sqlx(rename = "authMethod")] auth_method: Option<String>,
    #[sqlx(rename = "signedAt")] signed_at: Option<NaiveDateTime>, #[sqlx(rename = "declineReason")] decline_reason: Option<String>, ip: Option<String>,
}
pub(crate) async fn signers_of(db: &sqlx::PgPool, id: &str) -> Result<Vec<S>, ApiError> {
    Ok(sqlx::query_as(r#"select id, name, email, "userId", "order", token, status, "lastRemindedAt", "authMethod", "signedAt", "declineReason", ip from "Signer" where "contractId" = $1 order by "order""#)
        .bind(id).fetch_all(db).await?)
}

#[derive(sqlx::FromRow)]
struct E {
    id: String, seq: i32, action: String, actor: String, detail: Option<String>, ip: Option<String>, #[sqlx(rename = "userAgent")] user_agent: Option<String>,
    #[sqlx(rename = "createdAt")] created_at: NaiveDateTime, #[sqlx(rename = "prevHash")] prev_hash: String, hash: String,
}

/// Whose turn it is: everyone unsigned (in parallel), or the first unsigned signer (in order).
fn active_ids(sequential: bool, signers: &[S]) -> Vec<String> {
    let mut pending: Vec<&S> = signers.iter().filter(|s| s.status != "SIGNED").collect();
    pending.sort_by_key(|s| s.order);
    pending.iter().take(if sequential { 1 } else { usize::MAX }).map(|s| s.id.clone()).collect()
}

/// signerStates(): Waiting / Next / Later / Signed / Declined / Voided / Not needed / Not sent.
fn signer_state(status: &str, sequential: bool, signers: &[S], s: &S) -> &'static str {
    let active = active_ids(sequential, signers);
    let mut pending: Vec<&S> = signers.iter().filter(|s| s.status != "SIGNED").collect();
    pending.sort_by_key(|s| s.order);
    if s.status == "SIGNED" { "SIGNED" }
    else if s.status == "DECLINED" { "DECLINED" }
    else if status == "DRAFT" { "NOT_SENT" }
    else if status == "VOIDED" { if active.contains(&s.id) { "VOIDED" } else { "NOT_NEEDED" } }
    else if status != "SENT" { "NOT_NEEDED" }
    else if active.contains(&s.id) { "WAITING" }
    else if pending.iter().position(|p| p.id == s.id) == Some(1) { "NEXT" } else { "LATER" }
}
fn state_label(s: &str) -> &'static str {
    match s { "NOT_SENT" => "Not sent", "WAITING" => "Waiting", "NEXT" => "Next", "LATER" => "Later", "SIGNED" => "Signed", "DECLINED" => "Declined", "VOIDED" => "Voided", _ => "Not needed" }
}

/// Labels matching OUT_OF_SCOPE_RE = /out[- ]of[- ]scope|change request/i.
pub(crate) fn out_of_scope(labels: &str) -> bool {
    let l = labels.to_lowercase();
    l.contains("change request") || ["out of scope", "out-of scope", "out of-scope", "out-of-scope"].iter().any(|p| l.contains(p))
}
/// "38 h", "12.5 h"
pub(crate) fn fmt_hours(sec: i64) -> String {
    let h = sec as f64 / 3600.0;
    if h >= 10.0 || h.fract() == 0.0 { format!("{} h", h.round() as i64) } else { format!("{h:.1} h") }
}

pub async fn detail(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let c: C = sqlx::query_as(C_SQL).bind(&id).fetch_optional(db).await?.ok_or_else(|| ApiError::not_found("Contract not found"))?;
    let signers = signers_of(db, &id).await?;
    let my = signers.iter().find(|s| s.user_id.as_deref() == Some(me.id.as_str())).cloned();
    let is_owner = c.created_by_id == me.id;
    if !is_owner && my.is_none() && !me.privileged() { return Err(ApiError::not_found("Contract not found")); }
    let events: Vec<E> = sqlx::query_as(r#"select id, seq, action, actor, detail, ip, "userAgent", "createdAt", "prevHash", hash from "AuditEvent" where "contractId" = $1 order by seq"#)
        .bind(&id).fetch_all(db).await?;

    // verifyChain()
    let mut prev = GENESIS.to_string();
    let mut broken: Option<i32> = None;
    for e in &events {
        if e.prev_hash != prev || event_hash(&e.prev_hash, &c.id, e.seq, &e.action, &e.actor, e.detail.as_deref(), e.ip.as_deref(), e.user_agent.as_deref(), e.created_at) != e.hash {
            broken = Some(e.seq);
            break;
        }
        prev = e.hash.clone();
    }

    let can_manage = me.role == "ADMIN";
    let kind = as_kind(c.kind.as_deref());
    let terms = parse_terms(c.terms.as_deref());
    let key_terms = terms_summary(kind, terms.as_ref());
    let trading_name = brand_of(db, &c).await?.filter(|b| b["kind"] != "OMNEXIAR").map(|b| b["name"].as_str().unwrap_or_default().to_string());

    let active = active_ids(c.sequential, &signers);
    let by_email = |action: &str, email: &str| events.iter().find(|e| e.action == action && e.actor.to_lowercase().ends_with(&format!("<{}>", email.to_lowercase())));
    let waiting: Vec<&S> = if c.status == "SENT" { signers.iter().filter(|s| active.contains(&s.id)).collect() } else { vec![] };
    let decliner = signers.iter().find(|s| s.status == "DECLINED");
    let declined_at = decliner.and_then(|d| by_email("DECLINED", &d.email)).map(|e| e.created_at);
    let void_event = if c.status == "VOIDED" { events.iter().rev().find(|e| e.action == "VOIDED") } else { None };
    let signed_count = signers.iter().filter(|s| s.status == "SIGNED").count();
    let name_for = |s: &S| if s.user_id.as_deref() == Some(me.id.as_str()) { "you".to_string() } else { s.name.clone() };
    let last_signed = signers.iter().filter_map(|s| s.signed_at).max();
    let waiting_since = if c.sequential && last_signed.is_some() { last_signed } else { c.sent_at };

    let mut subtitle = vec![format!("by {}", c.creator_name)];
    subtitle.push(match c.sent_at { Some(d) => format!("sent {}", fmt(d, "%-d %b %Y")), None => format!("created {}", fmt(c.created_at, "%-d %b %Y")) });
    if let Some(d) = c.completed_at { subtitle.push(format!("signed {}", fmt(d, "%-d %b %Y"))); }
    if !waiting.is_empty() { subtitle.push(format!("waiting for {}", and_list(&waiting.iter().map(|s| name_for(s)).collect::<Vec<_>>()))); }
    if let Some(d) = decliner { subtitle.push(format!("declined by {}", name_for(d))); }
    if let Some(e) = void_event { subtitle.push(format!("voided {}", fmt(e.created_at, "%-d %b %Y"))); }
    if let Some(t) = &trading_name { subtitle.push(t.clone()); }

    // Banners.
    let waiting_banner = (!waiting.is_empty()).then(|| {
        let title = format!("Waiting for {} to sign{}", and_list(&waiting.iter().map(|s| name_for(s)).collect::<Vec<_>>()), waiting_since.map(|d| format!(" since {}", fmt(d, "%-d %b"))).unwrap_or_default());
        let mut body = waiting.iter().map(|s| {
            let me_ = s.user_id.as_deref() == Some(me.id.as_str());
            let viewed = by_email("VIEWED", &s.email);
            format!("{} {}.", if me_ { "You".to_string() } else { first_name(&s.name) },
                match viewed { Some(v) => format!("opened it on {}", fmt(v.created_at, "%-d %b")), None if me_ => "haven’t opened it yet".into(), None => "hasn’t opened it yet".into() })
        }).collect::<Vec<_>>().join(" ");
        if let Some(r) = waiting.iter().filter_map(|s| s.last_reminded_at).max() { body.push_str(&format!(" A reminder went out on {}.", fmt(r, "%-d %b"))); }
        if c.sequential {
            if let Some(next) = signers.iter().find(|s| signer_state(&c.status, c.sequential, &signers, s) == "NEXT") {
                body.push_str(&format!(" {} next.", if next.user_id.as_deref() == Some(me.id.as_str()) { "You sign".to_string() } else { format!("{} signs", first_name(&next.name)) }));
            }
        }
        let links: Vec<Value> = if can_manage {
            waiting.iter().take(3).map(|s| json!({ "token": s.token, "label": if waiting.len() == 1 { "Copy signing link".to_string() } else { format!("Copy {}’s link", first_name(&s.name)) } })).collect()
        } else { vec![] };
        json!({ "title": title, "body": body, "links": links })
    });
    let declined_banner = (c.status == "DECLINED").then(|| {
        let who = decliner.map(|d| { let n = name_for(d); if n == "you" { "You".to_string() } else { n } }).unwrap_or("A signer".into());
        let title = format!("{who} declined to sign{}", declined_at.map(|d| format!(" on {}", fmt(d, "%-d %b"))).unwrap_or_default());
        let body = format!("{}{}{}",
            decliner.and_then(|d| d.decline_reason.clone()).map(|r| format!("Reason: “{r}” ")).unwrap_or("No reason given. ".into()),
            if can_manage { "Edit the contract and send a new version, or void it. " } else { "" },
            if signed_count == 0 { "Nothing was signed.".to_string() } else { format!("{signed_count} of {} had signed before.", signers.len()) });
        let message = decliner.filter(|d| d.user_id.as_deref() != Some(me.id.as_str()))
            .map(|d| json!({ "label": format!("Message {}", first_name(&d.name)), "href": format!("mailto:{}?subject={}", d.email, urlencode(&c.title)) }));
        json!({ "title": title, "body": body, "message": message })
    });
    let voided_banner = (c.status == "VOIDED").then(|| {
        let title = format!("Voided{}", void_event.map(|e| format!(" by {} on {}", display_actor(&e.actor), fmt(e.created_at, "%-d %b %Y"))).unwrap_or_default());
        let body = format!("{}{}{}",
            c.void_reason.as_ref().map(|r| format!("Reason: “{r}” ")).unwrap_or("No reason given. ".into()),
            if c.sent_at.is_some() { "The signing links no longer work; signers see “This signing link no longer works”. " } else { "" },
            if signed_count == 0 { "Nothing was signed.".to_string() } else { format!("{signed_count} of {} had signed before.", signers.len()) });
        json!({ "title": title, "body": body })
    });

    // Scope warning: time logged on out-of-scope tasks of the boards linked to this contract.
    let scope = if can_manage && c.status != "DRAFT" && c.status != "VOIDED" { scope_of(db, &c.id).await? } else { None };
    let scope = match scope { Some(s) => Some(editor::scope_view(db, &c, &me.id, s).await?), None => None };

    // Seal box: the stored PDF's PAdES seal checked again on every view (integrity, signature, nothing appended,
    // and signed by the certificate recorded when it was sealed).
    let seal = if c.has_pdf {
        let (pdf, fp): (Option<Vec<u8>>, Option<String>) = sqlx::query_as(r#"select "finalPdf", "sealCertFingerprint" from "Contract" where id = $1"#).bind(&c.id).fetch_one(db).await?;
        let v = match pdf { Some(p) => tokio::task::spawn_blocking(move || crate::seal::verify(&p)).await.unwrap_or_default(), None => Default::default() };
        let ok = v.integrity && v.signature_valid && v.covers_whole_file && v.cert_fingerprint.is_some() && v.cert_fingerprint == fp;
        let by = v.signer.as_deref().map(|dn| dn.split(", ").find_map(|p| p.strip_prefix("CN=")).unwrap_or(dn).to_string()).unwrap_or_else(|| "the platform seal".into());
        let at = v.signing_time.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|d| format!(" at {}", fmt(d.naive_utc(), "%-d %b %Y %H:%M:%S"))).unwrap_or_default();
        json!({ "kind": "pdf", "ok": ok, "title": if ok { "Digitally sealed & intact" } else { "Seal verification failed" },
            "body": format!("Digital seal (PAdES standard) by {by}{at}."), "hash": c.final_pdf_hash })
    } else if c.status != "DRAFT" {
        let sent_like = c.status == "SENT" || c.status == "COMPLETED";
        json!({ "kind": "none", "title": if sent_like { "Not sealed yet" } else { "Not sealed" },
            "body": if sent_like { "The PDF is sealed with a PAdES seal after the last signature." }
                else if c.status == "DECLINED" { if signed_count == 0 { "Nothing was signed, so no seal was applied." } else { "The contract stopped before everyone signed, so no seal was applied." } }
                else if signed_count == 0 { "Voided before anyone signed. The contract text and audit trail are kept." } else { "Voided before everyone signed. The contract text and audit trail are kept." } })
    } else { Value::Null };

    let states: Vec<&str> = signers.iter().map(|s| signer_state(&c.status, c.sequential, &signers, s)).collect();
    let signer_rows: Vec<Value> = signers.iter().enumerate().map(|(i, s)| {
        let st = states[i];
        let via = if s.user_id.is_some() { "workspace login" } else { "email code" };
        let viewed = by_email("VIEWED", &s.email);
        let prev = if i > 0 { signers.get(i - 1) } else { None };
        let prev_name = prev.map(|p| first_name(&p.name)).unwrap_or("the signer before".into());
        let detail = match st {
            "SIGNED" if s.signed_at.is_some() => format!("Signed {} · {}{}", fmt(s.signed_at.unwrap(), "%-d %b %Y %H:%M"), if s.auth_method.as_deref() == Some("SESSION") { "workspace login" } else { "email code" }, s.ip.as_ref().map(|ip| format!(" · IP {ip}")).unwrap_or_default()),
            "DECLINED" => format!("Declined{} · {via}{}", match (declined_at, decliner) { (Some(d), Some(x)) if x.id == s.id => format!(" {}", fmt(d, "%-d %b %Y %H:%M")), _ => String::new() }, if s.decline_reason.is_some() { " · reason added" } else { "" }),
            "WAITING" => match viewed { Some(v) => format!("Viewed {} · not signed yet", fmt(v.created_at, "%-d %b %Y %H:%M")), None => "Not opened yet".into() },
            "NEXT" | "LATER" => format!("Signs after {prev_name} · {via}"),
            "VOIDED" => "Link disabled when the contract was voided".into(),
            "NOT_NEEDED" => match (c.status.as_str(), decliner) { ("DECLINED", Some(d)) => format!("The contract stopped when {} declined", first_name(&d.name)), ("VOIDED", _) => "Not needed: the contract was voided".into(), _ => "Not needed".into() },
            _ => format!("Signs {} · {via}", if c.sequential { if i == 0 { "first".to_string() } else { format!("after {prev_name}") } } else { "with the others".into() }),
        };
        json!({ "id": s.id, "name": s.name, "email": s.email, "order": s.order, "state": st, "label": state_label(st), "detail": detail })
    }).collect();

    let needs_seal = !c.has_pdf && !signers.is_empty() && signers.iter().all(|s| s.status == "SIGNED");
    let can_send = can_manage && (is_owner || c.creator_role != "ADMIN");
    let my_sign = my.filter(|_| c.status == "SENT" || c.status == "COMPLETED").map(|s| {
        let turn = active.contains(&s.id) && c.status == "SENT";
        json!({ "token": s.token, "label": if turn { "Review & sign" } else { "Signing link" } })
    });
    let short = |h: &str| format!("{}…{}", &h[..4.min(h.len())], &h[h.len().saturating_sub(4)..]);
    let audit_rows: Vec<Value> = events.iter().map(|e| json!({
        "id": e.id, "action": e.action.replacen('_', " ", 1).to_lowercase(), "time": fmt(e.created_at, "%-d %b %H:%M:%S"),
        "actor": e.actor, "who": display_actor(&e.actor), "detail": e.detail, "seq": e.seq, "hash": e.hash, "short": short(&e.hash),
    })).collect();
    let full = contract_document(c.kind.as_deref(), c.terms.as_deref(), &c.body);

    Ok(Json(json!({
        "id": c.id, "title": c.title, "status": c.status, "statusLabel": status_label(&c.status),
        "kindLabel": kind.map(kind_label), "subtitle": subtitle.join(" · "),
        "canManage": can_manage, "isOwner": is_owner, "canSend": can_send, "canDelete": can_manage, "needsSeal": needs_seal, "hasPdf": c.has_pdf,
        "mySign": my_sign, "waiting": waiting_banner, "declined": declined_banner, "voided": voided_banner, "scope": scope, "seal": seal,
        "documentHash": c.document_hash.as_ref().map(|h| format!("{}…{}", &h[..8.min(h.len())], &h[h.len().saturating_sub(4)..])),
        "blocks": doc::blocks_json(&full), "keyTerms": key_terms.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "sequential": c.sequential, "signers": signer_rows, "audit": audit_rows, "chainValid": broken.is_none(), "brokenAt": broken,
    })))
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub(crate) async fn scope_of(db: &sqlx::PgPool, contract_id: &str) -> Result<Option<Value>, ApiError> {
    let links: Vec<(String, String)> = sqlx::query_as(r#"select b.id, b.name from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."contractId" = $1 and b."archivedAt" is null"#)
        .bind(contract_id).fetch_all(db).await?;
    if links.is_empty() { return Ok(None); }
    let ids: Vec<String> = links.iter().map(|l| l.0.clone()).collect();
    let tasks: Vec<(String, String, String, String, i64)> = sqlx::query_as(
        r#"select t.id, t.title, t."boardId", t.labels, coalesce((select sum(e."durationSec") from "TimeEntry" e where e."taskId" = t.id and e."endedAt" is not null), 0)::bigint
           from "Task" t where t."boardId" = any($1) and t.labels is not null and t."archivedAt" is null"#,
    ).bind(&ids).fetch_all(db).await?;
    let mut flagged: Vec<_> = tasks.into_iter().filter(|t| out_of_scope(&t.3) && t.4 > 0).collect();
    if flagged.is_empty() { return Ok(None); }
    flagged.sort_by_key(|t| std::cmp::Reverse(t.4));
    let name: HashMap<String, String> = links.into_iter().collect();
    let mut boards: Vec<String> = vec![];
    for t in &flagged { let n = name[&t.2].clone(); if !boards.contains(&n) { boards.push(n); } }
    let total: i64 = flagged.iter().map(|t| t.4).sum();
    Ok(Some(json!({
        "boards": boards, "totalHours": fmt_hours(total),
        "tasks": flagged.iter().map(|t| json!({ "id": t.0, "title": t.1, "boardId": t.2, "boardName": name[&t.2], "hours": fmt_hours(t.4) })).collect::<Vec<_>>(),
    })))
}

// ───────────── Trading name and branding (lib/contracts/trading.ts, branding.ts) ─────────────

/// TradingBrand, field order as JSON.stringify writes it (Contract.brandSnapshot).
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Brand {
    pub(crate) id: Option<String>, pub(crate) kind: String, pub(crate) name: String, has_logo: bool, pub(crate) logo_key: Option<String>, colors: Colors, font: String,
    sender_name: String, pub(crate) from_address: String, reply_to: Option<String>, pub(crate) legal_footer: String, website: Option<String>, powered_by: bool,
}
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Colors { brand: String, navy: String, body: String, soft: String, line: String }

pub(crate) fn omnexiar_brand() -> Brand {
    Brand {
        id: None, kind: "OMNEXIAR".into(), name: "Omnexiar".into(), has_logo: false, logo_key: None,
        colors: Colors { brand: "#1268DC".into(), navy: "#0D0D0D".into(), body: "#4D4D4D".into(), soft: "#F2F2F2".into(), line: "#E0E0E0".into() },
        font: "Instrument Sans".into(), sender_name: "Omnexiar".into(), from_address: "no-reply@omnexiar.com".into(), reply_to: None,
        legal_footer: "ROMBI PIXEL LTD · Co. No. 15947340 · Suite A, 82 James Carter Road, Bury St. Edmunds, IP28 7DE".into(), website: None, powered_by: false,
    }
}
pub(crate) async fn brand_by_id(db: &sqlx::PgPool, id: Option<&str>) -> Result<Brand, ApiError> {
    let Some(id) = id else { return Ok(omnexiar_brand()) };
    type T = (String, String, String, Option<String>, String, String, String, String, String, String, String, String, Option<String>, String, Option<String>, bool);
    let r: Option<T> = sqlx::query_as(r#"select id, name, kind, "logoKey", "brandColor", "navyColor", "bodyColor", "softColor", "lineColor", font, "senderName", "fromAddress", "replyTo", "legalFooter", website, "poweredBy" from "TradingName" where id = $1 and "archivedAt" is null"#)
        .bind(id).fetch_optional(db).await?;
    Ok(match r {
        Some(r) => Brand {
            id: Some(r.0), kind: if r.2 == "LEGAL" { "LEGAL".into() } else { "TRADING".into() }, name: r.1, has_logo: r.3.is_some(), logo_key: r.3,
            colors: Colors { brand: r.4, navy: r.5, body: r.6, soft: r.7, line: r.8 }, font: r.9, sender_name: r.10, from_address: r.11, reply_to: r.12,
            legal_footer: r.13, website: r.14, powered_by: r.15,
        },
        None => omnexiar_brand(),
    })
}
/// contractBrand(): the frozen copy, else the live trading name, else Omnexiar. None only when nothing is set.
async fn brand_of(db: &sqlx::PgPool, c: &C) -> Result<Option<Value>, ApiError> {
    if let Some(b) = c.brand_snapshot.as_deref().and_then(|s| serde_json::from_str::<Brand>(s).ok()) { return Ok(Some(serde_json::to_value(b).unwrap())); }
    Ok(Some(serde_json::to_value(brand_by_id(db, c.trading_name_id.as_deref()).await?).unwrap()))
}

pub(crate) fn key_ok(k: &str) -> bool { k.len() == 48 && k.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
/// brandingFingerprint(): which logo and letterhead files the contract went out with (for the audit trail).
fn branding_fingerprint(c: &C) -> Option<String> {
    let dir = std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into());
    let read = |k: &Option<String>| k.as_deref().filter(|k| key_ok(k)).and_then(|k| std::fs::read(std::path::Path::new(&dir).join(k)).ok());
    let h = |b: &[u8]| doc::sha256_hex(b)[..16].to_string();
    let mut parts = vec![];
    if let Some(b) = read(&c.brand_logo_key) { parts.push(format!("logo {} sha256 {}…", c.brand_logo_name.clone().unwrap_or("logo.png".into()), h(&b))); }
    if let Some(b) = read(&c.brand_letterhead_key) { parts.push(format!("letterhead {} sha256 {}…", c.brand_letterhead_name.clone().unwrap_or("letterhead.pdf".into()), h(&b))); }
    (!parts.is_empty()).then(|| parts.join("; "))
}

// ───────────── Actions ─────────────

pub(crate) async fn load(db: &sqlx::PgPool, id: &str) -> Result<C, ApiError> {
    sqlx::query_as(C_SQL).bind(id).fetch_optional(db).await?.ok_or_else(|| ApiError::not_found("Not found"))
}

/// sendContract: freezes the text (document hash) and the trading name, then asks whoever's turn it is to sign.
pub async fn send(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "send contracts")?;
    let c = load(db, &id).await?;
    if c.created_by_id != me.id && c.creator_role == "ADMIN" { return Err(ApiError::not_found("Not found")); }
    if c.status != "DRAFT" { return Err(ApiError::bad("Already sent")); }
    let full = contract_document(c.kind.as_deref(), c.terms.as_deref(), &c.body);
    let missing = doc::template_variables(&format!("{}\n{}", c.title, full));
    if !missing.is_empty() {
        return Err(ApiError::bad(format!("Fill in {} before sending.", missing.iter().take(3).map(|v| format!("{{{{{v}}}}}")).collect::<Vec<_>>().join(", "))));
    }
    let who = actor(&state, &me).await?;
    let sent_today: i64 = sqlx::query_scalar(r#"select count(*) from "AuditEvent" where action = 'SENT' and actor = $1 and "createdAt" > $2"#)
        .bind(&who).bind(util::now() - Duration::hours(24)).fetch_one(db).await?;
    if sent_today >= 20 { return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "You’ve sent 20 contracts today. Try again tomorrow.".into())); }
    let hash = document_hash(&c.title, &full);
    // Freeze the trading name as it is now (an unknown or removed one falls back to Omnexiar).
    let brand = brand_by_id(db, c.trading_name_id.as_deref()).await?;
    let brand = if c.trading_name_id.is_some() && brand.id != c.trading_name_id { omnexiar_brand() } else { brand };
    let snapshot = serde_json::to_string(&brand).unwrap();
    let signers = signers_of(db, &id).await?;
    let updated = sqlx::query(r#"update "Contract" set status = 'SENT', "sentAt" = $2, "documentHash" = $3, "tradingNameId" = $4, "brandSnapshot" = $5 where id = $1 and status = 'DRAFT'"#)
        .bind(&id).bind(util::now()).bind(&hash).bind(&brand.id).bind(&snapshot).execute(db).await?;
    if updated.rows_affected() != 1 { return Err(ApiError::bad("Already sent")); }
    let detail = format!("document sha256 {hash}; {} signer(s){}; trading as {}{}{}", signers.len(), if c.sequential { ", sequential" } else { "" }, brand.name,
        if c.layout.as_deref() == Some("SIMPLE") { ", Simple agreement layout" } else { "" },
        branding_fingerprint(&c).map(|b| format!("; branding {b}")).unwrap_or_default());
    append_event(db, &id, "SENT", &who, Some(&detail), &meta(&headers)).await?;
    // The contract is sent once it is saved as SENT; an email that fails is reported, not treated as a failed send.
    let mut failed: Vec<String> = vec![];
    for s in signers.iter().filter(|s| active_ids(c.sequential, &signers).contains(&s.id)) {
        if !invite(db, &c.title, s, &me.name, false).await? { failed.push(s.email.clone()); }
    }
    if !failed.is_empty() { return Ok(Json(json!({ "ok": true, "warning": format!("Sent, but the email to {} failed. Use Send reminder.", failed.join(", ")) }))); }
    Ok(Json(json!({ "ok": true })))
}

/// inviteSigner(): the inbox notice and the signature request email. Ok(false) when the email didn't go out.
async fn invite(db: &sqlx::PgPool, title: &str, s: &S, from: &str, reminder: bool) -> Result<bool, ApiError> {
    notify(db, &[s.user_id.clone()], Notify {
        kind: "SIGN_REQUEST", title: format!("{from} {} “{title}”", if reminder { "reminds you to sign" } else { "asked you to sign" }),
        body: None, href: format!("/sign/{}", s.token), actor_name: Some(from.to_string()),
    }, None).await?;
    match crate::mail_contracts::signer_invite(db, &s.id, &s.name, &s.email, &s.token, title, from, reminder).await {
        Ok(()) => Ok(true),
        Err(e) => { eprintln!("[contract] invitation email failed {}: {e}", s.email); Ok(false) }
    }
}

/// "Send reminder": reminds everyone whose turn it is (6 hours apart per signer).
pub async fn remind(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "send reminders")?;
    let c = load(db, &id).await?;
    if c.status != "SENT" { return Err(ApiError::bad("Only sent contracts can be reminded")); }
    let signers = signers_of(db, &id).await?;
    let due: Vec<&S> = signers.iter().filter(|s| active_ids(c.sequential, &signers).contains(&s.id)).collect();
    if due.is_empty() { return Err(ApiError::bad("Everyone has signed")); }
    let who = actor(&state, &me).await?;
    let now = util::now();
    for s in due {
        if s.last_reminded_at.is_some_and(|t| now - t < Duration::hours(6)) {
            return Err(ApiError::bad("A reminder was sent recently. You can remind again 6 hours after the last one."));
        }
        sqlx::query(r#"update "Signer" set "lastRemindedAt" = $2 where id = $1"#).bind(&s.id).bind(now).execute(db).await?;
        if !invite(db, &c.title, s, &me.name, true).await? { return Err(ApiError::bad(format!("Couldn't email {}. Try again in a minute.", s.email))); }
        append_event(db, &id, "REMINDED", &who, Some(&format!("reminder to {}", s.email)), &meta(&headers)).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct VoidBody { reason: Option<String> }

pub async fn void(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>, Json(b): Json<VoidBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "void contracts")?;
    let c = load(db, &id).await?;
    if c.status == "COMPLETED" || c.status == "VOIDED" { return Err(ApiError::bad("Contract can no longer be voided")); }
    let reason: String = b.reason.unwrap_or_default().chars().take(500).collect();
    let r = sqlx::query(r#"update "Contract" set status = 'VOIDED', "voidReason" = $2 where id = $1 and status in ('SENT','DECLINED','DRAFT')"#)
        .bind(&id).bind(Some(&reason).filter(|r| !r.is_empty())).execute(db).await?;
    if r.rows_affected() != 1 { return Err(ApiError::bad("Contract can no longer be voided")); }
    append_event(db, &id, "VOIDED", &actor(&state, &me).await?, Some(&reason).filter(|r| !r.is_empty()).map(|r| r.as_str()), &meta(&headers)).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Delete: your own draft (anyone), or any contract (owners). Projects linked to it keep running without it.
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let c = load(db, &id).await?;
    if c.status == "DRAFT" && c.created_by_id == me.id {
        sqlx::query(r#"delete from "Contract" where id = $1"#).bind(&id).execute(db).await?;
        return Ok(Json(json!({ "ok": true })));
    }
    owner_only(&me, "delete contracts")?;
    let recent: i64 = sqlx::query_scalar(r#"select count(*) from "SecurityEvent" where action = 'CONTRACT_DELETED' and "actorId" = $1 and "createdAt" > $2"#)
        .bind(&me.id).bind(util::now() - Duration::seconds(60)).fetch_one(db).await?;
    if recent >= 20 { return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many deletes. Wait a minute and try again.".into())); }
    let mut tx = db.begin().await?;
    sqlx::query(r#"update "BoardFinance" set "contractId" = null where "contractId" = $1"#).bind(&id).execute(&mut *tx).await?;
    sqlx::query(r#"delete from "Contract" where id = $1"#).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(db, "CONTRACT_DELETED", "CONTRACTS", Some((&me.id, &me.name)), Some((&c.id, &c.title)), Some(&format!("was {}", c.status.to_lowercase()))).await;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) fn new_token() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

/// Copy as a new draft ("Edit and resend", "Duplicate as new draft"): same text, terms, branding and signers, fresh links.
pub async fn duplicate(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "create contracts")?;
    let c = load(db, &id).await?;
    let who = actor(&state, &me).await?;
    let copies: i64 = sqlx::query_scalar(r#"select count(*) from "AuditEvent" where action = 'CREATED' and actor = $1 and detail like 'copy of %' and "createdAt" > $2"#)
        .bind(&who).bind(util::now() - Duration::hours(1)).fetch_one(db).await?;
    if copies >= 30 { return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many copies this hour. Try again later.".into())); }
    let signers = signers_of(db, &id).await?;
    let new_id = util::new_id();
    let key = |k: &Option<String>| k.clone().filter(|k| key_ok(k));
    let (logo, letter) = (key(&c.brand_logo_key), key(&c.brand_letterhead_key));
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "Contract" (id, title, body, status, sequential, "createdById", "createdAt", "templateId", "folderId", "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName", "tradingNameId", "brandSnapshot", layout, kind, terms)
                   values ($1,$2,$3,'DRAFT',$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)"#)
        .bind(&new_id).bind(&c.title).bind(&c.body).bind(c.sequential).bind(&me.id).bind(util::now()).bind(&c.template_id).bind(&c.folder_id)
        .bind(&logo).bind(logo.as_ref().map(|_| c.brand_logo_name.clone().unwrap_or("logo.png".into())))
        .bind(&letter).bind(letter.as_ref().map(|_| c.brand_letterhead_name.clone().unwrap_or("letterhead.pdf".into())))
        .bind(&c.trading_name_id).bind(&c.brand_snapshot).bind(&c.layout).bind(&c.kind).bind(&c.terms)
        .execute(&mut *tx).await?;
    for s in &signers {
        sqlx::query(r#"insert into "Signer" (id, "contractId", name, email, "userId", "order", token, status) values ($1,$2,$3,$4,$5,$6,$7,'PENDING')"#)
            .bind(util::new_id()).bind(&new_id).bind(&s.name).bind(&s.email).bind(&s.user_id).bind(s.order).bind(new_token()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    append_event(db, &new_id, "CREATED", &who, Some(&format!("copy of “{}” (was {})", c.title, c.status.to_lowercase())), &meta(&headers)).await?;
    Ok(Json(json!({ "id": new_id })))
}

#[derive(Deserialize)]
pub struct MoveBody { #[serde(rename = "folderId")] folder_id: Option<String> }

/// Moving only changes where the contract is filed: never its text, hash or signatures.
pub async fn move_contract(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<MoveBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "organise contracts")?;
    let folder = b.folder_id.filter(|f| !f.is_empty());
    if let Some(f) = &folder {
        let ok: Option<String> = sqlx::query_scalar(r#"select id from "ContractFolder" where id = $1"#).bind(f).fetch_optional(db).await?;
        if ok.is_none() { return Err(ApiError::bad("Unknown folder")); }
    }
    let title: Option<String> = sqlx::query_scalar(r#"update "Contract" set "folderId" = $2 where id = $1 returning title"#).bind(&id).bind(&folder).fetch_optional(db).await?;
    let title = title.ok_or_else(|| ApiError::not_found("Not found"))?;
    Ok(Json(json!({ "ok": format!("“{title}” moved.") })))
}

// ───────────── Folder actions (lib/actions/contract-folders.ts) ─────────────

fn folder_name(n: &str) -> Result<String, ApiError> {
    let n = n.trim();
    if n.is_empty() { return Err(ApiError::bad("Give the folder a name")); }
    if n.chars().count() > 60 { return Err(ApiError::bad("Keep folder names under 60 characters")); }
    if n.contains('/') || n.contains('\\') { return Err(ApiError::bad("Folder names can’t contain / or \\")); }
    Ok(n.to_string())
}
async fn name_taken(db: &sqlx::PgPool, name: &str, parent: &Option<String>, except: Option<&str>) -> Result<bool, ApiError> {
    let r: Option<String> = sqlx::query_scalar(r#"select id from "ContractFolder" where "parentId" is not distinct from $1 and name = $2 and id <> coalesce($3, '')"#)
        .bind(parent).bind(name).bind(except).fetch_optional(db).await?;
    Ok(r.is_some())
}

#[derive(Deserialize)]
pub struct NewFolder { name: String, #[serde(rename = "parentId")] parent_id: Option<String> }

pub async fn create_folder(State(state): State<Shared>, me: Me, Json(b): Json<NewFolder>) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can organise contracts")); }
    let name = folder_name(&b.name)?;
    let parent = b.parent_id.filter(|p| !p.is_empty());
    let mut depth = 0;
    let mut cur = parent.clone();
    while let Some(id) = cur {
        let p: Option<Option<String>> = sqlx::query_scalar(r#"select "parentId" from "ContractFolder" where id = $1"#).bind(&id).fetch_optional(db).await?;
        cur = p.ok_or_else(|| ApiError::bad("Unknown folder"))?;
        depth += 1;
    }
    if depth >= MAX_FOLDER_DEPTH { return Err(ApiError::bad(format!("Folders can be nested {MAX_FOLDER_DEPTH} levels deep"))); }
    if name_taken(db, &name, &parent, None).await? { return Err(ApiError::bad(format!("There’s already a folder called “{name}” here"))); }
    let id = util::new_id();
    sqlx::query(r#"insert into "ContractFolder" (id, name, "parentId", "createdById", "createdAt") values ($1,$2,$3,$4,$5)"#)
        .bind(&id).bind(&name).bind(&parent).bind(&me.id).bind(util::now()).execute(db).await?;
    audit(db, "SETTINGS_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some((&id, &format!("Contract folder {name}"))), Some("created")).await;
    Ok(Json(json!({ "id": id, "ok": format!("Folder “{name}” created.") })))
}

#[derive(Deserialize)]
pub struct Rename { name: String }

pub async fn rename_folder(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<Rename>) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can organise contracts")); }
    let name = folder_name(&b.name)?;
    let parent: Option<Option<String>> = sqlx::query_scalar(r#"select "parentId" from "ContractFolder" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let parent = parent.ok_or_else(|| ApiError::bad("Unknown folder"))?;
    if name_taken(db, &name, &parent, Some(&id)).await? { return Err(ApiError::bad(format!("There’s already a folder called “{name}” here"))); }
    sqlx::query(r#"update "ContractFolder" set name = $2 where id = $1"#).bind(&id).bind(&name).execute(db).await?;
    Ok(Json(json!({ "ok": "Folder renamed." })))
}

/// Deleting a folder never deletes contracts: its contracts and subfolders move up to the parent folder.
pub async fn delete_folder(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can organise contracts")); }
    let f: Option<(String, Option<String>)> = sqlx::query_as(r#"select name, "parentId" from "ContractFolder" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let (name, parent) = f.ok_or_else(|| ApiError::bad("Unknown folder"))?;
    let clash: Option<String> = sqlx::query_scalar(
        r#"select k.name from "ContractFolder" k where k."parentId" = $1 and exists (select 1 from "ContractFolder" o where o."parentId" is not distinct from $2 and o.name = k.name and o.id <> $1) limit 1"#,
    ).bind(&id).bind(&parent).fetch_optional(db).await?;
    if let Some(n) = clash { return Err(ApiError::bad(format!("Rename “{n}” first — the folder above already has one with that name"))); }
    let mut tx = db.begin().await?;
    sqlx::query(r#"update "Contract" set "folderId" = $2 where "folderId" = $1"#).bind(&id).bind(&parent).execute(&mut *tx).await?;
    sqlx::query(r#"update "ContractFolder" set "parentId" = $2 where "parentId" = $1"#).bind(&id).bind(&parent).execute(&mut *tx).await?;
    sqlx::query(r#"delete from "ContractFolder" where id = $1"#).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(db, "SETTINGS_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some((&id, &format!("Contract folder {name}"))), Some("deleted; contents moved up")).await;
    Ok(Json(json!({ "ok": format!("“{name}” deleted. Its contracts moved up a level."), "parentId": parent })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers() {
        assert_eq!(display_actor("Ikram Hossain <ikram@x.test>"), "Ikram Hossain");
        assert_eq!(and_list(&["a".into(), "b".into(), "c".into()]), "a, b and c");
        assert_eq!(fmt_hours(45000), "13 h");
        assert_eq!(fmt_hours(5400), "1.5 h");
        assert!(out_of_scope("design, Out-of-scope"));
    }
}
