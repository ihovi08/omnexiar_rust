//! Wise in the web app (components/subcontractors/BillActions.tsx WiseDialog, finance/StaffPayActions.tsx,
//! subcontractors/BankDetails.tsx, finance/WiseCheckList.tsx, WiseMatchingCard.tsx, TransferHookRow.tsx and the live
//! parts of WiseSettingsClient.tsx): "Pay with Wise" (asks for your password; a transfer Wise wants approved by hand
//! waits with "Approve in Wise" and "Check status"), "Pay everyone with Wise", the bank details dialog (the fields
//! come from Wise for the chosen currency), "Wise payments to check" and Settings → Wise payments' live status.
use crate::finance::{arr, b, s};
use crate::finance::staff::{run, PHONE_BTN};
use crate::settings::{Sec, LIST_ROW};
use crate::{api, finance_math as fm, projects::Modal, ui};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};

fn open_tab(url: &str) {
    if let Some(w) = web_sys::window() { let _ = w.open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer"); }
}

/// date-fns formatDistanceToNowStrict + " ago".
pub(crate) fn ago_strict(iso: &str) -> String {
    let secs = ((js_sys::Date::now() - ui::ms(&ui::utc(iso))) / 1000.0).max(0.0);
    let (n, unit) = if secs < 60.0 { (secs.round(), "second") } else if secs < 3600.0 { ((secs / 60.0).round(), "minute") }
        else if secs < 86400.0 { ((secs / 3600.0).round(), "hour") } else if secs < 86400.0 * 30.0 { ((secs / 86400.0).round(), "day") }
        else if secs < 86400.0 * 365.0 { ((secs / (86400.0 * 30.0)).round(), "month") } else { ((secs / (86400.0 * 365.0)).round(), "year") };
    format!("{n} {unit}{} ago", if n == 1.0 { "" } else { "s" })
}

fn password_field(password: RwSignal<String>, id: &'static str) -> impl IntoView {
    let help = format!("{id}-help");
    view! {
        <div class="flex flex-col gap-1.5">
            <label for=id class="label">"Your password"</label>
            <input id=id class="input max-md:h-12" type="password" autocomplete="current-password" prop:value=password
                on:input=move |e| password.set(event_target_value(&e)) aria-describedby=help.clone() autofocus=true />
            <p id=help class="text-xs leading-[1.5] text-muted">"Confirms it’s you before money leaves the account."</p>
        </div>
    }
}

/// WiseDialog: password, then POST `path` { password }. With `approve` the bill or claim is approved first
/// ("Approve and pay"); "Already approved" is fine. A transfer waiting for approval opens Wise in a new tab.
#[component]
pub(crate) fn WiseDialog(#[prop(into)] title: String, #[prop(into)] due_text: String, path: String, approve: Option<String>, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if pending.get_untracked() { return; }
        let (path, approve) = (path.clone(), approve.clone());
        let body = json!({ "password": password.get_untracked() });
        pending.set(true);
        spawn_local(async move {
            if let Some(a) = approve {
                if let Err(e) = api::post::<Value, _>(&a, &json!({})).await {
                    if e.signed_out() { return; }
                    if e.error != "Already approved" { error.try_set(Some(e.error)); pending.try_set(false); return; }
                }
            }
            match api::post::<Value, _>(&path, &body).await {
                Ok(v) => {
                    let url = v["approveUrl"].as_str().map(String::from);
                    if url.is_some() { t.info(s(&v, "ok")) } else { t.success(s(&v, "ok")) }
                    close.run(());
                    if let Some(u) = url { open_tab(&u); }
                    done.run(());
                }
                Err(e) => if !e.signed_out() { error.try_set(Some(e.error)); },
            }
            pending.try_set(false);
        });
    };
    let desc = format!("Sends {due_text} from your Wise balance to their bank account. Wise may ask you to approve the transfer in Wise.");
    view! {
        <Modal title=title size="480" close=close description=desc>
            <form on:submit=submit class="flex flex-col gap-4">
                {password_field(password, "wise-pw")}
                {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class=format!("btn-secondary {PHONE_BTN}") on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get() || password.with(|p| p.is_empty())>
                        {move || if pending.get() { "Paying…".to_string() } else { format!("Pay {due_text}") }}
                    </button>
                </div>
            </form>
        </Modal>
    }
}

/// A Wise payment still on its way: "Approve … in Wise" (when there's a transfer) and "Check status".
pub(crate) fn pending_buttons(pending: &Value, approve_label: &'static str, refresh_path: String, busy: RwSignal<bool>, done: Callback<Value>) -> AnyView {
    let t = ui::toasts();
    let url = pending["url"].as_str().map(String::from);
    view! {
        {url.map(|u| view! { <a href=u target="_blank" rel="noopener noreferrer" class=format!("btn-primary btn-sm {PHONE_BTN}")>{approve_label}</a> })}
        <button type="button" class=format!("btn-secondary btn-sm {PHONE_BTN}") disabled=move || busy.get()
            on:click=move |_| run(t, refresh_path.clone(), json!({}), busy, done)>"Check status"</button>
    }.into_any()
}

/// "Pay everyone with Wise": one password, one transfer per person, a result per person. Safe to press again.
#[component]
pub(crate) fn PayEveryoneButton(period: String, label: String, count: i64, total_text: String, done: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let results = RwSignal::new(None::<Vec<Value>>);
    let pending = RwSignal::new(false);
    let close = Callback::new(move |_| { open.set(false); password.set(String::new()); error.set(None); results.set(None); done.run(()); });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if pending.get_untracked() { return; }
        let body = json!({ "period": period.clone(), "password": password.get_untracked() });
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>("/api/payroll/wise", &body).await {
                Ok(v) => { error.try_set(None); results.try_set(Some(arr(&v, "results"))); }
                Err(e) => if !e.signed_out() { error.try_set(Some(e.error)); },
            }
            pending.try_set(false);
        });
    };
    let who = if count == 1 { "person" } else { "people" };
    let desc_before = format!("Sends {total_text} to {count} {who} with bank details, one Wise transfer each. People without bank details are skipped: record their payment instead.");
    let title = format!("Pay everyone · {label}");
    view! {
        <button type="button" class=format!("btn-primary btn-sm {PHONE_BTN}") disabled=count == 0 on:click=move |_| open.set(true)>"Pay everyone with Wise"</button>
        {move || open.get().then(|| {
            let desc = if results.with(|r| r.is_some()) { "Each person’s result. Transfers waiting for approval are in Wise; press again any time: paid and waiting people are skipped.".to_string() } else { desc_before.clone() };
            let total_text = total_text.clone();
            let submit = submit.clone();
            view! {
                <Modal title=title.clone() size="480" close=close description=desc>
                    {move || match results.get() {
                        Some(rs) => view! {
                            <div class="flex flex-col gap-4">
                                <ul class="flex flex-col gap-2" aria-label="Results">
                                    {rs.into_iter().map(|x| {
                                        let st = s(&x, "state");
                                        let (tone, word) = match st.as_str() { "paid" => ("text-delivered", "Paid"), "approve" => ("text-warning", "Approve in Wise"), "failed" => ("text-delayed", "Failed"), _ => ("text-muted", "Skipped") };
                                        view! {
                                            <li class="flex flex-wrap items-center gap-x-2 text-sm leading-[1.5]">
                                                <span class="flex-1 min-w-0 font-medium break-words">{s(&x, "name")}</span>
                                                <span class=format!("text-xs {tone}")>{format!("{word} · {}", s(&x, "message"))}</span>
                                                {x["url"].as_str().map(|u| view! { <a href=u.to_string() target="_blank" rel="noopener noreferrer" class="basis-full text-xs font-semibold text-brand-text hover:underline">"Open the transfer in Wise"</a> })}
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                                <div class="flex flex-wrap justify-end gap-2 pt-1"><button type="button" class=format!("btn-primary {PHONE_BTN}") on:click=move |_| close.run(())>"Done"</button></div>
                            </div>
                        }.into_any(),
                        None => {
                            let total_text = total_text.clone();
                            view! {
                                <form on:submit=submit.clone() class="flex flex-col gap-4">
                                    {password_field(password, "pe-pw")}
                                    {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                                    <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                                        <button type="button" class=format!("btn-secondary {PHONE_BTN}") on:click=move |_| close.run(())>"Cancel"</button>
                                        <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get() || password.with(|p| p.is_empty())>
                                            {move || if pending.get() { "Paying…".to_string() } else { format!("Pay {total_text}") }}
                                        </button>
                                    </div>
                                </form>
                            }.into_any()
                        }
                    }}
                </Modal>
            }
        })}
    }
}

// ───────────── Bank details ─────────────

/// BankDetailsButton: "Add bank details" / "Change bank details" (nothing when Wise isn't connected). `payee` is
/// "subcontractor" (target = the Subcontractor id or "me") or "staff" (target = the user id or "me").
#[component]
pub(crate) fn BankDetailsButton(payee: &'static str, #[prop(into)] target: String, has: bool, wise: bool, #[prop(into)] currency: String,
    #[prop(optional, into)] label: Option<String>, done: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    if !wise { return ().into_any(); }
    let text = label.unwrap_or_else(|| if has { "Change bank details".into() } else { "Add bank details".into() });
    view! {
        <button type="button" class="self-start inline-flex items-center min-h-11 -my-2.5 text-sm font-semibold text-brand-text hover:underline" on:click=move |_| open.set(true)>{text}</button>
        {move || open.get().then(|| view! { <BankDialog payee=payee target=target.clone() currency=currency.clone() close=Callback::new(move |_| open.set(false)) done=done /> })}
    }.into_any()
}

/// `new RegExp(re).test(v)`; an invalid pattern is left for Wise to check.
fn regex_ok(re: &str, v: &str) -> bool {
    use wasm_bindgen::{JsCast, JsValue};
    let Some(ctor) = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("RegExp")).ok().and_then(|c| c.dyn_into::<js_sys::Function>().ok()) else { return true };
    match js_sys::Reflect::construct(&ctor, &js_sys::Array::of1(&JsValue::from_str(re))) {
        Ok(r) => r.unchecked_into::<js_sys::RegExp>().test(v),
        Err(_) => true,
    }
}

fn field_problem(f: &Value, v: &str) -> Option<String> {
    let name = s(f, "name");
    if v.trim().is_empty() { return b(f, "required").then(|| format!("Enter the {name}")); }
    let len = v.encode_utf16().count() as i64;
    if f["minLength"].as_i64().is_some_and(|m| len < m) { return Some(format!("{name} is too short")); }
    if f["maxLength"].as_i64().is_some_and(|m| len > m) { return Some(format!("{name} is too long")); }
    if let Some(re) = f["regex"].as_str().filter(|r| !r.is_empty()) {
        if !regex_ok(re, v) { return Some(format!("Check the {name}")); }
    }
    None
}

#[component]
fn BankDialog(payee: &'static str, target: String, currency: String, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let cur = RwSignal::new(currency.clone());
    let currencies = RwSignal::new(vec![json!([currency.clone(), currency])]);
    let forms = RwSignal::new(None::<Vec<Value>>);
    let kind = RwSignal::new(String::new());
    let holder = RwSignal::new(String::new());
    let vals = RwSignal::new(Map::new());
    let loading = RwSignal::new(false);
    let load_error = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let tried = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let seq = StoredValue::new(0u32);
    let target = StoredValue::new(target);
    let load = move |c: String, filled: Option<Value>| {
        let n = seq.get_value() + 1;
        seq.set_value(n);
        loading.set(true);
        load_error.set(None);
        let body = json!({ "payee": payee, "target": target.get_value(), "currency": c, "filled": filled });
        spawn_local(async move {
            let r = api::post::<Value, _>("/api/wise/bank/form", &body).await;
            if seq.try_get_value() != Some(n) { return; }
            loading.try_set(false);
            match r {
                Ok(v) => {
                    let fs = arr(&v, "forms");
                    let cs = arr(&v, "currencies");
                    if !cs.is_empty() { currencies.try_set(cs); }
                    kind.try_update(|k| if !fs.iter().any(|f| s(f, "type") == *k) { *k = fs.first().map(|f| s(f, "type")).unwrap_or_default(); });
                    forms.try_set(Some(fs));
                }
                Err(e) => if !e.signed_out() { forms.try_set(None); load_error.try_set(Some(e.error)); },
            }
        });
    };
    // A new currency: a fresh form from Wise.
    Effect::new(move |_| {
        let c = cur.get();
        vals.set(Map::new());
        tried.set(false);
        forms.set(None);
        load(c, None);
    });
    let form = Memo::new(move |_| forms.with(|fs| fs.as_ref().and_then(|fs| fs.iter().find(|f| kind.with(|k| s(f, "type") == *k)).cloned())));
    let value_of = move |k: &str| vals.with(|v| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string());
    let value_now = move |k: &str| vals.with_untracked(|v| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string());
    // Some answers change what else Wise needs (e.g. the country decides the state field): ask again.
    let set = move |f: &Value, value: String| {
        let key = s(f, "key");
        vals.update(|v| { v.insert(key, json!(value.clone())); });
        if b(f, "refresh") && !value.is_empty() { load(cur.get_untracked(), Some(json!({ "type": kind.get_untracked(), "details": vals.get_untracked() }))); }
    };
    let problems = move || form.with(|f| f.as_ref().map(|f| arr(f, "fields").iter().filter_map(|x| field_problem(x, &value_of(&s(x, "key"))).map(|p| (s(x, "key"), p))).collect::<Vec<_>>()).unwrap_or_default());
    let holder_problem = move || (holder.with(|h| h.trim().chars().count()) < 2).then_some("Enter the account holder’s name");
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        tried.set(true);
        let Some(f) = form.get_untracked() else { return };
        if !problems().is_empty() || holder_problem().is_some() || pending.get_untracked() { return; }
        let mut details = Map::new();
        for x in arr(&f, "fields") {
            let k = s(&x, "key");
            let v = value_of(&k).trim().to_string();
            if !v.is_empty() { details.insert(k, json!(v)); }
        }
        let body = json!({ "payee": payee, "target": target.get_value(), "title": s(&f, "title"),
            "bank": { "currency": cur.get_untracked(), "type": kind.get_untracked(), "holder": holder.get_untracked(), "details": details } });
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>("/api/wise/bank/save", &body).await {
                Ok(v) => { t.success(s(&v, "ok")); close.run(()); done.run(()); }
                Err(e) => if !e.signed_out() { error.try_set(Some(e.error)); },
            }
            pending.try_set(false);
        });
    };
    let convert = if payee == "staff" { "Pay and expenses in another currency are converted by Wise when they’re paid." } else { "Invoices in another currency are converted by Wise when they’re paid." };
    view! {
        <Modal title="Bank details".to_string() size="520" close=close description="Any bank account Wise can pay into, in any country and currency. Sent to Wise to set up the payee; Omnexiar only keeps the last digits.".to_string()>
            <form on:submit=submit class="flex flex-col gap-4" novalidate>
                <div class="flex flex-col gap-1.5 min-w-0">
                    <label class="label" for="bk-cur">"Account currency"</label>
                    <select id="bk-cur" class="input" prop:value=move || cur.get() on:change=move |e| cur.set(event_target_value(&e))>
                        {move || currencies.get().into_iter().map(|c| {
                            let code = c[0].as_str().unwrap_or_default().to_string();
                            let name = c[1].as_str().unwrap_or_default().to_string();
                            let sel = cur.with_untracked(|x| *x == code);
                            view! { <option value=code.clone() selected=sel>{if name == code { code.clone() } else { format!("{code} · {name}") }}</option> }
                        }).collect_view()}
                    </select>
                    <p class="text-xs text-muted">{format!("The currency the bank account holds. {convert}")}</p>
                </div>
                <div class="flex flex-col gap-1.5 min-w-0">
                    <label class="label" for="bk-holder">"Account holder name"</label>
                    <input id="bk-holder" class="input" autocomplete="off" maxlength="140" prop:value=holder on:input=move |e| holder.set(event_target_value(&e)) />
                    {move || (tried.get() && holder_problem().is_some()).then(|| view! { <p class="text-xs text-delayed">{holder_problem()}</p> })}
                </div>
                {move || load_error.get().map(|m| view! { <p role="alert" class="text-sm leading-[1.5] text-delayed">{m}</p> })}
                {move || (forms.with(|f| f.is_none()) && load_error.with(|e| e.is_none())).then(|| view! {
                    <p class="text-sm text-muted" aria-live="polite">{format!("Getting the bank details Wise needs for {}…", cur.get())}</p>
                })}
                {move || forms.get().filter(|fs| fs.len() > 1).map(|fs| view! {
                    <div class="flex flex-col gap-1.5 min-w-0">
                        <span class="label">"How they’re paid"</span>
                        <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Account type">
                            {fs.into_iter().map(|f| {
                                let ty = s(&f, "type");
                                let ty2 = ty.clone();
                                let on = move || kind.with(|k| *k == ty2);
                                let on2 = on.clone();
                                view! {
                                    <button type="button" role="radio" aria-checked=move || on().to_string() on:click=move |_| kind.set(ty.clone())
                                        class=move || format!("h-9 px-3.5 rounded-full border text-sm font-medium {}", if on2() { "border-brand bg-progress-bg text-fg" } else { "border-line-strong bg-black/20 text-muted hover:text-fg" })>{s(&f, "title")}</button>
                                }
                            }).collect_view()}
                        </div>
                    </div>
                })}
                {move || form.get().map(|f| view! {
                    <div class="grid gap-x-4 gap-y-4 sm:grid-cols-2" aria-busy=move || loading.get().to_string()>
                        {arr(&f, "fields").into_iter().map(|x| {
                            let key = s(&x, "key");
                            let id = format!("bk-{}", key.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '-' }).collect::<String>());
                            let ty = s(&x, "type");
                            let lower = key.to_lowercase();
                            let wide = (ty == "text" && x["maxLength"].as_i64().unwrap_or(0) > 40) || ["address.firstline", "iban", "bic", "swift"].iter().any(|w| lower.contains(w));
                            let k1 = key.clone();
                            let k3 = key.clone();
                            let x2 = x.clone();
                            let show = move || if tried.get() { field_problem(&x2, &value_of(&k3)) } else { None };
                            let input = if ty == "select" || ty == "radio" {
                                let xs = x.clone();
                                let k2 = key.clone();
                                view! {
                                    <select id=id.clone() class="input" prop:value=move || value_of(&k1) on:change=move |e| set(&xs, event_target_value(&e))>
                                        <option value="">"Choose…"</option>
                                        {arr(&x, "options").into_iter().map(|o| {
                                            let ok = s(&o, "key");
                                            let sel = value_now(&k2) == ok;
                                            view! { <option value=ok selected=sel>{s(&o, "name")}</option> }
                                        }).collect_view()}
                                    </select>
                                }.into_any()
                            } else {
                                let xb = x.clone();
                                let k2 = key.clone();
                                view! {
                                    <input id=id.clone() class="input" type=if ty == "date" { "date" } else { "text" } autocomplete="off" spellcheck="false"
                                        maxlength=x["maxLength"].as_i64().unwrap_or(200).to_string() placeholder=x["example"].as_str().map(String::from)
                                        prop:value=move || value_of(&k1)
                                        on:input=move |e| { let v = event_target_value(&e); vals.update(|m| { m.insert(k2.clone(), json!(v)); }); }
                                        on:blur=move |e| { let v = event_target_value(&e); if b(&xb, "refresh") && !v.is_empty() { set(&xb, v); } } />
                                }.into_any()
                            };
                            view! {
                                <div class=format!("flex flex-col gap-1.5 min-w-0{}", if wide { " sm:col-span-2" } else { "" })>
                                    <label class="label" for=id.clone()>{s(&x, "name")}{(!b(&x, "required")).then(|| view! { <span class="text-faint font-normal">" (optional)"</span> })}</label>
                                    {input}
                                    {move || show().map(|p| view! { <p class="text-xs text-delayed">{p}</p> })}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                })}
                {move || error.get().map(|m| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{m}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class=format!("btn-secondary {PHONE_BTN}") on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class=format!("btn-primary {PHONE_BTN}") disabled=move || pending.get() || form.with(|f| f.is_none()) || loading.get()>
                        {move || if pending.get() { "Saving…" } else { "Save in Wise" }}
                    </button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── Wise payments to check ─────────────

/// WiseCheckList: money that arrived in Wise but wasn't matched on its own. Assign it to a sent invoice or dismiss it.
/// `compact`: the Settings → Wise payments section.
pub(crate) fn check_list(rows: Vec<Value>, compact: bool, done: Callback<()>) -> AnyView {
    if rows.is_empty() { return ().into_any(); }
    let n = rows.len();
    let desc = "Money that arrived in Wise but couldn’t be matched to an invoice on its own. Assign it to the invoice it pays, or dismiss it if it isn’t an invoice payment.";
    let items = rows.into_iter().map(|r| check_item(r, compact, done)).collect_view();
    if compact {
        return Sec::new("Wise payments to check").list().id("wise-check").meta(view! { <span class="tag-warning font-medium">{n}</span> }).desc(desc)
            .render(view! { <ul class="flex flex-col">{items}</ul> });
    }
    view! {
        <section id="wise-check" class="card p-6 flex flex-col gap-4 scroll-mt-24" aria-labelledby="wise-check-title">
            <div>
                <h2 id="wise-check-title" class="flex flex-wrap items-center gap-2 text-base leading-[1.4] font-semibold">"Wise payments to check"<span class="tag-warning font-medium">{n}</span></h2>
                <p class="text-xs leading-[1.5] text-muted">{desc}</p>
            </div>
            <ul class="flex flex-col">{items}</ul>
        </section>
    }.into_any()
}

fn check_item(r: Value, flat: bool, done: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let busy = RwSignal::new(false);
    let opts = arr(&r, "options");
    let pick = RwSignal::new(opts.first().map(|o| s(o, "id")).unwrap_or_default());
    let id = s(&r, "id");
    let cur = s(&r, "currency");
    let amount = fm::money(r["amountCents"].as_i64().unwrap_or(0), &cur, true);
    let at = ui::utc(&s(&r, "receivedAt"));
    let meta = format!("{}, {} · {} · Wise {}", ui::d_mmm(&at), ui::hh_mm(&at),
        r["reference"].as_str().map(|x| format!("Reference “{x}”")).unwrap_or_else(|| "No reference from Wise".into()), s(&r, "wiseId"));
    let select_id = format!("wise-assign-{id}");
    let reload = Callback::new(move |_: Value| done.run(()));
    let (assign_path, dismiss_path) = (format!("/api/wise/payments/{id}/assign"), format!("/api/wise/payments/{id}/dismiss"));
    view! {
        <li class=if flat { "flex flex-col gap-3 border-t border-line py-3.5 first:border-0" } else { "flex flex-col gap-3 border-t border-line py-4 first:border-0 first:pt-0" }>
            <div class="flex flex-wrap items-start gap-x-4 gap-y-1">
                <div class="flex-1 min-w-[200px]">
                    <p class="text-sm leading-[1.5] font-semibold">{s(&r, "title")}</p>
                    <p class="text-xs leading-[1.5] text-muted">{meta}</p>
                </div>
                {r["reason"].as_str().map(|x| view! { <span class="tag-warning font-medium whitespace-normal">{x.to_string()}</span> })}
            </div>
            <div class="flex flex-wrap items-center gap-3">
                {if opts.is_empty() {
                    view! { <p class="text-xs leading-[1.5] text-muted flex-1">{s(&r, "none")}</p> }.into_any()
                } else {
                    view! {
                        <label for=select_id.clone() class="sr-only">{format!("Invoice for {amount}")}</label>
                        <select id=select_id class="input max-w-[360px] flex-1 min-w-[200px]" prop:value=move || pick.get() on:change=move |e| pick.set(event_target_value(&e)) disabled=move || busy.get()>
                            {opts.iter().map(|o| view! { <option value=s(o, "id")>{s(o, "label")}</option> }).collect_view()}
                        </select>
                        <button type="button" class="btn-primary btn-sm" disabled=move || busy.get() || pick.with(|p| p.is_empty())
                            on:click=move |_| run(t, assign_path.clone(), json!({ "invoiceId": pick.get_untracked() }), busy, reload)>"Assign"</button>
                    }.into_any()
                }}
                <button type="button" class="btn-ghost btn-sm" disabled=move || busy.get() on:click=move |_| run(t, dismiss_path.clone(), json!({}), busy, reload)>"Dismiss"</button>
            </div>
        </li>
    }
}

/// Finance → Invoices: the "Wise payments to check" card (owners and Finance), loaded on its own.
#[component]
pub(crate) fn InvoicesCheckList(reload: Callback<()>) -> impl IntoView {
    let rows = RwSignal::new(Vec::<Value>::new());
    let tick = RwSignal::new(0u32);
    Effect::new(move |_| {
        tick.track();
        spawn_local(async move {
            if let Ok(v) = api::get::<Value>("/api/wise/to-check").await { rows.try_set(arr(&v, "rows")); }
        });
    });
    let done = Callback::new(move |_| { tick.update(|t| *t += 1); reload.run(()); });
    move || check_list(rows.get(), false, done)
}

// ───────────── Settings → Wise payments ─────────────

/// "Check connection" (refreshWise).
pub(crate) fn check_connection(reload: Callback<()>) -> AnyView {
    let t = ui::toasts();
    let busy = RwSignal::new(false);
    let done = Callback::new(move |_: Value| reload.run(()));
    view! {
        <button type="button" class="btn-secondary btn-sm shrink-0" disabled=move || busy.get()
            on:click=move |_| run(t, "/api/settings/wise/refresh".into(), json!({}), busy, done)>{move || if busy.get() { "Checking…" } else { "Check connection" }}</button>
    }.into_any()
}

/// The three balance stat cards (live from Wise).
pub(crate) fn balance_cards(status: &Value) -> AnyView {
    let connected = s(status, "state") == "connected";
    let at = status["checkedAt"].as_str().map(|x| ui::hh_mm(&ui::utc(x))).unwrap_or_default();
    let bals = arr(status, "balances");
    ["GBP", "EUR", "USD"].into_iter().map(|c| {
        let bal = bals.iter().find(|x| s(x, "currency") == c).and_then(|x| x["value"].as_f64());
        let (value, caption, faint) = match (connected, bal) {
            (false, _) => ("—".to_string(), "Connect Wise to see balances".to_string(), true),
            (true, None) => ("—".to_string(), format!("No {c} balance open in Wise"), true),
            (true, Some(v)) => (fm::money((v * 100.0).round() as i64, c, true), format!("Live from Wise · checked {at}"), false),
        };
        view! {
            <article class="rounded-xl bg-surface p-5 flex flex-col gap-2">
                <h3 class="text-xs leading-[1.5] text-muted">{format!("{c} balance")}</h3>
                <p class=format!("text-[28px] leading-[1.2] font-bold tracking-[-0.5px] {}", if faint { "text-faint" } else { "tabular-nums" })>{value}</p>
                <p class="text-xs leading-[1.5] text-faint">{caption}</p>
            </article>
        }
    }).collect_view().into_any()
}

/// WiseMatchingCard (desktop): setup status, Check now, Turn on payment matching (owners) and the setup steps.
pub(crate) fn matching_card(m: &Value, can_manage: bool, reload: Callback<()>) -> AnyView {
    let t = ui::toasts();
    let busy = RwSignal::new(false);
    let done = Callback::new(move |_: Value| reload.run(()));
    let token = b(m, "token");
    let auto = b(m, "autoMatch");
    let subscribed = b(m, "subscribed");
    let webhook = m["webhookUrl"].as_str().map(String::from);
    let opt = |k: &str| m[k].as_str().map(String::from);
    let (last_event, last_sync, last_activity) = (opt("lastEventAt"), opt("lastSync"), opt("lastActivity"));
    let ready = auto && (subscribed || last_event.is_some() || last_sync.as_deref() == Some("ok") || last_activity.as_deref() == Some("ok"));
    let statements = last_sync.as_deref() == Some("ok");
    let last_at = if statements { opt("lastSyncAt") } else { opt("lastActivityAt").or_else(|| opt("lastSyncAt")) };
    let last_msg = if statements { opt("lastSyncMessage") } else if opt("lastActivityAt").is_some() { opt("lastActivityMessage") } else { opt("lastSyncMessage") };
    let last_state = if statements { Some("ok".to_string()) } else { last_activity.clone().or_else(|| (last_sync.as_deref() == Some("error")).then(|| "error".into())) };
    let matched30 = m["matched30"].as_i64().unwrap_or(0);
    let rows: Vec<(&str, String, (&str, &str))> = vec![
        ("Wise API token", if token { "Saved".into() } else { "Add the token in Settings → Integrations & API keys".into() }, if token { ("tag-done", "Set") } else { ("tag-warning", "Missing") }),
        ("Webhook from Wise",
            match (&last_event, subscribed) {
                (Some(e), _) => format!("Last event {}", ago_strict(e)),
                (None, true) => format!("Subscribed{} · no events yet", opt("subscribedAt").map(|x| format!(" {}", ui::d_mmm_y(&ui::utc(&x)))).unwrap_or_default()),
                _ => "Wise tells Omnexiar the moment money arrives".into(),
            },
            if last_event.is_some() { ("tag-done", "Receiving") } else if subscribed { ("tag-progress", "Subscribed") } else { ("tag-warning", "Not set up") }),
        ("Payer’s reference",
            if statements { "Balance statements are readable, so payments match by invoice number".into() } else { "Wise doesn’t share it with personal API tokens for UK and EEA accounts, so payments are suggested by payer and amount for you to confirm".into() },
            if statements { ("tag-done", "Readable") } else { ("tag-neutral", "Not shared") }),
        ("Last check",
            match &last_at { Some(a) => format!("{}{}", ago_strict(a), last_msg.map(|x| format!(" · {x}")).unwrap_or_default()), None => "Checked every 15 minutes".into() },
            match last_state.as_deref() { Some("ok") => ("tag-done", "OK"), Some("error") => ("tag-delayed", "Failed"), _ => ("tag-neutral", "Not yet") }),
    ];
    let title = if !token { Some("Add the Wise API token first") } else if webhook.is_none() { Some("APP_URL must be the live https address") } else { None };
    let no_hook = webhook.is_none();
    let can_turn_on = token && !no_hook;
    Sec::new("Payment matching").list()
        .meta(view! { <span class=if ready { "tag-done font-medium" } else { "tag-warning font-medium" }>{if ready { "On" } else if auto { "Needs setup" } else { "Off" }}</span> })
        .desc(format!("Invoices sent with “Mark as paid when the payment arrives” are paid automatically when a Wise payment in the same currency has the invoice number in its reference. Part payments reduce the balance. Anything else waits under Wise payments to check.{}", if matched30 > 0 { format!(" {matched30} matched in the last 30 days.") } else { String::new() }))
        .render(view! {
            <dl class="flex flex-col">
                {rows.into_iter().map(|(label, value, (cls, tag))| view! {
                    <div class=format!("{LIST_ROW} items-start")>
                        <div class="flex-1 min-w-0">
                            <dt class="text-sm leading-[1.5] font-semibold">{label}</dt>
                            <dd class="text-xs leading-[1.5] text-muted">{value}</dd>
                        </div>
                        <span class=format!("{cls} font-medium")>{tag}</span>
                    </div>
                }).collect_view()}
            </dl>
            <div class="flex flex-wrap items-center gap-2 pt-1 pb-3">
                <button type="button" class="btn-secondary btn-sm" disabled=move || busy.get() || !token on:click=move |_| run(t, "/api/wise/check-now".into(), json!({}), busy, done)>"Check now"</button>
                {(can_manage && !subscribed).then(|| view! {
                    <button type="button" class="btn-primary btn-sm" disabled=move || busy.get() || !can_turn_on title=title
                        on:click=move |_| run(t, "/api/settings/wise/matching".into(), json!({}), busy, done)>{move || if busy.get() { "Working…" } else { "Turn on payment matching" }}</button>
                })}
            </div>
            <details class="border-t border-line group" open=!ready>
                <summary class="cursor-pointer text-sm leading-[1.5] font-semibold min-h-11 flex items-center">"How to set it up"</summary>
                <ol class="list-decimal pl-5 flex flex-col gap-3 text-xs leading-[1.5] text-muted pb-2">
                    <li><span class="text-fg font-medium">"API token."</span>" In Wise, open Settings → Developer tools → API tokens, add a token and put it in Settings → Integrations & API keys. Omnexiar never moves money with it."</li>
                    <li><span class="text-fg font-medium">"Webhook."</span>{if can_manage { " Press Turn on payment matching. If Wise doesn’t let the token do that, " } else { " An owner turns this on here. Or " }}
                        "create it in Wise (Settings → Developer tools → Webhooks): event “Balance update” (balances#update), URL "
                        <code class="font-mono text-fg break-all">{webhook.clone().unwrap_or_else(|| "https://<your domain>/api/wise/webhook".into())}</code>"."
                        {no_hook.then_some(" Set APP_URL to the live https address first — Wise only calls https on port 443.")}
                        " Omnexiar refuses any call that isn’t signed by Wise."</li>
                    <li><span class="text-fg font-medium">"Reference."</span>" Clients pay with the invoice number as the reference — invoice emails and PDFs already ask for it."</li>
                    <li><span class="text-fg font-medium">"Payer’s name."</span>" Wise’s webhook says how much arrived but not the reference. The reference is on the balance statement, and Wise no longer lets personal API tokens read statements for UK and EEA accounts. So Omnexiar reads who paid from your Wise activity and lists the payment under Wise payments to check, with the invoice from that client for that amount first. You press Assign; nothing is marked paid on a guess."</li>
                </ol>
            </details>
        })
}

/// TransferHookRow: status of the transfers#state-change webhook, with Set up now / Check again.
pub(crate) fn transfer_hook_row(v: &Value, reload: Callback<()>) -> AnyView {
    let t = ui::toasts();
    let busy = RwSignal::new(false);
    let done = Callback::new(move |_: Value| reload.run(()));
    let token = b(v, "token");
    let error = v["error"].as_str().map(String::from);
    let on = b(v, "connected") && error.is_none();
    let text = if !token { "Connect Wise first (Settings → Integrations & API keys). The webhook is then set up automatically.".to_string() }
        else if let Some(e) = &error { e.clone() }
        else if b(v, "connected") { format!("Connected automatically{}. Payouts update by themselves.", v["at"].as_str().map(|a| format!(" on {}", ui::d_mmm_y(&ui::utc(a)))).unwrap_or_default()) }
        else { "Setting up… It’s created automatically shortly after the server starts or a Wise key is saved.".into() };
    view! {
        <div class="flex flex-wrap items-center gap-3">
            <p class="flex-1 min-w-[200px] text-sm leading-[1.5] text-muted"><span class=if on { "tag-done mr-2" } else { "tag-new mr-2" }>{if on { "On" } else { "Off" }}</span>{text}</p>
            {token.then(|| view! {
                <button type="button" class="btn-secondary btn-sm" disabled=move || busy.get()
                    on:click=move |_| run(t, "/api/settings/wise/transfer-webhook".into(), json!({}), busy, done)>{if on { "Check again" } else { "Set up now" }}</button>
            })}
        </div>
    }.into_any()
}
