//! Client portal inside the normal shell (components/portal/ClientOverview.tsx, ClientBoardsHome.tsx,
//! ClientBoardView.tsx, ClientTaskDrawer.tsx, DeliverableActions.tsx, PortalInvoices.tsx, ClientContracts.tsx).
//! Client accounts (role CLIENT) see Overview, Boards, Invoices and Contracts; every read goes through /api/portal,
//! which scopes it to their organisation. Not ported: Chat, Notes and Shared for clients, the invoice page with
//! payment details, live updates and the phone layouts.
use crate::clients::{arr, b, s};
use crate::projects::Modal;
use crate::{api, ui::{self, lucide, Svg}, Avatar, Me};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use serde_json::{json, Value};

/// Pages a client may open (lib/client-paths.ts, the ported ones plus the account and signing pages).
pub fn client_page(path: &str) -> bool {
    path == "/dashboard" || path == "/boards" || path == "/invoices" || path == "/contracts" || path == "/account" || path.starts_with("/sign/")
        // === e2ee === client chat (their shared channels and DMs with the team)
        || path == "/chat" || (path.starts_with("/chat/") && path.matches('/').count() == 2)
        || (path.starts_with("/boards/") && path != "/boards/portfolio" && path.matches('/').count() == 2)
        || crate::pages_shared::client_path(path)
}

/// Client nav, in order: Overview, Boards, Chat, Notes, Invoices, Contracts, Shared.
pub const CLIENT_NAV: [(&str, &str, &str); 7] = [
    ("Overview", "/dashboard", crate::icons::NAV_OVERVIEW),
    ("Boards", "/boards", crate::icons::NAV_BOARDS),
    ("Chat", "/chat", crate::icons::NAV_CHAT),
    ("Notes", "/notes", crate::icons::NAV_NOTES),
    ("Invoices", "/invoices", crate::icons::NAV_FINANCE),
    ("Contracts", "/contracts", crate::icons::NAV_CONTRACTS),
    ("Shared", "/shared", crate::pages_shared::NAV_SHARED),
];

fn is_client() -> Signal<Option<bool>> {
    let me = use_context::<RwSignal<Option<Me>>>();
    Signal::derive(move || me.and_then(|m| m.get()).map(|m| m.role == "CLIENT"))
}

/// The client's page for `page` when the signed-in person is a client, else the staff page (children).
#[component]
pub fn ClientOr(page: &'static str, children: ChildrenFn) -> impl IntoView {
    crate::clients::toasts();
    let client = is_client();
    move || match client.get() {
        None => view! { <crate::ui::SkelPage kind="cards" /> }.into_any(),
        Some(false) => children().into_any(),
        Some(true) => match page {
            "dashboard" => view! { <ClientOverview /> }.into_any(),
            "boards" => view! { <ClientBoardsHome /> }.into_any(),
            "board" => view! { <ClientBoardView /> }.into_any(),
            "invoices" => view! { <PortalInvoices /> }.into_any(),
            _ => view! { <ClientContracts /> }.into_any(),
        },
    }
}

/// Client-only pages (no staff version in the Rust build): staff are sent to their own home.
#[component]
pub fn ClientOnly(page: &'static str) -> impl IntoView {
    view! { <ClientOr page=page><StaffAway /></ClientOr> }
}
#[component]
fn StaffAway() -> impl IntoView {
    let navigate = use_navigate();
    Effect::new(move |_| navigate("/projects", Default::default()));
}

/// Old /portal URLs → their home in the shell (portalTarget()).
#[component]
pub fn PortalRedirect() -> impl IntoView {
    let path = window().location().pathname().unwrap_or_default();
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    let to = match parts.as_slice() {
        ["", "portal", "messages", ..] => "/chat".to_string(),
        ["", "portal", "invoices", id] if crate::pages_shared::id_ok(id, 64) => format!("/invoices/{id}"),
        ["", "portal", "invoices", ..] => "/invoices".to_string(),
        _ => "/dashboard".to_string(),
    };
    let navigate = use_navigate();
    Effect::new(move |_| navigate(&to, Default::default()));
}

fn load(url: String) -> (RwSignal<Option<Value>>, RwSignal<Option<String>>, Callback<()>) {
    let data = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    Effect::new(move |_| {
        tick.track();
        let url = url.clone();
        api::load::<Value>(&url, move |r| match r {
                Ok(v) => { error.try_set(None); data.try_set(Some(v)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    });
    (data, error, Callback::new(move |_| tick.update(|t| *t += 1)))
}

fn wait<F: Fn(Value) -> AnyView + Send + Sync + 'static>(data: RwSignal<Option<Value>>, error: RwSignal<Option<String>>, f: F) -> impl IntoView {
    move || match (data.get(), error.get()) {
        (_, Some(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e}</p></div> }.into_any(),
        (None, None) => view! { <crate::ui::SkelPage kind="list" /> }.into_any(),
        (Some(d), None) => f(d),
    }
}

fn header(title: String, sub: String) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-start gap-4">
            <div class="mr-auto min-w-0">
                <h1 class="h1">{title}</h1>
                <p class="text-sm leading-[1.5] text-muted mt-1">{sub}</p>
            </div>
        </div>
    }
}

fn card(title: String, sub: String, link: Option<(&'static str, &'static str)>, class: &'static str, body: AnyView) -> impl IntoView {
    view! {
        <section class=format!("card p-6 {class}")>
            <div class="flex items-center gap-2 mb-4">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold">{title}</h2>
                    {(!sub.is_empty()).then(|| view! { <p class="text-xs leading-[1.5] text-faint mt-0.5">{sub}</p> })}
                </div>
                {link.map(|(href, label)| view! {
                    <A href=href attr:class="h-11 -my-1 flex items-center gap-1 text-xs leading-[1.3] font-medium text-brand-text hover:underline">
                        {label}<Svg html=lucide(lucide::CHEVRON_RIGHT, "size-3") />
                    </A>
                })}
            </div>
            {body}
        </section>
    }
}

fn status_tag(st: &str) -> (&'static str, &'static str) {
    match st { "NEEDS_INPUT" => ("Needs your input", "tag-warning"), "AT_RISK" => ("At risk", "tag-delayed"), _ => ("On track", "tag-done") }
}
fn pct_of(p: &Value) -> i64 { p["pct"].as_i64().unwrap_or(0) }
fn progress(name: &str, pct: i64) -> impl IntoView {
    view! {
        <div class="flex-1 h-1.5 rounded-full bg-surface-2 overflow-hidden" role="progressbar" aria-valuenow=pct aria-valuemin="0" aria-valuemax="100" aria-label=format!("{name} progress")>
            <div class="h-1.5 bg-brand" style=format!("width: {pct}%")></div>
        </div>
    }
}

const SIGNATURE: &str = r#"<path d="m21 17-2.156-1.868A.5.5 0 0 0 18 15.5v.5a1 1 0 0 1-1 1h-2a1 1 0 0 1-1-1c0-2.545-3.991-3.97-8.5-4a1 1 0 0 0 0 5c4.153 0 4.745-11.295 5.708-13.5a2.5 2.5 0 1 1 3.31 3.284"/><path d="M3 21h18"/>"#;
const DASHED: &str = r#"<path d="M10.1 2.182a10 10 0 0 1 3.8 0"/><path d="M13.9 21.818a10 10 0 0 1-3.8 0"/><path d="M17.609 3.721a10 10 0 0 1 2.69 2.7"/><path d="M2.182 13.9a10 10 0 0 1 0-3.8"/><path d="M20.279 17.609a10 10 0 0 1-2.7 2.69"/><path d="M21.818 10.1a10 10 0 0 1 0 3.8"/><path d="M3.721 6.391a10 10 0 0 1 2.7-2.69"/><path d="M6.391 20.279a10 10 0 0 1-2.69-2.7"/>"#;
const MESSAGE_SQ: &str = r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#;
const RECEIPT: &str = r#"<path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z"/><path d="M16 8h-6a2 2 0 1 0 0 4h4a2 2 0 1 1 0 4H8"/><path d="M12 17.5v-11"/>"#;
const DOWNLOAD: &str = r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>"#;

// ───────────── Overview ─────────────

#[component]
fn ClientOverview() -> impl IntoView {
    document().set_title("Overview");
    let (data, error, reload) = load("/api/portal/overview".into());
    // Reports and notes shared with the client (the Shared page's data): the latest few.
    let shared = RwSignal::new(Vec::<(String, String, String)>::new());
    spawn_local(async move {
        if let Ok(v) = api::get::<Value>("/api/shared").await {
            let mut rows: Vec<(String, String, String)> = arr(&v, "reports").iter().map(|r| (format!("/shared/reports/{}", s(r, "id")), s(r, "name"), "Report".to_string())).collect();
            rows.extend(arr(&v, "notes").iter().map(|n| (format!("/shared/notes/{}", s(n, "id")), s(n, "title"), "Note".to_string())));
            rows.truncate(4);
            shared.set(rows);
        }
    });
    wait(data, error, move |o| {
        let now = js_sys::Date::new_0();
        let h = now.get_hours();
        let greeting = if h < 12 { "Good morning" } else if h < 18 { "Good afternoon" } else { "Good evening" };
        let first = s(&o, "name").split_whitespace().next().unwrap_or_default().to_string();
        let date: String = now.to_locale_date_string("en-GB", &js_sys::eval("({ weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })").unwrap_or_default()).into();
        let org = s(&o, "orgName");
        let company = s(&o, "company");
        let waiting = arr(&o, "waiting");
        let to_sign = arr(&o, "toSign");
        let projects = arr(&o, "projects");
        let invoicing = b(&o, "invoicing");
        let inputs = waiting.len() + to_sign.len();
        let inv = o["invoices"].clone();
        let open = arr(&inv, "open");
        let updates = arr(&o, "updates");
        let needs = view! {
            <ul class="divide-y divide-line">
                {(inputs == 0).then(|| view! { <li class="text-sm text-muted">"You're all caught up."</li> })}
                {waiting.into_iter().map(|d| view! {
                    <li class="flex flex-wrap items-center gap-3 py-3 first:pt-0 last:pb-0">
                        <Svg html=lucide(DASHED, "size-4 shrink-0 text-warning") />
                        <span class="flex-1 min-w-[180px]">
                            <span class="block text-sm leading-[1.5] font-semibold">{s(&d, "title")}</span>
                            <span class="block text-xs leading-[1.5] text-faint mt-0.5">{s(&d, "sub")}</span>
                        </span>
                        <DeliverableActions id=s(&d, "id") title=s(&d, "title") reload=reload />
                    </li>
                }).collect_view()}
                {to_sign.iter().map(|c| view! {
                    <li class="flex flex-wrap items-center gap-3 py-3 first:pt-0 last:pb-0">
                        <Svg html=lucide(SIGNATURE, "size-4 shrink-0 text-brand-text") />
                        <span class="flex-1 min-w-[180px]">
                            <span class="block text-sm leading-[1.5] font-semibold">{s(c, "title")}</span>
                            <span class="block text-xs leading-[1.5] text-faint mt-0.5">{s(c, "sub")}</span>
                        </span>
                        <a href=s(c, "href") class="btn-primary btn-sm shrink-0">"Review & sign"</a>
                    </li>
                }).collect_view()}
            </ul>
        }.into_any();
        let proj_body = if projects.is_empty() { view! { <p class="text-sm text-muted">"No boards are shared with you yet."</p> }.into_any() } else { view! {
            <ul class="flex flex-col gap-4">
                {projects.iter().map(|p| { let (label, tag) = status_tag(&s(p, "status")); let name = s(p, "name"); let bar = progress(&name, pct_of(p)); let pct = p["pct"].as_i64().unwrap_or(0); view! {
                    <li class="flex flex-col gap-2 min-w-0">
                        <div class="flex items-center gap-2 min-w-0">
                            <A href=format!("/boards/{}", s(p, "id")) attr:class="flex-1 min-w-0 text-sm leading-[1.5] font-semibold truncate hover:underline">{name.clone()}</A>
                            <span class=format!("{tag} font-medium leading-[1.3] shrink-0")>{label}</span>
                        </div>
                        <div class="flex items-center gap-3">
                            {bar}
                            <span class="text-xs font-medium leading-[1.3] tabular-nums w-9 text-right">{format!("{pct}%")}</span>
                        </div>
                        <p class="text-xs leading-[1.5] text-faint">{[Some(format!("{} of {} done", p["done"], p["total"])), p["milestone"].as_str().map(String::from)].into_iter().flatten().collect::<Vec<_>>().join(" · ")}</p>
                    </li>
                }}).collect_view()}
            </ul>
        }.into_any() };
        let n = projects.len();
        let inv_body = view! {
            <p class="flex items-baseline gap-2 whitespace-nowrap">
                <span class="text-[32px] leading-[1.2] font-bold tracking-[-0.32px] tabular-nums">{s(&inv, "due")}</span>
                <span class="text-sm leading-[1.5] text-muted">"due now, inc VAT"</span>
            </p>
            {(!open.is_empty()).then(|| view! {
                <ul class="mt-4 divide-y divide-line">
                    {open.iter().map(|r| view! {
                        <li class="flex items-center gap-3 py-2.5 first:pt-0 last:pb-0">
                            <Svg html=lucide(RECEIPT, "size-4 shrink-0 text-subtle") />
                            <span class="flex-1 min-w-0 text-sm leading-[1.5] truncate tabular-nums">{s(r, "label")}</span>
                            <span class=format!("{} shrink-0", s(r, "tag"))>{s(r, "status")}</span>
                        </li>
                    }).collect_view()}
                </ul>
            })}
        }.into_any();
        let count = inv["count"].as_u64().unwrap_or(0);
        // Signing itself is under Needs your input: this card only sums up.
        let sign_body = if to_sign.is_empty() { view! { <p class="text-sm text-muted">"Signed contracts and their sealed PDFs are in Contracts."</p> }.into_any() } else { view! {
            <p class="text-sm leading-[1.5] text-muted">{format!("{} waiting for your signature under Needs your input. Signed contracts and their sealed PDFs are in Contracts.", if to_sign.len() == 1 { "1 contract is".to_string() } else { format!("{} contracts are", to_sign.len()) })}</p>
        }.into_any() };
        let co = company.trim_end_matches('.').to_string();
        view! {
            <div class="page space-y-8">
                {header(format!("{greeting}, {first}"), format!("{date} · {org} with {co}"))}
                {card("Needs your input".into(), if inputs > 0 { format!("{inputs} item{}", if inputs == 1 { "" } else { "s" }) } else { "Nothing waiting for you".into() }, None, "", needs)}
                <div class=if invoicing { "grid gap-4 row-stretch lg:grid-cols-3" } else { "grid gap-4 row-stretch" }>
                    {card("Projects".into(), format!("{n} board{} shared with {org}", if n == 1 { "" } else { "s" }), Some(("/boards", "Boards")), if invoicing { "h-full lg:col-span-2" } else { "h-full" }, proj_body)}
                    {invoicing.then(|| card("Invoices".into(), if count > 0 { format!("{count} open") } else { "Nothing due".into() }, Some(("/invoices", "All invoices")), "h-full", inv_body))}
                </div>
                <div class=move || if shared.with(|r| r.is_empty()) { "grid gap-4 row-stretch" } else { "grid gap-4 row-stretch lg:grid-cols-2" }>
                    {card("Contracts".into(), if to_sign.is_empty() { "Nothing to sign".into() } else { format!("{} to sign", to_sign.len()) }, Some(("/contracts", "Contracts")), "h-full", sign_body)}
                    {let org = org.clone(); move || (!shared.with(|r| r.is_empty())).then(|| card("Recently shared".into(), format!("Notes and reports shared with {org}"), Some(("/shared", "All shared")), "h-full", view! {
                        <ul class="divide-y divide-line">
                            {shared.get().into_iter().map(|(href, title, kind)| view! {
                                <li class="flex items-center gap-3 py-2.5 first:pt-0 last:pb-0">
                                    <A href=href attr:class="flex-1 min-w-0 text-sm leading-[1.5] truncate hover:underline">{title}</A>
                                    <span class="text-xs leading-[1.5] text-muted shrink-0">{kind}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    }.into_any()))}
                </div>
                {(!updates.is_empty()).then(|| card("Updates".into(), format!("From {co}"), None, "", view! {
                    <ul class="divide-y divide-line">
                        {updates.iter().map(|u| view! {
                            <li class="py-2.5 first:pt-0 last:pb-0">
                                <p class="text-sm leading-[1.5] whitespace-pre-wrap break-words">{s(u, "body")}</p>
                                <p class="text-xs leading-[1.5] text-faint mt-0.5">{s(u, "at")}</p>
                            </li>
                        }).collect_view()}
                    </ul>
                }.into_any()))}
            </div>
        }.into_any()
    })
}

/// Approve / Request changes for one deliverable waiting for the client.
#[component]
fn DeliverableActions(id: String, title: String, reload: Callback<()>) -> impl IntoView {
    let pending = RwSignal::new(false);
    let asking = RwSignal::new(false);
    let confirming = RwSignal::new(false);
    let note = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let id = StoredValue::new(id);
    let run = move |path: &'static str, body: Value, done: bool| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/portal/tasks/{}/{path}", id.get_value()), &body).await {
                Ok(v) => { error.try_set(None); if done { asking.try_set(false); note.try_set(String::new()); } if let Some(m) = v["ok"].as_str() { crate::clients::toasts().success(m.to_string()); } reload.run(()); }
                Err(e) => { error.try_set(Some(e.error)); }
            }
            pending.try_set(false);
        });
    };
    let desc = format!("Tell the team what should change in “{title}”. They’ll see your note on the task.");
    let approve_desc = format!("The team will be told you accept “{title}”.");
    view! {
        <div class="flex flex-wrap items-center gap-2">
            <button class="btn-ghost btn-sm" disabled=move || pending.get() on:click=move |_| { error.set(None); asking.set(true); }>"Request changes"</button>
            <button class="btn-primary btn-sm" disabled=move || pending.get() on:click=move |_| { error.set(None); confirming.set(true); }>"Approve"</button>
            {move || (!asking.get()).then(|| error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })).flatten()}
        </div>
        {move || confirming.get().then(|| { let d = approve_desc.clone(); view! {
            <Modal title="Approve this deliverable?".to_string() description=d close=Callback::new(move |_| confirming.set(false))>
                {move || error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                <div class="flex justify-end gap-3">
                    <button type="button" class="btn-ghost btn-sm" on:click=move |_| confirming.set(false)>"Cancel"</button>
                    <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() on:click=move |_| { confirming.set(false); run("approve", json!({}), false); }>"Approve"</button>
                </div>
            </Modal>
        }})}
        {move || asking.get().then(|| { let desc = desc.clone(); view! {
            <Modal title="Request changes".to_string() description=desc close=Callback::new(move |_| asking.set(false))>
                <form class="space-y-4" on:submit=move |e| { e.prevent_default(); run("changes", json!({ "note": note.get_untracked() }), true); }>
                    <div>
                        <label for="note-changes" class="label">"What should change?"</label>
                        <textarea id="note-changes" class="input min-h-28 py-2" maxlength="1000" required prop:value=note on:input=move |e| note.set(event_target_value(&e))></textarea>
                    </div>
                    {move || error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                    <div class="flex justify-end gap-3">
                        <button type="button" class="btn-ghost btn-sm" on:click=move |_| asking.set(false)>"Cancel"</button>
                        <button class="btn-primary btn-sm" disabled=move || pending.get() || note.with(|n| n.trim().chars().count() < 3)>"Send to the team"</button>
                    </div>
                </form>
            </Modal>
        }})}
    }
}

// ───────────── Boards ─────────────

#[component]
fn ClientBoardsHome() -> impl IntoView {
    document().set_title("Boards");
    let (data, error, _) = load("/api/portal/boards".into());
    wait(data, error, move |d| {
        let company = s(&d, "company");
        let cards = arr(&d, "cards");
        let sub = format!("Projects you’re part of with {}.", company.trim_end_matches('.'));
        let body = if cards.is_empty() { view! {
            <section class="card px-6 pt-5 pb-6 flex flex-col items-center gap-2.5 text-center">
                <span class="size-14 rounded-full bg-brand-subtle grid place-items-center mt-6"><Svg html=lucide(lucide::KANBAN, "size-6 text-brand-text") /></span>
                <h3 class="text-base leading-[1.4] font-semibold text-fg">"No boards yet"</h3>
                <p class="text-xs leading-[1.5] text-muted max-w-[420px] pb-2">"No boards are shared with you yet. Your project contact will add you to them here."</p>
            </section>
        }.into_any() } else { view! {
            <div class="grid gap-4 md:grid-cols-2">
                {cards.iter().map(|p| { let (label, tag) = status_tag(&s(p, "status")); let name = s(p, "name"); let pct = p["pct"].as_i64().unwrap_or(0); let total = p["total"].as_i64().unwrap_or(0);
                    let team: Vec<String> = p["team"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    let team_photos: Vec<Option<String>> = p["teamPhotos"].as_array().map(|a| a.iter().map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    view! {
                    <section class="card p-6 flex flex-col gap-4 min-w-0" aria-label=name.clone()>
                        <div class="flex items-center gap-2">
                            <span class="size-2.5 rounded-[3px] bg-brand shrink-0" aria-hidden="true"></span>
                            <h2 class="flex-1 min-w-0 text-base font-semibold leading-[1.4] truncate">{name.clone()}</h2>
                            <span class=format!("{tag} font-medium leading-[1.3] shrink-0")>{label}</span>
                        </div>
                        {p["milestone"].as_str().map(|m| view! { <p class="text-xs leading-[1.5] text-muted">{m.to_string()}</p> })}
                        <div class="flex items-center gap-3">{progress(&name, pct)}<span class="text-xs font-medium leading-[1.3] tabular-nums">{format!("{pct}%")}</span></div>
                        <p class="text-xs leading-[1.5] text-muted">{format!("{} of {total} deliverable{} done", p["done"], if total == 1 { "" } else { "s" })}</p>
                        {p["next"].as_str().map(|x| view! { <p class="text-xs leading-[1.5]">{format!("Next: {x}")}</p> })}
                        <div class="flex items-center gap-2">
                            {(!team.is_empty()).then(|| view! {
                                <div class="flex items-center gap-1">{team.iter().enumerate().map(|(i, t)| view! { <Avatar name=t.clone() size=24 photo=team_photos.get(i).cloned().flatten() /> }).collect_view()}</div>
                                <p class="text-xs leading-[1.5] text-faint truncate">{format!("{company} team")}</p>
                            })}
                            <div class="flex-1"></div>
                            <A href=format!("/boards/{}", s(p, "id")) attr:class="btn-secondary btn-sm shrink-0">"Open board"</A>
                        </div>
                    </section>
                }}).collect_view()}
            </div>
        }.into_any() };
        view! { <div class="page space-y-8">{header("Boards".into(), sub)}{body}</div> }.into_any()
    })
}

fn priority_style(p: &str) -> &'static str {
    match p { "LOW" => "bg-new-bg text-muted", "HIGH" => "bg-warning-bg text-warning", "URGENT" => "bg-delayed-bg text-delayed", _ => "bg-progress-bg text-progress" }
}

/// "Due today" / "Due tomorrow" / "Due Fri" / "Due 3 Jan", or how many days overdue.
fn due_text(iso: &str) -> (String, bool) {
    let d = js_sys::Date::new(&format!("{iso}T00:00:00").into());
    let t = js_sys::Date::new_0();
    let today = js_sys::Date::new_with_year_month_day(t.get_full_year(), t.get_month() as i32, t.get_date() as i32);
    let days = ((d.get_time() - today.get_time()) / 86_400_000.0).round() as i64;
    if days < 0 { let n = -days; return (format!("{n} day{} overdue", if n == 1 { "" } else { "s" }), true); }
    let txt = match days {
        0 => "Due today".to_string(),
        1 => "Due tomorrow".to_string(),
        2..=6 => format!("Due {}", ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][d.get_day() as usize]),
        _ => format!("Due {} {}", d.get_date(), ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.get_month() as usize]),
    };
    (txt, false)
}
fn d_mmm_y(iso: &str) -> String {
    let p: Vec<&str> = iso.split('-').collect();
    if p.len() != 3 { return iso.to_string(); }
    let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].get(p[1].parse::<usize>().unwrap_or(1).saturating_sub(1)).copied().unwrap_or("");
    format!("{} {m} {}", p[2].trim_start_matches('0'), p[0])
}

#[component]
fn ClientBoardView() -> impl IntoView {
    let params = use_params_map();
    let query = use_query_map();
    let navigate = use_navigate();
    let data = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    Effect::new(move |_| {
        let id = params.with(|p| p.get("id").unwrap_or_default());
        tick.track();
        spawn_local(async move {
            match api::get::<Value>(&format!("/api/portal/boards/{id}")).await {
                Ok(v) => { document().set_title(&s(&v, "name")); error.try_set(None); data.try_set(Some(v)); }
                Err(e) if e.signed_out() => {}
                Err(_) => { error.try_set(Some("This page could not be found.".into())); }
            }
        });
    });
    // Live (ClientBoardView's board:changed): the team's changes show at once.
    Effect::new(move |_| crate::live::join(format!("board:{}", params.with(|p| p.get("id").unwrap_or_default()))));
    let live_reload = crate::live::debounced(move || { tick.try_update(|n| *n += 1); });
    crate::live::on(move |name, _| if name == "board:changed" || name == "connect" { live_reload() });
    let view_kind = Memo::new(move |_| query.with(|q| q.get("view").filter(|v| v == "table").unwrap_or_else(|| "kanban".into())));
    let open_task = Memo::new(move |_| query.with(|q| q.get("task")));
    let filter = RwSignal::new(String::new());
    let set_param = {
        let navigate = navigate.clone();
        Callback::new(move |(k, v): (&'static str, Option<String>)| {
            let mut pairs: Vec<(String, String)> = query.with_untracked(|q| ["view", "task"].iter().filter_map(|key| q.get(key).map(|val| (key.to_string(), val))).collect());
            pairs.retain(|(key, _)| key != k);
            if let Some(v) = v { pairs.push((k.to_string(), v)); }
            let path = window().location().pathname().unwrap_or_default();
            let qs = pairs.iter().map(|(a, b)| format!("{a}={}", js_sys::encode_uri_component(b))).collect::<Vec<_>>().join("&");
            navigate(&if qs.is_empty() { path } else { format!("{path}?{qs}") }, leptos_router::NavigateOptions { replace: true, scroll: false, ..Default::default() });
        })
    };
    let open = Callback::new(move |id: Option<String>| set_param.run(("task", id)));
    view! {
        {move || match (data.get(), error.get()) {
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e}</p></div> }.into_any(),
            (None, None) => view! { <crate::ui::SkelPage kind="list" /> }.into_any(),
            (Some(bd), None) => {
                let subs = arr(&bd, "subBoards");
                let bid = s(&bd, "id");
                let columns = arr(&bd, "columns");
                let cols2 = columns.clone();
                view! {
                    <div class="h-full flex flex-col">
                        <div class="shrink-0 px-4 md:px-8 pt-6 pb-4 flex flex-wrap items-start gap-3">
                            <div class="mr-auto min-w-0"><h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] truncate">{s(&bd, "name")}</h1></div>
                            <span class="tag-progress font-medium leading-[1.3]" title="You can open tasks and comment. The team updates tasks.">"View and comment"</span>
                            <div class="relative">
                                <Svg html=lucide(lucide::SEARCH, "size-4 absolute left-3 top-1/2 -translate-y-1/2 text-subtle") />
                                <input class="h-control w-[200px] rounded-full border border-hover bg-surface-2 pl-9 pr-3 text-sm placeholder:text-faint outline-none focus:border-focus focus:ring-2 focus:ring-focus/25"
                                    placeholder="Filter tasks" aria-label="Filter tasks" prop:value=filter on:input=move |e| filter.set(event_target_value(&e)) />
                            </div>
                            <div class="seg" role="radiogroup" aria-label="View">
                                {[("kanban", "Board"), ("table", "Table")].into_iter().map(|(k, l)| view! {
                                    <button role="radio" aria-checked=move || (view_kind.get() == k).to_string() on:click=move |_| set_param.run(("view", (k == "table").then(|| k.to_string())))
                                        class=move || if view_kind.get() == k { "seg-item seg-on" } else { "seg-item text-fg" }>{l}</button>
                                }).collect_view()}
                            </div>
                        </div>
                        {(!subs.is_empty()).then(move || view! {
                            <nav aria-label="Boards" class="shrink-0 px-4 md:px-8 pb-2 flex items-center gap-3 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
                                {subs.into_iter().map(|sb| { let (sid, sname, scolor) = (s(&sb, "id"), s(&sb, "name"), s(&sb, "color")); let on = sid == bid; view! {
                                    <A href=format!("/boards/{sid}") attr:aria-current=on.then_some("page")
                                        attr:class=format!("h-11 md:h-10 shrink-0 inline-flex items-center gap-2 px-4 rounded-full border text-sm font-semibold whitespace-nowrap {}", if on { "border-brand bg-progress-bg text-fg" } else { "border-line bg-surface-2 text-muted hover:text-fg" })>
                                        <span class="size-2 rounded-full shrink-0" style=format!("background: {scolor}") aria-hidden="true"></span>{sname}
                                    </A>
                                }}).collect_view()}
                            </nav>
                        })}
                        {move || {
                            let q = filter.get().trim().to_lowercase();
                            let keep = move |t: &Value| q.is_empty() || s(t, "title").to_lowercase().contains(&q) || s(t, "labels").to_lowercase().contains(&q);
                            let active = open_task.get();
                            if view_kind.get() == "kanban" { view! {
                                <div class="flex-1 overflow-x-auto">
                                    <div class="flex gap-4 p-4 md:p-6 items-start min-h-full">
                                        {columns.iter().map(|col| { let tasks: Vec<Value> = arr(col, "tasks").into_iter().filter(|t| keep(t)).collect(); let n = tasks.len(); view! {
                                            <section aria-label=format!("{} column", s(col, "name")) class="w-[85vw] sm:w-72 shrink-0 rounded-xl bg-surface flex flex-col gap-2 pt-3 pb-2 px-2 max-h-[calc(100dvh-14rem)]">
                                                <div class="flex items-center gap-2 px-1 h-6">
                                                    <span class="size-2.5 rounded-full shrink-0" style=format!("background: {}", s(col, "color")) aria-hidden="true"></span>
                                                    <h2 class="flex-1 min-w-0 truncate font-semibold text-sm leading-[1.5]">{s(col, "name")}</h2>
                                                    <span class="text-xs leading-[1.5] text-muted tabular-nums rounded-full bg-hover px-1.5" title=format!("{n} tasks")>{n}</span>
                                                </div>
                                                <ul class="flex-1 overflow-y-auto space-y-2 min-h-12">
                                                    {tasks.iter().map(|t| view! { <li>{task_card(t, active.as_deref() == Some(s(t, "id").as_str()), open)}</li> }).collect_view()}
                                                    {(n == 0).then(|| view! { <li class="text-xs text-faint text-center py-6 border border-dashed border-line rounded-lg">"No tasks"</li> })}
                                                </ul>
                                            </section>
                                        }}).collect_view()}
                                    </div>
                                </div>
                            }.into_any() } else { view! {
                                <div class="flex-1 overflow-auto p-4 md:p-6">
                                    <table class="w-full min-w-[640px] text-sm">
                                        <thead><tr class="text-left">{["Task", "Status", "Priority", "Due", "Assignee"].into_iter().map(|h| view! { <th scope="col" class="th-cell">{h}</th> }).collect_view()}</tr></thead>
                                        <tbody>
                                            {cols2.iter().flat_map(|c| arr(c, "tasks").into_iter().filter(|t| keep(t)).map(|t| (s(c, "name"), t)).collect::<Vec<_>>()).map(|(cname, t)| { let id = s(&t, "id"); let id2 = id.clone(); view! {
                                                <tr class="border-t border-line hover:bg-surface cursor-pointer" on:click=move |_| open.run(Some(id.clone()))>
                                                    <td class="py-2.5 pr-3"><button class="text-left font-semibold hover:underline" on:click=move |e| { e.stop_propagation(); open.run(Some(id2.clone())); }>{s(&t, "title")}</button></td>
                                                    <td class="py-2.5 pr-3"><span class=if b(&t, "done") { "tag-done" } else { "tag-progress" }>{cname}</span></td>
                                                    <td class="py-2.5 pr-3"><span class=format!("rounded-full px-2 py-0.5 text-xs leading-[1.3] font-medium {}", priority_style(&s(&t, "priority")))>{s(&t, "priority").to_lowercase()}</span></td>
                                                    <td class="py-2.5 pr-3 text-muted whitespace-nowrap">{match t["due"].as_str() { Some(d) => d_mmm_y(d).into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                                                    <td class="py-2.5">{match t["assignee"].as_str() { Some(a) => view! { <span class="flex items-center gap-2"><Avatar name=a.to_string() size=24 photo=t["assigneePhoto"].as_str().map(String::from) />{a.to_string()}</span> }.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                                                </tr>
                                            }}).collect_view()}
                                        </tbody>
                                    </table>
                                </div>
                            }.into_any() }
                        }}
                        {move || open_task.get().map(|t| view! { <ClientTaskDrawer task_id=t close=Callback::new(move |_| open.run(None)) changed=Callback::new(move |_| tick.update(|x| *x += 1)) /> })}
                    </div>
                }.into_any()
            }
        }}
    }
}

fn task_card(t: &Value, active: bool, open: Callback<Option<String>>) -> impl IntoView {
    let id = s(t, "id");
    let title = s(t, "title");
    let done = b(t, "done");
    let labels: Vec<String> = s(t, "labels").split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let due = t["due"].as_str().filter(|_| !done).map(due_text);
    let sub = t["sub"].clone();
    view! {
        <button type="button" on:click=move |_| open.run(Some(id.clone())) aria-label=format!("Open task {title}")
            class=format!("w-full text-left rounded p-3 flex flex-col gap-2 transition-colors {}", if active { "border selected" } else { "border border-hover bg-surface-2 hover:border-line-strong" })>
            {(!labels.is_empty() || due.is_some()).then(|| view! {
                <span class="flex flex-wrap items-center gap-1 min-w-0">
                    {labels.iter().map(|l| view! { <span title=l.clone() class="max-w-full truncate rounded-full bg-progress-bg text-brand-soft px-2 py-0.5 text-xs leading-[1.3] font-medium whitespace-nowrap">{l.clone()}</span> }).collect_view()}
                    {due.clone().map(|(txt, late)| view! { <span class=format!("shrink-0 rounded-[10px] px-2 py-0.5 text-xs leading-[1.5] whitespace-nowrap {}", if late { "bg-delayed-bg text-delayed" } else { "bg-warning-bg text-warning" })>{txt}</span> })}
                </span>
            })}
            {(!sub.is_null()).then(|| view! { <span class="flex items-center gap-1.5 text-xs leading-[1.5] text-muted min-w-0"><span class="size-2 rounded-full shrink-0" style=format!("background: {}", s(&sub, "color")) aria-hidden="true"></span><span class="truncate">{s(&sub, "name")}</span></span> })}
            <span class="text-sm leading-[1.5] font-semibold text-fg">{s(t, "title")}</span>
            {b(t, "waiting").then(|| view! { <span class="tag-warning self-start font-medium leading-[1.3]">"Waiting for your approval"</span> })}
            <span class="flex items-center gap-2 text-xs leading-[1.5] text-muted whitespace-nowrap">
                <span class=format!("rounded-full px-2 py-0.5 text-xs leading-[1.3] font-medium {}", priority_style(&s(t, "priority")))>{s(t, "priority").to_lowercase()}</span>
                {(t["checkTotal"].as_i64().unwrap_or(0) > 0).then(|| view! { <span class="flex items-center gap-1"><Svg html=lucide(lucide::CHECK, "size-3 text-subtle") />{format!("{}/{}", t["checkDone"], t["checkTotal"])}</span> })}
                <span class="flex items-center gap-1"><Svg html=lucide(MESSAGE_SQ, "size-3 text-subtle") />{t["comments"].as_i64().unwrap_or(0)}</span>
                {t["assignee"].as_str().map(|a| view! { <span class="ml-auto"><Avatar name=a.to_string() size=24 photo=t["assigneePhoto"].as_str().map(String::from) /></span> })}
            </span>
        </button>
    }
}

fn file_size(n: i64) -> String { if n < 1_048_576 { format!("{} KB", ((n as f64 / 1024.0).round() as i64).max(1)) } else { format!("{:.1} MB", n as f64 / 1_048_576.0) } }
fn ago(iso: &str) -> String {
    let t = js_sys::Date::new(&iso.into()).get_time();
    let secs = ((js_sys::Date::now() - t) / 1000.0).max(0.0) as i64;
    let (n, unit) = if secs < 60 { (secs, "second") } else if secs < 3600 { (secs / 60, "minute") } else if secs < 86_400 { (secs / 3600, "hour") } else if secs < 2_592_000 { (secs / 86_400, "day") } else if secs < 31_536_000 { (secs / 2_592_000, "month") } else { (secs / 31_536_000, "year") };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// Read-only task details plus the comment thread (the only thing a client writes).
#[component]
fn ClientTaskDrawer(task_id: String, close: Callback<()>, changed: Callback<()>) -> impl IntoView {
    let task = RwSignal::new(None::<Option<Value>>);
    let body = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let tid = StoredValue::new(task_id.clone());
    let load = move || {
        let Some(task_id) = tid.try_get_value() else { return };
        spawn_local(async move {
            let r = api::get::<Value>(&format!("/api/portal/tasks/{task_id}")).await;
            task.try_set(Some(r.ok()));
        });
    };
    load();
    let live_load = crate::live::debounced(move || crate::live::when_not_typing("aside[role=dialog]", load));
    crate::live::on(move |name, _| if name == "board:changed" || name == "connect" { live_load() });
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { close.run(()) });
    on_cleanup(move || esc.remove());
    let send = move || {
        let text = body.get_untracked().trim().to_string();
        if text.is_empty() || pending.get_untracked() { return; }
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/portal/tasks/{}/comments", tid.get_value()), &json!({ "body": text })).await {
                Ok(v) => { error.try_set(None); body.try_set(String::new()); task.try_update(|t| if let Some(Some(t)) = t { t["comments"] = v["comments"].clone(); }); changed.run(()); }
                Err(e) => { error.try_set(Some(e.error)); }
            }
            pending.try_set(false);
        });
    };
    view! {
        // The same centred dialog as the staff task (task.rs), without motion.
        <div class="fixed inset-0 z-50 grid place-items-center bg-black/60 p-4 max-md:p-0" on:click=move |_| close.run(())>
            <aside tabindex="-1" role="dialog" aria-modal="true" aria-label=move || task.get().flatten().map(|t| s(&t, "title")).unwrap_or_else(|| "Task".into())
                class="w-full max-w-[980px] h-[min(760px,calc(100dvh-32px))] max-md:h-full rounded-[28px] max-md:rounded-none overflow-hidden bg-surface shadow-2xl flex flex-col outline-none" on:click=|e| e.stop_propagation()>
                <div class="h-14 shrink-0 px-6 flex items-center gap-3 border-b border-line">
                    <p class="flex-1 min-w-0 truncate text-xs leading-[1.5] text-muted">{move || task.get().flatten().map(|t| format!("{} · created by {}", s(&t, "status"), s(&t, "createdBy"))).unwrap_or_default()}</p>
                    <button class="size-11 grid place-items-center rounded-full hover:bg-surface-2" on:click=move |_| close.run(()) aria-label="Close task">
                        <span class="size-3.5 rounded-full bg-fg text-surface grid place-items-center"><Svg html=ui::lucide_w(lucide::X, "size-2.5", 3.0) /></span>
                    </button>
                </div>
                {move || match task.get() {
                    None => view! { <div class="p-6"></div> }.into_any(),
                    Some(None) => view! { <p class="p-6 text-sm text-muted">"This task isn’t available. It may have been moved or isn’t shared with you."</p> }.into_any(),
                    Some(Some(t)) => {
                        let labels = s(&t, "labels").split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
                        let checklist = arr(&t, "checklist");
                        let done = checklist.iter().filter(|c| b(c, "done")).count();
                        let comments = arr(&t, "comments");
                        let pr = s(&t, "priority");
                        let field = |label: &'static str, wide: bool, v: AnyView| view! { <div class=format!("flex flex-col gap-1.5 min-w-0 {}", if wide { "col-span-2" } else { "" })><dt class="text-xs leading-[1.5] text-muted">{label}</dt><dd>{v}</dd></div> };
                        let dash = || view! { <span class="text-faint">"—"</span> }.into_any();
                        view! {
                            <div class="flex-1 min-h-0 flex flex-col md:flex-row">
                                <div class="flex-1 min-w-0 overflow-y-auto p-6 flex flex-col gap-6">
                                    <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">{s(&t, "title")}</h2>
                                    {if b(&t, "waiting") { view! {
                                        <div class="rounded-lg bg-warning-bg px-3 py-3 flex flex-wrap items-center gap-3">
                                            <p class="flex-1 min-w-[180px] text-sm leading-[1.5] font-medium text-warning">"Ready for your approval"</p>
                                            <DeliverableActions id=tid.get_value() title=s(&t, "title") reload=Callback::new(move |_| { load(); changed.run(()); }) />
                                        </div>
                                    }.into_any() } else { view! {
                                        <p class="rounded-lg bg-progress-bg px-3 py-2 text-xs leading-[1.5] text-brand-soft">"The team updates this task. You can read it and add comments."</p>
                                    }.into_any() }}
                                    <dl class="grid grid-cols-2 gap-x-6 gap-y-5 text-sm leading-[1.5]">
                                        {field("Status", false, s(&t, "status").into_any())}
                                        {field("Assignee", false, match t["assignee"].as_str() { Some(a) => view! { <span class="flex items-center gap-2"><Avatar name=a.to_string() size=24 photo=t["assigneePhoto"].as_str().map(String::from) />{a.to_string()}</span> }.into_any(), None => dash() })}
                                        {field("Priority", false, format!("{}{}", &pr.get(..1).unwrap_or(""), pr.get(1..).unwrap_or("").to_lowercase()).into_any())}
                                        {field("Due date", false, match t["due"].as_str() { Some(d) => d_mmm_y(d).into_any(), None => dash() })}
                                        {field("Labels", true, if labels.is_empty() { dash() } else { labels.join(", ").into_any() })}
                                        {t["clientNote"].as_str().filter(|n| !n.is_empty()).map(|n| field("Delivered", true, n.to_string().into_any()))}
                                        {field("Description", true, match t["description"].as_str().filter(|d| !d.is_empty()) { Some(d) => view! { <span class="whitespace-pre-wrap">{d.to_string()}</span> }.into_any(), None => dash() })}
                                    </dl>
                                    {(!checklist.is_empty()).then(|| view! {
                                        <section aria-labelledby="client-checklist" class="flex flex-col gap-3">
                                            <h3 id="client-checklist" class="text-base font-semibold leading-[1.4]">"Checklist "<span class="text-sm font-normal text-muted">{format!("({done}/{})", checklist.len())}</span></h3>
                                            <ul class="flex flex-col gap-3">
                                                {checklist.iter().map(|c| { let d = b(c, "done"); view! {
                                                    <li class="flex items-center gap-2 text-sm leading-[1.5]">
                                                        <span aria-hidden="true" class=format!("size-3.5 rounded-full border-2 shrink-0 {}", if d { "border-focus" } else { "border-line-strong" })></span>
                                                        <span class=if d { "line-through text-muted" } else { "" }>{s(c, "text")}</span>
                                                        <span class="sr-only">{if d { "(done)" } else { "(not done)" }}</span>
                                                    </li>
                                                }}).collect_view()}
                                            </ul>
                                        </section>
                                    })}
                                </div>
                                <section aria-label="Comments" class="w-full md:w-[360px] shrink-0 border-t md:border-t-0 md:border-l border-line bg-ink/30 flex flex-col min-h-0">
                                    <h3 class="px-5 pt-5 pb-3 text-sm font-semibold leading-[1.5] flex items-center gap-2">"Comments "<span class="rounded-full bg-brand px-1.5 text-xs leading-[1.5] font-normal text-white">{comments.len()}</span></h3>
                                    <ol class="flex-1 overflow-y-auto px-5 pb-4 flex flex-col gap-4">
                                        {comments.is_empty().then(|| view! { <li class="text-xs leading-[1.5] text-muted">"No comments yet. Ask the team a question or leave feedback."</li> })}
                                        {comments.iter().map(|c| { let a = c["author"].clone(); let files = arr(c, "files"); view! {
                                            <li class="flex gap-2">
                                                <Avatar name=s(&a, "name") size=24 photo=a["photo"].as_str().map(String::from) />
                                                <div class="min-w-0 flex-1">
                                                    <p class="text-xs leading-[1.5]"><span class="font-semibold">{if b(&a, "you") { "You".to_string() } else { s(&a, "name") }}</span>" "<time datetime=s(c, "at") class="text-muted">{ago(&s(c, "at"))}</time></p>
                                                    {(!s(c, "body").is_empty()).then(|| view! { <p class="text-xs leading-[1.5] whitespace-pre-wrap break-words">{s(c, "body")}</p> })}
                                                    {(!files.is_empty()).then(|| view! {
                                                        <ul class="mt-1.5 flex flex-col gap-1" aria-label="Attachments">
                                                            {files.iter().map(|f| view! { <li><a href=format!("{}?download=1", s(f, "href")) download=s(f, "name") title=s(f, "name")
                                                                class="flex items-center gap-2 rounded-lg border border-hover bg-surface-2 px-2.5 py-1.5 text-xs leading-[1.5] hover:border-line-strong">
                                                                <span class="truncate flex-1 min-w-0">{s(f, "name")}</span><span class="text-muted shrink-0">{file_size(f["size"].as_i64().unwrap_or(0))}</span></a></li> }).collect_view()}
                                                        </ul>
                                                    })}
                                                </div>
                                            </li>
                                        }}).collect_view()}
                                    </ol>
                                    <form class="p-4 border-t border-line flex flex-col gap-2" on:submit=move |e| { e.prevent_default(); send(); }>
                                        <label for="client-comment" class="sr-only">"Write a comment"</label>
                                        <textarea id="client-comment" class="input min-h-20 py-2 text-sm" maxlength="5000" placeholder="Write a comment…" prop:value=body
                                            on:input=move |e| body.set(event_target_value(&e)) on:keydown=move |e| if e.key() == "Enter" && !e.shift_key() { e.prevent_default(); send(); }></textarea>
                                        {move || error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                                        <div class="flex items-center gap-2">
                                            <p class="flex-1 text-xs leading-[1.5] text-muted">"Enter to send · Shift + Enter new line"</p>
                                            <button class="btn-primary btn-sm" disabled=move || pending.get() || body.with(|b| b.trim().is_empty())>"Comment"</button>
                                        </div>
                                    </form>
                                </section>
                            </div>
                        }.into_any()
                    }
                }}
            </aside>
        </div>
    }
}

// ───────────── Invoices and contracts ─────────────

#[component]
fn PortalInvoices() -> impl IntoView {
    document().set_title("Invoices");
    let (data, error, _) = load("/api/portal/invoices".into());
    wait(data, error, move |d| {
        let rows = arr(&d, "rows");
        let stat = |label: &'static str, value: String, sub: String, small: bool| view! {
            <div class="card p-6 flex flex-col gap-2 min-w-0">
                <p class="text-xs leading-[1.5] text-muted">{label}</p>
                <p class=if small { "text-base font-semibold leading-[1.4]" } else { "text-2xl font-bold leading-[1.25] tabular-nums" }>{value}</p>
                <p class="text-xs leading-[1.5] text-muted">{sub}</p>
            </div>
        };
        view! {
            <div class="page space-y-8">
                {header("Invoices".into(), s(&d, "intro"))}
                <div class="grid gap-4 md:grid-cols-2">
                    {stat("Due now · inc VAT", s(&d, "due"), s(&d, "dueSub"), false)}
                    {stat("Pay by", "Bank transfer".into(), "Open an invoice for the bank details · reference = invoice number".into(), true)}
                </div>
                <section aria-label="Invoices" class="card px-6 py-2">
                    {if rows.is_empty() { view! { <p class="py-4 text-sm leading-[1.5] text-muted">"No invoices yet."</p> }.into_any() } else { view! {
                        <ul class="flex flex-col">
                            {rows.iter().map(|r| { let id = s(r, "id"); let num = s(r, "number"); view! {
                                <li class="flex flex-wrap items-center gap-4 py-4 border-t border-line first:border-t-0">
                                    <Svg html=lucide(RECEIPT, "size-4 shrink-0 text-subtle") />
                                    <div class="flex-1 min-w-[200px] flex flex-col gap-1 leading-[1.5]">
                                        <span class="text-sm"><A href=format!("/invoices/{id}") attr:class="font-semibold hover:underline">{num.clone()}</A>" · "<span class="tabular-nums">{s(r, "amount")}</span></span>
                                        {(!s(r, "what").is_empty()).then(|| view! { <span class="text-xs text-muted">{s(r, "what")}</span> })}
                                    </div>
                                    <div class="flex items-center gap-2 shrink-0">
                                        <span class=s(r, "tag")>{s(r, "label")}</span>
                                        {let pay = format!("/invoices/{id}"); (!b(r, "paid")).then(move || view! { <A href=pay attr:class="btn-secondary btn-sm">"How to pay"</A> })}
                                        <a href=format!("/api/portal/invoices/{id}/pdf") class="size-11 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-surface-2" aria-label=format!("Download {} (PDF)", s(r, "number")) title="Download PDF">
                                            <Svg html=lucide(DOWNLOAD, "size-4") />
                                        </a>
                                    </div>
                                </li>
                            }}).collect_view()}
                        </ul>
                    }.into_any() }}
                </section>
            </div>
        }.into_any()
    })
}

#[component]
fn ClientContracts() -> impl IntoView {
    document().set_title("Contracts");
    let (data, error, _) = load("/api/portal/contracts".into());
    wait(data, error, move |d| {
        let to_sign = arr(&d, "toSign");
        let rest = arr(&d, "rest");
        let row = |c: &Value, right: AnyView| view! {
            <li class="flex flex-wrap items-center gap-4 py-4 border-t border-line first:border-t-0">
                <Svg html=lucide(SIGNATURE, "size-4 shrink-0 text-brand-text") />
                <div class="flex-1 min-w-[200px] flex flex-col gap-1 leading-[1.5]"><p class="text-sm">{s(c, "title")}</p><p class="text-xs text-muted">{s(c, "sub")}</p></div>
                <div class="flex items-center gap-2 shrink-0">{right}</div>
            </li>
        };
        let section = |title: &'static str, id: &'static str, count: usize, empty: &'static str, items: Vec<AnyView>| view! {
            <section aria-labelledby=id class="card px-6 py-2 flex flex-col">
                <div class="flex items-center gap-2 pt-4 pb-2">
                    <h2 id=id class="text-base font-semibold leading-[1.4]">{title}</h2>
                    {(count > 0).then(|| view! { <span class="tag-new font-medium leading-[1.3]">{count}</span> })}
                </div>
                {if items.is_empty() { view! { <p class="py-4 text-sm leading-[1.5] text-muted">{empty}</p> }.into_any() } else { view! { <ul class="flex flex-col">{items}</ul> }.into_any() }}
            </section>
        };
        let a: Vec<AnyView> = to_sign.iter().map(|c| row(c, view! { <a href=s(c, "signHref") class="btn-primary btn-sm shrink-0">"Review & sign"</a> }.into_any()).into_any()).collect();
        let r: Vec<AnyView> = rest.iter().map(|c| {
            let st = s(c, "status");
            let (tag, label) = match st.as_str() { "SIGNED" => ("tag-done", "Signed"), "WAITING" => ("tag-progress", "Waiting"), _ => ("tag-delayed", "Declined") };
            let pdf = c["pdfHref"].as_str().map(|h| view! { <a href=h.to_string() class="size-11 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-surface-2" aria-label=format!("Download {} (sealed PDF)", s(c, "title")) title="Download sealed PDF"><Svg html=lucide(DOWNLOAD, "size-4") /></a> });
            row(c, view! { <span class=tag>{label}</span>{pdf} }.into_any()).into_any()
        }).collect();
        let n = a.len();
        view! {
            <div class="page space-y-8">
                {header("Contracts".into(), s(&d, "intro"))}
                {section("To sign", "client-contracts-to-sign", n, "Nothing to sign right now.", a)}
                {section("Other contracts", "client-contracts-signed", 0, "No other contracts yet.", r)}
            </div>
        }.into_any()
    })
}

/// On /login: a client whose session is still good goes back to the portal (a staff page they opened answered 401,
/// because staff routes treat client accounts as signed out). Doesn't redirect on 401 itself.
pub fn bounce_signed_in_client() {
    spawn_local(async move {
        let Ok(r) = gloo_net::http::Request::get("/api/me").send().await else { return };
        if r.status() != 200 { return; }
        if let Ok(v) = r.json::<Value>().await { if v["role"] == "CLIENT" { let _ = window().location().replace("/dashboard"); } }
    });
}
