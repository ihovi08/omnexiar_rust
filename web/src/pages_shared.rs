//! What the team shares with a client account (role CLIENT): Notes (components/portal/ClientNotes.tsx), Shared
//! (app/(app)/shared), a shared report and a shared note (view only, or the small autosaving editor of
//! components/notes/ClientNoteEditor.tsx in the organisation's own notes space when the team allows editing).
//! Every read goes through /api/shared, which scopes it to the client's organisation. Staff are sent home.
use crate::api;
use crate::ui::{lucide, Svg};
use crate::Me;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};
use serde_json::{json, Value};
use std::time::Duration;

const NOTEBOOK_TEXT: &str = r#"<path d="M2 6h4"/><path d="M2 10h4"/><path d="M2 14h4"/><path d="M2 18h4"/><rect width="16" height="20" x="4" y="2" rx="2"/><path d="M9.5 8h5"/><path d="M9.5 12H16"/><path d="M9.5 16H14"/>"#;
const ARROW_LEFT: &str = r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#;
const BACK: &str = "inline-flex items-center gap-1.5 min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline";

/// Client nav icon for Shared (a folder).
pub const NAV_SHARED: &str = r#"<svg viewBox="0 0 13 11" fill="none" width="13" height="11"><path d="M0 1.5C0 .67.67 0 1.5 0h3.09c.4 0 .78.16 1.06.44L6.7 1.5h4.8c.83 0 1.5.67 1.5 1.5v6.5c0 .83-.67 1.5-1.5 1.5h-10C.67 11 0 10.33 0 9.5v-8Z" fill="currentColor"/></svg>"#;

pub fn id_ok(id: &str, max: usize) -> bool { !id.is_empty() && id.len() <= max && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }

/// The client pages this area adds (lib/client-paths.ts): Notes, Shared, a shared report or note, an invoice.
pub fn client_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["", "notes"] | ["", "shared"] => true,
        ["", "shared", "reports" | "notes", id] => id_ok(id, 40),
        ["", "invoices", id] => id_ok(id, 64),
        _ => false,
    }
}

/// /notes: the client's shared notes for a client account, else the team's Notes (children).
#[component]
pub fn NotesOr(children: ChildrenFn) -> impl IntoView {
    let me = use_context::<RwSignal<Option<Me>>>();
    let role = Signal::derive(move || me.and_then(|m| m.get()).map(|m| m.role == "CLIENT"));
    move || match role.get() {
        None => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
        Some(false) => children().into_any(),
        Some(true) => view! { <ClientNotes /> }.into_any(),
    }
}

/// Client pages only: staff (who have their own Notes and Times → Reports) go to `staff_to`.
#[component]
pub fn ClientGate(staff_to: &'static str, children: ChildrenFn) -> impl IntoView {
    let me = use_context::<RwSignal<Option<Me>>>();
    let navigate = use_navigate();
    let role = Signal::derive(move || me.and_then(|m| m.get()).map(|m| m.role));
    Effect::new(move |_| if role.get().is_some_and(|r| r != "CLIENT") { navigate(staff_to, Default::default()) });
    move || match role.get().as_deref() {
        Some("CLIENT") => children().into_any(),
        _ => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
    }
}

fn fetch(url: String) -> RwSignal<Option<Result<Value, api::ApiErr>>> {
    let data = RwSignal::new(None);
    spawn_local(async move {
        match api::get::<Value>(&url).await {
            Err(e) if e.signed_out() => {}
            r => { data.try_set(Some(r)); }
        }
    });
    data
}

fn wait(data: RwSignal<Option<Result<Value, api::ApiErr>>>, f: impl Fn(Value) -> AnyView + Send + Sync + 'static) -> impl IntoView {
    move || match data.get() {
        None => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
        Some(Err(e)) if e.status == 404 => crate::chat_parts::not_found().into_any(),
        Some(Err(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e.error}</p></div> }.into_any(),
        Some(Ok(v)) => f(v),
    }
}

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }

fn empty(icon: &'static str, title: &'static str, body: String, secondary: Option<AnyView>) -> impl IntoView {
    view! {
        <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
            <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=lucide(icon, "size-6 text-brand-text") /></span>
                <h3 class="text-base leading-[1.4] font-semibold text-fg">{title}</h3>
                <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{body}</p>
                {secondary.map(|x| view! { <div class="flex flex-wrap justify-center gap-2">{x}</div> })}
            </div>
        </section>
    }
}

fn head(title: &'static str, sub: String) -> impl IntoView {
    view! {
        <div class="max-md:hidden">
            <h1 class="h1">{title}</h1>
            <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[520px]">{sub.clone()}</span></p>
        </div>
        <p class="md:hidden text-sm leading-[1.5] text-muted">{sub}</p>
    }
}

fn note_rows(rows: Vec<Value>, view_only: bool) -> impl IntoView {
    rows.into_iter().map(|n| { let (href, title, sub) = (format!("/shared/notes/{}", s(&n, "id")), s(&n, "title"), s(&n, "sub")); view! {
        <li class="flex items-center gap-3 py-3 border-t border-line first:border-t-0">
            <Svg html=lucide(NOTEBOOK_TEXT, "size-4 text-muted shrink-0") />
            <div class="flex-1 min-w-0">
                <A href=href attr:class="text-sm leading-[1.5] hover:underline">{title}</A>
                <p class="text-xs leading-[1.5] text-muted">{sub}</p>
            </div>
            {view_only.then(|| view! { <span class="tag-done">"View only"</span> })}
        </li>
    } }).collect_view()
}

/// /notes for a client account.
#[component]
pub fn ClientNotes() -> impl IntoView {
    let data = fetch("/api/shared".into());
    view! {
        {wait(data, |v| {
            let org = s(&v, "orgName");
            let team = s(&v, "team");
            let notes = v["notes"].as_array().cloned().unwrap_or_default();
            let space = v["clientSpace"].clone();
            let is_empty = notes.is_empty() && space.is_null();
            view! {
                <div class="page space-y-8 max-md:space-y-4">
                    {head("Notes", format!("Notes shared with {org}."))}
                    {is_empty.then(|| empty(NOTEBOOK_TEXT, "No notes yet", format!("When the {team} team shares a note with {org}, it appears here."), None))}
                    {(!space.is_null()).then(|| {
                        let can_edit = space["canEdit"].as_bool().unwrap_or(false);
                        let pages = space["pages"].as_array().cloned().unwrap_or_default();
                        view! {
                            <section class="card p-6 max-md:p-4 flex flex-col gap-2" aria-labelledby="cn-space">
                                <div class="flex items-start gap-3">
                                    <div class="flex-1 min-w-0">
                                        <h2 id="cn-space" class="text-base leading-[1.4] font-semibold">{format!("{} notes", s(&space, "name"))}</h2>
                                        <p class="text-xs leading-[1.5] text-muted">{if can_edit { format!("You and the {team} team can add notes here.") } else { "View only — the team keeps these notes.".to_string() }}</p>
                                    </div>
                                    {can_edit.then(|| view! { <div class="flex items-center gap-2 shrink-0"><NewClientNote /></div> })}
                                </div>
                                {if pages.is_empty() {
                                    view! { <p class="text-sm leading-[1.5] text-muted">"No notes yet."</p> }.into_any()
                                } else { view! { <ul>{note_rows(pages, false)}</ul> }.into_any() }}
                            </section>
                        }
                    })}
                    {(!notes.is_empty()).then(|| view! {
                        <section class="card p-6 max-md:p-4 flex flex-col gap-2" aria-labelledby="cn-notes">
                            <h2 id="cn-notes" class="text-base leading-[1.4] font-semibold">"Shared with you"</h2>
                            <ul>{note_rows(notes, true)}</ul>
                        </section>
                    })}
                </div>
            }.into_any()
        })}
    }
}

#[component]
fn NewClientNote() -> impl IntoView {
    let pending = RwSignal::new(false);
    let err = RwSignal::new(String::new());
    let navigate = StoredValue::new_local(use_navigate());
    let go = move |_| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>("/api/shared/notes", &json!({})).await {
                Ok(v) => { let id = s(&v, "id"); navigate.with_value(|n| n(&format!("/shared/notes/{id}"), Default::default())); }
                Err(e) if e.signed_out() => {}
                Err(e) => { err.try_set(e.error); pending.try_set(false); }
            }
        });
    };
    view! {
        <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() on:click=go>
            <Svg html=lucide(crate::ui::lucide::PLUS, "size-3.5") />{move || if pending.get() { "Creating…" } else { "New note" }}
        </button>
        {move || (!err.get().is_empty()).then(|| view! { <span role="alert" class="text-xs text-delayed">{err.get()}</span> })}
    }
}

/// /shared for a client account: reports the team shared with the organisation.
#[component]
pub fn SharedPage() -> impl IntoView {
    let data = fetch("/api/shared".into());
    view! {
        {wait(data, |v| {
            let org = s(&v, "orgName");
            let team = s(&v, "team");
            let reports = v["reports"].as_array().cloned().unwrap_or_default();
            let n = reports.len();
            view! {
                <div class="page space-y-8 max-md:space-y-4">
                    {head("Shared with you", format!("Reports shared with {org}. Shared notes are under Notes."))}
                    {reports.is_empty().then(|| empty(crate::ui::lucide::FILE_TEXT, "Nothing shared yet", format!("When the {team} team shares a report with {org}, it appears here."),
                        Some(view! { <A href="/notes" attr:class="btn-secondary btn-sm">"Open Notes"</A> }.into_any())))}
                    {(n > 0).then(|| view! {
                        <section class="card p-6 max-md:p-4 flex flex-col gap-2" aria-labelledby="sh-reports">
                            <h2 id="sh-reports" class="text-base leading-[1.4] font-semibold flex items-center gap-2">"Reports"<span class="rounded-full bg-hover px-1.5 text-xs leading-[1.5] font-normal text-warning">{n}</span></h2>
                            <ul>
                                {reports.into_iter().map(|r| view! {
                                    <li class="flex flex-wrap items-center gap-3 py-3 border-t border-line first:border-t-0">
                                        <Svg html=lucide(crate::ui::lucide::FILE_TEXT, "size-4 text-brand-text shrink-0") />
                                        <div class="flex-1 min-w-[180px]"><p class="text-sm leading-[1.5]">{s(&r, "name")}</p><p class="text-xs leading-[1.5] text-muted">{s(&r, "sub")}</p></div>
                                        <A href=format!("/shared/reports/{}", s(&r, "id")) attr:class="btn-primary btn-sm">"Open report"</A>
                                    </li>
                                }).collect_view()}
                            </ul>
                        </section>
                    })}
                </div>
            }.into_any()
        })}
    }
}

fn hm(sec: i64) -> String { let m = (sec as f64 / 60.0).round() as i64; format!("{}:{:02}", m / 60, m % 60) }

#[component]
pub fn SharedReport() -> impl IntoView {
    let id = use_params_map().with_untracked(|p| p.get("id").unwrap_or_default());
    let data = fetch(format!("/api/shared/reports/{id}"));
    view! {
        {wait(data, |r| {
            let rows = r["rows"].as_array().cloned().unwrap_or_default();
            let range = s(&r, "range");
            let total = r["totalSec"].as_i64().unwrap_or(0);
            let has = !rows.is_empty();
            view! {
                <div class="page space-y-6">
                    <A href="/shared" attr:class=BACK><Svg html=lucide(ARROW_LEFT, "size-4") />"Shared"</A>
                    <div>
                        <h1 class="text-[28px] leading-[1.2] font-bold tracking-[-0.5px]">{s(&r, "name")}</h1>
                        <p class="text-xs leading-[1.5] text-muted mt-1">{format!("{range} · {} · view only", s(&r, "sub"))}</p>
                    </div>
                    <section class="card overflow-x-auto">
                        <table class="w-full min-w-[520px] text-sm">
                            <caption class="sr-only">{format!("Hours per task, {range}")}</caption>
                            <thead class="bg-surface-2"><tr class="text-left text-xs text-faint">
                                <th scope="col" class="font-semibold py-2.5 pl-5 pr-2">"Task"</th><th scope="col" class="font-semibold py-2.5 px-2">"Project"</th><th scope="col" class="font-semibold py-2.5 pl-2 pr-5 text-right">"Hours"</th>
                            </tr></thead>
                            <tbody>
                                {rows.into_iter().map(|x| view! {
                                    <tr class="border-t border-line"><td class="py-3 pl-5 pr-2">{s(&x, "task")}</td><td class="py-3 px-2 text-muted">{s(&x, "project")}</td><td class="py-3 pl-2 pr-5 text-right tabular-nums">{hm(x["sec"].as_i64().unwrap_or(0))}</td></tr>
                                }).collect_view()}
                                {(!has).then(|| view! { <tr><td colspan="3" class="py-8 text-center text-muted">"No time in this report yet."</td></tr> })}
                            </tbody>
                            {has.then(|| view! { <tfoot><tr class="border-t border-line font-semibold"><td class="py-3 pl-5 pr-2" colspan="2">"Total"</td><td class="py-3 pl-2 pr-5 text-right tabular-nums">{hm(total)}</td></tr></tfoot> })}
                        </table>
                    </section>
                </div>
            }.into_any()
        })}
    }
}

fn icon_view(icon: &str, size: u32) -> AnyView {
    if icon.starts_with("lucide:") {
        view! { <Svg html=lucide(NOTEBOOK_TEXT, "shrink-0 text-subtle").replace("<svg ", &format!(r#"<svg style="width:{size}px;height:{size}px" "#)) /> }.into_any()
    } else {
        view! { <span aria-hidden="true" class="shrink-0 leading-none" style=format!("font-size:{size}px")>{icon.to_string()}</span> }.into_any()
    }
}

/// Read-only render of a shared note: plain text only (the server already left out team-only blocks).
fn note_block(b: &Value, n: usize) -> AnyView {
    let t = s(b, "text");
    match b["type"].as_str().unwrap_or("p") {
        "bullet" => view! { <li class="text-sm leading-[1.6] ml-5 list-disc">{t}</li> }.into_any(),
        "numbered" => view! { <li class="text-sm leading-[1.6] ml-5 list-decimal" value=n.to_string()>{t}</li> }.into_any(),
        "todo" => {
            let c = b["checked"].as_bool().unwrap_or(false);
            view! { <p class="text-sm leading-[1.6] flex items-start gap-2"><input type="checkbox" prop:checked=c readonly disabled class="mt-1 size-4" aria-label=if c { "Done" } else { "Not done" } />{t}</p> }.into_any()
        }
        "code" => view! { <pre class="text-xs leading-[1.5] rounded-lg bg-surface-2 p-3 overflow-x-auto"><code>{t}</code></pre> }.into_any(),
        "divider" => view! { <hr class="border-line" /> }.into_any(),
        "toggle" => view! { <details class="text-sm leading-[1.6]"><summary class="cursor-pointer">{t}</summary><p class="pl-4 text-muted whitespace-pre-wrap">{s(b, "body")}</p></details> }.into_any(),
        "callout" => {
            let e = b["emoji"].as_str().map(|e| format!("{e} ")).unwrap_or_default();
            view! { <p class="text-sm leading-[1.6] rounded-lg bg-surface-2 px-3 py-2.5">{e}{t}</p> }.into_any()
        }
        "quote" => view! { <p class="text-sm leading-[1.6] border-l-2 border-line-strong pl-3 text-muted whitespace-pre-wrap">{t}</p> }.into_any(),
        "table" => {
            let rows = b["rows"].as_array().cloned().unwrap_or_default();
            view! {
                <div class="overflow-x-auto"><table class="text-sm border-collapse"><tbody>
                    {rows.into_iter().map(|r| view! { <tr>{r.as_array().cloned().unwrap_or_default().into_iter().map(|c| view! { <td class="border border-line px-2 py-1">{c.as_str().unwrap_or("").to_string()}</td> }).collect_view()}</tr> }).collect_view()}
                </tbody></table></div>
            }.into_any()
        }
        "h1" => view! { <h2 class="text-2xl leading-[1.25] font-bold mt-4">{t}</h2> }.into_any(),
        "h2" => view! { <h2 class="text-xl leading-[1.3] font-semibold mt-3">{t}</h2> }.into_any(),
        "h3" => view! { <h2 class="text-base leading-[1.4] font-semibold mt-2">{t}</h2> }.into_any(),
        _ => view! { <p class="text-sm leading-[1.6] whitespace-pre-wrap">{t}</p> }.into_any(),
    }
}

#[component]
pub fn SharedNote() -> impl IntoView {
    let id = use_params_map().with_untracked(|p| p.get("id").unwrap_or_default());
    let data = fetch(format!("/api/shared/notes/{id}"));
    view! {
        {wait(data, |v| {
            let back = view! { <A href="/notes" attr:class=BACK><Svg html=lucide(ARROW_LEFT, "size-4") />"Notes"</A> };
            if v["level"] == "EDIT" {
                return view! { <div class="page space-y-6 max-w-[800px]">{back}<NoteEditor note=v /></div> }.into_any();
            }
            let blocks = v["blocks"].as_array().cloned().unwrap_or_default();
            let mut n = 0;
            let rendered = blocks.iter().map(|b| { n = if b["type"] == "numbered" { n + 1 } else { 0 }; note_block(b, n) }).collect_view();
            view! {
                <div class="page space-y-6 max-w-[800px]">
                    {back}
                    <div>
                        <h1 class="text-[28px] leading-[1.2] font-bold tracking-[-0.5px] flex items-center gap-3">{icon_view(&s(&v, "icon"), 26)}{s(&v, "title")}<span class="tag-done text-xs font-medium tracking-normal">"View only"</span></h1>
                        <p class="text-xs leading-[1.5] text-muted mt-1">{s(&v, "sub")}</p>
                    </div>
                    <article class="card p-6 flex flex-col gap-3">
                        {rendered}
                        {blocks.is_empty().then(|| view! { <p class="text-sm text-muted">"This note is empty."</p> })}
                    </article>
                </div>
            }.into_any()
        })}
    }
}

// ───────────── Editor (ClientNoteEditor.tsx) ─────────────

const KINDS: [(&str, &str); 6] = [("p", "Text"), ("h1", "Heading"), ("h2", "Subheading"), ("bullet", "Bullet"), ("numbered", "Numbered"), ("todo", "To-do")];

fn new_id() -> String {
    (0..10).map(|_| {
        let n = (js_sys::Math::random() * 36.0) as u32;
        std::char::from_digit(n.min(35), 36).unwrap_or('a')
    }).collect()
}

fn text_cls(kind: &str) -> &'static str { match kind { "h1" => "text-2xl font-bold", "h2" => "text-xl font-semibold", _ => "text-sm" } }

fn fit(el: &web_sys::HtmlElement) {
    let st = el.style();
    let _ = st.set_property("height", "auto");
    let _ = st.set_property("height", &format!("{}px", el.scroll_height()));
}

#[derive(Clone, Copy, PartialEq)]
enum Status { Saved, Saving, Error, Conflict }

#[component]
fn NoteEditor(note: Value) -> impl IntoView {
    let id = s(&note, "id");
    let icon = s(&note, "icon");
    let t0 = s(&note, "title");
    let title = RwSignal::new(if t0 == "Untitled" { String::new() } else { t0 });
    let mut initial = note["blocks"].as_array().cloned().unwrap_or_default();
    if initial.is_empty() { initial.push(json!({ "id": new_id(), "type": "p", "text": "" })); }
    let blocks = RwSignal::new(initial);
    let status = RwSignal::new(Status::Saved);
    let version = StoredValue::new(note["version"].as_i64().unwrap_or(0));
    let dirty = StoredValue::new(false);
    let busy = StoredValue::new(false);
    let conflict = StoredValue::new(false);
    let timer = StoredValue::new_local(None::<leptos::leptos_dom::helpers::TimeoutHandle>);

    let flush: StoredValue<Option<Callback<()>>> = StoredValue::new(None);
    let schedule = move || {
        if let Some(h) = timer.get_value() { h.clear(); }
        let h = set_timeout_with_handle(move || if let Some(f) = flush.get_value() { f.run(()) }, Duration::from_millis(800)).ok();
        timer.set_value(h);
    };
    let id2 = id.clone();
    flush.set_value(Some(Callback::new(move |_| {
        if busy.get_value() || !dirty.get_value() { return; }
        busy.set_value(true);
        dirty.set_value(false);
        status.set(Status::Saving);
        let t = title.get_untracked().trim().to_string();
        let body = json!({ "title": if t.is_empty() { "Untitled".to_string() } else { t }, "blocks": blocks.get_untracked(), "version": version.get_value() });
        let id = id2.clone();
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/shared/notes/{id}"), &body).await {
                Ok(r) if r["conflict"] == true => { status.try_set(Status::Conflict); conflict.set_value(true); dirty.set_value(false); }
                Ok(r) => { version.set_value(r["version"].as_i64().unwrap_or(0)); status.try_set(if dirty.get_value() { Status::Saving } else { Status::Saved }); }
                Err(e) if e.signed_out() => {}
                Err(_) => { dirty.set_value(true); status.try_set(Status::Error); }
            }
            busy.set_value(false);
            if dirty.get_value() && !conflict.get_value() { schedule(); }
        });
    })));
    on_cleanup(move || if let Some(h) = timer.get_value() { h.clear() });
    let touch = move || { if conflict.get_value() { return; } dirty.set_value(true); status.set(Status::Saving); schedule(); };
    let patch = move |bid: String, k: &'static str, v: Value| { blocks.update(|bs| for b in bs.iter_mut() { if b["id"] == bid.as_str() { b[k] = v.clone(); } }); touch(); };
    let add = move |_| { blocks.update(|bs| bs.push(json!({ "id": new_id(), "type": "p", "text": "" }))); touch(); };
    let remove = move |bid: String| { blocks.update(|bs| if bs.len() > 1 { bs.retain(|b| b["id"] != bid.as_str()) }); touch(); };
    let editable = |k: &str| KINDS.iter().any(|x| x.0 == k);

    view! {
        <div class="flex flex-col gap-4" data-client-note-editor="">
            <div class="flex items-center gap-3">
                {icon_view(&icon, 26)}
                <input prop:value=move || title.get() placeholder="Untitled" aria-label="Note title" maxlength="200"
                    on:input=move |ev| { title.set(event_target_value(&ev).chars().take(200).collect()); touch(); }
                    class="flex-1 min-w-0 bg-transparent border-0 outline-none focus-visible:outline-none text-[28px] leading-[1.2] font-bold tracking-[-0.5px] placeholder:text-faint" />
            </div>
            <p role="status" class="text-xs leading-[1.5] text-muted min-h-[18px]">
                {move || match status.get() {
                    Status::Saved => "Saved".into_any(),
                    Status::Saving => "Saving…".into_any(),
                    Status::Error => view! { <span class="text-delayed">"Couldn’t save — retrying"</span> }.into_any(),
                    Status::Conflict => view! { <span class="text-delayed">"Someone else changed this note. "<button type="button" class="underline font-medium" on:click=|_| { let _ = window().location().reload(); }>"Reload the latest"</button></span> }.into_any(),
                }}
            </p>
            <div class="card p-6 flex flex-col gap-2">
                {move || {
                    let list = blocks.get();
                    let many = list.len() > 1;
                    let mut n = 0;
                    list.into_iter().map(|b| {
                        let kind = s(&b, "type");
                        n = if kind == "numbered" { n + 1 } else { 0 };
                        if !editable(&kind) {
                            return view! { <p class="text-xs text-faint">"(Part of this note can’t be edited here.)"</p> }.into_any();
                        }
                        let bid = s(&b, "id");
                        let (b1, b2, b3, b4) = (bid.clone(), bid.clone(), bid.clone(), bid);
                        let checked = b["checked"].as_bool().unwrap_or(false);
                        let text = s(&b, "text");
                        let cls = format!("flex-1 min-w-0 resize-none bg-transparent border-0 outline-none py-1.5 leading-[1.6] {}", text_cls(&kind));
                        let k2 = kind.clone();
                        let area = NodeRef::<leptos::html::Textarea>::new();
                        area.on_load(|el| { let el: web_sys::HtmlElement = (*el).clone().into(); request_animation_frame(move || fit(&el)); });
                        view! {
                            <div class="group flex items-start gap-2">
                                <select aria-label="Block type" class="input !h-9 !w-[112px] shrink-0 text-xs" on:change=move |ev| patch(b1.clone(), "type", json!(event_target_value(&ev)))>
                                    {KINDS.iter().map(|(k, l)| view! { <option value=*k selected=*k == k2.as_str()>{*l}</option> }).collect_view()}
                                </select>
                                {(kind == "todo").then(|| view! { <input type="checkbox" class="mt-2.5 size-4 accent-[#1268dc]" prop:checked=checked aria-label="Done" on:change=move |ev| patch(b2.clone(), "checked", json!(event_target_checked(&ev))) /> })}
                                {(kind == "bullet").then(|| view! { <span class="mt-1.5 text-muted" aria-hidden="true">"•"</span> })}
                                {(kind == "numbered").then(|| view! { <span class="mt-1.5 text-muted text-sm min-w-4" aria-hidden="true">{format!("{n}.")}</span> })}
                                <textarea node_ref=area rows="1" maxlength="8000" aria-label="Note text" placeholder="Write something…" class=cls prop:value=text
                                    on:input=move |ev| {
                                        let el: web_sys::HtmlElement = event_target(&ev);
                                        fit(&el);
                                        let v = event_target_value(&ev);
                                        // Update in place so the field keeps focus (no re-render while typing).
                                        blocks.update_untracked(|bs| for x in bs.iter_mut() { if x["id"] == b3.as_str() { x["text"] = json!(v.clone()); } });
                                        touch();
                                    } />
                                <button type="button" class="btn-ghost btn-sm !px-2 min-h-9" aria-label="Delete block" disabled=!many on:click=move |_| remove(b4.clone())>
                                    <Svg html=lucide(crate::ui::lucide::TRASH_2, "size-3.5") />
                                </button>
                            </div>
                        }.into_any()
                    }).collect_view()
                }}
                <div><button type="button" class="btn-ghost btn-sm" on:click=add><Svg html=lucide(crate::ui::lucide::PLUS, "size-3.5") />"Add block"</button></div>
            </div>
        </div>
    }
}
