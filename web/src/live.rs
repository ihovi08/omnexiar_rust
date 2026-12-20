//! Live updates in the browser (src/components/shell/SocketProvider.tsx): one connection per tab to GET /api/live,
//! a long poll that answers as soon as something happens (server/src/live_hub.rs), then asks again at once.
//! Pages join rooms ("channel:<id>", "board:<id>") while they are open and subscribe to events by name, as they
//! did with socket.on(...). Two extra events mirror Socket.IO's: "connect" after the link came back or the server
//! restarted (refetch what you show), and "disconnect". A failing link retries with a growing delay (2 s → 30 s)
//! and tells the server (/api/realtime/report), so the problem shows in its logs.
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

type Sub = Rc<dyn Fn(&str, &Value)>;

#[derive(Default)]
struct St {
    started: bool,
    /// room → how many open views joined it
    rooms: BTreeMap<String, u32>,
    subs: Vec<(u64, Sub)>,
    next: u64,
    cursor: u64,
    abort: Option<web_sys::AbortController>,
    connected: bool,
    build: Option<String>,
    stale: bool,
    fails: u32,
    reported: u32,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
}

/// Starts the connection once per tab (the shell calls it on every page; later calls do nothing).
pub fn start() {
    let first = ST.with_borrow_mut(|s| !std::mem::replace(&mut s.started, true));
    if first { tick(); }
}

/// Whether the live link is up (pages poll less often while it is).
pub fn connected() -> bool { ST.with_borrow(|s| s.connected) }

/// Listen to the rooms' events while the calling view is open ("board:join" / "board:leave").
pub fn join(room: String) {
    let added = ST.with_borrow_mut(|s| {
        let n = s.rooms.entry(room.clone()).or_insert(0);
        *n += 1;
        *n == 1
    });
    if added { restart(); }
    on_cleanup(move || {
        ST.with_borrow_mut(|s| {
            if let Some(n) = s.rooms.get_mut(&room) {
                *n -= 1;
                if *n == 0 { s.rooms.remove(&room); }
            }
        });
    });
}

/// socket.on(...) for every event while the calling view is open: `f(name, data)`.
pub fn on(f: impl Fn(&str, &Value) + 'static) {
    let id = ST.with_borrow_mut(|s| {
        s.next += 1;
        s.subs.push((s.next, Rc::new(f)));
        s.next
    });
    on_cleanup(move || ST.with_borrow_mut(|s| s.subs.retain(|(i, _)| *i != id)));
}

fn dispatch(name: &str, data: &Value) {
    let subs: Vec<Sub> = ST.with_borrow(|s| s.subs.iter().map(|(_, f)| f.clone()).collect());
    for f in subs { f(name, data); }
}

/// A room was added: end the waiting poll so the next one asks for it.
fn restart() {
    if let Some(a) = ST.with_borrow(|s| s.abort.clone()) { a.abort(); }
}

fn tick() {
    let (url, ctrl) = ST.with_borrow_mut(|s| {
        let rooms = s.rooms.keys().cloned().collect::<Vec<_>>().join(",");
        let ctrl = web_sys::AbortController::new().ok();
        s.abort = ctrl.clone();
        (format!("/api/live?c={}&rooms={}", s.cursor, js_sys::encode_uri_component(&rooms)), ctrl)
    });
    spawn_local(async move {
        let mut req = Request::get(&url);
        if let Some(c) = &ctrl { req = req.abort_signal(Some(&c.signal())); }
        let r = req.send().await;
        let aborted = ctrl.as_ref().is_some_and(|c| c.signal().aborted());
        ST.with_borrow_mut(|s| s.abort = None);
        let delay = match r {
            Ok(resp) if resp.ok() => match resp.json::<Value>().await {
                Ok(v) => { handle(v); 0 }
                Err(_) if aborted => 0,
                Err(e) => fail(&format!("bad answer: {e}")),
            },
            _ if aborted => 0,
            // Signed out: the page is on its way to the sign-in screen; check again later.
            Ok(resp) if resp.status() == 401 => { set_down(); 30_000 }
            Ok(resp) => fail(&format!("HTTP {}", resp.status())),
            Err(e) => fail(&e.to_string()),
        };
        if delay == 0 { tick(); } else { set_timeout(tick, Duration::from_millis(delay)); }
    });
}

fn handle(v: Value) {
    let c = v["c"].as_u64().unwrap_or(0);
    let reset = v["reset"].as_bool().unwrap_or(false);
    let build = v["build"].as_str().unwrap_or("").to_string();
    let (catch_up, new_build) = ST.with_borrow_mut(|s| {
        let had = s.cursor != 0;
        let back = !s.connected;
        s.cursor = c;
        s.fails = 0;
        s.connected = true;
        let new_build = match &s.build {
            None => { s.build = Some(build.clone()); false }
            Some(b) if !build.is_empty() && *b != build && !s.stale => { s.stale = true; true }
            _ => false,
        };
        (had && (reset || back), new_build)
    });
    if catch_up { dispatch("connect", &Value::Null); }
    if new_build { dispatch("build:new", &json!(build)); }
    if let Some(list) = v["events"].as_array() {
        for e in list { dispatch(e["e"].as_str().unwrap_or(""), &e["d"]); }
    }
}

fn set_down() {
    let was = ST.with_borrow_mut(|s| std::mem::replace(&mut s.connected, false));
    if was { dispatch("disconnect", &Value::Null); }
}

/// A failed poll: mark the link down, report it (at most 3 times per page), and say how long to wait.
fn fail(why: &str) -> u64 {
    set_down();
    let (fails, report) = ST.with_borrow_mut(|s| {
        s.fails += 1;
        let report = s.fails >= 2 && s.reported < 3;
        if report { s.reported += 1; }
        (s.fails, report.then_some(s.reported))
    });
    web_sys::console::warn_1(&format!("[realtime] connection failed: {why}").into());
    if let Some(attempt) = report {
        let body = json!({ "message": why, "description": null, "context": null, "transport": "long-poll", "attempt": attempt });
        spawn_local(async move {
            if let Ok(req) = Request::post("/api/realtime/report").json(&body) { let _ = req.send().await; }
        });
    }
    (2000u64 << (fails - 1).min(4)).min(30_000)
}

/// Runs `f` now, or once the person stops typing in `scope` (a field inside it has focus); checked every second.
/// Live reloads never overwrite what someone is in the middle of typing (TaskDrawer's liveVersion effect).
pub fn when_not_typing(scope: &'static str, f: impl Fn() + Copy + 'static) {
    let typing = document().active_element().is_some_and(|a| {
        a.matches("input, textarea, select, [contenteditable=true]").unwrap_or(false) && a.closest(scope).ok().flatten().is_some()
    });
    if typing { set_timeout(move || when_not_typing(scope, f), Duration::from_secs(1)); } else { f(); }
}

/// A burst of events (several writes at once) becomes one reload, 150 ms after the last.
pub fn debounced(f: impl Fn() + Copy + Send + Sync + 'static) -> impl Fn() + Copy + 'static {
    let timer = StoredValue::new(None::<TimeoutHandle>);
    move || {
        if let Some(h) = timer.try_get_value().flatten() { h.clear(); }
        let h = set_timeout_with_handle(f, Duration::from_millis(150)).ok();
        timer.try_set_value(h);
    }
}
