//! Shared pieces of Finance → Payroll, Bills and Expenses and the /expenses and /my-invoices pages: the data loader,
//! the tiles (BillsTab Tile), the status filter (kit SegLinks), the list + panel layout, the "Record payment" dialog
//! (StaffPayActions / BillActions RecordDialog) and the empty state (kit EmptyState).
use super::{arr, b, s};
use crate::finance_math as fm;
use crate::{api, projects::Modal, ui::{self, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use serde_json::{json, Value};

pub(crate) fn enc(v: &str) -> String { js_sys::encode_uri_component(v).as_string().unwrap_or_default() }

/// lucide "receipt" and "file-text".
pub(crate) const RECEIPT: &str = r#"<path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z"/><path d="M16 8h-6a2 2 0 1 0 0 4h4a2 2 0 1 1 0 4H8"/><path d="M12 17.5v-11"/>"#;
pub(crate) const PHONE_BTN: &str = "max-md:w-full max-md:self-stretch max-md:min-h-12 max-md:text-[15px] max-md:font-semibold";

pub(crate) struct Loaded { pub data: RwSignal<Option<Value>>, pub err: RwSignal<Option<String>>, pub reload: Callback<()> }

/// GET `url()` whenever it changes (or on reload); a late answer for an older URL is dropped.
pub(crate) fn loader(url: impl Fn() -> String + Send + Sync + 'static) -> Loaded {
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    let url = Memo::new(move |_| url());
    Effect::new(move |_| {
        let u = url.get();
        tick.track();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        {
            api::load::<Value>(&u, move |r| {
            if seq.try_get_value() != Some(me) { return; }
            match r {
                Ok(v) => { err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { err.try_set(Some(e.error)); },
            }
        }); };
    });
    Loaded { data, err, reload: Callback::new(move |_| tick.update(|t| *t += 1)) }
}

/// Run an action: toast its "ok" (or its error) and reload.
pub(crate) fn run(t: ui::Toasts, path: String, body: Value, busy: RwSignal<bool>, then: Callback<Value>) {
    if busy.get_untracked() { return; }
    busy.set(true);
    spawn_local(async move {
        match api::post::<Value, _>(&path, &body).await {
            Ok(v) => { if let Some(m) = v["ok"].as_str() { t.success(m.to_string()); } then.run(v); }
            Err(e) => if !e.signed_out() { t.error(e.error) },
        }
        busy.try_set(false);
    });
}

pub(crate) fn tiles(v: &Value) -> impl IntoView {
    view! {
        <div class="grid gap-4 grid-cols-2 xl:grid-cols-4">
            {arr(v, "tiles").into_iter().map(|t| view! {
                <article class="card px-6 py-6 max-md:px-4 max-md:py-4 flex flex-col gap-2 min-w-0">
                    <h3 class="text-xs leading-[1.5] text-muted">{s(&t, "label")}</h3>
                    <p class="text-[28px] max-md:text-xl leading-[1.2] font-bold tracking-[-0.5px] tabular-nums break-words">{s(&t, "value")}</p>
                    <p class="text-xs leading-[1.5] text-faint">{s(&t, "caption")}</p>
                </article>
            }).collect_view()}
        </div>
    }
}

pub(crate) fn seg_links(label: &'static str, v: &Value) -> impl IntoView {
    view! {
        <nav aria-label=label class="seg">
            {arr(v, "filters").into_iter().map(|f| {
                let on = b(&f, "active");
                let n = f["count"].as_i64().unwrap_or(0);
                view! {
                    <A href=s(&f, "href") attr:aria-current=on.then_some("page") attr:class=if on { "seg-item seg-on" } else { "seg-item" }>
                        {s(&f, "label")}{(n > 0).then(|| view! { <span class="seg-count" aria-label=format!("{n} pending")>{n}</span> })}
                    </A>
                }
            }).collect_view()}
        </nav>
    }
}

/// The list card on the left: each row links to its panel. `own` = the person's own list (title wraps, no truncation).
pub(crate) fn list(aria: &'static str, rows: Vec<Value>, own: bool, empty: bool) -> impl IntoView {
    view! {
        <div class="card flex-1 min-w-0 w-full">
            <ul aria-label=aria>
                {rows.into_iter().map(|r| {
                    let active = b(&r, "active");
                    let (top, sub) = if own { (s(&r, "title"), s(&r, "sub")) } else { (s(&r, "name"), s(&r, "sub")) };
                    let top = if top.is_empty() { s(&r, "number") } else { top };
                    view! {
                        <li class=if active { "border-t border-line first:border-t-0 bg-brand-subtle" } else { "border-t border-line first:border-t-0 hover:bg-surface-2/60" }>
                            <A href=s(&r, "href") scroll=false attr:aria-current=active.then_some("true") attr:class="px-5 max-md:px-4 py-4 flex flex-wrap items-center gap-x-3 gap-y-1 min-h-11">
                                <span class="flex-1 min-w-[140px]">
                                    <span class=if own { "block text-sm font-semibold break-words" } else { "block text-sm leading-[1.5] font-semibold truncate" }>{top}</span>
                                    <span class=if own { "block text-xs text-faint" } else { "block text-xs leading-[1.5] text-faint truncate" }>{sub}</span>
                                </span>
                                <span class="text-sm font-medium tabular-nums">{s(&r, "amount")}</span>
                                <span class=s(&r, "tagClass")>{s(&r, "tag")}</span>
                            </A>
                        </li>
                    }
                }).collect_view()}
                {empty.then(|| view! { <li class="px-5 py-8 text-center text-sm text-muted">"Nothing here."</li> })}
            </ul>
        </div>
    }
}

pub(crate) fn empty_state(icon: &'static str, title: &'static str, body: &'static str, primary: Option<(&'static str, &'static str)>) -> impl IntoView {
    view! {
        <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
            <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=ui::lucide(icon, "size-6 text-brand-text") /></span>
                <h3 class="text-base leading-[1.4] font-semibold text-fg">{title}</h3>
                <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{body}</p>
                {primary.map(|(href, label)| view! { <div class="flex flex-wrap justify-center gap-2"><a href=href class="btn-primary btn-sm">{label}</a></div> })}
            </div>
        </section>
    }
}

/// Payments on a bill or claim (Payments eyebrow + one line each).
pub(crate) fn payments(p: &Value) -> impl IntoView {
    let xs = arr(p, "payments");
    let xs = if xs.is_empty() { arr(p, "payouts") } else { xs };
    (!xs.is_empty()).then(|| view! {
        <div class="flex flex-col gap-2">
            <h3 class="eyebrow">"Payments"</h3>
            <ul class="flex flex-col gap-2">
                {xs.into_iter().map(|x| view! {
                    <li class="text-xs leading-[1.5] flex flex-wrap gap-x-2">
                        <span class="font-medium tabular-nums">{s(&x, "amount")}</span>
                        <span class="text-muted">{s(&x, "text")}</span>
                        <span class=s(&x, "statusClass")>{s(&x, "status")}</span>
                        {x["error"].as_str().map(|e| view! { <span class="basis-full text-faint">{e.to_string()}</span> })}
                    </li>
                }).collect_view()}
            </ul>
        </div>
    })
}

/// "Sent by … · 13 Dec 2026" lines under a panel.
pub(crate) fn history(p: &Value, key: &str) -> impl IntoView {
    let h = arr(p, key);
    (!h.is_empty()).then(|| view! {
        <dl class="flex flex-col gap-1 text-xs text-muted">
            {h.into_iter().map(|x| view! { <div class="flex justify-between gap-2"><dt>{x[0].as_str().unwrap_or_default().to_string()}</dt><dd>{x[1].as_str().unwrap_or_default().to_string()}</dd></div> }).collect_view()}
        </dl>
    })
}

/// "Record payment" (money paid outside Omnexiar). With `approve` the bill or claim is approved first
/// ("Approve and record payment"); "Already approved" is fine: someone else just did.
#[component]
pub(crate) fn RecordDialog(
    #[prop(into)] title: String,
    #[prop(into)] description: String,
    id_prefix: &'static str,
    p: Value,
    path: String,
    approve: Option<String>,
    close: Callback<()>,
    done: Callback<()>,
) -> impl IntoView {
    let t = ui::toasts();
    let today = s(&p, "today");
    let cur = s(&p, "currency");
    let amount = RwSignal::new(s(&p, "dueAmount"));
    // Still due, to warn about part and over-payments as you type (same hint as invoices).
    let due_cents = fm::money_cents(&s(&p, "dueAmount")).unwrap_or(0);
    let cur2 = cur.clone();
    let over = move || amount.with(|a| fm::money_cents(a)).is_some_and(|c| due_cents > 0 && c > due_cents);
    let date = RwSignal::new(today.clone());
    let reference = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let first = approve.is_some();
    let (a_id, d_id, r_id) = (format!("{id_prefix}-amount"), format!("{id_prefix}-date"), format!("{id_prefix}-ref"));
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if pending.get_untracked() { return; }
        let Some(cents) = amount.with_untracked(|a| fm::money_cents(a)).filter(|c| *c > 0) else { error.set(Some("Enter the amount paid".into())); return };
        let body = json!({ "amountCents": cents, "paidOn": date.get_untracked(), "reference": reference.get_untracked() });
        let (path, approve) = (path.clone(), approve.clone());
        pending.set(true);
        spawn_local(async move {
            if let Some(a) = approve {
                if let Err(e) = api::post::<Value, _>(&a, &json!({})).await {
                    if e.signed_out() { return; }
                    if e.error != "Already approved" { error.try_set(Some(e.error)); pending.try_set(false); return; }
                }
            }
            match api::post::<Value, _>(&path, &body).await {
                Ok(v) => { t.success(s(&v, "ok")); close.run(()); done.run(()); }
                Err(e) => if !e.signed_out() { error.try_set(Some(e.error)); },
            }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title=title size="480" close=close description=description>
            <form on:submit=submit class="flex flex-col gap-4" novalidate>
                <div class="grid gap-3 sm:grid-cols-2">
                    <div class="flex flex-col gap-1.5">
                        <label class="label" for=a_id.clone()>{format!("Amount ({cur})")}</label>
                        <input id=a_id class="input" inputmode="decimal" prop:value=amount on:input=move |e| amount.set(event_target_value(&e)) />
                        {move || amount.with(|a| fm::money_problem(a)).map(|m| view! { <p class="text-xs text-delayed">{m}</p> }.into_any()).or_else(|| {
                            let c = amount.with(|a| fm::money_cents(a))?;
                            if due_cents <= 0 || c <= 0 { return None; }
                            if c > due_cents { Some(view! { <p class="text-xs text-delayed">{format!("That’s more than the {} still due", fm::money(due_cents, &cur2, true))}</p> }.into_any()) }
                            else if c < due_cents { Some(view! { <p class="text-xs text-muted">{format!("Part payment · {} still due after this", fm::money(due_cents - c, &cur2, true))}</p> }.into_any()) }
                            else { None }
                        })}
                    </div>
                    <div class="flex flex-col gap-1.5">
                        <label class="label" for=d_id.clone()>"Paid on"</label>
                        <input id=d_id class="input" type="date" max=today prop:value=date on:input=move |e| date.set(event_target_value(&e)) />
                    </div>
                </div>
                <div class="flex flex-col gap-1.5">
                    <label class="label" for=r_id.clone()>"Reference (optional)"</label>
                    <input id=r_id class="input" maxlength="120" placeholder="Bank reference" prop:value=reference on:input=move |e| reference.set(event_target_value(&e)) />
                </div>
                {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class=format!("btn-secondary {PHONE_BTN}") on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get() || over()>
                        {move || if pending.get() { "Saving…" } else if first { "Approve and record" } else { "Record payment" }}
                    </button>
                </div>
            </form>
        </Modal>
    }
}

/// Approve / Approve and record payment / Record payment / Send back, for a bill (`kind` "bills") or a claim ("expenses").
#[component]
pub(crate) fn PayerActions(p: Value, kind: &'static str, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let id = s(&p, "id");
    let status = s(&p, "status");
    let waiting = status == "SUBMITTED";
    let approved = status == "APPROVED";
    let pending_wise = b(&p, "pendingWise");
    let busy = RwSignal::new(false);
    let dialog = RwSignal::new(false);
    let asking = RwSignal::new(false);
    let approving = RwSignal::new(false);
    let base = format!("/api/{kind}/{id}");
    let (name, prompt_title, prefix) = if kind == "bills" {
        (s(&p, "number"), format!("Send {} back", s(&p, "number")), "bp")
    } else {
        (format!("“{}”", s(&p, "title")), "Send this claim back".to_string(), "sp")
    };
    let desc = format!("{} still due. Use this when you paid outside Omnexiar ({}).", s(&p, "dueText"), if kind == "bills" { "bank transfer, card…" } else { "bank transfer, payroll provider…" });
    let title = format!("{} · {name}", if waiting { "Approve and record payment" } else { "Record payment" });
    let done = Callback::new(move |_: Value| reload.run(()));
    let b1 = base.clone();
    let b2 = base.clone();
    let b3 = base.clone();
    let b4 = base.clone();
    let p2 = p.clone();
    // === wise === Pay with Wise (BillActions / StaffPayActions ExpenseActions).
    let w = p["wise"].clone();
    let can_wise = b(&w, "canWise");
    let wise_pending = w["pending"].clone();
    let has_pending = !wise_pending.is_null();
    let pending_wise = pending_wise || has_pending;
    let wise_open = RwSignal::new(false);
    let wise_title = format!("{} {name} with Wise", if waiting { "Approve and pay" } else { "Pay" });
    let refresh = format!("/api/{}/{}/refresh", if kind == "bills" { "bill-payments" } else { "payouts" }, s(&wise_pending, "id"));
    let (b5, b6) = (base.clone(), base.clone());
    let due_text = s(&p, "dueText");
    let name_c = name.clone();
    let approve_body = format!("{} · {}. They're told it's approved and will be paid.", if kind == "bills" { s(&p, "total") } else { s(&p, "amount") }, s(&p, "sub"));
    view! {
        <div class="flex flex-wrap gap-2 max-md:flex-col">
            // Approving tells the person it will be paid, so it asks first, with the amount and who it's for.
            {move || approving.get().then(|| { let b1 = b1.clone(); view! {
                <ui::Confirm title=format!("Approve {name_c}?") body=approve_body.clone() confirm_label="Approve"
                    on_confirm=Callback::new(move |_| { approving.set(false); run(t, format!("{b1}/approve"), json!({}), busy, done); })
                    on_cancel=Callback::new(move |_| approving.set(false)) />
            } })}
            {waiting.then(|| view! {
                <button type="button" class=format!("btn-primary btn-sm {PHONE_BTN}") disabled=move || busy.get()
                    on:click=move |_| approving.set(true)>"Approve"</button>
                <button type="button" class=format!("btn-secondary btn-sm {PHONE_BTN}") disabled=move || busy.get()
                    on:click=move |_| if can_wise { wise_open.set(true) } else { dialog.set(true) }>{if can_wise { "Approve and pay with Wise" } else { "Approve and record payment" }}</button>
            })}
            {(approved && !has_pending && can_wise).then(|| view! {
                <button type="button" class=format!("btn-primary btn-sm {PHONE_BTN}") disabled=move || busy.get() on:click=move |_| wise_open.set(true)>"Pay with Wise"</button>
            })}
            {approved.then(|| view! {
                <button type="button" class=format!("{} btn-sm {PHONE_BTN}", if can_wise && !has_pending { "btn-secondary" } else { "btn-primary" }) disabled=move || busy.get() on:click=move |_| dialog.set(true)>"Record payment"</button>
            })}
            {has_pending.then(|| crate::wise_ui::pending_buttons(&wise_pending, "Approve this transfer in Wise", refresh.clone(), busy, done))}
            {(waiting || (approved && !pending_wise)).then(|| view! {
                <button type="button" class=format!("btn-ghost btn-sm {PHONE_BTN}") disabled=move || busy.get() on:click=move |_| asking.set(true)>"Send back"</button>
            })}
            {p["wiseNote"].as_str().map(|n| view! { <p class="basis-full text-xs leading-[1.5] text-muted">{n.to_string()}</p> })}
            {(waiting || approved).then(|| w["wiseHint"].as_str().map(|n| view! { <p class="basis-full text-xs leading-[1.5] text-muted">{n.to_string()}</p> })).flatten()}
            {(waiting && can_wise).then(|| view! {
                <button type="button" class="basis-full self-start text-xs text-muted hover:text-fg hover:underline min-h-9" disabled=move || busy.get() on:click=move |_| dialog.set(true)>"Paid another way? Approve and record payment"</button>
            })}
            {move || wise_open.get().then(|| view! {
                <crate::wise_ui::WiseDialog title=wise_title.clone() due_text=due_text.clone() path=format!("{b5}/wise") approve=waiting.then(|| format!("{b6}/approve"))
                    close=Callback::new(move |_| wise_open.set(false)) done=reload />
            })}
            {move || dialog.get().then(|| view! {
                <RecordDialog title=title.clone() description=desc.clone() id_prefix=prefix p=p2.clone() path=format!("{b2}/payments")
                    approve=waiting.then(|| format!("{b3}/approve")) close=Callback::new(move |_| dialog.set(false)) done=reload />
            })}
            {move || asking.get().then(|| {
                let b4 = b4.clone();
                view! {
                    <ui::Prompt title=prompt_title.clone() body="Say what needs fixing. They can correct it and send it again." placeholder="What needs fixing" confirm_label="Send back"
                        on_confirm=Callback::new(move |why: String| { asking.set(false); run(t, format!("{b4}/reject"), json!({ "reason": why }), busy, done); })
                        on_cancel=Callback::new(move |_| asking.set(false)) />
                }
            })}
        </div>
    }
}
