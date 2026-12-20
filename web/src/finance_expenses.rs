//! Finance → Expenses (components/finance/ExpensesTab.tsx, StaffPayActions.tsx ExpenseActions) and the person's own
//! claims at /expenses (app/(app)/expenses/page.tsx, components/expenses/ExpensesClient.tsx).
use super::bills::contractor_header;
use super::staff::{empty_state, enc, history, list, loader, run, seg_links, tiles, PayerActions, PHONE_BTN, RECEIPT};
use super::{arr, b, s};
use crate::{api, finance_math as fm, projects::Modal, ui::{self, lucide, Confirm, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde::Deserialize;
use serde_json::{json, Value};

const CATEGORIES: [(&str, &str); 8] = [("TRAVEL", "Travel"), ("MEALS", "Meals"), ("ACCOMMODATION", "Accommodation"), ("SOFTWARE", "Software and subscriptions"),
    ("EQUIPMENT", "Equipment"), ("OFFICE", "Office supplies"), ("TRAINING", "Training"), ("OTHER", "Other")];
/// WISE_PAYOUT_CURRENCIES (lib/subcontractors-shared.ts).
const CURRENCIES: [(&str, &str); 55] = [
    ("AED", "UAE dirham"), ("ARS", "Argentine peso"), ("AUD", "Australian dollar"), ("BDT", "Bangladeshi taka"), ("BGN", "Bulgarian lev"),
    ("BRL", "Brazilian real"), ("BWP", "Botswana pula"), ("CAD", "Canadian dollar"), ("CHF", "Swiss franc"), ("CLP", "Chilean peso"),
    ("CNY", "Chinese yuan"), ("COP", "Colombian peso"), ("CRC", "Costa Rican colón"), ("CZK", "Czech koruna"), ("DKK", "Danish krone"),
    ("EGP", "Egyptian pound"), ("EUR", "Euro"), ("FJD", "Fijian dollar"), ("GBP", "British pound"), ("GEL", "Georgian lari"),
    ("GHS", "Ghanaian cedi"), ("HKD", "Hong Kong dollar"), ("HUF", "Hungarian forint"), ("IDR", "Indonesian rupiah"), ("ILS", "Israeli shekel"),
    ("INR", "Indian rupee"), ("JPY", "Japanese yen"), ("KES", "Kenyan shilling"), ("KRW", "South Korean won"), ("LKR", "Sri Lankan rupee"),
    ("MAD", "Moroccan dirham"), ("MXN", "Mexican peso"), ("MYR", "Malaysian ringgit"), ("NGN", "Nigerian naira"), ("NOK", "Norwegian krone"),
    ("NPR", "Nepalese rupee"), ("NZD", "New Zealand dollar"), ("PEN", "Peruvian sol"), ("PHP", "Philippine peso"), ("PKR", "Pakistani rupee"),
    ("PLN", "Polish złoty"), ("RON", "Romanian leu"), ("SEK", "Swedish krona"), ("SGD", "Singapore dollar"), ("THB", "Thai baht"),
    ("TRY", "Turkish lira"), ("TZS", "Tanzanian shilling"), ("UAH", "Ukrainian hryvnia"), ("UGX", "Ugandan shilling"), ("USD", "US dollar"),
    ("UYU", "Uruguayan peso"), ("VND", "Vietnamese dong"), ("XOF", "West African CFA franc"), ("ZAR", "South African rand"), ("ZMW", "Zambian kwacha"),
];
const ACCEPT: &str = "image/png,image/jpeg,image/webp,image/gif,application/pdf,.pdf,.jpg,.jpeg,.png,.webp,.gif";

// ───────────── Finance → Expenses ─────────────

#[component]
pub fn ExpensesTab() -> impl IntoView {
    let q = use_query_map();
    let l = loader(move || {
        let (st, c) = q.with(|m| (m.get("status").unwrap_or_default(), m.get("claim").unwrap_or_default()));
        format!("/api/finance/expenses?status={}&claim={}", enc(&st), enc(&c))
    });
    let (data, err, reload) = (l.data, l.err, l.reload);
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, _) => view! { <p class="text-sm text-muted">"Loading…"</p> }.into_any(),
            (Some(d), _) if b(&d, "empty") => empty_state(RECEIPT, "No expense claims yet",
                "When someone on the team claims back what they paid for the company (Times → Expenses), it arrives here with the receipt to approve and pay.", None).into_any(),
            (Some(d), _) => {
                let rows = arr(&d, "rows");
                let empty = rows.is_empty();
                let panel = d["panel"].clone();
                view! {
                    {tiles(&d)}
                    {seg_links("Filter claims by status", &d)}
                    <div class="flex flex-col lg:flex-row gap-4 row-stretch">
                        {list("Expense claims", rows, false, empty)}
                        {(!panel.is_null()).then(|| view! { <ClaimPanel p=panel.clone() reload=reload /> })}
                    </div>
                }.into_any()
            }
        }}
    }
}

fn receipt(p: &Value) -> impl IntoView {
    (!p["receipt"].is_null()).then(|| {
        let r = p["receipt"].clone();
        view! {
            <a href=s(&r, "href") target="_blank" rel="noopener external" class="flex flex-col gap-2 self-start max-w-full min-h-11">
                {b(&r, "image").then(|| view! { <img src=s(&r, "href") alt=format!("Receipt for {}", s(p, "title")) class="max-h-48 max-w-full rounded-lg border border-line object-contain bg-surface-2" /> })}
                <span class="inline-flex items-center gap-1.5 text-sm font-semibold text-brand-text hover:underline"><Svg html=ui::lucide(lucide::FILE_TEXT, "size-4 shrink-0") /><span class="truncate">{s(&r, "name")}</span></span>
            </a>
        }
    })
}

#[component]
fn ClaimPanel(p: Value, reload: Callback<()>) -> impl IntoView {
    let st = s(&p, "status");
    let own_note = b(&p, "own") && (st == "SUBMITTED" || st == "APPROVED");
    view! {
        <aside class="card p-6 max-md:p-4 lg:w-[400px] shrink-0 flex flex-col gap-4 min-w-0" aria-label=format!("Claim {}", s(&p, "title"))>
            <div class="flex items-start gap-2">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold break-words">{s(&p, "title")}</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1 break-words">{s(&p, "sub")}</p>
                </div>
                <span class=s(&p, "tagClass")>{s(&p, "tag")}</span>
            </div>
            {p["rejectReason"].as_str().map(|r| view! { <p class="rounded-xl bg-surface-2 p-3 text-xs leading-[1.5] break-words"><span class="font-semibold">"Sent back:"</span>{format!(" {r}")}</p> })}
            <dl class="flex flex-col gap-1.5 text-xs">
                <div class="flex justify-between text-sm font-semibold"><dt>"Amount"</dt><dd class="tabular-nums">{s(&p, "amount")}</dd></div>
                <div class="flex justify-between"><dt class="text-muted">"Paid on"</dt><dd>{s(&p, "spentOn")}</dd></div>
                {p["paidBack"].as_str().map(|x| view! { <div class="flex justify-between"><dt class="text-muted">"Paid back"</dt><dd class="tabular-nums">{x.to_string()}</dd></div> })}
                {p["due"].as_str().map(|x| view! { <div class="flex justify-between font-medium"><dt>"Still due"</dt><dd class="tabular-nums">{x.to_string()}</dd></div> })}
                <div class="flex justify-between gap-3"><dt class="text-muted">"Pay to"</dt><dd class="text-right break-words">{s(&p, "payTo")}</dd></div>
            </dl>
            {p["notes"].as_str().map(|n| view! { <p class="text-xs leading-[1.5] text-muted break-words"><span class="font-semibold text-fg">"Notes:"</span>{format!(" {n}")}</p> })}
            {receipt(&p)}
            {if own_note {
                view! { <p class="text-xs leading-[1.5] text-muted">"This is your own claim: another owner or Finance person approves and pays it."</p> }.into_any()
            } else { view! { <PayerActions p=p.clone() kind="expenses" reload=reload /> }.into_any() }}
            {super::staff::payments(&p)}
            {history(&p, "history")}
        </aside>
    }
}

// ───────────── /expenses (the person's own claims) ─────────────

#[derive(Clone, Deserialize, Default)]
struct Tabs { mine: Vec<String>, team: Vec<String>, expenses: bool, waiting: i64 }

fn times_label(k: &str) -> &'static str {
    match k { "track" => "Track", "calendar" => "Calendar", "sheet" => "Timesheet", "timeoff" => "Time off", "approvals" => "Approvals", "team" => "Team", "planning" => "Planning", "reports" => "Reports", _ => "" }
}

/// The Times header with "My expenses" active (timesTabItems).
fn times_header() -> impl IntoView {
    let tabs = RwSignal::new(None::<Tabs>);
    spawn_local(async move { if let Ok(t) = api::get::<Tabs>("/api/times/tabs").await { tabs.try_set(Some(t)); } });
    view! {
        <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
            <div class="mr-auto min-w-0 lg:flex-1">
                <h1 class="h1">"Times"</h1>
                <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">"Claim back what you paid for the company. Owners and Finance approve each claim and pay you; you’ll see each step."</span></p>
            </div>
            {move || tabs.get().map(|t| {
                let mut items: Vec<(String, String, i64, bool, bool)> = t.mine.iter().map(|k| (format!("/timesheet?tab={k}"), times_label(k).to_string(), 0, false, false)).collect();
                if t.expenses { items.push(("/expenses".into(), "My expenses".into(), 0, false, true)); }
                for (i, k) in t.team.iter().enumerate() { items.push((format!("/timesheet?tab={k}"), times_label(k).to_string(), if k == "approvals" { t.waiting } else { 0 }, i == 0, false)); }
                view! {
                    <nav class="seg items-center overflow-x-auto" aria-label="Sections">
                        {items.into_iter().map(|(href, text, count, divider, on)| view! {
                            <span class="contents">
                                {divider.then(|| view! { <span aria-hidden="true" class="h-5 w-px shrink-0 bg-line"></span> })}
                                <a href=href aria-current=on.then_some("page") class=if on { "seg-item px-4 gap-2 seg-on" } else { "seg-item px-4 gap-2" }>
                                    {text}{(count > 0).then(|| view! { <span class="seg-count" aria-label=format!("{count} pending")>{count}</span> })}
                                </a>
                            </span>
                        }).collect_view()}
                    </nav>
                }
            })}
        </div>
    }
}

#[component]
pub fn MyExpensesPage() -> impl IntoView {
    let q = use_query_map();
    let l = loader(move || format!("/api/expenses?claim={}", enc(&q.with(|m| m.get("claim").unwrap_or_default()))));
    let (data, err, reload) = (l.data, l.err, l.reload);
    document().set_title("Expenses");
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) if e == "Not found" => view! {
                <div class="page"><div class="card p-8 text-center">
                    <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"This page doesn’t exist"</h1>
                    <p class="text-sm text-muted mt-2">"Expense claims are for team accounts."</p>
                </div></div>
            }.into_any(),
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-delayed" role="alert">{e}</p></div> }.into_any(),
            (None, _) => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
            (Some(d), _) => view! { <MyExpenses d=d reload=reload /> }.into_any(),
        }}
    }
}

#[component]
fn MyExpenses(d: Value, reload: Callback<()>) -> impl IntoView {
    let contractor = b(&d, "contractor");
    let new_open = RwSignal::new(false);
    let claims = arr(&d, "claims");
    let panel = d["panel"].clone();
    let d2 = d.clone();
    let d3 = d.clone();
    view! {
        <div class="page space-y-8 max-md:pt-4 max-md:space-y-4">
            <div class="max-md:hidden">{if contractor { contractor_header("expenses").into_any() } else { times_header().into_any() }}</div>
            <section class="card p-5 max-md:p-4 flex flex-wrap items-center gap-4" aria-label="Paid to">
                <div class="flex-1 min-w-[200px] flex flex-col gap-1">
                    <p class="text-xs text-muted">"Paid to"</p>
                    <p class="text-sm break-words">{s(&d, "bank")}</p>
                    {if contractor {
                        view! { <A href="/my-invoices" attr:class="self-start inline-flex items-center min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline">"Bank details: Finance → Invoices"</A> }.into_any()
                    } else {
                        view! {
                            <crate::wise_ui::BankDetailsButton payee="staff" target="me" has=b(&d, "hasBank") wise=b(&d, "wise") currency=s(&d, "currency") done=reload />
                            <a href="/settings?view=account#pay" class="self-start inline-flex items-center min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline">{if b(&d, "hasBank") { "Bank details and my pay" } else { "My pay" }}</a>
                        }.into_any()
                    }}
                </div>
                {d["owed"].as_str().map(|o| view! {
                    <div class="flex flex-col gap-1 min-w-[160px]">
                        <p class="text-xs text-muted">"Waiting to be paid"</p>
                        <p class="text-base font-semibold tabular-nums">{o.to_string()}</p>
                    </div>
                })}
            </section>
            <div class="flex flex-wrap items-center gap-3">
                <h2 class="mr-auto text-lg font-semibold">"My claims"</h2>
                <button type="button" class="btn-primary btn-sm" on:click=move |_| new_open.set(true)><Svg html=ui::lucide(lucide::PLUS, "size-4") />"New claim"</button>
            </div>
            {if claims.is_empty() {
                empty_state(RECEIPT, "No expense claims yet", "Paid for a train ticket, software or supplies for work? Add a claim with the receipt and you’ll be paid back once it’s approved.", None).into_any()
            } else {
                view! {
                    <div class="flex flex-col lg:flex-row gap-4 row-stretch">
                        {list("My claims", claims, true, false)}
                        {(!panel.is_null()).then(|| view! { <MyPanel p=panel.clone() d=d3.clone() reload=reload /> })}
                    </div>
                }.into_any()
            }}
            {move || new_open.get().then(|| view! { <ExpenseDialog d=d2.clone() claim=Value::Null close=Callback::new(move |_| new_open.set(false)) reload=reload /> })}
        </div>
    }
}

#[component]
fn MyPanel(p: Value, d: Value, reload: Callback<()>) -> impl IntoView {
    let st = s(&p, "status");
    let draft = st == "DRAFT";
    view! {
        <aside class="card p-6 max-md:p-4 lg:w-[400px] shrink-0 flex flex-col gap-4 min-w-0" aria-label=format!("Claim {}", s(&p, "title"))>
            <div class="flex items-start gap-2">
                <h2 class="flex-1 min-w-0 text-base leading-[1.4] font-semibold break-words">{s(&p, "title")}</h2>
                <span class=s(&p, "tagClass")>{s(&p, "tag")}</span>
            </div>
            {p["rejectReason"].as_str().map(|r| view! { <p class="rounded-xl bg-delayed-bg p-3 text-xs leading-[1.5] break-words"><span class="font-semibold">"Sent back:"</span>{format!(" {r}")}</p> })}
            {draft.then(|| view! { <p class="text-xs leading-[1.5] text-muted">"A draft only you can see. Attach the receipt, then send it for approval."</p> })}
            <dl class="flex flex-col gap-1.5 text-xs">
                <div class="flex justify-between gap-3"><dt class="text-muted">"Amount"</dt><dd class="text-sm font-semibold tabular-nums">{s(&p, "amount")}</dd></div>
                {arr(&p, "facts").into_iter().map(|f| view! {
                    <div class="flex justify-between gap-3"><dt class="text-muted">{f[0].as_str().unwrap_or_default().to_string()}</dt><dd class="text-right break-words">{f[1].as_str().unwrap_or_default().to_string()}</dd></div>
                }).collect_view()}
                {p["stillDue"].as_str().map(|x| view! { <div class="flex justify-between gap-3 font-medium"><dt>"Still due"</dt><dd class="tabular-nums">{x.to_string()}</dd></div> })}
            </dl>
            {p["notes"].as_str().map(|n| view! { <p class="text-xs leading-[1.5] text-muted break-words"><span class="font-semibold text-fg">"Notes:"</span>{format!(" {n}")}</p> })}
            {if p["receipt"].is_null() {
                view! { <p class="text-xs text-warning">"No receipt attached yet."</p> }.into_any()
            } else {
                view! {
                    <a href=s(&p["receipt"], "href") target="_blank" rel="noopener external" class="self-start inline-flex items-center gap-1.5 min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline max-w-full">
                        <Svg html=ui::lucide(lucide::FILE_TEXT, "size-4 shrink-0") /><span class="truncate">{s(&p["receipt"], "name")}</span>
                    </a>
                }.into_any()
            }}
            {(draft || st == "REJECTED").then(|| view! { <MyActions p=p.clone() d=d.clone() reload=reload /> })}
            {(st == "SUBMITTED").then(|| view! { <p class="text-xs leading-[1.5] text-muted">"Waiting for an owner or Finance to approve it. You’ll be told when it’s approved and when it’s paid."</p> })}
            {(st == "APPROVED").then(|| view! { <p class="text-xs leading-[1.5] text-muted">{if b(&p, "pendingWise") { "The payment is on its way with Wise." } else { "Approved: it will be paid to your bank account." }}</p> })}
            {(!arr(&p, "payments").is_empty()).then(|| view! {
                <div class="flex flex-col gap-2">
                    <h3 class="eyebrow">"Payments"</h3>
                    <ul class="flex flex-col gap-1">
                        {arr(&p, "payments").into_iter().map(|x| view! { <li class="text-xs leading-[1.5]"><span class="font-medium tabular-nums">{s(&x, "amount")}</span>" "<span class="text-muted">{s(&x, "text")}</span></li> }).collect_view()}
                    </ul>
                </div>
            })}
        </aside>
    }
}

async fn upload_receipt(id: &str, f: &web_sys::File) -> Option<String> {
    let name: String = f.name().chars().take(200).collect();
    match api::post_file::<Value>(&format!("/api/expenses/{id}/receipt"), f, &enc(&name)).await {
        Ok(_) => None,
        Err(e) => Some(if e.error.is_empty() { "The receipt didn’t upload. Try again.".into() } else { e.error }),
    }
}

#[component]
fn MyActions(p: Value, d: Value, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let nav = use_navigate();
    let id = s(&p, "id");
    let has_file = !p["receipt"].is_null();
    let rejected = s(&p, "status") == "REJECTED";
    let busy = RwSignal::new(false);
    let edit = RwSignal::new(false);
    let deleting = RwSignal::new(false);
    let done = Callback::new(move |_: Value| reload.run(()));
    let nav2 = nav.clone();
    // Made here, not in the confirm dialog: that dialog is gone by the time the delete answers.
    let gone = Callback::new(move |_: Value| { nav2("/expenses", Default::default()); reload.run(()); });
    let (i1, i2, i3) = (id.clone(), id.clone(), id.clone());
    let upload = move |e: leptos::ev::Event| {
        let el: web_sys::HtmlInputElement = event_target(&e);
        let Some(f) = el.files().and_then(|l| l.get(0)) else { return };
        el.set_value("");
        let id = i1.clone();
        busy.set(true);
        spawn_local(async move {
            match upload_receipt(&id, &f).await { None => { t.success("Receipt attached."); reload.run(()); } Some(e) => t.error(e) }
            busy.try_set(false);
        });
    };
    let (p2, d2) = (p.clone(), d.clone());
    view! {
        <div class="flex flex-wrap gap-2 max-md:flex-col">
            <button type="button" class=format!("btn-primary btn-sm {PHONE_BTN}") disabled=move || busy.get() || !has_file title=(!has_file).then_some("Attach the receipt first")
                on:click=move |_| run(t, format!("/api/expenses/{i2}/submit"), json!({}), busy, done)>{if rejected { "Send again" } else { "Send for approval" }}</button>
            <button type="button" class=format!("btn-secondary btn-sm {PHONE_BTN}") disabled=move || busy.get() on:click=move |_| edit.set(true)>"Edit"</button>
            <label class=format!("btn-secondary btn-sm cursor-pointer {PHONE_BTN}")>
                <Svg html=ui::lucide(lucide::PAPERCLIP, "size-4") />{if has_file { "Replace receipt" } else { "Attach receipt" }}
                <input type="file" accept=ACCEPT class="sr-only" disabled=move || busy.get() on:change=upload />
            </label>
            <button type="button" class=format!("btn-ghost btn-sm text-delayed {PHONE_BTN}") disabled=move || busy.get() on:click=move |_| deleting.set(true)>"Delete"</button>
            {(!has_file).then(|| view! { <p class="basis-full text-xs leading-[1.5] text-muted">"Attach the receipt to send this claim for approval."</p> })}
            {move || deleting.get().then(|| {
                let id = i3.clone();
                view! {
                    <Confirm title="Delete this claim?" body="It’s removed with its receipt. This can’t be undone." confirm_label="Delete" danger=true
                        on_confirm=Callback::new(move |_| { deleting.set(false); run(t, format!("/api/expenses/{id}/delete"), json!({}), busy, gone); })
                        on_cancel=Callback::new(move |_| deleting.set(false)) />
                }
            })}
            {move || edit.get().then(|| view! { <ExpenseDialog d=d2.clone() claim=p2.clone() close=Callback::new(move |_| edit.set(false)) reload=reload /> })}
        </div>
    }
}

/// New claim / Edit claim (ExpenseDialog). "Send for approval" saves, uploads the receipt and sends in one go.
#[component]
fn ExpenseDialog(d: Value, claim: Value, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let nav = use_navigate();
    let editing = !claim.is_null();
    let e = claim["edit"].clone();
    let today = s(&d, "today");
    let claim_id = s(&claim, "id");
    let old_file = e["fileName"].as_str().map(String::from);
    let title = RwSignal::new(if editing { s(&claim, "title") } else { String::new() });
    let spent = RwSignal::new(if editing { s(&e, "spentOn") } else { today.clone() });
    let amount = RwSignal::new(if editing { s(&e, "amount") } else { String::new() });
    let cur = RwSignal::new(if editing { s(&e, "currency") } else { s(&d, "currency") });
    let cat = RwSignal::new(if editing { s(&e, "category") } else { "TRAVEL".to_string() });
    let board = RwSignal::new(if editing { s(&e, "boardId") } else { String::new() });
    let notes = RwSignal::new(if editing { s(&e, "notes") } else { String::new() });
    let file_name = RwSignal::new(None::<String>);
    let file = NodeRef::<leptos::html::Input>::new();
    let error = RwSignal::new(None::<String>);
    let tried = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let title_problem = move || title.with(|v| v.trim().chars().count() < 2).then_some("Say what it was for");
    let amount_problem = move || amount.with(|v| if v.trim().is_empty() { Some("Enter the amount") } else { fm::money_problem(v) });
    let has_old = old_file.is_some();
    let currencies: Vec<(String, String)> = {
        let c = cur.get_untracked();
        let mut v: Vec<(String, String)> = CURRENCIES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        if !CURRENCIES.iter().any(|x| x.0 == c) { v.insert(0, (c.clone(), c)); }
        v
    };
    let go = move |send: bool| {
        tried.set(true);
        let cents = amount.with_untracked(|a| fm::money_cents(a)).unwrap_or(0);
        if title_problem().is_some() || amount_problem().is_some() || cents <= 0 { return; }
        let f = file.get_untracked().and_then(|i| i.files()).and_then(|l| l.get(0));
        if send && f.is_none() && !has_old { error.set(Some("Attach the receipt to send the claim. You can save it as a draft for now.".into())); return; }
        if pending.get_untracked() { return; }
        error.set(None);
        pending.set(true);
        let body = json!({ "title": title.get_untracked(), "spentOn": spent.get_untracked(), "amountCents": cents, "currency": cur.get_untracked(), "category": cat.get_untracked(),
            "boardId": Some(board.get_untracked()).filter(|b| !b.is_empty()), "notes": notes.get_untracked() });
        let (claim_id, nav) = (claim_id.clone(), nav.clone());
        spawn_local(async move {
            let path = if editing { format!("/api/expenses/{claim_id}") } else { "/api/expenses".into() };
            let id = match api::post::<Value, _>(&path, &body).await {
                Ok(v) => if editing { claim_id } else { s(&v, "id") },
                Err(e) => { if !e.signed_out() { error.try_set(Some(e.error)); } pending.try_set(false); return; }
            };
            let mut send = send;
            let mut note = String::new();
            if let Some(f) = f {
                if let Some(up) = upload_receipt(&id, &f).await { note = format!(" {up} It’s saved as a draft: attach the receipt and send it from there."); send = false; }
            }
            if send {
                match api::post::<Value, _>(&format!("/api/expenses/{id}/submit"), &json!({})).await {
                    Ok(_) => {
                        t.success("Claim sent for approval. You’ll be told when it’s approved and paid.");
                        close.run(());
                        nav(&format!("/expenses?claim={id}"), Default::default());
                        reload.run(());
                        return;
                    }
                    Err(e) => note = format!(" Saved as a draft: {}", e.error),
                }
            }
            if note.is_empty() { t.success("Draft saved.") } else { t.info(format!("Draft saved.{note}")) }
            close.run(());
            nav(&format!("/expenses?claim={id}"), Default::default());
            reload.run(());
        });
    };
    let go2 = go.clone();
    let boards = arr(&d, "boards");
    view! {
        <Modal title=if editing { "Edit claim" } else { "New expense claim" }.to_string() size="520" close=close
            description="Something you paid for the company and want back. Add the receipt; owners or Finance approve it and pay you.".to_string()>
            <form on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); go(true); } class="flex flex-col gap-4" novalidate>
                <div class="flex flex-col gap-1.5 min-w-0">
                    <label class="label" for="ex-title">"What was it for?"</label>
                    <input id="ex-title" class="input" maxlength="120" placeholder="e.g. Train to the client workshop" prop:value=title on:input=move |e| title.set(event_target_value(&e)) />
                    {move || (tried.get()).then(title_problem).flatten().map(|m| view! { <p class="text-xs text-delayed">{m}</p> })}
                </div>
                <div class="grid gap-3 grid-cols-2 max-[420px]:grid-cols-1">
                    <div class="flex flex-col gap-1.5 min-w-0">
                        <label class="label" for="ex-amount">"Amount"</label>
                        <input id="ex-amount" class="input" inputmode="decimal" placeholder="0.00" prop:value=amount on:input=move |e| amount.set(event_target_value(&e)) />
                        {move || (tried.get()).then(amount_problem).flatten().map(|m| view! { <p class="text-xs text-delayed">{m}</p> })}
                    </div>
                    <div class="flex flex-col gap-1.5 min-w-0">
                        <label class="label" for="ex-cur">"Currency"</label>
                        <select id="ex-cur" class="input" prop:value=cur on:change=move |e| cur.set(event_target_value(&e))>
                            {currencies.into_iter().map(|(c, n)| { let c2 = c.clone(); view! { <option value=c.clone() selected=move || cur.get() == c2>{format!("{c} · {n}")}</option> } }).collect_view()}
                        </select>
                    </div>
                    <div class="flex flex-col gap-1.5 min-w-0">
                        <label class="label" for="ex-date">"Paid on"</label>
                        <input id="ex-date" class="input" type="date" max=today.clone() prop:value=spent on:input=move |e| spent.set(event_target_value(&e)) />
                    </div>
                    <div class="flex flex-col gap-1.5 min-w-0">
                        <label class="label" for="ex-cat">"Category"</label>
                        <select id="ex-cat" class="input" prop:value=cat on:change=move |e| cat.set(event_target_value(&e))>
                            {CATEGORIES.iter().map(|(k, l)| view! { <option value=*k selected=move || cat.get() == *k>{*l}</option> }).collect_view()}
                        </select>
                    </div>
                </div>
                <div class="flex flex-col gap-1.5 min-w-0">
                    <label class="label" for="ex-board">"Project "<span class="text-faint font-normal">"(optional)"</span></label>
                    <select id="ex-board" class="input" prop:value=board on:change=move |e| board.set(event_target_value(&e))>
                        <option value="" selected=move || board.get().is_empty()>"Not for a project"</option>
                        {boards.into_iter().map(|x| { let id = s(&x, "id"); let id2 = id.clone(); view! { <option value=id selected=move || board.get() == id2>{s(&x, "name")}</option> } }).collect_view()}
                    </select>
                    <p class="text-xs text-muted">"Costs for a project count against its profit once approved."</p>
                </div>
                <div class="flex flex-col gap-1.5 min-w-0">
                    <label class="label" for="ex-notes">"Notes "<span class="text-faint font-normal">"(optional)"</span></label>
                    <textarea id="ex-notes" class="input min-h-[72px] py-2" maxlength="1000" prop:value=notes on:input=move |e| notes.set(event_target_value(&e))></textarea>
                </div>
                <div class="flex flex-col gap-1.5 min-w-0">
                    <span class="label">"Receipt"</span>
                    <label class="self-start inline-flex items-center gap-1.5 min-h-11 text-sm font-semibold text-brand-text hover:underline cursor-pointer max-w-full">
                        <Svg html=ui::lucide(lucide::PAPERCLIP, "size-4 shrink-0") />
                        <span class="truncate">{move || file_name.get().unwrap_or_else(|| old_file.clone().map(|f| format!("Replace {f}")).unwrap_or_else(|| "Attach a photo or PDF".into()))}</span>
                        <input node_ref=file type="file" accept=ACCEPT class="sr-only"
                            on:change=move |e| { let i: web_sys::HtmlInputElement = event_target(&e); file_name.set(i.files().and_then(|f| f.get(0)).map(|f| f.name())); } />
                    </label>
                    <p class="text-xs text-muted">"JPG, PNG, WebP, GIF or PDF, up to 10 MB."</p>
                </div>
                {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class=format!("btn-secondary {PHONE_BTN}") disabled=move || pending.get() on:click=move |_| go2(false)>"Save draft"</button>
                    <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get()>{move || if pending.get() { "Sending…" } else { "Send for approval" }}</button>
                </div>
            </form>
        </Modal>
    }
}
