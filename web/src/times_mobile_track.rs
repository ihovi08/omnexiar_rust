//! Track on phones (src/components/mobile/times/MobileTrack.tsx): Figma Mobile Screens → Times: Track — Tracking
//! (2580:15963), Track — Not tracking (2580:16280), Sheet – Add time (2580:16961), Sheet – Fill gap (2580:17220) and the
//! pushed Edit entry screen. Same data as the desktop Track tab (/api/times/track).
use super::*;

/// MobileTrack dueLabel: today is red here, the rest of the week amber.
fn m_due(due: &Option<String>, today: &str) -> Option<(String, &'static str)> {
    let due = ui::ymd(due.as_deref()?);
    let diff = (nd(&due) - nd(today)).num_days();
    Some(if diff < 0 {
        ("Overdue".into(), "red")
    } else if diff == 0 {
        ("Due today".into(), "red")
    } else if diff < 7 {
        (format!("Due {}", fmt_day(&due, "%a")), "amber")
    } else {
        (format!("Due {}", fmt_day(&due, "%-d %b")), "muted")
    })
}

// Actions-sheet icons (Lucide), so every row has the same icon tile.
const I_MOVE: &str = r#"<path d="m16 3 4 4-4 4"/><path d="M20 7H4"/><path d="m8 21-4-4 4-4"/><path d="M4 17h16"/>"#;
const I_BILL: &str = r#"<circle cx="12" cy="12" r="10"/><path d="M16 8h-6a2 2 0 1 0 0 4h4a2 2 0 1 1 0 4H8"/><path d="M12 18V6"/>"#;
const I_NOBILL: &str = r#"<circle cx="12" cy="12" r="10"/><path d="m4.9 4.9 14.2 14.2"/>"#;
const I_COPY: &str = r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#;

#[component]
pub fn TrackPhone(tabs: Tabs, desc: Signal<String>) -> impl IntoView {
    let q = use_query_map();
    let day = Memo::new(move |_| q.with(|q| q.get("day")));
    let entry = Memo::new(move |_| q.with(|q| q.get("entry")));
    let data = RwSignal::new(None::<Track>);
    let error = RwSignal::new(None::<String>);
    let load = move || {
        let url = match day.get_untracked() {
            Some(d) => format!("/api/times/track?day={d}"),
            None => "/api/times/track".to_string(),
        };
        api::load::<Track>(&url, move |r| match r {
                Ok(t) => { data.try_set(Some(t)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    let reload = Callback::new(move |_| load());
    Effect::new(move |_| {
        day.with(|_| ());
        load();
    });
    let ui = Ui::new(reload);
    let actions = RwSignal::new(false);
    // Pushed "Edit entry" screen: /timesheet?tab=track&day=…&entry=<id>
    let editing = Memo::new(move |_| {
        let id = entry.get()?;
        data.with(|d| d.as_ref().filter(|d| !d.locked()).and_then(|d| d.entries.iter().find(|e| e.id == id && e.source != "LEAVE").map(|e| e.id.clone())))
    });
    let tabs = StoredValue::new(tabs);
    view! {
        {move || match editing.get() {
            Some(id) => {
                let (e, tasks, back) = data.with_untracked(|d| {
                    let d = d.as_ref().expect("loaded");
                    (d.entries.iter().find(|e| e.id == id).cloned().expect("found"), d.tasks.clone(), track_href(&d.day))
                });
                view! { <EntryEditor entry=e tasks=tasks back=back done=reload /> }.into_any()
            }
            None => view! {
                <SectionTabs tabs=tabs.get_value() active="track" description=desc />
                {move || match (data.get(), error.get()) {
                    (Some(d), _) => track_body(d, ui, actions).into_any(),
                    (None, Some(e)) => view! { <p class="md:hidden px-4 pt-4 text-sm text-delayed" role="alert">{e}</p> }.into_any(),
                    (None, None) => view! { <div class="md:hidden px-4 pt-4"><crate::ui::SkelRows rows=5 /></div> }.into_any(),
                }}
            }.into_any(),
        }}
        {move || ui.picker.get().map(|p| {
            let (tasks, running) = data.with_untracked(|d| d.as_ref().map(|d| (d.tasks.clone(), d.running.is_some())).unwrap_or_default());
            let n = ui.selected.get_untracked().len();
            let title = match &p {
                Picker::Start => if running { "Switch task".to_string() } else { "Start a timer".into() },
                Picker::Fill(f, t) => format!("Fill {} – {}", clock(f), clock(t)),
                Picker::Move => format!("Move {n} {} to…", plural(n, "entry", "entries")),
            };
            let caption = (p == Picker::Start).then(|| "The timer starts on the task you pick.".to_string());
            let pick = Callback::new(move |t: TaskOpt| match p.clone() {
                Picker::Start => ui.act(format!("/api/tasks/{}/timer/start", t.id), json!({}), Some(format!("Tracking “{}”", t.title)), timer_changed),
                Picker::Fill(from, to) => ui.act("/api/time/log".into(), json!({ "taskId": t.id, "start": from, "end": to }), Some("Gap filled".into()), || {}),
                Picker::Move => ui.bulk(json!({ "ids": ui.selected.get_untracked(), "op": "move", "taskId": t.id })),
            });
            let close = Callback::new(move |_| ui.picker.set(None));
            match caption {
                Some(c) => view! { <TaskPickerSheet title=title caption=c tasks=tasks pick=pick close=close /> }.into_any(),
                None => view! { <TaskPickerSheet title=title tasks=tasks pick=pick close=close /> }.into_any(),
            }
        })}
        {move || ui.adding.get().then(|| {
            let (tasks, day) = data.with_untracked(|d| d.as_ref().map(|d| (d.tasks.clone(), d.day.clone())).unwrap_or_default());
            view! { <AddTimeSheet tasks=tasks preset=AddPreset::day(&day) close=Callback::new(move |_| ui.adding.set(false)) done=reload /> }
        })}
        {move || actions.get().then(|| {
            let (n, sec, day) = data.with_untracked(|d| d.as_ref().map(|d| {
                let sel = ui.selected.get_untracked();
                (sel.len(), d.entries.iter().filter(|e| sel.contains(&e.id)).map(|e| e.sec).sum::<i64>(), d.day.clone())
            }).unwrap_or_default());
            let close = Callback::new(move |_| actions.set(false));
            let ids = move || ui.selected.get_untracked();
            view! {
                <MSheet on_close=close title=format!("{n} selected · {}", hm(sec)) header="plain" cancel_label="Cancel">
                    <MRow label="Move to task" icon=ui::lucide(I_MOVE, "") close=close on_click=Callback::new(move |_| ui.picker.set(Some(Picker::Move))) />
                    <MRow label="Mark billable" icon=ui::lucide(I_BILL, "") close=close on_click=Callback::new(move |_| ui.bulk(json!({ "ids": ids(), "op": "billable", "billable": true }))) />
                    <MRow label="Mark non-billable" icon=ui::lucide(I_NOBILL, "") close=close on_click=Callback::new(move |_| ui.bulk(json!({ "ids": ids(), "op": "billable", "billable": false }))) />
                    <MRow label="Duplicate" icon=ui::lucide(I_COPY, "") close=close on_click=Callback::new(move |_| ui.bulk(json!({ "ids": ids(), "op": "duplicate", "date": day.clone() }))) />
                    <MRow label=if n == 1 { "Delete entry".to_string() } else { format!("Delete {n} entries") } icon=ui::fill(crate::fill::TRASH, "") destructive=true close=close
                        on_click=Callback::new(move |_| ui.confirm_delete.set(true)) />
                </MSheet>
            }
        })}
        {move || ui.confirm_delete.get().then(|| {
            let n = ui.selected.get_untracked().len();
            view! {
                <ConfirmSheet title=format!("Delete {n} {}?", plural(n, "entry", "entries")) body="This can’t be undone." confirm_label="Delete" danger=true
                    on_confirm=Callback::new(move |_| { ui.confirm_delete.set(false); ui.bulk(json!({ "ids": ui.selected.get_untracked(), "op": "delete" })); })
                    on_cancel=Callback::new(move |_| ui.confirm_delete.set(false)) />
            }
        })}
    }
}

fn track_body(d: Track, ui: Ui, actions: RwSignal<bool>) -> impl IntoView {
    let locked = d.locked();
    let href = |day: &str| track_href(day);
    let mut items: Vec<(String, Option<Entry>, Option<Gap>)> = d.entries.iter().map(|e| (e.start.clone(), Some(e.clone()), None)).collect();
    items.extend(d.gaps.iter().map(|g| (g.from.clone(), None, Some(g.clone()))));
    items.sort_by(|a, b| ui::ms(&b.0).partial_cmp(&ui::ms(&a.0)).unwrap_or(std::cmp::Ordering::Equal));
    let day_sec = d.days.iter().find(|x| x.iso == d.day).map(|x| x.sec).unwrap_or(0);
    let week_end = add_iso(&d.week_start, 6);
    let week_label = format!("{} – {}",
        fmt_day(&d.week_start, if d.week_start[5..7] != week_end[5..7] { "%-d %b" } else { "%-d" }),
        fmt_day(&week_end, "%-d %b %Y"));
    let has_entries = !d.entries.is_empty();
    let n_gaps = d.gaps.len();
    let empty = items.is_empty();
    let is_today = d.day == d.today;
    let day = d.day.clone();
    let sec_of = StoredValue::new(d.entries.iter().map(|e| (e.id.clone(), e.sec)).collect::<Vec<_>>());
    let sel_sec = move || { let s = ui.selected.get(); sec_of.with_value(|v| v.iter().filter(|x| s.contains(&x.0)).map(|x| x.1).sum::<i64>()) };
    view! {
        <div class=M_PAGE>
            <Hero d=d.clone() ui=ui />

            // Week strip
            <section aria-label="Week" class=format!("{M_CARD} px-2 pt-2 pb-3 flex flex-col gap-2")>
                {period_nav(href(&add_iso(&d.week_start, -7)), href(&add_iso(&d.week_start, 7)), week_label, "")}
                <nav aria-label="Days" class="grid grid-cols-7 gap-1">
                    {d.days.iter().map(|x| {
                        let on = x.iso == d.day;
                        let name_cls = if on { "text-[13px] leading-[1.5] text-white" } else if x.iso == d.today { "text-[13px] leading-[1.5] text-brand-text" } else { "text-[13px] leading-[1.5] text-muted" };
                        view! {
                            <a href=href(&x.iso) aria-current=on.then_some("date")
                                class=if on { "rounded-xl py-2 flex flex-col items-center gap-0.5 min-h-11 bg-brand text-white" } else { "rounded-xl py-2 flex flex-col items-center gap-0.5 min-h-11 active:bg-surface-2" }>
                                <span class=name_cls>{day_name(&x.iso)}</span>
                                <span class="text-[15px] leading-[1.5] font-semibold">{day_num(&x.iso)}</span>
                                <span class=if on { "text-[13px] leading-[1.5] tabular-nums text-white" } else { "text-[13px] leading-[1.5] tabular-nums text-muted" }>{if x.sec > 0 { hm(x.sec) } else { "—".into() }}</span>
                            </a>
                        }
                    }).collect_view()}
                </nav>
            </section>

            {(!locked).then(|| view! {
                <div class="grid grid-cols-2 gap-3 w-full">
                    <button type="button" class=M_BTN_SECONDARY on:click=move |_| ui.adding.set(true)>
                        <span class="contents" inner_html=ui::fill(crate::fill::PLUS_CIRCLE, "size-5")></span>"Add time"
                    </button>
                    <button type="button" class=move || if ui.selecting.get() { M_BTN_PRIMARY } else { M_BTN_SECONDARY } aria-pressed=move || ui.selecting.get().to_string()
                        disabled=move || !has_entries && !ui.selecting.get()
                        on:click=move |_| if ui.selecting.get_untracked() { ui.done() } else { ui.selecting.set(true) }>
                        {move || if ui.selecting.get() { "Done" } else { "Select" }}
                    </button>
                </div>
            })}

            <div class="w-full">
                <h2 class="text-[17px] leading-[1.4] font-semibold">{long_day(&d.day)}</h2>
                <p class="text-[13px] leading-[1.5] text-muted">{format!("{} tracked{}", hm(day_sec), if n_gaps > 0 { format!(" · {n_gaps} gap{}", if n_gaps == 1 { "" } else { "s" }) } else { String::new() })}</p>
                {locked.then(|| view! {
                    <p class="text-[13px] leading-[1.5] text-muted mt-1">{format!("Pay period {} – {} is {} and locked.", short_date(&d.period.start), short_date(&d.period.end), if d.period.status == "APPROVED" { "approved" } else { "submitted" })}</p>
                })}
            </div>

            {if empty {
                view! {
                    <section class=format!("{M_CARD} p-6 text-center flex flex-col items-center gap-1")>
                        <p class="text-[15px] leading-[1.5] font-semibold">{if is_today { "Nothing tracked yet today" } else { "Nothing tracked this day" }}</p>
                        <p class="text-[13px] leading-[1.5] text-muted">"Tap Start a timer above, or Add time for work you already did."</p>
                    </section>
                }.into_any()
            } else {
                view! {
                    <ol aria-label="Entries" class=format!("{M_CARD} px-4 py-1 flex flex-col")>
                        {items.into_iter().map(|(_, e, g)| match (e, g) {
                            (_, Some(g)) => view! {
                                <li class="my-2 rounded-xl bg-warning/10 p-2 pl-3 flex items-center gap-2">
                                    <p class="flex-1 text-[13px] leading-[1.5] text-warning">{format!("Untracked {} – {} · {} min", clock(&g.from), clock(&g.to), (g.sec as f64 / 60.0).round())}</p>
                                    {(!locked).then(|| { let (f, t) = (g.from.clone(), g.to.clone()); view! {
                                        <button type="button" on:click=move |_| ui.picker.set(Some(Picker::Fill(f.clone(), t.clone())))
                                            class="h-11 px-4 rounded-full bg-brand-subtle text-brand-text text-[13px] font-semibold">"Fill gap"</button>
                                    } })}
                                </li>
                            }.into_any(),
                            (Some(e), None) => {
                                let editable = !locked && e.source != "LEAVE";
                                let link = editable.then(|| format!("{}&entry={}", track_href(&day), e.id));
                                entry_row(e, link, editable, ui).into_any()
                            }
                            _ => ().into_any(),
                        }).collect_view()}
                    </ol>
                }.into_any()
            }}
            {(!locked && !empty).then(|| view! { <p class="text-[13px] leading-[1.5] text-faint">"Tap an entry to edit or delete it. Press and hold to select."</p> })}

            // While selecting, leave room so the floating bar never covers the last selected row.
            {move || ui.selecting.get().then(|| view! { <div class="h-16 shrink-0" aria-hidden="true"></div> })}
            {move || (ui.selecting.get() && !ui.selected.with(|s| s.is_empty())).then(|| view! {
                <div role="toolbar" aria-label="Selected entries" class=format!("{M_STICKY} w-full rounded-full bg-surface-2 border border-line-strong shadow-elev-2 pl-5 pr-1.5 py-1.5 flex items-center gap-2")>
                    <span class="flex-1 text-[15px] font-semibold">{move || format!("{} selected · {}", ui.selected.with(|s| s.len()), hm(sel_sec()))}</span>
                    <button type="button" class=format!("{M_BTN_PRIMARY} min-h-11 px-5") disabled=move || ui.pending.get() on:click=move |_| actions.set(true)>"Actions"</button>
                </div>
            })}

            {pick_up_next(&d, ui)}
            {pay_period(&d, locked)}
        </div>
    }
}

#[component]
fn Hero(d: Track, ui: Ui) -> impl IntoView {
    let switch = move |_| ui.picker.set(Some(Picker::Start));
    let Some(r) = d.running.clone() else {
        return view! {
            <section aria-label="Not tracking" class=format!("{M_CARD} p-4 flex flex-col gap-2.5")>
                <h2 class="text-[17px] leading-[1.4] font-semibold">"Not tracking"</h2>
                <p class="text-[15px] leading-[1.5] text-muted">"Pick a task to start the clock"</p>
                <p class="text-[13px] leading-[1.5] text-muted">"Time is tracked against your board tasks, so it lands on the right project, client and pay period."</p>
                <button type="button" class=format!("{M_BTN_PRIMARY} w-full") on:click=switch disabled=move || ui.pending.get()>
                    <span class="contents" inner_html=svg(PLAY_FILL, "size-5")></span>"Start a timer"
                </button>
            </section>
        }.into_any();
    };
    let now = RwSignal::new(js_sys::Date::now());
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(js_sys::Date::now()); }, std::time::Duration::from_secs(1)) {
        on_cleanup(move || h.clear());
    }
    let start_ms = ui::ms(&r.start);
    let elapsed = move || (((now.get() - start_ms) / 1000.0).max(0.0)) as i64;
    let elapsed_txt = move || {
        let s = ui::fmt_duration(elapsed(), true);
        if s.starts_with('0') && s.as_bytes().get(2) == Some(&b':') { s[1..].to_string() } else { s }
    };
    let t = r.task.clone();
    let due = t.as_ref().and_then(|t| m_due(&t.due, &d.today));
    let chip = |tone: &str| format!("inline-flex items-center gap-1 rounded-full bg-hover px-2 py-0.5 text-xs leading-[1.5] whitespace-nowrap {}", match tone {
        "green" => "text-delivered", "amber" => "text-warning", "red" => "text-delayed", _ => "text-muted",
    });
    let stop = move |_| ui.act("/api/timer/stop".into(), json!({}), None, timer_changed);
    view! {
        <section aria-label="Now tracking" class="w-full rounded-2xl bg-brand-subtle border border-selected p-4 flex flex-col gap-2.5">
            <p class="text-[13px] leading-[1.3] font-semibold text-brand-text">"Now tracking"</p>
            <h2 class="text-xl leading-[1.3] font-semibold">
                {match t.as_ref() {
                    Some(t) => view! { <a href=format!("/boards/{}?task={}", t.board_id, t.id)>{t.title.clone()}</a> }.into_any(),
                    None => view! { "Timer without a task" }.into_any(),
                }}
            </h2>
            {t.as_ref().map(|t| view! {
                <div class="flex flex-wrap gap-1.5">
                    <span class=format!("{} max-w-full", chip("muted"))><span class="truncate">{[Some(t.board.clone()), t.client.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ")}</span></span>
                    <span class=chip(if r.billable { "green" } else { "muted" })>{if r.billable { "Billable" } else { "Non-billable" }}</span>
                    {due.clone().map(|(text, tone)| view! { <span class=chip(tone)>{text.replacen("Due ", "due ", 1)}</span> })}
                </div>
            })}
            <p class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums text-brand-text" role="timer"
                aria-label=move || format!("Elapsed {}", ui::fmt_duration(elapsed(), false))>{elapsed_txt}</p>
            <p class="text-[13px] leading-[1.5] text-muted">{format!("since {} · {} today", clock(&r.start), hm(d.today_stats.sec))}</p>
            {t.as_ref().filter(|t| t.checklist.total > 0).map(|t| view! {
                <p class="flex items-start gap-2 text-[13px] leading-[1.5] text-muted">
                    <span class="contents" inner_html=icon(SQUARE_CHECK, "size-4 mt-0.5 shrink-0")></span>
                    <span>{format!("Checklist {} of {}{}", t.checklist.done, t.checklist.total, t.checklist.next.as_ref().map(|n| format!(" · Next: {n}")).unwrap_or_default())}</span>
                </p>
            })}
            <button type="button" class=format!("{M_BTN_PRIMARY} w-full") on:click=stop disabled=move || ui.pending.get()>
                <span class="contents" inner_html=svg(SQUARE_FILL, "size-4")></span>"Stop"
            </button>
            <div class="grid gap-3 grid-cols-1">
                <button type="button" class=format!("{M_BTN_SECONDARY} bg-ink") on:click=switch disabled=move || ui.pending.get()>"Switch task"</button>
            </div>
        </section>
    }.into_any()
}

/// One entry: tap to edit (pushed screen), press and hold to select; a round check while selecting.
fn entry_row(e: Entry, href: Option<String>, selectable: bool, ui: Ui) -> impl IntoView {
    let running = e.end.is_none();
    let id = e.id.clone();
    let leave = e.source == "LEAVE";
    let title = if leave { format!("Time off{}", e.note.as_ref().map(|n| format!(" — {n}")).unwrap_or_default()) } else { e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "(deleted task)".into()) };
    let sub = if leave { String::new() } else { [e.note.clone(), e.task.as_ref().and_then(|t| t.board.clone())].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ") };
    let chips = !leave && (running || !e.billable || e.source == "MANUAL");
    let (billable, manual, start, sec) = (e.billable, e.source == "MANUAL", e.start.clone(), e.sec);
    let aria = format!("Edit {} · {} · {}", e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "entry".into()), clock(&start), hm(sec));
    let inner = move |selecting: bool, checked: bool| view! {
        {selecting.then(|| view! {
            <span aria-hidden="true" class=if checked { "size-[22px] shrink-0 self-center rounded-full grid place-items-center bg-brand" } else { "size-[22px] shrink-0 self-center rounded-full bg-hover" }>
                {checked.then(|| view! { <span class="text-[13px] leading-none text-white font-bold">"✓"</span> })}
            </span>
        })}
        <span class=if running { "w-11 shrink-0 text-[13px] leading-[1.3] font-semibold tabular-nums pt-[3px] text-brand-text" } else { "w-11 shrink-0 text-[13px] leading-[1.3] font-semibold tabular-nums pt-[3px] text-muted" }>{clock(&start)}</span>
        <span class="flex-1 min-w-0 flex flex-col gap-0.5">
            <span class="text-[15px] leading-[1.5] font-semibold truncate">{title.clone()}</span>
            {(!sub.is_empty()).then(|| view! { <span class="text-[13px] leading-[1.5] text-muted truncate">{sub.clone()}</span> })}
            {chips.then(|| view! {
                <span class="flex flex-wrap gap-1 pt-0.5">
                    {running.then(|| view! { <Chip tone="green">"running"</Chip> })}
                    {(!billable).then(|| view! { <Chip tone="muted">"Non-billable"</Chip> })}
                    {manual.then(|| view! { <Chip tone="muted">"manual"</Chip> })}
                </span>
            })}
        </span>
        <span class=if running { "shrink-0 text-[15px] leading-[1.5] font-semibold tabular-nums text-brand-text" } else { "shrink-0 text-[15px] leading-[1.5] font-semibold tabular-nums" }>{hm(sec)}</span>
    };
    let cls = |checked: bool| if checked { "py-2.5 flex items-start gap-3 w-full text-left select-none [-webkit-touch-callout:none] bg-brand-subtle -mx-4 px-4" } else { "py-2.5 flex items-start gap-3 w-full text-left select-none [-webkit-touch-callout:none]" };
    let timer = StoredValue::new(None::<TimeoutHandle>);
    let long_pressed = StoredValue::new(false);
    let clear = move || if let Some(h) = timer.get_value() { h.clear(); timer.set_value(None); };
    let ids = StoredValue::new(id);
    let inner = StoredValue::new_local(inner);
    move || {
        let selecting = ui.selecting.get() && selectable;
        let checked = ids.with_value(|id| ui.selected.with(|s| s.contains(id)));
        let body = inner.with_value(|f| f(selecting, checked));
        if selecting {
            view! {
                <li><button type="button" aria-pressed=checked.to_string() class=cls(checked)
                    on:click=move |_| ids.with_value(|id| ui.selected.update(|s| if let Some(i) = s.iter().position(|x| x == id) { s.remove(i); } else { s.push(id.clone()); }))>{body}</button></li>
            }.into_any()
        } else if let Some(h) = href.clone() {
            view! {
                <li>
                    <a href=h class=cls(false) aria-label=aria.clone()
                        on:pointerdown=move |_| {
                            long_pressed.set_value(false);
                            clear();
                            if let Ok(t) = set_timeout_with_handle(move || {
                                long_pressed.set_value(true);
                                ui.selecting.set(true);
                                ids.with_value(|id| ui.selected.update(|s| if !s.contains(id) { s.push(id.clone()) }));
                            }, std::time::Duration::from_millis(500)) { timer.set_value(Some(t)); }
                        }
                        on:pointerup=move |_| clear() on:pointerleave=move |_| clear() on:pointercancel=move |_| clear()
                        on:contextmenu=move |ev| ev.prevent_default()
                        on:click=move |ev| if long_pressed.get_value() { ev.prevent_default(); }>{body}</a>
                </li>
            }.into_any()
        } else {
            view! { <li class=cls(false)>{body}</li> }.into_any()
        }
    }
}

fn pick_up_next(d: &Track, ui: Ui) -> impl IntoView {
    let running_id = d.running.as_ref().and_then(|r| r.task.as_ref().map(|t| t.id.clone()));
    let today = d.today.clone();
    let empty = d.next.is_empty();
    view! {
        <section aria-labelledby="m-next" class=format!("{M_CARD} p-4 flex flex-col gap-3")>
            <div>
                <h2 id="m-next" class="text-xl leading-[1.3] font-semibold">"Pick up next"</h2>
                <p class="text-[13px] leading-[1.5] text-muted">"My tasks"</p>
            </div>
            <ul class="flex flex-col gap-1">
                {d.next.iter().map(|t| {
                    let due = m_due(&t.due, &today);
                    let is_running = running_id.as_deref() == Some(t.id.as_str());
                    let (id, title) = (t.id.clone(), t.title.clone());
                    view! {
                        <li class="flex items-center gap-3 py-1.5">
                            <button type="button" aria-label=if is_running { format!("{} is running", t.title) } else { format!("Start timer on {}", t.title) }
                                disabled=move || ui.pending.get() || is_running
                                on:click=move |_| ui.act(format!("/api/tasks/{id}/timer/start"), json!({}), Some(format!("Tracking “{title}”")), timer_changed)
                                class="size-11 shrink-0 grid place-items-center disabled:opacity-50">
                                <span class="size-9 rounded-full bg-ink border border-line-strong grid place-items-center" inner_html=svg(PLAY_FILL, "size-4")></span>
                            </button>
                            <a href=format!("/boards/{}?task={}", t.board_id, t.id) class="flex-1 min-w-0 flex flex-col">
                                <span class="text-[15px] leading-[1.5] font-semibold line-clamp-2">{t.title.clone()}</span>
                                <span class="text-[13px] leading-[1.5] text-muted truncate">{t.board.clone()}</span>
                            </a>
                            {due.map(|(text, tone)| view! { <Chip tone=tone>{text}</Chip> })}
                        </li>
                    }
                }).collect_view()}
                {empty.then(|| view! { <li class="text-[13px] text-muted">"No open tasks are assigned to you."</li> })}
            </ul>
            <button type="button" on:click=move |_| ui.picker.set(Some(Picker::Start)) class="self-start min-h-11 flex items-center gap-2 text-[15px] font-semibold text-brand-text">
                <span class="contents" inner_html=icon(lucide::SEARCH, "size-4")></span>"Search any task to start a timer"
            </button>
        </section>
    }
}

fn pay_period(d: &Track, locked: bool) -> impl IntoView {
    let p = &d.period_stats;
    let c = &d.checks;
    let gaps = &d.today_stats.gaps;
    let pct = (p.sec as f64 / p.goal_sec.max(1) as f64 * 100.0).min(100.0);
    let days = |list: &[String]| -> String {
        if list.len() >= 3 { format!("{} – {}", day_name(&list[0]), day_name(&list[list.len() - 1])) } else { list.iter().map(|x| fmt_day(x, "%a %-d")).collect::<Vec<_>>().join(", ") }
    };
    let status = if d.period.status == "APPROVED" { "approved" } else { "submitted" };
    let mut rows: Vec<(bool, String)> = vec![];
    rows.push(if gaps.is_empty() { (true, "No gaps today".into()) } else {
        (false, format!("{} gap{} today · {}", gaps.len(), if gaps.len() == 1 { "" } else { "s" }, gaps.iter().take(2).map(|g| format!("{} – {}", clock(&g.from), clock(&g.to))).collect::<Vec<_>>().join(", ")))
    });
    rows.push(if c.empty_days.is_empty() { (true, "Every workday so far has time".into()) } else {
        (false, format!("{} {} no time yet", days(&c.empty_days), if c.empty_days.len() == 1 { "has" } else { "have" }))
    });
    rows.push(if c.overlaps > 0 { (false, format!("{} overlapping {} today", c.overlaps, if c.overlaps == 1 { "entry" } else { "entries" })) } else { (true, "No overlapping entries".into()) });
    if c.long_count > 0 { rows.push((false, format!("{} {} over {} h — forgotten timer?", c.long_count, if c.long_count == 1 { "entry is" } else { "entries are" }, c.flag_after_h))); }
    if c.missing_notes > 0 { rows.push((false, format!("{} {} a description", c.missing_notes, if c.missing_notes == 1 { "entry needs" } else { "entries need" }))); }
    view! {
        <section aria-labelledby="m-period" class=format!("{M_CARD} p-4 flex flex-col gap-3")>
            <div class="flex items-center justify-between gap-2">
                <h2 id="m-period" class="text-xl leading-[1.3] font-semibold">"Pay period"</h2>
                <a href="/timesheet?tab=sheet" class="min-h-11 flex items-center text-[13px] font-semibold text-brand-text">"Open timesheet"</a>
            </div>
            <p class="text-[13px] leading-[1.5] text-muted">{format!("{} – {} · {} of {} · submit {}", short_date(&d.period.start), short_date(&p.end), hm(p.sec), hm(p.goal_sec), fmt_day(&p.end, "%a %-d %b"))}</p>
            <div aria-hidden="true" class="h-1.5 rounded-full bg-track overflow-hidden"><div class="h-full rounded-full bg-brand" style=format!("width:{pct}%")></div></div>
            <p class="text-[13px] leading-[1.5] text-muted">
                {format!("Pay period {} – {} {}", short_date(&d.period.start), short_date(&d.period.end), if locked { format!("is {status} and locked.") } else { "is still open. Edits lock when it’s submitted.".into() })}
            </p>
            <p class="text-[13px] leading-[1.3] font-semibold">"Before you submit"</p>
            <ul class="flex flex-col gap-2">{rows.into_iter().map(|(ok, t)| check_row(ok, t)).collect_view()}</ul>
        </section>
    }
}
