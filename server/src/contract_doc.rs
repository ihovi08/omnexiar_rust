//! The contract document, as people read, hash and sign it. Ports of src/lib/contracts/richtext.ts (the stored
//! syntax), src/lib/contracts/terms.ts (contract types, terms, schedule), src/lib/templates.ts ({{variables}}) and
//! the hashes in src/lib/signing/audit.ts. Output must match the Next app character for character: the document hash
//! of a sent contract covers `contract_document().full`, and either app must be able to check the other's hashes.
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub fn sha256_hex(b: &[u8]) -> String { Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect() }

/// documentHash(title, body) — sha256 of "title\n\nbody".
pub fn document_hash(title: &str, full: &str) -> String { sha256_hex(format!("{title}\n\n{full}").as_bytes()) }

// ───────────── Rich text (richtext.ts) ─────────────

#[derive(Clone, Debug, PartialEq)]
pub struct Span { pub text: String, pub b: bool, pub i: bool, pub u: bool }
#[derive(Clone, Debug)]
pub enum Block { H1(Vec<Span>), H2(Vec<Span>), P(Vec<Span>), Ul(Vec<Vec<Span>>), Ol(Vec<Vec<Span>>) }

/// Inline marks → spans. Unclosed markers are kept as literal text.
pub fn parse_inline(src: &str) -> Vec<Span> {
    let c: Vec<char> = src.chars().collect();
    let mut out = vec![];
    let (mut b, mut i, mut u) = (false, false, false);
    let mut buf = String::new();
    let closes = |from: usize, m: &[char]| from <= c.len() && c[from..].windows(m.len()).any(|w| w == m);
    let mut k = 0;
    macro_rules! flush { () => { if !buf.is_empty() { out.push(Span { text: std::mem::take(&mut buf), b, i, u }); } } }
    while k < c.len() {
        let ch = c[k];
        let n = c.get(k + 1).copied();
        if ch == '\\' && n.is_some_and(|n| "\\*_#-0123456789".contains(n)) { buf.push(n.unwrap()); k += 2; continue; }
        if ch == '*' && n == Some('*') && (b || closes(k + 2, &['*', '*'])) { flush!(); b = !b; k += 2; continue; }
        if ch == '_' && n == Some('_') && (u || closes(k + 2, &['_', '_'])) { flush!(); u = !u; k += 2; continue; }
        if ch == '*' && (i || closes(k + 1, &['*'])) { flush!(); i = !i; k += 1; continue; }
        buf.push(ch);
        k += 1;
    }
    flush!();
    out
}

/// BLOCK = /^(#{1,2}) |^- |^(\d{1,3})\. / → (marker length, kind) with kind 1/2 = heading level, 'u'/'o' lists.
fn block_marker(line: &str) -> Option<(usize, char)> {
    let bytes = line.as_bytes();
    if line.starts_with("# ") { return Some((2, '1')); }
    if line.starts_with("## ") { return Some((3, '2')); }
    if line.starts_with("- ") { return Some((2, 'u')); }
    let digits = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=3).contains(&digits) && bytes.get(digits) == Some(&b'.') && bytes.get(digits + 1) == Some(&b' ') { return Some((digits + 2, 'o')); }
    None
}

pub fn parse_rich_text(body: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = vec![];
    for raw in body.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let line = raw.trim_end();
        if line.trim().is_empty() { continue; }
        let Some((len, kind)) = block_marker(line) else { blocks.push(Block::P(parse_inline(line))); continue };
        let rest = parse_inline(&line[len..]);
        match kind {
            '1' => blocks.push(Block::H1(rest)),
            '2' => blocks.push(Block::H2(rest)),
            'u' => match blocks.last_mut() { Some(Block::Ul(items)) => items.push(rest), _ => blocks.push(Block::Ul(vec![rest])) },
            _ => match blocks.last_mut() { Some(Block::Ol(items)) => items.push(rest), _ => blocks.push(Block::Ol(vec![rest])) },
        }
    }
    blocks
}

pub fn span_text(s: &[Span]) -> String { s.iter().map(|x| x.text.as_str()).collect() }

fn spans_json(s: &[Span]) -> Value { json!(s.iter().map(|x| json!({ "text": x.text, "b": x.b, "i": x.i, "u": x.u })).collect::<Vec<_>>()) }

/// Blocks for the web view (DocumentBody.tsx renders them; text is never HTML).
pub fn blocks_json(body: &str) -> Value {
    json!(parse_rich_text(body).iter().map(|b| match b {
        Block::H1(s) => json!({ "type": "h1", "spans": spans_json(s) }),
        Block::H2(s) => json!({ "type": "h2", "spans": spans_json(s) }),
        Block::P(s) => json!({ "type": "p", "spans": spans_json(s) }),
        Block::Ul(items) => json!({ "type": "ul", "items": items.iter().map(|i| spans_json(i)).collect::<Vec<_>>() }),
        Block::Ol(items) => json!({ "type": "ol", "items": items.iter().map(|i| spans_json(i)).collect::<Vec<_>>() }),
    }).collect::<Vec<_>>())
}

/// Text → stored syntax with the special characters escaped.
pub fn escape_inline(t: &str) -> String { t.replace('\\', "\\\\").replace('*', "\\*").replace("__", "\\_\\_") }

// ───────────── {{variables}} (templates.ts) ─────────────

/// Every {{name}} match: (start byte, end byte, name). VAR_RE = /\{\{\s*([a-zA-Z][\w.]{0,40})\s*\}\}/g
fn var_matches(text: &str) -> Vec<(usize, usize, String)> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut k = 0;
    while k + 1 < b.len() {
        if b[k] == b'{' && b[k + 1] == b'{' {
            let mut j = k + 2;
            while j < b.len() && (b[j] as char).is_ascii_whitespace() { j += 1; }
            let start = j;
            if j < b.len() && b[j].is_ascii_alphabetic() {
                j += 1;
                while j < b.len() && j - start <= 40 && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') { j += 1; }
                let name_end = j;
                while j < b.len() && (b[j] as char).is_ascii_whitespace() { j += 1; }
                if j + 1 < b.len() && b[j] == b'}' && b[j + 1] == b'}' {
                    out.push((k, j + 2, text[start..name_end].to_string()));
                    k = j + 2;
                    continue;
                }
            }
        }
        k += 1;
    }
    out
}

/// Unique variable names in order of first appearance.
pub fn template_variables(text: &str) -> Vec<String> {
    let mut seen: Vec<String> = vec![];
    for (_, _, n) in var_matches(text) { if !seen.contains(&n) { seen.push(n); } }
    seen
}

/// Values can't add lines, headings or new placeholders to the document.
pub fn clean_value(v: &str) -> String {
    let mut out = String::new();
    let mut in_ctl = false;
    for ch in v.chars() {
        let ctl = (ch as u32) < 0x20 || ch == '\u{7f}' || ch == '\u{2028}' || ch == '\u{2029}';
        if ctl { if !in_ctl { out.push(' '); } in_ctl = true; } else { out.push(ch); in_ctl = false; }
    }
    out.replace("{{", "").replace("}}", "").trim().chars().take(500).collect()
}

/// Single pass: substituted values are never re-scanned for placeholders.
pub fn fill_variables(text: &str, values: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut last = 0;
    for (s, e, name) in var_matches(text) {
        out.push_str(&text[last..s]);
        match values.iter().find(|(k, v)| *k == name && !v.is_empty()) {
            Some((_, v)) => out.push_str(&clean_value(v)),
            None => out.push_str(&text[s..e]),
        }
        last = e;
    }
    out.push_str(&text[last..]);
    out
}

// ───────────── Terms (terms.ts) ─────────────

#[derive(Deserialize, Clone)]
pub struct Milestone { pub title: String, pub due: String, #[serde(rename = "feeCents")] pub fee_cents: i64 }
#[derive(Deserialize, Clone)]
pub struct Fixed { #[serde(rename = "priceCents")] pub price_cents: i64, pub deadline: String, pub split: i64, pub deliverables: String }
#[derive(Deserialize, Clone)]
pub struct Hourly { #[serde(rename = "rateCents")] pub rate_cents: i64, #[serde(rename = "estimateHours")] pub estimate_hours: Option<f64>, pub cap: String }
#[derive(Deserialize, Clone)]
pub struct Retainer { #[serde(rename = "feeCents")] pub fee_cents: i64, pub start: String, #[serde(rename = "hoursIncluded")] pub hours_included: Option<f64> }
#[derive(Deserialize, Clone)]
pub struct Common { #[serde(rename = "paymentTermsDays")] pub payment_terms_days: i64, pub currency: String }
#[derive(Deserialize, Clone)]
pub struct Terms { pub milestones: Option<Vec<Milestone>>, pub fixed: Option<Fixed>, pub hourly: Option<Hourly>, pub retainer: Option<Retainer>, pub common: Common }

pub const KINDS: [&str; 5] = ["MILESTONES", "FIXED", "HOURLY", "RETAINER", "LEGAL"];
pub fn kind_label(k: &str) -> &'static str {
    match k { "MILESTONES" => "Milestones", "FIXED" => "Fixed price", "HOURLY" => "Hourly", "RETAINER" => "Monthly retainer", _ => "Legal only" }
}
pub fn as_kind(k: Option<&str>) -> Option<&'static str> { k.and_then(|k| KINDS.iter().find(|x| **x == k).copied()) }

fn iso_ok(s: &str) -> bool {
    s.is_empty() || (s.len() == 10 && s.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() }))
}
const MAX_CENTS: i64 = 100_000_000_00;

/// TermsSchema.safeParse: invalid terms read as none (as in the Next app). Trims the fields zod trims.
pub fn parse_terms(raw: Option<&str>) -> Option<Terms> {
    let mut t: Terms = serde_json::from_str(raw?).ok()?;
    let cents = |c: i64| (0..=MAX_CENTS).contains(&c);
    if !(0..=365).contains(&t.common.payment_terms_days) || !["GBP", "EUR", "USD"].contains(&t.common.currency.as_str()) { return None; }
    if let Some(ms) = &mut t.milestones {
        if ms.len() > 30 { return None; }
        for m in ms.iter_mut() {
            m.title = m.title.trim().to_string();
            if m.title.is_empty() || m.title.chars().count() > 120 || !iso_ok(&m.due) || !cents(m.fee_cents) { return None; }
        }
    }
    if let Some(f) = &mut t.fixed {
        f.deliverables = f.deliverables.trim().to_string();
        if !cents(f.price_cents) || !iso_ok(&f.deadline) || !(0..=100).contains(&f.split) || f.deliverables.chars().count() > 300 { return None; }
    }
    if let Some(h) = &mut t.hourly {
        h.cap = h.cap.trim().to_string();
        if !cents(h.rate_cents) || h.estimate_hours.is_some_and(|e| !(0.0..=100_000.0).contains(&e)) || h.cap.chars().count() > 200 { return None; }
    }
    if let Some(r) = &t.retainer {
        if !cents(r.fee_cents) || !iso_ok(&r.start) || r.hours_included.is_some_and(|e| !(0.0..=1_000.0).contains(&e)) { return None; }
    }
    Some(t)
}

fn group(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}

/// Intl.NumberFormat("en-GB", currency) with 0 decimals for whole amounts, else 2.
pub fn money(cents: i64, currency: &str) -> String {
    let sym = match currency { "EUR" => "€", "USD" => "US$", _ => "£" };
    let sign = if cents < 0 { "-" } else { "" };
    let c = cents.abs();
    if c % 100 == 0 { format!("{sign}{sym}{}", group(c / 100)) } else { format!("{sign}{sym}{}.{:02}", group(c / 100), c % 100) }
}

const GB_MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec"];
/// "2026-09-05" → "5 Sept 2026" (en-GB, as Intl formats it).
pub fn fmt_due(iso: &str) -> String {
    if iso.is_empty() || !iso_ok(iso) { return String::new(); }
    match chrono::NaiveDate::parse_from_str(iso, "%Y-%m-%d") {
        Ok(d) => { use chrono::Datelike; format!("{} {} {}", d.day(), GB_MONTHS[d.month0() as usize], d.year()) }
        Err(_) => String::new(),
    }
}
fn js_num(h: f64) -> String { if h.fract() == 0.0 { format!("{}", h as i64) } else { format!("{h:.1}") } }
fn hours(h: f64) -> String { format!("{} h", js_num(h)) }
pub fn payable_text(days: i64) -> String { if days == 0 { "Invoices are payable on receipt.".into() } else { format!("Invoices are payable within {days} days.") } }
pub fn payment_terms_label(days: i64) -> String { if days == 0 { "On receipt of invoice".into() } else { format!("Within {days} days of invoice") } }
fn split_label(s: i64) -> String { if s == 0 { "All on delivery".into() } else if s == 100 { "All on signing".into() } else { format!("{s}% / {}%", 100 - s) } }
fn milestones_total(t: &Terms) -> i64 { t.milestones.iter().flatten().map(|m| m.fee_cents).sum() }

pub fn term_variables(kind: &str, t: &Terms) -> Vec<(String, String)> {
    let cur = t.common.currency.as_str();
    let mut v: Vec<(String, String)> = vec![("payment.days".into(), t.common.payment_terms_days.to_string()), ("currency".into(), cur.into())];
    let mut set = |k: &str, val: String| { if let Some(x) = v.iter_mut().find(|x| x.0 == k) { x.1 = val } else { v.push((k.into(), val)) } };
    match kind {
        "MILESTONES" => if let Some(ms) = &t.milestones {
            set("total", money(milestones_total(t), cur));
            for (i, m) in ms.iter().enumerate() {
                set(&format!("milestone{}.title", i + 1), m.title.clone());
                if !m.due.is_empty() { set(&format!("milestone{}.date", i + 1), fmt_due(&m.due)); }
                set(&format!("milestone{}.fee", i + 1), money(m.fee_cents, cur));
            }
        },
        "FIXED" => if let Some(f) = &t.fixed {
            set("price", money(f.price_cents, cur));
            set("total", money(f.price_cents, cur));
            if !f.deadline.is_empty() { set("deadline", fmt_due(&f.deadline)); }
            if !f.deliverables.is_empty() { set("scope", f.deliverables.clone()); }
        },
        "HOURLY" => if let Some(h) = &t.hourly {
            set("rate", format!("{} / h", money(h.rate_cents, cur)));
            if let Some(e) = h.estimate_hours { set("estimate", hours(e)); }
        },
        "RETAINER" => if let Some(r) = &t.retainer {
            set("fee", format!("{} / month", money(r.fee_cents, cur)));
            set("price", money(r.fee_cents, cur));
            if !r.start.is_empty() { set("start", fmt_due(&r.start)); }
            if let Some(h) = r.hours_included { set("estimate", hours(h)); }
        },
        _ => {}
    }
    v
}

pub struct Schedule { pub title: String, pub rows: Vec<[String; 3]>, pub note: String }

pub fn schedule_of(kind: &str, t: &Terms) -> Option<Schedule> {
    let cur = t.common.currency.as_str();
    let pay = payable_text(t.common.payment_terms_days);
    match kind {
        "MILESTONES" => {
            let ms = t.milestones.as_ref().filter(|m| !m.is_empty())?;
            Some(Schedule {
                title: "Services and milestones".into(),
                rows: ms.iter().enumerate().map(|(i, m)| [format!("{} · {}", i + 1, m.title), Some(fmt_due(&m.due)).filter(|s| !s.is_empty()).unwrap_or("On delivery".into()), money(m.fee_cents, cur)]).collect(),
                note: format!("Total {} + VAT. Each milestone is invoiced once when it's delivered. {pay}", money(milestones_total(t), cur)),
            })
        }
        "FIXED" => {
            let f = t.fixed.as_ref()?;
            let due = Some(fmt_due(&f.deadline)).filter(|s| !s.is_empty()).unwrap_or("On delivery".into());
            let first = ((f.price_cents * f.split) as f64 / 100.0).round() as i64;
            let mut rows = vec![[if f.deliverables.is_empty() { "Total price for the services".into() } else { format!("Total price: {}", f.deliverables) }, due.clone(), money(f.price_cents, cur)]];
            if f.split > 0 && f.split < 100 {
                rows.push(["Payment 1 · on signing".into(), "On signing".into(), money(first, cur)]);
                rows.push(["Payment 2 · on delivery".into(), due, money(f.price_cents - first, cur)]);
            } else if f.split == 100 {
                rows.push(["Payment · on signing".into(), "On signing".into(), money(f.price_cents, cur)]);
            } else {
                rows.push(["Payment · on delivery".into(), due, money(f.price_cents, cur)]);
            }
            let dl = if f.deadline.is_empty() { String::new() } else { format!("Deadline: {}. ", fmt_due(&f.deadline)) };
            Some(Schedule { title: "Price and deadline".into(), rows, note: format!("{dl}Prices exclude VAT. {pay}") })
        }
        "HOURLY" => {
            let h = t.hourly.as_ref()?;
            let mut rows = vec![["Hourly rate".into(), "Per hour worked".into(), format!("{} / h", money(h.rate_cents, cur))]];
            if let Some(e) = h.estimate_hours.filter(|e| *e > 0.0) { rows.push(["Estimate".into(), if h.cap.is_empty() { "Not a cap".into() } else { "Estimate".into() }, hours(e)]); }
            if !h.cap.is_empty() { rows.push(["Cap".into(), "Not exceeded without agreement".into(), h.cap.clone()]); }
            rows.push(["Invoiced every 2 weeks from approved timesheets".into(), "Every 2 weeks".into(), "—".into()]);
            Some(Schedule { title: "Rate and billing".into(), rows, note: format!("Hours come from approved timesheets in each pay period. Prices exclude VAT. {pay}") })
        }
        "RETAINER" => {
            let r = t.retainer.as_ref()?;
            let mut rows = vec![["Monthly retainer fee".into(), "Invoiced monthly in advance".into(), format!("{} / month", money(r.fee_cents, cur))]];
            if let Some(h) = r.hours_included.filter(|h| *h > 0.0) { rows.push(["Hours included".into(), "Per month".into(), hours(h)]); }
            rows.push(["First month".into(), if r.start.is_empty() { "From signing".into() } else { fmt_due(&r.start) }, money(r.fee_cents, cur)]);
            let st = if r.start.is_empty() { String::new() } else { format!("Starts {}. ", fmt_due(&r.start)) };
            Some(Schedule { title: "Monthly retainer".into(), rows, note: format!("{st}The fee is invoiced at the start of each month. Prices exclude VAT. {pay}") })
        }
        _ => None,
    }
}

/// Short lines for the contract page ("Key terms").
pub fn terms_summary(kind: Option<&str>, t: Option<&Terms>) -> Vec<(String, String)> {
    let Some(kind) = kind else { return vec![] };
    if kind == "LEGAL" { return vec![("Fees".into(), "No fees or schedule".into())]; }
    let Some(t) = t else { return vec![("Terms".into(), "Not set".into())] };
    let cur = t.common.currency.as_str();
    let mut out: Vec<(String, String)> = vec![];
    match kind {
        "MILESTONES" => if let Some(ms) = &t.milestones {
            out.push(("Milestones".into(), format!("{} · {} + VAT", ms.len(), money(milestones_total(t), cur))));
            if let Some(last) = ms.last().filter(|m| !m.due.is_empty()) { out.push(("Last milestone".into(), fmt_due(&last.due))); }
        },
        "FIXED" => if let Some(f) = &t.fixed {
            out.push(("Total price".into(), format!("{} + VAT", money(f.price_cents, cur))));
            if !f.deadline.is_empty() { out.push(("Deadline".into(), fmt_due(&f.deadline))); }
            out.push(("Paid".into(), format!("{}{}", split_label(f.split), if f.split > 0 && f.split < 100 { " · on signing / on delivery" } else { "" })));
        },
        "HOURLY" => if let Some(h) = &t.hourly {
            out.push(("Hourly rate".into(), format!("{} / h + VAT", money(h.rate_cents, cur))));
            if let Some(e) = h.estimate_hours { out.push(("Estimate".into(), hours(e))); }
            out.push(("Cap".into(), if h.cap.is_empty() { "No cap".into() } else { h.cap.clone() }));
        },
        "RETAINER" => if let Some(r) = &t.retainer {
            out.push(("Monthly fee".into(), format!("{} / month + VAT", money(r.fee_cents, cur))));
            if !r.start.is_empty() { out.push(("Starts".into(), fmt_due(&r.start))); }
            if let Some(h) = r.hours_included { out.push(("Hours included".into(), format!("{} / month", hours(h)))); }
        },
        _ => {}
    }
    out.push(("Payment terms".into(), payment_terms_label(t.common.payment_terms_days)));
    out
}

fn cell(s: &str) -> String { escape_inline(s.replace('|', "/").split_whitespace().collect::<Vec<_>>().join(" ").trim()) }

fn has_own_schedule(body: &str) -> bool {
    parse_rich_text(body).iter().any(|b| match b {
        Block::H1(s) | Block::H2(s) => {
            let t = span_text(s);
            let t = t.trim_start();
            // /^\s*(\d{1,3}[.)]\s*)?schedule\b/i
            let digits = t.bytes().take_while(|c| c.is_ascii_digit()).count();
            let rest = if (1..=3).contains(&digits) && matches!(t.as_bytes().get(digits), Some(b'.') | Some(b')')) { t[digits + 1..].trim_start() } else { t };
            rest.len() >= 8 && rest[..8].eq_ignore_ascii_case("schedule") && !rest[8..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
        }
        _ => false,
    })
}

/// contractDocument(): the text with the terms applied. `full` is what the signing page shows and the hash covers.
pub fn contract_document(kind: Option<&str>, terms: Option<&str>, body: &str) -> String {
    let (Some(kind), Some(t)) = (as_kind(kind), parse_terms(terms)) else { return body.to_string() };
    let filled = fill_variables(body, &term_variables(kind, &t));
    let Some(sch) = schedule_of(kind, &t) else { return filled };
    if has_own_schedule(&filled) { return filled; }
    let mut md = vec![format!("## Schedule 1 · {}", sch.title)];
    md.extend(sch.rows.iter().map(|r| format!("- {}", r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | "))));
    md.push(cell(&sch.note));
    format!("{}\n\n{}", filled.trim_end(), md.join("\n"))
}

// ───────────── Audit chain (signing/audit.ts) ─────────────

pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// eventHash: sha256 of prevHash|contractId|seq|action|actor|detail|ip|userAgent|createdAt.toISOString().
#[allow(clippy::too_many_arguments)]
pub fn event_hash(prev: &str, contract_id: &str, seq: i32, action: &str, actor: &str, detail: Option<&str>, ip: Option<&str>, ua: Option<&str>, created: chrono::NaiveDateTime) -> String {
    let line = [prev, contract_id, &seq.to_string(), action, actor, detail.unwrap_or(""), ip.unwrap_or(""), ua.unwrap_or(""), &created.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()].join("|");
    sha256_hex(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_marks() {
        let s = parse_inline("a **b** *i* __u__ \\* x*");
        assert_eq!(span_text(&s), "a b i u * x*");
        assert!(s.iter().any(|x| x.b && x.text == "b"));
        assert!(s.iter().any(|x| x.i && x.text == "i"));
        assert!(s.iter().any(|x| x.u && x.text == "u"));
    }
    #[test]
    fn money_and_dates() {
        assert_eq!(money(123456750, "GBP"), "£1,234,567.50");
        assert_eq!(money(120000, "USD"), "US$1,200");
        assert_eq!(fmt_due("2026-09-05"), "5 Sept 2026");
    }
    #[test]
    fn variables() {
        let v = vec![("a".to_string(), "X\n{{b}}".to_string())];
        assert_eq!(fill_variables("{{ a }} {{b}} {{1x}}", &v), "X b {{b}} {{1x}}");
        assert_eq!(template_variables("{{a}} {{ b.c }} {{a}}"), vec!["a", "b.c"]);
    }
}
