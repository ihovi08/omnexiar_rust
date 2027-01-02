//! The invoice editor (src/app/(app)/finance/invoices/[id]/page.tsx, components/finance/InvoiceEditor.tsx). Figma:
//! Invoice — Edit draft (2084:5694) + Invoice — Send via Wise (2087:6743). Totals and "Before you send" are previewed
//! here with the same maths as the server (finance_math.rs); the server works everything out again on save.
//! Email isn't in the Rust build, so Send offers "I'll send it myself": download the PDF and mark the invoice as sent.
use super::{arr, b, call, i, more_menu, s, toggle, MENU_ITEM};
use crate::{api, contracts::editor::brand_mark, finance_math as fm, projects::Modal, ui::{self, lucide, Confirm, Prompt, Svg}};
use chrono::Duration;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use serde_json::{json, Map, Value};
use wasm_bindgen::JsCast;

#[derive(Clone, PartialEq)]
struct Line { key: String, description: String, qty: f64, unit: String, unit_cents: i64, vat_rate_id: String, user_id: Option<String> }

const CARD: &str = "card p-6 flex flex-col gap-4";
const CELL: &str = "w-full h-control rounded-full border border-transparent bg-transparent px-3 text-xs hover:bg-surface-2 focus:bg-surface-2 focus:border-focus outline-none transition-colors disabled:hover:bg-transparent";

fn add_days(iso: &str, n: i64) -> String { fm::parse_iso(iso).map(|d| fm::iso(d + Duration::days(n))).unwrap_or_default() }
fn days_between(a: &str, b: &str) -> i64 { match (fm::parse_iso(a), fm::parse_iso(b)) { (Some(a), Some(b)) => (b - a).num_days(), _ => 0 } }
fn focus(id: &str) { if let Some(el) = document().get_element_by_id(id).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) { let _ = el.focus(); } }
fn kv(k: String, v: String) -> impl IntoView {
    view! { <div class="flex items-start gap-3 text-xs"><span class="flex-1 leading-[1.5] text-muted">{k}</span><span class="leading-[1.5] font-medium text-right tabular-nums">{v}</span></div> }
}
fn read_field(label: &'static str, value: String, required: bool) -> impl IntoView {
    let id = format!("rf-{}", label.to_lowercase().replace(' ', "-"));
    view! {
        <div><span class="label" id=id.clone()>{label}{required.then(|| view! { <span class="text-delayed">" *"</span> })}</span>
            <p aria-labelledby=id class="input flex items-center text-fg/90 cursor-default">{value}</p></div>
    }
}

#[component]
pub fn InvoiceEditorPage() -> impl IntoView {
    let params = use_params_map();
    let q = use_query_map();
    let id = Memo::new(move |_| params.with(|p| p.get("id").unwrap_or_default()));
    let data = RwSignal::new(None::<Result<Value, String>>);
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let id = id.get();
        tick.track();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        {
            api::load::<Value>(&format!("/api/finance/invoices/{}", js_sys::encode_uri_component(&id).as_string().unwrap_or_default()), move |r| {
            if seq.try_get_value() != Some(me) { return; }
            match r { Ok(v) => { data.try_set(Some(Ok(v))); } Err(e) => if !e.signed_out() { data.try_set(Some(Err(e.error))); } }
        }); };
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    let open_send = q.with_untracked(|m| m.get("send").as_deref() == Some("1"));
    view! {
        {move || match data.get() {
            None => view! { <crate::ui::SkelPage kind="detail" /> }.into_any(),
            Some(Err(e)) => view! {
                <div class="page"><div class="card p-8 text-center">
                    <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"This invoice doesn’t exist"</h1>
                    <p class="text-sm text-muted mt-2">{e}</p>
                    <div class="mt-4"><A href="/finance" attr:class="btn-primary btn-sm">"Back to Invoices"</A></div>
                </div></div>
            }.into_any(),
            Some(Ok(d)) => view! { <Editor d=d reload=reload open_send=open_send /> }.into_any(),
        }}
    }
}

#[component]
fn Editor(d: Value, reload: Callback<()>, open_send: bool) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let inv = d["invoice"].clone();
    let client = d["client"].clone();
    let payment = d["payment"].clone();
    let brand = d["brand"].clone();
    let vat_rates: Vec<fm::VatRate> = serde_json::from_value(d["vatRates"].clone()).unwrap_or_default();
    let fields = arr(&d, "fields");
    let wise_links = b(&d, "wiseLinks");
    let wise_connected = b(&d, "wiseConnected");
    let id = s(&inv, "id");
    let number = s(&inv, "number");
    let cur = s(&inv, "currency");
    let status = s(&inv, "status");
    let ro = status != "DRAFT";
    let terms_days = i(&client, "paymentTermsDays");
    document().set_title(&number);

    let issue = RwSignal::new(s(&inv, "issueDate"));
    let due = RwSignal::new(s(&inv, "dueDate"));
    let contact = RwSignal::new(s(&inv, "billingContact"));
    let incl = RwSignal::new(b(&inv, "pricesIncludeVat"));
    let reverse = RwSignal::new(b(&inv, "reverseCharge"));
    let cf = RwSignal::new(inv["customFields"].as_object().cloned().unwrap_or_default());
    let hidden = RwSignal::new(inv["hiddenFields"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default());
    let lines = RwSignal::new(arr(&inv, "lines").iter().map(|l| Line {
        key: s(l, "key"), description: s(l, "description"), qty: l["qty"].as_f64().unwrap_or(0.0), unit: s(l, "unit"), unit_cents: i(l, "unitCents"),
        vat_rate_id: s(l, "vatRateId"), user_id: l["userId"].as_str().map(str::to_string),
    }).collect::<Vec<_>>());
    let dirty = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let saving = RwSignal::new(false);
    let send_open = RwSignal::new(open_send && !ro);
    // "Mark as sent" opens Send with "I'll send it myself" chosen, so it never emails the client by accident.
    let myself = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let add_field = RwSignal::new(false);
    let key_seq = StoredValue::new(0u32);

    // Unsaved changes: the browser asks before leaving (WCAG 3.3.4).
    let unload = window_event_listener(leptos::ev::beforeunload, move |e| if dirty.get_untracked() { e.prevent_default(); });
    on_cleanup(move || unload.remove());

    let rates = StoredValue::new(vat_rates.clone());
    let pct_of = move |id: &str| rates.with_value(|r| r.iter().find(|x| x.id == id).and_then(|x| x.pct).unwrap_or(0.0));
    let totals = Memo::new(move |_| {
        let li: Vec<fm::LineIn> = lines.with(|ls| ls.iter().map(|l| (l.qty, l.unit_cents, pct_of(&l.vat_rate_id))).collect());
        fm::compute_totals(&li, incl.get(), reverse.get())
    });
    let c2 = cur.clone();
    let m2 = move |c: i64| fm::money(c, &c2, true);
    let required: Vec<(String, String, String)> = fields.iter().filter(|f| b(f, "required")).map(|f| (s(f, "id"), s(f, "name"), s(f, "type"))).collect();
    let cl = client.clone();
    let checks = Memo::new(move |_| {
        let hourly = cl["hourlyCents"].as_i64();
        let rates_match = hourly.is_none() || lines.with(|ls| ls.iter().all(|l| l.unit != "h" || Some(l.unit_cents) == hourly));
        let values = cf.get();
        let name = s(&cl, "name");
        let vat = cl["vatNumber"].as_str().map(str::to_string);
        let rate = cl["rate"].as_str().map(str::to_string);
        fm::before_send_checks(fm::CheckIn {
            client_name: &name, required: required.clone(), values: &values, vat_number: vat.as_deref(), vat_valid: b(&cl, "vatValid"),
            rate: rate.as_deref(), rates_match, wise_links, wise_connected,
        })
    });
    let blocked = Memo::new(move |_| checks.with(|c| c.iter().any(|x| x.blocking && !x.ok)) || lines.with(|l| l.is_empty()));

    let id_sv = StoredValue::new(id.clone());
    let payload = move || json!({
        "issueDate": issue.get_untracked(), "dueDate": due.get_untracked(), "billingContact": contact.get_untracked(),
        "pricesIncludeVat": incl.get_untracked(), "reverseCharge": reverse.get_untracked(),
        "customFields": cf.get_untracked().into_iter().map(|(k, v)| (k, json!(v.as_str().unwrap_or_default()))).collect::<Map<String, Value>>(),
        "hiddenFields": hidden.get_untracked(),
        "lines": lines.get_untracked().into_iter().map(|l| json!({ "description": l.description, "qty": l.qty, "unit": l.unit, "unitCents": l.unit_cents, "vatRateId": l.vat_rate_id, "userId": l.user_id })).collect::<Vec<_>>(),
    });
    // save(quiet): true when saved. Quiet saves come before adding hours, downloading or marking as sent.
    let save = move |quiet: bool| async move {
        let id = id_sv.get_value();
        let sent = payload();
        match call(t, format!("/api/invoices/{id}"), sent.clone()).await {
            Some(r) => {
                // Anything typed while the save was on its way stays unsaved (and autosaves next).
                if payload() == sent { dirty.try_set(false); } else { dirty.try_set(true); }
                if !quiet { t.success(s(&r, "ok")); }
                true
            }
            None => false,
        }
    };
    // Autosave: a draft saves itself 0.8 s after the last change, so leaving the page never loses edits.
    let edit_seq = StoredValue::new(0u64);
    Effect::new(move |_| {
        if ro || !dirty.get() { return; }
        let n = edit_seq.get_value() + 1;
        edit_seq.set_value(n);
        set_timeout(move || {
            if edit_seq.try_get_value() != Some(n) || dirty.try_get_untracked() != Some(true) || saving.try_get_untracked() == Some(true) { return; }
            saving.set(true);
            spawn_local(async move { save(true).await; saving.try_set(false); });
        }, std::time::Duration::from_millis(800));
    });
    let touch = move || dirty.set(true);
    let set_line = move |key: String, f: Box<dyn Fn(&mut Line)>| { lines.update(|ls| if let Some(l) = ls.iter_mut().find(|l| l.key == key) { f(l) }); dirty.set(true); };
    let default_vat = vat_rates.iter().find(|r| r.is_default).or(vat_rates.first()).map(|r| r.id.clone()).unwrap_or_default();
    let dv = default_vat.clone();
    let add_line = move |desc: &str| {
        let k = key_seq.get_value() + 1;
        key_seq.set_value(k);
        lines.update(|ls| ls.push(Line { key: format!("new-{k}"), description: desc.into(), qty: 1.0, unit: "item".into(), unit_cents: 0, vat_rate_id: dv.clone(), user_id: None }));
        dirty.set(true);
    };
    let remove_line = move |l: Line| {
        let idx = lines.with_untracked(|ls| ls.iter().position(|x| x.key == l.key).unwrap_or(0));
        lines.update(|ls| ls.retain(|x| x.key != l.key));
        dirty.set(true);
        let label = if l.description.is_empty() { "line".to_string() } else { l.description.clone() };
        t.action(format!("Removed “{label}”"), "Undo", false, move || { let l = l.clone(); lines.try_update(|ls| { let at = idx.min(ls.len()); ls.insert(at, l); }); dirty.try_set(true); });
    };
    let hours_total = Memo::new(move |_| lines.with(|ls| ls.iter().filter(|l| l.unit == "h").map(|l| l.qty).sum::<f64>()));
    let adhoc = Memo::new(move |_| cf.with(|m| m.keys().filter(|k| k.starts_with("x:")).cloned().collect::<Vec<_>>()));
    let terms = move || days_between(&issue.get(), &due.get());

    let nav = navigate.clone();
    let duplicate = Callback::new(move |_: ()| {
        let nav = nav.clone();
        pending.set(true);
        spawn_local(async move {
            if let Some(r) = call(t, format!("/api/invoices/{}/duplicate", id_sv.get_value()), json!({})).await {
                t.success(s(&r, "ok"));
                nav(&format!("/finance/invoices/{}", s(&r, "id")), Default::default());
            }
            pending.try_set(false);
        });
    });
    let add_hours = move |_| {
        pending.set(true);
        spawn_local(async move {
            if !dirty.get_untracked() || save(true).await {
                if let Some(r) = call(t, format!("/api/invoices/{}/hours", id_sv.get_value()), json!({})).await { t.success(s(&r, "ok")); reload.run(()); }
            }
            pending.try_set(false);
        });
    };
    let download = Callback::new(move |_: ()| {
        spawn_local(async move {
            if dirty.get_untracked() && !save(true).await { return; }
            let _ = window().location().set_href(&format!("/api/invoices/{}/pdf?download=1&final=1", id_sv.get_value()));
        });
    });
    let preview = move |e: leptos::ev::MouseEvent| {
        if !dirty.get_untracked() { return; }
        e.prevent_default();
        spawn_local(async move {
            if save(true).await { let _ = window().open_with_url_and_target(&format!("/api/invoices/{}/pdf", id_sv.get_value()), "_blank"); }
        });
    };

    let (tag_cls, tag) = fm::status_tag(&status);
    let crumbs = {
        let mut sub = [Some(s(&client, "name")), inv["project"].as_str().map(str::to_string)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let period = s(&inv, "period");
        if period != "—" { sub.push_str(&if b(&inv, "fromHours") { format!(" · built from approved hours {period}") } else { format!(" · {period}") }); }
        sub
    };
    let pdf = format!("/api/invoices/{id}/pdf");
    let symbol = fm::currency_symbol(&cur);
    let cur_label = format!("{cur} · {symbol}");
    let id3 = id.clone();
    let menu = more_menu(format!("More actions for {number}"), "w-[220px]", false, move |close| {
        let pdf_dl = format!("/api/invoices/{}/pdf?download=1", id3);
        let xero = format!("/api/invoices/export?id={}", id3);
        view! {
            {(!ro).then(|| view! {
                <button role="menuitem" type="button" class=MENU_ITEM disabled=move || !dirty.get() || pending.get()
                    on:click=move |_| { close.run(()); pending.set(true); spawn_local(async move { save(false).await; reload.run(()); pending.try_set(false); }); }>
                    {move || if dirty.get() { "Save draft" } else { "Draft saved" }}</button>
                <button role="menuitem" type="button" class=MENU_ITEM disabled=move || pending.get() || blocked.get() title=move || blocked.get().then_some("Fill the required fields first")
                    on:click=move |_| { close.run(()); myself.set(true); send_open.set(true); }>"Mark as sent"</button>
            })}
            <button role="menuitem" type="button" class=MENU_ITEM disabled=move || pending.get() on:click=move |_| { close.run(()); duplicate.run(()); }>"Duplicate"</button>
            <a role="menuitem" class=MENU_ITEM href=pdf_dl rel="external" download="" on:click=move |_| close.run(())>"Download PDF"</a>
            {ro.then(|| view! { <a role="menuitem" class=MENU_ITEM href=xero.clone() rel="external" download="" on:click=move |_| close.run(())>"Export for Xero (CSV)"</a> })}
            {(!ro).then(|| view! {
                <div class="h-px bg-line my-0.5"></div>
                <button role="menuitem" type="button" class=format!("{MENU_ITEM} text-delayed") disabled=move || pending.get() on:click=move |_| { close.run(()); confirm_delete.set(true); }>"Delete draft"</button>
            })}
        }.into_any()
    });

    let field_views = fields.iter().map(|f| {
        let fid = s(f, "id");
        let html_id = format!("cf-{fid}");
        let kind = s(f, "type");
        let (k1, k2) = (fid.clone(), fid.clone());
        let value = move || cf.with(|m| m.get(&k1).and_then(|v| v.as_str()).unwrap_or_default().to_string());
        let set = move |v: String| { cf.update(|m| { m.insert(k2.clone(), json!(v)); }); touch(); };
        let req = b(f, "required");
        let label = view! { <label class="label" for=html_id.clone()>{s(f, "name")}{req.then(|| view! { <span class="text-delayed">" *"</span> })}{(!b(f, "onPdf")).then(|| view! { <span class="text-faint font-normal">" · internal"</span> })}</label> };
        let input = if kind == "dropdown" {
            let opts: Vec<String> = f["options"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let v2 = value.clone();
            view! {
                <select id=html_id class="input" disabled=ro aria-required=req.to_string() on:change=move |e| set(event_target_value(&e))>
                    <option value="" selected=move || v2().is_empty()>"Choose…"</option>
                    {opts.into_iter().map(|o| { let (o2, v3) = (o.clone(), value.clone()); view! { <option value=o.clone() selected=move || v3() == o2>{o.clone()}</option> } }).collect_view()}
                </select>
            }.into_any()
        } else {
            let ty = match kind.as_str() { "date" => "date", "email" => "email", _ => "text" };
            let placeholder = match kind.as_str() { "daterange" => "e.g. 1 – 30 Nov 2026", "person" => "Name", _ => "" };
            let im = matches!(kind.as_str(), "number" | "currency").then_some("decimal");
            view! { <input id=html_id class="input" disabled=ro aria-required=req.to_string() maxlength="200" type=ty inputmode=im placeholder=placeholder prop:value=value on:input=move |e| set(event_target_value(&e)) /> }.into_any()
        };
        view! { <div>{label}{input}</div> }
    }).collect_view();

    let brand_text = if brand["id"].is_null() { format!("{} has no trading name, so it goes out as Omnexiar with ROMBI PIXEL LTD’s details, the same as their emails.", s(&client, "name")) }
        else { format!("Logo, colours and legal footer follow {}’s trading name, the same as their emails.", s(&client, "name")) };
    let client_href = format!("/team/clients?client={}&view=portal", s(&client, "id"));
    let issue_change = move |v: String| { issue.set(v.clone()); touch(); if !v.is_empty() { due.set(add_days(&v, terms_days)); } };
    let rates_sv = rates;
    let m3 = m2.clone();
    let m4 = m2.clone();
    let m5 = m2.clone();
    let m6 = m2.clone();
    let send_view = {
        let (inv, client, payment, number, cur) = (inv.clone(), client.clone(), payment.clone(), number.clone(), cur.clone());
        let nav = navigate.clone();
        move || send_open.get().then(|| {
            let nav = nav.clone();
            let number = number.clone();
            let nav_email = nav.clone();
            let mark = Callback::new(move |to: String| {
                let nav = nav.clone();
                pending.set(true);
                spawn_local(async move {
                    if !dirty.get_untracked() || save(true).await {
                        let id = id_sv.get_value();
                        if let Some(r) = call(t, format!("/api/invoices/{id}/sent"), json!({ "to": to, "reminders": false, "autoMarkPaid": false })).await {
                            t.success(s(&r, "ok"));
                            send_open.set(false);
                            nav(&format!("/finance?inv={id}"), Default::default());
                        }
                    }
                    pending.try_set(false);
                });
            });
            let email = Callback::new(move |(to, attach, reminders): (String, bool, bool)| {
                let nav = nav_email.clone();
                pending.set(true);
                spawn_local(async move {
                    if !dirty.get_untracked() || save(true).await {
                        let id = id_sv.get_value();
                        if let Some(r) = call(t, format!("/api/invoices/{id}/email"), json!({ "to": to, "attachPdf": attach, "reminders": reminders, "autoMarkPaid": false })).await {
                            t.success(s(&r, "ok"));
                            send_open.set(false);
                            nav(&format!("/finance?inv={id}"), Default::default());
                        }
                    }
                    pending.try_set(false);
                });
            });
            view! { <SendDialog inv=inv.clone() client=client.clone() payment=payment.clone() number=number cur=cur.clone() total=Signal::derive({ let m5 = m5.clone(); move || m5(totals.get().total_cents) })
                wise_links=wise_links myself=myself.get_untracked() pending=pending close=Callback::new(move |_| send_open.set(false)) download=download mark=mark email=email /> }
        })
    };
    let nav3 = navigate.clone();
    let num3 = number.clone();

    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap items-end gap-4">
                <div class="mr-auto min-w-0">
                    <h1 class="h1 flex items-center gap-3">{number.clone()}<span class=format!("{tag_cls} text-xs font-medium")>{tag}</span></h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1"><A href=format!("/finance?inv={id}") attr:class="hover:underline">"Invoices"</A>{format!(" / {crumbs}")}</p>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                    {move || (dirty.get() && !ro).then(|| view! { <span class="text-xs text-muted" role="status">"Saving changes…"</span> })}
                    {(!ro).then(|| view! {
                        <button type="button" class="btn-secondary btn-sm" disabled=move || !dirty.get() || saving.get() || pending.get() aria-live="polite"
                            on:click=move |_| { saving.set(true); spawn_local(async move { if save(false).await { reload.run(()); } saving.try_set(false); }); }>
                            {move || if saving.get() { view! { "Saving…" }.into_any() } else if dirty.get() { view! { "Save draft" }.into_any() } else { view! { <Svg html=lucide(ui::lucide::CHECK, "size-3.5") />"Draft saved" }.into_any() }}
                        </button>
                    })}
                    <a href=pdf.clone() target="_blank" rel="noopener external" class="btn-secondary btn-sm" on:click=preview>"Preview PDF"</a>
                    {menu}
                    {(!ro).then(|| view! {
                        <button type="button" class="btn-primary btn-sm" disabled=move || blocked.get() || pending.get() title=move || blocked.get().then_some("Fill the required fields first")
                            on:click=move |_| { myself.set(false); send_open.set(true); }>"Send"</button>
                    })}
                </div>
            </div>

            <div class="flex flex-col xl:flex-row gap-4 items-start">
                <div class="flex-1 min-w-0 w-full flex flex-col gap-4">
                    <section class=CARD aria-labelledby="inv-details">
                        <h2 id="inv-details" class="text-base leading-[1.4] font-semibold">"Details"</h2>
                        <div class="grid gap-x-4 gap-y-3 sm:grid-cols-3">
                            {read_field("Client", s(&client, "name"), true)}
                            <div><label class="label" for="inv-date">"Invoice date"</label>
                                <input id="inv-date" type="date" class="input" disabled=ro prop:value=issue on:input=move |e| issue_change(event_target_value(&e)) /></div>
                            {read_field("Currency", cur_label, false)}
                            <div><label class="label" for="inv-contact">"Billing contact"</label>
                                <input id="inv-contact" class="input" disabled=ro maxlength="120" prop:value=contact on:input=move |e| { contact.set(event_target_value(&e)); touch(); } /></div>
                            <div><label class="label" for="inv-due">"Due date "<span class="text-faint font-normal">{move || format!("· {} days", terms())}</span></label>
                                <input id="inv-due" type="date" class="input" disabled=ro min=move || issue.get() prop:value=due on:input=move |e| { due.set(event_target_value(&e)); touch(); } /></div>
                            {read_field("Project", inv["project"].as_str().unwrap_or("—").to_string(), false)}
                        </div>
                        <div class="rounded-xl bg-surface-2 p-4 flex flex-wrap items-center gap-3">
                            {brand_mark(&brand, 40, "rounded-lg")}
                            <div class="flex-1 min-w-[200px]">
                                <p class="text-sm leading-[1.5] font-semibold">{format!("Branded as {}", s(&brand, "name"))}</p>
                                <p class="text-xs leading-[1.5] text-muted">{brand_text}</p>
                            </div>
                            <a href=client_href class="inline-flex items-center min-h-11 px-1 text-xs font-medium text-brand-text hover:underline">"Change on the client"</a>
                        </div>
                    </section>

                    <section class=CARD aria-labelledby="inv-cf">
                        <div class="flex items-start gap-2">
                            <div class="flex-1"><h2 id="inv-cf" class="text-base leading-[1.4] font-semibold">"Custom fields"</h2>
                                <p class="text-xs leading-[1.5] text-muted">"Set in "<A href="/settings/invoicing" attr:class="text-brand-text hover:underline">"Settings → Invoicing"</A>". Shown on the PDF unless hidden."</p></div>
                            {(!ro).then(|| view! { <button type="button" class="h-11 -my-2 px-2 text-xs font-medium text-brand-text hover:underline" on:click=move |_| add_field.set(true)>"+ Add field"</button> })}
                        </div>
                        <div class="grid gap-x-4 gap-y-3 sm:grid-cols-3">{field_views}</div>
                        <For each=move || adhoc.get() key=|k| k.clone() let:k>
                            {
                                let name = k[2..].to_string();
                                let (k1, k2, k3, k4) = (k.clone(), k.clone(), k.clone(), k.clone());
                                let shown = move || hidden.with(|h| !h.contains(&k1));
                                view! {
                                    <div class="rounded-lg border border-dashed border-line-strong px-3 py-2 flex items-center gap-3">
                                        <div class="flex-1 min-w-0">
                                            <label for=format!("cf-{k}") class="block text-xs leading-[1.5] font-medium">{format!("{name} · this invoice only")}</label>
                                            <input id=format!("cf-{k}") class="w-full bg-transparent text-xs leading-[1.5] text-muted outline-none focus-visible:outline-2 focus-visible:outline-focus rounded" disabled=ro maxlength="200"
                                                placeholder="Value" prop:value=move || cf.with(|m| m.get(&k2).and_then(|v| v.as_str()).unwrap_or_default().to_string())
                                                on:input=move |e| { let v = event_target_value(&e); cf.update(|m| { m.insert(k3.clone(), json!(v)); }); touch(); } />
                                        </div>
                                        <span class="text-xs text-muted">"Show on PDF"</span>
                                        {let (n2, k5) = (name.clone(), k4.clone()); move || toggle(shown(), format!("Show {n2} on the PDF"), ro, { let k = k5.clone(); move |v| { let k = k.clone(); hidden.update(|h| if v { h.retain(|x| *x != k) } else { h.push(k) }); touch(); } })}
                                        {(!ro).then(|| { let k6 = k4.clone(); view! {
                                            <button type="button" aria-label=format!("Remove {name}") class="size-11 -mr-2 grid place-items-center rounded-full text-muted hover:bg-surface-2"
                                                on:click=move |_| { cf.update(|m| { m.remove(&k6); }); touch(); }><Svg html=lucide(ui::lucide::X, "size-4") /></button>
                                        } })}
                                    </div>
                                }
                            }
                        </For>
                    </section>

                    <section class=CARD aria-labelledby="inv-lines">
                        <div class="flex items-center gap-2">
                            <div class="flex-1 min-w-0"><h2 id="inv-lines" class="text-base leading-[1.4] font-semibold">"Line items"</h2>
                                <p class="text-xs leading-[1.5] text-muted mt-0.5">{let from_hours = b(&inv, "fromHours"); move || {
                                    let n = lines.with(|l| l.len());
                                    let h = hours_total.get();
                                    format!("{n} {}{}", if n == 1 { "line" } else { "lines" }, if h != 0.0 { format!(" · {} h{}", (h * 100.0).round() / 100.0, if from_hours { " from approved timesheets" } else { "" }) } else { String::new() })
                                }}</p></div>
                            {(!ro && b(&inv, "hasProject")).then(|| view! { <button type="button" class="btn-secondary btn-sm" disabled=move || pending.get() on:click=add_hours>"Add from approved hours"</button> })}
                            {(!ro).then(|| { let add = add_line.clone(); view! {
                                <button type="button" class="btn-ghost btn-sm" on:click=move |_| {
                                    add("");
                                    let k = format!("line-desc-new-{}", key_seq.get_value());
                                    set_timeout(move || focus(&k), std::time::Duration::from_millis(50));
                                }>"+ Add line"</button>
                            } })}
                        </div>
                        <div class="overflow-x-auto">
                            <table class="w-full min-w-[640px] text-xs">
                                <caption class="sr-only">"Line items"</caption>
                                <thead><tr class="border-b border-line">
                                    <th scope="col" class="th-cell text-left py-2">"Description"</th>
                                    <th scope="col" class="th-cell text-right py-2 pl-3 w-[82px]">"Qty"</th>
                                    <th scope="col" class="th-cell text-right py-2 pl-3 w-[102px]">"Unit price"</th>
                                    <th scope="col" class="th-cell text-left py-2 pl-3 w-[162px]">"VAT"</th>
                                    <th scope="col" class="th-cell text-right py-2 pl-3 w-[102px]">"Amount"</th>
                                    {(!ro).then(|| view! { <th scope="col" class="w-11"><span class="sr-only">"Remove"</span></th> })}
                                </tr></thead>
                                <tbody>
                                    {move || {
                                        let ls = lines.get();
                                        if ls.is_empty() { return view! { <tr><td colspan="6" class="py-6 text-center text-muted">"No lines. Add at least one before sending."</td></tr> }.into_any(); }
                                        ls.into_iter().enumerate().map(|(n, l)| {
                                            let n = n + 1;
                                            let (k1, k2, k3, k4) = (l.key.clone(), l.key.clone(), l.key.clone(), l.key.clone());
                                            let l2 = l.clone();
                                            let m = m6.clone();
                                            view! {
                                                <tr class="border-b border-line">
                                                    <td class="py-2.5 pr-2"><input id=format!("line-desc-{}", l.key) aria-label=format!("Line {n} description") class=CELL disabled=ro maxlength="200" placeholder="Description"
                                                        prop:value=l.description.clone() on:change=move |e| { let v = event_target_value(&e); set_line(k1.clone(), Box::new(move |x| x.description = v.clone())); } /></td>
                                                    <td class="py-2.5 pl-3"><NumCell label=format!("Line {n} quantity") disabled=ro value=l.qty prefix=String::new() suffix=if l.unit == "h" { " h".into() } else { String::new() }
                                                        change=Callback::new(move |v: f64| set_line(k2.clone(), Box::new(move |x| x.qty = v))) /></td>
                                                    <td class="py-2.5 pl-3"><NumCell label=format!("Line {n} unit price") disabled=ro value=l.unit_cents as f64 / 100.0 prefix=symbol.clone() suffix=String::new()
                                                        change=Callback::new(move |v: f64| set_line(k3.clone(), Box::new(move |x| x.unit_cents = (v * 100.0).round() as i64))) /></td>
                                                    <td class="py-2.5 pl-3"><VatPicker rates=rates_sv.get_value() value=l.vat_rate_id.clone() disabled=ro || reverse.get() label=format!("Line {n} VAT")
                                                        display=reverse.get().then(|| "Reverse charge".to_string()) change=Callback::new(move |v: String| set_line(k4.clone(), Box::new(move |x| x.vat_rate_id = v.clone()))) /></td>
                                                    <td class="py-2.5 pl-3 text-right font-medium tabular-nums">{m(fm::js_round(l.qty * l.unit_cents as f64))}</td>
                                                    {(!ro).then(|| view! { <td class="py-2.5 text-right"><button type="button" aria-label=format!("Remove line {n}") class="size-control grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg"
                                                        on:click=move |_| remove_line(l2.clone())><Svg html=lucide(ui::lucide::X, "size-4") /></button></td> })}
                                                </tr>
                                            }
                                        }).collect_view().into_any()
                                    }}
                                </tbody>
                            </table>
                        </div>
                    </section>
                </div>

                <aside class="w-full xl:w-[380px] shrink-0 flex flex-col gap-4">
                    <section class=CARD aria-labelledby="inv-totals">
                        <h2 id="inv-totals" class="text-base leading-[1.4] font-semibold">"Totals"</h2>
                        <div class="flex items-center gap-3 min-h-6 text-xs"><span class="flex-1 leading-[1.5]">"Prices include VAT"</span>
                            {move || toggle(incl.get(), "Prices include VAT".into(), ro, move |v| { incl.set(v); touch(); })}</div>
                        <hr class="border-line" />
                        {move || kv("Subtotal".into(), m4(totals.get().subtotal_cents))}
                        <p class="eyebrow">"VAT breakdown"</p>
                        {move || {
                            let tt = totals.get();
                            if reverse.get() { kv("Reverse charge · customer accounts for VAT".into(), m2(0)).into_any() }
                            else { tt.breakdown.iter().map(|g| kv(format!("{} on {}", fm::fmt_pct(g.pct), m2(g.net_cents)), m2(g.vat_cents))).collect_view().into_any() }
                        }}
                        // Discount: an amount or a % of the lines so far, added as a line with a negative price.
                        {(!ro).then(|| {
                            let asking = RwSignal::new(false);
                            let raw = RwSignal::new(String::new());
                            let dv2 = default_vat.clone();
                            let c3 = cur.clone();
                            let apply = move || {
                                let text = raw.get_untracked().trim().to_string();
                                let positive: i64 = lines.with_untracked(|ls| ls.iter().map(|l| (l.qty * l.unit_cents as f64).round() as i64).filter(|c| *c > 0).sum());
                                let (label, cents) = if let Some(p) = text.strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok()).filter(|p| *p > 0.0 && *p <= 100.0) {
                                    (format!("Discount {}%", p), (positive as f64 * p / 100.0).round() as i64)
                                } else if let Some(c) = fm::money_cents(&text).filter(|c| *c > 0) { ("Discount".to_string(), c) } else {
                                    t.error("Type an amount like 250 or a percentage like 10%"); return;
                                };
                                if cents <= 0 { t.error("Add the lines to discount first"); return; }
                                let k = key_seq.get_value() + 1;
                                key_seq.set_value(k);
                                lines.update(|ls| ls.push(Line { key: format!("new-{k}"), description: label, qty: 1.0, unit: "item".into(), unit_cents: -cents, vat_rate_id: dv2.clone(), user_id: None }));
                                dirty.set(true);
                                asking.set(false);
                                raw.set(String::new());
                            };
                            let apply2 = apply.clone();
                            let discount = move || lines.with(|ls| ls.iter().map(|l| (l.qty * l.unit_cents as f64).round() as i64).filter(|c| *c < 0).sum::<i64>());
                            view! {
                                <div class="flex items-center gap-2 text-xs min-h-11 -my-3">
                                    {move || if asking.get() { let apply = apply2.clone(); view! {
                                        <input class="input h-9 w-[160px]" aria-label="Discount: amount or %" placeholder="250 or 10%" prop:value=raw autofocus
                                            on:input=move |e| raw.set(event_target_value(&e))
                                            on:keydown=move |e| { if e.key() == "Enter" { e.prevent_default(); apply(); } else if e.key() == "Escape" { asking.set(false); } } />
                                        <button type="button" class="btn-secondary btn-sm" on:click={let apply = apply2.clone(); move |_| apply()}>"Add"</button>
                                        <button type="button" class="btn-ghost btn-sm" on:click=move |_| asking.set(false)>"Cancel"</button>
                                    }.into_any() } else { view! {
                                        <button type="button" class="h-11 text-muted hover:text-fg" on:click=move |_| asking.set(true)>"+ Add discount"</button>
                                    }.into_any() }}
                                    <span class="flex-1"></span>
                                    <span class="text-muted tabular-nums">{move || { let d = discount(); if d < 0 { format!("−{}", fm::money(-d, &c3, true)) } else { "—".into() } }}</span>
                                </div>
                            }
                        })}
                        <hr class="border-line" />
                        <div class="flex items-baseline font-semibold"><span class="flex-1 text-sm">"Total due"</span><span class="text-base tabular-nums">{move || m3(totals.get().total_cents)}</span></div>
                    </section>

                    {(!ro).then(|| view! {
                        <section class=CARD aria-labelledby="inv-checks">
                            <div class="flex items-center"><h2 id="inv-checks" class="flex-1 text-base leading-[1.4] font-semibold">"Before you send"</h2>
                                {move || { let c = checks.get(); let done = c.iter().filter(|x| x.ok).count(); view! { <span class=if done == c.len() { "tag-done" } else { "tag-warning" }>{format!("{done} of {}", c.len())}</span> } }}</div>
                            <ul class="flex flex-col gap-3">
                                {move || checks.get().into_iter().map(|c| {
                                    let icon = if c.ok { lucide(ui::lucide::CIRCLE_CHECK, "size-4 text-delivered shrink-0") } else if c.blocking { lucide(ui::lucide::CIRCLE_X, "size-4 text-delayed shrink-0") } else { lucide(ui::lucide::INFO, "size-4 text-warning shrink-0") };
                                    let aria = if c.ok { "Done" } else if c.blocking { "Missing" } else { "Note" };
                                    view! {
                                        <li class="flex items-center gap-2 text-xs leading-[1.5]">
                                            <span role="img" aria-label=aria class="contents"><Svg html=icon /></span>
                                            <span class="flex-1">{c.label.clone()}</span>
                                            {(!c.ok).then_some(c.fix.clone()).flatten().map(|f| view! { <button type="button" class="h-11 -my-3 px-2 text-brand-text font-medium hover:underline" on:click=move |_| focus(&f)>"Add"</button> })}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                            {move || blocked.get().then(|| view! { <p class="text-xs leading-[1.5] text-muted">"Send invoice stays disabled until required fields are filled."</p> })}
                        </section>
                    })}

                    <section class=CARD aria-labelledby="inv-tax">
                        <h2 id="inv-tax" class="text-base leading-[1.4] font-semibold">"Client tax details"</h2>
                        <div class="flex items-start gap-2 text-xs">
                            <div class="flex-1"><p class="leading-[1.5] text-muted">"Client VAT number"</p><p class="leading-[1.5] font-medium">{client["vatNumber"].as_str().unwrap_or("None on file").to_string()}</p></div>
                            {client["vatNumber"].as_str().map(|_| if b(&client, "vatValid") { view! { <span class="tag-done">"Valid · HMRC"</span> } } else { view! { <span class="tag-warning">"Not checked"</span> } })}
                        </div>
                        <div class="flex items-start gap-3 text-xs">
                            <div class="flex-1"><p class="leading-[1.5]">"EU business client (reverse charge)"</p><p class="leading-[1.5] text-muted">"For EU business clients: VAT 0% and the legal wording is added to the PDF."</p></div>
                            {move || toggle(reverse.get(), "EU business client (reverse charge)".into(), ro, move |v| { reverse.set(v); touch(); })}
                        </div>
                    </section>

                    <section class=CARD aria-labelledby="inv-pay">
                        <div class="flex items-center"><h2 id="inv-pay" class="flex-1 text-base leading-[1.4] font-semibold">"Payment"</h2>
                            <span class=if wise_connected { "tag-done" } else { "tag-warning" }>{if wise_connected { "Wise connected" } else { "Wise not connected" }}</span></div>
                        {move || kv("Terms".into(), format!("{} days", terms()))}
                        {kv("Paid into".into(), s(&payment, "payInto"))}
                        {kv("Client can pay by".into(), if wise_links { "Bank transfer or Wise link".into() } else { "Bank transfer".into() })}
                        <div class="flex items-start gap-3 text-xs">
                            <div class="flex-1"><p class="leading-[1.5]">"Include Wise payment link"</p>
                                <p class="leading-[1.5] text-muted">{if wise_links { view! { "A Wise Quick Pay link with the amount and invoice number is on the PDF and the client portal" }.into_any() }
                                    else { view! { "Add your Wise Quick Pay link in Settings → Wise payments." }.into_any() }}</p></div>
                            {toggle(wise_links, "Include Wise payment link".into(), true, |_| {})}
                        </div>
                        {kv("Late fee".into(), s(&payment, "lateFee"))}
                    </section>
                    {ro.then(|| view! {
                        <p class="text-xs text-muted px-1">{if status == "PAID" { format!("Paid {}.", s(&inv, "paidAt")) } else {
                            format!("Sent {}{}.", s(&inv, "sentAt"), inv["sentTo"].as_str().map(|x| format!(" to {x}")).unwrap_or_default()) }}" Sent invoices can't be edited."</p>
                    })}
                </aside>
            </div>
            {send_view}
            {move || add_field.get().then(|| view! {
                <Prompt title="Add a field to this invoice" body="Only this invoice gets it. Add fields for every invoice in Settings → Invoicing." placeholder="Client reference" confirm_label="Add field"
                    on_cancel=Callback::new(move |_| add_field.set(false))
                    on_confirm=Callback::new(move |n: String| {
                        add_field.set(false);
                        let clean: String = n.chars().filter(|c| c.is_alphanumeric() || *c == '_' || " .-·".contains(*c)).take(60).collect::<String>().trim().to_string();
                        if clean.is_empty() || adhoc.get_untracked().iter().any(|k| k[2..] == clean) { return; }
                        let key = format!("x:{clean}");
                        cf.update(|m| { m.insert(key.clone(), json!("")); });
                        touch();
                        set_timeout(move || focus(&format!("cf-{key}")), std::time::Duration::from_millis(50));
                    }) />
            })}
            {move || confirm_delete.get().then(|| {
                let (nav, num) = (nav3.clone(), num3.clone());
                view! {
                    <Confirm title=format!("Delete {num}?") body="The draft is deleted and its hours or milestone can be invoiced again. Sent invoices are never deleted." confirm_label="Delete draft" danger=true
                        on_cancel=Callback::new(move |_| confirm_delete.set(false))
                        on_confirm=Callback::new(move |_| {
                            confirm_delete.set(false);
                            let nav = nav.clone();
                            pending.set(true);
                            spawn_local(async move {
                                if let Some(r) = call(t, format!("/api/invoices/{}/discard", id_sv.get_value()), json!({})).await {
                                    dirty.set(false);
                                    t.success(s(&r, "ok"));
                                    nav("/finance", leptos_router::NavigateOptions { replace: true, ..Default::default() });
                                }
                                pending.try_set(false);
                            });
                        }) />
                }
            })}
        </div>
    }
}

/// Number cell that keeps the typing until blur (so "12." isn't reformatted mid-typing).
#[component]
fn NumCell(label: String, disabled: bool, value: f64, prefix: String, suffix: String, change: Callback<f64>) -> impl IntoView {
    let text = RwSignal::new(None::<String>);
    let p2 = prefix.clone();
    let fmt = move |v: f64| {
        let decimals = !(v.fract() == 0.0 && p2.is_empty());
        let body = if decimals { fm::money((v * 100.0).round() as i64, "XXX", true).trim_start_matches("XXX\u{a0}").to_string() } else { fm::money((v * 100.0).round() as i64, "XXX", false).trim_start_matches("XXX\u{a0}").to_string() };
        format!("{p2}{body}{suffix}")
    };
    let num = |s: &str| s.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect::<String>().parse::<f64>().ok();
    view! {
        <input aria-label=label inputmode="decimal" disabled=disabled
            class="w-full h-control rounded-full border border-transparent bg-transparent px-3 text-right text-xs tabular-nums hover:bg-surface-2 focus:bg-surface-2 focus:border-focus outline-none transition-colors disabled:hover:bg-transparent"
            prop:value=move || text.get().unwrap_or_else(|| fmt(value)) on:focus=move |_| text.set(Some(format!("{value}"))) on:input=move |e| text.set(Some(event_target_value(&e)))
            on:blur=move |_| { if let Some(v) = text.get_untracked().as_deref().and_then(num) { if v.is_finite() { change.run((v * 100.0).round() / 100.0); } } text.set(None); }
            on:keydown=move |e| if e.key() == "Enter" { if let Some(el) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) { let _ = el.blur(); } } />
    }
}

/// Figma VAT picker: rate name + description, a check on the selected one, "Manage VAT rates in Settings".
#[component]
fn VatPicker(rates: Vec<fm::VatRate>, value: String, disabled: bool, label: String, display: Option<String>, change: Callback<String>) -> impl IntoView {
    let open = RwSignal::new(false);
    let active = RwSignal::new(rates.iter().position(|r| r.id == value).unwrap_or(0));
    let current = rates.iter().find(|r| r.id == value).map(fm::vat_short).unwrap_or_else(|| "Choose VAT".into());
    let shown = display.unwrap_or(current);
    let rates = StoredValue::new(rates);
    let pick = move |i: usize| { if let Some(r) = rates.with_value(|r| r.get(i).cloned()) { change.run(r.id); } open.set(false); };
    let n = rates.with_value(|r| r.len());
    let on_key = move |e: leptos::ev::KeyboardEvent| {
        let k = e.key();
        if !open.get_untracked() { if k == "ArrowDown" || k == "Enter" || k == " " { e.prevent_default(); open.set(true); } return; }
        match k.as_str() {
            "Escape" => { e.prevent_default(); e.stop_propagation(); open.set(false); }
            "ArrowDown" => { e.prevent_default(); active.update(|a| *a = (*a + 1).min(n.saturating_sub(1))); }
            "ArrowUp" => { e.prevent_default(); active.update(|a| *a = a.saturating_sub(1)); }
            "Enter" | " " => { e.prevent_default(); pick(active.get_untracked()); }
            "Tab" => open.set(false),
            _ => {}
        }
    };
    let list_id = format!("vat-{}", label.to_lowercase().replace(' ', "-"));
    let l2 = list_id.clone();
    // The line table scrolls sideways, which clips anything positioned inside it, so the list is placed on the
    // page (fixed) next to the button: below it when there is room, above it otherwise.
    let btn = NodeRef::<leptos::html::Button>::new();
    let place = RwSignal::new(String::new());
    Effect::new(move |_| {
        if !open.get() { return; }
        let Some(b) = btn.get_untracked() else { return };
        let r = b.get_bounding_client_rect();
        let vh = leptos::prelude::window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0);
        let vw = leptos::prelude::window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1200.0);
        let right = (vw - r.right()).max(8.0);
        place.set(if vh - r.bottom() >= 340.0 || r.top() < 340.0 {
            format!("top:{}px;right:{right}px", r.bottom() + 4.0)
        } else {
            format!("bottom:{}px;right:{right}px", vh - r.top() + 4.0)
        });
    });
    let v2 = value.clone();
    view! {
        <div class="relative">
            <button type="button" node_ref=btn role="combobox" aria-label=label.clone() aria-expanded=move || open.get().to_string() aria-haspopup="listbox" aria-controls=list_id.clone() disabled=disabled
                aria-activedescendant=move || open.get().then(|| format!("{l2}-{}", active.get())) on:click=move |_| open.update(|o| *o = !*o) on:keydown=on_key
                class=move || format!("w-full h-control rounded-full border bg-surface-2 px-4 flex items-center gap-2 text-xs text-left disabled:opacity-60 {}", if open.get() { "border-focus border-2" } else { "border-line hover:border-line-strong" })>
                <span class="flex-1 truncate">{shown}</span><Svg html=lucide(ui::lucide::CHEVRON_DOWN, "size-4 text-muted") />
            </button>
            {move || open.get().then(|| {
                let v = v2.clone();
                let lid = list_id.clone();
                view! {
                    <div class="fixed inset-0 z-[60]" on:mousedown=move |_| open.set(false)></div>
                    <div class="fixed z-[61] w-[260px] max-h-[320px] overflow-y-auto rounded-xl bg-surface-2 shadow-elev-2 p-2" style=move || place.get()>
                        <ul id=lid.clone() role="listbox" aria-label=label.clone() class="flex flex-col">
                            {rates.get_value().into_iter().enumerate().map(|(i, r)| {
                                let sel = r.id == v;
                                let name = match r.pct { None => "Exempt".to_string(), Some(p) => format!("{} {}", fm::fmt_pct(p), r.name.split(" (").next().unwrap_or(&r.name)) };
                                view! {
                                    <li id=format!("{lid}-{i}") role="option" aria-selected=sel.to_string() on:mousedown=|e| e.prevent_default() on:click=move |_| pick(i) on:mouseenter=move |_| active.set(i)
                                        class=move || if active.get() == i || sel { "flex items-center gap-2 rounded-lg px-3 py-2 min-h-11 cursor-pointer bg-hover" } else { "flex items-center gap-2 rounded-lg px-3 py-2 min-h-11 cursor-pointer" }>
                                        <span class="flex-1 min-w-0"><span class="block text-xs leading-[1.5]">{name}</span><span class="block text-xs leading-[1.5] text-muted">{r.desc.clone()}</span></span>
                                        {sel.then(|| view! { <span class="size-4 rounded-full bg-brand grid place-items-center" aria-hidden="true"><Svg html=ui::lucide_w(ui::lucide::CHECK, "size-3 text-white", 3.0) /></span> })}
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                        <A href="/settings/invoicing" attr:class="flex items-center min-h-11 px-3 text-xs text-brand-text hover:underline">"Manage VAT rates in Settings"</A>
                    </div>
                }
            })}
        </div>
    }
}

/// Figma "Invoice — Send via Wise" (2087:6743). With email set up (GET /api/mail/status) the trading name emails the
/// PDF (POST /api/invoices/{id}/email); otherwise "I'll send it myself": download the PDF, send it, then mark it sent.
/// Cancelling changes nothing.
#[component]
fn SendDialog(inv: Value, client: Value, payment: Value, number: String, cur: String, total: Signal<String>, wise_links: bool, #[prop(optional)] myself: bool, pending: RwSignal<bool>,
    close: Callback<()>, download: Callback<()>, mark: Callback<String>, email: Callback<(String, bool, bool)>) -> impl IntoView {
    let start_to = match client["billingEmail"].as_str() {
        Some(e) => format!("{} <{e}>", client["billingContact"].as_str().unwrap_or(&s(&client, "name"))),
        None => s(&inv, "billingContact"),
    };
    let to = RwSignal::new(start_to);
    let n3 = number.clone();
    let confirm = RwSignal::new(false);
    let sendable = move || to.with(|x| x.trim().chars().count() >= 3);
    let n2 = number.clone();
    // None until the server answers; then whether email can go out.
    let ready = RwSignal::new(None::<bool>);
    let by_email = RwSignal::new(false);
    let attach = RwSignal::new(true);
    let reminders = RwSignal::new(true);
    spawn_local(async move {
        let ok = api::get::<Value>("/api/mail/status").await.map(|v| v["ready"].as_bool() == Some(true)).unwrap_or(false);
        ready.try_set(Some(ok));
        by_email.try_set(ok && !myself);
    });
    let mail_ok = move || ready.get() == Some(true);
    let has_address = move || to.with(|x| x.contains('@'));
    let off = |label: &'static str, note: &'static str| view! {
        <div class="flex items-center gap-3 min-h-11 py-1.5 text-xs"><span class="flex-1 leading-[1.5]">{label}<span class="block text-muted">{note}</span></span>{toggle(false, label.to_string(), true, |_| {})}</div>
    };
    let sw = move |label: &'static str, on: RwSignal<bool>| view! {
        <div class="flex items-center gap-3 min-h-11 py-1.5 text-xs"><span class="flex-1 leading-[1.5]">{label}</span>{move || toggle(on.get(), label.to_string(), false, move |v| on.set(v))}</div>
    };
    let pick = move |email_on: bool| move |_| by_email.set(email_on);
    let card = |on: bool| if on { "rounded-xl border p-4 flex gap-3 border-selected bg-brand-subtle cursor-pointer" } else { "rounded-xl border p-4 flex gap-3 border-line bg-surface-2 cursor-pointer" };
    view! {
        <Modal title=Signal::derive(move || format!("Send {n2} · {}", total.get())) size="560" close=close>
            <div class="flex flex-col gap-4">
                <div><label class="label" for="send-to">"To"</label>
                    <input id="send-to" class="input" maxlength="160" prop:value=to on:input=move |e| to.set(event_target_value(&e)) />
                    {move || (by_email.get() && !has_address()).then(|| view! { <p class="text-xs leading-[1.5] text-muted mt-1">"Add an email address, like Elena Ruiz <finance@client.com>."</p> })}</div>
                <fieldset class="flex flex-col gap-2">
                    <legend class="eyebrow mb-2">"How to send"</legend>
                    <label class=move || if mail_ok() { card(by_email.get()) } else { "rounded-xl border p-4 flex gap-3 border-line bg-surface-2 opacity-60 cursor-not-allowed" }>
                        <input type="radio" name="how" class="mt-1 size-4 accent-[#1268dc]" disabled=move || !mail_ok() prop:checked=move || by_email.get() on:change=pick(true) />
                        <span class="flex-1">
                            <span class="flex flex-wrap items-center gap-2 text-sm leading-[1.5] font-semibold">{if wise_links { "Email with a Wise payment link" } else { "Email the invoice" }}<span class="tag-progress font-medium">"Recommended"</span></span>
                            <span class="block text-xs leading-[1.5] text-muted">{format!("Your trading name emails the PDF{}. Paid into your {cur} account.", if wise_links { " with a secure link to pay by bank transfer, card or Wise" } else { " with your bank details" })}</span>
                            {move || (ready.get() == Some(false)).then(|| view! { <span class="block text-xs leading-[1.5] text-warning mt-1">"Email isn’t set up yet (Settings → Integrations & API keys). Send it yourself for now."</span> })}
                        </span>
                    </label>
                    <label class=move || card(!by_email.get())>
                        <input type="radio" name="how" class="mt-1 size-4 accent-[#1268dc]" prop:checked=move || !by_email.get() on:change=pick(false) />
                        <span class="flex-1">
                            <span class="flex flex-wrap items-center gap-2 text-sm leading-[1.5] font-semibold">"I’ll send it myself"</span>
                            <span class="block text-xs leading-[1.5] text-muted">{format!("Download the PDF and mark the invoice as sent. Bank details{} on the PDF.", if wise_links { " and the Wise link are" } else { " are" })}</span>
                        </span>
                    </label>
                </fieldset>
                <div class="rounded-xl bg-surface-2 p-3 flex items-center gap-3">
                    <span class="size-10 rounded-lg bg-hover grid place-items-center text-sm font-semibold" aria-hidden="true">"W"</span>
                    <div class="flex-1 min-w-0"><p class="text-sm font-semibold leading-[1.5]">{format!("Receive into {} · {cur}", s(&payment, "accountName"))}</p>
                        <p class="text-xs leading-[1.5] text-muted">{format!("{} · reference {number}", s(&payment, "bank"))}</p></div>
                </div>
                <div class="flex flex-col">
                    {move || by_email.get().then(|| sw("Attach PDF with VAT breakdown", attach))}
                    {off("Mark as paid when the payment arrives", "Connect Wise first (Settings → Wise payments). Until then, record the payment when it arrives.")}
                    {move || if by_email.get() { sw("Send reminders 3 days before and after the due date", reminders).into_any() }
                        else if mail_ok() { off("Send reminders 3 days before and after the due date", "Reminders go by email — choose “Email the invoice”.").into_any() }
                        else { off("Send reminders 3 days before and after the due date", "Set up email first (Settings → Integrations & API keys).").into_any() }}
                </div>
                <div class="flex flex-wrap items-center justify-end gap-3">
                    <button type="button" class="btn-ghost btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    {move || if by_email.get() {
                        view! {
                            <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() || !has_address()
                                on:click=move |_| email.run((to.get_untracked().trim().to_string(), attach.get_untracked(), reminders.get_untracked()))>
                                {move || if pending.get() { "Sending…" } else { "Send invoice" }}</button>
                        }.into_any()
                    } else {
                        view! {
                            <button type="button" class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| download.run(())>"Download PDF"</button>
                            <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() || !sendable() on:click=move |_| confirm.set(true)>"Mark as sent"</button>
                        }.into_any()
                    }}
                </div>
            </div>
        </Modal>
        {move || confirm.get().then(|| {
            let who = to.get_untracked().trim().to_string();
            let w2 = who.clone();
            view! {
                <Confirm title=format!("Mark {n3} as sent?") body=format!("{} to {who}. The invoice can’t be edited after this — make sure the PDF you sent matches.", total.get_untracked()) confirm_label="Mark as sent"
                    on_cancel=Callback::new(move |_| confirm.set(false)) on_confirm=Callback::new(move |_| { confirm.set(false); mark.run(w2.clone()); }) />
            }
        })}
    }
}
