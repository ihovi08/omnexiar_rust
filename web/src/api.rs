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
        let _ = loc.set_href("/api/auth/expired");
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
    if let Some(v) = take_prefetched(path) {
        return serde_json::from_value(v).map_err(|e| ApiErr::msg(&format!("Unexpected answer from the server ({e})")));
    }
    let r = Request::get(path).send().await.map_err(|_| ApiErr::msg("Can't reach the server"))?;
    read(r, true).await
}

// ─── Prefetch ───────────────────────────────────────────────────────────────────────────────────────────────────
// Pointing at a menu item starts loading that screen's data, so it is usually there by the click. A prefetched
// answer is used once, only within a few seconds, and any change made in the app throws the unused ones away.

thread_local! {
    static PREFETCHED: std::cell::RefCell<std::collections::HashMap<String, (f64, Value)>> = Default::default();
    static IN_FLIGHT: std::cell::RefCell<std::collections::HashSet<String>> = Default::default();
}
const PREFETCH_FRESH_MS: f64 = 5_000.0;

fn take_prefetched(path: &str) -> Option<Value> {
    let (at, v) = PREFETCHED.with(|m| m.borrow_mut().remove(path))?;
    (js_sys::Date::now() - at < PREFETCH_FRESH_MS).then_some(v)
}

/// Drops prefetched answers: called before anything that changes data.
pub fn forget_prefetched() { PREFETCHED.with(|m| m.borrow_mut().clear()); }

/// Starts loading `path` in the background (once at a time; skipped while a fresh copy is waiting).
pub fn prefetch(path: &str) {
    let fresh = PREFETCHED.with(|m| m.borrow().get(path).is_some_and(|(at, _)| js_sys::Date::now() - at < PREFETCH_FRESH_MS));
    if fresh || !IN_FLIGHT.with(|f| f.borrow_mut().insert(path.to_string())) { return; }
    let path = path.to_string();
    leptos::task::spawn_local(async move {
        if let Ok(r) = Request::get(&path).send().await {
            if (200..300).contains(&r.status()) {
                if let Ok(v) = r.json::<Value>().await { PREFETCHED.with(|m| m.borrow_mut().insert(path.clone(), (js_sys::Date::now(), v))); }
            }
        }
        IN_FLIGHT.with(|f| f.borrow_mut().remove(&path));
    });
}

/// The data each main screen loads first, fetched when its menu item is pointed at or touched.
pub fn prefetch_screen(href: &str) {
    let paths: &[&str] = match href {
        "/dashboard" => &["/api/overview"],
        "/projects" => &["/api/projects"],
        "/chat" => &["/api/chat"],
        "/notes" => &["/api/notes/sidebar", "/api/notes/home"],
        "/timesheet" => &["/api/times/tabs", "/api/times/track"],
        "/finance" => &["/api/finance"],
        "/contracts" => &["/api/contracts"],
        "/team" => &["/api/people"],
        _ => &[],
    };
    for p in paths { prefetch(p); }
}

pub async fn post<T: DeserializeOwned, B: Serialize>(path: &str, body: &B) -> Result<T, ApiErr> {
    forget_prefetched();
    let req = Request::post(path).json(body).map_err(|e| ApiErr::msg(&e.to_string()))?;
    let r = req.send().await.map_err(|_| ApiErr::msg("Can't reach the server"))?;
    let out = read(r, !path.starts_with("/api/auth/login")).await;
    // A timer started or stopped anywhere (task drawer, Times, palette, board table): the header and phone bars re-read it.
    if out.is_ok() && path.contains("/timer/") { crate::mobile_shell::timer_changed(); }
    out
}

/// A file as the raw request body (not multipart), so the server can cap the size while reading it.
pub async fn post_file<T: DeserializeOwned>(path: &str, file: &web_sys::File, name_header: &str) -> Result<T, ApiErr> {
    forget_prefetched();
    let req = Request::post(path)
        .header("Content-Type", "application/octet-stream")
        .header("x-file-name", name_header)
        .body(wasm_bindgen::JsValue::from(file.clone()))
        .map_err(|e| ApiErr::msg(&e.to_string()))?;
    let r = req.send().await.map_err(|_| ApiErr::msg("Upload failed. Check your connection and try again."))?;
    read(r, true).await
}
