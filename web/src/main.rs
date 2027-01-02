//! Omnexiar web, in Rust (Leptos → WebAssembly). Markup and classes are copied from the Next.js app so the
//! screens look the same; style.css is built from the same src/app/globals.css.
mod api;
mod flip;
// === api ===
mod api_ask;
mod automations;
mod board;
mod chat;
mod chat_icons;
mod chat_parts;
mod clients;
mod subk;
mod portal;
mod portfolio;
mod contracts;
#[path = "../../server/src/contract_text.rs"]
mod contract_text;
mod fill;
mod finance;
#[allow(dead_code)]
#[path = "../../server/src/finance_math.rs"]
mod finance_math;
mod icons;
mod notes;
#[path = "../../server/src/notes_inline.rs"]
mod notes_inline;
mod overview;
mod people;
mod projects;
#[path = "../../server/src/quickadd.rs"]
mod quickadd;
mod settings;
mod settings_icons;
mod settings_money;
mod settings_ws;
mod sign;
#[path = "../../server/src/signature_clean.rs"]
mod signature_clean;
mod task;
mod times;
mod ui;
mod verify;
// === live ===
mod live;
mod live_nav;
mod live_ui;
// === access ===
mod access_auth;
// === pages ===
mod pages_finances;
mod pages_help;
mod pages_import;
mod pages_misc;
mod pages_shared;
// === email ===
mod email_auth;
// === mobile ===
mod mobile_shell;
mod header_timer;
mod mobile_today;
// === wise ===
mod wise_ui;
// === search ===
mod search_icons;
mod search_palette;
// === e2ee ===
mod e2ee;
mod e2ee_js;
mod e2ee_ui;

use leptos::prelude::*;
use leptos::task::spawn_local;
use crate::ui::focus_now;
use leptos_router::components::{Outlet, ParentRoute, Redirect, Route, Router, Routes, A};
use leptos_router::hooks::{use_location, use_navigate};
use leptos_router::path;
use serde::Deserialize;
use serde_json::{json, Value};

fn main() {
    console_error_panic_hook::set_once();
    live_ui::install_reporter();
    api::watch_visits();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    // Above the router, so a toast shown just before moving to another page stays up.
    provide_context(ui::Toasts::new());
    view! {
        <ui::ToastStack />
        <Router>
            <Routes fallback=|| view! { <Shell><NotFound /></Shell> }>
                <Route path=path!("/") view=|| view! { <Redirect path="/dashboard" /> } />
                <Route path=path!("/dashboard/reports") view=overview::ReportsRedirect />
                <Route path=path!("/portal") view=portal::PortalRedirect />
                <Route path=path!("/portal/*any") view=portal::PortalRedirect />
                <Route path=path!("/login") view=Login />
                // === access ===
                <Route path=path!("/register") view=access_auth::RegisterPage />
                <Route path=path!("/login/sso") view=access_auth::SsoPage />
                <Route path=path!("/login/2fa") view=access_auth::TwoFactorPage />
                // === email ===
                <Route path=path!("/forgot-password") view=email_auth::ForgotPassword />
                <Route path=path!("/reset-password") view=email_auth::ResetPassword />
                <Route path=path!("/verify") view=verify::VerifyPage />
                <Route path=path!("/sign/:token") view=sign::SignPage />
                <Route path=path!("/team/planning") view=|| view! { <Redirect path="/timesheet?tab=planning&team=mine&view=months" /> } />
                <Route path=path!("/times") view=|| view! { <Redirect path="/timesheet" /> } />
                // === pages ===
                // === mobile ===
                // The phone More tab opens a sheet; /more only keeps old links working (app/(app)/more/page.tsx).
                <Route path=path!("/more") view=|| view! { <Redirect path="/dashboard" /> } />
                // Every signed-in screen shares one header, menu and phone bars: they stay mounted while only the
                // screen below changes, so moving between screens doesn't reload the shell (account, inbox, timer…).
                <ParentRoute path=path!("") view=ShellLayout>
                    <Route path=path!("/dashboard") view=|| view! { <portal::ClientOr page="dashboard"><overview::Overview /></portal::ClientOr> } />
                    <Route path=path!("/boards") view=|| view! { <portal::ClientOr page="boards"><Redirect path="/projects" /></portal::ClientOr> } />
                    <Route path=path!("/invoices") view=|| view! { <portal::ClientOr page="invoices"><finance::bills::InvoicesRedirect /></portal::ClientOr> } />
                    <Route path=path!("/account") view=|| view! { <access_auth::ClientAccountPage /> } />
                    <Route path=path!("/projects") view=|| view! { <projects::Projects /> } />
                    <Route path=path!("/boards/portfolio") view=|| view! { <portfolio::PortfolioPage /> } />
                    <Route path=path!("/boards/:id") view=|| view! { <portal::ClientOr page="board"><board::BoardPage /></portal::ClientOr> } />
                    <Route path=path!("/timesheet") view=|| view! { <times::TimesPage /> } />
                    <Route path=path!("/team") view=|| view! { <people::People /> } />
                    <Route path=path!("/team/clients") view=|| view! { <clients::ClientsPage /> } />
                    <Route path=path!("/team/subcontractors") view=|| view! { <subk::SubkPage /> } />
                    <ParentRoute path=path!("/notes") view=|| view! { <pages_shared::NotesOr><notes::Layout /></pages_shared::NotesOr> }>
                        <Route path=path!("") view=notes::Home />
                        <Route path=path!("trash") view=notes::Trash />
                        <Route path=path!("updates") view=notes::Updates />
                        <Route path=path!("templates") view=notes::Templates />
                        <Route path=path!("s/:id") view=notes::SpaceView />
                        <Route path=path!("p/:id") view=notes::PageView />
                    </ParentRoute>
                    <Route path=path!("/boards/:id/automations") view=|| view! { <automations::AutomationsPage /> } />
                    <Route path=path!("/contracts") view=|| view! { <portal::ClientOr page="contracts"><contracts::ContractsList /></portal::ClientOr> } />
                    <Route path=path!("/contracts/new") view=|| view! { <contracts::editor::NewContract /> } />
                    <Route path=path!("/contracts/bulk") view=|| view! { <contracts::bulk::BulkSendPage /> } />
                    <Route path=path!("/contracts/templates") view=|| view! { <contracts::templates::TemplatesPage /> } />
                    <Route path=path!("/contracts/:id/edit") view=|| view! { <contracts::editor::EditContract /> } />
                    <Route path=path!("/contracts/:id") view=|| view! { <contracts::ContractPage /> } />
                    <Route path=path!("/finance") view=|| view! { <finance::FinancePage /> } />
                    <Route path=path!("/finance/invoices/:id") view=|| view! { <finance::editor::InvoiceEditorPage /> } />
                    <Route path=path!("/expenses") view=|| view! { <finance::expenses::MyExpensesPage /> } />
                    <Route path=path!("/my-invoices") view=|| view! { <finance::bills::MyInvoicesPage /> } />
                    <Route path=path!("/chat") view=|| view! { <chat::ChatIndex /> } />
                    <Route path=path!("/chat/:id") view=|| view! { <chat::ChatRoute /> } />
                    <ParentRoute path=path!("/settings") view=|| view! { <settings::Layout /> }>
                        <Route path=path!("") view=settings::Account />
                        <Route path=path!("notifications") view=settings::Notifications />
                        <Route path=path!("modules") view=settings_ws::Modules />
                        <Route path=path!("integrations") view=settings_ws::Integrations />
                        <Route path=path!("api") view=settings_ws::Api />
                        <Route path=path!("roles") view=settings_ws::Roles />
                        <Route path=path!("approvals") view=settings_ws::Approvals />
                        <Route path=path!("time-tracking") view=settings_ws::TimeTracking />
                        <Route path=path!("audit") view=settings_ws::Audit />
                        <Route path=path!("setup") view=settings_ws::Setup />
                        <Route path=path!("invoicing") view=settings_money::Invoicing />
                        <Route path=path!("trading-names") view=settings_money::TradingNames />
                        <Route path=path!("wise") view=settings_money::Wise />
                    </ParentRoute>
                    <Route path=path!("/help") view=|| view! { <pages_help::HelpPage /> } />
                    <Route path=path!("/help/:slug") view=|| view! { <pages_help::HelpDocPage /> } />
                    <Route path=path!("/shared") view=|| view! { <pages_shared::ClientGate staff_to="/dashboard"><pages_shared::SharedPage /></pages_shared::ClientGate> } />
                    <Route path=path!("/shared/reports/:id") view=|| view! { <pages_shared::ClientGate staff_to="/timesheet?tab=reports&view=saved"><pages_shared::SharedReport /></pages_shared::ClientGate> } />
                    <Route path=path!("/shared/notes/:id") view=|| view! { <pages_shared::ClientGate staff_to="/notes"><pages_shared::SharedNote /></pages_shared::ClientGate> } />
                    <Route path=path!("/boards/:id/finances") view=|| view! { <pages_finances::FinancesPage /> } />
                    <Route path=path!("/contracts/:id/preview") view=|| view! { <pages_misc::ContractPreview /> } />
                    <Route path=path!("/invoices/:id") view=|| view! { <pages_misc::InvoicePage /> } />
                </ParentRoute>
            </Routes>
        </Router>
    }
}

#[derive(Clone, Deserialize)]
pub struct Me {
    /// === e2ee === the person (their encryption keys are per person).
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub title: Option<String>,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub subcontractor: bool,
    #[serde(default, rename = "seePay")]
    pub see_pay: bool,
    /// The role requires two-factor and it isn't set up yet: only /settings works until it is.
    #[serde(default, rename = "mfaSetupRequired")]
    pub mfa_setup_required: bool,
    /// A client user's organisation (the phone Account sheet caption).
    #[serde(default, rename = "orgName")]
    pub org_name: Option<String>,
    /// Profile photo URL (/api/avatar/<id>?v=…), None when there's no photo.
    #[serde(default)]
    pub photo: Option<String>,
}

pub fn initials(name: &str) -> String {
    name.split_whitespace().take(2).filter_map(|p| p.chars().next()).flat_map(|c| c.to_uppercase()).collect()
}

pub fn first_name(name: &str) -> String { name.split_whitespace().next().unwrap_or("").to_string() }

/// Avatars are a grey disc with Ink initials (src/components/Avatar.tsx). A profile photo, when present, covers the
/// disc; if it's missing or fails to load the initials show.
#[component]
pub fn Avatar(name: String, size: u32, #[prop(optional_no_strip)] photo: Option<String>) -> impl IntoView {
    let class = if size <= 24 {
        "inline-flex items-center justify-center rounded-full text-ink select-none font-normal leading-[1.5]"
    } else if size <= 32 {
        "inline-flex items-center justify-center rounded-full text-ink select-none font-medium leading-[1.3]"
    } else {
        "inline-flex items-center justify-center rounded-full text-ink select-none font-semibold leading-[1.5]"
    };
    let font = if size <= 32 { 12 } else if size <= 40 { 14 } else { 16 };
    let style = format!("width:{size}px;height:{size}px;background:#CCCCCC;font-size:{font}px");
    view! {
        <span class="relative inline-flex shrink-0" title=name.clone()>
            <span class=class style=style>{initials(&name)}</span>
            {photo.map(|src| {
                let failed = RwSignal::new(false);
                view! {
                    <Show when=move || !failed.get()>
                        <img src=src.clone() alt="" loading="lazy" decoding="async" class="absolute inset-0 rounded-full object-cover"
                            style=format!("width:{size}px;height:{size}px") on:error=move |_| failed.set(true) />
                    </Show>
                }
            })}
        </span>
    }
}

/// An inline SVG copied from the current UI.
#[component]
pub fn Icon(svg: &'static str) -> impl IntoView {
    view! { <span class="contents" inner_html=svg></span> }
}

fn clock(tz: &str) -> String {
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &"timeZone".into(), &tz.into());
    let _ = js_sys::Reflect::set(&opts, &"hour".into(), &"numeric".into());
    let _ = js_sys::Reflect::set(&opts, &"minute".into(), &"2-digit".into());
    js_sys::Date::new_0().to_locale_time_string_with_options("en-US", &opts).into()
}

const NAV: [(&str, &str, &str); 8] = [
    ("Overview", "/dashboard", icons::NAV_OVERVIEW),
    ("Projects", "/projects", icons::NAV_BOARDS),
    ("Chat", "/chat", icons::NAV_CHAT),
    ("Notes", "/notes", icons::NAV_NOTES),
    ("Times", "/timesheet", icons::NAV_TIMES),
    ("Finance", "/finance", icons::NAV_FINANCE),
    ("Contracts", "/contracts", icons::NAV_CONTRACTS),
    ("People", "/team", icons::NAV_PEOPLE),
];

/// navOrder() (lib/nav.ts): members get no Finance or People; a contractor's Finance is their own invoices and
/// expenses; Finance (the company's) is for owners and Finance; People for owners, managers and Finance.
fn nav_for(m: Option<&Me>) -> Vec<(&'static str, &'static str, &'static str)> {
    // Until the account is known the menu stays empty, so no one sees items that then vanish.
    let Some(m) = m else { return vec![] };
    if m.role == "CLIENT" { return portal::CLIENT_NAV.to_vec(); }
    let people = matches!(m.role.as_str(), "ADMIN" | "MANAGER" | "FINANCE");
    NAV.iter().filter_map(|&(label, href, icon)| match href {
        "/finance" if m.see_pay => Some((label, href, icon)),
        "/finance" if m.subcontractor => Some((label, "/my-invoices", icon)),
        "/finance" => None,
        "/team" if !people => None,
        _ => Some((label, href, icon)),
    }).collect()
}

#[component]
fn ShellLayout() -> impl IntoView {
    view! { <Shell><Outlet /></Shell> }
}

#[component]
fn Shell(children: Children) -> impl IntoView {
    let me = RwSignal::new(None::<Me>);
    provide_context(me);
    live_ui::shell_live();
    e2ee_ui::shell_hooks(); // === e2ee ===
    mobile_shell::provide_shell_data();
    let menu = RwSignal::new(false);
    let now = RwSignal::new(0u32);
    spawn_local(async move {
        if let Ok(m) = api::get::<Me>("/api/me").await {
            // === e2ee === this browser's encryption keys (once per session; the shell stays mounted).
            if !m.id.is_empty() { let uid = m.id.clone(); spawn_local(async move { e2ee_ui::boot(&uid).await; }); }
            // The menu's screens, loaded ahead in the background (the client portal loads other data).
            let warm: Vec<&'static str> = if m.role == "CLIENT" { vec![] } else { nav_for(Some(&m)).into_iter().map(|x| x.1).collect() };
            api::set_no_prefetch(m.role == "CLIENT");
            me.set(Some(m));
            api::warm_screens(warm);
        }
    });
    let location = use_location();
    // The shell stays mounted across screens, so on each move (and once the account is known): access checks,
    // close the account menu and start the new screen at the top.
    Effect::new(move |prev: Option<String>| {
        let path = location.pathname.get();
        if let Some(m) = me.get() {
            // Client accounts only reach the portal pages (lib/client-paths.ts); anything else goes to their Overview.
            if m.role == "CLIENT" && !portal::client_page(&path) { let _ = window().location().replace("/dashboard"); }
            // requireUser(): everything except Account & security (which hosts the setup) opens the two-factor setup.
            if m.mfa_setup_required && path != "/settings" && prev.as_deref() != Some(path.as_str()) { api::open_mfa_setup(); }
        }
        if prev.as_deref().is_some_and(|p| p != path) {
            menu.set(false);
            if let Some(main) = document().get_element_by_id("main") { main.set_scroll_top(0); }
        }
        path
    });
    // Header clocks refresh every 30 seconds.
    if let Ok(h) = set_interval_with_handle(move || now.update(|n| *n += 1), std::time::Duration::from_secs(30)) {
        on_cleanup(move || h.clear());
    }
    let navigate = use_navigate();
    let sign_out = move |_| {
        let navigate = navigate.clone();
        spawn_local(async move {
            let _ = api::post::<Value, _>("/api/auth/logout", &json!({})).await;
            crate::chat::forget();
            api::forget_kept();
            navigate("/login", Default::default());
        });
    };
    let clocks = [("London", "Europe/London", true), ("New York", "America/New_York", false), ("Dhaka", "Asia/Dhaka", false)];
    view! {
        <a href="#main" class="sr-only focus-visible:not-sr-only focus-visible:fixed focus-visible:top-2 focus-visible:left-2 focus-visible:z-[200] btn-primary">"Skip to content"</a>
        <div class="flex flex-col h-dvh overflow-hidden">
            // Phones (below md) get the Figma Mobile Screens shell: a top bar and a bottom tab bar with More
            // (mobile_shell.rs); the desktop header and nav are hidden there.
            <mobile_shell::MobileTopBar />
            <div class="hidden md:contents">
            <header class="h-[54px] shrink-0 bg-surface border-b border-line flex items-center justify-between gap-4 px-4 md:px-8">
                <div class="flex items-center gap-[52px] min-w-0">
                    <A href="/dashboard" attr:aria-label="Omnexiar home" attr:class="shrink-0">
                        <img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="21" width="130" class="block w-auto select-none hidden sm:block" style="height:21px" />
                        <img src="/brand/omnexiar-symbol.svg" alt="" aria-hidden="true" width="24" height="24" class="shrink-0 sm:hidden" />
                    </A>
                    <div class="hidden lg:flex items-center gap-6 rounded-lg -mx-2 px-2 py-1">
                        {clocks.into_iter().enumerate().map(|(i, (city, tz, home))| {
                            let label = if home { "text-xs leading-[1.1] font-semibold text-brand-text" } else { "text-xs leading-[1.1] font-semibold text-subtle" };
                            let item = view! {
                                <div class="flex flex-col whitespace-nowrap" title=tz>
                                    <span class=label>{city}</span>
                                    <span class="text-base leading-[1.2] font-semibold text-muted tabular-nums">{move || { now.get(); clock(tz) }}</span>
                                </div>
                            };
                            match i {
                                0 => view! { {item}<span class="hidden xl:block h-7 w-px bg-line" aria-hidden="true"></span> }.into_any(),
                                _ => view! { <div class="hidden xl:block">{item}</div> }.into_any(),
                            }
                        }).collect_view()}
                    </div>
                </div>
                <div class="flex items-center gap-3 md:gap-3.5 shrink-0">
                    // === api ===
                    {move || me.get().filter(|m| m.role != "CLIENT").map(|_| view! { <api_ask::AskPanel /> })}
                    // The search pill opens the palette (search_palette.rs); client users get no palette (AppHeader.tsx).
                    {move || me.get().filter(|m| m.role != "CLIENT").map(|_| view! {
                    <button class="hidden md:flex hit-44 items-center gap-2.5 h-[35px] w-[260px] rounded-full border border-hover bg-surface-2 px-3 text-sm text-faint hover:border-line-strong">
                        <img src="/brand/icons/search-fill.svg" alt="" aria-hidden="true" width="16" height="16" class="size-4 shrink-0" />
                        <span class="flex-1 text-left">"Search or jump to…"</span>
                        <kbd class="text-xs leading-[1.5] text-muted border border-line-strong rounded px-1 font-sans">"⌘K"</kbd>
                    </button>
                    <button class="md:hidden size-[35px] hit-44 grid place-items-center rounded-full border border-hover bg-surface-2 text-fg hover:border-line-strong" aria-label="Search">
                        <img src="/brand/icons/search-fill.svg" alt="" aria-hidden="true" width="16" height="16" class="size-4 shrink-0" />
                    </button>
                    })}
                    <live_ui::Bell />
                    <A href=move || if me.get().is_some_and(|m| m.role == "CLIENT") { "/account".to_string() } else { "/settings".to_string() } attr:aria-label="Settings" attr:title="Settings" attr:class="hidden sm:grid size-[35px] hit-44 place-items-center rounded-full border transition-colors border-hover bg-surface-2 text-fg hover:border-line-strong">
                        <img src="/brand/icons/settings-fill.svg" alt="" aria-hidden="true" width="16" height="16" class="size-4" />
                    </A>
                    <div class="relative">
                        <button aria-haspopup="menu" aria-expanded=move || menu.get().to_string() class="flex items-center gap-2.5 rounded-[11px] py-0.5 text-left" on:click=move |_| menu.update(|m| *m = !*m)>
                            {move || me.get().map(|m| view! {
                                <Avatar name=m.name.clone() size=35 photo=m.photo.clone() />
                                <span class="hidden xl:flex flex-col whitespace-nowrap">
                                    <span class="text-sm leading-[1.5] font-semibold">{m.name.clone()}</span>
                                    <span class="text-xs leading-[1.5] text-muted">{m.title.clone().unwrap_or_default()}</span>
                                </span>
                            })}
                        </button>
                        <Show when=move || menu.get()>
                            <div role="menu" class="absolute right-0 top-12 z-50 w-60 rounded-xl bg-surface border border-line shadow-2xl p-1.5">
                                <button role="menuitem" class="w-full text-left rounded-lg px-3 py-2 text-sm text-delayed hover:bg-surface-2" on:click=sign_out.clone()>"Sign out"</button>
                            </div>
                        </Show>
                    </div>
                </div>
            </header>
            <nav aria-label="Main" class="h-14 shrink-0 bg-ink-2 border-b border-line flex items-center gap-6 px-4 md:px-8">
                <div class="relative h-full min-w-0">
                    <div class="flex items-center gap-1 h-full overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
                        {move || nav_for(me.get().as_ref()).into_iter().map(|(label, href, icon)| {
                            let active = move || {
                                let p = location.pathname.get();
                                p.starts_with(href) || (href == "/projects" && p.starts_with("/boards")) || (href == "/my-invoices" && p.starts_with("/expenses"))
                            };
                            view! {
                                <live_nav::NavMenu href=href label=label>
                                    <A href=href on:mouseenter=move |_| api::prefetch_screen(href) on:focus=move |_| api::prefetch_screen(href) attr:class=move || if active() {
                                        "relative flex items-center gap-2 h-full px-3 text-sm leading-[1.5] font-semibold whitespace-nowrap transition-colors text-brand-text"
                                    } else {
                                        "relative flex items-center gap-2 h-full px-3 text-sm leading-[1.5] font-semibold whitespace-nowrap transition-colors text-muted hover:text-fg"
                                    }>
                                        <span class=move || if active() { "size-4 grid place-items-center shrink-0 text-brand-text" } else { "size-4 grid place-items-center shrink-0 text-subtle" }
                                            aria-hidden="true" inner_html=icon></span>
                                        {label}
                                        <live_ui::NavBadge href=href />
                                        <Show when=active>
                                            <span class="absolute inset-x-0 bottom-0 h-0.5 bg-brand origin-center animate-[grow-x_.45s_var(--ease-spring)]" aria-hidden="true"></span>
                                        </Show>
                                    </A>
                                </live_nav::NavMenu>
                            }
                        }).collect_view()}
                    </div>
                </div>
                <div class="flex-1"></div>
                // Running timer / Resume (RunningTimer.tsx) at the right end of the menu row; not for client users.
                {move || me.get().filter(|m| m.role != "CLIENT").map(|_| view! { <div class="shrink-0 flex items-center"><header_timer::HeaderTimer /></div> })}
            </nav>
            </div>
            <main id="main" tabindex="-1" class="flex-1 overflow-auto outline-none bg-ink">
                {children()}
                // Phones: keeps the end of long pages clear of the tab bar and timer mini bar.
                <div aria-hidden="true" class="md:hidden h-[calc(var(--mobile-chrome,72px)_+_16px)]"></div>
            </main>
        </div>
        <mobile_shell::MobileBottomBar />
        <search_palette::CommandPalette /> // === search ===
    }
}

/// Any address the app doesn't know: the shared "This page doesn't exist" page.
#[component]
fn NotFound() -> impl IntoView {
    document().set_title("Page not found");
    crate::chat_parts::not_found()
}

#[component]
fn Login() -> impl IntoView {
    portal::bounce_signed_in_client();
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<api::ApiErr>);
    let busy = RwSignal::new(false);
    // Two-factor step (login/2fa in the current app): shown after a right password on a two-factor account.
    let mfa = RwSignal::new(false);
    let recovery = RwSignal::new(false);
    let code = RwSignal::new(String::new());
    let code_error = RwSignal::new(None::<String>);
    let nav = StoredValue::new_local(use_navigate());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let navigate = nav.get_value();
        spawn_local(async move {
            let body = json!({ "email": email.get_untracked(), "password": password.get_untracked() });
            match api::post::<Value, _>("/api/auth/login", &body).await {
                Ok(v) if v["mfa"].as_bool() == Some(true) => {
                    password.set(String::new());
                    error.set(None);
                    code.set(String::new());
                    code_error.set(None);
                    recovery.set(false);
                    mfa.set(true);
                }
                Ok(v) => navigate(&api::login_next().unwrap_or_else(|| v["home"].as_str().unwrap_or("/dashboard").to_string()), Default::default()),
                Err(e) => {
                    password.set(String::new());
                    error.set(Some(e));
                    // Back to the cleared password field, so the next try can be typed straight away.
                    request_animation_frame(|| if let Some(el) = document().get_element_by_id("password") {
                        if let Some(h) = wasm_bindgen::JsCast::dyn_ref::<web_sys::HtmlElement>(&el) { let _ = h.focus(); }
                    });
                }
            }
            busy.set(false);
        });
    };
    let show_pw = RwSignal::new(false);
    let verify = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let navigate = nav.get_value();
        spawn_local(async move {
            match api::post::<Value, _>("/api/auth/login/mfa", &json!({ "code": code.get_untracked() })).await {
                Ok(v) => navigate(&api::login_next().unwrap_or_else(|| v["home"].as_str().unwrap_or("/dashboard").to_string()), Default::default()),
                Err(e) if e.restart => {
                    mfa.set(false);
                    error.set(Some(api::ApiErr { title: Some(e.error.clone()), ..e }));
                }
                Err(e) => {
                    code.set(String::new());
                    code_error.set(Some(e.error));
                }
            }
            busy.set(false);
        });
    };
    let locked = move || error.get().map(|e| e.locked).unwrap_or(false);
    let wrong = move || error.get().map(|e| !e.locked).unwrap_or(false);
    view! {
        <div class="group/auth min-h-dvh flex bg-ink">
            <div class="hidden lg:flex flex-1 min-w-0 flex-col justify-between p-12 relative overflow-hidden bg-surface">
                <div class="relative z-10">
                    <img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="21.26" width="132" class="block w-auto select-none" style="height:21.26px" />
                </div>
                <div aria-hidden="true" class="absolute h-[898px] w-[596px] left-[320px] top-[-209px] mix-blend-luminosity opacity-[0.12] pointer-events-none select-none">
                    <div class="absolute inset-[-1.34%_-27.35%_-1.36%_-27.32%]" style="mask-image:url(/brand/auth-hero-mask.svg);-webkit-mask-image:url(/brand/auth-hero-mask.svg);mask-size:596px 898px;-webkit-mask-size:596px 898px;mask-position:162.846px 12.015px;-webkit-mask-position:162.846px 12.015px;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat">
                        <img src="/brand/auth-hero-art.svg" alt="" class="absolute block inset-0 max-w-none size-full" />
                    </div>
                </div>
                <div class="relative z-10 flex flex-col gap-4 w-[480px] max-w-full">
                    <h1 class="text-5xl font-semibold leading-[1.1] tracking-[-0.72px]">"Let’s build."</h1>
                    <p class="text-base leading-[1.5] text-muted">"Plan work on boards, track every minute with task timers, approve timesheets, sign contracts and talk to your team — all in one place."</p>
                </div>
                <p class="relative z-10 text-xs leading-[1.5] text-faint">"Built by ROMBI PIXEL LTD."</p>
            </div>
            <div class="flex-1 min-w-0 flex items-center justify-center p-6">
                <div class="w-full max-w-[384px] max-md:[&_.input]:h-12 max-md:[&_.input]:text-[15px] max-md:[&_.btn-primary]:min-h-12 max-md:[&_.btn-secondary]:min-h-12">
                    <div class="lg:hidden mb-10">
                        <img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="24" width="149" class="block w-auto select-none" style="height:24px" />
                    </div>
                    <Show when=move || mfa.get()>
                        <div class="flex flex-col gap-1 mb-4">
                            <h2 class="h1 tracking-[-0.32px]">"Two-factor check"</h2>
                            <p class="text-sm leading-[1.5] text-muted">"Enter the 6-digit code from your authenticator app."</p>
                        </div>
                        <div class="space-y-4">
                            <form class="space-y-4" on:submit=verify>
                                {move || if recovery.get() {
                                    view! {
                                        <div>
                                            <label class="label" for="code">"Recovery code"</label>
                                            <input class="input font-mono" id="code" name="code" autofocus required autocomplete="off" placeholder="xxxxx-xxxxx" maxlength="11"
                                                prop:value=code on:input=move |e| code.set(event_target_value(&e)) />
                                            <p class="text-xs leading-[1.5] text-muted mt-1">"Each recovery code works once."</p>
                                        </div>
                                    }.into_any()
                                } else {
                                    view! {
                                        <div>
                                            <label class="label" for="code">"Authentication code"</label>
                                            <input class="input font-mono tracking-[0.2em] border-focus ring-2 ring-focus/25" id="code" name="code" autofocus required
                                                inputmode="numeric" autocomplete="one-time-code" pattern="[0-9 ]{6,7}" maxlength="7" placeholder="482 917"
                                                prop:value=code on:input=move |e| code.set(event_target_value(&e)) />
                                        </div>
                                    }.into_any()
                                }}
                                {move || code_error.get().map(|m| view! { <p role="alert" class="text-sm text-delayed">{m}</p> })}
                                <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Verifying…" } else { "Verify and sign in" }}</button>
                            </form>
                            <div class="flex justify-between text-sm leading-[1.5]">
                                <button type="button" class="text-brand-text font-medium hover:underline"
                                    on:click=move |_| { recovery.update(|r| *r = !*r); code.set(String::new()); code_error.set(None); }>
                                    {move || if recovery.get() { "Use authenticator app" } else { "Lost your phone? Use a recovery code" }}
                                </button>
                                <button type="button" class="text-muted hover:text-fg" on:click=move |_| { mfa.set(false); error.set(None); }>"Cancel"</button>
                            </div>
                        </div>
                    </Show>
                    <Show when=move || !mfa.get()>
                    <div class="flex flex-col gap-1 mb-4">
                        <h2 class="h1 tracking-[-0.32px]">"Welcome back"</h2>
                        <p class="text-sm leading-[1.5] text-muted">"Sign in to your Omnexiar workspace."</p>
                    </div>
                    <form class="space-y-4" on:submit=submit>
                        {move || error.get().map(|e| view! {
                            <div role="alert" id="login-error" class="rounded-xl bg-surface p-3 flex flex-col gap-1">
                                <p class=if e.locked { "text-sm font-semibold leading-[1.4] text-warning" } else { "text-sm font-semibold leading-[1.4] text-delayed" }>
                                    {e.title.clone().unwrap_or(e.error.clone())}
                                </p>
                                {e.detail.clone().map(|d| view! { <p class="text-xs leading-[1.5] text-muted">{d}</p> })}
                            </div>
                        })}
                        <div>
                            <label class="label" for="email">"Work email"</label>
                            <input class="input" id="email" type="email" required autocomplete="email" name="email" use:focus_now
                                prop:value=email on:input=move |e| email.set(event_target_value(&e)) />
                        </div>
                        <div class="relative">
                            <label class="block mb-1.5 text-xs font-medium text-muted" for="password">"Password"</label>
                            <div class="relative"><input class=move || if wrong() { "input !border-delayed pr-12" } else { "input pr-12" } id="password" type=move || if show_pw.get() { "text" } else { "password" } required
                                autocomplete="current-password" name="password" disabled=locked
                                aria-invalid=move || wrong().then_some("true") aria-describedby=move || error.get().map(|_| "login-error")
                                prop:value=password on:input=move |e| password.set(event_target_value(&e)) />
                            <button type="button" class="absolute right-1 inset-y-0 min-w-11 px-2 text-xs leading-[1.3] font-medium text-muted hover:text-fg"
                                aria-controls="password" aria-pressed=move || show_pw.get().to_string() on:click=move |_| show_pw.update(|v| *v = !*v)>
                                {move || if show_pw.get() { "Hide" } else { "Show" }}
                            </button></div>
                            <a class="absolute right-0 -top-3 py-3 text-xs leading-[1.3] font-medium text-brand-text hover:underline" href="/forgot-password">"Forgot password?"</a>
                        </div>
                        {move || if locked() {
                            view! { <a href="/forgot-password" class="btn-primary w-full">"Reset password"</a> }.into_any()
                        } else {
                            view! { <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Signing in…" } else { "Sign in" }}</button> }.into_any()
                        }}
                        <access_auth::SsoButton />
                    </form>
                    <p class="text-sm leading-[1.5] text-muted mt-4">"New here? You’ll need an invitation from your workspace owner."</p>
                    </Show>
                </div>
            </div>
        </div>
    }
}
