//! Smaller pages and endpoints from the Next app that had no Rust version:
//! - GET /api/avatar/{id} (app/api/avatar/[id]/route.ts): profile photos as images, signed-in people only.
//! - POST /api/client-error (app/api/client-error/route.ts): browsers report crashes into the server log.
//! - GET /api/timesheet/rules (app/api/timesheet/rules/route.ts): the idle-check rules a timer needs.
//! - GET /api/contracts/{id}/preview-page (app/(app)/contracts/[id]/preview/page.tsx): the "Preview PDF" viewer's data.
//! - GET /api/invoice-page/{id} (app/(app)/invoices/[id]/page.tsx): one invoice as the client pays it (bank details,
//!   Wise link), for the client's own people and for owners and Finance.
use crate::auth::{ClientMe, Me};
use crate::contract_doc::{blocks_json, contract_document};
use crate::finance_math::{fmt_pct, last4, money};
use crate::{ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

fn valid_id(id: &str, max: usize) -> bool { !id.is_empty() && id.len() <= max && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }

// ───────────── Time tracking rules for the idle check ─────────────

/// GET /api/timesheet/rules — any signed-in member.
pub async fn time_rules(State(state): State<Shared>, _me: Me) -> Result<Response, ApiError> {
    let raw: Option<String> = sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = 'timeRules'"#).fetch_optional(&state.db).await?;
    let v: Value = raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_else(|| json!({}));
    let idle_check = v["idleCheck"].as_bool().unwrap_or(true);
    let after = v["idleAfterMin"].as_i64().filter(|m| (1..=120).contains(m)).unwrap_or(10);
    Ok(([(header::CACHE_CONTROL, "private, max-age=300")], Json(json!({ "idleCheck": idle_check, "idleAfterMin": after }))).into_response())
}

// ───────────── Contract → Preview PDF ─────────────

/// GET /api/contracts/{id}/preview-page — the contract as a page for phones (same text as the PDF) and the PDF's name.
/// Same access rule as the preview PDF: its creator, owners and managers, and its signers.
pub async fn contract_preview(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let row: Option<(String, String, Option<String>, Option<String>, Option<String>, Option<String>, String, bool)> = sqlx::query_as(
        r#"select c.title, c.body, c.kind, c.terms, c."tradingNameId", c."brandSnapshot", c."createdById",
                  exists(select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $2) from "Contract" c where c.id = $1"#,
    ).bind(&id).bind(&me.id).fetch_optional(db).await?;
    let Some((title, body, kind, terms, trading, snapshot, by, signer)) = row else { return Err(ApiError::not_found("Not found")) };
    if !(by == me.id || me.privileged() || signer) { return Err(ApiError::not_found("Not found")); }
    // contractBrand(): the frozen copy, else the live trading name, else Omnexiar.
    let brand: Value = match snapshot.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(|b| b["name"].is_string()) {
        Some(b) => b,
        None => serde_json::to_value(crate::contracts::brand_by_id(db, trading.as_deref()).await?).unwrap_or_default(),
    };
    let full = contract_document(kind.as_deref(), terms.as_deref(), &body);
    let base: String = title.chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == ' ').collect::<String>().split_whitespace().collect::<Vec<_>>().join("-");
    Ok(Json(json!({
        "id": id, "title": title, "brandName": brand["name"], "navy": brand["colors"]["navy"].as_str().unwrap_or("#0D0D0D"),
        "blocks": blocks_json(&full), "src": format!("/api/contracts/{id}/preview"), "file": format!("{}-preview.pdf", if base.is_empty() { "contract".into() } else { base }),
    })))
}

// ───────────── Invoice: pay page ─────────────

/// GET /api/invoice-page/{id} — never drafts or voids; a client sees only their own organisation's invoices.
pub async fn invoice_page(State(state): State<Shared>, staff: Result<Me, ApiError>, client: Result<ClientMe, ApiError>, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let nf = || ApiError::not_found("Not found");
    if !crate::finance::invoicing_on(db).await? || !valid_id(&id, 64) { return Err(nf()); }
    let client_id: Option<String> = match (&staff, &client) {
        (Ok(m), _) if m.role == "ADMIN" || m.role == "FINANCE" => None,
        (_, Ok(c)) => Some(sqlx::query_scalar::<_, Option<String>>(r#"select "financeClientId" from "ClientOrg" where id = $1"#).bind(&c.org_id).fetch_one(db).await?.ok_or_else(nf)?),
        (Ok(_), _) => return Err(nf()),
        _ => return Err(ApiError(StatusCode::UNAUTHORIZED, "Sign in to continue.".into())),
    };
    let inv = crate::finance::load_invoice(db, &id).await?.ok_or_else(nf)?;
    if inv.inv.status != "SENT" && inv.inv.status != "PAID" { return Err(nf()); }
    if client_id.as_ref().is_some_and(|c| c != &inv.inv.client_id) { return Err(nf()); }
    let wise = crate::finance::get_wise(db).await?;
    let cur = inv.inv.currency.clone();
    let paid = inv.display == "PAID";
    let a = &wise.accounts;
    let mut bank: Vec<[String; 3]> = match cur.as_str() {
        "EUR" => vec![["Account name".into(), wise.account_name.clone(), wise.account_name.clone()], ["IBAN".into(), a.eur.iban.clone(), a.eur.iban.clone()], ["BIC".into(), a.eur.bic.clone(), a.eur.bic.clone()]],
        "USD" => vec![["Account name".into(), wise.account_name.clone(), wise.account_name.clone()], ["Routing".into(), a.usd.routing.clone(), a.usd.routing.clone()], ["Account".into(), a.usd.account.clone(), a.usd.account.clone()]],
        _ => vec![["Account name".into(), wise.account_name.clone(), wise.account_name.clone()], ["Sort code".into(), a.gbp.sort_code.clone(), a.gbp.sort_code.clone()], ["Account".into(), last4(&a.gbp.account), a.gbp.account.clone()]],
    };
    bank.push(["Reference".into(), inv.inv.number.clone(), inv.inv.number.clone()]);
    // Part payments and credit notes come off what the link asks for.
    let ask = if inv.balance.2 != 0 { inv.balance.2 } else { inv.totals.total_cents };
    let pay_link = wise.pay_link(ask, &cur, &inv.inv.number);
    let vat_label = if inv.inv.reverse_charge { "VAT · reverse charge".to_string() } else {
        let p: Vec<String> = inv.totals.breakdown.iter().filter(|b| b.vat_cents != 0).map(|b| fmt_pct(b.pct)).collect();
        format!("VAT {}", if p.is_empty() { "0%".to_string() } else { p.join(" / ") })
    };
    let fields: serde_json::Map<String, Value> = crate::finance::json_map(&inv.inv.custom_fields);
    let meta = [inv.project.clone(), inv.inv.period_label.clone(), fields.get("po").and_then(|v| v.as_str()).map(String::from)].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    let day = |d: chrono::NaiveDateTime| crate::shared::local_date(d).format("%-d %b").to_string();
    let (tag, status) = if paid { ("tag-done", "Paid".to_string()) } else if inv.display == "OVERDUE" { ("tag-delayed", format!("Overdue since {}", day(inv.inv.due_date))) } else { ("tag-progress", format!("Due {}", day(inv.inv.due_date))) };
    Ok(Json(json!({
        "id": inv.inv.id, "number": inv.inv.number, "client": inv.client.name, "total": money(inv.totals.total_cents, &cur, true), "paid": paid,
        "tag": tag, "status": status, "meta": meta,
        "lines": inv.lines.iter().map(|l| {
            let q = (l.qty * 100.0).round() / 100.0;
            let unit = if l.unit == "h" { if l.qty == 1.0 { "hour" } else { "hours" } } else if l.qty == 1.0 { "item" } else { "items" };
            json!({ "id": l.id, "description": l.description, "detail": format!("{} {unit} × {}", fmt_num(q), money(l.unit_cents as i64, &cur, true)),
                "amount": money(crate::finance_math::js_round(l.qty * l.unit_cents as f64), &cur, true) })
        }).collect::<Vec<_>>(),
        "subtotal": money(inv.totals.subtotal_cents, &cur, true), "vatLabel": vat_label, "vat": money(inv.totals.vat_cents, &cur, true),
        "bank": bank, "payLink": pay_link,
        "paidOn": inv.inv.paid_at.map(|d| crate::shared::local_date(d).format("%-d %b %Y").to_string()).unwrap_or_default(),
        "pdf": if client_id.is_some() { format!("/api/portal/invoices/{id}/pdf?download=1") } else { format!("/api/invoices/{id}/pdf") },
    })))
}

/// 2 → "2", 1.5 → "1.5"
fn fmt_num(n: f64) -> String { if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        assert_eq!(fmt_num(1.5), "1.5");
    }
}
