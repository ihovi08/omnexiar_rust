//! Overview (src/app/(app)/dashboard/page.tsx, src/components/dashboard/Overview.tsx, Section.tsx).
//! Figma Dashboard Admin 2024:77 / Manager 2055:3472 / Member 2055:4091. The server sends display-ready text;
//! this file only lays it out. Refreshes every 30 seconds; working timers tick every second.
use crate::{api, task::TimerButton, ui, Avatar};
use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::Value;

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn n(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }
fn list(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }
fn h1(sec: f64) -> String {
    let v = (sec / 360.0).round() / 10.0;
    if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
}
const OFF: &str = "bg-[#4d4d4d]";

#[derive(Clone, Copy)]
struct Collapsed(RwSignal<Vec<String>>);

/// Figma "Section / …": 20px title + caption; the Admin dashboard adds a 44px collapse chevron.
#[component]
fn Section(#[prop(into)] title: String, #[prop(into)] sub: String, #[prop(optional)] collapsible: bool, children: Children) -> impl IntoView {
    let collapsed = use_context::<Collapsed>().map(|c| c.0).unwrap_or_else(|| RwSignal::new(vec![]));
    let key = title.clone();
    let open = Signal::derive(move || !collapsed.with(|c| c.contains(&key)));
    let key = title.clone();
    let toggle = move |_| collapsed.update(|c| if let Some(i) = c.iter().position(|x| *x == key) { c.remove(i); } else { c.push(key.clone()); });
    let id = format!("sec-{}", title.to_lowercase().replace(' ', "-"));
    let t2 = title.clone();
    view! {
        <section class="space-y-4" aria-label=title.clone()>
            <div class="flex items-center gap-2">
                <h2 class="text-xl leading-[1.3] font-semibold whitespace-nowrap">{title.clone()}</h2>
                {(!sub.is_empty()).then(|| view! { <p class="text-xs leading-[1.5] text-faint truncate">{sub}</p> })}
                {collapsible.then(|| view! {
                    <button type="button" on:click=toggle aria-expanded=move || open.get().to_string() aria-controls=id.clone()
                        aria-label=move || format!("{} {t2}", if open.get() { "Collapse" } else { "Expand" })
                        class="ml-auto size-11 shrink-0 grid place-items-center rounded-md hover:bg-hover">
                        <img src="/brand/icons/caret-down-fill.svg" alt="" aria-hidden="true" width="16" height="16"
                            class=move || if open.get() { "size-4 transition-transform" } else { "size-4 transition-transform -rotate-90" } />
                    </button>
                })}
            </div>
            <div id=format!("sec-{}", title.to_lowercase().replace(' ', "-")) hidden=move || !open.get()>{children()}</div>
        </section>
    }
}

/// Figma card: 24px padding, 16px title + 12px caption, optional link and header-right slot.
#[component]
fn Card(
    #[prop(into)] title: String,
    #[prop(optional, into)] sub: String,
    #[prop(optional)] link: Option<(&'static str, &'static str)>,
    #[prop(optional)] aside: Option<AnyView>,
    #[prop(optional, into)] class: String,
    children: Children,
) -> impl IntoView {
    view! {
        <section class=format!("card p-6 {class}")>
            <div class="flex items-center gap-2 mb-4">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold">{title}</h2>
                    {(!sub.is_empty()).then(|| view! { <p class="text-xs leading-[1.5] text-faint mt-0.5">{sub}</p> })}
                </div>
                {aside}
                {link.map(|(href, label)| view! {
                    <A href=href attr:class="h-11 -my-1 flex items-center gap-1 text-xs leading-[1.3] font-medium text-brand-text hover:underline">
                        {label}<ui::Svg html=ui::lucide(ui::lucide::CHEVRON_RIGHT, "size-3") />
                    </A>
                })}
            </div>
            {children()}
        </section>
    }
}

/// Figma "Big number": 32px bold value, 14px unit, 12px caption.
fn big_number(value: String, unit: &'static str, caption: String, class: &'static str) -> impl IntoView {
    view! {
        <p class=format!("flex items-baseline gap-2 whitespace-nowrap {class}")>
            <span class="text-[32px] leading-[1.2] font-bold tracking-[-0.32px] tabular-nums">{value}</span>
            <span class="text-sm leading-[1.5] text-muted">{unit}</span>
            {(!caption.is_empty()).then(|| view! { <span class="text-xs leading-[1.5] text-faint">{caption}</span> })}
        </p>
    }
}

/// Column chart (Figma "Column chart"): 34px tick gutter, grid, strong baseline, 4px-rounded bars, 2px empty stubs.
fn bars(b: &Value, height: f64, bar_width: &'static str) -> impl IntoView {
    let values: Vec<f64> = b["values"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
    let labels: Vec<(String, String)> = list(b, "labels").iter().map(|l| (l[0].as_str().unwrap_or("").to_string(), l[1].as_str().unwrap_or("").to_string())).collect();
    let ticks: Vec<String> = list(b, "ticks").iter().map(|t| t.as_str().unwrap_or("").to_string()).collect();
    let max = n(b, "max").max(1.0);
    let highlight = b["highlight"].as_u64().map(|x| x as usize);
    let cap = b["cap"].as_f64();
    let cap_label = s(b, "capLabel");
    let peak_on = b["peak"].as_bool().unwrap_or(false);
    let peak = values.iter().enumerate().fold((0, -1.0), |acc, (i, v)| if *v > acc.1 { (i, *v) } else { acc }).0;
    let pad = 10.0;
    let nt = ticks.len().max(2) as f64;
    view! {
        <div>
            <div class="relative" style=format!("height:{}px", height + pad)>
                {ticks.iter().enumerate().map(|(i, t)| {
                    let top = pad + i as f64 / (nt - 1.0) * height;
                    let line = if i == ticks.len() - 1 { "absolute left-[34px] right-0 h-px bg-line-strong" } else { "absolute left-[34px] right-0 h-px bg-line" };
                    view! {
                        <div>
                            <span class="absolute left-0 -translate-y-1/2 text-xs leading-[1.5] text-faint whitespace-nowrap" style=format!("top:{top}px")>{t.clone()}</span>
                            <div class=line style=format!("top:{top}px")></div>
                        </div>
                    }
                }).collect_view()}
                {cap.map(|c| view! {
                    <div class="absolute left-[34px] right-0 border-t border-dashed border-faint" style=format!("top:{}px", pad + height - (c / max).min(1.0) * height)>
                        {(!cap_label.is_empty()).then(|| view! { <span class="absolute -right-3 -top-[17px] text-xs leading-[1.3] text-faint whitespace-nowrap">{cap_label.clone()}</span> })}
                    </div>
                })}
                <div class="absolute left-[34px] right-0 bottom-0 flex items-end" style=format!("top:{pad}px")>
                    {values.iter().enumerate().map(|(i, v)| {
                        let v = *v;
                        let h = (v / max * 100.0).min(100.0);
                        let bar = if v > 0.0 { "bg-brand rounded-t-[4px]" } else { "bg-track" };
                        let style = if v > 0.0 { format!("width:{bar_width};height:{}%", h.max(3.0)) } else { format!("width:{bar_width};height:2px") };
                        view! {
                            <div class="flex-1 flex justify-center items-end h-full relative">
                                {(peak_on && i == peak && v > 0.0).then(|| view! {
                                    <span class="absolute text-xs leading-[1.3] font-semibold whitespace-nowrap" style=format!("bottom:calc({h}% + 2px)")>{format!("{} h", h1(v))}</span>
                                })}
                                <div class=bar title=format!("{} h", h1(v)) style=style></div>
                            </div>
                        }
                    }).collect_view()}
                </div>
            </div>
            <div class="flex ml-[34px] mt-2">
                {labels.into_iter().enumerate().map(|(i, (a, b))| view! {
                    <div class=if Some(i) == highlight { "flex-1 text-center text-xs leading-[1.1] text-brand-text" } else { "flex-1 text-center text-xs leading-[1.1] text-faint" }>
                        {a}{(!b.is_empty()).then(|| view! { <br />{b} })}
                    </div>
                }).collect_view()}
            </div>
        </div>
    }
}

/// Donut ring (kit.tsx Ring): 56px, 15% stroke, filled arc from 12 o'clock.
fn ring(pct: f64, color: &'static str, label: String) -> impl IntoView {
    let (size, stroke) = (56.0_f64, 56.0 * 0.15);
    let r = (size - stroke) / 2.0;
    let c = 2.0 * std::f64::consts::PI * r;
    let p = pct.clamp(0.0, 100.0);
    view! {
        <svg width="56" height="56" viewBox="0 0 56 56" class="shrink-0 -rotate-90" role="img" aria-label=label>
            <circle cx="28" cy="28" r=r.to_string() fill="none" stroke="#3B3B3B" stroke-width=stroke.to_string() />
            {(p > 0.0).then(|| view! { <circle cx="28" cy="28" r=r.to_string() fill="none" stroke=color stroke-width=stroke.to_string() stroke-dasharray=format!("{} {c}", p / 100.0 * c) /> })}
        </svg>
    }
}

fn task_stats(c: &Value, scope_label: &'static str, overdue_pct: bool) -> impl IntoView {
    let total = n(c, "total");
    let pct = |x: f64| if total > 0.0 { x / total * 100.0 } else { 0.0 };
    let open = n(c, "openTotal");
    let od = n(c, "overdue");
    let od_pct = if open > 0.0 { od / open * 100.0 } else { 0.0 };
    let stat = |title: &'static str, value: f64, p: f64, color: &'static str, caption: String| view! {
        <article class="flex rounded-xl border border-hover bg-surface-2 overflow-hidden min-h-[124px]">
            <div class="flex-1 min-w-0 p-4 flex flex-col gap-3">
                <h3 class="text-base leading-[1.4] font-semibold">{title}</h3>
                <div class="flex items-center gap-3">
                    {ring(p, color, caption.clone())}
                    <p class="text-xs leading-[1.5] text-muted min-w-0">{caption}</p>
                </div>
            </div>
            <div class="w-[117px] shrink-0 bg-surface border-l border-line grid place-items-center px-2">
                <span class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums whitespace-nowrap">{value as i64}</span>
            </div>
        </article>
    };
    view! {
        <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            {stat("To do", n(c, "todo"), pct(n(c, "todo")), "#1268DC", format!("{}% of {scope_label}", pct(n(c, "todo")).round()))}
            {stat("In progress", n(c, "inProgress"), pct(n(c, "inProgress")), "#1268DC", format!("{}% of {scope_label}", pct(n(c, "inProgress")).round()))}
            {stat("Done", n(c, "done"), pct(n(c, "done")), "#52E08A", format!("{}% of {scope_label}", pct(n(c, "done")).round()))}
            {stat("Overdue", od, od_pct, "#FF7A8A",
                if overdue_pct { format!("{}% of {} open tasks", od_pct.round(), open) } else { format!("{od} of {open} open tasks") })}
        </div>
    }
}

fn hours_today(h: Value, title: &'static str, sub: &'static str) -> impl IntoView {
    let (total, caption, b) = (s(&h, "total"), s(&h, "caption"), h["bars"].clone());
    view! {
        <Card title=title sub=sub class="h-full">
            {big_number(total, "h", caption, "mb-4")}
            <div class="pb-3">{bars(&b, 86.0, "50%")}</div>
        </Card>
    }
}

fn team_status(t: Value) -> impl IntoView {
    let (w, b, o, total) = (n(&t, "working"), n(&t, "onBreak"), n(&t, "offline"), n(&t, "total"));
    view! {
        <Card title="Team status" sub=s(&t, "sub") class="h-full">
            {big_number(format!("{w}"), "working now", format!("of {total} {}", if total == 1.0 { "person" } else { "people" }), "")}
            <div class="flex gap-0.5 h-3.5 mt-4">
                {(total == 0.0).then(|| view! { <div class=format!("flex-1 rounded-[3px] {OFF}")></div> })}
                {[(w, "bg-delivered"), (b, "bg-warning"), (o, OFF)].into_iter().filter(|x| x.0 > 0.0).map(|(k, c)| view! {
                    <div class=format!("rounded-[3px] {c}") style=format!("flex-grow:{k};flex-basis:0")></div>
                }).collect_view()}
            </div>
            <div class="grid grid-cols-3 gap-6 mt-4">
                {[("Working", w, "bg-delivered"), ("On break", b, "bg-warning"), ("Offline", o, OFF)].into_iter().map(|(l, k, c)| view! {
                    <div class="space-y-1">
                        <p class="text-xs leading-[1.5] text-muted flex items-center gap-1.5"><span class=format!("size-2 rounded-full {c}")></span>{l}</p>
                        <p class="text-xl leading-[1.3] font-semibold tabular-nums">{k}</p>
                    </div>
                }).collect_view()}
            </div>
        </Card>
    }
}

fn meter(label: &'static str, value: String, pct: f64, color: &'static str, caption: String) -> impl IntoView {
    view! {
        <div>
            <p class="flex items-baseline justify-between gap-2"><span class="text-xs leading-[1.5] text-muted">{label}</span><span class="text-base leading-[1.4] font-semibold">{value}</span></p>
            <div class="h-1.5 rounded-full bg-track mt-1.5 overflow-hidden"><div class=format!("h-full rounded-full {color}") style=format!("width:{}%", pct.min(100.0))></div></div>
            <div class="text-xs leading-[1.5] text-faint mt-1.5">{caption}</div>
        </div>
    }
}

fn period_summary(p: Value) -> impl IntoView {
    let p = &p;
    let (sub, logged, lp, lc, bill, bp, bc) = (s(p, "sub"), s(p, "logged"), n(p, "loggedPct"), s(p, "loggedCaption"), s(p, "billable"), n(p, "billablePct"), s(p, "billableCaption"));
    let (ap, wp, appr, wait, total) = (n(p, "approvedPct"), n(p, "waitingPct"), n(p, "approved"), n(p, "waiting"), n(p, "total"));
    view! {
        <Card title="Period summary" sub=sub class="h-full">
            <div class="space-y-4">
                {meter("Hours logged", logged, lp, "bg-brand", lc)}
                {meter("Billable", bill, bp, "bg-delivered", bc)}
                <div>
                    <p class="flex items-baseline justify-between gap-2"><span class="text-xs leading-[1.5] text-muted">"Timesheets"</span>
                        <span class="text-base leading-[1.4] font-semibold">{format!("{appr} of {total} approved")}</span></p>
                    <div class="flex gap-0.5 h-1.5 mt-1.5 rounded-full overflow-hidden bg-track">
                        {(ap > 0.0).then(|| view! { <div class="bg-delivered rounded-full" style=format!("width:{ap}%")></div> })}
                        {(wp > 0.0).then(|| view! { <div class="bg-warning rounded-full" style=format!("width:{wp}%")></div> })}
                    </div>
                    <p class="text-xs leading-[1.5] text-muted mt-1.5 flex gap-3">
                        <span class="flex items-center gap-1.5"><span class="size-2 rounded-full bg-delivered"></span>{format!("{appr} approved")}</span>
                        <span class="flex items-center gap-1.5"><span class="size-2 rounded-full bg-warning"></span>{format!("{wait} waiting")}</span>
                    </p>
                </div>
            </div>
        </Card>
    }
}

fn board_health(items: Vec<Value>, sub: String) -> impl IntoView {
    view! {
        <Card title="Project health" sub=sub link=("/projects", "Projects") class="h-full">
            <ul class="space-y-4">
                {items.is_empty().then(|| view! { <li class="text-sm text-muted">"No projects yet."</li> })}
                {items.into_iter().map(|b| { let (name, line) = (s(&b, "name"), s(&b, "line")); view! {
                    <li class="flex items-center gap-3">
                        <span class="size-2.5 rounded-full shrink-0" style=format!("background:{}", s(&b, "color"))></span>
                        <A href=format!("/boards/{}", s(&b, "id")) attr:class="flex-1 min-w-0 hover:text-brand-text">
                            <span class="block text-sm leading-[1.5] font-semibold truncate">{name}</span>
                            <span class="block text-xs leading-[1.5] text-faint truncate mt-0.5">{line}</span>
                        </A>
                        <span class="flex items-center gap-2 shrink-0">
                            <span class="w-[100px] h-1.5 rounded-full bg-track overflow-hidden"><span class="block h-full rounded-full bg-brand" style=format!("width:{}%", n(&b, "pct"))></span></span>
                            <span class="block w-[34px] text-right text-xs leading-[1.3] font-medium tabular-nums">{format!("{}%", n(&b, "pct"))}</span>
                        </span>
                        <span class="w-[76px] flex justify-end shrink-0"><span class=format!("{} text-xs", s(&b, "cls"))>{s(&b, "label")}</span></span>
                    </li>
                }}).collect_view()}
            </ul>
        </Card>
    }
}

fn workload(items: Vec<Value>, sub: String) -> impl IntoView {
    view! {
        <Card title="Workload" sub=sub link=("/timesheet?tab=team", "Timesheet") class="h-full">
            <ul class="space-y-4">
                {items.into_iter().map(|w| view! {
                    <li class="flex items-center gap-3">
                        <Avatar name=s(&w, "name") size=24 />
                        <span class="w-[110px] truncate text-xs leading-[1.5] text-muted">{s(&w, "name")}</span>
                        <span class="flex-1 h-2.5 rounded-[4px] bg-track overflow-hidden"><span class="block h-full rounded-[4px] bg-brand" style=format!("width:{}%", n(&w, "pct").min(100.0))></span></span>
                        <span class="block w-[84px] text-right text-xs leading-[1.3] font-medium tabular-nums">{s(&w, "line")}</span>
                        <span class="block w-[34px] text-right text-xs leading-[1.2] text-faint tabular-nums">{s(&w, "pctLabel")}</span>
                    </li>
                }).collect_view()}
            </ul>
        </Card>
    }
}

/// PRIORITY_STYLE (src/lib/constants.ts).
fn priority_tone(p: &str) -> &'static str {
    match p {
        "LOW" => "bg-new-bg text-muted",
        "HIGH" => "bg-warning-bg text-warning",
        "URGENT" => "bg-delayed-bg text-delayed",
        _ => "bg-progress-bg text-progress",
    }
}

fn my_work(w: &Value, reload: Callback<()>) -> impl IntoView {
    let groups = [("Overdue", list(w, "overdue"), true), ("Today", list(w, "today"), false), ("This week", list(w, "thisWeek"), false)];
    let total: usize = groups.iter().map(|g| g.1.len()).sum();
    view! {
        <Card title="My work">
            {(total == 0).then(|| view! { <p class="text-sm leading-[1.5] text-muted">"Nothing due this week. Tasks assigned to you with a due date show up here."</p> })}
            <div class="flex flex-col gap-4">
                {groups.into_iter().filter(|g| !g.1.is_empty()).map(|(label, tasks, od)| view! {
                    <div>
                        <p class=if od { "text-xs leading-[1.3] font-semibold pb-1 text-delayed" } else { "text-xs leading-[1.3] font-semibold pb-1 text-muted" }>{format!("{label} · {}", tasks.len())}</p>
                        <ul>
                            {tasks.into_iter().map(|t| { let (title, color, sub) = (s(&t, "title"), s(&t, "boardColor"), format!("{} · {}", s(&t, "boardName"), s(&t, "columnName"))); view! {
                                <li class="flex items-center gap-3 py-3 border-t border-line first:border-t-0">
                                    <TimerButton task_id=s(&t, "id") running=t["running"].as_bool().unwrap_or(false) changed=reload />
                                    <A href=format!("/boards/{}?task={}", s(&t, "boardId"), s(&t, "id")) attr:class="flex-1 min-w-0 hover:text-brand-text">
                                        <span class="block text-sm leading-[1.5] font-semibold truncate">{title}</span>
                                        <span class="flex items-center gap-1.5 text-xs leading-[1.5] text-faint truncate mt-0.5">
                                            <span class="size-2 rounded-full shrink-0" style=format!("background:{color}")></span>
                                            {sub}
                                        </span>
                                    </A>
                                    <span class=format!("tag text-xs {}", priority_tone(&s(&t, "priority")))>{s(&t, "priority").to_lowercase()}</span>
                                    <span class=if od { "block min-w-10 text-right text-xs leading-[1.5] text-delayed" } else { "block min-w-10 text-right text-xs leading-[1.5] text-muted" }>{s(&t, "due")}</span>
                                </li>
                            }}).collect_view()}
                        </ul>
                    </div>
                }).collect_view()}
            </div>
        </Card>
    }
}

fn up_next(items: Vec<Value>, reload: Callback<()>) -> impl IntoView {
    view! {
        <Card title="Up next" sub="Your open tasks by due date" link=("/projects", "Projects") class="h-full">
            <ul class="space-y-4">
                {items.is_empty().then(|| view! { <li class="text-sm text-muted">"No open tasks assigned to you."</li> })}
                {items.into_iter().map(|t| { let (title, sub) = (s(&t, "title"), format!("{} · {}", s(&t, "boardName"), s(&t, "columnName"))); view! {
                    <li class="flex items-center gap-3">
                        <TimerButton task_id=s(&t, "id") running=t["running"].as_bool().unwrap_or(false) changed=reload row=true />
                        <A href=format!("/boards/{}?task={}", s(&t, "boardId"), s(&t, "id")) attr:class="flex-1 min-w-0 hover:text-brand-text">
                            <span class="block text-sm leading-[1.5] font-semibold truncate">{title}</span>
                            <span class="block text-xs leading-[1.5] text-faint truncate mt-0.5">{sub}</span>
                        </A>
                        <span class=if t["soon"].as_bool().unwrap_or(false) { "text-xs leading-[1.3] font-medium whitespace-nowrap text-warning" } else { "text-xs leading-[1.3] font-medium whitespace-nowrap text-muted" }>{s(&t, "due")}</span>
                    </li>
                }}).collect_view()}
            </ul>
        </Card>
    }
}

fn attention(items: Vec<Value>) -> impl IntoView {
    let count = items.len();
    view! {
        <Card title="Needs your attention" sub=format!("{count} item{}", if count == 1 { "" } else { "s" })>
            <ul class="divide-y divide-line">
                {(count == 0).then(|| view! { <li class="text-sm text-muted">"You're all caught up."</li> })}
                {items.into_iter().map(|a| {
                    let href = s(&a, "href");
                    let action = s(&a, "action");
                    let btn = if a["primary"].as_bool().unwrap_or(false) { "btn-primary btn-sm shrink-0" } else { "btn-secondary btn-sm shrink-0" };
                    view! {
                        <li class="flex items-center gap-3 py-3 first:pt-0 last:pb-0" data-kind=s(&a, "kind")>
                            <span class=format!("size-8 rounded-lg grid place-items-center shrink-0 {}", s(&a, "tile"))>
                                <img src=s(&a, "icon") alt="" aria-hidden="true" width="16" height="16" class="size-4" />
                            </span>
                            <span class="flex-1 min-w-0">
                                <span class="block text-sm leading-[1.5] font-semibold">{s(&a, "title")}</span>
                                <span class="block text-xs leading-[1.5] text-faint mt-0.5">{s(&a, "subtitle")}</span>
                            </span>
                            {(!href.is_empty() && !action.is_empty()).then(|| view! { <A href=href attr:class=btn>{action}</A> })}
                        </li>
                    }
                }).collect_view()}
            </ul>
        </Card>
    }
}

fn team_now(items: Vec<Value>, sub: String, now: RwSignal<f64>) -> impl IntoView {
    view! {
        <Card title="Team right now" sub=sub link=("/team", "People")>
            <ul class="space-y-4">
                {items.is_empty().then(|| view! { <li class="text-sm text-muted">"Nobody is assigned to you yet."</li> })}
                {items.into_iter().map(|t| {
                    let status = s(&t, "status");
                    let dot = match status.as_str() { "working" => "bg-delivered", "break" => "bg-warning", _ => OFF };
                    let since = ui::ms(&s(&t, "since"));
                    view! {
                        <li class="flex items-center gap-3" data-status=status.clone()>
                            <Avatar name=s(&t, "name") size=32 />
                            <span class="flex-1 min-w-0">
                                <span class="block text-sm leading-[1.5] font-semibold truncate">{s(&t, "name")}</span>
                                <span class="block text-xs leading-[1.5] text-faint truncate mt-0.5">{s(&t, "line")}</span>
                            </span>
                            <span class="flex items-center gap-1.5 text-xs leading-[1.3] font-medium tabular-nums shrink-0">
                                <span class=format!("size-2 rounded-full {dot}")></span>
                                {match status.as_str() {
                                    "working" => view! { <span class="text-brand-text" role="timer">{move || ui::fmt_duration(((now.get() - since) / 1000.0) as i64, true)}</span> }.into_any(),
                                    "break" => view! { <span class="text-muted">{s(&t, "ago")}</span> }.into_any(),
                                    _ => view! { <span class="text-faint">"—"</span> }.into_any(),
                                }}
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </Card>
    }
}

fn page_header(o: &Value, export: Option<String>) -> impl IntoView {
    view! {
        <div class="flex flex-wrap items-end gap-3">
            <div class="mr-auto">
                <h1 class="h1">{s(o, "title")}</h1>
                <p class="text-sm leading-[1.5] text-muted mt-1">{s(o, "sub")}</p>
            </div>
            {export.map(|href| view! { <a href=href class="btn-secondary btn-sm" rel="external" download="">"Export"</a> })}
        </div>
    }
}

fn manager_view(o: Value, reload: Callback<()>, now: RwSignal<f64>) -> AnyView {
    let admin = s(&o, "scope") == "all";
    let (ts, ht, tc, pd, sm) = (o["teamStatus"].clone(), o["hoursToday"].clone(), o["taskCounts"].clone(), o["perDay"].clone(), o["summary"].clone());
    let (pd_sub, pd_bars) = (s(&pd, "sub"), pd["bars"].clone());
    let (health, hsub, wl, wsub, mw, att) = (list(&o, "boardHealth"), s(&o, "healthSub"), list(&o, "workload"), s(&o, "workloadSub"), o["myWork"].clone(), list(&o, "attention"));
    let (tn, tnsub) = (list(&o, "teamNow"), s(&o, "teamNowSub"));
    let att2 = att.clone();
    view! {
        <div class="page space-y-8">
            {page_header(&o, Some(s(&o, "exportHref")))}
            {admin.then(|| attention(att))}
            <Section title="Today" sub=s(&o, "todaySub") collapsible=admin>
                <div class="grid lg:grid-cols-2 gap-4 row-stretch">
                    {team_status(ts)}
                    {hours_today(ht, "Hours today", "Logged so far, by hour")}
                </div>
            </Section>
            <Section title="Tasks" sub=s(&o, "tasksSub") collapsible=admin>
                {task_stats(&tc, "all tasks", admin)}
            </Section>
            <div class="space-y-4">
                <Section title="Last pay period" sub=s(&o, "lastSub") collapsible=admin>
                    <div class="grid lg:grid-cols-3 gap-4 row-stretch">
                        <Card title="Hours per day" sub=pd_sub class="h-full lg:col-span-2"
                            aside=view! { <A href="/timesheet?tab=reports" attr:class="btn-tonal btn-sm shrink-0">"Open reports"</A> }.into_any()>
                            {bars(&pd_bars, 156.0, "48%")}
                        </Card>
                        {period_summary(sm)}
                    </div>
                </Section>
                <div class="grid lg:grid-cols-2 gap-4 row-stretch">
                    {board_health(health, hsub)}
                    {workload(wl, wsub)}
                </div>
                <div class="grid lg:grid-cols-3 gap-4 row-stretch">
                    <div class="lg:col-span-2">{my_work(&mw, reload)}</div>
                    <div class="space-y-4">
                        {(!admin).then(|| attention(att2))}
                        {team_now(tn, tnsub, now)}
                    </div>
                </div>
            </div>
        </div>
    }.into_any()
}

fn member_view(o: Value, reload: Callback<()>) -> AnyView {
    let tp = o["thisPeriod"].clone();
    let lp = o["lastPeriod"].clone();
    let (ht, tc, health, un, att, time_sub, tasks_sub) = (o["hoursToday"].clone(), o["taskCounts"].clone(), list(&o, "boardHealth"), list(&o, "upNext"), list(&o, "attention"), s(&o, "timeSub"), s(&o, "tasksSub"));
    view! {
        <div class="page space-y-8">
            {page_header(&o, None)}
            <Section title="My time" sub=time_sub>
                <div class="grid lg:grid-cols-3 gap-4 row-stretch">
                    <Card title="This pay period" sub=s(&tp, "sub") class="h-full" aside=view! { <span class="tag-new text-xs">{s(&tp, "week")}</span> }.into_any()>
                        {big_number(s(&tp, "value"), "h", "of 80 h".into(), "")}
                        <div class="h-2 rounded-full bg-track mt-4 mb-4 overflow-hidden"><div class="h-full rounded-full bg-brand" style=format!("width:{}%", n(&tp, "fill"))></div></div>
                        {bars(&tp["bars"], 64.0, "50%")}
                    </Card>
                    {hours_today(ht, "Today", "Logged so far, by hour")}
                    <Card title="Last pay period" sub=s(&lp, "sub") class="h-full" aside=view! { <span class=format!("{} text-xs", s(&lp, "cls"))>{s(&lp, "label")}</span> }.into_any()>
                        {big_number(s(&lp, "value"), "h", s(&lp, "caption"), "")}
                        <div class="flex gap-0.5 h-3.5 mt-4 rounded-[3px] bg-track overflow-hidden" role="meter" aria-label="Hours logged of 80 h"
                            aria-valuemin="0" aria-valuemax="80" aria-valuenow=n(&lp, "hours").to_string()>
                            {(n(&lp, "billFill") > 0.0).then(|| view! { <div class="bg-delivered rounded-[3px]" style=format!("width:{}%", n(&lp, "billFill"))></div> })}
                            {(n(&lp, "nonFill") > 0.0).then(|| view! { <div class=format!("{OFF} rounded-[3px]") style=format!("width:{}%", n(&lp, "nonFill"))></div> })}
                        </div>
                        <div class="flex gap-6 mt-4 text-xs leading-[1.5]">
                            <div class="space-y-1"><p class="text-muted flex items-center gap-1.5"><span class="size-2 rounded-full bg-delivered"></span>"Billable"</p><p class="font-medium">{s(&lp, "billLine")}</p></div>
                            <div class="space-y-1"><p class="text-muted flex items-center gap-1.5"><span class=format!("size-2 rounded-full {OFF}")></span>"Non-billable"</p><p class="font-medium">{s(&lp, "nonLine")}</p></div>
                        </div>
                        <p class="text-xs leading-[1.5] text-faint mt-4">{s(&lp, "note")}</p>
                        {lp["href"].as_str().map(|h| view! { <A href=h.to_string() attr:class="inline-block mt-2 text-xs font-medium text-brand-text hover:underline underline-offset-4">"Open timesheet"</A> })}
                    </Card>
                </div>
            </Section>
            <Section title="My tasks" sub=tasks_sub>
                <div class="space-y-4">
                    {task_stats(&tc, "your tasks", false)}
                    <div class="grid lg:grid-cols-2 gap-4 row-stretch">
                        {board_health(health, "Projects you're on".into())}
                        {up_next(un, reload)}
                    </div>
                    {attention(att)}
                </div>
            </Section>
        </div>
    }.into_any()
}

#[component]
pub fn Overview() -> impl IntoView {
    let data = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let load = move || api::load::<Value>("/api/overview", move |r| match r {
            Ok(o) => { error.try_set(None); data.try_set(Some(o)); }
            Err(e) if e.signed_out() => {}
            Err(e) => { error.try_set(Some(e.error)); }
        });
    load();
    let reload = Callback::new(move |_| load());
    let now = RwSignal::new(js_sys::Date::now());
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(js_sys::Date::now()); }, std::time::Duration::from_secs(1)) {
        on_cleanup(move || h.clear());
    }
    if let Ok(h) = set_interval_with_handle(load, std::time::Duration::from_secs(30)) {
        on_cleanup(move || h.clear());
    }
    document().set_title("Overview");
    // Collapsed sections stay collapsed across the 30-second refresh.
    provide_context(Collapsed(RwSignal::new(vec![])));
    // A failed refresh keeps the dashboard on screen; only a failed first load shows the error, with Try again.
    move || match (data.get(), error.get()) {
        (None, Some(e)) => view! { <div class="page">{crate::ui::load_error(e, Callback::new(move |_| { error.set(None); load(); }))}</div> }.into_any(),
        (None, None) => view! { <crate::ui::SkelPage kind="cards" /> }.into_any(),
        // Phones: Figma Mobile Screens → Today (mobile_today.rs); tablets and up: the full dashboard.
        (Some(o), _) => view! {
            <crate::mobile_today::TodayPhone o=o.clone() />
            <div class="hidden md:block">{if s(&o, "scope") == "me" { member_view(o, reload) } else { manager_view(o, reload, now) }}</div>
        }.into_any(),
    }
}

/// /dashboard/reports moved to Times → Reports; old links keep working (range and board carry over).
#[component]
pub fn ReportsRedirect() -> impl IntoView {
    let q = use_query_map().get_untracked();
    let mut url = "/timesheet?tab=reports".to_string();
    for k in ["range", "board"] {
        if let Some(v) = q.get(k).filter(|v| !v.is_empty()) {
            url.push_str(&format!("&{k}={}", js_sys::encode_uri_component(&v)));
        }
    }
    let navigate = use_navigate();
    Effect::new(move || navigate(&url, leptos_router::NavigateOptions { replace: true, ..Default::default() }));
}
