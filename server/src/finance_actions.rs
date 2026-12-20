//! Invoice actions (src/lib/actions/finance.ts): create, add approved hours, save, mark sent, reminders, payments,
//! mark paid and undo, void, credit notes, discard and duplicate. Every action re-checks the role (owners and Finance),
//! is rate-limited, and never trusts amounts, VAT percentages, totals or numbers from the browser: the server works
//! them out again. Emailing an invoice or a reminder is in email_invoices.rs.
use super::*;
use crate::shared::audit;
use serde::Deserialize;

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

fn bad(m: impl Into<String>) -> ApiError { ApiError::bad(m) }
fn id_ok(s: &str) -> Result<String, ApiError> {
    let s = s.trim();
    if s.is_empty() || s.len() > 64 { Err(bad("Invalid input")) } else { Ok(s.to_string()) }
}
fn iso_ok(s: &str) -> Result<NaiveDate, ApiError> {
    if s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' { fm::parse_iso(s).ok_or_else(|| bad("Invalid date")) } else { Err(bad("Invalid date")) }
}
/// JS number formatting for amounts like hours and percentages ("12.5", "30").
fn num(x: f64) -> String { format!("{x}") }
fn ok(msg: impl Into<String>) -> Json<Value> { Json(json!({ "ok": msg.into() })) }
async fn money_audit(db: &sqlx::PgPool, action: &str, me: &Me, target: (&str, &str), detail: Option<&str>) {
    audit(db, action, "MONEY", Some((&me.id, &me.name)), Some(target), detail).await;
}
fn guard(me: &Me) -> Result<(), ApiError> { pay_only(me)?; limit(me, "finance", 60, 60) }

/// nextInvoiceNumber(): one more than the highest counter this year. Callers hold the numbering lock.
pub(crate) async fn next_invoice_number(tx: &mut Tx<'_>, format: &str, year: i32) -> Result<String, ApiError> {
    sqlx::query("select pg_advisory_xact_lock(731100418)").execute(&mut **tx).await?;
    let prefix = fm::number_prefix(format, year);
    let rows: Vec<String> = sqlx::query_scalar(r#"select number from "Invoice" where left(number, $2) = $1"#).bind(&prefix).bind(prefix.chars().count() as i32).fetch_all(&mut **tx).await?;
    let max = rows.iter().filter_map(|n| fm::number_counter(format, year, n)).max().unwrap_or(0);
    Ok(fm::format_number(format, year, max + 1))
}
/// CN-2026-001: credit notes have their own yearly counter.
async fn next_credit_number(tx: &mut Tx<'_>, year: i32) -> Result<String, ApiError> {
    sqlx::query("select pg_advisory_xact_lock(731100419)").execute(&mut **tx).await?;
    let rows: Vec<String> = sqlx::query_scalar(r#"select number from "CreditNote" where number like $1"#).bind(format!("CN-{year}-%")).fetch_all(&mut **tx).await?;
    let max = rows.iter().filter_map(|n| fm::number_counter("CN-{YYYY}-{###}", year, n)).max().unwrap_or(0);
    Ok(fm::format_number("CN-{YYYY}-{###}", year, max + 1))
}

/// What's still owed, read inside the transaction (the invoice row is locked first).
async fn owed(tx: &mut Tx<'_>, id: &str) -> Result<(String, i64, i64), ApiError> {
    let (status, total): (String, i32) = sqlx::query_as(r#"select status, "totalCents" from "Invoice" where id = $1 for update"#).bind(id).fetch_one(&mut **tx).await?;
    let pays: Vec<i32> = sqlx::query_scalar(r#"select "amountCents" from "InvoicePayment" where "invoiceId" = $1"#).bind(id).fetch_all(&mut **tx).await?;
    let crs: Vec<i32> = sqlx::query_scalar(r#"select "amountCents" from "CreditNote" where "invoiceId" = $1"#).bind(id).fetch_all(&mut **tx).await?;
    let p: Vec<i64> = pays.into_iter().map(i64::from).collect();
    let c: Vec<i64> = crs.into_iter().map(i64::from).collect();
    let (_, _, balance) = fm::invoice_balance(&status, total as i64, &p, &c);
    Ok((status, total as i64, balance))
}

struct NewLine { description: String, qty: f64, unit: String, unit_cents: i64, vat_rate_id: String, vat_pct: f64, user_id: Option<String> }
async fn insert_lines(tx: &mut Tx<'_>, invoice_id: &str, lines: &[NewLine]) -> Result<(), ApiError> {
    for (i, l) in lines.iter().enumerate() {
        sqlx::query(r#"insert into "InvoiceLine" (id, "invoiceId", position, description, qty, unit, "unitCents", "vatRateId", "vatPct", "userId") values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)"#)
            .bind(util::new_id()).bind(invoice_id).bind(i as i32).bind(&l.description).bind(l.qty).bind(&l.unit).bind(l.unit_cents as i32).bind(&l.vat_rate_id).bind(l.vat_pct).bind(&l.user_id)
            .execute(&mut **tx).await?;
    }
    Ok(())
}
fn totals_of(lines: &[NewLine], incl: bool, rc: bool) -> fm::Totals {
    fm::compute_totals(&lines.iter().map(|l| (l.qty, l.unit_cents, l.vat_pct)).collect::<Vec<_>>(), incl, rc)
}

// ───────────── Hours at the client's rate ─────────────

/// Approved hours → one line per person (and per rate, if the rate changed in the period) at the client's hourly rate.
async fn hour_lines(db: &sqlx::PgPool, client: &ClientRow, time: &[Time]) -> Result<Vec<NewLine>, ApiError> {
    let hist = rate_history(db, std::slice::from_ref(&client.id)).await?.remove(&client.id).unwrap_or_default();
    if hist.is_empty() { return Err(bad(format!("Set {}’s billing rate first (People → Clients → Billing)", client.name))); }
    let mut groups: Vec<(String, RateRow, i64)> = vec![];
    for e in time {
        let Some(r) = rate_at(Some(&hist), e.started_at) else {
            return Err(bad(format!("{}’s rate starts {} — some hours are earlier. Set the rate from an earlier pay period.", client.name, fm::d_mmm_y(ld(hist[0].applies_from)))));
        };
        if r.hourly_cents().is_none() { return Err(bad(format!("{} is billed a fixed price, not by the hour", client.name))); }
        match groups.iter_mut().find(|g| g.0 == e.user_id && g.1.id == r.id) { Some(g) => g.2 += e.sec, None => groups.push((e.user_id.clone(), r, e.sec)) }
    }
    let users: Vec<String> = groups.iter().map(|g| g.0.clone()).collect();
    let who: HashMap<String, (String, Option<String>)> = sqlx::query_as::<_, (String, String, Option<String>)>(r#"select id, name, title from "User" where id = any($1)"#)
        .bind(&users).fetch_all(db).await?.into_iter().map(|(id, n, t)| (id, (n, t))).collect();
    let rates: HashSet<String> = groups.iter().map(|g| g.1.id.clone()).collect();
    groups.sort_by(|a, b| b.2.cmp(&a.2));
    Ok(groups.into_iter().map(|(uid, r, sec)| {
        let name = match who.get(&uid) { Some((n, Some(t))) if !t.is_empty() => format!("{t} — {n}"), Some((n, _)) => n.clone(), None => "Hours".into() };
        NewLine {
            description: if rates.len() > 1 { format!("{name} (rate from {})", fm::d_mmm(ld(r.applies_from))) } else { name },
            qty: fm::js_round(sec as f64 / 3600.0 * 100.0) as f64 / 100.0, unit: "h".into(), unit_cents: r.hourly_cents().unwrap_or(0),
            vat_rate_id: String::new(), vat_pct: 0.0, user_id: Some(uid),
        }
    }).collect())
}

// ───────────── New invoice ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateIn {
    client_id: String,
    board_id: Option<String>,
    mode: String,
    from: Option<String>,
    to: Option<String>,
    fixed_pct: Option<f64>,
    fixed_label: Option<String>,
    milestone_id: Option<String>,
    rate_milestone: Option<i64>,
    cycle: Option<String>,
}

/// createInvoice(): a new draft, by how the project is billed (hours, part of a fixed price, a pay period's fixed fee,
/// one milestone, one of the rate's milestones, a retainer month, or blank).
pub async fn create(State(state): State<Shared>, me: Me, Json(p): Json<CreateIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    if !["hours", "fixed", "period", "milestone", "blank", "ratems", "retainer"].contains(&p.mode.as_str()) { return Err(bad("Invalid input")); }
    let client_id = id_ok(&p.client_id)?;
    let board_id = match &p.board_id { Some(b) => Some(id_ok(b)?), None => None };
    let client: ClientRow = sqlx::query_as(&format!("{CLIENT_SQL} where id = $1")).bind(&client_id).fetch_optional(db).await?.ok_or_else(|| bad("Unknown client"))?;
    // (billing, valueCents, clientId, board name)
    let fin: Option<(String, Option<i32>, Option<String>, String)> = match &board_id {
        Some(b) => sqlx::query_as(r#"select f.billing, f."valueCents", f."clientId", bo.name from "BoardFinance" f join "Board" bo on bo.id = f."boardId" where f."boardId" = $1"#).bind(b).fetch_optional(db).await?,
        None => None,
    };
    if board_id.is_some() && fin.as_ref().and_then(|f| f.2.as_deref()) != Some(client.id.as_str()) { return Err(bad("That project doesn't belong to this client")); }
    let settings = get_invoicing(db).await?;
    let vat = settings.rate_for(client.reverse_charge).clone();
    let vline = |description: String, unit_cents: i64| NewLine { description, qty: 1.0, unit: "item".into(), unit_cents, vat_rate_id: vat.id.clone(), vat_pct: vat.pct.unwrap_or(0.0), user_id: None };
    let cur = client.currency.clone();
    let hist = rate_history(db, std::slice::from_ref(&client.id)).await?;
    let mut lines: Vec<NewLine> = vec![];
    let mut entry_ids: Vec<String> = vec![];
    let (mut ps, mut pe, mut plabel): (Option<NaiveDate>, Option<NaiveDate>, Option<String>) = (None, None, None);
    let mut milestone_id: Option<String> = None;
    let mut auto_key: Option<String> = None;

    match p.mode.as_str() {
        "hours" => {
            let (Some(b), Some(f), Some(t)) = (&board_id, &p.from, &p.to) else { return Err(bad("Choose a project and a period")) };
            let (from, to) = (iso_ok(f)?, iso_ok(t)?);
            if to < from { return Err(bad("The period ends before it starts")); }
            let time = billable_time(db, std::slice::from_ref(b), Some(from), Some(to)).await?;
            if time.is_empty() { return Err(bad("No approved billable hours to invoice in that period")); }
            lines = hour_lines(db, &client, &time).await?.into_iter().map(|l| NewLine { vat_rate_id: vat.id.clone(), vat_pct: vat.pct.unwrap_or(0.0), ..l }).collect();
            entry_ids = time.iter().map(|e| e.id.clone()).collect();
            (ps, pe) = (Some(from), Some(to));
        }
        "fixed" => {
            // The project's own fixed price, or else the client's fixed price per project.
            let rate = rate_at(hist.get(&client.id), now());
            let price = fin.as_ref().and_then(|f| f.1.map(i64::from)).or_else(|| rate.as_ref().filter(|r| r.mode == "FIXED" && r.fixed_per.as_deref() == Some("PROJECT")).and_then(|r| r.fixed.map(i64::from)));
            let pct = p.fixed_pct.filter(|x| (1.0..=100.0).contains(x));
            let (Some(f), Some(price), Some(pct)) = (fin.as_ref().filter(|f| f.0 == "FIXED"), price.filter(|x| *x != 0), pct) else { return Err(bad("This project has no fixed price to bill from")) };
            let label = p.fixed_label.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Instalment").chars().take(60).collect::<String>();
            plabel = Some(format!("{label} · {}%", num(pct)));
            lines.push(vline(format!("{} — {label} ({}% of {})", project_name(&f.3), num(pct), money(price, &cur, false)), fm::js_round(price as f64 * pct / 100.0)));
        }
        "period" => {
            let Some(f) = &p.from else { return Err(bad("Choose a pay period")) };
            let (start, end) = period_of(iso_ok(f)?);
            let rate = rate_at(hist.get(&client.id), local_midnight(start));
            let Some(fee) = rate.as_ref().filter(|r| r.mode == "FIXED" && r.fixed_per.as_deref() == Some("PERIOD")).and_then(|r| r.fixed) else {
                return Err(bad(format!("{} isn’t billed a fixed price per pay period in that period", client.name)));
            };
            let dupe: Option<String> = sqlx::query_scalar(r#"select number from "Invoice" where "clientId" = $1 and status <> 'VOID' and "periodStart" = $2 and "periodEnd" = $3 and "periodLabel" = 'Fixed fee' and ($4::text is null or "boardId" = $4) limit 1"#)
                .bind(&client.id).bind(local_midnight(start)).bind(local_midnight(end)).bind(&board_id).fetch_optional(db).await?;
            if let Some(n) = dupe { return Err(bad(format!("{n} already bills {}’s fixed fee for this pay period", client.name))); }
            (ps, pe, plabel) = (Some(start), Some(end), Some("Fixed fee".into()));
            let what = fin.as_ref().map(|f| project_name(&f.3)).unwrap_or_else(|| client.name.clone());
            lines.push(vline(format!("{what} — fixed fee, pay period {}", fm::range_text_y(start, end)), fee as i64));
        }
        "ratems" | "retainer" => {
            // From the client's billing rate (its contract). Same keys as the automatic drafts: each is invoiced once.
            let rate = rate_at(hist.get(&client.id), now());
            if p.mode == "ratems" {
                let idx = p.rate_milestone.filter(|i| (0..=29).contains(i)).map(|i| i as usize);
                let r = rate.as_ref().filter(|r| r.mode == "MILESTONES");
                let m = match (r, idx) { (Some(r), Some(i)) => r.ms().get(i).cloned(), _ => None };
                let (Some(r), Some(m), Some(i)) = (r, m, idx) else { return Err(bad(format!("{} isn’t billed by milestones, or that milestone is gone", client.name))) };
                auto_key = Some(milestone_key(&r.id, i));
                plabel = Some(m.title.clone());
                let due = fm::parse_iso(&m.due).map(|d| format!(" (due {})", fm::d_mmm_y(d))).unwrap_or_default();
                lines.push(vline(format!("{}{due}", m.title), m.fee_cents));
            } else {
                let fee = rate.as_ref().filter(|r| r.mode == "RETAINER").and_then(|r| r.retainer).filter(|f| *f > 0);
                let (Some(fee), Some(c)) = (fee, &p.cycle) else { return Err(bad(format!("{} isn’t on a monthly retainer", client.name))) };
                let start = iso_ok(c)?;
                let end = start + Duration::days(29);
                (ps, pe) = (Some(start), Some(end));
                auto_key = Some(retainer_key(&client.id, c));
                plabel = Some("Monthly retainer".into());
                lines.push(vline(format!("Monthly retainer, {} – {}", fm::d_mmm(start), fm::d_mmm_y(end)), fee as i64));
            }
            let key = auto_key.clone().unwrap_or_default();
            if let Some(n) = billed_keys(db, std::slice::from_ref(&key)).await?.get(&key) {
                return Err(bad(format!("{n} already bills this {}", if p.mode == "ratems" { "milestone" } else { "retainer month" })));
            }
        }
        "milestone" => {
            let (Some(f), Some(b), Some(mid)) = (fin.as_ref().filter(|f| f.0 == "MILESTONE"), &board_id, &p.milestone_id) else { return Err(bad("Choose a milestone to invoice")) };
            let m: Option<(String, String, NaiveDateTime, Option<i32>, Option<String>)> = sqlx::query_as(r#"select id, title, date, "amountCents", "invoiceId" from "Milestone" where id = $1 and "boardId" = $2"#)
                .bind(mid).bind(b).fetch_optional(db).await?;
            let Some(m) = m else { return Err(bad("Unknown milestone")) };
            if m.4.is_some() { return Err(bad(format!("{} has already been invoiced", m.1))); }
            let Some(amount) = m.3.filter(|a| *a != 0) else { return Err(bad(format!("{} has no amount — set it in the project's finances", m.1))) };
            milestone_id = Some(m.0.clone());
            plabel = Some(m.1.clone());
            lines.push(vline(format!("{} — {} (due {})", project_name(&f.3), m.1, fm::d_mmm_y(ld(m.2))), amount as i64));
        }
        _ => {}
    }

    let issue = today();
    let totals = totals_of(&lines, false, client.reverse_charge);
    let mut fields = Map::new();
    if let (Some(a), Some(b)) = (ps, pe) {
        if settings.fields_for(&client.id, &json_list(&client.required_fields)).iter().any(|f| f.id == "period") { fields.insert("period".into(), json!(fm::range_text_y(a, b))); }
    }
    let id = util::new_id();
    let mut tx = db.begin().await?;
    // Double-billing guard: no entry may have been picked up meanwhile.
    if !entry_ids.is_empty() {
        let n: i64 = sqlx::query_scalar(r#"select count(*) from "InvoicedEntry" where "timeEntryId" = any($1)"#).bind(&entry_ids).fetch_one(&mut *tx).await?;
        if n > 0 { return Err(bad("Some of these hours were just invoiced — reload and try again")); }
    }
    let number = next_invoice_number(&mut tx, &settings.number_format, issue.year()).await?;
    sqlx::query(r#"insert into "Invoice" (id, number, "autoKey", "clientId", "boardId", status, "issueDate", "dueDate", "periodStart", "periodEnd", "periodLabel", currency, "billingContact",
        "reverseCharge", "includePaymentLink", "customFields", "totalCents", "createdById", "updatedAt") values ($1,$2,$3,$4,$5,'DRAFT',$6,$7,$8,$9,$10,$11,$12,$13,false,$14,$15,$16,$17)"#)
        .bind(&id).bind(&number).bind(&auto_key).bind(&client.id).bind(&board_id).bind(local_midnight(issue)).bind(local_midnight(issue + Duration::days(client.terms as i64)))
        .bind(ps.map(local_midnight)).bind(pe.map(local_midnight)).bind(&plabel).bind(&cur).bind(&client.billing_contact).bind(client.reverse_charge)
        .bind(Value::Object(fields).to_string()).bind(totals.total_cents as i32).bind(&me.id).bind(util::now())
        .execute(&mut *tx).await?;
    insert_lines(&mut tx, &id, &lines).await?;
    for e in &entry_ids {
        sqlx::query(r#"insert into "InvoicedEntry" ("timeEntryId", "invoiceId") values ($1, $2)"#).bind(e).bind(&id).execute(&mut *tx).await?;
    }
    // Each milestone is billed once: claim it inside the transaction so two drafts can't both take it.
    if let Some(mid) = &milestone_id {
        let n = sqlx::query(r#"update "Milestone" set "invoiceId" = $1 where id = $2 and "invoiceId" is null"#).bind(&id).bind(mid).execute(&mut *tx).await?.rows_affected();
        if n != 1 { return Err(bad("That milestone was just invoiced — reload and try again")); }
    }
    tx.commit().await?;
    money_audit(db, "INVOICE_CREATED", &me, (&id, &number), Some(&format!("{} · {}", client.name, money(totals.total_cents, &cur, true)))).await;
    Ok(Json(json!({ "ok": format!("{number} created as a draft."), "id": id })))
}

/// addApprovedHours(): pull approved, billable, not-yet-invoiced hours on the draft's project (within its period) in at
/// the client's rate. A person who already has an hours line at that rate gets more hours on it; others get a new line.
pub async fn add_hours(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let inv = load_invoice(db, &id_ok(&id)?).await?.ok_or_else(|| bad("Unknown invoice"))?;
    if inv.inv.status != "DRAFT" { return Err(bad("Only drafts can be edited — this invoice has been sent")); }
    let Some(board) = &inv.inv.board_id else { return Err(bad("This invoice isn't linked to a project, so there are no hours to add")) };
    let time = billable_time(db, std::slice::from_ref(board), inv.inv.period_start.map(ld), inv.inv.period_end.map(ld)).await?;
    if time.is_empty() { return Err(bad("No new approved billable hours for this project and period")); }
    let added = hour_lines(db, &inv.client, &time).await?;
    let settings = get_invoicing(db).await?;
    let vat = settings.rate_for(inv.inv.reverse_charge).clone();
    let mut lines: Vec<NewLine> = inv.lines.iter().map(|l| NewLine {
        description: l.description.clone(), qty: l.qty, unit: l.unit.clone(), unit_cents: l.unit_cents as i64, vat_rate_id: l.vat_rate_id.clone(), vat_pct: l.vat_pct, user_id: l.user_id.clone(),
    }).collect();
    for a in added {
        match lines.iter_mut().find(|l| l.user_id == a.user_id && l.unit == "h" && l.unit_cents == a.unit_cents) {
            Some(l) => l.qty = fm::js_round((l.qty + a.qty) * 100.0) as f64 / 100.0,
            None => lines.push(NewLine { vat_rate_id: vat.id.clone(), vat_pct: vat.pct.unwrap_or(0.0), ..a }),
        }
    }
    let totals = totals_of(&lines, inv.inv.prices_include_vat, inv.inv.reverse_charge);
    let ids: Vec<String> = time.iter().map(|e| e.id.clone()).collect();
    let mut tx = db.begin().await?;
    let n: i64 = sqlx::query_scalar(r#"select count(*) from "InvoicedEntry" where "timeEntryId" = any($1)"#).bind(&ids).fetch_one(&mut *tx).await?;
    if n > 0 { return Err(bad("Some of these hours were just invoiced — reload and try again")); }
    let n = sqlx::query(r#"update "Invoice" set "totalCents" = $2, "updatedAt" = $3 where id = $1 and status = 'DRAFT'"#).bind(&inv.inv.id).bind(totals.total_cents as i32).bind(util::now()).execute(&mut *tx).await?.rows_affected();
    if n != 1 { return Err(bad("This invoice was sent meanwhile — reload to see it")); }
    sqlx::query(r#"delete from "InvoiceLine" where "invoiceId" = $1"#).bind(&inv.inv.id).execute(&mut *tx).await?;
    insert_lines(&mut tx, &inv.inv.id, &lines).await?;
    for e in &ids { sqlx::query(r#"insert into "InvoicedEntry" ("timeEntryId", "invoiceId") values ($1, $2)"#).bind(e).bind(&inv.inv.id).execute(&mut *tx).await?; }
    tx.commit().await?;
    let hours = fm::js_round(time.iter().map(|e| e.sec).sum::<i64>() as f64 / 3600.0 * 100.0) as f64 / 100.0;
    money_audit(db, "INVOICE_UPDATED", &me, (&inv.inv.id, &inv.inv.number), Some(&format!("Added {} h of approved time", num(hours)))).await;
    Ok(ok(format!("Added {} h of approved time to {}.", num(hours), inv.inv.number)))
}

// ───────────── Save a draft ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineIn { description: String, qty: f64, unit: String, unit_cents: f64, vat_rate_id: String, #[serde(default)] user_id: Option<String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveIn {
    issue_date: String, due_date: String, billing_contact: String, prices_include_vat: bool, reverse_charge: bool,
    custom_fields: HashMap<String, String>, hidden_fields: Vec<String>, lines: Vec<LineIn>,
}
fn adhoc_key(k: &str) -> bool {
    let Some(rest) = k.strip_prefix("x:") else { return false };
    let n = rest.chars().count();
    (1..=60).contains(&n) && rest.chars().all(|c| c.is_alphanumeric() || c == '_' || " .-·".contains(c))
}

/// saveInvoice(): VAT percentages come from the current settings, never from the browser. Sent invoices are frozen.
pub async fn save(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<SaveIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    let issue = iso_ok(&p.issue_date)?;
    let due = iso_ok(&p.due_date)?;
    let contact = p.billing_contact.trim().to_string();
    if contact.chars().count() > 120 { return Err(bad("The billing contact is too long")); }
    if p.lines.is_empty() { return Err(bad("An invoice needs at least one line")); }
    if p.lines.len() > 100 || p.hidden_fields.len() > 40 || p.custom_fields.len() > 60 { return Err(bad("Invalid input")); }
    let inv: Option<(String, String)> = sqlx::query_as(r#"select status, number from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((status, number)) = inv else { return Err(bad("Unknown invoice")) };
    if status != "DRAFT" { return Err(bad("Only drafts can be edited — this invoice has been sent")); }
    if due < issue { return Err(bad("The due date is before the invoice date")); }
    let settings = get_invoicing(db).await?;
    let mut lines = vec![];
    for l in &p.lines {
        let d = l.description.trim();
        if d.is_empty() { return Err(bad("Every line needs a description")); }
        if d.chars().count() > 200 || !(-10_000.0..=10_000.0).contains(&l.qty) || !l.qty.is_finite() || l.unit_cents.fract() != 0.0 || l.unit_cents.abs() > 100_000_000.0 || !["h", "item"].contains(&l.unit.as_str()) {
            return Err(bad("Invalid input"));
        }
        let r = settings.vat_rates.iter().find(|v| v.id == l.vat_rate_id).ok_or_else(|| bad("Unknown VAT rate on a line"))?;
        let uid = match &l.user_id { Some(u) => Some(id_ok(u)?), None => None };
        lines.push(NewLine { description: d.to_string(), qty: l.qty, unit: l.unit.clone(), unit_cents: l.unit_cents as i64, vat_rate_id: r.id.clone(), vat_pct: r.pct.unwrap_or(0.0), user_id: uid });
    }
    // Custom fields: only known ids or ad-hoc "x:" fields for this invoice.
    let known: HashSet<&str> = settings.custom_fields.iter().map(|f| f.id.as_str()).collect();
    let mut fields = Map::new();
    for (k, v) in &p.custom_fields {
        let v = v.trim();
        if k.chars().count() > 80 || v.chars().count() > 200 { return Err(bad("Invalid input")); }
        if (known.contains(k.as_str()) || adhoc_key(k)) && !v.is_empty() { fields.insert(k.clone(), json!(v)); }
    }
    let hidden: Vec<&String> = p.hidden_fields.iter().filter(|h| fields.contains_key(h.as_str())).collect();
    let totals = totals_of(&lines, p.prices_include_vat, p.reverse_charge);
    let mut tx = db.begin().await?;
    let n = sqlx::query(r#"update "Invoice" set "issueDate" = $2, "dueDate" = $3, "billingContact" = $4, "pricesIncludeVat" = $5, "reverseCharge" = $6, "customFields" = $7, "hiddenFields" = $8, "totalCents" = $9, "updatedAt" = $10 where id = $1 and status = 'DRAFT'"#)
        .bind(&id).bind(local_midnight(issue)).bind(local_midnight(due)).bind((!contact.is_empty()).then_some(&contact)).bind(p.prices_include_vat).bind(p.reverse_charge)
        .bind(Value::Object(fields).to_string()).bind(serde_json::to_string(&hidden).unwrap_or_else(|_| "[]".into())).bind(totals.total_cents as i32).bind(util::now())
        .execute(&mut *tx).await?.rows_affected();
    if n != 1 { return Err(bad("This invoice was sent meanwhile — reload to see it")); }
    sqlx::query(r#"delete from "InvoiceLine" where "invoiceId" = $1"#).bind(&id).execute(&mut *tx).await?;
    insert_lines(&mut tx, &id, &lines).await?;
    tx.commit().await?;
    Ok(ok(format!("{number} saved.")))
}

/// assertSendable(): required fields filled and at least one line.
pub(crate) fn assert_sendable(settings: &Invoicing, inv: &Full) -> Result<(), ApiError> {
    let fields = json_map(&inv.inv.custom_fields);
    let missing: Vec<String> = settings.required_for(&inv.client.id, &json_list(&inv.client.required_fields)).iter()
        .filter(|f| fields.get(&f.id).and_then(|v| v.as_str()).is_none_or(|v| v.is_empty())).map(|f| f.name.clone()).collect();
    if !missing.is_empty() { return Err(bad(format!("Fill in {} first (required by {})", missing.join(", "), inv.client.name))); }
    if inv.lines.is_empty() { return Err(bad("An invoice needs at least one line")); }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SentIn { to: String, #[serde(default)] reminders: bool, #[serde(default)] auto_mark_paid: bool }

/// markInvoiceSent(): "I'll send it myself" — the PDF went to the client outside Omnexiar. Frozen from here on.
pub async fn mark_sent(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<SentIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let inv = load_invoice(db, &id_ok(&id)?).await?.ok_or_else(|| bad("Unknown invoice"))?;
    if inv.inv.status != "DRAFT" { return Err(bad("This invoice was already sent")); }
    let to = p.to.trim().to_string();
    if to.chars().count() < 3 { return Err(bad("Who did you send it to?")); }
    if to.chars().count() > 160 { return Err(bad("Invalid input")); }
    assert_sendable(&get_invoicing(db).await?, &inv)?;
    let total = inv.totals.total_cents;
    let reminders = p.reminders && (fm::email_of(&to).is_some() || inv.client.billing_email.is_some());
    let n = sqlx::query(r#"update "Invoice" set status = 'SENT', "sentAt" = $2, "sentTo" = $3, "sentVia" = 'MANUAL', "totalCents" = $4, "remindersOn" = $5, "autoMarkPaid" = $6, "updatedAt" = $2 where id = $1 and status = 'DRAFT'"#)
        .bind(&inv.inv.id).bind(util::now()).bind(&to).bind(total as i32).bind(reminders).bind(p.auto_mark_paid).execute(db).await?.rows_affected();
    if n != 1 { return Err(bad("This invoice was already sent")); }
    money_audit(db, "INVOICE_SENT", &me, (&inv.inv.id, &inv.inv.number), Some(&format!("{} to {to} · sent by hand", money(total, &inv.inv.currency, true)))).await;
    Ok(ok(format!("{} marked as sent.", inv.inv.number)))
}

#[derive(Deserialize)]
pub struct OnIn { on: bool }
/// setInvoiceReminders(): automatic reminders on or off for a sent invoice.
pub async fn reminders(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<OnIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let inv = load_invoice(db, &id_ok(&id)?).await?.filter(|i| i.inv.status == "SENT").ok_or_else(|| bad("Only sent, unpaid invoices get reminders"))?;
    if p.on && inv.inv.sent_to.as_deref().and_then(fm::email_of).is_none() && inv.client.billing_email.is_none() { return Err(bad("Add a billing email on the client first")); }
    sqlx::query(r#"update "Invoice" set "remindersOn" = $2, "updatedAt" = $3 where id = $1"#).bind(&inv.inv.id).bind(p.on).bind(util::now()).execute(db).await?;
    money_audit(db, "INVOICE_UPDATED", &me, (&inv.inv.id, &inv.inv.number), Some(if p.on { "automatic reminders on" } else { "automatic reminders off" })).await;
    Ok(ok(if p.on { "Reminders on: 3 days before and after the due date." } else { "Automatic reminders off." }))
}

// ───────────── Payments ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PaymentIn { amount_cents: f64, paid_on: String, method: String, #[serde(default)] note: String }

/// recordInvoicePayment(): a full or part payment, never more than the balance. A zero balance marks the invoice paid.
pub async fn record_payment(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<PaymentIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    if p.amount_cents.fract() != 0.0 || p.amount_cents < 1.0 { return Err(bad("Enter the amount received")); }
    if p.amount_cents > 1e11 { return Err(bad("Invalid input")); }
    let amount = p.amount_cents as i64;
    let paid_on = iso_ok(&p.paid_on)?;
    if !fm::PAYMENT_METHODS.iter().any(|m| m.0 == p.method) { return Err(bad("Invalid input")); }
    let note = p.note.trim().to_string();
    if note.chars().count() > 200 { return Err(bad("Invalid input")); }
    if local_midnight(paid_on) > util::now() + Duration::days(1) { return Err(bad("The payment date is in the future")); }
    let inv: Option<(String, String, i32)> = sqlx::query_as(r#"select number, currency, "totalCents" from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((number, cur, total)) = inv else { return Err(bad("Unknown invoice")) };
    let mut tx = db.begin().await?;
    let (status, _, balance) = owed(&mut tx, &id).await?;
    if status != "SENT" { return Err(bad(if status == "PAID" { "This invoice is already paid" } else { "Only sent invoices take payments" })); }
    if amount > balance { return Err(bad(format!("That's more than the {} still due", money(balance, &cur, true)))); }
    let full = amount == balance;
    let pay_id = util::new_id();
    sqlx::query(r#"insert into "InvoicePayment" (id, "invoiceId", "amountCents", "paidOn", method, note, kind, "createdById") values ($1,$2,$3,$4,$5,$6,$7,$8)"#)
        .bind(&pay_id).bind(&id).bind(amount as i32).bind(local_midnight(paid_on)).bind(&p.method).bind((!note.is_empty()).then_some(&note)).bind(if full { "FULL" } else { "PART" }).bind(&me.id)
        .execute(&mut *tx).await?;
    if full {
        sqlx::query(r#"update "Invoice" set status = 'PAID', "paidAt" = $2, "paidVia" = $3, "updatedAt" = $4 where id = $1"#)
            .bind(&id).bind(local_midnight(paid_on)).bind(if p.method == "WISE" { "WISE" } else { "MANUAL" }).bind(util::now()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let left = balance - amount;
    let label = fm::method_label(&p.method);
    money_audit(db, "INVOICE_PAYMENT_RECORDED", &me, (&id, &number), Some(&format!("{} · {label} · {}{}", money(amount, &cur, true), p.paid_on, if full { " · paid in full".to_string() } else { format!(" · {} left", money(left, &cur, true)) }))).await;
    if full { money_audit(db, "INVOICE_PAID", &me, (&id, &number), Some(&format!("{} · {label}", money(total as i64, &cur, true)))).await; }
    Ok(Json(json!({
        "ok": if full { format!("{number} is paid in full.") } else { format!("{} recorded · {} still due.", money(amount, &cur, true), money(left, &cur, true)) },
        "id": pay_id,
    })))
}

/// removeInvoicePayment(): Undo for a recorded payment. A paid invoice goes back to sent.
pub async fn remove_payment(State(state): State<Shared>, me: Me, Path(pid): Path<String>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let row: Option<(String, i32, String, String, String)> = sqlx::query_as(r#"select p."invoiceId", p."amountCents", i.number, i.currency, i.status from "InvoicePayment" p join "Invoice" i on i.id = p."invoiceId" where p.id = $1"#)
        .bind(id_ok(&pid)?).fetch_optional(db).await?;
    let Some((iid, amount, number, cur, status)) = row else { return Err(bad("That payment was already removed")) };
    if status == "VOID" { return Err(bad("This invoice was voided")); }
    let mut tx = db.begin().await?;
    sqlx::query(r#"delete from "InvoicePayment" where id = $1"#).bind(&pid).execute(&mut *tx).await?;
    sqlx::query(r#"update "Invoice" set status = 'SENT', "paidAt" = null, "paidVia" = null, "updatedAt" = $2 where id = $1 and status = 'PAID'"#).bind(&iid).bind(util::now()).execute(&mut *tx).await?;
    // A Wise payment recorded here goes back to "Wise payments to check".
    sqlx::query(r#"update "WisePayment" set status = 'UNMATCHED', "paymentId" = null, "invoiceId" = null, reason = $2, "resolvedById" = null, "resolvedAt" = null where "paymentId" = $1"#)
        .bind(&pid).bind(format!("Payment removed from {number}")).execute(&mut *tx).await?;
    tx.commit().await?;
    money_audit(db, "INVOICE_PAYMENT_REMOVED", &me, (&iid, &number), Some(&money(amount as i64, &cur, true))).await;
    Ok(ok(format!("Payment removed from {number}.")))
}

/// markInvoicePaid(): a full payment of whatever is still due, by bank transfer, today.
pub async fn mark_paid(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    let inv: Option<(String, String)> = sqlx::query_as(r#"select number, currency from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((number, cur)) = inv else { return Err(bad("Unknown invoice")) };
    let mut tx = db.begin().await?;
    let (status, _, balance) = owed(&mut tx, &id).await?;
    if status != "SENT" { return Err(bad(if status == "PAID" { "Already paid" } else { "Only sent invoices can be marked as paid" })); }
    if balance > 0 {
        sqlx::query(r#"insert into "InvoicePayment" (id, "invoiceId", "amountCents", "paidOn", method, kind, "createdById") values ($1,$2,$3,$4,'BANK','FULL',$5)"#)
            .bind(util::new_id()).bind(&id).bind(balance as i32).bind(local_midnight(today())).bind(&me.id).execute(&mut *tx).await?;
    }
    sqlx::query(r#"update "Invoice" set status = 'PAID', "paidAt" = $2, "paidVia" = 'MANUAL', "updatedAt" = $2 where id = $1"#).bind(&id).bind(util::now()).execute(&mut *tx).await?;
    tx.commit().await?;
    money_audit(db, "INVOICE_PAID", &me, (&id, &number), Some(&format!("{} · manual", money(balance, &cur, true)))).await;
    Ok(ok(format!("{number} marked as paid.")))
}

/// undoInvoicePaid(): Undo for "Mark as paid" — removes that full payment.
pub async fn undo_paid(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    let number: Option<String> = sqlx::query_scalar(r#"select number from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some(number) = number else { return Err(bad("Unknown invoice")) };
    let mut tx = db.begin().await?;
    let n = sqlx::query(r#"update "Invoice" set status = 'SENT', "paidAt" = null, "paidVia" = null, "updatedAt" = $2 where id = $1 and status = 'PAID' and "paidVia" = 'MANUAL'"#)
        .bind(&id).bind(util::now()).execute(&mut *tx).await?.rows_affected();
    if n != 1 { return Err(bad("This payment can't be undone")); }
    sqlx::query(r#"delete from "InvoicePayment" where id = (select id from "InvoicePayment" where "invoiceId" = $1 and kind = 'FULL' order by "createdAt" desc limit 1)"#).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    money_audit(db, "INVOICE_UNPAID", &me, (&id, &number), None).await;
    Ok(ok(format!("{number} is unpaid again.")))
}

// ───────────── Void and credit notes ─────────────

#[derive(Deserialize)]
pub struct VoidIn { reason: String }
/// voidInvoice(): a sent, unpaid invoice is cancelled with a reason and a credit note for what was still owed. Its hours
/// and milestone are released so they can be invoiced again.
pub async fn void(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<VoidIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    let reason = p.reason.trim().to_string();
    if reason.chars().count() < 3 { return Err(bad("Say why it's voided")); }
    if reason.chars().count() > 200 { return Err(bad("Invalid input")); }
    let inv: Option<(String, String)> = sqlx::query_as(r#"select number, currency from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((number, cur)) = inv else { return Err(bad("Unknown invoice")) };
    let issue = today();
    let mut tx = db.begin().await?;
    let (status, _, balance) = owed(&mut tx, &id).await?;
    if status != "SENT" { return Err(bad(if status == "DRAFT" { "Drafts are deleted, not voided" } else { "Only sent, unpaid invoices can be voided" })); }
    let pays: i64 = sqlx::query_scalar(r#"select count(*) from "InvoicePayment" where "invoiceId" = $1"#).bind(&id).fetch_one(&mut *tx).await?;
    if pays > 0 { return Err(bad("Payments are recorded on this invoice — issue a credit note for the rest instead")); }
    sqlx::query(r#"update "Invoice" set status = 'VOID', "voidedAt" = $2, "voidReason" = $3, "remindersOn" = false, "updatedAt" = $2 where id = $1"#).bind(&id).bind(util::now()).bind(&reason).execute(&mut *tx).await?;
    sqlx::query(r#"delete from "InvoicedEntry" where "invoiceId" = $1"#).bind(&id).execute(&mut *tx).await?;
    sqlx::query(r#"update "Milestone" set "invoiceId" = null where "invoiceId" = $1"#).bind(&id).execute(&mut *tx).await?;
    let mut cn: Option<(String, String)> = None;
    if balance > 0 {
        let n = next_credit_number(&mut tx, issue.year()).await?;
        let cid = util::new_id();
        sqlx::query(r#"insert into "CreditNote" (id, number, "invoiceId", "amountCents", reason, "issueDate", "createdById") values ($1,$2,$3,$4,$5,$6,$7)"#)
            .bind(&cid).bind(&n).bind(&id).bind(balance as i32).bind(format!("Invoice voided: {reason}")).bind(local_midnight(issue)).bind(&me.id).execute(&mut *tx).await?;
        cn = Some((cid, n));
    }
    tx.commit().await?;
    money_audit(db, "INVOICE_VOIDED", &me, (&id, &number), Some(&reason)).await;
    if let Some((_, n)) = &cn { money_audit(db, "CREDIT_NOTE_ISSUED", &me, (&id, n), Some(&format!("{} against {number} (void)", money(balance, &cur, true)))).await; }
    Ok(Json(json!({
        "ok": format!("{number} voided{}. Its hours can be invoiced again.", cn.as_ref().map(|c| format!(" · credit note {} issued", c.1)).unwrap_or_default()),
        "id": cn.map(|c| c.0),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreditIn { amount_cents: f64, reason: String }
/// issueCreditNote(): a part credit (incl. VAT) against a sent invoice, up to what's still owed. A credit that clears
/// the balance settles the invoice.
pub async fn credit(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(p): Json<CreditIn>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    if p.amount_cents.fract() != 0.0 || p.amount_cents < 1.0 { return Err(bad("Enter the amount to credit")); }
    if p.amount_cents > 1e11 { return Err(bad("Invalid input")); }
    let amount = p.amount_cents as i64;
    let reason = p.reason.trim().to_string();
    if reason.chars().count() < 3 { return Err(bad("Say what the credit is for")); }
    if reason.chars().count() > 200 { return Err(bad("Invalid input")); }
    let inv: Option<(String, String)> = sqlx::query_as(r#"select number, currency from "Invoice" where id = $1"#).bind(&id).fetch_optional(db).await?;
    let Some((number, cur)) = inv else { return Err(bad("Unknown invoice")) };
    let issue = today();
    let mut tx = db.begin().await?;
    let (status, _, balance) = owed(&mut tx, &id).await?;
    if status != "SENT" { return Err(bad("Credit notes are for sent, unpaid invoices")); }
    if amount > balance { return Err(bad(format!("That's more than the {} still due", money(balance, &cur, true)))); }
    let n = next_credit_number(&mut tx, issue.year()).await?;
    let cid = util::new_id();
    sqlx::query(r#"insert into "CreditNote" (id, number, "invoiceId", "amountCents", reason, "issueDate", "createdById") values ($1,$2,$3,$4,$5,$6,$7)"#)
        .bind(&cid).bind(&n).bind(&id).bind(amount as i32).bind(&reason).bind(local_midnight(issue)).bind(&me.id).execute(&mut *tx).await?;
    let settled = amount == balance;
    if settled {
        sqlx::query(r#"update "Invoice" set status = 'PAID', "paidAt" = $2, "paidVia" = 'CREDIT', "remindersOn" = false, "updatedAt" = $2 where id = $1"#).bind(&id).bind(util::now()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    money_audit(db, "CREDIT_NOTE_ISSUED", &me, (&id, &n), Some(&format!("{} against {number} · {reason}", money(amount, &cur, true)))).await;
    Ok(Json(json!({
        "ok": format!("{n} issued{}.", if settled { format!(" · {number} is settled") } else { format!(" · {} still due", money(balance - amount, &cur, true)) }),
        "id": cid,
    })))
}

/// discardDraft(): the draft is deleted; its hours and milestone can be invoiced again.
pub async fn discard(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let id = id_ok(&id)?;
    let number: Option<String> = sqlx::query_scalar(r#"select number from "Invoice" where id = $1 and status = 'DRAFT'"#).bind(&id).fetch_optional(db).await?;
    let Some(number) = number else { return Err(bad("Only drafts can be discarded")) };
    let mut tx = db.begin().await?;
    let n = sqlx::query(r#"delete from "Invoice" where id = $1 and status = 'DRAFT'"#).bind(&id).execute(&mut *tx).await?.rows_affected();
    if n != 1 { return Err(bad("Only drafts can be discarded")); }
    sqlx::query(r#"update "Milestone" set "invoiceId" = null where "invoiceId" = $1"#).bind(&id).execute(&mut *tx).await?;
    tx.commit().await?;
    money_audit(db, "INVOICE_DISCARDED", &me, (&id, &number), None).await;
    Ok(ok(format!("{number} discarded.")))
}

/// duplicateInvoice(): a new draft with the same client, project, fields and lines, dated today. It claims no hours or
/// milestone, so nothing is marked as invoiced twice.
pub async fn duplicate(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    guard(&me)?;
    let db = &state.db;
    let src = load_invoice(db, &id_ok(&id)?).await?.ok_or_else(|| bad("Unknown invoice"))?;
    let settings = get_invoicing(db).await?;
    let issue = today();
    let lines: Vec<NewLine> = src.lines.iter().map(|l| NewLine {
        description: l.description.clone(), qty: l.qty, unit: l.unit.clone(), unit_cents: l.unit_cents as i64, vat_rate_id: l.vat_rate_id.clone(),
        vat_pct: settings.vat_rates.iter().find(|v| v.id == l.vat_rate_id).map(|v| v.pct.unwrap_or(0.0)).unwrap_or(l.vat_pct), user_id: l.user_id.clone(),
    }).collect();
    let s = &src.inv;
    let totals = totals_of(&lines, s.prices_include_vat, s.reverse_charge);
    let nid = util::new_id();
    let mut tx = db.begin().await?;
    let number = next_invoice_number(&mut tx, &settings.number_format, issue.year()).await?;
    sqlx::query(r#"insert into "Invoice" (id, number, "clientId", "boardId", status, "issueDate", "dueDate", "periodStart", "periodEnd", "periodLabel", currency, "billingContact",
        "pricesIncludeVat", "reverseCharge", "includePaymentLink", "customFields", "hiddenFields", "totalCents", "createdById", "updatedAt") values ($1,$2,$3,$4,'DRAFT',$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)"#)
        .bind(&nid).bind(&number).bind(&s.client_id).bind(&s.board_id).bind(local_midnight(issue)).bind(local_midnight(issue + Duration::days(src.client.terms as i64)))
        .bind(s.period_start).bind(s.period_end).bind(&s.period_label).bind(&s.currency).bind(&s.billing_contact).bind(s.prices_include_vat).bind(s.reverse_charge)
        .bind(s.include_payment_link).bind(&s.custom_fields).bind(&s.hidden_fields).bind(totals.total_cents as i32).bind(&me.id).bind(util::now())
        .execute(&mut *tx).await?;
    insert_lines(&mut tx, &nid, &lines).await?;
    tx.commit().await?;
    money_audit(db, "INVOICE_CREATED", &me, (&nid, &number), Some(&format!("duplicate of {} · {}", s.number, src.client.name))).await;
    Ok(Json(json!({ "ok": format!("{number} created from {}. Check the quantities — no hours were linked.", s.number), "id": nid })))
}
