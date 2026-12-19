//! Project automations (src/app/(app)/boards/[id]/automations + src/components/boards/AutomationsView.tsx).
//! Rules list on the left, rule editor on the right. Rules belong to the project (the main board); a sub-board's
//! address forwards to its project. Rules are data from a fixed whitelist; the server re-checks every one.
use crate::api;
use crate::ui::{self, lucide, toasts};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_params_map};
use leptos_router::NavigateOptions;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ───────────── Rule shapes (src/lib/automation-rules.ts) ─────────────

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
enum Trigger {
    #[serde(rename = "TASK_MOVED")]
    Moved { #[serde(rename = "columnId")] column_id: Option<String> },
    #[serde(rename = "TASK_CREATED")]
    Created,
    #[serde(rename = "TASK_ASSIGNED")]
    Assigned,
    #[serde(rename = "PRIORITY_CHANGED")]
    Priority { priority: Option<String> },
    #[serde(rename = "CHECKLIST_COMPLETED")]
    ChecklistCompleted,
    #[serde(rename = "BLOCKER_ADDED")]
    BlockerAdded,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
enum Condition {
    #[serde(rename = "PRIORITY_IS")]
    PriorityIs { priority: String },
    #[serde(rename = "LABEL_HAS")]
    LabelHas { label: String },
    #[serde(rename = "ASSIGNEE_IS")]
    AssigneeIs { #[serde(rename = "userId")] user_id: Option<String> },
    #[serde(rename = "IN_COLUMN")]
    InColumn { #[serde(rename = "columnId")] column_id: String },
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
enum Action {
    #[serde(rename = "ASSIGN")]
    Assign { #[serde(rename = "userId")] user_id: String },
    #[serde(rename = "SET_PRIORITY")]
    SetPriority { priority: String },
    #[serde(rename = "MOVE_TO")]
    MoveTo { #[serde(rename = "columnId")] column_id: String },
    #[serde(rename = "NOTIFY")]
    Notify { to: String, #[serde(rename = "userId", default, skip_serializing_if = "Option::is_none")] user_id: Option<String> },
    #[serde(rename = "ADD_LABEL")]
    AddLabel { label: String },
    #[serde(rename = "SET_DUE_IN")]
    SetDueIn { days: i64 },
    #[serde(rename = "CLEAR_BLOCKER")]
    ClearBlocker,
    #[serde(rename = "POST_IN")]
    PostIn { #[serde(rename = "channelId")] channel_id: String },
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Rule {
    name: String,
    trigger: Trigger,
    conditions: Vec<Condition>,
    actions: Vec<Action>,
}

const PRIORITIES: [&str; 4] = ["LOW", "MEDIUM", "HIGH", "URGENT"];
const TRIGGERS: [(&str, &str); 6] = [
    ("TASK_MOVED", "A task moves to"), ("TASK_CREATED", "A task is created"), ("TASK_ASSIGNED", "A task is assigned"),
    ("PRIORITY_CHANGED", "Priority changes to"), ("CHECKLIST_COMPLETED", "The checklist is completed"), ("BLOCKER_ADDED", "A blocker is added"),
];
const CONDITIONS: [(&str, &str); 4] = [("PRIORITY_IS", "Priority"), ("LABEL_HAS", "Labels"), ("ASSIGNEE_IS", "Assignee"), ("IN_COLUMN", "Status")];
const ACTIONS: [(&str, &str); 8] = [
    ("ASSIGN", "Assign"), ("SET_PRIORITY", "Set priority"), ("MOVE_TO", "Move to"), ("NOTIFY", "Notify"), ("ADD_LABEL", "Add label"),
    ("SET_DUE_IN", "Set due date"), ("CLEAR_BLOCKER", "Clear blocker"), ("POST_IN", "Post in"),
];
const NOTIFY: [(&str, &str); 4] = [("ASSIGNEE", "The assignee"), ("CREATOR", "The task creator"), ("OWNER", "The board owner"), ("USER", "A person")];

fn cap(s: &str) -> String {
    let l = s.to_lowercase();
    let mut c = l.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
fn trigger_key(t: &Trigger) -> &'static str {
    match t {
        Trigger::Moved { .. } => "TASK_MOVED", Trigger::Created => "TASK_CREATED", Trigger::Assigned => "TASK_ASSIGNED",
        Trigger::Priority { .. } => "PRIORITY_CHANGED", Trigger::ChecklistCompleted => "CHECKLIST_COMPLETED", Trigger::BlockerAdded => "BLOCKER_ADDED",
    }
}
fn cond_key(c: &Condition) -> &'static str {
    match c { Condition::PriorityIs { .. } => "PRIORITY_IS", Condition::LabelHas { .. } => "LABEL_HAS", Condition::AssigneeIs { .. } => "ASSIGNEE_IS", Condition::InColumn { .. } => "IN_COLUMN" }
}
fn action_key(a: &Action) -> &'static str {
    match a {
        Action::Assign { .. } => "ASSIGN", Action::SetPriority { .. } => "SET_PRIORITY", Action::MoveTo { .. } => "MOVE_TO", Action::Notify { .. } => "NOTIFY",
        Action::AddLabel { .. } => "ADD_LABEL", Action::SetDueIn { .. } => "SET_DUE_IN", Action::ClearBlocker => "CLEAR_BLOCKER", Action::PostIn { .. } => "POST_IN",
    }
}

#[derive(Clone, Deserialize)]
struct Opt {
    id: String,
    name: String,
}
#[derive(Clone, Deserialize)]
struct BoardInfo {
    id: String,
    name: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    enabled: bool,
    runs: i64,
    last_run_at: Option<String>,
    last_run_note: Option<String>,
    rule: Rule,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Legacy {
    id: String,
    board_name: String,
    name: String,
    enabled: bool,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    board: BoardInfo,
    can_manage: bool,
    columns: Vec<Opt>,
    users: Vec<Opt>,
    channels: Vec<Opt>,
    rules: Vec<Row>,
    legacy: Vec<Legacy>,
}

fn name_of(list: &[Opt], id: &str) -> Option<String> { list.iter().find(|o| o.id == id).map(|o| o.name.clone()) }

fn describe_trigger(t: &Trigger, d: &Data) -> String {
    match t {
        Trigger::Moved { column_id } => format!("When a task moves to {}", match column_id {
            Some(c) => name_of(&d.columns, c).unwrap_or_else(|| "a deleted column".into()),
            None => "any column".into(),
        }),
        Trigger::Priority { priority } => format!("When priority changes to {}", priority.as_deref().map(cap).unwrap_or_else(|| "anything".into())),
        other => {
            let l = TRIGGERS.iter().find(|(k, _)| *k == trigger_key(other)).map(|(_, l)| *l).unwrap_or("");
            format!("When {}{}", l[..1].to_lowercase(), &l[1..])
        }
    }
}
fn describe_action(a: &Action, d: &Data) -> String {
    match a {
        Action::Assign { user_id } => format!("Assign {}", name_of(&d.users, user_id).unwrap_or_else(|| "someone".into())),
        Action::SetPriority { priority } => format!("Set priority to {}", cap(priority)),
        Action::MoveTo { column_id } => format!("Move to {}", name_of(&d.columns, column_id).unwrap_or_else(|| "a deleted column".into())),
        Action::Notify { to, user_id } => format!("Notify {}", if to == "USER" {
            name_of(&d.users, user_id.as_deref().unwrap_or("")).unwrap_or_else(|| "someone".into())
        } else {
            NOTIFY.iter().find(|(k, _)| k == to).map(|(_, l)| l.replace("The ", "the ")).unwrap_or_default()
        }),
        Action::AddLabel { label } => format!("Add label #{label}"),
        Action::SetDueIn { days } => if *days == 0 { "Set due today".into() } else { format!("Set due in {days} day{}", if *days == 1 { "" } else { "s" }) },
        Action::ClearBlocker => "Clear the blocker".into(),
        Action::PostIn { channel_id } => format!("Post in #{}", name_of(&d.channels, channel_id).unwrap_or_else(|| "deleted-channel".into())),
    }
}
fn describe_actions(a: &[Action], d: &Data) -> String {
    a.iter().enumerate().map(|(i, a)| {
        let s = describe_action(a, d);
        if i == 0 { s } else { s[..1].to_lowercase() + &s[1..] }
    }).collect::<Vec<_>>().join(", then ")
}

fn find_col(cols: &[Opt], word: &str) -> Option<String> { cols.iter().find(|c| c.name.to_lowercase().contains(word)).map(|c| c.id.clone()) }

/// Ready-made rules under "Templates". Column ids come from the board by name.
fn templates(cols: &[Opt]) -> Vec<(&'static str, Option<Rule>)> {
    let last = cols.last().map(|c| c.id.clone());
    let r = |name: &str, trigger: Trigger, actions: Vec<Action>| Rule { name: name.into(), trigger, conditions: vec![], actions };
    vec![
        ("When a task moves to Review → notify the board owner",
            find_col(cols, "review").map(|c| r("Review hand-off", Trigger::Moved { column_id: Some(c) }, vec![Action::Notify { to: "OWNER".into(), user_id: None }]))),
        ("When priority changes to Urgent → move to In progress and notify the assignee",
            find_col(cols, "progress").or_else(|| cols.get(1).map(|c| c.id.clone())).map(|c| r("Urgent fast-track", Trigger::Priority { priority: Some("URGENT".into()) },
                vec![Action::MoveTo { column_id: c }, Action::Notify { to: "ASSIGNEE".into(), user_id: None }]))),
        ("When the checklist is completed → move to Review",
            find_col(cols, "review").or(last.clone()).map(|c| r("Checklist done → Review", Trigger::ChecklistCompleted, vec![Action::MoveTo { column_id: c }]))),
        ("When a blocker is added → set priority High and notify the board owner",
            Some(r("Escalate blockers", Trigger::BlockerAdded, vec![Action::SetPriority { priority: "HIGH".into() }, Action::Notify { to: "OWNER".into(), user_id: None }]))),
        ("When a task moves to Done → clear the blocker",
            last.map(|c| r("Tidy up on Done", Trigger::Moved { column_id: Some(c) }, vec![Action::ClearBlocker]))),
    ]
}

fn blank(cols: &[Opt]) -> Rule {
    Rule { name: "New automation".into(), trigger: Trigger::Moved { column_id: cols.last().map(|c| c.id.clone()) }, conditions: vec![], actions: vec![Action::Notify { to: "ASSIGNEE".into(), user_id: None }] }
}

#[derive(Clone, PartialEq)]
enum Sel {
    Rule(String),
    New,
}

#[derive(Clone)]
struct Ask {
    title: String,
    body: String,
    label: &'static str,
    then: Callback<()>,
}

const CHIP: &str = "h-control rounded-full border border-hover bg-surface-2 px-3.5 text-xs leading-[1.5] text-fg outline-none focus:border-focus disabled:opacity-50";
const CHIP_KEY: &str = "h-control rounded-full bg-brand-subtle px-3.5 text-xs leading-[1.5] text-brand-text outline-none border border-transparent focus:border-focus";
const CHIP_GO: &str = "h-control rounded-full bg-delivered-bg px-3.5 text-xs leading-[1.5] text-delivered outline-none border border-transparent focus:border-focus";
const X_BTN: &str = "size-11 grid place-items-center rounded-full text-muted hover:text-delayed hover:bg-surface-2";
const CHEVRON_LEFT: &str = r#"<path d="m15 18-6-6 6-6"/>"#;

fn icon(body: &str, class: &str) -> impl IntoView { view! { <span class="contents" inner_html=ui::lucide(body, class)></span> } }
fn zap(on: bool) -> impl IntoView { icon(lucide::ZAP, if on { "size-4 shrink-0 text-brand-text fill-brand" } else { "size-4 shrink-0 text-subtle fill-subtle" }) }

fn toggle(on: bool, label: String, disabled: Signal<bool>, change: impl Fn(bool) + 'static) -> impl IntoView {
    view! {
        <button role="switch" aria-checked=on.to_string() aria-label=label disabled=move || disabled.get()
            on:click=move |e| { e.stop_propagation(); change(!on) }
            class="relative h-11 w-11 -my-2 -mx-1 shrink-0 grid place-items-center disabled:cursor-not-allowed disabled:opacity-50">
            <span class=if on { "block h-5 w-9 rounded-full transition-colors bg-brand" } else { "block h-5 w-9 rounded-full transition-colors bg-line" }>
                <span class=if on { "block size-4 mt-0.5 rounded-full bg-white transition-transform translate-x-[18px]" } else { "block size-4 mt-0.5 rounded-full bg-white transition-transform translate-x-0.5" }></span>
            </span>
        </button>
    }
}

fn err_text(e: api::ApiErr) -> String { if e.error.is_empty() { "Something went wrong".into() } else { e.error } }

#[component]
pub fn AutomationsPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.with(|p| p.get("id").unwrap_or_default());
    let data = RwSignal::new(None::<Result<Data, String>>);
    let selected = RwSignal::new(None::<Sel>);
    let draft = RwSignal::new(None::<Rule>);
    let pending = RwSignal::new(false);
    let test = RwSignal::new(None::<String>);
    let templates_open = RwSignal::new(false);
    let ask = RwSignal::new(None::<Ask>);
    let t = toasts();
    let navigate = use_navigate();

    // Load; `keep` picks the rule to show afterwards (None = keep the current selection, or the first rule).
    let load = {
        let navigate = navigate.clone();
        Callback::new(move |keep: Option<Sel>| {
            let asked = id();
            let navigate = navigate.clone();
            spawn_local(async move {
                match api::get::<Data>(&format!("/api/boards/{asked}/automations")).await {
                    Ok(d) => {
                        if d.board.id != asked {
                            navigate(&format!("/boards/{}/automations", d.board.id), NavigateOptions { replace: true, ..Default::default() });
                        }
                        let want = keep.or_else(|| selected.get_untracked());
                        let row = match &want {
                            Some(Sel::Rule(r)) => d.rules.iter().find(|x| &x.id == r).or(d.rules.first()),
                            Some(Sel::New) => None,
                            None => d.rules.first(),
                        };
                        if want != Some(Sel::New) {
                            selected.try_set(row.map(|r| Sel::Rule(r.id.clone())));
                            draft.try_set(row.map(|r| r.rule.clone()));
                        }
                        data.try_set(Some(Ok(d)));
                    }
                    Err(e) if e.signed_out() => {}
                    Err(e) => { data.try_set(Some(Err(err_text(e)))); }
                }
            });
        })
    };
    Effect::new(move |_| { id(); selected.set(None); load.run(None); });

    let current = move || -> Option<Row> {
        let sel = selected.get();
        data.with(|d| match (d, sel) { (Some(Ok(d)), Some(Sel::Rule(r))) => d.rules.iter().find(|x| x.id == r).cloned(), _ => None })
    };
    let dirty = move || {
        let Some(dr) = draft.get() else { return false };
        match selected.get() { Some(Sel::New) => true, _ => current().map(|c| c.rule != dr).unwrap_or(false) }
    };
    let board_id = move || data.with(|d| match d { Some(Ok(d)) => d.board.id.clone(), _ => id() });

    // POST, toast, reload.
    let run = Callback::new(move |(path, body, ok, keep): (String, Value, Option<String>, Option<Sel>)| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&path, &body).await {
                Ok(_) => { if let Some(m) = ok { t.info(m); } load.run(keep); }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(err_text(e)),
            }
            pending.try_set(false);
        });
    });
    let start_new = Callback::new(move |rule: Option<Rule>| {
        let cols = data.with(|d| match d { Some(Ok(d)) => d.columns.clone(), _ => vec![] });
        selected.set(Some(Sel::New));
        draft.set(Some(rule.unwrap_or_else(|| blank(&cols))));
        test.set(None);
        templates_open.set(false);
    });
    let pick = Callback::new(move |r: Row| {
        if selected.get_untracked() == Some(Sel::Rule(r.id.clone())) { return; }
        let go = Callback::new(move |_| { selected.set(Some(Sel::Rule(r.id.clone()))); draft.set(Some(r.rule.clone())); test.set(None); });
        if dirty() {
            ask.set(Some(Ask { title: "Discard your changes?".into(), body: "This automation has edits that aren't saved.".into(), label: "Discard", then: go }));
        } else {
            go.run(());
        }
    });
    let save = Callback::new(move |_| {
        let Some(rule) = draft.get_untracked() else { return };
        let sel = selected.get_untracked();
        let bid = board_id();
        pending.set(true);
        spawn_local(async move {
            let aid = match &sel { Some(Sel::Rule(r)) => Some(r.clone()), _ => None };
            match api::post::<Value, _>(&format!("/api/boards/{bid}/automations"), &json!({ "id": aid, "rule": rule })).await {
                Ok(v) => {
                    t.info("Automation saved");
                    let nid = v["id"].as_str().unwrap_or_default().to_string();
                    selected.try_set(Some(Sel::Rule(nid.clone())));
                    load.run(Some(Sel::Rule(nid)));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(err_text(e)),
            }
            pending.try_set(false);
        });
    });
    let run_test = Callback::new(move |_| {
        let Some(rule) = draft.get_untracked() else { return };
        let bid = board_id();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/boards/{bid}/automations/test"), &json!({ "rule": rule })).await {
                Ok(v) => {
                    let n = v["count"].as_i64().unwrap_or(0);
                    let ex: Vec<String> = v["examples"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| format!("“{s}”")).collect()).unwrap_or_default();
                    test.try_set(Some(if n > 0 {
                        format!("Matches {n} task{} right now — e.g. {}. Nothing was changed.", if n == 1 { "" } else { "s" }, ex.join(", "))
                    } else {
                        "No task matches this rule right now. Nothing was changed.".into()
                    }));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { test.try_set(Some(err_text(e))); }
            }
            pending.try_set(false);
        });
    });

    let esc = window_event_listener(leptos::ev::keydown, move |e| {
        if e.key() == "Escape" && templates_open.get_untracked() { e.stop_propagation(); templates_open.set(false); }
    });
    on_cleanup(move || esc.remove());

    view! {
        {move || ask.get().map(|a| {
            let then = a.then;
            view! {
                <ui::Confirm title=a.title body=a.body confirm_label=a.label danger=true
                    on_confirm=Callback::new(move |_| { ask.set(None); then.run(()) })
                    on_cancel=Callback::new(move |_| ask.set(None)) />
            }
        })}
        {move || match data.get() {
            None => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
            Some(Err(e)) => view! { <div class="page"><h1 class="h1">{e}</h1><div class="mt-6"><a href="/projects" class="btn-primary">"Back to Projects"</a></div></div> }.into_any(),
            Some(Ok(d)) => {
                let can = d.can_manage;
                let total: i64 = d.rules.iter().map(|r| r.runs).sum();
                let on = d.rules.iter().filter(|r| r.enabled).count();
                let n = d.rules.len();
                let dd = StoredValue::new(d.clone());
                let pend = Signal::derive(move || pending.get());
                view! {
                    <div class="page space-y-8">
                        <div class="flex flex-wrap items-end gap-4">
                            <div class="mr-auto min-w-0">
                                <a href=format!("/boards/{}", d.board.id) class="inline-flex items-center gap-1 text-xs leading-[1.5] text-brand-text hover:underline mb-1">{icon(CHEVRON_LEFT, "size-3.5")}{d.board.name.clone()}</a>
                                <h1 class="h1 flex items-center gap-2">{icon(lucide::ZAP, "size-6 text-brand-text fill-brand")}"Automations"</h1>
                                <p class="text-sm leading-[1.5] text-muted mt-1">"Rules apply to this project and all its boards. Columns are matched by name on each board. They can only use the actions listed here."</p>
                            </div>
                            {can.then(|| view! {
                                <div class="flex items-center gap-3">
                                    <div class="relative">
                                        <button class="btn-secondary btn-sm" aria-expanded=move || templates_open.get().to_string() on:click=move |_| templates_open.update(|v| *v = !*v)>"Templates"</button>
                                        <Show when=move || templates_open.get()>
                                            <div class="fixed inset-0 z-20" on:click=move |_| templates_open.set(false)></div>
                                            <div role="menu" class="absolute right-0 top-[calc(100%+8px)] z-30 w-[380px] max-w-[calc(100vw-32px)] rounded-xl border border-line-strong bg-surface-2 p-1.5 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]">
                                                {templates(&dd.with_value(|d| d.columns.clone())).into_iter().map(|(label, rule)| {
                                                    let off = rule.is_none();
                                                    view! {
                                                        <button role="menuitem" disabled=off on:click=move |_| if let Some(r) = rule.clone() { start_new.run(Some(r)) }
                                                            class="w-full text-left flex gap-2.5 items-start px-2.5 py-2.5 rounded text-xs leading-[1.5] hover:bg-line disabled:opacity-50">
                                                            {icon(lucide::ZAP, "size-4 mt-0.5 shrink-0 text-brand-soft")}{label}
                                                        </button>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        </Show>
                                    </div>
                                    <button class="btn-primary btn-sm" on:click=move |_| start_new.run(None)>"New automation"</button>
                                </div>
                            })}
                        </div>

                        {move || if n == 0 && selected.get() != Some(Sel::New) {
                            view! {
                                <div class="card p-8 text-center flex flex-col items-center gap-2">
                                    {icon(lucide::ZAP, "size-6 text-brand-text fill-brand")}
                                    <p class="text-base font-semibold">"No automations on this project yet"</p>
                                    <p class="text-sm text-muted max-w-md">"Rules move, assign, label or notify for you when a task changes — for example, when a task moves to Review."</p>
                                    {can.then(|| view! {
                                        <div class="flex gap-3 mt-2">
                                            <button class="btn-primary btn-sm" on:click=move |_| start_new.run(None)>"New automation"</button>
                                            <button class="btn-ghost btn-sm" on:click=move |_| templates_open.set(true)>"Start from a template"</button>
                                        </div>
                                    })}
                                </div>
                            }.into_any()
                        } else {
                            view! {
                                <div class="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_460px] gap-4 row-stretch">
                                    <section class="card p-6 min-w-0">
                                        <h2 class="text-base leading-[1.5] font-semibold">{format!("{n} automation{}", if n == 1 { "" } else { "s" })}</h2>
                                        <p class="text-xs leading-[1.5] text-muted">{format!("Ran {total} time{} in total · {on} on", if total == 1 { "" } else { "s" })}</p>
                                        <ul class="mt-4 space-y-4">
                                            {dd.with_value(|d| d.rules.clone()).into_iter().map(|r| {
                                                let rid = r.id.clone();
                                                let rid2 = r.id.clone();
                                                let is_sel = move || selected.get() == Some(Sel::Rule(rid.clone()));
                                                let is_sel2 = is_sel.clone();
                                                let summary = dd.with_value(|d| format!("{} → {}", describe_trigger(&r.rule.trigger, d), describe_actions(&r.rule.actions, d)));
                                                let last = r.last_run_at.clone();
                                                let runs = r.runs;
                                                let row = r.clone();
                                                let label = format!("{} {}", r.rule.name, if r.enabled { "on" } else { "off" });
                                                view! {
                                                    <li>
                                                        <div class=move || if is_sel() { "rounded-lg px-4 py-4 flex items-center gap-4 border cursor-pointer border-selected bg-brand-subtle" } else { "rounded-lg px-4 py-4 flex items-center gap-4 border cursor-pointer border-transparent bg-surface-2 hover:border-line" }
                                                            on:click=move |_| pick.run(row.clone())>
                                                            {zap(r.enabled)}
                                                            <button class="flex-1 min-w-0 text-left" aria-pressed=move || is_sel2().to_string()>
                                                                <span class=if r.enabled { "block text-sm leading-[1.5] font-medium truncate" } else { "block text-sm leading-[1.5] font-medium truncate text-muted" }>{r.rule.name.clone()}</span>
                                                                <span class="block text-xs leading-[1.5] text-muted truncate">{summary}</span>
                                                            </button>
                                                            <span class="text-xs text-muted whitespace-nowrap">{move || format!("{runs} run{}{}", if runs == 1 { "" } else { "s" },
                                                                match (&last, selected.get() == Some(Sel::Rule(rid2.clone()))) { (Some(l), true) => format!(" · {}", ui::d_mmm(l)), _ => String::new() })}</span>
                                                            {toggle(r.enabled, label, Signal::derive(move || !can || pend.get()), {
                                                                let id = r.id.clone();
                                                                move |v| run.run((format!("/api/automations/{id}/enabled"), json!({ "enabled": v }),
                                                                    Some(if v { "Automation turned on".into() } else { "Automation turned off".into() }), None))
                                                            })}
                                                        </div>
                                                    </li>
                                                }
                                            }).collect_view()}
                                            <Show when=move || selected.get() == Some(Sel::New)>
                                                <li><div class="rounded-lg px-4 py-4 flex items-center gap-4 border border-selected bg-brand-subtle">{zap(true)}<span class="text-sm font-medium">"New automation (not saved)"</span></div></li>
                                            </Show>
                                        </ul>
                                    </section>
                                    {move || {
                                        // A new editor for each selection (the React key).
                                        let sel = selected.get();
                                        draft.with_untracked(|d| d.is_some()).then(|| view! {
                                            <Editor data=dd draft=draft can_manage=can sel=sel.clone() current=current() pending=pend test=test
                                                on_test=run_test on_save=save
                                                on_delete=Callback::new(move |_| {
                                                    let Some(Sel::Rule(aid)) = selected.get_untracked() else { return };
                                                    let name = draft.with_untracked(|d| d.as_ref().map(|d| d.name.clone()).unwrap_or_default());
                                                    ask.set(Some(Ask {
                                                        title: format!("Delete “{name}”?"), body: "The rule stops running. Its past runs stay in each task's activity log.".into(), label: "Delete automation",
                                                        then: Callback::new(move |_| {
                                                            selected.set(None); draft.set(None);
                                                            run.run((format!("/api/automations/{aid}/delete"), json!({}), Some("Automation deleted".into()), None));
                                                        }),
                                                    }));
                                                })
                                                on_cancel=Callback::new(move |_| {
                                                    let first = dd.with_value(|d| d.rules.first().cloned());
                                                    selected.set(first.as_ref().map(|r| Sel::Rule(r.id.clone())));
                                                    draft.set(first.map(|r| r.rule));
                                                    test.set(None);
                                                }) />
                                        })
                                    }}
                                </div>
                            }.into_any()
                        }}

                        {(!d.legacy.is_empty()).then(|| view! {
                            <section class="card p-6" aria-labelledby="legacy-title">
                                <h2 id="legacy-title" class="text-base leading-[1.5] font-semibold">"Older rules on boards"</h2>
                                <p class="text-xs leading-[1.5] text-muted">"These were created on a board and still run there. New rules go on the project."</p>
                                <ul class="mt-3 divide-y divide-line border-y border-line">
                                    {d.legacy.iter().map(|a| {
                                        let (id1, id2, name, bname, en) = (a.id.clone(), a.id.clone(), a.name.clone(), a.board_name.clone(), a.enabled);
                                        view! {
                                            <li class="flex items-center gap-3 min-h-11 py-2">
                                                <span class="flex-1 min-w-0"><span class="block text-sm truncate">{a.name.clone()}</span><span class="block text-xs text-muted truncate">{format!("Older rule on {}", a.board_name)}</span></span>
                                                {if can {
                                                    view! {
                                                        <button class="btn-secondary btn-sm" disabled=move || pending.get()
                                                            on:click=move |_| run.run((format!("/api/automations/{id1}/enabled"), json!({ "enabled": !en }), None, None))>{if en { "Turn off" } else { "Turn on" }}</button>
                                                        <button class=X_BTN aria-label=format!("Remove {name}") disabled=move || pending.get() on:click=move |_| {
                                                            let id = id2.clone();
                                                            ask.set(Some(Ask { title: format!("Remove “{name}”?"), body: format!("It stops running on {bname}."), label: "Remove",
                                                                then: Callback::new(move |_| run.run((format!("/api/automations/{id}/delete"), json!({}), Some("Automation removed".into()), None))) }));
                                                        }>{icon(lucide::X, "size-3.5")}</button>
                                                    }.into_any()
                                                } else {
                                                    view! { <span class=if en { "tag-done" } else { "tag-warning" }>{if en { "On" } else { "Off" }}</span> }.into_any()
                                                }}
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            </section>
                        })}
                    </div>
                }.into_any()
            }
        }}
    }
}

fn boxed(title: &'static str, children: impl IntoView) -> impl IntoView {
    view! {
        <fieldset class="rounded-lg border border-line p-4">
            <legend class="sr-only">{title}</legend>
            <p class="eyebrow text-xs mb-3" aria-hidden="true">{title}</p>
            <div class="flex flex-wrap items-center gap-2">{children}</div>
        </fieldset>
    }
}

fn options(list: &[(&'static str, &'static str)]) -> impl IntoView {
    list.iter().map(|(k, l)| view! { <option value=*k>{*l}</option> }).collect_view()
}
fn opt_list(list: &[Opt], prefix: &'static str) -> impl IntoView {
    list.iter().map(|o| view! { <option value=o.id.clone()>{format!("{prefix}{}", o.name)}</option> }).collect_view()
}
fn priority_opts() -> impl IntoView { PRIORITIES.iter().map(|p| view! { <option value=*p>{cap(p)}</option> }).collect_view() }

#[component]
fn Editor(
    data: StoredValue<Data>,
    draft: RwSignal<Option<Rule>>,
    can_manage: bool,
    sel: Option<Sel>,
    current: Option<Row>,
    pending: Signal<bool>,
    test: RwSignal<Option<String>>,
    on_test: Callback<()>,
    on_save: Callback<()>,
    on_delete: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let ro = !can_manage;
    let cols = data.with_value(|d| d.columns.clone());
    let users = data.with_value(|d| d.users.clone());
    let channels = data.with_value(|d| d.channels.clone());
    let (cols, users, channels) = (StoredValue::new(cols), StoredValue::new(users), StoredValue::new(channels));
    let upd = move |f: &dyn Fn(&mut Rule)| draft.update(|d| if let Some(d) = d { f(d) });
    let is_new = sel == Some(Sel::New);
    let enabled = if is_new { None } else { current.as_ref().map(|c| c.enabled) };

    let new_trigger = move |k: &str| match k {
        "TASK_MOVED" => Trigger::Moved { column_id: cols.with_value(|c| c.last().map(|c| c.id.clone())) },
        "PRIORITY_CHANGED" => Trigger::Priority { priority: Some("URGENT".into()) },
        "TASK_CREATED" => Trigger::Created, "TASK_ASSIGNED" => Trigger::Assigned,
        "CHECKLIST_COMPLETED" => Trigger::ChecklistCompleted, _ => Trigger::BlockerAdded,
    };
    let new_cond = move |k: &str| match k {
        "PRIORITY_IS" => Condition::PriorityIs { priority: "HIGH".into() },
        "LABEL_HAS" => Condition::LabelHas { label: "backend".into() },
        "ASSIGNEE_IS" => Condition::AssigneeIs { user_id: None },
        _ => Condition::InColumn { column_id: cols.with_value(|c| c.first().map(|c| c.id.clone()).unwrap_or_default()) },
    };
    let new_action = move |k: &str| match k {
        "ASSIGN" => Action::Assign { user_id: users.with_value(|u| u.first().map(|u| u.id.clone()).unwrap_or_default()) },
        "SET_PRIORITY" => Action::SetPriority { priority: "HIGH".into() },
        "MOVE_TO" => Action::MoveTo { column_id: cols.with_value(|c| c.last().map(|c| c.id.clone()).unwrap_or_default()) },
        "NOTIFY" => Action::Notify { to: "ASSIGNEE".into(), user_id: None },
        "ADD_LABEL" => Action::AddLabel { label: "follow-up".into() },
        "SET_DUE_IN" => Action::SetDueIn { days: 2 },
        "CLEAR_BLOCKER" => Action::ClearBlocker,
        _ => Action::PostIn { channel_id: channels.with_value(|c| c.first().map(|c| c.id.clone()).unwrap_or_default()) },
    };

    // Re-render the boxes only when the rule's shape changes, so typing in a field keeps its focus.
    let shape = Memo::new(move |_| { draft.with(|d| d.as_ref().map(|d| (
        trigger_key(&d.trigger),
        d.conditions.iter().map(cond_key).collect::<Vec<_>>(),
        d.actions.iter().map(|a| match a { Action::Notify { to, .. } => format!("NOTIFY:{to}"), a => action_key(a).to_string() }).collect::<Vec<_>>(),
    ))) });
    let get_t = move || draft.with(|d| d.as_ref().map(|d| d.trigger.clone()));
    let get_c = move |i: usize| draft.with(|d| d.as_ref().and_then(|d| d.conditions.get(i).cloned()));
    let get_a = move |i: usize| draft.with(|d| d.as_ref().and_then(|d| d.actions.get(i).cloned()));
    let set_c = move |i: usize, c: Condition| upd(&|d| if let Some(x) = d.conditions.get_mut(i) { *x = c.clone() });
    let set_a = move |i: usize, a: Action| upd(&|d| if let Some(x) = d.actions.get_mut(i) { *x = a.clone() });

    let when = move || {
        shape.with(|_| ()); // read (not just track) so the memo computes and subscribes
        let k = draft.with_untracked(|d| d.as_ref().map(|d| trigger_key(&d.trigger)).unwrap_or(""));
        view! {
            <select class=CHIP_KEY disabled=ro aria-label="Trigger" prop:value=move || get_t().map(|t| trigger_key(&t)).unwrap_or("")
                on:change=move |e| { let t = new_trigger(&event_target_value(&e)); upd(&|d| d.trigger = t.clone()) }>{options(&TRIGGERS)}</select>
            {(k == "TASK_MOVED").then(|| view! {
                <select class=CHIP disabled=ro aria-label="Column" prop:value=move || match get_t() { Some(Trigger::Moved { column_id }) => column_id.unwrap_or_default(), _ => String::new() }
                    on:change=move |e| { let v = event_target_value(&e); upd(&|d| d.trigger = Trigger::Moved { column_id: Some(v.clone()).filter(|v| !v.is_empty()) }) }>
                    <option value="">"Any column"</option>{cols.with_value(|c| opt_list(c, ""))}
                </select>
            })}
            {(k == "PRIORITY_CHANGED").then(|| view! {
                <select class=CHIP disabled=ro aria-label="Priority" prop:value=move || match get_t() { Some(Trigger::Priority { priority }) => priority.unwrap_or_default(), _ => String::new() }
                    on:change=move |e| { let v = event_target_value(&e); upd(&|d| d.trigger = Trigger::Priority { priority: Some(v.clone()).filter(|v| !v.is_empty()) }) }>
                    <option value="">"Anything"</option>{priority_opts()}
                </select>
            })}
        }
    };

    let only_if = move || {
        shape.with(|_| ()); // read (not just track) so the memo computes and subscribes
        let conds = draft.with_untracked(|d| d.as_ref().map(|d| d.conditions.clone()).unwrap_or_default());
        let n = conds.len();
        view! {
            {(n == 0).then(|| view! { <span class="text-xs text-muted">"Always"</span> })}
            {conds.into_iter().enumerate().map(|(i, c)| {
                let k = cond_key(&c);
                view! {
                    <div class="flex flex-wrap items-center gap-2 w-full">
                        <select class=CHIP disabled=ro aria-label="Condition" prop:value=move || get_c(i).map(|c| cond_key(&c)).unwrap_or("")
                            on:change=move |e| set_c(i, new_cond(&event_target_value(&e)))>{options(&CONDITIONS)}</select>
                        <span class="h-control px-3 grid place-items-center rounded-full border border-line text-xs">{if k == "LABEL_HAS" { "has" } else { "is" }}</span>
                        {match k {
                            "PRIORITY_IS" => view! {
                                <select class=CHIP disabled=ro aria-label="Priority" prop:value=move || match get_c(i) { Some(Condition::PriorityIs { priority }) => priority, _ => String::new() }
                                    on:change=move |e| set_c(i, Condition::PriorityIs { priority: event_target_value(&e) })>{priority_opts()}</select>
                            }.into_any(),
                            "LABEL_HAS" => view! {
                                <input class=format!("{CHIP} w-32") disabled=ro aria-label="Label" maxlength="40" prop:value=move || match get_c(i) { Some(Condition::LabelHas { label }) => label, _ => String::new() }
                                    on:input=move |e| set_c(i, Condition::LabelHas { label: event_target_value(&e) }) />
                            }.into_any(),
                            "ASSIGNEE_IS" => view! {
                                <select class=CHIP disabled=ro aria-label="Assignee" prop:value=move || match get_c(i) { Some(Condition::AssigneeIs { user_id }) => user_id.unwrap_or_default(), _ => String::new() }
                                    on:change=move |e| { let v = event_target_value(&e); set_c(i, Condition::AssigneeIs { user_id: Some(v).filter(|v| !v.is_empty()) }) }>
                                    <option value="">"Unassigned"</option>{users.with_value(|u| opt_list(u, ""))}
                                </select>
                            }.into_any(),
                            _ => view! {
                                <select class=CHIP disabled=ro aria-label="Column" prop:value=move || match get_c(i) { Some(Condition::InColumn { column_id }) => column_id, _ => String::new() }
                                    on:change=move |e| set_c(i, Condition::InColumn { column_id: event_target_value(&e) })>{cols.with_value(|c| opt_list(c, ""))}</select>
                            }.into_any(),
                        }}
                        {(!ro).then(|| view! {
                            <button class=X_BTN aria-label="Remove condition" on:click=move |_| upd(&|d| { if i < d.conditions.len() { d.conditions.remove(i); } })>{icon(lucide::X, "size-3.5")}</button>
                        })}
                    </div>
                }
            }).collect_view()}
            {(!ro && n < 3).then(|| view! {
                <button class="text-xs text-brand-text hover:underline h-11" on:click=move |_| { let c = new_cond("PRIORITY_IS"); upd(&|d| d.conditions.push(c.clone())) }>"+ Add condition"</button>
            })}
        }
    };

    let action_row = move |i: usize, a: Action, many: bool| {
        let actions: Vec<(&'static str, &'static str)> = ACTIONS.iter().copied().filter(|(k, _)| *k != "POST_IN" || channels.with_value(|c| !c.is_empty())).collect();
        view! {
            <select class=CHIP_GO disabled=ro aria-label="Action" prop:value=move || get_a(i).map(|a| action_key(&a)).unwrap_or("")
                on:change=move |e| set_a(i, new_action(&event_target_value(&e)))>{options(&actions)}</select>
            {match a {
                Action::Assign { .. } => view! {
                    <select class=CHIP disabled=ro aria-label="Person" prop:value=move || match get_a(i) { Some(Action::Assign { user_id }) => user_id, _ => String::new() }
                        on:change=move |e| set_a(i, Action::Assign { user_id: event_target_value(&e) })>{users.with_value(|u| opt_list(u, ""))}</select>
                }.into_any(),
                Action::SetPriority { .. } => view! {
                    <select class=CHIP disabled=ro aria-label="Priority" prop:value=move || match get_a(i) { Some(Action::SetPriority { priority }) => priority, _ => String::new() }
                        on:change=move |e| set_a(i, Action::SetPriority { priority: event_target_value(&e) })>{priority_opts()}</select>
                }.into_any(),
                Action::MoveTo { .. } => view! {
                    <select class=CHIP disabled=ro aria-label="Column" prop:value=move || match get_a(i) { Some(Action::MoveTo { column_id }) => column_id, _ => String::new() }
                        on:change=move |e| set_a(i, Action::MoveTo { column_id: event_target_value(&e) })>{cols.with_value(|c| opt_list(c, ""))}</select>
                }.into_any(),
                Action::Notify { to, .. } => view! {
                    <select class=CHIP disabled=ro aria-label="Who" prop:value=move || match get_a(i) { Some(Action::Notify { to, .. }) => to, _ => String::new() }
                        on:change=move |e| {
                            let to = event_target_value(&e);
                            let user_id = if to == "USER" { users.with_value(|u| u.first().map(|u| u.id.clone())) } else { None };
                            set_a(i, Action::Notify { to, user_id })
                        }>{options(&NOTIFY)}</select>
                    {(to == "USER").then(|| view! {
                        <select class=CHIP disabled=ro aria-label="Person" prop:value=move || match get_a(i) { Some(Action::Notify { user_id, .. }) => user_id.unwrap_or_default(), _ => String::new() }
                            on:change=move |e| set_a(i, Action::Notify { to: "USER".into(), user_id: Some(event_target_value(&e)) })>{users.with_value(|u| opt_list(u, ""))}</select>
                    })}
                }.into_any(),
                Action::AddLabel { .. } => view! {
                    <input class=format!("{CHIP} w-32") disabled=ro aria-label="Label" maxlength="40" prop:value=move || match get_a(i) { Some(Action::AddLabel { label }) => label, _ => String::new() }
                        on:input=move |e| set_a(i, Action::AddLabel { label: event_target_value(&e).replace(',', "") }) />
                }.into_any(),
                Action::SetDueIn { .. } => view! {
                    <span class="text-xs text-muted">"in"</span>
                    <input type="number" min="0" max="365" class=format!("{CHIP} w-20") disabled=ro aria-label="Days" prop:value=move || match get_a(i) { Some(Action::SetDueIn { days }) => days.to_string(), _ => String::new() }
                        on:input=move |e| { let v = event_target_value(&e).parse::<f64>().unwrap_or(0.0).round().clamp(0.0, 365.0) as i64; set_a(i, Action::SetDueIn { days: v }) } />
                    <span class="text-xs text-muted">"days"</span>
                }.into_any(),
                Action::ClearBlocker => ().into_any(),
                Action::PostIn { .. } => view! {
                    <select class=CHIP disabled=ro aria-label="Channel" prop:value=move || match get_a(i) { Some(Action::PostIn { channel_id }) => channel_id, _ => String::new() }
                        on:change=move |e| set_a(i, Action::PostIn { channel_id: event_target_value(&e) })>{channels.with_value(|c| opt_list(c, "#"))}</select>
                }.into_any(),
            }}
            {(!ro && many).then(|| view! {
                <button class=X_BTN aria-label="Remove action" on:click=move |_| upd(&|d| { if i < d.actions.len() && d.actions.len() > 1 { d.actions.remove(i); } })>{icon(lucide::X, "size-3.5")}</button>
            })}
        }
        .into_any()
    };

    let then = move || {
        shape.with(|_| ()); // read (not just track) so the memo computes and subscribes
        let acts = draft.with_untracked(|d| d.as_ref().map(|d| d.actions.clone()).unwrap_or_default());
        let many = acts.len() > 1;
        let n = acts.len();
        view! {
            {acts.into_iter().enumerate().map(|(i, a)| boxed(if i == 0 { "Then" } else { "And" }, action_row(i, a, many))).collect_view()}
            {(!ro && n < 5).then(|| view! {
                <button class="text-xs text-brand-text hover:underline h-11 px-4" on:click=move |_| { let a = new_action("NOTIFY"); upd(&|d| d.actions.push(a.clone())) }>"+ Add action"</button>
            })}
        }
    };

    let last = current.as_ref().and_then(|c| c.last_run_at.clone().map(|at| (at, c.last_run_note.clone())));
    let name_ref = NodeRef::<leptos::html::Input>::new();
    if !ro && draft.with_untracked(|d| d.as_ref().map(|d| d.name == "New automation").unwrap_or(false)) {
        request_animation_frame(move || if let Some(el) = name_ref.get_untracked() { el.select() });
    }
    view! {
        <section class="card p-6 space-y-4 min-w-0" aria-label="Rule editor">
            <div class="flex items-start gap-3">
                <div class="flex-1 min-w-0">
                    <input node_ref=name_ref class="w-full bg-transparent text-base leading-[1.5] font-semibold outline-none focus:bg-surface-2 rounded px-1 -mx-1" aria-label="Rule name"
                        readonly=ro maxlength="80" prop:value=move || draft.with(|d| d.as_ref().map(|d| d.name.clone()).unwrap_or_default())
                        on:input=move |e| { let v = event_target_value(&e); upd(&|d| d.name = v.clone()) } />
                    <p class="text-xs leading-[1.5] text-muted">{if ro { "Only the board owner or a manager can change rules" } else if enabled.is_none() { "New rule" } else { "Edit rule" }}</p>
                </div>
                {enabled.map(|on| view! { <span class=if on { "tag-done" } else { "tag-new" }>{if on { "On" } else { "Off" }}</span> })}
            </div>
            {boxed("When", when)}
            {boxed("Only if", only_if)}
            {then}
            <div class="border-t border-line pt-4">
                <p class="eyebrow text-xs mb-3">"Last run"</p>
                <p class="flex items-start gap-2 text-xs leading-[1.5] text-muted">
                    {match last {
                        Some((at, note)) => view! {
                            {icon(lucide::CIRCLE_CHECK, "size-4 shrink-0 text-delivered")}
                            {format!("{}, {}{}", ui::d_mmm(&at), ui::hh_mm(&at), note.map(|n| format!(" · {n}")).unwrap_or_default())}
                        }.into_any(),
                        None => "Hasn’t run yet.".into_any(),
                    }}
                </p>
                {move || test.get().map(|m| view! { <p class="mt-3 rounded-lg bg-brand-subtle text-brand-text text-xs leading-[1.5] px-3 py-2" role="status">{m}</p> })}
            </div>
            <div class="flex flex-wrap items-center gap-3">
                <button class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| on_test.run(())>"Test rule"</button>
                {(!ro).then(|| view! {
                    <button class="btn-primary btn-sm" disabled=move || pending.get() on:click=move |_| on_save.run(())>{move || if pending.get() { "Saving…" } else { "Save" }}</button>
                })}
                {is_new.then(|| view! { <button class="btn-ghost btn-sm" on:click=move |_| on_cancel.run(())>"Cancel"</button> })}
                {(!ro && !is_new).then(|| view! {
                    <button class="ml-auto size-11 grid place-items-center rounded-full text-delayed hover:bg-delayed-bg" aria-label="Delete automation" on:click=move |_| on_delete.run(())>{icon(lucide::TRASH, "size-4")}</button>
                })}
            </div>
        </section>
    }
}
