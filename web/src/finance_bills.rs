//! Finance → Bills (components/subcontractors/BillsTab.tsx, BillActions.tsx) and the contractor's Finance → Invoices
//! at /my-invoices (app/(app)/my-invoices/page.tsx, MyInvoicesClient.tsx). /invoices sends staff to the right place
//! (the client portal isn't in the Rust build).
use super::staff::{empty_state, enc, history, list, loader, payments, run, seg_links, tiles, PayerActions, PHONE_BTN};
use super::{arr, b, s};
use crate::{api, finance_math as fm, projects::Modal, ui::{self, lucide, Confirm, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::{json, Value};

#[component]
pub fn BillsTab() -> impl IntoView {
    let q = use_query_map();
    let l = loader(move || {
        let (st, bill) = q.with(|m| (m.get("status").unwrap_or_default(), m.get("bill").unwrap_or_default()));
        format!("/api/finance/bills?status={}&bill={}", enc(&st), enc(&bill))
    });
    let (data, err, reload) = (l.data, l.err, l.reload);
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, _) => view! { <p class="text-sm text-muted">"Loading…"</p> }.into_any(),
            (Some(d), _) if b(&d, "empty") => empty_state(lucide::FILE_TEXT, "No invoices from contractors yet",
                "When a contractor sends an invoice in Omnexiar it arrives here to approve and pay. Add contractors in People → Contractors.", Some(("/team/subcontractors", "Contractors"))).into_any(),
            (Some(d), _) => {
                let rows = arr(&d, "rows");
                let empty = rows.is_empty();
                let panel = d["panel"].clone();
                view! {
                    {tiles(&d)}
                    {seg_links("Filter bills by status", &d)}
                    <div class="flex flex-col lg:flex-row gap-4 row-stretch">
                        {list("Bills", rows, false, empty)}
                        {(!panel.is_null()).then(|| view! { <BillPanel p=panel.clone() reload=reload /> })}
                    </div>
                }.into_any()
            }
        }}
    }
}

fn lines(p: &Value) -> impl IntoView {
    view! {
        <ul class="flex flex-col gap-3">
            {arr(p, "lines").into_iter().map(|l| view! {
                <li class="flex gap-2 text-xs">
                    <span class="flex-1 min-w-0 leading-[1.5] break-words">{s(&l, "description")}</span>
                    <span class="w-[96px] text-right leading-[1.5] text-faint tabular-nums">{s(&l, "qty")}</span>
                    <span class="w-[80px] text-right leading-[1.3] font-medium tabular-nums">{s(&l, "amount")}</span>
                </li>
            }).collect_view()}
        </ul>
        <hr class="border-line" />
    }
}

#[component]
fn BillPanel(p: Value, reload: Callback<()>) -> impl IntoView {
    view! {
        <aside class="card p-6 max-md:p-4 lg:w-[400px] shrink-0 flex flex-col gap-4 min-w-0" aria-label=format!("Invoice {}", s(&p, "number"))>
            <div class="flex items-start gap-2">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold break-words">{s(&p, "title")}</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1 break-words">{s(&p, "sub")}</p>
                </div>
                <span class=s(&p, "tagClass")>{s(&p, "tag")}</span>
            </div>
            {p["rejectReason"].as_str().map(|r| view! { <p class="rounded-xl bg-surface-2 p-3 text-xs leading-[1.5]"><span class="font-semibold">"Sent back:"</span>{format!(" {r}")}</p> })}
            {lines(&p)}
            <dl class="flex flex-col gap-1.5 text-xs">
                <div class="flex justify-between"><dt class="text-muted">"Subtotal"</dt><dd class="tabular-nums">{s(&p, "subtotal")}</dd></div>
                {(!p["tax"].is_null()).then(|| view! { <div class="flex justify-between"><dt class="text-muted">{s(&p["tax"], "label")}</dt><dd class="tabular-nums">{s(&p["tax"], "value")}</dd></div> })}
                <div class="flex justify-between text-sm font-semibold"><dt>"Total"</dt><dd class="tabular-nums">{s(&p, "total")}</dd></div>
                {p["paid"].as_str().map(|x| view! { <div class="flex justify-between"><dt class="text-muted">"Paid"</dt><dd class="tabular-nums">{x.to_string()}</dd></div> })}
                {p["due"].as_str().map(|x| view! { <div class="flex justify-between font-medium"><dt>"Still due"</dt><dd class="tabular-nums">{x.to_string()}</dd></div> })}
            </dl>
            {p["notes"].as_str().map(|n| view! { <p class="text-xs leading-[1.5] text-muted break-words"><span class="font-semibold text-fg">"Notes:"</span>{format!(" {n}")}</p> })}
            {(!p["file"].is_null()).then(|| view! {
                <a href=s(&p["file"], "href") target="_blank" rel="noopener external" class="self-start inline-flex items-center gap-1.5 min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline">
                    <Svg html=ui::lucide(lucide::FILE_TEXT, "size-4") />{s(&p["file"], "name")}
                </a>
            })}
            <PayerActions p=p.clone() kind="bills" reload=reload />
            {payments(&p)}
            {history(&p, "history")}
        </aside>
    }
}

// ───────────── /my-invoices (contractors) ─────────────

fn finance_header(active: &'static str, sub: &'static str) -> impl IntoView {
    view! {
        <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
            <div class="mr-auto min-w-0 lg:flex-1">
                <h1 class="h1">"Finance"</h1>
                <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">{sub}</span></p>
            </div>
            <nav class="seg items-center overflow-x-auto" aria-label="Sections">
                {[("invoices", "/my-invoices", "Invoices"), ("expenses", "/expenses", "Expenses")].into_iter().map(|(k, h, l)| {
                    let on = k == active;
                    view! { <A href=h attr:aria-current=on.then_some("page") attr:class=if on { "seg-item px-4 gap-2 seg-on" } else { "seg-item px-4 gap-2" }>{l}</A> }
                }).collect_view()}
            </nav>
        </div>
    }
}
pub(crate) fn contractor_header(active: &'static str) -> impl IntoView {
    finance_header(active, if active == "invoices" { "Send your invoices and expense claims to the company here. Owners and Finance approve them and pay you; you’ll see each step." }
        else { "Claim back what you paid for the company. Owners and Finance approve each claim and pay you; you’ll see each step." })
}

fn not_found(text: &'static str) -> AnyView {
    view! {
        <div class="page"><div class="card p-8 text-center">
            <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"This page doesn’t exist"</h1>
            <p class="text-sm text-muted mt-2">{text}</p>
        </div></div>
    }.into_any()
}

#[component]
pub fn MyInvoicesPage() -> impl IntoView {
    let q = use_query_map();
    let nav = use_navigate();
    let l = loader(move || format!("/api/my-invoices?inv={}", enc(&q.with(|m| m.get("inv").unwrap_or_default()))));
    let (data, err, reload) = (l.data, l.err, l.reload);
    document().set_title("Invoices");
    Effect::new(move |_| if let Some(r) = data.with(|d| d.as_ref().and_then(|d| d["redirect"].as_str().map(String::from))) { nav(&r, Default::default()); });
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) if e == "Not found" => not_found("Invoices are for contractors."),
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-delayed" role="alert">{e}</p></div> }.into_any(),
            (None, _) => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
            (Some(d), _) if !d["redirect"].is_null() => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
            (Some(d), _) => view! { <MyInvoices d=d reload=reload /> }.into_any(),
        }}
    }
}

#[component]
fn MyInvoices(d: Value, reload: Callback<()>) -> impl IntoView {
    let new_open = RwSignal::new(false);
    let disabled = d["disabled"].as_str().map(String::from);
    let ready = d["ready"].as_str().map(String::from);
    let waiting = d["waiting"].as_str().map(String::from);
    let hourly = b(&d, "hourly");
    let new_btn = move |label: &'static str| match disabled.clone() {
        Some(m) => view! { <p class="text-xs leading-[1.5] text-muted">{m}</p> }.into_any(),
        None => view! { <button type="button" class="btn-primary btn-sm" on:click=move |_| new_open.set(true)><Svg html=ui::lucide(lucide::PLUS, "size-4") />{label}</button> }.into_any(),
    };
    let invoices = arr(&d, "invoices");
    let panel = d["panel"].clone();
    let d2 = d.clone();
    view! {
        <div class="page space-y-8 max-md:pt-4 max-md:space-y-4">
            <div class="max-md:hidden">{contractor_header("invoices")}</div>
            <section class="card p-6 max-md:p-4 flex flex-wrap items-start gap-4" aria-labelledby="mi-contract">
                <div class="flex-1 min-w-[220px] flex flex-col gap-1">
                    <h2 id="mi-contract" class="text-base leading-[1.4] font-semibold">"Your contract"</h2>
                    <p class="text-sm leading-[1.5] break-words">{s(&d, "contractLine")}</p>
                    {d["budget"].as_str().map(|x| view! { <p class="text-xs leading-[1.5] text-muted">{x.to_string()}</p> })}
                    {d["contractHref"].as_str().map(|h| view! { <A href=h.to_string() attr:class="self-start inline-flex items-center min-h-11 -my-1 text-sm font-semibold text-brand-text hover:underline">"Open contract"</A> })}
                </div>
                <div class="flex flex-col gap-2 min-w-[200px]">
                    <p class="text-xs text-muted">"Paid to"</p>
                    <p class="text-sm">{s(&d, "bank")}</p>
                    <crate::wise_ui::BankDetailsButton payee="subcontractor" target="me" has=b(&d, "hasBank") wise=b(&d, "wise") currency=s(&d, "currency") done=reload />
                </div>
            </section>
            {ready.clone().map(|r| view! {
                <section class="card p-5 max-md:p-4 flex flex-wrap items-center gap-3 border-brand/40 bg-brand-subtle" aria-label="Ready to invoice">
                    <div class="flex-1 min-w-[220px]">
                        <p class="text-sm font-semibold">"Ready to invoice"</p>
                        <p class="text-sm text-muted">{r}</p>
                        {waiting.clone().map(|w| view! { <p class="text-xs text-faint mt-0.5">{w}</p> })}
                    </div>
                    {new_btn("Invoice it now")}
                </section>
            })}
            {(ready.is_none()).then(|| waiting.clone().map(|w| view! { <p class="text-sm text-muted">{w}</p> }))}
            <div class="flex flex-wrap items-center gap-3">
                <h2 class="mr-auto text-lg font-semibold">"Invoices"</h2>
                {ready.is_none().then(|| new_btn("New invoice"))}
            </div>
            {if invoices.is_empty() {
                empty_state(lucide::FILE_TEXT, "No invoices yet", if hourly { "Track your time; once your timesheet is approved, invoice it here." } else { "Invoice each payment in your contract when it’s due." }, None).into_any()
            } else {
                view! {
                    <div class="flex flex-col lg:flex-row gap-4 row-stretch">
                        {list("Your invoices", invoices, true, false)}
                        {(!panel.is_null()).then(|| view! { <MyPanel p=panel.clone() reload=reload /> })}
                    </div>
                }.into_any()
            }}
            {move || new_open.get().then(|| view! { <NewInvoiceDialog d=d2.clone() close=Callback::new(move |_| new_open.set(false)) reload=reload /> })}
        </div>
    }
}

#[component]
fn MyPanel(p: Value, reload: Callback<()>) -> impl IntoView {
    view! {
        <aside class="card p-6 max-md:p-4 lg:w-[400px] shrink-0 flex flex-col gap-4 min-w-0" aria-label=format!("Invoice {}", s(&p, "number"))>
            <div class="flex items-start gap-2">
                <h2 class="flex-1 min-w-0 text-base leading-[1.4] font-semibold break-words">{s(&p, "number")}</h2>
                <span class=s(&p, "tagClass")>{s(&p, "tag")}</span>
            </div>
            {p["rejectReason"].as_str().map(|r| view! { <p class="rounded-xl bg-delayed-bg p-3 text-xs leading-[1.5]"><span class="font-semibold">"Sent back:"</span>{format!(" {r}")}</p> })}
            {b(&p, "draft").then(|| view! { <p class="text-xs leading-[1.5] text-muted">"A draft only you can see. Add your PDF if you have one, then send it for approval."</p> })}
            {lines(&p)}
            <dl class="flex flex-col gap-1.5 text-xs">
                <div class="flex justify-between"><dt class="text-muted">"Subtotal"</dt><dd class="tabular-nums">{s(&p, "subtotal")}</dd></div>
                {(!p["tax"].is_null()).then(|| view! { <div class="flex justify-between"><dt class="text-muted">{s(&p["tax"], "label")}</dt><dd class="tabular-nums">{s(&p["tax"], "value")}</dd></div> })}
                <div class="flex justify-between text-sm font-semibold"><dt>"Total"</dt><dd class="tabular-nums">{s(&p, "total")}</dd></div>
                {p["paidSoFar"].as_str().map(|x| view! { <div class="flex justify-between"><dt class="text-muted">"Paid so far"</dt><dd class="tabular-nums">{x.to_string()}</dd></div> })}
            </dl>
            {p["notes"].as_str().map(|n| view! { <p class="text-xs text-muted break-words">{n.to_string()}</p> })}
            {(!p["file"].is_null()).then(|| view! {
                <a href=s(&p["file"], "href") target="_blank" rel="noopener external" class="self-start inline-flex items-center gap-1.5 min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline">
                    <Svg html=ui::lucide(lucide::FILE_TEXT, "size-4") />{s(&p["file"], "name")}
                </a>
            })}
            {b(&p, "editable").then(|| view! { <MyActions p=p.clone() reload=reload /> })}
            {(!arr(&p, "payments").is_empty()).then(|| view! {
                <ul class="flex flex-col gap-1.5 text-xs">
                    {arr(&p, "payments").into_iter().map(|x| view! { <li><span class="font-medium tabular-nums">{s(&x, "amount")}</span>" "<span class="text-muted">{s(&x, "text")}</span></li> }).collect_view()}
                </ul>
            })}
            {history(&p, "dates")}
        </aside>
    }
}

fn tax_of(v: &str) -> Option<f64> {
    let v = v.trim();
    let n = if v.is_empty() { 0.0 } else { v.parse::<f64>().ok()? };
    (n.is_finite() && (0.0..=30.0).contains(&n)).then_some(n)
}

fn number_tax_notes(number: RwSignal<String>, tax: RwSignal<String>, notes: RwSignal<String>) -> impl IntoView {
    view! {
        <div class="grid gap-3 sm:grid-cols-2">
            <div class="flex flex-col gap-1.5 min-w-0">
                <label class="label" for="mi-number">"Your invoice number"</label>
                <input id="mi-number" class="input" maxlength="40" placeholder="INV-001" prop:value=number on:input=move |e| number.set(event_target_value(&e)) />
            </div>
            <div class="flex flex-col gap-1.5 min-w-0">
                <label class="label" for="mi-tax">"VAT / tax you charge (%)"</label>
                <input id="mi-tax" class="input" inputmode="decimal" placeholder="0" prop:value=tax on:input=move |e| tax.set(event_target_value(&e)) />
            </div>
        </div>
        <div class="flex flex-col gap-1.5 min-w-0">
            <label class="label" for="mi-notes">"Notes "<span class="text-faint font-normal">"(optional)"</span></label>
            <textarea id="mi-notes" class="textarea" rows="3" maxlength="1000" prop:value=notes on:input=move |e| notes.set(event_target_value(&e))></textarea>
        </div>
    }
}

async fn upload_pdf(id: &str, f: &web_sys::File) -> Result<(), String> {
    let name: String = f.name().chars().take(200).collect();
    match api::post_file::<Value>(&format!("/api/subcontractor-invoices/{id}/file"), f, &enc(&name)).await {
        Ok(_) => Ok(()),
        Err(e) => Err(if e.error.is_empty() { "Upload failed".into() } else { e.error }),
    }
}

#[component]
fn NewInvoiceDialog(d: Value, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let nav = use_navigate();
    let hourly = b(&d, "hourly");
    let cur = s(&d, "currency");
    let sg = d["suggest"].clone();
    let items = arr(&d, "items");
    let from = RwSignal::new(s(&sg, "from"));
    let to = RwSignal::new(s(&sg, "to"));
    let picked = RwSignal::new(arr(&sg, "itemIds").iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<String>>());
    let number = RwSignal::new(s(&sg, "number"));
    let tax = RwSignal::new(s(&sg, "tax"));
    let notes = RwSignal::new(String::new());
    let pdf_name = RwSignal::new(None::<String>);
    let pdf = NodeRef::<leptos::html::Input>::new();
    let preview = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let seq = StoredValue::new(0u32);
    if hourly {
        Effect::new(move |_| {
            let (f, tt) = (from.get(), to.get());
            if f.is_empty() || tt.is_empty() { return; }
            let me = seq.get_value() + 1;
            seq.set_value(me);
            set_timeout(move || {
                if seq.try_get_value() != Some(me) { return; }
                spawn_local(async move {
                    if let Ok(v) = api::post::<Value, _>("/api/my-invoices/preview", &json!({ "from": f, "to": tt })).await {
                        if seq.try_get_value() == Some(me) { preview.try_set(Some(v)); }
                    }
                });
            }, std::time::Duration::from_millis(200));
        });
    }
    let cents_of: Vec<(String, i64)> = items.iter().map(|i| (s(i, "id"), i["cents"].as_i64().unwrap_or(0))).collect();
    let subtotal = move || if hourly { preview.with(|p| p.as_ref().and_then(|p| p["amountCents"].as_i64()).unwrap_or(0)) }
        else { picked.with(|ps| cents_of.iter().filter(|(id, _)| ps.contains(id)).map(|x| x.1).sum::<i64>()) };
    let nothing = move || if hourly { preview.with(|p| p.as_ref().is_some_and(|p| p["sec"].as_i64() == Some(0))) } else { picked.with(|p| p.is_empty()) };
    let c2 = cur.clone();
    let total_line = move || {
        let sub = subtotal();
        let tp = tax.with(|v| tax_of(v))?;
        (sub > 0).then(|| (if tp > 0.0 { format!("Total incl. {} VAT", format!("{tp}%")) } else { "Total".into() }, fm::money(sub + (sub as f64 * tp / 100.0).round() as i64, &c2, true)))
    };
    let go = move |send: bool| {
        let Some(tp) = tax.with_untracked(|v| tax_of(v)) else { error.set(Some("Enter VAT / tax between 0 and 30%".into())); return };
        let num = number.get_untracked().trim().to_string();
        if num.is_empty() { error.set(Some("Enter your invoice number".into())); return; }
        if pending.get_untracked() { return; }
        error.set(None);
        pending.set(true);
        let body = if hourly { json!({ "kind": "HOURLY", "from": from.get_untracked(), "to": to.get_untracked(), "number": num, "taxPct": tp, "notes": notes.get_untracked() }) }
            else { json!({ "kind": "ITEMS", "itemIds": picked.get_untracked(), "number": num, "taxPct": tp, "notes": notes.get_untracked() }) };
        let file = pdf.get_untracked().and_then(|i| i.files()).and_then(|f| f.get(0));
        let nav = nav.clone();
        spawn_local(async move {
            let r = match api::post::<Value, _>("/api/my-invoices", &body).await {
                Ok(v) => v,
                Err(e) => { if !e.signed_out() { error.try_set(Some(e.error)); } pending.try_set(false); return; }
            };
            let id = s(&r, "id");
            let mut send = send;
            let mut note = String::new();
            if let Some(f) = file {
                if upload_pdf(&id, &f).await.is_err() { note = " The PDF didn’t upload, so it’s saved as a draft: attach it and send it from there.".into(); send = false; }
            }
            if send {
                match api::post::<Value, _>(&format!("/api/my-invoices/{id}/submit"), &json!({})).await {
                    Ok(_) => {
                        t.success(format!("{num} sent for approval. You’ll be told when it’s approved and paid."));
                        close.run(());
                        nav(&format!("/my-invoices?inv={id}"), Default::default());
                        reload.run(());
                        return;
                    }
                    Err(e) => note = format!(" Saved as a draft: {}", e.error),
                }
            }
            if note.is_empty() { t.success(format!("Draft {num} saved.")) } else { t.info(format!("Draft {num} saved.{note}")) }
            close.run(());
            nav(&format!("/my-invoices?inv={id}"), Default::default());
            reload.run(());
        });
    };
    let go2 = go.clone();
    view! {
        <Modal title="New invoice".to_string() size="520" close=close description=if hourly { "Approved time that isn’t on another invoice, at your contract rate." } else { "Pick the payments from your contract this invoice is for." }.to_string()>
            <form on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); go(true); } class="flex flex-col gap-4" novalidate>
                {if hourly { view! {
                    <div class="flex flex-col gap-3">
                        <div class="grid gap-3 grid-cols-2">
                            <div class="flex flex-col gap-1.5 min-w-0"><label class="label" for="mi-from">"From"</label><input id="mi-from" class="input" type="date" prop:value=from on:input=move |e| from.set(event_target_value(&e)) /></div>
                            <div class="flex flex-col gap-1.5 min-w-0"><label class="label" for="mi-to">"To"</label><input id="mi-to" class="input" type="date" prop:value=to on:input=move |e| to.set(event_target_value(&e)) /></div>
                        </div>
                        <div class="rounded-xl bg-black/20 border border-line p-3 flex flex-col gap-1.5 text-sm" aria-live="polite">
                            {move || match preview.get() {
                                None => view! { <span class="text-muted">"Checking your approved time…"</span> }.into_any(),
                                Some(p) if p["sec"].as_i64() == Some(0) => view! { <span class="text-muted">"No approved time to invoice between these dates."</span> }.into_any(),
                                Some(p) => view! {
                                    <span class="flex justify-between gap-3 font-semibold"><span>{s(&p, "hours")}</span><span class="tabular-nums">{s(&p, "amount")}</span></span>
                                    {arr(&p, "projects").into_iter().map(|x| view! { <span class="flex justify-between gap-3 text-xs text-muted"><span class="truncate">{s(&x, "name")}</span><span class="tabular-nums">{s(&x, "time")}</span></span> }).collect_view()}
                                }.into_any(),
                            }}
                            {move || preview.get().and_then(|p| p["pending"].as_str().map(String::from)).map(|x| view! { <span class="text-xs text-warning">{x}</span> })}
                        </div>
                    </div>
                }.into_any() } else { view! {
                    <fieldset class="flex flex-col gap-1">
                        <legend class="label">"Payments"</legend>
                        {items.is_empty().then(|| view! { <p class="text-xs text-muted">"Every payment in your contract is already on an invoice."</p> })}
                        {items.iter().map(|i| {
                            let id = s(i, "id");
                            let (i1, i2) = (id.clone(), id.clone());
                            view! {
                                <label class="flex items-start gap-2 min-h-11 py-1 text-sm">
                                    <input type="checkbox" class="mt-1" prop:checked=move || picked.with(|p| p.contains(&i1))
                                        on:change=move |e| { let on = event_target_checked(&e); let i2 = i2.clone(); picked.update(|p| if on { if !p.contains(&i2) { p.push(i2) } } else { p.retain(|x| *x != i2) }); } />
                                    <span class="flex-1 min-w-0 break-words">{s(i, "title")}<span class="block text-xs text-muted">{s(i, "due")}</span></span>
                                    <span class="tabular-nums">{s(i, "amount")}</span>
                                </label>
                            }
                        }).collect_view()}
                    </fieldset>
                }.into_any() }}
                {number_tax_notes(number, tax, notes)}
                <div class="flex flex-col gap-1.5 min-w-0">
                    <span class="label">"Your PDF "<span class="text-faint font-normal">"(optional)"</span></span>
                    <label class="self-start inline-flex items-center gap-1.5 min-h-11 text-sm font-semibold text-brand-text hover:underline cursor-pointer">
                        <Svg html=ui::lucide(lucide::PAPERCLIP, "size-4") /><span class="truncate max-w-[300px]">{move || pdf_name.get().unwrap_or_else(|| "Attach a PDF".into())}</span>
                        <input node_ref=pdf type="file" accept="application/pdf,.pdf" class="sr-only"
                            on:change=move |e| { let i: web_sys::HtmlInputElement = event_target(&e); pdf_name.set(i.files().and_then(|f| f.get(0)).map(|f| f.name())); } />
                    </label>
                </div>
                {move || total_line().map(|(l, v)| view! { <p class="flex justify-between text-sm font-semibold border-t border-line pt-3"><span>{l}</span><span class="tabular-nums">{v}</span></p> })}
                {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class=format!("btn-secondary {PHONE_BTN}") disabled=move || pending.get() || nothing() on:click=move |_| go2(false)>"Save draft"</button>
                    <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get() || nothing() || number.with(|n| n.trim().is_empty())>{move || if pending.get() { "Sending…" } else { "Send for approval" }}</button>
                </div>
            </form>
        </Modal>
    }
}

#[component]
fn MyActions(p: Value, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let nav = use_navigate();
    let id = s(&p, "id");
    let num = s(&p, "number");
    let has_file = !p["file"].is_null();
    let rejected = s(&p, "status") == "REJECTED";
    let busy = RwSignal::new(false);
    let edit = RwSignal::new(false);
    let deleting = RwSignal::new(false);
    let done = Callback::new(move |_: Value| reload.run(()));
    let nav2 = nav.clone();
    // Made here, not in the confirm dialog: that dialog is gone by the time the delete answers.
    let gone = Callback::new(move |_: Value| { nav2("/my-invoices", Default::default()); reload.run(()); });
    let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
    let upload = move |e: leptos::ev::Event| {
        let el: web_sys::HtmlInputElement = event_target(&e);
        let Some(f) = el.files().and_then(|l| l.get(0)) else { return };
        el.set_value("");
        let id = i1.clone();
        busy.set(true);
        spawn_local(async move {
            match upload_pdf(&id, &f).await { Ok(()) => { t.success("PDF attached."); reload.run(()); } Err(e) => t.error(e) }
            busy.try_set(false);
        });
    };
    let p2 = p.clone();
    let n2 = num.clone();
    view! {
        <div class="flex flex-col gap-3">
            <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
                <input type="file" accept="application/pdf,.pdf" class="sr-only" id=format!("mi-file-{id}") on:change=upload />
                <label for=format!("mi-file-{id}") class="inline-flex items-center gap-1.5 min-h-11 text-sm font-semibold text-brand-text hover:underline cursor-pointer"><Svg html=ui::lucide(lucide::PAPERCLIP, "size-4") />{if has_file { "Replace PDF" } else { "Attach your PDF" }}</label>
                {has_file.then(|| view! {
                    <button type="button" class="min-h-11 text-sm text-muted hover:underline" disabled=move || busy.get()
                        on:click=move |_| { let id = i2.clone(); spawn_local(async move {
                            if api::post::<Value, _>(&format!("/api/subcontractor-invoices/{id}/file/remove"), &json!({})).await.is_err() { t.error("Couldn’t remove the PDF"); }
                            reload.run(());
                        }); }>"Remove PDF"</button>
                })}
                <button type="button" class="min-h-11 text-sm font-semibold text-brand-text hover:underline" on:click=move |_| edit.set(true)>"Edit number, VAT and notes"</button>
            </div>
            <div class="flex flex-wrap gap-2 max-md:flex-col">
                <button type="button" class=format!("btn-primary btn-sm {PHONE_BTN}") disabled=move || busy.get()
                    on:click=move |_| run(t, format!("/api/my-invoices/{i3}/submit"), json!({}), busy, done)>{if rejected { "Send again for approval" } else { "Send for approval" }}</button>
                <button type="button" class=format!("btn-ghost btn-sm {PHONE_BTN}") disabled=move || busy.get() on:click=move |_| deleting.set(true)>"Delete"</button>
            </div>
            {move || deleting.get().then(|| {
                let id = i4.clone();
                view! {
                    <Confirm title=format!("Delete {n2}?") body="Its hours or payments are freed so you can invoice them again." confirm_label="Delete" danger=true
                        on_confirm=Callback::new(move |_| { deleting.set(false); run(t, format!("/api/my-invoices/{id}/delete"), json!({}), busy, gone); })
                        on_cancel=Callback::new(move |_| deleting.set(false)) />
                }
            })}
            {move || edit.get().then(|| view! { <EditDialog p=p2.clone() close=Callback::new(move |_| edit.set(false)) reload=reload /> })}
        </div>
    }
}

#[component]
fn EditDialog(p: Value, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let id = s(&p, "id");
    let number = RwSignal::new(s(&p, "number"));
    let tax = RwSignal::new(s(&p, "taxPct"));
    let notes = RwSignal::new(s(&p, "notesRaw"));
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let save = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let Some(tp) = tax.with_untracked(|v| tax_of(v)) else { error.set(Some("Enter VAT / tax between 0 and 30%".into())); return };
        let id = id.clone();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/my-invoices/{id}"), &json!({ "number": number.get_untracked(), "taxPct": tp, "notes": notes.get_untracked() })).await {
                Ok(v) => { t.success(s(&v, "ok")); close.run(()); reload.run(()); }
                Err(e) => if !e.signed_out() { error.try_set(Some(e.error)); },
            }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title=format!("Edit {}", s(&p, "number")) size="520" close=close>
            <form on:submit=save class="flex flex-col gap-4" novalidate>
                {number_tax_notes(number, tax, notes)}
                {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class=format!("btn-secondary {PHONE_BTN}") on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get() || number.with(|n| n.trim().is_empty())>{move || if pending.get() { "Saving…" } else { "Save" }}</button>
                </div>
            </form>
        </Modal>
    }
}

/// /invoices: the client portal's Invoices tab isn't in the Rust build. Staff: owners and Finance go to Finance,
/// everyone else to their own invoices (as the current app does).
#[component]
pub fn InvoicesRedirect() -> impl IntoView {
    let nav = use_navigate();
    spawn_local(async move {
        let to = match api::get::<Value>("/api/my-invoices").await {
            Ok(v) if !v["redirect"].is_null() => "/finance",
            Ok(_) => "/my-invoices",
            Err(e) if e.signed_out() => return,
            Err(_) => "/my-invoices",
        };
        nav(to, leptos_router::NavigateOptions { replace: true, ..Default::default() });
    });
    view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }
}
