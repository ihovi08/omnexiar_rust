//! Timesheet on phones (src/components/mobile/times/MobileSheetTab.tsx, MobileSheetClient.tsx): Figma Mobile Screens
//! → Times: Timesheet — Draft (Owner) 2583:17919, Sent back (Member) 2583:18401, Submitted 2624:51087, Sheet – Submit
//! pay period 2583:19105 and Sheet – Whose timesheet 2583:19496. Same data and actions as the desktop tab
//! (/api/times/sheet), plus /api/times/mobile/people for the "Whose timesheet" captions.
use super::*;

#[derive(Clone, Deserialize)]
struct Person {
    me: bool,
    id: String,
    name: String,
    caption: String,
}

/// The parts of /api/times/sheet the desktop `Sheet` type doesn't keep.
#[derive(Clone)]
struct Extra {
    today: String,
    period_end: String,
}

/// Grid state that outlives a reload: rows added by hand, and whether last week's rows were copied.
#[derive(Clone, Copy)]
struct Rows {
    extra: RwSignal<Vec<String>>,
    copied: RwSignal<bool>,
}

#[component]
pub fn SheetPhone(tabs: Tabs, desc: Signal<String>) -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<(Sheet, Extra)>);
    let error = RwSignal::new(None::<String>);
    let people = RwSignal::new(Vec::<Person>::new());
    let url = Memo::new(move |_| {
        let (w, u, v) = q.with(|q| (q.get("week"), q.get("user"), q.get("view")));
        let mut p = vec![];
        if let Some(w) = w { p.push(format!("week={w}")); }
        if let Some(u) = u.filter(|u| !u.is_empty()) { p.push(format!("user={u}")); }
        if v.as_deref() == Some("period") { p.push("view=period".into()); }
        format!("/api/times/sheet?{}", p.join("&"))
    });
    let load = move || {
        let u = url.get_untracked();
        api::load::<Value>(&u, move |r| match r {
                Ok(v) => match serde_json::from_value::<Sheet>(v.clone()) {
                    Ok(s) => {
                        let x = Extra { today: v["today"].as_str().unwrap_or_default().into(), period_end: v["period"]["end"].as_str().unwrap_or_default().into() };
                        error.try_set(None);
                        data.try_set(Some((s, x)));
                    }
                    Err(e) => { error.try_set(Some(e.to_string())); }
                },
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    Effect::new(move |_| {
        url.with(|_| ());
        load();
    });
    spawn_local(async move {
        if let Ok(p) = api::get::<Vec<Person>>("/api/times/mobile/people").await { people.try_set(p); }
    });
    let ui = Ui::new(Callback::new(move |_| load()));
    let rows = Rows { extra: RwSignal::new(vec![]), copied: RwSignal::new(false) };
    let submitting = RwSignal::new(false);
    let whose = RwSignal::new(false);
    let adding_row = RwSignal::new(false);
    view! {
        <SectionTabs tabs=tabs active="sheet" description=desc />
        {move || match (data.get(), error.get()) {
            (Some((d, x)), _) => sheet_body(d, x, ui, rows, people, submitting, whose, adding_row).into_any(),
            (None, Some(e)) => view! { <p class="md:hidden px-4 pt-4 text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="md:hidden px-4 pt-4"><crate::ui::SkelRows rows=5 /></div> }.into_any(),
        }}
        {move || submitting.get().then(|| data.with_untracked(|d| d.clone()).map(|(d, _)| view! { <SubmitSheet s=d.submit.clone() period=d.period.start.clone() ui=ui close=Callback::new(move |_| submitting.set(false)) /> }))}
        {move || whose.get().then(|| data.with_untracked(|d| d.clone()).map(|(d, _)| {
            let close = Callback::new(move |_| whose.set(false));
            let pv = if d.period_view { "&view=period" } else { "" };
            view! {
                <MSheet on_close=close title="Whose timesheet" caption="Applies when you pick" cancel_label="Cancel">
                    {people.get_untracked().into_iter().map(|p| {
                        let href = format!("/timesheet?tab=sheet&week={}{pv}{}", d.week_start, if p.me { String::new() } else { format!("&user={}", p.id) });
                        let label = format!("{}{}", p.name, if p.me { " (you)" } else { "" });
                        view! { <MRow label=label icon=icon(USER, "") caption=p.caption href=href selected=p.id == d.view_user.id close=close /> }
                    }).collect_view()}
                </MSheet>
            }
        }))}
        {move || adding_row.get().then(|| {
            let tasks: Vec<TaskOpt> = data.with_untracked(|d| d.as_ref().map(|(d, _)| d.tasks.iter().map(|t| TaskOpt { id: t.id.clone(), title: t.title.clone(), board: t.board.clone(), board_id: String::new(), color: t.color.clone(), mine: false }).collect()).unwrap_or_default());
            view! {
                <TaskPickerSheet title="Add a row" caption="Rows appear on each workday" tasks=tasks
                    pick=Callback::new(move |t: TaskOpt| rows.extra.update(|x| if !x.contains(&t.id) { x.push(t.id) }))
                    close=Callback::new(move |_| adding_row.set(false)) />
            }
        })}
    }
}

#[allow(clippy::too_many_arguments)]
fn sheet_body(d: Sheet, x: Extra, ui: Ui, rows: Rows, people: RwSignal<Vec<Person>>, submitting: RwSignal<bool>, whose: RwSignal<bool>, adding_row: RwSignal<bool>) -> impl IntoView {
    let user_q = if d.is_mine { String::new() } else { format!("&user={}", d.view_user.id) };
    let href = move |week: &str, period: bool| format!("/timesheet?tab=sheet&week={week}{}{user_q}", if period { "&view=period" } else { "" });
    let pv = d.period_view;
    let (prev, next, nav_label) = if pv {
        (href(&d.prev_period, true), href(&d.next_period, true), format!("{} – {}", fmt_day(&d.period.start, "%-d %b"), fmt_day(&x.period_end, "%-d %b")))
    } else {
        (href(&d.prev_week, false), href(&d.next_week, false), week_range(&d.week_start, false))
    };
    let heading = if pv { d.period_label.trim_end_matches(" · pay period").to_string() } else { d.week_label.clone() };
    let (tag, tag_label) = status_tag(&d.shown_status);
    let show_submit = d.is_mine && !d.period_locked && d.period_status != "SUBMITTED" && d.period_status != "APPROVED";
    let can_reopen = d.can_reopen && !d.period_locked;
    let tomorrow = add_iso(&x.today, 1);
    let weeks: Vec<TsWeek> = if pv && !d.weeks.is_empty() { d.weeks.clone() } else { vec![d.week.clone()] };
    let editable_of = { let (mine, pl) = (d.is_mine, d.period_locked); move |w: &TsWeek| mine && !pl && !w.locked };
    let tasks = StoredValue::new(d.tasks.clone());
    let seg = |on: bool| if on { "rounded-full grid place-items-center text-[15px] font-medium bg-brand text-white" } else { "rounded-full grid place-items-center text-[15px] font-medium text-muted" };
    let summary_rows: Vec<(String, String)> = d.summary.cells.iter().map(|(k, v)| (if k == "Overtime" { "Overtime (over 40 h a week)".to_string() } else { k.clone() }, v.clone())).collect();
    let view_name = d.view_user.name.clone();
    let view_id = d.view_user.id.clone();
    let manager = d.manager;
    let first_name = view_name.clone();
    let sheet_id = d.sheet.id.clone().unwrap_or_default();
    let manual_tasks = d.tasks.clone();
    let manual_locked = d.locked.then_some(if d.period_locked { "Period locked" } else { "Submitted · locked" });
    let days_view = {
        let weeks = weeks.clone();
        move || days(weeks.clone(), editable_of, tomorrow.clone(), pv, tasks, rows, ui, adding_row)
    };
    view! {
        <div class=M_PAGE>
            <div class="flex items-start gap-3 w-full">
                <div class="flex-1 min-w-0">
                    <h2 class="text-[17px] leading-[1.4] font-semibold">{heading}</h2>
                    <p class="text-[13px] leading-[1.5] text-muted">{d.summary.title.clone()}</p>
                </div>
                <span class=format!("{tag} mt-0.5 font-medium")>{tag_label}</span>
            </div>

            <nav aria-label="Timesheet view" class="w-full h-12 rounded-full border border-line p-1 grid grid-cols-2 gap-1">
                <a href=href(&d.week_start, false) aria-current=(!pv).then_some("page") class=seg(!pv)>"Week"</a>
                <a href=href(&d.week_start, true) aria-current=pv.then_some("page") class=seg(pv)>"Pay period"</a>
            </nav>

            <div class="flex items-center gap-2 w-full">
                {period_nav(prev, next, nav_label, "flex-1 min-w-0")}
                <a href=href(&d.this_week, pv) class="min-h-11 px-1 flex items-center text-[13px] font-semibold text-brand-text whitespace-nowrap">"This week"</a>
            </div>

            {move || (manager && people.with(|p| p.len() > 1)).then(|| {
                let you = people.with(|p| p.iter().any(|x| x.me && x.id == view_id));
                view! {
                    <button type="button" on:click=move |_| whose.set(true) aria-haspopup="dialog"
                        class="self-start min-h-11 max-w-full px-4 rounded-full bg-surface-2 flex items-center gap-2 text-[13px]">
                        <span class="text-muted shrink-0">"Whose timesheet:"</span>
                        <span class="font-semibold truncate">{format!("{}{}", first_name, if you { " (you)" } else { "" })}</span>
                        <span class="text-muted shrink-0" inner_html=svg(CHEVRON_DOWN_FILL, "size-4")></span>
                    </button>
                }
            })}

            {match (&d.sent_back, &d.sheet.review_note) {
                (Some(sb), _) => view! {
                    <section aria-label="Sent back" class=format!("{M_CARD} p-4 flex gap-3")>
                        <span class="text-delayed shrink-0 mt-0.5" inner_html=svg(X_CIRCLE_FILL, "size-5")></span>
                        <div class="min-w-0 flex flex-col gap-1">
                            <h2 class="text-[15px] leading-[1.5] font-semibold text-delayed">{sb.title.clone()}</h2>
                            {sb.note.clone().map(|n| view! { <p class="text-[13px] leading-[1.5] text-muted">{format!("“{n}” {}", if d.is_mine { "Fix it and resubmit." } else { "Waiting for a resubmit." })}</p> })}
                        </div>
                    </section>
                }.into_any(),
                (None, Some(note)) => view! {
                    <p class="w-full text-[13px] rounded-xl bg-surface-2 text-warning px-4 py-3">{format!("Note{}: {note}", d.sheet.reviewed_by.as_ref().map(|r| format!(" from {r}")).unwrap_or_default())}</p>
                }.into_any(),
                _ => ().into_any(),
            }}

            {d.period_locked.then(|| view! {
                <section aria-label="Locked" class=format!("{M_CARD} p-4 flex gap-3")>
                    <span class="text-warning shrink-0 mt-0.5" inner_html=icon(lucide::LOCK, "size-5")></span>
                    <div class="min-w-0">
                        <h2 class="text-[15px] leading-[1.5] font-semibold text-brand-text">{d.locked_title.clone()}</h2>
                        <p class="text-[13px] leading-[1.5] text-muted">{d.locked_line.clone()}</p>
                    </div>
                </section>
            })}

            {(d.is_mine && !d.locked).then(|| view! {
                <section aria-labelledby="m-checks" class=format!("{M_CARD} p-4 flex flex-col gap-3")>
                    <h2 id="m-checks" class="text-[17px] leading-[1.4] font-semibold">"Before you submit"</h2>
                    <ul class="flex flex-col gap-2">
                        {if d.checks.is_empty() { check_row(true, "No gaps".into()).into_any() }
                         else { d.checks.iter().take(5).map(|c| check_row(false, c.text.clone())).collect_view().into_any() }}
                    </ul>
                    {(!d.checks.is_empty()).then(|| view! {
                        <a href=d.review_link.clone() class="self-start min-h-11 px-5 rounded-full bg-surface-2 flex items-center text-[13px] font-semibold">{d.review_label.clone().unwrap_or_else(|| "Review gaps".into())}</a>
                    })}
                </section>
            })}

            {show_submit.then(|| { let (status, disabled) = (d.period_status.clone(), d.submit.disabled); view! {
                <div class=format!("{M_STICKY} w-full")>
                    <button type="button" class=format!("{M_BTN_PRIMARY} w-full shadow-elev-2") disabled=move || disabled || ui.pending.get() on:click=move |_| submitting.set(true)>
                        {if status == "REJECTED" { "Resubmit pay period" } else { "Submit pay period" }}
                    </button>
                </div>
            } })}
            {(can_reopen && !sheet_id.is_empty()).then(|| view! {
                <div class=format!("{M_STICKY} w-full")>
                    <button type="button" class=format!("{M_BTN_SECONDARY} w-full shadow-elev-2") disabled=move || ui.pending.get()
                        on:click=move |_| ui.act(format!("/api/timesheets/{sheet_id}/reopen"), json!({}), Some("Week reopened for edits".into()), || {})>"Reopen"</button>
                </div>
            })}
            {(!d.is_mine).then(|| view! { <p class="text-[13px] text-muted">"Viewing "<b class="text-fg">{view_name.clone()}</b>"'s timesheet."</p> })}

            {days_view}

            <section aria-labelledby="m-summary" class=format!("{M_CARD} px-4 pt-3 pb-1")>
                <div class="flex items-center justify-between gap-2">
                    <h2 id="m-summary" class="text-[17px] leading-[1.4] font-semibold">"Pay period summary"</h2>
                    {(!pv).then(|| view! { <a href=href(&d.week_start, true) class="min-h-11 flex items-center text-[13px] font-semibold text-brand-text">"View both weeks"</a> })}
                </div>
                <dl class="divide-y divide-line">
                    {summary_rows.into_iter().map(|(k, v)| view! {
                        <div class="flex justify-between gap-3 py-3 text-[15px] leading-[1.5]"><dt class="text-muted">{k}</dt><dd class="text-right tabular-nums">{v}</dd></div>
                    }).collect_view()}
                </dl>
            </section>

            <section aria-labelledby="m-entries" class=format!("{M_CARD} px-4 pt-3 pb-1")>
                <h2 id="m-entries" class="text-[17px] leading-[1.4] font-semibold pb-1">"Entries"</h2>
                <ul class="divide-y divide-line">
                    {d.entries.iter().map(|e| entry_line(e.clone(), ui)).collect_view()}
                    {d.entries.is_empty().then(|| view! { <li class="py-3 text-[15px] text-muted">"No entries this week."</li> })}
                </ul>
            </section>

            {d.is_mine.then(|| view! {
                <section aria-labelledby="m-manual" class=format!("{M_CARD} p-4")>
                    <h2 id="m-manual" class=if d.locked { "text-[17px] leading-[1.4] font-semibold mb-3 text-muted" } else { "text-[17px] leading-[1.4] font-semibold mb-3" }>
                        {if d.locked { "Add time manually · locked" } else { "Add time manually" }}
                    </h2>
                    <ManualEntry tasks=manual_tasks default_date=d.default_date.clone() locked=manual_locked require_note=d.require_note ui=ui />
                </section>
            })}
        </div>
    }
}

/// MobileSheetDays: one card per day with an hours pill per task (day total), then Week total, By task, Add row /
/// Copy rows from last week.
#[allow(clippy::too_many_arguments)]
fn days(weeks: Vec<TsWeek>, editable_of: impl Fn(&TsWeek) -> bool + Copy + 'static, future_from: String, pv: bool, tasks: StoredValue<Vec<TsTask>>, rows: Rows, ui: Ui, adding_row: RwSignal<bool>) -> impl IntoView {
    let extra = rows.extra.get();
    let any_editable = weeks.iter().any(editable_of);
    let rows_of = |w: &TsWeek| -> Vec<TsRow> {
        let mut out = w.rows.clone();
        if editable_of(w) {
            for id in &extra {
                if out.iter().any(|r| &r.task_id == id) { continue; }
                let t = tasks.with_value(|ts| ts.iter().find(|t| &t.id == id).cloned());
                out.push(TsRow {
                    task_id: id.clone(),
                    label: t.as_ref().map(|t| t.title.clone()).unwrap_or_else(|| "Task".into()),
                    board: t.as_ref().map(|t| t.board.clone()).unwrap_or_default(),
                    color: t.as_ref().map(|t| t.color.clone()).unwrap_or_else(|| "#727272".into()),
                    per_day: vec![0; 7],
                    read_only: false,
                });
            }
        }
        out
    };
    let first = weeks[0].clone();
    let week_total: i64 = rows_of(&first).iter().map(|r| r.per_day.iter().sum::<i64>()).sum();
    let mut by_task: Vec<(String, String, i64)> = vec![];
    for w in &weeks {
        for r in rows_of(w) {
            let s: i64 = r.per_day.iter().sum();
            match by_task.iter_mut().find(|x| x.0 == r.task_id) { Some(x) => x.2 += s, None => by_task.push((r.task_id.clone(), r.label.clone(), s)) }
        }
    }
    let mut cell = 0usize;
    let mut cards = vec![];
    for w in &weeks {
        let rs = rows_of(w);
        let editable = editable_of(w);
        for (i, day) in w.days.iter().enumerate() {
            let wd = nd(day).format("%u").to_string();
            let weekend = wd == "6" || wd == "7";
            let total: i64 = rs.iter().map(|r| r.per_day.get(i).copied().unwrap_or(0)).sum();
            if weekend && total == 0 { continue; }
            let label = fmt_day(day, "%a %-d %b");
            let day_rows: Vec<TsRow> = rs.iter().filter(|r| r.per_day.get(i).copied().unwrap_or(0) > 0 || (editable && !r.read_only && !weekend && extra.contains(&r.task_id))).cloned().collect();
            let empty_text = if *day >= future_from { "No time yet — future days stay empty." } else { "No time logged." };
            let lines = day_rows.into_iter().map(|r| {
                let s = r.per_day.get(i).copied().unwrap_or(0);
                let idx = cell;
                cell += 1;
                let (task_id, date) = (r.task_id.clone(), day.clone());
                let pill = if editable && !r.read_only {
                    let aria = format!("{}, {}, hours", r.label, label);
                    view! {
                        <input value=cell_fmt(s) inputmode="decimal" enterkeyhint="next" data-m-cell=idx aria-label=aria placeholder="–"
                            class="w-[88px] h-12 shrink-0 rounded-full bg-ink border border-line-strong text-center text-[15px] tabular-nums outline-none focus:border-2 focus:border-focus placeholder:text-faint"
                            on:focus=move |e| { if let Some(i) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { i.select(); } }
                            on:blur=move |e| {
                                let Some(el) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
                                let raw = el.value();
                                match parse_duration(&raw) {
                                    None => { ui.t.error(format!("“{raw}” isn't a duration. Try 1:30, 1.5 or 90m.")); el.set_value(&cell_fmt(s)); }
                                    Some(sec) if (sec - s).abs() < 30 => {}
                                    Some(sec) => ui.act("/api/time/day-total".into(), json!({ "taskId": task_id, "date": date, "seconds": sec }), Some("Hours saved".into()), || {}),
                                }
                            }
                            on:keydown=move |e: leptos::ev::KeyboardEvent| if e.key() == "Enter" {
                                e.prevent_default();
                                let next = document().query_selector(&format!("input[data-m-cell=\"{}\"]", idx + 1)).ok().flatten().and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok());
                                match next {
                                    Some(n) => { let _ = n.focus(); }
                                    None => { if let Some(el) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) { let _ = el.blur(); } }
                                }
                            } />
                    }.into_any()
                } else {
                    view! { <span class="w-[88px] shrink-0 text-center text-[15px] tabular-nums">{if s > 0 { hm(s) } else { "–".into() }}</span> }.into_any()
                };
                view! {
                    <div class="flex items-center gap-3">
                        <div class="flex-1 min-w-0">
                            <p class="text-[15px] leading-[1.5] font-semibold line-clamp-2">{r.label.clone()}</p>
                            {(!r.board.is_empty()).then(|| view! { <p class="text-[13px] leading-[1.5] text-muted truncate">{r.board.clone()}</p> })}
                        </div>
                        {pill}
                    </div>
                }
            }).collect::<Vec<_>>();
            let no_rows = lines.is_empty();
            cards.push(view! {
                <section aria-label=label.clone() class=format!("{M_CARD} px-4 py-3 flex flex-col gap-2") aria-busy=move || ui.pending.get().to_string()>
                    <div class="flex items-center justify-between min-h-8">
                        <h2 class="text-[17px] leading-[1.4] font-semibold">{label.clone()}</h2>
                        <span class="text-[15px] leading-[1.5] font-semibold tabular-nums">{hm(total)}</span>
                    </div>
                    {lines}
                    {no_rows.then(|| view! { <p class="text-[13px] leading-[1.5] text-muted">{empty_text}</p> })}
                </section>
            });
        }
    }
    let copy_n = first.last_week_rows;
    let first_week = StoredValue::new(first.week_start.clone());
    let copy = move |_| {
        let wk = first_week.get_value();
        ui.pending.set(true);
        spawn_local(async move {
            let r = api::post::<Value, _>("/api/time/copy-last-week", &json!({ "week": wk })).await;
            ui.pending.try_set(false);
            match r {
                Ok(v) => {
                    let ids: Vec<String> = v["taskIds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    rows.extra.update(|x| for id in ids { if !x.contains(&id) { x.push(id) } });
                    rows.copied.set(true);
                }
                Err(e) if e.signed_out() => {}
                Err(e) => ui.t.error(e.error),
            }
        });
    };
    view! {
        {cards}
        {any_editable.then(|| view! { <p class="text-[13px] leading-[1.5] text-faint">"Type 1:30, 1.5 or 90m. The keyboard’s Next key moves to the next row."</p> })}
        {(!pv).then(|| view! {
            <section aria-label="Week total" class=format!("{M_CARD} px-4 py-1 divide-y divide-line")>
                {[("Week total", week_total), ("Billable", first.billable_sec), ("Non-billable", (week_total - first.billable_sec).max(0))].into_iter().map(|(k, v)| view! {
                    <p class="flex justify-between py-3 text-[15px] leading-[1.5]"><span class="text-muted">{k}</span><span class="tabular-nums">{hm(v)}</span></p>
                }).collect_view()}
            </section>
        })}
        {(!by_task.is_empty()).then(|| view! {
            <section aria-labelledby="m-bytask" class=format!("{M_CARD} px-4 pt-3 pb-1")>
                <h2 id="m-bytask" class="text-[17px] leading-[1.4] font-semibold pb-1">"By task"</h2>
                <ul class="divide-y divide-line">
                    {by_task.into_iter().map(|(_, label, sec)| view! {
                        <li class="flex items-center gap-3 py-3 text-[15px] leading-[1.5]"><span class="flex-1 min-w-0 truncate text-muted">{label}</span><span class="tabular-nums">{hm(sec)}</span></li>
                    }).collect_view()}
                </ul>
            </section>
        })}
        {any_editable.then(|| view! {
            <div class="flex flex-wrap items-center gap-4">
                <button type="button" class=format!("{M_BTN_SECONDARY} px-5") on:click=move |_| adding_row.set(true)>
                    <span class="contents" inner_html=ui::fill(crate::fill::PLUS_CIRCLE, "size-5")></span>"Add row"
                </button>
                {move || (copy_n > 0 && !rows.copied.get()).then(|| view! {
                    <button type="button" disabled=move || ui.pending.get() class="min-h-11 text-[13px] font-semibold text-brand-text" on:click=copy>
                        {format!("Copy {copy_n} row{} from last week", if copy_n > 1 { "s" } else { "" })}
                    </button>
                })}
            </div>
        })}
    }
}

/// One line of the Entries card: what, when, hours, and the billable pill + delete when it can still change.
fn entry_line(e: TsEntry, ui: Ui) -> impl IntoView {
    let title = if e.source == "LEAVE" {
        format!("Time off — {}", e.note.clone().unwrap_or_default())
    } else {
        format!("{}{}{}", e.title.clone().unwrap_or_else(|| "(deleted task)".into()), if e.running { " — timer" } else { "" }, e.note.as_ref().map(|n| format!(" — {n}")).unwrap_or_default())
    };
    let kind = if e.running { "running" } else if e.source == "MANUAL" { "manual" } else if e.source == "LEAVE" { "leave" } else { "timer" };
    let inner = if e.billable { "h-8 px-3 rounded-full grid place-items-center text-[13px] font-medium bg-brand-subtle border border-selected text-fg" } else { "h-8 px-3 rounded-full grid place-items-center text-[13px] font-medium bg-ink border border-line-strong text-muted" };
    let bill_text = if e.billable { "Billable" } else { "Non-billable" };
    let (id, id2, billable) = (e.id.clone(), e.id.clone(), e.billable);
    view! {
        <li class="flex items-center gap-2 py-2.5">
            <div class="flex-1 min-w-0">
                <p class="text-[13px] leading-[1.4] font-semibold line-clamp-2">{title}</p>
                <p class="text-[13px] leading-[1.5] text-muted truncate">{format!("{} · {kind}", e.when)}</p>
            </div>
            <span class=if e.running { "text-[15px] font-semibold tabular-nums shrink-0 text-brand-text" } else { "text-[15px] font-semibold tabular-nums shrink-0" }>{hm(e.sec)}</span>
            {(e.source != "LEAVE").then(|| if e.editable {
                view! {
                    <button type="button" disabled=move || ui.pending.get() aria-pressed=billable.to_string()
                        aria-label=if billable { "Billable — tap to mark non-billable" } else { "Non-billable — tap to mark billable" }
                        on:click=move |_| ui.act(format!("/api/time/entries/{id}/billable"), json!({ "billable": !billable }), None, || {})
                        class="h-11 px-1 grid place-items-center shrink-0"><span class=inner>{bill_text}</span></button>
                    <button type="button" disabled=move || ui.pending.get() aria-label="Delete entry"
                        on:click=move |_| ui.act(format!("/api/time/entries/{id2}/delete"), json!({}), Some("Entry deleted".into()), || {})
                        class="size-11 shrink-0 grid place-items-center text-muted" inner_html=ui::fill(crate::fill::TRASH, "size-5")></button>
                }.into_any()
            } else {
                view! { <span class="h-11 px-1 grid place-items-center shrink-0"><span class=inner>{bill_text}</span></span> }.into_any()
            })}
        </li>
    }
}

/// Sheet – Submit pay period: the totals, gaps and days still to come, then Submit / Keep editing.
#[component]
fn SubmitSheet(s: TsSubmit, period: String, ui: Ui, close: Callback<()>) -> impl IntoView {
    let total = s.week1_sec + s.week2_sec;
    let w1 = week_range(&period, true);
    let w2 = week_range(&add_iso(&period, 7), true);
    let mut rows: Vec<(String, String)> = vec![
        ("Total".into(), hm(total)),
        ("Billable".into(), hm(s.billable_sec)),
        (format!("Week 1 · {w1}"), hm(s.week1_sec)),
        (format!("Week 2 · {w2}"), hm(s.week2_sec)),
        ("Gaps".into(), {
            let empty = match s.empty_days { 0 => None, 1 => Some("1 day without time".to_string()), n => Some(format!("{n} days without time")) };
            match (s.gaps.first(), empty) {
                (Some(g), e) => format!("{} · {}{}", s.gaps.len(), g.rsplit_once(" (").map(|x| x.0).unwrap_or(g), e.map(|e| format!(" · {e}")).unwrap_or_default()),
                (None, Some(e)) => e,
                (None, None) => "None".into(),
            }
        }),
    ];
    if !s.under.is_empty() {
        rows.push(("Under the daily target".into(), format!("{}{}", s.under.iter().take(2).cloned().collect::<Vec<_>>().join(", "), if s.under.len() > 2 { format!(" +{}", s.under.len() - 2) } else { String::new() })));
    }
    if let Some(f) = &s.future { rows.push(("Days still to come".into(), f.clone())); }
    let note = format!("{}{}",
        if s.self_approve { "Owner timesheets are recorded without approval and lock for payroll straight away." } else { "Your hours lock for editing once you submit. If something needs a change, your approver sends it back with a note." },
        if s.future.is_some() { " Submitting early locks the days still to come." } else { "" });
    let ok = if s.self_approve { "Pay period recorded" } else { "Timesheet submitted for approval" };
    view! {
        <MSheet on_close=close title=format!("Submit {}?", s.label)>
            <div class="px-5 pb-2 flex flex-col">
                <dl class="flex flex-col">
                    {rows.into_iter().map(|(k, v)| view! {
                        <div class="flex items-start justify-between gap-4 py-2.5 text-[15px] leading-[1.5]"><dt class="text-muted">{k}</dt><dd class="text-right tabular-nums">{v}</dd></div>
                    }).collect_view()}
                </dl>
                <p class="text-[13px] leading-[1.5] text-muted pt-1">{note}</p>
                <div class="flex flex-col gap-3 pt-4">
                    <button type="button" autofocus=true class=sheet_btn("primary") disabled=move || ui.pending.get()
                        on:click=move |_| ui.act("/api/time/submit".into(), json!({ "period": period.clone() }), Some(ok.into()), move || close.run(()))>"Submit"</button>
                    <button type="button" class=sheet_btn("secondary") on:click=move |_| close.run(())>"Keep editing"</button>
                </div>
            </div>
        </MSheet>
    }
}
