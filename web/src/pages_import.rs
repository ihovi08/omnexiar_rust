//! Setup guide → "Bring your data" (components/settings/ImportData.tsx): Trello (JSON export) and Asana (CSV
//! export) become a new project with one board. The file goes to /api/import as the raw request body.
use crate::api;
use crate::settings::{Sec, LIST_ROW};
use crate::ui::{lucide, toasts, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_navigate;
use serde_json::Value;
use wasm_bindgen::JsCast;

const UPLOAD: &str = r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" x2="12" y1="3" y2="15"/>"#;
const SOURCES: [(&str, &str, &str, &str, &str); 2] = [
    ("trello", "Trello", "Lists, cards, labels, due dates and checklists", ".json,application/json", "Board menu → Print, export and share → Export as JSON"),
    ("asana", "Asana", "Sections, tasks, assignees, due dates and subtasks", ".csv,text/csv", "Project menu → Export/Print → CSV"),
];

#[component]
pub fn ImportData() -> impl IntoView {
    let t = toasts();
    let busy = RwSignal::new(None::<&'static str>);
    let navigate = StoredValue::new_local(use_navigate());
    let upload = move |source: &'static str, file: web_sys::File| {
        busy.set(Some(source));
        let name = js_sys::encode_uri_component(&file.name()).as_string().unwrap_or_default();
        spawn_local(async move {
            match api::post_file::<Value>(&format!("/api/import?source={source}"), &file, &name).await {
                Ok(r) => {
                    let mut msg = format!("Imported “{}”: {} tasks", r["name"].as_str().unwrap_or(""), r["tasks"].as_i64().unwrap_or(0));
                    if r["assigned"].as_i64().unwrap_or(0) > 0 { msg += &format!(", {} assigned", r["assigned"]); }
                    if r["skipped"].as_i64().unwrap_or(0) > 0 { msg += &format!(" · {} skipped", r["skipped"]); }
                    let board = r["boardId"].as_str().unwrap_or("").to_string();
                    t.action(msg, "Open board", true, move || { let to = format!("/boards/{board}"); navigate.with_value(|n| n(&to, Default::default())); });
                }
                Err(e) if e.signed_out() => {}
                Err(e) => t.error(e.error),
            }
            busy.try_set(None);
        });
    };
    Sec::new("Bring your data").list()
        .desc("Upload an export and we create a new board from it. Nothing existing changes; people are matched to accounts that already exist.")
        .render(view! {
            <div class="flex flex-col" data-import="">
                {SOURCES.iter().map(|&(key, title, sub, accept, how)| {
                    let input = NodeRef::<leptos::html::Input>::new();
                    view! {
                        <div class=format!("{LIST_ROW} gap-2.5")>
                            <Svg html=lucide(UPLOAD, "size-4 shrink-0 text-muted") />
                            <div class="flex-1 min-w-0 flex flex-col gap-0.5 text-xs leading-[1.5]">
                                <p>{title}</p><p class="text-muted">{sub}</p><p class="text-faint">{how}</p>
                            </div>
                            <input node_ref=input type="file" accept=accept class="sr-only" tabindex="-1" aria-hidden="true" data-source=key
                                on:change=move |ev| {
                                    let el: web_sys::HtmlInputElement = ev.target().unwrap().unchecked_into();
                                    let f = el.files().and_then(|l| l.get(0));
                                    el.set_value("");
                                    if let Some(f) = f { upload(key, f) }
                                } />
                            <button type="button" class="btn-tonal btn-sm px-4" disabled=move || busy.get().is_some() aria-label=format!("Import from {title}")
                                on:click=move |_| if let Some(i) = input.get() { i.click() }>
                                {move || if busy.get() == Some(key) { "Importing…" } else { "Import" }}
                            </button>
                        </div>
                    }
                }).collect_view()}
                <div class=format!("{LIST_ROW} text-xs leading-[1.5] text-muted")>"Up to 4 MB and 2,000 tasks per file. Time tracking history (Toggl, Harvest) isn’t imported, so payroll only ever counts hours tracked here."</div>
            </div>
        })
}
