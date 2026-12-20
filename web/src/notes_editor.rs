//! Notes, part 2: the page editor (src/components/notes/PageEditor.tsx, Blocks.tsx, SharePopover.tsx, HistoryModal.tsx).
//! The block being edited is a plain-text textarea holding the raw inline syntax; every other block renders
//! formatted. Nothing is ever rendered as HTML. Autosave runs 0.8 s after typing stops and compares versions,
//! so a newer save by someone else shows the conflict bar instead of being overwritten.
//! Not ported: live presence, "is typing" and instant updates from other people (no socket server in the Rust
//! build yet), and the phone sheets.
use super::*;
use leptos::web_sys::{HtmlElement, HtmlTextAreaElement};
use std::collections::HashMap;

/// Lucide bodies for the slash menu and the editor chrome.
mod ic {
    pub const TABLE: &str = r#"<path d="M12 3v18"/><rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/><path d="M3 15h18"/>"#;
    pub const TYPE: &str = r#"<polyline points="4 7 4 4 20 4 20 7"/><line x1="9" x2="15" y1="20" y2="20"/><line x1="12" x2="12" y1="4" y2="20"/>"#;
    pub const HEADING_1: &str = r#"<path d="M4 12h8"/><path d="M4 18V6"/><path d="M12 18V6"/><path d="m17 12 3-2v8"/>"#;
    pub const HEADING_3: &str = r#"<path d="M4 12h8"/><path d="M4 18V6"/><path d="M12 18V6"/><path d="M17.5 10.5c1.7-1 3.5 0 3.5 1.5a2 2 0 0 1-2 2"/><path d="M17 17.5c2 1.5 4 .3 4-1.5a2 2 0 0 0-2-2"/>"#;
    pub const LIST: &str = r#"<path d="M3 12h.01"/><path d="M3 18h.01"/><path d="M3 6h.01"/><path d="M8 12h13"/><path d="M8 18h13"/><path d="M8 6h13"/>"#;
    pub const LIST_ORDERED: &str = r#"<path d="M10 12h11"/><path d="M10 18h11"/><path d="M10 6h11"/><path d="M4 10h2"/><path d="M4 6h1v4"/><path d="M6 18H4c0-1 2-2 2-3s-1-1.5-2-1"/>"#;
    pub const QUOTE: &str = r#"<path d="M16 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z"/><path d="M5 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z"/>"#;
    pub const MESSAGE_TEXT: &str = r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/><path d="M13 8H7"/><path d="M17 12H7"/>"#;
    pub const TOGGLE: &str = r#"<rect width="20" height="12" x="2" y="6" rx="6" ry="6"/><circle cx="16" cy="12" r="2"/>"#;
    pub const MINUS: &str = r#"<path d="M5 12h14"/>"#;
    pub const GRIP: &str = r#"<circle cx="9" cy="12" r="1"/><circle cx="9" cy="5" r="1"/><circle cx="9" cy="19" r="1"/><circle cx="15" cy="12" r="1"/><circle cx="15" cy="5" r="1"/><circle cx="15" cy="19" r="1"/>"#;
    pub const MESSAGE_CIRCLE: &str = r#"<path d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z"/>"#;
    pub const IMAGE: &str = r#"<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>"#;
}

const LIST_TYPES: [&str; 3] = ["bullet", "numbered", "todo"];
const TEXT_TYPES: [&str; 10] = ["p", "h1", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout", "toggle"];
fn is_text(t: &str) -> bool { TEXT_TYPES.contains(&t) }
fn new_id() -> String {
    let r = || (js_sys::Math::random() * 36f64.powi(6)) as u64;
    let b36 = |mut n: u64, w: usize| { let mut s = String::new(); for _ in 0..w { s.insert(0, char::from_digit((n % 36) as u32, 36).unwrap()); n /= 36; } s };
    format!("{}{}", b36(r(), 6), b36(r(), 6))
}
fn token_label(s: &str) -> String { s.chars().filter(|c| !matches!(c, '[' | ']' | '(' | ')')).take(120).collect() }
fn clen(s: &str) -> usize { s.chars().count() }
fn cslice(s: &str, a: usize, b: usize) -> String { s.chars().skip(a).take(b.saturating_sub(a)).collect() }
/// The textarea's selection is in UTF-16 units; block text is handled in chars.
fn u16_to_char(s: &str, u: u32) -> usize { let mut n = 0u32; for (i, c) in s.chars().enumerate() { if n >= u { return i; } n += c.len_utf16() as u32; } clen(s) }
fn char_to_u16(s: &str, c: usize) -> u32 { s.chars().take(c).map(|ch| ch.len_utf16() as u32).sum() }

fn area(id: &str) -> Option<HtmlTextAreaElement> { document().get_element_by_id(&format!("nb-{id}")).and_then(|e| e.dyn_into().ok()) }
fn autosize(el: &HtmlTextAreaElement) {
    let _ = el.set_attribute("style", "height:0px");
    let h = el.scroll_height();
    let _ = el.set_attribute("style", &format!("height:{h}px"));
}

#[derive(Clone, Copy, PartialEq)]
enum Caret { Start, End, At(usize) }

#[derive(Clone, PartialEq)]
struct Pick { id: String, kind: &'static str, q: String, start: usize, with_input: bool, inline: bool }

/// Everything the editor shares between its parts. All Copy, so closures can take it freely.
#[derive(Clone, Copy)]
struct Ed {
    c: Ctx,
    page_id: StoredValue<String>,
    data: RwSignal<Option<Value>>,
    title: RwSignal<String>,
    icon: RwSignal<String>,
    blocks: RwSignal<Vec<Value>>,
    embeds: RwSignal<Value>,
    threads: RwSignal<Vec<Value>>,
    editing: RwSignal<Option<String>>,
    slash: RwSignal<Option<(String, String, usize)>>,
    pick: RwSignal<Option<Pick>>,
    pick_items: RwSignal<Vec<Value>>,
    pick_active: RwSignal<usize>,
    status: RwSignal<&'static str>,
    conflict: RwSignal<Option<Value>>,
    last_edit: RwSignal<(String, String)>,
    composer: RwSignal<Option<(String, Option<String>)>>,
    show_comments: RwSignal<bool>,
    block_menu: RwSignal<Option<String>>,
    version: StoredValue<i64>,
    seq: StoredValue<u32>,
    saved_seq: StoredValue<u32>,
    saving: StoredValue<bool>,
    saved_head: StoredValue<(String, String)>,
    sel: StoredValue<Option<(String, String)>>,
    can_edit: bool,
    can_comment: bool,
    me_name: StoredValue<String>,
}

impl Ed {
    fn id(&self) -> String { self.page_id.get_value() }
    fn dirty(&self) -> bool { self.seq.try_get_value() != self.saved_seq.try_get_value() }

    fn touch(&self) {
        let n = self.seq.get_value() + 1;
        self.seq.set_value(n);
        self.status.set("idle");
        let ed = *self;
        set_timeout(move || if ed.seq.try_get_value() == Some(n) { ed.save() }, std::time::Duration::from_millis(800));
    }

    fn save(&self) {
        let ed = *self;
        if !ed.can_edit || ed.saving.try_get_value() != Some(false) || !ed.dirty() || ed.conflict.try_get_untracked().flatten().is_some() { return; }
        let Some(at) = ed.seq.try_get_value() else { return };
        ed.saving.set_value(true);
        ed.status.set("saving");
        let (title, icon, blocks) = (ed.title.get_untracked(), ed.icon.get_untracked(), ed.blocks.get_untracked());
        let body = json!({ "baseVersion": ed.version.get_value(), "title": title, "icon": icon, "blocks": blocks });
        let path = format!("/api/notes/pages/{}/save", ed.id());
        spawn_local(async move {
            let r = api::post::<Value, _>(&path, &body).await;
            ed.saving.try_set_value(false);
            match r {
                Ok(v) if v.get("conflict").is_some() => {
                    if !v["conflict"].is_null() { ed.conflict.try_set(Some(v["conflict"].clone())); }
                    ed.status.try_set("idle");
                }
                Ok(v) => {
                    ed.version.try_set_value(v["version"].as_i64().unwrap_or(0));
                    ed.saved_seq.try_set_value(at);
                    ed.status.try_set("saved");
                    ed.last_edit.try_set((ed.me_name.try_get_value().unwrap_or_default(), s(&v, "savedAt")));
                    // A new title or icon shows in the sidebar and breadcrumbs.
                    let head = (title, icon);
                    if ed.saved_head.try_get_value().is_some_and(|h| h != head) { ed.saved_head.try_set_value(head); ed.c.refresh(); }
                }
                Err(e) => {
                    ed.status.try_set("error");
                    if !e.signed_out() { ed.c.t.error(if e.error.is_empty() { "Couldn’t save — we’ll keep trying".to_string() } else { e.error }); }
                }
            }
        });
    }

    fn reload(&self) {
        let ed = *self;
        let path = format!("/api/notes/pages/{}/content", ed.id());
        spawn_local(async move {
            if let Ok(c) = api::get::<Value>(&path).await {
                ed.version.try_set_value(c["version"].as_i64().unwrap_or(0));
                if let Some(n) = ed.seq.try_get_value() { ed.saved_seq.try_set_value(n); }
                ed.title.try_set(s(&c, "title"));
                ed.icon.try_set(s(&c, "icon"));
                ed.blocks.try_set(arr(&c, "blocks"));
                ed.saved_head.try_set_value((s(&c, "title"), s(&c, "icon")));
                ed.conflict.try_set(None);
                ed.last_edit.try_set((s(&c, "byName"), s(&c, "updatedAt")));
                ed.status.try_set("idle");
            }
        });
    }

    fn focus(&self, id: &str, caret: Caret) {
        self.editing.set(Some(id.to_string()));
        let id = id.to_string();
        let apply = move |el: HtmlTextAreaElement| {
            let _ = el.focus();
            let v = el.value();
            let pos = match caret { Caret::Start => 0, Caret::End => char_to_u16(&v, clen(&v)), Caret::At(n) => char_to_u16(&v, n.min(clen(&v))) };
            let _ = el.set_selection_range(pos, pos);
            autosize(&el);
        };
        // Focus as soon as the textarea has rendered, so the next key already lands in it.
        spawn_local(async move {
            leptos::task::tick().await;
            match area(&id) {
                Some(el) => apply(el),
                None => set_timeout(move || if let Some(el) = area(&id) { apply(el) }, std::time::Duration::from_millis(0)),
            }
        });
    }

    fn block(&self, id: &str) -> Option<Value> { self.blocks.with_untracked(|bs| bs.iter().find(|b| b["id"] == id).cloned()) }

    /// Merge fields into a block; a null value removes the field.
    fn update(&self, id: &str, patch: Value) {
        self.touch();
        self.blocks.update(|bs| if let Some(b) = bs.iter_mut().find(|b| b["id"] == id) {
            if let (Some(o), Some(p)) = (b.as_object_mut(), patch.as_object()) {
                for (k, v) in p { if v.is_null() { o.remove(k); } else { o.insert(k.clone(), v.clone()); } }
            }
        });
    }
    fn insert_after(&self, id: Option<&str>, b: Value, focus: bool) {
        self.touch();
        let nid = s(&b, "id");
        let ty = s(&b, "type");
        self.blocks.update(|bs| { let i = id.and_then(|id| bs.iter().position(|x| x["id"] == id)).map(|i| i + 1).unwrap_or(0); bs.insert(i.min(bs.len()), b); });
        if focus && is_text(&ty) { self.focus(&nid, Caret::Start); }
    }
    fn remove(&self, id: &str) { self.touch(); self.blocks.update(|bs| bs.retain(|b| b["id"] != id)); }
    fn shift(&self, id: &str, dir: i32) {
        self.touch();
        self.blocks.update(|bs| if let Some(i) = bs.iter().position(|b| b["id"] == id) {
            let j = i as i32 + dir;
            if j >= 0 && (j as usize) < bs.len() { bs.swap(i, j as usize); }
        });
    }
    fn neighbour(&self, id: &str, dir: i32) -> Option<String> {
        self.blocks.with_untracked(|bs| {
            let list: Vec<&Value> = bs.iter().filter(|b| { let t = s(b, "type"); is_text(&t) || t == "code" }).collect();
            let i = list.iter().position(|b| b["id"] == id)? as i32 + dir;
            if i < 0 { return None; }
            list.get(i as usize).map(|b| s(b, "id"))
        })
    }

    fn props(&self, patch: Value) {
        let ed = *self;
        let path = format!("/api/notes/pages/{}/props", ed.id());
        spawn_local(async move { if call(ed.c.t, path, patch).await.is_some() { ed.c.refresh(); } });
    }

    fn load_embed(&self, kind: &'static str, id: String) {
        let ed = *self;
        let mut body = json!({ "tasks": [], "contracts": [], "boards": [] });
        body[kind] = json!([id]);
        spawn_local(async move {
            if let Ok(r) = api::post::<Value, _>("/api/notes/embeds", &body).await {
                ed.embeds.try_update(|e| for k in ["tasks", "contracts", "boards"] {
                    if let (Some(dst), Some(src)) = (e[k].as_object_mut(), r[k].as_object()) { for (a, b) in src { dst.insert(a.clone(), b.clone()); } }
                });
            }
        });
    }

    fn load_threads(&self) {
        let ed = *self;
        let path = format!("/api/notes/pages/{}/comments", ed.id());
        spawn_local(async move { if let Ok(v) = api::get::<Value>(&path).await { ed.threads.try_set(arr(&v, "threads")); } });
    }
}

// ───────────── Slash menu (Blocks.tsx SLASH_ITEMS) ─────────────

struct SlashItem { key: &'static str, label: &'static str, desc: &'static str, icon: &'static str, omx: bool, words: &'static str }
const SLASH: [SlashItem; 18] = [
    SlashItem { key: "table", label: "Table", desc: "Rows and columns", icon: ic::TABLE, omx: false, words: "grid" },
    SlashItem { key: "h2", label: "Heading 2", desc: "Medium section heading", icon: ic::TYPE, omx: false, words: "title heading" },
    SlashItem { key: "todo", label: "To-do list", desc: "Track tasks with checkboxes", icon: lc::SQUARE_CHECK, omx: false, words: "checkbox checklist task todo to-do" },
    SlashItem { key: "code", label: "Code", desc: "Syntax-highlighted snippet", icon: lucide::HASH, omx: false, words: "snippet json" },
    SlashItem { key: "p", label: "Text", desc: "Plain paragraph", icon: lucide::FILE_TEXT, omx: false, words: "paragraph" },
    SlashItem { key: "h1", label: "Heading 1", desc: "Big section heading", icon: ic::HEADING_1, omx: false, words: "title heading" },
    SlashItem { key: "h3", label: "Heading 3", desc: "Small section heading", icon: ic::HEADING_3, omx: false, words: "heading subheading" },
    SlashItem { key: "bullet", label: "Bulleted list", desc: "A simple list", icon: ic::LIST, omx: false, words: "ul unordered" },
    SlashItem { key: "numbered", label: "Numbered list", desc: "A list with numbers", icon: ic::LIST_ORDERED, omx: false, words: "ol ordered" },
    SlashItem { key: "quote", label: "Quote", desc: "Capture a quote", icon: ic::QUOTE, omx: false, words: "" },
    SlashItem { key: "callout", label: "Callout", desc: "Make a note stand out", icon: ic::MESSAGE_TEXT, omx: false, words: "info tip warning" },
    SlashItem { key: "toggle", label: "Toggle", desc: "Hide details inside", icon: ic::TOGGLE, omx: false, words: "collapse details" },
    SlashItem { key: "divider", label: "Divider", desc: "Separate sections", icon: ic::MINUS, omx: false, words: "line hr" },
    SlashItem { key: "task", label: "Task from a board", desc: "Live card: status, assignee, timer", icon: lucide::KANBAN, omx: true, words: "board kanban" },
    SlashItem { key: "contract", label: "Contract link", desc: "Shows signing status", icon: lc::SIGNATURE, omx: true, words: "sign esign" },
    SlashItem { key: "timesheet", label: "Timesheet summary", desc: "Hours on this project, live", icon: lucide::TIMER, omx: true, words: "hours time" },
    SlashItem { key: "page", label: "Link to page", desc: "Link another note", icon: lc::LINK_2, omx: true, words: "link page" },
    SlashItem { key: "mention", label: "Mention a person", desc: "Notify them about this page", icon: lucide::AT_SIGN, omx: true, words: "person user @" },
];

/// Matches first, then a few more blocks and the Omnexiar group so the menu stays browsable (filterSlash).
fn filter_slash(q: &str) -> Vec<usize> {
    let t = q.trim().to_lowercase();
    if t.is_empty() { return (0..SLASH.len()).collect(); }
    let score = |i: &SlashItem| {
        let l = i.label.to_lowercase();
        if l.starts_with(&t) { 0 } else if l.contains(&t) { 1 } else if i.words.contains(&t) { 2 } else if i.desc.to_lowercase().contains(&t) { 3 } else { 9 }
    };
    let mut hits: Vec<(usize, u8)> = SLASH.iter().enumerate().map(|(n, i)| (n, score(i))).filter(|x| x.1 < 9).collect();
    if hits.is_empty() { return vec![]; }
    hits.sort_by_key(|x| x.1);
    let hits: Vec<usize> = hits.into_iter().map(|x| x.0).collect();
    let rest: Vec<usize> = (0..SLASH.len()).filter(|n| !hits.contains(n)).collect();
    let mut out = hits.clone();
    out.extend(rest.iter().filter(|n| !SLASH[**n].omx).take(4usize.saturating_sub(hits.len())));
    out.extend(rest.iter().filter(|n| SLASH[**n].omx).take(3));
    out.sort_by_key(|n| SLASH[*n].omx);
    out
}

fn slash_menu(ed: Ed, id: String) -> impl IntoView {
    move || {
        let Some((sid, q, active)) = ed.slash.get() else { return ().into_any() };
        if sid != id { return ().into_any(); }
        let items = filter_slash(&q);
        if items.is_empty() { return ().into_any(); }
        let id = id.clone();
        view! {
            <div role="listbox" aria-label="Insert block" on:mousedown=|e| e.prevent_default()
                class="absolute z-40 left-0 top-full mt-1 w-[300px] max-h-[380px] overflow-y-auto flex flex-col gap-0.5 p-1.5 rounded-xl border border-line-strong bg-surface-2 shadow-elev-2">
                {[false, true].into_iter().map(|omx| {
                    let rows: Vec<(usize, usize)> = items.iter().enumerate().filter(|(_, n)| SLASH[**n].omx == omx).map(|(pos, n)| (pos, *n)).collect();
                    let id = id.clone();
                    (!rows.is_empty()).then(|| view! {
                        <div class="flex flex-col gap-0.5">
                            <p class="pl-2.5 pt-1.5 pb-1 eyebrow">{if omx { "OMNEXIAR" } else { "BASIC BLOCKS" }}</p>
                            {rows.into_iter().map(|(pos, n)| { let it = &SLASH[n]; let id = id.clone(); view! {
                                <button type="button" role="option" aria-selected=(pos == active).to_string()
                                    on:mouseenter=move |_| ed.slash.update(|x| if let Some(x) = x { x.2 = pos })
                                    on:click=move |_| apply_slash(ed, &id, SLASH[n].key)
                                    class=if pos == active { "flex items-center gap-2.5 rounded px-2 py-[7px] text-left w-full bg-brand-subtle" } else { "flex items-center gap-2.5 rounded px-2 py-[7px] text-left w-full hover:bg-hover" }>
                                    <span class="size-8 grid place-items-center rounded bg-surface border border-line shrink-0"><Svg html=lucide(it.icon, "size-4 text-subtle") /></span>
                                    <span class="flex flex-col gap-0.5 text-xs leading-[1.5] min-w-0"><span class="text-fg">{it.label}</span><span class="text-faint truncate">{it.desc}</span></span>
                                </button>
                            }}).collect_view()}
                        </div>
                    })
                }).collect_view()}
            </div>
        }.into_any()
    }
}

fn apply_slash(ed: Ed, id: &str, key: &'static str) {
    ed.slash.set(None);
    let reset = |extra: Value| { let mut r = json!({ "text": "", "checked": null, "emoji": null, "lang": null, "rows": null, "body": null, "ref": null }); for (k, v) in extra.as_object().unwrap() { r[k] = v.clone(); } r };
    match key {
        "divider" => { ed.update(id, reset(json!({ "type": "divider" }))); ed.insert_after(Some(id), json!({ "id": new_id(), "type": "p", "text": "" }), true); }
        "table" => ed.update(id, reset(json!({ "type": "table", "rows": [["", "", ""], ["", "", ""], ["", "", ""]] }))),
        "code" => { ed.update(id, reset(json!({ "type": "code", "lang": "Plain text" }))); ed.focus(id, Caret::Start); }
        "callout" => { ed.update(id, reset(json!({ "type": "callout", "emoji": "💡" }))); ed.focus(id, Caret::Start); }
        "toggle" => { ed.update(id, reset(json!({ "type": "toggle", "body": "", "open": true }))); ed.focus(id, Caret::Start); }
        "todo" => { ed.update(id, reset(json!({ "type": "todo", "checked": false }))); ed.focus(id, Caret::Start); }
        "task" | "contract" | "timesheet" | "page" | "mention" => {
            ed.update(id, json!({ "text": "" }));
            let kind = match key { "task" => "task", "contract" => "contract", "timesheet" => "board", "page" => "page", _ => "person" };
            ed.pick.set(Some(Pick { id: id.into(), kind, q: String::new(), start: 0, with_input: true, inline: false }));
        }
        t => { ed.update(id, reset(json!({ "type": t }))); ed.focus(id, Caret::Start); }
    }
}

fn apply_pick(ed: Ed, item: &Value) {
    let Some(p) = ed.pick.get_untracked() else { return };
    ed.pick.set(None);
    let (iid, label) = (s(item, "id"), token_label(&s(item, "label")));
    let id = p.id.as_str();
    if p.inline {
        let text = ed.block(id).map(|b| s(&b, "text")).unwrap_or_default();
        let caret = area(id).and_then(|el| el.selection_start().ok().flatten()).map(|u| u16_to_char(&text, u)).unwrap_or(clen(&text));
        let token = if p.kind == "person" { format!("@[{label}](u:{iid}) ") } else { format!("#[{label}](t:{iid}) ") };
        let next = format!("{}{}{}", cslice(&text, 0, p.start), token, cslice(&text, caret, clen(&text)));
        ed.update(id, json!({ "text": next }));
        ed.focus(id, Caret::At(p.start + clen(&token)));
        if p.kind == "task" { ed.load_embed("tasks", iid); }
        return;
    }
    match p.kind {
        "task" => { ed.update(id, json!({ "type": "task", "ref": iid, "text": "" })); ed.load_embed("tasks", iid); }
        "contract" => { ed.update(id, json!({ "type": "contract", "ref": iid, "text": "" })); ed.load_embed("contracts", iid); }
        "board" => { ed.update(id, json!({ "type": "timesheet", "ref": iid, "text": "" })); ed.load_embed("boards", iid); }
        "page" => { ed.update(id, json!({ "type": "p", "text": format!("[{label}](/notes/p/{iid}) ") })); ed.focus(id, Caret::End); return; }
        _ => { ed.update(id, json!({ "type": "p", "text": format!("@[{label}](u:{iid}) ") })); ed.focus(id, Caret::End); return; }
    }
    ed.insert_after(Some(id), json!({ "id": new_id(), "type": "p", "text": "" }), true);
}

// ───────────── Pickers (@ people, # tasks, contracts, boards, pages) ─────────────

fn pick_title(kind: &str) -> &'static str {
    match kind { "person" => "Mention a person", "task" => "Link a task", "contract" => "Link a contract", "board" => "Pick a board", _ => "Link to page" }
}

/// The picker list. With `with_input` it has its own search box; otherwise the textarea drives it.
#[component]
fn PickerBox(kind: &'static str, #[prop(into)] q: Signal<String>, set_q: Option<WriteSignal<String>>, items: RwSignal<Vec<Value>>, active: RwSignal<usize>,
    on_pick: Callback<Value>, on_close: Callback<()>, #[prop(optional)] class: &'static str) -> impl IntoView {
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let term = q.get();
        let n = seq.get_value() + 1;
        seq.set_value(n);
        set_timeout(move || {
            if seq.try_get_value() != Some(n) { return; }
            spawn_local(async move {
                let r = api::get::<Value>(&format!("/api/notes/picker?kind={kind}&q={}", enc(&term))).await;
                if seq.try_get_value() != Some(n) { return; }
                items.try_set(r.map(|v| arr(&v, "items")).unwrap_or_default());
                active.try_set(0);
            });
        }, std::time::Duration::from_millis(120));
    });
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| if let Some(el) = input.get() { let _ = el.focus(); });
    let title = pick_title(kind);
    view! {
        <div class=format!("absolute z-40 left-0 top-full mt-1 w-[300px] rounded-xl border border-line-strong bg-surface-2 shadow-elev-2 p-1.5 {class}")
            on:mousedown=|e| { if e.target().and_then(|t| t.dyn_into::<leptos::web_sys::HtmlInputElement>().ok()).is_none() { e.prevent_default() } }>
            <p class="pl-2.5 pt-1.5 pb-1 eyebrow">{title}</p>
            {set_q.map(|set_q| view! {
                <input node_ref=input prop:value=q on:input=move |e| set_q.set(event_target_value(&e)) aria-label=title placeholder="Type to search…"
                    class="w-full mb-1 rounded-full border border-line bg-surface px-3 h-control text-sm outline-none focus:border-focus"
                    on:keydown=move |e| match e.key().as_str() {
                        "ArrowDown" => { e.prevent_default(); active.update(|a| *a = (*a + 1).min(items.get_untracked().len().saturating_sub(1))); }
                        "ArrowUp" => { e.prevent_default(); active.update(|a| *a = a.saturating_sub(1)); }
                        "Enter" => { e.prevent_default(); if let Some(i) = items.get_untracked().get(active.get_untracked()) { on_pick.run(i.clone()); } }
                        "Escape" => { e.prevent_default(); on_close.run(()); }
                        _ => {}
                    } />
            })}
            <ul role="listbox" aria-label=title class="max-h-[280px] overflow-y-auto">
                {move || { let list = items.get(); if list.is_empty() { view! { <li class="px-2.5 py-3 text-xs text-muted">"Nothing found."</li> }.into_any() } else {
                    list.into_iter().enumerate().map(|(n, i)| { let i2 = i.clone(); let icon = s(&i, "icon"); view! {
                        <li role="option" aria-selected=move || (active.get() == n).to_string()>
                            <button type="button" on:mouseenter=move |_| active.set(n) on:click=move |_| on_pick.run(i2.clone())
                                class=move || if active.get() == n { "w-full flex items-center gap-2.5 rounded px-2 py-1.5 min-h-11 text-left bg-brand-subtle" } else { "w-full flex items-center gap-2.5 rounded px-2 py-1.5 min-h-11 text-left hover:bg-hover" }>
                                {if kind == "person" { view! { <Avatar name=s(&i, "label") size=24 /> }.into_any() } else {
                                    let glyph = if icon.starts_with("lucide:") { "📓".to_string() } else if !icon.is_empty() { icon } else { match kind { "task" => "☑️", "contract" => "✍️", "board" => "🗂", _ => "📄" }.to_string() };
                                    view! { <span class="size-6 grid place-items-center text-sm" aria-hidden="true">{glyph}</span> }.into_any()
                                }}
                                <span class="min-w-0 text-xs leading-[1.5]"><span class="block text-fg truncate">{s(&i, "label")}</span><span class="block text-faint truncate">{s(&i, "sub")}</span></span>
                            </button>
                        </li>
                    }}).collect_view().into_any()
                }}}
            </ul>
        </div>
    }
}

/// A picker with its own state (properties: owner, linked task).
fn standalone_picker(kind: &'static str, on_pick: Callback<Value>, on_close: Callback<()>) -> impl IntoView {
    let (q, set_q) = signal(String::new());
    let items = RwSignal::new(vec![]);
    let active = RwSignal::new(0usize);
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { on_close.run(()) });
    on_cleanup(move || esc.remove());
    view! {
        <div class="fixed inset-0 z-30" on:click=move |_| on_close.run(())></div>
        <PickerBox kind=kind q=q set_q=Some(set_q) items=items active=active on_pick=on_pick on_close=on_close />
    }
}

// ───────────── Typing ─────────────

const SHORTCUTS: [(&str, &str); 9] = [("### ", "h3"), ("## ", "h2"), ("# ", "h1"), ("- ", "bullet"), ("* ", "bullet"), ("1. ", "numbered"), ("1) ", "numbered"), ("[] ", "todo"), ("[ ] ", "todo")];

fn on_input(ed: Ed, id: &str, el: &HtmlTextAreaElement) {
    autosize(el);
    let Some(b) = ed.block(id) else { return };
    let ty = s(&b, "type");
    let mut value = el.value();
    if ty == "p" {
        if let Some(rest) = value.strip_prefix("```") { ed.update(id, json!({ "type": "code", "text": rest, "lang": "Plain text" })); return; }
        let quote = value.strip_prefix("> ").map(|r| ("quote", r.to_string()));
        let hit = SHORTCUTS.iter().find(|(p, _)| value.starts_with(p)).map(|(p, t)| (*t, value[p.len()..].to_string())).or(quote);
        if let Some((t, rest)) = hit {
            ed.update(id, if t == "todo" { json!({ "type": t, "text": rest, "checked": false }) } else { json!({ "type": t, "text": rest }) });
            ed.focus(id, Caret::Start);
            return;
        }
    }
    if clen(&value) > 8000 { value = cslice(&value, 0, 8000); }
    ed.update(id, json!({ "text": value }));
    if value.starts_with('/') && !value.contains('\n') && clen(&value) <= 30 { ed.slash.set(Some((id.into(), value[1..].to_string(), 0))); }
    else if ed.slash.with_untracked(|x| x.as_ref().is_some_and(|x| x.0 == id)) { ed.slash.set(None); }
    // "@na" / "#fi" right before the caret opens the people / task picker.
    let caret = el.selection_start().ok().flatten().map(|u| u16_to_char(&value, u)).unwrap_or(clen(&value));
    let before: Vec<char> = value.chars().take(caret).collect();
    let mut q = String::new();
    let mut i = before.len();
    while i > 0 && q.chars().count() <= 30 {
        let c = before[i - 1];
        if c.is_whitespace() || matches!(c, '@' | '#' | '[' | ']' | '(' | ')') { break; }
        q.insert(0, c);
        i -= 1;
    }
    let mark = if i > 0 { Some(before[i - 1]) } else { None };
    let start_ok = i < 2 || before[i - 2].is_whitespace();
    match mark {
        Some(m @ ('@' | '#')) if start_ok && clen(&q) <= 30 => {
            ed.pick.set(Some(Pick { id: id.into(), kind: if m == '@' { "person" } else { "task" }, q: q.clone(), start: i - 1, with_input: false, inline: true }));
        }
        _ => if ed.pick.with_untracked(|p| p.as_ref().is_some_and(|p| p.id == id && p.inline)) { ed.pick.set(None); },
    }
}

fn wrap_sel(ed: Ed, id: &str, el: &HtmlTextAreaElement, mark: &str) {
    let t = el.value();
    let a = el.selection_start().ok().flatten().map(|u| u16_to_char(&t, u)).unwrap_or(0);
    let z = el.selection_end().ok().flatten().map(|u| u16_to_char(&t, u)).unwrap_or(a);
    ed.update(id, json!({ "text": format!("{}{mark}{}{mark}{}", cslice(&t, 0, a), cslice(&t, a, z), cslice(&t, z, clen(&t))) }));
    ed.focus(id, Caret::At(z + clen(mark) * 2));
}

fn on_keydown(ed: Ed, id: &str, e: &leptos::ev::KeyboardEvent, el: &HtmlTextAreaElement) {
    let key = e.key();
    if let Some((sid, q, active)) = ed.slash.get_untracked() {
        if sid == id {
            let items = filter_slash(&q);
            match key.as_str() {
                "ArrowDown" => { e.prevent_default(); ed.slash.set(Some((sid, q, (active + 1).min(items.len().saturating_sub(1))))); return; }
                "ArrowUp" => { e.prevent_default(); ed.slash.set(Some((sid, q, active.saturating_sub(1)))); return; }
                "Enter" => if let Some(n) = items.get(active) { e.prevent_default(); apply_slash(ed, id, SLASH[*n].key); return; },
                "Escape" => { e.prevent_default(); ed.slash.set(None); return; }
                _ => {}
            }
        }
    }
    if ed.pick.with_untracked(|p| p.as_ref().is_some_and(|p| p.id == id && !p.with_input)) {
        match key.as_str() {
            "ArrowDown" => { e.prevent_default(); ed.pick_active.update(|a| *a = (*a + 1).min(ed.pick_items.get_untracked().len().saturating_sub(1))); return; }
            "ArrowUp" => { e.prevent_default(); ed.pick_active.update(|a| *a = a.saturating_sub(1)); return; }
            "Enter" => { e.prevent_default(); if let Some(i) = ed.pick_items.get_untracked().get(ed.pick_active.get_untracked()) { apply_pick(ed, i); } return; }
            "Escape" => { e.prevent_default(); ed.pick.set(None); return; }
            _ => {}
        }
    }
    let m = e.meta_key() || e.ctrl_key();
    let lower = key.to_lowercase();
    if m && lower == "b" { e.prevent_default(); wrap_sel(ed, id, el, "**"); return; }
    if m && lower == "i" { e.prevent_default(); wrap_sel(ed, id, el, "*"); return; }
    if m && lower == "e" { e.prevent_default(); wrap_sel(ed, id, el, "`"); return; }
    let Some(b) = ed.block(id) else { return };
    let ty = s(&b, "type");
    let text = el.value();
    let a = el.selection_start().ok().flatten().map(|u| u16_to_char(&text, u)).unwrap_or(0);
    let z = el.selection_end().ok().flatten().map(|u| u16_to_char(&text, u)).unwrap_or(a);
    if ty == "code" {
        if key == "Tab" { e.prevent_default(); ed.update(id, json!({ "text": format!("{}  {}", cslice(&text, 0, a), cslice(&text, z, clen(&text))) })); ed.focus(id, Caret::At(a + 2)); }
        if key == "Escape" { let _ = el.blur(); }
        return;
    }
    if key == "Enter" && !e.shift_key() {
        e.prevent_default();
        let is_list = LIST_TYPES.contains(&ty.as_str());
        if is_list && text.is_empty() { ed.update(id, json!({ "type": "p" })); ed.focus(id, Caret::Start); return; }
        ed.update(id, json!({ "text": cslice(&text, 0, a) }));
        let next = if is_list { ty.as_str() } else { "p" };
        let mut nb = json!({ "id": new_id(), "type": next, "text": cslice(&text, z, clen(&text)) });
        if next == "todo" { nb["checked"] = json!(false); }
        ed.insert_after(Some(id), nb, true);
        return;
    }
    if key == "Backspace" && a == 0 && z == 0 {
        if ty != "p" { e.prevent_default(); ed.update(id, json!({ "type": "p" })); ed.focus(id, Caret::Start); return; }
        let prev = ed.blocks.with_untracked(|bs| { let i = bs.iter().position(|x| x["id"] == id)?; if i == 0 { None } else { bs.get(i - 1).cloned() } });
        if let Some(prev) = prev {
            let pid = s(&prev, "id");
            if is_text(&s(&prev, "type")) {
                e.prevent_default();
                let pt = s(&prev, "text");
                ed.update(&pid, json!({ "text": format!("{pt}{text}") }));
                ed.remove(id);
                ed.focus(&pid, Caret::At(clen(&pt)));
                return;
            }
            if text.is_empty() { e.prevent_default(); ed.remove(id); return; }
        }
    }
    if key == "ArrowUp" && !cslice(&text, 0, a).contains('\n') { if let Some(p) = ed.neighbour(id, -1) { e.prevent_default(); ed.focus(&p, Caret::End); } }
    if key == "ArrowDown" && !cslice(&text, z, clen(&text)).contains('\n') { if let Some(n) = ed.neighbour(id, 1) { e.prevent_default(); ed.focus(&n, Caret::Start); } }
}

// ───────────── Blocks ─────────────

const MENU_I: &str = "w-full flex items-center gap-2.5 rounded px-2.5 min-h-11 text-left text-xs leading-[1.5] text-fg hover:bg-hover";

fn turn_label(t: &str) -> &'static str {
    match t { "p" => "Text", "h2" => "Heading 2", "h3" => "Heading 3", "bullet" => "Bulleted list", "numbered" => "Numbered list", "todo" => "To-do list", "quote" => "Quote", _ => "Callout" }
}

fn start_comment(ed: Ed, id: &str) {
    // A quote: what was selected in this block's textarea, or on the page.
    let from_area = ed.sel.get_value().filter(|x| x.0 == id).map(|x| x.1);
    let from_page = js_get(&window().into(), "getSelection").dyn_into::<js_sys::Function>().ok()
        .and_then(|f| f.call0(&window()).ok()).and_then(|sel| js_get(&sel, "toString").dyn_into::<js_sys::Function>().ok().and_then(|f| f.call0(&sel).ok()))
        .and_then(|v| v.as_string()).map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    let quote = from_area.or(from_page).map(|q| cslice(&q, 0, 300));
    ed.show_comments.set(true);
    ed.block_menu.set(None);
    ed.composer.set(Some((id.into(), quote)));
}

fn row(ed: Ed, id: String) -> impl IntoView {
    let idv = StoredValue::new(id.clone());
    let blk = Memo::new(move |_| ed.blocks.with(|bs| bs.iter().find(|b| b["id"] == idv.get_value().as_str()).cloned().unwrap_or(Value::Null)));
    let ty = Memo::new(move |_| blk.with(|b| s(b, "type")));
    let num = Memo::new(move |_| ed.blocks.with(|bs| {
        let mut n = 0;
        for b in bs { n = if b["type"] == "numbered" { n + 1 } else { 0 }; if b["id"] == idv.get_value().as_str() { return n.max(1); } }
        1
    }));
    let editing = Memo::new(move |_| ed.can_edit && ed.editing.get().as_deref() == Some(idv.get_value().as_str()));
    let open_threads = Memo::new(move |_| ed.threads.with(|ts| ts.iter().filter(|t| !b(t, "resolved") && t["blockId"] == idv.get_value().as_str()).cloned().collect::<Vec<_>>()));
    let msg_count = move || open_threads.with(|ts| ts.iter().map(|t| arr(t, "messages").len()).sum::<usize>());

    // The text of a block: a textarea while editing, formatted text otherwise.
    let text_or_edit = move |extra: &'static str, placeholder: &'static str| {
        move || {
            let t = ty.get();
            let cls = format!("{} {extra}", text_class(&t));
            if editing.get() {
                let ph = if t == "p" { placeholder } else if t.starts_with('h') { "Heading" } else if LIST_TYPES.contains(&t.as_str()) { "List item" } else { placeholder };
                let nr = NodeRef::<leptos::html::Textarea>::new();
                Effect::new(move |_| { blk.track(); if let Some(el) = nr.get() { autosize(&el); } });
                view! {
                    <textarea node_ref=nr id=format!("nb-{}", idv.get_value()) rows="1" placeholder=ph aria-label=ph
                        class=format!("{cls} block w-full resize-none overflow-hidden bg-transparent outline-none focus-visible:outline-none p-0 m-0 placeholder:text-faint")
                        prop:value=move || blk.with(|b| s(b, "text"))
                        on:input=move |e| { let el: HtmlTextAreaElement = event_target(&e); on_input(ed, &idv.get_value(), &el) }
                        on:keydown=move |e| { let el: HtmlTextAreaElement = event_target(&e); on_keydown(ed, &idv.get_value(), &e, &el) }
                        on:select=move |e| {
                            let el: HtmlTextAreaElement = event_target(&e);
                            let v = el.value();
                            let a = el.selection_start().ok().flatten().map(|u| u16_to_char(&v, u)).unwrap_or(0);
                            let z = el.selection_end().ok().flatten().map(|u| u16_to_char(&v, u)).unwrap_or(a);
                            let sel = cslice(&v, a, z).trim().to_string();
                            if !sel.is_empty() { ed.sel.set_value(Some((idv.get_value(), sel))); }
                        }
                        on:focus=move |_| ed.editing.set(Some(idv.get_value()))
                        on:blur=move |_| {
                            // A textarea rebuilt by a type change ('## ' → heading) also blurs; only stop editing if focus really left.
                            let me = idv.try_get_value();
                            set_timeout(move || {
                                if ed.slash.try_get_untracked().flatten().is_some() || ed.pick.try_get_untracked().flatten().is_some() { return; }
                                let active = document().active_element().map(|e| e.id());
                                if me.as_ref().is_some_and(|m| active.as_deref() == Some(format!("nb-{m}").as_str())) { return; }
                                ed.editing.try_update(|x| if x.is_some() && *x == me { *x = None });
                            }, std::time::Duration::from_millis(0));
                        }
                    ></textarea>
                }.into_any()
            } else {
                let hs: Vec<String> = open_threads.with(|ts| ts.iter().filter_map(|t| t["quote"].as_str().map(str::to_string)).collect());
                let on_hl = Callback::new(move |_| ed.show_comments.set(true));
                view! {
                    <div class=format!("{cls} min-h-[1.5em] whitespace-pre-wrap break-words {}", if ed.can_edit { "cursor-text" } else { "" })
                        on:click=move |e| {
                            let inside = e.target().and_then(|t| t.dyn_into::<leptos::web_sys::Element>().ok()).and_then(|el| el.closest("a,button").ok().flatten()).is_some();
                            if ed.can_edit && !inside { ed.focus(&idv.get_value(), Caret::End); }
                        }>
                        {move || blk.with(|b| {
                            let text = s(b, "text");
                            if text.is_empty() { view! { <span class="text-faint">{if b["type"] == "p" { "\u{a0}" } else { "" }}</span> }.into_any() }
                            else {
                            let inner = ed.embeds.with(|em| inline_view_h(&text, em, &hs, Some(on_hl)));
                            // Real heading levels (the page title is the h1).
                            match b["type"].as_str() {
                                Some("h1") => view! { <h2 class="block">{inner}</h2> }.into_any(),
                                Some("h2") => view! { <h3 class="block">{inner}</h3> }.into_any(),
                                Some("h3") => view! { <h4 class="block">{inner}</h4> }.into_any(),
                                _ => inner,
                            }
                        }
                        })}
                    </div>
                }.into_any()
            }
        }
    };

    let body = move || {
        let t = ty.get();
        match t.as_str() {
            "divider" => view! { <hr class="border-0 h-px bg-line my-2" /> }.into_any(),
            "bullet" | "numbered" | "todo" => {
                let mark = match t.as_str() {
                    "bullet" => view! { <span aria-hidden="true" class="shrink-0 w-3 text-base leading-[1.5] text-muted">"•"</span> }.into_any(),
                    "numbered" => view! { <span aria-hidden="true" class="shrink-0 text-base leading-[1.5] text-muted tabular-nums">{move || format!("{}.", num.get())}</span> }.into_any(),
                    _ => view! {
                        <button type="button" role="checkbox" aria-checked=move || blk.with(|x| b(x, "checked")).to_string()
                            aria-label=move || if blk.with(|x| b(x, "checked")) { "Mark as not done" } else { "Mark as done" } disabled=!ed.can_edit
                            on:click=move |_| { let c = blk.with_untracked(|x| b(x, "checked")); ed.update(&idv.get_value(), json!({ "checked": !c })); }
                            class="shrink-0 grid place-items-center size-11 -m-[13px] disabled:cursor-default">
                            {move || if blk.with(|x| b(x, "checked")) {
                                view! { <span class="grid place-items-center size-[18px] rounded border-[1.5px] bg-brand border-focus"><Svg html=ui::lucide_w(lucide::CHECK, "size-3 text-ink", 3.0) /></span> }.into_any()
                            } else { view! { <span class="grid place-items-center size-[18px] rounded border-[1.5px] border-line-strong"></span> }.into_any() }}
                        </button>
                    }.into_any(),
                };
                // A Memo: reading the whole block here would rebuild the textarea on every keystroke.
                let done = Memo::new(move |_| t == "todo" && blk.with(|x| b(x, "checked")));
                let done = move || done.get();
                view! {
                    <div class="flex items-start gap-2.5">
                        <span class="pt-[3px]">{mark}</span>
                        <div class="flex-1 min-w-0">{move || if done() { text_or_edit("line-through text-faint", "List item").into_any() } else { text_or_edit("text-fg", "List item").into_any() }}</div>
                    </div>
                }.into_any()
            }
            "quote" => view! { <div class="border-l-2 border-line-strong pl-3.5">{text_or_edit("", "Type / for commands")}</div> }.into_any(),
            "callout" => {
                let asking = RwSignal::new(false);
                view! {
                    <div class="flex gap-3 items-start rounded-lg bg-brand-subtle px-4 py-3.5">
                        <button type="button" disabled=!ed.can_edit aria-label="Change callout icon" class="text-base leading-[1.5] shrink-0" on:click=move |_| asking.set(true)>
                            {move || blk.with(|b| b["emoji"].as_str().unwrap_or("💡").to_string())}
                        </button>
                        <div class="flex-1 min-w-0 text-fg">{text_or_edit("", "Type / for commands")}</div>
                    </div>
                    {move || asking.get().then(|| view! {
                        <EmojiPrompt title="Callout icon" value=blk.with_untracked(|b| b["emoji"].as_str().unwrap_or("💡").to_string())
                            close=Callback::new(move |_| asking.set(false))
                            done=Callback::new(move |v: String| { asking.set(false); ed.update(&idv.get_value(), json!({ "emoji": v })); }) />
                    })}
                }.into_any()
            }
            "toggle" => {
                let open = move || blk.with(|x| b(x, "open"));
                view! {
                    <div>
                        <div class="flex items-start gap-2 pl-0">
                            <span class="pt-1.5">
                                <button type="button" aria-expanded=move || open().to_string()
                                    aria-label=move || { let l = blk.with(|b| s(b, "text")); format!("{} {}", if open() { "Collapse" } else { "Expand" }, if l.is_empty() { "toggle".into() } else { l }) }
                                    on:click=move |_| {
                                        let o = open();
                                        if ed.can_edit { ed.update(&idv.get_value(), json!({ "open": !o })); }
                                        else { ed.blocks.update(|bs| if let Some(b) = bs.iter_mut().find(|b| b["id"] == idv.get_value().as_str()) { b["open"] = json!(!o); }); }
                                    }
                                    class="shrink-0 grid place-items-center size-11 -m-4 mt-[-10px]">
                                    {move || view! { <Svg html=lucide(if open() { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT }, "size-3 text-fg") /> }}
                                </button>
                            </span>
                            <div class="flex-1 min-w-0">{text_or_edit("", "Toggle")}</div>
                        </div>
                        {move || open().then(|| view! {
                            <div class="pl-5 pt-1.5 text-base leading-[1.5] text-muted">
                                {if ed.can_edit {
                                    view! { <textarea rows="2" prop:value=move || blk.with(|b| s(b, "body")) placeholder="Hidden content" aria-label="Toggle content"
                                        on:input=move |e| { let el: HtmlTextAreaElement = event_target(&e); autosize(&el); ed.update(&idv.get_value(), json!({ "body": el.value() })) }
                                        class="block w-full resize-none overflow-hidden bg-transparent outline-none p-0 m-0 placeholder:text-faint text-base leading-[1.5]"></textarea> }.into_any()
                                } else { view! { <span class="whitespace-pre-wrap">{move || blk.with(|b| s(b, "body"))}</span> }.into_any() }}
                            </div>
                        })}
                    </div>
                }.into_any()
            }
            "code" => view! {
                <div class="flex flex-col gap-1.5 rounded-lg bg-surface-2 px-4 pt-3 pb-3.5">
                    <div class="flex items-center gap-2 text-xs leading-[1.5]">
                        {if ed.can_edit {
                            view! { <input prop:value=move || blk.with(|b| s(b, "lang")) aria-label="Code language" class="flex-1 bg-transparent text-faint outline-none"
                                on:input=move |e| ed.update(&idv.get_value(), json!({ "lang": cslice(&event_target_value(&e), 0, 24) })) /> }.into_any()
                        } else { view! { <span class="flex-1 text-faint">{move || blk.with(|b| s(b, "lang"))}</span> }.into_any() }}
                        <button type="button" class="text-brand-text hover:underline" on:click=move |_| { copy_text(&blk.with_untracked(|b| s(b, "text"))); ed.c.t.success("Code copied"); }>"Copy"</button>
                    </div>
                    {move || if editing.get() {
                        text_or_edit("font-mono text-[13px] leading-[1.5] whitespace-pre text-fg", "Write code…").into_any()
                    } else {
                        view! { <pre class=if ed.can_edit { "font-mono text-[13px] leading-[1.5] text-fg whitespace-pre overflow-x-auto min-h-[1.5em] cursor-text" } else { "font-mono text-[13px] leading-[1.5] text-fg whitespace-pre overflow-x-auto min-h-[1.5em]" }
                            on:click=move |_| if ed.can_edit { ed.focus(&idv.get_value(), Caret::End) }>{move || blk.with(|b| s(b, "text"))}</pre> }.into_any()
                    }}
                </div>
            }.into_any(),
            "table" => table_view(ed, idv, blk).into_any(),
            "task" | "contract" | "timesheet" => (move || ed.embeds.with(|em| blk.with(|bk| block_view(bk, 1, em)))).into_any(),
            _ => view! { <div class="text-fg">{text_or_edit("", "Type / for commands")}</div> }.into_any(),
        }
    };

    view! {
        <div id=format!("row-{id}") class="group/block relative" data-block=id.clone()>
            {(ed.can_edit || ed.can_comment).then(|| view! {
                <div class="max-md:hidden absolute right-full top-0 pr-1 flex items-center opacity-0 group-hover/block:opacity-100 focus-within:opacity-100 has-[[aria-expanded=true]]:opacity-100">
                    {ed.can_edit.then(|| view! {
                        <button type="button" aria-label="Add a block below" title="Add a block below" class="grid place-items-center size-6 rounded hover:bg-surface-2"
                            on:click=move |_| ed.insert_after(Some(&idv.get_value()), json!({ "id": new_id(), "type": "p", "text": "" }), true)>
                            <Svg html=lucide(lucide::PLUS, "size-4 text-subtle") />
                        </button>
                    })}
                    <div class="relative">
                        <button type="button" aria-label="Block actions" aria-haspopup="menu" title="Block actions"
                            aria-expanded=move || (ed.block_menu.get().as_deref() == Some(idv.get_value().as_str())).to_string()
                            on:mousedown=|e| e.prevent_default()
                            on:click=move |_| ed.block_menu.update(|m| *m = if m.as_deref() == Some(idv.get_value().as_str()) { None } else { Some(idv.get_value()) })
                            class="grid place-items-center size-6 rounded hover:bg-surface-2"><Svg html=lucide(ic::GRIP, "size-4 text-subtle") /></button>
                        {move || (ed.block_menu.get().as_deref() == Some(idv.get_value().as_str())).then(|| block_menu(ed, idv, ty.get_untracked()))}
                    </div>
                </div>
            })}
            {body}
            {move || { let n = msg_count(); (n > 0).then(|| view! {
                <button type="button" on:click=move |_| ed.show_comments.update(|x| *x = !*x) aria-label=format!("{n} comment{}", if n == 1 { "" } else { "s" })
                    class="absolute left-[calc(100%+12px)] top-0.5 flex items-center gap-1 rounded-full bg-warning-bg px-1.5 py-px text-xs leading-[1.5] text-warning whitespace-nowrap">
                    <Svg html=lucide(ic::MESSAGE_CIRCLE, "size-3 fill-current") />{n}
                </button>
            })}}
            {slash_menu(ed, id.clone())}
            {move || ed.pick.get().filter(|p| p.id == idv.get_value()).map(|p| {
                let q = RwSignal::new(p.q.clone());
                // An inline picker follows the text after @ or #; one with its own box keeps its own query.
                if !p.with_input { Effect::new(move |_| if let Some(p) = ed.pick.get() { q.set(p.q) }); }
                view! { <PickerBox kind=p.kind q=q set_q=p.with_input.then(|| q.write_only()) items=ed.pick_items active=ed.pick_active
                    on_pick=Callback::new(move |i: Value| apply_pick(ed, &i)) on_close=Callback::new(move |_| ed.pick.set(None)) /> }
            })}
        </div>
    }
}

fn block_menu(ed: Ed, idv: StoredValue<String>, ty: String) -> impl IntoView {
    let close = move || ed.block_menu.set(None);
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { ed.block_menu.set(None) });
    on_cleanup(move || esc.remove());
    let text = is_text(&ty);
    view! {
        <div class="fixed inset-0 z-30" on:click=move |_| close()></div>
        <div role="menu" class="absolute left-0 top-full mt-1 z-40 w-[220px] rounded-xl border border-line-strong bg-surface-2 shadow-elev-2 p-1.5">
            {ed.can_comment.then(|| view! { <button type="button" role="menuitem" class=MENU_I on:click=move |_| start_comment(ed, &idv.get_value())><Svg html=lucide(ic::MESSAGE_CIRCLE, "size-4 text-subtle") />"Comment"</button> })}
            {ed.can_edit.then(|| view! {
                {text.then(|| view! { <p class="px-2.5 pt-2 pb-1 eyebrow">"Turn into"</p> })}
                {text.then(|| ["p", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout"].into_iter().map(|t| { let on = ty == t; view! {
                    <button type="button" role="menuitem" class=if on { format!("{MENU_I} !text-brand-text") } else { MENU_I.to_string() }
                        on:click=move |_| {
                            let mut p = json!({ "type": t });
                            if t == "todo" { p["checked"] = json!(false); }
                            if t == "callout" { p["emoji"] = json!(ed.block(&idv.get_value()).and_then(|b| b["emoji"].as_str().map(str::to_string)).unwrap_or("💡".into())); }
                            ed.update(&idv.get_value(), p);
                            ed.block_menu.set(None);
                        }>{turn_label(t)}</button>
                }}).collect_view())}
                <div class="h-px bg-line my-1"></div>
                <button type="button" role="menuitem" class=MENU_I on:click=move |_| { if let Some(mut b) = ed.block(&idv.get_value()) { b["id"] = json!(new_id()); ed.insert_after(Some(&idv.get_value()), b, false); } close(); }>
                    <Svg html=lucide(lucide::COPY, "size-4 text-subtle") />"Duplicate"</button>
                <button type="button" role="menuitem" class=MENU_I on:click=move |_| { ed.shift(&idv.get_value(), -1); close(); }>"↑ Move up"</button>
                <button type="button" role="menuitem" class=MENU_I on:click=move |_| { ed.shift(&idv.get_value(), 1); close(); }>"↓ Move down"</button>
                <button type="button" role="menuitem" class=format!("{MENU_I} !text-delayed") on:click=move |_| { ed.remove(&idv.get_value()); close(); }>
                    <Svg html=lucide(lucide::TRASH_2, "size-4") />"Delete"</button>
            })}
        </div>
    }
}

fn table_view(ed: Ed, idv: StoredValue<String>, blk: Memo<Value>) -> impl IntoView {
    let rows = Memo::new(move |_| blk.with(|b| b["rows"].as_array().map(|r| r.iter().map(|row| row.as_array().map(|c| c.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect::<Vec<_>>()).unwrap_or_default()).collect::<Vec<_>>()).unwrap_or_else(|| vec![vec![String::new()]])));
    let set_rows = move |r: Vec<Vec<String>>| ed.update(&idv.get_value(), json!({ "rows": r }));
    let shape = Memo::new(move |_| rows.with(|r| (r.len(), r.first().map(|x| x.len()).unwrap_or(1))));
    view! {
        <div class="group/table">
            <div class="rounded-lg border border-line overflow-hidden">
                <table class="w-full table-fixed border-collapse text-xs leading-[1.5]">
                    <tbody>
                        // Rebuilt only when rows or columns are added or removed, so typing keeps focus.
                        {move || { let (nr, nc) = shape.get(); (0..nr).map(|r| view! {
                            <tr class=if r == 0 { "bg-surface-2" } else { "" }>
                                {(0..nc).map(|c| {
                                    let cls = format!("border-line px-3 py-[9px] align-top {} {} {}", if c + 1 < nc { "border-r" } else { "" }, if r + 1 < nr { "border-b" } else { "" }, if r == 0 { "font-medium leading-[1.3] text-muted" } else { "text-fg" });
                                    let cell = move || rows.with(|x| x.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default());
                                    view! {
                                        <td class=cls>
                                            {if ed.can_edit {
                                                view! { <input prop:value=cell aria-label=format!("Row {}, column {}", r + 1, c + 1) class="w-full bg-transparent outline-none"
                                                    on:input=move |e| { let v = cslice(&event_target_value(&e), 0, 500); let mut all = rows.get_untracked(); if let Some(x) = all.get_mut(r).and_then(|row| row.get_mut(c)) { *x = v; } set_rows(all); } /> }.into_any()
                                            } else { view! { <span>{move || ed.embeds.with(|em| inline_view(&cell(), em))}</span> }.into_any() }}
                                        </td>
                                    }
                                }).collect_view()}
                            </tr>
                        }).collect_view() }}
                    </tbody>
                </table>
            </div>
            {ed.can_edit.then(|| view! {
                <div class="flex flex-wrap gap-2 pt-1 opacity-0 group-hover/table:opacity-100 focus-within:opacity-100">
                    <button type="button" class="text-xs text-brand-text min-h-11 px-2" on:click=move |_| { let mut r = rows.get_untracked(); if r.len() < 60 { let w = r[0].len(); r.push(vec![String::new(); w]); set_rows(r); } }>"+ Row"</button>
                    <button type="button" class="text-xs text-brand-text min-h-11 px-2" on:click=move |_| { let mut r = rows.get_untracked(); if r[0].len() < 12 { for row in r.iter_mut() { row.push(String::new()); } set_rows(r); } }>"+ Column"</button>
                    {move || (shape.get().0 > 1).then(|| view! { <button type="button" class="text-xs text-muted min-h-11 px-2" on:click=move |_| { let mut r = rows.get_untracked(); r.pop(); set_rows(r); }>"− Row"</button> })}
                    {move || (shape.get().1 > 1).then(|| view! { <button type="button" class="text-xs text-muted min-h-11 px-2" on:click=move |_| { let mut r = rows.get_untracked(); for row in r.iter_mut() { row.pop(); } set_rows(r); }>"− Column"</button> })}
                </div>
            })}
        </div>
    }
}

/// "Paste an emoji" (the page icon and callout icon prompts).
#[component]
fn EmojiPrompt(title: &'static str, value: String, close: Callback<()>, done: Callback<String>) -> impl IntoView {
    let v = RwSignal::new(value);
    view! {
        <Modal title=title.to_string() size="sm" close=close>
            <form class="flex flex-col gap-4" on:submit=move |e| { e.prevent_default(); let x = v.get_untracked().trim().to_string(); if !x.is_empty() { done.run(cslice(&x, 0, 8)); } }>
                <input class="input" prop:value=v on:input=move |e| v.set(event_target_value(&e)) placeholder="Paste an emoji" aria-label=title autofocus />
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm">"Save"</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── Comments ─────────────

fn thread_card(ed: Ed, t: Value) -> impl IntoView {
    let reply = RwSignal::new(String::new());
    let (tid, block_id) = (s(&t, "id"), s(&t, "blockId"));
    let send = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let body = reply.get_untracked();
        if body.trim().is_empty() { return; }
        let p = json!({ "blockId": block_id, "body": body, "parentId": tid });
        let path = format!("/api/notes/pages/{}/comments", ed.id());
        spawn_local(async move { if call(ed.c.t, path, p).await.is_some() { reply.try_set(String::new()); ed.load_threads(); } });
    };
    let tid2 = s(&t, "id");
    let resolve = move |_| {
        let path = format!("/api/notes/comments/{tid2}/resolve");
        spawn_local(async move { if call(ed.c.t, path, json!({ "resolved": true })).await.is_some() { ed.c.t.success("Thread resolved"); ed.load_threads(); } });
    };
    view! {
        <div class="rounded-xl border border-line-strong bg-surface p-3 flex flex-col gap-2.5 shadow-elev-2">
            {t["quote"].as_str().map(|q| view! { <p class="flex gap-2 text-xs leading-[1.5] text-faint"><span class="w-0.5 shrink-0 rounded bg-warning" aria-hidden="true"></span>{format!("“{q}”")}</p> })}
            {arr(&t, "messages").into_iter().map(|m| view! {
                <div class="flex gap-2">
                    <Avatar name=s(&m["author"], "name") size=20 photo=m["author"]["photo"].as_str().map(String::from) />
                    <div class="min-w-0 text-xs leading-[1.5]">
                        <p><span class="font-semibold text-fg">{s(&m["author"], "name")}</span>" "<span class="text-faint">{when(&s(&m, "at"))}</span></p>
                        <p class="text-fg whitespace-pre-wrap break-words">{inline_view(&s(&m, "body"), &json!({}))}</p>
                    </div>
                </div>
            }).collect_view()}
            {ed.can_comment.then(|| view! {
                <form class="flex items-center gap-2 rounded-full border border-hover bg-surface-2 pl-3 pr-1 min-h-[35px]" on:submit=send>
                    <input prop:value=reply on:input=move |e| reply.set(event_target_value(&e)) placeholder="Reply…" aria-label="Reply" maxlength="4000" class="flex-1 min-w-0 bg-transparent text-xs outline-none placeholder:text-faint" />
                    {move || if reply.get().trim().is_empty() {
                        view! { <button type="button" class="text-xs text-brand-text font-medium px-2 min-h-11" on:click=resolve.clone()>"Resolve"</button> }.into_any()
                    } else { view! { <button type="submit" class="text-xs text-brand-text font-medium px-2 min-h-11">"Send"</button> }.into_any() }}
                </form>
            })}
        </div>
    }
}

fn composer_card(ed: Ed, block_id: String, quote: Option<String>) -> impl IntoView {
    let body = RwSignal::new(String::new());
    let q2 = quote.clone();
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let text = body.get_untracked();
        if text.trim().is_empty() { return; }
        let p = json!({ "blockId": block_id, "quote": q2, "body": text });
        let path = format!("/api/notes/pages/{}/comments", ed.id());
        spawn_local(async move { if call(ed.c.t, path, p).await.is_some() { ed.composer.try_set(None); ed.load_threads(); } });
    };
    let nr = NodeRef::<leptos::html::Textarea>::new();
    Effect::new(move |_| if let Some(el) = nr.get() { let _ = el.focus(); });
    view! {
        <form class="rounded-xl border border-focus bg-surface p-3 flex flex-col gap-2.5 shadow-elev-2" on:submit=submit>
            {quote.map(|q| view! { <p class="flex gap-2 text-xs leading-[1.5] text-faint"><span class="w-0.5 shrink-0 rounded bg-warning" aria-hidden="true"></span>{format!("“{q}”")}</p> })}
            <textarea node_ref=nr prop:value=body on:input=move |e| body.set(event_target_value(&e)) placeholder="Add a comment…" aria-label="Comment" rows="3" maxlength="4000" class="textarea text-xs"></textarea>
            <div class="flex justify-end gap-2">
                <button type="button" class="btn-ghost btn-sm" on:click=move |_| ed.composer.set(None)>"Cancel"</button>
                <button type="submit" class="btn-primary btn-sm" disabled=move || body.get().trim().is_empty()>"Comment"</button>
            </div>
        </form>
    }
}

/// Thread cards and the composer, in block order.
fn cards(ed: Ed) -> Vec<(String, String, Option<Value>)> {
    let order: HashMap<String, usize> = ed.blocks.with(|bs| bs.iter().enumerate().map(|(i, b)| (s(b, "id"), i)).collect());
    let mut list: Vec<(String, String, Option<Value>)> = ed.threads.with(|ts| ts.iter().filter(|t| !b(t, "resolved")).map(|t| (s(t, "id"), s(t, "blockId"), Some(t.clone()))).collect());
    if let Some((bid, _)) = ed.composer.get() { list.push(("composer".into(), bid, None)); }
    list.retain(|c| order.contains_key(&c.1));
    list.sort_by_key(|c| order[&c.1]);
    list
}

fn card_view(ed: Ed, key: &str, t: Option<Value>) -> AnyView {
    match t {
        Some(t) => thread_card(ed, t).into_any(),
        None => { let (bid, q) = ed.composer.get_untracked().unwrap_or_default(); let _ = key; composer_card(ed, bid, q).into_any() }
    }
}

// ───────────── Share (SharePopover.tsx) ─────────────

#[component]
fn SharePopover(ed: Ed, close: Callback<()>) -> impl IntoView {
    let tab = RwSignal::new("share");
    let q = RwSignal::new(String::new());
    let cands = RwSignal::new(Vec::<Value>::new());
    let picked = RwSignal::new(None::<(String, String)>);
    let general = RwSignal::new(false);
    let menu = RwSignal::new(None::<String>);
    let share = move || ed.data.with(|d| d.as_ref().map(|d| d["share"].clone()).unwrap_or(Value::Null));
    let can_share = move || share().pipe_ref(|sh| sh["me"]["level"] == "FULL" && !b(sh, "isPrivate"));
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let term = q.get().trim().to_string();
        let n = seq.get_value() + 1;
        seq.set_value(n);
        if term.is_empty() || picked.get().is_some() { cands.set(vec![]); return; }
        set_timeout(move || {
            if seq.try_get_value() != Some(n) { return; }
            spawn_local(async move {
                let r = api::get::<Value>(&format!("/api/notes/people?q={}", enc(&term))).await;
                if seq.try_get_value() == Some(n) { cands.try_set(r.map(|v| arr(&v, "people")).unwrap_or_default()); }
            });
        }, std::time::Duration::from_millis(150));
    });
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" && menu.get_untracked().is_none() { close.run(()) });
    on_cleanup(move || esc.remove());
    let pid = ed.id();
    let run = move |path: &'static str, body: Value, msg: Option<String>| {
        let path = format!("/api/notes/pages/{}/{path}", ed.id());
        spawn_local(async move { if call(ed.c.t, path, body).await.is_some() { if let Some(m) = msg { ed.c.t.success(m); } ed.c.refresh(); } });
    };
    let invite = move || {
        let target = picked.get_untracked().or_else(|| cands.get_untracked().first().map(|c| (s(c, "id"), s(c, "name"))));
        let Some((uid, name)) = target else {
            ed.c.t.error(if q.get_untracked().contains('@') { "Only people in your workspace can be added. Invite them from Team first." } else { "Pick someone from the list" });
            return;
        };
        q.set(String::new());
        picked.set(None);
        run("member", json!({ "userId": uid, "level": "EDIT" }), Some(format!("{name} can edit")));
    };
    let level_btn = move |uid: String, label: String, value: String, disabled: bool, removable: bool| {
        let (u1, u2) = (uid.clone(), uid.clone());
        view! {
            <div class="relative shrink-0">
                <button type="button" disabled=disabled aria-haspopup="menu" aria-expanded=move || (menu.get().as_deref() == Some(u1.as_str())).to_string()
                    aria-label=format!("{label}: {}", level_label(&value))
                    on:click=move |_| menu.update(|m| *m = if m.as_deref() == Some(u2.as_str()) { None } else { Some(u2.clone()) })
                    class="flex items-center gap-1 pl-2 pr-1.5 py-1 min-h-11 rounded text-xs leading-[1.5] text-muted disabled:cursor-default border border-transparent hover:enabled:bg-hover">
                    {level_label(&value)}{(!disabled).then(|| view! { <Svg html=fill(fi::CARET_DOWN, "size-2.5") /> })}
                </button>
                {move || (menu.get().as_deref() == Some(uid.as_str())).then(|| {
                    let (uid, value) = (uid.clone(), value.clone());
                    let _ = removable;
                    permission_menu(value, Callback::new(move |_| menu.set(None)), Callback::new(move |l: Option<String>| {
                        menu.set(None);
                        if l.is_none() && !removable { return; }
                        run("member", json!({ "userId": uid, "level": l }), None);
                    }))
                })}
            </div>
        }
    };
    let copy = move |_| { copy_text(&format!("{}/notes/p/{pid}", window().location().origin().unwrap_or_default())); ed.c.t.success("Link copied — only people with access can open it"); };
    view! {
        <div class="fixed inset-0 z-40" on:click=move |_| close.run(())></div>
        <div role="dialog" aria-label="Share page" class="absolute right-0 top-full mt-2 z-50 w-[460px] max-w-[calc(100vw-32px)] flex flex-col gap-3 px-4 py-3.5 rounded-xl border border-line-strong bg-surface-2 shadow-elev-2">
            <div role="tablist" class="flex gap-4">
                {[("share", "Share"), ("publish", "Publish")].into_iter().map(|(k, l)| view! {
                    <button type="button" role="tab" aria-selected=move || (tab.get() == k).to_string() on:click=move |_| tab.set(k) class="flex flex-col gap-1.5 justify-center py-2.5 min-h-11">
                        <span class=move || if tab.get() == k { "text-xs leading-[1.3] font-medium text-fg" } else { "text-xs leading-[1.3] font-medium text-muted" }>{l}</span>
                        <span class=move || if tab.get() == k { "h-0.5 w-full bg-brand" } else { "h-0.5 w-full" }></span>
                    </button>
                }).collect_view()}
            </div>
            {move || {
                let sh = share();
                let private = b(&sh, "isPrivate");
                let client = sh["client"].as_str().map(str::to_string);
                let client_on = b(&sh, "clientShared");
                let toggle = move |client: String| { let c2 = client.clone(); view! {
                    <div class="flex items-center gap-2.5">
                        <Svg html=fill(fi::COPY, "size-4 text-subtle shrink-0") />
                        <div class="flex-1 text-xs leading-[1.5]">
                            <p class="text-fg">{format!("Share to {client} portal")}</p>
                            <p class="text-faint">{format!("{client} contacts can view — never edit. Comments marked internal stay hidden.")}</p>
                        </div>
                        <button type="button" role="switch" aria-checked=client_on.to_string() aria-label=format!("Share to {c2} portal") disabled=!can_share()
                            on:click=move |_| run("client-shared", json!({ "on": !client_on }), Some(if client_on { "No longer shared with the client".to_string() } else { format!("Shared with the {c2} portal") }))
                            class="grid place-items-center size-11 -m-1.5 shrink-0 disabled:opacity-60">
                            <span class=if client_on { "relative h-5 w-9 rounded-full transition-colors bg-brand" } else { "relative h-5 w-9 rounded-full transition-colors bg-line-strong" }>
                                <span class=if client_on { "absolute top-0.5 size-4 rounded-full transition-all left-[18px] bg-ink" } else { "absolute top-0.5 size-4 rounded-full bg-white transition-all left-0.5" }></span>
                            </span>
                        </button>
                    </div>
                }};
                if tab.get() == "publish" {
                    return view! {
                        <div class="flex flex-col gap-3">
                            <p class="text-xs leading-[1.5] text-muted">"Publishing makes a read-only copy available outside the team. Pages are never public on the web — clients see them in their portal only."</p>
                            {match client.filter(|_| !private) {
                                Some(c) => toggle(c).into_any(),
                                None => view! { <p class="text-xs leading-[1.5] text-faint">{if private { "Private pages can’t be published." } else { "Link this space to a client board to publish pages to their portal." }}</p> }.into_any(),
                            }}
                        </div>
                    }.into_any();
                }
                let space = sh["space"].clone();
                let sname = s(&space, "name");
                let restricted = sh["access"] == "RESTRICTED";
                let general_level = s(&space, "general");
                let general_label = if restricted { "Only people with access".to_string() } else if general_level == "EDIT" { format!("Everyone in {sname}") } else if general_level == "VIEW" { format!("Everyone in {sname} can view") } else { format!("People in {sname}") };
                let owner = s(&sh, "ownerId");
                let me = sh["me"].clone();
                let members = space["members"].as_i64().unwrap_or(0);
                view! {
                    {if private {
                        view! { <p class="text-xs leading-[1.5] text-muted">"This page is in your Private section, so only you can see it. Move it to a space (… → Move to) to share it."</p> }.into_any()
                    } else { view! {
                        <div class="relative flex items-center gap-2">
                            <input prop:value=move || picked.get().map(|p| p.1).unwrap_or_else(|| q.get()) on:input=move |e| { picked.set(None); q.set(event_target_value(&e)) } disabled=!can_share()
                                placeholder=if can_share() { "Add people, teams or emails…" } else { "Only people with full access can share" } aria-label="Add people" class="input flex-1"
                                on:keydown=move |e| if e.key() == "Enter" { e.prevent_default(); invite() } />
                            <button type="button" class="btn-primary btn-sm" disabled=move || !can_share() || (picked.get().is_none() && q.get().trim().is_empty()) on:click=move |_| invite()>"Invite"</button>
                            {move || { let list = cands.get(); (!list.is_empty()).then(|| view! {
                                <ul role="listbox" aria-label="People" class="absolute left-0 top-full mt-1 z-10 w-[355px] rounded-xl border border-line-strong bg-surface p-1.5 shadow-elev-2">
                                    {list.into_iter().map(|c| { let (cid, cname) = (s(&c, "id"), s(&c, "name")); view! {
                                        <li><button type="button" role="option" aria-selected="false" on:click=move |_| { picked.set(Some((cid.clone(), cname.clone()))); cands.set(vec![]); }
                                            class="w-full flex items-center gap-2.5 rounded px-2 py-1.5 min-h-11 text-left hover:bg-hover">
                                            <Avatar name=s(&c, "name") size=24 photo=c["photo"].as_str().map(String::from) />
                                            <span class="text-xs leading-[1.5] min-w-0"><span class="block text-fg">{s(&c, "name")}</span><span class="block text-faint truncate">{s(&c, "email")}</span></span>
                                        </button></li>
                                    }}).collect_view()}
                                </ul>
                            })}}
                        </div>
                    }.into_any() }}
                    <p class="eyebrow">"People with access"</p>
                    <div class="flex flex-col gap-3 max-h-[260px] overflow-y-auto -mx-1 px-1">
                        <div class="flex items-center gap-2.5">
                            <Avatar name=s(&me, "name") size=32 photo=me["photo"].as_str().map(String::from) />
                            <div class="flex-1 min-w-0 flex flex-col gap-0.5 text-xs leading-[1.5]"><span class="text-fg">{format!("{} (you)", s(&me, "name"))}</span><span class="text-faint truncate">{s(&me, "email")}</span></div>
                            {level_btn(s(&me, "id"), "Your access".into(), s(&me, "level"), true, false)}
                        </div>
                        {(!private && general_level != "NONE" && !restricted).then(|| view! {
                            <div class="flex items-center gap-2.5">
                                <span class="size-8 grid place-items-center rounded bg-surface text-sm shrink-0" aria-hidden="true">{s(&space, "icon")}</span>
                                <div class="flex-1 min-w-0 flex flex-col gap-0.5 text-xs leading-[1.5]">
                                    <span class="text-fg flex items-center">{format!("{sname} space")}<span class="ml-1.5 rounded-full bg-hover px-2 py-0.5 text-xs leading-[1.3] font-medium text-status-new">"From space"</span></span>
                                    <span class="text-faint truncate">{format!("{members} member{} · inherited from the space", if members == 1 { "" } else { "s" })}</span>
                                </div>
                                <span class="px-2 text-xs leading-[1.5] text-muted">{level_label(&general_level)}</span>
                            </div>
                        })}
                        {arr(&sh, "members").into_iter().map(|m| {
                            let uid = s(&m, "id");
                            let is_owner = uid == owner;
                            view! {
                                <div class="flex items-center gap-2.5">
                                    <Avatar name=s(&m, "name") size=32 photo=m["photo"].as_str().map(String::from) />
                                    <div class="flex-1 min-w-0 flex flex-col gap-0.5 text-xs leading-[1.5]"><span class="text-fg">{s(&m, "name")}</span>
                                        <span class="text-faint truncate">{m["title"].as_str().map(str::to_string).unwrap_or_else(|| s(&m, "email"))}</span></div>
                                    {level_btn(uid, format!("{}’s access", s(&m, "name")), s(&m, "level"), !can_share() || is_owner, !is_owner)}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                    <div class="h-px bg-line"></div>
                    {(!private).then(|| { let sname2 = sname.clone(); view! {
                        <div class="relative">
                            <button type="button" disabled=!can_share() on:click=move |_| general.update(|g| *g = !*g) aria-haspopup="menu" aria-expanded=move || general.get().to_string()
                                class="w-full flex items-center gap-2.5 text-left min-h-11 disabled:cursor-default">
                                <Svg html=lucide(if restricted { lucide::LOCK } else { lucide::USERS }, "size-4 text-subtle shrink-0") />
                                <span class="flex-1 text-xs leading-[1.5]"><span class="block text-fg">{general_label}</span><span class="block text-faint">"Workspace owners can always open every page"</span></span>
                                {can_share().then(|| view! { <Svg html=fill(fi::CARET_DOWN, "size-3 text-subtle") /> })}
                            </button>
                            {move || general.get().then(|| view! {
                                <div role="menu" class="absolute right-0 top-full mt-1 z-50 w-[300px] p-1.5 rounded-xl border border-line-strong bg-surface shadow-elev-2">
                                    {[("INHERIT", format!("Same as the {sname2} space"), "Everyone who can open the space"), ("RESTRICTED", "Only people with access".to_string(), "Only you and the people listed above")].into_iter().map(|(v, t, d)| {
                                        let on = (v == "RESTRICTED") == restricted;
                                        view! {
                                            <button type="button" role="menuitemradio" aria-checked=on.to_string() on:click=move |_| { general.set(false); run("access", json!({ "access": v }), None); }
                                                class="w-full flex items-center gap-2 rounded px-2.5 py-[7px] text-left hover:bg-hover">
                                                <span class="flex-1 text-xs leading-[1.5]"><span class="block text-fg">{t}</span><span class="block text-faint">{d}</span></span>
                                                {on.then(|| view! { <Svg html=lucide(lucide::CHECK, "size-3.5 text-brand-text") /> })}
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            })}
                        </div>
                    }})}
                    {client.filter(|_| !private).map(toggle)}
                }.into_any()
            }}
            <div class="h-px bg-line"></div>
            <div class="flex items-center gap-2">
                <button type="button" class="flex-1 text-left text-xs leading-[1.5] text-brand-text hover:underline min-h-11 flex items-center" on:click=move |_| { close.run(()); HISTORY.with(|h| if let Some(h) = h.get() { h.set(true) }); }>
                    {move || { let n = ed.data.with(|d| d.as_ref().map(|d| d["versions"].as_i64().unwrap_or(0)).unwrap_or(0)); format!("Page history · {n} {}", if n == 1 { "version" } else { "versions" }) }}
                </button>
                <button type="button" class="btn-secondary btn-sm" on:click=copy>"Copy link"</button>
            </div>
        </div>
    }
}

thread_local! {
    /// The history dialog's switch, so the Share popover can open it.
    static HISTORY: std::cell::Cell<Option<RwSignal<bool>>> = const { std::cell::Cell::new(None) };
}

trait PipeRef: Sized { fn pipe_ref<R>(&self, f: impl FnOnce(&Self) -> R) -> R { f(self) } }
impl PipeRef for Value {}

// ───────────── History (HistoryModal.tsx) ─────────────

#[component]
fn HistoryModal(ed: Ed, close: Callback<()>) -> impl IntoView {
    let rows = RwSignal::new(None::<Vec<Value>>);
    let confirm = RwSignal::new(None::<(String, i64)>);
    let path = format!("/api/notes/pages/{}/versions", ed.id());
    spawn_local(async move { let r = api::get::<Value>(&path).await; rows.try_set(Some(r.map(|v| arr(&v, "rows")).unwrap_or_default())); });
    view! {
        <Modal title="Page history".to_string() description="A version is kept for each editing session. Restoring makes the old version the newest one — nothing is lost." size="lg" close=close>
            {move || match rows.get() {
                None => view! { <div class="space-y-3" aria-busy="true"><div class="h-11 rounded bg-surface-2 animate-pulse"></div><div class="h-11 rounded bg-surface-2 animate-pulse"></div></div> }.into_any(),
                Some(list) if list.is_empty() => view! { <p class="text-sm text-muted">"No history yet."</p> }.into_any(),
                Some(list) => view! {
                    <ol class="flex flex-col divide-y divide-line">
                        {list.into_iter().enumerate().map(|(i, v)| { let (vid, n) = (s(&v, "id"), v["version"].as_i64().unwrap_or(0)); let title = s(&v, "title"); view! {
                            <li class="flex items-center gap-3 py-2.5">
                                <span class="w-14 text-xs text-faint tabular-nums">{format!("v{n}")}</span>
                                <span class="flex-1 min-w-0 text-sm leading-[1.5]">
                                    <span class="block text-fg truncate">{if title.is_empty() { "Untitled".into() } else { title }}</span>
                                    <span class="block text-xs text-faint">{format!("{} · {} · {} blocks", s(&v, "by"), when(&s(&v, "at")), v["blocks"].as_i64().unwrap_or(0))}</span>
                                </span>
                                {if i == 0 { view! { <span class="tag-progress">"Current"</span> }.into_any() }
                                 else if ed.can_edit { view! { <button type="button" class="btn-secondary btn-sm" on:click=move |_| confirm.set(Some((vid.clone(), n)))>"Restore"</button> }.into_any() }
                                 else { ().into_any() }}
                            </li>
                        }}).collect_view()}
                    </ol>
                }.into_any(),
            }}
        </Modal>
        {move || confirm.get().map(|(vid, n)| view! {
            <Confirm title=format!("Restore version {n}?") body="The page will look like it did then. The current version stays in history." confirm_label="Restore"
                on_cancel=Callback::new(move |_| confirm.set(None))
                on_confirm=Callback::new(move |_| {
                    confirm.set(None);
                    let path = format!("/api/notes/pages/{}/versions/{vid}/restore", ed.id());
                    spawn_local(async move {
                        if call(ed.c.t, path, json!({})).await.is_some() { ed.c.t.success(format!("Restored version {n}")); ed.reload(); ed.c.refresh(); close.run(()); }
                    });
                }) />
        })}
    }
}

// ───────────── Markdown export (blocksToMarkdown) ─────────────

fn blocks_to_markdown(title: &str, blocks: &[Value]) -> String {
    let mut out = vec![format!("# {title}"), String::new()];
    let mut n = 0;
    for bl in blocks { let blk = bl;
        let text = s(blk, "text");
        let t = s(blk, "type");
        if t != "numbered" { n = 0; }
        match t.as_str() {
            "h1" => out.push(format!("# {text}")),
            "h2" => out.push(format!("## {text}")),
            "h3" => out.push(format!("### {text}")),
            "bullet" => out.push(format!("- {text}")),
            "numbered" => { n += 1; out.push(format!("{n}. {text}")); }
            "todo" => out.push(format!("- [{}] {text}", if b(blk, "checked") { "x" } else { " " })),
            "quote" => out.push(format!("> {text}")),
            "callout" => out.push(format!("> {} {text}", blk["emoji"].as_str().unwrap_or("💡"))),
            "code" => { out.push(format!("```{}", s(blk, "lang"))); out.push(text); out.push("```".into()); }
            "divider" => out.push("---".into()),
            "toggle" => { out.push(format!("- {text}")); let body = s(blk, "body"); if !body.is_empty() { out.push(format!("  {body}")); } }
            "table" => for (i, r) in blk["rows"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                let cells: Vec<String> = r.as_array().map(|c| c.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default();
                out.push(format!("| {} |", cells.join(" | ")));
                if i == 0 { out.push(format!("| {} |", cells.iter().map(|_| "---").collect::<Vec<_>>().join(" | "))); }
            },
            _ => out.push(text),
        }
        out.push(String::new());
    }
    out.join("\n")
}

/// fetch(path, { method: "POST", keepalive: true, ... }): survives the page unloading.
fn keepalive_post(path: &str, body: &str) {
    let set = |o: &js_sys::Object, k: &str, v: &JsValue| { let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), v); };
    let init = js_sys::Object::new();
    set(&init, "method", &JsValue::from_str("POST"));
    set(&init, "keepalive", &JsValue::TRUE);
    set(&init, "body", &JsValue::from_str(body));
    let headers = js_sys::Object::new();
    set(&headers, "Content-Type", &JsValue::from_str("application/json"));
    set(&init, "headers", &headers);
    if let Ok(f) = js_get(&window().into(), "fetch").dyn_into::<js_sys::Function>() {
        let _ = f.call2(&window(), &JsValue::from_str(path), &init);
    }
}

fn download(name: &str, text: &str) {
    let Ok(a) = document().create_element("a") else { return };
    let _ = a.set_attribute("href", &format!("data:text/markdown;charset=utf-8,{}", enc(text)));
    let _ = a.set_attribute("download", name);
    if let Ok(a) = a.dyn_into::<HtmlElement>() { a.click(); }
}

// ───────────── The page ─────────────

#[component]
pub fn Editor(data: RwSignal<Option<Value>>, page_id: String) -> impl IntoView {
    let c = ctx();
    let d = data.get_untracked().unwrap_or(Value::Null);
    let level = s(&d, "level");
    let can_edit = level == "EDIT" || level == "FULL";
    let can_comment = can_edit || level == "COMMENT";
    let full = level == "FULL";
    let mut blocks = arr(&d, "blocks");
    if blocks.is_empty() && can_edit { blocks.push(json!({ "id": new_id(), "type": "p", "text": "" })); }
    let ed = Ed {
        c, page_id: StoredValue::new(page_id), data,
        title: RwSignal::new(s(&d, "title")), icon: RwSignal::new(s(&d, "icon")), blocks: RwSignal::new(blocks),
        embeds: RwSignal::new(d["embeds"].clone()), threads: RwSignal::new(arr(&d, "threads")),
        editing: RwSignal::new(None), slash: RwSignal::new(None), pick: RwSignal::new(None), pick_items: RwSignal::new(vec![]), pick_active: RwSignal::new(0),
        status: RwSignal::new("idle"), conflict: RwSignal::new(None),
        last_edit: RwSignal::new((s(&d["lastEdit"], "name"), s(&d["lastEdit"], "at"))),
        composer: RwSignal::new(None), show_comments: RwSignal::new(true), block_menu: RwSignal::new(None),
        version: StoredValue::new(d["version"].as_i64().unwrap_or(0)), seq: StoredValue::new(0), saved_seq: StoredValue::new(0), saving: StoredValue::new(false),
        saved_head: StoredValue::new((s(&d, "title"), s(&d, "icon"))), sel: StoredValue::new(None),
        can_edit, can_comment, me_name: StoredValue::new(s(&d["share"]["me"], "name")),
    };
    let title_doc = move || { let t = ed.title.get(); document().set_title(&format!("{} · Notes", if t.is_empty() { "Untitled" } else { &t })); };
    Effect::new(move |_| title_doc());

    let panel = RwSignal::new(None::<&'static str>);
    let history = RwSignal::new(false);
    HISTORY.with(|h| h.set(Some(history)));
    let asking_icon = RwSignal::new(false);
    let prop_menu = RwSignal::new(None::<&'static str>);
    let tags_draft = RwSignal::new(String::new());

    // Retry every 5 s after an error or a resolved conflict; save what's left when leaving the page.
    let retry = set_interval_with_handle(move || if ed.dirty() { ed.save() }, std::time::Duration::from_secs(5)).ok();
    on_cleanup(move || {
        if let Some(h) = retry { h.clear(); }
        if can_edit && ed.dirty() && ed.conflict.try_get_untracked().flatten().is_none() {
            if let (Some(title), Some(icon), Some(blocks), Some(v)) = (ed.title.try_get_untracked(), ed.icon.try_get_untracked(), ed.blocks.try_get_untracked(), ed.version.try_get_value()) {
                let path = format!("/api/notes/pages/{}/save", ed.page_id.try_get_value().unwrap_or_default());
                let body = json!({ "baseVersion": v, "title": title, "icon": icon, "blocks": blocks });
                spawn_local(async move { let _ = api::post::<Value, _>(&path, &body).await; });
            }
        }
    });

    // Closing the tab or reloading skips on_cleanup: send what's left with a keepalive request.
    let leaving = window_event_listener_untyped("pagehide", move |_| {
        if !can_edit || !ed.dirty() || ed.conflict.get_untracked().is_some() { return; }
        let body = json!({ "baseVersion": ed.version.get_value(), "title": ed.title.get_untracked(), "icon": ed.icon.get_untracked(), "blocks": ed.blocks.get_untracked() });
        keepalive_post(&format!("/api/notes/pages/{}/save", ed.id()), &body.to_string());
        ed.saved_seq.set_value(ed.seq.get_value());
    });
    on_cleanup(move || leaving.remove());
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { panel.set(None); prop_menu.set(None); });
    on_cleanup(move || esc.remove());

    let dv = move |k: &str| ed.data.with(|d| d.as_ref().map(|d| d[k].clone()).unwrap_or(Value::Null));
    let cover = move || dv("cover").as_str().and_then(cover_css);
    let edited_text = move || match ed.status.get() { "saving" => "Saving…".to_string(), "error" => "Not saved — retrying".to_string(), _ => format!("Edited {}", when(&ed.last_edit.get().1)) };

    let more_item = move |label: String, icon: &'static str, danger: bool, run: Callback<()>| view! {
        <button type="button" role="menuitem" class=if danger { format!("{MENU_I} !text-delayed") } else { MENU_I.to_string() } on:click=move |_| { panel.set(None); run.run(()) }>
            <Svg html=lucide(icon, if danger { "size-4" } else { "size-4 text-subtle" }) />{label}
        </button>
    };
    let do_favorite = Callback::new(move |_| { let path = format!("/api/notes/pages/{}/favorite", ed.id()); spawn_local(async move { if call(ed.c.t, path, json!({})).await.is_some() { ed.c.refresh(); } }); });
    let do_link = Callback::new(move |_| { copy_text(&format!("{}/notes/p/{}", window().location().origin().unwrap_or_default(), ed.id())); ed.c.t.success("Link copied"); });
    let do_duplicate = Callback::new(move |_| { let path = format!("/api/notes/pages/{}/duplicate", ed.id()); spawn_local(async move {
        if let Some(r) = call(ed.c.t, path, json!({})).await { ed.c.t.success("Page duplicated"); ed.c.refresh(); ed.c.go(&format!("/notes/p/{}", s(&r, "id"))); } }); });
    let do_cover = Callback::new(move |_| {
        let keys = ["blue", "teal", "amber"];
        let cur = dv("cover").as_str().map(str::to_string);
        let next = match cur.and_then(|c| keys.iter().position(|k| *k == c)) { None => Some("blue"), Some(i) => keys.get(i + 1).copied() };
        ed.props(json!({ "cover": next }));
    });
    let do_export = Callback::new(move |_| {
        let t = ed.title.get_untracked();
        let t = if t.is_empty() { "Untitled".to_string() } else { t };
        let name: String = t.chars().filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ')).take(60).collect();
        download(&format!("{}.md", if name.trim().is_empty() { "page" } else { name.trim() }), &blocks_to_markdown(&t, &ed.blocks.get_untracked()));
    });
    let do_trash = Callback::new(move |_| {
        ed.save();
        let id = ed.id();
        let title = { let t = ed.title.get_untracked(); if t.is_empty() { "Untitled".to_string() } else { t } };
        spawn_local(async move {
            if call(ed.c.t, format!("/api/notes/pages/{id}/trash"), json!({})).await.is_some() {
                let c = ed.c;
                let rid = id.clone();
                c.t.action(format!("“{title}” moved to Trash"), "Undo", true, move || {
                    let rid = rid.clone();
                    spawn_local(async move { if call(c.t, format!("/api/notes/pages/{rid}/restore"), json!({})).await.is_some() { c.refresh(); c.go(&format!("/notes/p/{rid}")); } });
                });
                c.refresh();
                c.go("/notes");
            }
        });
    });
    let use_theirs = move |_| ed.reload();
    let keep_mine = move |_| {
        if let Some(cf) = ed.conflict.get_untracked() { ed.version.set_value(cf["version"].as_i64().unwrap_or(0)); }
        ed.conflict.set(None);
        ed.seq.update_value(|n| *n += 1);
        set_timeout(move || ed.save(), std::time::Duration::from_millis(50));
    };

    // Comment cards sit beside their block on wide screens, pushed down so they never overlap.
    let tops = RwSignal::new(HashMap::<String, f64>::new());
    let wrap = NodeRef::<leptos::html::Div>::new();
    let measure = move || {
        let Some(w) = wrap.get_untracked() else { return };
        let base = w.get_bounding_client_rect().top();
        let mut floor = 0f64;
        let mut next = HashMap::new();
        for (key, bid, _) in cards(ed) {
            let want = document().get_element_by_id(&format!("row-{bid}")).map(|r| r.get_bounding_client_rect().top() - base - 12.0).unwrap_or(0.0);
            let top = want.max(floor);
            let h = document().get_element_by_id(&format!("card-{key}")).and_then(|e| e.dyn_into::<HtmlElement>().ok()).map(|e| e.offset_height() as f64).unwrap_or(120.0);
            floor = top + h + 12.0;
            next.insert(key, top);
        }
        if tops.get_untracked() != next { tops.try_set(next); }
    };
    Effect::new(move |_| {
        ed.blocks.track(); ed.threads.track(); ed.composer.track(); ed.show_comments.track();
        set_timeout(measure, std::time::Duration::from_millis(0));
        set_timeout(measure, std::time::Duration::from_millis(80));
    });
    let comments_on = move || ed.show_comments.get() && !cards(ed).is_empty();

    let board_list = move || ed.c.side.with(|sd| sd.as_ref().map(|v| arr(v, "boards")).unwrap_or_default());
    let me_avatar = s(&d["share"]["me"], "name");

    view! {
        <div class="min-h-full flex flex-col">
            <div class="sticky top-0 z-30 bg-ink flex items-center gap-2.5 px-5 py-2.5 min-h-16">
                <nav aria-label="Breadcrumb" class="flex items-center gap-2.5 shrink-0 max-w-[50%] overflow-hidden text-xs leading-[1.5] whitespace-nowrap">
                    {move || arr(&dv("crumbs").pipe_ref(|c| json!({ "c": c })), "c").into_iter().map(|cr| { let (href, label) = (s(&cr, "href"), s(&cr, "label")); view! {
                        <span class="flex items-center gap-2.5 min-w-0">
                            <A href=href attr:class="text-muted hover:text-fg truncate max-w-[200px]">{label}</A>
                            <span class="text-faint" aria-hidden="true">"/"</span>
                        </span>
                    }}).collect_view()}
                    <span class="text-fg truncate max-w-[260px]" aria-current="page">{move || { let t = ed.title.get(); if t.is_empty() { "Untitled".to_string() } else { t } }}</span>
                </nav>
                <span class="hidden lg:flex items-center gap-1.5 rounded-full border border-hover bg-surface-2 pl-2 pr-2.5 py-[3px] text-xs leading-[1.5] text-muted min-w-0 shrink max-w-[420px]">
                    <Svg html=lucide(lucide::USERS, "size-3 text-subtle shrink-0") /><span class="truncate">{move || dv("badge").as_str().unwrap_or_default().to_string()}</span>
                </span>
                {(!can_edit).then(|| view! { <span class="tag-new">{if level == "COMMENT" { "Can comment" } else { "View only" }}</span> })}
                <span class="flex-1"></span>
                <span class=move || if ed.status.get() == "error" { "shrink-0 text-xs leading-[1.5] whitespace-nowrap text-delayed" } else { "shrink-0 text-xs leading-[1.5] whitespace-nowrap text-faint" } role="status" aria-live="polite">{edited_text}</span>
                <div class="flex items-start shrink-0" aria-label="1 viewing"><span class="rounded-full border-2 border-ink"><Avatar name=me_avatar size=20 /></span></div>
                <div class="relative shrink-0">
                    <button type="button" class="btn-secondary btn-sm" aria-haspopup="dialog" aria-expanded=move || (panel.get() == Some("share")).to_string() on:click=move |_| panel.update(|p| *p = if *p == Some("share") { None } else { Some("share") })>"Share"</button>
                    {move || (panel.get() == Some("share")).then(|| view! { <SharePopover ed=ed close=Callback::new(move |_| panel.set(None)) /> })}
                </div>
                <button type="button" aria-label="Page history" title="Page history" on:click=move |_| history.set(true)
                    class="relative shrink-0 grid place-items-center size-[35px] rounded-full bg-surface-2 border border-hover hover:bg-hover before:absolute before:-inset-[5px] before:content-['']"><Svg html=lucide(lucide::CLOCK, "size-4 text-subtle") /></button>
                <button type="button" aria-label=move || if ed.show_comments.get() { "Hide comments" } else { "Show comments" } aria-pressed=move || ed.show_comments.get().to_string() title="Comments" on:click=move |_| ed.show_comments.update(|x| *x = !*x)
                    class="relative shrink-0 grid place-items-center size-[35px] rounded-full bg-surface-2 border border-hover hover:bg-hover before:absolute before:-inset-[5px] before:content-['']"><Svg html=lucide(ic::MESSAGE_CIRCLE, "size-4 text-subtle") /></button>
                <div class="relative shrink-0">
                    <button type="button" aria-label="More" aria-haspopup="menu" aria-expanded=move || (panel.get() == Some("more")).to_string() on:click=move |_| panel.update(|p| *p = if *p == Some("more") { None } else { Some("more") })
                        class="relative grid place-items-center size-[35px] rounded-full bg-surface-2 border border-hover hover:bg-hover before:absolute before:-inset-[5px] before:content-['']">
                        <Svg html=lucide(lucide::ELLIPSIS, "size-[18px] text-subtle") />
                    </button>
                    {move || (panel.get() == Some("more")).then(|| view! {
                        <div class="fixed inset-0 z-30" on:click=move |_| panel.set(None)></div>
                        <div role="menu" class="absolute right-0 top-full mt-1 z-40 w-[240px] rounded-xl border border-line-strong bg-surface-2 p-1.5 shadow-elev-2">
                            {more_item(if b(&ed.data.get().unwrap_or_default(), "favorite") { "Remove from favorites".into() } else { "Add to favorites".into() }, lc::STAR, false, do_favorite)}
                            {more_item("Copy link".into(), lc::LINK_2, false, do_link)}
                            {more_item("Duplicate".into(), lucide::COPY, false, do_duplicate)}
                            {full.then(|| more_item("Move to…".into(), lc::FOLDER_INPUT, false, Callback::new(move |_| panel.set(Some("move")))))}
                            {can_edit.then(|| more_item(if cover().is_some() { "Change cover".into() } else { "Add cover".into() }, ic::IMAGE, false, do_cover))}
                            {more_item("Export as Markdown".into(), lucide::DOWNLOAD, false, do_export)}
                            {can_edit.then(|| view! { <div class="h-px bg-line my-1"></div>{more_item("Move to Trash".into(), lucide::TRASH_2, true, do_trash)} })}
                        </div>
                    })}
                </div>
            </div>

            {move || ed.conflict.get().map(|cf| view! {
                <div role="alert" class="mx-5 mb-2 flex flex-wrap items-center gap-3 rounded-lg bg-warning-bg px-4 py-2.5 text-sm text-warning">
                    <span class="flex-1">{format!("{} saved a newer version while you were editing. Your changes aren’t saved yet.", s(&cf, "byName"))}</span>
                    <button type="button" class="btn-secondary btn-sm" on:click=use_theirs>"Use their version"</button>
                    <button type="button" class="btn-primary btn-sm" on:click=keep_mine>"Keep mine"</button>
                </div>
            })}

            {move || cover().map(|bg| view! { <div class="h-40 shrink-0 w-full" style=format!("background:{bg}") aria-hidden="true"></div> })}

            <div node_ref=wrap class=move || format!("relative flex items-start justify-center px-4 md:px-16 xl:px-24 pb-16 {} {}", if cover().is_some() { "pt-[37px]" } else { "pt-12" }, if comments_on() { "min-[1420px]:pr-[346px]" } else { "" })>
                <article class="flex flex-col gap-3.5 w-full max-w-[720px]" aria-label=move || { let t = ed.title.get(); if t.is_empty() { "Untitled".to_string() } else { t } }>
                    <button type="button" disabled=!can_edit aria-label="Change page icon" on:click=move |_| asking_icon.set(true)
                        class="self-start text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] disabled:cursor-default">
                        {move || page_icon(&ed.icon.get(), "", 48)}
                    </button>
                    {if can_edit { view! {
                        <textarea rows="1" prop:value=move || ed.title.get() placeholder="Untitled" aria-label="Page title" maxlength="200"
                            class="block w-full resize-none overflow-hidden bg-transparent outline-none focus-visible:outline-none p-0 m-0 placeholder:text-faint text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] text-fg"
                            on:input=move |e| { let el: HtmlTextAreaElement = event_target(&e); autosize(&el); ed.touch(); ed.title.set(el.value().replace('\n', "")); }
                            on:keydown=move |e| if e.key() == "Enter" {
                                e.prevent_default();
                                let first = ed.blocks.with_untracked(|bs| bs.iter().find(|b| { let t = s(b, "type"); is_text(&t) || t == "code" }).map(|b| s(b, "id")));
                                match first { Some(f) => ed.focus(&f, Caret::Start), None => ed.insert_after(None, json!({ "id": new_id(), "type": "p", "text": "" }), true) }
                            }></textarea>
                    }.into_any() } else { view! {
                        <h1 class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] text-fg">{move || { let t = ed.title.get(); if t.is_empty() { "Untitled".to_string() } else { t } }}</h1>
                    }.into_any() }}

                    <dl class="flex flex-col gap-1.5">
                        {prop(lucide::USERS, "Owner", view! {
                            <div class="relative">
                                <button type="button" disabled=!full on:click=move |_| prop_menu.set(Some("owner")) class="flex items-center gap-1.5 rounded px-1 -mx-1 min-h-6 hover:enabled:bg-surface-2">
                                    {move || match dv("owner").as_object().map(|o| o["name"].as_str().unwrap_or_default().to_string()) {
                                        Some(n) => view! { <Avatar name=n.clone() size=24 photo=dv("owner")["photo"].as_str().map(String::from) /><span class="text-xs leading-[1.5] text-fg">{n}</span> }.into_any(),
                                        None => view! { <span class="text-xs leading-[1.5] text-faint">"—"</span> }.into_any(),
                                    }}
                                </button>
                                {move || (prop_menu.get() == Some("owner")).then(|| standalone_picker("person", Callback::new(move |i: Value| { prop_menu.set(None); ed.props(json!({ "ownerId": s(&i, "id") })); }), Callback::new(move |_| prop_menu.set(None))))}
                            </div>
                        }.into_any())}
                        {prop(lc::SQUARE_CHECK, "Status", view! {
                            <div class="relative">
                                <button type="button" disabled=!can_edit on:click=move |_| prop_menu.set(Some("status")) class="rounded-full min-h-6 flex items-center">
                                    {move || match dv("status").as_str() {
                                        Some(st) => { let (l, tone) = status_info(st); view! { <span class=format!("{tone} font-medium leading-[1.3] py-0.5")>{l}</span> }.into_any() }
                                        None => view! { <span class="text-xs text-faint">{if can_edit { "Set status" } else { "—" }}</span> }.into_any(),
                                    }}
                                </button>
                                {move || (prop_menu.get() == Some("status")).then(|| view! {
                                    <div class="fixed inset-0 z-30" on:click=move |_| prop_menu.set(None)></div>
                                    <div role="menu" class="absolute left-0 top-full mt-1 z-40 w-[200px] rounded-xl border border-line-strong bg-surface-2 shadow-elev-2 p-1.5">
                                        {["DRAFT", "IN_REVIEW", "APPROVED"].into_iter().map(|st| { let (l, tone) = status_info(st); view! {
                                            <button type="button" class=MENU_I on:click=move |_| { prop_menu.set(None); ed.props(json!({ "status": st })); }><span class=tone>{l}</span></button>
                                        }}).collect_view()}
                                        <button type="button" class=MENU_I on:click=move |_| { prop_menu.set(None); ed.props(json!({ "status": null })); }>"No status"</button>
                                    </div>
                                })}
                            </div>
                        }.into_any())}
                        {prop(lucide::KANBAN, "Project", view! {
                            <div class="relative">
                                {move || match dv("board").as_object().map(|o| (o["id"].as_str().unwrap_or_default().to_string(), o["name"].as_str().unwrap_or_default().to_string())) {
                                    Some((bid, bname)) => view! {
                                        <span class="flex items-center gap-1">
                                            <A href=format!("/boards/{bid}") attr:class="flex items-center gap-1.5 rounded bg-surface-2 px-2 py-[3px] text-xs leading-[1.3] font-medium text-fg hover:bg-hover">
                                                <Svg html=lucide(lucide::KANBAN, "size-3 text-brand-text") />{bname}
                                            </A>
                                            {can_edit.then(|| view! { <button type="button" on:click=move |_| prop_menu.set(Some("board")) class="text-xs text-brand-text px-1.5 min-h-6 opacity-0 group-hover/prop:opacity-100 focus-visible:opacity-100">"Change"</button> })}
                                        </span>
                                    }.into_any(),
                                    None if can_edit => view! { <button type="button" on:click=move |_| prop_menu.set(Some("board")) class="text-xs text-faint hover:text-fg min-h-6">"Link a board"</button> }.into_any(),
                                    None => view! { <span class="text-xs text-faint">"—"</span> }.into_any(),
                                }}
                                {move || (prop_menu.get() == Some("board")).then(|| view! {
                                    <div class="fixed inset-0 z-30" on:click=move |_| prop_menu.set(None)></div>
                                    <div role="menu" class="absolute left-0 top-full mt-1 z-40 w-[280px] max-h-[300px] overflow-y-auto rounded-xl border border-line-strong bg-surface-2 shadow-elev-2 p-1.5">
                                        {board_list().into_iter().map(|bd| { let bid = s(&bd, "id"); view! {
                                            <button type="button" class=MENU_I on:click=move |_| { prop_menu.set(None); ed.props(json!({ "boardId": bid })); }><Svg html=lucide(lucide::KANBAN, "size-4 text-subtle") />{s(&bd, "name")}</button>
                                        }}).collect_view()}
                                        {dv("board").is_object().then(|| view! {
                                            <button type="button" class=format!("{MENU_I} !text-muted") on:click=move |_| { prop_menu.set(None); ed.props(json!({ "boardId": null })); }><Svg html=lucide(lucide::X, "size-4") />"Unlink board"</button>
                                        })}
                                    </div>
                                })}
                            </div>
                        }.into_any())}
                        {prop(lc::LINK_2, "Linked tasks", view! {
                            <div class="relative flex flex-wrap items-center gap-1.5">
                                {move || {
                                    let linked = arr(&dv("linkedTasks").pipe_ref(|l| json!({ "l": l })), "l");
                                    let all = prop_menu.get() == Some("task") || prop_menu.get() == Some("task-add");
                                    let total = linked.len();
                                    view! {
                                        {linked.into_iter().take(if all { 50 } else { 1 }).map(|t| { let (tid, href, tt) = (s(&t, "id"), s(&t, "href"), s(&t, "title")); let t2 = tt.clone(); view! {
                                            <span class="flex items-center rounded bg-surface-2">
                                                <A href=href attr:class="flex items-center gap-1.5 px-2 py-[3px] text-xs leading-[1.3] font-medium text-fg hover:underline"><Svg html=lucide(lc::SQUARE_CHECK, "size-3 text-brand-text") />{tt}</A>
                                                {(can_edit && all).then(|| view! {
                                                    <button type="button" aria-label=format!("Unlink {t2}") class="px-1.5 text-faint hover:text-fg"
                                                        on:click=move |_| { let path = format!("/api/notes/pages/{}/link-task", ed.id()); let tid = tid.clone(); spawn_local(async move { if call(ed.c.t, path, json!({ "taskId": tid, "on": false })).await.is_some() { ed.c.refresh(); } }); }>
                                                        <Svg html=lucide(lucide::X, "size-3") />
                                                    </button>
                                                })}
                                            </span>
                                        }}).collect_view()}
                                        {(total > 1 && !all).then(|| view! { <button type="button" on:click=move |_| prop_menu.set(Some("task")) class="text-xs leading-[1.5] text-faint hover:text-fg">{format!("+{}", total - 1)}</button> })}
                                        {(can_edit && (all || total == 0)).then(|| view! {
                                            <button type="button" on:click=move |_| prop_menu.update(|m| *m = if m.is_some() { None } else { Some("task") }) class="text-xs text-faint hover:text-fg min-h-6">{if total > 0 { "Done" } else { "Link a task" }}</button>
                                        })}
                                        {(can_edit && all).then(|| view! {
                                            <span class="relative">
                                                <button type="button" on:click=move |_| prop_menu.set(Some("task-add")) class="grid place-items-center size-6 rounded hover:bg-surface-2" aria-label="Link another task"><Svg html=lucide(lucide::PLUS, "size-3.5 text-subtle") /></button>
                                            </span>
                                        })}
                                        {(!can_edit && total == 0).then(|| view! { <span class="text-xs text-faint">"—"</span> })}
                                    }
                                }}
                                {move || (prop_menu.get() == Some("task-add")).then(|| standalone_picker("task", Callback::new(move |i: Value| {
                                    prop_menu.set(Some("task"));
                                    let path = format!("/api/notes/pages/{}/link-task", ed.id());
                                    let tid = s(&i, "id");
                                    spawn_local(async move { if call(ed.c.t, path, json!({ "taskId": tid, "on": true })).await.is_some() { ed.c.refresh(); } });
                                }), Callback::new(move |_| prop_menu.set(Some("task")))))}
                            </div>
                        }.into_any())}
                        {prop(lucide::HASH, "Tags", view! {
                            {move || if prop_menu.get() == Some("tags") { view! {
                                <form class="flex gap-1.5" on:submit=move |e| { e.prevent_default(); prop_menu.set(None); ed.props(json!({ "tags": tags_draft.get_untracked() })); }>
                                    <input prop:value=tags_draft on:input=move |e| tags_draft.set(event_target_value(&e)) autofocus aria-label="Tags, separated by commas"
                                        class="rounded-full border border-hover bg-surface-2 px-3 h-8 text-xs outline-none focus:border-focus w-[260px]" />
                                    <button type="submit" class="text-xs text-brand-text px-2">"Save"</button>
                                </form>
                            }.into_any() } else {
                                let tags: Vec<String> = dv("tags").as_array().map(|t| t.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                                let joined = tags.join(", ");
                                view! {
                                    <button type="button" disabled=!can_edit on:click=move |_| { tags_draft.set(joined.clone()); prop_menu.set(Some("tags")); } class="flex flex-wrap items-center gap-1.5 min-h-6">
                                        {if tags.is_empty() { view! { <span class="text-xs text-faint">{if can_edit { "Add tags" } else { "—" }}</span> }.into_any() } else {
                                            tags.into_iter().enumerate().map(|(i, t)| view! { <span class=if i == 0 { "tag-progress font-medium leading-[1.3] py-0.5" } else { "tag-new font-medium leading-[1.3] py-0.5" }>{t}</span> }).collect_view().into_any()
                                        }}
                                    </button>
                                }.into_any()
                            }}
                        }.into_any())}
                        {prop(lucide::CLOCK, "Last edited", view! {
                            <span class="text-xs leading-[1.5] text-muted">{move || { let (n, at) = ed.last_edit.get(); let v = dv("versions").as_i64().unwrap_or(0).max(1);
                                format!("{}{} · version {v}", if n.is_empty() { String::new() } else { format!("{n} · ") }, when(&at)) }}</span>
                        }.into_any())}
                    </dl>
                    <div class="h-px bg-line"></div>

                    {move || ed.blocks.with(|bs| bs.is_empty()).then(|| view! { <p class="text-base text-faint">"This page is empty."</p> })}
                    <For each=move || ed.blocks.with(|bs| bs.iter().map(|b| s(b, "id")).collect::<Vec<_>>()) key=|id| id.clone() children=move |id| row(ed, id) />
                    {can_edit.then(|| view! {
                        <button type="button" aria-label="Add a block at the end" class="h-16 -mt-2 w-full cursor-text"
                            on:click=move |_| {
                                let last = ed.blocks.with_untracked(|bs| bs.last().cloned());
                                match last {
                                    Some(l) if is_text(&s(&l, "type")) && s(&l, "text").is_empty() => ed.focus(&s(&l, "id"), Caret::Start),
                                    l => ed.insert_after(l.map(|l| s(&l, "id")).as_deref(), json!({ "id": new_id(), "type": "p", "text": "" }), true),
                                }
                            }></button>
                    })}
                </article>

                {move || comments_on().then(|| view! {
                    <aside aria-label="Comments" class="hidden min-[1420px]:block absolute top-0 right-6 w-[260px]">
                        {cards(ed).into_iter().map(|(key, _, t)| { let k2 = key.clone(); view! {
                            <div id=format!("card-{k2}") class="absolute w-full transition-[top]" style=move || format!("top:{}px", tops.with(|m| m.get(&key).copied().unwrap_or(0.0)))>
                                {card_view(ed, "", t)}
                            </div>
                        }}).collect_view()}
                    </aside>
                })}
            </div>
            {move || comments_on().then(|| view! {
                <section aria-label="Comments" class="max-md:hidden min-[1420px]:hidden flex flex-col gap-3 px-6 md:px-16 xl:px-24 pb-16 max-w-[816px]">
                    <h2 class="eyebrow">"Comments"</h2>
                    {cards(ed).into_iter().map(|(_, _, t)| card_view(ed, "", t)).collect_view()}
                </section>
            })}

            {move || history.get().then(|| view! { <HistoryModal ed=ed close=Callback::new(move |_| history.set(false)) /> })}
            {move || (panel.get() == Some("move")).then(|| view! { <MoveModal page_id=ed.id() close=Callback::new(move |_| panel.set(None)) /> })}
            {move || asking_icon.get().then(|| view! {
                <EmojiPrompt title="Page icon" value={ let i = ed.icon.get_untracked(); if i.starts_with("lucide:") { "📓".to_string() } else { i } }
                    close=Callback::new(move |_| asking_icon.set(false))
                    done=Callback::new(move |v: String| { asking_icon.set(false); ed.touch(); ed.icon.set(v); }) />
            })}
        </div>
    }
}

fn status_info(st: &str) -> (&'static str, &'static str) {
    match st { "IN_REVIEW" => ("In review", "tag-warning"), "APPROVED" => ("Approved", "tag-done"), _ => ("Draft", "tag-new") }
}
