//! Finance, part 1: the page shell and the Invoices tab (src/app/(app)/finance/page.tsx, components/finance/
//! InvoicesTab.tsx, FinanceClient.tsx), the invoice editor (finance/invoices/[id]/page.tsx, InvoiceEditor.tsx) and the
//! read model behind them (lib/finance.ts, finance-rates.ts, rate-billing.ts). Actions are in finance_actions.rs, the
//! PDFs and the Xero export in finance_pdf.rs, the shared maths in finance_math.rs.
//! Rules: only owners (ADMIN) and Finance see money; everyone else gets a 404. Emailing invoices and reminders is in
//! email_invoices.rs; automatic drafts from billing rates in email_auto_invoices.rs.
use crate::auth::Me;
use crate::contracts::brand_by_id;
use crate::finance_math::{self as fm, money, Invoicing, RateMilestone, RateView, Wise};
use crate::shared::{local_date, local_midnight, period_start, week_start};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{extract::{Path, Query, State}, http::StatusCode, Json};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[path = "finance_actions.rs"]
pub mod actions;
#[path = "finance_pdf.rs"]
pub mod pdf;

// ───────────── Guards and settings ─────────────

pub(crate) fn can_see_pay(me: &Me) -> bool { me.role == "ADMIN" || me.role == "FINANCE" }
/// requirePayAccess(): owners and Finance; everyone else gets a 404.
pub(crate) fn pay_only(me: &Me) -> Result<(), ApiError> {
    if can_see_pay(me) { Ok(()) } else { Err(ApiError::not_found("Not found")) }
}
/// limit(): 60 changes a minute per person and kind.
pub(crate) fn limit(me: &Me, kind: &str, n: usize, secs: i64) -> Result<(), ApiError> {
    util::hit(&format!("{kind}:{}", me.id), n, secs).map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many changes — wait a moment and try again".into()))
}
pub(crate) async fn setting(db: &sqlx::PgPool, key: &str) -> Result<Option<String>, ApiError> {
    Ok(sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = $1"#).bind(key).fetch_optional(db).await?)
}
pub(crate) async fn invoicing_on(db: &sqlx::PgPool) -> Result<bool, ApiError> {
    let raw = setting(db, "modules").await?;
    Ok(raw.and_then(|v| serde_json::from_str::<HashMap<String, Value>>(&v).ok()).and_then(|m| m.get("invoicing").and_then(|b| b.as_bool())).unwrap_or(true))
}
pub(crate) async fn get_invoicing(db: &sqlx::PgPool) -> Result<Invoicing, ApiError> { Ok(Invoicing::parse(setting(db, "invoicing").await?.as_deref())) }
pub(crate) async fn get_wise(db: &sqlx::PgPool) -> Result<Wise, ApiError> { Ok(Wise::parse(setting(db, "wise").await?.as_deref())) }
pub(crate) async fn home_currency(db: &sqlx::PgPool) -> Result<String, ApiError> {
    Ok(sqlx::query_scalar::<_, String>(r#"select currency from "Company" where id = 'company'"#).fetch_optional(db).await?.unwrap_or_else(|| "GBP".into()))
}

pub(crate) fn today() -> NaiveDate { Local::now().date_naive() }
pub(crate) fn ld(t: NaiveDateTime) -> NaiveDate { local_date(t) }
/// "Payments Orchestration — Client A" → "Payments Orchestration" (the client is shown separately).
pub(crate) fn project_name(board: &str) -> String { board.split(" — ").next().unwrap_or(board).trim().to_string() }
pub(crate) fn json_list(raw: &str) -> Vec<String> { serde_json::from_str(raw).unwrap_or_default() }
pub(crate) fn json_map(raw: &str) -> Map<String, Value> { serde_json::from_str(raw).unwrap_or_default() }

// ───────────── Pay periods (lib/periods.ts) ─────────────

/// (start, last day inclusive) of the two-week period holding `d`.
pub(crate) fn period_of(d: NaiveDate) -> (NaiveDate, NaiveDate) { let s = period_start(d); (s, s + Duration::days(13)) }

// ───────────── Client billing rates (lib/finance-rates.ts) ─────────────

#[derive(sqlx::FromRow, Clone)]
pub(crate) struct RateRow {
    pub id: String,
    #[sqlx(rename = "clientId")] pub client_id: String,
    pub mode: String,
    #[sqlx(rename = "hourlyRateCents")] pub hourly: Option<i32>,
    #[sqlx(rename = "fixedPriceCents")] pub fixed: Option<i32>,
    #[sqlx(rename = "fixedPer")] pub fixed_per: Option<String>,
    pub milestones: Option<String>,
    #[sqlx(rename = "retainerCents")] pub retainer: Option<i32>,
    #[sqlx(rename = "sourceContractId")] pub source_contract_id: Option<String>,
    #[sqlx(rename = "appliesFrom")] pub applies_from: NaiveDateTime,
}
impl RateRow {
    /// norm(): unknown modes read as hourly; fields that don't belong to the mode are dropped.
    fn norm(mut self) -> RateRow {
        if !["MILESTONES", "FIXED", "HOURLY", "RETAINER"].contains(&self.mode.as_str()) { self.mode = "HOURLY".into(); }
        self.fixed_per = (self.mode == "FIXED").then(|| if self.fixed_per.as_deref() == Some("PERIOD") { "PERIOD".into() } else { "PROJECT".into() });
        if self.mode != "MILESTONES" { self.milestones = None; }
        if self.mode != "RETAINER" { self.retainer = None; }
        self
    }
    pub fn ms(&self) -> Vec<RateMilestone> { self.milestones.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default() }
    pub fn view(&self) -> RateView {
        RateView {
            mode: self.mode.clone(), hourly_rate_cents: self.hourly.map(i64::from), fixed_price_cents: self.fixed.map(i64::from), fixed_per: self.fixed_per.clone(),
            milestones: (self.mode == "MILESTONES").then(|| self.ms()), retainer_cents: self.retainer.map(i64::from),
        }
    }
    pub fn hourly_cents(&self) -> Option<i64> { if self.mode == "HOURLY" { self.hourly.map(i64::from) } else { None } }
}
/// Rate history per client, oldest first (same start: the later edit wins).
pub(crate) async fn rate_history(db: &sqlx::PgPool, client_ids: &[String]) -> Result<HashMap<String, Vec<RateRow>>, ApiError> {
    let mut map: HashMap<String, Vec<RateRow>> = HashMap::new();
    if client_ids.is_empty() { return Ok(map); }
    let rows: Vec<RateRow> = sqlx::query_as(r#"select id, "clientId", mode, "hourlyRateCents", "fixedPriceCents", "fixedPer", milestones, "retainerCents", "sourceContractId", "appliesFrom" from "ClientBillingRate" where "clientId" = any($1) order by "appliesFrom", "createdAt""#)
        .bind(client_ids).fetch_all(db).await?;
    for r in rows { map.entry(r.client_id.clone()).or_default().push(r.norm()); }
    Ok(map)
}
/// The rate in force at a moment: the last row that starts on or before it.
pub(crate) fn rate_at(h: Option<&Vec<RateRow>>, at: NaiveDateTime) -> Option<RateRow> {
    h.and_then(|h| h.iter().filter(|r| r.applies_from <= at).last().cloned())
}
pub(crate) fn now() -> NaiveDateTime { util::now() }

// ───────────── Rate billing (lib/rate-billing.ts) ─────────────

pub(crate) fn milestone_key(rate_id: &str, i: usize) -> String { format!("ms:{rate_id}:{i}") }
pub(crate) fn retainer_key(client_id: &str, cycle: &str) -> String { format!("rt:{client_id}:{cycle}") }
/// The retainer's first day: the contract's start date, else when the rate began.
pub(crate) async fn retainer_start(db: &sqlx::PgPool, r: &RateRow) -> Result<NaiveDate, ApiError> {
    let mut start = ld(r.applies_from);
    if let Some(cid) = &r.source_contract_id {
        let terms: Option<Option<String>> = sqlx::query_scalar(r#"select terms from "Contract" where id = $1"#).bind(cid).fetch_optional(db).await?;
        if let Some(s) = crate::contract_text::parse_terms(terms.flatten().as_deref()).and_then(|t| t.retainer).and_then(|r| fm::parse_iso(&r.start)) { start = s; }
    }
    Ok(start)
}
/// Invoice numbers already billing these keys (void invoices don't count).
pub(crate) async fn billed_keys(db: &sqlx::PgPool, keys: &[String]) -> Result<HashMap<String, String>, ApiError> {
    if keys.is_empty() { return Ok(HashMap::new()); }
    let rows: Vec<(String, String)> = sqlx::query_as(r#"select "autoKey", number from "Invoice" where "autoKey" = any($1) and status <> 'VOID'"#).bind(keys).fetch_all(db).await?;
    Ok(rows.into_iter().collect())
}
/// rateBillFor(): the rate's milestones, or the retainer's recent and next cycles, with what's billed.
async fn rate_bill(db: &sqlx::PgPool, client_id: &str, rate: Option<&RateRow>) -> Result<Value, ApiError> {
    let Some(r) = rate else { return Ok(Value::Null) };
    let ms = r.ms();
    if r.mode == "MILESTONES" && !ms.is_empty() {
        let keys: Vec<String> = (0..ms.len()).map(|i| milestone_key(&r.id, i)).collect();
        let billed = billed_keys(db, &keys).await?;
        return Ok(json!({ "kind": "MILESTONES", "items": ms.iter().enumerate().map(|(i, m)| json!({
            "index": i, "title": m.title, "feeCents": m.fee_cents, "due": m.due, "billed": billed.get(&keys[i]),
        })).collect::<Vec<_>>() }));
    }
    if r.mode == "RETAINER" && r.retainer.unwrap_or(0) > 0 {
        let start = retainer_start(db, r).await?;
        let t = today();
        let mut cycles = vec![];
        for i in 0..400 {
            let s = start + Duration::days(30 * i);
            if s > t + Duration::days(30) { break; }
            cycles.push((s, s + Duration::days(29)));
        }
        let recent: Vec<(NaiveDate, NaiveDate)> = cycles.iter().rev().take(6).cloned().collect();
        let keys: Vec<String> = recent.iter().map(|c| retainer_key(client_id, &fm::iso(c.0))).collect();
        let billed = billed_keys(db, &keys).await?;
        return Ok(json!({ "kind": "RETAINER", "feeCents": r.retainer, "cycles": recent.iter().enumerate().map(|(i, c)| json!({
            "start": fm::iso(c.0), "end": fm::iso(c.1), "billed": billed.get(&keys[i]),
        })).collect::<Vec<_>>() }));
    }
    Ok(Value::Null)
}

// ───────────── Billable time (lib/finance.ts) ─────────────

pub(crate) struct Time { pub id: String, pub user_id: String, pub board_id: String, pub sec: i64, pub started_at: NaiveDateTime }
/// Approved, billable, not-yet-invoiced time on these projects (and their sub-boards) between two days (inclusive).
/// "Approved" = the person's timesheet for that week is APPROVED. Sub-board time is reported on its main board.
pub(crate) async fn billable_time(db: &sqlx::PgPool, board_ids: &[String], from: Option<NaiveDate>, to: Option<NaiveDate>) -> Result<Vec<Time>, ApiError> {
    let mut main_of: HashMap<String, String> = board_ids.iter().map(|b| (b.clone(), b.clone())).collect();
    if board_ids.is_empty() { return Ok(vec![]); }
    let subs: Vec<(String, String)> = sqlx::query_as(r#"select id, "parentBoardId" from "Board" where "parentBoardId" = any($1)"#).bind(board_ids).fetch_all(db).await?;
    for (id, p) in subs { main_of.insert(id, p); }
    let keys: Vec<String> = main_of.keys().cloned().collect();
    let lo = from.map(local_midnight);
    let hi = to.map(|t| local_midnight(t + Duration::days(1)));
    let rows: Vec<(String, String, NaiveDateTime, i32, String)> = sqlx::query_as(
        r#"select e.id, e."userId", e."startedAt", e."durationSec", t."boardId" from "TimeEntry" e join "Task" t on t.id = e."taskId"
           where e.billable and e."endedAt" is not null and t."boardId" = any($1)
             and ($2::timestamp is null or e."startedAt" >= $2) and ($3::timestamp is null or e."startedAt" < $3)
             and not exists (select 1 from "InvoicedEntry" i where i."timeEntryId" = e.id)"#,
    ).bind(&keys).bind(lo).bind(hi).fetch_all(db).await?;
    if rows.is_empty() { return Ok(vec![]); }
    let users: Vec<String> = rows.iter().map(|r| r.1.clone()).collect::<HashSet<_>>().into_iter().collect();
    let sheets: Vec<(String, NaiveDateTime)> = sqlx::query_as(r#"select "userId", "weekStart" from "Timesheet" where "userId" = any($1) and status = 'APPROVED'"#).bind(&users).fetch_all(db).await?;
    let approved: HashSet<(String, NaiveDate)> = sheets.into_iter().map(|(u, w)| (u, ld(w))).collect();
    Ok(rows.into_iter().filter(|r| approved.contains(&(r.1.clone(), week_start(ld(r.2)))))
        .map(|r| Time { board_id: main_of.get(&r.4).cloned().unwrap_or(r.4.clone()), id: r.0, user_id: r.1, started_at: r.2, sec: r.3 as i64 }).collect())
}

// ───────────── One invoice (getInvoice) ─────────────

#[derive(sqlx::FromRow, Clone)]
pub(crate) struct InvRow {
    pub id: String, pub number: String,
    #[sqlx(rename = "clientId")] pub client_id: String,
    #[sqlx(rename = "boardId")] pub board_id: Option<String>,
    pub status: String,
    #[sqlx(rename = "issueDate")] pub issue_date: NaiveDateTime,
    #[sqlx(rename = "dueDate")] pub due_date: NaiveDateTime,
    #[sqlx(rename = "periodStart")] pub period_start: Option<NaiveDateTime>,
    #[sqlx(rename = "periodEnd")] pub period_end: Option<NaiveDateTime>,
    #[sqlx(rename = "periodLabel")] pub period_label: Option<String>,
    pub currency: String,
    #[sqlx(rename = "billingContact")] pub billing_contact: Option<String>,
    #[sqlx(rename = "pricesIncludeVat")] pub prices_include_vat: bool,
    #[sqlx(rename = "reverseCharge")] pub reverse_charge: bool,
    #[sqlx(rename = "includePaymentLink")] pub include_payment_link: bool,
    #[sqlx(rename = "customFields")] pub custom_fields: String,
    #[sqlx(rename = "hiddenFields")] pub hidden_fields: String,
    #[sqlx(rename = "totalCents")] pub total_cents: i32,
    #[sqlx(rename = "sentAt")] pub sent_at: Option<NaiveDateTime>,
    #[sqlx(rename = "sentTo")] pub sent_to: Option<String>,
    #[sqlx(rename = "sentVia")] pub sent_via: Option<String>,
    #[sqlx(rename = "paidAt")] pub paid_at: Option<NaiveDateTime>,
    #[sqlx(rename = "paidVia")] pub paid_via: Option<String>,
    #[sqlx(rename = "remindersOn")] pub reminders_on: bool,
    #[sqlx(rename = "autoMarkPaid")] pub auto_mark_paid: bool,
    #[sqlx(rename = "voidedAt")] pub voided_at: Option<NaiveDateTime>,
    #[sqlx(rename = "voidReason")] pub void_reason: Option<String>,
    #[sqlx(rename = "autoKey")] pub auto_key: Option<String>,
}
pub(crate) const INV_SQL: &str = r#"select id, number, "clientId", "boardId", status, "issueDate", "dueDate", "periodStart", "periodEnd", "periodLabel", currency, "billingContact",
    "pricesIncludeVat", "reverseCharge", "includePaymentLink", "customFields", "hiddenFields", "totalCents", "sentAt", "sentTo", "sentVia", "paidAt", "paidVia",
    "remindersOn", "autoMarkPaid", "voidedAt", "voidReason", "autoKey" from "Invoice""#;

#[derive(sqlx::FromRow, Clone)]
pub(crate) struct LineRow {
    pub id: String, pub description: String, pub qty: f64, pub unit: String,
    #[sqlx(rename = "unitCents")] pub unit_cents: i32,
    #[sqlx(rename = "vatRateId")] pub vat_rate_id: String,
    #[sqlx(rename = "vatPct")] pub vat_pct: f64,
    #[sqlx(rename = "userId")] pub user_id: Option<String>,
}
#[derive(sqlx::FromRow, Clone)]
pub(crate) struct ClientRow {
    pub id: String, pub name: String,
    #[sqlx(rename = "billingContact")] pub billing_contact: Option<String>,
    #[sqlx(rename = "billingEmail")] pub billing_email: Option<String>,
    pub currency: String,
    #[sqlx(rename = "paymentTermsDays")] pub terms: i32,
    #[sqlx(rename = "vatNumber")] pub vat_number: Option<String>,
    #[sqlx(rename = "vatValid")] pub vat_valid: bool,
    #[sqlx(rename = "reverseCharge")] pub reverse_charge: bool,
    #[sqlx(rename = "requiredFields")] pub required_fields: String,
    #[sqlx(rename = "tradingNameId")] pub trading_name_id: Option<String>,
}
pub(crate) const CLIENT_SQL: &str = r#"select id, name, "billingContact", "billingEmail", currency, "paymentTermsDays", "vatNumber", "vatValid", "reverseCharge", "requiredFields", "tradingNameId" from "Client""#;

pub(crate) struct Full {
    pub inv: InvRow,
    pub client: ClientRow,
    pub lines: Vec<LineRow>,
    /// (id, amount, paidOn, method, note)
    pub payments: Vec<(String, i32, NaiveDateTime, String, Option<String>)>,
    /// (id, number, amount, reason, issueDate)
    pub credits: Vec<(String, String, i32, String, NaiveDateTime)>,
    /// (id, slot, sentAt, sentById)
    pub reminders: Vec<(String, String, NaiveDateTime, Option<String>)>,
    pub entries: i64,
    pub project: Option<String>,
    pub totals: fm::Totals,
    /// (paid, credited, balance)
    pub balance: (i64, i64, i64),
    pub display: String,
}
impl Full {
    pub fn line_in(&self) -> Vec<fm::LineIn> { self.lines.iter().map(|l| (l.qty, l.unit_cents as i64, l.vat_pct)).collect() }
    pub fn from_hours(&self) -> bool { self.entries > 0 || self.lines.iter().any(|l| l.user_id.is_some()) }
}
/// displayStatus(): a sent invoice past its due date is overdue.
pub(crate) fn display_status(status: &str, due: NaiveDateTime) -> String {
    if status == "SENT" && ld(due) < today() { "OVERDUE".into() } else { status.to_string() }
}
pub(crate) fn period_text(i: &InvRow) -> String {
    if let Some(l) = &i.period_label { return l.clone(); }
    match (i.period_start, i.period_end) { (Some(a), Some(b)) => fm::range_text(ld(a), ld(b)), _ => "—".into() }
}

pub(crate) async fn load_invoice(db: &sqlx::PgPool, id: &str) -> Result<Option<Full>, ApiError> {
    let id: String = id.chars().take(64).collect();
    let Some(inv) = sqlx::query_as::<_, InvRow>(&format!("{INV_SQL} where id = $1")).bind(&id).fetch_optional(db).await? else { return Ok(None) };
    let client: ClientRow = sqlx::query_as(&format!("{CLIENT_SQL} where id = $1")).bind(&inv.client_id).fetch_one(db).await?;
    let lines: Vec<LineRow> = sqlx::query_as(r#"select id, description, qty, unit, "unitCents", "vatRateId", "vatPct", "userId" from "InvoiceLine" where "invoiceId" = $1 order by position"#).bind(&id).fetch_all(db).await?;
    let payments = sqlx::query_as(r#"select id, "amountCents", "paidOn", method, note from "InvoicePayment" where "invoiceId" = $1 order by "paidOn""#).bind(&id).fetch_all(db).await?;
    let credits = sqlx::query_as(r#"select id, number, "amountCents", reason, "issueDate" from "CreditNote" where "invoiceId" = $1 order by "createdAt""#).bind(&id).fetch_all(db).await?;
    let reminders = sqlx::query_as(r#"select id, slot, "sentAt", "sentById" from "InvoiceReminder" where "invoiceId" = $1 order by "sentAt""#).bind(&id).fetch_all(db).await?;
    let entries: i64 = sqlx::query_scalar(r#"select count(*) from "InvoicedEntry" where "invoiceId" = $1"#).bind(&id).fetch_one(db).await?;
    let project = match &inv.board_id {
        Some(b) => sqlx::query_scalar::<_, String>(r#"select name from "Board" where id = $1"#).bind(b).fetch_optional(db).await?.map(|n| project_name(&n)),
        None => None,
    };
    let li: Vec<fm::LineIn> = lines.iter().map(|l| (l.qty, l.unit_cents as i64, l.vat_pct)).collect();
    let totals = fm::compute_totals(&li, inv.prices_include_vat, inv.reverse_charge);
    let pays: Vec<i64> = payments.iter().map(|p: &(String, i32, NaiveDateTime, String, Option<String>)| p.1 as i64).collect();
    let crs: Vec<i64> = credits.iter().map(|c: &(String, String, i32, String, NaiveDateTime)| c.2 as i64).collect();
    let balance = fm::invoice_balance(&inv.status, totals.total_cents, &pays, &crs);
    let display = display_status(&inv.status, inv.due_date);
    Ok(Some(Full { inv, client, lines, payments, credits, reminders, entries, project, totals, balance, display }))
}

// ───────────── The Finance page (GET /api/finance) ─────────────

const TABS: [&str; 6] = ["profit", "payroll", "budgets", "invoices", "bills", "expenses"];
fn tab_label(t: &str) -> &'static str {
    match t { "profit" => "Profit", "payroll" => "Payroll", "budgets" => "Budgets", "invoices" => "Invoices", "bills" => "Bills", _ => "Expense claims" }
}
fn tab_sub(t: &str) -> &'static str {
    match t {
        "profit" => "See what each project and each month really earns: revenue invoiced minus the cost of your team’s time.",
        "invoices" => "Bill clients from approved billable hours or a fixed price, at the rate each signed contract sets.",
        "budgets" => "Budgets for every project, client and internal. Owners set and change them here, even if none was set when the client was invited.",
        "payroll" => "Pay runs every two weeks from approved time. Only owners and Finance see pay.",
        "bills" => "Invoices your contractors send in Omnexiar. Approve them, send them back with a reason, and pay them.",
        _ => "Expense claims from your team, with their receipts. Approve them, send them back with a reason, and pay them back.",
    }
}
fn matches(f: &str, s: &str) -> bool {
    match f { "draft" => s == "DRAFT", "sent" => s == "SENT", "overdue" => s == "OVERDUE", "paid" => s == "PAID", _ => true }
}

pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<HashMap<String, String>>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    let invoicing = invoicing_on(db).await?;
    let tabs: Vec<&str> = if invoicing { TABS.to_vec() } else { vec!["payroll", "bills", "expenses"] };
    let tab = q.get("tab").map(|s| s.as_str()).filter(|t| tabs.contains(t)).unwrap_or(if invoicing { "invoices" } else { "bills" });
    let mut out = json!({
        "tab": tab, "sub": tab_sub(tab),
        "tabs": tabs.iter().map(|t| json!({ "key": t, "label": tab_label(t), "href": if *t == "invoices" { "/finance".to_string() } else { format!("/finance?tab={t}") } })).collect::<Vec<_>>(),
    });
    if tab == "invoices" {
        let filter = q.get("status").map(|s| s.as_str()).filter(|s| ["draft", "sent", "overdue", "paid"].contains(s)).unwrap_or("all");
        out["invoices"] = invoices_tab(&state, filter, q.get("inv").map(|s| s.as_str())).await?;
        out["options"] = new_invoice_options(db).await?;
    }
    Ok(Json(out))
}

struct ListRow { inv: InvRow, client: String, project: Option<String>, display: String, subtotal: i64, paid: i64, balance: i64 }

async fn list_invoices(db: &sqlx::PgPool) -> Result<Vec<ListRow>, ApiError> {
    let invs: Vec<InvRow> = sqlx::query_as(&format!("{INV_SQL} order by number desc")).fetch_all(db).await?;
    let clients: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "Client""#).fetch_all(db).await?.into_iter().collect();
    let boards: Vec<String> = invs.iter().filter_map(|i| i.board_id.clone()).collect();
    let bname: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "Board" where id = any($1)"#).bind(&boards).fetch_all(db).await?
        .into_iter().map(|(id, n)| (id, project_name(&n))).collect();
    let ids: Vec<String> = invs.iter().map(|i| i.id.clone()).collect();
    let lines: Vec<(String, f64, i32, f64)> = sqlx::query_as(r#"select "invoiceId", qty, "unitCents", "vatPct" from "InvoiceLine" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    let pays: Vec<(String, i32)> = sqlx::query_as(r#"select "invoiceId", "amountCents" from "InvoicePayment" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    let crs: Vec<(String, i32)> = sqlx::query_as(r#"select "invoiceId", "amountCents" from "CreditNote" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    Ok(invs.into_iter().map(|inv| {
        let li: Vec<fm::LineIn> = lines.iter().filter(|l| l.0 == inv.id).map(|l| (l.1, l.2 as i64, l.3)).collect();
        let sub = fm::compute_totals(&li, inv.prices_include_vat, inv.reverse_charge).subtotal_cents;
        let p: Vec<i64> = pays.iter().filter(|x| x.0 == inv.id).map(|x| x.1 as i64).collect();
        let c: Vec<i64> = crs.iter().filter(|x| x.0 == inv.id).map(|x| x.1 as i64).collect();
        let (paid, _, balance) = fm::invoice_balance(&inv.status, inv.total_cents as i64, &p, &c);
        ListRow {
            client: clients.get(&inv.client_id).cloned().unwrap_or_default(), project: inv.board_id.as_ref().and_then(|b| bname.get(b).cloned()),
            display: display_status(&inv.status, inv.due_date), subtotal: sub, paid, balance, inv,
        }
    }).collect())
}

/// totalsByCurrency(): the company currency first (even at zero), then the rest by size.
fn by_currency(rows: &[(String, i64)], home: &str) -> Vec<(String, i64, i64)> {
    let mut m: Vec<(String, i64, i64)> = vec![(home.to_string(), 0, 0)];
    for (c, cents) in rows {
        match m.iter_mut().find(|x| &x.0 == c) { Some(t) => { t.1 += cents; t.2 += 1; } None => m.push((c.clone(), *cents, 1)) }
    }
    let first = m.remove(0);
    m.sort_by(|a, b| b.1.cmp(&a.1));
    m.insert(0, first);
    m
}
fn lead_money(l: &[(String, i64, i64)]) -> String { money(l[0].1, &l[0].0, false) }
fn other_money(l: &[(String, i64, i64)]) -> String {
    l[1..].iter().filter(|e| e.1 > 0).map(|e| format!("+ {} in {}", money(e.1, &e.0, false), e.0)).collect::<Vec<_>>().join(" · ")
}
fn caption(parts: Vec<String>) -> String { parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ") }
fn plural(n: i64, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }

/// readyToInvoice(): approved billable hours on hourly client projects that no invoice has picked up, at each client's rate.
async fn ready_to_invoice(db: &sqlx::PgPool) -> Result<(i64, i64), ApiError> {
    let fins: Vec<(String, String)> = sqlx::query_as(r#"select f."boardId", f."clientId" from "BoardFinance" f join "Board" b on b.id = f."boardId" where f."clientId" is not null and f.billing = 'TIME' and b."parentBoardId" is null"#).fetch_all(db).await?;
    if fins.is_empty() { return Ok((0, 0)); }
    let boards: Vec<String> = fins.iter().map(|f| f.0.clone()).collect();
    let time = billable_time(db, &boards, None, None).await?;
    let client_of: HashMap<String, String> = fins.into_iter().collect();
    let cids: Vec<String> = client_of.values().cloned().collect::<HashSet<_>>().into_iter().collect();
    let hist = rate_history(db, &cids).await?;
    let (mut cents, mut sec) = (0i64, 0i64);
    for e in &time {
        sec += e.sec;
        if let Some(r) = rate_at(client_of.get(&e.board_id).and_then(|c| hist.get(c)), e.started_at) {
            if let Some(h) = r.hourly_cents() { cents += fm::js_round(e.sec as f64 / 3600.0 * h as f64); }
        }
    }
    Ok((cents, sec))
}

async fn invoices_tab(state: &Shared, filter: &str, selected: Option<&str>) -> Result<Value, ApiError> {
    let db = &state.db;
    let all = list_invoices(db).await?;
    let home = home_currency(db).await?;
    let t0 = today();
    let month_start = local_midnight(NaiveDate::from_ymd_opt(t0.year(), t0.month(), 1).unwrap());

    // KPIs (financeKpis)
    let (ready_cents, ready_sec) = ready_to_invoice(db).await?;
    let open: Vec<&ListRow> = all.iter().filter(|r| r.inv.status == "SENT").collect();
    let mut overdue: Vec<&&ListRow> = open.iter().filter(|r| ld(r.inv.due_date) < t0).collect();
    overdue.sort_by_key(|r| r.inv.due_date);
    let paid: Vec<&ListRow> = all.iter().filter(|r| r.inv.status == "PAID" && r.inv.paid_at.is_some_and(|p| p >= month_start)).collect();
    let out_l = by_currency(&open.iter().map(|r| (r.inv.currency.clone(), r.balance)).collect::<Vec<_>>(), &home);
    let over_l = by_currency(&overdue.iter().map(|r| (r.inv.currency.clone(), r.balance)).collect::<Vec<_>>(), &home);
    let paid_l = by_currency(&paid.iter().map(|r| (r.inv.currency.clone(), r.inv.total_cents as i64)).collect::<Vec<_>>(), &home);
    let hours = fm::js_round(ready_sec as f64 / 3600.0);
    let oldest = overdue.first().map(|r| (r.client.clone(), (t0 - ld(r.inv.due_date)).num_days()));
    let via_wise = paid.iter().any(|p| p.inv.paid_via.as_deref() == Some("WISE"));
    let kpis = json!([
        { "label": "Ready to invoice · ex VAT", "value": money(ready_cents, "GBP", false),
          "caption": if ready_cents == 0 && hours > 0 { format!("{hours} approved {} no rate yet", if hours == 1 { "hour has" } else { "hours have" }) } else { format!("{hours} approved billable {}", if hours == 1 { "hour" } else { "hours" }) } },
        { "label": "Outstanding · inc VAT", "value": lead_money(&out_l), "caption": caption(vec![format!("{} sent", plural(open.len() as i64, "invoice", "invoices")), other_money(&out_l)]) },
        { "label": "Overdue · inc VAT", "value": lead_money(&over_l), "count": overdue.len(),
          "caption": caption(vec![match &oldest { Some((c, d)) => format!("{c} · {} late", plural(*d, "day", "days")), None => "Nothing overdue".into() }, other_money(&over_l)]) },
        { "label": format!("Paid in {} · inc VAT", fm::month_name(t0)), "value": lead_money(&paid_l),
          "caption": caption(vec![format!("{} · {}", plural(paid.len() as i64, "invoice", "invoices"), if via_wise { "via Wise" } else { "marked paid" }), other_money(&paid_l)]) },
    ]);

    let rows: Vec<&ListRow> = all.iter().filter(|r| matches(filter, &r.display)).collect();
    let counts: Map<String, Value> = ["all", "draft", "sent", "overdue", "paid"].iter().map(|f| (f.to_string(), json!(all.iter().filter(|r| matches(f, &r.display)).count()))).collect();
    let pick = selected.and_then(|s| rows.iter().find(|r| r.inv.id == s).copied().or_else(|| all.iter().find(|r| r.inv.id == s)))
        .or_else(|| rows.iter().find(|r| r.display == "DRAFT").copied()).or_else(|| rows.first().copied());
    let list: Vec<Value> = rows.iter().map(|r| {
        let (cls, label) = fm::status_tag(&r.display);
        let part = (r.display == "SENT" || r.display == "OVERDUE") && r.paid > 0;
        let tag = if r.display == "PAID" && r.inv.paid_via.as_deref() == Some("WISE") { "Paid · Wise" } else if r.display == "PAID" && r.inv.paid_via.as_deref() == Some("CREDIT") { "Credited" } else if part { "Part paid" } else { label };
        json!({
            "id": r.inv.id, "number": r.inv.number, "client": r.client, "project": r.project.clone().unwrap_or_else(|| "—".into()),
            "period": period_text(&r.inv), "amount": money(r.subtotal, &r.inv.currency, false),
            "partDue": part.then(|| format!("{} due inc. VAT", money(r.balance, &r.inv.currency, false))),
            "tagClass": cls, "tag": tag, "due": if r.display == "VOID" { "—".to_string() } else { fm::d_mmm(ld(r.inv.due_date)) },
            "overdue": r.display == "OVERDUE", "draft": r.display == "DRAFT",
        })
    }).collect();
    let panel = match pick { Some(p) => match load_invoice(db, &p.inv.id).await? { Some(f) => panel(state, &f).await?, None => Value::Null }, None => Value::Null };
    Ok(json!({ "kpis": kpis, "empty": all.is_empty(), "filter": filter, "counts": counts, "rows": list, "selected": pick.map(|p| p.inv.id.clone()), "panel": panel }))
}

/// InvoicePanel: the selected invoice beside the list (draft / sent or overdue / paid or void).
async fn panel(state: &Shared, inv: &Full) -> Result<Value, ApiError> {
    let db = &state.db;
    let settings = get_invoicing(db).await?;
    let wise = get_wise(db).await?;
    let brand = brand_by_id(db, inv.client.trading_name_id.as_deref()).await?;
    let cur = inv.inv.currency.as_str();
    let m = |c: i64| money(c, cur, c % 100 != 0);
    let hist = rate_history(db, std::slice::from_ref(&inv.inv.client_id)).await?;
    let rate = rate_at(hist.get(&inv.inv.client_id), inv.inv.period_start.unwrap_or(inv.inv.issue_date));
    let rate_text = fm::rate_short(rate.as_ref().map(|r| r.view()).as_ref(), cur);
    let brand_line = if brand.id.is_some() { format!("{} ({}’s trading name)", brand.name, inv.client.name) } else { "Omnexiar (no trading name)".into() };
    let source = if inv.from_hours() { "from approved billable hours".to_string() } else if let Some(l) = &inv.inv.period_label { l.to_lowercase() } else { format!("issued {}", fm::d_mmm_y(ld(inv.inv.issue_date))) };
    let subtitle = [Some(brand_line), rate_text.clone(), Some(source)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let wise_links = wise.links();
    let wise_connected = crate::wise_api::status(db, false).await["state"] == "connected"; // === wise ===
    let d = inv.display.as_str();
    let (cls, label) = fm::status_tag(d);
    let pt = period_text(&inv.inv);
    let default_pct = settings.vat_rates.iter().find(|r| r.is_default).and_then(|r| r.pct).unwrap_or(20.0);
    let lines: Vec<Value> = inv.lines.iter().map(|l| json!({
        "label": fm::line_label(&l.description, l.user_id.is_some(), l.vat_pct, default_pct),
        "qtyRate": fm::qty_rate(l.qty, &l.unit, l.unit_cents as i64, cur),
        "amount": money(fm::js_round(l.qty * l.unit_cents as f64), cur, false),
    })).collect();
    let vat_label = if inv.inv.reverse_charge { "VAT · reverse charge".to_string() } else {
        let parts: Vec<String> = inv.totals.breakdown.iter().filter(|b| b.vat_cents != 0).map(|b| format!("{} on {}", fm::fmt_pct(b.pct), money(b.net_cents, cur, false))).collect();
        format!("VAT {}", if parts.is_empty() { "0%".into() } else { parts.join(" / ") })
    };
    let history: Vec<Value> = inv.payments.iter().map(|p| json!({
        "kind": "pay", "text": format!("{} · {}{}", fm::d_mmm(ld(p.2)), fm::method_label(&p.3), p.4.as_ref().map(|n| format!(" · {n}")).unwrap_or_default()), "amount": money(p.1 as i64, cur, true),
    })).chain(inv.credits.iter().map(|c| json!({ "kind": "credit", "id": c.0, "number": c.1, "text": c.3, "amount": format!("−{}", money(c.2 as i64, cur, true)) }))).collect();
    let suffix = match d { "DRAFT" => " · draft", "OVERDUE" => " · overdue", "VOID" => " · void", _ => "" };
    let sub = [Some(inv.client.name.clone()), inv.project.clone(), (pt != "—").then(|| pt.clone())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let mut out = json!({
        "id": inv.inv.id, "number": inv.inv.number, "title": format!("{}{suffix}", inv.inv.number),
        "sub": sub,
        "tagClass": cls, "tag": label, "display": d, "subtitle": subtitle, "lines": lines,
        "lineHead": if inv.lines.iter().any(|l| l.unit == "h") { "Hours × rate" } else { "Qty × price" },
        "subtotal": money(inv.totals.subtotal_cents, cur, false), "vatLabel": vat_label, "vat": money(inv.totals.vat_cents, cur, false),
        "total": money(inv.totals.total_cents, cur, false), "history": history, "client": inv.client.name,
    });
    match d {
        "DRAFT" => {
            let req = json_list(&inv.client.required_fields);
            let required: Vec<(String, String, String)> = settings.required_for(&inv.client.id, &req).iter().map(|f| (f.id.clone(), f.name.clone(), f.kind.clone())).collect();
            let values = json_map(&inv.inv.custom_fields);
            let hourly = rate.as_ref().and_then(|r| r.hourly_cents());
            let checks = fm::before_send_checks(fm::CheckIn {
                client_name: &inv.client.name, required, values: &values, vat_number: inv.client.vat_number.as_deref(), vat_valid: inv.client.vat_valid,
                rate: rate_text.as_deref(), rates_match: hourly.is_none() || inv.lines.iter().all(|l| l.unit != "h" || Some(l.unit_cents as i64) == hourly),
                wise_links, wise_connected,
            });
            let ready = checks.iter().filter(|c| c.ok).count();
            let missing: Vec<&fm::SendCheck> = checks.iter().filter(|c| !c.ok).collect();
            out["checks"] = json!(format!("Before you send · {ready} of {} ready{}", checks.len(), if missing.is_empty() { String::new() } else { format!(" · {}", missing.iter().map(|c| c.short.clone()).collect::<Vec<_>>().join(", ")) }));
            out["checksOk"] = json!(missing.is_empty());
            out["note"] = json!(format!("Payment terms {} days · {}. Drafts stay editable until they’re sent.", inv.client.terms, if wise_links { "sent with a Wise payment link" } else { "bank details printed on the PDF" }));
        }
        "SENT" | "OVERDUE" => {
            let t0 = today();
            let due = ld(inv.inv.due_date);
            let diff = (t0 - due).num_days();
            let (before, after) = (due - Duration::days(3), due + Duration::days(3));
            let slots: HashSet<&str> = inv.reminders.iter().map(|r| r.1.as_str()).collect();
            let next = if !inv.inv.reminders_on { None } else if !slots.contains("BEFORE") && before >= t0 && before < due { Some(before) } else if !slots.contains("AFTER") && after >= t0 { Some(after) } else { None };
            let (paid, credited, balance) = inv.balance;
            let earlier: Vec<(Option<NaiveDateTime>, NaiveDateTime)> = sqlx::query_as(r#"select "paidAt", "dueDate" from "Invoice" where "clientId" = $1 and status = 'PAID' and id <> $2"#)
                .bind(&inv.inv.client_id).bind(&inv.inv.id).fetch_all(db).await?;
            let punctual = earlier.iter().filter(|(p, d)| p.is_some_and(|p| p <= *d + Duration::days(1))).count() as i64;
            let has_email = inv.inv.sent_to.as_deref().is_some_and(|s| s.contains('@')) || inv.client.billing_email.is_some();
            let mut sent = format!("Sent {}", inv.inv.sent_at.map(|s| fm::d_mmm(ld(s))).unwrap_or_default());
            if let Some(to) = &inv.inv.sent_to { sent.push_str(&format!(" to {to}")); }
            match inv.inv.sent_via.as_deref() { Some("EMAIL") => sent.push_str(&format!(" · emailed as {}", if brand.id.is_some() { brand.name.as_str() } else { "Omnexiar" })), Some("MANUAL") => sent.push_str(" · sent by hand"), _ => {} }
            if wise_links { sent.push_str(" · Wise payment link included"); }
            out["sent"] = json!(sent);
            out["due"] = json!({ "k": format!("Due {}", fm::d_mmm(due)), "v": if diff > 0 { format!("{} late", plural(diff, "day", "days")) } else if diff == 0 { "Due today".into() } else { format!("In {}", plural(-diff, "day", "days")) }, "late": diff > 0 });
            out["reminders"] = json!(inv.reminders.iter().map(|r| json!({ "tag": if r.3.is_some() { "manual" } else { "auto" }, "v": fm::d_mmm(ld(r.2)) })).collect::<Vec<_>>());
            out["nextReminder"] = json!(next.map(fm::d_mmm));
            out["remindersOn"] = json!(inv.inv.reminders_on);
            out["hasEmail"] = json!(has_email);
            if d == "OVERDUE" {
                let pct = fm::late_fee_pct(&settings.late_fee);
                let days = diff.max(0);
                let cents = if days > 0 && balance > 0 { fm::js_round(balance as f64 * (pct / 100.0) * days as f64 / 365.0) } else { 0 };
                if cents > 0 {
                    out["lateFee"] = json!({ "k": format!("Late fee · {} p.a.", fm::fmt_pct(pct)), "v": money(cents, cur, true), "hint": format!("Simple interest on the balance for {} · not added to the invoice", plural(days, "day", "days")) });
                }
            }
            out["invoiceTotal"] = json!(m(inv.totals.total_cents));
            out["paidSoFar"] = json!(m(paid));
            out["credited"] = json!((credited > 0).then(|| m(credited)));
            out["balance"] = json!(m(balance));
            out["balanceCents"] = json!(balance);
            out["balanceText"] = json!(money(balance, cur, true));
            out["balanceInput"] = json!(format!("{:.2}", balance as f64 / 100.0));
            out["currency"] = json!(cur);
            out["symbol"] = json!(fm::currency_symbol(cur));
            out["canVoid"] = json!(inv.payments.is_empty());
            out["clientNote"] = json!(format!("{} · {}", inv.client.name, if punctual > 0 { format!("{} paid on time", plural(punctual, "earlier invoice", "earlier invoices")) } else if !earlier.is_empty() { "earlier invoices paid late".into() } else { "first invoice".into() }));
            out["note"] = json!(format!("Record a full or part payment, or void it and issue a credit note from ⋯ More. {}",
                if !inv.inv.auto_mark_paid { "Record the payment when the money arrives." } else { "Marked paid when the payment arrives once Wise payment matching is set up in Settings → Wise payments. Until then, record the payment when it arrives." }));
            out["today"] = json!(fm::iso(t0));
        }
        _ => {
            out["totalLabel"] = json!(if d == "PAID" { "Total paid" } else { "Invoice total" });
            out["note"] = json!(if d == "VOID" {
                format!("Voided {}{}. Its hours and milestone can be invoiced again.", inv.inv.voided_at.map(|v| fm::d_mmm_y(ld(v))).unwrap_or_default(), inv.inv.void_reason.as_ref().map(|r| format!(" · {r}")).unwrap_or_default())
            } else {
                format!("Paid {}{}", inv.inv.paid_at.map(|v| fm::d_mmm_y(ld(v))).unwrap_or_default(), match inv.inv.paid_via.as_deref() { Some("WISE") => " via Wise.", Some("CREDIT") => " · settled by credit note.", _ => " · recorded manually." })
            });
        }
    }
    Ok(out)
}

/// newInvoiceOptions(): clients, their projects and milestones, their rate and what it bills, and recent pay periods.
pub(crate) async fn new_invoice_options(db: &sqlx::PgPool) -> Result<Value, ApiError> {
    let clients: Vec<(String, String, String, i32, Option<String>)> = sqlx::query_as(r#"select id, name, currency, "paymentTermsDays", "tradingNameId" from "Client" order by name"#).fetch_all(db).await?;
    let ids: Vec<String> = clients.iter().map(|c| c.0.clone()).collect();
    let hist = rate_history(db, &ids).await?;
    let brands: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "TradingName" where "archivedAt" is null"#).fetch_all(db).await?.into_iter().collect();
    let projects: Vec<(String, String, String, Option<i32>, String, String)> = sqlx::query_as(
        r#"select f."clientId", f."boardId", f.billing, f."valueCents", f.currency, b.name from "BoardFinance" f join "Board" b on b.id = f."boardId"
           where f."clientId" = any($1) and b."archivedAt" is null and b."parentBoardId" is null order by b.name"#).bind(&ids).fetch_all(db).await?;
    let boards: Vec<String> = projects.iter().map(|p| p.1.clone()).collect();
    let mss: Vec<(String, String, String, NaiveDateTime, i32)> = sqlx::query_as(r#"select id, "boardId", title, date, "amountCents" from "Milestone" where "boardId" = any($1) and "invoiceId" is null and "amountCents" > 0 order by date"#)
        .bind(&boards).fetch_all(db).await?;
    let now = now();
    let mut list = vec![];
    for (id, name, currency, terms, tn) in &clients {
        let rate = rate_at(hist.get(id), now);
        let next = hist.get(id).and_then(|h| h.iter().find(|r| r.applies_from > now).cloned());
        let view = rate.as_ref().map(|r| r.view());
        let ps: Vec<Value> = projects.iter().filter(|p| &p.0 == id).map(|p| {
            let billing = if ["TIME", "FIXED", "MILESTONE"].contains(&p.2.as_str()) { p.2.clone() } else { "TIME".into() };
            json!({
                "boardId": p.1, "name": project_name(&p.5), "billing": billing, "valueCents": p.3, "currency": p.4,
                "label": format!("{} · {}", project_name(&p.5), (match &rate { Some(r) => fm::rate_mode_label(&r.mode), None => fm::billing_label(&billing) }).to_lowercase()),
                "milestones": if billing == "MILESTONE" { mss.iter().filter(|m| m.1 == p.1).map(|m| json!({
                    "id": m.0, "label": format!("{} · {} · {}", m.2, fm::d_mmm(ld(m.3)), money(m.4 as i64, &p.4, false)), "amountCents": m.4,
                })).collect::<Vec<_>>() } else { vec![] },
            })
        }).collect();
        let trading = tn.as_ref().and_then(|t| brands.get(t)).cloned();
        let billing = match fm::rate_summary(view.as_ref(), currency) { Some(s) => s, None => match ps.first() { Some(p) => fm::billing_label(p["billing"].as_str().unwrap_or("TIME")).to_lowercase(), None => "no rate yet".into() } };
        let terms_s = if *terms > 0 { format!("{terms} days") } else { "due on receipt".into() };
        list.push(json!({
            "id": id, "name": name, "currency": currency, "paymentTermsDays": terms, "tradingName": trading,
            "status": trading.clone().unwrap_or_else(|| "Omnexiar brand".into()), "detail": format!("{billing} · {terms_s}"),
            "rate": view, "rateText": fm::rate_short(view.as_ref(), currency), "nextRate": next.map(|r| fm::iso(ld(r.applies_from))),
            "rateBill": rate_bill(db, id, rate.as_ref()).await?, "projects": ps,
        }));
    }
    let (cur, _) = period_of(today());
    let periods: Vec<Value> = [-1i64, -2, -3, -4, 0].iter().map(|n| {
        let s = cur + Duration::days(14 * n);
        let e = s + Duration::days(13);
        json!({ "start": fm::iso(s), "end": fm::iso(e), "label": format!("{} – {}", fm::d_mmm(s), fm::d_mmm_y(e)) })
    }).collect();
    Ok(json!({ "clients": list, "periods": periods, "today": fm::iso(today()) }))
}

// ───────────── The invoice editor (GET /api/finance/invoices/{id}) ─────────────

pub async fn editor(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    if !invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    let inv = load_invoice(db, &id).await?.ok_or_else(|| ApiError::not_found("This invoice doesn’t exist."))?;
    let settings = get_invoicing(db).await?;
    let wise = get_wise(db).await?;
    let req = json_list(&inv.client.required_fields);
    let required: Vec<String> = settings.required_for(&inv.client.id, &req).iter().map(|f| f.id.clone()).collect();
    let fields: Vec<Value> = settings.fields_for(&inv.client.id, &req).iter().map(|f| json!({
        "id": f.id, "name": f.name, "type": f.kind, "options": f.options, "required": required.contains(&f.id), "onPdf": f.on_pdf,
    })).collect();
    let hist = rate_history(db, std::slice::from_ref(&inv.inv.client_id)).await?;
    let rate = rate_at(hist.get(&inv.inv.client_id), inv.inv.period_start.unwrap_or(inv.inv.issue_date));
    let used: HashSet<&str> = inv.lines.iter().map(|l| l.vat_rate_id.as_str()).collect();
    let vat_rates: Vec<&fm::VatRate> = settings.vat_rates.iter().filter(|r| r.on || used.contains(r.id.as_str())).collect();
    let a = &wise.accounts;
    let cur = inv.inv.currency.as_str();
    let pay_into = if cur == "EUR" && a.eur.on { format!("EUR · IBAN {}", fm::last4(&a.eur.iban)) } else if cur == "USD" && a.usd.on { format!("USD · Account {}", fm::last4(&a.usd.account)) }
        else if a.gbp.on { format!("GBP · {}", fm::last4(&a.gbp.account)) } else { "Bank details not set".into() };
    let bank = match cur { "EUR" => format!("IBAN {} · BIC {}", a.eur.iban, a.eur.bic), "USD" => format!("Routing {} · Account {}", a.usd.routing, fm::last4(&a.usd.account)), _ => format!("Sort code {} · Account {}", a.gbp.sort_code, fm::last4(&a.gbp.account)) };
    let brand = brand_by_id(db, inv.client.trading_name_id.as_deref()).await?;
    let (cls, label) = fm::status_tag(&inv.display);
    Ok(Json(json!({
        "invoice": {
            "id": inv.inv.id, "number": inv.inv.number, "status": inv.display, "tagClass": cls, "tag": label, "currency": cur,
            "symbol": fm::currency_symbol(cur), "issueDate": fm::iso(ld(inv.inv.issue_date)), "dueDate": fm::iso(ld(inv.inv.due_date)),
            "billingContact": inv.inv.billing_contact.clone().unwrap_or_default(), "pricesIncludeVat": inv.inv.prices_include_vat, "reverseCharge": inv.inv.reverse_charge,
            "customFields": json_map(&inv.inv.custom_fields), "hiddenFields": json_list(&inv.inv.hidden_fields),
            "lines": inv.lines.iter().map(|l| json!({ "key": l.id, "description": l.description, "qty": l.qty, "unit": if l.unit == "h" { "h" } else { "item" }, "unitCents": l.unit_cents, "vatRateId": l.vat_rate_id, "userId": l.user_id })).collect::<Vec<_>>(),
            "project": inv.project, "period": period_text(&inv.inv), "fromHours": inv.from_hours(), "hasProject": inv.inv.board_id.is_some(),
            "sentTo": inv.inv.sent_to, "sentAt": inv.inv.sent_at.map(|s| fm::d_mmm_y(ld(s))), "paidAt": inv.inv.paid_at.map(|s| fm::d_mmm_y(ld(s))),
        },
        "client": {
            "id": inv.client.id, "name": inv.client.name, "vatNumber": inv.client.vat_number, "vatValid": inv.client.vat_valid, "paymentTermsDays": inv.client.terms,
            "billingEmail": inv.client.billing_email, "billingContact": inv.client.billing_contact,
            "rate": fm::rate_short(rate.as_ref().map(|r| r.view()).as_ref(), cur), "hourlyCents": rate.as_ref().and_then(|r| r.hourly_cents()),
        },
        "vatRates": vat_rates, "fields": fields,
        "payment": { "payInto": format!("{} · {pay_into}", wise.account_name), "bank": bank, "lateFee": settings.late_fee, "accountName": wise.account_name },
        "brand": { "id": brand.id, "name": brand.name, "kind": brand.kind, "sender": brand.from_address },
        "wiseConnected": crate::wise_api::status(db, false).await["state"] == "connected", "wiseLinks": wise.links(), // === wise ===
        "wiseMatching": crate::wise_matching::matching_ready(db).await,
    })))
}
