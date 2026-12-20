//! Finance → Payroll (components/timesheet/PayrollTab.tsx, PayrollClient.tsx, components/finance/PayrollPayments.tsx;
//! lib/payroll.ts, lib/actions/payroll.ts, lib/actions/staff-pay.ts, /api/payroll/export). Owners and Finance only.
//! Pay runs every two weeks from approved time: amount = approved hours × the person's current rate. A closed period
//! is a frozen snapshot (PayPeriodLine) and is paid line by line; here payments are recorded by hand (no Wise).
use crate::auth::Me;
use crate::finance::{limit, pay_only};
use crate::finance_math::money;
use crate::finance_staff::*;
use crate::shared::{local_midnight, period_start};
use crate::times::combine_status;
use crate::{util, ApiError, ApiResult, Shared};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

// ───────────── Pay periods (lib/periods.ts) ─────────────

#[derive(Clone, Copy)]
pub(crate) struct Period { pub start: NaiveDate, pub end: NaiveDate, pub pay: NaiveDate }
pub(crate) fn period_of(d: NaiveDate) -> Period { let s = period_start(d); Period { start: s, end: s + Duration::days(14), pay: s + Duration::days(18) } }
impl Period {
    pub fn last(&self) -> NaiveDate { self.end - Duration::days(1) }
    /// periodLabel(): "23 Nov – 6 Dec 2026", "9 – 22 Nov 2026".
    pub fn label(&self) -> String {
        let (a, b) = (self.start, self.last());
        let first = if a.month() == b.month() { format!("{}", a.day()) } else { format!("{} {}", a.day(), MON[a.month0() as usize]) };
        format!("{first} – {} {} {}", b.day(), MON[b.month0() as usize], b.year())
    }
}
fn d_mmm(d: NaiveDate) -> String { format!("{} {}", d.day(), MON[d.month0() as usize]) }
fn local(t: NaiveDateTime) -> NaiveDateTime { Local.from_utc_datetime(&t).naive_local() }

/// The PayrollTab money(): stat cards use "£11k" from £1,000, whole units below; everything else has pence.
pub(crate) fn pmoney(cents: i64, cur: &str, compact: bool) -> String {
    if !compact { return money(cents, cur, true); }
    let v = cents.abs() as f64 / 100.0;
    if v < 1000.0 { return money(cents, cur, false); }
    let mut n = js_round(v / 1000.0);
    let mut unit = "k";
    if n >= 1000 { n = js_round(v / 1_000_000.0); unit = "M"; }
    let sign = if cents < 0 { "-" } else { "" };
    let body = match cur { "GBP" => format!("£{n}{unit}"), "EUR" => format!("€{n}{unit}"), "USD" => format!("US${n}{unit}"), c => format!("{c}\u{a0}{n}{unit}") };
    format!("{sign}{body}")
}
fn hours2(sec: i64) -> String { format!("{:.2}", (sec as f64 / 3600.0 * 100.0).round() / 100.0) }
/// nameList(): "Tom Becker, Priya Nair +2".
fn name_list(n: &[String]) -> String { if n.len() <= 2 { n.join(", ") } else { format!("{} +{}", n[..2].join(", "), n.len() - 2) } }

// ───────────── computePayroll / getPayroll ─────────────

#[derive(Clone)]
pub(crate) struct Row {
    pub user_id: String, pub name: String, pub email: String, pub title: Option<String>, pub avatar: String,
    pub rate: i64, pub currency: Option<String>, pub w1: i64, pub w2: i64, pub total: i64, pub billable: i64, pub approved: i64,
    pub amount: i64, pub pending_amount: i64, pub status: &'static str, pub activity: bool,
}
fn cents(sec: i64, rate: i64) -> i64 { js_round(sec as f64 / 3600.0 * rate as f64) }

/// Per-person totals for one period (the screen, closing and the CSV export). Contractors are paid through their
/// invoices (Finance → Bills), never through payroll.
pub(crate) async fn compute(db: &sqlx::PgPool, p: Period) -> Result<Vec<Row>, ApiError> {
    let (a, b, w2) = (local_midnight(p.start), local_midnight(p.end), local_midnight(p.start + Duration::days(7)));
    let entries: Vec<(String, NaiveDateTime, i64, bool)> = sqlx::query_as(r#"select "userId", "startedAt", "durationSec"::bigint, billable from "TimeEntry" where "startedAt" >= $1 and "startedAt" < $2 and "endedAt" is not null"#)
        .bind(a).bind(b).fetch_all(db).await?;
    let sheets: Vec<(String, NaiveDateTime, String)> = sqlx::query_as(r#"select "userId", "weekStart", status from "Timesheet" where "weekStart" = any($1)"#)
        .bind(vec![a, w2]).fetch_all(db).await?;
    let activity: HashSet<String> = entries.iter().map(|e| e.0.clone()).chain(sheets.iter().map(|s| s.0.clone())).collect();
    let subs: Vec<String> = sqlx::query_scalar(r#"select "userId" from "Subcontractor" where "userId" is not null"#).fetch_all(db).await?;
    let act: Vec<String> = activity.iter().cloned().collect();
    let users: Vec<(String, String, String, Option<String>, String)> = sqlx::query_as(r#"select id, name, email, title, "avatarColor" from "User"
        where role <> 'CLIENT' and not (id = any($1)) and (active or id = any($2)) order by name asc"#).bind(&subs).bind(&act).fetch_all(db).await?;
    let ids: Vec<String> = users.iter().map(|u| u.0.clone()).collect();
    let rates: HashMap<String, (i64, String)> = sqlx::query_as::<_, (String, i32, String)>(r#"select distinct on ("userId") "userId", "rateCents", currency from "HourlyRate"
        where "userId" = any($1) and "effectiveFrom" <= $2 order by "userId", "effectiveFrom" desc, "createdAt" desc"#).bind(&ids).bind(util::now()).fetch_all(db).await?
        .into_iter().map(|(u, r, c)| (u, (r as i64, c))).collect();
    let mut secs: HashMap<&str, [i64; 2]> = HashMap::new();
    let mut bill: HashMap<&str, i64> = HashMap::new();
    for e in &entries {
        secs.entry(&e.0).or_default()[if e.1 >= w2 { 1 } else { 0 }] += e.2;
        if e.3 { *bill.entry(&e.0).or_default() += e.2; }
    }
    let mut st: HashMap<&str, [String; 2]> = HashMap::new();
    for s in &sheets { st.entry(&s.0).or_insert_with(|| ["DRAFT".into(), "DRAFT".into()])[if s.1 >= w2 { 1 } else { 0 }] = s.2.clone(); }
    Ok(users.into_iter().map(|(id, name, email, title, avatar)| {
        let [w1s, w2s] = secs.get(id.as_str()).copied().unwrap_or([0, 0]);
        let s = st.get(id.as_str()).cloned().unwrap_or_else(|| ["DRAFT".into(), "DRAFT".into()]);
        let rate = rates.get(&id);
        let approved = if s[0] == "APPROVED" { w1s } else { 0 } + if s[1] == "APPROVED" { w2s } else { 0 };
        let total = w1s + w2s;
        let r = rate.map(|r| r.0).unwrap_or(0);
        let status = match combine_status(&s) { "APPROVED" => "approved", "SUBMITTED" => "pending", "REJECTED" => "rejected", _ => "draft" };
        Row {
            billable: bill.get(id.as_str()).copied().unwrap_or(0), activity: activity.contains(&id), user_id: id, name, email, title, avatar,
            rate: r, currency: rate.map(|r| r.1.clone()), w1: w1s, w2: w2s, total, approved,
            amount: cents(approved, r), pending_amount: cents(total - approved, r), status,
        }
    }).collect())
}

async fn closed_of(db: &sqlx::PgPool, p: Period) -> Result<Option<(String, Option<NaiveDateTime>)>, ApiError> {
    Ok(sqlx::query_as(r#"select id, "closedAt" from "PayPeriod" where start = $1"#).bind(local_midnight(p.start)).fetch_optional(db).await?)
}

#[derive(Deserialize)]
pub struct PeriodQ { period: Option<String> }
fn period_from(q: Option<&str>) -> Option<Period> { q.and_then(|s| iso_day(s).ok()).map(period_of) }

/// GET /api/finance/payroll?period=YYYY-MM-DD (any day inside it; default the last pay period).
pub async fn page(State(state): State<Shared>, me: Me, Query(q): Query<PeriodQ>) -> ApiResult<Value> {
    pay_only(&me)?;
    let db = &state.db;
    let p = period_from(q.period.as_deref()).unwrap_or_else(|| period_of(period_of(today()).start - Duration::days(14)));
    let currency = crate::finance::home_currency(db).await?;
    let closed = closed_of(db, p).await?;
    let closed_at = closed.as_ref().and_then(|c| c.1);
    let all: Vec<Row> = match (&closed, closed_at) {
        (Some((pid, _)), Some(_)) => {
            type L = (String, String, Option<String>, String, i32, Option<String>, i32, i32, i32, i32, i32);
            let lines: Vec<L> = sqlx::query_as(r#"select "userId", name, title, "avatarColor", "rateCents", currency, "week1Sec", "week2Sec", "billableSec", "approvedSec", "amountCents" from "PayPeriodLine" where "periodId" = $1"#)
                .bind(pid).fetch_all(db).await?;
            if lines.is_empty() { compute(db, p).await? } else {
                lines.into_iter().map(|l| Row {
                    user_id: l.0, name: l.1, email: String::new(), title: l.2, avatar: l.3, rate: l.4 as i64, currency: l.5, w1: l.6 as i64, w2: l.7 as i64,
                    total: (l.6 + l.7) as i64, billable: l.8 as i64, approved: l.9 as i64, amount: l.10 as i64, pending_amount: 0, status: "approved", activity: true,
                }).collect()
            }
        }
        _ => compute(db, p).await?,
    };
    let counted: Vec<&Row> = all.iter().filter(|r| r.total > 0 || r.activity).collect();
    let waiting: Vec<&&Row> = counted.iter().filter(|r| r.status != "approved" && r.total > 0).collect();
    let rated: Vec<&Row> = all.iter().filter(|r| r.rate > 0).collect();
    let amount: i64 = all.iter().map(|r| r.amount).sum();
    let all_amount = amount + all.iter().map(|r| r.pending_amount).sum::<i64>();
    let approved_sheets = counted.iter().filter(|r| r.status == "approved").count();
    let total_sheets = counted.len();
    let approved_sec: i64 = all.iter().map(|r| r.approved).sum();
    let waiting_sec: i64 = waiting.iter().map(|r| r.total - r.approved).sum();
    let waiting_names: Vec<String> = waiting.iter().map(|r| r.name.clone()).collect();
    let avg = if rated.is_empty() { 0 } else { js_round(rated.iter().map(|r| r.rate).sum::<i64>() as f64 / rated.len() as f64) };
    let can_close = closed_at.is_none() && waiting.is_empty() && !counted.is_empty();
    let pct = |a: f64, b: f64| if b > 0.0 { a / b * 100.0 } else { 0.0 };
    let max_rate = all.iter().map(|r| r.rate).max().unwrap_or(0).max(0);
    let unrated: Vec<String> = all.iter().filter(|r| r.rate == 0).map(|r| r.name.clone()).collect();
    let still = total_sheets - approved_sheets;
    let cards = json!([
        { "title": "Approved hours", "value": js_round(approved_sec as f64 / 3600.0).to_string(), "color": "#52E08A",
          "pct": pct(approved_sheets as f64, total_sheets as f64), "caption": format!("{approved_sheets} of {total_sheets} approved") },
        { "title": "Hours waiting", "value": js_round(waiting_sec as f64 / 3600.0).to_string(), "color": "#FF7A8A",
          "pct": pct(waiting_sec as f64, (approved_sec + waiting_sec) as f64), "caption": if waiting_names.is_empty() { "Nothing waiting".to_string() } else { name_list(&waiting_names) } },
        { "title": "Approved pay", "value": pmoney(amount, &currency, true), "color": "#1268DC",
          "pct": pct(amount as f64, all_amount as f64), "caption": format!("{} of {}", pmoney(amount, &currency, false), pmoney(all_amount, &currency, false)) },
        { "title": "Avg. hourly rate", "value": pmoney(avg, &currency, true), "color": "#1268DC",
          "pct": pct(avg as f64, max_rate as f64), "caption": format!("Per hour · {} people", rated.len()) },
    ]);
    let rows: Vec<Value> = all.iter().map(|r| {
        let cur = r.currency.clone().unwrap_or_else(|| currency.clone());
        let ok = r.status == "approved";
        let (cls, label) = match r.status { "approved" => ("tag-done", "Approved"), "pending" => ("tag-warning", "Pending"), "rejected" => ("tag-delayed", "Sent back"), _ => ("tag-new", "Not submitted") };
        json!({
            "userId": r.user_id, "name": r.name, "title": r.title.clone().unwrap_or_default(), "rateCents": r.rate, "currency": cur,
            "rateLabel": if r.rate > 0 { pmoney(r.rate, &cur, false) } else { "Set rate".into() },
            "hours": format!("{} h", hours2(if ok { r.approved } else { r.total })),
            "amount": pmoney(if ok { r.amount } else { r.amount + r.pending_amount }, &cur, false), "approved": ok, "tagClass": cls, "tag": label,
            "sheetHref": format!("/timesheet?user={}&week={}", r.user_id, iso(p.start)),
        })
    }).collect();
    let payments = match (&closed, closed_at) { (Some((pid, _)), Some(_)) => payments(db, pid, &currency).await?, _ => Value::Null };
    let payments = crate::wise_payouts::with_lines(db, payments).await?; // === wise ===
    Ok(Json(json!({
        "period": { "start": iso(p.start), "end": iso(p.last()), "payDate": iso(p.pay), "label": p.label() },
        "prev": iso(p.start - Duration::days(14)), "next": iso(p.start + Duration::days(14)),
        "pill": format!("{}Pays {}", closed_at.map(|c| format!("Closed {} · ", d_mmm(local(c).date()))).unwrap_or_default(), d_mmm(p.pay)),
        "closed": closed_at.is_some(), "canClose": can_close, "stillWaiting": if closed_at.is_none() { still } else { 0 },
        "unrated": (!unrated.is_empty()).then(|| format!("{} {} no hourly rate yet, so their hours cost nothing in payroll and project margins. Use “Set rate” below.",
            name_list(&unrated), if unrated.len() == 1 { "has" } else { "have" })),
        "cards": cards, "rows": rows,
        "total": { "label": format!("Total · {} people", all.len()), "hours": format!("{} h", hours2(approved_sec + waiting_sec)), "amount": pmoney(all_amount, &currency, false) },
        "payments": payments, "today": iso(today()), "currency": currency,
    })))
}

/// PayrollPayments: per person in a CLOSED period, what was paid and what is due.
async fn payments(db: &sqlx::PgPool, period_id: &str, home: &str) -> Result<Value, ApiError> {
    let lines: Vec<(String, String, String, i32, Option<String>)> = sqlx::query_as(r#"select id, "userId", name, "amountCents", currency from "PayPeriodLine" where "periodId" = $1"#)
        .bind(period_id).fetch_all(db).await?;
    let ids: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
    let users: Vec<String> = lines.iter().map(|l| l.1.clone()).collect();
    let pos = payouts_of(db, "PAYROLL", &ids).await?;
    let bank: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select "userId", "bankSummary" from "PayeeAccount" where "userId" = any($1)"#).bind(&users).fetch_all(db).await?.into_iter().collect();
    let mut rows: Vec<_> = lines.into_iter().filter(|l| l.3 > 0).collect();
    rows.sort_by(|a, b| a.2.to_lowercase().cmp(&b.2.to_lowercase()));
    if rows.is_empty() { return Ok(Value::Null); }
    let mut paid_n = 0;
    let out: Vec<Value> = rows.iter().map(|(id, uid, name, amount, cur)| {
        let cur = cur.clone().unwrap_or_else(|| home.to_string());
        let mine: Vec<&PayoutRow> = pos.iter().filter(|x| &x.ref_id == id).collect();
        let s = pay_state(*amount as i64, &mine);
        if s.state == "PAID" { paid_n += 1; }
        let pending = mine.iter().any(|p| p.method == "WISE" && (p.status == "PENDING_FUNDING" || p.status == "PROCESSING"));
        json!({
            "lineId": id, "userId": uid, "name": name, "bank": bank.get(uid).cloned().unwrap_or_else(|| "No bank details".into()),
            "amount": fmt2(*amount as i64, &cur), "stateTag": pay_state_tag(s.state), "stateLabel": pay_state_label(s.state),
            "stillDue": (s.paid > 0 && s.due > 0).then(|| format!("{} still due", fmt2(s.due, &cur))),
            "error": s.error.filter(|_| s.state != "PAID"),
            "payouts": mine.iter().filter(|p| p.status == "COMPLETED").map(|p| format!("{} · {} · {}{}", fmt2(p.amount_cents as i64, &p.currency),
                if p.method == "WISE" { "Wise" } else { "Recorded" }, dmy(p.paid_at), p.reference.as_ref().map(|r| format!(" · {r}")).unwrap_or_default())).collect::<Vec<_>>(),
            "canPay": s.state != "PAID" && s.state != "NOTHING" && !pending, "pendingWise": pending,
            "dueText": fmt2(s.due, &cur), "dueAmount": format!("{:.2}", s.due as f64 / 100.0), "currency": cur,
        })
    }).collect();
    Ok(json!({ "title": format!("Payments · {paid_n} of {} paid", out.len()), "rows": out }))
}

// ───────────── Rates ─────────────

/// GET /api/payroll/rates/{userId}: current rate + history for the "Set hourly rate" dialog.
pub async fn rates(State(state): State<Shared>, me: Me, Path(user_id): Path<String>) -> ApiResult<Value> {
    pay_only(&me)?;
    let uid = id_ok(&user_id)?;
    let rows: Vec<(i32, String, NaiveDateTime, String)> = sqlx::query_as(r#"select r."rateCents", r.currency, r."effectiveFrom", u.name from "HourlyRate" r join "User" u on u.id = r."setById"
        where r."userId" = $1 order by r."effectiveFrom" desc, r."createdAt" desc"#).bind(&uid).fetch_all(&state.db).await?;
    let now = util::now();
    let current = rows.iter().find(|r| r.2 <= now).map(|r| json!({ "rateCents": r.0, "currency": r.1, "text": money(r.0 as i64, &r.1, true) }));
    let history: Vec<Value> = rows.iter().take(5).map(|r| {
        let t = local(r.2);
        json!({ "rate": format!("{} / h", money(r.0 as i64, &r.1, true)), "meta": format!("from {} {} {}, {} · set by {}", t.day(), MON[t.month0() as usize], t.year(), t.format("%H:%M"), r.3) })
    }).collect();
    Ok(Json(json!({ "current": current, "history": history })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RateIn { user_id: String, rate_cents: i64, currency: String }

/// ISO 4217 codes (validCurrency()).
const ISO_4217: &str = "AED AFN ALL AMD ANG AOA ARS AUD AWG AZN BAM BBD BDT BGN BHD BIF BMD BND BOB BRL BSD BTN BWP BYN BZD CAD CDF CHF CLP CNY COP CRC CUP CVE CZK DJF DKK DOP DZD EGP ERN ETB EUR FJD FKP GBP GEL GHS GIP GMD GNF GTQ GYD HKD HNL HTG HUF IDR ILS INR IQD IRR ISK JMD JOD JPY KES KGS KHR KMF KPW KRW KWD KYD KZT LAK LBP LKR LRD LSL LYD MAD MDL MGA MKD MMK MNT MOP MRU MUR MVR MWK MXN MYR MZN NAD NGN NIO NOK NPR NZD OMR PAB PEN PGK PHP PKR PLN PYG QAR RON RSD RUB RWF SAR SBD SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SVC SYP SZL THB TJS TMT TND TOP TRY TTD TWD TZS UAH UGX USD UYU UZS VES VND VUV WST XAF XCD XOF XPF YER ZAR ZMW ZWL";
pub(crate) fn valid_currency(c: &str) -> bool { c.len() == 3 && ISO_4217.split(' ').any(|x| x == c) }

/// setHourlyRate(): anyone on the team except clients; applies straight away to every pay period that isn't closed.
pub async fn set_rate(State(state): State<Shared>, me: Me, Json(p): Json<RateIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let uid = id_ok(&p.user_id)?;
    if p.rate_cents < 0 { return Err(bad("Rate can't be negative")); }
    if p.rate_cents > 10_000_00 { return Err(bad("Rate is too high")); }
    let cur = p.currency.trim().to_uppercase();
    if !valid_currency(&cur) { return Err(bad("Unknown currency code")); }
    let who: Option<(String, String)> = sqlx::query_as(r#"select name, role from "User" where id = $1"#).bind(&uid).fetch_optional(db).await?;
    let Some((name, role)) = who else { return Err(bad("Unknown person")) };
    if role == "CLIENT" { return Err(bad("Unknown person")); }
    let now = util::now();
    sqlx::query(r#"insert into "HourlyRate" (id, "userId", "rateCents", currency, "effectiveFrom", "setById", "createdAt") values ($1, $2, $3, $4, $5, $6, $5)"#)
        .bind(util::new_id()).bind(&uid).bind(p.rate_cents as i32).bind(&cur).bind(now).bind(&me.id).execute(db).await?;
    money_audit(db, "RATE_CHANGED", &me, (&uid, &name), &format!("{:.2} {cur}/h from {}", p.rate_cents as f64 / 100.0, crate::times::iso(now))).await;
    Ok(Json(json!({ "ok": "Rate saved." })))
}

// ───────────── Closing a period ─────────────

#[derive(Deserialize)]
pub struct CloseIn { period: String }

/// closePeriod(): once the period has ended and every timesheet with hours in it is approved. The close and the
/// snapshot happen in one transaction, so a concurrent close or review can't slip in between.
pub async fn close(State(state): State<Shared>, me: Me, Json(b): Json<CloseIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let p = period_of(iso_day(&b.period).map_err(|_| bad("Invalid date"))?);
    if local_midnight(p.end) > util::now() { return Err(bad("You can only close a pay period after it ends")); }
    let rows = compute(db, p).await?;
    let waiting: Vec<&str> = rows.iter().filter(|r| r.total > 0 && r.status != "approved").map(|r| r.name.as_str()).collect();
    if !waiting.is_empty() { return Err(bad(format!("Still waiting for approval: {}", waiting.join(", ")))); }
    let mut tx = db.begin().await?;
    let start = local_midnight(p.start);
    sqlx::query(r#"insert into "PayPeriod" (id, start) values ($1, $2) on conflict (start) do nothing"#).bind(util::new_id()).bind(start).execute(&mut *tx).await?;
    let pid: Option<String> = sqlx::query_scalar(r#"update "PayPeriod" set "closedAt" = $2, "closedById" = $3 where start = $1 and "closedAt" is null returning id"#)
        .bind(start).bind(util::now()).bind(&me.id).fetch_optional(&mut *tx).await?;
    let Some(pid) = pid else { return Err(bad("This pay period is already closed")) };
    let subs: Vec<String> = sqlx::query_scalar(r#"select "userId" from "Subcontractor" where "userId" is not null"#).fetch_all(&mut *tx).await?;
    let weeks = vec![start, local_midnight(p.start + Duration::days(7))];
    let (still,): (i64,) = sqlx::query_as(r#"select count(*) from "Timesheet" where "weekStart" = any($1) and status in ('SUBMITTED', 'REJECTED') and not ("userId" = any($2))"#)
        .bind(&weeks).bind(&subs).fetch_one(&mut *tx).await?;
    if still > 0 { return Err(bad("A timesheet changed while closing — reload and try again")); }
    for r in rows.iter().filter(|r| r.total > 0 || r.approved > 0) {
        sqlx::query(r#"insert into "PayPeriodLine" (id, "periodId", "userId", name, title, "avatarColor", "rateCents", currency, "week1Sec", "week2Sec", "billableSec", "approvedSec", "amountCents")
            values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)"#)
            .bind(util::new_id()).bind(&pid).bind(&r.user_id).bind(&r.name).bind(&r.title).bind(&r.avatar).bind(r.rate as i32).bind(&r.currency)
            .bind(r.w1 as i32).bind(r.w2 as i32).bind(r.billable as i32).bind(r.approved as i32).bind(r.amount as i32)
            .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let label = format!("{} – {}", iso(p.start), iso(p.last()));
    crate::shared::audit(db, "PERIOD_CLOSED", "MONEY", Some((&me.id, &me.name)), Some(("", &label)), None).await;
    Ok(Json(json!({ "ok": format!("Pay period {label} closed.") })))
}

// ───────────── CSV export ─────────────

fn csv(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

/// GET /api/payroll/export?period=: owners and Finance; any day inside the period, default the current one.
pub async fn export(State(state): State<Shared>, me: Me, Query(q): Query<PeriodQ>) -> Result<Response, ApiError> {
    if !crate::finance::can_see_pay(&me) { return Err(ApiError::forbidden("Only owners and finance can export payroll")); }
    let db = &state.db;
    let p = period_from(q.period.as_deref()).unwrap_or_else(|| period_of(today()));
    let rows = compute(db, p).await?;
    let home = crate::finance::home_currency(db).await?;
    let h = |s: i64| format!("{:.2}", s as f64 / 3600.0);
    let m = |c: i64| format!("{:.2}", c as f64 / 100.0);
    let header = ["Period start", "Period end", "Pay date", "Employee", "Email", "Designation", "Week 1 hours", "Week 2 hours", "Total hours", "Billable hours", "Approved hours", "Status", "Rate", "Currency", "Approved amount", "Pending amount"];
    let mut out = vec![header.iter().map(|x| csv(x)).collect::<Vec<_>>().join(",")];
    let mut n = 0;
    for r in rows.iter().filter(|r| r.total > 0 || r.activity) {
        n += 1;
        let cells = [iso(p.start), iso(p.last()), iso(p.pay), r.name.clone(), r.email.clone(), r.title.clone().unwrap_or_default(), h(r.w1), h(r.w2), h(r.total), h(r.billable), h(r.approved),
            r.status.to_string(), m(r.rate), r.currency.clone().unwrap_or_else(|| home.clone()), m(r.amount), m(r.pending_amount)];
        out.push(cells.iter().map(|c| csv(c)).collect::<Vec<_>>().join(","));
    }
    crate::shared::audit(db, "PAYROLL_EXPORTED", "MONEY", Some((&me.id, &me.name)), Some(("", &format!("Payroll {} – {}", iso(p.start), iso(p.last())))),
        Some(&format!("CSV, {n} {}", if n == 1 { "person" } else { "people" }))).await;
    Ok((StatusCode::OK, [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"payroll-{}.csv\"", iso(p.start))),
        (header::CACHE_CONTROL, "no-store".to_string()),
    ], out.join("\r\n")).into_response())
}

// ───────────── Paying a closed period ─────────────

/// recordPayrollPayment(): money paid outside Omnexiar for one person's line in a CLOSED period.
pub async fn record_payment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<PaymentIn>) -> ApiResult<Value> {
    pay_only(&me)?;
    limit(&me, "finance", 60, 60)?;
    let db = &state.db;
    let (amount, paid_at, reference) = check_payment(&b)?;
    let id = id_ok(&id)?;
    type L = (String, String, String, i32, Option<String>, NaiveDateTime, Option<NaiveDateTime>);
    let l: Option<L> = sqlx::query_as(r#"select l.id, l."userId", l.name, l."amountCents", l.currency, p.start, p."closedAt" from "PayPeriodLine" l join "PayPeriod" p on p.id = l."periodId" where l.id = $1"#)
        .bind(&id).fetch_optional(db).await?;
    let Some((lid, uid, name, line_amount, cur, start, closed)) = l else { return Err(bad("Pay line not found")) };
    if closed.is_none() { return Err(bad("Close the pay period before paying it")); }
    let cur = match cur { Some(c) => c, None => crate::finance::home_currency(db).await? };
    let pos = payouts_of(db, "PAYROLL", std::slice::from_ref(&lid)).await?;
    let before = pay_state(line_amount as i64, &pos.iter().collect::<Vec<_>>());
    if before.state == "PAID" { return Err(bad("Already paid")); }
    if amount > before.due { return Err(bad(format!("That’s more than the {} still due", fmt2(before.due, &cur)))); }
    if before.pending > 0 && amount > before.due - before.pending { return Err(bad("A Wise payment for this person is still waiting. Check its status first.")); }
    let p = period_of(local(start).date());
    let range = format!("{} – {}", dm(local_midnight_utc(p.start)), dmy(local_midnight_utc(p.last())));
    let label = format!("Pay {range} · {name}");
    record_payout(db, "PAYROLL", &lid, &uid, amount, &cur, paid_at, &reference, &me, &label).await?;
    // settlePayout(): paid in full now (and not before) → audit and tell the person.
    let paid_in_full = before.due - amount == 0;
    if paid_in_full {
        money_audit(db, "PAYROLL_PAID", &me, (&lid, &label), &format!("{} paid in full", fmt2(line_amount as i64, &cur))).await;
        let (title, amt) = (format!("Your pay for {range} is paid"), fmt2(line_amount as i64, &cur));
        crate::mail_alerts::person(db, &uid, &title, &[format!("{amt} has been paid to you.")], "/settings?view=account#pay").await;
        tell(db, std::slice::from_ref(&uid), "PAY_PAID", title, amt, "/settings?view=account#pay".into(), None, None).await;
    }
    Ok(Json(json!({ "ok": if paid_in_full { format!("{name} is paid in full.") } else { format!("{} recorded · {} still due.", fmt2(amount, &cur), fmt2(before.due - amount, &cur)) } })))
}
/// A calendar day as the stored-UTC timestamp dayMonth() reads ("23 Nov" for 2026-11-23).
fn local_midnight_utc(d: NaiveDate) -> NaiveDateTime { d.and_hms_opt(0, 0, 0).unwrap() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn periods_and_money() {
        let p = period_of(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!((iso(p.start), iso(p.last()), iso(p.pay)), ("2026-11-23".into(), "2026-12-06".into(), "2026-12-11".into()));
        assert_eq!(p.label(), "23 Nov – 6 Dec 2026");
        assert_eq!(period_of(NaiveDate::from_ymd_opt(2026, 11, 9).unwrap()).label(), "9 – 22 Nov 2026");
        assert_eq!(pmoney(1_123_456, "GBP", true), "£11k");
        assert_eq!(pmoney(45_00, "GBP", true), "£45");
        assert_eq!(pmoney(45_50, "GBP", false), "£45.50");
        assert_eq!(pmoney(99_999_999, "GBP", true), "£1M");
        assert_eq!(name_list(&["A".into(), "B".into(), "C".into()]), "A, B +1");
        assert_eq!(hours2(5400), "1.50");
        assert!(valid_currency("GBP") && !valid_currency("XYZ") && !valid_currency("gbp"));
    }
}
