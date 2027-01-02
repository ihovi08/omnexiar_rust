//! Finance, part 1 (src/app/(app)/finance/page.tsx; components/finance/InvoicesTab.tsx, FinanceClient.tsx). Figma 06 ·
//! Finance — Invoices (2072:4730) and overdue · record payment (2365:15569). The server sends display-ready text; the
//! invoice editor is in finance_editor.rs. Profit, Payroll, Budgets, Bills and Expense claims come in later parts.
//! "Send reminder" emails the client now (POST /api/invoices/{id}/remind, email_invoices.rs on the server).
use crate::{api, contracts::editor::client_picker, finance_math as fm, projects::Modal, ui::{self, fill, lucide, Confirm, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::{json, Value};

#[path = "finance_editor.rs"]
pub mod editor;
#[path = "finance_profit.rs"]
pub mod profit;
#[path = "finance_budgets.rs"]
pub mod budgets;
#[path = "finance_staff.rs"]
pub mod staff;
#[path = "finance_payroll.rs"]
pub mod payroll;
#[path = "finance_bills.rs"]
pub mod bills;
#[path = "finance_expenses.rs"]
pub mod expenses;

pub(crate) fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
pub(crate) fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }
pub(crate) fn i(v: &Value, k: &str) -> i64 { v[k].as_i64().unwrap_or(0) }
pub(crate) fn arr(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }
fn enc(s: &str) -> String { js_sys::encode_uri_component(s).as_string().unwrap_or_default() }

pub(crate) async fn call(t: ui::Toasts, path: String, body: Value) -> Option<Value> {
    match api::post::<Value, _>(&path, &body).await {
        Ok(v) => Some(v),
        Err(e) => { if !e.signed_out() { t.error(e.error); } None }
    }
}

/// WalletFill (src/components/ui/fill-icons.tsx).
const WALLET_FILL: (&str, &str) = ("0 0 24 24", "M20.25 6H5.25C5.05109 6 4.86032 5.92098 4.71967 5.78033C4.57902 5.63968 4.5 5.44891 4.5 5.25C4.5 5.05109 4.57902 4.86032 4.71967 4.71967C4.86032 4.57902 5.05109 4.5 5.25 4.5H18C18.1989 4.5 18.3897 4.42098 18.5303 4.28033C18.671 4.13968 18.75 3.94891 18.75 3.75C18.75 3.55109 18.671 3.36032 18.5303 3.21967C18.3897 3.07902 18.1989 3 18 3H5.25C4.65326 3 4.08097 3.23705 3.65901 3.65901C3.23705 4.08097 3 4.65326 3 5.25V17.25C3 17.8467 3.23705 18.419 3.65901 18.841C4.08097 19.2629 4.65326 19.5 5.25 19.5H20.25C20.6478 19.5 21.0294 19.342 21.3107 19.0607C21.592 18.7794 21.75 18.3978 21.75 18V7.5C21.75 7.10218 21.592 6.72064 21.3107 6.43934C21.0294 6.15804 20.6478 6 20.25 6ZM16.875 13.5C16.6525 13.5 16.435 13.434 16.25 13.3104C16.065 13.1868 15.9208 13.0111 15.8356 12.8055C15.7505 12.6 15.7282 12.3738 15.7716 12.1555C15.815 11.9373 15.9222 11.7368 16.0795 11.5795C16.2368 11.4222 16.4373 11.315 16.6555 11.2716C16.8738 11.2282 17.1 11.2505 17.3055 11.3356C17.5111 11.4208 17.6868 11.565 17.8104 11.75C17.934 11.935 18 12.1525 18 12.375C18 12.6734 17.8815 12.9595 17.6705 13.1705C17.4595 13.3815 17.1734 13.5 16.875 13.5Z");
const EMPTY_PRIMARY: &str = "inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600";
const EMPTY_GHOST: &str = "inline-flex items-center justify-center h-control px-4 rounded-full text-brand-text text-xs leading-[1.3] font-medium hover:bg-surface-2";
pub(crate) const MENU_ITEM: &str = "w-full flex items-center gap-2.5 px-2.5 min-h-11 py-2 rounded text-left text-xs leading-[1.5] text-fg hover:bg-surface-2 focus-visible:bg-surface-2 disabled:opacity-50 disabled:hover:bg-transparent";
const FILTERS: [(&str, &str); 5] = [("all", "All"), ("draft", "Drafts"), ("sent", "Sent"), ("overdue", "Overdue"), ("paid", "Paid")];

fn href(filter: &str, inv: Option<&str>) -> String {
    let mut q = vec![];
    if filter != "all" { q.push(format!("status={filter}")); }
    if let Some(i) = inv { q.push(format!("inv={}", enc(i))); }
    if q.is_empty() { "/finance".into() } else { format!("/finance?{}", q.join("&")) }
}

/// The Toggle from components/settings/ui.tsx.
pub(crate) fn toggle(on: bool, label: String, disabled: bool, change: impl Fn(bool) + 'static) -> impl IntoView {
    view! {
        <button type="button" role="switch" aria-checked=on.to_string() aria-label=label disabled=disabled on:click=move |_| change(!on)
            class=format!("relative shrink-0 rounded-full transition-colors duration-300 disabled:cursor-not-allowed disabled:opacity-50 after:absolute after:-inset-x-1 after:content-[''] h-5 w-9 after:-inset-y-3 {}", if on { "bg-brand" } else { "bg-line-strong" })>
            <span class=format!("absolute top-0.5 rounded-full bg-white shadow transition-[left] duration-300 size-4 {}", if on { "left-[18px]" } else { "left-0.5" })></span>
        </button>
    }
}

/// ⋯ More menu: opens above the button, Esc or a click outside closes it.
pub(crate) fn more_menu(label: String, width: &'static str, up: bool, items: impl Fn(Callback<()>) -> AnyView + Send + Sync + 'static) -> impl IntoView {
    let open = RwSignal::new(false);
    let close = Callback::new(move |_| open.set(false));
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" && open.get_untracked() { open.set(false) });
    on_cleanup(move || esc.remove());
    let pos = if up { "bottom-full mb-1" } else { "top-full mt-1" };
    view! {
        <div class="relative">
            <button type="button" aria-label=label.clone() aria-haspopup="menu" aria-expanded=move || open.get().to_string() on:click=move |_| open.update(|o| *o = !*o)
                class=move || if open.get() { "size-control grid place-items-center rounded-full border hover:bg-surface-2 border-brand-soft bg-surface-2" } else { "size-control grid place-items-center rounded-full border hover:bg-surface-2 border-line" }>
                <Svg html=lucide(ui::lucide::ELLIPSIS, "size-4") />
            </button>
            {move || open.get().then(|| view! {
                <div class="fixed inset-0 z-[60]" on:mousedown=move |_| open.set(false)></div>
                <div role="menu" aria-label=label.clone() class=format!("absolute right-0 {pos} z-[61] {width} rounded-xl border border-line-strong bg-surface-2 p-1.5 flex flex-col gap-0.5 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]")>
                    {items(close)}
                </div>
            })}
        </div>
    }
}

// ───────────── The page ─────────────

#[component]
pub fn FinancePage() -> impl IntoView {
    let q = use_query_map();
    let key = Memo::new(move |_| q.with(|m| (m.get("tab").unwrap_or_default(), m.get("status").unwrap_or_default(), m.get("inv").unwrap_or_default())));
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let (tab, status, inv) = key.get();
        tick.track();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        {
            let mut qs = vec![];
            if !tab.is_empty() { qs.push(format!("tab={}", enc(&tab))); }
            if !status.is_empty() { qs.push(format!("status={}", enc(&status))); }
            if !inv.is_empty() { qs.push(format!("inv={}", enc(&inv))); }
            let url = if qs.is_empty() { "/api/finance".to_string() } else { format!("/api/finance?{}", qs.join("&")) };
            api::load::<Value>(&url, move |r| {
            if seq.try_get_value() != Some(me) { return; }
            match r {
                Ok(v) => { err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { err.try_set(Some(e.error)); },
            }
        }); };
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    let new_open = RwSignal::new(false);
    document().set_title("Finance");
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) if e == "Not found" => view! {
                <div class="page"><div class="card p-8 text-center">
                    <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"This page doesn’t exist"</h1>
                    <p class="text-sm text-muted mt-2">"Finance is for owners and Finance."</p>
                </div></div>
            }.into_any(),
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-delayed" role="alert">{e}</p></div> }.into_any(),
            (None, _) => view! { <crate::ui::SkelPage kind="cards" /> }.into_any(),
            (Some(d), _) => {
                let tab = s(&d, "tab");
                let inv_tab = tab == "invoices";
                let options = d["options"].clone();
                view! {
                    <div class="page space-y-8">
                        <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
                            <div class="mr-auto min-w-0 lg:flex-1">
                                <h1 class="h1">"Finance"</h1>
                                <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">{s(&d, "sub")}</span></p>
                            </div>
                            {inv_tab.then(|| view! {
                                <a href="/api/invoices/export" class="btn-secondary btn-sm" rel="external" download="">"Export to Xero"</a>
                                <button type="button" class="btn-primary btn-sm" on:click=move |_| new_open.set(true)>"New invoice"</button>
                            })}
                            {(tab == "budgets").then(|| view! { <budgets::SetBudgetButton /> })}
                            <nav class="seg items-center overflow-x-auto" aria-label="Sections">
                                {arr(&d, "tabs").into_iter().map(|t| {
                                    let on = s(&t, "key") == tab;
                                    view! { <A href=s(&t, "href") attr:aria-current=on.then_some("page") attr:class=if on { "seg-item px-4 gap-2 seg-on" } else { "seg-item px-4 gap-2" }>{s(&t, "label")}</A> }
                                }).collect_view()}
                            </nav>
                        </div>
                        {if tab == "payroll" { view! { <payroll::PayrollTab /> }.into_any() }
                        else if tab == "bills" { view! { <bills::BillsTab /> }.into_any() }
                        else if tab == "expenses" { view! { <expenses::ExpensesTab /> }.into_any() }
                        else if inv_tab {
                            view! { <InvoicesTab d=d["invoices"].clone() options=options.clone() reload=reload new_open=new_open /> }.into_any()
                        } else if tab == "profit" { view! { <profit::ProfitTab /> }.into_any()
                        } else if tab == "budgets" { view! { <budgets::BudgetsTab /> }.into_any()
                        } else {
                            view! {
                                <section class="card px-6 pt-5 pb-6 flex flex-col items-center gap-2.5 text-center">
                                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center mt-6"><Svg html=fill(WALLET_FILL, "size-6 text-brand-text") /></span>
                                    <h2 class="text-base leading-[1.4] font-semibold">{format!("{} is coming to this version", arr(&d, "tabs").iter().find(|t| s(t, "key") == tab).map(|t| s(t, "label")).unwrap_or_default())}</h2>
                                    <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Invoices work here already. This tab is being moved over next."</p>
                                    <div class="flex flex-wrap justify-center gap-2"><A href="/finance" attr:class=EMPTY_PRIMARY>"Go to Invoices"</A></div>
                                </section>
                            }.into_any()
                        }}
                        {move || new_open.get().then(|| view! { <NewInvoiceDialog options=options.clone() close=Callback::new(move |_| new_open.set(false)) /> })}
                    </div>
                }.into_any()
            }
        }}
    }
}

// ───────────── Invoices tab ─────────────

#[component]
fn InvoicesTab(d: Value, options: Value, reload: Callback<()>, new_open: RwSignal<bool>) -> impl IntoView {
    let filter = s(&d, "filter");
    let selected = s(&d, "selected");
    let counts = d["counts"].clone();
    let has_clients = !arr(&options, "clients").is_empty();
    let kpis = arr(&d, "kpis");
    let label_of = |f: &str| FILTERS.iter().find(|x| x.0 == f).map(|x| x.1).unwrap_or("All").to_lowercase();
    view! {
        <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            {kpis.into_iter().map(|k| view! {
                <article class="card px-6 py-6 flex flex-col gap-2 min-h-[130px]">
                    <h3 class="text-xs leading-[1.5] text-muted">{s(&k, "label")}</h3>
                    <p class="flex items-baseline gap-2">
                        <span class="text-[28px] leading-[1.2] font-bold tracking-[-0.5px] tabular-nums">{s(&k, "value")}</span>
                        {(i(&k, "count") > 0).then(|| view! { <span class="text-xs leading-[1.3] font-medium text-delayed" aria-label=format!("{} overdue", i(&k, "count"))>{i(&k, "count")}</span> })}
                    </p>
                    <p class="text-xs leading-[1.5] text-faint">{s(&k, "caption")}</p>
                </article>
            }).collect_view()}
        </div>
        <crate::wise_ui::InvoicesCheckList reload=reload /> // === wise ===
        {if b(&d, "empty") {
            view! {
                <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
                    <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                        <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=fill(WALLET_FILL, "size-6 text-brand-text") /></span>
                        <h3 class="text-base leading-[1.4] font-semibold text-fg">"Nothing to invoice yet"</h3>
                        <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Approved billable hours appear here, ready to turn into an invoice."</p>
                        <div class="flex flex-wrap justify-center gap-2">
                            {if has_clients { view! { <button type="button" class="btn-primary btn-sm" on:click=move |_| new_open.set(true)>"New invoice"</button> }.into_any() }
                             else { view! { <a href="/team/clients" class=EMPTY_PRIMARY>"Set up a client"</a> }.into_any() }}
                            <A href="/settings/invoicing" attr:class=EMPTY_GHOST>"How invoicing works"</A>
                        </div>
                    </div>
                </section>
            }.into_any()
        } else {
            let rows = arr(&d, "rows");
            let panel = d["panel"].clone();
            let f2 = filter.clone();
            view! {
                <nav aria-label="Filter invoices by status" class="seg">
                    {FILTERS.iter().map(|(k, l)| {
                        let on = filter == *k;
                        let n = counts[*k].as_i64().unwrap_or(0);
                        view! {
                            <A href=href(k, None) attr:aria-current=on.then_some("page") attr:class=if on { "seg-item seg-on" } else { "seg-item" }>
                                {*l}{(n > 0).then(|| view! { <span class="seg-count" aria-label=format!("{n} pending")>{n}</span> })}
                            </A>
                        }
                    }).collect_view()}
                </nav>
                <div class="flex flex-col lg:flex-row gap-4 row-stretch">
                    // Phones: one card per invoice, so the amount and status show without swiping sideways.
                    <ul class="md:hidden flex flex-col gap-2 w-full" aria-label="Invoices">
                        {{ let (f3, sel3) = (f2.clone(), selected.clone()); rows.clone().into_iter().map(move |r| {
                            let id = s(&r, "id");
                            let active = id == sel3;
                            let due = s(&r, "due");
                            let late = b(&r, "overdue");
                            let (client, line2, tag_cls, tag, amount) = (s(&r, "client"), format!("{} · {}", s(&r, "number"), s(&r, "project")), s(&r, "tagClass"), s(&r, "tag"), s(&r, "amount"));
                            let part = r["partDue"].as_str().map(|p| p.to_string());
                            let due_line = (!due.is_empty() && due != "—").then(|| format!("Due {due}"));
                            let href_to = href(&f3, Some(&id));
                            view! {
                                <li><A href=href_to scroll=false attr:aria-current=active.then_some("true")
                                    attr:class=if active { "card block p-4 ring-1 ring-brand bg-brand-subtle" } else { "card block p-4 active:bg-surface-2" }>
                                    <span class="flex items-start gap-3">
                                        <span class="min-w-0 flex-1">
                                            <span class="block text-[15px] leading-[1.4] font-semibold truncate">{client}</span>
                                            <span class="block text-[13px] leading-[1.5] text-muted truncate">{line2}</span>
                                        </span>
                                        <span class=tag_cls>{tag}</span>
                                    </span>
                                    <span class="flex items-baseline gap-2 mt-2">
                                        <span class="text-[15px] leading-[1.4] font-semibold tabular-nums">{amount}</span>
                                        <span class="text-[13px] text-faint">"ex VAT"</span>
                                        {due_line.map(|d| view! {
                                            <span class=if late { "ml-auto text-[13px] leading-[1.5] text-delayed" } else { "ml-auto text-[13px] leading-[1.5] text-muted" }>{d}</span>
                                        })}
                                    </span>
                                    {part.map(|p| view! { <span class="block text-[13px] leading-[1.5] text-faint">{p}</span> })}
                                </A></li>
                            }
                        }).collect_view() }}
                        {rows.is_empty().then(|| { let l = format!("No {} invoices.", label_of(&filter)); view! { <li class="card p-6 text-center text-sm text-muted">{l}</li> } })}
                    </ul>
                    <div class="card flex-1 min-w-0 w-full overflow-x-auto max-md:hidden">
                        <table class="w-full min-w-[720px] text-xs table-fixed">
                            <caption class="sr-only">{if filter == "all" { "Invoices".to_string() } else { format!("Invoices · {}", label_of(&filter)) }}</caption>
                            <thead class="bg-surface-2">
                                <tr class="border-b border-line">
                                    <th scope="col" class="th-cell text-left py-3 pl-5 pr-1.5 w-[128px]">"Invoice"</th>
                                    <th scope="col" class="th-cell text-left py-3 px-1.5 min-w-[200px]">"Client"</th>
                                    <th scope="col" class="th-cell text-left py-3 px-1.5 w-[120px]">"Period"</th>
                                    <th scope="col" class="th-cell text-left py-3 px-1.5 w-[104px]">"Ex VAT"</th>
                                    <th scope="col" class="th-cell text-left py-3 px-1.5 w-[96px]">"Status"</th>
                                    <th scope="col" class="th-cell text-left py-3 pl-1.5 pr-1.5 w-[72px]">"Due"</th>
                                    <th scope="col" class="th-cell py-3 pl-1.5 pr-5 w-[60px]"><span class="sr-only">"Actions"</span></th>
                                </tr>
                            </thead>
                            <tbody>
                                {rows.iter().map(|r| {
                                    let id = s(r, "id");
                                    let num = s(r, "number");
                                    let edit_label = format!("Edit {num}");
                                    let open_label = format!("Open {num}");
                                    let active = id == selected;
                                    view! {
                                        <tr class=if active { "border-t border-line first:border-t-0 relative bg-brand-subtle" } else { "border-t border-line first:border-t-0 relative hover:bg-surface-2/60" }>
                                            <td class="pl-5 pr-1.5 py-4 font-medium leading-[1.3]">
                                                <A href=href(&f2, Some(&id)) scroll=false attr:aria-current=active.then_some("true")
                                                    attr:class="after:absolute after:inset-0 after:content-[''] focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-focus focus-visible:after:-outline-offset-2">{num}</A>
                                            </td>
                                            <td class="px-1.5 py-4"><span class="block text-sm leading-[1.5] font-semibold truncate">{s(r, "client")}</span><span class="block leading-[1.5] text-faint mt-0.5 line-clamp-2">{s(r, "project")}</span></td>
                                            <td class="px-1.5 py-4 leading-[1.5] text-muted truncate">{s(r, "period")}</td>
                                            <td class="px-1.5 py-4 font-medium leading-[1.3] tabular-nums">{s(r, "amount")}
                                                {r["partDue"].as_str().map(|p| view! { <span class="block text-faint font-normal leading-[1.5]">{p.to_string()}</span> })}</td>
                                            <td class="px-1.5 py-4"><span class=s(r, "tagClass")>{s(r, "tag")}</span></td>
                                            <td class=if b(r, "overdue") { "pl-1.5 pr-1.5 py-4 leading-[1.5] whitespace-nowrap text-delayed" } else { "pl-1.5 pr-1.5 py-4 leading-[1.5] whitespace-nowrap text-muted" }>{s(r, "due")}</td>
                                            <td class="pl-1.5 pr-5 py-4 leading-[1.5] whitespace-nowrap text-right">
                                                // Every invoice opens: drafts in the editor, the rest on their read-only page.
                                                {let draft = b(r, "draft"); let label = if draft { edit_label } else { open_label }; view! {
                                                    <A href=format!("/finance/invoices/{id}") attr:class="relative z-10 inline-flex items-center min-h-11 text-brand-text font-medium hover:underline" attr:aria-label=label>{if draft { "Edit" } else { "Open" }}</A>
                                                }}
                                            </td>
                                        </tr>
                                    }
                                }).collect_view()}
                                {rows.is_empty().then(|| view! { <tr><td colspan="7" class="px-5 py-8 text-center text-sm text-muted">{format!("No {} invoices.", label_of(&filter))}</td></tr> })}
                            </tbody>
                        </table>
                    </div>
                    {(!panel.is_null()).then(|| view! { <InvoicePanel p=panel.clone() reload=reload /> })}
                </div>
            }.into_any()
        }}
    }
}

fn row(k: String, v: String, tag: Option<String>, hint: Option<String>, late: bool) -> impl IntoView {
    view! {
        <div class="flex items-start gap-3 text-xs">
            <span class="flex-1 leading-[1.5] text-muted">{k}{hint.map(|h| view! { <span class="block text-faint">{h}</span> })}</span>
            {tag.map(|t| view! { <span class="leading-[1.5] text-faint">{t}</span> })}
            <span class=if late { "w-[84px] text-right leading-[1.5] font-medium tabular-nums text-delayed" } else { "w-[84px] text-right leading-[1.5] font-medium tabular-nums" }>{v}</span>
        </div>
    }
}

fn history(p: &Value) -> impl IntoView {
    let h = arr(p, "history");
    (!h.is_empty()).then(|| view! {
        <div class="flex flex-col gap-2">
            <p class="eyebrow">"Payments and credits"</p>
            <ul class="flex flex-col gap-2">
                {h.into_iter().map(|x| view! {
                    <li class="flex items-baseline gap-2 text-xs">
                        <span class="flex-1 min-w-0 leading-[1.5] text-muted">
                            {if s(&x, "kind") == "credit" {
                                view! { <a href=format!("/api/credit-notes/{}/pdf", s(&x, "id")) target="_blank" rel="noopener external" class="text-brand-text font-medium hover:underline">{s(&x, "number")}</a>{format!(" · {}", s(&x, "text"))} }.into_any()
                            } else { view! { {s(&x, "text")} }.into_any() }}
                        </span>
                        <span class="font-medium tabular-nums">{s(&x, "amount")}</span>
                    </li>
                }).collect_view()}
            </ul>
        </div>
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Dlg { None, Pay, Credit, Void, MarkPaid, Discard }

#[component]
fn InvoicePanel(p: Value, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let id = s(&p, "id");
    let number = s(&p, "number");
    let display = s(&p, "display");
    let dlg = RwSignal::new(Dlg::None);
    let pending = RwSignal::new(false);
    let lines = arr(&p, "lines");
    let n_lines = lines.len();
    let lines_view = move |p: &Value| view! {
        <div class="flex gap-2 eyebrow"><span class="flex-1">"Item"</span><span class="w-[96px] text-right">{s(p, "lineHead")}</span><span class="w-[72px] text-right">"Amount"</span></div>
        <ul class="flex flex-col gap-4">
            {lines.iter().map(|l| view! {
                <li class="flex gap-2 text-xs">
                    <span class="flex-1 min-w-0 leading-[1.5]">{s(l, "label")}</span>
                    <span class="w-[96px] text-right leading-[1.5] text-faint tabular-nums">{s(l, "qtyRate")}</span>
                    <span class="w-[72px] text-right leading-[1.3] font-medium tabular-nums">{s(l, "amount")}</span>
                </li>
            }).collect_view()}
        </ul>
        <hr class="border-line" />
        {row("Subtotal".into(), s(p, "subtotal"), None, None, false)}
        {row(s(p, "vatLabel"), s(p, "vat"), None, None, false)}
    };
    let pdf = format!("/api/invoices/{id}/pdf");
    let body = match display.as_str() {
        "DRAFT" => {
            let edit = format!("/finance/invoices/{id}");
            view! {
                <p class="text-xs leading-[1.5] text-faint">{s(&p, "subtitle")}</p>
                {lines_view(&p)}
                <div class="flex items-baseline font-semibold"><span class="flex-1 text-sm leading-[1.5]">"Total due"</span><span class="text-base leading-[1.4] tabular-nums">{s(&p, "total")}</span></div>
                <p class=if b(&p, "checksOk") { "text-xs leading-[1.5] text-delivered" } else { "text-xs leading-[1.5] text-warning" }>{s(&p, "checks")}</p>
                <div class="flex flex-wrap gap-2">
                    <a href=pdf.clone() target="_blank" rel="noopener external" class="btn-secondary btn-sm">"Preview PDF"</a>
                    <A href=edit.clone() attr:class="btn-secondary btn-sm">"Edit"</A>
                    <A href=edit attr:class="btn-primary btn-sm">"Review and send"</A>
                    <button type="button" class="btn-ghost btn-sm" disabled=move || pending.get() on:click=move |_| dlg.set(Dlg::Discard)>"Discard"</button>
                </div>
                <p class="text-xs leading-[1.5] text-faint">{s(&p, "note")}</p>
            }.into_any()
        }
        "SENT" | "OVERDUE" => {
            let due = p["due"].clone();
            let rem_on = b(&p, "remindersOn");
            let has_email = b(&p, "hasEmail");
            let id2 = id.clone();
            let late_fee = p["lateFee"].clone();
            let nav = navigate.clone();
            let id3 = id.clone();
            let dup = Callback::new(move |_: ()| {
                let (id, nav) = (id3.clone(), nav.clone());
                pending.set(true);
                spawn_local(async move {
                    if let Some(r) = call(t, format!("/api/invoices/{id}/duplicate"), json!({})).await {
                        t.success(s(&r, "ok"));
                        nav(&format!("/finance/invoices/{}", s(&r, "id")), Default::default());
                    }
                    pending.try_set(false);
                });
            });
            let can_void = b(&p, "canVoid");
            let id4 = id.clone();
            let remind = Callback::new(move |_: ()| {
                let id = id4.clone();
                pending.set(true);
                spawn_local(async move {
                    if let Some(r) = call(t, format!("/api/invoices/{id}/remind"), json!({})).await {
                        t.success(s(&r, "ok"));
                        reload.run(());
                    }
                    pending.try_set(false);
                });
            });
            let pdf2 = pdf.clone();
            let reminding = RwSignal::new(false);
            let open_href = format!("/finance/invoices/{id}");
            let number_c = number.clone();
            let remind_body = {
                let last = arr(&p, "reminders").last().map(|r| format!(" Last reminder: {}.", s(r, "v"))).unwrap_or_else(|| " No reminder sent yet.".into());
                format!("It emails the client's billing contact: {} due · {} {}.{last}", s(&p, "balance"), s(&due, "k"), s(&due, "v"))
            };
            let more_label = format!("More actions for {number}");
            view! {
                <p class="text-xs leading-[1.5] text-faint">{s(&p, "sent")}</p>
                <p class="eyebrow">"Timeline"</p>
                {row(s(&due, "k"), s(&due, "v"), None, None, b(&due, "late"))}
                {arr(&p, "reminders").into_iter().map(|r| row("Reminder sent".into(), s(&r, "v"), Some(s(&r, "tag")), None, false)).collect_view()}
                {p["nextReminder"].as_str().map(|n| row("Next reminder".into(), n.to_string(), Some("auto".into()), None, false))}
                <div class="flex items-center gap-3 text-xs min-h-6">
                    <span class="flex-1 leading-[1.5] text-muted">"Reminders 3 days before and after the due date"</span>
                    {toggle(rem_on, "Automatic reminders 3 days before and after the due date".into(), !has_email, move |v| {
                        let id = id2.clone();
                        spawn_local(async move {
                            if call(t, format!("/api/invoices/{id}/reminders"), json!({ "on": v })).await.is_some() {
                                t.success(if v { "Automatic reminders on" } else { "Automatic reminders off" });
                                reload.run(());
                            }
                        });
                    })}
                </div>
                {(!late_fee.is_null()).then(|| row(s(&late_fee, "k"), s(&late_fee, "v"), None, Some(s(&late_fee, "hint")), false))}
                <hr class="border-line" />
                {row("Invoice total".into(), s(&p, "invoiceTotal"), None, None, false)}
                {row("Paid so far".into(), s(&p, "paidSoFar"), None, None, false)}
                {p["credited"].as_str().map(|c| row("Credited".into(), c.to_string(), None, None, false))}
                <div class="flex items-baseline font-semibold"><span class="flex-1 text-sm leading-[1.5]">"Balance due"</span><span class="text-base leading-[1.4] tabular-nums">{s(&p, "balance")}</span></div>
                // What was billed, folded away under the money summary.
                <details class="group">
                    <summary class="list-none cursor-pointer flex items-center gap-2 min-h-11 -my-2 text-sm font-medium">
                        <span class="flex-1">{format!("Items ({n_lines})")}</span>
                        <Svg html=ui::lucide(ui::lucide::CHEVRON_DOWN, "size-4 text-muted group-open:rotate-180") />
                    </summary>
                    <div class="flex flex-col gap-4 pt-3">{lines_view(&p)}</div>
                </details>
                {history(&p)}
                <p class="text-xs leading-[1.5] text-faint">{s(&p, "clientNote")}</p>
                <div class="flex flex-wrap items-center gap-2">
                    <button type="button" class="btn-secondary btn-sm" disabled=move || pending.get() || !has_email
                        title=(!has_email).then_some("Add a billing email for this client first") on:click=move |_| reminding.set(true)>"Send reminder"</button>
                    // A reminder emails the client, so it asks first: for what, and when the last one went.
                    {move || reminding.get().then(|| view! {
                        <ui::Confirm title=format!("Send a reminder for {number_c}?") body=remind_body.clone() confirm_label="Send reminder"
                            on_confirm=Callback::new(move |_| { reminding.set(false); remind.run(()); }) on_cancel=Callback::new(move |_| reminding.set(false)) />
                    })}
                    <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() on:click=move |_| dlg.set(Dlg::Pay)>"Record payment"</button>
                    {more_menu(more_label, "w-[230px]", true, move |close| view! {
                        <a role="menuitem" class=MENU_ITEM href=open_href.clone() on:click=move |_| close.run(())>"Open invoice page"</a>
                        <a role="menuitem" class=MENU_ITEM href=pdf2.clone() target="_blank" rel="noopener external" on:click=move |_| close.run(())>"Download PDF"</a>
                        <button role="menuitem" type="button" class=MENU_ITEM disabled=move || pending.get() on:click=move |_| { close.run(()); dlg.set(Dlg::MarkPaid); }>"Mark as paid in full"</button>
                        <button role="menuitem" type="button" class=MENU_ITEM disabled=move || pending.get() on:click=move |_| { close.run(()); dup.run(()); }>"Duplicate"</button>
                        <div class="h-px bg-line my-0.5"></div>
                        <button role="menuitem" type="button" class=MENU_ITEM disabled=move || pending.get() on:click=move |_| { close.run(()); dlg.set(Dlg::Credit); }>"Issue credit note"</button>
                        <button role="menuitem" type="button" class=format!("{MENU_ITEM} text-delayed") disabled=move || pending.get() || !can_void
                            title=(!can_void).then_some("Payments are recorded — issue a credit note instead") on:click=move |_| { close.run(()); dlg.set(Dlg::Void); }>"Void invoice"</button>
                    }.into_any())}
                </div>
                <p class="text-xs leading-[1.5] text-faint">{s(&p, "note")}</p>
            }.into_any()
        }
        _ => view! {
            <p class="text-xs leading-[1.5] text-faint">{s(&p, "subtitle")}</p>
            {lines_view(&p)}
            <div class="flex items-baseline font-semibold"><span class="flex-1 text-sm leading-[1.5]">{s(&p, "totalLabel")}</span><span class="text-base leading-[1.4] tabular-nums">{s(&p, "total")}</span></div>
            {history(&p)}
            <div class="flex flex-wrap gap-2"><a href=pdf.clone() target="_blank" rel="noopener external" class="btn-secondary btn-sm">"Preview PDF"</a></div>
            <p class="text-xs leading-[1.5] text-faint">{s(&p, "note")}</p>
        }.into_any(),
    };

    let close = Callback::new(move |_| dlg.set(Dlg::None));
    let pv = p.clone();
    let nav = navigate.clone();
    let dialogs = move || {
        let p = pv.clone();
        let (id, number) = (s(&p, "id"), s(&p, "number"));
        match dlg.get() {
            Dlg::None => None,
            Dlg::Pay => Some(view! { <PaymentDialog p=p close=close reload=reload /> }.into_any()),
            Dlg::Credit => Some(view! { <CreditDialog p=p close=close reload=reload /> }.into_any()),
            Dlg::Void => Some(view! { <VoidDialog p=p close=close reload=reload /> }.into_any()),
            Dlg::MarkPaid => {
                let body = format!("{} from {}, by bank transfer today. Only do this once the money is in your account.", s(&p, "balanceText"), s(&p, "client"));
                Some(view! {
                    <Confirm title=format!("Mark {number} as paid?") body=body confirm_label="Mark as paid" on_cancel=close
                        on_confirm=Callback::new(move |_| {
                            dlg.set(Dlg::None);
                            let (id, number) = (id.clone(), number.clone());
                            pending.set(true);
                            spawn_local(async move {
                                if call(t, format!("/api/invoices/{id}/paid"), json!({})).await.is_some() {
                                    reload.run(());
                                    let (id, n2) = (id.clone(), number.clone());
                                    t.action(format!("{number} marked as paid"), "Undo", true, move || {
                                        let (id, n2) = (id.clone(), n2.clone());
                                        spawn_local(async move {
                                            if call(t, format!("/api/invoices/{id}/unpaid"), json!({})).await.is_some() { t.success(format!("{n2} is unpaid again")); reload.run(()); }
                                        });
                                    });
                                }
                                pending.try_set(false);
                            });
                        }) />
                }.into_any())
            }
            Dlg::Discard => {
                let nav = nav.clone();
                Some(view! {
                    <Confirm title=format!("Discard {number}?") body="The draft is deleted and its hours can be invoiced again. Sent invoices are never deleted." confirm_label="Discard draft" danger=true on_cancel=close
                        on_confirm=Callback::new(move |_| {
                            dlg.set(Dlg::None);
                            let (id, number, nav) = (id.clone(), number.clone(), nav.clone());
                            pending.set(true);
                            spawn_local(async move {
                                if call(t, format!("/api/invoices/{id}/discard"), json!({})).await.is_some() {
                                    t.success(format!("{number} discarded"));
                                    nav("/finance", leptos_router::NavigateOptions { replace: true, ..Default::default() });
                                    reload.run(());
                                }
                                pending.try_set(false);
                            });
                        }) />
                }.into_any())
            }
        }
    };
    view! {
        <section aria-label=format!("{number} details") class="card p-6 flex flex-col gap-4 w-full lg:w-[420px] shrink-0">
            <div class="flex items-start gap-2">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold">{s(&p, "title")}</h2>
                    <p class="text-xs leading-[1.5] text-faint">{s(&p, "sub")}</p>
                </div>
                <span class=s(&p, "tagClass")>{s(&p, "tag")}</span>
            </div>
            {body}
            // Inside the panel: a dialog placed straight in the stretching row would be stretched to full height.
            {dialogs}
        </section>
    }
}

// ───────────── Payment, credit note and void dialogs ─────────────

#[component]
fn PaymentDialog(p: Value, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let (id, number, cur) = (s(&p, "id"), s(&p, "number"), s(&p, "currency"));
    let bal = i(&p, "balanceCents");
    let today = s(&p, "today");
    let amount = RwSignal::new(s(&p, "balanceInput"));
    let date = RwSignal::new(today.clone());
    let method = RwSignal::new("BANK".to_string());
    let note = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let cents = move || amount.with(|a| fm::money_cents(a).unwrap_or(0));
    let problem = move || amount.with(|a| fm::money_problem(a));
    let valid = move || { let c = cents(); c > 0 && c <= bal && !date.get().is_empty() };
    let c2 = cur.clone();
    let hint = Memo::new(move |_| {
        let c = cents();
        if c > bal { (true, format!("That’s more than the {} still due.", fm::money(bal, &c2, true))) }
        else if c > 0 && c < bal { (false, format!("Part payment · {} will still be due.", fm::money(bal - c, &c2, true))) }
        else { (false, "Paid in full · the invoice is marked as paid.".into()) }
    });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if !valid() || pending.get_untracked() { return; }
        let body = json!({ "amountCents": cents(), "paidOn": date.get_untracked(), "method": method.get_untracked(), "note": note.get_untracked() });
        let id = id.clone();
        pending.set(true);
        spawn_local(async move {
            if let Some(r) = call(t, format!("/api/invoices/{id}/payments"), body).await {
                close.run(());
                reload.run(());
                let pid = s(&r, "id");
                t.action(s(&r, "ok"), "Undo", true, move || {
                    let pid = pid.clone();
                    spawn_local(async move {
                        if call(t, format!("/api/invoice-payments/{pid}/delete"), json!({})).await.is_some() { t.success("Payment removed"); reload.run(()); }
                    });
                });
            }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title=format!("Record payment · {number}") size="480" close=close description=format!("{} is still due. Record the full amount or part of it.", fm::money(bal, &cur, true))>
            <form on:submit=submit class="flex flex-col gap-3">
                <div class="grid grid-cols-2 gap-3">
                    <div><label class="label" for="pay-amt">{format!("Amount ({})", fm::currency_symbol(&cur))}</label>
                        <input id="pay-amt" class="input tabular-nums" inputmode="decimal" prop:value=amount on:input=move |e| amount.set(event_target_value(&e)) aria-describedby="pay-hint" aria-invalid=move || problem().map(|_| "true") />
                        {move || problem().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed mt-1">{m}</p> })}</div>
                    <div><label class="label" for="pay-date">"Date received"</label>
                        <input id="pay-date" type="date" class="input" max=today prop:value=date on:input=move |e| date.set(event_target_value(&e)) /></div>
                </div>
                <p id="pay-hint" class=move || if hint.get().0 { "text-xs leading-[1.5] text-delayed" } else { "text-xs leading-[1.5] text-muted" }>{move || hint.get().1}</p>
                <fieldset>
                    <legend class="label">"Method"</legend>
                    <div class="seg" role="radiogroup" aria-label="Payment method">
                        {fm::PAYMENT_METHODS.iter().map(|(k, l)| view! {
                            <button type="button" role="radio" aria-checked=move || (method.get() == *k).to_string() on:click=move |_| method.set(k.to_string())
                                class=move || if method.get() == *k { "seg-item flex-1 seg-on" } else { "seg-item flex-1" }>{*l}</button>
                        }).collect_view()}
                    </div>
                </fieldset>
                <div><label class="label" for="pay-note">"Note "<span class="text-faint font-normal">"· optional"</span></label>
                    <input id="pay-note" class="input" maxlength="200" placeholder="Bank reference" prop:value=note on:input=move |e| note.set(event_target_value(&e)) /></div>
                <div class="flex justify-end gap-3 mt-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || !valid()>{move || if pending.get() { "Saving…" } else { "Record payment" }}</button>
                </div>
            </form>
        </Modal>
    }
}

#[component]
fn CreditDialog(p: Value, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let (id, number, cur) = (s(&p, "id"), s(&p, "number"), s(&p, "currency"));
    let bal = i(&p, "balanceCents");
    let amount = RwSignal::new(s(&p, "balanceInput"));
    let reason = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let cents = move || amount.with(|a| fm::money_cents(a).unwrap_or(0));
    let problem = move || amount.with(|a| fm::money_problem(a));
    let valid = move || { let c = cents(); c > 0 && c <= bal && reason.with(|r| r.trim().chars().count() >= 3) };
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if !valid() || pending.get_untracked() { return; }
        let body = json!({ "amountCents": cents(), "reason": reason.get_untracked() });
        let id = id.clone();
        pending.set(true);
        spawn_local(async move {
            if let Some(r) = call(t, format!("/api/invoices/{id}/credit"), body).await { t.success(s(&r, "ok")); close.run(()); reload.run(()); }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title=format!("Issue credit note · {number}") size="480" close=close
            description="A credit note (CN-…) reduces what the client owes on this invoice. The invoice and its hours stay as they are — to cancel it and free its hours, void it instead.">
            <form on:submit=submit class="flex flex-col gap-3">
                <div><label class="label" for="cn-amt">{format!("Amount incl. VAT ({})", fm::currency_symbol(&cur))}</label>
                    <input id="cn-amt" class="input tabular-nums" inputmode="decimal" prop:value=amount on:input=move |e| amount.set(event_target_value(&e)) aria-describedby="cn-hint" aria-invalid=move || problem().map(|_| "true") />
                    {move || problem().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed mt-1">{m}</p> })}
                    <p id="cn-hint" class=move || if bal < cents() { "text-xs leading-[1.5] mt-1.5 text-delayed" } else { "text-xs leading-[1.5] mt-1.5 text-muted" }>{format!("Up to {}, the balance still due.", fm::money(bal, &cur, true))}</p></div>
                <div><label class="label" for="cn-reason">"Reason "<span class="text-delayed">"*"</span></label>
                    <input id="cn-reason" class="input" maxlength="200" aria-required="true" placeholder="Discount agreed for late delivery" prop:value=reason on:input=move |e| reason.set(event_target_value(&e)) /></div>
                <div class="flex justify-end gap-3 mt-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || !valid()>{move || if pending.get() { "Issuing…" } else { "Issue credit note" }}</button>
                </div>
            </form>
        </Modal>
    }
}

#[component]
fn VoidDialog(p: Value, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let (id, number) = (s(&p, "id"), s(&p, "number"));
    let reason = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let ok = move || reason.with(|r| r.trim().chars().count() >= 3);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if !ok() || pending.get_untracked() { return; }
        let id = id.clone();
        let body = json!({ "reason": reason.get_untracked() });
        pending.set(true);
        spawn_local(async move {
            if let Some(r) = call(t, format!("/api/invoices/{id}/void"), body).await { t.success(s(&r, "ok")); close.run(()); reload.run(()); }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title=format!("Void {number}?") size="480" close=close
            description=format!("The invoice is cancelled and a credit note for {} is issued. Its hours and milestone can be invoiced again. This can’t be undone.", s(&p, "balanceText"))>
            <form on:submit=submit class="flex flex-col gap-3">
                <div><label class="label" for="void-reason">"Reason "<span class="text-delayed">"*"</span></label>
                    <input id="void-reason" class="input" maxlength="200" aria-required="true" placeholder="Billed to the wrong client" prop:value=reason on:input=move |e| reason.set(event_target_value(&e)) /></div>
                <div class="flex justify-end gap-3 mt-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-danger btn-sm" disabled=move || pending.get() || !ok()>{move || if pending.get() { "Voiding…" } else { "Void and issue credit note" }}</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── New invoice ─────────────

fn rate_mode(c: &Value) -> String { c["rate"]["mode"].as_str().unwrap_or_default().to_string() }
fn per_period(c: &Value) -> bool { rate_mode(c) == "FIXED" && c["rate"]["fixedPer"].as_str() == Some("PERIOD") }
fn bill_kind(c: &Value) -> String { c["rateBill"]["kind"].as_str().unwrap_or_default().to_string() }
/// modeFor(): the client's billing rate decides first (its milestones or retainer), then the project's billing.
fn mode_for(p: Option<&Value>, c: &Value) -> &'static str {
    match bill_kind(c).as_str() {
        "MILESTONES" => if p.is_some_and(|p| s(p, "billing") == "MILESTONE" && !arr(p, "milestones").is_empty()) { "milestone" } else { "ratems" },
        "RETAINER" => "retainer",
        _ => match p {
            None => if per_period(c) { "period" } else { "blank" },
            Some(p) => match s(p, "billing").as_str() { "FIXED" => "fixed", "MILESTONE" => "milestone", _ => if per_period(c) { "period" } else { "hours" } },
        },
    }
}
/// firstOpen(): the first unbilled rate milestone and retainer month (one that has started, else the next).
fn first_open(c: &Value, today: &str) -> (String, String) {
    let ms = if bill_kind(c) == "MILESTONES" { c["rateBill"]["items"].as_array().and_then(|a| a.iter().find(|m| m["billed"].is_null())).map(|m| i(m, "index").to_string()).unwrap_or_default() } else { String::new() };
    let cycle = if bill_kind(c) == "RETAINER" {
        let cs = arr(&c["rateBill"], "cycles");
        cs.iter().find(|x| x["billed"].is_null() && s(x, "start").as_str() <= today).or_else(|| cs.iter().find(|x| x["billed"].is_null())).map(|x| s(x, "start")).unwrap_or_default()
    } else { String::new() };
    (ms, cycle)
}
fn project_price(p: Option<&Value>, c: &Value) -> Option<i64> {
    p.and_then(|p| p["valueCents"].as_i64()).or_else(|| (rate_mode(c) == "FIXED" && c["rate"]["fixedPer"].as_str() == Some("PROJECT")).then(|| c["rate"]["fixedPriceCents"].as_i64()).flatten())
}
fn short(iso: &str) -> String { fm::parse_iso(iso).map(fm::d_mmm).unwrap_or_default() }
fn short_y(iso: &str) -> String { fm::parse_iso(iso).map(fm::d_mmm_y).unwrap_or_default() }

#[component]
pub(crate) fn NewInvoiceDialog(options: Value, close: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let clients = arr(&options, "clients");
    let periods = arr(&options, "periods");
    let today = s(&options, "today");
    if clients.is_empty() {
        return view! {
            <Modal title="New invoice" close=close>
                <p class="text-sm text-muted">"Add a client and set its rate first."</p>
                <div class="flex justify-end mt-5"><a href="/team/clients" class="btn-primary btn-sm">"Go to People → Clients"</a></div>
            </Modal>
        }.into_any();
    }
    let all = StoredValue::new(clients.clone());
    let first = clients[0].clone();
    let client_id = RwSignal::new(s(&first, "id"));
    let first_p = arr(&first, "projects").first().cloned();
    let board_id = RwSignal::new(first_p.as_ref().map(|p| s(p, "boardId")).unwrap_or_default());
    let mode = RwSignal::new(mode_for(first_p.as_ref(), &first).to_string());
    let period = RwSignal::new(periods.first().map(|p| s(p, "start")).unwrap_or_default());
    let pct = RwSignal::new("30".to_string());
    let label = RwSignal::new("Instalment 1".to_string());
    let milestone_id = RwSignal::new(first_p.as_ref().and_then(|p| arr(p, "milestones").first().map(|m| s(m, "id"))).unwrap_or_default());
    let (ms0, cy0) = first_open(&first, &today);
    let rate_ms = RwSignal::new(ms0);
    let cycle = RwSignal::new(cy0);
    let pending = RwSignal::new(false);

    let client = Memo::new(move |_| { let id = client_id.get(); all.with_value(|a| a.iter().find(|c| s(c, "id") == id).cloned().unwrap_or(Value::Null)) });
    let project = Memo::new(move |_| { let b = board_id.get(); client.with(|c| arr(c, "projects").into_iter().find(|p| s(p, "boardId") == b)) });
    let cur = move || client.with(|c| { let x = s(c, "currency"); if x.is_empty() { "GBP".to_string() } else { x } });
    let pick_project = move |p: Option<Value>, c: &Value| {
        board_id.set(p.as_ref().map(|p| s(p, "boardId")).unwrap_or_default());
        mode.set(mode_for(p.as_ref(), c).to_string());
        milestone_id.set(p.as_ref().and_then(|p| arr(p, "milestones").first().map(|m| s(m, "id"))).unwrap_or_default());
    };
    let today2 = today.clone();
    let pick_client = Callback::new(move |id: String| {
        client_id.set(id.clone());
        let c = all.with_value(|a| a.iter().find(|c| s(c, "id") == id).cloned().unwrap_or(Value::Null));
        pick_project(arr(&c, "projects").first().cloned(), &c);
        let (m, cy) = first_open(&c, &today2);
        rate_ms.set(m);
        cycle.set(cy);
    });
    let picker_clients = Signal::derive(move || all.get_value());
    let picker_value = Signal::derive(move || Some(client_id.get()));

    let price = move || project.with(|p| client.with(|c| project_price(p.as_ref(), c)));
    let pct_n = move || pct.with(|p| p.trim().parse::<f64>().unwrap_or(0.0));
    let rate_text = move || client.with(|c| c["rateText"].as_str().map(str::to_string));
    let bill_opts = move || -> Vec<(&'static str, &'static str)> {
        client.with(|c| project.with(|p| {
            let kind = bill_kind(c);
            let rm = rate_mode(c);
            let pb = p.as_ref().map(|p| s(p, "billing")).unwrap_or_default();
            let has_ms = p.as_ref().is_some_and(|p| !arr(p, "milestones").is_empty());
            let opts = [
                ("ratems", "Milestone", kind == "MILESTONES"),
                ("retainer", "Monthly fee", kind == "RETAINER"),
                ("hours", "Approved hours", pb == "TIME" && !per_period(c) && (rm.is_empty() || rm == "HOURLY")),
                ("period", "Period fee", per_period(c) && pb != "FIXED" && pb != "MILESTONE"),
                ("fixed", "Part of price", pb == "FIXED" && project_price(p.as_ref(), c).is_some()),
                ("milestone", if kind == "MILESTONES" { "Project milestone" } else { "Milestone" }, pb == "MILESTONE" && has_ms),
                ("blank", "One-off", true),
            ];
            opts.into_iter().filter(|o| o.2).map(|o| (o.0, o.1)).collect()
        }))
    };
    let invalid = move || {
        let m = mode.get();
        client.with(|c| {
            let rate_item = c["rateBill"]["items"].as_array().and_then(|a| a.iter().find(|x| i(x, "index").to_string() == rate_ms.get()).cloned());
            let cyc_billed = arr(&c["rateBill"], "cycles").iter().any(|x| s(x, "start") == cycle.get() && !x["billed"].is_null());
            (m == "fixed" && !(pct_n() > 0.0 && pct_n() <= 100.0))
                || (m == "milestone" && !project.with(|p| p.as_ref().is_some_and(|p| arr(p, "milestones").iter().any(|x| s(x, "id") == milestone_id.get()))))
                || (m == "hours" && rate_text().is_none())
                || (m == "ratems" && rate_item.is_none_or(|x| !x["billed"].is_null()))
                || (m == "retainer" && (cycle.get().is_empty() || cyc_billed))
        })
    };
    let periods_sv = StoredValue::new(periods);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if pending.get_untracked() || invalid() { return; }
        let m = mode.get_untracked();
        let per = periods_sv.with_value(|ps| ps.iter().find(|p| s(p, "start") == period.get_untracked()).cloned());
        let mut body = json!({ "clientId": client_id.get_untracked(), "boardId": if board_id.get_untracked().is_empty() { Value::Null } else { json!(board_id.get_untracked()) }, "mode": m });
        if (m == "hours" || m == "period") && per.is_some() { let p = per.unwrap(); body["from"] = json!(s(&p, "start")); body["to"] = json!(s(&p, "end")); }
        if m == "fixed" { body["fixedPct"] = json!(pct_n()); body["fixedLabel"] = json!(label.get_untracked()); }
        if m == "milestone" { body["milestoneId"] = json!(milestone_id.get_untracked()); }
        if m == "ratems" { body["rateMilestone"] = json!(rate_ms.get_untracked().parse::<i64>().unwrap_or(-1)); }
        if m == "retainer" { body["cycle"] = json!(cycle.get_untracked()); }
        let nav = navigate.clone();
        pending.set(true);
        spawn_local(async move {
            if let Some(r) = call(t, "/api/invoices".into(), body).await {
                t.success(s(&r, "ok"));
                close.run(());
                nav(&format!("/finance/invoices/{}", s(&r, "id")), Default::default());
            }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title="New invoice" close=close description="Bill one client by its agreed pricing — a milestone, the monthly retainer, part of a price or hours — or a one-off amount. Nothing is sent until you review it.">
            <form on:submit=submit class="flex flex-col gap-3">
                <div>
                    <label class="label" for="ni-client">"Client"</label>
                    {client_picker("ni-client", picker_clients, picker_value, pick_client)}
                    <p class="text-xs leading-[1.5] text-muted mt-1.5" aria-live="polite">{move || client.with(|c| match c["tradingName"].as_str() {
                        Some(tn) => format!("Branded as {tn} — picked from {}'s trading name.", s(c, "name")),
                        None => format!("Branded as Omnexiar — {} has no trading name.", s(c, "name")),
                    })}</p>
                </div>
                <div>
                    <label class="label" for="ni-project">"Project"</label>
                    <select id="ni-project" class="input" on:change=move |e| { let v = event_target_value(&e); let c = client.get_untracked(); pick_project(arr(&c, "projects").into_iter().find(|p| s(p, "boardId") == v), &c); }>
                        {move || client.with(|c| arr(c, "projects")).into_iter().map(|p| { let bid = s(&p, "boardId"); view! { <option value=bid.clone() selected=move || board_id.get() == bid>{s(&p, "label")}</option> } }).collect_view()}
                        <option value="" selected=move || board_id.get().is_empty()>"No project"</option>
                    </select>
                </div>
                <fieldset>
                    <legend class="label">"Bill"</legend>
                    <div class="seg" role="radiogroup">
                        {move || bill_opts().into_iter().map(|(k, l)| view! {
                            <button type="button" role="radio" aria-checked=move || (mode.get() == k).to_string() on:click=move |_| mode.set(k.to_string())
                                class=move || if mode.get() == k { "seg-item flex-1 seg-on" } else { "seg-item flex-1" }>{l}</button>
                        }).collect_view()}
                    </div>
                </fieldset>
                {move || {
                    let m = mode.get();
                    let c = client.get();
                    let cur = cur();
                    let name = s(&c, "name");
                    match m.as_str() {
                        "ratems" if bill_kind(&c) == "MILESTONES" => {
                            let items = arr(&c["rateBill"], "items");
                            let all_billed = items.iter().all(|x| !x["billed"].is_null());
                            view! {
                                <div>
                                    <label class="label" for="ni-rms">"Milestone"</label>
                                    <select id="ni-rms" class="input" on:change=move |e| rate_ms.set(event_target_value(&e))>
                                        {items.iter().map(|x| {
                                            let idx = i(x, "index").to_string();
                                            let due = s(x, "due");
                                            let text = format!("{}{} · {}{}", s(x, "title"), if due.is_empty() { String::new() } else { format!(" · {}", short(&due)) }, fm::money(i(x, "feeCents"), &cur, false),
                                                x["billed"].as_str().map(|b| format!(" · on {b}")).unwrap_or_default());
                                            let idx2 = idx.clone();
                                            view! { <option value=idx disabled=!x["billed"].is_null() selected=move || rate_ms.get() == idx2>{text}</option> }
                                        }).collect_view()}
                                    </select>
                                    <p class="text-xs text-faint mt-1.5">{format!("From {name}'s billing rate (set from the signed contract). Each milestone is invoiced once{}", if all_billed { " — all of them already are." } else { ". Milestones with a due date are also drafted automatically on that day." })}</p>
                                </div>
                            }.into_any()
                        }
                        "retainer" if bill_kind(&c) == "RETAINER" => {
                            let cycles = arr(&c["rateBill"], "cycles");
                            view! {
                                <div>
                                    <label class="label" for="ni-cycle">"Month"</label>
                                    <select id="ni-cycle" class="input" on:change=move |e| cycle.set(event_target_value(&e))>
                                        {cycles.iter().map(|x| {
                                            let st = s(x, "start");
                                            let text = format!("{} – {}{}", short(&st), short_y(&s(x, "end")), x["billed"].as_str().map(|b| format!(" · on {b}")).unwrap_or_default());
                                            let st2 = st.clone();
                                            view! { <option value=st disabled=!x["billed"].is_null() selected=move || cycle.get() == st2>{text}</option> }
                                        }).collect_view()}
                                    </select>
                                    <p class="text-xs text-faint mt-1.5">{format!("{} monthly retainer from {name}'s billing rate. Each 30-day month is invoiced once, and drafted automatically when it starts.", fm::money(i(&c["rateBill"], "feeCents"), &cur, false))}</p>
                                </div>
                            }.into_any()
                        }
                        "hours" | "period" => {
                            let hours = m == "hours";
                            let rt = rate_text();
                            let cid = s(&c, "id");
                            view! {
                                <div>
                                    <label class="label" for=if hours { "ni-period" } else { "ni-fperiod" }>"Pay period"</label>
                                    <select id=if hours { "ni-period" } else { "ni-fperiod" } class="input" on:change=move |e| period.set(event_target_value(&e))>
                                        {periods_sv.get_value().into_iter().map(|p| { let st = s(&p, "start"); let st2 = st.clone(); view! { <option value=st selected=move || period.get() == st2>{s(&p, "label")}</option> } }).collect_view()}
                                    </select>
                                    {if hours {
                                        view! { <p class="text-xs text-faint mt-1.5">"Only approved, billable hours that aren't on another invoice. "
                                            {match rt { Some(r) => view! { {format!("Uses {name}'s rate · {r}.")} }.into_any(),
                                                None => view! { {format!("{name} has no rate yet — ")}<a href=format!("/team/clients?client={cid}&view=billing") class="text-brand-text underline">"set it in People → Clients"</a>"." }.into_any() }}</p> }.into_any()
                                    } else {
                                        view! { <p class="text-xs text-faint mt-1.5">{format!("One line at {name}'s fixed fee{}. Each period is billed once.", rt.map(|r| format!(" · {r}")).unwrap_or_default())}</p> }.into_any()
                                    }}
                                </div>
                            }.into_any()
                        }
                        "fixed" => view! {
                            <div class="grid grid-cols-[1fr_120px] gap-3">
                                <div><label class="label" for="ni-label">"Instalment"</label><input id="ni-label" class="input" maxlength="60" prop:value=label on:input=move |e| label.set(event_target_value(&e)) /></div>
                                <div><label class="label" for="ni-pct">"% of price"</label><input id="ni-pct" class="input" inputmode="decimal" prop:value=pct on:input=move |e| pct.set(event_target_value(&e)) /></div>
                                {move || price().filter(|_| pct_n() > 0.0).map(|pr| view! {
                                    <p class="col-span-2 text-xs text-faint">{format!("{} before VAT, of {} fixed price.", fm::money(fm::js_round(pr as f64 * pct_n() / 100.0), &cur, true), fm::money(pr, &cur, false))}</p>
                                })}
                            </div>
                        }.into_any(),
                        "milestone" => {
                            let ms = project.get().map(|p| arr(&p, "milestones")).unwrap_or_default();
                            if ms.is_empty() {
                                view! { <p class="text-xs text-muted">"Every milestone with an amount has been invoiced. Add milestones in the project's Finances."</p> }.into_any()
                            } else {
                                view! {
                                    <div>
                                        <label class="label" for="ni-ms">"Milestone"</label>
                                        <select id="ni-ms" class="input" on:change=move |e| milestone_id.set(event_target_value(&e))>
                                            {ms.into_iter().map(|x| { let mid = s(&x, "id"); let m2 = mid.clone(); view! { <option value=mid selected=move || milestone_id.get() == m2>{s(&x, "label")}</option> } }).collect_view()}
                                        </select>
                                        <p class="text-xs text-faint mt-1.5">"This project is billed by milestones, so drafts come from a milestone or start blank. Each milestone is invoiced once; amounts are set in the project's Finances."</p>
                                    </div>
                                }.into_any()
                            }
                        }
                        _ => view! { <p class="text-xs text-faint">{format!("A one-off invoice for set-up fees, licences, travel or anything else you agreed with {}. You add the lines on the next screen. It doesn't need a project or a signed contract.", if name.is_empty() { "the client".to_string() } else { name })}</p> }.into_any(),
                    }
                }}
                <div class="flex justify-end gap-3 mt-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || client_id.get().is_empty() || invalid()>{move || if pending.get() { "Creating…" } else { "Create draft" }}</button>
                </div>
            </form>
        </Modal>
    }.into_any()
}
