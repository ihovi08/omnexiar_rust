//! Settings (src/app/(app)/settings/layout.tsx, page.tsx, notifications/page.tsx; components/settings/SettingsNav.tsx,
//! ui.tsx, unsaved.tsx, AccountCards.tsx, SecurityForms.tsx, SecurityRow.tsx, NotificationsClient.tsx).
//! Figma 08 · Settings: a 248px sidebar and one 800px column. The workspace pages are in settings_ws.rs and
//! settings_money.rs. Two-factor setup is two_factor_row() (TwoFactorPanel.tsx).
use crate::settings_icons::{self as si, icon};
use crate::ui::{self, lucide, Confirm, Svg};
use crate::{api, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::{Outlet, A};
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use serde_json::{json, Value};
use wasm_bindgen::{closure::Closure, JsCast};

pub(crate) fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
pub(crate) fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }
pub(crate) fn arr(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }

// ───────────── Layout & sidebar ─────────────

/// The sidebar's data (owner?, setup progress, who the owner is). Pages refetch it after changes that move the
/// Setup guide count.
#[derive(Clone, Copy)]
pub(crate) struct NavData(pub LocalResource<Result<Value, api::ApiErr>>);
pub(crate) fn refresh_nav() { if let Some(n) = use_context::<NavData>() { n.0.refetch(); } }

struct Item { href: &'static str, label: &'static str, icon: (&'static str, &'static str), keywords: &'static str }
const YOU: [Item; 2] = [
    Item { href: "/settings", label: "Account & security", icon: si::USERS_FILL, keywords: "profile photo name designation password 2fa two-factor recovery sessions sign out clocks timezone company calendar feed ics subscribe" },
    Item { href: "/settings/notifications", label: "Notifications", icon: si::BELL_FILL, keywords: "email quiet hours digest pause mentions alerts" },
];
const WORKSPACE: [Item; 10] = [
    Item { href: "/settings/modules", label: "Modules & integrations", icon: si::LAYOUT_GRID_FILL, keywords: "modules boards chat contracts notes invoicing integrations slack webhook calendar feed ics google outlook wise sso okta entra ai assistant ask" },
    Item { href: "/settings/integrations", label: "Integrations & API keys", icon: si::LOCK_FILL16, keywords: "api key keys secret token anthropic claude ai assistant smtp email mail wise vapid push apns sso oidc okta entra integrations mcp" },
    Item { href: "/settings/api", label: "API & MCP", icon: si::LINK2_FILL, keywords: "api mcp model context protocol token tokens claude desktop claude code ai agent access scopes" },
    Item { href: "/settings/roles", label: "Roles & permissions", icon: si::SHIELD_CHECK_FILL, keywords: "roles owner admin manager member access sso groups" },
    Item { href: "/settings/approvals", label: "Approval rules", icon: si::SQUARE_CHECK_FILL, keywords: "approve timesheets approvals manager overtime leave" },
    Item { href: "/settings/time-tracking", label: "Time tracking", icon: si::SQUARE_CHECK_FILL, keywords: "time tracking idle billable description lock goal rules times" },
    Item { href: "/settings/invoicing", label: "Invoicing & VAT", icon: si::FILE_CHECK_FILL, keywords: "invoice vat tax numbering contract branding logo letterhead" },
    Item { href: "/settings/trading-names", label: "Trading names", icon: si::ENVELOPE_FILL, keywords: "trading names brand logo fintech den rombi pixel email sender domain spf dkim dmarc legal footer" },
    Item { href: "/settings/wise", label: "Wise payments", icon: si::LINK2_FILL, keywords: "wise payments bank" },
    Item { href: "/settings/audit", label: "Audit log", icon: si::LOCK_FILL16, keywords: "audit log security sign-in events export" },
];
const SETUP: Item = Item { href: "/settings/setup", label: "Setup guide", icon: si::CHECK_FILL, keywords: "setup onboarding guide steps import trello asana" };

/// Phones get the same fields at 48px with 15px text (layout.tsx phoneFields).
const PHONE_FIELDS: &str = "max-md:[&_.input]:h-12 max-md:[&_.input]:text-[15px] max-md:[&_select.input]:pr-10 max-md:[&_.textarea]:text-[15px] max-md:[&_.label]:text-[13px]";

#[component]
pub fn Layout() -> impl IntoView {
    TOASTS.with(|c| c.set(Some(ui::toasts())));
    let nav = NavData(api::resource("/api/settings/nav"));
    provide_context(nav);
    // Phones have no room for the sidebar: /settings is a list of the pages, and each page has a way back to it.
    let phone = crate::mobile_shell::use_phone();
    let path = use_location().pathname;
    let query = use_query_map();
    let index = move || phone.get() && path.get() == "/settings" && query.with(|q| q.get("view").is_none());
    view! {
        <div class="mx-auto w-full max-w-[1080px] px-4 md:px-6 xl:px-0 pt-4 md:pt-12 pb-20 max-md:pb-6 flex flex-col lg:flex-row gap-8 items-start">
            <SettingsNav />
            <div class=format!("flex-1 min-w-0 w-full lg:max-w-[800px] flex flex-col gap-10 max-md:gap-4 {PHONE_FIELDS}")>
                {move || (phone.get() && !index()).then(|| view! {
                    <A href="/settings" attr:class="md:hidden self-start -ml-2 flex items-center gap-1 h-11 pr-3 pl-1 rounded-full text-sm leading-[1.5] font-medium text-muted hover:text-fg">
                        <Svg html=ui::lucide(lucide::CHEVRON_LEFT, "size-5") />"Settings"
                    </A>
                })}
                // The router only finishes a move once the matched page is drawn, so the page stays mounted (hidden)
                // under the phone list.
                <Show when=index><PhoneIndex /></Show>
                <div class=move || if index() { "hidden" } else { "contents" }><Outlet /></div>
            </div>
        </div>
    }
}

/// Settings on a phone: every page as a 48px row, grouped like the desktop sidebar.
#[component]
fn PhoneIndex() -> impl IntoView {
    let nav = expect_context::<NavData>();
    let data = Memo::new(move |_| nav.0.get().and_then(|r| r.ok()).unwrap_or(Value::Null));
    let admin = move || data.with(|d| b(d, "admin"));
    let row = |href: &'static str, label: &'static str, ic: (&'static str, &'static str), badge: Option<String>| view! {
        <li class="even:bg-surface-2/50">
            <A href=href attr:class="flex items-center gap-3 min-h-12 px-4 text-[15px] leading-[1.5]">
                <Svg html=icon(ic, "size-4 shrink-0 text-brand-text") />
                <span class="flex-1 min-w-0 truncate">{label}</span>
                {badge.map(|t| view! { <span class="tag-progress font-medium leading-[1.3]">{t}</span> })}
                <Svg html=ui::lucide(lucide::CHEVRON_RIGHT, "size-4 shrink-0 text-faint") />
            </A>
        </li>
    };
    let group = |title: &'static str, rows: Vec<AnyView>| view! {
        <section class="flex flex-col gap-2">
            <h2 class="px-1 text-xs leading-[1.3] font-semibold text-faint">{title}</h2>
            <ul class="card overflow-hidden">{rows}</ul>
        </section>
    };
    view! {
        <h1 class="h1 tracking-[-0.32px]">"Settings"</h1>
        {move || {
            let setup = data.with(|d| d["setup"].is_object().then(|| format!("{} of {}", d["setup"]["done"], d["setup"]["total"])));
            let you: Vec<AnyView> = YOU.iter().map(|i| row(if i.href == "/settings" { "/settings?view=account" } else { i.href }, i.label, i.icon, None).into_any()).collect();
            view! {
                {(admin() && setup.is_some()).then(|| group("Get started", vec![row(SETUP.href, SETUP.label, SETUP.icon, setup.clone()).into_any()]))}
                {group("You", you)}
                {admin().then(|| group("Workspace", WORKSPACE.iter().map(|i| row(i.href, i.label, i.icon, None).into_any()).collect()))}
                {group("Support", vec![view! {
                    <li><A href="/help" attr:class="flex items-center gap-3 min-h-12 px-4 text-[15px] leading-[1.5]"><span class="flex-1">"Help & docs"</span><Svg html=ui::lucide(lucide::CHEVRON_RIGHT, "size-4 shrink-0 text-faint") /></A></li>
                }.into_any()])}
            }
        }}
    }
}

#[component]
fn SettingsNav() -> impl IntoView {
    let nav = expect_context::<NavData>();
    let data = Memo::new(move |_| nav.0.get().and_then(|r| r.ok()).unwrap_or(Value::Null));
    let path = use_location().pathname;
    let q = RwSignal::new(String::new());
    let navigate = use_navigate();
    let admin = move || data.with(|d| b(d, "admin"));
    let term = move || q.get().trim().to_lowercase();
    let matches = move |i: &Item| { let t = term(); t.is_empty() || i.label.to_lowercase().contains(&t) || i.keywords.contains(&t) };
    let setup_badge = move || data.with(|d| d["setup"].is_object().then(|| format!("{} of {}", d["setup"]["done"], d["setup"]["total"])));
    let all = move || {
        let mut v: Vec<&'static str> = vec![];
        if admin() && setup_badge().is_some() && matches(&SETUP) { v.push(SETUP.href); }
        v.extend(YOU.iter().filter(|i| matches(i)).map(|i| i.href));
        if admin() { v.extend(WORKSPACE.iter().filter(|i| matches(i)).map(|i| i.href)); }
        v
    };
    let row = move |i: &'static Item, badge: Option<String>| {
        let active = move || path.get() == i.href;
        let has_badge = badge.is_some();
        view! {
            <A href=i.href attr:aria-current=move || active().then_some("page")
                attr:class=move || format!("flex items-center gap-2.5 rounded-lg px-3 min-h-[34px] py-[9px] text-xs leading-[1.3] font-medium transition-colors {}",
                    if active() { "bg-surface-2 text-fg" } else { "text-muted hover:text-fg hover:bg-surface-2/60" })>
                {move || view! { <Svg html=icon(i.icon, if active() || has_badge { "size-4 shrink-0 text-brand-text" } else { "size-4 shrink-0 text-subtle" }) /> }}
                <span class="flex-1 min-w-0 truncate">{i.label}</span>
                {badge.map(|t| view! { <span class="tag-progress font-medium leading-[1.3]">{t}</span> })}
            </A>
        }
    };
    let overline = "text-xs leading-[1.3] font-semibold text-faint";
    view! {
        <nav aria-label="Settings" class="flex flex-col gap-1 w-full lg:w-[248px] shrink-0 max-md:hidden">
            <p class="text-xl leading-[1.3] font-semibold">"Settings"</p>
            <input type="search" class="input" placeholder="Search settings" aria-label="Search settings" prop:value=q
                on:input=move |e| q.set(event_target_value(&e))
                on:keydown=move |e| {
                    if e.key() == "Enter" { if let Some(h) = all().first() { e.prevent_default(); navigate(h, Default::default()); } }
                    if e.key() == "Escape" { q.set(String::new()); }
                } />
            <div class="h-2" aria-hidden="true"></div>
            {move || (admin() && matches(&SETUP)).then(|| setup_badge().map(|t| row(&SETUP, Some(t))))}
            {move || YOU.iter().any(|i| matches(i)).then(|| view! { <p class=format!("{overline} pl-3 py-1")>"You"</p> })}
            {move || YOU.iter().filter(|i| matches(i)).map(|i| row(i, None)).collect_view()}
            {move || if admin() {
                WORKSPACE.iter().any(|i| matches(i)).then(|| view! {
                    <p class=format!("{overline} flex items-center gap-2 pl-3 pt-4 pb-1")>"Workspace "<span class="tag-progress font-medium leading-[1.3] tracking-normal">"Owner"</span></p>
                    {WORKSPACE.iter().filter(|i| matches(i)).map(|i| row(i, None)).collect_view()}
                }).into_any()
            } else if data.with(|d| d.is_object()) {
                let who = data.with(|d| d["adminName"].as_str().map(|n| format!(", {n}")).unwrap_or_default());
                view! {
                    <div class="flex flex-col gap-1.5 pt-4 text-xs text-muted">
                        <p class=overline>"Workspace"</p>
                        <p class="leading-[1.5]">{format!("Company, roles, invoicing and integrations are managed by your workspace owner{who}.")}</p>
                    </div>
                }.into_any()
            } else { ().into_any() }}
            <div class="h-2" aria-hidden="true"></div>
            <A href="/help" attr:class="flex items-center gap-2.5 rounded-lg px-3 min-h-[34px] py-[9px] text-xs leading-[1.3] font-medium text-muted hover:text-fg hover:bg-surface-2/60 transition-colors"><span class="flex-1 min-w-0 truncate">"Help & docs"</span></A>
            {move || (!term().is_empty() && all().is_empty()).then(|| view! { <p class="px-3 py-2 text-xs text-muted">{format!("No settings match “{}”.", q.get())}</p> })}
        </nav>
    }
}

// ───────────── Building blocks (components/settings/ui.tsx) ─────────────

/// Page header: H1 + subtitle, actions on the right edge of the column.
pub(crate) fn header(title: &'static str, sub: AnyView, actions: Option<AnyView>) -> AnyView {
    view! {
        <div class="flex flex-wrap items-end gap-4 md:-mb-2 max-md:gap-3">
            <div class="flex-1 min-w-0 flex flex-col gap-1 max-md:basis-full">
                <h1 class="h1 tracking-[-0.32px]">{title}</h1>
                <p class="text-sm leading-[1.5] text-muted max-md:text-[13px]">{sub}</p>
            </div>
            {actions.map(|a| view! { <div class="flex flex-wrap items-center gap-3">{a}</div> })}
        </div>
    }.into_any()
}

/// Section: title (+ meta) and description, an optional action, then ONE card.
pub(crate) struct Sec { pub title: AnyView, pub meta: Option<AnyView>, pub desc: Option<AnyView>, pub action: Option<AnyView>, pub list: bool, pub class: &'static str, pub body_class: &'static str, pub id: &'static str }
impl Sec {
    pub fn new(title: impl IntoView + 'static) -> Self { Self { title: title.into_any(), meta: None, desc: None, action: None, list: false, class: "", body_class: "", id: "" } }
    pub fn list(mut self) -> Self { self.list = true; self }
    pub fn meta(mut self, v: impl IntoView + 'static) -> Self { self.meta = Some(v.into_any()); self }
    pub fn desc(mut self, v: impl IntoView + 'static) -> Self { self.desc = Some(v.into_any()); self }
    pub fn action(mut self, v: impl IntoView + 'static) -> Self { self.action = Some(v.into_any()); self }
    pub fn class(mut self, c: &'static str) -> Self { self.class = c; self }
    pub fn body(mut self, c: &'static str) -> Self { self.body_class = c; self }
    pub fn id(mut self, id: &'static str) -> Self { self.id = id; self }
    pub fn render(self, children: impl IntoView + 'static) -> AnyView {
        let body = format!("sec-body rounded-xl bg-surface flex-1 flex flex-col min-w-0 {} {}", if self.list { "px-5 py-2" } else { "p-5 gap-3" }, self.body_class);
        view! {
            <section id=(!self.id.is_empty()).then_some(self.id) class=format!("flex flex-col gap-4 min-w-0 scroll-mt-24 max-md:gap-3 {}", self.class)>
                <div class="flex items-start gap-3">
                    <div class="flex-1 min-w-0 flex flex-col gap-1">
                        <div class="flex flex-wrap items-center gap-2">
                            <h2 class="text-base leading-[1.4] font-semibold max-md:text-[17px]">{self.title}</h2>
                            {self.meta}
                        </div>
                        {self.desc.map(|d| view! { <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">{d}</p> })}
                    </div>
                    {self.action.map(|a| view! { <div class="shrink-0 flex flex-wrap items-center gap-2">{a}</div> })}
                </div>
                <div class=body>{children}</div>
            </section>
        }.into_any()
    }
}

pub(crate) const PAIR: &str = "grid gap-10 max-md:gap-4 md:grid-cols-2 md:gap-6 items-stretch";
pub(crate) const LIST_ROW: &str = "flex items-center gap-3 py-3.5 border-t border-line first:border-t-0";
pub(crate) const LIST_GROUP: &str = "text-xs leading-[1.3] font-semibold text-faint pt-3.5 pb-1 border-t border-line first:border-t-0 first:pt-2";
pub(crate) fn owner_only() -> AnyView { view! { <span class="tag-progress font-medium leading-[1.3]">"Owner only"</span> }.into_any() }

/// 36×20 switch.
#[component]
pub fn Toggle(#[prop(into)] on: Signal<bool>, #[prop(optional, into)] disabled: Signal<bool>, #[prop(into)] label: String, on_change: Callback<bool>) -> impl IntoView {
    view! {
        <button type="button" role="switch" aria-checked=move || on.get().to_string() aria-label=label disabled=move || disabled.get()
            on:click=move |_| on_change.run(!on.get_untracked())
            class=move || format!("relative shrink-0 rounded-full transition-colors duration-300 disabled:cursor-not-allowed disabled:opacity-50 after:absolute after:-inset-x-1 after:content-[''] h-5 w-9 after:-inset-y-3 {}", if on.get() { "bg-brand" } else { "bg-line-strong" })>
            <span class=move || format!("absolute top-0.5 rounded-full bg-white shadow transition-[left] duration-300 ease-(--ease-spring) size-4 {}", if on.get() { "left-[18px]" } else { "left-0.5" })></span>
        </button>
    }
}

/// Shows the error of a failed load, or nothing when signed out. A workspace page refused to a non-owner goes back
/// to Account & security with the "managed by your owner" note.
pub(crate) fn load_error(e: api::ApiErr) -> AnyView {
    if e.signed_out() { return ().into_any(); }
    if e.status == 403 {
        let _ = window().location().replace("/settings?denied=1");
        return ().into_any();
    }
    view! { <div class="card p-6 text-sm text-muted" role="alert">{e.error}</div> }.into_any()
}

/// While a form is dirty: the browser asks before a reload, an in-app link asks "Leave without saving?", and on
/// desktop a floating bar offers Save and Discard (unsaved.tsx).
pub(crate) fn unsaved_guard(dirty: Signal<bool>) -> AnyView {
    let pending = RwSignal::new(None::<String>);
    let before = window_event_listener(leptos::ev::beforeunload, move |e| if dirty.get_untracked() { e.prevent_default(); });
    let click = Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |e: web_sys::MouseEvent| {
        if !dirty.get_untracked() || e.default_prevented() || e.button() != 0 || e.meta_key() || e.ctrl_key() || e.shift_key() || e.alt_key() { return; }
        let Some(a) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("a[href]").ok().flatten()) else { return };
        if a.get_attribute("target").is_some_and(|t| !t.is_empty() && t != "_self") || a.has_attribute("download") { return; }
        let href = a.get_attribute("href").unwrap_or_default();
        if !href.starts_with('/') || href.starts_with("//") { return; }
        let loc = window().location();
        let here = format!("{}{}", loc.pathname().unwrap_or_default(), loc.search().unwrap_or_default());
        if href.split('#').next() == Some(here.as_str()) { return; }
        e.prevent_default();
        e.stop_propagation();
        pending.set(Some(href));
    });
    let doc = document();
    let _ = doc.add_event_listener_with_callback_and_bool("click", click.as_ref().unchecked_ref(), true);
    let f = StoredValue::new_local(click);
    on_cleanup(move || {
        before.remove();
        f.with_value(|c| { let _ = document().remove_event_listener_with_callback_and_bool("click", c.as_ref().unchecked_ref(), true); });
    });
    let navigate = use_navigate();
    view! {
        {move || pending.get().map(|href| {
            let navigate = navigate.clone();
            view! {
                <Confirm title="Leave without saving?" body="Your changes on this page will be lost." confirm_label="Leave" danger=true
                    on_confirm=Callback::new(move |_| { pending.set(None); navigate(&href, Default::default()); })
                    on_cancel=Callback::new(move |_| pending.set(None)) />
            }
        })}
    }.into_any()
}

/// The desktop "Unsaved changes" bar.
pub(crate) fn unsaved_bar(dirty: Signal<bool>, saving: Signal<bool>, save: Callback<()>, discard: Callback<()>) -> AnyView {
    view! {
        {move || dirty.get().then(|| view! {
            <div role="status" class="hidden md:flex fixed bottom-6 left-1/2 -translate-x-1/2 z-30 items-center gap-3 rounded-full bg-surface-2 border border-line-strong shadow-2xl px-4 py-2">
                <span class="text-sm leading-[1.5] font-medium">"Unsaved changes"</span>
                <button type="button" class="btn-ghost btn-sm" disabled=move || saving.get() on:click=move |_| discard.run(())>"Discard"</button>
                <button type="button" class="btn-primary btn-sm" disabled=move || saving.get() on:click=move |_| save.run(())>{move || if saving.get() { "Saving…" } else { "Save" }}</button>
            </div>
        })}
    }.into_any()
}

/// POST with a toast: the server's `ok` text (or `fallback`) on success, its error otherwise. Returns the answer.
thread_local! { static TOASTS: std::cell::Cell<Option<ui::Toasts>> = const { std::cell::Cell::new(None) }; }
/// The shell's toasts, also from async code (spawn_local runs outside the component tree, where use_context fails).
/// Pages outside the Settings layout that reuse its rows (a client's /account) keep the toasts reachable from tasks.
pub(crate) fn remember_toasts() { TOASTS.with(|c| c.set(Some(ui::toasts()))); }
pub(crate) fn tt() -> ui::Toasts { use_context::<ui::Toasts>().or_else(|| TOASTS.with(|c| c.get())).unwrap_or_else(ui::toasts) }

pub(crate) async fn act(path: &str, body: &Value, ok_text: Option<&str>) -> Option<Value> {
    match api::post::<Value, _>(path, body).await {
        Ok(v) => {
            let msg = ok_text.map(String::from).or_else(|| v["ok"].as_str().map(String::from));
            if let Some(m) = msg { crate::settings::tt().success(m); }
            Some(v)
        }
        Err(e) if e.signed_out() => None,
        Err(e) => { crate::settings::tt().error(e.error); None }
    }
}

// ───────────── Dates and clocks ─────────────

const MONTH_LONG: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
fn month_year(iso: &str) -> String { let d = ui::date(iso); format!("{} {}", MONTH_LONG[d.get_month() as usize], d.get_full_year()) }
fn d_mmm_y_hm(iso: &str) -> String { format!("{}, {}", ui::d_mmm_y(iso), ui::hh_mm(iso)) }
/// date-fns formatDistanceToNowStrict.
pub(crate) fn distance_strict(iso: &str) -> String {
    let secs = ((js_sys::Date::now() - ui::ms(iso)) / 1000.0).max(0.0);
    let unit = |n: f64, w: &str| { let n = n.round().max(if w == "second" { 0.0 } else { 1.0 }); format!("{n} {w}{}", if n == 1.0 { "" } else { "s" }) };
    if secs < 60.0 { unit(secs, "second") } else if secs < 3600.0 { unit(secs / 60.0, "minute") } else if secs < 86400.0 { unit(secs / 3600.0, "hour") }
    else if secs < 86400.0 * 30.0 { unit(secs / 86400.0, "day") } else if secs < 86400.0 * 365.0 { unit(secs / (86400.0 * 30.0), "month") } else { unit(secs / (86400.0 * 365.0), "year") }
}

fn intl_opts(pairs: &[(&str, &str)]) -> js_sys::Object {
    let o = js_sys::Object::new();
    for (k, v) in pairs { let _ = js_sys::Reflect::set(&o, &(*k).into(), &(*v).into()); }
    o
}
pub(crate) fn city_of(zone: &str) -> String { zone.rsplit('/').next().unwrap_or(zone).replace('_', " ") }
/// timeIn(): "1:05 PM".
pub(crate) fn time_in(zone: &str) -> String {
    js_sys::Date::new_0().to_locale_time_string_with_options("en-US", &intl_opts(&[("timeZone", zone), ("hour", "numeric"), ("minute", "2-digit")])).into()
}
/// gmtOffset(): "GMT+0", "GMT-5", "GMT+5:30".
pub(crate) fn gmt_offset(zone: &str) -> String {
    let f = js_sys::Intl::DateTimeFormat::new(&js_sys::Array::of1(&"en-US".into()), &intl_opts(&[("timeZone", zone), ("timeZoneName", "shortOffset")]));
    let parts = f.format_to_parts(&js_sys::Date::new_0());
    let mut out = "GMT".to_string();
    for p in parts.iter() {
        if js_sys::Reflect::get(&p, &"type".into()).ok().and_then(|t| t.as_string()).as_deref() == Some("timeZoneName") {
            out = js_sys::Reflect::get(&p, &"value".into()).ok().and_then(|v| v.as_string()).unwrap_or(out);
        }
    }
    if out == "GMT" { "GMT+0".into() } else { out }
}
/// Intl.supportedValuesOf("timeZone").
pub(crate) fn all_zones() -> Vec<String> {
    let intl = js_sys::Reflect::get(&js_sys::global(), &"Intl".into()).ok();
    let f = intl.as_ref().and_then(|i| js_sys::Reflect::get(i, &"supportedValuesOf".into()).ok()).and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    match (intl, f) {
        (Some(i), Some(f)) => f.call1(&i, &"timeZone".into()).ok().map(|a| js_sys::Array::from(&a).iter().filter_map(|z| z.as_string()).collect()).unwrap_or_default(),
        _ => vec![],
    }
}

// ───────────── Account & security ─────────────

fn role_info(role: &str) -> (&'static str, &'static str) {
    match role {
        "ADMIN" => ("Owner", "can manage people, roles and contracts"),
        "MANAGER" => ("Manager", "approves timesheets and time off for their team"),
        "FINANCE" => ("Finance", "sees pay, sets hourly rates and closes pay periods; doesn’t manage people"),
        _ => ("Member", "can track time, chat and view contracts shared with you"),
    }
}

#[component]
pub fn Account() -> impl IntoView {
    let data = api::resource("/api/settings/account");
    let denied = use_query_map().with_untracked(|m| m.get("denied")).as_deref() == Some("1");
    // ?enforce=2fa, or a role that requires two-factor without it yet: the setup opens by itself, once.
    let enforce_q = use_query_map().with_untracked(|m| m.get("enforce")).as_deref() == Some("2fa");
    let auto = StoredValue::new(false);
    view! {
        {denied.then(|| view! { <p role="status" class="callout">"That page is managed by your workspace owner."</p> })}
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <div class="card p-6 flex flex-col gap-6"><crate::ui::SkelText lines=3 /><crate::ui::SkelText lines=4 /></div> })}
        {move || data.get().map(|r| match r {
            Ok(d) => account_page(d, data, enforce_q, auto).into_any(),
            Err(e) => load_error(e),
        })}
    }
}

fn account_page(d: Value, data: LocalResource<Result<Value, api::ApiErr>>, enforce_q: bool, auto: StoredValue<bool>) -> impl IntoView {
    let role = s(&d, "role");
    let admin = role == "ADMIN";
    let role_word = if admin { "owner".to_string() } else { role.to_lowercase() };
    let created = s(&d, "createdAt");
    let sub = format!("{} · {} · member since {}", s(&d, "email"), role_word, month_year(&created));
    let (role_title, role_desc) = role_info(&role);
    let verified = d["emailVerifiedAt"].is_string();
    let last = d["lastLoginAt"].as_str().map(d_mmm_y_hm);
    let company = d["company"].clone();
    let pw = d["passwordChangedAt"].as_str().map(|t| format!("Last changed {} ago", distance_strict(t))).unwrap_or_else(|| "Never changed".into());
    // The phone Account sheet links straight to the sign-in section: scroll there once the page is drawn.
    set_timeout(|| if window().location().hash().ok().as_deref() == Some("#sign-in") {
        if let Some(el) = document().get_element_by_id("sign-in") { el.scroll_into_view(); }
    }, std::time::Duration::from_millis(60));
    view! {
        {header("Account & security", sub.into_any(), None)}
        <div class=PAIR>
            {profile_card(&d)}
            {if admin { company_card(&company, data).into_any() } else { company_read_only(&company).into_any() }}
        </div>
        {clocks_card(s(&company, "timezone"), d["clocks"].as_array().cloned().unwrap_or_default().iter().filter_map(|z| z.as_str().map(String::from)).collect(), admin)}
        {Sec::new("Sign-in & security").id("sign-in").list().render(view! {
            {password_row(pw)}
            {two_factor_row(b(&d, "totpEnabled"), b(&d, "mfaRequired"), d["recoveryLeft"].as_i64().unwrap_or(0), data,
                Enforce { on: enforce_q || b(&d, "mfaSetupRequired"), role_word: role_word.clone(), auto })}
            {sessions_row()}
        })}
        {Sec::new("Account").class("max-md:hidden").render(view! {
            <dl class="grid grid-cols-[160px_1fr] gap-x-6 gap-y-3 text-sm leading-[1.5]">
                <dt class="text-muted whitespace-nowrap">"Email"</dt>
                <dd class="flex flex-wrap items-center gap-2 min-w-0 break-words">{s(&d, "email")}
                    {if verified { view! { <span class="tag-done font-medium leading-[1.3]">"Verified"</span> }.into_any() }
                     else { view! { <span class="tag-warning font-medium leading-[1.3]">"Not verified"</span><span class="text-xs text-muted">"You'll sign contracts using an emailed code"</span> }.into_any() }}
                </dd>
                <dt class="text-muted whitespace-nowrap">"Member since"</dt>
                <dd>{month_year(&created)}</dd>
                <dt class="text-muted whitespace-nowrap">"Last sign-in"</dt>
                <dd>{match last { Some(t) => t.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</dd>
                <dt class="text-muted whitespace-nowrap">"Role"</dt>
                <dd class="flex flex-col"><span class="font-semibold">{role_title}</span><span class="text-xs text-muted first-letter:uppercase">{role_desc}</span></dd>
            </dl>
        })}
    }
}

/// Square-crop and downscale an image file to a 256px JPEG data URL, then call back.
fn to_avatar(file: web_sys::File, done: impl Fn(Result<String, String>) + 'static) {
    let bad = || "That file isn't an image we can read".to_string();
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&file) else { return done(Err(bad())) };
    let Ok(img) = web_sys::HtmlImageElement::new() else { return done(Err(bad())) };
    let done = std::rc::Rc::new(done);
    let (i2, u2, u3, d2, d3) = (img.clone(), url.clone(), url.clone(), done.clone(), done.clone());
    let ok = Closure::once(move || {
        let _ = web_sys::Url::revoke_object_url(&u2);
        let (w, h) = (i2.natural_width() as f64, i2.natural_height() as f64);
        let side = w.min(h);
        let c: Option<web_sys::HtmlCanvasElement> = document().create_element("canvas").ok().map(|e| e.unchecked_into());
        let Some(c) = c else { return d2(Err(bad())) };
        c.set_width(256);
        c.set_height(256);
        let ctx: Option<web_sys::CanvasRenderingContext2d> = c.get_context("2d").ok().flatten().map(|x| x.unchecked_into());
        let Some(ctx) = ctx else { return d2(Err(bad())) };
        let _ = ctx.draw_image_with_html_image_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(&i2, (w - side) / 2.0, (h - side) / 2.0, side, side, 0.0, 0.0, 256.0, 256.0);
        d2(c.to_data_url_with_type_and_encoder_options("image/jpeg", &0.88.into()).map_err(|_| bad()));
    });
    let err = Closure::once(move || { let _ = web_sys::Url::revoke_object_url(&u3); d3(Err(bad())); });
    img.set_onload(Some(ok.as_ref().unchecked_ref()));
    img.set_onerror(Some(err.as_ref().unchecked_ref()));
    ok.forget();
    err.forget();
    img.set_src(&url);
}

fn profile_card(d: &Value) -> AnyView {
    let name0 = s(d, "name");
    let title0 = s(d, "title");
    let saved = RwSignal::new((name0.clone(), title0.clone()));
    let n = RwSignal::new(name0);
    let t = RwSignal::new(title0);
    let photo = RwSignal::new(d["avatarData"].as_str().map(String::from));
    let pending = RwSignal::new(false);
    let file = NodeRef::<leptos::html::Input>::new();
    let shell = use_context::<RwSignal<Option<crate::Me>>>();
    let save_photo = move |data: Option<String>| {
        pending.set(true);
        spawn_local(async move {
            let msg = if data.is_some() { "Photo updated" } else { "Photo removed" };
            if act("/api/settings/profile", &json!({ "avatarData": data }), Some(msg)).await.is_some() {
                photo.set(data);
                // The header avatar shows the new photo straight away.
                if let Some(shell) = shell { if let Ok(m) = crate::api::get::<crate::Me>("/api/me").await { shell.set(Some(m)); } }
            }
            pending.set(false);
        });
    };
    let on_file = move |e: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&e);
        let f = input.files().and_then(|l| l.get(0));
        input.set_value("");
        let Some(f) = f else { return };
        if f.size() > 5.0 * 1024.0 * 1024.0 { crate::settings::tt().error("That photo is over 5 MB"); return; }
        to_avatar(f, move |r| match r { Ok(data) => save_photo(Some(data)), Err(m) => crate::settings::tt().error(m) });
    };
    let save = move |_| {
        pending.set(true);
        let (nv, tv) = (n.get_untracked(), t.get_untracked());
        spawn_local(async move {
            let title = if tv.trim().is_empty() { Value::Null } else { json!(tv) };
            if act("/api/settings/profile", &json!({ "name": nv, "title": title }), Some("Profile saved")).await.is_some() { saved.set((nv, tv)); }
            pending.set(false);
        });
    };
    Sec::new("Profile").render(view! {
        <div class="flex items-center gap-4">
            {move || match photo.get() {
                Some(p) => view! { <img src=p alt="" class="size-16 max-md:size-10 shrink-0 rounded-full object-cover" /> }.into_any(),
                None => view! { <Avatar name=n.get() size=64 /> }.into_any(),
            }}
            <div class="min-w-0 flex flex-col gap-2">
                <div class="flex flex-wrap items-center gap-2">
                    <button class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| { if let Some(i) = file.get() { i.click(); } }>"Upload photo"</button>
                    {move || photo.get().is_some().then(|| view! { <button class="btn-tonal btn-sm" disabled=move || pending.get() on:click=move |_| save_photo(None)>"Remove"</button> })}
                </div>
                <p class="text-xs leading-[1.5] text-faint max-md:hidden">"JPG or PNG, at least 256 × 256 px, up to 5 MB."</p>
                <input node_ref=file type="file" accept="image/png,image/jpeg" class="hidden" on:change=on_file />
            </div>
        </div>
        <div><label class="label mb-1" for="pf-name">"Full name"</label><input id="pf-name" class="input" autocomplete="name" prop:value=n on:input=move |e| n.set(event_target_value(&e)) /></div>
        <div>
            <label class="label mb-1" for="pf-title">"Designation"</label>
            <input id="pf-title" class="input" placeholder="e.g. Product designer" autocomplete="organization-title" prop:value=t on:input=move |e| t.set(event_target_value(&e)) />
            <p class="text-xs leading-[1.5] text-faint mt-1">"Shown on your profile, in People, chat and contract audit trails."</p>
        </div>
        <button class="btn-primary self-start px-6 mt-auto" on:click=save
            disabled=move || pending.get() || saved.with(|(sn, st)| n.with(|x| x == sn) && t.with(|x| x == st))>"Save profile"</button>
    })
}

fn company_card(c: &Value, data: LocalResource<Result<Value, api::ApiErr>>) -> AnyView {
    let (name0, tz0, cur) = (s(c, "name"), s(c, "timezone"), s(c, "currency"));
    let saved = RwSignal::new((name0.clone(), tz0.clone()));
    let n = RwSignal::new(name0);
    let tz = RwSignal::new(tz0.clone());
    let pending = RwSignal::new(false);
    let mut zones: Vec<String> = all_zones().into_iter().filter(|z| z.contains('/')).collect();
    if !zones.contains(&tz0) { zones.insert(0, tz0); }
    let save = move |_| {
        pending.set(true);
        let (nv, tv, cur) = (n.get_untracked(), tz.get_untracked(), cur.clone());
        spawn_local(async move {
            if act("/api/settings/company", &json!({ "name": nv, "timezone": tv, "currency": cur }), Some("Company settings saved")).await.is_some() {
                saved.set((nv, tv));
                data.refetch();
                refresh_nav();
            }
            pending.set(false);
        });
    };
    Sec::new("Company").meta(owner_only()).render(view! {
        <div><label class="label mb-1" for="co-name">"Company name"</label><input id="co-name" class="input" prop:value=n on:input=move |e| n.set(event_target_value(&e)) /></div>
        <div>
            <label class="label mb-1" for="co-tz">"Company timezone · first header clock"</label>
            <select id="co-tz" class="input" prop:value=tz on:change=move |e| tz.set(event_target_value(&e))>
                {zones.into_iter().map(|z| { let label = format!("{z} · {}", gmt_offset(&z)); view! { <option value=z.clone() selected=tz.get_untracked() == z>{label}</option> } }).collect_view()}
            </select>
            <p class="text-xs leading-[1.5] text-faint mt-1">"Shown as the first clock in everyone’s header and used for timesheets, pay periods and deadlines."</p>
        </div>
        <button class="btn-primary self-start px-6 mt-auto" on:click=save
            disabled=move || pending.get() || saved.with(|(sn, st)| n.with(|x| x == sn) && tz.with(|x| x == st))>"Save company settings"</button>
    })
}

fn company_read_only(c: &Value) -> AnyView {
    let field = "w-full rounded-full border border-line bg-surface px-4 pt-2.5 pb-[11px] text-sm leading-[1.5] text-faint";
    let tz = s(c, "timezone");
    Sec::new("Company").meta(view! { <span class="tag-new font-medium leading-[1.3]">"Read only"</span> }).render(view! {
        <div class="flex flex-col gap-1"><p class="text-xs leading-[1.3] font-medium text-muted">"Company name"</p><p class=field>{s(c, "name")}</p></div>
        <div class="flex flex-col gap-1">
            <p class="text-xs leading-[1.3] font-medium text-muted">"Company timezone · first header clock"</p>
            <p class=field>{format!("{tz} · {}", gmt_offset(&tz))}</p>
            <p class="text-xs leading-[1.5] text-muted">"Shown as the first clock in your header. Only owners can change it."</p>
        </div>
    })
}

fn clocks_card(company_zone: String, clocks: Vec<String>, admin: bool) -> AnyView {
    let list = RwSignal::new(clocks);
    let adding = RwSignal::new(false);
    let q = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let tick = RwSignal::new(0u32);
    if let Ok(h) = set_interval_with_handle(move || tick.update(|n| *n += 1), std::time::Duration::from_secs(30)) { on_cleanup(move || h.clear()); }
    let zones = StoredValue::new(all_zones());
    let cz = company_zone.clone();
    let matches = Memo::new(move |_| {
        let term = q.get().trim().to_lowercase();
        if term.is_empty() { return vec![]; }
        let l = list.get();
        zones.with_value(|zs| zs.iter().filter(|z| z.contains('/') && **z != cz && !l.contains(z) && z.to_lowercase().replace('_', " ").contains(&term)).take(6).cloned().collect::<Vec<_>>())
    });
    let save = move |next: Vec<String>, msg: String| {
        pending.set(true);
        spawn_local(async move {
            if act("/api/settings/clocks", &json!({ "zones": next }), Some(&msg)).await.is_some() { list.set(next); adding.set(false); q.set(String::new()); }
            pending.set(false);
        });
    };
    let cz2 = company_zone.clone();
    Sec::new("Header clocks").list().id("clocks").body("pb-4 max-md:pb-0")
        .meta(view! { <span class="text-xs leading-[1.5] text-faint max-md:hidden">{move || format!("{} of 3 extra", list.with(|l| l.len()))}</span> })
        .desc("The company clock is always first. Add up to 3 extra clocks — only you see them.")
        .render(view! {
            <ul class="flex flex-col">
                <li class=LIST_ROW>
                    <Svg html=icon(si::LOCK_FILL, "size-4 shrink-0 text-brand-text") />
                    <span class="flex-1 min-w-0 flex flex-col gap-0.5"><span class="text-sm leading-[1.5] font-semibold">{city_of(&cz2)}</span>
                        <span class="text-xs leading-[1.5] text-faint">{format!("Company timezone · {} · {}", cz2, gmt_offset(&cz2))}</span></span>
                    <span class="text-xs font-medium text-muted tabular-nums">{let z = cz2.clone(); move || { tick.get(); time_in(&z) }}</span>
                    <span class="tag-progress font-medium leading-[1.3] max-md:hidden">{if admin { "Company · you set this" } else { "Company · set by owner" }}</span>
                </li>
                {move || list.get().into_iter().map(|z| {
                    let city = city_of(&z);
                    let (z2, z3) = (z.clone(), z.clone());
                    view! {
                        <li class=LIST_ROW>
                            <Svg html=icon(si::CLOCK_FILL, "size-4 shrink-0 text-subtle") />
                            <span class="flex-1 min-w-0 flex flex-col gap-0.5"><span class="text-sm leading-[1.5] font-semibold">{city.clone()}</span>
                                <span class="text-xs leading-[1.5] text-faint">{format!("{z} · {}", gmt_offset(&z))}</span></span>
                            <span class="text-xs font-medium text-muted tabular-nums">{move || { tick.get(); time_in(&z2) }}</span>
                            <button aria-label=format!("Remove {city} clock") disabled=move || pending.get()
                                on:click=move |_| { let next: Vec<String> = list.get_untracked().into_iter().filter(|x| *x != z3).collect(); save(next, format!("{} clock removed", city_of(&z3))); }
                                class="size-11 -my-3 -mr-3.5 grid place-items-center rounded-md hover:bg-hover"><Svg html=icon(si::X_CIRCLE_FILL, "size-4 text-subtle") /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            {move || if adding.get() {
                view! {
                    <div class="space-y-2 pt-1">
                        <input autofocus class="input" placeholder="Search a city" aria-label="Search a city" prop:value=q on:input=move |e| q.set(event_target_value(&e))
                            on:keydown=move |e| {
                                if e.key() == "Escape" { adding.set(false); q.set(String::new()); }
                                if e.key() == "Enter" { if let Some(z) = matches.get_untracked().first().cloned() { let mut next = list.get_untracked(); next.push(z.clone()); save(next, format!("{} clock added", city_of(&z))); } }
                            } />
                        {move || matches.get().into_iter().map(|z| {
                            let z2 = z.clone();
                            view! {
                                <button disabled=move || pending.get() class="w-full flex items-center gap-2 rounded-lg px-3 py-2 text-left hover:bg-surface-2"
                                    on:click=move |_| { let mut next = list.get_untracked(); next.push(z2.clone()); save(next, format!("{} clock added", city_of(&z2))); }>
                                    <span class="flex-1"><span class="block text-sm">{city_of(&z)}</span><span class="block text-xs leading-[1.5] text-faint">{format!("{z} · {}", gmt_offset(&z))}</span></span>
                                    <span class="text-xs text-muted">{time_in(&z)}</span>
                                </button>
                            }
                        }).collect_view()}
                    </div>
                }.into_any()
            } else if list.with(|l| l.len() < 3) {
                view! { <button class="btn-secondary self-start px-6 mt-1" on:click=move |_| adding.set(true)>"+ Add clock"</button> }.into_any()
            } else { ().into_any() }}
        })
}

/// SecurityRow: icon + title + caption on the left, tags and the action on the right; `children` expands below.
fn security_row(icon_html: String, title: &'static str, caption: impl IntoView + 'static, tags: Option<AnyView>, action: impl IntoView + 'static, children: impl IntoView + 'static) -> AnyView {
    security_row_hl(false, icon_html, title, caption, tags, action, children)
}
/// SecurityRow with `highlight` (the two-factor row while its setup is required).
fn security_row_hl(highlight: bool, icon_html: String, title: &'static str, caption: impl IntoView + 'static, tags: Option<AnyView>, action: impl IntoView + 'static, children: impl IntoView + 'static) -> AnyView {
    let class = if highlight { "border-t border-line first:border-t-0 scroll-mt-24 bg-warning/5 -mx-5 px-5 max-md:-mx-4 max-md:px-4 rounded-lg" } else { "border-t border-line first:border-t-0 scroll-mt-24" };
    view! {
        <div class=class id=highlight.then_some("security")>
            <div class="flex items-center gap-4 min-h-[64px] py-2 max-md:flex-col max-md:items-stretch max-md:gap-3 max-md:py-3">
                <div class="flex-1 min-w-0 flex items-center gap-3">
                    <span class="shrink-0 text-subtle grid place-items-center [&>svg]:size-4"><Svg html=icon_html /></span>
                    <div class="min-w-0 flex flex-col gap-0.5">
                        <p class="text-sm font-semibold leading-[1.4] max-md:text-[15px]">{title}</p>
                        <p class="text-xs leading-[1.4] text-muted max-md:text-[13px]">{caption}</p>
                    </div>
                </div>
                <div class="shrink-0 flex items-center gap-2 max-md:flex-wrap">{tags}{action}</div>
            </div>
            {children}
        </div>
    }.into_any()
}

const KEY_ROUND: &str = r#"<path d="M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z"/><circle cx="16.5" cy="7.5" r=".5" fill="currentColor"/>"#;
const MONITOR_SMARTPHONE: &str = r#"<path d="M18 8V6a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h8"/><path d="M10 19v-3.96 3.15"/><path d="M7 19h5"/><rect width="6" height="10" x="16" y="12" rx="2"/>"#;
const SMARTPHONE: &str = r#"<rect width="14" height="20" x="5" y="2" rx="2" ry="2"/><path d="M12 18h.01"/>"#;

fn password_row(caption: String) -> AnyView { password_row_at(caption, "/api/settings/password") }
/// The password row, posting to `path` (Settings, or a client's own /account).
pub(crate) fn password_row_at(caption: String, path: &'static str) -> AnyView {
    let open = RwSignal::new(false);
    let (cur, next, conf) = (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()));
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let caption = RwSignal::new(caption);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if conf.get_untracked() != next.get_untracked() { error.set(Some("Passwords don’t match".into())); return; }
        pending.set(true);
        let body = json!({ "current": cur.get_untracked(), "next": next.get_untracked() });
        spawn_local(async move {
            match api::post::<Value, _>(path, &body).await {
                Ok(v) => {
                    open.set(false);
                    cur.set(String::new()); next.set(String::new()); conf.set(String::new());
                    caption.set("Last changed 0 seconds ago".into());
                    crate::settings::tt().success(v["ok"].as_str().unwrap_or("Password changed.").to_string());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => error.set(Some(e.error)),
            }
            pending.set(false);
        });
    };
    let clear = move |_| error.set(None);
    security_row(lucide(KEY_ROUND, ""), "Password", move || caption.get(), None,
        move || (!open.get()).then(|| view! { <button class="btn-secondary btn-sm shrink-0" on:click=move |_| open.set(true)>"Change password"</button> }),
        move || open.get().then(|| view! {
            <div class="pb-4 flex flex-col gap-3">
                <form on:submit=submit on:input=clear class="flex flex-col gap-3">
                    <div class="grid gap-3 md:grid-cols-3">
                        <div><label class="label" for="current">"Current password"</label><input class="input" id="current" name="current" type="password" required autocomplete="current-password" autofocus prop:value=cur on:input=move |e| cur.set(event_target_value(&e)) /></div>
                        <div><label class="label" for="next">"New password"</label><input class="input" id="next" name="next" type="password" minlength="10" required autocomplete="new-password" prop:value=next on:input=move |e| next.set(event_target_value(&e)) /></div>
                        <div><label class="label" for="confirm">"Confirm new password"</label><input class="input" id="confirm" name="confirm" type="password" minlength="10" required autocomplete="new-password" prop:value=conf on:input=move |e| conf.set(event_target_value(&e)) /></div>
                    </div>
                    <p class="text-xs text-faint -mt-1">"At least 10 characters, with letters plus a number or symbol."</p>
                    {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                    <div class="flex flex-wrap justify-end gap-2 pt-1">
                        <button type="button" class="btn-tonal btn-sm" on:click=move |_| { open.set(false); error.set(None); }>"Cancel"</button>
                        <button class="btn-primary btn-sm" disabled=move || pending.get()>{move || if pending.get() { "Saving…" } else { "Save password" }}</button>
                    </div>
                </form>
            </div>
        }))
}

/// TwoFactorPanel.tsx: set up (QR code and key, then a code), the recovery codes (shown once, closes only once saved),
/// and for people with two-factor on: Turn off (not for roles that require it) and New recovery codes, both after
/// their password and a code.
/// Forced setup (requireUser → /settings?enforce=2fa): highlighted row, the warning, and the setup opening by itself once.
struct Enforce { on: bool, role_word: String, auto: StoredValue<bool> }

fn two_factor_row(enabled: bool, required: bool, left: i64, data: LocalResource<Result<Value, api::ApiErr>>, enforce: Enforce) -> AnyView {
    let setup = RwSignal::new(None::<(String, String)>); // (QR svg, key)
    let code = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let codes = RwSignal::new(None::<Vec<String>>);
    let step_up = RwSignal::new(None::<&'static str>); // "disable" | "regen"
    let codes_were_new = RwSignal::new(false);
    let start_setup = move || {
        pending.set(true);
        error.set(None);
        spawn_local(async move {
            match api::post::<Value, _>("/api/settings/2fa/start", &json!({})).await {
                Ok(v) => { setup.set(Some((s(&v, "qr"), s(&v, "secret")))); code.set(String::new()); }
                Err(e) => error.set(Some(e.error)),
            }
            pending.set(false);
        });
    };
    let begin = move |_| start_setup();
    let enforcing = enforce.on && !enabled;
    if enforcing && !enforce.auto.get_value() { enforce.auto.set_value(true); start_setup(); }
    let warning = enforcing.then(|| format!("Your role ({}) requires two-factor authentication. Set it up to continue using the workspace.",
        if required { enforce.role_word.clone() } else { "this account".into() }));
    let confirm = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>("/api/settings/2fa/confirm", &json!({ "code": code.get_untracked() })).await {
                Ok(v) => {
                    setup.set(None); code.set(String::new()); error.set(None);
                    codes_were_new.set(true);
                    codes.set(Some(v["recoveryCodes"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default()));
                }
                Err(e) => error.set(Some(e.error)),
            }
            pending.set(false);
        });
    };
    let cancel = move |_| { setup.set(None); code.set(String::new()); error.set(None); };
    let caption = if enabled { format!("{left} recovery code{} left", if left == 1 { "" } else { "s" }) } else { "Add a code from an authenticator app to your password".into() };
    let tags = view! {
        {if enabled { view! { <span class="tag-done font-medium leading-[1.3]">"On"</span> }.into_any() } else { view! { <span class="tag-warning font-medium leading-[1.3]">"Off"</span> }.into_any() }}
        {required.then(|| view! { <span class="tag-progress font-medium leading-[1.3] whitespace-nowrap">"Required for your role"</span> })}
    }.into_any();
    let action = move || {
        if codes.with(|c| c.is_some()) { return ().into_any(); }
        if enabled {
            view! {
                {(!required).then(|| view! { <button class="btn-ghost btn-sm text-delayed shrink-0" on:click=move |_| step_up.set(Some("disable"))>"Turn off"</button> })}
                <button class="btn-secondary btn-sm shrink-0" on:click=move |_| step_up.set(Some("regen"))>"New recovery codes"</button>
            }.into_any()
        } else if setup.with(|s| s.is_none()) {
            view! {
                <button class="btn-primary btn-sm shrink-0" on:click=begin disabled=move || pending.get()>
                    <Svg html=lucide(SMARTPHONE, "size-4") />{move || if pending.get() { "Preparing…" } else { "Set up" }}
                </button>
            }.into_any()
        } else { ().into_any() }
    };
    let body = move || view! {
        {warning.clone().map(|w| view! { <p class="text-xs leading-[1.5] font-medium text-warning pb-3">{w}</p> })}
        {move || (error.get().is_some() && setup.with(|s| s.is_none())).then(|| view! { <p role="alert" class="text-sm text-delayed pb-4">{error.get()}</p> })}
        {move || setup.get().map(|(qr, key)| view! {
            <div class="pb-4 flex flex-col gap-3">
                <div class="grid md:grid-cols-[160px_1fr] gap-5 items-start">
                    <div role="img" aria-label="QR code to add Omnexiar to your authenticator app" class="size-40 rounded-lg overflow-hidden bg-white [&_svg]:size-full" inner_html=qr></div>
                    <div class="flex flex-col gap-3 min-w-0">
                        <ol class="space-y-2 text-sm leading-[1.5] text-muted list-decimal pl-4">
                            <li>"Install an authenticator app (Google Authenticator, Microsoft Authenticator, 1Password, Authy…)."</li>
                            <li>"Scan the QR code. Can’t scan? Enter this key manually:"
                                <code id="mfa-key" class="block mt-1 font-mono text-xs text-fg bg-surface-2 border border-line rounded-lg px-2 py-1.5 select-all break-all">{key}</code>
                            </li>
                            <li>"Enter the 6-digit code the app shows."</li>
                        </ol>
                        <form class="flex items-center gap-2" on:submit=confirm>
                            <input class="input w-40 text-center font-mono tracking-[0.3em]" inputmode="numeric" autocomplete="one-time-code" maxlength="7"
                                placeholder="123456" aria-label="Authentication code" autofocus
                                prop:value=code on:input=move |e| code.set(event_target_value(&e).chars().filter(|c| c.is_ascii_digit()).collect()) />
                            <button type="button" class="btn-tonal btn-sm" on:click=cancel>"Cancel"</button>
                            <button class="btn-primary btn-sm" disabled=move || pending.get() || code.with(|c| c.len() != 6)>"Verify & turn on"</button>
                        </form>
                        {move || error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                    </div>
                </div>
                <p class="text-xs text-faint">"Two-factor adds a one-time code from your phone to every sign-in. Keep your recovery codes somewhere safe — each works once if you lose your phone."</p>
            </div>
        })}
    };
    view! {
        {security_row_hl(enforcing, lucide(ui::lucide::SHIELD_CHECK, ""), "Two-factor authentication", caption, Some(tags), action, body)}
        {move || codes.get().map(|list| view! {
            <RecoveryCodes codes=list on_done=Callback::new(move |_| {
                codes.set(None);
                tt().success(if codes_were_new.get_untracked() { "Two-factor authentication is on" } else { "New recovery codes saved" });
                data.refetch();
                refresh_nav();
            }) />
        })}
        {move || step_up.get().map(|kind| {
            let disable = kind == "disable";
            view! {
                <StepUp title=if disable { "Turn off two-factor authentication" } else { "Generate new recovery codes" }
                    confirm_label=if disable { "Turn off" } else { "Generate" } danger=disable
                    on_close=Callback::new(move |_| step_up.set(None))
                    on_done=Callback::new(move |v: Value| {
                        step_up.set(None);
                        if disable { tt().success(s(&v, "ok")); data.refetch(); }
                        else { codes_were_new.set(false); codes.set(Some(v["recoveryCodes"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default())); }
                    })
                    path=if disable { "/api/settings/2fa/disable" } else { "/api/settings/2fa/recovery-codes" } />
            }
        })}
    }.into_any()
}

/// The recovery codes, shown once. It closes only through Done once they're stored: Escape and the scrim do nothing.
#[component]
fn RecoveryCodes(codes: Vec<String>, on_done: Callback<()>) -> impl IntoView {
    let saved = RwSignal::new(false);
    let text = format!("Omnexiar — recovery codes\nEach code can be used once if you lose access to your authenticator app.\n\n{}\n", codes.join("\n"));
    let href = format!("data:text/plain;charset=utf-8,{}", String::from(js_sys::encode_uri_component(&text)));
    let t2 = text.clone();
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 backdrop-blur-[1px] grid place-items-center p-4">
            <div role="dialog" aria-modal="true" aria-label="Save your recovery codes" class="w-full max-w-[520px] max-h-[90vh] overflow-y-auto card p-5 shadow-2xl">
                <h2 class="font-semibold text-xl leading-[1.3] mb-3">"Save your recovery codes"</h2>
                <div class="flex flex-col gap-3">
                    <p class="text-sm leading-[1.5] text-muted">"If you lose your phone, these codes are the only way back into your account without an owner. Each works once. They won’t be shown again."</p>
                    <ul id="recovery-codes" class="grid grid-cols-2 sm:grid-cols-4 gap-x-3 gap-y-2 font-mono text-sm font-semibold py-2 select-all">
                        {codes.into_iter().map(|c| view! { <li>{c}</li> }).collect_view()}
                    </ul>
                    <div class="flex flex-wrap gap-2">
                        <button type="button" class="btn-secondary btn-sm" on:click=move |_| { crate::settings_ws::copy_text(&t2); saved.set(true); }>
                            <Svg html=lucide(ui::lucide::COPY, "size-4") />"Copy"
                        </button>
                        <a class="btn-secondary btn-sm" href=href download="omnexiar-recovery-codes.txt" on:click=move |_| saved.set(true)>
                            <Svg html=lucide(ui::lucide::DOWNLOAD, "size-4") />"Download"
                        </a>
                    </div>
                    <label class="flex items-center gap-2 min-h-11 text-sm cursor-pointer">
                        <input type="checkbox" class="size-4 accent-[#1268dc]" prop:checked=saved on:change=move |e| saved.set(event_target_checked(&e)) />
                        "I’ve stored these codes somewhere safe"
                    </label>
                    <button class="btn-primary w-full" disabled=move || !saved.get() on:click=move |_| on_done.run(())>"Done"</button>
                </div>
            </div>
        </div>
    }
}

/// StepUpDialog: password plus an authenticator or recovery code before a two-factor change.
#[component]
fn StepUp(title: &'static str, confirm_label: &'static str, danger: bool, path: &'static str, on_close: Callback<()>, on_done: Callback<Value>) -> impl IntoView {
    let pw = RwSignal::new(String::new());
    let c = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { on_close.run(()) });
    on_cleanup(move || esc.remove());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(path, &json!({ "password": pw.get_untracked(), "code": c.get_untracked() })).await {
                Ok(v) => on_done.run(v),
                Err(e) => err.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 backdrop-blur-[1px] grid place-items-center p-4"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { on_close.run(()) }>
            <div role="dialog" aria-modal="true" aria-label=title class="w-full max-w-[500px] max-h-[90vh] overflow-y-auto card p-5 shadow-2xl">
                <div class="mb-4">
                    <h2 class="font-semibold text-xl leading-[1.3]">{title}</h2>
                    <p class="text-sm text-muted mt-1">"For your security, confirm it’s you."</p>
                </div>
                <form class="flex flex-col gap-3" on:submit=submit>
                    <div><label class="label" for="su-pw">"Password"</label>
                        <input id="su-pw" type="password" class="input" autocomplete="current-password" required autofocus prop:value=pw on:input=move |e| pw.set(event_target_value(&e)) /></div>
                    <div><label class="label" for="su-code">"Authenticator code or recovery code"</label>
                        <input id="su-code" class="input font-mono" autocomplete="one-time-code" required prop:value=c on:input=move |e| c.set(event_target_value(&e)) /></div>
                    {move || err.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                    <div class="flex justify-end gap-2 pt-1">
                        <button type="button" class="btn-tonal btn-sm" on:click=move |_| on_close.run(())>"Cancel"</button>
                        <button class=if danger { "btn-danger btn-sm" } else { "btn-primary btn-sm" } disabled=move || busy.get()>{confirm_label}</button>
                    </div>
                </form>
            </div>
        </div>
    }
}

fn sessions_row() -> AnyView { sessions_row_at("/api/settings/sign-out-everywhere") }
/// "Sign out everywhere", posting to `path` (Settings, or a client's own /account).
pub(crate) fn sessions_row_at(path: &'static str) -> AnyView {
    let ask = RwSignal::new(false);
    let go = Callback::new(move |_| {
        ask.set(false);
        spawn_local(async move {
            if api::post::<Value, _>(path, &json!({})).await.is_ok() { let _ = window().location().set_href("/login"); }
        });
    });
    view! {
        {security_row(lucide(MONITOR_SMARTPHONE, ""), "Sessions", "Signs you out on every device, including this one.", None,
            view! { <button class="btn-secondary btn-sm shrink-0" on:click=move |_| ask.set(true)>"Sign out everywhere"</button> }, ())}
        {move || ask.get().then(|| view! {
            <Confirm title="Sign out everywhere?" body="All your sessions end immediately, including this one." confirm_label="Sign out everywhere" danger=true
                on_confirm=go on_cancel=Callback::new(move |_| ask.set(false)) />
        })}
    }.into_any()
}

// ───────────── Notifications ─────────────

const GROUPS: [(&str, &str); 5] = [("WORK", "Work"), ("TIME", "Time"), ("APPROVALS", "Approvals · managers and owners"), ("CONTRACTS", "Contracts"), ("CHAT", "Chat")];
const IMPORTANT: [&str; 9] = ["ASSIGNED", "MENTION", "DUE", "TIMESHEET_DUE", "TIMESHEET_RESULT", "TIMESHEET_SUBMITTED", "LEAVE_REQUEST", "SIGN_REQUEST", "SIGN_RESULT"];
const NEEDS_YOU: [&str; 6] = ["MENTION", "CHANNEL_MENTION", "DM", "TIMESHEET_SUBMITTED", "LEAVE_REQUEST", "SIGN_REQUEST"];
/// key, title, description.
const PRESETS: [(&str, &str, &str); 3] = [
    ("everything", "Everything", "Every update on your boards, time, contracts and chat, in the app and by email"),
    ("important", "Important only", "Assigned to you, @mentions, due dates, approvals and signatures also reach you by email. The rest waits in the bell."),
    ("needs-you", "Mentions & approvals", "Only when someone needs you: @mentions, direct messages and things to approve or sign"),
];
fn preset_apply(preset: &str, k: &str) -> (bool, bool) {
    match preset {
        "everything" => (true, true),
        "important" => (true, IMPORTANT.contains(&k)),
        _ => (NEEDS_YOU.contains(&k), NEEDS_YOU.contains(&k) && k != "DM" && k != "CHANNEL_MENTION"),
    }
}

#[derive(Clone, PartialEq)]
struct Pref { key: String, group: String, label: String, in_app: bool, email: bool, locked: bool }

#[component]
pub fn Notifications() -> impl IntoView {
    let data = api::resource("/api/settings/notifications");
    view! {
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <div class="card p-6 flex flex-col gap-6"><crate::ui::SkelText lines=3 /><crate::ui::SkelText lines=4 /></div> })}
        {move || data.get().map(|r| match r {
            Ok(d) => notifications_page(d).into_any(),
            Err(e) => load_error(e),
        })}
    }
}

fn notifications_page(d: Value) -> impl IntoView {
    let initial: Vec<Pref> = arr(&d, "prefs").iter().map(|p| Pref { key: s(p, "key"), group: s(p, "group"), label: s(p, "label"), in_app: b(p, "inApp"), email: b(p, "email"), locked: b(p, "emailLocked") }).collect();
    let init_settings = d["settings"].clone();
    let base = RwSignal::new((initial.clone(), init_settings.clone()));
    let prefs = RwSignal::new(initial);
    let settings = RwSignal::new(init_settings);
    let paused = RwSignal::new(d["pausedUntil"].as_str().map(String::from));
    let pending = RwSignal::new(false);
    let custom = RwSignal::new(false);
    let (email, city) = (s(&d, "email"), s(&d, "city"));
    let dirty = Signal::derive(move || base.with(|(p0, s0)| prefs.with(|p| p != p0) || settings.with(|s| s != s0)));
    let setting = move |k: &'static str| Signal::derive(move || settings.with(|s| b(s, k)));
    let set_setting = move |k: &'static str| Callback::new(move |v: bool| settings.update(|s| s[k] = json!(v)));
    let set = move |key: String, field: &'static str, v: bool| prefs.update(|ps| for p in ps.iter_mut() { if p.key == key { if field == "inApp" { p.in_app = v } else { p.email = v } } });
    let preset = Memo::new(move |_| prefs.with(|ps| PRESETS.iter().find(|x| ps.iter().all(|p| { let (a, e) = preset_apply(x.0, &p.key); a == p.in_app && (p.locked || e == p.email) })).map(|x| x.0)));
    let choose = move |key: &'static str| prefs.update(|ps| for p in ps.iter_mut() { let (a, e) = preset_apply(key, &p.key); p.in_app = a; p.email = e; });
    let save = Callback::new(move |_| {
        pending.set(true);
        let body = json!({
            "prefs": prefs.with_untracked(|ps| ps.iter().map(|p| (p.key.clone(), json!({ "inApp": p.in_app, "email": p.email }))).collect::<serde_json::Map<_, _>>()),
            "settings": settings.get_untracked(),
        });
        spawn_local(async move {
            if act("/api/settings/notifications", &body, Some("Notification settings saved")).await.is_some() {
                base.set((prefs.get_untracked(), settings.get_untracked()));
                refresh_nav();
            }
            pending.set(false);
        });
    });
    let pause = move |_| {
        pending.set(true);
        let was = paused.get_untracked().is_some();
        spawn_local(async move {
            let msg = if was { "Notifications resumed" } else { "Paused for 1 hour — signatures and direct messages still get through" };
            if let Some(v) = act("/api/settings/notifications/pause", &json!({ "minutes": if was { 0 } else { 60 } }), Some(msg)).await {
                paused.set(v["pausedUntil"].as_str().map(String::from));
            }
            pending.set(false);
        });
    };
    let discard = Callback::new(move |_| base.with_untracked(|(p, s)| { prefs.set(p.clone()); settings.set(s.clone()); }));
    let city2 = city.clone();
    let sub = move || format!("Choose where each kind of update reaches you.{}", if setting("quietHours").get() { format!(" Quiet hours apply: 18:00–08:00 {city2} time.") } else { String::new() });
    let th = "w-16 shrink-0 text-center";
    let pref_count = move || prefs.with(|p| p.len());
    let opt = move |k: &'static str, title: &'static str, sub: &'static str| view! {
        <div class=LIST_ROW>
            <div class="flex-1 min-w-0 flex flex-col gap-0.5 text-xs leading-[1.5]"><p>{title}</p><p class="text-muted">{sub}</p></div>
            <Toggle on=setting(k) label=title on_change=set_setting(k) />
        </div>
    };
    let channel = move |icon_body: &'static str, title: &'static str, sub: String, on: Signal<bool>, disabled: bool, change: Callback<bool>| view! {
        <div class=LIST_ROW>
            <Svg html=lucide(icon_body, "size-4 shrink-0 text-muted") />
            <div class="flex-1 min-w-0 flex flex-col gap-0.5 text-xs leading-[1.5]"><p>{title}</p><p class="text-muted truncate">{sub}</p></div>
            <Toggle on=on disabled=disabled label=title on_change=change />
        </div>
    };
    view! {
        {header("Notifications", view! { {sub} }.into_any(), Some(view! {
            <button class="btn-secondary btn-sm px-4" disabled=move || pending.get() on:click=pause>
                {move || match paused.get() { Some(t) => format!("Paused until {} · Resume", ui::hh_mm(&t)), None => "Pause all for 1 hour".into() }}
            </button>
            <button class="btn-primary btn-sm px-4" disabled=move || pending.get() || !dirty.get() on:click=move |_| save.run(())>"Save"</button>
        }.into_any()))}
        {Sec::new("What you hear about").list().desc("Pick how much reaches you. You can still change single events.").render(view! {
            <div role="radiogroup" aria-label="How much reaches you" class="flex flex-col">
                {PRESETS.iter().map(|x| view! {
                    <label class=format!("{LIST_ROW} items-start cursor-pointer")>
                        <input type="radio" name="preset" class="mt-1 size-4 accent-[#1268dc]" prop:checked=move || preset.get() == Some(x.0) on:change=move |_| choose(x.0) />
                        <span class="flex-1 min-w-0 flex flex-col gap-1 leading-[1.5]">
                            <span class="text-sm font-semibold flex items-center gap-2">{x.1}{(x.0 == "important").then(|| view! { <span class="tag-progress font-medium leading-[1.3]">"Recommended"</span> })}</span>
                            <span class="text-xs text-muted">{x.2}</span>
                        </span>
                    </label>
                }).collect_view()}
            </div>
            <div class="border-t border-line py-1 flex flex-wrap items-center justify-between gap-2">
                <button type="button" class="flex items-center gap-1.5 min-h-11 text-xs font-medium text-brand-text hover:underline"
                    aria-expanded=move || (custom.get() || preset.get().is_none()).to_string() on:click=move |_| custom.update(|c| *c = !*c)>
                    {move || view! { <Svg html=lucide(if custom.get() || preset.get().is_none() { ui::lucide::CHEVRON_DOWN } else { ui::lucide::CHEVRON_RIGHT }, "size-4") /> }}
                    {move || format!("Customise each event{}", if preset.get().is_none() { " · custom" } else { "" })}
                </button>
                <span class="text-xs text-muted">{move || format!("{} events · in-app, email and push", pref_count())}</span>
            </div>
            {move || (custom.get() || preset.get().is_none()).then(|| view! {
                <div class="overflow-x-auto">
                    <div role="table" aria-label="Notification preferences" class="min-w-[420px] flex flex-col pb-2">
                        <div role="row" class="flex text-xs leading-[1.3] font-semibold text-muted pb-4">
                            <span role="columnheader" class="flex-1">"Event"</span>
                            <span role="columnheader" class=th title="The bell, plus push on browsers, the Mac app and iPhone where they’re on">"In app"</span>
                            <span role="columnheader" class=th>"Email"</span>
                        </div>
                        {GROUPS.iter().filter(|g| prefs.with_untracked(|ps| ps.iter().any(|p| p.group == g.0))).map(|g| view! {
                            <div role="rowgroup" class="flex flex-col">
                                <p class="text-xs leading-[1.3] font-semibold text-muted pb-4 pt-2">{g.1}</p>
                                {prefs.with_untracked(|ps| ps.iter().filter(|p| p.group == g.0).cloned().collect::<Vec<_>>()).into_iter().map(|p| {
                                    let (k1, k2, k3, k4) = (p.key.clone(), p.key.clone(), p.key.clone(), p.key.clone());
                                    let in_app = Signal::derive(move || prefs.with(|ps| ps.iter().any(|x| x.key == k1 && x.in_app)));
                                    let email_on = Signal::derive(move || prefs.with(|ps| ps.iter().any(|x| x.key == k2 && (x.locked || (x.email && settings.with(|s| b(s, "emailOn")))))));
                                    let locked = p.locked;
                                    let email_disabled = Signal::derive(move || locked || !settings.with(|s| b(s, "emailOn")));
                                    let title = move || if locked { Some("Signing emails are always sent — they’re part of the contract record") } else if !settings.with(|s| b(s, "emailOn")) { Some("Email is off in Where to reach you") } else { None };
                                    view! {
                                        <div role="row" class="flex items-center border-t border-line py-2">
                                            <span role="rowheader" class="flex-1 min-w-0 text-xs leading-[1.5]">{p.label.clone()}</span>
                                            <span role="cell">{check_box(in_app, Signal::derive(|| false), format!("{}: in app", p.label), None, Callback::new(move |v| set(k3.clone(), "inApp", v)))}</span>
                                            <span role="cell">{check_box(email_on, email_disabled, format!("{}: email", p.label), Some(Signal::derive(title)), Callback::new(move |v| set(k4.clone(), "email", v)))}</span>
                                        </div>
                                    }
                                }).collect_view()}
                            </div>
                        }).collect_view()}
                    </div>
                </div>
            })}
        })}
        {Sec::new("Where to reach you").list().render(view! {
            {channel(BELL, "In-app", "The bell in the header · always on".into(), Signal::derive(|| true), true, Callback::new(|_| {}))}
            {channel(MAIL, "Email", email.clone(), setting("emailOn"), false, set_setting("emailOn"))}
            <div class=LIST_ROW>
                <Svg html=lucide(BELL, "size-4 shrink-0 text-subtle max-md:hidden") />
                <div class="flex-1 min-w-0">
                    <p class="text-xs leading-[1.5] font-medium">"Browser notifications"</p>
                    <p class="text-xs leading-[1.5] text-muted">"Not set up on this server yet"</p>
                </div>
                <Toggle on=Signal::derive(|| false) disabled=true label="Browser notifications" on_change=Callback::new(|_| {}) />
            </div>
            {channel(LAYOUT_DASHBOARD, "Desktop app", "Mac · native notifications".into(), setting("desktopOn"), false, set_setting("desktopOn"))}
            <div class=format!("{LIST_ROW} items-start text-xs leading-[1.5] text-muted")><Svg html=lucide(SMARTPHONE, "size-4 shrink-0 text-muted") />"iPhone app: push follows the in-app column. Switch it off in the iPhone’s Settings → Omnexiar."</div>
        })}
        {Sec::new("Quiet time & digest").list().render(view! {
            {opt("dailyDigest", "Daily summary at 09:00", "Everything that isn’t urgent, in one email")}
            {opt("quietHours", "Quiet hours 18:00–08:00", "Only signatures and direct messages get through")}
            {opt("muteWeekends", "Mute weekends", "Except contracts waiting for you")}
        })}
        {unsaved_bar(dirty, pending.into(), save, discard)}
        {unsaved_guard(dirty)}
    }
}

const BELL: &str = r#"<path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>"#;
const MAIL: &str = r#"<path d="m22 7-8.991 5.727a2 2 0 0 1-2.009 0L2 7"/><rect x="2" y="4" width="20" height="16" rx="2"/>"#;
const LAYOUT_DASHBOARD: &str = r#"<rect width="7" height="9" x="3" y="3" rx="1"/><rect width="7" height="5" x="14" y="3" rx="1"/><rect width="7" height="9" x="14" y="12" rx="1"/><rect width="7" height="5" x="3" y="16" rx="1"/>"#;

/// The matrix checkbox (NotificationsClient Box).
fn check_box(on: Signal<bool>, disabled: Signal<bool>, label: String, title: Option<Signal<Option<&'static str>>>, change: Callback<bool>) -> AnyView {
    view! {
        <label class=move || format!("w-16 h-11 shrink-0 grid place-items-center {}", if disabled.get() { "cursor-not-allowed" } else { "cursor-pointer" })
            title=move || title.and_then(|t| t.get())>
            <input type="checkbox" class="peer sr-only" prop:checked=on disabled=move || disabled.get() aria-label=label on:change=move |e| change.run(event_target_checked(&e)) />
            <span aria-hidden="true" class=move || format!("size-[18px] rounded grid place-items-center border-[1.5px] peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-focus {} {}",
                if on.get() { "bg-brand border-focus text-white" } else { "border-line-strong" }, if disabled.get() { "opacity-50" } else { "" })>
                {move || on.get().then(|| view! { <Svg html=ui::lucide_w(ui::lucide::CHECK, "size-3", 3.0) /> })}
            </span>
        </label>
    }.into_any()
}
