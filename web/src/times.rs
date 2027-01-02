//! Times (src/app/(app)/timesheet/page.tsx) with the Track tab (src/components/timesheet/TrackClient.tsx, times-ui.tsx).
//! Every Times tab is ported except My expenses, which still shows the "not in the Rust build yet" note.
use crate::api;
use crate::projects::Modal;
use crate::ui::{self, lucide, lucide as icon, toasts, Confirm, Svg, Toasts};
use chrono::{Duration, NaiveDate};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{json, Value};

mod reports;
use reports::ReportsTab;
// Phone layouts (below md) for Track, Calendar, Timesheet and Approvals, plus the section tabs on every tab.
#[path = "times_mobile.rs"]
mod mobile;

// ───────────── Data (GET /api/times/tabs, /api/times/track) ─────────────

#[derive(Clone, Deserialize, Default)]
struct Tabs {
    mine: Vec<String>,
    team: Vec<String>,
    expenses: bool,
    waiting: i64,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskOpt {
    id: String,
    title: String,
    board: String,
    board_id: String,
    color: String,
    mine: bool,
}
#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ETask {
    id: String,
    title: Option<String>,
    board: Option<String>,
    color: Option<String>,
}
#[derive(Clone, Deserialize, PartialEq)]
struct Entry {
    id: String,
    start: String,
    end: Option<String>,
    sec: i64,
    note: Option<String>,
    billable: bool,
    source: String,
    task: Option<ETask>,
}
#[derive(Clone, Deserialize, PartialEq)]
struct Gap {
    from: String,
    to: String,
    sec: i64,
}
#[derive(Clone, Deserialize)]
struct Day {
    iso: String,
    sec: i64,
    #[serde(default)]
    holiday: Option<String>,
}
#[derive(Clone, Deserialize)]
struct Checklist {
    done: i64,
    total: i64,
    next: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RTask {
    id: String,
    title: String,
    board_id: String,
    board: String,
    color: String,
    client: Option<String>,
    status: String,
    due: Option<String>,
    checklist: Checklist,
}
#[derive(Clone, Deserialize)]
struct Running {
    start: String,
    billable: bool,
    task: Option<RTask>,
}
#[derive(Clone, Deserialize)]
struct BoardSec {
    name: String,
    color: String,
    sec: i64,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TodayStats {
    sec: i64,
    goal_sec: i64,
    boards: Vec<BoardSec>,
    gaps: Vec<Gap>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeriodStats {
    sec: i64,
    goal_sec: i64,
    end: String,
    #[serde(default)]
    line: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Checks {
    empty_days: Vec<String>,
    long_count: i64,
    flag_after_h: i64,
    overlaps: i64,
    missing_notes: i64,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NextTask {
    id: String,
    title: String,
    board_id: String,
    board: String,
    color: String,
    due: Option<String>,
}
#[derive(Clone, Deserialize)]
struct Period {
    start: String,
    end: String,
    #[serde(default)]
    status: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    day: String,
    today: String,
    week_start: String,
    days: Vec<Day>,
    entries: Vec<Entry>,
    gaps: Vec<Gap>,
    running: Option<Running>,
    today_stats: TodayStats,
    period_stats: PeriodStats,
    checks: Checks,
    next: Vec<NextTask>,
    tasks: Vec<TaskOpt>,
    period: Period,
}
impl Track {
    fn locked(&self) -> bool { self.period.status == "SUBMITTED" || self.period.status == "APPROVED" }
    fn period_label(&self) -> String {
        let (s, e) = (short_date(&self.period.start), short_date(&self.period.end));
        if self.locked() {
            let st = if self.period.status == "APPROVED" { "approved" } else { "submitted" };
            format!("Pay period {s} – {e} is {st} and locked.")
        } else {
            format!("Pay period {s} – {e} is still open. Edits lock when it’s submitted.")
        }
    }
}

// ───────────── Formatting (times-ui.tsx) ─────────────

/// formatHM: "1:30", minutes rounded like Math.round(sec / 60).
fn hm(sec: i64) -> String {
    let m = (sec.max(0) + 30) / 60;
    format!("{}:{:02}", m / 60, m % 60)
}
fn clock(iso: &str) -> String { ui::hh_mm(iso) }
fn nd(iso: &str) -> NaiveDate { NaiveDate::parse_from_str(iso, "%Y-%m-%d").unwrap_or_default() }
fn day_name(iso: &str) -> String { nd(iso).format("%a").to_string() }
fn day_num(iso: &str) -> String { nd(iso).format("%-d").to_string() }
fn short_date(iso: &str) -> String { format!("{} {}", day_num(iso), ui::MONTHS[nd(iso).format("%m").to_string().parse::<usize>().unwrap_or(1) - 1]) }
fn long_day(iso: &str) -> String { nd(iso).format("%A %-d %B").to_string() }
fn add_iso(iso: &str, n: i64) -> String { (nd(iso) + Duration::days(n)).format("%Y-%m-%d").to_string() }
fn plural(n: usize, one: &str, many: &str) -> String { if n == 1 { one.into() } else { many.into() } }
fn track_href(day: &str) -> String { format!("/timesheet?tab=track&day={day}") }

/// "Overdue", "Due today", "Due Fri", "Due 3 Jan" with its tone.
fn due_label(due: &Option<String>, today: &str) -> Option<(String, &'static str)> {
    let due = ui::ymd(due.as_deref()?);
    let diff = (nd(&due) - nd(today)).num_days();
    Some(if diff < 0 {
        ("Overdue".into(), "red")
    } else if diff == 0 {
        ("Due today".into(), "amber")
    } else if diff < 7 {
        (format!("Due {}", day_name(&due)), if diff <= 2 { "amber" } else { "muted" })
    } else {
        (format!("Due {}", short_date(&due)), "muted")
    })
}

#[component]
fn BoardChip(#[prop(into)] name: String, #[prop(into)] color: String, #[prop(optional)] class: &'static str) -> impl IntoView {
    view! {
        <span class=format!("inline-flex items-center gap-1.5 rounded-full bg-hover px-2 py-0.5 text-xs leading-[1.5] text-muted whitespace-nowrap max-w-full {class}")>
            <span aria-hidden="true" class="size-2 rounded-[2px] shrink-0" style=format!("background:{color}")></span>
            <span class="truncate">{name}</span>
        </span>
    }
}

#[component]
fn Chip(tone: &'static str, children: Children) -> impl IntoView {
    let c = match tone {
        "green" => "text-delivered",
        "amber" => "text-warning",
        "blue" => "text-brand-soft",
        "red" => "text-delayed",
        _ => "text-muted",
    };
    view! { <span class=format!("inline-flex items-center gap-1 rounded-full bg-hover px-2 py-0.5 text-xs leading-[1.5] whitespace-nowrap {c}")>{children()}</span> }
}

fn bill_chip(billable: bool) -> impl IntoView {
    view! { <Chip tone=if billable { "green" } else { "muted" }>{if billable { "Billable" } else { "Non-billable" }}</Chip> }
}

// ───────────── Page shell ─────────────

const LABELS: [(&str, &str); 8] = [
    ("track", "Track"), ("calendar", "Calendar"), ("sheet", "Timesheet"), ("reports", "Reports"),
    ("team", "Team"), ("planning", "Planning"), ("timeoff", "Time off"), ("approvals", "Approvals"),
];
fn label(tab: &str) -> &'static str { LABELS.iter().find(|l| l.0 == tab).map(|l| l.1).unwrap_or("Track") }
fn subtitle(tab: &str) -> &'static str {
    match tab {
        "calendar" => "Drag across empty time to log it against a task. Click an entry to edit it.",
        "sheet" => "Time from task timers and manual entries, submitted every two weeks for approval.",
        "planning" => "Who is booked, who is free, and where capacity runs out over the next 6 weeks.",
        "timeoff" => "Leave, sick days and public holidays — feeds capacity planning and pay periods automatically.",
        "team" => "See who is working right now, what they are on, and their hours for the current two-week pay period.",
        "approvals" => "Timesheets are submitted once per two-week pay period. Approve or send back time for the people assigned to you.",
        "reports" => "",
        _ => "Track against your board tasks. Gaps show up before you submit.",
    }
}

#[component]
pub fn TimesPage() -> impl IntoView {
    let q = use_query_map();
    let tabs = RwSignal::new(None::<Result<Tabs, String>>);
    let load_tabs = move || api::load::<Tabs>("/api/times/tabs", move |r| match r {
            Ok(t) => { tabs.try_set(Some(Ok(t))); }
            Err(e) if e.signed_out() => {}
            Err(e) => { tabs.try_set(Some(Err(e.error))); }
        });
    load_tabs();
    // Approvals refreshes the tab row's waiting count after a review.
    provide_context(TabsReload(Callback::new(move |_| load_tabs())));
    let tab = Memo::new(move |_| {
        let want = q.with(|q| q.get("tab")).unwrap_or_default();
        tabs.with(|t| match t {
            Some(Ok(t)) if t.mine.contains(&want) || t.team.contains(&want) => want.clone(),
            _ => "track".into(),
        })
    });
    let day = Memo::new(move |_| q.with(|q| q.get("day")));
    let custom_sub = RwSignal::new(None::<String>);
    provide_context(SubtitleOverride(custom_sub));
    let asking = RwSignal::new(false);
    provide_context(TimeOffAsk(asking));
    // Phones (below md): section tabs on every tab; Track, Calendar, Timesheet and Approvals get their own layouts.
    let phone = mobile::use_phone();
    let loaded = Memo::new(move |_| tabs.with(|t| matches!(t, Some(Ok(_)))));
    let phone_tab = Memo::new(move |_| phone.get() && loaded.get() && mobile::has_phone_layout(&tab.get()));
    let desc = Signal::derive(move || {
        let t = tab.get();
        match t.as_str() {
            "calendar" => "See entries on a time grid and log empty time.".to_string(),
            "sheet" => "Review the pay period, fix hours, submit for approval.".to_string(),
            _ => match custom_sub.get() { Some(c) if t == "approvals" || t == "reports" => c, _ => subtitle(&t).to_string() },
        }
    });
    move || if phone_tab.get() {
        let t = tabs.with(|t| t.clone().and_then(|t| t.ok())).unwrap_or_default();
        view! { <mobile::PhoneTab tab=tab tabs=t desc=desc /> }.into_any()
    } else { view! {
        {move || phone.get().then(|| tabs.with(|t| t.clone().and_then(|t| t.ok()))).flatten().map(|t| view! { <mobile::SectionTabs tabs=t active=tab.get() description=desc /> })}
        <div class="page space-y-8 max-md:pt-4">
            <div class="max-md:hidden flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
                <div class="mr-auto min-w-0 lg:flex-1">
                    <h1 class="h1">"Times"</h1>
                    {move || {
                        let t = tab.get();
                        let s = match custom_sub.get() { Some(c) if t == "approvals" || t == "reports" => c, _ => subtitle(&t).to_string() };
                        (!s.is_empty()).then(|| view! { <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">{s}</span></p> }) }}
                </div>
                {move || (tab.get() == "timeoff").then(|| view! { <button type="button" class=PRIMARY_S on:click=move |_| asking.set(true)>"Request time off"</button> })}
                {move || tabs.get().and_then(|t| t.ok()).map(|t| {
                    let mut items: Vec<(String, String, i64, bool)> = t.mine.iter().map(|k| (format!("/timesheet?tab={k}"), label(k).to_string(), 0, false)).collect();
                    if t.expenses { items.push(("/expenses".into(), "My expenses".into(), 0, false)); }
                    for (i, k) in t.team.iter().enumerate() {
                        items.push((format!("/timesheet?tab={k}"), label(k).to_string(), if k == "approvals" { t.waiting } else { 0 }, i == 0));
                    }
                    view! {
                        <nav class="seg items-center overflow-x-auto" aria-label="Sections">
                            {items.into_iter().map(|(href, text, count, divider)| {
                                let key = href.strip_prefix("/timesheet?tab=").unwrap_or("").to_string();
                                let on = Signal::derive(move || tab.get() == key);
                                view! {
                                    <span class="contents">
                                        {divider.then(|| view! { <span aria-hidden="true" class="h-5 w-px shrink-0 bg-line"></span> })}
                                        <a href=href aria-current=move || on.get().then_some("page") class=move || if on.get() { "seg-item px-4 gap-2 seg-on" } else { "seg-item px-4 gap-2" }>
                                            {text}
                                            {(count > 0).then(|| view! { <span class="seg-count" aria-label=format!("{count} pending")>{count}</span> })}
                                        </a>
                                    </span>
                                }
                            }).collect_view()}
                        </nav>
                    }
                })}
            </div>
            {move || (tab.get() == "timeoff").then(|| view! { <div class="md:hidden"><button type="button" class=PRIMARY_S on:click=move |_| asking.set(true)>"Request time off"</button></div> })}
            {move || match tabs.get() {
                None => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
                Some(Err(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
                Some(Ok(_)) if tab.get() == "track" => view! { <TrackTab day=day /> }.into_any(),
                Some(Ok(_)) if tab.get() == "calendar" => view! { <CalendarTab /> }.into_any(),
                Some(Ok(_)) if tab.get() == "sheet" => view! { <TimesheetTab /> }.into_any(),
                Some(Ok(_)) if tab.get() == "approvals" => view! { <ApprovalsTab /> }.into_any(),
                Some(Ok(_)) if tab.get() == "team" => view! { <TeamTab /> }.into_any(),
                Some(Ok(_)) if tab.get() == "planning" => view! { <PlanningTab /> }.into_any(),
                Some(Ok(_)) if tab.get() == "reports" => view! { <ReportsTab /> }.into_any(),
                Some(Ok(_)) if tab.get() == "timeoff" => view! { <TimeOffTab /> }.into_any(),
                Some(Ok(_)) => view! {
                    <div class="card p-6 flex flex-col gap-2 items-start">
                        <h2 class="text-base font-semibold">{format!("{} isn’t in the Rust build yet", label(&tab.get()))}</h2>
                        <p class="text-sm text-muted">"This tab is still served by the current app. Track works here."</p>
                        <A href="/timesheet?tab=track" attr:class="btn-secondary btn-sm">"Open Track"</A>
                    </div>
                }.into_any(),
            }}
        </div>
    }.into_any() }
}

// ───────────── Track ─────────────

#[derive(Clone, PartialEq)]
enum Picker {
    Start,
    Fill(String, String),
    Move,
}

/// Screen state that survives a reload of the day's data.
#[derive(Clone, Copy)]
struct Ui {
    reload: Callback<()>,
    t: Toasts,
    pending: RwSignal<bool>,
    picker: RwSignal<Option<Picker>>,
    selecting: RwSignal<bool>,
    selected: RwSignal<Vec<String>>,
    drawer: RwSignal<Option<Vec<Entry>>>,
    adding: RwSignal<bool>,
    date_for: RwSignal<Option<String>>,
    confirm_delete: RwSignal<bool>,
}
impl Ui {
    fn new(reload: Callback<()>) -> Self {
        Self {
            reload,
            t: toasts(),
            pending: RwSignal::new(false),
            picker: RwSignal::new(None),
            selecting: RwSignal::new(false),
            selected: RwSignal::new(vec![]),
            drawer: RwSignal::new(None),
            adding: RwSignal::new(false),
            date_for: RwSignal::new(None),
            confirm_delete: RwSignal::new(false),
        }
    }
    /// POST, toast the given text (or the server's "ok"), then run `after` and reload.
    fn act(self, path: String, body: Value, msg: Option<String>, after: impl FnOnce() + 'static) {
        self.pending.set(true);
        spawn_local(async move {
            let r = api::post::<Value, _>(&path, &body).await;
            self.pending.try_set(false);
            match r {
                Ok(v) => {
                    if let Some(m) = msg.or_else(|| v["ok"].as_str().map(str::to_string)) {
                        self.t.success(m);
                    }
                    after();
                    self.reload.run(());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => self.t.error(e.error),
            }
        });
    }
    fn done(self) {
        self.selected.set(vec![]);
        self.selecting.set(false);
    }
    fn bulk(self, body: Value) { self.act("/api/time/bulk".into(), body, None, move || self.done()) }
    fn start_timer(self, id: String, title: String) {
        self.act(format!("/api/tasks/{id}/timer/start"), json!({}), Some(format!("Tracking “{title}”")), || {});
    }
}

#[component]
fn TrackTab(day: Memo<Option<String>>) -> impl IntoView {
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
    // A timer stopped or resumed from the header: the Track page follows.
    let timer_ev = window_event_listener(leptos::ev::Custom::<web_sys::Event>::new("omx:timer"), move |_| load());
    on_cleanup(move || timer_ev.remove());
    Effect::new(move |_| {
        day.with(|_| ());
        load();
    });
    let ui = Ui::new(reload);
    view! {
        {move || match (data.get(), error.get()) {
            (Some(d), _) => track_body(d, ui).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
        }}
        {move || ui.picker.get().map(|p| {
            let (tasks, running, n) = data.with_untracked(|d| d.as_ref().map(|d| (d.tasks.clone(), d.running.is_some(), 0)).unwrap_or_default());
            let n = n + ui.selected.get_untracked().len();
            let title = match &p {
                Picker::Start => if running { "Switch task".to_string() } else { "Start a timer".into() },
                Picker::Fill(f, t) => format!("Fill {} – {}", clock(f), clock(t)),
                Picker::Move => format!("Move {n} {} to…", plural(n, "entry", "entries")),
            };
            let desc = if p == Picker::Start { "The timer starts on the task you pick." } else { "" };
            let pick = Callback::new(move |t: TaskOpt| {
                ui.picker.set(None);
                match p.clone() {
                    Picker::Start => ui.start_timer(t.id, t.title),
                    Picker::Fill(from, to) => ui.act("/api/time/log".into(), json!({ "taskId": t.id, "start": from, "end": to }), Some("Gap filled".into()), || {}),
                    Picker::Move => ui.bulk(json!({ "ids": ui.selected.get_untracked(), "op": "move", "taskId": t.id })),
                }
            });
            view! { <TaskPickerModal title=title description=desc tasks=tasks pick=pick close=Callback::new(move |_| ui.picker.set(None)) /> }
        })}
        {move || ui.drawer.get().map(|entries| {
            let (tasks, label) = data.with_untracked(|d| d.as_ref().map(|d| (d.tasks.clone(), d.period_label())).unwrap_or_default());
            view! { <EntryDrawer entries=entries tasks=tasks period_label=label ui=ui /> }
        })}
        {move || ui.adding.get().then(|| {
            let (tasks, day) = data.with_untracked(|d| d.as_ref().map(|d| (d.tasks.clone(), d.day.clone())).unwrap_or_default());
            view! { <AddTime day=day tasks=tasks ui=ui /> }
        })}
        {move || ui.confirm_delete.get().then(|| {
            let n = ui.selected.get_untracked().len();
            view! {
                <Confirm title=format!("Delete {n} {}?", plural(n, "entry", "entries")) body="This can’t be undone." confirm_label="Delete" danger=true
                    on_confirm=Callback::new(move |_| { ui.confirm_delete.set(false); ui.bulk(json!({ "ids": ui.selected.get_untracked(), "op": "delete" })); })
                    on_cancel=Callback::new(move |_| ui.confirm_delete.set(false)) />
            }
        })}
    }
}

/// Calendar lanes: entries that overlap sit side by side. Each gets its lane and the lane count of its group.
fn lanes(mut es: Vec<Entry>) -> Vec<(Entry, usize, usize)> {
    es.sort_by(|a, b| a.start.cmp(&b.start));
    let span = |e: &Entry| { let s = min_of_day(&e.start) as i64; (s, s + (e.sec / 60).max(22)) };
    let mut out: Vec<(Entry, usize, usize)> = vec![];
    let mut group: Vec<(usize, i64)> = vec![]; // (index in out, end) of the current overlapping group
    let mut ends: Vec<i64> = vec![];           // end minute per lane in that group
    for e in es {
        let (st, en) = span(&e);
        if group.iter().all(|g| g.1 <= st) {
            let n = ends.len().max(1);
            for g in &group { out[g.0].2 = n; }
            group.clear();
            ends.clear();
        }
        let lane = ends.iter().position(|x| *x <= st).unwrap_or(ends.len());
        if lane == ends.len() { ends.push(en) } else { ends[lane] = en }
        group.push((out.len(), en));
        out.push((e, lane, 1));
    }
    let n = ends.len().max(1);
    for g in &group { out[g.0].2 = n; }
    out
}

fn track_body(d: Track, ui: Ui) -> impl IntoView {
    let locked = d.locked();
    let period_label = d.period_label();
    let day_sec = d.days.iter().find(|x| x.iso == d.day).map(|x| x.sec).unwrap_or(0);
    // A normal workday's goal (today's is 0 on a bank holiday or weekend).
    let goal = (d.period_stats.goal_sec / 10).max(1);

    // Entries and gaps, newest first.
    enum Item {
        E(Entry),
        G(Gap),
    }
    let mut items: Vec<(String, Item)> = d.entries.iter().map(|e| (e.start.clone(), Item::E(e.clone()))).collect();
    items.extend(d.gaps.iter().map(|g| (g.from.clone(), Item::G(g.clone()))));
    items.sort_by(|a, b| b.0.cmp(&a.0));
    let n_items = items.len();

    let gaps_txt = if d.gaps.is_empty() { String::new() } else { format!(" · {} {}", d.gaps.len(), plural(d.gaps.len(), "gap", "gaps")) };
    let has_entries = !d.entries.is_empty();
    let entries_for_bar = d.entries.clone();
    let day_for_dup = d.day.clone();
    let is_today = d.day == d.today;

    view! {
        <div class="flex flex-col gap-4">
            <div class="grid lg:grid-cols-[1fr_340px] gap-4 items-stretch">
                <Hero d=d.clone() ui=ui />
                {today_card(&d)}
            </div>

            // Day strip
            <div class="flex flex-wrap items-stretch gap-2">
                <A href=track_href(&add_iso(&d.week_start, -7)) attr:aria-label="Previous week" attr:class="size-control self-center grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_LEFT, "size-4") /></A>
                <nav aria-label="Days" class="flex-1 min-w-0 grid grid-cols-7 gap-2 overflow-x-auto">
                    {d.days.iter().map(|x| {
                        let on = x.iso == d.day;
                        let bar = if on || x.iso == d.today { "bg-brand" } else { "bg-muted" };
                        let pct = ((x.sec as f64 / goal as f64) * 100.0).min(100.0);
                        let (name, num, sec) = (day_name(&x.iso), day_num(&x.iso), x.sec);
                        let holiday = x.holiday.clone();
                        let off = holiday.is_some() && sec == 0;
                        view! {
                            <a href=track_href(&x.iso) aria-current=on.then_some("date") title=holiday.clone()
                                class=if on { "min-w-[84px] rounded-xl px-3 py-3 flex flex-col gap-2.5 border bg-brand-subtle border-[#35557A]" } else { "min-w-[84px] rounded-xl px-3 py-3 flex flex-col gap-2.5 border bg-surface border-line hover:bg-surface-2" }>
                                <span class="flex items-baseline gap-1.5 text-xs">
                                    <span class=if on { "text-brand-text" } else { "text-muted" }>{name}</span>
                                    <span class=if on { "text-sm font-semibold text-brand-text" } else { "text-sm font-semibold" }>{num}</span>
                                    <span class="ml-auto text-xs text-muted tabular-nums">{if sec > 0 { view! { <span>{hm(sec)}</span> }.into_any() } else if off { view! { <span class="text-faint">"Holiday"</span> }.into_any() } else { view! { <span class="text-faint">"—"</span> }.into_any() }}</span>
                                </span>
                                <span aria-hidden="true" class="h-1 rounded-full bg-track overflow-hidden">
                                    <span class=format!("block h-full rounded-full {bar}") style=format!("width:{pct}%")></span>
                                </span>
                            </a>
                        }
                    }).collect_view()}
                </nav>
                <A href=track_href(&add_iso(&d.week_start, 7)) attr:aria-label="Next week" attr:class="size-control self-center grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_RIGHT, "size-4") /></A>
                <div class="flex items-center gap-2">
                    {(!locked).then(|| view! { <button class="btn-secondary btn-sm" on:click=move |_| ui.adding.set(true)>"Add time"</button> })}
                    {(!locked && has_entries).then(|| view! {
                        <button class=move || if ui.selecting.get() { "btn-primary btn-sm" } else { "btn-secondary btn-sm" } aria-pressed=move || ui.selecting.get().to_string()
                            on:click=move |_| { ui.selecting.update(|s| *s = !*s); ui.selected.set(vec![]); }>
                            {move || if ui.selecting.get() { "Done" } else { "Select" }}
                        </button>
                    })}
                </div>
            </div>

            <div class="grid lg:grid-cols-[1fr_340px] gap-4 row-stretch">
                <section aria-labelledby="timeline-title" class="card p-6 flex flex-col gap-4 min-h-[300px]">
                    <div class="flex flex-wrap items-baseline gap-3">
                        <h2 id="timeline-title" class="text-base leading-[1.4] font-semibold flex-1">{long_day(&d.day)}</h2>
                        <p class="text-xs text-muted">{format!("{} tracked{gaps_txt}", hm(day_sec))}</p>
                    </div>
                    {locked.then(|| view! { <p class="text-xs text-muted">{period_label.clone()}</p> })}
                    {if items.is_empty() {
                        view! {
                            <div class="flex-1 grid place-items-center text-center py-10">
                                <div class="flex flex-col items-center gap-2">
                                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=icon(lucide::CLOCK, "size-6 text-brand-text") /></span>
                                    <p class="text-base font-semibold">{if is_today { "Nothing tracked yet today" } else { "Nothing tracked this day" }}</p>
                                    <p class="text-xs text-muted max-w-[360px]">"Start a timer from Pick up next, or add time you already worked."</p>
                                </div>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <ol class="flex flex-col gap-0.5">
                                {items.into_iter().enumerate().map(|(i, (at, it))| {
                                    let live = matches!(&it, Item::E(e) if e.end.is_none());
                                    let line = i < n_items - 1 || matches!(it, Item::E(_));
                                    view! {
                                        <li class="grid grid-cols-[48px_1fr] gap-3">
                                            <div class="flex flex-col items-center pt-2 gap-1.5" aria-hidden="true">
                                                <span class=if live { "text-xs tabular-nums text-brand-text" } else { "text-xs tabular-nums text-muted" }>{clock(&at)}</span>
                                                {line.then(|| view! { <span class=if live { "w-0.5 flex-1 rounded-full bg-brand" } else { "w-0.5 flex-1 rounded-full bg-line" }></span> })}
                                            </div>
                                            {match it {
                                                Item::G(g) => {
                                                    let (from, to) = (g.from.clone(), g.to.clone());
                                                    view! {
                                                        <div class="my-1 rounded-xl border border-dashed border-warning/70 px-4 min-h-[52px] flex items-center gap-3">
                                                            <Svg html=icon(lucide::CLOCK, "size-4 text-warning shrink-0") />
                                                            <p class="flex-1 text-xs text-warning">{format!("Untracked {} – {} · {} min", clock(&g.from), clock(&g.to), (g.sec as f64 / 60.0).round())}</p>
                                                            {(!locked).then(|| view! {
                                                                <button class="h-control px-4 rounded-full bg-ink text-brand-text text-xs font-medium hover:bg-surface-2"
                                                                    on:click=move |_| ui.picker.set(Some(Picker::Fill(from.clone(), to.clone())))>"Fill gap"</button>
                                                            })}
                                                        </div>
                                                    }.into_any()
                                                }
                                                Item::E(e) => {
                                                    let editable = !locked && e.source != "LEAVE";
                                                    view! { <EntryRow e=e ui=ui editable=editable locked=locked /> }.into_any()
                                                }
                                            }}
                                        </li>
                                    }
                                }).collect_view()}
                            </ol>
                        }.into_any()
                    }}
                </section>

                <div class="flex flex-col gap-4">
                    {pick_up_next(&d, ui)}
                    {before_submit(&d)}
                </div>
            </div>

            {move || (ui.selecting.get() && !ui.selected.with(|s| s.is_empty())).then(|| {
                let sel: Vec<Entry> = ui.selected.with(|s| entries_for_bar.iter().filter(|e| s.contains(&e.id)).cloned().collect());
                let n = sel.len();
                let sel_sec: i64 = sel.iter().map(|e| e.sec).sum();
                let day_for_dup = day_for_dup.clone();
                let day_for_date = day_for_dup.clone();
                let bar_btn = "h-control px-3 rounded-full flex items-center gap-2 text-xs font-medium whitespace-nowrap hover:bg-hover";
                view! {
                    <div role="toolbar" aria-label="Selected entries" class="fixed bottom-6 left-1/2 -translate-x-1/2 z-[60] max-w-[calc(100vw-32px)] overflow-x-auto rounded-full bg-surface-2 shadow-elev-2 px-4 py-2 flex items-center gap-1">
                        <span class="px-2 text-sm font-medium whitespace-nowrap">{format!("{n} selected · {}", hm(sel_sec))}</span>
                        <span aria-hidden="true" class="h-5 w-px bg-line mx-1"></span>
                        <button class=bar_btn disabled=move || ui.pending.get() on:click=move |_| ui.picker.set(Some(Picker::Move))><Svg html=icon(lucide::KANBAN, "size-4 text-muted") />"Move to task"</button>
                        {move || match ui.date_for.get() {
                            None => { let d0 = day_for_date.clone(); view! {
                                <button class=bar_btn disabled=move || ui.pending.get() on:click=move |_| ui.date_for.set(Some(d0.clone()))><Svg html=icon(lucide::CALENDAR_DAYS, "size-4 text-muted") />"Change date"</button>
                            }.into_any() }
                            Some(v) => view! {
                                <span class="flex items-center gap-1">
                                    <input type="date" aria-label="New date" class="input h-control w-[150px] text-xs" prop:value=v
                                        on:input=move |e| ui.date_for.set(Some(event_target_value(&e))) />
                                    <button class="btn-primary btn-sm" disabled=move || ui.pending.get() || ui.date_for.with(|d| d.as_deref().unwrap_or("").is_empty())
                                        on:click=move |_| { let date = ui.date_for.get_untracked(); ui.date_for.set(None); ui.bulk(json!({ "ids": ui.selected.get_untracked(), "op": "date", "date": date })); }>"Move"</button>
                                    <button aria-label="Cancel date change" class="size-control grid place-items-center rounded-full hover:bg-hover" on:click=move |_| ui.date_for.set(None)><Svg html=icon(lucide::X, "size-4") /></button>
                                </span>
                            }.into_any(),
                        }}
                        <button class=bar_btn disabled=move || ui.pending.get()
                            on:click=move |_| ui.bulk(json!({ "ids": ui.selected.get_untracked(), "op": "duplicate", "date": day_for_dup.clone() }))><Svg html=icon(lucide::COPY, "size-4 text-muted") />"Duplicate"</button>
                        <button class="btn-primary btn-sm" disabled=move || ui.pending.get() on:click=move |_| ui.drawer.set(Some(sel.clone()))>"Edit"</button>
                        <button aria-label=format!("Delete {n} entries") disabled=move || ui.pending.get() class="size-control grid place-items-center rounded-full text-delayed hover:bg-hover"
                            on:click=move |_| ui.confirm_delete.set(true)><Svg html=icon(lucide::TRASH, "size-4") /></button>
                        <button aria-label="Clear selection" class="size-control grid place-items-center rounded-full hover:bg-hover" on:click=move |_| ui.selected.set(vec![])><Svg html=icon(lucide::X, "size-4") /></button>
                    </div>
                }
            })}
        </div>
    }
}

#[component]
fn Hero(d: Track, ui: Ui) -> impl IntoView {
    let Some(r) = d.running.clone() else {
        return view! {
            <section aria-label="Now tracking" class="rounded-xl bg-surface border border-line p-6 flex flex-col justify-center gap-3">
                <p class="eyebrow">"Not tracking"</p>
                <h2 class="text-2xl leading-[1.25] font-semibold">"Pick a task to start the clock"</h2>
                <p class="text-sm text-muted max-w-[480px]">"Time is tracked against your board tasks, so it lands on the right project, client and pay period."</p>
                <div class="flex flex-wrap gap-2">
                    <button class="btn-primary btn-sm" disabled=move || ui.pending.get() on:click=move |_| ui.picker.set(Some(Picker::Start))><Svg html=icon(lucide::PLAY, "size-4") />"Start a timer"</button>
                </div>
            </section>
        }
        .into_any();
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
    let today_sec = d.today_stats.sec;
    let t = r.task.clone();
    let due = t.as_ref().and_then(|t| due_label(&t.due, &d.today));
    view! {
        <section aria-label="Now tracking" class="rounded-xl bg-brand-subtle border border-[#35557A] p-6 flex flex-col gap-6">
            <div class="flex flex-wrap items-start gap-6">
                <div class="flex-1 min-w-[260px] flex flex-col gap-2">
                    <p class="eyebrow text-brand-text">"Now tracking"</p>
                    <h2 class="text-2xl leading-[1.25] font-semibold">
                        {match t.as_ref().map(|t| (format!("/boards/{}?task={}", t.board_id, t.id), t.title.clone())) {
                            Some((href, title)) => view! { <A href=href attr:class="hover:underline underline-offset-4">{title}</A> }.into_any(),
                            None => view! { "Timer without a task" }.into_any(),
                        }}
                    </h2>
                    {t.clone().map(|t| { let status = t.status.clone(); view! {
                        <div class="flex flex-wrap items-center gap-2">
                            <BoardChip name=t.board.clone() color=t.color.clone() />
                            {t.client.clone().map(|c| view! { <span class="text-xs text-muted">{c}</span> })}
                            <Chip tone="blue"><span aria-hidden="true" class="size-1.5 rounded-full bg-brand-soft"></span>{status}</Chip>
                            {bill_chip(r.billable)}
                            {due.clone().map(|(text, tone)| view! { <Chip tone=tone>{text}</Chip> })}
                        </div>
                    }})}
                </div>
                <div class="flex flex-col items-end gap-2 ml-auto">
                    <p class="text-[48px] leading-none font-semibold tracking-[-1.5px] tabular-nums" role="timer" aria-label=move || format!("Elapsed {}", ui::fmt_duration(elapsed(), false))>{elapsed_txt}</p>
                    <p class="text-xs text-muted">{format!("since {} · {} today", clock(&r.start), hm(today_sec))}</p>
                    <div class="flex gap-2">
                        <button class="h-control px-4 rounded-full bg-ink text-brand-text text-xs font-medium hover:bg-surface" disabled=move || ui.pending.get()
                            on:click=move |_| ui.picker.set(Some(Picker::Start))>"Switch task"</button>
                        <button class="btn-primary btn-sm" disabled=move || ui.pending.get()
                            on:click=move |_| ui.act("/api/timer/stop".into(), json!({}), None, || {})>"Stop"</button>
                    </div>
                </div>
            </div>
            {t.filter(|t| t.checklist.total > 0).map(|t| {
                let pct = t.checklist.done as f64 / t.checklist.total as f64 * 100.0;
                view! {
                    <div class="flex flex-wrap items-center gap-3 text-xs">
                        <Svg html=ui::fill(crate::fill::SQUARE_CHECK, "size-4 text-brand-text") />
                        <span class="text-muted">{format!("Checklist {} of {}", t.checklist.done, t.checklist.total)}</span>
                        <span aria-hidden="true" class="w-[220px] max-w-full h-1 rounded-full bg-track overflow-hidden"><span class="block h-full bg-brand rounded-full" style=format!("width:{pct}%")></span></span>
                        {t.checklist.next.clone().map(|n| view! { <span class="text-fg truncate">{format!("Next: {n}")}</span> })}
                    </div>
                }
            })}
        </section>
    }
    .into_any()
}

fn today_card(d: &Track) -> impl IntoView {
    let s = d.today_stats.clone();
    let total = s.goal_sec.max(s.sec).max(1) as f64;
    let end = nd(&d.period_stats.end).format("%a %-d").to_string() + " " + &short_date(&d.period_stats.end).split(' ').nth(1).unwrap_or("").to_string();
    let empty = s.boards.is_empty();
    view! {
        <section aria-labelledby="today-title" class="card p-6 flex flex-col gap-4">
            <div class="flex items-baseline justify-between">
                <h2 id="today-title" class="text-base leading-[1.4] font-semibold">"Today"</h2>
                <p class="text-sm font-medium tabular-nums">{if s.goal_sec > 0 { format!("{} of {}", hm(s.sec), hm(s.goal_sec)) } else { format!("{} · day off", hm(s.sec)) }}</p>
            </div>
            <div aria-hidden="true" class="h-2 rounded-full bg-track overflow-hidden flex gap-0.5">
                {s.boards.iter().map(|b| view! { <span class="h-full" style=format!("width:{}%;background:{}", b.sec as f64 / total * 100.0, b.color)></span> }).collect_view()}
            </div>
            <ul class="flex flex-col gap-2.5">
                {s.boards.iter().map(|b| view! {
                    <li class="flex items-center gap-2 text-xs">
                        <span aria-hidden="true" class="size-2 rounded-[2px]" style=format!("background:{}", b.color)></span>
                        <span class="flex-1 truncate text-muted">{b.name.clone()}</span>
                        <span class="tabular-nums">{hm(b.sec)}</span>
                    </li>
                }).collect_view()}
                {empty.then(|| view! { <li class="text-xs text-muted">"No time yet today."</li> })}
            </ul>
            <p class="mt-auto pt-2 flex justify-between gap-3 text-xs">
                <span class="text-muted">"Pay period"</span>
                <span class="text-right">{format!("{} · submit {end}", d.period_stats.line.clone().unwrap_or_else(|| format!("{} of {}", hm(d.period_stats.sec), hm(d.period_stats.goal_sec))))}</span>
            </p>
        </section>
    }
}

#[component]
fn EntryRow(e: Entry, ui: Ui, editable: bool, locked: bool) -> impl IntoView {
    let running = e.end.is_none();
    let id = e.id.clone();
    let id2 = e.id.clone();
    let checked = Memo::new(move |_| ui.selected.with(|s| s.contains(&id)));
    let leave = e.source == "LEAVE";
    let title = if leave {
        format!("Time off{}", e.note.as_ref().map(|n| format!(" — {n}")).unwrap_or_default())
    } else {
        e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "(deleted task)".into())
    };
    let aria_title = e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "entry".into());
    let edit_entry = e.clone();
    view! {
        <div class=move || {
            let tone = if running { "bg-brand-subtle border-[#35557A]" } else if checked.get() { "bg-surface-2 border-[#35557A]" } else { "bg-surface-2 border-transparent" };
            format!("rounded-xl px-4 py-3 flex items-center gap-3 border {tone}")
        }>
            {move || (ui.selecting.get() && !locked && !leave).then(|| {
                let id = id2.clone();
                view! {
                    <input type="checkbox" prop:checked=move || checked.get() aria-label=format!("Select {aria_title}")
                        class="size-[18px] shrink-0 rounded-full accent-[#1268dc] cursor-pointer"
                        on:change=move |_| ui.selected.update(|s| if let Some(i) = s.iter().position(|x| *x == id) { s.remove(i); } else { s.push(id.clone()); }) />
                }
            })}
            <div class="flex-1 min-w-0 flex flex-col gap-1.5">
                <p class="text-sm leading-[1.4] truncate">{title.clone()}</p>
                {(!leave).then(|| view! {
                    <div class="flex flex-wrap items-center gap-2">
                        {e.task.as_ref().map(|t| view! { <BoardChip name=t.board.clone().unwrap_or_default() color=t.color.clone().unwrap_or_default() /> })}
                        {e.note.clone().filter(|n| !n.is_empty()).map(|n| view! { <span class="text-xs text-muted truncate max-w-[260px]">{n}</span> })}
                        {bill_chip(e.billable)}
                        {(e.source == "MANUAL").then(|| view! { <span class="text-xs text-faint">"manual"</span> })}
                    </div>
                })}
            </div>
            <span class=if running { "h-7 px-3 rounded-full grid place-items-center text-xs tabular-nums whitespace-nowrap bg-brand text-white font-medium" } else { "h-7 px-3 rounded-full grid place-items-center text-xs tabular-nums whitespace-nowrap bg-ink text-fg" }>
                {if running { format!("{} running", hm(e.sec)) } else { hm(e.sec) }}
            </span>
            {if editable {
                view! {
                    <button aria-label=format!("Edit {title}") class="size-control grid place-items-center rounded-full text-muted hover:bg-hover hover:text-fg"
                        on:click=move |_| ui.drawer.set(Some(vec![edit_entry.clone()]))><Svg html=icon(lucide::ELLIPSIS, "size-4") /></button>
                }.into_any()
            } else {
                view! { <span class="size-control" aria-hidden="true"></span> }.into_any()
            }}
        </div>
    }
}

fn pick_up_next(d: &Track, ui: Ui) -> impl IntoView {
    let running_task = d.running.as_ref().and_then(|r| r.task.as_ref().map(|t| t.id.clone()));
    let empty = d.next.is_empty();
    view! {
        <section aria-labelledby="next-title" class="card p-6 flex flex-col gap-4">
            <div class="flex items-baseline justify-between">
                <h2 id="next-title" class="text-base leading-[1.4] font-semibold">"Pick up next"</h2>
                <A href="/projects" attr:class="text-xs text-muted hover:text-fg">"My tasks"</A>
            </div>
            <ul class="flex flex-col divide-y divide-line">
                {d.next.iter().map(|t| {
                    let due = due_label(&t.due, &d.today);
                    let is_running = running_task.as_deref() == Some(t.id.as_str());
                    let (id, title) = (t.id.clone(), t.title.clone());
                    let (href, label, board, color) = (format!("/boards/{}?task={}", t.board_id, t.id), t.title.clone(), t.board.clone(), t.color.clone());
                    let aria = if is_running { format!("{} is running", t.title) } else { format!("Start timer on {}", t.title) };
                    view! {
                        <li class="py-4 first:pt-0 flex items-center gap-3">
                            <div class="flex-1 min-w-0 flex flex-col gap-2">
                                <A href=href attr:class="text-xs leading-[1.5] truncate hover:underline underline-offset-4">{label}</A>
                                <span class="flex flex-wrap gap-2"><BoardChip name=board color=color />{due.map(|(text, tone)| view! { <Chip tone=tone>{text}</Chip> })}</span>
                            </div>
                            <button aria-label=aria disabled=move || ui.pending.get() || is_running
                                on:click=move |_| ui.start_timer(id.clone(), title.clone())
                                class="size-control shrink-0 grid place-items-center rounded-full bg-surface-2 hover:bg-hover disabled:opacity-50"><Svg html=icon(lucide::PLAY, "size-3.5 fill-current") /></button>
                        </li>
                    }
                }).collect_view()}
                {empty.then(|| view! { <li class="py-2 text-xs text-muted">"No open tasks are assigned to you."</li> })}
            </ul>
            <button on:click=move |_| ui.picker.set(Some(Picker::Start)) class="h-control rounded-full bg-surface-2 px-4 flex items-center gap-2 text-xs text-faint hover:bg-hover">
                <Svg html=icon(lucide::SEARCH, "size-4") />"Search any task to start a timer"
            </button>
        </section>
    }
}

fn before_submit(d: &Track) -> impl IntoView {
    let c = &d.checks;
    let gaps = &d.today_stats.gaps;
    let gap_min = (gaps.iter().map(|g| g.sec).sum::<i64>() as f64 / 60.0).round();
    let mut rows: Vec<(bool, &'static str, String)> = vec![];
    rows.push(if gaps.is_empty() {
        (true, lucide::CIRCLE_CHECK, "No gaps today".into())
    } else {
        (false, lucide::CLOCK, format!("{} {} today ({gap_min} min)", gaps.len(), plural(gaps.len(), "gap", "gaps")))
    });
    rows.push(if c.empty_days.is_empty() {
        (true, lucide::CIRCLE_CHECK, "Every workday so far has time".into())
    } else {
        let names: Vec<String> = c.empty_days.iter().take(3).map(|x| format!("{} {}", day_name(x), day_num(x))).collect();
        let more = if c.empty_days.len() > 3 { format!(" +{}", c.empty_days.len() - 3) } else { String::new() };
        (false, lucide::ZAP, format!("{}{more} {} no time yet", names.join(", "), plural(c.empty_days.len(), "has", "have")))
    });
    rows.push(if c.overlaps == 0 {
        (true, lucide::CIRCLE_CHECK, "No overlapping entries".into())
    } else {
        (false, lucide::ZAP, format!("{} overlapping {} today", c.overlaps, plural(c.overlaps as usize, "entry", "entries")))
    });
    if c.long_count > 0 {
        rows.push((false, lucide::CLOCK, format!("{} {} over {} h — forgotten timer?", c.long_count, plural(c.long_count as usize, "entry is", "entries are"), c.flag_after_h)));
    }
    if c.missing_notes > 0 {
        rows.push((false, lucide::ZAP, format!("{} {} a description", c.missing_notes, plural(c.missing_notes as usize, "entry needs", "entries need"))));
    }
    view! {
        <section aria-labelledby="checks-title" class="card p-6 flex flex-col gap-4">
            <h2 id="checks-title" class="text-base leading-[1.4] font-semibold">"Before you submit"</h2>
            <ul class="flex flex-col gap-3">
                {rows.into_iter().map(|(ok, ic, text)| view! {
                    <li class="flex items-center gap-2.5 text-xs">
                        <Svg html=icon(ic, if ok { "size-4 shrink-0 text-delivered" } else { "size-4 shrink-0 text-warning" }) />
                        <span class=if ok { "text-muted" } else { "text-fg" }>{text}</span>
                    </li>
                }).collect_view()}
            </ul>
            <A href="/timesheet?tab=sheet" attr:class="self-start text-xs font-medium text-brand-text hover:underline underline-offset-4">"Open timesheet"</A>
        </section>
    }
}

// ───────────── Task picker (times-ui.tsx TaskList / TaskPickerModal) ─────────────

#[component]
fn TaskList(
    tasks: Vec<TaskOpt>,
    pick: Callback<TaskOpt>,
    /// Preselect this task (Calendar's "Log" on a suggestion).
    #[prop(optional)] initial: Option<String>,
    #[prop(optional, into)] footer: Option<Signal<String>>,
) -> impl IntoView {
    let q = RwSignal::new(String::new());
    let idx = RwSignal::new(0usize);
    let tasks = StoredValue::new(tasks);
    let list = Memo::new(move |_| {
        let s = q.get().trim().to_lowercase();
        let mut f: Vec<TaskOpt> = tasks.with_value(|t| t.iter().filter(|t| s.is_empty() || format!("{} {}", t.title, t.board).to_lowercase().contains(&s)).cloned().collect());
        f.sort_by_key(|t| !t.mine);
        f.truncate(40);
        f
    });
    Effect::new(move |_| {
        let i = list.with(|l| initial.as_ref().and_then(|id| l.iter().position(|t| &t.id == id)).unwrap_or(0));
        idx.set(i);
    });
    // autofocus doesn't fire for inserted dialogs; focus the search so typing, ↑↓, Enter and Escape work at once.
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| if let Some(i) = input.get() { let _ = i.focus(); });
    let scroll = move |i: usize| {
        if let Ok(Some(el)) = document().query_selector(&format!("#task-list [data-i=\"{i}\"]")) {
            el.scroll_into_view_with_bool(false);
        }
    };
    let on_key = move |e: leptos::ev::KeyboardEvent| {
        let n = list.with(|l| l.len());
        match e.key().as_str() {
            "ArrowDown" => { e.prevent_default(); idx.update(|i| *i = (*i + 1).min(n.saturating_sub(1))); scroll(idx.get_untracked()); }
            "ArrowUp" => { e.prevent_default(); idx.update(|i| *i = i.saturating_sub(1)); scroll(idx.get_untracked()); }
            "Enter" => {
                e.prevent_default();
                if let Some(t) = list.with(|l| l.get(idx.get_untracked()).cloned()) { pick.run(t); }
            }
            _ => {}
        }
    };
    view! {
        <div class="flex flex-col gap-3">
            <label class="relative block">
                <span class="sr-only">"Search tasks"</span>
                <Svg html=icon(lucide::SEARCH, "size-4 absolute left-4 top-1/2 -translate-y-1/2 text-faint") />
                <input node_ref=input class="input pl-10" prop:value=move || q.get() placeholder="Search tasks" role="combobox" aria-expanded="true" aria-controls="task-list"
                    aria-activedescendant=move || list.with(|l| l.get(idx.get()).map(|t| format!("task-opt-{}", t.id)))
                    on:input=move |e| q.set(event_target_value(&e)) on:keydown=on_key />
            </label>
            <ul id="task-list" role="listbox" aria-label="Tasks" class="max-h-[300px] overflow-y-auto flex flex-col gap-1">
                {move || list.get().into_iter().enumerate().map(|(i, t)| {
                    let t2 = t.clone();
                    view! {
                        <li id=format!("task-opt-{}", t.id) data-i=i role="option" aria-selected=move || (idx.get() == i).to_string()
                            on:mouseenter=move |_| idx.set(i) on:click=move |_| pick.run(t2.clone())
                            class=move || if idx.get() == i { "cursor-pointer rounded-lg px-3 py-2 flex flex-col gap-1 bg-brand-subtle outline outline-1 outline-[#35557A]" } else { "cursor-pointer rounded-lg px-3 py-2 flex flex-col gap-1 hover:bg-surface-2" }>
                            <span class="text-sm leading-[1.4] truncate">{t.title.clone()}</span>
                            <span class="flex items-center gap-2"><BoardChip name=t.board.clone() color=t.color.clone() />{t.mine.then(|| view! { <span class="text-xs text-faint">"Assigned to you"</span> })}</span>
                        </li>
                    }
                }).collect_view()}
                {move || list.with(|l| l.is_empty()).then(|| view! { <li class="px-3 py-3 text-sm text-muted">{format!("No tasks match “{}”.", q.get())}</li> })}
            </ul>
            <p class="text-xs text-faint">{move || footer.map(|f| f.get()).unwrap_or_else(|| "↑↓ to choose · Enter to pick".into())}</p>
        </div>
    }
}

#[component]
fn TaskPickerModal(#[prop(into)] title: String, #[prop(into)] description: String, tasks: Vec<TaskOpt>, pick: Callback<TaskOpt>, close: Callback<()>) -> impl IntoView {
    view! { <Modal title=title description=description size="480" close=close><TaskList tasks=tasks pick=pick /></Modal> }
}

// ───────────── Entry drawer (times-ui.tsx EntryDrawer) ─────────────

fn to_local_hm(iso: &str) -> String { ui::hh_mm(iso) }
/// The entry's own day at a local "HH:mm", as ISO.
fn with_time(iso: &str, hhmm: &str) -> String {
    let d = ui::date(iso);
    let mut p = hhmm.split(':').map(|x| x.parse::<u32>().unwrap_or(0));
    let (h, m) = (p.next().unwrap_or(0), p.next().unwrap_or(0));
    d.set_hours(h);
    d.set_minutes(m);
    d.set_seconds(0);
    d.set_milliseconds(0);
    d.to_iso_string().into()
}

#[component]
fn EntryDrawer(entries: Vec<Entry>, tasks: Vec<TaskOpt>, period_label: String, ui: Ui) -> impl IntoView {
    let one = (entries.len() == 1).then(|| entries[0].clone());
    let mut task_ids: Vec<String> = entries.iter().map(|e| e.task.as_ref().map(|t| t.id.clone()).unwrap_or_default()).collect();
    task_ids.dedup();
    task_ids.sort();
    task_ids.dedup();
    let mut notes: Vec<String> = entries.iter().map(|e| e.note.clone().unwrap_or_default()).collect();
    notes.sort();
    notes.dedup();
    let mut bills: Vec<bool> = entries.iter().map(|e| e.billable).collect();
    bills.sort();
    bills.dedup();
    let task_id = RwSignal::new(if task_ids.len() == 1 { task_ids[0].clone() } else { String::new() });
    let note = RwSignal::new(if notes.len() == 1 { notes[0].clone() } else { String::new() });
    let note_touched = RwSignal::new(false);
    let billable = RwSignal::new(if bills.len() == 1 { Some(bills[0]) } else { None });
    let from = RwSignal::new(one.as_ref().map(|e| to_local_hm(&e.start)).unwrap_or_default());
    let to = RwSignal::new(one.as_ref().and_then(|e| e.end.as_deref().map(to_local_hm)).unwrap_or_default());
    let picking = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
    let n = entries.len();
    let total: i64 = entries.iter().map(|e| e.sec).sum();
    let span = |e: &Entry| format!("{} – {}", clock(&e.start), e.end.as_deref().map(clock).unwrap_or("now".into()));
    let first_day = {
        let d = ui::date(&entries[0].start);
        let ymd = format!("{}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date());
        format!("{} {}", day_name(&ymd), short_date(&ymd))
    };
    let sub = format!("{first_day} · {} · {}", entries.iter().map(span).collect::<Vec<_>>().join(" and "), hm(total));
    let tasks = StoredValue::new(tasks);
    let one_task = one.as_ref().and_then(|e| e.task.clone());
    let multi_tasks = task_ids.len();
    let shown_task = move || {
        let id = task_id.get();
        tasks.with_value(|ts| ts.iter().find(|t| t.id == id).map(|t| (t.board.clone(), t.color.clone(), t.title.clone())))
            .or_else(|| one_task.as_ref().filter(|t| t.id == id).map(|t| (t.board.clone().unwrap_or_default(), t.color.clone().unwrap_or_default(), t.title.clone().unwrap_or_default())))
    };
    let close = move || {
        ui.drawer.set(None);
        if ui.selecting.get_untracked() { ui.done(); }
    };
    let (ids_save, ids_del) = (ids.clone(), ids.clone());
    let orig_tasks = task_ids.clone();
    let orig_bills = bills.clone();
    let one_save = one.clone();
    let save = move |_| {
        let ids = ids_save.clone();
        let (tid, nt, bill) = (task_id.get_untracked(), note.get_untracked(), billable.get_untracked());
        let (touched, f, t) = (note_touched.get_untracked(), from.get_untracked(), to.get_untracked());
        let (orig_tasks, orig_bills, one) = (orig_tasks.clone(), orig_bills.clone(), one_save.clone());
        ui.pending.set(true);
        spawn_local(async move {
            let mut calls: Vec<(String, Value)> = vec![];
            if let Some(e) = &one {
                let mut body = json!({ "note": nt });
                if !tid.is_empty() { body["taskId"] = json!(tid); }
                if let Some(b) = bill { body["billable"] = json!(b); }
                if e.end.is_some() && !f.is_empty() && !t.is_empty() {
                    body["start"] = json!(with_time(&e.start, &f));
                    body["end"] = json!(with_time(&e.start, &t));
                }
                calls.push((format!("/api/time/entries/{}", e.id), body));
            } else {
                if !tid.is_empty() && (orig_tasks.len() != 1 || orig_tasks[0] != tid) { calls.push(("/api/time/bulk".into(), json!({ "ids": ids, "op": "move", "taskId": tid }))); }
                if touched { calls.push(("/api/time/bulk".into(), json!({ "ids": ids, "op": "note", "note": nt }))); }
                if let Some(b) = bill { if orig_bills.len() != 1 || orig_bills[0] != b { calls.push(("/api/time/bulk".into(), json!({ "ids": ids, "op": "billable", "billable": b }))); } }
            }
            for (path, body) in calls {
                if let Err(e) = api::post::<Value, _>(&path, &body).await {
                    ui.pending.try_set(false);
                    if !e.signed_out() { ui.t.error(e.error); }
                    return;
                }
            }
            ui.pending.try_set(false);
            ui.t.success(if one.is_some() { "Entry updated".to_string() } else { format!("{n} entries updated") });
            ui.drawer.try_set(None);
            if ui.selecting.get_untracked() { ui.done(); }
            ui.reload.run(());
        });
    };
    let has_times = one.as_ref().is_some_and(|e| e.end.is_some());
    // Focus moves into the drawer so Escape and Tab work straight away.
    let close_ref = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| if let Some(b) = close_ref.get() { let _ = b.focus(); });
    let did = crate::ui::dialog_focus(None);
    let note_ph = if notes.len() > 1 { "Keep each entry’s note" } else { "What did you work on?" };
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 animate-[fade-in_.25s_ease-out]" on:mousedown=move |ev| if ev.target() == ev.current_target() { close() }
            on:keydown=move |e| if e.key() == "Escape" && !picking.get_untracked() && !confirm.get_untracked() { e.stop_propagation(); close() }>
            <div role="dialog" id=did aria-modal="true" aria-labelledby="entry-drawer-title"
                class="absolute right-0 inset-y-0 w-full max-w-[460px] bg-surface border-l border-line flex flex-col animate-[slide-in-right_.45s_var(--ease-spring)]">
                <div class="flex items-start gap-3 p-6 pb-4">
                    <div class="flex-1 min-w-0">
                        <h2 id="entry-drawer-title" class="text-xl leading-[1.3] font-semibold">{if n == 1 { "Edit entry".to_string() } else { format!("Edit {n} entries") }}</h2>
                        <p class="text-xs leading-[1.5] text-muted mt-1">{sub}</p>
                    </div>
                    <button type="button" node_ref=close_ref on:click=move |_| close() aria-label="Close" class="size-11 grid place-items-center rounded-full hover:bg-surface-2 -mr-2 -mt-2"><Svg html=icon(lucide::X, "size-4") /></button>
                </div>
                <div class="flex-1 overflow-y-auto px-6 flex flex-col gap-5">
                    <div>
                        <p class="label">"Task"</p>
                        <button type="button" on:click=move |_| picking.set(true) class="input flex items-center gap-3 text-left">
                            {move || match shown_task() {
                                Some((b, c, t)) => view! { <BoardChip name=b color=c /><span class="truncate">{t}</span> }.into_any(),
                                None => view! { <span class="text-faint">{if multi_tasks > 1 { format!("Mixed — {multi_tasks} tasks") } else { "Choose a task…".into() }}</span> }.into_any(),
                            }}
                        </button>
                    </div>
                    <div>
                        <label class="label" for="entry-note">"Note"</label>
                        <textarea id="entry-note" class="textarea min-h-[72px]" maxlength="500" prop:value=move || note.get()
                            placeholder=move || if note_touched.get() { "What did you work on?" } else { note_ph }
                            on:input=move |e| { note.set(event_target_value(&e)); note_touched.set(true); }></textarea>
                    </div>
                    {has_times.then(|| view! {
                        <div class="grid grid-cols-2 gap-3">
                            <div><label class="label" for="entry-from">"Start"</label><input id="entry-from" type="time" class="input" prop:value=move || from.get() on:input=move |e| from.set(event_target_value(&e)) /></div>
                            <div><label class="label" for="entry-to">"End"</label><input id="entry-to" type="time" class="input" prop:value=move || to.get() on:input=move |e| to.set(event_target_value(&e)) /></div>
                        </div>
                    })}
                    <label class="flex items-center gap-3 cursor-pointer">
                        <span class="flex-1">
                            <span class="block text-sm font-medium">"Billable"</span>
                            <span class="block text-xs text-muted">{move || match billable.get() { None => "Mixed — choose to set all", Some(true) => "Counts towards client invoices", Some(false) => "Not billed to the client" }}</span>
                        </span>
                        <button type="button" role="switch" aria-checked=move || (billable.get() == Some(true)).to_string() aria-label="Billable"
                            on:click=move |_| billable.update(|b| *b = Some(*b != Some(true)))
                            class=move || if billable.get() == Some(true) { "relative h-5 w-9 shrink-0 rounded-full transition-colors bg-brand" } else { "relative h-5 w-9 shrink-0 rounded-full transition-colors bg-line-strong" }>
                            <span class=move || if billable.get() == Some(true) { "absolute top-0.5 size-4 rounded-full bg-white transition-[left] left-[18px]" } else { "absolute top-0.5 size-4 rounded-full bg-white transition-[left] left-0.5" }></span>
                        </button>
                    </label>
                    <p class="rounded-xl bg-brand-subtle px-4 py-3 text-xs leading-[1.5]">{period_label}</p>
                </div>
                <div class="flex items-center gap-2 p-6">
                    <button type="button" disabled=move || ui.pending.get() on:click=move |_| confirm.set(true) class="h-control px-4 rounded-full bg-hover text-delayed text-xs font-medium hover:bg-surface-2">
                        {if n > 1 { format!("Delete {n}") } else { "Delete".into() }}
                    </button>
                    <span class="flex-1"></span>
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close()>"Cancel"</button>
                    <button type="button" class="btn-primary btn-sm" disabled=move || ui.pending.get() on:click=save>{move || if ui.pending.get() { "Saving…" } else { "Save changes" }}</button>
                </div>
            </div>
        </div>
        {move || picking.get().then(|| view! {
            <TaskPickerModal title="Choose a task" description="" tasks=tasks.get_value()
                pick=Callback::new(move |t: TaskOpt| { task_id.set(t.id); picking.set(false); }) close=Callback::new(move |_| picking.set(false)) />
        })}
        {move || confirm.get().then(|| {
            let ids = ids_del.clone();
            view! {
                <Confirm title=if n == 1 { "Delete this entry?".to_string() } else { format!("Delete {n} entries?") } body="This can’t be undone." confirm_label="Delete" danger=true
                    on_confirm=Callback::new(move |_| {
                        confirm.set(false);
                        let ids = ids.clone();
                        ui.act("/api/time/bulk".into(), json!({ "ids": ids, "op": "delete" }), None, move || { ui.drawer.set(None); ui.done(); });
                    })
                    on_cancel=Callback::new(move |_| confirm.set(false)) />
            }
        })}
    }
}

// ───────────── Add time ─────────────

#[component]
fn AddTime(day: String, tasks: Vec<TaskOpt>, ui: Ui) -> impl IntoView {
    let task = RwSignal::new(None::<TaskOpt>);
    let date = RwSignal::new(day);
    let from = RwSignal::new("09:00".to_string());
    let to = RwSignal::new("10:00".to_string());
    let note = RwSignal::new(String::new());
    let at = move |hhmm: String| format!("{}T{hhmm}", date.get());
    let sec = move || ((ui::ms(&at(to.get())) - ui::ms(&at(from.get()))) / 1000.0) as i64;
    let tasks = StoredValue::new(tasks);
    let close = Callback::new(move |_| ui.adding.set(false));
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let Some(t) = task.get_untracked() else { return };
        let body = json!({
            "taskId": t.id,
            "start": ui::local_to_iso(&at(from.get_untracked())),
            "end": ui::local_to_iso(&at(to.get_untracked())),
            "note": note.get_untracked(),
        });
        ui.act("/api/time/log".into(), body, Some("Time added".into()), move || ui.adding.set(false));
    };
    view! {
        <Modal title="Add time" description="Log time you already worked against a board task." size="480" close=close>
            {move || match task.get() {
                None => view! { <TaskList tasks=tasks.get_value() pick=Callback::new(move |t| task.set(Some(t))) /> }.into_any(),
                Some(t) => view! {
                    <form class="flex flex-col gap-4" on:submit=submit>
                        <div class="flex items-center gap-3 rounded-lg bg-surface-2 px-3 py-2">
                            <div class="flex-1 min-w-0"><p class="text-sm truncate">{t.title.clone()}</p><BoardChip name=t.board.clone() color=t.color.clone() class="mt-1" /></div>
                            <button type="button" class="text-xs text-brand-text min-h-11 px-2" on:click=move |_| task.set(None)>"Change"</button>
                        </div>
                        <div class="grid grid-cols-3 gap-3">
                            <div><label class="label" for="add-date">"Date"</label><input id="add-date" type="date" class="input px-3" required=true prop:value=move || date.get() on:input=move |e| date.set(event_target_value(&e)) /></div>
                            <div><label class="label" for="add-from">"From"</label><input id="add-from" type="time" class="input px-3" required=true prop:value=move || from.get() on:input=move |e| from.set(event_target_value(&e)) /></div>
                            <div><label class="label" for="add-to">"To"</label><input id="add-to" type="time" class="input px-3" required=true prop:value=move || to.get() on:input=move |e| to.set(event_target_value(&e)) /></div>
                        </div>
                        <div><label class="label" for="add-note">"Note (optional)"</label><input id="add-note" class="input" maxlength="500" placeholder="What did you work on?" prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e)) /></div>
                        {move || (sec() <= 0).then(|| view! { <p class="text-xs text-delayed" role="alert">"The end must be after the start."</p> })}
                        <button class="btn-primary w-full" disabled=move || ui.pending.get() || sec() <= 0>{move || if sec() > 0 { format!("Add {}", hm(sec())) } else { "Add time".into() }}</button>
                    </form>
                }.into_any(),
            }}
        </Modal>
    }
}

// ───────────── Calendar (src/components/timesheet/CalendarClient.tsx) ─────────────

const HOUR: f64 = 56.0; // px per hour
const SNAP: i64 = 15; // minutes

#[derive(Clone, Deserialize)]
struct STask {
    id: String,
    title: String,
    board: String,
    color: String,
}
#[derive(Clone, Deserialize)]
struct Suggestion {
    day: String,
    start: String,
    end: String,
    text: String,
    task: STask,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cal {
    week_start: String,
    entries: Vec<Entry>,
    tasks: Vec<TaskOpt>,
    locked: bool,
    period: Period,
    suggestions: Vec<Suggestion>,
}

/// Minutes since local midnight.
fn min_of_day(iso: &str) -> i64 {
    let d = ui::date(iso);
    (d.get_hours() * 60 + d.get_minutes()) as i64
}
/// Local day + minutes → ISO instant.
fn at_min(day: &str, min: i64) -> String {
    let d = ui::date(&format!("{day}T00:00:00"));
    d.set_minutes(min as u32);
    d.to_iso_string().into()
}
fn today_iso() -> String { ui::ymd(&String::from(js_sys::Date::new_0().to_iso_string())) }

#[derive(Clone, Copy, PartialEq)]
struct Span {
    from: i64,
    to: i64,
}
#[derive(Clone, PartialEq)]
struct Pick {
    day: String,
    span: Span,
    task: Option<String>,
}

#[component]
pub fn CalendarTab() -> impl IntoView {
    let q = use_query_map();
    let week = Memo::new(move |_| q.with(|q| q.get("week").or_else(|| q.get("day"))));
    let mode_day = Memo::new(move |_| q.with(|q| q.get("cal")).as_deref() == Some("day"));
    let day_q = Memo::new(move |_| q.with(|q| q.get("day")));
    let data = RwSignal::new(None::<Cal>);
    let error = RwSignal::new(None::<String>);
    let load = move || {
        let url = match week.get_untracked() {
            Some(w) => format!("/api/times/calendar?week={w}"),
            None => "/api/times/calendar".to_string(),
        };
        api::load::<Cal>(&url, move |r| match r {
                Ok(c) => { data.try_set(Some(c)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    let reload = Callback::new(move |_| load());
    Effect::new(move |_| {
        week.with(|_| ());
        load();
    });
    let ui = Ui::new(reload);
    let pick = RwSignal::new(None::<Pick>);
    let drag = RwSignal::new(None::<(String, i64, i64)>);
    let now = RwSignal::new(js_sys::Date::now());
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(js_sys::Date::now()); }, std::time::Duration::from_secs(60)) {
        on_cleanup(move || h.clear());
    }
    view! {
        {move || match (data.get(), error.get()) {
            (Some(c), _) => cal_body(c, mode_day.get(), day_q.get(), ui, pick, drag, now).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div aria-label="Loading calendar"><crate::ui::Loader size=56 min_h="640px" /></div> }.into_any(),
        }}
        {move || pick.get().map(|p| {
            let tasks = data.with_untracked(|d| d.as_ref().map(|d| d.tasks.clone()).unwrap_or_default());
            let dur = (p.span.to - p.span.from) * 60;
            let title = format!("Log {} {} – {} to…", day_name(&p.day), clock(&at_min(&p.day, p.span.from)), clock(&at_min(&p.day, p.span.to)));
            let footer = Signal::derive(move || if ui.pending.get() { "Logging…".to_string() } else { format!("↑↓ to choose · Enter to log {}", hm(dur)) });
            let p2 = p.clone();
            let on_pick = Callback::new(move |t: TaskOpt| {
                if ui.pending.get_untracked() { return; }
                let body = json!({ "taskId": t.id, "start": at_min(&p2.day, p2.span.from), "end": at_min(&p2.day, p2.span.to) });
                ui.act("/api/time/log".into(), body, Some(format!("Logged {} to “{}”", hm(dur), t.title)), move || pick.set(None));
            });
            view! {
                <Modal title=title size="480" close=Callback::new(move |_| pick.set(None))>
                    <TaskList tasks=tasks pick=on_pick initial=p.task.clone().unwrap_or_default() footer=footer />
                </Modal>
            }
        })}
        {move || ui.drawer.get().map(|entries| {
            let (tasks, label) = data.with_untracked(|d| d.as_ref().map(|d| (d.tasks.clone(),
                format!("Pay period {} – {} is still open. Edits lock when it’s submitted.", short_date(&d.period.start), short_date(&d.period.end)))).unwrap_or_default());
            view! { <EntryDrawer entries=entries tasks=tasks period_label=label ui=ui /> }
        })}
    }
}

fn cal_href(week: &str, day_mode: bool, day: &str) -> String {
    if day_mode { format!("/timesheet?tab=calendar&week={week}&cal=day&day={day}") } else { format!("/timesheet?tab=calendar&week={week}") }
}

fn cal_body(c: Cal, day_mode: bool, day_q: Option<String>, ui: Ui, pick: RwSignal<Option<Pick>>, drag: RwSignal<Option<(String, i64, i64)>>, now: RwSignal<f64>) -> impl IntoView {
    let today = today_iso();
    let week_days: Vec<String> = (0..7).map(|i| add_iso(&c.week_start, i)).collect();
    let days: Vec<String> = if day_mode {
        vec![match day_q.filter(|d| week_days.contains(d)) {
            Some(d) => d,
            None if week_days.contains(&today) => today.clone(),
            None => week_days[0].clone(),
        }]
    } else {
        week_days.clone()
    };
    let entry_day = |e: &Entry| ui::ymd(&e.start);
    let mut mins: Vec<i64> = vec![];
    for e in &c.entries {
        mins.push(min_of_day(&e.start));
        mins.push(match &e.end { Some(x) => { let m = min_of_day(x); if m == 0 { 24 * 60 } else { m } } None => min_of_day(&String::from(js_sys::Date::new_0().to_iso_string())) });
    }
    let start_h = mins.iter().map(|m| m / 60).min().unwrap_or(7).min(7).max(0);
    let end_h = mins.iter().map(|m| (m + 59) / 60).max().unwrap_or(18).max(18).min(24);
    let hours: Vec<i64> = (start_h..end_h).collect();
    let height = hours.len() as f64 * HOUR;
    let week_sec: i64 = c.entries.iter().map(|e| e.sec).sum();
    let last = week_days[6].clone();
    let range = {
        let same_month = c.week_start[5..7] == last[5..7];
        let a = if same_month { day_num(&c.week_start) } else { short_date(&c.week_start) };
        format!("{a} – {} {}", short_date(&last), &last[..4])
    };
    let label = if day_mode {
        let d = &days[0];
        format!("{} {} {}", nd(d).format("%A"), short_date(d), &d[..4])
    } else {
        range
    };
    let (prev, next) = if day_mode {
        let (p, n) = (add_iso(&days[0], -1), add_iso(&days[0], 1));
        (cal_href(&p, true, &p), cal_href(&n, true, &n))
    } else {
        (cal_href(&add_iso(&c.week_start, -7), false, ""), cal_href(&add_iso(&c.week_start, 7), false, ""))
    };
    let first_day = days[0].clone();
    let (to_day, to_week) = (cal_href(&c.week_start, true, &first_day), cal_href(&c.week_start, false, ""));
    let today_href = if day_mode { format!("/timesheet?tab=calendar&cal=day&day={today}") } else { "/timesheet?tab=calendar".to_string() };
    let locked = c.locked;
    let cols = format!("grid-template-columns:56px repeat({}, minmax(0, 1fr))", days.len());
    let seg = |on: bool| if on { "seg-item px-4 seg-on" } else { "seg-item px-4" };

    let min_at = move |offset_y: f64| -> i64 {
        let m = start_h as f64 * 60.0 + offset_y / HOUR * 60.0;
        ((m / SNAP as f64).round() as i64 * SNAP).clamp(start_h * 60, end_h * 60)
    };
    let top_of = move |min: i64| (min - start_h * 60) as f64 / 60.0 * HOUR;

    view! {
        <div class="flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-3">
                <div class="flex items-center gap-3">
                    <A href=prev attr:aria-label="Previous" attr:class="size-control grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_LEFT, "size-4") /></A>
                    <span class="text-base leading-[1.4] font-semibold whitespace-nowrap">{label}</span>
                    <A href=next attr:aria-label="Next" attr:class="size-control grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_RIGHT, "size-4") /></A>
                </div>
                <nav class="seg" aria-label="Calendar view">
                    <a href=to_day aria-current=day_mode.then_some("page") class=seg(day_mode)>"Day"</a>
                    <a href=to_week aria-current=(!day_mode).then_some("page") class=seg(!day_mode)>"Week"</a>
                </nav>
                <A href=today_href attr:class="h-control px-4 flex items-center rounded-full text-xs font-medium text-brand-text hover:bg-surface-2">"Today"</A>
                <p class="ml-auto text-xs text-muted">"Working hours 08:00 – 18:00 · "<b class="text-base text-fg font-semibold">{format!("Week {}", hm(week_sec))}</b></p>
            </div>
            {locked.then(|| view! { <p class="text-xs text-muted">"This week is submitted and locked — reopen it to change time."</p> })}

            <div class="grid xl:grid-cols-[1fr_250px] gap-4 row-stretch">
                <div class="card overflow-x-auto">
                    <div class="grid min-w-[720px]" style=cols>
                        <div class="border-b border-line"></div>
                        {days.iter().map(|d| {
                            let sec: i64 = c.entries.iter().filter(|e| entry_day(e) == *d).map(|e| e.sec).sum();
                            let is_today = *d == today;
                            view! {
                                <div class="border-b border-l border-line px-3 py-2.5">
                                    <p class=if is_today { "text-xs text-brand-text" } else { "text-xs text-muted" }>
                                        {day_name(d)}" "<b class=if is_today { "text-sm font-semibold text-brand-text" } else { "text-sm font-semibold text-fg" }>{day_num(d)}</b>
                                    </p>
                                    <p class="text-xs text-muted tabular-nums">{if sec > 0 { view! { <span>{hm(sec)}</span> }.into_any() } else { view! { <span class="text-faint">"—"</span> }.into_any() }}</p>
                                </div>
                            }
                        }).collect_view()}
                        <div class="relative" style=format!("height:{height}px")>
                            {hours.iter().enumerate().map(|(i, h)| view! {
                                <span class="absolute left-3 text-xs text-muted tabular-nums" style=format!("top:{}px", i as f64 * HOUR + 4.0)>{format!("{h:02}:00")}</span>
                            }).collect_view()}
                        </div>
                        {days.iter().map(|d| {
                            let d = d.clone();
                            let (dd, dm, du) = (d.clone(), d.clone(), d.clone());
                            let sel_day = d.clone();
                            let day_entries: Vec<Entry> = c.entries.iter().filter(|e| entry_day(e) == d).cloned().collect();
                            let sel = move || {
                                if let Some((sd, a, b)) = drag.get() { if sd == sel_day { return Some(Span { from: a.min(b), to: a.max(b) }); } }
                                pick.with(|p| p.as_ref().filter(|p| p.day == sel_day).map(|p| p.span))
                            };
                            let label_day = d.clone();
                            let now_day = d.clone();
                            view! {
                                <div class=if locked { "relative border-l border-line touch-none select-none" } else { "relative border-l border-line touch-none select-none cursor-crosshair" }
                                    style=format!("height:{height}px")
                                    on:pointerdown=move |e: leptos::ev::PointerEvent| {
                                        use wasm_bindgen::JsCast;
                                        if locked || e.button() != 0 || e.target() != e.current_target() { return; }
                                        if let Some(el) = e.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) { let _ = el.set_pointer_capture(e.pointer_id()); }
                                        let m = min_at(e.offset_y() as f64);
                                        pick.set(None);
                                        drag.set(Some((dd.clone(), m, m)));
                                    }
                                    on:pointermove=move |e: leptos::ev::PointerEvent| {
                                        if drag.with_untracked(|x| x.as_ref().is_some_and(|x| x.0 == dm)) {
                                            let m = min_at(e.offset_y() as f64);
                                            drag.update(|x| if let Some(x) = x { x.2 = m });
                                        }
                                    }
                                    on:pointerup=move |_| {
                                        let Some((sd, a, b)) = drag.get_untracked() else { return };
                                        if sd != du { return; }
                                        let (mut from, mut to) = (a.min(b), a.max(b));
                                        if to - from < SNAP { to = (end_h * 60).min(from + 60); } // a click logs an hour
                                        if to - from < SNAP { from = to - 60; }
                                        drag.set(None);
                                        pick.set(Some(Pick { day: du.clone(), span: Span { from, to }, task: None }));
                                    }>
                                    {hours.iter().enumerate().map(|(i, _)| view! { <span aria-hidden="true" class="pointer-events-none absolute inset-x-0 border-t border-line/60" style=format!("top:{}px", i as f64 * HOUR)></span> }).collect_view()}
                                    {lanes(day_entries).into_iter().map(|(e, lane, n)| {
                                        let top = top_of(min_of_day(&e.start));
                                        let (left, width) = (lane as f64 / n as f64 * 100.0, 100.0 / n as f64);
                                        let h = (e.sec as f64 / 3600.0 * HOUR - 2.0).max(22.0);
                                        let running = e.end.is_none();
                                        let leave = e.source == "LEAVE";
                                        let editable = !locked && !leave;
                                        let color = e.task.as_ref().and_then(|t| t.color.clone()).unwrap_or_else(|| "#6AA8F8".into());
                                        let title = if leave { "Time off".to_string() } else { e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "(deleted task)".into()) };
                                        let aria = format!("{}, {} – {}, {}", e.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "Time off".into()), clock(&e.start), e.end.as_deref().map(clock).unwrap_or("now".into()), hm(e.sec));
                                        let meta = if running { format!("running · {}", hm(e.sec)) } else { format!("{}{}", hm(e.sec), if e.billable && !leave { " · billable" } else { "" }) };
                                        let e2 = e.clone();
                                        view! {
                                            <button type="button" disabled=!editable on:click=move |_| ui.drawer.set(Some(vec![e2.clone()])) aria-label=aria
                                                class=if running { "absolute rounded-lg px-2 py-1 text-left overflow-hidden flex flex-col border-t-2 disabled:cursor-default bg-brand-subtle outline outline-1 outline-[#35557A]" } else { "absolute rounded-lg px-2 py-1 text-left overflow-hidden flex flex-col border-t-2 disabled:cursor-default bg-surface-2 hover:bg-hover" }
                                                style=format!("top:{top}px;height:{h}px;left:calc({left}% + 4px);width:calc({width}% - 8px);border-top-color:{color}")>
                                                <span class="text-xs leading-[1.35] font-medium line-clamp-2">{title}</span>
                                                {(h > 40.0).then(|| view! { <span class=if running { "text-xs text-brand-text" } else { "text-xs text-muted" }>{meta}</span> })}
                                            </button>
                                        }
                                    }).collect_view()}
                                    {move || sel().map(|s| {
                                        let d = label_day.clone();
                                        view! {
                                            <div aria-hidden="true" class="pointer-events-none absolute inset-x-1 rounded-lg border border-dashed border-focus bg-brand-subtle px-2 py-1"
                                                style=format!("top:{}px;height:{}px", top_of(s.from), ((s.to - s.from) as f64 / 60.0 * HOUR).max(22.0))>
                                                <p class="text-xs font-medium">{format!("{} – {}", clock(&at_min(&d, s.from)), clock(&at_min(&d, s.to)))}</p>
                                                <p class="text-xs text-brand-text">{format!("{} · pick a task", hm((s.to - s.from) * 60))}</p>
                                            </div>
                                        }
                                    })}
                                    {move || {
                                        let n = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(now.get()));
                                        let (h, m) = (n.get_hours() as i64, n.get_minutes() as i64);
                                        (now_day == today_iso() && h >= start_h && h < end_h).then(|| view! {
                                            <span aria-hidden="true" class="pointer-events-none absolute inset-x-0 h-0.5 bg-delayed" style=format!("top:{}px", top_of(h * 60 + m))></span>
                                        })
                                    }}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                </div>
                {not_logged(c.suggestions.clone(), locked, pick)}
            </div>
        </div>
    }
}

/// "Not logged yet": board activity this week with no time against it. "Log" pre-fills the span and task.
fn not_logged(items: Vec<Suggestion>, locked: bool, pick: RwSignal<Option<Pick>>) -> impl IntoView {
    let n = items.len();
    view! {
        <div class="flex flex-col gap-3">
            <section aria-labelledby="nly-title" class="card p-4 flex flex-col gap-3">
                <div class="flex items-center gap-2">
                    <h2 id="nly-title" class="text-base leading-[1.4] font-semibold flex-1">"Not logged yet"</h2>
                    {(n > 0).then(|| view! { <span class="rounded-full bg-hover px-2 text-xs leading-[1.5] text-muted tabular-nums">{n}</span> })}
                </div>
                {(n == 0).then(|| view! { <p class="text-xs text-muted">"Nothing missing — your board activity this week has time against it."</p> })}
                <ul class="flex flex-col gap-2">
                    {items.into_iter().map(|s| {
                        let from = min_of_day(&s.start);
                        let to = { let m = min_of_day(&s.end); if m == 0 { 24 * 60 } else { m } };
                        let p = Pick { day: s.day.clone(), span: Span { from, to }, task: Some(s.task.id.clone()) };
                        let aria = format!("Log {} – {} to {}", clock(&s.start), clock(&s.end), s.task.title);
                        view! {
                            <li class="rounded-xl bg-surface-2 p-3 flex flex-col gap-2">
                                <p class="flex items-start gap-2 text-sm leading-[1.4] font-medium"><Svg html=icon(lucide::ZAP, "size-4 shrink-0 mt-0.5 text-brand-text") /><span class="min-w-0">{s.text.clone()}</span></p>
                                <p class="text-xs text-muted tabular-nums">{format!("{} {} – {} · Board activity", day_name(&ui::ymd(&s.start)), clock(&s.start), clock(&s.end))}</p>
                                <div class="flex items-center gap-2">
                                    <span class="flex-1 min-w-0 flex items-center gap-1.5 text-xs text-muted"><span aria-hidden="true" class="size-2 rounded-[2px] shrink-0" style=format!("background:{}", s.task.color)></span><span class="truncate">{s.task.board.clone()}</span></span>
                                    {(!locked).then(|| view! { <button type="button" class="btn-tonal btn-sm" aria-label=aria on:click=move |_| pick.set(Some(p.clone()))>"Log"</button> })}
                                </div>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </section>
            <p class="rounded-xl border border-dashed border-line px-4 py-3 flex items-start gap-2 text-xs leading-[1.5] text-muted">
                <Svg html=icon(lucide::CALENDAR_DAYS, "size-4 shrink-0 text-faint") />
                <span>"Connect Google or Outlook calendar · "<span class="text-faint">"coming soon"</span></span>
            </p>
        </div>
    }
}

// ───────────── Timesheet (src/components/timesheet/MySheetTab.tsx, TimesheetGrid.tsx, TimesheetClient.tsx) ─────────────

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct TsRow {
    task_id: String,
    label: String,
    board: String,
    color: String,
    per_day: Vec<i64>,
    read_only: bool,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TsWeek {
    week_start: String,
    days: Vec<String>,
    day_labels: Vec<String>,
    today_idx: i64,
    rows: Vec<TsRow>,
    billable_sec: i64,
    last_week_rows: i64,
    locked: bool,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TsSheetInfo {
    id: Option<String>,
    review_note: Option<String>,
    reviewed_by: Option<String>,
}
#[derive(Clone, Deserialize)]
struct TsSentBack {
    title: String,
    note: Option<String>,
    line: String,
}
#[derive(Clone, Deserialize)]
struct TsSummary {
    title: String,
    line: String,
    cells: Vec<(String, String)>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TsSubmit {
    label: String,
    closes: String,
    week1_sec: i64,
    week2_sec: i64,
    capacity_sec: i64,
    billable_sec: i64,
    gaps: Vec<String>,
    under: Vec<String>,
    future: Option<String>,
    #[serde(default)]
    empty_days: i64,
    disabled: bool,
    self_approve: bool,
}
#[derive(Clone, Deserialize)]
struct TsCheck {
    icon: String,
    text: String,
}
#[derive(Clone, Deserialize)]
struct TsEntry {
    id: String,
    when: String,
    title: Option<String>,
    note: Option<String>,
    source: String,
    billable: bool,
    running: bool,
    sec: i64,
    editable: bool,
}
#[derive(Clone, Deserialize, PartialEq)]
struct TsTask {
    id: String,
    title: String,
    board: String,
    color: String,
}
#[derive(Clone, Deserialize)]
struct TsPerson {
    id: String,
    name: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TsPeriod {
    start: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sheet {
    week_start: String,
    period_view: bool,
    week_label: String,
    period_label: String,
    prev_week: String,
    next_week: String,
    prev_period: String,
    next_period: String,
    this_week: String,
    view_user: TsPerson,
    is_mine: bool,
    manager: bool,
    team: Vec<TsPerson>,
    period: TsPeriod,
    period_status: String,
    shown_status: String,
    sheet: TsSheetInfo,
    week: TsWeek,
    weeks: Vec<TsWeek>,
    week_titles: Vec<String>,
    locked: bool,
    period_locked: bool,
    locked_title: String,
    locked_line: String,
    sent_back: Option<TsSentBack>,
    summary: TsSummary,
    submit: TsSubmit,
    checks: Vec<TsCheck>,
    review_link: String,
    #[serde(default)]
    review_label: Option<String>,
    can_reopen: bool,
    csv: String,
    entries: Vec<TsEntry>,
    tasks: Vec<TsTask>,
    default_date: String,
    require_note: bool,
}

/// parseDurationInput: "1:30", "1.5", "1.5h", "90m", "1h30" → seconds; "" → 0; anything else → None.
fn parse_duration(raw: &str) -> Option<i64> {
    let s = raw.trim().to_lowercase().replacen(',', ".", 1);
    if s.is_empty() { return Some(0); }
    let digits = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
    if let Some((h, m)) = s.split_once(':') {
        return (digits(h) && digits(m) && h.len() <= 2 && m.len() <= 2).then(|| h.parse::<i64>().unwrap() * 3600 + m.parse::<i64>().unwrap() * 60);
    }
    let num = s.strip_suffix('h').unwrap_or(&s).trim_end();
    if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == '.') && num.matches('.').count() <= 1 && !num.starts_with('.') && !num.ends_with('.') {
        return num.parse::<f64>().ok().map(|h| (h * 3600.0).round() as i64);
    }
    for suf in ["min", "m"] {
        if let Some(m) = s.strip_suffix(suf).map(str::trim_end) {
            if digits(m) { return Some(m.parse::<i64>().unwrap() * 60); }
        }
    }
    if let Some((h, rest)) = s.split_once('h') {
        let m = rest.trim().strip_suffix('m').unwrap_or(rest.trim());
        if digits(h.trim()) && digits(m) { return Some(h.trim().parse::<i64>().unwrap() * 3600 + m.parse::<i64>().unwrap() * 60); }
    }
    None
}
fn cell_fmt(sec: i64) -> String { if sec != 0 { hm(sec) } else { String::new() } }
fn status_tag(s: &str) -> (&'static str, &'static str) {
    match s {
        "SUBMITTED" => ("tag-warning", "Submitted"),
        "APPROVED" => ("tag-done", "Approved"),
        "REJECTED" => ("tag-delayed", "Sent back"),
        "LOCKED" => ("tag-new", "Locked"),
        _ => ("tag-new", "Draft"),
    }
}
const PILL: &str = "h-control px-4 grid place-items-center rounded-full border border-hover bg-surface-2 text-xs leading-[1.3] font-medium hover:bg-hover";

/// Grid state that outlives a reload: rows added by hand and the cell that had focus.
#[derive(Clone, Copy)]
struct GridUi {
    extra: RwSignal<Vec<(String, String)>>,
    copied: RwSignal<Vec<String>>,
    focus: StoredValue<Option<String>>,
    draft: StoredValue<Option<(String, String)>>,
}

#[component]
pub fn TimesheetTab() -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<Sheet>);
    let error = RwSignal::new(None::<String>);
    let url = Memo::new(move |_| {
        let (w, u, v) = q.with(|q| (q.get("week"), q.get("user"), q.get("view")));
        let mut p = vec![];
        if let Some(w) = w { p.push(format!("week={w}")); }
        if let Some(u) = u { p.push(format!("user={u}")); }
        if v.as_deref() == Some("period") { p.push("view=period".into()); }
        format!("/api/times/sheet?{}", p.join("&"))
    });
    let g = GridUi { extra: RwSignal::new(vec![]), copied: RwSignal::new(vec![]), focus: StoredValue::new(None), draft: StoredValue::new(None) };
    let load = move || {
        let u = url.get_untracked();
        api::load::<Sheet>(&u, move |r| match r {
                Ok(s) => {
                    // Remember the focused grid cell (and what it holds) so the re-rendered grid can restore it.
                    if let Some(a) = document().active_element() {
                        if let Some(k) = a.get_attribute("data-k") {
                            use wasm_bindgen::JsCast;
                            let v = a.dyn_ref::<web_sys::HtmlInputElement>().map(|i| i.value()).unwrap_or_default();
                            g.focus.set_value(Some(k.clone()));
                            g.draft.set_value(Some((k, v)));
                        }
                    }
                    error.try_set(None);
                    data.try_set(Some(s));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    Effect::new(move |_| {
        url.with(|_| ());
        load();
    });
    let ui = Ui::new(Callback::new(move |_| load()));
    view! {
        {move || match (data.get(), error.get()) {
            (Some(d), _) => sheet_body(d, ui, g).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
        }}
    }
}

fn sheet_body(d: Sheet, ui: Ui, g: GridUi) -> impl IntoView {
    let user_q = if d.is_mine { String::new() } else { format!("&user={}", d.view_user.id) };
    let href = {
        let user_q = user_q.clone();
        move |week: &str, period: bool| format!("/timesheet?tab=sheet&week={week}{}{user_q}", if period { "&view=period" } else { "" })
    };
    let pv = d.period_view;
    let (prev, next, nav_label) = if pv {
        (href(&d.prev_period, true), href(&d.next_period, true), d.period_label.clone())
    } else {
        (href(&d.prev_week, false), href(&d.next_week, false), d.week_label.clone())
    };
    let (to_week, to_period, this_week) = (href(&d.week_start, false), href(&d.week_start, true), href(&d.this_week, pv));
    let quiet = |on: bool| if on { "seg-item bg-surface-2 text-fg" } else { "seg-item" };
    let (tag, tag_label) = status_tag(&d.shown_status);
    let navigate = leptos_router::hooks::use_navigate();
    let who = RwSignal::new(d.view_user.id.clone());
    let view_week = d.week_start.clone();
    let view_href = move || format!("/timesheet?tab=sheet&week={view_week}&user={}", who.get());
    let tasks = d.tasks.clone();
    let editable_week = |w: &TsWeek| d.is_mine && !w.locked;
    let grids: Vec<(Option<String>, TsWeek, bool)> = if pv {
        d.weeks.iter().zip(d.week_titles.iter()).map(|(w, t)| (Some(t.clone()), w.clone(), editable_week(w))).collect()
    } else {
        vec![(None, d.week.clone(), editable_week(&d.week))]
    };
    let show_submit = d.is_mine && !d.period_locked && d.period_status != "SUBMITTED" && d.period_status != "APPROVED";
    let submit_open = RwSignal::new(false);
    let reopen_id = d.sheet.id.clone().filter(|_| d.can_reopen);
    let n_checks = d.checks.len();
    let manual_locked = d.locked.then(|| if d.period_locked { "Period locked" } else { "Submitted · locked" });
    view! {
        <div class="flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-3">
                <div class="flex items-center gap-3">
                    <A href=prev attr:aria-label="Previous" attr:class="size-control grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_LEFT, "size-4") /></A>
                    <span class="text-base leading-[1.4] font-semibold whitespace-nowrap">{nav_label}</span>
                    <A href=next attr:aria-label="Next" attr:class="size-control grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_RIGHT, "size-4") /></A>
                </div>
                <nav aria-label="Timesheet view" class="seg bg-surface">
                    <a href=to_week aria-current=(!pv).then_some("page") class=quiet(!pv)>"Week"</a>
                    <a href=to_period aria-current=pv.then_some("page") class=quiet(pv)>"Pay period"</a>
                </nav>
                <A href=this_week attr:class="btn-secondary btn-sm">"This week"</A>
                {d.manager.then(|| {
                    let navigate = navigate.clone();
                    view! {
                        <div class="flex items-center gap-3">
                            <select aria-label="Whose timesheet" class="input w-[200px] text-sm" on:change=move |e| who.set(event_target_value(&e))>
                                {d.team.iter().map(|u| view! { <option value=u.id.clone() selected=u.id == d.view_user.id>{u.name.clone()}</option> }).collect_view()}
                            </select>
                            <button class="h-control px-4 rounded-full border border-hover bg-surface-2 text-xs leading-[1.3] font-medium hover:bg-hover" on:click=move |_| navigate(&view_href(), Default::default())>"View"</button>
                        </div>
                    }
                })}
                <div class="flex items-center gap-3 ml-auto">
                    <span class=format!("{tag} leading-[1.3] font-medium")>{tag_label}</span>
                    <a class=PILL href=d.csv.clone() download="">"CSV"</a>
                    {show_submit.then(|| view! {
                        <button class="btn-primary btn-sm" disabled=move || ui.pending.get() || d.submit.disabled on:click=move |_| submit_open.set(true)>
                            {if d.period_status == "REJECTED" { "Resubmit pay period" } else { "Submit pay period" }}
                        </button>
                    })}
                    {reopen_id.map(|id| view! {
                        <button class=PILL disabled=move || ui.pending.get() on:click=move |_| ui.act(format!("/api/timesheets/{id}/reopen"), json!({}), Some("Week reopened for edits".into()), || {})>"Reopen"</button>
                    })}
                </div>
            </div>
            {match (d.sent_back.clone(), d.sheet.review_note.clone()) {
                (Some(s), _) => view! {
                    <section aria-label="Sent back" class="card px-5 py-4 flex flex-wrap items-center gap-x-6 gap-y-2">
                        <h2 class="text-sm font-semibold text-warning">{s.title}</h2>
                        {s.note.map(|n| view! { <p class="flex items-center gap-2 text-xs text-muted min-w-0"><Svg html=icon(lucide::CLOCK, "size-4 text-warning shrink-0") /><q class="text-fg">{n}</q></p> })}
                        <p class="text-xs text-muted ml-auto">{s.line}</p>
                    </section>
                }.into_any(),
                (None, Some(n)) => view! { <p class="text-sm rounded-xl bg-surface-2 text-warning px-4 py-3">{format!("Note{}: {n}", d.sheet.reviewed_by.clone().map(|b| format!(" from {b}")).unwrap_or_default())}</p> }.into_any(),
                _ => ().into_any(),
            }}
            {d.period_locked.then(|| view! {
                <section aria-label="Locked" class="card px-5 py-4 flex flex-wrap items-center gap-x-6 gap-y-2">
                    <h2 class="text-sm font-semibold text-brand-text">{d.locked_title.clone()}</h2>
                    <p class="flex items-center gap-2 text-xs text-muted"><Svg html=icon(lucide::LOCK, "size-4 text-warning shrink-0") />{d.locked_line.clone()}</p>
                </section>
            })}
            {(n_checks > 0).then(|| view! {
                <section aria-label="Before you submit" class="card px-6 py-4 flex flex-wrap items-center gap-x-6 gap-y-2">
                    <h2 class="text-sm font-semibold">"Before you submit"</h2>
                    {d.checks.iter().take(4).map(|c| {
                        let ic = match c.icon.as_str() { "calendar" => lucide::CALENDAR_DAYS, "zap" => lucide::ZAP, _ => lucide::CLOCK };
                        view! { <span class="flex items-center gap-2 text-xs text-muted"><Svg html=icon(ic, "size-4 text-warning shrink-0") />{c.text.clone()}</span> }
                    }).collect_view()}
                    {(n_checks > 4).then(|| view! { <span class="text-xs text-muted">{format!("+{} more", n_checks - 4)}</span> })}
                    <A href=d.review_link.clone() attr:class="ml-auto btn-secondary btn-sm">{d.review_label.clone().unwrap_or_else(|| "Review gaps".into())}</A>
                </section>
            })}
            {(!d.is_mine).then(|| view! { <p class="text-sm text-muted">"Viewing "<b class="text-fg">{d.view_user.name.clone()}</b>"’s timesheet."</p> })}

            {grids.into_iter().map(|(title, w, editable)| match title {
                Some(t) => view! {
                    <section aria-label=t.split(" · ").next().unwrap_or("Week").to_string() class="space-y-3">
                        <h2 class="text-base leading-[1.4] font-semibold">{t.clone()}</h2>
                        <TsGrid w=w editable=editable tasks=tasks.clone() ui=ui g=g />
                    </section>
                }.into_any(),
                None => view! { <TsGrid w=w editable=editable tasks=tasks.clone() ui=ui g=g /> }.into_any(),
            }).collect_view()}

            <section aria-label="Pay period summary" class="card flex flex-wrap items-center gap-6 px-5 py-3.5">
                <div class="flex flex-col gap-0.5 text-xs whitespace-nowrap">
                    <p class="leading-[1.3] font-semibold text-faint">{d.summary.title.clone()}</p>
                    <p class="leading-[1.5] text-muted">{d.summary.line.clone()}</p>
                </div>
                {d.summary.cells.iter().map(|(k, v)| view! {
                    <div class="flex flex-col gap-0.5 text-xs whitespace-nowrap">
                        <p class="leading-[1.5] text-faint">{k.clone()}</p>
                        <p class="leading-[1.3] font-medium tabular-nums">{v.clone()}</p>
                    </div>
                }).collect_view()}
                {(!pv).then(|| view! { <A href=href(&d.week_start, true) attr:class="ml-auto h-11 flex items-center text-xs leading-[1.3] font-medium text-brand-text hover:underline">"View both weeks"</A> })}
            </section>

            <div class="grid lg:grid-cols-[1fr_384px] gap-4 row-stretch">
                <div class="card overflow-hidden">
                    <h2 class="px-6 pt-6 pb-3 text-base leading-[1.4] font-semibold">"Entries"</h2>
                    <ul class="divide-y divide-line border-t border-line">
                        {d.entries.iter().map(|e| ts_entry(e.clone(), ui)).collect_view()}
                        {d.entries.is_empty().then(|| view! { <li class="px-6 py-4 text-sm text-muted">"No entries this week."</li> })}
                    </ul>
                </div>
                {d.is_mine.then(|| view! {
                    <div class="card p-6">
                        <h2 class=if d.locked { "text-base leading-[1.4] font-semibold mb-3 text-muted" } else { "text-base leading-[1.4] font-semibold mb-3" }>
                            {if d.locked { "Add time manually · locked" } else { "Add time manually" }}
                        </h2>
                        <ManualEntry tasks=d.tasks.clone() default_date=d.default_date.clone() locked=manual_locked require_note=d.require_note ui=ui />
                    </div>
                })}
            </div>
        </div>
        {move || submit_open.get().then(|| view! { <SubmitModal s=d.submit.clone() period=d.period.start.clone() ui=ui close=Callback::new(move |_| submit_open.set(false)) /> })}
    }
}

fn ts_entry(e: TsEntry, ui: Ui) -> impl IntoView {
    let (id, billable) = (e.id.clone(), e.billable);
    let id2 = id.clone();
    let what = if e.source == "LEAVE" {
        view! { <span class="flex-1 min-w-0 truncate">{format!("Time off — {}", e.note.clone().unwrap_or_default())}</span> }.into_any()
    } else {
        view! {
            <span class="flex-1 min-w-0 truncate">
                {e.title.clone().unwrap_or_else(|| "(deleted task)".into())}
                {e.note.clone().filter(|n| !n.is_empty()).map(|n| view! { <span class="text-fg">{format!(" — {n}")}</span> })}
            </span>
        }.into_any()
    };
    let src = match e.source.as_str() { "MANUAL" => "manual", "LEAVE" => "leave", _ => "timer" };
    view! {
        <li class="group px-6 min-h-[42px] flex items-center gap-3 text-sm">
            <span class="w-[110px] shrink-0 text-xs leading-[1.5] text-muted">{e.when.clone()}</span>
            {what}
            {e.editable.then(|| view! {
                <span class="hidden group-hover:flex group-focus-within:flex items-center gap-1">
                    <button disabled=move || ui.pending.get() aria-pressed=billable.to_string()
                        title=if billable { "Billable — click to mark non-billable" } else { "Non-billable — click to mark billable" }
                        class=if billable { "size-11 grid place-items-center rounded hover:bg-hover text-delivered" } else { "size-11 grid place-items-center rounded hover:bg-hover text-faint" }
                        on:click=move |_| ui.act(format!("/api/time/entries/{id}/billable"), json!({ "billable": !billable }), None, || {})>
                        <Svg html=icon(lucide::DOLLAR_SIGN, "size-3.5") />
                    </button>
                    <button disabled=move || ui.pending.get() aria-label="Delete entry" class="size-11 grid place-items-center rounded text-faint hover:text-delayed hover:bg-hover"
                        on:click=move |_| ui.act(format!("/api/time/entries/{id2}/delete"), json!({}), Some("Entry deleted".into()), || {})>
                        <Svg html=icon(lucide::TRASH, "size-3.5") />
                    </button>
                </span>
            })}
            <span class="text-xs text-faint w-12 text-right">{src}</span>
            <span class=if e.running { "tabular-nums w-[72px] text-right text-brand-text font-semibold" } else { "tabular-nums w-[72px] text-right" }>{if e.running { "running".to_string() } else { hm(e.sec) }}</span>
        </li>
    }
}

#[component]
fn TsGrid(w: TsWeek, editable: bool, tasks: Vec<TsTask>, ui: Ui, g: GridUi) -> impl IntoView {
    let wk = w.week_start.clone();
    let known: Vec<String> = w.rows.iter().map(|r| r.task_id.clone()).collect();
    let picking = RwSignal::new(false);
    let w = StoredValue::new(w);
    let tasks = StoredValue::new(tasks);
    let known = StoredValue::new(known);
    let wk_s = StoredValue::new(wk);
    let rows = Memo::new(move |_| {
        let wk = wk_s.get_value();
        let mut rows = w.with_value(|w| w.rows.clone());
        let known = known.get_value();
        g.extra.with(|x| {
            for (week, id) in x.iter().filter(|(week, id)| *week == wk && !known.contains(id)) {
                let _ = week;
                let t = tasks.with_value(|ts| ts.iter().find(|t| &t.id == id).cloned());
                rows.push(TsRow {
                    task_id: id.clone(),
                    label: t.as_ref().map(|t| t.title.clone()).unwrap_or_else(|| "Task".into()),
                    board: t.as_ref().map(|t| t.board.clone()).unwrap_or_default(),
                    color: t.map(|t| t.color).unwrap_or_else(|| "#727272".into()),
                    per_day: vec![0; 7],
                    read_only: false,
                });
            }
        });
        rows
    });
    // Put focus back on the cell that had it before the reload (and what was being typed there).
    request_animation_frame(move || {
        let Some(k) = g.focus.get_value() else { return };
        g.focus.set_value(None);
        if let Some(el) = document().query_selector(&format!("input[data-k=\"{k}\"]")).ok().flatten() {
            use wasm_bindgen::JsCast;
            if let Ok(input) = el.dyn_into::<web_sys::HtmlInputElement>() {
                if let Some((dk, v)) = g.draft.get_value() { if dk == k { input.set_value(&v); } }
                let _ = input.focus();
            }
        }
    });
    let commit = move |task_id: String, day_idx: usize, raw: String, prev: i64| -> bool {
        let Some(sec) = parse_duration(&raw) else {
            ui.t.error(format!("“{raw}” isn't a duration. Try 1:30, 1.5 or 90m."));
            return false;
        };
        if (sec - prev).abs() < 30 { return true; }
        let date = w.with_value(|w| w.days[day_idx].clone());
        ui.act("/api/time/day-total".into(), json!({ "taskId": task_id, "date": date, "seconds": sec }), None, || {});
        true
    };
    let move_to = |el: &web_sys::HtmlInputElement, dr: i64| {
        let r = el.get_attribute("data-r").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0) + dr;
        let c = el.get_attribute("data-c").unwrap_or_default();
        let wk = el.get_attribute("data-w").unwrap_or_default();
        if let Some(n) = document().query_selector(&format!("input[data-w=\"{wk}\"][data-r=\"{r}\"][data-c=\"{c}\"]")).ok().flatten() {
            use wasm_bindgen::JsCast;
            if let Ok(n) = n.dyn_into::<web_sys::HtmlElement>() { let _ = n.focus(); }
        }
    };
    let copy_rows = move |_| {
        let wk = wk_s.get_value();
        spawn_local(async move {
            match api::post::<Value, _>("/api/time/copy-last-week", &json!({ "week": wk })).await {
                Ok(v) => {
                    let ids: Vec<String> = v["taskIds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    g.extra.update(|x| for id in ids { if !x.iter().any(|(w, i)| *w == wk && *i == id) { x.push((wk.clone(), id)); } });
                    g.copied.update(|c| c.push(wk.clone()));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => ui.t.error(e.error),
            }
        });
    };
    let (day_labels, today_idx, billable, last_rows) = w.with_value(|w| (w.day_labels.clone(), w.today_idx, w.billable_sec, w.last_week_rows));
    let day_labels = StoredValue::new(day_labels);
    view! {
        <div class="card overflow-x-auto" aria-busy=move || ui.pending.get().to_string()>
            <table class="w-full text-sm min-w-[760px]">
                <thead class="bg-surface-2/60">
                    <tr>
                        <th class="text-left text-xs font-semibold text-faint px-4 py-2.5">"Task"</th>
                        {day_labels.get_value().into_iter().enumerate().map(|(i, l)| view! {
                            <th class=if i as i64 == today_idx { "text-xs font-semibold px-1 py-2.5 text-center w-[88px] text-brand-text" } else { "text-xs font-semibold px-1 py-2.5 text-center w-[88px] text-faint" }>{l}</th>
                        }).collect_view()}
                        <th class="text-xs font-semibold text-faint px-4 py-2.5 text-right w-24">"Total"</th>
                    </tr>
                </thead>
                <tbody>
                    {move || {
                        let rows = rows.get();
                        let empty = rows.is_empty();
                        let wk = wk_s.get_value();
                        view! {
                            {rows.into_iter().enumerate().map(|(ri, r)| {
                                let total: i64 = r.per_day.iter().sum();
                                let label = r.label.clone();
                                view! {
                                    <tr class="border-t border-line">
                                        <td class="px-4 py-[7px]">
                                            <p class="font-semibold leading-[1.5] truncate max-w-[454px]">{r.label.clone()}</p>
                                            <p class="text-xs leading-[1.5] text-muted flex items-center gap-1.5 mt-0.5"><span class="size-2 rounded-full" style=format!("background:{}", r.color)></span>{r.board.clone()}</p>
                                        </td>
                                        {r.per_day.iter().copied().enumerate().map(|(i, s)| {
                                            if editable && !r.read_only {
                                                let key = format!("{wk}-{ri}-{i}");
                                                let tid = r.task_id.clone();
                                                let aria = format!("{label}, {}, hours", day_labels.with_value(|d| d[i].clone()));
                                                view! {
                                                    <td class="px-1 py-1 text-center">
                                                        <input value=cell_fmt(s) prop:value=cell_fmt(s) data-k=key data-w=wk.clone() data-r=ri.to_string() data-c=i.to_string() inputmode="decimal" aria-label=aria placeholder="–"
                                                            class="w-full text-center tabular-nums rounded-lg px-2 h-11 bg-transparent border border-transparent hover:border-line focus:border-focus focus:bg-brand-subtle focus:text-right outline-none placeholder:text-faint"
                                                            on:focus=move |e| { let el: web_sys::HtmlInputElement = event_target(&e); el.select(); }
                                                            on:blur=move |e| {
                                                                let el: web_sys::HtmlInputElement = event_target(&e);
                                                                if !commit(tid.clone(), i, el.value(), s) { el.set_value(&cell_fmt(s)); }
                                                            }
                                                            on:keydown=move |e: leptos::ev::KeyboardEvent| {
                                                                let el: web_sys::HtmlInputElement = event_target(&e);
                                                                match e.key().as_str() {
                                                                    "Enter" => {
                                                                        e.prevent_default();
                                                                        move_to(&el, 1);
                                                                        if document().active_element().map(|a| { let me: &web_sys::Element = el.as_ref(); a == *me }).unwrap_or(false) { let _ = el.blur(); }
                                                                    }
                                                                    "Escape" => { el.set_value(&cell_fmt(s)); let _ = el.blur(); }
                                                                    "ArrowDown" => { e.prevent_default(); move_to(&el, 1); }
                                                                    "ArrowUp" => { e.prevent_default(); move_to(&el, -1); }
                                                                    _ => {}
                                                                }
                                                            } />
                                                    </td>
                                                }.into_any()
                                            } else {
                                                view! { <td class="px-1 py-1 text-center"><span class=if s != 0 { "px-2 tabular-nums text-fg" } else { "px-2 tabular-nums text-faint" }>{if s != 0 { hm(s) } else { "–".into() }}</span></td> }.into_any()
                                            }
                                        }).collect_view()}
                                        <td class="px-4 text-right font-semibold tabular-nums">{hm(total)}</td>
                                    </tr>
                                }
                            }).collect_view()}
                            {empty.then(|| view! {
                                <tr><td colspan="9" class="border-t border-line pb-6">
                                    <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                                        <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=icon(lucide::TIMER, "size-6 text-brand-text") /></span>
                                        <h3 class="text-base leading-[1.4] font-semibold text-fg">"No time logged this period"</h3>
                                        <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Start a timer from any task, or add time by hand."</p>
                                        <div class="flex flex-wrap justify-center gap-2">
                                            <A href="/" attr:class="inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600">"Go to my tasks"</A>
                                            {editable.then(|| view! { <a href="#me-task" rel="external" class="inline-flex items-center justify-center h-control px-4 rounded-full text-brand-text text-xs leading-[1.3] font-medium hover:bg-surface-2">"Add time manually"</a> })}
                                        </div>
                                    </div>
                                </td></tr>
                            })}
                        }
                    }}
                </tbody>
                <tfoot class="border-t border-line bg-surface-2/60 font-semibold">
                    {move || {
                        let rows = rows.get();
                        let totals: Vec<i64> = (0..7).map(|i| rows.iter().map(|r| r.per_day[i]).sum()).collect();
                        let total: i64 = totals.iter().sum();
                        view! {
                            <tr>
                                <td class="px-4 py-[13.5px]">"Total "<span class="text-xs font-normal text-muted ml-1">{format!("({} billable · {} non-billable)", hm(billable), hm((total - billable).max(0)))}</span></td>
                                {totals.into_iter().map(|s| view! { <td class=if s != 0 { "px-1 text-center tabular-nums" } else { "px-1 text-center tabular-nums text-faint font-normal" }>{if s != 0 { hm(s) } else { "–".into() }}</td> }).collect_view()}
                                <td class="px-4 text-right tabular-nums text-brand-text">{hm(total)}</td>
                            </tr>
                        }
                    }}
                </tfoot>
            </table>
            {editable.then(|| view! {
                <div class="flex flex-wrap items-center gap-6 px-4 py-[7px] border-t border-line">
                    {move || if picking.get() {
                        let opts: Vec<TsTask> = {
                            let have: Vec<String> = rows.with(|r| r.iter().map(|r| r.task_id.clone()).collect());
                            tasks.with_value(|t| t.iter().filter(|t| !have.contains(&t.id)).cloned().collect())
                        };
                        let sel = NodeRef::<leptos::html::Select>::new();
                        Effect::new(move |_| if let Some(el) = sel.get() { let _ = el.focus(); });
                        view! {
                            <div class="flex items-center gap-2">
                                <select node_ref=sel class="input text-xs w-72" aria-label="Choose a task to add"
                                    on:change=move |e| { let v = event_target_value(&e); if !v.is_empty() { let wk = wk_s.get_value(); g.extra.update(|x| x.push((wk, v))); picking.set(false); } }
                                    on:keydown=move |e: leptos::ev::KeyboardEvent| if e.key() == "Escape" { picking.set(false) }>
                                    <option value="" disabled=true selected=true>"Choose a task…"</option>
                                    {opts.into_iter().map(|t| view! { <option value=t.id.clone()>{format!("{} · {}", t.title, t.board)}</option> }).collect_view()}
                                </select>
                                <button class="btn-ghost btn-sm" aria-label="Cancel" on:click=move |_| picking.set(false)><Svg html=icon(lucide::X, "size-4") /></button>
                            </div>
                        }.into_any()
                    } else {
                        view! { <button class="h-control px-4 rounded-full border border-hover bg-surface-2 text-xs font-medium hover:bg-hover" on:click=move |_| picking.set(true)>"+ Add row"</button> }.into_any()
                    }}
                    {move || (last_rows > 0 && !g.copied.with(|c| c.contains(&wk_s.get_value()))).then(|| view! {
                        <button class="text-xs font-medium text-brand-text hover:underline" disabled=move || ui.pending.get() on:click=copy_rows>
                            {format!("Copy {last_rows} row{} from last week", if last_rows > 1 { "s" } else { "" })}
                        </button>
                    })}
                    <p class="ml-auto text-xs text-faint">"Type 1:30, 1.5 or 90m · ↵ next row · Esc undo"</p>
                </div>
            })}
        </div>
    }
}

#[component]
fn SubmitModal(s: TsSubmit, period: String, ui: Ui, close: Callback<()>) -> impl IntoView {
    let total = s.week1_sec + s.week2_sec;
    let n = s.gaps.len();
    let btn = NodeRef::<leptos::html::Button>::new();
    Effect::new(move |_| if let Some(b) = btn.get() { let _ = b.focus(); });
    let desc = if s.self_approve { "Your hours lock for editing once you submit." } else { "Your hours lock for editing once you submit. If something needs a change, your approver sends it back with a note." };
    let ok = if s.self_approve { "Pay period recorded" } else { "Timesheet submitted for approval" };
    view! {
        <Modal title=format!("Submit {}?", s.label) description=desc size="520" close=close>
            <div class="flex flex-col gap-4 text-sm leading-[1.5]">
                <dl class="rounded-xl bg-surface px-4 py-3.5 flex flex-col gap-2 tabular-nums">
                    <div class="flex gap-1.5"><dt>"Total"</dt><dd>{format!("{} of {}", hm(total), hm(s.capacity_sec))}</dd></div>
                    <div class="flex gap-1.5"><dt>"Billable"</dt><dd>{format!("{} · non-billable {}", hm(s.billable_sec), hm((total - s.billable_sec).max(0)))}</dd></div>
                    <div class="flex flex-wrap gap-x-4"><span>{format!("Week 1 · {}", hm(s.week1_sec))}</span><span>{format!("Week 2 · {}", hm(s.week2_sec))}</span></div>
                </dl>
                {(n > 0).then(|| view! { <p class="text-xs text-warning">{format!("{n} gap{} · {}{}", if n == 1 { "" } else { "s" }, s.gaps.iter().take(2).cloned().collect::<Vec<_>>().join(", "), if n > 2 { format!(" +{} more", n - 2) } else { String::new() })}</p> })}
                {(!s.under.is_empty()).then(|| view! { <p class="text-xs text-warning">{format!("Under the daily target: {}{}", s.under.iter().take(4).cloned().collect::<Vec<_>>().join(", "), if s.under.len() > 4 { format!(" +{} more", s.under.len() - 4) } else { String::new() })}</p> })}
                {s.future.clone().map(|f| view! { <p class="text-xs text-warning">{format!("{f} {} no time yet. Submitting early locks those days.", if f.contains('–') { "have" } else { "has" })}</p> })}
                {s.self_approve.then(|| view! { <p class="text-xs text-muted">{format!("Owner timesheets are recorded without approval and lock for payroll straight away. The period closes on {}.", s.closes)}</p> })}
                <div class="flex justify-end gap-2 pt-1">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Keep editing"</button>
                    <button type="button" node_ref=btn class="btn-primary btn-sm" disabled=move || ui.pending.get()
                        on:click=move |_| ui.act("/api/time/submit".into(), json!({ "period": period }), Some(ok.into()), move || close.run(()))>
                        {format!("Submit {}", hm(total))}
                    </button>
                </div>
            </div>
        </Modal>
    }
}

#[component]
fn ManualEntry(tasks: Vec<TsTask>, default_date: String, locked: Option<&'static str>, require_note: bool, ui: Ui) -> impl IntoView {
    let task = RwSignal::new(String::new());
    let date = RwSignal::new(default_date);
    let dur = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let sec = move || parse_duration(&dur.get());
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let Some(s) = sec().filter(|s| *s > 0) else { return };
        let body = json!({ "taskId": task.get_untracked(), "date": date.get_untracked(), "hours": s as f64 / 3600.0, "note": note.get_untracked() });
        ui.pending.set(true);
        spawn_local(async move {
            let r = api::post::<Value, _>("/api/time/manual", &body).await;
            ui.pending.try_set(false);
            match r {
                Ok(_) => { err.try_set(None); dur.try_set(String::new()); note.try_set(String::new()); task.try_set(String::new()); ui.reload.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => { err.try_set(Some(e.error)); }
            }
        });
    };
    view! {
        <form on:submit=submit>
            <fieldset disabled=locked.is_some() class="space-y-3 disabled:opacity-60">
                <div><label class="label" for="me-task">"Task"</label>
                    <select id="me-task" class="input" required=true prop:value=move || task.get() on:change=move |e| task.set(event_target_value(&e))>
                        <option value="" disabled=true selected=true>"Choose a task…"</option>
                        {tasks.into_iter().map(|t| view! { <option value=t.id.clone()>{format!("{} · {}", t.title, t.board)}</option> }).collect_view()}
                    </select>
                </div>
                <div class="grid grid-cols-2 gap-3">
                    <div><label class="label" for="me-date">"Date"</label><input id="me-date" type="date" class="input" required=true prop:value=move || date.get() on:input=move |e| date.set(event_target_value(&e)) /></div>
                    <div>
                        <label class="label" for="me-dur">"Duration"</label>
                        <input id="me-dur" class="input" required=true placeholder="1:30" aria-describedby="me-dur-hint" prop:value=move || dur.get() on:input=move |e| dur.set(event_target_value(&e))
                            aria-invalid=move || (!dur.get().is_empty() && sec().is_none()).to_string() />
                    </div>
                </div>
                {move || (!dur.get().is_empty() && sec().is_none()).then(|| view! { <p id="me-dur-hint" class="text-xs text-delayed">"Type 1:30, 1.5 or 90m."</p> })}
                <div>
                    <label class="label" for="me-note">{if require_note { view! { "Description "<span class="text-delayed" aria-hidden="true">"*"</span> }.into_any() } else { "Note (optional)".into_any() }}</label>
                    <input id="me-note" class="input" required=require_note maxlength="500" placeholder="What did you work on?" prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e)) />
                </div>
                {move || err.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> })}
                <button class="btn-primary w-full" disabled=move || ui.pending.get() || !sec().is_some_and(|s| s > 0) || locked.is_some()>{locked.unwrap_or("Add entry")}</button>
            </fieldset>
        </form>
    }
}

// ───────────── Approvals (src/components/timesheet/ApprovalsTab.tsx, TimesheetClient.tsx) ─────────────

/// The Approvals subtitle comes from the server ("As owner you approve …"); the page header reads it from here.
#[derive(Clone, Copy)]
struct SubtitleOverride(RwSignal<Option<String>>);
#[derive(Clone, Copy)]
struct TabsReload(Callback<()>);

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApRow {
    user_id: String,
    name: String,
    #[serde(default)]
    photo: Option<String>,
    title: String,
    week1_sec: i64,
    week2_sec: i64,
    total_sec: i64,
    billable_sec: i64,
    submitted: Option<String>,
    status: String,
    can_review: bool,
}
#[derive(Clone, Deserialize)]
struct ApDay {
    label: String,
    sec: i64,
    weekend: bool,
    over: bool,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApReview {
    user_id: String,
    name: String,
    first_name: String,
    title: String,
    total_sec: i64,
    billable_sec: i64,
    overtime_sec: i64,
    over_days: Vec<String>,
    days: Vec<ApDay>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApPrev {
    start: String,
    label: String,
    people: i64,
    people_total: i64,
    total_sec: i64,
    approved_by: Option<String>,
    status: String,
}
#[derive(Clone, Deserialize)]
struct ApPeriod {
    start: String,
    label: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Approvals {
    subtitle: String,
    period: ApPeriod,
    prev: String,
    next: String,
    pill: String,
    week1: String,
    week2: String,
    pending_count: i64,
    pending_sec: i64,
    leave_waiting: i64,
    rows: Vec<ApRow>,
    review: Option<ApReview>,
    previous: Vec<ApPrev>,
}

fn ap_status(s: &str) -> (&'static str, &'static str) {
    match s {
        "SUBMITTED" => ("tag-warning", "Pending"),
        "APPROVED" => ("tag-done", "Approved"),
        "REJECTED" => ("tag-delayed", "Sent back"),
        _ => ("tag-new", "Not submitted"),
    }
}
fn ap_href(period: &str) -> String { format!("/timesheet?tab=approvals&period={period}") }
const TH: &str = "th-cell text-left h-[41px] py-0 px-2";

#[component]
pub fn ApprovalsTab() -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<Approvals>);
    let error = RwSignal::new(None::<String>);
    let sub = use_context::<SubtitleOverride>();
    let url = Memo::new(move |_| {
        let (p, r) = q.with(|q| (q.get("period"), q.get("review")));
        let mut parts = vec![];
        if let Some(p) = p { parts.push(format!("period={p}")); }
        if let Some(r) = r { parts.push(format!("review={r}")); }
        format!("/api/times/approvals?{}", parts.join("&"))
    });
    let load = move || {
        let u = url.get_untracked();
        api::load::<Approvals>(&u, move |r| match r {
                Ok(a) => {
                    if let Some(s) = sub { s.0.try_set(Some(a.subtitle.clone())); }
                    error.try_set(None);
                    data.try_set(Some(a));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    Effect::new(move |_| {
        url.with(|_| ());
        load();
    });
    let tabs_reload = use_context::<TabsReload>();
    let ui = Ui::new(Callback::new(move |_| {
        load();
        if let Some(t) = tabs_reload { t.0.run(()); }
    }));
    let confirm_all = RwSignal::new(false);
    let send_back = RwSignal::new(None::<(String, String)>);
    view! {
        {move || match (data.get(), error.get()) {
            (Some(d), _) => approvals_body(d, ui, confirm_all, send_back).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
        }}
        {move || confirm_all.get().then(|| {
            let (n, period) = data.with_untracked(|d| d.as_ref().map(|d| (d.pending_count, d.period.start.clone())).unwrap_or_default());
            view! {
                <Confirm title=format!("Approve {n} timesheet{}?", if n == 1 { "" } else { "s" }) body="Approved time is locked and counts towards this pay run." confirm_label="Approve all"
                    on_confirm=Callback::new(move |_| {
                        confirm_all.set(false);
                        ui.act("/api/time/review".into(), json!({ "period": period.clone(), "action": "approve" }), Some("Timesheets approved".into()), || {});
                    })
                    on_cancel=Callback::new(move |_| confirm_all.set(false)) />
            }
        })}
        {move || send_back.get().map(|(user_id, name)| {
            let period = data.with_untracked(|d| d.as_ref().map(|d| d.period.start.clone()).unwrap_or_default());
            view! { <SendBackModal user_id=user_id name=name period=period ui=ui close=Callback::new(move |_| send_back.set(None)) /> }
        })}
    }
}

fn approvals_body(d: Approvals, ui: Ui, confirm_all: RwSignal<bool>, send_back: RwSignal<Option<(String, String)>>) -> impl IntoView {
    let period = d.period.start.clone();
    let review_id = d.review.as_ref().map(|r| r.user_id.clone());
    let n_leave = d.leave_waiting;
    view! {
        <div class="flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-3">
                <div class="flex items-center gap-3">
                    <A href=ap_href(&d.prev) attr:aria-label="Previous" attr:class="size-control grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_LEFT, "size-4") /></A>
                    <span class="text-base leading-[1.4] font-semibold whitespace-nowrap">{d.period.label.clone()}</span>
                    <A href=ap_href(&d.next) attr:aria-label="Next" attr:class="size-control grid place-items-center rounded-full bg-surface-2 hover:bg-hover"><Svg html=icon(lucide::CHEVRON_RIGHT, "size-4") /></A>
                </div>
                <span class="inline-flex items-center h-7 px-3 rounded-full bg-surface-2 text-xs leading-[1.3] text-muted">{d.pill.clone()}</span>
                {(d.pending_count > 0).then(|| view! {
                    <div class="ml-auto"><button class="btn-primary btn-sm" disabled=move || ui.pending.get() on:click=move |_| confirm_all.set(true)>{format!("Approve all · {}", hm(d.pending_sec))}</button></div>
                })}
            </div>

            {(n_leave > 0).then(|| view! {
                <div class="card px-6 py-4 flex flex-wrap items-center gap-3">
                    <span class="flex-1 min-w-0 text-sm leading-[1.5]">
                        <span class="font-semibold">{format!("{n_leave} time off {} waiting for you", if n_leave == 1 { "request" } else { "requests" })}</span>
                        " "<span class="text-muted">"· approve them in the calendar on Time off"</span>
                    </span>
                    <A href="/timesheet?tab=timeoff" attr:class="btn-primary btn-sm">"Review time off"</A>
                </div>
            })}

            <div class="card overflow-x-auto">
                <table class="w-full text-sm min-w-[1100px] table-fixed">
                    <colgroup><col class="w-[232px]" /><col class="w-[135px]" /><col class="w-[135px]" /><col class="w-[96px]" /><col class="w-[96px]" /><col class="w-[126px]" /><col class="w-[96px]" /><col /></colgroup>
                    <thead class="bg-surface-2/60"><tr>
                        <th class="th-cell text-left h-[41px] py-0 pl-6 pr-2">"Member"</th>
                        <th class=TH>{d.week1.clone()}</th><th class=TH>{d.week2.clone()}</th>
                        <th class=TH>"Total"</th><th class=TH>"Billable"</th><th class=TH>"Submitted"</th><th class=TH>"Status"</th><th class=TH></th>
                    </tr></thead>
                    <tbody>
                        {d.rows.iter().map(|r| {
                            let (cls, label) = ap_status(&r.status);
                            let (uid, name) = (r.user_id.clone(), r.name.clone());
                            let current = review_id.as_deref() == Some(r.user_id.as_str());
                            let period = period.clone();
                            view! {
                                <tr class="border-t border-line">
                                    <td class="pt-4 pb-4 pl-6 pr-2">
                                        <span class="flex items-center gap-2">
                                            <crate::Avatar name=r.name.clone() size=32 photo=r.photo.clone() />
                                            <span class="min-w-0"><span class="block font-semibold leading-[1.5] truncate">{r.name.clone()}</span><span class="block text-xs leading-[1.5] text-muted truncate mt-0.5">{r.title.clone()}</span></span>
                                        </span>
                                    </td>
                                    <td class="px-2 tabular-nums">{hm(r.week1_sec)}</td>
                                    <td class="px-2 tabular-nums">{hm(r.week2_sec)}</td>
                                    <td class="px-2 font-semibold tabular-nums">{hm(r.total_sec)}</td>
                                    <td class="px-2 tabular-nums">{hm(r.billable_sec)}</td>
                                    <td class="px-2 text-xs text-muted">{match r.submitted.clone() { Some(s) => view! { <span>{s}</span> }.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                                    <td class="px-2"><span class=cls>{label}</span></td>
                                    <td class="pl-2 pr-6">{r.can_review.then(|| {
                                        let (uid2, name2) = (uid.clone(), name.clone());
                                        let period2 = period.clone();
                                        view! {
                                            <div class="flex items-center justify-end gap-2">
                                                <a href=format!("/timesheet?tab=approvals&period={period}&review={uid}") aria-current=current.then_some("true")
                                                    class="h-control px-4 flex items-center rounded-full text-xs leading-[1.3] font-medium text-brand-text hover:bg-surface-2">"Review"</a>
                                                <button class=PILL disabled=move || ui.pending.get() on:click=move |_| send_back.set(Some((uid2.clone(), name2.clone())))>"Send back"</button>
                                                <button class="btn-primary btn-sm" disabled=move || ui.pending.get()
                                                    on:click=move |_| ui.act("/api/time/review".into(), json!({ "period": period2.clone(), "userId": uid.clone(), "action": "approve" }), Some(format!("{name}'s timesheet approved")), || {})>"Approve"</button>
                                            </div>
                                        }
                                    })}</td>
                                </tr>
                            }
                        }).collect_view()}
                        {d.rows.is_empty().then(|| view! { <tr class="border-t border-line"><td colspan="8" class="px-5 py-8 text-center text-sm text-muted">"Nobody in your team logged time in this pay period."</td></tr> })}
                    </tbody>
                </table>
            </div>

            {d.review.clone().map(|r| review_panel(r, period.clone(), ui))}

            <h2 class="text-base leading-[1.4] font-semibold">"Previous periods"</h2>
            <div class="card overflow-x-auto">
                <table class="w-full text-sm min-w-[900px] table-fixed">
                    <colgroup><col /><col class="w-[216px]" /><col class="w-[136px]" /><col class="w-[216px]" /><col class="w-[152px]" /></colgroup>
                    <thead class="bg-surface-2/60"><tr>
                        <th class="th-cell text-left h-[41px] py-0 pl-6 pr-2">"Pay period"</th><th class=TH>"People"</th><th class=TH>"Hours"</th><th class=TH>"Approved by"</th>
                        <th class="th-cell text-left h-[41px] py-0 pl-2 pr-6">"Status"</th>
                    </tr></thead>
                    <tbody>
                        {d.previous.iter().map(|r| {
                            let (cls, label) = match r.status.as_str() {
                                "closed" => ("tag-done", "Closed"),
                                "approved" => ("tag-done", "Approved"),
                                "partial" => ("tag-warning", "Partly approved"),
                                _ if r.people_total > 0 => ("tag-new", "Open"),
                                _ => ("tag-new", "No time"),
                            };
                            let period_label = r.label.clone();
                            view! {
                                <tr class="border-t border-line">
                                    <td class="py-4 pl-6 pr-2 leading-[1.5]"><A href=ap_href(&r.start) attr:class="hover:text-brand-text">{period_label}</A></td>
                                    <td class="px-2 text-xs text-muted">{format!("{} of {}", r.people, r.people_total)}</td>
                                    <td class="px-2 tabular-nums">{hm(r.total_sec)}</td>
                                    <td class="px-2 text-xs text-muted truncate">{match r.approved_by.clone() { Some(b) => view! { <span>{b}</span> }.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                                    <td class="pl-2 pr-6"><span class=cls>{label}</span></td>
                                </tr>
                            }
                        }).collect_view()}
                    </tbody>
                </table>
            </div>
        </div>
    }
}

fn review_panel(r: ApReview, period: String, ui: Ui) -> impl IntoView {
    let note = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let done_href = ap_href(&period);
    let navigate = leptos_router::hooks::use_navigate();
    let (uid, uid2, name, first) = (r.user_id.clone(), r.user_id.clone(), r.name.clone(), r.first_name.clone());
    let (p1, p2) = (period.clone(), period);
    let nav1 = navigate.clone();
    let (h1, h2) = (done_href.clone(), done_href);
    let over = r.overtime_sec > 0;
    view! {
        <section id="review" aria-label=format!("Reviewing {}", r.name) class="card p-6 flex flex-col gap-4">
            <div class="flex items-start gap-2.5">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold">{r.title.clone()}</h2>
                    <p class="text-xs leading-[1.5] text-muted">
                        {format!("{} · {} billable · {} non-billable", hm(r.total_sec), hm(r.billable_sec), hm(r.total_sec - r.billable_sec))}
                        {over.then(|| format!(" · {} overtime on {}", hm(r.overtime_sec), r.over_days.join(", ")))}
                    </p>
                </div>
                {over.then(|| view! { <span class="tag-warning leading-[1.3] font-medium mt-[11px]">"Needs a look: overtime"</span> })}
            </div>
            <ol class="grid grid-cols-7 lg:grid-cols-14 gap-1.5" aria-label="Hours per day">
                {r.days.iter().map(|d| {
                    let cls = if d.over { "h-[54px] rounded-lg flex flex-col items-center justify-center gap-1 text-xs bg-warning-bg text-warning" }
                        else if d.weekend && d.sec == 0 { "h-[54px] rounded-lg flex flex-col items-center justify-center gap-1 text-xs bg-ink" }
                        else { "h-[54px] rounded-lg flex flex-col items-center justify-center gap-1 text-xs bg-surface-2" };
                    view! {
                        <li class=cls>
                            <span class=if d.over { "leading-[1.5] text-warning" } else { "leading-[1.5] text-muted" }>{d.label.clone()}</span>
                            <span class="leading-[1.3] font-semibold tabular-nums">{if d.sec != 0 { view! { <span>{hm(d.sec)}</span> }.into_any() } else { view! { <span class="text-faint">"—"</span> }.into_any() }}</span>
                        </li>
                    }
                }).collect_view()}
            </ol>
            <div>
                <label class="label" for="review-reason">"Reason if you send it back "<span class="text-delayed" aria-hidden="true">"*"</span></label>
                <input id="review-reason" class="input" placeholder="e.g. Thursday overtime needs a task note" maxlength="500"
                    aria-invalid=move || err.get().is_some().to_string() aria-describedby=move || err.get().map(|_| "review-reason-err")
                    prop:value=move || note.get() on:input=move |e| { note.set(event_target_value(&e)); err.set(None); } />
                {move || err.get().map(|e| view! { <p id="review-reason-err" role="alert" class="text-xs text-delayed mt-1.5">{e}</p> })}
            </div>
            <div class="flex justify-end gap-2">
                <button class="btn-secondary" disabled=move || ui.pending.get() on:click=move |_| {
                    let n = note.get_untracked().trim().to_string();
                    if n.is_empty() { err.set(Some(format!("Tell {first} what to fix before sending it back."))); return; }
                    let (nav, h) = (nav1.clone(), h1.clone());
                    ui.act("/api/time/review".into(), json!({ "period": p1.clone(), "userId": uid.clone(), "action": "reject", "note": n }), Some("Timesheet sent back".into()), move || nav(&h, Default::default()));
                }>"Send back"</button>
                <button class="btn-primary" disabled=move || ui.pending.get() on:click=move |_| {
                    let (nav, h) = (navigate.clone(), h2.clone());
                    ui.act("/api/time/review".into(), json!({ "period": p2.clone(), "userId": uid2.clone(), "action": "approve" }), Some(format!("{name}'s timesheet approved")), move || nav(&h, Default::default()));
                }>{format!("Approve {}", hm(r.total_sec))}</button>
            </div>
        </section>
    }
}

/// "Send back <name>'s timesheet?" with the note they see (useFeedback().prompt in the Next app).
#[component]
fn SendBackModal(user_id: String, name: String, period: String, ui: Ui, close: Callback<()>) -> impl IntoView {
    let note = RwSignal::new(String::new());
    let area = NodeRef::<leptos::html::Textarea>::new();
    Effect::new(move |_| if let Some(a) = area.get() { let _ = a.focus(); });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let n = note.get_untracked().trim().to_string();
        ui.act("/api/time/review".into(), json!({ "period": period.clone(), "userId": user_id.clone(), "action": "reject", "note": n }), Some("Timesheet sent back".into()), move || close.run(()));
    };
    view! {
        <Modal title=format!("Send back {name}'s timesheet?") description="They see this note, fix their time and resubmit." size="520" close=close>
            <form class="flex flex-col gap-4" on:submit=submit>
                <textarea node_ref=area class="textarea min-h-[96px]" maxlength="500" placeholder="What needs to change?" aria-label="Note"
                    prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e))></textarea>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-danger btn-sm" disabled=move || ui.pending.get()>"Send back"</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── Team (src/components/timesheet/TeamTab.tsx, TeamClient.tsx) ─────────────

#[derive(Clone, Deserialize)]
struct TmCard {
    title: String,
    value: String,
    pct: f64,
    color: String,
    caption: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TmTask {
    id: String,
    title: Option<String>,
    board_id: Option<String>,
    board_name: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TmPerson {
    user_id: String,
    name: String,
    #[serde(default)]
    photo: Option<String>,
    sub: String,
    status: String,
    status_label: String,
    status_sub: String,
    on_leave: bool,
    since: Option<String>,
    task: Option<TmTask>,
    today_sec: i64,
    period_sec: i64,
    period_line: String,
    leave_line: Option<String>,
    leave_title: Option<String>,
    manager: Option<String>,
}
#[derive(Clone, Deserialize)]
struct Team {
    scope: String,
    cards: Vec<TmCard>,
    note: Option<String>,
    people: Vec<TmPerson>,
}

/// Figma "Ring": progress ring used by stat cards (kit.tsx Ring).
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
pub fn TeamTab() -> impl IntoView {
    let data = RwSignal::new(None::<Team>);
    let error = RwSignal::new(None::<String>);
    let load = move || api::load::<Team>("/api/times/team", move |r| match r {
            Ok(t) => { error.try_set(None); data.try_set(Some(t)); }
            Err(e) if e.signed_out() => {}
            Err(e) => { error.try_set(Some(e.error)); }
        });
    load();
    // "Updates live · timers sync every 30 seconds"; the session clocks tick every second.
    let now = RwSignal::new(js_sys::Date::now());
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(js_sys::Date::now()); }, std::time::Duration::from_secs(1)) {
        on_cleanup(move || h.clear());
    }
    if let Ok(h) = set_interval_with_handle(load, std::time::Duration::from_secs(30)) {
        on_cleanup(move || h.clear());
    }
    let filter = RwSignal::new("all".to_string());
    let sort = RwSignal::new("status".to_string());
    let menu = RwSignal::new(None::<(String, String, f64, f64)>);
    view! {
        {move || match (data.get(), error.get()) {
            (Some(t), _) => team_body(t, filter, sort, menu, now).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
        }}
        {move || menu.get().map(|(id, name, top, right)| {
            let close = move || menu.set(None);
            let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { close() });
            on_cleanup(move || esc.remove());
            view! {
                <div class="fixed inset-0 z-[80]" on:mousedown=move |_| close()></div>
                <div role="menu" aria-label=name.clone() class="fixed z-[81] w-48 rounded-xl bg-surface border border-line shadow-2xl p-1.5 text-left"
                    style=format!("top:{top}px;right:{right}px")>
                    <a role="menuitem" href=format!("/timesheet?tab=sheet&user={id}") class="block rounded-lg px-3 h-11 leading-[44px] text-sm hover:bg-hover" on:click=move |_| close()>"View timesheet"</a>
                    <a role="menuitem" href=format!("/team?u={id}") class="block rounded-lg px-3 h-11 leading-[44px] text-sm hover:bg-hover" on:click=move |_| close()>"Open in Team"</a>
                </div>
            }
        })}
    }
}

fn team_body(t: Team, filter: RwSignal<String>, sort: RwSignal<String>, menu: RwSignal<Option<(String, String, f64, f64)>>, now: RwSignal<f64>) -> impl IntoView {
    let admin = t.scope == "admin";
    let n = t.people.len();
    let people = StoredValue::new(t.people);
    const FILTERS: [(&str, &str); 4] = [("all", "All"), ("working", "Working"), ("break", "On break"), ("offline", "Offline")];
    const SORTS: [(&str, &str); 4] = [("status", "Status"), ("name", "Name"), ("today", "Today"), ("period", "This period")];
    let rows = move || {
        let (f, s) = (filter.get(), sort.get());
        let rank = |x: &str| match x { "working" => 0, "break" => 1, _ => 2 };
        let mut v: Vec<TmPerson> = people.with_value(|p| p.iter().filter(|p| f == "all" || p.status == f).cloned().collect());
        v.sort_by(|a, b| match s.as_str() {
            "name" => a.name.cmp(&b.name),
            "today" => b.today_sec.cmp(&a.today_sec).then_with(|| a.name.cmp(&b.name)),
            "period" => b.period_sec.cmp(&a.period_sec).then_with(|| a.name.cmp(&b.name)),
            _ => rank(&a.status).cmp(&rank(&b.status)).then_with(|| a.name.cmp(&b.name)),
        });
        v
    };
    let th = "th-cell text-left h-[41px] py-0 px-2";
    view! {
        <div class="flex flex-col gap-4">
            <div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
                {t.cards.iter().map(|c| view! {
                    <article class="flex rounded-xl border border-hover bg-surface-2 overflow-hidden min-h-[100px]">
                        <div class="flex-1 min-w-0 p-4 flex flex-col gap-3">
                            <h3 class="leading-[1.4] font-semibold text-base">{c.title.clone()}</h3>
                            <div class="flex items-center gap-3">
                                {ring(c.pct, &c.color)}
                                <p class="text-xs leading-[1.5] text-muted min-w-0">{c.caption.clone()}</p>
                            </div>
                        </div>
                        <div class="w-[117px] shrink-0 bg-surface border-l border-line grid place-items-center px-2">
                            <span class="text-[48px] leading-[1.1] font-semibold tracking-[-0.72px] tabular-nums whitespace-nowrap">{c.value.clone()}</span>
                        </div>
                    </article>
                }).collect_view()}
            </div>
            {t.note.clone().map(|n| view! {
                <p class="flex items-center gap-2 rounded-lg bg-brand-subtle px-4 py-3 text-xs leading-[1.5] text-muted"><Svg html=icon(lucide::USERS, "size-4 shrink-0 text-brand-text") />{n}</p>
            })}
            <div class="flex flex-wrap items-center gap-3">
                <h2 class="text-base leading-[1.4] font-semibold">{if admin { "Everyone" } else { "My team" }}</h2>
                <span class="rounded-full bg-progress-bg text-brand-soft px-2 py-0.5 text-xs leading-[1.3] font-medium">
                    {format!("{} · {n} {}", if admin { "Owner view" } else { "Manager view" }, if n == 1 { "person" } else { "people" })}
                </span>
                <div class="ml-auto seg" role="radiogroup" aria-label="Filter by status">
                    {FILTERS.iter().map(|(k, l)| {
                        let k = k.to_string();
                        let (k1, k2, k3) = (k.clone(), k.clone(), k);
                        view! {
                            <button role="radio" aria-checked=move || (filter.get() == k1).to_string() on:click=move |_| filter.set(k2.clone())
                                class=move || if filter.get() == k3 { "seg-item seg-on" } else { "seg-item" }>{*l}</button>
                        }
                    }).collect_view()}
                </div>
                {admin.then(|| view! {
                    <label class="relative h-control flex items-center gap-2 pl-3 pr-3 rounded-full border border-hover bg-surface-2 text-xs leading-[1.3] font-medium focus-within:outline-2 focus-within:outline-focus focus-within:outline-offset-2">
                        <Svg html=icon(lucide::ARROW_UP_DOWN, "size-4 text-subtle") />
                        <span class="text-muted">"Sort:"</span>
                        <select aria-label="Sort people" class="appearance-none bg-transparent text-fg pr-6 outline-none cursor-pointer" on:change=move |e| sort.set(event_target_value(&e))>
                            {SORTS.iter().map(|(k, l)| view! { <option value=*k selected=move || sort.get() == *k>{*l}</option> }).collect_view()}
                        </select>
                        <span class="absolute right-3 pointer-events-none"><Svg html=icon(lucide::CHEVRON_DOWN, "size-4") /></span>
                    </label>
                })}
            </div>
            <div class="card overflow-x-auto">
                <table class="w-full text-sm min-w-[900px] table-fixed">
                    <colgroup>
                        <col class="w-[252px]" /><col class="w-[166px]" /><col /><col class="w-[126px]" /><col class="w-[96px]" /><col class="w-[126px]" />
                        {admin.then(|| view! { <col class="w-[136px]" /> })}<col class="w-[56px]" />
                    </colgroup>
                    <thead class="bg-surface-2/60"><tr>
                        <th class="th-cell text-left h-[41px] py-0 pl-6 pr-2">"Member"</th><th class=th>"Status"</th><th class=th>"Working on"</th>
                        <th class=th>"Session"</th><th class=th>"Today"</th><th class=th>"This period"</th>
                        {admin.then(|| view! { <th class=th>"Manager"</th> })}<th class="th-cell text-left h-[41px] py-0 px-0"></th>
                    </tr></thead>
                    <tbody>
                        {move || {
                            let rows = rows();
                            let empty = rows.is_empty();
                            view! {
                                {rows.into_iter().map(|p| {
                                    let dot = match p.status.as_str() { "working" => "bg-delivered", "break" => "bg-warning", _ if p.on_leave => "bg-brand", _ => "bg-faint" };
                                    let since = p.since.clone();
                                    let (id, name) = (p.user_id.clone(), p.name.clone());
                                    let label = format!("More actions for {}", p.name);
                                    view! {
                                        <tr class="border-t border-line">
                                            <td class="pt-[18px] pb-[17px] pl-6 pr-2">
                                                <span class="flex items-center gap-3">
                                                    <crate::Avatar name=p.name.clone() size=32 photo=p.photo.clone() />
                                                    <span class="min-w-0">
                                                        <span class="block font-semibold leading-[1.5] truncate">{p.name.clone()}</span>
                                                        <span class="block text-xs leading-[1.5] text-muted truncate mt-0.5">{p.sub.clone()}</span>
                                                    </span>
                                                </span>
                                            </td>
                                            <td class="px-2">
                                                <span class="flex items-center gap-2">
                                                    <span class=format!("size-2 rounded-full {dot}")></span>
                                                    <span class="leading-[1.5]">
                                                        <span class="block">{p.status_label.clone()}</span>
                                                        <span class="block text-xs text-faint mt-0.5">{p.status_sub.clone()}</span>
                                                    </span>
                                                </span>
                                            </td>
                                            <td class="px-2">{match p.task.clone() {
                                                Some(tk) => view! {
                                                    <a href=format!("/boards/{}?task={}", tk.board_id.unwrap_or_default(), tk.id) class="block hover:text-brand-text">
                                                        <span class="block leading-[1.5] truncate">{tk.title.unwrap_or_default()}</span>
                                                        <span class="block text-xs leading-[1.5] text-faint truncate mt-0.5">{tk.board_name.unwrap_or_default()}</span>
                                                    </a>
                                                }.into_any(),
                                                None => view! { <span class="text-xs text-faint">"No active timer"</span> }.into_any(),
                                            }}</td>
                                            <td class="px-2">{match since {
                                                Some(s) => view! {
                                                    <span class="flex items-center gap-2 text-xs text-brand-text tabular-nums">
                                                        <Svg html=icon(lucide::TIMER, "size-4") />
                                                        {move || ui::fmt_duration(((now.get() - ui::ms(&s)) / 1000.0) as i64, true)}
                                                    </span>
                                                }.into_any(),
                                                None => view! { <span class="text-xs text-faint">{if p.status == "break" { "paused" } else { "—" }}</span> }.into_any(),
                                            }}</td>
                                            <td class="px-2 tabular-nums">{hm(p.today_sec)}</td>
                                            <td class="px-2 text-xs text-muted tabular-nums" title=p.leave_title.clone()>
                                                {p.period_line.clone()}
                                                {p.leave_line.clone().map(|l| view! { <span class="block text-faint">{l}</span> })}
                                            </td>
                                            {admin.then(|| view! { <td class="px-2 text-xs text-muted truncate">{match p.manager.clone() { Some(m) => view! { <span>{m}</span> }.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td> })}
                                            <td class="pr-6 text-right">
                                                <button aria-haspopup="menu" aria-expanded=move || menu.with(|m| m.as_ref().is_some_and(|m| m.0 == id)).to_string() aria-label=label
                                                    class="size-11 grid place-items-center rounded-full text-muted hover:bg-hover hover:text-fg"
                                                    on:click=move |e| {
                                                        use wasm_bindgen::JsCast;
                                                        let r = e.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).map(|el| el.get_bounding_client_rect());
                                                        let (top, right) = r.map(|r| (r.bottom() + 4.0, window().inner_width().ok().and_then(|w| w.as_f64()).unwrap_or(0.0) - r.right())).unwrap_or((0.0, 0.0));
                                                        menu.set(Some((p.user_id.clone(), name.clone(), top, right)));
                                                    }>
                                                    <Svg html=icon(lucide::ELLIPSIS, "size-4") />
                                                </button>
                                            </td>
                                        </tr>
                                    }
                                }).collect_view()}
                                {empty.then(|| view! { <tr class="border-t border-line"><td colspan=if admin { "8" } else { "7" } class="px-5 py-6 text-sm text-muted">"Nobody matches this filter."</td></tr> })}
                            }
                        }}
                    </tbody>
                </table>
            </div>
            <p class="text-xs leading-[1.5] text-faint">"Updates live · timers sync every 30 seconds"</p>
        </div>
    }
}

// ───────────── Planning (src/components/timesheet/PlanningTab.tsx, insights/BookTime.tsx) ─────────────

#[derive(Clone, Deserialize)]
struct PlCard { title: String, value: String, pct: f64, bar: String, caption: String }
#[derive(Clone, Deserialize)]
struct PlBucket { name: String, sub: String }
#[derive(Clone, Deserialize)]
struct PlCell { h: i64, cap: i64, leave: Option<String> }
#[derive(Clone, Deserialize)]
struct PlRow { id: String, name: String, cells: Vec<PlCell>, #[serde(default)] photo: Option<String> }
#[derive(Clone, Deserialize)]
struct PlProject { id: String, name: String, color: String, hours: i64 }
#[derive(Clone, Deserialize)]
struct PlFree { id: String, name: String, title: String, free: i64, #[serde(default)] photo: Option<String> }
#[derive(Clone, Deserialize)]
struct PlOpt { id: String, name: String }
#[derive(Clone, Deserialize)]
struct PlGroup { project: String, boards: Vec<PlOpt> }
#[derive(Clone, Deserialize)]
struct PlWeek { value: String, label: String }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlPreset { user_id: String, week: String, hours: i64, label: String }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Planning {
    months: bool,
    mine: bool,
    admin: bool,
    manager: bool,
    unit: String,
    capacity_line: String,
    buckets: Vec<PlBucket>,
    rows: Vec<PlRow>,
    cards: Vec<PlCard>,
    booked_next: i64,
    projects: Vec<PlProject>,
    free: Vec<PlFree>,
    free_sub: String,
    people: Vec<PlOpt>,
    book_boards: Vec<PlGroup>,
    book_weeks: Vec<PlWeek>,
    preset: Option<PlPreset>,
}
/// What the "Book time" dialog opens with.
#[derive(Clone)]
struct BookOpen { user_id: Option<String>, week: Option<String>, hours: i64 }

#[component]
pub fn PlanningTab() -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<Planning>);
    let error = RwSignal::new(None::<String>);
    let load = move || {
        let (team, view) = q.with_untracked(|m| (m.get("team").unwrap_or_default(), m.get("view").unwrap_or_default()));
        api::load::<Planning>(&format!("/api/times/planning?team={team}&view={view}"), move |r| match r {
                Ok(p) => { error.try_set(None); data.try_set(Some(p)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    Effect::new(move |_| { q.with(|m| (m.get("team"), m.get("view"))); load(); });
    let booking = RwSignal::new(None::<BookOpen>);
    view! {
        {move || match (data.get(), error.get()) {
            (Some(p), _) => planning_body(p, booking).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
        }}
        {move || booking.get().zip(data.get_untracked()).map(|(o, p)| view! { <BookTimeModal p=p open=o close=Callback::new(move |_| booking.set(None)) done=Callback::new(move |_| { booking.set(None); load(); }) /> })}
    }
}

fn plan_href(mine: bool, months: bool) -> String {
    let mut q = vec![];
    if mine { q.push("team=mine"); }
    if months { q.push("view=months"); }
    if q.is_empty() { "/timesheet?tab=planning".into() } else { format!("/timesheet?tab=planning&{}", q.join("&")) }
}

/// SegLinks tone="quiet": plain links (the router still handles them) so aria-current only marks the active one.
fn seg_quiet(label: &'static str, items: Vec<(String, &'static str, bool)>) -> impl IntoView {
    view! {
        <nav aria-label=label class="seg bg-surface">
            {items.into_iter().map(|(href, text, on)| view! {
                <a href=href aria-current=on.then_some("page") class=if on { "seg-item bg-surface-2 text-fg" } else { "seg-item" }>{text}</a>
            }).collect_view()}
        </nav>
    }
}

fn planning_body(p: Planning, booking: RwSignal<Option<BookOpen>>) -> impl IntoView {
    let (mine, months, unit) = (p.mine, p.months, p.unit.clone());
    let max_project = p.projects.iter().map(|x| x.hours).max().unwrap_or(1).max(1) as f64;
    let open_book = move |_| booking.set(Some(BookOpen { user_id: None, week: None, hours: 8 }));
    view! {
        <div class="flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-4">
                {seg_quiet("Planning range", vec![(plan_href(mine, false), "Weeks", !months), (plan_href(mine, true), "Months", months)])}
                {p.manager.then(|| view! { <button class="btn-primary btn-sm" on:click=open_book>"Book time"</button> })}
            </div>
            {if p.rows.is_empty() {
                view! {
                    <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
                        <span class="self-start rounded-full bg-surface-2 px-2 py-0.5 text-xs leading-[1.3] font-medium text-status-new">"Planning"</span>
                        <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                            <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=icon(lucide::USERS, "size-6 text-brand-text") /></span>
                            <h3 class="text-base leading-[1.4] font-semibold text-fg">"No one to plan yet"</h3>
                            <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{if mine { "Nobody reports to you yet. Switch to Everyone, or ask an owner to set managers on the Team page." } else { "Invite people on the Team page; their bookings and task estimates show up here." }}</p>
                        </div>
                    </section>
                }.into_any()
            } else {
                let unit2 = unit.clone();
                view! {
                    <div class="grid md:grid-cols-3 gap-4">
                        {p.cards.iter().map(|c| view! {
                            <article class="card p-6">
                                <h3 class="text-xs leading-[1.5] text-fg">{c.title.clone()}</h3>
                                <p class="text-2xl leading-[1.25] font-bold mt-4 tabular-nums">{c.value.clone()}</p>
                                <div class="h-1.5 rounded-full bg-track mt-4 overflow-hidden"><div class=format!("h-full rounded-full {}", c.bar) style=format!("width:{}%", (c.pct * 100.0).clamp(0.0, 100.0))></div></div>
                                <p class="text-xs leading-[1.5] text-muted mt-4">{c.caption.clone()}</p>
                            </article>
                        }).collect_view()}
                    </div>
                    <div class="grid lg:grid-cols-[1fr_340px] gap-4 row-stretch">
                        <section class="card p-6 overflow-x-auto">
                            <div class="flex flex-wrap items-center gap-4 mb-1">
                                <div class="mr-auto">
                                    <h2 class="text-base leading-[1.4] font-semibold">{format!("Capacity by {unit}")}</h2>
                                    <p class="text-xs leading-[1.5] text-muted mt-0.5">{p.capacity_line.clone()}</p>
                                </div>
                                {p.admin.then(|| seg_quiet("Whose capacity", vec![(plan_href(false, months), "Everyone", !mine), (plan_href(true, months), "My team", mine)]))}
                            </div>
                            <table class="w-[calc(100%+16px)] min-w-[720px] table-fixed border-separate border-spacing-x-2 border-spacing-y-4 -mx-2">
                                <thead><tr>
                                    <th class="th-cell text-left align-top w-[180px]">"Person"</th>
                                    {p.buckets.iter().enumerate().map(|(i, b)| view! {
                                        <th class="text-left align-top font-normal">
                                            <span class=if i == 1 { "block text-xs leading-[1.3] font-semibold text-brand-text" } else { "block text-xs leading-[1.3] font-semibold text-muted" }>
                                                {if i == 1 { format!("{} · next {unit2}", b.name) } else { b.name.clone() }}
                                            </span>
                                            <span class="block text-xs leading-[1.5] text-muted mt-1">{b.sub.clone()}</span>
                                        </th>
                                    }).collect_view()}
                                </tr></thead>
                                <tbody>
                                    {p.rows.iter().map(|r| view! {
                                        <tr data-person=r.id.clone()>
                                            <td class="text-xs"><span class="flex items-center gap-2"><crate::Avatar name=r.name.clone() size=24 photo=r.photo.clone() /><span class="truncate">{r.name.clone()}</span></span></td>
                                            {r.cells.iter().map(|c| match &c.leave {
                                                Some(l) => view! {
                                                    <td class="rounded-md px-2.5 py-2.5 align-top bg-surface-2">
                                                        <span class="block text-xs leading-[1.5] font-medium text-fg">"Leave"</span>
                                                        <span class="block text-xs leading-[1.5] mt-1 text-muted">{l.clone()}</span>
                                                    </td>
                                                }.into_any(),
                                                None => {
                                                    let free = c.cap - c.h;
                                                    let tone = if free < 0 { "bg-delayed-bg" } else if free >= 10 { "bg-brand-subtle" } else { "bg-surface-2" };
                                                    let sub = if free < 0 { "text-delayed" } else if free >= 10 { "text-brand-text" } else { "text-muted" };
                                                    view! {
                                                        <td class=format!("rounded-md px-2.5 py-2.5 align-top {tone}")>
                                                            <span class=format!("block text-xs leading-[1.5] font-medium {}", if free < 0 { "text-delayed" } else { "text-fg" })>{format!("{} / {} h", c.h, c.cap)}</span>
                                                            <span class=format!("block text-xs leading-[1.5] mt-1 {sub}")>{if free < 0 { format!("+{} h over", -free) } else if free == 0 { "full".into() } else { format!("{free} h free") }}</span>
                                                        </td>
                                                    }.into_any()
                                                }
                                            }).collect_view()}
                                        </tr>
                                    }).collect_view()}
                                </tbody>
                            </table>
                            <div class="flex flex-wrap gap-5 text-xs text-muted">
                                <span class="flex items-center gap-2"><span class="size-3 rounded-[3px] bg-brand-subtle border border-brand-soft/60"></span>"10 h+ free"</span>
                                <span class="flex items-center gap-2"><span class="size-3 rounded-[3px] bg-surface-2 border border-hover-strong"></span>"Booked"</span>
                                <span class="flex items-center gap-2"><span class="size-3 rounded-[3px] bg-delayed-bg border border-delayed/60"></span>"Over-booked"</span>
                            </div>
                        </section>
                        <div class="space-y-4">
                            <section class="card p-6">
                                <h2 class="text-base leading-[1.4] font-semibold">{format!("Next {unit} by project")}</h2>
                                <p class="text-xs leading-[1.5] text-muted mt-0.5">{format!("{} h booked", p.booked_next)}</p>
                                {if p.projects.is_empty() {
                                    view! { <p class="text-xs text-muted mt-4">{format!("Nothing booked on a project next {unit}.")}</p> }.into_any()
                                } else {
                                    view! {
                                        <ul class="mt-4 space-y-4" aria-label="Projects next">
                                            {p.projects.iter().map(|x| view! {
                                                <li data-project=x.id.clone() class="grid grid-cols-[1fr_100px_36px] items-center gap-3 text-xs">
                                                    <span class="flex items-center gap-2 truncate"><span class="size-2 rounded-full shrink-0" style=format!("background:{}", x.color)></span><span class="truncate text-muted">{x.name.clone()}</span></span>
                                                    <span class="h-1.5 rounded-full bg-track overflow-hidden"><span class="block h-full bg-brand rounded-full" style=format!("width:{}%", x.hours as f64 / max_project * 100.0)></span></span>
                                                    <span class="text-right tabular-nums">{format!("{} h", x.hours)}</span>
                                                </li>
                                            }).collect_view()}
                                        </ul>
                                    }.into_any()
                                }}
                            </section>
                            <section class="card p-6">
                                <h2 class="text-base leading-[1.4] font-semibold">{format!("Free next {unit}")}</h2>
                                <p class="text-xs leading-[1.5] text-muted mt-0.5">{p.free_sub.clone()}</p>
                                {if p.free.is_empty() {
                                    view! { <p class="text-xs text-muted mt-4">{format!("Everyone is fully booked next {unit}.")}</p> }.into_any()
                                } else {
                                    view! {
                                        <ul class="mt-4 space-y-4" aria-label="Free people">
                                            {p.free.iter().map(|f| view! {
                                                <li data-person=f.id.clone() class="flex items-center gap-3">
                                                    <crate::Avatar name=f.name.clone() size=32 photo=f.photo.clone() />
                                                    <span class="flex-1 min-w-0"><span class="block text-sm font-semibold leading-[1.5] truncate">{f.name.clone()}</span><span class="block text-xs text-muted truncate">{f.title.clone()}</span></span>
                                                    <span class="text-xs text-brand-text tabular-nums">{format!("{} h", f.free)}</span>
                                                </li>
                                            }).collect_view()}
                                        </ul>
                                    }.into_any()
                                }}
                                {p.preset.clone().map(|pr| {
                                    let label = pr.label.clone();
                                    view! {
                                        <div class="mt-5">
                                            <button class="btn-secondary" on:click=move |_| booking.set(Some(BookOpen { user_id: Some(pr.user_id.clone()), week: Some(pr.week.clone()), hours: pr.hours }))>{label}</button>
                                        </div>
                                    }
                                })}
                            </section>
                        </div>
                    </div>
                }.into_any()
            }}
        </div>
    }
}

#[component]
fn BookTimeModal(p: Planning, open: BookOpen, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let t = toasts();
    let user = RwSignal::new(open.user_id.unwrap_or_else(|| p.people.first().map(|x| x.id.clone()).unwrap_or_default()));
    let week = RwSignal::new(open.week.unwrap_or_else(|| p.book_weeks.get(1).map(|w| w.value.clone()).unwrap_or_default()));
    let board = RwSignal::new(String::new());
    let hours = RwSignal::new(open.hours.to_string());
    let note = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let first = NodeRef::<leptos::html::Select>::new();
    Effect::new(move |_| if let Some(s) = first.get() { let _ = s.focus(); });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let h = hours.get_untracked().trim().parse::<f64>().unwrap_or(0.0);
        let body = json!({ "userId": user.get_untracked(), "boardId": board.get_untracked(), "week": week.get_untracked(), "hours": h, "note": note.get_untracked() });
        pending.set(true);
        spawn_local(async move {
            let r = api::post::<Value, _>("/api/time/book", &body).await;
            pending.try_set(false);
            match r {
                Ok(_) => { t.success("Time booked".to_string()); done.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => { err.try_set(Some(e.error)); }
            }
        });
    };
    let (u0, w0) = (user.get_untracked(), week.get_untracked());
    view! {
        <Modal title="Book time" description="Reserves hours on top of task estimates, so planning shows who is really free." close=close>
            <form class="space-y-4" on:submit=submit>
                <div class="grid grid-cols-2 gap-3">
                    <div><label class="label" for="bk-user">"Person"</label>
                        <select node_ref=first id="bk-user" class="input" on:change=move |e| user.set(event_target_value(&e))>
                            {p.people.iter().map(|x| view! { <option value=x.id.clone() selected=x.id == u0>{x.name.clone()}</option> }).collect_view()}
                        </select></div>
                    <div><label class="label" for="bk-week">"Week"</label>
                        <select id="bk-week" class="input" on:change=move |e| week.set(event_target_value(&e))>
                            {p.book_weeks.iter().map(|w| view! { <option value=w.value.clone() selected=w.value == w0>{w.label.clone()}</option> }).collect_view()}
                        </select></div>
                    <div><label class="label" for="bk-board">"Board"</label>
                        <select id="bk-board" class="input" on:change=move |e| board.set(event_target_value(&e))>
                            <option value="" selected=true>"Any board"</option>
                            {p.book_boards.iter().map(|g| view! {
                                <optgroup label=g.project.clone()>
                                    {g.boards.iter().map(|b| view! { <option value=b.id.clone()>{b.name.clone()}</option> }).collect_view()}
                                </optgroup>
                            }).collect_view()}
                        </select></div>
                    <div><label class="label" for="bk-hours">"Hours"</label>
                        <input id="bk-hours" type="number" min="1" max="60" step="1" class="input" required=true prop:value=move || hours.get() on:input=move |e| hours.set(event_target_value(&e)) /></div>
                </div>
                <div><label class="label" for="bk-note">"Note"</label>
                    <input id="bk-note" class="input" maxlength="200" placeholder="e.g. Sprint 12" prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e)) /></div>
                {move || err.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> })}
                <button class="btn-primary w-full" disabled=move || pending.get()>{move || if pending.get() { "Booking…" } else { "Book time" }}</button>
            </form>
        </Modal>
    }
}

// ───────────── Time off (src/components/timesheet/TimeOffTab.tsx, TimeOffClient.tsx) ─────────────

/// The header's "Request time off" button (TimesPage) opens the dialog that lives in TimeOffTab.
#[derive(Clone, Copy)]
struct TimeOffAsk(RwSignal<bool>);

/// Figma Button S: 12px label, 8px × 16px, pill. Primary = brand, Ghost = brand text.
const PRIMARY_S: &str = "inline-flex items-center justify-center min-h-[35px] px-4 rounded-full text-xs leading-[1.3] font-medium transition disabled:opacity-60 disabled:pointer-events-none bg-brand text-white hover:bg-brand-600";
const GHOST_S: &str = "inline-flex items-center justify-center min-h-[35px] px-4 rounded-full text-xs leading-[1.3] font-medium transition disabled:opacity-60 disabled:pointer-events-none text-brand-text hover:bg-brand-subtle";

#[derive(Clone, Deserialize)]
struct ToBalance { label: String, value: String, caption: String, used: Option<f64> }
#[derive(Clone, Deserialize)]
struct ToDay { day: u32, weekend: bool, holiday: Option<String>, today: bool }
#[derive(Clone, Deserialize)]
struct ToBar { id: String, from: u32, to: u32, kind: String, label: String, title: String }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToRow { user_id: String, name: String, bars: Vec<ToBar>, #[serde(default)] photo: Option<String> }
#[derive(Clone, Deserialize)]
struct ToInfo { kind: String, text: String }
#[derive(Clone, Deserialize)]
struct ToRequest { id: String, name: String, line: String, note: Option<String>, info: ToInfo }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToMine { id: String, type_label: String, line: String, status: String, cancellable: bool }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TimeOffView {
    month_label: String,
    prev_month: String,
    next_month: String,
    days: Vec<ToDay>,
    rows: Vec<ToRow>,
    capacity_note: String,
    holiday_note: String,
    has_unpaid: bool,
    has_off: bool,
    reviewer: bool,
    admin: bool,
    requests: Vec<ToRequest>,
    mine: Vec<ToMine>,
    balances: Vec<ToBalance>,
    today: String,
    bank_holidays: Vec<String>,
    annual_left: std::collections::HashMap<String, f64>,
}

fn fmt_days(n: f64) -> String {
    let v = if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n:.1}") };
    format!("{v} {}", if n == 1.0 { "day" } else { "days" })
}

#[component]
pub fn TimeOffTab() -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<TimeOffView>);
    let error = RwSignal::new(None::<String>);
    let load = Callback::new(move |_| {
        let month = q.with_untracked(|m| m.get("month").unwrap_or_default());
        api::load::<TimeOffView>(&format!("/api/times/timeoff?month={month}"), move |r| match r {
                Ok(v) => { error.try_set(None); data.try_set(Some(v)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    });
    Effect::new(move |_| { q.with(|m| m.get("month")); load.run(()); });
    let asking = use_context::<TimeOffAsk>().map(|a| a.0).unwrap_or_else(|| RwSignal::new(false));
    on_cleanup(move || { asking.try_set(false); });
    let declining = RwSignal::new(None::<(String, String)>);
    let cancelling = RwSignal::new(None::<(String, bool)>);
    let t = toasts();
    let pending = RwSignal::new(false);
    // Run an action that answers { ok } and toast it.
    let run = move |path: String, body: Value| {
        pending.set(true);
        spawn_local(async move {
            let r = api::post::<Value, _>(&path, &body).await;
            pending.try_set(false);
            match r {
                Ok(v) => { if let Some(m) = v["ok"].as_str() { t.success(m.to_string()); } load.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
        });
    };
    view! {
        {move || match (data.get(), error.get()) {
            (Some(v), _) => timeoff_body(v, run, declining, cancelling, pending).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="card"><crate::ui::SkelRows rows=6 /></div> }.into_any(),
        }}
        {move || (asking.get() && data.with(|d| d.is_some())).then(|| view! { <RequestDialog v=data.get_untracked().unwrap() close=Callback::new(move |_| asking.set(false)) done=Callback::new(move |_| { asking.set(false); load.run(()); }) /> })}
        {move || declining.get().map(|(id, name)| view! { <DeclineModal id=id name=name close=Callback::new(move |_| declining.set(None)) run=Callback::new(move |(p, b): (String, Value)| { declining.set(None); run(p, b); }) /> })}
        {move || cancelling.get().map(|(id, approved)| {
            let id2 = id.clone();
            view! {
                <Confirm title=if approved { "Cancel this leave?" } else { "Withdraw this request?" }
                    body=if approved { "It's removed from your timesheet and your manager is told." } else { "Your manager won't see it any more." }
                    confirm_label=if approved { "Cancel leave" } else { "Withdraw" } cancel_label="Keep it" danger=true
                    on_confirm=Callback::new(move |_| { cancelling.set(None); run(format!("/api/time/off/{id2}/cancel"), json!({})); })
                    on_cancel=Callback::new(move |_| cancelling.set(None)) />
            }
        })}
    }
}

fn card_header(title: String, sub: String) -> impl IntoView {
    view! {
        <div class="flex-1 min-w-0 flex flex-col gap-0.5">
            <h2 class="text-base leading-[1.4] font-semibold">{title}</h2>
            <p class="text-xs leading-[1.5] text-faint">{sub}</p>
        </div>
    }
}
fn key(cls: &str, label: &'static str) -> impl IntoView {
    view! { <span class="flex items-center gap-1.5 text-xs leading-[1.5] text-muted whitespace-nowrap"><span class=format!("size-2.5 rounded-[3px] {cls}")></span>{label}</span> }
}
fn bar_class(kind: &str) -> &'static str {
    match kind {
        "ANNUAL" => "bg-brand text-white",
        "SICK" => "bg-delayed text-ink",
        "UNPAID" => "bg-line-strong text-fg",
        "OFF" => "bg-new-bg text-status-new",
        _ => "bg-warning-bg text-warning border-[1.5px] border-dashed border-warning",
    }
}

fn timeoff_body(v: TimeOffView, run: impl Fn(String, Value) + Copy + 'static, declining: RwSignal<Option<(String, String)>>, cancelling: RwSignal<Option<(String, bool)>>, pending: RwSignal<bool>) -> impl IntoView {
    let n = v.days.len();
    let rows_n = v.rows.len();
    let nav = "size-11 -my-2 grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg";
    view! {
        <div class="flex flex-col gap-8">
            <div class="grid grid-cols-2 lg:flex gap-4">
                {v.balances.iter().map(|b| view! {
                    <div class="card flex-1 min-w-0 p-6 flex flex-col gap-2">
                        <p class="text-xs leading-[1.3] font-medium text-muted">{b.label.clone()}</p>
                        <p class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] tabular-nums">{b.value.clone()}</p>
                        {b.used.map(|u| view! {
                            <div class="h-1.5 w-full rounded-[3px] bg-track overflow-hidden" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow=u.round().to_string() aria-label=format!("{}% used", u.round())>
                                <div class="h-full rounded-[3px] bg-brand" style=format!("width:{}%", u.min(100.0))></div>
                            </div>
                        })}
                        <p class="text-xs leading-[1.5] text-faint">{b.caption.clone()}</p>
                    </div>
                }).collect_view()}
            </div>

            <div class="flex flex-col lg:flex-row gap-4 row-stretch">
                <section class="card flex-1 min-w-0 w-full p-6 flex flex-col gap-4" aria-labelledby="cal-title">
                    <div class="flex flex-wrap items-center gap-2 w-full">
                        {card_header(v.month_label.clone(), format!("Your team · {}", v.capacity_note))}
                        <div class="flex flex-wrap items-center gap-4">
                            {key("bg-brand", "Annual leave")}
                            {key("bg-warning", "Pending")}
                            {key("bg-delayed", "Sick")}
                            {v.has_unpaid.then(|| key("bg-line-strong", "Unpaid"))}
                            {v.has_off.then(|| key("bg-new-bg", "Away"))}
                            {key("bg-hover", "Public holiday")}
                            <span class="flex items-center">
                                <a href=format!("/timesheet?tab=timeoff&month={}", v.prev_month) class=nav aria-label="Previous month"><Svg html=icon(lucide::CHEVRON_LEFT, "size-4") /></a>
                                <a href=format!("/timesheet?tab=timeoff&month={}", v.next_month) class=nav aria-label="Next month"><Svg html=icon(lucide::CHEVRON_RIGHT, "size-4") /></a>
                            </span>
                        </div>
                    </div>
                    <h2 id="cal-title" class="sr-only">{format!("Team leave calendar, {}", v.month_label)}</h2>
                    <div class="overflow-x-auto -mx-1 px-1">
                        <div class="grid min-w-[640px] relative" role="group" aria-label="Team leave calendar"
                            style=format!("grid-template-columns:150px repeat({n}, minmax(0, 1fr));grid-template-rows:28px repeat({rows_n}, 40px) 22px")>
                            {v.days.iter().map(|d| {
                                let cls = format!("text-xs leading-[1.5] text-center pt-2 {} {}", if d.weekend { "text-faint" } else { "text-muted" }, if d.today { "text-brand-text font-semibold" } else { "" });
                                view! { <span class=cls style=format!("grid-column:{};grid-row:1", d.day + 1) title=d.holiday.clone()>{d.day}</span> }
                            }).collect_view()}
                            {v.days.iter().filter(|d| d.weekend || d.holiday.is_some()).map(|d| view! {
                                <span aria-hidden="true" class=if d.holiday.is_some() { "bg-hover opacity-80" } else { "bg-ink opacity-50" }
                                    style=format!("grid-column:{};grid-row:2 / span {}", d.day + 1, rows_n.max(1))></span>
                            }).collect_view()}
                            {v.rows.iter().enumerate().map(|(i, r)| view! {
                                <div class="contents" data-person=r.user_id.clone()>
                                    <span class="flex items-center gap-2 min-w-0 pr-2" style=format!("grid-column:1;grid-row:{}", i + 2)>
                                        <crate::Avatar name=r.name.clone() size=24 photo=r.photo.clone() />
                                        <span class="text-xs leading-[1.5] truncate">{r.name.clone()}</span>
                                    </span>
                                    <span aria-hidden="true" class="self-end h-px bg-line/50" style=format!("grid-column:1 / -1;grid-row:{}", i + 2)></span>
                                    {r.bars.iter().map(|b| view! {
                                        <span data-bar=b.id.clone() data-kind=b.kind.clone() title=b.title.clone()
                                            class=format!("relative z-10 self-center h-[22px] mx-px rounded-[5px] overflow-hidden text-xs leading-[22px] px-1.5 whitespace-nowrap {}", bar_class(&b.kind))
                                            style=format!("grid-column:{} / {};grid-row:{}", b.from + 1, b.to + 2, i + 2)>
                                            {if b.to - b.from >= 2 { view! { <span>{b.label.clone()}</span> }.into_any() } else { view! { <span class="sr-only">{b.label.clone()}</span> }.into_any() }}
                                            <span class="sr-only">{format!(": {}", b.title)}</span>
                                        </span>
                                    }).collect_view()}
                                </div>
                            }).collect_view()}
                            {(rows_n == 0).then(|| view! { <p class="text-sm text-muted py-3" style="grid-column:1 / -1;grid-row:2">"Nobody on your team yet."</p> })}
                            {(!v.holiday_note.is_empty()).then(|| view! { <p class="text-xs leading-[1.5] text-faint pt-1" style=format!("grid-column:2 / -1;grid-row:{}", rows_n + 2)>{v.holiday_note.clone()}</p> })}
                        </div>
                    </div>
                </section>

                <div class="w-full lg:w-[384px] shrink-0 flex flex-col gap-4">
                    {(!v.mine.is_empty()).then(|| view! {
                        <section class="card p-6 flex flex-col gap-4" aria-label="My requests">
                            <div class="flex flex-wrap items-center gap-2 w-full">{card_header("My requests".into(), "Pending and upcoming time off".into())}</div>
                            <ul class="flex flex-col gap-2">
                                {v.mine.iter().map(|m| {
                                    let (tag, word) = match m.status.as_str() { "APPROVED" => ("tag-done", "Approved"), "DECLINED" => ("tag-delayed", "Declined"), _ => ("tag-warning", "Pending") };
                                    let approved = m.status == "APPROVED";
                                    let id = m.id.clone();
                                    view! {
                                        <li class="flex items-center gap-3 bg-surface-2 rounded-lg pl-3 pr-1 py-1" data-request=m.id.clone()>
                                            <span class="flex-1 min-w-0 leading-[1.5]">
                                                <span class="block text-sm leading-[1.5] font-semibold truncate">{m.type_label.clone()}</span>
                                                <span class="block text-xs leading-[1.5] text-muted">{m.line.clone()}</span>
                                            </span>
                                            <span class=tag>{word}</span>
                                            {if m.cancellable {
                                                view! { <button type="button" class=GHOST_S disabled=move || pending.get() on:click=move |_| cancelling.set(Some((id.clone(), approved)))>{if approved { "Cancel" } else { "Withdraw" }}</button> }.into_any()
                                            } else { view! { <span class="w-2"></span> }.into_any() }}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        </section>
                    })}

                    {v.reviewer.then(|| view! {
                        <section class="card p-6 flex flex-col gap-4" aria-label="Requests to approve">
                            <div class="flex flex-wrap items-center gap-2 w-full">{card_header("Requests to approve".into(), if v.admin { "Anyone's request · one approval is enough".into() } else { "Your team members · one approval is enough".into() })}</div>
                            {v.requests.iter().map(|r| {
                                let (id, id2, name, name2) = (r.id.clone(), r.id.clone(), r.name.clone(), r.name.clone());
                                let overlap = r.info.kind == "overlap";
                                view! {
                                    <article class="bg-surface-2 rounded-lg p-3 flex flex-col gap-2.5" data-request=r.id.clone()>
                                        <div class="flex items-center gap-2.5">
                                            <crate::Avatar name=r.name.clone() size=32 />
                                            <div class="flex-1 min-w-0 leading-[1.5]">
                                                <p class="text-sm leading-[1.5] font-semibold truncate">{r.name.clone()}</p>
                                                <p class="text-xs leading-[1.5] text-muted">{r.line.clone()}</p>
                                            </div>
                                        </div>
                                        {r.note.clone().map(|n| view! { <p class="text-xs leading-[1.5] text-muted">{format!("“{n}”")}</p> })}
                                        <p class=if overlap { "flex items-center gap-1.5 text-xs leading-[1.5] text-warning" } else { "flex items-center gap-1.5 text-xs leading-[1.5] text-faint" }>
                                            <Svg html=icon(if overlap { lucide::CLOCK } else { lucide::CALENDAR_DAYS }, "size-3 shrink-0") />{r.info.text.clone()}
                                        </p>
                                        <div class="flex items-start gap-2">
                                            <button type="button" class=GHOST_S disabled=move || pending.get() on:click=move |_| declining.set(Some((id.clone(), name.clone())))>"Decline"</button>
                                            <button type="button" class=PRIMARY_S disabled=move || pending.get() aria-label=format!("Approve {name2}'s time off")
                                                on:click=move |_| run(format!("/api/time/off/{id2}/review"), json!({ "action": "approve" }))>"Approve"</button>
                                        </div>
                                    </article>
                                }
                            }).collect_view()}
                            {v.requests.is_empty().then(|| view! { <p class="text-xs leading-[1.5] text-muted">"Nothing waiting — you're all caught up."</p> })}
                        </section>
                    })}

                    <section class="card p-6 flex flex-col gap-4">
                        <div class="flex flex-wrap items-center gap-2 w-full">{card_header("What this changes".into(), "Approved leave updates everything".into())}</div>
                        {["Capacity planning hides booked work on leave days", "Timesheets pre-fill 8 h of leave per day", "Payroll pays leave at the person’s hourly rate"].into_iter().map(|t| view! {
                            <p class="flex items-center gap-2 text-xs leading-[1.5] text-muted"><Svg html=icon(lucide::CIRCLE_CHECK, "size-3.5 shrink-0 fill-delivered text-ink") />{t}</p>
                        }).collect_view()}
                    </section>
                </div>
            </div>
        </div>
    }
}

/// The request dialog's live day count (leaveDays with the bank-holiday list from the server).
fn count_days(start: NaiveDate, end: NaiveDate, start_half: bool, end_half: bool, holidays: &[String]) -> f64 {
    let working = |d: NaiveDate| d.format("%u").to_string().parse::<u32>().unwrap_or(1) <= 5 && !holidays.contains(&d.to_string());
    let mut n = 0.0;
    let mut d = start;
    while d <= end {
        if working(d) {
            n += if start == end { if start_half || end_half { 0.5 } else { 1.0 } } else if (d == start && start_half) || (d == end && end_half) { 0.5 } else { 1.0 };
        }
        d += Duration::days(1);
    }
    n
}

#[component]
fn RequestDialog(v: TimeOffView, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let t = toasts();
    let kind = RwSignal::new("ANNUAL".to_string());
    let start = RwSignal::new(v.today.clone());
    let end = RwSignal::new(v.today.clone());
    let start_half = RwSignal::new(false);
    let end_half = RwSignal::new(false);
    let note = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let err = RwSignal::new(None::<String>);
    let (holidays, left) = (StoredValue::new(v.bank_holidays.clone()), StoredValue::new(v.annual_left.clone()));
    let single = move || start.get() == end.get();
    let parsed = move || {
        let p = |s: String| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok();
        match (p(start.get()), p(end.get())) { (Some(s), Some(e)) if e >= s => Some((s, e)), _ => None }
    };
    let days = move || parsed().map(|(s, e)| holidays.with_value(|h| count_days(s, e, start_half.get(), if s == e { false } else { end_half.get() }, h))).unwrap_or(0.0);
    let first = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| if let Some(i) = first.get() { let _ = i.focus(); });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let body = json!({ "type": kind.get_untracked(), "start": start.get_untracked(), "end": end.get_untracked(),
            "startHalf": start_half.get_untracked(), "endHalf": if single() { false } else { end_half.get_untracked() }, "note": note.get_untracked() });
        pending.set(true);
        spawn_local(async move {
            let r = api::post::<Value, _>("/api/time/off", &body).await;
            pending.try_set(false);
            match r {
                Ok(v) => { if let Some(m) = v["ok"].as_str() { t.success(m.to_string()); } done.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => { err.try_set(Some(e.error)); }
            }
        });
    };
    const TYPES: [(&str, &str); 3] = [("ANNUAL", "Annual leave"), ("SICK", "Sick"), ("UNPAID", "Unpaid leave")];
    view! {
        <Modal title="Request time off" description="Your manager or an owner approves it — managers' and owners' requests go to the owners. One approval is enough." close=close>
            <form class="space-y-4" on:submit=submit>
                <fieldset>
                    <legend class="label">"Type"</legend>
                    <div class="seg" role="radiogroup" aria-label="Type">
                        {TYPES.iter().map(|(k, l)| view! {
                            <label class=move || if kind.get() == *k { "seg-item flex-1 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-focus seg-on" } else { "seg-item flex-1 has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-focus" }>
                                <input type="radio" name="type" value=*k class="sr-only" prop:checked=move || kind.get() == *k on:change=move |_| kind.set(k.to_string()) />
                                {*l}
                            </label>
                        }).collect_view()}
                    </div>
                </fieldset>
                <div class="grid grid-cols-2 gap-3">
                    <div><label class="label" for="to-start">"First day"</label>
                        <input node_ref=first id="to-start" type="date" required=true class="input" prop:value=move || start.get()
                            on:input=move |e| { let s = event_target_value(&e); if s > end.get_untracked() { end.set(s.clone()); } start.set(s); } /></div>
                    <div><label class="label" for="to-end">"Last day"</label>
                        <input id="to-end" type="date" required=true class="input" min=move || start.get() prop:value=move || end.get() on:input=move |e| end.set(event_target_value(&e)) /></div>
                </div>
                <div class="space-y-1">
                    <label class="flex items-center gap-3 min-h-11 text-sm cursor-pointer">
                        <input type="checkbox" class="size-4 accent-[#1268dc]" prop:checked=move || start_half.get() on:change=move |e| start_half.set(event_target_checked(&e)) />
                        {move || if single() { "Half day" } else { "First day: afternoon only" }}
                    </label>
                    {move || (!single()).then(|| view! {
                        <label class="flex items-center gap-3 min-h-11 text-sm cursor-pointer">
                            <input type="checkbox" class="size-4 accent-[#1268dc]" prop:checked=move || end_half.get() on:change=move |e| end_half.set(event_target_checked(&e)) />
                            "Last day: morning only"
                        </label>
                    })}
                </div>
                <div><label class="label" for="to-note">"Note (optional)"</label>
                    <textarea id="to-note" class="input" rows="2" maxlength="500" placeholder="Anything your manager should know" prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e))></textarea></div>
                <p class="text-sm rounded-lg bg-surface-2 px-4 py-3" aria-live="polite" data-summary="">
                    {move || match parsed() {
                        None => view! { "Choose a last day on or after the first day." }.into_any(),
                        Some(_) if days() == 0.0 => view! { "No working days in this range — weekends and bank holidays are already off." }.into_any(),
                        Some((s, _)) => {
                            let d = days();
                            let k = kind.get();
                            let label = TYPES.iter().find(|t| t.0 == k).map(|t| t.1).unwrap_or("leave").to_lowercase();
                            let extra = match k.as_str() {
                                "ANNUAL" => left.with_value(|m| m.get(&s.format("%Y").to_string()).copied()).map(|l| {
                                    let after = l - d;
                                    view! { <span class=if after < 0.0 { "text-muted text-delayed" } else { "text-muted" }>{format!(" · {} left after{}", fmt_days(after.max(0.0)), if after < 0.0 { " (not enough left)" } else { "" })}</span> }.into_any()
                                }),
                                "SICK" => Some(view! { <span class="text-muted">" · can be logged after the fact"</span> }.into_any()),
                                _ => None,
                            };
                            view! { <b>{fmt_days(d)}</b>{format!(" of {label}")}{extra} }.into_any()
                        }
                    }}
                </p>
                {move || err.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> })}
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-ghost" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary" disabled=move || pending.get() || parsed().is_none() || days() == 0.0>"Send request"</button>
                </div>
            </form>
        </Modal>
    }
}

#[component]
fn DeclineModal(id: String, name: String, close: Callback<()>, run: Callback<(String, Value)>) -> impl IntoView {
    let note = RwSignal::new(String::new());
    let area = NodeRef::<leptos::html::Textarea>::new();
    Effect::new(move |_| if let Some(a) = area.get() { let _ = a.focus(); });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        run.run((format!("/api/time/off/{id}/review"), json!({ "action": "decline", "note": note.get_untracked().trim() })));
    };
    view! {
        <Modal title=format!("Decline {name}'s time off?") description="They see your note and can request other dates." size="sm" close=close>
            <form class="flex flex-col gap-4" on:submit=submit>
                <textarea node_ref=area class="textarea min-h-[96px]" maxlength="500" placeholder="Reason (optional)" aria-label="Reason"
                    prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e))></textarea>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-ghost" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-danger">"Decline"</button>
                </div>
            </form>
        </Modal>
    }
}
