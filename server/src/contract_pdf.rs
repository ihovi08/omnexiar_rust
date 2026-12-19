//! Drawing a contract: src/lib/signing/render.ts (data and branding), pdf.ts (classic layout: logo header or page
//! template, and the certificate of completion) and simple-pdf.ts (the "Simple agreement" layout in Outfit).
//! The sealed PDF, "Preview PDF" on a draft and the signer's preview all come from `render`, so what a signer
//! previews is what gets sealed. Coordinates and sizes follow the Next app's renderer one for one.
use super::*;
use crate::contract_doc::{parse_rich_text, span_text, Block, Schedule, Span};
use crate::pdf_writer::{win_ansi, Font, Form, Img, Info, Pdf, Rgb, H, LOCKUP_PNG, W};

// Omnexiar palette (documents stay white for printing; Ink text, Electric Blue accents).
const BRAND: Rgb = Rgb::b(0x16, 0x76, 0xf4);
const DARK: Rgb = Rgb::b(0x0d, 0x0d, 0x0d);
const MUTED: Rgb = Rgb::b(0x4d, 0x4d, 0x4d);
const LINE: Rgb = Rgb::b(0xe0, 0xe0, 0xe0);
const HIGHLIGHT: Rgb = Rgb::b(0xe8, 0xf0, 0xfe);
const WHITE: Rgb = Rgb::b(0xff, 0xff, 0xff);
/// Page template: contract text stays inside these margins so it clears the template's header and footer.
const LETTERHEAD_TOP: f64 = 130.0;
const LETTERHEAD_BOTTOM: f64 = 90.0;
const LEGAL_NAME: &str = "ROMBI PIXEL LTD";
const LEGAL_NUMBER: &str = "15947340";
const LEGAL_ADDRESS: [&str; 2] = ["Suite A, 82 James Carter Road", "Bury St. Edmunds, IP28 7DE"];

pub(crate) struct PdfSigner {
    name: String, email: String, order: i32, status: String, signature_data: Option<String>, signature_type: Option<String>,
    signed_at: Option<NaiveDateTime>, consent_at: Option<NaiveDateTime>, auth_method: Option<String>, auth_at: Option<NaiveDateTime>,
    ip: Option<String>, user_agent: Option<String>, org: Option<String>, team: bool, title: Option<String>,
}
pub(crate) struct PdfEvent { seq: i32, action: String, actor: String, detail: Option<String>, ip: Option<String>, created_at: NaiveDateTime, hash: String }
struct Doc { id: String, title: String, body: String, document_hash: Option<String>, created_at: NaiveDateTime, completed_at: Option<NaiveDateTime>, by_name: String, by_email: String }

/// What the certificate of completion states about the seal (empty on a draft preview).
#[derive(Default)]
pub(crate) struct SealInfo { pub verify_url: String, pub fingerprint: String, pub chain_head: String }
/// The signer's Preview step: their adopted signature drawn as "Signing now", no certificate, layout recorded.
pub(crate) struct PreviewOf { pub signer_email: String, pub signature_data: String, pub at: NaiveDateTime }

pub(crate) struct Rendered { pub doc: lopdf::Document, pub pages: Vec<lopdf::ObjectId>, pub layout: Option<Value> }

// ───────────── Dates (en-GB, UTC, like Intl.DateTimeFormat in Node) ─────────────

const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec"];
const MONTH: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
fn iso_utc(d: Option<NaiveDateTime>) -> String { d.map(|d| format!("{} UTC", d.format("%Y-%m-%d %H:%M:%S"))).unwrap_or("-".into()) }
fn day(d: NaiveDateTime) -> String { use chrono::Datelike; format!("{} {} {}", d.day(), MON[d.month0() as usize], d.year()) }
fn day_long(d: NaiveDateTime) -> String { use chrono::Datelike; format!("{} {} {}", d.day(), MONTH[d.month0() as usize], d.year()) }
fn day_time(d: NaiveDateTime) -> String { format!("{}, {} UTC", day(d), d.format("%H:%M")) }

/// JavaScript's split(/\s+/): runs of whitespace separate words; leading/trailing whitespace gives empty words.
fn split_ws(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut in_ws = false;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            if !in_ws { out.push(&s[start..i]); in_ws = true; }
        } else if in_ws { start = i; in_ws = false; }
    }
    out.push(if in_ws { "" } else { &s[start..] });
    out
}
/// split(/(\s+)/) without the empty pieces: words and whitespace runs, in order.
fn split_keep(s: &str) -> Vec<(&str, bool)> {
    let mut out = vec![];
    let mut start = 0;
    let mut cur: Option<bool> = None;
    for (i, c) in s.char_indices() {
        let ws = c.is_whitespace();
        if cur.is_some_and(|w| w != ws) { out.push((&s[start..i], cur.unwrap())); start = i; }
        cur = Some(ws);
    }
    if let Some(w) = cur { out.push((&s[start..], w)); }
    out
}
fn take(s: &str, n: usize) -> String { s.chars().take(n).collect() }
fn b64(data: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    data.strip_prefix("data:image/png;base64,").and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
}

/// Wraps text to a width, hard-breaking words that don't fit on a line (both layouts' wrap()).
fn wrap_with(p: &mut Pdf, text: &str, font: Font, size: f64, width: f64, keep_blank: bool) -> Vec<String> {
    let mut out = vec![];
    for para in text.split('\n') {
        if keep_blank && para.trim().is_empty() { out.push(String::new()); continue; }
        let mut line = String::new();
        let words: Vec<&str> = if keep_blank { split_ws(para) } else { para.split_whitespace().collect() };
        for word in words {
            let t = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if p.width(font, &t, size) <= width { line = t; continue; }
            if !line.is_empty() { out.push(line.clone()); }
            let mut w: Vec<char> = word.chars().collect();
            while p.width(font, &w.iter().collect::<String>(), size) > width && (keep_blank || w.len() > 1) && !w.is_empty() {
                let mut i = w.len();
                while i > 1 && p.width(font, &w[..i].iter().collect::<String>(), size) > width { i -= 1; }
                out.push(w[..i].iter().collect());
                w = w[i..].to_vec();
            }
            line = w.iter().collect();
        }
        out.push(line);
    }
    out
}

fn rect_json(page: usize, x: f64, y: f64, w: f64, h: f64, current: Option<bool>) -> Value {
    let mut v = json!({ "page": page, "x": x, "y": y, "w": w, "h": h });
    if let Some(c) = current { v["current"] = json!(c); }
    v
}

// ───────────── Classic layout (pdf.ts) ─────────────

enum Header { Letterhead(Vec<Form>), Logo { company: String, logo: Option<Img> }, Plain }

struct Classic { p: Pdf, page: usize, y: f64, top: f64, bottom: f64, header: Header, footer: String }
const M: f64 = 56.0;

impl Classic {
    fn new(p: Pdf, footer: String, header: Header) -> Classic { Classic { p, page: 0, y: 0.0, top: 0.0, bottom: 60.0, header, footer } }

    fn new_page(&mut self) {
        let letterhead = matches!(self.header, Header::Letterhead(_));
        self.page = self.p.add_page(letterhead);
        let n = self.p.page_count();
        let footer = win_ansi(&self.footer);
        if let Header::Letterhead(pages) = &self.header {
            // The page template as the background: its page 1 behind the first page, its page 2 (if any) behind the rest.
            let f = pages[if n > 1 && pages.len() > 1 { 1 } else { 0 }].clone();
            self.p.form(self.page, &f, 0.0, 0.0, W, H);
            self.top = H - LETTERHEAD_TOP;
            self.bottom = LETTERHEAD_BOTTOM;
            self.p.text(self.page, &footer, M, 14.0, 6.0, Font::Mono, MUTED);
            self.p.text(self.page, &format!("Page {n}"), W - M - 30.0, 14.0, 6.0, Font::Helv, MUTED);
        } else {
            if matches!(self.header, Header::Logo { .. }) { self.brand_header(); }
            self.top = H - 108.0;
            self.bottom = 60.0;
            self.p.text(self.page, &footer, M, 28.0, 7.0, Font::Mono, MUTED);
            self.p.text(self.page, &format!("Page {n}"), W - M - 30.0, 28.0, 7.0, Font::Helv, MUTED);
        }
        self.y = self.top;
    }

    /// Company logo (or initials) and name, Electric Blue rule.
    fn brand_header(&mut self) {
        let Header::Logo { company, logo } = &self.header else { return };
        let (company, logo) = (company.clone(), logo.clone());
        let (box_h, top) = (28.0, H - 40.0);
        let mut x = M;
        if let Some(l) = &logo {
            let s = (box_h / l.height).min(140.0 / l.width);
            self.p.image(self.page, l, x, top - l.height * s, l.width * s, l.height * s);
            x += l.width * s + 10.0;
        } else {
            let initials: String = win_ansi(&company).split_whitespace()
                .filter(|w| !["ltd", "limited", "llc", "inc", "plc", "gmbh"].contains(&w.to_lowercase().trim_end_matches(['.', ',']).as_ref()))
                .take(2).filter_map(|w| w.chars().next()).flat_map(|c| c.to_uppercase()).collect();
            let initials = if initials.is_empty() { "?".to_string() } else { initials };
            self.p.rect(self.page, x, top - box_h, box_h, box_h, BRAND);
            let tw = self.p.width(Font::HelvB, &initials, 10.0);
            self.p.text(self.page, &initials, x + (box_h - tw) / 2.0, top - box_h / 2.0 - 3.5, 10.0, Font::HelvB, WHITE);
            x += box_h + 10.0;
        }
        self.p.text(self.page, &take(&win_ansi(&company), 80), x, top - box_h / 2.0 - 3.5, 10.0, Font::HelvB, DARK);
        self.p.line(self.page, M, H - 80.0, W - M, H - 80.0, 1.0, BRAND);
    }

    fn ensure(&mut self, h: f64) { if self.y - h < self.bottom { self.new_page(); } }
    fn wrap(&mut self, text: &str, font: Font, size: f64, width: f64) -> Vec<String> { wrap_with(&mut self.p, &win_ansi(text), font, size, width, true) }

    fn text(&mut self, t: &str, size: f64, font: Font, color: Rgb, gap: f64) {
        let width = W - M - M;
        for line in self.wrap(t, font, size, width) {
            self.ensure(size * 1.5);
            self.p.text(self.page, &line, M, self.y, size, font, color);
            self.y -= size * 1.45;
        }
        self.y -= gap;
    }

    /// Rich text: words keep their span's bold / italic / underline; wraps across lines and pages.
    fn rich(&mut self, spans: &[Span], size: f64, x0: f64, gap: f64, bullet: Option<&str>, all_bold: bool) {
        let width = W - M - x0;
        struct Wd { t: String, f: Font, u: bool, space: bool }
        let mut words: Vec<Wd> = vec![];
        for s in spans {
            let b = s.b || all_bold;
            let f = if b && s.i { Font::HelvBI } else if b { Font::HelvB } else if s.i { Font::HelvI } else { Font::Helv };
            for (part, ws) in split_keep(&win_ansi(&s.text)) {
                if ws { if let Some(l) = words.last_mut() { l.space = true; } continue; }
                words.push(Wd { t: part.to_string(), f, u: s.u, space: false });
            }
        }
        if words.is_empty() { return; }
        let mut line: Vec<Wd> = vec![];
        let mut w = 0.0;
        let mut first = true;
        let flush = |me: &mut Classic, line: &mut Vec<Wd>, first: &mut bool| {
            me.ensure(size * 1.5);
            if *first { if let Some(b) = bullet { me.p.text(me.page, b, x0 - size * 1.4, me.y, size, Font::Helv, DARK); } }
            let mut cx = x0;
            for k in 0..line.len() {
                let wd = &line[k];
                let ww = me.p.width(wd.f, &wd.t, size);
                me.p.text(me.page, &wd.t, cx, me.y, size, wd.f, DARK);
                let gap_w = if wd.space && k < line.len() - 1 { me.p.width(wd.f, " ", size) } else { 0.0 };
                if wd.u {
                    let next_u = line.get(k + 1).is_some_and(|n| n.u);
                    me.p.line(me.page, cx, me.y - 1.5, cx + ww + if next_u { gap_w } else { 0.0 }, me.y - 1.5, 0.5, DARK);
                }
                cx += ww + gap_w;
            }
            me.y -= size * 1.45;
            line.clear();
            *first = false;
        };
        for wd in words {
            let ww = self.p.width(wd.f, &wd.t, size);
            let lead = match line.last() { Some(l) if l.space => self.p.width(l.f, " ", size), _ => 0.0 };
            if !line.is_empty() && w + lead + ww > width { flush(self, &mut line, &mut first); w = 0.0; }
            w += if line.is_empty() { 0.0 } else { lead } + ww;
            line.push(wd);
        }
        if !line.is_empty() { flush(self, &mut line, &mut first); }
        self.y -= gap;
    }

    fn rule(&mut self) {
        self.ensure(12.0);
        self.p.line(self.page, M, self.y, W - M, self.y, 0.5, LINE);
        self.y -= 12.0;
    }

    fn kv(&mut self, k: &str, v: &str) {
        self.ensure(14.0);
        self.p.text(self.page, &win_ansi(k), M, self.y, 8.0, Font::HelvB, MUTED);
        let lines = self.wrap(v, Font::Mono, 8.0, W - M * 2.0 - 130.0);
        for (i, l) in lines.iter().enumerate() {
            if i > 0 { self.y -= 11.0; self.ensure(11.0); }
            self.p.text(self.page, l, M + 130.0, self.y, 8.0, Font::Mono, DARK);
        }
        self.y -= 13.0;
    }

    /// The certificate of completion, on the current page (used by both layouts).
    fn certificate(&mut self, c: &Doc, signers: &[PdfSigner], events: &[PdfEvent], seal: &SealInfo) {
        if let Ok(lockup) = self.p.embed_png(LOCKUP_PNG, None) {
            let (lh, lw) = (16.0, lockup.width / lockup.height * 16.0);
            self.p.image(self.page, &lockup, M, H - 46.0, lw, lh);
        }
        self.p.line(self.page, M, H - 56.0, W - M, H - 56.0, 0.5, LINE);
        self.y = H - 84.0;
        self.text("Certificate of Completion", 16.0, Font::HelvB, DARK, 2.0);
        self.text("This certificate forms part of the document. The whole file is sealed with a PAdES digital signature; any change to it invalidates the seal.", 8.0, Font::Helv, MUTED, 8.0);
        self.kv("Envelope ID", &c.id);
        self.kv("Document", &c.title);
        self.kv("Document SHA-256", c.document_hash.as_deref().unwrap_or("-"));
        self.kv("Originator", &format!("{} <{}>", c.by_name, c.by_email));
        self.kv("Created", &iso_utc(Some(c.created_at)));
        self.kv("Completed", &iso_utc(c.completed_at));
        self.kv("Seal certificate SHA-256", &seal.fingerprint);
        self.kv("Audit chain head", &seal.chain_head);
        self.kv("Verify", &seal.verify_url);
        self.rule();
        self.text("Signers", 11.0, Font::HelvB, DARK, 4.0);
        for s in signers {
            self.kv(&s.name, &format!(
                "{}\nAuthenticated: {} at {}\nConsented to electronic records & signatures: {}\nSigned ({}): {} from IP {}\nUser agent: {}",
                s.email, s.auth_method.as_deref().unwrap_or("-"), iso_utc(s.auth_at), iso_utc(s.consent_at),
                s.signature_type.as_deref().unwrap_or("-"), iso_utc(s.signed_at), s.ip.as_deref().unwrap_or("-"), s.user_agent.as_deref().unwrap_or("-"),
            ));
            self.y -= 4.0;
        }
        self.rule();
        self.text("Audit trail (SHA-256 hash chain)", 11.0, Font::HelvB, DARK, 4.0);
        for e in events {
            self.kv(&format!("#{} {}", e.seq, e.action), &format!("{} | {}{}{}\nhash {}", iso_utc(Some(e.created_at)), e.actor,
                e.detail.as_ref().map(|d| format!(" | {d}")).unwrap_or_default(), e.ip.as_ref().map(|i| format!(" | IP {i}")).unwrap_or_default(), e.hash));
        }
        self.y -= 6.0;
        self.text("Electronic signatures in this document are made under the UK Electronic Communications Act 2000, EU eIDAS Regulation (EU) No 910/2014, and the US ESIGN Act / UETA. Each signer consented to use electronic records and signatures, was identified by the method shown, and showed intent to sign by an affirmative action.", 7.0, Font::Helv, MUTED, 0.0);
    }
}

fn footer_of(c: &Doc) -> String {
    format!("Envelope {} | Document SHA-256 {}...", c.id, c.document_hash.as_deref().map(|h| take(h, 32)).unwrap_or_default())
}

fn build_classic(c: &Doc, signers: &[PdfSigner], events: &[PdfEvent], seal: &SealInfo, company: &str, logo: Option<Vec<u8>>, letterhead: Option<Vec<u8>>, preview: Option<&PreviewOf>) -> (Pdf, Option<Value>) {
    let mut p = Pdf::new(preview.is_some());
    let mut header = Header::Logo { company: company.to_string(), logo: None };
    if let Some(bytes) = letterhead {
        match p.embed_pdf_pages(&bytes) {
            Ok(pages) => header = Header::Letterhead(pages),
            Err(e) => eprintln!("[contract-pdf] page template unreadable, using the plain header: {e}"),
        }
    }
    if let (Header::Logo { logo: slot, .. }, Some(bytes)) = (&mut header, logo) {
        use base64::Engine;
        let src = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
        match p.embed_png(&bytes, Some(src)) { Ok(img) => *slot = Some(img), Err(e) => eprintln!("[contract-pdf] logo unreadable, using initials: {e}") }
    }
    let logo_header = matches!(header, Header::Logo { .. });
    let mut w = Classic::new(p, footer_of(c), header);
    w.new_page();

    // Contract body: the same rich text the signers read on screen.
    w.text(&c.title, 18.0, Font::HelvB, DARK, 4.0);
    w.text(&format!("Prepared by {} on {}", c.by_name, iso_utc(Some(c.created_at))), 8.0, Font::Helv, MUTED, 10.0);
    for b in parse_rich_text(&c.body) {
        match &b {
            Block::H1(s) => { w.y -= 4.0; w.rich(s, 13.0, M, 4.0, None, true); }
            Block::H2(s) => { w.y -= 3.0; w.rich(s, 11.0, M, 3.0, None, true); }
            Block::P(s) => w.rich(s, 10.0, M, 4.0, None, false),
            Block::Ul(items) | Block::Ol(items) => {
                let ol = matches!(b, Block::Ol(_));
                for (k, it) in items.iter().enumerate() {
                    let bullet = if ol { format!("{}.", k + 1) } else { "-".into() };
                    w.rich(it, 10.0, M + 16.0, 2.0, Some(&bullet), false);
                }
                w.y -= 2.0;
            }
        }
    }

    // Signature blocks: two per row, signature over the line, name · organisation, status.
    w.y -= 10.0;
    w.ensure(140.0);
    let sig_page = w.p.page_count() - 1;
    let sig_top = w.y + 12.0;
    w.text("Signatures", 11.0, Font::HelvB, DARK, 8.0);
    let col_w = (W - M * 2.0 - 24.0) / 2.0;
    let mut ordered: Vec<&PdfSigner> = signers.iter().collect();
    ordered.sort_by_key(|s| s.order);
    let mut blocks: Vec<(usize, f64, f64, f64, f64, bool)> = vec![];
    for pair in ordered.chunks(2) {
        w.ensure(100.0);
        let top = w.y + 6.0;
        for (col, s) in pair.iter().enumerate() {
            let x = M + col as f64 * (col_w + 24.0);
            let current = preview.is_some_and(|pv| pv.signer_email.eq_ignore_ascii_case(&s.email));
            let data = if current { preview.map(|pv| pv.signature_data.clone()) } else { s.signature_data.clone() };
            if current { w.p.rect(w.page, x, top - 54.0, col_w, 54.0, HIGHLIGHT); }
            if let Some(bytes) = data.as_deref().and_then(b64) {
                let src = w.p.recording().then(|| data.clone().unwrap());
                if let Ok(png) = w.p.embed_png(&bytes, src) {
                    let scale = ((col_w - 16.0) / png.width).min(46.0 / png.height);
                    w.p.image(w.page, &png, x + 8.0, top - 50.0, png.width * scale, png.height * scale);
                }
            }
            w.p.line(w.page, x, top - 56.0, x + col_w, top - 56.0, 0.7, MUTED);
            let label_src = match &s.org { Some(o) => format!("{} · {o}", s.name), None => s.name.clone() };
            let label = w.wrap(&label_src, Font::HelvB, 8.5, col_w).into_iter().next().unwrap_or_default();
            w.p.text(w.page, &label, x, top - 68.0, 8.5, Font::HelvB, DARK);
            let status = if current { format!("Signing now · {}", day(preview.unwrap().at)) }
                else if let Some(t) = s.signed_at { format!("Signed {}", day_time(t)) }
                else if s.status == "DECLINED" { "Declined".into() } else { "Awaiting signature".into() };
            w.p.text(w.page, &win_ansi(&status), x, top - 80.0, 8.0, Font::Helv, MUTED);
            blocks.push((w.p.page_count() - 1, x, top - 88.0, col_w, 94.0, current));
        }
        w.y = top - 100.0;
    }
    w.text("Sealed with a tamper-evident certificate after the last signature.", 8.0, Font::Helv, MUTED, 0.0);

    if preview.is_some() {
        let first = blocks.iter().map(|b| b.0).chain([sig_page]).min().unwrap();
        let page_count = w.p.page_count();
        let pages: Vec<Value> = w.p.rec.take().unwrap_or_default().into_iter().skip(first).map(|r| json!({ "ops": r.ops, "letterhead": r.letterhead })).collect();
        let layout = json!({
            "W": W, "H": H, "M": M, "pageCount": page_count, "firstPage": first + 1, "pages": pages,
            "header": if logo_header { rect_json(0, M, H - 84.0, col_w, 48.0, None) } else { Value::Null },
            "heading": rect_json(sig_page - first, M, sig_top - 18.0, col_w, 20.0, None),
            "blocks": blocks.iter().map(|b| rect_json(b.0 - first, b.1, b.2, b.3, b.4, Some(b.5))).collect::<Vec<_>>(),
        });
        return (w.p, Some(layout));
    }

    // Certificate of completion (sealed document only).
    w.header = Header::Plain;
    w.new_page();
    w.certificate(c, signers, events, seal);
    (w.p, None)
}

// ───────────── Simple agreement layout (simple-pdf.ts) ─────────────

const SM: f64 = 60.0;
const IND: f64 = 30.0;
/// Characters Outfit doesn't draw well are normalised; everything else is kept (™, £, € and accents included).
fn clean(s: &str) -> String {
    s.chars().filter_map(|c| match c {
        '\t' => Some("    ".to_string()), '\u{a0}' | '\u{2007}' | '\u{202f}' => Some(" ".into()),
        '\u{200b}'..='\u{200d}' | '\u{feff}' => None, c => Some(c.to_string()),
    }).collect()
}

struct Pal { brand: Rgb, navy: Rgb, body: Rgb, soft: Rgb, line: Rgb }
struct Party { name: String, lines: Vec<String> }

struct Simple { p: Pdf, page: usize, y: f64, pal: Pal, logo: Option<Img>, brand_name: String, title: String, reference: String }

impl Simple {
    fn new_page(&mut self) {
        self.page = self.p.add_page(false);
        // Header: logo (or the name) left; document title and reference right. No rule under it.
        let top = H - 52.0;
        if let Some(l) = self.logo.clone() {
            let s = (20.0 / l.height).min(150.0 / l.width);
            self.p.image(self.page, &l, SM, top - l.height * s, l.width * s, l.height * s);
        } else {
            let n = clean(&self.brand_name);
            self.p.text(self.page, &n, SM, top - 15.0, 13.0, Font::OutB, self.pal.navy);
        }
        let t = clean(&self.title);
        let tw = self.p.width(Font::OutS, &t, 7.0);
        self.p.text(self.page, &t, W - SM - tw, top - 6.0, 7.0, Font::OutS, self.pal.navy);
        let r = self.reference.clone();
        let rw = self.p.width(Font::OutR, &r, 7.0);
        self.p.text(self.page, &r, W - SM - rw, top - 16.0, 7.0, Font::OutR, self.pal.body);
        self.y = H - 110.0;
    }
    fn ensure(&mut self, h: f64) { if self.y - h < 70.0 { self.new_page(); } }
    fn wrap(&mut self, text: &str, font: Font, size: f64, width: f64) -> Vec<String> { wrap_with(&mut self.p, &clean(text), font, size, width, false) }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, t: &str, x: f64, size: f64, font: Font, color: Rgb, lh: f64, gap: f64) {
        let width = W - SM - x;
        for line in self.wrap(t, font, size, width) {
            self.ensure(size * lh);
            self.p.text(self.page, &line, x, self.y - size, size, font, color);
            self.y -= size * lh;
        }
        self.y -= gap;
    }

    /// Rich spans (bold kept; italic/underline drawn plain — no lines on the paper).
    fn rich(&mut self, spans: &[Span], x: f64, size: f64, gap: f64, bullet: Option<&str>) {
        let mut words: Vec<(String, Font, bool)> = vec![];
        for s in spans {
            for (part, ws) in split_keep(&clean(&s.text)) {
                if ws { if let Some(l) = words.last_mut() { l.2 = true; } continue; }
                words.push((part.to_string(), if s.b { Font::OutS } else { Font::OutR }, false));
            }
        }
        if words.is_empty() { return; }
        let width = W - SM - x;
        let sp = self.p.width(Font::OutR, " ", size);
        let mut line: Vec<(String, Font, bool)> = vec![];
        let mut w = 0.0;
        let mut first = true;
        let flush = |me: &mut Simple, line: &mut Vec<(String, Font, bool)>, first: &mut bool| {
            me.ensure(size * 1.6);
            if *first { if let Some(b) = bullet { let c = me.pal.body; me.p.text(me.page, b, x - 10.0, me.y - size, size, Font::OutR, c); } }
            let mut cx = x;
            for k in 0..line.len() {
                let (t, f, space) = line[k].clone();
                let color = if f == Font::OutS { me.pal.navy } else { me.pal.body };
                me.p.text(me.page, &t, cx, me.y - size, size, f, color);
                cx += me.p.width(f, &t, size) + if space && k < line.len() - 1 { sp } else { 0.0 };
            }
            me.y -= size * 1.6;
            line.clear();
            *first = false;
        };
        for wd in words {
            let ww = self.p.width(wd.1, &wd.0, size);
            let lead = if line.last().is_some_and(|l| l.2) { sp } else { 0.0 };
            if !line.is_empty() && w + lead + ww > width { flush(self, &mut line, &mut first); w = 0.0; }
            w += if line.is_empty() { 0.0 } else { lead } + ww;
            line.push(wd);
        }
        if !line.is_empty() { flush(self, &mut line, &mut first); }
        self.y -= gap;
    }

    fn soft(&mut self, x: f64, y: f64, w: f64, h: f64, fill: Option<Rgb>) { let f = fill.unwrap_or(self.pal.soft); self.p.round_rect(self.page, x, y, w, h, f); }

    /// A list or paragraph block of a section.
    fn block(&mut self, b: &Block, x: f64, size: f64, list_gap: f64, gap: f64, numbered_lists: bool) {
        match b {
            Block::Ul(items) | Block::Ol(items) => {
                let ol = matches!(b, Block::Ol(_)) && numbered_lists;
                for (j, it) in items.iter().enumerate() {
                    let bullet = if ol { format!("{}.", j + 1) } else { "•".into() };
                    self.rich(it, x + 10.0, size, list_gap, Some(&bullet));
                }
            }
            Block::H1(s) | Block::H2(s) | Block::P(s) => self.rich(s, x, size, gap, None),
        }
    }
}

struct Section { title: String, blocks: Vec<Block> }

/// Splits the body: title, intro paragraphs, numbered clauses, and the schedule ("## Schedule …" onwards).
fn sections(body: &str) -> (Option<String>, Vec<Block>, Vec<Section>, Vec<Section>) {
    let mut blocks = parse_rich_text(body);
    let title = match blocks.first() { Some(Block::H1(s)) => { let t = span_text(s); blocks.remove(0); Some(t) } _ => None };
    let (mut intro, mut clauses, mut schedule): (Vec<Block>, Vec<Section>, Vec<Section>) = (vec![], vec![], vec![]);
    let mut in_schedule = false;
    let mut cur_is_schedule: Option<bool> = None;
    for b in blocks {
        match &b {
            Block::H1(s) | Block::H2(s) => {
                let raw = span_text(s);
                let t = raw.trim_start();
                let digits = t.bytes().take_while(|c| c.is_ascii_digit()).count();
                let t = if (1..=3).contains(&digits) && matches!(t.as_bytes().get(digits), Some(b'.') | Some(b')')) { &t[digits + 1..] } else { t };
                let t = t.trim().to_string();
                in_schedule = in_schedule || (t.len() >= 8 && t[..8].eq_ignore_ascii_case("schedule") && !t[8..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_'));
                let sec = Section { title: t, blocks: vec![] };
                if in_schedule { schedule.push(sec) } else { clauses.push(sec) }
                cur_is_schedule = Some(in_schedule);
            }
            _ => match cur_is_schedule {
                Some(true) => schedule.last_mut().unwrap().blocks.push(b),
                Some(false) => clauses.last_mut().unwrap().blocks.push(b),
                None => intro.push(b),
            },
        }
    }
    (title, intro, clauses, schedule)
}

/// "Schedule 1 · Services" → "Services" (/^schedule\s*\d*\s*[·:–—-]?\s*/i).
fn strip_schedule(t: &str) -> String {
    let mut s = t;
    if s.len() >= 8 && s[..8].eq_ignore_ascii_case("schedule") { s = &s[8..]; } else { return t.to_string(); }
    s = s.trim_start();
    s = s.trim_start_matches(|c: char| c.is_ascii_digit());
    s = s.trim_start();
    if let Some(c) = s.chars().next().filter(|c| ['·', ':', '–', '—', '-'].contains(c)) { s = &s[c.len_utf8()..]; }
    let s = s.trim_start();
    if s.is_empty() { t.to_string() } else { s.to_string() }
}

struct Part { title: String, head: [String; 3], rows: Vec<Vec<String>>, numbered: bool, rest: Vec<Block>, note: Option<String> }

#[allow(clippy::too_many_arguments)]
fn build_simple(c: &Doc, signers: &[PdfSigner], events: &[PdfEvent], seal: &SealInfo, trading: &Brand, logo_png: Option<Vec<u8>>, client: &Party, schedule: Option<Schedule>, preview: Option<&PreviewOf>) -> (Pdf, Option<Value>) {
    let k = &trading.colors;
    let pal = Pal { brand: Rgb::hex(&k.brand), navy: Rgb::hex(&k.navy), body: Rgb::hex(&k.body), soft: Rgb::hex(&k.soft), line: Rgb::hex(&k.line) };
    let mut p = Pdf::new(preview.is_some());
    let mut logo = None;
    if let Some(bytes) = &logo_png {
        use base64::Engine;
        let src = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
        match p.embed_png(bytes, Some(src)) { Ok(i) => logo = Some(i), Err(e) => eprintln!("[simple-pdf] logo unreadable, using the name: {e}") }
    }
    let (sec_title, intro, clauses, sched) = sections(&c.body);
    let doc_title = sec_title.filter(|t| !t.is_empty()).unwrap_or_else(|| c.title.clone());
    let reference = format!("Ref. CT-{}-{}", c.created_at.format("%Y"), c.id.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<String>().to_uppercase());
    let brand_name = if trading.id.is_some() { trading.name.clone() } else { LEGAL_NAME.to_string() };
    let mut s = Simple { p, page: 0, y: 0.0, pal, logo, brand_name, title: doc_title.clone(), reference };
    s.new_page();

    // Title and date.
    let navy = s.pal.navy;
    let body = s.pal.body;
    s.text(&doc_title, SM, 22.0, Font::OutB, navy, 1.25, 2.0);
    s.text(&format!("Dated {}", day_long(c.created_at)), SM, 8.0, Font::OutR, body, 1.6, 20.0);

    // Provider and client panels (soft fills, no labels in caps).
    let provider = if trading.kind == "TRADING" {
        Party { name: trading.name.clone(), lines: vec![format!("A trading name of {LEGAL_NAME}"), format!("Co. No. {LEGAL_NUMBER} · {}", LEGAL_ADDRESS[0]), LEGAL_ADDRESS[1].into()] }
    } else {
        let legal = trading.kind == "LEGAL";
        let mut lines = if legal { vec![LEGAL_NAME.to_string()] } else { vec![] };
        lines.push(format!("Co. No. {LEGAL_NUMBER}"));
        lines.extend(LEGAL_ADDRESS.iter().map(|l| l.to_string()));
        Party { name: if legal { trading.name.clone() } else { format!("{LEGAL_NAME}.") }, lines }
    };
    let col_w = (W - SM * 2.0 - 24.0) / 2.0;
    let top = s.y;
    let mut lines_of = |s: &mut Simple, pt: &Party| pt.lines.iter().take(4).map(|l| s.wrap(l, Font::OutR, 7.5, col_w - 24.0).len().min(2)).sum::<usize>();
    let (a, b) = (lines_of(&mut s, &provider), lines_of(&mut s, client));
    let panel_h = 14.0 + 16.0 + 17.0 + a.max(b) as f64 * 11.5 + 12.0;
    s.soft(SM, top - panel_h, col_w, panel_h, None);
    s.soft(SM + col_w + 24.0, top - panel_h, col_w, panel_h, None);
    for (x, label, party) in [(SM, "Provider", &provider), (SM + col_w + 24.0, "Client", client)] {
        let mut y = top - 14.0;
        s.p.text(s.page, label, x + 12.0, y - 6.0, 6.5, Font::OutM, body);
        y -= 16.0;
        s.p.text(s.page, &take(&clean(&party.name), 60), x + 12.0, y - 9.0, 9.5, Font::OutS, navy);
        y -= 17.0;
        for l in party.lines.iter().take(4) {
            for wl in s.wrap(l, Font::OutR, 7.5, col_w - 24.0).into_iter().take(2) {
                s.p.text(s.page, &wl, x + 12.0, y - 7.5, 7.5, Font::OutR, body);
                y -= 11.5;
            }
        }
    }
    s.y = top - panel_h - 26.0;

    for b in &intro {
        match b { Block::Ul(_) | Block::Ol(_) => s.block(b, SM, 8.0, 2.0, 6.0, false), _ => s.block(b, SM, 8.0, 2.0, 6.0, false) }
    }

    // Numbered clauses.
    let brand = s.pal.brand;
    for (i, cl) in clauses.iter().enumerate() {
        s.ensure(40.0);
        s.p.text(s.page, &format!("{:02}", i + 1), SM, s.y - 8.5, 8.0, Font::OutS, brand);
        s.text(&cl.title, SM + IND, 8.5, Font::OutS, navy, 1.5, 3.0);
        for b in &cl.blocks { s.block(b, SM + IND, 7.5, 1.0, 3.0, true); }
        s.y -= 10.0;
    }

    // Schedule (new page): the text's own "## Schedule …" sections, or the table made from the contract type's terms.
    let mut parts: Vec<Part> = sched.into_iter().map(|part| {
        let mut rows = vec![];
        let mut rest = vec![];
        for b in part.blocks {
            match &b {
                Block::Ul(items) | Block::Ol(items) if items.iter().any(|it| span_text(it).contains('|')) => {
                    for it in items { rows.push(span_text(it).split('|').map(|x| x.trim().to_string()).collect()); }
                }
                _ => rest.push(b),
            }
        }
        Part { title: strip_schedule(&part.title), head: ["Milestone".into(), "Delivered".into(), "Fee".into()], rows, numbered: true, rest, note: None }
    }).collect();
    if let Some(sc) = schedule {
        parts.push(Part { title: sc.title, head: sc.head.map(|h| h.to_string()), rows: sc.rows.into_iter().map(|r| r.to_vec()).collect(), numbered: false, rest: vec![], note: Some(sc.note) });
    }
    if !parts.is_empty() {
        s.new_page();
        for part in &parts {
            s.ensure(60.0);
            s.text(&part.title, SM, 15.0, Font::OutB, navy, 1.3, 10.0);
            if !part.rows.is_empty() {
                let tw = W - SM * 2.0;
                let x_date = SM + tw * 0.66;
                let row_h = 28.0;
                s.ensure(row_h * 2.0);
                let head_top = s.y;
                s.soft(SM, head_top - 26.0, tw, 26.0, None);
                // Cells are cut to their column (with an ellipsis) so long names never run into the next column.
                let cell = |s: &mut Simple, t: &str, x: f64, y: f64, font: Font, col: Rgb, right: bool, room: f64| {
                    let mut v: Vec<char> = clean(t).chars().collect();
                    let str_of = |v: &[char]| v.iter().collect::<String>();
                    if s.p.width(font, &str_of(&v), 7.5) > room {
                        while v.len() > 1 && s.p.width(font, &format!("{}…", str_of(&v)), 7.5) > room { v.pop(); }
                        v = format!("{}…", str_of(&v).trim_end()).chars().collect();
                    }
                    let v = str_of(&v);
                    let xx = if right { x - s.p.width(font, &v, 7.5) } else { x };
                    s.p.text(s.page, &v, xx, y, 7.5, font, col);
                };
                let first_room = x_date - (SM + 12.0) - 12.0;
                let mid_room = SM + tw - 12.0 - 80.0 - x_date;
                let last_room = 80.0;
                cell(&mut s, &part.head[0], SM + 12.0, head_top - 16.0, Font::OutM, body, false, first_room);
                cell(&mut s, &part.head[1], x_date, head_top - 16.0, Font::OutM, body, false, mid_room);
                cell(&mut s, &part.head[2], SM + tw - 12.0, head_top - 16.0, Font::OutM, body, true, last_room);
                s.y = head_top - 26.0;
                let line_c = s.pal.line;
                for (i, row) in part.rows.iter().enumerate() {
                    s.ensure(row_h);
                    let yy = s.y;
                    let r0 = row.first().cloned().unwrap_or_default();
                    let first = if part.numbered { format!("{} · {r0}", i + 1) } else { r0 };
                    cell(&mut s, &first, SM + 12.0, yy - 17.0, Font::OutR, navy, false, first_room);
                    cell(&mut s, row.get(1).map(|x| x.as_str()).unwrap_or(""), x_date, yy - 17.0, Font::OutR, navy, false, mid_room);
                    cell(&mut s, row.get(2).map(|x| x.as_str()).unwrap_or(""), SM + tw - 12.0, yy - 17.0, Font::OutS, navy, true, last_room);
                    // The only lines on the paper: thin dividers between schedule rows.
                    if i < part.rows.len() - 1 { s.p.line(s.page, SM, yy - row_h, SM + tw, yy - row_h, 0.5, line_c); }
                    s.y = yy - row_h;
                }
                s.y -= 12.0;
            }
            for b in &part.rest { s.block(b, SM, 7.5, 1.0, 4.0, false); }
            if let Some(n) = &part.note { s.text(n, SM, 7.5, Font::OutR, body, 1.6, 4.0); }
            s.y -= 18.0;
        }
    } else if s.y < 300.0 { s.new_page(); }

    // Signed by the parties.
    s.ensure(170.0);
    let sig_page = s.p.page_count() - 1;
    let sig_top = s.y;
    s.text("Signed by the parties", SM, 15.0, Font::OutB, navy, 1.3, 12.0);
    let mut ordered: Vec<&PdfSigner> = signers.iter().collect();
    ordered.sort_by_key(|x| x.order);
    let mut blocks: Vec<(usize, f64, f64, f64, f64, bool)> = vec![];
    for pair in ordered.chunks(2) {
        s.ensure(130.0);
        let row_top = s.y;
        for (col, sg) in pair.iter().enumerate() {
            let x = SM + col as f64 * (col_w + 24.0);
            let current = preview.is_some_and(|pv| pv.signer_email.eq_ignore_ascii_case(&sg.email));
            let data = if current { preview.map(|pv| pv.signature_data.clone()) } else { sg.signature_data.clone() };
            let party = if sg.team { if trading.id.is_some() { trading.name.clone() } else { format!("{LEGAL_NAME}.") } } else { client.name.clone() };
            s.p.text(s.page, &take(&clean(&format!("For {party}")), 70), x, row_top - 8.0, 8.0, Font::OutS, navy);
            let (box_top, box_h) = (row_top - 18.0, 42.0);
            s.soft(x, box_top - box_h, col_w, box_h, current.then_some(HIGHLIGHT));
            if let Some(bytes) = data.as_deref().and_then(b64) {
                let src = s.p.recording().then(|| data.clone().unwrap());
                if let Ok(png) = s.p.embed_png(&bytes, src) {
                    let sc = ((col_w - 16.0) / png.width).min((box_h - 8.0) / png.height);
                    s.p.image(s.page, &png, x + 8.0, box_top - box_h + 4.0, png.width * sc, png.height * sc);
                }
            }
            let when = if current { format!("Signing now · {}", day(preview.unwrap().at)) }
                else if let Some(t) = sg.signed_at { day(t) } else if sg.status == "DECLINED" { "Declined".into() } else { "—".into() };
            let mut rows: Vec<(&str, String)> = vec![("Name", sg.name.clone())];
            if let Some(t) = sg.title.clone().filter(|t| !t.is_empty()) { rows.push(("Title", t)); }
            rows.push(("Date", when));
            let mut yy = box_top - box_h - 16.0;
            for (label, v) in rows {
                s.p.text(s.page, label, x, yy, 7.0, Font::OutR, body);
                s.p.text(s.page, &take(&clean(&v), 60), x + 36.0, yy, 7.0, Font::OutM, navy);
                yy -= 14.0;
            }
            blocks.push((s.p.page_count() - 1, x, yy, col_w, row_top - yy, current));
        }
        s.y = row_top - 18.0 - 42.0 - 16.0 - 14.0 * 3.0 - 10.0;
    }
    s.ensure(40.0);
    let note_top = s.y - 4.0;
    s.soft(SM, note_top - 26.0, W - SM * 2.0, 26.0, None);
    let url = if seal.verify_url.is_empty() { "https://app.omnexiar.com/verify" } else { seal.verify_url.as_str() };
    let host = url.split("://").nth(1).and_then(|r| r.split('/').next()).filter(|h| !h.is_empty()).unwrap_or("app.omnexiar.com").to_string();
    s.p.text(s.page, &format!("Signed electronically with Omnexiar. The sealed PDF and audit trail can be checked at any time at {host}/verify."), SM + 12.0, note_top - 16.0, 7.0, Font::OutR, body);
    s.y = note_top - 40.0;

    // Footer on every contract page: legal footer (shrunk to fit one line, down to 5pt) + "Page n of N". The
    // certificate of completion isn't counted, so the pages a signer previews are exactly the pages that get sealed.
    let total = s.p.page_count();
    let legal: String = clean(&trading.legal_footer).split('\n').map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    let room = W - SM * 2.0 - 60.0;
    let unit = s.p.width(Font::OutR, &legal, 1.0);
    let fsz = if unit > 0.0 { (room / unit).clamp(5.0, 6.5) } else { 6.5 };
    let legal_lines: Vec<String> = s.wrap(&legal, Font::OutR, fsz, room).into_iter().take(2).collect();
    for i in 0..total {
        for (j, l) in legal_lines.iter().enumerate() { s.p.text(i, l, SM, 40.0 - j as f64 * fsz * 1.4, fsz, Font::OutR, body); }
        let label = format!("Page {} of {total}", i + 1);
        let lw = s.p.width(Font::OutR, &label, 6.5);
        s.p.text(i, &label, W - SM - lw, 40.0, 6.5, Font::OutR, body);
    }

    if preview.is_some() {
        let first = blocks.iter().map(|b| b.0).chain([sig_page]).min().unwrap();
        let page_count = s.p.page_count();
        let pages: Vec<Value> = s.p.rec.take().unwrap_or_default().into_iter().skip(first).map(|r| json!({ "ops": r.ops, "letterhead": r.letterhead })).collect();
        let layout = json!({
            "W": W, "H": H, "M": SM, "pageCount": page_count, "firstPage": first + 1, "pages": pages,
            "header": rect_json(0, SM, H - 80.0, col_w, 32.0, None),
            "heading": rect_json(sig_page - first, SM, sig_top - 22.0, col_w, 22.0, None),
            "blocks": blocks.iter().map(|b| rect_json(b.0 - first, b.1, b.2, b.3, b.4, Some(b.5))).collect::<Vec<_>>(),
        });
        return (s.p, Some(layout));
    }

    // appendCertificate(): the certificate of completion on a new page at the end.
    let mut w = Classic::new(s.p, footer_of(c), Header::Plain);
    w.new_page();
    w.certificate(c, signers, events, seal);
    (w.p, None)
}

// ───────────── render.ts ─────────────

fn upload(key: Option<&str>) -> Option<Vec<u8>> {
    let k = key.filter(|k| key_ok(k))?;
    let dir = std::env::var("UPLOAD_DIR").unwrap_or_else(|_| ".data/uploads".into());
    std::fs::read(std::path::Path::new(&dir).join(k)).ok()
}

/// contractBrand(): the frozen copy, else the live trading name, else Omnexiar.
pub(crate) async fn brand_struct(db: &sqlx::PgPool, c: &C) -> Result<Brand, ApiError> {
    if let Some(b) = c.brand_snapshot.as_deref().and_then(|s| serde_json::from_str::<Brand>(s).ok()) { return Ok(b); }
    brand_by_id(db, c.trading_name_id.as_deref()).await
}

type SignerRow = (String, String, i32, String, Option<String>, Option<String>, Option<NaiveDateTime>, Option<NaiveDateTime>, Option<String>, Option<NaiveDateTime>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);

/// renderContract(): one entry point for the sealed PDF, "Preview PDF" and the signer's preview.
pub(crate) async fn render(db: &sqlx::PgPool, id: &str, completed_at: Option<NaiveDateTime>, seal: SealInfo, preview: Option<PreviewOf>) -> Result<Rendered, ApiError> {
    let c = load(db, id).await?;
    let by_email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&c.created_by_id).fetch_one(db).await?;
    let rows: Vec<SignerRow> = sqlx::query_as(
        r#"select s.name, s.email, s."order", s.status, s."signatureData", s."signatureType", s."signedAt", s."consentAt", s."authMethod", s."authAt", s.ip, s."userAgent",
                  u.role, u.title, o.name, o."financeClientId"
           from "Signer" s left join "User" u on u.id = s."userId" left join "ClientOrg" o on o.id = u."clientOrgId"
           where s."contractId" = $1 order by s."order""#,
    ).bind(id).fetch_all(db).await?;
    let events: Vec<PdfEvent> = sqlx::query_as::<_, (i32, String, String, Option<String>, Option<String>, NaiveDateTime, String)>(
        r#"select seq, action, actor, detail, ip, "createdAt", hash from "AuditEvent" where "contractId" = $1 order by seq"#,
    ).bind(id).fetch_all(db).await?.into_iter()
        .map(|e| PdfEvent { seq: e.0, action: e.1, actor: e.2, detail: e.3, ip: e.4, created_at: e.5, hash: e.6 }).collect();
    let company = editor::company_name(db).await?;
    let (logo, letterhead) = (upload(c.brand_logo_key.as_deref()), upload(c.brand_letterhead_key.as_deref()));
    let (body, schedule, full) = doc::contract_document_parts(c.kind.as_deref(), c.terms.as_deref(), &c.body);
    let mk = |body: String| Doc {
        id: c.id.clone(), title: c.title.clone(), body, document_hash: c.document_hash.clone(), created_at: c.created_at,
        completed_at: completed_at.or(c.completed_at), by_name: c.creator_name.clone(), by_email: by_email.clone(),
    };
    let is_team = |r: &SignerRow| match &r.12 { Some(role) => role != "CLIENT", None => r.1.eq_ignore_ascii_case(&by_email) };
    let signer = |r: &SignerRow, org: Option<String>| PdfSigner {
        name: r.0.clone(), email: r.1.clone(), order: r.2, status: r.3.clone(), signature_data: r.4.clone(), signature_type: r.5.clone(),
        signed_at: r.6, consent_at: r.7, auth_method: r.8.clone(), auth_at: r.9, ip: r.10.clone(), user_agent: r.11.clone(), org,
        team: is_team(r), title: r.13.clone(),
    };

    let (pdf, layout, author, title) = if c.layout.as_deref() == Some("SIMPLE") && letterhead.is_none() {
        let trading = brand_struct(db, &c).await?;
        let signers: Vec<PdfSigner> = rows.iter().map(|r| signer(r, None)).collect();
        // The client panel: the first signer outside the team → their client (portal organisation or finance client).
        let mut client = Party { name: "The Client".into(), lines: vec![] };
        if let Some(ext) = rows.iter().find(|r| !is_team(r)) {
            let finance = match &ext.15 { Some(f) => Some(f.clone()), None => editor::client_for_email(db, &ext.1).await? };
            let fin: Option<(String, Option<String>)> = match &finance {
                Some(f) => sqlx::query_as(r#"select name, "vatNumber" from "Client" where id = $1"#).bind(f).fetch_optional(db).await?,
                None => None,
            };
            let name = fin.as_ref().map(|f| f.0.clone()).or_else(|| ext.14.clone()).unwrap_or_else(|| ext.0.clone());
            let mut lines = vec![format!("Represented by {}", ext.0), ext.1.clone()];
            if let Some(v) = fin.and_then(|f| f.1).filter(|v| !v.is_empty()) { lines.push(format!("VAT {v}")); }
            client = Party { name, lines };
        }
        // The uploaded contract logo wins; otherwise the trading name's own logo; no trading name: the Omnexiar lockup.
        let logo_png = logo.or_else(|| upload(trading.logo_key.as_deref())).or_else(|| trading.id.is_none().then(|| LOCKUP_PNG.to_vec()));
        let d = mk(body);
        let (pdf, layout) = build_simple(&d, &signers, &events, &seal, &trading, logo_png, &client, schedule, preview.as_ref());
        (pdf, layout, if trading.id.is_some() { trading.name.clone() } else { LEGAL_NAME.to_string() }, clean(&c.title))
    } else {
        // Classic layout: the header shows the trading name (and its logo when no contract logo was uploaded).
        let trading = if c.brand_snapshot.is_some() || c.trading_name_id.is_some() { Some(brand_struct(db, &c).await?) } else { None };
        let trading = trading.filter(|t| t.id.is_some());
        let logo = logo.or_else(|| trading.as_ref().and_then(|t| upload(t.logo_key.as_deref())));
        let company_name = trading.as_ref().map(|t| t.name.clone()).unwrap_or(company);
        // "Name · organisation" under each signature: the client's organisation for portal users, the company for staff.
        let signers: Vec<PdfSigner> = rows.iter().map(|r| {
            let org = match &r.12 { Some(role) if role == "CLIENT" => r.14.clone(), Some(_) => Some(company_name.clone()), None => None };
            signer(r, org)
        }).collect();
        let d = mk(full);
        let (pdf, layout) = build_classic(&d, &signers, &events, &seal, &company_name, logo, letterhead, preview.as_ref());
        (pdf, layout, "Omnexiar".to_string(), win_ansi(&c.title))
    };
    let (doc, pages) = pdf.finish(Info { title, author, subject: format!("Contract {} - document SHA-256 {}", c.id, c.document_hash.as_deref().unwrap_or("null")), created: c.created_at });
    Ok(Rendered { doc, pages, layout })
}

const SAMPLE: &str = "# Sample agreement

This page shows how contracts look with your branding. The text below is placeholder text; your contract's own text is placed in the same area.

## 1. Services
The Provider will deliver the services described in the statement of work, to the standard and timeline agreed in it.

## 2. Fees and payment
Fees are fixed as agreed in the statement of work and are payable within 30 days of invoice.

## 3. Confidentiality
Each party will keep the other party's confidential information secret and use it only to perform this agreement.";

/// The Branding card's "Preview" (api/contracts/branding/preview): a sample contract in the classic layout with the
/// chosen logo and page template, as a draft preview (no certificate).
pub(crate) fn branding_sample(company: &str, name: &str, email: &str, logo: Option<Vec<u8>>, letterhead: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let now = crate::util::now();
    let d = Doc {
        id: "preview".into(), title: "Sample agreement".into(), body: SAMPLE.into(), document_hash: Some("0".repeat(64)), created_at: now,
        completed_at: None, by_name: name.into(), by_email: email.into(),
    };
    let signer = |name: &str, email: &str, order: i32, org: Option<String>, team: bool| PdfSigner {
        name: name.into(), email: email.into(), order, status: "PENDING".into(), signature_data: None, signature_type: None, signed_at: None,
        consent_at: None, auth_method: None, auth_at: None, ip: None, user_agent: None, org, team, title: None,
    };
    let signers = vec![signer(name, email, 0, Some(company.to_string()), true), signer("Client signer", "client@example.com", 1, None, false)];
    let preview = PreviewOf { signer_email: String::new(), signature_data: String::new(), at: now };
    let (pdf, _) = build_classic(&d, &signers, &[], &SealInfo::default(), company, logo, letterhead, Some(&preview));
    let (mut doc, _) = pdf.finish(Info { title: "Branding preview".into(), author: "Omnexiar".into(), subject: String::new(), created: now });
    let mut out = vec![];
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// pdfResponse(): "{title}-{id tail}-signed.pdf" as a download.
pub(crate) fn pdf_response(bytes: Vec<u8>, title: &str, id: &str, suffix: &str, inline: bool) -> axum::response::Response {
    use axum::response::IntoResponse;
    let clean: String = title.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == ' ').collect();
    let base = clean.split_whitespace().collect::<Vec<_>>().join("-");
    let base = if base.is_empty() { "contract".to_string() } else { base };
    let tail: String = id.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    let name = if suffix == "preview" { format!("{base}-preview.pdf") } else { format!("{base}-{tail}-signed.pdf") };
    (
        [
            (axum::http::header::CONTENT_TYPE, "application/pdf".to_string()),
            (axum::http::header::CONTENT_DISPOSITION, format!("{}; filename=\"{name}\"", if inline { "inline" } else { "attachment" })),
            (axum::http::header::CACHE_CONTROL, "private, no-store".to_string()),
        ],
        bytes,
    ).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helpers() {
        assert_eq!(split_ws(" a  b "), vec!["", "a", "b", ""]);
        assert_eq!(split_keep("a  b"), vec![("a", false), ("  ", true), ("b", false)]);
        assert_eq!(strip_schedule("Schedule 1 · Services and milestones"), "Services and milestones");
        assert_eq!(strip_schedule("Schedule"), "Schedule");
        let d = chrono::NaiveDate::from_ymd_opt(2026, 9, 5).unwrap().and_hms_opt(14, 7, 0).unwrap();
        assert_eq!(day_time(d), "5 Sept 2026, 14:07 UTC");
        assert_eq!(day_long(d), "5 September 2026");
        let (t, intro, cl, sc) = sections("# Title\nIntro\n## 1. Services\nText\n## Schedule 1 · Fees\n- a | b | c");
        assert_eq!(t.as_deref(), Some("Title"));
        assert_eq!((intro.len(), cl.len(), sc.len()), (1, 1, 1));
        assert_eq!(cl[0].title, "Services");
    }
}
