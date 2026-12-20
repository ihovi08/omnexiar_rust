//! Project settings (src/components/boards/ProjectSettings.tsx and BoardSettingsModals.tsx). The main board is the
//! project: this panel holds everything that belongs to the project as a whole (details, members, fields,
//! automations, archived boards, Trash, danger zone). It is opened from the header on every board of the project.
use crate::projects::{Modal, BOARD_COLORS};
use crate::ui::{self, lucide, toasts};
use crate::{api, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_navigate;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    root: Root,
    can_manage: bool,
    automations: Vec<Auto>,
    legacy_automations: Vec<Legacy>,
    active_sub_boards: Vec<SubBoard>,
    archived_sub_boards: Vec<SubBoard>,
    trash_count: i64,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Root {
    id: String,
    name: String,
    description: Option<String>,
    color: String,
    client: Option<String>,
    budget_hours: Option<i64>,
    archived: bool,
    member_count: i64,
    fields: Vec<FieldDef>,
    milestones: Vec<Milestone>,
}
#[derive(Clone, Deserialize)]
struct FieldDef {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    options: Vec<String>,
}
#[derive(Clone, Deserialize)]
struct Milestone {
    id: String,
    title: String,
    date: String,
}
#[derive(Clone, Deserialize)]
struct Auto {
    name: String,
    enabled: bool,
    runs: i64,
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
struct SubBoard {
    id: String,
    name: String,
    color: String,
    #[serde(default)]
    archived_at: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Sub {
    Details,
    Members,
    Fields,
    Trash,
}

/// A pending confirm dialog.
#[derive(Clone)]
struct Ask {
    title: String,
    body: String,
    label: &'static str,
    danger: bool,
    then: Callback<()>,
}

const ROW: &str = "w-full flex items-center gap-2.5 px-3 min-h-12 md:min-h-11 py-2 text-left text-sm leading-[1.5] text-fg hover:bg-hover focus-visible:bg-hover disabled:opacity-60";
const ICO: &str = "size-4 shrink-0 text-subtle";
const X_BTN: &str = "size-11 grid place-items-center rounded-full text-muted hover:text-delayed hover:bg-surface-2";

fn icon(body: &str, class: &str) -> impl IntoView {
    view! { <span class="contents" inner_html=ui::lucide(body, class)></span> }
}

fn section(title: &'static str, hint: Option<&'static str>, children: impl IntoView) -> impl IntoView {
    view! {
        <section class="space-y-1.5">
            <div class="px-1 flex items-baseline gap-2">
                <h3 class="eyebrow text-xs">{title}</h3>
                {hint.map(|h| view! { <p class="text-xs text-muted truncate">{h}</p> })}
            </div>
            <div class="rounded-xl border border-line bg-surface-2 divide-y divide-line overflow-hidden">{children}</div>
        </section>
    }
}

fn val(s: String) -> impl IntoView {
    (!s.is_empty()).then(|| view! { <span class="text-xs text-muted text-right truncate max-w-[45%]">{s}</span> })
}

// archive-copy.ts
fn archive_confirm(name: &str) -> (String, String, &'static str) {
    (
        format!("Archive “{name}”?"),
        "The project and all its boards are hidden from Overview, the board list and the client portal, and become read-only. Nothing is deleted: tasks, comments and logged time stay. You can restore it any time from Archived on the Boards page.".into(),
        "Archive project",
    )
}
fn restore_confirm(name: &str, project: bool) -> (String, String, &'static str) {
    (
        format!("Restore “{name}”?"),
        if project {
            "The project and its boards come back on Overview, the board list and the client portal, and can be edited again.".into()
        } else {
            "The board comes back in its project and the board list, and can be edited again.".into()
        },
        if project { "Restore project" } else { "Restore board" },
    )
}

fn err_text(e: api::ApiErr, fallback: &str) -> String { if e.error.is_empty() { fallback.to_string() } else { e.error } }

/// The panel and its dialogs. Lives on the board page (outside the part that re-renders after an edit).
#[component]
pub(super) fn ProjectSettings(board_id: String, refresh: Callback<()>, close: Callback<()>) -> impl IntoView {
    let data = RwSignal::new(None::<Data>);
    let failed = RwSignal::new(false);
    let sub = RwSignal::new(None::<Sub>);
    let pending = RwSignal::new(false);
    let ask = RwSignal::new(None::<Ask>);
    let t = toasts();
    let navigate = use_navigate();
    let bid = StoredValue::new(board_id);

    let load = Callback::new(move |_| {
        let id = bid.get_value();
        spawn_local(async move {
            match api::get::<Data>(&format!("/api/boards/{id}/settings")).await {
                Ok(d) => { data.try_set(Some(d)); failed.try_set(false); }
                Err(e) if e.signed_out() => {}
                Err(_) => { failed.try_set(true); }
            }
        });
    });
    load.run(());
    let root_id = move || data.with(|d| d.as_ref().map(|d| d.root.id.clone())).unwrap_or_else(|| bid.get_value());

    // POST, then toast, reload the panel and refresh the board behind it.
    let run = Callback::new(move |(path, body, ok): (String, Value, Option<String>)| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&path, &body).await {
                Ok(_) => {
                    if let Some(m) = ok { t.info(m); }
                    load.run(());
                    refresh.run(());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(err_text(e, "Something went wrong")),
            }
            pending.try_set(false);
        });
    });
    let confirm = move |(title, body, label): (String, String, &'static str), danger: bool, then: Callback<()>| {
        ask.set(Some(Ask { title, body, label, danger, then }));
    };
    let go = {
        let navigate = navigate.clone();
        Callback::new(move |to: String| navigate(&to, Default::default()))
    };
    let delete_board = Callback::new(move |id: String| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/boards/{id}/delete"), &json!({})).await {
                Ok(v) => {
                    close.run(());
                    let to = v["redirect"].as_str().unwrap_or("/projects").to_string();
                    if to == "/projects" || !to.ends_with(&id) { go.run(to) }
                    refresh.run(());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(err_text(e, "Something went wrong")),
            }
            pending.try_set(false);
        });
    });
    let template = Callback::new(move |_| {
        let id = root_id();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/boards/{id}/template"), &json!({})).await {
                Ok(v) => {
                    t.info("Template created — columns and automations copied");
                    close.run(());
                    go.run(format!("/boards/{}", v["id"].as_str().unwrap_or_default()));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(err_text(e, "Something went wrong")),
            }
            pending.try_set(false);
        });
    });
    let back = Callback::new(move |_| { sub.set(None); load.run(()); });

    let body = move || {
        let Some(d) = data.get() else {
            return if failed.get() {
                view! { <p class="text-sm text-muted" role="alert">"Couldn’t load the project settings. Close this and try again."</p> }.into_any()
            } else {
                view! { <div class="space-y-3" aria-busy="true"><div class="skeleton h-24"></div><div class="skeleton h-16"></div><div class="skeleton h-24"></div></div> }.into_any()
            };
        };
        let can = d.can_manage;
        let rid = d.root.id.clone();
        let rname = d.root.name.clone();
        let general = view! {
            {can.then(|| view! {
                <button class=ROW on:click=move |_| sub.set(Some(Sub::Details))>{icon(lucide::PENCIL, ICO)}<span class="flex-1">"Name, colour & details"</span>
                    {val(d.root.budget_hours.map(|h| format!("{h} h budget")).unwrap_or_default())}</button>
            })}
            <button class=ROW on:click=move |_| sub.set(Some(Sub::Members))>{icon(lucide::USERS, ICO)}<span class="flex-1">"Members & access"</span>
                {val(if d.root.member_count > 0 { d.root.member_count.to_string() } else { "Everyone".into() })}</button>
            <button class=ROW on:click=move |_| sub.set(Some(Sub::Fields))>{icon(lucide::HASH, ICO)}<span class="flex-1">"Custom fields"</span>
                {val(if d.root.fields.is_empty() { String::new() } else { d.root.fields.len().to_string() })}</button>
            <button class=ROW disabled=move || pending.get() on:click=move |_| template.run(())>
                {icon(lucide::COPY, ICO)}<span class="flex-1 min-w-0"><span class="block">"Duplicate as a template board"</span>
                <span class="block text-xs text-muted">{format!("Creates a new board called “{} — template” with the same columns and automations and no tasks.", d.root.name)}</span></span></button>
            <a class=ROW href=format!("/api/boards/{rid}/export") download="">{icon(lucide::DOWNLOAD, ICO)}<span class="flex-1">"Export CSV"</span></a>
        };
        let automations = view! {
            {d.automations.is_empty().then(|| view! { <p class="px-3 min-h-11 flex items-center text-sm text-muted">"No automations yet."</p> })}
            {d.automations.iter().map(|a| view! {
                <div class=format!("{ROW} hover:bg-transparent")>
                    {icon(lucide::ZAP, "size-4 shrink-0 text-brand-text")}<span class="flex-1 min-w-0 truncate">{a.name.clone()}</span>
                    <span class="text-xs text-muted">{format!("{} run{}", a.runs, if a.runs == 1 { "" } else { "s" })}</span>
                    <span class=if a.enabled { "tag-done" } else { "tag-warning" }>{if a.enabled { "On" } else { "Off" }}</span>
                </div>
            }).collect_view()}
            <div class="p-2"><a href=format!("/boards/{rid}/automations") class="btn-secondary btn-sm w-full justify-center">"Manage automations"</a></div>
            {(!d.legacy_automations.is_empty()).then(|| view! {
                <div class="p-3 space-y-1">
                    <p class="text-xs font-semibold text-muted">"Older rules on boards"</p>
                    {d.legacy_automations.iter().map(|a| {
                        let (id, name, board, on) = (a.id.clone(), a.name.clone(), a.board_name.clone(), a.enabled);
                        let id2 = id.clone();
                        let (n2, b2) = (name.clone(), board.clone());
                        view! {
                            <div class="flex items-center gap-2 min-h-11">
                                <span class="flex-1 min-w-0"><span class="block text-sm truncate">{name.clone()}</span><span class="block text-xs text-muted truncate">{board.clone()}</span></span>
                                {if can {
                                    view! {
                                        <button role="switch" aria-checked=on.to_string() aria-label=format!("{name} on {board}") disabled=move || pending.get()
                                            on:click=move |_| run.run((format!("/api/automations/{id}/enabled"), json!({ "enabled": !on }), None))
                                            class=if on { "relative h-6 w-10 shrink-0 rounded-full transition-colors bg-brand" } else { "relative h-6 w-10 shrink-0 rounded-full transition-colors bg-line-strong" }>
                                            <span class=if on { "absolute top-0.5 size-5 rounded-full bg-white transition-all left-[18px]" } else { "absolute top-0.5 size-5 rounded-full bg-white transition-all left-0.5" }></span>
                                        </button>
                                        <button class=X_BTN aria-label=format!("Remove {n2}") disabled=move || pending.get()
                                            on:click=move |_| {
                                                let id = id2.clone();
                                                confirm((format!("Remove “{n2}”?"), format!("It stops running on {b2}."), "Remove"), true,
                                                    Callback::new(move |_| run.run((format!("/api/automations/{id}/delete"), json!({}), Some("Automation removed".into())))));
                                            }>{icon(lucide::X, "size-3.5")}</button>
                                    }.into_any()
                                } else {
                                    view! { <span class=if on { "tag-done" } else { "tag-warning" }>{if on { "On" } else { "Off" }}</span> }.into_any()
                                }}
                            </div>
                        }
                    }).collect_view()}
                </div>
            })}
        };
        let n_archived = d.archived_sub_boards.len();
        let boards = view! {
            {d.active_sub_boards.is_empty().then(|| view! { <p class="px-3 min-h-11 flex items-center text-sm text-muted">"No boards yet."</p> })}
            {d.active_sub_boards.iter().map(|s| view! {
                <a href=format!("/boards/{}", s.id) class=ROW on:click=move |_| close.run(())>
                    <span class="size-2.5 rounded-full shrink-0" aria-hidden="true" style:background=s.color.clone()></span><span class="flex-1 min-w-0 truncate">{s.name.clone()}</span>
                </a>
            }).collect_view()}
            <p class="px-3 pt-3 pb-1 text-xs font-semibold text-muted">{format!("Archived boards ({n_archived})")}</p>
            {(n_archived == 0).then(|| view! { <p class="px-3 pb-3 text-sm text-muted">"No archived boards"</p> })}
            {d.archived_sub_boards.iter().map(|s| {
                let (id, name) = (s.id.clone(), s.name.clone());
                let (id2, name2) = (id.clone(), name.clone());
                view! {
                    <div class="flex flex-wrap items-center gap-x-2 gap-y-1 px-3 py-2 min-h-12 md:min-h-11">
                        <span class="size-2.5 rounded-full shrink-0" aria-hidden="true" style:background=s.color.clone()></span>
                        <span class="flex-1 min-w-[120px]"><span class="block text-sm truncate">{s.name.clone()}</span>
                            <span class="block text-xs text-muted">{format!("archived {}", s.archived_at.as_deref().map(ui::ago).unwrap_or_default())}</span></span>
                        <a href=format!("/boards/{}", s.id) class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Open"</a>
                        {can.then(|| view! {
                            <button class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| {
                                let (id, name) = (id.clone(), name.clone());
                                confirm(restore_confirm(&name, false), false, Callback::new(move |_| run.run((format!("/api/boards/{id}/archive"), json!({ "archived": false }), Some(format!("Restored “{name}”"))))));
                            }>{icon(lucide::UNDO_2, "size-4")}"Restore"</button>
                            <button class="btn-ghost btn-sm text-delayed" aria-label=format!("Delete {}", s.name) disabled=move || pending.get() on:click=move |_| {
                                let id = id2.clone();
                                confirm((format!("Delete “{name2}”?"), "All columns, tasks, comments and checklists on this board are permanently deleted.".into(), "Delete board"), true,
                                    Callback::new(move |_| delete_board.run(id.clone())));
                            }>{icon(lucide::TRASH_2, "size-4")}"Delete"</button>
                        })}
                    </div>
                }
            }).collect_view()}
        };
        let trash = view! {
            <button class=ROW on:click=move |_| sub.set(Some(Sub::Trash))>{icon(lucide::TRASH_2, ICO)}<span class="flex-1">{format!("Trash ({})", d.trash_count)}</span>{val("Whole project".into())}</button>
        };
        let archived = d.root.archived;
        let (rid2, rid3, rname2) = (rid.clone(), rid.clone(), rname.clone());
        let danger = can.then(|| section("Danger zone", None, view! {
            <button class=ROW disabled=move || pending.get() on:click=move |_| {
                let id = rid2.clone();
                let c = if archived { restore_confirm(&rname, true) } else { archive_confirm(&rname) };
                confirm(c, false, Callback::new(move |_| run.run((format!("/api/boards/{id}/archive"), json!({ "archived": !archived }),
                    Some(if archived { "Project restored".into() } else { "Project archived — hidden from Overview and the board list".into() })))));
            }>
                {icon(if archived { lucide::LOCK_OPEN } else { lucide::LOCK }, ICO)}<span class="flex-1">{if archived { "Restore project" } else { "Archive project" }}</span>
            </button>
            <button class=format!("{ROW} text-delayed") disabled=move || pending.get() on:click=move |_| {
                let id = rid3.clone();
                confirm((format!("Delete “{rname2}”?"), "All boards, columns and tasks, with their comments, checklists and automations, are permanently deleted. Logged time stays on timesheets.".into(), "Delete project"), true,
                    Callback::new(move |_| delete_board.run(id.clone())));
            }>{icon(lucide::TRASH_2, "size-4 shrink-0")}<span class="flex-1">"Delete project"</span></button>
        }));
        view! {
            <div class="space-y-5">
                {section("General", None, general)}
                {section("Automations", Some("Rules run on every board’s tasks"), automations)}
                {section("Boards", None, boards)}
                {section("Trash", None, trash)}
                {danger}
            </div>
        }
        .into_any()
    };

    view! {
        {move || match sub.get() {
            None => view! {
                <Modal title="Project settings" description=data.with(|d| d.as_ref().map(|d| d.root.name.clone()).unwrap_or_else(|| " ".into())) size="600" close=close>
                    {body}
                </Modal>
            }.into_any(),
            Some(Sub::Details) => match data.get_untracked() {
                Some(d) => view! { <DetailsModal root=d.root data=data run=run load=load refresh=refresh back=back /> }.into_any(),
                None => ().into_any(),
            },
            Some(Sub::Members) => view! { <MembersModal board_id=root_id() refresh=refresh back=back ask=ask /> }.into_any(),
            Some(Sub::Fields) => match data.get_untracked() {
                Some(d) => view! { <FieldsModal board_id=d.root.id.clone() data=data can_manage=d.can_manage load=load refresh=refresh back=back ask=ask /> }.into_any(),
                None => ().into_any(),
            },
            Some(Sub::Trash) => view! { <TrashModal board_id=root_id() refresh=refresh back=back /> }.into_any(),
        }}
        {move || ask.get().map(|a| {
            let then = a.then;
            view! {
                <ui::Confirm title=a.title body=a.body confirm_label=a.label danger=a.danger
                    on_confirm=Callback::new(move |_| { ask.set(None); then.run(()) })
                    on_cancel=Callback::new(move |_| ask.set(None)) />
            }
        })}
    }
}

/// Name, colour & details, plus the project's budget (hours) and milestones.
#[component]
fn DetailsModal(root: Root, data: RwSignal<Option<Data>>, run: Callback<(String, Value, Option<String>)>, load: Callback<()>, refresh: Callback<()>, back: Callback<()>) -> impl IntoView {
    let t = toasts();
    let name = RwSignal::new(root.name.clone());
    let desc = RwSignal::new(root.description.clone().unwrap_or_default());
    let client = RwSignal::new(root.client.clone().unwrap_or_default());
    let budget = RwSignal::new(root.budget_hours.map(|h| h.to_string()).unwrap_or_default());
    let color = RwSignal::new(root.color.clone());
    let error = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);
    let ms_title = RwSignal::new(String::new());
    let ms_date = RwSignal::new(String::new());
    let id = root.id.clone();
    let mut palette: Vec<(String, String)> = BOARD_COLORS.iter().map(|(c, n)| (c.to_string(), n.to_string())).collect();
    if !palette.iter().any(|(c, _)| c.eq_ignore_ascii_case(&root.color)) {
        palette.insert(0, (root.color.clone(), root.color.clone()));
    }
    let save = {
        let id = id.clone();
        move |ev: leptos::ev::SubmitEvent| {
            ev.prevent_default();
            error.set(None);
            let b = budget.get_untracked().trim().to_string();
            let budget_hours: Option<i64> = if b.is_empty() {
                None
            } else {
                match b.parse::<f64>() {
                    Ok(v) if v >= 0.0 => Some(v.round() as i64),
                    _ => { error.set(Some("Enter 0 or more hours".into())); return; }
                }
            };
            let body = json!({
                "name": name.get_untracked(), "description": Some(desc.get_untracked()).filter(|s| !s.trim().is_empty()),
                "color": color.get_untracked(), "client": Some(client.get_untracked()).filter(|s| !s.trim().is_empty()), "budgetHours": budget_hours,
            });
            let id = id.clone();
            saving.set(true);
            spawn_local(async move {
                match api::post::<Value, _>(&format!("/api/boards/{id}/details"), &body).await {
                    Ok(_) => {
                        data.try_update(|d| if let Some(d) = d {
                            d.root.name = body["name"].as_str().unwrap_or_default().to_string();
                            d.root.description = body["description"].as_str().map(str::to_string);
                            d.root.client = body["client"].as_str().map(str::to_string);
                            d.root.color = body["color"].as_str().unwrap_or_default().to_string();
                            d.root.budget_hours = body["budgetHours"].as_i64().filter(|h| *h > 0);
                        });
                        t.info("Project updated"); refresh.run(()); back.run(());
                    }
                    Err(e) if e.signed_out() => {}
                    Err(e) => { error.try_set(Some(err_text(e, "Check the fields and try again"))); }
                }
                saving.try_set(false);
            });
        }
    };
    let add_ms = {
        let id = id.clone();
        move |ev: leptos::ev::SubmitEvent| {
            ev.prevent_default();
            let body = json!({ "title": ms_title.get_untracked(), "date": ms_date.get_untracked() });
            ms_title.set(String::new());
            ms_date.set(String::new());
            run.run((format!("/api/boards/{id}/milestones"), body, None));
        }
    };
    let milestones = move || data.with(|d| d.as_ref().map(|d| d.root.milestones.clone()).unwrap_or_default());
    let _ = load;
    view! {
        <Modal title="Project details" description="Shown on the board, in the portfolio and on reports." close=back>
            <form class="space-y-4" on:submit=save>
                <div><label class="label" for="bd-name">"Name"</label><input id="bd-name" class="input" required maxlength="80" prop:value=name on:input=move |e| name.set(event_target_value(&e)) /></div>
                <div><label class="label" for="bd-desc">"Description"</label><textarea id="bd-desc" class="input" rows="2" maxlength="300" prop:value=desc on:input=move |e| desc.set(event_target_value(&e))></textarea></div>
                <div class="grid gap-3 sm:grid-cols-2">
                    <div><label class="label" for="bd-client">"Client "<span class="text-faint font-normal">"(empty = internal)"</span></label>
                        <input id="bd-client" class="input" maxlength="80" placeholder="e.g. Client A" prop:value=client on:input=move |e| client.set(event_target_value(&e)) /></div>
                    <div><label class="label" for="bd-budget">"Budget (hours)"</label>
                        <input id="bd-budget" type="number" min="0" step="1" class="input" placeholder="No budget" prop:value=budget on:input=move |e| budget.set(event_target_value(&e)) /></div>
                </div>
                <div>
                    <span class="label">"Colour"</span>
                    <div class="flex gap-2" role="radiogroup" aria-label="Board colour">
                        {palette.into_iter().map(|(c, n)| {
                            let c2 = c.clone();
                            let c3 = c.clone();
                            let bg = c.clone();
                            view! {
                                <button type="button" role="radio" aria-checked=move || (color.get() == c2).to_string() aria-label=n style:background=bg
                                    on:click=move |_| color.set(c3.clone())
                                    class=move || if color.get() == c { "size-7 rounded-full ring-offset-2 ring-offset-surface ring-2 ring-focus" } else { "size-7 rounded-full ring-offset-2 ring-offset-surface" }></button>
                            }
                        }).collect_view()}
                    </div>
                </div>
                {move || error.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> })}
                <button class="btn-primary w-full" disabled=move || saving.get()>{move || if saving.get() { "Saving…" } else { "Save details" }}</button>
            </form>
            <div class="mt-6 border-t border-line pt-4">
                <h3 class="text-xs font-semibold mb-2">"Milestones "<span class="text-muted font-normal">"— shown on the timeline and portfolio"</span></h3>
                <ul class="space-y-1.5 mb-3" aria-label="Milestones">
                    {move || {
                        let list = milestones();
                        if list.is_empty() {
                            view! { <li class="text-xs text-muted">"No milestones yet."</li> }.into_any()
                        } else {
                            list.into_iter().map(|m| {
                                let id = m.id.clone();
                                view! {
                                    <li class="flex items-center gap-2 text-sm">
                                        <span class="size-2.5 rotate-45 rounded-[1px] bg-warning" aria-hidden="true"></span>
                                        <span class="flex-1">{m.title.clone()}</span><span class="text-xs text-muted">{ui::d_mmm_y(&m.date)}</span>
                                        <button class=X_BTN aria-label=format!("Remove milestone {}", m.title)
                                            on:click=move |_| run.run((format!("/api/milestones/{id}/delete"), json!({}), None))>{icon(lucide::X, "size-3.5")}</button>
                                    </li>
                                }
                            }).collect_view().into_any()
                        }
                    }}
                </ul>
                <form class="flex gap-2" on:submit=add_ms>
                    <input class="input flex-1" placeholder="e.g. Go-live" aria-label="Milestone name" maxlength="80" prop:value=ms_title on:input=move |e| ms_title.set(event_target_value(&e)) />
                    <input class="input w-[170px]" type="date" aria-label="Milestone date" prop:value=ms_date on:input=move |e| ms_date.set(event_target_value(&e)) />
                    <button class="btn-secondary" disabled=move || ms_title.get().trim().is_empty() || ms_date.get().is_empty()>"Add"</button>
                </form>
            </div>
        </Modal>
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MembersData {
    can_manage: bool,
    owner: Option<Person>,
    members: Vec<Member>,
    people: Vec<Person>,
}
#[derive(Clone, Deserialize)]
struct Person {
    id: String,
    name: String,
    #[serde(default)]
    photo: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    user_id: String,
    name: String,
    #[serde(default)]
    photo: Option<String>,
    email: String,
    role: String,
}

const ROLE_LABEL: [(&str, &str); 2] = [("EDITOR", "Can edit"), ("VIEWER", "Can view & comment")];

#[component]
fn MembersModal(board_id: String, refresh: Callback<()>, back: Callback<()>, ask: RwSignal<Option<Ask>>) -> impl IntoView {
    let data = RwSignal::new(None::<MembersData>);
    let pick = RwSignal::new(String::new());
    let pick_role = RwSignal::new("EDITOR".to_string());
    let t = toasts();
    let bid = StoredValue::new(board_id);
    let reload = Callback::new(move |_| {
        let id = bid.get_value();
        spawn_local(async move {
            match api::get::<MembersData>(&format!("/api/boards/{id}/members")).await {
                Ok(d) => { data.try_set(Some(d)); }
                Err(e) if e.signed_out() => {}
                Err(e) => { t.error(err_text(e, "Something went wrong")); back.run(()); }
            }
        });
    });
    reload.run(());
    // Run, then reload this list too.
    let act = move |path: String, body: Value, ok: Option<String>| {
        spawn_local(async move {
            match api::post::<Value, _>(&path, &body).await {
                Ok(_) => { if let Some(m) = ok { t.info(m); } reload.run(()); refresh.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(err_text(e, "Something went wrong")),
            }
        });
    };
    view! {
        <Modal title="Members & access" size="520" close=back
            description="With no members, everyone in the workspace can open this board. Add members to limit it to them — the board owner and managers always have access.">
            {move || match data.get() {
                None => view! { <div class="space-y-2" aria-busy="true"><div class="skeleton h-11"></div><div class="skeleton h-11"></div></div> }.into_any(),
                Some(d) => {
                    let restricted = !d.members.is_empty();
                    let owner_id = d.owner.as_ref().map(|o| o.id.clone());
                    let candidates: Vec<Person> = d.people.iter().filter(|p| !d.members.iter().any(|m| m.user_id == p.id)).cloned().collect();
                    let bid_s = bid.get_value();
                    view! {
                        <div class="space-y-4">
                            <p class=if restricted { "tag-warning" } else { "tag-done" }>{if restricted {
                                format!("Restricted · {} member{}", d.members.len(), if d.members.len() == 1 { "" } else { "s" })
                            } else { "Everyone in the workspace".into() }}</p>
                            <ul class="divide-y divide-line border-y border-line" aria-label="Board members">
                                {d.owner.clone().map(|o| view! {
                                    <li class="flex items-center gap-3 py-2 min-h-11">
                                        <Avatar name=o.name.clone() size=24 photo=o.photo.clone() />
                                        <span class="flex-1 min-w-0 text-sm truncate">{o.name.clone()}</span><span class="text-xs text-muted">"Owner"</span>
                                    </li>
                                })}
                                {d.members.iter().filter(|m| Some(&m.user_id) != owner_id.as_ref()).map(|m| {
                                    let uid = m.user_id.clone();
                                    let uid2 = uid.clone();
                                    let (b1, b2) = (bid_s.clone(), bid_s.clone());
                                    let name = m.name.clone();
                                    let current = m.role.clone();
                                    view! {
                                        <li class="flex items-center gap-3 py-2 min-h-11">
                                            <Avatar name=m.name.clone() size=24 photo=m.photo.clone() />
                                            <span class="flex-1 min-w-0"><span class="block text-sm truncate">{m.name.clone()}</span><span class="block text-xs text-muted truncate">{m.email.clone()}</span></span>
                                            {if d.can_manage {
                                                view! {
                                                    <select class="input w-auto h-9 text-xs" aria-label=format!("Access for {}", m.name)
                                                        on:change=move |e| act(format!("/api/boards/{b1}/members/{uid}"), json!({ "role": event_target_value(&e) }), None)>
                                                        {ROLE_LABEL.into_iter().map(|(k, l)| view! { <option value=k selected=current == k>{l}</option> }).collect_view()}
                                                    </select>
                                                    <button class=X_BTN aria-label=format!("Remove {}", m.name)
                                                        on:click=move |_| act(format!("/api/boards/{b2}/members/{uid2}/delete"), json!({}), Some(format!("{name} removed")))>{icon(lucide::X, "size-3.5")}</button>
                                                }.into_any()
                                            } else {
                                                view! { <span class="text-xs text-muted">{ROLE_LABEL.iter().find(|(k, _)| *k == m.role).map(|(_, l)| *l).unwrap_or("Can edit")}</span> }.into_any()
                                            }}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                            {if d.can_manage {
                                let b3 = bid_s.clone();
                                let b4 = bid_s.clone();
                                view! {
                                    <form class="flex flex-wrap gap-2" on:submit=move |e: leptos::ev::SubmitEvent| {
                                        e.prevent_default();
                                        let who = pick.get_untracked();
                                        if who.is_empty() { return; }
                                        pick.set(String::new());
                                        act(format!("/api/boards/{b3}/members"), json!({ "userId": who, "role": pick_role.get_untracked() }), Some("Member added".into()));
                                    }>
                                        <select class="input flex-1 min-w-[180px]" aria-label="Person to add" prop:value=pick on:change=move |e| pick.set(event_target_value(&e))>
                                            <option value="">"Add a workspace member…"</option>
                                            {candidates.iter().map(|p| view! { <option value=p.id.clone()>{p.name.clone()}</option> }).collect_view()}
                                        </select>
                                        <select class="input w-auto" aria-label="Access" prop:value=pick_role on:change=move |e| pick_role.set(event_target_value(&e))>
                                            {ROLE_LABEL.into_iter().map(|(k, l)| view! { <option value=k>{l}</option> }).collect_view()}
                                        </select>
                                        <button class="btn-primary" disabled=move || pick.get().is_empty()>"Add"</button>
                                    </form>
                                    {restricted.then(|| view! {
                                        <button class="btn-ghost btn-sm" on:click=move |_| {
                                            let b = b4.clone();
                                            ask.set(Some(Ask {
                                                title: "Open this board to everyone?".into(),
                                                body: "All members are removed and everyone in the workspace can open the board again.".into(),
                                                label: "Open to everyone", danger: false,
                                                then: Callback::new(move |_| act(format!("/api/boards/{b}/open"), json!({}), Some("Board open to everyone".into()))),
                                            }));
                                        }>"Open to everyone"</button>
                                    })}
                                }.into_any()
                            } else {
                                view! { <p class="text-xs text-muted">"Only the board owner or a manager can change who has access."</p> }.into_any()
                            }}
                        </div>
                    }.into_any()
                }
            }}
        </Modal>
    }
}

const TYPES: [(&str, &str); 4] = [("TEXT", "Text"), ("NUMBER", "Number"), ("DATE", "Date"), ("SELECT", "Select")];

#[component]
fn FieldsModal(board_id: String, data: RwSignal<Option<Data>>, can_manage: bool, load: Callback<()>, refresh: Callback<()>, back: Callback<()>, ask: RwSignal<Option<Ask>>) -> impl IntoView {
    let t = toasts();
    let draft_id = RwSignal::new(None::<String>);
    let name = RwSignal::new(String::new());
    let kind = RwSignal::new("TEXT".to_string());
    let options = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let reset = move || { draft_id.set(None); name.set(String::new()); kind.set("TEXT".into()); options.set(String::new()); };
    let bid = StoredValue::new(board_id);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        error.set(None);
        let editing = draft_id.get_untracked();
        let opts: Vec<String> = options.get_untracked().split(',').map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
        let body = json!({ "id": editing, "name": name.get_untracked(), "type": kind.get_untracked(), "options": opts });
        let id = bid.get_value();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/boards/{id}/fields"), &body).await {
                Ok(_) => { t.info(if editing.is_some() { "Field updated" } else { "Field added" }); reset(); load.run(()); refresh.run(()); }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(err_text(e, "Couldn't save the field"))); }
            }
            pending.try_set(false);
        });
    };
    let type_label = |k: &str| TYPES.iter().find(|(x, _)| *x == k).map(|(_, l)| l.to_string()).unwrap_or_else(|| k.to_string());
    view! {
        <Modal title="Custom fields" size="520" close=back description="Extra fields on every task of this board. Edit them in the task drawer; they show as columns in the Table view.">
            <ul class="divide-y divide-line border-y border-line mb-4" aria-label="Fields">
                {move || {
                    let fields = data.with(|d| d.as_ref().map(|d| d.root.fields.clone()).unwrap_or_default());
                    if fields.is_empty() {
                        return view! { <li class="py-3 text-sm text-muted">"No custom fields yet."</li> }.into_any();
                    }
                    fields.into_iter().map(|f| {
                        let sub = format!("{}{}", type_label(&f.kind), if f.kind == "SELECT" { format!(" · {}", f.options.join(", ")) } else { String::new() });
                        let edit = f.clone();
                        let (fid, fname) = (f.id.clone(), f.name.clone());
                        view! {
                            <li class="flex items-center gap-3 py-2 min-h-11">
                                <span class="flex-1 min-w-0"><span class="block text-sm truncate">{f.name.clone()}</span><span class="block text-xs text-muted truncate">{sub}</span></span>
                                {can_manage.then(|| view! {
                                    <button class="btn-ghost btn-sm" on:click=move |_| {
                                        draft_id.set(Some(edit.id.clone())); name.set(edit.name.clone()); kind.set(edit.kind.clone()); options.set(edit.options.join(", "));
                                    }>"Edit"</button>
                                    <button class=X_BTN aria-label=format!("Delete field {}", f.name) disabled=move || pending.get() on:click=move |_| {
                                        let (fid, fname) = (fid.clone(), fname.clone());
                                        ask.set(Some(Ask {
                                            title: format!("Delete “{fname}”?"), body: "Its value is removed from every task on this board.".into(), label: "Delete field", danger: true,
                                            then: Callback::new(move |_| {
                                                let fid = fid.clone();
                                                spawn_local(async move {
                                                    match api::post::<Value, _>(&format!("/api/fields/{fid}/delete"), &json!({})).await {
                                                        Ok(_) => { t.info("Field deleted"); load.run(()); refresh.run(()); }
                                                        Err(e) if e.signed_out() => {}
                                                        Err(e) => t.error(err_text(e, "Something went wrong")),
                                                    }
                                                });
                                            }),
                                        }));
                                    }>{icon(lucide::X, "size-3.5")}</button>
                                })}
                            </li>
                        }
                    }).collect_view().into_any()
                }}
            </ul>
            {if can_manage {
                view! {
                    <form class="space-y-3" on:submit=submit>
                        <h3 class="text-xs font-semibold">{move || if draft_id.get().is_some() { "Edit field" } else { "Add a field" }}</h3>
                        <div class="grid grid-cols-[1fr_140px] gap-2">
                            <div><label class="label" for="cf-name">"Name"</label><input id="cf-name" class="input" maxlength="40" placeholder="e.g. Story points" prop:value=name on:input=move |e| name.set(event_target_value(&e)) /></div>
                            <div><label class="label" for="cf-type">"Type"</label>
                                <select id="cf-type" class="input" prop:value=kind on:change=move |e| kind.set(event_target_value(&e))>
                                    {TYPES.into_iter().map(|(k, l)| view! { <option value=k>{l}</option> }).collect_view()}
                                </select></div>
                        </div>
                        <Show when=move || kind.get() == "SELECT">
                            <div><label class="label" for="cf-opts">"Options "<span class="text-faint font-normal">"(comma-separated)"</span></label>
                                <input id="cf-opts" class="input" placeholder="e.g. Small, Medium, Large" prop:value=options on:input=move |e| options.set(event_target_value(&e)) /></div>
                        </Show>
                        {move || error.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> })}
                        <div class="flex gap-2">
                            <button class="btn-primary" disabled=move || pending.get() || name.get().trim().is_empty()>{move || if draft_id.get().is_some() { "Save field" } else { "Add field" }}</button>
                            <Show when=move || draft_id.get().is_some()><button type="button" class="btn-ghost" on:click=move |_| reset()>"Cancel"</button></Show>
                        </div>
                    </form>
                }.into_any()
            } else {
                view! { <p class="text-xs text-muted">"Only the board owner or a manager can change the fields."</p> }.into_any()
            }}
        </Modal>
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrashItem {
    id: String,
    title: String,
    deleted_at: String,
    purge_at: String,
    deleted_by: String,
    #[serde(default)]
    board_name: String,
}

#[component]
pub(super) fn TrashModal(board_id: String, refresh: Callback<()>, back: Callback<()>, #[prop(optional)] board_only: bool) -> impl IntoView {
    let items = RwSignal::new(None::<Vec<TrashItem>>);
    let pending = RwSignal::new(false);
    let t = toasts();
    spawn_local(async move {
        let url = if board_only { format!("/api/boards/{board_id}/trash") } else { format!("/api/boards/{board_id}/project-trash") };
        let list = api::get::<Vec<TrashItem>>(&url).await.unwrap_or_default();
        items.try_set(Some(list));
    });
    view! {
        <Modal title="Trash" close=back description="Deleted tasks stay here for 30 days with their checklist, comments and history, then they’re deleted for good.">
            {move || match items.get() {
                None => view! { <div class="space-y-2" aria-busy="true"><div class="skeleton h-11"></div><div class="skeleton h-11"></div></div> }.into_any(),
                Some(list) if list.is_empty() => view! { <p class="text-sm text-muted">"The Trash is empty."</p> }.into_any(),
                Some(list) => view! {
                    <ul class="divide-y divide-line border-y border-line" aria-label="Deleted tasks">
                        {list.into_iter().map(|i| {
                            let (id, title) = (i.id.clone(), i.title.clone());
                            let meta = format!("{}Deleted by {} · {} · gone for good {}",
                                if i.board_name.is_empty() { String::new() } else { format!("{} · ", i.board_name) }, i.deleted_by, ui::d_mmm(&i.deleted_at), ui::d_mmm(&i.purge_at));
                            view! {
                                <li class="flex items-center gap-3 py-2 min-h-11">
                                    <span class="flex-1 min-w-0"><span class="block text-sm truncate">{i.title.clone()}</span><span class="block text-xs text-muted">{meta}</span></span>
                                    <button class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| {
                                        let (id, title) = (id.clone(), title.clone());
                                        pending.set(true);
                                        spawn_local(async move {
                                            match api::post::<Value, _>(&format!("/api/trash/{id}/restore"), &json!({})).await {
                                                Ok(_) => {
                                                    items.try_update(|l| if let Some(l) = l { l.retain(|x| x.id != id) });
                                                    t.info(format!("Restored “{title}”"));
                                                    refresh.run(());
                                                }
                                                Err(e) if e.signed_out() => {}
                                                Err(e) => t.error(err_text(e, "Couldn't restore the task")),
                                            }
                                            pending.try_set(false);
                                        });
                                    }>{icon(lucide::UNDO_2, "size-4")}"Restore"</button>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                }.into_any(),
            }}
        </Modal>
    }
}
