//! People → Contractors (src/app/(app)/team/subcontractors/page.tsx and components/subcontractors/SubkPeople.tsx).
//! Owners and Finance see the list and each contractor's onboarding, pay, invoices and details; only owners act.
//! Not ported: starting a new contract from a template inside the dialog (link an existing one instead) and the Wise
//! bank details form. Desktop layout only.
use crate::clients::{arr, b, client_list, post_toast, s};
use crate::projects::Modal;
use crate::{api, ui::{self, lucide, Confirm, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::{json, Value};

const BASE: &str = "/team/subcontractors";
const TEXT_LINK: &str = "self-start inline-flex items-center min-h-11 -my-2.5 text-sm font-semibold text-brand-text hover:underline disabled:opacity-60";
const FIELD: &str = "flex flex-col gap-1.5 min-w-0";

#[component]
pub fn SubkPage() -> impl IntoView {
    crate::clients::toasts();
    let query = use_query_map();
    let data = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    let id = Memo::new(move |_| query.with(|q| q.get("id").unwrap_or_default()));
    Effect::new(move |_| {
        let id = id.get();
        tick.track();
        spawn_local(async move {
            let url = if id.is_empty() { "/api/subcontractors".to_string() } else { format!("/api/subcontractors?id={}", js_sys::encode_uri_component(&id)) };
            match api::get::<Value>(&url).await {
                Ok(v) => { error.try_set(None); data.try_set(Some(v)); }
                Err(e) if e.signed_out() => {}
                Err(e) if e.status == 403 => { let _ = window().location().replace("/dashboard"); }
                Err(e) if e.status == 404 => { error.try_set(Some("This page could not be found.".into())); }
                Err(e) => { error.try_set(Some(e.error)); }
            }
        });
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    document().set_title("Contractors");
    view! {
        {move || match (data.get(), error.get()) {
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e}</p></div> }.into_any(),
            (None, None) => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
            (Some(d), None) => page(d, reload),
        }}
    }
}

#[component]
fn AddButton() -> impl IntoView {
    view! {
        <span class="relative inline-flex group/tip">
            <a href="/contracts/new?subcontractor=new" class="btn-primary btn-sm" aria-describedby="add-subk-tip"><Svg html=lucide(lucide::PLUS, "size-4") />"Add contractor"</a>
            <span id="add-subk-tip" role="tooltip"
                class="pointer-events-none absolute top-full left-1/2 -translate-x-1/2 mt-2 z-40 whitespace-nowrap rounded-lg bg-surface-2 border border-hover-strong px-2.5 py-1.5 text-xs leading-[1.5] text-fg shadow-[0_8px_24px_-4px_rgba(0,0,0,0.45)] opacity-0 transition-opacity group-hover/tip:opacity-100 group-focus-within/tip:opacity-100">
                "Start with contract"
            </span>
        </span>
    }
}

fn page(d: Value, reload: Callback<()>) -> AnyView {
    let owner = b(&d, "owner");
    let mut tabs = vec![("/team", "Members", false)];
    if b(&d, "clientsTab") { tabs.push(("/team/clients", "Clients", false)); }
    tabs.push((BASE, "Contractors", true));
    let items = arr(&d, "items");
    let body = if items.is_empty() {
        view! {
            <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
                <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=lucide(lucide::USERS, "size-6 text-brand-text") /></span>
                    <h3 class="text-base leading-[1.4] font-semibold text-fg">"No contractors yet"</h3>
                    <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{if owner { "Add a freelancer or a company you work with. They sign a contract, track time like a member and send you invoices here." } else { "Owners add contractors here. Their invoices come to Finance → Bills." }}</p>
                    {owner.then(|| view! { <div class="flex flex-wrap justify-center gap-2"><AddButton /></div> })}
                </div>
            </section>
        }.into_any()
    } else {
        view! {
            <div class="grid gap-4 lg:grid-cols-[300px_minmax(0,1fr)] row-stretch">
                {client_list(items, "Contractors")}
                {(!d["detail"].is_null()).then(|| detail(&d, reload))}
            </div>
        }.into_any()
    };
    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
                <div class="mr-auto min-w-0 lg:flex-1">
                    <h1 class="h1">"People"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">"Contractors work like members — boards, tasks, chat and time tracking — and are paid through the invoices they send in Omnexiar, not payroll."</span></p>
                </div>
                {owner.then(|| view! { <AddButton /> })}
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

fn dl(rows: Vec<Value>) -> impl IntoView {
    rows.into_iter().map(|r| view! {
        <div class="flex flex-col min-w-0"><dt class="text-xs text-muted">{r[0].as_str().unwrap_or_default().to_string()}</dt><dd class="break-words">{r[1].as_str().unwrap_or_default().to_string()}</dd></div>
    }).collect_view()
}

fn detail(d: &Value, reload: Callback<()>) -> AnyView {
    let x = d["detail"].clone();
    let owner = b(d, "owner");
    let id = s(&x, "id");
    let name = s(&x, "legalName");
    let current = x["current"].as_u64().map(|v| v as usize);
    let steps = arr(&x, "steps");
    let invoices = arr(&x, "invoices");
    let pay = x["pay"].clone();
    let user = x["user"].clone();
    view! {
        <div class="flex flex-col gap-4 min-w-0">
            <div class="flex flex-wrap items-start gap-3">
                <div class="mr-auto min-w-0">
                    <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] flex flex-wrap items-center gap-x-3 gap-y-1 break-words">{name.clone()}<span class=format!("{} text-xs font-medium tracking-normal", s(&x, "tag"))>{s(&x, "status")}</span></h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1 break-words">{s(&x, "sub")}</p>
                </div>
                {owner.then(|| view! { <EditButton id=id.clone() initial=x["edit"].clone() boards=arr(d, "boards") reload=reload /> })}
                {(owner && !b(&x, "ended")).then(|| view! { <SubkAction id=id.clone() kind="end" name=name.clone() reload=reload /> })}
                {owner.then(|| view! { <SubkAction id=id.clone() kind="delete" name=name.clone() reload=reload /> })}
            </div>

            <section class="card p-6 flex flex-col gap-4" aria-labelledby="sk-ob">
                <div>
                    <h2 id="sk-ob" class="text-base leading-[1.4] font-semibold">"Onboarding"</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{s(&x, "progress")}</p>
                </div>
                <ol class="grid gap-3 md:grid-cols-3">
                    {steps.into_iter().enumerate().map(|(i, st)| {
                        let on = current == Some(i);
                        let done = b(&st, "done");
                        let marker = if done {
                            view! { <span class="size-5 rounded-full grid place-items-center bg-delivered text-ink" aria-hidden="true"><Svg html=ui::lucide_w(lucide::CHECK, "size-3.5", 3.0) /></span> }.into_any()
                        } else {
                            view! { <span class=format!("size-5 rounded-full grid place-items-center text-xs font-semibold {}", if on { "bg-brand text-white" } else { "bg-hover text-muted" }) aria-hidden="true">{i + 1}</span> }.into_any()
                        };
                        let a = st["action"].clone();
                        let action = match s(&a, "type").as_str() {
                            "invite" => Some(view! { <SubkAction id=id.clone() kind="invite" name=name.clone() reload=reload /> }.into_any()),
                            "start" => Some(view! { <LinkContractButton id=id.clone() contracts=arr(d, "contracts") reload=reload /> }.into_any()),
                            "send" => Some(view! { <span class="flex flex-wrap gap-x-4"><SubkAction id=id.clone() kind="send" name=name.clone() reload=reload /><a href=s(&a, "href") class=TEXT_LINK>"Open contract"</a></span> }.into_any()),
                            "open" => Some(view! { <a href=s(&a, "href") class=TEXT_LINK>"Open contract"</a> }.into_any()),
                            _ => None,
                        };
                        view! {
                            <li aria-current=on.then_some("step") class=format!("rounded-xl p-4 flex flex-col gap-2 min-w-0 {}", if on { "bg-brand-subtle border border-brand" } else { "bg-surface-2" })>
                                <span class="flex items-center gap-2">
                                    {marker}
                                    <span class=format!("text-sm font-semibold {}", if !done && !on { "text-muted" } else { "" })>{s(&st, "title")}{done.then(|| view! { <span class="sr-only">" · done"</span> })}</span>
                                </span>
                                <span class="text-xs leading-[1.5] text-muted break-words">{s(&st, "body")}</span>
                                {action}
                            </li>
                        }
                    }).collect_view()}
                </ol>
            </section>

            {(!pay.is_null()).then(|| { let items = arr(&pay, "items"); view! {
                <section class="card p-6 flex flex-col gap-3" aria-labelledby="sk-pay">
                    <h2 id="sk-pay" class="text-base leading-[1.4] font-semibold">"How they’re paid"</h2>
                    <dl class="grid gap-x-6 gap-y-2 sm:grid-cols-2 text-sm">{dl(arr(&pay, "rows"))}</dl>
                    {(!items.is_empty()).then(|| view! {
                        <ul class="flex flex-col">
                            {items.into_iter().map(|it| view! {
                                <li class="border-t border-line py-3 flex flex-wrap items-center gap-x-3 gap-y-1">
                                    <span class="flex-1 min-w-[160px] text-sm font-medium break-words">{s(&it, "title")}<span class="block text-xs text-muted font-normal">{s(&it, "due")}</span></span>
                                    <span class="text-sm tabular-nums">{s(&it, "amount")}</span>
                                    <span class=s(&it, "tag")>{s(&it, "label")}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    })}
                </section>
            }})}

            <section class="card p-6 flex flex-col gap-3" aria-labelledby="sk-inv">
                <h2 id="sk-inv" class="text-base leading-[1.4] font-semibold">"Invoices"</h2>
                {if invoices.is_empty() { view! { <p class="text-xs text-muted">"No invoices sent yet."</p> }.into_any() } else { view! {
                    <ul class="flex flex-col">
                        {invoices.into_iter().map(|i| {
                            let inner = view! { <span class="flex-1 min-w-[120px] text-sm font-medium">{s(&i, "number")}<span class="block text-xs text-muted font-normal">{s(&i, "sent")}</span></span><span class="text-sm tabular-nums">{s(&i, "amount")}</span><span class=s(&i, "tag")>{s(&i, "label")}</span> };
                            view! { <li class="border-t border-line">{match i["href"].as_str() {
                                Some(h) => view! { <a href=h.to_string() class="py-3 flex flex-wrap items-center gap-x-3 gap-y-1 hover:bg-surface-2/60">{inner}</a> }.into_any(),
                                None => view! { <div class="py-3 flex flex-wrap items-center gap-x-3 gap-y-1">{inner}</div> }.into_any(),
                            }}</li> }
                        }).collect_view()}
                    </ul>
                }.into_any() }}
            </section>

            <section class="card p-6 flex flex-col gap-3" aria-labelledby="sk-det">
                <h2 id="sk-det" class="text-base leading-[1.4] font-semibold">"Details"</h2>
                <dl class="grid gap-x-6 gap-y-2 sm:grid-cols-2 text-sm">
                    {dl(arr(&x, "details"))}
                    {(!user.is_null()).then(|| view! {
                        <div class="flex flex-col gap-1 min-w-0 sm:col-span-2">
                            <dt class="text-xs text-muted">{if owner { view! { <label for="sk-mgr">"Manager"</label> }.into_any() } else { "Manager".into_any() }}</dt>
                            <dd>{if owner { view! { <ManagerSelect user=user.clone() managers=arr(d, "managers") reload=reload /> }.into_any() } else {
                                user["managerName"].as_str().map(String::from).unwrap_or_else(|| "No manager (owners approve their time)".into()).into_any() }}</dd>
                        </div>
                    })}
                    <div class="flex flex-col min-w-0 sm:col-span-2">
                        <dt class="text-xs text-muted">"Bank details (Wise)"</dt>
                        <dd class="flex flex-wrap items-center gap-x-4 gap-y-2"><span>{s(&x, "bank")}</span>
                            <crate::wise_ui::BankDetailsButton payee="subcontractor" target=s(&x, "id") has=b(&x["wise"], "has") wise=b(&x["wise"], "ready") currency=s(&x["wise"], "currency") done=reload /></dd>
                    </div>
                </dl>
            </section>
        </div>
    }.into_any()
}

/// Owners pick who approves the contractor's time (no manager = owners approve), as in the member drawer.
#[component]
fn ManagerSelect(user: Value, managers: Vec<Value>, reload: Callback<()>) -> impl IntoView {
    let uid = s(&user, "id");
    let value = s(&user, "managerId");
    view! {
        <select id="sk-mgr" class="input max-w-xs" on:change=move |e| {
            let v = event_target_value(&e);
            let uid = uid.clone();
            spawn_local(async move {
                if post_toast(format!("/api/people/{uid}/manager"), json!({ "managerId": if v.is_empty() { Value::Null } else { json!(v) } }), None).await.is_some() { reload.run(()); }
            });
        }>
            <option value="" selected=value.is_empty()>"No manager (owners approve)"</option>
            {managers.into_iter().map(|m| { let mid = s(&m, "id"); let sel = mid == value; view! { <option value=mid selected=sel>{s(&m, "name")}</option> } }).collect_view()}
        </select>
    }
}

/// One-click actions: Send for signature · Resend invite · End contract · Delete.
#[component]
fn SubkAction(id: String, kind: &'static str, name: String, reload: Callback<()>) -> impl IntoView {
    let pending = RwSignal::new(false);
    let ask = RwSignal::new(false);
    let navigate = use_navigate();
    let go = {
        let id = id.clone();
        Callback::new(move |_: ()| {
            let (id, navigate) = (id.clone(), navigate.clone());
            pending.set(true);
            spawn_local(async move {
                let r = post_toast(format!("/api/subcontractors/{id}/{kind}"), json!({}), None).await;
                pending.try_set(false);
                if let Some(v) = r {
                    if let Some(l) = v["link"].as_str() { crate::clients::toasts().info(format!("Dev only (no email configured): {l}")); }
                    if kind == "delete" { navigate(BASE, Default::default()); }
                    reload.run(());
                }
            });
        })
    };
    let label = match kind { "send" => "Send for signature", "invite" => "Resend invite", "delete" => "Delete", _ => "End contract" };
    let danger = kind == "end" || kind == "delete";
    let (title, body, confirm) = match kind {
        "end" => (format!("End {name}?"), "They can’t start new invoices. Invoices already sent can still be approved and paid. Their account is deactivated and they’re signed out everywhere.", "End"),
        _ => (format!("Delete {name}?"), "Removes the contractor with their payment schedule and any invoices that weren’t approved. Their account is deactivated. Anyone with approved or paid invoices can only be ended.", "Delete"),
    };
    view! {
        <button type="button" disabled=move || pending.get() class=if danger { "btn-ghost btn-sm text-delayed" } else { TEXT_LINK }
            on:click=move |_| if danger { ask.set(true) } else { go.run(()) }>{move || if pending.get() { "Working…" } else { label }}</button>
        {move || ask.get().then(|| view! {
            <Confirm title=title.clone() body=body confirm_label=confirm danger=true
                on_cancel=Callback::new(move |_| ask.set(false))
                on_confirm=Callback::new(move |_| { ask.set(false); go.run(()); }) />
        })}
    }
}

/// "Start contract": link an existing Hourly, Fixed price or Milestones contract.
#[component]
fn LinkContractButton(id: String, contracts: Vec<Value>, reload: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let pick = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let contracts = StoredValue::new(contracts);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let c = pick.get_untracked();
        if c.is_empty() { err.set(Some("Pick the contract".into())); return; }
        let id = id.clone();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/subcontractors/{id}/contract"), &json!({ "mode": "existing", "contractId": c })).await {
                Ok(v) => { crate::clients::toasts().success(v["ok"].as_str().unwrap_or("Contract updated.").to_string()); open.try_set(false); reload.run(()); }
                Err(e) => { err.try_set(Some(e.error)); }
            }
            pending.try_set(false);
        });
    };
    view! {
        <button type="button" class=TEXT_LINK on:click=move |_| { pick.set(String::new()); err.set(None); open.set(true); }>"Start contract"</button>
        {move || open.get().then(|| { let submit = submit.clone(); view! {
            <Modal title="Contract".to_string() description="The signed contract sets how they’re paid: an hourly rate, a fixed price or milestones.".to_string() size="600" close=Callback::new(move |_| open.set(false))>
                <form on:submit=submit class="flex flex-col gap-5" novalidate>
                    <div class=FIELD>
                        <label class="label" for="sk-contract">"Contract (Hourly, Fixed price or Milestones)"</label>
                        <select id="sk-contract" class="input" on:change=move |e| pick.set(event_target_value(&e))>
                            <option value="">"Pick a contract…"</option>
                            {contracts.get_value().into_iter().map(|c| view! { <option value=s(&c, "id")>{s(&c, "label")}</option> }).collect_view()}
                        </select>
                        {contracts.with_value(|c| c.is_empty()).then(|| view! { <p class="text-xs text-muted">"No unlinked Hourly, Fixed price or Milestones contracts yet."</p> })}
                        <p class="text-xs leading-[1.5] text-muted">"To start a new one, make it in Contracts → New contract, then link it here."</p>
                    </div>
                    {move || err.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                    <div class="flex justify-end gap-3">
                        <button type="button" class="btn-secondary btn-sm" on:click=move |_| open.set(false)>"Cancel"</button>
                        <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get()>{move || if pending.get() { "Saving…" } else { "Save contract" }}</button>
                    </div>
                </form>
            </Modal>
        }})}
    }
}

/// Edit details (the email can't change).
#[component]
fn EditButton(id: String, initial: Value, boards: Vec<Value>, reload: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let initial = StoredValue::new(initial);
    let boards = StoredValue::new(boards);
    let id = StoredValue::new(id);
    view! {
        <button type="button" class="btn-secondary btn-sm" on:click=move |_| open.set(true)>"Edit details"</button>
        {move || open.get().then(|| view! { <EditDialog id=id.get_value() initial=initial.get_value() boards=boards.get_value() close=Callback::new(move |_| open.set(false)) reload=reload /> })}
    }
}

#[component]
fn EditDialog(id: String, initial: Value, boards: Vec<Value>, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let kind = RwSignal::new(s(&initial, "kind"));
    let name = RwSignal::new(s(&initial, "name"));
    let legal = RwSignal::new(s(&initial, "legalName"));
    let cno = RwSignal::new(s(&initial, "companyNumber"));
    let tax = RwSignal::new(s(&initial, "taxId"));
    let addr = RwSignal::new(s(&initial, "address"));
    let picked = RwSignal::new(initial["boardIds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default());
    let err = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let company = kind.get_untracked() == "COMPANY";
        if company && legal.get_untracked().trim().is_empty() { err.set(Some("Enter the company’s registered name.".into())); return; }
        if name.get_untracked().trim().chars().count() < 2 { err.set(Some(if company { "Enter the contact’s name." } else { "Enter their name." }.into())); return; }
        let body = json!({ "kind": kind.get_untracked(), "name": name.get_untracked(), "legalName": legal.get_untracked(), "companyNumber": cno.get_untracked(),
            "taxId": tax.get_untracked(), "address": addr.get_untracked(), "boardIds": picked.get_untracked() });
        let id = id.clone();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/subcontractors/{id}"), &body).await {
                Ok(v) => { crate::clients::toasts().success(v["ok"].as_str().unwrap_or("Saved.").to_string()); close.run(()); reload.run(()); }
                Err(e) => { err.try_set(Some(e.error)); }
            }
            pending.try_set(false);
        });
    };
    let company = Signal::derive(move || kind.get() == "COMPANY");
    view! {
        <Modal title="Edit contractor".to_string() size="600" close=close>
            <form on:submit=submit class="flex flex-col gap-5" novalidate>
                <div class="flex flex-col gap-5 min-w-0">
                    <div class="grid grid-cols-2 gap-1 p-1 rounded-full bg-black/25 border border-line-strong" role="radiogroup" aria-label="Individual or company">
                        {[("INDIVIDUAL", "Individual"), ("COMPANY", "Company")].into_iter().map(|(k, l)| view! {
                            <button type="button" role="radio" aria-checked=move || (kind.get() == k).to_string() on:click=move |_| kind.set(k.into())
                                class=move || format!("h-9 rounded-full text-sm font-semibold transition-colors {}", if kind.get() == k { "bg-brand text-white" } else { "text-muted hover:text-fg" })>{l}</button>
                        }).collect_view()}
                    </div>
                    <div class="grid gap-x-4 gap-y-4 sm:grid-cols-2">
                        <ContractorFields company=company name=name legal=legal cno=cno tax=tax email=s(&initial, "email") />
                        <div class=format!("{FIELD} sm:col-span-2")>
                            <label class="label" for="sk-addr">"Address "<span class="text-faint font-normal">"(optional)"</span></label>
                            <input id="sk-addr" class="input" maxlength=300 prop:value=addr on:input=move |e| addr.set(event_target_value(&e)) />
                        </div>
                    </div>
                    {(!boards.is_empty()).then(|| view! {
                        <fieldset class="flex flex-col gap-2 min-w-0">
                            <legend class="label mb-2">"Projects they work on "<span class="text-faint font-normal">"(optional)"</span></legend>
                            <div class="flex flex-wrap gap-2 max-h-40 overflow-y-auto">
                                {boards.iter().map(|bd| {
                                    let bid = s(bd, "id");
                                    let (b1, b2) = (bid.clone(), bid.clone());
                                    let on = Signal::derive(move || picked.with(|p| p.contains(&b1)));
                                    view! {
                                        <button type="button" role="checkbox" aria-checked=move || on.get().to_string()
                                            on:click=move |_| picked.update(|p| if p.contains(&b2) { p.retain(|x| x != &b2) } else { p.push(b2.clone()) })
                                            class=move || format!("h-9 max-w-full inline-flex items-center gap-2 px-3.5 rounded-full border text-sm font-medium transition-colors {}", if on.get() { "border-brand bg-progress-bg text-fg" } else { "border-line-strong bg-black/20 text-muted hover:text-fg" })>
                                            {move || if on.get() { view! { <Svg html=lucide(lucide::CHECK, "size-3.5 shrink-0 text-brand-text") /> }.into_any() } else { view! { <Svg html=lucide(lucide::PLUS, "size-3.5 shrink-0") /> }.into_any() }}
                                            <span class="truncate">{s(bd, "name")}</span>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </fieldset>
                    })}
                </div>
                {move || err.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex justify-end gap-3">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get()>{move || if pending.get() { "Saving…" } else { "Save" }}</button>
                </div>
            </form>
        </Modal>
    }
}

/// The name / email / legal / company number / tax fields, ordered by kind.
#[component]
fn ContractorFields(company: Signal<bool>, name: RwSignal<String>, legal: RwSignal<String>, cno: RwSignal<String>, tax: RwSignal<String>, email: String) -> impl IntoView {
    let text = move |id: &'static str, label: String, sig: RwSignal<String>, max: i32, wide: bool| view! {
        <div class=format!("{FIELD} {}", if wide { "sm:col-span-2" } else { "" })>
            <label class="label" for=id>{label}</label>
            <input id=id class="input" maxlength=max prop:value=sig on:input=move |e| sig.set(event_target_value(&e)) autocomplete="off" />
        </div>
    };
    let optional_tax = move || view! {
        <div class=FIELD><label class="label" for="sk-tax">"VAT / tax number "<span class="text-faint font-normal">"(optional)"</span></label>
            <input id="sk-tax" class="input" maxlength=40 prop:value=tax on:input=move |e| tax.set(event_target_value(&e)) /></div>
    };
    move || {
        let email_f = view! { <div class=FIELD><label class="label" for="sk-email">"Email"</label><input id="sk-email" class="input" type="email" value=email.clone() disabled /></div> };
        if company.get() {
            view! {
                {text("sk-legal", "Registered company name".into(), legal, 160, true)}
                {text("sk-name", "Contact name".into(), name, 100, false)}
                {email_f}
                {text("sk-cno", "Company number".into(), cno, 40, false)}
                {optional_tax()}
            }.into_any()
        } else {
            view! {
                {text("sk-name", "Name".into(), name, 100, false)}
                {email_f}
                {text("sk-legal", "Legal name (if different)".into(), legal, 160, false)}
                {optional_tax()}
            }.into_any()
        }
    }
}
