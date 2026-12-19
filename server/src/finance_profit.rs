//! Finance → Profit (src/lib/profit.ts, components/finance/ProfitTab.tsx, api/finance/profit/export/route.ts). Figma 06 ·
//! Finance — Profit (2448:16734). Owners and Finance only (everyone else gets a 404), and only with the invoicing module on.
//! Revenue = sent and paid invoices by issue date, excluding VAT, minus the net share of credit notes. Time cost = every
//! finished time entry on a project × the person's pay rate in force on that day. Approved fixed-price / milestone
//! contractor invoice lines and approved expense claims with a project count as that project's cost in the month they
//! were approved. Invoices in another currency than the company's aren't converted: they're left out and listed.
use crate::auth::Me;
use crate::finance::{home_currency, invoicing_on, pay_only, project_name};
use crate::finance_math::{self as fm, money};
use crate::shared::{local_date, local_midnight};
use crate::{util, ApiError, ApiResult, Shared};
use axum::{extract::{Query, State}, http::StatusCode, response::{IntoResponse, Response}, Json};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const RANGES: [(&str, &str); 3] = [("month", "This month"), ("6m", "Last 6 months"), ("year", "This year")];

#[derive(Clone)]
struct Month { key: String, label: String, first: NaiveDate, start: NaiveDateTime, end: NaiveDateTime }

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let m = d.year() * 12 + d.month0() as i32 + n;
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap()
}
fn month_of(first: NaiveDate) -> Month {
    Month { key: first.format("%Y-%m").to_string(), label: first.format("%b").to_string(), first, start: local_midnight(first), end: local_midnight(add_months(first, 1)) }
}
/// The months a range covers, oldest first, ending with this month.
fn months_for(range: &str, today: NaiveDate) -> Vec<Month> {
    let cur = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let first = match range { "month" => cur, "6m" => add_months(cur, -5), _ => NaiveDate::from_ymd_opt(cur.year(), 1, 1).unwrap() };
    let mut out = vec![];
    let mut m = first;
    while m <= cur { out.push(month_of(m)); m = add_months(m, 1); }
    out
}
pub fn as_range(r: Option<&str>) -> &'static str { match r { Some("month") => "month", Some("year") => "year", _ => "6m" } }

#[derive(Clone, Debug)]
pub struct Row { pub key: String, pub name: String, pub sub: String, pub billing: String, pub internal: bool, pub revenue: i64, pub cost: i64, pub profit: i64, pub margin: Option<f64> }

struct Rev { number: String, client_id: String, board_id: Option<String>, at: NaiveDateTime, cents: i64 }
struct Cost { board_id: Option<String>, at: NaiveDateTime, cents: i64 }
struct Span { start: NaiveDateTime, end: NaiveDateTime }
fn in_span(d: NaiveDateTime, s: &Span) -> bool { d >= s.start && d < s.end }
fn margin_of(rev: i64, profit: i64) -> Option<f64> { (rev > 0).then(|| profit as f64 / rev as f64) }

pub struct Profit {
    pub currency: String,
    clients: Vec<(String, String)>,
    months: Vec<Month>,
    selected: Month,
    span: Span,
    prev: Span,
    revenue: Vec<Rev>,
    costs: Vec<Cost>,
    other: Vec<(String, String, String)>,
    boards: HashMap<String, (String, Option<String>)>,
    fin: HashMap<String, (Option<String>, String)>,
    client_name: HashMap<String, String>,
}

/// Rate history per user, newest first, priced at the rate in force on each entry's day.
fn rate_on(list: Option<&Vec<(i64, NaiveDateTime)>>, at: NaiveDateTime) -> i64 {
    match list { Some(l) if !l.is_empty() => l.iter().find(|r| r.1 <= at).unwrap_or(l.last().unwrap()).0, _ => 0 }
}

pub async fn load(db: &sqlx::PgPool, range: &str, month: Option<&str>, client: Option<&str>, today: NaiveDate) -> Result<Profit, ApiError> {
    let currency = home_currency(db).await?;
    let months = months_for(range, today);
    let span = Span { start: months[0].start, end: months[months.len() - 1].end };
    let prev = Span { start: local_midnight(add_months(months[0].first, -(months.len() as i32))), end: span.start };
    let selected = months.iter().find(|m| Some(m.key.as_str()) == month).cloned().unwrap_or_else(|| months[months.len() - 1].clone());
    let client_id: Option<String> = client.filter(|c| !c.is_empty()).map(|c| c.chars().take(64).collect());

    let clients: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "Client" order by name"#).fetch_all(db).await?;
    let fins: Vec<(String, Option<String>, String)> = sqlx::query_as(r#"select "boardId", "clientId", billing from "BoardFinance""#).fetch_all(db).await?;
    let brows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(r#"select id, name, client, "parentBoardId" from "Board""#).fetch_all(db).await?;
    let client_name: HashMap<String, String> = clients.iter().cloned().collect();
    let fin: HashMap<String, (Option<String>, String)> = fins.into_iter().map(|f| (f.0, (f.1, f.2))).collect();
    let parent: HashMap<String, Option<String>> = brows.iter().map(|b| (b.0.clone(), b.3.clone())).collect();
    let boards: HashMap<String, (String, Option<String>)> = brows.into_iter().map(|b| (b.0, (b.1, b.2))).collect();
    // Profit is per project (main board): sub-board time and invoices roll up into their parent.
    let main_id = |b: &str| parent.get(b).cloned().flatten().unwrap_or_else(|| b.to_string());
    let board_client = |b: &str| fin.get(&main_id(b)).and_then(|f| f.0.clone());
    let in_scope = |b: &str| client_id.is_none() || board_client(b) == client_id;

    // ── Revenue ──
    let invs: Vec<(String, String, String, Option<String>, NaiveDateTime, String, bool, bool)> = sqlx::query_as(
        r#"select id, number, "clientId", "boardId", "issueDate", currency, "pricesIncludeVat", "reverseCharge" from "Invoice"
           where status in ('SENT', 'PAID') and "issueDate" >= $1 and "issueDate" < $2 and ($3::text is null or "clientId" = $3)"#,
    ).bind(prev.start).bind(span.end).bind(&client_id).fetch_all(db).await?;
    let ids: Vec<String> = invs.iter().map(|i| i.0.clone()).collect();
    let lines: Vec<(String, f64, i32, f64)> = sqlx::query_as(r#"select "invoiceId", qty, "unitCents", "vatPct" from "InvoiceLine" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    let credits: Vec<(String, i32)> = sqlx::query_as(r#"select "invoiceId", "amountCents" from "CreditNote" where "invoiceId" = any($1)"#).bind(&ids).fetch_all(db).await?;
    let mut other = vec![];
    let mut revenue = vec![];
    for i in invs {
        if i.5 != currency {
            if i.4 >= span.start { other.push((i.1.clone(), i.5.clone(), local_date(i.4).format("%Y-%m").to_string())); }
            continue;
        }
        let li: Vec<fm::LineIn> = lines.iter().filter(|l| l.0 == i.0).map(|l| (l.1, l.2 as i64, l.3)).collect();
        let t = fm::compute_totals(&li, i.6, i.7);
        // Credit notes include VAT: take off their net share.
        let credited: i64 = credits.iter().filter(|c| c.0 == i.0).map(|c| c.1 as i64).sum();
        let net = if t.total_cents > 0 { fm::js_round(credited as f64 * t.subtotal_cents as f64 / t.total_cents as f64) } else { 0 };
        revenue.push(Rev { number: i.1, client_id: i.2, board_id: i.3.as_deref().map(main_id), at: i.4, cents: t.subtotal_cents - net });
    }

    // ── Time cost ──
    let entries: Vec<(String, NaiveDateTime, i32, String)> = sqlx::query_as(
        r#"select e."userId", e."startedAt", e."durationSec", t."boardId" from "TimeEntry" e join "Task" t on t.id = e."taskId"
           where e."endedAt" is not null and e."startedAt" >= $1 and e."startedAt" < $2"#,
    ).bind(prev.start).bind(span.end).fetch_all(db).await?;
    let users: Vec<String> = entries.iter().map(|e| e.0.clone()).collect::<HashSet<_>>().into_iter().collect();
    let rates: Vec<(String, i32, NaiveDateTime)> = sqlx::query_as(r#"select "userId", "rateCents", "effectiveFrom" from "HourlyRate" where "userId" = any($1) order by "effectiveFrom" desc, "createdAt" desc"#)
        .bind(&users).fetch_all(db).await?;
    let mut by_user: HashMap<String, Vec<(i64, NaiveDateTime)>> = HashMap::new();
    for r in rates { by_user.entry(r.0).or_default().push((r.1 as i64, r.2)); }
    let mut costs: Vec<Cost> = entries.iter().filter(|e| in_scope(&e.3)).map(|e| Cost {
        board_id: Some(main_id(&e.3)), at: e.1, cents: fm::js_round(e.2 as f64 / 3600.0 * rate_on(by_user.get(&e.0), e.1) as f64),
    }).collect();

    // ── Contractor fixed-price / milestone invoices (hourly ones are already in the time cost) ──
    let bills: Vec<(i32, Option<String>, Option<String>, NaiveDateTime)> = sqlx::query_as(
        r#"select l."amountCents", l."boardId", it."boardId", i."approvedAt" from "SubcontractorInvoiceLine" l join "SubcontractorInvoice" i on i.id = l."invoiceId"
           left join "SubcontractorItem" it on it.id = l."itemId"
           where l.kind = 'ITEM' and i.status in ('APPROVED', 'PAID') and i.currency = $1 and i."approvedAt" >= $2 and i."approvedAt" < $3"#,
    ).bind(&currency).bind(prev.start).bind(span.end).fetch_all(db).await?;
    for (cents, line_board, item_board, at) in bills {
        let b = item_board.or(line_board);
        let skip = match &b { Some(b) => !in_scope(b), None => client_id.is_some() };
        if skip { continue; }
        costs.push(Cost { board_id: b.as_deref().map(main_id), at, cents: cents as i64 });
    }

    // ── Expense claims for a project ──
    let claims: Vec<(i32, String, NaiveDateTime)> = sqlx::query_as(
        r#"select "amountCents", "boardId", "approvedAt" from "ExpenseClaim" where status in ('APPROVED', 'PAID') and currency = $1 and "boardId" is not null and "approvedAt" >= $2 and "approvedAt" < $3"#,
    ).bind(&currency).bind(prev.start).bind(span.end).fetch_all(db).await?;
    for (cents, b, at) in claims {
        if !in_scope(&b) { continue; }
        costs.push(Cost { board_id: Some(main_id(&b)), at, cents: cents as i64 });
    }

    Ok(Profit { currency, clients, months, selected, span, prev, revenue, costs, other, boards, fin, client_name })
}

impl Profit {
    fn sum_rev(&self, s: &Span) -> i64 { self.revenue.iter().filter(|r| in_span(r.at, s)).map(|r| r.cents).sum() }
    fn sum_cost(&self, s: &Span) -> i64 { self.costs.iter().filter(|c| in_span(c.at, s)).map(|c| c.cents).sum() }

    /// Per project in a window: client projects first, then by revenue and cost.
    fn rows_for(&self, s: &Span) -> Vec<Row> {
        let mut order: Vec<String> = vec![];
        let mut map: HashMap<String, Row> = HashMap::new();
        let mut row = |board: &Option<String>, inv_client: Option<&str>, order: &mut Vec<String>| -> String {
            let key = match board { Some(b) => b.clone(), None => format!("client:{}", inv_client.unwrap_or("null")) };
            if !map.contains_key(&key) {
                let b = board.as_ref().and_then(|id| self.boards.get(id));
                let cid: Option<String> = match board { Some(id) => self.fin.get(id).and_then(|f| f.0.clone()), None => inv_client.map(String::from) };
                let cname = match cid { Some(c) => self.client_name.get(&c).cloned(), None => b.and_then(|b| b.1.clone()) };
                let internal = board.is_some() && cname.is_none();
                map.insert(key.clone(), Row {
                    key: key.clone(), internal,
                    name: b.map(|b| project_name(&b.0)).unwrap_or_else(|| "Not linked to a project".into()),
                    sub: if internal { "Internal".into() } else { cname.unwrap_or_else(|| "No client".into()) },
                    billing: if internal || board.is_none() { "—".into() } else { fm::billing_label(board.as_ref().and_then(|id| self.fin.get(id)).map(|f| f.1.as_str()).unwrap_or("TIME")).into() },
                    revenue: 0, cost: 0, profit: 0, margin: None,
                });
                order.push(key.clone());
            }
            key
        };
        let mut adds: Vec<(String, i64, bool)> = vec![];
        for r in self.revenue.iter().filter(|r| in_span(r.at, s)) { let k = row(&r.board_id, Some(&r.client_id), &mut order); adds.push((k, r.cents, true)); }
        for c in self.costs.iter().filter(|c| in_span(c.at, s)) { let k = row(&c.board_id, None, &mut order); adds.push((k, c.cents, false)); }
        for (k, cents, rev) in adds { let r = map.get_mut(&k).unwrap(); if rev { r.revenue += cents } else { r.cost += cents } }
        let mut rows: Vec<Row> = order.iter().map(|k| { let mut r = map.remove(k).unwrap(); r.profit = r.revenue - r.cost; r.margin = margin_of(r.revenue, r.profit); r }).collect();
        rows.sort_by(|a, b| (a.internal as u8).cmp(&(b.internal as u8)).then(b.revenue.cmp(&a.revenue)).then(b.cost.cmp(&a.cost)));
        rows
    }
    fn month_span(m: &Month) -> Span { Span { start: m.start, end: m.end } }
    pub fn month_rows(&self, key: &str) -> Vec<Row> {
        match self.months.iter().find(|m| m.key == key) { Some(m) => self.rows_for(&Self::month_span(m)), None => vec![] }
    }
    /// "Worth a look": the client project whose margin fell most against the month before.
    fn worth(&self, rows: &[Row]) -> Option<String> {
        let before_first = add_months(self.selected.first, -1);
        let before = self.rows_for(&Span { start: local_midnight(before_first), end: self.selected.start });
        let (mut drop, mut out) = (0.0, None);
        for r in rows {
            let Some(m) = r.margin else { continue };
            if r.internal { continue; }
            let Some(p) = before.iter().find(|b| b.key == r.key).and_then(|b| b.margin) else { continue };
            let d = p - m;
            if d > 0.05 && d > drop {
                drop = d;
                out = Some(format!("{}’s margin fell from {}% in {} to {}% in {}. Check its rate, budget and logged hours.",
                    r.name, fm::js_round(p * 100.0), fm::month_name(before_first), fm::js_round(m * 100.0), fm::month_name(self.selected.first)));
            }
        }
        out
    }
}

// ───────────── Formatting (ProfitTab.tsx) ─────────────

fn short(cents: i64, c: &str) -> String {
    let v = cents as f64 / 100.0;
    if v.abs() < 1000.0 { return money(cents, c, false); }
    let sym: String = money(0, c, false).chars().filter(|ch| !(ch.is_ascii_digit() || *ch == '.' || *ch == ',' || ch.is_whitespace())).collect();
    format!("{}{sym}{:.1}k", if v < 0.0 { "−" } else { "" }, v.abs() / 1000.0)
}
fn signed(cents: i64, c: &str) -> String { if cents < 0 { format!("−{}", money(-cents, c, false)) } else { money(cents, c, false) } }
fn pct(m: Option<f64>) -> String { m.map(|m| format!("{}%", fm::js_round(m * 100.0))).unwrap_or_else(|| "—".into()) }
fn tone(m: Option<f64>) -> &'static str { match m { None => "text-delayed", Some(m) if m < 0.0 => "text-delayed", Some(m) if m < 0.25 => "text-warning", _ => "text-delivered" } }

pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
/// profitHref(): /finance?tab=profit[&range][&month][&client][&internal=1]
pub fn href(range: &str, month: Option<&str>, client: Option<&str>, internal: bool) -> String {
    let mut q = vec!["tab=profit".to_string()];
    if range != "6m" { q.push(format!("range={range}")); }
    if let Some(m) = month { q.push(format!("month={}", enc(m))); }
    if let Some(c) = client.filter(|c| !c.is_empty()) { q.push(format!("client={}", enc(c))); }
    if internal { q.push("internal=1".into()); }
    format!("/finance?{}", q.join("&"))
}

/// GET /api/finance/profit?range=&month=&client=&internal=1: everything the Profit tab shows, display-ready.
pub async fn tab(State(state): State<Shared>, me: Me, Query(q): Query<HashMap<String, String>>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    if !invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    let range = as_range(q.get("range").map(String::as_str));
    let client: Option<String> = q.get("client").filter(|c| !c.is_empty()).map(|c| c.chars().take(64).collect());
    let internal = q.get("internal").map(String::as_str) == Some("1");
    let d = load(db, range, q.get("month").map(String::as_str), client.as_deref(), Local::now().date_naive()).await?;
    Ok(Json(view(&d, range, client.as_deref(), internal)))
}

pub fn view(d: &Profit, range: &str, client: Option<&str>, internal: bool) -> Value {
    let c = d.currency.as_str();
    let n = d.months.len();
    let total_rev = d.sum_rev(&d.span);
    let total_cost = d.sum_cost(&d.span);
    let profit = total_rev - total_cost;
    let prev_profit = d.sum_rev(&d.prev) - d.sum_cost(&d.prev);
    let change = (prev_profit != 0).then(|| (profit - prev_profit) as f64 / prev_profit.abs() as f64);
    let margin = margin_of(total_rev, profit);
    let span_label = if n == 1 { fm::month_name(d.months[0].first).to_string() } else { format!("{}–{}", d.months[0].label, d.months[n - 1].label) };
    let prev_label = if n == 1 { "last month".to_string() } else { format!("the previous {n} months") };
    let sel = &d.selected;
    let sel_short = fm::month_name(sel.first);
    let sel_label = format!("{} {}", sel_short, sel.first.year());

    let all = d.rows_for(&Profit::month_span(sel));
    let hidden = all.iter().filter(|r| r.internal).count();
    let rows: Vec<&Row> = all.iter().filter(|r| internal || !r.internal).collect();
    let (rev, cost) = rows.iter().fold((0i64, 0i64), |s, r| (s.0 + r.revenue, s.1 + r.cost));
    let mut invoices: Vec<String> = d.revenue.iter().filter(|r| in_span(r.at, &Profit::month_span(sel))).map(|r| r.number.clone()).collect();
    invoices.sort();

    let max = d.months.iter().map(|m| {
        let s = Profit::month_span(m);
        d.sum_rev(&s).max(d.sum_cost(&s))
    }).max().unwrap_or(0).max(1);
    let chart: Vec<Value> = if n > 1 { d.months.iter().map(|m| {
        let s = Profit::month_span(m);
        let (r, k) = (d.sum_rev(&s), d.sum_cost(&s));
        let p = r - k;
        let on = m.key == sel.key;
        json!({
            "key": m.key, "label": format!("{}{}", m.label, if on { " · selected" } else { "" }), "on": on,
            "href": href(range, Some(&m.key), client, internal),
            "aria": format!("{}: revenue {}, costs {}, profit {}", m.label, money(r, c, false), money(k, c, false), signed(p, c)),
            "value": if r != 0 || k != 0 { Some(short(p, c)) } else { None }, "negative": p < 0,
            "revPct": (r > 0).then(|| r as f64 / max as f64 * 100.0), "costPct": (k > 0).then(|| k as f64 / max as f64 * 100.0),
        })
    }).collect() } else { vec![] };

    let other: Vec<String> = d.other.iter().filter(|o| range != "month" || o.2 == sel.key).map(|o| format!("{} ({})", o.0, o.1)).collect();
    let tp = rev - cost;
    json!({
        "range": range, "client": client, "internal": internal,
        "ranges": RANGES.iter().map(|(k, l)| json!({ "key": k, "label": l, "on": *k == range, "href": href(k, None, client, internal) })).collect::<Vec<_>>(),
        "clients": d.clients.iter().map(|(id, name)| json!({ "id": id, "name": name, "href": href(range, None, Some(id), internal) })).collect::<Vec<_>>(),
        "allClientsHref": href(range, None, None, internal),
        "exportHref": format!("/api/finance/profit/export?range={range}{}", client.map(|c| format!("&client={}", enc(c))).unwrap_or_default()),
        "kpis": [
            { "label": format!("Revenue · {span_label}"), "value": money(total_rev, c, false), "caption": "Invoiced, excluding VAT" },
            { "label": "Costs", "value": money(total_cost, c, false), "caption": "Team time at each person’s pay rate" },
            { "label": "Profit", "value": signed(profit, c), "valueClass": if profit < 0 { "text-delayed" } else { "text-delivered" },
              "caption": match change { None => format!("No profit in {prev_label} to compare"), Some(ch) => format!("{} {}% on {prev_label}", if ch >= 0.0 { "Up" } else { "Down" }, fm::js_round(ch * 100.0).abs()) } },
            { "label": "Margin", "value": pct(margin), "valueClass": match margin { None => "", Some(m) if m < 0.25 => "text-warning", _ => "text-delivered" }, "caption": "Profit as a share of revenue" },
        ],
        "chart": chart,
        "title": format!("Profit by project · {sel_short}"),
        "explain": format!("Revenue = invoices issued in {sel_short}, excluding VAT, drafts and voided invoices{}. Minus time: hours × each person’s pay rate on the day, and approved fixed-price or milestone invoices from contractors.",
            if invoices.is_empty() { String::new() } else { format!(" ({})", invoices.join(", ")) }),
        "toggle": (hidden > 0 || internal).then(|| json!({ "label": if internal { "Hide internal projects" } else { "Show internal projects" }, "href": href(range, Some(&sel.key), client, !internal) })),
        "empty": format!("No invoices or logged time in {sel_label}."),
        "rows": rows.iter().map(|r| {
            let w = r.margin.map(|m| (m * 100.0).clamp(0.0, 100.0)).unwrap_or(0.0);
            json!({
                "key": r.key, "name": r.name, "sub": r.sub, "billing": r.billing, "internal": r.internal,
                "revenue": money(r.revenue, c, false), "cost": money(r.cost, c, false), "profit": signed(r.profit, c),
                "profitClass": if r.profit < 0 { "text-delayed" } else { tone(r.margin) }, "margin": pct(r.margin), "marginClass": tone(r.margin),
                "width": w, "meter": fm::js_round(w), "bar": if r.margin.is_some_and(|m| m < 0.25) { "bg-warning" } else { "bg-delivered" },
            })
        }).collect::<Vec<_>>(),
        "total": {
            "label": format!("{sel_short} total"), "revenue": money(rev, c, false), "cost": money(cost, c, false),
            "profit": signed(tp, c), "profitClass": if tp < 0 { "text-delayed" } else { "text-delivered" },
            "margin": if rev > 0 { pct(Some(tp as f64 / rev as f64)) } else { "—".into() },
        },
        "other": (!other.is_empty()).then(|| format!("Not counted: {}. Invoices in another currency than {c} aren’t converted, so they’re left out of these totals.", other.join(", "))),
        "worth": d.worth(&all),
    })
}

/// GET /api/finance/profit/export?range=&client=: one row per project in each month and a month total (CSV).
pub async fn export(State(state): State<Shared>, me: Me, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    pay_only(&me)?;
    let db = &state.db;
    if !invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    util::hit(&format!("profit-export:{}", me.id), 10, 60).map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many requests".into()))?;
    let range = as_range(q.get("range").map(String::as_str));
    let client: Option<String> = q.get("client").filter(|c| !c.is_empty()).map(|c| c.chars().take(64).collect());
    let today = Local::now().date_naive();
    let d = load(db, range, None, client.as_deref(), today).await?;
    Ok(csv_response(&csv_rows(&d), &format!("profit-{range}-{}.csv", fm::iso(today))))
}

pub fn csv_rows(d: &Profit) -> Vec<Vec<String>> {
    let c = &d.currency;
    let f = |x: i64| format!("{:.2}", x as f64 / 100.0);
    let mut out = vec![vec!["Month".into(), "Project".into(), "Client".into(), "Billing".into(), format!("Revenue ({c})"), format!("Time cost ({c})"), format!("Profit ({c})"), "Margin".into()]];
    for m in &d.months {
        for p in d.month_rows(&m.key) {
            out.push(vec![m.key.clone(), p.name, p.sub, p.billing, f(p.revenue), f(p.cost), f(p.profit), p.margin.map(|m| format!("{}%", fm::js_round(m * 100.0))).unwrap_or_default()]);
        }
        let s = Profit::month_span(m);
        let (r, k) = (d.sum_rev(&s), d.sum_cost(&s));
        out.push(vec![m.key.clone(), "Month total".into(), String::new(), String::new(), f(r), f(k), f(r - k), if r > 0 { format!("{}%", fm::js_round((r - k) as f64 / r as f64 * 100.0)) } else { String::new() }]);
    }
    out
}

/// csvCell(): quoted, with a leading = + - @ tab or CR neutralised.
pub fn csv_cell(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}
fn csv_response(rows: &[Vec<String>], name: &str) -> Response {
    let body = rows.iter().map(|r| r.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("\r\n");
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (axum::http::header::CACHE_CONTROL, "no-store".to_string()),
        ],
        body,
    ).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn months_and_labels() {
        let t = NaiveDate::from_ymd_opt(2026, 3, 14).unwrap();
        let m = months_for("6m", t);
        assert_eq!(m.len(), 6);
        assert_eq!(m[0].key, "2025-10");
        assert_eq!(m[5].label, "Mar");
        assert_eq!(months_for("year", t).len(), 3);
        assert_eq!(months_for("month", t).len(), 1);
        assert_eq!(as_range(Some("bogus")), "6m");
    }
    #[test]
    fn formatting() {
        assert_eq!(short(123456, "GBP"), "£1.2k");
        assert_eq!(short(-250000, "GBP"), "−£2.5k");
        assert_eq!(short(99900, "GBP"), "£999");
        assert_eq!(signed(-1500, "GBP"), "−£15");
        assert_eq!(pct(Some(0.256)), "26%");
        assert_eq!(pct(None), "—");
        assert_eq!(tone(Some(0.1)), "text-warning");
        assert_eq!(href("6m", Some("2026-03"), Some("c1"), true), "/finance?tab=profit&month=2026-03&client=c1&internal=1");
        assert_eq!(csv_cell("-5"), "\"'-5\"");
    }
}
