//! The phone shell (below md), from src/components/mobile/MobileShell.tsx and Sheet.tsx: Figma Mobile Screens →
//! Shell/Top bar (avatar · title or greeting · search · bell), Shell/Tab bar (Overview · Projects · Chat · Times and
//! More), Shell/Timer mini bar, Sheet – Account, Sheet – More (the whole menu) and Sheet – Running timer.
//! Desktop never renders any of it (every piece is md:hidden); the desktop header and nav are hidden below md.
use crate::{api, nav_for, ui, Avatar, Me};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_location, use_navigate};
use serde_json::{json, Value};

// ─── Icons (lucide bodies, 24×24) ───────────────────────────────────────────────────────────────────────────────
const USER: &str = r#"<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>"#;
const LOG_OUT: &str = r#"<path d="m16 17 5-5-5-5"/><path d="M21 12H9"/><path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/>"#;
const CIRCLE_HELP: &str = r#"<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/>"#;
const ARROW_LEFT: &str = r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#;
/// Figma EllipsisFill (24px): three dots.
const ELLIPSIS_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/></svg>"#;
const CARET_RIGHT: &str = r#"<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" class="size-4 text-fg shrink-0"><path d="m11.35 8.35-5 5A.5.5 0 0 1 5.5 13V3a.5.5 0 0 1 .85-.35l5 5a.5.5 0 0 1 0 .7Z"/></svg>"#;
const X_CIRCLE_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-5"><path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm3.53 12.47a.75.75 0 1 1-1.06 1.06L12 13.06l-2.47 2.47a.75.75 0 0 1-1.06-1.06L10.94 12 8.47 9.53a.75.75 0 0 1 1.06-1.06L12 10.94l2.47-2.47a.75.75 0 0 1 1.06 1.06L13.06 12l2.47 2.47Z"/></svg>"#;
const TRIANGLE: &str = r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#;
const SQUARE_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-3.5"><rect x="3" y="3" width="18" height="18" rx="2"/></svg>"#;

/// Past 8 hours a timer counts as forgotten (RunningTimer LONG_RUNNING_SEC).
const LONG_RUNNING_SEC: i64 = 8 * 3600;

/// Figma Button M on phones: 48px pill, 15px semibold.
pub const SHEET_BTN: &str = "inline-flex w-full items-center justify-center gap-2 min-h-12 px-6 rounded-full text-[15px] leading-none font-semibold transition disabled:opacity-60 disabled:pointer-events-none";
pub fn sheet_btn(tone: &str) -> String {
    let t = match tone {
        "primary" => "bg-brand text-white active:bg-brand-600",
        "danger" => "bg-delayed text-ink active:bg-delayed/85",
        _ => "bg-surface-2 text-fg active:bg-hover",
    };
    format!("{SHEET_BTN} {t}")
}

/// usePhone(): below the md breakpoint (768px) — the phone shell.
pub fn is_phone() -> bool { window().inner_width().ok().and_then(|w| w.as_f64()).map(|w| w < 768.0).unwrap_or(false) }

/// is_phone() as a signal that follows window resizes.
pub(crate) fn use_phone() -> Signal<bool> {
    let s = RwSignal::new(is_phone());
    let h = window_event_listener(leptos::ev::resize, move |_| {
        let v = is_phone();
        if s.get_untracked() != v { s.set(v); }
    });
    on_cleanup(move || h.remove());
    s.into()
}

/// Tells the shell to re-read the running timer (after a page starts or stops one).
pub fn timer_changed() {
    if let Ok(e) = web_sys::Event::new("omx:timer") { let _ = window().dispatch_event(&e); }
}

fn role_label(role: &str, subk: bool) -> &'static str {
    match role {
        "MEMBER" if subk => "Contractor",
        "ADMIN" => "Owner",
        "MANAGER" => "Manager",
        "FINANCE" => "Finance",
        "CLIENT" => "Client",
        _ => "Member",
    }
}

fn now_s() -> f64 { js_sys::Date::now() / 1000.0 }

// ─── Sheets ─────────────────────────────────────────────────────────────────────────────────────────────────────

/// A bottom sheet (Figma Sheet/Header · Sheet/Row · Sheet/Action): dims the page, slides up, closes on backdrop
/// tap, Escape, the close button, Cancel or a swipe down on the grabber. Render it only while open.
#[component]
pub fn Sheet(
    on_close: Callback<()>,
    #[prop(optional, into)] title: Option<String>,
    #[prop(optional, into)] caption: Option<String>,
    #[prop(optional, into)] label: Option<String>,
    #[prop(optional)] cancel_label: Option<&'static str>,
    children: Children,
) -> impl IntoView {
    let panel = NodeRef::<leptos::html::Div>::new();
    Effect::new(move || if let Some(el) = panel.get() { let _ = el.focus(); });
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { e.stop_propagation(); on_close.run(()) });
    on_cleanup(move || esc.remove());
    let drag = RwSignal::new(0.0f64);
    let start = StoredValue::new(None::<f64>);
    let name = title.clone().or(label);
    view! {
        <div class="md:hidden fixed inset-0 z-[96] flex flex-col justify-end bg-black/60 animate-[fade-in_.25s_ease-out]"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { on_close.run(()) }>
            <div node_ref=panel role="dialog" aria-modal="true" aria-label=name tabindex="-1"
                style=move || { let d = drag.get(); if d > 0.0 { format!("transform:translateY({d}px)") } else { String::new() } }
                class="w-full max-h-[85dvh] flex flex-col rounded-t-[20px] bg-surface outline-none pb-[max(12px,env(safe-area-inset-bottom))] animate-[sheet-up_.32s_var(--ease-spring)]">
                <div class="h-5 shrink-0 grid place-items-center touch-none cursor-grab" aria-hidden="true"
                    on:pointerdown=move |e: web_sys::PointerEvent| start.set_value(Some(e.client_y() as f64))
                    on:pointermove=move |e: web_sys::PointerEvent| if let Some(y) = start.get_value() { drag.set((e.client_y() as f64 - y).max(0.0)) }
                    on:pointerup=move |_| { let d = drag.get_untracked(); start.set_value(None); drag.set(0.0); if d > 80.0 { on_close.run(()) } }
                    on:pointercancel=move |_| { start.set_value(None); drag.set(0.0); }>
                    <span class="h-1 w-9 rounded-sm bg-line-strong"></span>
                </div>
                {title.map(|t| view! {
                    <div class="flex items-center gap-2 pl-5 pr-2 min-h-[52px] shrink-0">
                        <div class="flex-1 min-w-0 flex flex-col">
                            <h2 class="text-xl leading-[1.3] font-semibold truncate">{t}</h2>
                            {caption.filter(|c| !c.is_empty()).map(|c| view! { <p class="text-[13px] leading-[1.5] text-muted truncate">{c}</p> })}
                        </div>
                        <button type="button" on:click=move |_| on_close.run(()) aria-label="Close" class="size-11 grid place-items-center rounded-full shrink-0 text-fg" inner_html=X_CIRCLE_FILL></button>
                    </div>
                })}
                <div class="flex-1 min-h-0 overflow-y-auto overscroll-contain">{children()}</div>
                {cancel_label.map(|l| view! {
                    <div class="px-5 pt-2 pb-2 shrink-0">
                        <button type="button" class=sheet_btn("secondary") on:click=move |_| on_close.run(())>{l}</button>
                    </div>
                })}
            </div>
        </div>
    }
}

/// Figma Sheet/Row: 48px row, 30px icon tile, 15px label; consecutive rows join into one card (.sheet-row in globals.css).
#[component]
pub fn SheetRow(
    #[prop(into)] label: String,
    /// Inner SVG markup for the 18px icon tile (an <svg> or <img>).
    #[prop(optional, into)] icon: Option<String>,
    #[prop(optional, into)] value: Option<String>,
    #[prop(optional)] chevron: bool,
    #[prop(optional)] destructive: bool,
    #[prop(optional, into)] href: Option<String>,
    #[prop(optional)] on_click: Option<Callback<()>>,
    #[prop(optional)] close: Option<Callback<()>>,
) -> impl IntoView {
    let color = if destructive { "text-delayed" } else { "text-fg" };
    let inner = move || view! {
        {icon.clone().map(|i| view! { <span class=format!("size-[30px] shrink-0 grid place-items-center rounded-lg bg-hover [&_svg]:size-[18px] [&_img]:size-[18px] {color}") inner_html=i></span> })}
        <span class="flex-1 min-w-0 flex flex-col py-3 text-left">
            <span class=format!("text-[15px] leading-[1.5] {color}")>{label.clone()}</span>
        </span>
        {value.clone().map(|v| view! { <span class="text-[13px] leading-[1.5] text-muted text-right max-w-[45%] truncate">{v}</span> })}
        {chevron.then(|| view! { <span class="contents" inner_html=CARET_RIGHT></span> })}
    };
    let cls = "sheet-row relative min-h-12 flex items-center gap-3 px-4 active:bg-hover transition-colors";
    match href {
        Some(h) => view! { <a href=h class=cls on:click=move |_| if let Some(c) = close { c.run(()) }>{inner()}</a> }.into_any(),
        None => view! {
            <button type="button" class=cls on:click=move |_| { if let Some(f) = on_click { f.run(()) } if let Some(c) = close { c.run(()) } }>{inner()}</button>
        }.into_any(),
    }
}

/// Figma Sheet/Confirm: the phone form of the confirm / prompt dialogs (ui::Confirm, ui::Prompt).
#[component]
pub fn ConfirmSheet(
    #[prop(into)] title: String,
    #[prop(optional, into)] body: String,
    confirm_label: &'static str,
    #[prop(optional)] cancel_label: Option<&'static str>,
    #[prop(optional)] danger: bool,
    /// A text field (prompt): (label/placeholder, initial value, required).
    #[prop(optional)] field: Option<(String, String, bool)>,
    on_confirm: Callback<String>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let has_field = field.is_some();
    let (placeholder, initial, required) = field.unwrap_or_default();
    let v = RwSignal::new(initial);
    let invalid = move || has_field && required && v.with(|s| s.trim().is_empty());
    let box_cls = "w-full bg-surface-2 border border-hover text-base leading-[1.5] text-fg placeholder:text-faint outline-none focus:border-focus rounded-full h-12 px-4";
    view! {
        <Sheet on_close=on_cancel label=title.clone()>
            <form class="flex flex-col gap-3 px-5 pt-1 pb-4"
                on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); if !invalid() { on_confirm.run(v.get_untracked().trim().to_string()) } }>
                <h2 class="text-xl leading-[1.3] font-semibold">{title.clone()}</h2>
                {(!body.is_empty()).then(|| view! { <div class="text-[15px] leading-[1.5] text-muted">{body.clone()}</div> })}
                {has_field.then(|| view! {
                    <label class="flex flex-col gap-2">
                        <span class="text-[13px] leading-[1.3] font-medium">{placeholder.clone()}</span>
                        <input autofocus class=box_cls placeholder=placeholder.clone() prop:value=v on:input=move |e| v.set(event_target_value(&e)) />
                    </label>
                })}
                <div class="flex flex-col gap-3 pt-1">
                    <button type="submit" autofocus=!has_field disabled=invalid class=sheet_btn(if danger { "danger" } else { "primary" })>{confirm_label}</button>
                    <button type="button" class=sheet_btn("secondary") on:click=move |_| on_cancel.run(())>{cancel_label.unwrap_or("Cancel")}</button>
                </div>
            </form>
        </Sheet>
    }
}

// ─── Shell data ─────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct ShellData(RwSignal<Value>);

/// Loads the phone bars' data once for the shell (both bars share it).
pub fn provide_shell_data() {
    shell_data();
    provide_context(PageBar(RwSignal::new(None), StoredValue::new(0)));
}

/// MobilePageBar (MobileShell.tsx) for pushed screens: the top bar switches to back arrow · title · caption · action,
/// and the tab bar and timer mini bar can be hidden (editors, reviews).
#[derive(Clone)]
pub struct PushedBar {
    pub title: String,
    pub caption: Option<String>,
    pub back: String,
    /// (aria label, icon markup, on click) for one 44px icon button on the right.
    pub action: Option<(String, String, Callback<()>)>,
    pub hide_tab_bar: bool,
}
#[derive(Clone, Copy)]
struct PageBar(RwSignal<Option<(u32, PushedBar)>>, StoredValue<u32>);

/// Shows `bar` as the phone top bar while the calling component is mounted (the last one mounted wins).
pub fn use_pushed_bar(bar: PushedBar) {
    let Some(pb) = use_context::<PageBar>() else { return };
    let id = pb.1.get_value() + 1;
    pb.1.set_value(id);
    pb.0.set(Some((id, bar)));
    on_cleanup(move || { if pb.0.with_untracked(|b| b.as_ref().map(|b| b.0) == Some(id)) { pb.0.try_set(None); } });
}
fn pushed() -> Option<PushedBar> { use_context::<PageBar>().and_then(|p| p.0.get().map(|b| b.1)) }

fn shell_data() -> ShellData {
    if let Some(d) = use_context::<ShellData>() { return d; }
    let d = ShellData(RwSignal::new(Value::Null));
    provide_context(d);
    let load = move || api::load::<Value>("/api/mobile/shell", move |r| if let Ok(v) = r { d.0.try_set(v); });
    load();
    let location = use_location();
    // Re-read on every navigation (a page may have started or stopped a timer), every 30 seconds, and on demand.
    Effect::new(move |prev: Option<String>| { let p = location.pathname.get(); if prev.is_some_and(|x| x != p) { load(); } p });
    if let Ok(h) = set_interval_with_handle(load, std::time::Duration::from_secs(30)) { on_cleanup(move || h.clear()); }
    let ev = window_event_listener(leptos::ev::Custom::<web_sys::Event>::new("omx:timer"), move |_| load());
    on_cleanup(move || ev.remove());
    // Timers started elsewhere (another tab, the phone, the API): re-read when the window comes back.
    let focus = window_event_listener(leptos::ev::focus, move |_| load());
    on_cleanup(move || focus.remove());
    d
}

/// The shell data (running timer, last task, approvals, unread…) the header timer and the phone bars share.
pub fn shared_shell() -> RwSignal<Value> { shell_data().0 }

fn me_signal() -> RwSignal<Option<Me>> { use_context::<RwSignal<Option<Me>>>().expect("the shell provides Me") }

/// Default phone titles by route (the Overview root shows the greeting instead).
const TITLES: [(&str, &str); 18] = [
    ("/dashboard/reports", "Reports"), ("/boards", "Projects"), ("/projects", "Projects"), ("/timesheet", "Times"), ("/times", "Times"),
    ("/expenses", "Times"), ("/chat", "Chat"), ("/contracts", "Contracts"), ("/finance", "Finance"), ("/notes", "Notes"),
    ("/team", "People"), ("/settings", "Settings"), ("/help", "Help & docs"), ("/shared", "Shared"), ("/account", "Account"), ("/invoices", "Invoices"), ("/my-invoices", "Invoices"),
    ("/dashboard", "Overview"),
];
fn under(path: &str, base: &str) -> bool { path == base || path.starts_with(&format!("{base}/")) }
fn title_for(path: &str, client: bool) -> &'static str {
    if client && under(path, "/boards") { return "Boards"; }
    TITLES.iter().find(|(p, _)| under(path, p)).map(|x| x.1).unwrap_or("Omnexiar")
}
fn greeting(h: u32) -> &'static str { if h < 12 { "Good morning" } else if h < 18 { "Good afternoon" } else { "Good evening" } }
/// "Sun, 20 Dec" (en-GB weekday short, day, month short).
fn today_line() -> String {
    let d = js_sys::Date::new_0();
    let opts = js_sys::Object::new();
    for (k, v) in [("weekday", "short"), ("day", "numeric"), ("month", "short")] { let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into()); }
    let s: String = d.to_locale_date_string("en-GB", &opts).into();
    match s.split_once(' ') { Some((w, rest)) => format!("{}, {rest}", w.trim_end_matches(',')), None => s }
}

/// Figma Icon button: 44px hit area, 36px circle, 20px icon.
fn icon_button(label: String, icon: String, dot: bool, on_click: impl Fn() + 'static) -> impl IntoView {
    view! {
        <button type="button" aria-label=label class="group relative size-11 shrink-0 grid place-items-center text-fg" on:click=move |_| on_click()>
            <span class="size-9 grid place-items-center rounded-full group-active:bg-surface-2 [&_svg]:size-5 [&_img]:size-5" inner_html=icon></span>
            {dot.then(|| view! { <span class="absolute top-2 right-2 size-2 rounded-full bg-brand ring-[1.5px] ring-surface" aria-hidden="true"></span> })}
        </button>
    }
}

fn fire(name: &str) { if let Ok(e) = web_sys::Event::new(name) { let _ = window().dispatch_event(&e); } }

// ─── Top bar ────────────────────────────────────────────────────────────────────────────────────────────────────

#[component]
pub fn MobileTopBar() -> impl IntoView {
    let me = me_signal();
    let data = shell_data();
    let location = use_location();
    let account = RwSignal::new(false);
    Effect::new(move || { location.pathname.track(); account.set(false); });
    let client = move || me.with(|m| m.as_ref().map(|m| m.role == "CLIENT").unwrap_or(false));
    let unread = move || data.0.with(|d| d["unread"].as_i64().unwrap_or(0));
    // Only in the DOM on phones: its <h1> must not sit next to the desktop page title (one h1 per page).
    let phone = use_phone();
    view! {
        <Show when=move || phone.get()>
        <header class="md:hidden shrink-0 bg-surface border-b border-line pt-[env(safe-area-inset-top)]">
            {move || {
                if let Some(b) = pushed() { return pushed_row(b).into_any(); }
                let path = location.pathname.get();
                let home = path == "/dashboard";
                let name = me.with(|m| m.as_ref().map(|m| m.name.clone()).unwrap_or_default());
                view! {
                    <div class=if home { "flex items-center gap-2 px-1 h-16" } else { "flex items-center gap-2 px-1 h-14" }>
                        <button type="button" aria-label="Account" aria-expanded=move || account.get().to_string()
                            class="size-11 shrink-0 grid place-items-center rounded-full" on:click=move |_| account.set(true)>
                            {(!name.is_empty()).then(|| view! { <Avatar name=name.clone() size=32 /> })}
                        </button>
                        {if home {
                            let first = crate::first_name(&name);
                            view! {
                                <div class="flex-1 min-w-0 flex flex-col">
                                    <p class="text-[13px] leading-[1.5] text-muted">{today_line()}</p>
                                    <h1 class="text-xl leading-[1.3] font-semibold truncate">{format!("{}, {first}", greeting(js_sys::Date::new_0().get_hours()))}</h1>
                                </div>
                            }.into_any()
                        } else {
                            view! { <h1 class="flex-1 min-w-0 text-[17px] leading-[1.4] font-semibold truncate">{title_for(&path, client())}</h1> }.into_any()
                        }}
                        {(!client()).then(|| view! { <crate::api_ask::AskPhoneButton /> })}
                        {(!client()).then(|| icon_button("Search".into(), r#"<img src="/brand/icons/search-fill.svg" alt="" aria-hidden="true" width="20" height="20" />"#.into(), false, || fire("fd:open-palette")))}
                        {move || {
                            let n = unread();
                            icon_button(if n > 0 { format!("Notifications, {n} unread") } else { "Notifications".into() },
                                r#"<img src="/brand/icons/bell-fill.svg" alt="" aria-hidden="true" width="20" height="20" />"#.into(), n > 0, || fire("fd:toggle-inbox"))
                        }}
                    </div>
                }.into_any()
            }}
            <Show when=move || account.get()>
                <AccountSheet on_close=Callback::new(move |_| account.set(false)) />
            </Show>
        </header>
        </Show>
    }
}

/// A pushed screen's top bar (back arrow · title · caption): for pages that open on top of a list.
#[allow(dead_code)]
pub fn pushed_bar(title: String, caption: Option<String>, back: String) -> impl IntoView {
    view! {
        <header class="md:hidden shrink-0 bg-surface border-b border-line pt-[env(safe-area-inset-top)]">
            {pushed_row(PushedBar { title, caption, back, action: None, hide_tab_bar: false })}
        </header>
    }
}

/// Shell/Top bar, Pushed: back arrow · title and caption · one action.
fn pushed_row(b: PushedBar) -> impl IntoView {
    view! {
        <div class="h-14 flex items-center gap-2 px-1">
            <a href=b.back aria-label="Back" class="group relative size-11 shrink-0 grid place-items-center text-fg">
                <span class="size-9 grid place-items-center rounded-full group-active:bg-surface-2" inner_html=ui::lucide(ARROW_LEFT, "size-5")></span>
            </a>
            <div class="flex-1 min-w-0 flex flex-col">
                <h1 class="text-[17px] leading-[1.4] font-semibold truncate">{b.title}</h1>
                {b.caption.map(|c| view! { <p class="text-[13px] leading-[1.5] text-muted truncate">{c}</p> })}
            </div>
            {b.action.map(|(label, icon, f)| icon_button(label, icon, false, move || f.run(())))}
        </div>
    }
}

/// Figma Sheet – Account: profile, security, notification settings, sign out.
#[component]
fn AccountSheet(on_close: Callback<()>) -> impl IntoView {
    let me = me_signal().get_untracked();
    let (name, caption, client) = match &me {
        Some(m) if m.role == "CLIENT" => (m.name.clone(), m.org_name.clone().or(m.title.clone()).unwrap_or_default(), true),
        Some(m) => (m.name.clone(), [m.title.clone().unwrap_or_default(), role_label(&m.role, m.subcontractor).to_string()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "), false),
        None => (String::new(), String::new(), false),
    };
    let navigate = StoredValue::new_local(use_navigate());
    let out = Callback::new(move |_| {
        let navigate = navigate.get_value();
        spawn_local(async move {
            let _ = api::post::<Value, _>("/api/auth/logout", &json!({})).await;
            crate::chat::forget();
            api::forget_kept();
            navigate("/login", Default::default());
        });
    });
    let bell = r#"<img src="/brand/icons/bell-fill.svg" alt="" aria-hidden="true" />"#;
    let shield = r#"<img src="/brand/icons/shield-check-fill.svg" alt="" aria-hidden="true" />"#;
    view! {
        <Sheet on_close=on_close title=name caption=caption cancel_label="Cancel">
            {if client {
                view! { <SheetRow icon=ui::lucide(USER, "") label="Account" href="/account" close=on_close /> }.into_any()
            } else {
                view! {
                    <SheetRow icon=ui::lucide(USER, "") label="Profile" href="/settings?view=account" close=on_close />
                    <SheetRow icon=shield label="Account & security" href="/settings?view=account#sign-in" close=on_close />
                    <SheetRow icon=bell label="Notification settings" href="/settings/notifications" close=on_close />
                }.into_any()
            }}
            <SheetRow icon=ui::lucide(LOG_OUT, "") label="Sign out" destructive=true on_click=out />
        </Sheet>
    }
}

// ─── Tab bar, timer mini bar, More ──────────────────────────────────────────────────────────────────────────────

#[component]
pub fn MobileBottomBar() -> impl IntoView {
    let me = me_signal();
    let data = shell_data();
    let location = use_location();
    let more = RwSignal::new(false);
    Effect::new(move || { location.pathname.track(); more.set(false); });
    let client = move || me.with(|m| m.as_ref().map(|m| m.role == "CLIENT").unwrap_or(false));
    let running = move || data.0.with(|d| (!d["running"].is_null()).then(|| d["running"].clone()));
    let items = move || nav_for(me.get().as_ref());
    // Bottom padding for <main> and the toast stack: tab bar (56) + mini bar (52) + home indicator.
    let hide = move || pushed().is_some_and(|b| b.hide_tab_bar);
    let chrome = move || {
        if hide() { return ":root{--mobile-chrome:0px}".to_string(); }
        let h = 56 + if !client() && running().is_some() { 52 } else { 0 };
        format!(":root{{--mobile-chrome:calc({h}px + env(safe-area-inset-bottom))}}")
    };
    view! {
        <style>{chrome}</style>
        <Show when=move || !more.get() && !hide()>
            <div class="md:hidden fixed bottom-0 inset-x-0 z-40">
                {move || (!client()).then(|| running()).flatten().map(|r| view! { <TimerMiniBar running=r /> })}
                <nav aria-label="Primary" class="bg-surface border-t border-line px-2 pb-[env(safe-area-inset-bottom)]">
                    <ul class="h-14 flex">
                        {move || {
                            let path = location.pathname.get();
                            let all = items();
                            let bar = ["/dashboard", "/projects", "/boards", "/chat", if client() { "/invoices" } else { "/timesheet" }];
                            let main: Vec<_> = all.iter().filter(|(_, h, _)| bar.contains(h)).cloned().collect();
                            let active = |h: &str| if h == "/dashboard" { path == "/dashboard" } else {
                                path.starts_with(h) || (h == "/projects" && path.starts_with("/boards")) || (h == "/timesheet" && path.starts_with("/expenses"))
                            };
                            let any = main.iter().any(|(_, h, _)| active(h));
                            let (chat, approvals, to_sign) = data.0.with(|d| (d["counts"]["/chat"].as_i64().unwrap_or(0), d["approvals"].as_i64().unwrap_or(0), d["counts"]["/contracts"].as_i64().unwrap_or(0)));
                            let tab = |label: String, icon: String, on: bool, badge: i64, dot: bool| {
                                let body = view! {
                                    <span aria-hidden="true" class=if on { "h-[3px] w-7 rounded-b-sm bg-brand" } else { "h-[3px] w-7 rounded-b-sm bg-transparent" }></span>
                                    <span class="relative w-8 h-6 grid place-items-center">
                                        <span class="size-6 grid place-items-center [&_svg]:w-6 [&_svg]:h-6" inner_html=icon></span>
                                        {(badge > 0).then(|| view! {
                                            <span aria-hidden="true" class="absolute -top-1.5 left-6 min-w-[18px] h-[18px] px-[5px] rounded-full bg-brand text-white text-[11px] leading-[18px] font-semibold text-center tabular-nums ring-2 ring-surface">
                                                {if badge > 99 { "99+".to_string() } else { badge.to_string() }}
                                            </span>
                                        })}
                                        {dot.then(|| view! { <span aria-hidden="true" class="absolute top-0 right-0.5 size-2 rounded-full bg-brand ring-2 ring-surface"></span> })}
                                    </span>
                                    <span>{label.clone()}</span>
                                };
                                let cls = if on { "w-full h-14 flex flex-col items-center justify-start gap-[5px] pb-1.5 text-xs leading-4 text-brand-text font-semibold" }
                                    else { "w-full h-14 flex flex-col items-center justify-start gap-[5px] pb-1.5 text-xs leading-4 text-muted font-medium" };
                                let aria = if badge > 0 { Some(format!("{label}, {badge} new")) } else if dot { Some(format!("{label}, needs attention")) } else { None };
                                (body, cls, aria)
                            };
                            let mut out = main.iter().map(|&(label, href, icon)| {
                                let badge = match href { "/chat" => chat, "/timesheet" => approvals, _ => 0 };
                                let (body, cls, aria) = tab(label.to_string(), icon.to_string(), active(href), badge, false);
                                view! {
                                    <li class="flex-1 min-w-0">
                                        <a href=href aria-current=active(href).then_some("page") aria-label=aria class=cls
                                            on:touchstart=move |_| api::prefetch_screen(href) on:mouseenter=move |_| api::prefetch_screen(href)>{body}</a>
                                    </li>
                                }.into_any()
                            }).collect::<Vec<_>>();
                            let (body, cls, aria) = tab("More".into(), ELLIPSIS_FILL.into(), !any, 0, to_sign > 0);
                            out.push(view! {
                                <li class="flex-1 min-w-0">
                                    <button type="button" aria-haspopup="dialog" aria-expanded=move || more.get().to_string() aria-current=(!any).then_some("page")
                                        aria-label=aria.unwrap_or_else(|| "More".into()) class=cls on:click=move |_| more.set(true)>{body}</button>
                                </li>
                            }.into_any());
                            out
                        }}
                    </ul>
                </nav>
            </div>
        </Show>
        <Show when=move || more.get()>
            <MoreSheet on_close=Callback::new(move |_| more.set(false)) to_sign=data.0.with_untracked(|d| d["counts"]["/contracts"].as_i64().unwrap_or(0)) />
        </Show>
    }
}

/// Figma Sheet – More: profile → the whole menu in its order → Settings and Help (staff only).
#[component]
fn MoreSheet(on_close: Callback<()>, to_sign: i64) -> impl IntoView {
    let me = me_signal().get_untracked();
    let client = me.as_ref().map(|m| m.role == "CLIENT").unwrap_or(false);
    let items = nav_for(me.as_ref());
    let (name, caption) = me.as_ref().map(|m| (m.name.clone(), [m.title.clone().unwrap_or_default(), role_label(&m.role, m.subcontractor).to_string()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "))).unwrap_or_default();
    let tile = |svg: &str| format!(r#"<span class="text-fg [&_svg]:w-[18px] [&_svg]:h-[18px] grid place-items-center">{svg}</span>"#);
    view! {
        <Sheet on_close=on_close title="More">
            <div class="px-4 pt-1 pb-2">
                <a href=if client { "/account" } else { "/settings?view=account" } on:click=move |_| on_close.run(())
                    class="min-h-[69px] flex items-center gap-3 px-4 rounded-xl bg-surface-2 active:bg-hover transition-colors">
                    {(!name.is_empty()).then(|| view! { <Avatar name=name.clone() size=32 /> })}
                    <span class="flex-1 min-w-0 flex flex-col">
                        <span class="text-[15px] leading-[1.5] font-semibold truncate">{name.clone()}</span>
                        <span class="text-[13px] leading-[1.5] text-muted truncate">{caption}</span>
                    </span>
                    <span class="contents" inner_html=CARET_RIGHT></span>
                </a>
            </div>
            {items.into_iter().map(|(label, href, icon)| {
                let value = (href == "/contracts" && to_sign > 0).then(|| format!("{to_sign} to sign"));
                match value {
                    Some(v) => view! { <SheetRow href=href icon=tile(icon) label=label value=v chevron=true close=on_close /> }.into_any(),
                    None => view! { <SheetRow href=href icon=tile(icon) label=label chevron=true close=on_close /> }.into_any(),
                }
            }).collect_view()}
            {(!client).then(|| view! {
                <div aria-hidden="true" class="h-1"></div>
                <SheetRow href="/settings" icon=r#"<img src="/brand/icons/settings-fill.svg" alt="" aria-hidden="true" />"# label="Settings" chevron=true close=on_close />
                <SheetRow href="/help" icon=ui::lucide(CIRCLE_HELP, "") label="Help & docs" chevron=true close=on_close />
            })}
        </Sheet>
    }
}

/// Stops the running timer; past 8 hours it first asks when work actually stopped (useStopTimer).
pub(crate) fn stop_timer(at: Option<String>, elapsed: i64, toasts: ui::Toasts) {
    spawn_local(async move {
        let body = match at { Some(a) => json!({ "stoppedAt": a }), None => json!({}) };
        match api::post::<Value, _>("/api/timer/stop", &body).await {
            Ok(v) if v["saved"] == false => toasts.info("Timer under a minute was not saved"),
            Ok(_) => toasts.success(format!("Stopped · {} logged", ui::fmt_duration(elapsed, false))),
            Err(e) if e.signed_out() => {}
            Err(e) => toasts.error(e.error),
        }
        timer_changed();
    });
}

/// "HH:MM" today → ISO time, for the forgotten-timer question.
pub(crate) fn today_at(v: &str) -> Option<String> {
    let (h, m) = v.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if h > 23 || m > 59 || m.to_string().len() > 2 { return None; }
    let d = js_sys::Date::new_0();
    d.set_hours(h); d.set_minutes(m); d.set_seconds(0); d.set_milliseconds(0);
    Some(d.to_iso_string().into())
}

/// Figma Shell/Timer mini bar: task, elapsed, stop. Tapping the bar opens the running-timer sheet.
#[component]
fn TimerMiniBar(running: Value) -> impl IntoView {
    let toasts = ui::toasts();
    let started = ui::ms(running["startedAt"].as_str().unwrap_or_default()) / 1000.0;
    let now = RwSignal::new(now_s());
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(now_s()); }, std::time::Duration::from_secs(1)) { on_cleanup(move || h.clear()); }
    let elapsed = move || (now.get() - started).max(0.0) as i64;
    let long = move || elapsed() > LONG_RUNNING_SEC;
    let title = running["task"]["title"].as_str().unwrap_or("Untitled").to_string();
    let open = RwSignal::new(false);
    let ask = RwSignal::new(false);
    let stop = Callback::new(move |_| { open.set(false); if long() { ask.set(true) } else { stop_timer(None, elapsed(), toasts) } });
    let task = running["task"].clone();
    let started_iso = running["startedAt"].as_str().unwrap_or_default().to_string();
    let title2 = title.clone();
    view! {
        <div class="h-[52px] flex items-center gap-3 pl-4 pr-1 bg-brand-subtle border-t border-selected">
            <button type="button" on:click=move |_| open.set(true) aria-label=format!("Running timer: {title}. Show timer") class="flex-1 min-w-0 h-11 flex items-center gap-3 text-left">
                {move || if long() { view! { <span class="text-warning shrink-0" inner_html=ui::lucide(TRIANGLE, "size-4")></span> }.into_any() } else { view! { <span class="size-2 rounded-full bg-delivered shrink-0" aria-hidden="true"></span> }.into_any() }}
                <span class="flex-1 min-w-0 truncate text-[15px] leading-[1.5] font-semibold">{title.clone()}</span>
                <span class=move || if long() { "text-[15px] leading-[1.5] font-semibold tabular-nums text-warning" } else { "text-[15px] leading-[1.5] font-semibold tabular-nums text-brand-text" }>
                    {move || ui::fmt_duration(elapsed(), true)}
                </span>
            </button>
            <button type="button" aria-label="Stop timer" class="size-11 shrink-0 grid place-items-center" on:click=move |_| stop.run(())>
                <span class="size-9 rounded-full bg-brand text-white grid place-items-center" inner_html=SQUARE_FILL></span>
            </button>
        </div>
        <Show when=move || open.get()>
            {
                let (task, started_iso, title2) = (task.clone(), started_iso.clone(), title2.clone());
                view! { <RunningTimerSheet on_close=Callback::new(move |_| open.set(false)) task=task title=title2 started=started_iso elapsed=Signal::derive(elapsed) stop=stop /> }
            }
        </Show>
        <Show when=move || ask.get()>
            {
                let hhmm = { let d = js_sys::Date::new_0(); format!("{:02}:{:02}", d.get_hours(), d.get_minutes()) };
                view! {
                    <ConfirmSheet title="Did you forget to stop the timer?"
                        body=format!("It has been running for {}. When did you actually stop working? (24-hour time today, or leave as now)", ui::fmt_duration(elapsed(), false))
                        confirm_label="Stop timer" field=("HH:MM".to_string(), hhmm, true)
                        on_confirm=Callback::new(move |v: String| { ask.set(false); stop_timer(today_at(&v), elapsed(), toasts) })
                        on_cancel=Callback::new(move |_| ask.set(false)) />
                }
            }
        </Show>
    }
}

/// Figma "Sheet – Running timer (from timer chip)".
#[component]
fn RunningTimerSheet(on_close: Callback<()>, task: Value, title: String, started: String, elapsed: Signal<i64>, stop: Callback<()>) -> impl IntoView {
    let long = move || elapsed.get() > LONG_RUNNING_SEC;
    let board = task["board"].as_str().unwrap_or_default().to_string();
    let start = ui::date(&started);
    let today = js_sys::Date::new_0();
    let mut line = format!("Started {}", ui::hh_mm(&started));
    if start.to_date_string() != today.to_date_string() { line.push_str(&format!(" · {}", ui::day_label(&started))); }
    let open_href = (!task.is_null()).then(|| format!("/boards/{}?task={}", task["boardId"].as_str().unwrap_or_default(), task["id"].as_str().unwrap_or_default()));
    view! {
        <Sheet on_close=on_close title=title caption=board>
            <div class="px-5 pt-2 pb-2 flex flex-col gap-3">
                <p class="flex items-center gap-2">
                    {move || if long() { view! { <span class="text-warning" inner_html=ui::lucide(TRIANGLE, "size-5")></span> }.into_any() } else { view! { <span class="size-2 rounded-full bg-delivered" aria-hidden="true"></span> }.into_any() }}
                    <span class=move || if long() { "text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums text-warning" } else { "text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums text-brand-text" }>
                        {move || ui::fmt_duration(elapsed.get(), true)}
                    </span>
                </p>
                <p class="text-[13px] leading-[1.5] text-muted">{line}</p>
                <div class="flex flex-col gap-3 pt-2">
                    <button type="button" class=sheet_btn("primary") on:click=move |_| stop.run(())>
                        <span inner_html=SQUARE_FILL></span>"Stop timer"
                    </button>
                    {open_href.map(|h| view! { <a href=h class=sheet_btn("secondary") on:click=move |_| on_close.run(())>"Open task"</a> })}
                </div>
            </div>
        </Sheet>
    }
}
