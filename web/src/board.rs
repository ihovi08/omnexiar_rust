//! A project's page: its boards as pills, and the open board's Kanban columns (src/components/boards/BoardView.tsx,
//! BoardBar.tsx). Opening a project opens its first board; tasks live on boards, never on the project itself.
use crate::projects::{ColorPicker, Modal, BOARD_COLORS};
use crate::task::{self, TaskActions, TaskDrawer};
use crate::fill;
use crate::ui::{self, toasts, Svg};
use chrono::TimeZone;
use crate::{api, icons, Icon, Me};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use leptos_router::NavigateOptions;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Deserialize)]
struct Page {
    project: Project,
    boards: Vec<Pill>,
    board: Option<Board>,
    #[serde(rename = "canEdit")]
    can_edit: bool,
    users: Vec<task::User>,
    /// The task my timer is running on, if any.
    #[serde(default)]
    running: Option<String>,
    #[serde(default)]
    archive: ArchiveInfo,
}

/// Whether the open board or its project is archived (read-only), and whether I may restore it.
#[derive(Clone, Default, Deserialize)]
struct ArchiveInfo {
    board: bool,
    project: bool,
    #[serde(rename = "canManage")]
    can_manage: bool,
}

/// Board / Table / Timeline (?view=table|timeline; Board has no parameter).
#[derive(Clone, Copy, PartialEq)]
enum View {
    Kanban,
    Table,
    Timeline,
}
/// What the page shows; kept across reloads so a refresh after an edit doesn't reset it.
#[derive(Clone, Copy)]
struct ViewState {
    view: RwSignal<View>,
    filter: RwSignal<String>,
    mine: RwSignal<bool>,
    /// Timeline zoom (?zoom=weeks).
    weeks: RwSignal<bool>,
}

mod timeline;
mod settings;
mod menu;
mod card;
use menu::BoardMenu;
use card::{Card, CardCtx};

/// Sets or clears one query parameter without a navigation, keeping the others (view, task).
fn replace_query(key: &str, val: Option<&str>) {
    let w = window();
    let loc = w.location();
    let path = loc.pathname().unwrap_or_default();
    let search = loc.search().unwrap_or_default();
    let mut pairs: Vec<String> = search
        .trim_start_matches('?')
        .split('&')
        .filter(|p| !p.is_empty() && p.split('=').next() != Some(key))
        .map(str::to_string)
        .collect();
    if let Some(v) = val {
        pairs.push(format!("{key}={v}"));
    }
    let url = if pairs.is_empty() { path } else { format!("{path}?{}", pairs.join("&")) };
    if let Ok(h) = w.history() {
        let _ = h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&url));
    }
}

/// Opens a task's drawer (cards, archived list).
#[derive(Clone, Copy)]
struct OpenTask(Callback<String>);
/// The task open in the modal (its card shows as selected).
#[derive(Clone, Copy)]
struct OpenId(RwSignal<Option<String>>);
/// The column whose quick-add form is open.
#[derive(Clone, Copy)]
struct AddingIn(RwSignal<Option<String>>);
#[derive(Clone, Copy)]
struct SettingsOpen(RwSignal<bool>);
/// People who can be assigned (quick-add @name).
#[derive(Clone, Copy)]
struct BoardUsers(Signal<Vec<task::User>>);

/// PRIORITY_STYLE (src/lib/constants.ts).
fn priority_tone(p: &str) -> &'static str {
    match p {
        "LOW" => "bg-new-bg text-muted",
        "HIGH" => "bg-warning-bg text-warning",
        "URGENT" => "bg-delayed-bg text-delayed",
        _ => "bg-progress-bg text-progress",
    }
}
#[derive(Clone, Deserialize)]
struct Project {
    id: String,
    name: String,
}
#[derive(Clone, Deserialize)]
struct Pill {
    id: String,
    name: String,
    color: String,
    total: i64,
    done: i64,
}
#[derive(Clone, Deserialize)]
struct Board {
    id: String,
    #[serde(default)]
    name: String,
    columns: Vec<Column>,
    archived: Vec<Archived>,
    #[serde(default)]
    fields: Vec<Field>,
    /// task id → field id → value
    #[serde(default, rename = "fieldValues")]
    field_values: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
    #[serde(default)]
    milestones: Vec<Milestone>,
}
#[derive(Clone, Deserialize)]
struct Field {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Column {
    id: String,
    name: String,
    color: String,
    logged_sec: i64,
    tasks: Vec<Task>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Task {
    id: String,
    title: String,
    priority: String,
    position: f64,
    assignee: Option<String>,
    #[serde(default)]
    assignee_photo: Option<String>,
    comments: i64,
    logged_sec: i64,
    #[serde(default)]
    due_date: Option<String>,
    #[serde(default)]
    estimate_minutes: Option<i64>,
    #[serde(default)]
    labels: Option<String>,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    column_id: String,
    #[serde(default)]
    assignee_id: Option<String>,
    #[serde(default)]
    status_note: Option<String>,
    #[serde(default)]
    checklist_total: i64,
    #[serde(default)]
    checklist_done: i64,
    #[serde(default)]
    has_description: bool,
}
#[derive(Clone, Deserialize)]
struct Milestone {
    id: String,
    title: String,
    date: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Archived {
    id: String,
    title: String,
    #[serde(default)]
    column_id: String,
    #[serde(default)]
    assignee: Option<String>,
    #[serde(default)]
    archived_at: Option<String>,
    #[serde(default)]
    archived_by: Option<String>,
}

/// "24h", "45m" (formatHoursCompact in src/lib/utils.ts).
fn hours_compact(sec: i64) -> String {
    let s = sec.max(0);
    if s < 3600 { format!("{}m", s / 60) } else { format!("{}h", (s as f64 / 3600.0).round() as i64) }
}
/// "24h 00m", "45m" (formatDuration).
fn duration(sec: i64) -> String {
    let s = sec.max(0);
    let (h, m) = (s / 3600, (s % 3600) / 60);
    if h > 0 { format!("{h}h {m:02}m") } else { format!("{m}m") }
}

/// The 28px progress ring on each board pill.
fn ring(done: i64, total: i64) -> impl IntoView {
    let circ = 2.0 * std::f64::consts::PI * 12.04;
    let dash = if total > 0 { circ * done as f64 / total as f64 } else { 0.0 };
    view! {
        <svg viewBox="0 0 28 28" class="size-7 shrink-0 -rotate-90" aria-hidden="true">
            <circle cx="14" cy="14" r="12.04" fill="none" stroke-width="3.92" class="stroke-hover"></circle>
            <circle cx="14" cy="14" r="12.04" fill="none" stroke-width="3.92" class="stroke-brand" stroke-linecap="round"
                stroke-dasharray=format!("{dash} {circ}")></circle>
        </svg>
    }
}

#[component]
pub fn BoardPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.with(|p| p.get("id").unwrap_or_default());
    let page = RwSignal::new(None::<Result<Page, String>>);
    let reload = RwSignal::new(0u32);
    let navigate = use_navigate();
    Effect::new(move |_| {
        reload.get();
        let asked = id();
        let navigate = navigate.clone();
        api::load::<Page>(&format!("/api/boards/{asked}"), move |r| match r {
                Ok(p) => {
                    // A project opens on its first board; keep the address on that board.
                    if let Some(b) = p.board.as_ref().filter(|b| b.id != asked) {
                        navigate(&format!("/boards/{}", b.id), NavigateOptions { replace: true, ..Default::default() });
                    }
                    // Reloading the same board: keep scroll positions and glide cards instead of jumping.
                    let same = page.with_untracked(|old| match (old, &p.board) {
                        (Some(Ok(o)), Some(b)) => o.board.as_ref().is_some_and(|ob| ob.id == b.id),
                        _ => false,
                    });
                    let snap = same.then(crate::flip::capture);
                    page.set(Some(Ok(p)));
                    if let Some(s) = snap { crate::flip::play(s); }
                }
                Err(e) if e.signed_out() => {}
                Err(e) => page.set(Some(Err(e.error))),
            });
    });
    let refresh = Callback::new(move |_| { reload.try_update(|n| *n += 1); });
    // Live (BoardView's board:changed): other people's changes show at once; after a dropped link, catch up.
    Effect::new(move |_| crate::live::join(format!("board:{}", id())));
    let live_reload = crate::live::debounced(move || { reload.try_update(|n| *n += 1); });
    crate::live::on(move |name, _| if name == "board:changed" || name == "connect" { live_reload() });

    // The open task lives in the address (?task=…), so links from notifications open it.
    let open = RwSignal::new(use_query_map().with_untracked(|q| q.get("task")));
    let set_open = move |t: Option<String>| {
        open.set(t.clone());
        replace_query("task", t.as_deref());
    };
    let state = ViewState {
        view: RwSignal::new(match use_query_map().with_untracked(|q| q.get("view")).as_deref() {
            Some("table") => View::Table,
            Some("timeline") => View::Timeline,
            _ => View::Kanban,
        }),
        filter: RwSignal::new(String::new()),
        mine: RwSignal::new(false),
        weeks: RwSignal::new(use_query_map().with_untracked(|q| q.get("zoom")).as_deref() == Some("weeks")),
    };
    provide_context(OpenTask(Callback::new(move |t| set_open(Some(t)))));
    provide_context(OpenId(open));
    let t = toasts();
    let post = move |path: String| async move { api::post::<serde_json::Value, _>(&path, &json!({})).await };
    let actions = TaskActions {
        // Delete moves the task to the board's Trash (30 days); the Undo toast stays until it's dismissed.
        delete: Callback::new(move |(id, title): (String, String)| {
            set_open(None);
            spawn_local(async move {
                match post(format!("/api/tasks/{id}/delete")).await {
                    Ok(v) => {
                        let trash = v["trashId"].as_str().unwrap_or_default().to_string();
                        t.action(format!("Moved “{title}” to Trash"), "Undo", true, move || {
                            let trash = trash.clone();
                            spawn_local(async move {
                                if let Err(e) = post(format!("/api/trash/{trash}/restore")).await {
                                    t.error(if e.error.is_empty() { "Couldn't restore the task".into() } else { e.error });
                                }
                                refresh.run(());
                            });
                        });
                    }
                    Err(e) if e.signed_out() => {}
                    Err(e) => t.error(if e.error.is_empty() { "Couldn't delete the task".into() } else { e.error }),
                }
                refresh.run(());
            });
        }),
        archive: Callback::new(move |(id, title): (String, String)| {
            set_open(None);
            spawn_local(async move {
                match post(format!("/api/tasks/{id}/archive")).await {
                    Ok(_) => t.action(format!("Archived “{title}”"), "Undo", false, move || {
                        let id = id.clone();
                        spawn_local(async move {
                            if let Err(e) = post(format!("/api/tasks/{id}/unarchive")).await {
                                t.error(if e.error.is_empty() { "Couldn't restore the task".into() } else { e.error });
                            }
                            refresh.run(());
                        });
                    }),
                    Err(e) if e.signed_out() => {}
                    Err(e) => t.error(if e.error.is_empty() { "Couldn't archive the task".into() } else { e.error }),
                }
                refresh.run(());
            });
        }),
        unarchive: Callback::new(move |(id, title): (String, String)| {
            spawn_local(async move {
                match post(format!("/api/tasks/{id}/unarchive")).await {
                    Ok(_) => t.info(format!("Restored “{title}”")),
                    Err(e) if e.signed_out() => {}
                    Err(e) => t.error(if e.error.is_empty() { "Couldn't restore the task".into() } else { e.error }),
                }
                refresh.run(());
            });
        }),
    };
    let users = Signal::derive(move || page.with(|p| match p { Some(Ok(p)) => p.users.clone(), _ => vec![] }));
    let editable = Signal::derive(move || page.with(|p| matches!(p, Some(Ok(p)) if p.can_edit)));
    provide_context(BoardUsers(users));
    provide_context(AddingIn(RwSignal::new(None)));
    provide_context(actions);
    let settings_open = RwSignal::new(false);
    provide_context(SettingsOpen(settings_open));
    provide_context(menu::TrashOpen(RwSignal::new(None)));
    view! {
        {move || settings_open.get().then(|| view! {
            <settings::ProjectSettings board_id=id() refresh=refresh close=Callback::new(move |_| settings_open.set(false)) />
        })}
        <menu::TrashHost refresh=refresh />
        {move || open.get().map(|tid| view! {
            <TaskDrawer task_id=tid users=users board_editable=editable close=Callback::new(move |_| set_open(None)) changed=refresh actions=actions />
        })}
        {move || match page.get() {
            None => view! { <crate::ui::SkelPage kind="list" /> }.into_any(),
            Some(Err(e)) => view! {
                <div class="page">
                    <h1 class="h1">{e}</h1>
                    <div class="mt-6"><A href="/projects" attr:class="btn-primary">"Back to Projects"</A></div>
                </div>
            }.into_any(),
            Some(Ok(p)) => view! { <ProjectView page=p refresh=refresh state=state /> }.into_any(),
        }}
    }
}

/// Read-only notice under the header of an archived project / board (BoardView.tsx ArchivedBanner): icon, title,
/// one line of explanation, Restore on the right. Restore asks first, then toasts and refreshes.
#[component]
fn ArchivedBanner(target: String, name: String, project: bool, via_parent: bool, can_manage: bool, refresh: Callback<()>) -> impl IntoView {
    let t = toasts();
    let asking = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let title = if via_parent { format!("The project {name} is archived") } else if project { "This project is archived".into() } else { "This board is archived".into() };
    let line = if via_parent {
        "Its boards are read-only and hidden from Overview and the board list. Restore the project to work on them again."
    } else if project {
        "It's read-only and hidden from Overview, the board list and the client portal. Nothing was deleted."
    } else {
        "It's read-only and hidden from its project and the board list. Nothing was deleted."
    };
    let (target, name) = (StoredValue::new(target), StoredValue::new(name));
    let restore = move || {
        pending.set(true);
        spawn_local(async move {
            let (id, n) = (target.get_value(), name.get_value());
            match api::post::<Value, _>(&format!("/api/boards/{id}/archive"), &json!({ "archived": false })).await {
                Ok(_) => { t.success(format!("Restored “{n}”")); refresh.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(if e.error.is_empty() { "Couldn't restore it".into() } else { e.error }),
            }
            pending.try_set(false);
        });
    };
    let icon = icons::ARCHIVE.replace("size-3.5 text-subtle shrink-0", "size-[18px] shrink-0 mt-0.5 text-warning");
    view! {
        <div class="callout shrink-0 flex-col sm:flex-row sm:items-center mx-4 md:mx-8 mt-3 mb-1" role="status">
            <div class="flex-1 min-w-0 flex gap-3">
                <Svg html=icon />
                <div class="min-w-0">
                    <p class="font-semibold text-fg">{title}</p>
                    <p class="text-xs leading-[1.5] mt-0.5">{line}{if can_manage { "" } else { " Ask an owner or manager to restore it." }}</p>
                </div>
            </div>
            {can_manage.then(|| view! {
                <button type="button" class="btn-primary btn-sm shrink-0 self-end sm:self-center" disabled=move || pending.get() on:click=move |_| asking.set(true)>
                    <span class="contents" inner_html=ui::lucide(ui::lucide::UNDO_2, "size-3.5")></span>
                    {move || if pending.get() { "Restoring…" } else { "Restore" }}
                </button>
            })}
        </div>
        <Show when=move || asking.get()>
            <ui::Confirm title=format!("Restore “{}”?", name.get_value())
                body=if project {
                    "The project and its boards come back on Overview, the board list and the client portal, and can be edited again."
                } else {
                    "The board comes back in its project and the board list, and can be edited again."
                }.to_string()
                confirm_label=if project { "Restore project" } else { "Restore board" } danger=false
                on_confirm=Callback::new(move |_| { asking.set(false); restore() })
                on_cancel=Callback::new(move |_| asking.set(false)) />
        </Show>
    }
}

#[component]
fn ProjectView(page: Page, refresh: Callback<()>, state: ViewState) -> impl IntoView {
    let me = use_context::<RwSignal<Option<Me>>>();
    let ViewState { view: current, filter, mine, weeks } = state;
    let zoom_btn = move |w: bool, label: &'static str| {
        let on = move || weeks.get() == w;
        view! {
            <button role="radio" aria-checked=move || on().to_string()
                class=move || if on() { "seg-item px-4 capitalize seg-on" } else { "seg-item px-4 capitalize" }
                on:click=move |_| { weeks.set(w); replace_query("zoom", w.then_some("weeks")); }>{label}</button>
        }
    };
    let adding_board = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let Page { project, boards, board, can_edit, running, archive, .. } = page;
    let seg = move |v: View, label: &'static str, svg: &'static str| {
        let on = move || current.get() == v;
        view! {
            <button type="button" aria-current=move || on().then_some("page")
                class=move || if on() { "seg-item seg-on [&_svg]:!text-white" } else { "seg-item text-fg" }
                on:click=move |_| {
                    current.set(v);
                    replace_query("view", match v { View::Kanban => None, View::Table => Some("table"), View::Timeline => Some("timeline") });
                }>
                <Icon svg=svg />{label}
            </button>
        }
    };
    let active = board.as_ref().map(|b| b.id.clone()).unwrap_or_default();
    let project_id = project.id.clone();
    let menu_id = if active.is_empty() { project_id.clone() } else { active.clone() };
    let settings_open = expect_context::<SettingsOpen>().0;
    // "New task", C and the command palette work in every view: Table and Timeline switch to Board, whose first
    // column then opens its quick add.
    let quick = window_event_listener_untyped("fd:quick-add", move |_| {
        if can_edit && current.get_untracked() != View::Kanban {
            current.set(View::Kanban);
            replace_query("view", None);
            set_timeout(|| { let _ = window().dispatch_event(&web_sys::Event::new("fd:quick-add").unwrap()); }, std::time::Duration::from_millis(30));
        }
    });
    on_cleanup(move || quick.remove());
    view! {
        <div class="h-full flex flex-col">
            <div class="shrink-0 px-4 md:px-8 pt-6 pb-4 flex flex-wrap items-center gap-3">
                <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] truncate min-w-0">{project.name.clone()}</h1>
                <nav aria-label="Board view" class="seg">
                    {seg(View::Kanban, "Board", icons::SEG_BOARD)}
                    {seg(View::Table, "Table", icons::SEG_TABLE)}
                    {seg(View::Timeline, "Timeline", icons::SEG_TIMELINE)}
                </nav>
                <Show when=move || current.get() == View::Timeline>
                    <div class="seg" role="radiogroup" aria-label="Zoom">{zoom_btn(false, "days")}{zoom_btn(true, "weeks")}</div>
                </Show>
                <div class="ml-auto flex flex-wrap items-center gap-3">
                    <div class="relative">
                        <span class="contents [&>svg]:size-4 [&>svg]:absolute [&>svg]:left-3 [&>svg]:top-1/2 [&>svg]:-translate-y-1/2 [&>svg]:text-subtle" inner_html=icons::FILTER></span>
                        <input class="h-control rounded-full bg-surface-2 pl-9 pr-3 text-sm placeholder:text-faint outline-none focus:ring-2 focus:ring-brand-text w-[200px]"
                            placeholder="Filter tasks" aria-label="Filter tasks" prop:value=filter on:input=move |e| filter.set(event_target_value(&e)) />
                    </div>
                    <button aria-pressed=move || mine.get().to_string() class=move || if mine.get() { "btn-secondary btn-sm !bg-brand-subtle !text-brand-text" } else { "btn-secondary btn-sm" }
                        on:click=move |_| mine.update(|m| *m = !*m)>"My tasks"</button>
                    {(can_edit && board.is_some()).then(|| view! {
                        <button type="button" class="btn-primary btn-sm" aria-keyshortcuts="c"
                            on:click=move |_| { let _ = window().dispatch_event(&web_sys::Event::new("fd:quick-add").unwrap()); }>
                            <Svg html=ui::lucide(ui::lucide::PLUS, "size-4") />"New task"
                        </button>
                    })}
                    <BoardMenu board_id=menu_id finances=format!("/boards/{project_id}/finances") settings=Callback::new(move |_| settings_open.set(true)) />
                </div>
            </div>
            <div class="shrink-0 flex flex-col px-4 md:px-8 -mb-2">
                <div class="relative min-w-0 -mx-4 md:-mx-8">
                    <div data-keep-scroll="board-tabs" class="flex items-center overflow-x-auto py-1.5 -my-1.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden gap-3 px-4 md:px-8">
                        {boards.into_iter().map(|b| {
                            let on = b.id == active;
                            let label = format!("{}, {} of {} done", b.name, b.done, b.total);
                            view! {
                                <A href=format!("/boards/{}", b.id) attr:aria-current=on.then_some("page") attr:aria-label=label
                                    attr:class=if on {
                                        "h-10 shrink-0 inline-flex items-center gap-2.5 pl-1.5 pr-4 rounded-full transition-colors bg-brand-subtle border-[1.5px] border-brand touch-pan-x"
                                    } else {
                                        "h-10 shrink-0 inline-flex items-center gap-2.5 pl-1.5 pr-4 rounded-full transition-colors bg-surface border border-line hover:bg-surface-2 touch-pan-x"
                                    }>
                                    {ring(b.done, b.total)}
                                    <span class="size-2 rounded-full shrink-0" aria-hidden="true" style:background=b.color.clone()></span>
                                    <span class="text-sm leading-[1.4] font-semibold text-fg whitespace-nowrap">{b.name.clone()}</span>
                                    <span class="text-[13px] leading-[1.4] font-medium text-faint tabular-nums">{format!("{}/{}", b.done, b.total)}</span>
                                </A>
                            }
                        }).collect_view()}
                        {can_edit.then(|| view! {
                            <button type="button" aria-label="Add a new board" on:click=move |_| adding_board.set(true)
                                class="h-10 shrink-0 inline-flex items-center gap-1 px-2 text-sm font-semibold text-brand-text hover:underline">
                                <Icon svg=icons::LUCIDE_PLUS />"Add new"
                            </button>
                        })}
                    </div>
                </div>
            </div>
            {move || error.get().map(|e| view! { <p role="alert" class="px-4 md:px-8 pt-4 text-sm text-delayed">{e}</p> })}
            {(archive.board || archive.project).then(|| {
                // The board itself archived → restore the board; otherwise the project (named when a board of it is open).
                let (target, name, is_project, via_parent) = match &board {
                    Some(b) if archive.board => (b.id.clone(), b.name.clone(), false, false),
                    Some(_) => (project.id.clone(), project.name.clone(), true, true),
                    None => (project.id.clone(), project.name.clone(), true, false),
                };
                view! { <ArchivedBanner target=target name=name project=is_project via_parent=via_parent can_manage=archive.can_manage refresh=refresh /> }
            })}
            {match board {
                Some(b) => {
                    let b2 = b.clone();
                    let b3 = b.clone();
                    view! {
                        {move || match current.get() {
                            View::Table => view! { <TaskTable board=b2.clone() can_edit=can_edit filter=filter mine=mine me=me running=running.clone() refresh=refresh /> }.into_any(),
                            View::Timeline => view! {
                                <div class="flex-1 overflow-y-auto">
                                    <div class="px-4 md:px-8 pt-6 pb-10">
                                        <timeline::Timeline board=b3.clone() can_edit=can_edit filter=filter mine=mine me=me weeks=weeks refresh=refresh />
                                    </div>
                                </div>
                            }.into_any(),
                            View::Kanban => view! { <Kanban board=b.clone() can_edit=can_edit filter=filter mine=mine me=me refresh=refresh error=error /> }.into_any(),
                        }}
                    }.into_any()
                }
                None => view! {
                    <div class="flex-1 p-4 md:px-8 md:py-6">
                        <div class="flex flex-col items-center gap-1 rounded border border-dashed border-line bg-white/[0.03] px-4 py-10 text-center leading-[1.5]">
                            <p class="text-sm text-muted">"This project has no boards yet"</p>
                            <p class="text-xs text-faint">"Add a board (e.g. Design, Build) to start adding tasks."</p>
                        </div>
                    </div>
                }.into_any(),
            }}
        </div>
        <Show when=move || adding_board.get()>
            <NewBoard project_id=project.id.clone() close=Callback::new(move |_| adding_board.set(false)) />
        </Show>
    }
}

#[component]
fn Kanban(
    board: Board,
    can_edit: bool,
    filter: RwSignal<String>,
    mine: RwSignal<bool>,
    me: Option<RwSignal<Option<Me>>>,
    refresh: Callback<()>,
    error: RwSignal<Option<String>>,
) -> impl IntoView {
    let dragging = RwSignal::new(None::<String>);
    let new_column = RwSignal::new(String::new());
    let board_id = board.id.clone();
    // "New task" in the command palette and "C" on a board open the first column's quick add.
    let first_col = board.columns.first().map(|c| c.id.clone());
    let adding_in = use_context::<AddingIn>().map(|a| a.0);
    let quick = window_event_listener_untyped("fd:quick-add", move |_| {
        if let (Some(col), Some(a)) = (first_col.clone(), adding_in) {
            if can_edit { a.try_set(Some(col)); }
        }
    });
    on_cleanup(move || quick.remove());
    let archived = board.archived.clone();
    let board_cols = board.columns.len();
    let shows = move |t: &Task| {
        let f = filter.get().trim().to_lowercase();
        let my_name = me.and_then(|m| m.get()).map(|m| m.name);
        (f.is_empty() || t.title.to_lowercase().contains(&f)) && (!mine.get() || (my_name.is_some() && t.assignee == my_name))
    };
    // Dropped cards move on screen at once (task, new column, new position); the reload after the
    // server confirms replaces this whole board, and a refused move puts the card back.
    let moved = RwSignal::new(Vec::<(Task, String)>::new());
    let all_tasks = StoredValue::new(board.columns.iter().flat_map(|c| c.tasks.iter().cloned()).collect::<Vec<Task>>());
    let move_task = move |task: String, column: String, position: f64| {
        let current = moved.with_untracked(|m| m.iter().find(|(t, _)| t.id == task).map(|(t, _)| t.clone()))
            .or_else(|| all_tasks.with_value(|a| a.iter().find(|t| t.id == task).cloned()));
        if let Some(mut t) = current {
            t.position = position;
            let col = column.clone();
            let snap = crate::flip::capture();
            moved.update(|m| { m.retain(|(x, _)| x.id != t.id); m.push((t, col)); });
            crate::flip::play(snap);
        }
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{task}/move"), &json!({ "columnId": column, "position": position })).await {
                Ok(_) => { error.try_set(None); }
                Err(e) if e.signed_out() => {}
                Err(e) => {
                    let snap = crate::flip::capture();
                    moved.try_update(|m| m.retain(|(x, _)| x.id != task));
                    crate::flip::play(snap);
                    error.try_set(Some(e.error));
                }
            }
            refresh.run(());
        });
    };
    // The menu's Move to / Move to top / Move to bottom: works out the position from what's on screen now.
    let col_list: Vec<(String, String)> = board.columns.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
    let last_col = StoredValue::new(col_list.last().map(|c| c.1.clone()).unwrap_or_default());
    let t = toasts();
    let all_cols = StoredValue::new(col_list.clone());
    let place = Callback::new(move |(task, col, top): (String, String, bool)| {
        let where_now = moved.with_untracked(|m| m.iter().find(|(t, _)| t.id == task).map(|(t, c)| (t.clone(), c.clone())))
            .or_else(|| all_tasks.with_value(|a| a.iter().find(|t| t.id == task).map(|t| (t.clone(), t.column_id.clone()))));
        let Some((cur, from)) = where_now else { return };
        let positions: Vec<f64> = moved.with_untracked(|m| {
            let mut v: Vec<f64> = all_tasks.with_value(|a| a.iter()
                .filter(|t| t.column_id == col && t.id != task && !m.iter().any(|(x, _)| x.id == t.id)).map(|t| t.position).collect());
            v.extend(m.iter().filter(|(t, c)| *c == col && t.id != task).map(|(t, _)| t.position));
            v
        });
        let pos = if top {
            positions.iter().cloned().fold(f64::INFINITY, f64::min).min(cur.position + 1000.0) - 1000.0
        } else {
            positions.iter().cloned().fold(f64::NEG_INFINITY, f64::max).max(0.0) + 1000.0
        };
        let pos = if pos.is_finite() { pos } else { 1000.0 };
        let name = all_cols.with_value(|c| c.iter().find(|c| c.0 == col).map(|c| c.1.clone()).unwrap_or_default());
        let (old_pos, title) = (cur.position, cur.title.clone());
        move_task(task.clone(), col.clone(), pos);
        let msg = if from == col { if top { format!("Moved “{title}” to the top") } else { format!("Moved “{title}” to the bottom") } } else { format!("Moved “{title}” to {name}") };
        t.action(msg, "Undo", false, move || move_task(task.clone(), from.clone(), old_pos));
    });
    provide_context(CardCtx { columns: StoredValue::new(col_list), place, refresh });
    let adding_col = RwSignal::new(false);
    let col_error = RwSignal::new(None::<String>);
    let add_column = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let name = new_column.get_untracked();
        let board_id = board_id.clone();
        if name.trim().is_empty() {
            return;
        }
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/boards/{board_id}/columns"), &json!({ "name": name })).await {
                Ok(v) => {
                    new_column.set(String::new());
                    col_error.try_set(None);
                    error.try_set(None);
                    match v["before"].as_str() {
                        Some(b) => t.success(format!("Added “{}” before “{b}”", name.trim())),
                        None => t.success(format!("Added “{}”", name.trim())),
                    }
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { col_error.try_set(Some(if e.error.is_empty() { "Couldn't add the column".into() } else { e.error })); }
            }
            refresh.run(());
        });
    };
    view! {
        <div data-keep-scroll="kanban" class="flex-1 overflow-x-auto snap-x snap-mandatory md:snap-none scroll-px-4">
            <div class="flex gap-4 p-4 md:px-8 md:py-6 items-start min-h-full">
                {board.columns.into_iter().map(|c| view! {
                    <ColumnView column=c can_edit=can_edit shows=shows dragging=dragging moved=moved move_task=move_task refresh=refresh error=error />
                }).collect_view()}
                {can_edit.then(|| view! {
                    {move || if adding_col.get() {
                        view! {
                            <form class="w-[85vw] sm:w-[272px] shrink-0 rounded-xl bg-surface p-2" on:submit=add_column.clone()>
                                <input class="input" autofocus placeholder="Column name" aria-label="New column name"
                                    aria-invalid=move || col_error.get().is_some().then_some("true")
                                    prop:value=new_column on:input=move |e| { new_column.set(event_target_value(&e)); col_error.set(None); }
                                    on:keydown=move |e: leptos::ev::KeyboardEvent| if e.key() == "Escape" { adding_col.set(false); new_column.set(String::new()); col_error.set(None); }
                                    on:blur=move |_| if new_column.get_untracked().trim().is_empty() { adding_col.set(false); col_error.set(None); } />
                                {move || match col_error.get() {
                                    Some(e) => view! { <p role="alert" class="mt-1.5 text-[13px] text-fg flex items-center gap-1.5"><span class="contents [&>svg]:size-3.5 [&>svg]:text-delayed" inner_html=ui::lucide(ui::lucide::INFO, "size-3.5")></span>{e}</p> }.into_any(),
                                    None => view! { <p class="mt-1.5 text-[13px] text-faint">{if last_col.get_value().is_empty() || board_cols < 2 { "Adds a column".to_string() } else { format!("Goes before {}", last_col.get_value()) }}</p> }.into_any(),
                                }}
                            </form>
                        }.into_any()
                    } else {
                        view! {
                            <button type="button" on:click=move |_| adding_col.set(true)
                                class="w-[85vw] sm:w-[272px] shrink-0 h-10 rounded-xl flex items-center gap-2 px-3 text-[13px] font-medium text-muted hover:bg-surface hover:text-fg">
                                <Svg html=ui::lucide(ui::lucide::PLUS, "size-4 text-subtle") />"New column"
                            </button>
                        }.into_any()
                    }}
                })}
                <section aria-labelledby="col-archived" class="w-[85vw] sm:w-[272px] snap-start shrink-0 rounded-xl bg-ink-2 flex flex-col gap-2 pt-3 pb-2 px-2 max-h-[calc(100dvh-14rem)]">
                    <div class="flex items-center gap-2 px-1 h-6">
                        <span class="contents [&>svg]:size-3.5 [&>svg]:text-subtle [&>svg]:shrink-0" inner_html=icons::ARCHIVE></span>
                        <h2 id="col-archived" class="font-semibold text-[13px] leading-[1.5] text-muted flex-1 min-w-0 truncate">"Archived"</h2>
                        <span class="text-[13px] leading-[1.5] text-faint tabular-nums" title=format!("{} archived tasks", archived.len())>{archived.len()}</span>
                    </div>
                    <p class="px-1 text-[13px] leading-[1.5] text-faint">"Kept with their logged time. Open one to restore it."</p>
                    <ul class="flex-1 overflow-y-auto space-y-1.5" aria-label="Archived tasks">
                        {if archived.is_empty() {
                            view! { <li class="px-1 py-2 text-[13px] leading-[1.5] text-faint list-none">"No archived tasks"</li> }.into_any()
                        } else {
                            let open = use_context::<OpenTask>();
                            archived.into_iter().map(|a| {
                                let id = a.id.clone();
                                let label = format!("Open archived task {}", a.title);
                                view! {
                                    <li class="list-none" data-id=a.id>
                                        <button type="button" aria-label=label
                                            on:click=move |_| if let Some(o) = open { o.0.run(id.clone()) }
                                            class="w-full h-10 text-left rounded-lg bg-surface-2 px-3 text-[13px] leading-[1.5] text-muted truncate hover:bg-hover">{a.title}</button>
                                    </li>
                                }
                            }).collect_view().into_any()
                        }}
                    </ul>
                </section>
            </div>
        </div>
    }
}

#[component]
fn ColumnView<S, M>(
    column: Column,
    can_edit: bool,
    shows: S,
    dragging: RwSignal<Option<String>>,
    moved: RwSignal<Vec<(Task, String)>>,
    move_task: M,
    refresh: Callback<()>,
    error: RwSignal<Option<String>>,
) -> impl IntoView
where
    S: Fn(&Task) -> bool + Copy + Send + Sync + 'static,
    M: Fn(String, String, f64) + Copy + Send + Sync + 'static,
{
    let over = RwSignal::new(false);
    // Which column's quick add is open lives above the board, so it stays open while the board reloads.
    let adding_in = use_context::<AddingIn>().map(|a| a.0).unwrap_or_else(|| RwSignal::new(None));
    let users = use_context::<BoardUsers>().map(|u| u.0).unwrap_or_else(|| Signal::derive(Vec::new));
    let title = RwSignal::new(String::new());
    let menu_open = RwSignal::new(false);
    let renaming = RwSignal::new(false);
    let confirming = RwSignal::new(false);
    let t = toasts();
    let Column { id, name, color, logged_sec, tasks } = column;
    let loaded = StoredValue::new(tasks);
    let col_id = StoredValue::new(id.clone());
    // This column's cards: the loaded ones, minus cards just dragged away, plus cards just dropped here.
    let list = move || -> Vec<Task> {
        moved.with(|m| {
            let mut v: Vec<Task> = loaded.with_value(|t| t.iter().filter(|x| !m.iter().any(|(y, _)| y.id == x.id)).cloned().collect());
            let here = col_id.get_value();
            v.extend(m.iter().filter(|(_, c)| *c == here).map(|(t, _)| t.clone()));
            v.sort_by(|a, b| a.position.partial_cmp(&b.position).unwrap_or(std::cmp::Ordering::Equal));
            v
        })
    };
    let adding = Signal::derive(move || adding_in.get().as_deref() == Some(col_id.get_value().as_str()));
    let set_adding = move |on: bool| adding_in.set(on.then(|| col_id.get_value()));
    let heading = format!("col-{id}");
    let labelled_by = heading.clone();
    let count = move || list().len();
    let col_name = StoredValue::new(name.clone());
    let rename = move |v: String| {
        renaming.set(false);
        let v = v.trim().to_string();
        if v.is_empty() || v == col_name.get_value() {
            return;
        }
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/columns/{}", col_id.get_value()), &json!({ "name": v })).await {
                Ok(_) => t.success("Column renamed"),
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
            refresh.run(());
        });
    };
    let delete = move || {
        if count() > 0 {
            t.error(format!("Move or delete the tasks in “{}” first", col_name.get_value()));
            return;
        }
        confirming.set(true);
    };
    let confirm_delete = Callback::new(move |_| {
        confirming.set(false);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/columns/{}/delete", col_id.get_value()), &json!({})).await {
                Ok(_) => t.success("Column deleted"),
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
            refresh.run(());
        });
    });
    // Dropped on the column itself: goes to the end.
    let on_drop = move |ev: web_sys::DragEvent| {
        ev.prevent_default();
        over.set(false);
        if let Some(task) = dragging.get_untracked() {
            dragging.set(None);
            crate::flip::dropped_at(&task, ev.client_x(), ev.client_y());
            let end = list().iter().filter(|x| x.id != task).map(|x| x.position).fold(0.0, f64::max) + 1000.0;
            move_task(task, col_id.get_value(), end);
        }
    };
    // Enter adds and keeps the form open for the next one.
    let add = move || {
        let raw = title.get_untracked();
        if raw.trim().is_empty() {
            return;
        }
        title.set(String::new());
        let column = col_id.get_value();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/columns/{column}/tasks"), &json!({ "title": raw })).await {
                Ok(_) => {
                    error.try_set(None);
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
            refresh.run(());
        });
    };
    let preview = move || {
        let list: Vec<(String, String)> = users.with(|u| u.iter().map(|x| (x.id.clone(), x.name.clone())).collect());
        crate::quickadd::parse(&title.get(), &list)
    };
    view! {
        <section aria-labelledby=labelled_by
            class=move || if over.get() {
                "w-[85vw] sm:w-[272px] snap-start shrink-0 rounded-xl bg-surface-2 flex flex-col gap-2 pt-2 pb-2 px-2 max-h-[calc(100dvh-14rem)]"
            } else {
                "w-[85vw] sm:w-[272px] snap-start shrink-0 rounded-xl bg-surface flex flex-col gap-2 pt-2 pb-2 px-2 max-h-[calc(100dvh-14rem)]"
            }
            on:dragover=move |ev: web_sys::DragEvent| if can_edit { ev.prevent_default(); over.set(true); }
            on:dragleave=move |_| over.set(false)
            on:drop=on_drop>
            <div class="shrink-0 flex items-center gap-2 px-1 h-8">
                <span class="size-2 rounded-full shrink-0" style:background=color></span>
                {
                    let (name1, name2) = (name.clone(), name.clone());
                    move || if renaming.get() {
                        let original = name1.clone();
                        view! {
                            <input autofocus aria-label="Column name" value=name1.clone()
                                on:keydown=move |e: leptos::ev::KeyboardEvent| {
                                    let el: web_sys::HtmlInputElement = event_target(&e);
                                    if e.key() == "Enter" { let _ = el.blur(); }
                                    if e.key() == "Escape" { el.set_value(&original); let _ = el.blur(); }
                                }
                                on:blur=move |e| rename(event_target_value(&e))
                                class="font-semibold text-sm leading-[1.5] bg-surface-2 outline-none flex-1 min-w-0 h-11 -my-[11.5px] rounded px-1 -mx-1 focus:ring-2 focus:ring-focus/40" />
                        }.into_any()
                    } else {
                        view! { <h2 id=heading.clone() class="font-semibold text-[13px] leading-[1.5] flex-1 min-w-0 truncate" title=name2.clone()>{name2.clone()}</h2> }.into_any()
                    }
                }
                <span class="text-[13px] leading-[1.5] text-faint tabular-nums" title=move || format!("{} tasks", count())>{count}</span>
                {(logged_sec >= 60).then(|| view! {
                    <span class="inline-flex items-center gap-1 text-[13px] leading-[1.5] text-faint tabular-nums" title=format!("{} logged", duration(logged_sec))>
                        <Svg html=ui::fill(fill::CLOCK, "size-3.5 text-subtle") />{hours_compact(logged_sec)}
                    </span>
                })}
                {can_edit.then(|| view! {
                    <div class="relative">
                        <button class="size-11 -m-[15px] grid place-items-center rounded-full text-subtle hover:text-fg" aria-label=format!("Column {name} actions")
                            aria-haspopup="menu" aria-expanded=move || menu_open.get().to_string() on:click=move |_| menu_open.update(|v| *v = !*v)>
                            <Svg html=ui::fill(fill::DOTS, "size-4") />
                        </button>
                        <Show when=move || menu_open.get()>
                            <div role="menu" aria-label=format!("Column {}", col_name.get_value())
                                class="absolute right-0 top-full mt-[-4px] z-20 w-[180px] rounded-xl bg-surface-2 p-1.5 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.55)]">
                                <button role="menuitem" autofocus class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] hover:bg-line focus-visible:bg-line text-fg"
                                    on:click=move |_| { menu_open.set(false); renaming.set(true); }>"Rename column"</button>
                                <button role="menuitem" class="w-full flex items-center gap-2.5 px-2.5 min-h-11 rounded text-left text-xs leading-[1.5] hover:bg-line focus-visible:bg-line text-delayed"
                                    on:click=move |_| { menu_open.set(false); delete(); }>
                                    <Svg html=ui::fill(fill::TRASH, "size-3.5") />"Delete column"
                                </button>
                            </div>
                        </Show>
                    </div>
                })}
            </div>
            <Show when=move || confirming.get()>
                <ui::Confirm title=format!("Delete “{}”?", col_name.get_value()) body="The empty column is removed from the board." confirm_label="Delete column" danger=true
                    on_confirm=confirm_delete on_cancel=Callback::new(move |_| confirming.set(false)) />
            </Show>
            <ul role="list" aria-labelledby=format!("col-{}", col_id.get_value()) data-keep-scroll=format!("col-{}", col_id.get_value()) class="flex-1 overflow-y-auto space-y-2 min-h-12">
                {move || {
                    let all = list();
                    let visible: Vec<Task> = all.iter().filter(|x| shows(x)).cloned().collect();
                    if visible.is_empty() {
                        let hidden = all.len();
                        view! {
                            <li class="list-none px-2 py-4 text-center text-[13px] leading-[1.5] text-faint">
                                {if hidden > 0 { format!("No matching tasks · {hidden} hidden") } else { "No tasks yet".to_string() }}
                            </li>
                        }.into_any()
                    } else {
                        visible.into_iter().map(|t| {
                            // Dropped on a card: goes just above it.
                            let idx = all.iter().position(|x| x.id == t.id).unwrap_or(0);
                            let before = if idx == 0 { t.position - 1000.0 } else { (all[idx - 1].position + t.position) / 2.0 };
                            view! { <Card task=t can_edit=can_edit dragging=dragging column=col_id.get_value() before=before move_task=move_task /> }
                        }).collect_view().into_any()
                    }
                }}
            </ul>
            {can_edit.then(|| view! {
                <div>
                    {move || if adding.get() {
                        view! {
                            <form on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); add(); }>
                                <textarea autofocus aria-label="New task" class="input text-sm" rows="2" placeholder="Task title… e.g. Fix login @tom !high ^fri #backend"
                                    prop:value=title on:input=move |e| title.set(event_target_value(&e))
                                    on:keydown=move |e: leptos::ev::KeyboardEvent| {
                                        if e.key() == "Enter" && !e.shift_key() { e.prevent_default(); add(); }
                                        if e.key() == "Escape" { set_adding(false); title.set(String::new()); }
                                    }></textarea>
                                {move || {
                                    let p = preview();
                                    (p.assignee.is_some() || p.priority.is_some() || p.due.is_some() || !p.labels.is_empty()).then(|| view! {
                                        <div class="flex flex-wrap gap-1 mt-1.5" aria-live="polite">
                                            {p.assignee.map(|(_, n)| view! { <span class="badge bg-surface text-fg">{format!("👤 {n}")}</span> })}
                                            {p.priority.map(|pr| view! { <span class=format!("badge {}", priority_tone(pr))>{pr.to_lowercase()}</span> })}
                                            {p.due.map(|d| view! { <span class="badge bg-surface text-fg">{format!("📅 {}", chrono::Local.from_utc_datetime(&d).format("%a %-d %b"))}</span> })}
                                            {p.labels.into_iter().map(|l| view! { <span class="badge bg-progress-bg text-progress">{format!("#{l}")}</span> }).collect_view()}
                                        </div>
                                    })
                                }}
                                <p class="text-xs text-muted/70 mt-1.5 leading-snug">"↵ add & keep going · Esc close · "<b>"@"</b>"person "<b>"!"</b>"high "<b>"^"</b>"fri "<b>"#"</b>"label"</p>
                                <div class="flex gap-2 mt-2">
                                    <button class="btn-primary btn-sm">"Add"</button>
                                    <button type="button" class="btn-ghost btn-sm" on:click=move |_| { set_adding(false); title.set(String::new()); }>"Cancel"</button>
                                </div>
                            </form>
                        }.into_any()
                    } else {
                        view! {
                            <button on:click=move |_| set_adding(true)
                                class="w-full flex items-center gap-2 text-[13px] leading-[1.5] text-muted hover:text-fg hover:bg-surface-2 rounded-lg px-2 h-10">
                                <Svg html=ui::fill(fill::PLUS_CIRCLE, "size-4 text-subtle") />"New task"
                            </button>
                        }.into_any()
                    }}
                </div>
            })}
        </section>
    }
}

// ───────────── Table (Monday-style) ─────────────

/// Due cell (Figma 2026:808): date, plus a "Delayed" marker once an unfinished task is overdue.
fn due_cell(iso: Option<String>, done: bool) -> AnyView {
    let Some(iso) = iso.map(|s| ui::utc(&s)) else {
        return view! { <span class="text-faint">"—"</span> }.into_any();
    };
    let d = ui::date(&iso);
    let now = js_sys::Date::new_0();
    let today = d.get_full_year() == now.get_full_year() && d.get_month() == now.get_month() && d.get_date() == now.get_date();
    let overdue = !done && d.get_time() < now.get_time() && !today;
    let full = ui::d_mmm_y(&iso);
    let title = if overdue { format!("Overdue — was due {full}") } else { full };
    view! {
        <span class="flex items-center gap-1.5" title=title>
            {if today { "Today".to_string() } else { ui::d_mmm(&iso) }}
            {overdue.then(|| view! { <span class="tag-delayed">"Overdue"</span> })}
        </span>
    }
    .into_any()
}

/// A custom field's value as text; DATE values ("2026-12-19") read "19 Dec 2026".
fn field_text(kind: &str, v: Option<&String>) -> Option<String> {
    let v = v.filter(|v| !v.is_empty())?;
    if kind == "DATE" {
        let p: Vec<&str> = v.split('-').collect();
        if let [y, m, d] = p[..] {
            if let (Ok(m), Ok(d)) = (m.parse::<usize>(), d.parse::<u32>()) {
                if (1..=12).contains(&m) {
                    return Some(format!("{d} {} {y}", ui::MONTHS[m - 1]));
                }
            }
        }
    }
    Some(v.clone())
}

#[component]
fn TaskTable(
    board: Board,
    can_edit: bool,
    filter: RwSignal<String>,
    mine: RwSignal<bool>,
    me: Option<RwSignal<Option<Me>>>,
    running: Option<String>,
    refresh: Callback<()>,
) -> impl IntoView {
    let open = use_context::<OpenTask>();
    let shows = move |t: &Task| {
        let f = filter.get().trim().to_lowercase();
        let my_name = me.and_then(|m| m.get()).map(|m| m.name);
        (f.is_empty() || t.title.to_lowercase().contains(&f)) && (!mine.get() || (my_name.is_some() && t.assignee == my_name))
    };
    let last = board.columns.len().saturating_sub(1);
    let fields = board.fields.clone();
    let values = board.field_values.clone();
    let min_width = format!("min-width: {}px", 860 + fields.len() * 140);
    let mut heads: Vec<String> = ["Task", "Status", "Due", "Logged", "Owner", "Estimate"].iter().map(|s| s.to_string()).collect();
    heads.extend(fields.iter().map(|f| f.name.clone()));
    heads.push("Labels".into());
    let columns: Vec<(String, String, String)> = board.columns.iter().map(|c| (c.id.clone(), c.name.clone(), c.color.clone())).collect();
    let archived = board.archived.clone();
    view! {
        <div class="flex-1 overflow-auto">
            <div class="w-full px-4 md:px-8 py-6 space-y-6">
                {board.columns.into_iter().enumerate().map(|(ci, col)| {
                    let fields = fields.clone();
                    let values = values.clone();
                    let heads = heads.clone();
                    let min_width = min_width.clone();
                    let running = running.clone();
                    let col_tasks = col.tasks.clone();
                    let count = move || col_tasks.iter().filter(|t| shows(t)).count();
                    let count2 = count.clone();
                    let Column { name: col_name, color, tasks, .. } = col;
                    let n_fields = fields.len();
                    view! {
                        <section class="card overflow-x-auto" aria-label=col_name.clone()>
                            <div class="px-5 py-3.5 flex items-center gap-3">
                                <span class="w-1 h-5 rounded-[2px]" style:background=color.clone()></span>
                                <span class="text-base leading-[1.4] font-semibold">{col_name.clone()}</span>
                                <span class="text-xs leading-[1.5] text-muted">{move || { let n = count(); format!("{n} task{}", if n == 1 { "" } else { "s" }) }}</span>
                            </div>
                            <table class="w-full text-sm table-fixed" style=min_width>
                                <colgroup>
                                    <col class="w-[316px]" /><col class="w-[128px]" /><col class="w-[150px]" /><col class="w-[96px]" /><col class="w-[128px]" /><col class="w-[96px]" />
                                    {fields.iter().map(|_| view! { <col class="w-[140px]" /> }).collect_view()}
                                    <col /><col class="w-10" />
                                </colgroup>
                                <thead>
                                    <tr class="h-[45px]">
                                        {heads.iter().enumerate().map(|(i, h)| view! {
                                            <th scope="col" title=h.clone() class=if i == 0 { "text-left text-xs leading-[1.3] font-semibold text-faint truncate pl-4" } else { "text-left text-xs leading-[1.3] font-semibold text-faint truncate" }>{h.clone()}</th>
                                        }).collect_view()}
                                        <th><span class="sr-only">"Timer"</span></th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {tasks.into_iter().map(|t| {
                                        let visible = { let t = t.clone(); move || shows(&t) };
                                        let id = t.id.clone();
                                        let is_running = running.as_deref() == Some(t.id.as_str());
                                        let labels: Vec<String> = t.labels.clone().unwrap_or_default().split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                                        let mut tags: Vec<String> = labels.iter().map(|l| format!("#{l}")).collect();
                                        tags.push(format!("{} priority", t.priority.to_lowercase()));
                                        let row_values = values.get(&t.id).cloned().unwrap_or_default();
                                        let open_row = { let id = id.clone(); move || if let Some(o) = open { o.0.run(id.clone()) } };
                                        let open_key = open_row.clone();
                                        view! {
                                            <tr class="group/row border-t border-line bg-surface-2/40 hover:bg-surface-2 cursor-pointer" tabindex="0"
                                                aria-label=format!("Open task {}", t.title)
                                                style:display=move || if visible() { "" } else { "none" }
                                                on:click=move |_| open_row()
                                                on:keydown=move |e: leptos::ev::KeyboardEvent| if e.key() == "Enter" { e.prevent_default(); open_key() }>
                                                <td class="pl-4 pr-3 h-[46px] font-semibold truncate">{t.title.clone()}</td>
                                                <td class="pr-2"><span class="tag max-w-full truncate bg-hover" style:color=color.clone() title=col_name.clone()><span class="size-1.5 rounded-full bg-current shrink-0"></span>{col_name.clone()}</span></td>
                                                <td class="pr-2 text-xs text-muted whitespace-nowrap">{due_cell(t.due_date.clone(), ci == last)}</td>
                                                <td class="pr-2 text-xs text-muted tabular-nums">{if t.logged_sec >= 60 {
                                                    view! { <span title=duration(t.logged_sec)>{hours_compact(t.logged_sec)}</span> }.into_any()
                                                } else { view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                                                <td class="pr-2 text-xs text-muted truncate">{match t.assignee.clone() {
                                                    Some(a) => view! { <span>{a}</span> }.into_any(),
                                                    None => view! { <span class="text-faint">"—"</span> }.into_any(),
                                                }}</td>
                                                <td class="pr-2 text-xs text-muted tabular-nums">{match t.estimate_minutes.filter(|m| *m > 0) {
                                                    Some(m) => view! { <span>{duration(m * 60).replace(" 00m", "")}</span> }.into_any(),
                                                    None => view! { <span class="text-faint">"—"</span> }.into_any(),
                                                }}</td>
                                                {fields.iter().map(|f| {
                                                    let v = field_text(&f.kind, row_values.get(&f.id));
                                                    view! { <td class="pr-2 text-xs text-muted truncate" title=v.clone()>{match v.clone() {
                                                        Some(v) => view! { <span>{v}</span> }.into_any(),
                                                        None => view! { <span class="text-faint">"—"</span> }.into_any(),
                                                    }}</td> }
                                                }).collect_view()}
                                                <td class="pr-2 text-xs text-muted truncate">{tags.join(" · ")}</td>
                                                <td class="pr-3" on:click=|e| e.stop_propagation() on:keydown=|e: leptos::ev::KeyboardEvent| e.stop_propagation()>
                                                    {can_edit.then(|| view! {
                                                        <span class=if is_running { "" } else { "invisible group-hover/row:visible group-focus-within/row:visible" }>
                                                            <task::TimerButton task_id=id.clone() running=is_running changed=refresh />
                                                        </span>
                                                    })}
                                                </td>
                                            </tr>
                                        }
                                    }).collect_view()}
                                    <tr class="border-t border-line" style:display=move || if count2() == 0 { "" } else { "none" }>
                                        <td colspan=(8 + n_fields).to_string() class="px-4 py-3 text-faint text-xs">"No tasks"</td>
                                    </tr>
                                </tbody>
                            </table>
                        </section>
                    }
                }).collect_view()}
                <ArchivedTable tasks=archived columns=columns filter=filter can_edit=can_edit />
            </div>
        </div>
    }
}

/// Table view: the board's archived tasks as a last group, collapsed by default.
#[component]
fn ArchivedTable(tasks: Vec<Archived>, columns: Vec<(String, String, String)>, filter: RwSignal<String>, can_edit: bool) -> impl IntoView {
    let expanded = RwSignal::new(false);
    let open = use_context::<OpenTask>();
    let actions = use_context::<TaskActions>();
    let shown = {
        let tasks = tasks.clone();
        move || {
            let f = filter.get().trim().to_lowercase();
            tasks.iter().filter(|t| f.is_empty() || t.title.to_lowercase().contains(&f)).cloned().collect::<Vec<_>>()
        }
    };
    let shown2 = shown.clone();
    let col_name = move |id: &str| columns.iter().find(|c| c.0 == id).map(|c| c.1.clone()).unwrap_or_else(|| "a deleted column".into());
    view! {
        <section class="card overflow-x-auto" aria-labelledby="tbl-archived">
            <button type="button" on:click=move |_| expanded.update(|v| *v = !*v) aria-expanded=move || expanded.get().to_string() aria-controls="tbl-archived-rows"
                class="w-full px-5 py-3.5 flex items-center gap-3 text-left hover:bg-surface-2/40">
                <span class="contents" inner_html=ui::fill(fill::ARCHIVE, "size-4 text-subtle shrink-0")></span>
                <span id="tbl-archived" class="text-base leading-[1.4] font-semibold">"Archived"</span>
                <span class="text-xs leading-[1.5] text-muted">{move || { let n = shown().len(); format!("{n} task{}", if n == 1 { "" } else { "s" }) }}</span>
                <span class=move || if expanded.get() { "ml-auto contents [&>svg]:ml-auto [&>svg]:transition-transform [&>svg]:rotate-180" } else { "ml-auto contents [&>svg]:ml-auto [&>svg]:transition-transform" }
                    inner_html=icons::CARET></span>
            </button>
            {move || expanded.get().then(|| {
                let rows = shown2();
                let empty = rows.is_empty();
                view! {
                    <table id="tbl-archived-rows" class="w-full text-sm table-fixed" style="min-width: 860px">
                        <colgroup><col class="w-[316px]" /><col class="w-[150px]" /><col class="w-[128px]" /><col /><col class="w-[120px]" /></colgroup>
                        <thead>
                            <tr class="h-[45px]">
                                {["Task", "Was in", "Owner", "Archived"].into_iter().enumerate().map(|(i, h)| view! {
                                    <th scope="col" class=if i == 0 { "text-left text-xs leading-[1.3] font-semibold text-faint pl-4" } else { "text-left text-xs leading-[1.3] font-semibold text-faint" }>{h}</th>
                                }).collect_view()}
                                <th><span class="sr-only">"Restore"</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            {rows.into_iter().map(|t| {
                                let id = t.id.clone();
                                let restore = (t.id.clone(), t.title.clone());
                                let when = t.archived_at.as_deref().map(ui::d_mmm_y).unwrap_or_default();
                                let by = t.archived_by.clone().map(|b| format!(" by {b}")).unwrap_or_default();
                                view! {
                                    <tr class="border-t border-line bg-surface-2/40 hover:bg-surface-2 cursor-pointer" on:click=move |_| if let Some(o) = open { o.0.run(id.clone()) }>
                                        <td class="pl-4 pr-3 h-[46px] font-semibold truncate text-muted">{t.title.clone()}</td>
                                        <td class="pr-2 text-xs text-muted truncate">{col_name(&t.column_id)}</td>
                                        <td class="pr-2 text-xs text-muted truncate">{match t.assignee.clone() {
                                            Some(a) => view! { <span>{a}</span> }.into_any(),
                                            None => view! { <span class="text-faint">"—"</span> }.into_any(),
                                        }}</td>
                                        <td class="pr-2 text-xs text-muted truncate">{format!("{when}{by}")}</td>
                                        <td class="pr-3 text-right">{(can_edit && actions.is_some()).then(|| {
                                            let restore = restore.clone();
                                            view! {
                                                <button type="button" class="btn-secondary btn-sm" on:click=move |e| {
                                                    e.stop_propagation();
                                                    if let Some(a) = actions { a.unarchive.run(restore.clone()) }
                                                }>
                                                    <span class="contents" inner_html=ui::lucide(ui::lucide::UNDO_2, "size-3.5")></span>"Restore"
                                                </button>
                                            }
                                        })}</td>
                                    </tr>
                                }
                            }).collect_view()}
                            {empty.then(|| view! { <tr class="border-t border-line"><td colspan="5" class="px-4 py-3 text-faint text-xs">"No archived tasks"</td></tr> })}
                        </tbody>
                    </table>
                }
            })}
        </section>
    }
}

#[component]
fn NewBoard(project_id: String, close: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let color = RwSignal::new(BOARD_COLORS[0].0.to_string());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let navigate = use_navigate();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let navigate = navigate.clone();
        let project_id = project_id.clone();
        spawn_local(async move {
            let body = json!({ "name": name.get_untracked(), "color": color.get_untracked() });
            match api::post::<Value, _>(&format!("/api/boards/{project_id}/boards"), &body).await {
                Ok(v) => {
                    close.run(());
                    navigate(&format!("/boards/{}", v["id"].as_str().unwrap_or_default()), Default::default());
                }
                Err(e) => { error.try_set(Some(e.error)); }
            }
            busy.try_set(false);
        });
    };
    view! {
        <Modal title="New board" close=close description="It starts with the same columns as the project's other boards.">
            <form class="space-y-4" on:submit=submit>
                <div>
                    <label class="label" for="board-name">"Name"</label>
                    <input id="board-name" class="input" autofocus required placeholder="e.g. Design"
                        prop:value=name on:input=move |e| name.set(event_target_value(&e)) />
                </div>
                <ColorPicker color=color label="Board colour" />
                {move || error.get().map(|e| view! { <p class="text-sm text-delayed">{e}</p> })}
                <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Creating…" } else { "Create board" }}</button>
            </form>
        </Modal>
    }
}
