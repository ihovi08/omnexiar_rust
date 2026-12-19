//! Finance helpers shared by the server and the web app (src/lib/finance-shared.ts, components/finance/format.ts):
//! settings shapes, VAT maths, money and date formats, invoice balances and the "Before you send" checks.
//! No database and no browser: the web app includes this file with #[path].
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ───────────── Invoicing settings (Settings → Invoicing & VAT) ─────────────

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VatRate {
    pub id: String,
    pub name: String,
    /// None = exempt
    pub pct: Option<f64>,
    #[serde(default, rename = "appliesTo")] pub applies_to: String,
    #[serde(default)] pub desc: String,
    #[serde(default, rename = "isDefault")] pub is_default: bool,
    #[serde(default = "yes")] pub on: bool,
}
fn yes() -> bool { true }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CustomField {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")] pub kind: String,
    #[serde(default)] pub options: Vec<String>,
    /// "all" or a list of client ids
    #[serde(default = "all_clients")] pub clients: Value,
    #[serde(default)] pub required: bool,
    #[serde(default = "yes", rename = "onPdf")] pub on_pdf: bool,
    #[serde(default, rename = "clientCanFill")] pub client_can_fill: bool,
}
fn all_clients() -> Value { json!("all") }
impl CustomField {
    fn for_client(&self, id: &str) -> bool {
        self.clients.as_str() == Some("all") || self.clients.as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(id)))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Invoicing {
    #[serde(rename = "vatRates")] pub vat_rates: Vec<VatRate>,
    #[serde(rename = "customFields")] pub custom_fields: Vec<CustomField>,
    #[serde(rename = "numberFormat")] pub number_format: String,
    #[serde(rename = "paymentTermsDays")] pub payment_terms_days: i64,
    #[serde(default, rename = "companyVat")] pub company_vat: String,
    #[serde(default)] pub footer: String,
    #[serde(default = "statutory", rename = "lateFee")] pub late_fee: String,
}
fn statutory() -> String { "8% p.a. (UK statutory)".into() }

pub const DEFAULT_INVOICING: &str = r#"{"vatRates":[
{"id":"std","name":"Standard (UK)","pct":20,"appliesTo":"UK clients","desc":"UK default","isDefault":true,"on":true},
{"id":"reduced","name":"Reduced (UK)","pct":5,"appliesTo":"Selected goods","desc":"e.g. energy, child seats","isDefault":false,"on":true},
{"id":"zero","name":"Zero-rated","pct":0,"appliesTo":"Exports, international travel","desc":"International travel, exports","isDefault":false,"on":true},
{"id":"exempt","name":"Exempt","pct":null,"appliesTo":"Finance, insurance","desc":"Insurance, finance, some training","isDefault":false,"on":true},
{"id":"reverse","name":"Reverse charge (EU B2B)","pct":0,"appliesTo":"EU VAT-registered clients","desc":"EU B2B · client accounts for VAT","isDefault":false,"on":true},
{"id":"uae","name":"UAE VAT","pct":5,"appliesTo":"Clients in the UAE","desc":"UAE clients","isDefault":false,"on":false},
{"id":"pl","name":"Poland VAT","pct":23,"appliesTo":"Polish consumers","desc":"Polish consumers","isDefault":false,"on":false}],
"customFields":[
{"id":"po","name":"PO number","type":"text","options":[],"clients":"all","required":false,"onPdf":true,"clientCanFill":false},
{"id":"costcentre","name":"Cost centre","type":"dropdown","options":["MKT-EU-04","MKT-UK-01","OPS-01","FIN-02","ENG-07","RISK-03"],"clients":"all","required":false,"onPdf":true,"clientCanFill":false},
{"id":"projectcode","name":"Project code","type":"text","options":[],"clients":"all","required":false,"onPdf":true,"clientCanFill":false},
{"id":"approver","name":"Approved by (client side)","type":"person","options":[],"clients":"all","required":false,"onPdf":false,"clientCanFill":true},
{"id":"period","name":"Service period","type":"daterange","options":[],"clients":"all","required":false,"onPdf":true,"clientCanFill":false}],
"numberFormat":"INV-{YYYY}-{###}","paymentTermsDays":14,"companyVat":"GB 412 7781 22",
"footer":"ROMBI PIXEL LTD · Co. No. 15947340 · Suite A, 82 James Carter Road, Bury St. Edmunds, IP28 7DE","lateFee":"8% p.a. (UK statutory)"}"#;

impl Invoicing {
    /// The stored setting, or the defaults when it's missing or doesn't parse (getInvoicing()).
    pub fn parse(raw: Option<&str>) -> Invoicing {
        raw.and_then(|s| serde_json::from_str::<Invoicing>(s).ok())
            .filter(|i| !i.vat_rates.is_empty() && i.number_format.contains("{#"))
            .unwrap_or_else(|| serde_json::from_str(DEFAULT_INVOICING).expect("default invoicing settings"))
    }
    /// The default VAT rate that's switched on, else the first.
    pub fn std_rate(&self) -> &VatRate { self.vat_rates.iter().find(|r| r.is_default && r.on).unwrap_or(&self.vat_rates[0]) }
    /// Reverse-charge clients get the "reverse" rate.
    pub fn rate_for(&self, reverse_charge: bool) -> &VatRate {
        if reverse_charge { self.vat_rates.iter().find(|r| r.id == "reverse").unwrap_or(self.std_rate()) } else { self.std_rate() }
    }
    /// Custom fields an invoice for this client must fill before it can be sent.
    pub fn required_for(&self, client_id: &str, client_required: &[String]) -> Vec<&CustomField> {
        self.custom_fields.iter().filter(|f| client_required.contains(&f.id) || (f.required && f.for_client(client_id))).collect()
    }
    /// Fields that appear on an invoice for this client.
    pub fn fields_for(&self, client_id: &str, client_required: &[String]) -> Vec<&CustomField> {
        self.custom_fields.iter().filter(|f| f.for_client(client_id) || client_required.contains(&f.id)).collect()
    }
}

// ───────────── Wise settings (Settings → Wise payments) ─────────────

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct WiseAccount {
    #[serde(default)] pub on: bool,
    #[serde(default, rename = "sortCode")] pub sort_code: String,
    #[serde(default)] pub account: String,
    #[serde(default)] pub iban: String,
    #[serde(default)] pub bic: String,
    #[serde(default)] pub routing: String,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WiseAccounts { #[serde(rename = "GBP")] pub gbp: WiseAccount, #[serde(rename = "EUR")] pub eur: WiseAccount, #[serde(rename = "USD")] pub usd: WiseAccount }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Wise {
    pub accounts: WiseAccounts,
    #[serde(rename = "accountName")] pub account_name: String,
    #[serde(default, rename = "quickPay")] pub quick_pay: String,
    #[serde(default, rename = "paymentLink")] pub payment_link: bool,
}
pub const DEFAULT_WISE: &str = r#"{"accounts":{"GBP":{"on":true,"sortCode":"23-14-70","account":"73912208"},"EUR":{"on":true,"iban":"BE71 9671 2204 7713","bic":"TRWIBEB1"},"USD":{"on":true,"routing":"026073150","account":"8310299921"}},"accountName":"ROMBI PIXEL LTD.","quickPay":"","paymentLink":true}"#;
impl Wise {
    pub fn parse(raw: Option<&str>) -> Wise {
        raw.and_then(|s| serde_json::from_str::<Wise>(s).ok()).unwrap_or_else(|| serde_json::from_str(DEFAULT_WISE).expect("default wise settings"))
    }
    fn quick_pay_ok(&self) -> bool {
        let Some(rest) = self.quick_pay.strip_prefix("https://wise.com/pay/business/") else { return false };
        let name = rest.strip_suffix('/').unwrap_or(rest);
        (2..=60).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }
    /// A Quick Pay link is set and payment links are on.
    pub fn links(&self) -> bool { self.payment_link && self.quick_pay_ok() }
    /// wisePayLink(): the Quick Pay link pre-filled with the amount, currency and invoice number.
    pub fn pay_link(&self, total_cents: i64, currency: &str, reference: &str) -> Option<String> {
        if !self.links() { return None; }
        let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        Some(format!("{}?amount={:.2}&currency={}&description={}", self.quick_pay.trim_end_matches('/'), total_cents as f64 / 100.0, enc(currency), enc(reference)))
    }
}
/// "•••• 2208"
pub fn last4(s: &str) -> String {
    let c: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    format!("•••• {}", c[c.len().saturating_sub(4)..].iter().collect::<String>())
}

// ───────────── Money ─────────────

/// Math.round(): halves go up.
pub fn js_round(x: f64) -> i64 { (x + 0.5).floor() as i64 }

fn group3(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}
/// Intl en-GB currency: "£1,234", "€1,234.50", "US$95", "PLN 1,234".
pub fn money(cents: i64, currency: &str, decimals: bool) -> String {
    let a = cents.abs();
    let n = if decimals { format!("{}.{:02}", group3(a / 100), a % 100) } else { group3(js_round(a as f64 / 100.0)) };
    let body = match currency { "GBP" => format!("£{n}"), "EUR" => format!("€{n}"), "USD" => format!("US${n}"), c => format!("{c}\u{a0}{n}") };
    if cents < 0 && (decimals || js_round(a as f64 / 100.0) != 0) { format!("-{body}") } else { body }
}
pub fn currency_symbol(c: &str) -> String {
    match c { "GBP" => "£", "EUR" => "€", "USD" => "$", "PLN" => "zł", "AED" => "د.إ", "SEK" => "kr", "CZK" => "Kč", o => o }.to_string()
}
/// "20%", "5.5%"
pub fn fmt_pct(n: f64) -> String { if n.fract() == 0.0 { format!("{}%", n as i64) } else { format!("{n:.1}%") } }
/// "62", "12.50"
pub fn qty_text(q: f64) -> String { if q.fract() == 0.0 { format!("{}", q as i64) } else { format!("{q:.2}") } }

/// Short label for the VAT picker ("20% Standard", "Exempt").
pub fn vat_short(r: &VatRate) -> String {
    match r.pct {
        None => "Exempt".into(),
        Some(p) => {
            let mut name = String::new();
            let mut depth = 0;
            for c in r.name.chars() { match c { '(' => depth += 1, ')' => depth -= 1, _ if depth == 0 => name.push(c), _ => {} } }
            format!("{} {}", fmt_pct(p), name.split_whitespace().collect::<Vec<_>>().join(" "))
        }
    }
}

/// Parse a money amount typed by a person ("1,234.50", "£95") into cents (lib/money-input.ts).
pub fn money_cents(raw: &str) -> Option<i64> {
    let s: String = raw.trim().chars().filter(|c| !matches!(c, ',' | ' ' | '£' | '€' | '$')).collect();
    if s.is_empty() { return None; }
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    if int.is_empty() && frac.is_empty() { return None; }
    if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > 2 || int.len() > 10 { return None; }
    let i: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    let f: i64 = format!("{frac:0<2}").parse().ok()?;
    Some(i * 100 + f)
}
pub fn money_problem(raw: &str) -> Option<&'static str> {
    if raw.trim().is_empty() || money_cents(raw).is_some() { None } else { Some("Enter an amount like 1,250.00") }
}

// ───────────── VAT maths ─────────────

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct VatGroup { pub pct: f64, #[serde(rename = "netCents")] pub net_cents: i64, #[serde(rename = "vatCents")] pub vat_cents: i64 }
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Totals {
    #[serde(rename = "subtotalCents")] pub subtotal_cents: i64,
    #[serde(rename = "vatCents")] pub vat_cents: i64,
    #[serde(rename = "totalCents")] pub total_cents: i64,
    pub breakdown: Vec<VatGroup>,
}
/// One invoice line for the maths: (qty, unit price in cents, VAT %).
pub type LineIn = (f64, i64, f64);
/// computeTotals(): line amount = qty × unit price (rounded to the penny). When prices include VAT the net is backed
/// out per VAT group; reverse charge zero-rates every line.
pub fn compute_totals(lines: &[LineIn], prices_include_vat: bool, reverse_charge: bool) -> Totals {
    let mut groups: Vec<(f64, i64)> = vec![];
    for &(qty, unit, pct) in lines {
        let amt = js_round(qty * unit as f64);
        let pct = if reverse_charge { 0.0 } else { pct };
        match groups.iter_mut().find(|g| g.0 == pct) { Some(g) => g.1 += amt, None => groups.push((pct, amt)) }
    }
    groups.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let breakdown: Vec<VatGroup> = groups.into_iter().map(|(pct, amt)| {
        let net = if prices_include_vat { js_round(amt as f64 / (1.0 + pct / 100.0)) } else { amt };
        let vat = if prices_include_vat { amt - net } else { js_round(amt as f64 * pct / 100.0) };
        VatGroup { pct, net_cents: net, vat_cents: vat }
    }).collect();
    let subtotal: i64 = breakdown.iter().map(|b| b.net_cents).sum();
    let vat: i64 = breakdown.iter().map(|b| b.vat_cents).sum();
    Totals { subtotal_cents: subtotal, vat_cents: vat, total_cents: subtotal + vat, breakdown }
}

/// invoiceBalance(): what's been paid and what's still owed. A PAID invoice with no payment rows counts as paid in full.
pub fn invoice_balance(status: &str, total_cents: i64, payments: &[i64], credits: &[i64]) -> (i64, i64, i64) {
    let paid: i64 = payments.iter().sum();
    let credited: i64 = credits.iter().sum();
    let paid_cents = if status == "PAID" && paid == 0 && credited == 0 { total_cents } else { paid };
    let balance = if status == "VOID" || status == "PAID" { 0 } else { (total_cents - paid_cents - credited).max(0) };
    (paid_cents, credited, balance)
}

/// The annual percentage in the "Late fee" setting ("8% p.a. (UK statutory)" → 8).
pub fn late_fee_pct(s: &str) -> f64 {
    let b = s.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c != b'%' { continue; }
        let mut j = i;
        while j > 0 && b[j - 1] == b' ' { j -= 1; }
        let end = j;
        while j > 0 && (b[j - 1].is_ascii_digit() || b[j - 1] == b'.') { j -= 1; }
        if j < end { if let Ok(v) = s[j..end].parse::<f64>() { return v; } }
    }
    8.0
}

pub const STATUSES: [&str; 5] = ["DRAFT", "SENT", "OVERDUE", "PAID", "VOID"];
/// STATUS_TAG: tag class and label.
pub fn status_tag(s: &str) -> (&'static str, &'static str) {
    match s { "SENT" => ("tag-progress", "Sent"), "OVERDUE" => ("tag-delayed", "Overdue"), "PAID" => ("tag-done", "Paid"), "VOID" => ("tag-new", "Void"), _ => ("tag-new", "Draft") }
}

pub const PAYMENT_METHODS: [(&str, &str); 4] = [("BANK", "Bank transfer"), ("WISE", "Wise"), ("CARD", "Card"), ("OTHER", "Other")];
pub fn method_label(m: &str) -> String { PAYMENT_METHODS.iter().find(|x| x.0 == m).map(|x| x.1.to_string()).unwrap_or_else(|| m.to_string()) }

/// "Elena Ruiz <finance@client-a.com>" or "finance@client-a.com" → the address.
pub fn email_of(to: &str) -> Option<String> {
    if let (Some(a), Some(b)) = (to.find('<'), to.rfind('>')) {
        let inner = to[a + 1..b].trim();
        if a < b && inner.contains('@') && !inner.contains(char::is_whitespace) { return Some(inner.to_string()); }
    }
    to.split(|c: char| c.is_whitespace() || "<>,;".contains(c)).find(|w| {
        let Some((u, d)) = w.split_once('@') else { return false };
        !u.is_empty() && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')
    }).map(|s| s.to_string())
}

// ───────────── Dates (date-fns formats used on finance screens) ─────────────

const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTH: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub fn iso(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }
pub fn parse_iso(s: &str) -> Option<NaiveDate> { NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok() }
/// "4 Dec"
pub fn d_mmm(d: NaiveDate) -> String { format!("{} {}", d.day(), MON[d.month0() as usize]) }
/// "4 Dec 2026"
pub fn d_mmm_y(d: NaiveDate) -> String { format!("{} {} {}", d.day(), MON[d.month0() as usize], d.year()) }
/// "December"
pub fn month_name(d: NaiveDate) -> &'static str { MONTH[d.month0() as usize] }
/// "4 December 2026"
pub fn d_month_y(d: NaiveDate) -> String { format!("{} {} {}", d.day(), MONTH[d.month0() as usize], d.year()) }
/// "9 – 22 Nov" in one month, else "26 Oct – 8 Nov" (format.ts periodText without the label).
pub fn range_text(a: NaiveDate, b: NaiveDate) -> String {
    if a.month() == b.month() && a.year() == b.year() { format!("{} – {}", a.day(), d_mmm(b)) } else { format!("{} – {}", d_mmm(a), d_mmm(b)) }
}
/// "9 – 22 Nov 2026" / "26 Oct – 8 Nov 2026" (the period custom field and fixed-fee lines).
pub fn range_text_y(a: NaiveDate, b: NaiveDate) -> String {
    if a.month() == b.month() { format!("{} – {}", a.day(), d_mmm_y(b)) } else { format!("{} – {}", d_mmm(a), d_mmm_y(b)) }
}

// ───────────── Lines (format.ts) ─────────────

/// "Product design — Priya Nair" → "Priya Nair · Product design" for lines tied to a person; other VAT rates noted.
pub fn line_label(description: &str, has_user: bool, vat_pct: f64, default_pct: f64) -> String {
    let mut s = description.to_string();
    if has_user {
        if let Some(i) = description.find(" — ") {
            let (a, b) = (&description[..i], &description[i + " — ".len()..]);
            if !a.is_empty() && !b.is_empty() { s = format!("{b} · {a}"); }
        }
    }
    if vat_pct != default_pct { s.push_str(&format!(" · {} VAT", fmt_pct(vat_pct))); }
    s
}
/// "62 h × £85" / "1 × £186"
pub fn qty_rate(qty: f64, unit: &str, unit_cents: i64, currency: &str) -> String {
    let rate = money(unit_cents, currency, unit_cents % 100 != 0);
    if unit == "h" { format!("{} h × {rate}", qty_text(qty)) } else { format!("{} × {rate}", qty_text(qty)) }
}

// ───────────── Client billing rate ─────────────

/// The rate fields the summaries need.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RateView {
    pub mode: String,
    #[serde(rename = "hourlyRateCents")] pub hourly_rate_cents: Option<i64>,
    #[serde(rename = "fixedPriceCents")] pub fixed_price_cents: Option<i64>,
    #[serde(rename = "fixedPer")] pub fixed_per: Option<String>,
    #[serde(default)] pub milestones: Option<Vec<RateMilestone>>,
    #[serde(default, rename = "retainerCents")] pub retainer_cents: Option<i64>,
}
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RateMilestone { #[serde(default)] pub title: String, #[serde(default, rename = "feeCents")] pub fee_cents: i64, #[serde(default)] pub due: String }

fn rate_money(c: i64, cur: &str) -> String { money(c, cur, c % 100 != 0) }
/// "Hourly · £95/h", "Fixed · £3,000 per pay period" — or None when no rate is set.
pub fn rate_summary(r: Option<&RateView>, cur: &str) -> Option<String> {
    let r = r?;
    match r.mode.as_str() {
        "HOURLY" => r.hourly_rate_cents.map(|c| format!("Hourly · {}/h", rate_money(c, cur))),
        "MILESTONES" => {
            let ms = r.milestones.clone().unwrap_or_default();
            (!ms.is_empty()).then(|| format!("Milestones · {} {} · {}", ms.len(), if ms.len() == 1 { "milestone" } else { "milestones" }, rate_money(ms.iter().map(|m| m.fee_cents).sum(), cur)))
        }
        "RETAINER" => r.retainer_cents.map(|c| format!("Monthly retainer · {}/month", rate_money(c, cur))),
        _ => r.fixed_price_cents.map(|c| format!("Fixed · {} per {}", rate_money(c, cur), if r.fixed_per.as_deref() == Some("PERIOD") { "pay period" } else { "project" })),
    }
}
/// "£95/h", "£3,000 per pay period".
pub fn rate_short(r: Option<&RateView>, cur: &str) -> Option<String> {
    rate_summary(r, cur).map(|s| {
        for p in ["Hourly · ", "Fixed · ", "Milestones · ", "Monthly retainer · "] { if let Some(x) = s.strip_prefix(p) { return x.to_string(); } }
        s
    })
}
pub fn rate_mode_label(m: &str) -> &'static str {
    match m { "MILESTONES" => "Milestones", "FIXED" => "Fixed price", "HOURLY" => "Hourly", "RETAINER" => "Monthly retainer", _ => "Hourly" }
}
pub fn billing_label(b: &str) -> &'static str { match b { "FIXED" => "Fixed price", "MILESTONE" => "Milestones", _ => "Hourly" } }

// ───────────── Before you send ─────────────

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct SendCheck { pub ok: bool, pub label: String, pub short: String, pub blocking: bool, pub fix: Option<String> }
pub struct CheckIn<'a> {
    pub client_name: &'a str,
    /// (id, name, type)
    pub required: Vec<(String, String, String)>,
    pub values: &'a serde_json::Map<String, Value>,
    pub vat_number: Option<&'a str>,
    pub vat_valid: bool,
    pub rate: Option<&'a str>,
    pub rates_match: bool,
    pub wise_links: bool,
    pub wise_connected: bool,
}
/// beforeSendChecks(): the checks behind "4 of 5 ready". Blocking ones keep Send disabled.
pub fn before_send_checks(i: CheckIn) -> Vec<SendCheck> {
    let mut out = vec![];
    for (id, name, kind) in &i.required {
        let filled = i.values.get(id).and_then(|v| v.as_str()).is_some_and(|v| !v.trim().is_empty());
        out.push(SendCheck {
            ok: filled, blocking: true, fix: Some(format!("cf-{id}")),
            label: if filled { format!("{name} {} (required by {})", if kind == "daterange" || kind == "date" { "filled" } else { "added" }, i.client_name) } else { format!("Add {name} (required by {})", i.client_name) },
            short: format!("{} missing", name.to_lowercase()),
        });
    }
    out.push(SendCheck {
        ok: i.vat_number.is_none() || i.vat_valid, blocking: false, fix: None,
        label: if i.vat_number.is_some() { "Client VAT number checked with HMRC".into() } else { "No client VAT number needed".into() },
        short: "VAT number not checked".into(),
    });
    let c = i.client_name;
    out.push(SendCheck {
        ok: i.rate.is_some() && i.rates_match, blocking: false, fix: None,
        label: match i.rate { None => format!("{c} has no billing rate set"), Some(r) if i.rates_match => format!("Uses {c}’s rate · {r}"), Some(r) => format!("Some hours aren’t at {c}’s rate · {r}") },
        short: if i.rate.is_none() { "no billing rate".into() } else { "hours not at the client’s rate".into() },
    });
    out.push(SendCheck {
        ok: i.wise_links, blocking: false, fix: None,
        label: if i.wise_links { "Payment link added".into() } else if i.wise_connected { "No payment link — add your Wise Quick Pay link in Settings → Wise payments".into() } else { "No payment link — Wise isn’t connected".into() },
        short: "no payment link".into(),
    });
    out
}

// ───────────── Numbering ─────────────

/// INV-{YYYY}-{###} → INV-2026-015
pub fn format_number(format: &str, year: i32, n: u64) -> String {
    let y = year.to_string();
    let s = format.replace("{YYYY}", &y).replace("{YY}", &y[y.len().saturating_sub(2)..]);
    let Some(a) = s.find("{#") else { return s };
    let Some(len) = s[a + 1..].find('}') else { return s };
    let hashes = &s[a + 1..a + 1 + len];
    if !hashes.chars().all(|c| c == '#') { return s; }
    format!("{}{:0width$}{}", &s[..a], n, &s[a + 2 + len..], width = hashes.len())
}
/// numberPattern(): the counter of a number made with `format` for `year`, or None when it doesn't match.
pub fn number_counter(format: &str, year: i32, number: &str) -> Option<u64> {
    let y = year.to_string();
    let s = format.replace("{YYYY}", &y).replace("{YY}", &y[y.len().saturating_sub(2)..]);
    let a = s.find("{#")?;
    let len = s[a + 1..].find('}')?;
    let (pre, post) = (&s[..a], &s[a + 2 + len..]);
    let mid = number.strip_prefix(pre)?.strip_suffix(post)?;
    if mid.is_empty() || !mid.bytes().all(|b| b.is_ascii_digit()) { return None; }
    mid.parse().ok()
}
/// The fixed text before the counter ("INV-2026-").
pub fn number_prefix(format: &str, year: i32) -> String {
    let y = year.to_string();
    let head = format.split("{#").next().unwrap_or("");
    head.replace("{YYYY}", &y).replace("{YY}", &y[y.len().saturating_sub(2)..])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maths() {
        assert_eq!(money(123456, "GBP", false), "£1,235");
        assert_eq!(money(123450, "EUR", true), "€1,234.50");
        assert_eq!(money(-5000, "GBP", true), "-£50.00");
        assert_eq!(fmt_pct(20.0), "20%");
        let t = compute_totals(&[(62.0, 8500, 20.0), (1.0, 18600, 5.0)], false, false);
        assert_eq!((t.subtotal_cents, t.vat_cents, t.total_cents), (545600, 106330, 651930));
        assert_eq!(t.breakdown[0].pct, 20.0);
        let g = compute_totals(&[(1.0, 12000, 20.0)], true, false);
        assert_eq!((g.subtotal_cents, g.vat_cents), (10000, 2000));
        assert_eq!(compute_totals(&[(1.0, 10000, 20.0)], false, true).vat_cents, 0);
        assert_eq!(invoice_balance("SENT", 1000, &[300], &[200]), (300, 200, 500));
        assert_eq!(invoice_balance("PAID", 1000, &[], &[]), (1000, 0, 0));
        assert_eq!(late_fee_pct("8% p.a. (UK statutory)"), 8.0);
        assert_eq!(late_fee_pct("Rate 4.5 %"), 4.5);
        assert_eq!(format_number("INV-{YYYY}-{###}", 2026, 15), "INV-2026-015");
        assert_eq!(number_counter("INV-{YYYY}-{###}", 2026, "INV-2026-015"), Some(15));
        assert_eq!(number_counter("INV-{YYYY}-{###}", 2026, "INV-2025-015"), None);
        assert_eq!(number_prefix("INV-{YY}-{###}", 2026), "INV-26-");
        assert_eq!(email_of("Elena Ruiz <finance@client-a.com>").as_deref(), Some("finance@client-a.com"));
        assert_eq!(email_of("ap@client-b.com").as_deref(), Some("ap@client-b.com"));
        assert_eq!(email_of("Elena"), None);
        assert_eq!(money_cents("1,250.5"), Some(125050));
        assert_eq!(money_cents("abc"), None);
        assert_eq!(line_label("Product design — Priya Nair", true, 20.0, 20.0), "Priya Nair · Product design");
        assert_eq!(qty_rate(62.0, "h", 8500, "GBP"), "62 h × £85");
        let d = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
        assert_eq!(range_text(d, NaiveDate::from_ymd_opt(2026, 11, 22).unwrap()), "9 – 22 Nov");
        let inv = Invoicing::parse(None);
        assert_eq!(vat_short(inv.std_rate()), "20% Standard");
        assert_eq!(inv.rate_for(true).id, "reverse");
    }
}
