//! Calls to omnexiar-server. Same origin, so the session cookie goes along by itself.
use gloo_net::http::{Request, Response};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

/// Signed out: the page is already on its way to the sign-in screen.
pub const SIGNED_OUT: &str = "__signed_out__";
/// The server's answer while a required two-factor setup is pending (auth.rs MFA_SETUP_FIRST).
pub const MFA_SETUP_FIRST: &str = "Set up two-factor authentication first";

/// Opens the required two-factor setup (/settings?enforce=2fa) once. Many calls can be refused at the same time (the
/// Shell's /api/me, the bell, live updates, the search palette); a second navigation would abort the first, and on the
/// setup screen itself it would reload the page forever.
pub fn open_mfa_setup() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STARTED: AtomicBool = AtomicBool::new(false);
    let loc = leptos::prelude::window().location();
    let on_setup = loc.pathname().map(|p| p == "/settings").unwrap_or(false) && loc.search().map(|s| s.contains("enforce=2fa")).unwrap_or(false);
    if on_setup || STARTED.swap(true, Ordering::SeqCst) { return; }
    let _ = loc.replace("/settings?enforce=2fa");
}

/// Sign-in through /api/auth/expired, carrying the page being opened so sign-in can return to it.
pub fn expired_url() -> String {
    let loc = leptos::prelude::window().location();
    let path = loc.pathname().unwrap_or_default();
    if path.is_empty() || path == "/" || path.starts_with("/login") { return "/api/auth/expired".into(); }
    let here = format!("{path}{}", loc.search().unwrap_or_default());
    format!("/api/auth/expired?next={}", String::from(js_sys::encode_uri_component(&here)))
}

/// `?next=` on the sign-in page, when it is a path in this app (never another site).
pub fn login_next() -> Option<String> {
    let search = leptos::prelude::window().location().search().ok()?;
    let params = web_sys::UrlSearchParams::new_with_str(&search).ok()?;
    let n = params.get("next")?;
    let ok = n.starts_with('/') && !n.starts_with("//") && !n.contains('\\') && !n.contains("://") && !n.starts_with("/login") && !n.starts_with("/api/");
    ok.then_some(n)
}

/// An error the server explained: `title`/`detail` drive the sign-in alert, `error` is the plain message.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ApiErr {
    pub error: String,
    pub title: Option<String>,
    pub detail: Option<String>,
    #[serde(default)]
    pub locked: bool,
    /// The two-factor step ended (ticket expired or too many wrong codes): start again from the password.
    #[serde(default)]
    pub restart: bool,
    /// The HTTP status (404 shows the not-found page).
    #[serde(skip)]
    pub status: u16,
}
impl ApiErr {
    fn msg(m: &str) -> Self { Self { error: m.into(), ..Default::default() } }
    pub fn signed_out(&self) -> bool { self.error == SIGNED_OUT }
}

async fn read<T: DeserializeOwned>(r: Response, redirect_on_401: bool) -> Result<T, ApiErr> {
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if status == 401 && redirect_on_401 {
        // Through /api/auth/expired, which clears a session cookie that no longer belongs to a usable account.
        let loc = leptos::prelude::window().location();
        let _ = loc.set_href(&expired_url());
        return Err(ApiErr::msg(SIGNED_OUT));
    }
    // A role that requires two-factor without it set up yet: only the setup screen works (requireUser in lib/auth.ts).
    if status == 403 && redirect_on_401 && v["error"].as_str() == Some(MFA_SETUP_FIRST) {
        open_mfa_setup();
        return Err(ApiErr::msg(SIGNED_OUT));
    }
    if !(200..300).contains(&status) {
        let mut e: ApiErr = serde_json::from_value(v).unwrap_or_default();
        if e.error.is_empty() {
            e.error = "Something went wrong. Please try again.".into();
        }
        e.status = status;
        return Err(e);
    }
    serde_json::from_value(v).map_err(|e| ApiErr::msg(&format!("Unexpected answer from the server ({e})")))
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, ApiErr> {
    let v = get_value(path, false).await?;
    serde_json::from_value(v).map_err(|e| ApiErr::msg(&format!("Unexpected answer from the server ({e})")))
}

/// The answer for `path` as JSON (a prefetched copy, else the network); with `keep`, remembered for [`load`].
async fn get_value(path: &str, keep: bool) -> Result<Value, ApiErr> {
    load_value(path, keep).await.map_err(signed_out_check)
}

/// A screen's own request answered "signed out" (or "set up two-factor first"): leave for sign-in. Background
/// loads (warm-up, prefetch) never do this: they may ask for a page this person can't open, which is not a sign-out.
fn signed_out_check(e: ApiErr) -> ApiErr {
    if e.status == 401 {
        let _ = leptos::prelude::window().location().set_href(&expired_url());
        return ApiErr::msg(SIGNED_OUT);
    }
    if e.status == 403 && e.error == MFA_SETUP_FIRST {
        open_mfa_setup();
        return ApiErr::msg(SIGNED_OUT);
    }
    e
}

/// [`get_value`] without leaving for sign-in on a 401.
async fn load_value(path: &str, keep: bool) -> Result<Value, ApiErr> {
    let gen = GEN.with(|g| g.get());
    let v = match take_prefetched(path) {
        Some(v) => v,
        None => fetch_shared(path).await?,
    };
    // Not if something changed while it was on its way: it may predate the change.
    if keep && GEN.with(|g| g.get()) == gen { KEPT.with(|m| m.borrow_mut().insert(key(path), (js_sys::Date::now(), v.clone()))); }
    Ok(v)
}

// ─── One request per address at a time ─────────────────────────────────────────────────────────────────────────
// A screen opening while its data is already on the way (pointed at a moment ago) waits for that answer instead of
// asking again.

struct Flight { done: Option<Result<Value, ApiErr>>, waiting: Vec<std::task::Waker> }
type Shared = std::rc::Rc<std::cell::RefCell<Flight>>;
thread_local! { static FLIGHTS: std::cell::RefCell<std::collections::HashMap<String, Shared>> = Default::default(); }

struct Wait(Shared);
impl std::future::Future for Wait {
    type Output = Result<Value, ApiErr>;
    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {
        let mut f = self.0.borrow_mut();
        match &f.done {
            Some(r) => std::task::Poll::Ready(r.clone()),
            None => { f.waiting.push(cx.waker().clone()); std::task::Poll::Pending }
        }
    }
}

async fn fetch_shared(path: &str) -> Result<Value, ApiErr> {
    let k = key(path);
    if let Some(f) = FLIGHTS.with(|m| m.borrow().get(&k).cloned()) { return Wait(f).await; }
    let f: Shared = std::rc::Rc::new(std::cell::RefCell::new(Flight { done: None, waiting: vec![] }));
    FLIGHTS.with(|m| m.borrow_mut().insert(k.clone(), f.clone()));
    let r = match Request::get(path).send().await {
        // Never leaves the page itself: the caller decides (see signed_out_check).
        Ok(r) => read::<Value>(r, false).await,
        Err(_) => Err(ApiErr::msg("Can't reach the server")),
    };
    FLIGHTS.with(|m| m.borrow_mut().remove(&k));
    let waiting = { let mut b = f.borrow_mut(); b.done = Some(r.clone()); std::mem::take(&mut b.waiting) };
    for w in waiting { w.wake(); }
    r
}

// ─── Screens open at once ───────────────────────────────────────────────────────────────────────────────────────
// The last answer each screen loaded is kept in memory, so going back to a screen shows it straight away while the
// fresh answer loads, instead of a skeleton. Anything changed in the app (a save, a delete, a message) forgets them
// all, so a screen never shows something as it was before your own change; so does signing out.

thread_local! {
    static KEPT: std::cell::RefCell<std::collections::HashMap<String, (f64, Value)>> = Default::default();
    static GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static VISIT: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
    static DELIVERED: std::cell::RefCell<std::collections::HashMap<String, u64>> = Default::default();
    static FRESH: std::cell::RefCell<std::collections::HashMap<String, Value>> = Default::default();
}

/// A new visit starts: called (before the router acts) for a click on a link, and for back and forward.
pub fn new_visit() { VISIT.with(|v| v.set(v.get() + 1)); }

/// Starts counting visits: link clicks and back/forward, caught before the router handles them.
pub fn watch_visits() {
    use wasm_bindgen::{closure::Closure, JsCast};
    let w = leptos::prelude::window();
    let click = Closure::<dyn Fn(web_sys::Event)>::new(|e: web_sys::Event| {
        let on_link = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("a[href]").ok().flatten()).is_some();
        if on_link { new_visit(); }
    });
    let pop = Closure::<dyn Fn(web_sys::Event)>::new(|_| new_visit());
    let near = Closure::<dyn Fn(web_sys::Event)>::new(|e: web_sys::Event| {
        let a = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("a[href]").ok().flatten());
        if let Some(href) = a.and_then(|a| a.get_attribute("href")).filter(|h| h.starts_with('/')) { prefetch_link(&href); }
    });
    for ev in ["mouseover", "touchstart", "focusin"] {
        let _ = w.add_event_listener_with_callback_and_bool(ev, near.as_ref().unchecked_ref(), true);
    }
    near.forget();
    let _ = w.add_event_listener_with_callback_and_bool("click", click.as_ref().unchecked_ref(), true);
    let _ = w.add_event_listener_with_callback_and_bool("popstate", pop.as_ref().unchecked_ref(), true);
    click.forget();
    pop.forget();
}
const KEPT_MS: f64 = 15.0 * 60_000.0;

fn kept(path: &str) -> Option<Value> {
    KEPT.with(|m| m.borrow().get(&key(path)).filter(|(at, _)| js_sys::Date::now() - at < KEPT_MS).map(|(_, v)| v.clone()))
}

/// Before a change. Frequent ones only touch their own screens, so they forget only those answers: chat traffic
/// (messages, reads, typing, encryption keys), notifications marked read, and notes saving as you type. Anything
/// else forgets them all.
fn forget_after(path: &str) {
    let only: &[&str] = if path.starts_with("/api/chat/") || path.starts_with("/api/e2ee/") {
        &["/api/chat"]
    } else if path.starts_with("/api/inbox/") {
        &["/api/inbox", "/api/nav-counts"]
    } else if path.starts_with("/api/notes/") {
        &["/api/notes", "/api/overview", "/api/mobile/today"]
    } else {
        return forget_kept();
    };
    GEN.with(|g| g.set(g.get() + 1));
    let mine = |k: &String| only.iter().any(|p| k.starts_with(p));
    KEPT.with(|m| m.borrow_mut().retain(|k, _| !mine(k)));
    PREFETCHED.with(|m| m.borrow_mut().retain(|k, _| !mine(k)));
}

/// Forgets every kept and prefetched answer: called before anything that changes data, and on sign-out.
pub fn forget_kept() {
    GEN.with(|g| g.set(g.get() + 1));
    KEPT.with(|m| m.borrow_mut().clear());
    PREFETCHED.with(|m| m.borrow_mut().clear());
}

/// [`load`] for screens drawn from a resource (Settings): the kept answer on a visit, then a refetch only if the
/// fresh answer differs (taken from here, so it isn't loaded twice).
pub fn resource(path: &'static str) -> leptos::prelude::LocalResource<Result<Value, ApiErr>> {
    use leptos::prelude::*;
    let me = StoredValue::new(None::<LocalResource<Result<Value, ApiErr>>>);
    let r = LocalResource::new(move || async move {
        if let Some(v) = FRESH.with(|f| f.borrow_mut().remove(path)) { return Ok(v); }
        let visit = VISIT.with(|v| v.get());
        let first = DELIVERED.with(|d| d.borrow_mut().insert(key(path), visit) != Some(visit));
        if let Some(had) = first.then(|| kept(path)).flatten() {
            let shown = had.clone();
            leptos::task::spawn_local(async move {
                if let Ok(v) = get_value(path, true).await {
                    if v != shown {
                        FRESH.with(|f| f.borrow_mut().insert(path.to_string(), v));
                        if let Some(Some(r)) = me.try_get_value() { r.refetch(); }
                    }
                }
            });
            return Ok(had);
        }
        get_value(path, true).await
    });
    me.set_value(Some(r));
    r
}

/// Loads `path` for a screen: `on` gets the kept answer at once when there is one (before the screen first draws,
/// so no skeleton), then the fresh answer only if it differs. A failed refresh keeps what is shown, unless the server
/// refused (no access any more, gone).
///
/// Only on a visit (a link followed, back or forward): a screen reloading itself (a timer, a live update, after an
/// action) gets the fresh answer every time, as before.
pub fn load<T: DeserializeOwned + 'static>(path: &str, on: impl Fn(Result<T, ApiErr>) + 'static) {
    let path = path.to_string();
    let visit = VISIT.with(|v| v.get());
    let first = DELIVERED.with(|d| d.borrow_mut().insert(key(&path), visit) != Some(visit));
    let had = if first { kept(&path) } else { None };
    if let Some(v) = &had {
        if let Ok(t) = serde_json::from_value::<T>(v.clone()) { on(Ok(t)); }
    }
    leptos::task::spawn_local(async move {
        match get_value(&path, true).await {
            Ok(v) if had.as_ref() == Some(&v) => {}
            Ok(v) => on(serde_json::from_value(v).map_err(|e| ApiErr::msg(&format!("Unexpected answer from the server ({e})")))),
            Err(e) if had.is_some() && e.status == 0 && !e.signed_out() => {}
            Err(e) => on(Err(e)),
        }
    });
}

// ─── Prefetch ───────────────────────────────────────────────────────────────────────────────────────────────────
// Pointing at a menu item starts loading that screen's data, so it is usually there by the click. A prefetched
// answer is used once, only within a few seconds, and any change made in the app throws the unused ones away.

thread_local! {
    static PREFETCHED: std::cell::RefCell<std::collections::HashMap<String, (f64, Value)>> = Default::default();
    static IN_FLIGHT: std::cell::RefCell<std::collections::HashSet<String>> = Default::default();
}
const PREFETCH_FRESH_MS: f64 = 5_000.0;

/// The key an answer is kept under: loaders write an empty query as `?` or `&`, which asks the server the same.
fn key(path: &str) -> String { path.trim_end_matches(['?', '&']).to_string() }

fn take_prefetched(path: &str) -> Option<Value> {
    let (at, v) = PREFETCHED.with(|m| m.borrow_mut().remove(&key(path)))?;
    (js_sys::Date::now() - at < PREFETCH_FRESH_MS).then_some(v)
}

/// Drops prefetched answers: called before anything that changes data.
pub fn forget_prefetched() { forget_kept(); }

/// Starts loading `path` in the background (once at a time; skipped while a fresh copy is waiting).
pub fn prefetch(path: &str) {
    let fresh = PREFETCHED.with(|m| m.borrow().get(&key(path)).is_some_and(|(at, _)| js_sys::Date::now() - at < PREFETCH_FRESH_MS));
    if fresh || !IN_FLIGHT.with(|f| f.borrow_mut().insert(key(path))) { return; }
    let path = path.to_string();
    let gen = GEN.with(|g| g.get());
    leptos::task::spawn_local(async move {
        if let Ok(v) = fetch_shared(&path).await {
            if GEN.with(|g| g.get()) == gen { PREFETCHED.with(|m| m.borrow_mut().insert(key(&path), (js_sys::Date::now(), v))); }
        }
        IN_FLIGHT.with(|f| f.borrow_mut().remove(&key(&path)));
    });
}

/// The data each main screen loads first.
fn screen_paths(href: &str) -> &'static [&'static str] {
    match href {
        "/dashboard" => &["/api/overview"],
        "/projects" => &["/api/projects"],
        "/chat" => &["/api/chat"],
        "/notes" => &["/api/notes/sidebar", "/api/notes/home"],
        "/timesheet" => &["/api/times/tabs", "/api/times/track"],
        "/finance" => &["/api/finance"],
        "/contracts" => &["/api/contracts"],
        "/team" => &["/api/people"],
        _ => &[],
    }
}

/// The data a link's screen loads first, for links whose screen is known (`href` with its query).
fn link_paths(href: &str) -> Vec<String> {
    let (path, query) = href.split_once('?').unwrap_or((href, ""));
    let only_tab = query.split('&').filter(|p| !p.is_empty()).all(|p| p.starts_with("tab="));
    let tab = query.split('&').find_map(|p| p.strip_prefix("tab=")).unwrap_or("");
    // A board or a contract: its own page.
    let seg: Vec<&str> = path.trim_matches('/').split('/').collect();
    if query.is_empty() && seg.len() == 2 && seg[1].len() > 20 && seg[1].chars().all(|c| c.is_ascii_alphanumeric()) {
        match seg[0] {
            "boards" => return vec![format!("/api/boards/{}", seg[1])],
            "contracts" => return vec![format!("/api/contracts/{}", seg[1])],
            _ => {}
        }
    }
    let v: &[&str] = match (path, tab) {
        ("/finance", "invoices") => &["/api/finance?tab=invoices"],
        ("/timesheet", "track") => &["/api/times/tabs", "/api/times/track"],
        ("/timesheet", "calendar") => &["/api/times/tabs", "/api/times/calendar"],
        ("/timesheet", "sheet") => &["/api/times/tabs", "/api/times/sheet"],
        ("/timesheet", "timeoff") => &["/api/times/tabs", "/api/times/timeoff?month="],
        ("/timesheet", "approvals") => &["/api/times/tabs", "/api/times/approvals"],
        ("/timesheet", "planning") => &["/api/times/tabs", "/api/times/planning?team=&view="],
        ("/timesheet", "reports") => &["/api/times/tabs", "/api/times/reports"],
        ("/timesheet", "team") => &["/api/times/tabs", "/api/times/team"],
        ("/team/clients", "") => &["/api/clients"],
        ("/team/subcontractors", "") => &["/api/subcontractors"],
        ("/settings", "") => &["/api/settings/nav", "/api/settings/account"],
        ("/settings/notifications", "") => &["/api/settings/nav", "/api/settings/notifications"],
        ("/settings/modules", "") => &["/api/settings/nav", "/api/settings/modules"],
        ("/settings/integrations", "") => &["/api/settings/nav", "/api/settings/integrations"],
        ("/settings/api", "") => &["/api/settings/nav", "/api/settings/mcp"],
        ("/settings/roles", "") => &["/api/settings/nav", "/api/settings/roles"],
        ("/settings/approvals", "") => &["/api/settings/nav", "/api/settings/approvals"],
        ("/settings/time-tracking", "") => &["/api/settings/nav", "/api/settings/time-rules"],
        ("/settings/setup", "") => &["/api/settings/nav", "/api/settings/setup"],
        ("/settings/invoicing", "") => &["/api/settings/nav", "/api/settings/invoicing"],
        ("/settings/trading-names", "") => &["/api/settings/nav", "/api/settings/trading-names"],
        ("/settings/wise", "") => &["/api/settings/nav", "/api/settings/wise"],
        (p, "") => screen_paths(p),
        _ => &[],
    };
    if only_tab { v.iter().map(|s| s.to_string()).collect() } else { vec![] }
}

thread_local! { static NO_PREFETCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// The client portal loads other data than the staff screens: nothing is fetched ahead for it.
pub fn set_no_prefetch(on: bool) { NO_PREFETCH.with(|c| c.set(on)); }

/// A link is pointed at, touched or focused: start loading what its screen shows first, unless it is kept already.
fn prefetch_link(href: &str) {
    if NO_PREFETCH.with(|c| c.get()) { return; }
    for p in link_paths(href) { if kept(&p).is_none() { prefetch(&p); } }
}

/// Fetched when a menu item is pointed at or touched.
pub fn prefetch_screen(href: &str) {
    if NO_PREFETCH.with(|c| c.get()) { return; }
    for p in screen_paths(href) { prefetch(p); }
}

/// The screens one step inside a menu item (its tabs and sub-pages), loaded after the main screens.
fn inner_links(href: &str) -> &'static [&'static str] {
    match href {
        "/timesheet" => &["/timesheet?tab=calendar", "/timesheet?tab=sheet", "/timesheet?tab=timeoff", "/timesheet?tab=approvals",
            "/timesheet?tab=team", "/timesheet?tab=planning", "/timesheet?tab=reports"],
        "/finance" => &["/finance?tab=invoices"],
        "/team" => &["/team/clients", "/team/subcontractors"],
        _ => &[],
    }
}

/// Loads the main screens' data in the background a moment after the app opens, so even the first visit to each
/// shows at once (the screen still refreshes itself when opened). Then, one at a time, the tabs and sub-pages inside
/// them and the first Settings pages. A page this person may not open just answers with an error, which is not kept.
pub fn warm_screens(hrefs: Vec<&'static str>) {
    if hrefs.is_empty() { return; }
    let mut inner: Vec<String> = hrefs.iter().flat_map(|h| inner_links(h).iter().map(|s| s.to_string())).collect();
    inner.extend(["/settings", "/settings/notifications", "/settings/modules", "/settings/integrations", "/settings/api",
        "/settings/roles", "/settings/approvals", "/settings/time-tracking", "/settings/setup", "/settings/invoicing",
        "/settings/trading-names", "/settings/wise"].map(String::from));
    let projects = hrefs.contains(&"/projects");
    leptos::prelude::set_timeout(move || {
        leptos::task::spawn_local(async move {
            // The boards of the projects changed most recently.
            if projects {
                if let Some(Value::Array(list)) = kept("/api/projects") {
                    let mut list: Vec<&Value> = list.iter().collect();
                    list.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
                    for p in list.into_iter().take(6) {
                        if let Some(id) = p["id"].as_str() { inner.insert(0, format!("/boards/{id}")); }
                    }
                }
            }
            for h in inner {
                let h = h.as_str();
                for p in link_paths(h) {
                    if kept(&p).is_some() || !IN_FLIGHT.with(|f| f.borrow_mut().insert(p.clone())) { continue; }
                    let _ = load_value(&p, true).await;
                    IN_FLIGHT.with(|f| f.borrow_mut().remove(&p));
                }
            }
        });
    }, std::time::Duration::from_millis(4000));
    leptos::prelude::set_timeout(move || {
        for h in hrefs {
            for &p in screen_paths(h) {
                if kept(p).is_some() || !IN_FLIGHT.with(|f| f.borrow_mut().insert(p.to_string())) { continue; }
                leptos::task::spawn_local(async move {
                    let r = load_value(p, true).await;
                    IN_FLIGHT.with(|f| f.borrow_mut().remove(p));
                    // Chat opens one conversation: have that ready too.
                    if let (true, Ok(v)) = (p == "/api/chat", &r) {
                        if let Some(id) = v["id"].as_str().filter(|s| !s.is_empty()) { crate::chat::preload(id.to_string()); }
                    }
                });
            }
        }
    }, std::time::Duration::from_millis(1500));
}

pub async fn post<T: DeserializeOwned, B: Serialize>(path: &str, body: &B) -> Result<T, ApiErr> {
    forget_after(path);
    let req = Request::post(path).json(body).map_err(|e| ApiErr::msg(&e.to_string()))?;
    let r = req.send().await.map_err(|_| ApiErr::msg("Can't reach the server"))?;
    let out = read(r, !path.starts_with("/api/auth/login")).await;
    // A timer started or stopped anywhere (task drawer, Times, palette, board table): the header and phone bars re-read it.
    if out.is_ok() && path.contains("/timer/") { crate::mobile_shell::timer_changed(); }
    out
}

/// A file as the raw request body (not multipart), so the server can cap the size while reading it.
pub async fn post_file<T: DeserializeOwned>(path: &str, file: &web_sys::File, name_header: &str) -> Result<T, ApiErr> {
    forget_after(path);
    let req = Request::post(path)
        .header("Content-Type", "application/octet-stream")
        .header("x-file-name", name_header)
        .body(wasm_bindgen::JsValue::from(file.clone()))
        .map_err(|e| ApiErr::msg(&e.to_string()))?;
    let r = req.send().await.map_err(|_| ApiErr::msg("Upload failed. Check your connection and try again."))?;
    read(r, true).await
}
