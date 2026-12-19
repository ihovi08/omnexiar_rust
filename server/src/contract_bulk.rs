//! Contracts, part 2b: Bulk send (src/app/(app)/contracts/bulk/page.tsx, lib/actions/contracts.ts bulkSendContracts).
//! One published template → one contract per recipient, each with its own values, signing link and audit trail.
//! Owners only. Limits come from the database: 10 bulk sends an hour, 200 bulk contracts a day.
use super::editor::{client_for_email, company_name, files_of, has_files, template_clauses, today_label, workspace_files, Files};
use super::*;
use crate::contract_text::{check_rows, clean_value, compose_template, fill_variables, input_variables, RecipientRow};

const MAX_ROWS: usize = 100;
const DAILY: i64 = 200;

#[derive(sqlx::FromRow)]
struct T {
    id: String, name: String, body: String, version: i32, status: String, layout: Option<String>, kind: Option<String>,
    #[sqlx(rename = "brandLogoKey")] logo_key: Option<String>, #[sqlx(rename = "brandLogoName")] logo_name: Option<String>,
    #[sqlx(rename = "brandLetterheadKey")] letter_key: Option<String>, #[sqlx(rename = "brandLetterheadName")] letter_name: Option<String>,
}
const T_SQL: &str = r#"select id, name, body, version, status, layout, kind, "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName"
    from "ContractTemplate" where "deletedAt" is null"#;

/// The page: published templates with their composed text and the values each recipient needs.
pub async fn page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" { return Ok(Json(json!({ "noAccess": true }))); }
    let rows: Vec<T> = sqlx::query_as(&format!(r#"{T_SQL} and status = 'PUBLISHED' order by name"#)).fetch_all(db).await?;
    let mut templates = vec![];
    for t in rows {
        let body = compose_template(&t.name, &t.body, &template_clauses(db, &t.id).await?);
        let variables = input_variables(&format!("{}\n{body}", t.name));
        templates.push(json!({ "id": t.id, "name": t.name, "version": t.version, "body": body, "variables": variables }));
    }
    let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
    Ok(Json(json!({ "templates": templates, "me": { "name": me.name, "email": email }, "companyName": company_name(db).await?, "today": today_label() })))
}

#[derive(Deserialize)]
pub struct InRow { name: String, email: String, #[serde(default)] values: HashMap<String, String> }
#[derive(Deserialize)]
pub struct BulkBody { #[serde(rename = "templateId")] template_id: String, countersign: bool, rows: Vec<InRow> }

/// brandingFingerprint() for a set of files: which logo and letterhead went out (for the audit trail).
fn files_fingerprint(f: &Files) -> Option<String> {
    let dir = std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into());
    let read = |k: &Option<String>| k.as_deref().filter(|k| key_ok(k)).and_then(|k| std::fs::read(std::path::Path::new(&dir).join(k)).ok());
    let h = |b: &[u8]| doc::sha256_hex(b)[..16].to_string();
    let mut parts = vec![];
    if let Some(b) = read(&f.0) { parts.push(format!("logo {} sha256 {}…", f.1.clone().unwrap_or("logo.png".into()), h(&b))); }
    if let Some(b) = read(&f.2) { parts.push(format!("letterhead {} sha256 {}…", f.3.clone().unwrap_or("letterhead.pdf".into()), h(&b))); }
    (!parts.is_empty()).then(|| parts.join("; "))
}

fn batch_id() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut b = [0u8; 9];
    rand::thread_rng().fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub async fn send(State(state): State<Shared>, me: Me, headers: HeaderMap, Json(b): Json<BulkBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "send contracts")?;
    if b.template_id.is_empty() || b.template_id.len() > 40 { return Err(ApiError::bad("Template not found")); }
    if b.rows.is_empty() { return Err(ApiError::bad("Add at least one recipient")); }
    if b.rows.len() > MAX_ROWS { return Err(ApiError::bad(format!("Send to at most {MAX_ROWS} people at once"))); }
    if b.rows.iter().any(|r| r.name.chars().count() > 200 || r.email.chars().count() > 320 || r.values.iter().any(|(k, v)| k.chars().count() > 60 || v.chars().count() > 2000)) {
        return Err(ApiError::bad("Invalid request"));
    }
    let t: T = sqlx::query_as(&format!("{T_SQL} and id = $1")).bind(&b.template_id).fetch_optional(db).await?.ok_or_else(|| ApiError::bad("Template not found"))?;
    if t.status != "PUBLISHED" { return Err(ApiError::bad("Only published templates can be bulk sent. Ask an owner to publish it first.")); }
    let since = |h: i64| util::now() - Duration::hours(h);
    let requests: i64 = sqlx::query_scalar(r#"select count(distinct "bulkBatchId") from "Contract" where "createdById" = $1 and "bulkBatchId" is not null and "createdAt" > $2"#)
        .bind(&me.id).bind(since(1)).fetch_one(db).await?;
    if requests >= 10 { return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many requests. Try again later.".into())); }

    let body = compose_template(&t.name, &t.body, &template_clauses(db, &t.id).await?);
    let variables = input_variables(&format!("{}\n{body}", t.name));
    let rows: Vec<RecipientRow> = b.rows.iter().map(|r| RecipientRow {
        name: clean_value(&r.name).chars().take(100).collect(),
        email: r.email.trim().to_lowercase(),
        values: variables.iter().map(|v| (v.clone(), clean_value(r.values.get(v).map(|s| s.as_str()).unwrap_or("")))).collect(),
    }).collect();
    let mut checks = check_rows(&rows, &variables);
    let my_email: String = sqlx::query_scalar(r#"select lower(email) from "User" where id = $1"#).bind(&me.id).fetch_one(db).await?;
    if b.countersign {
        for (i, r) in rows.iter().enumerate() { if r.email == my_email { checks[i] = Some("You are already the countersigner".into()); } }
    }
    let skipped: Vec<Value> = rows.iter().zip(&checks).enumerate().filter_map(|(i, (r, c))| c.as_ref().map(|e| {
        let who = if !r.email.is_empty() { r.email.clone() } else if !r.name.is_empty() { r.name.clone() } else { format!("row {}", i + 1) };
        json!({ "email": who, "reason": e })
    })).collect();
    let valid: Vec<&RecipientRow> = rows.iter().zip(&checks).filter(|(_, c)| c.is_none()).map(|(r, _)| r).collect();
    if valid.is_empty() { return Ok(Json(json!({ "error": "No rows are ready to send. Fix the highlighted rows and try again.", "skipped": skipped }))); }

    // Daily cap across bulk sends (each contract counts).
    let used: i64 = sqlx::query_scalar(r#"select count(*) from "Contract" where "createdById" = $1 and "bulkBatchId" is not null and "createdAt" > $2"#)
        .bind(&me.id).bind(since(24)).fetch_one(db).await?;
    if used + valid.len() as i64 > DAILY {
        return Err(ApiError::bad(format!("Bulk send is limited to {DAILY} contracts a day. You can send {} more today.", (DAILY - used).max(0))));
    }

    let company = company_name(db).await?;
    let tf = files_of(&t.logo_key, &t.logo_name, &t.letter_key, &t.letter_name);
    let files = if has_files(&tf) { tf } else { workspace_files(db).await? };
    let brand_note = files_fingerprint(&files);
    let batch = batch_id();
    let emails: Vec<String> = valid.iter().map(|r| r.email.clone()).collect();
    let verified: Vec<(String, String)> = sqlx::query_as(r#"select id, lower(email) from "User" where lower(email) = any($1) and "emailVerifiedAt" is not null and active"#)
        .bind(&emails).fetch_all(db).await?;
    let who = actor(&state, &me).await?;
    let m = meta(&headers);
    let layout = (t.layout.as_deref() == Some("SIMPLE")).then_some("SIMPLE");
    let kind = as_kind(t.kind.as_deref());
    let today = today_label();
    let (mut sent, mut failed) = (vec![], vec![]);
    for r in valid {
        let mut values: Vec<(String, String)> = r.values.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        values.extend([("signer.name".into(), r.name.clone()), ("signer.email".into(), r.email.clone()), ("today".into(), today.clone()), ("company.name".into(), company.clone())]);
        let title: String = fill_variables(&t.name, &values).chars().take(200).collect();
        let text = fill_variables(&body, &values);
        if let Some(v) = doc::template_variables(&format!("{title}\n{text}")).first() {
            failed.push(json!({ "email": r.email, "reason": format!("Missing {{{{{v}}}}}") }));
            continue;
        }
        let res: Result<String, ApiError> = async {
            let hash = document_hash(&title, &text);
            // Trading as: the recipient's client's trading name (Omnexiar when they aren't a known client).
            let client = client_for_email(db, &r.email).await?;
            let tn: Option<String> = match &client {
                Some(c) => sqlx::query_scalar(r#"select "tradingNameId" from "Client" where id = $1"#).bind(c).fetch_optional(db).await?.flatten(),
                None => None,
            };
            let brand = brand_by_id(db, tn.as_deref()).await?;
            let brand = if tn.is_some() && brand.id != tn { omnexiar_brand() } else { brand };
            let snapshot = serde_json::to_string(&brand).unwrap();
            let id = util::new_id();
            let mut signers = vec![(r.name.clone(), r.email.clone(), verified.iter().find(|u| u.1 == r.email).map(|u| u.0.clone()), 0)];
            if b.countersign { signers.push((me.name.clone(), my_email.clone(), Some(me.id.clone()), 1)); }
            let now = util::now();
            let mut tx = db.begin().await?;
            sqlx::query(r#"insert into "Contract" (id, title, body, status, sequential, "createdById", "createdAt", "sentAt", "documentHash", "templateId", "bulkBatchId",
                           "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName", "tradingNameId", "brandSnapshot", layout, kind)
                           values ($1,$2,$3,'SENT',$4,$5,$6,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)"#)
                .bind(&id).bind(&title).bind(&text).bind(b.countersign).bind(&me.id).bind(now).bind(&hash).bind(&t.id).bind(&batch)
                .bind(&files.0).bind(&files.1).bind(&files.2).bind(&files.3).bind(&brand.id).bind(&snapshot).bind(layout).bind(kind)
                .execute(&mut *tx).await?;
            for s in &signers {
                sqlx::query(r#"insert into "Signer" (id, "contractId", name, email, "userId", "order", token, status) values ($1,$2,$3,$4,$5,$6,$7,'PENDING')"#)
                    .bind(util::new_id()).bind(&id).bind(&s.0).bind(&s.1).bind(&s.2).bind(s.3).bind(new_token()).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            append_event(db, &id, "CREATED", &who, Some(&format!("bulk send {batch} · template “{}” v{}", t.name, t.version)), &m).await?;
            let detail = format!("document sha256 {hash}; {} signer(s){}; trading as {}{}", signers.len(), if b.countersign { ", sequential" } else { "" }, brand.name,
                brand_note.as_ref().map(|n| format!("; branding {n}")).unwrap_or_default());
            append_event(db, &id, "SENT", &who, Some(&detail), &m).await?;
            let all = signers_of(db, &id).await?;
            for s in all.iter().filter(|s| active_ids(b.countersign, &all).contains(&s.id)) { invite(db, &title, s, &me.name, false).await?; }
            Ok(id)
        }.await;
        match res {
            Ok(id) => sent.push(json!({ "email": r.email, "id": id })),
            Err(e) => { eprintln!("[bulk-send] {}", e.1); failed.push(json!({ "email": r.email, "reason": "Couldn't create this contract" })); }
        }
    }
    if !sent.is_empty() {
        sqlx::query(r#"update "ContractTemplate" set "usedCount" = "usedCount" + $2 where id = $1"#).bind(&t.id).bind(sent.len() as i32).execute(db).await?;
    }
    Ok(Json(json!({ "sent": sent, "skipped": skipped, "failed": failed, "batchId": batch })))
}
