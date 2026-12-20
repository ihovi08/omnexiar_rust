//! Invoice emails (src/lib/actions/finance.ts sendInvoiceEmail / sendReminderNow and src/lib/invoice-reminders.ts):
//! - "Email the invoice": the client's trading name emails it (PDF attached, Wise pay link or bank details), then it
//!   is SENT. The draft is claimed first so it can't go out twice; if the email fails it goes back to being a draft.
//! - "Send reminder" now, and the automatic reminders 3 days before and 3 days after the due date (run_reminders,
//!   hourly from email_jobs.rs) for sent, unpaid invoices with reminders on. Each automatic slot is claimed through
//!   the unique (invoice, slot) row first, so it is sent once even if two runs overlap; a failed send releases it.
use crate::auth::Me;
use crate::finance::{self, ld, today, Full};
use crate::finance_math::{self as fm, money, Wise};
use crate::mail::{self, Attachment, Email, Opts};
use crate::shared::audit;
use crate::{util, ApiError, ApiResult, Shared};
use axum::{extract::{Path, State}, Json};
use chrono::{Duration, Local, NaiveDate};
use serde::Deserialize;
use serde_json::{json, Value};

fn bad(m: impl Into<String>) -> ApiError { ApiError::bad(m) }

/// bankFacts(): the bank details printed in invoice emails for the invoice's currency.
fn bank_facts(w: &Wise, currency: &str, reference: &str) -> Vec<(String, String)> {
    let a = &w.accounts;
    let mut rows: Vec<(String, String)> = match currency {
        "EUR" => vec![("Account name".into(), w.account_name.clone()), ("IBAN".into(), a.eur.iban.clone()), ("BIC".into(), a.eur.bic.clone())],
        "USD" => vec![("Account name".into(), w.account_name.clone()), ("Routing".into(), a.usd.routing.clone()), ("Account".into(), a.usd.account.clone())],
        _ => vec![("Account name".into(), w.account_name.clone()), ("Sort code".into(), a.gbp.sort_code.clone()), ("Account".into(), a.gbp.account.clone())],
    };
    rows.push(("Reference".into(), reference.into()));
    rows
}

/// The first word of the billing contact, for "Hi Elena,".
fn first_name(inv: &Full) -> String {
    let raw = inv.inv.billing_contact.clone().or_else(|| inv.client.billing_contact.clone()).unwrap_or_default();
    raw.split(|c: char| c.is_whitespace() || c == '(').next().unwrap_or("").to_string()
}
fn greeting(name: &str) -> String { if name.is_empty() { "Hello,".into() } else { format!("Hi {name},") } }

/// GET /api/mail/status — whether email works (the send dialog offers "Email the invoice" only then; local demos
/// without SMTP count as ready, like the Next app in development).
pub async fn status(State(state): State<Shared>, _me: Me) -> ApiResult<Value> {
    let ready = mail::ready(&state.db).await;
    Ok(Json(json!({ "ready": ready || mail::dev(), "smtp": ready, "dev": mail::dev() })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmailIn { to: String, attach_pdf: bool, reminders: bool, auto_mark_paid: bool }

/// POST /api/invoices/{id}/email — sendInvoiceEmail().
pub async fn send_invoice(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<EmailIn>) -> ApiResult<Value> {
    finance::pay_only(&me)?;
    finance::limit(&me, "finance", 60, 60)?;
    finance::limit(&me, "invoice-send", 10, 60)?;
    let db = &state.db;
    let to = p.to.trim().to_string();
    if to.chars().count() < 3 { return Err(bad("Who should get it?")); }
    if to.chars().count() > 160 { return Err(bad("Invalid input")); }
    let Some(address) = fm::email_of(&to) else { return Err(bad("Enter the recipient's email address, like Elena Ruiz <finance@client.com>")) };
    if !mail::ready(db).await && !mail::dev() {
        return Err(bad("Email isn’t set up yet (Settings → Integrations & API keys). Choose “I’ll send it myself” to download the PDF and mark the invoice as sent."));
    }
    let id: String = id.trim().chars().take(64).collect();
    let draft = finance::load_invoice(db, &id).await?.ok_or_else(|| bad("Unknown invoice"))?;
    if draft.inv.status != "DRAFT" { return Err(bad("This invoice was already sent")); }
    finance::actions::assert_sendable(&finance::get_invoicing(db).await?, &draft)?;
    let total = draft.totals.total_cents;
    let sent_at = util::now();
    let claimed = sqlx::query(r#"update "Invoice" set status = 'SENT', "sentAt" = $2, "sentTo" = $3, "sentVia" = 'EMAIL', "totalCents" = $4, "remindersOn" = $5, "autoMarkPaid" = $6, "updatedAt" = $2 where id = $1 and status = 'DRAFT'"#)
        .bind(&draft.inv.id).bind(sent_at).bind(&to).bind(total as i32).bind(p.reminders).bind(p.auto_mark_paid).execute(db).await?.rows_affected();
    if claimed != 1 { return Err(bad("This invoice was already sent")); }
    let r: Result<(String, bool, bool), String> = async {
        let inv = finance::load_invoice(db, &draft.inv.id).await.map_err(|e| e.1)?.ok_or("gone")?;
        let brand = mail::brand_by_id(db, inv.client.trading_name_id.as_deref()).await;
        let wise = finance::get_wise(db).await.map_err(|e| e.1)?;
        let cur = inv.inv.currency.clone();
        let total = inv.totals.total_cents;
        let pay = wise.pay_link(total, &cur, &inv.inv.number);
        let pdf = if p.attach_pdf { Some(finance::pdf::invoice_pdf(db, &inv, "SENT").await.map_err(|e| e.1)?) } else { None };
        let due = fm::d_month_y(ld(inv.inv.due_date));
        let amount = money(total, &cur, true);
        let mut e = Email::new(format!("Invoice {}", inv.inv.number)).kicker("New invoice").greeting(greeting(&first_name(&inv)))
            .p(format!("Please find invoice {} for {amount}{}{}. It's due on {due}.", inv.inv.number,
                inv.project.as_ref().map(|p| format!(" for {p}")).unwrap_or_default(), if pdf.is_some() { " attached" } else { " below" }))
            .p(if pay.is_some() { "You can pay securely by bank transfer, card or Wise with the button below, or by bank transfer using the details here." } else { "You can pay by bank transfer using the details below." })
            .fact("Invoice", inv.inv.number.clone()).fact("Amount due", amount.clone()).fact("Due date", due.clone());
        if let Some(pr) = &inv.project { e = e.fact("Project", pr.clone()); }
        for (k, v) in bank_facts(&wise, &cur, &inv.inv.number) { e = e.fact(k, v); }
        e = match &pay { Some(u) => e.button("Pay with Wise", u.clone()), None => e.button("View invoice", format!("{}/invoices/{}", util::app_url(), inv.inv.id)) };
        e = e.after(format!("Please use {} as the payment reference. Reply to this email if you have any questions.", inv.inv.number));
        let attachments = pdf.map(|b| vec![Attachment { filename: format!("{}.pdf", inv.inv.number), content: b, content_type: "application/pdf".into() }]).unwrap_or_default();
        let brand_name = brand.name.clone();
        mail::send(db, &address, &format!("Invoice {} from {{{{brand}}}} · {amount}", inv.inv.number), e, Opts { brand: Some(brand), attachments, ..Default::default() }).await?;
        Ok((brand_name, p.attach_pdf, pay.is_some()))
    }.await;
    match r {
        Ok((brand, attached, wise_link)) => {
            audit(db, "INVOICE_EMAILED", "MONEY", Some((&me.id, &me.name)), Some((&draft.inv.id, &draft.inv.number)),
                Some(&format!("{} to {address} as {brand}{}{}", money(total, &draft.inv.currency, true), if attached { " · PDF attached" } else { "" }, if wise_link { " · Wise link" } else { "" }))).await;
            Ok(Json(json!({ "ok": format!("{} emailed to {address}.", draft.inv.number) })))
        }
        Err(e) => {
            // Put it back as an editable draft: nothing reached the client.
            sqlx::query(r#"update "Invoice" set status = 'DRAFT', "sentAt" = null, "sentTo" = null, "sentVia" = null, "remindersOn" = false, "autoMarkPaid" = false where id = $1 and status = 'SENT' and "sentAt" = $2"#)
                .bind(&draft.inv.id).bind(sent_at).execute(db).await?;
            audit(db, "INVOICE_SEND_FAILED", "MONEY", Some((&me.id, &me.name)), Some((&draft.inv.id, &draft.inv.number)), Some(&format!("to {address}"))).await;
            eprintln!("[invoice] email failed: {e}");
            Err(bad("The email couldn’t be sent, so the invoice is still a draft. Try again, or choose “I’ll send it myself”."))
        }
    }
}

/// POST /api/invoices/{id}/remind — sendReminderNow(): "Send reminder" now, in the client's brand.
pub async fn remind_now(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    finance::pay_only(&me)?;
    finance::limit(&me, "finance", 60, 60)?;
    finance::limit(&me, "invoice-remind", 10, 60)?;
    let db = &state.db;
    let id: String = id.trim().chars().take(64).collect();
    let number: String = sqlx::query_scalar(r#"select number from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?.ok_or_else(|| bad("Unknown invoice"))?;
    if !mail::ready(db).await && !mail::dev() { return Err(bad("Email isn’t set up yet (Settings → Integrations & API keys), so reminders can’t be sent.")); }
    let to = send_reminder(db, &id, "MANUAL", Some(&me.id)).await.map_err(bad)?;
    audit(db, "INVOICE_REMINDER_SENT", "MONEY", Some((&me.id, &me.name)), Some((&id, &number)), Some(&format!("to {to}"))).await;
    Ok(Json(json!({ "ok": format!("Reminder for {number} sent to {to}.") })))
}

/// sendInvoiceReminder(): emails one reminder for a sent, unpaid invoice and records it. Returns the address.
pub async fn send_reminder(db: &sqlx::PgPool, invoice_id: &str, slot: &str, sent_by: Option<&str>) -> Result<String, String> {
    let inv = finance::load_invoice(db, invoice_id).await.map_err(|e| e.1)?.ok_or("Unknown invoice")?;
    if inv.inv.status != "SENT" { return Err("Only sent, unpaid invoices get reminders".into()); }
    let to = inv.inv.sent_to.as_deref().and_then(fm::email_of).or_else(|| inv.client.billing_email.clone())
        .ok_or_else(|| format!("No email address for {} — add a billing email on the client first", inv.client.name))?;
    let (paid, _, balance) = inv.balance;
    if balance <= 0 { return Err("Nothing left to pay on this invoice".into()); }
    let key = if slot == "MANUAL" { format!("MANUAL-{}", radix36(chrono::Utc::now().timestamp_millis() as u64)) } else { slot.to_string() };
    let claim_id = util::new_id();
    let claimed = sqlx::query(r#"insert into "InvoiceReminder" (id, "invoiceId", slot, "sentTo", "sentById", "sentAt") values ($1, $2, $3, $4, $5, $6) on conflict do nothing"#)
        .bind(&claim_id).bind(&inv.inv.id).bind(&key).bind(&to).bind(sent_by).bind(util::now()).execute(db).await.map_err(|e| e.to_string())?.rows_affected();
    if claimed != 1 { return Err("That reminder was already sent".into()); }
    let r: Result<(), String> = async {
        let brand = mail::brand_by_id(db, inv.client.trading_name_id.as_deref()).await;
        let wise = finance::get_wise(db).await.map_err(|e| e.1)?;
        let cur = inv.inv.currency.as_str();
        let pay = wise.pay_link(balance, cur, &inv.inv.number);
        let due_d = ld(inv.inv.due_date);
        let late = due_d < today();
        let due = fm::d_month_y(due_d);
        let bal = money(balance, cur, true);
        let n = &inv.inv.number;
        let mut e = Email::new(if late { format!("Invoice {n} is overdue") } else { format!("Invoice {n} is due on {due}") })
            .kicker(if late { "Payment overdue" } else { "Payment reminder" }).greeting(greeting(&first_name(&inv)))
            .p(if late { format!("A friendly reminder that invoice {n} was due on {due} and {bal} is still outstanding.") } else { format!("A friendly reminder that invoice {n} for {bal} is due on {due}.") })
            .p("If you've already paid, thank you — please ignore this email.")
            .fact("Invoice", n.clone()).fact("Balance due", bal.clone());
        if paid > 0 { e = e.fact("Paid so far", money(paid, cur, true)); }
        e = e.fact("Due date", due.clone());
        for (k, v) in bank_facts(&wise, cur, n) { e = e.fact(k, v); }
        e = match &pay { Some(u) => e.button("Pay with Wise", u.clone()), None => e.button("View invoice", format!("{}/invoices/{}", util::app_url(), inv.inv.id)) };
        e = e.after(format!("Please use {n} as the payment reference."));
        let subject = if late { format!("Overdue: invoice {n} from {{{{brand}}}}") } else { format!("Reminder: invoice {n} is due {}", fm::d_mmm(due_d)) };
        mail::send(db, &to, &subject, e, Opts::brand(brand)).await
    }.await;
    if let Err(e) = r {
        sqlx::query(r#"delete from "InvoiceReminder" where id = $1"#).bind(&claim_id).execute(db).await.ok();
        return Err(e);
    }
    Ok(to)
}

fn radix36(mut n: u64) -> String {
    const A: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut v = vec![];
    while n > 0 { v.push(A[(n % 36) as usize]); n /= 36; }
    v.reverse();
    String::from_utf8(v).unwrap_or_default()
}

/// Which automatic slot is due today: "BEFORE" from 3 days ahead until the due date (not for invoices sent in the
/// last day), else "AFTER" from 3 days past the due date, once, and not more than 30 days after that.
pub fn due_slot(today: NaiveDate, due: NaiveDate, sent_recently: bool, has_before: bool, has_after: bool) -> Option<&'static str> {
    let (before, after) = (due - Duration::days(3), due + Duration::days(3));
    if !has_before && today >= before && today < due && !sent_recently { return Some("BEFORE"); }
    if !has_after && today >= after && (today - after).num_days() < 30 { return Some("AFTER"); }
    None
}

/// runInvoiceReminders(): one pass of the automatic reminders. Returns how many were sent.
pub async fn run_reminders(db: &sqlx::PgPool) -> usize {
    type Row = (String, String, chrono::NaiveDateTime, Option<chrono::NaiveDateTime>);
    let rows: Vec<Row> = match sqlx::query_as(r#"select id, number, "dueDate", "sentAt" from "Invoice" where status = 'SENT' and "remindersOn""#).fetch_all(db).await {
        Ok(r) => r,
        Err(e) => { eprintln!("[reminders] run failed: {e}"); return 0; }
    };
    let now = util::now();
    let t0 = Local::now().date_naive();
    let mut sent = 0;
    for (id, number, due, sent_at) in rows {
        let slots: Vec<String> = sqlx::query_scalar(r#"select slot from "InvoiceReminder" where "invoiceId" = $1"#).bind(&id).fetch_all(db).await.unwrap_or_default();
        let recent = sent_at.is_some_and(|s| now - s <= Duration::days(1));
        let Some(slot) = due_slot(t0, ld(due), recent, slots.iter().any(|s| s == "BEFORE"), slots.iter().any(|s| s == "AFTER")) else { continue };
        match send_reminder(db, &id, slot, None).await {
            Ok(_) => sent += 1,
            Err(e) => eprintln!("[reminders] {number} {slot} not sent: {e}"),
        }
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(s: &str) -> NaiveDate { NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap() }
    #[test]
    fn reminder_slots() {
        let due = d("2026-12-20");
        assert_eq!(due_slot(d("2026-12-16"), due, false, false, false), None);
        assert_eq!(due_slot(d("2026-12-17"), due, false, false, false), Some("BEFORE"));
        assert_eq!(due_slot(d("2026-12-17"), due, true, false, false), None);
        assert_eq!(due_slot(d("2026-12-19"), due, false, true, false), None);
        assert_eq!(due_slot(d("2026-12-20"), due, false, false, false), None);
        assert_eq!(due_slot(d("2026-12-23"), due, false, true, false), Some("AFTER"));
        assert_eq!(due_slot(d("2026-12-23"), due, false, false, false), Some("AFTER"));
        assert_eq!(due_slot(d("2027-01-22"), due, false, true, false), None);
        assert_eq!(due_slot(d("2027-01-21"), due, false, true, true), None);
    }
    #[test]
    fn radix() { assert_eq!(radix36(35), "z"); assert_eq!(radix36(36), "10"); }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TestIn { send_test_email: bool }

/// POST /api/mail/test — the email part of testIntegration() (Settings → Integrations & API keys → Test): owners
/// only; checks the mail server login and, when asked, emails the owner a test message.
pub async fn test(State(state): State<Shared>, me: Me, Json(b): Json<TestIn>) -> ApiResult<Value> {
    if me.role != "ADMIN" { return Err(ApiError::forbidden("Only owners can do that.")); }
    finance::limit(&me, "integration-test", 10, 600)?;
    let db = &state.db;
    mail::verify_smtp(db).await.map_err(bad)?;
    if !b.send_test_email { return Ok(Json(json!({ "ok": "Connected to the mail server." }))); }
    let to = crate::mail_alerts::email_of(db, &me.id).await.ok_or_else(|| bad("Unknown account"))?;
    mail::send(db, &to, "Omnexiar test email", Email::from_text("Omnexiar test email", "This is a test from Settings → Integrations & API keys."), Opts::default()).await
        .map_err(|_| bad("The mail server is reachable, but the test email couldn't be sent."))?;
    Ok(Json(json!({ "ok": format!("Connected. A test email is on its way to {to}.") })))
}
