//! Invoice and credit-note PDFs (src/lib/invoice-pdf.ts, api/invoices/[id]/pdf, api/credit-notes/[id]/pdf) and the
//! Xero "Sales invoices" CSV (api/invoices/export). A4, standard Helvetica. Staff only: the client portal isn't in the
//! Rust build yet.
use super::*;
use crate::contracts::{branding::read_bytes, editor::company_name, Brand};
use crate::pdf_writer::{win_ansi, Font, Info, Pdf, Rgb, W};
use axum::response::{IntoResponse, Response};

const L: f64 = 48.0;
const R: f64 = W - 48.0;
const INK: Rgb = Rgb(0.05, 0.05, 0.05);
const GREY: Rgb = Rgb(0.35, 0.35, 0.35);
const RULE: Rgb = Rgb(0.82, 0.82, 0.82);
const RED: Rgb = Rgb(0.7, 0.2, 0.2);

/// Like the Next safe(): WinAnsi only, but ™ – — • … are kept (Helvetica has them).
fn safe(s: &str) -> String {
    s.chars().map(|c| if "™–—•…".contains(c) { c.to_string() } else { win_ansi(&c.to_string()) }).collect()
}

struct Doc { p: Pdf, page: usize, y: f64 }
impl Doc {
    fn new() -> Doc { let mut p = Pdf::new(false); let page = p.add_page(false); Doc { p, page, y: 800.0 } }
    fn at(&mut self, page: usize, s: &str, x: f64, y: f64, size: f64, f: Font, c: Rgb, right: bool) {
        let s = safe(s);
        let x = if right { x - self.p.width(f, &s, size) } else { x };
        self.p.text(page, &s, x, y, size, f, c);
    }
    fn t(&mut self, s: &str, x: f64, size: f64, f: Font, c: Rgb, right: bool) { let (pg, y) = (self.page, self.y); self.at(pg, s, x, y, size, f, c, right); }
    fn wrap(&mut self, s: &str, width: f64, size: f64) -> Vec<String> {
        let mut out = vec![];
        let mut cur = String::new();
        for w in safe(s).split_whitespace() {
            let t = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
            if self.p.width(Font::Helv, &t, size) > width && !cur.is_empty() { out.push(std::mem::replace(&mut cur, w.to_string())); } else { cur = t; }
        }
        if !cur.is_empty() { out.push(cur); }
        out
    }
    fn ensure(&mut self, h: f64) { if self.y - h < 80.0 { self.page = self.p.add_page(false); self.y = 800.0; } }
    fn tot(&mut self, k: &str, v: &str, b: bool) {
        let f = if b { Font::HelvB } else { Font::Helv };
        self.t(k, 380.0, 10.0, f, if b { INK } else { GREY }, false);
        self.t(v, R, if b { 12.0 } else { 10.0 }, f, INK, true);
        self.y -= if b { 20.0 } else { 15.0 };
    }
    /// The client's trading name with its logo; Omnexiar clients get the company name.
    fn header(&mut self, brand: &Brand, company: &str, title: &str, number: &str, vat: &str) {
        let logo = brand.logo_key.as_deref().and_then(read_bytes).and_then(|b| self.p.embed_png(&b, None).ok());
        match logo {
            Some(img) => { let s = (22.0 / img.height).min(170.0 / img.width); let (pg, y) = (self.page, self.y); self.p.image(pg, &img, L, y - 6.0, img.width * s, img.height * s); }
            None => { let n = if brand.id.is_some() { brand.name.clone() } else { company.to_string() }; self.t(&n, L, 14.0, Font::HelvB, INK, false); }
        }
        self.t(title, R, 18.0, Font::HelvB, INK, true);
        self.y -= 18.0;
        if !vat.is_empty() { self.t(&format!("VAT {vat}"), L, 9.0, Font::Helv, GREY, false); }
        self.t(number, R, 11.0, Font::Helv, INK, true);
        self.y -= 30.0;
    }
    fn parties(&mut self, heading: &str, left: &[String], right: &[(String, String)]) {
        self.t(heading, L, 8.0, Font::HelvB, GREY, false);
        self.t("Details", 330.0, 8.0, Font::HelvB, GREY, false);
        self.y -= 14.0;
        for i in 0..left.len().max(right.len()) {
            if let Some(l) = left.get(i) { self.t(l, L, 10.0, if i == 0 { Font::HelvB } else { Font::Helv }, INK, false); }
            if let Some((k, v)) = right.get(i) { self.t(k, 330.0, 9.0, Font::Helv, GREY, false); self.t(v, R, 9.0, Font::Helv, INK, true); }
            self.y -= 14.0;
        }
        self.y -= 16.0;
    }
    fn footer(&mut self, page: usize, brand: &Brand) {
        // The legal footer follows the client's trading name; none = ROMBI PIXEL LTD's details.
        let footer = if brand.id.is_some() && !brand.legal_footer.is_empty() { brand.legal_footer.clone() } else { crate::contracts::omnexiar_brand().legal_footer };
        for (i, l) in self.wrap(&footer, R - L - 150.0, 7.0).into_iter().take(2).enumerate() { self.at(page, &l, L, 40.0 - i as f64 * 9.0, 7.0, Font::Helv, GREY, false); }
    }
    fn bytes(self, title: String, author: String) -> Result<Vec<u8>, ApiError> {
        let (mut doc, _) = self.p.finish(Info { title, author, subject: String::new(), created: util::now() });
        let mut out = vec![];
        doc.save_to(&mut out).map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("PDF failed: {e}")))?;
        Ok(out)
    }
}

fn bill_to(inv: &Full) -> Vec<String> {
    let c = &inv.client;
    [Some(c.name.clone()), inv.inv.billing_contact.clone().or(c.billing_contact.clone()), c.billing_email.clone(), c.vat_number.as_ref().map(|v| format!("VAT {v}"))]
        .into_iter().flatten().filter(|s| !s.is_empty()).collect()
}

/// invoicePdf(): `status` lets the "I'll send it myself" download drop the draft watermark.
pub(crate) async fn invoice_pdf(db: &sqlx::PgPool, inv: &Full, status: &str) -> Result<Vec<u8>, ApiError> {
    let (company, settings, wise) = (company_name(db).await?, get_invoicing(db).await?, get_wise(db).await?);
    let brand = brand_by_id(db, inv.client.trading_name_id.as_deref()).await?;
    let i = &inv.inv;
    let cur = i.currency.as_str();
    let m = |c: i64| money(c, cur, true);
    let mut d = Doc::new();
    d.header(&brand, &company, "Invoice", &i.number, &settings.company_vat);

    let fields = json_map(&i.custom_fields);
    let hidden: HashSet<String> = json_list(&i.hidden_fields).into_iter().collect();
    let val = |k: &str| fields.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_string);
    let mut right = vec![("Invoice date".to_string(), fm::d_mmm_y(ld(i.issue_date))), ("Due date".into(), fm::d_mmm_y(ld(i.due_date)))];
    if let Some(p) = &inv.project { right.push(("Project".into(), p.clone())); }
    for f in settings.custom_fields.iter().filter(|f| f.on_pdf) { if let Some(v) = val(&f.id) { right.push((f.name.clone(), v)); } }
    for (k, _) in fields.iter().filter(|(k, _)| k.starts_with("x:") && !hidden.contains(*k)) { if let Some(v) = val(k) { right.push((k[2..].to_string(), v)); } }
    d.parties("Bill to", &bill_to(inv), &right);

    // Lines
    let head = |d: &mut Doc| {
        let (pg, y) = (d.page, d.y);
        d.p.rect(pg, L - 6.0, y - 6.0, R - L + 12.0, 20.0, Rgb(0.94, 0.94, 0.94));
        d.t("Description", L, 8.0, Font::HelvB, INK, false);
        d.t("Qty", 340.0, 8.0, Font::HelvB, INK, true);
        d.t("Unit price", 440.0, 8.0, Font::HelvB, INK, true);
        d.t("VAT", 470.0, 8.0, Font::HelvB, INK, false);
        d.t("Amount", R, 8.0, Font::HelvB, INK, true);
        d.y -= 22.0;
    };
    head(&mut d);
    for l in &inv.lines {
        let desc = d.wrap(&l.description, 270.0, 10.0);
        d.ensure(desc.len() as f64 * 13.0 + 8.0);
        for (k, s) in desc.iter().enumerate() { let (pg, y) = (d.page, d.y - k as f64 * 13.0); d.at(pg, s, L, y, 10.0, Font::Helv, INK, false); }
        d.t(&format!("{}{}", fm::qty_text(l.qty), if l.unit == "h" { " h" } else { "" }), 340.0, 10.0, Font::Helv, INK, true);
        d.t(&m(l.unit_cents as i64), 440.0, 10.0, Font::Helv, INK, true);
        d.t(&if i.reverse_charge { "RC".into() } else { fm::fmt_pct(l.vat_pct) }, 470.0, 10.0, Font::Helv, INK, false);
        d.t(&m(fm::js_round(l.qty * l.unit_cents as f64)), R, 10.0, Font::Helv, INK, true);
        d.y -= desc.len() as f64 * 13.0 + 6.0;
        let (pg, y) = (d.page, d.y + 2.0);
        d.p.line(pg, L, y, R, y, 0.5, RULE);
        d.y -= 8.0;
    }

    // Totals
    d.ensure(110.0);
    d.y -= 6.0;
    let t = &inv.totals;
    let (paid, credited, balance) = inv.balance;
    d.tot("Subtotal", &m(t.subtotal_cents), false);
    if i.reverse_charge { d.tot("VAT (reverse charge)", &m(0), false); } else {
        for b in &t.breakdown { d.tot(&format!("VAT {} on {}", fm::fmt_pct(b.pct), m(b.net_cents)), &m(b.vat_cents), false); }
    }
    let partly = status != "PAID" && (paid > 0 || credited > 0);
    d.tot(if status == "PAID" { "Total paid" } else if partly { "Invoice total" } else { "Total due" }, &m(t.total_cents), !partly);
    if partly {
        if paid != 0 { d.tot("Paid so far", &format!("-{}", m(paid)), false); }
        if credited != 0 { d.tot("Credited", &format!("-{}", m(credited)), false); }
        d.tot("Balance due", &m(balance), true);
    }
    d.y -= 10.0;
    if i.reverse_charge {
        d.ensure(30.0);
        for s in d.wrap("Reverse charge: customer to account for VAT to the relevant tax authority (Article 196, Council Directive 2006/112/EC).", R - L, 9.0) {
            d.t(&s, L, 9.0, Font::Helv, INK, false);
            d.y -= 12.0;
        }
        d.y -= 6.0;
    }

    // Payment details
    d.ensure(90.0);
    d.t("Pay by bank transfer", L, 8.0, Font::HelvB, GREY, false);
    d.y -= 14.0;
    let a = &wise.accounts;
    let mut bank: Vec<(&str, String)> = match cur {
        "EUR" => vec![("Account name", wise.account_name.clone()), ("IBAN", a.eur.iban.clone()), ("BIC", a.eur.bic.clone())],
        "USD" => vec![("Account name", wise.account_name.clone()), ("Routing", a.usd.routing.clone()), ("Account", a.usd.account.clone())],
        _ => vec![("Account name", wise.account_name.clone()), ("Sort code", a.gbp.sort_code.clone()), ("Account", a.gbp.account.clone())],
    };
    bank.push(("Reference", i.number.clone()));
    for (k, v) in bank { d.t(k, L, 9.0, Font::Helv, GREY, false); d.t(&v, L + 90.0, 9.0, Font::Helv, INK, false); d.y -= 13.0; }
    let link = (status != "PAID" && status != "VOID").then(|| wise.pay_link(if status == "DRAFT" { t.total_cents } else { balance }, cur, &i.number)).flatten();
    if let Some(link) = link {
        d.y -= 4.0;
        d.ensure(30.0);
        d.t("Or pay online with Wise", L, 8.0, Font::HelvB, GREY, false);
        d.y -= 13.0;
        d.t(&link, L, 9.0, Font::Helv, INK, false);
        d.y -= 13.0;
    }
    d.y -= 6.0;
    d.t(&format!("Payment terms {} days. Late payments: {}.", inv.client.terms, settings.late_fee), L, 9.0, Font::Helv, GREY, false);

    for pg in 0..d.p.page_count() {
        d.footer(pg, &brand);
        if status == "DRAFT" { d.at(pg, "DRAFT — not a valid tax invoice", R, 40.0, 8.0, Font::Helv, RED, true); }
        if status == "VOID" { d.at(pg, "VOID — see credit note", R, 40.0, 8.0, Font::Helv, RED, true); }
    }
    d.bytes(format!("{} — {}", i.number, inv.client.name), company)
}

/// creditNotePdf(): same brand, header and legal footer as the invoice it credits.
async fn credit_pdf(db: &sqlx::PgPool, cn: &(String, String, i32, String, NaiveDateTime), inv: &Full) -> Result<Vec<u8>, ApiError> {
    let (company, settings) = (company_name(db).await?, get_invoicing(db).await?);
    let brand = brand_by_id(db, inv.client.trading_name_id.as_deref()).await?;
    let i = &inv.inv;
    let m = |c: i64| money(c, &i.currency, true);
    let amount = cn.2 as i64;
    let mut d = Doc::new();
    d.header(&brand, &company, "Credit note", &cn.1, &settings.company_vat);
    let mut right = vec![("Credit note date".to_string(), fm::d_mmm_y(ld(cn.4))), ("Against invoice".into(), i.number.clone()), ("Invoice date".into(), fm::d_mmm_y(ld(i.issue_date)))];
    if let Some(p) = &inv.project { right.push(("Project".into(), p.clone())); }
    d.parties("Credit to", &bill_to(inv), &right);
    let (pg, y) = (d.page, d.y);
    d.p.rect(pg, L - 6.0, y - 6.0, R - L + 12.0, 20.0, Rgb(0.94, 0.94, 0.94));
    d.t("Description", L, 8.0, Font::HelvB, INK, false);
    d.t("Amount", R, 8.0, Font::HelvB, INK, true);
    d.y -= 22.0;
    let desc = d.wrap(&format!("Credit against {}: {}", i.number, cn.3), 380.0, 10.0);
    for (k, s) in desc.iter().enumerate() { let (pg, y) = (d.page, d.y - k as f64 * 13.0); d.at(pg, s, L, y, 10.0, Font::Helv, INK, false); }
    d.t(&format!("-{}", m(amount)), R, 10.0, Font::Helv, INK, true);
    d.y -= desc.len() as f64 * 13.0 + 20.0;
    // VAT share of the credit, pro rata to the invoice's VAT (amounts include VAT).
    let t = &inv.totals;
    let vat = if t.total_cents != 0 { fm::js_round(amount as f64 * t.vat_cents as f64 / t.total_cents as f64) } else { 0 };
    d.tot("Net", &format!("-{}", m(amount - vat)), false);
    d.tot(if i.reverse_charge { "VAT (reverse charge)" } else { "VAT" }, &format!("-{}", m(vat)), false);
    d.tot("Total credited", &format!("-{}", m(amount)), true);
    d.y -= 10.0;
    for s in d.wrap(&format!("This credit note reduces the amount owed on {}. Nothing further is due for the credited amount.", i.number), R - L, 9.0) {
        d.t(&s, L, 9.0, Font::Helv, GREY, false);
        d.y -= 12.0;
    }
    d.footer(0, &brand);
    d.bytes(format!("{} — {}", cn.1, inv.client.name), company)
}

fn file(bytes: Vec<u8>, ctype: &str, name: &str, download: bool) -> Response {
    let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
    (
        [
            (axum::http::header::CONTENT_TYPE, ctype.to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("{}; filename=\"{name}\"", if download { "attachment" } else { "inline" })),
            (axum::http::header::CACHE_CONTROL, "private, no-store".to_string()),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    ).into_response()
}
fn rl(key: String, n: usize) -> Result<(), ApiError> {
    util::hit(&key, n, 60).map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "Too many requests".into()))
}
fn flag(q: &HashMap<String, String>, k: &str) -> bool { q.get(k).map(String::as_str) == Some("1") }

/// GET /api/invoices/{id}/pdf: inline so "Preview PDF" opens in a tab; `?download=1` saves it. `?final=1` (a draft):
/// the PDF the client will get, without the draft watermark.
pub async fn invoice(State(state): State<Shared>, me: Me, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    pay_only(&me)?;
    if !invoicing_on(&state.db).await? { return Err(ApiError::not_found("Not found")); }
    let id: String = id.chars().take(64).collect();
    rl(format!("invoice-pdf:{}:{id}", me.id), 30)?;
    let inv = load_invoice(&state.db, &id).await?.ok_or_else(|| ApiError::not_found("Not found"))?;
    let status = if inv.inv.status == "DRAFT" && flag(&q, "final") { "SENT".to_string() } else { inv.inv.status.clone() };
    let bytes = invoice_pdf(&state.db, &inv, &status).await?;
    Ok(file(bytes, "application/pdf", &format!("{}.pdf", inv.inv.number), flag(&q, "download")))
}

/// GET /api/credit-notes/{id}/pdf
pub async fn credit_note(State(state): State<Shared>, me: Me, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    pay_only(&me)?;
    if !invoicing_on(&state.db).await? { return Err(ApiError::not_found("Not found")); }
    rl(format!("credit-pdf:{}", me.id), 30)?;
    let id: String = id.chars().take(64).collect();
    let cn: Option<(String, String, i32, String, NaiveDateTime, String)> = sqlx::query_as(r#"select id, number, "amountCents", reason, "issueDate", "invoiceId" from "CreditNote" where id = $1"#)
        .bind(&id).fetch_optional(&state.db).await?;
    let Some(cn) = cn else { return Err(ApiError::not_found("Not found")) };
    let inv = load_invoice(&state.db, &cn.5).await?.ok_or_else(|| ApiError::not_found("Not found"))?;
    let bytes = credit_pdf(&state.db, &(cn.0, cn.1.clone(), cn.2, cn.3, cn.4), &inv).await?;
    Ok(file(bytes, "application/pdf", &format!("{}.pdf", cn.1), flag(&q, "download")))
}

/// Spreadsheet-safe CSV cell: a leading = + - @ tab or CR is neutralised with an apostrophe.
fn csv(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", safe.replace('"', "\"\""))
}
fn xero_tax(pct: f64, rc: bool) -> &'static str {
    if rc { "Reverse Charge Expenses (20%)" } else if pct == 20.0 { "20% (VAT on Income)" } else if pct == 5.0 { "5% (VAT on Income)" } else if pct == 0.0 { "Zero Rated Income" } else { "No VAT" }
}
fn dmy(t: NaiveDateTime) -> String { ld(t).format("%d/%m/%Y").to_string() }

/// GET /api/invoices/export: sent and paid invoices as a Xero "Sales invoices" import CSV, one row per line. Drafts
/// are never exported. `?id=` exports one invoice.
pub async fn export(State(state): State<Shared>, me: Me, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiError> {
    pay_only(&me)?;
    let db = &state.db;
    if !invoicing_on(db).await? { return Err(ApiError::not_found("Not found")); }
    rl(format!("invoice-export:{}", me.id), 10)?;
    let only: Option<String> = q.get("id").map(|s| s.chars().take(64).collect()).filter(|s: &String| !s.is_empty());
    type Row = (String, String, NaiveDateTime, NaiveDateTime, Option<String>, String, bool, String, Option<String>);
    let invs: Vec<Row> = sqlx::query_as(r#"select i.id, i.number, i."issueDate", i."dueDate", i."periodLabel", i.currency, i."reverseCharge", c.name, c."billingEmail"
        from "Invoice" i join "Client" c on c.id = i."clientId" where i.status in ('SENT', 'PAID') and ($1::text is null or i.id = $1) order by i.number"#)
        .bind(&only).fetch_all(db).await?;
    let ids: Vec<String> = invs.iter().map(|r| r.0.clone()).collect();
    let lines: Vec<(String, String, f64, i32, f64)> = sqlx::query_as(r#"select "invoiceId", description, qty, "unitCents", "vatPct" from "InvoiceLine" where "invoiceId" = any($1) order by position"#)
        .bind(&ids).fetch_all(db).await?;
    let header = ["*ContactName", "EmailAddress", "*InvoiceNumber", "*InvoiceDate", "*DueDate", "Reference", "*Description", "*Quantity", "*UnitAmount", "*AccountCode", "*TaxType", "Currency"];
    let mut out = vec![header.iter().map(|h| csv(h)).collect::<Vec<_>>().join(",")];
    for i in &invs {
        for l in lines.iter().filter(|l| l.0 == i.0) {
            let cells = [
                i.7.clone(), i.8.clone().unwrap_or_default(), i.1.clone(), dmy(i.2), dmy(i.3), i.4.clone().unwrap_or_default(),
                l.1.clone(), format!("{}", l.2), format!("{:.2}", l.3 as f64 / 100.0), "200".into(), xero_tax(l.4, i.6).into(), i.5.clone(),
            ];
            out.push(cells.iter().map(|c| csv(c)).collect::<Vec<_>>().join(","));
        }
    }
    crate::shared::audit(db, "INVOICES_EXPORTED", "MONEY", Some((&me.id, &me.name)), Some(("", "Xero CSV")), Some(&format!("{} invoices", invs.len()))).await;
    let name = match (&only, invs.first()) { (Some(_), Some(i)) => format!("{}-xero.csv", i.1), _ => format!("invoices-xero-{}.csv", fm::iso(today())) };
    Ok(file(out.join("\r\n").into_bytes(), "text/csv; charset=utf-8", &name, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xero_cells() {
        assert_eq!(csv("=SUM(A1)"), "\"'=SUM(A1)\"");
        assert_eq!(csv("Say \"hi\""), "\"Say \"\"hi\"\"\"");
        assert_eq!(xero_tax(20.0, false), "20% (VAT on Income)");
        assert_eq!(xero_tax(20.0, true), "Reverse Charge Expenses (20%)");
        assert_eq!(xero_tax(12.5, false), "No VAT");
    }
}
