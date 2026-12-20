//! Sending email (src/lib/mail-core.ts, email-render.ts and the branding rules of trading-names.ts).
//!
//! `send(db, to, subject, content, opts)` is the one call everything uses:
//! - SMTP_URL and MAIL_FROM come from Settings → Integrations & API keys, else the environment (mail_secrets.rs);
//!   a trading name with a verified sending domain sends through its own mailbox, SMTP_URL_<DOMAIN>.
//! - Every email is branded: the team always gets Omnexiar (the dark layout); a client's people get the trading name
//!   picked for their client (or the contract's "Trading as"), in that brand's colours; none = Omnexiar.
//! - "{{brand}}" in the subject or any text becomes the name the recipient knows us by.
//! - Without SMTP the email is printed to the server log when DEV_INVITE_LINKS=1 (local demos, like the Next app in
//!   development) and refused otherwise ("Email isn't set up yet."), so nothing pretends to have gone out.
use lettre::message::{header::ContentType, Attachment as LAttachment, Mailbox, MultiPart, SinglePart};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

// ───────────── Brand ─────────────

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Colors { pub brand: String, pub navy: String, pub body: String, pub soft: String, pub line: String }

/// TradingBrand (lib/trading-shared.ts). Same JSON shape as contracts::Brand, so a contract's frozen brand converts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MailBrand {
    pub id: Option<String>,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub has_logo: bool,
    pub logo_key: Option<String>,
    pub colors: Colors,
    pub font: String,
    pub sender_name: String,
    pub from_address: String,
    pub reply_to: Option<String>,
    pub legal_footer: String,
    pub website: Option<String>,
    #[serde(default)]
    pub powered_by: bool,
}

pub const LEGAL_LINE: &str = "ROMBI PIXEL LTD · Co. No. 15947340 · Suite A, 82 James Carter Road, Bury St. Edmunds, IP28 7DE";

/// OMNEXIAR_BRAND: emails to the team, and to clients with no trading name.
pub fn omnexiar() -> MailBrand {
    MailBrand {
        id: None, kind: "OMNEXIAR".into(), name: "Omnexiar".into(), has_logo: false, logo_key: None,
        colors: Colors { brand: "#1268DC".into(), navy: "#0D0D0D".into(), body: "#4D4D4D".into(), soft: "#F2F2F2".into(), line: "#E0E0E0".into() },
        font: "Instrument Sans".into(), sender_name: "Omnexiar".into(), from_address: "no-reply@omnexiar.com".into(), reply_to: None,
        legal_footer: LEGAL_LINE.into(), website: None, powered_by: false,
    }
}

/// brandById(): a live trading name's brand, or Omnexiar when it's missing or archived.
pub async fn brand_by_id(db: &sqlx::PgPool, id: Option<&str>) -> MailBrand {
    let Some(id) = id else { return omnexiar() };
    type T = (String, String, String, Option<String>, String, String, String, String, String, String, String, String, Option<String>, String, Option<String>, bool);
    let r: Option<T> = sqlx::query_as(r#"select id, name, kind, "logoKey", "brandColor", "navyColor", "bodyColor", "softColor", "lineColor", font, "senderName", "fromAddress", "replyTo", "legalFooter", website, "poweredBy" from "TradingName" where id = $1 and "archivedAt" is null"#)
        .bind(id).fetch_optional(db).await.ok().flatten();
    match r {
        Some(r) => MailBrand {
            id: Some(r.0), kind: if r.2 == "LEGAL" { "LEGAL".into() } else { "TRADING".into() }, name: r.1, has_logo: r.3.is_some(), logo_key: r.3,
            colors: Colors { brand: r.4, navy: r.5, body: r.6, soft: r.7, line: r.8 }, font: r.9, sender_name: r.10, from_address: r.11, reply_to: r.12,
            legal_footer: r.13, website: r.14, powered_by: r.15,
        },
        None => omnexiar(),
    }
}

/// The trading name picked for a finance client (People → Clients → Billing → Trading as).
async fn trading_name_for_client(db: &sqlx::PgPool, client_id: Option<&str>) -> Option<String> {
    let id = client_id?;
    sqlx::query_scalar::<_, Option<String>>(r#"select "tradingNameId" from "Client" where id = $1"#).bind(id).fetch_optional(db).await.ok().flatten().flatten()
}

/// clientIdForEmail(): the finance client an address belongs to (a portal user, a client contact or the billing email).
async fn client_id_for_email(db: &sqlx::PgPool, e: &str) -> Option<String> {
    if let Ok(Some(id)) = sqlx::query_scalar::<_, String>(r#"select "clientId" from "ClientContact" where lower(email) = $1 limit 1"#).bind(e).fetch_optional(db).await { return Some(id); }
    sqlx::query_scalar::<_, String>(r#"select id from "Client" where lower("billingEmail") = $1 limit 1"#).bind(e).fetch_optional(db).await.ok().flatten()
}

/// brandForRecipient(): team members (any non-client account) → Omnexiar. Everyone else → the contract's trading name
/// when given, else the given trading name, else their client's trading name, else Omnexiar.
pub async fn brand_for_recipient(db: &sqlx::PgPool, email: &str, o: &Opts) -> MailBrand {
    let e = email.trim().to_lowercase();
    let user: Option<(String, Option<String>)> = sqlx::query_as(
        r#"select u.role, o."financeClientId" from "User" u left join "ClientOrg" o on o.id = u."clientOrgId" where lower(u.email) = $1 limit 1"#,
    ).bind(&e).fetch_optional(db).await.ok().flatten();
    if user.as_ref().is_some_and(|u| u.0 != "CLIENT") { return omnexiar(); }
    if let Some(b) = &o.client_brand { return b.clone(); }
    if let Some(t) = &o.trading_name_id { return brand_by_id(db, t.as_deref()).await; }
    let client = match &user {
        Some(u) => u.1.clone(),
        None => match &o.client_id { Some(c) => Some(c.clone()), None => client_id_for_email(db, &e).await },
    }.or_else(|| o.client_id.clone());
    let tn = trading_name_for_client(db, client.as_deref()).await;
    brand_by_id(db, tn.as_deref()).await
}

// ───────────── Content and rendering (email-render.ts) ─────────────

/// EmailContent. `button` is (label, url); a relative url gets APP_URL in front.
#[derive(Clone, Default, Debug)]
pub struct Email {
    pub kicker: Option<String>,
    pub heading: String,
    pub greeting: Option<String>,
    pub paragraphs: Vec<String>,
    pub facts: Vec<(String, String)>,
    pub button: Option<(String, String)>,
    pub after: Vec<String>,
    pub note: Option<String>,
}

impl Email {
    pub fn new(heading: impl Into<String>) -> Self { Email { heading: heading.into(), ..Default::default() } }
    pub fn kicker(mut self, s: impl Into<String>) -> Self { self.kicker = Some(s.into()); self }
    pub fn greeting(mut self, s: impl Into<String>) -> Self { self.greeting = Some(s.into()); self }
    pub fn p(mut self, s: impl Into<String>) -> Self { self.paragraphs.push(s.into()); self }
    pub fn fact(mut self, k: impl Into<String>, v: impl Into<String>) -> Self { self.facts.push((k.into(), v.into())); self }
    pub fn button(mut self, label: impl Into<String>, url: impl Into<String>) -> Self { self.button = Some((label.into(), url.into())); self }
    pub fn after(mut self, s: impl Into<String>) -> Self { self.after.push(s.into()); self }
    pub fn note(mut self, s: impl Into<String>) -> Self { self.note = Some(s.into()); self }

    /// textToContent(): plain text, paragraphs split on blank lines.
    pub fn from_text(subject: &str, text: &str) -> Self {
        Email { heading: subject.into(), paragraphs: text.split("\n\n").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(), ..Default::default() }
    }

    /// withBrand(): "{{brand}}" → the name the recipient knows us by.
    fn with_brand(self, name: &str) -> Self {
        let s = |t: String| t.replace("{{brand}}", name);
        Email {
            kicker: self.kicker.map(s), heading: s(self.heading), greeting: self.greeting.map(s),
            paragraphs: self.paragraphs.into_iter().map(s).collect(),
            facts: self.facts.into_iter().map(|(k, v)| (s(k), s(v))).collect(),
            button: self.button.map(|(l, u)| (s(l), u)),
            after: self.after.into_iter().map(s).collect(), note: self.note.map(s),
        }
    }
}

fn app_url() -> String { crate::util::app_url() }

/// Links in emails: absolute as given, else APP_URL + path.
pub fn abs_url(u: &str) -> String {
    let l = u.to_ascii_lowercase();
    if l.starts_with("http://") || l.starts_with("https://") { u.to_string() } else if u.starts_with('/') { format!("{}{u}", app_url()) } else { format!("{}/{u}", app_url()) }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c { '&' => o.push_str("&amp;"), '<' => o.push_str("&lt;"), '>' => o.push_str("&gt;"), '"' => o.push_str("&quot;"), '\'' => o.push_str("&#39;"), c => o.push(c) }
    }
    o
}

/// Links inside a paragraph become anchors; everything else is escaped (/https?:\/\/[^\s<]+[^\s<.,)]/ on the escaped text).
fn linkify(s: &str, color: &str) -> String {
    let e = esc(s);
    let mut out = String::new();
    let mut i = 0;
    let lower = e.to_ascii_lowercase();
    while i < e.len() {
        let rest = &lower[i..];
        let start = match (rest.find("http://"), rest.find("https://")) { (Some(a), Some(b)) => a.min(b), (Some(a), None) => a, (None, Some(b)) => b, _ => break } + i;
        out.push_str(&e[i..start]);
        let mut end = start;
        for (k, c) in e[start..].char_indices() { if c.is_whitespace() || c == '<' { break; } end = start + k + c.len_utf8(); }
        // The last character can't be . , or )
        while end > start && matches!(e.as_bytes()[end - 1], b'.' | b',' | b')') { end -= 1; }
        let scheme_len = if lower[start..].starts_with("https://") { 8 } else { 7 };
        if end <= start + scheme_len {
            out.push_str(&e[start..start + scheme_len]);
            i = start + scheme_len;
            continue;
        }
        let u = &e[start..end];
        out.push_str(&format!("<a href=\"{u}\" style=\"color:{color};text-decoration:underline;word-break:break-all\">{u}</a>"));
        i = end;
    }
    if i < e.len() { out.push_str(&e[i..]); }
    out
}

pub fn render_text(c: &Email, b: &MailBrand) -> String {
    let mut lines: Vec<String> = vec![];
    if let Some(g) = &c.greeting { lines.push(g.clone()); lines.push(String::new()); }
    for p in &c.paragraphs { lines.push(p.clone()); lines.push(String::new()); }
    for (k, v) in &c.facts { lines.push(format!("{k}: {v}")); }
    if !c.facts.is_empty() { lines.push(String::new()); }
    if let Some((l, u)) = &c.button { lines.push(format!("{l}: {}", abs_url(u))); lines.push(String::new()); }
    for p in &c.after { lines.push(p.clone()); lines.push(String::new()); }
    if let Some(n) = &c.note { lines.push(n.clone()); lines.push(String::new()); }
    if b.id.is_some() {
        lines.push("—".into());
        lines.push(b.legal_footer.clone());
        if b.powered_by { lines.push("Client portal by Omnexiar".into()); }
    } else {
        lines.push("Omnexiar".into());
    }
    format!("{}\n\n{}", c.heading, lines.join("\n")).trim().to_string() + "\n"
}

fn font_stack(font: &str) -> String {
    if font.eq_ignore_ascii_case("outfit") { return "'Outfit', 'Helvetica Neue', Helvetica, Arial, sans-serif".into(); }
    let clean: String = font.chars().filter(|c| c.is_alphanumeric() || *c == '_' || c.is_whitespace() || *c == '-').collect();
    format!("'{clean}', 'Helvetica Neue', Helvetica, Arial, sans-serif")
}

fn shell(bg: &str, font: &str, title: &str, inner: &str, extra_head: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"{scheme}\">\n<title>{title}</title>{extra_head}</head>\n<body style=\"margin:0;padding:0;background:{bg};font-family:{font};-webkit-font-smoothing:antialiased\">\n<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"background:{bg}\"><tr><td align=\"center\" style=\"padding:32px 16px\">\n{inner}\n</td></tr></table></body></html>",
        scheme = if bg == "#ffffff" { "light" } else { "dark" }, title = esc(title),
    )
}

pub fn render_html(c: &Email, b: &MailBrand, logo_url: Option<&str>, workspace: Option<&str>) -> String {
    if b.id.is_some() { brand_html(c, b, logo_url) } else { omnexiar_html(c, workspace) }
}

fn facts_html(c: &Email, panel: &str, key_color: &str, val_color: &str) -> String {
    if c.facts.is_empty() { return String::new(); }
    let rows: String = c.facts.iter().map(|(k, v)| format!(
        "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\"><tr><td width=\"140\" style=\"padding:5px 0;font-size:14px;line-height:1.5;color:{key_color};vertical-align:top\">{}</td><td style=\"padding:5px 0;font-size:14px;line-height:1.5;font-weight:600;color:{val_color}\">{}</td></tr></table>",
        esc(k), esc(v))).collect();
    format!("<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"background:{panel};border-radius:12px;margin:12px 0 24px\"><tr><td style=\"padding:20px\">\n{rows}\n</td></tr></table>")
}

/// Figma "Fintech Den · client emails": white, 600 wide, 40px padding, brand colours, Outfit.
fn brand_html(c: &Email, b: &MailBrand, logo_url: Option<&str>) -> String {
    let f = font_stack(&b.font);
    let k = &b.colors;
    let logo = match logo_url {
        Some(u) => format!("<img src=\"{}\" alt=\"{}\" height=\"28\" style=\"display:block;height:28px;width:auto;max-width:220px;border:0\">", esc(u), esc(&b.name)),
        None => format!("<span style=\"font-size:20px;line-height:28px;font-weight:700;color:{}\">{}</span>", k.navy, esc(&b.name)),
    };
    let p = |t: &str, size: u32| format!("<p style=\"margin:0 0 12px;font-size:{size}px;line-height:1.5;color:{}\">{}</p>", k.body, linkify(t, &k.brand));
    let button = match &c.button {
        Some((label, url)) => {
            let u = esc(&abs_url(url));
            format!("<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" style=\"margin:8px 0 24px\"><tr><td style=\"background:{brand};border-radius:8px\"><a href=\"{u}\" style=\"display:inline-block;padding:12px 20px;font-size:14px;line-height:20px;font-weight:600;color:#ffffff;text-decoration:none;font-family:{f}\">{label}</a></td></tr></table>\n<p style=\"margin:0;font-size:12px;line-height:1.5;color:{body}\">Button not working? Copy this link into your browser:</p>\n<p style=\"margin:0 0 20px;font-size:12px;line-height:1.5\"><a href=\"{u}\" style=\"color:{brand};word-break:break-all\">{u}</a></p>",
                brand = k.brand, body = k.body, label = esc(label))
        }
        None => String::new(),
    };
    let inner = format!(
        "<table role=\"presentation\" width=\"600\" cellpadding=\"0\" cellspacing=\"0\" style=\"width:100%;max-width:600px;background:#ffffff;border-radius:16px\">\n<tr><td style=\"padding:40px\">\n{logo}\n<div style=\"height:32px;line-height:32px\">&nbsp;</div>\n{kicker}\n<h1 style=\"margin:0 0 24px;font-size:24px;line-height:1.3;font-weight:700;color:{navy}\">{heading}</h1>\n{greeting}\n{paras}\n{facts}\n{button}\n{after}\n{note}\n<div style=\"height:24px;line-height:24px\">&nbsp;</div>\n<div style=\"height:1px;line-height:1px;background:{line}\">&nbsp;</div>\n<div style=\"height:20px;line-height:20px\">&nbsp;</div>\n<p style=\"margin:0 0 6px;font-size:12px;line-height:1.5;color:{body}\">{footer}</p>\n{powered}\n</td></tr></table>",
        kicker = c.kicker.as_deref().map(|t| format!("<p style=\"margin:0 0 6px;font-size:12px;line-height:1.4;font-weight:600;color:{}\">{}</p>", k.brand, esc(t))).unwrap_or_default(),
        navy = k.navy, heading = esc(&c.heading),
        greeting = c.greeting.as_deref().map(|g| p(g, 16)).unwrap_or_default(),
        paras = c.paragraphs.iter().map(|t| p(t, 16)).collect::<Vec<_>>().join("\n"),
        facts = facts_html(c, &k.soft, &k.body, &k.navy),
        after = c.after.iter().map(|t| p(t, 14)).collect::<Vec<_>>().join("\n"),
        note = c.note.as_deref().map(|t| p(t, 12)).unwrap_or_default(),
        line = k.line, body = k.body, footer = esc(&b.legal_footer),
        powered = if b.powered_by { format!("<p style=\"margin:0;font-size:12px;line-height:1.5;color:{}\">Client portal by Omnexiar</p>", k.body) } else { String::new() },
    );
    let head = format!("<link href=\"https://fonts.googleapis.com/css2?family=Outfit:wght@400;600;700&display=swap\" rel=\"stylesheet\"><style>body,table,td,p,a,h1{{font-family:{f}}}</style>");
    shell("#ffffff", &f, &c.heading, &inner, &head)
}

/// Figma "Omnexiar · team and unbranded clients": dark card, Action Blue pill button.
fn omnexiar_html(c: &Email, workspace: Option<&str>) -> String {
    let f = "'Instrument Sans', 'Helvetica Neue', Helvetica, Arial, sans-serif";
    let (panel, card, text, muted, white, link, line, btn) = ("#2A2A2A", "#1E1E1E", "#CCCCCC", "#B3B3B3", "#FFFFFF", "#5C9DF7", "#333333", "#1268DC");
    let p = |t: &str, size: u32, color: &str| format!("<p style=\"margin:0 0 12px;font-size:{size}px;line-height:1.5;color:{color}\">{}</p>", linkify(t, link));
    let button = match &c.button {
        Some((label, url)) => {
            let u = esc(&abs_url(url));
            format!("<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" style=\"margin:8px 0 24px\"><tr><td style=\"background:{btn};border-radius:999px\"><a href=\"{u}\" style=\"display:inline-block;padding:9px 24px;font-size:14px;line-height:17px;font-weight:600;color:#ffffff;text-decoration:none;font-family:{f}\">{label}</a></td></tr></table>\n<p style=\"margin:0;font-size:12px;line-height:1.5;color:{muted}\">Button not working? Copy this link into your browser:</p>\n<p style=\"margin:0 0 20px;font-size:12px;line-height:1.5\"><a href=\"{u}\" style=\"color:{link};word-break:break-all\">{u}</a></p>",
                label = esc(label))
        }
        None => String::new(),
    };
    let inner = format!(
        "<table role=\"presentation\" width=\"600\" cellpadding=\"0\" cellspacing=\"0\" style=\"width:100%;max-width:600px;background:{card};border-radius:16px\">\n<tr><td style=\"padding:40px\">\n<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\"><tr><td style=\"vertical-align:middle\"><img src=\"{app}/brand/omnexiar-symbol.png\" alt=\"\" width=\"24\" height=\"24\" style=\"display:block;border:0\"></td><td style=\"vertical-align:middle;padding-left:6px;font-size:22px;line-height:28px;font-weight:700;color:{white}\">Omnexiar</td></tr></table>\n<div style=\"height:28px;line-height:28px\">&nbsp;</div>\n{kicker}\n<h1 style=\"margin:0 0 24px;font-size:24px;line-height:1.3;font-weight:700;color:{white}\">{heading}</h1>\n{greeting}\n{paras}\n{facts}\n{button}\n{after}\n<div style=\"height:16px;line-height:16px\">&nbsp;</div>\n<div style=\"height:1px;line-height:1px;background:{line}\">&nbsp;</div>\n<div style=\"height:20px;line-height:20px\">&nbsp;</div>\n{note}\n<p style=\"margin:0;font-size:12px;line-height:1.5;color:{muted}\">Omnexiar{ws}</p>\n</td></tr></table>",
        app = esc(&app_url()),
        kicker = c.kicker.as_deref().map(|t| format!("<p style=\"margin:0 0 6px;font-size:12px;line-height:1.4;font-weight:600;color:{link}\">{}</p>", esc(t))).unwrap_or_default(),
        heading = esc(&c.heading),
        greeting = c.greeting.as_deref().map(|g| p(g, 16, text)).unwrap_or_default(),
        paras = c.paragraphs.iter().map(|t| p(t, 16, text)).collect::<Vec<_>>().join("\n"),
        facts = facts_html(c, panel, muted, white),
        after = c.after.iter().map(|t| p(t, 14, text)).collect::<Vec<_>>().join("\n"),
        note = c.note.as_deref().map(|t| p(t, 12, muted)).unwrap_or_default(),
        ws = workspace.map(|w| format!(" · sent for the {} workspace", esc(w))).unwrap_or_default(),
    );
    shell("#0D0D0D", f, &c.heading, &inner, "")
}

// ───────────── Sending ─────────────

pub struct Attachment { pub filename: String, pub content: Vec<u8>, pub content_type: String }

/// MailOptions: force a brand, or hint which brand a client recipient sees (BrandHint), plus attachments.
#[derive(Default)]
pub struct Opts {
    /// Force a brand (e.g. an invoice going out under its client's trading name, or a team invite as Omnexiar).
    pub brand: Option<MailBrand>,
    /// The contract's frozen "Trading as" brand: used for everyone outside the team.
    pub client_brand: Option<MailBrand>,
    /// A trading name id (Some(None) = Omnexiar) to use for everyone outside the team.
    pub trading_name_id: Option<Option<String>>,
    /// The finance client the email is about (invoices, portal invites).
    pub client_id: Option<String>,
    pub attachments: Vec<Attachment>,
}
impl Opts {
    pub fn brand(b: MailBrand) -> Self { Opts { brand: Some(b), ..Default::default() } }
    pub fn client(id: Option<String>) -> Self { Opts { client_id: id, ..Default::default() } }
}

/// Local demos (no SMTP): print emails to the log and show invite / reset links on screen. Never set in production.
pub fn dev() -> bool { std::env::var("DEV_INVITE_LINKS").map(|v| v == "1").unwrap_or(false) }

/// mailReady(): an SMTP server is set up.
pub async fn ready(db: &sqlx::PgPool) -> bool { crate::mail_secrets::get(db, "SMTP_URL").await.is_some() }

/// smtpEnvKey(): the setting that holds a brand's own mailbox login, e.g. SMTP_URL_FINTECHDEN_COM.
pub fn smtp_env_key(domain: &str) -> String {
    format!("SMTP_URL_{}", domain.trim().to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>())
}
fn domain_of(address: &str) -> String { address.split('@').nth(1).unwrap_or("").trim().to_lowercase() }

static TRANSPORTS: Mutex<Option<HashMap<String, AsyncSmtpTransport<Tokio1Executor>>>> = Mutex::new(None);

/// nodemailer reads smtp:// as "upgrade with STARTTLS when offered"; lettre needs that spelled out.
fn lettre_url(url: &str) -> String {
    if url.to_ascii_lowercase().starts_with("smtp://") && !url.contains('?') { format!("{url}?tls=opportunistic") } else { url.to_string() }
}

fn transport_for(url: &str) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let mut g = TRANSPORTS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(t) = map.get(url) { return Ok(t.clone()); }
    if map.len() >= 20 { map.clear(); }
    let t = AsyncSmtpTransport::<Tokio1Executor>::from_url(&lettre_url(url))
        .map_err(|_| "The mail server address isn't valid.".to_string())?
        .timeout(Some(std::time::Duration::from_secs(20)))
        .build();
    map.insert(url.to_string(), t.clone());
    Ok(t)
}

/// Checks the saved SMTP login (Settings → Integrations → Test). Err is a message people can read.
pub async fn verify_smtp(db: &sqlx::PgPool) -> Result<(), String> {
    let url = crate::mail_secrets::get(db, "SMTP_URL").await.ok_or("Add the key first.")?;
    let t = transport_for(&url)?;
    match t.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err("Couldn't connect to the mail server.".into()),
        Err(e) if e.to_string().contains("535") || e.is_permanent() => Err("The mail server refused the login.".into()),
        Err(_) => Err("Couldn't connect to the mail server.".into()),
    }
}

fn from_address(from: &str) -> String {
    match (from.find('<'), from.rfind('>')) { (Some(a), Some(b)) if b > a => from[a + 1..b].to_string(), _ => from.trim().to_string() }
}
fn quote(name: &str) -> String { format!("\"{}\"", name.chars().filter(|c| !matches!(c, '"' | '\\' | '\r' | '\n')).collect::<String>()) }

/// domainVerified(TradingName.dnsStatus): SPF, DKIM and DMARC all VERIFIED.
async fn domain_verified(db: &sqlx::PgPool, id: &str) -> bool {
    let raw: Option<Option<String>> = sqlx::query_scalar(r#"select "dnsStatus" from "TradingName" where id = $1"#).bind(id).fetch_optional(db).await.ok().flatten();
    let Some(v) = raw.flatten().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else { return false };
    ["spf", "dkim", "dmarc"].iter().all(|k| v[k] == "VERIFIED")
}

/// The brand's logo for the email header (the same address the contract pages use).
fn brand_logo_url(b: &MailBrand) -> Option<String> {
    match (&b.id, &b.logo_key) { (Some(id), Some(k)) => Some(format!("{}/api/brand/{id}/logo?v={}", app_url(), k.chars().take(8).collect::<String>())), _ => None }
}

/// sendMail(). Err is a short message (no secrets).
pub async fn send(db: &sqlx::PgPool, to: &str, subject: &str, body: Email, opts: Opts) -> Result<(), String> {
    let brand = match &opts.brand { Some(b) => b.clone(), None => brand_for_recipient(db, to, &opts).await };
    let brand_name = if brand.id.is_some() { brand.sender_name.clone() } else { "Omnexiar".to_string() };
    let subject = subject.replace("{{brand}}", &brand_name);
    let content = body.with_brand(&brand_name);
    let workspace: Option<String> = if brand.id.is_some() { None } else {
        sqlx::query_scalar(r#"select name from "Company" where id = 'company'"#).fetch_optional(db).await.ok().flatten()
    };
    let text = render_text(&content, &brand);
    let html = render_html(&content, &brand, brand_logo_url(&brand).as_deref(), workspace.as_deref());

    let Some(base_url) = crate::mail_secrets::get(db, "SMTP_URL").await else {
        if !dev() {
            eprintln!("[mail] not sent to {to}: email isn't set up (SMTP_URL)");
            return Err("Email isn't set up yet.".into());
        }
        let att = if opts.attachments.is_empty() { String::new() } else { format!("\nAttachments: {}", opts.attachments.iter().map(|a| a.filename.as_str()).collect::<Vec<_>>().join(", ")) };
        println!("\n📧 [dev mail · {}] To: {to}\nSubject: {subject}{att}\n{text}\n", brand.name);
        return Ok(());
    };

    // senderFor(): a trading name sends as its own address only with a verified domain and its own mailbox login.
    let default_from = crate::mail_secrets::get(db, "MAIL_FROM").await.unwrap_or_else(|| "Omnexiar <no-reply@omnexiar.com>".into());
    let (from, reply_to, url) = match &brand.id {
        None => (default_from.clone(), None, base_url),
        Some(id) => {
            let own = if domain_verified(db, id).await { crate::mail_secrets::get(db, &smtp_env_key(&domain_of(&brand.from_address))).await } else { None };
            let addr = if own.is_some() { brand.from_address.clone() } else { from_address(&default_from) };
            (format!("{} <{addr}>", quote(&brand.sender_name)), Some(brand.reply_to.clone().unwrap_or_else(|| brand.from_address.clone())), own.unwrap_or(base_url))
        }
    };
    let from: Mailbox = from.parse().map_err(|_| "The default sender (MAIL_FROM) isn't a valid address.".to_string())?;
    let to_box: Mailbox = to.trim().parse().map_err(|_| format!("{to} isn't a valid email address."))?;
    let mut b = Message::builder().from(from).to(to_box).subject(subject);
    if let Some(r) = reply_to.and_then(|r| r.parse::<Mailbox>().ok()) { b = b.reply_to(r); }
    let alt = MultiPart::alternative().singlepart(SinglePart::plain(text)).singlepart(SinglePart::html(html));
    let msg = if opts.attachments.is_empty() { b.multipart(alt) } else {
        let mut mixed = MultiPart::mixed().multipart(alt);
        for a in opts.attachments {
            let ct = ContentType::parse(&a.content_type).unwrap_or(ContentType::parse("application/octet-stream").unwrap());
            mixed = mixed.singlepart(LAttachment::new(a.filename).body(a.content, ct));
        }
        b.multipart(mixed)
    }.map_err(|_| "The email couldn't be built.".to_string())?;
    let t = transport_for(&url)?;
    t.send(msg).await.map_err(|e| { eprintln!("[mail] send to {to} failed: {e}"); "The email couldn't be sent.".to_string() })?;
    Ok(())
}

/// Best effort, in the background: errors are logged, never returned (security alerts, notifications).
pub fn spawn(db: &sqlx::PgPool, to: String, subject: String, body: Email, opts: Opts) {
    let db = db.clone();
    tokio::spawn(async move {
        if let Err(e) = send(&db, &to, &subject, body, opts).await { eprintln!("[mail] {subject:?} to {to}: {e}"); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linkify_matches_the_next_regex() {
        assert_eq!(linkify("See https://x.test/a.", "#000"), "See <a href=\"https://x.test/a\" style=\"color:#000;text-decoration:underline;word-break:break-all\">https://x.test/a</a>.");
        assert_eq!(linkify("a < b & c", "#000"), "a &lt; b &amp; c");
        assert_eq!(linkify("(http://a.b/c)", "#1").matches("<a ").count(), 1);
    }

    #[test]
    fn text_and_brand_rendering() {
        let e = Email::new("Reset your password").kicker("Password reset").greeting("Hi Sarah,").p("For your {{brand}} account.").button("Set a new password", "/reset-password?token=x").after("Once.").with_brand("Omnexiar");
        let t = render_text(&e, &omnexiar());
        assert!(t.starts_with("Reset your password\n\nHi Sarah,\n\nFor your Omnexiar account.\n\nSet a new password: "));
        assert!(t.ends_with("Once.\n\nOmnexiar\n"));
        let h = render_html(&e, &omnexiar(), None, Some("Acme"));
        assert!(h.contains("background:#0D0D0D") && h.contains("sent for the Acme workspace") && h.contains("Password reset"));
        let mut b = omnexiar();
        b.id = Some("t1".into());
        b.powered_by = true;
        b.font = "Outfit".into();
        let h = render_html(&e, &b, None, None);
        assert!(h.contains("#ffffff") && h.contains("Client portal by Omnexiar") && h.contains("'Outfit'"));
        assert!(render_text(&e, &b).contains("—\nROMBI PIXEL LTD"));
    }

    #[test]
    fn smtp_key_and_url() {
        assert_eq!(smtp_env_key("fintechden.com"), "SMTP_URL_FINTECHDEN_COM");
        assert_eq!(lettre_url("smtp://u:p@h:587"), "smtp://u:p@h:587?tls=opportunistic");
        assert_eq!(lettre_url("smtps://u:p@h:465"), "smtps://u:p@h:465");
        assert_eq!(from_address("Omnexiar <no-reply@x.com>"), "no-reply@x.com");
        assert_eq!(quote("A \"B\""), "\"A B\"");
    }
}
