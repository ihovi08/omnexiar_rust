//! The shell's live pieces: the notifications bell (src/components/shell/NotificationBell.tsx), the nav badges
//! (useLiveCounts in AppNav.tsx), the "new version available" prompt after a deploy (src/lib/stale-build.ts), and
//! the crash reporter that sends browser errors to the server logs (the REPORTER script in src/app/layout.tsx).
use crate::live;
use crate::ui::{self, toasts, Svg};
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_location, use_navigate};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

// ───────────── Crash reporter ─────────────

/// Sends uncaught errors, rejected promises and Rust panics to /api/client-error (at most 5 per page load).
pub fn install_reporter() {
    let w = window();
    let on_error = Closure::<dyn Fn(web_sys::ErrorEvent)>::new(|e: web_sys::ErrorEvent| {
        let err = e.error();
        if e.message().is_empty() && (err.is_undefined() || err.is_null()) { return; }
        report(json!({ "kind": "error", "message": if e.message().is_empty() { js_text(&err) } else { e.message() },
            "source": e.filename(), "line": e.lineno(), "col": e.colno(), "stack": stack_of(&err) }));
    });
    let _ = w.add_event_listener_with_callback("error", on_error.as_ref().unchecked_ref());
    on_error.forget();
    let on_reject = Closure::<dyn Fn(web_sys::PromiseRejectionEvent)>::new(|e: web_sys::PromiseRejectionEvent| {
        let r = e.reason();
        let msg = js_sys::Reflect::get(&r, &"message".into()).ok().filter(|m| m.is_string()).map(|m| js_text(&m)).unwrap_or_else(|| js_text(&r));
        report(json!({ "kind": "rejection", "message": msg, "stack": stack_of(&r) }));
    });
    let _ = w.add_event_listener_with_callback("unhandledrejection", on_reject.as_ref().unchecked_ref());
    on_reject.forget();
    // A panic stops the app ("Application error" in Next): report it, then let the console hook print it.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(json!({ "kind": "panic", "message": info.to_string(), "stack": "" }));
        previous(info);
    }));
}

fn js_text(v: &JsValue) -> String { v.as_string().unwrap_or_else(|| String::from(js_sys::JsString::from(js_sys::Object::from(v.clone()).to_string()))) }
fn stack_of(v: &JsValue) -> String {
    if v.is_undefined() || v.is_null() { return String::new(); }
    js_sys::Reflect::get(v, &"stack".into()).ok().and_then(|s| s.as_string()).unwrap_or_default()
}

/// Sent at once with fetch(keepalive), so it still goes out while a panic tears the app down.
fn report(mut d: Value) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SENT: AtomicU32 = AtomicU32::new(0);
    if SENT.fetch_add(1, Ordering::Relaxed) >= 5 { return; }
    d["path"] = json!(window().location().pathname().unwrap_or_default());
    let init = js_sys::Object::new();
    let headers = js_sys::Object::new();
    let set = |o: &js_sys::Object, k: &str, v: JsValue| { let _ = js_sys::Reflect::set(o, &k.into(), &v); };
    set(&headers, "content-type", "application/json".into());
    set(&init, "method", "POST".into());
    set(&init, "keepalive", true.into());
    set(&init, "headers", headers.into());
    set(&init, "body", d.to_string().into());
    let _ = window().fetch_with_str_and_init("/api/client-error", init.unchecked_ref());
}

// ───────────── Shell: connection, nav badges, new version ─────────────

/// Nav badge counts by nav href ("/contracts", "/chat").
#[derive(Clone, Copy)]
pub struct NavCounts(RwSignal<HashMap<String, i64>>);

/// Called by the shell on every page: starts the live link, keeps the nav badges current (on every page change,
/// when the tab comes back into view, on chat activity, notifications and reconnects), and offers a reload when a
/// new web build is out.
pub fn shell_live() {
    live::start();
    let counts = NavCounts(RwSignal::new(HashMap::new()));
    provide_context(counts);
    let timer = StoredValue::new(None::<TimeoutHandle>);
    let refresh = move || {
        if let Some(h) = timer.try_get_value().flatten() { h.clear(); }
        let h = set_timeout_with_handle(move || {
            spawn_local(async move {
                let Ok(r) = Request::get("/api/nav-counts").send().await else { return };
                if !r.ok() { return; }
                if let Ok(c) = r.json::<HashMap<String, i64>>().await { counts.0.try_set(c); }
            });
        }, Duration::from_millis(400)).ok();
        timer.try_set_value(h);
    };
    let location = use_location();
    Effect::new(move |_| { location.pathname.track(); refresh(); });
    let vis = window_event_listener_untyped("visibilitychange", move |_| { if !document().hidden() { refresh(); } });
    on_cleanup(move || vis.remove());
    let t = toasts();
    live::on(move |name, _| match name {
        "channel:activity" | "notification" | "connect" | "message:new" => refresh(),
        "build:new" => t.action("A new version of Omnexiar is available.", "Reload", true, || { let _ = window().location().reload(); }),
        _ => {}
    });
}

/// The count next to a nav tab ("3 new"), as AppNav renders it.
#[component]
pub fn NavBadge(href: &'static str) -> impl IntoView {
    let counts = use_context::<NavCounts>();
    let n = move || counts.and_then(|c| c.0.with(|m| m.get(href).copied())).unwrap_or(0);
    move || (n() > 0).then(|| {
        let n = n();
        view! {
            <span class="rounded-full bg-brand px-1.5 text-xs leading-[1.5] font-normal text-white" aria-label=format!("{n} new")>
                {if n > 99 { "99+".to_string() } else { n.to_string() }}
            </span>
        }
    })
}

// ───────────── Notifications bell ─────────────

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    title: String,
    body: Option<String>,
    href: String,
    read: bool,
    created_at: String,
    actor_name: Option<String>,
}

#[derive(Deserialize)]
struct Inbox { items: Vec<Item>, unread: i64 }

const BELL: &str = r#"<path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>"#;
const MESSAGE_SQUARE: &str = r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#;
const SIGNATURE: &str = r#"<path d="m21 17-2.156-1.868A.5.5 0 0 0 18 15.5v.5a1 1 0 0 1-1 1h-2a1 1 0 0 1-1-1c0-2.545-3.991-3.97-8.5-4a1 1 0 0 0 0 5c4.153 0 4.745-11.295 5.708-13.5a2.5 2.5 0 1 1 3.31 3.284"/><path d="M3 21h18"/>"#;
const FILE_CHECK: &str = r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="m9 15 2 2 4-4"/>"#;

fn icon_for(kind: &str) -> &'static str {
    match kind {
        "ASSIGNED" => ui::lucide::USER_PLUS,
        "MENTION" => ui::lucide::AT_SIGN,
        "COMMENT" | "DM" => MESSAGE_SQUARE,
        "SIGN_REQUEST" | "DECLINED" => SIGNATURE,
        "SIGNED" | "COMPLETED" => FILE_CHECK,
        "TIMESHEET_SUBMITTED" | "TIMESHEET_APPROVED" | "TIMESHEET_REJECTED" => ui::lucide::CLOCK,
        _ => BELL,
    }
}

/// "12 min ago" / "2 h ago" today, then "Fri 17:42" this week, then "12 Nov" (Figma notification times).
fn when(iso: &str) -> String {
    let d = ui::date(iso);
    let mins = ((js_sys::Date::now() - d.get_time()) / 60000.0).round() as i64;
    if mins < 1 { return "Just now".into(); }
    if mins < 60 { return format!("{mins} min ago"); }
    if mins < 12 * 60 { return format!("{} h ago", (mins as f64 / 60.0).round() as i64); }
    let opts = js_sys::Object::new();
    let set = |k: &str, v: &str| { let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into()); };
    if mins < 6 * 24 * 60 {
        set("weekday", "short");
        set("hour", "2-digit");
        set("minute", "2-digit");
        return String::from(d.to_locale_string("en-GB", &opts)).replacen(',', "", 1);
    }
    set("day", "numeric");
    set("month", "short");
    String::from(d.to_locale_date_string("en-GB", &opts))
}

/// The bell in the header: unread dot, the latest notifications, Mark all read, and a toast for each new one.
#[component]
pub fn Bell() -> impl IntoView {
    let t = toasts();
    let open = RwSignal::new(false);
    let items = RwSignal::new(None::<Vec<Item>>);
    let unread = RwSignal::new(0i64);
    let all = RwSignal::new(false);
    let root = NodeRef::<leptos::html::Div>::new();
    let sheet = NodeRef::<leptos::html::Div>::new();
    let navigate = StoredValue::new_local(use_navigate());
    let go = move |href: String| {
        if navigate.try_with_value(|f| f(&href, Default::default())).is_none() { let _ = window().location().set_href(&href); }
    };

    let load = move |with_items: bool| {
        spawn_local(async move {
            let url = if with_items { "/api/inbox" } else { "/api/inbox?limit=0" };
            let Ok(r) = Request::get(url).send().await else { return };
            if !r.ok() { return; }
            if let Ok(b) = r.json::<Inbox>().await {
                unread.try_set(b.unread);
                if with_items { items.try_set(Some(b.items)); }
            }
        });
    };
    load(false);
    Effect::new(move |_| { if open.get() && items.with_untracked(|i| i.is_none()) { load(true); } });

    // New notifications arrive live; after a dropped link, catch up on what came in meanwhile.
    live::on(move |name, d| match name {
        "notification" => {
            unread.try_update(|u| *u += 1);
            if open.get_untracked() { load(true); } else { items.try_set(None); }
            if d["quiet"].as_bool() == Some(true) { return; }
            let href = d["href"].as_str().unwrap_or("/").to_string();
            let title = d["title"].as_str().unwrap_or("").to_string();
            // No toast for a chat message in the chat that's already open.
            let path = window().location().pathname().unwrap_or_default();
            if !path.starts_with(href.split('?').next().unwrap_or("")) || !href.starts_with("/chat") {
                t.action(title, "Open", false, move || go(href.clone()));
            }
        }
        "connect" => load(open.get_untracked()),
        _ => {}
    });

    // Close on a click outside or Escape.
    let down = window_event_listener(leptos::ev::mousedown, move |e| {
        if !open.get_untracked() { return; }
        let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
        let within = |r: Option<web_sys::HtmlDivElement>| r.zip(target.clone()).is_some_and(|(r, n)| r.contains(Some(&n)));
        let inside = within(root.get_untracked()) || within(sheet.get_untracked());
        if !inside { open.set(false); }
    });
    let key = window_event_listener(leptos::ev::keydown, move |e| { if e.key() == "Escape" { open.set(false); } });
    // The phone bell and the command palette's "Open inbox" (G then I) toggle this panel.
    let toggle = window_event_listener_untyped("fd:toggle-inbox", move |_| { open.try_update(|o| *o = !*o); });
    on_cleanup(move || { down.remove(); key.remove(); toggle.remove(); });

    let mark_all = move |_| {
        unread.set(0);
        items.update(|l| if let Some(l) = l { for x in l.iter_mut() { x.read = true; } });
        spawn_local(async move { let _ = crate::api::post::<Value, _>("/api/inbox/read-all", &json!({})).await; });
    };
    let open_item = move |n: Item| {
        open.set(false);
        if !n.read {
            unread.update(|u| *u = (*u - 1).max(0));
            items.update(|l| if let Some(l) = l { for x in l.iter_mut().filter(|x| x.id == n.id) { x.read = true; } });
            let id = n.id.clone();
            spawn_local(async move { let _ = crate::api::post::<Value, _>(&format!("/api/inbox/{id}/read"), &json!({})).await; });
        }
        go(n.href.clone());
    };

    let list = move || view! {
                    <ul class="max-md:flex-1 max-h-[60vh] max-md:max-h-none overflow-y-auto">
                        {move || match items.get() {
                            None => view! { <li class="px-4 py-6 text-sm text-muted">"Loading notifications…"</li> }.into_any(),
                            Some(list) if list.is_empty() => view! {
                                <li class="px-6 pb-6">
                                    <div>
                                        <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                                            <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=ui::lucide(BELL, "size-6 text-brand-text") /></span>
                                            <h3 class="text-base leading-[1.4] font-semibold text-fg">"You’re all caught up"</h3>
                                            <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Assignments, mentions, signatures and timesheet decisions show up here."</p>
                                        </div>
                                    </div>
                                </li>
                            }.into_any(),
                            Some(list) => {
                                let shown: Vec<Item> = if all.get() { list } else { list.into_iter().take(6).collect() };
                                shown.into_iter().map(|n| {
                                    let row = if n.read { "w-full text-left px-4 py-3 flex items-start gap-3 hover:bg-surface-2 group-even:bg-surface-2/50" } else { "w-full text-left px-4 py-3 flex items-start gap-3 bg-brand-subtle hover:bg-surface-2" };
                                    let text = if n.read { "block text-sm leading-[1.5] text-muted" } else { "block text-sm leading-[1.5] text-fg" };
                                    let item = n.clone();
                                    view! {
                                        <li class="group">
                                            <button class=row title=n.body.clone().unwrap_or_default() on:click=move |_| open_item(item.clone())>
                                                {match n.actor_name.clone() {
                                                    Some(a) => view! { <crate::Avatar name=a size=32 /> }.into_any(),
                                                    None => view! { <span class="size-8 rounded-full grid place-items-center shrink-0 bg-surface-2 text-muted"><Svg html=ui::lucide(icon_for(&n.kind), "size-4") /></span> }.into_any(),
                                                }}
                                                <span class="flex-1 min-w-0 flex flex-col gap-0.5">
                                                    <span class=text>{n.title.clone()}</span>
                                                    <span class="block text-xs leading-[1.5] text-faint">{when(&n.created_at)}</span>
                                                </span>
                                                {(!n.read).then(|| view! { <span class="size-2 rounded-full bg-brand mt-0 shrink-0" aria-label="Unread"></span> })}
                                            </button>
                                        </li>
                                    }
                                }).collect_view().into_any()
                            }
                        }}
                    </ul>
                    <Show when=move || items.with(|l| l.as_ref().map(|l| l.len()).unwrap_or(0) > 6)>
                        <button on:click=move |_| all.update(|a| *a = !*a)
                            class="w-full h-11 shrink-0 text-xs leading-[1.3] font-medium text-muted hover:text-fg hover:underline">
                            {move || if all.get() { "Show fewer" } else { "View all" }}
                        </button>
                    </Show>
    };
    let header = move || view! {
        <h2 class="text-base leading-[1.4] font-semibold flex-1">"Notifications"</h2>
        <button class="h-11 px-2 text-xs leading-[1.3] font-medium text-brand-text hover:underline disabled:text-faint disabled:no-underline"
            disabled=move || unread.get() == 0 on:click=mark_all>"Mark all read"</button>
    };
    view! {
        // Phones: the header holding the bell is hidden, so the inbox opens as a full screen of its own.
        <Show when=move || open.get()>
            <leptos::portal::Portal>
                <div node_ref=sheet class="md:hidden fixed inset-0 z-[80] bg-surface flex flex-col pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)]" role="dialog" aria-modal="true" aria-label="Notifications">
                    <div class="flex items-center gap-2 pl-4 pr-2 h-14 shrink-0">
                        {header()}
                        <button class="size-11 grid place-items-center rounded-full hover:bg-surface-2" aria-label="Close notifications" on:click=move |_| open.set(false)>
                            <Svg html=ui::lucide(ui::lucide::X, "size-5") />
                        </button>
                    </div>
                    {list()}
                </div>
            </leptos::portal::Portal>
        </Show>
        <div class="relative" node_ref=root>
            <button on:click=move |_| open.update(|o| *o = !*o)
                aria-label=move || { let n = unread.get(); if n > 0 { format!("Notifications, {n} unread") } else { "Notifications".into() } }
                aria-expanded=move || open.get().to_string()
                class=move || if open.get() {
                    "hit-44 size-[35px] grid place-items-center rounded-full border transition-colors border-brand bg-brand text-white hover:bg-brand-600"
                } else {
                    "hit-44 size-[35px] grid place-items-center rounded-full border transition-colors border-hover bg-surface-2 text-fg hover:border-line-strong"
                }>
                <img src="/brand/icons/bell-fill.svg" alt="" aria-hidden="true" width="16" height="16" class="size-4" />
                <Show when=move || { unread.get() > 0 }>
                    <span class="absolute top-[9px] right-[10px] size-2 rounded-full bg-delayed"></span>
                </Show>
            </button>
            <Show when=move || open.get()>
                <div class="max-md:hidden absolute right-0 top-[51px] z-50 w-[min(400px,calc(100vw-1.5rem))] rounded-xl bg-surface shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)] overflow-hidden" role="dialog" aria-label="Notifications">
                    <div class="flex items-center gap-2 pl-4 pr-2 h-[47px]">
                        {header()}
                    </div>
                    {list()}
                </div>
            </Show>
        </div>
    }
}
