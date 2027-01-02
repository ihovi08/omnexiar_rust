//! ⌘K / Ctrl+K command palette and the global keyboard shortcuts (src/components/shell/CommandPalette.tsx), with the
//! phone layout (src/components/mobile/MobileSearch.tsx). Mounted once by the Shell; staff only (clients get none).
//!
//! Opens with ⌘K / Ctrl+K, "/", the header search button (any button showing the search-fill icon, or one marked
//! `data-open-palette`), or a window `fd:open-palette` event. Search hits come from GET /api/search; the module
//! switches, timer and role flags from GET /api/search/palette.
use crate::{api, search_icons as si, ui, Me};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_location, use_navigate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use wasm_bindgen::{JsCast, JsValue};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub kind: String,
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub href: String,
    #[serde(default, rename = "boardId", skip_serializing_if = "Option::is_none")]
    pub board_id: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ctx {
    #[serde(default)]
    modules: Map<String, Value>,
    #[serde(default)]
    timer_running: bool,
    #[serde(default)]
    owner: bool,
    #[serde(default)]
    people: bool,
    #[serde(default)]
    subcontractor: bool,
    /// Set once GET /api/search/palette answered.
    #[serde(skip)]
    loaded: bool,
}
impl Ctx {
    /// A module switched off (Settings → Modules, or not in this person's menu). Finance depends on the role, so it
    /// stays hidden until the context has loaded (Next passes these flags with the page, so it never shows early).
    fn off(&self, m: &str) -> bool {
        if !self.loaded && m == "finance" { return true; }
        self.modules.get(m).and_then(|v| v.as_bool()) == Some(false)
    }
}

#[derive(Clone)]
enum Act { Go(String), Hit(Hit), QuickAdd, Inbox, StopTimer, StartTimer(String, String), Keys, Ask(Option<String>) }

#[derive(Clone)]
struct Row {
    id: String,
    group: &'static str,
    label: String,
    hint: Option<String>,
    icon: &'static str,
    keys: Option<&'static str>,
    act: Act,
}

pub const SHORTCUTS: [(&str, &str); 11] = [
    ("⌘K / Ctrl K", "Open command palette"),
    ("/", "Search everything"),
    ("C", "Create a task (on a board)"),
    ("G then D", "Go to overview"),
    ("G then B", "Go to boards"),
    ("G then T", "Go to timesheet"),
    ("G then C", "Go to contracts"),
    ("G then M", "Go to chat (messages)"),
    ("G then I", "Open inbox"),
    ("Esc", "Close dialog or drawer"),
    ("?", "Show keyboard shortcuts"),
];

// Figma scope chips: All · Tasks · Notes · People · Contracts · Settings.
const SCOPES: [&str; 6] = ["All", "Tasks", "Notes", "People", "Contracts", "Settings"];
fn scope_groups(s: &str) -> &'static [&'static str] {
    match s { "Tasks" => &["Tasks"], "Notes" => &["Notes"], "People" => &["People", "Channels"], "Contracts" => &["Contracts"], "Settings" => &["Settings"], _ => &[] }
}
fn scope_module(s: &str) -> &'static str { match s { "Tasks" => "boards", "Notes" => "notes", "Contracts" => "contracts", _ => "" } }
fn scopes(c: &Ctx) -> Vec<&'static str> {
    SCOPES.into_iter().filter(|s| *s == "All" || *s == "Settings" || !c.off(scope_module(s))).collect()
}

fn hit_icon(kind: &str) -> &'static str {
    match kind { "task" => si::KANBAN, "board" => si::L_LAYOUT_DASHBOARD, "contract" => si::SIGNATURE, "channel" => si::L_HASH, "page" => si::NOTEBOOK, _ => si::L_USER }
}
fn hit_group(kind: &str) -> &'static str {
    match kind { "task" => "Tasks", "board" => "Boards", "contract" => "Contracts", "channel" => "Channels", "page" => "Notes", _ => "People" }
}

fn go(id: &str, label: &str, icon: &'static str, href: &str) -> Row {
    Row { id: id.into(), group: "Actions", label: label.into(), hint: None, icon, keys: None, act: Act::Go(href.into()) }
}

/// The fixed commands (Figma: Command palette 2083:5643 — "Actions" then "Settings"), filtered by module.
fn commands(c: &Ctx, path: &str, ask_on: bool) -> Vec<Row> {
    let with = |mut r: Row, keys: Option<&'static str>, hint: Option<&str>| { r.keys = keys; r.hint = hint.map(String::from); r };
    let mut v: Vec<(Row, &str)> = vec![];
    let new_task = if path.starts_with("/boards/") { Act::QuickAdd } else { Act::Go("/boards".into()) };
    v.push((Row { id: "act-task".into(), group: "Actions", label: "New task".into(), hint: Some("Quick-add with @person !high ^fri #label".into()), icon: si::PLUS, keys: Some("C"), act: new_task }, "boards"));
    v.push((with(go("nav-time", "Go to timesheet", si::TIMER, "/timesheet"), Some("G T"), None), "time"));
    // Only owners create contracts (/contracts/new sends everyone else back to the list).
    if c.owner { v.push((go("act-contract", "New contract", si::SIGNATURE, "/contracts/new"), "contracts")); }
    v.push((with(go("nav-dash", "Go to overview", si::L_LAYOUT_DASHBOARD, "/dashboard"), Some("G D"), None), ""));
    v.push((go("nav-finance", "Go to finance", si::L_RECEIPT, "/finance"), "finance"));
    v.push((with(go("nav-boards", "Go to boards", si::KANBAN, "/boards"), Some("G B"), None), "boards"));
    v.push((with(go("nav-contracts", "Go to contracts", si::SIGNATURE, "/contracts"), Some("G C"), None), "contracts"));
    v.push((with(go("nav-chat", "Go to chat", si::L_MESSAGE_SQUARE, "/chat"), Some("G M"), None), "chat"));
    if c.people { v.push((go("nav-team", "Go to people", si::L_USERS, "/team"), "")); }
    if c.subcontractor { v.push((with(go("nav-my-invoices", "Go to invoices", si::L_RECEIPT, "/my-invoices"), None, Some("Your invoices to the company")), "")); }
    v.push((with(go("nav-planning", "Go to planning", si::L_USERS, "/timesheet?tab=planning"), None, Some("Times · who is booked and who is free")), "time"));
    v.push((with(go("nav-notes", "Go to notes", si::NOTEBOOK, "/notes"), Some("G N"), None), "notes"));
    v.push((go("act-note", "New page", si::PLUS, "/notes?new=1"), "notes"));
    v.push((go("nav-settings", "Go to settings", si::L_SETTINGS, "/settings"), ""));
    v.push((go("nav-notify", "Notification settings", si::L_BELL, "/settings/notifications"), ""));
    v.push((Row { id: "act-inbox".into(), group: "Actions", label: "Open inbox".into(), hint: None, icon: si::L_BELL, keys: Some("G I"), act: Act::Inbox }, ""));
    v.push((go("act-board", "Create a board", si::PLUS, "/boards?new=1"), "boards"));
    v.push((go("act-verify", "Verify a signed PDF", si::L_SHIELD_CHECK, "/verify"), ""));
    if c.timer_running { v.push((Row { id: "act-stop".into(), group: "Actions", label: "Stop running timer".into(), hint: None, icon: si::L_SQUARE, keys: None, act: Act::StopTimer }, "")); }
    v.push((Row { id: "act-keys".into(), group: "Actions", label: "Keyboard shortcuts".into(), hint: None, icon: si::L_KEYBOARD, keys: Some("?"), act: Act::Keys }, ""));
    let setting = |id: &str, label: &str, hint: &str, icon: &'static str, href: &str| Row { group: "Settings", hint: Some(hint.into()), ..go(id, label, icon, href) };
    if c.owner {
        v.push((setting("set-approvals", "Approval rules", "Settings · who timesheets and leave route to", si::SQUARE_CHECK, "/settings/approvals"), ""));
        v.push((setting("set-invoicing", "Invoicing & VAT", "Settings · tax rates, custom fields, numbering", si::FILE_CHECK, "/settings/invoicing"), ""));
    }
    v.push((setting("set-notify", "Notifications", "Settings · what reaches you, and when", si::L_BELL, "/settings/notifications"), ""));
    v.push((setting("set-account", "Account", "Settings · profile, password, two-factor, calendar feed", si::L_SETTINGS, "/settings"), ""));
    if ask_on {
        v.push((Row { id: "act-ask".into(), group: "Actions", label: "Ask Omnexiar".into(), hint: Some("Questions about your tasks, hours, contracts and invoices".into()), icon: si::L_SPARKLES, keys: None, act: Act::Ask(None) }, ""));
    }
    v.into_iter().filter(|(_, m)| m.is_empty() || !c.off(m)).map(|(r, _)| r).collect()
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s.to_string() }
}

/// Every row the palette lists, in order (recent · results · start timer · ask · commands), before the scope filter.
fn all_rows(q: &str, hits: &[Hit], recent: &[Hit], c: &Ctx, path: &str, ask_on: bool) -> Vec<Row> {
    let ql = q.trim().to_lowercase();
    let cmds = commands(c, path, ask_on);
    // While searching, the core actions (New task · Go to timesheet · New contract) stay listed; others match label or
    // hint. Pinned actions only stay listed while something else matched; with nothing found the list says so.
    const PINNED: [&str; 3] = ["act-task", "nav-time", "act-contract"];
    let text_match = |r: &Row| [r.label.as_str(), r.group, r.hint.as_deref().unwrap_or("")].iter().any(|t| t.to_lowercase().contains(&ql));
    let any_match = ql.is_empty() || !hits.is_empty() || cmds.iter().any(text_match);
    let mut rows: Vec<Row> = vec![];
    if ql.is_empty() {
        rows.extend(recent.iter().map(|h| Row {
            id: format!("r-{}", h.href), group: "Recent", label: h.title.clone(), hint: h.subtitle.clone(), icon: hit_icon(&h.kind), keys: None, act: Act::Go(h.href.clone()),
        }));
    }
    rows.extend(hits.iter().map(|h| Row {
        id: format!("h-{}-{}", h.kind, h.id), group: hit_group(&h.kind), label: h.title.clone(), hint: h.subtitle.clone(), icon: hit_icon(&h.kind), keys: None, act: Act::Hit(h.clone()),
    }));
    if let Some(h) = hits.first().filter(|h| h.kind == "task") {
        rows.push(Row { id: "act-start".into(), group: "Actions", label: format!("Start timer on “{}”", clip(&h.title, 24)), hint: None, icon: si::PLAY, keys: None, act: Act::StartTimer(h.id.clone(), h.title.clone()) });
    }
    let long = ql.chars().count() >= 3;
    if ask_on && long {
        let text = q.trim().to_string();
        rows.push(Row { id: "act-ask-q".into(), group: "Actions", label: "Ask Omnexiar".into(), hint: Some(format!("“{}”", text.chars().take(60).collect::<String>())), icon: si::L_SPARKLES, keys: None, act: Act::Ask(Some(text)) });
    }
    rows.extend(cmds.iter().filter(|r| ql.is_empty() || (any_match && PINNED.contains(&r.id.as_str())) || text_match(r)).filter(|r| !(long && r.id == "act-ask")).cloned());
    rows
}

// ---------- browser helpers ----------

const RECENT_KEY: &str = "fd:recent";

fn storage() -> Option<JsValue> {
    js_sys::Reflect::get(&window(), &"localStorage".into()).ok().filter(|s| !s.is_null() && !s.is_undefined())
}
fn call(target: &JsValue, method: &str, args: &[JsValue]) -> Option<JsValue> {
    let f: js_sys::Function = js_sys::Reflect::get(target, &method.into()).ok()?.dyn_into().ok()?;
    f.apply(target, &args.iter().cloned().collect::<js_sys::Array>()).ok()
}
fn read_recent() -> Vec<Hit> {
    storage().and_then(|s| call(&s, "getItem", &[RECENT_KEY.into()])).and_then(|v| v.as_string())
        .and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
fn push_recent(h: &Hit) {
    let mut list = vec![h.clone()];
    list.extend(read_recent().into_iter().filter(|x| x.href != h.href));
    list.truncate(5);
    if let (Some(s), Ok(t)) = (storage(), serde_json::to_string(&list)) { let _ = call(&s, "setItem", &[RECENT_KEY.into(), t.into()]); }
}
/// Below Tailwind's md breakpoint (use-phone.ts).
fn is_phone() -> bool {
    call(&window().into(), "matchMedia", &["(max-width: 767.98px)".into()])
        .and_then(|m| js_sys::Reflect::get(&m, &"matches".into()).ok()).and_then(|v| v.as_bool()).unwrap_or(false)
}
fn dispatch(name: &str) {
    if let Ok(e) = web_sys::Event::new(name) { let _ = window().dispatch_event(&e); }
}
/// openAsk (ask-availability.ts): the assistant panel listens for `fd:open-ask` with `{ detail: { question } }`.
fn open_ask(question: Option<String>) {
    let detail = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&detail, &"question".into(), &question.map(JsValue::from).unwrap_or(JsValue::UNDEFINED));
    let init = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&init, &"detail".into(), &detail);
    let Some(ctor) = js_sys::Reflect::get(&window(), &"CustomEvent".into()).ok().and_then(|c| c.dyn_into::<js_sys::Function>().ok()) else { return };
    if let Ok(ev) = js_sys::Reflect::construct(&ctor, &js_sys::Array::of2(&"fd:open-ask".into(), &init)) {
        let _ = window().dispatch_event(ev.unchecked_ref());
    }
}
fn is_typing_target(t: Option<web_sys::EventTarget>) -> bool {
    t.and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
        .map(|el| el.is_content_editable() || matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")).unwrap_or(false)
}
fn dialog_open() -> bool { document().query_selector("[role=dialog]").ok().flatten().is_some() }
fn scroll_nearest(sel: &str) {
    if let Ok(Some(el)) = document().query_selector(sel) {
        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&opts, &"block".into(), &"nearest".into());
        let _ = call(&el.into(), "scrollIntoView", &[opts.into()]);
    }
}

#[component]
fn Kbd(#[prop(into)] text: String, #[prop(optional, into)] active: Signal<bool>) -> impl IntoView {
    view! {
        <kbd class=move || if active.get() {
            "inline-flex items-center h-6 min-w-6 justify-center rounded border px-[7px] text-xs leading-[1.5] font-sans whitespace-nowrap border-ink text-ink"
        } else {
            "inline-flex items-center h-6 min-w-6 justify-center rounded border px-[7px] text-xs leading-[1.5] font-sans whitespace-nowrap border-line-strong text-muted"
        }>{text}</kbd>
    }
}

#[component]
pub fn CommandPalette() -> impl IntoView {
    let me = use_context::<RwSignal<Option<Me>>>().expect("the Shell provides the signed-in person");
    let staff = move || me.with(|m| m.as_ref().map(|m| m.role != "CLIENT").unwrap_or(false));
    // Staff, client, or not known yet (the Shell is still loading /api/me after a page change).
    // (try_: a window listener can still fire while the Shell is being replaced by the next page's.)
    let known = move || me.try_with_untracked(|m| m.as_ref().map(|m| m.role != "CLIENT")).unwrap_or(Some(false));
    let navigate = StoredValue::new_local(use_navigate());
    let location = use_location();
    let toasts = ui::toasts();

    let open = RwSignal::new(false);
    let help = RwSignal::new(false);
    let q = RwSignal::new(String::new());
    let hits = RwSignal::new(Vec::<Hit>::new());
    let recent = RwSignal::new(Vec::<Hit>::new());
    let active = RwSignal::new(0usize);
    let scope = RwSignal::new("All");
    let ctx = RwSignal::new(Ctx::default());
    let ask_on = RwSignal::new(false);
    let phone = RwSignal::new(false);
    let g_pressed = StoredValue::new(0f64);
    let seq = StoredValue::new(0u32);
    let input = NodeRef::<leptos::html::Input>::new();
    let m_input = NodeRef::<leptos::html::Input>::new();

    let load_ctx = move || spawn_local(async move {
        if let Ok(mut c) = api::get::<Ctx>("/api/search/palette").await { c.loaded = true; ctx.try_set(c); }
    });
    // Staff only: the context and Ask Omnexiar's availability, once the person is known.
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) || !staff() { return done.unwrap_or(false); }
        load_ctx();
        spawn_local(async move {
            if let Ok(r) = gloo_net::http::Request::get("/api/ask").send().await {
                if r.ok() { ask_on.try_set(r.json::<Value>().await.ok().and_then(|v| v["enabled"].as_bool()).unwrap_or(false)); }
            }
        });
        true
    });

    // Asked to open before the person was known: open once they turn out to be staff.
    let pending = RwSignal::new(false);
    let ask_open = move || match known() { Some(true) => open.set(true), Some(false) => {}, None => pending.set(true) };
    Effect::new(move |_| if pending.get() && staff() { pending.set(false); open.set(true); });

    let path = move || location.pathname.get();
    let rows = move || {
        let all = all_rows(&q.get(), &hits.get(), &recent.get(), &ctx.get(), &path(), ask_on.get());
        let s = scope.get();
        if s == "All" { all } else { all.into_iter().filter(|r| scope_groups(s).contains(&r.group)).collect() }
    };

    let close = move || open.set(false);
    let nav = move |href: String| { open.set(false); navigate.with_value(|n| n(&href, Default::default())); };
    let run = move |act: Act| match act {
        Act::Go(href) => nav(href),
        Act::Hit(h) => { push_recent(&h); nav(h.href); }
        Act::QuickAdd => { close(); dispatch("fd:quick-add"); }
        Act::Inbox => { close(); dispatch("fd:toggle-inbox"); }
        Act::Keys => { close(); help.set(true); }
        Act::Ask(text) => { close(); open_ask(text); }
        Act::StopTimer => {
            close();
            spawn_local(async move {
                match api::post::<Value, _>("/api/timer/stop", &json!({})).await {
                    Ok(v) => { toasts.success(v["ok"].as_str().unwrap_or("Timer stopped").to_string()); ctx.try_update(|c| c.timer_running = false); }
                    Err(e) => toasts.error(e.error),
                }
            });
        }
        Act::StartTimer(id, title) => {
            close();
            spawn_local(async move {
                match api::post::<Value, _>(&format!("/api/tasks/{id}/timer/start"), &json!({})).await {
                    Ok(_) => { toasts.success(format!("Timer started on “{title}”")); ctx.try_update(|c| c.timer_running = true); }
                    Err(e) => toasts.error(e.error),
                }
            });
        }
    };
    let run_index = move |i: usize| if let Some(r) = rows().into_iter().nth(i) { run(r.act); };

    // Opening: a fresh query, the saved recents, the current switches and timer, focus in the field.
    Effect::new(move |_| {
        if open.get() {
            q.set(String::new());
            hits.set(vec![]);
            active.set(0);
            scope.set("All");
            recent.set(read_recent());
            phone.set(is_phone());
            load_ctx();
        }
    });
    Effect::new(move |_| if let Some(i) = input.get() { let _ = i.focus(); });
    Effect::new(move |_| if let Some(i) = m_input.get() { let _ = i.focus(); });

    // Typing: search after 150 ms (2+ characters); a newer query wins.
    Effect::new(move |_| {
        let v = q.get();
        let n = seq.get_value().wrapping_add(1);
        seq.set_value(n);
        if v.trim().chars().count() < 2 { hits.set(vec![]); return; }
        set_timeout(move || {
            if seq.try_get_value() != Some(n) { return; }
            spawn_local(async move {
                let url = format!("/api/search?q={}", String::from(js_sys::encode_uri_component(&v)));
                if let Ok(h) = api::get::<Vec<Hit>>(&url).await {
                    if seq.try_get_value() == Some(n) { hits.try_set(h); }
                }
            });
        }, std::time::Duration::from_millis(150));
    });
    Effect::new(move |_| { q.track(); hits.with(|h| h.len()); scope.track(); active.set(0); });
    Effect::new(move |_| { let a = active.get(); if open.get_untracked() { scroll_nearest(&format!("#cmdk-list [data-idx=\"{a}\"]")); } });

    // Global shortcuts (Linear-style "G then X").
    let keys = window_event_listener(leptos::ev::keydown, move |e| {
        if known() == Some(false) { return; }
        let k = e.key();
        if (e.meta_key() || e.ctrl_key()) && k.to_lowercase() == "k" {
            e.prevent_default();
            if known().is_none() { pending.update(|p| *p = !*p); } else { open.update(|o| *o = !*o); }
            return;
        }
        if k == "Escape" {
            if help.try_get_untracked() == Some(true) { help.set(false); return; }
            if open.try_get_untracked() == Some(true) { open.set(false); return; }
        }
        if is_typing_target(e.target()) || e.meta_key() || e.ctrl_key() || e.alt_key() || dialog_open() { return; }
        if k == "/" { e.prevent_default(); ask_open(); return; }
        if known().is_none() { return; }
        if k == "?" { e.prevent_default(); help.set(true); return; }
        let k = k.to_lowercase();
        if k == "g" { g_pressed.set_value(js_sys::Date::now()); return; }
        if js_sys::Date::now() - g_pressed.try_get_value().unwrap_or(0.0) < 1200.0 {
            g_pressed.set_value(0.0);
            let c = ctx.try_get_untracked().unwrap_or_default();
            let dest = match k.as_str() {
                "d" => Some(("/dashboard", "")), "b" => Some(("/boards", "boards")), "t" => Some(("/timesheet", "time")),
                "c" => Some(("/contracts", "contracts")), "m" => Some(("/chat", "chat")), "n" => Some(("/notes", "notes")), _ => None,
            };
            if let Some((href, _)) = dest.filter(|(_, m)| m.is_empty() || !c.off(m)) {
                e.prevent_default();
                navigate.with_value(|n| n(href, Default::default()));
            }
            if k == "i" { e.prevent_default(); dispatch("fd:toggle-inbox"); }
            return;
        }
        if k == "c" && location.pathname.try_get_untracked().unwrap_or_default().starts_with("/boards/") { e.prevent_default(); dispatch("fd:quick-add"); }
    });
    // The header search buttons (search-fill icon) and anything else that asks for the palette.
    let clicks = window_event_listener(leptos::ev::click, move |e| {
        if known() == Some(false) { return; }
        let Some(el) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Ok(Some(btn)) = el.closest("button, [data-open-palette]") else { return };
        let asks = btn.has_attribute("data-open-palette")
            || (btn.closest("[role=dialog]").ok().flatten().is_none() && btn.query_selector("img[src$=\"/search-fill.svg\"]").ok().flatten().is_some());
        if asks { ask_open(); }
    });
    let opener = window_event_listener_untyped("fd:open-palette", move |_| ask_open());
    on_cleanup(move || { keys.remove(); clicks.remove(); opener.remove(); });

    let on_input_key = move |e: leptos::ev::KeyboardEvent| {
        let n = rows().len();
        match e.key().as_str() {
            "ArrowDown" => { e.prevent_default(); active.update(|a| *a = (*a + 1).min(n.saturating_sub(1))); }
            "ArrowUp" => { e.prevent_default(); active.update(|a| *a = a.saturating_sub(1)); }
            "Enter" => { e.prevent_default(); run_index(active.get_untracked()); }
            "Escape" => { e.stop_propagation(); close(); }
            _ => {}
        }
    };

    let chip_class = move |s: &'static str| move || if scope.get() == s {
        "relative h-6 rounded-full px-2.5 text-xs leading-[1.5] before:absolute before:-inset-x-0.5 before:-inset-y-2.5 before:content-[''] bg-brand-subtle text-brand-text"
    } else {
        "relative h-6 rounded-full px-2.5 text-xs leading-[1.5] before:absolute before:-inset-x-0.5 before:-inset-y-2.5 before:content-[''] bg-surface-2 text-muted hover:text-fg"
    };

    let desktop = move || view! {
        <div class="fixed inset-0 z-[95] bg-black/60 flex justify-center items-start pt-[120px] px-4 animate-[fade-in_.2s_ease-out]"
            on:mousedown=move |e| if e.target() == e.current_target() { close() }>
            <div role="dialog" aria-modal="true" aria-label="Command palette" class="modal-in w-full max-w-[640px] rounded-2xl bg-surface border border-line shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)] overflow-hidden">
                <div class="flex items-center gap-3 px-4 h-14 border-b border-line">
                    <ui::Svg html=si::ic(si::PALETTE_SEARCH, "size-[18px] text-fg shrink-0") />
                    <input node_ref=input autofocus prop:value=move || q.get() on:input=move |e| q.set(event_target_value(&e)) placeholder="Search tasks, boards, contracts, people…"
                        class="flex-1 h-full outline-none focus-visible:outline-none text-base leading-[1.4] font-semibold bg-transparent placeholder:text-faint placeholder:font-normal"
                        role="combobox" aria-expanded="true" aria-controls="cmdk-list"
                        aria-activedescendant=move || { let a = active.get(); (a < rows().len()).then(|| format!("cmdk-{a}")) }
                        on:keydown=on_input_key />
                    <Kbd text="Esc" />
                </div>
                <div role="tablist" aria-label="Search in" class="flex items-center gap-1.5 px-3.5 pt-2.5 pb-1">
                    {move || scopes(&ctx.get()).into_iter().map(|s| view! {
                        <button role="tab" aria-selected=move || (scope.get() == s).to_string() class=chip_class(s) on:click=move |_| scope.set(s)>{s}</button>
                    }).collect_view()}
                </div>
                <ul id="cmdk-list" role="listbox" class="max-h-[554px] overflow-y-auto p-2 flex flex-col gap-0.5">
                    {move || {
                        let rs = rows();
                        if rs.is_empty() {
                            return view! { <li class="px-4 py-8 text-center text-sm text-muted">{format!("No results for “{}”", q.get_untracked())}</li> }.into_any();
                        }
                        let mut prev = "";
                        rs.into_iter().enumerate().map(|(i, r)| {
                            let header = (i == 0 || prev != r.group).then_some(r.group);
                            prev = r.group;
                            let on = Signal::derive(move || active.get() == i);
                            let act = r.act.clone();
                            view! {
                                <li role="presentation">
                                    {header.map(|g| view! { <p class="px-3 pt-2 pb-1 text-xs leading-[1.3] font-semibold text-faint">{g}</p> })}
                                    <button id=format!("cmdk-{i}") data-idx=i.to_string() role="option" aria-selected=move || on.get().to_string()
                                        on:mousemove=move |_| if active.get_untracked() != i { active.set(i) }
                                        on:click=move |_| run(act.clone())
                                        class=move || if on.get() { "w-full flex items-center gap-3 px-3 h-11 rounded-lg text-left bg-brand text-white" } else { "w-full flex items-center gap-3 px-3 h-11 rounded-lg text-left text-fg" }>
                                        <span class="contents" inner_html=move || si::ic(r.icon, if on.get() { "size-4 shrink-0 text-ink" } else { "size-4 shrink-0 text-subtle" })></span>
                                        <span class="text-sm leading-[1.5] font-semibold truncate shrink-0 max-w-[60%]">{r.label.clone()}</span>
                                        {r.hint.clone().map(|h| view! { <span class=move || if on.get() { "text-xs leading-[1.5] truncate text-ink" } else { "text-xs leading-[1.5] truncate text-muted" }>{h}</span> })}
                                        {r.keys.map(|k| view! { <span class="ml-auto pl-3"><Kbd text=k active=on /></span> })}
                                    </button>
                                </li>
                            }
                        }).collect_view().into_any()
                    }}
                </ul>
                <div class="px-4 h-[45px] border-t border-line bg-surface-2 flex items-center gap-4 text-xs leading-[1.5] text-muted">
                    <span class="flex items-center gap-1.5"><Kbd text="↑↓" />" navigate"</span>
                    <span class="flex items-center gap-1.5"><Kbd text="↵" />" open"</span>
                    <span class="flex items-center gap-1.5"><Kbd text="?" />" shortcuts"</span>
                </div>
            </div>
        </div>
    };

    // Phones (Figma Mobile Screens: Search — Default / Results / No matches).
    let mobile = move || {
        let m_chip = move |s: &'static str| move || if scope.get() == s {
            "shrink-0 h-9 rounded-full px-3.5 text-[13px] font-medium border relative before:absolute before:-inset-y-1 before:inset-x-0 before:content-[''] bg-brand-subtle border-selected text-brand-text"
        } else {
            "shrink-0 h-9 rounded-full px-3.5 text-[13px] font-medium border relative before:absolute before:-inset-y-1 before:inset-x-0 before:content-[''] bg-surface border-line-strong text-fg"
        };
        view! {
            <div role="dialog" aria-modal="true" aria-label="Search" class="md:hidden fixed inset-0 z-[95] bg-ink flex flex-col animate-[fade-in_.2s_ease-out]">
                <header class="shrink-0 bg-surface border-b border-line pt-[env(safe-area-inset-top)]">
                    <div class="h-14 flex items-center gap-1 pl-1 pr-3">
                        <button type="button" on:click=move |_| close() aria-label="Back" class="size-11 grid place-items-center shrink-0"><ui::Svg html=si::ic(si::L_ARROW_LEFT, "size-5") /></button>
                        <label class="flex-1 min-w-0 h-11 flex items-center gap-2 rounded-full bg-surface-2 pl-3.5 pr-1">
                            <ui::Svg html=si::ic(si::SEARCH_FILL, "size-5 shrink-0 text-subtle") />
                            <input node_ref=m_input autofocus prop:value=move || q.get() on:input=move |e| q.set(event_target_value(&e)) type="search" enterkeyhint="go"
                                placeholder="Search tasks, boards, contracts, people…" aria-label="Search"
                                on:keydown=move |e| if e.key() == "Enter" { e.prevent_default(); run_index(0); }
                                class="flex-1 min-w-0 h-full bg-transparent text-base leading-[1.5] outline-none focus-visible:outline-none placeholder:text-faint [&::-webkit-search-cancel-button]:hidden" />
                            <Show when=move || !q.get().is_empty()>
                                <button type="button" on:click=move |_| { q.set(String::new()); if let Some(i) = m_input.get_untracked() { let _ = i.focus(); } } aria-label="Clear search" class="size-11 -my-1 grid place-items-center shrink-0 text-fg">
                                    <ui::Svg html=si::ic(si::X_CIRCLE_FILL, "size-5") />
                                </button>
                            </Show>
                        </label>
                    </div>
                </header>
                <div class="flex-1 min-h-0 overflow-y-auto overscroll-contain pb-[max(16px,env(safe-area-inset-bottom))]"
                    on:touchstart=move |_| if let Some(i) = m_input.get_untracked() { let _ = i.blur(); }>
                    <div role="tablist" aria-label="Search in" class="flex gap-2 overflow-x-auto px-4 pt-3 pb-1 [scrollbar-width:none]">
                        {move || scopes(&ctx.get()).into_iter().map(|s| view! {
                            <button type="button" role="tab" aria-selected=move || (scope.get() == s).to_string() class=m_chip(s) on:click=move |_| scope.set(s)>{s}</button>
                        }).collect_view()}
                    </div>
                    {move || {
                        // Consecutive rows of one group (Recent, Tasks, Boards…, Actions, Settings) share a card.
                        let mut groups: Vec<(&'static str, Vec<Row>)> = vec![];
                        for r in rows() {
                            match groups.last_mut() { Some((g, rs)) if *g == r.group => rs.push(r), _ => groups.push((r.group, vec![r])) }
                        }
                        let ql = q.get().trim().to_string();
                        let has_hits = groups.iter().any(|(g, _)| !matches!(*g, "Actions" | "Settings"));
                        let no_matches = ql.chars().count() >= 2 && !has_hits;
                        let label = move |g: &'static str| if g == "Actions" && !ql.is_empty() && has_hits { "More actions" } else { g };
                        view! {
                            {no_matches.then(|| view! {
                                <div class="flex flex-col items-center gap-1.5 px-6 pt-8 pb-4 text-center">
                                    <ui::Svg html=si::ic(si::SEARCH_FILL, "size-6 text-muted mb-1.5") />
                                    <p class="text-base leading-[1.4] font-semibold">{format!("No results for “{}”", q.get_untracked().trim())}</p>
                                    <p class="text-[13px] leading-[1.5] text-muted">"Check the spelling or try a scope chip."</p>
                                </div>
                            })}
                            {groups.into_iter().map(|(g, rs)| view! {
                                <section class="px-4 pt-4">
                                    <h2 class="pb-2 text-[13px] leading-[1.3] font-semibold text-muted">{label(g)}</h2>
                                    <ul class="card overflow-hidden py-1">
                                        {rs.into_iter().map(|r| { let act = r.act.clone(); view! {
                                            <li>
                                                <button type="button" on:click=move |_| run(act.clone()) class="w-full min-h-12 flex items-center gap-3 px-3 py-2 text-left active:bg-surface-2">
                                                    <span class="size-9 shrink-0 rounded-full bg-surface-2 grid place-items-center" inner_html=si::ic(r.icon, "size-4 text-fg")></span>
                                                    <span class="flex-1 min-w-0 flex flex-col">
                                                        <span class="text-[15px] leading-[1.4] font-semibold line-clamp-2">{r.label.clone()}</span>
                                                        {r.hint.clone().map(|h| view! { <span class="text-[13px] leading-[1.5] text-muted truncate">{h}</span> })}
                                                    </span>
                                                </button>
                                            </li>
                                        } }).collect_view()}
                                    </ul>
                                </section>
                            }).collect_view()}
                        }
                    }}
                </div>
            </div>
        }
    };

    view! {
        <Show when=move || open.get() && staff()>
            {move || if phone.get() { mobile().into_any() } else { desktop().into_any() }}
        </Show>
        <Show when=move || help.get() && staff()>
            <crate::projects::Modal title="Keyboard shortcuts".to_string() close=Callback::new(move |_| help.set(false))>
                <dl class="divide-y divide-line text-sm">
                    {SHORTCUTS.into_iter().map(|(k, d)| view! {
                        <div class="flex items-center justify-between py-2">
                            <dt class="text-muted">{d}</dt>
                            <dd><kbd class="font-mono text-xs bg-surface-2 border border-hover rounded px-2 py-1">{k}</kbd></dd>
                        </div>
                    }).collect_view()}
                </dl>
            </crate::projects::Modal>
        </Show>
    }
}
