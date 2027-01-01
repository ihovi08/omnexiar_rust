//! Phone layout of /dashboard (below md), from src/components/mobile/today/TodayPhone.tsx and TodayClient.tsx:
//! Figma Mobile Screens → Today (owner/manager 2562:1416, member 2562:2584, timer stopped 2564:2155, no projects
//! 2564:3892). Same overview data as the desktop dashboard (/api/overview) plus /api/mobile/today for the timer card,
//! hours today, Up next and My time. Tablets and desktop never render it (md:hidden).
use crate::mobile_shell::{sheet_btn, stop_timer, timer_changed, ConfirmSheet};
use crate::{api, ui, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

/// Figma phone card: Graphite fill, border/default, 16px radius, 16px padding.
const CARD: &str = "w-full rounded-2xl border border-line bg-surface p-4";
const PLAY_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-5"><path d="M8 5.14v13.72a1 1 0 0 0 1.52.85l11.1-6.86a1 1 0 0 0 0-1.7L9.52 4.29A1 1 0 0 0 8 5.14Z"/></svg>"#;
const SQUARE_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-4"><rect x="3" y="3" width="18" height="18" rx="2"/></svg>"#;

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn n(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }
fn list(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }
fn pct(a: f64, b: f64) -> f64 { if b > 0.0 { (a / b * 100.0).round() } else { 0.0 } }

/// Figma durations on Today read "h:mm" ("4:54 of 8:00 today").
fn hm(sec: f64) -> String {
    let s = sec.max(0.0) as i64;
    format!("{}:{:02}", s / 3600, (s % 3600) / 60)
}
fn d_mmm(ymd: &str) -> String { ui::d_mmm(&format!("{ymd}T00:00:00")) }
fn weekday(ymd: &str) -> String {
    let d = ui::date(&format!("{ymd}T00:00:00"));
    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][d.get_day() as usize % 7].to_string()
}

fn card_header(title: &'static str, link: Option<(&'static str, &'static str)>) -> impl IntoView {
    view! {
        <div class="flex items-center gap-2 min-h-11">
            <h2 class="flex-1 min-w-0 text-[17px] leading-[1.4] font-semibold truncate">{title}</h2>
            {link.map(|(href, label)| view! { <a href=href class="min-h-11 flex items-center text-[13px] leading-[1.3] font-semibold text-brand-text">{label}</a> })}
        </div>
    }
}

fn progress(value: f64) -> impl IntoView {
    let v = value.clamp(0.0, 100.0);
    view! {
        <div class="h-1.5 w-full rounded-[3px] bg-track overflow-hidden" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow=v.round().to_string()>
            <div class="h-full rounded-[3px] bg-brand" style=format!("width:{v}%")></div>
        </div>
    }
}

/// Column chart with tap-to-read (TodayClient TapBars): (label, seconds, title).
fn tap_bars(bars: Vec<(String, f64, String)>, height: f64, max: f64, highlight: Option<usize>, hint: Option<&'static str>) -> impl IntoView {
    let sel = RwSignal::new(None::<usize>);
    let top = bars.iter().map(|b| b.1).fold(max.max(1.0), f64::max);
    let bars2 = bars.clone();
    view! {
        <div class="flex flex-col gap-3">
            <div class="flex gap-1.5" style=format!("height:{height}px")>
                {bars.into_iter().enumerate().map(|(i, (label, sec, title))| {
                    let on = move || sel.get() == Some(i) || (sel.get().is_none() && highlight == Some(i));
                    let bar_h = if sec > 0.0 { format!("height:{}%", (sec / top * 100.0).clamp(4.0, 100.0)) } else { "height:2px".to_string() };
                    view! {
                        <button type="button" aria-label=format!("{title} · {}", hm(sec)) aria-pressed=move || (sel.get() == Some(i)).to_string()
                            on:click=move |_| sel.update(|x| *x = if *x == Some(i) { None } else { Some(i) })
                            class="flex-1 min-w-0 flex flex-col justify-end items-stretch gap-1 h-full">
                            <span class="flex-1 flex items-end">
                                <span class=move || if sec <= 0.0 { "w-full rounded-sm bg-track" } else if on() { "w-full rounded-t-[4px] bg-brand-soft" } else { "w-full rounded-t-[4px] bg-brand" }
                                    style=bar_h></span>
                            </span>
                            <span class=if highlight == Some(i) { "text-[13px] leading-[1.5] text-center text-fg font-semibold" } else { "text-[13px] leading-[1.5] text-center text-muted" }>{label}</span>
                        </button>
                    }
                }).collect_view()}
            </div>
            {hint.map(|h| view! {
                <p class="text-[13px] leading-[1.5] text-muted" aria-live="polite">
                    {move || match sel.get() { Some(i) => format!("{} · {}", bars2[i].2, hm(bars2[i].1)), None => h.to_string() }}
                </p>
            })}
        </div>
    }
}

/// A Today section (Today · Tasks · Last pay period) with a collapse chevron.
fn phone_section(title: &'static str, caption: String, body: AnyView) -> impl IntoView {
    let open = RwSignal::new(true);
    view! {
        <section class="w-full flex flex-col gap-4" aria-label=title>
            <div class="flex items-center gap-2 min-h-11">
                <h2 class="text-[17px] leading-[1.4] font-semibold whitespace-nowrap">{title}</h2>
                <p class="flex-1 min-w-0 text-[13px] leading-[1.5] text-muted truncate text-right">{caption}</p>
                <button type="button" on:click=move |_| open.update(|o| *o = !*o) aria-expanded=move || open.get().to_string()
                    aria-label=move || format!("{} {title}", if open.get() { "Collapse" } else { "Expand" })
                    class="size-11 shrink-0 grid place-items-center text-subtle -mr-2.5">
                    <img src="/brand/icons/caret-down-fill.svg" alt="" aria-hidden="true" width="20" height="20"
                        class=move || if open.get() { "size-5 transition-transform" } else { "size-5 transition-transform -rotate-90" } />
                </button>
            </div>
            <div hidden=move || !open.get() class="flex flex-col gap-4">{body}</div>
        </section>
    }
}

fn start_task(id: String, title: String, toasts: ui::Toasts) {
    spawn_local(async move {
        match api::post::<Value, _>(&format!("/api/tasks/{id}/timer/start"), &json!({})).await {
            Ok(_) => toasts.success(format!("Timer started · {title}")),
            Err(e) if e.signed_out() => {}
            Err(e) => toasts.error(e.error),
        }
        timer_changed();
    });
}

#[component]
pub fn TodayPhone(o: Value) -> impl IntoView {
    let toasts = ui::toasts();
    let t = RwSignal::new(None::<Value>);
    let load = move || api::load::<Value>("/api/mobile/today", move |r| if let Ok(v) = r { t.try_set(Some(v)); });
    load();
    let ev = window_event_listener(leptos::ev::Custom::<web_sys::Event>::new("omx:timer"), move |_| load());
    on_cleanup(move || ev.remove());
    let scope = s(&o, "scope");
    let team = scope != "me";
    let admin = scope == "all";
    let no_boards = list(&o, "boardHealth").is_empty() && n(&o["taskCounts"], "total") == 0.0;
    let attention = list(&o, "attention");
    let o2 = o.clone();
    view! {
        <div class="md:hidden w-full px-4 pt-4 pb-6 flex flex-col gap-4 items-stretch">
            {move || t.get().map(|t| view! { <TimerCard t=t.clone() /> })}
            {move || (!no_boards).then(|| t.get().map(|t| hours_today_mine(&t))).flatten()}
            {(!attention.is_empty()).then(|| attention_card(attention.clone()))}
            <section class=CARD aria-label="Up next">
                {card_header("Up next", None)}
                {move || t.get().map(|t| {
                    let next = list(&t, "next");
                    if next.is_empty() {
                        view! { <p class="text-[15px] leading-[1.5] text-muted">"Nothing assigned to you — enjoy the quiet."</p> }.into_any()
                    } else {
                        view! {
                            <ul class="flex flex-col">
                                {next.into_iter().map(|x| {
                                    let (id, title) = (s(&x, "id"), s(&x, "title"));
                                    let (id2, title2) = (id.clone(), title.clone());
                                    let overdue = x["overdue"].as_bool().unwrap_or(false);
                                    view! {
                                        <li class="flex items-center gap-2 py-2">
                                            <button type="button" aria-label=format!("Start timer on {title}") on:click=move |_| start_task(id2.clone(), title2.clone(), toasts)
                                                class="group size-11 shrink-0 grid place-items-center">
                                                <span class="size-9 rounded-full bg-brand-subtle text-brand-text grid place-items-center group-active:bg-hover" inner_html=PLAY_FILL></span>
                                            </button>
                                            <a href=format!("/boards/{}?task={id}", s(&x, "boardId")) class="flex-1 min-w-0 flex flex-col gap-0.5">
                                                <span class="text-[15px] leading-[1.5] font-semibold truncate">{title.clone()}</span>
                                                <span class="text-[13px] leading-[1.5] text-muted truncate">{s(&x, "board")}</span>
                                            </a>
                                            {x["due"].as_str().map(|d| view! {
                                                <span class=if overdue { "text-[13px] leading-[1.3] font-medium whitespace-nowrap text-delayed" } else { "text-[13px] leading-[1.3] font-medium whitespace-nowrap text-muted" }>{d_mmm(d)}</span>
                                            })}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }
                })}
            </section>
            {if no_boards { team.then(no_projects).into_any() } else {
                let o = o2.clone();
                view! {
                    {my_work(&o["myWork"])}
                    {move || t.get().map(|t| my_time(&t["myTime"]))}
                    {task_tiles(&o["taskCounts"], !team)}
                    {team.then(|| team_sections(&o, admin))}
                }.into_any()
            }}
        </div>
    }
}

/// Figma Timer card: running (big elapsed, task, Stop) or stopped (Resume the last task).
#[component]
fn TimerCard(t: Value) -> impl IntoView {
    let toasts = ui::toasts();
    let running = t["running"].clone();
    if running.is_null() {
        let last = t["lastTask"].clone();
        return view! {
            <section class=format!("{CARD} flex flex-col gap-2") aria-label="Timer">
                <p class="text-[17px] leading-[1.4] font-semibold">"No timer running"</p>
                {if last.is_null() {
                    view! { <p class="text-[13px] leading-[1.5] text-muted">"Start a timer from any task below."</p> }.into_any()
                } else {
                    let (id, title) = (s(&last, "id"), s(&last, "title"));
                    view! {
                        <div class="pb-2 min-w-0">
                            <p class="text-[13px] leading-[1.5] text-muted truncate">"Pick up where you left off: "<span class="text-fg font-medium">{title.clone()}</span>{format!(" · {}", s(&last, "board"))}</p>
                        </div>
                        <button type="button" class=sheet_btn("primary") on:click=move |_| start_task(id.clone(), title.clone(), toasts)>
                            <span inner_html=PLAY_FILL></span>"Resume timer"
                        </button>
                    }.into_any()
                }}
            </section>
        }.into_any();
    }
    let started = ui::ms(running["startedAt"].as_str().unwrap_or_default()) / 1000.0;
    let now = RwSignal::new(js_sys::Date::now() / 1000.0);
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(js_sys::Date::now() / 1000.0); }, std::time::Duration::from_secs(1)) { on_cleanup(move || h.clear()); }
    let elapsed = move || (now.get() - started).max(0.0) as i64;
    let ask = RwSignal::new(false);
    let task = running["task"].clone();
    view! {
        <section class="w-full rounded-2xl border border-selected bg-brand-subtle p-4 flex flex-col gap-2" aria-label="Running timer">
            <p class="text-[13px] leading-[1.3] font-semibold text-brand-text">"Timer running"</p>
            <p class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums text-brand-text" aria-live="off">
                {move || { let s = ui::fmt_duration(elapsed(), true); if s.starts_with('0') && s.as_bytes().get(2) == Some(&b':') { s[1..].to_string() } else { s } }}
            </p>
            {if task.is_null() {
                view! { <p class="pt-1 pb-2 text-[17px] leading-[1.4] font-semibold">"Untitled"</p> }.into_any()
            } else {
                view! {
                    <a href=format!("/boards/{}?task={}", s(&task, "boardId"), s(&task, "id")) class="pt-1 pb-2 min-w-0">
                        <p class="text-[17px] leading-[1.4] font-semibold truncate">{s(&task, "title")}</p>
                        <p class="text-[13px] leading-[1.5] text-muted truncate">{s(&task, "board")}</p>
                    </a>
                }.into_any()
            }}
            <button type="button" class=sheet_btn("primary") on:click=move |_| { if elapsed() > 8 * 3600 { ask.set(true) } else { stop_timer(None, elapsed(), toasts) } }>
                <span inner_html=SQUARE_FILL></span>"Stop timer"
            </button>
        </section>
        <Show when=move || ask.get()>
            {
                let hhmm = { let d = js_sys::Date::new_0(); format!("{:02}:{:02}", d.get_hours(), d.get_minutes()) };
                view! {
                    <ConfirmSheet title="Did you forget to stop the timer?"
                        body=format!("It has been running for {}. When did you actually stop working? (24-hour time today, or leave as now)", ui::fmt_duration(elapsed(), false))
                        confirm_label="Stop timer" field=("HH:MM".to_string(), hhmm, true)
                        on_confirm=Callback::new(move |v: String| { ask.set(false); stop_timer(crate::mobile_shell::today_at(&v), elapsed(), toasts) })
                        on_cancel=Callback::new(move |_| ask.set(false)) />
                }
            }
        </Show>
    }.into_any()
}

fn hours_today_mine(t: &Value) -> impl IntoView {
    let sec = n(t, "todaySec");
    let leave = t["leave"].clone();
    let value = if leave.is_null() { pct(sec, 8.0 * 3600.0) } else { 100.0 };
    view! {
        <section class=format!("{CARD} flex flex-col gap-2.5") aria-label="Hours today">
            {if leave.is_null() {
                view! { <p class="flex items-baseline gap-1.5 whitespace-nowrap"><span class="text-xl leading-[1.3] font-semibold tabular-nums">{hm(sec)}</span><span class="text-[13px] leading-[1.5] text-muted">"of 8:00 today"</span></p> }.into_any()
            } else {
                let back = s(&leave, "backOn");
                view! { <p class="text-[15px] leading-[1.5]"><b>{s(&leave, "label")}</b>" "<span class="text-muted text-[13px]">{format!("· back {} {}", weekday(&back), d_mmm(&back))}</span></p> }.into_any()
            }}
            {progress(value)}
        </section>
    }
}

fn attention_card(items: Vec<Value>) -> impl IntoView {
    let count = items.len();
    view! {
        <section class=format!("{CARD} py-2") aria-label="Needs your attention">
            <div class="flex items-center gap-2 min-h-11">
                <h2 class="flex-1 text-[17px] leading-[1.4] font-semibold">"Needs your attention"</h2>
                <span class="tag-warning text-[13px] leading-[1.3] font-medium">{format!("{count} {}", if count == 1 { "item" } else { "items" })}</span>
            </div>
            <ul>
                {items.into_iter().map(|a| {
                    let href = s(&a, "href");
                    let inner = view! {
                        <span class="size-9 rounded-full bg-surface-2 grid place-items-center shrink-0">
                            <img src=s(&a, "icon") alt="" aria-hidden="true" width="20" height="20" class="size-5" />
                        </span>
                        <span class="flex-1 min-w-0 flex flex-col gap-0.5">
                            <span class="text-[15px] leading-[1.5] font-semibold">{s(&a, "title")}</span>
                            <span class="text-[13px] leading-[1.5] text-muted">{s(&a, "subtitle")}</span>
                        </span>
                        {(!href.is_empty()).then(|| view! { <span class="text-subtle shrink-0" inner_html=ui::lucide(ui::lucide::CHEVRON_RIGHT, "size-4")></span> })}
                    };
                    view! {
                        <li>
                            {if href.is_empty() { view! { <div class="flex items-center gap-3 py-3">{inner}</div> }.into_any() }
                             else { view! { <a href=href class="flex items-center gap-3 py-3 active:bg-surface-2 rounded-lg">{inner}</a> }.into_any() }}
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
    }
}

fn priority_tone(p: &str) -> &'static str {
    match p { "LOW" => "bg-new-bg text-muted", "HIGH" => "bg-warning-bg text-warning", "URGENT" => "bg-delayed-bg text-delayed", _ => "bg-progress-bg text-progress" }
}

fn my_work(w: &Value) -> impl IntoView {
    let groups = [("Overdue", list(w, "overdue"), true), ("Today", list(w, "today"), false), ("This week", list(w, "thisWeek"), false)];
    let total: usize = groups.iter().map(|g| g.1.len()).sum();
    view! {
        <section class=format!("{CARD} flex flex-col gap-1") aria-label="My work">
            {card_header("My work", None)}
            {(total == 0).then(|| view! { <p class="text-[15px] leading-[1.5] text-muted">"Nothing due this week. Tasks assigned to you with a due date show up here."</p> })}
            {groups.into_iter().filter(|g| !g.1.is_empty()).map(|(label, tasks, od)| view! {
                <div>
                    <p class="pt-1 text-[13px] leading-[1.3] font-semibold text-muted">{format!("{label} · {}", tasks.len())}</p>
                    <ul>
                        {tasks.into_iter().map(|t| view! {
                            <li>
                                <a href=format!("/boards/{}?task={}", s(&t, "boardId"), s(&t, "id")) class="flex items-center gap-2 py-2.5 active:bg-surface-2 rounded-lg">
                                    <span class="flex-1 min-w-0 flex flex-col gap-0.5">
                                        <span class="text-[15px] leading-[1.5] font-semibold line-clamp-2">{s(&t, "title")}</span>
                                        <span class="text-[13px] leading-[1.5] text-muted">{format!("{} · {}", s(&t, "boardName"), s(&t, "columnName"))}</span>
                                    </span>
                                    <span class=format!("tag text-[13px] leading-[1.3] font-medium capitalize {}", priority_tone(&s(&t, "priority")))>{s(&t, "priority").to_lowercase()}</span>
                                    {(!s(&t, "due").is_empty()).then(|| view! {
                                        <span class=if od { "text-[13px] leading-[1.5] whitespace-nowrap text-delayed" } else { "text-[13px] leading-[1.5] whitespace-nowrap text-muted" }>{s(&t, "due")}</span>
                                    })}
                                </a>
                            </li>
                        }).collect_view()}
                    </ul>
                </div>
            }).collect_view()}
        </section>
    }
}

fn my_time(m: &Value) -> impl IntoView {
    let p = &m["period"];
    let (start, end, pay) = (s(p, "start"), s(p, "end"), s(p, "payDate"));
    let week = m["week"].as_i64().unwrap_or(1);
    let other = if week == 1 { 2 } else { 1 };
    let other_start = s(m, "otherWeekStart");
    let other_end = {
        let d = ui::date(&format!("{other_start}T00:00:00"));
        d.set_date(d.get_date() + 6);
        ui::d_mmm(&String::from(d.to_iso_string()))
    };
    let other_sec = n(m, "otherWeekSec");
    let (period_sec, cap, bill) = (n(m, "periodSec"), n(m, "capacitySec"), n(m, "billableSec"));
    let (cls, label, line) = match s(m, "status").as_str() {
        "SUBMITTED" => ("tag-warning", "Submitted", format!("Waiting for approval · pays {}", d_mmm(&pay))),
        "APPROVED" => ("tag-done", "Approved", format!("Approved · pays {}", d_mmm(&pay))),
        "REJECTED" => ("tag-delayed", "Sent back", "Fix it and submit again".to_string()),
        _ => ("tag-neutral", "Draft", format!("Not submitted yet · pays {}", d_mmm(&pay))),
    };
    let bars: Vec<(String, f64, String)> = list(m, "days").iter().map(|d| {
        let ymd = s(d, "date");
        (weekday(&ymd), n(d, "sec"), format!("{} {}", weekday(&ymd), d_mmm(&ymd)))
    }).collect();
    let highlight = m["todayIdx"].as_i64().filter(|i| (0..7).contains(i)).map(|i| i as usize);
    let range = format!("{} – {}", if start.len() >= 7 && end.len() >= 7 && start[5..7] == end[5..7] { ui::date(&format!("{start}T00:00:00")).get_date().to_string() } else { d_mmm(&start) }, d_mmm(&end));
    view! {
        <section class=format!("{CARD} flex flex-col gap-3") aria-label="My time">
            {card_header("My time", Some(("/timesheet", "Timesheet")))}
            <p class="text-[13px] leading-[1.5] text-muted">{format!("{range} · week {week} of 2")}</p>
            {tap_bars(bars, 110.0, 8.0 * 3600.0, highlight, None)}
            <div class="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-1">
                <p class="text-[15px] leading-[1.5] font-semibold tabular-nums">{format!("{} of {}", hm(period_sec), hm(cap))}</p>
                <p class="text-[13px] leading-[1.5] text-muted tabular-nums">{format!("Billable {} · Non-billable {}", hm(bill), hm(period_sec - bill))}</p>
            </div>
            <p class="text-[13px] leading-[1.5] text-muted">{format!("Week {other} · {} – {other_end} · {}", d_mmm(&other_start),
                if other_sec > 0.0 { format!("{} logged", hm(other_sec)) } else if other == 2 { "no time yet".into() } else { "no time logged".into() })}</p>
            <p class="flex flex-wrap items-center gap-1.5 text-[13px] leading-[1.5] text-muted">
                <span class=format!("{cls} text-[13px] leading-[1.3] font-medium")>{label}</span>{line}
            </p>
        </section>
    }
}

fn ring(p: f64, color: &'static str, label: String) -> impl IntoView {
    let (size, stroke) = (40.0_f64, 6.0_f64);
    let r = (size - stroke) / 2.0;
    let c = 2.0 * std::f64::consts::PI * r;
    let p = p.clamp(0.0, 100.0);
    view! {
        <svg width="40" height="40" viewBox="0 0 40 40" class="shrink-0 -rotate-90" role="img" aria-label=label>
            <circle cx="20" cy="20" r=r.to_string() fill="none" stroke="#3B3B3B" stroke-width=stroke.to_string() />
            {(p > 0.0).then(|| view! { <circle cx="20" cy="20" r=r.to_string() fill="none" stroke=color stroke-width=stroke.to_string() stroke-dasharray=format!("{} {c}", p / 100.0 * c) /> })}
        </svg>
    }
}

fn task_tiles(c: &Value, mine: bool) -> impl IntoView {
    let total = n(c, "total");
    let open = n(c, "openTotal");
    let of = if mine { format!("of my {total} {}", if total == 1.0 { "task" } else { "tasks" }) } else { format!("of {total} tasks") };
    let od = n(c, "overdue");
    let tiles = [
        ("To do", n(c, "todo"), pct(n(c, "todo"), total), format!("{}% {of}", pct(n(c, "todo"), total)), "#1268DC", ""),
        ("In progress", n(c, "inProgress"), pct(n(c, "inProgress"), total), format!("{}% {of}", pct(n(c, "inProgress"), total)), "#1268DC", ""),
        ("Done", n(c, "done"), pct(n(c, "done"), total), format!("{}% {of}", pct(n(c, "done"), total)), "#52E08A", ""),
        ("Overdue", od, pct(od, open), format!("{}% of {open} open tasks", pct(od, open)), "#FF7A8A", if od > 0.0 { "text-delayed" } else { "" }),
    ];
    view! {
        <section class="w-full flex flex-col gap-3" aria-label="Task stats">
            <h2 class="text-[13px] leading-[1.3] font-semibold text-muted">"Task stats"</h2>
            <div class="grid grid-cols-2 gap-3">
                {tiles.into_iter().map(|(title, value, p, caption, color, tone)| view! {
                    <article class="rounded-2xl border border-line bg-surface px-4 py-3 flex items-start gap-2 min-w-0">
                        <div class="flex-1 min-w-0 flex flex-col gap-0.5">
                            <h3 class="text-[13px] leading-[1.3] font-medium text-muted">{title}</h3>
                            <p class=format!("text-[32px] leading-[1.2] font-bold tabular-nums {tone}")>{value as i64}</p>
                            <p class="text-[13px] leading-[1.5] text-muted">{caption.clone()}</p>
                        </div>
                        <span class="mt-2">{ring(p, color, caption)}</span>
                    </article>
                }).collect_view()}
            </div>
        </section>
    }
}

fn team_sections(o: &Value, admin: bool) -> impl IntoView {
    let ts = o["teamStatus"].clone();
    let ht = o["hoursToday"].clone();
    let hour_bars = bars_of(&ht["bars"], false);
    let hour_hl = ht["bars"]["highlight"].as_u64().map(|x| x as usize);
    let people = n(&ts, "total");
    let team_now = list(o, "teamNow");
    let health = list(o, "boardHealth");
    let workload = list(o, "workload");
    let sm = o["summary"].clone();
    let pd = o["perDay"].clone();
    let pd_bars = bars_of(&pd["bars"], true);
    let export = s(o, "exportHref");
    let today = view! {
        <section class=format!("{CARD} flex flex-col gap-3") aria-label="Hours today by hour">
            {card_header("Hours today", None)}
            <p class="text-[13px] leading-[1.5] text-muted">{format!("{} h · {}", s(&ht, "total"), s(&ht, "caption"))}</p>
            {tap_bars(hour_bars, 120.0, 0.0, hour_hl, Some("Tap a bar to see its value."))}
        </section>
        {(!ts.is_null()).then(|| view! {
            <section class=format!("{CARD} flex flex-col gap-2") aria-label="Team status">
                {card_header("Team status", Some(("/team", "People")))}
                <p class="text-[13px] leading-[1.5] text-muted">{format!("{people} {} · live", if people == 1.0 { "person" } else { "people" })}</p>
                <div class="grid grid-cols-3 gap-3">
                    {[(n(&ts, "working"), "Working now", "text-delivered"), (n(&ts, "onBreak"), "On break", "text-warning"), (n(&ts, "offline"), "Offline", "text-muted")].into_iter().map(|(k, l, tone)| view! {
                        <div class="flex flex-col gap-0.5">
                            <span class=format!("text-[32px] leading-[1.2] font-bold tabular-nums {tone}")>{k as i64}</span>
                            <span class="text-[13px] leading-[1.5] text-muted">{l}</span>
                        </div>
                    }).collect_view()}
                </div>
            </section>
        })}
        <section class=CARD aria-label="Team right now">
            {card_header("Team right now", Some(("/team", "People")))}
            <p class="text-[13px] leading-[1.5] text-muted">{s(o, "teamNowSub")}</p>
            <ul>
                {team_now.is_empty().then(|| view! { <li class="py-3 text-[15px] text-muted">"Nobody is assigned to you yet."</li> })}
                {team_now.into_iter().map(|p| view! {
                    <li class="flex items-center gap-3 py-3">
                        <Avatar name=s(&p, "name") size=32 />
                        <span class="flex-1 min-w-0 flex flex-col gap-0.5">
                            <span class="text-[15px] leading-[1.5] font-semibold truncate">{s(&p, "name")}</span>
                            <span class="text-[13px] leading-[1.5] text-muted">{s(&p, "line")}</span>
                        </span>
                        {(s(&p, "status") == "break").then(|| view! { <span class="text-[13px] leading-[1.5] text-muted">{s(&p, "ago")}</span> })}
                    </li>
                }).collect_view()}
            </ul>
        </section>
    }.into_any();
    let tasks = view! {
        <section class=format!("{CARD} flex flex-col gap-3") aria-label="Board health">
            {card_header("Board health", Some(("/projects", "Projects")))}
            <p class="text-[13px] leading-[1.5] text-muted">{s(o, "healthSub")}</p>
            {health.is_empty().then(|| view! { <p class="text-[15px] text-muted">"No boards yet."</p> })}
            {health.into_iter().map(|b| view! {
                <a href=format!("/boards/{}", s(&b, "id")) class="flex flex-col gap-1.5 active:bg-surface-2 rounded-lg">
                    <span class="flex items-center gap-2">
                        <span class="size-2.5 rounded-full shrink-0" style=format!("background:{}", s(&b, "color")) aria-hidden="true"></span>
                        <span class="flex-1 min-w-0 text-[15px] leading-[1.5] font-semibold truncate">{s(&b, "name")}</span>
                        <span class="text-[13px] leading-[1.3] font-medium tabular-nums">{format!("{}%", n(&b, "pct"))}</span>
                    </span>
                    {progress(n(&b, "pct"))}
                    <span class="flex items-center gap-2">
                        <span class="flex-1 min-w-0 text-[13px] leading-[1.5] text-muted truncate">{s(&b, "line")}</span>
                        {(!s(&b, "label").is_empty()).then(|| view! { <span class=format!("{} text-[13px] leading-[1.3] font-medium", s(&b, "cls"))>{s(&b, "label")}</span> })}
                    </span>
                </a>
            }).collect_view()}
        </section>
        <section class=format!("{CARD} flex flex-col gap-3") aria-label="Workload">
            {card_header("Workload", Some(("/timesheet?tab=team", "Timesheet")))}
            <p class="text-[13px] leading-[1.5] text-muted">{s(o, "workloadSub")}</p>
            {workload.is_empty().then(|| view! { <p class="text-[15px] text-muted">"Nobody is assigned to you yet."</p> })}
            {workload.into_iter().map(|w| view! {
                <div class="flex items-center gap-3">
                    <Avatar name=s(&w, "name") size=32 />
                    <div class="flex-1 min-w-0 flex flex-col gap-1.5">
                        <p class="flex items-baseline gap-2">
                            <span class="flex-1 min-w-0 text-[15px] leading-[1.5] font-semibold truncate">{s(&w, "name")}</span>
                            <span class="text-[13px] leading-[1.5] text-muted tabular-nums">{s(&w, "line")}</span>
                        </p>
                        {progress(n(&w, "pct"))}
                    </div>
                </div>
            }).collect_view()}
        </section>
    }.into_any();
    let period = view! {
        <section class=CARD aria-label="Period summary">
            <div class="flex items-center gap-2 min-h-11">
                <h2 class="flex-1 min-w-0 text-[17px] leading-[1.4] font-semibold truncate">"Period summary"</h2>
                {(!export.is_empty()).then(|| view! {
                    <a href=export.clone() rel="external" download="" class="min-h-11 flex items-center">
                        <span class="h-9 px-4 flex items-center gap-2 rounded-full bg-surface-2 text-[13px] leading-[1.3] font-semibold">
                            <span inner_html=ui::lucide(ui::lucide::DOWNLOAD, "size-4")></span>"Export CSV"
                        </span>
                    </a>
                })}
            </div>
            <dl>
                {[("Hours logged", format!("{} · {}", s(&sm, "logged"), s(&sm, "loggedCaption"))),
                  ("Billable", format!("{} · {}", s(&sm, "billable"), s(&sm, "billableCaption"))),
                  ("Timesheets approved", format!("{} of {} · {} waiting", n(&sm, "approved"), n(&sm, "total"), n(&sm, "waiting")))].into_iter().map(|(k, v)| view! {
                    <div class="flex items-center gap-3 min-h-11 py-2.5">
                        <dt class="flex-1 text-[15px] leading-[1.5] text-muted">{k}</dt>
                        <dd class="text-[15px] leading-[1.5] tabular-nums text-right">{v}</dd>
                    </div>
                }).collect_view()}
            </dl>
        </section>
        <section class=format!("{CARD} flex flex-col gap-3") aria-label="Hours per day">
            {card_header("Hours per day", Some(("/timesheet?tab=reports", "Open reports")))}
            <p class="text-[13px] leading-[1.5] text-muted">{s(&pd, "sub")}</p>
            {tap_bars(pd_bars, 120.0, 0.0, None, Some("Tap a bar to see its value."))}
        </section>
    }.into_any();
    view! {
        {phone_section("Today", if admin { "Live · updates every 30 seconds".into() } else { "Your team · live".into() }, today)}
        {phone_section("Tasks", s(o, "tasksSub"), tasks)}
        {phone_section("Last pay period", s(o, "lastSub"), period)}
    }
}

/// The desktop chart data ({ values, labels: [[a, b]] }) as tap bars; `short` keeps only the first letter of a day.
fn bars_of(b: &Value, short: bool) -> Vec<(String, f64, String)> {
    let values: Vec<f64> = b["values"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
    let labels = list(b, "labels");
    values.into_iter().enumerate().map(|(i, v)| {
        let a = labels.get(i).and_then(|l| l[0].as_str()).unwrap_or("").to_string();
        let b2 = labels.get(i).and_then(|l| l[1].as_str()).unwrap_or("").to_string();
        let label = if short { a.chars().next().map(String::from).unwrap_or_default() } else { a.clone() };
        (label, v, format!("{a} {b2}").trim().to_string())
    }).collect()
}

/// Figma "Empty — no projects": only for people who run boards. Everyone else already sees "Up next" say that
/// nothing is assigned to them.
fn no_projects() -> impl IntoView {
    view! {
        <section class=format!("{CARD} px-6 py-8 flex flex-col items-center text-center gap-3") aria-label="No projects yet">
            <span class="size-14 rounded-full bg-brand-subtle grid place-items-center text-brand-text" inner_html=ui::lucide(ui::lucide::KANBAN, "size-6")></span>
            <h2 class="text-[17px] leading-[1.4] font-semibold">"No projects yet"</h2>
            <p class="text-[15px] leading-[1.5] text-muted">"Create a board to hold a project's tasks, timeline and finances."</p>
            <a href="/projects?new=1" class="mt-2 inline-flex w-full items-center justify-center min-h-12 px-6 rounded-full bg-brand text-white text-[15px] font-semibold active:bg-brand-600">"Create a board"</a>
        </section>
    }
}
