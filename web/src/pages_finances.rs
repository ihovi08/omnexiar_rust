//! Board → Finances (app/(app)/boards/[id]/finances, components/finance/BurnChart.tsx and BoardFinanceClient.tsx):
//! the project's price, hours used against budget, cost to date, forecast margin, budget burn by week, payment
//! milestones, the linked contract and team cost. Owner and Finance also get "Finance settings". The server works
//! out every figure and hides pay data from managers; this page only lays it out.
use crate::api;
use crate::finance_math::{billing_label, currency_symbol, money, money_cents, money_problem};
use crate::projects::Modal;
use crate::ui::{lucide, toasts, Svg};
use crate::Avatar;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};
use leptos_router::NavigateOptions;
use serde_json::{json, Value};

const SETTINGS_2: &str = r#"<path d="M20 7h-9"/><path d="M14 17H5"/><circle cx="17" cy="17" r="3"/><circle cx="7" cy="7" r="3"/>"#;
const LOCK: &str = crate::ui::lucide::LOCK;
const BILLINGS: [&str; 3] = ["TIME", "FIXED", "MILESTONE"];
const MS_GRID: &str = "grid grid-cols-[minmax(0,1fr)_150px_130px_64px] gap-2 items-center";
const MS_DISABLED: &str = "disabled:bg-surface disabled:text-subtle disabled:opacity-100 disabled:cursor-not-allowed";

fn billing_hint(b: &str) -> &'static str {
    match b {
        "FIXED" => "One agreed price, invoiced in parts",
        "MILESTONE" => "A set amount for each milestone, invoiced when it’s reached",
        _ => "Approved billable hours × the client’s hourly rate",
    }
}
fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }

#[component]
pub fn FinancesPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.with(|p| p.get("id").unwrap_or_default());
    let data = RwSignal::new(None::<Result<Value, api::ApiErr>>);
    let tick = RwSignal::new(0u32);
    let navigate = StoredValue::new_local(use_navigate());
    Effect::new(move |_| {
        tick.track();
        let asked = id();
        spawn_local(async move {
            match api::get::<Value>(&format!("/api/boards/{asked}/finances")).await {
                Err(e) if e.signed_out() => {}
                Ok(v) if v["redirect"].is_string() => {
                    let to = s(&v, "redirect");
                    navigate.with_value(|n| n(&to, NavigateOptions { replace: true, ..Default::default() }));
                }
                r => { data.try_set(Some(r)); }
            }
        });
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    move || match data.get() {
        None => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
        Some(Err(e)) if e.status == 404 => crate::chat_parts::not_found().into_any(),
        Some(Err(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e.error}</p></div> }.into_any(),
        Some(Ok(v)) => page(v, reload).into_any(),
    }
}

fn card(c: &Value) -> impl IntoView {
    let extra = c["extra"].clone();
    let bar = c["bar"].clone();
    view! {
        <article class="card px-6 py-6 flex flex-col gap-2 min-h-[130px]">
            <h3 class="text-xs leading-[1.5] text-muted">{s(c, "label")}</h3>
            <p class="flex items-baseline gap-2">
                <span class="text-[24px] leading-[1.25] font-bold tracking-[-0.3px] tabular-nums">{s(c, "value")}</span>
                {(!extra.is_null()).then(|| view! { <span class=format!("text-xs font-medium {}", s(&extra, "class")) aria-label=extra["label"].as_str().map(str::to_string)>{s(&extra, "text")}</span> })}
            </p>
            {(!bar.is_null()).then(|| {
                let pct = bar["pct"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0);
                view! { <div class="h-1 rounded-full bg-track overflow-hidden" role="presentation"><div class=format!("h-full rounded-full {}", s(&bar, "color")) style=format!("width:{pct}%") /></div> }
            })}
            <p class="text-xs leading-[1.5] text-faint">{s(c, "caption")}</p>
        </article>
    }
}

fn kv(k: String, v: String) -> impl IntoView {
    view! { <div class="flex items-start gap-3 text-xs"><span class="flex-1 leading-[1.5] text-muted">{k}</span><span class="leading-[1.5] font-medium text-right">{v}</span></div> }
}

fn hours(n: f64) -> String { let r = (n * 10.0).round() / 10.0; if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r:.1}") } }

fn page(v: Value, reload: Callback<()>) -> impl IntoView {
    let id = s(&v, "id");
    let pay = v["money"].as_bool().unwrap_or(false);
    let admin = v["isAdmin"].as_bool().unwrap_or(false);
    let billing = s(&v, "billing");
    let fixed = v["fixed"].as_bool().unwrap_or(false);
    let cards = v["cards"].as_array().cloned().unwrap_or_default();
    let burn = v["burn"].clone();
    let budget = burn["budget"].as_f64().unwrap_or(0.0);
    let milestones = v["milestones"].as_array().cloned().unwrap_or_default();
    let contract = v["contract"].clone();
    let team = v["team"].as_array().cloned().unwrap_or_default();
    let editor = v["editor"].clone();
    let seg = |label: &'static str, href: String| view! { <A href=href attr:class="seg-item text-fg">{label}</A> };
    view! {
        <div class="h-full flex flex-col" data-finances="">
            <div class="shrink-0 px-4 md:px-8 pt-6 pb-4 flex flex-wrap items-start gap-3 border-b border-line">
                <div class="mr-auto min-w-0">
                    <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] truncate">{s(&v, "name")}</h1>
                    {v["description"].as_str().map(|d| view! { <p class="text-xs leading-[1.5] text-muted mt-1 max-w-[640px]">{d.to_string()}</p> })}
                </div>
                <div class="flex flex-wrap items-center gap-3">
                    {(!editor.is_null()).then(|| view! { <FinanceSettings editor=editor.clone() reload=reload /> })}
                    <div class="seg" role="group" aria-label="Board views">
                        {seg("Board", format!("/boards/{id}"))}
                        {seg("Table", format!("/boards/{id}?view=table"))}
                        {seg("Timeline", format!("/boards/{id}?view=timeline"))}
                    </div>
                    <span class="btn-secondary btn-sm !bg-brand-subtle !text-brand-text" aria-current="page">"Finances"</span>
                </div>
            </div>
            <div class="flex-1 overflow-y-auto">
                <div class="page pt-6 md:pt-6 space-y-6">
                    <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">{cards.iter().map(card).collect_view()}</div>
                    <div class="flex flex-col xl:flex-row gap-4 row-stretch">
                        <section class="card p-6 flex-1 min-w-0 w-full flex flex-col gap-4" aria-labelledby="burn-title">
                            <div class="flex flex-wrap items-center gap-3">
                                <div class="flex-1"><h2 id="burn-title" class="text-base leading-[1.4] font-semibold">"Budget burn"</h2><p class="text-xs leading-[1.5] text-muted">"Cumulative hours by week"</p></div>
                                <ul class="flex items-center gap-4 text-xs text-muted" aria-label="Legend">
                                    <li class="flex items-center gap-1.5"><span class="w-4 h-0.5 bg-brand" aria-hidden="true" />"Actual"</li>
                                    <li class="flex items-center gap-1.5"><span class="w-4 border-t-2 border-dashed border-focus" aria-hidden="true" />"Forecast"</li>
                                    {(budget > 0.0).then(|| view! { <li class="flex items-center gap-1.5"><span class="w-4 border-t-2 border-dashed border-warning" aria-hidden="true" />{format!("Budget {} h", hours(budget))}</li> })}
                                </ul>
                            </div>
                            <Svg html=burn_chart(&burn) />
                        </section>
                        <div class="w-full xl:w-[384px] shrink-0 flex flex-col gap-4">
                            {(billing == "MILESTONE").then(|| view! {
                                <section class="card p-6 flex flex-col gap-4" aria-labelledby="ms-title">
                                    <div><h2 id="ms-title" class="text-base leading-[1.4] font-semibold">"Payment milestones"</h2><p class="text-xs leading-[1.5] text-muted">"Each one is invoiced once, when it’s reached"</p></div>
                                    {milestones.is_empty().then(|| view! { <p class="text-xs text-muted">{if pay { "No milestones yet. Add them in Finance settings." } else { "No milestones yet." }}</p> })}
                                    {milestones.iter().map(|m| {
                                        let inv = m["invoice"].clone();
                                        view! {
                                            <div class="flex items-center gap-3">
                                                <div class="flex-1 min-w-0"><p class="text-xs leading-[1.5] truncate">{s(m, "title")}</p><p class="text-xs leading-[1.5] text-muted">{s(m, "date")}</p></div>
                                                {m["amount"].as_str().map(|a| view! { <span class="text-xs font-medium tabular-nums">{a.to_string()}</span> })}
                                                {if inv.is_null() { view! { <span class="tag-new">"To invoice"</span> }.into_any() }
                                                 else if pay { view! { <A href=format!("/finance/invoices/{}", s(&inv, "id")) attr:class="tag-done hover:underline">{s(&inv, "label")}</A> }.into_any() }
                                                 else { view! { <span class="tag-done">{s(&inv, "label")}</span> }.into_any() }}
                                            </div>
                                        }
                                    }).collect_view()}
                                </section>
                            })}
                            <section class="card p-6 flex flex-col gap-4" aria-labelledby="lc-title">
                                <div class="flex items-start gap-2">
                                    <div class="flex-1"><h2 id="lc-title" class="text-base leading-[1.4] font-semibold">"Linked contract"</h2><p class="text-xs leading-[1.5] text-muted">{if fixed { "Scope and price come from the signed SOW" } else { "Bill rates come from the client’s rate card" }}</p></div>
                                    {(!contract.is_null()).then(|| { let signed = contract["signed"] == true; view! { <span class=if signed { "tag-done" } else { "tag-warning" }>{if signed { "Signed" } else { "Unsigned" }}</span> } })}
                                </div>
                                {if contract.is_null() {
                                    view! { <p class="text-xs leading-[1.5] text-muted">{if pay { "No contract linked. Use Finance settings to link the signed SOW." } else { "No contract linked. Ask Finance to link the signed SOW." }}</p> }.into_any()
                                } else {
                                    let cid = s(&contract, "id");
                                    let rows = contract["kv"].as_array().cloned().unwrap_or_default();
                                    view! {
                                        {rows.iter().map(|r| kv(r[0].as_str().unwrap_or("").to_string(), r[1].as_str().unwrap_or("").to_string())).collect_view()}
                                        <div class="flex flex-wrap gap-2">
                                            <A href=format!("/contracts/{cid}") attr:class="btn-secondary btn-sm">"Open contract"</A>
                                            {admin.then(|| view! { <A href=format!("/contracts/{cid}") attr:class="btn-primary btn-sm">"Raise change request"</A> })}
                                        </div>
                                    }.into_any()
                                }}
                            </section>
                            <section class="card p-6 flex flex-col gap-4" aria-labelledby="tc-title">
                                <div><h2 id="tc-title" class="text-base leading-[1.4] font-semibold">{if pay { "Team cost" } else { "Team hours" }}</h2><p class="text-xs leading-[1.5] text-muted">{if pay { "Approved hours × pay rate" } else { "Hours by person · pay rates hidden" }}</p></div>
                                {team.is_empty().then(|| view! { <p class="text-xs text-muted">"No approved hours yet."</p> })}
                                {team.iter().map(|t| {
                                    let name = s(t, "name");
                                    view! {
                                        <div class="flex items-center gap-3">
                                            <Avatar name=name.clone() size=24 />
                                            <div class="flex-1 min-w-0"><p class="text-xs leading-[1.5]">{name}</p>
                                                <p class="text-xs leading-[1.5] text-muted">{s(t, "hours")}" "
                                                    {if t["noRate"] == true { view! { <A href="/timesheet?tab=payroll" attr:class="text-delayed hover:underline">"· no hourly rate set"</A> }.into_any() }
                                                     else if let Some(r) = t["rate"].as_str() { r.to_string().into_any() } else { "approved".into_any() }}
                                                </p>
                                            </div>
                                            {t["cost"].as_str().map(|c| view! { <span class="text-xs font-medium tabular-nums">{c.to_string()}</span> })}
                                        </div>
                                    }
                                }).collect_view()}
                                <hr class="border-line" />
                                <div class="flex items-baseline font-semibold"><span class="flex-1 text-sm">{if pay { "Total cost" } else { "Total approved" }}</span><span class="text-base tabular-nums">{s(&v, "total")}</span></div>
                                {(!pay).then(|| view! {
                                    <p class="rounded-lg bg-surface-2 px-4 py-3 text-xs leading-[1.5] text-muted flex gap-2"><Svg html=lucide(LOCK, "size-3.5 mt-0.5 shrink-0") />"Pay rates and costs are visible to Owner and Finance only. You see margin for boards you manage."</p>
                                })}
                            </section>
                        </div>
                    </div>
                </div>
            </div>
        </div>
    }
}

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

/// Figma "Budget burn": cumulative hours by ISO week — actual (solid), forecast (dashed) and the budget line.
pub fn burn_chart(b: &Value) -> String {
    let (w, h, left, right, top, bottom) = (750.0, 250.0, 48.0, 16.0, 24.0, 30.0);
    let weeks: Vec<String> = b["weeks"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default();
    let current = s(b, "current");
    let pts = |k: &str| -> Vec<(String, f64)> { b[k].as_array().map(|a| a.iter().map(|p| (s(p, "week"), p["hours"].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default() };
    let (actual, forecast) = (pts("actual"), pts("forecast"));
    let budget = b["budget"].as_f64().unwrap_or(0.0);
    let max_h = actual.iter().chain(forecast.iter()).map(|p| p.1).fold(budget.max(10.0), f64::max);
    let step = if max_h > 800.0 { 200.0 } else if max_h > 300.0 { 100.0 } else if max_h > 100.0 { 50.0 } else { 20.0 };
    let y_max = ((max_h * 1.05) / step).ceil() * step;
    let n = (weeks.len().max(2) - 1) as f64;
    let x = |wk: &str| left + (w - left - right) * (weeks.iter().position(|x| x == wk).unwrap_or(0) as f64) / n;
    let y = |hrs: f64| top + (h - top - bottom) * (1.0 - hrs / y_max);
    let path = |p: &[(String, f64)]| p.iter().enumerate().map(|(i, (wk, hr))| format!("{}{:.1},{:.1}", if i > 0 { "L" } else { "M" }, x(wk), y(*hr))).collect::<Vec<_>>().join(" ");
    let today = actual.last();
    let end = forecast.last();
    let over = budget > 0.0 && end.is_some_and(|e| e.1 > budget);
    let mut label = format!("Budget burn: {} hours used by {current}", today.map(|t| t.1.round()).unwrap_or(0.0));
    if let Some(e) = end { label += &format!(", forecast {} hours by {}", e.1.round(), e.0); }
    if budget > 0.0 { label += &format!(", budget {} hours", budget.round()); }
    label.push('.');
    let mut svg = format!(r#"<svg viewBox="0 0 {w} {h}" class="w-full h-auto" role="img" aria-label="{}">"#, esc(&label));
    let mut t = 0.0;
    while t <= y_max + 0.001 {
        svg += &format!(r##"<g><line x1="{left}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="#3B3B3B" stroke-width="1"/><text x="0" y="{:.1}" font-size="12" fill="#CCCCCC">{t} h</text></g>"##, w - right, y(t) + 4.0, y = y(t));
        t += step;
    }
    for wk in &weeks {
        svg += &format!(r#"<text x="{:.1}" y="{}" font-size="12" text-anchor="middle" fill="{}">{}</text>"#, x(wk), h - 6.0, if *wk == current { "#A0C7FB" } else { "#CCCCCC" }, esc(wk));
    }
    if budget > 0.0 { svg += &format!(r##"<line x1="{left}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="#FFB547" stroke-width="2" stroke-dasharray="6 5"/>"##, w - right, y = y(budget)); }
    if actual.len() > 1 { svg += &format!(r##"<path d="{}" fill="none" stroke="#1268DC" stroke-width="2" stroke-linejoin="round"/>"##, path(&actual)); }
    if forecast.len() > 1 { svg += &format!(r##"<path d="{}" fill="none" stroke="#1268DC" stroke-width="2" stroke-dasharray="6 5"/>"##, path(&forecast)); }
    if let Some((wk, hr)) = today {
        svg += &format!(r##"<g><circle cx="{cx:.1}" cy="{cy:.1}" r="4" fill="#1268DC" stroke="#1B1B1B" stroke-width="2"/><text x="{cx:.1}" y="{:.1}" font-size="12" text-anchor="middle" fill="#FFFFFF">{} h today</text></g>"##, y(*hr) - 12.0, hr.round(), cx = x(wk), cy = y(*hr));
    }
    if let Some((wk, hr)) = end {
        if today.map(|t| &t.0) != Some(wk) {
            svg += &format!(r#"<text x="{:.1}" y="{:.1}" font-size="12" text-anchor="end" fill="{}">{} h forecast</text>"#, x(wk).min(w - right), (y(*hr) - 10.0).max(14.0), if over { "#FF7A8A" } else { "#CCCCCC" }, hr.round());
        }
    }
    svg + "</svg>"
}

// ───────────── Finance settings (ProjectFinanceButton) ─────────────

#[derive(Clone, Default)]
struct Ms { id: Option<String>, title: String, date: String, amount: String, invoiced: Option<String>, key: u32 }

fn cents_str(c: Option<i64>) -> String {
    c.map(|c| if c % 100 == 0 { format!("{}", c / 100) } else { format!("{}.{:02}", c / 100, c % 100) }).unwrap_or_default()
}
fn opt_num(s: &str) -> Option<i64> {
    let d: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    if s.trim().is_empty() { None } else { d.parse::<f64>().ok().map(|f| f.round() as i64) }
}

#[component]
fn FinanceSettings(editor: Value, reload: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let t = toasts();
    let init = editor["initial"].clone();
    let clients = StoredValue::new(editor["clients"].as_array().cloned().unwrap_or_default());
    let contracts = StoredValue::new(editor["contracts"].as_array().cloned().unwrap_or_default());
    let linked = init["linked"] == true;
    let board = s(&init, "boardId");
    let init_client = s(&init, "clientId");
    let client = RwSignal::new(init_client.clone());
    let billing = RwSignal::new(init["billing"].as_str().unwrap_or("TIME").to_string());
    let value = RwSignal::new(if init["billing"] == "FIXED" { cents_str(init["valueCents"].as_i64()) } else { String::new() });
    let budget = RwSignal::new(init["budgetHours"].as_i64().map(|b| b.to_string()).unwrap_or_default());
    let go_live = RwSignal::new(s(&init, "goLive"));
    let contract = RwSignal::new(s(&init, "contractId"));
    let deliverables = RwSignal::new(init["deliverables"].as_i64().map(|d| d.to_string()).unwrap_or_default());
    let next_key = StoredValue::new(1000u32);
    let ms = RwSignal::new(init["milestones"].as_array().cloned().unwrap_or_default().into_iter().enumerate().map(|(i, m)| Ms {
        id: m["id"].as_str().map(str::to_string), title: s(&m, "title"), date: s(&m, "date").chars().take(10).collect(),
        amount: cents_str(m["amountCents"].as_i64()), invoiced: m["invoice"].as_str().map(str::to_string), key: i as u32,
    }).collect::<Vec<_>>());
    let filled = RwSignal::new(None::<String>);
    let cur = move || clients.with_value(|c| c.iter().find(|x| x["id"] == client.get().as_str()).map(|x| s(x, "currency"))).unwrap_or_else(|| "GBP".into());
    let total = move || ms.with(|l| l.iter().map(|m| money_cents(&m.amount).unwrap_or(0)).sum::<i64>());
    let pick_client = move |id: String| {
        if !linked && !id.is_empty() {
            if let Some(b) = clients.with_value(|c| c.iter().find(|x| x["id"] == id.as_str()).map(|x| s(x, "defaultBilling"))) { billing.set(b); }
        }
        client.set(id);
    };
    let fill_from = move |cid: String| {
        let Some(c) = contracts.with_value(|l| l.iter().find(|x| x["id"] == cid.as_str()).cloned()) else { filled.set(None); return };
        let fill = c["fill"].clone();
        if fill.is_null() { filled.set(None); return; }
        contract.set(cid);
        if let Some(b) = fill["billing"].as_str() { billing.set(b.to_string()); }
        if fill["billing"] == "FIXED" { if let Some(v) = fill["valueCents"].as_i64().filter(|v| *v > 0) { value.set(cents_str(Some(v))); } }
        if let Some(g) = fill["goLive"].as_str().filter(|g| !g.is_empty()) { go_live.set(g.to_string()); }
        if let Some(h) = fill["budgetHours"].as_i64().filter(|h| *h > 0) { budget.set(h.to_string()); }
        if fill["billing"] == "MILESTONE" {
            let gl = fill["goLive"].as_str().unwrap_or("").to_string();
            ms.update(|list| {
                let billed: Vec<Ms> = list.iter().filter(|m| m.invoiced.is_some()).cloned().collect();
                let mut out = billed.clone();
                for m in fill["milestones"].as_array().cloned().unwrap_or_default() {
                    let title = s(&m, "title");
                    if billed.iter().any(|b| b.title == title) { continue; }
                    let k = next_key.get_value(); next_key.set_value(k + 1);
                    let d = s(&m, "date");
                    out.push(Ms { id: None, title, date: if d.is_empty() { gl.clone() } else { d }, amount: cents_str(m["amountCents"].as_i64()), invoiced: None, key: k });
                }
                *list = out;
            });
        }
        filled.set(Some(s(&c, "title")));
    };
    let linked_fill = move || contracts.with_value(|l| l.iter().any(|x| x["id"] == contract.get().as_str() && !x["fill"].is_null()));
    let invalid = move || {
        let b = billing.get();
        (b == "MILESTONE" && ms.with(|l| l.iter().any(|m| m.title.trim().is_empty() || m.date.is_empty() || money_problem(&m.amount).is_some())))
            || (b == "FIXED" && money_problem(&value.get()).is_some())
    };
    let board2 = StoredValue::new(board.clone());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let b = billing.get_untracked();
        let mut body = json!({
            "clientId": Some(client.get_untracked()).filter(|c| !c.is_empty()), "billing": b,
            "valueCents": if b == "FIXED" { money_cents(&value.get_untracked()) } else { None },
            "budgetHours": opt_num(&budget.get_untracked()), "goLive": Some(go_live.get_untracked()).filter(|g| !g.is_empty()),
            "contractId": Some(contract.get_untracked()).filter(|c| !c.is_empty()), "deliverables": opt_num(&deliverables.get_untracked()),
        });
        if b == "MILESTONE" {
            body["milestones"] = json!(ms.get_untracked().iter().map(|m| {
                let mut o = json!({ "title": m.title, "date": m.date, "amountCents": money_cents(&m.amount).unwrap_or(0) });
                if let Some(id) = &m.id { o["id"] = json!(id); }
                o
            }).collect::<Vec<_>>());
        }
        pending.set(true);
        let board = board2.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/boards/{board}/finances"), &body).await {
                Ok(_) => { t.success("Project finances saved"); open.try_set(false); reload.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
            pending.try_set(false);
        });
    };
    let ic = StoredValue::new(init_client.clone());
    let no_contracts_hint = {
        move || if !ic.with_value(|c| !c.is_empty()) { if client.get().is_empty() { "Link this project to a client first." } else { "Save the project with this client, then link a contract." } } else { "This client has no sent or signed contracts yet." }
    };
    view! {
        <button type="button" class="btn-secondary btn-sm" on:click=move |_| open.set(true)><Svg html=lucide(SETTINGS_2, "size-3.5") />"Finance settings"</button>
        <Show when=move || open.get()>
            <Modal title="Project finances" description="Only Owner and Finance can change these. Managers see hours and margin." size="lg" close=Callback::new(move |_| open.set(false))>
                <form on:submit=submit class="grid gap-3 sm:grid-cols-2">
                    <div class="sm:col-span-2"><label class="label" for="pf-client">"Client"</label>
                        <select id="pf-client" class="input" on:change=move |ev| pick_client(event_target_value(&ev))>
                            <option value="" selected=move || client.get().is_empty()>"Internal (no client)"</option>
                            {clients.get_value().into_iter().map(|c| { let cid = s(&c, "id"); let c2 = cid.clone(); view! { <option value=cid selected=move || client.get() == c2>{s(&c, "name")}</option> } }).collect_view()}
                        </select></div>
                    <fieldset class="sm:col-span-2">
                        <legend class="label">"How the client pays"</legend>
                        <div class="seg w-full" role="radiogroup" aria-label="How the client pays">
                            {BILLINGS.iter().map(|b| view! {
                                <button type="button" role="radio" aria-checked=move || (billing.get() == *b).to_string() on:click=move |_| billing.set(b.to_string())
                                    class=move || if billing.get() == *b { "seg-item flex-1 seg-on" } else { "seg-item flex-1" }>{billing_label(b)}</button>
                            }).collect_view()}
                        </div>
                        <p class="text-xs leading-[1.5] text-muted mt-1.5">{move || format!("{}.", billing_hint(&billing.get()))}</p>
                    </fieldset>
                    <Show when=move || billing.get() == "FIXED">
                        <div class="sm:col-span-2"><label class="label" for="pf-value">{move || format!("Fixed price ({})", cur())}</label>
                            <input id="pf-value" class="input" inputmode="decimal" placeholder="42000" prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))
                                aria-invalid=move || money_problem(&value.get()).map(|_| "true") />
                            {move || money_problem(&value.get()).map(|p| view! { <p role="alert" class="mt-1 text-xs leading-[1.5] text-delayed">{p}</p> })}
                        </div>
                    </Show>
                    <Show when=move || billing.get() == "MILESTONE">
                        <fieldset class="sm:col-span-2 flex flex-col gap-2">
                            <legend class="label">"Milestones"</legend>
                            {move || ms.with(|l| l.is_empty()).then(|| view! { <p class="text-xs text-muted">"No milestones yet. Each one also shows on the board's timeline."</p> })}
                            {move || ms.with(|l| !l.is_empty()).then(|| view! {
                                <div class=format!("{MS_GRID} text-xs leading-[1.3] font-medium text-muted") aria-hidden="true">
                                    <span class="pl-4">"Milestone"</span><span class="pl-4">"Due date"</span><span class="pl-4">"Amount"</span><span />
                                </div>
                            })}
                            <For each={move || ms.get().into_iter().enumerate().collect::<Vec<_>>()} key={|(_, m): &(usize, Ms)| m.key} let:item>
                                {
                                    let (i, m) = item;
                                    let key = m.key;
                                    let billed = m.invoiced.is_some();
                                    let why = m.invoiced.as_ref().map(|d| format!("Billed on {d} — read-only"));
                                    let set = move |f: Box<dyn Fn(&mut Ms)>| ms.update(|l| if let Some(x) = l.iter_mut().find(|x| x.key == key) { f(x) });
                                    let editing = RwSignal::new(false);
                                    let amount = move || ms.with(|l| l.iter().find(|x| x.key == key).map(|x| x.amount.clone()).unwrap_or_default());
                                    let shown = move || {
                                        let a = amount();
                                        match money_cents(&a) { Some(c) if !editing.get() => money(c, &cur(), c % 100 != 0), _ => a }
                                    };
                                    let title_label = m.title.clone();
                                    view! {
                                        <div class=MS_GRID>
                                            <input aria-label=format!("Milestone {} name", i + 1) class=format!("input {MS_DISABLED}") maxlength="80" placeholder="Discovery sign-off" prop:value=m.title.clone()
                                                disabled=billed title=why.clone() on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.title = v.clone())) } />
                                            <input aria-label=format!("Milestone {} date", i + 1) type="date" class=format!("input {MS_DISABLED}") prop:value=m.date.clone()
                                                disabled=billed title=why.clone() on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.date = v.clone())) } />
                                            <input aria-label=move || format!("Milestone {} amount ({})", i + 1, cur()) class=format!("input tabular-nums {MS_DISABLED}") inputmode="decimal"
                                                placeholder=move || format!("{}0", currency_symbol(&cur())) prop:value=shown disabled=billed
                                                title=move || money_problem(&amount()).map(str::to_string).or(why.clone()) aria-invalid=move || money_problem(&amount()).map(|_| "true")
                                                on:focus=move |_| editing.set(true) on:blur=move |_| editing.set(false)
                                                on:input=move |ev| { let v = event_target_value(&ev); set(Box::new(move |x| x.amount = v.clone())) } />
                                            <span class="w-16 h-control grid place-items-center">
                                                {if billed { view! { <span class="tag-done font-medium leading-[1.3]">"Billed"</span> }.into_any() } else {
                                                    view! { <button type="button" aria-label=format!("Remove {}", if title_label.is_empty() { "milestone".to_string() } else { title_label.clone() })
                                                        class="size-control grid place-items-center rounded-full text-muted hover:text-delayed hover:bg-surface-2"
                                                        on:click=move |_| ms.update(|l| l.retain(|x| x.key != key))><Svg html=lucide(crate::ui::lucide::X, "size-3.5") /></button> }.into_any()
                                                }}
                                            </span>
                                        </div>
                                    }
                                }
                            </For>
                            <div class="flex items-center gap-3 pr-[72px]">
                                <button type="button" class="btn-secondary btn-sm" on:click=move |_| { let k = next_key.get_value(); next_key.set_value(k + 1); ms.update(|l| l.push(Ms { key: k, ..Default::default() })) }>
                                    <Svg html=lucide(crate::ui::lucide::PLUS, "size-3.5") />"Add milestone"
                                </button>
                                <span class="ml-auto text-xs leading-[1.3] font-medium text-muted">"Total "<span class="text-fg tabular-nums">{move || money(total(), &cur(), false)}</span></span>
                            </div>
                        </fieldset>
                    </Show>
                    <div><label class="label" for="pf-budget">"Hours budget"</label><input id="pf-budget" class="input" inputmode="numeric" placeholder="400" prop:value=move || budget.get() on:input=move |ev| budget.set(event_target_value(&ev)) /></div>
                    <div><label class="label" for="pf-golive">"Go-live"</label><input id="pf-golive" type="date" class="input" prop:value=move || go_live.get() on:input=move |ev| go_live.set(event_target_value(&ev)) /></div>
                    <div><label class="label" for="pf-del">"Deliverables in scope"</label><input id="pf-del" class="input" inputmode="numeric" prop:value=move || deliverables.get() on:input=move |ev| deliverables.set(event_target_value(&ev)) /></div>
                    <div><label class="label" for="pf-contract">"Linked contract"</label>
                        <select id="pf-contract" class="input" on:change=move |ev| { let v = event_target_value(&ev); contract.set(v.clone()); if v.is_empty() { filled.set(None) } else { fill_from(v) } }>
                            <option value="" selected=move || contract.get().is_empty()>"None"</option>
                            {contracts.get_value().into_iter().map(|c| {
                                let cid = s(&c, "id");
                                let c2 = cid.clone();
                                let mut parts = vec![s(&c, "title")];
                                if let Some(n) = c["client"].as_str() { parts.push(n.to_string()); }
                                parts.push(c["signed"].as_str().map(|d| format!("signed {d}")).unwrap_or_else(|| "not signed yet".into()));
                                view! { <option value=cid selected=move || contract.get() == c2>{parts.join(" · ")}</option> }
                            }).collect_view()}
                        </select>
                        {contracts.with_value(|c| c.is_empty()).then(|| view! { <p class="mt-1.5 text-xs text-muted">{no_contracts_hint}</p> })}
                        {move || linked_fill().then(|| view! { <button type="button" class="mt-1.5 text-xs font-medium text-brand-text hover:underline" on:click=move |_| fill_from(contract.get_untracked())>"Fill from contract"</button> })}
                    </div>
                    {move || filled.get().map(|f| view! { <p class="sm:col-span-2 text-xs leading-[1.5] text-muted" role="status">{format!("Filled from {f}. Check the details, then save.")}</p> })}
                    <div class="sm:col-span-2 flex justify-end gap-3 mt-2">
                        <button type="button" class="btn-secondary btn-sm" on:click=move |_| open.set(false)>"Cancel"</button>
                        <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || invalid()>{move || if pending.get() { "Saving…" } else { "Save" }}</button>
                    </div>
                </form>
            </Modal>
        </Show>
    }
}
