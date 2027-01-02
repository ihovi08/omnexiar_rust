//! The task drawer (src/components/boards/TaskDrawer.tsx), its Comments / Activity / Files panel
//! (TaskComments.tsx, ActivityLog.tsx) and the timer button (TimerButton.tsx). Same markup and classes.
use crate::fill;
use crate::ui::{self, focus_now, lucide, lucide_w, toasts, Svg};
use crate::{api, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::{json, Value};

const PRIORITIES: [&str; 4] = ["LOW", "MEDIUM", "HIGH", "URGENT"];
/// Eye with a slash, for "Hide from client".
const EYE_OFF: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false" class="size-4 text-subtle shrink-0"><path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49"/><path d="M14.084 14.158a3 3 0 0 1-4.242-4.242"/><path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143"/><path d="m2 2 20 20"/></svg>"#;
/// Lucide "link".
const LINK_ICON: &str = r#"<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>"#;

fn initials(name: &str) -> String { name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase() }
/// Same icon and colour as the priority control on board cards.
fn priority_icon(p: &str) -> (&'static str, &'static str) {
    match p {
        "URGENT" => (r#"<path d="M4 22V4a1 1 0 0 1 .4-.8A6 6 0 0 1 8 2c3 0 5 2 7.333 2q2 0 3.067-.8A1 1 0 0 1 20 4v10a1 1 0 0 1-.4.8A6 6 0 0 1 16 16c-3 0-5-2-8-2a6 6 0 0 0-4 1.528"/>"#, "text-delayed"),
        "HIGH" => (r#"<path d="m17 11-5-5-5 5"/><path d="m17 18-5-5-5 5"/>"#, "text-warning"),
        "MEDIUM" => (r#"<line x1="5" x2="19" y1="9" y2="9"/><line x1="5" x2="19" y1="15" y2="15"/>"#, "text-brand-text"),
        _ => (ui::lucide::CHEVRON_DOWN, "text-subtle"),
    }
}
/// The filled Blocked triangle (same as on board cards).
const BLOCKED_ICON: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" focusable="false" class="size-4 text-delayed"><path fill-rule="evenodd" d="M10.27 3.5a2 2 0 0 1 3.46 0l8.2 14.2a2 2 0 0 1-1.73 3H3.8a2 2 0 0 1-1.73-3l8.2-14.2ZM11 9h2v5h-2V9Zm0 7h2v2h-2v-2Z"/></svg>"#;
const REACTIONS: [&str; 6] = ["👍", "👀", "🎉", "✅", "❤️", "😄"];

#[derive(Clone, Deserialize, PartialEq)]
pub struct User {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    id: String,
    title: String,
    description: Option<String>,
    column_id: String,
    column_name: String,
    created_by: String,
    priority: String,
    assignee_id: Option<String>,
    due_date: Option<String>,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    board_id: String,
    estimate_minutes: Option<i64>,
    labels: Option<String>,
    status_note: Option<String>,
    #[serde(default)]
    blocked_by: Option<String>,
    #[serde(default)]
    blocked_at: Option<String>,
    client_hidden: bool,
    archived_at: Option<String>,
    shared_with: Option<String>,
    can_edit: bool,
    checklist: Vec<Check>,
    comments: Vec<Comment>,
    time_entries: Vec<Entry>,
    activity: Vec<Activity>,
    fields: Vec<Field>,
    columns: Vec<Col>,
    running_since: Option<String>,
    me: String,
}
#[derive(Clone, Deserialize)]
struct Check {
    id: String,
    text: String,
    done: bool,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    id: String,
    #[serde(default)]
    author_id: String,
    author: String,
    #[serde(default)]
    author_photo: Option<String>,
    author_role: String,
    body: String,
    created_at: String,
    internal: bool,
    parent_id: Option<String>,
    resolved_at: Option<String>,
    #[serde(default)]
    edited_at: Option<String>,
    reactions: Vec<Reaction>,
    attachments: Vec<File>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reaction {
    user_id: String,
    emoji: String,
}
#[derive(Clone, Deserialize)]
struct File {
    id: String,
    name: String,
    mime: String,
    kind: String,
    size: i64,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    user: String,
    started_at: String,
    ended_at: Option<String>,
    duration_sec: i64,
    source: String,
}
#[derive(Clone, Deserialize)]
struct Activity {
    id: String,
    actor: String,
    kind: String,
    #[serde(rename = "type")]
    kind_of: String,
    data: Option<Value>,
    at: String,
}
#[derive(Clone, Deserialize)]
struct Field {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    options: Vec<String>,
    value: String,
}
#[derive(Clone, Deserialize)]
struct Col {
    id: String,
    name: String,
    #[serde(default)]
    color: String,
}

fn cap(p: &str) -> String {
    let l = p.to_lowercase();
    let mut c = l.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
fn est_label(mins: i64) -> String { ui::fmt_duration(mins * 60, false).replace(" 00m", "") }

/// Start or stop my timer on a task (TimerButton, size "md").
#[component]
pub fn TimerButton(
    task_id: String,
    running: bool,
    changed: Callback<()>,
    /// Figma "Up next" row variant: a 28px disc inside the 44px target.
    #[prop(optional)] row: bool,
    /// Someone else's task: only its assignee can track time on it.
    #[prop(optional)] locked: bool,
    /// A filled brand disc when idle (the task modal), so the usable button stands out from its row.
    #[prop(optional)] solid: bool,
) -> impl IntoView {
    let pending = RwSignal::new(false);
    let t = toasts();
    let click = move |_| {
        if locked { return; }
        pending.set(true);
        let task_id = task_id.clone();
        spawn_local(async move {
            let r = if running {
                api::post::<Value, _>("/api/timer/stop", &json!({})).await
            } else {
                api::post::<Value, _>(&format!("/api/tasks/{task_id}/timer/start"), &json!({})).await
            };
            match r {
                Ok(v) => {
                    if running { t.success(v["ok"].as_str().unwrap_or("Timer stopped").to_string()) } else { t.info("Timer started") }
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
            pending.try_set(false);
            changed.run(());
        });
    };
    let label = if locked { "Only the assignee can track time on this task" } else if running { "Stop timer" } else { "Start timer" };
    if locked {
        return view! {
            <button type="button" aria-disabled="true" title=label aria-label=label
                class=if row { "rounded-full grid place-items-center shrink-0 size-11 -m-2 cursor-not-allowed" } else { "rounded-full grid place-items-center shrink-0 size-11 cursor-not-allowed" }>
                <span class=format!("rounded-full grid place-items-center bg-[#383838] text-subtle {}", if row { "size-7" } else { "size-11" })>
                    <Svg html=lucide(lucide::PLAY, if row { "size-3 fill-current ml-0.5" } else { "size-4 fill-current ml-0.5" }) />
                </span>
            </button>
        }.into_any();
    }
    view! {
        <button on:click=click disabled=pending title=label aria-label=label aria-pressed=running.to_string()
            class=if row { "group/timer rounded-full grid place-items-center shrink-0 size-11 -m-2" } else { "group/timer rounded-full grid place-items-center shrink-0 size-11" }>
            <span class=format!("rounded-full grid place-items-center transition {} {}", if row { "size-7" } else { "size-11" }, if running {
                "bg-brand text-white shadow-brand"
            } else if solid {
                "bg-brand text-white group-hover/timer:bg-brand-600"
            } else {
                "bg-surface-2 text-muted group-hover/timer:bg-brand group-hover/timer:text-white"
            })>
                {if running {
                    view! { <Svg html=lucide(lucide::SQUARE, if row { "size-2.5 fill-current" } else { "size-3.5 fill-current" }) /> }
                } else {
                    view! { <Svg html=lucide(lucide::PLAY, if row { "size-3 fill-current ml-0.5" } else { "size-4 fill-current ml-0.5" }) /> }
                }}
            </span>
        </button>
    }.into_any()
}

/// Board-level actions the drawer hands back to the board (archive / restore / delete with Undo toasts).
/// The comments panel's state lives in the modal, so a reload after a save keeps the open tab, the draft and its files.
#[derive(Clone, Copy)]
struct PanelState {
    tab: RwSignal<&'static str>,
    newest: RwSignal<bool>,
    unresolved: RwSignal<bool>,
    mentions_only: RwSignal<bool>,
    text: RwSignal<String>,
    visible: RwSignal<bool>,
    reply_to: RwSignal<Option<(String, String)>>,
    pending: RwSignal<Vec<Pending>>,
    seq: RwSignal<u32>,
}
impl PanelState {
    fn new() -> Self {
        Self { tab: RwSignal::new("comments"), newest: RwSignal::new(false), unresolved: RwSignal::new(false), mentions_only: RwSignal::new(false),
            text: RwSignal::new(String::new()), visible: RwSignal::new(false), reply_to: RwSignal::new(None), pending: RwSignal::new(vec![]), seq: RwSignal::new(0) }
    }
}

/// What the reload would lose: the focused field (and unsaved text in it) and the scroll of each pane.
struct Snap { focus: Option<String>, value: Option<String>, sel: Option<(u32, u32)>, scroll: Vec<(&'static str, i32)> }
const PANES: [&str; 5] = ["task-scroll", "task-body", "tp-comments-panel", "tp-activity-panel", "tp-files-panel"];
fn snapshot(want_focus: Option<String>) -> Snap {
    use wasm_bindgen::JsCast;
    let doc = document();
    let scroll = PANES.iter().filter_map(|id| doc.get_element_by_id(id).map(|e| (*id, e.scroll_top()))).collect();
    let (mut focus, mut value, mut sel) = (None, None, None);
    if let Some(a) = doc.active_element().filter(|a| a.closest("aside[role=dialog]").ok().flatten().is_some() && !a.id().is_empty()) {
        focus = Some(a.id());
        if let Some(i) = a.dyn_ref::<web_sys::HtmlInputElement>() {
            if matches!(i.type_().as_str(), "text" | "number" | "search" | "") {
                value = Some(i.value());
                sel = i.selection_start().ok().flatten().zip(i.selection_end().ok().flatten());
            }
        } else if let Some(t) = a.dyn_ref::<web_sys::HtmlTextAreaElement>() {
            value = Some(t.value());
            sel = t.selection_start().ok().flatten().zip(t.selection_end().ok().flatten());
        }
    }
    if want_focus.is_some() { focus = want_focus; value = None; sel = None; }
    Snap { focus, value, sel, scroll }
}
fn restore(s: Snap) {
    use wasm_bindgen::JsCast;
    let doc = document();
    let scroll = move || for (id, top) in &s.scroll { if let Some(e) = doc.get_element_by_id(id) { e.set_scroll_top(*top); } };
    let Some(el) = s.focus.as_ref().and_then(|id| document().get_element_by_id(id)) else { scroll(); return };
    if let Some(h) = el.dyn_ref::<web_sys::HtmlElement>() { let _ = h.focus(); }
    // Focusing may scroll the field into view: the panes go back to where they were.
    scroll();
    // Text typed there and not saved yet stays (the field saves it when you leave it).
    if let Some(v) = s.value {
        if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
            if i.value() != v { i.set_value(&v); }
            if let Some((a, b)) = s.sel { let _ = i.set_selection_range(a, b); }
        } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
            if t.value() != v { t.set_value(&v); }
            if let Some((a, b)) = s.sel { let _ = t.set_selection_range(a, b); }
        }
    }
}

#[derive(Clone, Copy)]
pub struct TaskActions {
    pub archive: Callback<(String, String)>,
    pub unarchive: Callback<(String, String)>,
    pub delete: Callback<(String, String)>,
}

#[component]
pub fn TaskDrawer(
    task_id: String,
    users: Signal<Vec<User>>,
    /// False for view-only members and archived boards: fields lock, comments still work.
    board_editable: Signal<bool>,
    close: Callback<()>,
    /// Something changed: refresh the board behind the drawer.
    changed: Callback<()>,
    actions: TaskActions,
) -> impl IntoView {
    let t = toasts();
    let task = RwSignal::new(None::<Detail>);
    let missing = RwSignal::new(false);
    let saving = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let version = RwSignal::new(0u32);
    let more_open = RwSignal::new(false);
    let details_open = RwSignal::new(false);
    let est_err = RwSignal::new(false);
    let item = RwSignal::new(String::new());
    let panel = PanelState::new();
    let log_all = RwSignal::new(false);
    // A field to focus after the next reload (switching Blocked on moves you to its reason).
    let focus_next = StoredValue::new(None::<String>);
    let id = StoredValue::new(task_id.clone());
    let closing = StoredValue::new(false);

    // Answers can arrive after the drawer has closed: every write from async code uses try_*, which is a no-op then.
    let load = move || {
        spawn_local(async move {
            let Some(tid) = id.try_get_value() else { return };
            if closing.try_get_value().unwrap_or(true) {
                return;
            }
            match api::get::<Detail>(&format!("/api/tasks/{tid}")).await {
                Ok(d) => {
                    task.try_set(Some(d));
                }
                Err(e) if e.signed_out() => {}
                Err(_) => {
                    missing.try_set(true);
                }
            }
            version.try_update(|v| *v += 1);
        });
    };
    load();
    // Live: reload when the board changes, but never while you're typing in this drawer.
    let live_load = crate::live::debounced(move || crate::live::when_not_typing("aside[role=dialog]", move || load()));
    crate::live::on(move |name, _| if name == "board:changed" || name == "connect" { live_load() });

    // Every write reloads the task and the board; failures come back as a toast.
    let write = move |path: String, body: Value, mark_saved: bool| {
        saving.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&path, &body).await {
                Ok(_) => {
                    if mark_saved {
                        saved.try_set(true);
                        set_timeout(move || { saved.try_set(false); }, std::time::Duration::from_secs(2));
                    }
                    changed.run(());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(if e.error.is_empty() { "Couldn't save the task".into() } else { e.error }),
            }
            saving.try_set(false);
            load();
        });
    };
    let save = move |patch: Value| write(format!("/api/tasks/{}", id.get_value()), patch, true);

    let close_now = move || {
        closing.set_value(true);
        close.run(());
    };
    // Escape: first leaves the field you're typing in (blur saves it), then closes the drawer.
    let esc = window_event_listener(leptos::ev::keydown, move |e| {
        if e.key() != "Escape" {
            return;
        }
        // A confirm on top (Delete task?) takes this Escape itself.
        if document().query_selector("[role=alertdialog], [role=dialog][id^=dlg-]:not(aside)").ok().flatten().is_some() {
            return;
        }
        if more_open.get_untracked() {
            more_open.set(false);
            return;
        }
        if let Some(a) = document().active_element() {
            if a.matches("aside[role=dialog] input, aside[role=dialog] textarea, aside[role=dialog] select").unwrap_or(false) {
                if let Some(h) = wasm_bindgen::JsCast::dyn_ref::<web_sys::HtmlElement>(&a) {
                    let _ = h.blur();
                }
                // Some fields (date pickers) keep focus after blur(): then this Escape closes the modal.
                if document().active_element().as_ref() != Some(&a) { return; }
            }
        }
        close_now();
    });
    on_cleanup(move || esc.remove());

    // The running timer ticks every second.
    let now = RwSignal::new(js_sys::Date::now());
    if let Ok(h) = set_interval_with_handle(move || now.set(js_sys::Date::now()), std::time::Duration::from_secs(1)) {
        on_cleanup(move || h.clear());
    }

    // Focus moves into the modal when it opens and goes back to what had it when it closes.
    let dialog = NodeRef::<leptos::html::Aside>::new();
    let did = crate::ui::dialog_focus(None);
    let back_to = document().active_element();
    Effect::new(move |_| if let Some(d) = dialog.get() { let _ = d.focus(); });
    on_cleanup(move || if let Some(el) = back_to.as_ref().and_then(|e| wasm_bindgen::JsCast::dyn_ref::<web_sys::HtmlElement>(e)) { let _ = el.focus(); });
    let confirm_delete = RwSignal::new(None::<i64>);
    // "Move to board": the boards you can move it to, loaded when the list opens.
    let move_list = RwSignal::new(None::<Vec<(String, String, Option<String>)>>);
    let navigate = StoredValue::new_local(leptos_router::hooks::use_navigate());
    // On the board, opening another task swaps this modal for it.
    let open_task = use_context::<crate::board::OpenTask>();
    let duplicate = move || {
        more_open.set(false);
        let tid = id.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{tid}/duplicate"), &json!({})).await {
                Ok(v) => {
                    changed.run(());
                    t.success("Task duplicated");
                    // Open the copy.
                    if let (Some(nid), Some(bid)) = (v["id"].as_str(), v["boardId"].as_str()) {
                        match open_task {
                            Some(o) => o.0.run(nid.to_string()),
                            None => if let Some(nav) = navigate.try_get_value() { nav(&format!("/boards/{bid}?task={nid}"), Default::default()); },
                        }
                    }
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(if e.error.is_empty() { "Couldn't duplicate the task".into() } else { e.error }),
            }
        });
    };
    let open_move = move || {
        move_list.set(Some(vec![]));
        let tid = id.get_value();
        spawn_local(async move {
            if let Ok(v) = api::get::<Value>(&format!("/api/tasks/{tid}/move-targets")).await {
                let list = v["boards"].as_array().cloned().unwrap_or_default().iter()
                    .map(|b| (b["id"].as_str().unwrap_or_default().to_string(), b["name"].as_str().unwrap_or_default().to_string(), b["project"].as_str().map(str::to_string)))
                    .collect::<Vec<_>>();
                move_list.try_update(|m| if m.is_some() { *m = Some(list) });
            }
        });
    };
    let move_to = move |board: String, name: String| {
        more_open.set(false);
        move_list.set(None);
        let tid = id.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{tid}/move-board"), &json!({ "boardId": board })).await {
                Ok(_) => {
                    t.success(format!("Moved to {name}"));
                    changed.run(());
                    closing.set_value(true);
                    close.run(());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(if e.error.is_empty() { "Couldn't move the task".into() } else { e.error }),
            }
        });
    };
    let archived = move || task.with(|t| t.as_ref().is_some_and(|t| t.archived_at.is_some()));
    let read_only = Signal::derive(move || !board_editable.get() || archived() || task.with(|t| t.as_ref().is_some_and(|t| !t.can_edit)));

    view! {
        <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 md:p-8" on:click=move |_| close_now()>
            <aside tabindex="-1" id=did role="dialog" aria-modal="true" node_ref=dialog aria-label=move || task.with(|t| t.as_ref().map(|t| t.title.clone()).unwrap_or("Task".into()))
                class="w-full max-w-[1120px] h-full md:h-[calc(100dvh-64px)] md:max-h-[980px] bg-surface md:rounded-2xl shadow-2xl flex flex-col overflow-hidden outline-none"
                on:click=|e| e.stop_propagation()>
                <div class="shrink-0 pl-6 pr-3 h-14 flex items-center gap-1">
                    <span class="text-xs leading-[1.5] text-muted flex-1 truncate">
                        {move || task.with(|t| t.as_ref().map(|t| format!("{} · created by {}", t.column_name, t.created_by)).unwrap_or_default())}
                    </span>
                    <span class="text-xs leading-[1.5] text-muted mr-2" aria-live="polite">
                        {move || if saving.get() { "Saving…" } else if saved.get() { "Saved" } else { "" }}
                    </span>
                    {move || if archived() {
                        Some(view! { <span class="tag-neutral mr-2">"Archived"</span> })
                    } else if read_only.get() {
                        Some(view! { <span class="tag-neutral mr-2">"View only"</span> })
                    } else { None }}
                    <Show when=move || !read_only.get()>
                        <div class="relative">
                            <button class="size-11 grid place-items-center rounded-full text-fg hover:bg-surface-2" aria-label="More task actions" aria-haspopup="menu"
                                aria-expanded=move || more_open.get().to_string() on:click=move |_| { move_list.set(None); more_open.update(|v| *v = !*v) }>
                                <Svg html=ui::fill(fill::DOTS, "size-[18px]") />
                            </button>
                            <Show when=move || more_open.get()>
                                <div role="menu" aria-label="Task" class="absolute right-0 top-full mt-1 z-10 w-[240px] max-h-[min(420px,70vh)] overflow-y-auto rounded-xl bg-surface-2 p-1.5 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]">
                                  {move || match move_list.get() {
                                    Some(list) => view! {
                                        <button role="menuitem" class="w-full flex items-center gap-2 px-2.5 min-h-11 rounded text-left text-xs font-semibold text-muted hover:bg-line" on:click=move |_| move_list.set(None)>
                                            <Svg html=lucide(lucide::CHEVRON_LEFT, "size-4") />"Move to board"
                                        </button>
                                        {if list.is_empty() {
                                            view! { <p class="px-2.5 py-2 text-xs text-muted">"No other boards you can edit."</p> }.into_any()
                                        } else {
                                            list.into_iter().map(|(bid, name, project)| {
                                                let n2 = name.clone();
                                                view! {
                                                    <button role="menuitem" class="w-full flex flex-col justify-center px-2.5 min-h-11 rounded text-left text-xs leading-[1.4] text-fg hover:bg-line"
                                                        on:click=move |_| move_to(bid.clone(), n2.clone())>
                                                        <span class="truncate w-full">{name}</span>
                                                        {project.map(|p| view! { <span class="truncate w-full text-faint">{p}</span> })}
                                                    </button>
                                                }
                                            }).collect_view().into_any()
                                        }}
                                    }.into_any(),
                                    None => view! {
                                    <button role="menuitem" class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] text-fg hover:bg-line"
                                        on:click=move |_| {
                                            more_open.set(false);
                                            let board = task.with_untracked(|t| t.as_ref().map(|t| t.board_id.clone()).unwrap_or_default());
                                            let origin = window().location().origin().unwrap_or_default();
                                            let link = format!("{origin}/boards/{board}?task={}", id.get_value());
                                            crate::settings_ws::copy_text(&link);
                                            t.success("Link copied");
                                        }>
                                        <Svg html=lucide(LINK_ICON, "size-4 text-subtle") />"Copy link"
                                    </button>
                                    <button role="menuitem" class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] text-fg hover:bg-line"
                                        on:click=move |_| duplicate()>
                                        <Svg html=lucide(lucide::COPY, "size-4 text-subtle") />"Duplicate"
                                    </button>
                                    <button role="menuitem" aria-haspopup="menu" class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] text-fg hover:bg-line"
                                        on:click=move |_| open_move()>
                                        <Svg html=lucide(lucide::KANBAN, "size-4 text-subtle") /><span class="flex-1">"Move to board…"</span>
                                        <Svg html=lucide(lucide::CHEVRON_RIGHT, "size-4 text-faint") />
                                    </button>
                                    <button role="menuitem" class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] text-fg hover:bg-line"
                                        on:click=move |_| {
                                            more_open.set(false);
                                            let title = task.with_untracked(|t| t.as_ref().map(|t| t.title.clone()).unwrap_or("task".into()));
                                            closing.set_value(true);
                                            actions.archive.run((id.get_value(), title));
                                        }>
                                        <Svg html=ui::fill(fill::ARCHIVE, "size-4 text-subtle") />"Archive task"
                                    </button>
                                    <div class="h-2" aria-hidden="true"></div>
                                    <button role="menuitem" class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] text-delayed hover:bg-line"
                                        on:click=move |_| {
                                            more_open.set(false);
                                            let (title, logged) = task.with_untracked(|t| t.as_ref().map(|t| (t.title.clone(), t.time_entries.iter().map(|e| e.duration_sec).sum::<i64>())).unwrap_or(("task".into(), 0)));
                                            // Deleting takes its hours out of Finance: ask first when it has any.
                                            if logged >= 60 { confirm_delete.set(Some(logged)); return; }
                                            closing.set_value(true);
                                            actions.delete.run((id.get_value(), title));
                                        }>
                                        <Svg html=ui::fill(fill::TRASH, "size-4") />"Delete task"
                                    </button>
                                    }.into_any(),
                                  }}
                                </div>
                            </Show>
                        </div>
                    </Show>
                    <button class="size-11 grid place-items-center rounded-full text-fg hover:bg-surface-2 outline-none focus-visible:ring-2 focus-visible:ring-brand-text" on:click=move |_| close_now() aria-label="Close task">
                        <Svg html=lucide_w(lucide::X, "size-5", 2.25) />
                    </button>
                </div>
                {move || task.get().filter(|t| t.archived_at.is_some()).map(|t| {
                    let (tid, title) = (t.id.clone(), t.title.clone());
                    view! {
                        <div class="callout shrink-0 items-center mx-6 mt-4" role="status">
                            <p class="flex-1 min-w-0">{format!("This task is archived — it’s hidden from the board. Restore puts it back in {}.", t.column_name)}</p>
                            <Show when=move || board_editable.get()>
                                <button type="button" class="btn-secondary btn-sm shrink-0" on:click={
                                    let (tid, title) = (tid.clone(), title.clone());
                                    move |_| {
                                        actions.unarchive.run((tid.clone(), title.clone()));
                                        set_timeout(load, std::time::Duration::from_millis(600));
                                    }
                                }>"Restore"</button>
                            </Show>
                        </div>
                    }
                })}
                <Show when=move || missing.get()><p class="p-6 text-muted">"This task no longer exists."</p></Show>
                <Show when=move || task.with(|t| t.is_none()) && !missing.get()>
                    <div class="p-6"><crate::ui::Loader size=48 min_h="360px" /></div>
                </Show>
                {move || {
                    // Rebuilt on every load so inputs show the saved values; the focused field, unsaved typing,
                    // scroll and the panel's state are carried over.
                    version.get();
                    let snap = snapshot(focus_next.try_update_value(|f| f.take()).flatten());
                    let out = task.get_untracked().map(|d| view! {
                        <div id="task-scroll" class="flex-1 min-h-0 flex flex-col md:flex-row overflow-y-auto md:overflow-hidden">
                            // Phones: the whole task is one long page; this jumps between the form and the comments.
                            <div class="md:hidden sticky top-0 z-10 bg-surface px-4 py-2">
                                <div class="seg w-full" role="group" aria-label="Jump to">
                                    <button type="button" class="seg-item flex-1" on:click=move |_| jump("task-body")>"Details"</button>
                                    <button type="button" class="seg-item flex-1" on:click=move |_| { panel.tab.set("comments"); jump("task-panel") }>{format!("Comments ({})", d.comments.len())}</button>
                                </div>
                            </div>
                            <Body d=d.clone() users=users read_only=read_only now=now save=save write=write est_err=est_err details_open=details_open item=item focus_next=focus_next log_all=log_all changed=Callback::new(move |_| { changed.run(()); load(); }) />
                            <Panel d=d users=users write=write st=panel />
                        </div>
                    });
                    // Right after the new form is in place, before any more keys are handled.
                    queue_microtask(move || restore(snap));
                    out
                }}
            </aside>
        </div>
        {move || confirm_delete.get().map(|secs| {
            let title = task.with_untracked(|t| t.as_ref().map(|t| t.title.clone()).unwrap_or("task".into()));
            let (t1, t2) = (title.clone(), title.clone());
            let cancel = move || confirm_delete.set(None);
            let did = crate::ui::dialog_focus(Some(Callback::new(move |_| confirm_delete.set(None))));
            view! {
                <div class="fixed inset-0 z-[90] bg-black/60 grid place-items-center p-4" on:mousedown=move |ev| if ev.target() == ev.current_target() { cancel() }>
                    <div role="alertdialog" id=did tabindex="-1" aria-modal="true" aria-labelledby="del-title" aria-describedby="del-body" class="w-full max-w-md rounded-2xl bg-surface-2 p-6 shadow-2xl">
                        <h2 id="del-title" class="font-semibold text-xl leading-[1.3]">{format!("Delete “{title}”?")}</h2>
                        <p id="del-body" class="mt-3 text-sm leading-[1.5] text-muted">
                            {format!("{} of logged time will be removed from Finance and from timesheets. Archive it instead to hide it from the board and keep its hours.", ui::fmt_duration(secs, false))}
                        </p>
                        <div class="mt-6 flex flex-wrap justify-end gap-2">
                            <button type="button" class="btn-ghost btn-sm" on:click=move |_| cancel()>"Cancel"</button>
                            <button type="button" class="btn-secondary btn-sm" on:click=move |_| { confirm_delete.set(None); closing.set_value(true); actions.delete.run((id.get_value(), t1.clone())); }>
                                <Svg html=ui::fill(fill::TRASH, "size-4 text-delayed") />"Delete task"
                            </button>
                            <button type="button" class="btn-primary btn-sm" autofocus on:click=move |_| { confirm_delete.set(None); closing.set_value(true); actions.archive.run((id.get_value(), t2.clone())); }>"Archive instead"</button>
                        </div>
                    </div>
                </div>
            }
        })}
    }
}

#[component]
fn FieldBox(label: &'static str, children: Children) -> impl IntoView {
    view! { <div><label class="label">{label}</label>{children()}</div> }
}

#[component]
fn Body<S, W>(
    d: Detail,
    users: Signal<Vec<User>>,
    read_only: Signal<bool>,
    now: RwSignal<f64>,
    save: S,
    write: W,
    est_err: RwSignal<bool>,
    details_open: RwSignal<bool>,
    item: RwSignal<String>,
    focus_next: StoredValue<Option<String>>,
    log_all: RwSignal<bool>,
    changed: Callback<()>,
) -> impl IntoView
where
    S: Fn(Value) + Copy + Send + Sync + 'static,
    W: Fn(String, Value, bool) + Copy + Send + Sync + 'static,
{
    let d = StoredValue::new(d);
    let v = move |f: fn(&Detail) -> String| d.with_value(f);
    let started: Option<f64> = d.with_value(|d| d.running_since.as_deref().map(ui::ms));
    let logged: i64 = d.with_value(|d| d.time_entries.iter().filter(|e| e.ended_at.is_some()).map(|e| e.duration_sec).sum());
    let total = move || {
        let live = started.map(|s| ((now.get() - s) / 1000.0).max(0.0) as i64).unwrap_or(0);
        logged + live
    };
    let is_running = started.is_some();
    let estimate = d.with_value(|d| d.estimate_minutes.filter(|m| *m > 0));
    let task_id = v(|d| d.id.clone());
    let title0 = v(|d| d.title.clone());
    // Only the person the task is assigned to tracks time on it (the server refuses anyone else too).
    let locked = d.with_value(|d| d.assignee_id.as_deref() != Some(d.me.as_str()));
    // Start and due dates as yyyy-mm-dd: a start after the due date is refused here with a message.
    let start_ymd = StoredValue::new(d.with_value(|d| d.start_date.as_deref().map(ui::ymd).unwrap_or_default()));
    let due_ymd = StoredValue::new(d.with_value(|d| d.due_date.as_deref().map(ui::ymd).unwrap_or_default()));
    let date_err = RwSignal::new(None::<&'static str>);
    view! {
        <div id="task-body" class="md:flex-1 min-w-0 md:overflow-y-auto px-6 pt-2 pb-10 space-y-5">
            <input id="task-title" value=title0.clone() aria-label="Task title" readonly=read_only
                class="w-full text-2xl leading-[1.25] font-bold tracking-[-0.12px] bg-transparent outline-none focus:bg-surface-2 rounded px-1 -mx-1"
                on:blur=move |e| {
                    if read_only.get_untracked() { return; }
                    let el: web_sys::HtmlInputElement = event_target(&e);
                    let val = el.value();
                    if val.trim().is_empty() { el.set_value(&title0); return; }
                    if val != title0 { save(json!({ "title": val })); }
                } />

            <div class=if is_running { "rounded-xl px-4 py-[14px] flex items-center gap-4 bg-card-selected" } else { "rounded-xl px-4 py-[14px] flex items-center gap-4 bg-surface-2" }>
                <TimerButton task_id=task_id.clone() running=is_running changed=changed locked=locked && !is_running solid=true />
                <div class="flex-1 min-w-0">
                    // Logged so far ("4h 20m logged"); while the timer runs, the live time.
                    <p class="flex items-baseline gap-2">
                        <span class=if is_running { "text-2xl leading-[1.25] font-bold tracking-[-0.12px] tabular-nums text-brand-text" } else { "text-2xl leading-[1.25] font-bold tracking-[-0.12px] tabular-nums text-fg" }>
                            {move || if is_running { ui::fmt_duration(total(), true) } else { ui::fmt_duration(total(), false) }}
                        </span>
                        <span class="text-[13px] leading-[1.5] text-muted">{if is_running { "running" } else { "logged" }}</span>
                    </p>
                    {(locked && !is_running).then(|| view! { <p class="text-xs leading-[1.5] text-faint">"Only the assignee can track time on this task"</p> })}
                </div>
                {estimate.map(|m| view! {
                    <div class="text-right">
                        <p class="text-xs leading-[1.5] text-muted">{format!("of {} estimate", est_label(m))}</p>
                        <div class="w-[112px] h-1 bg-track rounded-full mt-2 overflow-hidden ml-auto">
                            <div class="h-full bg-brand" style:width=move || format!("{}%", (total() as f64 / (m as f64 * 60.0) * 100.0).min(100.0))></div>
                        </div>
                    </div>
                })}
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-4">
                <FieldBox label="Status">
                    <div class="relative">
                    <span class="pointer-events-none absolute left-4 top-1/2 -translate-y-1/2 size-2 rounded-full" aria-hidden="true"
                        style:background=d.with_value(|d| d.columns.iter().find(|c| c.id == d.column_id).map(|c| c.color.clone()).unwrap_or_default())></span>
                    <select id="task-status" aria-label="Status" class="input !pl-9" disabled=read_only on:change=move |e| save(json!({ "columnId": event_target_value(&e) }))>
                        {d.with_value(|d| d.columns.iter().map(|c| view! { <option value=c.id.clone() selected=c.id == d.column_id>{c.name.clone()}</option> }).collect_view())}
                    </select>
                    </div>
                </FieldBox>
                <FieldBox label="Assignee">
                    <div class="relative">
                    {move || {
                        let a = d.with_value(|d| d.assignee_id.clone());
                        let name = a.and_then(|a| users.get().into_iter().find(|u| u.id == a).map(|u| u.name));
                        match name {
                            Some(n) => view! { <span class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 size-6 rounded-full bg-[#4a4a4a] text-[10px] font-semibold text-fg grid place-items-center" aria-hidden="true">{initials(&n)}</span> }.into_any(),
                            None => view! { <span class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 size-6 rounded-full bg-surface grid place-items-center text-subtle" aria-hidden="true"><Svg html=ui::lucide(ui::lucide::USER_PLUS, "size-3.5") /></span> }.into_any(),
                        }
                    }}
                    <select id="task-assignee" aria-label="Assignee" class="input !pl-11" disabled=read_only on:change=move |e| { let v = event_target_value(&e); save(json!({ "assigneeId": if v.is_empty() { Value::Null } else { Value::String(v) } })) }>
                        <option value="">"Unassigned"</option>
                        {move || { let a = d.with_value(|d| d.assignee_id.clone()); users.get().into_iter().map(|u| { let sel = Some(&u.id) == a.as_ref(); view! { <option value=u.id selected=sel>{u.name}</option> } }).collect_view() }}
                    </select>
                    </div>
                </FieldBox>
                <FieldBox label="Priority">
                    <div class="relative">
                    {d.with_value(|d| { let (icon, tone) = priority_icon(&d.priority); view! { <span class="pointer-events-none absolute left-4 top-1/2 -translate-y-1/2" aria-hidden="true"><Svg html=ui::lucide_w(icon, &format!("size-4 {tone}"), 2.5) /></span> } })}
                    <select id="task-priority" aria-label="Priority" class="input !pl-10" disabled=read_only on:change=move |e| save(json!({ "priority": event_target_value(&e) }))>
                        {d.with_value(|d| PRIORITIES.iter().map(|p| view! { <option value=*p selected=*p == d.priority>{cap(p)}</option> }).collect_view())}
                    </select>
                    </div>
                </FieldBox>
                <FieldBox label="Due date">
                    // Pick a day: an existing time of day is kept, a new date is due at end of day.
                    {
                        let prev = d.with_value(|d| d.due_date.clone());
                        let shown = prev.as_deref().map(ui::ymd).unwrap_or_default();
                        view! {
                            <input id="task-due" aria-label="Due date" type="date" class="input" disabled=read_only value=shown.clone()
                                on:blur=move |e| {
                                    let v = event_target_value(&e);
                                    if v == shown { return; }
                                    let time = prev.as_deref().map(ui::hh_mm).unwrap_or("23:59".into());
                                    let start = start_ymd.get_value();
                                    if !v.is_empty() && !start.is_empty() && v < start { date_err.set(Some("The due date can’t be before the start date.")); return; }
                                    date_err.set(None);
                                    save(json!({ "dueDate": if v.is_empty() { Value::Null } else { Value::String(ui::local_to_iso(&format!("{v}T{time}"))) } }));
                                } />
                        }
                    }
                </FieldBox>
                <FieldBox label="Start date">
                    {
                        let shown = start_ymd.get_value();
                        view! {
                            <input id="task-start" aria-label="Start date" type="date" class="input" disabled=read_only value=shown.clone()
                                aria-invalid=move || date_err.get().is_some().then_some("true") aria-describedby=move || date_err.get().map(|_| "date-err")
                                on:blur=move |e| {
                                    let v = event_target_value(&e);
                                    if v == shown { date_err.set(None); return; }
                                    let due = due_ymd.get_value();
                                    if !v.is_empty() && !due.is_empty() && v > due { date_err.set(Some("The start date can’t be after the due date.")); return; }
                                    date_err.set(None);
                                    save(json!({ "startDate": if v.is_empty() { Value::Null } else { Value::String(ui::local_to_iso(&format!("{v}T09:00"))) } }));
                                } />
                        }
                    }
                </FieldBox>
                {move || date_err.get().map(|m| view! { <p id="date-err" role="alert" class="sm:col-span-2 -mt-2 text-xs leading-[1.5] text-delayed">{m}</p> })}
            </div>

            // Blocked: a switch with the reason (the task's blocker note), shown on the card and on Overview.
            {
                let note = d.with_value(|d| d.status_note.clone().filter(|n| !n.trim().is_empty()));
                let on = note.is_some();
                let reason = note.clone().filter(|n| !n.trim().eq_ignore_ascii_case("blocked")).unwrap_or_default();
                view! {
                    <div class="rounded-xl bg-surface-2 px-4 py-3">
                        <div class="flex items-center gap-2">
                            {on.then(|| view! { <Svg html=BLOCKED_ICON.to_string() /> })}
                            <div class="flex-1 min-w-0">
                                <p id="blocked-label" class="text-sm leading-[1.5] font-medium">"Blocked"</p>
                                {on.then(|| d.with_value(|d| d.blocked_at.clone().map(|at| {
                                    let who = d.blocked_by.clone().map(|n| format!("Blocked by {n} · ")).unwrap_or_else(|| "Blocked ".into());
                                    view! { <p class="text-xs leading-[1.5] text-muted">{who}{ui::ago(&at)}</p> }
                                }))).flatten()}
                            </div>
                            <button id="task-blocked" type="button" role="switch" aria-checked=on.to_string() aria-labelledby="blocked-label" disabled=read_only
                                on:click=move |_| {
                                    if !on { focus_next.set_value(Some("blocked-reason".into())); }
                                    save(json!({ "statusNote": if on { Value::Null } else { Value::String("Blocked".into()) } }))
                                }
                                class=if on { "relative h-6 w-11 shrink-0 rounded-full bg-brand" } else { "relative h-6 w-11 shrink-0 rounded-full bg-track" }>
                                <span class=if on { "absolute top-0.5 size-5 rounded-full bg-white left-[22px]" } else { "absolute top-0.5 size-5 rounded-full bg-white left-0.5" } aria-hidden="true"></span>
                            </button>
                        </div>
                        {on.then(|| view! {
                            <label for="blocked-reason" class="label mt-3">"What’s blocking it?"</label>
                            <input id="blocked-reason" class="input" readonly=read_only value=reason.clone() maxlength="500" placeholder="e.g. Waiting for the client to send UPCs"
                                on:blur=move |e| { let v = event_target_value(&e).trim().to_string(); if v != reason { save(json!({ "statusNote": if v.is_empty() { "Blocked".to_string() } else { v } })) } } />
                            <p class="mt-1.5 text-xs leading-[1.5] text-faint">"Shown on the card and on Overview."</p>
                        })}
                    </div>
                }
            }

            {d.with_value(|d| d.shared_with.clone()).map(|org| {
                let hidden = d.with_value(|d| d.client_hidden);
                view! {
                    <div class="flex items-center gap-3 rounded-xl bg-surface-2 px-4 py-3">
                        <Svg html=EYE_OFF.to_string() />
                        <div class="flex-1 min-w-0">
                            <p id="hide-client-label" class="text-sm leading-[1.5] font-medium">"Hide from client"</p>
                            <p class="text-xs leading-[1.5] text-faint">{if hidden { format!("{org} can’t see this task or any of its comments.") } else { format!("{org} can see this task and the comments marked visible to them.") }}</p>
                        </div>
                        <button id="task-hide-client" type="button" role="switch" aria-checked=hidden.to_string() aria-labelledby="hide-client-label" disabled=read_only
                            on:click=move |_| save(json!({ "clientHidden": !hidden }))
                            class=if hidden { "relative h-6 w-11 shrink-0 rounded-full transition-colors bg-brand" } else { "relative h-6 w-11 shrink-0 rounded-full transition-colors bg-track" }>
                            <span class=if hidden { "absolute top-0.5 size-5 rounded-full bg-white transition-[left] left-[22px]" } else { "absolute top-0.5 size-5 rounded-full bg-white transition-[left] left-0.5" } aria-hidden="true"></span>
                        </button>
                    </div>
                }
            })}

            {(d.with_value(|d| !d.fields.is_empty())).then(|| view! {
                <div class="grid grid-cols-2 gap-x-4 gap-y-4">
                    {d.with_value(|d| d.fields.clone()).into_iter().map(|f| {
                        let fid = format!("tf-{}", f.id);
                        let path = format!("/api/tasks/{}/fields/{}", d.with_value(|d| d.id.clone()), f.id);
                        let path2 = path.clone();
                        let val = f.value.clone();
                        view! {
                            <div>
                                <label class="label" for=fid.clone()>{f.name.clone()}</label>
                                {if f.kind == "SELECT" {
                                    view! {
                                        <select id=fid class="input" disabled=read_only on:change=move |e| write(path.clone(), json!({ "value": event_target_value(&e) }), true)>
                                            <option value="">"—"</option>
                                            {f.options.iter().map(|o| view! { <option value=o.clone() selected=*o == val>{o.clone()}</option> }).collect_view()}
                                        </select>
                                    }.into_any()
                                } else {
                                    let kind = match f.kind.as_str() { "NUMBER" => "number", "DATE" => "date", _ => "text" };
                                    view! {
                                        <input id=fid class="input" readonly=read_only type=kind value=val.clone() maxlength="200"
                                            on:blur=move |e| { let v = event_target_value(&e); if v.trim() != val { write(path2.clone(), json!({ "value": v }), true) } } />
                                    }.into_any()
                                }}
                            </div>
                        }
                    }).collect_view()}
                </div>
            })}

            <div>
                <button type="button" aria-expanded=move || details_open.get().to_string() aria-controls="task-more-details" on:click=move |_| details_open.update(|v| *v = !*v)
                    class="w-full min-h-[35px] flex items-center gap-2 rounded text-left text-xs leading-[1.5] hover:bg-surface-2 -mx-1 px-1">
                    <span class=move || if details_open.get() { "size-0 border-y-[4px] border-y-transparent border-l-[6px] border-l-muted transition-transform shrink-0 rotate-90" } else { "size-0 border-y-[4px] border-y-transparent border-l-[6px] border-l-muted transition-transform shrink-0" } aria-hidden="true"></span>
                    <span class="font-medium text-fg">"More details"</span>
                    <Show when=move || !details_open.get()>
                        <span class="text-muted truncate">{d.with_value(|d| {
                            let labels = d.labels.as_deref().unwrap_or("").split(',').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ");
                            [
                                d.estimate_minutes.filter(|m| *m > 0).map(|m| format!("Estimate {}", est_label(m))).unwrap_or("No estimate".into()),
                                if labels.is_empty() { "no labels".into() } else { labels },
                            ].join(" · ")
                        })}</span>
                    </Show>
                </button>
                <Show when=move || details_open.get()>
                    <div id="task-more-details" class="grid grid-cols-2 gap-x-4 gap-y-4 pt-3">
                        <FieldBox label="Estimate (hours)">
                            {
                                let cur = d.with_value(|d| d.estimate_minutes);
                                view! {
                                    <input id="task-estimate" aria-label="Estimate (hours)" type="number" min="0" step="0.25" class="input" readonly=read_only aria-invalid=move || est_err.get().then_some("true")
                                        aria-describedby=move || est_err.get().then_some("est-err")
                                        value=cur.filter(|m| *m > 0).map(|m| (m as f64 / 60.0).to_string()).unwrap_or_default()
                                        on:input=move |_| est_err.set(false)
                                        on:blur=move |e| {
                                            if read_only.get_untracked() { return; }
                                            let raw = event_target_value(&e).trim().to_string();
                                            if raw.is_empty() { if cur.unwrap_or(0) > 0 { save(json!({ "estimateMinutes": null })); } est_err.set(false); return; }
                                            match raw.parse::<f64>() {
                                                Ok(n) if n.is_finite() && n >= 0.0 => {
                                                    est_err.set(false);
                                                    let mins = (n * 60.0).round() as i64;
                                                    if mins != cur.unwrap_or(0) { save(json!({ "estimateMinutes": mins })); }
                                                }
                                                _ => est_err.set(true),
                                            }
                                        } />
                                    <Show when=move || est_err.get()><p id="est-err" role="alert" class="text-xs text-delayed mt-1">"Enter 0 or more"</p></Show>
                                }
                            }
                        </FieldBox>
                        <FieldBox label="Labels">
                            {
                                let cur = d.with_value(|d| d.labels.clone().unwrap_or_default());
                                view! {
                                    <input id="task-labels" aria-label="Labels" class="input" readonly=read_only value=cur.clone() placeholder="backend, client-x"
                                        on:blur=move |e| { let v = event_target_value(&e); if v != cur { save(json!({ "labels": if v.is_empty() { Value::Null } else { Value::String(v) } })) } } />
                                }
                            }
                        </FieldBox>
                    </div>
                </Show>
            </div>

            <FieldBox label="Description">
                {
                    let cur = d.with_value(|d| d.description.clone().unwrap_or_default());
                    view! {
                        <textarea id="task-description" aria-label="Description" class="input min-h-[120px]" rows="4" readonly=read_only placeholder="Add more detail…"
                            on:blur={ let cur = cur.clone(); move |e| { let v = event_target_value(&e); if v != cur { save(json!({ "description": if v.is_empty() { Value::Null } else { Value::String(v) } })) } } }>{cur.clone()}</textarea>
                    }
                }
            </FieldBox>

            <section>
                {
                    let list = d.with_value(|d| d.checklist.clone());
                    let done = list.iter().filter(|i| i.done).count();
                    let n = list.len();
                    let tid = d.with_value(|d| d.id.clone());
                    view! {
                        <h3 class="text-base leading-[1.4] font-semibold mb-2">"Checklist "
                            {(n > 0).then(|| view! { <span class="text-sm text-muted font-normal ml-1">{format!("({done}/{n})")}</span> })}
                        </h3>
                        <ul class="space-y-2">
                            {list.into_iter().map(|i| {
                                let (cid, cid2, done) = (i.id.clone(), i.id.clone(), i.done);
                                view! {
                                    <li class="flex items-center gap-2 group">
                                        <button id=format!("ck-{cid}") role="checkbox" aria-checked=done.to_string() disabled=read_only
                                            on:click=move |_| write(format!("/api/checklist/{cid}"), json!({ "done": !done }), false)
                                            class="flex-1 min-w-0 min-h-11 flex items-center gap-2 text-left">
                                            <span class=if done { "size-5 rounded-full bg-brand grid place-items-center shrink-0" } else { "size-5 rounded-full bg-white/15 shrink-0" } aria-hidden="true">
                                                {done.then(|| view! { <Svg html=lucide_w(lucide::CHECK, "size-3 text-white", 4.0) /> })}
                                            </span>
                                            <span class=if done { "line-through text-faint text-sm leading-[1.5]" } else { "text-sm leading-[1.5]" }>{i.text.clone()}</span>
                                        </button>
                                        <Show when=move || !read_only.get()>
                                            <button class="size-11 grid place-items-center opacity-0 group-hover:opacity-100 focus-visible:opacity-100 text-faint hover:text-delayed"
                                                aria-label=format!("Remove {}", i.text) on:click={ let cid2 = cid2.clone(); move |_| write(format!("/api/checklist/{cid2}/delete"), json!({}), false) }>
                                                <Svg html=lucide(lucide::X, "size-3.5") />
                                            </button>
                                        </Show>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                        <Show when=move || !read_only.get()>
                            <form class="mt-2" on:submit={ let tid = tid.clone(); move |e: leptos::ev::SubmitEvent| {
                                e.prevent_default();
                                let text = item.get_untracked();
                                if text.trim().is_empty() { return; }
                                item.set(String::new());
                                write(format!("/api/tasks/{tid}/checklist"), json!({ "text": text }), false);
                            } }>
                                <input id="task-add-item" class="input" placeholder="+ Add an item" aria-label="Add a checklist item" prop:value=item on:input=move |e| item.set(event_target_value(&e)) />
                            </form>
                        </Show>
                    }
                }
            </section>

            <section>
                <h3 class="text-base leading-[1.4] font-semibold">"Time log"</h3>
                {
                    let entries = d.with_value(|d| d.time_entries.clone());
                    let total_n = entries.len();
                    let more = total_n.saturating_sub(3);
                    if entries.is_empty() {
                        view! { <p class="text-xs text-muted">"No time tracked yet."</p> }.into_any()
                    } else {
                        view! {
                            <ul class="text-sm [&>li:nth-child(even)]:bg-surface-2/60 rounded-lg overflow-hidden">
                                {move || entries.clone().into_iter().take(if log_all.get() { usize::MAX } else { 3 }).map(|e| view! {
                                    <li class="py-2 flex items-center gap-1 leading-[1.5]" data-id=e.id.clone()>
                                        <span class="flex-1">{e.user.clone()}" "
                                            <span class="text-faint text-xs ml-1">{format!("· {}, {}{}", ui::d_mmm(&e.started_at), ui::hh_mm(&e.started_at), if e.source == "MANUAL" { " · manual" } else { "" })}</span>
                                        </span>
                                        <span class=if e.ended_at.is_some() { "tabular-nums flex items-center gap-1" } else { "tabular-nums flex items-center gap-1 text-brand-text" }>
                                            <Svg html=ui::fill(fill::CLOCK, "size-3 text-subtle") />
                                            {if e.ended_at.is_some() { ui::fmt_duration(e.duration_sec, false) } else { "running".into() }}
                                        </span>
                                    </li>
                                }).collect_view()}
                            </ul>
                            {(more > 0).then(|| view! {
                                <button type="button" class="mt-1 min-h-11 text-xs font-medium text-brand-text hover:underline" aria-expanded=move || log_all.get().to_string()
                                    on:click=move |_| log_all.update(|v| *v = !*v)>
                                    {move || if log_all.get() { "Show latest 3".to_string() } else { format!("Show all {total_n}") }}
                                </button>
                            })}
                        }.into_any()
                    }
                }
                // The assignee can add time they forgot to track (a manual entry on a day).
                {(!locked && !read_only.get_untracked()).then(|| {
                    let tid = task_id.clone();
                    let day = RwSignal::new(today_ymd());
                    let dur = RwSignal::new(String::new());
                    let err = RwSignal::new(None::<&'static str>);
                    view! {
                        <form class="mt-3 flex flex-wrap items-end gap-2" on:submit=move |e: leptos::ev::SubmitEvent| {
                            e.prevent_default();
                            let Some(hours) = parse_hours(&dur.get_untracked()) else { err.set(Some("Enter a time like 1:30 or 1.5")); return; };
                            err.set(None);
                            dur.set(String::new());
                            write("/api/time/manual".into(), json!({ "taskId": tid.clone(), "hours": hours, "date": day.get_untracked() }), true);
                        }>
                            <div>
                                <label class="label" for="add-time-day">"Day"</label>
                                <input id="add-time-day" type="date" class="input w-[160px]" prop:value=day on:input=move |e| day.set(event_target_value(&e)) />
                            </div>
                            <div>
                                <label class="label" for="add-time-dur">"Time"</label>
                                <input id="add-time-dur" class="input w-[110px]" placeholder="e.g. 1:30" inputmode="decimal" prop:value=dur
                                    aria-invalid=move || err.get().is_some().then_some("true") aria-describedby=move || err.get().map(|_| "add-time-err")
                                    on:input=move |e| { dur.set(event_target_value(&e)); err.set(None); } />
                            </div>
                            <button class="btn-secondary" disabled=move || dur.with(|d| d.trim().is_empty())>"Add time"</button>
                            {move || err.get().map(|m| view! { <p id="add-time-err" role="alert" class="w-full text-xs text-delayed">{m}</p> })}
                        </form>
                    }
                })}
            </section>
        </div>
    }
}

/// The "@query" that ends at the caret (UTF-16 offset), if the caret is in one: (byte offset of "@", query).
/// The "@" starts the text or follows a space or new line; the query has no new line and at most 40 characters.
fn mention_query(text: &str, caret: u32) -> Option<(usize, String)> {
    let mut units = 0u32;
    let byte = text.char_indices().find(|(_, c)| { let hit = units >= caret; units += c.len_utf16() as u32; hit }).map(|(i, _)| i).unwrap_or(text.len());
    let before = &text[..byte];
    let at = before.rfind('@')?;
    let q = &before[at + 1..];
    if q.contains('\n') || q.chars().count() > 40 || q.starts_with(' ') { return None; }
    if at > 0 && !before[..at].ends_with(char::is_whitespace) { return None; }
    Some((at, q.to_string()))
}

/// Today as yyyy-mm-dd in the browser's time zone.
fn today_ymd() -> String {
    let d = js_sys::Date::new_0();
    format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

/// "1:30", "1h 30m", "90m", "1.5" or "1,5" as hours.
fn parse_hours(s: &str) -> Option<f64> {
    let s = s.trim().to_lowercase().replace(',', ".");
    if s.is_empty() { return None; }
    let h = if let Some((a, b)) = s.split_once(':') {
        a.trim().parse::<f64>().ok()? + b.trim().parse::<f64>().ok()? / 60.0
    } else if s.contains('h') || s.ends_with('m') {
        let (h, rest) = s.split_once('h').map(|(a, b)| (a.trim().parse::<f64>().ok(), b)).unwrap_or((Some(0.0), s.as_str()));
        let m = rest.trim().trim_end_matches("min").trim_end_matches('m').trim();
        h? + if m.is_empty() { 0.0 } else { m.parse::<f64>().ok()? / 60.0 }
    } else {
        s.parse::<f64>().ok()?
    };
    (h > 0.0 && h <= 24.0).then_some(h)
}

/// Scroll the task page so this part is at the top (phone).
fn jump(id: &str) {
    if let (Some(sc), Some(el)) = (document().get_element_by_id("task-scroll"), document().get_element_by_id(id)) {
        let top = el.get_bounding_client_rect().top() - sc.get_bounding_client_rect().top() + f64::from(sc.scroll_top()) - 56.0;
        sc.set_scroll_top(top.max(0.0) as i32);
    }
}

fn chip(on: bool) -> &'static str {
    if on {
        "h-[26px] px-2 rounded-full border text-xs leading-[24px] border-selected bg-brand-subtle text-brand-text"
    } else {
        "h-[26px] px-2 rounded-full border text-xs leading-[24px] border-line bg-surface text-muted group-hover/chip:text-fg group-hover/chip:bg-hover"
    }
}

/// A file being attached to the next comment (POST /api/boards/comment-files).
#[derive(Clone)]
struct Pending { key: u32, name: String, uploading: bool, error: Option<String>, id: Option<String> }

/// Uploads up to 10 files for the comment composer; each shows as a chip while it uploads.
fn upload_files(task_id: &str, pending: RwSignal<Vec<Pending>>, seq: RwSignal<u32>, list: Vec<web_sys::File>) {
    for file in list.into_iter().take(10) {
        let key = seq.get_untracked();
        seq.set(key + 1);
        let name = file.name();
        pending.update(|p| p.push(Pending { key, name: name.clone(), uploading: true, error: None, id: None }));
        let url = format!("/api/boards/comment-files?taskId={}", js_sys::encode_uri_component(task_id));
        crate::api::forget_kept();
        spawn_local(async move {
            let res = match gloo_net::http::Request::post(&url)
                .header("X-File-Name", &String::from(js_sys::encode_uri_component(&name)))
                .header("Content-Type", "application/octet-stream")
                .body(file)
            {
                Ok(r) => r.send().await.ok(),
                Err(_) => None,
            };
            let done: Result<(String, String), String> = match res {
                None => Err("The connection dropped.".into()),
                Some(r) => {
                    let status = r.status();
                    let v: Value = r.json().await.unwrap_or(Value::Null);
                    match (status, v["id"].as_str()) {
                        (201, Some(id)) => Ok((id.to_string(), v["name"].as_str().unwrap_or(&name).to_string())),
                        _ => Err(v["error"].as_str().unwrap_or("Upload failed").to_string()),
                    }
                }
            };
            pending.try_update(|p| if let Some(x) = p.iter_mut().find(|x| x.key == key) {
                x.uploading = false;
                match done { Ok((id, n)) => { x.id = Some(id); x.name = n; } Err(e) => x.error = Some(e) }
            });
        });
    }
}

fn file_list(l: Option<web_sys::FileList>) -> Vec<web_sys::File> {
    l.map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect()).unwrap_or_default()
}

/// Comments / Activity / Files (TaskCommentsPanel).
#[component]
fn Panel<W>(d: Detail, users: Signal<Vec<User>>, write: W, st: PanelState) -> impl IntoView
where
    W: Fn(String, Value, bool) + Copy + Send + Sync + 'static,
{
    let PanelState { tab, newest, unresolved, mentions_only, text, visible, reply_to, pending, seq } = st;
    let emoji_open = RwSignal::new(false);
    // @ people picker: the "@query" before the caret (its byte offset) and the highlighted row.
    let mention = RwSignal::new(None::<(usize, String)>);
    let mention_i = RwSignal::new(0usize);
    let textarea = NodeRef::<leptos::html::Textarea>::new();
    let file_input = NodeRef::<leptos::html::Input>::new();
    let dragging = RwSignal::new(false);
    let t = toasts();
    let d = StoredValue::new(d);
    let shared = d.with_value(|d| d.shared_with.clone());
    let me = d.with_value(|d| d.me.clone());
    let task_id = d.with_value(|d| d.id.clone());
    let comment_n = d.with_value(|d| d.comments.len());
    let activity_n = d.with_value(|d| d.activity.len());
    let files: Vec<(File, String, String)> =
        d.with_value(|d| d.comments.iter().flat_map(|c| c.attachments.iter().map(|a| (a.clone(), c.author.clone(), c.created_at.clone()))).collect());
    let files_n = files.len();
    let my_name = {
        let me = me.clone();
        move || users.with(|u| u.iter().find(|x| x.id == me).map(|x| x.name.clone()).unwrap_or_default())
    };

    let send = {
        let task_id = task_id.clone();
        move || {
            let b = text.get_untracked().trim().to_string();
            if pending.with_untracked(|p| p.iter().any(|x| x.uploading)) {
                t.info("Wait for the files to finish uploading");
                return;
            }
            let ids: Vec<String> = pending.with_untracked(|p| p.iter().filter_map(|x| x.id.clone()).collect());
            if b.is_empty() && ids.is_empty() {
                return;
            }
            let parent = reply_to.get_untracked().map(|r| r.0);
            write(format!("/api/tasks/{task_id}/comments"), json!({ "body": b, "internal": !visible.get_untracked(), "parentId": parent, "attachmentIds": ids }), false);
            pending.set(vec![]);
            text.set(String::new());
            reply_to.set(None);
            visible.set(false);
        }
    };
    let insert = move |s: &str| {
        let el = textarea.get_untracked();
        let cur = text.get_untracked();
        let at = el.as_ref().and_then(|e| e.selection_start().ok().flatten()).map(|n| n as usize).unwrap_or(cur.encode_utf16().count());
        // selectionStart counts UTF-16 units.
        let byte = cur.char_indices().scan(0usize, |u, (i, c)| { let r = (*u, i); *u += c.len_utf16(); Some(r) }).find(|(u, _)| *u >= at).map(|(_, i)| i).unwrap_or(cur.len());
        let next = format!("{}{}{}", &cur[..byte], s, &cur[byte..]);
        text.set(next);
        if let Some(e) = el {
            let _ = e.focus();
            let pos = (at + s.encode_utf16().count()) as u32;
            let _ = e.set_selection_range(pos, pos);
        }
    };

    let matches = move || -> Vec<User> {
        let Some((_, q)) = mention.get() else { return vec![] };
        let q = q.to_lowercase();
        users.get().into_iter().filter(|u| q.is_empty() || u.name.to_lowercase().split_whitespace().any(|w| w.starts_with(&q)) || u.name.to_lowercase().starts_with(&q)).take(6).collect()
    };
    let check_mention = move || {
        let el = textarea.get_untracked();
        let caret = el.as_ref().and_then(|e| e.selection_start().ok().flatten()).unwrap_or(0);
        let found = mention_query(&text.get_untracked(), caret);
        let same = mention.with_untracked(|m| m.as_ref().map(|m| m.1.clone())) == found.as_ref().map(|f| f.1.clone());
        if !same { mention_i.set(0); }
        mention.set(found);
    };
    let pick = move |u: User| {
        let Some((at, q)) = mention.get_untracked() else { return };
        let cur = text.get_untracked();
        let end = (at + 1 + q.len()).min(cur.len());
        let ins = format!("@{} ", u.name);
        let next = format!("{}{}{}", &cur[..at], ins, &cur[end..]);
        let pos = (cur[..at].encode_utf16().count() + ins.encode_utf16().count()) as u32;
        text.set(next);
        mention.set(None);
        if let Some(e) = textarea.get_untracked() { let _ = e.focus(); let _ = e.set_selection_range(pos, pos); }
    };

    let tabs: [(&'static str, &'static str, usize); 3] = [("comments", "Comments", comment_n), ("activity", "Activity", activity_n), ("files", "Files", files_n)];
    let up_id = StoredValue::new(task_id.clone());
    let upload = move |list: Vec<web_sys::File>| up_id.with_value(|id| upload_files(id, pending, seq, list));
    let remove_pending = move |key: u32| {
        let id = pending.with_untracked(|p| p.iter().find(|x| x.key == key).and_then(|x| x.id.clone()));
        pending.update(|p| p.retain(|x| x.key != key));
        if let Some(id) = id {
            spawn_local(async move { let _ = api::post::<Value, _>(&format!("/api/boards/comment-files/{id}/discard"), &json!({})).await; });
        }
    };
    view! {
        <div id="task-panel" class=move || if dragging.get() { "md:w-[380px] shrink-0 flex flex-col bg-surface-2 border-t md:border-t-0 border-line relative ring-2 ring-inset ring-focus" } else { "md:w-[380px] shrink-0 flex flex-col bg-surface-2 border-t md:border-t-0 border-line relative" }
            on:dragover=move |e: web_sys::DragEvent| {
                if e.data_transfer().is_some_and(|d| d.types().includes(&"Files".into(), 0)) { e.prevent_default(); dragging.set(true); }
            }
            on:dragleave=move |e: web_sys::DragEvent| { if e.current_target() == e.target() { dragging.set(false); } }
            on:drop=move |e: web_sys::DragEvent| {
                let files = file_list(e.data_transfer().and_then(|d| d.files()));
                if files.is_empty() { return; }
                e.prevent_default();
                dragging.set(false);
                tab.set("comments");
                upload(files);
            }>
            <div class="px-6 pt-6">
                <div class="flex gap-4" role="tablist" aria-label="Task panel">
                    {tabs.into_iter().map(|(k, label, n)| view! {
                        <button role="tab" id=format!("tp-{k}") aria-selected=move || (tab.get() == k).to_string() aria-controls=format!("tp-{k}-panel") on:click=move |_| tab.set(k)
                            class=move || if tab.get() == k { "relative h-11 flex items-center gap-1.5 pb-2.5 text-xs leading-[1.3] font-medium text-fg" } else { "relative h-11 flex items-center gap-1.5 pb-2.5 text-xs leading-[1.3] font-medium text-muted hover:text-fg" }>
                            {label}
                            <span class=move || if tab.get() == k { "min-w-5 text-center rounded-full px-1.5 py-px text-xs leading-[1.5] font-normal tabular-nums bg-brand text-white" } else { "min-w-5 text-center rounded-full px-1.5 py-px text-xs leading-[1.5] font-normal tabular-nums bg-surface text-muted" }>{n}</span>
                            <Show when=move || tab.get() == k><span class="absolute inset-x-0 bottom-[7px] h-0.5 bg-brand" aria-hidden="true"></span></Show>
                        </button>
                    }).collect_view()}
                </div>
            </div>

            <div id="tp-activity-panel" class=move || if tab.get() == "activity" { "flex-1 overflow-y-auto px-6 pt-[7px] pb-8" } else { "flex-1 overflow-y-auto px-6 pt-[7px] pb-8 hidden" } role="tabpanel" aria-labelledby="tp-activity">
                <ActivityLog items=d.with_value(|d| d.activity.clone()) />
            </div>

            <Show when=move || tab.get() == "files">
                <div id="tp-files-panel" class="flex-1 overflow-y-auto px-6 pt-3 pb-8" role="tabpanel" aria-labelledby="tp-files">
                    {if files.is_empty() {
                        view! { <p class="text-xs text-muted">"No files yet. Drop files on the comments to attach them."</p> }.into_any()
                    } else {
                        view! { <ul class="space-y-2">{files.clone().into_iter().map(|(f, by, at)| view! { <li><FileCard f=f sub=Some(format!("{by} · {}", ui::ago(&at))) /></li> }).collect_view()}</ul> }.into_any()
                    }}
                </div>
            </Show>

            <Show when=move || tab.get() == "comments">
                <div id="tp-comments-panel" class="flex-1 overflow-y-auto px-6 pt-[7px]" role="tabpanel" aria-labelledby="tp-comments">
                    <div class="flex flex-wrap gap-x-1.5 mb-1" role="group" aria-label="Comment filters">
                        {[("Newest first", newest), ("Unresolved", unresolved), ("Mentions me", mentions_only)].into_iter().map(|(label, sig)| view! {
                            <button aria-pressed=move || sig.get().to_string() on:click=move |_| sig.update(|v| *v = !*v) class="group/chip h-11 flex items-center">
                                <span class=move || chip(sig.get())>{label}</span>
                            </button>
                        }).collect_view()}
                    </div>
                    <div class="space-y-4 pb-4">
                        {
                            let shared = shared.clone();
                            let me = me.clone();
                            let my_name = my_name.clone();
                            move || {
                                let all = d.with_value(|d| d.comments.clone());
                                let name = my_name();
                                let mentions = |c: &Comment| !name.is_empty() && c.body.contains(&format!("@{name}"));
                                let replies = |id: &str| all.iter().filter(|c| c.parent_id.as_deref() == Some(id)).cloned().collect::<Vec<_>>();
                                let mut threads: Vec<Comment> = all.iter().filter(|c| c.parent_id.is_none())
                                    .filter(|t| !unresolved.get() || t.resolved_at.is_none())
                                    .filter(|t| !mentions_only.get() || mentions(t) || replies(&t.id).iter().any(|r| mentions(r)))
                                    .cloned().collect();
                                if newest.get() { threads.reverse(); }
                                if threads.is_empty() {
                                    let msg = if mentions_only.get() { "No comments mention you." } else if unresolved.get() && !all.is_empty() { "Every thread is resolved." } else { "No comments yet." };
                                    return view! { <p class="text-xs text-muted">{msg}</p> }.into_any();
                                }
                                threads.into_iter().map(|t| {
                                    let rs = replies(&t.id);
                                    let (tid, tname, resolved) = (t.id.clone(), t.author.clone(), t.resolved_at.is_some());
                                    let (tid2, tname2) = (tid.clone(), tname.clone());
                                    view! {
                                        <div class=if resolved { "opacity-70" } else { "" }>
                                            <CommentItem c=t top=true shared=shared.clone() users=users me=me.clone()
                                                reply=Callback::new(move |_| reply_to.set(Some((tid.clone(), tname.clone()))))
                                                resolve=Some(Callback::new({ let tid = tid2.clone(); move |_| write(format!("/api/comments/{tid}/resolve"), json!({ "resolved": !resolved }), false) }))
                                                react=Callback::new({ let tid = tid2.clone(); move |e: String| write(format!("/api/comments/{tid}/react"), json!({ "emoji": e }), false) })
                                                edit=Callback::new({ let tid = tid2.clone(); move |body: String| write(format!("/api/comments/{tid}/edit"), json!({ "body": body }), false) })
                                                delete=Callback::new({ let tid = tid2.clone(); move |_| write(format!("/api/comments/{tid}/delete"), json!({}), false) }) />
                                            {(!rs.is_empty()).then(|| view! {
                                                <div class="pl-8 mt-3 space-y-3">
                                                    {rs.into_iter().map(|r| {
                                                        let rid = r.id.clone();
                                                        let (rid2, rid3) = (rid.clone(), rid.clone());
                                                        let (tid, tname) = (tid2.clone(), tname2.clone());
                                                        view! {
                                                            <CommentItem c=r top=false shared=shared.clone() users=users me=me.clone()
                                                                reply=Callback::new(move |_| reply_to.set(Some((tid.clone(), tname.clone()))))
                                                                resolve=None
                                                                react=Callback::new(move |e: String| write(format!("/api/comments/{rid}/react"), json!({ "emoji": e }), false))
                                                                edit=Callback::new(move |body: String| write(format!("/api/comments/{rid2}/edit"), json!({ "body": body }), false))
                                                                delete=Callback::new(move |_| write(format!("/api/comments/{rid3}/delete"), json!({}), false)) />
                                                        }
                                                    }).collect_view()}
                                                </div>
                                            })}
                                        </div>
                                    }
                                }).collect_view().into_any()
                            }
                        }
                    </div>
                </div>

                <form class="p-6 pt-3 space-y-2" on:submit={ let send = send.clone(); move |e: leptos::ev::SubmitEvent| { e.prevent_default(); send(); } }>
                    {shared.clone().map(|org| view! {
                        <div class="seg w-fit" role="radiogroup" aria-label="Comment visibility">
                            <button type="button" role="radio" aria-checked=move || (!visible.get()).to_string() on:click=move |_| visible.set(false)
                                class=move || if !visible.get() { "seg-item bg-surface text-fg" } else { "seg-item text-muted" }>"Internal"</button>
                            <button type="button" role="radio" aria-checked=move || visible.get().to_string() on:click=move |_| visible.set(true)
                                class=move || if visible.get() { "seg-item seg-on" } else { "seg-item text-muted" }>{format!("Visible to {org}")}</button>
                        </div>
                    })}
                    {shared.clone().filter(|_| d.with_value(|d| d.client_hidden)).map(|org| view! {
                        <Show when=move || visible.get()>
                            <p class="text-xs leading-[1.5] text-warning">{format!("This task is hidden from {org}, so they won’t see the comment until the task is shared.")}</p>
                        </Show>
                    })}
                    {move || reply_to.get().map(|(_, name)| view! {
                        <p class="flex items-center gap-2 text-xs leading-[1.5] text-muted">{format!("Replying to {name}")}
                            <button type="button" class="size-6 grid place-items-center rounded-full hover:bg-hover" aria-label="Cancel reply" on:click=move |_| reply_to.set(None)>
                                <Svg html=lucide(lucide::X, "size-3") />
                            </button>
                        </p>
                    })}
                    <div class="rounded-lg border border-line bg-surface focus-within:border-focus">
                        <textarea id="task-comment" node_ref=textarea class="w-full bg-transparent px-3 pt-3 text-sm leading-[1.5] outline-none resize-none placeholder:text-faint min-h-[52px]" rows="2"
                            placeholder=move || if reply_to.with(|r| r.is_some()) { "Write a reply… @ to mention" } else { "Write a comment… @ to mention" }
                            aria-label=move || if reply_to.with(|r| r.is_some()) { "Write a reply" } else { "Write a comment" }
                            role="combobox" aria-autocomplete="list" aria-controls="mention-list" aria-expanded=move || (!matches().is_empty()).to_string()
                            aria-activedescendant=move || (!matches().is_empty()).then(|| format!("mention-{}", mention_i.get()))
                            prop:value=text on:input=move |e| { text.set(event_target_value(&e)); check_mention(); }
                            on:click=move |_| check_mention() on:blur=move |_| set_timeout(move || { mention.try_set(None); }, std::time::Duration::from_millis(150))
                            on:paste=move |e: web_sys::ClipboardEvent| {
                                let files = file_list(e.clipboard_data().and_then(|d| d.files()));
                                if !files.is_empty() { e.prevent_default(); upload(files); }
                            }
                            on:keydown={ let send = send.clone(); move |e: leptos::ev::KeyboardEvent| {
                                let list = matches();
                                if !list.is_empty() {
                                    match e.key().as_str() {
                                        "ArrowDown" => { e.prevent_default(); mention_i.update(|i| *i = (*i + 1) % list.len()); return; }
                                        "ArrowUp" => { e.prevent_default(); mention_i.update(|i| *i = (*i + list.len() - 1) % list.len()); return; }
                                        "Enter" | "Tab" => { e.prevent_default(); let i = mention_i.get_untracked().min(list.len() - 1); pick(list[i].clone()); return; }
                                        "Escape" => { e.prevent_default(); e.stop_propagation(); mention.set(None); return; }
                                        _ => {}
                                    }
                                }
                                if e.key() == "Enter" && !e.shift_key() { e.prevent_default(); send(); }
                                if e.key() == "Escape" && reply_to.with_untracked(|r| r.is_some()) { e.stop_propagation(); reply_to.set(None); }
                            } }></textarea>
                        {move || { let list = matches(); (!list.is_empty()).then(|| view! {
                            <ul id="mention-list" role="listbox" aria-label="People" class="mx-1.5 mb-1 rounded-lg bg-surface-2 p-1 shadow-lg max-h-[240px] overflow-y-auto">
                                {list.into_iter().enumerate().map(|(i, u)| {
                                    let u2 = u.clone();
                                    view! {
                                        <li id=format!("mention-{i}") role="option" aria-selected=move || (mention_i.get() == i).to_string()
                                            class=move || if mention_i.get() == i { "flex items-center gap-2 px-2 min-h-11 rounded cursor-pointer text-sm bg-hover" } else { "flex items-center gap-2 px-2 min-h-11 rounded cursor-pointer text-sm hover:bg-hover" }
                                            on:mousedown=move |e| { e.prevent_default(); pick(u2.clone()); }>
                                            <span class="size-6 rounded-full bg-[#4a4a4a] text-[10px] font-semibold grid place-items-center shrink-0" aria-hidden="true">{initials(&u.name)}</span>
                                            <span class="truncate">{u.name.clone()}</span>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }) }}
                        <Show when=move || pending.with(|p| !p.is_empty())>
                            <ul class="px-3 pb-1 flex flex-wrap gap-1.5" aria-label="Attachments">
                                <For each=move || pending.get() key=|p| (p.key, p.uploading, p.error.is_some()) let:p>
                                    <li class=if p.error.is_some() { "flex items-center gap-1 rounded-full border px-2 h-7 text-xs max-w-full border-delayed text-delayed" } else { "flex items-center gap-1 rounded-full border px-2 h-7 text-xs max-w-full border-line text-fg" }
                                        title=p.error.clone().unwrap_or(p.name.clone())>
                                        <Svg html=lucide(lucide::PAPERCLIP, "size-3 shrink-0") /><span class="truncate max-w-[160px]">{p.name.clone()}</span>
                                        {p.uploading.then(|| view! { <span class="text-muted">"…"</span> })}
                                        <button type="button" class="size-5 grid place-items-center rounded-full hover:bg-hover" aria-label=format!("Remove {}", p.name) on:click=move |_| remove_pending(p.key)>
                                            <Svg html=lucide(lucide::X, "size-3") />
                                        </button>
                                    </li>
                                </For>
                            </ul>
                        </Show>
                        <div class="flex items-center gap-0.5 px-1.5 pb-1.5 relative">
                            <input node_ref=file_input type="file" multiple hidden on:change=move |e| {
                                let i: web_sys::HtmlInputElement = event_target(&e);
                                upload(file_list(i.files()));
                                i.set_value("");
                            } />
                            <ToolButton label="Attach files" on_click=Callback::new(move |_| if let Some(i) = file_input.get_untracked() { i.click(); }) icon=lucide::PAPERCLIP expanded=None />
                            <ToolButton label="Mention someone" on_click=Callback::new(move |_| { insert("@"); check_mention(); }) icon=lucide::AT_SIGN expanded=None />
                            <ToolButton label="Insert emoji" on_click=Callback::new(move |_| emoji_open.update(|v| *v = !*v)) icon=lucide::SMILE expanded=Some(emoji_open) />
                            <Show when=move || emoji_open.get()>
                                <div role="menu" aria-label="Emoji" class="absolute bottom-full left-0 mb-1 z-10 flex gap-0.5 rounded-xl border border-line-strong bg-surface-2 p-1 shadow-lg">
                                    {REACTIONS.iter().map(|e| view! {
                                        <button type="button" role="menuitem" class="size-9 grid place-items-center rounded hover:bg-hover text-base" on:click=move |_| { insert(e); emoji_open.set(false); }>{*e}</button>
                                    }).collect_view()}
                                </div>
                            </Show>
                            <button class="ml-auto btn-primary btn-sm" disabled=move || text.with(|t| t.trim().is_empty()) && !pending.with(|p| p.iter().any(|x| x.id.is_some()))>"Send"</button>
                        </div>
                    </div>
                    <p class="text-xs leading-[1.5] text-muted [@media(pointer:coarse)]:hidden">"Enter to send · Shift + Enter new line · drop files to attach"</p>
                </form>
            </Show>
        </div>
    }
}

#[component]
fn ToolButton(label: &'static str, on_click: Callback<()>, icon: &'static str, expanded: Option<RwSignal<bool>>) -> impl IntoView {
    view! {
        <button type="button" class="size-9 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover" aria-label=label title=label
            aria-expanded=move || expanded.map(|e| e.get().to_string()) on:click=move |_| on_click.run(())>
            <Svg html=lucide(icon, "size-4") />
        </button>
    }
}

#[component]
fn CommentItem(
    c: Comment,
    top: bool,
    shared: Option<String>,
    users: Signal<Vec<User>>,
    me: String,
    reply: Callback<()>,
    resolve: Option<Callback<()>>,
    react: Callback<String>,
    /// Your own comment: change its text / delete it.
    edit: Callback<String>,
    delete: Callback<()>,
) -> impl IntoView {
    let picker = RwSignal::new(false);
    let own = c.author_id == me;
    let menu_open = RwSignal::new(false);
    let editing = RwSignal::new(false);
    let confirm_del = RwSignal::new(false);
    let draft = RwSignal::new(c.body.clone());
    let body0 = StoredValue::new(c.body.clone());
    let is_client = c.author_role == "CLIENT";
    let groups: Vec<(&'static str, Vec<String>)> = REACTIONS
        .iter()
        .map(|e| (*e, c.reactions.iter().filter(|r| r.emoji == *e).map(|r| r.user_id.clone()).collect::<Vec<_>>()))
        .filter(|g| !g.1.is_empty())
        .collect();
    let names = move |ids: &[String]| users.with(|u| ids.iter().map(|id| u.iter().find(|x| &x.id == id).map(|x| x.name.clone()).unwrap_or("Client".into())).collect::<Vec<_>>().join(", "));
    let resolved = c.resolved_at.is_some();
    view! {
        <div class="flex gap-2.5">
            <Avatar name=c.author.clone() size=24 photo=c.author_photo.clone() />
            <div class="flex-1 min-w-0">
                <p class="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs">
                    <span class="font-medium leading-[1.3] text-fg truncate">{c.author.clone()}</span>
                    <span class="leading-[1.5] text-faint whitespace-nowrap">{ui::ago(&c.created_at)}</span>
                    {shared.clone().map(|org| if is_client {
                        view! { <span class="tag-progress">{org}</span> }.into_any()
                    } else if c.internal {
                        view! { <span class="tag-neutral" title=format!("Only your team sees this — not {org}")>"Internal"</span> }.into_any()
                    } else {
                        view! { <span class="tag-progress" title=format!("{org} can see this comment")>{format!("Visible to {org}")}</span> }.into_any()
                    })}
                    {(top && resolved).then(|| view! { <span class="tag-done">"Resolved"</span> })}
                    {c.edited_at.is_some().then(|| view! { <span class="leading-[1.5] text-faint" title=c.edited_at.clone().map(|e| format!("Edited {}", ui::ago(&e)))>"· edited"</span> })}
                    {own.then(|| view! {
                        <span class="relative ml-auto">
                            <button type="button" class="size-8 -my-2 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover" aria-label="Comment actions" aria-haspopup="menu"
                                aria-expanded=move || menu_open.get().to_string() on:click=move |_| menu_open.update(|v| *v = !*v)>
                                <Svg html=ui::fill(fill::DOTS, "size-3.5") />
                            </button>
                            <Show when=move || menu_open.get()>
                                <div role="menu" aria-label="Comment" class="absolute right-0 top-full mt-1 z-20 w-[140px] rounded-xl bg-surface p-1 shadow-lg">
                                    <button type="button" role="menuitem" class="w-full px-2.5 min-h-11 rounded text-left text-xs hover:bg-hover"
                                        on:click=move |_| { menu_open.set(false); draft.set(body0.get_value()); editing.set(true); }>"Edit"</button>
                                    <button type="button" role="menuitem" class="w-full px-2.5 min-h-11 rounded text-left text-xs text-delayed hover:bg-hover"
                                        on:click=move |_| { menu_open.set(false); confirm_del.set(true); }>"Delete"</button>
                                </div>
                            </Show>
                        </span>
                    })}
                </p>
                <Show when=move || confirm_del.get()>
                    <div role="alert" class="mt-1.5 rounded-lg bg-surface px-3 py-2 flex flex-wrap items-center gap-2 text-xs">
                        <span class="flex-1">"Delete this comment?"</span>
                        <button type="button" class="btn-ghost btn-sm" on:click=move |_| confirm_del.set(false)>"Cancel"</button>
                        <button type="button" class="btn-secondary btn-sm text-delayed" autofocus on:click=move |_| { confirm_del.set(false); delete.run(()); }>"Delete"</button>
                    </div>
                </Show>
                <Show when=move || editing.get() fallback={
                    let body = c.body.clone();
                    move || (!body.is_empty()).then(|| view! {
                        <p class="text-xs leading-[1.5] text-fg whitespace-pre-wrap mt-1.5 break-words"><Mentions body=body.clone() users=users /></p>
                    })
                }>
                    <form class="mt-1.5 space-y-2" on:submit=move |e: leptos::ev::SubmitEvent| {
                        e.prevent_default();
                        let v = draft.get_untracked();
                        if v.trim().is_empty() { return; }
                        editing.set(false);
                        if v.trim() != body0.get_value().trim() { edit.run(v); }
                    }>
                        <textarea class="input min-h-[72px] text-xs" aria-label="Edit comment" use:focus_now prop:value=draft
                            on:input=move |e| draft.set(event_target_value(&e))
                            on:keydown=move |e: leptos::ev::KeyboardEvent| if e.key() == "Escape" { e.stop_propagation(); editing.set(false); }></textarea>
                        <div class="flex justify-end gap-2">
                            <button type="button" class="btn-ghost btn-sm" on:click=move |_| editing.set(false)>"Cancel"</button>
                            <button class="btn-primary btn-sm" disabled=move || draft.with(|d| d.trim().is_empty())>"Save"</button>
                        </div>
                    </form>
                </Show>
                {(!c.attachments.is_empty()).then(|| view! {
                    <div class="mt-2 space-y-1.5">{c.attachments.clone().into_iter().map(|a| view! { <FileCard f=a sub=None /> }).collect_view()}</div>
                })}
                <div class="flex flex-wrap items-center gap-1 mt-1.5">
                    {groups.into_iter().map(|(e, who)| {
                        let mine = who.contains(&me);
                        view! {
                            <button type="button" aria-pressed=mine.to_string() on:click=move |_| react.run(e.to_string())
                                title=names(&who) aria-label=format!("{e} {}{}", who.len(), if mine { ", including you" } else { "" })
                                class=if mine { "h-7 px-2 rounded-full border text-xs flex items-center gap-1 border-selected bg-brand-subtle text-brand-text" } else { "h-7 px-2 rounded-full border text-xs flex items-center gap-1 border-line bg-surface text-fg hover:bg-hover" }>
                                <span aria-hidden="true">{e}</span><span class="tabular-nums">{who.len()}</span>
                            </button>
                        }
                    }).collect_view()}
                    <span class="relative">
                        <button type="button" class="h-7 w-8 grid place-items-center rounded-full border border-line bg-surface text-muted hover:text-fg" aria-label="Add reaction"
                            aria-expanded=move || picker.get().to_string() on:click=move |_| picker.update(|v| *v = !*v)>
                            <Svg html=lucide(lucide::SMILE_PLUS, "size-3.5") />
                        </button>
                        <Show when=move || picker.get()>
                            <div role="menu" aria-label="Reactions" class="absolute left-0 top-full mt-1 z-10 flex gap-0.5 rounded-xl border border-line-strong bg-surface-2 p-1 shadow-lg">
                                {REACTIONS.iter().map(|e| view! {
                                    <button type="button" role="menuitem" class="size-8 grid place-items-center rounded hover:bg-hover" on:click=move |_| { picker.set(false); react.run(e.to_string()); }>{*e}</button>
                                }).collect_view()}
                            </div>
                        </Show>
                    </span>
                </div>
                <p class="flex items-center gap-1 mt-1 text-xs leading-[1.5]">
                    <button type="button" class="text-brand-text hover:underline min-h-6" on:click=move |_| reply.run(())>{if top { "Reply" } else { "Reply in thread" }}</button>
                    {resolve.map(|r| view! {
                        <span class="text-faint" aria-hidden="true">"·"</span>
                        <button type="button" class="text-muted hover:text-fg hover:underline min-h-6 flex items-center gap-1" on:click=move |_| r.run(())>
                            {if resolved { "Reopen".into_any() } else { view! { <Svg html=lucide(lucide::CIRCLE_CHECK, "size-3") />"Resolve" }.into_any() }}
                        </button>
                    })}
                </p>
            </div>
        </div>
    }
}

/// @Full Name mentions of workspace people as brand chips.
#[component]
fn Mentions(body: String, users: Signal<Vec<User>>) -> impl IntoView {
    let mut names: Vec<String> = users.with_untracked(|u| u.iter().map(|x| x.name.clone()).collect());
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut parts: Vec<(bool, String)> = vec![];
    let mut rest = body.as_str();
    'outer: while !rest.is_empty() {
        if let Some(at) = rest.find('@') {
            for n in &names {
                if rest[at + 1..].starts_with(n.as_str()) {
                    if at > 0 {
                        parts.push((false, rest[..at].to_string()));
                    }
                    parts.push((true, format!("@{n}")));
                    rest = &rest[at + 1 + n.len()..];
                    continue 'outer;
                }
            }
            parts.push((false, rest[..at + 1].to_string()));
            rest = &rest[at + 1..];
        } else {
            parts.push((false, rest.to_string()));
            break;
        }
    }
    parts
        .into_iter()
        .map(|(m, s)| if m { view! { <span class="rounded bg-brand-subtle text-brand-text px-1">{s}</span> }.into_any() } else { s.into_any() })
        .collect_view()
}

fn fmt_bytes(n: i64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    }
}

#[component]
fn FileCard(f: File, sub: Option<String>) -> impl IntoView {
    let label = f.name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).unwrap_or_else(|| f.mime.split('/').last().unwrap_or("FILE").to_uppercase());
    let url = format!("/api/boards/comment-files/{}?download=1", f.id);
    view! {
        <a href=url download=f.name.clone() class="group/file flex items-center gap-3 rounded-lg border border-line bg-surface px-3 py-2 hover:border-line-strong" title=f.name.clone()>
            {if f.kind == "IMAGE" {
                view! { <img src=format!("/api/boards/comment-files/{}", f.id) alt="" loading="lazy" class="size-9 rounded object-cover shrink-0" /> }.into_any()
            } else {
                view! { <span class="size-9 shrink-0 grid place-items-center rounded bg-delayed-bg text-delayed text-xs font-semibold" aria-hidden="true">{label.clone()}</span> }.into_any()
            }}
            <span class="flex-1 min-w-0 leading-[1.5]">
                <span class="block truncate text-xs font-semibold text-fg">{f.name.clone()}</span>
                <span class="block text-xs text-muted truncate">{sub.unwrap_or(format!("{} · {label}", fmt_bytes(f.size)))}</span>
            </span>
            <Svg html=lucide(lucide::DOWNLOAD, "size-4 text-muted group-hover/file:text-fg shrink-0") />
        </a>
    }
}

// ---------- activity ----------

fn q(v: &Value) -> String { format!("“{}”", v.as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() })) }
fn s(v: &Value) -> String { v.as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() }) }

enum Ico {
    L(&'static str),
    F((&'static str, &'static str)),
}

/// The words for one history entry (ActivityLog.tsx describe()).
fn describe(a: &Activity) -> (Ico, String) {
    let null = Value::Null;
    let d = a.data.as_ref().unwrap_or(&null);
    let g = |k: &str| d.get(k).cloned().unwrap_or(Value::Null);
    let has = |k: &str| !g(k).is_null() && g(k) != Value::String(String::new()) && g(k) != Value::Bool(false) && g(k) != json!(0);
    match a.kind_of.as_str() {
        "CREATED" => (Ico::L(lucide::PLUS), if has("column") { format!("created this task in {}", s(&g("column"))) } else { "created this task".into() }),
        "MOVED" => (Ico::L(lucide::KANBAN), format!("moved {} → {}", s(&g("from")), s(&g("to")))),
        "ASSIGNED" => (Ico::L(lucide::USER_PLUS), format!("assigned {}", s(&g("to")))),
        "UNASSIGNED" => (Ico::L(lucide::USER_PLUS), "removed the assignee".into()),
        "PRIORITY" => (Ico::L(lucide::PENCIL), format!("changed priority {} → {}", cap(&s(&g("from"))), cap(&s(&g("to"))))),
        "DUE" => (Ico::F(fill::CALENDAR), if has("to") { format!("set due date {}", ui::d_mmm(&s(&g("to")))) } else { "cleared the due date".into() }),
        "START" => (Ico::F(fill::CALENDAR), if has("to") { format!("set start date {}", ui::d_mmm(&s(&g("to")))) } else { "cleared the start date".into() }),
        "ESTIMATE" => (
            Ico::F(fill::CLOCK),
            if has("to") { format!("set estimate {} h", ((g("to").as_f64().unwrap_or(0.0) / 60.0) * 100.0).round() / 100.0) } else { "cleared the estimate".into() },
        ),
        "TITLE" => (Ico::L(lucide::PENCIL), format!("renamed the task to {}", q(&g("to")))),
        "LABELS" => (Ico::L(lucide::TAG), if has("to") { format!("set labels {}", s(&g("to"))) } else { "cleared the labels".into() }),
        "DESCRIPTION" => (Ico::L(lucide::PENCIL), "edited the description".into()),
        "BLOCKER" => (Ico::L(lucide::TRIANGLE_ALERT), if has("to") { format!("added a blocker {}", q(&g("to"))) } else { "cleared the blocker".into() }),
        "COMMENTED" => {
            let t = s(&g("text"));
            let short: String = t.chars().take(40).collect();
            (Ico::F(fill::MESSAGE), format!("commented “{short}{}”", if t.chars().count() > 40 { "…" } else { "" }))
        }
        "CHECKED" => (Ico::F(fill::SQUARE_CHECK), format!("checked {}", q(&g("text")))),
        "UNCHECKED" => (Ico::L(lucide::SQUARE), format!("unchecked {}", q(&g("text")))),
        "CHECKLIST_ADDED" => (Ico::F(fill::SQUARE_CHECK), format!("added {} to the checklist", q(&g("text")))),
        "CHECKLIST_REMOVED" => (Ico::L(lucide::SQUARE), format!("removed {} from the checklist", q(&g("text")))),
        "AUTOMATION" => (Ico::L(lucide::ZAP), format!("{} ran · {}", q(&g("rule")), s(&g("did")))),
        "RESTORED" => (Ico::L(lucide::UNDO_2), "restored this task from the Trash".into()),
        "ARCHIVED" => (Ico::L(lucide::ARCHIVE), "archived this task".into()),
        "UNARCHIVED" => (
            Ico::L(lucide::UNDO_2),
            if has("column") { format!("restored this task from the archive to {}", s(&g("column"))) } else { "restored this task from the archive".into() },
        ),
        "TIMER_STARTED" => (Ico::L(lucide::TIMER), "started the timer".into()),
        "LOGGED" => {
            let sec = g("sec").as_i64().unwrap_or(0);
            let m = if sec >= 3600 { ui::fmt_duration(sec, false) } else { format!("{} m", ((sec as f64 / 60.0).round() as i64).max(1)) };
            (Ico::F(fill::CLOCK), format!("logged {m} · {}", s(&g("how"))))
        }
        "CLIENT_VISIBILITY" => (Ico::L(lucide::SHIELD_CHECK), if has("hidden") { "hid this task from the client".into() } else { "shared this task with the client".into() }),
        _ => (Ico::L(lucide::PENCIL), "updated the task".into()),
    }
}

#[component]
fn ActivityLog(items: Vec<Activity>) -> impl IntoView {
    let filter = RwSignal::new("all");
    let any = !items.is_empty();
    let items = StoredValue::new(items);
    const FILTERS: [(&str, &str); 4] = [("all", "All"), ("change", "Changes"), ("time", "Time"), ("comment", "Comments")];
    view! {
        <div>
            <div class="flex flex-wrap gap-x-2 -my-2.5 mb-2.5" role="radiogroup" aria-label="Filter activity">
                {FILTERS.iter().map(|(k, label)| view! {
                    <button role="radio" aria-checked=move || (filter.get() == *k).to_string() on:click=move |_| filter.set(k) class="group/chip h-11 flex items-center">
                        <span class=move || chip(filter.get() == *k)>{*label}</span>
                    </button>
                }).collect_view()}
            </div>
            {move || {
                let f = filter.get();
                let shown: Vec<Activity> = items.with_value(|i| i.iter().filter(|a| f == "all" || a.kind == f).cloned().collect());
                if shown.is_empty() {
                    return view! { <p class="text-xs text-muted">"Nothing here yet."</p> }.into_any();
                }
                let mut groups: Vec<(String, Vec<Activity>)> = vec![];
                for a in shown {
                    let label = ui::day_label(&a.at);
                    match groups.last_mut() {
                        Some(g) if g.0 == label => g.1.push(a),
                        _ => groups.push((label, vec![a])),
                    }
                }
                view! {
                    <div class="space-y-5">
                        {groups.into_iter().map(|(label, list)| view! {
                            <section>
                                <h4 class="eyebrow text-xs mb-3">{label}</h4>
                                <ol class="space-y-3">
                                    {list.into_iter().map(|a| {
                                        let (icon, text) = describe(&a);
                                        let svg = match icon { Ico::L(b) => lucide(b, "size-3"), Ico::F(f) => ui::fill(f, "size-3") };
                                        view! {
                                            <li class="flex gap-3" data-id=a.id.clone()>
                                                <span class=if a.kind_of == "AUTOMATION" { "size-6 shrink-0 rounded-full grid place-items-center bg-brand-subtle text-brand-soft" } else { "size-6 shrink-0 rounded-full grid place-items-center bg-hover text-subtle" }>
                                                    <Svg html=svg />
                                                </span>
                                                <div class="min-w-0 text-xs leading-[1.65]">
                                                    <p class="text-muted"><span class="font-semibold text-fg">{a.actor.clone()}</span>" "{text}</p>
                                                    <p class="text-faint">{ui::hh_mm(&a.at)}</p>
                                                </div>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ol>
                            </section>
                        }).collect_view()}
                    </div>
                }.into_any()
            }}
            {any.then(|| view! {
                <p class="mt-6 flex items-center gap-2 text-xs text-muted"><Svg html=lucide(lucide::SHIELD_CHECK, "size-3.5 shrink-0") />"Full history is kept — entries can’t be edited or deleted."</p>
            })}
        </div>
    }
}
