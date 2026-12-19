//! Contracts, part 2a: the contract editor (src/app/(app)/contracts/new/page.tsx, [id]/edit/page.tsx and
//! components/contracts/ContractEditor.tsx, ContractClientCard.tsx, ContractTypeCard.tsx, RichTextEditor.tsx,
//! BrandingCard.tsx, finance/ClientPicker.tsx, trading/TradingPicker.tsx). Figma: New contract 2029:1795 / 2447:16295
//! (existing client) / 2447:16558 (new client). The terms, {{values}} and stored syntax use the same code as the server
//! (server/src/contract_text.rs), so what the editor previews is what gets hashed and sent.
//! Not here: the phone wizard (phones get the same cards stacked), Contractor mode (comes with People → Contractors)
//! and uploading a logo or page template (part 3, with the PDF tools).
use super::*;
use crate::contract_text::{self as ct, Block, Span};
use leptos::web_sys::{Element, Node};
use std::collections::BTreeMap;

mod ic {
    pub const ARROW_UP: &str = r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#;
    pub const ARROW_DOWN: &str = r#"<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>"#;
    pub const BOLD: &str = r#"<path d="M6 12h9a4 4 0 010 8H7a1 1 0 01-1-1V5a1 1 0 011-1h7a4 4 0 010 8"/>"#;
    pub const ITALIC: &str = r#"<line x1="19" x2="10" y1="4" y2="4"/><line x1="14" x2="5" y1="20" y2="20"/><line x1="15" x2="9" y1="4" y2="20"/>"#;
    pub const UNDERLINE: &str = r#"<path d="M6 4v6a6 6 0 0 0 12 0V4"/><line x1="4" x2="20" y1="20" y2="20"/>"#;
    pub const H1: &str = r#"<path d="M4 12h8"/><path d="M4 18V6"/><path d="M12 18V6"/><path d="m17 12 3-2v8"/>"#;
    pub const H2: &str = r#"<path d="M4 12h8"/><path d="M4 18V6"/><path d="M12 18V6"/><path d="M21 18h-4c0-4 4-3 4-6 0-1.5-2-2.5-4-1"/>"#;
    pub const PILCROW: &str = r#"<path d="M13 4v16"/><path d="M17 4v16"/><path d="M19 4H9.5a4.5 4.5 0 0 0 0 9H13"/>"#;
    pub const LIST: &str = r#"<path d="M3 5h.01"/><path d="M3 12h.01"/><path d="M3 19h.01"/><path d="M8 5h13"/><path d="M8 12h13"/><path d="M8 19h13"/>"#;
    pub const LIST_ORDERED: &str = r#"<path d="M11 5h10"/><path d="M11 12h10"/><path d="M11 19h10"/><path d="M4 4h1v5"/><path d="M4 9h2"/><path d="M6.5 20H3.4c0-1 2.6-1.925 2.6-3.5a1.5 1.5 0 0 0-2.6-1.02"/>"#;
    pub const UNDO_2: &str = r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/>"#;
    pub const REDO_2: &str = r#"<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13"/>"#;
}

const COUNTRIES: &[(&str, &str)] = &[
    ("GB", "United Kingdom"), ("IE", "Ireland"), ("SE", "Sweden"), ("DE", "Germany"), ("NL", "Netherlands"), ("FR", "France"),
    ("ES", "Spain"), ("IT", "Italy"), ("PT", "Portugal"), ("BE", "Belgium"), ("LU", "Luxembourg"), ("AT", "Austria"), ("CH", "Switzerland"),
    ("DK", "Denmark"), ("NO", "Norway"), ("FI", "Finland"), ("IS", "Iceland"), ("PL", "Poland"), ("CZ", "Czechia"), ("SK", "Slovakia"),
    ("HU", "Hungary"), ("RO", "Romania"), ("BG", "Bulgaria"), ("GR", "Greece"), ("HR", "Croatia"), ("SI", "Slovenia"), ("EE", "Estonia"),
    ("LV", "Latvia"), ("LT", "Lithuania"), ("MT", "Malta"), ("CY", "Cyprus"), ("US", "United States"), ("CA", "Canada"),
    ("AE", "United Arab Emirates"), ("SA", "Saudi Arabia"), ("QA", "Qatar"), ("BD", "Bangladesh"), ("IN", "India"), ("PK", "Pakistan"),
    ("SG", "Singapore"), ("HK", "Hong Kong"), ("JP", "Japan"), ("AU", "Australia"), ("NZ", "New Zealand"), ("ZA", "South Africa"),
    ("NG", "Nigeria"), ("KE", "Kenya"), ("EG", "Egypt"), ("TR", "Türkiye"), ("IL", "Israel"), ("BR", "Brazil"), ("MX", "Mexico"),
];

fn email_like(e: &str) -> bool {
    // EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/
    let Some((a, d)) = e.split_once('@') else { return false };
    let ok = |s: &str| !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || c == '@');
    ok(a) && d.rsplit_once('.').is_some_and(|(h, t)| ok(h) && ok(t))
}
fn first(n: &str) -> String { n.split_whitespace().next().unwrap_or("").to_string() }
fn and_list(xs: &[String]) -> String {
    match xs.len() { 0 => String::new(), 1 => xs[0].clone(), n => format!("{} and {}", xs[..n - 1].join(", "), xs[n - 1]) }
}
fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }

// ───────────── Contract type form (ContractTypeCard.tsx) ─────────────

#[derive(Clone, Default, PartialEq)]
struct Ms { title: String, due: String, fee: String }

#[derive(Clone, PartialEq)]
struct Form {
    kind: Option<String>, milestones: Vec<Ms>,
    price: String, deadline: String, split: i64, deliverables: String,
    rate: String, estimate: String, cap: String,
    fee: String, start: String, included: String,
    days: i64, currency: String,
}

/// Milestones and fixed-price stages are due on receipt; hourly and retainers default to 30 days.
fn default_days(kind: Option<&str>) -> i64 { if matches!(kind, None | Some("MILESTONES") | Some("FIXED")) { 0 } else { 30 } }

/// Intl en-GB, up to 2 decimals: 1600050 → "16,000.5".
fn amount(cents: i64) -> String {
    let whole = cents / 100;
    let s = whole.to_string();
    let mut g = String::new();
    for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { g.push(','); } g.push(c); }
    let dec = cents % 100;
    if dec == 0 { g } else { format!("{g}.{}", format!("{dec:02}").trim_end_matches('0')) }
}
fn parse_num(s: &str) -> Option<f64> {
    if s.trim().is_empty() { return None; }
    let t: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    t.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn form_from_terms(kind: Option<String>, t: Option<ct::Terms>) -> Form {
    let milestones = match t.as_ref().and_then(|t| t.milestones.clone()).filter(|m| !m.is_empty()) {
        Some(ms) => ms.into_iter().map(|m| Ms { title: m.title, due: m.due, fee: amount(m.fee_cents) }).collect(),
        None => ["Discovery and design", "Build and integrations", "Launch and handover"].iter().map(|t| Ms { title: t.to_string(), ..Default::default() }).collect(),
    };
    let fx = t.as_ref().and_then(|t| t.fixed.clone());
    let hr = t.as_ref().and_then(|t| t.hourly.clone());
    let rt = t.as_ref().and_then(|t| t.retainer.clone());
    let days = t.as_ref().map(|t| t.common.payment_terms_days).unwrap_or_else(|| default_days(kind.as_deref()));
    let currency = t.as_ref().map(|t| t.common.currency.clone()).unwrap_or("GBP".into());
    let num = |n: Option<f64>| n.map(|x| if x.fract() == 0.0 { format!("{}", x as i64) } else { x.to_string() }).unwrap_or_default();
    Form {
        kind, milestones,
        price: fx.as_ref().map(|f| amount(f.price_cents)).unwrap_or_default(), deadline: fx.as_ref().map(|f| f.deadline.clone()).unwrap_or_default(),
        split: fx.as_ref().map(|f| f.split).unwrap_or(50), deliverables: fx.as_ref().map(|f| f.deliverables.clone()).unwrap_or_default(),
        rate: hr.as_ref().map(|h| amount(h.rate_cents)).unwrap_or_default(), estimate: num(hr.as_ref().and_then(|h| h.estimate_hours)), cap: hr.as_ref().map(|h| h.cap.clone()).unwrap_or_default(),
        fee: rt.as_ref().map(|r| amount(r.fee_cents)).unwrap_or_default(), start: rt.as_ref().map(|r| r.start.clone()).unwrap_or_default(), included: num(rt.as_ref().and_then(|r| r.hours_included)),
        days, currency,
    }
}

/// termsFromForm(): the terms for the save action, or a readable problem.
fn terms_from_form(f: &Form) -> Result<Option<ct::Terms>, String> {
    let common = ct::Common { payment_terms_days: f.days, currency: f.currency.clone() };
    let base = |c| ct::Terms { milestones: None, fixed: None, hourly: None, retainer: None, common: c };
    let sym = ct::currency_symbol(&f.currency);
    match f.kind.as_deref() {
        None | Some("LEGAL") => Ok(None),
        Some("MILESTONES") => {
            let rows: Vec<&Ms> = f.milestones.iter().filter(|m| !m.title.trim().is_empty() || !m.fee.trim().is_empty() || !m.due.is_empty()).collect();
            if rows.is_empty() { return Err("Add at least one milestone.".into()); }
            let mut out = vec![];
            for (i, m) in rows.iter().enumerate() {
                if let Some(p) = ct::money_problem(&m.fee) {
                    return Err(format!("{p} (“{}”).", if m.title.trim().is_empty() { format!("milestone {}", i + 1) } else { m.title.trim().to_string() }));
                }
                if m.title.trim().is_empty() { return Err(format!("Name milestone {}.", i + 1)); }
                let fee = ct::money_cents(&m.fee).unwrap_or(0);
                if fee <= 0 { return Err(format!("Add the fee for “{}”: it can’t be {sym}0.", m.title.trim())); }
                out.push(ct::Milestone { title: m.title.trim().to_string(), due: m.due.clone(), fee_cents: fee });
            }
            Ok(Some(ct::Terms { milestones: Some(out), ..base(common) }))
        }
        Some("FIXED") => {
            if let Some(p) = ct::money_problem(&f.price) { return Err(p.into()); }
            let price = ct::money_cents(&f.price).unwrap_or(0);
            if price <= 0 { return Err("Add the total price: it can’t be zero.".into()); }
            Ok(Some(ct::Terms { fixed: Some(ct::Fixed { price_cents: price, deadline: f.deadline.clone(), split: f.split, deliverables: f.deliverables.trim().to_string() }), ..base(common) }))
        }
        Some("RETAINER") => {
            if let Some(p) = ct::money_problem(&f.fee) { return Err(p.into()); }
            let fee = ct::money_cents(&f.fee).unwrap_or(0);
            if fee <= 0 { return Err("Add the monthly fee: it can’t be zero.".into()); }
            Ok(Some(ct::Terms { retainer: Some(ct::Retainer { fee_cents: fee, start: f.start.clone(), hours_included: parse_num(&f.included) }), ..base(common) }))
        }
        _ => {
            if let Some(p) = ct::money_problem(&f.rate) { return Err(p.into()); }
            let rate = ct::money_cents(&f.rate).unwrap_or(0);
            if rate <= 0 { return Err("Add the hourly rate: it can’t be zero.".into()); }
            Ok(Some(ct::Terms { hourly: Some(ct::Hourly { rate_cents: rate, estimate_hours: parse_num(&f.estimate), cap: f.cap.trim().to_string() }), ..base(common) }))
        }
    }
}

// ───────────── Rich text editor (RichTextEditor.tsx) ─────────────

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }
fn spans_html(spans: &[Span]) -> String {
    let h: String = spans.iter().map(|s| {
        let mut h = esc(&s.text);
        if s.u { h = format!("<u>{h}</u>"); }
        if s.i { h = format!("<em>{h}</em>"); }
        if s.b { h = format!("<strong>{h}</strong>"); }
        h
    }).collect();
    if h.is_empty() { "<br>".into() } else { h }
}
/// Stored syntax → editor HTML (every character is escaped; only our own tags are produced).
fn to_html(value: &str) -> String {
    let blocks = ct::parse_rich_text(value);
    if blocks.is_empty() { return "<p><br></p>".into(); }
    blocks.iter().map(|b| match b {
        Block::H1(s) => format!("<h1>{}</h1>", spans_html(s)),
        Block::H2(s) => format!("<h2>{}</h2>", spans_html(s)),
        Block::P(s) => format!("<p>{}</p>", spans_html(s)),
        Block::Ul(items) => format!("<ul>{}</ul>", items.iter().map(|i| format!("<li>{}</li>", spans_html(i))).collect::<String>()),
        Block::Ol(items) => format!("<ol>{}</ol>", items.iter().map(|i| format!("<li>{}</li>", spans_html(i))).collect::<String>()),
    }).collect()
}

fn kids(n: &Node) -> Vec<Node> {
    let mut out = vec![];
    let mut c = n.first_child();
    while let Some(x) = c { c = x.next_sibling(); out.push(x); }
    out
}
fn tag(n: &Node) -> Option<String> { n.dyn_ref::<Element>().map(|e| e.tag_name().to_uppercase()) }
#[derive(Clone, Copy, Default)]
struct Marks { b: bool, i: bool, u: bool }
/// Inline content → lines of spans (a <br> starts a new line).
fn inline(nodes: &[Node], m: Marks, lines: &mut Vec<Vec<Span>>) {
    for n in nodes {
        if n.node_type() == 3 {
            let t = n.text_content().unwrap_or_default().replace('\u{a0}', " ");
            if !t.is_empty() { lines.last_mut().unwrap().push(Span { text: t, b: m.b, i: m.i, u: m.u }); }
            continue;
        }
        let Some(t) = tag(n) else { continue };
        if t == "BR" { lines.push(vec![]); continue; }
        if matches!(t.as_str(), "UL" | "OL" | "LI" | "P" | "DIV") { lines.push(vec![]); inline(&kids(n), m, lines); continue; }
        let style = js_get(n, "style");
        let st = |k: &str| js_get(&style, k).as_string().unwrap_or_default();
        let fw = st("fontWeight");
        inline(&kids(n), Marks {
            b: m.b || t == "B" || t == "STRONG" || matches!(fw.as_str(), "bold" | "600" | "700" | "800" | "900"),
            i: m.i || t == "I" || t == "EM" || st("fontStyle") == "italic",
            u: m.u || t == "U" || st("textDecoration").contains("underline") || st("textDecorationLine").contains("underline"),
        }, lines);
    }
}
fn lines_of(nodes: &[Node]) -> Vec<Vec<Span>> { let mut l = vec![vec![]]; inline(nodes, Marks::default(), &mut l); l }
fn is_block(t: &str) -> bool { matches!(t, "H1" | "H2" | "H3" | "H4" | "UL" | "OL" | "P" | "DIV") }
fn walk(container: &Node, blocks: &mut Vec<Block>) {
    let mut run: Vec<Node> = vec![];
    let flush = |run: &mut Vec<Node>, blocks: &mut Vec<Block>| {
        if run.iter().any(|x| !x.text_content().unwrap_or_default().trim().is_empty()) { for s in lines_of(run) { blocks.push(Block::P(s)); } }
        run.clear();
    };
    for n in kids(container) {
        let Some(t) = tag(&n).filter(|t| is_block(t)) else { run.push(n); continue };
        flush(&mut run, blocks);
        match t.as_str() {
            "H1" => for s in lines_of(&kids(&n)) { blocks.push(Block::H1(s)); },
            "H2" | "H3" | "H4" => for s in lines_of(&kids(&n)) { blocks.push(Block::H2(s)); },
            "UL" | "OL" => {
                let mut items = vec![];
                for li in kids(&n).into_iter().filter(|x| tag(x).is_some()) { for s in lines_of(&kids(&li)) { items.push(s); } }
                blocks.push(if t == "OL" { Block::Ol(items) } else { Block::Ul(items) });
            }
            _ if kids(&n).iter().any(|c| tag(c).is_some_and(|t| is_block(&t))) => walk(&n, blocks),
            _ => for s in lines_of(&kids(&n)) { blocks.push(Block::P(s)); },
        }
    }
    flush(&mut run, blocks);
}
/// Editor DOM → stored syntax.
fn from_dom(root: &Node) -> String { let mut b = vec![]; walk(root, &mut b); ct::serialize_blocks(&b) }

fn doc_call(method: &str, args: &[JsValue]) -> JsValue {
    let d: JsValue = document().into();
    match js_get(&d, method).dyn_into::<js_sys::Function>() {
        Ok(f) => f.apply(&d, &args.iter().cloned().collect::<js_sys::Array>()).unwrap_or(JsValue::UNDEFINED),
        Err(_) => JsValue::UNDEFINED,
    }
}
fn exec(cmd: &str, arg: Option<&str>) { doc_call("execCommand", &[JsValue::from_str(cmd), JsValue::FALSE, arg.map(JsValue::from_str).unwrap_or(JsValue::UNDEFINED)]); }
fn query_state(cmd: &str) -> bool { doc_call("queryCommandState", &[JsValue::from_str(cmd)]).as_bool().unwrap_or(false) }

/// RichTextEditor: WYSIWYG on screen; reads and writes the contract's stored syntax. Pasted content is plain text.
#[component]
pub fn RichText(value: RwSignal<String>, #[prop(into)] label: String, #[prop(into)] placeholder: String, #[prop(optional)] id: &'static str,
    #[prop(default = 480)] min_height: u32, #[prop(default = true)] headings: bool) -> impl IntoView {
    let root = NodeRef::<leptos::html::Div>::new();
    let last = StoredValue::new(None::<String>);
    let empty = RwSignal::new(value.get_untracked().trim().is_empty());
    let tick = RwSignal::new(0u32);
    let focused = RwSignal::new(false);
    // Load / replace the content only when the value changes from outside (e.g. "Apply to contract").
    Effect::new(move |_| {
        let v = value.get();
        let Some(el) = root.get() else { return };
        if last.get_value().as_deref() == Some(v.as_str()) { return; }
        el.set_inner_html(&to_html(&v));
        last.set_value(Some(v.clone()));
        empty.set(v.trim().is_empty());
    });
    let emit = move || {
        let Some(el) = root.get_untracked() else { return };
        let node: &Node = &el;
        let mut v = from_dom(node);
        // Without headings, a heading line (e.g. pasted "# …") is kept as a plain paragraph.
        if !headings { v = v.split('\n').map(|l| if l.starts_with("# ") || l.starts_with("## ") { format!("\\{l}") } else { l.to_string() }).collect::<Vec<_>>().join("\n"); }
        last.set_value(Some(v.clone()));
        empty.set(v.trim().is_empty());
        value.set(v);
    };
    let run = move |cmd: &'static str, arg: Option<&'static str>| { if let Some(el) = root.get_untracked() { let _ = el.focus(); } exec(cmd, arg); emit(); tick.update(|t| *t += 1); };
    let block = move || -> String {
        let sel = doc_call("getSelection", &[]);
        let mut n = js_get(&sel, "anchorNode");
        let r: JsValue = root.get_untracked().map(JsValue::from).unwrap_or(JsValue::NULL);
        while !n.is_null() && !n.is_undefined() && n != r {
            if let Some(t) = js_get(&n, "tagName").as_string() { if matches!(t.as_str(), "H1" | "H2" | "H3" | "P" | "DIV" | "LI") { return t; } }
            n = js_get(&n, "parentNode");
        }
        "P".into()
    };
    type Cmd = (&'static str, &'static str, &'static str, Option<&'static str>);
    let all: Vec<Option<Cmd>> = vec![
        Some(("h1", "Heading", ic::H1, None)), Some(("h2", "Subheading", ic::H2, None)), Some(("p", "Paragraph", ic::PILCROW, None)), None,
        Some(("b", "Bold", ic::BOLD, Some("⌘B"))), Some(("i", "Italic", ic::ITALIC, Some("⌘I"))), Some(("u", "Underline", ic::UNDERLINE, Some("⌘U"))), None,
        Some(("ul", "Bulleted list", ic::LIST, None)), Some(("ol", "Numbered list", ic::LIST_ORDERED, None)), None,
        Some(("undo", "Undo", ic::UNDO_2, Some("⌘Z"))), Some(("redo", "Redo", ic::REDO_2, Some("⇧⌘Z"))),
    ];
    let cmds: Vec<Option<Cmd>> = if headings { all } else { all.into_iter().skip(4).collect() };
    let action = move |key: &'static str| match key {
        "h1" => { let to = if block() == "H1" { "p" } else { "h1" }; run("formatBlock", Some(to)) }
        "h2" => { let to = if block() == "H2" { "p" } else { "h2" }; run("formatBlock", Some(to)) }
        "p" => run("formatBlock", Some("p")),
        "b" => run("bold", None), "i" => run("italic", None), "u" => run("underline", None),
        "ul" => run("insertUnorderedList", None), "ol" => run("insertOrderedList", None),
        "undo" => run("undo", None), _ => run("redo", None),
    };
    let state = move |key: &str| -> Option<bool> {
        let b = || block();
        Some(match key {
            "h1" => b() == "H1", "h2" => b() == "H2", "p" => matches!(b().as_str(), "P" | "DIV"),
            "b" => query_state("bold"), "i" => query_state("italic"), "u" => query_state("underline"),
            "ul" => query_state("insertUnorderedList"), "ol" => query_state("insertOrderedList"), _ => return None,
        })
    };
    view! {
        <div class="rounded-xl border border-hover bg-surface-2 focus-within:border-focus focus-within:ring-2 focus-within:ring-focus/25 transition overflow-hidden">
            <div role="toolbar" aria-label=format!("{label} formatting") class="flex flex-wrap items-center gap-0.5 border-b border-line px-2 py-1.5 bg-surface">
                {cmds.into_iter().map(|c| match c {
                    None => view! { <span aria-hidden="true" class="mx-1 h-5 w-px bg-line"></span> }.into_any(),
                    Some((key, name, icon, short)) => {
                        let pressed = move || { tick.get(); if !focused.get() { return state(key).map(|_| "false".to_string()); } state(key).map(|s| s.to_string()) };
                        let on = move || { tick.get(); focused.get() && state(key) == Some(true) };
                        view! {
                            <button type="button" aria-label=name title=short.map(|s| format!("{name} ({s})")).unwrap_or(name.to_string()) aria-pressed=pressed
                                on:mousedown=|e| e.prevent_default() on:click=move |_| action(key)
                                class=move || if on() { "size-control grid place-items-center rounded-full bg-brand-subtle text-brand-text hover:bg-brand-subtle" } else { "size-control grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover" }>
                                <Svg html=lucide(icon, "size-4") />
                            </button>
                        }.into_any()
                    }
                }).collect_view()}
            </div>
            <div class="relative">
                {move || (empty.get() && !placeholder.is_empty()).then(|| view! { <p aria-hidden="true" class="pointer-events-none absolute left-5 top-4 text-sm text-faint">{placeholder.clone()}</p> })}
                <div node_ref=root id=id role="textbox" aria-multiline="true" aria-label=label.clone() contenteditable="true" spellcheck="true"
                    style=format!("min-height: {min_height}px")
                    on:focus=move |_| { exec("defaultParagraphSeparator", Some("p")); focused.set(true); tick.update(|t| *t += 1); }
                    on:blur=move |_| { focused.set(false); tick.update(|t| *t += 1); }
                    on:keyup=move |_| tick.update(|t| *t += 1) on:mouseup=move |_| tick.update(|t| *t += 1)
                    on:input=move |_| { emit(); tick.update(|t| *t += 1); }
                    on:paste=move |e: leptos::ev::ClipboardEvent| {
                        e.prevent_default();
                        let text = e.clipboard_data().and_then(|d| d.get_data("text/plain").ok()).unwrap_or_default();
                        exec("insertText", Some(Box::leak(text.into_boxed_str())));
                        emit();
                    }
                    on:drop=|e| e.prevent_default()
                    class="px-5 py-4 outline-none text-sm leading-[1.5] text-fg overflow-y-auto max-h-[70vh] [&_h1]:text-2xl [&_h1]:leading-[1.25] [&_h1]:font-bold [&_h1]:tracking-[-0.12px] [&_h1]:mt-2 [&_h1]:mb-1 [&_h2]:text-base [&_h2]:leading-[1.4] [&_h2]:font-semibold [&_h2]:mt-4 [&_h2]:mb-1 [&_p]:my-1.5 [&_ul]:list-disc [&_ol]:list-decimal [&_ul]:pl-6 [&_ol]:pl-6 [&_ul]:my-1.5 [&_ol]:my-1.5 [&_li]:my-1 [&_li]:pl-1 [&_strong]:font-semibold [&_u]:underline-offset-2"></div>
            </div>
        </div>
    }
}

// ───────────── Who it's with (ContractClientCard.tsx) ─────────────

#[derive(Clone, PartialEq)]
struct Person { name: String, email: String, role: String, signs: bool }
fn blank_person() -> Person { Person { name: String::new(), email: String::new(), role: String::new(), signs: false } }

#[derive(Clone, PartialEq)]
enum Choice { Existing { client: Option<String>, signers: Vec<String> }, New { name: String, people: Vec<Person>, country: String }, None }
fn new_client_choice() -> Choice { Choice::New { name: String::new(), people: vec![Person { signs: true, ..blank_person() }, blank_person()], country: "GB".into() } }

/// ClientPicker: a button that opens a searchable list (↑ ↓ to move, Enter to pick, Esc to close).
fn client_picker(clients: Signal<Vec<Value>>, value: Signal<Option<String>>, pick: Callback<String>) -> impl IntoView {
    let open = RwSignal::new(false);
    let q = RwSignal::new(String::new());
    let active = RwSignal::new(0usize);
    let search = NodeRef::<leptos::html::Input>::new();
    let shown = Memo::new(move |_| {
        let s = q.get().trim().to_lowercase();
        clients.get().into_iter().filter(|c| s.is_empty() || s_of(c, "name").to_lowercase().contains(&s) || detail_of(c).to_lowercase().contains(&s)).collect::<Vec<_>>()
    });
    Effect::new(move |_| {
        if !open.get() { return; }
        q.set(String::new());
        let v = value.get_untracked();
        active.set(clients.get_untracked().iter().position(|c| Some(s_of(c, "id")) == v).unwrap_or(0));
        if let Some(el) = search.get() { let _ = el.focus(); }
    });
    let choose = move |c: Option<Value>| { if let Some(c) = c { pick.run(s_of(&c, "id")); open.set(false); } };
    let on_key = move |e: leptos::ev::KeyboardEvent| match e.key().as_str() {
        "ArrowDown" => { e.prevent_default(); active.update(|a| *a = (*a + 1).min(shown.get_untracked().len().saturating_sub(1))); }
        "ArrowUp" => { e.prevent_default(); active.update(|a| *a = a.saturating_sub(1)); }
        "Enter" => { e.prevent_default(); choose(shown.get_untracked().get(active.get_untracked()).cloned()); }
        "Escape" => { e.prevent_default(); e.stop_propagation(); open.set(false); }
        _ => {}
    };
    let current = move || clients.get().into_iter().find(|c| Some(s_of(c, "id")) == value.get()).map(|c| s_of(&c, "name"));
    view! {
        <div class="relative">
            <button id="cc-client" type="button" class="input flex items-center gap-2 text-left" aria-haspopup="listbox" aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)>
                <span class="flex-1 min-w-0 truncate">{move || current().unwrap_or("Choose a client".into())}</span>
                <Svg html=lucide(ui::lucide::CHEVRON_DOWN, "size-4 shrink-0") />
            </button>
            {move || open.get().then(|| view! {
                <div class="fixed inset-0 z-[60]" on:mousedown=move |_| open.set(false)></div>
                <div class="absolute left-0 right-0 top-full mt-1 z-[61] rounded-xl border border-line bg-surface shadow-elev-2 p-1.5" on:keydown=on_key>
                    <input node_ref=search class="input" placeholder="Search clients" aria-label="Search clients" role="combobox" aria-expanded="true" aria-controls="cc-client-list"
                        prop:value=move || q.get() on:input=move |e| { q.set(event_target_value(&e)); active.set(0); } />
                    <ul id="cc-client-list" role="listbox" aria-label="Clients" class="mt-1 max-h-[280px] overflow-y-auto">
                        {move || {
                            let list = shown.get();
                            if list.is_empty() { return view! { <li class="px-3 py-2.5 text-xs text-muted">{format!("No client matches “{}”.", q.get())}</li> }.into_any(); }
                            list.into_iter().enumerate().map(|(i, c)| {
                                let id = s_of(&c, "id");
                                let sel = Some(id.clone()) == value.get();
                                let cls = format!("flex items-center gap-2 rounded-lg px-3 py-2.5 cursor-pointer{}{}", if i == active.get() { " bg-surface-2" } else { "" }, if sel { " bg-brand-subtle" } else { "" });
                                let cc = c.clone();
                                view! {
                                    <li role="option" aria-selected=sel.to_string() class=cls on:mouseenter=move |_| active.set(i) on:click=move |_| choose(Some(cc.clone()))>
                                        <span class="flex-1 min-w-0">
                                            <span class="block text-sm leading-[1.4] text-fg truncate">{s_of(&c, "name")}</span>
                                            <span class="block text-xs leading-[1.5] text-muted truncate">{detail_of(&c)}</span>
                                        </span>
                                        {sel.then(|| view! { <Svg html=lucide(ui::lucide::CHECK, "size-4 text-brand-text shrink-0") /> })}
                                    </li>
                                }
                            }).collect_view().into_any()
                        }}
                    </ul>
                    <A href="/team" attr:class="block px-3 pt-2 pb-1.5 text-xs text-brand-text hover:underline">"Add a client in People → Clients"</A>
                </div>
            })}
        </div>
    }
}
fn s_of(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn detail_of(c: &Value) -> String { format!("{} · {}", s_of(c, "status"), s_of(c, "detail")) }
fn initials(n: &str) -> String { n.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase() }

// ───────────── Trading names (TradingPicker.tsx) ─────────────

fn brand_initials(name: &str) -> String {
    let s: String = name.replace(['™', '®', '©'], "").split_whitespace().take(2).filter_map(|w| w.chars().next()).map(|c| c.to_uppercase().to_string()).collect();
    if s.is_empty() { "?".into() } else { s }
}
fn brand_mark(o: &Value, size: u32, rounded: &str) -> impl IntoView {
    let name = s_of(o, "name").to_lowercase();
    let src = if o["id"].is_null() { Some("/brand/omnexiar-symbol.svg") } else if name.starts_with("fintech den") { Some("/brand/trading/fintechden-mark.svg") }
        else if name.starts_with("rombi pixel") { Some("/brand/trading/rombipixel-mark.svg") } else { None };
    let ini = brand_initials(&s_of(o, "name"));
    view! {
        <span class=format!("shrink-0 {rounded} bg-white grid place-items-center overflow-hidden") style=format!("width: {size}px; height: {size}px") aria-hidden="true">
            {match src { Some(s) => view! { <img src=s alt="" class="max-w-[72%] max-h-[72%] object-contain" /> }.into_any(), None => view! { <span class="text-xs font-bold text-[#0A1F44]">{ini}</span> }.into_any() }}
        </span>
    }
}
fn kind_label(o: &Value) -> &'static str { if o["id"].is_null() { "No trading name" } else if s_of(o, "kind") == "LEGAL" { "Legal name" } else { "Trading name" } }

// ───────────── Pages ─────────────

/// /contracts/new: owners only (everyone else goes back to Contracts).
#[component]
pub fn NewContract() -> impl IntoView {
    let query = use_query_map();
    let data = RwSignal::new(None::<Value>);
    let navigate = use_navigate();
    let key = Memo::new(move |_| query.with(|q| ["template", "folder", "client"].iter().filter_map(|k| q.get(k).map(|v| format!("{k}={}", enc(&v)))).collect::<Vec<_>>().join("&")));
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let k = key.get();
        seq.update_value(|s| *s += 1);
        let mine = seq.get_value();
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::get::<Value>(&format!("/api/contracts/editor{}", if k.is_empty() { String::new() } else { format!("?{k}") })).await {
                Ok(v) => if seq.try_get_value() == Some(mine) { data.try_set(Some(v)); },
                Err(e) if e.status == 403 => navigate("/contracts", Default::default()),
                Err(e) => if !e.signed_out() { ui::toasts().error(e.error) },
            }
        });
    });
    view! {
        <div class="page">
            {move || data.get().map(|d| {
                let picked = d["picked"].clone();
                view! {
                    <div class="flex flex-wrap items-end gap-4 mb-6">
                        <div class="mr-auto">
                            <h1 class="h1">"New contract"</h1>
                            <p class="text-sm leading-[1.5] text-muted mt-1">{if picked.is_null() {
                                view! { "Pick the client, set how they’re billed, add signers and send it for signature." }.into_any()
                            } else {
                                view! { "From template "<span class="text-fg font-medium">{s_of(&picked, "name")}</span>{format!(" · v{}. Fill in the values, add signers, then send it for e-signature.", picked["version"].as_i64().unwrap_or(1))} }.into_any()
                            }}</p>
                        </div>
                    </div>
                    {editor(d)}
                }
            })}
        </div>
    }
}

/// /contracts/:id/edit: the draft's author only, while it's a draft.
#[component]
pub fn EditContract() -> impl IntoView {
    let params = use_params_map();
    let data = RwSignal::new(None::<Value>);
    let missing = RwSignal::new(false);
    let navigate = use_navigate();
    Effect::new(move |_| {
        let id = params.with(|p| p.get("id").unwrap_or_default());
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::get::<Value>(&format!("/api/contracts/{}/editor", enc(&id))).await {
                Ok(v) if v["redirect"].is_string() => navigate(&s_of(&v, "redirect"), Default::default()),
                Ok(v) => { data.try_set(Some(v)); }
                Err(e) if e.status == 404 => { missing.try_set(true); }
                Err(e) => if !e.signed_out() { ui::toasts().error(e.error) },
            }
        });
    });
    view! {
        {move || missing.get().then(not_found)}
        <div class="page">
            {move || data.get().map(|d| view! {
                <h1 class="h1">"Edit draft"</h1>
                <p class="text-sm leading-[1.5] text-muted mt-1 mb-6">"Change the agreement or its signers, then send it for e-signature."</p>
                {editor(d)}
            })}
        </div>
    }
}

// ───────────── The editor ─────────────

#[derive(Clone, Default, PartialEq)]
struct Hint { id: Option<String>, name: Option<String>, rate: Option<i64> }

fn editor(d: Value) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let init = d["initial"].clone();
    let contract_id = init["id"].as_str().map(String::from);
    let template_id = d["templateId"].as_str().map(String::from);
    let templates: Option<Vec<Value>> = d["templates"].as_array().cloned();
    let variables: Vec<String> = d["variables"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let folders = arr(&d, "folders");
    let has_clients = d["clients"].is_array();
    let clients = RwSignal::new(arr(&d, "clients"));
    let me = (!d["me"].is_null()).then(|| (s(&d["me"], "name"), s(&d["me"], "email")));
    let trading_options = arr(&d["trading"], "options");
    let branding = d["branding"].clone();
    let locked = b(&d, "brandingLocked");
    let simple = init["layout"].as_str() == Some("SIMPLE");
    let initial_title = s(&init, "title");
    let initial_body = s(&init, "body");

    // State (ContractEditor.tsx useContractEditor).
    let trading = RwSignal::new(init["tradingNameId"].as_str().map(String::from));
    let trading_picked = RwSignal::new(contract_id.is_some());
    let hint = RwSignal::new(Hint::default());
    let kind0 = init["kind"].as_str().map(String::from);
    let terms0: Option<ct::Terms> = (!init["terms"].is_null()).then(|| serde_json::from_value(init["terms"].clone()).ok()).flatten();
    let form = RwSignal::new(form_from_terms(kind0, terms0));
    let terms_picked = RwSignal::new(contract_id.is_some());
    let title = RwSignal::new(initial_title.clone());
    let title_by_hand = RwSignal::new(contract_id.is_some());
    let full = RwSignal::new(false);
    let body = RwSignal::new(initial_body.clone());
    let sequential = RwSignal::new(init["sequential"].as_bool().unwrap_or(true));
    let signers0: Vec<(String, String)> = arr(&init, "signers").iter().map(|x| (s(x, "name"), s(x, "email"))).collect();
    let signers = RwSignal::new(if signers0.is_empty() { vec![(String::new(), String::new())] } else { signers0 });
    let folder = RwSignal::new(init["folderId"].as_str().unwrap_or("").to_string());
    let initial_client = d["initialClientId"].as_str().map(String::from);
    let choice = RwSignal::new({
        if b(&d, "newClient") && has_clients { new_client_choice() }
        else if b(&d, "noClient") && has_clients { Choice::None }
        else {
            let c = clients.get_untracked().into_iter().find(|c| Some(s(c, "id")) == initial_client);
            let people = c.as_ref().map(|c| arr(c, "people")).unwrap_or_default();
            let signer = people.iter().find(|p| p["role"].as_str().is_some_and(|r| r.to_lowercase().contains("sign"))).or(people.first());
            Choice::Existing { client: c.map(|c| s(&c, "id")), signers: signer.map(|p| vec![s(p, "email")]).unwrap_or_default() }
        }
    });
    let error = RwSignal::new(None::<String>);
    let touched = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let values = RwSignal::new(BTreeMap::<String, String>::new());
    let ask_send = RwSignal::new(false);
    let ask_template = RwSignal::new(None::<String>);

    let built = Memo::new(move |_| terms_from_form(&form.get()));
    let term_vars = Memo::new(move |_| match (form.get().kind, built.get()) { (Some(k), Ok(Some(t))) => ct::term_variables(&k, &t), _ => vec![] });
    let all_values = move || -> Vec<(String, String)> {
        let sg = signers.get();
        let mut v = vec![("signer.name".to_string(), sg.first().map(|x| x.0.trim().to_string()).unwrap_or_default()), ("signer.email".to_string(), sg.first().map(|x| x.1.trim().to_string()).unwrap_or_default())];
        v.extend(values.get().into_iter());
        v
    };
    let vars_for_ask = variables.clone();
    let ask_for = Memo::new(move |_| { let tv = term_vars.get(); vars_for_ask.iter().filter(|v| !tv.iter().any(|(k, _)| k == *v)).cloned().collect::<Vec<_>>() });
    let left = Memo::new(move |_| {
        let mut vals = term_vars.get();
        vals.extend(all_values());
        ct::template_variables(&ct::fill_variables(&format!("{}\n{}", title.get(), body.get()), &vals))
    });

    // The client's ticked people sign first, then you. Picking a client rewrites the signer list.
    let me_c = me.clone();
    let signers_for = move |v: &Choice| -> Vec<(String, String)> {
        let theirs: Vec<(String, String)> = match v {
            Choice::None => vec![],
            Choice::Existing { client, signers } => clients.get_untracked().iter().find(|c| Some(s(c, "id")) == *client).map(|c| arr(c, "people")).unwrap_or_default()
                .iter().filter(|p| signers.contains(&s(p, "email"))).map(|p| (s(p, "name"), s(p, "email"))).collect(),
            Choice::New { people, .. } => people.iter().filter(|p| p.signs && (!p.name.trim().is_empty() || !p.email.trim().is_empty())).map(|p| (p.name.clone(), p.email.clone())).collect(),
        };
        theirs.into_iter().chain(me_c.clone()).collect()
    };
    if has_clients && initial_client.is_some() { let c = choice.get_untracked(); signers.set(signers_for(&c)); }
    let me_c = me.clone();
    let set_choice = move |v: Choice| {
        let prev_typed: Vec<String> = match choice.get_untracked() { Choice::New { people, .. } => people.iter().map(|p| p.email.trim().to_lowercase()).collect(), _ => vec![] };
        choice.set(v.clone());
        let mut known: HashSet<String> = clients.get_untracked().iter().flat_map(|c| arr(c, "people")).map(|p| s(&p, "email").to_lowercase()).collect();
        known.extend(prev_typed);
        let mine = me_c.as_ref().map(|m| m.1.to_lowercase());
        let theirs: Vec<(String, String)> = signers_for(&v).into_iter().filter(|x| Some(x.1.trim().to_lowercase()) != mine).collect();
        let me2 = me_c.clone();
        signers.update(|cur| {
            let extras: Vec<(String, String)> = cur.iter().filter(|x| { let e = x.1.trim().to_lowercase(); (!x.0.trim().is_empty() || !e.is_empty()) && Some(e.clone()) != mine && !known.contains(&e) }).cloned().collect();
            let mut next: Vec<(String, String)> = theirs.clone().into_iter().chain(extras).chain(me2.clone()).collect();
            if next.is_empty() { next.push((String::new(), String::new())); }
            *cur = next;
        });
    };

    // A new contract is titled "<Template> — <Client>" once a client is picked, until a title is typed by hand.
    let template_name = templates.as_ref().and_then(|ts| ts.iter().find(|t| Some(s(t, "id")) == template_id).map(|t| s(t, "name")));
    let picked_client = Memo::new(move |_| match choice.get() {
        _ if !has_clients => None,
        Choice::None => None,
        Choice::Existing { client, .. } => clients.get().into_iter().find(|c| Some(s(c, "id")) == client).map(|c| s(&c, "name")),
        Choice::New { name, .. } => Some(name.trim().to_string()).filter(|n| !n.is_empty()),
    });
    {
        let tn = template_name.clone();
        let is_edit = contract_id.is_some();
        Effect::new(move |_| {
            let pc = picked_client.get();
            if is_edit || title_by_hand.get_untracked() { return; }
            if let (Some(tn), Some(pc)) = (tn.clone(), pc) { title.set(format!("{tn} — {pc}")); }
        });
    }

    // Trading as (and the terms) follow the client the signers belong to, until picked by hand.
    let email_key = Memo::new(move |_| signers.get().iter().map(|x| x.1.trim().to_lowercase()).filter(|e| email_like(e)).collect::<Vec<_>>().join(","));
    let hint_seq = StoredValue::new(0u32);
    let opt_ids: Vec<Option<String>> = trading_options.iter().map(|o| o["id"].as_str().map(String::from)).collect();
    Effect::new(move |_| {
        let key = email_key.get();
        if key.is_empty() { return; }
        hint_seq.update_value(|s| *s += 1);
        let mine = hint_seq.get_value();
        let opt_ids = opt_ids.clone();
        set_timeout(move || {
            if hint_seq.try_get_value() != Some(mine) { return; }
            spawn_local(async move {
                let Ok(r) = api::post::<Value, _>("/api/contracts/client-hint", &json!({ "emails": key.split(',').collect::<Vec<_>>() })).await else { return };
                if hint_seq.try_get_value() != Some(mine) || r["clientName"].is_null() { return; }
                let tid = r["tradingNameId"].as_str().map(String::from);
                hint.try_set(Hint { id: tid.clone(), name: r["clientName"].as_str().map(String::from), rate: r["hourlyRateCents"].as_i64() });
                if terms_picked.try_get_untracked() == Some(false) {
                    form.try_update(|f| {
                        if let (Some(k), Some(m)) = (f.kind.clone(), r["rateMode"].as_str()) { if k != "LEGAL" { f.kind = Some(m.to_string()); } }
                        if let Some(dd) = r["paymentTermsDays"].as_i64() { f.days = dd; }
                        if let Some(c) = r["currency"].as_str().filter(|c| ct::CURRENCIES.contains(c)) { f.currency = c.to_string(); }
                        if let Some(rc) = r["hourlyRateCents"].as_i64() { if f.rate.trim().is_empty() { f.rate = (rc as f64 / 100.0).to_string(); } }
                    });
                }
                if trading_picked.try_get_untracked() == Some(false) && opt_ids.contains(&tid) { trading.try_set(tid); }
            });
        }, std::time::Duration::from_millis(500));
    });
    let opts_c = trading_options.clone();
    let current_trading = Memo::new(move |_| { let id = trading.get(); opts_c.iter().find(|o| o["id"].as_str().map(String::from) == id).cloned().unwrap_or_else(|| opts_c[0].clone()) });

    let change_terms = move |f: Box<dyn FnOnce(&mut Form)>| {
        terms_picked.set(true);
        form.update(|x| {
            let was_empty_rate = x.rate.trim().is_empty();
            f(x);
            if x.kind.as_deref() == Some("HOURLY") && was_empty_rate && x.rate.trim().is_empty() { if let Some(r) = hint.get_untracked().rate { x.rate = (r as f64 / 100.0).to_string(); } }
        });
    };

    // Saving (ContractEditor submit).
    let cid = contract_id.clone();
    let tid = template_id.clone();
    let nav = navigate.clone();
    let submit = move |send: bool, confirmed: bool| {
        touched.set(true);
        error.set(None);
        if has_clients {
            match choice.get_untracked() {
                Choice::Existing { client: None, .. } => { error.set(Some("Choose a client, or pick Just a contract.".into())); return; }
                Choice::New { name, people, .. } => {
                    if name.trim().is_empty() { error.set(Some("Add the client’s company name.".into())); return; }
                    if people.iter().any(|p| (!p.name.trim().is_empty() || !p.email.trim().is_empty()) && (p.name.trim().is_empty() || !email_like(p.email.trim()))) {
                        error.set(Some("Check the people at the client: each needs a name and a valid email.".into())); return;
                    }
                }
                _ => {}
            }
        }
        if let Err(e) = built.get_untracked() { error.set(Some(e)); return; }
        if signer_problems(&signers.get_untracked()).iter().any(|p| p.is_some()) { error.set(Some("Check the signers before saving.".into())); return; }
        if send && !confirmed { ask_send.set(true); return; }
        pending.set(true);
        let (cid, tid, nav) = (cid.clone(), tid.clone(), nav.clone());
        let all = all_values();
        spawn_local(async move {
            let done = |m: Option<String>| { pending.try_set(false); if let Some(m) = m { error.try_set(Some(m)); } };
            if let Some(Choice::New { name, people, country }) = choice.try_get_untracked().filter(|_| has_clients) {
                let f = form.get_untracked();
                let r = api::post::<Value, _>("/api/contract-clients", &json!({
                    "name": name.trim(), "country": country, "currency": f.currency, "paymentTermsDays": f.days.clamp(0, 120),
                    "people": people.iter().filter(|p| !p.name.trim().is_empty() && !p.email.trim().is_empty()).map(|p| json!({ "name": p.name.trim(), "email": p.email.trim(), "role": p.role.trim() })).collect::<Vec<_>>(),
                })).await;
                match r {
                    Ok(v) => {
                        let id = s(&v, "id");
                        let ppl: Vec<Value> = people.iter().filter(|p| !p.name.trim().is_empty() && !p.email.trim().is_empty())
                            .map(|p| json!({ "name": p.name.trim(), "email": p.email.trim().to_lowercase(), "role": p.role.trim() })).collect();
                        clients.update(|cs| cs.push(json!({ "id": id, "name": name.trim(), "status": "Draft", "detail": "", "people": ppl })));
                        // If saving the contract fails below, the client isn't added twice on retry.
                        choice.set(Choice::Existing { client: Some(id), signers: people.iter().filter(|p| p.signs).map(|p| p.email.trim().to_lowercase()).collect() });
                    }
                    Err(e) => return done(Some(e.error)),
                }
            }
            let filled_body = ct::fill_variables(&body.get_untracked(), &all);
            let filled_title = ct::fill_variables(&title.get_untracked(), &all);
            body.set(filled_body.clone());
            title.set(filled_title.clone());
            let f = form.get_untracked();
            let terms = built.get_untracked().ok().flatten().map(|t| serde_json::to_value(t).unwrap());
            let payload = json!({
                "id": cid, "templateId": tid, "title": filled_title, "body": filled_body, "sequential": sequential.get_untracked(),
                "folderId": Some(folder.get_untracked()).filter(|f| !f.is_empty()),
                "signers": signers.get_untracked().iter().filter(|x| !x.0.trim().is_empty() || !x.1.trim().is_empty()).map(|x| json!({ "name": x.0, "email": x.1 })).collect::<Vec<_>>(),
                "tradingNameId": current_trading.get_untracked()["id"], "layout": if simple { Some("SIMPLE") } else { None }, "kind": f.kind, "terms": terms,
            });
            let id = match api::post::<Value, _>("/api/contracts/save", &payload).await {
                Ok(v) => s(&v, "id"),
                Err(e) => return done(Some(if e.error.is_empty() { "Couldn’t save the contract.".into() } else { e.error })),
            };
            if send {
                // Saved as a draft first: if sending fails (e.g. a placeholder still to fill), the draft is kept and opened.
                match api::post::<Value, _>(&format!("/api/contracts/{}/send", enc(&id)), &json!({})).await {
                    Ok(_) => t.success("Sent for signature"),
                    Err(e) => t.error(format!("Saved as a draft. {}", e.error)),
                }
            } else { t.success("Draft saved"); }
            pending.try_set(false);
            nav(&format!("/contracts/{id}"), Default::default());
        });
    };
    let submit = StoredValue::new(submit);

    // Template select: reloads /contracts/new with the template, keeping the folder and the client.
    let nav = navigate.clone();
    let go_template = move |id: String| {
        let mut q = vec![format!("template={}", enc(&id))];
        let f = folder.get_untracked();
        if !f.is_empty() { q.push(format!("folder={}", enc(&f))); }
        if let Choice::Existing { client: Some(c), .. } = choice.get_untracked() { q.push(format!("client={}", enc(&c))); }
        nav(&format!("/contracts/new?{}", q.join("&")), Default::default());
    };
    let go_template = StoredValue::new(go_template);
    let (it, ib) = (initial_title.clone(), initial_body.clone());
    let change_template = move |id: String| {
        if body.get_untracked() != ib || title.get_untracked() != it { ask_template.set(Some(id)); } else { go_template.with_value(|g| g(id)); }
    };

    // "What happens next" (from what's on the page).
    let me_email = me.as_ref().map(|m| m.1.to_lowercase());
    let steps = move || -> Vec<String> {
        let sg = signers.get();
        let people: Vec<String> = sg.iter().filter(|x| !x.0.trim().is_empty()).map(|x| if Some(x.1.trim().to_lowercase()) == me_email { "you".to_string() } else { first(x.0.trim()) }).collect();
        let verb = |n: &str| if n == "you" { "sign" } else { "signs" };
        let f = form.get();
        let subject = { let t = title.get(); if t.trim().is_empty() { "This contract".to_string() } else { t.trim().to_string() } };
        let order = if people.is_empty() { "Add who signs.".to_string() }
            else if sequential.get() && people.len() > 1 { format!("{}.", people.iter().enumerate().map(|(i, n)| if i == 0 { format!("{} {}", cap(n), verb(n)) } else { format!("then {n} {}", verb(n)) }).collect::<Vec<_>>().join(", ")) }
            else if people.len() == 1 { format!("{} {}.", cap(&people[0]), verb(&people[0])) }
            else { format!("{} get the email at the same time.", cap(&and_list(&people))) };
        let billing = match built.get() {
            Err(e) => format!("{} to see how this contract bills.", e.trim_end_matches('.')),
            Ok(None) => "No fees or schedule: only the contract text and the signatures.".to_string(),
            Ok(Some(t)) => {
                let c = &f.currency;
                let what = match f.kind.as_deref() {
                    Some("HOURLY") => t.hourly.as_ref().map(|h| format!("{subject} is billed at {} / h from approved timesheets.", ct::money(h.rate_cents, c))),
                    Some("MILESTONES") => t.milestones.as_ref().map(|m| format!("Each of the {} milestones is invoiced when it’s delivered ({} in total).", m.len(), ct::money(ct::milestones_total(&t), c))),
                    Some("FIXED") => t.fixed.as_ref().map(|x| format!("{} is invoiced {}.", ct::money(x.price_cents, c), match x.split { 0 => "on delivery".to_string(), 100 => "on signing".to_string(), s => format!("{s}% on signing and {}% on delivery", 100 - s) })),
                    Some("RETAINER") => t.retainer.as_ref().map(|r| format!("{} is invoiced at the start of each month{}.", ct::money(r.fee_cents, c), if r.start.is_empty() { String::new() } else { format!(", from {}", ct::fmt_due(&r.start)) })),
                    _ => None,
                }.unwrap_or_default();
                format!("{what} {}", ct::payable_text(t.common.payment_terms_days))
            }
        };
        let mut out = vec![order, billing, "Once everyone has signed, the PDF is sealed and each signer gets a copy.".to_string()];
        if let Choice::New { name, people, .. } = choice.get() {
            if has_clients && !name.trim().is_empty() {
                out.push(format!("{} is added to People → Clients as “Contract sent” when you send it.", name.trim()));
                let named: Vec<String> = people.iter().filter(|p| !p.name.trim().is_empty()).map(|p| first(p.name.trim())).collect();
                if !named.is_empty() { out.push(format!("{} get portal invites once it’s signed, and {} is ready to invoice.", and_list(&named), name.trim())); }
            }
        }
        out
    };

    let folders_c = folders.clone();
    let folder_select = move || {
        let fs = folders_c.clone();
        view! {
            <div><label class="label" for="c-folder">"Folder"</label>
                <select id="c-folder" class="input" prop:value=move || folder.get() on:change=move |e| folder.set(event_target_value(&e))>
                    <option value="">"No folder"</option>
                    {fs.into_iter().map(|f| { let id = s(&f, "id"); let sel = folder.get_untracked() == id; view! { <option value=id selected=sel>{s(&f, "path")}</option> } }).collect_view()}
                </select>
            </div>
        }
    };
    let has_templates = templates.is_some();
    let tpl_list = templates.clone().unwrap_or_default();
    let tpl_sel = template_id.clone();
    let is_edit = contract_id.is_some();
    let nav_back = navigate.clone();
    let sections = move || body.get().split('\n').filter(|l| l.starts_with("## ") || l.starts_with("### ")).count();

    view! {
        <div class="grid lg:grid-cols-[1fr_420px] gap-4 items-start">
            <div class="flex flex-col gap-4 min-w-0">
                {has_clients.then(|| client_card(clients, choice, Callback::new(set_choice)))}
                {type_card(form, change_terms, hint)}
                <div class="card p-6 flex flex-col gap-4">
                    <div class=if has_templates { "grid gap-3 md:grid-cols-3" } else { "grid gap-3 md:grid-cols-2" }>
                        <div><label class="label" for="c-title">"Title"</label>
                            <input id="c-title" class="input" placeholder="e.g. Services Agreement — Acme Ltd" prop:value=move || title.get()
                                on:input=move |e| { title_by_hand.set(true); title.set(event_target_value(&e)); } /></div>
                        {if has_templates {
                            let none = tpl_sel.is_none();
                            let sel = tpl_sel.clone().unwrap_or_default();
                            view! {
                                <div><label class="label" for="c-template">"Template"</label>
                                    <select id="c-template" class="input" on:change=move |e| { let v = event_target_value(&e); if !v.is_empty() { change_template(v); } }>
                                        {none.then(|| view! { <option value="" selected=true>"No template"</option> })}
                                        {tpl_list.into_iter().map(|t| { let id = s(&t, "id"); let on = id == sel; view! { <option value=id selected=on>{s(&t, "name")}</option> } }).collect_view()}
                                    </select></div>
                                {folder_select()}
                            }.into_any()
                        } else { folder_select().into_any() }}
                    </div>
                    {move || if full.get() {
                        view! {
                            <div>
                                <div class="flex items-center gap-2 mb-1">
                                    <span class="label mb-0 flex-1" id="c-body-label">"Contract"</span>
                                    <button type="button" class="text-xs font-medium text-brand-text hover:underline min-h-[35px]" on:click=move |_| full.set(false)>"Show summary"</button>
                                </div>
                                <RichText value=body label="Contract" placeholder="Write the contract, or start from a template…" id="c-body" />
                                <p class="text-xs leading-[1.5] text-faint mt-1.5">"Formatting is kept on the signing page and in the sealed PDF. Pasted text comes in unformatted."</p>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div class="flex flex-col gap-2">
                                <div class="rounded-xl bg-surface-2 p-4 flex flex-col gap-2">
                                    <h3 class="text-base leading-[1.4] font-semibold">{move || { let t = title.get(); if t.trim().is_empty() { "Untitled contract".to_string() } else { t.trim().to_string() } }}</h3>
                                    <p class="text-sm leading-[1.5] text-muted">{move || if body.get().trim().is_empty() {
                                        view! { "No contract text yet. Open the full editor to write it, or pick a template." }.into_any()
                                    } else {
                                        let n = sections();
                                        view! { "The client, rate and payment terms above are filled into the contract automatically. Edit the clauses here if this contract needs anything special."
                                            {(n > 0).then(|| view! { <span class="text-faint">{format!(" · {n} {}", if n == 1 { "section" } else { "sections" })}</span> })} }.into_any()
                                    }}</p>
                                </div>
                                <button type="button" class="self-start text-sm font-semibold text-brand-text hover:underline min-h-[35px] px-4" on:click=move |_| full.set(true)>"Open full editor"</button>
                            </div>
                        }.into_any()
                    }}
                </div>
            </div>

            <div class="flex flex-col gap-4">
                {move || (!ask_for.get().is_empty()).then(|| view! {
                    <div class="card p-6 flex flex-col gap-3">
                        <div>
                            <h2 class="text-base leading-[1.4] font-semibold">"Template values"</h2>
                            <p class="text-xs text-muted mt-0.5">"Each value replaces its placeholder in the contract."</p>
                        </div>
                        {ask_for.get().into_iter().map(|v| {
                            let (k1, k2) = (v.clone(), v.clone());
                            view! {
                                <div>
                                    <label class="label" for=format!("var-{v}")><span class="rounded bg-brand-subtle px-1.5 py-px text-brand-soft">{format!("{{{{{v}}}}}")}</span></label>
                                    <input id=format!("var-{v}") class="input" maxlength="500" prop:value=move || values.get().get(&k1).cloned().unwrap_or_default()
                                        on:input=move |e| { let x = event_target_value(&e); values.update(|m| { m.insert(k2.clone(), x); }); } />
                                </div>
                            }
                        }).collect_view()}
                        <button class="btn-secondary btn-sm self-start" type="button" on:click=move |_| {
                            let all = all_values();
                            body.update(|x| *x = ct::fill_variables(x, &all));
                            title.update(|x| *x = ct::fill_variables(x, &all));
                        }>"Apply to contract"</button>
                        {move || { let l = left.get(); (!l.is_empty()).then(|| view! {
                            <p class="text-xs text-warning">{format!("Still to fill before sending: {}{}", l.iter().take(4).map(|v| format!("{{{{{v}}}}}")).collect::<Vec<_>>().join(", "), if l.len() > 4 { "…" } else { "" })}</p>
                        }) }}
                    </div>
                })}

                {signers_card(signers, sequential, touched)}

                <section class="card p-6 flex flex-col gap-3" aria-labelledby="next-title">
                    <h2 id="next-title" class="text-base leading-[1.4] font-semibold">"What happens next"</h2>
                    <ol class="flex flex-col gap-2.5">
                        {move || steps().into_iter().enumerate().map(|(i, st)| view! {
                            <li class="flex items-start gap-2.5 text-sm leading-[1.5]">
                                <span class="size-5 shrink-0 mt-px rounded-full border border-brand-text text-brand-text text-xs font-medium grid place-items-center tabular-nums" aria-hidden="true">{i + 1}</span>
                                <span class="min-w-0">{st}</span>
                            </li>
                        }).collect_view()}
                    </ol>
                </section>

                {branding_card(trading_options.clone(), current_trading, trading, trading_picked, hint, branding, locked, simple, pending)}
            </div>

            <div class="lg:col-span-2 flex flex-wrap items-center justify-end gap-3">
                {move || error.get().map(|e| view! { <p class="text-sm text-delayed mr-auto" role="alert">{e}</p> })}
                {is_edit.then(|| { let nb = nav_back.clone(); view! { <button type="button" class="btn-ghost" on:click=move |_| { let _ = window().history().map(|h| h.back()); let _ = &nb; }>"Cancel"</button> } })}
                <button type="button" class="btn-secondary" disabled=move || pending.get() on:click=move |_| submit.with_value(|f| f(false, false))>{move || if pending.get() { "Saving…" } else { "Save draft" }}</button>
                <button type="button" class="btn-primary" disabled=move || pending.get() on:click=move |_| submit.with_value(|f| f(true, false))>"Send for signature"</button>
            </div>
        </div>
        {move || ask_send.get().then(|| view! {
            <Confirm title="Send for signature?" body="The draft is saved, then signers get an email with their personal link. The contract text is locked once sent." confirm_label="Send"
                on_confirm=Callback::new(move |_| { ask_send.set(false); submit.with_value(|f| f(true, true)); }) on_cancel=Callback::new(move |_| ask_send.set(false)) />
        })}
        {move || ask_template.get().map(|id| view! {
            <Confirm title="Switch template?" body="The contract text is replaced with the template’s. The client, terms and signers stay." confirm_label="Switch"
                on_confirm=Callback::new(move |_| { ask_template.set(None); let id = id.clone(); go_template.with_value(|g| g(id)); }) on_cancel=Callback::new(move |_| ask_template.set(None)) />
        })}
    }
}

/// Signer problems in order (ContractEditor `problem`).
fn signer_problems(list: &[(String, String)]) -> Vec<Option<&'static str>> {
    let emails: Vec<String> = list.iter().map(|x| x.1.trim().to_lowercase()).collect();
    list.iter().enumerate().map(|(i, x)| {
        let e = x.1.trim();
        if e.is_empty() && x.0.trim().is_empty() { return None; }
        if x.0.trim().is_empty() { return Some("Add the signer’s full name"); }
        if !email_like(e) { return Some("Enter a valid email address"); }
        if emails.iter().position(|y| *y == e.to_lowercase()) != Some(i) { return Some("This person is already a signer"); }
        None
    }).collect()
}

fn signers_card(signers: RwSignal<Vec<(String, String)>>, sequential: RwSignal<bool>, touched: RwSignal<bool>) -> impl IntoView {
    let set = move |i: usize, name: Option<String>, email: Option<String>| signers.update(|l| { if let Some(x) = l.get_mut(i) { if let Some(n) = name { x.0 = n; } if let Some(e) = email { x.1 = e; } } });
    let mv = move |i: usize, up: bool| signers.update(|l| { let j = if up { i - 1 } else { i + 1 }; l.swap(i, j); });
    // Rows are rebuilt only when one is added or removed, so typing never loses focus.
    let len = Memo::new(move |_| signers.with(|l| l.len()));
    let row = move |i: usize| signers.with(|l| l.get(i).cloned().unwrap_or_default());
    let err = move |i: usize| -> Option<&'static str> {
        let l = signers.get();
        let x = l.get(i).cloned().unwrap_or_default();
        if touched.get() || (!x.1.is_empty() && !x.0.is_empty()) { signer_problems(&l).get(i).copied().flatten() } else { None }
    };
    view! {
        <section class="card p-6 flex flex-col gap-4" aria-labelledby="signers-title">
            <div class="flex items-start gap-3">
                <div class="flex-1">
                    <h2 id="signers-title" class="text-base leading-[1.4] font-semibold">"Signers "<span class="text-muted font-normal">{move || format!("· {}", len.get())}</span></h2>
                    <p class="text-xs leading-[1.5] text-muted">{move || if sequential.get() { "Each signer gets the email after the one before has signed." } else { "Everyone gets the email at the same time." }}</p>
                </div>
                <label class="flex items-center gap-2 text-xs font-medium whitespace-nowrap min-h-[35px]">
                    "Sign in order "
                    <button type="button" role="switch" aria-checked=move || sequential.get().to_string() aria-label="Signers sign in order" on:click=move |_| sequential.update(|v| *v = !*v)
                        class=move || format!("relative shrink-0 rounded-full transition-colors duration-300 h-5 w-9 {}", if sequential.get() { "bg-brand" } else { "bg-line-strong" })>
                        <span class=move || format!("absolute top-0.5 rounded-full bg-white shadow transition-[left] duration-300 size-4 {}", if sequential.get() { "left-[18px]" } else { "left-0.5" })></span>
                    </button>
                </label>
            </div>
            <ol class="flex flex-col gap-3">
                {move || (0..len.get()).map(|i| {
                    let n = len.get_untracked();
                    view! {
                        <li class=move || if err(i).is_some() { "rounded-xl border bg-surface-2 p-3 flex flex-col gap-2 border-delayed/60" } else { "rounded-xl border bg-surface-2 p-3 flex flex-col gap-2 border-line" }>
                            <div class="flex items-center gap-2">
                                <span class="size-6 shrink-0 rounded-full bg-brand-subtle text-brand-text text-xs font-semibold grid place-items-center tabular-nums" aria-hidden="true">{i + 1}</span>
                                <p class="flex-1 text-xs font-medium text-muted">{move || if sequential.get() { if i == 0 { "Signs first".to_string() } else { format!("Signs after signer {i}") } } else { format!("Signer {}", i + 1) }}</p>
                                {move || (sequential.get() && n > 1).then(|| view! {
                                    <button type="button" aria-label=format!("Move signer {} up", i + 1) disabled=i == 0 on:click=move |_| mv(i, true)
                                        class="size-control grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover disabled:opacity-30"><Svg html=lucide(ic::ARROW_UP, "size-4") /></button>
                                    <button type="button" aria-label=format!("Move signer {} down", i + 1) disabled=i + 1 == n on:click=move |_| mv(i, false)
                                        class="size-control grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover disabled:opacity-30"><Svg html=lucide(ic::ARROW_DOWN, "size-4") /></button>
                                })}
                                <button type="button" aria-label=format!("Remove signer {}", i + 1) disabled=n == 1 on:click=move |_| signers.update(|l| { l.remove(i); })
                                    class="size-control grid place-items-center rounded-full text-muted hover:text-delayed hover:bg-hover disabled:opacity-30"><Svg html=lucide(ui::lucide::X, "size-4") /></button>
                            </div>
                            <input class="input bg-surface" placeholder="Full name" aria-label=format!("Signer {} name", i + 1) autocomplete="off" prop:value=move || row(i).0
                                on:input=move |e| set(i, Some(event_target_value(&e)), None) />
                            <input class="input bg-surface" placeholder="name@company.com" aria-label=format!("Signer {} email", i + 1) type="email" autocomplete="off" prop:value=move || row(i).1
                                aria-invalid=move || err(i).is_some().to_string() on:input=move |e| set(i, None, Some(event_target_value(&e))) />
                            {move || err(i).map(|e| view! { <p id=format!("signer-{i}-err") class="text-xs text-delayed">{e}</p> })}
                        </li>
                    }
                }).collect_view()}
            </ol>
            <button type="button" class="btn-secondary btn-sm self-start" on:click=move |_| signers.update(|l| l.push((String::new(), String::new())))>
                <Svg html=lucide(ui::lucide::PLUS, "size-3.5") />"Add signer"</button>
            <p class="text-xs leading-[1.5] text-faint">"Workspace members sign while logged in. External signers confirm who they are with a one-time code sent to their email."</p>
        </section>
    }
}

fn client_card(clients: RwSignal<Vec<Value>>, value: RwSignal<Choice>, on_change: Callback<Choice>) -> impl IntoView {
    let mode = Memo::new(move |_| match value.get() { Choice::Existing { .. } => "existing", Choice::New { .. } => "new", Choice::None => "none" });
    let toggle = move |m: &'static str| {
        if mode.get_untracked() == m { return; }
        on_change.run(match m { "existing" => Choice::Existing { client: None, signers: vec![] }, "none" => Choice::None, _ => new_client_choice() });
    };
    // New client: one change at a time to the current company, people and country.
    let upd = move |f: Box<dyn FnOnce(&mut String, &mut Vec<Person>, &mut String)>| {
        if let Choice::New { mut name, mut people, mut country } = value.get_untracked() { f(&mut name, &mut people, &mut country); on_change.run(Choice::New { name, people, country }); }
    };
    let new_name = move || match value.get() { Choice::New { name, .. } => name, _ => String::new() };
    let person = move |i: usize| match value.get() { Choice::New { people, .. } => people.get(i).cloned().unwrap_or_else(blank_person), _ => blank_person() };
    let n_people = Memo::new(move |_| match value.get() { Choice::New { people, .. } => people.len(), _ => 0 });
    let country0 = Memo::new(move |_| match value.get() { Choice::New { country, .. } => country, _ => String::new() });
    let existing_client = Memo::new(move |_| match value.get() { Choice::Existing { client, .. } => client, _ => None });
    let existing_signers = move || match value.get() { Choice::Existing { signers, .. } => signers, _ => vec![] };
    let pick = Callback::new(move |id: String| {
        let c = clients.get_untracked().into_iter().find(|x| s(x, "id") == id);
        let people = c.as_ref().map(|c| arr(c, "people")).unwrap_or_default();
        let signer = people.iter().find(|p| p["role"].as_str().is_some_and(|r| r.to_lowercase().contains("sign"))).or(people.first());
        on_change.run(Choice::Existing { client: Some(id), signers: signer.map(|p| vec![s(p, "email")]).unwrap_or_default() });
    });
    view! {
        <section class="card p-6 flex flex-col gap-4" aria-labelledby="cc-title">
            <div class="flex flex-wrap items-start gap-3">
                <div class="flex-1 min-w-0">
                    <h2 id="cc-title" class="text-base leading-[1.4] font-semibold">"Who is it with?"</h2>
                    <p class="text-xs leading-[1.5] text-muted">"A client, or just a contract on its own."</p>
                </div>
                <div class="seg" role="radiogroup" aria-label="Client">
                    {[("existing", "Existing client"), ("new", "New client"), ("none", "Just a contract")].into_iter().map(|(m, label)| view! {
                        <button type="button" role="radio" aria-checked=move || (mode.get() == m).to_string() on:click=move |_| toggle(m)
                            class=move || if mode.get() == m { "seg-item px-4 seg-on" } else { "seg-item px-4" }>{label}</button>
                    }).collect_view()}
                </div>
            </div>
            {move || match mode.get() {
                "none" => view! { <p class="text-xs leading-[1.5] text-muted">"Not linked to a client or a contractor. Add whoever signs under Signers."</p> }.into_any(),
                "existing" => view! {
                    {move || if clients.with(|c| c.is_empty()) {
                        view! { <p class="text-xs text-muted">"No clients yet. Switch to New client to add one with this contract."</p> }.into_any()
                    } else { client_picker(clients.into(), existing_client.into(), pick).into_any() }}
                    {move || {
                        let current = clients.get().into_iter().find(|c| Some(s(c, "id")) == existing_client.get())?;
                        let people = arr(&current, "people");
                        let cname = s(&current, "name");
                        if people.is_empty() {
                            return Some(view! { <p class="text-xs text-muted">{format!("{cname} has no people yet. Add the signer under Signers, or add people in People → Clients.")}</p> }.into_any());
                        }
                        let cid = s(&current, "id");
                        Some(view! {
                            <fieldset class="flex flex-col gap-2">
                                <legend class="label">{format!("Who signs for {cname}?")}</legend>
                                {people.into_iter().map(|p| {
                                    let email = s(&p, "email");
                                    let (em1, em2, cid) = (email.clone(), email.clone(), cid.clone());
                                    let role = p["role"].as_str().filter(|r| !r.is_empty()).map(|r| format!("{r} · {email}")).unwrap_or(email.clone());
                                    view! {
                                        <label class="flex items-center gap-3 rounded-lg px-1 py-1.5 cursor-pointer">
                                            <input type="checkbox" class="size-4 accent-[var(--color-brand)]" prop:checked=move || existing_signers().contains(&em1) on:change=move |_| {
                                                let sg = existing_signers();
                                                let next: Vec<String> = if sg.contains(&em2) { sg.into_iter().filter(|e| *e != em2).collect() } else { sg.into_iter().chain([em2.clone()]).collect() };
                                                on_change.run(Choice::Existing { client: Some(cid.clone()), signers: next });
                                            } />
                                            <span class="size-7 rounded-full bg-avatar text-ink grid place-items-center text-xs font-medium shrink-0" aria-hidden="true">{initials(&s(&p, "name"))}</span>
                                            <span class="flex-1 min-w-0">
                                                <span class="block text-sm leading-[1.4]">{s(&p, "name")}</span>
                                                <span class="block text-xs leading-[1.5] text-muted truncate">{role}</span>
                                            </span>
                                        </label>
                                    }
                                }).collect_view()}
                            </fieldset>
                        }.into_any())
                    }}
                }.into_any(),
                _ => view! {
                    <div class="grid gap-3 sm:grid-cols-2">
                        <div><label class="label" for="cc-name">"Company name"</label>
                            <input id="cc-name" class="input" maxlength="80" placeholder="e.g. Acme Ltd" prop:value=new_name
                                on:input=move |e| { let v = event_target_value(&e); upd(Box::new(move |n, _, _| *n = v)) } /></div>
                        <div><label class="label" for="cc-country">"Country"</label>
                            <select id="cc-country" class="input" on:change=move |e| { let v = event_target_value(&e); upd(Box::new(move |_, _, c| *c = v)) }>
                                {COUNTRIES.iter().map(|(c, n)| view! { <option value=*c selected=country0.get_untracked() == *c>{*n}</option> }).collect_view()}
                                <option value="" selected=country0.get_untracked().is_empty()>"Other"</option>
                            </select></div>
                    </div>
                    <div class="flex flex-col gap-2">
                        <p class="text-sm font-semibold">{move || { let n = new_name(); format!("People at {}", if n.trim().is_empty() { "the client".to_string() } else { n.trim().to_string() }) }}</p>
                        <div class="hidden sm:grid grid-cols-[1fr_1.2fr_1fr_48px_44px] gap-3 text-xs font-medium text-muted" aria-hidden="true"><span>"Name"</span><span>"Work email"</span><span>"Role"</span><span>"Signs"</span><span></span></div>
                        {move || { let n = n_people.get(); (0..n).map(|i| view! {
                            <fieldset class="grid grid-cols-1 sm:grid-cols-[1fr_1.2fr_1fr_48px_44px] gap-3 items-center">
                                <legend class="sr-only">{format!("Person {}", i + 1)}</legend>
                                <input class="input" aria-label=format!("Person {} name", i + 1) placeholder="Full name" maxlength="80" prop:value=move || person(i).name
                                    on:input=move |e| { let v = event_target_value(&e); upd(Box::new(move |_, p, _| p[i].name = v)) } />
                                <input class="input" type="email" aria-label=format!("Person {} work email", i + 1) placeholder="name@company.com" maxlength="160" prop:value=move || person(i).email
                                    on:input=move |e| { let v = event_target_value(&e); upd(Box::new(move |_, p, _| p[i].email = v)) } />
                                <input class="input" aria-label=format!("Person {} role", i + 1) placeholder="Role" maxlength="80" prop:value=move || person(i).role
                                    on:input=move |e| { let v = event_target_value(&e); upd(Box::new(move |_, p, _| p[i].role = v)) } />
                                <label class="grid place-items-center h-11"><input type="checkbox" class="size-4 accent-[var(--color-brand)]" aria-label=format!("Person {} signs the contract", i + 1)
                                    prop:checked=move || person(i).signs on:change=move |e| { let v = event_target_checked(&e); upd(Box::new(move |_, p, _| p[i].signs = v)) } /></label>
                                <button type="button" class="size-11 grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg disabled:opacity-40" aria-label=format!("Remove person {}", i + 1)
                                    disabled=n == 1 on:click=move |_| upd(Box::new(move |_, p, _| { p.remove(i); }))>
                                    <Svg html=lucide(ui::lucide::X, "size-4") /></button>
                            </fieldset>
                        }).collect_view() }}
                        {move || (n_people.get() < 20).then(|| view! {
                            <button type="button" class="self-start text-sm font-semibold text-brand-text hover:underline px-1"
                                on:click=move |_| upd(Box::new(|_, p, _| p.push(blank_person())))>"+ Add another person"</button>
                        })}
                        <p class="text-xs leading-[1.5] text-muted">"The client and everyone listed are added to People → Clients when you save. Ticked people sign the contract. The billing email is taken from the person who signs the contract."</p>
                    </div>
                }.into_any(),
            }}
        </section>
    }
}

/// Input with a currency symbol in front and an optional unit after.
fn affixed(id: Option<&'static str>, label: Option<String>, prefix: Option<Memo<&'static str>>, suffix: Option<&'static str>, value: Signal<String>, placeholder: &'static str, set: impl Fn(String) + 'static) -> impl IntoView {
    let cls = format!("input tabular-nums{}{}", if prefix.is_some() { " pl-7" } else { "" }, if suffix.is_some() { " pr-11" } else { "" });
    let problem = move || prefix.and(ct::money_problem(&value.get()));
    let prefix_text = move || prefix.map(|p| p.get()).unwrap_or("");
    view! {
        <div class="relative">
            {prefix.map(|_| view! { <span class="pointer-events-none absolute left-4 top-[22px] -translate-y-1/2 text-sm text-fg" aria-hidden="true">{prefix_text}</span> })}
            <input id=id aria-label=label class=cls inputmode="decimal" autocomplete="off" placeholder=placeholder prop:value=move || value.get()
                aria-invalid=move || problem().is_some().then_some("true") on:input=move |e| set(event_target_value(&e)) />
            {move || problem().map(|p| view! { <p role="alert" class="mt-1 text-xs leading-[1.5] text-delayed">{p}</p> })}
            {suffix.map(|s| view! { <span class="pointer-events-none absolute right-4 top-[22px] -translate-y-1/2 text-sm text-muted" aria-hidden="true">{s}</span> })}
        </div>
    }
}

fn type_card(form: RwSignal<Form>, change: impl Fn(Box<dyn FnOnce(&mut Form)>) + Copy + Send + Sync + 'static, hint: RwSignal<Hint>) -> impl IntoView {
    let kind = Memo::new(move |_| form.get().kind);
    let ms_len = Memo::new(move |_| form.with(|f| f.milestones.len()));
    let sym = Memo::new(move |_| ct::currency_symbol(&form.get().currency));
    let field = move |get: fn(&Form) -> String| Signal::derive(move || get(&form.get()));
    view! {
        <section class="card p-6 flex flex-col gap-4" aria-labelledby="ct-title">
            <div>
                <h2 id="ct-title" class="text-base leading-[1.4] font-semibold">"Contract type"</h2>
                <p class="text-xs leading-[1.5] text-muted">"Shapes the payment terms and the schedule page. You can still edit the contract text."</p>
            </div>
            <div role="radiogroup" aria-labelledby="ct-title" class="seg self-start w-fit overflow-x-auto">
                {ct::KINDS.iter().map(|k| {
                    let k = *k;
                    view! {
                        <button type="button" role="radio" aria-checked=move || (kind.get().as_deref() == Some(k)).to_string()
                            class=move || if kind.get().as_deref() == Some(k) { "seg-item seg-on" } else { "seg-item" }
                            on:click=move |_| change(Box::new(move |f| {
                                // Switching type keeps terms someone chose, but moves an untouched default to the new type's default.
                                if f.days == default_days(f.kind.as_deref()) { f.days = default_days(Some(k)); }
                                f.kind = Some(k.to_string());
                            }))>{ct::kind_label(k)}</button>
                    }
                }).collect_view()}
            </div>
            {move || kind.get().is_none().then(|| view! { <p class="text-xs leading-[1.5] text-muted">"This contract has no type: its text is used as written. Pick a type to add a schedule made from its terms."</p> })}
            {move || match kind.get().as_deref() {
                Some("MILESTONES") => view! {
                    <div class="flex flex-col gap-2">
                        <h3 class="text-sm leading-[1.4] font-semibold">"Milestones"</h3>
                        <div class="hidden sm:grid grid-cols-[1fr_160px_140px_35px] gap-3 text-xs font-medium text-muted" aria-hidden="true"><span>"Milestone"</span><span>"Due"</span><span>"Fee"</span><span></span></div>
                        <ol class="flex flex-col gap-2">
                            {move || { let n = ms_len.get(); (0..n).map(|i| {
                                let ms = move || form.with(|f| f.milestones.get(i).cloned().unwrap_or_default());
                                view! {
                                    <li class="grid grid-cols-2 sm:grid-cols-[1fr_160px_140px_35px] gap-3 items-center">
                                        <div class="relative col-span-2 sm:col-span-1">
                                            <span class="pointer-events-none absolute left-4 top-1/2 -translate-y-1/2 text-sm text-fg tabular-nums" aria-hidden="true">{format!("{} ·", i + 1)}</span>
                                            <input class="input pl-10" aria-label=format!("Milestone {} name", i + 1) maxlength="120" placeholder="Milestone name" prop:value=move || ms().title
                                                on:input=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.milestones[i].title = v)) } />
                                        </div>
                                        <input class="input" type="date" aria-label=format!("Milestone {} due date", i + 1) prop:value=move || ms().due
                                            on:input=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.milestones[i].due = v)) } />
                                        {affixed(None, Some(format!("Milestone {} fee", i + 1)), Some(sym), None, Signal::derive(move || ms().fee), "0",
                                            move |v| change(Box::new(move |f| f.milestones[i].fee = v)))}
                                        <button type="button" aria-label=format!("Remove milestone {}", i + 1) disabled=n == 1 on:click=move |_| change(Box::new(move |f| { f.milestones.remove(i); }))
                                            class="hidden sm:grid size-control place-items-center rounded-full text-muted hover:text-delayed hover:bg-hover disabled:opacity-30"><Svg html=lucide(ui::lucide::X, "size-4") /></button>
                                    </li>
                                }
                            }).collect_view() }}
                        </ol>
                        <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
                            <button type="button" class="inline-flex items-center gap-1 min-h-[35px] text-xs font-medium text-brand-text hover:underline disabled:opacity-40"
                                disabled=move || form.with(|f| f.milestones.len() >= 30) on:click=move |_| change(Box::new(|f| f.milestones.push(Ms::default())))>
                                <Svg html=lucide(ui::lucide::PLUS, "size-3.5") />"Add milestone"</button>
                            <p class="ml-auto text-xs leading-[1.5] text-muted">{move || { let f = form.get(); format!("Total {} + VAT · each milestone is invoiced once when it’s delivered",
                                ct::money(f.milestones.iter().map(|m| ct::money_cents(&m.fee).unwrap_or(0)).sum(), &f.currency)) }}</p>
                        </div>
                    </div>
                }.into_any(),
                Some("FIXED") => view! {
                    <div class="flex flex-col gap-3">
                        <h3 class="text-sm leading-[1.4] font-semibold">"Price and deadline"</h3>
                        <div class="grid gap-3 sm:grid-cols-[1fr_160px_140px]">
                            <div><label class="label" for="ct-price">"Total price"</label>{affixed(Some("ct-price"), None, Some(sym), None, field(|f| f.price.clone()), "0", move |v| change(Box::new(move |f| f.price = v)))}</div>
                            <div><label class="label" for="ct-deadline">"Deadline"</label><input id="ct-deadline" class="input" type="date" prop:value=move || form.get().deadline
                                on:input=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.deadline = v)) } /></div>
                            <div><label class="label" for="ct-split">"Paid"</label>
                                <select id="ct-split" class="input" on:change=move |e| { let v: i64 = event_target_value(&e).parse().unwrap_or(50); change(Box::new(move |f| f.split = v)) }>
                                    {ct::SPLITS.iter().map(|sp| view! { <option value=sp.to_string() selected=move || form.get().split == *sp>{ct::split_label(*sp)}</option> }).collect_view()}
                                </select></div>
                        </div>
                        <div><label class="label" for="ct-deliv">"What’s delivered"</label>
                            <input id="ct-deliv" class="input" maxlength="300" placeholder="e.g. Payments orchestration layer — Schedule A" prop:value=move || form.get().deliverables
                                on:input=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.deliverables = v)) } /></div>
                        {move || { let f = form.get(); ct::money_cents(&f.price).map(|price| {
                            let first = (price as f64 * f.split as f64 / 100.0).round() as i64;
                            let c = &f.currency;
                            view! { <p class="text-xs leading-[1.5] text-muted">{format!("{} · + VAT.", match f.split {
                                0 => format!("{} on delivery", ct::money(price, c)), 100 => format!("{} on signing", ct::money(price, c)),
                                _ => format!("{} on signing, {} on delivery", ct::money(first, c), ct::money(price - first, c)) })}</p> }
                        }) }}
                    </div>
                }.into_any(),
                Some("HOURLY") => view! {
                    <div class="flex flex-col gap-3">
                        <h3 class="text-sm leading-[1.4] font-semibold">"Rate and billing"</h3>
                        <div class="grid gap-3 sm:grid-cols-[1fr_160px_140px]">
                            <div><span class="label">"Billed from"</span>
                                <p class="input flex items-center text-muted truncate">{move || format!("Approved timesheets · {}", hint.get().name.map(|n| format!("{n}’s rate")).unwrap_or("the client’s rate".into()))}</p></div>
                            <div><label class="label" for="ct-rate">"Hourly rate"</label>{affixed(Some("ct-rate"), None, Some(sym), Some("/ h"), field(|f| f.rate.clone()), "0", move |v| change(Box::new(move |f| f.rate = v)))}</div>
                            <div><label class="label" for="ct-est">"Estimate"</label>{affixed(Some("ct-est"), None, None, Some("h"), field(|f| f.estimate.clone()), "0", move |v| change(Box::new(move |f| f.estimate = v)))}</div>
                        </div>
                        {move || { let h = hint.get(); let f = form.get(); h.rate.filter(|r| ct::money_cents(&f.rate) != Some(*r)).map(|r| view! {
                            <p class="text-xs leading-[1.5] text-muted">{format!("{}’s billing rate is {} / h. ", h.name.clone().unwrap_or("The client".into()), ct::money(r, &f.currency))}
                                <button type="button" class="font-medium text-brand-text hover:underline" on:click=move |_| change(Box::new(move |f| f.rate = amount(r)))>"Use it"</button></p>
                        }) }}
                        <div><label class="label" for="ct-cap">"Cap"</label>
                            <input id="ct-cap" class="input" maxlength="200" placeholder="No cap · ask before going over the estimate" prop:value=move || form.get().cap
                                on:input=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.cap = v)) } /></div>
                        <p class="text-xs leading-[1.5] text-muted">"Invoiced every 2 weeks with the hours approved in that pay period · + VAT."</p>
                    </div>
                }.into_any(),
                Some("RETAINER") => view! {
                    <div class="flex flex-col gap-3">
                        <h3 class="text-sm leading-[1.4] font-semibold">"Monthly retainer"</h3>
                        <div class="grid gap-3 sm:grid-cols-[1fr_160px_140px]">
                            <div><label class="label" for="ct-fee">"Monthly fee"</label>{affixed(Some("ct-fee"), None, Some(sym), Some("/ mo"), field(|f| f.fee.clone()), "0", move |v| change(Box::new(move |f| f.fee = v)))}</div>
                            <div><label class="label" for="ct-start">"First month"</label><input id="ct-start" class="input" type="date" prop:value=move || form.get().start
                                on:input=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.start = v)) } /></div>
                            <div><label class="label" for="ct-incl">"Hours included"</label>{affixed(Some("ct-incl"), None, None, Some("h"), field(|f| f.included.clone()), "—", move |v| change(Box::new(move |f| f.included = v)))}</div>
                        </div>
                        <p class="text-xs leading-[1.5] text-muted">{move || { let f = form.get(); match ct::money_cents(&f.fee) {
                            Some(c) => format!("{} invoiced at the start of each month · + VAT.", ct::money(c, &f.currency)), None => "Invoiced at the start of each month · + VAT.".into() } }}</p>
                    </div>
                }.into_any(),
                Some("LEGAL") => view! { <p class="text-xs leading-[1.5] text-muted">"No fees or schedule: for NDAs, data-processing agreements and terms. The contract text and signatures only."</p> }.into_any(),
                _ => ().into_any(),
            }}
            {move || kind.get().filter(|k| k != "LEGAL").map(|_| view! {
                <div class="grid gap-3 sm:grid-cols-[1fr_160px]">
                    <div><label class="label" for="ct-terms">"Payment terms"</label>
                        <select id="ct-terms" class="input" on:change=move |e| { let v: i64 = event_target_value(&e).parse().unwrap_or(0); change(Box::new(move |f| f.days = v)) }>
                            {move || { let cur = form.get().days; let mut ds: Vec<i64> = ct::PAYMENT_DAYS.to_vec(); if !ds.contains(&cur) { ds.push(cur); } ds.sort();
                                ds.into_iter().map(|d| view! { <option value=d.to_string() selected=d == cur>{ct::payment_terms_label(d)}</option> }).collect_view() }}
                        </select></div>
                    <div><label class="label" for="ct-cur">"Currency"</label>
                        <select id="ct-cur" class="input" on:change=move |e| { let v = event_target_value(&e); change(Box::new(move |f| f.currency = v)) }>
                            {ct::CURRENCIES.iter().map(|c| view! { <option value=*c selected=move || form.get().currency == *c>{format!("{c} · {}", ct::currency_symbol(c))}</option> }).collect_view()}
                        </select></div>
                </div>
            })}
        </section>
    }
}

#[allow(clippy::too_many_arguments)]
fn branding_card(options: Vec<Value>, current: Memo<Value>, trading: RwSignal<Option<String>>, picked: RwSignal<bool>, hint: RwSignal<Hint>, branding: Value, locked: bool, simple: bool, busy: RwSignal<bool>) -> impl IntoView {
    let logo = branding["logo"]["name"].as_str().map(String::from);
    let letter = branding["letterhead"]["name"].as_str().map(String::from);
    let clean = |n: String| n.replace('™', "");
    let note = if locked { "This contract uses its template’s logo and page template. Only the template can change them." }
        else { "Follows the client’s trading name: logo, page template and legal footer. Uploading a different logo or page template for one contract isn’t in the Rust build yet." };
    let (logo2, letter2) = (logo.clone(), letter.clone());
    view! {
        <section class="card p-5 flex flex-col gap-4" aria-labelledby="branding-title">
            <div>
                <h2 id="branding-title" class="text-base leading-[1.4] font-semibold">"Branding"</h2>
                <p class="text-xs leading-[1.5] text-muted">"Shown on every page of the PDF and on the signing page."</p>
            </div>
            <fieldset class="flex flex-col gap-2">
                <legend class="text-xs leading-[1.5] text-muted mb-2">"Trading as"</legend>
                <div role="radiogroup" aria-label="Trading as" class="flex flex-col gap-4">
                    {options.into_iter().map(|o| {
                        let id = o["id"].as_str().map(String::from);
                        let (id1, id2, id3) = (id.clone(), id.clone(), id.clone());
                        let on = move || trading.get() == id1 || (trading.get().is_none() && id1.is_none());
                        let on2 = on.clone();
                        let o2 = o.clone();
                        let sub = move || {
                            let h = hint.get();
                            [Some(kind_label(&o2).to_string()), o2["id"].is_null().then(|| "the default".to_string()),
                             (id3.is_some() && id3 == h.id).then(|| format!("{}’s default", h.name.clone().unwrap_or("the client".into())))].into_iter().flatten().collect::<Vec<_>>().join(" · ")
                        };
                        view! {
                            <label class=move || format!("flex items-center gap-3 rounded-xl border px-3 py-3.5 min-h-16 transition-colors {} {}",
                                if on() { "bg-brand-subtle border-focus" } else { "bg-surface-2 border-transparent hover:bg-hover" }, if busy.get() { "cursor-default" } else { "cursor-pointer" })>
                                <input type="radio" name="contract-trading" class="peer sr-only" prop:checked=on2 disabled=move || busy.get() on:change=move |_| { picked.set(true); trading.set(id2.clone()); } />
                                <span class=move || format!("size-4 shrink-0 rounded-full border-2 grid place-items-center peer-focus-visible:ring-2 peer-focus-visible:ring-focus {}", if trading.get() == id { "border-brand-600 bg-brand-600" } else { "border-line-strong" }) aria-hidden="true">
                                    <span class="size-1.5 rounded-full bg-white"></span>
                                </span>
                                {brand_mark(&o, 32, "rounded-lg")}
                                <span class="flex-1 min-w-0 flex flex-col">
                                    <span class="text-sm leading-[1.5] font-semibold truncate">{s(&o, "name")}</span>
                                    <span class="text-xs leading-[1.5] text-muted truncate">{sub}</span>
                                </span>
                            </label>
                        }
                    }).collect_view()}
                </div>
            </fieldset>
            <div class="flex flex-col gap-2">
                <span class="text-xs leading-[1.5] text-muted">"Logo"</span>
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-hover bg-surface-2 p-3">
                    <span class="size-9 shrink-0 rounded-md bg-white grid place-items-center overflow-hidden">{move || brand_mark(&current.get(), 36, "rounded-[10px]")}</span>
                    <span class="flex-1 min-w-[140px] flex flex-col">
                        <span class="text-sm leading-[1.5] font-semibold truncate">{move || logo.clone().unwrap_or_else(|| { let c = current.get(); c["logoName"].as_str().map(String::from).unwrap_or(s(&c, "name")) })}</span>
                        <span class="text-xs leading-[1.5] text-muted">{move || if logo2.is_some() { "PNG · this contract only".to_string() } else {
                            let c = current.get(); format!("From {}{}", clean(s(&c, "name")), if c["logoName"].is_string() { " · PNG" } else { "" }) }}</span>
                    </span>
                    {locked.then(|| view! { <span aria-label="Locked by the template"><Svg html=lucide(ui::lucide::LOCK, "size-4 text-muted shrink-0") /></span> })}
                </div>
            </div>
            <div class="flex flex-col gap-2">
                <span class="text-xs leading-[1.5] text-muted">"Page template"</span>
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-hover bg-surface-2 p-3">
                    {if letter.is_none() && simple {
                        view! { <span class="h-10 w-8 shrink-0 rounded-sm bg-white flex flex-col gap-[3px] p-1" aria-hidden="true">
                            <span class="h-[3px] w-full rounded-[1px] bg-[#1268DC]"></span>
                            {[100, 80, 100, 60, 90].into_iter().map(|w| view! { <span class="h-[2px] rounded-[1px] bg-[#C9CED6]" style=format!("width: {w}%")></span> }).collect_view()}
                        </span> }.into_any()
                    } else {
                        view! { <span class="h-10 w-8 shrink-0 rounded-sm bg-white grid place-items-center"><Svg html=lucide(ui::lucide::FILE_TEXT, if letter.is_some() { "size-4 text-brand" } else { "size-4 text-ink/40" }) /></span> }.into_any()
                    }}
                    <span class="flex-1 min-w-[140px] flex flex-col">
                        <span class="text-sm leading-[1.5] font-semibold truncate">{move || match &letter2 { Some(n) => n.clone(), None if simple => format!("Simple · {}", clean(s(&current.get(), "name"))), None => "No page template".into() }}</span>
                        <span class="text-xs leading-[1.5] text-muted">{if letter.is_some() { "PDF · A4" } else if simple { "Default · A4" } else { "PDF, up to 5 MB" }}</span>
                    </span>
                    {locked.then(|| view! { <span aria-label="Locked by the template"><Svg html=lucide(ui::lucide::LOCK, "size-4 text-muted shrink-0") /></span> })}
                </div>
            </div>
            <p class="text-xs leading-[1.5] text-muted">{note}</p>
        </section>
    }
}
