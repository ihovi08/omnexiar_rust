//! Automatic draft invoices from each client's billing rate (lib/invoice-auto.ts), run hourly by email_jobs.rs:
//!  - Milestones: one invoice per milestone on its due date.
//!  - Fixed price (per project, from a contract): the share due on signing when it's signed, the rest on the delivery
//!    date; per pay period: the fixed fee when each pay period ends.
//!  - Monthly retainer: the monthly fee every 30 days from the retainer's start.
//!  - Hourly: when each pay period ends, the approved billable hours of every hourly project, at the client's rate.
//! Invoices are created as DRAFTS (owners and Finance are notified and send them), never emailed to the client here.
//! Each one carries an `autoKey` naming what it bills, checked before creating, so nothing is billed twice; only dates
//! from when the rate was set are billed (no backlog of older ones).
use crate::contract_text::{as_kind, parse_terms};
use crate::finance::{self, billable_time, ld, project_name, rate_at, rate_history, RateRow};
use crate::finance_math::{self as fm, money};
use crate::shared::{local_midnight, notify, period_start, Notify};
use crate::{util, ApiError};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use std::collections::HashSet;

struct Line { description: String, qty: f64, unit: &'static str, unit_cents: i64, user_id: Option<String> }
struct Draft { key: String, board_id: Option<String>, label: String, lines: Vec<Line>, period: Option<(NaiveDate, NaiveDate)>, entry_ids: Vec<String> }

#[derive(sqlx::FromRow)]
struct Client {
    id: String,
    name: String,
    currency: String,
    #[sqlx(rename = "paymentTermsDays")] terms: i32,
    #[sqlx(rename = "reverseCharge")] reverse_charge: bool,
    #[sqlx(rename = "billingContact")] billing_contact: Option<String>,
}

fn item(description: String, cents: i64) -> Vec<Line> { vec![Line { description, qty: 1.0, unit: "item", unit_cents: cents, user_id: None }] }
fn iso_day(s: &str) -> Option<NaiveDate> { fm::parse_iso(s) }
/// periodOf(): (start, last day) of the two-week pay period holding `d`.
fn period(d: NaiveDate) -> (NaiveDate, NaiveDate) { let s = period_start(d); (s, s + Duration::days(13)) }

/// dueFor(): what's due for one client up to `today` under its rate in force today (the rate's own start bounds the past).
async fn due_for(db: &sqlx::PgPool, c: &Client, rate: &RateRow, today: NaiveDate) -> Result<Vec<Draft>, ApiError> {
    let created: NaiveDateTime = sqlx::query_scalar(r#"select "createdAt" from "ClientBillingRate" where id = $1"#).bind(&rate.id).fetch_one(db).await?;
    let since = ld(created);
    let mut out = vec![];
    let m = |cents: i64| money(cents, &c.currency, cents % 100 != 0);
    let draft = |key: String, label: String, lines: Vec<Line>, period: Option<(NaiveDate, NaiveDate)>| Draft { key, board_id: None, label, lines, period, entry_ids: vec![] };

    if rate.mode == "MILESTONES" {
        for (i, ms) in rate.ms().iter().enumerate() {
            // "On delivery" milestones are invoiced by hand.
            let Some(due) = iso_day(&ms.due) else { continue };
            if ms.fee_cents == 0 || due > today || due < since { continue; }
            out.push(draft(finance::milestone_key(&rate.id, i), ms.title.clone(), item(format!("{} (due {})", ms.title, fm::d_mmm_y(due)), ms.fee_cents), None));
        }
    }

    if let (true, Some(fixed)) = (rate.mode == "FIXED", rate.fixed.filter(|f| *f != 0).map(i64::from)) {
        if rate.fixed_per.as_deref() == Some("PERIOD") {
            // The fee for each pay period that has ended since the rate was set.
            let first = period(since).0;
            let mut p = period(today - Duration::days(1));
            let mut n = 0;
            while n < 6 && p.1 <= today && p.0 >= first {
                let (start, end) = p;
                let from = if start.month() == end.month() { start.day().to_string() } else { fm::d_mmm(start) };
                out.push(draft(format!("fp:{}:{}", c.id, fm::iso(start)), "Fixed fee".into(), item(format!("Fixed fee, pay period {from} – {}", fm::d_mmm_y(end)), fixed), Some(p)));
                n += 1;
                p = period(start - Duration::days(1));
            }
        } else if let Some(cid) = &rate.source_contract_id {
            // Per project, from a contract: its signing share, then the rest on the delivery date.
            let k: Option<(String, Option<String>, Option<String>, Option<NaiveDateTime>)> =
                sqlx::query_as(r#"select title, kind, terms, "completedAt" from "Contract" where id = $1"#).bind(cid).fetch_optional(db).await?;
            if let Some((title, kind, terms, completed)) = k {
                if let Some(t) = (as_kind(kind.as_deref()) == Some("FIXED")).then(|| parse_terms(terms.as_deref()).and_then(|t| t.fixed)).flatten() {
                    let split = t.split.clamp(0, 100);
                    let sign_share = (fixed as f64 * split as f64 / 100.0).round() as i64;
                    if split > 0 && completed.is_some_and(|d| ld(d) <= today) {
                        out.push(draft(format!("fx:{}:sign", rate.id), format!("On signing · {split}%"), item(format!("{title} — {split}% on signing (of {})", m(fixed)), sign_share), None));
                    }
                    if let Some(deadline) = iso_day(&t.deadline).filter(|d| split < 100 && *d <= today && *d >= since) {
                        out.push(draft(format!("fx:{}:delivery", rate.id), format!("On delivery · {}%", 100 - split),
                            item(format!("{title} — {}% on delivery, {} (of {})", 100 - split, fm::d_mmm_y(deadline), m(fixed)), fixed - sign_share), None));
                    }
                }
            }
        }
    }

    if let (true, Some(fee)) = (rate.mode == "RETAINER", rate.retainer.filter(|f| *f != 0).map(i64::from)) {
        // Every 30 days from the retainer's start (the contract's start date, else when the rate began).
        let start = finance::retainer_start(db, rate).await?;
        for i in 0..400 {
            let cycle = start + Duration::days(30 * i);
            if cycle > today { break; }
            if cycle < since { continue; }
            let end = cycle + Duration::days(29);
            out.push(draft(finance::retainer_key(&c.id, &fm::iso(cycle)), "Monthly retainer".into(),
                item(format!("Monthly retainer, {} – {}", fm::d_mmm(cycle), fm::d_mmm_y(end)), fee), Some((cycle, end))));
        }
    }

    if let (true, Some(hourly)) = (rate.mode == "HOURLY", rate.hourly.filter(|h| *h != 0).map(i64::from)) {
        // The pay period that just ended (and the one before, in case a run was missed), per hourly project.
        let boards: Vec<(String, String)> = sqlx::query_as(r#"select f."boardId", b.name from "BoardFinance" f join "Board" b on b.id = f."boardId"
            where f."clientId" = $1 and f.billing = 'TIME' and b."archivedAt" is null"#).bind(&c.id).fetch_all(db).await?;
        for back in [1i64, 2] {
            let (start, end) = period(period(today).0 - Duration::days(14 * back));
            if start < period(since).0 { continue; }
            for (board_id, board_name) in &boards {
                let time = billable_time(db, std::slice::from_ref(board_id), Some(start), Some(end)).await?;
                if time.is_empty() { continue; }
                let mut ids: Vec<String> = time.iter().map(|e| e.user_id.clone()).collect();
                ids.sort();
                ids.dedup();
                let users: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, name, title from "User" where id = any($1) order by name"#).bind(&ids).fetch_all(db).await?;
                let lines: Vec<Line> = users.into_iter().filter_map(|(id, name, title)| {
                    let sec: i64 = time.iter().filter(|e| e.user_id == id).map(|e| e.sec).sum();
                    let qty = (sec as f64 / 3600.0 * 100.0).round() / 100.0;
                    (qty > 0.0).then(|| Line { description: match title { Some(t) if !t.is_empty() => format!("{t} — {name}"), _ => name }, qty, unit: "h", unit_cents: hourly, user_id: Some(id) })
                }).collect();
                if lines.is_empty() { continue; }
                out.push(Draft { key: format!("hr:{board_id}:{}", fm::iso(start)), board_id: Some(board_id.clone()), label: format!("{} · hours", project_name(board_name)),
                    lines, period: Some((start, end)), entry_ids: time.iter().map(|e| e.id.clone()).collect() });
            }
        }
    }
    Ok(out)
}

/// runAutoInvoices(): one pass, creating every draft that's due and not created yet. Returns the invoice numbers.
pub async fn run(db: &sqlx::PgPool, today: NaiveDate) -> Result<Vec<String>, ApiError> {
    let clients: Vec<Client> = sqlx::query_as(r#"select id, name, currency, "paymentTermsDays", "reverseCharge", "billingContact" from "Client" c
        where exists (select 1 from "ClientBillingRate" r where r."clientId" = c.id)"#).fetch_all(db).await?;
    if clients.is_empty() { return Ok(vec![]); }
    let hist = rate_history(db, &clients.iter().map(|c| c.id.clone()).collect::<Vec<_>>()).await?;
    let settings = finance::get_invoicing(db).await?;
    let Some(std_rate) = settings.vat_rates.iter().find(|r| r.is_default && r.on).or(settings.vat_rates.first()) else { return Ok(vec![]) };
    let owners: Vec<String> = sqlx::query_scalar(r#"select id from "User" where active and role in ('ADMIN', 'FINANCE') order by "createdAt""#).fetch_all(db).await?;
    let now = util::now();
    let mut created = vec![];
    for c in &clients {
        let Some(rate) = rate_at(hist.get(&c.id), now) else { continue };
        let drafts = match due_for(db, c, &rate, today).await {
            Ok(d) => d,
            Err(e) => { eprintln!("[auto-invoices] {}: {}", c.name, e.1); continue; }
        };
        if drafts.is_empty() { continue; }
        let keys: Vec<String> = drafts.iter().map(|d| d.key.clone()).collect();
        let done: HashSet<String> = sqlx::query_scalar::<_, String>(r#"select "autoKey" from "Invoice" where "autoKey" = any($1)"#).bind(&keys).fetch_all(db).await?.into_iter().collect();
        let vat = if c.reverse_charge { settings.vat_rates.iter().find(|r| r.id == "reverse").unwrap_or(std_rate) } else { std_rate };
        let vat_pct = vat.pct.unwrap_or(0.0);
        for d in drafts {
            if done.contains(&d.key) { continue; }
            let totals = fm::compute_totals(&d.lines.iter().map(|l| (l.qty, l.unit_cents, vat_pct)).collect::<Vec<_>>(), false, c.reverse_charge);
            match create(db, c, &rate, &owners, &d, &vat.id, vat_pct, totals.total_cents, today, &settings.number_format).await {
                Ok(Some((id, number))) => {
                    let body = format!("{} · {} · created automatically from {}’s billing rate. Check it and send it.", d.label, money(totals.total_cents, &c.currency, true), c.name);
                    let to: Vec<Option<String>> = owners.iter().map(|o| Some(o.clone())).collect();
                    let _ = notify(db, &to, Notify { kind: "INVOICE_DRAFT", title: format!("Draft invoice {number} for {}", c.name), body: Some(body),
                        href: format!("/finance?tab=invoices&invoice={id}"), actor_name: None }, None).await;
                    created.push(number);
                }
                Ok(None) => {}
                Err(e) => eprintln!("[auto-invoices] {} {}: {}", c.name, d.key, e.1),
            }
        }
    }
    Ok(created)
}

/// One draft in a transaction; None when an earlier run (or a person) already billed it.
#[allow(clippy::too_many_arguments)]
async fn create(db: &sqlx::PgPool, c: &Client, rate: &RateRow, owners: &[String], d: &Draft, vat_id: &str, vat_pct: f64, total: i64, today: NaiveDate, format: &str)
    -> Result<Option<(String, String)>, ApiError> {
    let mut tx = db.begin().await?;
    let n: i64 = sqlx::query_scalar(r#"select count(*) from "Invoice" where "autoKey" = $1"#).bind(&d.key).fetch_one(&mut *tx).await?;
    if n > 0 { return Ok(None); }
    if !d.entry_ids.is_empty() {
        let n: i64 = sqlx::query_scalar(r#"select count(*) from "InvoicedEntry" where "timeEntryId" = any($1)"#).bind(&d.entry_ids).fetch_one(&mut *tx).await?;
        if n > 0 { return Ok(None); } // already billed by hand
    }
    let number = finance::actions::next_invoice_number(&mut tx, format, today.year()).await?;
    let by: Option<Option<String>> = sqlx::query_scalar(r#"select "createdById" from "ClientBillingRate" where id = $1"#).bind(&rate.id).fetch_optional(&mut *tx).await?;
    let by = by.flatten().or_else(|| owners.first().cloned()).unwrap_or_default();
    let id = util::new_id();
    sqlx::query(r#"insert into "Invoice" (id, number, "autoKey", "clientId", "boardId", status, "issueDate", "dueDate", "periodStart", "periodEnd", "periodLabel", currency, "billingContact",
        "reverseCharge", "includePaymentLink", "totalCents", "createdById", "updatedAt") values ($1,$2,$3,$4,$5,'DRAFT',$6,$7,$8,$9,$10,$11,$12,$13,false,$14,$15,$16)"#)
        .bind(&id).bind(&number).bind(&d.key).bind(&c.id).bind(&d.board_id).bind(local_midnight(today)).bind(local_midnight(today + Duration::days(c.terms as i64)))
        .bind(d.period.map(|p| local_midnight(p.0))).bind(d.period.map(|p| local_midnight(p.1))).bind(&d.label).bind(&c.currency).bind(&c.billing_contact)
        .bind(c.reverse_charge).bind(total as i32).bind(&by).bind(util::now())
        .execute(&mut *tx).await?;
    for (i, l) in d.lines.iter().enumerate() {
        sqlx::query(r#"insert into "InvoiceLine" (id, "invoiceId", position, description, qty, unit, "unitCents", "vatRateId", "vatPct", "userId") values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#)
            .bind(util::new_id()).bind(&id).bind(i as i32).bind(&l.description).bind(l.qty).bind(l.unit).bind(l.unit_cents as i32).bind(vat_id).bind(vat_pct).bind(&l.user_id)
            .execute(&mut *tx).await?;
    }
    for e in &d.entry_ids {
        sqlx::query(r#"insert into "InvoicedEntry" ("timeEntryId", "invoiceId") values ($1, $2)"#).bind(e).bind(&id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Some((id, number)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn periods_are_two_weeks() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        let (s, e) = period(d);
        assert!(s <= d && d <= e);
        assert_eq!((e - s).num_days(), 13);
        assert_eq!(period(s - Duration::days(1)).1, s - Duration::days(1));
    }
}
