//! Cards shared in chat (src/lib/chat-refs.ts, Cards.tsx; Figma 2091:6728 attach menu → Task, Contract or invoice).
//! A message stores only refKind + refId. Every viewer gets the card resolved against their OWN access, so someone
//! who can't open the item never sees its title or link (staff rules; client accounts aren't in the Rust build).
use crate::chat::{can_access, guard, like_pattern, valid_id};
use crate::{auth::Me, ApiError, ApiResult, Shared};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const REF_KINDS: [&str; 3] = ["TASK", "CONTRACT", "INVOICE"];
pub fn is_ref_kind(k: &str) -> bool { REF_KINDS.contains(&k) }

fn contract_status(s: &str) -> String {
    match s { "DRAFT" => "Draft", "SENT" => "Out for signature", "COMPLETED" => "Signed", "DECLINED" => "Declined", "VOIDED" => "Voided", o => o }.to_string()
}
fn invoice_status(s: &str) -> String {
    match s { "DRAFT" => "Draft", "SENT" => "Sent", "PAID" => "Paid", "VOID" => "Void", o => o }.to_string()
}

async fn module_on(db: &sqlx::PgPool, kind: &str) -> Result<bool, ApiError> {
    let key = match kind { "TASK" => "boards", "CONTRACT" => "contracts", _ => "invoicing" };
    let row: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(db).await?;
    Ok(row.and_then(|(v,)| serde_json::from_str::<HashMap<String, Value>>(&v).ok()).and_then(|m| m.get(key).cloned()).map(|v| v != Value::Bool(false)).unwrap_or(true))
}

/// Cards this person may open: by id, or matching a search (the attach menu pickers).
async fn find(db: &sqlx::PgPool, me: &Me, kind: &str, id: Option<&str>, q: &str, take: i64) -> Result<Vec<Value>, ApiError> {
    if !module_on(db, kind).await? { return Ok(vec![]); }
    let q: String = q.trim().chars().take(80).collect();
    let pat = if q.is_empty() { None } else { Some(like_pattern(&q)) };
    match kind {
        "TASK" => {
            // Boards they may open (Members & access): owners and managers see every board.
            let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
                r#"select t.id, t.title, t."boardId", b.name, c.name from "Task" t join "Board" b on b.id = t."boardId" join "Column" c on c.id = t."columnId"
                   where ($1 or not exists(select 1 from "BoardMember" bm where bm."boardId" = b.id)
                          or exists(select 1 from "BoardMember" bm where bm."boardId" = b.id and bm."userId" = $2) or b."createdById" = $2)
                     and ($3::text is null or t.id = $3) and ($4::text is null or t.title ilike $4)
                   order by t."updatedAt" desc limit $5"#,
            )
            .bind(me.privileged()).bind(&me.id).bind(id).bind(&pat).bind(take).fetch_all(db).await?;
            Ok(rows.into_iter().map(|t| json!({ "kind": "TASK", "id": t.0, "title": t.1, "sub": t.3, "status": t.4, "href": format!("/boards/{}?task={}", t.2, t.0) })).collect())
        }
        "CONTRACT" => {
            let rows: Vec<(String, String, String, i64, i64)> = sqlx::query_as(
                r#"select c.id, c.title, c.status, (select count(*) from "Signer" s where s."contractId" = c.id and s.status = 'SIGNED'),
                   (select count(*) from "Signer" s where s."contractId" = c.id) from "Contract" c
                   where ($1 or c."createdById" = $2 or exists(select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $2))
                     and ($3::text is null or c.id = $3) and ($4::text is null or c.title ilike $4)
                   order by c."createdAt" desc limit $5"#,
            )
            .bind(me.privileged()).bind(&me.id).bind(id).bind(&pat).bind(take).fetch_all(db).await?;
            Ok(rows.into_iter().map(|c| json!({
                "kind": "CONTRACT", "id": c.0, "title": c.1, "status": contract_status(&c.2),
                "sub": format!("Contract · {} of {} signed", c.3, c.4), "href": format!("/contracts/{}", c.0),
            })).collect())
        }
        _ => {
            // Invoices: owners and finance only.
            if me.role != "ADMIN" && me.role != "FINANCE" { return Ok(vec![]); }
            let rows: Vec<(String, String, String, i32, String, String)> = sqlx::query_as(
                r#"select i.id, i.number, i.status, i."totalCents", i.currency, c.name from "Invoice" i join "Client" c on c.id = i."clientId"
                   where ($1::text is null or i.id = $1) and ($2::text is null or i.number ilike $2) order by i."issueDate" desc limit $3"#,
            )
            .bind(id).bind(&pat).bind(take).fetch_all(db).await?;
            Ok(rows.into_iter().map(|i| json!({
                "kind": "INVOICE", "id": i.0, "title": format!("Invoice {}", i.1), "status": invoice_status(&i.2),
                "sub": format!("{} · {}", i.5, crate::finance_math::money(i.3 as i64, &i.4, true)), "href": format!("/finance/invoices/{}", i.0),
            })).collect())
        }
    }
}

/// The card as this viewer may see it, or None when they can't open the item (or it no longer exists).
pub async fn resolve(db: &sqlx::PgPool, me: &Me, kind: &str, id: &str) -> Result<Option<Value>, ApiError> {
    if !is_ref_kind(kind) || id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { return Ok(None); }
    Ok(find(db, me, kind, Some(id), "", 1).await?.pop())
}

#[derive(Deserialize)]
pub struct ShareQ { kind: String, q: Option<String> }

/// GET /chat/channels/{id}/shareables?kind=…&q=…: items the caller may share into this chat.
pub async fn shareables(State(state): State<Shared>, me: Me, Path(id): Path<String>, Query(q): Query<ShareQ>) -> ApiResult<Value> {
    guard(&state).await?;
    can_access(&state.db, &me, &id).await?.ok_or_else(|| ApiError::not_found("Channel not found"))?;
    if !is_ref_kind(&q.kind) { return Ok(Json(json!([]))); }
    Ok(Json(json!(find(&state.db, &me, &q.kind, None, q.q.as_deref().unwrap_or(""), 20).await?)))
}

#[derive(Deserialize)]
pub struct RefsIn { ids: Vec<String> }

/// POST /chat/channels/{id}/refs: the cards on these messages, resolved for the caller (null = no access).
pub async fn refs(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<RefsIn>) -> ApiResult<Value> {
    guard(&state).await?;
    can_access(&state.db, &me, &id).await?.ok_or_else(|| ApiError::not_found("Channel not found"))?;
    let mut ids: Vec<String> = b.ids.into_iter().filter(|x| valid_id(x)).collect();
    ids.dedup();
    ids.truncate(100);
    let msgs: Vec<(String, String, String)> = sqlx::query_as(
        r#"select id, "refKind", "refId" from "Message" where id = any($1) and "channelId" = $2 and "deletedAt" is null and "refKind" is not null and "refId" is not null"#,
    )
    .bind(&ids).bind(&id).fetch_all(&state.db).await?;
    let mut out = serde_json::Map::new();
    for (mid, kind, rid) in msgs { out.insert(mid, resolve(&state.db, &me, &kind, &rid).await?.unwrap_or(Value::Null)); }
    Ok(Json(Value::Object(out)))
}
