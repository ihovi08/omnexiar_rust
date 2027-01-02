//! People → Clients (src/app/(app)/team/clients/page.tsx, components/finance/ClientsTab.tsx, ClientsClient.tsx,
//! ClientList.tsx, ClientMenu.tsx, components/portal/ClientsAdmin.tsx and ApprovalDialog.tsx). Desktop layout; the
//! phone variants aren't ported. Owners and Finance get the full client record, managers the portal view.
use crate::finance_math::{money, money_cents, money_problem};
use crate::projects::Modal;
use crate::{api, ui::{self, lucide, Confirm, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::{json, Value};

pub(crate) fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
pub(crate) fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }
pub(crate) fn arr(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }
fn initials(n: &str) -> String { crate::initials(n) }

const TEXT_BTN: &str = "self-start inline-flex items-center min-h-11 -my-2.5 text-sm font-semibold text-brand-text hover:underline";
const BACK: &str = "self-start inline-flex items-center gap-1.5 min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline";
const ARROW_LEFT: &str = r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#;
const BUILDING: &str = r#"<rect width="16" height="20" x="4" y="2" rx="2" ry="2"/><path d="M9 22v-4h6v4"/><path d="M8 6h.01"/><path d="M16 6h.01"/><path d="M12 6h.01"/><path d="M12 10h.01"/><path d="M12 14h.01"/><path d="M16 10h.01"/><path d="M16 14h.01"/><path d="M8 10h.01"/><path d="M8 14h.01"/>"#;
const MAIL: &str = r#"<rect width="20" height="16" x="2" y="4" rx="2"/><path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>"#;

thread_local! { static TOASTS: std::cell::Cell<Option<ui::Toasts>> = const { std::cell::Cell::new(None) }; }
/// The shell's toasts, also from event handlers and tasks that run outside the component tree (remembered on first use).
pub(crate) fn toasts() -> ui::Toasts {
    if let Some(t) = use_context::<ui::Toasts>() { TOASTS.with(|c| c.set(Some(t))); return t; }
    TOASTS.with(|c| c.get()).expect("Toasts are provided by the shell")
}

/// POST and report the result as a toast. The answer on success.
pub(crate) async fn post_toast(path: String, body: Value, ok: Option<String>) -> Option<Value> {
    let t = toasts();
    match api::post::<Value, _>(&path, &body).await {
        Ok(v) => {
            if let Some(m) = ok.or_else(|| v["ok"].as_str().map(String::from)) { t.success(m); }
            Some(v)
        }
        Err(e) => { if !e.signed_out() { t.error(e.error); } None }
    }
}
fn enc(v: &str) -> String { js_sys::encode_uri_component(v).as_string().unwrap_or_default() }

#[component]
pub fn ClientsPage() -> impl IntoView {
    toasts();
    let query = use_query_map();
    let data = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let key = Memo::new(move |_| query.with(|q| ["client", "view", "org"].iter().filter_map(|k| q.get(k).map(|v| format!("{k}={}", enc(&v)))).collect::<Vec<_>>().join("&")));
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let k = key.get();
        tick.track();
        seq.update_value(|s| *s += 1);
        let mine = seq.get_value();
        api::load::<Value>(&format!("/api/clients?{k}"), move |r| match r {
                Ok(v) => if seq.get_value() == mine { error.try_set(None); data.try_set(Some(v)); },
                Err(e) if e.signed_out() => {}
                Err(e) if e.error.starts_with("Clients is for") => { let _ = window().location().replace("/team"); }
                Err(e) => { error.try_set(Some(e.error)); }
            });
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    document().set_title("Clients");
    view! {
        {move || match (data.get(), error.get()) {
            (_, Some(e)) => view! { <div class="page">{crate::ui::load_error(e, Callback::new(move |_| { error.set(None); reload.run(()) }))}</div> }.into_any(),
            (None, None) => view! { <crate::ui::SkelPage kind="list" /> }.into_any(),
            (Some(d), None) => page(d, reload),
        }}
    }
}

fn page(d: Value, reload: Callback<()>) -> AnyView {
    let full = b(&d, "full");
    let admin = b(&d, "admin");
    let sub = if full { "Everyone you work for, where they are in onboarding, how they’re billed and what each project earns." }
        else { "Client accounts see only the boards and chats you share with them, plus their own contracts and invoices." };
    let mut tabs = vec![("/team", "Members", false), ("/team/clients", "Clients", true)];
    if b(&d, "canPay") { tabs.push(("/team/subcontractors", "Contractors", false)); }
    let body = if !full {
        clients_admin(arr(&d, "orgs"), arr(&d, "boards"), None, reload).into_any()
    } else {
        match s(&d, "kind").as_str() {
            "empty" => view! {
                <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
                    <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                        <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=lucide(lucide::USERS, "size-6 text-brand-text") /></span>
                        <h3 class="text-base leading-[1.4] font-semibold text-fg">"No clients yet"</h3>
                        <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Add who you bill, their rate and tax rules. Invoices, board finances and the client portal use them."</p>
                        <div class="flex flex-wrap justify-center gap-2"><NewClientButton via_contract=admin /></div>
                    </div>
                </section>
            }.into_any(),
            "org" => org_page(&d, reload),
            _ => client_page(&d, reload),
        }
    };
    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
                <div class="mr-auto min-w-0 lg:flex-1">
                    <h1 class="h1">"People"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">{sub}</span></p>
                </div>
                {full.then(|| view! { <NewClientButton via_contract=admin /> })}
                <nav aria-label="People view" class="seg">
                    {tabs.into_iter().map(|(href, label, on)| view! {
                        <a href=href aria-current=on.then_some("page") class=if on { "seg-item seg-on" } else { "seg-item" }>{label}</a>
                    }).collect_view()}
                </nav>
            </div>
            {body}
        </div>
    }.into_any()
}

// ───────────── New client ─────────────

#[component]
fn NewClientButton(via_contract: bool) -> impl IntoView {
    let open = RwSignal::new(false);
    if via_contract {
        return view! {
            <span class="relative inline-flex group/tip">
                <a href="/contracts/new?client=new" class="btn-primary btn-sm" aria-describedby="new-client-tip">"New client"</a>
                <span id="new-client-tip" role="tooltip"
                    class="pointer-events-none absolute top-full left-1/2 -translate-x-1/2 mt-2 z-40 whitespace-nowrap rounded-lg bg-surface-2 border border-hover-strong px-2.5 py-1.5 text-xs leading-[1.5] text-fg shadow-[0_8px_24px_-4px_rgba(0,0,0,0.45)] opacity-0 transition-opacity group-hover/tip:opacity-100 group-focus-within/tip:opacity-100">
                    "Start with contract"
                </span>
            </span>
        }.into_any();
    }
    let empty = json!({ "name": "", "billingContact": "", "billingEmail": "", "currency": "GBP", "paymentTermsDays": 14, "vatNumber": "", "vatValid": false, "reverseCharge": false, "requiredFields": [], "country": "" });
    view! {
        <button type="button" class="btn-primary btn-sm" on:click=move |_| open.set(true)>"New client"</button>
        {move || open.get().then(|| view! { <ClientDialog initial=empty.clone() fields=vec![] close=Callback::new(move |_| open.set(false)) /> })}
    }.into_any()
}

const CURRENCIES: [&str; 7] = ["GBP", "EUR", "USD", "PLN", "AED", "SEK", "CZK"];
const COUNTRIES: [(&str, &str); 30] = [("GB", "United Kingdom"), ("IE", "Ireland"), ("US", "United States"), ("CA", "Canada"), ("AU", "Australia"), ("DE", "Germany"), ("FR", "France"),
    ("ES", "Spain"), ("IT", "Italy"), ("NL", "Netherlands"), ("BE", "Belgium"), ("LU", "Luxembourg"), ("PT", "Portugal"), ("AT", "Austria"), ("CH", "Switzerland"), ("SE", "Sweden"),
    ("NO", "Norway"), ("DK", "Denmark"), ("FI", "Finland"), ("PL", "Poland"), ("CZ", "Czechia"), ("SK", "Slovakia"), ("HU", "Hungary"), ("RO", "Romania"), ("GR", "Greece"),
    ("EE", "Estonia"), ("LV", "Latvia"), ("LT", "Lithuania"), ("AE", "United Arab Emirates"), ("SG", "Singapore")];

#[component]
fn ClientDialog(initial: Value, fields: Vec<Value>, close: Callback<()>) -> impl IntoView {
    let navigate = use_navigate();
    let editing = initial["id"].as_str().map(String::from);
    let name = RwSignal::new(s(&initial, "name"));
    let contact = RwSignal::new(s(&initial, "billingContact"));
    let email = RwSignal::new(s(&initial, "billingEmail"));
    let country = RwSignal::new(s(&initial, "country"));
    let currency = RwSignal::new(s(&initial, "currency"));
    let terms = RwSignal::new(initial["paymentTermsDays"].as_i64().unwrap_or(14).to_string());
    let vat = RwSignal::new(s(&initial, "vatNumber"));
    let vat_valid = RwSignal::new(b(&initial, "vatValid"));
    let rc = RwSignal::new(b(&initial, "reverseCharge"));
    let req = RwSignal::new(arr(&initial, "requiredFields").iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>());
    let pending = RwSignal::new(false);
    let title = if editing.is_some() { format!("Edit {}", s(&initial, "name")) } else { "New client".to_string() };
    let desc = if editing.is_some() { String::new() } else { "Who you bill and their tax rules. Set the client's rate on its Billing tab next.".to_string() };
    let is_new = editing.is_none();
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        pending.set(true);
        let body = json!({ "id": editing, "name": name.get_untracked(), "billingContact": contact.get_untracked(), "billingEmail": email.get_untracked(), "currency": currency.get_untracked(),
            "paymentTermsDays": terms.get_untracked().parse::<i64>().unwrap_or(0), "vatNumber": vat.get_untracked(), "vatValid": vat_valid.get_untracked(), "reverseCharge": rc.get_untracked(),
            "requiredFields": req.get_untracked(), "country": country.get_untracked() });
        let navigate = navigate.clone();
        spawn_local(async move {
            if let Some(v) = post_toast("/api/clients/save".into(), body, None).await {
                close.run(());
                navigate(&format!("/team/clients?client={}{}", s(&v, "id"), if is_new { "&view=billing" } else { "" }), Default::default());
            }
            pending.try_set(false);
        });
    };
    let check = move |label: &'static str, hint: &'static str, sig: RwSignal<bool>| view! {
        <label class="flex items-start gap-3 min-h-11 py-2 cursor-pointer">
            <input type="checkbox" class="mt-0.5 size-5 accent-[#1268dc]" prop:checked=move || sig.get() on:change=move |e| sig.set(event_target_checked(&e)) />
            <span class="text-sm leading-[1.5]">{label}<span class="block text-xs text-muted">{hint}</span></span>
        </label>
    };
    view! {
        <Modal title=title description=desc size="lg" close=close>
            <form on:submit=submit class="grid gap-3 sm:grid-cols-2">
                <div class="sm:col-span-2"><label class="label" for="c-name">"Client name"</label><input id="c-name" class="input" required maxlength="80" prop:value=name on:input=move |e| name.set(event_target_value(&e)) /></div>
                <div><label class="label" for="c-contact">"Billing contact"</label><input id="c-contact" class="input" maxlength="80" prop:value=contact on:input=move |e| contact.set(event_target_value(&e)) /></div>
                <div><label class="label" for="c-email">"Billing email"</label><input id="c-email" type="email" class="input" maxlength="160" prop:value=email on:input=move |e| email.set(event_target_value(&e)) aria-describedby="c-email-hint" />
                    <p id="c-email-hint" class="text-xs text-faint mt-1">"Filled in automatically from the signed contract. Change it here if invoices should go elsewhere."</p></div>
                <div><label class="label" for="c-country">"Country"</label>
                    <select id="c-country" class="input" prop:value=country on:change=move |e| country.set(event_target_value(&e))>
                        <option value="">"Not set"</option>
                        {COUNTRIES.iter().map(|(c, n)| view! { <option value=*c>{*n}</option> }).collect_view()}
                    </select></div>
                <div><label class="label" for="c-cur">"Currency"</label>
                    <select id="c-cur" class="input" prop:value=currency on:change=move |e| currency.set(event_target_value(&e))>
                        {CURRENCIES.iter().map(|c| view! { <option>{*c}</option> }).collect_view()}
                    </select></div>
                <div><label class="label" for="c-terms">"Payment terms (days)"</label><input id="c-terms" class="input" inputmode="numeric" prop:value=terms
                    on:input=move |e| terms.set(event_target_value(&e).chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<i64>().unwrap_or(0).to_string()) /></div>
                <div class="sm:col-span-2"><label class="label" for="c-vat">"Client VAT number"</label><input id="c-vat" class="input" maxlength="32" placeholder="GB 284 1196 73" prop:value=vat on:input=move |e| vat.set(event_target_value(&e)) /></div>
                <div class="sm:col-span-2">
                    {check("VAT number checked with HMRC / VIES", "Check it on the HMRC or EU VIES website — Omnexiar doesn't call them yet.", vat_valid)}
                    {check("EU business client (reverse charge)", "VAT 0% and the legal wording is added to the PDF.", rc)}
                </div>
                {(!fields.is_empty()).then(|| view! {
                    <fieldset class="sm:col-span-2">
                        <legend class="label">"Required on this client's invoices"</legend>
                        <div class="flex flex-wrap gap-2">
                            {fields.iter().map(|f| {
                                let id = s(f, "id");
                                let (id1, id2) = (id.clone(), id.clone());
                                let on = move || req.with(|r| r.contains(&id1));
                                let on2 = on.clone();
                                view! {
                                    <button type="button" aria-pressed=move || on().to_string()
                                        on:click=move |_| req.update(|r| if r.contains(&id2) { r.retain(|x| x != &id2) } else { r.push(id2.clone()) })
                                        class=move || format!("h-control px-4 rounded-full border text-xs font-medium {}", if on2() { "selected text-brand-text" } else { "bg-surface-2 border-line text-fg hover:bg-hover" })>{s(f, "name")}</button>
                                }
                            }).collect_view()}
                        </div>
                    </fieldset>
                })}
                <div class="sm:col-span-2 flex justify-end gap-3 mt-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || name.with(|n| n.trim().is_empty())>
                        {move || if pending.get() { "Saving…" } else if is_new { "Add client" } else { "Save client" }}
                    </button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── List ─────────────

pub(crate) fn client_list(items: Vec<Value>, label: &'static str) -> impl IntoView {
    let placeholder = format!("Search {}", label.to_lowercase());
    let q = RwSignal::new(String::new());
    let many = items.len() > 3;
    let all = StoredValue::new(items);
    view! {
        <div class="min-w-0">
            <nav aria-label=label class="flex flex-col gap-2">
                {many.then(|| view! { <input class="input mb-2" type="search" placeholder=placeholder.clone() aria-label=placeholder.clone() prop:value=q on:input=move |e| q.set(event_target_value(&e)) /> })}
                {move || {
                    let needle = q.get().trim().to_lowercase();
                    let shown: Vec<Value> = all.with_value(|a| a.iter().filter(|i| needle.is_empty() || s(i, "name").to_lowercase().contains(&needle) || s(i, "status").to_lowercase().contains(&needle)).cloned().collect());
                    let none = !needle.is_empty() && shown.is_empty();
                    view! {
                        {shown.into_iter().map(|x| {
                            let active = b(&x, "active");
                            view! {
                                <A href=s(&x, "href") attr:aria-current=active.then_some("page")
                                    attr:class=format!("rounded-lg border px-3.5 py-3 flex flex-col gap-1 min-w-0 transition-colors {}", if active { "selected" } else { "border-line bg-surface hover:bg-surface-2" })>
                                    <span class="flex items-center gap-2">
                                        <span class="flex-1 min-w-0 text-sm leading-[1.5] font-semibold truncate">{s(&x, "name")}</span>
                                        <span class=format!("{} shrink-0", s(&x, "tag"))>{s(&x, "status")}</span>
                                    </span>
                                    <span class=format!("text-xs leading-[1.5] truncate {}", if b(&x, "delayed") { "text-delayed" } else { "text-muted" })>{s(&x, "line")}</span>
                                </A>
                            }
                        }).collect_view()}
                        {none.then(|| view! { <p class="px-1 text-xs text-muted">{format!("Nothing matches “{}”.", q.get_untracked())}</p> })}
                    }
                }}
            </nav>
        </div>
    }
}

// ───────────── Menu and delete ─────────────

const MENU_ITEM: &str = "w-full flex items-center px-3 min-h-11 rounded text-left text-sm leading-[1.5] text-fg hover:bg-surface-2 focus-visible:bg-surface-2 outline-none";

#[component]
fn ClientMenu(name: String, #[prop(optional)] billing_href: Option<String>, portal_href: String, delete_id: Option<String>, #[prop(default = "client")] kind: &'static str) -> impl IntoView {
    let open = RwSignal::new(false);
    let del = RwSignal::new(false);
    let n2 = name.clone();
    let delete_id2 = delete_id.clone();
    let close_menu = window_event_listener(leptos::ev::mousedown, move |e| {
        let inside = e.target().and_then(|t| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(t).ok()).and_then(|el| el.closest("[data-client-menu]").ok().flatten()).is_some();
        if !inside { open.set(false); }
    });
    on_cleanup(move || close_menu.remove());
    view! {
        <div class="relative" data-client-menu="">
            <button type="button" aria-haspopup="menu" aria-expanded=move || open.get().to_string() aria-label=format!("More for {name}") on:click=move |_| open.update(|o| *o = !*o)
                class="size-control grid place-items-center rounded-full border border-hover bg-surface-2 text-fg hover:bg-hover">
                <Svg html=lucide(lucide::ELLIPSIS, "size-4") />
            </button>
            {move || open.get().then(|| view! {
                <div role="menu" aria-label=format!("{} actions", n2) class="absolute right-0 top-full mt-1 z-50 w-56 rounded-xl border border-line bg-surface p-1.5 shadow-elev-2">
                    {billing_href.clone().map(|h| view! { <a role="menuitem" href=h class=MENU_ITEM on:click=move |_| open.set(false)>"Billing settings"</a> })}
                    <a role="menuitem" href=portal_href.clone() class=MENU_ITEM on:click=move |_| open.set(false)>"Portal settings"</a>
                    {delete_id2.is_some().then(|| view! {
                        <button role="menuitem" type="button" class=format!("{MENU_ITEM} text-delayed") on:click=move |_| { open.set(false); del.set(true); }>{if kind == "org" { "Delete" } else { "Delete client" }}</button>
                    })}
                </div>
            })}
            {move || (del.get() && delete_id.is_some()).then(|| view! { <DeleteDialog id=delete_id.clone().unwrap_or_default() name=name.clone() kind=kind close=Callback::new(move |_| del.set(false)) /> })}
        </div>
    }
}

#[component]
fn DeleteDialog(id: String, name: String, kind: &'static str, close: Callback<()>) -> impl IntoView {
    let counts = RwSignal::new(None::<Value>);
    let typed = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let base = if kind == "org" { "client-orgs" } else { "clients" };
    let preview = format!("/api/{base}/{id}/delete-preview");
    spawn_local(async move { if let Ok(v) = api::get::<Value>(&preview).await { counts.try_set(Some(v)); } });
    let plural = |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let n = move |k: &str| counts.with(|c| c.as_ref().and_then(|c| c[k].as_i64()));
    let name2 = name.clone();
    let ok = move || typed.with(|t| t.trim() == name2);
    let ok2 = ok.clone();
    let navigate = use_navigate();
    let path = format!("/api/{base}/{id}/delete");
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if !ok2() { return; }
        pending.set(true);
        let (path, body, navigate) = (path.clone(), json!({ "name": typed.get_untracked().trim() }), navigate.clone());
        spawn_local(async move {
            if post_toast(path, body, None).await.is_some() { close.run(()); navigate("/team/clients", Default::default()); }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title=format!("Delete {name}?") description=format!("This permanently deletes {name} and everything that belongs to it. It can’t be undone.") size="560" close=close>
            <form on:submit=submit class="flex flex-col gap-4">
                <div>
                    <p class="label">"Also deleted"</p>
                    <ul class="text-xs leading-[1.5] text-muted list-disc pl-4" aria-live="polite">
                        {(kind == "client").then(|| view! { <li>{move || match (n("drafts"), n("issued")) { (Some(a), Some(b)) => { let i = a + b; format!("{} with {} payments and credit notes", plural(i, "invoice", "invoices"), if i == 1 { "its" } else { "their" }) } _ => "Counting invoices…".into() }}</li> })}
                        <li>{move || n("contracts").map(|c| format!("{} with {} signatures and audit trail", plural(c, "contract", "contracts"), if c == 1 { "its" } else { "their" })).unwrap_or("Counting contracts…".into())}</li>
                        <li>{move || n("chats").map(|c| format!("{} (channels and direct messages) with every message and file", plural(c, "shared chat", "shared chats"))).unwrap_or("Counting chats…".into())}</li>
                        <li>{move || n("people").map(|p| format!("{}{}", if p > 0 { format!("{}: their portal access ends and they’re signed out", plural(p, "person", "people")) } else { "No portal accounts".into() }, if kind == "client" { "; the rate and billing details" } else { "" })).unwrap_or("Counting people…".into())}</li>
                    </ul>
                </div>
                <div>
                    <p class="label">"Kept"</p>
                    <p class="text-xs leading-[1.5] text-muted">{if kind == "client" { "Its projects stay, without a client and no longer shared. Logged time stays." } else { "Boards it could see stay, no longer shared. Logged time stays." }}</p>
                </div>
                <div>
                    <label class="label" for="del-client-name">{format!("Type {name} to confirm")}</label>
                    <input id="del-client-name" class="input" autocomplete="off" placeholder=name.clone() prop:value=typed on:input=move |e| typed.set(event_target_value(&e)) />
                </div>
                {move || (n("issued").unwrap_or(0) > 0).then(|| view! { <p class="text-xs leading-[1.5] text-warning">"Sent and paid invoices are accounting records. Export them to Xero first (Finance → Invoices → Export) if you need to keep them."</p> })}
                <div class="flex justify-end gap-3">
                    <button type="button" class="btn-ghost btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-danger btn-sm" disabled=move || !ok() || pending.get()>{move || if pending.get() { "Deleting…" } else if kind == "org" { "Delete" } else { "Delete client" }}</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── A client ─────────────

fn client_page(d: &Value, reload: Callback<()>) -> AnyView {
    let c = d["client"].clone();
    let view_ = s(d, "view");
    let list = client_list(arr(d, "items"), "Clients");
    let name = s(&c, "name");
    let body = match view_.as_str() {
        "billing" | "portal" => {
            let title = if view_ == "billing" { "Billing settings" } else { "Portal settings" };
            let inner = if view_ == "billing" { billing_view(&c, reload).into_any() } else { portal_view(&c, d, reload).into_any() };
            view! {
                <a href=s(&c, "overviewHref") class=BACK><Svg html=lucide(ARROW_LEFT, "size-4") />{format!("Back to {name}")}</a>
                <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">{title}</h2>
                {inner}
            }.into_any()
        }
        _ => overview_view(&c, d, reload).into_any(),
    };
    view! {
        <div class="grid gap-4 lg:grid-cols-[300px_minmax(0,1fr)] row-stretch">
            {list}
            <div class="flex flex-col gap-4 min-w-0">{body}</div>
        </div>
    }.into_any()
}

#[component]
fn EditClientButton(client: Value, fields: Vec<Value>, #[prop(optional)] label: Option<&'static str>, #[prop(optional)] class: Option<&'static str>) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <button type="button" class=class.unwrap_or("h-11 px-3 -my-3 -mr-3 rounded-full text-xs font-medium text-brand-text hover:bg-surface-2") on:click=move |_| open.set(true)>{label.unwrap_or("Edit")}</button>
        {move || open.get().then(|| view! { <ClientDialog initial=client.clone() fields=fields.clone() close=Callback::new(move |_| open.set(false)) /> })}
    }
}

#[component]
fn NewInvoiceButton(options: Value, label: String, #[prop(optional)] class: Option<&'static str>) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <button type="button" class=class.unwrap_or("btn-primary btn-sm") on:click=move |_| open.set(true)>{label}</button>
        {move || open.get().then(|| view! { <crate::finance::NewInvoiceDialog options=options.clone() close=Callback::new(move |_| open.set(false)) /> })}
    }
}

fn overview_view(c: &Value, d: &Value, reload: Callback<()>) -> impl IntoView {
    let o = c["overview"].clone();
    let cid = s(c, "id");
    let name = s(c, "name");
    let before = b(c, "beforeSigning");
    let options = d["invoiceOptions"].clone();
    let fields = arr(c, "fields");
    let header = view! {
        <div class="flex flex-wrap items-center gap-3">
            <div class="mr-auto min-w-0">
                <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] flex items-center gap-3">{name.clone()}<span class=format!("{} text-xs font-medium tracking-normal", s(c, "tag"))>{s(c, "status")}</span></h2>
                <p class="text-sm leading-[1.5] text-muted mt-1">{s(c, "sub")}</p>
            </div>
            {if before {
                view! {
                    <EditClientButton client=c["edit"].clone() fields=fields.clone() label="Edit client" class="btn-secondary btn-sm" />
                    <NewInvoiceButton options=options.clone() label="One-off invoice".into() class="btn-secondary btn-sm" />
                }.into_any()
            } else {
                view! {
                    {o["newContract"].as_str().map(|h| view! { <a href=h.to_string() class="btn-secondary btn-sm">"New contract"</a> })}
                    <NewInvoiceButton options=options.clone() label="New invoice".into() />
                }.into_any()
            }}
            <ClientMenu name=name.clone() billing_href=s(c, "billingHref") portal_href=s(c, "portalHref") delete_id=b(c, "deletable").then(|| cid.clone()) />
        </div>
    };
    let approvals = (!o["approvals"].is_null()).then(|| approvals_card(&name, &o["approvals"]));
    view! {
        {header}
        {approvals}
        {onboarding_card(&o["onboarding"], &cid, options.clone(), reload)}
        <div class="grid gap-4 md:grid-cols-2 items-stretch">
            {terms_card(&o["terms"])}
            {people_card(&o["people"], &cid, &name, reload)}
        </div>
        {o["profit"].as_array().filter(|a| !a.is_empty()).map(|rows| profit_card(&name, &cid, rows.clone()))}
        {invoices_card(&o["invoices"])}
    }
}

fn action_view(a: &Value, cid: &str, options: Value, reload: Callback<()>) -> Option<AnyView> {
    if a.is_null() { return None; }
    if b(a, "invite") { return Some(view! { <InvitePeopleButton client_id=cid.to_string() label=s(a, "label") resend=b(a, "resend") reload=reload /> }.into_any()); }
    if s(a, "label") == "Create invoice" { return Some(view! { <NewInvoiceButton options=options label="Create invoice".into() class=TEXT_BTN /> }.into_any()); }
    Some(view! { <a href=s(a, "href") class=TEXT_BTN>{s(a, "label")}</a> }.into_any())
}

fn onboarding_card(ob: &Value, cid: &str, options: Value, reload: Callback<()>) -> impl IntoView {
    let steps_kind = s(ob, "kind") == "steps";
    let steps = arr(ob, "steps");
    view! {
        <section class="card p-6 flex flex-col gap-4" aria-labelledby="ob-title">
            <div>
                <h2 id="ob-title" class="text-base leading-[1.4] font-semibold">"Onboarding"</h2>
                <p class="text-xs leading-[1.5] text-muted mt-1">{s(ob, "sub")}</p>
            </div>
            <ol class="grid gap-4 md:grid-cols-3">
                {steps.into_iter().enumerate().map(|(i, st)| {
                    let state = s(&st, "state");
                    let on = state == "on";
                    let marker = if steps_kind {
                        view! { <span class=format!("size-5 rounded-full grid place-items-center text-xs font-semibold {}", if on { "bg-brand text-white" } else { "bg-hover text-muted" }) aria-hidden="true">{i + 1}</span> }.into_any()
                    } else if state == "warn" {
                        view! { <span class="size-5 rounded-full grid place-items-center bg-warning text-ink text-xs font-bold" aria-hidden="true">"!"</span> }.into_any()
                    } else if state == "open" {
                        view! { <span class="size-5 rounded-full grid place-items-center bg-surface text-muted text-xs font-medium" aria-hidden="true">{i + 1}</span> }.into_any()
                    } else {
                        view! { <span class="size-5 rounded-full grid place-items-center bg-delivered text-ink" aria-hidden="true"><Svg html=ui::lucide_w(lucide::CHECK, "size-3.5", 3.0) /></span> }.into_any()
                    };
                    let sr = if steps_kind { "" } else if state == "warn" { " · needs attention" } else if state == "open" { "" } else { " · done" };
                    view! {
                        <li aria-current=(steps_kind && on).then_some("step") class=format!("rounded-xl p-4 flex flex-col gap-2 {}", if on { "bg-brand-subtle border border-brand" } else { "bg-surface-2" })>
                            <span class="flex items-center gap-2">
                                {marker}
                                <span class=format!("text-sm font-semibold {}", if steps_kind && !on { "text-muted" } else { "" })>{s(&st, "title")}{(!sr.is_empty()).then(|| view! { <span class="sr-only">{sr}</span> })}</span>
                            </span>
                            <span class="text-xs leading-[1.5] text-muted">{s(&st, "body")}</span>
                            {action_view(&st["action"], cid, options.clone(), reload)}
                        </li>
                    }
                }).collect_view()}
            </ol>
        </section>
    }
}

fn term_row(r: &Value) -> impl IntoView {
    let sub = r["sub"].as_str().map(String::from);
    let value = s(r, "value");
    let val = match r["href"].as_str() {
        Some(h) => view! { <a href=h.to_string() class="ml-auto text-sm font-semibold text-brand-text hover:underline text-right">{value}</a> }.into_any(),
        None => view! { <span class="ml-auto flex-1 min-w-0 text-sm font-semibold text-right"><span class=if b(r, "brand") { "text-brand-text" } else { "" }>{value}</span></span> }.into_any(),
    };
    view! {
        <div class="flex items-start gap-4">
            <div class=if sub.is_some() { "min-w-0 flex-1" } else { "min-w-0 shrink-0" }><p class="text-sm leading-[1.5] whitespace-nowrap">{s(r, "label")}</p>{sub.clone().map(|x| view! { <p class="text-xs leading-[1.5] text-muted">{x}</p> })}</div>
            {val}
        </div>
    }
}

fn terms_card(t: &Value) -> impl IntoView {
    let rows = arr(t, "rows");
    let (cur, rest): (Vec<Value>, Vec<Value>) = rows.into_iter().partition(|r| s(r, "label") == "Currency");
    let note = match &t["note"] {
        Value::String(x) => Some(view! { <p class="text-xs leading-[1.5] text-muted">{x.clone()}</p> }.into_any()),
        Value::Object(_) => Some(view! { <p class="text-xs leading-[1.5] text-muted">{s(&t["note"], "text")}<a href=s(&t["note"], "href") class="text-brand-text hover:underline">{s(&t["note"], "link")}</a>"."</p> }.into_any()),
        _ => None,
    };
    view! {
        <section class="card p-6 flex flex-col gap-4 min-w-0" aria-labelledby="bt-title">
            <div class="flex items-start gap-2">
                <div class="flex-1 min-w-0">
                    <h2 id="bt-title" class="text-base leading-[1.4] font-semibold flex items-center gap-1.5">"Billing terms"</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{s(t, "sub")}</p>
                </div>
                <span class=s(t, "tag")>{s(t, "tagLabel")}</span>
            </div>
            {note}
            {rest.iter().map(term_row).collect_view()}
            {cur.iter().map(term_row).collect_view()}
            {arr(t, "notes").into_iter().map(|n| view! { <p class="rounded-lg bg-surface-2 px-3 py-2.5 text-xs leading-[1.5] text-muted">{n.as_str().unwrap_or_default().to_string()}</p> }).collect_view()}
        </section>
    }
}

fn people_card(p: &Value, cid: &str, name: &str, reload: Callback<()>) -> impl IntoView {
    let rows = arr(p, "rows");
    view! {
        <section class="card p-6 flex flex-col gap-4 min-w-0" aria-labelledby="cp-title">
            <div class="flex items-start gap-2">
                <div class="flex-1 min-w-0">
                    <h2 id="cp-title" class="text-base leading-[1.4] font-semibold">{s(p, "title")}</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{s(p, "sub")}</p>
                </div>
                <AddContactButton client_id=cid.to_string() client_name=name.to_string() label=s(p, "add") invite_now=b(p, "inviteNow") reload=reload />
            </div>
            {rows.is_empty().then(|| view! { <p class="text-xs leading-[1.5] text-muted">{s(p, "empty")}</p> })}
            <ul class="flex flex-col gap-4">
                {rows.into_iter().map(|r| {
                    let (email, pname, joined) = (s(&r, "email"), s(&r, "name"), b(&r, "joined"));
                    view! {
                        <li class="group flex items-center gap-2.5">
                            <span class="size-8 rounded-full bg-avatar text-ink grid place-items-center text-xs font-medium shrink-0" aria-hidden="true">{initials(&pname)}</span>
                            <div class="flex-1 min-w-0">
                                <p class="text-sm leading-[1.5] font-semibold truncate">{pname.clone()}</p>
                                <p class="text-xs leading-[1.5] text-muted truncate" title=email.clone()>{s(&r, "detail")}</p>
                            </div>
                            <span class=s(&r, "tag")>{s(&r, "label")}</span>
                            <span class="-ml-2.5 group-hover:ml-0 group-focus-within:ml-0 w-0 overflow-hidden opacity-0 group-hover:w-11 group-hover:opacity-100 group-focus-within:w-11 group-focus-within:opacity-100 transition-[width,opacity] shrink-0">
                                <RemovePersonButton client_id=cid.to_string() email=email name=pname joined=joined reload=reload />
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
    }
}

#[component]
fn RemovePersonButton(client_id: String, email: String, name: String, joined: bool, reload: Callback<()>) -> impl IntoView {
    let ask = RwSignal::new(false);
    let body = if joined { "They’re signed out everywhere and can no longer sign in to the client portal. Their comments and approvals stay." } else { "They won’t be invited to the client portal, and any open invitation stops working." };
    let n2 = name.clone();
    view! {
        <button type="button" aria-label=format!("Remove {name}") on:click=move |_| ask.set(true) class="size-11 -my-2 -mr-3 grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg shrink-0">
            <Svg html=lucide(lucide::X, "size-4") />
        </button>
        {move || ask.get().then(|| {
            let (cid, email, n3) = (client_id.clone(), email.clone(), n2.clone());
            view! {
                <Confirm title=format!("Remove {n3}?") body=body confirm_label="Remove" danger=true on_cancel=Callback::new(move |_| ask.set(false))
                    on_confirm=Callback::new(move |_| {
                        ask.set(false);
                        let (cid, email, n3) = (cid.clone(), email.clone(), n3.clone());
                        spawn_local(async move { if post_toast(format!("/api/clients/{cid}/remove-person"), json!({ "email": email }), Some(format!("{n3} removed"))).await.is_some() { reload.run(()); } });
                    }) />
            }
        })}
    }
}

#[component]
fn InvitePeopleButton(client_id: String, label: String, resend: bool, reload: Callback<()>) -> impl IntoView {
    let pending = RwSignal::new(false);
    view! {
        <button type="button" disabled=move || pending.get() class="self-start inline-flex items-center min-h-11 -my-2.5 text-sm font-semibold text-brand-text hover:underline disabled:opacity-60"
            on:click=move |_| {
                pending.set(true);
                let cid = client_id.clone();
                spawn_local(async move {
                    if let Some(v) = post_toast(format!("/api/clients/{cid}/invite"), json!({ "resend": resend }), None).await { dev_link(&v); reload.run(()); }
                    pending.try_set(false);
                });
            }>
            {move || if pending.get() { "Sending…".to_string() } else { label.clone() }}
        </button>
    }
}

/// DEV_INVITE_LINKS=1: the invite link is shown (no email in the Rust build).
fn dev_link(v: &Value) {
    if let Some(l) = v["link"].as_str() { toasts().info(format!("Dev only (no email configured): {l}")); }
}

#[component]
fn AddContactButton(client_id: String, client_name: String, label: String, invite_now: bool, reload: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let rows = RwSignal::new(vec![(RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new())); 0]);
    let owner = StoredValue::new(Owner::current().expect("inside the app"));
    let blank = move || owner.with_value(|o| o.with(|| (RwSignal::new(String::new()), RwSignal::new(String::new()), RwSignal::new(String::new()))));
    let reset = move || rows.set(vec![blank(), blank()]);
    reset();
    let pending = RwSignal::new(false);
    let filled = move || rows.with(|r| r.iter().filter(|x| !x.0.get().trim().is_empty() || !x.1.get().trim().is_empty()).map(|x| (x.0.get().trim().to_string(), x.1.get().trim().to_string(), x.2.get().trim().to_string())).collect::<Vec<_>>());
    let ready = move || { let f = filled(); !f.is_empty() && f.iter().all(|x| !x.0.is_empty() && x.1.contains('@') && x.1.split('@').nth(1).is_some_and(|d| d.contains('.'))) };
    let close = Callback::new(move |_| { open.set(false); reset(); });
    let (cid, cname) = (client_id.clone(), client_name.clone());
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let people = filled();
        pending.set(true);
        let cid = cid.clone();
        spawn_local(async move {
            let who = if people.len() == 1 { people[0].0.clone() } else { format!("{} people", people.len()) };
            let body = json!({ "people": people.iter().map(|p| json!({ "name": p.0, "email": p.1, "role": p.2 })).collect::<Vec<_>>() });
            let msg = (!invite_now).then(|| format!("{who} will be invited when the contract is signed"));
            if post_toast(format!("/api/clients/{cid}/contacts"), body, msg).await.is_some() {
                if invite_now {
                    let emails: Vec<String> = people.iter().map(|p| p.1.to_lowercase()).collect();
                    if let Some(v) = post_toast(format!("/api/clients/{cid}/invite"), json!({ "emails": emails }), None).await { dev_link(&v); }
                }
                close.run(());
                reload.run(());
            }
            pending.try_set(false);
        });
    };
    view! {
        <button type="button" class="btn-secondary" on:click=move |_| open.set(true)>{label}</button>
        {move || open.get().then(|| {
            let submit = submit.clone();
            view! {
                <Modal title=format!("Invite people from {cname}") size="lg" description=format!("Each person gets their own sign-in to the portal. They only see {cname}’s boards, chat, invoices and contracts.") close=close>
                    <form on:submit=submit class="flex flex-col gap-3">
                        <div class="hidden sm:grid grid-cols-[1fr_1.2fr_1fr_44px] gap-3 text-xs font-medium text-muted" aria-hidden="true"><span>"Name"</span><span>"Work email"</span><span>"Role"</span><span></span></div>
                        {move || {
                            let list = rows.get();
                            let n = list.len();
                            list.into_iter().enumerate().map(|(i, (nm, em, rl))| view! {
                                <fieldset class="grid grid-cols-1 sm:grid-cols-[1fr_1.2fr_1fr_44px] gap-3 items-center">
                                    <legend class="sr-only">{format!("Person {}", i + 1)}</legend>
                                    <input class="input" aria-label=format!("Person {} name", i + 1) placeholder="Full name" maxlength="80" prop:value=nm on:input=move |e| nm.set(event_target_value(&e)) />
                                    <input class="input" type="email" aria-label=format!("Person {} work email", i + 1) placeholder="name@company.com" maxlength="160" prop:value=em on:input=move |e| em.set(event_target_value(&e)) />
                                    <input class="input" aria-label=format!("Person {} role", i + 1) placeholder="Role" maxlength="80" prop:value=rl on:input=move |e| rl.set(event_target_value(&e)) />
                                    <button type="button" class="size-11 grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg disabled:opacity-40" aria-label=format!("Remove person {}", i + 1)
                                        disabled=n == 1 on:click=move |_| rows.update(|r| { r.remove(i); })><Svg html=lucide(lucide::X, "size-4") /></button>
                                </fieldset>
                            }).collect_view()
                        }}
                        {move || (rows.with(|r| r.len()) < 20).then(|| view! { <button type="button" class="self-start text-sm font-semibold text-brand-text hover:underline px-1" on:click=move |_| rows.update(|r| r.push(blank()))>"+ Add another person"</button> })}
                        <p class="rounded-lg bg-surface-2 px-3 py-2.5 text-xs leading-[1.5] text-muted">"Tip: paste a list of emails (one per line or separated by commas) into an email field to add several people at once."</p>
                        <div class="flex justify-end gap-3 mt-2">
                            <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                            <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || !ready()>{move || {
                                let n = filled().len();
                                if pending.get() { "Adding…".to_string() } else if invite_now { if n > 1 { format!("Invite {n} people") } else { "Send invite".into() } } else if n > 1 { format!("Add {n} people") } else { "Add person".into() }
                            }}</button>
                        </div>
                    </form>
                </Modal>
            }
        })}
    }
}

fn profit_card(name: &str, cid: &str, rows: Vec<Value>) -> impl IntoView {
    view! {
        <section class="card p-6 flex flex-col gap-4 min-w-0" aria-labelledby="pp-title">
            <div class="flex items-start gap-2">
                <div class="flex-1"><h2 id="pp-title" class="text-base leading-[1.4] font-semibold">"Projects & profit"</h2><p class="text-xs leading-[1.5] text-muted mt-1">"This year · revenue invoiced vs cost of time and expenses"</p></div>
                <a href=format!("/finance?tab=profit&range=year&client={cid}") class=TEXT_BTN>"Finance → Profit"</a>
            </div>
            <div class="overflow-x-auto -mx-1">
                <table class="w-full min-w-[560px] text-sm">
                    <caption class="sr-only">{format!("Projects and profit for {name}, this year")}</caption>
                    <thead><tr class="text-xs text-muted text-left border-b border-line">
                        <th scope="col" class="font-normal py-2 px-1">"Project"</th><th scope="col" class="font-normal py-2 px-1">"Type"</th>
                        {["Revenue", "Cost", "Profit", "Margin"].into_iter().map(|h| view! { <th scope="col" class="font-normal py-2 px-1 text-right">{h}</th> }).collect_view()}
                    </tr></thead>
                    <tbody>
                        {rows.into_iter().map(|r| view! {
                            <tr class="border-t border-line first:border-t-0">
                                <td class="py-3 px-1 font-semibold"><a href=format!("/boards/{}/finances", s(&r, "id")) class="hover:underline">{s(&r, "name")}</a></td>
                                <td class="py-3 px-1 text-muted">{s(&r, "type")}</td>
                                <td class="py-3 px-1 text-right tabular-nums">{s(&r, "rev")}</td>
                                <td class="py-3 px-1 text-right tabular-nums">{s(&r, "cost")}</td>
                                <td class=format!("py-3 px-1 text-right tabular-nums font-semibold {}", if b(&r, "up") { "text-delivered" } else { "text-delayed" })>{s(&r, "profit")}</td>
                                <td class=format!("py-3 px-1 text-right tabular-nums font-semibold {}", s(&r, "marginTone"))>{s(&r, "margin")}</td>
                            </tr>
                        }).collect_view()}
                    </tbody>
                </table>
            </div>
        </section>
    }
}

fn invoices_card(i: &Value) -> impl IntoView {
    let rows = arr(i, "rows");
    view! {
        <section class="card p-6 flex flex-col gap-4 min-w-0" aria-labelledby="ci-title">
            <div class="flex items-start gap-2">
                <div class="flex-1">
                    <h2 id="ci-title" class="text-base leading-[1.4] font-semibold">"Invoices"</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{s(i, "sub")}</p>
                </div>
                {(!rows.is_empty()).then(|| view! { <a href="/finance?tab=invoices" class=TEXT_BTN>"All invoices"</a> })}
            </div>
            {rows.is_empty().then(|| view! { <p class="text-sm leading-[1.5]">{s(i, "empty")}</p> })}
            {(!rows.is_empty()).then(|| view! {
                <ul class="flex flex-col">
                    {rows.into_iter().map(|r| view! {
                        <li class="border-t border-line py-3 flex items-center gap-3">
                            <div class="flex-1 min-w-0">
                                <a href=format!("/finance?inv={}", s(&r, "id")) class="block text-sm leading-[1.5] font-semibold hover:underline truncate">{s(&r, "title")}</a>
                                <p class="text-xs leading-[1.5] text-muted">{s(&r, "sub")}</p>
                            </div>
                            <span class="text-sm font-semibold tabular-nums">{s(&r, "amount")}</span>
                            <span class=format!("{} min-w-[64px] text-center", s(&r, "tag"))>{s(&r, "label")}</span>
                        </li>
                    }).collect_view()}
                </ul>
            })}
        </section>
    }
}

fn approvals_card(name: &str, a: &Value) -> impl IntoView {
    view! {
        <section class="card p-6 flex flex-col gap-3" aria-labelledby="ap-title">
            <div class="flex items-start gap-2">
                <div class="flex-1">
                    <h2 id="ap-title" class="text-base leading-[1.4] font-semibold">{format!("Approvals from {name}")}</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{s(a, "sub")}</p>
                </div>
                <a href="/projects" class=TEXT_BTN>"Open boards"</a>
            </div>
            <ul class="flex flex-col">
                {arr(a, "items").into_iter().map(|x| view! {
                    <li class="border-t border-line py-3 flex items-center gap-3">
                        <div class="flex-1 min-w-0">
                            <a href=format!("/boards/{}?task={}", s(&x, "boardId"), s(&x, "id")) class="block text-sm leading-[1.5] font-semibold hover:underline truncate">{s(&x, "title")}</a>
                            <p class="text-xs leading-[1.5] text-muted">{s(&x, "sub")}</p>
                        </div>
                        <span class=s(&x, "tag")>{s(&x, "label")}</span>
                    </li>
                }).collect_view()}
            </ul>
        </section>
    }
}

// ───────────── Billing settings ─────────────

const RATE_MODES: [(&str, &str); 4] = [("MILESTONES", "Milestones"), ("FIXED", "Fixed price"), ("HOURLY", "Hourly"), ("RETAINER", "Monthly retainer")];

fn billing_view(c: &Value, reload: Callback<()>) -> impl IntoView {
    let bl = c["billing"].clone();
    let fields = arr(c, "fields");
    let kv = |k: String, v: AnyView| view! { <div class="flex items-center gap-2 min-h-[18px] text-xs"><span class="flex-1 leading-[1.5] text-muted">{k}</span><span class="leading-[1.3] font-medium text-right">{v}</span></div> };
    let details = arr(&bl, "details");
    let required = arr(&bl, "required");
    let vat = bl["vat"].as_array().cloned();
    view! {
        <div class="grid gap-4 xl:grid-cols-[minmax(0,1fr)_320px] row-stretch">
            <div class="flex flex-col gap-4 min-w-0">
                <ClientBillingCard client_id=s(c, "id") client_name=s(c, "name") billing=bl.clone() reload=reload />
            </div>
            <div class="flex flex-col gap-4">
                <section class="card p-6 flex flex-col gap-4" aria-labelledby="bd-title">
                    <div class="flex items-center gap-2 h-[22px]"><h2 id="bd-title" class="flex-1 text-base leading-[1.4] font-semibold">"Billing details"</h2><EditClientButton client=c["edit"].clone() fields=fields /></div>
                    {details.into_iter().map(|d| kv(d[0].as_str().unwrap_or_default().to_string(), view! { {d[1].as_str().unwrap_or_default().to_string()} }.into_any())).collect_view()}
                    {kv(s(&bl, "vatLabel"), match vat { Some(v) => view! { <span class=v[0].as_str().unwrap_or_default().to_string()>{v[1].as_str().unwrap_or_default().to_string()}</span> }.into_any(), None => view! { "—" }.into_any() })}
                </section>
                <section class="card p-6 flex flex-col gap-4" aria-labelledby="ri-title">
                    <h2 id="ri-title" class="text-base leading-[1.4] font-semibold">"Required on invoices"</h2>
                    {required.is_empty().then(|| view! { <p class="text-xs text-muted">"Nothing extra. Pick fields in Billing details → Edit."</p> })}
                    {required.into_iter().map(|f| view! { <p class="flex items-center gap-2 text-xs leading-[1.5]"><Svg html=lucide(lucide::HASH, "size-3.5 text-muted") />{f.as_str().unwrap_or_default().to_string()}</p> }).collect_view()}
                </section>
                <p class="rounded-xl bg-brand-subtle px-4 py-3 flex items-start gap-2 text-xs leading-[1.5] text-muted">
                    <Svg html=lucide(lucide::LOCK, "size-3.5 mt-0.5 shrink-0 text-brand-text") />"Only Owner and Finance see rates, terms and VAT. Managers see this client’s people and boards."
                </p>
            </div>
        </div>
    }
}

fn cents_text(v: &Value, k: &str, fixed2: bool) -> String {
    v[k].as_i64().map(|c| if fixed2 { format!("{}.{:02}", c / 100, c % 100) } else if c % 100 == 0 { (c / 100).to_string() } else { format!("{}.{:02}", c / 100, c % 100) }).unwrap_or_default()
}

#[component]
fn ClientBillingCard(client_id: String, client_name: String, billing: Value, reload: Callback<()>) -> impl IntoView {
    let currency = s(&billing, "currency");
    let rate = billing["rate"].clone();
    let next = billing["next"].clone();
    let base = if next.is_null() { rate.clone() } else { next.clone() };
    let has_base = !base.is_null();
    let mode = RwSignal::new(if has_base { s(&base, "mode") } else { "HOURLY".into() });
    let hourly = RwSignal::new(cents_text(&base, "hourlyRateCents", true));
    let fixed = RwSignal::new(cents_text(&base, "fixedPriceCents", false));
    let per = RwSignal::new(base["fixedPer"].as_str().unwrap_or("PROJECT").to_string());
    let retainer = RwSignal::new(cents_text(&base, "retainerCents", false));
    let owner = StoredValue::new(Owner::current().expect("inside the app"));
    let ms_row = move |t: String, f: String, d: String| owner.with_value(|o| o.with(|| (RwSignal::new(t), RwSignal::new(f), RwSignal::new(d))));
    let ms0: Vec<_> = base["milestones"].as_array().filter(|a| !a.is_empty()).map(|a| a.iter().map(|m| ms_row(s(m, "title"), cents_text(m, "feeCents", false), s(m, "due"))).collect())
        .unwrap_or_else(|| vec![ms_row(String::new(), String::new(), String::new())]);
    let ms = RwSignal::new(ms0);
    let current_period = s(&billing, "currentPeriod");
    let from = RwSignal::new(if has_base { s(&base, "appliesFrom") } else { current_period.clone() });
    let pending = RwSignal::new(false);
    let cur = currency.clone();
    let m2 = move |c: i64| money(c, &cur, true);
    let ms_cents = move || ms.with(|l| l.iter().filter(|m| !m.0.get().trim().is_empty() || !m.1.get().trim().is_empty())
        .map(|m| (m.0.get().trim().to_string(), money_cents(&m.1.get()).unwrap_or(0), m.2.get())).collect::<Vec<_>>());
    let base2 = base.clone();
    let typed_bad = move || [hourly.get(), fixed.get(), retainer.get()].iter().any(|v| money_problem(v).is_some()) || ms.with(|l| l.iter().any(|m| money_problem(&m.1.get()).is_some()));
    let valid = move || !typed_bad() && match mode.get().as_str() {
        "HOURLY" => money_cents(&hourly.get()).is_some_and(|c| c > 0),
        "FIXED" => money_cents(&fixed.get()).is_some_and(|c| c > 0),
        "RETAINER" => money_cents(&retainer.get()).is_some_and(|c| c > 0),
        _ => { let m = ms_cents(); !m.is_empty() && m.iter().all(|x| !x.0.is_empty() && x.1 > 0) }
    };
    let changed = move || {
        if base2.is_null() { return true; }
        let b = &base2;
        if s(b, "mode") != mode.get() || s(b, "appliesFrom") != from.get() { return true; }
        match mode.get().as_str() {
            "HOURLY" => b["hourlyRateCents"].as_i64() != money_cents(&hourly.get()),
            "FIXED" => b["fixedPriceCents"].as_i64() != money_cents(&fixed.get()) || s(b, "fixedPer") != per.get(),
            "RETAINER" => b["retainerCents"].as_i64() != money_cents(&retainer.get()),
            _ => {
                let now: Vec<(String, i64, String)> = ms_cents();
                let was: Vec<(String, i64, String)> = arr(b, "milestones").iter().map(|m| (s(m, "title"), m["feeCents"].as_i64().unwrap_or(0), s(m, "due"))).collect();
                now != was
            }
        }
    };
    let (cid, cname) = (client_id.clone(), client_name.clone());
    let save = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        pending.set(true);
        let m = mode.get_untracked();
        let body = json!({
            "mode": m, "appliesFrom": from.get_untracked(),
            "hourlyRateCents": (m == "HOURLY").then(|| money_cents(&hourly.get_untracked())).flatten(),
            "fixedPriceCents": (m == "FIXED").then(|| money_cents(&fixed.get_untracked())).flatten(),
            "fixedPer": (m == "FIXED").then(|| per.get_untracked()),
            "milestones": (m == "MILESTONES").then(|| ms_cents().into_iter().map(|x| json!({ "title": x.0, "feeCents": x.1, "due": x.2 })).collect::<Vec<_>>()),
            "retainerCents": (m == "RETAINER").then(|| money_cents(&retainer.get_untracked())).flatten(),
        });
        let (cid, cname) = (cid.clone(), cname.clone());
        spawn_local(async move {
            if post_toast(format!("/api/clients/{cid}/rate"), body, Some(format!("{cname}’s rate saved"))).await.is_some() { reload.run(()); }
            pending.try_set(false);
        });
    };
    let money_field = move |id: &'static str, label: String, sig: RwSignal<String>, placeholder: &'static str| view! {
        <div><label class="label" for=id>{label}</label>
            <span class="relative block">
                <input id=id class="input" inputmode="decimal" placeholder=placeholder prop:value=sig on:input=move |e| sig.set(event_target_value(&e)) aria-describedby="rate-eg" aria-invalid=move || money_problem(&sig.get()).map(|_| "true") />
            </span>
            {move || money_problem(&sig.get()).map(|p| view! { <p role="alert" class="mt-1 text-xs leading-[1.5] text-delayed">{p}</p> })}
        </div>
    };
    let src = billing["fromContract"].clone();
    let legacy = billing["legacy"].as_str().map(String::from);
    let periods = arr(&billing, "periods");
    let period_hours = billing["periodHours"].as_f64().unwrap_or(0.0);
    let example_h = if period_hours > 0.0 { period_hours } else { 12.0 };
    let (cn1, cn2, cn3) = (client_name.clone(), client_name.clone(), client_name.clone());
    let cur2 = currency.clone();
    let m3 = move |c: i64| money(c, &cur2, true);
    let example = move || match mode.get().as_str() {
        "HOURLY" => match money_cents(&hourly.get()) {
            Some(h) if h > 0 => format!("Example: {} h approved this period × {} = {} on the next invoice.", fmt_h(example_h), m3(h), m3((example_h * h as f64).round() as i64)),
            _ => "Approved billable hours × this rate go on the client’s invoices.".into(),
        },
        "FIXED" => match money_cents(&fixed.get()) {
            Some(f) if f > 0 => if per.get() == "PERIOD" { format!("Each pay period is invoiced at {}, however many hours were logged.", m3(f)) } else { format!("Each project for {cn3} is priced at {} and invoiced in parts.", m3(f)) },
            _ => "One amount, whatever the hours.".into(),
        },
        "RETAINER" => match money_cents(&retainer.get()) { Some(r) if r > 0 => format!("{cn3} is invoiced {} every month, however many hours were logged.", m3(r)), _ => "A fixed fee every month.".into() },
        _ => "Each milestone is invoiced once when it’s delivered.".into(),
    };
    view! {
        <form on:submit=save class="card p-6 flex flex-col gap-4 min-w-0" aria-labelledby="rate-title">
            <div>
                <h2 id="rate-title" class="text-base leading-[1.4] font-semibold">{format!("{client_name} · billing rate")}</h2>
                <p class="text-xs leading-[1.5] text-muted mt-0.5">"Set from the client’s latest signed contract. Owners can change it here."</p>
            </div>
            {(!src.is_null()).then(|| view! {
                <p class="text-xs leading-[1.5] text-muted">"From "<span class="text-fg font-medium">{s(&src, "title")}</span>{src["signed"].as_str().map(|d| format!(", signed {d}")).unwrap_or_default()}". Changing it here doesn’t change the signed contract."</p>
            })}
            {(!rate.is_null() && !next.is_null()).then(|| view! {
                <p class="text-xs leading-[1.5] text-muted">"Now: "<span class="text-fg font-medium">{s(&rate, "summary")}</span>{format!(". Changes to {} from {}.", s(&next, "summary"), crate::finance_math::parse_iso(&s(&next, "appliesFrom")).map(crate::finance_math::d_mmm_y).unwrap_or_default())}</p>
            })}
            {(rate.is_null() && next.is_null()).then(|| view! {
                <p class="text-xs leading-[1.5] text-warning">{format!("No rate yet. It’s set automatically when {cn1} signs a contract, or set it here.{}", legacy.map(|l| format!(" The old per-person rate card ({l}) is no longer used.")).unwrap_or_default())}</p>
            })}
            <fieldset class="flex flex-col gap-1.5">
                <legend class="label">"Pricing"</legend>
                <div class="seg w-full" role="radiogroup" aria-label="Pricing">
                    {RATE_MODES.iter().map(|(k, l)| view! {
                        <button type="button" role="radio" aria-checked=move || (mode.get() == *k).to_string() on:click=move |_| mode.set(k.to_string())
                            class=move || format!("seg-item flex-1 min-w-0 px-2 {}", if mode.get() == *k { "seg-on" } else { "" })>{*l}</button>
                    }).collect_view()}
                </div>
            </fieldset>
            {move || (mode.get() == "FIXED").then(|| view! {
                <fieldset class="flex flex-col gap-1.5">
                    <legend class="label">"The fixed price covers"</legend>
                    <div class="seg w-full" role="radiogroup" aria-label="The fixed price covers">
                        {[("PROJECT", "Each project"), ("PERIOD", "Each pay period")].into_iter().map(|(k, l)| view! {
                            <button type="button" role="radio" aria-checked=move || (per.get() == k).to_string() on:click=move |_| per.set(k.to_string())
                                class=move || format!("seg-item flex-1 {}", if per.get() == k { "seg-on" } else { "" })>{l}</button>
                        }).collect_view()}
                    </div>
                </fieldset>
            })}
            {let cur = currency.clone(); move || (mode.get() == "MILESTONES").then(|| {
                let cur = cur.clone();
                let m2 = m2.clone();
                view! {
                <div class="flex flex-col gap-2">
                    <p class="label">"Milestones"</p>
                    {move || { let list = ms.get(); let n = list.len(); list.into_iter().enumerate().map(|(i, (t, f, d))| view! {
                        <div class="grid gap-2 grid-cols-[minmax(0,1fr)_110px_44px] sm:grid-cols-[minmax(0,1fr)_120px_150px_44px] items-center">
                            <input class="input" placeholder=format!("Milestone {}", i + 1) aria-label=format!("Milestone {} name", i + 1) prop:value=t on:input=move |e| t.set(event_target_value(&e)) />
                            <input class="input" inputmode="decimal" placeholder="Fee" aria-label=format!("Milestone {} fee ({})", i + 1, cur) prop:value=f on:input=move |e| f.set(event_target_value(&e)) />
                            <input type="date" class="input max-sm:hidden" aria-label=format!("Milestone {} due date", i + 1) prop:value=d on:input=move |e| d.set(event_target_value(&e)) />
                            <button type="button" class="size-11 grid place-items-center rounded-full text-muted hover:bg-surface-2 disabled:opacity-40" aria-label=format!("Remove milestone {}", i + 1) disabled=n == 1
                                on:click=move |_| ms.update(|l| { l.remove(i); })>"×"</button>
                        </div>
                    }).collect_view() }}
                    <div class="flex items-center justify-between">
                        <button type="button" class="min-h-11 text-sm font-semibold text-brand-text hover:underline" on:click=move |_| ms.update(|l| l.push(ms_row(String::new(), String::new(), String::new())))>"+ Add milestone"</button>
                        <span class="text-sm font-semibold tabular-nums">{move || format!("Total {}", m2(ms_cents().iter().map(|x| x.1).sum()))}</span>
                    </div>
                </div>
            }})}
            <div class="grid gap-3 sm:grid-cols-2">
                {let cur = currency.clone(); move || match mode.get().as_str() {
                    "HOURLY" => Some(money_field("rate-h", format!("Hourly rate ({cur})"), hourly, "95.00").into_any()),
                    "FIXED" => Some(money_field("rate-f", format!("Fixed price ({cur})"), fixed, if per.get() == "PERIOD" { "3000" } else { "42000" }).into_any()),
                    "RETAINER" => Some(money_field("rate-r", format!("Monthly fee ({cur})"), retainer, "4000").into_any()),
                    _ => None,
                }}
                <div class=move || if mode.get() == "MILESTONES" { "sm:col-span-2" } else { "" }><label class="label" for="rate-from">"Applies from"</label>
                    <select id="rate-from" class="input" prop:value=from on:change=move |e| from.set(event_target_value(&e))>
                        {periods.iter().map(|p| view! { <option value=s(p, "start") selected=s(p, "start") == from.get_untracked()>{s(p, "label")}</option> }).collect_view()}
                    </select></div>
            </div>
            <p id="rate-eg" class="text-xs leading-[1.5] text-muted">{example}</p>
            <div class="flex justify-end gap-3">
                <button type="submit" class="btn-primary btn-sm" disabled=move || !valid() || !changed() || pending.get()>{move || if pending.get() { "Saving…" } else { "Save rate" }}</button>
            </div>
            {let _ = cn2;}
        </form>
    }
}
fn fmt_h(h: f64) -> String { if h.fract() == 0.0 { format!("{}", h as i64) } else { format!("{h}") } }

// ───────────── Portal settings ─────────────

fn portal_view(c: &Value, d: &Value, reload: Callback<()>) -> impl IntoView {
    let p = c["portal"].clone();
    let name = s(c, "name");
    let orgs = arr(&p, "orgs");
    let text = if orgs.is_empty() { format!("{name}’s portal is set up when you invite the first person. You can also link an existing organisation under Portal only (“Invoices from”).") }
        else { format!("What {name}’s people see in the portal: shared boards and channels, deliverables to approve and updates. People are listed and invited on the client page.") };
    let fin_clients = Some(arr(d, "financeClients"));
    let boards = arr(d, "boards");
    view! {
        <div class="flex flex-col gap-4 min-w-0">
            <TradingCard client_id=s(c, "id") client_name=name.clone() options=arr(&p, "options") value=p["value"].as_str().map(String::from) can_edit=b(c, "deletable") />
            <p class="text-xs leading-[1.5] text-muted">{text}</p>
            {(!orgs.is_empty()).then(|| view! { <div class="space-y-4">{orgs.into_iter().map(|o| org_card(o, boards.clone(), fin_clients.clone(), false, reload)).collect_view()}</div> })}
        </div>
    }
}

#[component]
fn TradingCard(client_id: String, client_name: String, options: Vec<Value>, value: Option<String>, can_edit: bool) -> impl IntoView {
    let current = RwSignal::new(value);
    let pending = RwSignal::new(false);
    let client_name_view = client_name.clone();
    let choose = move |id: Option<String>, name: String| {
        if !can_edit || current.get_untracked() == id { return; }
        let before = current.get_untracked();
        current.set(id.clone());
        pending.set(true);
        let (cid, cname) = (client_id.clone(), client_name.clone());
        spawn_local(async move {
            if post_toast(format!("/api/clients/{cid}/trading"), json!({ "tradingNameId": id }), Some(format!("{cname} now sees {name}"))).await.is_none() { current.try_set(before); }
            pending.try_set(false);
        });
    };
    view! {
        <section class="card p-6 flex flex-col gap-4 min-w-0" aria-labelledby="ta-title" aria-busy=move || pending.get().to_string()>
            <div>
                <h2 id="ta-title" class="text-base leading-[1.4] font-semibold">"Branding"</h2>
                <p class="text-xs leading-[1.5] text-muted mt-0.5">{format!("Every email, contract and invoice to {client_name_view} uses the default branding (Omnexiar) unless you pick a trading name here.")}</p>
            </div>
            <div role="radiogroup" aria-label=format!("{client_name_view} trades with") class="flex flex-col gap-4">
                {options.into_iter().map(|o| {
                    let id = o["id"].as_str().map(String::from);
                    let (id1, id2, id3, id_dot) = (id.clone(), id.clone(), id.clone(), id.clone());
                    let name = s(&o, "name");
                    let choose = choose.clone();
                    let mark = crate::contracts::editor::brand_mark(&json!({ "id": o["id"], "name": if id.is_none() { "Omnexiar".to_string() } else { name.clone() }, "kind": o["kind"] }), 32, "rounded-lg");
                    view! {
                        <label class=move || format!("flex items-center gap-3 rounded-xl border px-3 py-3.5 min-h-16 transition-colors {} {}",
                            if current.get() == id1 { "bg-brand-subtle border-focus" } else { "bg-surface-2 border-transparent hover:bg-hover" }, if !can_edit || pending.get() { "cursor-default" } else { "cursor-pointer" })>
                            <input type="radio" name="client-trading" class="peer sr-only" prop:checked=move || current.get() == id2 disabled=move || !can_edit || pending.get()
                                on:change={let name = name.clone(); move |_| choose(id3.clone(), name.clone())} />
                            <span class=move || format!("size-4 shrink-0 rounded-full border-2 grid place-items-center peer-focus-visible:ring-2 peer-focus-visible:ring-focus {}", if current.get() == id { "border-brand-600 bg-brand-600" } else { "border-transparent bg-hover" }) aria-hidden="true">
                                {move || (current.get() == id_dot).then(|| view! { <span class="size-1.5 rounded-full bg-white"></span> })}
                            </span>
                            {mark}
                            <span class="flex-1 min-w-0 flex flex-col">
                                <span class="text-sm leading-[1.5] font-semibold truncate">{name.clone()}</span>
                                <span class="text-xs leading-[1.5] text-muted truncate">{s(&o, "sub")}</span>
                            </span>
                        </label>
                    }
                }).collect_view()}
            </div>
            <p class="text-xs leading-[1.5] text-muted">{format!("With no pick, everything for this client uses the default branding. Changes apply from now on; contracts already sent keep their brand.{}", if can_edit { "" } else { " Only owners can change it." })}</p>
            {can_edit.then(|| view! { <a href="/settings/trading-names" class="self-start text-xs font-medium text-brand-text hover:underline">"Manage trading names"</a> })}
        </section>
    }
}

// ───────────── Portal-only organisation ─────────────

fn org_page(d: &Value, reload: Callback<()>) -> AnyView {
    let o = d["org"].clone();
    let id = s(&o, "id");
    let name = s(&o, "name");
    let ended = b(&o, "accessEnded");
    let list = client_list(arr(d, "items"), "Clients");
    let admin = b(d, "admin");
    let org_href = format!("/team/clients?org={id}");
    let body = if s(d, "view") == "portal" {
        view! {
            <a href=org_href.clone() class=BACK><Svg html=lucide(ARROW_LEFT, "size-4") />{format!("Back to {name}")}</a>
            <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"Portal settings"</h2>
            {clients_admin(vec![o.clone()], arr(d, "boards"), Some(arr(d, "financeClients")), reload)}
        }.into_any()
    } else {
        let users: Vec<Value> = arr(&o, "users").into_iter().filter(|u| b(u, "active")).collect();
        let invites = arr(&o, "invites");
        let n = users.len() + invites.len();
        let count = if n > 0 { format!("{} · {} joined", if n == 1 { "1 person".to_string() } else { format!("{n} people") }, users.len()) } else { "Nobody yet · invite people once it’s set up".into() };
        view! {
            <div class="flex flex-wrap items-center gap-3">
                <div class="mr-auto min-w-0">
                    <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] flex items-center gap-3">{name.clone()}<span class="tag-neutral text-xs font-medium tracking-normal">"Portal only"</span></h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{format!("Portal organisation · {} · not linked to a client", if ended { "portal access ended" } else { "portal access on" })}</p>
                </div>
                <ClientMenu name=name.clone() portal_href=format!("{org_href}&view=portal") delete_id=admin.then(|| id.clone()) kind="org" />
            </div>
            <section class="card p-6 flex flex-col gap-4" aria-labelledby="setup-title">
                <div>
                    <h2 id="setup-title" class="text-base leading-[1.4] font-semibold">{format!("Set up {name} as a client")}</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1 max-w-[640px]">"It has a client portal but no client record, so it can’t have contracts, billing terms or invoices yet. Setting it up keeps its people, shared boards and chat."</p>
                </div>
                <SetUpOrgButton org_id=id.clone() name=name.clone() />
            </section>
            <section class="card p-6 flex flex-col gap-4" aria-labelledby="op-title">
                <div>
                    <h2 id="op-title" class="text-base leading-[1.4] font-semibold">"People & portal access"</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{count}</p>
                </div>
                {(n > 0).then(|| view! {
                    <ul class="flex flex-col gap-4">
                        {users.into_iter().map(|u| view! {
                            <li class="flex items-center gap-2.5">
                                <span class="size-8 rounded-full bg-avatar text-ink grid place-items-center text-xs font-medium shrink-0" aria-hidden="true">{initials(&s(&u, "name"))}</span>
                                <div class="flex-1 min-w-0"><p class="text-sm leading-[1.5] font-semibold truncate">{s(&u, "name")}</p><p class="text-xs leading-[1.5] text-muted truncate">{s(&u, "email")}</p></div>
                                <span class="tag-done">"Joined"</span>
                            </li>
                        }).collect_view()}
                        {invites.into_iter().map(|i| view! {
                            <li class="flex items-center gap-2.5">
                                <span class="size-8 rounded-full bg-avatar text-ink grid place-items-center text-xs font-medium shrink-0" aria-hidden="true">{initials(&s(&i, "email"))}</span>
                                <div class="flex-1 min-w-0"><p class="text-sm leading-[1.5] font-semibold truncate">{s(&i, "email")}</p><p class="text-xs leading-[1.5] text-muted">"Invite pending"</p></div>
                                <span class="tag-warning">"Pending"</span>
                            </li>
                        }).collect_view()}
                    </ul>
                })}
            </section>
        }.into_any()
    };
    view! {
        <div class="grid gap-4 lg:grid-cols-[300px_minmax(0,1fr)] row-stretch">
            {list}
            <div class="flex flex-col gap-4 min-w-0">{body}</div>
        </div>
    }.into_any()
}

#[component]
fn SetUpOrgButton(org_id: String, name: String) -> impl IntoView {
    let pending = RwSignal::new(false);
    let navigate = use_navigate();
    view! {
        <button type="button" class="btn-primary self-start" disabled=move || pending.get() on:click=move |_| {
            pending.set(true);
            let (id, name, navigate) = (org_id.clone(), name.clone(), navigate.clone());
            spawn_local(async move {
                if let Some(v) = post_toast(format!("/api/client-orgs/{id}/setup"), json!({}), None).await {
                    let _ = name;
                    navigate(&format!("/team/clients?client={}", s(&v, "id")), Default::default());
                }
                pending.try_set(false);
            });
        }>{move || if pending.get() { "Setting up…" } else { "Set up as client" }}</button>
    }
}

// ───────────── ClientsAdmin (portal settings) ─────────────

/// Managers' Clients page (and an organisation's portal settings): one card per organisation, plus "Add a client".
fn clients_admin(orgs: Vec<Value>, boards: Vec<Value>, fin_clients: Option<Vec<Value>>, reload: Callback<()>) -> impl IntoView {
    let single = fin_clients.is_some();
    if single {
        return view! { <div class="space-y-4">{orgs.into_iter().map(|o| org_card(o, boards.clone(), fin_clients.clone(), true, reload)).collect_view()}</div> }.into_any();
    }
    let name = RwSignal::new(String::new());
    let msg = RwSignal::new(None::<(bool, String)>);
    let pending = RwSignal::new(false);
    let empty = orgs.is_empty();
    let add = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        pending.set(true);
        let n = name.get_untracked();
        spawn_local(async move {
            match api::post::<Value, _>("/api/client-orgs", &json!({ "name": n })).await {
                Ok(v) => { msg.try_set(Some((true, s(&v, "ok")))); name.try_set(String::new()); reload.run(()); }
                Err(e) => { msg.try_set(Some((false, e.error))); }
            }
            pending.try_set(false);
        });
    };
    view! {
        <div class="grid lg:grid-cols-[1fr_384px] gap-4 row-stretch">
            <div class="space-y-4">
                {empty.then(|| view! { <section class="card p-6 text-sm text-muted">"No clients yet. Add one to start sharing work with them."</section> })}
                {orgs.into_iter().map(|o| org_card(o, boards.clone(), None, true, reload)).collect_view()}
            </div>
            <section class="card p-6 flex flex-col gap-4">
                <h2 class="text-base font-semibold leading-[1.4] flex items-center gap-2"><Svg html=lucide(BUILDING, "size-4 text-brand-text") />"Add a client"</h2>
                <form on:submit=add class="flex flex-col gap-3">
                    <div><label class="label" for="org-name">"Organisation name"</label><input id="org-name" name="name" class="input" placeholder="e.g. Client C Ltd" required maxlength="80" prop:value=name on:input=move |e| name.set(event_target_value(&e)) /></div>
                    <button class="btn-primary btn-sm" disabled=move || pending.get()>"Add client"</button>
                    {move || msg.get().map(|(okk, m)| view! { <p role=if okk { "status" } else { "alert" } class=format!("text-xs leading-[1.5] {}", if okk { "text-delivered" } else { "text-delayed" })>{m}</p> })}
                </form>
                <p class="text-xs leading-[1.5] text-muted">"Client users are invite-only. Their access ends when you end it here, and they never see internal channels, costs, pay rates or other clients."</p>
            </section>
        </div>
    }.into_any()
}

/// The Msg line under a ClientsAdmin form.
fn msg_view(m: RwSignal<Option<(bool, String, Option<String>)>>) -> impl IntoView {
    move || m.get().map(|(okk, text, link)| view! {
        <p role=if okk { "status" } else { "alert" } class=format!("text-xs leading-[1.5] {}", if okk { "text-delivered" } else { "text-delayed" })>{text}</p>
        {link.map(|l| view! { <p class="text-xs leading-[1.5] text-muted break-all">"Dev only (no email configured): "<a class="text-brand-text underline" href=l.clone()>{l.clone()}</a></p> })}
    })
}
async fn form_post(path: String, body: Value, m: RwSignal<Option<(bool, String, Option<String>)>>) -> bool {
    match api::post::<Value, _>(&path, &body).await {
        Ok(v) => { m.try_set(Some((true, s(&v, "ok"), v["link"].as_str().map(String::from)))); true }
        Err(e) => { if !e.signed_out() { m.try_set(Some((false, e.error, None))); } false }
    }
}

fn org_card(org: Value, boards: Vec<Value>, fin_clients: Option<Vec<Value>>, show_people: bool, reload: Callback<()>) -> impl IntoView {
    let id = s(&org, "id");
    let name = s(&org, "name");
    let ended = b(&org, "accessEnded");
    let busy = RwSignal::new(false);
    let act = move |path: String, body: Value, okmsg: Option<String>| {
        busy.set(true);
        spawn_local(async move { if post_toast(path, body, okmsg).await.is_some() { reload.run(()); } busy.try_set(false); });
    };
    let shared: Vec<Value> = boards.iter().filter(|x| x["clientOrgId"].as_str() == Some(id.as_str()) && x["parentId"].is_null()).cloned().collect();
    let shareable: Vec<Value> = boards.iter().filter(|x| x["clientOrgId"].is_null() && x["parentId"].is_null()).cloned().collect();
    let subs_of = |bid: &str| boards.iter().filter(|x| x["parentId"].as_str() == Some(bid)).cloned().collect::<Vec<_>>();
    let waiting: Vec<(String, String, String)> = shared.iter().flat_map(|m| {
        let mut all = vec![m.clone()];
        all.extend(subs_of(&s(m, "id")));
        all.into_iter().flat_map(|bd| { let proj = if bd["parentId"].is_null() { s(&bd, "name") } else { format!("{} · {}", s(m, "name"), s(&bd, "name")) };
            arr(&bd, "tasks").into_iter().filter(|t| b(t, "waiting")).map(move |t| (s(&t, "id"), s(&t, "title"), format!("{} · {}", proj, s(&t, "waitingText")))).collect::<Vec<_>>() }).collect::<Vec<_>>()
    }).collect();
    let slug: String = { let mut x = String::new(); for ch in name.to_lowercase().chars() { if ch.is_ascii_alphanumeric() { x.push(ch) } else if !x.ends_with('-') { x.push('-') } } x.trim_matches('-').chars().take(40).collect() };
    let confirm_end = RwSignal::new(false);
    let inv_msg = RwSignal::new(None); let ch_msg = RwSignal::new(None); let up_msg = RwSignal::new(None);
    let (inv_email, ch_name, up_body, share_pick) = (RwSignal::new(String::new()), RwSignal::new(if arr(&org, "channels").is_empty() { slug.clone() } else { String::new() }), RwSignal::new(String::new()), RwSignal::new(String::new()));
    let sending = RwSignal::new(false);
    let section = "rounded-xl bg-surface-2/40 border border-line p-4 flex flex-col gap-3";
    let head = |title: String, count: Option<usize>, hint: String| view! {
        <div class="flex flex-col gap-0.5">
            <div class="flex items-center gap-2 min-h-[22px]"><h3 class="text-sm leading-[1.4] font-semibold">{title}</h3>{count.map(|c| view! { <span class="tag-progress font-medium leading-[1.3]">{c}</span> })}</div>
            <p class="text-xs leading-[1.5] text-muted">{hint}</p>
        </div>
    };
    let users = arr(&org, "users");
    let invites = arr(&org, "invites");
    let channels = arr(&org, "channels");
    let updates = arr(&org, "updates");
    let id_ = id.clone();
    let end_click = { let id = id.clone(); move |_| if ended { act(format!("/api/client-orgs/{id}/access"), json!({ "active": true }), Some("Access restored".into())) } else { confirm_end.set(true) } };
    let (id_i, id_c, id_u) = (id.clone(), id.clone(), id.clone());
    let shared_len = shared.len();
    let org_json = json!({ "id": id, "name": name });
    let all_boards = boards.clone();
    let shared2 = shared.clone();
    view! {
        <section class="card p-6 flex flex-col gap-5" aria-labelledby=format!("org-{id}")>
            <div class="flex flex-wrap items-center gap-3">
                <h2 id=format!("org-{id}") class="text-base leading-[1.4] font-semibold">{name.clone()}</h2>
                <span class=format!("{} font-medium leading-[1.3]", if ended { "tag-delayed" } else { "tag-done" })>{if ended { "Access ended" } else { "Portal active" }}</span>
                <span class="flex-1"></span>
                {fin_clients.map(|fc| { let id = id_.clone(); let cur = s(&org, "financeClientId"); view! {
                    <div class="flex items-center gap-2">
                        <label class="text-xs leading-[1.5] text-muted whitespace-nowrap" for=format!("fin-{id}")>"Invoices from"</label>
                        <select id=format!("fin-{id}") class="input w-[220px]" disabled=move || busy.get()
                            on:change={let id = id.clone(); move |e| { let v = event_target_value(&e); act(format!("/api/client-orgs/{id}/link"), json!({ "financeClientId": if v.is_empty() { Value::Null } else { json!(v) } }), None) }}>
                            <option value="" selected=cur.is_empty()>"Not linked"</option>
                            {fc.into_iter().map(|c| view! { <option value=s(&c, "id") selected=s(&c, "id") == cur>{s(&c, "name")}</option> }).collect_view()}
                        </select>
                    </div>
                }})}
                <button class="btn-secondary btn-sm" disabled=move || busy.get() on:click=end_click>{if ended { "Restore access" } else { "End access" }}</button>
            </div>
            <div class="grid md:grid-cols-2 gap-4">
                {show_people.then(|| view! {
                    <div class=section>
                        {head("People".into(), Some(users.len()), "Who can sign in to the portal.".into())}
                        {(users.is_empty() && invites.is_empty()).then(|| view! { <p class="text-xs text-muted">"Nobody yet."</p> })}
                        {users.iter().map(|u| { let (uid, un) = (s(u, "id"), s(u, "name")); let active = b(u, "active"); view! {
                            <div class="flex items-center gap-2 text-xs leading-[1.5]">
                                <div class="flex-1 min-w-0"><p class=format!("truncate {}", if active { "" } else { "line-through text-muted" })>{un.clone()}</p><p class="text-muted truncate">{s(u, "email")}</p></div>
                                {active.then(|| view! { <button class="btn-ghost btn-sm" disabled=move || busy.get() on:click=move |_| act(format!("/api/client-users/{uid}/remove"), json!({}), Some(format!("{un} removed")))>"Remove"</button> })}
                            </div>
                        }}).collect_view()}
                        {invites.iter().map(|i| { let iid = s(i, "id"); view! {
                            <div class="flex items-center gap-2 text-xs leading-[1.5]">
                                <div class="flex-1 min-w-0"><p class="truncate">{s(i, "email")}</p><p class="text-muted">{format!("Invited · expires {}", s(i, "expires"))}</p></div>
                                <button class="btn-ghost btn-sm" disabled=move || busy.get() on:click=move |_| act(format!("/api/client-invites/{iid}/revoke"), json!({}), Some("Invitation revoked".into()))>"Revoke"</button>
                            </div>
                        }}).collect_view()}
                        <form class="flex items-center gap-2" on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); let (id, em) = (id_i.clone(), inv_email.get_untracked()); spawn_local(async move { if form_post(format!("/api/client-orgs/{id}/invite"), json!({ "email": em }), inv_msg).await { inv_email.try_set(String::new()); reload.run(()); } }); }>
                            <input name="email" type="email" required aria-label="Email" class="input flex-1 min-w-0" placeholder="name@client.com" prop:value=inv_email on:input=move |e| inv_email.set(event_target_value(&e)) />
                            <button class="btn-primary btn-sm shrink-0"><Svg html=lucide(MAIL, "size-4") />"Invite"</button>
                        </form>
                        {msg_view(inv_msg)}
                    </div>
                })}
                <div class=section>
                    {head("Shared boards".into(), Some(shared.len()), "Clients see these boards and everything in them.".into())}
                    {shared.is_empty().then(|| view! { <p class="text-xs text-muted">"No boards shared."</p> })}
                    {shared.iter().map(|bd| { let (bid, bn) = (s(bd, "id"), s(bd, "name")); let n = subs_of(&bid).len(); let bid2 = bid.clone(); view! {
                        <div class="flex items-center gap-2 text-xs leading-[1.5]">
                            <div class="flex-1 min-w-0">
                                <a href=format!("/boards/{bid}") class="block truncate text-brand-text hover:underline">{bn.clone()}</a>
                                {(n > 0).then(|| view! { <p class="text-muted">{format!("{n} board{}", if n == 1 { "" } else { "s" })}</p> })}
                            </div>
                            <button class="btn-ghost btn-sm shrink-0" disabled=move || busy.get() on:click=move |_| act(format!("/api/boards/{bid2}/share"), json!({ "clientOrgId": null }), Some(format!("{bn} is no longer shared")))>"Unshare"</button>
                        </div>
                    }}).collect_view()}
                    {(!shareable.is_empty()).then(|| { let oid = id.clone(); view! {
                        <form class="flex items-center gap-2" on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); let pick = share_pick.get_untracked(); if !pick.is_empty() { act(format!("/api/boards/{pick}/share"), json!({ "clientOrgId": oid }), Some("Board shared".into())); } }>
                            <select name="board" aria-label="Board to share" class="input flex-1 min-w-0" on:change=move |e| share_pick.set(event_target_value(&e))>
                                <option value="" disabled selected>"Share a board…"</option>
                                {shareable.iter().map(|bd| view! { <option value=s(bd, "id")>{s(bd, "name")}</option> }).collect_view()}
                            </select>
                            <button class="btn-secondary btn-sm shrink-0" disabled=move || busy.get()><Svg html=lucide(lucide::PLUS, "size-4") />"Share"</button>
                        </form>
                    }})}
                    <p class="text-xs leading-[1.5] text-faint">"Boards are shared with their project."</p>
                </div>
                <div class=section>
                    {head("Shared channels".into(), Some(channels.len()), format!("Starts with owners and {name}’s people. Add teammates from the channel."))}
                    {channels.is_empty().then(|| view! { <p class="text-xs text-muted">"No channels yet."</p> })}
                    {channels.iter().map(|c| view! {
                        <div class="flex items-center gap-2 text-xs leading-[1.5]">
                            <a href=format!("/chat/{}", s(c, "id")) class="flex-1 min-w-0 truncate text-brand-text hover:underline inline-flex items-center gap-1"><Svg html=lucide(lucide::HASH, "size-3.5 shrink-0") />{s(c, "name")}</a>
                            <span class="text-muted whitespace-nowrap">{s(c, "meta")}</span>
                            <span class="tag-warning font-medium leading-[1.3]">"External"</span>
                        </div>
                    }).collect_view()}
                    <form class="flex items-center gap-2" on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); let (id, n) = (id_c.clone(), ch_name.get_untracked()); spawn_local(async move { if form_post(format!("/api/client-orgs/{id}/channel"), json!({ "name": n }), ch_msg).await { ch_name.try_set(String::new()); reload.run(()); } }); }>
                        <input name="name" aria-label="New channel name" class="input flex-1 min-w-0" placeholder="channel-name" required prop:value=ch_name on:input=move |e| ch_name.set(event_target_value(&e)) />
                        <button class="btn-secondary btn-sm shrink-0">"Create"</button>
                    </form>
                    {msg_view(ch_msg)}
                </div>
                <div class=section>
                    {head("Client approvals".into(), Some(waiting.len()), format!("Finished work {name} approves or sends back."))}
                    {waiting.is_empty().then(|| view! { <p class="text-xs leading-[1.5] text-muted">{format!("Nothing waiting for {name}. Send a finished task so they can approve it or ask for changes.")}</p> })}
                    {waiting.into_iter().map(|(tid, title, sub)| view! {
                        <div class="flex items-center gap-2 text-xs leading-[1.5]">
                            <div class="flex-1 min-w-0"><p class="truncate font-medium">{title}</p><p class="text-muted truncate">{sub}</p></div>
                            <button class="btn-ghost btn-sm shrink-0" disabled=move || busy.get() on:click=move |_| act(format!("/api/tasks/{tid}/withdraw-approval"), json!({}), Some("Withdrawn".into()))>"Withdraw"</button>
                        </div>
                    }).collect_view()}
                    {(shared_len > 0).then(|| view! { <button type="button" class="btn-secondary btn-sm self-start" on:click=move |_| sending.set(true)><Svg html=lucide(lucide::PLUS, "size-4") />"Send for approval"</button> })}
                </div>
                <div class=format!("{section} md:col-span-2")>
                    {head("Latest updates".into(), None, format!("Short notes {name} sees on their portal home."))}
                    {updates.is_empty().then(|| view! { <p class="text-xs text-muted">"No updates yet."</p> })}
                    {updates.iter().map(|u| view! { <p class="text-xs leading-[1.5] text-muted"><span class="text-faint tabular-nums">{s(u, "at")}</span>{format!(" · {}", s(u, "body"))}</p> }).collect_view()}
                    <form class="flex flex-col gap-2" on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); let (id, t) = (id_u.clone(), up_body.get_untracked()); spawn_local(async move { if form_post(format!("/api/client-orgs/{id}/updates"), json!({ "body": t }), up_msg).await { up_body.try_set(String::new()); reload.run(()); } }); }>
                        <textarea name="body" rows="2" maxlength="200" required aria-label="Update" class="textarea" placeholder=format!("Post an update {name} will see") prop:value=up_body on:input=move |e| up_body.set(event_target_value(&e))></textarea>
                        <button class="btn-secondary btn-sm self-end">"Post"</button>
                    </form>
                    {msg_view(up_msg)}
                </div>
            </div>
            {let org_json = org_json.clone(); move || confirm_end.get().then(|| { let id = s(&org_json, "id"); view! {
                <Confirm title=format!("End {}’s access?", s(&org_json, "name")) body="Everyone from this client is signed out and can’t sign in until you restore access." confirm_label="End access" danger=true
                    on_cancel=Callback::new(move |_| confirm_end.set(false))
                    on_confirm=Callback::new(move |_| { confirm_end.set(false); act(format!("/api/client-orgs/{id}/access"), json!({ "active": false }), Some("Access ended — everyone was signed out".into())); }) />
            }})}
            {move || sending.get().then(|| view! { <ApprovalDialog org=json!({ "id": s(&org_json, "id"), "name": s(&org_json, "name") }) shared=shared2.clone() all=all_boards.clone() close=Callback::new(move |_| sending.set(false)) reload=reload /> })}
        </section>
    }
}

#[component]
fn ApprovalDialog(org: Value, shared: Vec<Value>, all: Vec<Value>, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let (oid, oname) = (s(&org, "id"), s(&org, "name"));
    let groups: Vec<(String, Vec<(Value, String)>)> = shared.iter().map(|m| {
        let mut bs = vec![];
        if arr(m, "tasks").iter().any(|t| !b(t, "waiting")) { bs.push((m.clone(), format!("{} (project)", s(m, "name")))); }
        for x in all.iter().filter(|x| x["parentId"].as_str() == Some(s(m, "id").as_str())) { bs.push((x.clone(), s(x, "name"))); }
        (s(m, "name"), bs)
    }).filter(|g| !g.1.is_empty()).collect();
    let options: Vec<Value> = groups.iter().flat_map(|g| g.1.iter().map(|x| x.0.clone())).collect();
    let board_id = RwSignal::new(String::new());
    let task_id = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let opts = StoredValue::new(options);
    let tasks = move || opts.with_value(|o| o.iter().find(|x| s(x, "id") == board_id.get()).map(|x| arr(x, "tasks").into_iter().filter(|t| !b(t, "waiting")).collect::<Vec<_>>()));
    let task_title = move || tasks().and_then(|t| t.into_iter().find(|x| s(x, "id") == task_id.get()).map(|x| s(&x, "title")));
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if task_title().is_none() { return; }
        pending.set(true);
        let (oid, body) = (oid.clone(), json!({ "taskId": task_id.get_untracked(), "note": note.get_untracked().trim() }));
        spawn_local(async move {
            if post_toast(format!("/api/client-orgs/{oid}/approval"), body, None).await.is_some() { close.run(()); reload.run(()); }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title="Send for approval" description=format!("{oname} gets a card they can approve or send back with changes.") size="520" close=close>
            <form on:submit=submit class="flex flex-col gap-4">
                <div class="flex flex-col gap-1.5">
                    <label class="label" for="ap-b">"Step 1 · Project"</label>
                    <select id="ap-b" class="input" autofocus on:change=move |e| { board_id.set(event_target_value(&e)); task_id.set(String::new()); }>
                        <option value="" disabled selected>"Pick a project…"</option>
                        {groups.into_iter().map(|(gname, bs)| view! { <optgroup label=gname>{bs.into_iter().map(|(x, l)| view! { <option value=s(&x, "id")>{l}</option> }).collect_view()}</optgroup> }).collect_view()}
                    </select>
                </div>
                <div class="flex flex-col gap-1.5">
                    <label class="label" for="ap-t">"Step 2 · Deliverable"</label>
                    {move || { let t = tasks(); let none = t.is_none(); view! {
                        <select id="ap-t" class="input" disabled=none on:change=move |e| task_id.set(event_target_value(&e))>
                            <option value="" disabled selected>{match &t { None => "Pick a project first", Some(l) if l.is_empty() => "No open tasks on this project", _ => "Pick a task…" }}</option>
                            {t.clone().unwrap_or_default().into_iter().map(|x| view! { <option value=s(&x, "id")>{s(&x, "title")}</option> }).collect_view()}
                        </select>
                    }}}
                </div>
                <div class="flex flex-col gap-1.5">
                    <label class="label" for="ap-n">{format!("Message to {oname} ")}<span class="text-faint font-normal">"(optional)"</span></label>
                    <input id="ap-n" class="input" maxlength="120" placeholder="e.g. Demo link + 4 screenshots" prop:value=note on:input=move |e| note.set(event_target_value(&e)) />
                </div>
                <div class="rounded-xl bg-surface-2/40 border border-line p-3 flex flex-col gap-2" aria-live="polite">
                    <p class="text-xs leading-[1.5] text-muted">{format!("What {oname} sees")}</p>
                    <p class="text-sm leading-[1.5] font-semibold break-words">{move || match task_title() { Some(t) => view! { {t} }.into_any(), None => view! { <span class="text-faint font-normal">"Deliverable title"</span> }.into_any() }}</p>
                    {move || (!note.get().trim().is_empty()).then(|| view! { <p class="text-xs leading-[1.5] text-muted break-words">{note.get().trim().to_string()}</p> })}
                    <span class="flex items-center gap-2" aria-hidden="true">
                        <span class="tag-done font-medium leading-[1.3]">"Approve"</span>
                        <span class="tag-warning font-medium leading-[1.3]">"Request changes"</span>
                    </span>
                </div>
                <div class="flex items-center justify-end gap-2 pt-1">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button class="btn-primary btn-sm" disabled=move || task_title().is_none() || pending.get()>"Send for approval"</button>
                </div>
            </form>
        </Modal>
    }
}
