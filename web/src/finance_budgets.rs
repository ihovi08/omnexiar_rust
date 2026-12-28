//! Finance → Budgets (components/finance/BudgetsTab.tsx, BudgetEditor.tsx). Figma: Finance — Budgets (set a client
//! budget 2353:14473 · edit an internal budget 2353:14988). The server (GET /api/finance/budgets) sends the cards, every
//! project grouped into client and internal work, and the project the editor opens on; saving posts to the same path.
use super::{arr, b, call, enc, i, s, toggle};
use super::profit::kpi;
use crate::{api, ui::{self, lucide, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use leptos_router::NavigateOptions;
use serde_json::{json, Value};

/// The page header's "Set a budget": opens the editor on the first project without a budget.
#[component]
pub fn SetBudgetButton() -> impl IntoView {
    let q = use_query_map();
    let first = RwSignal::new(None::<String>);
    spawn_local(async move {
        if let Ok(v) = api::get::<Value>("/api/finance/budgets/first").await { first.try_set(v["board"].as_str().map(String::from)); }
    });
    let href = move || {
        let (show, board) = q.with(|m| (m.get("show").unwrap_or_default(), m.get("board").unwrap_or_default()));
        let mut p = vec!["tab=budgets".to_string()];
        if show == "client" || show == "internal" { p.push(format!("show={show}")); }
        if let Some(b) = first.get().or((!board.is_empty()).then_some(board)) { p.push(format!("board={}", enc(&b))); }
        format!("/finance?{}#budget-editor", p.join("&"))
    };
    view! { <A href=href attr:class="btn-primary btn-sm">"Set a budget"</A> }
}

#[component]
pub fn BudgetsTab() -> impl IntoView {
    let q = use_query_map();
    let key = Memo::new(move |_| q.with(|m| (m.get("show").unwrap_or_default(), m.get("board").unwrap_or_default())));
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let (show, board) = key.get();
        tick.track();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        spawn_local(async move {
            let mut qs = vec![];
            if !show.is_empty() { qs.push(format!("show={}", enc(&show))); }
            if !board.is_empty() { qs.push(format!("board={}", enc(&board))); }
            let r = api::get::<Value>(&format!("/api/finance/budgets?{}", qs.join("&"))).await;
            if seq.try_get_value() != Some(me) { return; }
            match r {
                Ok(v) => { err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { err.try_set(Some(e.error)); },
            }
        });
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, _) => view! { <div class="flex flex-col gap-4"><crate::ui::SkelCards n=4 /><div class="card"><crate::ui::SkelRows rows=4 /></div></div> }.into_any(),
            (Some(d), _) => view! { <Body d=d reload=reload /> }.into_any(),
        }}
    }
}

#[component]
fn Body(d: Value, reload: Callback<()>) -> impl IntoView {
    let groups = arr(&d, "groups");
    let editor = d["editor"].clone();
    let projects = arr(&d, "projects");
    let base = s(&d, "baseHref");
    view! {
        <div class="space-y-8">
            <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                {arr(&d, "kpis").iter().map(kpi).collect_view()}
            </div>
            <div class="flex flex-col xl:flex-row gap-4 row-stretch">
                <section class="card flex-1 min-w-0 w-full overflow-hidden" aria-labelledby="budgets-title">
                    <div class="flex flex-wrap items-center gap-4 px-5 py-5">
                        <div class="flex-1 min-w-0">
                            <h2 id="budgets-title" class="text-base leading-[1.4] font-semibold">"Projects"</h2>
                            <p class="text-xs leading-[1.5] text-muted">{s(&d, "count")}</p>
                        </div>
                        <nav class="seg" aria-label="Filter projects">
                            {arr(&d, "filters").into_iter().map(|f| {
                                let on = b(&f, "on");
                                view! { <A href=s(&f, "href") scroll=false attr:aria-current=on.then_some("page") attr:class=if on { "seg-item px-6 seg-on" } else { "seg-item px-6" }>{s(&f, "label")}</A> }
                            }).collect_view()}
                        </nav>
                    </div>
                    {if groups.is_empty() {
                        view! { <p class="px-5 pb-6 text-xs text-muted">{s(&d, "empty")}</p> }.into_any()
                    } else {
                        view! {
                            <div class="overflow-x-auto phone-pin-first">
                                <table class="w-full min-w-[680px] text-left">
                                    <thead class="bg-surface-2">
                                        <tr class="text-xs leading-[1.3] font-medium text-muted">
                                            <th scope="col" class="py-3 pl-5 pr-3 font-medium">"Project"</th>
                                            <th scope="col" class="py-3 px-3 font-medium">"Type"</th>
                                            <th scope="col" class="py-3 px-3 font-medium">"Budget"</th>
                                            <th scope="col" class="py-3 px-3 font-medium">"Used"</th>
                                            <th scope="col" class="py-3 pr-5 w-10"><span class="sr-only">"Edit"</span></th>
                                        </tr>
                                    </thead>
                                    {groups.iter().map(|g| view! {
                                        <tbody>
                                            <tr><th scope="colgroup" colspan="5" class="pt-5 pb-2 pl-5 text-sm leading-[1.4] font-semibold text-left"><span class="sticky left-5">{s(g, "title")}</span></th></tr>
                                            {arr(g, "rows").iter().map(row).collect_view()}
                                        </tbody>
                                    }).collect_view()}
                                </table>
                            </div>
                        }.into_any()
                    }}
                </section>
                {(!editor.is_null()).then(|| view! { <Editor p=editor.clone() projects=projects.clone() base=base.clone() reload=reload /> })}
            </div>
        </div>
    }
}

fn row(r: &Value) -> impl IntoView {
    let name = s(r, "name");
    let active = b(r, "active");
    let href = s(r, "href");
    let bg = r["budget"].clone();
    let has = !bg.is_null();
    view! {
        <tr class=if active { "border-b border-line last:border-b-0 text-sm bg-brand-subtle" } else { "border-b border-line last:border-b-0 text-sm" } aria-current=active.then_some("true")>
            <td class="py-3.5 pl-5 pr-3">
                <p class="font-semibold leading-[1.4]">{name.clone()}</p>
                <p class="text-xs leading-[1.5] text-muted">{s(r, "sub")}</p>
            </td>
            <td class="py-3.5 px-3 whitespace-nowrap">{if has { view! { <span>{s(&bg, "type")}</span> }.into_any() } else { view! { <span class="text-muted">"No budget"</span> }.into_any() }}</td>
            <td class="py-3.5 px-3 font-semibold whitespace-nowrap tabular-nums">{if has { view! { <span>{s(&bg, "label")}</span> }.into_any() } else { view! { <span class="text-muted font-normal" aria-label="None">"—"</span> }.into_any() }}</td>
            <td class="py-3.5 px-3 w-[220px]">
                {if has {
                    let pct = i(&bg, "pct");
                    view! {
                        <div class="flex flex-col gap-1.5">
                            <div class="h-1 rounded-full bg-track overflow-hidden" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow=i(&bg, "meter").to_string() aria-label=format!("{name}: {pct}% of budget used")>
                                <div class=format!("h-full rounded-full {}", s(&bg, "bar")) style=format!("width: {}%", i(&bg, "width"))></div>
                            </div>
                            <p class="flex items-center gap-2 text-xs leading-[1.5]">
                                <span class="flex-1 text-muted tabular-nums">{s(&bg, "used")}</span>
                                <span class=format!("tabular-nums {}", s(&bg, "pctClass"))>{format!("{pct}%")}</span>
                            </p>
                        </div>
                    }.into_any()
                } else {
                    view! { <A href=href.clone() scroll=false attr:class="btn-secondary btn-sm">"Set budget"</A> }.into_any()
                }}
            </td>
            <td class="py-3.5 pr-5 text-right">
                <A href=href scroll=false attr:class="inline-grid place-items-center size-control rounded-full text-muted hover:text-fg hover:bg-surface-2" attr:aria-label=format!("{} budget for {name}", if has { "Edit" } else { "Set" })>
                    <Svg html=lucide(ui::lucide::PENCIL, "size-4") />
                </A>
            </td>
        </tr>
    }
}

// ───────────── The editor (BudgetEditor.tsx) ─────────────

const TYPES_CLIENT: [&str; 3] = ["FIXED", "HOURS", "MONTHLY"];
const TYPES_INTERNAL: [&str; 2] = ["HOURS", "COST"];
fn types_for(kind: &str) -> Vec<&'static str> { if kind == "INTERNAL" { TYPES_INTERNAL.to_vec() } else { TYPES_CLIENT.to_vec() } }
fn type_label(t: &str) -> &'static str { match t { "HOURS" => "Hours", "MONTHLY" => "Monthly", "COST" => "Cost", _ => "Fixed amount" } }

fn group3(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); } out.push(ch); }
    out
}
/// "£12,000", "£12,000.5" (Intl en-GB with up to two decimals).
fn fmt_money(cents: Option<i64>, sym: &str) -> String {
    let Some(c) = cents else { return String::new() };
    let frac = c % 100;
    let dec = if frac == 0 { String::new() } else if frac % 10 == 0 { format!(".{}", frac / 10) } else { format!(".{frac:02}") };
    format!("{sym}{}{dec}", group3(c / 100))
}
fn fmt_hours(h: Option<i64>) -> String { h.map(|h| format!("{h} h")).unwrap_or_default() }
/// parseMoney() from lib/money-input.ts: "1,500.50", "1500", "£1500.5"; anything else is refused.
fn strict_cents(raw: &str) -> Option<i64> {
    let t = raw.trim();
    let t = t.strip_prefix(['£', '€', '$']).map(|x| x.trim_start()).unwrap_or(t);
    let (whole, dec) = match t.split_once('.') { Some((w, d)) => (w, Some(d)), None => (t, None) };
    if let Some(d) = dec { if d.is_empty() || d.len() > 2 || !d.bytes().all(|c| c.is_ascii_digit()) { return None; } }
    let ok = if whole.contains(',') {
        let parts: Vec<&str> = whole.split(',').collect();
        !parts[0].is_empty() && parts[0].len() <= 3 && parts.iter().all(|p| p.bytes().all(|c| c.is_ascii_digit())) && parts[1..].iter().all(|p| p.len() == 3)
    } else { !whole.is_empty() && whole.bytes().all(|c| c.is_ascii_digit()) };
    if !ok { return None; }
    let w: i64 = whole.replace(',', "").parse().ok()?;
    let d: i64 = format!("{:0<2}", dec.unwrap_or("")).parse().ok()?;
    w.checked_mul(100)?.checked_add(d)
}
fn money_problem(raw: &str) -> Option<&'static str> { (!raw.trim().is_empty() && strict_cents(raw).is_none()).then_some("Enter an amount like 1,500.00") }
/// Ok(None) for empty, Err(()) for unreadable.
fn parse_money(s: &str) -> Result<Option<i64>, ()> { if s.trim().is_empty() { Ok(None) } else { strict_cents(s).map(Some).ok_or(()) } }
fn parse_hours(s: &str) -> Result<Option<i64>, ()> {
    let t: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    if t.is_empty() { return Ok(None); }
    t.parse::<f64>().map(|n| Some((n + 0.5).floor() as i64)).map_err(|_| ())
}

#[derive(Clone, PartialEq)]
struct Form { kind: String, kind_type: String, amount: String, hours: String, cap: String, starts: String, ends: String, warn: bool, managers: bool }

#[component]
fn Editor(p: Value, projects: Vec<Value>, base: String, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let board = s(&p, "boardId");
    let sym = s(&p, "symbol");
    let bg = p["budget"].clone();
    let editing = !bg.is_null();
    let pk = s(&p, "kind");
    let init = {
        let sym = sym.clone();
        let bg = bg.clone();
        move || {
            let kind = bg["kind"].as_str().map(String::from).unwrap_or_else(|| pk.clone());
            Form {
                kind_type: bg["type"].as_str().map(String::from).unwrap_or_else(|| types_for(&kind)[0].to_string()),
                amount: fmt_money(bg["amountCents"].as_i64(), &sym), hours: fmt_hours(bg["hours"].as_i64()), cap: fmt_hours(bg["hoursCap"].as_i64()),
                starts: s(&bg, "startsAt"), ends: s(&bg, "endsAt"),
                warn: bg["warnOwners"].as_bool().unwrap_or(true), managers: bg["managersSeeHours"].as_bool().unwrap_or(kind == "CLIENT"),
                kind,
            }
        }
    };
    let f = RwSignal::new(init());
    let pending = RwSignal::new(false);
    let money_b = move || f.with(|f| f.kind_type != "HOURS");
    let show_cap = move || f.with(|f| f.kind_type != "HOURS" && f.kind_type != "COST");
    let href_for = { let base = base.clone(); move |id: &str| format!("{base}{}board={}", if base.contains('?') { "&" } else { "?" }, enc(id)) };
    let sub = [Some(s(&p, "name")), if pk_is_internal(&p) { Some("Internal".to_string()) } else { p["clientName"].as_str().map(String::from) }].into_iter().flatten().collect::<Vec<_>>().join(" · ");

    let save = {
        let board = board.clone();
        let href_for = href_for.clone();
        let navigate = navigate.clone();
        move |_| {
            let v = f.get_untracked();
            let m = v.kind_type != "HOURS";
            let cap_on = m && v.kind_type != "COST";
            let amount = if m { parse_money(&v.amount) } else { Ok(None) };
            let hours = if m { Ok(None) } else { parse_hours(&v.hours) };
            let cap = if cap_on { parse_hours(&v.cap) } else { Ok(None) };
            if amount.is_err() || hours.is_err() || cap.is_err() {
                t.error(if m && amount.is_err() { "Enter an amount like 1,500.00" } else { "Use numbers only for amounts and hours" });
                return;
            }
            let (amount, hours, cap) = (amount.unwrap(), hours.unwrap(), cap.unwrap());
            if if m { amount.is_none() } else { hours.is_none() } { t.error(if m { "Enter the budget amount" } else { "Enter the budget hours" }); return; }
            let body = json!({
                "boardId": board, "kind": v.kind, "type": v.kind_type, "amountCents": amount, "hours": hours, "hoursCap": cap,
                "startsAt": (!v.starts.is_empty()).then_some(v.starts.clone()), "endsAt": (!v.ends.is_empty()).then_some(v.ends.clone()),
                "warnOwners": v.warn, "managersSeeHours": v.managers,
            });
            pending.set(true);
            let to = href_for(&board);
            let navigate = navigate.clone();
            spawn_local(async move {
                let r = call(t, "/api/finance/budgets".into(), body).await;
                pending.try_set(false);
                if let Some(r) = r {
                    t.success(r["ok"].as_str().unwrap_or("Budget saved.").to_string());
                    // Stay on this project (now "Edit budget") rather than jumping to the next one without a budget.
                    navigate(&to, NavigateOptions { replace: true, scroll: false, ..Default::default() });
                    reload.run(());
                }
            });
        }
    };
    let pick_kind = move |kind: &'static str| f.update(|x| { x.kind = kind.into(); if !types_for(kind).contains(&x.kind_type.as_str()) { x.kind_type = types_for(kind)[0].into(); } });
    let seg_cls = |on: bool| if on { "seg-item flex-1 seg-on" } else { "seg-item flex-1" };
    let sym2 = sym.clone();
    let sym3 = sym.clone();
    let problem = move || { let a = f.with(|x| x.amount.clone()); money_problem(&a.replacen(sym2.as_str(), "", 1)) };
    let problem2 = problem.clone();
    view! {
        <section id="budget-editor" class="card w-full xl:w-[420px] shrink-0 p-6 flex flex-col gap-5" aria-labelledby="budget-editor-title">
            <div class="flex items-start gap-3">
                <div class="flex-1 min-w-0">
                    <h2 id="budget-editor-title" class="text-base leading-[1.4] font-semibold">{if editing { "Edit budget" } else { "Set budget" }}</h2>
                    <p class="text-xs leading-[1.5] text-muted truncate">{sub}</p>
                </div>
                <span class="tag-neutral">{move || if f.with(|x| x.kind == "CLIENT") { "Client" } else { "Internal" }}</span>
            </div>

            {b(&p, "invitedNoBudget").then(|| view! {
                <p class="callout text-xs">{format!("{} was invited without a budget. Set one now, or change it here any time.", p["clientName"].as_str().unwrap_or("This client"))}</p>
            })}

            <div>
                <label class="label" for="bg-project">"Project"</label>
                <select id="bg-project" class="input appearance-none" prop:value=board.clone()
                    on:change={ let navigate = navigate.clone(); let href_for = href_for.clone(); move |e| navigate(&href_for(&event_target_value(&e)), Default::default()) }>
                    {projects.iter().map(|x| { let id = s(x, "boardId"); view! { <option value=id.clone() selected=id == board>{s(x, "name")}</option> } }).collect_view()}
                </select>
            </div>

            <div>
                <p class="label" id="bg-kind">"Project type"</p>
                <div role="radiogroup" aria-label="Project type" class="seg w-full">
                    {[("CLIENT", "Client"), ("INTERNAL", "Internal")].into_iter().map(|(k, l)| view! {
                        <button type="button" role="radio" aria-checked=move || f.with(|x| x.kind == k).to_string() on:click=move |_| pick_kind(k)
                            class=move || seg_cls(f.with(|x| x.kind == k))>{l}</button>
                    }).collect_view()}
                </div>
            </div>

            <div>
                <p class="label">"Budget type"</p>
                <div role="radiogroup" aria-label="Budget type" class="seg w-full">
                    {move || types_for(&f.with(|x| x.kind.clone())).into_iter().map(|k| view! {
                        <button type="button" role="radio" aria-checked=move || f.with(|x| x.kind_type == k).to_string() on:click=move |_| f.update(|x| x.kind_type = k.into())
                            class=move || seg_cls(f.with(|x| x.kind_type == k))>{type_label(k)}</button>
                    }).collect_view()}
                </div>
            </div>

            {move || if money_b() {
                let sym = sym3.clone();
                let problem = problem2.clone();
                let problem_b = problem2.clone();
                view! {
                    <div>
                        <label class="label" for="bg-amount">{move || if f.with(|x| x.kind_type == "MONTHLY") { "Amount per month" } else { "Amount" }}</label>
                        <input id="bg-amount" class="input" inputmode="decimal" autocomplete="off" placeholder=format!("e.g. {sym}12,000")
                            prop:value=move || f.with(|x| x.amount.clone()) on:input=move |e| f.update(|x| x.amount = event_target_value(&e))
                            on:blur={ let sym = sym.clone(); move |_| { if let Ok(Some(c)) = parse_money(&f.get_untracked().amount) { f.update(|x| x.amount = fmt_money(Some(c), &sym)); } } }
                            aria-invalid=move || problem().map(|_| "true") />
                        {move || problem_b().map(|m| view! { <p role="alert" class="mt-1 text-xs leading-[1.5] text-delayed">{m}</p> })}
                        {move || f.with(|x| x.kind_type == "COST").then(|| view! { <p class="mt-2 text-xs leading-[1.5] text-muted">"Internal cost = approved hours × each person’s pay rate."</p> })}
                    </div>
                }.into_any()
            } else {
                view! {
                    <div>
                        <label class="label" for="bg-hours">"Hours"</label>
                        <input id="bg-hours" class="input" inputmode="numeric" autocomplete="off" placeholder="e.g. 400 h"
                            prop:value=move || f.with(|x| x.hours.clone()) on:input=move |e| f.update(|x| x.hours = event_target_value(&e))
                            on:blur=move |_| { if let Ok(Some(h)) = parse_hours(&f.get_untracked().hours) { f.update(|x| x.hours = fmt_hours(Some(h))); } } />
                    </div>
                }.into_any()
            }}

            {move || show_cap().then(|| view! {
                <div>
                    <label class="label" for="bg-cap">"Hours cap (optional)"</label>
                    <input id="bg-cap" class="input" inputmode="numeric" autocomplete="off" placeholder="e.g. 120 h"
                        prop:value=move || f.with(|x| x.cap.clone()) on:input=move |e| f.update(|x| x.cap = event_target_value(&e))
                        on:blur=move |_| { if let Ok(Some(h)) = parse_hours(&f.get_untracked().cap) { f.update(|x| x.cap = fmt_hours(Some(h))); } } />
                </div>
            })}

            <div class="grid grid-cols-2 gap-3">
                <div><label class="label" for="bg-start">"Starts"</label>
                    <input id="bg-start" type="date" class="input" prop:value=move || f.with(|x| x.starts.clone()) max=move || f.with(|x| (!x.ends.is_empty()).then(|| x.ends.clone()))
                        on:input=move |e| f.update(|x| x.starts = event_target_value(&e)) /></div>
                <div><label class="label" for="bg-end">"Ends"</label>
                    <input id="bg-end" type="date" class="input" prop:value=move || f.with(|x| x.ends.clone()) min=move || f.with(|x| (!x.starts.is_empty()).then(|| x.starts.clone()))
                        on:input=move |e| f.update(|x| x.ends = event_target_value(&e)) /></div>
            </div>

            <div class="flex flex-col gap-1">
                <label class="flex items-center gap-3 min-h-11 text-xs leading-[1.5] cursor-pointer">
                    <span class="flex-1">"Warn owners at 80% and 100%"</span>
                    {move || toggle(f.with(|x| x.warn), "Warn owners at 80% and 100%".into(), false, move |v| f.update(|x| x.warn = v))}
                </label>
                <label class="flex items-center gap-3 min-h-11 text-xs leading-[1.5] cursor-pointer">
                    <span class="flex-1">"Managers see hours used (not amounts)"</span>
                    {move || toggle(f.with(|x| x.managers), "Managers see hours used (not amounts)".into(), false, move |v| f.update(|x| x.managers = v))}
                </label>
            </div>

            <div class="flex items-center gap-2">
                <button type="button" class="btn-ghost btn-sm text-brand-text hover:text-brand-text" disabled=move || pending.get() on:click=move |_| f.set(init())>"Cancel"</button>
                <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() on:click=save>{move || if pending.get() { "Saving…" } else { "Save budget" }}</button>
            </div>
            <p class="text-xs leading-[1.5] text-muted">"Only owners and finance can set or change budgets. Changes are saved in the audit log."</p>
        </section>
    }
}

fn pk_is_internal(p: &Value) -> bool { s(p, "kind") == "INTERNAL" }
