//! Calendar on phones (src/components/mobile/times/MobileCalendar.tsx): Figma Mobile Screens → Times: Calendar — Day
//! (2582:17627) and Calendar — Week (2582:17833). Entries on a time grid; tap empty time to log an hour there, tap an
//! entry to edit it (pushed Edit entry). Same data as the desktop Calendar (/api/times/calendar).
use super::*;

fn hhmm(min: i64) -> String { format!("{:02}:{:02}", min / 60, min % 60) }

#[component]
pub fn CalendarPhone(tabs: Tabs, desc: Signal<String>) -> impl IntoView {
    let q = use_query_map();
    let week = Memo::new(move |_| q.with(|q| q.get("week").or_else(|| q.get("day"))));
    let mode_day = Memo::new(move |_| q.with(|q| q.get("cal")).as_deref() == Some("day"));
    let day_q = Memo::new(move |_| q.with(|q| q.get("day")));
    let entry = Memo::new(move |_| q.with(|q| q.get("entry")));
    let data = RwSignal::new(None::<Cal>);
    let error = RwSignal::new(None::<String>);
    let load = move || {
        let url = match week.get_untracked() {
            Some(w) => format!("/api/times/calendar?week={w}"),
            None => "/api/times/calendar".to_string(),
        };
        spawn_local(async move {
            match api::get::<Cal>(&url).await {
                Ok(c) => { data.try_set(Some(c)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            }
        });
    };
    let reload = Callback::new(move |_| load());
    Effect::new(move |_| {
        week.with(|_| ());
        load();
    });
    let add = RwSignal::new(None::<AddPreset>);
    let editing = Memo::new(move |_| {
        let id = entry.get()?;
        data.with(|d| d.as_ref().filter(|d| !d.locked).and_then(|d| d.entries.iter().find(|e| e.id == id && e.source != "LEAVE").map(|e| e.id.clone())))
    });
    let tabs = StoredValue::new(tabs);
    view! {
        {move || match editing.get() {
            Some(id) => {
                let (e, tasks, back) = data.with_untracked(|d| {
                    let d = d.as_ref().expect("loaded");
                    let days = shown_days(&d.week_start, mode_day.get_untracked(), day_q.get_untracked());
                    (d.entries.iter().find(|e| e.id == id).cloned().expect("found"), d.tasks.clone(), cal_q(&d.week_start, mode_day.get_untracked(), &days[0], None, None))
                });
                view! { <EntryEditor entry=e tasks=tasks back=back done=reload /> }.into_any()
            }
            None => view! {
                <SectionTabs tabs=tabs.get_value() active="calendar" description=desc />
                {move || match (data.get(), error.get()) {
                    (Some(c), _) => cal_body(c, mode_day.get(), day_q.get(), add).into_any(),
                    (None, Some(e)) => view! { <p class="md:hidden px-4 pt-4 text-sm text-delayed" role="alert">{e}</p> }.into_any(),
                    (None, None) => view! { <div aria-busy="true" aria-label="Loading calendar" class="md:hidden mx-4 mt-4 rounded-2xl bg-surface border border-line min-h-[560px] animate-pulse"></div> }.into_any(),
                }}
            }.into_any(),
        }}
        {move || add.get().map(|p| {
            let tasks = data.with_untracked(|d| d.as_ref().map(|d| d.tasks.clone()).unwrap_or_default());
            view! { <AddTimeSheet tasks=tasks preset=p close=Callback::new(move |_| add.set(None)) done=reload /> }
        })}
    }
}

/// The days on screen: the whole week, or in Day mode the chosen day (else today, else Monday).
fn shown_days(week_start: &str, day_mode: bool, day: Option<String>) -> Vec<String> {
    let week: Vec<String> = (0..7).map(|i| add_iso(week_start, i)).collect();
    if !day_mode { return week; }
    let today = today_iso();
    vec![match day {
        Some(d) if week.contains(&d) => d,
        _ if week.contains(&today) => today,
        _ => week[0].clone(),
    }]
}

/// /timesheet?tab=calendar&week=…[&cal=day&day=…][&entry=…]
fn cal_q(week: &str, day_mode: bool, day: &str, entry: Option<&str>, mode: Option<bool>) -> String {
    let dm = mode.unwrap_or(day_mode);
    let mut s = format!("/timesheet?tab=calendar&week={week}");
    if dm { s.push_str(&format!("&cal=day&day={day}")); }
    if let Some(e) = entry { s.push_str(&format!("&entry={e}")); }
    s
}

fn cal_body(c: Cal, day_mode: bool, day_q: Option<String>, add: RwSignal<Option<AddPreset>>) -> impl IntoView {
    let today = today_iso();
    let days = shown_days(&c.week_start, day_mode, day_q);
    let week_end = add_iso(&c.week_start, 6);
    let by_day = |d: &str| -> Vec<Entry> { c.entries.iter().filter(|e| ui::ymd(&e.start) == d).cloned().collect() };
    let shown: Vec<Entry> = c.entries.iter().filter(|e| days.contains(&ui::ymd(&e.start))).cloned().collect();
    let now_iso: String = js_sys::Date::new_0().to_iso_string().into();
    let mins: Vec<i64> = shown.iter().flat_map(|e| [min_of_day(&e.start), match &e.end { Some(x) => { let m = min_of_day(x); if m == 0 { 24 * 60 } else { m } } None => min_of_day(&now_iso) }]).collect();
    let start_h = mins.iter().map(|m| m / 60).fold(7, i64::min).max(0);
    let end_h = mins.iter().map(|m| (m + 59) / 60).fold(19, i64::max).min(24);
    let hours: Vec<i64> = (start_h..end_h).collect();
    let n_hours = hours.len() as f64;
    let total: i64 = shown.iter().map(|e| e.sec).sum();
    let d0 = days[0].clone();
    let (prev, next) = if day_mode {
        let (p, n) = (add_iso(&d0, -1), add_iso(&d0, 1));
        (cal_q(&p, true, &p, None, None), cal_q(&n, true, &n, None, None))
    } else {
        (cal_q(&add_iso(&c.week_start, -7), false, &d0, None, None), cal_q(&add_iso(&c.week_start, 7), false, &d0, None, None))
    };
    let today_href = if day_mode { format!("/timesheet?tab=calendar&cal=day&day={today}") } else { "/timesheet?tab=calendar".to_string() };
    let label = if day_mode { fmt_day(&d0, "%a %-d %b") } else {
        format!("{} – {}", fmt_day(&c.week_start, if c.week_start[5..7] != week_end[5..7] { "%-d %b" } else { "%-d" }), fmt_day(&week_end, "%-d %b"))
    };
    let locked = c.locked;
    let col_w = if day_mode { "minmax(0,1fr)" } else { "100px" };
    let grid = NodeRef::<leptos::html::Div>::new();
    // Open on 08:00 (or the first entry, if earlier) rather than midnight.
    let first = shown.iter().map(|e| min_of_day(&e.start)).fold(8 * 60, i64::min);
    Effect::new(move |_| if let Some(g) = grid.get() {
        g.set_scroll_top((((first - start_h * 60) as f64 / 60.0) * HOUR - 8.0).max(0.0) as i32);
    });
    let tap = move |d: String, ev: leptos::ev::MouseEvent| {
        if locked { return; }
        if ev.target() != ev.current_target() { return; }
        let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let r = el.get_bounding_client_rect();
        let m = ((start_h * 60) as f64 + ((ev.client_y() as f64 - r.top()) / HOUR) * 60.0) as i64 / 30 * 30;
        let from = m.min(end_h * 60 - 60).max(start_h * 60);
        add.set(Some(AddPreset { day: d, from: hhmm(from), to: hhmm((from + 60).min(24 * 60 - 1)), task: None }));
    };
    let week_start = c.week_start.clone();
    let circle = "size-9 rounded-full grid place-items-center bg-ink border border-line-strong";
    let seg = |on: bool| if on { "h-full px-5 rounded-full grid place-items-center text-[15px] font-medium bg-brand text-white" } else { "h-full px-5 rounded-full grid place-items-center text-[15px] font-medium text-muted" };
    view! {
        <div class=M_PAGE>
            <div class="flex items-center gap-1 w-full">
                <a href=prev aria-label="Previous" class="size-11 grid place-items-center"><span class=circle inner_html=icon(lucide::CHEVRON_LEFT, "size-4")></span></a>
                <p class="text-[17px] leading-[1.4] font-semibold whitespace-nowrap">{label}</p>
                <a href=next aria-label="Next" class="size-11 grid place-items-center"><span class=circle inner_html=icon(lucide::CHEVRON_RIGHT, "size-4")></span></a>
                <a href=today_href class="ml-auto h-11 px-4 grid place-items-center rounded-full bg-surface-2 text-[13px] font-semibold">"Today"</a>
            </div>
            <nav aria-label="Calendar view" class="w-full h-11 rounded-full border border-line p-1 grid grid-cols-[auto_auto_1fr] gap-1">
                <a href=cal_q(&week_start, day_mode, &d0, None, Some(true)) aria-current=day_mode.then_some("page") class=seg(day_mode)>"Day"</a>
                <a href=cal_q(&week_start, day_mode, &d0, None, Some(false)) aria-current=(!day_mode).then_some("page") class=seg(!day_mode)>"Week"</a>
            </nav>
            <p class="text-[13px] leading-[1.5] text-muted -mt-1">{format!("Working hours 08:00 – 18:00 · {}", hm(total))}</p>
            {locked.then(|| view! { <p class="text-[13px] leading-[1.5] text-muted -mt-2">"This week is submitted and locked — reopen it to change time."</p> })}

            <section aria-label="Time grid" class=format!("{M_CARD} overflow-hidden")>
                <div node_ref=grid class="max-h-[min(58dvh,520px)] overflow-auto overscroll-contain">
                    <div class="grid relative" style=format!("grid-template-columns:52px repeat({}, {col_w})", days.len())>
                        {(!day_mode).then(|| view! {
                            <div class="sticky top-0 left-0 z-20 bg-surface border-b border-line"></div>
                            {days.iter().map(|d| view! {
                                <div class="sticky top-0 z-10 bg-surface border-b border-line px-2 py-1.5">
                                    <p class=if *d == today { "text-[13px] leading-[1.5] text-brand-text font-semibold" } else { "text-[13px] leading-[1.5] text-muted" }>{format!("{} {}", day_name(d), day_num(d))}</p>
                                </div>
                            }).collect_view()}
                        })}
                        <div class="sticky left-0 z-10 bg-surface" style=format!("height:{}px", n_hours * HOUR)>
                            {hours.iter().enumerate().map(|(i, h)| view! {
                                <span class="absolute left-3 text-[13px] text-muted tabular-nums" style=format!("top:{}px", i as f64 * HOUR + 2.0)>{format!("{h:02}:00")}</span>
                            }).collect_view()}
                        </div>
                        {days.iter().map(|d| {
                            let list = by_day(d);
                            let d2 = d.clone();
                            let d3 = d.clone();
                            let show_hint = day_mode && !locked && list.is_empty();
                            view! {
                                <div class="relative" style=format!("height:{}px", n_hours * HOUR) on:click=move |ev| tap(d2.clone(), ev)>
                                    {(0..hours.len()).map(|i| view! { <span aria-hidden="true" class="pointer-events-none absolute inset-x-0 border-t border-line" style=format!("top:{}px", i as f64 * HOUR)></span> }).collect_view()}
                                    {show_hint.then(|| view! {
                                        <button type="button" on:click=move |_| add.set(Some(AddPreset { day: d3.clone(), from: "08:00".into(), to: "09:00".into(), task: None }))
                                            class="absolute inset-x-1.5 rounded-lg border border-dashed border-brand-text text-brand-text text-[13px] px-2 text-left"
                                            style=format!("top:{}px;height:{}px", ((8 * 60 - start_h * 60) as f64 / 60.0) * HOUR + 2.0, HOUR - 4.0)>"Tap an empty slot to log time (1 h default)"</button>
                                    })}
                                    {list.into_iter().map(|e| {
                                        let top = ((min_of_day(&e.start) - start_h * 60) as f64 / 60.0) * HOUR + 1.0;
                                        let height = ((e.sec as f64 / 3600.0) * HOUR - 3.0).max(24.0);
                                        let editable = !locked && e.source != "LEAVE";
                                        let title = if e.source == "LEAVE" { "Time off".to_string() } else { e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "(deleted task)".into()) };
                                        let running = e.end.is_none();
                                        let time = if day_mode { format!("{} – {} · ", clock(&e.start), e.end.as_deref().map(clock).unwrap_or_else(|| "now".into())) } else { String::new() };
                                        let body = view! {
                                            <span class="block text-[13px] leading-[1.3] font-semibold line-clamp-2">{title.clone()}</span>
                                            {(height > 44.0).then(|| view! { <span class="block text-[13px] leading-[1.5] text-muted tabular-nums">{format!("{time}{}", hm(e.sec))}</span> })}
                                        };
                                        let cls = if running { "absolute inset-x-1.5 rounded-lg border px-2 py-1 overflow-hidden text-left bg-brand border-brand text-white [&_span]:text-white" } else { "absolute inset-x-1.5 rounded-lg border px-2 py-1 overflow-hidden text-left bg-brand-subtle border-selected" };
                                        let style = format!("top:{top}px;height:{height}px");
                                        if editable {
                                            let aria = format!("Edit {}, {}, {}", e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "entry".into()), clock(&e.start), hm(e.sec));
                                            view! { <a href=cal_q(&week_start, day_mode, &d0, Some(&e.id), None) class=cls style=style aria-label=aria>{body}</a> }.into_any()
                                        } else {
                                            view! { <div class=cls style=style>{body}</div> }.into_any()
                                        }
                                    }).collect_view()}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                </div>
            </section>

            {(!locked).then(|| { let d = d0.clone(); view! {
                <div class=format!("{M_STICKY} w-full")>
                    <button type="button" class=format!("{M_BTN_PRIMARY} w-full shadow-elev-2") on:click=move |_| add.set(Some(AddPreset::day(&d)))>"Add time"</button>
                </div>
            } })}

            {(!c.suggestions.is_empty()).then(|| view! {
                <section aria-labelledby="m-notlogged" class=format!("{M_CARD} p-4 flex flex-col gap-3")>
                    <div>
                        <h2 id="m-notlogged" class="text-xl leading-[1.3] font-semibold">"Not logged yet"</h2>
                        <p class="text-[13px] leading-[1.5] text-muted">"Board activity with no time against it"</p>
                    </div>
                    <ul class="flex flex-col gap-3">
                        {c.suggestions.iter().map(|s| {
                            let preset = AddPreset { day: s.day.clone(), from: hhmm(min_of_day(&s.start)), to: hhmm(min_of_day(&s.end)), task: Some(s.task.id.clone()) };
                            view! {
                                <li class="flex items-center gap-3">
                                    <span class="flex-1 min-w-0">
                                        <span class="block text-[15px] leading-[1.5] font-semibold truncate">{s.task.title.clone()}</span>
                                        <span class="block text-[13px] leading-[1.5] text-muted truncate">{format!("Activity at {} · {} · {}", clock(&s.start), day_name(&s.day), s.task.board)}</span>
                                    </span>
                                    {(!locked).then(|| view! {
                                        <button type="button" class="h-11 px-5 rounded-full bg-brand-subtle text-brand-text text-[15px] font-semibold"
                                            on:click=move |_| add.set(Some(preset.clone()))>"Log"</button>
                                    })}
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </section>
            })}
        </div>
    }
}
