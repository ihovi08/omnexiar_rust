//! Finance → Payroll (components/timesheet/PayrollTab.tsx, PayrollClient.tsx, finance/PayrollPayments.tsx): the pay
//! period's people, hours and amounts, hourly rates, closing the period and recording what was paid.
use super::staff::{enc, loader, run, RecordDialog, PHONE_BTN};
use super::{arr, b, s};
use crate::{api, projects::Modal, ui::{self, lucide, Confirm, Svg}, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_query_map;
use serde_json::{json, Value};

const CURRENCIES: [(&str, &str); 5] = [("GBP", "£"), ("EUR", "€"), ("USD", "$"), ("PLN", "zł"), ("AED", "د.إ")];
const NAV_BTN: &str = "size-control grid place-items-center rounded-full border border-hover bg-surface-2 hover:bg-hover";

fn ring(pct: f64, color: &str) -> impl IntoView {
    let (size, stroke) = (56.0_f64, 56.0 * 0.15);
    let r = (size - stroke) / 2.0;
    let c = 2.0 * std::f64::consts::PI * r;
    let p = pct.clamp(0.0, 100.0);
    view! {
        <svg width="56" height="56" viewBox="0 0 56 56" class="shrink-0 -rotate-90" role="img" aria-label=format!("{}%", p.round())>
            <circle cx="28" cy="28" r=r.to_string() fill="none" stroke="#3B3B3B" stroke-width=stroke.to_string() />
            {(p > 0.0).then(|| view! { <circle cx="28" cy="28" r=r.to_string() fill="none" stroke=color.to_string() stroke-width=stroke.to_string() stroke-dasharray=format!("{} {c}", p / 100.0 * c) /> })}
        </svg>
    }
}

#[component]
pub fn PayrollTab() -> impl IntoView {
    let q = use_query_map();
    let l = loader(move || match q.with(|m| m.get("period")) {
        Some(p) if !p.is_empty() => format!("/api/finance/payroll?period={}", enc(&p)),
        _ => "/api/finance/payroll".into(),
    });
    let (data, err, reload) = (l.data, l.err, l.reload);
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, _) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
            (Some(d), _) => view! { <Payroll d=d reload=reload /> }.into_any(),
        }}
    }
}

#[component]
fn Payroll(d: Value, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let p = d["period"].clone();
    let label = s(&p, "label");
    let start = s(&p, "start");
    let closed = b(&d, "closed");
    let can_close = b(&d, "canClose");
    let waiting = d["stillWaiting"].as_i64().unwrap_or(0);
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let rate_for = RwSignal::new(None::<Value>);
    let currency = s(&d, "currency");
    let (l2, s2) = (label.clone(), start.clone());
    view! {
        <div class="flex flex-wrap items-center gap-3">
            <div class="flex items-center gap-3">
                <A href=format!("/finance?tab=payroll&period={}", s(&d, "prev")) attr:class=NAV_BTN attr:aria-label="Previous"><Svg html=ui::lucide(lucide::CHEVRON_LEFT, "size-4 fill-current") /></A>
                <span class="text-base leading-[1.4] font-semibold whitespace-nowrap">{format!("Pay period · {label}")}</span>
                <A href=format!("/finance?tab=payroll&period={}", s(&d, "next")) attr:class=NAV_BTN attr:aria-label="Next"><Svg html=ui::lucide(lucide::CHEVRON_RIGHT, "size-4 fill-current") /></A>
            </div>
            <span class="rounded-full bg-hover px-2 py-0.5 text-xs leading-[1.5] text-fg whitespace-nowrap">{s(&d, "pill")}</span>
            <div class="ml-auto flex items-center gap-3">
                <a href=format!("/api/payroll/export?period={start}") class="btn-outline btn-sm" rel="external" download="">"Export CSV"</a>
                {(!closed && waiting > 0).then(|| view! {
                    <span class="flex items-center gap-1.5 text-xs leading-[1.5] text-muted"><Svg html=ui::lucide(lucide::LOCK, "size-3.5") />{format!("{waiting} {} still waiting", if waiting == 1 { "timesheet" } else { "timesheets" })}</span>
                })}
                {if closed { view! { <span class="tag-done">"Period closed"</span> }.into_any() } else {
                    view! {
                        <button class="btn-secondary btn-sm disabled:opacity-40" disabled=move || !can_close || busy.get()
                            title=(!can_close).then_some("Every timesheet in this period must be approved, and the period must have ended")
                            on:click=move |_| confirming.set(true)>"Close period"</button>
                    }.into_any()
                }}
            </div>
        </div>
        {move || confirming.get().then(|| {
            let s2 = s2.clone();
            view! {
                <Confirm title=format!("Close {l2}?") body="Approved time and amounts are frozen for this pay run. Timesheets in this period can no longer be changed." confirm_label="Close period"
                    on_confirm=Callback::new(move |_| { confirming.set(false); busy.set(true); let s2 = s2.clone(); spawn_local(async move {
                        match api::post::<Value, _>("/api/payroll/close", &json!({ "period": s2 })).await {
                            Ok(_) => { t.success("Pay period closed"); reload.run(()); }
                            Err(e) => if !e.signed_out() { t.error(e.error) },
                        }
                        busy.try_set(false);
                    }); })
                    on_cancel=Callback::new(move |_| confirming.set(false)) />
            }
        })}
        {d["unrated"].as_str().map(|u| view! { <p role="status" class="rounded-lg bg-warning-bg px-4 py-3 text-xs leading-[1.5] text-warning">{u.to_string()}</p> })}
        <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            {arr(&d, "cards").into_iter().map(|c| view! {
                <article class="flex rounded-xl border border-hover bg-surface-2 overflow-hidden min-h-[100px]">
                    <div class="flex-1 min-w-0 p-4 flex flex-col gap-3">
                        <h3 class="leading-[1.4] font-semibold text-base">{s(&c, "title")}</h3>
                        <div class="flex items-center gap-3">
                            {ring(c["pct"].as_f64().unwrap_or(0.0), &s(&c, "color"))}
                            <p class="text-xs leading-[1.5] text-muted min-w-0">{s(&c, "caption")}</p>
                        </div>
                    </div>
                    <div class="w-[117px] shrink-0 bg-surface border-l border-line grid place-items-center px-2">
                        <span class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums whitespace-nowrap">{s(&c, "value")}</span>
                    </div>
                </article>
            }).collect_view()}
        </div>
        <div class="card overflow-x-auto phone-pin-first">
            <table class="w-full text-sm min-w-[1000px] table-fixed">
                <colgroup><col /><col class="w-[186px]" /><col class="w-[156px]" /><col class="w-[156px]" /><col class="w-[136px]" /><col class="w-[56px]" /></colgroup>
                <thead class="bg-surface-2/60"><tr>
                    <th class="th-cell text-left h-[41px] py-0 pl-6 pr-2">"Member"</th><th class="th-cell text-left h-[41px] py-0 px-2">"Hourly rate"</th>
                    <th class="th-cell text-left h-[41px] py-0 px-2">"Approved hours"</th><th class="th-cell text-right h-[41px] py-0 px-2">"Amount"</th>
                    <th class="th-cell text-left h-[41px] py-0 px-2">"Timesheet"</th><th class="h-[41px] p-0"><span class="sr-only">"Actions"</span></th>
                </tr></thead>
                <tbody>
                    {arr(&d, "rows").into_iter().map(|r| {
                        let name = s(&r, "name");
                        let rated = r["rateCents"].as_i64().unwrap_or(0) > 0;
                        let r2 = r.clone();
                        view! {
                            <tr class="border-t border-line">
                                <td class="pt-[18px] pb-[17px] pl-6 pr-2">
                                    <span class="flex items-center gap-2">
                                        <Avatar name=name.clone() size=32 />
                                        <span class="min-w-0"><span class="block font-semibold leading-[1.5] truncate">{name.clone()}</span><span class="block text-xs leading-[1.5] text-muted truncate mt-0.5">{s(&r, "title")}</span></span>
                                    </span>
                                </td>
                                <td class="px-2">
                                    <button on:click=move |_| rate_for.set(Some(r2.clone())) aria-label=format!("Set hourly rate for {name}")
                                        class="h-control inline-flex items-center gap-1 rounded-full border border-hover bg-surface-2 pl-3 pr-2 text-xs hover:border-line-strong">
                                        <span class="font-medium">{s(&r, "rateLabel")}</span>{rated.then(|| view! { <span class="text-faint">"/ h"</span> })}<Svg html=ui::lucide(lucide::PENCIL, "size-4 text-muted") />
                                    </button>
                                </td>
                                <td class="px-2 text-muted tabular-nums">{s(&r, "hours")}</td>
                                <td class=if b(&r, "approved") { "px-2 text-right tabular-nums font-semibold" } else { "px-2 text-right tabular-nums text-muted" }>{s(&r, "amount")}</td>
                                <td class="px-2"><span class=s(&r, "tagClass")>{s(&r, "tag")}</span></td>
                                <td class="pr-6 text-right">
                                    <A href=s(&r, "sheetHref") attr:aria-label=format!("Open {}'s timesheet", s(&r, "name")) attr:title="Open timesheet"
                                        attr:class="size-11 inline-grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg -mr-2.5"><Svg html=ui::lucide(lucide::ELLIPSIS, "size-4") /></A>
                                </td>
                            </tr>
                        }
                    }).collect_view()}
                    {arr(&d, "rows").is_empty().then(|| view! { <tr class="border-t border-line"><td colspan="6" class="px-5 py-8 text-center text-sm text-muted">"No time or rates in this pay period."</td></tr> })}
                </tbody>
                <tfoot class="border-t border-line bg-surface-2/60 font-semibold">
                    <tr>
                        <td class="py-4 pl-6 pr-2 leading-[1.5]">{s(&d["total"], "label")}</td><td></td>
                        <td class="px-2 tabular-nums">{s(&d["total"], "hours")}</td>
                        <td class="px-2 text-right tabular-nums">{s(&d["total"], "amount")}</td><td></td><td></td>
                    </tr>
                </tfoot>
            </table>
        </div>
        {(!d["payments"].is_null()).then(|| view! { <Payments v=d["payments"].clone() today=s(&d, "today") period=s(&p, "start") label=label.clone() reload=reload /> })}
        <p class="rounded-lg bg-brand-subtle px-4 py-3 text-xs leading-[1.5] text-muted flex items-center gap-2">
            <Svg html=ui::lucide(lucide::LOCK, "size-4 text-brand-text shrink-0") /><span class="max-w-[499px]">"Close the period once every timesheet is approved. A new hourly rate applies from the start of the pay period you choose."</span>
        </p>
        {move || rate_for.get().map(|r| view! { <RateDialog r=r currency=currency.clone() close=Callback::new(move |_| rate_for.set(None)) reload=reload /> })}
    }
}

#[component]
fn RateDialog(r: Value, currency: String, close: Callback<()>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let uid = s(&r, "userId");
    let name = s(&r, "name");
    let title = s(&r, "title");
    let rate_cents = r["rateCents"].as_i64().unwrap_or(0);
    let own_cur = s(&r, "currency");
    let rate = RwSignal::new(String::new());
    let cur = RwSignal::new(if own_cur.is_empty() { currency } else { own_cur.clone() });
    let hist = RwSignal::new(None::<Value>);
    let busy = RwSignal::new(false);
    let u2 = uid.clone();
    spawn_local(async move {
        let v = api::get::<Value>(&format!("/api/payroll/rates/{u2}")).await.unwrap_or_else(|_| json!({ "current": null, "history": [] }));
        hist.try_set(Some(v));
    });
    let fallback = (rate_cents > 0).then(|| crate::finance_math::money(rate_cents, &own_cur, true));
    let current = move || hist.with(|h| h.as_ref().and_then(|h| h["current"]["text"].as_str().map(String::from))).or(fallback.clone());
    let placeholder = if rate_cents > 0 { format!("{:.2}", rate_cents as f64 / 100.0) } else { "45.00".into() };
    let cents = move || rate.with(|v| v.trim().replace(',', ".").parse::<f64>().ok()).filter(|x| x.is_finite() && *x >= 0.0).map(|x| (x * 100.0).round() as i64);
    let valid = move || !rate.with(|v| v.trim().is_empty()) && cents().is_some();
    let n2 = name.clone();
    let save = move |_| {
        let Some(c) = cents() else { return };
        let (uid, n2) = (uid.clone(), n2.clone());
        run(t, "/api/payroll/rate".into(), json!({ "userId": uid, "rateCents": c, "currency": cur.get_untracked() }), busy, Callback::new(move |_| {
            t.success(format!("Rate for {n2} saved"));
            close.run(());
            reload.run(());
        }));
    };
    view! {
        <Modal title="Set hourly rate".to_string() size="480" close=close>
            <div class="flex items-center gap-3 mb-4">
                <Avatar name=name.clone() size=32 />
                <div>
                    <p class="text-sm font-semibold">{name.clone()}</p>
                    <p class="text-xs text-muted">{move || format!("{}{}", if title.is_empty() { String::new() } else { format!("{title} · ") }, current().map(|c| format!("current rate {c} / h")).unwrap_or_else(|| "no rate set yet".into()))}</p>
                </div>
            </div>
            <div class="grid grid-cols-2 gap-3">
                <div>
                    <label class="label" for="rate">"Hourly rate"</label>
                    <input id="rate" class="input" inputmode="decimal" autofocus placeholder=placeholder prop:value=rate on:input=move |e| rate.set(event_target_value(&e)) />
                </div>
                <div>
                    <label class="label" for="cur">"Currency"</label>
                    <select id="cur" class="input" prop:value=cur on:change=move |e| cur.set(event_target_value(&e))>
                        {CURRENCIES.iter().map(|(c, sym)| view! { <option value=*c selected=move || cur.get() == *c>{format!("{c} · {sym}")}</option> }).collect_view()}
                    </select>
                </div>
            </div>
            <p class="text-xs leading-[1.5] text-muted mt-3">"Applies straight away to all time in open pay periods. Closed pay periods keep the rate they were paid at."</p>
            {move || hist.get().map(|h| arr(&h, "history")).filter(|h| !h.is_empty()).map(|h| view! {
                <div class="mt-4">
                    <p class="text-xs leading-[1.3] font-semibold text-muted mb-1.5">"Rate history"</p>
                    <ul class="space-y-1">
                        {h.into_iter().map(|x| view! { <li class="text-sm"><span class="font-semibold">{s(&x, "rate")}</span>" "<span class="text-xs text-muted ml-1">{s(&x, "meta")}</span></li> }).collect_view()}
                    </ul>
                </div>
            })}
            <div class="flex justify-end gap-3 mt-5">
                <button class="btn-secondary" on:click=move |_| close.run(())>"Cancel"</button>
                <button class="btn-primary" disabled=move || !valid() || busy.get() on:click=save>{move || if busy.get() { "Saving…" } else { "Save rate" }}</button>
            </div>
        </Modal>
    }
}

/// PayrollPayments: each person's frozen amount in a closed period.
#[component]
fn Payments(v: Value, today: String, period: String, label: String, reload: Callback<()>) -> impl IntoView {
    let paying = RwSignal::new(None::<Value>);
    // === wise === Pay with Wise, Pay everyone with Wise and bank details (PayrollPayments, StaffPayActions).
    let wise_ready = b(&v, "wiseReady");
    let wise_paying = RwSignal::new(None::<Value>);
    let busy = RwSignal::new(false);
    let done = Callback::new(move |_: Value| reload.run(()));
    let everyone = v["payEveryone"].clone();
    view! {
        <section class="card p-6 max-md:p-4 flex flex-col gap-4 min-w-0" aria-labelledby="pp-title">
            <div class="flex flex-wrap items-start gap-3">
                <div class="flex-1 min-w-[220px] flex flex-col gap-1">
                    <h2 id="pp-title" class="text-base leading-[1.4] font-semibold">{s(&v, "title")}</h2>
                    <p class="text-xs leading-[1.5] text-muted">{if wise_ready { "This pay period is approved and closed, so its amounts are final. Pay each person with Wise to the bank details they added, or record a payment you made another way." }
                        else { "This pay period is approved and closed, so its amounts are final. Paying with Wise isn’t set up in this version: pay each person another way, then record the payment here." }}</p>
                </div>
                {wise_ready.then(|| view! {
                    <crate::wise_ui::PayEveryoneButton period=period.clone() label=label.clone() count=everyone["count"].as_i64().unwrap_or(0) total_text=s(&everyone, "totalText") done=reload />
                })}
            </div>
            <ul class="flex flex-col">
                {arr(&v, "rows").into_iter().map(|r| {
                    let mut r2 = r.clone();
                    r2["today"] = json!(today.clone());
                    view! {
                        <li class="border-t border-line py-4 first:border-t-0 first:pt-0 flex flex-wrap items-start gap-x-4 gap-y-2">
                            <span class="flex items-center gap-2 flex-1 min-w-[200px]">
                                <Avatar name=s(&r, "name") size=32 />
                                <span class="min-w-0">
                                    <span class="block text-sm font-semibold leading-[1.5] truncate">{s(&r, "name")}</span>
                                    <span class="block text-xs leading-[1.5] text-muted break-words">{s(&r, "bank")}</span>
                                    {(!b(&r["wise"], "hasBank")).then(|| view! {
                                        <crate::wise_ui::BankDetailsButton payee="staff" target=s(&r, "userId") has=false wise=wise_ready currency=s(&r, "currency") done=reload />
                                    })}
                                </span>
                            </span>
                            <span class="flex flex-col items-end gap-1 min-w-[120px] max-md:items-start">
                                <span class="text-sm font-semibold tabular-nums">{s(&r, "amount")}</span>
                                <span class=s(&r, "stateTag")>{s(&r, "stateLabel")}</span>
                                {r["stillDue"].as_str().map(|x| view! { <span class="text-xs text-muted tabular-nums">{x.to_string()}</span> })}
                            </span>
                            <div class="basis-full flex flex-col gap-2">
                                {r["error"].as_str().map(|x| view! { <p class="text-xs leading-[1.5] text-delayed">{x.to_string()}</p> })}
                                {arr(&r, "payouts").into_iter().map(|x| view! { <p class="text-xs leading-[1.5] text-muted">{x.as_str().unwrap_or_default().to_string()}</p> }).collect_view()}
                                {
                                    let w = r["wise"].clone();
                                    let pend = w["pending"].clone();
                                    let wise_btn = b(&w, "canWise") && b(&w, "hasBank");
                                    let r3 = r2.clone();
                                    let refresh = format!("/api/payouts/{}/refresh", s(&pend, "id"));
                                    if !pend.is_null() && !matches!(s(&r, "stateLabel").as_str(), "Paid") {
                                        Some(view! { <div class="flex flex-wrap gap-2 max-md:flex-col">{crate::wise_ui::pending_buttons(&pend, "Approve in Wise", refresh, busy, done)}</div> }.into_any())
                                    } else {
                                        b(&r, "canPay").then(|| view! {
                                            <div class="flex flex-wrap gap-2 max-md:flex-col">
                                                {wise_btn.then(|| view! { <button type="button" class=format!("btn-primary btn-sm {PHONE_BTN}") on:click=move |_| wise_paying.set(Some(r3.clone()))>"Pay with Wise"</button> })}
                                                <button type="button" class=format!("{} btn-sm {PHONE_BTN}", if wise_btn { "btn-secondary" } else { "btn-primary" }) on:click=move |_| paying.set(Some(r2.clone()))>"Record payment"</button>
                                            </div>
                                        }.into_any())
                                    }
                                }
                            </div>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
        {move || wise_paying.get().map(|r| view! {
            <crate::wise_ui::WiseDialog title=format!("Pay {} with Wise", s(&r, "name")) due_text=s(&r, "dueText") path=format!("/api/payroll/lines/{}/wise", s(&r, "lineId"))
                approve=None close=Callback::new(move |_| wise_paying.set(None)) done=reload />
        })}
        {move || paying.get().map(|r| view! {
            <RecordDialog title=format!("Record payment · {}", s(&r, "name")) description=format!("{} still due. Use this when you paid outside Omnexiar (bank transfer, payroll provider…).", s(&r, "dueText"))
                id_prefix="sp" p=r.clone() path=format!("/api/payroll/lines/{}/payments", s(&r, "lineId")) approve=None close=Callback::new(move |_| paying.set(None)) done=reload />
        })}
    }
}
