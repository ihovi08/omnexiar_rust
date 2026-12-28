//! Finance → Profit (components/finance/ProfitTab.tsx, ProfitClientPicker.tsx). Figma 06 · Finance — Profit 2448:16734.
//! The server (GET /api/finance/profit) sends display-ready text; the period, client, month and "internal projects"
//! choices live in the URL like the Next app (range, client, month, internal=1).
use super::{arr, b, enc, s};
use crate::api;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::Value;

#[component]
pub fn ProfitTab() -> impl IntoView {
    let q = use_query_map();
    let key = Memo::new(move |_| q.with(|m| ["range", "month", "client", "internal"].map(|k| m.get(k).unwrap_or_default())));
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<String>);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let k = key.get();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        spawn_local(async move {
            let qs: Vec<String> = ["range", "month", "client", "internal"].iter().zip(k.iter()).filter(|(_, v)| !v.is_empty()).map(|(n, v)| format!("{n}={}", enc(v))).collect();
            let r = api::get::<Value>(&format!("/api/finance/profit?{}", qs.join("&"))).await;
            if seq.try_get_value() != Some(me) { return; }
            match r {
                Ok(v) => { err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { err.try_set(Some(e.error)); },
            }
        });
    });
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, _) => view! { <div class="flex flex-col gap-4"><crate::ui::SkelCards n=4 /><div class="card"><crate::ui::SkelRows rows=4 /></div></div> }.into_any(),
            (Some(d), _) => view! { <Body d=d /> }.into_any(),
        }}
    }
}

pub(crate) fn kpi(k: &Value) -> impl IntoView {
    view! {
        <article class="card px-6 py-6 flex flex-col gap-2 min-h-[130px]">
            <h3 class="text-xs leading-[1.5] text-muted">{s(k, "label")}</h3>
            <p class="flex items-baseline gap-2"><span class=format!("text-[28px] leading-[1.2] font-bold tracking-[-0.5px] tabular-nums {}", s(k, "valueClass")).trim().to_string()>{s(k, "value")}</span></p>
            <p class="text-xs leading-[1.5] text-faint">{s(k, "caption")}</p>
        </article>
    }
}

#[component]
fn Body(d: Value) -> impl IntoView {
    let navigate = use_navigate();
    let clients = arr(&d, "clients");
    let chart = arr(&d, "chart");
    let rows = arr(&d, "rows");
    let client = s(&d, "client");
    let all_href = s(&d, "allClientsHref");
    let hrefs: Vec<(String, String)> = clients.iter().map(|c| (s(c, "id"), s(c, "href"))).collect();
    let n = chart.len();
    let total = d["total"].clone();
    let toggle = d["toggle"].clone();
    view! {
        <div class="space-y-8">
            <div class="flex flex-wrap items-center gap-4">
                <nav class="seg" aria-label="Period">
                    {arr(&d, "ranges").into_iter().map(|r| {
                        let on = b(&r, "on");
                        view! { <A href=s(&r, "href") attr:aria-current=on.then_some("page") attr:class=if on { "seg-item px-4 seg-on" } else { "seg-item px-4" }>{s(&r, "label")}</A> }
                    }).collect_view()}
                </nav>
                <div class="ml-auto flex items-center gap-3">
                    <select class="input w-[200px]" aria-label="Client" prop:value=client.clone()
                        on:change=move |e| {
                            let v = event_target_value(&e);
                            let to = hrefs.iter().find(|h| h.0 == v).map(|h| h.1.clone()).unwrap_or_else(|| all_href.clone());
                            navigate(&to, Default::default());
                        }>
                        <option value="" selected=client.is_empty()>"All clients"</option>
                        {clients.iter().map(|c| { let id = s(c, "id"); view! { <option value=id.clone() selected=id == client>{s(c, "name")}</option> } }).collect_view()}
                    </select>
                    <a href=s(&d, "exportHref") class="btn-secondary btn-sm" rel="external" download="">"Export"</a>
                </div>
            </div>

            <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                {arr(&d, "kpis").iter().map(kpi).collect_view()}
            </div>

            {(n > 1).then(move || view! {
                <section class="card px-6 py-6 flex flex-col gap-4" aria-labelledby="profit-month-title">
                    <div class="flex flex-wrap items-start gap-4">
                        <div class="flex-1 min-w-0">
                            <h2 id="profit-month-title" class="text-base leading-[1.4] font-semibold">"Profit by month"</h2>
                            <p class="text-xs leading-[1.5] text-muted">"Choose a month to see its projects"</p>
                        </div>
                        <ul class="flex items-center gap-4 text-xs leading-[1.5] text-muted" aria-label="Legend">
                            <li class="flex items-center gap-1.5"><span aria-hidden="true" class="size-2.5 rounded-sm bg-progress"></span>"Revenue"</li>
                            <li class="flex items-center gap-1.5"><span aria-hidden="true" class="size-2.5 rounded-sm bg-line-strong"></span>"Costs"</li>
                            <li class="flex items-center gap-1.5"><span aria-hidden="true" class="size-2.5 rounded-sm bg-delivered"></span>"Profit"</li>
                        </ul>
                    </div>
                    <ol class="grid gap-2" style=format!("grid-template-columns: repeat({n}, minmax(0, 1fr))")>
                        {chart.into_iter().map(|m| {
                            let on = b(&m, "on");
                            let value = m["value"].as_str().map(String::from);
                            let neg = b(&m, "negative");
                            let (rev, cost) = (m["revPct"].as_f64(), m["costPct"].as_f64());
                            let label = s(&m, "label");
                            view! {
                                <li>
                                    <A href=s(&m, "href") scroll=false attr:aria-current=on.then_some("true") attr:aria-label=s(&m, "aria")
                                        attr:class=if on { "flex flex-col items-center gap-2 rounded-xl px-1 pt-3 pb-2 hover:bg-surface-2 bg-brand-subtle hover:bg-brand-subtle" } else { "flex flex-col items-center gap-2 rounded-xl px-1 pt-3 pb-2 hover:bg-surface-2" }>
                                        {match value.clone() {
                                            Some(v) => view! { <span class=if neg { "text-sm font-semibold tabular-nums text-delayed" } else { "text-sm font-semibold tabular-nums text-delivered" }>{v}</span> }.into_any(),
                                            None => view! { <span class="text-sm text-muted">"—"</span> }.into_any(),
                                        }}
                                        <span class="flex items-end justify-center gap-1.5 h-[180px] w-full" aria-hidden="true">
                                            {rev.map(|h| view! { <span class="w-7 max-w-[40%] rounded-t-sm bg-progress" style=format!("height: {h}%")></span> })}
                                            {cost.map(|h| view! { <span class="w-7 max-w-[40%] rounded-t-sm bg-line-strong" style=format!("height: {h}%")></span> })}
                                        </span>
                                        <span class=if on { "text-sm text-brand-text" } else { "text-sm text-muted" }>{label.clone()}</span>
                                    </A>
                                </li>
                            }
                        }).collect_view()}
                    </ol>
                </section>
            })}

            <section class="card overflow-hidden" aria-labelledby="profit-project-title">
                <div class="flex flex-wrap items-start gap-4 px-6 pt-6 pb-4">
                    <div class="flex-1 min-w-0">
                        <h2 id="profit-project-title" class="text-base leading-[1.4] font-semibold">{s(&d, "title")}</h2>
                        <p class="text-xs leading-[1.5] text-muted max-w-[760px]">{s(&d, "explain")}</p>
                    </div>
                    {(!toggle.is_null()).then(|| view! {
                        <A href=s(&toggle, "href") scroll=false attr:class="text-sm font-semibold text-brand-text hover:underline">{s(&toggle, "label")}</A>
                    })}
                </div>
                {if rows.is_empty() {
                    view! { <p class="px-6 pb-6 text-xs text-muted">{s(&d, "empty")}</p> }.into_any()
                } else {
                    view! {
                        <div class="overflow-x-auto phone-pin-first">
                            <table class="w-full min-w-[760px] text-left">
                                <thead class="bg-surface-2">
                                    <tr class="text-xs leading-[1.3] font-medium text-muted">
                                        <th scope="col" class="py-3 pl-6 pr-3 font-medium">"Project"</th>
                                        <th scope="col" class="py-3 px-3 font-medium">"Billing"</th>
                                        <th scope="col" class="py-3 px-3 font-medium text-right">"Revenue"</th>
                                        <th scope="col" class="py-3 px-3 font-medium text-right">"Time cost"</th>
                                        <th scope="col" class="py-3 px-3 font-medium text-right">"Profit"</th>
                                        <th scope="col" class="py-3 pl-3 pr-6 font-medium">"Margin"</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows.iter().map(row).collect_view()}
                                </tbody>
                                <tfoot>
                                    <tr class="text-sm font-semibold">
                                        <th scope="row" class="py-4 pl-6 pr-3 text-left">{s(&total, "label")}</th>
                                        <td></td>
                                        <td class="py-4 px-3 text-right tabular-nums">{s(&total, "revenue")}</td>
                                        <td class="py-4 px-3 text-right tabular-nums">{s(&total, "cost")}</td>
                                        <td class=format!("py-4 px-3 text-right tabular-nums {}", s(&total, "profitClass"))>{s(&total, "profit")}</td>
                                        <td class="py-4 pl-3 pr-6 tabular-nums">{s(&total, "margin")}</td>
                                    </tr>
                                </tfoot>
                            </table>
                        </div>
                    }.into_any()
                }}
            </section>

            {d["other"].as_str().map(|o| view! { <p class="card px-6 py-4 text-xs leading-[1.5] text-muted">{o.to_string()}</p> })}

            {d["worth"].as_str().map(|w| view! {
                <section class="rounded-xl bg-surface-2 px-6 py-4" aria-label="Worth a look">
                    <h2 class="text-sm font-semibold text-warning">"Worth a look"</h2>
                    <p class="text-xs leading-[1.5] text-muted mt-1">{w.to_string()}</p>
                </section>
            })}
        </div>
    }
}

fn row(r: &Value) -> impl IntoView {
    let name = s(r, "name");
    let width = r["width"].as_f64().unwrap_or(0.0);
    view! {
        <tr class="border-b border-line text-sm">
            <td class="py-3.5 pl-6 pr-3">
                <p class="font-semibold leading-[1.4]">{name.clone()}</p>
                <p class="text-xs leading-[1.5] text-muted">{s(r, "sub")}</p>
            </td>
            <td class="py-3.5 px-3 whitespace-nowrap">{s(r, "billing")}</td>
            <td class="py-3.5 px-3 text-right tabular-nums">{s(r, "revenue")}</td>
            <td class="py-3.5 px-3 text-right tabular-nums">{s(r, "cost")}</td>
            <td class=format!("py-3.5 px-3 text-right font-semibold tabular-nums {}", s(r, "profitClass"))>{s(r, "profit")}</td>
            <td class="py-3.5 pl-3 pr-6 w-[200px]">
                {if b(r, "internal") {
                    view! { <span class="text-xs text-muted">"Internal"</span> }.into_any()
                } else {
                    view! {
                        <div class="flex items-center gap-3">
                            <div class="h-1 flex-1 rounded-full bg-track overflow-hidden" role="meter" aria-valuemin="0" aria-valuemax="100"
                                aria-valuenow=r["meter"].as_i64().unwrap_or(0).to_string() aria-label=format!("{name}: margin {}", s(r, "margin"))>
                                <div class=format!("h-full rounded-full {}", s(r, "bar")) style=format!("width: {width}%")></div>
                            </div>
                            <span class=format!("text-sm font-semibold tabular-nums w-10 text-right {}", s(r, "marginClass"))>{s(r, "margin")}</span>
                        </div>
                    }.into_any()
                }}
            </td>
        </tr>
    }
}
