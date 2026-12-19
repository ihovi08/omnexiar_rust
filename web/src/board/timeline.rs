//! Board — Timeline (src/components/boards/Timeline.tsx, Figma 2071:4539). Tasks as bars from start to due date, one
//! row per task in start order, with a today marker and milestones. Drag a bar to move it, or its ends to change the
//! start / due date. Keyboard: ←/→ moves a bar by a day, Shift+←/→ changes the due date, Alt+←/→ the start date.
use super::{Board, OpenTask, Task};
use crate::ui::{self, toasts, MONTHS};
use crate::{api, Me};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::collections::HashMap;
use wasm_bindgen::JsCast;

thread_local! {
    /// The bar last moved with the keyboard, refocused after the timeline re-renders.
    static REFOCUS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

const LEFT: f64 = 300.0;
const ROW: f64 = 52.0;
const HEAD: f64 = 56.0;

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Done,
    Progress,
    Todo,
    Overdue,
}
impl Status {
    fn label(self) -> &'static str {
        match self { Status::Done => "Done", Status::Progress => "In progress", Status::Todo => "To do", Status::Overdue => "Overdue" }
    }
    /// Figma 2071:4705: solid bars, no strokes. In progress = brand at 35% with a solid brand progress portion.
    fn bar(self) -> &'static str {
        match self { Status::Done => "bg-delivered", Status::Overdue => "bg-delayed", Status::Progress => "bg-brand/35", Status::Todo => "bg-white/16" }
    }
    fn dot(self) -> &'static str {
        match self { Status::Done => "bg-delivered", Status::Progress => "bg-brand", Status::Todo => "bg-white/40", Status::Overdue => "bg-delayed" }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Span {
    start: NaiveDate,
    end: NaiveDateTime,
    scheduled: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Move,
    Start,
    End,
}

fn midnight() -> NaiveTime { NaiveTime::from_hms_opt(0, 0, 0).unwrap() }
fn naive(d: &js_sys::Date) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(d.get_full_year() as i32, d.get_month() + 1, d.get_date())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap())
        .and_time(NaiveTime::from_hms_opt(d.get_hours(), d.get_minutes(), d.get_seconds()).unwrap_or_else(midnight))
}
/// A server timestamp in the browser's time zone.
fn local(iso: &str) -> NaiveDateTime { naive(&ui::date(&ui::utc(iso))) }
fn now_local() -> NaiveDateTime { naive(&js_sys::Date::new_0()) }
/// Local wall time → ISO (UTC) for the API.
fn to_iso(t: NaiveDateTime) -> String {
    let d = js_sys::Date::new_with_year_month_day_hr_min_sec(t.year() as u32, t.month0() as i32, t.day() as i32, t.hour() as i32, t.minute() as i32, t.second() as i32);
    String::from(d.to_iso_string())
}
fn with_hour(d: NaiveDate, h: u32) -> NaiveDateTime { d.and_time(NaiveTime::from_hms_opt(h, 0, 0).unwrap_or_else(midnight)) }
fn d_mmm(d: NaiveDate) -> String { format!("{} {}", d.day(), MONTHS[d.month0() as usize]) }
fn week_start(d: NaiveDate) -> NaiveDate { d - Duration::days(d.weekday().num_days_from_monday() as i64) }

fn span_of(t: &Task, today: NaiveDate) -> Span {
    let due = t.due_date.as_deref().map(local);
    let start = t.start_date.as_deref().map(local);
    match due {
        Some(due) => {
            let s = match start {
                Some(s) if s <= due => s.date(),
                _ => t.created_at.as_deref().map(local).unwrap_or(due).min(due).date(),
            };
            Span { start: s, end: due, scheduled: true }
        }
        None => {
            let s = start.map(|s| s.date()).unwrap_or(today);
            Span { start: s, end: s.and_time(midnight()), scheduled: false }
        }
    }
}

fn apply(span: Span, mode: Mode, delta: i64) -> Span {
    let d = Duration::days(delta);
    match mode {
        Mode::Move => Span { start: span.start + d, end: span.end + d, scheduled: true },
        Mode::Start => {
            let s = span.start + d;
            Span { start: if s > span.end.date() { span.end.date() } else { s }, end: span.end, scheduled: true }
        }
        Mode::End => {
            let e = span.end + d;
            let end = if e.date() < span.start { with_hour(span.start, if span.end.hour() == 0 { 17 } else { span.end.hour() }) } else { e };
            Span { start: span.start, end, scheduled: true }
        }
    }
}

#[component]
pub(super) fn Timeline(
    board: Board,
    can_edit: bool,
    filter: RwSignal<String>,
    mine: RwSignal<bool>,
    me: Option<RwSignal<Option<Me>>>,
    weeks: RwSignal<bool>,
    refresh: Callback<()>,
) -> impl IntoView {
    let open = use_context::<OpenTask>();
    let t = toasts();
    // Optimistic spans while a reschedule saves.
    let over = RwSignal::new(HashMap::<String, Span>::new());
    let had_due: HashMap<String, bool> = board.columns.iter().flat_map(|c| c.tasks.iter()).map(|t| (t.id.clone(), t.due_date.is_some())).collect();
    let save = Callback::new(move |(id, s): (String, Span)| {
        if !can_edit {
            return;
        }
        over.update(|o| { o.insert(id.clone(), Span { scheduled: true, ..s }); });
        let due = if had_due.get(&id).copied().unwrap_or(false) { s.end } else { with_hour(s.end.date(), 17) };
        let body = json!({ "startDate": to_iso(s.start.and_time(midnight())), "dueDate": to_iso(due) });
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{id}"), &body).await {
                Ok(_) => refresh.run(()),
                Err(e) if e.signed_out() => {}
                Err(e) => {
                    over.try_update(|o| { o.remove(&id); });
                    t.error(if e.error.is_empty() { "Couldn't reschedule the task".into() } else { e.error });
                }
            }
        });
    });

    if board.columns.iter().all(|c| c.tasks.is_empty()) {
        return view! {
            <section class="card px-6 pt-5 pb-6 flex flex-col gap-3 mt-2">
                <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center" inner_html=ui::lucide(ui::lucide::CALENDAR_DAYS, "size-6 text-brand-text")></span>
                    <h3 class="text-base leading-[1.4] font-semibold text-fg">"Nothing on the timeline yet"</h3>
                    <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Add tasks with a due date and they appear here as bars you can drag to reschedule."</p>
                </div>
            </section>
        }
        .into_any();
    }

    let last = board.columns.len().saturating_sub(1);
    let columns = board.columns.clone();
    let milestones: Vec<(String, String, NaiveDate)> = board.milestones.iter().map(|m| (m.id.clone(), m.title.clone(), local(&m.date).date())).collect();

    view! {
        {move || {
            let today = now_local().date();
            let day_px = if weeks.get() { 10.0 } else { 26.0 };
            let f = filter.get().trim().to_lowercase();
            let only_mine = mine.get();
            let my_name = me.and_then(|m| m.get()).map(|m| m.name);
            let overrides = over.get();
            let mut all: Vec<(Task, Span, Status)> = vec![];
            for (ci, c) in columns.iter().enumerate() {
                for task in &c.tasks {
                    if !(f.is_empty() || task.title.to_lowercase().contains(&f)) || (only_mine && (my_name.is_none() || task.assignee != my_name)) {
                        continue;
                    }
                    let span = overrides.get(&task.id).copied().unwrap_or_else(|| span_of(task, today));
                    let status = if ci == last { Status::Done } else if span.scheduled && span.end.date() < today { Status::Overdue } else if ci == 0 { Status::Todo } else { Status::Progress };
                    all.push((task.clone(), span, status));
                }
            }
            // Visible range: whole weeks covering every bar, milestone and today, at least ~5 weeks.
            let mut pts = vec![today];
            pts.extend(all.iter().flat_map(|(_, s, _)| [s.start, s.end.date()]));
            pts.extend(milestones.iter().map(|m| m.2));
            let mut from = week_start(*pts.iter().min().unwrap());
            let mut to = week_start(*pts.iter().max().unwrap()) + Duration::days(7);
            if (today - from).num_days() > 120 { from = week_start(today - Duration::days(28)); }
            if (to - today).num_days() > 180 { to = week_start(today + Duration::days(180)); }
            while (to - from).num_days() < 35 { to += Duration::days(7); }
            let days = (to - from).num_days();
            let x = move |d: NaiveDate| (d - from).num_days() as f64 * day_px;
            let width = days as f64 * day_px;
            let today_x = x(today);
            let unscheduled = all.iter().filter(|a| !a.1.scheduled).count();

            // Figma lists every task in one flat list, ordered by when its bar starts.
            all.sort_by(|a, b| a.1.start.cmp(&b.1.start).then(a.1.end.cmp(&b.1.end)));
            let ms_top = HEAD + all.len() as f64 * ROW;
            let height = ms_top + 60.0;
            let zoom_days = !weeks.get();

            let rows = all.iter().enumerate().map(|(i, (task, span, status))| {
                let top = HEAD + i as f64 * ROW;
                let id = task.id.clone();
                let sub = format!("{}{}{}", status.label(), task.assignee.as_ref().map(|a| format!(" · {a}")).unwrap_or_default(), if span.scheduled { "" } else { " · no dates" });
                view! {
                    <button on:click=move |_| if let Some(o) = open { o.0.run(id.clone()) }
                        class="absolute left-0 text-left px-6 hover:bg-surface-2/60 border-b border-line/60 flex flex-col justify-center"
                        style=format!("top:{top}px;height:{ROW}px;width:{LEFT}px")>
                        <span class="text-sm leading-[1.5] text-fg truncate w-full">{task.title.clone()}</span>
                        <span class=if *status == Status::Overdue { "text-xs leading-[1.5] truncate w-full text-delayed" } else { "text-xs leading-[1.5] truncate w-full text-muted" }>{sub}</span>
                    </button>
                }
            }).collect_view();

            let bars = all.iter().enumerate().map(|(i, (task, span, status))| {
                let top = HEAD + i as f64 * ROW + (ROW - 26.0) / 2.0;
                let progress = match task.estimate_minutes.filter(|m| *m > 0) { Some(m) => (task.logged_sec as f64 / (m as f64 * 60.0)).min(1.0), None => 0.0 };
                let open_id = task.id.clone();
                let save_id = task.id.clone();
                view! {
                    <Bar id=task.id.clone() title=task.title.clone() span=*span status=*status top=top left=x(span.start) day_px=day_px progress=progress can_edit=can_edit today=today
                        open=Callback::new(move |_| if let Some(o) = open { o.0.run(open_id.clone()) })
                        commit=Callback::new(move |s: Span| save.run((save_id.clone(), s))) />
                }
            }).collect_view();

            let grid = (0..days).map(|i| {
                let d = from + Duration::days(i);
                let wk_start = d.weekday() == Weekday::Mon;
                let weekend = matches!(d.weekday(), Weekday::Sat | Weekday::Sun);
                let is_today = d == today;
                let left = i as f64 * day_px;
                view! {
                    <div>
                        {weekend.then(|| view! { <div class="absolute bg-ink/50" style=format!("left:{left}px;width:{day_px}px;top:{HEAD}px;bottom:0")></div> })}
                        <div class=if wk_start { "absolute w-px bg-line" } else { "absolute w-px bg-line opacity-35" } style=format!("left:{left}px;top:{}px;bottom:0", if wk_start { 0 } else { 48 })></div>
                        {wk_start.then(|| view! {
                            <p class="absolute top-3 text-xs leading-[1.3] font-semibold text-muted whitespace-nowrap" style=format!("left:{}px", left + 4.0)>
                                {if zoom_days { format!("{} {} · W{}", MONTHS[d.month0() as usize], d.day(), d.iso_week().week()) } else { format!("W{}", d.iso_week().week()) }}
                            </p>
                        })}
                        {(zoom_days || wk_start).then(|| view! {
                            <p class=if is_today { "absolute top-8 text-xs leading-[1.5] text-center text-brand-text font-semibold" } else { "absolute top-8 text-xs leading-[1.5] text-center text-muted" }
                                style=if zoom_days { format!("left:{left}px;width:{day_px}px") } else { format!("left:{}px", left + 4.0) }>
                                {if zoom_days { d.day().to_string() } else { d_mmm(d) }}
                            </p>
                        })}
                    </div>
                }
            }).collect_view();

            let marks = milestones.iter().filter(|m| m.2 >= from && (m.2 - from).num_days() < days).map(|(id, title, d)| {
                let tip = format!("{title} · {} {}", d_mmm(*d), d.year());
                view! {
                    <div data-id=id.clone() class="absolute flex items-center gap-2 whitespace-nowrap" title=tip style=format!("left:{}px;top:{}px", x(*d) + day_px / 2.0 - 9.0, ms_top + 12.0)>
                        <span class="size-3.5 rotate-45 rounded-[2px] bg-warning" aria-hidden="true"></span>
                        <span class="text-xs leading-[1.5] text-warning">{format!("{title} {} →", d_mmm(*d))}</span>
                    </div>
                }
            }).collect_view();

            let hint = if unscheduled > 0 {
                format!("{unscheduled} task{} no due date — drag the dashed bar to schedule {}.", if unscheduled == 1 { " has" } else { "s have" }, if unscheduled == 1 { "it" } else { "them" })
            } else {
                "Drag a bar to reschedule it, or drag either end to change the start or due date. Arrow keys work too.".to_string()
            };

            view! {
                <div class="space-y-6">
                    <div class="card overflow-hidden">
                        <div class="relative flex" style=format!("height:{height}px")>
                            <div class="relative shrink-0 border-r border-line bg-surface z-10" style=format!("width:{LEFT}px")>
                                <p class="absolute left-6 top-[22px] eyebrow text-xs">"Task"</p>
                                <div class="absolute left-0 right-0 border-b border-line" style=format!("top:{}px", HEAD - 1.0)></div>
                                {rows}
                            </div>
                            <div class="relative flex-1 overflow-x-auto overflow-y-hidden">
                                <div class="relative" style=format!("width:{width}px;height:{height}px")>
                                    {grid}
                                    <div class="absolute left-0 right-0 h-px bg-line" style=format!("top:{}px", HEAD - 1.0)></div>
                                    {bars}
                                    {marks}
                                    {(today_x >= 0.0 && today_x <= width).then(|| view! {
                                        <div class="absolute w-0.5 bg-brand pointer-events-none" aria-hidden="true" style=format!("left:{}px;top:{HEAD}px;bottom:0", today_x + day_px / 2.0 - 1.0)></div>
                                        <span class="absolute -translate-x-1/2 rounded-full bg-brand text-white text-xs leading-[1.5] px-2 py-0.5 pointer-events-none" style=format!("left:{}px;top:{}px", today_x + day_px / 2.0, ms_top + 14.0)>"Today"</span>
                                    })}
                                </div>
                            </div>
                        </div>
                    </div>
                    <div class="flex flex-wrap items-start gap-x-6 gap-y-3">
                        {[Status::Done, Status::Progress, Status::Todo, Status::Overdue].into_iter().map(|s| view! {
                            <span class="flex items-center gap-2 text-xs text-muted"><span class=format!("size-2.5 rounded-full {}", s.dot())></span>{s.label()}</span>
                        }).collect_view()}
                        <p class="ml-auto max-w-[480px] text-xs leading-[1.5] text-muted">{hint}</p>
                    </div>
                </div>
            }
        }}
    }
    .into_any()
}

#[component]
fn Bar(
    id: String,
    title: String,
    span: Span,
    status: Status,
    top: f64,
    left: f64,
    day_px: f64,
    progress: f64,
    can_edit: bool,
    today: NaiveDate,
    open: Callback<()>,
    commit: Callback<Span>,
) -> impl IntoView {
    let drag = RwSignal::new(None::<(Mode, f64, i64)>);
    // Saving re-renders the timeline; keep keyboard focus on the bar being moved.
    let node = NodeRef::<leptos::html::Div>::new();
    {
        let id = id.clone();
        Effect::new(move |_| {
            if let Some(el) = node.get() {
                if REFOCUS.with(|r| r.borrow().as_deref() == Some(id.as_str())) {
                    // After the new bar is in the page.
                    request_animation_frame(move || { let _ = el.focus(); });
                }
            }
        });
    }
    let key_id = id.clone();
    let moved = StoredValue::new(false);
    let down = move |e: web_sys::PointerEvent| {
        if e.button() != 0 {
            return;
        }
        e.prevent_default();
        let mode = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.get_attribute("data-edge"))
            .map(|m| if m == "start" { Mode::Start } else { Mode::End })
            .filter(|_| can_edit)
            .unwrap_or(Mode::Move);
        if let Some(el) = e.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
            let _ = el.set_pointer_capture(e.pointer_id());
        }
        moved.set_value(false);
        drag.set(Some((mode, e.client_x() as f64, 0)));
    };
    let mv = move |e: web_sys::PointerEvent| {
        if let Some((m, x0, d)) = drag.get_untracked() {
            let dx = e.client_x() as f64 - x0;
            if dx.abs() > 3.0 {
                moved.set_value(true);
            }
            let delta = if can_edit { (dx / day_px).round() as i64 } else { 0 };
            if delta != d {
                drag.set(Some((m, x0, delta)));
            }
        }
    };
    let up = move |_: web_sys::PointerEvent| {
        let Some((m, _, delta)) = drag.get_untracked() else { return };
        drag.set(None);
        if !moved.get_value() && m == Mode::Move {
            open.run(());
            return;
        }
        if can_edit && (delta != 0 || !span.scheduled) {
            commit.run(apply(span, m, delta));
        }
    };
    let key = move |e: leptos::ev::KeyboardEvent| {
        if e.key() == "Enter" {
            open.run(());
            return;
        }
        if !can_edit || (e.key() != "ArrowLeft" && e.key() != "ArrowRight") {
            return;
        }
        e.prevent_default();
        let d = if e.key() == "ArrowLeft" { -1 } else { 1 };
        REFOCUS.with(|r| *r.borrow_mut() = Some(key_id.clone()));
        commit.run(apply(span, if e.shift_key() { Mode::End } else if e.alt_key() { Mode::Start } else { Mode::Move }, d));
    };
    let shown = move || drag.get().map(|(m, _, d)| apply(span, m, d)).unwrap_or(span);
    let range = move || { let s = shown(); format!("{} – {}", d_mmm(s.start), d_mmm(s.end.date())) };
    let label = { let title = title.clone(); move || if span.scheduled { let s = shown(); format!("{title}: {} to {}", d_mmm(s.start), d_mmm(s.end.date())) } else { format!("{title}: not scheduled") } };
    let tip = { let title = title.clone(); move || if span.scheduled { format!("{title} · {}", range()) } else { format!("{title} · drag to schedule") } };
    let style = move || {
        let s = shown();
        let l = left + (s.start - span.start).num_days() as f64 * day_px;
        let w = (((s.end.date() - s.start).num_days() + 1) as f64 * day_px).max(day_px);
        format!("top:{top}px;left:{l}px;width:{w}px")
    };
    let class = move || {
        let fill = if span.scheduled { status.bar() } else { "border border-dashed border-line-strong bg-transparent" };
        let ring = if drag.get().is_some() { " ring-2 ring-focus/50 z-10" } else { "" };
        format!("absolute h-[26px] rounded cursor-grab active:cursor-grabbing touch-none select-none group/bar overflow-hidden {fill}{ring}")
    };
    let ink = if matches!(status, Status::Done | Status::Overdue) { "text-ink" } else { "text-fg" };
    view! {
        <div node_ref=node role="slider" tabindex="0" aria-label=label
            on:focusout=|e: leptos::ev::FocusEvent| if e.related_target().is_some() { REFOCUS.with(|r| *r.borrow_mut() = None) }
            aria-valuetext=move || if span.scheduled { range() } else { "No dates".to_string() }
            aria-valuenow=move || (shown().start - today).num_days().to_string()
            title=tip class=class style=style
            on:keydown=key on:pointerdown=down on:pointermove=mv on:pointerup=up on:pointercancel=move |_| drag.set(None)>
            {(span.scheduled && status == Status::Progress && progress > 0.0).then(|| view! {
                <span class="absolute inset-y-0 left-0 bg-brand" aria-hidden="true" style=format!("width:{}%", progress * 100.0)></span>
            })}
            {move || drag.get().map(|_| view! {
                <span class=format!("absolute left-1.5 top-1/2 -translate-y-1/2 text-[12px] leading-none font-semibold whitespace-nowrap {ink}")>{range()}</span>
            })}
            <span data-edge="start" class="absolute left-0 inset-y-0 w-2.5 cursor-ew-resize opacity-0 group-hover/bar:opacity-100 bg-white/40" aria-hidden="true"></span>
            <span data-edge="end" class="absolute right-0 inset-y-0 w-2.5 cursor-ew-resize opacity-0 group-hover/bar:opacity-100 bg-white/40" aria-hidden="true"></span>
        </div>
    }
}
