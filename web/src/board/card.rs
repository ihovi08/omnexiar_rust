//! A board card (Board redesign, Figma "Task card", built from the client's own card). Rows, top to bottom, each
//! left out when empty: title, labels, status (Blocked, due), meta (checklist, start date, comments), bottom row
//! (priority control | timer pill and avatar), blocked reason. The timer pill tracks time without opening the task,
//! and only the task's assignee can start it. Priority changes from the card. The "…" menu moves, assigns and archives.
use super::{BoardUsers, OpenId, OpenTask, Task};
use crate::task::TaskActions;
use crate::ui::{self, toasts, Svg};
use crate::{api, fill, mobile_shell, Avatar, Me};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

/// What a card needs from its board.
#[derive(Clone, Copy)]
pub(super) struct CardCtx {
    /// (id, name) of every column, in order. The last one is Done.
    pub columns: StoredValue<Vec<(String, String)>>,
    /// Each column's dot colour, in the same order.
    pub colors: StoredValue<Vec<String>>,
    /// Move a task to a column, at its top (true) or bottom (false). Shows "Moved to … · Undo".
    pub place: Callback<(String, String, bool)>,
    pub refresh: Callback<()>,
}

const FLAG: &str = r#"<path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"/><line x1="4" x2="4" y1="22" y2="15"/>"#;
const CHEVRONS_UP: &str = r#"<path d="m17 11-5-5-5 5"/><path d="m17 18-5-5-5 5"/>"#;
const EQUAL: &str = r#"<line x1="5" x2="19" y1="9" y2="9"/><line x1="5" x2="19" y1="15" y2="15"/>"#;
const USER: &str = r#"<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>"#;
const ARROW_UP: &str = r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#;
const ARROW_DOWN: &str = r#"<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>"#;

/// The filled Blocked icon: a solid triangle with the "!" cut out (Figma Icon/triangle-alert-fill).
pub(crate) fn blocked_icon(class: &str) -> String {
    format!(r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" focusable="false" class="{class}"><path fill-rule="evenodd" d="M10.27 3.5a2 2 0 0 1 3.46 0l8.2 14.2a2 2 0 0 1-1.73 3H3.8a2 2 0 0 1-1.73-3l8.2-14.2ZM11 9h2v5h-2V9Zm0 7h2v2h-2v-2Z"/></svg>"#)
}
fn alert_circle(class: &str) -> String {
    format!(r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" focusable="false" class="{class}"><path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm-1 5h2v7h-2V7Zm0 9h2v2h-2v-2Z"/></svg>"#)
}
const PLAY_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-[13px] ml-px"><path d="M7 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L8.5 3.64A1 1 0 0 0 7 4.5"/></svg>"#;
const STOP_FILL: &str = r#"<span class="size-[9px] rounded-[2px] bg-white" aria-hidden="true"></span>"#;

/// Priority label, icon and icon colour.
pub(super) fn level(p: &str) -> (&'static str, &'static str, &'static str) {
    match p {
        "URGENT" => ("Urgent", FLAG, "text-delayed"),
        "HIGH" => ("High", CHEVRONS_UP, "text-warning"),
        "MEDIUM" => ("Medium", EQUAL, "text-brand-text"),
        _ => ("Low", ui::lucide::CHEVRON_DOWN, "text-subtle"),
    }
}
const LEVELS: [&str; 4] = ["URGENT", "HIGH", "MEDIUM", "LOW"];

/// Days since the epoch in local time, so "today" and "tomorrow" follow the user's calendar.
fn local_day(d: &js_sys::Date) -> i64 { ((d.get_time() - d.get_timezone_offset() * 60_000.0) / 86_400_000.0).floor() as i64 }

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Due {
    Neutral,
    Soon,
    Overdue,
    Done,
}
/// Shared by the card and the Table's due cell so they agree.
pub(super) fn due_state(iso: &str, done: bool) -> (Due, String) {
    let d = ui::date(iso);
    let today = local_day(&js_sys::Date::new_0());
    let day = local_day(&d);
    let label = ui::d_mmm(iso);
    if done {
        (Due::Done, label)
    } else if day == today {
        (Due::Soon, "Today".into())
    } else if day == today + 1 {
        (Due::Soon, "Tomorrow".into())
    } else if day < today {
        (Due::Overdue, label)
    } else {
        (Due::Neutral, label)
    }
}

fn est_label(mins: i64) -> String {
    if mins % 60 == 0 { format!("{}h", mins / 60) } else { super::duration(mins * 60) }
}

/// A fixed-position menu under (or above) its trigger, so lanes that scroll don't cut it off.
fn coarse() -> bool { window().match_media("(pointer: coarse)").ok().flatten().is_some_and(|m| m.matches()) }

fn place_menu(trigger: &web_sys::Element, width: f64, height: f64) -> String {
    let r = trigger.get_bounding_client_rect();
    let (vw, vh) = (
        window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1280.0),
        window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0),
    );
    let left = r.left().min(vw - width - 8.0).max(8.0);
    let top = if r.bottom() + 6.0 + height > vh - 8.0 && r.top() - 6.0 - height > 8.0 { r.top() - 6.0 - height } else { r.bottom() + 6.0 };
    // Never past the bottom of the screen; a menu taller than the screen scrolls.
    let top = top.min(vh - height - 8.0).max(8.0);
    format!("position:fixed;left:{left}px;top:{top}px;width:{width}px;max-height:calc(100dvh - 16px);overflow-y:auto")
}

/// Arrow keys, Home and End move between a menu's items; Escape and Tab close it.
fn menu_keys(e: &leptos::ev::KeyboardEvent, close: impl Fn()) {
    let key = e.key();
    if key == "Escape" || key == "Tab" {
        e.prevent_default();
        close();
        return;
    }
    if !matches!(key.as_str(), "ArrowDown" | "ArrowUp" | "Home" | "End") {
        return;
    }
    e.prevent_default();
    let Some(menu) = e.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
    let Ok(list) = menu.query_selector_all("[role^=menuitem]:not([aria-disabled=true])") else { return };
    let items: Vec<web_sys::HtmlElement> = (0..list.length()).filter_map(|i| list.item(i)?.dyn_into().ok()).collect();
    if items.is_empty() {
        return;
    }
    let active = document().active_element();
    let at = items.iter().position(|i| active.as_ref().is_some_and(|a| a == i.unchecked_ref::<web_sys::Element>()));
    let n = items.len();
    let next = match key.as_str() {
        "Home" => 0,
        "End" => n - 1,
        "ArrowDown" => at.map(|i| (i + 1) % n).unwrap_or(0),
        _ => at.map(|i| (i + n - 1) % n).unwrap_or(n - 1),
    };
    let _ = items[next].focus();
}

fn focus_el(el: &Option<web_sys::HtmlElement>) {
    if let Some(e) = el { let _ = e.focus(); }
}

const ROW: &str = "w-full flex items-center gap-2.5 px-2.5 min-h-9 pointer-coarse:min-h-11 rounded-lg text-left text-[13px] leading-[1.5] text-fg hover:bg-hover focus-visible:bg-hover outline-none aria-disabled:text-faint aria-disabled:hover:bg-transparent";
const MENU: &str = "z-[60] rounded-xl bg-surface-2 p-1.5 flex flex-col shadow-[0_12px_32px_-4px_rgba(0,0,0,0.55)] outline-none";

#[component]
pub(super) fn Card<M>(task: Task, can_edit: bool, dragging: RwSignal<Option<String>>, column: String, before: f64, move_task: M) -> impl IntoView
where
    M: Fn(String, String, f64) + Copy + Send + Sync + 'static,
{
    let t = toasts();
    let ctx = expect_context::<CardCtx>();
    let open = use_context::<OpenTask>();
    let open_id = use_context::<OpenId>().map(|o| o.0);
    let actions = use_context::<TaskActions>();
    let me = use_context::<RwSignal<Option<Me>>>();
    let shell = mobile_shell::shared_shell();
    let my_id = move || me.and_then(|m| m.with(|m| m.as_ref().map(|m| m.id.clone())));
    let my_name = move || me.and_then(|m| m.with(|m| m.as_ref().map(|m| m.name.clone())));

    let id = StoredValue::new(task.id.clone());
    let title = StoredValue::new(task.title.clone());
    let done = ctx.columns.with_value(|c| c.last().is_some_and(|l| l.0 == column)) && ctx.columns.with_value(|c| c.len() > 1);
    let priority = RwSignal::new(task.priority.clone());
    // The assignee can change from the card ("Assign to me"); kept locally until the board reloads.
    let assignee = RwSignal::new(task.assignee.clone().map(|n| (task.assignee_id.clone().unwrap_or_default(), n)));
    let is_mine = move || assignee.with(|a| a.as_ref().map(|a| a.0.clone())) == my_id() && my_id().is_some();

    // Running: the shell's running timer (shared with the header and phone bars), which is updated at once.
    let running = Memo::new(move |_| shell.with(|v| v["running"]["task"]["id"].as_str() == Some(id.get_value().as_str())));
    let started = Memo::new(move |_| shell.with(|v| v["running"]["startedAt"].as_str().map(ui::ms)));
    let now = RwSignal::new(js_sys::Date::now());
    Effect::new(move |_| {
        if running.get() {
            if let Ok(h) = set_interval_with_handle(move || { now.try_set(js_sys::Date::now()); }, std::time::Duration::from_secs(1)) {
                on_cleanup(move || h.clear());
            }
        }
    });
    let logged = task.logged_sec;
    let estimate = task.estimate_minutes.filter(|m| *m > 0);
    let pill_text = move || {
        let est = estimate.map(est_label);
        if running.get() {
            let live = started.get().map(|s| ((now.get() - s) / 1000.0).max(0.0) as i64).unwrap_or(0);
            let v = ui::fmt_duration(logged + live, true);
            match est { Some(e) => format!("{v} / {e}"), None => v }
        } else {
            let v = super::duration(logged);
            match est { Some(e) => format!("{v} / {e}"), None => v }
        }
    };
    let over = estimate.is_some_and(|m| logged > m * 60);

    let start = move || {
        let (tid, ttitle) = (id.get_value(), title.get_value());
        let switched = shell.with_untracked(|v| v["running"]["task"]["title"].as_str().map(str::to_string));
        let board = shell.with_untracked(|v| v["running"]["task"]["boardId"].clone());
        shell.update(|v| {
            if v.is_object() {
                v["running"] = json!({ "startedAt": js_sys::Date::new_0().to_iso_string().as_string(), "task": { "id": tid, "title": ttitle, "boardId": board } });
            }
        });
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{tid}/timer/start"), &json!({})).await {
                Ok(_) => match switched {
                    Some(prev) if prev != ttitle => t.info(format!("Switched timer from “{prev}” to “{ttitle}”")),
                    _ => t.info(format!("Timer started on “{ttitle}”")),
                },
                Err(e) if e.signed_out() => {}
                Err(e) => { mobile_shell::timer_changed(); t.error(if e.error.is_empty() { "Couldn't start the timer".into() } else { e.error }) }
            }
            ctx.refresh.run(());
        });
    };
    let stop = move || {
        shell.update(|v| if v.is_object() { v["running"] = Value::Null });
        spawn_local(async move {
            match api::post::<Value, _>("/api/timer/stop", &json!({})).await {
                Ok(_) => t.success("Timer stopped"),
                Err(e) if e.signed_out() => {}
                Err(e) => { mobile_shell::timer_changed(); t.error(e.error) }
            }
            ctx.refresh.run(());
        });
    };
    let people = use_context::<BoardUsers>().map(|u| u.0).unwrap_or_else(|| Signal::derive(Vec::new));
    // Assign to anyone on the board (None: unassign); kept locally until the board reloads.
    let assign_to = move |who: Option<(String, String)>| {
        let before = assignee.get_untracked();
        assignee.set(who.clone());
        let tid = id.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{tid}"), &json!({ "assigneeId": who.map(|w| w.0) })).await {
                Ok(_) => ctx.refresh.run(()),
                Err(e) if e.signed_out() => {}
                Err(e) => { assignee.try_set(before); t.error(if e.error.is_empty() { "Couldn't assign the task".into() } else { e.error }) }
            }
        });
    };
    let assign_me = move |then_start: bool| {
        let (Some(uid), Some(name)) = (my_id(), my_name()) else { return };
        let before = assignee.get_untracked();
        assignee.set(Some((uid.clone(), name)));
        let tid = id.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{tid}"), &json!({ "assigneeId": uid })).await {
                Ok(_) => if then_start { start() } else { ctx.refresh.run(()) },
                Err(e) if e.signed_out() => {}
                Err(e) => { assignee.try_set(before); t.error(if e.error.is_empty() { "Couldn't assign the task".into() } else { e.error }) }
            }
        });
    };
    let set_priority = move |p: &'static str| {
        let before = priority.get_untracked();
        if before == p { return; }
        priority.set(p.to_string());
        let tid = id.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{tid}"), &json!({ "priority": p })).await {
                Ok(_) => ctx.refresh.run(()),
                Err(e) if e.signed_out() => {}
                Err(e) => { priority.try_set(before); t.error(if e.error.is_empty() { "Couldn't change the priority".into() } else { e.error }) }
            }
        });
    };

    // Drag and drop (pointer: fine only — touch uses the "…" menu's Move to).
    let drag_id = task.id.clone();
    let drop_id = task.id.clone();
    let drop_col = column.clone();
    let on_drop = move |ev: web_sys::DragEvent| {
        ev.prevent_default();
        ev.stop_propagation();
        if let Some(x) = dragging.get_untracked().filter(|x| *x != drop_id) {
            dragging.set(None);
            crate::flip::dropped_at(&x, ev.client_x(), ev.client_y());
            move_task(x, drop_col.clone(), before);
        }
    };
    let selected = move || open_id.is_some_and(|o| o.get().as_deref() == Some(id.get_value().as_str()));
    let is_dragged = move || dragging.get().as_deref() == Some(id.get_value().as_str());

    // Rows.
    let labels: Vec<String> = task.labels.as_deref().unwrap_or("").split(',').map(|l| l.trim().trim_start_matches('#').to_string()).filter(|l| !l.is_empty()).collect();
    let (shown, extra) = if labels.len() > 3 { (labels[..2].to_vec(), labels.len() - 2) } else { (labels.clone(), 0) };
    let blocked = task.status_note.clone().filter(|n| !n.trim().is_empty());
    let reason = blocked.clone().filter(|n| !n.trim().eq_ignore_ascii_case("blocked"));
    let due = task.due_date.as_deref().map(|d| due_state(&ui::utc(d), done));
    let start_date = task.start_date.as_deref().map(|d| ui::d_mmm(&ui::utc(d)));
    let check = (task.checklist_total > 0).then_some((task.checklist_done, task.checklist_total));
    let comments = task.comments;
    let described = task.has_description;
    let photo = task.assignee_photo.clone();

    // Menus: one open at a time per card.
    let menu = RwSignal::new(None::<(&'static str, String)>); // ("card" | "priority", style)
    // Delete asks first when the task has logged time (its hours leave Finance), as in the task modal.
    let confirm_delete = RwSignal::new(false);
    let card_trigger = NodeRef::<leptos::html::Button>::new();
    let prio_trigger = NodeRef::<leptos::html::Button>::new();
    let close_menu = move |back: &'static str| {
        menu.set(None);
        let el: Option<web_sys::HtmlElement> = if back == "card" { card_trigger.get_untracked().map(|e| e.into()) } else { prio_trigger.get_untracked().map(|e| e.into()) };
        focus_el(&el);
    };
    // Escape closes an open menu from anywhere; opening one moves focus to its current (or first) item.
    let esc = window_event_listener(leptos::ev::keydown, move |e| {
        if e.key() == "Escape" {
            if let Some((which, _)) = menu.get_untracked() { e.stop_propagation(); close_menu(which); }
        }
    });
    on_cleanup(move || esc.remove());
    let menu_dom_id = format!("menu-{}", task.id);
    let focus_sel = StoredValue::new(format!("#{menu_dom_id} [autofocus], #{menu_dom_id} [role^=menuitem]:not([aria-disabled=true])"));
    let focus_first = move || {
        let sel = focus_sel.get_value();
        set_timeout(move || {
            if let Some(el) = document().query_selector(&sel).ok().flatten().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) { let _ = el.focus(); }
        }, std::time::Duration::from_millis(0));
    };
    let focus_first2 = focus_first;
    let open_card_menu = move |_| {
        if menu.with_untracked(|m| m.as_ref().is_some_and(|m| m.0 == "card")) { menu.set(None); return; }
        if let Some(b) = card_trigger.get_untracked() {
            let rows = 5 + ctx.columns.with_value(|c| c.len());
            menu.set(Some(("card", place_menu(&b, 240.0, rows as f64 * if coarse() { 44.0 } else { 36.0 } + 70.0))));
            focus_first();
        }
    };
    let open_prio_menu = move |_| {
        if menu.with_untracked(|m| m.as_ref().is_some_and(|m| m.0 == "priority")) { menu.set(None); return; }
        if let Some(b) = prio_trigger.get_untracked() { menu.set(Some(("priority", place_menu(&b, 200.0, if coarse() { 220.0 } else { 190.0 })))); focus_first2(); }
    };

    let summary = {
        let mut s = vec![];
        if blocked.is_some() { s.push(format!("Blocked: {}", blocked.clone().unwrap_or_default())); }
        s.push(format!("{} priority", level(&task.priority).0));
        if let Some((st, l)) = &due { s.push(match st { Due::Overdue => format!("Overdue, was due {l}"), Due::Done => format!("Was due {l}"), _ => format!("Due {l}") }); }
        match &task.assignee { Some(a) => s.push(format!("Assigned to {a}")), None => s.push("Unassigned".into()) }
        if let Some((d, n)) = check { s.push(format!("{d} of {n} checklist items done")); }
        if !labels.is_empty() { s.push(format!("Labels: {}", labels.join(", "))); }
        if described { s.push("has a description".into()); }
        if comments > 0 { s.push(format!("{comments} comments")); }
        s.join(". ")
    };
    let sum_id = format!("sum-{}", task.id);

    view! {
        <li data-flip=task.id.clone() data-task-id=task.id.clone()
            draggable=can_edit.then_some("true")
            on:dragstart=move |ev: web_sys::DragEvent| {
                if let Some(dt) = ev.data_transfer() { let _ = dt.set_data("text/plain", &drag_id); }
                if let Some(el) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) { crate::flip::grab(&el, ev.client_x(), ev.client_y()); }
                dragging.set(Some(drag_id.clone()));
            }
            on:dragend=move |_| dragging.set(None)
            on:dragover=move |ev: web_sys::DragEvent| if can_edit { ev.prevent_default(); }
            on:drop=on_drop
            class=move || format!(
                "group/card relative list-none rounded-lg p-3 flex flex-col gap-2 select-none has-[.card-open:focus-visible]:ring-2 has-[.card-open:focus-visible]:ring-brand-text {} {}",
                if selected() { "bg-card-selected" } else if menu.with(|m| m.is_some()) { "bg-card-hover" } else { "bg-card hover:bg-card-hover" },
                if is_dragged() { "opacity-40" } else { "" })>
            <span id=sum_id.clone() class="sr-only">{summary}</span>
            // 1. Title: a real button stretched over the card, so the whole card opens the task.
            <h3 class="pr-7 text-[15px] leading-[1.5] font-semibold text-fg line-clamp-2 break-words">
                <button type="button" class="card-open text-left outline-none cursor-pointer after:absolute after:inset-0 after:rounded-lg"
                    aria-describedby=sum_id aria-current=move || selected().then_some("true")
                    on:click=move |_| if let Some(o) = open { o.0.run(id.get_value()) }>
                    {task.title.clone()}
                </button>
            </h3>
            // "…" card menu.
            <button type="button" node_ref=card_trigger aria-haspopup="menu" aria-expanded=move || menu.with(|m| m.as_ref().is_some_and(|m| m.0 == "card")).to_string()
                aria-label=format!("Actions for {}", task.title)
                on:click=open_card_menu
                class=move || format!("absolute top-2 right-2 z-10 size-7 hit-44 grid place-items-center rounded-full text-subtle hover:bg-hover hover:text-fg focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-brand-text outline-none pointer-coarse:opacity-100 {}",
                    if menu.with(|m| m.as_ref().is_some_and(|m| m.0 == "card")) { "opacity-100 bg-hover text-fg" } else { "opacity-0 group-hover/card:opacity-100 group-focus-within/card:opacity-100" })>
                <Svg html=ui::fill(fill::DOTS, "size-4") />
            </button>
            // 2. Labels.
            {(!shown.is_empty()).then(|| view! {
                <div class="flex items-center gap-2 min-w-0 overflow-hidden">
                    {shown.iter().map(|l| view! { <span class="h-[22px] inline-flex items-center px-2 rounded-full bg-well text-[13px] leading-none text-muted max-w-[88px] truncate shrink-0" title=l.clone()>{l.clone()}</span> }).collect_view()}
                    {(extra > 0).then(|| view! { <span class="text-[13px] font-medium text-subtle shrink-0">{format!("+{extra}")}</span> })}
                </div>
            })}
            // 3. Status: Blocked, then the due chip.
            {(blocked.is_some() || due.as_ref().is_some_and(|d| d.0 != Due::Neutral && d.0 != Due::Done)).then(|| view! {
                <div class="flex flex-wrap items-center gap-2">
                    {blocked.is_some().then(|| view! {
                        <span class="h-[22px] inline-flex items-center gap-1 px-1.5 rounded-full bg-well text-[13px] leading-none text-fg">
                            <Svg html=blocked_icon("size-3.5 text-delayed") />"Blocked"
                        </span>
                    })}
                    {due.clone().filter(|d| d.0 == Due::Soon || d.0 == Due::Overdue).map(|(st, l)| view! {
                        <span class=if st == Due::Soon { "h-[22px] inline-flex items-center gap-1 px-1.5 rounded-full bg-well text-[13px] leading-none font-medium text-warning" } else { "h-[22px] inline-flex items-center gap-1 px-1.5 rounded-full bg-well text-[13px] leading-none font-medium text-fg" }
                            title=if st == Due::Overdue { format!("Overdue · was due {l}") } else { format!("Due {l}") }>
                            {if st == Due::Soon { view! { <Svg html=ui::fill(fill::CLOCK, "size-3.5") /> }.into_any() } else { view! { <Svg html=alert_circle("size-3.5 text-delayed") /> }.into_any() }}
                            {l.clone()}
                        </span>
                    })}
                </div>
            })}
            // 4. Meta: description, checklist, date (due when it isn't urgent, else the start date), comments.
            {
                let date = due.clone().filter(|d| d.0 == Due::Neutral || d.0 == Due::Done).map(|(st, l)| (st, l, true)).or(start_date.clone().map(|l| (Due::Neutral, l, false)));
                (described || check.is_some() || date.is_some() || comments > 0).then(|| view! {
                    <div class="flex flex-wrap items-center gap-x-4 gap-y-1 text-[13px] leading-[1.5] text-muted">
                        {described.then(|| view! {
                            <span class="inline-flex items-center" title="This task has a description"><Svg html=DESCRIPTION_ICON.to_string() /></span>
                        })}
                        {check.map(|(d, n)| view! {
                            <span class="inline-flex items-center gap-1" title=format!("{d} of {n} checklist items done")>
                                <Svg html=ui::fill(fill::SQUARE_CHECK, if d == n { "size-3.5 text-delivered" } else { "size-3.5 text-subtle" }) />{format!("{d}/{n}")}
                            </span>
                        })}
                        {date.map(|(st, l, is_due)| { let tip = if is_due { format!("Due {l}") } else { format!("Starts {l}") }; view! {
                            <span class="inline-flex items-center gap-1 font-medium" title=tip>
                                {if st == Due::Done { view! { <Svg html=ui::lucide_w(ui::lucide::CIRCLE_CHECK, "size-3.5 text-delivered", 2.5) /> }.into_any() } else { view! { <Svg html=ui::fill(fill::CALENDAR, "size-3.5 text-subtle") /> }.into_any() }}
                                {l}
                            </span>
                        }})}
                        {(comments > 0).then(|| view! {
                            <span class="inline-flex items-center gap-1" title=format!("{comments} comments")><Svg html=ui::fill(fill::MESSAGE, "size-3.5 text-subtle") />{comments}</span>
                        })}
                    </div>
                })
            }
            // 5. Bottom: priority | timer pill, avatar (or "Assign to me to track time").
            <div class="flex flex-wrap items-center justify-between gap-2 min-h-[25px]">
                {move || {
                    let (label, icon, tone) = level(&priority.get());
                    let inner = view! {
                        <Svg html=ui::lucide_w(icon, &format!("size-3.5 {tone}"), 2.5) />
                        <span>{label}</span>
                    };
                    if can_edit {
                        view! {
                            <button type="button" node_ref=prio_trigger aria-haspopup="menu"
                                aria-expanded=move || menu.with(|m| m.as_ref().is_some_and(|m| m.0 == "priority")).to_string()
                                aria-label=format!("Priority: {label}. Change priority")
                                on:click=open_prio_menu
                                class=move || format!("relative z-10 inline-flex items-center gap-1 text-[13px] leading-[1.5] rounded-md outline-none before:absolute before:-inset-x-1.5 before:-inset-y-[3px] before:rounded-md before:-z-10 hit-44 focus-visible:before:bg-well focus-visible:before:ring-2 focus-visible:before:ring-brand-text {}",
                                    if menu.with(|m| m.as_ref().is_some_and(|m| m.0 == "priority")) { "text-fg before:bg-well" } else { "text-muted hover:text-fg hover:before:bg-well" })>
                                {inner}
                            </button>
                        }.into_any()
                    } else {
                        view! { <span class="inline-flex items-center gap-1 text-[13px] leading-[1.5] text-muted" title=format!("{label} priority")>{inner}</span> }.into_any()
                    }
                }}
                {move || match assignee.get() {
                    None => can_edit.then(|| view! {
                        <button type="button" on:click=move |_| assign_me(true)
                            class="relative z-10 h-[25px] inline-flex items-center gap-1.5 pl-2 pr-2.5 rounded-full bg-well text-[13px] font-semibold text-brand-text hover:bg-hover hit-44 outline-none focus-visible:ring-2 focus-visible:ring-brand-text">
                            <Svg html=ui::lucide(USER, "size-3.5") />"Assign to me to track time"
                        </button>
                    }).into_any(),
                    Some((_, name)) => {
                        let first = name.split_whitespace().next().unwrap_or(&name).to_string();
                        let tip = format!("Only {name} can track time on this task");
                        let tip2 = tip.clone();
                        view! {
                            <div class="ml-auto flex items-center gap-2">
                                <div class=move || format!("group/pill relative z-10 h-[25px] inline-flex items-center gap-2 pl-1.5 pr-0.5 rounded-full {}", if running.get() { "bg-card-selected" } else { "bg-surface-2" })>
                                    <span class="inline-flex items-center gap-1 text-[13px] leading-none tabular-nums">
                                        <Svg html=ui::fill(fill::CLOCK, "size-3.5 text-subtle") />
                                        <span class=move || if over && !running.get() { "text-warning" } else { "text-[#d9d9d9]" }>{pill_text}</span>
                                    </span>
                                    {move || if is_mine() {
                                        if running.get() {
                                            view! {
                                                <button type="button" aria-label=format!("Stop timer on {}", title.get_value()) on:click=move |_| stop()
                                                    class="size-[21px] hit-44 rounded-full bg-brand hover:bg-brand-600 grid place-items-center outline-none focus-visible:ring-2 focus-visible:ring-brand-text focus-visible:ring-offset-1 focus-visible:ring-offset-card"
                                                    inner_html=STOP_FILL></button>
                                            }.into_any()
                                        } else {
                                            view! {
                                                <button type="button" aria-label=format!("Start timer on {}", title.get_value()) on:click=move |_| start()
                                                    class="size-[21px] hit-44 rounded-full bg-brand hover:bg-brand-600 text-white grid place-items-center outline-none focus-visible:ring-2 focus-visible:ring-brand-text focus-visible:ring-offset-1 focus-visible:ring-offset-card"
                                                    inner_html=PLAY_FILL></button>
                                            }.into_any()
                                        }
                                    } else {
                                        let tip = tip.clone();
                                        view! {
                                            <button type="button" aria-disabled="true" aria-label=format!("Start timer on {}. {tip}", title.get_value())
                                                class="size-[21px] hit-44 rounded-full bg-[#383838] text-subtle grid place-items-center cursor-not-allowed outline-none focus-visible:ring-2 focus-visible:ring-brand-text"
                                                inner_html=PLAY_FILL></button>
                                            <span role="tooltip" class="hidden group-hover/pill:block group-focus-within/pill:block absolute bottom-full right-0 mb-1.5 w-max max-w-[220px] rounded-lg bg-ink px-2.5 py-1.5 text-[13px] leading-[1.4] text-fg shadow-lg pointer-events-none">{tip.clone()}</span>
                                        }.into_any()
                                    }}
                                </div>
                                <span title=if is_mine() { name.clone() } else { tip2.clone() } class="shrink-0 inline-flex" aria-hidden="true"><Avatar name=name.clone() size=24 photo=photo.clone() /></span>
                                <span class="sr-only">{format!("Assigned to {first}")}</span>
                            </div>
                        }.into_any()
                    }
                }}
            </div>
            // 6. Why it's blocked.
            {reason.map(|r| view! { <p class="text-[13px] leading-[1.5] text-muted line-clamp-2 break-words">{r}</p> })}

            // Menus (fixed, so the lane's scroll doesn't clip them).
            {move || menu.get().map(|(which, style)| {
                let backdrop = view! { <div class="fixed inset-0 z-[55]" on:click=move |e| { e.stop_propagation(); menu.set(None); }></div> };
                if which == "assign" {
                    let cur = assignee.get_untracked().map(|a| a.0);
                    let list = people.get_untracked();
                    view! {
                        {backdrop}
                        <div role="menu" id=menu_dom_id.clone() aria-label="Assign to" style=style class=format!("{MENU} max-h-[min(360px,70vh)] overflow-y-auto") tabindex="-1"
                            on:keydown=move |e| menu_keys(&e, move || close_menu("card"))>
                            <p class="px-2.5 pt-1 pb-1.5 text-xs font-semibold text-faint">"Assign to"</p>
                            <button type="button" role="menuitemradio" aria-checked=cur.is_none().to_string() class=ROW autofocus=cur.is_none()
                                on:click=move |_| { assign_to(None); close_menu("card"); }>
                                <Svg html=ui::lucide(ui::lucide::USER_PLUS, "size-4 text-subtle") /><span class="flex-1">"Unassigned"</span>
                            </button>
                            {list.into_iter().map(|u| {
                                let on = cur.as_deref() == Some(u.id.as_str());
                                let (uid, name) = (u.id.clone(), u.name.clone());
                                view! {
                                    <button type="button" role="menuitemradio" aria-checked=on.to_string() class=ROW autofocus=on
                                        on:click=move |_| { assign_to(Some((uid.clone(), name.clone()))); close_menu("card"); }>
                                        <Avatar name=u.name.clone() size=20 photo=None />
                                        <span class="flex-1 truncate">{u.name.clone()}</span>
                                        {on.then(|| view! { <Svg html=ui::lucide_w(ui::lucide::CHECK, "size-4 text-brand-text", 2.5) /> })}
                                    </button>
                                }
                            }).collect_view()}
                        </div>
                    }.into_any()
                } else if which == "priority" {
                    view! {
                        {backdrop}
                        <div role="menu" id=menu_dom_id.clone() aria-label="Priority" style=style class=MENU tabindex="-1"
                            on:keydown=move |e| menu_keys(&e, move || close_menu("priority"))>
                            <p class="px-2.5 pt-1 pb-1.5 text-xs font-semibold text-faint">"Priority"</p>
                            {LEVELS.iter().map(|p| {
                                let p: &'static str = p;
                                let (label, icon, tone) = level(p);
                                let on = priority.get_untracked() == p;
                                view! {
                                    <button type="button" role="menuitemradio" aria-checked=on.to_string() class=ROW autofocus=on
                                        on:click=move |_| { set_priority(p); close_menu("priority"); }>
                                        <Svg html=ui::lucide_w(icon, &format!("size-4 {tone}"), 2.5) />
                                        <span class="flex-1">{label}</span>
                                        {on.then(|| view! { <Svg html=ui::lucide_w(ui::lucide::CHECK, "size-4 text-brand-text", 2.5) /> })}
                                    </button>
                                }
                            }).collect_view()}
                        </div>
                    }.into_any()
                } else {
                    let cols = ctx.columns.get_value();
                    let here = column.clone();
                    let mine = is_mine();
                    let has_assignee = assignee.with_untracked(|a| a.clone());
                    view! {
                        {backdrop}
                        <div role="menu" id=menu_dom_id.clone() aria-label=format!("Actions for {}", title.get_value()) style=style class=MENU tabindex="-1"
                            on:keydown=move |e| menu_keys(&e, move || close_menu("card"))>
                            <button type="button" role="menuitem" autofocus class=ROW
                                on:click=move |_| { menu.set(None); if let Some(o) = open { o.0.run(id.get_value()) } }>
                                <Svg html=filled(OPEN_FILL, "size-4 text-subtle") /><span class="flex-1">"Open task"</span>
                                <span class="text-xs text-faint">"Enter"</span>
                            </button>
                            {if mine {
                                if running.get_untracked() {
                                    view! { <button type="button" role="menuitem" class=ROW on:click=move |_| { close_menu("card"); stop() }>
                                        <Svg html=ui::lucide(ui::lucide::SQUARE, "size-4 text-subtle fill-current") /><span class="flex-1">"Stop timer"</span></button> }.into_any()
                                } else {
                                    view! { <button type="button" role="menuitem" class=ROW on:click=move |_| { close_menu("card"); start() }>
                                        <Svg html=ui::lucide(ui::lucide::PLAY, "size-4 text-subtle fill-current") /><span class="flex-1">"Start timer"</span></button> }.into_any()
                                }
                            } else if let Some((_, n)) = has_assignee.clone() {
                                view! { <div role="menuitem" aria-disabled="true" class=ROW>
                                    <Svg html=ui::lucide(ui::lucide::PLAY, "size-4 fill-current") /><span class="flex-1">"Start timer"</span>
                                    <span class="text-xs truncate max-w-[96px]">{format!("{} only", n.split_whitespace().next().unwrap_or(&n))}</span></div> }.into_any()
                            } else if can_edit {
                                view! { <button type="button" role="menuitem" class=ROW on:click=move |_| { close_menu("card"); assign_me(true) }>
                                    <Svg html=ui::lucide(ui::lucide::PLAY, "size-4 text-subtle fill-current") /><span class="flex-1">"Assign to me and start timer"</span></button> }.into_any()
                            } else { ().into_any() }}
                            {(can_edit && !mine).then(|| view! {
                                <button type="button" role="menuitem" class=ROW on:click=move |_| { close_menu("card"); assign_me(false) }>
                                    <Svg html=filled(USER_FILL, "size-4 text-subtle") /><span class="flex-1">"Assign to me"</span>
                                </button>
                            })}
                            {can_edit.then(|| view! {
                                <button type="button" role="menuitem" aria-haspopup="menu" class=ROW on:click=move |_| {
                                    // Same place as the card menu, now listing the board's people.
                                    let style = menu.with_untracked(|m| m.as_ref().map(|m| m.1.clone())).unwrap_or_default();
                                    menu.set(Some(("assign", style)));
                                    focus_first();
                                }>
                                    <Svg html=ui::lucide(ui::lucide::USERS, "size-4 text-subtle") /><span class="flex-1">"Assign to…"</span>
                                    <Svg html=ui::lucide(ui::lucide::CHEVRON_RIGHT, "size-4 text-faint") />
                                </button>
                            })}
                            {can_edit.then(|| {
                                let here2 = here.clone();
                                let here3 = here.clone();
                                view! {
                                    <p class="px-2.5 pt-3 pb-1.5 text-xs font-semibold text-faint">"Move to"</p>
                                    {cols.into_iter().zip(ctx.colors.get_value().into_iter().chain(std::iter::repeat(String::from("#CCCCCC")))).map(|((cid, cname), color)| {
                                        let on = cid == here;
                                        let cname2 = cname.clone();
                                        view! {
                                            <button type="button" role="menuitemradio" aria-checked=on.to_string() aria-disabled=on.then_some("true") class=ROW
                                                on:click=move |_| { if on { return; } menu.set(None); ctx.place.run((id.get_value(), cid.clone(), false)); }>
                                                <span class="size-2 mx-1 rounded-full shrink-0" aria-hidden="true" style:background=color></span>
                                                <span class="flex-1 truncate">{cname2}</span>
                                                {on.then(|| view! {
                                                    <span class="text-xs text-faint">"Already here"</span>
                                                    <span class="size-4 rounded-full bg-brand grid place-items-center text-white" aria-hidden="true"><Svg html=ui::lucide_w(ui::lucide::CHECK, "size-2.5", 3.5) /></span>
                                                })}
                                            </button>
                                        }
                                    }).collect_view()}
                                    <div class="h-2" aria-hidden="true"></div>
                                    <button type="button" role="menuitem" class=ROW on:click=move |_| { menu.set(None); ctx.place.run((id.get_value(), here2.clone(), true)); }>
                                        <Svg html=ui::lucide(ARROW_UP, "size-4 text-subtle") /><span class="flex-1">"Move to top"</span>
                                    </button>
                                    <button type="button" role="menuitem" class=ROW on:click=move |_| { menu.set(None); ctx.place.run((id.get_value(), here3.clone(), false)); }>
                                        <Svg html=ui::lucide(ARROW_DOWN, "size-4 text-subtle") /><span class="flex-1">"Move to bottom"</span>
                                    </button>
                                    <div class="h-2" aria-hidden="true"></div>
                                    <button type="button" role="menuitem" class=ROW on:click=move |_| { menu.set(None); if let Some(a) = actions { a.archive.run((id.get_value(), title.get_value())) } }>
                                        <Svg html=ui::fill(fill::ARCHIVE, "size-4 text-subtle") /><span class="flex-1">"Archive task"</span>
                                    </button>
                                    <button type="button" role="menuitem" class=ROW.replace(" text-fg ", " text-delayed ") on:click=move |_| {
                                        menu.set(None);
                                        if logged >= 60 { confirm_delete.set(true); return; }
                                        if let Some(a) = actions { a.delete.run((id.get_value(), title.get_value())) }
                                    }>
                                        <Svg html=ui::fill(fill::TRASH, "size-4") /><span class="flex-1">"Delete task"</span>
                                    </button>
                                }
                            })}
                        </div>
                    }.into_any()
                }
            })}
            {move || confirm_delete.get().then(|| {
                let did = crate::ui::dialog_focus(Some(Callback::new(move |_| confirm_delete.set(false))));
                view! {
                    <div class="fixed inset-0 z-[90] bg-black/60 grid place-items-center p-4 cursor-default" on:mousedown=move |ev| if ev.target() == ev.current_target() { confirm_delete.set(false) }
                        on:click=move |ev| ev.stop_propagation()>
                        <div role="alertdialog" id=did tabindex="-1" aria-modal="true" aria-labelledby="card-del-title" aria-describedby="card-del-body" class="w-full max-w-md rounded-2xl bg-surface-2 p-6 shadow-2xl">
                            <h2 id="card-del-title" class="font-semibold text-xl leading-[1.3]">{format!("Delete “{}”?", title.get_value())}</h2>
                            <p id="card-del-body" class="mt-3 text-sm leading-[1.5] text-muted">
                                {format!("{} of logged time will be removed from Finance and from timesheets. Archive it instead to hide it from the board and keep its hours.", ui::fmt_duration(logged, false))}
                            </p>
                            <div class="mt-6 flex flex-wrap justify-end gap-2">
                                <button type="button" class="btn-ghost btn-sm" on:click=move |_| confirm_delete.set(false)>"Cancel"</button>
                                <button type="button" class="btn-secondary btn-sm" on:click=move |_| { confirm_delete.set(false); if let Some(a) = actions { a.delete.run((id.get_value(), title.get_value())) } }>
                                    <Svg html=ui::fill(fill::TRASH, "size-4 text-delayed") />"Delete task"
                                </button>
                                <button type="button" class="btn-primary btn-sm" autofocus on:click=move |_| { confirm_delete.set(false); if let Some(a) = actions { a.archive.run((id.get_value(), title.get_value())) } }>"Archive instead"</button>
                            </div>
                        </div>
                    </div>
                }
            })}
        </li>
    }
}

/// Filled "text" sheet shown in the meta row when the task has a description.
const DESCRIPTION_ICON: &str = r#"<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false" class="size-3.5 text-subtle"><path fill-rule="evenodd" d="M4 1.5h8A1.5 1.5 0 0 1 13.5 3v10a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 13V3A1.5 1.5 0 0 1 4 1.5ZM5 4.75h6V6H5V4.75Zm0 2.75h6v1.25H5V7.5Zm0 2.75h4v1.25H5v-1.25Z"/></svg>"#;

/// Filled 16px icons for the card menu.
const OPEN_FILL: &str = "M3.5 2h9A1.5 1.5 0 0 1 14 3.5v9a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 12.5v-9A1.5 1.5 0 0 1 3.5 2ZM5 5v1.25h6V5H5Zm0 2.5v1.25h6V7.5H5Zm0 2.5v1.25h4V10H5Z";
const USER_FILL: &str = "M8 8a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm-5.5 5.25C2.5 10.9 4.96 9.5 8 9.5s5.5 1.4 5.5 3.75c0 .41-.34.75-.75.75h-9.5a.75.75 0 0 1-.75-.75Z";
fn filled(d: &str, class: &str) -> String {
    format!(r#"<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false" class="{class}"><path fill-rule="evenodd" d="{d}"/></svg>"#)
}
